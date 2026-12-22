#!/usr/bin/env -S uv run --script
# /// script
# requires-python = ">=3.12,<3.14"
# dependencies = ["numpy==2.5.5", "scipy==1.18.1", "soundfile==0.14.0"]
# ///
"""Fit a time-varying FFT equalizer to two isolated, synchronized performances.

Fit starts both files at zero and estimates broad-band gains from power alone.
Apply needs only the gains and the synthetic performance. It keeps the
synthetic sample rate, channels and timeline, using its own FFT phase.
"""

import argparse
import json
import math
from contextlib import ExitStack
from dataclasses import dataclass
from pathlib import Path

import numpy as np
import soundfile as sf
from scipy import signal
from scipy.fft import irfft, rfft, rfftfreq
from scipy.io import wavfile
from scipy.sparse import csr_matrix

RATE = 24_000
WINDOW = 832
HOP = 120
FFT_SIZE = 1024
FFT_BATCH = 128
BANDS = 50
KNOTS_PER_SECOND = 70
MAX_GAIN_DB = 28
MAX_SECONDS = 30
MAX_CURVE_BYTES = 2_000_000
PEAK_LIMIT = 10 ** (-1 / 20)


@dataclass(frozen=True)
class Audio:
    samples: np.ndarray
    rate: int

    @property
    def duration(self):
        return len(self.samples) / self.rate


@dataclass(frozen=True)
class Curve:
    duration: float
    times: np.ndarray
    frequencies: np.ndarray
    gains: np.ndarray

    def to_json(self):
        metadata = {
            "version": 1,
            "duration_s": self.duration,
            "time_shift_s": 0,
            "times_s": self.times.tolist(),
            "frequencies_hz": self.frequencies.tolist(),
        }
        header = json.dumps(metadata, indent=2).removesuffix("\n}")
        rows = ",\n".join("    " + json.dumps(row.tolist()) for row in self.gains)
        return f'{header},\n  "gains_db": [\n{rows}\n  ]\n}}\n'


@dataclass(frozen=True)
class Frames:
    window: np.ndarray
    hop: int
    size: int
    offsets: np.ndarray
    samples: np.ndarray

    def spectra(self):
        for start in range(0, len(self.offsets), FFT_BATCH):
            block = slice(start, start + FFT_BATCH)
            yield self.offsets[block], rfft(self.samples[:, block] * self.window, n=self.size)


def read_audio(path):
    with sf.SoundFile(path) as wav:
        if wav.format not in {"WAV", "WAVEX", "RF64"}:
            raise ValueError(f"{path} must be a WAV file")
        if not 16_000 <= wav.samplerate <= 96_000 or wav.channels not in (1, 2):
            raise ValueError(f"{path} must be mono or stereo at 16–96 kHz")
        duration = wav.frames / wav.samplerate
        if not WINDOW / RATE <= duration <= MAX_SECONDS:
            raise ValueError(f"{path} must contain 35 ms to {MAX_SECONDS} s of audio")
        samples = wav.read(dtype="float32", always_2d=True)
        if not np.isfinite(samples).all() or np.max(np.abs(samples)) > 1:
            raise ValueError(f"{path} must contain finite samples within full scale")
        return Audio(samples, wav.samplerate)


def read_curve(path):
    with path.open("rb") as source:
        data = source.read(MAX_CURVE_BYTES + 1)
    if len(data) > MAX_CURVE_BYTES:
        raise ValueError(f"{path} exceeds the curve size limit")
    try:
        payload = json.loads(data)
        if payload["version"] != 1 or payload["time_shift_s"] != 0:
            raise ValueError("unsupported curve version or time shift")
        duration = float(payload["duration_s"])
        times = np.array(payload["times_s"], dtype=float)
        frequencies = np.array(payload["frequencies_hz"], dtype=float)
        gains = np.array(payload["gains_db"], dtype=float)
    except (KeyError, TypeError, ValueError, OverflowError, RecursionError) as error:
        raise ValueError(f"{path} contains an invalid gain curve ({error})") from error
    if not (
        WINDOW / RATE <= duration <= MAX_SECONDS
        and times.ndim == frequencies.ndim == 1
        and 2 <= len(times) <= MAX_SECONDS * KNOTS_PER_SECOND + 2
        and len(frequencies) == BANDS
        and np.isfinite(times).all()
        and np.isfinite(frequencies).all()
        and times[0] == 0
        and duration <= times[-1] + 1 / RATE
        and times[-1] <= duration + (HOP + 1) / RATE
        and np.all(np.diff(times) > 0)
        and 0 <= frequencies[0] < frequencies[-1] <= RATE / 2
        and np.all(np.diff(frequencies) > 0)
        and gains.shape == (len(times), len(frequencies))
        and np.isfinite(gains).all()
        and np.max(np.abs(gains)) <= MAX_GAIN_DB
    ):
        raise ValueError(f"{path} contains invalid time, frequency or gain values")
    return Curve(duration, times, frequencies, gains)


def frame_audio(samples, rate):
    length = 2 * round(WINDOW * rate / (2 * RATE))
    hop = round(HOP * rate / RATE)
    size = 2 * round(FFT_SIZE * rate / (2 * RATE))
    offsets = hop * np.arange(1 + math.ceil(len(samples) / hop))
    half = length // 2
    padded = np.pad(samples.T, ((0, 0), (half, half + offsets[-1] - len(samples))))
    frames = np.lib.stride_tricks.sliding_window_view(padded, length, axis=-1)[:, ::hop]
    window = signal.get_window("hann", length).astype(samples.dtype)
    return Frames(window, hop, size, offsets, frames)


def resample(audio):
    if audio.rate == RATE:
        return audio.samples
    divisor = math.gcd(audio.rate, RATE)
    return signal.resample_poly(audio.samples, RATE // divisor, audio.rate // divisor, axis=0)


def fft_power(samples):
    frames = frame_audio(samples, RATE)
    scale = 1 / frames.window.sum()
    power = []
    for _, spectrum in frames.spectra():
        # Average power so opposite channel polarities cannot cancel the signal.
        power.append(np.square(scale * np.abs(spectrum), dtype=float).mean(axis=0))
    return rfftfreq(frames.size, 1 / RATE), frames.offsets / RATE, np.concatenate(power)


def interpolation(points, knots):
    position = np.interp(points, knots, np.arange(len(knots)))
    left = np.minimum(position.astype(int), len(knots) - 2)
    right_weight = position - left
    return csr_matrix(
        (
            np.column_stack((1 - right_weight, right_weight)).ravel(),
            np.column_stack((left, left + 1)).ravel(),
            2 * np.arange(len(points) + 1),
        ),
        shape=(len(points), len(knots)),
    )


def band_weights(frequencies, centers):
    width = np.maximum(57, 0.037 * centers)
    weights = np.exp(-0.5 * ((frequencies[:, None] - centers) / width) ** 2)
    return weights / np.maximum(0.01, weights.sum(axis=1, keepdims=True))


def level_anchor(power):
    level = 10 * np.log10(power.sum(axis=1) + 1e-12)
    return np.quantile(level[level > level.max() - 31], 0.9)


def fit_curve(reference, synthetic):
    tolerance = 0
    if reference.rate != synthetic.rate:
        tolerance = 1 / min(reference.rate, synthetic.rate)
    if abs(reference.duration - synthetic.duration) > tolerance + 1e-12:
        raise ValueError("WAV durations differ. Match both timelines and starts before fitting")
    if not np.any(reference.samples):
        raise ValueError("The reference WAV is silent")

    source = resample(synthetic)
    target = resample(reference)
    # End padding only compensates for a sample-count rounding difference.
    target = np.pad(target, ((0, max(0, len(source) - len(target))), (0, 0)))[: len(source)]
    frequencies, times, source_power = fft_power(source)
    _, _, target_power = fft_power(target)
    centers = np.round(np.geomspace(1240, 12540, BANDS) - 1130, 6)
    knots = np.round(
        np.linspace(0, times[-1], 1 + math.ceil(times[-1] * KNOTS_PER_SECOND)), 9
    )

    source_level = level_anchor(source_power)
    target_power *= 10 ** ((source_level - level_anchor(target_power)) / 10)
    floor = 10 ** ((source_level - 77) / 10)
    weights = band_weights(frequencies, centers)
    target_db = 10 * np.log10(target_power @ weights + floor)
    source_db = 10 * np.log10(source_power @ weights + floor)
    time_matrix = interpolation(times, knots)
    frequency_matrix = interpolation(frequencies, centers)
    knot_weight = np.asarray(time_matrix.sum(axis=0)).reshape(-1, 1)

    gains = (time_matrix.T @ (target_db - source_db)) / knot_weight
    # Frequency interpolation mixes neighboring bands. Simulate the filter
    # on the source power before each update to account for that coupling.
    for _ in range(3):
        spectral_db = (frequency_matrix @ (time_matrix @ gains).T).T
        predicted = (source_power * 10 ** (spectral_db / 10)) @ weights
        error = target_db - 10 * np.log10(predicted + floor)
        gains += 0.45 * (time_matrix.T @ error) / knot_weight
        gains = np.clip(0.984 * gains, -MAX_GAIN_DB, MAX_GAIN_DB)

    if not np.any(source_power):
        gains.fill(0)
    return Curve(synthetic.duration, knots, centers, np.round(gains, 3))


def preserve_rests(samples, output, hop):
    silent = np.all(samples == 0, axis=1)
    transitions = np.flatnonzero(np.diff(silent, prepend=False, append=False))
    for start, end in transitions.reshape(-1, 2):
        if end - start >= hop:
            output[start:end] = 0


def apply_curve(curve, audio, amount=1):
    if not 0 <= amount <= 1:
        raise ValueError("Amount must be between 0 and 1")
    if abs(curve.duration - audio.duration) > 1 / min(RATE, audio.rate) + 1e-12:
        raise ValueError("WAV duration differs from the saved performance")
    if not amount or not np.any(curve.gains) or not np.any(audio.samples):
        return audio.samples

    frames = frame_audio(audio.samples, audio.rate)
    frequencies = rfftfreq(frames.size, 1 / audio.rate)
    frequency_matrix = interpolation(frequencies, curve.frequencies)
    # Fade to unity just above the 12 kHz analysis bandwidth.
    strength = (amount / 20) * np.clip((14_000 - frequencies) / 2_000, 0, 1)
    width = len(frames.window)
    padded_length = frames.offsets[-1] + width
    output = np.zeros((audio.samples.shape[1], padded_length), dtype=audio.samples.dtype)
    weights = np.zeros(padded_length, dtype=audio.samples.dtype)
    window_power = frames.window ** 2

    for offsets, spectrum in frames.spectra():
        time_matrix = interpolation(offsets / audio.rate, curve.times)
        spectral_db = (frequency_matrix @ (time_matrix @ curve.gains).T).T
        spectrum *= (10 ** (spectral_db * strength)).astype(spectrum.real.dtype)
        block = irfft(spectrum, n=frames.size)[..., :width] * frames.window
        for offset, frame in zip(offsets, block.swapaxes(0, 1)):
            span = slice(offset, offset + width)
            output[:, span] += frame
            weights[span] += window_power

    # Remove the half-window centering pad and normalize overlap-add.
    crop = slice(width // 2, width // 2 + len(audio.samples))
    output = (output[:, crop] / weights[crop]).T
    preserve_rests(audio.samples, output, frames.hop)
    peak = np.max(np.abs(output))
    if peak > PEAK_LIMIT:
        output *= PEAK_LIMIT / peak
    return output


def write_outputs(output, audio, samples, save=None, curve=None):
    created = []
    try:
        with ExitStack() as stack:
            wave_output = stack.enter_context(output.open("xb"))
            created.append(output)
            if save is not None:
                curve_output = stack.enter_context(save.open("x", encoding="utf-8"))
                created.append(save)
                curve_output.write(curve.to_json())
            wavfile.write(wave_output, audio.rate, samples)
    except OSError:
        for path in created:
            path.unlink(missing_ok=True)
        raise


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.partition("\n\n")[0])
    commands = parser.add_subparsers(dest="command", required=True)
    fit = commands.add_parser("fit", help="Estimate, save and apply a gain curve")
    fit.add_argument("reference", type=Path)
    fit.add_argument("synthetic", type=Path)
    fit.add_argument("--save", type=Path, required=True)
    fit.add_argument("--output", type=Path, required=True)
    apply = commands.add_parser("apply", help="Apply a saved curve to the synthetic WAV")
    apply.add_argument("curve", type=Path)
    apply.add_argument("synthetic", type=Path)
    apply.add_argument("--output", type=Path, required=True)
    apply.add_argument("--amount", type=float, default=1, help="Gain strength from 0 to 1")
    args = parser.parse_args(argv)

    try:
        outputs = [args.output]
        if args.command == "fit":
            if args.save.resolve() == args.output.resolve():
                raise ValueError("--save and --output must identify different paths")
            outputs.append(args.save)
        for path in outputs:
            if path.exists() or path.is_symlink():
                raise ValueError(f"{path} already exists")
            if not path.parent.is_dir():
                raise ValueError(f"Output directory does not exist ({path.parent})")
        synthetic = read_audio(args.synthetic)
        if args.command == "fit":
            curve = fit_curve(read_audio(args.reference), synthetic)
            write_outputs(args.output, synthetic, apply_curve(curve, synthetic), args.save, curve)
        else:
            curve = read_curve(args.curve)
            write_outputs(args.output, synthetic, apply_curve(curve, synthetic, args.amount))
    except (OSError, ValueError, sf.LibsndfileError) as error:
        parser.exit(2, f"{parser.prog}: {error}\n")


if __name__ == "__main__":
    main()

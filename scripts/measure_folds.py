#!/usr/bin/env -S uv run --script
# /// script
# requires-python = ">=3.12,<3.14"
# dependencies = ["numpy==2.5.5", "scipy==1.18.1", "praat-parselmouth==0.4.7"]
# ///
"""Compare opening and contact measures on OPENGLOT Repository IV.

Supply the original RepositoryIV.zip from the OPENGLOT website. Optical
opening is the proportion of the phase-averaged cycle above half its own
dark-aperture excursion. Report it at three pixel thresholds to show mask
sensitivity. EGG contact fractions are measures of relative conductance.
The two measurements are different observables and need not sum to one.

Optional simulation input uses 4,800 area samples at 24 kHz per trial.
Compare its half-excursion opening width at the nearest pitch in the named
condition, allowing at most 5 Hz beyond the given pitch range.
This matches pitch bins and condition labels without fitting
each participant's anatomy or interpreting video pixels as square mm.

Alku et al., Speech Communication 107, 38–47 (2019).
https://doi.org/10.1016/j.specom.2019.01.005
"""

import argparse
import csv
import io
import json
import math
import shutil
import subprocess
from dataclasses import asdict, dataclass
from itertools import product
from pathlib import Path
from zipfile import BadZipFile, ZipFile

import numpy as np
import parselmouth
from scipy import ndimage, signal
from scipy.io.wavfile import read as read_wav

CONDITIONS = ("normal", "breathy")
REGISTERS = ("low", "medium", "high")
SPEAKERS = tuple(f"{sex}{i:02d}" for sex in "FM" for i in range(1, 6))
PIXEL_THRESHOLDS = (.35, .50, .65)
CONTACT_THRESHOLDS = (.35, 3 / 7, .50)
AUDIO_RATE = 44_100
CAMERA_RATE = 2_000
FRAME_SHAPE = (400, 193, 130)
SIMULATION_RATE = 24_000
SIMULATION_SAMPLES = 4_800
PHASE_BINS = 80


@dataclass(frozen=True)
class Simulation:
    requested_hz: int
    measured_hz: float | None
    opening: float | None


@dataclass(frozen=True)
class Recording:
    speaker: str
    condition: str
    register: str
    optical_hz: float
    opening: tuple[float | None, ...]
    optical_coherence: float
    egg_hz: float | None
    contact: tuple[float, ...] | None
    egg_cycles: int
    egg_derivative_ratio: float | None
    simulation: Simulation | None


def archive_member(archive, name, limit):
    member = archive.getinfo(name)
    if not 0 < member.file_size <= limit:
        raise ValueError(f"{name} has an unexpected uncompressed size")
    with archive.open(member) as source:
        return source.read(limit + 1)


def recording_audio(archive, name):
    rate, samples = read_wav(io.BytesIO(archive_member(archive, name, 256_000)))
    if rate != AUDIO_RATE or samples.shape != (8_821,) or samples.dtype != np.int16:
        raise ValueError(f"{name} must contain 8,821 samples of 44.1 kHz mono PCM16")
    return samples.astype(float) / 32_768


def recording_frames(archive, name, ffmpeg):
    video = archive_member(archive, name, 8 * 1024**2)
    _, height, width = FRAME_SHAPE
    command = [
        ffmpeg, "-v", "error", "-nostdin", "-protocol_whitelist", "pipe",
        "-threads", "1", "-f", "avi", "-i", "pipe:0", "-map", "0:v:0",
        "-frames:v", str(FRAME_SHAPE[0] + 1),
        "-s", f"{width}x{height}", "-pix_fmt", "gray", "-threads", "1",
        "-f", "rawvideo", "pipe:1",
    ]
    decoded = subprocess.run(command, input=video, capture_output=True, timeout=30)
    if decoded.returncode:
        detail = decoded.stderr.decode(errors="replace").strip().splitlines()
        raise ValueError(f"{name} could not be decoded. {' '.join(detail[:2])}")
    if len(decoded.stdout) != math.prod(FRAME_SHAPE):
        raise ValueError(f"{name} must contain exactly {FRAME_SHAPE[0]} video frames")
    return np.frombuffer(decoded.stdout, dtype=np.uint8).reshape(FRAME_SHAPE)


def pitch(samples, rate, low=55, high=950):
    tracked = parselmouth.Sound(samples, rate).to_pitch_ac(
        time_step=.004, pitch_floor=low, pitch_ceiling=high, silence_threshold=.015,
    ).selected_array["frequency"]
    voiced = tracked[tracked > 0]
    return float(np.median(voiced)) if len(voiced) >= 5 else None


def bandpass(values, rate, low, high, order):
    sos = signal.butter(order, (low, high), fs=rate, btype="bandpass", output="sos")
    return signal.sosfiltfilt(sos, values)


def cycle_phase(samples, rate, hz):
    fundamental = bandpass(samples, rate, .74 * hz, 1.33 * hz, 3)
    return np.unwrap(np.angle(signal.hilbert(fundamental))) / (2 * np.pi)


def above_fraction(values, level):
    """Fraction above a level, integrating linear transitions between samples."""
    start, end = values[:-1], values[1:]
    low, high = np.minimum(start, end), np.maximum(start, end)
    crossed = (low < level) & (high > level)
    durations = (low >= level).astype(float)
    durations[crossed] = (high[crossed] - level) / (high[crossed] - low[crossed])
    return float(np.mean(durations))


def half_opening(phase, values):
    """Phase-fold a trace and measure width above half of the mean excursion."""
    middle = slice(round(.08 * len(phase)), round(.92 * len(phase)))
    phase = phase[middle]
    values = values[middle]
    bins = np.rint((phase % 1) * PHASE_BINS).astype(int) % PHASE_BINS

    def smooth(weights=None):
        counts = np.bincount(bins, weights, minlength=PHASE_BINS).astype(float)
        return ndimage.gaussian_filter1d(counts, sigma=2, mode="wrap")

    averaged = smooth(values) / np.maximum(smooth(), 1e-9)
    excursion = np.ptp(averaged)
    if excursion < 1e-9:
        return None, 0.0
    unit = (averaged - np.min(averaged)) / excursion
    periodic = np.r_[unit, unit[0]]
    coherence = np.var(averaged) / max(np.var(values), 1e-12)
    return above_fraction(periodic, .5), float(coherence)


def aperture_pixels(video, phase):
    """Locate dark pixels with coherent motion at the microphone fundamental."""
    active = slice(32, 368)
    values = video[active].astype(np.float32)
    rotation = np.exp(-2j * np.pi * phase[active]).astype(np.complex64)
    modulation = (rotation - rotation.mean()) @ values.reshape(len(values), -1)
    modulation = modulation.reshape(values.shape[1:]) * (2 / len(values))
    strength = np.abs(modulation)
    mean = values.mean(axis=0)
    relative = strength / (np.std(values, axis=0) + .1)
    anchor = np.max(strength[35:-25, 39:-39])
    mask = (relative > .58) & (strength > max(2.3, .09 * anchor))
    mask[:25] = mask[-26:] = False
    mask[:, :20] = mask[:, -20:] = False
    dark_phase = np.angle(np.sum(modulation * mask * np.maximum(0, 106 - mean) * strength))
    mask &= (modulation * np.exp(-1j * dark_phase)).real > .39 * strength
    mask &= mean - .75 * strength < max(42, np.percentile(mean, 45))
    mask = ndimage.binary_closing(mask, np.ones((2, 2)))
    regions, count = ndimage.label(ndimage.binary_dilation(mask, iterations=3))
    if count == 0:
        return None
    support = np.bincount(regions.ravel(), (strength * mask).ravel())[1:]
    keep = np.r_[False, support >= .14 * support.max()]
    return mask & keep[regions]


def optical_opening(video, phase):
    mask = aperture_pixels(video, phase)
    if mask is None:
        return (None,) * len(PIXEL_THRESHOLDS), 0.0

    # Normalize each selected pixel to reduce sensitivity to uneven light.
    values = video[:, mask].astype(float)
    low, high = np.percentile(values[32:368], (4, 96), axis=0)
    darkness = (high - values) / np.maximum(high - low, 1)
    results = [half_opening(phase, np.sum(darkness > t, axis=1)) for t in PIXEL_THRESHOLDS]
    return tuple(width for width, _ in results), results[1][1]


def egg_contact(egg, hz, highpass):
    """Use dEGG peaks for cycles and compare three contact thresholds."""
    filtered = bandpass(egg, AUDIO_RATE, highpass, 4_000, 4)
    trim = round(.020 * AUDIO_RATE)
    filtered = filtered[trim:-trim]
    derivative = np.gradient(filtered)
    low, high = np.quantile(derivative, (.002, .998))
    ratio = float(high / -low) if low < 0 else None
    if hz is None or high <= 0 or low >= 0:
        return None, 0, ratio

    period = AUDIO_RATE / hz
    peaks, _ = signal.find_peaks(
        derivative, distance=int(.73 * period), prominence=.20 * (high - low),
    )
    measurements = []
    periods = []
    minimum_excursion = .12 * np.ptp(filtered)
    for first, last in zip(peaks[:-1], peaks[1:]):
        length = last - first
        if not .82 * period <= length <= 1.18 * period:
            continue
        cycle = filtered[first : last + 1]
        excursion = np.ptp(cycle)
        if excursion <= minimum_excursion:
            continue
        cycle = (cycle - cycle.min()) / excursion
        lengths = [above_fraction(cycle, level) for level in CONTACT_THRESHOLDS]

        # The Howard-style measure runs from the dEGG closing peak to the
        # first descending 3/7 crossing after the contact maximum.
        peak = np.argmax(cycle)
        level = CONTACT_THRESHOLDS[1]
        crossings = np.flatnonzero((cycle[peak:-1] >= level) & (cycle[peak + 1:] < level))
        if crossings.size:
            i = peak + crossings[0]
            opening = i + (cycle[i] - level) / (cycle[i] - cycle[i + 1])
            measurements.append([*lengths, opening / length])
            periods.append(length)

    count = len(measurements)
    measured_hz = AUDIO_RATE / np.median(periods) if count else None
    contact = None
    if count >= 5 and abs(1_200 * np.log2(measured_hz / hz)) < 90:
        contact = tuple(map(float, np.median(measurements, axis=0)))
    return contact, count, ratio


def measure_simulation(area, requested_hz):
    span = np.ptp(area)
    if span <= 1e-9:
        return Simulation(requested_hz, None, None)
    unit = (area - np.min(area)) / span
    hz = pitch(unit, SIMULATION_RATE, max(45, .57 * requested_hz), 1.7 * requested_hz)
    if hz is None:
        return Simulation(requested_hz, None, None)
    opening, _ = half_opening(cycle_phase(unit, SIMULATION_RATE, hz), unit)
    return Simulation(requested_hz, hz, opening)


def simulation_trials(path):
    simulations = {name: {} for name in CONDITIONS}
    with path.open(encoding="utf-8", newline="") as stream:
        rows = csv.reader(stream, delimiter="\t", quoting=csv.QUOTE_NONE)
        if next(rows, None) != ["condition", "hz", "area_mm2"]:
            raise ValueError("The simulation header must be tab-separated condition, hz and area_mm2")
        for line, row in enumerate(rows, 2):
            try:
                condition, hz, samples = row
                hz = int(hz)
                if (
                    condition not in simulations or not 55 <= hz <= 950
                    or hz in simulations[condition]
                ):
                    raise ValueError("expected a unique normal/breathy pitch from 55 to 950 Hz")
                values = samples.split()
                if len(values) != SIMULATION_SAMPLES:
                    raise ValueError(f"expected {SIMULATION_SAMPLES} area samples at 24 kHz")
                area = np.array(values, dtype=float)
                if not np.isfinite(area).all() or np.min(area) < 0:
                    raise ValueError("areas must be finite and nonnegative")
                simulations[condition][hz] = measure_simulation(area, hz)
            except ValueError as error:
                raise ValueError(f"{path}, line {line}. {error}") from error
    if not any(simulations.values()):
        raise ValueError(f"{path} contains no simulation trials")
    return simulations


def nearest_trial(trials, hz):
    if not trials or not min(trials) - 5 <= hz <= max(trials) + 5:
        return None
    return trials[min(trials, key=lambda key: (abs(key - hz), key))]


def measure_recording(archive, speaker, condition, register, ffmpeg, simulations, highpass):
    name = f"{speaker}_{condition}_{register}"
    mic = recording_audio(archive, name + "_mic.wav")
    egg = recording_audio(archive, name + "_EGG.wav")
    video = recording_frames(archive, name + ".avi", ffmpeg)
    # The AVI is played slowly. Its 400 frames cover the same 0.2 s as the WAVs.
    reference = mic
    f0 = pitch(reference, AUDIO_RATE)
    if f0 is None:
        reference = egg
        f0 = pitch(reference, AUDIO_RATE)
    if f0 is None:
        raise ValueError(f"No trackable pitch in {name}")

    phase = np.interp(
        np.arange(len(video)) / CAMERA_RATE,
        np.arange(len(reference)) / AUDIO_RATE,
        cycle_phase(reference, AUDIO_RATE, f0),
    )
    opening, coherence = optical_opening(video, phase)
    contact, count, ratio = egg_contact(egg, f0, highpass)
    measured_egg_hz = pitch(egg, AUDIO_RATE)
    trial = nearest_trial(simulations.get(condition, {}), f0)
    return Recording(
        speaker, condition, register, f0, opening, coherence,
        measured_egg_hz, contact, count, ratio, trial,
    )


def median(values):
    present = [value for value in values if value is not None]
    return float(np.median(present)) if present else None


def pitch_delta(a, b):
    return 12 * np.log2(a.optical_hz / b.optical_hz)


def paired_stats(pairs):
    """Summarize contrasts within participant, with pair-level sensitivity."""
    def shifts(get):
        deltas = [(a.speaker, get(a), get(b)) for a, b in pairs]
        deltas = [(speaker, a - b) for speaker, a, b in deltas if a is not None and b is not None]
        names = {speaker for speaker, _ in deltas}
        per_person = [median([d for s, d in deltas if s == who]) for who in sorted(names)]
        return {
            "median_participant_delta": median(per_person),
            "median_pair_delta": median([d for _, d in deltas]),
            "pairs": len(deltas),
            "participants": len(names),
        }

    def contact(row, i):
        return row.contact[i] if row.contact is not None else None

    return {
        "pairs": len(pairs),
        "pitch_delta_semitones": median([pitch_delta(a, b) for a, b in pairs]),
        "optical": [shifts(lambda row: row.opening[i]) for i in range(3)],
        "egg": [shifts(lambda row: contact(row, i)) for i in range(4)],
    }


def summarize_pairs(rows):
    src = {(r.speaker, r.condition, r.register): r for r in rows}
    modes = [(src[s, "normal", r], src[s, "breathy", r]) for s, r in product(SPEAKERS, REGISTERS)]
    pitch_matched = [(a, b) for a, b in modes if abs(pitch_delta(a, b)) < 2]
    return {
        "Normal − breathy": paired_stats(modes),
        "Normal − breathy within 2 semitones": paired_stats(pitch_matched),
        **{
            f"High − low in {mode}": paired_stats(
                [(src[s, mode, "high"], src[s, mode, "low"]) for s in SPEAKERS]
            )
            for mode in CONDITIONS
        },
    }


def print_results(rows, pairs, with_simulation, highpass):
    def percent(x, signed=False):
        if x is None:
            return "    —"
        return f"{100 * x:+5.1f}" if signed else f"{100 * x:5.1f}"

    print("OPENGLOT IV. Median across usable takes in each condition.")
    print("Optical opening (%) at dark-pixel thresholds 35 / 50 / 65%.")
    print(f"EGG contact (%) at 35 / 43 / 50% and dEGG + 43%, with a {highpass:g} Hz high-pass.")
    print("Condition  Pitch    F0 (Hz)  Optical    Opening (%)         EGG       Contact (%)")
    for condition, register in product(CONDITIONS, REGISTERS):
        group = [r for r in rows if r.condition == condition and r.register == register]
        optic = [r for r in group if r.opening[1] is not None]
        egg = [r for r in group if r.contact is not None]
        opening = " ".join(percent(median([r.opening[i] for r in optic])) for i in range(3))
        contact = " ".join(percent(median([r.contact[i] for r in egg])) for i in range(4))
        print(
            f"{condition:<10} {register:<6} {median([r.optical_hz for r in group]):7.1f}"
            f"  {len(optic):2d}/{len(group):<2}    {opening}"
            f"    {len(egg):2d}/{len(group):<2}    {contact}"
        )
    low_coherence = sum(r.optical_coherence < .65 and r.opening[1] is not None for r in rows)
    print(f"Phase variance ratio below .65 in {low_coherence} optical tracks.")
    print("Full per-take diagnostics are available with --json.")

    print("\nWithin-participant contrasts in percentage points.")
    for name, pair in pairs.items():
        pitch_delta = pair["pitch_delta_semitones"]
        pitch_text = "—" if pitch_delta is None else f"{pitch_delta:+.2f} st"
        print(f"{name}. {pair['pairs']} pairs, median F0 difference {pitch_text}.")
        for key in ("optical", "egg"):
            entries = pair[key]
            deltas = " ".join(percent(e["median_participant_delta"], True) for e in entries)
            count = ", ".join(str(e["participants"]) for e in entries)
            print(f"  {key:7}  {deltas}      participants per estimate {count}")
    if with_simulation:
        print("\nSimulation by nearest requested pitch in the same condition.")
        print("Opening width is a fraction of each trace's own excursion.")
        for condition in CONDITIONS:
            group = [r for r in rows if r.condition == condition and r.opening[1] is not None]
            matched = [r for r in group if r.simulation is not None]
            voiced = [r for r in matched if r.simulation.opening is not None]
            delta = median([r.simulation.opening - r.opening[1] for r in voiced])
            gap = median([abs(r.simulation.requested_hz - r.optical_hz) for r in voiced])
            counts = f"{len(voiced)}/{len(matched)}/{len(group)}"
            print(f"  {condition}. {counts} periodic/matched/optical.")
            if voiced:
                optical = median([r.opening[1] for r in voiced])
                model = median([r.simulation.opening for r in voiced])
                print(f"    Median opening {percent(optical)}% optical, {percent(model)}% simulated.")
                print(f"    Median difference {percent(delta, True)} pp, pitch-bin gap {gap:.1f} Hz.")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("archive", type=Path, help="Original OPENGLOT RepositoryIV.zip")
    parser.add_argument("--simulation", type=Path, help="TSV with condition, hz and area_mm2")
    parser.add_argument("--egg-highpass", type=int, choices=(25, 40, 55), default=40)
    parser.add_argument("--json", action="store_true", help="Write detailed results to stdout")
    args = parser.parse_args()
    ffmpeg = shutil.which("ffmpeg")
    if not ffmpeg:
        parser.exit(1, "Install ffmpeg to decode the optical recordings.\n")
    try:
        simulations = simulation_trials(args.simulation) if args.simulation else {}
        with ZipFile(args.archive) as archive:
            expected = [
                f"{speaker}_{condition}_{register}{suffix}"
                for speaker, condition, register in product(SPEAKERS, CONDITIONS, REGISTERS)
                for suffix in (".avi", "_mic.wav", "_EGG.wav")
            ]
            names = archive.namelist()
            members = set(names)
            missing = [name for name in expected if name not in members]
            if missing:
                raise ValueError(f"Repository IV is missing {missing[0]}")
            expected_names = set(expected)
            if sum(name in expected_names for name in names) != len(expected):
                raise ValueError("Repository IV contains duplicate recording names")
            rows = [
                measure_recording(archive, *take, ffmpeg, simulations, args.egg_highpass)
                for take in product(SPEAKERS, CONDITIONS, REGISTERS)
            ]
        pairs = summarize_pairs(rows)
    except (
        OSError, ValueError, BadZipFile, csv.Error,
        subprocess.TimeoutExpired, parselmouth.PraatError,
    ) as error:
        parser.exit(1, f"Could not measure Repository IV. {error}\n")

    if args.json:
        print(json.dumps({
            "egg_highpass_hz": args.egg_highpass, "pixel_thresholds": PIXEL_THRESHOLDS,
            "contact_thresholds": CONTACT_THRESHOLDS, "recordings": [asdict(r) for r in rows],
            "paired_contrasts": pairs,
        }, indent=2, allow_nan=False))
    else:
        print_results(rows, pairs, bool(simulations), args.egg_highpass)


if __name__ == "__main__":
    main()

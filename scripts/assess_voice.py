#!/usr/bin/env -S uv run --script
# /// script
# requires-python = ">=3.12,<3.14"
# dependencies = ["numpy==2.5.5", "scipy==1.18.1"]
# ///
"""Compare controlled vocalizations captured by the Rust voice_lab example.

Every token counts once. The time coordinates follow each singer's own
pronunciation. Both spectral errors include all five observations, including
failed notes. Pitch coverage is reported separately. No waveform alignment,
formant correction or per-take equalization is applied.
"""

import argparse
import csv
import json
from dataclasses import dataclass
from pathlib import Path

import numpy as np
from scipy.fft import irfft, rfft

RATE = 24_000
FRAME = 1728
SIZE = 4096
HANN = np.hanning(FRAME)
LAGS = irfft(abs(rfft(HANN, SIZE)) ** 2)
FREQUENCIES = np.fft.rfftfreq(SIZE, 1 / RATE)
CENTERS = np.geomspace(250.0, 6400.0, 24)
WIDTH = np.maximum(128.0, 0.105 * CENTERS)
FILTERS = np.exp(-0.5 * ((FREQUENCIES[:, None] - CENTERS) / WIDTH) ** 2)
FILTERS /= np.maximum(1.0, FILTERS.sum(axis=1, keepdims=True))
TIMES = np.linspace(0.30, 0.70, 5)
PARTIALS = 32
SPLITS = ("fit", "dev", "test")


@dataclass(frozen=True)
class Token:
    take: int
    row: int
    split: str
    condition: str
    note: int
    vowel: str
    ipa: str
    start: int
    nucleus: int
    coda: int
    end: int

    @property
    def key(self):
        return self.take, self.row, self.split, self.condition, self.note, self.vowel, self.ipa


def recording(folder):
    with (folder / "tokens.tsv").open(encoding="utf-8", newline="") as data:
        table = csv.DictReader(data, delimiter="\t")
        if table.fieldnames != list(Token.__annotations__):
            raise ValueError(f"{folder} has an unknown index format")
        tokens = []
        strings = {"split", "condition", "vowel", "ipa"}
        for row in table:
            if None in row or not all(row.values()):
                raise ValueError(f"{folder} has a malformed row at line {table.line_num}")
            item = Token(**{k: v if k in strings else int(v) for k, v in row.items()})
            previous = tokens[-1] if tokens else None
            same_take = previous is not None and previous.take == item.take
            if (
                item.split not in SPLITS
                or not 0 <= item.start <= item.nucleus < item.coda <= item.end
                or (item.coda - item.nucleus) * TIMES[0] < FRAME // 2
                # Keep the requested pitch inside the independent lag search.
                or not 36 <= item.note <= 80
                or item.start != (previous.end if previous else 0)
                or item.take < (previous.take if previous else 0)
                or item.row != (previous.row + 1 if same_take else 0)
                or (same_take and item.split != previous.split)
            ):
                raise ValueError(f"{folder} has invalid timing or labels at line {table.line_num}")
            tokens.append(item)
    path = folder / "mono.f32le"
    if not tokens or path.stat().st_size != tokens[-1].end * 4:
        raise ValueError(f"{folder} has missing or truncated audio")
    return tokens, np.memmap(path, mode="r", dtype="<f4")


def power_db(power):
    return 10 * np.log10(np.maximum(power, 1e-12))


def fundamental(power):
    """Hann-corrected autocorrelation peaks, independent of the score pitch."""
    first, last = RATE // 850, RATE // 65
    ac = irfft(power, axis=-1)[:, : last + 2] / LAGS[: last + 2]
    ac /= np.maximum(ac[:, :1], 1e-12)
    lags = np.arange(first, last + 1)
    y = ac[:, lags]
    peaks = (y > ac[:, lags - 1]) & (y >= ac[:, lags + 1]) & (y >= 0.50)
    # Prefer shorter periods when two peaks explain the signal equally well.
    peak = np.argmax(np.where(peaks, y - 0.045 * np.log2(lags), -1), axis=1)
    at = lags[peak]
    a, b, c = ac[np.arange(len(at)), at[None, :] + np.arange(-1, 2)[:, None]]
    delta = 0.5 * (c - a) / np.maximum(2 * b - a - c, 1e-12)
    return np.where(peaks.any(axis=1), RATE / (at + np.clip(delta, -0.5, 0.5)), 0.0)


@dataclass
class Evidence:
    tokens: list[Token]
    bands: np.ndarray
    harmonics: np.ndarray
    pitch: np.ndarray
    level: np.ndarray

    def labels(self, field):
        return np.array([getattr(t, field) for t in self.tokens])

    def target_hz(self):
        return 440.0 * np.exp2((self.labels("note") - 69) / 12.0)


def observe(samples, hz):
    frames = (samples - samples.mean(axis=1, keepdims=True)) * HANN
    power = abs(rfft(frames, SIZE)) ** 2
    pitch = fundamental(power)
    power *= 2 / (SIZE * HANN.dot(HANN))
    total = power.sum(axis=1, keepdims=True)
    relative = power / np.maximum(total, 1e-12)
    bands = relative @ FILTERS
    # Integrate fixed half-harmonic intervals around the *requested*
    # partials. A wrong octave should cost energy in the right bands.
    boundaries = hz[:, None] * (np.arange(PARTIALS + 1) + 0.5)
    stops = np.searchsorted(FREQUENCIES, boundaries)
    integrals = np.pad(np.cumsum(relative, axis=1), ((0, 0), (1, 0)))
    harmonics = np.diff(np.take_along_axis(integrals, stops, axis=1), axis=1)
    # A soft -60 dB power floor limits sensitivity to numerical nulls.
    return power_db(bands + 1e-6), power_db(harmonics + 1e-6), pitch, power_db(total[:, 0])


def measure(folder, split):
    tokens, source = recording(folder)
    chosen = [t for t in tokens if t.split == split]
    if not chosen:
        raise ValueError(f"{folder} contains no {split} takes")
    windows = []
    for start in range(0, len(chosen), 24):
        batch = chosen[start : start + 24]
        times = np.stack([t.nucleus + TIMES * (t.coda - t.nucleus) for t in batch])
        hz = 440.0 * np.exp2((np.array([t.note for t in batch]) - 69) / 12.0)
        indexes = times.round().astype(int).reshape(-1, 1) + np.arange(FRAME) - FRAME // 2
        samples = source[indexes].astype(float)
        if not np.isfinite(samples).all():
            raise ValueError(f"{folder} contains non-finite audio")
        windows.append(observe(samples, np.repeat(hz, len(TIMES))))

    def collect(parts):
        a = np.concatenate(parts)
        return a.reshape(len(chosen), len(TIMES), *a.shape[1:])

    return Evidence(chosen, *(collect(parts) for parts in zip(*windows)))


def errors(reference, other):
    if [t.key for t in reference.tokens] != [t.key for t in other.tokens]:
        raise ValueError("the scores differ, compare captures of the same trials")
    envelope = abs(other.bands - reference.bands).mean(axis=(1, 2))
    harmonics = abs(other.harmonics[:, :, :6] - reference.harmonics[:, :, :6]).mean(axis=(1, 2))
    # A single gain correction for the entire comparison, so variation
    # in loudness from phone to phone is still visible.
    gain = other.level - reference.level
    level = abs(gain - np.median(gain)).mean(axis=1)
    return np.column_stack((envelope, harmonics, level))


def coverage(data):
    error = 1200 * np.log2(np.maximum(data.pitch, 1.0) / data.target_hz()[:, None])
    return round(100 * float(np.mean(abs(error) < 50)), 2)


def interval(differences, takes):
    """Paired cluster bootstrap. Keep all syllables in a take together."""
    ids, inverse = np.unique(takes, return_inverse=True)
    totals = np.bincount(inverse, weights=differences)
    counts = np.bincount(inverse)
    draw = np.random.default_rng(4305).integers(len(ids), size=(4000, len(ids)))
    estimates = totals[draw].sum(axis=1) / counts[draw].sum(axis=1)
    return np.percentile(estimates, [2.5, 97.5]).round(3).tolist()


def report(reference, candidate, baseline=None):
    rows = errors(reference, candidate)
    condition = candidate.labels("condition")
    result = {
        "tokens": len(rows),
        "on_pitch_percent": coverage(candidate),
        "band_mae_db": round(float(rows[:, 0].mean()), 3),
        "six_partial_mae_db": round(float(rows[:, 1].mean()), 3),
        "relative_level_mae_db": round(float(rows[:, 2].mean()), 3),
        "by_condition_band_mae_db": {
            name: round(float(rows[condition == name, 0].mean()), 3)
            for name in np.unique(condition)
        },
    }
    if baseline is not None:
        change = rows[:, 0] - errors(reference, baseline)[:, 0]
        result["difference_vs_first_db"] = round(float(change.mean()), 3)
        result["paired_95_percent_interval_db"] = interval(change, candidate.labels("take"))
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("reference", type=Path)
    parser.add_argument("candidates", nargs="+", type=Path, help="list the baseline first")
    parser.add_argument("--split", choices=SPLITS, default="dev")
    args = parser.parse_args()
    try:
        reference = measure(args.reference, args.split)
        output = {"split": args.split, "reference_on_pitch_percent": coverage(reference)}
        baseline = None
        for folder in args.candidates:
            candidate = measure(folder, args.split)
            output[str(folder)] = report(reference, candidate, baseline)
            if baseline is None:
                baseline = candidate
        print(json.dumps(output, indent=2, ensure_ascii=False, allow_nan=False))
    except (ValueError, OSError, TypeError) as error:
        parser.error(str(error))


if __name__ == "__main__":
    main()

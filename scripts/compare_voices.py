#!/usr/bin/env -S uv run --script
# /// script
# requires-python = ">=3.12,<3.14"
# dependencies = ["numpy==2.5.5", "scipy==1.18.1", "soundfile==0.14.0"]
# ///
"""Compare WAVs of the same spoken or sung passage.

Each candidate gets a single offset estimated from the 32 ms RMS envelopes.
The RMS and spectral mean absolute errors compare frames on the fixed reference
timeline. RMS includes gaps when either recording is active. The 64 ms FFT uses
only jointly active frames, with activity set 35 dB below each passage's
level anchor. Spectral smoothing reduces sensitivity to individual harmonics,
though pitch and articulation can still affect the results.

A positive offset means the candidate starts later. Positive band deltas
indicate more relative energy in the candidate. Use clean voice tracks with
the same passage and sample rates of 16 kHz or above.
"""

import argparse
import json
import math
from dataclasses import dataclass
from pathlib import Path

import numpy as np
import soundfile as sf
from scipy.signal import resample_poly

RATE = 24_000
HOP_MS = 10
HOP = RATE * HOP_MS // 1000
WINDOW = RATE * 64 // 1000
RMS_WINDOW = RATE * 32 // 1000
ACTIVITY_DB = -35
SILENCE_DB = -80
BAND_EDGES = (150, 800, 2400, 7000)
BANDS = tuple(
    f"{low}–{high} Hz" for low, high in zip(BAND_EDGES, BAND_EDGES[1:])
)


@dataclass
class Track:
    duration: float
    near_full_scale: float
    level: np.ndarray
    envelope: np.ndarray
    bands: np.ndarray


def spectral_filters():
    frequencies = np.fft.rfftfreq(WINDOW, 1 / RATE)
    measured = (frequencies >= BAND_EDGES[0]) & (frequencies < BAND_EDGES[-1])
    centers = np.geomspace(400, 6000, 24)
    # Below 2 kHz, use roughly 540 Hz FWHM so adjacent harmonics of a sung
    # note can contribute to the same estimate of the local spectral shape.
    sigma = np.maximum(230, 0.115 * centers)
    shape = np.exp(-0.5 * ((frequencies[:, None] - centers) / sigma) ** 2)
    bands = np.column_stack(
        [
            (frequencies >= low) & (frequencies < high)
            for low, high in zip(BAND_EDGES, BAND_EDGES[1:])
        ]
    )
    return measured, np.column_stack((shape * measured[:, None], bands))


def read_track(path):
    samples, rate = sf.read(path, always_2d=True)
    if rate < 16_000:
        raise ValueError(f"{path} must have a sample rate of at least 16 kHz")
    if len(samples) / rate < WINDOW / RATE:
        raise ValueError(f"{path} must contain at least 64 ms of audio")
    if not np.isfinite(samples).all():
        raise ValueError(f"{path} contains non-finite samples")
    duration = len(samples) / rate
    near_full_scale = float(np.mean(np.abs(samples) >= 0.999))
    if rate != RATE:
        divisor = math.gcd(RATE, rate)
        samples = resample_poly(samples, RATE // divisor, rate // divisor, axis=0)

    frames = np.lib.stride_tricks.sliding_window_view(samples, WINDOW, axis=0)[::HOP]
    fft_window = np.hanning(WINDOW)
    rms_window = np.hanning(RMS_WINDOW)
    rms_window /= rms_window.sum()
    rms_start = (WINDOW - RMS_WINDOW) // 2
    measured, filters = spectral_filters()
    levels = []
    spectra = []
    # Average channel power so opposite stereo polarities cannot cancel a voice.
    for start in range(0, len(frames), 256):
        block = frames[start : start + 256]
        middle = block[..., rms_start : rms_start + RMS_WINDOW]
        rms_power = middle**2 @ rms_window - (middle @ rms_window) ** 2
        levels.append(10 * np.log10(np.maximum(rms_power.mean(axis=1), 1e-12)))

        power = (np.abs(np.fft.rfft(block * fft_window)) ** 2).mean(axis=1)
        total = power[:, measured].sum(axis=1, keepdims=True)
        shares = (power @ filters) / np.maximum(total, 1e-30)
        spectra.append(10 * np.log10(np.maximum(shares, 1e-5)))
    spectrum = np.concatenate(spectra)
    return Track(
        duration=duration,
        near_full_scale=near_full_scale,
        level=np.concatenate(levels),
        envelope=spectrum[:, : -len(BANDS)],
        bands=spectrum[:, -len(BANDS) :],
    )


def relative_level(level, indices):
    # Indices always describe a contiguous interval. Drop missing frames before
    # finding the level anchor, then preserve their places as silence.
    region = level[max(0, indices[0]) : max(0, indices[-1] + 1)]
    relative = np.full(len(indices), ACTIVITY_DB, dtype=float)
    if not region.size or region.max() < SILENCE_DB:
        return relative
    strong = region[region >= region.max() + ACTIVITY_DB]
    anchor = np.quantile(strong, 0.95)
    available = (indices >= 0) & (indices < len(level))
    relative[available] = np.maximum(region - anchor, ACTIVITY_DB)
    return relative


def compare(reference, candidate, indices, reach):
    reference_level = relative_level(reference.level, indices)
    reference_active = reference_level > ACTIVITY_DB
    if np.count_nonzero(reference_active) < 3:
        raise ValueError("The reference needs at least three active frames in the passage")

    # Align using linear relative RMS so shared quiet gaps dominate less.
    reference_rms = 10 ** (reference_level / 20)
    offsets = sorted(range(-reach, reach + 1), key=abs)
    best_error = math.inf
    for offset in offsets:
        level = relative_level(candidate.level, indices + offset)
        error = np.mean(np.abs(reference_rms - 10 ** (level / 20)))
        if error < best_error - 1e-6:
            best_error = error
            shift = offset
            aligned_level = level

    aligned = indices + shift
    available = (aligned >= 0) & (aligned < len(candidate.level))
    candidate_active = aligned_level > ACTIVITY_DB
    both_active = reference_active & candidate_active
    any_active = reference_active | candidate_active
    coverage = float(available.mean())
    active_overlap = float(both_active.sum() / any_active.sum())
    warnings = []
    if reach and abs(shift) == reach:
        warnings.append("Offset reached the alignment limit")
    if abs(candidate.duration - reference.duration) > max(0.15, 0.05 * reference.duration):
        warnings.append("File durations differ")
    if coverage < 0.95:
        warnings.append("Candidate is missing audio in part of the passage")
    if active_overlap < 0.70:
        warnings.append("Low active overlap. Check timing before interpreting spectra")
    if candidate.near_full_scale:
        warnings.append("Candidate contains near-full-scale samples. Check for clipping")

    envelope_mae = None
    band_deltas = None
    if both_active.sum() >= 3:
        ref_frames, cand_frames = indices[both_active], aligned[both_active]
        envelope_delta = candidate.envelope[cand_frames] - reference.envelope[ref_frames]
        envelope_mae = float(np.mean(np.abs(envelope_delta)))
        band_delta = (candidate.bands[cand_frames] - reference.bands[ref_frames]).mean(axis=0)
        band_deltas = dict(zip(BANDS, map(float, band_delta)))
    else:
        warnings.append("Too few jointly active frames for a spectral comparison")

    return {
        "duration_s": candidate.duration,
        "near_full_scale_fraction": candidate.near_full_scale,
        "candidate_shift_ms": shift * HOP_MS,
        "passage_coverage": coverage,
        "active_overlap": active_overlap,
        "joint_active_frames": int(both_active.sum()),
        "relative_rms_mae_db": float(np.abs(aligned_level - reference_level)[any_active].mean()),
        "spectral_envelope_mae_db": envelope_mae,
        "candidate_band_deltas_db": band_deltas,
        "warnings": warnings,
    }


def print_report(report):
    print(f"Reference  {report['reference']} ({report['reference_duration_s']:.3f} s)")
    start, end = report["passage_s"]
    print(f"Passage  {start:.3f}–{end:.3f} s")
    if report["reference_near_full_scale_fraction"]:
        print("Reference contains near-full-scale samples. Check for clipping.")
    for result in report["candidates"]:
        print(f"\n{result['path']} ({result['duration_s']:.3f} s)")
        print(
            f"  Candidate offset  {result['candidate_shift_ms']:+d} ms "
            f"({result['passage_coverage']:.0%} passage coverage)"
        )
        print(
            f"  Active overlap    {result['active_overlap']:.0%} "
            f"({result['joint_active_frames']} jointly active frames)"
        )
        print(f"  RMS dynamics MAE  {result['relative_rms_mae_db']:.2f} dB")
        envelope = result["spectral_envelope_mae_db"]
        if envelope is not None:
            print(f"  FFT envelope MAE  {envelope:.2f} dB")
            for band, delta in result["candidate_band_deltas_db"].items():
                print(f"    {band:<14} {delta:+.2f} dB")
        for warning in result["warnings"]:
            print(f"  {warning}")


def main():
    parser = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter
    )
    parser.add_argument("reference", type=Path)
    parser.add_argument("candidates", nargs="+", type=Path)
    parser.add_argument("--start", type=float, default=0, help="Passage start in seconds")
    parser.add_argument("--end", type=float, help="Passage end in seconds")
    parser.add_argument(
        "--max-shift-ms",
        type=int,
        default=120,
        help="Maximum offset in 10 ms steps (0 disables alignment, default 120 ms)",
    )
    parser.add_argument("--json", action="store_true", help="Print a machine-readable report")
    options = parser.parse_args()
    if not 0 <= options.max_shift_ms <= 1000:
        parser.error("--max-shift-ms must be between 0 and 1000")
    reach = options.max_shift_ms // HOP_MS

    try:
        reference = read_track(options.reference)
        end = reference.duration if options.end is None else options.end
        if not 0 <= options.start < end <= reference.duration:
            raise ValueError("Passage bounds must be inside the reference WAV")
        first = math.ceil(round(options.start * RATE) / HOP)
        stop = (round(end * RATE) - WINDOW) // HOP + 1
        indices = np.arange(first, stop)
        if len(indices) < 3:
            raise ValueError("The passage needs room for at least three 64 ms frames")
        candidates = [
            {"path": str(path), **compare(reference, read_track(path), indices, reach)}
            for path in options.candidates
        ]
    except (OSError, ValueError, sf.LibsndfileError) as error:
        parser.exit(1, f"Could not compare voices. {error}\n")
    report = {
        "reference": str(options.reference),
        "reference_duration_s": reference.duration,
        "reference_near_full_scale_fraction": reference.near_full_scale,
        "passage_s": [options.start, end],
        "candidates": candidates,
    }
    if options.json:
        print(json.dumps(report, indent=2))
    else:
        print_report(report)
    return int(any(item["spectral_envelope_mae_db"] is None for item in candidates))


if __name__ == "__main__":
    raise SystemExit(main())

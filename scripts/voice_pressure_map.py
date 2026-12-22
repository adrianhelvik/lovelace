#!/usr/bin/env -S uv run --script
# /// script
# requires-python = ">=3.12,<3.14"
# dependencies = ["numpy==2.5.5", "praat-parselmouth==0.4.7"]
# ///
"""Hear what happens when one fixed vocal shape sings at new pitches and pressures.

Read a saved voice-motion-v1 performance. Select a sound by its time in the
audible replay. Export a standalone HTML instrument or the underlying JSON.
"""

import argparse
import base64
import json
import subprocess
from pathlib import Path

import numpy as np
import parselmouth

from voice_motion import HOP, MAXIMUM, MINIMUM, NAMES, RATE, RESPONSE, Renderer, read_motion

SEMITONES = tuple(range(-8, 9))
PRESSURE_OFFSETS = np.array([-400., -200., 0., 200., 400.])
IMPULSE_RATE = 48_000
IMPULSE_SAMPLES = 4096
FFT_CENTER = .390
FFT_LENGTH = .120
RESPONSE_HZ = np.arange(0., 8001., 10.)
PLAYBACK_SAMPLES = int(.72 * RATE)
ATTACK_START = .035
ATTACK_END = .115
RISE_TIME = .050
RETURN_TIME = .070
HOLD_TIME = .020
PREPARATION = RISE_TIME + HOLD_TIME + RETURN_TIME
RELEASE_START = .580
RELEASE_END = .675
STEADY_START = .235
STEADY_END = .540
HEARING_FLOOR_DBFS = -56.
PITCH_TOLERANCE_CENTS = 50.
LATE_ONSET = .115
CELL_STATUSES = ("stable", "late_onset", "unstable_pitch", "unvoiced", "silent")
PRESSURE = NAMES.index("pressure_pa")
PITCH = NAMES.index("pitch_hz")
VELUM = NAMES.index("velum_mm2")
ADDUCTION = NAMES.index("adduction_fraction")


def _db(amplitude):
    return 20. * np.log10(np.maximum(abs(amplitude), 1e-9))


def _ramp(x):
    x = np.clip(x, 0., 1.)
    return x * x * (3. - 2. * x)


def _drive(time, pressure, boost_pa):
    release = _ramp((RELEASE_END - time) / (RELEASE_END - RELEASE_START))
    elapsed = time - ATTACK_START
    if boost_pa is None:
        return pressure * (_ramp(elapsed / (ATTACK_END - ATTACK_START)) * release)

    # Sample PressurePreparation on the same audible clock as direct attacks.
    # Compare like for like once the pressure has returned to its target.
    if not 0. <= boost_pa <= 400.:
        raise ValueError("attack boost must be from 0 to 400 Pa")
    peak = np.where(pressure > 0., np.minimum(pressure + boost_pa, MAXIMUM[PRESSURE]), 0.)
    rise = peak * _ramp(elapsed / RISE_TIME)
    recover = pressure + (peak - pressure) * _ramp((PREPARATION - elapsed) / RETURN_TIME)
    return np.where(elapsed < RISE_TIME, rise, recover) * release


def _attacks(row, boost_pa=None):
    # Shift the pressure grid as a whole near an endpoint. Clipping each
    # pressure separately would produce duplicate cells at the same pressure.
    center = float(np.clip(row[PRESSURE], MINIMUM[PRESSURE] - PRESSURE_OFFSETS[0],
                          MAXIMUM[PRESSURE] - PRESSURE_OFFSETS[-1]))
    pressures = center + PRESSURE_OFFSETS
    raw_pitch = float(row[PITCH]) * np.exp2(np.array(SEMITONES) / 12.)
    pitches = np.clip(raw_pitch, MINIMUM[PITCH], MAXIMUM[PITCH])
    frames = (PLAYBACK_SAMPLES + RESPONSE + HOP - 1) // HOP
    time = (np.arange(frames) * HOP - RESPONSE) / RATE
    poses = np.broadcast_to(row, (len(pressures) * len(pitches), frames, len(row))).copy()
    poses[:, :, PITCH] = np.tile(pitches, len(pressures))[:, None]
    poses[:, :, PRESSURE] = _drive(time, np.repeat(pressures, len(pitches))[:, None], boost_pa)
    return poses, pressures, raw_pitch, center


def _response(executable, row, profile):
    geometry = " ".join(format(float(x), ".9g") for x in row[:VELUM]) + "\n"
    command = [str(Path(executable).resolve()), profile or "1", str(float(row[VELUM])), str(IMPULSE_SAMPLES)]
    try:
        process = subprocess.run(command, input=geometry.encode("ascii"), capture_output=True, timeout=10)
    except (OSError, subprocess.TimeoutExpired) as error:
        raise RuntimeError(f"could not run voice_tract_impulse: {error}") from error
    if process.returncode:
        reason = process.stderr.decode("utf-8", errors="replace").splitlines()
        raise RuntimeError(f"voice_tract_impulse failed: {reason[0] if reason else process.returncode}")
    if len(process.stdout) != 12 * IMPULSE_SAMPLES:
        raise RuntimeError("voice_tract_impulse returned an incorrect response length")
    impulse = np.frombuffer(process.stdout, "<f4").reshape(-1, 3)
    if not np.isfinite(impulse).all():
        raise RuntimeError("voice_tract_impulse returned nonfinite samples")
    size = 16_384
    bins = np.fft.rfftfreq(size, 1. / IMPULSE_RATE)
    spectrum = np.fft.rfft(impulse, n=size, axis=0)

    def trace(values):
        return np.round(np.interp(RESPONSE_HZ, bins, _db(values)), 3).tolist()

    return {
        "frequency_hz": RESPONSE_HZ.astype(int).tolist(),
        "lips_db": trace(spectrum[:, 0]),
        "nose_db": trace(spectrum[:, 1]),
        "walls_db": trace(spectrum[:, 2]),
        "combined_db": trace(spectrum.sum(axis=1)),
    }


def _harmonic_balance(wave, times, pitch, voiced):
    half = int(.038 * RATE)
    size = 2 * half
    hann = np.hanning(size)
    centers = np.array([.285, .390, .495])
    windows = (abs(times[None, :] - centers[:, None]) <= half / RATE)
    safe = np.array([np.count_nonzero(m & voiced) / max(1, np.count_nonzero(m)) >= .85 for m in windows])
    if not safe.any():
        return None, 0
    samples = np.arange(len(wave)) / RATE
    frequency = np.interp(samples, times[voiced], pitch[voiced])
    phase = np.cumsum(frequency) * (2 * np.pi / RATE)
    offsets = np.arange(-half, half)
    block = np.rint(centers[safe] * RATE).astype(int)[:, None] + offsets
    signal = wave[block]
    signal = hann * (signal - signal.mean(axis=1, keepdims=True))
    rotation = np.exp(-1j * phase[block][:, None, :] * np.array([1., 2.])[None, :, None])
    magnitude = 2. * abs(np.einsum("bht,bt->bh", rotation, signal)) / hann.sum()
    measured = magnitude[:, 0] > 1e-6
    if not measured.any():
        return None, 0
    return float(np.median((_db(magnitude[:, 1]) - _db(magnitude[:, 0]))[measured])), int(measured.sum())


def _steady_spectrum(wave):
    # With 12,000 FFT points the 10 Hz display grid falls on every fifth
    # bin. The Hann window, not zero padding, sets the spectral resolution.
    half = round(FFT_LENGTH * RATE / 2)
    center = round(FFT_CENTER * RATE)
    grain = wave[center - half:center + half].astype(float)
    tapered = (grain - grain.mean()) * np.hanning(len(grain))
    magnitude = abs(np.fft.rfft(tapered, n=RATE // 2))
    band = magnitude[:int(RESPONSE_HZ[-1] / 2) + 1]
    peak = band.max()
    if peak <= 1.e-9:
        return None
    db = _db(band[RESPONSE_HZ.astype(int) // 2] / peak)
    return np.round(np.maximum(db, -90.), 1).tolist()


def _measure(wave, requested_hz):
    middle = wave[round(STEADY_START * RATE):round(STEADY_END * RATE)]
    rms = float(_db(np.sqrt(np.mean(middle.astype(float) ** 2))))
    contour = parselmouth.Sound(wave, RATE).to_pitch_ac(
        time_step=.005, pitch_floor=30., pitch_ceiling=2500., silence_threshold=.025,
    )
    frequency = contour.selected_array["frequency"]
    times = contour.x1 + contour.dx * np.arange(contour.nx)
    centers = np.rint(times * RATE).astype(int)
    half = int(.012 * RATE)
    energy = np.hstack((0., np.cumsum(wave.astype(float) ** 2)))
    left = (centers - half).clip(0, len(wave))
    right = (centers + half).clip(0, len(wave))
    local_rms = np.sqrt(np.maximum(0., (energy[right] - energy[left]) / np.maximum(1, right - left)))
    voiced = (frequency > 0.) & (_db(local_rms) >= HEARING_FLOOR_DBFS)
    cents = 1200. * np.log2(frequency.clip(1.) / requested_hz)
    steady = (times >= STEADY_START) & (times < STEADY_END)
    if not steady.any():
        raise RuntimeError("the measured pitch clock does not cover the steady window")
    stable = steady & voiced
    count = int(steady.sum())
    covered = float(np.count_nonzero(stable & (abs(cents) <= PITCH_TOLERANCE_CENTS)) / count)
    voiced_coverage = float(np.count_nonzero(stable) / count)
    detected = voiced & (times >= ATTACK_START) & (times < RELEASE_START)

    def onset_time(mask):
        starts = np.flatnonzero(mask[:-2] & mask[1:-1] & mask[2:])
        return float(times[starts[0]] - ATTACK_START) if len(starts) else None

    onset = onset_time(detected)
    tuned_onset = onset_time(detected & (abs(cents) <= PITCH_TOLERANCE_CENTS))
    h2_h1, windows = _harmonic_balance(wave, times, frequency, voiced)
    spread = float(np.ptp(np.percentile(cents[stable], [10., 90.]))) if stable.any() else None
    if rms < HEARING_FLOOR_DBFS:
        status = "silent"
    elif voiced_coverage < .30:
        status = "unvoiced"
    elif covered < .80 or spread is None or spread > 55.:
        status = "unstable_pitch"
    elif tuned_onset is None or tuned_onset > LATE_ONSET:
        status = "late_onset"
    else:
        status = "stable"
    return {
        "status": status,
        "measured_hz": float(np.median(frequency[stable])) if stable.any() else None,
        "median_abs_cents": float(np.median(abs(cents[stable]))) if stable.any() else None,
        "pitch_spread_cents": spread,
        "coverage": covered,
        "voiced_coverage": voiced_coverage,
        "onset_ms": onset * 1000. if onset is not None else None,
        "tuned_onset_ms": tuned_onset * 1000. if tuned_onset is not None else None,
        "rms_dbfs": rms,
        "h2_h1_db": h2_h1,
        "harmonic_windows": windows,
        "spectrum_db": _steady_spectrum(wave) if status != "silent" else None,
    }


def build_map(motion_path, *, at, renderer, impulse, boost_pa=None):
    """Build a version-1 JSON-ready map. Cell order is pressure, then semitone.

    `at` is audible time in seconds. Audio is 0.72 s PCM16LE mono at 24 kHz
    per cell. All clips share one gain. Measurements use the original replay.
    A boost of 0–400 Pa selects the short prepared attack.
    `coverage` and `voiced_coverage` range from zero to one.
    """
    return _maps(motion_path, at, renderer, impulse, [boost_pa])[0]


def _maps(motion_path, at, renderer, impulse, boosts):
    """Render all attacks for one shape with a shared playback gain."""
    motion, samples, profile = read_motion(Path(motion_path))
    at = float(at)
    if not 0. <= at < samples / RATE:
        raise ValueError("map time must be inside the audible motion")
    index = min(len(motion) - 1, int((at * RATE + RESPONSE) / HOP + .5))
    row = motion[index]
    attacks = [_attacks(row, boost) for boost in boosts]
    response = _response(impulse, row, profile)
    player = Renderer(Path(renderer), profile, PLAYBACK_SAMPLES)
    sounds = [player.batch(poses) for poses, *_ in attacks]
    peak = max(float(np.max(abs(wave))) for wave in sounds)
    gain = min(1., .92 / peak) if peak > 0. else 1.
    return [
        _describe(at, index, row, profile, response, attack, wave, gain, boost)
        for attack, wave, boost in zip(attacks, sounds, boosts, strict=True)
    ]


def _describe(at, index, row, profile, response, attack, wave, gain, boost):
    poses, pressures, raw_pitch, center = attack
    end = ATTACK_END if boost is None else ATTACK_START + PREPARATION
    packed = np.rint(wave * (gain * 32767.)).astype("<i2")
    cells = []
    for i, (rendered, pcm) in enumerate(zip(wave, packed, strict=True)):
        p, q = divmod(i, len(SEMITONES))
        requested_hz = float(poses[i, 0, PITCH])
        unclamped_hz = float(raw_pitch[q])
        cells.append({
            "semitones": SEMITONES[q],
            "pressure_pa": float(pressures[p]),
            "unclamped_pressure_pa": float(row[PRESSURE] + PRESSURE_OFFSETS[p]),
            "requested_hz": requested_hz,
            "unclamped_hz": unclamped_hz,
            "pitch_clamped": not float(MINIMUM[PITCH]) <= unclamped_hz <= float(MAXIMUM[PITCH]),
            **_measure(rendered, requested_hz),
            "pcm16_base64": base64.b64encode(pcm.tobytes()).decode("ascii"),
        })
    return {
        "version": 1,
        "sample_rate": RATE,
        "sample_count": PLAYBACK_SAMPLES,
        "playback_gain": gain,
        "status_values": list(CELL_STATUSES),
        "coverage_scale": [0., 1.],
        "bounds": {"pitch_hz": [float(MINIMUM[PITCH]), float(MAXIMUM[PITCH])],
                   "pressure_pa": [float(MINIMUM[PRESSURE]), float(MAXIMUM[PRESSURE])]},
        "clock": {"attack_start_ms": 1000. * ATTACK_START, "attack_end_ms": round(1000. * end),
                  "steady_start_ms": 1000. * STEADY_START, "steady_end_ms": 1000. * STEADY_END,
                  "release_start_ms": 1000. * RELEASE_START, "release_end_ms": 1000. * RELEASE_END},
        **({"preparation": {"boost_pa": float(boost), "rise_ms": 1000. * RISE_TIME,
                            "hold_ms": 1000. * HOLD_TIME, "return_ms": 1000. * RETURN_TIME}} if boost is not None else {}),
        "source": {
            "at_s": at,
            "row": index,
            "row_time_s": index * HOP / RATE,
            "row_audible_time_s": (index * HOP - RESPONSE) / RATE,
            "profile": profile,
            "pitch_hz": float(row[PITCH]),
            "pressure_pa": float(row[PRESSURE]),
            "pressure_grid_center_pa": center,
            "pressure_center_clamped": center != float(row[PRESSURE]),
            "oral_areas_mm2": row[:VELUM].astype(float).tolist(),
            "velum_mm2": float(row[VELUM]),
            "adduction": float(row[ADDUCTION]),
        },
        "axes": {"semitones": list(SEMITONES), "pressure_pa": pressures.tolist()},
        "fft": {"center_ms": 1000. * FFT_CENTER, "duration_ms": 1000. * FFT_LENGTH},
        "response": response,
        "cells": cells,
    }


def export(maps, output):
    """Write a listening page with one or more named maps. JSON holds a single map."""
    if not maps:
        raise ValueError("supply at least one map")
    suffix = output.suffix.lower()
    if suffix == ".html":
        template = Path(__file__).with_suffix(".html").read_text(encoding="utf-8")
        data = [{"name": label, "map": data} for label, data in maps]
        payload = json.dumps(data, ensure_ascii=True, separators=(",", ":"), allow_nan=False)
        document = template.replace("/* DATA */", payload.replace("<", "\\u003c"), 1)
    elif suffix == ".json" and len(maps) == 1:
        document = json.dumps(maps[0][1], allow_nan=False, separators=(",", ":")) + "\n"
    else:
        raise ValueError("use .html for one or more maps or .json for a single map")
    with output.open("x", encoding="utf-8") as stream:
        stream.write(document)


def main(argv=None):
    parser = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter,
    )
    parser.add_argument("motion", type=Path, help="motion.tsv from a physical voice fit")
    parser.add_argument("--at", type=float, required=True, action="append",
                        help="audible time in seconds (repeat to compare shapes in HTML)")
    parser.add_argument("--renderer", type=Path, required=True, help="voice_mirror executable")
    parser.add_argument("--impulse", type=Path, required=True, help="voice_tract_impulse executable")
    parser.add_argument("--output", type=Path, required=True, help="new .html or .json file")
    parser.add_argument("--prepare-pa", type=float,
                        help="boost the attack by 0–400 Pa. HTML also includes the direct comparison")
    args = parser.parse_args(argv)
    if args.output.exists():
        parser.error(f"output already exists: {args.output}")
    if args.output.suffix.lower() == ".json" and len(args.at) != 1:
        parser.error("specify exactly one --at time for JSON")
    if args.output.suffix.lower() not in (".html", ".json"):
        parser.error("expected .html or .json output")
    try:
        maps = []
        compare = args.prepare_pa is not None and args.output.suffix.lower() == ".html"
        boosts = [None, args.prepare_pa] if compare else [args.prepare_pa]
        for at in args.at:
            label = f"{args.motion.stem} · {at:g} s"
            results = _maps(args.motion, at, args.renderer, args.impulse, boosts)
            for data, boost in zip(results, boosts, strict=True):
                suffix = "Direct" if boost is None else f"Prepared +{boost:g} Pa"
                maps.append((f"{label} · {suffix}" if compare else label, data))
        export(maps, args.output)
    except (OSError, RuntimeError, ValueError) as exc:
        parser.error(str(exc))


if __name__ == "__main__":
    main()

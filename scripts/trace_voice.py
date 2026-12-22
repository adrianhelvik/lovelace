#!/usr/bin/env -S uv run --script
# /// script
# requires-python = ">=3.12,<3.14"
# dependencies = ["numpy==2.5.5", "scipy==1.18.1", "soundfile==0.14.0", "praat-parselmouth==0.4.7"]
# ///
"""Turn a dry voice recording into editable movements of the physical instrument.

Fit can start with the movement observer, physical postures or the streaming controller.
Render needs only motion.tsv and the voice_mirror executable.
"""

import argparse
import hashlib
import json
import math
import os
import sys
import tempfile
from pathlib import Path

if __name__ == "__main__":
    for variable in ("OPENBLAS_NUM_THREADS", "VECLIB_MAXIMUM_THREADS", "OMP_NUM_THREADS"):
        os.environ[variable] = "1"

import numpy as np
import soundfile as sf
from scipy.io import wavfile
from scipy.signal import resample_poly

from voice_inversion import GAINS, PITCH, Inversion
from voice_motion import (
    HOP, MAX_SAMPLES, MIN_SAMPLES, NAMES, PROFILES, RATE, Renderer, encode_motion, read_motion,
)

MODEL = Path(__file__).resolve().parents[1] / "examples/voice/imitation/two-voices.model"
MAX_ITERATIONS = 20
MAX_JOBS = 4
CURVE_FIELDS = {
    "semitones": (-24., 24.),
    "gain_db": (-60., 18.),
    "pressure_ratio": (0., 2.),
}


def load_audio(path):
    """Read one mono voice, preserving the relative levels within a take."""
    with sf.SoundFile(path) as audio:
        if audio.channels != 1:
            raise ValueError("expected one mono voice recording")
        rate = audio.samplerate
        if not 8000 <= rate <= 192000:
            raise ValueError("expected a sample rate from 8 to 192 kHz")
        if not MIN_SAMPLES * rate <= len(audio) * RATE <= MAX_SAMPLES * rate:
            raise ValueError("the recording must last from 0.05 to 20 seconds")
        signal = audio.read(dtype="float64")
        if len(signal) != len(audio) or not np.isfinite(signal).all():
            raise ValueError("incomplete or nonfinite audio")

    if rate != RATE:
        factor = math.gcd(rate, RATE)
        signal = resample_poly(signal, RATE // factor, rate // factor)
    peak = np.max(abs(signal))
    rms = np.sqrt(np.mean(signal ** 2))
    if rms < 1e-7:
        raise ValueError("the recording is silent")
    # Protect headroom and lift quiet microphones above the observer's gate.
    gain = min(1. / peak, max(1., .05 / rms))
    return (signal * gain).astype(np.float32), float(gain)


def curve_values(path, frames, samples):
    """Interpolate written performance changes on the original time axis."""
    with path.open("rb") as stream:
        text = stream.read(256 * 1024 + 1)
    if len(text) > 256 * 1024:
        raise ValueError("the movement curve is too large")
    lines = text.decode("utf-8").splitlines()
    columns = lines[0].split("\t") if lines else []
    if (len(columns) < 2 or columns[0] != "seconds" or len(set(columns)) != len(columns)
            or not set(columns[1:]) <= CURVE_FIELDS.keys()):
        raise ValueError("the curve needs seconds and one or more of " + ", ".join(CURVE_FIELDS))
    rows = [row.split("\t") for row in lines[1:]]
    if not rows or any(len(row) != len(columns) for row in rows):
        raise ValueError("the curve must contain complete tab-separated rows")
    matrix = np.array(rows, dtype=float)
    if not np.isfinite(matrix).all():
        raise ValueError("curve values must be finite")
    time = matrix[:, 0]
    if time[0] < 0. or time[-1] > samples / RATE or np.any(np.diff(time) <= 0.):
        raise ValueError("curve times must increase and stay inside the recording")
    clock = np.arange(frames) * HOP / RATE
    result = {}
    for column, name in enumerate(columns[1:], 1):
        low, high = CURVE_FIELDS[name]
        values = matrix[:, column]
        if np.any((values < low) | (values > high)):
            raise ValueError(f"{name} must be between {low} and {high}")
        result[name] = np.interp(clock, time, values)
    return result


def perform(controls, transpose, curve):
    """Bend the melody, change support and shape dynamics on the movement stream."""
    shift = transpose + curve.get("semitones", np.zeros(len(controls)))
    if not np.all(np.isfinite(shift) & (abs(shift) <= 24.)):
        raise ValueError("total pitch shift must be within two octaves")
    ratio = np.exp2(shift / 12.)
    result = controls.copy()
    result[:, PITCH] *= ratio
    # Same register compensation used by the live observer.
    result[:, GAINS.start] *= ratio ** -1.09
    if "gain_db" in curve:
        result[:, GAINS] *= 10. ** (curve["gain_db"][:, None] / 20.)
    if "pressure_ratio" in curve:
        result[:, NAMES.index("pressure_pa")] *= curve["pressure_ratio"]
    return result


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def write_wave(path, samples):
    with path.open("xb") as stream:
        # Avoid timestamped PEAK chunks. Replaying a take should reproduce
        # the SHA-256 digest in the fit report, down to the WAV header.
        wavfile.write(stream, RATE, np.asarray(samples, dtype=np.float32))


def publish(folder, destination):
    """Reserve a new output directory before publishing the verified files."""
    destination.mkdir()
    published = []
    try:
        for source in folder.iterdir():
            target = destination / source.name
            os.link(source, target)
            published.append(target)
    except OSError:
        for path in published:
            path.unlink()
        if not any(destination.iterdir()):
            destination.rmdir()
        raise


def fit(source, destination, executable, model=None, *, profile=None, scale=None,
        iterations=6, jobs=2, progress=None, initial="observer", passes=None,
        timing=None, pitch_track="standard", frication=False):
    """Initialize and improve one motion trajectory, checking replay from disk."""
    if initial not in ("observer", "geometry", "stream"):
        raise ValueError("initialization must be observer, geometry or stream")
    if initial != "observer" and (model is not None or scale is not None):
        raise ValueError("--model and --analysis-scale are only for observer initialization")
    if not isinstance(frication, (bool, np.bool_)):
        raise ValueError("frication must be a boolean")
    if initial == "stream":
        passes = 2 if passes is None else passes
        timing = "standard" if timing is None else timing
    elif passes is not None or timing is not None:
        raise ValueError("--passes and --timing require --initial stream")
    elif frication:
        raise ValueError("--frication requires --initial stream")
    if pitch_track not in ("standard", "singing"):
        raise ValueError("expected standard or singing pitch analysis")
    if pitch_track == "singing" and not iterations:
        raise ValueError("--pitch-track singing requires at least one fit iteration")
    if destination.exists() or destination.is_symlink():
        raise ValueError(f"{destination} already exists")
    if not 0 <= iterations <= MAX_ITERATIONS or not 1 <= jobs <= MAX_JOBS:
        raise ValueError(f"expected 0–{MAX_ITERATIONS} iterations and 1–{MAX_JOBS} jobs")
    reference, gain = load_audio(source)
    renderer = Renderer(executable, profile, len(reference))
    inputs = {"renderer": renderer.executable}
    if initial == "observer":
        inputs["model"] = MODEL if model is None else model
        scale = 1. if scale is None else scale
    hashes = {name: digest(path) for name, path in inputs.items()}
    if initial == "geometry":
        from voice_geometry import initialize

        captured = initialize(reference, renderer)
    elif initial == "stream":
        captured = renderer.follow(reference, passes, timing=timing, frication=frication)
    else:
        captured = renderer.capture(reference, inputs["model"], scale)
    if iterations:
        solver = Inversion(renderer, reference, captured, pitch_track=pitch_track)
        best, history = solver.solve(iterations, jobs, progress)
        controls, wave = best.controls, best.wave
        starting_wave = solver.initial.wave
    else:
        controls = captured
        starting_wave = wave = renderer.render(captured)
        history = []
    if not np.any(wave):
        raise ValueError("no sound from the physical instrument")

    destination.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=destination.parent) as scratch:
        folder = Path(scratch)
        motion = folder / "motion.tsv"
        motion.write_bytes(encode_motion(controls, len(reference), profile))
        restored, count, body = read_motion(motion)
        replay = Renderer(executable, body, count).render(restored)
        if not np.array_equal(replay, wave):
            raise RuntimeError("the saved movements did not reproduce the selected waveform")
        if hashes != {name: digest(path) for name, path in inputs.items()}:
            raise RuntimeError("the renderer or observer changed during fitting")
        for label, samples in (("reference", reference), ("start", starting_wave), ("physical", wave)):
            write_wave(folder / f"{label}.wav", samples)
        metrics = {
            "reference_voice": source.stem or "Recording",
            "rate": RATE,
            "samples": len(reference),
            "input_gain": gain,
            "output_profile": profile or "generic",
            "initialization": initial,
            **({"analysis_scale": scale} if initial == "observer" else {}),
            **({"correction_passes": int(passes), "timing": timing} if initial == "stream" else {}),
            **({"frication": True} if frication else {}),
            "iterations": iterations,
            **({"pitch_track": pitch_track} if pitch_track == "singing" else {}),
            "initial_error_db": history[0] if history else None,
            "prepared_error_db": history[1] if history else None,
            "iteration_errors_db": history[2:],
            "selected_error_db": min(history) if history else None,
            "sha256": {**hashes, **{p.name: digest(p) for p in sorted(folder.iterdir())}},
        }
        report = json.dumps(metrics, allow_nan=False, indent=2)
        (folder / "metrics.json").write_text(report + "\n", encoding="utf-8")
        publish(folder, destination)
    return metrics


def render(motion, destination, executable, *, transpose=0., curve=None, profile=None):
    """The gesture file is the sole source of the replayed performance."""
    if destination.exists() or destination.is_symlink():
        raise ValueError(f"{destination} already exists")
    controls, samples, body = read_motion(motion)
    if profile is not None:
        body = None if profile == "generic" else profile
    changes = curve_values(curve, len(controls), samples) if curve else {}
    renderer = Renderer(executable, body, samples)
    wave = renderer.render(perform(controls, transpose, changes))
    write_wave(destination, wave)


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="action", required=True)
    fitting = commands.add_parser("fit", help="capture and refine movements from an unaccompanied voice")
    fitting.add_argument("source", type=Path, help="mono audio, 0.05 to 20 seconds")
    fitting.add_argument("directory", type=Path, help="new directory for movements, measurements and audio")
    fitting.add_argument("--renderer", type=Path, required=True, help="voice_mirror executable")
    fitting.add_argument("--initial", choices=("observer", "geometry", "stream"), default="observer",
                         help="learned observer, physical postures or model-free stream")
    fitting.add_argument("--passes", type=int, choices=range(4),
                         help="bounded-delay corrections for --initial stream (default 2)")
    fitting.add_argument("--timing", choices=("standard", "responsive"),
                         help="lookahead for --initial stream (default standard)")
    fitting.add_argument("--frication", action="store_true",
                         help="refine strong oral frication for --initial stream")
    fitting.add_argument("--model", type=Path, help="PHYS49A model for observer initialization")
    fitting.add_argument("--profile", choices=PROFILES, help="physical anatomy for playback")
    fitting.add_argument("--analysis-scale", type=float, help="observer input formant scale, 0.65 to 1.45")
    fitting.add_argument("--iterations", type=int, default=6, help="refinement steps, 0 to replay the initial controls")
    fitting.add_argument("--pitch-track", choices=("standard", "singing"), default="standard",
                         help="check for higher sung notes masked by low-frequency noise")
    fitting.add_argument("--jobs", type=int, default=2, help="parallel renderer processes, 1 to 4")

    playback = commands.add_parser("render", help="play or reshape the saved movements")
    playback.add_argument("motion", type=Path, help="motion.tsv from a capture")
    playback.add_argument("destination", type=Path, help="new mono 24 kHz WAV")
    playback.add_argument("--renderer", type=Path, required=True, help="voice_mirror executable")
    playback.add_argument("--profile", choices=(*PROFILES, "generic"), help="override the stored anatomy")
    playback.add_argument("--transpose", type=float, default=0., help="change pitch by up to 24 semitones")
    playback.add_argument("--curve", type=Path, help="TSV with seconds and semitones, gain_db or pressure_ratio")
    args = parser.parse_args(argv)
    try:
        if args.action == "render":
            render(args.motion, args.destination, args.renderer, transpose=args.transpose,
                   curve=args.curve, profile=args.profile)
            return

        def progress(step, error):
            print(f"Step {step}/{args.iterations}    best error {error:.3f} dB", file=sys.stderr)

        metrics = fit(
            args.source, args.directory, args.renderer, args.model,
            profile=args.profile, scale=args.analysis_scale, iterations=args.iterations,
            jobs=args.jobs, progress=progress, initial=args.initial, passes=args.passes, timing=args.timing,
            pitch_track=args.pitch_track, frication=args.frication,
        )
        print(json.dumps(metrics, indent=2))
    except (OSError, RuntimeError, ValueError, np.linalg.LinAlgError) as error:
        parser.error(str(error))


if __name__ == "__main__":
    main()

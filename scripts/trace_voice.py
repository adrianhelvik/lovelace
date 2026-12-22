#!/usr/bin/env -S uv run --script
# /// script
# requires-python = ">=3.12,<3.14"
# dependencies = ["numpy==2.5.5", "scipy==1.18.1", "soundfile==0.14.0", "praat-parselmouth==0.4.7"]
# ///
"""Turn an IPA score or a dry voice recording into editable physical movements.

Score predicts movements from IPA and melody without a reference recording.
Listen captures movements from mono audio with the live listener model.

Fit can start with the movement observer, physical postures or the streaming controller.
Sustain refines the held notes of a finished fit using its saved reference and motion.
Shape edits a saved gesture and verifies its replay.
Shape and render need only motion.tsv and the voice_mirror executable.
"""

import argparse
import hashlib
import json
import math
import os
import sys
import tempfile
from dataclasses import asdict
from numbers import Real
from pathlib import Path

if __name__ == "__main__":
    for variable in ("OPENBLAS_NUM_THREADS", "VECLIB_MAXIMUM_THREADS", "OMP_NUM_THREADS"):
        os.environ[variable] = "1"

import numpy as np
import soundfile as sf
from scipy.io import wavfile
from scipy.signal import resample_poly

from voice_inversion import GAINS, PITCH, PITCH_TRACKS, Inversion
from voice_motion import (
    HOP, LISTENER_PROFILES, MAX_MOTION_BYTES, MAX_SAMPLES, MIN_SAMPLES, NAMES, PROFILES, RATE,
    Renderer, _listen_args, _poses, decode_motion, encode_motion, read_motion,
)

MODEL = Path(__file__).resolve().parents[1] / "examples/voice/imitation/two-voices.model"
LISTENER_MODEL = MODEL.with_name("listener.model")
MAX_ITERATIONS = 20
MAX_JOBS = 4
PITCH_TRACK_HELP = ("offline pitch analysis with masking checks for singing and additional "
                    "quiet-note recovery for dynamic")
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


def _read_curve(path):
    with path.open("rb") as stream:
        text = stream.read(256 * 1024 + 1)
    if len(text) > 256 * 1024:
        raise ValueError("the movement curve is too large")
    return text


def curve_values(path, frames, samples):
    """Interpolate written performance changes on the original time axis."""
    return _decode_curve(_read_curve(path), frames, samples)


def _decode_curve(text, frames, samples):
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


def save_fit(folder, destination, renderer, controls, wave, metrics, inputs, hashes):
    """Publish only after the on-disk motion and selected waveform agree."""
    motion = folder / "motion.tsv"
    motion.write_bytes(encode_motion(controls, renderer.samples, renderer.profile))
    restored, count, body = read_motion(motion)
    replay = Renderer(renderer.executable, body, count).render(restored)
    if not np.array_equal(np.asarray(replay, dtype=np.float32).view(np.uint32),
                          np.asarray(wave, dtype=np.float32).view(np.uint32)):
        raise RuntimeError("the saved movements did not reproduce the selected waveform")
    changed = [name for name, path in inputs.items() if hashes[name] != digest(path)]
    if changed:
        raise RuntimeError(f"{', '.join(changed)} changed while preparing the take")
    write_wave(folder / "physical.wav", wave)
    metrics["sha256"] = {**hashes, **{p.name: digest(p) for p in sorted(folder.iterdir())}}
    report = json.dumps(metrics, allow_nan=False, indent=2)
    (folder / "metrics.json").write_text(report + "\n", encoding="utf-8")
    publish(folder, destination)
    return metrics


def hold_options(balance_joins, refine_release):
    options = {"balance_joins": balance_joins, "refine_release": refine_release}
    for name, enabled in options.items():
        if not isinstance(enabled, (bool, np.bool_)):
            raise ValueError(f"{name} must be a boolean")
    return {name: True for name, enabled in options.items() if enabled}


def refine_take(renderer, reference, controls, wave, pitch_track, **options):
    from voice_sustain import refine_holds

    return refine_holds(renderer, reference, controls, wave, pitch_track=pitch_track, **options)


def read_fit_file(path, maximum):
    with path.open("rb") as stream:
        data = stream.read(maximum + 1)
    if len(data) > maximum:
        raise ValueError(f"{path.name} is too large for a voice fit")
    return data


def verified_fit_file(previous, folder, name, maximum, hashes):
    data = read_fit_file(previous / name, maximum)
    if hashlib.sha256(data).hexdigest() != hashes.get(name):
        raise ValueError(f"{name} does not match the previous fit's SHA-256")
    path = folder / name
    path.write_bytes(data)
    return path


def sustain(previous, destination, executable, *, pitch_track=None, balance_joins=False, refine_release=False):
    """Refine the held notes of a verified fit without initializing another motion."""
    if destination.exists() or destination.is_symlink():
        raise ValueError(f"{destination} already exists")
    options = hold_options(balance_joins, refine_release)
    report = read_fit_file(previous / "metrics.json", 1024 * 1024)
    report_hash = hashlib.sha256(report).hexdigest()
    prior = json.loads(report)
    if not isinstance(prior, dict) or not isinstance(prior.get("sha256"), dict):
        raise ValueError("the previous fit needs a SHA-256 manifest in metrics.json")
    prior_hashes = prior["sha256"]
    if pitch_track is None:
        pitch_track = prior.get("pitch_track", "standard")
    if pitch_track not in PITCH_TRACKS:
        raise ValueError("expected standard, singing or dynamic pitch analysis")
    name, gain = prior.get("reference_voice"), prior.get("input_gain")
    if not isinstance(name, str) or type(gain) not in (int, float) or not 0. < gain < math.inf:
        raise ValueError("the previous fit has invalid reference metadata")

    destination.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=destination.parent) as scratch:
        folder = Path(scratch)
        motion = verified_fit_file(previous, folder, "motion.tsv", MAX_MOTION_BYTES, prior_hashes)
        controls, samples, profile = read_motion(motion)
        body = profile or "generic"
        if (prior.get("rate") != RATE or prior.get("samples") != samples
                or prior.get("output_profile") != body):
            raise ValueError("metrics.json disagrees with the previous motion duration or profile")
        path = verified_fit_file(previous, folder, "reference.wav", 4 * MAX_SAMPLES + 65536, prior_hashes)
        with sf.SoundFile(path) as audio:
            if (audio.format not in ("WAV", "WAVEX", "RF64")
                    or (audio.samplerate, audio.frames, audio.channels) != (RATE, samples, 1)):
                raise ValueError("reference.wav must match the motion duration and be mono at 24 kHz")
            reference = audio.read(dtype="float32")
        if reference.shape != (samples,) or not np.isfinite(reference).all() or not np.any(reference):
            raise ValueError("the previous reference is silent, incomplete or nonfinite")

        renderer = Renderer(executable, profile, samples)
        inputs = {"renderer": renderer.executable}
        hashes = {"renderer": digest(renderer.executable)}
        wave = renderer.render(controls)
        start = folder / "start.wav"
        write_wave(start, wave)
        previous_wave_hash = prior_hashes.get("physical.wav")
        matches_previous = None if previous_wave_hash is None else digest(start) == previous_wave_hash
        controls, wave, details = refine_take(renderer, reference, controls, wave, pitch_track, **options)
        if not np.any(wave):
            raise ValueError("no sound from the physical instrument")
        if any(digest(previous / file) != expected for file, expected in (
            ("metrics.json", report_hash), ("motion.tsv", prior_hashes["motion.tsv"]),
            ("reference.wav", prior_hashes["reference.wav"]),
        )):
            raise RuntimeError("the previous fit changed during hold refinement")
        metrics = {
            "reference_voice": name, "rate": RATE, "samples": samples, "input_gain": gain,
            "output_profile": body, "initialization": "sustain", "iterations": 0,
            "pitch_track": pitch_track,
            "initial_error_db": None, "prepared_error_db": None, "iteration_errors_db": [],
            "selected_error_db": None,
            "hold_refinement": {
                "pitch_track": pitch_track, "previous_metrics_sha256": report_hash,
                "previous_physical_wav_matches": matches_previous, **options, "holds": details,
            },
        }
        return save_fit(folder, destination, renderer, controls, wave, metrics, inputs, hashes)


def fit(source, destination, executable, model=None, *, profile=None, scale=None,
        iterations=6, jobs=2, progress=None, initial="observer", passes=None,
        timing=None, pitch_track="standard", frication=False, aspirated_vowels=False, quiet_notes=False,
        refine_holds=False, balance_joins=False, refine_release=False):
    """Initialize and improve one motion trajectory, checking replay from disk."""
    if initial not in ("observer", "geometry", "stream"):
        raise ValueError("initialization must be observer, geometry or stream")
    if initial != "observer" and (model is not None or scale is not None):
        raise ValueError("--model and --analysis-scale are only for observer initialization")
    if not isinstance(frication, (bool, np.bool_)):
        raise ValueError("frication must be a boolean")
    if not isinstance(aspirated_vowels, (bool, np.bool_)):
        raise ValueError("aspirated_vowels must be a boolean")
    if not isinstance(quiet_notes, (bool, np.bool_)):
        raise ValueError("quiet_notes must be a boolean")
    if not isinstance(refine_holds, (bool, np.bool_)):
        raise ValueError("refine_holds must be a boolean")
    options = hold_options(balance_joins, refine_release)
    refine_holds = refine_holds or bool(options)
    if initial == "stream":
        passes = 2 if passes is None else passes
        timing = "standard" if timing is None else timing
    elif passes is not None or timing is not None:
        raise ValueError("--passes and --timing require --initial stream")
    elif frication:
        raise ValueError("--frication requires --initial stream")
    elif aspirated_vowels:
        raise ValueError("--aspirated-vowels requires --initial stream")
    elif quiet_notes:
        raise ValueError("--quiet-notes requires --initial stream")
    if pitch_track not in PITCH_TRACKS:
        raise ValueError("expected standard, singing or dynamic pitch analysis")
    if pitch_track != "standard" and not (iterations or refine_holds):
        raise ValueError(f"--pitch-track {pitch_track} requires fit iterations or --refine-holds")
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
        captured = renderer.follow(
            reference, passes, timing=timing, frication=frication, aspirated_vowels=aspirated_vowels,
            quiet_notes=quiet_notes,
        )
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
    selected_error = best.error if iterations else None
    refinement = {}
    if refine_holds:
        controls, wave, details = refine_take(renderer, reference, controls, wave, pitch_track, **options)
        refinement["hold_refinement"] = {
            "pitch_track": pitch_track, "before_error_db": selected_error, **options, "holds": details,
        }
        if iterations:
            selected_error = solver.performance(controls, wave).error
    if not np.any(wave):
        raise ValueError("no sound from the physical instrument")

    destination.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=destination.parent) as scratch:
        folder = Path(scratch)
        write_wave(folder / "reference.wav", reference)
        write_wave(folder / "start.wav", starting_wave)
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
            **({"aspirated_vowels": True} if aspirated_vowels else {}),
            **({"quiet_notes": True} if quiet_notes else {}),
            "iterations": iterations,
            **({"pitch_track": pitch_track} if pitch_track != "standard" else {}),
            "initial_error_db": history[0] if history else None,
            "prepared_error_db": history[1] if history else None,
            "iteration_errors_db": history[2:],
            "selected_error_db": selected_error,
            **refinement,
        }
        if iterations and pitch_track == "dynamic":
            metrics["quiet_notes_fit"] = solver.quiet_summary(controls, wave)
        save_fit(folder, destination, renderer, controls, wave, metrics, inputs, hashes)
    return metrics


def score(source, destination, planner, renderer, *, profile="af_heart", intonation=.86,
          timing=None, native_time=False, hold=False):
    """Perform IPA with a learned movement controller and a physical body."""
    from voice_coach import DEFAULT_MODEL, Coach
    from voice_score import MAX_SCORE_BYTES, load_durations, read_limited, timing_bytes

    if destination.exists() or destination.is_symlink():
        raise ValueError(f"{destination} already exists")
    inputs = {"planner": planner, "renderer": renderer, "coach": DEFAULT_MODEL}
    hashes = {name: digest(path) for name, path in inputs.items()}
    document = read_limited(source, MAX_SCORE_BYTES)
    lengths = load_durations(timing) if timing is not None else None
    text = document.decode("utf-8")
    clock = dict(timing=lengths, native_time=native_time, intonation=intonation)
    if hold:
        from voice_hold import plan_held

        take, holds = plan_held(Coach(), text, planner, profile, **clock)
    else:
        take = Coach().plan(text, planner, profile, **clock)
    body = Renderer(renderer, profile, take.score.samples)
    wave = body.render(take.controls)
    metrics = {
        "source": "ipa",
        "profile": profile,
        "sample_rate": RATE,
        "samples": body.samples,
        "phones": len(take.score.phones),
        "timing": "explicit" if lengths is not None else "native" if native_time else "learned",
        "intonation": float(intonation),
    }
    if hold:
        metrics["holds"] = [asdict(item) for item in holds]
    with tempfile.TemporaryDirectory(dir=destination.parent) as stage:
        folder = Path(stage)
        (folder / "score.tsv").write_bytes(document)
        (folder / "timing.txt").write_bytes(timing_bytes(take.score.durations))
        return save_fit(folder, destination, body, take.controls, wave, metrics, inputs, hashes)


def listen(source, destination, executable, model=LISTENER_MODEL, *, profile="af_heart", semitones=0.):
    """Capture an editable take from the live listener and verify its replay."""
    if destination.exists() or destination.is_symlink():
        raise ValueError(f"{destination} already exists")
    model = Path(model).resolve()
    command = _listen_args(profile, model, semitones)
    inputs = {"source": source.resolve(), "renderer": Path(executable).resolve(), "model": model}
    hashes = {name: digest(path) for name, path in inputs.items()}
    reference, gain = load_audio(inputs["source"])
    body = Renderer(inputs["renderer"], profile, len(reference))
    controls = body.listen(reference, model, semitones)
    wave = body.render(controls)
    metrics = {
        "reference_voice": source.stem or "Recording",
        "rate": RATE,
        "samples": body.samples,
        "input_gain": gain,
        "output_profile": profile,
        "initialization": "listen",
        "iterations": 0,
        "semitones": float(semitones),
        "command": [str(body.executable), *command],
    }
    destination.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=destination.parent) as stage:
        folder = Path(stage)
        write_wave(folder / "reference.wav", reference)
        return save_fit(folder, destination, body, controls, wave, metrics, inputs, hashes)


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


def nasal_mark(terminal_nasal):
    """Accept the phoneme and its onset as written on the command line."""
    phoneme, onset = terminal_nasal
    if isinstance(onset, (bool, np.bool_)):
        raise ValueError("set the nasal onset in seconds, for example 2.5925")
    try:
        return phoneme, float(onset)
    except (TypeError, ValueError, OverflowError) as error:
        raise ValueError("set the nasal onset in seconds, for example 2.5925") from error


def shape(motion, destination, executable, *, transpose=0., curve=None, retarget=False,
          terminal_nasal=None, vibrato=(), vibrato_support=None,
          vibrato_rate=None, vibrato_variation=None, vibrato_seed=None, vibrato_lead=None):
    """Edit the performance before shaping vibrato and its terminal nasal."""
    if destination.exists() or destination.is_symlink():
        raise ValueError(f"{destination} already exists")
    if not isinstance(retarget, bool):
        raise ValueError("retarget must be a boolean")
    if (not isinstance(transpose, Real) or isinstance(transpose, (bool, np.bool_))
            or not -24. <= transpose <= 24.):
        raise ValueError("transpose must be between -24 and 24 semitones")
    options = (vibrato_rate, vibrato_variation, vibrato_seed, vibrato_lead, vibrato_support)
    if not vibrato and any(value is not None for value in options):
        raise ValueError("vibrato settings require --vibrato START END CENTS")
    if vibrato_support is not None:
        from voice_vibrato import _number

        vibrato_support = _number(vibrato_support, 0., 1., "support strength")
    has_gesture = bool(vibrato) or terminal_nasal is not None
    if not has_gesture and not transpose and curve is None and not retarget:
        raise ValueError("supply --transpose, --curve, --vibrato or --terminal-nasal to shape the motion")

    source = read_fit_file(motion, MAX_MOTION_BYTES)
    original, samples, profile = decode_motion(source)
    curve_data = _read_curve(curve) if curve is not None else None
    changes = _decode_curve(curve_data, len(original), samples) if curve_data is not None else {}
    controls = perform(original, transpose, changes) if transpose or changes else original
    if retarget and np.array_equal(original[:, PITCH], controls[:, PITCH]):
        raise ValueError("--retarget requires a nonzero pitch edit from --transpose or --curve")
    if not has_gesture and np.array_equal(original, controls):
        raise ValueError("the transpose and curve do not change any movement commands")
    if not retarget:
        controls = _poses(controls, samples, 2)

    destination.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=destination.parent) as scratch:
        folder = Path(scratch)
        renderer = Renderer(executable, profile, samples)
        inputs = {"renderer": renderer.executable, "source_motion": motion}
        hashes = {"renderer": digest(renderer.executable), "source_motion": hashlib.sha256(source).hexdigest()}
        metrics = {"action": "shape", "rate": RATE, "samples": samples, "output_profile": profile or "generic"}
        if transpose:
            metrics["transpose_semitones"] = float(transpose)
        if curve_data is not None:
            inputs["source_curve"] = curve
            hashes["source_curve"] = hashlib.sha256(curve_data).hexdigest()
            metrics["curve_fields"] = list(changes)
        if retarget:
            from voice_pitch_edit import retarget_pitch

            dynamics = {name: values for name, values in changes.items() if name != "semitones"}
            anchor = perform(original, 0., dynamics)
            controls, receipt = retarget_pitch(renderer, anchor, controls)
            metrics["pitch_retarget"] = receipt

        if vibrato:
            from voice_vibrato import pitch_gesture
            from voice_vibrato_support import support_vibrato

            rate = 5.4 if vibrato_rate is None else vibrato_rate
            variation = .18 if vibrato_variation is None else vibrato_variation
            seed = 722 if vibrato_seed is None else vibrato_seed
            lead = .22 if vibrato_lead is None else vibrato_lead
            metrics["vibrato"] = []
            for start, end, cents in vibrato:
                edit = pitch_gesture(
                    renderer, controls, start, end, cents, rate=rate, variation=variation, seed=seed, lead=lead,
                )
                first, last = edit.changed
                note = {
                    "start_seconds": start, "end_seconds": end, "depth_cents": cents, "rate_hz": rate,
                    "variation": variation, "seed": seed, "lead_seconds": lead,
                    "first_changed_row": first, "last_changed_row": last,
                }
                if vibrato_support is None:
                    controls, wave = edit.controls, edit.wave
                else:
                    controls, wave, note["support"] = support_vibrato(
                        renderer, controls, edit.controls, edit.wave, start, end, straight=edit.straight,
                        rate=rate, strength=vibrato_support,
                    )
                metrics["vibrato"].append(note)
                # Give each new phrase a fresh motor disturbance while keeping the take repeatable.
                seed = seed % (2**32 - 1) + 1
        if terminal_nasal is not None:
            from voice_nasal import terminal_nasal as apply_nasal

            phoneme, onset = nasal_mark(terminal_nasal)
            controls, wave, (first, last) = apply_nasal(renderer, controls, phoneme, onset)
            metrics["terminal_nasal"] = {
                "phoneme": phoneme, "onset_seconds": onset, "first_changed_row": first, "last_changed_row": last,
            }
        if not has_gesture:
            wave = renderer.render(controls)
        if digest(motion) != hashes["source_motion"]:
            raise RuntimeError("the source motion changed during shaping")
        if curve_data is not None and digest(curve) != hashes["source_curve"]:
            raise RuntimeError("the source curve changed during shaping")
        return save_fit(folder, destination, renderer, controls, wave, metrics, inputs, hashes)


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="action", required=True)
    scoring = commands.add_parser("score", help="play an IPA score with learned physical movements")
    scoring.add_argument("source", type=Path, help="IPA score in voice_imitation TSV format")
    scoring.add_argument("directory", type=Path, help="new directory for the score, motion and audio")
    examples = Path("target/release/examples")
    scoring.add_argument("--planner", type=Path, default=examples / "voice_imitation",
                         help="voice_imitation executable")
    scoring.add_argument("--renderer", type=Path, default=examples / "voice_mirror",
                         help="voice_mirror executable")
    scoring.add_argument("--profile", choices=("af_heart", "am_michael"), default="af_heart")
    scoring.add_argument("--intonation", type=float, default=.86, metavar="AMOUNT",
                         help="speech inflection from 0 (native pitch) to 1, preserving the melody")
    scoring.add_argument("--hold", action="store_true",
                         help="sustain the main vowel of a long single note and delay its glide")
    timing = scoring.add_mutually_exclusive_group()
    timing.add_argument("--timing", type=Path, help="one positive sample count per phone")
    timing.add_argument("--native-time", action="store_true", help="keep all native phone lengths")

    listening = commands.add_parser("listen", help="capture and replay the live listener's physical movements")
    listening.add_argument("source", type=Path, help="mono WAV, 0.05 to 20 seconds")
    listening.add_argument("directory", type=Path, help="new directory for reference, motion and replay")
    listening.add_argument("--renderer", type=Path, default=examples / "voice_mirror",
                           help="voice_mirror executable")
    listening.add_argument("--profile", choices=LISTENER_PROFILES, default="af_heart")
    listening.add_argument("--model", type=Path, default=LISTENER_MODEL, help="VOCMAP1 listener model")
    listening.add_argument("--semitones", type=float, default=0., help="pitch interval from -24 to 24 semitones")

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
    fitting.add_argument("--aspirated-vowels", action="store_true",
                         help="match unvoiced vowel color with diffuse breath for --initial stream")
    fitting.add_argument("--quiet-notes", action="store_true",
                         help="recover strongly periodic quiet notes after louder sounds for --initial stream")
    fitting.add_argument("--model", type=Path, help="PHYS49A model for observer initialization")
    fitting.add_argument("--profile", choices=PROFILES, help="physical anatomy for playback")
    fitting.add_argument("--analysis-scale", type=float, help="observer input formant scale, 0.65 to 1.45")
    fitting.add_argument("--iterations", type=int, default=6, help="refinement steps, 0 to replay the initial controls")
    fitting.add_argument("--pitch-track", choices=PITCH_TRACKS, default="standard",
                         help=PITCH_TRACK_HELP)
    fitting.add_argument("--jobs", type=int, default=2, help="parallel renderer processes, 1 to 4")
    fitting.add_argument("--refine-holds", action="store_true", help="refine sustained notes after fitting")

    sustained = commands.add_parser("sustain", help="refine held notes in a previous fit")
    sustained.add_argument("previous", type=Path, help="fit directory containing reference.wav, motion.tsv and metrics.json")
    sustained.add_argument("directory", type=Path, help="new fit directory")
    sustained.add_argument("--renderer", type=Path, required=True, help="voice_mirror executable")
    sustained.add_argument("--pitch-track", choices=PITCH_TRACKS,
                           help=PITCH_TRACK_HELP + " (default follows the previous fit)")

    for command in (fitting, sustained):
        command.add_argument("--balance-joins", action="store_true",
                             help="refine held notes and balance their entrances and releases independently")
        command.add_argument("--refine-release", action="store_true",
                             help="refine held notes and check the last fading vowel for excess breath noise")

    shaping = commands.add_parser("shape", help="edit pitch, dynamics or a score gesture in an existing motion")
    shaping.add_argument("motion", type=Path, help="saved motion.tsv")
    shaping.add_argument("directory", type=Path, help="new directory for the shaped motion and replay")
    shaping.add_argument("--renderer", type=Path, required=True, help="voice_mirror executable")
    shaping.add_argument("--transpose", type=float, default=0., help="change pitch by up to 24 semitones")
    shaping.add_argument("--curve", type=Path, help="TSV with seconds and semitones, gain_db or pressure_ratio")
    shaping.add_argument("--retarget", action="store_true",
                         help="fit the level and tone of steady voiced notes after a pitch edit")
    shaping.add_argument("--vibrato", nargs=3, metavar=("START", "END", "CENTS"), type=float, action="append",
                         default=[], help="shape one held note in seconds, depth 0–120 cents (repeat for more notes)")
    shaping.add_argument("--vibrato-rate", type=float, metavar="HZ",
                         help="nominal rate from 3.5 to 8.25 Hz (default 5.4)")
    shaping.add_argument("--vibrato-variation", type=float, metavar="AMOUNT",
                         help="motor disturbance from 0 to 0.35 (default 0.18)")
    shaping.add_argument("--vibrato-seed", type=int, metavar="N",
                         help="first nonzero 32-bit seed, incremented per note (default 722)")
    shaping.add_argument("--vibrato-lead", type=float, metavar="SECONDS",
                         help="run the motor 0 to 0.55 seconds before the gesture (default 0.22)")
    shaping.add_argument("--vibrato-support", type=float, metavar="AMOUNT",
                         help="coordinate breath, folds and mouth with vibrato from 0 to 1 (default off)")
    shaping.add_argument("--terminal-nasal", nargs=2, metavar=("PHONEME", "ONSET_SECONDS"),
                         help="shape the final m, n or ŋ at the supplied score onset")

    playback = commands.add_parser("render", help="play or reshape the saved movements")
    playback.add_argument("motion", type=Path, help="motion.tsv from a capture")
    playback.add_argument("destination", type=Path, help="new mono 24 kHz WAV")
    playback.add_argument("--renderer", type=Path, required=True, help="voice_mirror executable")
    playback.add_argument("--profile", choices=(*PROFILES, "generic"), help="override the stored anatomy")
    playback.add_argument("--transpose", type=float, default=0., help="change pitch by up to 24 semitones")
    playback.add_argument("--curve", type=Path, help="TSV with seconds and semitones, gain_db or pressure_ratio")
    args = parser.parse_args(argv)
    try:
        if args.action == "score":
            metrics = score(args.source, args.directory, args.planner, args.renderer,
                            profile=args.profile, intonation=args.intonation,
                            timing=args.timing, native_time=args.native_time, hold=args.hold)
            print(json.dumps(metrics, indent=2))
            return
        if args.action == "listen":
            metrics = listen(args.source, args.directory, args.renderer, args.model,
                             profile=args.profile, semitones=args.semitones)
            print(json.dumps(metrics, indent=2))
            return
        if args.action == "render":
            render(args.motion, args.destination, args.renderer, transpose=args.transpose,
                   curve=args.curve, profile=args.profile)
            return

        def progress(step, error):
            print(f"Step {step}/{args.iterations}    best error {error:.3f} dB", file=sys.stderr)

        if args.action == "sustain":
            metrics = sustain(args.previous, args.directory, args.renderer, pitch_track=args.pitch_track,
                              balance_joins=args.balance_joins, refine_release=args.refine_release)
            print(json.dumps(metrics, indent=2))
            return
        if args.action == "shape":
            metrics = shape(
                args.motion, args.directory, args.renderer, transpose=args.transpose, curve=args.curve,
                retarget=args.retarget, terminal_nasal=args.terminal_nasal,
                vibrato=args.vibrato, vibrato_rate=args.vibrato_rate, vibrato_variation=args.vibrato_variation,
                vibrato_seed=args.vibrato_seed, vibrato_lead=args.vibrato_lead, vibrato_support=args.vibrato_support,
            )
            print(json.dumps(metrics, indent=2))
            return

        metrics = fit(
            args.source, args.directory, args.renderer, args.model,
            profile=args.profile, scale=args.analysis_scale, iterations=args.iterations,
            jobs=args.jobs, progress=progress, initial=args.initial, passes=args.passes, timing=args.timing,
            pitch_track=args.pitch_track, frication=args.frication, aspirated_vowels=args.aspirated_vowels,
            quiet_notes=args.quiet_notes,
            refine_holds=args.refine_holds, balance_joins=args.balance_joins, refine_release=args.refine_release,
        )
        print(json.dumps(metrics, indent=2))
    except (OSError, RuntimeError, ValueError, np.linalg.LinAlgError) as error:
        parser.error(str(error))


if __name__ == "__main__":
    main()

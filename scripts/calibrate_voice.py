#!/usr/bin/env -S uv run --script
# /// script
# requires-python = ">=3.12,<3.14"
# dependencies = ["numpy==2.5.5", "scipy==1.18.1"]
# ///
"""Calibrate a reusable physical voice on the fit split of voice_lab.

Each vowel gets one posture. All vowels share the same register adjustment.
Only pressure, fold controls and tract geometry leave the calibration process.
The speaker's register, fold length and tract scale are separate choices.
"""

import argparse
import os
import subprocess
import sys
from dataclasses import dataclass
from pathlib import Path

if __name__ == "__main__":
    for variable in ("OPENBLAS_NUM_THREADS", "VECLIB_MAXIMUM_THREADS", "OMP_NUM_THREADS"):
        os.environ[variable] = "1"

import numpy as np
from scipy.linalg import solve

from assess_voice import CENTERS, FRAME, errors, measure, observe

VOWELS = "i ɪ e ɛ æ a ɑ ɒ ɔ o ʊ u ʌ ə ɜ ɚ eɪ aɪ oʊ aʊ ɔɪ".split()
NOTES = range(45, 70, 3)
# Shift in semitones, resting fold length in mm and acoustic coupling.
INSTRUMENTS = {
    "af_heart": (0.10, 13.7, 0.13),
    "af_bella": (0.04, 13.9, 0.13),
    "am_michael": (-1.46, 16.4, 0.13),
    "af_nicole": (-0.40, 13.9, 0.13),
}
# Natural log of pressure ratio, adduction, tension, tissue weight, natural log
# of leakage ratio, aspiration, twelve log widths, additional nasal port in cm².
SCALE = np.array([.145, .082, .255, .375, 1.03, .003, *([.209] * 12), .042])
LOW = np.array([-.279, -.21, -.51, -.80, -1.3, 0., *([-.62] * 12), 0.])
HIGH = np.array([.31, .102, .52, .85, 3.49, .034, *([.62] * 12), .098])
DAMPING = np.array([2.15, 2.26, 2.45, 2.4, 1.6, 3.6, *([1.] * 12), 2.4])
PRIOR = np.array([1.85, 2.25, 2., 2., 1.55, 3.1, *([.85] * 12), 2.5])
COLUMNS = len(SCALE)
QUANTIZATION = np.array([10000, 10000, 10000, 10000, 5000, 100000, *([10000] * 12), 100000])


def group_trials(evidence):
    """Take the same four renditions of each pitch and vowel in every voice."""
    groups = {}
    for index, token in enumerate(evidence.tokens):
        if token.split != "fit":
            raise ValueError("calibration accepts fit tokens only")
        if token.condition in ("short", "long"):
            key = (VOWELS.index(token.vowel), token.note)
            groups.setdefault(key, []).append(index)
    expected = [(v, note) for v in range(len(VOWELS)) for note in NOTES]
    if sorted(groups) != expected or any(len(items) != 4 for items in groups.values()):
        raise ValueError("expected both durations and both carriers at every calibration pitch")
    for key, indexes in groups.items():
        examples = [evidence.tokens[i] for i in indexes]
        vowel = VOWELS[key[0]]
        required = {(c, ipa) for c in ("long", "short") for ipa in (f"b{vowel}", f"h{vowel}d")}
        if {(t.condition, t.ipa) for t in examples} != required:
            raise ValueError(f"incomplete carriers for /{vowel}/ at note {key[1]}")
    return np.array(expected), np.array([groups[k] for k in expected])


def center(samples, confidence):
    """Remove one overall level offset, preserving differences between vowels."""
    values = samples.copy()
    values[:, -1] -= np.average(values[:, -1], weights=confidence)
    return values


def features(evidence, groups, reliable):
    frames = np.concatenate(
        [evidence.bands, evidence.harmonics[:, :, :7], evidence.level[:, :, None]], axis=2
    )
    data = frames[groups].reshape(len(groups), -1, frames.shape[-1])
    # Keep a finite fallback even when no reference frame passed. Such a
    # cell receives zero weight in the fit. Every trial stays in assessment.
    use = reliable | ~reliable.any(axis=1, keepdims=True)
    return np.nanmedian(np.where(use[:, :, None], data, np.nan), axis=1)


def reliable_frames(reference, groups):
    hz = reference.target_hz()[groups, None]
    pitch = np.maximum(reference.pitch[groups], 1.)
    level = reference.level[groups]
    distance = abs(1200 * np.log2(pitch / hz))
    enough_energy = level > np.median(level) - 16
    return ((distance < 65) & enough_energy).reshape(len(groups), -1)


def factors(cases):
    height = (cases[:, 1] - 57) / 12.0
    vowels = np.eye(len(VOWELS))[cases[:, 0]]
    return np.column_stack([np.ones(len(cases)), height, vowels])


def frame_weights(target, reliable):
    audible = np.clip((target[:, :-1] + 57) / 30, .16, 1.)
    bands = np.select([CENTERS < 1480, CENTERS < 4100], [1.17, 1.], default=.73)
    harmonics = [1.66, 1.65, 1.59, 1.39, 1.38, 1.21, 1.]
    spectral = audible * np.concatenate([bands, harmonics])
    weights = np.column_stack([spectral, np.full(len(target), .84)])
    confidence = np.minimum(1., reliable.mean(axis=1) / .65)
    if confidence.mean() < .5:
        raise ValueError("too little pitched reference audio to calibrate this voice")
    return weights * confidence[:, None]


@dataclass(frozen=True)
class Probe:
    executable: Path
    cases: np.ndarray

    def __call__(self, controls, settings):
        rows = np.column_stack([self.cases, controls]).astype("<f4")
        result = subprocess.run(
            [str(self.executable), "--probe", *map(str, settings)],
            input=rows.tobytes(), stdout=subprocess.PIPE, check=True, timeout=300,
        )
        wave = np.frombuffer(result.stdout, "<f4")
        if wave.size != FRAME * len(rows) or not np.isfinite(wave).all():
            raise ValueError("invalid stationary audio from voice_lab")
        hz = 440 * np.exp2((self.cases[:, 1] - 69) / 12)
        bands, partials, pitch, level = observe(wave.reshape(-1, FRAME).astype(float), hz)
        on_pitch = abs(1200 * np.log2(np.maximum(pitch, 1) / hz)) < 55
        return np.column_stack([bands, partials[:, :7], level]), on_pitch


def slopes(render, position, settings, radius):
    """Central differences in units of a typical physiological excursion."""
    columns = []
    for column, scale in enumerate(SCALE):
        above, below = position.copy(), position.copy()
        above[:, column] += radius * scale
        below[:, column] -= radius * scale
        if column in (5, 18):
            below[:, column] = np.maximum(below[:, column], 0.)
        high, high_ok = render(above, settings)
        low, low_ok = render(below, settings)
        distance = (above[:, column] - below[:, column]) / scale
        change = (high - low) / distance[:, None]
        change[~(high_ok & low_ok)] = 0.
        columns.append(np.clip(change, -22., 22.))
    return np.stack(columns, axis=-1)


def penalty():
    # Penalize a kink more than a broad change of tongue or lip position.
    curvature = np.diff(np.eye(12), n=2, axis=0)
    controls = np.diag(PRIOR)
    controls[6:18, 6:18] += .14 * curvature.T @ curvature
    strength = np.array([2.45, 6.75, *([3.2] * len(VOWELS))])
    return np.kron(np.diag(strength), controls)


def update(terms, design, differences, jacobian, weights, damping):
    """One robust Gauss–Newton step shared across all notes and carriers."""
    weight = weights / np.hypot(2.45, differences)
    spectral = jacobian[:, :-1]
    spectral_weight = weight[:, :-1]
    hessian = (spectral.transpose(0, 2, 1) * spectral_weight[:, None, :]) @ spectral
    gradient = np.einsum("ijk,ij->ik", spectral, spectral_weight * differences[:, :-1])
    hessian += damping * np.diag(DAMPING)
    # Expand the per-vowel normal equations in the smaller space of the
    # common posture, octave response and individual vowel adjustments.
    pairs = design[:, :, None] * design[:, None, :]
    normal = np.einsum("nab,nij->aibj", pairs, hessian, optimize=True)
    regularizer = penalty()
    matrix = normal.reshape(regularizer.shape) + regularizer
    rhs = (design.T @ gradient).ravel() - regularizer @ terms.ravel()
    # Level differences are measured against one shared offset, so their
    # derivatives also depend on the average response across cases.
    level = (design[:, :, None] * jacobian[:, -1, None, :]).reshape(len(design), -1)
    level -= np.average(level, axis=0, weights=weights[:, -1])
    weighted_level = level.T * weight[:, -1]
    matrix += weighted_level @ level
    rhs += weighted_level @ differences[:, -1]
    step = solve(matrix, rhs, assume_a="pos").reshape(terms.shape)
    return terms + .84 * np.clip(step, -1., 1.)


def calibrate(reference, baseline, executable, instrument, iterations):
    errors(reference, baseline)
    cases, groups = group_trials(reference)
    reliable = reliable_frames(reference, groups)
    target = features(reference, groups, reliable)
    control = features(baseline, groups, reliable)
    weights = frame_weights(target, reliable)
    confidence = weights[:, -1]
    target = center(target, confidence)
    design = factors(cases)
    probe = Probe(executable, cases)
    terms = np.zeros((design.shape[1], COLUMNS))
    # Each stationary trial omits its neighbouring consonants. Measure the
    # difference from the actual score once on the unmodified instrument.
    neutral, _ = probe(np.zeros((len(cases), COLUMNS)), (0., 14., .13))
    offset = center(control - neutral, confidence)
    for i in range(iterations + 1):
        position = np.clip((design @ terms) * SCALE, LOW, HIGH)
        simulated, on_pitch = probe(position, instrument)
        difference = target - center(simulated, confidence) - offset
        error = np.average(abs(difference), weights=weights)
        print(f"Step {i:2d}   fit estimate {error:.3f} dB   off pitch {(~on_pitch).sum()}",
              file=sys.stderr, flush=True)
        if i < iterations:
            jacobian = slopes(probe, position, instrument, .244 if i < 2 else .164)
            terms = update(terms, design, difference, jacobian, weights, 1.21 if i == 0 else 2.)
    return terms * SCALE


def table(terms, speaker):
    terms = np.asarray(terms)
    if terms.shape != (2 + len(VOWELS), COLUMNS) or not np.isfinite(terms).all():
        raise ValueError("calibration does not fit in the profile table")
    integers = np.rint(terms * QUANTIZATION)
    if ((integers < -32768) | (integers > 32767)).any():
        raise ValueError("calibration does not fit in the profile table")
    rows = [
        f"// {speaker} · generated by scripts/calibrate_voice.py",
        "// Shared posture, per-octave change, then one residual for each vowel.",
        "[",
    ]
    for label, row in zip(["shared", "octave", *VOWELS], integers.astype(int), strict=True):
        data = ", ".join(f"{x:5d}" for x in row)
        rows.append(f"    [{data}], // {label}")
    return "\n".join([*rows, "]", ""])


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("voice", choices=INSTRUMENTS)
    parser.add_argument("reference", type=Path, help="voice_lab reference recording")
    parser.add_argument("baseline", type=Path, help="voice_lab unprofiled physical recording")
    parser.add_argument("output", type=Path, help="new Rust data file")
    parser.add_argument("--renderer", type=Path, required=True, help="voice_lab executable")
    parser.add_argument("--iterations", type=int, default=6)
    args = parser.parse_args()
    if not 1 <= args.iterations <= 12:
        parser.error("iterations must be from 1 to 12")
    if args.output.exists() or args.output.is_symlink():
        parser.error(f"{args.output} already exists")
    try:
        terms = calibrate(
            measure(args.reference, "fit"), measure(args.baseline, "fit"),
            args.renderer.resolve(), INSTRUMENTS[args.voice], args.iterations,
        )
        source = table(terms, args.voice)
        with args.output.open("x", encoding="utf-8") as output:
            output.write(source)
    except (OSError, ValueError, subprocess.SubprocessError) as error:
        parser.error(str(error))


if __name__ == "__main__":
    main()

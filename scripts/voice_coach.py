"""Predict a physical movement from IPA, a written melody and a vocal profile.

Two temporal networks operate on the score clock. The first predicts the
sensory target of the phrase. The second estimates how to coordinate the
tract, folds, jets and breath to realize it. Neither network makes audio.
"""

from __future__ import annotations

import json
from dataclasses import dataclass
from pathlib import Path

import numpy as np
import voice_cues
from scipy.special import expit
from voice_motion import HOP, MAXIMUM, MINIMUM, NAMES
from voice_score import Score

DEFAULT_MODEL = Path(__file__).resolve().parents[1] / "examples/voice/imitation/coach.npz"
_LOG_COLUMNS = np.array([*range(23), 28, 29, 31, 32, 34])
_REFERENCE = np.array([*([1.5] * 22), 2.0, 0.025, 0.015, 0.025, 0.025, 0.04])


def _normalize(states):
    centered = states - states.mean(axis=1, keepdims=True)
    return centered / np.sqrt(np.mean(centered**2, axis=1, keepdims=True) + 1.0e-4)


@dataclass(frozen=True)
class _Affine:
    matrix: np.ndarray
    bias: np.ndarray

    def __call__(self, x):
        return x @ self.matrix.T + self.bias


@dataclass(frozen=True)
class _Context:
    steps: int
    join: _Affine
    expand: _Affine

    def __call__(self, states):
        center = _normalize(states)
        n = self.steps
        padded = np.pad(center, ((n, n), (0, 0)))
        h = self.join(np.column_stack((padded[: -2 * n], center, padded[2 * n :])))
        return states + 0.62 * self.expand(h * expit(h))


class _Map:
    """Residual layers read a different span of neighbouring frames at each step."""

    def __init__(self, data, name, spec, inputs, outputs):
        size = spec["width"]
        steps = spec["steps"]
        if (
            not isinstance(size, int)
            or not 1 <= size <= 256
            or not isinstance(steps, list)
            or not 1 <= len(steps) <= 12
            or not all(isinstance(n, int) and 1 <= n <= 64 for n in steps)
        ):
            raise ValueError(f"invalid {name} dimensions")

        def array(key, *shape):
            full = f"{name}.{key}"
            a = data[full]
            if a.dtype.kind != "f" or a.shape != shape or not np.isfinite(a).all():
                raise ValueError(f"invalid array {full}")
            return a.astype(np.float32, copy=False)

        def affine(key, source, target):
            return _Affine(array(key + ".weight", target, source), array(key + ".bias", target))

        self.project = affine("seed", inputs, size)
        self.layers = [
            _Context(step, affine(f"{i}.context", 3 * size, size), affine(f"{i}.expand", size, size))
            for i, step in enumerate(steps)
        ]
        self.read = affine("read", size, outputs)
        self.mean = array("mean", outputs)
        self.std = array("std", outputs)
        if (self.std <= 0.0).any():
            raise ValueError(f"invalid {name} normalization")

    def __call__(self, x):
        h = self.project(x)
        for layer in self.layers:
            h = layer(h)
        output = self.read(_normalize(h)) * self.std + self.mean
        if not np.isfinite(output).all():
            raise ValueError("nonfinite prediction in physical voice controller")
        return output


def _sensory(goal, score, cues):
    """Standardize the auditory channels using the scales used during training."""
    x = goal.astype(float)
    x[:, :31] = (x[:, :31] + 27.0) / 16.0
    x[:, 31] = (x[:, 31] + 35.0) / 21.0
    x[:, 32:63] = (x[:, 32:63] + 29.0) / 15.0
    x[:, 63:70] = (x[:, 63:70] + 18.0) / 15.0
    x[:, 70] = 2.0 * x[:, 70] - 1.0
    x[:, 72:] = (x[:, 72:] + 32.0) / 20.0
    speaker = 0.85 if score.profile == "af_heart" else -0.85
    # The first 68 columns describe the current phone and its position.
    # Keep the native pitch as a separate cue even in the spoken regions.
    pitch = np.log2(voice_cues.native_pitch(score) / 180.0)
    phonetic = np.column_stack((cues[:, :68], pitch))
    return np.column_stack((x.clip(-3.5, 3.5), np.full(len(x), speaker), 0.24 * phonetic)).astype(
        np.float32
    )


def _rest(score, controls):
    """Release the folds and silence the jet for every explicitly written rest.

    The training phrases contain only sounded material. Releasing pressure
    and both sources lets the resonators decay. The mouth and the requested
    pitch can still move to the following onset during the break.
    """
    for phone in score.phones:
        if phone.symbol != " ":
            continue
        # Include the grid points bracketing an off-grid or very short rest.
        start = phone.start // HOP
        stop = (phone.end + HOP - 1) // HOP
        first = max(0, start - 2)
        last = min(len(controls), stop + 3)
        frames = np.arange(first, last)
        distance = np.maximum(start - frames, frames - stop)
        t = np.clip(distance / 3.0, 0.0, 1.0)
        strength = t * t * (3.0 - 2.0 * t)
        controls[first:last, [23, 24, 28, 29, 31, 32, 34]] *= strength[:, None]
        controls[start : stop + 1, 38] = 0.0


def _movements(state, pitch):
    """Decode physical units. Pitch and discrete events have dedicated rules."""
    controls = state.astype(float)
    controls[:, _LOG_COLUMNS] = _REFERENCE * np.expm1(controls[:, _LOG_COLUMNS].clip(0.0, 10.0))
    controls[:, 25] = pitch
    controls[:, 37] = np.rint(controls[:, 37])
    controls[:, 38] = controls[:, 38] > 0.45
    return controls.clip(MINIMUM, MAXIMUM).astype(np.float32)


@dataclass(frozen=True)
class Performance:
    score: Score
    goal: np.ndarray
    controls: np.ndarray


class Coach:
    """Plan an editable absolute physical movement without reference audio."""

    def __init__(self, filename=DEFAULT_MODEL):
        with np.load(filename, allow_pickle=False) as data:
            try:
                spec = json.loads(data["metadata"].tobytes())
                if spec["format"] != "physical-coach-v1":
                    raise ValueError("unknown physical coach version")
                self.clock = voice_cues.validate_coefficients(spec["clock"])
                self.ear = _Map(
                    data, "ear", spec["ear"], voice_cues.CUE_COLUMNS, voice_cues.GOAL_COLUMNS
                )
                self.motor = _Map(
                    data, "motor", spec["motor"], voice_cues.GOAL_COLUMNS + 1 + 69, len(NAMES)
                )
            except (KeyError, TypeError) as error:
                raise ValueError("incomplete physical coach") from error

    def plan(self, text, executable, profile, *, timing=None, native_time=False, intonation=0.86):
        if profile not in voice_cues.PROFILES:
            raise ValueError("expected af_heart or am_michael")
        if timing is not None and native_time:
            raise ValueError("choose either explicit or native timing")
        score = Score(text, executable, profile, durations=timing)
        if timing is None and not native_time:
            lengths = voice_cues.durations(score, self.clock)
            if not np.array_equal(lengths, score.durations):
                score = Score(text, executable, profile, durations=lengths)
        cues = voice_cues.cues(score)
        goal = self.ear(cues)
        pitch = voice_cues.pitch(score, goal, amount=intonation)
        controls = _movements(self.motor(_sensory(goal, score, cues)), pitch)
        _rest(score, controls)
        return Performance(score, goal, controls)

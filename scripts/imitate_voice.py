#!/usr/bin/env -S uv run --script
# /// script
# requires-python = ">=3.12,<3.14"
# dependencies = ["numpy==2.5.5", "scipy==1.18.1", "praat-parselmouth==0.4.7"]
# ///
"""Fit and replay a physical voice's movements for one scored take.

Fit observes the reference audio. It follows its timing and pitch, then
compares short spectra while moving the folds and tract of the physical
voice. Replay requires only score.tsv, timing.txt and gestures.tsv.
"""

import argparse
import hashlib
import io
import json
import math
import operator
import os
import subprocess
import sys
import tempfile
from dataclasses import dataclass
from pathlib import Path

if __name__ == "__main__":
    for variable in ("OPENBLAS_NUM_THREADS", "VECLIB_MAXIMUM_THREADS", "OMP_NUM_THREADS"):
        os.environ[variable] = "1"

import numpy as np
import parselmouth
from scipy.fft import rfft
from scipy.io import wavfile
from scipy.linalg import solveh_banded
from scipy.ndimage import gaussian_filter1d as smooth
from scipy.signal import butter, sosfilt
from scipy.sparse import diags

RATE = 24_000
HOP = 120
MAX_SECONDS = 20
MIN_SAMPLES = RATE // 20
MAX_SAMPLES = RATE * MAX_SECONDS
MAX_ITERATIONS = 20
MAX_SCORE_BYTES = 64 * 1024
MAX_TIMING_BYTES = 64 * 1024
DEFAULT_NOISE_SEED = 0xe7d538bb
MAX_NOISE_SEED = (1 << 32) - 1
DEFAULT_MOTOR_NOISE = 1.0
TIMEOUT = 180
DB = 20.0 / math.log(10.0)

COLUMNS = (
    "pitch_hz", "gain_db", "pressure_ratio", "adduction_delta", "tension_delta",
    "weight_delta", "leakage_ratio", "added_aspiration",
    *(f"area_{i:02d}_ratio" for i in range(1, 13)),
    "velum_delta_mm2", "voice_db", "jet_db", "spread_delta",
)
HEADER = "\t".join(COLUMNS)
LEGACY_HEADER = "\t".join(COLUMNS[:-1])
MOTOR_SETTING = b"# motor_noise="
WIRE_MIN = np.array([32, -48, .3, -1, -2, -2, 0, 0, *([.08] * 12), -200, -34, -30, -1])
WIRE_MAX = np.array([2100, 24, 2, 1, 2, 2, 72, 1, *([8] * 12), 200, 18, 24, 1])
FIT_MIN = np.array([-.51, -.54, -.94, -.96, -1.9, 0, *([-.91] * 12), -.36, -2.7, -1.92, 0])
FIT_MAX = np.array([.48, .15, .94, .96, 3.93, .34, *([.91] * 12), .68, 1.41, 1.92, 1])
MOTION_SCALE = np.array([.172, .103, .33, .47, 1.6, .024, *([.26] * 12), .126, .887, .887, .38])
JOINT_PENALTY = np.array([.83, 1.42, 1.24, 1.32, 1.16, 2.1, *([1.] * 12), .98, 1.75, 1.38, 1.4])
TIME_PENALTY = np.array([1.1, 1.5, 2.1, 2.1, .94, .67, *([1.] * 12), .7, 1., 1., 1.6])
AREA_CURVATURE = np.diff(np.eye(12), n=2, axis=0)
AREA_PENALTY = AREA_CURVATURE.T @ AREA_CURVATURE
MOTIONS = len(MOTION_SCALE)

WINDOW = 1032
FFT_SIZE = 2048
HANN = np.hanning(WINDOW)
FREQUENCIES = np.fft.rfftfreq(FFT_SIZE, 1 / RATE)
BANDS = np.geomspace(215.0, 7100.0, 31)
WIDTH = np.maximum(86.0, 0.079 * BANDS)
FILTERS = np.exp(-0.5 * ((FREQUENCIES[:, None] - BANDS) / WIDTH) ** 2)
FILTERS /= np.maximum(1.0, FILTERS.sum(axis=1, keepdims=True))
HARMONICS = 7
HPF_67 = butter(2, 67, btype="highpass", fs=RATE, output="sos")
HPF_77 = butter(2, 77, btype="highpass", fs=RATE, output="sos")


def read_limited(path, limit):
    with path.open("rb") as stream:
        data = stream.read(limit + 1)
    if len(data) > limit:
        raise ValueError(f"{path} exceeds the {limit}-byte limit")
    return data


def read_timing(path):
    contents = read_limited(path, MAX_TIMING_BYTES)
    try:
        durations = [int(field) for field in contents.split()]
    except ValueError as error:
        raise ValueError(f"{path} must contain integer sample durations") from error
    total = sum(durations)
    if not durations or min(durations) <= 0:
        raise ValueError(f"{path} must contain positive sample durations")
    if not MIN_SAMPLES <= total <= MAX_SAMPLES:
        raise ValueError(f"a take must be 0.05 to {MAX_SECONDS} seconds long")
    return total


def control_count(samples):
    return (samples + HOP - 1) // HOP + 1


def validate_controls(controls, count):
    if controls.shape != (count, len(COLUMNS)):
        raise ValueError(f"expected {count} gesture rows of {len(COLUMNS)} values")
    if not np.isfinite(controls).all():
        raise ValueError("gesture values must be finite")
    outside = (controls < WIRE_MIN) | (controls > WIRE_MAX)
    if outside.any():
        row, column = np.argwhere(outside)[0]
        raise ValueError(f"{COLUMNS[column]} on gesture row {row + 1} is out of range")


def encode_controls(controls):
    stream = io.StringIO()
    np.savetxt(stream, controls, fmt="%.9g", delimiter="\t")
    return stream.getvalue().encode("ascii")


def encode_gestures(controls, motor_noise):
    header = (HEADER + "\n").encode("ascii")
    if motor_noise != DEFAULT_MOTOR_NOISE:
        header += MOTOR_SETTING + f"{motor_noise}\n".encode("ascii")
    return header + encode_controls(controls)


def read_controls(path, count):
    return read_gestures(path, count)[0]


def read_gestures(path, count):
    data = read_limited(path, 80 + len(HEADER) + count * len(COLUMNS) * 20)
    header, _, body = data.partition(b"\n")
    header = header.rstrip(b"\r")
    if header == HEADER.encode("ascii"):
        columns = len(COLUMNS)
    elif header == LEGACY_HEADER.encode("ascii"):
        columns = len(COLUMNS) - 1
    else:
        raise ValueError(f"{path} has an unknown gesture header")
    motor_noise = DEFAULT_MOTOR_NOISE
    if body.startswith(MOTOR_SETTING):
        setting, _, body = body.partition(b"\n")
        value = setting.removeprefix(MOTOR_SETTING).decode("ascii")
        motor_noise = validate_motor_noise(value)
    rows = body.splitlines()
    if len(rows) != count or any(len(row.split(b"\t")) != columns for row in rows):
        raise ValueError(f"expected {count} gesture rows of {columns} tab-separated values")
    try:
        controls = np.array([row.split(b"\t") for row in rows], dtype=float)
    except ValueError as error:
        raise ValueError(f"{path} contains an invalid gesture value") from error
    if columns < len(COLUMNS):
        controls = np.column_stack([controls, np.zeros(count)])
    validate_controls(controls, count)
    return controls, motor_noise


def to_wire(coordinates):
    wire = coordinates.copy()
    wire[:, [1, 21, 22]] *= DB
    wire[:, [2, 6]] = np.exp(wire[:, [2, 6]])
    wire[:, 8:20] = np.exp(2.0 * wire[:, 8:20])
    wire[:, 20] *= 100.0
    return wire


def decode_audio(data, count, subject):
    if len(data) != 4 * count:
        raise ValueError(f"{subject} must contain exactly {count} mono f32le samples")
    wave = np.frombuffer(data, dtype="<f4")
    if not np.isfinite(wave).all():
        raise ValueError(f"{subject} contains non-finite audio")
    return wave


def invoke(renderer, arguments, data=None, limit=None):
    with tempfile.TemporaryFile() as output, tempfile.TemporaryFile() as diagnostics:
        try:
            run = subprocess.run(
                [str(renderer), *map(str, arguments)], input=data, stdout=output,
                stderr=diagnostics, timeout=TIMEOUT, check=False,
            )
        except subprocess.TimeoutExpired as error:
            raise ValueError(f"renderer {arguments[0]} timed out after {TIMEOUT} seconds") from error
        if run.returncode:
            diagnostics.seek(0)
            message = diagnostics.read(4096).decode("utf-8", errors="replace").strip()
            raise ValueError(f"renderer {arguments[0]} failed ({run.returncode}): {message}")
        if limit is not None:
            output.seek(0)
            return output.read(limit + 1)
    return None


@dataclass(frozen=True)
class Renderer:
    executable: Path
    score: Path
    timing: Path
    samples: int
    motor_noise: float = DEFAULT_MOTOR_NOISE

    def render(self, controls, *, seed=None):
        validate_controls(controls, control_count(self.samples))
        arguments = ("render", self.score, self.timing)
        if seed is not None:
            arguments += (validate_seed(seed),)
        motor_noise = validate_motor_noise(self.motor_noise)
        if motor_noise != DEFAULT_MOTOR_NOISE:
            arguments += ("--motor-noise", motor_noise)
        data = invoke(
            self.executable, arguments,
            data=encode_controls(controls), limit=4 * self.samples,
        )
        return decode_audio(data, self.samples, "renderer output")


def validate_motor_noise(amount):
    message = "motor noise must be a finite number from 0 to 1"
    if isinstance(amount, bool) or (
        isinstance(amount, str) and (not amount.isascii() or "_" in amount)
    ):
        raise ValueError(message)
    try:
        value = float(amount)
    except (TypeError, ValueError, OverflowError) as error:
        raise ValueError(message) from error
    if not 0.0 <= value <= 1.0:
        raise ValueError(message)
    return value


def validate_seed(seed):
    try:
        seed = operator.index(seed)
    except TypeError as error:
        raise ValueError("noise seed must be an integer") from error
    if not 1 <= seed <= MAX_NOISE_SEED:
        raise ValueError(f"noise seed must be from 1 to {MAX_NOISE_SEED}")
    return seed


def validate_fit_seeds(fit_seeds, check_seeds):
    lists = []
    for option, requested in (("--fit-seeds", fit_seeds), ("--check-seeds", check_seeds)):
        seeds = tuple(validate_seed(seed) for seed in requested)
        if len(seeds) != len(set(seeds)):
            raise ValueError(f"{option} must contain unique seeds")
        if DEFAULT_NOISE_SEED in seeds:
            raise ValueError(f"{option} must exclude the historical default seed {DEFAULT_NOISE_SEED}")
        lists.append(seeds)
    training, checking = lists
    overlap = set(training).intersection(checking)
    if overlap:
        raise ValueError(f"--fit-seeds and --check-seeds overlap at seed {min(overlap)}")
    return training, checking


def sung_periods(pitch, reference, guide):
    """Distinguish a sung pitch from a longer repeating pattern.

    A weak subharmonic can win the autocorrelation search. When it conflicts
    with a sung note, look for a stronger harmonic near that note. Estimate
    its actual position so bends and vibrato survive. Speech has no guide.
    """
    measured = pitch.selected_array["frequency"].copy()
    times = pitch.xs()
    indices = np.rint(times * (RATE / HOP)).astype(int).clip(0, len(guide) - 1)
    written = guide[indices]
    suspect = (measured > 0) & (written > 1.65 * measured)
    selected = np.flatnonzero(suspect)

    window = np.hanning(1440)
    bins = np.fft.rfftfreq(4096, 1 / RATE)
    # Bound the transform workspace independently of the length of the take.
    for start in range(0, len(selected), 64):
        group = selected[start:start + 64]
        centers = np.rint(times[group] * RATE).astype(int)
        samples = centers[:, None] + np.arange(len(window)) - len(window) // 2
        grain = reference[samples.clip(0, len(reference) - 1)].astype(float)
        grain -= grain.mean(axis=1, keepdims=True)
        power = abs(rfft(grain * window, 4096)) ** 2
        hz = written[group, None]
        peak = np.where(abs(bins - hz) <= .13 * hz, power, 0).argmax(axis=1)
        peak = peak.clip(1, len(bins) - 2)
        neighbors = peak + np.arange(-1, 2)[:, None]
        a, b, c = np.log(power[np.arange(len(group)), neighbors] + 1e-15)
        delta = .5 * (c - a) / np.maximum(2 * b - a - c, 1e-8)
        candidate = (peak + delta.clip(-.5, .5)) * bins[1]

        ratio = candidate / measured[group]
        multiple = np.rint(ratio)
        harmonic = (multiple >= 2) & (multiple <= 5) & (abs(ratio - multiple) <= .12 * multiple)
        near = abs(bins - measured[group, None]) < 22
        low = np.max(power, axis=1, where=near, initial=0.)
        main = power[np.arange(len(group)), peak]
        strong = (main > 3 * low) & (main > .04 * power.max(axis=1))
        use = harmonic & strong & (b >= a) & (b >= c)
        measured[group[use]] = candidate[use]

    # A very short, disconnected pitch estimate at an attack or release
    # can otherwise set the entire unvoiced margin through extrapolation.
    voiced = np.flatnonzero(measured > 0)
    sung = voiced[written[voiced] > 0]
    far = abs(np.log2(measured[sung] / written[sung])) > .70
    outliers = sung[far]
    reliable = times[sung[~far]]
    for island in np.split(outliers, np.flatnonzero(np.diff(outliers) > 1) + 1):
        if not len(island) or times[island[-1]] - times[island[0]] > .045:
            continue
        if np.any(abs(reliable - times[island[len(island) // 2]]) < .090):
            measured[island] = 0.
    return measured


def pitch_track(reference, centers, guide=None):
    sound = parselmouth.Sound(reference, RATE)
    pitch = sound.to_pitch_ac(time_step=.004, pitch_floor=66, pitch_ceiling=650, silence_threshold=.028)
    frequency = pitch.selected_array["frequency"]
    if guide is not None:
        frequency = sung_periods(pitch, reference, guide)
    voiced = frequency > 0
    clock = centers / RATE
    if not voiced.any():
        return np.full(len(clock), 150.0), np.zeros(len(clock))
    times = pitch.xs()
    hz = np.exp(smooth(np.interp(clock, times[voiced], np.log(frequency[voiced])), .85))
    confidence = smooth(np.interp(clock, times, voiced, left=0.0, right=0.0), .8)
    return hz, confidence


def observe(wave, centers, hz):
    offsets = np.arange(WINDOW) - WINDOW // 2
    frames = wave[(centers[:, None] + offsets).clip(0, len(wave) - 1)].astype(float)
    frames -= frames.mean(axis=1, keepdims=True)
    power = abs(rfft(frames * HANN, FFT_SIZE)) ** 2
    total = np.maximum(power.sum(axis=1, keepdims=True), 1e-9)
    relative = power / total
    bands = relative @ FILTERS
    edges = np.searchsorted(FREQUENCIES, hz[:, None] * (np.arange(HARMONICS + 1) + .5))
    integral = np.pad(relative.cumsum(axis=1), ((0, 0), (1, 0)))
    harmonics = np.diff(np.take_along_axis(integral, edges, axis=1), axis=1)
    level = 10 * np.log10(total[:, 0] / (FFT_SIZE * .1875 * WINDOW))
    return np.column_stack((10 * np.log10(np.column_stack((bands, harmonics)) + 1e-6), level))


def level_track(wave, centers, ms, *, fast):
    if fast:
        filtered = sosfilt(HPF_67, wave)
        padded = np.pad(filtered, (12, 12 + (-len(filtered) % 24)))
        power = smooth((padded.reshape(-1, 24) ** 2).mean(axis=1), ms, mode="nearest")
        indexes = centers // 24
    else:
        filtered = sosfilt(HPF_77, wave)
        power = smooth(filtered ** 2, ms * RATE / 1000, mode="constant")
        indexes = centers
    return .5 * np.log(np.maximum(power[indexes.clip(0, len(power) - 1)], 2e-9))


def level_center(values, chosen, fallback):
    if not chosen.any():
        chosen = fallback
    return float(np.median(values[chosen])) if chosen.any() else float(np.median(values))


@dataclass(frozen=True)
class Step:
    perturbation: float
    rate: float
    prior: float
    regularization: float


BROAD = Step(.29, .72, .4, 1.0)
FINE = Step(.148, .87, .19, .50)


def temporal_penalty(length, scale):
    slope = diags([-1.0, 1.0], [0, 1], shape=(length - 1, length))
    bend = diags([1.0, -2.0, 1.0], [0, 1, 2], shape=(length - 2, length))
    return scale * (1.21 * (slope.T @ slope) + 5.7 * (bend.T @ bend))


class SteadyVoicing:
    """Favor slower pressure and fold motion in the interior of held vowels."""

    columns = np.array([
        COLUMNS.index(name) - 2 for name in (
            "pressure_ratio", "adduction_delta", "tension_delta", "weight_delta", "spread_delta",
        )
    ])
    cutoff_hz = .72 * np.array([14., 16., 19., 14., 12.])

    def __init__(self, voicing):
        interval = HOP / RATE
        voiced = voicing >= .83
        boundaries = np.flatnonzero(np.diff(np.r_[False, voiced, False])).reshape(-1, 2)
        gate = np.zeros(len(voicing))
        for first, last in boundaries:
            if (last - first) * interval < .22:
                continue
            time = np.arange(last - first) * interval
            attack = np.clip((time - .055) / .06, 0., 1.)
            release = np.clip((time[-1] - time - .045) / .06, 0., 1.)
            gate[first:last] = (.5 - .5 * np.cos(np.pi * attack)) * (.5 - .5 * np.cos(np.pi * release))
        self.gate = gate[::2]
        self.first = np.minimum(self.gate[:-1], self.gate[1:])
        self.second = np.minimum.reduce((self.gate[:-2], self.gate[1:-1], self.gate[2:]))

    def bands(self, normal, rhs, current):
        support = self.gate > .65
        if not support.any():
            return None
        diagonal = np.diagonal(normal, axis1=1, axis2=2)[support][:, self.columns]
        scale = np.maximum(5., np.median(diagonal, axis=0))
        rate = .5 / (HOP / RATE)
        response = (2 * np.sin(np.pi * self.cutoff_hz / rate)) ** 2
        # Scale each penalty to the local acoustic curvature at its fitting crossover.
        slope = self.first[:, None] * (.125 * scale / response)
        bend = self.second[:, None] * (.875 * scale / response ** 2)
        frames, motions = current.shape
        bands = [np.zeros((frames - gap, motions)) for gap in range(3)]
        base, adjacent, second = bands
        base[:-1, self.columns] += slope
        base[1:, self.columns] += slope
        base[:-2, self.columns] += bend
        base[1:-1, self.columns] += 4 * bend
        base[2:, self.columns] += bend
        adjacent[:, self.columns] = -slope
        adjacent[:-1, self.columns] -= 2 * bend
        adjacent[1:, self.columns] -= 2 * bend
        second[:, self.columns] = bend

        # The step solves for a change from the current trajectory.
        rhs -= base * current
        for gap in (1, 2):
            rhs[:-gap] -= bands[gap] * current[gap:]
            rhs[gap:] -= bands[gap] * current[:-gap]
        return bands


class MotionFit:
    def __init__(self, renderer, reference, guide=None, *, fit_seeds=(), steady_voicing=False):
        self.renderer = renderer
        self.reference = reference
        self.fit_seeds = tuple(fit_seeds)
        self.selected_seed_losses = ()
        self.centers = np.arange(control_count(len(reference))) * HOP
        self.pitch, self.voicing = pitch_track(reference, self.centers, guide)
        self.steady_voicing = SteadyVoicing(self.voicing) if steady_voicing else None
        self.coordinates = np.zeros((len(self.centers), len(COLUMNS)))
        self.coordinates[:, 0] = self.pitch
        self.target = self.features(reference)
        self.initial_level = level_track(reference, self.centers, 8, fast=False)
        self.target_level = level_track(reference, self.centers, 9.5, fast=True)

        band_weight = np.select(
            [BANDS < 860, BANDS < 1890, BANDS < 3900], [1.84, 1.49, 1.15], default=.81,
        )
        voiced = smooth(self.voicing[::2], .9)[:, None]
        harmonics = np.array([2.1, 2.4, 2.6, 2.0, 1.5, 1.35, 1.15])
        self.weights = np.column_stack((band_weight * (.85 + .15 * voiced), voiced * harmonics))
        self.weights *= np.clip((self.target[:, :-1] + 56) / 28, .22, 1)
        self.weights *= np.clip((self.target[:, [-1]] + 62) / 22, 0, 1)
        if not self.weights.any():
            raise ValueError("the reference is too quiet to fit")

    def features(self, wave):
        return observe(wave, self.centers[::2], self.pitch[::2])

    def cost(self, features):
        difference = abs(features[:, :-1] - self.target[:, :-1])
        return float(np.average(difference, weights=self.weights))

    def play(self, coordinates=None, *, seed=None):
        if coordinates is None:
            coordinates = self.coordinates
        controls = to_wire(coordinates)
        if seed is None:
            return self.renderer.render(controls)
        return self.renderer.render(controls, seed=seed)

    def training_losses(self, default_features):
        losses = [self.cost(default_features)]
        for seed in self.fit_seeds:
            losses.append(self.cost(self.features(self.play(seed=seed))))
        return losses

    @staticmethod
    def training_mean(losses):
        return losses[0] if len(losses) == 1 else sum(losses) / len(losses)

    def initialize_spread(self, amount=None):
        """Probe distinct glottal postures before linearizing the response.

        Near parallel edges the local spread derivative can miss a much
        softer solution. Compare whole renders on the same clock and give
        the release and unvoiced intervals less of the initial opening.
        """
        choices = (0.0, 0.5, 0.86) if amount is None else (amount,)
        if any(not 0 <= value <= 1 for value in choices):
            raise ValueError("initial spread must be from 0 to 1")
        envelope = smooth(self.voicing, 5)
        trials = []
        for value in choices:
            self.coordinates[:, -1] = envelope * value
            losses = self.training_losses(self.features(self.play()))
            trials.append((self.training_mean(losses), value))
        _, selected = min(trials)
        self.coordinates[:, -1] = envelope * selected
        return selected

    def balance_correction(self, wave, *, initial):
        if initial:
            target = self.initial_level
            source = level_track(wave, self.centers, 8, fast=False)
            range_, strength, smoothing, threshold = (-1.79, 1.55), .88, 1.25, -4
        else:
            target = self.target_level
            source = level_track(wave, self.centers, 7.8, fast=True)
            range_, strength, smoothing, threshold = (-1.9, 1.3), .87, 1.01, -3.75
        difference = target - source
        center = level_center(difference, (self.voicing > .8) & (target > threshold), target > -5)
        return strength * smooth(np.clip(difference - center, *range_), smoothing)

    def balance(self, wave, *, initial=False):
        correction = self.balance_correction(wave, initial=initial)
        if self.fit_seeds:
            for seed in self.fit_seeds:
                correction += self.balance_correction(self.play(seed=seed), initial=initial)
            correction /= 1 + len(self.fit_seeds)
        self.coordinates[:, 1] += correction
        self.coordinates[:, 1] = self.coordinates[:, 1].clip(-3.1, 1.94)

    def shifted(self, j, epsilon):
        candidate = self.coordinates.copy()
        candidate[:, j + 2] = np.clip(
            candidate[:, j + 2] + epsilon * MOTION_SCALE[j], FIT_MIN[j], FIT_MAX[j],
        )
        return candidate

    def derivatives(self, features, step, *, seed=None):
        derivatives = []
        for j in range(MOTIONS):
            # Aspiration and spread are one-sided at rest. The nasal opening
            # needs a slightly larger probe to reveal its coupling.
            epsilon = step.perturbation * (1.23 if j == 18 else 1.4 if j == 5 else 1)
            above = self.shifted(j, epsilon)
            below = self.shifted(j, -epsilon)
            inc = self.features(self.play(above, seed=seed))
            if np.array_equal(below, self.coordinates):
                dec = features
            else:
                dec = self.features(self.play(below, seed=seed))
            distance = (above[::2, j + 2] - below[::2, j + 2]) / MOTION_SCALE[j]
            derivatives.append((inc - dec) / np.maximum(distance[:, None], 1e-9))
        return np.stack(derivatives, axis=-1)

    def normal_equations(self, predicted, derivatives):
        residual = self.target - predicted
        residual[:, -1] -= level_center(
            residual[:, -1], self.weights[:, 3] > .95, self.target[:, -1] > -50,
        )
        residual[:, -1] *= .42
        jacobian = smooth(derivatives, .64, axis=0)
        jacobian[:, -1, :] *= .83
        weight = np.column_stack((self.weights / np.hypot(3.0, residual[:, :-1]),
                                  np.full(len(residual), .32)))
        weight *= np.clip((predicted[:, [-1]] + 60) / 23, 0, 1)
        rhs = np.einsum("nfm,nf->nm", jacobian, weight * residual)
        normal = (jacobian.transpose(0, 2, 1) * weight[:, None, :]) @ jacobian
        return normal, rhs

    def move(self, predicted, derivatives, step, iteration):
        normal, rhs = self.normal_equations(predicted, derivatives)
        level_derivatives = derivatives[:, -1, :]
        if self.fit_seeds:
            level_derivatives = level_derivatives.copy()
            del derivatives
            for seed in self.fit_seeds:
                alternate = self.features(self.play(seed=seed))
                partials = self.derivatives(alternate, step, seed=seed)
                seed_normal, seed_rhs = self.normal_equations(alternate, partials)
                normal += seed_normal
                rhs += seed_rhs
                level_derivatives += partials[:, -1, :]
                del partials
            count = 1 + len(self.fit_seeds)
            normal /= count
            rhs /= count
            level_derivatives /= count

        previous = self.coordinates[::2, 2:].copy()
        current = previous / MOTION_SCALE
        steady_bands = None
        if self.steady_voicing is not None:
            steady_bands = self.steady_voicing.bands(normal, rhs, current)
        damping = (1.65 if iteration == 0 else 2.8 if iteration == 1 else 4.7)
        prior = step.prior * JOINT_PENALTY
        diagonal = np.arange(MOTIONS)
        rhs -= current * prior
        normal[:, diagonal, diagonal] += step.regularization * damping * JOINT_PENALTY + prior

        # Penalize abrupt changes between nearby cross sections and across time.
        area = .094 * step.regularization * AREA_PENALTY
        rhs[:, 6:18] -= current[:, 6:18] @ area
        normal[:, 6:18, 6:18] += area
        frames = len(current)
        temporal = temporal_penalty(frames, step.regularization)
        rhs -= (temporal @ current) * TIME_PENALTY
        # LAPACK's lower-band layout also holds the two nearby time blocks.
        packed = np.zeros((2 * MOTIONS + 1, frames, MOTIONS))
        for j in range(MOTIONS):
            packed[j, :, : MOTIONS - j] = np.diagonal(normal, -j, axis1=1, axis2=2)
        for gap in range(3):
            packed[MOTIONS * gap, : frames - gap] += temporal.diagonal(-gap)[:, None] * TIME_PENALTY
            if steady_bands is not None:
                packed[MOTIONS * gap, : frames - gap] += steady_bands[gap]
        delta = solveh_banded(
            packed.reshape(2 * MOTIONS + 1, -1), rhs.ravel(), lower=True,
        ).reshape(current.shape)
        updated = np.clip(previous + step.rate * delta.clip(-1.19, 1.19) * MOTION_SCALE,
                          FIT_MIN, FIT_MAX)
        times = np.arange(len(self.centers))
        for j in range(MOTIONS):
            self.coordinates[:, j + 2] = np.interp(times, times[::2], updated[:, j])
        level_shift = np.einsum("nm,nm->n", level_derivatives, (updated - previous) / MOTION_SCALE)
        self.coordinates[:, 1] -= .086 * smooth(np.interp(times, times[::2], level_shift), 1)
        self.coordinates[:, 1] = self.coordinates[:, 1].clip(-3.1, 1.94)

    def solve(self, iterations):
        self.balance(self.play(), initial=True)
        first = wave = self.play()
        predicted = self.features(wave)
        losses = self.training_losses(predicted)
        history = [self.training_mean(losses)]
        best = history[0], wave, self.coordinates.copy(), losses
        label = "mean training spectral error" if self.fit_seeds else "spectral error"
        if iterations:
            print(f"Initial same-take {label} {history[0]:.2f} dB",
                  file=sys.stderr, flush=True)
        for iteration in range(iterations):
            step = BROAD if iteration < 4 else FINE
            index = iteration if iteration < 4 else iteration - 4
            self.move(predicted, self.derivatives(predicted, step), step, index)
            self.balance(self.play())
            wave = self.play()
            predicted = self.features(wave)
            losses = self.training_losses(predicted)
            history.append(self.training_mean(losses))
            if history[-1] < best[0]:
                best = history[-1], wave, self.coordinates.copy(), losses
            print(f"Iteration {iteration + 1}/{iterations}  {label} {history[-1]:.2f} dB",
                  file=sys.stderr, flush=True)
        _, wave, self.coordinates, self.selected_seed_losses = best
        return first, wave, to_wire(self.coordinates), history


def write_wav(path, wave):
    with path.open("xb") as stream:
        # A timestamp in a PEAK chunk would change the digest on replay.
        wavfile.write(stream, RATE, np.asarray(wave, dtype=np.float32))


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def fit(score, directory, renderer, voice, iterations, initial_spread=None, check_seeds=(), *,
        fit_seeds=(), steady_voicing=False, motor_noise=DEFAULT_MOTOR_NOISE):
    motor_noise = validate_motor_noise(motor_noise)
    if not 0 <= iterations <= MAX_ITERATIONS:
        raise ValueError(f"iterations must be from 0 to {MAX_ITERATIONS}")
    if initial_spread is not None and not 0 <= initial_spread <= 1:
        raise ValueError("initial spread must be from 0 to 1")
    fit_seeds, check_seeds = validate_fit_seeds(fit_seeds, check_seeds)
    if directory.exists() or directory.is_symlink():
        raise ValueError(f"{directory} already exists")
    score_bytes = read_limited(score, MAX_SCORE_BYTES)
    renderer_hash = digest(renderer)
    # Build in a fresh sibling so an unsuccessful fit leaves no replay files.
    with tempfile.TemporaryDirectory(dir=directory.parent, prefix=".voice-fit-") as scratch:
        staging = Path(scratch)
        copied_score = staging / "score.tsv"
        copied_score.write_bytes(score_bytes)
        capture = staging / "capture"
        invoke(renderer, ("capture", voice, copied_score, capture))
        timing = capture / "timing.txt"
        count = read_timing(timing)
        reference = decode_audio(
            read_limited(capture / "reference.f32le", 4 * count), count, "reference",
        )
        engine = Renderer(renderer, copied_score, timing, count, motor_noise)
        guide = None
        melody = capture / "melody.f32le"
        if melody.exists():
            frames = control_count(count)
            guide = decode_audio(read_limited(melody, 4 * frames), frames, "sung pitch guide")
            if (guide < 0).any() or (guide > 2100).any():
                raise ValueError("invalid sung pitch cue")
        model = MotionFit(engine, reference, guide, fit_seeds=fit_seeds, steady_voicing=steady_voicing)
        spread = model.initialize_spread(initial_spread)
        start, wave, controls, history = model.solve(iterations)
        replay_checks = []
        for seed in check_seeds:
            replay = engine.render(controls, seed=seed)
            loss = model.cost(model.features(replay))
            replay_checks.append({"seed": seed, "weighted_spectral_error_db": round(loss, 5)})
        if digest(renderer) != renderer_hash:
            raise ValueError("the renderer changed during the fit")
        output = staging / "output"
        output.mkdir()
        data = {
            "score.tsv": score_bytes,
            "timing.txt": read_limited(timing, MAX_TIMING_BYTES),
            "gestures.tsv": encode_gestures(controls, motor_noise),
        }
        for name, contents in data.items():
            (output / name).write_bytes(contents)
        write_wav(output / "reference.wav", reference)
        write_wav(output / "start.wav", start)
        write_wav(output / "physical.wav", wave)
        metrics = {
            "fit_scope": "same-take",
            "reference_voice": voice,
            "renderer_sha256": renderer_hash,
            "sample_rate": RATE,
            "samples": count,
            "control_interval_samples": HOP,
            "initial_spread": spread,
            "iterations": iterations,
            "selected_iteration": int(np.argmin(history)),
            "weighted_spectral_error_db": [round(value, 5) for value in history],
            "replay_sha256": {name: hashlib.sha256(value).hexdigest() for name, value in data.items()},
        }
        if motor_noise != DEFAULT_MOTOR_NOISE:
            metrics["motor_noise"] = motor_noise
        if steady_voicing:
            metrics["steady_voicing"] = True
        if fit_seeds:
            metrics["training_loss_reduction"] = "arithmetic_mean"
            metrics["fit_seed_losses"] = [
                {"seed": seed, "weighted_spectral_error_db": round(loss, 5)}
                for seed, loss in zip((DEFAULT_NOISE_SEED, *fit_seeds), model.selected_seed_losses)
            ]
        if replay_checks:
            metrics["replay_seed_checks"] = replay_checks
        (output / "metrics.json").write_text(json.dumps(metrics, indent=2, allow_nan=False) + "\n")
        directory.mkdir()
        # The exclusive directory creation protects prior output even if another
        # process started fitting to the same location during this render.
        published = []
        try:
            for path in output.iterdir():
                destination = directory / path.name
                os.link(path, destination)
                published.append(destination)
        except OSError:
            for path in published:
                path.unlink()
            if not any(directory.iterdir()):
                directory.rmdir()
            raise
    return metrics


def replay(directory, destination, renderer, transpose=0.0, *, seed=None, motor_noise=None):
    if destination.exists() or destination.is_symlink():
        raise ValueError(f"{destination} already exists")
    if not math.isfinite(transpose) or not -72 <= transpose <= 72:
        raise ValueError("transpose must be a finite number from -72 to 72 semitones")
    timing = directory / "timing.txt"
    count = read_timing(timing)
    controls, saved_noise = read_gestures(directory / "gestures.tsv", control_count(count))
    controls[:, 0] *= 2 ** (transpose / 12)
    validate_controls(controls, control_count(count))
    score = directory / "score.tsv"
    read_limited(score, MAX_SCORE_BYTES)
    if motor_noise is None:
        motor_noise = saved_noise
    wave = Renderer(renderer, score, timing, count, motor_noise).render(controls, seed=seed)
    write_wav(destination, wave)


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="action", required=True)
    fitting = commands.add_parser("fit", help="fit controls to one captured reference")
    fitting.add_argument("score", type=Path)
    fitting.add_argument("directory", type=Path)
    fitting.add_argument("--renderer", type=Path, required=True)
    fitting.add_argument("--voice", default="af_heart")
    fitting.add_argument("--iterations", type=int, default=10)
    fitting.add_argument(
        "--initial-spread", type=float, metavar="AMOUNT",
        help="start the solver at one posterior opening in [0, 1] instead of comparing three",
    )
    fitting.add_argument(
        "--fit-seeds", type=int, nargs="+", default=(), metavar="SEED",
        help="fit the same controls across the default and these additional noise seeds",
    )
    fitting.add_argument(
        "--check-seeds", type=int, nargs="+", default=(), metavar="SEED",
        help="measure the saved controls with these noise seeds after fitting",
    )
    fitting.add_argument(
        "--steady-voicing", action="store_true",
        help="favor slower pressure and vocal-fold changes within sustained voicing, "
             "using the existing onset and release timing",
    )
    fitting.add_argument(
        "--motor-noise", default=DEFAULT_MOTOR_NOISE, metavar="N",
        help="scale automatic motor fluctuations from 0 to 1 (default 1)",
    )
    playback = commands.add_parser("render", help="replay a saved physical performance")
    playback.add_argument("directory", type=Path)
    playback.add_argument("destination", type=Path)
    playback.add_argument("--renderer", type=Path, required=True)
    playback.add_argument("--transpose", type=float, default=0.0)
    playback.add_argument("--seed", type=int, help="use a nonzero 32-bit noise seed")
    playback.add_argument(
        "--motor-noise", metavar="N",
        help="scale automatic motor fluctuations from 0 to 1 (default is the saved fit setting)",
    )
    args = parser.parse_args(argv)
    renderer = args.renderer.resolve()
    try:
        if args.action == "fit":
            metrics = fit(
                args.score, args.directory, renderer, args.voice, args.iterations, args.initial_spread,
                check_seeds=args.check_seeds, fit_seeds=args.fit_seeds,
                steady_voicing=args.steady_voicing, motor_noise=args.motor_noise,
            )
            errors = metrics["weighted_spectral_error_db"]
            label = "mean training spectral error" if args.fit_seeds else "spectral error"
            print(f"{args.directory}  same-take {label} {errors[0]:.2f} to {min(errors):.2f} dB")
        else:
            replay(
                args.directory, args.destination, renderer, args.transpose,
                seed=args.seed, motor_noise=args.motor_noise,
            )
    except (ValueError, OSError, np.linalg.LinAlgError) as error:
        parser.error(str(error))


if __name__ == "__main__":
    main()

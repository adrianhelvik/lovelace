"""Infer a moving tract, glottis and air supply from a single unaccompanied voice."""

import math
from concurrent.futures import ThreadPoolExecutor
from dataclasses import dataclass
from itertools import batched

import numpy as np
from scipy.fft import rfft
from scipy.linalg import solveh_banded
from scipy.ndimage import gaussian_filter1d as smooth
from scipy.sparse import diags

from voice_motion import HOP, MAXIMUM, MINIMUM, NAMES, RATE, Renderer
from voice_pitch import ease, level, melody, singing_melody
# Retain the pitch probes used by standalone measurement scripts.
from voice_pitch import (
    RIVAL_HIGH_PASS as RIVAL_HIGH_PASS,
    pitch_periodicity as pitch_periodicity,
    supported_periods as supported_periods,
)
from voice_quiet import QuietNotes, fitting_reference, recover

PITCH_TRACKS = ("standard", "singing", "dynamic")
DB = 20. / math.log(10.)

ORAL = slice(0, 22)
VELUM, PRESSURE, ADDUCTION, PITCH = (NAMES.index(name) for name in (
    "velum_mm2", "pressure_pa", "adduction_fraction", "pitch_hz",
))
GAINS = slice(31, 33)
_BREATH = [NAMES.index("aspiration_fraction"), NAMES.index("leakage_fraction")]
_AIR = [*_BREATH, NAMES.index("jet_gain_linear")]
# Pitch follows the estimated melody. Leave the discrete obstruction and
# release decisions to the observer. The effective jet position can move.
ACTIVE = np.array([*range(PITCH), *range(PITCH + 1, NAMES.index("constriction_section"))])

# Relative scales for the local least-squares problem. Values after the oral
# areas correspond to the named columns in voice_motion in the same order.
SCALE = np.array([
    *([.23] * 22), .23, 190., .133, 1., .33, .43, .049, .027, .31,
    .773, .976, 2.8, .33, .18, .34, 1., 1.,
])
ANCHOR = np.array([
    *([1.] * 22), 1.5, 1.7, 1.85, 4., 1., 1., 1., 1.25, 1.2,
    .26, .8, 1.25, .95, 1.2, 1., 1., 1.,
])[ACTIVE]
INERTIA = np.array([
    *([1.] * 22), .8, 1., .84, 1., 1.4, 1.4, .79, .83, 1.2,
    .25, .27, .47, .29, .44, .48, 1., 1.,
])[ACTIVE]


def coordinates(controls):
    """Use log widths along the tract and a linear width at the nasal port.

    A zero opening at the velum must be able to grow. An oral closure has
    a tiny finite leakage area even at zero in the waveguide.
    """
    pose = controls.astype(float)
    pose[:, ORAL] = .5 * np.log(np.maximum(pose[:, ORAL], .05) / 100.)
    pose[:, VELUM] = np.sqrt(pose[:, VELUM]) * .1
    pose[:, GAINS] = np.log(pose[:, GAINS] + .01)
    return pose / SCALE


def physical(pose):
    controls = pose * SCALE
    controls[:, ORAL] = 100. * np.exp(2. * controls[:, ORAL])
    controls[:, VELUM] = 100. * np.maximum(controls[:, VELUM], 0.) ** 2
    controls[:, GAINS] = np.exp(controls[:, GAINS]) - .01
    return controls.clip(MINIMUM, MAXIMUM).astype(np.float32)


# The search is narrower than the renderer's accepted range, especially
# for output gains. Avoid compensating for a stalled fold by amplifying it.
LOW = coordinates(MINIMUM[None])[0]
HIGH = coordinates(MAXIMUM[None])[0]
HIGH[GAINS] = np.log(24.01) / SCALE[GAINS]
HIGH[PRESSURE] = 1950. / SCALE[PRESSURE]
HIGH[ORAL] = .5 * np.log(24.5) / SCALE[ORAL]


def analyze(reference, clock, pitch_track):
    """Measure one take for both the motion fit and the sustained vowel search."""
    if pitch_track not in PITCH_TRACKS:
        raise ValueError("expected standard, singing or dynamic pitch analysis")
    if pitch_track == "dynamic":
        pitch, voice, mask = recover(reference, clock)
        if mask.any():
            return fitting_reference(reference, clock, pitch, mask), (pitch, voice), mask
        return reference, (pitch, voice), None
    analysis = singing_melody if pitch_track == "singing" else melody
    return reference, analysis(reference, clock), None


FFT_SIZE = 1024
WINDOW = np.hanning(960)
FREQUENCIES = np.fft.rfftfreq(FFT_SIZE, 1. / RATE)
BANDS = np.geomspace(130., 9330., 44)
WIDTH = np.hypot(63., .069 * BANDS)
FILTERS = np.exp(-.5 * ((FREQUENCIES[:, None] - BANDS) / WIDTH) ** 2)
FILTERS /= FILTERS.sum(axis=0)
PARTIALS = np.array([2.2, 3., 3., 2.7, 2., 1.8, 1.4, 1.3, 1.2, 1., 1., 1., 1.])
BROAD = slice(0, len(BANDS))
TONAL = slice(len(BANDS), -2)


def spectral_frames(samples, length):
    """Index centered 40 ms windows, repeating endpoints at either boundary."""
    offsets = np.arange(len(WINDOW)) - len(WINDOW) // 2
    return (samples[:, None] + offsets).clip(0, length - 1)


def power_spectrum(wave, frames):
    """Return normalized bin weights and mean square corrected for the Hann window."""
    grain = wave[frames].astype(float)
    grain -= grain.mean(axis=1, keepdims=True)
    energy = abs(rfft(grain * WINDOW, FFT_SIZE, axis=1)) ** 2
    power = energy.sum(axis=1, keepdims=True).clip(1e-8)
    return energy / power, power / (FFT_SIZE * .1875 * len(WINDOW))


def band_weights(levels):
    audible = ((levels + 63.) / 23.).clip(.095, 1.)
    return audible * (1. + .44 * ((BANDS > 450.) & (BANDS < 4200.)))


class Measurements:
    """Match formants and consonants in bands, then resolve individual partials."""

    def __init__(self, reference, samples, pitch, voicing, *, minimum_weight=None):
        self.samples = samples
        self.length = len(reference)
        self.frames = spectral_frames(samples, self.length)
        bins = pitch[:, None] * FFT_SIZE / RATE
        centers = np.rint(bins * np.arange(1, len(PARTIALS) + 1)).astype(int)
        radius = np.maximum(2, np.floor(.22 * bins).astype(int))
        self.left = (centers - radius).clip(0, len(FREQUENCIES))
        self.right = (centers + radius + 1).clip(0, len(FREQUENCIES))

        self.target = self.observe(reference)
        weights = np.ones_like(self.target)
        weights[:, BROAD] = band_weights(self.target[:, BROAD])
        weights[:, TONAL] *= ease(voicing, .43, .88)[:, None]
        weights[:, TONAL] *= ease(self.target[:, TONAL], -47., -21.) * PARTIALS
        weights[:, -2:] = [.82, 1.26]
        active = ease(self.target[:, -1], -61., -33.)
        if minimum_weight is not None:
            active = np.maximum(active, minimum_weight)
        self.weights = weights * active[:, None]
        if not self.weights.any():
            raise ValueError("no audible material in the recording")

    def observe(self, wave):
        if wave.shape != (self.length,):
            raise ValueError("the recording and physical replay must have the same length")
        normalized, power = power_spectrum(wave, self.frames)
        integrated = np.pad(np.cumsum(normalized, axis=1), ((0, 0), (1, 0)))
        harmonic = (np.take_along_axis(integrated, self.right, axis=1)
                    - np.take_along_axis(integrated, self.left, axis=1))
        spectrum = 10. * np.log10(np.column_stack((normalized @ FILTERS, harmonic)) + 1e-6)
        loudness = 10. * np.log10(power)
        return np.column_stack((spectrum, loudness, level(wave, self.samples)))

    def error(self, observed):
        return float(np.average(abs(self.target - observed), weights=self.weights))


def solve_motion(jacobian, residual, weights, offset, damping):
    """Couple neighbouring sections, then neighbouring instants, in one solve.

    The local response describes a smooth control perturbation over the
    whole utterance. The acoustic response of the original simulator, with
    its full history, decides whether the proposed trajectory is useful.
    """
    n, m = offset.shape
    robust = weights / np.hypot(1., residual / 4.)
    curvature = (jacobian.transpose(0, 2, 1) * robust[:, None, :]) @ jacobian
    rhs = np.einsum("nfm,nf->nm", jacobian, robust * residual)
    spatial = .88 * np.diag(ANCHOR)
    bend = np.diff(np.eye(22), 2, axis=0)
    spatial[ORAL, ORAL] += .19 * bend.T @ bend
    spatial *= 1.35
    normal = curvature + damping * np.diag(ANCHOR) + spatial
    rhs -= offset @ spatial

    # Penalize both travel and abrupt turns. The temporal stencil only
    # couples a frame to its two neighbours on either side.
    velocity = diags([-1., 1.], [0, 1], shape=(n - 1, n))
    acceleration = diags([1., -2., 1.], [0, 1, 2], shape=(n - 2, n))
    motion = .88 * (2.8 * velocity.T @ velocity + 4.6 * acceleration.T @ acceleration)
    sensitivity = np.median(np.diagonal(curvature, axis1=1, axis2=2), axis=0)
    inertia = INERTIA * sensitivity.clip(3.7, 60.) ** .71
    rhs -= (motion @ offset) * inertia

    bands = np.zeros((2 * m + 1, n, m))
    for k in range(m):
        bands[k, :, :m - k] = np.diagonal(normal, -k, axis1=1, axis2=2)
    for k in range(3):
        bands[k * m, :n - k] += motion.diagonal(-k)[:, None] * inertia
    step = solveh_banded(bands.reshape(2 * m + 1, -1), rhs.ravel(), lower=True)
    return step.reshape(n, m)


@dataclass
class Performance:
    controls: np.ndarray
    wave: np.ndarray
    error: float


class Inversion:
    """Estimate movements at 5 ms intervals, solving for corrections every 10 ms."""

    def __init__(self, renderer: Renderer, reference, captured, *, pitch_track="standard"):
        self.renderer = renderer
        self.clock = np.arange(len(captured))
        self.grid = self.clock[::2]
        self.samples = self.clock * HOP
        clock = self.samples / RATE
        self.reference, (pitch, voicing), mask = analyze(reference, clock, pitch_track)
        self.envelope = level(self.reference, self.samples)
        self.activity = ease(self.envelope, -61., -38.)
        self.quiet = None
        floor = None
        if mask is not None:
            self.quiet = QuietNotes(clock, pitch, mask, self.envelope)
            self.support = self.quiet.support()
            self.activity = np.maximum(self.activity, self.support)
            floor = .45 * self.support[self.grid]

        self.measure = Measurements(self.reference, self.samples[self.grid], pitch[self.grid],
                                    voicing[self.grid], minimum_weight=floor)
        self.initial = self.performance(captured)
        self.anchor = self.prepare(captured, pitch, voicing)

    def performance(self, controls, wave=None):
        if wave is None:
            wave = self.renderer.render(controls)
        error = self.measure.error(self.measure.observe(wave))
        if self.quiet is not None:
            error += self.quiet.measure(wave)["penalty_db"]
        return Performance(controls, wave, error)

    def quiet_summary(self, controls, wave):
        """Separate spectral error from quiet-note selection costs on the saved replay."""
        report = {"spectral_error_db": self.measure.error(self.measure.observe(wave))}
        if self.quiet is None:
            return {**report, "recovered_hops": 0, "penalty_db": 0.}
        mask = self.quiet.mask
        cents = abs(1200. * np.log2(controls[mask, PITCH] / self.quiet.pitch[mask]))
        return {**report, **self.quiet.measure(wave), "median_command_error_cents": float(np.median(cents))}

    def prepare(self, captured, pitch, voicing):
        pose = coordinates(captured)
        pose[:, PITCH] = pitch
        # A stalled oscillator has almost no gradient. Give clearly voiced
        # frames enough breath and contact to start, leaving fricatives open.
        support = self.activity * (360. + 400. * voicing)
        pose[:, PRESSURE] = np.maximum(pose[:, PRESSURE], support / SCALE[PRESSURE])
        minimum = .86 * ease(voicing, .3, .87) * self.activity
        maximum = .61 + .42 * ease(voicing, .03, .73)
        pose[:, ADDUCTION] = pose[:, ADDUCTION].clip(minimum / SCALE[ADDUCTION], maximum / SCALE[ADDUCTION])
        gain_floor = np.column_stack((.27 * voicing, np.full(len(pose), .20))) * self.activity[:, None]
        pose[:, GAINS] = np.maximum(pose[:, GAINS], np.log(.02 + gain_floor) / SCALE[GAINS])
        pose = pose.clip(LOW, HIGH)
        for width, amount in ((8., .89), (5.6, .70)):
            wave = self.renderer.render(physical(pose))
            self.balance(pose, wave, width, amount)
        if self.quiet is None:
            return pose
        return self._quiet_start(pose)

    def _quiet_start(self, pose):
        # A weak vowel can arrive from the initializer with the tongue in
        # a stop or fricative posture. Let the instrument try both ways.
        strength = self.support * ease(-self.envelope, 36., 47.)
        opened = physical(pose)
        tract = opened[:, ORAL]
        tract += strength[:, None] * np.maximum(28. - tract, 0.)
        opened[:, VELUM] *= 1. - .8 * strength
        opened[:, _AIR] *= 1. - .93 * strength[:, None]

        def align(trial):
            for width, amount in ((6., .95), (5., .86), (5., .75)):
                wave = self.renderer.render(physical(trial))
                self.balance(trial, wave, width, amount, quiet_only=True)
            return trial, self.performance(physical(trial))

        starts = (align(pose), align(coordinates(opened)))
        selected, result = min(starts, key=lambda item: item[1].error)
        restart = self.quiet.restart_strength(result.wave, result.controls[:, GAINS.start])
        if restart is None:
            return selected

        # If both postures stall, try a thinner vibrating cover. Reset the
        # gain at the same time. A gain fitted to silence can be dangerously
        # high on the first cycle once the folds start moving.
        lighter = self._restart(physical(selected), restart)
        alternative, replay = align(lighter)
        return alternative if replay.error < result.error else selected

    def _restart(self, controls, strength):
        """Give a stalled note a fresh source while preserving the pitch curve."""
        tract = controls[:, ORAL]
        tract += strength[:, None] * (tract.clip(28., 460.) - tract)
        controls[:, VELUM] *= 1. - .8 * strength
        controls[:, _BREATH] *= 1. - .94 * strength[:, None]
        for column, target in (
            (PRESSURE, 820.), (ADDUCTION, .91),
            (NAMES.index("weight_relative"), -.30),
            (NAMES.index("tension_relative"), -.15),
            (NAMES.index("spread_fraction"), .20),
        ):
            controls[:, column] += strength * (target - controls[:, column])

        # Seed the two output gains for a nominal unit-gain level of −20 dBFS.
        # The next three replays correct this estimate on the real instrument.
        baseline = np.exp((self.envelope + 20.) / DB)
        gains = controls[:, GAINS]
        gains += strength[:, None] * (baseline[:, None] - gains)
        return coordinates(controls)

    def balance(self, pose, wave, width, amount, *, quiet_only=False):
        goal = self.envelope if width == 6. else level(self.reference, self.samples, width)
        limit = 21. if quiet_only else 18.
        correction = (goal - level(wave, self.samples, width)).clip(-limit, limit)
        change = correction[:, None] * (amount / DB)
        initial = pose[:, GAINS]
        gains = (initial + change / SCALE[GAINS]).clip(LOW[GAINS], HIGH[GAINS])

        if self.quiet is not None:
            # The .01 offset in the log coordinate can exceed the actual
            # gain of a soft note. Apply its level change to the physical gain.
            strength = self.support[:, None]
            if quiet_only:
                change = change * strength
            previous = np.maximum(0., np.exp(initial * SCALE[GAINS]) - .01)
            actual = (previous * np.exp(change)).clip(0., 24.)
            adjusted = np.log(actual + .01) / SCALE[GAINS]
            if quiet_only:
                gains = np.where(strength > 0., adjusted, initial)
            else:
                gains += strength * (adjusted - gains)

            # Once pressure falls away the tract can still ring. Trying to
            # match the noise floor by boosting this tail creates a new note.
            # Preserve supported tones, active jets and downward corrections.
            pressure = pose[:, PRESSURE] * SCALE[PRESSURE]
            passive = ease(-self.envelope, 73., 84.) * ease(-pressure, -120., -20.)
            passive *= 1. - self.support
            gains -= passive[:, None] * np.maximum(gains - initial, 0.)
        pose[:, GAINS] = gains

    def probe(self, pose, columns, epsilon):
        """Measure both sides of a perturbation on the running physical voice."""
        trials = np.repeat(pose[None], 2 * len(columns), axis=0)
        slopes = []
        for pair, column in enumerate(columns):
            x = pose[:, column]
            left = np.maximum(x - epsilon, LOW[column])
            right = np.minimum(x + epsilon, HIGH[column])
            trials[2 * pair, :, column] = left
            trials[2 * pair + 1, :, column] = right
            slopes.append((right - left)[self.grid, None])

        waves = self.renderer.batch(np.stack([physical(trial) for trial in trials]))
        result = []
        for (left, right), distance in zip(batched(waves, 2), slopes, strict=True):
            difference = self.measure.observe(right) - self.measure.observe(left)
            result.append(difference / distance)
        return result

    def direction(self, pool, pose, wave, epsilon, damping):
        # Group the two-sided probes to bound memory for long recordings.
        groups = pool.map(lambda columns: self.probe(pose, columns, epsilon), batched(ACTIVE, 3))
        jacobian = np.stack([part for group in groups for part in group], axis=-1)
        # At contact or phonation thresholds, local linear sensitivity may
        # greatly exceed the response to a full step.
        jacobian = smooth(jacobian, .76, axis=0).clip(-82., 82.)
        residual = self.measure.target - self.measure.observe(wave)
        offset = (pose - self.anchor)[self.grid][:, ACTIVE]
        step = solve_motion(jacobian, residual, self.measure.weights, offset, damping)
        delta = np.zeros_like(pose)
        for column, change in zip(ACTIVE, step.T, strict=True):
            delta[:, column] = np.interp(self.clock, self.grid, change)
        return .85 * delta.clip(-.92, .92) * smooth(self.activity, 1.65)[:, None]

    def search(self, pose, direction):
        fractions = (1., .55, .20)
        trials = [(pose + amount * direction).clip(LOW, HIGH) for amount in fractions]
        rough = self.renderer.batch(np.stack([physical(trial) for trial in trials]))
        for trial, wave in zip(trials, rough, strict=True):
            self.balance(trial, wave, 6., .56)
        controls = np.stack([physical(trial) for trial in trials])
        rendered = self.renderer.batch(controls)
        candidates = [
            self.performance(target, wave)
            for target, wave in zip(controls, rendered, strict=True)
        ]
        best = min(range(len(candidates)), key=lambda i: candidates[i].error)
        return trials[best], candidates[best], fractions[best]

    def _finish_quiet(self, best):
        # Restoring vibration can expose gain that was harmless while the
        # folds were barely moving. Listen again after moving the tissue.
        ratio = self.quiet.level_ratio(best.wave)
        if ratio is not None:
            controls = best.controls.copy()
            for _ in range(3):
                controls[:, GAINS] *= ratio[:, None]
                candidate = self.performance(controls.copy())
                if candidate.error < best.error:
                    best = candidate
                ratio = self.quiet.level_ratio(candidate.wave)
                if ratio is None:
                    break

        # A good periodic fit can still hiss. Audition a reduction in
        # the glottal noise and jet controls against the full objective.
        ratio = self.quiet.air_ratio(self.reference, best.wave)
        if np.any(ratio < 1.):
            adjusted = best.controls.copy()
            adjusted[:, _AIR] *= ratio[:, None]
            alternative = self.performance(adjusted)
            if alternative.error < best.error:
                best = alternative
        return best

    def solve(self, iterations, jobs, progress=None):
        pose = self.anchor
        current = self.performance(physical(pose))
        best = min((self.initial, current), key=lambda result: result.error)
        history = [self.initial.error, current.error]
        damping = 3.
        with ThreadPoolExecutor(max_workers=jobs) as pool:
            for i in range(iterations):
                epsilon = .26 if i < 2 else .175 if i < 5 else .12
                delta = self.direction(pool, pose, current.wave, epsilon, damping)
                trial, result, fraction = self.search(pose, delta)
                if result.error < current.error:
                    pose, current = trial, result
                    if current.error < best.error:
                        best = current
                else:
                    damping *= 2.
                damping = np.clip(damping * (1.45 if fraction < .55 else .92), 2.4, 100.)
                history.append(current.error)
                if progress:
                    progress(i + 1, best.error)
        if self.quiet is not None:
            best = self._finish_quiet(best)
        return best, history

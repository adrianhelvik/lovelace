"""Infer a moving tract, glottis and air supply from a single unaccompanied voice."""

import math
from concurrent.futures import ThreadPoolExecutor
from dataclasses import dataclass
from itertools import batched

import numpy as np
import parselmouth
from scipy.fft import rfft
from scipy.linalg import solveh_banded
from scipy.ndimage import binary_closing, uniform_filter1d
from scipy.ndimage import gaussian_filter1d as smooth
from scipy.signal import butter, resample_poly, sosfilt, sosfiltfilt
from scipy.sparse import diags

from voice_motion import HOP, MAXIMUM, MINIMUM, NAMES, RATE, Renderer

ORAL = slice(0, 22)
VELUM, PRESSURE, ADDUCTION, PITCH = (NAMES.index(name) for name in (
    "velum_mm2", "pressure_pa", "adduction_fraction", "pitch_hz",
))
GAINS = slice(31, 33)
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


def ease(value, start, end):
    t = np.clip((value - start) / (end - start), 0., 1.)
    return t * t * (3. - 2. * t)


def melody(wave, clock):
    """Estimate the fundamental offline. Filter only the pitch analysis path."""
    sigma = RATE * math.sqrt(-2 * math.log(.034)) / (2 * math.pi * 940.)
    return pitch_periodicity(smooth(wave, sigma), clock)


def pitch_periodicity(filtered, clock):
    """Interpolate voiced autocorrelation peaks onto the movement clock."""
    # Three periods of the lowest pitch must fit inside Praat's input.
    padding = max(0, math.ceil((.075 * RATE - len(filtered)) / 2))
    sound = parselmouth.Sound(np.pad(filtered, padding), RATE)
    pitch = sound.to_pitch_ac(
        time_step=.004, pitch_floor=56, pitch_ceiling=855, silence_threshold=.02,
        octave_cost=.021, octave_jump_cost=.36, voiced_unvoiced_cost=.22,
    )
    frequencies = pitch.selected_array["frequency"]
    usable = frequencies > 0
    if not usable.any():
        return np.full(len(clock), 155.), np.zeros(len(clock))
    centers = pitch.xs() - padding / RATE
    log_hz = np.interp(clock, centers[usable], np.log(frequencies[usable]))
    confidence = np.interp(clock, centers, usable, left=0., right=0.)
    return np.exp(smooth(log_hz, .76)), smooth(confidence, 1.)


RIVAL_HIGH_PASS = butter(2, 95., btype="highpass", fs=RATE, output="sos")
PERIOD_BAND = butter(2, (100., 2500.), btype="bandpass", fs=RATE // 4, output="sos")


def supported_periods(wave, clock, low, high):
    """Compare trial periods on short, band-limited samples near disputed frames."""
    working_rate = RATE // 4
    filtered = sosfiltfilt(PERIOD_BAND, resample_poly(wave, 1, 4))
    centers = np.rint(clock * working_rate).astype(int)
    radius = round(.018 * working_rate)
    indices = centers[:, None] + np.arange(-radius, radius + 1)
    present = filtered[indices.clip(0, len(filtered) - 1)]
    power = np.mean(present**2, axis=1)
    scores = []
    for pitch in (low, high):
        delayed = indices - (working_rate / pitch)[:, None]
        begin = np.floor(delayed).astype(int)
        phase = delayed - begin
        before = ((1. - phase) * filtered[begin.clip(0, len(filtered) - 1)]
                  + phase * filtered[(begin + 1).clip(0, len(filtered) - 1)])
        scores.append(np.mean(present * before, axis=1)
                      / np.sqrt(power * np.mean(before**2, axis=1) + 1.e-16))
    return scores


def singing_melody(wave, clock):
    """Check for a sung note masked by a persistent low-frequency sound."""
    pitch, voice = melody(wave, clock)
    low = (pitch < 135.) & (voice > .75)
    if not low.any():
        return pitch, voice

    # The alternate observation can also suppress a genuine bass note.
    # Require local periodicity in a wider band before trusting the change.
    alternate, confidence = pitch_periodicity(sosfiltfilt(RIVAL_HIGH_PASS, wave), clock)
    disputed = low & (alternate > 1.43 * pitch) & (confidence > .8)
    if not disputed.any():
        return pitch, voice

    original, higher = supported_periods(
        wave, clock[disputed], pitch[disputed], alternate[disputed],
    )
    strong = np.zeros(len(clock), dtype=bool)
    strong[disputed] = (higher > .65) & (higher >= original - .035)
    # At least five of seven 5 ms hops must agree. Close gaps of up to
    # two hops inside a run, retaining only voiced, disputed estimates.
    local = uniform_filter1d(strong.astype(float), 7, mode="constant") >= .63
    accept = disputed & binary_closing(local, structure=np.ones(3))
    return np.where(accept, alternate, pitch), voice


HIGH_PASS = butter(2, 55, fs=RATE, btype="high", output="sos")
MILLISECOND = RATE // 1000
DB = 20. / math.log(10.)


def level(wave, samples, milliseconds=6.):
    """Local level in dB, excluding DC and room rumble."""
    signal = sosfilt(HIGH_PASS, wave)
    half = MILLISECOND // 2
    signal = np.pad(signal, (half, half + (-len(signal)) % MILLISECOND))
    power = smooth(np.mean(signal.reshape(-1, MILLISECOND) ** 2, axis=1), milliseconds)
    locations = (samples // MILLISECOND).clip(0, len(power) - 1)
    return 10. * np.log10(power[locations] + 1e-9)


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

    def __init__(self, reference, samples, pitch, voicing):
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
        self.weights = weights * ease(self.target[:, -1], -61., -33.)[:, None]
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
        self.reference = reference
        if pitch_track not in ("standard", "singing"):
            raise ValueError("expected standard or singing pitch analysis")
        analysis = singing_melody if pitch_track == "singing" else melody
        pitch, voicing = analysis(reference, self.samples / RATE)
        self.measure = Measurements(reference, self.samples[self.grid], pitch[self.grid], voicing[self.grid])
        self.envelope = level(reference, self.samples)
        self.activity = ease(self.envelope, -61., -38.)
        self.initial = self.performance(captured)
        self.anchor = self.prepare(captured, pitch, voicing)

    def performance(self, controls, wave=None):
        if wave is None:
            wave = self.renderer.render(controls)
        return Performance(controls, wave, self.measure.error(self.measure.observe(wave)))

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
        return pose

    def balance(self, pose, wave, width, amount):
        goal = self.envelope if width == 6. else level(self.reference, self.samples, width)
        correction = (goal - level(wave, self.samples, width)).clip(-18., 18.)
        gains = pose[:, GAINS] + correction[:, None] * (amount / DB) / SCALE[GAINS]
        pose[:, GAINS] = gains.clip(LOW[GAINS], HIGH[GAINS])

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
        return best, history

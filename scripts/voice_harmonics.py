"""Measure a moving singer on a clock that follows the individual fold cycles."""

from dataclasses import dataclass

import numpy as np
from scipy.fft import rfft
from scipy.integrate import cumulative_trapezoid
from scipy.ndimage import gaussian_filter1d as smooth
from scipy.ndimage import map_coordinates

from voice_inversion import (
    FFT_SIZE, FILTERS, band_weights, ease, melody, power_spectrum, spectral_frames,
)
from voice_motion import HOP, RATE
from voice_quiet import local_pitch

_CYCLES = 10
_PHASE_STEPS = 256
_LENGTH = _CYCLES * _PHASE_STEPS
_OFFSETS = (np.arange(_LENGTH) - _LENGTH // 2) / _PHASE_STEPS
_WINDOW = np.hanning(_LENGTH)
_DENSITY = 2. / (_LENGTH * np.sum(_WINDOW ** 2))
_FLOOR = 2.e-6
_AIR_WEIGHTS = np.array([.15, .63, .22])
_EDGES = np.array([1100., 2300., 4700., 7400.])


def db(power):
    return 10. * np.log10(np.maximum(power, 1.e-15))


@dataclass
class Spectrum:
    pitch: np.ndarray
    voiced: np.ndarray
    level: np.ndarray
    power: np.ndarray
    air: np.ndarray
    fixed: np.ndarray


def _cycle_power(wave, pitch, centers):
    """Integrate F0 before sampling. Vibrato would broaden a fixed-time FFT."""
    phase = cumulative_trapezoid(pitch, dx=1. / RATE, initial=0.)
    sample = np.interp(phase[centers, None] + _OFFSETS, phase, np.arange(len(wave)))
    cycles = map_coordinates(wave, sample[None], order=3, mode="nearest")
    mean_square = np.mean(cycles ** 2, axis=1)
    cycles -= np.average(cycles, axis=1, weights=_WINDOW)[:, None]
    return mean_square, abs(rfft(cycles * _WINDOW)) ** 2 * _DENSITY


def measure(wave, rows, orders, track=None, *, quiet=False):
    """Separate resolved harmonics from energy between them, every 10 ms.

    A supplied reference track is on the full 5 ms motion grid. Each
    physical trial gets a fresh local pitch analysis, with context on both
    sides, so periodicity or pitch errors cannot hide in a fixed grid.
    """
    first = max(0, rows[0] - 28)
    last = min((len(wave) + HOP - 1) // HOP, rows[-1] + 29)
    fragment = wave[first * HOP:last * HOP].astype(float)
    ticks = np.arange(last - first) * HOP
    if track is None:
        analyze = local_pitch if quiet else melody
        hz, confidence = analyze(fragment, ticks / RATE)
    else:
        hz, confidence = (sequence[first:last] for sequence in track)
    local = rows - first
    pitch = hz[local]
    contour = np.interp(np.arange(len(fragment)), ticks, hz)
    level, power = _cycle_power(fragment, contour, local * HOP)
    threshold = 2.5e-9 if quiet else 1.e-7
    voiced = (confidence[local] > .72) & (level > threshold)

    # A sinusoid occupies the center and its two Hann neighbors. Estimate
    # its noise floor in the gaps on either side and subtract just that.
    bins = orders[:, None] * _CYCLES
    peaks = power[:, bins + [-1, 0, 1]].sum(axis=2)
    bed = power[:, bins + [-4, -3, 3, 4]].mean(axis=2)
    partials = np.maximum(peaks - 3. * bed, 0.)
    partials[pitch[:, None] * orders > 11000.] = 0.
    partials /= partials.sum(axis=1, keepdims=True).clip(1.e-15)

    # Use an independent, wider grid for the noise floor on low notes.
    # A breath effect in some guides adds substantial rumble below F0.
    grid = np.arange(1, _PHASE_STEPS // 2)
    gaps = power[:, grid[:, None] * _CYCLES + [-4, -3, 3, 4, 5]].sum(axis=2)
    background = np.einsum("th,thb->tb", gaps, bands(pitch[:, None] * grid))
    air = db(background * (_CYCLES / 5.) / level[:, None].clip(1.e-14) + 1.e-8)
    # A fixed-time observer also sees unvoiced energy, the space between
    # partials and changes that a period-normalized clock would suppress.
    fixed, _ = power_spectrum(wave, spectral_frames(rows * HOP, len(wave)))
    return Spectrum(pitch, voiced, db(level), partials, air, db(fixed @ FILTERS + 1.e-6))


def bands(frequency):
    """Partition harmonic power softly so a crossing changes both neighbors."""
    steps = ease(frequency[..., None] - _EDGES, -150., 150.)
    return -np.diff(steps, axis=-1)


def project(power, weights):
    broad = np.einsum("th,thb->tb", power, weights)
    return np.column_stack((power, broad))


def derivatives(power, weights, slopes):
    """Differentiate normalized line and band levels in dB.

    A uniform gain contributes nothing to timbre. Its derivative is also
    useful when compensating for the level change caused by the new pose.
    """
    gain = np.einsum("th,thd->td", power, slopes)
    lines = (slopes - gain[:, None]) * power[:, :, None]
    broad = np.einsum("thb,thd->tbd", weights, lines)
    jacobian = np.concatenate((lines, broad), axis=1)
    jacobian /= project(power, weights)[:, :, None] + _FLOOR
    return jacobian, gain


class Target:
    """One vocal interval, with separate pitch, loudness, vowel and air errors."""

    def __init__(self, reference, orders):
        self.reference = reference
        self.orders = orders
        frequencies = reference.pitch[:, None] * orders
        self.groups = bands(frequencies)
        lines = db(reference.power + _FLOOR)
        weights = (.09 + ease(lines, -52., -23.)) * (.4 + .6 * ease(-frequencies, -7500., -5800.))
        weights[:, :3] *= 1.55
        weights[:, 0] *= 1.75
        weights *= frequencies < 8100.
        groups = db(np.einsum("th,thb->tb", reference.power, self.groups) + _FLOOR)
        broad = (.08 + ease(groups, -58., -31.)) * [1.45, 3.05, .92]

        def normalized(values):
            audible = values * reference.voiced[:, None]
            return audible / audible.sum().clip(1.e-12)

        periodic = normalized(np.column_stack((weights, broad)))
        # Retain pressure on the first four harmonics in deep troughs.
        periodic[:, :4] += .012 / len(reference.pitch)
        fixed = normalized(band_weights(reference.fixed))
        self.weights = np.column_stack((.62 * normalized(periodic), .38 * fixed))
        self.goal = self.levels(reference)

    def levels(self, observed):
        periodic = db(project(observed.power, self.groups) + _FLOOR)
        return np.column_stack((periodic, observed.fixed))

    def response(self, observed, slopes):
        """Predict both observers from the changing tract at each harmonic.

        Approximate the fixed-window derivative by sharing each resolved
        line between neighboring FFT bins. A full replay measures the actual
        finite window, including breath and changes in the source.
        """
        periodic, gain = derivatives(observed.power, self.groups, slopes)
        bins = observed.pitch[:, None] * self.orders * (FFT_SIZE / RATE)
        left = bins.astype(int).clip(0, len(FILTERS) - 2)
        mix = (bins - left).clip(0., 1.)[:, :, None]
        response = (1. - mix) * FILTERS[left] + mix * FILTERS[left + 1]
        shares = observed.power[:, :, None] * response
        fixed = np.einsum("thb,thd->tbd", shares, slopes - gain[:, None])
        fixed /= shares.sum(axis=1)[:, :, None] + 1.e-6
        return np.concatenate((periodic, fixed), axis=1), gain

    def error(self, observed):
        return self.goal - self.levels(observed)

    def corrections(self, observed):
        ref = self.reference
        cents = 1200. * np.log2(ref.pitch / observed.pitch)
        level = ref.level - observed.level
        air = smooth((ref.air - observed.air).clip(-12., 12.), 5., axis=0)
        return np.stack((smooth(cents.clip(-33., 33.), .92),
                         smooth(level.clip(-7., 7.), .94), air @ [.12, .63, .25]))

    def excess_air_db(self, observed):
        """Signed diffuse excess where the two cycle clocks agree."""
        ref = self.reference
        cents = abs(1200. * np.log2(ref.pitch / observed.pitch))
        matched = ref.voiced & observed.voiced & (cents < 50.)
        if 2 * matched.sum() < len(matched):
            return 0.
        # Mistuned cycles can look like noise. A median over matched
        # periods also keeps brief bursts from drying out the whole vowel.
        excess = (observed.air[matched] - ref.air[matched]) @ _AIR_WEIGHTS
        return float(np.median(excess))

    def compare(self, observed):
        ref = self.reference
        cents = np.abs(1200. * np.log2(ref.pitch / observed.pitch))
        hits = observed.voiced & (cents < 50.)
        level = np.mean(abs(observed.level - ref.level))
        error = self.error(observed)
        timbre = np.sum(self.weights * (np.hypot(error, 3.) - 3.))
        air = abs(smooth(ref.air - observed.air, 4., axis=0)).mean(axis=0)
        return Difference(float(timbre), float(level), float(np.mean(np.minimum(cents, 100.))),
                          float(hits.mean()), float(air @ _AIR_WEIGHTS))


@dataclass(frozen=True)
class Difference:
    timbre: float
    level_db: float
    pitch_cents: float
    agreement: float
    noise_db: float

    @property
    def cost(self):
        return (self.timbre + .18 * self.level_db + .020 * self.pitch_cents
                + 5. * (1. - self.agreement) + .009 * self.noise_db)

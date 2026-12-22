"""Apply a reflex-driven pitch gesture to one voiced physical note."""

from dataclasses import dataclass
from numbers import Integral, Real

import numpy as np
import parselmouth
from scipy.ndimage import gaussian_filter1d as smooth

from voice_inversion import ADDUCTION, PITCH, PRESSURE, ease, level, singing_melody
from voice_motion import HOP, MAXIMUM, MINIMUM, NAMES, RATE, RESPONSE, Renderer, _poses

_RELEASE = NAMES.index("release_bool")
_RAMP = .115 * RATE
_TREND_HOPS = 13.
_EDGE_MARGIN = .035 * RATE
_CONTEXT = .120 * RATE


def _number(value, lower, upper, label):
    if (not isinstance(value, Real) or isinstance(value, (bool, np.bool_))
            or not lower <= value <= upper):
        raise ValueError(f"{label} must be from {lower:g} to {upper:g}")
    return float(value)


def _locked_pitch(wave, time, expected):
    pitch, confidence = singing_melody(wave, time)
    locked = (confidence >= .72) & (abs(1200. * np.log2(pitch / expected)) <= 85.)
    if locked.mean() >= .95 and not np.any(~locked & ((expected < 56.) | (expected > 855.))):
        return locked

    # The usual tracker is low-pass filtered and has a speech-oriented range.
    # When that leaves a doubtful stretch, test the unfiltered waveform with autocorrelation.
    estimate = parselmouth.Sound(wave, RATE).to_pitch_ac(
        time_step=.005, pitch_floor=max(28., .42 * float(expected.min())),
        pitch_ceiling=min(2350., 2.25 * float(expected.max())), silence_threshold=.02,
    )
    selected = estimate.selected_array
    reliable = (selected["frequency"] > 0.) & (selected["strength"] >= .74)
    if reliable.any():
        at = estimate.xs()
        alternative = np.interp(time, at[reliable], selected["frequency"][reliable])
        confirmed = np.interp(time, at, reliable, left=0., right=0.) >= .80
        locked |= confirmed & (abs(1200. * np.log2(alternative / expected)) <= 85.)
    return locked


def _voice(wave, rows, positions):
    # Render drops the response lead. Compare the pitch command to acoustic
    # evidence at its corresponding output sample, on a local analysis track.
    clock = positions * HOP - RESPONSE
    first = max(0, int(clock[0] - _CONTEXT))
    last = min(len(wave), int(clock[-1] + _CONTEXT))
    fragment = wave[first:last]
    samples = clock - first
    tracked = _locked_pitch(fragment, samples / RATE, rows[positions, PITCH]) & (level(fragment, samples) > -55.)
    driven = ((rows[positions, PRESSURE] >= 140.) & (rows[positions, ADDUCTION] >= .48)
              & (rows[positions, _RELEASE] == 0.))
    return tracked, driven


def _run_lengths(active):
    edges = np.flatnonzero(np.diff(np.r_[False, active, False])).reshape(-1, 2)
    return edges[:, 1] - edges[:, 0]


def _preserved(before, after):
    """Limit both total lost voicing and the longest new gap at 5 ms spacing."""
    lost = before & ~after
    return (np.count_nonzero(lost) <= max(2., .03 * len(lost))
            and np.max(_run_lengths(lost), initial=0) <= 3)


@dataclass(frozen=True)
class PitchGesture:
    """Keep the matching straight note for measuring the motor's contribution."""

    controls: np.ndarray
    wave: np.ndarray
    changed: tuple[int, int]
    straight: np.ndarray


def vibrato(renderer: Renderer, controls: np.ndarray, start: float, end: float, cents: float, *,
            rate: float = 5.4, variation: float = .18, seed: int = 722, lead: float = .22
            ) -> tuple[np.ndarray, np.ndarray, tuple[int, int]]:
    """Return the edited motion, native replay, and inclusive changed-row bounds.

    A true no-op returns the original replay with row bounds ``(-1, -1)``.
    """
    edit = pitch_gesture(renderer, controls, start, end, cents, rate=rate, variation=variation, seed=seed, lead=lead)
    return edit.controls, edit.wave, edit.changed


def pitch_gesture(renderer: Renderer, controls: np.ndarray, start: float, end: float, cents: float, *,
                  rate: float = 5.4, variation: float = .18, seed: int = 722, lead: float = .22) -> PitchGesture:
    """Play one note and retain its pitch contour with the reflex turned off.

    Start and end are seconds on the motion's 5 ms clock. The selected note
    retains its slow log-pitch trend under two 115 ms smooth fades. A zero
    depth omits the motor and attenuates existing vibrato.
    """
    duration = renderer.samples / RATE
    start = _number(start, 0., duration, "vibrato start in seconds") * RATE
    end = _number(end, 0., duration, "vibrato end in seconds") * RATE
    cents = _number(cents, 0., 120., "vibrato depth in cents")
    rate = _number(rate, 3.5, 8.25, "vibrato rate in Hz")
    variation = _number(variation, 0., .35, "vibrato variation")
    lead = _number(lead, 0., .55, "vibrato lead in seconds")
    if not isinstance(seed, Integral) or isinstance(seed, (bool, np.bool_)) or not 1 <= seed <= 4294967295:
        raise ValueError("vibrato seed must be an integer from 1 to 4294967295")
    if end - start < 2. * _RAMP - 1.e-7:
        raise ValueError("select at least 230 ms within one voiced note for vibrato")

    original = _poses(controls, renderer.samples, 2)
    baseline = renderer.render(original)
    clock = np.arange(len(original)) * HOP
    selected = np.flatnonzero((clock >= start) & (clock <= end))
    tracked, driven = _voice(baseline, original, selected)
    good = tracked & driven
    voiced = np.flatnonzero(good)
    if not len(voiced):
        raise ValueError("no reliably voiced note in this span. Select a sustained vowel")
    first, last = voiced[[0, -1]]
    if first * HOP > _EDGE_MARGIN or (len(selected) - 1 - last) * HOP > _EDGE_MARGIN:
        raise ValueError("the vibrato span extends beyond the voiced note. Move its endpoints inside the vowel")
    positions = selected[first:last + 1]
    active = slice(first, last + 1)
    if (not driven[active].all() or good[active].mean() < .92
            or np.max(_run_lengths(~good[active]), initial=0) > 4):
        raise ValueError("the vibrato span contains an unvoiced break. Select a single continuous note")
    # Any small uncertain edge is left untouched. Do not let a neighboring
    # note or an unvoiced control value contribute to the smoothed trend.
    attack = clock[positions[0]] if first else start
    release = clock[positions[-1]] if last < len(selected) - 1 else end
    if release - attack < 2. * _RAMP - 1.e-7:
        raise ValueError("less than 230 ms of reliable voicing remains within the vibrato span")

    pitch = original[positions, PITCH].astype(float)
    contour = 1200. * np.log2(pitch)
    if np.max(abs(np.diff(contour)), initial=0.) > 75.:
        raise ValueError("the vibrato span crosses a rapid pitch change. Select one note")
    trend = smooth(contour, _TREND_HOPS, mode="nearest")
    envelope = ease(clock[positions], attack, attack + _RAMP) * (1. - ease(clock[positions], release - _RAMP, release))
    straight = original.copy()
    straight[positions, PITCH] = pitch * np.exp2(envelope * (trend - contour) / 1200.)
    if cents:
        motor_time = (clock[positions] - start) / HOP + lead * RATE / HOP
        count = int(np.ceil(motor_time[-1])) + 1
        motor = np.asarray(renderer.reflex(rate, variation, int(seed), count))
        if motor.shape != (count,) or motor.dtype != np.dtype("<f4") or not np.isfinite(motor).all():
            raise RuntimeError("voice_mirror returned an invalid reflex excursion")
        trend += cents * np.interp(motor_time, np.arange(count), motor)
    offset = envelope * (trend - contour)
    lowest, highest = 1200. * np.log2([MINIMUM[PITCH], MAXIMUM[PITCH]], dtype=float)
    if np.any((contour + offset < lowest - 1.e-8) | (contour + offset > highest + 1.e-8)):
        raise ValueError("vibrato would exceed the physical pitch range. Reduce its depth")

    result = original.copy()
    result[positions, PITCH] = pitch * np.exp2(offset / 1200.)
    changed = np.flatnonzero(result[:, PITCH] != original[:, PITCH])
    if not len(changed):
        return PitchGesture(result, baseline, (-1, -1), straight)

    wave = renderer.render(result)
    first_sample = max(0, changed[0] * HOP - RESPONSE)
    last_sample = min(len(wave), (changed[-1] + 1) * HOP - RESPONSE + RATE // 20)
    if np.max(abs(wave[first_sample:last_sample])) >= 1.:
        raise ValueError("vibrato produces a full-scale peak. Lower the note's gain")
    stable, _ = _voice(wave, result, positions)
    if not _preserved(good[active], stable):
        raise ValueError("vibrato destabilizes the voiced note. Reduce its depth or select a steadier span")
    return PitchGesture(result, wave, (int(changed[0]), int(changed[-1])), straight)

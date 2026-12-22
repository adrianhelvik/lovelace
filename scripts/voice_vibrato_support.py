"""Coordinate breathing and posture with a previously rendered pitch gesture."""

from dataclasses import dataclass

import numpy as np
import parselmouth
from scipy.ndimage import gaussian_filter1d as smooth

from voice_inversion import PITCH, PRESSURE, ease
from voice_motion import (
    HOP, MAXIMUM, MEDIAL_MAXIMUM, MEDIAL_MINIMUM, MEDIAL_NAMES, MINIMUM, NAMES, RATE, RESPONSE,
    Renderer, _poses,
)
from voice_vibrato import _number, _preserved, _voice

# Desired acoustic change for an upward semitone and its quadrature.
# The values describe an artistic goal for one vocal colour.
_TARGET = np.array([1.1 - .30j, -.12j])  # Level and brightness in dB per semitone.
_WEIGHT = np.array([1., .78])
_PENALTY = np.array([.335, .38, .40])
_ACTUATORS = ("breath", "folds", "mouth")

# Each probe follows a broad coordinated movement. Keep the measured
# mix and the physical step sizes separate so the units remain visible.
_BREATH = 1.47 * .09  # Natural log of the pressure ratio.
_FOLD = (
    (MEDIAL_NAMES.index("adduction_fraction"), -.84, .031),
    (MEDIAL_NAMES.index("weight_relative"), -1.12, .12),
    (MEDIAL_NAMES.index("spread_fraction"), .81, .058),
    (MEDIAL_NAMES.index("medial_rounding_ratio"), .38, .037),
)
_ORAL = NAMES.index("velum_mm2")
_MOVING = np.array([*range(_ORAL), PRESSURE, *(axis for axis, _, _ in _FOLD)])
_MOUTH = np.array([-.36, -.90, -.71, .56, .61])
# Locations along the tract, spatial widths in sections and steps in log radius.
_REGIONS = ((3., 2.2, .033), (7., 2.2, .036), (13.4, 5.7, .037), (15.8, 2.5, .038), (20.8, 1.6, .037))
_WIDTHS = np.array([step * np.exp(-.5 * ((np.arange(_ORAL) - center) / width) ** 2)
                    for center, width, step in _REGIONS])

_WINDOW = np.hanning(840)
_OFFSETS = np.arange(len(_WINDOW)) - len(_WINDOW) // 2
_FFT = 2048
_FREQUENCIES = np.fft.rfftfreq(_FFT, 1. / RATE)
_UPPER = _FREQUENCIES < 7000.
_BRIGHTNESS = _UPPER / (1. + np.exp(-(_FREQUENCIES - 1750.) / 230.))


def _audio(wave, samples):
    wave = np.asarray(wave)
    if wave.shape != (samples,) or wave.dtype.kind != "f" or not np.isfinite(wave).all():
        raise ValueError("expected one finite floating-point replay of the renderer's duration")
    return wave


def _solve(responses, residual):
    """Fit complex coefficients in the three unit disks.

    The in-phase probe supplies the quadrature slope by rotation. Fix
    a saturated actuator and solve again for the remaining directions.
    """
    matrix = _WEIGHT[:, None] * responses
    target = _WEIGHT * residual
    fixed = np.zeros(len(_PENALTY), dtype=bool)
    weights = np.zeros(len(_PENALTY), dtype=complex)
    for _ in _PENALTY:
        available = np.flatnonzero(~fixed)
        free = matrix[:, available]
        gram = free.conj().T @ free + np.diag(_PENALTY[available] ** 2)
        weights[available] = np.linalg.solve(gram, free.conj().T @ (target - matrix[:, fixed] @ weights[fixed]))
        largest = available[np.argmax(abs(weights[available]))]
        if abs(weights[largest]) <= 1.:
            break
        weights[largest] /= abs(weights[largest])
        fixed[largest] = True
    return weights


def _change(rows, selection, signal, weights):
    """Change only the three actuator directions on the authored pitch rows."""
    phase = np.column_stack((weights.real, weights.imag))
    pose = rows[selection].astype(float)
    pose[:, PRESSURE] *= np.exp(signal @ (_BREATH * phase[0]))
    for column, amount, step in _FOLD:
        if column < pose.shape[1]:
            pose[:, column] += (signal @ (amount * phase[1])) * step
    movement = signal @ (_MOUTH[:, None] * phase[2]).T @ _WIDTHS
    pose[:, :_ORAL] *= np.exp(2. * movement)
    low, high = (MINIMUM, MAXIMUM) if pose.shape[1] == len(NAMES) else (MEDIAL_MINIMUM, MEDIAL_MAXIMUM)
    columns = _MOVING[_MOVING < pose.shape[1]]
    where = np.ix_(selection, columns)
    old = rows[where]
    bounded = np.clip(pose[:, columns], low[columns], high[columns])
    result = rows.copy()
    # Retain the original representation of unchanged values, including
    # signed zero on an authored closure or unpressurized row.
    result[where] = np.where(bounded == old, old, bounded)
    return result


@dataclass(frozen=True)
class _Section:
    index: np.ndarray
    time: np.ndarray
    signal: np.ndarray
    phase: np.ndarray
    changed: np.ndarray

    @classmethod
    def build(cls, original, rows, straight, start, end, rate):
        """Separate the motor cycle from pitch drift and its second harmonic."""
        clock = np.arange(len(rows)) * HOP / RATE
        index = np.flatnonzero((clock >= start) & (clock <= end))
        clock = clock[index]
        tone = 12. * np.log2(rows[:, PITCH].astype(float) / straight[:, PITCH])
        tone[:index[0]] = 0.
        tone[index[-1] + 1:] = 0.
        speed = np.gradient(smooth(tone, 1.4))[index] / (2. * np.pi * rate * HOP / RATE)
        gate = ease(clock, start, start + .080) * (1. - ease(clock, end - .080, end))
        tone = tone[index]
        velocity = speed * gate
        time = 2. * (clock - start) / (end - start) - 1.
        window = np.sqrt(gate)
        basis = np.column_stack((np.ones_like(time), time, time ** 2, tone, velocity,
                                 tone ** 2 - velocity ** 2, 2. * tone * velocity))
        design = basis * window[:, None]
        if np.linalg.cond(design) >= 2.e5:
            return None
        projection = np.linalg.pinv(design) * window[None, :]
        changed = rows[index, PITCH] != original[index, PITCH]
        return cls(index, clock - RESPONSE / RATE, np.column_stack((tone, velocity)),
                   projection[3] + 1j * projection[4], changed)


@dataclass(frozen=True)
class _Observation:
    pitch: complex
    color: np.ndarray
    locked: np.ndarray
    levels: np.ndarray


def _observe(wave, rows, section):
    # Use the same 5 ms pitch clock for the two 35 ms Hann measurements.
    # The level and brightness calculations only cover the requested note.
    pitch = parselmouth.Sound(wave, RATE).to_pitch_ac(
        time_step=HOP / RATE, pitch_floor=70, pitch_ceiling=980, silence_threshold=.021,
    )
    at = pitch.xs()
    tracks = pitch.selected_array
    good = (tracks["frequency"] > 0.) & (tracks["strength"] >= .64)
    if not good.any():
        return None
    midi = 69. + 12. * np.log2(tracks["frequency"][good] / 440.)
    frequency = np.interp(section.time, at[good], midi)
    first = max(0, np.searchsorted(at, section.time[0]) - 1)
    last = np.searchsorted(at, section.time[-1], side="right") + 1
    at_features = at[first:last]
    sample = np.rint(at_features * RATE).astype(int)[:, None] + _OFFSETS
    grain = np.where((sample >= 0) & (sample < len(wave)), wave[sample.clip(0, len(wave) - 1)], 0.)
    power = abs(np.fft.rfft(grain * _WINDOW, n=_FFT)) ** 2
    level = 10. * np.log10(np.maximum(1.e-10, power.sum(axis=1) * (2. / (_FFT * (_WINDOW ** 2).sum()))))
    brightness = 10. * np.log10(np.maximum(1.e-10, power @ _BRIGHTNESS))
    brightness -= 10. * np.log10(np.maximum(1.e-10, power[:, _UPPER].sum(axis=1)))
    levels = np.array([np.interp(section.time, at_features, x) for x in (level, brightness)])
    command = 69. + 12. * np.log2(rows[section.index, PITCH].astype(float) / 440.)
    locked = ((np.interp(section.time, at, good, left=0., right=0.) >= .5)
              & (abs(frequency - command) <= .85) & (levels[0] > -55.))
    return _Observation(section.phase @ frequency, levels @ section.phase, locked, levels)


def support_vibrato(renderer: Renderer, original: np.ndarray, pitch_rows: np.ndarray, pitch_wave: np.ndarray,
                    start: float, end: float, *, straight: np.ndarray, rate: float = 5.4,
                    strength: float = 1.) -> tuple[np.ndarray, np.ndarray, dict]:
    """Return supported controls, exact physical replay and a JSON receipt.

    Times follow the score's 5 ms command clock, as in ``vibrato``.
    ``straight`` is the same note's zero-depth pitch gesture, including
    its local trend and fades. ``original`` is the immediate pre-vibrato
    motion. The three motions have the same duration and v1/v2 layout.
    The supplied replay is used verbatim if the optional edit abstains.
    """
    start = _number(start, 0., renderer.samples / RATE, "start seconds")
    end = _number(end, start, renderer.samples / RATE, "end seconds")
    rate = _number(rate, 3.5, 8.25, "motor rate in Hz")
    strength = _number(strength, 0., 1., "support strength")
    if end == start:
        raise ValueError("the vibrato end must follow its start")
    original, rows, straight = (_poses(pose, renderer.samples, 2) for pose in (original, pitch_rows, straight))
    if original.shape != rows.shape or rows.shape != straight.shape:
        raise ValueError("original, pitch-only and straight motion must have the same layout and duration")
    wave = _audio(pitch_wave, renderer.samples)
    clock = np.arange(len(rows)) * HOP / RATE
    inside = (clock >= start) & (clock <= end)
    nonpitch = np.arange(rows.shape[1]) != PITCH
    if any(not np.array_equal(pose[inside][:, nonpitch], original[inside][:, nonpitch]) for pose in (rows, straight)):
        raise ValueError("the pitch-only and straight edits may change only pitch within the note")
    receipt = {"strength": strength, "probes": 0}

    def unchanged(status):
        return rows, wave, {**receipt, "status": status}

    if not strength:
        return unchanged("disabled")
    changed = np.flatnonzero(inside & (rows[:, PITCH] != original[:, PITCH]))
    if not len(changed):
        return unchanged("no pitch change")
    if np.array_equal(rows[inside, PITCH], straight[inside, PITCH]):
        return unchanged("straight note")
    if (changed[-1] - changed[0] + 1) * HOP * rate / RATE < 2. or np.count_nonzero(inside) < 24:
        return unchanged("insufficient cycles")
    try:
        section = _Section.build(original, rows, straight, start, end, rate)
    except np.linalg.LinAlgError:
        return unchanged("ill-conditioned phase")
    if section is None:
        return unchanged("ill-conditioned phase")
    active = section.changed
    selected = section.index[active]
    first = max(0, int(section.time[0] * RATE))
    last = min(len(wave), int(section.time[-1] * RATE) + RATE // 20)
    if not np.any(abs(wave[first:last]) > .0003):
        return unchanged("silence")
    try:
        before = _observe(wave, rows, section)
    except parselmouth.PraatError:
        return unchanged("unreliable pitch-only note")
    if before is None or before.locked[active].mean() < .92:
        return unchanged("unreliable pitch-only note")

    def replay(pose):
        signal = _audio(renderer.render(pose), renderer.samples)
        return signal, _observe(signal, pose, section)

    movement = section.signal[active]
    try:
        responses = []
        for probe in np.eye(len(_ACTUATORS), dtype=complex):
            receipt["probes"] += 1
            _, observation = replay(_change(rows, selected, movement, probe))
            if observation is None or not _preserved(before.locked[active], observation.locked[active]):
                return unchanged("unstable probe")
            responses.append(observation.color - before.color)
        goal = before.pitch * _TARGET
        weights = strength * _solve(np.column_stack(responses), goal - before.color)
        if not np.isfinite(weights).all():
            return unchanged("unreliable slopes")
        candidate = _change(rows, selected, movement, weights)
        touched = np.flatnonzero(np.any(candidate.view(np.uint32) != rows.view(np.uint32), axis=1))
        if not len(touched):
            return unchanged("no posture change")
        supported, after = replay(candidate)
    except np.linalg.LinAlgError:
        return unchanged("unreliable slopes")
    except parselmouth.PraatError:
        return unchanged("unreliable replay")

    if (after is None or not _preserved(before.locked[active], after.locked[active])
            or np.max(abs(supported[first:last])) >= 1.
            or np.any((abs(supported) >= 1.) & (abs(wave) < 1.))
            or abs(after.pitch - before.pitch) > max(.035, .14 * abs(before.pitch))):
        return unchanged("stability fallback")
    # Confirm the same local check used for the pitch edit. The acoustic
    # observer above has a different pitch range and a whole-take threshold.
    voiced, _ = _voice(wave, rows, selected)
    current, driven = _voice(supported, candidate, selected)
    if not driven.all() or not _preserved(voiced, current):
        return unchanged("voicing fallback")
    slow_change = smooth(after.levels - before.levels, 20., axis=1)
    if np.any(np.max(abs(slow_change[:, active]), axis=1) > [1.25, 1.0]):
        return unchanged("dynamics fallback")
    old = np.linalg.norm(_WEIGHT * (before.color - goal))
    new = np.linalg.norm(_WEIGHT * (after.color - goal))
    if not new < old:
        return unchanged("no measured benefit")
    receipt.update(status="applied", first_changed_row=int(touched[0]), last_changed_row=int(touched[-1]),
                   weighted_error_db_per_semitone={"before": float(old), "after": float(new)},
                   actuators={name: {"in_phase": float(value.real), "lead": float(value.imag)}
                              for name, value in zip(_ACTUATORS, weights, strict=True)})
    return candidate, supported, receipt

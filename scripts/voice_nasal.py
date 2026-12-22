"""Shape an explicitly timed final nasal on the physical movement stream."""

from numbers import Real

import numpy as np

from voice_inversion import ease, level, melody
from voice_motion import (
    HOP, MAXIMUM, MEDIAL_MAXIMUM, MEDIAL_MINIMUM, MEDIAL_NAMES, MINIMUM, NAMES,
    RATE, RESPONSE, Renderer,
)

_VELUM, _PRESSURE, _ADDUCTION, _PITCH = (NAMES.index(name) for name in (
    "velum_mm2", "pressure_pa", "adduction_fraction", "pitch_hz",
))
_TENSION = NAMES.index("tension_relative")
_ASPIRATION = NAMES.index("aspiration_fraction")
_LEAKAGE = NAMES.index("leakage_fraction")
_FOLD_GAIN = NAMES.index("fold_gain_linear")
_JET_GAIN = NAMES.index("jet_gain_linear")
_JET_STRENGTH = NAMES.index("jet_strength_relative")
_RELEASE = NAMES.index("release_bool")
_LEAD = .124
_MAX_RELEASE = .235
_RESTORE = .018
_MS = RATE // 1000

# Area caps in mm², from the back of each contact toward the lips.
_CONTACTS = {
    "m": (18, (62., 19., 2.5, .16)),
    "n": (16, (92., 20., .26, 4., 50.)),
    "ŋ": (12, (24., .22, 3.8, 28., 92.)),
}


def _runs(active):
    return np.flatnonzero(np.diff(np.r_[False, active, False])).reshape(-1, 2)


def _vowel(controls, relative, clock, wave):
    loudness = level(wave, clock, 7.)
    actual, confidence = melody(wave, clock / RATE)
    pitch_error = abs(1200. * np.log2(actual / controls[:, _PITCH]))
    window = (relative >= -.205) & (relative <= -.075)
    cutoff = max(-55., float(np.max(loudness[window])) - 16.)
    usable = (window & (confidence > .73) & (pitch_error <= 100.) & (loudness > cutoff)
              & (controls[:, _PRESSURE] > 140.) & (controls[:, _ADDUCTION] > .48)
              & (controls[:, _RELEASE] == 0.))
    runs = [(start, end) for start, end in _runs(usable) if end - start >= 5 and relative[end - 1] >= -.150]
    if not runs:
        raise ValueError("no reliable preceding vowel; mark the nasal directly after a clearly voiced vowel")
    start, end = runs[-1]
    recent = slice(max(start, end - 15), end)
    return np.median(controls[recent], axis=0).astype(float), float(np.median(loudness[recent]))


def _check_following(wave, onset, duration, vowel_level, restore):
    # Score annotation identifies the coda. A renewed onset after a short
    # quiet gap is evidence that replacing the rest would hide another gesture.
    start = max(0, int((onset - .008) * RATE) // _MS * _MS)
    samples = np.arange(start, len(wave), _MS)
    loudness = level(wave, samples, 1.5)
    quiet = min(-63., vowel_level - 30.)
    audible = max(-55., quiet + 13.)
    # A louder attack can also emerge from a low murmur that never reaches silence.
    for floor, restart in ((quiet, audible), (min(-55., vowel_level - 22.), max(-50., vowel_level - 13.))):
        gaps = _runs(loudness < floor)
        endings = gaps[gaps[:, 1] - gaps[:, 0] >= 7, 1]
        peaks = _runs(loudness >= restart)
        starts = peaks[peaks[:, 1] - peaks[:, 0] >= 4, 0]
        if len(endings) and len(starts) and starts[-1] >= endings[0] and samples[starts[-1]] >= onset * RATE:
            raise ValueError("the nasal would cover a later attack; mark the actual final nasal or trim to this ending")
    if restore:
        boundary = (onset + duration - _RESTORE) * RATE
        attacks = _runs(loudness >= audible)
        later = attacks[(attacks[:, 1] - attacks[:, 0] >= 4) & (samples[attacks[:, 1] - 1] >= boundary)]
        if len(later):
            raise ValueError("the source stays audible past the nasal release; mark the actual final nasal or trim to this ending")


def _gesture(original, relative, duration, vowel, phoneme, restore):
    result = original.astype(float, copy=True)
    carry = ease(relative, -.098, -.015)[:, None]
    for columns in (slice(None, _PITCH), slice(_TENSION, _FOLD_GAIN + 1), slice(len(NAMES), None)):
        result[:, columns] += carry * (vowel[columns] - result[:, columns])
    pitch = result[:, _PITCH]
    pitch *= np.exp(ease(relative, -.044, .024) * np.log(vowel[_PITCH] / pitch))

    nasal = ease(relative, -_LEAD, -.032)
    port = result[:, _VELUM]
    target = np.clip(vowel[_VELUM], 92., 155.)
    port += nasal * (np.maximum(port, target) - port)
    first, caps = _CONTACTS[phoneme]
    area = result[:, first:first + len(caps)]
    width = np.sqrt(area)
    close = ease(relative, -.075, -.012)[:, None]
    area[:] = (width + close * (np.minimum(width, np.sqrt(caps)) - width)) ** 2

    hush = ease(relative, -.081, -.018)
    air = result[:, _ASPIRATION:_LEAKAGE + 1]
    air += hush[:, None] * (np.minimum(vowel[_ASPIRATION:_LEAKAGE + 1], [.06, .035]) - air)
    result[:, [_JET_GAIN, _JET_STRENGTH]] *= (1. - hush)[:, None]
    result[:, _PRESSURE] *= 1. - ease(relative, .35 * duration, .91 * duration)
    result[:, _ADDUCTION] += ease(relative, .69 * duration, .94 * duration) * (.20 - result[:, _ADDUCTION])
    result[:, _FOLD_GAIN] *= 1. - ease(relative, .48 * duration, .88 * duration)

    restored = relative >= duration - _RESTORE if restore else np.zeros(len(relative), dtype=bool)
    if restore:
        resume = ease(relative, duration - _RESTORE, duration)[:, None]
        result += resume * (original - result)
    result[:, _RELEASE] = original[:, _RELEASE]
    result[(relative > -.020) & ~restored, _RELEASE] = 0.
    if result.shape[1] == len(MEDIAL_NAMES):
        return np.clip(result, MEDIAL_MINIMUM, MEDIAL_MAXIMUM)
    return np.clip(result, MINIMUM, MAXIMUM)


def _murmur(wave, controls, clock, relative, duration):
    # Recheck the full coupled instrument, including the acoustic load of the new seal.
    hz, confidence = melody(wave, clock / RATE)
    core = (relative >= .016) & (relative <= .43 * duration)
    pitch_error = abs(1200. * np.log2(hz / controls[:, _PITCH]))
    valid = core & (confidence > .72) & (pitch_error <= 85.)
    if np.count_nonzero(valid) < max(3, .65 * np.count_nonzero(core)):
        raise ValueError("the instrument cannot sustain this nasal; place it after a stable voiced note")
    return float(np.median(level(wave, clock[valid], 7.)))


def terminal_nasal(renderer: Renderer, motion: np.ndarray, phoneme: str, onset: float):
    """Return the shaped controls, their physical replay, and the changed row range.

    ``onset`` is in output seconds. The gesture changes rows from at most
    124 ms before the onset through at most 235 ms after it. Subsequent
    rows and the input layout are kept. Every acoustic observation is from
    the supplied motion or the running instrument's proposed edit.
    """
    if not isinstance(phoneme, str) or phoneme not in _CONTACTS:
        raise ValueError("choose m, n or ŋ for the terminal nasal")
    if not isinstance(onset, Real) or isinstance(onset, (bool, np.bool_)):
        raise ValueError("set the nasal onset to a finite number of seconds")
    if not 0. <= onset <= renderer.samples / RATE:
        raise ValueError("set the nasal onset to a finite number of seconds within the take")
    onset_sample = float(onset) * RATE
    if not .11 * RATE <= onset_sample <= renderer.samples - .085 * RATE:
        raise ValueError("place the nasal after a voiced vowel and leave at least 85 ms for its release")
    remaining = (renderer.samples - onset_sample) / RATE
    stock = renderer.render(motion)
    controls = np.asarray(motion, dtype=np.float32)
    clock = np.arange(len(controls)) * HOP - RESPONSE
    relative = (clock - onset_sample) / RATE
    vowel, vowel_level = _vowel(controls, relative, clock, stock)
    duration = min(remaining, _MAX_RELEASE)
    restore = remaining > duration
    _check_following(stock, onset, duration, vowel_level, restore)

    edited = (-_LEAD < relative) & (relative < duration)
    rows = controls.copy()
    rows[edited] = _gesture(controls[edited], relative[edited], duration, vowel, phoneme, restore)
    preview = renderer.render(rows)
    murmur = _murmur(preview, rows, clock, relative, duration)
    correction = float(np.clip(vowel_level - 7. - murmur, -5., 8.))
    t = relative[edited]
    mix = ease(t, -.076, .020) * (1. - ease(t, .54 * duration, .88 * duration))
    rows[edited, _FOLD_GAIN] = np.minimum(rows[edited, _FOLD_GAIN] * 10. ** (mix * correction / 20.), MAXIMUM[_FOLD_GAIN])
    wave = renderer.render(rows)
    _murmur(wave, rows, clock, relative, duration)

    changed = np.flatnonzero(np.any(rows.view(np.uint32) != controls.view(np.uint32), axis=1))
    if not len(changed):
        raise ValueError("the terminal gesture leaves this motion unchanged")
    start = max(0, int(clock[changed[0]]))
    end = min(len(wave), round(onset_sample + duration * RATE))
    tail_peak = (abs(wave[end:]) >= 1.) & (abs(stock[end:]) < 1.)
    if np.max(abs(wave[start:end])) >= 1. or tail_peak.any():
        raise ValueError("the nasal produces a full-scale peak; lower the ending's source gain before shaping")
    tail = level(wave, np.arange(end - 8 * _MS, end, _MS), 1.5)
    if np.max(tail) > max(-55., vowel_level - 28.):
        raise ValueError("the nasal is still loud at the release boundary; allow more space for the ending")
    return rows, wave, (int(changed[0]), int(changed[-1]))

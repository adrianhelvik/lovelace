"""Optional source correction after the core of an ending held vowel."""

from dataclasses import dataclass
from numbers import Integral

import numpy as np
from scipy.ndimage import gaussian_filter1d as smooth, maximum_filter1d
from scipy.signal import butter, sosfilt

from voice_inversion import GAINS, ease, level, melody
from voice_motion import HOP, NAMES, RATE, Renderer, _poses

_AIR = [NAMES.index("aspiration_fraction"), NAMES.index("leakage_fraction")]
_HIGH_PASS = butter(5, 3000., btype="highpass", fs=RATE, output="sos")
_JOIN_HOPS = 18
_MIN_HOPS = 20
_MAX_HOPS = 70
_REPLAYS = 6
_MAX_ADDED_LEVEL_DB = 2.4
_MAX_MEAN_LEVEL_DB = .36


@dataclass(frozen=True)
class _Bands:
    level: np.ndarray
    high: np.ndarray

    @classmethod
    def measure(cls, wave, clock):
        return cls(level(wave, clock, 5.), level(sosfilt(_HIGH_PASS, wave), clock, 4.))

    def excess(self, desired):
        """Discount broad level error before asking for a color change."""
        difference = self.high.clip(-85.) - desired.high.clip(-82.)
        return (difference - .84 * (self.level - desired.level).clip(-25., 25.)).clip(-26., 42.)

    def color_error(self, desired, region):
        a, b = self.high[region].clip(-80.), desired.high[region].clip(-80.)
        level_error = self.level[region] - desired.level[region]
        return np.array([abs(a - b).mean(), abs(a - b - level_error).mean()])


def _runs(mask):
    edges = np.flatnonzero(np.diff(np.r_[False, mask, False])).reshape(-1, 2)
    return edges[:, 1] - edges[:, 0]


def _attenuation(values, cap, rate):
    """Limit dB per hop in both directions, returning to zero at each end."""
    values = np.r_[0., values.clip(0., cap), 0.]
    ramp = np.arange(len(values)) * rate
    from_left = np.minimum.accumulate(values - ramp) + ramp
    from_right = np.minimum.accumulate((values + ramp)[::-1])[::-1] - ramp
    return np.minimum(from_left, from_right)[1:-1].clip(0., cap)


def _context(guide, pitch, confidence, end):
    """Find the end of the original voicing and protect a following sound."""
    start = end - 15
    core = slice(start, end + 1)
    steady = np.median(guide.level[core])
    voiced = confidence > .72
    if steady < -50. or voiced[core].mean() < .75:
        return "no reliable held vowel", 0

    after = slice(end + 1, None)
    db = guide.level[after]
    high = guide.high[after]
    audible = db > max(-61., steady - 35.)
    hiss = audible & (high > -58.) & (high - db > -8.)
    if _runs(hiss).max(initial=0) >= 3:
        return "protect frication", 0
    if audible[_MAX_HOPS:].any():
        return "later speech", 0

    f0 = np.median(pitch[core][voiced[core]])
    match = voiced[after] & audible & (abs(12. * np.log2(pitch[after] / f0)) < 1.25)
    until = 0
    for row in np.flatnonzero(match) + 1:
        if row - until > 4:
            break
        until = int(row)

    later = np.arange(len(db)) > until + 3
    contour = smooth(db, 1.)
    rise = contour - np.minimum.accumulate(contour)
    restarted = later & voiced[after] & (db > max(-54., steady - 24.)) & (rise > 5.)
    attack = later & (contour > steady - 8.) & (rise > 8.)
    if max(_runs(restarted).max(initial=0), _runs(attack).max(initial=0)) >= 3:
        return "later attack", 0
    if not audible.any() or steady - np.median(db[min(until, len(db) - 1):]) < 6.:
        return "no quieting release", 0
    return None, until


def _pitch_safe(clock, tested, original, guide, supported):
    after_hz, after_confidence = melody(supported, clock / RATE)
    before_hz, before_confidence = original
    ref_hz, ref_confidence = guide
    relative = 1200. * np.log2(after_hz / before_hz)
    locked = (before_confidence > .72) & (ref_confidence > .72) & tested
    locked &= abs(1200. * np.log2(before_hz / ref_hz)) <= 85.
    lost = locked & ((after_confidence <= .72) | (abs(relative) > 45.))
    added = tested & (ref_confidence < .35) & (before_confidence <= .72) & (after_confidence > .72)
    return max(lost.sum(), added.sum()) <= 2


def _apply(original, index, field, gain, darkness, strength):
    """Adjust four levels while leaving the synthesizer's geometry and drive intact."""
    source = original[index].astype(float)
    aspiration = _attenuation(field * darkness * (.12 + .36 * strength), 8., .7)
    leakage = _attenuation(field * 2.1, 38., 2.4)
    jet = _attenuation(field * (.129 + 1.171 * strength), 26., 1.6)
    # The signed adjustment uses two slope-limited halves. Their sum
    # cannot move by more than 1.4 dB in one 5 ms hop.
    balance = _attenuation(gain, 9., .7) - _attenuation(-gain, 8., .7)
    controls = original.copy()
    air_db = np.column_stack((aspiration, leakage))
    controls[np.ix_(index, _AIR)] = source[:, _AIR] * 10. ** (-air_db / 20.)
    gain_db = np.column_stack((balance, balance - jet))
    prior = source[:, GAINS]
    controls[index, GAINS] = np.minimum(prior * 10. ** (gain_db / 20.), np.maximum(prior, 24.))
    return controls


@dataclass
class _Withdrawal:
    """Local source change, with slower gain compensation between trials."""

    envelope: np.ndarray
    darkness: np.ndarray
    strength: np.ndarray
    gain_weight: np.ndarray
    gain_target: np.ndarray
    field: np.ndarray
    balance: np.ndarray

    def propose(self, rows, step, index, observed, desired, original):
        if step == 1:
            # Learn how much level the first spectral proposal removes
            # before trying to recover it with output gain.
            drop = maximum_filter1d(smooth(original.level[index] - observed.level[index], .8), 3)
            self.field *= 1. - .72 * ease(drop, 2.2, 7.5)
        if step in (2, 4):
            # Stop draining the source where the compensating gain cannot
            # restore level without a sudden change of envelope.
            loss = abs(observed.level[index] - desired.level[index]) - abs(original.level[index] - desired.level[index])
            self.field *= 1. - .55 * ease(maximum_filter1d(loss, 5), .45, 2.1)
        gain_error = (self.gain_target - observed.level[index]).clip(-16., 16.)
        self.balance += (1.04 * self.gain_weight * smooth(gain_error, .59)).clip(-6., 6.)
        self.balance = self.balance.clip(-8., 9.)
        return _apply(rows, index, self.field * self.envelope, self.balance, self.darkness, self.strength)


def _withdrawal(desired, original, index, end, steady, voiced_until):
    target_db = desired.level[index]
    ref_dark = target_db - desired.high[index]
    offset = index - end
    weight = ease(offset, 1., 6.) * ease(target_db, -68., -54.)
    shade = weight * ease(steady - target_db, 3., 10.) * ease(ref_dark, 4., 13.)
    shade *= ease(offset, max(0, voiced_until - 15), max(5, voiced_until - 9))

    excess = original.excess(desired)[index]
    envelope = shade * ease(maximum_filter1d(smooth(excess, 1.15), 5), .9, 6.)
    # Pull back aspiration and jet gain more strongly only where the
    # absolute excess corroborates the change in relative brightness.
    strength = ease(smooth(original.high[index] - desired.high[index], 1.2), 7., 19.)
    strength *= ease(ref_dark, 9., 21.)
    darkness = ease(ref_dark, 10., 23.)
    gain_weight = ease(offset, 1., 6.) * ease(target_db, -68., -59.)
    gain_weight *= ease(maximum_filter1d(envelope, 5), .015, .22)
    gain_target = target_db.clip(original.level[index] - 2., original.level[index] + 2.)
    field = .62 * np.maximum(smooth(excess, .97), 0.)
    return _Withdrawal(envelope, darkness, strength, gain_weight, gain_target, field, np.zeros_like(field))


def refine_release(renderer: Renderer, reference, controls, wave, end_row):
    """Return optional post-hold controls, native replay and a JSON receipt.

    ``end_row`` is the inclusive core boundary on the 5 ms motion clock.
    The reference supplies acoustic measurements only. An abstention
    returns the passed motion and replay unchanged. This optional edit
    is intended only for the final hold of the take.
    """
    samples = renderer.samples
    rows = _poses(controls, samples, 2)
    wanted, current = np.asarray(reference), np.asarray(wave)
    if any(signal.dtype.kind not in "fiu" or signal.shape != (samples,) or not np.isfinite(signal).all()
           for signal in (wanted, current)):
        raise ValueError("release requires finite mono reference and replay of the same duration")
    if (not isinstance(end_row, Integral) or isinstance(end_row, (bool, np.bool_))
            or not 0 <= end_row * HOP < samples):
        raise ValueError("end_row must be an audible 5 ms motion row")
    end = int(end_row)
    attempted = 0

    def keep(status):
        return controls, wave, {"status": status, "replays": attempted}

    if end < _JOIN_HOPS or samples - end * HOP < _MIN_HOPS * HOP:
        return keep("incomplete context")
    clock = np.arange(0, samples, HOP)
    desired = _Bands.measure(wanted, clock)
    guide_pitch = melody(wanted, clock / RATE)
    reason, voiced_until = _context(desired, *guide_pitch, end)
    if reason is not None:
        return keep(reason)

    stop = min(end + _MAX_HOPS + 1, len(clock))
    index = np.arange(end + 1, stop)
    join = slice(end - _JOIN_HOPS, end + _JOIN_HOPS + 1)
    steady = np.median(desired.level[end - 15:end + 1])
    original = _Bands.measure(current, clock)
    plan = _withdrawal(desired, original, index, end, steady, voiced_until)
    if np.max(plan.envelope, initial=0.) <= .12 or not np.any(rows[index][:, [*_AIR, GAINS.start + 1]] > 0.):
        return keep("no excess in a quiet tail")
    evaluated = (clock >= end * HOP) & (desired.level > max(-61., steady - 35.))
    focused = index[(plan.envelope > .12) & evaluated[index]]
    if not len(focused):
        return keep("no audible excess")
    audible = (desired.level > max(-61., steady - 35.)) | (original.level > -64.)
    release_and_join = clock >= (end - _JOIN_HOPS) * HOP
    observed = original
    previous = abs(original.level - desired.level)
    start_error = original.color_error(desired, evaluated)
    focused_before = original.color_error(desired, focused)
    ceiling = np.maximum(.98, abs(current))
    original_pitch = None
    result = None
    merit = start_error.sum()
    for step in range(_REPLAYS):
        candidate = plan.propose(rows, step, index, observed, desired, original)
        if np.array_equal(candidate, rows):
            break
        attempted += 1
        rendered = renderer.render(candidate)
        if rendered.shape != current.shape or not np.isfinite(rendered).all():
            break
        observed = _Bands.measure(rendered, clock)
        error = observed.color_error(desired, evaluated)
        if (np.any(error > start_error - .08) or error.sum() >= merit
                or np.any(observed.color_error(desired, focused) > focused_before - .4)):
            continue
        # Count newly audible frames as well as sound already in either take.
        checked = release_and_join & (audible | (observed.level > -64.))
        added = (abs(observed.level - desired.level) - previous).clip(0.)
        worst = max(np.max(added[join]), np.max(added[checked], initial=0.))
        mean = max(np.mean(added[join]), np.mean(added[checked]))
        if np.any(abs(rendered) > ceiling) or worst >= _MAX_ADDED_LEVEL_DB or mean >= _MAX_MEAN_LEVEL_DB:
            continue
        score = error.sum() + .12 * worst + 1.25 * mean
        if score >= merit:
            continue
        if original_pitch is None:
            original_pitch = melody(current, clock / RATE)
        if not _pitch_safe(clock, checked, original_pitch, guide_pitch, rendered):
            continue
        updated = np.flatnonzero(np.any(candidate[index] != rows[index], axis=1))
        merit = score
        result = candidate, rendered, {
            "status": "applied",
            "first_changed_row": int(index[updated[0]]), "last_changed_row": int(index[updated[-1]]),
            "hf_error_before_db": float(start_error[0]), "hf_error_after_db": float(error[0]),
            "relative_hf_error_before_db": float(start_error[1]), "relative_hf_error_after_db": float(error[1]),
            "max_added_level_error_db": float(worst), "mean_added_level_error_db": float(mean),
        }
    if result is None:
        return keep("no safe spectral improvement")
    candidate, rendered, receipt = result
    return candidate, rendered, {**receipt, "replays": attempted}

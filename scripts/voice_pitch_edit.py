"""Retarget steady voiced notes by changing their physical controls."""

from dataclasses import dataclass, fields

import numpy as np
import parselmouth
from scipy.ndimage import gaussian_filter1d as smooth, maximum_filter1d, minimum_filter1d
from scipy.signal import find_peaks

from voice_harmonics import Spectrum, db, measure, project
from voice_inversion import GAINS, PITCH, ease, singing_melody
from voice_motion import HOP, MAXIMUM, MEDIAL_MAXIMUM, MEDIAL_MINIMUM, MINIMUM, NAMES, RATE, RESPONSE, Renderer, _poses
from voice_sustain import intervals

_PRESSURE = NAMES.index("pressure_pa")
_ADDUCTION = NAMES.index("adduction_fraction")
_GAIN = GAINS.start
_RELEASE = NAMES.index("release_bool")
_ORAL = slice(0, 22)
_TRACT = slice(0, 23)
_PARTIALS = np.arange(1, 97)
_BANDS = np.array([[65., 1100.], [1100., 2300.], [2300., 4700.], [4700., 8300.]])
_WEIGHTS = np.array([1.30, .34, .70, 1.65, .28])
_FLOORS = np.array([1.e-4, 1.e-4, 2.e-4, 2.e-4, 1.e-3])
_SIGNATURE = np.array([180., 280., 400., 550., 740., 1000., 1400., 1780., 2220., 2800., 3400.])
_PEAKS = np.arange(110., 4350., 10.)
_LOG_WIDTH_LIMIT = .19
_MINIMUM_HOLD = 40  # Hops, within an independently detected longer acoustic hold.

# Broad local movements keep the proposal close to the authored vowel.
_POSITIONS = np.linspace(0., 1., 22)
_BASIS = np.column_stack([
    np.exp(-.5 * ((_POSITIONS - center) / width) ** 2)
    for center, width in ((.16, .19), (.40, .15), (.62, .13), (.79, .12), (.98, .095))
])


def _cents(pitch, reference):
    return 1200. * np.log2(pitch / reference)


def _track(wave, clock, request, watch):
    hz, voice = singing_melody(wave, clock)
    uncertain = watch & ((voice < .74) | (abs(_cents(hz, request)) > 50.))
    if not uncertain.any():
        return hz, voice

    # A second, unfiltered AC estimate can corroborate a weak high F0. The
    # requested pitch only accepts or rejects a measured alternative.
    hint = np.median(request[watch])
    pitch = parselmouth.Sound(wave, RATE).to_pitch_ac(
        time_step=.005, pitch_floor=max(36., .36 * hint),
        pitch_ceiling=min(2200., 2.9 * hint), silence_threshold=.025,
    )
    values = pitch.selected_array
    usable = (values["frequency"] > 0.) & (values["strength"] >= .74)
    if usable.any():
        at = pitch.xs()
        alternative = np.interp(clock, at[usable], values["frequency"][usable])
        confident = np.interp(clock, at, usable, left=0., right=0.) >= .80
        accept = uncertain & confident & (abs(_cents(alternative, request)) <= 50.)
        hz = np.where(accept, alternative, hz)
        voice = np.where(accept, 1., voice)
    return hz, voice


@dataclass
class _Sound:
    wave: np.ndarray
    time: np.ndarray
    spectrum: Spectrum
    locked: np.ndarray

    @property
    def frequencies(self):
        return self.spectrum.pitch[:, None] * _PARTIALS

    @property
    def noise(self):
        return db(np.sum(10. ** (self.spectrum.air / 10.), axis=1))


def _observe(wave, clock, poses, acoustic_rows, watch, track=None):
    time = np.arange((len(wave) + HOP - 1) // HOP) * HOP / RATE
    request = np.interp(time, clock, poses[:, PITCH])
    if track is None:
        tracked = np.interp(time, clock, watch, left=0., right=0.) > 0.
        track = _track(wave, time, request, tracked)
    if len(acoustic_rows) <= 160:
        spectrum = measure(wave, acoustic_rows, _PARTIALS, track)
    else:
        parts = [measure(wave, rows, _PARTIALS, track) for rows in
                 np.array_split(acoustic_rows, (len(acoustic_rows) + 159) // 160)]
        spectrum = Spectrum(**{
            field.name: np.concatenate([getattr(part, field.name) for part in parts]) for field in fields(Spectrum)
        })
    locked = spectrum.voiced & (abs(_cents(spectrum.pitch, request[acoustic_rows])) <= 50.)
    return _Sound(wave, time[acoustic_rows], spectrum, locked)


def _ranges(mask):
    return [slice(a, b) for a, b in np.flatnonzero(np.diff(np.r_[False, mask, False])).reshape(-1, 2)
            if b - a >= _MINIMUM_HOLD]


def _fade(region, hops=11):
    count = region.stop - region.start
    steps = np.arange(count)
    return ease(np.minimum(steps, count - 1 - steps), 0., min(hops, count / 3.))


def _span(values):
    return maximum_filter1d(values, 17, axis=0) - minimum_filter1d(values, 17, axis=0)


def _steady(poses):
    shape = smooth(np.log(np.maximum(poses[:, _ORAL], .25)), 3., axis=0)
    drift = np.quantile(_span(shape), .82, axis=1)
    pitch = smooth(_cents(poses[:, PITCH].astype(float), 1.), 2.)
    return ((drift < .40) & (_span(pitch) < 105.) & (poses[:, _PRESSURE] > 250.)
            & (poses[:, _ADDUCTION] > .50) & (poses[:, _RELEASE] == 0.) & (poses[:, _ORAL].min(axis=1) > .14))


def _response(renderer, shapes, frequencies):
    # Keep the native 64-bin contract while covering upper partials on low notes.
    hz = np.broadcast_to(frequencies, (len(shapes), frequencies.shape[-1]))
    blocks = (hz.shape[1] + 63) // 64
    if blocks == 1:
        return renderer.tract_response(shapes, hz)
    padded = np.pad(hz, ((0, 0), (0, 64 * blocks - hz.shape[1])))
    gain, slope = renderer.tract_response(np.repeat(shapes, blocks, axis=0), padded.reshape(-1, 64))
    return (gain.reshape(len(shapes), -1)[:, :hz.shape[1]],
            slope.reshape(len(shapes), -1, shapes.shape[1])[:, :hz.shape[1]])


def _color(power, frequencies, slopes=None):
    # The first band is H1. Middle and upper bands use H1 as their reference.
    bank = (frequencies[:, :, None] >= _BANDS[:, 0]) & (frequencies[:, :, None] < _BANDS[:, 1])
    bank = np.concatenate((np.broadcast_to((_PARTIALS == 1)[None, :, None], (*power.shape, 1)), bank), axis=2)
    energy = power * (frequencies <= _BANDS[-1, 1])
    energy = energy / energy.sum(axis=1, keepdims=True).clip(1.e-15)
    shares = project(energy, bank)[:, len(_PARTIALS):] + _FLOORS
    colors = db(shares)
    colors[:, 2:4] -= colors[:, :1]
    if slopes is None:
        return colors
    mean = np.einsum("th,thk->tk", energy, slopes)
    change = energy[:, :, None] * (slopes - mean[:, None])
    jacobian = np.einsum("thb,thk->tbk", bank, change) / shares[:, :, None]
    jacobian[:, 2:4] -= jacobian[:, :1]
    return colors, jacobian


def _loss(residual):
    return float(np.mean((np.hypot(residual, 3.) - 3.) @ _WEIGHTS))


def _upper_balance(sound, select):
    hz = sound.frequencies[select]
    power = sound.spectrum.power[select]
    upper = np.sum(power * ((hz >= 2300.) & (hz < 4700.)), axis=1)
    return db(upper / power[:, 0].clip(1.e-6))


def _oral_change(areas, delta):
    return np.where(areas >= .05, np.minimum(areas * np.exp(2. * delta), MAXIMUM[_ORAL]), areas)


def _deformation(renderer, geometry, power, hz, goal):
    native_hz = hz.clip(0., 10000.)
    baseline, _ = _response(renderer, geometry, native_hz)
    signature, _ = _response(renderer, geometry, _SIGNATURE)

    def evaluate(option):
        proposal = geometry.copy()
        proposal[:, _ORAL] = _oral_change(geometry[:, _ORAL], _BASIS @ option)
        valid = (proposal[:, _ORAL] < MAXIMUM[_ORAL]) & (geometry[:, _ORAL] >= .05)
        level, slopes = _response(renderer, proposal, native_hz)
        scaled = power * 10. ** ((level - baseline).clip(-35., 35.) / 10.)
        color, jac = _color(scaled, hz, (slopes[:, :, _ORAL] * valid[:, None]) @ _BASIS)
        gain, slopes = _response(renderer, proposal, _SIGNATURE)
        drift = gain - signature
        curve = (slopes[:, :, _ORAL] * valid[:, None]) @ _BASIS
        residual = goal - color
        cost = _loss(residual) + .024 * np.mean(drift ** 2) + 10. * (option @ option)
        return cost, residual, jac, drift, curve

    option = np.zeros(_BASIS.shape[1])
    current = evaluate(option)
    beginning = current[0]
    for _ in range(4):
        cost, residual, jac, drift, curve = current
        robust = _WEIGHTS / np.hypot(residual, 3.)
        weight = .048 / len(_SIGNATURE)
        hessian = (np.einsum("nki,nk,nkj->ij", jac, robust, jac)
                   + weight * np.einsum("nki,nkj->ij", curve, curve)) / len(jac)
        rhs = (np.einsum("nki,nk->i", jac, robust * residual)
               - weight * np.einsum("nki,nk->i", curve, drift)) / len(jac)
        step = np.linalg.solve(hessian + 24. * np.eye(len(option)), rhs - 20. * option)
        for factor in (1., .5, .25):
            proposal = option + factor * step
            proposal /= max(1., np.max(abs(_BASIS @ proposal)) / _LOG_WIDTH_LIMIT)
            trial = evaluate(proposal)
            if trial[0] < cost:
                option, current = proposal, trial
                break
        else:
            break
    return _BASIS @ option if beginning - current[0] >= .08 else None


def _keeps_vowel(renderer, geometry, delta):
    post = geometry.copy()
    post[:, _ORAL] = _oral_change(geometry[:, _ORAL], delta)
    levels, _ = _response(renderer, np.concatenate((geometry, post)), _PEAKS)
    before, after = np.split(levels, 2)
    for original, moved in zip(before, after, strict=True):
        peaks = [find_peaks(curve, prominence=4., distance=12)[0][:2] for curve in (original, moved)]
        if any(len(pair) < 2 for pair in peaks):
            return False
        shift = abs(_cents(_PEAKS[peaks[1]], _PEAKS[peaks[0]]))
        if np.any(shift > [325., 135.]) or np.mean((original - moved) ** 2) > 9.:
            return False
    return True


def _peak_safe(before, after, clock, region):
    start = max(0, round(clock[region.start] * RATE))
    stop = min(len(after), round(clock[region.stop - 1] * RATE) + RATE // 20)
    return np.max(abs(after[start:stop])) <= max(.995, np.max(abs(before[start:stop]))) + 1.e-6


def _matches(before, after, active, cents):
    locked = active & before.locked
    if not locked.any() or np.any(locked & ~after.locked):
        return False
    drift = _cents(after.spectrum.pitch[locked], before.spectrum.pitch[locked])
    return np.percentile(abs(drift), 95) <= cents


def _level_match(rows, anchor, current, clock, region):
    here = (current.time >= clock[region.start]) & (current.time <= clock[region.stop - 1])
    valid = anchor.locked & current.locked & here
    delta = (anchor.spectrum.level - current.spectrum.level).clip(-9., 12.)
    correction = smooth(np.where(valid, delta, 0.), 3.) / smooth(valid.astype(float), 3.).clip(.20)
    gain = 10. ** (_fade(region, 14) * np.interp(clock[region], current.time, correction) / 20.)
    rows[region, _GAIN] = np.minimum(rows[region, _GAIN] * gain, MAXIMUM[_GAIN])


def _surface(rows, region, upper_error):
    if len(rows[0]) == len(NAMES):
        rows = np.column_stack((rows, np.ones((len(rows), 2), dtype=np.float32)))
    else:
        rows = rows.copy()
    factor = np.array([.88, 1.15] if upper_error > 0. else [1.1, .88])
    surface = rows[region, len(NAMES):] * np.exp(_fade(region)[:, None] * np.log(factor))
    rows[region, len(NAMES):] = surface.clip(MEDIAL_MINIMUM[-2:], MEDIAL_MAXIMUM[-2:])
    return rows


def _edit_note(renderer, rows, clock, region, anchor, stock, observe, shape_allowed):
    first, last = clock[[region.start, region.stop - 1]]
    inside = (stock.time >= first) & (stock.time <= last)
    core = inside & (stock.time >= first + .050) & (stock.time <= last - .050)
    shared = core & anchor.locked & stock.locked
    selects = np.flatnonzero(shared)
    if len(selects) < 5:
        return rows, None
    selects = selects[np.linspace(0, len(selects) - 1, min(len(selects), 15)).round().astype(int)]
    goal = _color(anchor.spectrum.power[selects], anchor.frequencies[selects])
    upper_goal = _upper_balance(anchor, shared)

    def error(sound):
        result = _color(sound.spectrum.power[selects], sound.frequencies[selects]) - goal
        return _loss(result), float(np.median(_upper_balance(sound, shared) - upper_goal))

    leveled = rows.copy()
    _level_match(leveled, anchor, stock, clock, region)
    gain = observe(leveled)
    if not _matches(stock, gain, inside, 15.) or not _peak_safe(stock.wave, gain.wave, clock, region):
        return rows, None
    receipt = {"rows": [int(region.start), int(region.stop)], "oral": False, "medial": False}
    if not shape_allowed:
        return (rows, None) if np.array_equal(leveled[region], rows[region]) else (leveled, receipt)

    commands = np.rint((stock.time[selects] - clock[0]) * RATE / HOP).astype(int)
    templates = rows[commands, _TRACT].astype(float)
    guard_shapes = np.vstack((templates[0], np.median(templates, axis=0), templates[-1]))
    delta = _deformation(renderer, templates, gain.spectrum.power[selects], gain.frequencies[selects], goal)
    best, current = leveled, gain
    loss, upper = error(current)

    def audition(proposal):
        # Rebalance from the unmodified target gain, never compound corrections.
        proposal[region, _GAIN] = rows[region, _GAIN]
        playback = observe(proposal)
        _level_match(proposal, anchor, playback, clock, region)
        return proposal, observe(proposal)

    if delta is not None:
        fade = _fade(region)[:, None]
        for scale in (1., .75, .50):
            if not _keeps_vowel(renderer, guard_shapes, scale * delta):
                continue
            proposal = leveled.copy()
            proposal[region, _ORAL] = _oral_change(rows[region, _ORAL], fade * scale * delta)
            proposal, playback = audition(proposal)
            new_loss, new_upper = error(playback)
            if (new_loss < loss - .12 and abs(new_upper) <= abs(upper) + .60
                    and _matches(gain, playback, inside, 22.) and _peak_safe(gain.wave, playback.wave, clock, region)):
                best, current, loss, upper = proposal, playback, new_loss, new_upper
                receipt["oral"] = True

    if abs(upper) >= 3.:
        proposal, playback = audition(_surface(best, region, upper))
        new_loss, new_upper = error(playback)
        if (new_loss < loss - .18 and abs(new_upper) < abs(upper) - .50
                and _matches(current, playback, inside, 15.) and _peak_safe(gain.wave, playback.wave, clock, region)
                and np.median(playback.noise[selects] - current.noise[selects]) <= 3.):
            best = proposal
            receipt["medial"] = True
    return (rows, None) if np.array_equal(best[region], rows[region]) else (best, receipt)


def retarget_pitch(renderer: Renderer, original: np.ndarray, shifted: np.ndarray) -> tuple[np.ndarray, dict]:
    """Return assisted controls and a JSON-compatible receipt for a supplied pitch edit.

    The unshifted motion should include the intended non-pitch performance edits.
    The shifted motion supplies the requested pitch and baseline dynamics. Only
    reliably periodic, steady shifted notes receive corrections. This offline
    operation can leave large edits thin or unstable. It cannot restore voicing.
    """
    original = _poses(original, renderer.samples, 2)
    shifted = np.asarray(shifted)
    if shifted.shape != original.shape or shifted.dtype.kind not in "fiu" or not np.isfinite(shifted).all():
        raise ValueError("the shifted controls must be finite and match the original motion's layout and duration")
    with np.errstate(over="ignore", invalid="ignore"):
        target = shifted.astype(np.float32, copy=True)
    if not np.isfinite(target).all() or np.any(target[:, PITCH] <= 0.):
        raise ValueError("the shifted motion needs finite physical controls and a positive pitch")
    changed = target[:, PITCH] != original[:, PITCH]
    receipt = {"notes": [], "limited_pitch_rows": [], "limited_gain_rows": 0, "status": "unchanged"}
    if not changed.any():
        return _poses(target, renderer.samples, 2), receipt

    gain_above_limit = changed & (target[:, _GAIN] > MAXIMUM[_GAIN])
    target[gain_above_limit, _GAIN] = MAXIMUM[_GAIN]
    receipt["limited_gain_rows"] = int(np.count_nonzero(gain_above_limit))
    outside = (target[:, PITCH] < MINIMUM[PITCH]) | (target[:, PITCH] > MAXIMUM[PITCH])
    if renderer.samples < RATE * .38:
        receipt["status"] = "no steady note"
        return _poses(target, renderer.samples, 2), receipt
    clock = (np.arange(len(original)) * HOP - RESPONSE) / RATE
    time = np.arange((renderer.samples + HOP - 1) // HOP) * HOP / RATE
    anchor_wave = renderer.render(original)
    request = np.interp(time, clock, original[:, PITCH])
    watch = np.interp(time, clock, original[:, _PRESSURE]) > 150.
    track = _track(anchor_wave, time, request, watch)
    if outside.any():
        near = maximum_filter1d(track[1] > .72, 5)
        voiced = np.interp(clock, time, near, left=0., right=0.) > 0.
        extreme = (original[:, PITCH] < 60.) | (original[:, PITCH] > 1600.)
        driven = (original[:, _PRESSURE] > 150.) & (original[:, _ADDUCTION] > .50)
        if np.any(outside & (voiced | (extreme & driven))):
            raise ValueError("a shifted voiced pitch is outside the 32–2100 Hz range. Reduce the pitch edit")
        target[outside, PITCH] = np.clip(target[outside, PITCH], MINIMUM[PITCH], MAXIMUM[PITCH])
        receipt["limited_pitch_rows"] = np.flatnonzero(outside).tolist()
    target = _poses(target, renderer.samples, 2)

    held = np.zeros(len(target), dtype=bool)
    for a, b in intervals(anchor_wave, track):
        held |= (clock >= time[a]) & (clock <= time[b])
    eligible = held & changed & ~outside & _steady(original) & _steady(target)
    receipt["status"] = "no steady note"
    if not _ranges(eligible):
        return target, receipt

    acoustic_rows = np.arange(4, len(time) - 4, 2)
    anchor = _observe(anchor_wave, clock, original, acoustic_rows, eligible, track)

    def observe(poses):
        return _observe(renderer.render(poses), clock, poses, acoustic_rows, eligible)

    stock = observe(target)
    reliable = anchor.locked & stock.locked & (anchor.spectrum.level > -48.)
    reliable &= (anchor.noise < -10.) & (stock.noise < -10.)
    eligible &= np.interp(clock, stock.time, reliable, left=0., right=0.) >= .75
    result, current = target, stock
    for region in _ranges(eligible):
        allowed = np.max(abs(_cents(target[region, PITCH], original[region, PITCH]))) <= 1200.1
        proposal, note = _edit_note(renderer, result, clock, region, anchor, current, observe, allowed)
        if note is not None:
            result, current = proposal, observe(proposal)
            receipt["notes"].append(note)
    if receipt["notes"]:
        reference = stock.locked & anchor.locked
        if np.count_nonzero(reference & ~current.locked) > max(2, .02 * reference.sum()):
            receipt["notes"] = []
            receipt["status"] = "voicing fallback"
            return target, receipt
        receipt["status"] = "assisted"
    return result, receipt

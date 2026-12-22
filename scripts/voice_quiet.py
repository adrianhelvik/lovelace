"""Recover soft periodic passages on the offline 5 ms motion clock."""

from dataclasses import dataclass

import numpy as np
from scipy.fft import rfft
from scipy.integrate import cumulative_trapezoid
from scipy.ndimage import binary_closing, maximum_filter1d, minimum_filter1d, uniform_filter1d
from scipy.ndimage import gaussian_filter1d as smooth
from scipy.signal import butter, find_peaks, resample_poly, sosfiltfilt

from voice_motion import RATE
from voice_pitch import ease, level, pitch_periodicity, singing_melody


def _bandpass(low, order):
    return butter(order, [low, 4200.], btype="bandpass", fs=RATE, output="sos")


# Start with the fundamental. The second band can still detect the period
# from upper harmonics if low-frequency noise masks a soft note.
_OBSERVATIONS = ((_bandpass(82., 3), .78), (_bandpass(280., 5), .675))
_PERIOD_OFFSETS = np.arange(-420, 421, 4)
_PERIOD_BATCH = 2048
_BASS_BOUNDARY = 190.
_LINE_WINDOW = np.hanning(round(.060 * RATE))
_LINE_WEIGHT = _LINE_WINDOW.sum()
_LINE_OFFSETS = np.arange(len(_LINE_WINDOW)) - len(_LINE_WINDOW) // 2
_LINE_FFT = 4096
_PHASE_STRIDE = 4


def _active_runs(active):
    return np.flatnonzero(np.diff(np.r_[False, active, False])).reshape(-1, 2)


def _local_periods(wave, clock, filters):
    """Estimate periods after normalizing the filtered wave by its local RMS."""
    band = sosfiltfilt(filters, wave)
    rms = np.sqrt(uniform_filter1d(band ** 2, round(.055 * RATE)).clip(1.e-15))
    normalized = band / np.maximum(.0008 * rms.max(), rms)
    pitch, confidence = pitch_periodicity(normalized, clock)
    return band, pitch, confidence


def _period_support(wave, clock, pitch, selected):
    """Correlate an unnormalized 35 ms excerpt with itself one period earlier."""
    score = np.zeros(len(clock))
    frames = np.flatnonzero(selected)
    if not frames.size:
        return score

    # Batch the frame windows so the temporary arrays stay small on long takes.
    timeline = np.arange(len(wave), dtype=float)
    for start in range(0, len(frames), _PERIOD_BATCH):
        batch = frames[start:start + _PERIOD_BATCH]
        centers = np.rint(RATE * clock[batch]).astype(int)
        samples = centers[:, None] + _PERIOD_OFFSETS
        delayed = samples - (RATE / pitch[batch])[:, None]
        current = wave[samples.clip(0, len(wave) - 1)]
        prior = np.interp(delayed, timeline, wave)
        power = np.mean(current ** 2, axis=1) * np.mean(prior ** 2, axis=1)
        score[batch] = np.mean(current * prior, axis=1) / np.sqrt(power + 1.e-28)
    return score


def _sustained_regions(pitch, stable, extend):
    """Require a steady core, then follow the pitch into and out of it."""
    interior = uniform_filter1d(stable.astype(float), 19, mode="constant") >= .58
    continuous = binary_closing(interior, np.ones(6))
    cents = 1200. * np.log2(pitch)
    selected = np.zeros_like(stable)
    for start, end in _active_runs(continuous):
        if end - start < 21:
            continue
        change = abs(np.diff(cents[start:end]))
        if np.percentile(change, 90) > 55. or change.max() > 260.:
            continue
        # A low line with almost no movement can be electrical hum.
        if np.ptp(cents[start:end]) < 3.5 and np.median(pitch[start:end]) < 145.:
            continue
        for _ in range(22):
            if start and extend[start - 1] and abs(cents[start] - cents[start - 1]) < 95.:
                start -= 1
            if end < len(pitch) and extend[end] and abs(cents[end - 1] - cents[end]) < 95.:
                end += 1
        selected[start:end] = True
    return selected


def _phase_support(wave, clock, pitch, selected, filters):
    """Check repeated shape about 30 ms away along the proposed pitch track."""
    frames = np.flatnonzero(selected)
    quality = np.zeros(len(clock))
    if not frames.size:
        return quality

    rate = RATE / _PHASE_STRIDE
    band = resample_poly(sosfiltfilt(filters, wave), 1, _PHASE_STRIDE)
    samples = np.arange(len(band))
    hz = np.interp(samples / rate, clock, pitch)
    phase = cumulative_trapezoid(hz, dx=1. / rate, initial=0.)
    offsets = np.arange(-90, 91, 2)
    for start in range(0, len(frames), _PERIOD_BATCH):
        batch = frames[start:start + _PERIOD_BATCH]
        centers = np.rint(clock[batch] * rate).astype(int)
        cycles = np.maximum(np.rint(.030 * pitch[batch]), 2.)
        points = (centers[:, None] + offsets).clip(0, len(band) - 1)
        now = band[points]
        now_energy = np.mean(now ** 2, axis=1)
        for direction in (-1, 1):
            target = phase[points] + direction * cycles[:, None]
            moved = np.interp(target, phase, samples)
            prior = np.interp(moved, samples, band)
            energy = np.mean(prior ** 2, axis=1) * now_energy
            quality[batch] += .5 * np.mean(now * prior, axis=1) / np.sqrt(energy + 1.e-26)
    return quality


def _spectral_offsets(frame, minimum_db=-88.):
    """Measure the equivalent tuning error of neighbouring lines in anchor Hz."""
    amplitude = 2. * abs(np.fft.rfft(frame * _LINE_WINDOW, n=_LINE_FFT)) / _LINE_WEIGHT
    db = 20. * np.log10(amplitude + 1.e-12)
    peaks, _ = find_peaks(db, prominence=8.)
    # Bins in the roughly 260–4160 Hz observation band at 24 kHz.
    peaks = peaks[(peaks >= 44) & (peaks <= 710)]
    if not peaks.size:
        return 0., np.inf, np.inf
    left, middle, right = (db[peaks + step] for step in (-1, 0, 1))
    adjustment = .5 * (left - right) / (left - 2. * middle + right)
    hz = (peaks + adjustment) * RATE / _LINE_FFT
    # The anchor sits above the rumble filter's knee and can be H2
    # of a pitch up to the main observer's 855 Hz ceiling.
    anchoring = (hz >= 330.) & (hz <= 1_710.) & (middle >= minimum_db)
    if not anchoring.any():
        return 0., np.inf, np.inf
    anchor = int(np.argmax(np.where(anchoring, middle, -np.inf)))
    frequency = hz[anchor]
    other = hz[middle >= middle[anchor] - 27.]

    def offset(partials):
        orders = np.asarray(partials)
        expected = frequency * orders
        delta = abs(other[:, None] - expected)
        nearby = delta <= np.maximum(9., .014 * expected)
        return float(np.min(np.where(nearby, delta / orders, np.inf)))

    direct = offset((2., 3., 4., 5.)) if frequency <= 855. else np.inf
    return frequency, direct, offset((1.5,))


def _line_track(wave, clock, selected, volume):
    """Observe raw line spacing in a band that discounts the rumble."""
    band = sosfiltfilt(_OBSERVATIONS[-1][0], wave)
    centers = np.rint(clock * RATE).astype(int)
    hz = np.zeros(len(clock))
    direct = np.full(len(clock), np.inf)
    half = direct.copy()
    for i in np.flatnonzero(selected):
        frame = band[(centers[i] + _LINE_OFFSETS).clip(0, len(wave) - 1)]
        # A peak must be audible in its own right and appreciable
        # against the broadband input, even when the band is very weak.
        hz[i], direct[i], half[i] = _spectral_offsets(frame, max(-88., volume[i] - 32.))
    # A moving pitch sweeps a wider band during the 60 ms analysis window.
    # With a steady line, require substantially closer harmonic tuning.
    sweep = maximum_filter1d(hz, 11) - minimum_filter1d(hz, 11)
    tolerance = 1.5 + .35 * sweep
    return hz, direct <= tolerance, half <= tolerance


def _witnessed_pitch(hz, direct, half):
    """Choose a divisor independently on each sustained spectral ridge."""
    present = hz > 0.
    cents = 1200. * np.log2(np.maximum(hz, 1.))
    changes = (present[1:] != present[:-1]) | (abs(np.diff(cents)) > 95.)
    edges = np.flatnonzero(np.r_[True, changes, True])
    pitch = hz.copy()
    witness = np.zeros_like(present)
    for start, stop in zip(edges[:-1], edges[1:], strict=True):
        if not present[start] or stop - start < 21:
            continue
        run = slice(start, stop)
        # At 1.5 times the anchor, H3 establishes the lower octave if
        # the anchor is H2. When the evidence disagrees, leave the ridge alone.
        odd = half[run].mean()
        if odd >= .58:
            pitch[run] *= .5
            evidence = direct[run] | half[run]
        elif odd <= .25 and direct[run].mean() >= .58:
            evidence = direct[run]
        else:
            continue
        # Nearby corroboration follows a brief missing partial without
        # carrying the ridge past an unsupported break.
        density = uniform_filter1d(evidence.astype(float), 15, mode="nearest")
        witness[run] = density >= .52
    return pitch, witness


def _unsteady_claims(wave, clock, pitch, repaired):
    """Reject a claimed run without coherence beyond a few periods."""
    groups = binary_closing(repaired, np.ones(11)) | repaired
    runs = [
        slice(start, stop) for start, stop in _active_runs(groups) if repaired[start:stop].sum() >= 15
    ]
    reject = np.zeros_like(repaired)
    if not runs:
        return reject
    first, second = (_phase_support(wave, clock, pitch, repaired, filters) for filters, _ in _OBSERVATIONS)
    for run in runs:
        active = repaired[run]
        if max(np.median(first[run][active]), np.median(second[run][active])) < .35:
            reject[run] = active
    return reject


def _octave_without_odd_partials(wave, clock, candidate, disputed):
    """Accept a recovered octave only if the lower period lacks its own lines."""
    accepted = np.zeros_like(disputed)
    if not disputed.any():
        return accepted

    frequencies = np.fft.rfftfreq(_LINE_FFT, 1. / RATE)
    orders = np.arange(1, 12, 2)
    odd = np.zeros(len(clock), dtype=bool)
    for i in np.flatnonzero(disputed):
        center = round(clock[i] * RATE)
        frame = wave[(center + _LINE_OFFSETS).clip(0, len(wave) - 1)]
        spectrum = 20. * np.log10(2. * abs(rfft(frame * _LINE_WINDOW, n=_LINE_FFT))
                                 / _LINE_WEIGHT + 1.e-12)
        peaks, _ = find_peaks(spectrum, height=max(-100., spectrum.max() - 35.), prominence=9.)
        expected = .5 * candidate[i] * orders
        near = abs(frequencies[peaks, None] - expected) <= np.maximum(6., .008 * expected)
        odd[i] = near.any()

    # Rumble can briefly cross one of these frequencies. Only persistent
    # lines support the lower period, and isolated changes cannot raise it.
    for start, stop in _active_runs(disputed):
        run = slice(start, stop)
        if stop - start >= 21 and odd[run].mean() < .30:
            accepted[run] = True
    return accepted


def _recheck_quiet(wave, clock, pitch, repaired, volume, audible, base_pitch, base_voice):
    """Cross-check masking, octave errors, and short-lived periodic noise."""
    voice = np.where(repaired, 1., base_voice)
    # Observe the entire quiet ridge, including protected bass estimates.
    # The final decision can fill gaps or contradict a rescued octave.
    quiet_bass = (pitch < _BASS_BOUNDARY) & (volume < volume.max() - 19.)
    eligible = ((voice < .55) | repaired | quiet_bass) & audible
    hz, direct, half = _line_track(wave, clock, eligible, volume)
    candidate, witnessed = _witnessed_pitch(hz, direct, half)
    ratio = candidate / pitch
    octave = repaired & witnessed & (ratio >= 1.85) & (ratio <= 2.15)
    low_octave = octave & (pitch < _BASS_BOUNDARY)
    wrong_octave = octave & ~low_octave
    wrong_octave |= _octave_without_odd_partials(wave, clock, candidate, low_octave)
    choose = witnessed & ((voice < .55) | wrong_octave)
    if choose.any():
        contour = np.where(witnessed, candidate, pitch)
        first, second = (_phase_support(wave, clock, contour, choose, filters) for filters, _ in _OBSERVATIONS)
        coherent = np.maximum(first, second) >= .30
        choose &= coherent | binary_closing(coherent, np.ones(5))
        # An isolated gap in an otherwise tracked line is not evidence
        # of a second note. Count the newly supported unvoiced hops only.
        missing = voice < .55
        for start, stop in _active_runs(witnessed):
            fresh = choose[start:stop] & missing[start:stop]
            if 0 < fresh.sum() < 12:
                choose[start:stop] &= ~fresh
    reject = _unsteady_claims(wave, clock, pitch, repaired) & ~(witnessed & (abs(ratio - 1.) < .04))
    if reject.any():
        pitch = np.where(reject, base_pitch, pitch)
        voice = np.where(reject, base_voice, voice)
        repaired = repaired & ~reject
    return np.where(choose, candidate, pitch), np.where(choose, 1., voice), repaired | choose


def _resolved_overtones(band, clock, pitch, selected):
    """Require two resolved upper harmonics before overriding the level gate."""
    centers = np.rint(clock * RATE).astype(int)
    positions = np.arange(len(_LINE_WINDOW)) - len(_LINE_WINDOW) // 2
    heard = np.zeros(len(clock), dtype=bool)
    orders = np.arange(2, 9)
    for i in np.flatnonzero(selected):
        frame = band[(centers[i] + positions).clip(0, len(band) - 1)]
        spectrum = 2. * abs(np.fft.rfft(frame * _LINE_WINDOW, n=_LINE_FFT)) / _LINE_WEIGHT
        db = 20. * np.log10(spectrum + 1.e-12)
        peaks, _ = find_peaks(db, height=max(-107., db.max() - 35.), prominence=10.)
        upper = peaks * (RATE / _LINE_FFT)
        expected = pitch[i] * orders
        tolerance = np.maximum(9., .012 * expected)
        present = np.any(abs(upper[:, None] - expected) < tolerance, axis=0)
        heard[i] = (present & (expected <= 4100.)).sum() >= 2
    return uniform_filter1d(heard.astype(float), 15, mode="constant") >= .5


def _faint_candidate(wave, clock, filters, eligible, *, upper=False):
    """Find a continuous, independently witnessed pitch in a very quiet span."""
    band, pitch, confidence = _local_periods(wave, clock, filters)
    low = 300. if upper else 73.
    valid = eligible & (confidence >= .90) & (pitch >= low)
    stable = valid & (_period_support(band, clock, pitch, valid) >= .80)
    quality = _phase_support(wave, clock, pitch, stable, filters)
    coherent = stable & (quality >= (.82 if upper else .58))
    evidence = _resolved_overtones(band, clock, pitch, coherent)
    region = _sustained_regions(pitch, coherent & evidence, coherent)
    return pitch, region & coherent, quality


def _faint_notes(wave, clock, volume, pitch, voice, repaired):
    """A strong introduction can hide a much quieter periodic phrase."""
    under = (voice < .55) & (volume > -83.) & (volume <= volume.max() - 58.)
    if not any(end - start >= 21 for start, end in _active_runs(under)):
        return pitch, voice, repaired

    low, high = (filters for filters, _ in _OBSERVATIONS)
    candidate, select, support = _faint_candidate(wave, clock, low, under)
    # When rumble often breaks the period, retry above the noise. Keep
    # a supported bass even if its higher harmonics form a second melody.
    if np.any(under & ~select):
        alternate, audible, quality = _faint_candidate(wave, clock, high, under, upper=True)
        clearer = (candidate >= _BASS_BOUNDARY) & (quality > support + .06)
        choose = audible & (~select | clearer)
        candidate = np.where(choose, alternate, candidate)
        select = select | choose
    return np.where(select, candidate, pitch), np.where(select, 1., voice), repaired | select


def recover(wave, clock):
    """Return pitch, voicing and a boolean mask of frames accepted by this pass.

    The input is mono audio at `RATE` and the motion clock is in seconds.
    The mask includes missing notes and quiet low estimates replaced by a
    better-supported period.
    """
    pitch, voicing = singing_melody(wave, clock)
    # The renderer stores extra controls for its response after the end
    # of the take. Keep those controls, but never count a repeated endpoint
    # as acoustic evidence or allow it to extend a spectral ridge.
    recorded = (clock >= 0.) & (clock < len(wave) / RATE)
    if recorded.all():
        return _recover(wave, clock, pitch, voicing)
    recovered = np.zeros(len(clock), dtype=bool)
    if recorded.any():
        pitch[recorded], voicing[recorded], recovered[recorded] = _recover(
            wave, clock[recorded], pitch[recorded], voicing[recorded],
        )
    return pitch, voicing, recovered


def _recover(wave, clock, pitch, voicing):
    recovered = np.zeros(len(clock), dtype=bool)
    missing = voicing < .55
    bass = (pitch < _BASS_BOUNDARY) & ~missing
    if not np.any(wave) or not any(end - start >= 24 for start, end in _active_runs(missing | bass)):
        return pitch, voicing, recovered

    volume = level(wave, np.rint(clock * RATE).astype(int), 15.)
    quiet = missing | (bass & (volume < volume.max() - 19.))
    audible = volume > max(-83., volume.max() - 58.)
    observable = quiet & audible
    result = pitch.copy()
    for filters, threshold in _OBSERVATIONS:
        if not (observable & ~recovered).any():
            break
        band, candidate, confidence = _local_periods(wave, clock, filters)
        valid = observable & (confidence > .82) & (candidate >= 73.)
        quality = _period_support(band, clock, candidate, valid)
        # Keep established low notes whose periods also explain the filtered band.
        bass_quality = _period_support(band, clock, pitch, bass)
        bass_support = uniform_filter1d(bass_quality, 27, mode="constant")
        stable = valid & (quality > threshold) & (missing | (bass_support < .62))
        region = _sustained_regions(candidate, stable, valid & (quality > .52))
        choose = region & valid & (quality > .53) & ~recovered & (missing | (bass_support < .65))
        result[choose] = candidate[choose]
        recovered |= choose
    original = _recheck_quiet(wave, clock, result, recovered, volume, audible, pitch, voicing)
    return _faint_notes(wave, clock, volume, *original)


def local_pitch(wave, clock):
    """Check the emitted sound with a fresh period estimate, even in a deep dip."""
    _, pitch, confidence = _local_periods(wave, clock, _OBSERVATIONS[0][0])
    return pitch, confidence


_LOW_BAND = butter(6, 238., fs=RATE, output="sos")
_STRIDE = 8


def _cycle_average(low, pitch, evidence):
    """Average the low band at the same phase of nearby glottal cycles."""
    rate = RATE / _STRIDE
    cycles = cumulative_trapezoid(pitch, dx=1. / rate, initial=0.)
    timeline = np.arange(len(low))
    centers = np.flatnonzero(evidence > .02)
    total = np.zeros(len(centers))
    weights = np.zeros(len(centers))
    # Smoothly limit both the number of cycles (high pitches) and elapsed
    # time (low pitches). Keep a louder neighbour out of the average.
    for offset in range(-11, 12):
        phase = cycles[centers] + offset
        neighbor = np.interp(phase, cycles, timeline)
        near = np.maximum(1. - ((neighbor - centers) / (.125 * rate)) ** 2, 0.)
        strength = np.interp(phase, cycles, evidence, left=0., right=0.)
        weight = (1. - (offset / 12.) ** 2) * near * strength
        total += weight * np.interp(neighbor, timeline, low)
        weights += weight

    average = low.copy()
    average[centers] = total / weights
    return average


def fitting_reference(wave, clock, pitch, recovered):
    """Discount low, unsynchronized energy when estimating a quiet singer.

    This is the target of the motion fit. No filtered audio is mixed into
    the physical output or saved in place of the original microphone input.
    """
    if not recovered.any():
        return wave
    low = sosfiltfilt(_LOW_BAND, wave)[::_STRIDE]
    timeline = np.arange(len(low)) * (_STRIDE / RATE)
    hz = np.interp(timeline, clock, pitch)
    strength = np.interp(timeline, clock, smooth(recovered.astype(float), 1.6))
    residual = low - _cycle_average(low, hz, strength)

    # Use all of the input samples to measure broadband energy. Decimating
    # before squaring can miss a narrow partial whose zeros align with the grid.
    energy = np.pad(wave.astype(float) ** 2, (0, -len(wave) % _STRIDE))
    total = np.mean(energy.reshape(-1, _STRIDE), axis=1)
    width = .033 * RATE / _STRIDE
    share = smooth(residual ** 2, width) / (smooth(total, width) + 1.e-12)
    excess = strength * ease(share, .009, .09) * residual
    correction = np.interp(np.arange(len(wave)) / RATE, timeline, excess)
    return (wave - correction).astype(wave.dtype)


_NOISE_WINDOW = np.hanning(round(.025 * RATE) + 1)
_NOISE_BINS = np.fft.rfftfreq(1024, 1. / RATE)
_NOISE_BAND = (_NOISE_BINS >= 2200.) & (_NOISE_BINS < 8000.)


def _interharmonic_level(wave, frames, pitch):
    """Measure power away from the moving harmonics in short Hann windows."""
    frequencies = _NOISE_BINS[_NOISE_BAND]
    hz = pitch[:, None]
    distance = abs(frequencies - hz * np.rint(frequencies / hz))
    between = distance > np.minimum(95., .34 * hz)
    spectrum = rfft(wave[frames] * _NOISE_WINDOW, n=1024)
    noise = np.sum(abs(spectrum[:, _NOISE_BAND]) ** 2 * between, axis=1)
    return 10. * np.log10(noise + 1.e-14)


@dataclass
class QuietNotes:
    """Keep the physical source running and check the radiated notes separately."""

    clock: np.ndarray
    pitch: np.ndarray
    mask: np.ndarray
    levels: np.ndarray

    def support(self):
        return smooth(self.mask.astype(float) * ease(self.levels, -89., -80.), 1.2)

    def restart_strength(self, wave, fold_gain):
        """Find notes still too weak to sustain after the first gain adjustments."""
        actual = level(wave, np.rint(self.clock * RATE).astype(int))
        # A large output gain can hide a stall. Compare the requested level
        # at unit gain with the nominal −20 dBFS source used for the restart.
        required = self.levels - 20. * np.log10(np.maximum(fold_gain, 1.e-7))
        stalled = (self.levels - actual > 14.) | (required < -42.)
        restart = np.zeros(len(self.mask))
        for start, stop in _active_runs(self.mask):
            # A problem lasting 25 ms can survive a short-window trim.
            # Include the attack so its stale gain cannot make a loud burst.
            if stalled[start:stop].sum() >= 5:
                restart[start:stop] = 1.
        return smooth(restart, 1.2) if restart.any() else None

    def level_ratio(self, wave):
        """Reduce sustained overshoot after a posture change restores vibration."""
        actual = level(wave, np.rint(self.clock * RATE).astype(int))
        excess = actual - self.levels
        loud = self.mask & (excess > 12.)
        if not any(stop - start >= 3 for start, stop in _active_runs(loud)):
            return None
        region = ease(smooth(loud.astype(float), 2.), .01, .24)
        return 10. ** (-.05 * region * np.maximum(0., excess - 1.))

    def air_ratio(self, reference, wave):
        """Estimate how much of the breath noise to keep during soft vowels."""
        selected = np.flatnonzero(self.mask)
        centers = np.rint(self.clock[selected] * RATE).astype(int)
        offsets = np.arange(len(_NOISE_WINDOW)) - len(_NOISE_WINDOW) // 2
        frames = (centers[:, None] + offsets).clip(0, len(wave) - 1)
        pitch = self.pitch[selected]
        excess = np.zeros(len(self.clock))
        excess[selected] = (_interharmonic_level(wave, frames, pitch)
                            - _interharmonic_level(reference, frames, pitch))
        # Smooth before rectifying so beating with an individual harmonic
        # cannot imprint a new tremolo on a steady vowel.
        weight = self.mask.astype(float)
        excess = smooth(excess, 3.2) / np.maximum(smooth(weight, 3.2), .35)
        reduction = ease(excess, 3., 12.) * (excess - 1.).clip(0., 48.)
        return 10. ** (-.05 * reduction * smooth(weight, 1.35))

    def measure(self, wave):
        observed, confidence = local_pitch(wave, self.clock)
        cents = abs(1200. * np.log2(observed[self.mask] / self.pitch[self.mask]))
        actual = level(wave, np.rint(self.clock[self.mask] * RATE).astype(int))
        strength = confidence[self.mask] * ease(actual, -88., -78.)
        agreement = strength * (1. - ease(cents, 22., 73.))
        error = abs(actual - self.levels[self.mask])
        # Use a bounded penalty in the same units as the spectral objective.
        # A replay of the background alone can fit the spectrum surprisingly well.
        weight = min(.65, self.mask.mean() * 1.55)
        penalty = weight * np.mean(12. * (1. - agreement) + .65 * error.clip(0., 12.))
        return {
            "recovered_hops": int(self.mask.sum()),
            "pitch_agreement": float(agreement.mean()),
            "level_error_db": float(error.mean()),
            "penalty_db": float(penalty),
        }

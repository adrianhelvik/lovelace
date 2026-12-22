"""Initialize physical voice controls from a recording and generated postures."""

from dataclasses import dataclass

import numpy as np
from scipy.ndimage import gaussian_filter1d as smooth

from voice_inversion import ADDUCTION, GAINS, ORAL, PITCH, PRESSURE, VELUM, ease, level, melody
from voice_motion import HOP, NAMES, RATE, RESPONSE, TAIL, Renderer

POSITIONS = np.linspace(0., 1., 22)
NEUTRAL = np.interp(POSITIONS, [0, .12, .35, .57, .77, .91, 1], [48, 110, 205, 250, 240, 210, 165])
PITCHES = np.geomspace(72., 680., 15)
PROBE_LENGTH = 26 * HOP
FFT_SIZE = 1024
HANN = np.hanning(672)
OFFSETS = np.arange(len(HANN)) - len(HANN) // 2
CENTERS = np.geomspace(150., 10000., 31)
FREQUENCIES = np.fft.rfftfreq(FFT_SIZE, 1 / RATE)
WIDTH = np.hypot(80., CENTERS * .11)
FILTERS = np.exp(-.5 * ((FREQUENCIES[:, None] - CENTERS) / WIDTH) ** 2)
FILTERS /= FILTERS.sum(axis=0)

ASPIRATION = NAMES.index("aspiration_fraction")
JET_POSITION = NAMES.index("jet_position_section")
JET_STRENGTH = NAMES.index("jet_strength_relative")
CONSTRICTION = NAMES.index("constriction_section")
RELEASE = NAMES.index("release_bool")
MIX = slice(ASPIRATION, GAINS.stop)
JET = slice(JET_POSITION, RELEASE + 1)


def hump(center, radius):
    return np.exp(-.5 * ((POSITIONS - center) / radius) ** 2)


def voiced(area, velum=0.):
    # Velum, respiratory drive, fold settings, the source mix, and an idle jet.
    row = np.empty(len(NAMES), dtype=np.float32)
    row[ORAL] = area
    row[VELUM:PITCH + 1] = [velum, 965., .935, 180.]
    row[PITCH + 1:ASPIRATION] = [.03, .06]
    row[MIX] = [.015, .028, .22, .8, .12]
    row[JET] = [19., 0., .32, .4, 20., 0.]
    return row


def oral_postures():
    """Sample tongue displacement, jaw opening, lip narrowing and nasal closure."""
    rows = [voiced(NEUTRAL)]
    for place in (.24, .43, .61, .79, .91):
        for jaw in (.76, 1.17):
            for depth in (.62, 1.17, 1.88):
                for rounding in (0., 1.02):
                    area = np.exp(
                        np.log(NEUTRAL)
                        + np.log(jaw) * hump(.69, .45)
                        - depth * hump(place, .145)
                        + .47 * depth * hump(place - .26, .17)
                        - rounding * hump(1.04, .115)
                    )
                    rows.append(voiced(area))
    for place in (.56, .81, 1.):
        for port in (40., 105., 205.):
            for size in (.84, 1.14):
                area = NEUTRAL * size * np.exp(-6.25 * hump(place, .085))
                rows.append(voiced(area, port))
    return np.stack(rows)


def noise_postures():
    """Put a jet near the constriction, with one source through the glottis."""
    rows = []
    for section in (11, 14, 16, 18, 19, 20, 21):
        for depth in (2.25, 3.7, 5.1):
            area = NEUTRAL * np.exp(-depth * hump(POSITIONS[section], .052))
            row = voiced(area)
            row[PRESSURE:ADDUCTION + 1] = [820., .09]
            row[MIX] = [.18, .16, .22, .23, 1.8]
            row[JET] = [min(21, section + .55), .85, .5, .58, section, 0.]
            rows.append(row)
    aspiration = voiced(NEUTRAL)
    aspiration[PRESSURE:ADDUCTION + 1] = [790., .13]
    aspiration[MIX] = [.92, .64, .42, 1.8, .14]
    rows.append(aspiration)
    return np.stack(rows)


def band_energy(wave, samples):
    frame = (samples[:, None] + OFFSETS).clip(0, len(wave) - 1)
    power = abs(np.fft.rfft(wave[frame] * HANN, FFT_SIZE)) ** 2
    return np.maximum(power @ FILTERS, 1.e-10)


def shape(power):
    return 10. * np.log10(power / power.sum(axis=-1, keepdims=True) + 1.e-6)


@dataclass(frozen=True)
class Responses:
    spectra: np.ndarray
    level_db: np.ndarray


def probe(renderer, rows):
    """Measure the settled part of each posture on the selected anatomy."""
    frames = (PROBE_LENGTH + RESPONSE + HOP - 1) // HOP
    takes = np.repeat(rows[:, None], frames, axis=1)
    samples = np.arange(PROBE_LENGTH // 2, PROBE_LENGTH - len(HANN) // 2, 65)
    spectra, volumes = [], []
    for wave in renderer.batch(takes):
        spectra.append(band_energy(wave, samples).mean(axis=0))
        volumes.append(np.median(level(wave, samples, 5.)))
    return Responses(np.stack(spectra), np.asarray(volumes))


def pitched_responses(renderer, rows):
    spectra, volumes = [], []
    tuned = rows.copy()
    for pitch in PITCHES:
        tuned[:, PITCH] = pitch
        response = probe(renderer, tuned)
        spectra.append(response.spectra)
        volumes.append(response.level_db)
    return Responses(np.stack(spectra), np.stack(volumes))


def relative_cost(observed, predicted, tonal):
    offset = observed[:, None, :] - predicted
    weight = ((observed + 52.) / 36.).clip(.12, 1.)
    if tonal:
        weight *= np.where((CENTERS >= 350.) & (CENTERS <= 4000.), 1., .64)
    else:
        weight *= np.where(CENTERS > 1200., 1., .65)
    total = weight.sum(axis=1)[:, None]
    baseline = (offset * weight[:, None, :]).sum(axis=2) / total
    residual = offset - baseline[:, :, None]
    return (np.minimum(residual**2, 20. * abs(residual)) * weight[:, None, :]).sum(axis=2) / total


def tonal_cost(observed, frequency, response):
    fractional = np.interp(np.log(frequency), np.log(PITCHES), np.arange(len(PITCHES)))
    left = fractional.astype(int)
    right = np.minimum(left + 1, len(PITCHES) - 1)
    t = fractional - left
    cost = np.empty((len(observed), response.spectra.shape[1]))
    # Only a short block of all posture spectra is needed at once.
    for start in range(0, len(observed), 64):
        block = slice(start, start + 64)
        blend = t[block, None, None]
        before = np.maximum(response.spectra[left[block]], 1.e-12)
        after = np.maximum(response.spectra[right[block]], 1.e-12)
        predicted = shape((1. - blend) * before + blend * after)
        cost[block] = relative_cost(observed[block], predicted, tonal=True)
    volumes = (1. - t[:, None]) * response.level_db[left] + t[:, None] * response.level_db[right]
    return cost, volumes


def track(cost, postures, inertia):
    """Minimize total spectral and movement cost using a Viterbi path."""
    widths = .5 * np.log(postures[:, ORAL].clip(.04))
    distance = np.sqrt(((widths[None] - widths[:, None])**2).mean(axis=-1))
    nasal = np.sqrt(postures[:, VELUM]) / 12.
    transitions = inertia * distance + 8. * abs(nasal[:, None] - nasal[None])
    states = np.arange(len(postures))
    transitions += 1.8 * (states[:, None] != states[None])

    value = cost[0]
    previous = np.empty(cost.shape, dtype=np.int16)
    for i, row in enumerate(cost[1:], start=1):
        edges = value[:, None] + transitions
        previous[i] = edges.argmin(axis=0)
        value = row + edges[previous[i], states]
        value -= value.min()

    chosen = np.empty(len(cost), dtype=np.int16)
    chosen[-1] = value.argmin()
    for i in range(len(cost) - 1, 0, -1):
        chosen[i - 1] = previous[i, chosen[i]]
    return chosen


def initialize(reference: np.ndarray, renderer: Renderer) -> np.ndarray:
    """Return physical control rows without loading a learned observer."""
    if reference.shape != (renderer.samples,) or not np.isfinite(reference).all():
        raise ValueError("geometry needs a finite mono recording of the configured length")
    clock = np.arange((renderer.samples + HOP - 1) // HOP + TAIL)
    samples = clock * HOP
    frequency, voicing = melody(reference, samples / RATE)
    goal_db = level(reference, samples, 3.5)
    activity = ease(goal_db, -61., -38.)
    energy = band_energy(reference, samples)
    observed = shape(energy)

    oral = oral_postures()
    noise = noise_postures()
    instrument = Renderer(renderer.executable, renderer.profile, PROBE_LENGTH)
    oral_response = pitched_responses(instrument, oral)
    noise_response = probe(instrument, noise)
    oral_cost, oral_level = tonal_cost(observed, frequency, oral_response)
    noise_cost = relative_cost(observed, shape(noise_response.spectra)[None], tonal=False)
    low_energy = energy[:, CENTERS < 720.].sum(axis=1) / energy.sum(axis=1)
    voiced_frame = (voicing > .46) | ((voicing > .23) & (low_energy > .60) & (activity > .22))
    # Keep both paths moving through changes in phonation. In the weak
    # path, continuity carries more weight than a poorly matched spectrum.
    oral_path = track(oral_cost * np.where(voiced_frame, 1., .04)[:, None], oral, inertia=12.)
    noise_path = track(noise_cost * np.where(voiced_frame, .05, 1.)[:, None], noise, inertia=18.)

    tonal = oral[oral_path]
    aperiodic = noise[noise_path]
    blend = smooth(voiced_frame.astype(float), 1.05)
    controls = aperiodic + blend[:, None] * (tonal - aperiodic)
    # Interpolate a constriction in log area so its endpoints have
    # symmetric influence even near a closed lip or tongue contact.
    log_area = np.log(aperiodic[:, ORAL])
    mixed = log_area + blend[:, None] * (np.log(tonal[:, ORAL]) - log_area)
    controls[:, ORAL] = np.exp(smooth(mixed, 1.1, axis=0))
    controls[:, PITCH] = frequency.clip(32., 2100.)
    controls[:, PRESSURE] *= activity
    controls[:, JET_STRENGTH] *= activity
    controls[:, JET_POSITION] = aperiodic[:, JET_POSITION]
    controls[:, CONSTRICTION] = aperiodic[:, CONSTRICTION]
    controls[:, RELEASE] = 0.

    expected_db = blend * oral_level[clock, oral_path] + (1. - blend) * noise_response.level_db[noise_path]
    correction = np.exp(np.log(10.) / 20. * smooth((goal_db - expected_db).clip(-36., 22.), 1.08))
    controls[:, GAINS] *= (activity * correction)[:, None]
    controls[-TAIL:, PRESSURE] = 0.
    controls[-TAIL:, GAINS] = 0.
    controls[-TAIL:, JET_STRENGTH] = 0.
    return np.ascontiguousarray(controls, dtype=np.float32)

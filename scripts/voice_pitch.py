"""Measure pitch, periodic support and level on an offline motion clock."""

import math

import numpy as np
import parselmouth
from scipy.ndimage import binary_closing, uniform_filter1d
from scipy.ndimage import gaussian_filter1d as smooth
from scipy.signal import butter, resample_poly, sosfilt, sosfiltfilt

from voice_motion import RATE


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


def level(wave, samples, milliseconds=6.):
    """Local level in dB, excluding DC and room rumble."""
    signal = sosfilt(HIGH_PASS, wave)
    half = MILLISECOND // 2
    signal = np.pad(signal, (half, half + (-len(signal)) % MILLISECOND))
    power = smooth(np.mean(signal.reshape(-1, MILLISECOND) ** 2, axis=1), milliseconds)
    locations = (samples // MILLISECOND).clip(0, len(power) - 1)
    return 10. * np.log10(power[locations] + 1e-9)

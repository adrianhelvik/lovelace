#!/usr/bin/env -S uv run --script
# /// script
# requires-python = ">=3.12,<3.14"
# dependencies = ["numpy==2.5.5", "praat-parselmouth==0.4.7"]
# ///
"""Measure tuning on all three renderers, a long note's swell and four vowel colours.

Use the supplied previews or pass fresh renders of the same scores. The
windows follow the original tempo and melody. Listen separately for the
consonants, glides and releases that fall outside these windows.
"""

import argparse
import wave
from pathlib import Path
from typing import NamedTuple

import numpy as np
import parselmouth

EXAMPLES = Path(__file__).resolve().parents[1] / "examples" / "voice"
# Word, start and end in seconds, written MIDI pitch.
# Under the ice starts with whispered speech. Follow the physical folds
# through two changes of register and the long landing on “home”.
ICE = (
    ("ice", 3.050, 3.310, 62),
    ("ice", 3.530, 3.885, 60),
    ("riv", 5.205, 5.455, 60),
    ("er", 5.715, 5.855, 59),
    ("er", 6.140, 6.430, 57),
    ("all", 8.250, 8.740, 64),
    ("way", 9.495, 10.140, 62),
    ("home", 10.650, 10.895, 59),
    ("home", 11.180, 12.720, 57),
)
# Window uses the built-in voice. Check the short turn between D4 and A3
# independently so a good landing cannot hide a missed passing note.
WINDOW = (
    ("hear", 1.985, 2.210, 57),
    ("rain", 2.840, 3.080, 62),
    ("rain", 3.270, 3.350, 60),
    ("rain", 3.670, 5.020, 57),
    ("leave", 6.205, 6.466, 55),
    ("win", 7.080, 7.292, 60),
    ("dow", 7.625, 7.810, 59),
)
RIVER = (
    ("sun", 0.94, 1.21, 62),
    ("down", 1.80, 2.34, 57),
    ("roads", 3.47, 3.76, 60),
    ("still", 4.59, 4.73, 57),
    ("hear", 6.12, 6.49, 60),
    ("river", 7.19, 7.48, 64),
    ("calling", 8.22, 8.45, 60),
    ("home", 9.45, 9.58, 59),
    ("home", 9.716, 9.780, 60),
    ("home", 9.95, 10.29, 57),
)
# The spoken opening ends at 1.5915 s. After a 320 ms rest, a single /m̩/
# carries five notes, including a 167 ms passing note before the landing.
HUM = (
    ("mm", 2.065, 2.300, 57),
    ("mm", 2.505, 2.660, 60),
    ("mm", 2.825, 2.995, 59),
    ("mm", 3.135, 3.185, 60),
    ("mm", 3.390, 3.950, 57),
)
# The question lands on C4 after a short passing D4. The answer lands on
# E3. Stop before the change of vowel in "now" and the final /ɹ/ in "clear".
DUET = (
    ("now", 1.42, 1.66, 64),
    ("now", 2.24, 3.68, 60),
    ("clear", 7.36, 8.94, 52),
)
# Three parts of the same C4. The singer eases off between two swells
# before closing the diphthong and returning to speech.
NIGHT = (
    ("stay", 3.52, 4.14, 60),
    ("stay", 4.76, 5.14, 60),
    ("stay", 6.23, 6.86, 60),
)
MODES = ("Neutral", "Curbing", "Overdrive", "Edge")


class Colour(NamedTuple):
    rms: float
    harmonic_balance: float
    focus: float


def read_mono(path, minimum_duration):
    with wave.open(str(path), "rb") as wav:
        rate = wav.getframerate()
        if wav.getsampwidth() != 2:
            raise ValueError(f"{path} must be a 16-bit PCM WAV")
        raw = wav.readframes(wav.getnframes())
        samples = np.frombuffer(raw, dtype="<i2").reshape(-1, wav.getnchannels())
    if len(samples) < minimum_duration * rate:
        raise ValueError(
            f"{path} is too short. Render the entire score with --full-song"
        )
    return samples.mean(axis=1) / 32768, rate


def measure_notes(path, windows):
    samples, rate = read_mono(path, windows[-1][2])
    sound = parselmouth.Sound(samples, sampling_frequency=rate)
    pitch = sound.to_pitch_ac(time_step=0.005, pitch_floor=130, pitch_ceiling=480)
    times = pitch.xs()
    hz = pitch.selected_array["frequency"]
    print(f"Note centres in {path}")
    print("Word       From (s)   To (s)   MIDI   Median (Hz)   Cents   Voiced")
    errors = []
    for word, start, end, note in windows:
        frames = hz[(times > start) & (times < end)]
        voiced = frames[frames > 0]
        label = f"{word:<9}  {start:7.3f}  {end:7.3f}   {note:4d}"
        if not voiced.size:
            print(f"{label}     unvoiced")
            errors.append(f"No voiced frames for {word} at {start}s")
            continue
        median = np.median(voiced)
        cents = 1200 * np.log2(median / 440) - (note - 69) * 100
        fraction = voiced.size / frames.size
        print(f"{label}    {median:8.2f}   {cents:+6.1f}    {fraction:5.0%}")
        if fraction < 0.8:
            errors.append(f"Only {fraction:.0%} of {word} at {start}s was voiced")
        if abs(cents) > 25:
            errors.append(f"{word} at {start}s is {cents:+.1f} cents from its note")
    return errors


def db(power):
    return 10 * np.log10(max(power, 1e-20))


def measure_swell(path):
    samples, rate = read_mono(path, NIGHT[-1][2])
    levels = [
        db(np.mean(samples[round(start * rate) : round(end * rate)] ** 2))
        for _, start, end, _ in NIGHT
    ]
    print("Level on ‘stay’ in dBFS  " + " → ".join(f"{x:.2f}" for x in levels))
    first, middle, last = levels
    if min(first, last) - middle < 2:
        return ["The quieter part of ‘stay’ should fall at least 2 dB below both swells"]
    return []


def colour_metrics(vowel, rate):
    frequencies = np.fft.rfftfreq(len(vowel), 1 / rate)
    power = abs(np.fft.rfft(np.hanning(len(vowel)) * vowel)) ** 2

    def band(low, high):
        return db(power[(frequencies > low) & (frequencies <= high)].sum())

    rms = db(np.mean(vowel**2))
    harmonics = band(240, 280) - band(496, 550)
    focus = band(2000, 4000) - band(212, 576)
    return Colour(rms, harmonics, focus)


def measure_colours(path):
    # Each 750 ms vowel starts 910 ms after the last. All four are on C4.
    samples, rate = read_mono(path, 3.29)
    print(f"\nVowel colour in {path}")
    print("Mode         RMS (dBFS)   H1 - H2 (dB)   2–4 kHz / 212–576 Hz (dB)")
    colours = {}
    for index, name in enumerate(MODES):
        onset = 0.91 * index
        vowel = samples[round((onset + 0.18) * rate) : round((onset + 0.56) * rate)]
        colours[name] = colour_metrics(vowel, rate)
        rms, harmonics, focus = colours[name]
        print(f"{name:<11}  {rms:9.2f}    {harmonics:+9.1f}        {focus:+10.1f}")

    errors = []
    levels = [colour.rms for colour in colours.values()]
    if max(levels) - min(levels) > 1:
        errors.append("The matching vowels differ in level by more than 1 dB")
    if colours["Neutral"].harmonic_balance - colours["Overdrive"].harmonic_balance < 3:
        errors.append("Overdrive has lost its second-harmonic emphasis")
    if colours["Edge"].focus - colours["Overdrive"].focus < 3:
        errors.append("Edge has lost its upper-band emphasis")
    return errors


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--ice", type=Path, default=EXAMPLES / "under-the-ice.wav")
    parser.add_argument("--window", type=Path, default=EXAMPLES / "window.wav")
    parser.add_argument("--river", type=Path, default=EXAMPLES / "river.wav")
    parser.add_argument("--hum", type=Path, default=EXAMPLES / "long-way-round.wav")
    parser.add_argument("--duet", type=Path, default=EXAMPLES / "can-you-hear-me.wav")
    parser.add_argument("--night", type=Path, default=EXAMPLES / "all-night.wav")
    parser.add_argument("--colours", type=Path, default=EXAMPLES / "four-colours.wav")
    parser.add_argument(
        "--check", action="store_true", help="Fail if the reference performances drift"
    )
    options = parser.parse_args()
    try:
        errors = measure_notes(options.ice, ICE)
        errors.extend(measure_notes(options.window, WINDOW))
        errors.extend(measure_notes(options.river, RIVER))
        errors.extend(measure_notes(options.hum, HUM))
        errors.extend(measure_notes(options.duet, DUET))
        errors.extend(measure_notes(options.night, NIGHT))
        errors.extend(measure_swell(options.night))
        errors.extend(measure_colours(options.colours))
    except (OSError, ValueError, EOFError, wave.Error, parselmouth.PraatError) as error:
        parser.exit(1, f"Could not measure a voice example. {error}\n")
    if options.check and errors:
        parser.exit(1, "\n".join(errors) + "\n")


if __name__ == "__main__":
    main()

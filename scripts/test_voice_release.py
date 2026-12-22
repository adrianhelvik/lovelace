"""Check release eligibility, bounds and acceptance with synthetic sources."""

import json
import unittest
from unittest.mock import patch

import numpy as np
from scipy.signal import butter, sosfiltfilt

from voice_inversion import ease
from voice_motion import HOP, RATE, RESPONSE, _poses
from voice_release import _attenuation, _pitch_safe, refine_release

END = 140


class TailInstrument:
    def __init__(self, duration=1.02):
        self.samples = round(duration * RATE)
        time = np.arange(self.samples) / RATE
        after = time - END * HOP / RATE
        generator = np.random.default_rng(313)
        low = sosfiltfilt(butter(3, (430, 1970), btype="bandpass", fs=RATE, output="sos"),
                          generator.standard_normal(self.samples))
        bright = sosfiltfilt(butter(3, (4100, 7100), btype="bandpass", fs=RATE, output="sos"),
                             generator.standard_normal(self.samples))
        jet = np.roll(bright, 17)
        self.low, self.bright, self.jet = (x / np.std(x) for x in (low, bright, jet))
        self.vowel = .12 * np.sin(2. * np.pi * 192. * time) * (1. - ease(after, .014, .082))
        self.tail = ease(after, .027, .078) * (1. - ease(after, .215, .297))
        self.reference = (self.vowel + self.tail * (.026 * self.low + .004 * self.bright)).astype("<f4")
        self.calls = []
        self.fault = None
        self.stock = None

    def render(self, rows):
        rows = _poses(rows, self.samples, 2)
        self.calls.append(rows.copy())
        source = rows[(np.arange(self.samples) + RESPONSE) // HOP]
        asp, leak, fold, jet = (source[:, i] for i in (28, 29, 31, 32))
        folds = self.vowel + self.tail * (.020 * self.low + (.03 * asp + .115 * leak) * self.bright)
        wave = (fold * folds + .015 * jet * self.jet * self.tail).astype("<f4")
        if self.fault == "clipping":
            wave[10] = 1.10
        if self.fault == "pre-boundary bump":
            wave[(END - 16) * HOP:(END - 10) * HOP] *= 2.5
        if self.fault == "no effect":
            return self.stock.copy()
        if self.fault == "nonfinite":
            wave[151] = np.nan
        return wave


def pose(instrument, medial=False):
    row = [110.] * 22 + [12., 660., .8, 192., .04, .05, .17, .16, .2,
                         1., 1., 17., .3, .24, .37, 16., 0.]
    if medial:
        row += [.97, 1.05]
    frames = (instrument.samples + RESPONSE + HOP - 1) // HOP
    return np.tile(np.array(row, dtype=np.float32), (frames, 1))


def starting_wave(instrument, rows):
    wave = instrument.render(rows)
    instrument.stock = wave
    instrument.calls.clear()
    return wave


class ReleaseTests(unittest.TestCase):
    def test_real_spectral_gain_is_measured_in_both_formats_without_geometry_changes(self):
        for medial in (False, True):
            with self.subTest(medial=medial):
                instrument = TailInstrument()
                rows = pose(instrument, medial)
                rows[:, [22, 26, 27]] = -0.
                rows[END + 23:END + 25, 29] = -0.
                rows[END + 29:END + 31, 32] = 0.
                baseline = starting_wave(instrument, rows)
                edited, wave, receipt = refine_release(instrument, instrument.reference, rows, baseline, END)
                self.assertEqual(receipt["status"], "applied", receipt)
                self.assertGreaterEqual(receipt["replays"], 1)
                self.assertLessEqual(receipt["replays"], 6)
                self.assertEqual(len(instrument.calls), receipt["replays"])
                self.assertLess(receipt["hf_error_after_db"], receipt["hf_error_before_db"])
                self.assertLess(receipt["relative_hf_error_after_db"], receipt["relative_hf_error_before_db"])
                self.assertLess(receipt["max_added_level_error_db"], 2.4)
                self.assertLess(receipt["mean_added_level_error_db"], .36)
                self.assertGreater(receipt["first_changed_row"], END)
                self.assertLessEqual(receipt["last_changed_row"], END + 70)
                json.dumps(receipt, allow_nan=False)
                fixed = [*range(28), 30, *range(33, rows.shape[1])]
                np.testing.assert_array_equal(edited[:, fixed].view(np.uint32), rows[:, fixed].view(np.uint32))
                np.testing.assert_array_equal(edited[:END + 1].view(np.uint32), rows[:END + 1].view(np.uint32))
                np.testing.assert_array_equal(edited[rows == 0.].view(np.uint32), rows[rows == 0.].view(np.uint32))
                self.assertEqual(edited.shape, rows.shape)
                np.testing.assert_array_equal(wave[:END * HOP].view(np.uint32),
                                              baseline[:END * HOP].view(np.uint32))
                np.testing.assert_array_equal(wave.view(np.uint32), instrument.render(edited).view(np.uint32))

    def test_sibilant_and_second_voiced_attack_are_protected_before_replay(self):
        for sound, expected in (("sibilant", "protect frication"), ("attack", "later attack")):
            with self.subTest(sound=sound):
                instrument = TailInstrument()
                rows = pose(instrument)
                baseline = starting_wave(instrument, rows)
                guide = instrument.reference.copy()
                at = np.arange(instrument.samples) / RATE
                time = at - END * HOP / RATE
                marker = ease(time, .145, .16) * (1. - ease(time, .235, .26))
                if sound == "sibilant":
                    guide += .09 * marker * instrument.bright
                else:
                    guide += .12 * marker * np.sin(2. * np.pi * 245. * at)
                edited, y, receipt = refine_release(instrument, guide, rows, baseline, END)
                self.assertEqual(receipt["status"], expected, receipt)
                self.assertEqual(receipt["replays"], 0)
                self.assertIs(edited, rows)
                self.assertIs(y, baseline)

    def test_long_following_speech_and_incomplete_context_return_input(self):
        instrument = TailInstrument(1.41)
        rows = pose(instrument)
        baseline = starting_wave(instrument, rows)
        guide = instrument.reference.copy()
        at = np.arange(instrument.samples) / RATE
        late = ease(at, 1.17, 1.20) * (1. - ease(at, 1.34, 1.37))
        guide += .10 * late * np.sin(2. * np.pi * 240. * at)
        _, _, report = refine_release(instrument, guide, rows, baseline, END)
        self.assertEqual(report["status"], "later speech", report)
        for row in (1, 270):
            edited, wave, report = refine_release(instrument, guide, rows, baseline, row)
            self.assertEqual(report["status"], "incomplete context")
            self.assertIs(edited, rows)
            self.assertIs(wave, baseline)
        self.assertFalse(instrument.calls)

    def test_overload_pre_core_level_damage_and_no_measured_change_fall_back_exactly(self):
        for fault in ("clipping", "pre-boundary bump", "no effect", "nonfinite"):
            with self.subTest(fault=fault):
                instrument = TailInstrument()
                rows = pose(instrument)
                source = starting_wave(instrument, rows)
                instrument.fault = fault
                controls, result, receipt = refine_release(instrument, instrument.reference, rows, source, END)
                self.assertEqual(receipt["status"], "no safe spectral improvement", receipt)
                self.assertIs(controls, rows)
                self.assertIs(result, source)
                self.assertGreater(receipt["replays"], 0)

    def test_pitch_guard_detects_moved_periods_and_new_voicing(self):
        clock = np.arange(8) * HOP
        pitch = np.full(8, 200.)
        confidence = np.r_[np.ones(4), np.zeros(4)]
        observed = (pitch, confidence)
        tested = np.ones(8, dtype=bool)
        for candidate, expected in (
            (observed, True),
            ((pitch * 2., confidence), False),
            ((pitch, np.ones(8)), False),
            ((pitch, np.zeros(8)), False),
        ):
            with self.subTest(candidate=candidate), patch("voice_release.melody", return_value=candidate):
                self.assertEqual(_pitch_safe(clock, tested, observed, observed, None), expected)

    def test_attenuation_caps_and_returns_to_zero_at_both_ends(self):
        amounts = _attenuation(np.r_[np.full(100, 100.), 0., np.full(13, 7.)], 11., 1.7)
        self.assertEqual(amounts.max(), 11.)
        self.assertEqual(amounts[100], 0.)
        self.assertTrue(np.all(abs(np.diff(np.r_[0., amounts, 0.])) <= 1.7 + 1.e-12))

    def test_invalid_motion_end_and_audio_are_rejected_before_any_replay(self):
        instrument = TailInstrument()
        rows = pose(instrument)
        baseline = starting_wave(instrument, rows)
        invalid = baseline.copy()
        invalid[9] = np.nan
        for audio, commands, end in ((invalid, rows, END), (baseline[:-1], rows, END), (baseline, rows[:, :-1], END),
                                     (baseline, rows, True), (baseline, rows, -1), (baseline, rows, 900)):
            with self.subTest(end=end), self.assertRaises(ValueError):
                refine_release(instrument, instrument.reference, commands, audio, end)
        self.assertFalse(instrument.calls)


if __name__ == "__main__":
    unittest.main()

"""Exercise the comparison metrics with signals whose changes are known."""

import tempfile
import unittest
from pathlib import Path

import numpy as np
import soundfile as sf
from scipy.signal import resample_poly

from compare_voices import HOP, RATE, WINDOW, compare, read_track


def vowel(fundamental):
    time = np.arange(RATE) / RATE
    harmonics = np.arange(fundamental, 7000, fundamental)
    formants = (
        np.exp(-0.5 * ((harmonics - 720) / 160) ** 2)
        + 0.55 * np.exp(-0.5 * ((harmonics - 1840) / 200) ** 2)
        + 0.20 * np.exp(-0.5 * ((harmonics - 2950) / 280) ** 2)
    )
    source = np.sin(2 * np.pi * time[:, None] * harmonics) @ formants
    articulation = np.exp(-0.5 * ((time - 0.36) / 0.11) ** 2)
    articulation += 0.5 * np.exp(-0.5 * ((time - 0.68) / 0.05) ** 2)
    return 0.6 * source * articulation / np.max(np.abs(source))


class CompareVoicesTests(unittest.TestCase):
    def setUp(self):
        scratch = tempfile.TemporaryDirectory()
        self.addCleanup(scratch.cleanup)
        self.scratch = Path(scratch.name)
        self.samples = vowel(180)
        self.reference = self.track("reference", self.samples)
        self.frames = np.arange(len(self.reference.level))

    def track(self, name, samples, rate=RATE):
        path = self.scratch / f"{name}.wav"
        sf.write(path, samples, rate, subtype="FLOAT")
        return read_track(path)

    def test_gain_and_candidate_delay(self):
        delay = 4 * HOP
        delayed = np.pad(self.samples, (delay, 0))
        candidate = self.track("delayed", 0.25 * delayed)
        result = compare(self.reference, candidate, self.frames, reach=12)
        self.assertEqual(result["candidate_shift_ms"], 40)
        self.assertEqual(result["passage_coverage"], 1)
        self.assertEqual(result["active_overlap"], 1)
        self.assertAlmostEqual(result["relative_rms_mae_db"], 0, places=5)
        self.assertAlmostEqual(result["spectral_envelope_mae_db"], 0, places=5)

    def test_fixed_passage_and_opposite_stereo_polarity(self):
        stereo = np.column_stack((self.samples, -self.samples))
        candidate = self.track("stereo", stereo)
        result = compare(self.reference, candidate, np.arange(8, 25), reach=12)
        self.assertEqual(result["candidate_shift_ms"], 0)
        self.assertAlmostEqual(result["relative_rms_mae_db"], 0, places=5)
        self.assertAlmostEqual(result["spectral_envelope_mae_db"], 0, places=5)

    def test_smoothed_envelope_distinguishes_brightness_more_than_pitch(self):
        raised = self.track("higher", vowel(240))
        high_tone = np.sin(2 * np.pi * 3700 * np.arange(RATE) / RATE)
        brighter = self.track("brighter", self.samples + 0.14 * high_tone)
        pitch_result = compare(self.reference, raised, self.frames, reach=0)
        bright_result = compare(self.reference, brighter, self.frames, reach=0)
        self.assertLess(pitch_result["spectral_envelope_mae_db"], 3)
        self.assertGreater(bright_result["spectral_envelope_mae_db"], 5)
        self.assertGreater(bright_result["candidate_band_deltas_db"]["2400–7000 Hz"], 3)

    def test_missing_audio_counts_toward_dynamics_and_coverage(self):
        shorter = self.track("shorter", self.samples[: RATE // 2])
        result = compare(self.reference, shorter, self.frames, reach=0)
        self.assertLess(result["passage_coverage"], 0.55)
        self.assertLess(result["active_overlap"], 0.70)
        self.assertGreater(result["relative_rms_mae_db"], 5)
        self.assertAlmostEqual(result["spectral_envelope_mae_db"], 0, places=5)

    def test_silence_cannot_produce_a_spectral_match(self):
        silent = self.track("silent", np.zeros(RATE))
        result = compare(self.reference, silent, self.frames, reach=0)
        self.assertEqual(result["active_overlap"], 0)
        self.assertIsNone(result["spectral_envelope_mae_db"])
        with self.assertRaisesRegex(ValueError, "reference needs at least three active"):
            compare(silent, self.reference, self.frames, reach=0)

    def test_48_khz_candidate_preserves_voicing_metrics(self):
        candidate = self.track("48-khz", resample_poly(self.samples, 2, 1), rate=48_000)
        result = compare(self.reference, candidate, self.frames, reach=0)
        self.assertEqual(result["passage_coverage"], 1)
        self.assertLess(result["relative_rms_mae_db"], 0.02)
        self.assertLess(result["spectral_envelope_mae_db"], 0.05)

    def test_full_scale_samples_are_flagged(self):
        clipped = self.track("clipped", np.clip(10 * self.samples, -1, 1))
        result = compare(self.reference, clipped, self.frames, reach=0)
        self.assertGreater(result["near_full_scale_fraction"], 0)
        self.assertTrue(any("clipping" in message for message in result["warnings"]))

    def test_too_short_to_measure(self):
        with self.assertRaisesRegex(ValueError, "at least 64 ms"):
            self.track("short", self.samples[: WINDOW - 1])


if __name__ == "__main__":
    unittest.main()

"""Verify the player clock, pitch, and auditory feature contract."""

import os
import unittest
from pathlib import Path
from unittest.mock import patch

import numpy as np
from voice_cues import (
    CUE_COLUMNS,
    GOAL_COLUMNS,
    cues,
    durations,
    pitch,
    validate_coefficients,
)
from voice_score import DEFAULT_EXECUTABLE, HOP, MAX_SAMPLES, Score

EXECUTABLE = Path(os.environ.get("VOICE_IMITATION", DEFAULT_EXECUTABLE))
SCORE = "# speech and mixed melody\nˈaɪ\n_\t.09\nwaɪ\t.070,.075\t57,60\t0.4\nəː\t.13\nət\n"


def model(*, pace=0.0):
    return validate_coefficients(
        {
            "version": 2,
            "coefficients": {"position=nucleus": 0.2, "class=stop": -0.2},
            "pace": {"intercept": pace},
        }
    )


def boundaries(score):
    ticks = np.minimum(np.arange(score.frame_count) * HOP, score.samples - 1)
    index = np.searchsorted([phone.end for phone in score.phones], ticks, side="right")
    return np.array([phone.block for phone in score.phones])[index]


class TestClockCoefficients(unittest.TestCase):
    def test_load_checks_and_copies_versioned_coefficients(self):
        document = {"version": 2, "coefficients": {"intercept": 0.3}}
        clock = validate_coefficients(document)
        document["coefficients"]["intercept"] = 0.6
        self.assertEqual(clock.coefficients["intercept"], 0.3)
        for value in (
            None,
            [],
            {"version": True},
            {"version": 1},
            {"version": 2, "coefficients": {"x": True}},
            {"version": 2, "coefficients": {"x": float("nan")}},
            {"version": 2, "coefficients": [], "max_change": 3.0},
        ):
            with self.subTest(value=value), self.assertRaises(ValueError):
                validate_coefficients(value)

    def test_explicit_offglide_plan(self):
        plan = (
            b"physical-score-v1\t24000\t120\t240\t2\t3\n"
            b"phone\tw\t0\t60\t0\t0.55\t1\t0\t0\t0\n"
            b"phone\tI\t60\t240\t0\t0.55\t0\t1\t0\t40\n"
            b"pitch\t200\t0\npitch\t200\t0\npitch\t200\t0\n"
        )
        text = "waɪ\n"
        with patch("voice_score.invoke", return_value=plan):
            score = Score(text, EXECUTABLE, "am_michael")
        learned = durations(score, model(pace=0.25))
        self.assertGreater(learned[0], score.durations[0])
        self.assertEqual(learned[1], score.durations[1])
        self.assertEqual(cues(score).shape, (3, CUE_COLUMNS))


@unittest.skipUnless(EXECUTABLE.is_file(), "set VOICE_IMITATION to the physical planning example")
class TestPlannedCues(unittest.TestCase):
    def test_mixed_clock_retains_written_groups_and_rests(self):
        native = Score(SCORE, EXECUTABLE, "af_heart")
        learned = durations(native, model(pace=0.25))
        blocks = np.array([p.block for p in native.phones])
        self.assertEqual(learned.dtype, np.uint32)
        self.assertTrue(np.all(learned > 0))
        for written in (1, 2, 3):
            self.assertEqual(
                learned[blocks == written].sum(),
                native.durations[blocks == written].sum(),
            )
        self.assertTrue(any(p.symbol == "I" for p in native.phones))
        self.assertGreater(learned[blocks == 0].sum(), native.durations[blocks == 0].sum())
        locked = durations(native, model(pace=0.25), anchor_melody=True)
        self.assertEqual(locked[blocks == 0].sum(), native.durations[blocks == 0].sum())
        retimed = Score(SCORE, EXECUTABLE, "af_heart", learned)
        x = cues(retimed)
        self.assertEqual(x.shape, (retimed.frame_count, CUE_COLUMNS))
        self.assertEqual(x.dtype, np.float32)
        self.assertTrue(np.isfinite(x).all())
        self.assertGreater(float(x[:, 3].max()), 0.0)
        goal = np.zeros((retimed.frame_count, GOAL_COLUMNS), dtype=np.float32)
        goal[:, 70] = 0.9
        goal[:, 71] = 1.1
        result = pitch(retimed, goal)
        np.testing.assert_array_equal(
            result[boundaries(retimed) == 2], retimed.pitch_hz[boundaries(retimed) == 2]
        )
        self.assertTrue(np.all(result > 0.0))
        self.assertTrue(
            np.any(result[boundaries(retimed) == 4] != retimed.pitch_hz[boundaries(retimed) == 4])
        )

    def test_explicit_zero_song_still_protects_written_pitch(self):
        source = "ə\nɑ\t.2\t68\t0\nə\n"
        score = Score(source, EXECUTABLE, "am_michael")
        goal = np.zeros((score.frame_count, GOAL_COLUMNS), dtype=np.float32)
        note = boundaries(score) == 1
        np.testing.assert_array_equal(pitch(score, goal)[note], score.pitch_hz[note])

    def test_short_silence_and_unlearned_profile(self):
        with self.assertRaisesRegex(ValueError, "at least one spoken or sung sound"):
            Score("_\t.005\n", EXECUTABLE, "am_michael")
        text = "ɑ\n"
        score = Score(text, EXECUTABLE, "am_michael", [1])
        np.testing.assert_array_equal(durations(score, model()), [1])
        self.assertTrue(np.isfinite(cues(score)).all())
        goal = np.zeros((score.frame_count, GOAL_COLUMNS), dtype=np.float32)
        self.assertTrue(np.all(pitch(score, goal) > 0.0))
        with self.assertRaisesRegex(ValueError, "rows"):
            pitch(score, goal[:-1])
        generic = Score("ɑ\n", EXECUTABLE)
        with self.assertRaisesRegex(ValueError, "af_heart and am_michael"):
            durations(generic, model())

    def test_projection_respects_public_twenty_second_bound(self):
        text = "a\n_\t19.5\na\n"
        native = Score(text, EXECUTABLE, "am_michael", [5500, 468000, 5500])
        learned = durations(native, model(pace=0.55))
        self.assertEqual(int(learned.sum()), MAX_SAMPLES)
        self.assertEqual(learned[1], native.durations[1])
        self.assertTrue(np.all(learned > 0))
        retimed = Score(text, EXECUTABLE, "am_michael", learned)
        self.assertEqual(retimed.samples, MAX_SAMPLES)


if __name__ == "__main__":
    unittest.main()

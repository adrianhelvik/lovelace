"""Guarded motor-program holds on native and explicitly timed scores."""

import os
import unittest
from dataclasses import asdict
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import Mock

import numpy as np
from voice_coach import Coach, Performance
from voice_hold import _donor_clock, plan_held
from voice_motion import HOP, RATE, Renderer
from voice_score import DEFAULT_EXECUTABLE, Phone

PLANNER = Path(os.environ.get("VOICE_IMITATION", DEFAULT_EXECUTABLE))
BODY = Path(os.environ.get("VOICE_MIRROR", "target/release/examples/voice_mirror"))
SINGLE = "min\t2.50\t57\t1\n"
MIXED = "aɪ seɪ\nweɪt\t.65,1.25,1.1\t57,60,64\t1\n_\t5\nmi\t2.5\t64\t1\n"


def fixture(
    text, total, vowel_end, *, pressure=700.0, lips=100.0, symbol="i", offglide=0
):
    phones = (
        Phone("m", 0, 1200, 0, 0.0, True, False, False, 0),
        Phone(symbol, 1200, vowel_end, 0, 0.0, False, True, False, offglide),
        Phone("n", vowel_end, total, 0, 0.0, False, False, False, 0),
    )
    score = SimpleNamespace(
        text=text,
        profile="af_heart",
        phones=phones,
        frame_count=(total + HOP - 1) // HOP + 1,
    )
    motion = np.ones((score.frame_count, 39), np.float32)
    motion[:, 20:22] = lips
    motion[:, 23] = pressure
    motion[:, 24] = 0.85
    motion[:, 25] = np.linspace(218.0, 222.0, score.frame_count)
    motion[:, 37:39] = 0.0
    goal = np.ones((score.frame_count, 75), np.float32)
    return Performance(score, goal, motion)


class Holds(unittest.TestCase):
    def test_clock_inserts_dwell_without_stretching_donor_edges(self):
        elapsed = np.arange(60_001)
        clock = _donor_clock(elapsed, 50_000, 4600)
        self.assertTrue(np.all(np.diff(clock) >= -1.0e-9))
        np.testing.assert_array_equal(clock[:3000], elapsed[:3000])
        np.testing.assert_array_equal(clock[7000:53_000], 4600.0)
        np.testing.assert_array_equal(clock[57_000:], elapsed[57_000:] - 50_000)

    def test_splice_preserves_score_pitch_events_and_vowel_edges(self):
        original = fixture(SINGLE, 60_000, 58_000)
        donor = fixture("min\t0.7\t57\t1\n", 16_800, 14_900, pressure=580.0)
        coach = Mock(spec=Coach)
        coach.plan.side_effect = [original, donor]

        result, holds = plan_held(coach, SINGLE, PLANNER, "af_heart")
        (record,) = map(asdict, holds)
        self.assertEqual(
            tuple(record), ("block", "start", "end", "donor_samples", "donor_anchor")
        )
        self.assertEqual(record["start"], 1200)
        self.assertEqual(record["end"], 58_000)
        self.assertEqual(record["donor_samples"], 13_700)
        self.assertGreater(record["donor_anchor"], 0)
        self.assertIs(result.score, original.score)
        self.assertIs(result.goal, original.goal)
        np.testing.assert_array_equal(
            result.controls[:, [25, 37, 38]], original.controls[:, [25, 37, 38]]
        )
        ticks = np.arange(original.score.frame_count) * HOP
        protected = (ticks <= 1200 + 0.035 * RATE) | (ticks >= 58_000 - 0.015 * RATE)
        np.testing.assert_array_equal(
            result.controls[protected], original.controls[protected]
        )
        self.assertAlmostEqual(result.controls[180, 23], 580.0)
        self.assertAlmostEqual(original.controls[180, 23], 700.0)

    def test_guard_falls_back_to_longer_compatible_donor(self):
        original = fixture(SINGLE, 60_000, 58_000, lips=350.0)
        bad = fixture("min\t0.7\t57\t1\n", 16_800, 14_900, lips=40.0)
        good = fixture("min\t1.2\t57\t1\n", 28_800, 26_900, lips=320.0, pressure=630.0)
        coach = Mock(spec=Coach)
        coach.plan.side_effect = [original, bad, good]
        revised, holds = plan_held(coach, SINGLE, PLANNER, "af_heart")
        self.assertEqual(len(holds), 1)
        self.assertEqual(holds[0].donor_samples, 25_700)
        self.assertEqual(coach.plan.call_args_list[2].args[0], "min\t1.2\t57\t1\n")
        self.assertAlmostEqual(revised.controls[210, 23], 630.0)

    def test_incompatible_or_rejected_donors_leave_the_original(self):
        original = fixture(SINGLE, 60_000, 58_000, lips=350.0)
        mismatch = fixture("man\t0.7\t57\t1\n", 16_800, 14_900, symbol="a")
        incompatible = fixture("min\t1.2\t57\t1\n", 28_800, 26_900, lips=40.0)
        for rejected in (mismatch, ValueError("donor too short")):
            with self.subTest(donor=rejected):
                coach = Mock(spec=Coach)
                coach.plan.side_effect = [original, rejected, incompatible]
                result, holds = plan_held(coach, SINGLE, PLANNER, "af_heart")
                self.assertIs(result, original)
                self.assertEqual(holds, ())

    def test_explicitly_shortened_hold_and_timed_offglide_are_untouched(self):
        for vowel_end, offglide in ((5600, 0), (58_000, 1200)):
            with self.subTest(vowel_end=vowel_end, offglide=offglide):
                counts = (1200, vowel_end - 1200, 2000)
                original = fixture(SINGLE, sum(counts), vowel_end, offglide=offglide)
                coach = Mock(spec=Coach)
                coach.plan.return_value = original
                result, holds = plan_held(
                    coach, SINGLE, PLANNER, "af_heart", timing=counts, intonation=0.2
                )
                self.assertIs(result, original)
                self.assertEqual(holds, ())
                coach.plan.assert_called_once_with(
                    SINGLE,
                    PLANNER,
                    "af_heart",
                    timing=counts,
                    native_time=False,
                    intonation=0.2,
                )


@unittest.skipUnless(
    PLANNER.is_file() and BODY.is_file(), "set VOICE_IMITATION and VOICE_MIRROR"
)
class PhysicalHolds(unittest.TestCase):
    def test_melisma_and_five_second_rest_replay_unchanged(self):
        model = Coach()
        for profile in ("af_heart", "am_michael"):
            with self.subTest(profile=profile):
                baseline = model.plan(MIXED, PLANNER, profile)
                revised, holds = plan_held(model, MIXED, PLANNER, profile)
                self.assertEqual([hold.block for hold in holds], [3])
                np.testing.assert_array_equal(
                    revised.score.durations, baseline.score.durations
                )
                (rest,) = [phone for phone in baseline.score.phones if phone.block == 2]
                self.assertEqual(rest.end - rest.start, 5 * RATE)
                prefix = np.arange(baseline.score.frame_count) * HOP < rest.end
                np.testing.assert_array_equal(
                    revised.controls[prefix], baseline.controls[prefix]
                )
                renderer = Renderer(BODY, profile, baseline.score.samples)
                raw = renderer.render(baseline.controls)
                changed = renderer.render(revised.controls)
                np.testing.assert_array_equal(raw[: rest.end], changed[: rest.end])
                self.assertLess(
                    float(
                        np.max(
                            abs(changed[rest.start + RATE // 8 : rest.end - RATE // 8])
                        )
                    ),
                    1.0e-9,
                )

    def test_explicit_clock_survives_a_successful_extension(self):
        model = Coach()
        text = "beɪt\t2.50\t62\t1\n"
        initial = model.plan(text, PLANNER, "af_heart")
        lengths = initial.score.durations.copy()
        lengths[0] += 19
        lengths[1] += 267
        baseline = model.plan(text, PLANNER, "af_heart", timing=lengths, intonation=0.0)
        extended, holds = plan_held(
            model, text, PLANNER, "af_heart", timing=lengths, intonation=0.0
        )
        (hold,) = holds
        np.testing.assert_array_equal(extended.score.durations, lengths)
        np.testing.assert_array_equal(
            extended.controls[:, 25], baseline.controls[:, 25]
        )
        self.assertEqual(hold.start, int(lengths[0]))
        self.assertEqual(hold.end, int(lengths[:2].sum()))

    def test_high_note_register_abstains_at_short_destination(self):
        text = "min\t1.20\t71\t1\n"
        model = Coach()
        baseline = model.plan(text, PLANNER, "am_michael")
        revised, holds = plan_held(model, text, PLANNER, "am_michael")
        self.assertEqual(holds, ())
        np.testing.assert_array_equal(revised.controls, baseline.controls)


if __name__ == "__main__":
    unittest.main()

"""Exercise transition clocks, physical scope and rollback without a binary."""

import unittest
from unittest.mock import patch

import numpy as np

import voice_sustain
from voice_geometry import oral_postures
from voice_inversion import GAINS, PITCH, ease
from voice_motion import HOP, RATE
from voice_sustain_joins import HoldJoins, JoinTrial, joins_preserved

FIRST, LAST = 44, 154
GAIN = GAINS.start


def tone(harmonic=.30, pitch=196.):
    phase = np.arange(RATE) * (2. * np.pi * pitch / RATE)
    return (.10 * (np.sin(phase) + harmonic * np.sin(2. * phase))).astype(np.float32)


def motion():
    rows = np.tile(oral_postures()[4], (201, 1))
    rows[:, PITCH] = 196.
    return rows


class LevelRenderer:
    def __init__(self):
        self.calls = []

    def render(self, controls):
        self.calls.append(controls.copy())
        return tone() * np.repeat(controls[:, GAIN], HOP)[:RATE]

    def batch(self, poses):
        return np.stack([self.render(rows) for rows in poses])


class JoinTests(unittest.TestCase):
    def test_each_of_the_four_boundary_sides_is_measured(self):
        ref = tone()
        joins = HoldJoins((FIRST, LAST), ref, ref)
        self.assertTrue(joins.complete)
        np.testing.assert_array_equal(joins.samples[0, [0, -1]], np.array([FIRST - 18, FIRST + 18]) * HOP)
        np.testing.assert_array_equal(joins.samples[1, [0, -1]], np.array([LAST + 18, LAST - 18]) * HOP)
        for i, edge in enumerate((FIRST, LAST)):
            for direction in (-1, 1):
                with self.subTest(edge=edge, direction=direction):
                    newer = ref.copy()
                    center = (edge + direction * 17) * HOP
                    newer[center - 2 * HOP:center + 2 * HOP] *= 3.
                    trial = joins.measure(motion(), newer, (9, 6))
                    self.assertFalse(trial.safe[i])
                    self.assertTrue(trial.safe[1 - i])
                    self.assertGreater(trial.added[i].max(), 4.)

    def test_each_edge_must_clear_both_strict_gates(self):
        rows, wave = motion(), tone()
        for value, index in ((1., slice(None)), (4., 17)):
            added = np.zeros((2, 37))
            added[1] = -2.
            added[0, index] = value
            trial = JoinTrial(rows, wave, added, added, (9, 6))
            np.testing.assert_array_equal(trial.safe, [False, True])

    def test_incomplete_context_skips_the_opt_in_hold_before_native_work(self):
        wave = tone()
        rows = motion()
        for bounds in ((15, 121), (62, 183)):
            with self.subTest(bounds=bounds), patch("voice_sustain.intervals", return_value=[bounds]):
                pose, played, receipts = voice_sustain.refine_holds(None, wave, rows, wave, balance_joins=True)
                self.assertIs(pose, rows)
                self.assertIs(played, wave)
                self.assertFalse(receipts[0]["accepted"])
                self.assertEqual(receipts[0]["join_refinement"], {"status": "incomplete context"})

    def test_two_safe_edits_can_fail_together_in_a_shared_window(self):
        source = np.tile(tone(), 2)
        rows = np.tile(motion(), (2, 1))
        spans = [(FIRST, LAST), (LAST + 24, LAST + 124)]
        center = (LAST + 12) * HOP
        first = source.copy()
        first[center - 3 * HOP:center + 3 * HOP] *= 1.39
        second = first.copy()
        second[center - 3 * HOP:center + 3 * HOP] *= 1.39
        self.assertTrue(joins_preserved(source, source, first, spans))
        self.assertTrue(joins_preserved(source, first, second, spans))
        self.assertFalse(joins_preserved(source, source, second, spans))

        def overlapping(note, wave, reference):
            edited = note.raw.copy()
            edited[note.rows[0], GAIN] += .1
            played = first if wave is source else second
            return note.assess(note.raw, wave), note.assess(edited, played), {"status": "accepted"}

        with (patch("voice_sustain.intervals", return_value=spans),
              patch.object(voice_sustain._Vowel, "improve_joins", overlapping)):
            final, played, reports = voice_sustain.refine_holds(None, source, rows, source, balance_joins=True)
        self.assertEqual([r["accepted"] for r in reports], [True, False])
        self.assertEqual(reports[-1]["join_refinement"], {"status": "overlapping transitions"})
        np.testing.assert_array_equal(final[LAST + 1:, :rows.shape[1]], rows[LAST + 1:])
        self.assertIs(played, first)

    def test_only_the_last_vowel_qualifies_and_release_cannot_spoil_its_join(self):
        source = np.tile(tone(), 2)
        rows = np.tile(motion(), (2, 1))
        spans = [(FIRST, LAST), (LAST + 24, LAST + 124)]
        last = spans[-1][1]
        edited = rows.copy()
        edited[last + 4, GAIN] += .1
        damaged = source.copy()
        damaged[(last + 1) * HOP:(last + 12) * HOP] *= 4.

        def keep(note, wave, reference):
            original = note.assess(note.raw, wave)
            return original, original, {"status": "no safe improvement"}

        with (patch("voice_sustain.intervals", return_value=spans),
              patch.object(voice_sustain._Vowel, "improve_joins", keep),
              patch("voice_release.refine_release") as release):
            receipt = {"status": "applied", "replays": 2}
            for played, accepted in ((damaged, False), (source.copy(), True)):
                release.return_value = edited, played, receipt
                q, z, notes = voice_sustain.refine_holds(
                    None, source, rows, source, balance_joins=True, refine_release=True,
                )
                self.assertIs(q, edited if accepted else rows)
                self.assertIs(z, played if accepted else source)
                self.assertNotIn("release_refinement", notes[0])
                self.assertFalse(notes[-1]["accepted"])
                report = notes[-1]["release_refinement"]
                self.assertEqual(report["status"], "applied" if accepted else "overlapping transitions")
                self.assertEqual(report["replays"], 2)
            self.assertEqual([c.args[-1] for c in release.call_args_list], [last, last])

    def test_already_matched_joins_do_not_need_another_replay(self):
        rows, waveform = motion(), tone()
        joins = HoldJoins((FIRST, LAST), waveform, waveform)
        (stock,) = joins.trials(None, rows, rows, waveform, 12)
        self.assertIs(stock.controls, rows)
        self.assertIs(stock.wave, waveform)
        self.assertEqual(stock.fades, (12, 12))
        self.assertTrue(stock.safe.all())

    def test_retiming_retains_the_motion_path_and_the_interior_exactly(self):
        waveform = tone()
        joins = HoldJoins((FIRST, LAST), waveform, waveform)
        original = motion().astype(np.float32)
        original[:, [22, 29]] = -0.
        grid = np.arange(len(original))
        distance = np.maximum(FIRST - grid, grid - LAST)
        plateau = original.copy()
        plateau[:, :22] += 55.
        plateau[:, 23] += 450.
        legacy = (original + (1. - ease(distance, 0., 12.))[:, None] * (plateau - original)).astype(np.float32)
        legacy[distance >= 12] = original[distance >= 12]
        altered = joins.retime(original, legacy, 12, (9, 6))
        outside = (grid <= FIRST - 9) | (grid >= LAST + 6)
        np.testing.assert_array_equal(altered[outside].view(np.uint32), original[outside].view(np.uint32))
        np.testing.assert_array_equal(altered[FIRST:LAST + 1].view(np.uint32), legacy[FIRST:LAST + 1].view(np.uint32))
        widths = np.where(grid < FIRST, 9., 6.)
        expected = original + (1. - ease(distance, 0., widths))[:, None] * (plateau - original)
        np.testing.assert_allclose(altered, expected, atol=.0001)

    def test_gain_adjustment_stays_at_the_boundaries_and_cannot_restart_a_mute(self):
        renderer = LevelRenderer()
        original = motion()
        original[:, GAIN] = 1.
        original[FIRST - 4:FIRST - 1, GAIN] = 0.
        wave = renderer.render(original)
        joins = HoldJoins((FIRST, LAST), wave, wave)
        edited = original.copy()
        edited[LAST - 1:LAST + 12, GAIN] *= 2.2
        edited_wave = renderer.render(edited)
        balanced = [t for t in joins.trials(renderer, original, edited, edited_wave, 12) if t.balanced]
        self.assertTrue(balanced)
        interior = slice(FIRST + 3, LAST - 2)
        for trial in balanced:
            self.assertTrue(np.all(trial.controls[:, GAIN] <= 24.))
            np.testing.assert_array_equal(trial.controls[FIRST - 4:FIRST - 1, GAIN], np.zeros(3))
            np.testing.assert_array_equal(trial.controls[interior], edited[interior])
        self.assertLess(balanced[-1].added[1].max(), joins.measure(edited, edited_wave, (12, 12)).added[1].max())

    def test_new_replays_recheck_core_and_peak_guards_and_record_selected_receipt(self):
        source = tone(.04)
        target = tone(.30)
        controls = motion()
        for outcome in ("exact", "peak", "octave", "late join"):
            with self.subTest(outcome=outcome):
                rendered = target.copy()
                if outcome == "peak":
                    rendered[10] = .99
                elif outcome == "octave":
                    rendered = tone(pitch=392.)

                def starts(note):
                    position = note.path.start(np.zeros_like(voice_sustain.STEP))
                    tuning = np.zeros((3, len(note.rows)))
                    shape = note.controls(note.changes, voice_sustain._Change(position, tuning))
                    yield None, None, note.assess(shape, target)

                def joined(joins, renderer, original, pose, wave, fade):
                    altered = pose.copy()
                    altered[LAST - 4, GAIN] *= .8
                    measured = np.zeros((2, 37))
                    if outcome == "late join":
                        measured[1, -2] = 4.1
                    yield JoinTrial(altered, rendered, measured, measured, (9, 6), True)

                with (patch("voice_sustain.intervals", return_value=[(FIRST, LAST)]),
                      patch.object(voice_sustain._Vowel, "starts", starts),
                      patch.object(voice_sustain._Vowel, "refine", lambda note, tract, change, take: take),
                      patch.object(HoldJoins, "trials", joined)):
                    after, wave, receipts = voice_sustain.refine_holds(None, target, controls, source, balance_joins=True)
                detail = receipts[0]
                self.assertEqual(detail["accepted"], outcome == "exact", detail)
                if outcome == "exact":
                    self.assertEqual(detail["join_refinement"]["release"]["fade_ms"], 30)
                    self.assertTrue(detail["join_refinement"]["level_balanced"])
                    np.testing.assert_array_equal(wave, target)
                else:
                    self.assertIs(after, controls)
                    self.assertIs(wave, source)


if __name__ == "__main__":
    unittest.main()

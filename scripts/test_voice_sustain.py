"""Physiology is nonlinear. Check the approximations separately from the replay."""

import unittest
from unittest.mock import patch

import numpy as np

import voice_sustain as sustain
from voice_geometry import oral_postures
from voice_gesture import Gesture, LARYNX, STEP
from voice_harmonics import Target, bands, db, derivatives, measure, project
from voice_inversion import PITCH, melody
from voice_motion import HOP, MEDIAL_MAXIMUM, MEDIAL_MINIMUM, RATE
from voice_postures import HIGH, LOW, areas, widths


def vowel(pitch, seconds=1., strength=.3):
    time = np.arange(round(RATE * seconds)) / RATE
    phase = 2. * np.pi * time * pitch
    return (.1 * (np.sin(phase) + strength * np.sin(phase * 2.))).astype(np.float32)


class SpectrumTests(unittest.TestCase):
    def test_vibrato_moves_the_clock_and_preserves_the_harmonic_ratio(self):
        time = np.arange(RATE) / RATE
        phase = 2. * np.pi * 224. * time - 1.6 * np.cos(2. * np.pi * 5. * time)
        wave = .1 * (np.sin(phase) + .4 * np.sin(phase * 6.))
        hz = 224. + 8. * np.sin(2. * np.pi * 5. * time[::HOP])
        rows = np.arange(20, 180, 2)
        orders = np.arange(1, 25)
        track = hz, np.ones_like(hz)
        obs = measure(wave, rows, orders, track)
        self.assertTrue(obs.voiced.all())
        np.testing.assert_allclose(obs.power.sum(axis=1), 1.)
        np.testing.assert_allclose(obs.power[:, 5] / obs.power[:, 0], .16, atol=.0002)
        np.testing.assert_allclose(obs.pitch, hz[rows])
        quieter = measure(.5 * wave, rows, orders, track)
        difference = Target(obs, orders).compare(quieter)
        self.assertAlmostEqual(difference.level_db, 20. * np.log10(2.), places=5)
        self.assertLess(difference.timbre, 1.e-7)

    def test_silence_is_finite_and_cannot_pass_the_periodicity_guard(self):
        x = np.zeros(RATE)
        result = measure(x, np.arange(0, 200, 2), np.arange(1, 65))
        self.assertFalse(result.voiced.any())
        self.assertTrue(np.isfinite(result.air).all())
        self.assertTrue(np.isfinite(result.fixed).all())

    def test_normalized_db_derivatives_against_direct_perturbations(self):
        rng = np.random.default_rng(115)
        power = rng.dirichlet(np.ones(32), 5)
        hz = np.arange(1, 33) * np.linspace(119., 275., 5)[:, None]
        weights = bands(hz)
        slopes = rng.normal(size=(*hz.shape, 3))
        slopes[:, :, 0] = 3.
        jacobian, gain = derivatives(power, weights, slopes)
        np.testing.assert_allclose(jacobian[:, :, 0], 0., atol=2.e-14)
        np.testing.assert_allclose(gain[:, 0], 3.)

        def change(amount):
            moved = power * 10. ** (slopes[:, :, 1] * amount / 10.)
            moved /= moved.sum(axis=1, keepdims=True)
            return db(project(moved, weights) + 2.e-6)

        step = .0001
        numerical = (change(step) - change(-step)) / (2. * step)
        np.testing.assert_allclose(jacobian[:, :, 1], numerical, atol=1.e-8)


class GestureTests(unittest.TestCase):
    def test_oral_log_width_and_velum_width_round_trip_including_closure(self):
        tract = np.stack((LOW, HIGH, (LOW + HIGH) * .5))
        np.testing.assert_allclose(areas(widths(tract)), tract)
        self.assertEqual(areas(widths(LOW) - 2.)[-1], 0.)

    def test_constant_settings_survive_cubic_interpolation_and_the_fades(self):
        rows = np.arange(20, 300, 2)
        grid = np.arange(10, 310)
        gesture = Gesture(grid, rows)
        position = gesture.start(STEP)
        tract, folds = gesture.movement(position)
        np.testing.assert_array_equal(tract, np.zeros_like(tract))
        np.testing.assert_allclose(folds, np.broadcast_to(STEP, folds.shape))
        limited = gesture.limit(position + 45.)
        self.assertLessEqual(np.max(abs(gesture.movement(limited)[0])), 1.32 + 1.e-10)
        self.assertLessEqual(np.max(abs(limited[:, LARYNX])), 1.86)

    def test_sparse_step_agrees_with_dense_normal_equations(self):
        rng = np.random.default_rng(2943)
        rows = np.arange(7, 60, 2)
        gesture = Gesture(np.arange(65), rows)
        pose = gesture.start(.03 * STEP)
        jacobian = rng.normal(size=(len(rows), 8, pose.shape[1]))
        weights = rng.uniform(.01, .04, jacobian.shape[:2])
        error = .01 * rng.normal(size=weights.shape)
        step = gesture.solve(jacobian, weights, error, pose, .3)
        design = np.kron(gesture.samples.toarray(), np.eye(pose.shape[1]))
        effective = np.vstack([j @ d for j, d in zip(jacobian, np.split(design, len(rows)), strict=True)])
        weighted = effective.T * (weights / np.hypot(error, 3.)).ravel()
        penalty = gesture.penalty.toarray()
        lhs = weighted @ effective + penalty + .3 * np.diag(np.diag(penalty))
        rhs = weighted @ error.ravel() - penalty @ pose.ravel()
        np.testing.assert_allclose(step.ravel(), np.linalg.solve(lhs, rhs), atol=1.e-10)


class SustainTests(unittest.TestCase):
    def test_detector_keeps_a_gap_and_rejects_short_units(self):
        wave = np.r_[vowel(140., .94), np.zeros(4000), vowel(360., .8), np.zeros(5000), vowel(170., .29)]
        pitch = melody(wave, np.arange(0, len(wave), HOP) / RATE)
        (first, end), (again, last) = list(sustain.intervals(wave, pitch))
        self.assertGreaterEqual(first, 12)
        self.assertLess(end * HOP, .94 * RATE)
        self.assertGreater(again - end, 24)
        self.assertLess(last * HOP, 2. * RATE)

    def test_no_note_needs_no_renderer_and_retains_v1(self):
        wave = vowel(160., .26)
        controls = np.tile(oral_postures()[0], (len(wave) // HOP + 1, 1))
        q, y, notes = sustain.refine_holds(None, wave, controls, wave)
        self.assertIs(q, controls)
        self.assertIs(y, wave)
        self.assertEqual(notes, [])
        with self.assertRaises(ValueError):
            sustain.refine_holds(None, wave, controls, wave, pitch_track="unknown")

    def test_replay_and_safety_decide_which_candidate_survives(self):
        target = vowel(196.)
        original = vowel(196., strength=.04)
        original[4] = target[4] = .995
        original_motion = np.tile(oral_postures()[4], (201, 1))
        original_motion[:, PITCH] = 196.
        snapshot = original_motion.copy()

        def candidates(note):
            knots = note.path.start(STEP)
            change = sustain._Change(knots, np.zeros((3, len(note.rows))))
            motion = note.controls(note.changes, change)
            yield None, None, note.assess(motion, trial)

        # Supply known replays to isolate the acceptance decision, including
        # peaks elsewhere which existed before the note was edited.
        for case in ("exact", "overload", "octave", "release", "unchanged"):
            with self.subTest(case=case):
                trial = target.copy()
                if case == "overload":
                    trial[RATE // 2] = .99
                if case == "octave":
                    trial = vowel(392.)
                if case == "release":
                    trial[-1200:] = 0.
                if case == "unchanged":
                    trial = original
                with (patch.object(sustain._Vowel, "starts", candidates),
                      patch.object(sustain._Vowel, "refine", lambda self, tract, change, result: result)):
                    pose, y, records = sustain.refine_holds(None, target, original_motion, original)
                np.testing.assert_array_equal(original_motion, snapshot)
                self.assertEqual(len(records), 1)
                self.assertEqual(records[0]["accepted"], case == "exact")
                if case != "exact":
                    self.assertIs(pose, original_motion)
                    self.assertIs(y, original)
                    continue
                np.testing.assert_array_equal(y, target)
                self.assertEqual(pose.shape, (201, 41))
                np.testing.assert_array_equal(pose[:, 32:39], snapshot[:, 32:])
                np.testing.assert_array_equal(pose[[0, -1], :39], snapshot[[0, -1]])
                self.assertTrue(((pose >= MEDIAL_MINIMUM) & (pose <= MEDIAL_MAXIMUM)).all())


if __name__ == "__main__":
    unittest.main()

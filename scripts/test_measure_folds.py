import tempfile
import unittest
from pathlib import Path

import numpy as np

from measure_folds import (
    AUDIO_RATE,
    CAMERA_RATE,
    FRAME_SHAPE,
    SIMULATION_RATE,
    SIMULATION_SAMPLES,
    Recording,
    Simulation,
    above_fraction,
    egg_contact,
    half_opening,
    nearest_trial,
    optical_opening,
    paired_stats,
    simulation_trials,
)


class FoldChecks(unittest.TestCase):
    def test_fraction_resolves_crossings_between_phase_bins(self):
        trace = np.array([0.0, 1.0, 2.0, 1.0, 0.0])
        self.assertAlmostEqual(above_fraction(trace, 0.5), 0.75)
        self.assertAlmostEqual(above_fraction(trace, 1.5), 0.25)

    def test_opening_is_relative_to_each_trace(self):
        phase = np.arange(SIMULATION_SAMPLES) * 197 / SIMULATION_RATE
        aperture = (phase % 1 < 0.38).astype(float)
        width, coherence = half_opening(phase, aperture * 60.0 + 9.0)
        self.assertAlmostEqual(width, 0.38, delta=0.012)
        self.assertGreater(coherence, 0.8)
        self.assertEqual(half_opening(phase, np.ones_like(phase)), (None, 0.0))

    def test_optical_opening_tracks_a_dark_slit(self):
        phase = np.arange(FRAME_SHAPE[0]) * 217 / CAMERA_RATE
        video = np.full(FRAME_SHAPE, 190, dtype=np.uint8)
        opening = phase % 1 < 0.43
        video[:, 90:123, 60:71] = np.where(opening, 24, 164)[:, None, None]
        widths, coherence = optical_opening(video, phase)
        self.assertGreater(coherence, 0.8)
        for width in widths:
            self.assertAlmostEqual(width, 0.43, delta=0.03)

    def test_contact_thresholds_measure_different_fractions(self):
        hz = 225.0
        cycle = (np.arange(8821) * hz / AUDIO_RATE) % 1
        wave = np.interp(cycle, [0, 0.05, 0.08, 0.33, 0.53, 1], [0, 0, 1, 0.8, 0, 0])
        contact, count, ratio = egg_contact(wave, hz, 40)
        self.assertGreater(count, 20)
        self.assertGreater(ratio, 1.25)
        self.assertIsNotNone(contact)
        self.assertGreater(contact[0], contact[1])
        self.assertGreater(contact[1], contact[2])
        self.assertAlmostEqual(contact[3], 0.36, delta=0.06)

    def test_pitch_matching_keeps_a_silent_nearest_trial(self):
        trial = {
            200: Simulation(200, 200.1, 0.4),
            210: Simulation(210, None, None),
            220: Simulation(220, 220.1, 0.42),
        }
        self.assertEqual(nearest_trial(trial, 205), trial[200])
        self.assertEqual(nearest_trial(trial, 208), trial[210])
        self.assertIsNone(nearest_trial(trial, 190))

    def test_simulation_rejects_nonfinite_and_duplicate_rows(self):
        header = "condition\thz\tarea_mm2\n"
        silence = "0 " * (SIMULATION_SAMPLES - 1)
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "trace.tsv"
            path.write_text(header + f"normal\t220\t{silence}nan\n")
            with self.assertRaisesRegex(ValueError, "finite and nonnegative"):
                simulation_trials(path)
            line = f"breathy\t220\t{silence}0\n"
            path.write_text(header + line + line)
            with self.assertRaisesRegex(ValueError, "unique"):
                simulation_trials(path)
            path.write_text(header + line)
            result = simulation_trials(path)
        self.assertEqual(result["breathy"][220], Simulation(220, None, None))

    def test_paired_analysis_weights_participants_before_the_group_median(self):
        def row(who, style, opening):
            return Recording(
                who, style, "medium", 200.0, (opening,) * 3, 0.9,
                200.0, None, 12, 2.1, None,
            )
        pairs = [
            (row("F01", "normal", .4), row("F01", "breathy", .6)),
            (row("F01", "normal", .5), row("F01", "breathy", .7)),
            (row("F01", "normal", .6), row("F01", "breathy", .8)),
            (row("M01", "normal", .5), row("M01", "breathy", .2)),
        ]
        contrast = paired_stats(pairs)["optical"][1]
        self.assertEqual(contrast["participants"], 2)
        self.assertEqual(contrast["pairs"], 4)
        self.assertAlmostEqual(contrast["median_participant_delta"], 0.05)
        self.assertAlmostEqual(contrast["median_pair_delta"], -0.20)


if __name__ == "__main__":
    unittest.main()

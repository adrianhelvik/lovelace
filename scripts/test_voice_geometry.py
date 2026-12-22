"""Geometry-only fitting and the observer CLI's compatibility boundary."""

from contextlib import redirect_stderr
from io import StringIO
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

import numpy as np
import soundfile as sf

import trace_voice
import voice_geometry as geometry
from voice_motion import HOP, MAXIMUM, MINIMUM, NAMES, RATE, TAIL, read_motion


class SimulatedRenderer:
    def __init__(self, executable, profile, samples):
        self.executable = executable
        self.profile = profile
        self.samples = samples

    def capture(self, *_):
        raise AssertionError("geometry must not run the movement observer")

    def render(self, controls):
        count = np.arange(self.samples)
        at = np.minimum(count // HOP, len(controls) - 1)
        pitch = controls[at, NAMES.index("pitch_hz")]
        gain = controls[at, NAMES.index("fold_gain_linear")]
        phase = np.cumsum(2 * np.pi * pitch / RATE)
        return (.03 * gain * np.sin(phase)).astype(np.float32)

    def batch(self, controls):
        return np.stack([self.render(take) for take in controls])


class GeometryTests(unittest.TestCase):
    def test_postures_respect_physical_limits(self):
        for poses, count in ((geometry.oral_postures(), 79), (geometry.noise_postures(), 22)):
            self.assertEqual(poses.shape, (count, 39))
            self.assertTrue(((poses >= MINIMUM) & (poses <= MAXIMUM)).all())
            np.testing.assert_array_equal(poses[:, -2:], poses[:, -2:].round())

    def test_continuity_prior_ignores_a_single_ambiguous_window(self):
        postures = geometry.oral_postures()[[0, 19]]
        cost = np.array([[0., 30.], [2., 0.], [0., 30.]])
        np.testing.assert_array_equal(geometry.track(cost, postures, 12.), [0, 0, 0])

    def test_geometry_produces_bounded_controls_without_a_model(self):
        samples = 6503
        time = np.arange(samples) / RATE
        wave = (.11 * np.sin(2 * np.pi * 143. * time)).astype(np.float32)
        for profile in (None, "af_heart"):
            renderer = SimulatedRenderer(Path("instrument"), profile, samples)
            with patch("voice_geometry.Renderer", SimulatedRenderer):
                result = geometry.initialize(wave, renderer)
            self.assertEqual(result.shape, ((samples + HOP - 1) // HOP + TAIL, len(NAMES)))
            self.assertEqual(result.dtype, np.float32)
            self.assertTrue(((result >= MINIMUM) & (result <= MAXIMUM)).all())
            self.assertTrue((result[:-TAIL, NAMES.index("pressure_pa")] > 0.).any())
            np.testing.assert_array_equal(result[-TAIL:, NAMES.index("pressure_pa")], 0.)

    def test_geometry_fit_provenance_and_replay_without_observer(self):
        with TemporaryDirectory() as work:
            work = Path(work)
            source = work / "recording.wav"
            count = 3600
            sf.write(source, .10 * np.sin(2 * np.pi * 135. * np.arange(count) / RATE), RATE)
            executable = work / "instrument"
            executable.touch()
            take = work / "take"
            with patch("trace_voice.Renderer", SimulatedRenderer), patch(
                "voice_geometry.Renderer", SimulatedRenderer,
            ):
                info = trace_voice.fit(source, take, executable, iterations=0, initial="geometry")
            self.assertEqual(info["initialization"], "geometry")
            self.assertNotIn("analysis_scale", info)
            self.assertNotIn("model", info["sha256"])
            self.assertEqual(read_motion(take / "motion.tsv")[1:], (count, None))
            self.assertEqual(list(work.glob("*.npz")), [])

    def test_cli_rejects_observer_options_with_geometry(self):
        args = ["fit", "missing.wav", "take", "--renderer", "missing", "--initial", "geometry"]
        for invalid in (["--model", "nonexistent"], ["--analysis-scale", "1"]):
            output = StringIO()
            with redirect_stderr(output), self.assertRaises(SystemExit) as status:
                trace_voice.main(args + invalid)
            self.assertEqual(status.exception.code, 2)
            self.assertIn("only for observer initialization", output.getvalue())


if __name__ == "__main__":
    unittest.main()

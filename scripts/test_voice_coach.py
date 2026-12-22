"""Score-conditioned movement, physical replay and intentional silence."""

import hashlib
import json
import os
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

import numpy as np
import trace_voice
from scipy.io import wavfile
from voice_coach import DEFAULT_MODEL, Coach
from voice_motion import HOP, MAXIMUM, MINIMUM, NAMES, RATE, read_motion
from voice_score import DEFAULT_EXECUTABLE, Score

PLANNER = Path(os.environ.get("VOICE_IMITATION", DEFAULT_EXECUTABLE))
BODY = Path(os.environ.get("VOICE_MIRROR", "target/release/examples/voice_mirror"))
SCORE = "dɪd ju hɪɹ ðæt?\t.93\t\t0\n_\t.161\naɪ\t.25\t56\t.16\nɹeɪn\t.37,.68\t64,62\t1\n"


class Predictor(unittest.TestCase):
    def test_pack_uses_numeric_vectors_and_matrices(self):
        model = Coach()
        with np.load(DEFAULT_MODEL, allow_pickle=False) as archive:
            for name in archive.files:
                if name != "metadata":
                    self.assertEqual(archive[name].dtype.kind, "f")
                    self.assertIn(archive[name].ndim, (1, 2))
        goals = model.ear(np.zeros((2, 297), np.float32))
        self.assertEqual(goals.shape, (2, 75))
        self.assertTrue(np.isfinite(goals).all())

    def test_invalid_coefficients_do_not_reach_the_renderer(self):
        with np.load(DEFAULT_MODEL, allow_pickle=False) as data:
            records = dict(data)
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / "wrong.npz"
            records["ear.read.bias"][0] = np.nan
            np.savez(path, **records)
            with self.assertRaisesRegex(ValueError, "ear.read.bias"):
                Coach(path)

    def test_one_native_phone_has_a_valid_movement_at_each_end(self):
        plan = (
            b"physical-score-v1\t24000\t120\t1200\t1\t11\n"
            b"phone\ta\t0\t1200\t0\t0\t1\t1\t0\t0\n" + b"pitch\t220\t1\n" * 11
        )
        with patch("voice_score.invoke", return_value=plan) as call:
            take = Coach().plan("a\t.05\t57\n", PLANNER, "af_heart")
        self.assertEqual(call.call_count, 1)
        self.assertEqual(call.call_args.args[1][0], "plan")
        self.assertEqual(take.controls.shape, (11, len(NAMES)))
        np.testing.assert_array_equal(take.controls[:, 25], 220.0)
        self.assertTrue(np.all(take.controls >= MINIMUM))
        self.assertTrue(np.all(take.controls <= MAXIMUM))

    def test_unknown_profile_and_conflicting_time_are_rejected(self):
        actor = Coach()
        with self.assertRaises(ValueError):
            actor.plan("a", PLANNER, "generic")
        with self.assertRaises(ValueError):
            actor.plan("a", PLANNER, "af_heart", timing=[2000], native_time=True)


@unittest.skipUnless(PLANNER.is_file() and BODY.is_file(), "set VOICE_IMITATION and VOICE_MIRROR")
class PhysicalPerformance(unittest.TestCase):
    def test_external_clock_and_native_pitch(self):
        model = Coach()
        for name in ("af_heart", "am_michael"):
            plain = Score("wʌn mɔɹ", PLANNER, name)
            lengths = plain.durations.copy()
            lengths[1] += 349
            native = model.plan(plain.text, PLANNER, name, native_time=True)
            np.testing.assert_array_equal(native.score.durations, plain.durations)
            take = model.plan(plain.text, PLANNER, name, timing=lengths, intonation=0.0)
            np.testing.assert_array_equal(take.score.durations, lengths)
            np.testing.assert_array_equal(take.controls[:, 25], take.score.pitch_hz)
            self.assertEqual(take.score.samples, plain.samples + 349)

    def test_written_pause_releases_pressure_and_both_sources(self):
        performance = Coach().plan(SCORE, PLANNER, "am_michael")
        score = performance.score
        rest = next(p for p in score.phones if p.symbol == " ")
        frames = np.arange(score.frame_count) * HOP
        silent = (frames >= rest.start) & (frames < rest.end)
        np.testing.assert_array_equal(performance.controls[silent][:, [23, 28, 29, 31, 32, 34, 38]], 0.0)
        tune = frames >= rest.end
        np.testing.assert_array_equal(performance.controls[tune, 25], score.pitch_hz[tune])
        wave = trace_voice.Renderer(BODY, "am_michael", score.samples).render(performance.controls)
        self.assertGreater(np.max(abs(wave[: rest.start])), 0.002)
        self.assertGreater(np.max(abs(wave[rest.end :])), 0.002)
        middle = wave[rest.start + RATE // 40 : rest.end - RATE // 40]
        self.assertLess(np.sqrt(np.mean(middle**2)), 1.0e-4)

    def test_cli_can_hold_a_single_vowel_without_changing_the_recorded_clock(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            source = root / "line.tsv"
            source.write_text("deɪ\t2.5\t64\t1\n_\t.25\n", encoding="utf-8")
            plain, held = root / "plain", root / "held"
            report = trace_voice.score(source, plain, PLANNER, BODY)
            self.assertNotIn("holds", report)
            timing = plain / "timing.txt"
            with patch("builtins.print"):
                trace_voice.main([
                    "score", str(source), str(held), "--hold", "--timing", str(timing),
                    "--planner", str(PLANNER), "--renderer", str(BODY),
                ])
            receipt = json.loads((held / "metrics.json").read_text())
            self.assertEqual(receipt["timing"], "explicit")
            self.assertEqual((held / "timing.txt").read_bytes(), timing.read_bytes())
            self.assertEqual((held / "score.tsv").read_bytes(), source.read_bytes())
            self.assertEqual([mark["block"] for mark in receipt["holds"]], [0])
            start, end = (receipt["holds"][0][name] for name in ("start", "end"))
            before, _, _ = read_motion(plain / "motion.tsv")
            after, _, _ = read_motion(held / "motion.tsv")
            np.testing.assert_array_equal(before[:, 25], after[:, 25])
            changed = np.any(before != after, axis=1)
            positions = np.flatnonzero(changed) * HOP
            self.assertGreater(len(positions), 0)
            self.assertGreaterEqual(positions.min(), start)
            self.assertLess(positions.max(), end)
            trace_voice.render(held / "motion.tsv", root / "again.wav", BODY)
            self.assertEqual((root / "again.wav").read_bytes(), (held / "physical.wav").read_bytes())

    def test_cli_and_replay_without_score_pack_or_preview(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            source, saved = root / "line.tsv", root / "performance"
            source.write_text(SCORE, encoding="utf-8")
            args = [
                "score",
                str(source),
                str(saved),
                "--profile",
                "af_heart",
                "--planner",
                str(PLANNER),
                "--renderer",
                str(BODY),
            ]
            with patch("builtins.print"):
                trace_voice.main(args)
            metrics = json.loads((saved / "metrics.json").read_text())
            wave = (saved / "physical.wav").read_bytes()
            self.assertEqual(hashlib.sha256(wave).hexdigest(), metrics["sha256"]["physical.wav"])
            with self.assertRaises(ValueError):
                trace_voice.score(source, saved, PLANNER, BODY)
            movement = root / "solo.tsv"
            (saved / "motion.tsv").rename(movement)
            _, samples, voice = read_motion(movement)
            self.assertEqual(voice, "af_heart")
            self.assertEqual(samples, int(np.loadtxt(saved / "timing.txt").sum()))
            source.unlink()
            for file in saved.iterdir():
                file.unlink()
            with patch("voice_coach.Coach", side_effect=AssertionError("inference during replay")):
                trace_voice.render(movement, root / "again.wav", BODY)
            self.assertEqual((root / "again.wav").read_bytes(), wave)
            self.assertEqual(wavfile.read(root / "again.wav")[0], RATE)


if __name__ == "__main__":
    unittest.main()

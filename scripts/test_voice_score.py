"""Hostile wire cases plus optional release executable integration tests."""

import json
import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

import numpy as np
import voice_score as score
from imitate_voice import (
    HEADER,
    LEGACY_HEADER,
    encode_controls,
    encode_gestures,
    validate_controls,
)
from scipy.io import wavfile

# Set VOICE_IMITATION to test an independently built release executable.
EXECUTABLE = Path(os.environ.get("VOICE_IMITATION", "target/release/examples/voice_imitation"))
SCORE = "tʰeɪ\t.28\t76\t.8\n_\t.055\nnaʊ\t.35\t69\t.3\n"
PLAN = (
    b"physical-score-v1\t24000\t120\t180\t2\t3\n"
    b"phone\t \t0\t120\t0\t0\t0\t0\t0\t0\n"
    b"phone\ta\t120\t180\t1\t0.55\t1\t1\t0\t0\n"
    b"pitch\t0\t0\npitch\t220\t.25\npitch\t220\t.25\n"
)


class Wire(unittest.TestCase):
    def test_plan_preserves_literal_space_and_clock(self):
        phones, frames = score.parse_plan(PLAN)
        self.assertEqual(phones[0].symbol, " ")
        self.assertAlmostEqual(phones[1].stress, 0.55)
        self.assertEqual(phones[1].end, 180)
        self.assertEqual(frames.dtype, np.float32)
        np.testing.assert_array_equal(frames[:, 0], [0.0, 220.0, 220.0])
        self.assertFalse(frames.flags.writeable)

    def test_malformed_plans(self):
        mutations = {
            "wrong version": (b"-v1", b"-v2"),
            "wrong sample rate": (b"24000", b"16000"),
            "wrong hop": (b"\t120\t180", b"\t60\t180"),
            "wrong count": (b"\t2\t3\n", b"\t2\t4\n"),
            "empty space": (b"phone\t \t", b"phone\t\t"),
            "multi-scalar IPA": (b"phone\ta\t", b"phone\txy\t"),
            "non-contiguous": (b"\ta\t120", b"\ta\t121"),
            "wrong block": (b"180\t1\t", b"180\t3\t"),
            "bad stress": (b"0.55", b"1.01"),
            "invalid flag": (b"0.55\t1", b"0.55\t2"),
            "invalid offglide": (b"0.55\t1\t1\t0\t0", b"0.55\t1\t1\t0\t60"),
            "rest pitch": (b"pitch\t0\t0", b"pitch\t220\t0"),
            "rest sung amount": (b"pitch\t0\t0", b"pitch\t0\t.1"),
            "active zero pitch": (b"pitch\t220", b"pitch\t0"),
            "out of wire pitch": (b"pitch\t220", b"pitch\t2101"),
            "out of range sung": (b"\t.25\n", b"\t1.01\n"),
            "invalid ASCII number": (b"pitch\t220", b"pitch\t2_20"),
            "nonfinite pitch": (b"pitch\t220", b"pitch\t1e9000"),
        }
        for description, (old, new) in mutations.items():
            with self.subTest(description=description), self.assertRaises(ValueError):
                score.parse_plan(PLAN.replace(old, new, 1))
        for data in (PLAN[:-1], PLAN + b"\n", PLAN + b"junk\n", b"", b"x" * (score.MAX_PLAN_BYTES + 1)):
            with self.assertRaises(ValueError):
                score.parse_plan(data)

    def test_bounded_integer_durations(self):
        self.assertEqual(score.timing_bytes([np.uint32(1), 120]), b"1\n120\n")
        for value in (
            [],
            [0],
            [-1],
            [1.5],
            [True],
            [np.bool_(True)],
            [2**128],
            [score.MAX_SAMPLES, 1],
            [1] * (score.MAX_TIMING_BYTES // 2 + 1),
            8,
        ):
            with self.subTest(value=str(type(value))), self.assertRaises(ValueError):
                score.timing_bytes(value)

    def test_guided_controls_and_legacy_are_distinct(self):
        rows = np.repeat(score.NEUTRAL.reshape(1, -1), 3, axis=0)
        rows[1, 0] = 2100
        rows[2, 0] = 32
        rows[1, 8] = 0.08
        np.testing.assert_array_equal(score.guided_controls(rows, 3), rows)
        with self.assertRaises(ValueError):
            validate_controls(rows, 3)
        for value in (-0.01, 31.99, 2100.1, float("nan"), float("inf"), 1.0e-100):
            bad = rows.astype(float)
            bad[0, 0] = value
            with self.subTest(value=value), self.assertRaises(ValueError):
                score.guided_controls(bad, 3)
        for bad in (rows[:, :23], rows.astype(str), rows.astype(complex)):
            with self.assertRaises(ValueError):
                score.guided_controls(bad, 3)

        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "gestures.tsv"
            path.write_bytes(score.GESTURE_VERSION + b"\n" + encode_gestures(rows, 0.25))
            wire, motor = score.load_motion(path, 3)
            self.assertEqual(motor, 0.25)
            np.testing.assert_array_equal(wire, rows)
            old = rows.astype(float)
            old[:, 0] = 220
            old[:, 8] = 1
            path.write_bytes(LEGACY_HEADER.encode() + b"\n" + encode_controls(old[:, :-1]))
            wire, motor = score.load_motion(path, 3)
            np.testing.assert_array_equal(wire, old)
            self.assertEqual(motor, 1.0)
            path.write_bytes(HEADER.encode() + b"\n" + encode_controls(rows))
            with self.assertRaises(ValueError):
                score.load_motion(path, 3)
            path.write_bytes(
                score.GESTURE_VERSION
                + b"\n"
                + HEADER.encode()
                + b"\n"
                + b"# motor_noise=nan\n"
                + encode_controls(rows)
            )
            with self.assertRaises(ValueError):
                score.load_motion(path, 3)

    def test_process_reply_clock_and_audio_errors(self):
        with patch.object(score, "invoke", return_value=PLAN):
            plan = score.Score("temporary")
            with self.assertRaisesRegex(ValueError, "different timing"):
                score.Score("temporary", durations=(72, 108))
        wrong = (b"", b"\0" * 721, np.full(180, np.nan, dtype="<f4").tobytes())
        for encoded in wrong:
            with patch.object(score, "invoke", return_value=encoded), self.assertRaises(ValueError):
                plan.render()
        for seed in (True, np.bool_(True), 0, 2**32, 1.5):
            with self.assertRaises(ValueError):
                plan.render(seed=seed)
        for amount in (True, np.bool_(True), -0.001, 1.01, float("inf")):
            with self.assertRaises(ValueError):
                plan.render(motor_noise=amount)

    def test_bundle_publication_and_noclobber(self):
        with patch.object(score, "invoke", return_value=PLAN):
            plan = score.Score("temporary")
        voice = np.zeros(plan.samples, dtype=np.float32)
        with tempfile.TemporaryDirectory() as tmp, patch.object(plan, "render", return_value=voice):
            root = Path(tmp)
            output = root / "bundle"
            output.mkdir()
            with self.assertRaises(FileExistsError):
                score.create_bundle(output, plan)
            self.assertTrue(output.is_dir())
            output.rmdir()

            real_link = os.link

            def failing_link(a, b):
                if Path(b).name == "gestures.tsv":
                    raise OSError("simulated disk failure")
                real_link(a, b)

            with patch.object(score.os, "link", side_effect=failing_link), self.assertRaises(OSError):
                score.create_bundle(output, plan)
            self.assertFalse(output.exists())
            score.create_bundle(output, plan, seed=41, motor_noise=0.75)
            config = json.loads((output / "settings.json").read_text())
            self.assertEqual(config["seed"], 41)
            self.assertEqual(score.load_motion(output / "gestures.tsv", plan.frame_count)[1], 0.75)


@unittest.skipUnless(EXECUTABLE.is_file(), "set VOICE_IMITATION to the release executable")
class Release(unittest.TestCase):
    def test_saved_movements_replay_without_the_preview(self):
        plan = score.Score(SCORE, EXECUTABLE, "af_heart")
        motion = plan.neutral_motion()
        motion[6:20, 0] = np.linspace(230, 290, 14)
        motion[10:50, 2] = 0.89
        motion[:, 8] = 0.08
        with tempfile.TemporaryDirectory() as tmp:
            bundle = Path(tmp) / "take"
            score.create_bundle(bundle, plan, motion, seed=71, motor_noise=0.55)
            preview = bundle / "physical.wav"
            original = preview.read_bytes()
            preview.unlink()
            replay = Path(tmp) / "replay.wav"
            score.replay_bundle(bundle, replay, EXECUTABLE)
            self.assertEqual(replay.read_bytes(), original)
            expected = plan.render(motion, seed=71, motor_noise=0.55)
            np.testing.assert_array_equal(wavfile.read(replay)[1], expected)

    def test_all_profiles_split_aspiration_and_rest(self):
        for name in ("generic", "af_heart", "af_bella", "am_michael", "af_nicole"):
            with self.subTest(name=name):
                plan = score.Score(SCORE, EXECUTABLE, name)
                self.assertEqual(plan.profile, name)
                self.assertEqual([p.symbol for p in plan.phones], list("thA nW"))
                self.assertTrue(plan.phones[1].aspiration)
                self.assertEqual(plan.frame_count, score.control_count(plan.samples))
                self.assertEqual(plan.samples, 16440)
                with self.assertRaises(ValueError):
                    plan.durations[0] = 0
                with self.assertRaises(ValueError):
                    plan.pitch_hz[0] = 0.0
                wave = plan.render(motor_noise=0.0, seed=19)
                self.assertEqual(wave.dtype, np.float32)
                self.assertEqual(wave.shape, (plan.samples,))
                rest = plan.phones[3]
                self.assertTrue(np.all(wave[rest.start : rest.end] == 0.0))
                self.assertEqual(np.count_nonzero(plan.neutral_motion()[:, 0]), 0)

    def test_short_score_does_not_inherit_the_legacy_fit_minimum(self):
        plan = score.Score("a\t.05\n", EXECUTABLE, durations=[1])
        self.assertEqual(plan.samples, 1)
        self.assertEqual(plan.frame_count, 2)
        self.assertEqual(plan.render().shape, (1,))

    def test_retime_and_direct_play_parity(self):
        original = score.Score(SCORE, EXECUTABLE, "af_heart")
        durations = original.durations.copy()
        durations[0] += 37
        durations[2] -= 20
        plan = score.Score(SCORE, EXECUTABLE, "af_heart", durations)
        self.assertEqual(plan.samples, original.samples + 17)
        np.testing.assert_array_equal(plan.durations, durations)
        moves = plan.neutral_motion()
        moves[2:12, 0] = 310.0
        moves[:, 2] = 0.93
        wave = plan.render(moves, seed=871, motor_noise=0.32)
        with tempfile.TemporaryDirectory() as tmp:
            source, timing = Path(tmp) / "score.tsv", Path(tmp) / "timing.txt"
            source.write_text(SCORE)
            timing.write_bytes(score.timing_bytes(durations))
            raw = subprocess.run(
                [
                    EXECUTABLE.resolve(),
                    "play",
                    "af_heart",
                    source,
                    timing,
                    "871",
                    "--motor-noise",
                    ".32",
                ],
                input=encode_controls(moves),
                capture_output=True,
                check=True,
                timeout=20,
            ).stdout
            self.assertEqual(wave.tobytes(), raw)

    def test_cli_roundtrip_collision_and_edit(self):
        script = Path(score.__file__)
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            source, bundle = root / "source.tsv", root / "bundle"
            source.write_text(SCORE)

            def run(*args):
                return subprocess.run(
                    [
                        sys.executable,
                        str(script),
                        *map(str, args),
                        "--executable",
                        str(EXECUTABLE.resolve()),
                    ],
                    capture_output=True,
                    check=False,
                    timeout=20,
                )

            command = run(
                "render", source, bundle, "--profile", "af_bella", "--seed", 17, "--motor-noise", ".8"
            )
            self.assertEqual(command.returncode, 0, command.stderr.decode())
            output = root / "play.wav"
            command = run("replay", bundle, output)
            self.assertEqual(command.returncode, 0, command.stderr.decode())
            expected = (bundle / "physical.wav").read_bytes()
            self.assertEqual(output.read_bytes(), expected)
            self.assertNotEqual(run("replay", bundle, output).returncode, 0)
            self.assertEqual(output.read_bytes(), expected)
            frames = score.control_count(16440)
            motions, noise = score.load_motion(bundle / "gestures.tsv", frames)
            motions[:, 1] = -5.0
            (bundle / "gestures.tsv").write_bytes(
                score.GESTURE_VERSION + b"\n" + encode_gestures(motions, noise)
            )
            altered = root / "edited.wav"
            command = run("replay", bundle, altered)
            self.assertEqual(command.returncode, 0, command.stderr.decode())
            self.assertNotEqual(altered.read_bytes(), expected)
            self.assertEqual(wavfile.read(altered)[0], 24000)
            override = root / "override.wav"
            command = run("replay", bundle, override, "--profile", "am_michael", "--motor-noise", "0")
            self.assertEqual(command.returncode, 0, command.stderr.decode())
            adjusted_plan = score.Score(
                SCORE, EXECUTABLE, "am_michael", score.load_durations(bundle / "timing.txt")
            )
            expected = adjusted_plan.render(motions, seed=17, motor_noise=0.0)
            np.testing.assert_array_equal(wavfile.read(override)[1], expected)


if __name__ == "__main__":
    unittest.main()

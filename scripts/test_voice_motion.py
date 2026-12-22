import subprocess
import unittest
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest.mock import patch

import numpy as np

from voice_motion import HOP, RATE, RESPONSE, TAIL, Renderer, encode_motion, read_motion


def valid_poses(frames):
    row = np.array(
        [80] * 22 + [20, 0, .8, 192, 0, 0, .1, .02, .5, 0, 128, 1, 0, .8, 0, 21, 1],
        dtype=np.float32,
    )
    return np.tile(row, (frames, 1))


class MotionTests(unittest.TestCase):
    samples = 1223

    def test_exact_round_trip_and_tail(self):
        poses = valid_poses(23)
        poses[:, 0] = np.nextafter(np.float32(200), np.float32(0))
        poses[0, 1] = np.float32(-0.)
        poses[1, 2] = np.nextafter(np.float32(0), np.float32(1))
        with TemporaryDirectory() as folder:
            filepath = Path(folder) / "take.tsv"
            for profile in (None, "am_michael"):
                filepath.write_bytes(encode_motion(poses, self.samples, profile))
                recovered, samples, body = read_motion(filepath)
                self.assertEqual((samples, body), (self.samples, profile))
                self.assertEqual(recovered.shape, (11, 39))
                self.assertEqual(recovered.dtype, np.float32)
                self.assertEqual(recovered.tobytes(), poses[:11].tobytes())

    def test_version_header_count_and_grid(self):
        good = encode_motion(valid_poses(11), self.samples, None)
        broken = (
            good.replace(b"voice-motion-v1", b"voice-motion-v2"),
            good.replace(b"jet_position_section", b"new_column"),
            good.replace(b"\n5\t", b"\n6\t"),
            good.replace(b"\n5\t", b"\n5\t0\t"),
            good.replace(b"profile=generic", b"profile=missing"),
            good[:-30],
            good + b"\n",
            b"X" * 5_000_001,
        )
        with TemporaryDirectory() as folder:
            path = Path(folder) / "take.tsv"
            for data in broken:
                path.write_bytes(data)
                with self.assertRaises(ValueError):
                    read_motion(path)

    def test_limiting_and_discrete_controls(self):
        for field, value in ((0, -1), (22, 401), (23, float("inf")), (25, 31),
                             (31, 129), (33, .9), (37, 20.5), (38, .999999999)):
            poses = valid_poses(11).astype(np.float64)
            poses[0, field] = value
            with self.subTest(field=field, value=value), self.assertRaises(ValueError):
                encode_motion(poses, self.samples, None)
        for samples in (1199, 480001, 1600.1):
            with self.assertRaises(ValueError):
                Renderer(Path("voice_mirror"), None, samples)


class TransportTests(unittest.TestCase):
    samples = 1223

    def make_renderer(self):
        return Renderer(Path("voice_mirror"), "af_heart", self.samples)

    def test_stream_uses_the_playback_anatomy_and_supplies_its_own_tail(self):
        audio = np.full(self.samples, .21, dtype="<f4")
        frames = (self.samples + HOP - 1) // HOP + 1
        with patch("voice_motion.subprocess.run") as run:
            run.return_value.stdout = valid_poses(frames).astype("<f4").tobytes()
            poses = self.make_renderer().follow(audio, 3)
            self.assertEqual(poses.shape, (frames, 39))
            self.assertTrue(poses.flags.writeable)
            self.assertEqual(run.call_args.args[0][1:],
                             ["--capture", "--geometry", "3", "--profile", "af_heart"])
            self.assertEqual(run.call_args.kwargs["input"], audio.tobytes())
            for count in [True, -1, 4, 2.5]:
                with self.subTest(count=count), self.assertRaises(ValueError):
                    self.make_renderer().follow(audio, count)
            with self.assertRaises(ValueError):
                self.make_renderer().follow(audio[:-1], 0)
            with self.assertRaisesRegex(ValueError, "timing"):
                self.make_renderer().follow(audio, 3, timing="fast")
            run.assert_called_once()
            self.make_renderer().follow(audio, 2, timing="responsive")
            self.assertEqual(run.call_args.args[0][1:],
                             ["--capture", "--geometry", "2", "--timing", "responsive",
                              "--profile", "af_heart"])

    def test_capture_pad_and_argument_separation(self):
        frames = (self.samples + HOP - 1) // HOP + TAIL
        with patch("voice_motion.subprocess.run") as run:
            run.return_value.stdout = valid_poses(frames).astype("<f4").tobytes()
            audio = np.full(self.samples, .25, dtype=np.float32)
            poses = self.make_renderer().capture(audio, Path("test.model"), .914)
        self.assertEqual(poses.shape, (frames, 39))
        self.assertTrue(poses.flags.writeable)
        args = run.call_args.args[0][1:]
        self.assertEqual(args, ["--capture", "--model", "test.model", "--analysis-scale", "0.914"])
        options = run.call_args.kwargs
        payload = np.frombuffer(options["input"], dtype="<f4")
        self.assertEqual(len(payload), (frames + 4) * HOP)
        np.testing.assert_array_equal(payload[:self.samples], audio)
        self.assertFalse(np.any(payload[self.samples:]))
        self.assertTrue(options["check"])
        self.assertGreater(options["timeout"], 0)

    def test_replay_batch_uses_one_call_and_trims_each_take(self):
        frames = 11
        poses = valid_poses(frames)
        raw = np.arange(2 * frames * HOP, dtype="<f4").reshape(2, frames * HOP)
        renderer = self.make_renderer()
        with patch("voice_motion.subprocess.run") as run:
            run.return_value.stdout = raw.tobytes()
            takes = renderer.batch(np.stack([poses, poses]))
            run.assert_called_once()
            self.assertEqual(
                run.call_args.args[0][1:], ["--replay", "--profile", "af_heart", "--batch-frames", "11"],
            )
        np.testing.assert_array_equal(takes, raw[:, RESPONSE:RESPONSE + self.samples])

        with patch("voice_motion.subprocess.run") as run:
            run.return_value.stdout = raw[0].tobytes()
            take = renderer.render(poses)
            self.assertEqual(run.call_args.args[0][1:], ["--replay", "--profile", "af_heart"])
        np.testing.assert_array_equal(take, takes[0])
        self.assertEqual(take.dtype, np.float32)

    def test_rejects_partial_nonfinite_and_failed_replay(self):
        poses = valid_poses(11)
        renderer = self.make_renderer()
        with patch("voice_motion.subprocess.run") as run:
            for raw in (b"", b"\0" * (4 * 11 * HOP - 1),
                        np.full(11 * HOP, np.nan, dtype="<f4").tobytes()):
                run.return_value.stdout = raw
                with self.assertRaises(RuntimeError):
                    renderer.render(poses)
            for error in (
                subprocess.CalledProcessError(2, ["voice_mirror"], stderr=b"bad input"),
                subprocess.TimeoutExpired(["voice_mirror"], 60),
            ):
                run.side_effect = error
                with self.assertRaises(RuntimeError):
                    renderer.render(poses)


if __name__ == "__main__":
    unittest.main()

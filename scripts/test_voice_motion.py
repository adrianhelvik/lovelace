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


def medial_poses(frames):
    ratios = np.column_stack((
        np.linspace(.75, 1.25, frames, dtype=np.float32),
        np.linspace(1.15, .70, frames, dtype=np.float32),
    ))
    return np.column_stack((valid_poses(frames), ratios))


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

    def test_medial_file_round_trips_and_requires_its_own_columns(self):
        poses = medial_poses(23)
        poses[2, 39] = np.nextafter(np.float32(1), np.float32(0))
        encoded = encode_motion(poses, self.samples, "af_heart")
        self.assertTrue(encoded.startswith(b"# voice-motion-v2\t"))
        self.assertTrue(encoded.splitlines()[1].endswith(
            b"\tmedial_depth_ratio\tmedial_rounding_ratio",
        ))
        short = encoded.splitlines()
        short[2] = short[2].rsplit(b"\t", 1)[0]
        broken = (
            encoded.replace(b"voice-motion-v2", b"voice-motion-v1"),
            encoded.replace(b"medial_depth_ratio", b"medial_rounding_ratio"),
            b"\n".join(short) + b"\n",
        )
        with TemporaryDirectory() as folder:
            path = Path(folder) / "take.tsv"
            path.write_bytes(encoded)
            restored, samples, body = read_motion(path)
            self.assertEqual((samples, body), (self.samples, "af_heart"))
            self.assertEqual(restored.shape, (11, 41))
            self.assertEqual(restored.tobytes(), poses[:11].tobytes())
            for data in broken:
                path.write_bytes(data)
                with self.assertRaises(ValueError):
                    read_motion(path)

    def test_medial_ranges_and_legacy_discrete_fields_are_checked(self):
        with TemporaryDirectory() as folder:
            path = Path(folder) / "take.tsv"
            good = encode_motion(medial_poses(11), self.samples, None).decode("ascii")
            for field, value in ((37, 1.5), (38, .999999999), (39, .74), (39, 1.26),
                                 (40, .69), (40, 1.16), (40, float("nan"))):
                poses = medial_poses(11).astype(np.float64)
                poses[0, field] = value
                with self.subTest(field=field, value=value), self.assertRaises(ValueError):
                    encode_motion(poses, self.samples, None)
                lines = good.splitlines()
                first = lines[2].split("\t")
                first[field + 1] = str(value)
                lines[2] = "\t".join(first)
                path.write_text("\n".join(lines) + "\n", encoding="ascii")
                with self.subTest(file_field=field, value=value), self.assertRaises(ValueError):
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

    def test_reflex_returns_normalized_motion_without_an_audio_input(self):
        expected = np.array([.17, -.25, 1.14], dtype="<f4")
        with patch("voice_motion.subprocess.run") as run:
            run.return_value.stdout = expected.tobytes()
            actual = self.make_renderer().reflex(5.4, .18, 722, 3)
            np.testing.assert_array_equal(actual, expected)
            self.assertEqual(run.call_args.args[0][1:], ["--reflex", "5.4", "0.18", "722", "3"])
            self.assertEqual(run.call_args.kwargs["input"], b"")
            with self.assertRaisesRegex(RuntimeError, "length"):
                self.make_renderer().reflex(5.4, .18, 3, 2)

    def test_reflex_rejects_bad_rates_seeds_and_lengths_before_starting(self):
        with patch("voice_motion.subprocess.run") as run:
            for args in ((np.nan, 0., 1, 1), (5., np.inf, 1, 1), (5., 0., 0, 1),
                         (5., .18, 2**32, 20), (4., 0., True, 2), (3.5, 0., 4, 3.5),
                         (8.25, .35, 1, 0), (6., .18, 423, 4201)):
                with self.subTest(args=args), self.assertRaises(ValueError):
                    self.make_renderer().reflex(*args)
            run.assert_not_called()

    def test_tract_response_returns_the_gain_and_slopes_of_each_bin(self):
        areas = valid_poses(3)[:, :23]
        areas[1, 22] = 0.
        hz = np.array([0., 251., 24000.])
        grids = np.broadcast_to(hz, (3, len(hz)))
        reply = np.arange(3 * len(hz) * 24, dtype="<f4").reshape(3, len(hz), 24)
        with patch("voice_motion.subprocess.run") as run:
            run.return_value.stdout = reply.tobytes()
            for frequencies in (hz, grids, grids / np.arange(1, 4)[:, None]):
                gain, slopes = self.make_renderer().tract_response(areas, frequencies)
                np.testing.assert_array_equal(gain, reply[..., -1])
                np.testing.assert_array_equal(slopes, reply[..., :-1])
                self.assertEqual(run.call_args.args[0][1:],
                                 ["--tract-slopes", "3", "--with-gain", "--profile", "af_heart"])
                grid = np.broadcast_to(frequencies, grids.shape)
                request = np.column_stack((areas, grid)).astype("<f4")
                self.assertEqual(run.call_args.kwargs["input"], request.tobytes())

    def test_invalid_tract_requests_do_not_reach_the_process(self):
        areas = valid_poses(2)[:, :23]
        with patch("voice_motion.subprocess.run") as run:
            for bad in (areas[0], areas[:0], areas[:, :-1], areas * 32, -areas, areas * np.nan):
                with self.assertRaises(ValueError):
                    self.make_renderer().tract_response(bad, [110.])
            for bad in ([], 100., [np.inf], [-1.], [24001.], [[80., 155.]], np.ones(65)):
                with self.assertRaises(ValueError):
                    self.make_renderer().tract_response(areas, bad)
            run.assert_not_called()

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
            self.make_renderer().follow(audio, 2, timing="responsive", frication=True)
            self.assertEqual(run.call_args.args[0][1:],
                             ["--capture", "--geometry", "2", "--frication", "--timing",
                              "responsive", "--profile", "af_heart"])
            with self.assertRaisesRegex(ValueError, "frication"):
                self.make_renderer().follow(audio, 2, frication="true")

    def test_aspirated_vowels_is_an_independent_stream_flag(self):
        audio = np.full(self.samples, .21, dtype="<f4")
        frames = (self.samples + HOP - 1) // HOP + 1
        renderer = self.make_renderer()
        with patch("voice_motion.subprocess.run") as run:
            run.return_value.stdout = valid_poses(frames).astype("<f4").tobytes()
            for invalid in (1, None, "true"):
                with self.subTest(invalid=invalid), self.assertRaisesRegex(ValueError, "aspirated_vowels"):
                    renderer.follow(audio, 2, aspirated_vowels=invalid)
            run.assert_not_called()
            renderer.follow(audio, 2, aspirated_vowels=True)
            self.assertEqual(run.call_args.args[0][1:],
                             ["--capture", "--geometry", "2", "--aspirated-vowels", "--profile", "af_heart"])
            poses = renderer.follow(audio, 2, timing="responsive", frication=True, aspirated_vowels=np.bool_(True))
            self.assertEqual(run.call_args.args[0][1:],
                             ["--capture", "--geometry", "2", "--frication", "--aspirated-vowels",
                              "--timing", "responsive", "--profile", "af_heart"])
            np.testing.assert_array_equal(poses, valid_poses(frames))

    def test_quiet_notes_combine_with_existing_live_settings(self):
        audio = np.full(self.samples, .02, dtype="<f4")
        frames = (self.samples + HOP - 1) // HOP + 1
        renderer = self.make_renderer()
        with patch("voice_motion.subprocess.run") as run:
            run.return_value.stdout = valid_poses(frames).astype("<f4").tobytes()
            for invalid in ("off", 1, None):
                with self.subTest(invalid=invalid), self.assertRaisesRegex(ValueError, "quiet_notes"):
                    renderer.follow(audio, 2, quiet_notes=invalid)
            run.assert_not_called()
            poses = renderer.follow(audio, 0, timing="responsive", frication=True,
                                    aspirated_vowels=True, quiet_notes=np.bool_(True))
            self.assertEqual(run.call_args.args[0][1:],
                             ["--capture", "--geometry", "0", "--frication", "--aspirated-vowels",
                              "--quiet-notes", "--timing", "responsive", "--profile", "af_heart"])
            np.testing.assert_array_equal(poses, valid_poses(frames))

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

    def test_listen_captures_unpadded_audio_and_one_final_replay_row(self):
        audio = np.full(self.samples, .12, dtype="<f4")
        frames = (self.samples + HOP - 1) // HOP + 1
        with patch("voice_motion.subprocess.run") as run:
            run.return_value.stdout = valid_poses(frames).astype("<f4").tobytes()
            body = Renderer(Path("voice_mirror"), "am_michael", self.samples)
            poses = body.listen(audio, Path("listener.model"), -2.5)
            self.assertEqual(run.call_args.args[0][1:], [
                "--capture", "--listen", "listener.model", "--profile", "am_michael",
                "--semitones", "-2.5",
            ])
            self.assertEqual(run.call_args.kwargs["input"], audio.tobytes())
            self.assertTrue(poses.flags.writeable)
            np.testing.assert_array_equal(poses, valid_poses(frames))
            for invalid in (b"", np.full((frames, 39), np.nan, dtype="<f4").tobytes()):
                with self.subTest(size=len(invalid)), self.assertRaises(RuntimeError):
                    run.return_value.stdout = invalid
                    body.listen(audio, Path("listener.model"))

    def test_listen_rejects_invalid_parameters_before_starting(self):
        audio = np.zeros(self.samples, dtype=np.float32)
        model = Path("listener.model")
        body = self.make_renderer()
        with patch("voice_motion.subprocess.run") as run:
            for profile in (None, "af_bella", "af_nicole"):
                with self.subTest(profile=profile), self.assertRaisesRegex(ValueError, "profile"):
                    Renderer(body.executable, profile, self.samples).listen(audio, model)
            for interval in (True, -24.1, 24.1, np.nan, np.inf, "4"):
                with self.subTest(interval=interval), self.assertRaisesRegex(ValueError, "semitones"):
                    body.listen(audio, model, interval)
            for wave in (audio[:-1], audio[:, None], np.full_like(audio, np.nan)):
                with self.assertRaises(ValueError):
                    body.listen(wave, model)
            run.assert_not_called()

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

    def test_medial_dispatches_extended_rows_without_changing_audio_framing(self):
        poses = medial_poses(11)
        renderer = self.make_renderer()
        stream = np.arange(11 * HOP, dtype="<f4")
        with patch("voice_motion.subprocess.run") as run:
            run.return_value.stdout = stream.tobytes()
            wave = renderer.render(poses)
            self.assertEqual(run.call_args.args[0][1:], ["--replay", "--medial", "--profile", "af_heart"])
            self.assertEqual(run.call_args.kwargs["input"], poses.astype("<f4").tobytes())
            run.return_value.stdout = stream.tobytes() * 2
            takes = renderer.batch(np.stack((poses, poses)))
            self.assertEqual(run.call_args.args[0][1:], [
                "--replay", "--medial", "--profile", "af_heart", "--batch-frames", "11",
            ])
        np.testing.assert_array_equal(wave, stream[RESPONSE:RESPONSE + self.samples])
        np.testing.assert_array_equal(takes, np.stack((wave, wave)))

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

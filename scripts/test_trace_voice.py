"""Regression checks for fitting a voice without a phonetic score."""

import json
import unittest
from contextlib import redirect_stderr, redirect_stdout
from io import StringIO
from pathlib import Path
from tempfile import TemporaryDirectory
from types import SimpleNamespace
from unittest.mock import patch

import numpy as np
import soundfile as sf

import trace_voice as trace
import voice_inversion as inverse
from voice_motion import HOP, RATE, RESPONSE, TAIL, encode_motion, read_motion


def tone(hz=222., duration=.24, rate=RATE):
    return (.1 * np.sin(np.arange(round(rate * duration)) * (2 * np.pi * hz / rate))).astype(np.float32)


def gestures(frames):
    return np.tile(np.array(
        [85.] * 22 + [0., 660., .9, 222., 0., 0., .1, .02, .15, 1., .7, 14., .4, .3, .1, 17., 0.],
        dtype=np.float32,
    ), (frames, 1))


class MotionSearchTests(unittest.TestCase):
    def test_width_and_gain_coordinates_preserve_limits_and_categorical_decisions(self):
        rows = gestures(4)
        rows[1, 0] = 0.
        rows[1, 31] = 0.
        rows[2, 22] = 400.
        rows[2, 38] = 1.
        expected = rows.copy()
        expected[1, 0] = .05  # The waveguide's residual oral leakage.
        restored = inverse.physical(inverse.coordinates(rows))
        np.testing.assert_allclose(restored, expected, atol=1e-6)
        np.testing.assert_array_equal(restored[:, -2:], rows[:, -2:])
        self.assertEqual(restored[0, 22], 0.)
        self.assertNotIn(inverse.PITCH, inverse.ACTIVE)
        self.assertFalse(set(inverse.ACTIVE) & {37, 38})

    def test_melody_follows_the_stronger_period_through_weak_subharmonics(self):
        wave = tone(246.) + .08 * tone(82.) + .6 * tone(492.)
        pitch, confidence = inverse.melody(wave, np.arange(40) * .005)
        np.testing.assert_allclose(pitch[8:36], 246., atol=2.)
        self.assertGreater(np.mean(confidence[8:36]), .95)

    def test_singing_track_preserves_clear_tones_including_bass(self):
        for hz in (82., 105., 217., 397.):
            with self.subTest(hz=hz):
                wave = sum(tone(hz * k) / k**.3 for k in range(1, 7))
                times = np.arange(0, len(wave), HOP) / RATE
                pitch, confidence = inverse.singing_melody(wave, times)
                expected, voiced = inverse.melody(wave, times)
                np.testing.assert_array_equal(pitch, expected)
                np.testing.assert_array_equal(confidence, voiced)
                self.assertAlmostEqual(np.median(pitch), hz, delta=.6)

    def test_singing_track_recovers_a_voice_over_low_interference(self):
        note = sum(tone(215. * k, 1.) / k**.3 for k in range(1, 7))
        wave = note + .55 * tone(76., 1.)
        times = np.arange(0, len(wave), HOP) / RATE
        standard, voiced = inverse.melody(wave, times)
        pitch, confidence = inverse.singing_melody(wave, times)
        self.assertLess(np.median(standard), 100.)
        self.assertAlmostEqual(np.median(pitch), 215., delta=1.)
        np.testing.assert_array_equal(confidence, voiced)

    def test_short_aperiodic_input_has_finite_pitch_and_no_voiced_targets(self):
        silence = np.zeros(RATE // 20)
        for track in (inverse.melody, inverse.singing_melody):
            pitch, confidence = track(silence, np.arange(10) * .005)
            self.assertTrue(np.all(np.isfinite(pitch)))
            np.testing.assert_array_equal(confidence, np.zeros(10))

    def test_banded_solve_responds_locally_and_in_the_correct_direction(self):
        count = 16
        size = len(inverse.ACTIVE)
        jacobian = np.zeros((count, 1, size))
        jacobian[:, 0, 8] = 1.
        error = np.zeros((count, 1))
        error[7:9] = 4.
        start = np.zeros((count, size))
        step = inverse.solve_motion(jacobian, error, np.ones_like(error), start, 2.)
        self.assertGreater(step[7, 8], step[3, 8])
        self.assertGreater(step[7, 8], step[7, 7])
        self.assertGreater(step[7, 7], 0.)
        np.testing.assert_allclose(step, step[::-1], atol=1e-10)
        np.testing.assert_allclose(step[:, 22:], 0.)
        zero = inverse.solve_motion(jacobian, error, np.zeros_like(error), start, 2.)
        np.testing.assert_array_equal(zero, start)

    def test_contact_noise_and_no_energy_do_not_overflow_spectral_bins(self):
        centers = np.arange(0, 2400, 240)
        pitches = np.linspace(58., 1200., len(centers))
        measurement = inverse.Measurements(tone(), centers, pitches, np.ones_like(pitches))
        self.assertEqual(measurement.error(measurement.observe(tone())), 0.)
        self.assertTrue(np.isfinite(measurement.observe(np.zeros_like(tone()))).all())
        with self.assertRaisesRegex(ValueError, "same length"):
            measurement.observe(np.zeros(2400))
        with self.assertRaisesRegex(ValueError, "no audible material"):
            inverse.Measurements(np.zeros(2400), centers, pitches, np.ones_like(pitches))


class ExampleRenderer:
    """Small deterministic test double for the external renderer boundary."""

    def __init__(self, executable, profile, samples):
        self.executable = executable
        self.profile = profile
        self.samples = samples

    def capture(self, reference, model, scale):
        return gestures((self.samples + HOP - 1) // HOP + TAIL)

    def follow(self, reference, passes, *, timing, frication=False, aspirated_vowels=False, quiet_notes=False):
        return gestures((self.samples + HOP - 1) // HOP + 1)

    def listen(self, reference, model, semitones):
        rows = gestures((self.samples + HOP - 1) // HOP + 1)
        rows[:, 25] *= 2 ** (semitones / 12)
        return rows

    def render(self, controls):
        gains = np.repeat(controls[:, 31], HOP)[RESPONSE:RESPONSE + self.samples]
        return tone(duration=self.samples / RATE) * (.65 * gains)

    def batch(self, controls):
        return np.stack([self.render(take) for take in controls])


class TraceTests(unittest.TestCase):
    def setUp(self):
        folder = TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.folder = Path(folder.name)

    def test_clip_limits_mono_resampling_and_quiet_voices(self):
        source = self.folder / "input.wav"
        sf.write(source, .01 * tone(rate=16000), 16000, subtype="FLOAT")
        result, gain = trace.load_audio(source)
        self.assertEqual(result.shape, (len(tone()),))
        self.assertGreater(gain, 1.)
        for x in (np.zeros(RATE), tone(duration=.01), tone(duration=20.1), np.full(RATE, np.nan),
                  np.stack([tone(), tone()], axis=1)):
            sf.write(source, x, RATE, subtype="FLOAT")
            with self.assertRaises(ValueError):
                trace.load_audio(source)

    def test_bend_and_support_are_applied_to_commands_without_mutating_the_original(self):
        curve = self.folder / "curve.tsv"
        curve.write_text("seconds\tpressure_ratio\tsemitones\tgain_db\n0\t1\t0\t0\n.05\t.5\t12\t-6\n")
        changes = trace.curve_values(curve, 12, 1400)
        before = gestures(12)
        altered = trace.perform(before, 0., changes)
        self.assertAlmostEqual(altered[5, 25], 222. * np.sqrt(2.), places=4)
        self.assertEqual(altered[-1, 25], 444.)
        self.assertEqual(altered[-1, 23], 330.)
        self.assertAlmostEqual(altered[-1, 32], .7 * 10 ** (-6 / 20), places=5)
        np.testing.assert_array_equal(before, gestures(12))
        np.testing.assert_array_equal(before[:, :23], altered[:, :23])
        np.testing.assert_array_equal(before[:, 33:], altered[:, 33:])
        with self.assertRaises(ValueError):
            trace.perform(before, 13., changes)

    def test_bad_curve_does_not_silently_change_a_take(self):
        curve = self.folder / "curve.tsv"
        for text in (
            "", "seconds\tgain_db\n", "seconds\tunknown\n0\t3", "seconds\tsemitones\n.2\t2",
            "seconds\tgain_db\n0\tinf", "seconds\tgain_db\n0\t19",
            "seconds\tsemitones\n0\t0\n0\t1", "seconds\tsemitones\n0\t0\t1",
            "seconds\tgain_db\tgain_db\n0\t1\t1",
        ):
            curve.write_text(text)
            with self.subTest(text=text), self.assertRaises(ValueError):
                trace.curve_values(curve, 12, 1400)

    def test_listen_cli_defaults_to_the_reference_listener_and_heart(self):
        source = self.folder / "input.wav"
        destination = self.folder / "take"
        with patch("trace_voice.listen", return_value={}) as listen, redirect_stdout(StringIO()):
            trace.main(["listen", str(source), str(destination)])
        listen.assert_called_once_with(
            source, destination, Path("target/release/examples/voice_mirror"), trace.LISTENER_MODEL,
            profile="af_heart", semitones=0.,
        )

    @patch("trace_voice.Renderer", ExampleRenderer)
    def test_listen_publishes_self_contained_replay_and_provenance(self):
        source = self.folder / "input.wav"
        executable = self.folder / "voice_mirror"
        model = self.folder / "listener.model"
        executable.write_bytes(b"test voice executable")
        model.write_bytes(b"test listener data")
        waveform = tone(duration=.233)
        sf.write(source, waveform, RATE, subtype="FLOAT")
        for profile in ("af_heart", "am_michael"):
            with self.subTest(profile=profile), redirect_stdout(StringIO()) as output:
                destination = self.folder / profile / "take"
                trace.main([
                    "listen", str(source), str(destination), "--renderer", str(executable),
                    "--model", str(model), "--profile", profile, "--semitones", "-3.5",
                ])
                report = json.loads(output.getvalue())
                self.assertEqual(report, json.loads((destination / "metrics.json").read_text()))
                self.assertEqual(report["initialization"], "listen")
                self.assertEqual(report["semitones"], -3.5)
                self.assertEqual(report["output_profile"], profile)
                self.assertEqual(report["command"], [
                    str(executable.resolve()), "--capture", "--listen", str(model.resolve()),
                    "--profile", profile, "--semitones", "-3.5",
                ])
                files = {
                    "source": source, "renderer": executable, "model": model,
                    **{name: destination / name for name in ("motion.tsv", "physical.wav", "reference.wav")},
                }
                self.assertEqual(report["sha256"], {name: trace.digest(path) for name, path in files.items()})
                replay = destination / "replay.wav"
                trace.render(destination / "motion.tsv", replay, executable)
                self.assertEqual(replay.read_bytes(), (destination / "physical.wav").read_bytes())
                _, samples, body = read_motion(destination / "motion.tsv")
                self.assertEqual((samples, body), (len(waveform), profile))

    def test_listen_rejects_invalid_cli_options_and_source_without_publishing(self):
        source = self.folder / "stereo.wav"
        sf.write(source, np.column_stack((tone(), tone())), RATE, subtype="FLOAT")
        executable = self.folder / "voice_mirror"
        model = self.folder / "listener.model"
        executable.touch()
        model.touch()
        destination = self.folder / "take"
        argv = [
            "listen", str(source), str(destination), "--renderer", str(executable), "--model", str(model),
        ]
        for flags, message in (
            (["--profile", "af_nicole"], "invalid choice"),
            (["--semitones", "nan"], "semitones must be finite"),
            ([], "expected one mono voice"),
        ):
            with self.subTest(flags=flags), redirect_stderr(StringIO()) as stderr:
                with self.assertRaises(SystemExit):
                    trace.main([*argv, *flags])
                self.assertIn(message, stderr.getvalue())
                self.assertFalse(destination.exists())

    @patch("trace_voice.Renderer", ExampleRenderer)
    def test_listen_refuses_to_publish_when_the_recording_changes(self):
        source = self.folder / "input.wav"
        executable = self.folder / "voice_mirror"
        model = self.folder / "listener.model"
        destination = self.folder / "take"
        sf.write(source, tone(), RATE, subtype="FLOAT")
        executable.touch()
        model.touch()
        original = ExampleRenderer.listen

        def changed_recording(body, wave, model, semitones):
            sf.write(source, tone(hz=380.), RATE, subtype="FLOAT")
            return original(body, wave, model, semitones)

        with patch.object(ExampleRenderer, "listen", changed_recording):
            with self.assertRaisesRegex(RuntimeError, "source changed"):
                trace.listen(source, destination, executable, model)
        self.assertFalse(destination.exists())

    @patch("trace_voice.Renderer", ExampleRenderer)
    def test_stream_has_no_model_input_and_can_seed_a_longer_fit(self):
        source, executable = [self.folder / name for name in ("source.wav", "renderer")]
        sf.write(source, tone(), RATE, subtype="FLOAT")
        executable.touch()
        for iterations, passes, timing in [(0, None, None), (1, 3, "responsive")]:
            directory = self.folder / str(iterations)
            info = trace.fit(source, directory, executable, initial="stream", passes=passes,
                             timing=timing, profile="af_heart", iterations=iterations,
                             pitch_track="singing" if iterations else "standard")
            if iterations:
                self.assertEqual(info["pitch_track"], "singing")
            else:
                self.assertNotIn("pitch_track", info)
            self.assertEqual(info["timing"], timing or "standard")
            self.assertEqual(info["initialization"], "stream")
            self.assertNotIn("frication", info)
            self.assertNotIn("aspirated_vowels", info)
            self.assertNotIn("quiet_notes", info)
            self.assertNotIn("quiet_notes_fit", info)
            self.assertEqual(info["correction_passes"], 2 if passes is None else passes)
            self.assertNotIn("model", info["sha256"])
            self.assertNotIn("analysis_scale", info)
            self.assertEqual(info["sha256"]["physical.wav"], trace.digest(directory / "physical.wav"))
        for invalid in [{"pitch_track": "singing", "iterations": 0}, {"pitch_track": "other"},
                        {"passes": 2}, {"timing": "standard"}, {"initial": "geometry", "passes": 0},
                        {"initial": "stream", "model": source}, {"initial": "stream", "scale": 1.},
                        {"frication": True}, {"initial": "geometry", "frication": True},
                        {"initial": "stream", "frication": "on"}]:
            with self.subTest(invalid=invalid), self.assertRaises(ValueError):
                trace.fit(source, self.folder / "bad", executable, **invalid)

    @patch("trace_voice.Renderer", ExampleRenderer)
    def test_stream_can_listen_for_quiet_notes_without_a_model(self):
        source, executable, destination = (self.folder / name for name in ("source.wav", "renderer", "fit"))
        executable.touch()
        sf.write(source, tone(), RATE, subtype="FLOAT")
        for initial in ("geometry", "observer"):
            with self.subTest(initial=initial), self.assertRaisesRegex(ValueError, "--quiet-notes"):
                trace.fit(source, destination, executable, initial=initial, quiet_notes=True)
        with self.assertRaisesRegex(ValueError, "quiet_notes must be a boolean"):
            trace.fit(source, destination, executable, initial="stream", quiet_notes=1)

        count = (len(tone()) + HOP - 1) // HOP + 1
        out = StringIO()
        with patch.object(ExampleRenderer, "follow", autospec=True,
                          return_value=gestures(count)) as follow, redirect_stdout(out):
            trace.main(["fit", str(source), str(destination), "--renderer", str(executable),
                        "--initial", "stream", "--iterations", "0", "--quiet-notes"])
        self.assertEqual(follow.call_args.kwargs,
                         {"timing": "standard", "frication": False, "aspirated_vowels": False, "quiet_notes": True})
        result = json.loads(out.getvalue())
        self.assertTrue(result["quiet_notes"])
        self.assertNotIn("model", result["sha256"])
        self.assertEqual(result, json.loads((destination / "metrics.json").read_text()))

    def test_dynamic_pitch_requires_an_offline_pass(self):
        destination = self.folder / "fit"
        with patch("trace_voice.load_audio") as load, redirect_stderr(StringIO()) as errors:
            with self.assertRaises(SystemExit) as rejected:
                trace.main(["fit", str(self.folder / "voice.wav"), str(destination),
                            "--renderer", str(self.folder / "renderer"), "--initial", "stream",
                            "--iterations", "0", "--pitch-track", "dynamic", "--quiet-notes"])
        self.assertEqual(rejected.exception.code, 2)
        self.assertIn("--pitch-track dynamic requires fit iterations or --refine-holds", errors.getvalue())
        load.assert_not_called()
        self.assertFalse(destination.exists())

    @patch("trace_voice.Renderer", ExampleRenderer)
    def test_frication_opt_in_is_sent_to_the_stream_and_recorded(self):
        source = self.folder / "input.wav"
        executable = self.folder / "renderer"
        destination = self.folder / "fit"
        executable.touch()
        sf.write(source, tone(), RATE, subtype="FLOAT")
        count = (len(tone()) + HOP - 1) // HOP + 1
        with patch.object(ExampleRenderer, "follow", autospec=True,
                          return_value=gestures(count)) as follow:
            result = trace.fit(source, destination, executable, initial="stream", passes=3,
                               timing="responsive", iterations=0, frication=True)
        self.assertIs(result["frication"], True)
        self.assertNotIn("aspirated_vowels", result)
        self.assertEqual(follow.call_args.kwargs,
                         {"timing": "responsive", "frication": True, "aspirated_vowels": False, "quiet_notes": False})
        self.assertEqual(result, json.loads((destination / "metrics.json").read_text()))

    @patch("trace_voice.Renderer", ExampleRenderer)
    def test_fit_cli_passes_and_records_aspirated_vowels_alongside_frication(self):
        source, executable, destination = (self.folder / name for name in ("input.wav", "renderer", "fit"))
        executable.touch()
        sf.write(source, tone(), RATE, subtype="FLOAT")
        count = (len(tone()) + HOP - 1) // HOP + 1
        out = StringIO()
        with patch.object(ExampleRenderer, "follow", autospec=True,
                          return_value=gestures(count)) as follow, redirect_stdout(out):
            trace.main(["fit", str(source), str(destination), "--renderer", str(executable),
                        "--initial", "stream", "--timing", "responsive", "--iterations", "0",
                        "--frication", "--aspirated-vowels"])
        self.assertEqual(follow.call_args.kwargs,
                         {"timing": "responsive", "frication": True, "aspirated_vowels": True, "quiet_notes": False})
        info = json.loads(out.getvalue())
        self.assertIs(info["aspirated_vowels"], True)
        self.assertIs(info["frication"], True)
        self.assertEqual(info, json.loads((destination / "metrics.json").read_text()))

    def test_aspirated_vowels_requires_a_boolean_and_stream_initialization(self):
        source, executable, destination = (self.folder / name for name in ("input.wav", "renderer", "fit"))
        with self.assertRaisesRegex(ValueError, "aspirated_vowels must be a boolean"):
            trace.fit(source, destination, executable, initial="stream", aspirated_vowels="on")
        for initial in ("observer", "geometry"):
            with self.subTest(initial=initial), redirect_stderr(StringIO()) as errors:
                with self.assertRaises(SystemExit) as rejected:
                    trace.main(["fit", str(source), str(destination), "--renderer", str(executable),
                                "--initial", initial, "--aspirated-vowels"])
                self.assertEqual(rejected.exception.code, 2)
                self.assertIn("--aspirated-vowels requires --initial stream", errors.getvalue())
        self.assertFalse(destination.exists())

    @patch("trace_voice.Renderer", ExampleRenderer)
    def test_editable_motion_is_sufficient_for_sample_exact_replay(self):
        source, model, executable = [self.folder / name for name in ("source.wav", "observer", "renderer")]
        sf.write(source, tone(), RATE, subtype="FLOAT")
        model.touch()
        executable.touch()
        for count in (0, 2):
            directory = self.folder / str(count)
            info = trace.fit(source, directory, executable, model, profile="af_heart", iterations=count)
            self.assertEqual(info, json.loads((directory / "metrics.json").read_text()))
            self.assertEqual(info["initialization"], "observer")
            self.assertIn("model", info["sha256"])
            self.assertNotIn("quiet_notes_fit", info)
            if count:
                self.assertLess(info["selected_error_db"], info["initial_error_db"])
                self.assertEqual(len(info["iteration_errors_db"]), count)
            else:
                self.assertIsNone(info["selected_error_db"])
            path = directory / "motion.tsv"
            _, frames, profile = read_motion(path)
            self.assertEqual((frames, profile), (len(tone()), "af_heart"))
            with self.assertRaises(ValueError):
                trace.fit(source, directory, executable, model)
        motion = self.folder / "standalone.tsv"
        path.rename(motion)
        source.unlink()
        model.unlink()
        destination = self.folder / "render.wav"
        trace.render(motion, destination, executable)
        np.testing.assert_array_equal(sf.read(destination)[0], sf.read(directory / "physical.wav")[0])
        self.assertEqual(trace.digest(destination), info["sha256"]["physical.wav"])
        self.assertNotIn(b"PEAK", destination.read_bytes()[:80])
        with self.assertRaises(ValueError):
            trace.render(motion, destination, executable)


@patch("trace_voice.Renderer", ExampleRenderer)
class PitchShapeTests(unittest.TestCase):
    def setUp(self):
        folder = TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.folder = Path(folder.name)
        self.motion = self.folder / "source.tsv"
        self.curve = self.folder / "curve.tsv"
        self.renderer = self.folder / "voice_mirror"
        self.renderer.touch()
        self.samples = 5801
        self.profile = "af_nicole"

    def source(self, *, medial=False, pitch=222.):
        rows = gestures((self.samples + RESPONSE + HOP - 1) // HOP)
        rows[:, 25] = pitch
        if medial:
            rows = np.column_stack((rows, np.full(len(rows), .95), np.full(len(rows), 1.05)))
        self.motion.write_bytes(encode_motion(rows, self.samples, self.profile))
        return read_motion(self.motion)[0]

    def run_shape(self, destination, *options):
        stream = StringIO()
        with redirect_stdout(stream):
            trace.main(["shape", str(self.motion), str(destination), "--renderer", str(self.renderer), *options])
        return json.loads(stream.getvalue())

    def test_pitch_and_curve_match_legacy_render_in_both_motion_formats(self):
        self.curve.write_text("seconds\tsemitones\tgain_db\tpressure_ratio\n0\t-2\t-4\t.7\n.2\t3\t-2\t.9\n")
        for version in (1, 2):
            with self.subTest(version=version):
                original = self.source(medial=version == 2)
                destination = self.folder / f"shape-{version}"
                options = ("--transpose", "5", "--curve", str(self.curve))
                data = self.run_shape(destination, *options)
                output = destination / "motion.tsv"
                rows, samples, profile = read_motion(output)
                self.assertTrue(output.read_bytes().startswith(f"# voice-motion-v{version}\t".encode()))
                self.assertEqual((samples, profile), (self.samples, self.profile))
                self.assertEqual(data, json.loads((destination / "metrics.json").read_text()))
                self.assertEqual(data["output_profile"], profile)
                self.assertEqual(data["transpose_semitones"], 5.)
                self.assertNotIn("pitch_retarget", data)
                self.assertEqual(data["sha256"]["source_motion"], trace.digest(self.motion))
                self.assertEqual(data["sha256"]["source_curve"], trace.digest(self.curve))
                self.assertEqual(data["sha256"]["motion.tsv"], trace.digest(output))
                wanted = trace.perform(original, 5., trace.curve_values(self.curve, len(rows), samples))
                np.testing.assert_array_equal(rows, wanted)
                direct, replay = (self.folder / f"{name}-{version}.wav" for name in ("direct", "replay"))
                trace.render(self.motion, direct, self.renderer, transpose=5., curve=self.curve)
                trace.render(output, replay, self.renderer)
                self.assertEqual(direct.read_bytes(), replay.read_bytes())
                self.assertEqual(replay.read_bytes(), (destination / "physical.wav").read_bytes())
                self.assertEqual(data["sha256"]["physical.wav"], trace.digest(replay))

    def test_dynamics_only_can_publish_without_pitch_retargeting(self):
        original = self.source()
        self.curve.write_text("seconds\tgain_db\tpressure_ratio\n0\t-6\t.8\n")
        output = self.folder / "dynamics"
        info = self.run_shape(output, "--curve", str(self.curve))
        rows, _, _ = read_motion(output / "motion.tsv")
        np.testing.assert_array_equal(rows[:, 25], original[:, 25])
        np.testing.assert_allclose(rows[:, 23], .8 * original[:, 23])
        np.testing.assert_allclose(rows[:, 31:33], 10 ** (-6 / 20) * original[:, 31:33])
        self.assertEqual(info["curve_fields"], ["gain_db", "pressure_ratio"])
        self.assertNotIn("pitch_retarget", info)

    def test_retarget_uses_authored_dynamics_and_precedes_reflex_and_nasal(self):
        original = self.source()
        self.curve.write_text("seconds\tsemitones\tgain_db\tpressure_ratio\n0\t1\t-6\t.8\n")
        changes = trace.curve_values(self.curve, len(original), self.samples)
        order = []

        def retarget(renderer, anchor, shifted):
            order.append("retarget")
            self.assertEqual(renderer.profile, self.profile)
            np.testing.assert_array_equal(anchor, trace.perform(original, 0., {
                "gain_db": changes["gain_db"], "pressure_ratio": changes["pressure_ratio"],
            }))
            np.testing.assert_array_equal(shifted, trace.perform(original, 4., changes))
            medial = np.tile(np.array([.94, 1.08], dtype=np.float32), (len(shifted), 1))
            return np.column_stack((shifted, medial)), {"status": "assisted"}

        def vibrato(renderer, rows, start, end, cents, **motor):
            from voice_vibrato import PitchGesture

            order.append("vibrato")
            self.assertEqual(rows.shape[1], 41)
            rows = rows.copy()
            rows[7, 25] += 2.
            return PitchGesture(rows, renderer.render(rows), (7, 7), rows.copy())

        def support(renderer, original, rows, wave, *args, **kwargs):
            order.append("support")
            self.assertEqual(kwargs["strength"], .76)
            self.assertEqual(kwargs["rate"], 5.4)
            self.assertAlmostEqual(rows[7, 25] - original[7, 25], 2.)
            rows = rows.copy()
            rows[7, 23] += 5.
            return rows, renderer.render(rows), {"status": "applied"}

        def nasal(renderer, rows, phoneme, onset):
            order.append("terminal_nasal")
            self.assertAlmostEqual(rows[7, 25], float(trace.perform(original, 4., changes)[7, 25]) + 2.)
            return rows, renderer.render(rows), (8, 8)

        destination = self.folder / "combined"
        with (patch("voice_pitch_edit.retarget_pitch", side_effect=retarget),
              patch("voice_vibrato.pitch_gesture", side_effect=vibrato),
              patch("voice_vibrato_support.support_vibrato", side_effect=support),
              patch("voice_nasal.terminal_nasal", side_effect=nasal)):
            report = self.run_shape(destination, "--terminal-nasal", "n", ".15", "--retarget",
                                    "--vibrato", ".03", ".16", "20", "--curve", str(self.curve), "--transpose", "4",
                                    "--vibrato-support", ".76")
        self.assertEqual(order, ["retarget", "vibrato", "support", "terminal_nasal"])
        self.assertEqual(report["vibrato"][0]["support"], {"status": "applied"})
        self.assertEqual(report["pitch_retarget"], {"status": "assisted"})
        edited, _, body = read_motion(destination / "motion.tsv")
        self.assertEqual((edited.shape[1], body), (41, self.profile))

    def test_invalid_or_inactive_edit_leaves_the_destination_unpublished(self):
        self.source()
        destination = self.folder / "missing-parent" / "shape"
        for options in ((), ("--transpose", "0"), ("--transpose", "25"), ("--transpose", "nan"), ("--retarget",),
                        ("--vibrato-support", ".5", "--transpose", "4")):
            with self.subTest(options=options), redirect_stderr(StringIO()), self.assertRaises(SystemExit):
                self.run_shape(destination, *options)
            self.assertFalse(destination.parent.exists())
        for text, extra in (
            ("seconds\tsemitones\n0\t-5\n", ("--transpose", "5")),
            ("seconds\tsemitones\n0\t20\n", ("--transpose", "5")),
            ("seconds\tgain_db\n0\t-8\n", ("--retarget",)),
            ("seconds\tpressure_ratio\n0\tinf\n", ()),
        ):
            self.curve.write_text(text)
            with self.subTest(text=text, extra=extra), redirect_stderr(StringIO()), self.assertRaises(SystemExit):
                self.run_shape(destination, "--curve", str(self.curve), *extra)
            self.assertFalse(destination.parent.exists())
        self.source(pitch=1800.)
        with self.assertRaisesRegex(ValueError, "pitch_hz"):
            trace.shape(self.motion, destination, self.renderer, transpose=12.)
        destination.parent.mkdir()
        destination.symlink_to(self.folder / "absent")
        with self.assertRaisesRegex(ValueError, "already exists"):
            trace.shape(self.motion, destination, self.renderer, transpose=-3.)
        self.assertTrue(destination.is_symlink())

    def test_changed_curve_is_rejected_before_publication(self):
        self.source()
        self.curve.write_text("seconds\tgain_db\n0\t-1\n")
        destination = self.folder / "shape"
        render = ExampleRenderer.render

        def change_curve(renderer, rows):
            self.curve.write_text("seconds\tgain_db\n0\t-2\n")
            return render(renderer, rows)

        with patch.object(ExampleRenderer, "render", change_curve), self.assertRaisesRegex(RuntimeError, "source curve changed"):
            trace.shape(self.motion, destination, self.renderer, curve=self.curve)
        self.assertFalse(destination.exists())


@patch("trace_voice.Renderer", ExampleRenderer)
class HoldRefinementTests(unittest.TestCase):
    def setUp(self):
        folder = TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.folder = Path(folder.name)
        self.source = self.folder / "voice.wav"
        self.renderer = self.folder / "renderer"
        sf.write(self.source, tone(), RATE, subtype="FLOAT")
        self.renderer.touch()

    def fit(self, directory, **kwargs):
        return trace.fit(self.source, directory, self.renderer, initial="stream", profile="af_heart", **kwargs)

    def previous(self, *, pitch_track="standard"):
        directory = self.folder / "previous"
        self.fit(directory, iterations=int(pitch_track == "singing"), pitch_track=pitch_track)
        return directory

    def replay(self, new, info):
        output = self.folder / "replayed.wav"
        trace.render(new / "motion.tsv", output, self.renderer)
        self.assertEqual(output.read_bytes(), (new / "physical.wav").read_bytes())
        self.assertEqual(trace.digest(output), info["sha256"]["physical.wav"])
        self.assertEqual(info, json.loads((new / "metrics.json").read_text()))

    def test_fit_holds_are_opt_in_and_no_hold_preserves_the_take(self):
        ordinary, refined = [self.folder / name for name in ("ordinary", "refined")]

        def no_holds(renderer, reference, controls, wave, pitch_track):
            return controls, wave, []

        with patch("trace_voice.refine_take", side_effect=no_holds) as refine:
            before = self.fit(ordinary, iterations=0)
            refine.assert_not_called()
            out = StringIO()
            with redirect_stdout(out):
                trace.main(["fit", str(self.source), str(refined), "--renderer", str(self.renderer),
                            "--initial", "stream", "--profile", "af_heart", "--iterations", "0", "--refine-holds"])
            self.assertEqual(refine.call_args.args[-1], "standard")
        after = json.loads(out.getvalue())
        self.assertEqual(after.pop("hold_refinement"), {"pitch_track": "standard", "before_error_db": None, "holds": []})
        self.assertEqual(before, after)
        for name in ("motion.tsv", "reference.wav", "start.wav", "physical.wav"):
            self.assertEqual((ordinary / name).read_bytes(), (refined / name).read_bytes())
        with patch("trace_voice.refine_take", side_effect=no_holds) as refine:
            self.fit(self.folder / "singing", iterations=0, pitch_track="singing", refine_holds=True)
            self.assertEqual(refine.call_args.args[-1], "singing")

    def test_dynamic_fit_reports_costs_for_the_final_refined_take(self):
        model = self.folder / "observer.model"
        model.touch()
        rows = ExampleRenderer(self.renderer, None, len(tone())).capture(tone(), model, 1.)
        summary = {"pitch_error_cents": 4., "level_error_db": .25}

        for initial in ("stream", "geometry", "observer"):
            destination = self.folder / initial
            command = ["fit", str(self.source), str(destination), "--renderer", str(self.renderer),
                       "--initial", initial, "--iterations", "1", "--pitch-track", "dynamic",
                       "--balance-joins", "--refine-release"]
            if initial == "observer":
                command.extend(("--model", str(model)))
            if initial == "stream":
                command.append("--quiet-notes")
            with (
                self.subTest(initial=initial),
                patch("trace_voice.Inversion") as inversion,
                patch("voice_geometry.initialize", return_value=rows),
                patch.object(ExampleRenderer, "follow", autospec=True, return_value=rows) as follow,
                patch("voice_sustain.refine_holds") as refine,
                redirect_stdout(StringIO()) as output,
            ):
                renderer = ExampleRenderer(self.renderer, None, len(tone()))
                start = renderer.render(rows)
                altered = rows.copy()
                altered[:, 31] *= .75
                finished = renderer.render(altered)
                solve = inversion.return_value
                solve.initial.wave = start
                solve.solve.return_value = SimpleNamespace(controls=rows, wave=start, error=1.), [3., 2., 1.]
                solve.performance.return_value.error = .5
                solve.quiet_summary.return_value = summary
                refine.return_value = altered, finished, [{"accepted": True}]

                trace.main(command)

                self.assertEqual(inversion.call_args.kwargs, {"pitch_track": "dynamic"})
                self.assertEqual(refine.call_args.kwargs,
                                 {"pitch_track": "dynamic", "balance_joins": True, "refine_release": True})
                self.assertIs(solve.quiet_summary.call_args.args[0], altered)
                self.assertIs(solve.quiet_summary.call_args.args[1], finished)
                solve.quiet_summary.assert_called_once()
                info = json.loads(output.getvalue())
                self.assertEqual(info, json.loads((destination / "metrics.json").read_text()))
                self.assertEqual(info["pitch_track"], "dynamic")
                self.assertEqual(info["quiet_notes_fit"], summary)
                self.assertEqual(info["selected_error_db"], .5)
                self.assertEqual(info["hold_refinement"]["before_error_db"], 1.)
                if initial == "stream":
                    self.assertTrue(follow.call_args.kwargs["quiet_notes"])
                    self.assertTrue(info["quiet_notes"])
                else:
                    self.assertNotIn("quiet_notes", info)

    def test_dynamic_hold_only_fit_is_inherited_by_sustain(self):
        previous = self.folder / "held"
        finished = self.folder / "sustained"

        def no_holds(renderer, reference, controls, wave, *, pitch_track, **options):
            self.assertEqual(pitch_track, "dynamic")
            return controls, wave, []

        with (
            patch("trace_voice.Inversion") as inversion,
            patch("voice_sustain.refine_holds", side_effect=no_holds) as refine,
            redirect_stdout(StringIO()),
        ):
            trace.main(["fit", str(self.source), str(previous), "--renderer", str(self.renderer),
                        "--initial", "stream", "--pitch-track", "dynamic", "--iterations", "0", "--refine-holds"])
            trace.main(["sustain", str(previous), str(finished), "--renderer", str(self.renderer),
                        "--balance-joins"])
        inversion.assert_not_called()
        self.assertEqual([call.kwargs for call in refine.call_args_list],
                         [{"pitch_track": "dynamic"}, {"pitch_track": "dynamic", "balance_joins": True}])
        for directory in (previous, finished):
            info = json.loads((directory / "metrics.json").read_text())
            self.assertEqual(info["pitch_track"], "dynamic")
            self.assertEqual(info["hold_refinement"]["pitch_track"], "dynamic")
            self.assertEqual(info["iterations"], 0)
            self.assertNotIn("quiet_notes_fit", info)

    def test_balance_joins_requests_refinement_during_fit_and_on_a_saved_take(self):
        previous = self.folder / "joined"
        finished = self.folder / "again"

        def measure(renderer, reference, controls, wave, pitch_track, *, balance_joins):
            self.assertTrue(balance_joins)
            self.assertEqual(pitch_track, "singing")
            return controls, wave, []

        with patch("trace_voice.refine_take", side_effect=measure) as refine, redirect_stdout(StringIO()):
            trace.main(["fit", str(self.source), str(previous), "--renderer", str(self.renderer),
                        "--initial", "stream", "--pitch-track", "singing", "--iterations", "0", "--balance-joins"])
            trace.main(["sustain", str(previous), str(finished), "--renderer", str(self.renderer), "--balance-joins"])
        self.assertEqual(refine.call_count, 2)
        for path in (previous, finished):
            info = json.loads((path / "metrics.json").read_text())
            self.assertTrue(info["hold_refinement"]["balance_joins"])
            self.assertEqual(info["hold_refinement"]["holds"], [])
        for flag in (1, "false", None):
            with self.subTest(value=flag), self.assertRaisesRegex(ValueError, "balance_joins"):
                self.fit(self.folder / "invalid", balance_joins=flag)

    def test_release_alone_or_with_join_balance_runs_one_hold_pass(self):
        first = self.folder / "tail"
        again = self.folder / "combined"
        with patch("trace_voice.refine_take") as refine, redirect_stdout(StringIO()):
            refine.side_effect = lambda engine, x, p, wave, pitch, **kwargs: (p, wave, [])
            trace.main(["fit", str(self.source), str(first), "--renderer", str(self.renderer),
                        "--initial", "stream", "--iterations", "0", "--refine-release"])
            trace.main(["sustain", str(first), str(again), "--renderer", str(self.renderer),
                        "--refine-release", "--balance-joins"])
        self.assertEqual([c.kwargs for c in refine.call_args_list],
                         [{"refine_release": True}, {"balance_joins": True, "refine_release": True}])
        for path in (first, again):
            info = json.loads((path / "metrics.json").read_text())["hold_refinement"]
            self.assertTrue(info["refine_release"])
            self.assertEqual(info.get("balance_joins", False), path == again)
        with self.assertRaisesRegex(ValueError, "refine_release"):
            self.fit(self.folder / "invalid", refine_release=1)

    def test_fit_measures_the_actual_published_refinement(self):
        destination = self.folder / "result"
        original = self.fit(self.folder / "ordinary", iterations=1)

        def accepted(renderer, reference, controls, wave, pitch_track):
            medial = np.ones((len(controls), 2), dtype=np.float32)
            altered = np.column_stack((controls, medial))
            altered[:, 31] *= .65
            return altered, renderer.render(altered), [{"accepted": True}]

        with patch("trace_voice.refine_take", side_effect=accepted):
            info = self.fit(destination, iterations=1, refine_holds=True)
        self.assertEqual(info["iteration_errors_db"], original["iteration_errors_db"])
        self.assertEqual(info["hold_refinement"]["before_error_db"], original["selected_error_db"])
        controls, samples, body = read_motion(destination / "motion.tsv")
        self.assertEqual(controls.shape[1], 41)
        renderer = ExampleRenderer(self.renderer, body, samples)
        reference, _ = sf.read(destination / "reference.wav", dtype="float32")
        solver = inverse.Inversion(renderer, reference, renderer.follow(reference, 2, timing="standard"))
        wave, _ = sf.read(destination / "physical.wav", dtype="float32")
        self.assertAlmostEqual(info["selected_error_db"], solver.performance(controls, wave).error, places=6)
        self.assertNotAlmostEqual(info["selected_error_db"], original["selected_error_db"], places=4)
        self.replay(destination, info)

    def test_sustain_needs_only_three_artifacts_and_reuses_the_prior_pitch_track(self):
        previous = self.previous(pitch_track="singing")
        destination = self.folder / "new"
        physical = (previous / "physical.wav").read_bytes()
        for name in ("physical.wav", "start.wav"):
            (previous / name).unlink()

        def accepted(renderer, reference, controls, wave, pitch_track):
            self.assertEqual(pitch_track, "singing")
            altered = controls.copy()
            altered[:, 31] *= .9
            return altered, renderer.render(altered), [{"accepted": True, "start_ms": 20}]

        out = StringIO()
        with patch("trace_voice.refine_take", side_effect=accepted), patch("trace_voice.Inversion") as solver:
            with redirect_stdout(out):
                trace.main(["sustain", str(previous), str(destination), "--renderer", str(self.renderer)])
            solver.assert_not_called()
        result = json.loads(out.getvalue())
        self.assertEqual(result["iterations"], 0)
        self.assertIsNone(result["selected_error_db"])
        self.assertEqual(result["pitch_track"], "singing")
        self.assertEqual(result["output_profile"], "af_heart")
        self.assertEqual(result["hold_refinement"]["previous_metrics_sha256"], trace.digest(previous / "metrics.json"))
        self.assertTrue(result["hold_refinement"]["previous_physical_wav_matches"])
        self.assertEqual((destination / "start.wav").read_bytes(), physical)
        self.assertEqual((destination / "reference.wav").read_bytes(), (previous / "reference.wav").read_bytes())
        self.assertNotEqual((destination / "physical.wav").read_bytes(), physical)
        self.replay(destination, result)

    def test_sustain_overrides_pitch_track_and_records_a_mismatching_old_render(self):
        previous = self.previous(pitch_track="singing")
        report = previous / "metrics.json"
        metadata = json.loads(report.read_text())
        metadata["sha256"]["physical.wav"] = "0" * 64
        report.write_text(json.dumps(metadata))
        destination = self.folder / "new"

        def no_holds(renderer, reference, controls, wave, pitch_track):
            self.assertEqual(pitch_track, "standard")
            return controls, wave, []

        with patch("trace_voice.refine_take", side_effect=no_holds):
            result = trace.sustain(previous, destination, self.renderer, pitch_track="standard")
        self.assertFalse(result["hold_refinement"]["previous_physical_wav_matches"])
        self.assertEqual(result["hold_refinement"]["holds"], [])
        self.assertEqual(result["sha256"]["start.wav"], result["sha256"]["physical.wav"])
        self.assertEqual(result["sha256"]["motion.tsv"], metadata["sha256"]["motion.tsv"])
        self.replay(destination, result)

    def test_sustain_rejects_bad_source_and_preserves_an_existing_destination(self):
        previous = self.previous()
        destination = self.folder / "new"
        report = previous / "metrics.json"
        with patch("trace_voice.refine_take") as refine:
            for filename in ("motion.tsv", "reference.wav"):
                path = previous / filename
                valid = path.read_bytes()
                path.write_bytes(valid + b"?")
                with self.subTest(filename=filename), self.assertRaisesRegex(ValueError, filename):
                    trace.sustain(previous, destination, self.renderer)
                path.write_bytes(valid)
            correct = report.read_bytes()
            for key, bad in (("samples", 4000), ("output_profile", "generic"), ("rate", 48000), ("sha256", [])):
                metadata = json.loads(correct)
                metadata[key] = bad
                report.write_text(json.dumps(metadata))
                with self.subTest(key=key), self.assertRaisesRegex(ValueError, "metrics.json"):
                    trace.sustain(previous, destination, self.renderer)
            report.write_bytes(correct)
            reference = previous / "reference.wav"
            sf.write(reference, tone(rate=16000), 16000, subtype="FLOAT")
            metadata = json.loads(correct)
            metadata["sha256"]["reference.wav"] = trace.digest(reference)
            report.write_text(json.dumps(metadata))
            with self.assertRaisesRegex(ValueError, "mono at 24 kHz"):
                trace.sustain(previous, destination, self.renderer)
            refine.assert_not_called()
            self.assertFalse(destination.exists())
            destination.mkdir()
            sentinel = destination / "keep"
            sentinel.touch()
            with self.assertRaisesRegex(ValueError, "already exists"):
                trace.sustain(previous, destination, self.renderer)
            self.assertEqual(list(destination.iterdir()), [sentinel])

    def test_sustain_detects_changed_inputs_and_never_publishes_a_nonmatching_wave(self):
        previous = self.previous()
        destination = self.folder / "new"

        def invalid(renderer, reference, controls, wave, pitch_track):
            return controls, .9 * wave, [{"accepted": True}]

        def changed_source(renderer, reference, controls, wave, pitch_track):
            (previous / "metrics.json").write_text("{}")
            return controls, wave, []

        def changed_renderer(renderer, reference, controls, wave, pitch_track):
            self.renderer.write_text("different binary")
            return controls, wave, []

        for implementation, error in ((invalid, "saved movements"), (changed_renderer, "renderer"),
                                      (changed_source, "previous fit changed")):
            with self.subTest(implementation=implementation), patch("trace_voice.refine_take", side_effect=implementation):
                with self.assertRaisesRegex(RuntimeError, error):
                    trace.sustain(previous, destination, self.renderer)
            self.assertFalse(destination.exists())


if __name__ == "__main__":
    unittest.main()

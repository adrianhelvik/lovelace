"""Check the motion protocol with a small deterministic stand-in renderer."""

import contextlib
import io
import json
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

import numpy as np
import soundfile as sf

from imitate_voice import (
    COLUMNS, DEFAULT_NOISE_SEED, HEADER, HOP, MOTIONS, RATE, MotionFit, SteadyVoicing,
    control_count, decode_audio, encode_controls, main, pitch_track, read_controls,
    read_timing, to_wire, validate_motor_noise,
)

SCORE = "hoʊm\t0.4\t57\n"
SAMPLES = RATE * 2 // 5
FREQUENCY = 220.0
FAKE_RENDERER = """
import array
import math
from pathlib import Path
import sys

command, *args = sys.argv[1:]
default_seed = 0xe7d538bb
seed = default_seed
motor_noise = 1.0
if command == "capture":
    voice, score, directory = args
    assert voice == "af_heart"
    assert Path(score).read_text() == {score!r}
    capture = Path(directory)
    capture.mkdir()
    (capture / "timing.txt").write_text("2400\\n7200\\n")
    frequency = 220.0
    length = 9600
else:
    assert command == "render"
    score, timing = map(Path, args[:2])
    options = iter(args[2:])
    for option in options:
        if option == "--motor-noise":
            motor_noise = float(next(options))
            assert 0 <= motor_noise <= 1
        else:
            seed = int(option)
            assert 0 < seed < 2 ** 32
    assert score.read_text() == {score!r}
    length = sum(map(int, timing.read_text().split()))
    rows = [[float(value) for value in line.rstrip("\\n").split("\\t")] for line in sys.stdin]
    assert len(rows) == (length + 119) // 120 + 1
    assert all(len(row) == 24 for row in rows)
    assert all(math.isfinite(x) for row in rows for x in row)
    frequency = rows[len(rows) // 2][0]

harmonic = 0.0 if seed == default_seed else .008 * (1 + seed % 11)
harmonic += .03 * (motor_noise - 1.0)
wave = array.array("f", (
    .2 * math.sin(2 * math.pi * frequency * i / 24000)
    + harmonic * math.sin(4 * math.pi * frequency * i / 24000)
    for i in range(length)
))
if sys.byteorder != "little":
    wave.byteswap()
if command == "capture":
    (capture / "reference.f32le").write_bytes(wave.tobytes())
else:
    sys.stdout.buffer.write(wave.tobytes())
"""


def tone(second=0.0):
    phase = 2 * np.pi * FREQUENCY * np.arange(SAMPLES) / RATE
    return 0.18 * (np.sin(phase) + second * np.sin(2 * phase) + .15 * np.sin(3 * phase))


def measured_frequency(wave):
    crossings = np.flatnonzero((wave[:-1] <= 0) & (wave[1:] > 0))
    return RATE / np.median(np.diff(crossings))


class ToneRenderer:
    def __init__(self):
        self.last = None

    def render(self, controls):
        self.last = controls.copy()
        samples = np.arange(SAMPLES)
        phase = np.cumsum(np.interp(samples, np.arange(len(controls)) * HOP, controls[:, 0]))
        phase *= 2 * np.pi / RATE
        shape = .18 * controls[:, 8]
        harmonic = np.interp(samples, np.arange(len(controls)) * HOP, shape)
        level = np.interp(samples, np.arange(len(controls)) * HOP, controls[:, 1])
        return .18 * (np.sin(phase) + harmonic * np.sin(2 * phase)
                      + .15 * np.sin(3 * phase)) * 10 ** (level / 20)


class ImitateVoiceTests(unittest.TestCase):
    def setUp(self):
        scratch = tempfile.TemporaryDirectory()
        self.addCleanup(scratch.cleanup)
        self.scratch = Path(scratch.name)
        self.count = control_count(SAMPLES)
        self.coordinates = np.zeros((self.count, len(COLUMNS)))
        self.coordinates[:, 0] = FREQUENCY

    def test_fit_coordinates_map_to_physical_units(self):
        self.coordinates[:, 1] = np.log(2)
        self.coordinates[:, 2] = np.log(.8)
        self.coordinates[:, 3:6] = [.2, -.3, .4]
        self.coordinates[:, 6] = np.log(.25)
        self.coordinates[:, 7] = .2
        self.coordinates[:, 8] = np.log(2)
        self.coordinates[:, 20] = -.15
        self.coordinates[:, 21:23] = np.log([.5, 4])
        self.coordinates[:, 23] = .42
        wire = to_wire(self.coordinates)
        np.testing.assert_allclose(
            wire[0],
            [
                FREQUENCY, 20 * np.log10(2), .8, .2, -.3, .4, .25, .2,
                4, *([1] * 11), -15, -20 * np.log10(2), 20 * np.log10(4), .42,
            ],
        )

    def test_old_takes_replay_with_parallel_folds(self):
        path = self.scratch / "gestures.tsv"
        header = HEADER.rsplit("\t", 1)[0]
        wire = to_wire(self.coordinates)
        path.write_bytes((header + "\n").encode() + encode_controls(wire[:, :-1]))
        np.testing.assert_array_equal(read_controls(path, self.count), wire)

    def test_invalid_control_files_are_rejected(self):
        path = self.scratch / "gestures.tsv"
        raw = encode_controls(to_wire(self.coordinates))
        for label, body in (
            (b"unknown", raw),
            (HEADER.encode(), raw.split(b"\n", 1)[1]),
            (HEADER.encode(), raw.replace(b"\t", b" ")),
            (HEADER.encode(), raw.replace(b"220", b"2101", 1)),
            (HEADER.encode(), raw.replace(b"220", b"nan", 1)),
        ):
            with self.subTest(label=label, body=body[:20]):
                path.write_bytes(label + b"\n" + body)
                with self.assertRaises(ValueError):
                    read_controls(path, self.count)

    def test_timing_rejects_empty_invalid_and_excessive_durations(self):
        path = self.scratch / "timing.txt"
        for data in ("", "3600 0", "1200 -1", "1000.5 2520", "480001", "1199"):
            with self.subTest(data=data):
                path.write_text(data)
                with self.assertRaises(ValueError):
                    read_timing(path)
        path.write_text("1920\n2880\n")
        self.assertEqual(read_timing(path), 4800)
        self.assertEqual(control_count(4800), 41)
        self.assertEqual(control_count(4801), 42)

    def test_finite_difference_fit_uses_available_motion(self):
        renderer = ToneRenderer()
        experiment = MotionFit(renderer, tone(second=.55))
        with contextlib.redirect_stderr(io.StringIO()):
            _start, wave, controls, history = experiment.solve(2)
        self.assertTrue(np.isfinite(wave).all())
        self.assertLess(history[-1], history[0] * .65)
        self.assertGreater(np.median(controls[:, 8]), 1.2)
        np.testing.assert_array_equal(controls, renderer.last)

    def test_steady_voicing_only_adds_source_cost_inside_long_voiced_spans(self):
        confidence = np.zeros(240)
        confidence[10:45] = 1.0
        confidence[66:192] = 1.0
        confidence[201:234] = 1.0
        prior = SteadyVoicing(confidence)
        coarse = np.arange(0, len(confidence), 2)
        interior = (coarse > 66 + 11) & (coarse <= 191 - 9)
        source = np.isin(
            COLUMNS[2:],
            ("pressure_ratio", "adduction_delta", "tension_delta", "weight_delta", "spread_delta"),
        )
        normal = np.broadcast_to(np.eye(MOTIONS), (len(coarse), MOTIONS, MOTIONS))
        current = np.random.default_rng(97).normal(size=(len(coarse), MOTIONS))
        rhs = np.zeros_like(current)
        bands = prior.bands(normal, rhs, current)
        for gap, band in enumerate(bands):
            permitted = interior[:len(band)] & interior[gap:]
            self.assertFalse(band[~permitted].any())
            self.assertFalse(band[:, ~source].any())
        self.assertGreater(np.count_nonzero(bands[0][interior][:, source]), 0)
        self.assertFalse(rhs[~interior].any())
        self.assertFalse(rhs[:, ~source].any())
        self.assertTrue(rhs[interior][:, source].any())

    def test_steady_voicing_preserves_requested_vibrato(self):
        time = np.arange(self.count) * HOP / RATE
        self.coordinates[:, 0] *= np.exp2(.05 * np.sin(2 * np.pi * 6 * time))
        reference = ToneRenderer().render(to_wire(self.coordinates))
        model = MotionFit(ToneRenderer(), reference, steady_voicing=True)
        pitch = model.pitch.copy()
        self.assertGreater(np.ptp(pitch), 5)
        self.assertGreater(model.steady_voicing.gate.max(), .65)
        with contextlib.redirect_stderr(io.StringIO()):
            _, _, controls, _ = model.solve(1)
        np.testing.assert_array_equal(controls[:, 0], pitch)

    def test_steady_voicing_leaves_a_short_fit_identical(self):
        reference = tone(.5)[: RATE * 3 // 20]

        class ShortRenderer(ToneRenderer):
            def render(self, controls):
                return super().render(controls)[:len(reference)]

        ordinary = MotionFit(ShortRenderer(), reference)
        steady = MotionFit(ShortRenderer(), reference, steady_voicing=True)
        self.assertIsNone(ordinary.steady_voicing)
        self.assertFalse(steady.steady_voicing.gate.any())
        with contextlib.redirect_stderr(io.StringIO()):
            expected = ordinary.solve(1)
            actual = steady.solve(1)
        for old, new in zip(expected, actual):
            np.testing.assert_array_equal(old, new)

    def test_multi_seed_fit_uses_each_seed_response_before_combining_updates(self):
        class OpposedHarmonics:
            def render(self, controls, *, seed=None):
                shape = .18 * np.median(controls[:, 8])
                harmonic = shape if seed is None else .58 - shape
                level = np.interp(np.arange(SAMPLES), np.arange(len(controls)) * HOP, controls[:, 1])
                return tone(harmonic) * 10 ** (level / 20)

        renderer = OpposedHarmonics()
        fit = MotionFit(renderer, tone(.29), fit_seeds=(127,))
        with contextlib.redirect_stderr(io.StringIO()):
            _, wave, controls, history = fit.solve(2)
        self.assertLess(history[-1], history[0] * .55)
        self.assertGreater(np.median(controls[:, 8]), 1.3)
        np.testing.assert_array_equal(wave, renderer.render(controls))
        self.assertAlmostEqual(history[-1], sum(fit.selected_seed_losses) / 2)

    def test_multi_seed_fit_selects_spread_and_iteration_by_mean_loss(self):
        class Aperture:
            def render(self, controls, *, seed=None):
                opening = np.median(controls[:, -1])
                harmonic = .45 + .08 * opening if seed is None else .45 + .65 * (.86 - opening)
                return tone(harmonic)

        reference = tone(.45)
        self.assertEqual(MotionFit(Aperture(), reference).initialize_spread(), 0)
        fit = MotionFit(Aperture(), reference, fit_seeds=(127,))
        self.assertAlmostEqual(fit.initialize_spread(), .86)
        with patch.object(fit, "cost", side_effect=[1., 5., 1.2, 1.3, .9, 3.5]), \
                contextlib.redirect_stderr(io.StringIO()):
            _, wave, controls, history = fit.solve(2)
        np.testing.assert_allclose(history, [3., 1.25, 2.2])
        self.assertEqual(fit.selected_seed_losses, [1.2, 1.3])
        np.testing.assert_array_equal(wave, fit.renderer.render(controls))

    def test_initial_posture_uses_the_spectrum_and_prefers_neutral_on_a_tie(self):
        class Aperture:
            def render(self, controls):
                opening = np.median(controls[:, -1])
                return tone(second=1.0 - opening)

        for amount in [0, .5, .86]:
            fit = MotionFit(Aperture(), tone(second=1.0 - amount))
            self.assertEqual(fit.initialize_spread(), amount)
            self.assertAlmostEqual(np.median(fit.coordinates[:, -1]), amount, delta=.03)
        fit = MotionFit(ToneRenderer(), tone(.18))
        self.assertEqual(fit.initialize_spread(), 0)
        self.assertEqual(fit.initialize_spread(.73), .73)
        for invalid in (-1, 1.01, np.nan):
            with self.assertRaisesRegex(ValueError, "initial spread"):
                fit.initialize_spread(invalid)

    def test_sung_pitch_can_outrank_a_weaker_three_cycle_period(self):
        phase = 2 * np.pi * 82 * np.arange(SAMPLES) / RATE
        reference = .17 * (np.sin(3 * phase) + .17 * np.sin(6 * phase) + .15 * np.sin(phase))
        centers = np.arange(control_count(len(reference))) * HOP

        def estimate(note):
            guide = np.full(len(centers), note)
            pitch, _ = pitch_track(reference, centers, guide)
            return np.median(pitch)

        # The same acoustic evidence can describe a low voice, a weak
        # subharmonic under a sung note, or an unscored spoken passage.
        self.assertAlmostEqual(estimate(82), 82, delta=1)
        self.assertAlmostEqual(estimate(0), 82, delta=1)
        self.assertAlmostEqual(estimate(247), 246, delta=1)
        self.assertAlmostEqual(estimate(329), 82, delta=1)

    def test_written_note_cannot_create_unmeasured_pitch(self):
        centers = np.arange(control_count(SAMPLES)) * HOP
        guide = np.full(len(centers), 440.0)
        pitch, _ = pitch_track(tone(.14), centers, guide)
        self.assertAlmostEqual(np.median(pitch), FREQUENCY, delta=1)
        _, confidence = pitch_track(np.zeros(SAMPLES), centers, guide)
        self.assertFalse(confidence.any())

    def test_fit_retains_the_best_step_if_later_iterations_regress(self):
        renderer = ToneRenderer()
        fit = MotionFit(renderer, tone(second=.5))
        with patch.object(fit, "cost", side_effect=[2.5, 1.0, 1.2]), \
                contextlib.redirect_stderr(io.StringIO()):
            _, best, controls, history = fit.solve(2)
        self.assertEqual(history, [2.5, 1.0, 1.2])
        self.assertFalse(np.array_equal(controls, renderer.last))
        np.testing.assert_array_equal(best, renderer.render(controls))

    def test_renderer_audio_requires_exactly_the_expected_finite_samples(self):
        with self.assertRaisesRegex(ValueError, "exactly"):
            decode_audio(b"\0" * 8, 1, "test")
        with self.assertRaisesRegex(ValueError, "non-finite"):
            decode_audio(np.array([np.inf], dtype="<f4").tobytes(), 1, "test")

    def test_capture_and_replay_without_reference_and_with_transposition(self):
        score = self.scratch / "study.tsv"
        score.write_text(SCORE)
        renderer = self.scratch / "renderer"
        renderer.write_text(f"#!{sys.executable}\n" + FAKE_RENDERER.format(score=SCORE))
        renderer.chmod(0o755)
        take = self.scratch / "take"
        with contextlib.redirect_stdout(io.StringIO()):
            main(["fit", str(score), str(take), "--renderer", str(renderer), "--iterations", "0"])
        self.assertEqual((take / "score.tsv").read_bytes(), score.read_bytes())
        metrics = json.loads((take / "metrics.json").read_text())
        self.assertEqual(metrics["fit_scope"], "same-take")
        self.assertEqual(metrics["initial_spread"], 0.0)
        self.assertNotIn("replay_seed_checks", metrics)
        self.assertNotIn("steady_voicing", metrics)
        self.assertNotIn("motor_noise", metrics)
        first, rate = sf.read(take / "physical.wav")
        self.assertEqual(rate, RATE)
        for name in ("reference.wav", "start.wav", "physical.wav", "metrics.json"):
            (take / name).unlink()
        self.assertEqual(
            {path.name for path in take.iterdir()}, {"score.tsv", "timing.txt", "gestures.tsv"},
        )
        same = self.scratch / "replay.wav"
        up = self.scratch / "up.wav"
        explicit = self.scratch / "explicit.wav"
        with patch.dict("os.environ", {"LOVELACE_VOICE_DIR": str(self.scratch / "missing-pack")}):
            main(["render", str(take), str(same), "--renderer", str(renderer)])
            main(["render", str(take), str(up), "--renderer", str(renderer), "--transpose", "12"])
            main(["render", str(take), str(explicit), "--renderer", str(renderer), "--motor-noise=1"])
        np.testing.assert_array_equal(sf.read(same)[0], first)
        self.assertNotIn(b"PEAK", same.read_bytes()[:80])
        self.assertEqual(explicit.read_bytes(), same.read_bytes())
        self.assertAlmostEqual(measured_frequency(sf.read(up)[0]), 2 * FREQUENCY, delta=5)
        with contextlib.redirect_stderr(io.StringIO()), self.assertRaises(SystemExit):
            main(["render", str(take), str(same), "--renderer", str(renderer)])
        beyond = self.scratch / "out-of-range.wav"
        stderr = io.StringIO()
        with contextlib.redirect_stderr(stderr), self.assertRaises(SystemExit):
            main(["render", str(take), str(beyond), "--renderer", str(renderer), "--transpose", "72"])
        self.assertIn("pitch_hz", stderr.getvalue())
        self.assertFalse(beyond.exists())

    def test_seed_checks_measure_the_saved_fit_and_leave_it_unchanged(self):
        score = self.scratch / "score.tsv"
        score.write_text(SCORE)
        renderer = self.scratch / "renderer"
        renderer.write_text(f"#!{sys.executable}\n" + FAKE_RENDERER.format(score=SCORE))
        renderer.chmod(0o755)
        baseline, checked = (self.scratch / name for name in ("baseline", "checked"))
        options = ["--renderer", str(renderer), "--iterations", "1", "--initial-spread", "0"]
        seeds = ("1", "4294967295")
        with contextlib.redirect_stdout(io.StringIO()), contextlib.redirect_stderr(io.StringIO()):
            main(["fit", str(score), str(baseline), *options])
            main(["fit", str(score), str(checked), *options, "--check-seeds", *seeds])

        baseline_metrics = json.loads((baseline / "metrics.json").read_text())
        checked_metrics = json.loads((checked / "metrics.json").read_text())
        checks = checked_metrics.pop("replay_seed_checks")
        self.assertEqual([check["seed"] for check in checks], [int(seed) for seed in seeds])
        self.assertNotEqual(checks[0]["weighted_spectral_error_db"],
                            checks[1]["weighted_spectral_error_db"])
        self.assertEqual(checked_metrics, baseline_metrics)
        self.assertEqual((baseline / "gestures.tsv").read_bytes(),
                         (checked / "gestures.tsv").read_bytes())
        default = sf.read(baseline / "physical.wav")[0]
        np.testing.assert_array_equal(default, sf.read(checked / "physical.wav")[0])

        def replay(name, seed):
            destination = self.scratch / name
            main(["render", str(checked), str(destination), "--renderer", str(renderer),
                  "--seed", seed])
            return sf.read(destination)[0]

        alternate = replay("alternate.wav", seeds[0])
        np.testing.assert_array_equal(alternate, replay("repeat.wav", seeds[0]))
        np.testing.assert_array_equal(default, replay("historical.wav", str(0xe7d538bb)))
        self.assertFalse(np.array_equal(alternate, default))
        self.assertFalse(np.array_equal(alternate, replay("other.wav", seeds[1])))
        with contextlib.redirect_stderr(io.StringIO()), self.assertRaises(SystemExit):
            replay("invalid.wav", "0")
        self.assertFalse((self.scratch / "invalid.wav").exists())

    def test_cli_steady_multi_seed_fit_stores_motor_noise_and_replays_it(self):
        score = self.scratch / "score.tsv"
        score.write_text(SCORE)
        renderer = self.scratch / "renderer"
        renderer.write_text(f"#!{sys.executable}\n" + FAKE_RENDERER.format(score=SCORE))
        renderer.chmod(0o755)
        take = self.scratch / "multi-seed"
        with contextlib.redirect_stdout(io.StringIO()), contextlib.redirect_stderr(io.StringIO()):
            main(["fit", str(score), str(take), "--renderer", str(renderer), "--iterations", "1",
                  "--fit-seeds", "127", "181", "--check-seeds", "1091", "--steady-voicing",
                  "--motor-noise", "0"])
        metrics = json.loads((take / "metrics.json").read_text())
        self.assertTrue(metrics["steady_voicing"])
        self.assertEqual(metrics["motor_noise"], 0.0)
        self.assertEqual(metrics["training_loss_reduction"], "arithmetic_mean")
        losses = metrics["fit_seed_losses"]
        self.assertEqual([r["seed"] for r in losses], [DEFAULT_NOISE_SEED, 127, 181])
        selected = metrics["selected_iteration"]
        self.assertAlmostEqual(np.mean([r["weighted_spectral_error_db"] for r in losses]),
                               metrics["weighted_spectral_error_db"][selected], delta=1e-5)
        self.assertEqual([r["seed"] for r in metrics["replay_seed_checks"]], [1091])
        destination = self.scratch / "default.wav"
        main(["render", str(take), str(destination), "--renderer", str(renderer)])
        saved = sf.read(take / "physical.wav", dtype="float32")[0]
        replayed = sf.read(destination, dtype="float32")[0]
        np.testing.assert_array_equal(replayed.view(np.uint32), saved.view(np.uint32))

        def render(name, *options):
            path = self.scratch / name
            main(["render", str(take), str(path), "--renderer", str(renderer), *options])
            return sf.read(path, dtype="float32")[0]

        for name in ("metrics.json", "reference.wav", "start.wav", "physical.wav"):
            (take / name).unlink()
        np.testing.assert_array_equal(saved, render("only-gestures.wav"))
        seeded = render("seeded.wav", "--seed", "1091")
        np.testing.assert_array_equal(seeded, render("repeated.wav", "--seed", "1091", "--motor-noise=0"))
        self.assertFalse(np.array_equal(seeded, saved))
        self.assertFalse(np.array_equal(seeded, render("ordinary.wav", "--seed", "1091", "--motor-noise", "1")))

        path = take / "gestures.tsv"
        self.assertIn("# motor_noise=0.0\n", path.read_text())
        path.write_text(path.read_text().replace("motor_noise=0.0", "motor_noise=1.5"))
        invalid = self.scratch / "invalid-motor.wav"
        with contextlib.redirect_stderr(io.StringIO()) as stderr, self.assertRaises(SystemExit):
            main(["render", str(take), str(invalid), "--renderer", str(renderer)])
        self.assertIn("motor noise must be", stderr.getvalue())
        self.assertFalse(invalid.exists())

    def test_motor_noise_validation_checks_the_range_before_rounding(self):
        for value in (0.0, ".25", 1.0):
            self.assertEqual(validate_motor_noise(value), float(value))
        for value in (-.01, 1.00000001, "nan", "inf", "0_0.5", False):
            with self.subTest(value=value), self.assertRaisesRegex(ValueError, "motor noise"):
                validate_motor_noise(value)

    def test_seed_validation_rejects_duplicates_and_training_overlap(self):
        arguments = ["fit", str(self.scratch / "missing.tsv"), str(self.scratch / "take"),
                     "--renderer", str(self.scratch / "missing-renderer")]
        cases = (
            (["--fit-seeds", "127", "127"], "unique"),
            (["--check-seeds", "181", "181"], "unique"),
            (["--fit-seeds", "127", "--check-seeds", "127"], "overlap"),
            (["--fit-seeds", str(DEFAULT_NOISE_SEED)], "historical default"),
            (["--check-seeds", str(DEFAULT_NOISE_SEED)], "historical default"),
            (["--fit-seeds", "0"], "noise seed must be from"),
            (["--check-seeds", "4294967296"], "noise seed must be from"),
        )
        for options, message in cases:
            with self.subTest(options=options):
                stderr = io.StringIO()
                with contextlib.redirect_stderr(stderr), self.assertRaises(SystemExit):
                    main([*arguments, *options])
                self.assertIn(message, stderr.getvalue())


if __name__ == "__main__":
    unittest.main()

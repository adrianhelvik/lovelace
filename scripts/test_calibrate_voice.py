"""Exercise calibration with synthetic captures and stationary probe responses."""

import contextlib
import io
import re
import struct
import subprocess
import tempfile
import unittest
from dataclasses import replace
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import Mock, patch

import numpy as np

import calibrate_voice as calibration
from assess_voice import CENTERS, FRAME, PARTIALS, RATE, Evidence, Token, observe

VOWELS = "i ɪ e ɛ æ a ɑ ɒ ɔ o ʊ u ʌ ə ɜ ɚ eɪ aɪ oʊ aʊ ɔɪ".split()
NOTES = (45, 48, 51, 54, 57, 60, 63, 66, 69)
DIVISORS = np.array([10000, 10000, 10000, 10000, 5000, 100000, *([10000] * 12), 100000])


def fit_tokens(vowels=VOWELS, notes=NOTES):
    tokens = []
    for condition in ("long", "short"):
        for onset, coda in (("h", "d"), ("b", "")):
            for note in reversed(notes):
                for vowel in reversed(vowels):
                    start = len(tokens) * 4800
                    tokens.append(Token(
                        len(tokens), 0, "fit", condition, note, vowel,
                        f"{onset}{vowel}{coda}", start, start + 480, start + 4000, start + 4800,
                    ))
    return tokens


def evidence(tokens, spectral, level, cents=0):
    hz = 440 * np.exp2((np.array([token.note for token in tokens]) - 69) / 12)
    return Evidence(
        tokens,
        np.add.outer(spectral, np.arange(len(CENTERS))),
        np.add.outer(spectral, -np.arange(PARTIALS)),
        np.broadcast_to(hz[:, None] * np.exp2(np.asarray(cents) / 1200), spectral.shape),
        level,
    )


class CalibrationTests(unittest.TestCase):
    def test_groups_each_fit_cell_by_pitch_and_vowel_and_ignores_other_conditions(self):
        tokens = fit_tokens()
        tokens.insert(3, replace(tokens[3], condition="airy", ipa="di"))
        cases, groups = calibration.group_trials(SimpleNamespace(tokens=tokens))

        expected = [(index, note) for index in range(len(VOWELS)) for note in NOTES]
        np.testing.assert_array_equal(cases, expected)
        np.testing.assert_array_equal(np.sort(groups.ravel()), [i for i in range(len(tokens)) if i != 3])
        for (index, note), group in zip(cases, groups, strict=True):
            vowel = VOWELS[index]
            renditions = [tokens[i] for i in group]
            with self.subTest(vowel=vowel, note=note):
                self.assertEqual(
                    {(token.vowel, token.note, token.condition, token.ipa) for token in renditions},
                    {
                        (vowel, note, condition, ipa)
                        for condition in ("short", "long")
                        for ipa in (f"b{vowel}", f"h{vowel}d")
                    },
                )

    def test_rejects_a_missing_cell_a_duplicate_carrier_and_a_held_out_token(self):
        tokens = fit_tokens()
        first = tokens[0]
        for changed, message in (
            (tokens[1:], "both durations and both carriers"),
            ([replace(first, ipa=f"b{first.vowel}"), *tokens[1:]], "incomplete carriers"),
            ([*tokens, replace(first, split="dev", condition="airy")], "fit tokens only"),
        ):
            with self.subTest(message=message), self.assertRaisesRegex(ValueError, message):
                calibration.group_trials(SimpleNamespace(tokens=changed))

    def test_rejects_mismatched_scores_before_calling_the_probe(self):
        tokens = fit_tokens(("i",), (57,))
        values = np.full((len(tokens), 5), -35.)
        reference = evidence(tokens, values, values)
        baseline = replace(reference, tokens=[*tokens[1:], tokens[0]])
        with patch.object(calibration, "Probe") as probe:
            with self.assertRaisesRegex(ValueError, "scores differ"):
                calibration.calibrate(reference, baseline, Path("voice_lab"), (0., 14., .13), 1)
        probe.assert_not_called()

    def test_reference_energy_floor_uses_only_the_paired_conditions(self):
        tokens = fit_tokens(("i",), (57,))
        excluded = [
            replace(tokens[0], take=len(tokens) + i, condition=condition, ipa="di")
            for i, condition in enumerate(("neutral", "airy", "curbing", "overdrive", "edge"))
        ]
        level = np.repeat([-60.] * len(tokens) + [-20.] * len(excluded), 5).reshape(-1, 5)
        reference = evidence([*tokens, *excluded], np.full_like(level, -35.), level)
        with patch.multiple(calibration, VOWELS=["i"], NOTES=(57,)):
            _, groups = calibration.group_trials(reference)
        np.testing.assert_array_equal(calibration.reliable_frames(reference, groups), np.ones((1, 20)))

    def test_masks_quiet_and_detuned_frames_and_weights_only_usable_cases(self):
        tokens = fit_tokens(("i",), (57,))[:3]
        spectral = np.array([
            [-60, -40, 30, 50, 70],
            [-29, -28, -27, -26, -25],
            [-43, -42, -41, -40, -39],
        ])
        level = np.array([[-32, -32, -32, -32, -44], [-24] * 5, [-28] * 5], dtype=float)
        cents = [[64, -64, 66, -66, 0], [0] * 5, [1200] * 5]
        reference = evidence(tokens, spectral, level, cents)
        groups = np.array([[1], [0], [2]])

        reliable = calibration.reliable_frames(reference, groups)
        np.testing.assert_array_equal(
            reliable, [[True] * 5, [True, True, False, False, False], [False] * 5],
        )
        raw = calibration.features(reference, groups, reliable)
        spectral_medians = [-27, -50, -41]
        np.testing.assert_array_equal(raw[:, :-1], np.column_stack([
            np.add.outer(spectral_medians, np.arange(len(CENTERS))),
            np.add.outer(spectral_medians, -np.arange(7)),
        ]))
        np.testing.assert_array_equal(raw[:, -1], [-24, -32, -28])
        weights = calibration.frame_weights(raw, reliable)
        np.testing.assert_allclose(weights[:, -1], .84 * np.array([1., .4 / .65, 0.]))
        np.testing.assert_array_equal(weights[-1], 0.)
        centered = calibration.center(raw, weights[:, -1])
        np.testing.assert_array_equal(centered[:, :-1], raw[:, :-1])
        self.assertAlmostEqual(centered[0, -1] - centered[1, -1], 8.)
        self.assertAlmostEqual(centered[:, -1] @ weights[:, -1], 0.)
        raw[-1, -1] = -100.
        np.testing.assert_allclose(calibration.center(raw, weights[:, -1])[:2], centered[:2])
        with self.assertRaisesRegex(ValueError, "too little pitched reference audio"):
            calibration.frame_weights(raw, np.zeros_like(reliable))

    def test_probe_uses_the_binary_channel_order_and_measures_each_window(self):
        cases = np.array([[0, 57], [20, 69]])
        controls = np.arange(38).reshape(2, 19) / 64
        settings = (-1.46, 16.4, .13)
        phase = 2 * np.pi * 220 / RATE * np.arange(FRAME)
        wave = np.array([.2 * np.sin(phase), .1 * np.sin(phase) + .04 * np.sin(2 * phase)], dtype="<f4")
        probe = calibration.Probe(Path("/voice-lab"), cases)
        with patch.object(calibration.subprocess, "run") as run:
            run.return_value = subprocess.CompletedProcess([], 0, stdout=wave.tobytes())
            observed, on_pitch = probe(controls, settings)

        binary = struct.pack("<42f", 0, 57, *controls[0], 20, 69, *controls[1])
        run.assert_called_once_with(["/voice-lab", "--probe", "-1.46", "16.4", "0.13"],
                                    input=binary, stdout=subprocess.PIPE, check=True, timeout=300)
        bands, harmonics, _, level = observe(wave.astype(float), np.array([220., 440.]))
        np.testing.assert_allclose(observed, np.column_stack([bands, harmonics[:, :7], level]))
        np.testing.assert_array_equal(on_pitch, [True, False])

    def test_probe_rejects_truncated_or_nonfinite_audio(self):
        probe = calibration.Probe(Path("/voice-lab"), np.array([[3, 57]]))
        for wave in (np.zeros(FRAME - 1, dtype="<f4"), np.full(FRAME, np.nan, dtype="<f4")):
            with self.subTest(size=wave.size), patch.object(calibration.subprocess, "run") as run:
                run.return_value = subprocess.CompletedProcess([], 0, stdout=wave.tobytes())
                with self.assertRaisesRegex(ValueError, "invalid stationary audio"):
                    probe(np.zeros((1, 19)), (0., 14., .13))

    def test_differences_perturb_one_control_and_mask_off_pitch_slopes(self):
        position = np.zeros((2, 19))
        position[1, [5, 18]] = [0.01, 0.005]
        starting = position.copy()
        settings = (0.04, 13.9, .13)
        radius = .244
        response = np.diag(np.arange(1., 20.)) + np.roll(np.eye(19), 1, axis=0)
        response[0, 0] = -40.
        response[1, 1] = 40.

        def render(inputs, _instrument):
            delta = inputs - starting
            on_pitch = [delta[0, 3] <= 0., delta[1, 9] >= 0.]
            return (inputs / calibration.SCALE) @ response.T, np.array(on_pitch)

        probe = Mock(side_effect=render)
        jacobian = calibration.slopes(probe, position, settings, radius)
        self.assertEqual(probe.call_count, 38)
        for column, scale in enumerate(calibration.SCALE):
            for step, sign in enumerate((1, -1)):
                with self.subTest(column=column, sign=sign):
                    expected = starting.copy()
                    expected[:, column] += sign * radius * scale
                    if column in (5, 18):
                        expected[:, column] = np.maximum(expected[:, column], 0.)
                    inputs, instrument = probe.call_args_list[2 * column + step].args
                    np.testing.assert_array_equal(inputs, expected)
                    self.assertEqual(instrument, settings)
        expected = np.tile(np.clip(response, -22., 22.), (2, 1, 1))
        expected[0, :, 3] = 0.
        expected[1, :, 9] = 0.
        np.testing.assert_allclose(jacobian, expected, atol=1e-12)
        np.testing.assert_array_equal(position, starting)

    def test_update_matches_dense_normal_equations_with_centered_level(self):
        cases = np.array([[0, 45], [0, 57], [2, 60], [20, 69]])
        design = calibration.factors(cases)
        expected = np.zeros((4, 23))
        expected[:, 0] = 1.
        expected[:, 1] = [-1., 0., .25, 1.]
        expected[np.arange(4), [2, 2, 4, 22]] = 1.
        np.testing.assert_array_equal(design, expected)

        random = np.random.default_rng(439)
        terms = random.normal(0, .12, size=(23, 19))
        differences = random.normal(0, 8., size=(4, 3))
        jacobian = random.normal(size=(4, 3, 19))
        weights = np.array([[2., .8, .84], [.4, .5, .22], [0., 0., 0.], [1., .7, .61]])
        damping = 1.21

        observations = (design[:, None, :, None] * jacobian[:, :, None, :]).reshape(4, 3, -1)
        observations[:, -1] -= np.average(observations[:, -1], axis=0, weights=weights[:, -1])
        robust = np.sqrt(weights / np.hypot(2.45, differences))
        rows = (observations * robust[:, :, None]).reshape(12, -1)
        rhs = (robust * differences).ravel()
        damping_rows = np.kron(design, np.diag(np.sqrt(damping * calibration.DAMPING)))
        prior = calibration.penalty()
        step = np.linalg.solve(rows.T @ rows + damping_rows.T @ damping_rows + prior,
                               rows.T @ rhs - prior @ terms.ravel())
        expected = terms + .84 * np.clip(step.reshape(terms.shape), -1., 1.)

        actual = calibration.update(terms, design, differences, jacobian, weights, damping)
        np.testing.assert_allclose(actual, expected, rtol=1e-11, atol=1e-12)

    def test_fit_uses_the_recorded_baseline_and_learns_physical_control_terms(self):
        vowels = ["i", "a"]
        notes = (45, 57, 69)
        tokens = fit_tokens(vowels, notes)
        level = np.full((len(tokens), 5), -30.)
        color = np.array([-48 + (token.note - 57) / 4 for token in tokens])
        baseline = evidence(tokens, np.broadcast_to(color[:, None], level.shape), level)

        def change(vowel, note):
            return 3. + .10 * (note - 57) + (1. if vowel == "i" else -1.)

        reference = replace(baseline, bands=baseline.bands.copy())
        changes = np.array([change(token.vowel, token.note) for token in tokens])
        reference.bands[:, :, 0] += changes[:, None]

        settings = (0.10, 13.7, .13)

        def render(position, _instrument):
            observed = np.full((len(position), len(CENTERS) + 8), -24.)
            observed[:, 0] += 12. * position[:, 0] / calibration.SCALE[0]
            return observed, np.ones(len(position), dtype=bool)

        probe = Mock(side_effect=render)
        with (patch.multiple(calibration, VOWELS=vowels, NOTES=notes),
              patch.object(calibration, "Probe", return_value=probe) as builder,
              contextlib.redirect_stderr(io.StringIO())):
            terms = calibration.calibrate(reference, baseline, Path("/voice-lab"), settings, 3)
            cases, _ = calibration.group_trials(reference)
            fitted = 12. * (calibration.factors(cases) @ terms)[:, 0] / calibration.SCALE[0]

        self.assertEqual(builder.call_args.args[0], Path("/voice-lab"))
        np.testing.assert_array_equal(builder.call_args.args[1], cases)
        np.testing.assert_array_equal(probe.call_args_list[0].args[0], 0.)
        self.assertEqual(probe.call_args_list[0].args[1], (0., 14., .13))
        self.assertTrue(all(call.args[1] == settings for call in probe.call_args_list[1:]))
        targets = np.array([change(vowels[vowel], note) for vowel, note in cases])
        self.assertLess(np.mean(abs(targets - fitted)), .45 * np.mean(abs(targets)))
        np.testing.assert_array_equal(terms[:, 1:], 0.)

    def test_table_reproduces_the_rust_column_scales_and_vowel_order(self):
        expected = np.arange(-218, 219).reshape(23, 19)
        expected[0, 0], expected[1, 0] = -32768, 32767
        terms = (expected + np.where(expected % 2, -.24, .24)) / DIVISORS
        source = calibration.table(terms, "af_heart")
        self.assertTrue(source.startswith("// af_heart · generated by scripts/calibrate_voice.py\n"))
        self.assertTrue(source.endswith("\n]\n"))
        rows = re.findall(r"^    \[([^\n]+)\], // (.+)$", source, re.MULTILINE)
        self.assertEqual([label for _, label in rows], ["shared", "octave", *VOWELS])
        np.testing.assert_array_equal([[int(x) for x in row.split(",")] for row, _ in rows], expected)

    def test_table_rejects_wrong_shapes_nonfinite_values_and_integer_overflow(self):
        invalid = [np.zeros((23, 1)), np.zeros((22, 19))]
        for value in (np.nan, np.inf, -32769 / DIVISORS[5], 32768 / DIVISORS[5]):
            terms = np.zeros((23, 19))
            terms[0, 5] = value
            invalid.append(terms)
        for index, terms in enumerate(invalid):
            with self.subTest(index=index), self.assertRaisesRegex(ValueError, "profile table"):
                calibration.table(terms, "af_heart")

    def test_cli_leaves_no_output_when_quantization_fails(self):
        with tempfile.TemporaryDirectory() as scratch:
            output = Path(scratch) / "profile.rs"
            argv = ["calibrate_voice", "af_heart", "reference", "baseline", str(output),
                    "--renderer", "voice_lab"]
            with (patch("sys.argv", argv), patch.object(calibration, "measure") as measure,
                  patch.object(calibration, "calibrate", return_value=np.full((23, 19), 99.)),
                  contextlib.redirect_stderr(io.StringIO()) as stderr,
                  self.assertRaises(SystemExit)):
                calibration.main()

            self.assertEqual(measure.call_args_list[0].args, (Path("reference"), "fit"))
            self.assertEqual(measure.call_args_list[1].args, (Path("baseline"), "fit"))
            self.assertIn("profile table", stderr.getvalue())
            self.assertFalse(output.exists())


if __name__ == "__main__":
    unittest.main()

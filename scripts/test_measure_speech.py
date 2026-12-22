"""Verify speech measurements and the renderer boundary without a voice pack."""

import contextlib
import hashlib
import io
import json
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

import numpy as np

from measure_speech import (
    RATE, SCORE, Take, capture, duration_quartiles, main, measure, read_score, summarize,
)


def tone(hz=220, samples=RATE // 2):
    return (.2 * np.sin(2 * np.pi * hz * np.arange(samples) / RATE)).astype("<f4")


class SpeechMeasurementTests(unittest.TestCase):
    def test_score_preserves_the_44_study_prompts_and_reads_only_those_rows(self):
        score = SCORE.read_bytes()
        self.assertEqual(hashlib.sha256(score).hexdigest(),
                         "489d78e052b9432271e8771754ea96288bc63919f66ec165ab04359c2baaaac9")

        class StudyRows(io.StringIO):
            def readline(self):
                if self.tell() == len(self.getvalue()):
                    raise AssertionError("read attempted after the 44 study prompts")
                return super().readline()

        with patch.object(Path, "open", return_value=StudyRows(score.decode("utf-8"))):
            prompts = read_score(SCORE)
        self.assertEqual([key for key, _ in prompts], [f"story-{i}" for i in range(44)])
        self.assertIn("həvbɪn", prompts[4][1])
        self.assertIn("pˈitɚɹ", prompts[42][1])

    def test_measures_voiced_pitch_in_midi_and_duration_in_seconds(self):
        wave = np.concatenate([tone(), np.zeros(RATE // 4)])
        take = measure(wave)
        self.assertEqual(take.seconds, .75)
        self.assertAlmostEqual(np.median(take.midi), 57., delta=.01)
        self.assertLess(take.midi.size, 125)
        with self.assertRaisesRegex(ValueError, "no voiced frames"):
            measure(np.zeros(RATE))

    def test_sentence_summary_and_pooled_pitch_use_their_own_units(self):
        takes = [Take(1., np.full(4, 52.)), Take(.5, np.array([60.])), Take(.2, np.array([64.]))]
        results = summarize(takes)
        self.assertEqual(results["median_sentence_seconds"], .5)
        self.assertEqual(results["median_sentence_midi"], 60.)
        self.assertEqual(results["median_sentence_mean_midi"], 60.)
        self.assertEqual(results["median_sentence_sd_semitones"], 0.)
        self.assertEqual(results["pooled_midi_percentiles"][50], 52.)

    def test_duration_ratios_pair_each_sentence_with_itself(self):
        midi = np.array([57.])
        baseline = [Take(seconds, midi) for seconds in (.5, .6, 8.)]
        actor = [Take(seconds, midi) for seconds in (1., 1.8, 4.)]
        self.assertEqual(duration_quartiles(actor, baseline), {"q1": 1.25, "median": 2., "q3": 2.5})

    def test_capture_sends_single_untimed_score_and_checks_its_clock(self):
        wave = tone()

        def invoke(renderer, arguments):
            mode, voice, score, output = arguments
            self.assertEqual((renderer, mode, voice), (Path("/renderer"), "capture", "physical"))
            self.assertEqual(score.read_text(encoding="utf-8"), "ðə bˈeɪ?\n")
            self.assertFalse(output.exists())
            output.mkdir()
            wave.tofile(output / "reference.f32le")
            (output / "timing.txt").write_text(str(samples), encoding="utf-8")

        with patch("measure_speech.invoke", side_effect=invoke):
            samples = len(wave)
            np.testing.assert_array_equal(capture(Path("/renderer"), "physical", "ðə bˈeɪ?"), wave)
            samples += 1
            with self.assertRaisesRegex(ValueError, "must contain exactly"):
                capture(Path("/renderer"), "physical", "ðə bˈeɪ?")

    def test_cli_compares_one_actor_to_the_baseline_with_the_same_prompts(self):
        baseline = tone()
        actor = tone(300, RATE)

        def recorded(_renderer, voice, _ipa):
            return baseline if voice == "physical" else actor

        with tempfile.TemporaryDirectory() as directory:
            renderer = Path(directory) / "voice_imitation"
            renderer.write_bytes(b"fake renderer")
            with (patch("measure_speech.capture", side_effect=recorded) as capture_mock,
                  contextlib.redirect_stdout(io.StringIO()) as stdout,
                  contextlib.redirect_stderr(io.StringIO())):
                main(["--renderer", str(renderer), "--voice", "af_heart"])

        calls = [call.args[1:] for call in capture_mock.call_args_list]
        prompts = read_score(SCORE)
        expected = [(voice, ipa) for voice in ("physical", "af_heart") for _, ipa in prompts]
        self.assertEqual(calls, expected)
        report = json.loads(stdout.getvalue())
        self.assertEqual(report["renderer_sha256"], hashlib.sha256(b"fake renderer").hexdigest())
        self.assertEqual(report["prompts"], 44)
        self.assertEqual(list(report["voices"]), ["physical", "af_heart"])
        self.assertEqual(report["voices"]["af_heart"]["paired_duration_ratio"]["median"], 2.)


if __name__ == "__main__":
    unittest.main()

"""Check the controlled-voice comparison with small, known signals."""

import contextlib
import csv
import io
import json
import tempfile
import unittest
from dataclasses import asdict, replace
from pathlib import Path
from unittest.mock import patch

import numpy as np

from assess_voice import RATE, Token, coverage, errors, interval, main, measure, recording, report


def tone(hz=220.0, second=0.25, length=RATE // 5):
    phase = 2 * np.pi * hz * np.arange(length) / RATE
    return 0.2 * (np.sin(phase) + second * np.sin(2 * phase) + 0.10 * np.sin(3 * phase))


class AssessVoiceTests(unittest.TestCase):
    def setUp(self):
        scratch = tempfile.TemporaryDirectory()
        self.addCleanup(scratch.cleanup)
        self.scratch = Path(scratch.name)
        self.vowel = tone()

    def capture(self, sounds, **labels):
        folder = Path(tempfile.mkdtemp(dir=self.scratch))
        tokens = []
        start = 0
        for i, sound in enumerate(sounds):
            end = start + len(sound)
            tokens.append(
                Token(i, 0, "dev", "neutral", 57, "i", "li", start, start + 240, end - 320, end)
            )
            start = end
        if labels:
            tokens[-1] = replace(tokens[-1], **labels)
        self.index(folder, tokens)
        np.concatenate(sounds).astype("<f4").tofile(folder / "mono.f32le")
        return folder, tokens

    def index(self, folder, tokens):
        with (folder / "tokens.tsv").open("w", encoding="utf-8", newline="") as stream:
            writer = csv.DictWriter(stream, list(Token.__annotations__), delimiter="\t")
            writer.writeheader()
            writer.writerows(map(asdict, tokens))

    def read(self, *sounds, **labels):
        folder, _ = self.capture(sounds, **labels)
        return measure(folder, "dev")

    def test_rejects_timing_labels_and_notes_outside_the_pitch_tracker(self):
        for change in (
            {"split": "unknown"},
            {"take": -1},
            {"note": 35},
            {"note": 81},
            {"start": 1},
            {"nucleus": len(self.vowel)},
            {"coda": 2000},
        ):
            with self.subTest(change=change):
                folder, _ = self.capture([self.vowel], **change)
                with self.assertRaises(ValueError):
                    recording(folder)

    def test_rejects_an_unknown_index_and_truncated_pcm(self):
        folder, _ = self.capture([self.vowel])
        path = folder / "mono.f32le"
        path.write_bytes(path.read_bytes()[:-4])
        with self.assertRaisesRegex(ValueError, "audio"):
            recording(folder)
        (folder / "tokens.tsv").write_text("take\tnote\n0\t57\n", encoding="utf-8")
        with self.assertRaisesRegex(ValueError, "index"):
            recording(folder)

    def test_takes_have_consecutive_rows_and_belong_to_one_split(self):
        folder, tokens = self.capture([self.vowel] * 3)
        first, second, third = tokens
        self.index(folder, [first, replace(second, take=0, row=1), replace(third, take=7)])
        valid, _ = recording(folder)
        self.assertEqual([(token.take, token.row) for token in valid], [(0, 0), (0, 1), (7, 0)])
        for incompatible in (
            [first, replace(second, take=0, row=1, split="fit"), third],
            [first, replace(second, take=0, row=2), third],
            [first, replace(second, take=0, row=0), third],
            [first, second, replace(third, take=0, row=1)],
            [replace(first, row=1), second, third],
        ):
            with self.subTest(tokens=incompatible):
                self.index(folder, incompatible)
                with self.assertRaises(ValueError):
                    recording(folder)

    def test_measure_reads_only_the_requested_split(self):
        folder, _ = self.capture([self.vowel, np.full_like(self.vowel, np.nan)], split="test")
        self.assertEqual(len(measure(folder, "dev").tokens), 1)
        with self.assertRaisesRegex(ValueError, "non-finite"):
            measure(folder, "test")
        with self.assertRaisesRegex(ValueError, "no fit takes"):
            measure(folder, "fit")

    def test_pitch_is_independent_of_the_requested_note_and_silence_costs_error(self):
        reference = self.read(self.vowel)
        wrong = self.read(tone(440))
        silent = self.read(np.zeros_like(self.vowel))
        self.assertEqual(coverage(reference), 100)
        self.assertEqual(coverage(wrong), 0)
        self.assertEqual(coverage(silent), 0)
        np.testing.assert_allclose(wrong.pitch, 440, atol=1)
        np.testing.assert_array_equal(silent.pitch, 0)
        for candidate in (wrong, silent):
            self.assertGreater(errors(reference, candidate)[0, 1], 1)

    def test_low_and_high_admitted_pitches_can_be_observed(self):
        for note in (36, 80):
            with self.subTest(note=note):
                hz = 440 * 2 ** ((note - 69) / 12)
                self.assertEqual(coverage(self.read(tone(hz), note=note)), 100)

    def test_score_identity_uses_context_while_timing_follows_each_singer(self):
        reference = self.read(self.vowel)
        longer = self.read(tone(length=RATE // 4))
        self.assertLess(float(errors(reference, longer).max()), 0.05)
        for changed in ({"ipa": "fi"}, {"note": 56}, {"condition": "airy"}, {"vowel": "e"}):
            with self.subTest(changed=changed):
                candidate = self.read(self.vowel, **changed)
                with self.assertRaisesRegex(ValueError, "scores differ"):
                    errors(reference, candidate)

    def test_global_gain_is_ignored_but_relative_level_counts(self):
        reference = self.read(self.vowel, self.vowel)
        quieter = self.read(0.25 * self.vowel, 0.25 * self.vowel)
        uneven = self.read(0.25 * self.vowel, 0.5 * self.vowel)
        np.testing.assert_allclose(errors(reference, quieter), 0, atol=1e-6)
        difference = errors(reference, uneven)
        np.testing.assert_allclose(difference[:, :2], 0, atol=1e-6)
        np.testing.assert_allclose(difference[:, 2], 10 * np.log10(2), atol=1e-6)

    def test_timbre_error_and_signed_changes_are_reported_by_condition(self):
        reference = self.read(self.vowel, self.vowel, condition="airy")
        brighter = self.read(self.vowel, tone(second=1.0), condition="airy")
        result = report(reference, brighter)
        self.assertGreater(result["by_condition_band_mae_db"]["airy"], 0.2)
        self.assertEqual(result["by_condition_band_mae_db"]["neutral"], 0)
        self.assertLess(report(reference, reference, brighter)["difference_vs_first_db"], 0)
        self.assertGreater(report(reference, brighter, reference)["difference_vs_first_db"], 0)

    def test_bootstrap_keeps_rows_in_their_take(self):
        changes = np.array([4.0, 0.0, -3.0])
        takes = np.array([1, 1, 9])
        # The extremes are the means of two complete draws of a single take.
        self.assertEqual(interval(changes, takes), [-3.0, 2.0])
        self.assertEqual(interval(changes, takes), interval(changes[::-1], takes[::-1]))
        self.assertEqual(interval([1.0, 3.0], [5, 5]), [2.0, 2.0])

    def test_cli_compares_dev_and_uses_the_first_candidate_as_baseline(self):
        reference, _ = self.capture([self.vowel])
        baseline, _ = self.capture([tone(second=1.0)])
        candidate, _ = self.capture([self.vowel])
        stdout = io.StringIO()
        argv = ["assess_voice", *map(str, (reference, baseline, candidate))]
        with patch("sys.argv", argv), contextlib.redirect_stdout(stdout):
            main()
        result = json.loads(stdout.getvalue())
        self.assertEqual(result["split"], "dev")
        self.assertNotIn("difference_vs_first_db", result[str(baseline)])
        self.assertLess(result[str(candidate)]["difference_vs_first_db"], 0)


if __name__ == "__main__":
    unittest.main()

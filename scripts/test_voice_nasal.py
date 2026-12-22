"""Regression checks for score-directed final nasals and saved shaping output."""

from contextlib import redirect_stderr, redirect_stdout
from io import StringIO
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest.mock import patch
import json
import unittest

import numpy as np

import trace_voice as trace
from voice_motion import HOP, MEDIAL_MAXIMUM, MEDIAL_MINIMUM, NAMES, RATE, RESPONSE, encode_motion, read_motion
from voice_nasal import terminal_nasal

PRESSURE = NAMES.index("pressure_pa")
PITCH = NAMES.index("pitch_hz")
FOLD_GAIN = NAMES.index("fold_gain_linear")
RELEASE = NAMES.index("release_bool")
VELUM = NAMES.index("velum_mm2")
ONSET = .4637


class VowelRenderer:
    """A deterministic transport double with controllable attacks and peaks."""

    def __init__(self, executable=None, profile=None, samples=round(.92 * RATE)):
        self.executable, self.profile, self.samples = executable, profile, samples
        self.pitch_ratio = 1.
        self.initial_peak = False
        self.shaped_peak = False
        self.shaped_tail = False

    def render(self, rows):
        samples = np.arange(self.samples)
        frame = np.minimum((samples + RESPONSE) // HOP, len(rows) - 1)
        phase = 2. * np.pi * np.cumsum(rows[frame, PITCH], dtype=float) * self.pitch_ratio / RATE
        gain = .1 * rows[frame, PRESSURE] / 800. * rows[frame, FOLD_GAIN]
        wave = (gain * np.sin(phase)).astype(np.float32)
        if self.initial_peak:
            wave[round(.02 * RATE)] = 1.12
        if (rows[:, VELUM] >= 92.).any():
            if self.shaped_peak:
                wave[round((ONSET + .13) * RATE)] = 1.12
            if self.shaped_tail:
                start = round((ONSET + .202) * RATE)
                wave[start:start + HOP * 8] += .12 * np.sin(phase[start:start + HOP * 8])
        return wave


def movement(renderer, *, medial=False, vowel_end=ONSET + .033):
    count = (renderer.samples + RESPONSE + HOP - 1) // HOP
    row = np.array(
        [110.] * 22 + [5., 900., .91, 225., .10, .12, .07, .09, .23, 1.2, .2,
                       17., .3, .3, .28, 18., 0.], dtype=np.float32,
    )
    if medial:
        row = np.r_[row, np.array([.75, 1.15], dtype=np.float32)]
    result = np.tile(row, (count, 1))
    time = (np.arange(count) * HOP - RESPONSE) / RATE
    result[time >= vowel_end, PRESSURE] = 0.
    result[time >= vowel_end, FOLD_GAIN] = 0.
    return result, time


class NasalGestureTests(unittest.TestCase):
    def test_off_grid_timing_bounds_layout_places_and_taper(self):
        renderer = VowelRenderer()
        for medial in (False, True):
            rows, time = movement(renderer, medial=medial)
            rows[time > ONSET + .235, :22] = 2500.
            rows[time > ONSET + .235, RELEASE] = 1.
            source = rows.copy()
            for phoneme, place in (("m", 21), ("n", 18), ("ŋ", 13)):
                with self.subTest(medial=medial, phoneme=phoneme):
                    edited, wave, (first, last) = terminal_nasal(renderer, rows, phoneme, ONSET)
                    self.assertEqual(edited.shape, rows.shape)
                    outside = (time <= ONSET - .124) | (time >= ONSET + .235)
                    np.testing.assert_array_equal(edited[outside], rows[outside])
                    np.testing.assert_array_equal(rows, source)
                    self.assertGreater(time[first], ONSET - .124)
                    self.assertLess(time[last], ONSET + .235)
                    lead = np.argmin(abs(time - (ONSET - .091)))
                    self.assertGreater(edited[lead, VELUM], rows[lead, VELUM])
                    self.assertEqual(edited[lead, place], rows[lead, place])
                    core = (time >= ONSET + .025) & (time < ONSET + .045)
                    np.testing.assert_array_equal(edited[core, :22].argmin(axis=1), place)
                    np.testing.assert_array_equal(edited[core, PITCH], 225.)
                    self.assertGreater(edited[core, PRESSURE].min(), 800.)
                    end = round((ONSET + .235) * RATE)
                    self.assertLess(float(abs(wave[end - 120:end]).max()), .002)
                    if medial:
                        self.assertTrue(np.all(edited >= MEDIAL_MINIMUM))
                        self.assertTrue(np.all(edited <= MEDIAL_MAXIMUM))

    def test_an_exact_85_ms_release_is_supported(self):
        renderer = VowelRenderer(samples=12000)
        onset = .415
        rows, _ = movement(renderer, vowel_end=onset + .01)
        edited, _, _ = terminal_nasal(renderer, rows, "n", onset)
        self.assertEqual(edited[-1, FOLD_GAIN], 0.)
        with self.assertRaisesRegex(ValueError, "85 ms"):
            terminal_nasal(renderer, rows, "n", onset + 1. / RATE)

    def test_short_following_attack_is_protected_inside_and_past_release(self):
        renderer = VowelRenderer()
        for offset in (.095, .173, .225, .290):
            with self.subTest(offset=offset):
                rows, time = movement(renderer)
                attack = (time >= ONSET + offset) & (time < ONSET + offset + .010)
                rows[attack, PRESSURE] = 875.
                rows[attack, FOLD_GAIN] = .45
                with self.assertRaisesRegex(ValueError, "later attack"):
                    terminal_nasal(renderer, rows, "m", ONSET)
        rows, time = movement(renderer)
        quiet_voiced = time >= ONSET + .033
        rows[quiet_voiced, PRESSURE] = 900.
        rows[quiet_voiced, FOLD_GAIN] = .015
        rows[(time >= ONSET + .14) & (time < ONSET + .155), FOLD_GAIN] = .7
        with self.assertRaisesRegex(ValueError, "later attack"):
            terminal_nasal(renderer, rows, "m", ONSET)

    def test_rejects_a_stale_or_wrong_octave_anchor(self):
        renderer = VowelRenderer()
        stale, _ = movement(renderer, vowel_end=ONSET - .16)
        with self.assertRaisesRegex(ValueError, "preceding vowel"):
            terminal_nasal(renderer, stale, "m", ONSET)
        renderer.pitch_ratio = 2.
        rows, _ = movement(renderer)
        with self.assertRaisesRegex(ValueError, "preceding vowel"):
            terminal_nasal(renderer, rows, "m", ONSET)

    def test_rejects_new_peaks_and_release_that_stays_loud(self):
        renderer = VowelRenderer()
        rows, _ = movement(renderer)
        renderer.initial_peak = True
        _, wave, _ = terminal_nasal(renderer, rows, "n", ONSET)
        self.assertGreater(wave[round(.02 * RATE)], 1.)
        renderer.shaped_peak = True
        with self.assertRaisesRegex(ValueError, "full-scale peak"):
            terminal_nasal(renderer, rows, "n", ONSET)
        renderer.shaped_peak = False
        renderer.shaped_tail = True
        with self.assertRaisesRegex(ValueError, "release boundary"):
            terminal_nasal(renderer, rows, "n", ONSET)

    def test_rejects_invalid_phone_and_nonfinite_onset(self):
        renderer = VowelRenderer()
        rows, _ = movement(renderer)
        for phone in ("ng", "s", "", None):
            with self.subTest(phone=phone), self.assertRaisesRegex(ValueError, "choose m, n or ŋ"):
                terminal_nasal(renderer, rows, phone, ONSET)
        for onset in (np.nan, np.inf, False, "0.3"):
            with self.subTest(onset=onset), self.assertRaisesRegex(ValueError, "finite number of seconds"):
                terminal_nasal(renderer, rows, "m", onset)


@patch("trace_voice.Renderer", VowelRenderer)
class ShapeCommandTests(unittest.TestCase):
    def setUp(self):
        directory = TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.folder = Path(directory.name)
        self.binary = self.folder / "voice_mirror"
        self.binary.touch()
        self.motion = self.folder / "source.tsv"
        self.output = self.folder / "new"

    def save_source(self, medial=False, attack=False):
        renderer = VowelRenderer(profile="af_nicole")
        rows, time = movement(renderer, medial=medial)
        if attack:
            active = (time > ONSET + .14) & (time < ONSET + .155)
            rows[active, PRESSURE] = 900.
            rows[active, FOLD_GAIN] = .7
        self.motion.write_bytes(encode_motion(rows, renderer.samples, renderer.profile))
        return renderer

    def test_cli_publishes_three_files_with_unchanged_profile_and_exact_replay(self):
        renderer = self.save_source(medial=True)
        prior = self.motion.read_bytes()
        stdout = StringIO()
        with redirect_stdout(stdout):
            trace.main(["shape", str(self.motion), str(self.output), "--renderer", str(self.binary),
                        "--terminal-nasal", "ŋ", str(ONSET)])
        self.assertEqual(set(p.name for p in self.output.iterdir()), {"motion.tsv", "physical.wav", "metrics.json"})
        self.assertEqual(self.motion.read_bytes(), prior)
        metrics = json.loads(stdout.getvalue())
        self.assertEqual(metrics, json.loads((self.output / "metrics.json").read_text()))
        self.assertEqual(metrics["sha256"]["source_motion"], trace.digest(self.motion))
        self.assertEqual(metrics["terminal_nasal"]["onset_seconds"], ONSET)
        rows, duration, profile = read_motion(self.output / "motion.tsv")
        self.assertEqual((rows.shape[1], duration, profile), (41, renderer.samples, "af_nicole"))
        replay = self.folder / "replay.wav"
        trace.main(["render", str(self.output / "motion.tsv"), str(replay), "--renderer", str(self.binary)])
        self.assertEqual(replay.read_bytes(), (self.output / "physical.wav").read_bytes())

    def test_vibrato_precedes_the_murmur_and_failed_edits_publish_nothing(self):
        self.save_source(medial=True)
        before = self.motion.read_bytes()
        args = ["shape", str(self.motion), str(self.output), "--renderer", str(self.binary),
                "--vibrato", ".075", ".39", "35", "--vibrato-variation", "0", "--vibrato-lead", "0"]

        def motion(rate, variation, seed, count):
            return np.sin(np.arange(count) * HOP * rate * 2. * np.pi / RATE).astype("<f4")

        with patch.object(VowelRenderer, "reflex", side_effect=motion, create=True) as motor:
            with redirect_stderr(StringIO()), self.assertRaises(SystemExit):
                trace.main([*args, "--terminal-nasal", "m", ".01"])
            self.assertFalse(self.output.exists())
            with redirect_stderr(StringIO()), self.assertRaises(SystemExit):
                trace.main([*args, "--vibrato-support", "nan"])
            self.assertFalse(self.output.exists())
            with redirect_stdout(StringIO()):
                trace.main([*args, "--vibrato-support", ".8", "--terminal-nasal", "m", str(ONSET)])
        self.assertEqual(motor.call_args.args[:3], (5.4, 0., 722))
        self.assertEqual(self.motion.read_bytes(), before)
        metrics = json.loads((self.output / "metrics.json").read_text())
        self.assertEqual(metrics["vibrato"][0]["lead_seconds"], 0.)
        self.assertEqual(metrics["vibrato"][0]["support"], {
            "status": "insufficient cycles", "strength": .8, "probes": 0,
        })
        self.assertEqual(metrics["terminal_nasal"]["phoneme"], "m")
        rows, _, _ = read_motion(self.output / "motion.tsv")
        self.assertGreater(np.ptp(rows[20:64, PITCH]), 3.)
        self.assertGreater(rows[98, VELUM], 90.)

    def test_each_note_records_its_motor_seed_and_no_gesture_is_an_error(self):
        self.save_source()
        with self.assertRaisesRegex(ValueError, "supply"):
            trace.shape(self.motion, self.output, self.binary)
        with self.assertRaisesRegex(ValueError, "require"):
            trace.shape(self.motion, self.output, self.binary, vibrato_rate=6.,
                        terminal_nasal=("n", ONSET))

        renderer = VowelRenderer()
        rows, _ = movement(renderer, vowel_end=.78)
        self.motion.write_bytes(encode_motion(rows, renderer.samples, None))

        def motion(rate, variation, seed, count):
            return np.zeros(count, dtype="<f4")

        with patch.object(VowelRenderer, "reflex", side_effect=motion, create=True), redirect_stdout(StringIO()):
            trace.main(["shape", str(self.motion), str(self.output), "--renderer", str(self.binary),
                        "--vibrato", ".07", ".37", "30", "--vibrato", ".37", ".70", "50",
                        "--vibrato-seed", "4294967295"])
        metrics = json.loads((self.output / "metrics.json").read_text())
        notes = metrics["vibrato"]
        self.assertEqual([n["seed"] for n in notes], [2**32 - 1, 1])
        self.assertEqual([n["depth_cents"] for n in notes], [30., 50.])
        self.assertTrue(all(n["first_changed_row"] == -1 for n in notes))
        self.assertTrue(all("support" not in n for n in notes))

    def test_rejects_without_publishing(self):
        self.save_source(attack=True)
        with self.assertRaisesRegex(ValueError, "later attack"):
            trace.shape(self.motion, self.output, self.binary, terminal_nasal=("m", ONSET))
        self.assertFalse(self.output.exists())
        original = self.motion.read_bytes()
        self.motion.write_bytes(original.replace(b"\n0\t", b"\n1\t", 1))
        with self.assertRaisesRegex(ValueError, "5 ms timestamp"):
            trace.shape(self.motion, self.output, self.binary, terminal_nasal=("m", ONSET))
        self.assertFalse(self.output.exists())
        self.motion.write_bytes(original)
        stderr = StringIO()
        with redirect_stderr(stderr), self.assertRaises(SystemExit):
            trace.main(["shape", str(self.motion), str(self.output), "--renderer", str(self.binary),
                        "--terminal-nasal", "m", "now"])
        self.assertIn("set the nasal onset in seconds", stderr.getvalue())

    def test_detects_source_changes_and_never_reuses_an_output_directory(self):
        self.save_source()

        def change_motion(*args):
            result = terminal_nasal(*args)
            self.motion.write_bytes(self.motion.read_bytes() + b"\n")
            return result

        with patch("voice_nasal.terminal_nasal", side_effect=change_motion):
            with self.assertRaisesRegex(RuntimeError, "source motion changed"):
                trace.shape(self.motion, self.output, self.binary, terminal_nasal=("n", ONSET))
        self.assertFalse(self.output.exists())
        self.output.mkdir()
        sentinel = self.output / "sentinel"
        sentinel.touch()
        with self.assertRaisesRegex(ValueError, "already exists"):
            trace.shape(self.motion, self.output, self.binary, terminal_nasal=("n", ONSET))
        self.assertEqual(list(self.output.iterdir()), [sentinel])

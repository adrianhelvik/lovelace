"""Regression checks for the scope and physical bounds of pitch retargeting."""

import json
import unittest

import numpy as np

from voice_inversion import GAINS, PITCH
from voice_motion import HOP, MEDIAL_MAXIMUM, MEDIAL_MINIMUM, NAMES, RATE, RESPONSE
from voice_pitch_edit import _keeps_vowel, _response, _surface, retarget_pitch

PRESSURE = NAMES.index("pressure_pa")
GAIN = GAINS.start


class VowelRenderer:
    """A periodic source with a stationary tract and an optional clipping fault."""

    def __init__(self, duration=2.3, *, forbid_render=False, drop_shifted=False, clip_boost=False):
        self.samples = round(duration * RATE)
        self.forbid_render = forbid_render
        self.drop_shifted = drop_shifted
        self.clip_boost = clip_boost
        self.transport_widths = []

    def render(self, rows):
        if self.forbid_render:
            raise AssertionError("unison or a brief motion should not require acoustic analysis")
        samples = np.arange(self.samples)
        frame = np.minimum((samples + RESPONSE) // HOP, len(rows) - 1)
        shifted = rows[frame, PITCH] > 230.
        phase = 2. * np.pi / RATE * np.cumsum(rows[frame, PITCH], dtype=float)
        level = .14 * (rows[frame, PRESSURE] / 900.) * rows[frame, GAIN]
        wave = (np.sin(phase) * level).astype(np.float32)
        if self.drop_shifted:
            wave[shifted] = 0.
        if self.clip_boost:
            indices = np.flatnonzero(shifted & (rows[frame, GAIN] > .86))
            if indices.size:
                wave[indices[len(indices) // 2]] = 1.05
        return wave

    def tract_response(self, geometry, frequencies):
        hz = np.broadcast_to(frequencies, (len(geometry), frequencies.shape[-1]))
        self.transport_widths.append(hz.shape[1])
        if hz.shape[1] > 64:
            raise AssertionError("native response batches must have no more than 64 points")
        gain = 16. * np.exp(-.5 * ((hz - 400.) / 74.) ** 2) + 9. * np.exp(-.5 * ((hz - 1590.) / 132.) ** 2)
        return gain, np.zeros((*hz.shape, 23))


def vowel(renderer, *, medial=False):
    frames = (renderer.samples + RESPONSE + HOP - 1) // HOP
    row = np.array([110.] * 22 + [5., 900., .91, 220., .10, .12, .01, .02, .23, 1., .2,
                                   17., 0., .3, .28, 18., 0.], dtype=np.float32)
    if medial:
        row = np.r_[row, np.array([.75, 1.15], dtype=np.float32)]
    return np.tile(row, (frames, 1))


def shifted(rows, semitones):
    result = rows.copy()
    ratio = np.exp2(semitones / 12.)
    result[:, PITCH] *= ratio
    result[:, GAIN] *= ratio ** -1.09
    return result


class PitchEditTests(unittest.TestCase):
    def test_unison_is_bit_exact_and_does_not_render(self):
        renderer = VowelRenderer(forbid_render=True)
        for medial in (False, True):
            rows = vowel(renderer, medial=medial)
            target = rows.copy()
            target[30:51, PRESSURE] *= .8
            edited, report = retarget_pitch(renderer, rows, target)
            np.testing.assert_array_equal(edited.view(np.uint32), target.view(np.uint32))
            self.assertEqual(report["status"], "unchanged")

    def test_brief_motion_keeps_the_requested_controls(self):
        renderer = VowelRenderer(.20, forbid_render=True)
        rows = vowel(renderer)
        target = shifted(rows, 7.)
        edited, report = retarget_pitch(renderer, rows, target)
        np.testing.assert_array_equal(edited, target)
        self.assertEqual(report["notes"], [])

    def test_only_the_changed_steady_piece_of_a_pitch_curve_is_assisted(self):
        renderer = VowelRenderer()
        original = vowel(renderer, medial=True)
        target = original.copy()
        target[110:375] = shifted(original[110:375], 7.)
        edited, receipt = retarget_pitch(renderer, original, target)
        json.dumps(receipt, allow_nan=False)
        self.assertEqual(receipt["status"], "assisted")
        self.assertGreater(edited[230, GAIN], target[230, GAIN])
        self.assertEqual(edited.shape, target.shape)
        np.testing.assert_array_equal(edited[:, PITCH], target[:, PITCH])
        np.testing.assert_array_equal(edited[:, PRESSURE], target[:, PRESSURE])
        np.testing.assert_array_equal(edited[:110], target[:110])
        np.testing.assert_array_equal(edited[375:], target[375:])
        self.assertEqual(original[230, PITCH], 220.)

    def test_unreliable_shift_and_a_new_full_scale_peak_leave_stock_untouched(self):
        for options in ({"drop_shifted": True}, {"clip_boost": True}):
            with self.subTest(options=options):
                renderer = VowelRenderer(**options)
                rows = vowel(renderer)
                target = shifted(rows, 7.)
                edited, report = retarget_pitch(renderer, rows, target)
                np.testing.assert_array_equal(edited, target)
                self.assertFalse(report["notes"])

    def test_range_errors_protect_voicing_and_a_dormant_field_is_receipted(self):
        renderer = VowelRenderer()
        rows = vowel(renderer)
        target = shifted(rows, 7.)
        target[220, PITCH] = 2150.
        with self.assertRaisesRegex(ValueError, "outside the 32–2100 Hz"):
            retarget_pitch(renderer, rows, target)

        rows[300:, PRESSURE] = 0.
        rows[300:, GAIN] = 0.
        target = shifted(rows, 7.)
        target[-8, PITCH] = 28.
        prepared, receipt = retarget_pitch(renderer, rows, target)
        self.assertEqual(receipt["limited_pitch_rows"], [len(rows) - 8])
        self.assertEqual(prepared[-8, PITCH], 32.)
        target[-8, PITCH] = 0.
        with self.assertRaisesRegex(ValueError, "positive pitch"):
            retarget_pitch(renderer, rows, target)

    def test_larger_than_an_octave_only_receives_level_assistance(self):
        renderer = VowelRenderer()
        rows = vowel(renderer)
        target = shifted(rows, 17.)
        edited, receipt = retarget_pitch(renderer, rows, target)
        self.assertEqual(receipt["status"], "assisted")
        self.assertTrue(all(not item["oral"] and not item["medial"] for item in receipt["notes"]))
        np.testing.assert_array_equal(edited[:, :22], target[:, :22])

    def test_response_batches_and_medial_bounds(self):
        renderer = VowelRenderer()
        rows = vowel(renderer)
        shapes = rows[:3, :23]
        hz = np.linspace(120., 8000., 97)
        gain, slopes = _response(renderer, shapes, hz)
        exact, _ = renderer.tract_response(shapes, hz[:64])
        np.testing.assert_array_equal(gain[:, :64], exact)
        self.assertEqual(slopes.shape, (3, 97, 23))
        self.assertTrue(_keeps_vowel(renderer, shapes, np.zeros(22)))
        edit = _surface(rows, slice(10, 70), 6.)
        self.assertEqual(edit.shape[1], len(NAMES) + 2)
        np.testing.assert_array_equal(edit[:10, -2:], 1.)
        np.testing.assert_array_equal(edit[70:, -2:], 1.)
        self.assertTrue(np.all(edit >= MEDIAL_MINIMUM))
        self.assertTrue(np.all(edit <= MEDIAL_MAXIMUM))


if __name__ == "__main__":
    unittest.main()

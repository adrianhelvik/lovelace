"""Regression checks for the vibrato clock, note boundaries and safety guards."""

import unittest
from unittest.mock import patch

import numpy as np

from voice_inversion import PITCH, ease
from voice_motion import HOP, RATE, RESPONSE
from voice_vibrato import pitch_gesture, vibrato

START, END = .2513, 1.0537


class NoteRenderer:
    """Transport double with deterministic acoustic pitch and motor samples."""

    def __init__(self, seconds=1.3, fault=None):
        self.samples = round(seconds * RATE)
        self.calls = []
        self.plays = 0
        self.fault = fault

    def reflex(self, rate, variation, seed, count):
        self.calls.append((rate, variation, seed, count))
        if self.fault == "bad motor":
            return np.full(count - 1, np.nan, dtype=np.float32)
        if self.fault == "pitch overflow":
            return np.full(count, 1.5, dtype=np.float32)
        return np.sin(2. * np.pi * rate * np.arange(count) * HOP / RATE + .4).astype(np.float32)

    def render(self, rows):
        self.plays += 1
        samples = np.arange(self.samples)
        control = rows[np.minimum((samples + RESPONSE) // HOP, len(rows) - 1)]
        phase = np.cumsum(control[:, PITCH], dtype=float) * (2. * np.pi / RATE)
        wave = (.1 * (control[:, 23] / 900.) * control[:, 31] * np.sin(phase)).astype(np.float32)
        if self.plays > 1:
            if self.fault == "clipping":
                wave[self.samples // 2] = 1.10
            if self.fault == "stalled":
                wave[:] = 0.
        return wave


def note(renderer, *, medial=False):
    frames = (renderer.samples + RESPONSE + HOP - 1) // HOP
    row = [110.] * 22 + [5., 900., .91, 225., .10, .12, .01, .02, .23, 1., .2,
                          17., 0., .3, .28, 18., 0.]
    if medial:
        row += [.75, 1.15]
    return np.tile(np.array(row, dtype=np.float32), (frames, 1))


class VibratoTests(unittest.TestCase):
    def test_fractional_window_and_lead_sample_the_native_motor_at_5_ms(self):
        renderer = NoteRenderer()
        rows = note(renderer, medial=True)
        controls, wave, (first, last) = vibrato(renderer, rows, START, END, 60.)
        time = np.arange(len(rows)) * HOP / RATE
        mask = (time >= START) & (time <= END)
        np.testing.assert_array_equal(controls[~mask], rows[~mask])
        np.testing.assert_array_equal(np.delete(controls, PITCH, axis=1), np.delete(rows, PITCH, axis=1))
        rate, variation, seed, count = renderer.calls[0]
        self.assertEqual((rate, variation, seed), (5.4, .18, 722))
        native_time = np.arange(count) * HOP / RATE
        motor = np.sin(2. * np.pi * rate * native_time + .4).astype(np.float32)
        ramp = ease(time[mask], START, START + .115) * (1. - ease(time[mask], END - .115, END))
        offset = 60. * np.interp(time[mask] - START + .22, native_time, motor)
        expected = (225. * np.exp2(ramp * offset / 1200.)).astype(np.float32)
        np.testing.assert_array_equal(controls[mask, PITCH], expected)
        difference = np.flatnonzero(controls[:, PITCH] != rows[:, PITCH])
        self.assertEqual((first, last), (difference[0], difference[-1]))
        self.assertEqual(wave.dtype, np.float32)
        self.assertEqual(len(wave), renderer.samples)
        self.assertEqual(renderer.plays, 2)

    def test_zero_depth_removes_oscillation_without_resetting_a_slow_bend(self):
        renderer = NoteRenderer()
        rows = note(renderer)
        time = np.arange(len(rows)) * HOP / RATE
        trend = 35. * (time - .65)
        osc = 26. * np.sin(2. * np.pi * 5.4 * time)
        rows[:, PITCH] *= np.exp2((trend + osc) / 1200.)
        result, _, _ = vibrato(renderer, rows, .16, 1.16, 0.)
        observed = 1200. * np.log2(result[:, PITCH].astype(float) / 225.)
        center = (time > .38) & (time < .92)
        self.assertLess(np.std(observed[center] - trend[center]), 3.)
        self.assertGreater(np.ptp(observed[center]), 14.)
        self.assertEqual(renderer.calls, [])

    def test_reference_motion_keeps_the_trend_and_exact_fractional_boundaries(self):
        renderer = NoteRenderer()
        rows = note(renderer)
        clock = np.arange(len(rows)) * HOP / RATE
        rows[:, PITCH] *= np.exp2((31. * clock + 29. * np.sin(32. * clock)) / 1200.)
        flat, _, _ = vibrato(renderer, rows, START, END, 0.)
        moving = pitch_gesture(renderer, rows, START, END, 51.)
        np.testing.assert_array_equal(moving.straight, flat)
        self.assertFalse(np.array_equal(moving.controls, flat))
        self.assertEqual(renderer.plays, 4)

    def test_zero_depth_on_a_flat_note_is_a_true_noop(self):
        renderer = NoteRenderer()
        rows = note(renderer)
        result, wave, changed = vibrato(renderer, rows, START, END, 0.)
        self.assertEqual(changed, (-1, -1))
        self.assertEqual(renderer.calls, [])
        self.assertEqual(renderer.plays, 1)
        self.assertEqual(len(wave), renderer.samples)
        np.testing.assert_array_equal(result.view(np.uint32), rows.view(np.uint32))

    def test_requires_one_voiced_note_and_leaves_short_unvoiced_edges_alone(self):
        renderer = NoteRenderer()
        rows = note(renderer)
        time = np.arange(len(rows)) * HOP / RATE
        leading = (time >= START) & (time <= START + .015)
        rows[leading, 23] = 0.
        result, _, changed = vibrato(renderer, rows, START, END, 35.)
        np.testing.assert_array_equal(result[leading], rows[leading])
        self.assertGreater(changed[0], np.flatnonzero(leading)[-1])

        gap = (time >= .55) & (time <= .63)
        rows[gap, 23] = 0.
        with self.assertRaisesRegex(ValueError, "unvoiced break"):
            vibrato(renderer, rows, START, END, 35.)
        unvoiced = note(renderer)
        unvoiced[:, 23] = 0.
        with self.assertRaisesRegex(ValueError, "no reliably voiced note"):
            vibrato(renderer, unvoiced, START, END, 35.)

    def test_does_not_smooth_over_an_adjacent_pitch_jump(self):
        renderer = NoteRenderer()
        rows = note(renderer)
        time = np.arange(len(rows)) * HOP / RATE
        rows[time >= .65, PITCH] = 300.
        with self.assertRaisesRegex(ValueError, "pitch change|unvoiced break"):
            vibrato(renderer, rows, START, END, 50.)

    def test_rejects_interval_and_motor_parameters_before_rendering(self):
        renderer = NoteRenderer()
        rows = note(renderer)
        for start, end in ((-.01, .8), (.8, .7), (.2, .3), (.2, 1.4), (np.nan, .7)):
            with self.subTest(start=start, end=end), self.assertRaises(ValueError):
                vibrato(renderer, rows, start, end, 50.)
        for kwargs in ({"rate": 8.3}, {"variation": -.01}, {"seed": 0}, {"seed": True},
                       {"seed": 2 ** 32}, {"seed": 2.5}, {"lead": .56}):
            with self.subTest(kwargs=kwargs), self.assertRaises(ValueError):
                vibrato(renderer, rows, START, END, 50., **kwargs)
        for cents in (True, -1., 121., np.inf):
            with self.subTest(cents=cents), self.assertRaisesRegex(ValueError, "depth"):
                vibrato(renderer, rows, START, END, cents)
        self.assertEqual(renderer.plays, 0)

    def test_rejects_invalid_motor_and_exceeding_physical_pitch(self):
        renderer = NoteRenderer(fault="bad motor")
        with self.assertRaisesRegex(RuntimeError, "invalid reflex excursion"):
            vibrato(renderer, note(renderer), START, END, 60.)
        edge = NoteRenderer(fault="pitch overflow")
        rows = note(edge)
        rows[:, PITCH] = 2070.
        with patch("voice_vibrato._voice", side_effect=lambda wave, rows, positions: (np.ones(len(positions), bool),) * 2):
            with self.assertRaisesRegex(ValueError, "physical pitch range"):
                vibrato(edge, rows, START, END, 120.)

    def test_pitch_observation_also_supports_periods_outside_the_speech_tracker(self):
        for pitch in (45., 1000.):
            with self.subTest(pitch=pitch):
                renderer = NoteRenderer()
                rows = note(renderer)
                rows[:, PITCH] = pitch
                edited, _, changed = vibrato(renderer, rows, START, END, 45.)
                self.assertGreater(changed[0], 0)
                self.assertGreater(float(edited[:, PITCH].max()), pitch)

    def test_rejects_a_new_peak_or_lost_voicing(self):
        for fault, reason in (("clipping", "full-scale peak"), ("stalled", "destabilizes")):
            with self.subTest(fault=fault):
                renderer = NoteRenderer(fault=fault)
                with self.assertRaisesRegex(ValueError, reason):
                    vibrato(renderer, note(renderer), START, END, 60.)


if __name__ == "__main__":
    unittest.main()

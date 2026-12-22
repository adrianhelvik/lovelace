"""Exercise the three-probe physical support contract without a renderer binary."""

import json
import unittest

import numpy as np

from voice_inversion import PITCH, ease
from voice_motion import HOP, MAXIMUM, RATE, RESPONSE, _poses
from voice_vibrato_support import _change, _solve, support_vibrato

START, END = .207, 1.097


class ProbeInstrument:
    """Provide measurable phase and color responses on the public render clock."""

    def __init__(self, brightness=.27):
        self.samples = 2 * RATE + 11
        self.brightness = brightness
        self.calls = []
        self.fault = None

    def render(self, rows):
        rows = _poses(rows, self.samples, 2)
        self.calls.append(rows.copy())
        n = len(self.calls)
        time = np.arange(self.samples)
        control = rows[(time + RESPONSE) // HOP].astype(float)
        phase = 2. * np.pi * np.cumsum(control[:, PITCH]) / RATE
        amplitude = .14 * (control[:, 23] / 900.) * control[:, 31] * (1. + .4 * control[:, 27])
        shape = self.brightness + .48 * control[:, 27] + .004 * (control[:, 12] - 110.)
        wave = (amplitude * (np.sin(phase) + shape * np.sin(8. * phase))).astype(np.float32)
        if self.fault == "clipping" and n == 4:
            wave[14000] = 1.1
        if self.fault == "voicing" and n == 4:
            wave[12000:20000] = 0.
        if self.fault == "nonfinite" and n == 1:
            wave[15000] = np.nan
        if self.fault == "transport" and n == 1:
            raise RuntimeError("renderer unavailable")
        return wave


def motion(renderer, medial=False):
    row = [110.] * 22 + [12., 900., .91, 225., .1, .12, .02, .035, .23, .72, .15,
                         17., .3, .12, .2, 16., 0.]
    if medial:
        row += [.97, 1.03]
    frames = (renderer.samples + RESPONSE + HOP - 1) // HOP
    return np.tile(np.array(row, dtype=np.float32), (frames, 1))


def vibrate(rows, *, start=START, end=END, depth=48., rate=5.4):
    phase = np.arange(len(rows)) * HOP / RATE
    envelope = ease(phase, start, start + .115) * (1. - ease(phase, end - .115, end))
    cents = depth * np.sin(2. * np.pi * rate * (phase - start) + .29) * envelope
    result = rows.copy()
    result[:, PITCH] *= np.exp2(cents / 1200.)
    return result


def baseline(renderer, rows):
    wave = renderer.render(rows)
    renderer.calls.clear()
    return wave


class VibratoSupportTests(unittest.TestCase):
    def test_only_selected_pitch_rows_receive_three_probes_and_preserve_wire_layout(self):
        untouched_columns = [22, 25, 26, 28, 29, *range(31, 39)]
        for medial in (False, True):
            with self.subTest(medial=medial):
                renderer = ProbeInstrument()
                original = motion(renderer, medial)
                frame_time = np.arange(len(original)) * HOP / RATE
                # A user-authored swell stays represented in the gains.
                original[:, 31] *= 1. + .35 * ease(frame_time, .24, .76)
                original[:, [22, 28, 29, 34]] = -0.
                pitch = vibrate(original)
                wave = baseline(renderer, pitch)
                edited, out, info = support_vibrato(renderer, original, pitch, wave, START, END, straight=original)
                self.assertEqual(info["status"], "applied", info)
                self.assertEqual(info["probes"], 3)
                error = info["weighted_error_db_per_semitone"]
                self.assertLess(error["after"], error["before"])
                self.assertEqual(len(renderer.calls), 4)
                self.assertEqual(edited.shape, original.shape)
                self.assertEqual(set(info["actuators"]), {"breath", "folds", "mouth"})
                json.dumps(info, allow_nan=False)
                active = pitch[:, PITCH] != original[:, PITCH]
                outside = (frame_time < START) | (frame_time > END)
                for trial in renderer.calls:
                    np.testing.assert_array_equal(pitch[:, untouched_columns].view(np.uint32),
                                                  trial[:, untouched_columns].view(np.uint32))
                    np.testing.assert_array_equal(pitch[~active | outside].view(np.uint32),
                                                  trial[~active | outside].view(np.uint32))
                self.assertTrue(np.any(edited[:, 23] != pitch[:, 23]))
                np.testing.assert_array_equal(renderer.render(edited), out)

    def test_repeated_subtle_support_is_deterministic_and_does_not_affect_adjacent_note(self):
        renderer = ProbeInstrument()
        original = motion(renderer)
        pitch = vibrate(original, depth=13.)
        wave = baseline(renderer, pitch)
        first, y, info = support_vibrato(renderer, original, pitch, wave, START, END, straight=original, strength=.4)
        self.assertEqual(info["status"], "applied", info)
        again, repeated, same = support_vibrato(renderer, original, pitch, wave, START, END,
                                                straight=original, strength=.4)
        np.testing.assert_array_equal(again, first)
        np.testing.assert_array_equal(repeated, y)
        self.assertEqual(same, info)

        next_pitch = vibrate(first, start=1.11, end=1.90, depth=16.)
        final, _, second = support_vibrato(renderer, first, next_pitch, baseline(renderer, next_pitch),
                                           1.11, 1.90, straight=first, strength=.5)
        self.assertEqual(second["status"], "applied", second)
        before_next = np.arange(len(final)) * HOP / RATE < 1.11
        np.testing.assert_array_equal(final[before_next], first[before_next])
        np.testing.assert_array_equal(final[:, PITCH], next_pitch[:, PITCH])

    def test_each_instrument_measures_its_own_coloration(self):
        results = []
        for brightness in (.19, .36):
            renderer = ProbeInstrument(brightness)
            original = motion(renderer)
            pitch = vibrate(original)
            _, _, report = support_vibrato(renderer, original, pitch, baseline(renderer, pitch), START, END,
                                           straight=original)
            self.assertEqual(report["status"], "applied", report)
            results.append(report["actuators"])
        self.assertNotEqual(*results)

    def test_silence_short_span_disabled_and_ill_conditioned_phase_abstain_without_probes(self):
        renderer = ProbeInstrument()
        original = motion(renderer)
        pitch = vibrate(original)
        sound = baseline(renderer, pitch)
        constant = original.copy()
        active = (np.arange(len(original)) * HOP / RATE >= START) & (np.arange(len(original)) * HOP / RATE <= END)
        constant[active, PITCH] *= 1.02
        for rows, wave, end, strength, expected in (
            (pitch, sound, END, 0., "disabled"),
            (original, sound, END, 1., "no pitch change"),
            (pitch, np.zeros_like(sound), END, 1., "silence"),
            (pitch, sound, START + .24, 1., "insufficient cycles"),
            (constant, sound, END, 1., "ill-conditioned phase"),
        ):
            with self.subTest(expected=expected):
                actual, audio, report = support_vibrato(renderer, original, rows, wave, START, end,
                                                         straight=original, strength=strength)
                self.assertEqual(report["status"], expected)
                self.assertEqual(report["probes"], 0)
                np.testing.assert_array_equal(actual, rows)
                np.testing.assert_array_equal(audio, wave)
        self.assertFalse(renderer.calls)

    def test_straightening_an_existing_gesture_never_drives_the_support_actuators(self):
        renderer = ProbeInstrument()
        flat = motion(renderer)
        original = vibrate(flat)
        wave = baseline(renderer, flat)
        rows, sound, info = support_vibrato(renderer, original, flat, wave, START, END, straight=flat)
        self.assertEqual(info, {"status": "straight note", "strength": 1., "probes": 0})
        np.testing.assert_array_equal(rows, flat)
        np.testing.assert_array_equal(sound, wave)
        self.assertFalse(renderer.calls)

    def test_candidate_instability_keeps_the_exact_pitch_only_take(self):
        for fault in ("clipping", "voicing"):
            with self.subTest(fault=fault):
                renderer = ProbeInstrument()
                original = motion(renderer)
                pitch = vibrate(original)
                wave = baseline(renderer, pitch)
                renderer.fault = fault
                rows, audio, info = support_vibrato(renderer, original, pitch, wave, START, END, straight=original)
                self.assertEqual(info["status"], "stability fallback", info)
                self.assertEqual(info["probes"], 3)
                np.testing.assert_array_equal(rows.view(np.uint32), pitch.view(np.uint32))
                np.testing.assert_array_equal(audio.view(np.uint32), wave.view(np.uint32))

    def test_broken_renderer_is_not_mistaken_for_a_difficult_note(self):
        for fault, error in (("nonfinite", ValueError), ("transport", RuntimeError)):
            renderer = ProbeInstrument()
            original = motion(renderer)
            pitch = vibrate(original)
            wave = baseline(renderer, pitch)
            renderer.fault = fault
            with self.subTest(fault=fault), self.assertRaises(error):
                support_vibrato(renderer, original, pitch, wave, START, END, straight=original)

    def test_rank_deficient_slopes_remain_bounded_and_native_limits_apply_to_every_trial(self):
        repeated = np.tile(np.array([[.53 - .21j], [1.1 + .20j]]), (1, 3))
        weights = _solve(repeated, np.array([9. - 3j, 6. + 2j]))
        self.assertTrue(np.isfinite(weights).all())
        self.assertTrue(np.all(abs(weights) <= 1. + 1.e-12))
        rows = motion(ProbeInstrument())
        rows[:, :22] = MAXIMUM[:22]
        rows[:, 23] = MAXIMUM[23]
        selected = np.array([14, 15])
        command = np.array([[2.1, 1.], [-1.2, -.8]])
        for factors in (*np.eye(3, dtype=complex), weights):
            changed = _change(rows, selected, command, factors)
            self.assertTrue(np.all(changed <= MAXIMUM))
            np.testing.assert_array_equal(changed[:14], rows[:14])
        mouth = _change(rows, selected, command, np.array([0., 0., 1.], dtype=complex))
        self.assertLess(mouth[14, 4], MAXIMUM[4])

    def test_invalid_attachments_and_nonfinite_values_are_rejected_before_the_renderer(self):
        renderer = ProbeInstrument()
        original = motion(renderer)
        pitch = vibrate(original)
        wave = baseline(renderer, pitch)
        for start, end, settings in ((np.nan, END, {}), (START, START, {}), (START, .15, {}),
                                     (START, 2.1, {}), (START, END, {"rate": np.inf}),
                                     (START, END, {"strength": True}), (START, END, {"strength": 1.1})):
            with self.subTest(start=start, end=end, settings=settings), self.assertRaises(ValueError):
                support_vibrato(renderer, original, pitch, wave, start, end, straight=original, **settings)
        corrupt = pitch.copy()
        corrupt[60, 31] += .1
        incompatible = motion(renderer, medial=True)
        nonfinite = wave.copy()
        nonfinite[0] = np.nan
        for rows, audio, flat in ((corrupt, wave, original), (pitch, nonfinite, original),
                                  (pitch, wave[:-1], original), (pitch, wave, incompatible)):
            with self.assertRaises(ValueError):
                support_vibrato(renderer, original, rows, audio, START, END, straight=flat)
        self.assertFalse(renderer.calls)


if __name__ == "__main__":
    unittest.main()

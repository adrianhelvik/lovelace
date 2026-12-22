"""Check that a fitted curve changes existing excitation and survives replay."""

import contextlib
import io
import json
import tempfile
import unittest
from dataclasses import replace
from pathlib import Path

import numpy as np
import soundfile as sf

from fit_voice import Audio, RATE, apply_curve, fit_curve, main, read_curve


def oscillator(frequency, time, phase=0):
    return np.sin(2 * np.pi * frequency * time + phase)


def tone_amplitude(samples, frequency, start, stop):
    span = slice(round(start * RATE), round(stop * RATE))
    time = np.arange(len(samples))[span] / RATE
    window = np.hanning(len(time))
    phase = np.exp(-2j * np.pi * frequency * time)
    return 2 * np.abs((window * phase) @ samples[span]) / window.sum()


def performance(rate, guide=False, frames=None):
    if frames is None:
        frames = rate
    time = np.arange(frames) / rate
    level = np.where(time < 0.5, 0.17, 0.045) if guide else 0.09
    low = 0.10 * oscillator(500, time, phase=0.4 if guide else 0)
    high = level * oscillator(2500, time, phase=0.7 if guide else 0)
    return (low + high) * ((0.10 < time) & (time < 0.90))


class FitVoiceTests(unittest.TestCase):
    def setUp(self):
        scratch = tempfile.TemporaryDirectory()
        self.addCleanup(scratch.cleanup)
        self.scratch = Path(scratch.name)

    def wav(self, name, samples, rate=RATE):
        path = self.scratch / f"{name}.wav"
        sf.write(path, samples, rate, subtype="FLOAT")
        return str(path)

    def path(self, name):
        return str(self.scratch / name)

    def test_fits_opposite_tone_balances_in_each_half(self):
        source = performance(RATE)
        guide = performance(RATE, guide=True)
        audio = Audio(source[:, None], RATE)
        curve = fit_curve(Audio(guide[:, None], RATE), audio)
        matched = apply_curve(curve, audio)[:, 0]

        def balance(samples, start, stop):
            high = tone_amplitude(samples, 2500, start, stop)
            low = tone_amplitude(samples, 500, start, stop)
            return 20 * np.log10(high / low)

        for start, stop in ((0.20, 0.40), (0.60, 0.80)):
            with self.subTest(start=start):
                goal = balance(guide, start, stop)
                original_error = abs(balance(source, start, stop) - goal)
                matched_error = abs(balance(matched, start, stop) - goal)
                self.assertLess(matched_error, original_error / 2)

    def test_guide_excitation_and_phase_do_not_enter_output(self):
        time = np.arange(RATE) / RATE
        source = 0.10 * oscillator(500, time)
        guide = 0.20 * oscillator(3450, time)
        audio = Audio(source[:, None], RATE)
        curve = fit_curve(Audio(guide[:, None], RATE), audio)
        matched = apply_curve(curve, audio)[:, 0]
        quiet = tone_amplitude(matched, 3450, 0.25, 0.75)
        present = tone_amplitude(matched, 500, 0.25, 0.75)
        self.assertGreater(present, 0.001)
        self.assertLess(quiet, present / 1_000)

        silent = Audio(np.zeros_like(audio.samples), RATE)
        curve = fit_curve(Audio(guide[:, None], RATE), silent)
        np.testing.assert_array_equal(apply_curve(curve, silent), silent.samples)

    def test_replay_preserves_length_polarity_sample_rate_and_rests(self):
        for rate in (44_100, 48_000):
            with self.subTest(rate=rate):
                guide = self.wav("guide", performance(RATE, guide=True))
                source = performance(rate, frames=rate - 1)
                stereo = np.column_stack((source, -source))
                synthetic = self.wav("synthetic", stereo, rate)
                curve = self.path(f"curve-{rate}.json")
                matched = self.path(f"matched-{rate}.wav")
                replay = self.path(f"replay-{rate}.wav")
                bypass = self.path(f"bypass-{rate}.wav")
                main(["fit", guide, synthetic, "--save", curve, "--output", matched])
                Path(guide).unlink()
                main(["apply", curve, synthetic, "--output", replay])
                main(["apply", curve, synthetic, "--output", bypass, "--amount", "0"])

                self.assertEqual(Path(matched).read_bytes(), Path(replay).read_bytes())
                output, output_rate = sf.read(replay, dtype="float32")
                self.assertEqual(output_rate, rate)
                self.assertEqual(output.shape, stereo.shape)
                self.assertGreater(np.max(np.abs(output[:, 0] - stereo[:, 0])), 0.02)
                np.testing.assert_array_equal(output[:, 0], -output[:, 1])
                np.testing.assert_array_equal(output[: rate // 10], 0)
                np.testing.assert_array_equal(output[round(0.90 * rate) :], 0)
                np.testing.assert_array_equal(
                    sf.read(bypass, dtype="float32")[0], stereo.astype("float32")
                )

    def test_constant_curve_keeps_waveform_and_limits_peak(self):
        source = 0.7 * oscillator(500, np.arange(RATE) / RATE)
        audio = Audio(source[:, None], RATE)
        curve = fit_curve(audio, audio)
        boost = replace(curve, gains=np.full_like(curve.gains, 12))
        output = apply_curve(boost, audio)[:, 0]
        scale = 10 ** (-1 / 20) / np.max(np.abs(source))
        np.testing.assert_allclose(output, scale * source, atol=1e-7)

    def test_rejects_duration_mismatch_and_silent_reference(self):
        source = performance(RATE)
        audio = Audio(source[:, None], RATE)
        with self.assertRaisesRegex(ValueError, "durations differ"):
            fit_curve(Audio(source[:-1, None], RATE), audio)
        with self.assertRaisesRegex(ValueError, "reference WAV is silent"):
            fit_curve(Audio(np.zeros_like(audio.samples), RATE), audio)
        curve = fit_curve(audio, audio)
        with self.assertRaisesRegex(ValueError, "duration differs"):
            apply_curve(curve, Audio(source[:-10, None], RATE))
        with self.assertRaisesRegex(ValueError, "Amount"):
            apply_curve(curve, audio, float("nan"))

    def test_validates_saved_curve_dimensions_and_bounds(self):
        source = Audio(performance(RATE)[:, None], RATE)
        target = Audio(performance(RATE, guide=True)[:, None], RATE)
        curve = fit_curve(target, source)
        path = self.scratch / "curve.json"
        path.write_text(curve.to_json(), encoding="utf-8")
        loaded = read_curve(path)
        np.testing.assert_array_equal(loaded.gains, curve.gains)
        for field, value in (
            ("time_shift_s", 0.01),
            ("gains_db", [[0]]),
            ("frequencies_hz", [float("inf")] * 50),
            ("times_s", [0, 0]),
        ):
            with self.subTest(field=field):
                payload = json.loads(curve.to_json())
                payload[field] = value
                path.write_text(json.dumps(payload), encoding="utf-8")
                with self.assertRaisesRegex(ValueError, "invalid"):
                    read_curve(path)

    def test_existing_outputs_are_kept(self):
        guide = self.wav("guide", performance(RATE, guide=True))
        synthetic = self.wav("synthetic", performance(RATE))
        before = Path(guide).read_bytes()
        output = self.path("matched.wav")
        with contextlib.redirect_stderr(io.StringIO()) as stderr:
            with self.assertRaises(SystemExit):
                main(["fit", guide, synthetic, "--output", output, "--save", guide])
        self.assertIn("already exists", stderr.getvalue())
        self.assertEqual(Path(guide).read_bytes(), before)
        self.assertFalse(Path(output).exists())


if __name__ == "__main__":
    unittest.main()

"""Exercise soft-note recovery with deterministic in-memory signals."""

import unittest

import numpy as np
from scipy.signal import butter, sosfiltfilt

import voice_quiet as tracker
from voice_geometry import oral_postures
from voice_inversion import GAINS, PRESSURE, Inversion, analyze, coordinates, level, physical, singing_melody
from voice_motion import HOP, NAMES, RATE, TAIL
from voice_quiet import QuietNotes, fitting_reference, recover
from voice_sustain import intervals


TIME = np.arange(2 * RATE) / RATE
CLOCK = np.arange(len(TIME) // HOP + 1) * HOP / RATE
SOFT_CORE = (CLOCK >= 1.15) & (CLOCK <= 1.60)


def envelope(start, end, fade=.045):
    rise = np.clip((TIME - start) / fade, 0., 1.)
    fall = np.clip((end - TIME) / fade, 0., 1.)
    return rise * fall


def voice(frequency, harmonics, vibrato):
    pitch = frequency + vibrato * np.sin(2. * np.pi * 5. * TIME)
    phase = (2. * np.pi / RATE) * np.cumsum(pitch)
    return sum(gain * np.sin(partial * phase) for partial, gain in enumerate(harmonics, 1))


def speech_then_note(amplitude):
    speech = .32 * envelope(.04, .75) * voice(156., (1., .5, .36, .22), 15.)
    note = amplitude * envelope(.95, 1.80) * voice(385., (1., .43, .12), 8.)
    return speech + note


class SpectralWitnessTests(unittest.TestCase):
    def observe(self, tones, minimum_db=-88.):
        time = np.arange(len(tracker._LINE_WINDOW)) / tracker.RATE
        frame = sum(amount * np.sin(2. * np.pi * frequency * time) for frequency, amount in tones)
        hz, direct, half = tracker._spectral_offsets(frame, minimum_db)
        return hz, direct <= 1.5, half <= 1.5

    def test_interleaved_partial_identifies_half_of_dominant_line(self):
        hz, direct, half = self.observe([(380., .13), (570., .018), (760., .010)])
        self.assertAlmostEqual(hz, 380., delta=1.)
        self.assertTrue(direct)
        self.assertTrue(half)

    def test_direct_harmonics_do_not_claim_missing_lower_octave(self):
        hz, direct, half = self.observe([(630., .13), (1_260., .014), (1_890., .012)])
        self.assertAlmostEqual(hz, 630., delta=1.)
        self.assertTrue(direct)
        self.assertFalse(half)

    def test_detuned_overtone_cannot_confirm_a_stationary_line(self):
        hz, direct, _ = self.observe([(372., .01), (751., .002)])
        self.assertAlmostEqual(hz, 372., delta=1.)
        self.assertFalse(direct)

    def test_single_narrow_line_is_not_a_harmonic_witness(self):
        _, direct, half = self.observe([(550., .12)])
        self.assertFalse(direct)
        self.assertFalse(half)

    def test_very_weak_lines_cannot_witness_a_note_in_loud_noise(self):
        tones = [(520., .001), (1_040., .0001)]
        self.assertTrue(self.observe(tones)[1])
        self.assertEqual(self.observe(tones, minimum_db=-42.), (0., False, False))

    def test_divisor_remains_stable_across_missing_partial_and_stops_at_gap(self):
        hz = np.r_[np.linspace(382., 402., 60), np.zeros(6), np.full(45, 634.)]
        direct = hz > 0.
        half = (hz > 0.) & (hz < 500.)
        half[22:40] = False
        pitch, supported = tracker._witnessed_pitch(hz, direct, half)
        np.testing.assert_array_equal(pitch[:60], hz[:60] / 2.)
        np.testing.assert_array_equal(pitch[66:], hz[66:])
        self.assertTrue(supported[:60].all())
        self.assertFalse(supported[60:66].any())
        self.assertTrue(supported[66:].all())

    def test_inconsistent_divisors_leave_a_ridge_undecided(self):
        hz = np.full(50, 408.)
        half = np.arange(50) < 20
        _, supported = tracker._witnessed_pitch(hz, np.ones(50, dtype=bool), half)
        self.assertFalse(supported.any())


class QuietContinuityTests(unittest.TestCase):
    def test_silence_does_not_create_a_recovery_mask(self):
        wave = np.zeros(tracker.RATE)
        clock = np.arange(0., 1., .005)
        _, voice, recovered = tracker.recover(wave, clock)
        self.assertFalse(np.any(voice))
        self.assertFalse(recovered.any())

    def test_periods_persist_in_a_quiet_note_but_not_narrow_noise(self):
        size = tracker.RATE * 2
        hz = 293.
        time = np.arange(size) / tracker.RATE
        clock = time[::120]
        pitch = np.full(len(clock), hz)
        selected = (clock >= .2) & (clock < 1.8)
        singer = .002 * np.sin(2. * np.pi * hz * time)
        noise = np.random.default_rng(414).standard_normal(size)
        band = butter(3, (265., 321.), btype="bandpass", fs=tracker.RATE, output="sos")
        filtered = .002 * sosfiltfilt(band, noise)
        self.assertFalse(tracker._unsteady_claims(singer, clock, pitch, selected).any())
        np.testing.assert_array_equal(tracker._unsteady_claims(filtered, clock, pitch, selected), selected)


class QuietNoteTests(unittest.TestCase):
    def assert_equivalent(self, wave, clock=CLOCK):
        expected_pitch, expected_voicing = singing_melody(wave, clock)
        pitch, voicing, mask = recover(wave, clock)
        self.assertEqual(mask.dtype, np.dtype(bool))
        np.testing.assert_array_equal(mask, np.zeros(len(clock), dtype=bool))
        np.testing.assert_array_equal(pitch, expected_pitch)
        np.testing.assert_array_equal(voicing, expected_voicing)
        return pitch, voicing

    def assert_recovers_upper_note(self, wave, baseline):
        pitch, voicing, mask = recover(wave, CLOCK)
        self.assertEqual(mask.dtype, np.dtype(bool))
        self.assertTrue(np.all(mask[SOFT_CORE]))
        self.assertFalse(np.any(mask[CLOCK < .82]))
        np.testing.assert_allclose(pitch[SOFT_CORE], 385., atol=10.)
        np.testing.assert_array_equal(voicing[mask], 1.)
        np.testing.assert_array_equal(pitch[~mask], baseline[0][~mask])
        np.testing.assert_array_equal(voicing[~mask], baseline[1][~mask])

    def test_faint_high_note_remains_resolved_through_low_noise(self):
        upper = .00013 * voice(699., (1., .23, .1), 3.)
        low = .00013 * voice(89., (1., .01), 7.)
        wave = speech_then_note(0.) + envelope(.95, 1.8) * (upper + low)
        pitch, voiced, recovered = recover(wave.astype(np.float32), CLOCK)
        self.assertTrue(recovered[SOFT_CORE].all())
        np.testing.assert_allclose(pitch[SOFT_CORE], 699., atol=4.)
        np.testing.assert_array_equal(voiced[SOFT_CORE], 1.)

    def test_subthreshold_line_without_overtones_remains_unvoiced(self):
        lone = .00016 * envelope(.95, 1.8) * voice(515., (1.,), 3.)
        _, voiced, recovered = recover(speech_then_note(0.) + lone, CLOCK)
        self.assertFalse(recovered[SOFT_CORE].any())
        self.assertTrue((voiced[SOFT_CORE] < .55).all())

    def test_recovery_ends_with_the_audio_even_when_the_capture_has_a_tail(self):
        clock = np.arange(len(TIME) // HOP + TAIL) * HOP / RATE
        note = envelope(.95, 3.) * voice(784., (1., .5, .22), 3.)
        recorded = clock < len(TIME) / RATE
        for gain in (.008, .00021):
            with self.subTest(gain=gain):
                wave = (speech_then_note(0.) + gain * note).astype(np.float32)
                pitch, voice_strength, recovered = recover(wave, clock)
                _, _, audible = recover(wave, clock[recorded])
                self.assertTrue(recovered[250:350].all())
                np.testing.assert_array_equal(recovered[recorded], audible)
                self.assertFalse(recovered[~recorded].any())
                baseline, strength = singing_melody(wave, clock)
                np.testing.assert_array_equal(pitch[~recorded], baseline[~recorded])
                np.testing.assert_array_equal(voice_strength[~recorded], strength[~recorded])

    def test_confirmed_high_note_can_enter_sustained_vowel_analysis(self):
        note = .0035 * envelope(.95, 1.8) * voice(784., (1., .3, .2), 3.)
        ref, track, recovered = analyze(speech_then_note(0.) + note, CLOCK, "dynamic")
        self.assertTrue(recovered[SOFT_CORE].all())
        self.assertEqual(list(intervals(ref, track)), [])
        [(start, end)] = list(intervals(ref, track, recovered))
        self.assertLess(start, np.flatnonzero(SOFT_CORE)[0])
        self.assertGreater(end, np.flatnonzero(SOFT_CORE)[-1])

    def test_air_correction_tracks_excess_between_harmonics_only(self):
        note = .002 * envelope(.95, 1.8) * voice(750., (1., .25, .2), 0.)
        breath = .0002 * np.random.default_rng(91).standard_normal(len(TIME))
        air = QuietNotes(CLOCK, np.full(len(CLOCK), 750.), SOFT_CORE, np.zeros(len(CLOCK)))
        airy = note + breath
        np.testing.assert_array_equal(air.air_ratio(airy, airy), 1.)
        np.testing.assert_array_equal(air.air_ratio(airy, note), 1.)
        scale = air.air_ratio(note, airy)
        self.assertTrue((scale[(CLOCK > 1.2) & (CLOCK < 1.5)] < .05).all())
        np.testing.assert_array_equal(scale[(CLOCK < 1.) | (CLOCK > 1.75)], 1.)
        self.assertTrue((scale > 0.).all())

    def test_recovers_a_clean_weak_upper_note_after_loud_speech(self):
        wave = speech_then_note(.0035).astype(np.float32)
        baseline = singing_melody(wave, CLOCK)
        self.assertTrue(np.all(baseline[1][SOFT_CORE] < .55))
        self.assert_recovers_upper_note(wave, baseline)

    def test_recovers_a_note_masked_by_low_rumble(self):
        rumble = .025 * envelope(.90, 1.84) * voice(103., (1., .05), 2.)
        wave = (speech_then_note(.005) + rumble).astype(np.float32)
        baseline = singing_melody(wave, CLOCK)
        self.assertTrue(np.all(baseline[1][SOFT_CORE] > .75))
        np.testing.assert_allclose(baseline[0][SOFT_CORE], 103., atol=7.)
        self.assert_recovers_upper_note(wave, baseline)

    def test_recovers_octave_when_rumble_has_no_persistent_odd_partials(self):
        noise = np.random.default_rng(502).standard_normal(len(TIME))
        band = butter(5, (60., 166.), btype="bandpass", fs=RATE, output="sos")
        rumble = .015 * sosfiltfilt(band, noise)
        upper = .003 * voice(290., (1., .25, .14, .12, .08), .1)
        wave = speech_then_note(0.) + envelope(.95, 1.80) * (upper + rumble)
        pitch, voiced, recovered = recover(wave, CLOCK)
        np.testing.assert_allclose(pitch[SOFT_CORE], 290., atol=1.)
        self.assertTrue(recovered[SOFT_CORE].all())
        np.testing.assert_array_equal(voiced[SOFT_CORE], 1.)

    def test_odd_partials_protect_bass_even_with_a_strong_upper_line(self):
        disputed = (CLOCK >= 1.05) & (CLOCK <= 1.70)
        upper = np.full(len(CLOCK), 240.)
        for source, harmonics in (
            ("quiet fundamental", (.035, 1., 0., .2, 0., .12)),
            ("strong third partial", (.02, 1., .7, .2, .04, .12)),
            ("missing fundamental", (0., 1., .12, .2, 0., .12)),
        ):
            with self.subTest(source=source):
                bass = .003 * envelope(.95, 1.80) * voice(120., harmonics, .1)
                accepted = tracker._octave_without_odd_partials(bass, CLOCK, upper, disputed)
                self.assertFalse(accepted.any())

    def test_keeps_a_genuine_quiet_bass_note(self):
        bass = .008 * envelope(.95, 1.80) * voice(103., (1., .38, .22, .14, .15), 3.)
        pitch, voicing = self.assert_equivalent((speech_then_note(0.) + bass).astype(np.float32))
        np.testing.assert_allclose(pitch[SOFT_CORE], 103., atol=5.)
        self.assertTrue(np.all(voicing[SOFT_CORE] > .75))

    def test_ignores_transient_noise(self):
        noise = np.random.default_rng(42).standard_normal(len(TIME))
        bursts = envelope(.96, 1.03, .010) + envelope(1.44, 1.52, .010)
        self.assert_equivalent((speech_then_note(0.) + .02 * noise * bursts).astype(np.float32))

    def test_matches_the_singing_observation_for_ordinary_singing(self):
        first = .25 * envelope(.06, .86) * voice(245., (1., .61, .20), 5.)
        second = .20 * envelope(.90, 1.93) * voice(329., (1., .55, .24), 7.)
        _, voicing = self.assert_equivalent((first + second).astype(np.float32))
        self.assertTrue(np.all(voicing[SOFT_CORE] > .75))

    def test_handles_silence_and_empty_input(self):
        for length in (0, len(TIME)):
            with self.subTest(length=length):
                pitch, voicing = self.assert_equivalent(np.zeros(length))
                self.assertTrue(np.isfinite(pitch).all())
                np.testing.assert_array_equal(voicing, 0.)
        self.assert_equivalent(speech_then_note(.005), CLOCK[:0])

    def test_matches_the_singing_observation_at_the_minimum_duration(self):
        length = round(.075 * RATE)
        short = .15 * voice(225., (1., .64, .27), 0.)[:length]
        self.assert_equivalent(short, CLOCK[:length // HOP + 1])


class QuietFitTests(unittest.TestCase):
    def test_discounts_rumble_without_swapping_the_recording_or_erasing_bass(self):
        clean = speech_then_note(.005)
        rumble = .025 * envelope(.90, 1.84) * voice(103., (1., .05), 2.)
        wave = (clean + rumble).astype(np.float32)
        original = wave.copy()
        target, _, mask = analyze(wave, CLOCK, "dynamic")
        np.testing.assert_array_equal(original, wave)
        np.testing.assert_array_equal(target[TIME < .80], wave[TIME < .80])
        self.assertTrue(mask[SOFT_CORE].all())
        samples = np.flatnonzero(SOFT_CORE) * HOP
        self.assertGreater(np.median(level(wave, samples) - level(clean, samples)), 10.)
        np.testing.assert_allclose(level(target, samples), level(clean, samples), atol=.30)

        # Give the estimator a genuine low fundamental at the same level.
        bass = envelope(.96, 1.82) * voice(102., (1., .5, .3), 0.)
        recovered = (CLOCK > .99) & (CLOCK < 1.79)
        proposed = fitting_reference(bass, CLOCK, np.full(len(CLOCK), 102.), recovered)
        np.testing.assert_allclose(level(proposed, samples), level(bass, samples), atol=.1)

    def test_quiet_spans_need_both_a_period_and_stability(self):
        wave = speech_then_note(.0035).astype(np.float32)
        target, track, mask = analyze(wave, CLOCK, "dynamic")
        self.assertEqual(list(intervals(wave, track)), [])
        [(start, end)] = list(intervals(target, track, mask))
        core = np.flatnonzero(SOFT_CORE)
        self.assertLess(start, core[0])
        self.assertGreater(end, core[-1])
        unstable = track[0] * np.where(CLOCK % .12 < .06, 1., 1.5)
        self.assertEqual(list(intervals(target, (unstable, track[1]), mask)), [])

    def test_replay_evidence_exposes_wrong_pitch_and_insufficient_level(self):
        wave = speech_then_note(.005).astype(np.float32)
        target, (pitch, _), mask = analyze(wave, CLOCK, "dynamic")
        notes = QuietNotes(CLOCK, pitch, mask, level(target, np.arange(len(CLOCK)) * HOP))
        wrong = speech_then_note(0.) + .005 * envelope(.95, 1.80) * voice(215., (1., .43, .12), 8.)
        expected = notes.measure(wave)
        self.assertGreater(expected["pitch_agreement"], .95)
        self.assertEqual(expected["level_error_db"], 0.)
        self.assertEqual(expected["recovered_hops"], int(mask.sum()))
        for stalled in (wrong, wave * .001):
            with self.subTest(peak=np.max(stalled)):
                failure = notes.measure(stalled)
                self.assertLess(failure["pitch_agreement"], .05)
                self.assertGreater(failure["penalty_db"], expected["penalty_db"] + 4.)

    def test_restart_includes_attack_and_stops_at_next_passage(self):
        wave = speech_then_note(.0035).astype(np.float32)
        pitch = np.full(len(CLOCK), 385.)
        mask = (CLOCK >= 1.) & (CLOCK <= 1.75)
        mask[(CLOCK >= 1.4) & (CLOCK <= 1.45)] = False
        notes = QuietNotes(CLOCK, pitch, mask, level(wave, np.arange(len(CLOCK)) * HOP))
        gain = np.full(len(CLOCK), .02)
        self.assertIsNone(notes.restart_strength(wave, gain))
        failed = wave.copy()
        failed[(TIME > 1.22) & (TIME < 1.33)] = 0.
        strength = notes.restart_strength(failed, gain)
        self.assertGreater(strength[np.searchsorted(CLOCK, 1.05)], .99)
        self.assertTrue((strength[CLOCK > 1.48] == 0.).all())

    def test_gain_can_hide_a_stall_before_the_folds_start_moving(self):
        wave = speech_then_note(.0035)
        notes = QuietNotes(CLOCK, np.full(len(CLOCK), 385.), SOFT_CORE, level(wave, np.arange(len(CLOCK)) * HOP))
        gain = np.full(len(CLOCK), .02)
        gain[(CLOCK >= 1.30) & (CLOCK < 1.41)] = 2.
        self.assertIsNotNone(notes.restart_strength(wave, gain))
        self.assertIsNone(notes.level_ratio(wave))

        loud = wave.copy()
        loud[(TIME >= 1.30) & (TIME < 1.41)] *= 30.
        ratio = notes.level_ratio(loud)
        self.assertLess(ratio[np.searchsorted(CLOCK, 1.35)], .05)
        self.assertTrue((ratio[CLOCK < 1.] == 1.).all())
        self.assertTrue((ratio <= 1.).all())

    def test_restart_resets_the_gain_of_a_stalled_source(self):
        speech = speech_then_note(0.)
        note = .0035 * envelope(.95, 1.80) * voice(784., (1., .30, .20), 3.)
        wave = (speech + note).astype(np.float32)
        source = np.tile(oral_postures()[0], (len(CLOCK), 1))
        weight = NAMES.index("weight_relative")
        source[:, weight] = 1.
        source[:, GAINS] = 0.

        class HeavyCover:
            @staticmethod
            def render(controls):
                # The oscillator cannot start with too much moving mass.
                # Raising output gain alone leaves the waveform silent.
                running = controls[:, weight] < .5
                gain = controls[:, GAINS.start] * running
                return speech + note * np.interp(TIME, CLOCK, gain) / .02

        fit = Inversion(HeavyCover(), wave, source, pitch_track="dynamic")
        prepared = physical(fit.anchor)
        recovered = fit.quiet.mask
        self.assertTrue(recovered[SOFT_CORE].all())
        self.assertTrue((prepared[SOFT_CORE, weight] < .5).all())
        self.assertTrue((prepared[SOFT_CORE, GAINS.start] < .05).all())
        self.assertTrue((prepared[CLOCK < .7, weight] == 1.).all())
        actual = level(fit.renderer.render(prepared), fit.samples)
        self.assertLess(np.max(abs(actual[SOFT_CORE] - fit.envelope[SOFT_CORE])), .2)

    def test_passive_tract_does_not_amplify_the_noise_floor(self):
        background = np.random.default_rng(41).normal(0., .000025, len(TIME))
        wave = (speech_then_note(.0035) + background).astype(np.float32)
        source = np.tile(oral_postures()[0], (len(CLOCK), 1))
        source[:, GAINS] = [.012, .005]
        gap = (CLOCK >= .82) & (CLOCK <= .88)
        source[gap, PRESSURE] = 0.

        class Fixed:
            @staticmethod
            def render(controls):
                return wave

        fit = Inversion(Fixed(), wave, source, pitch_track="dynamic")
        self.assertFalse(fit.quiet.mask[gap].any())
        for pressure, factor in ((0., .1), (240., .1), (0., 4.)):
            with self.subTest(pressure=pressure, factor=factor):
                source[gap, PRESSURE] = pressure
                pose = coordinates(source)
                fit.balance(pose, wave * factor, 6., 1.)
                gain = physical(pose)[:, GAINS]
                if factor > 1.:
                    self.assertTrue((gain[gap] < source[gap, GAINS]).all())
                elif pressure:
                    self.assertTrue((gain[gap] > source[gap, GAINS]).all())
                else:
                    np.testing.assert_allclose(gain[gap], source[gap, GAINS], rtol=1.e-6)
                    self.assertTrue((gain[SOFT_CORE] > source[SOFT_CORE, GAINS]).all())

    def test_quiet_gain_uses_the_physical_ratio_even_below_the_log_offset(self):
        wave = speech_then_note(.0035).astype(np.float32)
        source = np.tile(oral_postures()[0], (len(CLOCK), 1))
        source[:, GAINS] = [.002, .005]

        class Fixed:
            @staticmethod
            def render(controls):
                return wave

        fit = Inversion(Fixed(), wave, source, pitch_track="dynamic")
        pose = coordinates(source)
        fit.balance(pose, wave * .5, 6., 1., quiet_only=True)
        adjusted = physical(pose)
        np.testing.assert_allclose(adjusted[SOFT_CORE, GAINS], source[SOFT_CORE, GAINS] * 2., rtol=.002)
        np.testing.assert_array_equal(adjusted[CLOCK < .7, GAINS], source[CLOCK < .7, GAINS])
        self.assertTrue((physical(fit.anchor)[SOFT_CORE, PRESSURE] >= 750.).all())


if __name__ == "__main__":
    unittest.main()

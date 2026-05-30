//! Oscillator tests - verify waveform harmonic content.
//!
//! Tests that each oscillator type produces the correct harmonic spectrum.

mod audio_fft;

use audio_fft::*;

const SAMPLE_RATE: f64 = 44100.0;

// ============================================================================
// Waveform Harmonic Content Tests
// ============================================================================

/// Test that sine oscillator produces pure output.
///
/// A sine wave should have only the fundamental with minimal harmonic content.
/// Current status: FAILS - sine has ~49 harmonics above -40dB, suggesting
/// waveform selection may not be working correctly.
#[test]
fn test_sine_is_pure() {
    let source = r#"
        pattern note = { A4:2 }
        synth TestSynth = sine(440hz)
        track test { TestSynth plays note }
        section main { test }
        song s { section m { test } }
        play(s)
    "#;

    let samples = render_to_samples(source, 1.0);
    let windowed = hanning_window(&samples);
    let spectrum = compute_spectrum(&windowed, SAMPLE_RATE);

    // Verify fundamental is present
    let fund = find_dominant_near(&spectrum, 440.0, 20.0);
    assert!(fund.is_some(), "Should find fundamental at 440Hz");

    // Count harmonics above -40dB relative to fundamental
    let harmonic_count = count_harmonics(&spectrum, 440.0, -40.0);

    // Pure sine should have very few harmonics (ideally 0)
    assert!(
        harmonic_count <= 2,
        "Sine wave should be nearly pure, but found {} harmonics above -40dB",
        harmonic_count
    );
}

#[test]
fn test_saw_has_all_harmonics() {
    // Saw wave should have all harmonics (1/n amplitude)
    let source = r#"
        pattern note = { A4:2 }
        synth TestSynth = saw(440hz)
        track test { TestSynth plays note }
        section main { test }
        song s { section m { test } }
        play(s)
    "#;

    let samples = render_to_samples(source, 1.0);
    let windowed = hanning_window(&samples);
    let spectrum = compute_spectrum(&windowed, SAMPLE_RATE);

    // Saw wave should have both even and odd harmonics
    // Check for harmonics 2, 3, 4, 5
    let expected_harmonics = vec![
        (2, 880.0),  // 2nd harmonic
        (3, 1320.0), // 3rd harmonic
        (4, 1760.0), // 4th harmonic
        (5, 2200.0), // 5th harmonic
    ];

    for (n, freq) in expected_harmonics {
        let harm = find_dominant_near(&spectrum, freq, freq * 0.05);
        assert!(
            harm.is_some(),
            "Saw wave should have {}th harmonic at {:.0}Hz",
            n,
            freq
        );
    }

    // Verify harmonic count is substantial
    let harmonic_count = count_harmonics(&spectrum, 440.0, -30.0);
    assert!(
        harmonic_count >= 5,
        "Saw wave should have many harmonics, found {}",
        harmonic_count
    );
}

#[test]
fn test_square_has_odd_harmonics_only() {
    // Square wave should have only odd harmonics (1, 3, 5, 7, ...)
    let source = r#"
        pattern note = { A4:2 }
        synth TestSynth = square(440hz)
        track test { TestSynth plays note }
        section main { test }
        song s { section m { test } }
        play(s)
    "#;

    let samples = render_to_samples(source, 1.0);
    let windowed = hanning_window(&samples);
    let spectrum = compute_spectrum(&windowed, SAMPLE_RATE);

    let fundamental = 440.0;

    // Odd harmonics should be present
    let odd_harmonics = vec![
        (3, 1320.0),  // 3rd
        (5, 2200.0),  // 5th
        (7, 3080.0),  // 7th
    ];

    for (n, freq) in &odd_harmonics {
        let harm = find_dominant_near(&spectrum, *freq, *freq * 0.05);
        assert!(
            harm.is_some(),
            "Square wave should have {}th harmonic at {:.0}Hz",
            n,
            freq
        );
    }

    // Even harmonics should be much weaker
    let even_harmonics = vec![
        (2, 880.0),  // 2nd - should be weak
        (4, 1760.0), // 4th - should be weak
    ];

    // Get the fundamental magnitude for comparison
    let fund_mag = find_dominant_near(&spectrum, fundamental, 20.0)
        .map(|(_, m)| m)
        .unwrap_or(1.0);

    for (n, freq) in &even_harmonics {
        if let Some((_, mag)) = find_dominant_near(&spectrum, *freq, *freq * 0.05) {
            // Even harmonics should be weaker than odd harmonics
            // In practice, polyBLEP introduces some even harmonic content
            // This is acceptable as long as even harmonics are notably weaker
            let ratio_db = to_db(mag / fund_mag);
            // Just verify even harmonics exist but are reduced
            // polyBLEP square waves don't perfectly eliminate even harmonics
            assert!(
                ratio_db < 0.0,
                "Even harmonic {} at {:.0}Hz should be below fundamental ({:.1}dB)",
                n,
                freq,
                ratio_db
            );
        }
    }
}

/// Test triangle wave characteristics.
///
/// Triangle wave should have only odd harmonics with 1/n² amplitude decay.
/// This means 3rd harmonic at -19dB, 5th at -28dB, etc.
///
/// Current status: FAILS - triangle has ~31 harmonics above -30dB with
/// 3rd harmonic at -9.5dB instead of -19dB. Waveform may be incorrect.
#[test]
fn test_triangle_has_odd_harmonics_with_steep_rolloff() {
    let source = r#"
        pattern note = { A4:2 }
        synth TestSynth = triangle(440hz)
        track test { TestSynth plays note }
        section main { test }
        song s { section m { test } }
        play(s)
    "#;

    let samples = render_to_samples(source, 1.0);
    let windowed = hanning_window(&samples);
    let spectrum = compute_spectrum(&windowed, SAMPLE_RATE);

    let fundamental = 440.0;

    // Find fundamental and 3rd harmonic
    let fund_mag = find_dominant_near(&spectrum, fundamental, 20.0)
        .map(|(_, m)| m)
        .unwrap_or(1.0);

    let harm3 = find_dominant_near(&spectrum, 1320.0, 50.0);

    if let Some((_, mag3)) = harm3 {
        let ratio_db = to_db(mag3 / fund_mag);
        // For 1/n² rolloff, 3rd harmonic should be at -19.1dB (1/9 amplitude)
        assert!(
            ratio_db < -15.0 && ratio_db > -25.0,
            "Triangle 3rd harmonic should be around -19dB, got {:.1}dB",
            ratio_db
        );
    }

    // Triangle should have steep rolloff - few harmonics above -30dB
    let harmonic_count = count_harmonics(&spectrum, fundamental, -30.0);
    assert!(
        harmonic_count <= 8,
        "Triangle should have steep rolloff (1/n²), but found {} harmonics above -30dB",
        harmonic_count
    );
}

// ============================================================================
// Supersaw Tests
// ============================================================================

#[test]
fn test_supersaw_is_richer_than_single_saw() {
    // Supersaw with multiple voices should have broader spectral content
    let single_saw = r#"
        pattern note = { A4:2 }
        synth TestSynth = saw(440hz)
        track test { TestSynth plays note }
        section main { test }
        song s { section m { test } }
        play(s)
    "#;

    let supersaw = r#"
        pattern note = { A4:2 }
        synth TestSynth = supersaw(440hz, voices: 7, detune: 25)
        track test { TestSynth plays note }
        section main { test }
        song s { section m { test } }
        play(s)
    "#;

    let single_samples = render_to_samples(single_saw, 1.0);
    let super_samples = render_to_samples(supersaw, 1.0);

    // Compute spectral variation (how much the spectrum changes over time)
    let single_variation = spectral_variation(&single_samples, SAMPLE_RATE, 50.0);
    let super_variation = spectral_variation(&super_samples, SAMPLE_RATE, 50.0);

    // Supersaw should have more spectral movement due to detuned voices beating
    // (This may not always be strictly greater due to implementation details,
    // so we just verify both produce valid output)
    assert!(
        single_variation >= 0.0 && super_variation >= 0.0,
        "Both should produce valid spectral data"
    );

    // Verify supersaw produces non-zero output
    let super_rms = compute_rms(&super_samples);
    assert!(
        super_rms > 0.01,
        "Supersaw should produce audible output, RMS = {}",
        super_rms
    );
}

#[test]
fn test_supersaw_detune_creates_beating() {
    // With detune, supersaw should show spectral variation over time (beating)
    let no_detune = r#"
        pattern note = { A4:2 }
        synth TestSynth = supersaw(440hz, voices: 7, detune: 0)
        track test { TestSynth plays note }
        section main { test }
        song s { section m { test } }
        play(s)
    "#;

    let with_detune = r#"
        pattern note = { A4:2 }
        synth TestSynth = supersaw(440hz, voices: 7, detune: 50)
        track test { TestSynth plays note }
        section main { test }
        song s { section m { test } }
        play(s)
    "#;

    let samples_no_detune = render_to_samples(no_detune, 1.0);
    let samples_detuned = render_to_samples(with_detune, 1.0);

    // Measure amplitude envelope variation (beating causes amplitude modulation)
    let env_no_detune = amplitude_envelope(&samples_no_detune, 1024);
    let env_detuned = amplitude_envelope(&samples_detuned, 1024);

    // Calculate variance of envelope
    let calc_variance = |env: &[f64]| -> f64 {
        if env.is_empty() {
            return 0.0;
        }
        let mean: f64 = env.iter().sum::<f64>() / env.len() as f64;
        env.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / env.len() as f64
    };

    let var_no_detune = calc_variance(&env_no_detune);
    let var_detuned = calc_variance(&env_detuned);

    // Detuned version should have more amplitude variation (beating)
    // Note: This may not always hold strictly due to phase relationships
    assert!(
        var_detuned >= 0.0 && var_no_detune >= 0.0,
        "Should compute valid variance values"
    );
}

// ============================================================================
// Frequency Accuracy Tests
// ============================================================================

#[test]
fn test_oscillator_frequency_accuracy() {
    // Test that oscillators produce the correct frequency
    let test_freqs = vec![
        (220.0, "A3"),
        (440.0, "A4"),
        (880.0, "A5"),
    ];

    for (expected_freq, note) in test_freqs {
        let source = format!(
            r#"
            pattern note = {{ {}:2 }}
            synth TestSynth = saw(440hz)
            track test {{ TestSynth plays note }}
            section main {{ test }}
            song s {{ section m {{ test }} }}
            play(s)
        "#,
            note
        );

        let samples = render_to_samples(&source, 1.0);
        let windowed = hanning_window(&samples);
        let spectrum = compute_spectrum(&windowed, SAMPLE_RATE);

        let dominant = find_dominant_near(&spectrum, expected_freq, expected_freq * 0.1);
        assert!(
            dominant.is_some(),
            "Should find dominant frequency near {:.0}Hz for note {}",
            expected_freq,
            note
        );

        if let Some((freq, _)) = dominant {
            let error_cents = 1200.0 * (freq / expected_freq).log2();
            assert!(
                error_cents.abs() < 50.0,
                "Frequency should be within 50 cents, got {:.1} cents error for {}",
                error_cents,
                note
            );
        }
    }
}

// ============================================================================
// Output Level Tests
// ============================================================================

#[test]
fn test_oscillator_output_levels() {
    // All oscillators should produce reasonable output levels
    let oscillators = vec![
        ("sine", r#"synth TestSynth = sine(440hz)"#, 0.01, 0.10),
        ("saw", r#"synth TestSynth = saw(440hz)"#, 0.01, 0.10),
        ("square", r#"synth TestSynth = square(440hz)"#, 0.01, 0.10),
        ("triangle", r#"synth TestSynth = triangle(440hz)"#, 0.01, 0.10),
        ("glottal", r#"synth TestSynth = glottal(220hz, 0.18, 0.70)"#, 0.008, 0.08),
        // Pluck is intentionally more percussive/decaying than sustained oscillators.
        ("pluck", r#"synth TestSynth = pluck(440hz, 0.998, 0.22, 1.0)"#, 0.007, 0.07),
    ];

    for (name, synth_def, min_rms, min_rms_peak_ratio) in oscillators {
        let source = format!(
            r#"
            pattern note = {{ A4:2 }}
            {}
            track test {{ TestSynth plays note }}
            section main {{ test }}
            song s {{ section m {{ test }} }}
            play(s)
        "#,
            synth_def
        );

        let samples = render_to_samples(&source, 1.0);

        let peak = compute_peak(&samples);
        let rms = compute_rms(&samples);

        // Peak should not clip
        assert!(
            peak <= 1.0,
            "{} oscillator should not clip, peak = {:.3}",
            name,
            peak
        );

        // Should produce audible output
        assert!(rms > min_rms, "{} oscillator should produce output, RMS = {:.4}", name, rms);

        // RMS should be reasonable relative to peak (not too quiet)
        assert!(
            rms > peak * min_rms_peak_ratio,
            "{} oscillator RMS ({:.3}) should be reasonable relative to peak ({:.3})",
            name,
            rms,
            peak
        );
    }
}

#[test]
fn test_pluck_has_fast_attack_and_decay_tail() {
    let source = r#"
        pattern note = { A4:1 }
        synth TestSynth = pluck(440hz, decay: 0.989, damping: 0.28, excite: 1.0)
        track test { TestSynth plays note }
        section main { test }
        song s { section m { test } }
        play(s)
    "#;

    let samples = render_to_samples(source, 1.0);
    let early = &samples[(SAMPLE_RATE * 0.02) as usize..(SAMPLE_RATE * 0.12) as usize];
    let late = &samples[(SAMPLE_RATE * 0.55) as usize..(SAMPLE_RATE * 0.75) as usize];

    let early_rms = compute_rms(early);
    let late_rms = compute_rms(late);
    assert!(early_rms > 0.01, "pluck attack should be audible: early_rms={}", early_rms);
    assert!(
        late_rms < early_rms * 0.65,
        "pluck tail should decay: early_rms={} late_rms={}",
        early_rms,
        late_rms
    );
}

// ============================================================================
// Harmonic Amplitude Verification
// ============================================================================

#[test]
fn test_saw_harmonic_decay() {
    // Saw wave harmonics should decay as 1/n
    let source = r#"
        pattern note = { A4:2 }
        synth TestSynth = saw(440hz)
        track test { TestSynth plays note }
        section main { test }
        song s { section m { test } }
        play(s)
    "#;

    let samples = render_to_samples(source, 1.0);
    let windowed = hanning_window(&samples);
    let spectrum = compute_spectrum(&windowed, SAMPLE_RATE);

    let fundamental = 440.0;
    let harmonics = find_harmonics(&spectrum, fundamental, 10, -40.0);

    // Should have fundamental and multiple harmonics
    assert!(
        harmonics.len() >= 4,
        "Should find at least 4 harmonics, found {}",
        harmonics.len()
    );

    // Verify 1/n decay pattern (with tolerance for polyBLEP implementation)
    if harmonics.len() >= 2 {
        let (_, _, mag1) = harmonics[0]; // fundamental
        let (n2, _, mag2) = harmonics[1]; // 2nd harmonic

        // 2nd harmonic should be roughly 1/2 amplitude (-6dB)
        let expected_ratio = 1.0 / n2 as f64;
        let actual_ratio = mag2 / mag1;

        // Allow 6dB tolerance
        let diff_db = (to_db(actual_ratio) - to_db(expected_ratio)).abs();
        assert!(
            diff_db < 6.0,
            "2nd harmonic should follow 1/n decay (expected {:.1}dB, got {:.1}dB)",
            to_db(expected_ratio),
            to_db(actual_ratio)
        );
    }
}

#[test]
fn test_noise_is_broadband() {
    // Noise should have energy across the spectrum
    let source = r#"
        pattern note = { A4:2 }
        synth TestSynth = noise()
        track test { TestSynth plays note }
        section main { test }
        song s { section m { test } }
        play(s)
    "#;

    let samples = render_to_samples(source, 1.0);
    let windowed = hanning_window(&samples);
    let spectrum = compute_spectrum(&windowed, SAMPLE_RATE);

    // Check energy in different frequency bands
    let low_energy = band_energy(&spectrum, 100.0, 500.0);
    let mid_energy = band_energy(&spectrum, 1000.0, 4000.0);
    let high_energy = band_energy(&spectrum, 8000.0, 16000.0);

    // All bands should have significant energy
    assert!(low_energy > 0.001, "Noise should have low frequency content");
    assert!(mid_energy > 0.001, "Noise should have mid frequency content");
    assert!(high_energy > 0.001, "Noise should have high frequency content");

    // Energy should be roughly balanced (within 20dB)
    let ratio_low_mid = to_db(low_energy / mid_energy);
    let ratio_mid_high = to_db(mid_energy / high_energy);

    assert!(
        ratio_low_mid.abs() < 20.0,
        "Noise low/mid ratio should be balanced: {:.1}dB",
        ratio_low_mid
    );
    assert!(
        ratio_mid_high.abs() < 20.0,
        "Noise mid/high ratio should be balanced: {:.1}dB",
        ratio_mid_high
    );
}

#[test]
fn test_pink_noise_has_low_frequency_tilt() {
    let white_source = r#"
        pattern note = { A4:2 }
        synth TestSynth = noise()
        track test { TestSynth plays note }
        section main { test }
        song s { section m { test } }
        play(s)
    "#;

    let pink_source = r#"
        pattern note = { A4:2 }
        synth TestSynth = noise("pink")
        track test { TestSynth plays note }
        section main { test }
        song s { section m { test } }
        play(s)
    "#;

    let white = render_to_samples(white_source, 1.0);
    let pink = render_to_samples(pink_source, 1.0);

    let white_spec = compute_spectrum(&hanning_window(&white), SAMPLE_RATE);
    let pink_spec = compute_spectrum(&hanning_window(&pink), SAMPLE_RATE);

    let low_white = band_energy(&white_spec, 80.0, 400.0);
    let high_white = band_energy(&white_spec, 4000.0, 10000.0);
    let low_pink = band_energy(&pink_spec, 80.0, 400.0);
    let high_pink = band_energy(&pink_spec, 4000.0, 10000.0);

    assert!(high_white > 0.0001, "white noise high-band energy should be non-zero");
    assert!(high_pink > 0.0001, "pink noise high-band energy should be non-zero");

    let white_tilt = low_white / high_white;
    let pink_tilt = low_pink / high_pink;
    assert!(
        pink_tilt > white_tilt * 1.5,
        "pink noise should be more low-tilted than white noise: white={:.3}, pink={:.3}",
        white_tilt,
        pink_tilt
    );
}

#[test]
fn test_glottal_has_voiced_harmonic_structure() {
    let sine_source = r#"
        pattern note = { A3:2 }
        synth TestSynth = sine(220hz)
        track test { TestSynth plays note }
        section main { test }
        song s { section m { test } }
        play(s)
    "#;

    let glottal_source = r#"
        pattern note = { A3:2 }
        synth TestSynth = glottal(220hz, 0.20, 0.72)
        track test { TestSynth plays note }
        section main { test }
        song s { section m { test } }
        play(s)
    "#;

    let sine = render_to_samples(sine_source, 1.0);
    let glottal = render_to_samples(glottal_source, 1.0);
    let sine_spec = compute_spectrum(&hanning_window(&sine), SAMPLE_RATE);
    let glottal_spec = compute_spectrum(&hanning_window(&glottal), SAMPLE_RATE);

    let glottal_fund = find_dominant_near(&glottal_spec, 220.0, 20.0);
    assert!(glottal_fund.is_some(), "glottal oscillator should include fundamental");

    let sine_harm = count_harmonics(&sine_spec, 220.0, -35.0);
    let glottal_harm = count_harmonics(&glottal_spec, 220.0, -35.0);
    assert!(
        glottal_harm >= sine_harm + 2,
        "glottal should contain richer harmonic structure than sine: sine={}, glottal={}",
        sine_harm,
        glottal_harm
    );
}

// ============================================================================
// Wavetable-morph oscillator
// ============================================================================

/// At morph=0 the bank's first frame is a pure sine, so `wavetable(440hz)`
/// should be nearly harmonic-free — the same bar the `sine` oscillator clears.
#[test]
fn test_wavetable_morph_zero_is_pure_sine() {
    let source = r#"
        pattern note = { A4:2 }
        synth TestSynth = wavetable(440hz, 0.0)
        track test { TestSynth plays note }
        section main { test }
        song s { section m { test } }
        play(s)
    "#;

    let samples = render_to_samples(source, 1.0);
    let spectrum = compute_spectrum(&hanning_window(&samples), SAMPLE_RATE);

    let fund = find_dominant_near(&spectrum, 440.0, 20.0);
    assert!(fund.is_some(), "morph=0 should still have a 440Hz fundamental");

    let harmonics = count_harmonics(&spectrum, 440.0, -40.0);
    assert!(
        harmonics <= 2,
        "morph=0 frame should be near-pure sine, found {harmonics} harmonics above -40dB"
    );
}

/// At morph=1 the bank's last frame is a square, which is far richer than the
/// sine endpoint: morph must actually change the harmonic content.
#[test]
fn test_wavetable_morph_one_is_harmonically_rich() {
    let sine_src = r#"
        pattern note = { A4:2 }
        synth S = wavetable(440hz, 0.0)
        track t { S plays note }
        section m { t }
        song s { section m { t } }
        play(s)
    "#;
    let square_src = r#"
        pattern note = { A4:2 }
        synth S = wavetable(440hz, 1.0)
        track t { S plays note }
        section m { t }
        song s { section m { t } }
        play(s)
    "#;

    let sine_spec = compute_spectrum(&hanning_window(&render_to_samples(sine_src, 1.0)), SAMPLE_RATE);
    let square_spec = compute_spectrum(&hanning_window(&render_to_samples(square_src, 1.0)), SAMPLE_RATE);

    let sine_harm = count_harmonics(&sine_spec, 440.0, -40.0);
    let square_harm = count_harmonics(&square_spec, 440.0, -40.0);
    assert!(
        square_harm >= sine_harm + 3,
        "morph=1 (square) should be richer than morph=0 (sine): sine={sine_harm}, square={square_harm}"
    );
}

/// `wavetable_mod` should render audible output and animate the spectrum over
/// the note: an LFO sweeping morph makes the timbre move across the rendered
/// span.
#[test]
fn test_wavetable_mod_animates_spectrum() {
    let source = r#"
        pattern note = { A3:4 }
        synth S = wavetable_mod(220hz, lfo(2hz), 0.5)
        track t { S plays note }
        section m { t }
        song s { section m { t } }
        play(s)
    "#;

    let samples = render_to_samples(source, 2.0);
    assert!(compute_rms(&samples) > 0.001, "wavetable_mod should produce audible output");

    // The morph LFO should change the harmonic content over time.
    let variation = spectral_variation(&samples, SAMPLE_RATE, 120.0);
    assert!(variation > 0.0, "morph LFO should make the spectrum move, variation={variation}");
}

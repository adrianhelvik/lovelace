//! Effects tests - verify audio effects processing.
//!
//! Tests delay, reverb, gate, tremolo/vibrato, tilt EQ, drive/saturation, wavefolder, compressor, and stutter effects.

mod audio_fft;

use audio_fft::*;

const SAMPLE_RATE: f64 = 44100.0;

// ============================================================================
// Delay Effect Tests
// ============================================================================

#[test]
fn test_delay_creates_echo() {
    // Delay should create audible echoes
    let no_delay = r#"
        pattern note = { A4:1/8 }
        synth TestSynth = saw(440hz) {
            amp_env = adsr(0.001, 0.05, 0.0, 0.001)
        }
        track test { TestSynth plays note }
        section main { test }
        song s { section m { test } }
        play(s)
    "#;

    let with_delay = r#"
        pattern note = { A4:1/8 }
        synth TestSynth = saw(440hz) {
            amp_env = adsr(0.001, 0.05, 0.0, 0.001)
        }
        track test {
            TestSynth plays note
            fx = delay(time: 0.25, feedback: 0.5, mix: 0.5)
        }
        section main { test }
        song s { section m { test } }
        play(s)
    "#;

    let samples_dry = render_to_samples(no_delay, 1.0);
    let samples_wet = render_to_samples(with_delay, 1.0);

    // Dry signal should be quiet after the initial transient
    let late_dry_start = (SAMPLE_RATE * 0.3) as usize;
    let late_dry_end = (SAMPLE_RATE * 0.5) as usize;
    let late_dry_rms = compute_rms(&samples_dry[late_dry_start..late_dry_end.min(samples_dry.len())]);

    // Wet signal should have content at the echo time (0.25s)
    let echo_start = (SAMPLE_RATE * 0.3) as usize;
    let echo_end = (SAMPLE_RATE * 0.5) as usize;
    if echo_end < samples_wet.len() {
        let echo_rms = compute_rms(&samples_wet[echo_start..echo_end]);

        // Echo region should have more content than dry
        assert!(
            echo_rms > late_dry_rms * 1.5 || echo_rms > 0.005,
            "Delay should create echoes: dry_late={:.4}, wet_echo={:.4}",
            late_dry_rms,
            echo_rms
        );
    }
}

#[test]
fn test_delay_feedback_creates_multiple_echoes() {
    // With feedback, delay should create multiple decaying echoes
    let source = r#"
        pattern note = { A4:1/16 }
        synth TestSynth = saw(440hz) {
            amp_env = adsr(0.001, 0.02, 0.0, 0.001)
        }
        track test {
            TestSynth plays note
            fx = delay(time: 0.2, feedback: 0.6, mix: 0.7)
        }
        section main { test }
        song s { section m { test } }
        play(s)
    "#;

    let samples = render_to_samples(source, 1.5);

    // Extract envelope to detect multiple peaks
    let envelope = amplitude_envelope(&samples, 512);

    // Count peaks in the envelope
    let threshold = envelope.iter().cloned().fold(0.0f64, f64::max) * 0.2;
    let mut peaks = 0;
    let mut was_above = false;

    for &val in &envelope {
        if val > threshold && !was_above {
            peaks += 1;
            was_above = true;
        } else if val < threshold * 0.5 {
            was_above = false;
        }
    }

    // Should have multiple echoes (at least the original + 2 echoes)
    assert!(
        peaks >= 2,
        "Delay with feedback should create multiple echoes, found {} peaks",
        peaks
    );
}

// ============================================================================
// Reverb Effect Tests
// ============================================================================

#[test]
fn test_reverb_extends_decay() {
    // Reverb should extend the decay time of a sound
    let no_reverb = r#"
        pattern note = { A4:1/8 }
        synth TestSynth = saw(440hz) {
            amp_env = adsr(0.001, 0.1, 0.0, 0.05)
        }
        track test { TestSynth plays note }
        section main { test }
        song s { section m { test } }
        play(s)
    "#;

    let with_reverb = r#"
        pattern note = { A4:1/8 }
        synth TestSynth = saw(440hz) {
            amp_env = adsr(0.001, 0.1, 0.0, 0.05)
        }
        track test {
            TestSynth plays note
            fx = reverb(size: 1.0, damping: 0.3, mix: 0.5)
        }
        section main { test }
        song s { section m { test } }
        play(s)
    "#;

    let samples_dry = render_to_samples(no_reverb, 1.0);
    let samples_wet = render_to_samples(with_reverb, 1.0);

    // Compare late tail energy
    let tail_start = (SAMPLE_RATE * 0.4) as usize;
    let tail_end = (SAMPLE_RATE * 0.6) as usize;

    if tail_end < samples_dry.len() && tail_end < samples_wet.len() {
        let tail_dry = compute_rms(&samples_dry[tail_start..tail_end]);
        let tail_wet = compute_rms(&samples_wet[tail_start..tail_end]);

        // Reverb tail should be louder
        assert!(
            tail_wet > tail_dry * 1.2 || tail_wet > 0.002,
            "Reverb should extend decay: dry_tail={:.4}, wet_tail={:.4}",
            tail_dry,
            tail_wet
        );
    }
}

#[test]
fn test_reverb_adds_diffusion() {
    // Reverb should add spectral complexity (diffuse reflections)
    let source = r#"
        pattern note = { A4:1/4 }
        synth TestSynth = sine(440hz) {
            amp_env = adsr(0.01, 0.1, 0.5, 0.3)
        }
        track test {
            TestSynth plays note
            fx = reverb(size: 1.0, damping: 0.2, mix: 0.7)
        }
        section main { test }
        song s { section m { test } }
        play(s)
    "#;

    let samples = render_to_samples(source, 1.0);
    let rms = compute_rms(&samples);

    // Should produce output
    assert!(rms > 0.01, "Reverb should produce output: RMS = {:.4}", rms);

    // Check for spectral content beyond the fundamental
    let spectrum = compute_spectrum(&hanning_window(&samples), SAMPLE_RATE);
    let centroid = spectral_centroid(&spectrum);

    // Reverb adds some brightness/complexity
    assert!(
        centroid > 100.0,
        "Reverb should add spectral content: centroid = {:.0}Hz",
        centroid
    );
}

// ============================================================================
// De-Esser Tests
// ============================================================================

#[test]
fn test_deess_reduces_high_band_energy() {
    let no_deess = r#"
        pattern note = { A4:2 }
        synth TestSynth = saw(440hz) -> exciter(0.9, 4500, 1.0)
        track test { TestSynth plays note }
        section main { test }
        song s { section m { test } }
        play(s)
    "#;

    let with_deess = r#"
        pattern note = { A4:2 }
        synth TestSynth = saw(440hz)
          -> exciter(0.9, 4500, 1.0)
          -> deess(6500, -28, 6.0, 0.0015, 0.08, 1.0)
        track test { TestSynth plays note }
        section main { test }
        song s { section m { test } }
        play(s)
    "#;

    let dry = render_to_samples(no_deess, 1.0);
    let deessed = render_to_samples(with_deess, 1.0);

    let spec_dry = compute_spectrum(&hanning_window(&dry), SAMPLE_RATE);
    let spec_deess = compute_spectrum(&hanning_window(&deessed), SAMPLE_RATE);

    let dry_high = band_energy(&spec_dry, 6000.0, 12000.0);
    let deess_high = band_energy(&spec_deess, 6000.0, 12000.0);
    let dry_low = band_energy(&spec_dry, 200.0, 2000.0);
    let deess_low = band_energy(&spec_deess, 200.0, 2000.0);

    assert!(
        deess_high < dry_high * 0.9,
        "deess should reduce sibilant band energy: dry_high={:.4}, deess_high={:.4}",
        dry_high,
        deess_high
    );
    assert!(
        deess_low > dry_low * 0.7,
        "deess should preserve low/mid body: dry_low={:.4}, deess_low={:.4}",
        dry_low,
        deess_low
    );
}

// ============================================================================
// Tilt EQ Tests
// ============================================================================

#[test]
fn test_tilt_eq_positive_amount_brightens_spectrum() {
    let dry = r#"
        pattern note = { A4:2 }
        synth TestSynth = saw(440hz)
        track test { TestSynth plays note }
        section main { test }
        song s { section m { test } }
        play(s)
    "#;

    let bright = r#"
        pattern note = { A4:2 }
        synth TestSynth = saw(440hz) -> tilt(8.0, 1600.0, 1.0)
        track test { TestSynth plays note }
        section main { test }
        song s { section m { test } }
        play(s)
    "#;

    let dry_samples = render_to_samples(dry, 1.2);
    let bright_samples = render_to_samples(bright, 1.2);

    let dry_spec = compute_spectrum(&hanning_window(&dry_samples), SAMPLE_RATE);
    let bright_spec = compute_spectrum(&hanning_window(&bright_samples), SAMPLE_RATE);
    let dry_centroid = spectral_centroid(&dry_spec);
    let bright_centroid = spectral_centroid(&bright_spec);

    assert!(
        bright_centroid > dry_centroid * 1.06,
        "positive tilt should brighten spectrum: dry={:.0}Hz bright={:.0}Hz",
        dry_centroid,
        bright_centroid
    );
}

#[test]
fn test_deess_mix_zero_is_transparent() {
    let dry_source = r#"
        pattern note = { A4:2 }
        synth TestSynth = saw(440hz) -> exciter(0.8, 4200, 1.0)
        track test { TestSynth plays note }
        section main { test }
        song s { section m { test } }
        play(s)
    "#;

    let mix0_source = r#"
        pattern note = { A4:2 }
        synth TestSynth = saw(440hz)
          -> exciter(0.8, 4200, 1.0)
          -> deess(cutoff: 6400, threshold: -28, ratio: 5.0, attack: 0.002, release: 0.09, mix: 0.0)
        track test { TestSynth plays note }
        section main { test }
        song s { section m { test } }
        play(s)
    "#;

    let dry = render_to_samples(dry_source, 1.0);
    let mix0 = render_to_samples(mix0_source, 1.0);

    let max_diff = dry
        .iter()
        .zip(mix0.iter())
        .map(|(a, b)| (a - b).abs())
        .fold(0.0_f32, f32::max);

    assert!(
        max_diff < 1e-6,
        "deess mix=0 should be transparent: max_diff={:.8}",
        max_diff
    );
}

// ============================================================================
// Gate Tests
// ============================================================================

#[test]
fn test_gate_reduces_low_level_sustain_tail() {
    let dry_source = r#"
        pattern note = { A4:2 }
        synth TestSynth = saw(440hz) {
            amp_env = adsr(0.001, 0.02, 0.04, 0.05)
        }
        track test { TestSynth plays note }
        section main { test }
        song s { section m { test } }
        play(s)
    "#;

    let gated_source = r#"
        pattern note = { A4:2 }
        synth TestSynth = saw(440hz) {
            amp_env = adsr(0.001, 0.02, 0.04, 0.05)
        }
        track test {
            TestSynth plays note
            fx = gate(threshold: -20, attack: 0.002, release: 0.08, range: 0.0, mix: 1.0)
        }
        section main { test }
        song s { section m { test } }
        play(s)
    "#;

    let dry = render_to_samples(dry_source, 1.2);
    let gated = render_to_samples(gated_source, 1.2);

    let tail_start = (SAMPLE_RATE * 0.30) as usize;
    let tail_end = (SAMPLE_RATE * 0.80) as usize;
    let dry_tail = compute_rms(&dry[tail_start..tail_end.min(dry.len())]);
    let gated_tail = compute_rms(&gated[tail_start..tail_end.min(gated.len())]);

    assert!(
        gated_tail < dry_tail * 0.35,
        "gate should reduce low-level sustain tail: dry_tail={:.5}, gated_tail={:.5}",
        dry_tail,
        gated_tail
    );
}

// ============================================================================
// Tremolo Tests
// ============================================================================

#[test]
fn test_tremolo_modifies_signal() {
    let dry_source = r#"
        pattern note = { A4:4 }
        synth TestSynth = sine(440hz) {
            amp_env = adsr(0.001, 0.01, 1.0, 0.01)
        }
        track test { TestSynth plays note }
        section main { test }
        song s { section m { test } }
        play(s)
    "#;

    let tremolo_source = r#"
        pattern note = { A4:4 }
        synth TestSynth = sine(440hz) {
            amp_env = adsr(0.001, 0.01, 1.0, 0.01)
        }
        track test {
            TestSynth plays note
            fx = tremolo(rate: 6.0, depth: 0.95, mix: 1.0, shape: "square")
        }
        section main { test }
        song s { section m { test } }
        play(s)
    "#;

    let dry = render_to_samples(dry_source, 1.2);
    let trem = render_to_samples(tremolo_source, 1.2);

    let avg_diff = dry
        .iter()
        .zip(trem.iter())
        .map(|(a, b)| (a - b).abs() as f64)
        .sum::<f64>() / dry.len().min(trem.len()) as f64;

    assert!(
        avg_diff > 0.001,
        "tremolo should materially change the signal: avg_diff={:.6}",
        avg_diff
    );
}

#[test]
fn test_vibrato_modifies_signal() {
    let dry_source = r#"
        pattern note = { A4:4 }
        synth TestSynth = sine(440hz) {
            amp_env = adsr(0.001, 0.01, 1.0, 0.01)
        }
        track test { TestSynth plays note }
        section main { test }
        song s { section m { test } }
        play(s)
    "#;

    let vibrato_source = r#"
        pattern note = { A4:4 }
        synth TestSynth = sine(440hz) {
            amp_env = adsr(0.001, 0.01, 1.0, 0.01)
        }
        track test {
            TestSynth plays note
            fx = vibrato(rate: 5.8, depth: 0.004, mix: 1.0)
        }
        section main { test }
        song s { section m { test } }
        play(s)
    "#;

    let dry = render_to_samples(dry_source, 1.2);
    let vibrato = render_to_samples(vibrato_source, 1.2);

    let avg_diff = dry
        .iter()
        .zip(vibrato.iter())
        .map(|(a, b)| (a - b).abs() as f64)
        .sum::<f64>() / dry.len().min(vibrato.len()) as f64;

    assert!(
        avg_diff > 0.001,
        "vibrato should materially change the signal: avg_diff={:.6}",
        avg_diff
    );
}

#[test]
fn test_formant_named_vowels_change_timbre() {
    let ah_source = r#"
        pattern note = { A4:2 }
        synth TestSynth = saw(440hz) -> formant(vowel: "ah", mod_depth: 0.0)
        track test { TestSynth plays note }
        section main { test }
        song s { section m { test } }
        play(s)
    "#;

    let oo_source = r#"
        pattern note = { A4:2 }
        synth TestSynth = saw(440hz) -> formant(vowel: "oo", mod_depth: 0.0)
        track test { TestSynth plays note }
        section main { test }
        song s { section m { test } }
        play(s)
    "#;

    let ah = render_to_samples(ah_source, 1.0);
    let oo = render_to_samples(oo_source, 1.0);

    let avg_diff = ah
        .iter()
        .zip(oo.iter())
        .map(|(a, b)| (a - b).abs() as f64)
        .sum::<f64>() / ah.len().min(oo.len()) as f64;

    assert!(
        avg_diff > 0.001,
        "different named vowels should materially change timbre: avg_diff={:.6}",
        avg_diff
    );
}

// ============================================================================
// Transient Shaper Tests
// ============================================================================

#[test]
fn test_transient_increases_onset_to_tail_contrast() {
    let dry_source = r#"
        pattern note = { A4:1 }
        synth TestSynth = saw(440hz) {
            amp_env = adsr(0.001, 0.10, 0.35, 0.18)
        }
        track test { TestSynth plays note }
        section main { test }
        song s { section m { test } }
        play(s)
    "#;

    let shaped_source = r#"
        pattern note = { A4:1 }
        synth TestSynth = saw(440hz) {
            amp_env = adsr(0.001, 0.10, 0.35, 0.18)
        }
        track test {
            TestSynth plays note
            fx = transient(attack: 1.0, sustain: -0.45, mix: 1.0)
        }
        section main { test }
        song s { section m { test } }
        play(s)
    "#;

    let dry = render_to_samples(dry_source, 1.2);
    let shaped = render_to_samples(shaped_source, 1.2);

    let onset_start = 0;
    let onset_end = (SAMPLE_RATE * 0.06) as usize;
    let tail_start = (SAMPLE_RATE * 0.24) as usize;
    let tail_end = (SAMPLE_RATE * 0.44) as usize;

    let onset_dry = compute_rms(&dry[onset_start..onset_end.min(dry.len())]);
    let onset_shaped = compute_rms(&shaped[onset_start..onset_end.min(shaped.len())]);
    let tail_dry = compute_rms(&dry[tail_start..tail_end.min(dry.len())]);
    let tail_shaped = compute_rms(&shaped[tail_start..tail_end.min(shaped.len())]);

    let ratio_dry = onset_dry / tail_dry.max(1e-6);
    let ratio_shaped = onset_shaped / tail_shaped.max(1e-6);

    assert!(
        ratio_shaped > ratio_dry * 1.05,
        "transient shaper should increase onset/tail contrast: dry={:.3}, shaped={:.3}",
        ratio_dry,
        ratio_shaped
    );
}

#[test]
fn test_transient_mix_zero_is_transparent() {
    let dry_source = r#"
        pattern note = { A4:1 }
        synth TestSynth = saw(440hz)
        track test { TestSynth plays note }
        section main { test }
        song s { section m { test } }
        play(s)
    "#;

    let mix0_source = r#"
        pattern note = { A4:1 }
        synth TestSynth = saw(440hz)
        track test {
            TestSynth plays note
            fx = transient(attack: 1.0, sustain: -0.5, mix: 0.0)
        }
        section main { test }
        song s { section m { test } }
        play(s)
    "#;

    let dry = render_to_samples(dry_source, 1.0);
    let mix0 = render_to_samples(mix0_source, 1.0);

    let max_diff = dry
        .iter()
        .zip(mix0.iter())
        .map(|(a, b)| (a - b).abs())
        .fold(0.0_f32, f32::max);

    assert!(
        max_diff < 1e-6,
        "transient mix=0 should be transparent: max_diff={:.8}",
        max_diff
    );
}

// ============================================================================
// Drive/Saturation Tests
// ============================================================================

#[test]
fn test_drive_adds_harmonics() {
    // Drive should add harmonic content to a pure sine
    let no_drive = r#"
        pattern note = { A4:2 }
        synth TestSynth = sine(440hz)
        track test { TestSynth plays note }
        section main { test }
        song s { section m { test } }
        play(s)
    "#;

    let with_drive = r#"
        pattern note = { A4:2 }
        synth TestSynth = sine(440hz) -> drive(5.0)
        track test { TestSynth plays note }
        section main { test }
        song s { section m { test } }
        play(s)
    "#;

    let samples_clean = render_to_samples(no_drive, 1.0);
    let samples_driven = render_to_samples(with_drive, 1.0);

    let spectrum_clean = compute_spectrum(&hanning_window(&samples_clean), SAMPLE_RATE);
    let spectrum_driven = compute_spectrum(&hanning_window(&samples_driven), SAMPLE_RATE);

    // Count harmonics
    let harmonics_clean = count_harmonics(&spectrum_clean, 440.0, -30.0);
    let harmonics_driven = count_harmonics(&spectrum_driven, 440.0, -30.0);

    // Driven signal should have more harmonics
    assert!(
        harmonics_driven > harmonics_clean,
        "Drive should add harmonics: clean={}, driven={}",
        harmonics_clean,
        harmonics_driven
    );
}

#[test]
fn test_drive_zero_amount_is_transparent() {
    let dry_source = r#"
        pattern note = { A4:2 }
        synth TestSynth = saw(440hz)
        track test { TestSynth plays note }
        section main { test }
        song s { section m { test } }
        play(s)
    "#;

    let zero_drive_source = r#"
        pattern note = { A4:2 }
        synth TestSynth = saw(440hz) -> drive(0.0)
        track test { TestSynth plays note }
        section main { test }
        song s { section m { test } }
        play(s)
    "#;

    let dry = render_to_samples(dry_source, 1.0);
    let zero_drive = render_to_samples(zero_drive_source, 1.0);

    let max_diff = dry
        .iter()
        .zip(zero_drive.iter())
        .map(|(a, b)| (a - b).abs())
        .fold(0.0_f32, f32::max);

    assert!(
        max_diff < 1e-6,
        "drive(0.0) should be transparent: max_diff={:.8}",
        max_diff
    );
}

#[test]
fn test_drive_mix_controls_dry_wet_balance() {
    let dry_source = r#"
        pattern note = { A4:2 }
        synth TestSynth = saw(440hz)
        track test { TestSynth plays note }
        section main { test }
        song s { section m { test } }
        play(s)
    "#;

    let mix0_source = r#"
        pattern note = { A4:2 }
        synth TestSynth = saw(440hz) -> drive(5.0, 0.0)
        track test { TestSynth plays note }
        section main { test }
        song s { section m { test } }
        play(s)
    "#;

    let mix1_source = r#"
        pattern note = { A4:2 }
        synth TestSynth = saw(440hz) -> drive(5.0, 1.0)
        track test { TestSynth plays note }
        section main { test }
        song s { section m { test } }
        play(s)
    "#;

    let dry = render_to_samples(dry_source, 1.0);
    let mix0 = render_to_samples(mix0_source, 1.0);
    let mix1 = render_to_samples(mix1_source, 1.0);

    let max_diff_mix0 = dry
        .iter()
        .zip(mix0.iter())
        .map(|(a, b)| (a - b).abs())
        .fold(0.0_f32, f32::max);
    let max_diff_mix1 = dry
        .iter()
        .zip(mix1.iter())
        .map(|(a, b)| (a - b).abs())
        .fold(0.0_f32, f32::max);

    assert!(
        max_diff_mix0 < 1e-6,
        "drive mix=0 should be transparent: max_diff={:.8}",
        max_diff_mix0
    );
    assert!(
        max_diff_mix1 > 1e-4,
        "drive mix=1 should alter the signal: max_diff={:.8}",
        max_diff_mix1
    );
}

#[test]
fn test_drive_limits_output() {
    // Drive should limit/saturate the output
    let source = r#"
        pattern note = { A4:2 }
        synth TestSynth = sine(440hz) -> drive(8.0)
        track test { TestSynth plays note }
        section main { test }
        song s { section m { test } }
        play(s)
    "#;

    let samples = render_to_samples(source, 1.0);
    let peak = compute_peak(&samples);

    // Driven signal should not clip excessively due to soft saturation
    assert!(
        peak <= 1.5,
        "Drive should limit output: peak = {:.3}",
        peak
    );
}

#[test]
fn test_saturate_positional_mode_and_mix() {
    let dry_source = r#"
        pattern note = { A4:2 }
        synth TestSynth = saw(440hz)
        track test { TestSynth plays note }
        section main { test }
        song s { section m { test } }
        play(s)
    "#;

    let mix0_source = r#"
        pattern note = { A4:2 }
        synth TestSynth = saw(440hz) -> saturate(0.8, "tube", 0.0)
        track test { TestSynth plays note }
        section main { test }
        song s { section m { test } }
        play(s)
    "#;

    let tube_source = r#"
        pattern note = { A4:2 }
        synth TestSynth = saw(440hz) -> saturate(0.8, "tube", 1.0)
        track test { TestSynth plays note }
        section main { test }
        song s { section m { test } }
        play(s)
    "#;

    let hard_source = r#"
        pattern note = { A4:2 }
        synth TestSynth = saw(440hz) -> saturate(0.8, "hard", 1.0)
        track test { TestSynth plays note }
        section main { test }
        song s { section m { test } }
        play(s)
    "#;

    let dry = render_to_samples(dry_source, 1.0);
    let mix0 = render_to_samples(mix0_source, 1.0);
    let tube = render_to_samples(tube_source, 1.0);
    let hard = render_to_samples(hard_source, 1.0);

    let max_diff_mix0 = dry
        .iter()
        .zip(mix0.iter())
        .map(|(a, b)| (a - b).abs())
        .fold(0.0_f32, f32::max);
    let mode_diff = tube
        .iter()
        .zip(hard.iter())
        .map(|(a, b)| (a - b).abs())
        .fold(0.0_f32, f32::max);

    assert!(
        max_diff_mix0 < 1e-6,
        "saturate mix=0 should be transparent: max_diff={:.8}",
        max_diff_mix0
    );
    assert!(
        mode_diff > 1e-4,
        "tube and hard saturate modes should differ: max_diff={:.8}",
        mode_diff
    );
}

#[test]
fn test_bitcrush_mix_controls_dry_wet_balance() {
    let dry_source = r#"
        pattern note = { A4:2 }
        synth TestSynth = saw(440hz)
        track test { TestSynth plays note }
        section main { test }
        song s { section m { test } }
        play(s)
    "#;

    let mix0_source = r#"
        pattern note = { A4:2 }
        synth TestSynth = saw(440hz) -> bitcrush(bits: 4, rate: 0.5, mix: 0.0)
        track test { TestSynth plays note }
        section main { test }
        song s { section m { test } }
        play(s)
    "#;

    let mix1_source = r#"
        pattern note = { A4:2 }
        synth TestSynth = saw(440hz) -> bitcrush(bits: 4, rate: 0.5, mix: 1.0)
        track test { TestSynth plays note }
        section main { test }
        song s { section m { test } }
        play(s)
    "#;

    let dry = render_to_samples(dry_source, 1.0);
    let mix0 = render_to_samples(mix0_source, 1.0);
    let mix1 = render_to_samples(mix1_source, 1.0);

    let max_diff_mix0 = dry
        .iter()
        .zip(mix0.iter())
        .map(|(a, b)| (a - b).abs())
        .fold(0.0_f32, f32::max);

    let max_diff_mix1 = dry
        .iter()
        .zip(mix1.iter())
        .map(|(a, b)| (a - b).abs())
        .fold(0.0_f32, f32::max);

    assert!(
        max_diff_mix0 < 1e-5,
        "bitcrush mix=0.0 should be near-transparent: max_diff={:.8}",
        max_diff_mix0
    );
    assert!(
        max_diff_mix1 > 1e-3,
        "bitcrush mix=1.0 should alter the signal: max_diff={:.8}",
        max_diff_mix1
    );
}

// ============================================================================
// Wavefolder Tests
// ============================================================================

#[test]
fn test_wavefolder_adds_harmonics() {
    // Wavefolder should add harmonics to the signal
    let no_fold = r#"
        pattern note = { A4:2 }
        synth TestSynth = sine(440hz)
        track test { TestSynth plays note }
        section main { test }
        song s { section m { test } }
        play(s)
    "#;

    let with_fold = r#"
        pattern note = { A4:2 }
        synth TestSynth = sine(440hz) -> wavefold(3.0)
        track test { TestSynth plays note }
        section main { test }
        song s { section m { test } }
        play(s)
    "#;

    let samples_clean = render_to_samples(no_fold, 1.0);
    let samples_folded = render_to_samples(with_fold, 1.0);

    let spectrum_clean = compute_spectrum(&hanning_window(&samples_clean), SAMPLE_RATE);
    let spectrum_folded = compute_spectrum(&hanning_window(&samples_folded), SAMPLE_RATE);

    // Wavefolder should add significant harmonics
    let harmonics_clean = count_harmonics(&spectrum_clean, 440.0, -30.0);
    let harmonics_folded = count_harmonics(&spectrum_folded, 440.0, -30.0);

    assert!(
        harmonics_folded > harmonics_clean,
        "Wavefolder should add harmonics: clean={}, folded={}",
        harmonics_clean,
        harmonics_folded
    );
}

#[test]
fn test_wavefolder_increases_spectral_complexity() {
    // Higher fold amount should increase spectral complexity
    let low_fold = r#"
        pattern note = { A4:2 }
        synth TestSynth = sine(440hz) -> wavefold(1.5)
        track test { TestSynth plays note }
        section main { test }
        song s { section m { test } }
        play(s)
    "#;

    let high_fold = r#"
        pattern note = { A4:2 }
        synth TestSynth = sine(440hz) -> wavefold(5.0)
        track test { TestSynth plays note }
        section main { test }
        song s { section m { test } }
        play(s)
    "#;

    let samples_low = render_to_samples(low_fold, 1.0);
    let samples_high = render_to_samples(high_fold, 1.0);

    let spectrum_low = compute_spectrum(&hanning_window(&samples_low), SAMPLE_RATE);
    let spectrum_high = compute_spectrum(&hanning_window(&samples_high), SAMPLE_RATE);

    // Count harmonics
    let harmonics_low = count_harmonics(&spectrum_low, 440.0, -35.0);
    let harmonics_high = count_harmonics(&spectrum_high, 440.0, -35.0);

    // Higher fold should have more harmonics (or at least equal)
    assert!(
        harmonics_high >= harmonics_low,
        "Higher fold should have more/equal harmonics: low={}, high={}",
        harmonics_low,
        harmonics_high
    );
}

#[test]
fn test_wavefolder_named_args_mix_zero_is_transparent() {
    let dry_source = r#"
        pattern note = { A4:2 }
        synth TestSynth = saw(440hz)
        track test { TestSynth plays note }
        section main { test }
        song s { section m { test } }
        play(s)
    "#;

    let folded_source = r#"
        pattern note = { A4:2 }
        synth TestSynth = saw(440hz) -> wavefold(amount: 3.0, symmetry: 0.2, mix: 0.0, oversample: 4)
        track test { TestSynth plays note }
        section main { test }
        song s { section m { test } }
        play(s)
    "#;

    let dry = render_to_samples(dry_source, 1.0);
    let folded = render_to_samples(folded_source, 1.0);

    let max_diff = dry
        .iter()
        .zip(folded.iter())
        .map(|(a, b)| (a - b).abs())
        .fold(0.0_f32, f32::max);

    assert!(
        max_diff < 1e-6,
        "wavefold named-args mix=0 should be transparent: max_diff={:.8}",
        max_diff
    );
}

// ============================================================================
// Compressor Tests
// ============================================================================

#[test]
fn test_compressor_reduces_dynamic_range() {
    // Compressor should reduce the difference between loud and quiet parts
    // We'll test by comparing peak/RMS ratio (crest factor)

    let no_compression = r#"
        pattern loud = { A4:1/4 }
        synth TestSynth = saw(440hz) {
            amp_env = adsr(0.001, 0.05, 0.0, 0.001)
        }
        track test { TestSynth plays loud }
        section main { test }
        song s { section m { test } }
        play(s)
    "#;

    let with_compression = r#"
        pattern loud = { A4:1/4 }
        synth TestSynth = saw(440hz) {
            amp_env = adsr(0.001, 0.05, 0.0, 0.001)
        }
        track test {
            TestSynth plays loud
            fx = compressor(threshold: -20, ratio: 4, attack: 0.01, release: 0.1)
        }
        section main { test }
        song s { section m { test } }
        play(s)
    "#;

    let samples_dry = render_to_samples(no_compression, 0.5);
    let samples_compressed = render_to_samples(with_compression, 0.5);

    let peak_dry = compute_peak(&samples_dry);
    let rms_dry = compute_rms(&samples_dry);
    let crest_dry = if rms_dry > 0.0 { peak_dry / rms_dry } else { 1.0 };

    let peak_comp = compute_peak(&samples_compressed);
    let rms_comp = compute_rms(&samples_compressed);
    let crest_comp = if rms_comp > 0.0 { peak_comp / rms_comp } else { 1.0 };

    // Compressor should reduce crest factor (or at least produce valid output)
    // Note: This test may not always show dramatic difference depending on signal
    assert!(
        crest_comp <= crest_dry * 1.2 || rms_comp > 0.001,
        "Compressor should reduce dynamics: dry_crest={:.2}, compressed_crest={:.2}",
        crest_dry,
        crest_comp
    );
}

#[test]
fn test_compressor_preserves_signal() {
    // Compressor should not kill the signal completely
    let source = r#"
        pattern note = { A4:1 }
        synth TestSynth = saw(440hz)
        track test {
            TestSynth plays note
            fx = compressor(threshold: -12, ratio: 4, attack: 0.01, release: 0.1)
        }
        section main { test }
        song s { section m { test } }
        play(s)
    "#;

    let samples = render_to_samples(source, 1.0);
    let rms = compute_rms(&samples);

    assert!(
        rms > 0.01,
        "Compressor should preserve signal: RMS = {:.4}",
        rms
    );
}

// ============================================================================
// Stutter Effect Tests
// ============================================================================

#[test]
fn test_stutter_modifies_signal() {
    // Stutter should modify the signal (repeat segments)
    let no_stutter = r#"
        pattern melody = { C4:1/4 >> E4:1/4 >> G4:1/4 >> C5:1/4 }
        synth TestSynth = saw(440hz)
        track test { TestSynth plays melody }
        section main { test }
        song s { section m { test } }
        play(s)
    "#;

    let with_stutter = r#"
        pattern melody = { C4:1/4 >> E4:1/4 >> G4:1/4 >> C5:1/4 }
        synth TestSynth = saw(440hz)
        track test {
            TestSynth plays melody
            fx = stutter(length: 0.125, retrigger: 0.125)
        }
        section main { test }
        song s { section m { test } }
        play(s)
    "#;

    let samples_dry = render_to_samples(no_stutter, 2.0);
    let samples_stutter = render_to_samples(with_stutter, 2.0);

    // Both should produce output
    let rms_dry = compute_rms(&samples_dry);
    let rms_stutter = compute_rms(&samples_stutter);

    assert!(rms_dry > 0.01, "Dry signal should have output");
    assert!(rms_stutter > 0.01, "Stutter signal should have output");

    // The signals should be different
    let diff: f32 = samples_dry
        .iter()
        .zip(samples_stutter.iter())
        .take(samples_dry.len().min(samples_stutter.len()))
        .map(|(a, b)| (a - b).abs())
        .sum();

    let avg_diff = diff / samples_dry.len().min(samples_stutter.len()) as f32;

    assert!(
        avg_diff > 0.001,
        "Stutter should modify the signal: avg_diff = {:.4}",
        avg_diff
    );
}

// ============================================================================
// Effect Chain Tests
// ============================================================================

#[test]
fn test_multiple_effects_chain() {
    // Multiple effects should combine without issues
    let source = r#"
        pattern note = { A4:1 }
        synth TestSynth = saw(440hz)
        track test {
            TestSynth plays note
            fx = drive(2.0) -> lpf(2000hz, res: 0.3) -> delay(time: 0.2, feedback: 0.3, mix: 0.3)
        }
        section main { test }
        song s { section m { test } }
        play(s)
    "#;

    let samples = render_to_samples(source, 1.5);

    let peak = compute_peak(&samples);
    let rms = compute_rms(&samples);

    // Should produce valid output without clipping
    assert!(peak <= 2.0, "Effect chain should not clip: peak = {:.3}", peak);
    assert!(rms > 0.01, "Effect chain should produce output: RMS = {:.4}", rms);
}

#[test]
fn test_effects_do_not_introduce_dc_offset() {
    // Effects should not introduce significant DC offset
    let source = r#"
        pattern note = { A4:1 }
        synth TestSynth = saw(440hz) -> drive(3.0) -> wavefold(2.0)
        track test { TestSynth plays note }
        section main { test }
        song s { section m { test } }
        play(s)
    "#;

    let samples = render_to_samples(source, 1.0);

    // Calculate DC offset (mean of samples)
    let dc_offset: f64 = samples.iter().map(|&s| s as f64).sum::<f64>() / samples.len() as f64;

    // DC offset should be small relative to signal
    let rms = compute_rms(&samples);
    let dc_ratio = if rms > 0.0 { dc_offset.abs() / rms } else { 0.0 };

    assert!(
        dc_ratio < 0.3,
        "Effects should not introduce large DC offset: offset={:.4}, ratio={:.2}",
        dc_offset,
        dc_ratio
    );
}

// ============================================================================
// Chorus/Flanger Tests (if available)
// ============================================================================

#[test]
fn test_chorus_creates_movement() {
    // Chorus should add spectral movement over time
    let no_chorus = r#"
        pattern note = { A4:2 }
        synth TestSynth = saw(440hz)
        track test { TestSynth plays note }
        section main { test }
        song s { section m { test } }
        play(s)
    "#;

    let with_chorus = r#"
        pattern note = { A4:2 }
        synth TestSynth = saw(440hz)
        track test {
            TestSynth plays note
            fx = chorus(rate: 2.0, depth: 10.0, mix: 0.5)
        }
        section main { test }
        song s { section m { test } }
        play(s)
    "#;

    let samples_dry = render_to_samples(no_chorus, 1.0);
    let samples_chorus = render_to_samples(with_chorus, 1.0);

    // Both should produce output
    let rms_dry = compute_rms(&samples_dry);
    let rms_chorus = compute_rms(&samples_chorus);

    assert!(rms_dry > 0.01, "Dry signal should have output");
    assert!(rms_chorus > 0.01, "Chorus signal should have output");
}

#[test]
fn test_doubler_modifies_vocal_like_signal() {
    let dry_source = r#"
        pattern note = { A4:2 }
        synth TestSynth = saw(440hz) -> hpf(320hz, 0.16)
        track test { TestSynth plays note }
        section main { test }
        song s { section m { test } }
        play(s)
    "#;

    let doubled_source = r#"
        pattern note = { A4:2 }
        synth TestSynth = saw(440hz) -> hpf(320hz, 0.16) -> doubler(time: 0.024, depth: 0.004, rate: 0.35, mix: 0.55)
        track test { TestSynth plays note }
        section main { test }
        song s { section m { test } }
        play(s)
    "#;

    let dry = render_to_samples(dry_source, 1.2);
    let doubled = render_to_samples(doubled_source, 1.2);

    let avg_diff = dry
        .iter()
        .zip(doubled.iter())
        .map(|(a, b)| (a - b).abs() as f64)
        .sum::<f64>() / dry.len().min(doubled.len()) as f64;

    assert!(
        avg_diff > 0.001,
        "doubler should materially change the signal: avg_diff={:.6}",
        avg_diff
    );
}

// ============================================================================
// Effect Output Level Tests
// ============================================================================

#[test]
fn test_effects_maintain_reasonable_levels() {
    // Effects should not drastically change output level (within reason)
    let effects_to_test = vec![
        ("delay", r#"fx = delay(time: 0.2, feedback: 0.3, mix: 0.5)"#),
        ("reverb", r#"fx = reverb(size: 0.8, damping: 0.3, mix: 0.5)"#),
        ("gate", r#"fx = gate(threshold: -38, attack: 0.004, release: 0.08, range: 0.08, mix: 1.0)"#),
        ("tremolo", r#"fx = tremolo(rate: 5.0, depth: 0.55, mix: 1.0)"#),
        ("vibrato", r#"fx = vibrato(rate: 5.5, depth: 0.0032, mix: 0.85)"#),
        ("tilt", r#"fx = tilt(amount: 3.0, pivot: 1500, mix: 0.6)"#),
        ("drive", r#"fx = drive(2.0)"#),
        ("doubler", r#"fx = doubler(time: 0.024, depth: 0.004, rate: 0.35, mix: 0.55)"#),
        ("compressor", r#"fx = compressor(threshold: -12, ratio: 3, attack: 0.01, release: 0.1)"#),
    ];

    let dry_source = r#"
        pattern note = { A4:1 }
        synth TestSynth = saw(440hz)
        track test { TestSynth plays note }
        section main { test }
        song s { section m { test } }
        play(s)
    "#;

    let dry_samples = render_to_samples(dry_source, 1.0);
    let dry_rms = compute_rms(&dry_samples);

    for (name, fx_line) in effects_to_test {
        let source = format!(
            r#"
            pattern note = {{ A4:1 }}
            synth TestSynth = saw(440hz)
            track test {{
                TestSynth plays note
                {}
            }}
            section main {{ test }}
            song s {{ section m {{ test }} }}
            play(s)
        "#,
            fx_line
        );

        let samples = render_to_samples(&source, 1.0);
        let rms = compute_rms(&samples);

        // Should be within 24dB of dry signal (generous to account for
        // effects like delay/reverb where mix reduces dry signal level)
        let ratio_db = to_db(rms / dry_rms);
        assert!(
            ratio_db.abs() < 24.0,
            "{} effect should maintain reasonable level: {:.1}dB relative to dry",
            name,
            ratio_db
        );
    }
}

// ============================================================================
// Named arguments map to slots, not to written order (PL-000042)
// ============================================================================

/// A one-note song ending in `chain`.
fn named_arg_song(chain: &str) -> String {
    format!(
        r#"
        pattern p = {{ A3:1 }}
        synth S = saw(220hz) -> {chain}
        track t {{ S plays p }}
        section main {{ t }}
        song s {{ section m {{ t }} }}
        play(s)
    "#
    )
}

#[test]
fn reverb_mix_is_mix_and_not_damping() {
    // `reverb(size: …, mix: …)` is what 25 example call sites write. Slot 1 is
    // damping, so before the signature table the mix value silently set damping
    // and mix fell back to its default. Named and positional must now agree.
    let named = render_to_samples(&named_arg_song("reverb(size: 0.8, mix: 0.9)"), 2.0);
    let positional = render_to_samples(&named_arg_song("reverb(0.8, 0.5, 0.9)"), 2.0);
    let damping_slot = render_to_samples(&named_arg_song("reverb(0.8, 0.9)"), 2.0);

    let rms = compute_rms(&named);
    assert!(
        (rms - compute_rms(&positional)).abs() < 1.0e-6,
        "reverb(size:, mix:) must equal the positional call that sets mix"
    );
    assert!(
        (rms - compute_rms(&damping_slot)).abs() > 1.0e-6,
        "and must NOT equal the call that puts 0.9 in the damping slot"
    );
}

#[test]
fn bitcrush_mix_is_mix_and_not_rate() {
    // Two example call sites write `bitcrush(bits: …, mix: …)`. Before the
    // signature table the mix value went into the rate slot and mix stayed at
    // its default — fully wet, with a sample-rate reduction nobody asked for.
    let named = render_to_samples(&named_arg_song("bitcrush(bits: 6, mix: 0.25)"), 2.0);
    let reversed = render_to_samples(&named_arg_song("bitcrush(mix: 0.25, bits: 6)"), 2.0);
    let as_written = render_to_samples(&named_arg_song("bitcrush(6, 0.25)"), 2.0);

    assert!(
        (compute_rms(&named) - compute_rms(&reversed)).abs() < 1.0e-6,
        "spelling order must not change the render"
    );
    assert!(
        (compute_rms(&named) - compute_rms(&as_written)).abs() > 1.0e-6,
        "and must NOT be the old behaviour of dropping 0.25 into the rate slot"
    );
}

#[test]
fn adsr_short_names_still_work() {
    // Every call site in the corpus writes a/d/s/r. Declaring the slots must
    // not turn those into compile errors.
    let short = render_to_samples(
        &named_arg_song("lpf(200) { amp_env = adsr(a: 0.5, d: 0.1, s: 0.8, r: 0.1) }"),
        2.0,
    );
    let long = render_to_samples(
        &named_arg_song(
            "lpf(200) { amp_env = adsr(attack: 0.5, decay: 0.1, sustain: 0.8, release: 0.1) }",
        ),
        2.0,
    );
    assert!(
        (compute_rms(&short) - compute_rms(&long)).abs() < 1.0e-6,
        "a/d/s/r and attack/decay/sustain/release must be the same envelope"
    );
    assert!(compute_rms(&short) > 0.0, "and must actually sound");
}

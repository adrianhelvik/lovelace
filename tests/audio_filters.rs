//! Filter tests - verify frequency response and filter behavior.
//!
//! These tests verify filters are correctly applied in the rendering pipeline.
//! Current status: FILTERS MAY NOT BE CONNECTED - tests fail with identical spectra.

mod audio_fft;

use audio_fft::*;

const SAMPLE_RATE: f64 = 44100.0;

// ============================================================================
// Low-Pass Filter Tests
// ============================================================================

#[test]
fn test_lpf_cuts_highs() {
    let no_filter = r#"
        pattern note = { A4:2 }
        synth TestSynth = noise()
        track test { TestSynth plays note }
        section main { test }
        song s { section m { test } }
        play(s)
    "#;

    let with_filter = r#"
        pattern note = { A4:2 }
        synth TestSynth = noise() -> lpf(1000hz, res: 0.3)
        track test { TestSynth plays note }
        section main { test }
        song s { section m { test } }
        play(s)
    "#;

    let samples_dry = render_to_samples(no_filter, 1.0);
    let samples_filtered = render_to_samples(with_filter, 1.0);

    let spectrum_dry = compute_spectrum(&hanning_window(&samples_dry), SAMPLE_RATE);
    let spectrum_filtered = compute_spectrum(&hanning_window(&samples_filtered), SAMPLE_RATE);

    let high_dry = band_energy(&spectrum_dry, 3000.0, 10000.0);
    let high_filtered = band_energy(&spectrum_filtered, 3000.0, 10000.0);

    // LPF should significantly reduce high frequencies
    if high_dry > 0.001 && high_filtered > 0.0001 {
        let reduction_db = to_db(high_filtered / high_dry);
        assert!(
            reduction_db < -6.0,
            "LPF should reduce high frequencies by at least 6dB, got {:.1}dB reduction",
            reduction_db
        );
    }
}

#[test]
fn test_lpf_spectral_centroid_reduction() {
    let dry = r#"
        pattern note = { A4:2 }
        synth TestSynth = saw(440hz)
        track test { TestSynth plays note }
        section main { test }
        song s { section m { test } }
        play(s)
    "#;

    let filtered = r#"
        pattern note = { A4:2 }
        synth TestSynth = saw(440hz) -> lpf(800hz, res: 0.5)
        track test { TestSynth plays note }
        section main { test }
        song s { section m { test } }
        play(s)
    "#;

    let samples_dry = render_to_samples(dry, 1.0);
    let samples_filtered = render_to_samples(filtered, 1.0);

    let centroid_dry = spectral_centroid(&compute_spectrum(&hanning_window(&samples_dry), SAMPLE_RATE));
    let centroid_filtered = spectral_centroid(&compute_spectrum(&hanning_window(&samples_filtered), SAMPLE_RATE));

    assert!(
        centroid_filtered < centroid_dry,
        "LPF should reduce spectral centroid (brightness): dry={:.0}Hz, filtered={:.0}Hz",
        centroid_dry,
        centroid_filtered
    );
}

// ============================================================================
// High-Pass Filter Tests
// ============================================================================

#[test]
fn test_hpf_cuts_lows() {
    let dry = r#"
        pattern note = { A4:2 }
        synth TestSynth = noise()
        track test { TestSynth plays note }
        section main { test }
        song s { section m { test } }
        play(s)
    "#;

    let filtered = r#"
        pattern note = { A4:2 }
        synth TestSynth = noise() -> hpf(1000hz, res: 0.3)
        track test { TestSynth plays note }
        section main { test }
        song s { section m { test } }
        play(s)
    "#;

    let samples_dry = render_to_samples(dry, 1.0);
    let samples_filtered = render_to_samples(filtered, 1.0);

    let spectrum_dry = compute_spectrum(&hanning_window(&samples_dry), SAMPLE_RATE);
    let spectrum_filtered = compute_spectrum(&hanning_window(&samples_filtered), SAMPLE_RATE);

    let low_dry = band_energy(&spectrum_dry, 100.0, 400.0);
    let low_filtered = band_energy(&spectrum_filtered, 100.0, 400.0);

    // HPF should significantly reduce low frequencies
    if low_dry > 0.001 && low_filtered > 0.0001 {
        let reduction_db = to_db(low_filtered / low_dry);
        assert!(
            reduction_db < -6.0,
            "HPF should reduce low frequencies by at least 6dB, got {:.1}dB reduction",
            reduction_db
        );
    }
}

#[test]
fn test_hpf_spectral_centroid_increase() {
    let dry = r#"
        pattern note = { A4:2 }
        synth TestSynth = saw(440hz)
        track test { TestSynth plays note }
        section main { test }
        song s { section m { test } }
        play(s)
    "#;

    let filtered = r#"
        pattern note = { A4:2 }
        synth TestSynth = saw(440hz) -> hpf(800hz, res: 0.3)
        track test { TestSynth plays note }
        section main { test }
        song s { section m { test } }
        play(s)
    "#;

    let samples_dry = render_to_samples(dry, 1.0);
    let samples_filtered = render_to_samples(filtered, 1.0);

    let centroid_dry = spectral_centroid(&compute_spectrum(&hanning_window(&samples_dry), SAMPLE_RATE));
    let centroid_filtered = spectral_centroid(&compute_spectrum(&hanning_window(&samples_filtered), SAMPLE_RATE));

    assert!(
        centroid_filtered > centroid_dry,
        "HPF should increase spectral centroid: dry={:.0}Hz, filtered={:.0}Hz",
        centroid_dry,
        centroid_filtered
    );
}

// ============================================================================
// Band-Pass Filter Tests
// ============================================================================

#[test]
fn test_bpf_passes_band() {
    let dry = r#"
        pattern note = { A4:2 }
        synth TestSynth = noise()
        track test { TestSynth plays note }
        section main { test }
        song s { section m { test } }
        play(s)
    "#;

    let filtered = r#"
        pattern note = { A4:2 }
        synth TestSynth = noise() -> bpf(1000hz, q: 2.0)
        track test { TestSynth plays note }
        section main { test }
        song s { section m { test } }
        play(s)
    "#;

    let samples_dry = render_to_samples(dry, 1.0);
    let samples_filtered = render_to_samples(filtered, 1.0);

    let spectrum_dry = compute_spectrum(&hanning_window(&samples_dry), SAMPLE_RATE);
    let spectrum_filtered = compute_spectrum(&hanning_window(&samples_filtered), SAMPLE_RATE);

    let low_dry = band_energy(&spectrum_dry, 100.0, 300.0);
    let low_filtered = band_energy(&spectrum_filtered, 100.0, 300.0);
    let high_dry = band_energy(&spectrum_dry, 5000.0, 10000.0);
    let high_filtered = band_energy(&spectrum_filtered, 5000.0, 10000.0);

    // BPF should reduce both low and high frequencies
    if low_dry > 0.001 && low_filtered > 0.0001 {
        let low_reduction_db = to_db(low_filtered / low_dry);
        assert!(
            low_reduction_db < -3.0,
            "BPF should reduce low frequencies: {:.1}dB reduction",
            low_reduction_db
        );
    }

    if high_dry > 0.001 && high_filtered > 0.0001 {
        let high_reduction_db = to_db(high_filtered / high_dry);
        assert!(
            high_reduction_db < -3.0,
            "BPF should reduce high frequencies: {:.1}dB reduction",
            high_reduction_db
        );
    }
}

// ============================================================================
// Filter Resonance Tests
// ============================================================================

#[test]
fn test_filter_resonance_creates_peak() {
    let low_res = r#"
        pattern note = { A4:2 }
        synth TestSynth = noise() -> lpf(1000hz, res: 0.1)
        track test { TestSynth plays note }
        section main { test }
        song s { section m { test } }
        play(s)
    "#;

    let high_res = r#"
        pattern note = { A4:2 }
        synth TestSynth = noise() -> lpf(1000hz, res: 0.9)
        track test { TestSynth plays note }
        section main { test }
        song s { section m { test } }
        play(s)
    "#;

    let samples_low = render_to_samples(low_res, 1.0);
    let samples_high = render_to_samples(high_res, 1.0);

    let spectrum_low = compute_spectrum(&hanning_window(&samples_low), SAMPLE_RATE);
    let spectrum_high = compute_spectrum(&hanning_window(&samples_high), SAMPLE_RATE);

    let peak_low = band_energy(&spectrum_low, 900.0, 1100.0);
    let peak_high = band_energy(&spectrum_high, 900.0, 1100.0);

    assert!(
        peak_high > peak_low,
        "High resonance should boost cutoff region: low_res={:.4}, high_res={:.4}",
        peak_low,
        peak_high
    );
}

// ============================================================================
// Ladder Filter Tests
// ============================================================================

#[test]
fn test_ladder_filter_basic() {
    let dry = r#"
        pattern note = { A4:2 }
        synth TestSynth = saw(440hz)
        track test { TestSynth plays note }
        section main { test }
        song s { section m { test } }
        play(s)
    "#;

    let filtered = r#"
        pattern note = { A4:2 }
        synth TestSynth = saw(440hz) -> ladder(800hz, res: 0.5)
        track test { TestSynth plays note }
        section main { test }
        song s { section m { test } }
        play(s)
    "#;

    let samples_dry = render_to_samples(dry, 1.0);
    let samples_filtered = render_to_samples(filtered, 1.0);

    let spectrum_dry = compute_spectrum(&hanning_window(&samples_dry), SAMPLE_RATE);
    let spectrum_filtered = compute_spectrum(&hanning_window(&samples_filtered), SAMPLE_RATE);

    let high_dry = band_energy(&spectrum_dry, 3000.0, 10000.0);
    let high_filtered = band_energy(&spectrum_filtered, 3000.0, 10000.0);

    if high_dry > 0.001 && high_filtered > 0.0001 {
        let reduction_db = to_db(high_filtered / high_dry);
        assert!(
            reduction_db < -6.0,
            "Ladder filter should reduce highs: {:.1}dB",
            reduction_db
        );
    }
}

#[test]
fn test_ladder_steeper_than_regular_lpf() {
    let lpf = r#"
        pattern note = { A4:2 }
        synth TestSynth = noise() -> lpf(1000hz, res: 0.3)
        track test { TestSynth plays note }
        section main { test }
        song s { section m { test } }
        play(s)
    "#;

    let ladder = r#"
        pattern note = { A4:2 }
        synth TestSynth = noise() -> ladder(1000hz, res: 0.3)
        track test { TestSynth plays note }
        section main { test }
        song s { section m { test } }
        play(s)
    "#;

    let samples_lpf = render_to_samples(lpf, 1.0);
    let samples_ladder = render_to_samples(ladder, 1.0);

    let spectrum_lpf = compute_spectrum(&hanning_window(&samples_lpf), SAMPLE_RATE);
    let spectrum_ladder = compute_spectrum(&hanning_window(&samples_ladder), SAMPLE_RATE);

    let near_lpf = band_energy(&spectrum_lpf, 800.0, 1200.0);
    let near_ladder = band_energy(&spectrum_ladder, 800.0, 1200.0);
    let far_lpf = band_energy(&spectrum_lpf, 4000.0, 8000.0);
    let far_ladder = band_energy(&spectrum_ladder, 4000.0, 8000.0);

    // Calculate rolloff ratio
    let rolloff_lpf = if near_lpf > 0.0 { far_lpf / near_lpf } else { 1.0 };
    let rolloff_ladder = if near_ladder > 0.0 { far_ladder / near_ladder } else { 1.0 };

    // Ladder (24dB/oct) should have steeper rolloff than LPF (12dB/oct)
    assert!(
        rolloff_ladder < rolloff_lpf,
        "Ladder should have steeper rolloff: lpf_ratio={:.4}, ladder_ratio={:.4}",
        rolloff_lpf,
        rolloff_ladder
    );
}

// ============================================================================
// Filter Chain Tests
// ============================================================================

#[test]
fn test_filter_chain() {
    let single = r#"
        pattern note = { A4:2 }
        synth TestSynth = saw(440hz) -> lpf(2000hz, res: 0.3)
        track test { TestSynth plays note }
        section main { test }
        song s { section m { test } }
        play(s)
    "#;

    let double = r#"
        pattern note = { A4:2 }
        synth TestSynth = saw(440hz) -> lpf(2000hz, res: 0.3) -> lpf(2000hz, res: 0.3)
        track test { TestSynth plays note }
        section main { test }
        song s { section m { test } }
        play(s)
    "#;

    let samples_single = render_to_samples(single, 1.0);
    let samples_double = render_to_samples(double, 1.0);

    let centroid_single = spectral_centroid(&compute_spectrum(&hanning_window(&samples_single), SAMPLE_RATE));
    let centroid_double = spectral_centroid(&compute_spectrum(&hanning_window(&samples_double), SAMPLE_RATE));

    assert!(
        centroid_double < centroid_single,
        "Double LPF should reduce brightness more: single={:.0}Hz, double={:.0}Hz",
        centroid_single,
        centroid_double
    );
}

// ============================================================================
// Comb Filter Tests
// ============================================================================

#[test]
fn test_comb_modifies_timbre() {
    let dry = r#"
        pattern note = { A4:2 }
        synth TestSynth = saw(440hz)
        track test { TestSynth plays note }
        section main { test }
        song s { section m { test } }
        play(s)
    "#;

    let combed = r#"
        pattern note = { A4:2 }
        synth TestSynth = saw(440hz) -> comb(time: 0.013, feedback: 0.48, damping: 0.30, mix: 1.0)
        track test { TestSynth plays note }
        section main { test }
        song s { section m { test } }
        play(s)
    "#;

    let samples_dry = render_to_samples(dry, 1.0);
    let samples_comb = render_to_samples(combed, 1.0);

    let avg_diff = samples_dry
        .iter()
        .zip(samples_comb.iter())
        .map(|(a, b)| (a - b).abs() as f64)
        .sum::<f64>() / samples_dry.len().min(samples_comb.len()) as f64;

    assert!(
        avg_diff > 0.001,
        "comb filter should materially change timbre: avg_diff={:.6}",
        avg_diff
    );
}

// ============================================================================
// Filter Output Level Tests
// ============================================================================

#[test]
fn test_filter_does_not_clip() {
    let source = r#"
        pattern note = { A4:2 }
        synth TestSynth = saw(440hz) -> lpf(500hz, res: 0.95)
        track test { TestSynth plays note }
        section main { test }
        song s { section m { test } }
        play(s)
    "#;

    let samples = render_to_samples(source, 1.0);
    let peak = compute_peak(&samples);

    assert!(peak <= 2.0, "High resonance should not clip severely: peak = {:.3}", peak);
}

#[test]
fn test_all_filters_produce_output() {
    let filters = vec![
        ("lpf", r#"synth TestSynth = saw(440hz) -> lpf(1000hz, res: 0.5)"#),
        ("hpf", r#"synth TestSynth = saw(440hz) -> hpf(500hz, res: 0.5)"#),
        ("bpf", r#"synth TestSynth = saw(440hz) -> bpf(1000hz, q: 2.0)"#),
        ("comb", r#"synth TestSynth = saw(440hz) -> comb(time: 0.012, feedback: 0.42, damping: 0.25, mix: 1.0)"#),
        ("ladder", r#"synth TestSynth = saw(440hz) -> ladder(1000hz, res: 0.5)"#),
    ];

    for (name, synth_def) in filters {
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
        let rms = compute_rms(&samples);

        assert!(
            rms > 0.001,
            "{} filter should produce output, RMS = {:.4}",
            name,
            rms
        );
    }
}

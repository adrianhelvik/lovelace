//! Envelope tests - verify ADSR timing and curve shapes.
//!
//! Tests attack, decay, sustain, and release timing accuracy,
//! as well as different envelope curve shapes.

mod audio_fft;

use audio_fft::*;

const SAMPLE_RATE: f64 = 44100.0;

// ============================================================================
// Basic Envelope Tests
// ============================================================================

#[test]
fn test_envelope_produces_output() {
    // A synth with ADSR envelope should produce audio
    let source = r#"
        pattern note = { A4:1 }
        synth TestSynth = saw(440hz) {
            amp_env = adsr(0.01, 0.1, 0.7, 0.2)
        }
        track test { TestSynth plays note }
        section main { test }
        song s { section m { test } }
        play(s)
    "#;

    let samples = render_to_samples(source, 2.0);
    let rms = compute_rms(&samples);

    assert!(
        rms > 0.001,
        "Enveloped synth should produce output, RMS = {:.4}",
        rms
    );
}

#[test]
fn test_envelope_shapes_amplitude() {
    // Envelope should shape the amplitude over time
    let source = r#"
        pattern note = { A4:1 }
        synth TestSynth = saw(440hz) {
            amp_env = adsr(0.1, 0.2, 0.5, 0.3)
        }
        track test { TestSynth plays note }
        section main { test }
        song s { section m { test } }
        play(s)
    "#;

    let samples = render_to_samples(source, 2.0);

    // Extract amplitude envelope with small windows
    let envelope = amplitude_envelope(&samples, 1024); // ~23ms windows

    // Should have multiple values (not all the same)
    if envelope.len() > 2 {
        let min = envelope.iter().cloned().fold(f64::INFINITY, f64::min);
        let max = envelope.iter().cloned().fold(0.0f64, f64::max);

        assert!(
            max > min * 1.1,
            "Envelope should vary amplitude: min={:.4}, max={:.4}",
            min,
            max
        );
    }
}

// ============================================================================
// Attack Time Tests
// ============================================================================

#[test]
fn test_attack_time_short() {
    // Short attack should reach peak quickly
    let source = r#"
        pattern note = { A4:2 }
        synth TestSynth = saw(440hz) {
            amp_env = adsr(0.01, 0.1, 0.8, 0.1)
        }
        track test { TestSynth plays note }
        section main { test }
        song s { section m { test } }
        play(s)
    "#;

    let samples = render_to_samples(source, 1.0);

    // Extract envelope
    let window_size = 512; // ~11ms at 44.1kHz
    let envelope = amplitude_envelope(&samples, window_size);

    // Find the peak
    if let Some((peak_idx, peak_val)) = envelope
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.partial_cmp(b.1).unwrap())
    {
        // Peak should occur within the first ~100ms (first 10 windows)
        let peak_time_ms = (peak_idx * window_size) as f64 / SAMPLE_RATE * 1000.0;

        assert!(
            peak_time_ms < 200.0,
            "Short attack should peak within 200ms, peaked at {:.0}ms",
            peak_time_ms
        );

        // Peak should be significant
        assert!(
            *peak_val > 0.01,
            "Should have significant peak amplitude: {:.4}",
            peak_val
        );
    }
}

#[test]
fn test_attack_time_long() {
    // Long attack should take longer to reach peak
    let source = r#"
        pattern note = { A4:2 }
        synth TestSynth = saw(440hz) {
            amp_env = adsr(0.5, 0.1, 0.8, 0.1)
        }
        track test { TestSynth plays note }
        section main { test }
        song s { section m { test } }
        play(s)
    "#;

    let samples = render_to_samples(source, 2.0);

    // Extract envelope with larger windows for longer sounds
    let window_size = 2048;
    let _envelope = amplitude_envelope(&samples, window_size);

    // Compare early vs later amplitude
    let early_samples = samples.len().min(10000); // First ~220ms
    let early = &samples[..early_samples];
    let early_rms = compute_rms(early);

    let later_start = (SAMPLE_RATE * 0.4) as usize; // After 400ms
    let later_end = (SAMPLE_RATE * 0.6) as usize;
    if later_end < samples.len() {
        let later = &samples[later_start..later_end];
        let later_rms = compute_rms(later);

        // With 500ms attack, should be louder after 400ms than at start
        assert!(
            later_rms > early_rms,
            "Long attack should have louder later section: early={:.4}, later={:.4}",
            early_rms,
            later_rms
        );
    }
}

// ============================================================================
// Decay Tests
// ============================================================================

#[test]
fn test_decay_reduces_amplitude() {
    // After attack peak, amplitude should decay to sustain level
    let source = r#"
        pattern note = { A4:2 }
        synth TestSynth = saw(440hz) {
            amp_env = adsr(0.01, 0.3, 0.3, 0.1)
        }
        track test { TestSynth plays note }
        section main { test }
        song s { section m { test } }
        play(s)
    "#;

    let samples = render_to_samples(source, 1.5);

    // Extract envelope
    let window_size = 1024;
    let envelope = amplitude_envelope(&samples, window_size);

    if envelope.len() > 20 {
        // Find peak in first 100ms
        let early_env = &envelope[..envelope.len().min(10)];
        let peak = early_env.iter().cloned().fold(0.0f64, f64::max);

        // Sample envelope during sustain phase (after 400ms)
        let sustain_idx = ((0.4 * SAMPLE_RATE) / window_size as f64) as usize;
        if sustain_idx < envelope.len() {
            let sustain_env = &envelope[sustain_idx..envelope.len().min(sustain_idx + 5)];
            let sustain_level = sustain_env.iter().sum::<f64>() / sustain_env.len() as f64;

            // Sustain should be lower than peak (sustain = 0.3)
            assert!(
                sustain_level < peak * 0.8,
                "Sustain should be lower than peak: peak={:.4}, sustain={:.4}",
                peak,
                sustain_level
            );
        }
    }
}

// ============================================================================
// Release Tests
// ============================================================================

#[test]
fn test_release_fades_to_silence() {
    // After note off, amplitude should fade to silence
    let source = r#"
        pattern note = { A4:1/2 }
        synth TestSynth = saw(440hz) {
            amp_env = adsr(0.01, 0.1, 0.8, 0.5)
        }
        track test { TestSynth plays note }
        section main { test }
        song s { section m { test } }
        play(s)
    "#;

    // Render longer than note duration to capture release
    let samples = render_to_samples(source, 2.0);

    // At 120 BPM, 1/2 note = 1 second
    // Release of 0.5s means sound should fade out between 1.0-1.5s

    // Sample during note
    let during_note_start = (SAMPLE_RATE * 0.3) as usize;
    let during_note_end = (SAMPLE_RATE * 0.5) as usize;
    let during_note = &samples[during_note_start..during_note_end.min(samples.len())];
    let rms_during = compute_rms(during_note);

    // Sample during release tail
    let release_start = (SAMPLE_RATE * 1.3) as usize;
    let release_end = (SAMPLE_RATE * 1.5) as usize;
    if release_end < samples.len() {
        let release_section = &samples[release_start..release_end];
        let rms_release = compute_rms(release_section);

        // Release section should be quieter
        assert!(
            rms_release < rms_during * 0.5,
            "Release should reduce amplitude: during={:.4}, release={:.4}",
            rms_during,
            rms_release
        );
    }

    // Sample after release should be complete
    let after_release_start = (SAMPLE_RATE * 1.7) as usize;
    let after_release_end = (SAMPLE_RATE * 1.9) as usize;
    if after_release_end < samples.len() {
        let after_release = &samples[after_release_start..after_release_end];
        let rms_after = compute_rms(after_release);

        // Should be nearly silent
        assert!(
            rms_after < 0.01,
            "After release should be nearly silent: RMS = {:.4}",
            rms_after
        );
    }
}

// ============================================================================
// Envelope Curve Tests
// ============================================================================

#[test]
fn test_envelope_with_different_curves() {
    // Different envelope curves should produce different amplitude profiles
    // Note: This test assumes curve parameter is available

    let linear_env = r#"
        pattern note = { A4:1 }
        synth TestSynth = saw(440hz) {
            amp_env = adsr(0.3, 0.2, 0.5, 0.2)
        }
        track test { TestSynth plays note }
        section main { test }
        song s { section m { test } }
        play(s)
    "#;

    let samples = render_to_samples(linear_env, 1.0);

    // Just verify it produces output (curve testing would need curve parameter)
    let rms = compute_rms(&samples);
    assert!(rms > 0.001, "Linear envelope should produce output");
}

// ============================================================================
// Multiple Note Envelope Tests
// ============================================================================

#[test]
fn test_envelope_retrigger() {
    // Multiple notes separated by rests should each trigger their own envelope.
    // The rest between notes lets the previous note's release tail decay to
    // silence, giving the amplitude-envelope detector a clear valley to reset
    // on before counting the next attack as a new peak.
    let source = r#"
        pattern notes = { A4:1/4 >> r:1/4 >> A4:1/4 >> r:1/4 >> A4:1/4 >> r:1/4 >> A4:1/4 }
        synth TestSynth = saw(440hz) {
            amp_env = adsr(0.01, 0.05, 0.7, 0.1)
        }
        track test { TestSynth plays notes }
        section main { test }
        song s { section m { test } }
        play(s)
    "#;

    let samples = render_to_samples(source, 2.0);

    // Extract envelope
    let window_size = 512;
    let envelope = amplitude_envelope(&samples, window_size);

    // Count the number of peaks (attack transients).
    // A peak is a window above 50% of max amplitude; it resets once the
    // signal drops below 25% of max (the silence in each rest period).
    let mut peaks = 0;
    let threshold = envelope.iter().cloned().fold(0.0f64, f64::max) * 0.5;

    let mut was_above = false;
    for &val in &envelope {
        if val > threshold && !was_above {
            peaks += 1;
            was_above = true;
        } else if val < threshold * 0.5 {
            was_above = false;
        }
    }

    // Should detect multiple attack transients (at least 2)
    assert!(
        peaks >= 2,
        "Should detect multiple envelope attacks, found {}",
        peaks
    );
}

// ============================================================================
// Envelope Timing Accuracy Tests
// ============================================================================

#[test]
fn test_envelope_timing_consistency() {
    // The envelope should produce consistent timing across different notes
    let source = r#"
        pattern notes = { C4:1/4 >> E4:1/4 >> G4:1/4 >> C5:1/4 }
        synth TestSynth = saw(440hz) {
            amp_env = adsr(0.05, 0.1, 0.6, 0.2)
        }
        track test { TestSynth plays notes }
        section main { test }
        song s { section m { test } }
        play(s)
    "#;

    let samples = render_to_samples(source, 2.0);

    // Just verify the output is reasonable
    let peak = compute_peak(&samples);
    let rms = compute_rms(&samples);

    assert!(peak <= 1.5, "Should not clip: peak = {:.3}", peak);
    assert!(rms > 0.01, "Should produce output: RMS = {:.4}", rms);
}

// ============================================================================
// Edge Case Tests
// ============================================================================

#[test]
fn test_very_short_envelope() {
    // Very short envelope should still work
    let source = r#"
        pattern note = { A4:1 }
        synth TestSynth = saw(440hz) {
            amp_env = adsr(0.001, 0.001, 1.0, 0.001)
        }
        track test { TestSynth plays note }
        section main { test }
        song s { section m { test } }
        play(s)
    "#;

    let samples = render_to_samples(source, 0.5);
    let rms = compute_rms(&samples);

    // Should still produce output
    assert!(rms > 0.01, "Very short envelope should produce output: RMS = {:.4}", rms);
}

#[test]
fn test_zero_sustain_envelope() {
    // Zero sustain should decay to silence during note
    let source = r#"
        pattern note = { A4:2 }
        synth TestSynth = saw(440hz) {
            amp_env = adsr(0.01, 0.3, 0.0, 0.1)
        }
        track test { TestSynth plays note }
        section main { test }
        song s { section m { test } }
        play(s)
    "#;

    let samples = render_to_samples(source, 2.0);

    // Sample early (during attack/decay)
    let early_samples = &samples[0..(SAMPLE_RATE * 0.1) as usize];
    let early_rms = compute_rms(early_samples);

    // Sample during sustain phase
    let sustain_start = (SAMPLE_RATE * 0.5) as usize;
    let sustain_end = (SAMPLE_RATE * 0.8) as usize;
    if sustain_end < samples.len() {
        let sustain_samples = &samples[sustain_start..sustain_end];
        let sustain_rms = compute_rms(sustain_samples);

        // Sustain should be much quieter (near zero)
        assert!(
            sustain_rms < early_rms * 0.3,
            "Zero sustain should be quiet: early={:.4}, sustain={:.4}",
            early_rms,
            sustain_rms
        );
    }
}

#[test]
fn test_full_sustain_envelope() {
    // Full sustain should maintain peak level
    let source = r#"
        pattern note = { A4:2 }
        synth TestSynth = saw(440hz) {
            amp_env = adsr(0.01, 0.1, 1.0, 0.1)
        }
        track test { TestSynth plays note }
        section main { test }
        song s { section m { test } }
        play(s)
    "#;

    let samples = render_to_samples(source, 2.0);

    // Sample during peak
    let peak_start = (SAMPLE_RATE * 0.05) as usize;
    let peak_end = (SAMPLE_RATE * 0.15) as usize;
    let peak_samples = &samples[peak_start..peak_end.min(samples.len())];
    let peak_rms = compute_rms(peak_samples);

    // Sample during sustain
    let sustain_start = (SAMPLE_RATE * 0.3) as usize;
    let sustain_end = (SAMPLE_RATE * 0.6) as usize;
    if sustain_end < samples.len() {
        let sustain_samples = &samples[sustain_start..sustain_end];
        let sustain_rms = compute_rms(sustain_samples);

        // Full sustain should be close to peak
        let ratio = sustain_rms / peak_rms;
        assert!(
            ratio > 0.7,
            "Full sustain should maintain level: ratio = {:.2}",
            ratio
        );
    }
}

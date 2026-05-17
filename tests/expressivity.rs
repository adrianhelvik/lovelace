//! Tests for pattern-expression language features:
//!   1. Pattern reference expansion (concatenation of named patterns)
//!   2. Pattern repetition operator (`*`)
//!   3. Per-note velocity dynamics
//!
//! These are integration tests — they exercise the full
//! parser → HIR → codegen → VM → audio pipeline.

use lovelace::{render_to_samples, RenderConfig};

fn render(source: &str, duration_secs: f64) -> Vec<f32> {
    let config = RenderConfig {
        sample_rate: 44100.0,
        channels: 1,
        duration_seconds: duration_secs,
        rng_seed: None,
    };
    render_to_samples(source, &config).expect("render should succeed")
}

fn rms(samples: &[f32]) -> f64 {
    if samples.is_empty() {
        return 0.0;
    }
    let sum_sq: f64 = samples.iter().map(|s| (*s as f64).powi(2)).sum();
    (sum_sq / samples.len() as f64).sqrt()
}

fn rms_window(samples: &[f32], sample_rate: f64, start_sec: f64, end_sec: f64) -> f64 {
    let start = (start_sec * sample_rate) as usize;
    let end = ((end_sec * sample_rate) as usize).min(samples.len());
    if start >= end {
        return 0.0;
    }
    rms(&samples[start..end])
}

// ============================================================================
// Pattern reference expansion (concatenation as named values)
// ============================================================================

/// A pattern that names another pattern via reference should inline that
/// pattern's events. Before the fix, references were silently dropped at
/// codegen and the rendered output was empty.
#[test]
fn pattern_reference_in_body_expands() {
    let source = r#"
        pattern beep = { C4:1/4 }
        pattern doubled = { beep >> beep }
        synth s = sine(440hz)
        track t { s plays doubled }
        section sec { t }
        song so { ctx tempo = 120; sec }
        play(so)
    "#;

    // At 120 BPM, a quarter note = 0.5s, so `doubled` lasts ~1s.
    let samples = render(source, 1.5);

    // Two notes means audible content in both halves of the window.
    // The second note retriggers the voice and may have lower amplitude
    // due to the envelope cycle — we just want clear evidence it's there.
    let early = rms_window(&samples, 44100.0, 0.05, 0.45);
    let late = rms_window(&samples, 44100.0, 0.55, 0.95);

    assert!(
        early > 0.01,
        "first inlined note should be audible (rms={})",
        early
    );
    assert!(
        late > 0.003,
        "second inlined note (from the reference) should be audible (rms={}). \
         If late RMS is near silence, pattern reference expansion has regressed.",
        late
    );
}

/// Direct cyclic references should produce a compile-time error, not a stack
/// overflow.
#[test]
fn cyclic_pattern_reference_errors() {
    // `a` references `b`, `b` references `a` — must not blow the stack.
    let source = r#"
        pattern a = { b }
        pattern b = { a }
        synth s = sine(440hz)
        track t { s plays a }
        section sec { t }
        song so { sec }
        play(so)
    "#;

    let config = RenderConfig {
        sample_rate: 44100.0,
        channels: 1,
        duration_seconds: 0.2,
        rng_seed: None,
    };
    let result = render_to_samples(source, &config);
    assert!(
        result.is_err(),
        "cyclic pattern reference should produce a compile error"
    );
    let err_msg = format!("{:?}", result.unwrap_err());
    assert!(
        err_msg.contains("cyclic"),
        "error message should mention cyclic reference, got: {}",
        err_msg
    );
}

// ============================================================================
// Pattern repetition operator (`*`)
// ============================================================================

/// `pattern x = beep * 3` should produce three notes end-to-end.
#[test]
fn pattern_repeat_inlines_copies() {
    let source = r#"
        pattern beep = { C4:1/4 }
        pattern triple = beep * 3
        synth s = sine(440hz)
        track t { s plays triple }
        section sec { t }
        song so { ctx tempo = 120; sec }
        play(so)
    "#;

    // 3 quarter notes at 120 BPM = 1.5s.
    let samples = render(source, 2.0);

    // Probe each quarter-note slot for audible content.
    let n1 = rms_window(&samples, 44100.0, 0.05, 0.45);
    let n2 = rms_window(&samples, 44100.0, 0.55, 0.95);
    let n3 = rms_window(&samples, 44100.0, 1.05, 1.45);

    assert!(n1 > 0.01, "first repeat copy should be audible (rms={})", n1);
    assert!(n2 > 0.003, "second repeat copy should be audible (rms={})", n2);
    assert!(n3 > 0.003, "third repeat copy should be audible (rms={})", n3);
}

/// Repetition binds tighter than `>>`: `A >> B * 2` = `A >> B >> B`,
/// NOT `(A >> B) * 2`.
#[test]
fn pattern_repeat_binds_tighter_than_sequence() {
    // Same melodic shape, two ways of writing it.
    let with_repeat = r#"
        pattern mel = { C4:1/4 >> E4:1/4 * 2 }
        synth s = sine(440hz)
        track t { s plays mel }
        section sec { t }
        song so { ctx tempo = 120; sec }
        play(so)
    "#;
    let expanded = r#"
        pattern mel = { C4:1/4 >> E4:1/4 >> E4:1/4 }
        synth s = sine(440hz)
        track t { s plays mel }
        section sec { t }
        song so { ctx tempo = 120; sec }
        play(so)
    "#;

    let a = render(with_repeat, 2.0);
    let b = render(expanded, 2.0);

    // Bytewise identical = repetition has the precedence we documented.
    assert_eq!(a.len(), b.len(), "render lengths must match");
    let max_diff = a
        .iter()
        .zip(b.iter())
        .map(|(x, y)| (*x - *y).abs())
        .fold(0.0_f32, f32::max);
    assert!(
        max_diff < 1e-6,
        "`A >> B * 2` should be byte-identical to `A >> B >> B` (max diff={})",
        max_diff
    );
}

/// `pattern x = (A >> B) * 2` should produce two copies of the sequence.
/// Tests that braces/parens around a sequence properly group it under `*`.
#[test]
fn pattern_repeat_on_block_repeats_sequence() {
    let source = r#"
        pattern pair = { C4:1/4 >> E4:1/4 }
        pattern doubled = pair * 2
        synth s = sine(440hz)
        track t { s plays doubled }
        section sec { t }
        song so { ctx tempo = 120; sec }
        play(so)
    "#;
    let unrolled = r#"
        pattern doubled = { C4:1/4 >> E4:1/4 >> C4:1/4 >> E4:1/4 }
        synth s = sine(440hz)
        track t { s plays doubled }
        section sec { t }
        song so { ctx tempo = 120; sec }
        play(so)
    "#;

    let a = render(source, 2.5);
    let b = render(unrolled, 2.5);

    assert_eq!(a.len(), b.len());
    let max_diff = a
        .iter()
        .zip(b.iter())
        .map(|(x, y)| (*x - *y).abs())
        .fold(0.0_f32, f32::max);
    assert!(
        max_diff < 1e-6,
        "`pair * 2` should equal manual unroll of two `pair`s (max diff={})",
        max_diff
    );
}

// ============================================================================
// Per-note velocity dynamics
// ============================================================================

/// A note with `(velocity: 0.3)` should render quieter than the same note
/// with `(velocity: 1.0)`. Confirms the AST→HIR→codegen→synth_voice chain
/// actually wires per-note dynamics through.
#[test]
fn per_note_velocity_scales_amplitude() {
    let loud = r#"
        pattern note = { C4:1/4(velocity: 1.0) }
        synth s = sine(440hz)
        track t { s plays note }
        section sec { t }
        song so { ctx tempo = 120; sec }
        play(so)
    "#;

    let quiet = r#"
        pattern note = { C4:1/4(velocity: 0.3) }
        synth s = sine(440hz)
        track t { s plays note }
        section sec { t }
        song so { ctx tempo = 120; sec }
        play(so)
    "#;

    let loud_samples = render(loud, 0.6);
    let quiet_samples = render(quiet, 0.6);

    let loud_rms = rms(&loud_samples);
    let quiet_rms = rms(&quiet_samples);

    assert!(loud_rms > 0.01, "loud note should be audible (rms={})", loud_rms);
    assert!(quiet_rms > 0.001, "quiet note should still be audible (rms={})", quiet_rms);
    assert!(
        loud_rms > quiet_rms * 2.0,
        "velocity 1.0 ({}) should be at least 2x velocity 0.3 ({})",
        loud_rms,
        quiet_rms
    );
}

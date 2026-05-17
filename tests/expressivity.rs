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
// Parameter automation (`ramp`)
// ============================================================================

/// Peak-amplitude proxy for brightness on a filtered-saw signal. A wide-open
/// filter passes the saw's sharp discontinuities and produces high peaks; a
/// closing filter smooths them. Peak tracks cutoff monotonically.
fn peak_abs(samples: &[f32]) -> f64 {
    samples.iter().map(|s| s.abs() as f64).fold(0.0_f64, f64::max)
}

/// `ramp(from, to, over)` connected to a lowpass cutoff changes the audio's
/// brightness over time. We compare two ramp speeds rendered through the
/// same filter chain: a fast ramp (cutoff fully open by ~50 ms) is much
/// brighter through the first ~0.5 s than a slow ramp (cutoff still nearly
/// closed at 30 s). Same notes, same synth, same filter — only the ramp
/// duration changes.
#[test]
fn ramp_sweeps_filter_cutoff() {
    let fast = r#"
        synth Test = saw(220hz) -> lpf_mod(0hz, ramp(200hz, 4000hz, 0.05), 1.0, 0.3)
        pattern note = { C4:1 }
        track t { Test plays note }
        section sec { t }
        song so { ctx tempo = 120; sec }
        play(so)
    "#;
    let slow = r#"
        synth Test = saw(220hz) -> lpf_mod(0hz, ramp(200hz, 4000hz, 30.0), 1.0, 0.3)
        pattern note = { C4:1 }
        track t { Test plays note }
        section sec { t }
        song so { ctx tempo = 120; sec }
        play(so)
    "#;

    let fast_samples = render(fast, 0.5);
    let slow_samples = render(slow, 0.5);

    let fast_brightness = peak_abs(&fast_samples);
    let slow_brightness = peak_abs(&slow_samples);

    assert!(
        fast_brightness > slow_brightness * 1.5,
        "fast ramp (open by 50ms) should be much brighter than slow ramp \
         (still closed at the 30s mark): fast={:.5}, slow={:.5}",
        fast_brightness,
        slow_brightness
    );
}

/// A ramp specified in bars scales with tempo: at 4× the BPM, `ramp(...,
/// 1bars)` finishes in a quarter the wall-clock time. Same source, different
/// `ctx tempo`. We sample only the first 100 ms in both renders (the slow-
/// tempo render is silent past that point because note duration also scales,
/// but the fast-tempo render has the filter much more open by 100 ms).
#[test]
fn ramp_bars_scale_with_tempo() {
    // At 480 BPM: 1bar = 0.5s, so by 100 ms the ramp is 20% open (cutoff ~960hz).
    // At  60 BPM: 1bar = 4s,   so by 100 ms the ramp is 2.5% open (cutoff ~295hz).
    let fast = r#"
        synth Test = saw(220hz) -> lpf_mod(0hz, ramp(200hz, 4000hz, 1bars), 1.0, 0.3)
        pattern note = { C4:1bars }
        track t { Test plays note }
        section sec { t }
        song so { ctx tempo = 480; sec }
        play(so)
    "#;
    let slow = r#"
        synth Test = saw(220hz) -> lpf_mod(0hz, ramp(200hz, 4000hz, 1bars), 1.0, 0.3)
        pattern note = { C4:1bars }
        track t { Test plays note }
        section sec { t }
        song so { ctx tempo = 60; sec }
        play(so)
    "#;

    let fast_samples = render(fast, 0.15);
    let slow_samples = render(slow, 0.15);

    // Compare only the audible window — first 100 ms — in both renders.
    let window = 0..((0.10 * 44100.0) as usize).min(fast_samples.len()).min(slow_samples.len());
    let fast_brightness = peak_abs(&fast_samples[window.clone()]);
    let slow_brightness = peak_abs(&slow_samples[window]);

    assert!(
        fast_brightness > slow_brightness * 1.3,
        "ramp in bars should scale with tempo (fast={:.5}, slow={:.5})",
        fast_brightness,
        slow_brightness
    );
}

// ============================================================================
// Duration units & codegen alignment
// ============================================================================

/// `1bar` (singular) should lex the same as `1bars`. `1beat`/`1beats` are
/// new units. Pre-α.6 the lexer only accepted plural `bars` and seconds.
#[test]
fn lexer_accepts_bar_beat_units() {
    // If any of these don't lex, the parser bails out before pattern
    // compilation and the render errors. So a successful render is the
    // assertion.
    let source = r#"
        synth s = sine(440hz)
        pattern p = { C4:1bar >> D4:1beat >> E4:2beats >> F4:1bars }
        track t { s plays p }
        section sec { t }
        song so { ctx tempo = 120; sec }
        play(so)
    "#;
    let _ = render(source, 0.2);
}

/// Pre-α.6, codegen interpreted `C4:2` as advancing the offset 1 beat while
/// the runtime played the note for 2 beats. So two consecutive `:2` notes
/// would overlap — the second voice triggered before the first finished.
/// After the fix, codegen agrees with the runtime: `:2` advances 2 beats.
///
/// Test: render `C4:2 >> D4:2` (4 beats total = 2s at 120 BPM) and verify
/// the audio runs for the full expected span, not 1s.
#[test]
fn integer_duration_offsets_match_runtime() {
    let source = r#"
        synth s = sine(440hz)
        pattern p = { C4:2 >> D4:2 }
        track t { s plays p }
        section sec { t }
        song so { ctx tempo = 120; sec }
        play(so)
    "#;
    let samples = render(source, 1.5);
    // The 2nd note starts at offset=2 beats = 1.0s at 120 BPM. If codegen
    // had erroneously placed the second note at offset=1 beat (0.5s), the
    // test render at 1.5s would have ~50% silence (note 2 ends at ~1s).
    // With the fix, note 2 is scheduled at offset 1.0s and runs through ~2s,
    // so substantial content is audible in the 0.6..1.4s window.
    let later = (0.6 * 44100.0) as usize..(1.4 * 44100.0) as usize;
    let later_rms = rms(&samples[later]);
    assert!(
        later_rms > 0.005,
        "with offset==duration, the 2nd note (offset 1s) should be audible \
         past 0.6s; rms={}",
        later_rms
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

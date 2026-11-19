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

fn positive_crossing_hz(samples: &[f32], sample_rate: f64, start_sec: f64, end_sec: f64) -> f64 {
    let start = (start_sec * sample_rate) as usize;
    let end = ((end_sec * sample_rate) as usize).min(samples.len());
    if start + 1 >= end {
        return 0.0;
    }
    let crossings = samples[start..end]
        .windows(2)
        .filter(|w| w[0] <= 0.0 && w[1] > 0.0)
        .count();
    crossings as f64 / ((end - start) as f64 / sample_rate)
}

#[test]
fn note_points_bend_returns_to_pitch_and_restarts_at_each_note() {
    for tempo in [60, 120] {
        let source = format!(
            r#"
            synth s = sine(@pitch)
            pattern base = {{ A4:1/2 |> bend(semitones: line {{ 0: 0, 0.2: 0, 0.3: 12, 0.6: 12, 0.7: 0, 1: 0 }}) }}
            pattern p = base * 2
            track t {{ s plays p }}
            section sec {{ t }}
            song so {{ ctx tempo = {tempo}; sec }}
            play(so)
        "#
        );
        let duration = 120.0 / tempo as f64;
        let samples = render(&source, duration * 2.0);
        for note in 0..2 {
            let start = note as f64 * duration;
            for (a, b, hz) in [
                (0.07, 0.17, 440.0),
                (0.36, 0.56, 880.0),
                (0.78, 0.94, 440.0),
            ] {
                let actual = positive_crossing_hz(
                    &samples,
                    44100.0,
                    start + a * duration,
                    start + b * duration,
                );
                assert!(
                    (actual - hz).abs() < 30.0,
                    "tempo={tempo}, note={note}, progress={a}: expected {hz}Hz, got {actual}Hz"
                );
            }
        }
    }
}

#[test]
fn note_points_vibrato_and_tremolo_depth_can_peak_and_return_to_zero() {
    let source = |expression: &str| {
        format!(
            r#"
        synth s = sine(@pitch)
        pattern p = {{ A4:1 {expression} }}
        track t {{ s plays p }}
        section sec {{ t }}
        song so {{ ctx tempo = 120; sec }}
        play(so)
    "#
        )
    };
    let dry = render(&source(""), 2.0);
    let tremolo = render(
        &source(
            "|> tremolo(rate: 10hz, depth: line { 0: 0, 0.2: 0, 0.3: 1, 0.6: 1, 0.7: 0, 1: 0 })",
        ),
        2.0,
    );
    let vibrato = render(
        &source(
            "|> vibrato(rate: 5hz, cents: line { 0: 0, 0.2: 0, 0.3: 300, 0.6: 300, 0.7: 0, 1: 0 })",
        ),
        2.0,
    );
    for (a, b) in [(0.1, 0.35), (1.5, 1.9)] {
        assert!(
            (rms_window(&tremolo, 44100.0, a, b) / rms_window(&dry, 44100.0, a, b) - 1.0).abs()
                < 0.02
        );
        assert!((positive_crossing_hz(&vibrato, 44100.0, a, b) - 440.0).abs() < 10.0);
    }
    assert!(rms_window(&tremolo, 44100.0, 0.7, 1.1) < rms_window(&dry, 44100.0, 0.7, 1.1) * 0.7);
    let low = positive_crossing_hz(&vibrato, 44100.0, 0.735, 0.765);
    let high = positive_crossing_hz(&vibrato, 44100.0, 0.835, 0.865);
    assert!(
        (high - low).abs() > 80.0,
        "interior vibrato depth must modulate pitch: {low}Hz, {high}Hz"
    );
}

#[test]
fn note_points_combine_and_survive_parallel_pattern_cloning() {
    let source = |pattern: &str| {
        format!(
            r#"
        const shape = line {{ 0: 0, 0.4: 7, 1: 0 }}
        synth s = sine(@pitch)
        pattern p = {pattern}
        track t {{ s plays p }}
        section sec {{ t }}
        song so {{ ctx tempo = 120; sec }}
        play(so)
    "#
        )
    };
    let gesture = "|> bend(semitones: shape, curve: \"ease_in\") |> vibrato(rate: 5hz, cents: line { 0: 0, 0.5: 50, 1: 0 }) |> tremolo(rate: 7hz, depth: line { 0: 0.1, 0.5: 0.7, 1: 0 })";
    let chord = render(&source(&format!("{{ [A4 E5]:1/2 {gesture} }}")), 1.0);
    let parallel = render(
        &source(&format!("{{ (A4:1/2 {gesture}) + (E5:1/2 {gesture}) }}")),
        1.0,
    );
    assert_eq!(
        chord, parallel,
        "each cloned voice must retain all three point envelopes"
    );
}

#[test]
fn note_local_bend_rises_over_the_note_lifetime() {
    let source = r#"
        synth s = sine(@pitch)
        pattern p = { A4:1/2 |> bend(semitones: 0..12, curve: "linear") }
        track t { s plays p }
        section sec { t }
        song so { ctx tempo = 120; sec }
        play(so)
    "#;
    let samples = render(source, 1.1);
    let early = positive_crossing_hz(&samples, 44100.0, 0.12, 0.28);
    let late = positive_crossing_hz(&samples, 44100.0, 0.78, 0.94);
    assert!(
        early > 400.0,
        "bend start should remain near A4, got {early:.1}Hz"
    );
    assert!(
        late > early * 1.55,
        "bend should rise materially: {early:.1}Hz -> {late:.1}Hz"
    );
}

#[test]
fn note_local_tremolo_depth_can_grow() {
    let source = r#"
        synth s = sine(@pitch)
        pattern p = { A4:1bars |> tremolo(rate: 1/8, depth: 0..1, curve: "linear") }
        track t { s plays p }
        section sec { t }
        song so { ctx tempo = 120; sec }
        play(so)
    "#;
    let samples = render(source, 2.0);
    let early = rms_window(&samples, 44100.0, 0.25, 0.45);
    let late = rms_window(&samples, 44100.0, 1.65, 1.85);
    assert!(
        early > late * 1.2,
        "growing tremolo should reduce late RMS: early={early:.5}, late={late:.5}"
    );
}

#[test]
fn note_local_vibrato_is_true_voice_pitch_modulation() {
    let dry = render(
        r#"
        synth s = sine(@pitch)
        pattern p = { A4:1/2 }
        track t { s plays p }
        section sec { t }
        song so { ctx tempo = 120; sec }
        play(so)
        "#,
        1.0,
    );
    let expressive = render(
        r#"
        synth s = sine(@pitch)
        pattern p = { A4:1/2 |> vibrato(rate: 6hz, cents: 0..80, curve: "ease_in") }
        track t { s plays p }
        section sec { t }
        song so { ctx tempo = 120; sec }
        play(so)
        "#,
        1.0,
    );
    let mean_difference = dry
        .iter()
        .zip(&expressive)
        .map(|(a, b)| (*a as f64 - *b as f64).abs())
        .sum::<f64>()
        / dry.len().min(expressive.len()) as f64;
    assert!(
        mean_difference > 0.01,
        "voice-local vibrato must change oscillator pitch, diff={mean_difference:.6}"
    );
}

#[test]
fn grouped_expression_stays_on_exactly_one_note() {
    let source = r#"
        synth s = sine(@pitch)
        pattern p = { (A4:1/4 |> bend(semitones: 0..12)) >> A4:1/4 }
        track t { s plays p }
        section sec { t }
        song so { ctx tempo = 120; sec }
        play(so)
    "#;
    let samples = render(source, 1.0);
    let first_late = positive_crossing_hz(&samples, 44100.0, 0.35, 0.47);
    let second_early = positive_crossing_hz(&samples, 44100.0, 0.58, 0.72);
    assert!(first_late > 700.0, "first note should bend upward, got {first_late:.1}Hz");
    assert!(
        (second_early - 440.0).abs() < 35.0,
        "following note must remain dry, got {second_early:.1}Hz"
    );
}

#[test]
fn note_expression_composes_with_pattern_transforms_and_constants() {
    let source = r#"
        const OCTAVE = 12
        const BEND_TOP = 7
        synth s = sine(@pitch)
        pattern base = { A4:1/2 }
        pattern p = base |> transpose(OCTAVE) |> bend(semitones: 0..BEND_TOP, curve: "linear")
        track t { s plays p }
        section sec { t }
        song so { ctx tempo = 120; sec }
        play(so)
    "#;
    let samples = render(source, 1.0);
    let early = positive_crossing_hz(&samples, 44100.0, 0.10, 0.24);
    let late = positive_crossing_hz(&samples, 44100.0, 0.78, 0.92);
    assert!(early > 820.0, "transpose must survive beside expression, got {early:.1}Hz");
    assert!(late > early * 1.3, "constant-driven bend must still rise: {early:.1} -> {late:.1}Hz");
}

#[test]
fn beat_synced_expression_retains_section_tempo() {
    let section_override = r#"
        synth s = sine(@pitch)
        pattern p = { A4:1 |> tremolo(rate: 1/4, depth: 1..1) }
        track t { s plays p }
        section sec { ctx tempo = 60; t }
        song so { ctx tempo = 120; sec }
        play(so)
    "#;
    let song_tempo = r#"
        synth s = sine(@pitch)
        pattern p = { A4:1 |> tremolo(rate: 1/4, depth: 1..1) }
        track t { s plays p }
        section sec { t }
        song so { ctx tempo = 60; sec }
        play(so)
    "#;
    assert_eq!(
        render(section_override, 2.0),
        render(song_tempo, 2.0),
        "a beat-synced voice must use the tempo active when its section was scheduled"
    );
}

#[test]
fn drum_voice_path_honours_note_expression() {
    let dry = render(
        r#"
        pattern p = { C2:1/4 }
        track t { kick(0.5) plays p }
        section sec { t }
        song so { ctx tempo = 120; sec }
        play(so)
        "#,
        0.5,
    );
    let expressive = render(
        r#"
        pattern p = { C2:1/4 |> bend(semitones: 0..12) |> tremolo(rate: 8hz, depth: 1..1) }
        track t { kick(0.5) plays p }
        section sec { t }
        song so { ctx tempo = 120; sec }
        play(so)
        "#,
        0.5,
    );
    let difference = dry
        .iter()
        .zip(&expressive)
        .map(|(a, b)| (*a as f64 - *b as f64).abs())
        .sum::<f64>()
        / dry.len().min(expressive.len()) as f64;
    assert!(difference > 0.001, "drum/legacy voices must honor expression, diff={difference:.6}");
}

#[test]
fn filter_key_tracking_named_args_match_positional_form() {
    let positional = r#"
        synth s = saw(@pitch) -> lpf(500hz, 0.2, 1.0, C4)
        pattern p = { C5:1/4 }
        track t { s plays p }
        section sec { t }
        song so { ctx tempo = 120; sec }
        play(so)
    "#;
    let named = r#"
        synth s = saw(@pitch) -> lpf(500hz, root: C4, keytrack: 1.0, res: 0.2)
        pattern p = { C5:1/4 }
        track t { s plays p }
        section sec { t }
        song so { ctx tempo = 120; sec }
        play(so)
    "#;

    let a = render(positional, 0.75);
    let b = render(named, 0.75);
    assert_eq!(a, b, "named key-tracking args must map to the same native slots");
    assert!(rms(&a) > 0.001, "key-tracked filter render should be audible");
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

/// `exp_out` settles much faster than linear: at t=0.1 (in a 1 s ramp),
/// linear is 10 % open and exp_out is ~63 % open. The audio rendered
/// through exp_out is audibly brighter through the early window.
#[test]
fn ramp_ease_exp_out_settles_faster_than_linear() {
    let linear = r#"
        synth Test = saw(220hz) -> lpf_mod(0hz, ramp(200hz, 4000hz, 1.0, "linear"), 1.0, 0.3)
        pattern note = { C4:1 }
        track t { Test plays note }
        section sec { t }
        song so { ctx tempo = 120; sec }
        play(so)
    "#;
    let exp_out = r#"
        synth Test = saw(220hz) -> lpf_mod(0hz, ramp(200hz, 4000hz, 1.0, "exp_out"), 1.0, 0.3)
        pattern note = { C4:1 }
        track t { Test plays note }
        section sec { t }
        song so { ctx tempo = 120; sec }
        play(so)
    "#;

    let linear_samples = render(linear, 0.5);
    let exp_out_samples = render(exp_out, 0.5);

    // Peak from 50 to 100 ms, after the voice's default 50 ms decay, so the
    // envelope's own peak does not hide the filter. At t=0.1:
    //   linear cutoff ≈ 580 Hz, exp_out cutoff ≈ 2600 Hz.
    // Peak is a cleaner signal than RMS here: RMS is muddied by the
    // resonance bump that sweeps through harmonics on the slower linear
    // curve. The brightest saw discontinuities only escape the filter
    // when cutoff is high, so peak tracks "is it open" monotonically.
    let window = (0.05 * 44100.0) as usize..(0.10 * 44100.0) as usize;
    let linear_peak = peak_abs(&linear_samples[window.clone()]);
    let exp_out_peak = peak_abs(&exp_out_samples[window]);

    assert!(
        exp_out_peak > linear_peak * 1.15,
        "exp_out should reach the open state sooner than linear \
         (linear peak={:.5}, exp_out peak={:.5})",
        linear_peak,
        exp_out_peak
    );
}

/// `hpf_mod` with a closing ramp on cutoff: the highpass starts wide open
/// and gradually shuts low frequencies out. Late window is brighter (more
/// HF) than early window.
#[test]
fn hpf_mod_accepts_ramp() {
    // Start cutoff = 0Hz (everything passes); ramp pushes it to 8000Hz
    // (only high content survives). Saw at 220Hz: by end of ramp the
    // fundamental and low harmonics are gone.
    let source = r#"
        synth Test = saw(220hz) -> hpf_mod(0hz, ramp(0hz, 8000hz, 0.5), 1.0, 0.3)
        pattern note = { C4:1 }
        track t { Test plays note }
        section sec { t }
        song so { ctx tempo = 120; sec }
        play(so)
    "#;
    let samples = render(source, 0.5);

    let early = (0.02 * 44100.0) as usize..(0.10 * 44100.0) as usize;
    let late = (0.40 * 44100.0) as usize..(0.48 * 44100.0) as usize;
    let early_rms = rms(&samples[early]);
    let late_rms = rms(&samples[late]);

    // Highpass closing → much less signal in the late window.
    assert!(
        early_rms > late_rms * 3.0,
        "hpf_mod closing should leave much less signal late \
         (early RMS={:.5}, late RMS={:.5})",
        early_rms,
        late_rms
    );
}

/// `bpf_mod` sweeping its center frequency. We render with a low center
/// (~200Hz, near the saw fundamental) vs a high center (~3000Hz, picking
/// out a higher harmonic). Both renders should produce sound, but the
/// spectral content differs.
#[test]
fn bpf_mod_accepts_ramp() {
    let source = r#"
        synth Test = saw(220hz) -> bpf_mod(220hz, ramp(0hz, 3000hz, 0.4), 1.0, 4.0)
        pattern note = { C4:1 }
        track t { Test plays note }
        section sec { t }
        song so { ctx tempo = 120; sec }
        play(so)
    "#;
    let samples = render(source, 0.5);
    // Just confirm it renders without silence (full silence would mean
    // the bpf_mod wiring failed). Spectral detail is hard to check
    // without FFT — the unit-test sweep verifies the curve math.
    let total_rms = rms(&samples);
    assert!(
        total_rms > 0.005,
        "bpf_mod should produce audible output (rms={})",
        total_rms
    );
}

/// `drive_mod` sweeping the drive amount. We verify the wrapper wires audio
/// through (not silent) and that the ramped version differs from a static
/// baseline — proving the modulation actually affects audio.
#[test]
fn drive_mod_accepts_ramp() {
    let ramped = r#"
        synth Test = sine(220hz) -> drive_mod(0.0, ramp(0.0, 30.0, 0.5), 1.0)
        pattern note = { C4:1 }
        track t { Test plays note }
        section sec { t }
        song so { ctx tempo = 120; sec }
        play(so)
    "#;
    // Static: depth=0 means the ramp has no effect, drive amount stays at 0
    // (transparent — no saturation). Late RMS should be lower than the
    // ramped version's late RMS, because saturation lifts RMS toward 1.0
    // (sine→square via tanh — see fx.rs Drive::process).
    let static_zero = r#"
        synth Test = sine(220hz) -> drive_mod(0.0, ramp(0.0, 30.0, 0.5), 0.0)
        pattern note = { C4:1 }
        track t { Test plays note }
        section sec { t }
        song so { ctx tempo = 120; sec }
        play(so)
    "#;

    let ramped_samples = render(ramped, 0.5);
    let static_samples = render(static_zero, 0.5);

    // Late window — by then drive has ramped up to ~10 (clamp ceiling).
    let late = (0.40 * 44100.0) as usize..(0.48 * 44100.0) as usize;
    let ramped_rms = rms(&ramped_samples[late.clone()]);
    let static_rms = rms(&static_samples[late]);

    assert!(
        ramped_rms > 0.005,
        "drive_mod must produce audible output (rms={})",
        ramped_rms
    );
    assert!(
        ramped_rms > static_rms * 1.1,
        "drive_mod with depth=1 (active ramp) should sound different from \
         depth=0 (no modulation): ramped={:.5}, static={:.5}",
        ramped_rms,
        static_rms
    );
}

/// Conversely, `ease_in` lags linear in the early window — quadratic,
/// so progress at t=0.15 (with a 1 s ramp) is only 2.25 % vs linear's 15 %.
#[test]
fn ramp_ease_in_lags_linear() {
    let linear = r#"
        synth Test = saw(220hz) -> lpf_mod(0hz, ramp(200hz, 4000hz, 1.0, "linear"), 1.0, 0.3)
        pattern note = { C4:1 }
        track t { Test plays note }
        section sec { t }
        song so { ctx tempo = 120; sec }
        play(so)
    "#;
    let ease_in = r#"
        synth Test = saw(220hz) -> lpf_mod(0hz, ramp(200hz, 4000hz, 1.0, "ease_in"), 1.0, 0.3)
        pattern note = { C4:1 }
        track t { Test plays note }
        section sec { t }
        song so { ctx tempo = 120; sec }
        play(so)
    "#;

    let linear_samples = render(linear, 0.5);
    let ease_in_samples = render(ease_in, 0.5);

    // Peak window — same rationale as exp_out test above.
    let window = 0..(0.30 * 44100.0) as usize;
    let linear_peak = peak_abs(&linear_samples[window.clone()]);
    let ease_in_peak = peak_abs(&ease_in_samples[window]);

    assert!(
        linear_peak > ease_in_peak * 1.15,
        "linear ramp should lead ease_in in the early window \
         (linear peak={:.5}, ease_in peak={:.5})",
        linear_peak,
        ease_in_peak
    );
}

// ============================================================================
// Pattern fade transforms
// ============================================================================

/// `|> fade_in(duration)` scales each note's velocity by `min(1, offset/duration)`.
/// Notes in the fade window play quieter; notes past it play full strength.
/// We render a 4-note pattern with fade_in(2beats) and verify the early notes
/// are quieter than the late notes.
#[test]
fn fade_in_dims_early_notes() {
    // 4 quarter notes at 120 BPM = 0.5 s each. Notes at offsets 0, 1, 2, 3.
    // With fade_in(2beats): scales = 0, 0.5, 1.0, 1.0.
    // So note 1 is fully silent (vel=0), note 2 half, notes 3-4 full.
    //
    // Note: pipeline transforms inside `pattern X = a |> t` are dropped at
    // codegen (compile_pattern_element::Transform is currently a no-op).
    // The Transform is honoured when applied at the track level — at
    // runtime the Arrow/Pipe opcode dispatches through apply_pattern_transform.
    let faded = r#"
        pattern raw = { C4:4 >> D4:4 >> E4:4 >> F4:4 }
        synth Test = sine(440hz)
        track t { Test plays (raw |> fade_in(2beats)) }
        section sec { t }
        song so { ctx tempo = 120; sec }
        play(so)
    "#;
    let plain = r#"
        pattern raw = { C4:4 >> D4:4 >> E4:4 >> F4:4 }
        synth Test = sine(440hz)
        track t { Test plays raw }
        section sec { t }
        song so { ctx tempo = 120; sec }
        play(so)
    "#;

    let faded_samples = render(faded, 2.0);
    let plain_samples = render(plain, 2.0);

    // Note 1 lives in [0.0, 0.5]; under fade_in its velocity is 0, so it
    // should be ~silent. Note 4 (offset 3 beats = 1.5 s) should be full
    // velocity — same loudness as the plain version.
    let note1 = (0.05 * 44100.0) as usize..(0.45 * 44100.0) as usize;
    let note4 = (1.55 * 44100.0) as usize..(1.95 * 44100.0) as usize;

    let faded_note1 = rms(&faded_samples[note1.clone()]);
    let plain_note1 = rms(&plain_samples[note1]);
    let faded_note4 = rms(&faded_samples[note4.clone()]);
    let plain_note4 = rms(&plain_samples[note4]);

    assert!(
        plain_note1 > faded_note1 * 4.0,
        "plain note 1 should be much louder than faded note 1 \
         (plain={:.5}, faded={:.5})",
        plain_note1,
        faded_note1
    );
    // Note 4 at fade scale 1.0 should match plain to within 10 %.
    let ratio = (faded_note4 / plain_note4).abs();
    assert!(
        (ratio - 1.0).abs() < 0.10,
        "note 4 (past fade window) should match plain (faded/plain ratio={:.3})",
        ratio
    );
}

/// As of α.11 codegen, `pattern X = a |> t` produces the transformed pattern
/// at top level. Verify by declaring the fade-in pattern at decl level and
/// playing it through a track (no inline track-level pipe).
#[test]
fn fade_in_works_in_pattern_decl() {
    let faded = r#"
        pattern raw = { C4:4 >> D4:4 >> E4:4 >> F4:4 }
        pattern build = raw |> fade_in(2beats)
        synth Test = sine(440hz)
        track t { Test plays build }
        section sec { t }
        song so { ctx tempo = 120; sec }
        play(so)
    "#;
    let plain = r#"
        pattern raw = { C4:4 >> D4:4 >> E4:4 >> F4:4 }
        synth Test = sine(440hz)
        track t { Test plays raw }
        section sec { t }
        song so { ctx tempo = 120; sec }
        play(so)
    "#;

    let faded_samples = render(faded, 2.0);
    let plain_samples = render(plain, 2.0);

    let note1 = (0.05 * 44100.0) as usize..(0.45 * 44100.0) as usize;
    let faded_note1 = rms(&faded_samples[note1.clone()]);
    let plain_note1 = rms(&plain_samples[note1]);

    assert!(
        plain_note1 > faded_note1 * 4.0,
        "fade_in in pattern decl should silence note 1 \
         (plain={:.5}, faded={:.5})",
        plain_note1,
        faded_note1
    );
}

/// `|> fade_out(duration)` is the mirror: notes within `duration` of the end
/// are dimmed. The same 4-note pattern faded out over 2 beats should leave
/// notes 1-2 full strength and notes 3-4 dimmed/silent.
#[test]
fn fade_out_dims_late_notes() {
    let faded = r#"
        pattern raw = { C4:4 >> D4:4 >> E4:4 >> F4:4 }
        synth Test = sine(440hz)
        track t { Test plays (raw |> fade_out(2beats)) }
        section sec { t }
        song so { ctx tempo = 120; sec }
        play(so)
    "#;
    let plain = r#"
        pattern raw = { C4:4 >> D4:4 >> E4:4 >> F4:4 }
        synth Test = sine(440hz)
        track t { Test plays raw }
        section sec { t }
        song so { ctx tempo = 120; sec }
        play(so)
    "#;

    let faded_samples = render(faded, 2.0);
    let plain_samples = render(plain, 2.0);

    // Pattern end = 4 beats. With fade_out(2beats):
    //   note 1 (offset 0) → distance=4, scale=1.0 (full)
    //   note 4 (offset 3) → distance=1, scale=0.5
    //   note 4's actual scale lands at 0.5, audibly dimmer.
    // We assert plain note4 > faded note4.
    let note4 = (1.55 * 44100.0) as usize..(1.95 * 44100.0) as usize;
    let plain_note4 = rms(&plain_samples[note4.clone()]);
    let faded_note4 = rms(&faded_samples[note4]);

    assert!(
        plain_note4 > faded_note4 * 1.5,
        "plain note 4 should be louder than faded note 4 \
         (plain={:.5}, faded={:.5})",
        plain_note4,
        faded_note4
    );
}

// ============================================================================
// `len(pattern)` introspection
// ============================================================================

/// `len(pattern)` returns the pattern's total length in beats as a Float.
/// We exercise it by piping the result into `ramp` as the `over` argument
/// — the ramp completes exactly when the source pattern ends.
///
/// Verification: a long pattern means the ramp opens slowly, so audio is
/// dimmer at a given probe time than for a short pattern that ramps quickly.
#[test]
fn len_of_pattern_can_size_a_ramp() {
    // Long pattern: 4 bars × 4 beats = 16 beats = 8 s @ 120 BPM.
    let long_source = r#"
        pattern reference = { C4:1 * 16 }
        synth Test = saw(220hz) -> lpf_mod(0hz, ramp(200hz, 4000hz, len(reference)), 1.0, 0.3)
        pattern note = { C4:1 }
        track t { Test plays note }
        section sec { t }
        song so { ctx tempo = 120; sec }
        play(so)
    "#;
    // Short pattern: 1 quarter note = 1 beat = 0.5 s.
    let short_source = r#"
        pattern reference = { C4:1 }
        synth Test = saw(220hz) -> lpf_mod(0hz, ramp(200hz, 4000hz, len(reference)), 1.0, 0.3)
        pattern note = { C4:1 }
        track t { Test plays note }
        section sec { t }
        song so { ctx tempo = 120; sec }
        play(so)
    "#;

    let long_samples = render(long_source, 0.5);
    let short_samples = render(short_source, 0.5);

    // Window 0.30..0.45 s. At this point:
    //   long ramp (over 8 s):    ~5 % open → cutoff ~390 Hz, mostly closed
    //   short ramp (over 0.5 s): ~75 % open → cutoff ~3050 Hz, mostly open
    let window = (0.30 * 44100.0) as usize..(0.45 * 44100.0) as usize;
    let long_peak = peak_abs(&long_samples[window.clone()]);
    let short_peak = peak_abs(&short_samples[window]);

    assert!(
        short_peak > long_peak * 1.4,
        "len(short_pattern) should produce a faster ramp than len(long_pattern) \
         (long peak={:.5}, short peak={:.5})",
        long_peak,
        short_peak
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

/// Amplitude-independent brightness proxy: RMS of the first difference over RMS
/// of the signal. A high-pass-ish ratio, so a brighter (more open) tone scores
/// higher regardless of how loud it is — which matters here because velocity
/// also scales amplitude.
fn brightness(samples: &[f32]) -> f64 {
    if samples.len() < 2 {
        return 0.0;
    }
    let diff: Vec<f32> = samples.windows(2).map(|w| w[1] - w[0]).collect();
    rms(&diff) / rms(samples).max(1e-9)
}

/// A `lpf_vel(base, depth, res)` filter must make a harder-struck note brighter:
/// the cutoff opens to `base + velocity * depth` at note-on. This is the
/// per-note velocity→timbre route (the Avicii "play it harder, it opens up"
/// expressivity), wired end to end through the synth voice.
#[test]
fn lpf_vel_makes_louder_notes_brighter() {
    let prog = |vel: &str| {
        format!(
            r#"
            pattern note = {{ C4:1/4(velocity: {vel}) }}
            synth s = saw(@pitch) -> lpf_vel(300hz, 6000hz, 0.3)
            track t {{ s plays note }}
            section sec {{ t }}
            song so {{ ctx tempo = 120; sec }}
            play(so)
        "#
        )
    };

    let loud = render(&prog("1.0"), 0.5);
    let quiet = render(&prog("0.2"), 0.5);

    let loud_b = brightness(&loud);
    let quiet_b = brightness(&quiet);

    assert!(
        loud_b > quiet_b * 1.5,
        "velocity 1.0 should open the filter brighter ({}) than velocity 0.2 ({})",
        loud_b,
        quiet_b
    );
}

/// A `lpf_env(base, depth, res)` filter must follow the amp envelope: with a
/// fixed `base` of 300 Hz it should spend most of the note far brighter than a
/// plain `lpf(300hz)`, because the envelope opens the cutoff toward
/// `base + depth`. This is the "plucky / breathing" filter sweep.
#[test]
fn lpf_env_opens_the_filter_over_the_note() {
    let with_env = r#"
        pattern note = { C4:1(velocity: 0.9) }
        synth s = saw(@pitch) -> lpf_env(300hz, 7000hz, 0.3) -> adsr(0.05, 0.1, 0.9, 0.2)
        track t { s plays note }
        section sec { t }
        song so { ctx tempo = 120; sec }
        play(so)
    "#;
    let fixed = r#"
        pattern note = { C4:1(velocity: 0.9) }
        synth s = saw(@pitch) -> lpf(300hz, 0.3) -> adsr(0.05, 0.1, 0.9, 0.2)
        track t { s plays note }
        section sec { t }
        song so { ctx tempo = 120; sec }
        play(so)
    "#;

    let env_b = brightness(&render(with_env, 0.6));
    let fixed_b = brightness(&render(fixed, 0.6));
    assert!(
        env_b > fixed_b * 1.5,
        "envelope-opened filter should be much brighter than a fixed lpf(300hz): env={}, fixed={}",
        env_b,
        fixed_b
    );
}

// ============================================================================
// Sprint 580: per-note @velocity expression modulation (no dedicated native)
// ============================================================================

/// `lpf(500 + @velocity * 4000)` must behave exactly like `lpf_vel(500, 4000)`:
/// the affine `@velocity` term in the cutoff expression is threaded through the
/// VM as a NoteParam and wired into the filter's per-note vel_depth, so a harder
/// note opens the cutoff — all without a dedicated `lpf_vel` native.
#[test]
fn velocity_expression_in_lpf_opens_the_cutoff() {
    let prog = |vel: &str| {
        format!(
            r#"
            pattern note = {{ C4:1/4(velocity: {vel}) }}
            synth s = saw(@pitch) -> lpf(500 + @velocity * 4000, 0.3)
            track t {{ s plays note }}
            section sec {{ t }}
            song so {{ ctx tempo = 120; sec }}
            play(so)
        "#
        )
    };

    let loud_b = brightness(&render(&prog("1.0"), 0.5));
    let quiet_b = brightness(&render(&prog("0.2"), 0.5));

    assert!(
        loud_b > quiet_b * 1.5,
        "velocity-expression cutoff should open brighter at vel 1.0 ({}) than 0.2 ({})",
        loud_b,
        quiet_b
    );
}

/// `amp(@velocity)` must scale amplitude per note: the velocity coefficient is
/// wired into a VelGain node whose gain is `velocity` at note-on. A louder note
/// is louder. (Note: the voice already applies its own velocity to the final
/// amp; the point here is that `amp(@velocity)` *additionally* works as a
/// general-mechanism param, not that it is the only amplitude route.)
#[test]
fn velocity_expression_in_amp_scales_amplitude() {
    let prog = |vel: &str| {
        format!(
            r#"
            pattern note = {{ C4:1/4(velocity: {vel}) }}
            synth s = saw(@pitch) -> amp(@velocity)
            track t {{ s plays note }}
            section sec {{ t }}
            song so {{ ctx tempo = 120; sec }}
            play(so)
        "#
        )
    };

    let loud = rms(&render(&prog("1.0"), 0.5));
    let quiet = rms(&render(&prog("0.3"), 0.5));

    assert!(
        loud > quiet * 1.5,
        "amp(@velocity) should make vel 1.0 ({}) markedly louder than vel 0.3 ({})",
        loud,
        quiet
    );
}

/// Regression: a constant cutoff expression with no `@velocity` must produce a
/// plain velocity-independent `lpf` — identical tone whether struck hard or soft.
/// This guards that the NoteParam machinery never leaks into constant params.
#[test]
fn constant_lpf_expression_is_velocity_independent() {
    let prog = |vel: &str| {
        format!(
            r#"
            pattern note = {{ C4:1/4(velocity: {vel}) }}
            synth s = saw(@pitch) -> lpf(500 + 1500, 0.3)
            track t {{ s plays note }}
            section sec {{ t }}
            song so {{ ctx tempo = 120; sec }}
            play(so)
        "#
        )
    };

    let loud_b = brightness(&render(&prog("1.0"), 0.5));
    let quiet_b = brightness(&render(&prog("0.2"), 0.5));

    assert!(
        (loud_b - quiet_b).abs() < quiet_b * 0.2,
        "constant lpf(2000) tone must not track velocity: loud={}, quiet={}",
        loud_b,
        quiet_b
    );
}

/// Regression: the dedicated `lpf_vel` native must keep working unchanged
/// alongside the new general expression path.
#[test]
fn lpf_vel_native_still_tracks_velocity() {
    let prog = |vel: &str| {
        format!(
            r#"
            pattern note = {{ C4:1/4(velocity: {vel}) }}
            synth s = saw(@pitch) -> lpf_vel(300hz, 6000hz, 0.3)
            track t {{ s plays note }}
            section sec {{ t }}
            song so {{ ctx tempo = 120; sec }}
            play(so)
        "#
        )
    };

    let loud_b = brightness(&render(&prog("1.0"), 0.5));
    let quiet_b = brightness(&render(&prog("0.2"), 0.5));

    assert!(
        loud_b > quiet_b * 1.5,
        "lpf_vel native should still open the filter: loud={}, quiet={}",
        loud_b,
        quiet_b
    );
}

/// The opt-in is real: a *plain* `lpf` must stay velocity-independent in tone
/// (only its amplitude changes), so existing patches are untouched.
#[test]
fn plain_lpf_tone_is_velocity_independent() {
    let prog = |vel: &str| {
        format!(
            r#"
            pattern note = {{ C4:1/4(velocity: {vel}) }}
            synth s = saw(@pitch) -> lpf(2000hz, 0.3)
            track t {{ s plays note }}
            section sec {{ t }}
            song so {{ ctx tempo = 120; sec }}
            play(so)
        "#
        )
    };

    let loud_b = brightness(&render(&prog("1.0"), 0.5));
    let quiet_b = brightness(&render(&prog("0.2"), 0.5));

    assert!(
        (loud_b - quiet_b).abs() < quiet_b * 0.2,
        "plain lpf tone must not track velocity: loud={}, quiet={}",
        loud_b,
        quiet_b
    );
}

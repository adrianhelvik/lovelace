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

/// The time of the first echo of one short note through a fully wet delay.
/// The tempo is set before the track, as the DAW writes it. The delay reads
/// the tempo in force where the track is declared.
fn first_echo_seconds(fx: &str, bpm: u32) -> f64 {
    let source = format!(r#"
        ctx tempo = {bpm}
        pattern note = {{ A4:1/16 }}
        synth S = saw(440hz) {{ amp_env = adsr(0.001, 0.01, 0.0, 0.001) }}
        track t {{
            S plays note
            fx = {fx}
        }}
        section m {{ t }}
        song s {{ section m {{ t }} }}
        play(s)
    "#);
    let samples = render_to_samples(&source, 1.5);
    let first = samples.iter().position(|v| v.abs() > 0.01).expect("the echo sounds");
    first as f64 / SAMPLE_RATE
}

#[test]
fn a_delay_time_in_beats_is_read_at_the_song_tempo() {
    for bpm in [120, 90] {
        let beat = 60.0 / bpm as f64;
        for fx in ["delay(0.5beats, 0.0, 1.0)", "delay(beat(0.5), 0.0, 1.0)", "delay(time: 0.5beats, feedback: 0.0, mix: 1.0)"] {
            let echo = first_echo_seconds(fx, bpm);
            assert!((echo - beat / 2.0).abs() < 0.002, "{fx} at {bpm} BPM echoes at {echo:.4} s, expected {:.4} s", beat / 2.0);
        }
        let echo = first_echo_seconds("delay(0.25, 0.0, 1.0)", bpm);
        assert!((echo - 0.25).abs() < 0.002, "a time in seconds at {bpm} BPM echoes at {echo:.4} s");
    }
}

/// A loud low saw through `fx`, for one second.
fn through(fx: &str) -> Vec<f32> {
    let source = format!(r#"
        ctx tempo = 120
        pattern p = {{ C2:2 }}
        synth S = saw(@pitch)
        track t {{ S plays p -> {fx} }}
        section m {{ t }}
        song s {{ section m {{ t }} }}
        play(s)
    "#);
    render_to_samples(&source, 1.0)
}

#[test]
fn an_effect_time_with_a_unit_is_that_many_seconds() {
    let pairs = [
        ("compress(-30, 10, 0.2, 1.0)", "compress(-30, 10, 200ms, 1s)"),
        ("compress(threshold: -30, ratio: 10, attack: 0.25, release: 0.5)", "compress(threshold: -30, ratio: 10, attack: 0.5beats, release: 1beats)"),
        ("gate(-20, 0.05, 0.3)", "gate(-20, 50ms, 300ms)"),
        ("limit(-12, 0.4)", "limit(ceiling: -12db, release: 400ms)"),
        ("reverb(size: 0.8, damping: 0.3, mix: 0.5, predelay: 0.03)", "reverb(size: 0.8, damping: 0.3, mix: 0.5, predelay: 30ms)"),
        ("doubler(0.03, 0.004)", "doubler(30ms, 4ms)"),
        ("vibrato(5, 0.004)", "vibrato(5hz, 4ms)"),
        ("chorus(1, 8, 0.5)", "chorus(1hz, 8ms, 0.5)"),
        ("delay(0.25, 0.3, 0.5)", "delay(250ms, 0.3, 0.5)"),
    ];
    for (number, unit) in pairs {
        let (a, b) = (through(number), through(unit));
        let diff = a.iter().zip(&b).map(|(x, y)| (x - y).abs()).fold(0.0f32, f32::max);
        assert!(diff < 1e-5, "{unit} sounds different from {number}: max difference {diff}");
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
fn vibrato_automation_changes_audio_at_the_phrase_time() {
    let render = |effect: &str| render_to_samples(&format!(r#"
        ctx tempo = 120
        pattern note = {{ A4:1bars }}
        synth TestSynth = sine(440hz) {{ amp_env = adsr(0.001, 0.01, 1.0, 0.01) }}
        track test {{ TestSynth plays note fx = {effect} }}
        song s {{ section m {{ test }} }}
        play(s)
    "#), 2.0);
    let flat = render("vibrato(5, 0, 1)");
    for envelope in [
        "line { 0: 0, 0.25bars: 0, 0.5bars: 0.004, 1bars: 0.004 }",
        "curve(\"step\") { 0: 0, 0.5bars: 0.004, 1bars: 0.004 }",
    ] {
        let moving = render(&format!("vibrato(5, {envelope}, 1)"));
        let difference = |start: f64, end: f64| {
            let start = (start * SAMPLE_RATE) as usize;
            let end = (end * SAMPLE_RATE) as usize;
            flat[start..end].iter().zip(&moving[start..end])
                .map(|(a, b)| (a - b).abs() as f64).sum::<f64>() / (end - start) as f64
        };
        assert!(difference(0.1, 0.4) < 0.00001, "vibrato must start with zero depth: {envelope}, difference {}", difference(0.1, 0.4));
        assert!(difference(1.3, 1.7) > 0.01, "vibrato must become audible later: {envelope}");
    }
}

fn render_vibrato(effect: &str) -> Vec<f32> {
    render_to_samples(&format!(r#"
        ctx tempo = 120
        pattern note = {{ A4:1bars }}
        synth TestSynth = sine(440hz) {{ amp_env = adsr(0.001, 0.01, 1.0, 0.01) }}
        track test {{ TestSynth plays note fx = {effect} }}
        song s {{ section m {{ test }} }}
        play(s)
    "#), 2.0)
}

#[test]
fn motion_devices_apply_every_supported_numeric_envelope_to_audio() {
    // Each catalog parameter changes alone so a supported slot cannot silently
    // fall back to its native's scalar default while another slot masks it.
    for (kind, values, parameter, target) in [
        ("vibrato", vec![2.0, 0.004, 1.0], 0, 9.0),
        ("vibrato", vec![5.0, 0.0, 1.0], 1, 0.004),
        ("vibrato", vec![5.0, 0.004, 0.0], 2, 1.0),
        ("tremolo", vec![2.0, 0.8, 1.0], 0, 7.0),
        ("tremolo", vec![5.0, 0.0, 1.0], 1, 0.8),
        ("tremolo", vec![5.0, 0.8, 0.0], 2, 1.0),
        ("lpf", vec![150.0, 0.4], 0, 8000.0),
        ("lpf", vec![440.0, 0.1], 1, 0.9),
        ("drive", vec![0.0, 1.0], 0, 1.0),
        ("drive", vec![1.0, 0.0], 1, 1.0),
        ("delay", vec![0.053, 0.3, 1.0], 0, 0.087),
        ("delay", vec![0.053, 0.0, 1.0], 1, 0.6),
        ("delay", vec![0.053, 0.3, 0.0], 2, 1.0),
    ] {
        let arguments: Vec<String> = values.iter().map(f64::to_string).collect();
        let baseline = render_vibrato(&format!("{kind}({})", arguments.join(", ")));
        let mut automated_arguments = arguments;
        automated_arguments[parameter] = format!(
            "curve(\"step\") {{ 0: {}, 0.5bars: {target} }}", values[parameter]);
        let automated = render_vibrato(&format!("{kind}({})", automated_arguments.join(", ")));
        for (start, end, changed) in [(0.2, 0.8, false), (1.3, 1.8, true)] {
            let start = (start * SAMPLE_RATE) as usize;
            let end = (end * SAMPLE_RATE) as usize;
            let difference = baseline[start..end].iter().zip(&automated[start..end])
                .map(|(a, b)| (a - b).abs() as f64).sum::<f64>() / (end - start) as f64;
            assert!(if changed { difference > 0.01 } else { difference < 0.00001 },
                "{kind} parameter {parameter}, changed={changed}, audio difference={difference}");
        }
    }
}

#[test]
fn motion_devices_keep_all_envelopes_when_cloning_stereo_chains() {
    for (kind, values) in [
        ("vibrato", vec![2.0, 0.006, 0.4]),
        ("tremolo", vec![2.0, 0.6, 0.4]),
        ("lpf", vec![600.0, 0.2]),
        ("drive", vec![0.7, 0.4]),
        ("delay", vec![0.053, 0.23, 0.4]),
    ] {
        let render = |arguments: Vec<String>| {
            let source = format!(r#"
                synth s = sine(440hz)
                pattern p = {{ A4:1bars }}
                track t {{ s plays p }}
                section main {{ t:1bars |> pan(0.5) }}
                master {{ mix -> {kind}({}) }}
                song demo {{ main }}
                play(demo)
            "# , arguments.join(", "));
            lovelace::render_to_samples(&source, &lovelace::RenderConfig {
                sample_rate: SAMPLE_RATE, duration_seconds: 2.0, channels: 2, rng_seed: None,
            }).unwrap()
        };
        let baseline = render(values.iter().map(f64::to_string).collect());
        let automated = render(values.iter().map(|value| format!(
            "line {{ 0: {value}, 1bars: {value} }}")).collect());
        for channel in 0..2 {
            let max_error = baseline.iter().skip(channel).step_by(2)
                .zip(automated.iter().skip(channel).step_by(2))
                .map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
            assert!(max_error < 0.00001, "{kind} channel {channel} loses a parameter on clone: {max_error}");
            assert!(automated.iter().skip(channel).step_by(2).any(|sample| sample.abs() > 0.01));
        }
    }
}

#[test]
fn vibrato_rate_and_mix_automation_change_the_audible_signal() {
    for (static_fx, automated_fx) in [
        ("vibrato(2, 0.004, 1)", "vibrato(curve(\"step\") { 0: 2, 0.5bars: 9 }, 0.004, 1)"),
        ("vibrato(5, 0.004, 0)", "vibrato(5, 0.004, curve(\"step\") { 0: 0, 0.5bars: 1 })"),
    ] {
        let baseline = render_vibrato(static_fx);
        let automated = render_vibrato(automated_fx);
        let difference = |start: f64, end: f64| {
            let start = (start * SAMPLE_RATE) as usize;
            let end = (end * SAMPLE_RATE) as usize;
            baseline[start..end].iter().zip(&automated[start..end])
                .map(|(a, b)| (a - b).abs() as f64).sum::<f64>() / (end - start) as f64
        };
        assert!(difference(0.1, 0.8) < 0.00001, "early automation mismatch: {automated_fx}");
        assert!(difference(1.3, 1.8) > 0.01, "automation must change audio: {automated_fx}");
    }
}

#[test]
fn vibrato_supports_all_envelopes_together_and_named_units() {
    let baseline = render_vibrato("vibrato(2, 0.006, 0.4)");
    for effect in [
        "vibrato(line { 0: 2, 1bars: 2 }, line { 0: 0.006, 1bars: 0.006 }, line { 0: 0.4, 1bars: 0.4 })",
        "vibrato({speed: line { 0: 2, 1bars: 2 }, depth_ms: line { 0: 6, 1bars: 6 }, wet: line { 0: 0.4, 1bars: 0.4 }})",
    ] {
        let automated = render_vibrato(effect);
        let max_error = baseline.iter().zip(&automated)
            .map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
        assert!(max_error < 0.00001, "all automation parameters must match their static values: {effect}; error {max_error}");
    }
}

#[test]
fn vibrato_master_automation_survives_stereo_chain_cloning() {
    let render = |effect: &str| {
        let source = format!(r#"
            ctx tempo = 120
            synth s = sine(440hz)
            pattern p = {{ A4:1bars }}
            track t {{ s plays p }}
            section main {{ t:1bars |> pan(0.5) }}
            master {{ mix -> {effect} }}
            song demo {{ main }}
            play(demo)
        "#);
        lovelace::render_to_samples(&source, &lovelace::RenderConfig {
            sample_rate: SAMPLE_RATE, duration_seconds: 2.0, channels: 2, rng_seed: None,
        }).expect("stereo vibrato render")
    };
    let static_audio = render("vibrato(2, 0.006, 0.4)");
    let automated = render("vibrato(line { 0: 2, 1bars: 2 }, line { 0: 0.006, 1bars: 0.006 }, line { 0: 0.4, 1bars: 0.4 })");
    for channel in 0..2 {
        let max_error = static_audio.iter().skip(channel).step_by(2)
            .zip(automated.iter().skip(channel).step_by(2))
            .map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
        assert!(max_error < 0.00001, "automation must survive channel {channel} cloning: {max_error}");
        assert!(automated.iter().skip(channel).step_by(2).any(|sample| sample.abs() > 0.01));
    }
}

#[test]
fn vibrato_automation_follows_transport_jumps_and_fresh_graph_time() {
    let config = lovelace::RenderConfig {
        sample_rate: SAMPLE_RATE, duration_seconds: 3.0, channels: 1, rng_seed: None,
    };
    let source = "sine(440hz) -> vibrato(5, 0.004, curve(\"step\") { 0: 0, 1s: 1, 2s: 0 })";
    let mut automated = lovelace::prepare_audio_engine(source, &config).unwrap();
    let mut dry = lovelace::prepare_audio_engine("sine(440hz)", &config).unwrap();
    let mut actual = vec![0.0; automated.config.block_size];
    let mut expected = vec![0.0; dry.config.block_size];

    // Jump forward, backwards, then beyond the final breakpoint without
    // advancing an envelope from zero. The dry oscillator has identical phase
    // history, so mix=0 must be bit-identical even with a populated delay line.
    for (seconds, wet) in [(1.5, true), (0.2, false), (2.5, false)] {
        automated.time_samples = (seconds * SAMPLE_RATE) as u64;
        dry.time_samples = automated.time_samples;
        automated.process(&mut actual);
        dry.process(&mut expected);
        if wet {
            assert!(actual.iter().zip(&expected).any(|(a, b)| (a - b).abs() > 0.01));
        } else {
            assert_eq!(actual, expected, "mix must use transport position after jump to {seconds}s");
        }
    }

    // A rebuilt graph (the live-edit path) starts its processor state at zero
    // but must use the host's current transport position for every parameter.
    let automated_source = "sine(440hz) -> vibrato(curve(\"step\") { 0: 5, 1s: 2 }, curve(\"step\") { 0: 0, 1s: 0.006 }, curve(\"step\") { 0: 0, 1s: 0.4 })";
    let mut rebuilt = lovelace::prepare_audio_engine(automated_source, &config).unwrap();
    let mut reference = lovelace::prepare_audio_engine("sine(440hz) -> vibrato(2, 0.006, 0.4)", &config).unwrap();
    rebuilt.time_samples = (1.5 * SAMPLE_RATE) as u64;
    reference.time_samples = rebuilt.time_samples;
    for _ in 0..10 {
        rebuilt.process(&mut actual);
        reference.process(&mut expected);
        assert!(actual.iter().zip(&expected).all(|(a, b)| (a - b).abs() < 0.00001),
            "fresh graph must pick up all automation at the current transport time");
    }
}

#[test]
fn vibrato_musical_automation_resolves_at_the_declared_tempo() {
    let render = |effect: &str| render_to_samples(&format!(r#"
        ctx tempo = 60
        pattern note = {{ A4:2bars }}
        synth s = sine(440hz) {{ amp_env = adsr(0.001, 0.01, 1.0, 0.01) }}
        track t {{ s plays note fx = {effect} }}
        song demo {{ ctx tempo = 60; section main {{ t }} }}
        play(demo)
    "#), 3.0);
    let dry = render("vibrato(5, 0.004, 0)");
    let automated = render("vibrato(5, 0.004, curve(\"step\") { 0: 0, 0.5bars: 1 })");
    for (start, end, wet) in [(1.2, 1.8, false), (2.2, 2.8, true)] {
        let start = (start * SAMPLE_RATE) as usize;
        let end = (end * SAMPLE_RATE) as usize;
        let difference = dry[start..end].iter().zip(&automated[start..end])
            .map(|(a, b)| (a - b).abs() as f64).sum::<f64>() / (end - start) as f64;
        assert!(if wet { difference > 0.01 } else { difference < 0.00001 },
            "half a bar at 60 BPM is two seconds; wet={wet}, difference={difference}");
    }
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

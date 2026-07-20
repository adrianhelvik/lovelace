//! Modulation tests — verify LFO and step sequencer behavior.
//!
//! These tests assert that modulation *happens*: that the filter cutoff
//! actually sweeps, that the sweep tracks the modulator, and that depth
//! controls its range.
//!
//! They used to assert `rms > 0.01` ("sound came out") over synths whose
//! modulator was never wired to anything — `synth S = saw(440hz) { amp_mod =
//! lfo(2hz) }`, where the binding is dead because nothing in `out` refers to
//! it. Every one of them passed against a completely unmodulated tone. A test
//! that names an invariant has to measure it, or it is worse than no test: it
//! certifies the broken thing as working.

mod audio_fft;

use audio_fft::*;

const SAMPLE_RATE: f64 = 44100.0;

/// Spectral centroid sampled over successive windows of the *sounding* part of
/// the render. This is the shape of a filter sweep over time — the thing a
/// cutoff modulator is supposed to move.
fn centroid_over_time(samples: &[f32], window_ms: f64) -> Vec<f64> {
    let window = ((window_ms / 1000.0) * SAMPLE_RATE) as usize;
    let mut track = Vec::new();
    let mut i = 0;
    while i + window <= samples.len() {
        let segment = &samples[i..i + window];
        // Skip silence — leading/trailing quiet would read as a huge sweep.
        if compute_rms(segment) > 1.0e-4 {
            let spectrum = compute_spectrum(&hanning_window(segment), SAMPLE_RATE);
            track.push(spectral_centroid(&spectrum));
        }
        i += window;
    }
    track
}

/// How far the filter actually travels, in Hz.
fn centroid_sweep(samples: &[f32]) -> f64 {
    let track = centroid_over_time(samples, 25.0);
    if track.len() < 2 {
        return 0.0;
    }
    let min = track.iter().cloned().fold(f64::INFINITY, f64::min);
    let max = track.iter().cloned().fold(0.0f64, f64::max);
    max - min
}

/// A one-note song whose synth is `chain`.
fn song(chain: &str) -> String {
    format!(
        r#"
        pattern p = {{ A2:1 }}
        synth W {{
          {chain}
        }}
        track t {{ W plays p }}
        section main {{ t }}
        song s {{ section m {{ t }} }}
        play(s)
    "#
    )
}

/// A saw through a `lpf_mod` driven by an LFO — the canonical wobble. Written
/// in the fully positional form (`lpf_mod(base, mod_signal, depth, res)`)
/// because named arguments to natives are currently assigned by position
/// rather than by name, so `res:`/`mod_depth:` silently swap.
fn wobble(rate_hz: &str, shape: &str, depth: u32) -> String {
    song(&format!(
        r#"node my_lfo = lfo({rate_hz}, "{shape}")
          node my_osc = saw(49hz)
          out = my_osc -> lpf_mod(340, my_lfo, {depth}, 0.7)"#
    ))
}

// ============================================================================
// LFO Modulation Tests
// ============================================================================

#[test]
fn lfo_on_a_filter_actually_sweeps_the_cutoff() {
    let modulated = render_to_samples(&wobble("4", "sine", 2500), 3.0);
    let static_filter = render_to_samples(
        &song(
            r#"node my_osc = saw(49hz)
              out = my_osc -> lpf(340, 0.7)"#,
        ),
        3.0,
    );

    let swept = centroid_sweep(&modulated);
    let flat = centroid_sweep(&static_filter);

    // The modulated version must travel dramatically further than the static
    // one. A dead modulator scores about the same as the static filter — which
    // is exactly how the old version of this test passed for so long.
    assert!(
        swept > flat * 4.0 && swept > 200.0,
        "LFO must sweep the cutoff: modulated={swept:.0}Hz, static={flat:.0}Hz"
    );
}

#[test]
fn a_dead_modulator_would_not_pass_the_sweep_test() {
    // Guards the test above against regressing into "sound came out". An
    // unmodulated filter must NOT clear the bar the sweep assertion sets.
    let static_filter = render_to_samples(
        &song(
            r#"node my_osc = saw(49hz)
              out = my_osc -> lpf(340, 0.7)"#,
        ),
        3.0,
    );
    assert!(
        centroid_sweep(&static_filter) < 200.0,
        "a static filter must not look like a sweep"
    );
}

#[test]
fn lfo_shapes_all_drive_the_filter() {
    for shape in ["sine", "triangle", "saw", "square"] {
        let samples = render_to_samples(&wobble("4", shape, 2500), 3.0);
        let swept = centroid_sweep(&samples);
        assert!(
            swept > 200.0,
            "LFO shape '{shape}' must sweep the cutoff, got {swept:.0}Hz"
        );
    }
}

// ============================================================================
// LFO Rate Tests
// ============================================================================

#[test]
fn lfo_rate_changes_how_often_the_sweep_turns_around() {
    // Count how many times the cutoff crosses its own mean. A faster LFO must
    // turn around more often over the same span — this is the assertion that
    // makes the *rate* argument meaningful rather than decorative.
    let crossings = |samples: &[f32]| -> usize {
        let track = centroid_over_time(samples, 25.0);
        if track.len() < 2 {
            return 0;
        }
        let mean = track.iter().sum::<f64>() / track.len() as f64;
        track
            .windows(2)
            .filter(|w| (w[0] - mean) * (w[1] - mean) < 0.0)
            .count()
    };

    let slow = crossings(&render_to_samples(&wobble("1", "sine", 2500), 3.0));
    let fast = crossings(&render_to_samples(&wobble("8", "sine", 2500), 3.0));

    assert!(
        fast > slow * 2,
        "8Hz LFO must turn around far more than 1Hz: slow={slow}, fast={fast}"
    );
}

// ============================================================================
// Modulation Depth Tests
// ============================================================================

#[test]
fn modulation_depth_controls_the_size_of_the_sweep() {
    let shallow = centroid_sweep(&render_to_samples(&wobble("4", "sine", 400), 3.0));
    let deep = centroid_sweep(&render_to_samples(&wobble("4", "sine", 3000), 3.0));

    assert!(
        deep > shallow * 2.0,
        "greater mod_depth must widen the sweep: shallow={shallow:.0}Hz, deep={deep:.0}Hz"
    );
}

#[test]
fn modulation_does_not_clip() {
    let samples = render_to_samples(&wobble("8", "square", 4000), 2.0);
    let peak = compute_peak(&samples);
    assert!(peak <= 2.0, "modulated signal should not clip: peak = {peak:.3}");
}

// ============================================================================
// Step Sequencer Tests
// ============================================================================

#[test]
fn step_sequencer_steps_the_filter() {
    let samples = render_to_samples(
        &song(
            r#"node steps = seq([0, 0.5, 1.0, 0.5], "1/4")
              node my_osc = saw(49hz)
              out = my_osc -> lpf_mod(340, steps, 2500, 0.7)"#,
        ),
        3.0,
    );

    let swept = centroid_sweep(&samples);
    assert!(
        swept > 200.0,
        "step sequencer must move the cutoff, got {swept:.0}Hz"
    );
}

// ============================================================================
// Combined Modulation Tests
// ============================================================================

#[test]
fn an_amp_envelope_and_a_filter_lfo_coexist() {
    let samples = render_to_samples(
        &song(
            r#"node amp_env = adsr(0.1, 0.2, 0.6, 0.3)
              node my_lfo = lfo(3, "sine")
              node my_osc = saw(49hz)
              out = (my_osc -> lpf_mod(340, my_lfo, 2500, 0.7)) * amp_env"#,
        ),
        3.0,
    );

    assert!(compute_rms(&samples) > 0.01, "combined modulation must sound");
    assert!(
        centroid_sweep(&samples) > 200.0,
        "the filter LFO must survive being multiplied by an envelope"
    );
}

// ============================================================================
// Config-block modulator
// ============================================================================

#[test]
fn a_config_block_mod_binding_reaches_the_filter() {
    // `synth S = chain { mod = … }` desugars to a graph whose `out` is the
    // chain. Nothing in that chain referred to the binding, so the modulator
    // was compiled to a local, never read, and dropped — the song rendered a
    // static filter, byte-for-byte identical to omitting the block entirely.
    // Five example songs shipped a dead wobble this way.
    let source = r#"
        pattern p = { A2:1 }
        synth W = saw(49hz) -> lpf_mod(340, mod_depth: 2500, res: 0.7) {
            mod = lfo(4, "sine")
        }
        track t { W plays p }
        section main { t }
        song s { section m { t } }
        play(s)
    "#;
    let swept = centroid_sweep(&render_to_samples(source, 3.0));
    assert!(
        swept > 200.0,
        "the config block's modulator must reach the filter, got {swept:.0}Hz"
    );
}

#[test]
fn the_wobble_five_songs_shipped_actually_wobbles() {
    // Verbatim shape from examples/electronic/harmonic_prism_hangar.lace, which
    // shipped silent for two reasons at once: the config block's modulator was
    // dropped (PL-000040), and `res:` written before `mod_depth:` was assigned
    // by position, putting 0.68 in the depth slot (PL-000042). Either alone
    // flattens the sweep, so this asserts both stay fixed.
    let source = r#"
        pattern p = { A2:1 }
        synth WobbleGate = saw(49hz)
          -> lpf_mod(340hz, res: 0.68, mod_depth: 2500) {
            mod = lfo(4, "triangle")
          }
        track t { WobbleGate plays p }
        section main { t }
        song s { section m { t } }
        play(s)
    "#;
    let swept = centroid_sweep(&render_to_samples(source, 3.0));
    assert!(swept > 400.0, "the shipped wobble must sweep, got {swept:.0}Hz");
}

#[test]
fn named_argument_order_does_not_change_meaning() {
    let sweep_of = |call: &str| {
        centroid_sweep(&render_to_samples(
            &song(&format!(
                r#"node my_lfo = lfo(4, "sine")
                  node my_osc = saw(49hz)
                  out = my_osc -> {call}"#
            )),
            3.0,
        ))
    };
    let depth_first = sweep_of("lpf_mod(340, my_lfo, mod_depth: 2500, res: 0.7)");
    let res_first = sweep_of("lpf_mod(340, my_lfo, res: 0.7, mod_depth: 2500)");
    let positional = sweep_of("lpf_mod(340, my_lfo, 2500, 0.7)");

    assert!(
        (depth_first - res_first).abs() < 1.0 && (depth_first - positional).abs() < 1.0,
        "spelling must not change the render: depth-first={depth_first:.0}, \
         res-first={res_first:.0}, positional={positional:.0}"
    );
}

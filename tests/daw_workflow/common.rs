//! Shared fixtures for the DAW workflow suite.
//!
//! Every module below renders audio and asserts on it, so the render
//! helpers, the fixed RNG seed, and the signal measurements live here — one
//! owner, so a change to `cfg()`'s sample rate cannot mean two things in two
//! files.

pub use lovelace::{render_to_samples, render_file_to_samples_capped, RenderConfig};
pub const SR: f64 = 44100.0;

pub fn cfg(secs: f64) -> RenderConfig {
    RenderConfig {
        sample_rate: SR,
        duration_seconds: secs,
        channels: 2,
        rng_seed: Some(0xDA7_5EED),
    }
}
pub fn rms(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    (samples.iter().map(|s| s * s).sum::<f32>() / samples.len() as f32).sqrt()
}
pub fn peak(samples: &[f32]) -> f32 {
    samples.iter().map(|s| s.abs()).fold(0.0f32, f32::max)
}
/// Count zero crossings in the **left channel** of interleaved stereo audio.
///
/// For a pure sine of frequency `f` measured over `d` seconds, the expected
/// count is `2 × f × d`.  Multiplying by a positive envelope (ADSR) does not
/// shift zero-crossing positions, so this is a reliable frequency proxy.
///
/// Layout: `[L0, R0, L1, R1, ...]` → stride 2 starting at index 0.
pub fn zero_crossings_l(samples: &[f32]) -> usize {
    // Extract L channel: every other sample starting at 0.
    let l: Vec<f32> = samples.iter().step_by(2).copied().collect();
    l.windows(2)
        .filter(|w| (w[0] >= 0.0) != (w[1] >= 0.0))
        .count()
}
/// Render inline source or panic with a readable message.
pub fn render(source: impl AsRef<str>, secs: f64) -> Vec<f32> {
    let source = source.as_ref();
    render_to_samples(source, &cfg(secs))
        .unwrap_or_else(|e| panic!("render failed: {e}"))
}
/// Render a file or panic.
pub fn render_file(path: &str, secs: f64) -> Vec<f32> {
    render_file_to_samples_capped(path, &cfg(secs))
        .unwrap_or_else(|e| panic!("render of {path:?} failed: {e}"))
}
/// Assert the block is audible and not clipping.
#[track_caller]
pub fn assert_audible_no_clip(samples: &[f32], ctx: &str) {
    let r = rms(samples);
    let p = peak(samples);
    assert!(r > 0.001, "{ctx}: expected audible output, got rms={r:.6}");
    assert!(p <= 1.0, "{ctx}: master bus must not clip, got peak={p:.4}");
}

/// Build the canonical feature-test song: one synth `S`, one pattern `p`, one
/// track, one section, at 120 BPM.
///
/// The overwhelming majority of tests in this suite differ only in the synth
/// expression and the pattern body — the six lines of scaffolding around them
/// were copied verbatim into test after test, which made the interesting part
/// of each test the hardest thing to see. `song("saw(@pitch) -> lpf(200hz)",
/// "A4:8")` says what the test is about and nothing else.
///
/// Tests needing a second track, a named section, or extra declarations still
/// write their source out longhand — this helper covers the canonical shape, it
/// does not try to be a song builder.
pub fn song(synth: &str, pattern: &str) -> String {
    song_at(synth, pattern, 120)
}

/// [`song`] at an explicit tempo, for tests where the BPM is the variable under
/// test (timing accuracy, note-length maths).
pub fn song_at(synth: &str, pattern: &str, bpm: u32) -> String {
    format!(
        "synth S = {synth}\n\
         pattern p = {{ {pattern} }}\n\
         track t {{ S plays p }}\n\
         section sec {{ t }}\n\
         song s {{ ctx tempo = {bpm}; sec }}\n\
         play(s)\n"
    )
}

pub fn osc_test(osc_expr: &str) -> Vec<f32> {
    render(song(osc_expr, "A4:2"), 1.5)
}
pub fn filter_test(osc: &str, filter: &str) -> (Vec<f32>, Vec<f32>) {
    let dry = osc_test(osc);
    let wet = render(song(&format!("{osc} -> {filter}"), "A4:2"), 1.5);
    (dry, wet)
}
pub fn count_upward_zero_crossings(samples: &[f32]) -> usize {
    // Count positions where the signal transitions from ≤ 0 to > 0.
    // Works on mono or the left channel of de-interleaved data.
    samples
        .windows(2)
        .filter(|w| w[0] <= 0.0 && w[1] > 0.0)
        .count()
}

//! A stage with several inputs, such as `mix` or a filter with a modulation
//! input, hears every input when its chain is copied for each note, for the
//! summed part of a synth, and inside a modulation source. Each test compares
//! the synth with a reference built another way.

use lovelace::debug::render_to_samples;

const ENVELOPE: &str = "adsr(0.001, 0.01, 1, 0.01)";

fn song(synth: &str) -> String {
    format!(
        "synth S = {synth}\n\
         pattern p {{ C4:1 >> E4:1 >> G3:2 }}\n\
         track t {{ S plays p }}\n\
         section m {{ t }}\n\
         song s {{ section m {{ t }} }}\n\
         play(s)"
    )
}

fn render(synth: &str) -> Vec<f32> {
    render_to_samples(&song(synth), 2.0).unwrap_or_else(|e| panic!("`{synth}` must build: {e:?}"))
}

fn peak(samples: &[f32]) -> f32 {
    samples.iter().fold(0.0f32, |m, s| m.max(s.abs()))
}

fn largest_difference(a: &[f32], b: &[f32]) -> f32 {
    assert_eq!(a.len(), b.len(), "both renders must have the same length");
    a.iter().zip(b).map(|(x, y)| (x - y).abs()).fold(0.0f32, f32::max)
}

/// `synth` must sound like `reference`, and both must make sound.
fn assert_sounds_like(synth: &str, reference: &str) {
    let got = render(synth);
    let expected = render(reference);
    assert!(peak(&expected) > 0.01, "the reference `{reference}` must make sound");
    let difference = largest_difference(&got, &expected);
    assert!(difference < 1e-4, "`{synth}` must sound like `{reference}`, the largest difference is {difference}");
}

/// `synth` must sound like the sum of the two `parts`, each rendered alone.
fn assert_sounds_like_sum(synth: &str, parts: [&str; 2]) {
    let got = render(synth);
    let a = render(parts[0]);
    let b = render(parts[1]);
    assert!(peak(&a) > 0.01 && peak(&b) > 0.01, "both parts must make sound");
    let sum: Vec<f32> = a.iter().zip(&b).map(|(x, y)| x + y).collect();
    let difference = largest_difference(&got, &sum);
    assert!(difference < 1e-4, "`{synth}` must sound like the sum of its parts, the largest difference is {difference}");
}

#[test]
fn mix_sounds_like_the_sum_of_its_inputs() {
    assert_sounds_like_sum(
        &format!("mix(saw(@pitch), sine(@pitch * 2)) -> {ENVELOPE} -> amp(0.2)"),
        [&format!("saw(@pitch) -> {ENVELOPE} -> amp(0.2)"), &format!("sine(@pitch * 2) -> {ENVELOPE} -> amp(0.2)")],
    );
}

#[test]
fn band_merge_sounds_like_the_sum_of_its_inputs() {
    assert_sounds_like_sum(
        &format!("band_merge(saw(@pitch), sine(@pitch * 2)) -> {ENVELOPE} -> amp(0.2)"),
        [&format!("saw(@pitch) -> {ENVELOPE} -> amp(0.2)"), &format!("sine(@pitch * 2) -> {ENVELOPE} -> amp(0.2)")],
    );
}

#[test]
fn the_three_bands_of_band_split_add_up_to_the_input() {
    assert_sounds_like(
        &format!(
            "{{ let bands = band_split(saw(@pitch), 300, 3000)\n band_merge(bands[0], bands[1], bands[2]) }} -> {ENVELOPE} -> amp(0.2)"
        ),
        &format!("saw(@pitch) -> {ENVELOPE} -> amp(0.2)"),
    );
}

#[test]
fn a_mix_inside_a_mix() {
    assert_sounds_like_sum(
        &format!("mix(mix(saw(@pitch), sine(@pitch * 3)), sine(@pitch * 2)) -> {ENVELOPE} -> amp(0.2)"),
        [
            &format!("mix(saw(@pitch), sine(@pitch * 3)) -> {ENVELOPE} -> amp(0.2)"),
            &format!("sine(@pitch * 2) -> {ENVELOPE} -> amp(0.2)"),
        ],
    );
}

/// A modulation input that is `mix(lfo, silence)` must act like `lfo` alone.
/// The `lfo` is the mix's first input, the one a copy used to drop.
const MIXED_LFO: &str = "mix(sine(3hz), sine(5hz) -> amp(0))";
const LFO: &str = "sine(3hz)";

#[test]
fn a_mixed_modulation_source_reaches_every_modulated_filter_in_the_notes() {
    for filter in ["lpf_mod(600, {lfo}, 400, 0.3)", "hpf_mod(600, {lfo}, 400, 0.3)", "bpf_mod(800, {lfo}, 400)", "drive_mod(2, {lfo}, 1)"] {
        let with = |lfo: &str| format!("saw(@pitch) -> {} -> {ENVELOPE} -> amp(0.3)", filter.replace("{lfo}", lfo));
        assert_sounds_like(&with(MIXED_LFO), &with(LFO));
    }
}

#[test]
fn a_mixed_modulation_source_reaches_a_modulated_effect_after_the_envelope() {
    for effect in ["lpf_mod(600, {lfo}, 400, 0.3)", "reverb_mod(0.5, {lfo}, 0.3, 0.5, 0.3)", "delay_mod(0.1, {lfo}, 0.3, 0.3, 0.3)"] {
        let with = |lfo: &str| format!("saw(@pitch) -> {ENVELOPE} -> {} -> amp(0.3)", effect.replace("{lfo}", lfo));
        assert_sounds_like(&with(MIXED_LFO), &with(LFO));
    }
}

#[test]
fn a_mixed_modulation_source_reaches_the_formant_filter() {
    let with = |lfo: &str| format!("saw(@pitch) -> formant_mod({lfo}, 1) -> {ENVELOPE} -> amp(0.3)");
    assert_sounds_like(&with(MIXED_LFO), &with(LFO));
}

#[test]
fn a_mixed_modulator_reaches_fm_and_the_wavetable_morph() {
    let fm = |modulator: &str| format!("fm(sine(@pitch), {modulator}, 200) -> {ENVELOPE} -> amp(0.3)");
    assert_sounds_like(&fm("mix(sine(@pitch * 2), sine(@pitch * 3) -> amp(0))"), &fm("sine(@pitch * 2)"));
    let morph = |modulator: &str| format!("wavetable_mod(@pitch, {modulator}, 0.5) -> {ENVELOPE} -> amp(0.3)");
    assert_sounds_like(&morph(&format!("mix({LFO}, sine(5hz) -> amp(0))")), &morph(LFO));
}

#[test]
fn a_chain_as_the_modulator_of_fm_sounds_like_the_bare_oscillator() {
    let fm = |modulator: &str| format!("fm(sine(@pitch), {modulator}, 200) -> {ENVELOPE} -> amp(0.3)");
    assert_sounds_like(&fm("sine(@pitch * 2) -> amp(0.5) -> amp(2)"), &fm("sine(@pitch * 2)"));
}

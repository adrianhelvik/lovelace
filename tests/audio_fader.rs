//! `fader(level)`: a track's level after its effects, and a gain stage in a
//! signal chain. Unlike `volume(level)`, which scales note velocity, a fader
//! never changes the sound, only its level.

use lovelace::{render_to_samples_capped, RenderConfig};

fn render(src: &str, seconds: f64) -> Vec<f32> {
    let config = RenderConfig { sample_rate: 44100.0, duration_seconds: seconds, channels: 2, rng_seed: Some(1) };
    render_to_samples_capped(src, &config).expect("renders")
}

fn song(synth: &str, transforms: &str, master: &str) -> String {
    format!(
        "synth S = {synth}\npattern p = {{ A3:2 }}\ntrack t {{ S plays p }}\n\
         section main {{ t:1bars{transforms} }}\nsong s {{ ctx tempo = 120\n  structure {{ main }} }}\n{master}\nplay(s)\n"
    )
}

fn peak(samples: &[f32]) -> f32 {
    samples.iter().fold(0.0f32, |m, s| m.max(s.abs()))
}

#[test]
fn a_fader_above_unity_makes_the_track_louder() {
    let unity = peak(&render(&song("sine(@pitch)", "", ""), 1.0));
    let boosted = peak(&render(&song("sine(@pitch)", " |> fader(2.0)", ""), 1.0));
    assert!(unity > 0.05 && unity < 0.45, "unity level leaves headroom, got {unity}");
    assert!((boosted / unity - 2.0).abs() < 0.01, "fader(2.0) doubles the level: {unity} -> {boosted}");
}

#[test]
fn a_fader_scales_without_changing_the_tone() {
    let synth = "saw(@pitch) -> lpf_vel(300, 6000, 0.2)";
    let full = render(&song(synth, "", ""), 1.0);
    let half = render(&song(synth, " |> fader(0.5)", ""), 1.0);
    let scale = peak(&full);
    let max_err = full.iter().zip(&half).map(|(f, h)| (f * 0.5 - h).abs()).fold(0.0f32, f32::max);
    assert!(max_err < scale * 1e-5, "fader(0.5) is exactly half the signal: error {max_err} of {scale}");
}

#[test]
fn volume_still_scales_velocity() {
    let synth = "saw(@pitch) -> lpf_vel(300, 6000, 0.2)";
    let full = render(&song(synth, "", ""), 1.0);
    let half = render(&song(synth, " |> volume(0.5)", ""), 1.0);
    let max_err = full.iter().zip(&half).map(|(f, h)| (f * 0.5 - h).abs()).fold(0.0f32, f32::max);
    assert!(max_err > peak(&full) * 1e-2, "volume(0.5) lowers velocity, which darkens this synth");
}

#[test]
fn a_fader_takes_decibels() {
    let unity = peak(&render(&song("sine(@pitch)", "", ""), 1.0));
    let minus6 = peak(&render(&song("sine(@pitch)", " |> fader(-6db)", ""), 1.0));
    assert!((minus6 / unity - 0.501).abs() < 0.005, "fader(-6db) is ×0.501, got ×{}", minus6 / unity);
}

#[test]
fn a_fader_curve_moves_the_level_over_time() {
    let samples = render(&song("sine(@pitch)", " |> fader(line { 0: 1.0, 1bars: 0.0 })", ""), 1.9);
    let quarter = 44100 / 4 * 2;
    let early = peak(&samples[..quarter]);
    let late = peak(&samples[samples.len() - quarter..]);
    assert!(early > 0.1, "the curve starts at unity, got {early}");
    assert!(late < early * 0.1, "the curve fades out: early {early}, late {late}");
}

#[test]
fn a_fader_at_the_end_of_the_master_chain_scales_the_mix() {
    let plain = render(&song("sine(@pitch)", "", "master { mix -> lpf(8000, 0.1) }"), 1.0);
    let half = render(&song("sine(@pitch)", "", "master { mix -> lpf(8000, 0.1) -> fader(0.5) }"), 1.0);
    let max_err = plain.iter().zip(&half).map(|(p, h)| (p * 0.5 - h).abs()).fold(0.0f32, f32::max);
    assert!(peak(&plain) > 0.05);
    assert!(max_err < peak(&plain) * 1e-5, "a master fader halves the mix, error {max_err}");
}

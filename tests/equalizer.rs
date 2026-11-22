//! `equalizer(…)` in a song: the bands as named arguments, each a record of
//! its values, and a value that follows a curve.
//!
//! Each test renders a steady sine through a track's equalizer and measures
//! the level the band leaves.

use lovelace::RenderConfig;

const SR: f64 = 44_100.0;

/// The left channel of `source`, rendered for `seconds`.
fn render(source: &str, seconds: f64) -> Vec<f32> {
    let config = RenderConfig { sample_rate: SR, duration_seconds: seconds, channels: 2, rng_seed: Some(1) };
    let samples = lovelace::render_to_samples_capped(source, &config).expect("the song renders");
    samples.iter().step_by(2).copied().collect()
}

/// A song at 60 BPM with one track: a steady sine at the pitch of `note`
/// (A1 is 55 Hz, A4 440 Hz, A6 1760 Hz) through `effects`.
fn song(note: &str, effects: &str) -> String {
    format!(
        "synth S = sine(@pitch) -> adsr(0.005, 0, 1, 0.05)\n\
         pattern p {{ {note}:1 }}\n\
         track t {{ S plays p{effects} }}\n\
         section m {{ t }}\n\
         song s {{ ctx tempo = 60\n m }}\n\
         play(s)"
    )
}

fn rms(samples: &[f32]) -> f64 {
    (samples.iter().map(|s| (*s as f64).powi(2)).sum::<f64>() / samples.len().max(1) as f64).sqrt()
}

/// The level in dB of the sine from `from` to `to` seconds, against the same
/// sine with no equalizer.
fn level_db(note: &str, effects: &str, from: f64, to: f64) -> f64 {
    let part = |s: &[f32]| s[(from * SR) as usize..(to * SR) as usize].to_vec();
    let dry = part(&render(&song(note, ""), 4.0));
    let wet = part(&render(&song(note, effects), 4.0));
    assert!(rms(&dry) > 1e-3, "the note plays from {from} s to {to} s");
    20.0 * (rms(&wet) / rms(&dry)).log10()
}

/// The left channel of a song through `effects`, from 0.05 s to 1.3 s,
/// while the note sounds.
fn through(note: &str, effects: &str) -> Vec<f32> {
    render(&song(note, effects), 2.0)[(0.05 * SR) as usize..(1.3 * SR) as usize].to_vec()
}

/// The two songs sound the same, sample by sample.
fn assert_same(note: &str, ours: &str, theirs: &str) {
    let (a, b) = (through(note, ours), through(note, theirs));
    assert!(rms(&through(note, "")) > 1e-3, "the note is silent");
    let diff = a.iter().zip(&b).map(|(x, y)| (x - y).abs()).fold(0.0, f32::max);
    assert!(diff < 1e-5, "{ours} differs from {theirs} by {diff}");
}

#[test]
fn a_low_cut_sounds_like_hpf() {
    assert_same("A1", " -> equalizer(low_cut: { freq: 200hz, slope: 48 })", " -> hpf(200, slope: 48)");
    assert!(level_db("A1", " -> equalizer(low_cut: { freq: 200hz, slope: 48 })", 0.1, 1.2) < -40.0, "a 55 Hz note stays");
}

#[test]
fn a_bell_sounds_like_eq_peak() {
    assert_same("A4", " -> equalizer(bell2: { freq: 440hz, gain: -12db, q: 2 })", " -> eq_peak(440, -12, 2)");
}

#[test]
fn a_band_that_says_it_is_off_leaves_the_sound_alone() {
    assert_same("A1", " -> equalizer(low_cut: { freq: 200hz, slope: 48, on: false })", "");
}

#[test]
fn every_band_in_one_call_sounds_like_the_chain_of_single_purpose_effects() {
    let ours = " -> equalizer(low_cut: { freq: 30hz, slope: 12, res: 0.2 }, low_shelf: { freq: 100hz, gain: 1db }, \
                bell1: { freq: 300hz, gain: -2db, q: 0.8 }, bell2: { freq: 440hz, gain: 6db, q: 1 }, \
                bell3: { freq: 3khz, gain: 1db }, high_shelf: { freq: 8khz, gain: 2db }, \
                high_cut: { freq: 18khz, slope: 24 })";
    let theirs = " -> hpf(30, 0.2) -> eq(100, 1, 8000, 2) -> eq_peak(300, -2, 0.8) -> eq_peak(440, 6, 1) \
                  -> eq_peak(3000, 1, 1) -> lpf(18000, 0, slope: 24)";
    assert_same("A4", ours, theirs);
}

#[test]
fn a_value_on_a_curve_follows_the_song() {
    // One bar is four seconds at 60 BPM, so the gain reaches −12 dB at 1 s.
    let effects = " -> equalizer(bell2: { freq: 440hz, gain: line { 0: 0, 0.25bars: -12 }, q: 2 })";
    let early = level_db("A4", effects, 0.05, 0.2);
    let late = level_db("A4", effects, 1.05, 1.3);
    let full = level_db("A4", " -> eq_peak(440, -12, 2)", 1.05, 1.3);
    assert!(early > -3.0, "the bell cuts {early:.2} dB near the start");
    assert!((late - full).abs() < 0.3, "the bell cuts {late:.2} dB at the end of the curve, eq_peak at −12 dB cuts {full:.2} dB");
}

#[test]
fn a_value_a_band_does_not_have_is_an_error() {
    let config = RenderConfig { sample_rate: SR, duration_seconds: 1.0, channels: 2, rng_seed: Some(1) };
    let err = lovelace::render_to_samples_capped(&song("A4", " -> equalizer(low_cut: { freq: 40hz, gain: -3db })"), &config)
        .expect_err("a low cut has no gain");
    assert!(err.to_string().contains("no value `gain`"), "the error says {err}");
}


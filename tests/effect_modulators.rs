//! Modulators on effect values: `lpf(800hz ~ lfo(2hz) * 1oct)`.
//!
//! Each test measures the sound. A filter's cutoff shows as the brightness
//! of a saw through it: the spectral centroid over short windows. A
//! modulated filter must reach the brightness of a fixed filter at the
//! bottom and at the top of its swing, and swing at the source's rate.

mod audio_fft;

use audio_fft::*;

const SAMPLE_RATE: f64 = 44100.0;
/// Length of one brightness window: 2048 frames, about 46 ms.
const WINDOW: usize = 2048;
/// Frames between the starts of two brightness windows: 10 ms.
const HOP: usize = 441;

/// The left channel of `source` rendered for `seconds`.
fn render(source: &str, seconds: f64) -> Vec<f32> {
    render_stereo(source, seconds).chunks_exact(2).map(|f| f[0]).collect()
}

/// `source` rendered for `seconds`, as interleaved left and right samples.
fn render_stereo(source: &str, seconds: f64) -> Vec<f32> {
    let config = lovelace::RenderConfig { duration_seconds: seconds, ..Default::default() };
    lovelace::render_to_samples_capped(source, &config).unwrap_or_else(|e| panic!("render failed: {e}\n{source}"))
}

fn render_error(source: &str) -> String {
    let config = lovelace::RenderConfig { duration_seconds: 0.5, ..Default::default() };
    match lovelace::render_to_samples_capped(source, &config) {
        Ok(_) => panic!("expected an error from:\n{source}"),
        Err(e) => e.to_string(),
    }
}

/// A song of one held saw at A2 (110 Hz) for two bars at 120 BPM (four
/// seconds), with `effects` on its track.
fn held_saw(effects: &str) -> String {
    format!(
        r#"
        synth S = saw(@pitch) -> adsr(0.001, 0.0, 1.0, 0.005)
        pattern p = {{ A2:2bars }}
        track t {{ S plays p -> {effects} }}
        section main {{ t }}
        song s {{
          ctx tempo = 120
          section m {{ t }}
        }}
        play(s)
    "#
    )
}

/// The brightness every 10 ms of `samples`: the energy around the saw's
/// tenth harmonic (1.1 kHz) over the energy of its first, in dB. A
/// low-pass with a higher cutoff lets more of the tenth harmonic through.
fn brightness(samples: &[f32]) -> Vec<f64> {
    let band = |spectrum: &[(f64, f64)], lo: f64, hi: f64| -> f64 {
        spectrum.iter().filter(|(f, _)| *f >= lo && *f <= hi).map(|(_, m)| m * m).sum::<f64>()
    };
    (0..samples.len().saturating_sub(WINDOW) / HOP)
        .map(|i| {
            let spectrum = compute_spectrum(&hanning_window(&samples[i * HOP..i * HOP + WINDOW]), SAMPLE_RATE);
            10.0 * (band(&spectrum, 1050.0, 1150.0).max(1e-18) / band(&spectrum, 80.0, 140.0).max(1e-18)).log10()
        })
        .collect()
}

fn mean(xs: &[f64]) -> f64 {
    xs.iter().sum::<f64>() / xs.len() as f64
}

/// The steady brightness of a fixed effect chain on the held saw.
fn fixed_brightness(effects: &str) -> f64 {
    let b = brightness(&render(&held_saw(effects), 1.5));
    mean(&b[20..120])
}

/// The strength of the swing of `series` (one value per window) at
/// `hz`: the magnitude of its Fourier component there.
fn swing_at(series: &[f64], hz: f64) -> f64 {
    let m = mean(series);
    let dt = HOP as f64 / SAMPLE_RATE;
    let (mut re, mut im) = (0.0, 0.0);
    for (i, x) in series.iter().enumerate() {
        let phase = std::f64::consts::TAU * hz * i as f64 * dt;
        re += (x - m) * phase.cos();
        im += (x - m) * phase.sin();
    }
    (re * re + im * im).sqrt() / series.len() as f64
}

#[test]
fn an_lfo_on_a_low_pass_swings_its_brightness_at_the_lfo_rate_over_the_given_octaves() {
    let low = fixed_brightness("lpf(400hz, 0)");
    let high = fixed_brightness("lpf(1600hz, 0)");
    let b = brightness(&render(&held_saw("lpf(800hz ~ lfo(2hz) * 1oct, 0)"), 3.0));
    // Skip the first tenth of a second, while the note starts.
    let b = &b[10..250];
    let (min, max) = b.iter().fold((f64::MAX, f64::MIN), |(lo, hi), &x| (lo.min(x), hi.max(x)));
    assert!((min - low).abs() < 1.0, "bottom of the swing {min:.2} dB should reach the brightness of lpf(400hz) {low:.2} dB");
    assert!((max - high).abs() < 1.0, "top of the swing {max:.2} dB should reach the brightness of lpf(1600hz) {high:.2} dB");
    let at_rate = swing_at(b, 2.0);
    for other in [0.5, 1.0, 3.0, 4.0, 6.0] {
        let there = swing_at(b, other);
        assert!(at_rate > 4.0 * there, "the swing at 2 Hz ({at_rate:.4}) should stand far above the swing at {other} Hz ({there:.4})");
    }
}

#[test]
fn an_lfo_rate_as_a_note_length_follows_the_tempo() {
    // At 120 BPM a quarter note lasts 0.5 s: one cycle per beat is 2 Hz.
    let b = brightness(&render(&held_saw("lpf(800hz ~ lfo(1/4) * 1oct, 0)"), 3.0));
    let b = &b[10..250];
    assert!(swing_at(b, 2.0) > 4.0 * swing_at(b, 1.0));
    assert!(swing_at(b, 2.0) > 4.0 * swing_at(b, 4.0));
}

#[test]
fn a_value_without_a_modulator_plays_as_before() {
    let plain = render(&held_saw("lpf(800hz, 0)"), 1.0);
    let zero = render(&held_saw("lpf(800hz ~ lfo(2hz) * 0oct, 0)"), 1.0);
    let worst = plain.iter().zip(&zero).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
    assert!(worst < 1e-4, "an amount of 0 should sound as the plain filter, worst difference {worst}");
}

#[test]
fn an_amount_needs_the_unit_of_its_value() {
    let error = render_error(&held_saw("lpf(800hz ~ lfo(2hz) * 40%, 0)"));
    assert!(error.contains("octaves") && error.contains("2oct"), "{error}");
    let error = render_error(&held_saw("drive(0.3 ~ lfo(2hz) * 2oct)"));
    assert!(error.contains("percent") && error.contains("40%"), "{error}");
}

#[test]
fn a_value_that_cannot_move_says_so() {
    let error = render_error(&held_saw("lpf(800hz, 0, slope: 24 ~ lfo(2hz) * 10%)"));
    assert!(error.contains("slope") && error.contains("cannot take a modulator"), "{error}");
}

/// The brightness at the middle of each step of `step_seconds`, skipping
/// the first step.
fn step_middles(b: &[f64], step_seconds: f64, steps: usize) -> Vec<f64> {
    let per_window = HOP as f64 / SAMPLE_RATE;
    (1..=steps)
        .map(|k| {
            // A window covers 46 ms, so it reads its centre 23 ms in.
            let centre = (k as f64 + 0.5) * step_seconds - 0.023;
            b[(centre / per_window).round() as usize]
        })
        .collect()
}

#[test]
fn steps_hold_each_value_for_one_step_and_reach_its_brightness() {
    let low = fixed_brightness("lpf(400hz, 0)");
    let mid = fixed_brightness("lpf(800hz, 0)");
    let high = fixed_brightness("lpf(1600hz, 0)");
    // At 120 BPM an eighth note lasts 0.25 s.
    let b = brightness(&render(&held_saw("lpf(800hz ~ steps(1/8, [-1, 1, 0, 1]) * 1oct, 0)"), 2.5));
    let got = step_middles(&b, 0.25, 7);
    // Steps 1 to 7 play the values 1, 0, 1, -1, 1, 0, 1.
    let want = [high, mid, high, low, high, mid, high];
    for (k, (g, w)) in got.iter().zip(want).enumerate() {
        assert!((g - w).abs() < 1.0, "step {}: brightness {g:.2} dB, want {w:.2} dB", k + 1);
    }
}

#[test]
fn a_random_source_holds_a_value_per_step_and_is_the_same_on_every_render() {
    let song = held_saw("lpf(800hz ~ random(4hz) * 1oct, 0)");
    let first = render_stereo(&song, 2.5);
    let second = render_stereo(&song, 2.5);
    assert!(first == second, "two renders of one song should be the same, sample for sample");
    let b = brightness(&render(&song, 2.5));
    let values = step_middles(&b, 0.25, 8);
    // Within a step the brightness holds: the windows a quarter and three
    // quarters into each step read alike.
    let per_window = HOP as f64 / SAMPLE_RATE;
    for k in 1..8 {
        let at = |share: f64| b[(((k as f64 + share) * 0.25 - 0.023) / per_window).round() as usize];
        assert!((at(0.3) - at(0.7)).abs() < 0.5, "step {k} moved within the step: {:.2} then {:.2}", at(0.3), at(0.7));
    }
    // From step to step the value changes.
    let distinct = values.windows(2).filter(|w| (w[0] - w[1]).abs() > 0.5).count();
    assert!(distinct >= 5, "the steps should take new values: {values:?}");
    // A different seed picks different values.
    let other = brightness(&render(&held_saw("lpf(800hz ~ random(4hz, seed: 9) * 1oct, 0)"), 2.5));
    let other_values = step_middles(&other, 0.25, 8);
    let differ = values.iter().zip(&other_values).filter(|(a, b)| (*a - *b).abs() > 0.5).count();
    assert!(differ >= 4, "seed 9 should pick other values: {values:?} vs {other_values:?}");
}

#[test]
fn a_random_source_with_smoothing_glides_between_its_values() {
    let held = brightness(&render(&held_saw("lpf(800hz ~ random(4hz) * 1oct, 0)"), 2.5));
    let smooth = brightness(&render(&held_saw("lpf(800hz ~ random(4hz, smooth: 200ms) * 1oct, 0)"), 2.5));
    // The largest move between two windows 10 ms apart: a held value jumps,
    // a smoothed one glides.
    let largest = |b: &[f64]| b[10..240].windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f64::max);
    assert!(largest(&smooth) < 0.5 * largest(&held), "smoothed {:.2} dB per 10 ms, held {:.2}", largest(&smooth), largest(&held));
}

#[test]
fn lfo_shapes_have_their_own_course() {
    let course = |shape: &str| brightness(&render(&held_saw(&format!("lpf(800hz ~ lfo(1hz, \"{shape}\") * 1oct, 0)")), 2.2));
    // One cycle a second. Read the brightness at eighths of the second cycle.
    let per_window = HOP as f64 / SAMPLE_RATE;
    let at = |b: &[f64], share: f64| b[((1.0 + share - 0.023) / per_window).round() as usize];
    let square = course("square");
    assert!(at(&square, 0.2) - at(&square, 0.7) > 10.0, "a square is high for the first half and low for the second");
    assert!((at(&square, 0.1) - at(&square, 0.4)).abs() < 1.0, "a square holds its level");
    let up = course("saw up");
    assert!(at(&up, 0.6) < at(&up, 0.9) && at(&up, 0.1) < at(&up, 0.4), "a rising saw rises");
    let down = course("saw down");
    assert!(at(&down, 0.6) > at(&down, 0.9) && at(&down, 0.1) > at(&down, 0.4), "a falling saw falls");
    let triangle = course("triangle");
    assert!(at(&triangle, 0.25) - at(&triangle, 0.75) > 10.0, "a triangle peaks a quarter in and dips three quarters in");
    // A phase of 180 degrees turns the sine upside down.
    let sine = course("sine");
    let turned = brightness(&render(&held_saw("lpf(800hz ~ lfo(1hz, \"sine\", phase: 180) * 1oct, 0)"), 2.2));
    assert!(at(&sine, 0.25) - at(&sine, 0.75) > 10.0);
    assert!(at(&turned, 0.75) - at(&turned, 0.25) > 10.0);
}

#[test]
fn a_note_length_rate_follows_a_tempo_change() {
    // 120 BPM for the first bar (bars count from 0), then 60 BPM: a
    // quarter-note LFO runs at 2 Hz, then at 1 Hz, without a jump at the
    // change.
    let song = r#"
        synth S = saw(@pitch) -> adsr(0.001, 0.0, 1.0, 0.005)
        pattern p = { A2:3bars }
        track t { S plays p -> lpf(800hz ~ lfo(1/4) * 1oct, 0) }
        tempo 60 at bar(1)
        section main { t }
        song s {
          ctx tempo = 120
          section m { t }
        }
        play(s)
    "#;
    let b = brightness(&render(song, 6.0));
    let per_window = HOP as f64 / SAMPLE_RATE;
    let w = |seconds: f64| (seconds / per_window).round() as usize;
    let fast = &b[w(0.1)..w(1.9)];
    let slow = &b[w(2.5)..w(5.9)];
    assert!(swing_at(fast, 2.0) > 4.0 * swing_at(fast, 1.0), "the first bar swings at 2 Hz");
    assert!(swing_at(slow, 1.0) > 4.0 * swing_at(slow, 2.0), "after the change it swings at 1 Hz: {} {} {:?}", swing_at(slow, 1.0), swing_at(slow, 2.0), slow.iter().step_by(10).map(|x| format!("{x:.1}")).collect::<Vec<_>>());
    let largest = b[w(1.5)..w(2.5)].windows(2).map(|p| (p[1] - p[0]).abs()).fold(0.0, f64::max);
    assert!(largest < 2.0, "the swing goes on without a jump at the change: {largest:.2} dB in 10 ms");
}

#[test]
fn a_curve_moves_the_base_and_the_modulator_moves_around_it() {
    // The base rises from 300 Hz to 700 Hz over two bars (four seconds).
    // Both ends stay below the 1.1 kHz harmonic the brightness reads.
    let b = brightness(&render(&held_saw("lpf(line { 0: 300, 2bars: 700 } ~ lfo(2hz) * 0.5oct, 0)"), 4.0));
    let per_window = HOP as f64 / SAMPLE_RATE;
    let w = |seconds: f64| (seconds / per_window).round() as usize;
    let early = &b[w(0.2)..w(1.2)];
    let late = &b[w(2.8)..w(3.8)];
    assert!(mean(late) > mean(early) + 6.0, "the curve raises the cutoff: {:.2} then {:.2}", mean(early), mean(late));
    assert!(swing_at(early, 2.0) > 1.0 && swing_at(late, 2.0) > 1.0, "the LFO swings at both ends of the curve: {} {}", swing_at(early, 2.0), swing_at(late, 2.0));
}

/// A song with the held saw on track `t`, which goes into bus `b`, with
/// `bus_fx` on the bus and `master_fx` after the master mix.
fn held_saw_through(bus_fx: &str, master_fx: &str) -> String {
    format!(
        r#"
        synth S = saw(@pitch) -> adsr(0.001, 0.0, 1.0, 0.005)
        pattern p = {{ A2:2bars }}
        track t {{ S plays p }}
        bus b {{
          inputs: [t]
          -> {bus_fx}
        }}
        master {{
          mix [ b: 0db ]
          -> {master_fx}
        }}
        section main {{ t }}
        song s {{
          ctx tempo = 120
          section m {{ t }}
        }}
        play(s)
    "#
    )
}

#[test]
fn an_lfo_moves_a_bus_effect_and_a_master_effect_as_it_moves_a_track_effect() {
    let track = brightness(&render(&held_saw("lpf(800hz ~ lfo(2hz) * 1oct, 0)"), 2.0));
    let bus = brightness(&render(&held_saw_through("lpf(800hz ~ lfo(2hz) * 1oct, 0)", "width(1)"), 2.0));
    let master = brightness(&render(&held_saw_through("width(1)", "lpf(800hz ~ lfo(2hz) * 1oct, 0)"), 2.0));
    for (place, b) in [("bus", &bus), ("master", &master)] {
        let worst = track[10..150].iter().zip(&b[10..150]).map(|(a, b)| (a - b).abs()).fold(0.0, f64::max);
        assert!(worst < 1.0, "the {place} effect should swing as the track effect does, worst {worst:.2} dB");
    }
}

/// A kick on every beat panned left, and a held saw panned right through
/// `bass_fx`, at 120 BPM for two bars.
fn kick_and_bass(bass_fx: &str, kicks: &str) -> String {
    format!(
        r#"
        synth K = kick(0.9)
        synth B = saw(@pitch) -> adsr(0.001, 0.0, 1.0, 0.005)
        pattern kicks = {{ {kicks} }}
        pattern held = {{ A3:2bars }}
        track kick {{ K plays kicks }}
        track bass {{ B plays held -> {bass_fx} }}
        song s {{
          ctx tempo = 120
          section m {{ kick |> pan(-1) + bass |> pan(1) }}
        }}
        play(s)
    "#
    )
}

/// How bright the right channel of `stereo` is from `from` to `to` seconds:
/// the energy of its sample-to-sample change over its energy.
fn edge(stereo: &[f32], from: f64, to: f64) -> f64 {
    let right: Vec<f32> = stereo.chunks_exact(2).map(|f| f[1]).collect();
    let part = &right[(from * SAMPLE_RATE) as usize..(to * SAMPLE_RATE) as usize];
    let change: f64 = part.windows(2).map(|w| ((w[1] - w[0]) as f64).powi(2)).sum();
    let level: f64 = part.iter().map(|&x| (x as f64).powi(2)).sum();
    change / level.max(1e-18)
}

const EIGHT_KICKS: &str = "C2:4 >> C2:4 >> C2:4 >> C2:4 >> C2:4 >> C2:4 >> C2:4 >> C2:4";

#[test]
fn a_follower_on_the_kick_opens_the_filter_within_its_attack_after_each_kick() {
    let song = kick_and_bass("lpf(200hz ~ follow(kick, attack: 5ms, release: 60ms) * 3oct, 0)", EIGHT_KICKS);
    let mix = render_stereo(&song, 4.0);
    for beat in 1..7 {
        let at = beat as f64 * 0.5;
        // 4.5 ms of the saw is one cycle of A3.
        let window = |from: f64| edge(&mix, at + from, at + from + 0.0045);
        let before = window(-0.02);
        let peak = (0..20).map(|k| window(k as f64 * 0.0045)).fold(0.0, f64::max);
        assert!(peak > 2.0 * before, "beat {beat}: the kick should open the filter, brightness {before:.5} then {peak:.5}");
        // 10 ms after the kick, two attack times, the filter is nearly open.
        let open = window(0.010);
        assert!(open > before + 0.8 * (peak - before), "beat {beat}: 10 ms after the kick the brightness is {open:.5}, on its way from {before:.5} to {peak:.5}");
        // Long after the release the filter is closed again.
        let later = window(0.40);
        assert!(later < 1.2 * before, "beat {beat}: the filter should close again, brightness {later:.5} vs {before:.5}");
    }
    // Without kicks the follower stays at 0 and the filter stays closed.
    let quiet = render_stereo(&kick_and_bass("lpf(200hz ~ follow(kick, attack: 5ms, release: 60ms) * 3oct, 0)", "r:2bars"), 4.0);
    let fixed = render_stereo(&kick_and_bass("lpf(200hz, 0)", "r:2bars"), 4.0);
    let worst = quiet.iter().zip(&fixed).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
    assert!(worst < 1e-3, "a follower that hears silence leaves the filter at its base, worst {worst}");
}

#[test]
fn a_follower_of_a_track_that_does_not_exist_says_so() {
    let error = render_error(&kick_and_bass("lpf(200hz ~ follow(snare) * 3oct, 0)", EIGHT_KICKS));
    assert!(error.contains("snare"), "{error}");
}

#[test]
fn a_follower_of_a_muted_track_hears_silence() {
    let song = kick_and_bass("lpf(200hz ~ follow(kick) * 3oct, 0)", EIGHT_KICKS).replace(
        "track kick { K plays kicks }",
        "track kick {\n  K plays kicks\n  mute: true\n}",
    );
    assert!(song.contains("mute: true"), "{song}");
    let muted = render_stereo(&song, 2.0);
    let fixed = render_stereo(&kick_and_bass("lpf(200hz, 0)", "r:2bars"), 2.0);
    let worst = muted.iter().zip(&fixed).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
    assert!(worst < 1e-3, "the filter stays at its base, worst difference {worst}");
}


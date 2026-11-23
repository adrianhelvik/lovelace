//! What each control of the app's sound editor does to the sound. Each test
//! renders a sound through the whole engine with a control at two positions
//! and measures the difference a musician would hear: how bright the note
//! starts, how fast and how far the brightness or the level swings, which
//! partials sound, and how loud the sum gets.

use lovelace::{render_to_samples, RenderConfig, DEFAULT_RNG_SEED};

const SR: f64 = 44_100.0;

/// Renders `sound` playing `note` (a pitch name) for `seconds`, held from
/// the start of the song, at 120 BPM and velocity 1. Returns the left
/// channel from the note's first sample on.
fn render(sound: &str, note: &str, seconds: f64) -> Vec<f32> {
    // At 120 BPM a whole note (`:1`) lasts 2 seconds.
    let wholes = (seconds / 2.0).max(0.25);
    let lace = format!(
        "ctx tempo = 120\nctx time = 4/4\n\n\
         synth s {{\n  out = {sound}\n}}\n\n\
         pattern p = {{\n  {note}:{len}(velocity: 1.0)\n}}\n\n\
         track t {{\n  s plays p\n}}\n\n\
         section main {{\n  t:8bars\n}}\n\n\
         song tune {{\n  ctx tempo = 120\n  ctx time = 4/4\n  structure {{ main }}\n}}\n\n\
         play(tune)\n",
        len = format_length(wholes),
    );
    let config = RenderConfig { sample_rate: SR, duration_seconds: seconds + 1.0, channels: 2, rng_seed: Some(DEFAULT_RNG_SEED) };
    let samples = render_to_samples(&lace, &config).unwrap_or_else(|e| panic!("`{sound}` does not render: {e}"));
    let left: Vec<f32> = samples.chunks(2).map(|frame| frame[0]).collect();
    let start = left.iter().position(|s| s.abs() > 1e-6).unwrap_or_else(|| panic!("`{sound}` is silent"));
    left[start..].to_vec()
}

/// A note length in whole notes, as the pattern syntax writes it: `1/1`,
/// `2/1`, `1/2`.
fn format_length(wholes: f64) -> String {
    if wholes >= 1.0 { format!("{}/1", wholes.round() as u32) } else { format!("1/{}", (1.0 / wholes).round() as u32) }
}

/// The level of the partial at `freq` in `x`, through a Hann window
/// (Goertzel), as an amplitude.
fn partial(x: &[f32], freq: f64) -> f64 {
    let n = x.len() as f64;
    let w = 2.0 * std::f64::consts::PI * freq / SR;
    let (mut re, mut im) = (0.0, 0.0);
    for (i, &s) in x.iter().enumerate() {
        let hann = 0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / (n - 1.0)).cos();
        let v = s as f64 * hann;
        re += v * (w * i as f64).cos();
        im += v * (w * i as f64).sin();
    }
    2.0 * (re * re + im * im).sqrt() / (n * 0.5)
}

fn db(ratio: f64) -> f64 {
    20.0 * ratio.max(1e-12).log10()
}

fn window(x: &[f32], from_s: f64, to_s: f64) -> &[f32] {
    &x[(from_s * SR) as usize..((to_s * SR) as usize).min(x.len())]
}

/// How much louder the 18th partial of A2 (1980 Hz) is than the fundamental,
/// in dB, over the first 5 to 45 ms of the note: how bright the note starts.
fn start_brightness(sound: &str) -> f64 {
    let x = render(sound, "A2", 1.0);
    let start = window(&x, 0.005, 0.045);
    db(partial(start, 1980.0) / partial(start, 110.0))
}

#[test]
fn the_filter_envelope_amount_sets_how_far_the_brightness_rises_at_the_start() {
    // The envelope peaks at once and falls to nothing over 2 s, so the start
    // hears the cutoff near `300 Hz + amount`.
    let sound = |amount: i32| format!("saw(@pitch) -> lpf_env(300, {amount}, 0.0) -> adsr(0.001, 2.0, 0.0, 0.1)");
    let closed = start_brightness(&sound(0));
    let half = start_brightness(&sound(1500));
    let open = start_brightness(&sound(4000));
    eprintln!("1980 Hz partial against the fundamental at the start: amount 0 {closed:.1} dB, 1500 Hz {half:.1} dB, 4000 Hz {open:.1} dB");
    // A saw's 18th partial sits 25 dB under its fundamental. A 2-pole low-pass
    // at 300 Hz takes about 33 dB more off it. Opened to 4300 Hz, it passes.
    assert!(closed < -50.0, "the closed filter lets the 18th partial through at {closed:.1} dB");
    assert!((open - -25.1).abs() < 4.0, "the opened filter gives the 18th partial {open:.1} dB, want about -25 dB");
    assert!(half > closed + 10.0 && half < open - 3.0, "a smaller amount opens the filter less: {closed:.1} < {half:.1} < {open:.1}");
}

#[test]
fn a_negative_filter_envelope_amount_closes_the_filter_at_the_start() {
    let sound = |amount: i32| format!("saw(@pitch) -> lpf_env(4300, {amount}, 0.0) -> adsr(0.001, 2.0, 0.0, 0.1)");
    let open = start_brightness(&sound(0));
    let closing = start_brightness(&sound(-4000));
    eprintln!("1980 Hz partial at the start: amount 0 {open:.1} dB, -4000 Hz {closing:.1} dB");
    // The envelope falls as the window runs, so the cutoff moves from 300 Hz
    // up to about 700 Hz inside it.
    assert!(closing < open - 15.0, "a negative amount should darken the start: {open:.1} dB, then {closing:.1} dB");
}

/// Renders `sound` playing `pattern`, a pattern body such as `A3:8 >> A3:8`,
/// at 120 BPM. Returns the left channel from the song's start.
fn render_pattern(sound: &str, pattern: &str, seconds: f64) -> Result<Vec<f32>, String> {
    let lace = format!(
        "ctx tempo = 120\nctx time = 4/4\n\n\
         synth s {{\n  out = {sound}\n}}\n\n\
         pattern p = {{\n  {pattern}\n}}\n\n\
         track t {{\n  s plays p\n}}\n\n\
         section main {{\n  t:8bars\n}}\n\n\
         song tune {{\n  ctx tempo = 120\n  ctx time = 4/4\n  structure {{ main }}\n}}\n\n\
         play(tune)\n"
    );
    let config = RenderConfig { sample_rate: SR, duration_seconds: seconds, channels: 2, rng_seed: Some(DEFAULT_RNG_SEED) };
    let samples = render_to_samples(&lace, &config).map_err(|e| e.to_string())?;
    Ok(samples.chunks(2).map(|frame| frame[0]).collect())
}

fn rms(x: &[f32]) -> f64 {
    (x.iter().map(|&s| (s as f64).powi(2)).sum::<f64>() / x.len().max(1) as f64).sqrt()
}

/// A value measured every `hop` seconds over `x`: `measure` of the frame of
/// `frame` seconds that starts there.
fn track(x: &[f32], frame: f64, hop: f64, measure: impl Fn(&[f32]) -> f64) -> Vec<f64> {
    let (frame, hop) = ((frame * SR) as usize, (hop * SR) as usize);
    (0..).map(|i| i * hop).take_while(|&at| at + frame <= x.len()).map(|at| measure(&x[at..at + frame])).collect()
}

/// The strongest rate, in Hz, at which `series` (sampled every `hop`
/// seconds) swings, searched from 0.5 to 20 Hz in steps of 0.05 Hz.
fn swing_rate(series: &[f64], hop: f64) -> f64 {
    let mean = series.iter().sum::<f64>() / series.len() as f64;
    let power = |hz: f64| {
        let w = 2.0 * std::f64::consts::PI * hz * hop;
        let (re, im) = series.iter().enumerate().fold((0.0, 0.0), |(re, im), (i, v)| {
            (re + (v - mean) * (w * i as f64).cos(), im + (v - mean) * (w * i as f64).sin())
        });
        re * re + im * im
    };
    (10..=400).map(|i| i as f64 * 0.05).max_by(|a, b| power(*a).total_cmp(&power(*b))).unwrap()
}

/// How bright a frame is: the energy of its change from sample to sample
/// against its energy, which does not depend on its level.
fn brightness(frame: &[f32]) -> f64 {
    let diff: f64 = frame.windows(2).map(|w| ((w[1] - w[0]) as f64).powi(2)).sum();
    let all: f64 = frame.iter().map(|&s| (s as f64).powi(2)).sum();
    diff / all.max(1e-12)
}

/// The frequency of a pure tone in each frame, from its upward zero
/// crossings, with the fraction of a sample between two samples.
fn tone_frequency(frame: &[f32]) -> f64 {
    let crossings: Vec<f64> = frame
        .windows(2)
        .enumerate()
        .filter(|(_, w)| w[0] < 0.0 && w[1] >= 0.0)
        .map(|(i, w)| i as f64 + (w[0] / (w[0] - w[1])) as f64)
        .collect();
    if crossings.len() < 2 {
        return 0.0;
    }
    (crossings.len() - 1) as f64 * SR / (crossings[crossings.len() - 1] - crossings[0])
}

#[test]
fn an_lfo_on_the_cutoff_swings_the_brightness_at_its_rate() {
    let sound = |octaves: f64| format!("saw(@pitch) -> lpf(700, 0.1) -> modulate(5hz, \"sine\", cutoff: {octaves}) -> adsr(0.001, 0.1, 1.0, 0.1)");
    // Frames of whole cycles of A2 hold the brightness and not the wave's shape.
    let frame = 3.0 / 110.0;
    let still = track(&render(&sound(0.0), "A2", 2.0)[4410..88200], frame, 0.005, brightness);
    let moving = track(&render(&sound(2.0), "A2", 2.0)[4410..88200], frame, 0.005, brightness);
    let spread = |s: &[f64]| s.iter().cloned().fold(f64::MIN, f64::max) / s.iter().cloned().fold(f64::MAX, f64::min);
    let rate = swing_rate(&moving, 0.005);
    eprintln!("cutoff LFO: brightness swings at {rate:.2} Hz, brightest/darkest {:.1}x with 2 octaves, {:.2}x with none", spread(&moving), spread(&still));
    assert!((rate - 5.0).abs() <= 0.1, "the brightness swings at {rate:.2} Hz, want 5 Hz");
    assert!(spread(&moving) > 4.0, "2 octaves each way should swing the brightness a lot: {:.2}x", spread(&moving));
    assert!(spread(&still) < 1.2, "without depth the brightness should hold: {:.2}x", spread(&still));
}

#[test]
fn a_tremolo_depth_of_half_swings_the_level_by_six_db() {
    let sound = |level: f64| format!("sine(@pitch) -> modulate(4hz, \"sine\", level: {level}) -> adsr(0.001, 0.01, 1.0, 0.1)");
    // Frames of one cycle of A4 hold the level and not the wave's shape.
    let frame = 1.0 / 440.0 * 4.0;
    let swing = |level: f64| {
        let levels = track(&render(&sound(level), "A4", 2.0)[4410..88200], frame, 0.002, rms);
        let (lo, hi) = levels.iter().fold((f64::MAX, f64::MIN), |(lo, hi), v| (lo.min(*v), hi.max(*v)));
        (db(hi / lo), swing_rate(&levels, 0.002))
    };
    let (half, rate) = swing(0.5);
    let (none, _) = swing(0.0);
    eprintln!("tremolo: level swings {half:.2} dB at {rate:.2} Hz with depth 0.5, {none:.2} dB with depth 0");
    assert!((half - 6.02).abs() < 0.5, "depth 0.5 swings the level {half:.2} dB, want 6 dB");
    assert!((rate - 4.0).abs() <= 0.1, "the level swings at {rate:.2} Hz, want 4 Hz");
    assert!(none < 0.3, "without depth the level should hold: {none:.2} dB");
}

#[test]
fn an_lfo_on_the_pitch_swings_the_note_by_its_semitones() {
    let sound = "sine(@pitch) -> modulate(5hz, \"sine\", pitch: 1) -> adsr(0.001, 0.01, 1.0, 0.1)";
    let freqs = track(&render(sound, "A4", 2.0)[4410..88200], 0.02, 0.002, tone_frequency);
    let (lo, hi) = freqs.iter().fold((f64::MAX, f64::MIN), |(lo, hi), v| (lo.min(*v), hi.max(*v)));
    let rate = swing_rate(&freqs, 0.002);
    eprintln!("vibrato: A4 swings from {lo:.1} Hz to {hi:.1} Hz at {rate:.2} Hz");
    // A 20 ms frame averages a tenth of the cycle, so the extremes read a
    // little inside one semitone (415.3 Hz and 466.2 Hz).
    assert!(hi > 462.0 && hi < 467.5, "the top of the swing is {hi:.1} Hz, want near 466.2 Hz");
    assert!(lo > 414.0 && lo < 419.0, "the bottom of the swing is {lo:.1} Hz, want near 415.3 Hz");
    assert!((rate - 5.0).abs() <= 0.1, "the pitch swings at {rate:.2} Hz, want 5 Hz");
}

#[test]
fn a_retriggered_lfo_starts_each_note_at_the_start_of_its_cycle_and_a_free_one_runs_with_the_song() {
    // A square LFO with one cycle per beat, full depth: the first half of
    // each cycle is loud, the second half silent. The second note starts
    // half a beat after the first.
    let sound = |retrigger: bool| {
        format!("sine(@pitch) -> modulate(1/4, \"square\", level: 1, retrigger: {retrigger}) -> adsr(0.001, 0.01, 1.0, 0.005)")
    };
    let starts = |retrigger: bool| {
        let x = render_pattern(&sound(retrigger), "A4:8 >> A4:8", 1.0).expect("renders");
        let first = x.iter().position(|s| s.abs() > 1e-6).expect("sounds");
        let second = first + (0.25 * SR) as usize;
        (rms(&x[first + 220..first + 2420]), rms(&x[second + 220..second + 2420]))
    };
    let (a, b) = starts(true);
    eprintln!("retriggered: first note starts at {a:.3}, second at {b:.3}");
    assert!(a > 0.01 && (db(b / a)).abs() < 1.0, "each note should start loud: {a:.3} and {b:.3}");
    let (a, b) = starts(false);
    eprintln!("free: first note starts at {a:.3}, second at {b:.4}");
    assert!(a > 0.01 && b < a * 0.05, "the second note starts in the silent half of the song's cycle: {a:.3} and {b:.4}");
}

#[test]
fn an_lfo_on_the_pitch_after_the_envelope_does_not_build() {
    let error = render_pattern("saw(@pitch) -> adsr(0.01, 0.1, 0.8, 0.1) -> modulate(5hz, \"sine\", pitch: 1)", "A4:4", 0.5)
        .expect_err("a pitch LFO on the sum of the notes has no note to move");
    assert!(error.contains("Move `modulate` before the adsr stage"), "{error}");
    // The level alone works on the sum, as a tremolo.
    render_pattern("saw(@pitch) -> adsr(0.01, 0.1, 0.8, 0.1) -> modulate(5hz, \"sine\", level: 0.5)", "A4:4", 0.5)
        .expect("a level LFO works on the sum of the notes");
}

fn peak(x: &[f32]) -> f64 {
    x.iter().fold(0.0f64, |p, &s| p.max(s.abs() as f64))
}

/// The steady part of a held A3, from 100 ms to 600 ms.
fn held_a3(sound: &str) -> Vec<f32> {
    window(&render(sound, "A3", 1.0), 0.1, 0.6).to_vec()
}

#[test]
fn a_second_oscillator_seven_semitones_up_adds_a_partial_at_that_pitch() {
    let fifth = 220.0 * (7.0f64 / 12.0).exp2();
    let blended = held_a3("sine(@pitch) -> blend(\"sine\", semitones: 7, mix: 0.5) -> adsr(0.005, 0.1, 1.0, 0.1)");
    let alone = held_a3("sine(@pitch) -> blend(\"sine\", semitones: 7, mix: 0) -> adsr(0.005, 0.1, 1.0, 0.1)");
    let (root, partial_at) = (partial(&blended, 220.0), partial(&blended, fifth));
    eprintln!(
        "second oscillator +7 st at mix 0.5: {fifth:.1} Hz at {:.1} dB against the root; at mix 0: {:.1} dB",
        db(partial_at / root),
        db(partial(&alone, fifth) / partial(&alone, 220.0)),
    );
    assert!(db(partial_at / root).abs() < 0.5, "at mix 0.5 the two oscillators sound equally: {:.2} dB", db(partial_at / root));
    assert!(db(partial(&alone, fifth) / partial(&alone, 220.0)) < -60.0, "at mix 0 the second oscillator is silent");
    // Cents move the second oscillator by a fraction of a semitone.
    let detuned = held_a3("sine(@pitch) -> blend(\"sine\", semitones: 7, cents: 20, mix: 0.5) -> adsr(0.005, 0.1, 1.0, 0.1)");
    let sharp = 220.0 * (7.2f64 / 12.0).exp2();
    eprintln!("with 20 cents: {:.1} dB at {sharp:.1} Hz, {:.1} dB at {fifth:.1} Hz", db(partial(&detuned, sharp) / root), db(partial(&detuned, fifth) / root));
    assert!(partial(&detuned, sharp) > 2.0 * partial(&detuned, fifth), "20 cents up moves the partial to {sharp:.1} Hz");
}

#[test]
fn the_sub_adds_a_partial_one_octave_below_the_note() {
    let with_sub = held_a3("saw(@pitch) -> blend(\"saw\", mix: 0, sub: 0.5) -> adsr(0.005, 0.1, 1.0, 0.1)");
    let without = held_a3("saw(@pitch) -> blend(\"saw\", mix: 0, sub: 0) -> adsr(0.005, 0.1, 1.0, 0.1)");
    let sub = db(partial(&with_sub, 110.0) / partial(&with_sub, 220.0));
    eprintln!("sub at 0.5: 110 Hz at {sub:.1} dB against the root, {:.1} dB without", db(partial(&without, 110.0) / partial(&without, 220.0)));
    // A saw of peak 1 has a fundamental of 2/pi. The sub's sine at 0.5 sits
    // 20 log10(0.5 pi / 2) = 2.1 dB under it.
    assert!((sub - -2.1).abs() < 0.5, "the sub at 0.5 sits {sub:.1} dB under the root, want about -2.1 dB");
    assert!(partial(&without, 110.0) < partial(&without, 220.0) * 1e-3, "no sub, no partial an octave down");
}

#[test]
fn noise_fills_the_space_between_the_partials() {
    let gap = 770.0; // between the 3rd and the 4th partial of A3
    let hiss = held_a3("saw(@pitch) -> blend(\"saw\", mix: 0, noise: 0.3) -> adsr(0.005, 0.1, 1.0, 0.1)");
    let clean = held_a3("saw(@pitch) -> blend(\"saw\", mix: 0, noise: 0) -> adsr(0.005, 0.1, 1.0, 0.1)");
    let (h, c) = (db(partial(&hiss, gap) / partial(&hiss, 220.0)), db(partial(&clean, gap) / partial(&clean, 220.0)));
    eprintln!("noise 0.3: {gap} Hz at {h:.1} dB against the root, {c:.1} dB without");
    assert!(h > c + 30.0, "noise should raise the level between partials: {c:.1} dB, then {h:.1} dB");
}

#[test]
fn a_second_oscillator_a_sub_and_noise_never_peak_above_the_oscillator_alone() {
    let level = |sound: &str| peak(&render(sound, "A2", 1.0));
    for head in ["saw(@pitch)", "square(@pitch)", "sine(@pitch)"] {
        let alone = level(&format!("{head} -> adsr(0.005, 0.1, 1.0, 0.1)"));
        for wave in ["saw", "square", "triangle", "sine"] {
            for (semitones, mix, sub, noise) in [(0, 0.5, 0.0, 0.0), (0, 1.0, 1.0, 1.0), (7, 0.5, 0.5, 0.2), (12, 0.3, 1.0, 0.0), (-12, 0.7, 0.0, 1.0)] {
                let sound = format!("{head} -> blend(\"{wave}\", semitones: {semitones}, mix: {mix}, sub: {sub}, noise: {noise}) -> adsr(0.005, 0.1, 1.0, 0.1)");
                let blended = level(&sound);
                // A wave the head does not have, such as a square under a
                // sine, may reach the full level of its own wave.
                let ceiling = alone.max(level(&format!("{wave}(@pitch) -> adsr(0.005, 0.1, 1.0, 0.1)")));
                assert!(blended <= ceiling * 1.02, "{sound} peaks at {blended:.3}, above {ceiling:.3}");
            }
        }
    }
}

#[test]
fn a_blended_note_starts_without_a_click() {
    // The largest step from one sample to the next in the note's first 10 ms.
    let largest_step = |sound: &str| {
        let x = render(sound, "A2", 1.0);
        x[..441].windows(2).fold(0.0f64, |m, w| m.max((w[1] - w[0]).abs() as f64))
    };
    let alone = largest_step("saw(@pitch) -> adsr(0.002, 0.1, 1.0, 0.1)");
    let blended = largest_step("saw(@pitch) -> blend(\"square\", semitones: 7, mix: 0.5, sub: 0.4, noise: 0.1) -> adsr(0.002, 0.1, 1.0, 0.1)");
    eprintln!("largest step in the first 10 ms: {alone:.4} alone, {blended:.4} blended");
    assert!(blended <= alone * 1.1, "the blended start steps by {blended:.4}, the oscillator alone by {alone:.4}");
}

#[test]
fn a_blend_after_the_envelope_does_not_build() {
    let error = render_pattern("saw(@pitch) -> adsr(0.01, 0.1, 0.8, 0.1) -> blend(\"saw\", semitones: 7)", "A4:4", 0.5)
        .expect_err("a blend on the sum of the notes has no note to follow");
    assert!(error.contains("Move `blend` before the adsr stage"), "{error}");
}

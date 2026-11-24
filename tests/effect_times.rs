//! A time given to a built-in or an effect is the time the song asks for.
//!
//! `5ms`, `0.2s` and `1beat` are not floats, so reading a time with
//! `as_float().unwrap_or(default)` quietly gave every song that wrote a
//! duration the default instead. Two kinds of test guard that:
//!
//! * `…_forms_agree`: a time written as a duration renders exactly what the
//!   same time written as a plain number does.
//! * `…_directional`: two very different times, written as durations, render
//!   differently, in the direction the time says.
//!
//! A time that is given but is not a time is an error that names the effect
//! and the parameter, not a default.

use lovelace::{render_to_samples, RenderConfig};

const SAMPLE_RATE: f64 = 44100.0;

/// A song with one synth playing `played`, a pattern named in `patterns`,
/// at 120 BPM (a beat is 0.5 s).
fn try_render_patterns(synth: &str, patterns: &str, played: &str, seconds: f64) -> Result<Vec<f32>, String> {
    let source = format!(
        "{patterns}\n\
         synth s = {synth}\n\
         track t {{ s plays {played} }}\n\
         section sec {{ t }}\n\
         song sng {{ ctx tempo = 120\n sec }}\n\
         play(sng)\n"
    );
    let config = RenderConfig { sample_rate: SAMPLE_RATE, duration_seconds: seconds, channels: 2, rng_seed: Some(7) };
    render_to_samples(&source, &config).map_err(|error| error.to_string())
}

/// A song with one synth playing one pattern.
fn try_render_song(synth: &str, pattern: &str, seconds: f64) -> Result<Vec<f32>, String> {
    try_render_patterns(synth, &format!("pattern p = {{ {pattern} }}"), "p", seconds)
}

/// A steady A4 sine (440 Hz: a synth plays at the pitch of its note, so a
/// frequency written in the oscillator does not count), held for 2 s, through
/// `chain`.
fn render_chain(chain: &str, seconds: f64) -> Vec<f32> {
    let synth = format!("sine(@pitch) -> adsr(0.001, 0.0, 1.0, 0.05) -> {chain}");
    try_render_song(&synth, "A4:1", seconds).unwrap_or_else(|error| panic!("{chain} should render: {error}"))
}

/// Noise that starts at full level, falls to `sustain` within 50 ms and is
/// held for 2 s, through `chain`. It has high frequencies for a de-esser.
fn render_noise(sustain: f64, chain: &str, seconds: f64) -> Vec<f32> {
    let synth = format!("noise() -> adsr(0.001, 0.02, {sustain}, 0.3) -> {chain}");
    try_render_song(&synth, "A4:1", seconds).unwrap_or_else(|error| panic!("{chain} should render: {error}"))
}

/// An A4 sine that starts at full level, falls to `sustain` within 50 ms and
/// is held for 2 s, through `chain`.
fn render_decaying(sustain: f64, chain: &str, seconds: f64) -> Vec<f32> {
    let synth = format!("sine(@pitch) -> adsr(0.001, 0.05, {sustain}, 0.3) -> {chain}");
    try_render_song(&synth, "A4:1", seconds).unwrap_or_else(|error| panic!("{chain} should render: {error}"))
}

/// The RMS level between `from` and `to` seconds, both channels.
fn level(samples: &[f32], from: f64, to: f64) -> f64 {
    let (start, end) = ((from * SAMPLE_RATE) as usize * 2, (to * SAMPLE_RATE) as usize * 2);
    let slice = &samples[start..end.min(samples.len())];
    (slice.iter().map(|s| (*s as f64).powi(2)).sum::<f64>() / slice.len() as f64).sqrt()
}

/// The level of the highest frequencies between `from` and `to` seconds: the
/// RMS of the difference between neighbouring frames, left channel. Low
/// frequencies nearly cancel in it.
fn high_level(samples: &[f32], from: f64, to: f64) -> f64 {
    let (start, end) = ((from * SAMPLE_RATE) as usize, (to * SAMPLE_RATE) as usize);
    let frames = end.min(samples.len() / 2) - start;
    let sum: f64 = (start..start + frames).map(|i| ((samples[i * 2] - samples[(i - 1) * 2]) as f64).powi(2)).sum();
    (sum / frames as f64).sqrt()
}

fn assert_same(label: &str, a: &[f32], b: &[f32]) {
    assert_eq!(a.len(), b.len(), "{label}: the renders differ in length");
    let worst = a.iter().zip(b).map(|(x, y)| (x - y).abs()).fold(0.0f32, f32::max);
    assert!(worst < 1e-4, "{label}: the renders differ by {worst}");
    assert!(level(a, 0.0, 0.5) > 1e-4, "{label}: the render is silent, so it proves nothing");
}

/// Generate a test that renders `$duration` and `$plain`, the same effect with
/// a time written as a duration and as a plain number, and asserts the same
/// samples.
macro_rules! forms_agree {
    ($name:ident, $duration:expr, $plain:expr) => {
        #[test]
        fn $name() {
            let duration = render_chain($duration, 1.0);
            let plain = render_chain($plain, 1.0);
            assert_same(&format!("{} against {}", $duration, $plain), &duration, &plain);
        }
    };
}

// ── The forms agree ─────────────────────────────────────────────────────────

forms_agree!(comb_time_forms_agree, "comb(2ms, 0.8, 0.0, 1.0)", "comb(0.002, 0.8, 0.0, 1.0)");
forms_agree!(comb_object_time_forms_agree, "comb({ time: 2ms, feedback: 0.8 })", "comb({ time: 0.002, feedback: 0.8 })");
/// The same, on noise: only noise has the high frequencies a de-esser acts on.
macro_rules! forms_agree_on_noise {
    ($name:ident, $duration:expr, $plain:expr) => {
        #[test]
        fn $name() {
            let duration = render_noise(0.5, $duration, 1.0);
            let plain = render_noise(0.5, $plain, 1.0);
            assert_same(&format!("{} against {}", $duration, $plain), &duration, &plain);
        }
    };
}

forms_agree_on_noise!(
    deess_times_forms_agree,
    "deess(6500hz, -40, 8, 1ms, 30ms, 1.0)",
    "deess(6500hz, -40, 8, 0.001, 0.03, 1.0)"
);
forms_agree_on_noise!(
    deess_object_times_forms_agree,
    "deess({ attack: 1ms, release: 30ms, threshold: -40 })",
    "deess({ attack: 0.001, release: 0.03, threshold: -40 })"
);
forms_agree!(
    delay_mod_time_forms_agree,
    "delay_mod(100ms, lfo(1), 0.0, 0.3, 0.5)",
    "delay_mod(0.1, lfo(1), 0.0, 0.3, 0.5)"
);
forms_agree!(stutter_times_forms_agree, "stutter(125ms, 250ms)", "stutter(0.125, 0.25)");
forms_agree!(delay_time_forms_agree, "delay(100ms, 0.3, 0.5)", "delay(0.1, 0.3, 0.5)");
forms_agree!(gate_times_forms_agree, "gate(-30, 3ms, 40ms, 0.0, 1.0)", "gate(-30, 0.003, 0.04, 0.0, 1.0)");
forms_agree!(
    gate_object_times_forms_agree,
    "gate({ threshold: -30, attack: 3ms, release: 40ms })",
    "gate({ threshold: -30, attack: 0.003, release: 0.04 })"
);
forms_agree!(limit_release_forms_agree, "limit(-12db, 40ms)", "limit(-12db, 0.04)");
forms_agree!(limit_object_release_forms_agree, "limit({ ceiling: -12db, release: 40ms })", "limit({ ceiling: -12db, release: 0.04 })");
forms_agree!(
    doubler_times_forms_agree,
    "doubler(30ms, 2ms, 0.35, 0.5)",
    "doubler(0.03, 0.002, 0.35, 0.5)"
);
forms_agree!(
    compress_times_forms_agree,
    "compress(-30, 4, 3ms, 300ms, 0.0)",
    "compress(-30, 4, 0.003, 0.3, 0.0)"
);
forms_agree!(
    compress_window_forms_agree,
    "compress(-30, 4, 3ms, 300ms, 0.0, 6.0, \"rms\", 20ms)",
    "compress(-30, 4, 0.003, 0.3, 0.0, 6.0, \"rms\", 0.02)"
);
forms_agree!(
    reverb_predelay_forms_agree,
    "reverb(0.8, 0.5, 0.3, 0.5, 30ms)",
    "reverb(0.8, 0.5, 0.3, 0.5, 0.03)"
);
forms_agree!(vibrato_depth_forms_agree, "vibrato(5, 2ms, 1.0)", "vibrato(5, 0.002, 1.0)");
forms_agree!(chorus_depth_forms_agree, "chorus(1, 8ms, 0.5)", "chorus(1, 8, 0.5)");
forms_agree!(
    multiband_times_forms_agree,
    "multiband([150, 2500], threshold: -30, attack: 3ms, release: 300ms)",
    "multiband([150, 2500], threshold: -30, attack: 0.003, release: 0.3)"
);

#[test]
fn a_delay_in_a_second_is_a_delay_in_a_thousand_milliseconds() {
    let seconds = render_chain("delay(1s, 0.3, 0.5)", 1.5);
    let milliseconds = render_chain("delay(1000ms, 0.3, 0.5)", 1.5);
    assert_same("1s against 1000ms", &seconds, &milliseconds);
}

// ── Different times sound different ─────────────────────────────────────────

#[test]
fn comb_time_sets_which_frequencies_it_boosts_directional() {
    // A comb with positive feedback boosts a sine whose period fits the delay
    // a whole number of times and cuts one that fits half a time. A4 has a
    // period of 2.27 ms: a 2.27 ms comb boosts it, a 1.14 ms comb cuts it.
    // The default time of 12 ms fits it 5.3 times, so a comb that ignores its
    // time cannot tell the two apart.
    let boosted = level(&render_chain("comb(2.27ms, 0.8, 0.0, 1.0)", 1.0), 0.5, 0.6);
    let cut = level(&render_chain("comb(1.14ms, 0.8, 0.0, 1.0)", 1.0), 0.5, 0.6);
    assert!(cut < boosted * 0.3, "a 1.14 ms comb must cut A4 and a 2.27 ms comb boost it: {cut:.4} vs {boosted:.4}");
}

#[test]
fn doubler_time_sets_how_the_copies_add_directional() {
    // The doubler adds two taps, 1.5 ms either side of its time. At A4 their
    // average is a copy weighted by cos(2π · 440 Hz · 1.5 ms) = −0.54. A copy
    // 6.82 ms late (three whole periods) is therefore partly against the
    // note and the sum falls to about 0.23 of the note's level. A copy 5.68
    // ms late (two and a half periods) is partly with it, 0.77.
    let in_phase = level(&render_chain("doubler(6.82ms, 0.0, 0.35, 0.5)", 1.0), 0.4, 0.6);
    let anti_phase = level(&render_chain("doubler(5.68ms, 0.0, 0.35, 0.5)", 1.0), 0.4, 0.6);
    // With the 22 ms default, 9.7 periods, a doubler that ignores its time
    // gives one level for both.
    assert!(in_phase < anti_phase * 0.5, "a 6.82 ms copy must take the level down and a 5.68 ms copy lift it: {in_phase:.4} vs {anti_phase:.4}");
}

#[test]
fn delay_mod_time_sets_where_the_echo_falls_directional() {
    // A 10 ms blip, echoed 100 ms or 400 ms later. Between 0.09 s and 0.14 s
    // the 100 ms echo sounds and the 400 ms one has not come.
    let blip = |time: &str| {
        let synth = format!(
            "sine(@pitch) -> adsr(0.001, 0.01, 0.0, 0.001) -> delay_mod({time}, lfo(1), 0.0, 0.0, 1.0)"
        );
        try_render_song(&synth, "C4:1", 1.0).expect("delay_mod should render")
    };
    let near = level(&blip("100ms"), 0.09, 0.14);
    let far = level(&blip("400ms"), 0.09, 0.14);
    assert!(near > far * 5.0, "a 100 ms delay must echo at 0.1 s and a 400 ms delay not: {near:.5} vs {far:.5}");
}

#[test]
fn deess_attack_sets_how_fast_it_reduces_directional() {
    // Noise, loud above the threshold from the first millisecond. A 1 ms
    // attack has the reduction in by 5 ms, a 50 ms attack has not.
    let early = |attack: &str| {
        let chain = format!("deess(6500hz, -40, 20, {attack}, 30ms, 1.0)");
        high_level(&render_noise(1.0, &chain, 0.5), 0.005, 0.015)
    };
    let fast = early("1ms");
    let slow = early("50ms");
    assert!(slow > fast * 1.3, "a 50 ms attack must still be letting the noise through at 10 ms: {slow:.4} vs {fast:.4}");
}

#[test]
fn deess_release_sets_how_long_it_holds_the_reduction_directional() {
    // Noise that is loud for 20 ms and then 40 dB down, under the −45 dB
    // threshold. A 5 ms release has given the highs back by 0.1 s; a 400 ms
    // release is still holding them down, by half.
    let late = |release: &str| {
        let chain = format!("deess(6500hz, -45, 20, 1ms, {release}, 1.0)");
        high_level(&render_noise(0.01, &chain, 0.5), 0.10, 0.15)
    };
    let fast = late("5ms");
    let slow = late("400ms");
    assert!(slow < fast * 0.7, "a 400 ms release must still hold the reduction at 0.1 s: {slow:.5} vs {fast:.5}");
}

#[test]
fn gate_release_sets_how_long_it_stays_open_directional() {
    // The level falls under the −30 dB threshold at about 50 ms. A 1 ms
    // release has closed the gate by 0.15 s. A 500 ms release has not.
    let tail = |release: &str| level(&render_decaying(0.02, &format!("gate(-30, 1ms, {release}, 0.0, 1.0)"), 0.5), 0.12, 0.2);
    let fast = tail("1ms");
    let slow = tail("500ms");
    assert!(slow > fast * 3.0, "a 500 ms release must still be open at 0.15 s: {slow:.5} vs {fast:.5}");
}

#[test]
fn gate_attack_sets_how_fast_it_opens_directional() {
    let early = |attack: &str| level(&render_chain(&format!("gate(-30, {attack}, 20ms, 0.0, 1.0)"), 0.5), 0.002, 0.012);
    let fast = early("1ms");
    let slow = early("100ms");
    assert!(fast > slow * 3.0, "a 100 ms attack must still be shut at 7 ms: {slow:.5} vs {fast:.5}");
}

#[test]
fn limit_release_sets_how_fast_the_gain_comes_back_directional() {
    // A peak over a −30 dB ceiling, then a sustain a fifth of it, which is
    // under it. A 1 ms release has the gain back by 0.2 s; a 500 ms one has
    // not.
    let sustain = |release: &str| level(&render_decaying(0.2, &format!("limit(-30db, {release})"), 0.5), 0.2, 0.3);
    let fast = sustain("1ms");
    let slow = sustain("500ms");
    assert!(slow < fast * 0.8, "a 500 ms release must still hold the gain down at 0.25 s: {slow:.4} vs {fast:.4}");
}

#[test]
fn compress_release_sets_how_fast_the_gain_comes_back_directional() {
    let sustain = |release: &str| {
        level(&render_decaying(0.02, &format!("compress(-20, 8, 1ms, {release}, 0.0)"), 0.6), 0.25, 0.35)
    };
    let fast = sustain("5ms");
    let slow = sustain("500ms");
    assert!(slow < fast * 0.8, "a 500 ms release must still hold the gain down at 0.3 s: {slow:.5} vs {fast:.5}");
}

fn render_hat(decay: &str) -> Vec<f32> {
    let source = format!(
        "pattern p = {{ C2:1(velocity: 1.0) }}\n\
         track t {{ hat({decay}) plays p }}\n\
         section sec {{ t }}\n\
         song sng {{ ctx tempo = 120\n sec }}\n\
         play(sng)\n"
    );
    let config = RenderConfig { sample_rate: SAMPLE_RATE, duration_seconds: 0.5, channels: 2, rng_seed: Some(7) };
    render_to_samples(&source, &config).expect("hat should render")
}

#[test]
fn hat_decay_sets_how_long_the_hat_rings_directional() {
    let closed = level(&render_hat("10ms"), 0.2, 0.3);
    let open = level(&render_hat("300ms"), 0.2, 0.3);
    assert!(open > closed * 5.0, "a 300 ms hat must still ring at 0.25 s and a 10 ms hat not: {open:.5} vs {closed:.5}");
}

#[test]
fn hat_decay_forms_agree() {
    assert_same("hat(120ms) against hat(0.12)", &render_hat("120ms"), &render_hat("0.12"));
}

// ── Times in beats ──────────────────────────────────────────────────────────

/// Notes that fall between the beats: the second and third of a triplet.
const OFF_GRID: &str = "pattern base = { C4:12 E4:12 G4:12 C5:4 }";

fn render_transformed(transform: &str) -> Vec<f32> {
    let patterns = format!("{OFF_GRID}\npattern moved = base |> {transform}");
    try_render_patterns("saw(@pitch) -> adsr(0.001, 0.05, 0.5, 0.05)", &patterns, "moved", 1.5)
        .unwrap_or_else(|error| panic!("{transform} should render: {error}"))
}

fn assert_differ(label: &str, a: &[f32], b: &[f32]) {
    let n = a.len().min(b.len());
    let worst = a[..n].iter().zip(&b[..n]).map(|(x, y)| (x - y).abs()).fold(0.0f32, f32::max);
    assert!(worst > 1e-3, "{label}: the renders are the same");
}

#[test]
fn quantize_grid_in_a_duration_is_that_many_beats() {
    // A beat is 0.5 s at 120 BPM.
    let beat = render_transformed("quantize(1beat)");
    assert_same("quantize(1beat) against quantize(1.0)", &beat, &render_transformed("quantize(1.0)"));
    assert_same("quantize(500ms) against quantize(1.0)", &render_transformed("quantize(500ms)"), &beat);
    assert_differ("quantize(1beat) against the quarter-beat default", &beat, &render_transformed("quantize(0.25)"));
}

#[test]
fn humanize_time_in_a_duration_is_that_many_beats() {
    // 10 ms is 0.02 beats at 120 BPM.
    let moved = render_transformed("humanize(10ms)");
    assert_same("humanize(10ms) against humanize(0.02)", &moved, &render_transformed("humanize(0.02)"));
    assert_differ("humanize(10ms) against no jitter", &moved, &render_transformed("humanize(0.0)"));
}

#[test]
fn seq_step_in_a_duration_is_that_many_beats() {
    let sweep = |step: &str| {
        let synth = format!("saw(110hz) -> adsr(0.001, 0.0, 1.0, 0.05) -> lpf_mod(300hz, seq([0, 1], {step}), 4000.0)");
        try_render_song(&synth, "C4:1", 1.5).unwrap_or_else(|error| panic!("seq({step}) should render: {error}"))
    };
    let one_beat = sweep("1beat");
    assert_same("seq step 1beat against 1.0", &one_beat, &sweep("1.0"));
    assert_same("seq step 500ms against 1.0", &sweep("500ms"), &one_beat);
    assert_differ("seq step 1beat against the quarter-beat default", &one_beat, &sweep("0.25"));
}

// ── A time that is not a time is an error ───────────────────────────────────

#[test]
fn a_time_that_is_not_a_time_is_an_error_that_names_the_effect_and_the_parameter() {
    for (chain, effect, parameter) in [
        ("comb(\"slow\", 0.5)", "comb", "time"),
        ("comb({ time: -12.0db })", "comb", "time"),
        ("gate(-30, \"fast\", 0.05)", "gate", "attack"),
        ("gate({ release: 440hz })", "gate", "release"),
        ("deess(6500hz, -30, 4, \"fast\", 0.05)", "deess", "attack"),
        ("deess({ release: true })", "deess", "release"),
        ("limit(-1db, \"slow\")", "limit", "release"),
        ("compress(-20, 4, 0.01, \"slow\")", "compress", "release"),
        ("doubler(\"wide\")", "doubler", "time"),
        ("reverb(0.8, 0.5, 0.3, 0.5, \"long\")", "reverb", "predelay"),
        ("delay_mod(\"long\", lfo(1), 0.0, 0.3, 0.5)", "delay_mod", "time"),
        ("stutter(\"fast\", 0.25)", "stutter", "length"),
        ("stutter(0.1, \"fast\")", "stutter", "retrigger"),
        ("chorus(1, \"deep\", 0.5)", "chorus", "depth"),
        ("vibrato(5, \"deep\", 1.0)", "vibrato", "depth"),
        ("lpf_mod(300hz, seq([0, 1], \"fast\"), 4000.0)", "seq", "step"),
    ] {
        let synth = format!("sine(@pitch) -> adsr(0.001, 0.0, 1.0, 0.05) -> {chain}");
        let error = try_render_song(&synth, "C4:1", 0.2).expect_err(&format!("{chain} must not render"));
        assert!(
            error.contains(&format!("{parameter} of {effect}()")),
            "{chain}: the error must name the {parameter} of {effect}(), got: {error}"
        );
    }
}

#[test]
fn a_negative_time_is_an_error_not_a_clamp() {
    for chain in ["gate(-30, 0.001, -0.5)", "comb(-0.002)", "limit(-1db, -1)"] {
        let synth = format!("sine(@pitch) -> adsr(0.001, 0.0, 1.0, 0.05) -> {chain}");
        let error = try_render_song(&synth, "C4:1", 0.2).expect_err(&format!("{chain} must not render"));
        assert!(error.contains("zero or more"), "{chain}: got {error}");
    }
}

#[test]
fn a_time_left_out_keeps_the_effects_default() {
    // The same effect with its parameters left out and with its documented
    // defaults written plainly must agree: leaving a time out is not an error.
    let left_out = render_noise(0.5, "deess(6500hz)", 0.5);
    let written = render_noise(0.5, "deess(6500hz, -26, 4, 0.002, 0.08, 1.0)", 0.5);
    assert_same("deess defaults", &left_out, &written);
    let left_out = render_chain("comb(0.012)", 0.5);
    let written = render_chain("comb(0.012, 0.4, 0.25, 1.0)", 0.5);
    assert_same("comb defaults", &left_out, &written);
}

// ── A note value in beats ───────────────────────────────────────────────────

/// `1/16` is a sixteenth note everywhere in the language: a pattern's `:16`
/// and `1/16` both fill 0.25 beats. A grid or a step written as a fraction is
/// that note, not the 0.0625 that the fraction divides to.
#[test]
fn quantize_grid_as_a_note_value_is_that_note() {
    let sixteenth = render_transformed("quantize(1/16)");
    assert_same("quantize(1/16) against quantize(0.25)", &sixteenth, &render_transformed("quantize(0.25)"));
    assert_differ(
        "quantize(1/16) against a grid of 0.0625 beats",
        &sixteenth,
        &render_transformed("quantize(0.0625)"),
    );
    // A quarter note is a beat.
    assert_same("quantize(1/4) against quantize(1.0)", &render_transformed("quantize(1/4)"), &render_transformed("quantize(1.0)"));
}

#[test]
fn humanize_time_as_a_note_value_is_that_note() {
    // A 1/64 note is 0.0625 beats.
    assert_same(
        "humanize(1/64) against humanize(0.0625)",
        &render_transformed("humanize(1/64)"),
        &render_transformed("humanize(0.0625)"),
    );
    assert_differ(
        "humanize(1/64) against a jitter of 1/64 of a beat",
        &render_transformed("humanize(1/64)"),
        &render_transformed("humanize(0.015625)"),
    );
}

#[test]
fn seq_step_as_a_note_value_is_that_note() {
    let sweep = |step: &str| {
        let synth = format!("saw(110hz) -> adsr(0.001, 0.0, 1.0, 0.05) -> lpf_mod(300hz, seq([0, 1], {step}), 4000.0)");
        try_render_song(&synth, "C4:1", 1.5).unwrap_or_else(|error| panic!("seq({step}) should render: {error}"))
    };
    // 1/8 is half a beat, which is 0.25 s at 120 BPM.
    assert_same("seq step 1/8 against 0.5", &sweep("1/8"), &sweep("0.5"));
    assert_differ("seq step 1/8 against 0.125 beats", &sweep("1/8"), &sweep("0.125"));
}

// ── A duration given as a rate is one cycle ─────────────────────────────────

/// How many times a second the level of `samples` rises and falls between
/// `from` and `to` seconds: the zero crossings of its 5 ms RMS envelope about
/// its mean, which are two for each cycle.
fn pulse_hz(samples: &[f32], from: f64, to: f64) -> f64 {
    let block = (0.005 * SAMPLE_RATE) as usize;
    let first = (from * SAMPLE_RATE) as usize / block;
    let last = ((to * SAMPLE_RATE) as usize / block).min(samples.len() / 2 / block);
    let envelope: Vec<f64> = (first..last)
        .map(|b| {
            let frames = &samples[b * block * 2..(b + 1) * block * 2];
            (frames.iter().map(|s| (*s as f64).powi(2)).sum::<f64>() / frames.len() as f64).sqrt()
        })
        .collect();
    let mean = envelope.iter().sum::<f64>() / envelope.len() as f64;
    let crossings = envelope.windows(2).filter(|w| (w[0] - mean) * (w[1] - mean) < 0.0).count();
    crossings as f64 / 2.0 / (to - from)
}

#[test]
fn tremolo_rate_as_a_note_value_is_one_cycle_of_that_note() {
    // An eighth note is 0.25 s at 120 BPM: one cycle in 0.25 s pulses at 4 Hz.
    let pulses = |chain: &str| pulse_hz(&render_chain(chain, 2.0), 0.25, 1.75);
    for chain in ["tremolo(rate: 1/8, depth: 1.0)", "tremolo(1/8, 1.0)"] {
        let hz = pulses(chain);
        assert!((hz - 4.0).abs() < 0.4, "{chain} must pulse at 4 Hz at 120 BPM, it pulses at {hz} Hz");
    }
    // The same note at twice the length is half the rate.
    let hz = pulses("tremolo(rate: 1/4, depth: 1.0)");
    assert!((hz - 2.0).abs() < 0.4, "tremolo(rate: 1/4) must pulse at 2 Hz at 120 BPM, it pulses at {hz} Hz");
    // A plain number is still a number of Hz.
    let hz = pulses("tremolo(rate: 4, depth: 1.0)");
    assert!((hz - 4.0).abs() < 0.4, "tremolo(rate: 4) must pulse at 4 Hz, it pulses at {hz} Hz");
}

#[test]
fn tremolo_rate_as_a_duration_is_one_cycle_of_that_length() {
    let pulses = |chain: &str| pulse_hz(&render_chain(chain, 2.0), 0.25, 1.75);
    let hz = pulses("tremolo(rate: 250ms, depth: 1.0)");
    assert!((hz - 4.0).abs() < 0.4, "tremolo(rate: 250ms) must pulse at 4 Hz, it pulses at {hz} Hz");
    // A beat is 0.5 s at 120 BPM.
    let hz = pulses("tremolo(rate: 1beat, depth: 1.0)");
    assert!((hz - 2.0).abs() < 0.4, "tremolo(rate: 1beat) must pulse at 2 Hz at 120 BPM, it pulses at {hz} Hz");
}

/// A rate written as a duration or as a note value renders what the same rate
/// written as a number of Hz renders, at 120 BPM (a beat is 0.5 s, an eighth
/// note 0.25 s, so one cycle per eighth note is 4 Hz).
macro_rules! rates_agree {
    ($name:ident, $hz:expr, $others:expr) => {
        #[test]
        fn $name() {
            let in_hz = render_chain($hz, 1.0);
            for other in $others {
                assert_same(&format!("{other} against {}", $hz), &render_chain(other, 1.0), &in_hz);
            }
        }
    };
}

rates_agree!(
    tremolo_rate_forms_agree,
    "tremolo(rate: 4, depth: 0.8)",
    ["tremolo(rate: 1/8, depth: 0.8)", "tremolo(rate: 250ms, depth: 0.8)", "tremolo(1/8, 0.8)", "tremolo({ speed: 1/8, depth: 0.8 })"]
);
rates_agree!(
    vibrato_rate_forms_agree,
    "vibrato(rate: 4, depth: 0.004)",
    ["vibrato(rate: 1/8, depth: 0.004)", "vibrato(rate: 250ms, depth: 0.004)", "vibrato({ rate: 1/8, depth: 0.004 })"]
);
rates_agree!(
    chorus_rate_forms_agree,
    "chorus(4, 8, 0.5)",
    ["chorus(1/8, 8, 0.5)", "chorus(250ms, 8, 0.5)", "chorus(rate: 1/8, depth: 8, mix: 0.5)"]
);
rates_agree!(
    flanger_rate_forms_agree,
    "flanger(4, 0.7, 0.5)",
    ["flanger(1/8, 0.7, 0.5)", "flanger(250ms, 0.7, 0.5)", "flanger(rate: 1/8, depth: 0.7, feedback: 0.5)"]
);
rates_agree!(
    phaser_rate_forms_agree,
    "phaser(4, 0.7, 4)",
    ["phaser(1/8, 0.7, 4)", "phaser(250ms, 0.7, 4)", "phaser(rate: 1/8, depth: 0.7, stages: 4)"]
);
rates_agree!(
    doubler_rate_forms_agree,
    "doubler(0.03, 0.01, 4, 0.5)",
    ["doubler(0.03, 0.01, 1/8, 0.5)", "doubler(0.03, 0.01, 250ms, 0.5)", "doubler({ time: 0.03, depth: 0.01, speed: 1/8, mix: 0.5 })"]
);
rates_agree!(
    lfo_rate_forms_agree,
    "lpf_mod(300hz, lfo(4), 4000.0)",
    ["lpf_mod(300hz, lfo(1/8), 4000.0)", "lpf_mod(300hz, lfo(250ms), 4000.0)", "lpf_mod(300hz, lfo(rate: 1/8), 4000.0)"]
);

#[test]
fn a_rate_follows_the_tempo_when_it_is_a_note_value_and_not_when_it_is_a_number() {
    let at = |tempo: u32, chain: &str| {
        let source = format!(
            "pattern p = {{ A4:1 }}\n\
             synth s = sine(@pitch) -> adsr(0.001, 0.0, 1.0, 0.05) -> {chain}\n\
             track t {{ s plays p }}\n\
             section sec {{ t }}\n\
             song sng {{ ctx tempo = {tempo}\n sec }}\n\
             play(sng)\n"
        );
        let config = RenderConfig { sample_rate: SAMPLE_RATE, duration_seconds: 2.0, channels: 2, rng_seed: Some(7) };
        pulse_hz(&render_to_samples(&source, &config).expect("should render"), 0.25, 1.75)
    };
    // An eighth note at 60 BPM is 0.5 s.
    let slow = at(60, "tremolo(rate: 1/8, depth: 1.0)");
    assert!((slow - 2.0).abs() < 0.4, "1/8 at 60 BPM must pulse at 2 Hz, it pulses at {slow} Hz");
    // 250 ms is 250 ms at any tempo.
    let fixed = at(60, "tremolo(rate: 250ms, depth: 1.0)");
    assert!((fixed - 4.0).abs() < 0.4, "250ms at 60 BPM must pulse at 4 Hz, it pulses at {fixed} Hz");
}

#[test]
fn a_rate_that_is_not_a_rate_is_an_error_that_names_the_effect_and_the_parameter() {
    for (chain, effect) in [
        ("tremolo(rate: \"fast\")", "tremolo"),
        ("tremolo(rate: 0ms)", "tremolo"),
        ("vibrato(rate: \"fast\")", "vibrato"),
        ("chorus(\"fast\", 5, 0.5)", "chorus"),
        ("flanger(\"fast\")", "flanger"),
        ("phaser(0ms)", "phaser"),
        ("doubler(0.03, 0.01, \"fast\")", "doubler"),
    ] {
        let synth = format!("sine(@pitch) -> adsr(0.001, 0.0, 1.0, 0.05) -> {chain}");
        let error = try_render_song(&synth, "C4:1", 0.2).expect_err(&format!("{chain} must not render"));
        assert!(error.contains(&format!("rate of {effect}()")), "{chain}: the error must name the rate of {effect}(), got: {error}");
    }
}

// ── humanize ────────────────────────────────────────────────────────────────

/// `humanize(time: 10ms, velocity: 0.15)` is how the spec and the examples
/// write it. The jitter is a length, so a plain number is beats like every
/// other length of a pattern, and a duration is read at the tempo: 10 ms is
/// 0.02 beats at 120 BPM.
#[test]
fn humanize_by_name_reads_the_time_and_the_velocity() {
    let named = render_transformed("humanize(time: 10ms, velocity: 0.15)");
    assert_same("humanize(time: 10ms, velocity: 0.15) against humanize(0.02, 0.15)", &named, &render_transformed("humanize(0.02, 0.15)"));
    assert_differ("humanize(time: 10ms, velocity: 0.15) against no jitter", &named, &render_transformed("humanize(0.0, 0.0)"));
    // The time and the velocity are not swapped or dropped.
    assert_differ("a time of 10ms against a time of 40ms", &named, &render_transformed("humanize(time: 40ms, velocity: 0.15)"));
    assert_differ("a velocity of 0.15 against a velocity of 0.6", &named, &render_transformed("humanize(time: 10ms, velocity: 0.6)"));
}

#[test]
fn humanize_plain_time_is_beats_not_milliseconds() {
    // 5 ms is 0.01 beats at 120 BPM, and 0.01 ms is a millionth of a beat.
    assert_same(
        "humanize(0.01) against humanize(5ms)",
        &render_transformed("humanize(0.01)"),
        &render_transformed("humanize(5ms)"),
    );
    assert_differ(
        "humanize(0.01) against a jitter of 0.01 ms",
        &render_transformed("humanize(0.01)"),
        &render_transformed("humanize(0.01ms)"),
    );
}

/// The spec names the unit of `humanize`'s time, and it is the unit the code
/// reads. SPEC.md once wrote `humanize(time: ms, …)` while every song, test and
/// the VM counted beats.
#[test]
fn the_spec_names_beats_as_the_unit_of_humanize_time() {
    let spec = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/SPEC.md")).expect("SPEC.md should be readable");
    let signature = spec
        .lines()
        .find(|line| line.starts_with("pattern |> humanize("))
        .expect("SPEC.md lists the humanize transform in 7.6");
    assert!(signature.contains("time: beats"), "7.6 must name the unit of humanize's time, got: {signature}");
    assert!(!signature.contains("time: ms"), "humanize's time is not in milliseconds, got: {signature}");
    let beats = spec
        .split("- **Beats** for")
        .nth(1)
        .and_then(|rest| rest.split("- **Hz**").next())
        .expect("4.6.2b lists the parameters whose plain number is beats");
    assert!(beats.contains("humanize"), "4.6.2b must list humanize among them, got: {beats}");
}

// ── A curve or a modulator on a time ────────────────────────────────────────

const LINE: &str = "line { 0: 0.002, 1bars: 0.012 }";

/// An effect whose timeline moves a time parameter keeps doing so: the curve
/// renders and changes the sound against the curve's start held still.
#[test]
fn a_curve_on_a_time_that_the_timeline_moves_still_works() {
    for (moving, held) in [
        // The time of delay.
        ("delay(line { 0: 0.05, 1bars: 0.4 }, 0.5, 0.5)", "delay(0.05, 0.5, 0.5)"),
        // The depth of vibrato, and its rate.
        ("vibrato(5, line { 0: 0.0005, 1bars: 0.01 }, 1.0)", "vibrato(5, 0.0005, 1.0)"),
        ("vibrato(line { 0: 1, 1bars: 12 }, 0.006, 1.0)", "vibrato(1, 0.006, 1.0)"),
        // The rate of tremolo.
        ("tremolo(line { 0: 1, 1bars: 12 }, 1.0)", "tremolo(1, 1.0)"),
    ] {
        let moving_render = render_chain(moving, 2.0);
        let held_render = render_chain(held, 2.0);
        assert_differ(&format!("{moving} against {held}"), &moving_render, &held_render);
    }
}

/// An effect that has no timeline for a time parameter refuses a curve on it.
/// It used to drop the curve and play the parameter's default.
#[test]
fn a_curve_on_a_time_the_effect_cannot_move_is_an_error_that_names_the_effect_and_the_parameter() {
    for (chain, effect, parameter) in [
        (format!("comb({LINE}, 0.5)"), "comb", "time"),
        (format!("gate(-30, {LINE}, 0.05)"), "gate", "attack"),
        (format!("gate({{ release: {LINE} }})"), "gate", "release"),
        (format!("deess(6500hz, -30, 4, {LINE}, 0.05)"), "deess", "attack"),
        (format!("limit(-1db, {LINE})"), "limit", "release"),
        (format!("compress(-20, 4, 0.01, {LINE})"), "compress", "release"),
        (format!("doubler({LINE})"), "doubler", "time"),
        (format!("reverb(0.8, 0.5, 0.3, 0.5, {LINE})"), "reverb", "predelay"),
        (format!("delay_mod({LINE}, lfo(1), 0.0, 0.3, 0.5)"), "delay_mod", "time"),
        (format!("stutter({LINE}, 0.25)"), "stutter", "length"),
        (format!("stutter(0.1, {LINE})"), "stutter", "retrigger"),
        (format!("chorus(1, {LINE}, 0.5)"), "chorus", "depth"),
        // A rate is read the same way.
        ("flanger(line { 0: 1, 1bars: 4 })".to_string(), "flanger", "rate"),
        ("phaser(line { 0: 1, 1bars: 4 })".to_string(), "phaser", "rate"),
        ("chorus(line { 0: 1, 1bars: 4 }, 5, 0.5)".to_string(), "chorus", "rate"),
        ("doubler(0.03, 0.01, line { 0: 1, 1bars: 4 })".to_string(), "doubler", "rate"),
    ] {
        let synth = format!("sine(@pitch) -> adsr(0.001, 0.0, 1.0, 0.05) -> {chain}");
        let error = try_render_song(&synth, "C4:1", 0.2).expect_err(&format!("{chain} must not render"));
        assert!(
            error.contains(&format!("{parameter} of {effect}()")),
            "{chain}: the error must name the {parameter} of {effect}(), got: {error}"
        );
    }
}

/// A modulator or a per-note value on such a time is refused as well, and so
/// is one on a parameter the timeline moves (it moves with a curve only).
#[test]
fn a_modulator_or_a_per_note_value_on_a_time_is_an_error_that_names_the_effect_and_the_parameter() {
    for (synth, effect, parameter) in [
        // A modulator, after the `adsr`.
        ("sine(@pitch) -> adsr(0.001, 0.0, 1.0, 0.05) -> comb(0.01 ~ lfo(1/4) * 20%, 0.5)", "comb", "time"),
        // A value that follows the note, which is moved before the `adsr`.
        ("sine(@pitch) -> comb(0.002 + @velocity * 0.01, 0.5) -> adsr(0.001, 0.0, 1.0, 0.05)", "comb", "time"),
        ("sine(@pitch) -> gate(-30, 0.002 + @velocity * 0.01, 0.05) -> adsr(0.001, 0.0, 1.0, 0.05)", "gate", "attack"),
        ("sine(@pitch) -> delay(0.2 + @velocity * 0.1, 0.5, 0.5) -> adsr(0.001, 0.0, 1.0, 0.05)", "delay", "time"),
        ("sine(@pitch) -> vibrato(5, 0.002 + @velocity * 0.004, 1.0) -> adsr(0.001, 0.0, 1.0, 0.05)", "vibrato", "depth"),
        ("sine(@pitch) -> tremolo(2 + @velocity * 4, 1.0) -> adsr(0.001, 0.0, 1.0, 0.05)", "tremolo", "rate"),
    ] {
        let error = try_render_song(synth, "C4:1", 0.2).expect_err(&format!("{synth} must not render"));
        assert!(
            error.contains(parameter) && error.contains(&format!("{effect}()")),
            "{synth}: the error must name the {parameter} of {effect}(), got: {error}"
        );
    }
}

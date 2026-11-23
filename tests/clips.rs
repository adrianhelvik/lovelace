//! The clips of a track, `plays [ hook at bar(1) for 2bars { loop: true } ]`:
//! where each clip plays, what its settings do to the sound, and the errors a
//! musician sees when one is wrong.

use lovelace::{render_to_samples_capped, Parser, RenderConfig};

fn render(source: &str) -> Vec<f32> {
    let config = RenderConfig { sample_rate: 8000.0, duration_seconds: 4.0, channels: 2, rng_seed: Some(7) };
    render_to_samples_capped(source, &config).unwrap_or_else(|e| panic!("{e}\n{source}"))
}

/// A song at 120 BPM in 4/4, so a bar is 2 seconds. `patterns` declares the
/// patterns, and the track `lead` plays `plays`.
fn song(patterns: &str, plays: &str) -> String {
    format!(
        "synth lead_sound = saw(@pitch) -> adsr(0.005, 0.05, 0.7, 0.05)
{patterns}
track lead {{
  lead_sound plays {plays}
}}
section main {{ lead:2bars }}
song tune {{ ctx tempo = 120  ctx time = 4/4  structure {{ main }} }}
play(tune)
"
    )
}

const HOOK: &str = "pattern hook = { C4:4 >> E4:4 }";

fn assert_same(a: &str, b: &str) {
    let (x, y) = (render(a), render(b));
    assert!(x.iter().any(|s| s.abs() > 1e-3), "the song is silent\n{a}");
    assert_eq!(x.len(), y.len(), "\n--- one ---\n{a}\n--- two ---\n{b}");
    let worst = x.iter().zip(&y).map(|(p, q)| (p - q).abs()).fold(0.0f32, f32::max);
    assert!(worst == 0.0, "the songs differ by up to {worst}\n--- one ---\n{a}\n--- two ---\n{b}");
}

fn peak(samples: &[f32]) -> f32 {
    samples.iter().fold(0.0f32, |m, s| m.max(s.abs()))
}

fn errors(source: &str) -> Vec<String> {
    Parser::parse(source).errors.iter().map(|e| e.to_string()).collect()
}

#[test]
fn a_clip_plays_its_pattern_from_its_place() {
    assert_same(
        &song(&format!("{HOOK}\npattern late = {{ r:1 >> C4:4 >> E4:4 }}"), "late"),
        &song(HOOK, "[ hook at bar(1) for 1bars ]"),
    );
}

#[test]
fn a_clip_can_start_off_the_bar() {
    assert_same(
        &song(&format!("{HOOK}\npattern late = {{ r:4/4 >> r:4 >> C4:4 >> E4:4 }}"), "late"),
        &song(HOOK, "[ hook at beat(5) for 2beats ]"),
    );
}

#[test]
fn a_note_that_crosses_the_end_of_its_clip_ends_there() {
    assert_same(
        &song("pattern long = { C4:1 }\npattern short = { C4:2 }", "short"),
        &song("pattern long = { C4:1 }", "[ long at bar(0) for 2beats ]"),
    );
}

#[test]
fn a_note_that_starts_after_its_clip_ends_is_not_played() {
    assert_same(&song(HOOK, "[ hook at bar(0) for 1beats ]"), &song("pattern one = { C4:4 }", "one"));
}

#[test]
fn a_looped_clip_repeats_its_pattern_with_its_rests_until_it_ends() {
    assert_same(
        &song(
            "pattern hit = { C4:8 >> r:8 >> r:4 }\npattern hits = { C4:8 >> r:8 >> r:4 >> C4:8 >> r:8 >> r:4 >> C4:8 >> r:8 }",
            "hits",
        ),
        &song("pattern hit = { C4:8 >> r:8 >> r:4 }", "[ hit at bar(0) for 5beats { loop: true } ]"),
    );
}

#[test]
fn a_loop_with_a_length_repeats_at_that_length() {
    assert_same(
        &song("pattern hit = { C4:8 }\npattern hits = { C4:8 >> r:3/8 >> C4:8 }", "hits"),
        &song("pattern hit = { C4:8 }", "[ hit at bar(0) for 3beats { loop: 2beats } ]"),
    );
}

#[test]
fn a_muted_clip_plays_nothing() {
    let muted = render(&song(HOOK, "[ hook at bar(0) for 2beats { mute: true } ]"));
    assert_eq!(peak(&muted), 0.0);
    assert_same(
        &song(HOOK, "[ hook at bar(0) for 2beats { mute: true }, hook at bar(1) for 2beats ]"),
        &song(HOOK, "[ hook at bar(1) for 2beats ]"),
    );
}

#[test]
fn a_transposed_clip_moves_its_notes() {
    assert_same(
        &song(&format!("{HOOK}\npattern up = {{ D4:4 >> F#4:4 }}"), "up"),
        &song(HOOK, "[ hook at bar(0) for 2beats { transpose: 2 } ]"),
    );
}

#[test]
fn a_clip_gain_scales_the_velocity_of_its_notes() {
    assert_same(
        &song(&format!("{HOOK}\npattern soft = {{ C4:4(velocity: 0.4) >> E4:4(velocity: 0.4) }}"), "soft"),
        &song(HOOK, "[ hook at bar(0) for 2beats { gain: 0.5 } ]"),
    );
}

#[test]
fn a_fade_scales_each_note_by_where_it_starts() {
    // Over four quarter notes, a fade in of 2 beats gives 0 and 0.5, and a
    // fade out of 2 beats gives 1 and 0.5, of the velocity 0.8.
    assert_same(
        &song(
            "pattern four = { C4:4 >> D4:4 >> E4:4 >> F4:4 }\npattern faded = { C4:4(velocity: 0.0) >> D4:4(velocity: 0.4) >> E4:4 >> F4:4(velocity: 0.4) }",
            "faded",
        ),
        &song("pattern four = { C4:4 >> D4:4 >> E4:4 >> F4:4 }", "[ four at bar(0) for 4beats { fade_in: 2beats  fade_out: 2beats } ]"),
    );
}

#[test]
fn clips_that_overlap_play_together() {
    assert_same(
        &song(&format!("{HOOK}\npattern both = {{ C4:4 >> E4:4 + r:8 >> C4:4 >> E4:4 }}"), "both"),
        &song(HOOK, "[ hook at bar(0) for 2beats, hook at beat(0.5) for 2beats ]"),
    );
}

#[test]
fn a_clip_name_and_settings_that_do_not_sound_change_nothing() {
    assert_same(
        &song(HOOK, "[ hook at bar(1) for 2beats ]"),
        &song(HOOK, "[ hook \"Hook\" at bar(1) for 2beats { color: \"#ffffff\"  note: \"Louder\"  locked: true } ]"),
    );
}

#[test]
fn a_clip_of_a_pattern_that_does_not_exist_is_an_error_with_its_line() {
    let source = song(HOOK, "[ hook at bar(0) for 1bars,\n    hok at bar(1) for 1bars ]");
    let line = source.lines().position(|l| l.contains("hok at")).unwrap() + 1;
    assert_eq!(
        errors(&source),
        [format!("{line}:5: In track `lead`, a clip plays `hok`, but the song has no pattern `hok`. Declare it with `pattern hok = {{ … }}`.")]
    );
}

#[test]
fn a_clip_that_lasts_no_time_is_an_error() {
    assert_eq!(
        errors(&song(HOOK, "[ hook at bar(0) for 0bars ]")),
        ["4:41: The clip `hook` of track `lead` lasts no time. Give it a length above 0, such as `for 4bars`."]
    );
}

#[test]
fn a_clip_before_the_start_of_the_song_is_an_error() {
    assert_eq!(
        errors(&song(HOOK, "[ hook at bar(-1) for 1bars ]")),
        ["4:30: The clip `hook` of track `lead` starts at `bar(-1)`, before the start of the song. The song starts at `bar(0)`."]
    );
}

#[test]
fn a_clip_setting_that_does_not_exist_is_an_error_that_lists_the_settings() {
    assert_eq!(
        errors(&song(HOOK, "[ hook at bar(0) for 1bars { volume: 0.5 } ]")),
        ["4:49: In the clip `hook` of track `lead`, `volume` is not a setting. A clip can set loop, mute, transpose, gain, fade_in, fade_out, color, note and locked."]
    );
}

#[test]
fn the_example_of_the_specification_plays() {
    let source = "synth lead_sound = saw(@pitch) -> adsr(0.005, 0.05, 0.7, 0.05)
pattern lead_hook \"Hook\" = { C5:4 >> A#4:8 >> G#4:8 >> C5:2 }
pattern lead_notes = { F4:4 >> G#4:4 >> C5:2 }

track lead \"Lead\" {
  lead_sound plays [
    lead_hook at bar(0) for 8bars { loop: true },
    lead_hook \"Answer\" at bar(8) for 4bars { transpose: 2  color: \"#e0a030\" },
    lead_notes at beat(50) for 6beats { mute: true },
  ]
}
section main { lead:14bars }
song tune { ctx tempo = 120  ctx time = 4/4  structure { main } }
play(tune)
";
    assert!(errors(source).is_empty(), "{:?}", errors(source));
    assert!(peak(&render(source)) > 1e-3);
}

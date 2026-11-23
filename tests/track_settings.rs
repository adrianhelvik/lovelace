//! The `key: value` settings of a track, `group`, `off(…)`, `marker` and the
//! `section "…" at … to …` range: what they do to the sound, and the errors a
//! musician sees when one is wrong.

use lovelace::{render_to_samples_capped, Parser, RenderConfig};

fn render(source: &str) -> Vec<f32> {
    let config = RenderConfig { sample_rate: 8000.0, duration_seconds: 2.0, channels: 2, rng_seed: Some(7) };
    render_to_samples_capped(source, &config).unwrap_or_else(|e| panic!("{e}\n{source}"))
}

/// A song of two tracks, `low` and `high`. `low_extra` goes in the `low`
/// block, `high_extra` in the `high` block, and `before` before the song.
fn song(low_extra: &str, high_extra: &str, before: &str) -> String {
    format!(
        "synth low_sound = saw(@pitch) -> adsr(0.01, 0.1, 0.6, 0.1)
synth high_sound = sine(@pitch) -> adsr(0.01, 0.1, 0.6, 0.1)
pattern low_notes = {{ C3:2 >> G3:2 }}
pattern high_notes = {{ E5:2 >> C5:2 }}
track low {{
  low_sound plays low_notes -> lpf(900hz)
  {low_extra}
}}
track high {{
  high_sound plays high_notes
  {high_extra}
}}
{before}
section main {{ low:1bars + high:1bars }}
song tune {{ ctx tempo = 120  structure {{ main }} }}
play(tune)
"
    )
}

/// The same song with only the `high` track in its section.
fn high_only() -> String {
    song("", "", "").replace("low:1bars + high:1bars", "high:1bars")
}

fn low_only(low_chain: &str) -> String {
    song("", "", "")
        .replace("low:1bars + high:1bars", "low:1bars")
        .replace("-> lpf(900hz)", low_chain)
}

fn assert_same(a: &str, b: &str) {
    let (x, y) = (render(a), render(b));
    assert!(x.iter().any(|s| s.abs() > 1e-3), "the song is silent\n{a}");
    assert_eq!(x.len(), y.len());
    let worst = x.iter().zip(&y).map(|(p, q)| (p - q).abs()).fold(0.0f32, f32::max);
    assert!(worst == 0.0, "the songs differ by up to {worst}\n--- one ---\n{a}\n--- two ---\n{b}");
}

fn errors(source: &str) -> Vec<String> {
    Parser::parse(source).errors.iter().map(|e| e.to_string()).collect()
}

#[test]
fn a_muted_track_plays_nothing() {
    assert_same(&song("mute: true", "", ""), &high_only());
}

#[test]
fn a_track_that_is_not_muted_plays() {
    assert_same(&song("mute: false", "", ""), &song("", "", ""));
}

#[test]
fn a_soloed_track_silences_the_others() {
    assert_same(&song("", "solo: true", ""), &high_only());
}

#[test]
fn a_solo_safe_track_plays_while_another_is_soloed() {
    assert_same(&song("solo_safe: true", "solo: true", ""), &song("", "", ""));
}

#[test]
fn a_track_with_its_effects_bypassed_plays_them_as_if_they_were_not_there() {
    let bypassed = song("bypass: true", "", "").replace("low:1bars + high:1bars", "low:1bars");
    assert_same(&bypassed, &low_only(""));
}

#[test]
fn an_effect_that_is_off_passes_the_sound_through() {
    assert_same(&low_only("-> off(lpf(900hz)) -> drive(0.3)"), &low_only("-> drive(0.3)"));
    assert_same(&low_only("-> drive(0.3) -> off(lpf(900hz))"), &low_only("-> drive(0.3)"));
}

#[test]
fn a_muted_group_silences_its_tracks() {
    assert_same(&song("group: lows", "", "group lows { mute: true }"), &high_only());
}

#[test]
fn a_soloed_group_silences_the_tracks_outside_it() {
    assert_same(&song("", "group: highs", "group highs { solo: true }"), &high_only());
}

#[test]
fn a_solo_plays_a_track_in_a_muted_group() {
    assert_same(&song("", "group: highs\n  solo: true", "group highs { mute: true }"), &high_only());
}

#[test]
fn a_group_level_scales_the_fader_of_its_tracks() {
    let grouped = song("group: lows", "", "group lows { volume: 0.5 }");
    let faded = song("", "", "").replace("low:1bars", "low:1bars |> fader(0.5)");
    assert_same(&grouped, &faded);
}

#[test]
fn a_group_with_no_settings_changes_nothing() {
    assert_same(&song("group: lows", "", "group lows \"Lows\" { }"), &song("", "", ""));
}

#[test]
fn markers_and_named_stretches_of_the_timeline_play_nothing() {
    let marked = song("", "", "marker \"Drop\" at bar(1) { color: \"#e0a030\" }\nsection \"Intro\" at bar(0) to bar(1)");
    assert_same(&marked, &song("", "", ""));
}

#[test]
fn a_track_setting_that_does_not_exist_is_an_error_that_lists_the_settings() {
    let found = errors(&song("colour: \"#fff\"", "", ""));
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].starts_with("7:3: In track `low`, `colour` is not a setting."), "{found:?}");
    assert!(found[0].contains("mute, solo, solo_safe, bypass, group, delay, color, icon and note"), "{found:?}");
}

#[test]
fn a_solo_that_is_not_true_or_false_is_an_error() {
    let found = errors(&song("", "solo: maybe", ""));
    assert_eq!(found, ["11:9: In track `high`, `solo` is `true` or `false`, not `maybe`."]);
}

#[test]
fn a_track_in_a_group_that_does_not_exist_is_an_error_that_lists_the_groups() {
    let found = errors(&song("group: drumz", "", "group beats { }"));
    assert_eq!(
        found,
        ["7:10: In track `low`, there is no group `drumz`. The groups are beats. Declare it with `group drumz { }`."]
    );
}

#[test]
fn a_marker_before_the_start_of_the_song_is_an_error() {
    let found = errors(&song("", "", "marker \"Pickup\" at bar(-1)"));
    assert_eq!(
        found,
        ["13:20: In marker \"Pickup\", `bar(-1)` is before the start of the song. The song starts at `bar(0)`."]
    );
}

#[test]
fn a_named_stretch_that_ends_before_it_starts_is_an_error() {
    let found = errors(&song("", "", "section \"Intro\" at bar(4) to bar(2)"));
    assert_eq!(found, ["13:30: In section \"Intro\", the end `bar(2)` must come after the start `bar(4)`."]);
}

#[test]
fn a_group_named_with_a_word_of_the_language_is_an_error_that_offers_another_name() {
    let found = errors(&song("", "", "group drums { }"));
    assert_eq!(found, ["13:7: The language uses the word `drums`, so a group cannot take it as its identifier. Try `drums_group`."]);
}

#[test]
fn a_group_level_below_zero_is_an_error() {
    let found = errors(&song("", "", "group lows { volume: -1 }"));
    assert_eq!(found, ["13:22: In group `lows`, `volume` is a level such as `0.8` or `-3db`, not this value."]);
}

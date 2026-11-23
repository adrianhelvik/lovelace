//! Tempo and meter changes, `tempo 60 at bar(1)` and `time 3/4 at bar(2)`:
//! tracks run across a change, and every note, curve and effect timed in
//! beats follows it.

use lovelace::{render_to_samples_capped, Parser, RenderConfig};

const RATE: f64 = 8000.0;

fn render_for(source: &str, seconds: f64) -> Vec<f32> {
    let config = RenderConfig { sample_rate: RATE, duration_seconds: seconds, channels: 2, rng_seed: Some(7) };
    render_to_samples_capped(source, &config).unwrap_or_else(|e| panic!("{e}\n{source}"))
}

/// A song at 120 BPM in 4/4, so a bar is 2 seconds until a change. `head`
/// holds the changes and the patterns. The track `lead` plays `plays`,
/// followed by `rest` (its effects and settings), over `bars` bars.
fn song(head: &str, plays: &str, rest: &str, bars: u32) -> String {
    format!(
        "ctx tempo = 120
ctx time = 4/4
{head}
synth lead_sound = saw(@pitch) -> adsr(0.005, 0.05, 0.7, 0.05)
track lead {{
  lead_sound plays {plays}{rest}
}}
section main {{ lead:{bars}bars }}
song tune {{ ctx tempo = 120  ctx time = 4/4  structure {{ main }} }}
play(tune)
"
    )
}

/// The frame of the first sample louder than silence.
fn onset(samples: &[f32]) -> usize {
    samples.iter().position(|s| s.abs() > 1e-4).expect("the song is silent") / 2
}

/// A saw starts at 0, so its first loud sample is a frame or two after the
/// note starts.
fn assert_starts_at(samples: &[f32], seconds: f64) {
    let want = (seconds * RATE) as usize;
    let got = onset(samples);
    assert!((want..want + 3).contains(&got), "the note starts on frame {got}, want {want}");
}

/// The frame after the last sample louder than silence.
fn end(samples: &[f32]) -> usize {
    samples.iter().rposition(|s| s.abs() > 1e-4).expect("the song is silent") / 2 + 1
}

fn worst(a: &[f32], b: &[f32]) -> f32 {
    assert_eq!(a.len(), b.len());
    a.iter().zip(b).map(|(x, y)| (x - y).abs()).fold(0.0f32, f32::max)
}

fn errors(source: &str) -> Vec<String> {
    Parser::parse(source).errors.iter().map(|e| e.to_string()).collect()
}

#[test]
fn a_note_after_a_tempo_change_starts_where_the_new_tempo_puts_it() {
    // Bar 1 starts at 2 s. At 60 BPM, beat 5 is a second later.
    let source = song("tempo 60 at bar(1)\npattern late = { r:1 >> r:4 >> C4:4 }", "late", "", 2);
    assert_starts_at(&render_for(&source, 5.0), 3.0);
}

#[test]
fn a_note_after_two_tempo_changes_starts_where_both_put_it() {
    // 2 s for bar 0, 4 s for bar 1 at 60 BPM, then beat 9 at 240 BPM.
    let source = song("tempo 60 at bar(1)\ntempo 240 at bar(2)\npattern late = { r:1 >> r:1 >> r:4 >> C4:4 }", "late", "", 3);
    assert_starts_at(&render_for(&source, 8.0), 6.25);
}

#[test]
fn a_note_across_a_tempo_change_lasts_its_beats_at_each_tempo() {
    // From beat 2 to beat 6: two beats at 120 BPM, then two at 60 BPM. The
    // note ends at 4 s, and its release lasts 0.05 s more.
    let source = song("tempo 60 at bar(1)\npattern long = { r:2 >> C4:1 }", "long", "", 2);
    let samples = render_for(&source, 6.0);
    assert_starts_at(&samples, 1.0);
    let (off, release_end) = ((4.0 * RATE) as usize, (4.06 * RATE) as usize);
    assert!((off..release_end).contains(&end(&samples)), "the note sounds until frame {}, want {off} to {release_end}", end(&samples));
}

#[test]
fn a_clip_after_a_tempo_change_starts_where_the_new_tempo_puts_it() {
    let source = song("tempo 60 at bar(1)\npattern hook = { C4:4 }", "[ hook at beat(5) for 1beats ]", "", 2);
    assert_starts_at(&render_for(&source, 5.0), 3.0);
}

#[test]
fn a_fader_curve_in_bars_follows_the_tempo_change() {
    // Bar 2 sounds at 2 s + 4 s.
    let notes = "pattern held = { C4:1 >> C4:1 >> C4:1 }";
    let base = song(&format!("tempo 60 at bar(1)\n{notes}"), "held", "", 3);
    let in_bars = base.replace("lead:3bars", "lead:3bars |> fader(line { 0bars: 1, 2bars: 0 })");
    let in_seconds = base.replace("lead:3bars", "lead:3bars |> fader(line { 0: 1, 6: 0 })");
    let (a, b) = (render_for(&in_bars, 8.0), render_for(&in_seconds, 8.0));
    assert!(a.iter().any(|x| x.abs() > 1e-3));
    assert_eq!(worst(&a, &b), 0.0);
}

#[test]
fn an_echo_timed_in_beats_follows_the_tempo_change() {
    // One short note on beat 4, the first beat at 60 BPM. Its echo comes a
    // beat later at the new tempo: 1 s after the note, not 0.5 s.
    let source = song("tempo 60 at bar(1)\npattern hit = { r:1 >> C4:16 }", "hit", " -> delay(1beats, 0.0, 1.0)", 2);
    let samples = render_for(&source, 5.0);
    let window = |from: f64, to: f64| {
        samples[(from * RATE) as usize * 2..(to * RATE) as usize * 2].iter().fold(0.0f32, |m, s| m.max(s.abs()))
    };
    assert!(window(2.45, 2.55) < 1e-3, "an echo half a second after the note: {}", window(2.45, 2.55));
    assert!(window(3.0, 3.1) > 1e-2, "no echo a second after the note: {}", window(3.0, 3.1));
}

#[test]
fn a_time_change_keeps_every_note_in_its_place() {
    let notes = "pattern hook = { C4:4 >> E4:4 >> G4:4 >> C5:4 >> C4:4 >> E4:4 >> G4:4 >> C5:4 }";
    let changed = song(&format!("time 3/4 at bar(1)\n{notes}"), "hook", "", 2);
    let plain = song(notes, "hook", "", 2);
    assert_eq!(worst(&render_for(&changed, 4.5), &render_for(&plain, 4.5)), 0.0);
}

#[test]
fn a_track_delay_moves_every_note_later() {
    let delayed = song("pattern hook = { C4:4 >> E4:4 }", "hook", "\n  delay: 0.5beats", 1);
    let moved = song("pattern hook = { r:8 >> C4:4 >> E4:4 }", "hook", "", 1);
    let (a, b) = (render_for(&delayed, 2.5), render_for(&moved, 2.5));
    assert!(a.iter().any(|x| x.abs() > 1e-3));
    assert_eq!(worst(&a, &b), 0.0);
}

#[test]
fn a_track_delay_below_0_moves_every_note_earlier_and_cuts_what_falls_before_the_song() {
    let delayed = song("pattern hook = { C4:4 >> E4:4 }", "hook", "\n  delay: -0.5beats", 1);
    let moved = song("pattern hook = { C4:8 >> E4:4 }", "hook", "", 1);
    assert_eq!(worst(&render_for(&delayed, 2.5), &render_for(&moved, 2.5)), 0.0);
}

#[test]
fn a_tempo_of_0_is_an_error_with_its_line() {
    assert_eq!(
        errors(&song("tempo 0 at bar(1)", "{ C4:4 }", "", 1)),
        ["3:7: In `tempo 0 at bar(1)`, the tempo must be above 0 BPM, such as `tempo 98`."]
    );
}

#[test]
fn a_change_before_the_start_of_the_song_is_an_error_with_its_line() {
    assert_eq!(
        errors(&song("tempo 90 at bar(-1)", "{ C4:4 }", "", 1)),
        ["3:13: In `tempo 90 at bar(-1)`, `bar(-1)` is before the start of the song. The song starts at `bar(0)`."]
    );
}

#[test]
fn two_changes_of_one_kind_at_one_place_are_an_error_with_the_line_of_the_second() {
    assert_eq!(
        errors(&song("tempo 90 at bar(2)\ntime 3/4 at bar(2)\ntempo 100 at bar(2)", "{ C4:4 }", "", 1)),
        ["5:1: The song changes its tempo twice at `bar(2)`. Keep one of the two lines."]
    );
}

#[test]
fn a_time_signature_that_is_not_a_ratio_is_an_error() {
    assert_eq!(
        errors(&song("time 3 at bar(2)", "{ C4:4 }", "", 1)),
        ["3:6: In `time 3 at bar(2)`, the time signature is written like `3/4`, with both numbers above 0."]
    );
}

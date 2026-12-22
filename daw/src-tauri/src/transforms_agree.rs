//! A pattern transform plays the same notes wherever the song plays: from
//! its text on its own, and from the notes the DAW shows and bounces.

use crate::lace_import::import_lace_source;

const SR: f64 = crate::audio::SAMPLE_RATE as f64;

/// A bar of melody with a rest inside it and one at its end, played as `plays`
/// says. `more` holds extra declarations.
fn song(more: &str, plays: &str) -> String {
    format!(
        "synth pluck = sine(@pitch) -> adsr(0.005, 0.05, 0.6, 0.05)
pattern melody = {{ A4:8(velocity: 0.9) >> C5:4(velocity: 0.5) >> r:8 >> [E5 G5]:8(velocity: 0.7) >> A5:8 >> r:4 }}
pattern answer = {{ D4:4 >> F4:4 >> r:2 }}
{more}
track lead {{ pluck plays {plays} }}
section verse {{ lead }}
song tune {{ ctx tempo = 120; verse }}
play(tune)
"
    )
}

/// The furthest the DAW's bounce is from a render of the text, as a sample.
fn difference(source: &str) -> f32 {
    let session = import_lace_source(source, None).unwrap_or_else(|e| panic!("{e}\n{source}"));
    let bounce = crate::mixdown::render_mix(&session, &std::env::temp_dir(), None).expect("bounce");
    let seconds = bounce.len() as f64 / 2.0 / SR;
    let config = lovelace::RenderConfig { sample_rate: SR, duration_seconds: seconds, channels: 2, rng_seed: None };
    let played = lovelace::render_to_samples_capped(source, &config).unwrap_or_else(|e| panic!("{e}\n{source}"));
    let loudest = played.iter().fold(0.0f32, |peak, s| peak.max(s.abs()));
    assert!(loudest > 0.05, "the text is silent:\n{source}");
    let at = |samples: &[f32], i: usize| samples.get(i).copied().unwrap_or(0.0);
    (0..bounce.len().max(played.len())).map(|i| (at(&bounce, i) - at(&played, i)).abs()).fold(0.0, f32::max)
}

fn assert_agrees(more: &str, plays: &str) {
    let source = song(more, plays);
    let worst = difference(&source);
    assert!(worst < 1e-3, "the DAW is {worst} off the text for\n{source}");
}

#[test]
fn a_plain_pattern_agrees() {
    assert_agrees("", "melody");
}

#[test]
fn every_transform_agrees_where_a_track_plays_it() {
    for transform in [
        "transpose(5)",
        "pan(-0.6)",
        "volume(line { 0beats: 1.0, 4beats: 0.2 })",
        "transpose(-12)",
        "reverse",
        "invert",
        "invert(E5)",
        "stretch(2)",
        "stretch(0.5)",
        "volume(0.4)",
        "quantize(0.75)",
        "quantize(1/4, 0.5)",
        "fade_in(2beats)",
        "fade_out(1bars)",
        "silence(1beats)",
        "reverse |> transpose(7)",
        "stretch(0.5) |> reverse |> invert",
    ] {
        assert_agrees("", &format!("(melody |> {transform})"));
    }
}

#[test]
fn a_transform_agrees_inside_a_pattern() {
    assert_agrees("pattern canon = melody |> reverse |> invert", "canon");
    assert_agrees("pattern twice = { melody >> answer >> melody }", "twice");
    assert_agrees("pattern both = { melody >> melody |> transpose(3) }", "both");
    assert_agrees("pattern slow = answer |> stretch(2) |> volume(0.5)", "slow");
}

#[test]
fn the_rests_of_a_phrase_agree_when_another_follows() {
    assert_agrees("", "melody >> answer >> melody");
    assert_agrees("", "(melody |> reverse) >> (answer |> stretch(2)) >> melody");
}

#[test]
fn a_transform_of_a_whole_track_agrees() {
    let source = song("", "melody").replace("section verse { lead }", "section verse { lead |> reverse }");
    let worst = difference(&source);
    assert!(worst < 1e-3, "the DAW is {worst} off the text for\n{source}");
}

#[test]
fn humanize_moves_the_notes_a_little_and_the_same_way_every_time() {
    let notes = |source: &str| import_lace_source(source, None).unwrap().tracks[0].clips[0].notes.clone();
    let straight = notes(&song("", "melody"));
    let source = song("", "(melody |> humanize(0.05, 0.2))");
    let loose = notes(&source);
    assert_eq!(loose.len(), straight.len());
    let mut moved = 0;
    for (a, b) in straight.iter().zip(&loose) {
        assert!((a.start_beats - b.start_beats).abs() <= 0.05 + 1e-9);
        assert!((b.velocity / a.velocity - 1.0).abs() <= 0.2 + 1e-6);
        moved += usize::from(a.start_beats != b.start_beats);
    }
    assert!(moved >= 3, "only {moved} notes moved");
    // A chord is struck by one hand, so its notes stay together.
    assert_eq!(loose[2].start_beats, loose[3].start_beats);
    assert_eq!(notes(&source), loose, "a second import plays the same performance");
}

#[test]
fn a_rest_at_the_end_of_a_section_agrees() {
    // Three beats of music and five of rest: the next section waits two bars.
    let source = song("pattern short = { A4:4 >> C5:2 >> r:4 >> r:1 }", "short").replace("verse }", "verse; verse }");
    let worst = difference(&source);
    assert!(worst < 1e-3, "the DAW is {worst} off the text for\n{source}");
}

/// When the clicks of a song start, in beats at 120 BPM.
fn clicks(samples: &[f32]) -> Vec<f64> {
    let mut starts = Vec::new();
    let mut quiet_until = 0;
    for (i, frame) in samples.chunks(2).enumerate() {
        if frame[0].abs() > 0.02 {
            if i >= quiet_until {
                starts.push(i as f64 / SR * 2.0);
            }
            quiet_until = i + (0.2 * SR) as usize;
        }
    }
    starts
}

#[test]
fn a_late_last_note_does_not_delay_the_next_section() {
    // The pad is played loosely, so its last note ends after the bar line.
    // The click of the next section still falls on the beat.
    let source = "synth pad = sine(@pitch)
synth tick = sine(@pitch) -> adsr(0.001, 0.02, 0.0, 0.01)
pattern chords = { A3:4(velocity: 0.0) >> C4:4(velocity: 0.0) >> E4:4(velocity: 0.0) >> A4:4(velocity: 0.0) }
pattern loose = chords |> humanize(0.2)
pattern click = { C6:4 >> r:4 >> r:2 }
track keys { pad plays loose }
track metronome { tick plays click }
section verse { keys + metronome }
song tune { ctx tempo = 120; verse; verse; verse; verse }
play(tune)
";
    let config = lovelace::RenderConfig { sample_rate: SR, duration_seconds: 9.0, channels: 2, rng_seed: None };
    let text = clicks(&lovelace::render_to_samples_capped(source, &config).unwrap());
    let session = import_lace_source(source, None).unwrap();
    let bounce = clicks(&crate::mixdown::render_mix(&session, &std::env::temp_dir(), None).unwrap());
    for (what, starts) in [("text", text), ("DAW", bounce)] {
        assert_eq!(starts.len(), 4, "{what}: {starts:?}");
        for (n, start) in starts.iter().enumerate() {
            assert!((start - 4.0 * n as f64).abs() < 0.02, "{what}: the clicks are at {starts:.3?}");
        }
    }
}

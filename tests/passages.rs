use std::path::Path;

use lovelace::audition::{Audition, Passage};
use lovelace::video::render_file_for_video;
use lovelace::{render_file_to_samples_capped, RenderConfig};

const SCORE: &str = "tests/fixtures/passage.lace";

fn render(passage: Passage) -> Vec<f32> {
    let audition = Audition {
        passage: Some(passage),
        ..Audition::default()
    };
    audition
        .render_file(Path::new(SCORE), &RenderConfig::default(), false)
        .unwrap()
}

#[test]
fn sections_and_ranges_match_a_slice_of_the_master() {
    let full = render_file_to_samples_capped(SCORE, &RenderConfig::default()).unwrap();
    // In 6/8 the first bar is three quarter notes at 120, the next three at 60.
    let second = &full[66_150 * 2..198_450 * 2];
    assert!(second.iter().any(|x| x.abs() > 0.01));
    assert_eq!(render(Passage::Section("answer".into())), second);
    assert_eq!(render("1bar..2bars".parse().unwrap()), second);
    assert_eq!(render("1500ms..6beats".parse().unwrap()), second);
    // Boundaries inside an engine block must preserve delay and lookahead.
    let part = render("1.25s..3.5beats".parse().unwrap());
    assert_eq!(part, &full[55_125 * 2..88_200 * 2]);
}

#[test]
fn soundtrack_clock_uses_the_score_meter_even_between_video_frames() {
    let audio = render_file_for_video(Path::new(SCORE), 7.0, None).unwrap();
    assert_eq!(audio.beats_per_bar, 3.0);
    assert_eq!(audio.beat_map().seconds_at(6.0), 4.5);
    assert_eq!(audio.sections[1].end_beat, 6.0);
    assert_eq!(audio.sections[1].tempo, 60.0);
    let downbeat = audio.sample_at(1.5).unwrap();
    assert_eq!(downbeat.bpm, 60.0);
    assert_eq!(downbeat.beat, 3.0);
    assert_eq!(downbeat.bar, 1.0);
    assert_eq!(downbeat.beat_phase, 0.0);
    assert_eq!(audio.sample_at(1.499).unwrap().bpm, 120.0);
}

#[test]
fn invalid_ranges_and_unknown_sections_fail_before_any_output() {
    for range in [
        "0..",
        "1bar",
        "-1..1",
        "0..inf",
        "NaN..3",
        "3bars..4bars..5bars",
    ] {
        assert!(range.parse::<Passage>().is_err(), "{range}");
    }
    for passage in [
        "3beats..1bar".parse().unwrap(),
        "1bar..0.5s".parse().unwrap(),
        "0..0.000001s".parse().unwrap(),
        Passage::Section("typo".into()),
    ] {
        let audition = Audition {
            passage: Some(passage),
            ..Audition::default()
        };
        let error = audition
            .render_file_to_blocks(Path::new(SCORE), &RenderConfig::default(), false, |_| {
                panic!("invalid passage reached the output")
            })
            .unwrap_err();
        if matches!(audition.passage, Some(Passage::Section(_))) {
            assert!(error.to_string().contains("opening, answer"));
        }
    }
}

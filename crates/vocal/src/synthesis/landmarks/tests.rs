use super::*;
use crate::synthesis::notation::{
    Anchor, Assignment, Control, Keyframe, Lane, Movement, Notation, Position, Row, Scope, Shape,
};
use crate::synthesis::{inspect, render, PhoneEdit, Syllable};

fn pin(index: usize, seconds: f64) -> PhoneEdit {
    PhoneEdit {
        index,
        length: Some(seconds),
        ..PhoneEdit::default()
    }
}

fn home(tempo: f64, length: f64, passing_note: bool) -> Score {
    let beat = 60.0 / tempo;
    let mut notes = vec![(59.0, 0.5), (60.0, 0.25)];
    if passing_note {
        notes.push((59.0, 0.25));
    }
    let landing = notes.len();
    notes.push((57.0, length));
    let syllable = Syllable {
        ipa: "hoʊm".into(),
        phones: vec![pin(0, 0.06), pin(2, 0.08)],
        pitch: notes.iter().map(|n| n.0).collect(),
        length: Some(Length::Notes(notes.iter().map(|n| n.1 * beat).collect())),
        ..Syllable::default()
    };
    let frames = [(0.0, 0.0), (0.6, 0.42), (1.0, 0.0)].map(|(fraction, depth)| Keyframe {
        position: Position::Fraction(fraction),
        fields: vec![Assignment {
            control: Control::Vibrato,
            relative: false,
            value: Some(depth),
        }],
    });
    Score {
        segments: vec![syllable.into()],
        notation: Some(Notation {
            rows: vec![Row {
                labels: vec![("land".into(), landing)],
                source: "3:5".into(),
                ..Row::default()
            }],
            movements: vec![Movement {
                scope: Scope::Local(0),
                start: Anchor::NamedNote("land".into()).into(),
                end: Anchor::Coda.into(),
                gesture: None,
                strength: 1.0,
                smooth: false,
                shape: Shape::Frames(frames.into()),
                source: "4:7".into(),
            }],
        }),
        ..Score::default()
    }
}

#[test]
fn widening_follows_a_named_note_and_a_pinned_coda() {
    for (tempo, beats, passing, peak) in [
        (90.0, 1.25, false, 0.952),
        (120.0, 1.25, false, 0.702),
        (120.0, 2.0, false, 0.927),
        (120.0, 1.25, true, 0.827),
    ] {
        let score = home(tempo, beats, passing);
        let plan = inspect(&score).unwrap();
        let row = &plan.timing.rows[0];
        let direction = &plan.movements[0];
        assert_eq!(row.vowel, Some(at(0.060)));
        assert_eq!(row.coda, Some(row.end - at(0.080)));
        assert_eq!(direction.start, *row.notes.last().unwrap());
        assert_eq!(direction.end, row.coda.unwrap());
        assert_eq!(direction.controls[0].knots[1], at(peak));
        assert_eq!(render(&score).unwrap().len(), plan.timing.samples);
    }
}

#[test]
#[ignore = "requires the local voice pack from scripts/install_voices.py"]
fn recasting_moves_free_consonants_and_keeps_pinned_ones() {
    let mut line = home(90.0, 1.25, false);
    let builtin = inspect(&line).unwrap();
    let mut free = Vec::new();
    for voice in ["af_heart", "am_michael"] {
        line.voice.model = voice.into();
        assert_eq!(inspect(&line).unwrap(), builtin);
        let mut loose = line.clone();
        let Segment::Syllable(s) = &mut loose.segments[0] else {
            unreachable!()
        };
        s.phones.clear();
        free.push(inspect(&loose).unwrap().timing.rows.remove(0));
    }
    assert_eq!(free[0].notes, free[1].notes);
    assert_ne!(free[0].phones, free[1].phones);
}

fn stay(previous: Segment) -> Score {
    let syllable = Syllable {
        ipa: "stʰeɪ".into(),
        pitch: vec![57.0],
        length: Some(Length::Notes(vec![1.0])),
        phones: vec![pin(0, 0.075), pin(1, 0.055)],
        consonant_lead: Some(1.0),
        ..Syllable::default()
    };
    Score {
        segments: vec![previous, syllable.into()],
        notation: Some(Notation {
            rows: vec![Row::default(); 2],
            ..Notation::default()
        }),
        ..Score::default()
    }
}

fn first(seconds: f64) -> Segment {
    Syllable {
        ipa: "aɪ".into(),
        pitch: vec![55.0],
        length: Some(Length::Notes(vec![seconds])),
        ..Syllable::default()
    }
    .into()
}

#[test]
fn an_early_aspirated_stop_keeps_one_index_and_the_beat_stays_put() {
    let plan = inspect(&stay(first(0.5))).unwrap();
    let row = &plan.timing.rows[1];
    assert!(plan.notices.is_empty());
    assert_eq!(row.start, at(0.37));
    assert_eq!(row.phones.len(), 3);
    assert_eq!(row.phones[1], at(0.445)..at(0.5));
    assert_eq!(row.vowel, Some(row.beat));
    assert_eq!(row.notes, [at(0.5)]);
    assert_eq!(plan.timing.samples, at(1.5));
}

#[test]
fn an_early_consonant_preserves_the_previous_offglide_duration() {
    let mut previous = first(0.5);
    let Segment::Syllable(syllable) = &mut previous else {
        unreachable!()
    };
    syllable.phones.push(PhoneEdit {
        offglide: Some(0.4),
        ..PhoneEdit::default()
    });
    let mut score = stay(previous);
    score.rate = 2.0;
    let plan = inspect(&score).unwrap();
    let first = &plan.timing.rows[0];
    let next = &plan.timing.rows[1];
    assert_eq!(first.phones.len(), 1);
    assert_eq!(first.phones[0], 0..at(0.225));
    assert_eq!(first.offglide, Some(at(0.025)));
    assert_eq!(first.coda.unwrap() - first.offglide.unwrap(), at(0.2));
    assert_eq!(next.start, first.end);
    assert_eq!(next.beat, at(0.25));
    assert_eq!(next.offglide, None);
}

#[test]
fn an_unavailable_lead_is_reported_without_cutting_a_rest_or_losing_a_note() {
    let partial = inspect(&stay(first(0.1))).unwrap();
    assert_eq!(partial.timing.rows[1].vowel, Some(at(0.18)));
    assert!(partial.notices[0].contains("received 50.0 ms"));
    let blocked = inspect(&stay(Segment::Rest(0.5))).unwrap();
    assert_eq!(blocked.timing.rows[1].start, at(0.5));
    assert_eq!(blocked.timing.rows[1].vowel, Some(at(0.63)));
    assert!(blocked.notices[0].contains("received 0.0 ms"));
}

#[test]
fn unusable_notes_are_reported_at_their_source() {
    let mut line = home(120.0, 1.25, false);
    let replace = |s: &mut Score, lengths| {
        let Segment::Syllable(row) = &mut s.segments[0] else {
            unreachable!()
        };
        row.length = Some(Length::Notes(lengths));
    };
    replace(&mut line, vec![0.03, 0.1, 0.8]);
    let error = inspect(&line).unwrap_err();
    assert!(error.contains("3:5") && error.contains("note(0) ends 30.0 ms"));
    replace(&mut line, vec![0.3, 0.1, 0.05]);
    assert!(inspect(&line)
        .unwrap_err()
        .contains("note(2) starts 30.0 ms"));
    replace(&mut line, vec![0.3, 0.1, 0.45]);
    let Segment::Syllable(row) = &mut line.segments[0] else {
        unreachable!()
    };
    row.ipa = "həloʊ".into();
    assert!(inspect(&line).unwrap_err().contains("exactly one vowel"));
}

#[test]
fn a_phrase_fade_controls_the_inhale_but_a_rest_stays_silent() {
    let mut line = home(120.0, 1.25, false);
    line.segments.push(Segment::Inhale {
        seconds: 0.22,
        gain: -2.0,
    });
    line.segments.push(Segment::Rest(0.12));
    let notation = line.notation.as_mut().unwrap();
    notation.rows.extend([Row::default(), Row::default()]);
    let before = render(&line).unwrap();
    line.notation.as_mut().unwrap().movements.push(Movement {
        scope: Scope::Phrase,
        start: Anchor::Start.into(),
        end: Anchor::End.into(),
        gesture: None,
        strength: 1.0,
        smooth: false,
        shape: Shape::Lanes(vec![Lane {
            control: Control::Gain,
            relative: false,
            values: vec![Some(0.0), Some(-8.0)],
        }]),
        source: "9:3".into(),
    });
    let after = render(&line).unwrap();
    let energy = |audio: &[f32]| audio[at(1.0)..at(1.22)].iter().map(|x| x * x).sum::<f32>();
    assert!(energy(&before) > 0.0);
    assert!(energy(&after) < energy(&before) * 0.32);
    assert!(after[at(1.22)..].iter().all(|&sample| sample == 0.0));
}

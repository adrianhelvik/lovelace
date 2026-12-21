use std::ops::Range;

use super::*;
use crate::synthesis::landmarks::RowTimes;
use crate::synthesis::notation::{Assignment, Row, Selector};

const STEP: usize = 24;

fn ms(milliseconds: usize) -> usize {
    milliseconds * STEP
}

fn row(ipa: &str, start: usize, end: usize) -> RowTimes {
    RowTimes {
        ipa: ipa.into(),
        start,
        end,
        beat: start,
        vowel: Some(start),
        offglide: None,
        coda: Some(end),
        notes: vec![start],
        phones: vec![Range { start, end }],
    }
}

fn timeline(rows: Vec<RowTimes>) -> Landmarks {
    Landmarks {
        samples: rows.last().unwrap().end,
        rows,
    }
}

fn direction(scope: Scope, start: Anchor, end: Anchor, source: &str) -> Movement {
    Movement {
        scope,
        start: start.into(),
        end: end.into(),
        gesture: None,
        strength: 1.0,
        smooth: false,
        shape: lane(Control::Breath, false, &[Some(0.4)]),
        source: source.into(),
    }
}

fn lane(control: Control, relative: bool, values: &[Option<f32>]) -> Shape {
    Shape::Lanes(vec![Lane {
        control,
        relative,
        values: values.into(),
    }])
}

fn field(control: Control, value: f32) -> Assignment {
    Assignment {
        control,
        relative: false,
        value: Some(value),
    }
}

fn at(anchor: Anchor, offset: f64) -> Position {
    Position::At(Point {
        row: None,
        anchor,
        offset,
    })
}

type Audition = (Vec<Targets>, Vec<ResolvedMovement>, Vec<String>);

fn render(
    notation: &Notation,
    timing: &Landmarks,
    initial: impl Fn(usize) -> Targets,
) -> Result<Audition, String> {
    let mut frames: Vec<_> = (0..timing.samples.div_ceil(STEP)).map(initial).collect();
    let mut notices = Vec::new();
    let resolved = apply(notation, timing, &mut frames, STEP, &mut notices)?;
    Ok((frames, resolved, notices))
}

fn close(found: f32, expected: f32) {
    assert!(
        (found - expected).abs() < 0.00001,
        "expected {expected}, got {found}"
    );
}

#[test]
fn named_home_peaks_follow_the_last_note_and_the_actual_coda() {
    let mut movement = direction(
        Scope::Local(0),
        Anchor::NamedNote("land".into()),
        Anchor::Coda,
        "home",
    );
    movement.shape = Shape::Frames(vec![
        Keyframe {
            position: Position::Fraction(0.0),
            fields: vec![field(Control::Vibrato, 0.0)],
        },
        Keyframe {
            position: Position::Fraction(0.6),
            fields: vec![field(Control::Vibrato, 0.42)],
        },
        Keyframe {
            position: Position::Fraction(1.0),
            fields: vec![field(Control::Vibrato, 0.0)],
        },
    ]);
    let mut notation = Notation {
        rows: vec![Row {
            labels: vec![("land".into(), 2)],
            ..Row::default()
        }],
        movements: vec![movement],
    };
    for (notes, end, peak) in [
        (vec![0, 8000, ms(500)], 32000, 952),
        (vec![0, ms(250), ms(375)], ms(1000), 702),
        (vec![0, ms(250), ms(375)], ms(1375), 927),
        (vec![0, ms(250), ms(375), ms(500)], ms(1500), 1052),
    ] {
        let mut timing = row("hoʊm", 0, end);
        timing.vowel = Some(ms(60));
        timing.coda = Some(end - ms(80));
        notation.rows[0].labels[0].1 = notes.len() - 1;
        timing.notes = notes;
        let (frames, resolved, _) =
            render(&notation, &timeline(vec![timing]), |_| Targets::default()).unwrap();
        assert_eq!(resolved[0].controls[0].knots[1], ms(peak));
        close(frames[peak].vibrato, 0.42);
    }
}

#[test]
fn timed_wait_keyframes_keep_controls_aligned_when_the_last_note_changes() {
    let mut movement = direction(Scope::Local(0), Anchor::Vowel, Anchor::End, "Wait");
    movement.shape = Shape::Frames(vec![
        Keyframe {
            position: Position::Fraction(0.0),
            fields: vec![field(Control::Bend, -0.3), field(Control::Breath, 0.16)],
        },
        Keyframe {
            position: at(Anchor::Vowel, 0.07),
            fields: vec![field(Control::Bend, 0.0)],
        },
        Keyframe {
            position: at(Anchor::NamedNote("lift".into()), 0.0),
            fields: vec![
                field(Control::Breath, 0.03),
                field(Control::Density, 0.76),
                field(Control::Gain, 2.0),
            ],
        },
        Keyframe {
            position: at(Anchor::Coda, -0.045),
            fields: vec![
                field(Control::Breath, 0.26),
                field(Control::Density, 0.4),
                field(Control::Gain, 0.0),
            ],
        },
        Keyframe {
            position: Position::Fraction(1.0),
            fields: vec![field(Control::Gain, -3.0)],
        },
    ]);
    let notation = Notation {
        rows: vec![Row {
            labels: vec![("lift".into(), 1)],
            ..Row::default()
        }],
        movements: vec![movement],
    };
    for (end, release) in [(1000, 890), (1500, 1390)] {
        let mut row = row("weɪt", 0, ms(end));
        row.vowel = Some(ms(55));
        row.coda = Some(ms(end - 65));
        row.notes.push(ms(500));
        let (frames, resolved, _) =
            render(&notation, &timeline(vec![row]), |_| Targets::default()).unwrap();
        let bend = resolved[0]
            .controls
            .iter()
            .find(|control| control.control == Control::Bend)
            .unwrap();
        assert_eq!(bend.knots, [ms(55), ms(125), ms(end)]);
        close(frames[500].breath, 0.03);
        close(frames[500].density, 0.76);
        close(frames[500].gain, 2.0);
        close(frames[release].breath, 0.26);
        close(frames[release].density, 0.4);
        close(frames[release].gain, 0.0);
    }
}

#[test]
fn simultaneous_relative_curves_use_one_lower_layer_and_skip_zero_strength() {
    let timing = timeline(vec![row("mi", 0, ms(100))]);
    let mut absolute = direction(Scope::Phrase, Anchor::Start, Anchor::End, "absolute");
    absolute.gesture = Some("absolute".into());
    absolute.strength = 0.5;
    absolute.shape = lane(Control::Breath, false, &[Some(0.6)]);
    let mut relative = absolute.clone();
    relative.source = "relative".into();
    relative.shape = lane(Control::Breath, true, &[Some(0.2)]);
    let mut disabled = absolute.clone();
    disabled.source = "disabled".into();
    disabled.strength = 0.0;
    disabled.shape = lane(Control::Breath, false, &[Some(1.0)]);
    let mut local = direction(Scope::Local(0), Anchor::Vowel, Anchor::End, "local");
    local.shape = lane(Control::Breath, false, &[None, Some(0.1)]);
    let mut notation = Notation {
        rows: vec![Row::default()],
        movements: vec![absolute, relative, disabled, local],
    };
    let initial = |_| Targets {
        breath: 0.2,
        ..Targets::default()
    };
    let (first, _, _) = render(&notation, &timing, initial).unwrap();
    close(first[0].breath, 0.5);
    close(first[50].breath, 0.3);
    notation.movements.reverse();
    assert_eq!(first, render(&notation, &timing, initial).unwrap().0);
    notation.movements[1].strength = 1.0;
    let conflict = render(&notation, &timing, initial).unwrap_err();
    assert!(conflict.contains("absolute") && conflict.contains("disabled"));
    notation.movements.reverse();
    assert_eq!(conflict, render(&notation, &timing, initial).unwrap_err());
}

#[test]
fn single_base_follows_the_voice_and_omitted_relative_endpoints_add_zero() {
    let timing = timeline(vec![row("mi", 0, ms(100))]);
    let mut relative = direction(Scope::Phrase, Anchor::Start, Anchor::End, "relative");
    relative.shape = Shape::Frames(vec![Keyframe {
        position: Position::Fraction(0.5),
        fields: vec![Assignment {
            control: Control::Breath,
            relative: true,
            value: Some(0.12),
        }],
    }]);
    let mut following = direction(Scope::Local(0), Anchor::Vowel, Anchor::End, "follow");
    following.shape = lane(Control::Breath, false, &[None]);
    let notation = Notation {
        rows: vec![Row::default()],
        movements: vec![relative, following],
    };
    for starting in [0.08, 0.42] {
        let initial = |index| Targets {
            breath: starting + index as f32 * 0.001,
            ..Targets::default()
        };
        let (frames, _, _) = render(&notation, &timing, initial).unwrap();
        close(frames[0].breath, starting);
        close(frames[50].breath, starting + 0.05 + 0.12);
        close(frames[99].breath, starting + 0.099 + 0.0024);
    }
}

#[test]
fn base_samples_the_previous_layer_at_an_off_grid_boundary_from_the_appropriate_side() {
    let timing = timeline(vec![row("mi", 0, ms(100))]);
    let half = 0.05025;
    let mut first = direction(Scope::Phrase, Anchor::Start, Anchor::Start, "first");
    first.end.offset = half;
    first.shape = lane(Control::Breath, false, &[Some(0.0), Some(0.8)]);
    let mut second = direction(Scope::Phrase, Anchor::Start, Anchor::End, "second");
    second.start.offset = half;
    second.shape = lane(Control::Breath, false, &[Some(0.2)]);
    let mut local = direction(Scope::Local(0), Anchor::Start, Anchor::Start, "left base");
    local.end.offset = half;
    local.shape = lane(Control::Breath, false, &[Some(0.8), None]);
    let mut right = direction(Scope::Local(0), Anchor::Start, Anchor::End, "right base");
    right.start.offset = half;
    right.shape = lane(Control::Breath, false, &[None, Some(0.2)]);
    let notation = Notation {
        rows: vec![Row::default()],
        movements: vec![right, second, local, first],
    };
    let (frames, _, _) = render(&notation, &timing, |_| Targets::default()).unwrap();
    close(frames[50].breath, 0.8);
    close(frames[51].breath, 0.2);
}

#[test]
fn per_layer_relative_saturation_and_additive_offsets_are_distinct() {
    let timing = timeline(vec![row("mi", 0, ms(100))]);
    let mut phrase = direction(Scope::Phrase, Anchor::Start, Anchor::End, "larger");
    phrase.shape = Shape::Lanes(vec![
        Lane {
            control: Control::Breath,
            relative: true,
            values: vec![Some(0.8)],
        },
        Lane {
            control: Control::Gain,
            relative: false,
            values: vec![Some(20.0)],
        },
        Lane {
            control: Control::Bend,
            relative: false,
            values: vec![Some(20.0)],
        },
    ]);
    let mut also = phrase.clone();
    also.source = "also larger".into();
    let mut row = direction(Scope::Row(0), Anchor::Start, Anchor::End, "smaller");
    row.shape = Shape::Lanes(vec![
        Lane {
            control: Control::Breath,
            relative: true,
            values: vec![Some(-0.75)],
        },
        Lane {
            control: Control::Gain,
            relative: false,
            values: vec![Some(-10.0)],
        },
        Lane {
            control: Control::Bend,
            relative: false,
            values: vec![Some(-10.0)],
        },
    ]);
    let notation = Notation {
        rows: vec![Row::default()],
        movements: vec![phrase, row, also],
    };
    let (frames, _, notices) = render(&notation, &timing, |_| Targets::default()).unwrap();
    close(frames[20].breath, 0.25);
    close(frames[20].gain, 30.0);
    close(frames[20].bend, 30.0);
    assert_eq!(notices.len(), 1);
    assert!(notices[0].contains("breath"));
}

#[test]
fn vibrato_rate_layers_in_hertz_independently_of_depth() {
    let timing = timeline(vec![row("mi", 0, ms(100))]);
    let mut rate = direction(Scope::Local(0), Anchor::Vowel, Anchor::End, "rate");
    rate.gesture = Some("slow".into());
    rate.strength = 0.5;
    rate.shape = lane(Control::VibratoRate, true, &[None, Some(-8.0)]);
    let mut depth = direction(Scope::Local(0), Anchor::Vowel, Anchor::End, "depth");
    depth.shape = lane(Control::Vibrato, false, &[Some(0.0), Some(1.0)]);
    let mut notation = Notation {
        rows: vec![Row::default()],
        movements: vec![rate, depth],
    };
    let initial = |_| Targets {
        vibrato_rate: 4.0,
        ..Targets::default()
    };
    let (frames, resolved, notices) = render(&notation, &timing, initial).unwrap();
    close(frames[0].vibrato_rate, 4.0);
    close(frames[50].vibrato_rate, 2.0);
    close(frames[99].vibrato_rate, 0.5);
    close(frames[50].vibrato, 0.5);
    assert_eq!(resolved[0].controls[0].control, Control::VibratoRate);
    assert!(resolved[0].controls[0].relative);
    assert!(notices.iter().any(|notice| notice.contains("vibrato_rate")));

    notation.movements[0].shape = lane(Control::VibratoRate, false, &[Some(0.4)]);
    assert!(render(&notation, &timing, initial)
        .unwrap_err()
        .contains("between 0.5 and 12"));
    notation.movements[0].shape = lane(Control::VibratoRate, true, &[Some(-12.0)]);
    assert!(render(&notation, &timing, initial)
        .unwrap_err()
        .contains("between -11.5 and 11.5"));
}

#[test]
fn cross_row_movement_tracks_elapsed_time_through_a_gap() {
    let mut rest = row("", ms(100), ms(300));
    rest.vowel = None;
    rest.coda = None;
    rest.notes.clear();
    rest.phones.clear();
    let timing = timeline(vec![
        row("mi", 0, ms(100)),
        rest,
        row("ju", ms(300), ms(400)),
    ]);
    let mut movement = direction(Scope::Phrase, Anchor::Vowel, Anchor::End, "crossing");
    movement.start.row = Some("first".into());
    movement.end.row = Some("last".into());
    movement.shape = lane(Control::Sung, false, &[Some(0.0), Some(1.0)]);
    let notation = Notation {
        rows: vec![
            Row {
                label: Some("first".into()),
                ..Row::default()
            },
            Row::default(),
            Row {
                label: Some("last".into()),
                ..Row::default()
            },
        ],
        movements: vec![movement],
    };
    let (frames, _, _) = render(&notation, &timing, |_| Targets::default()).unwrap();
    // The engine suppresses pitch during the rest. The next row uses elapsed time.
    close(frames[300].sung, 0.75);
    close(frames[399].sung, 0.9975);
}

#[test]
fn invalid_anchors_and_misordered_frames_report_the_movement_source() {
    let timing = timeline(vec![row("ʃ", 0, ms(30)), row("mi", ms(30), ms(100))]);
    let mut notation = Notation {
        rows: vec![Row::default(), Row::default()],
        movements: vec![],
    };
    let mut no_vowel = row("ʃ", 0, ms(30));
    no_vowel.vowel = None;
    no_vowel.coda = None;
    let no_vowel = timeline(vec![no_vowel]);
    let initial = |_| Targets::default();
    notation.movements = vec![direction(
        Scope::Local(0),
        Anchor::Vowel,
        Anchor::End,
        "line 2",
    )];
    assert!(render(&notation, &no_vowel, initial)
        .unwrap_err()
        .contains("line 2: vowel needs"));
    notation.movements = vec![direction(
        Scope::Local(1),
        Anchor::Coda,
        Anchor::End,
        "line 3",
    )];
    assert!(render(&notation, &timing, initial)
        .unwrap_err()
        .contains("span is empty"));
    notation.movements[0].start.anchor = Anchor::NamedNote("gone".into());
    assert!(render(&notation, &timing, initial)
        .unwrap_err()
        .contains("note named @gone"));
    notation.movements[0].start.anchor = Anchor::Start;
    notation.movements[0].start.offset = -0.001;
    assert!(render(&notation, &timing, initial)
        .unwrap_err()
        .contains("within its row"));
    notation.movements[0].start.offset = 0.0;
    notation.movements[0].shape = Shape::Frames(vec![
        Keyframe {
            position: at(Anchor::Vowel, 0.04),
            fields: vec![field(Control::Bend, 0.0)],
        },
        Keyframe {
            position: Position::Fraction(0.5),
            fields: vec![field(Control::Breath, 0.2)],
        },
    ]);
    assert!(render(&notation, &timing, initial)
        .unwrap_err()
        .contains("strictly in written order"));
}

#[test]
fn qualified_pause_anchors_and_bad_keyframes_have_specific_errors() {
    let timing = timeline(vec![row("mi", 0, ms(100)), row("", ms(100), ms(200))]);
    let mut movement = direction(Scope::Phrase, Anchor::Start, Anchor::Vowel, "pause");
    movement.end.row = Some("break".into());
    let mut notation = Notation {
        rows: vec![
            Row::default(),
            Row {
                label: Some("break".into()),
                ..Row::default()
            },
        ],
        movements: vec![movement],
    };
    let initial = |_| Targets::default();
    assert!(render(&notation, &timing, initial)
        .unwrap_err()
        .contains("only start and end"));
    notation.movements[0].end.row = Some("missing".into());
    assert!(render(&notation, &timing, initial)
        .unwrap_err()
        .contains("no row named @missing"));
    notation.movements[0].end.anchor = Anchor::Start;
    notation.movements[0].end.row = Some("break".into());
    notation.movements[0].shape = Shape::Frames(vec![Keyframe {
        position: at(Anchor::End, 0.0),
        fields: vec![field(Control::Bend, 0.0)],
    }]);
    assert!(render(&notation, &timing, initial)
        .unwrap_err()
        .contains("outside its movement span"));
    notation.movements[0].shape = Shape::Frames(vec![Keyframe {
        position: Position::Fraction(0.5),
        fields: vec![field(Control::Bend, 0.0), field(Control::Bend, 1.0)],
    }]);
    assert!(render(&notation, &timing, initial)
        .unwrap_err()
        .contains("duplicate bend assignment"));
}

#[test]
fn phone_selectors_use_scheduled_phone_edges_and_gesture_at_uses_span_edges() {
    let mut row = row("steɪ", 0, ms(300));
    row.phones = vec![0..ms(40), ms(40)..ms(90), ms(90)..ms(300)];
    let timing = timeline(vec![row]);
    let mut movement = direction(
        Scope::Local(0),
        Anchor::PhoneEnd(Selector::Sound("s".into())),
        Anchor::PhoneStart(Selector::Index(2)),
        "stop",
    );
    movement.gesture = Some("shape".into());
    movement.smooth = true;
    movement.shape = Shape::Frames(vec![
        Keyframe {
            position: Position::Fraction(0.0),
            fields: vec![field(Control::Bend, 0.0)],
        },
        Keyframe {
            position: at(Anchor::Start, 0.04),
            fields: vec![field(Control::Bend, 1.0)],
        },
    ]);
    let notation = Notation {
        rows: vec![Row::default()],
        movements: vec![movement],
    };
    let (frames, resolved, _) = render(&notation, &timing, |_| Targets::default()).unwrap();
    assert_eq!(resolved[0].controls[0].knots, [ms(40), ms(80), ms(90)]);
    close(frames[50].bend, 0.15625);
    close(frames[80].bend, 1.0);
    close(frames[90].bend, 0.0);
}

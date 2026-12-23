use super::super::{ipa, timing::at, Length, PhoneEdit};
use super::*;
use crate::hz_to_midi;

fn row(ipa: &str, seconds: f64) -> Syllable {
    Syllable {
        ipa: ipa.into(),
        length: Some(Length::Total(seconds)),
        ..Syllable::default()
    }
}

fn plan(rows: impl IntoIterator<Item = Syllable>) -> Plan {
    let score = Score {
        segments: rows.into_iter().map(Into::into).collect(),
        ..Score::default()
    };
    Plan::new(&score, &ipa::parse(&score).unwrap(), None).unwrap()
}

fn pitch(plan: &Plan, sample: usize) -> f32 {
    hz_to_midi(plan.controls(sample).hz)
}

#[test]
fn a_stress_mark_raises_pitch_and_level_through_the_neighboring_sounds() {
    let take = |ipa| {
        let mut word = row(ipa, 0.48);
        word.phones = (0..4)
            .map(|index| PhoneEdit {
                index,
                length: Some(0.12),
                ..PhoneEdit::default()
            })
            .collect();
        plan([word])
    };
    let plain = take("mɑn ɪ");
    let secondary = take("mˌɑn ɪ");
    let primary = take("mˈɑn ɪ");

    for t in [0.106, 0.168, 0.255] {
        let sample = at(t);
        assert!(pitch(&primary, sample) > pitch(&plain, sample) + 0.25);
        assert!(primary.controls(sample).gain > plain.controls(sample).gain);
    }
    assert!(pitch(&secondary, at(0.168)) > pitch(&plain, at(0.168)));
    assert!(pitch(&primary, at(0.168)) > pitch(&secondary, at(0.168)) + 0.9);
    assert_eq!(plain.samples, primary.samples);
    assert_eq!(plain.spans[1].start, primary.spans[1].start);
    assert_eq!(plain.spans[1].end, primary.spans[1].end);
}

#[test]
fn a_boundary_turn_reaches_the_last_vowel_and_recovers_across_the_next_row() {
    let question = plan([row("mɪnst?", 0.60), row("mɑ", 0.50)]);
    let statement = plan([row("mɪnst.", 0.60), row("mɑ", 0.50)]);
    let before_coda = question.performance.timing.rows[0].coda.unwrap() - at(0.01);
    assert!(pitch(&question, before_coda) - pitch(&statement, before_coda) > 6.0);
    for take in [&question, &statement] {
        assert!((pitch(take, at(0.599)) - pitch(take, at(0.601))).abs() < 0.12);
    }
    assert_eq!(pitch(&question, at(0.80)), pitch(&statement, at(0.80)));
    assert_eq!(question.samples, statement.samples);
}

#[test]
fn a_neural_plan_uses_the_measured_register_with_authored_pitch_and_gain() {
    let measured = [
        Timing {
            seconds: 0.12,
            register: 58.0,
            give: 1.0,
        },
        Timing {
            seconds: 0.22,
            register: 61.0,
            give: 1.0,
        },
    ];
    let take = |ipa| {
        let mut word = row(ipa, 0.34);
        word.bend = Curve::constant(0.5);
        word.gain = Curve::constant(-2.0);
        let score = Score {
            segments: vec![word.into()],
            voice: Voice {
                model: "af_heart".into(),
                ..Voice::default()
            },
            ..Score::default()
        };
        Plan::new(&score, &ipa::parse(&score).unwrap(), Some(&measured)).unwrap()
    };
    let plain = take("mɑ.");
    let stressed = take("mˈɑ?");
    for sample in (0..plain.samples).step_by(STEP) {
        let plain = plain.controls(sample);
        let stressed = stressed.controls(sample);
        assert_eq!(stressed.hz, plain.hz);
        assert_eq!(stressed.gain, plain.gain);
        assert_eq!(stressed.gain, amplitude(-2.0));
        assert_eq!(stressed.inflection, 1.0);
    }
    assert!((pitch(&stressed, at(0.06)) - 58.5).abs() < 0.001);
    assert!((pitch(&stressed, at(0.22)) - 61.5).abs() < 0.001);
}

#[test]
fn tract_support_shapes_a_sung_hold_without_changing_steady_pitch_or_speech() {
    let take = |song, support| {
        let mut word = row("ɑ", 2.3);
        word.pitch.push(60.0);
        word.sung = Some(Curve::constant(song));
        let score = Score {
            segments: vec![word.into()],
            voice: Voice {
                support,
                drift: 0.0,
                vibrato: 0.0,
                glide: 0.0,
                ..Voice::default()
            },
            ..Score::default()
        };
        Plan::new(&score, &ipa::parse(&score).unwrap(), None).unwrap()
    };

    let sung = take(1.0, Voice::default().support);
    let plain = take(1.0, 0.0);
    assert_eq!(sung.performance.timing, plain.performance.timing);
    assert!(sung.controls(at(1.12)).support > 0.69);
    assert!(sung.controls(at(1.12)).gain > plain.controls(at(1.12)).gain);
    assert!(sung.controls(at(2.27)).gain < plain.controls(at(2.27)).gain);

    let spoken = take(0.0, Voice::default().support);
    let plain_speech = take(0.0, 0.0);
    for sample in (0..sung.samples).step_by(STEP) {
        assert_eq!(sung.controls(sample).hz, plain.controls(sample).hz);
        let a = spoken.controls(sample);
        let b = plain_speech.controls(sample);
        assert_eq!(
            (a.hz, a.gain, a.breath, a.tension, a.support),
            (b.hz, b.gain, b.breath, b.tension, b.support)
        );
    }
}

#[test]
fn stress_builds_pressure_before_pitch_reaches_its_peak() {
    let take = |ipa| {
        let mut word = row(ipa, 0.65);
        word.phones = [0.12, 0.24, 0.12, 0.17]
            .into_iter()
            .enumerate()
            .map(|(index, seconds)| PhoneEdit {
                index,
                length: Some(seconds),
                ..PhoneEdit::default()
            })
            .collect();
        plan([word])
    };
    let plain = take("mɑn ɛ");
    let stressed = take("mˈɑn ɛ");
    let vowel = stressed.spans[1];
    let peak = |difference: &dyn Fn(usize) -> f32| {
        (vowel.start..vowel.end)
            .step_by(STEP)
            .max_by(|&a, &b| difference(a).total_cmp(&difference(b)))
            .unwrap()
    };
    let pressure = peak(&|sample| stressed.controls(sample).gain / plain.controls(sample).gain);
    let pitch_lift = peak(&|sample| pitch(&stressed, sample) - pitch(&plain, sample));
    assert!(pressure + at(0.02) < pitch_lift);
}

#[test]
fn a_written_hold_separates_the_speech_before_and_after_it() {
    let mut note = row("mɑ", 1.1);
    note.pitch.push(57.0);
    let take = |ipa| plan([row(ipa, 0.38), note.clone(), row("ðə ɹˈɛst.", 0.44)]);
    let question = take("ə mi?");
    let statement = take("ə mi.");
    let into_song = take("ə mi");

    assert!(pitch(&question, at(0.34)) > pitch(&statement, at(0.34)) + 5.0);
    assert!(into_song.controls(at(0.36)).gain > statement.controls(at(0.36)).gain);
    for t in [0.56, 1.07, 1.26, 1.51, 1.62, 1.84] {
        let expected = statement.controls(at(t));
        for take in [&question, &into_song] {
            let actual = take.controls(at(t));
            assert!((expected.hz - actual.hz).abs() < 0.001);
            assert_eq!(expected.gain, actual.gain);
            assert_eq!(expected.tension, actual.tension);
        }
    }
}

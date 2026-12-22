use super::*;
use crate::{analysis::analyze, hz_to_midi, HOP_SECONDS};

fn clip(ipa: &str, length: f64) -> Syllable {
    Syllable {
        ipa: ipa.into(),
        length: Some(Length::Total(length)),
        ..Syllable::default()
    }
}

fn score(syllable: Syllable) -> Score {
    Score {
        segments: vec![syllable.into()],
        ..Score::default()
    }
}

fn plan(score: &Score) -> Plan {
    validate::score(score).unwrap();
    Plan::new(score, &ipa::parse(score).unwrap(), None).unwrap()
}

fn at(seconds: f64) -> usize {
    (seconds * f64::from(SAMPLE_RATE)).round() as usize
}

fn steady_voice() -> Voice {
    Voice {
        pitch: Some(50.0),
        vibrato: 0.0,
        drift: 0.0,
        glide: 0.0,
        ..Voice::default()
    }
}

pub(super) fn band_energy(samples: &[f32], frequency: f32, width: f32) -> f32 {
    let mut band = tract::Resonator::default();
    let shape = tract::resonance(frequency, width);
    samples
        .iter()
        .map(|sample| band.band(*sample, shape).powi(2))
        .sum()
}

#[test]
fn ipa_edits_address_sounds_across_spaces_stress_and_tie_bars() {
    let mut s = clip("/ˈt͡ʃeɪn.dʒɪz, ɹˌaʊnd!/", 1.2);
    s.phones.push(PhoneEdit {
        index: 7,
        gain: -4.0,
        ..PhoneEdit::default()
    });
    let score = score(s);
    let phones = ipa::parse(&score).unwrap();
    assert_eq!(
        phones.iter().map(|p| p.symbol).collect::<String>(),
        "ʧAnʤɪz ɹWnd"
    );
    assert_eq!(phones[1].stress, 1.0);
    assert_eq!(phones[6].rest, 0.14);
    assert!(phones[7].word_start);
    assert_eq!(phones[8].stress, 0.55);
    assert_eq!(phones[8].edit.unwrap().gain, -4.0);
    assert_eq!(phones.last().unwrap().punctuation, Some('!'));
}

#[test]
fn phonation_is_local_to_one_sound_and_a_phone_edit_can_set_its_depth() {
    let mut s = clip("/ɑ̤.ɑ̰.ɑ/", 0.6);
    s.roughness = Some(Curve::constant(0.12));
    let phrase = score(s.clone());
    let p = plan(&phrase);
    let center = |p: &Plan, index: usize| {
        let span = p.spans[index];
        p.controls((span.start + span.end) / 2)
    };
    assert_eq!(p.spans.len(), 3);
    assert!((center(&p, 0).breath - 0.28).abs() < 0.001);
    assert!(center(&p, 1).breath < 0.01);
    assert!(center(&p, 1).roughness > 0.6);
    assert!((center(&p, 2).roughness - 0.12).abs() < 0.001);
    s.phones.push(PhoneEdit {
        index: 1,
        roughness: Some(0.07),
        ..PhoneEdit::default()
    });
    assert!((center(&plan(&score(s)), 1).roughness - 0.07).abs() < 0.001);
    let render_as = |text| render(&score(clip(text, 0.5))).unwrap();
    assert_eq!(render_as("ḭ ṳ"), render_as("i\u{0330} u\u{0324}"));
    for bad in ["ɑ̤̰", "t̰", "̤i"] {
        assert!(render(&score(clip(bad, 0.4)))
            .unwrap_err()
            .contains("phonation"));
    }
}

#[test]
fn a_longer_note_extends_only_the_vowel_and_keeps_a_pinned_onset() {
    let make = |seconds| {
        let mut s = clip("steɪz", seconds);
        s.phones.push(PhoneEdit {
            index: 0,
            length: Some(0.065),
            ..PhoneEdit::default()
        });
        let plan = plan(&score(s));
        plan.spans
            .iter()
            .map(|p| p.end - p.start)
            .collect::<Vec<_>>()
    };
    let short = make(0.5);
    let long = make(1.5);
    assert_eq!(short[0], at(0.065));
    assert_eq!(short[..2], long[..2]);
    assert_eq!(short[3], long[3]);
    assert_eq!(short[2] + at(1.0), long[2]);
}

#[test]
fn early_consonants_land_the_vowel_on_the_beat_without_moving_the_next_note() {
    let mut first = clip("ɑn", 0.6);
    first.pitch = vec![57.0];
    let mut second = clip("steɪ", 0.8);
    second.pitch = vec![62.0, 64.0];
    second.length = Some(Length::Notes(vec![0.3, 0.5]));
    second.phones.push(PhoneEdit {
        index: 0,
        length: Some(0.080),
        ..PhoneEdit::default()
    });
    let mut phrase = Score {
        segments: vec![first.into(), second.into()],
        voice: steady_voice(),
        ..Score::default()
    };
    let late = plan(&phrase);
    phrase.voice.consonant_lead = 1.0;
    let early = plan(&phrase);
    assert_eq!(late.spans[2].start, at(0.6));
    assert_eq!(early.spans[4].start, at(0.6));
    assert_eq!(early.spans[2].end - early.spans[2].start, at(0.080));
    for i in 1..4 {
        let duration = |s: &Plan| s.spans[i].end - s.spans[i].start;
        assert_eq!(duration(&late), duration(&early));
    }
    assert_eq!(early.samples, late.samples);
    for (time, note) in [(0.86, 62.0), (0.94, 64.0)] {
        assert!((hz_to_midi(early.controls(at(time)).hz) - note).abs() < 0.01);
    }
}

#[test]
fn a_pickup_respects_a_pinned_vowel_a_short_last_note_and_spoken_words() {
    let mut first = clip("ɑ", 0.5);
    first.pitch = vec![57.0, 60.0];
    first.length = Some(Length::Notes(vec![0.46, 0.04]));
    let mut next = clip("stɪl", 0.4);
    next.pitch = vec![62.0];
    next.consonant_lead = Some(1.0);
    let boundary = |first: &Syllable, next: &Syllable| {
        plan(&Score {
            segments: vec![first.clone().into(), next.clone().into()],
            ..Score::default()
        })
        .spans[1]
            .start
    };
    assert_eq!(boundary(&first, &next), at(0.48));
    first.phones.push(PhoneEdit {
        index: 0,
        length: Some(0.5),
        ..PhoneEdit::default()
    });
    assert_eq!(boundary(&first, &next), at(0.5));
    first.phones.clear();
    next.sung = Some(Curve::constant(0.0));
    assert_eq!(boundary(&first, &next), at(0.5));
    next.sung = None;
    first.ipa.push('.');
    assert_eq!(boundary(&first, &next), at(0.5));
}

#[test]
fn successive_triplets_round_absolute_boundaries_and_rests_are_silent() {
    let mut phrase = Score {
        rate: 1.25,
        ..Score::default()
    };
    for _ in 0..9 {
        phrase.segments.push(clip("ɑ", 20.0 / 137.0).into());
        phrase.segments.push(Segment::Rest(10.0 / 137.0));
    }
    let audio = render(&phrase).unwrap();
    assert_eq!(audio.len(), at(9.0 * 30.0 / 137.0 / 1.25));
    for span in plan(&phrase).spans.iter().filter(|s| s.symbol == ' ') {
        assert!(audio[span.start..span.end].iter().all(|&x| x == 0.0));
    }
}

#[test]
fn a_single_vowel_moves_from_speech_to_a_note_in_semitones() {
    let mut s = clip("ɑ", 1.0);
    s.pitch = vec![62.0];
    let mut phrase = score(s);
    phrase.voice = steady_voice();
    phrase.sung = Some(Curve(vec![(0.2, 0.0), (0.8, 1.0)]));
    let performance = plan(&phrase);
    for (t, target) in [(0.1, 50.0), (0.5, 56.0), (0.9, 62.0)] {
        let pitch = hz_to_midi(performance.controls(at(t)).hz);
        assert!((pitch - target).abs() < 0.01, "{pitch} at {t}");
    }
    let audio = render(&phrase).unwrap();
    assert_eq!(audio, render(&phrase).unwrap());
    for frame in audio[at(0.1)..at(0.9)].chunks_exact(at(0.025)) {
        assert!(frame.iter().any(|x| x.abs() > 0.005), "broken voicing");
    }
}

#[test]
fn vowel_tuning_changes_the_resonance_without_moving_the_score() {
    let mut held = clip("heɪ", 0.95);
    held.pitch = vec![57.0, 60.0];
    held.phones.push(PhoneEdit {
        index: 1,
        offglide: Some(0.14),
        ..PhoneEdit::default()
    });
    let mut phrase = score(held);
    phrase.segments.push(Segment::Rest(0.12));
    phrase.segments.push(clip("nu", 0.32).into());
    let timing = inspect(&phrase).unwrap().timing;
    let original = render(&phrase).unwrap();
    phrase.voice.vowels.push(Vowel {
        symbol: 'e',
        formants: [592.0, 2175.0, 2940.0],
        bandwidths: None,
    });
    let bright = render(&phrase).unwrap();
    phrase.voice.vowels[0].bandwidths = Some([175.0, 152.0, 138.0]);
    let wide = render(&phrase).unwrap();
    assert_eq!(timing, inspect(&phrase).unwrap().timing);
    let body = at(0.15)..at(0.70);
    for (a, b) in [(&original, &bright), (&bright, &wide)] {
        assert!(a[body.clone()] != b[body.clone()]);
        assert_eq!(a[at(0.95)..], b[at(0.95)..]);
    }
}

#[test]
fn a_projected_o_reinforces_the_second_harmonic_but_i_keeps_its_fundamental() {
    let balance = |vowel, support| {
        let mut note = clip(vowel, 2.1);
        note.pitch.push(60.0);
        let mut phrase = score(note);
        phrase.voice = steady_voice();
        phrase.voice.support = support;
        let audio = render(&phrase).unwrap();
        let center = &audio[at(0.7)..at(1.4)];
        let fundamental = crate::midi_to_hz(60.0);
        let first = band_energy(center, fundamental, 42.0);
        let second = band_energy(center, 2.0 * fundamental, 42.0);
        second / first
    };
    let open = balance("o", 0.85);
    let plain = balance("o", 0.0);
    let close = balance("i", 0.85);
    assert!(open > 2.0 * plain, "open {open}, plain {plain}");
    assert!(close < 0.25, "close {close}");
}

#[test]
fn the_tract_keeps_a_swell_and_a_release_in_the_rendered_waveform() {
    for (ipa, pitch) in [("mi", 55.0), ("ɑ", 60.0), ("m̩", 57.0)] {
        let mut note = clip(ipa, 2.85);
        note.pitch.push(pitch);
        let mut line = score(note);
        line.voice = steady_voice();
        line.voice.support = 1.0;
        let audio = render(&line).unwrap();
        let energy = |start| {
            let samples = &audio[at(start)..at(start + 0.25)];
            samples.iter().map(|x| x * x).sum::<f32>()
        };
        let (early, peak, late) = (energy(0.35), energy(1.30), energy(2.55));
        assert!(peak > 1.25 * early, "{ipa}: {early} to {peak}");
        assert!(peak > 2.0 * late, "{ipa}: {peak} to {late}");
    }
}

#[test]
fn an_automatic_pitch_approach_leaves_written_turns_and_codas_intact() {
    let movement = |mut syllable: Syllable, age| {
        syllable.pitch.push(60.0);
        let mut line = score(syllable);
        line.voice.vibrato = 0.0;
        line.voice.glide = 0.14;
        let automatic = plan(&line).controls(at(age));
        line.voice.support = 0.0;
        let plain = plan(&line).controls(at(age));
        hz_to_midi(automatic.hz) - hz_to_midi(plain.hz)
    };
    let sustained = clip("e", 2.1);
    assert!(movement(sustained.clone(), 0.03) < -0.50);
    assert!(movement(sustained.clone(), 2.08) < -0.65);
    assert_eq!(movement(clip("en", 2.1), 2.08), 0.0);

    let mut written = sustained;
    written.bend = Curve(vec![(0.0, 0.25), (2.1, -0.3)]);
    assert_eq!(movement(written.clone(), 0.03), 0.0);
    assert_eq!(movement(written, 2.08), 0.0);
    let mut turn = clip("eɪ", 2.1);
    turn.phones.push(PhoneEdit {
        index: 0,
        offglide: Some(0.21),
        ..PhoneEdit::default()
    });
    assert_eq!(movement(turn, 2.08), 0.0);
}

#[test]
fn the_pitch_approach_and_release_fit_inside_short_outer_notes() {
    let mut vowel = clip("ɑ", 2.0);
    vowel.pitch = vec![57.0, 60.0, 59.0];
    vowel.length = Some(Length::Notes(vec![0.06, 1.88, 0.06]));
    let mut phrase = score(vowel);
    phrase.voice.glide = 0.21;
    phrase.voice.vibrato = 0.0;
    let sung = plan(&phrase);
    phrase.voice.support = 0.0;
    let plain = plan(&phrase);
    for t in [0.06, 1.94] {
        let pitch = |p: &Plan| hz_to_midi(p.controls(at(t)).hz);
        assert!((pitch(&sung) - pitch(&plain)).abs() < 0.02);
    }
}

#[test]
fn support_can_enter_and_leave_the_speaking_register_without_a_written_note() {
    let mut vowel = clip("ɑ", 2.8);
    vowel.sung = Some(Curve(vec![(0.5, 0.0), (1.0, 1.0), (1.8, 1.0), (2.3, 0.0)]));
    let mut phrase = score(vowel);
    phrase.voice.model = "af_bella".into();
    let performance = plan(&phrase);
    // The control smoother leaves a small tail on either side of a change.
    assert!(performance.controls(at(0.32)).support < f32::EPSILON);
    assert!(performance.controls(at(1.35)).support > 0.69);
    assert!(performance.controls(at(2.55)).support < f32::EPSILON);

    phrase.voice.model = "tract".into();
    assert!(plan(&phrase).controls(at(1.35)).support > 0.69);
}

#[test]
fn a_sung_nasal_carries_the_swell_but_an_ordinary_onset_does_not() {
    let mut hum = clip("m̩", 2.0);
    hum.pitch.push(57.0);
    let mut line = score(hum.clone());
    line.voice.model = "af_heart".into();
    let hummed = plan(&line);
    assert!(hummed.controls(at(1.0)).support > 0.69);
    assert!(hummed.controls(at(1.0)).gain > hummed.controls(at(1.9)).gain);

    hum.ipa = "mi".into();
    hum.length = Some(Length::Total(2.6));
    hum.phones.push(PhoneEdit {
        index: 0,
        length: Some(2.0),
        ..PhoneEdit::default()
    });
    line.segments = vec![hum.into()];
    assert!(plan(&line).controls(at(1.0)).support < f32::EPSILON);
}

#[test]
fn support_shapes_the_held_vowel_and_leaves_written_controls_alone() {
    let mut word = clip("flaɪ", 2.8);
    word.pitch = vec![60.0];
    word.phones.push(PhoneEdit {
        index: 2,
        offglide: Some(0.20),
        ..PhoneEdit::default()
    });
    let mut phrase = score(word);
    phrase.voice = Voice {
        model: "af_heart".into(),
        support: 1.0,
        ..steady_voice()
    };
    let supported = plan(&phrase);
    phrase.voice.support = 0.0;
    let previous = plan(&phrase);
    assert_eq!(supported.performance.timing, previous.performance.timing);
    let vowel = &supported.performance.timing.rows[0];
    // The bidirectional control smoother has an exponentially decaying tail.
    assert!(supported.controls(vowel.vowel.unwrap()).support < 1e-6);
    assert!(supported.controls(at(1.38)).support > 0.99);
    assert!(supported.controls(at(1.38)).gain > previous.controls(at(1.38)).gain);
    assert!(supported.controls(vowel.offglide.unwrap()).support < 1e-6);
    for sample in (0..supported.samples).step_by(120) {
        // No automatic pitch motion with drift and vibrato both at zero.
        assert_eq!(supported.controls(sample).hz, previous.controls(sample).hz);
    }

    let Segment::Syllable(word) = &mut phrase.segments[0] else {
        unreachable!()
    };
    word.gain = Curve(vec![(0.0, -1.0), (2.8, -8.0)]);
    word.bend = Curve(vec![(0.0, -0.2), (2.8, 0.1)]);
    word.vibrato = Some(Curve(vec![(0.5, 0.2), (2.0, 0.6)]));
    word.breath = Some(Curve::constant(0.08));
    word.tension = Some(Curve::constant(-0.12));
    phrase.voice.drift = 1.0;
    let written = plan(&phrase);
    phrase.voice.support = 1.0;
    let shaped = plan(&phrase);
    for sample in (0..shaped.samples).step_by(120) {
        let a = written.controls(sample);
        let b = shaped.controls(sample);
        assert_eq!(
            (a.gain, a.hz, a.breath, a.tension),
            (b.gain, b.hz, b.breath, b.tension)
        );
    }
}

#[test]
fn directing_the_offglide_keeps_the_swell_and_replaces_the_release() {
    use notation::{Anchor, Control, Lane, Movement, Row, Scope, Shape};

    let mut word = clip("noʊ", 2.8);
    word.pitch = vec![60.0];
    word.phones.push(PhoneEdit {
        index: 1,
        offglide: Some(0.22),
        ..PhoneEdit::default()
    });
    let mut phrase = score(word);
    phrase.voice.model = "af_heart".into();
    let automatic = plan(&phrase);

    let lane = |control, value| Lane {
        control,
        relative: false,
        values: vec![Some(value)],
    };
    phrase.notation = Some(Notation {
        rows: vec![Row::default()],
        movements: vec![Movement {
            scope: Scope::Local(0),
            start: Anchor::Offglide.into(),
            end: Anchor::End.into(),
            gesture: None,
            strength: 1.0,
            smooth: true,
            shape: Shape::Lanes(vec![lane(Control::Gain, -8.0), lane(Control::Breath, 0.31)]),
            source: "offglide..end".into(),
        }],
    });
    let directed = plan(&phrase);
    phrase.voice.support = 0.0;
    let plain = plan(&phrase);
    let levels = |take: &Plan, time| {
        let frame = take.controls(at(time));
        (frame.gain, frame.breath)
    };
    assert_ne!(levels(&automatic, 1.3), levels(&plain, 1.3));
    assert_eq!(levels(&directed, 1.3), levels(&automatic, 1.3));
    assert_eq!(levels(&directed, 2.7), levels(&plain, 2.7));
}

#[test]
#[ignore = "requires the local voice pack from scripts/install_voices.py"]
fn a_long_note_keeps_its_body_in_the_high_and_airy_voices() {
    for (model, ipa, note) in [
        ("af_bella", "sɑ", 69.0),
        ("af_bella", "m̩", 69.0),
        ("af_nicole", "noʊ", 60.0),
    ] {
        let mut word = clip(ipa, 2.85);
        word.pitch = vec![note];
        let mut phrase = score(word);
        phrase.voice.model = model.into();
        let audio = render(&phrase).unwrap();
        assert_eq!(audio.len(), at(2.85));
        check_pitch(&audio, &[(0.70, note), (1.40, note), (2.38, note)]);
        for frame in audio[at(0.4)..at(2.42)].chunks_exact(at(0.05)) {
            let power = frame.iter().map(|x| x * x).sum::<f32>() / frame.len() as f32;
            assert!(
                power > 0.000025,
                "{model} lost its vowel at {power} mean square"
            );
        }
    }
}

#[test]
#[ignore = "requires the local voice pack from scripts/install_voices.py"]
fn support_leaves_speech_unchanged_and_keeps_the_sung_clock() {
    let mut word = clip("mi", 2.2);
    word.pitch.push(55.0);
    let mut phrase = score(word);
    phrase.voice.model = "am_michael".into();
    phrase.voice.support = 0.0;
    let previous = render(&phrase).unwrap();
    phrase.voice.support = 0.8;
    let supported = render(&phrase).unwrap();
    assert_eq!(previous.len(), supported.len());
    assert_ne!(previous, supported);
    check_pitch(&supported, &[(0.5, 55.0), (1.8, 55.0)]);
    phrase.sung = Some(Curve::constant(0.0));
    let spoken = render(&phrase).unwrap();
    phrase.voice.support = 0.0;
    assert_eq!(spoken, render(&phrase).unwrap());
}

#[test]
fn a_question_rises_and_a_statement_falls() {
    let pitch = |text| hz_to_midi(plan(&score(clip(text, 0.65))).controls(at(0.62)).hz);
    assert!(pitch("mi?") - pitch("mi.") > 5.0);
}

#[test]
fn local_timbre_and_phone_edits_override_the_voice_at_their_own_times() {
    let mut s = clip("mi", 0.5);
    s.mode = Some("edge".into());
    s.twang = Some(Curve(vec![(0.0, 0.1), (0.5, 0.6)]));
    s.phones.push(PhoneEdit {
        index: 0,
        length: Some(0.1),
        breath: Some(0.6),
        bend: -2.0,
        gain: -12.0,
        ..PhoneEdit::default()
    });
    let mut phrase = score(s);
    phrase.segments.insert(0, Segment::Rest(0.3));
    phrase.voice = steady_voice();
    phrase.voice.mode = Some("neutral".into());
    phrase.voice.breath = Curve::constant(0.1);
    let p = plan(&phrase);
    let onset = p.controls(at(0.35));
    let vowel = p.controls(at(0.55));
    assert!((onset.breath - 0.6).abs() < 0.001);
    assert!((vowel.breath - 0.1).abs() < 0.001);
    assert!((vowel.twang - 0.35).abs() < 0.001);
    assert!(vowel.metal > 0.9);
    assert!((hz_to_midi(onset.hz) - 48.0).abs() < 0.01);
    assert!((onset.gain / vowel.gain - 0.251).abs() < 0.001);
}

#[test]
fn vibrato_waits_for_the_vowel_and_can_narrow_again() {
    let mut s = clip("sɑ", 1.3);
    s.pitch = vec![57.0];
    s.vibrato = Some(Curve(vec![(0.8, 0.43), (1.1, 0.0)]));
    let mut phrase = score(s);
    phrase.voice = steady_voice();
    let p = plan(&phrase);
    let width = |start| {
        (start..start + 160)
            .map(|ms| {
                let c = p.controls(at(ms as f64 * 0.001));
                (hz_to_midi(c.hz) - 57.0).abs()
            })
            .fold(0.0, f32::max)
    };
    assert!(width(120) < 0.01);
    assert!(width(540) > 0.40);
    assert!(width(1110) < 0.01);
}

fn check_pitch(audio: &[f32], targets: &[(f64, f32)]) {
    let analysis = analyze(audio, SAMPLE_RATE);
    for &(time, target) in targets {
        let index = (time / HOP_SECONDS).round() as usize;
        let mut window = analysis.f0[index - 12..=index + 12].to_vec();
        window.sort_by(f32::total_cmp);
        let pitch = hz_to_midi(window[12]);
        assert!(
            (pitch - target).abs() < 0.3,
            "expected note {target} at {time}s, measured {pitch}"
        );
    }
}

fn check_melisma(model: &str) {
    let mut s = clip("mɑ", 1.4);
    s.length = Some(Length::Notes(vec![0.55, 0.30, 0.55]));
    s.pitch = vec![57.0, 62.0, 60.0];
    let mut phrase = score(s);
    phrase.voice = steady_voice();
    phrase.voice.model = model.into();
    phrase.voice.glide = 0.065;
    let audio = render(&phrase).unwrap();
    assert_eq!(audio.len(), at(1.4));
    assert!(audio.iter().all(|x| x.abs() < 1.0));
    check_pitch(&audio, &[(0.35, 57.0), (0.69, 62.0), (1.05, 60.0)]);
    for frame in audio[at(0.25)..at(1.15)].chunks_exact(at(0.035)) {
        assert!(frame.iter().any(|x| x.abs() > 0.005), "a note dropped out");
    }
}

#[test]
fn a_melisma_has_three_measurable_notes_and_one_attack() {
    check_melisma("tract");
}

#[test]
fn pressure_driven_folds_carry_a_melisma_without_restarting() {
    check_melisma("physical");
}

#[test]
fn physical_voice_uses_score_time_and_needs_airflow() {
    let mut syllable = clip("steɪ", 0.6);
    syllable.pitch = vec![57.0];
    let mut phrase = score(syllable);
    let timing = inspect(&phrase).unwrap();
    phrase.voice.model = "physical".into();
    assert_eq!(inspect(&phrase).unwrap(), timing);
    let voice = render(&phrase).unwrap();
    assert_eq!(voice.len(), at(0.6));
    assert_eq!(voice, render(&phrase).unwrap());
    for larynx in [
        Larynx {
            coupling: 0.0,
            ..Larynx::default()
        },
        Larynx {
            adduction: 0.74,
            ..Larynx::default()
        },
        Larynx {
            pressure: 960.0,
            ..Larynx::default()
        },
    ] {
        phrase.voice.larynx = Some(larynx);
        let take = render(&phrase).unwrap();
        assert!(take[at(0.3)..].iter().any(|x| x.abs() > 0.01));
        assert_ne!(take, voice);
    }
    phrase.voice.larynx = Some(Larynx {
        pressure: 0.0,
        ..Larynx::default()
    });
    assert!(render(&phrase).unwrap().iter().all(|&x| x == 0.0));
}

fn physical_note(ipa: &str) -> Score {
    let mut note = clip(ipa, 1.05);
    note.pitch = vec![57.0];
    let mut phrase = score(note);
    phrase.voice = Voice {
        model: "physical".into(),
        ..steady_voice()
    };
    phrase
}

#[test]
fn physical_profiles_preserve_written_pitches_and_motion_directions() {
    let mut phrase = physical_note("meɪn");
    let baseline = render(&phrase).unwrap();
    let clock = articulation_samples(&phrase).unwrap();
    let targets = vec![
        PhysicalFrame {
            pitch_hz: crate::midi_to_hz(60.0),
            ..PhysicalFrame::default()
        };
        baseline.len().div_ceil(PHYSICAL_STEP) + 1
    ];
    for name in ["af_heart", "af_bella", "am_michael", "af_nicole"] {
        let profile: PhysicalProfile = name.parse().unwrap();
        phrase.voice.profile = Some(profile);
        assert_eq!(articulation_samples(&phrase).unwrap(), clock);
        assert_eq!(phrase.voice.speaking_pitch(40.0), 50.0);
        let take = render(&phrase).unwrap();
        assert!(take != baseline);
        assert!(take.iter().all(|x| x.is_finite()));
        check_pitch(&take, &[(0.52, 57.0)]);
        let moved = render_motion(&phrase, &clock, &targets).unwrap();
        check_pitch(&moved, &[(0.52, 60.0)]);
    }
}

#[test]
fn a_physical_profile_changes_only_unpinned_speech_durations() {
    let mut phrase = score(Syllable {
        ipa: "tʰɪl".into(),
        phones: vec![PhoneEdit {
            index: 0,
            length: Some(0.094),
            ..PhoneEdit::default()
        }],
        ..Syllable::default()
    });
    phrase.voice.model = "physical".into();
    let clock = articulation_samples(&phrase).unwrap();
    phrase.voice.profile = Some(PhysicalProfile::Nicole);
    let slow = articulation_samples(&phrase).unwrap();
    assert_eq!(&clock[..2], &slow[..2]);
    assert_eq!(slow[0] + slow[1], at(0.094));
    assert!(slow[2] > clock[2]);
    assert!(slow[3] > clock[3]);
}

#[test]
fn live_profile_targets_vary_with_pitch_and_respect_the_instrument_limits() {
    for profile in [
        PhysicalProfile::Heart,
        PhysicalProfile::Bella,
        PhysicalProfile::Michael,
        PhysicalProfile::Nicole,
    ] {
        let mut voice = PhysicalVoice::new(&Voice {
            model: "physical".into(),
            profile: Some(profile),
            anatomy: Some(Anatomy {
                velum: 0.0,
                ..Anatomy::default()
            }),
            ..Voice::default()
        })
        .unwrap();
        for ipa in ipa::VOWELS.chars().filter(|s| !s.is_ascii_uppercase()) {
            let low = voice.vowel_at(ipa, 110.0).unwrap();
            let high = voice.vowel_at(ipa, 440.0).unwrap();
            assert_ne!(low.oral_areas_mm2, high.oral_areas_mm2);
            assert_eq!(low.velum_area_mm2, 0.0);
            assert_eq!(high.pitch_hz, 440.0);
            voice.set_target(low, 120).unwrap();
            voice.set_target(high, 120).unwrap();
        }
        for ipa in ["eɪ", "aɪ", "oʊ", "aʊ", "ɔɪ"] {
            for target in voice.diphthong_at(ipa, 330.0).unwrap() {
                assert_eq!(target.pitch_hz, 330.0);
                voice.set_target(target, 0).unwrap();
            }
        }
        assert!(voice.vowel_at('ɑ', f32::NAN).is_none());
        assert!(voice.diphthong_at("eɪ", 8.0).is_none());
    }
}

#[test]
fn tract_dimensions_change_a_held_note_without_retuning_it() {
    let mut phrase = physical_note("meɪn");
    let unmodified = render(&phrase).unwrap();
    let normal = Anatomy::default();
    for shape in [
        Anatomy {
            pharynx: 1.25,
            ..normal
        },
        Anatomy {
            mouth: 0.82,
            ..normal
        },
        Anatomy {
            lips: 1.3,
            ..normal
        },
        Anatomy {
            velum: 0.0,
            ..normal
        },
        Anatomy {
            modification: 0.0,
            ..normal
        },
    ] {
        phrase.voice.anatomy = Some(shape);
        let changed = render(&phrase).unwrap();
        check_pitch(&changed, &[(0.38, 57.0), (0.68, 57.0)]);
        let delta: f32 = unmodified
            .iter()
            .zip(&changed)
            .map(|(a, b)| (a - b).abs())
            .sum();
        assert!(
            delta / changed.len() as f32 > 0.0001,
            "inaudible change for {shape:?}"
        );
    }
}

#[test]
fn opening_the_folds_replaces_pitch_with_a_whisper() {
    let mut phrase = physical_note("ɑ");
    let voiced = render(&phrase).unwrap();
    phrase.voice.breath = Curve::constant(1.0);
    let whisper = render(&phrase).unwrap();
    let periodicity = |audio: &[f32]| {
        let middle = &audio[at(0.28)..at(0.84)];
        let lag = (SAMPLE_RATE as f32 / 220.0).round() as usize;
        let energy: f32 = middle.iter().map(|x| x * x).sum();
        assert!(energy > 1e-6 * middle.len() as f32);
        middle
            .iter()
            .zip(&middle[lag..])
            .map(|(a, b)| a * b)
            .sum::<f32>()
            / energy
    };
    assert!(periodicity(&voiced) > 0.8);
    assert!(periodicity(&whisper).abs() < 0.24);
}

#[test]
fn moving_the_palate_does_not_whistle_at_the_control_rate() {
    // At 24 kHz, three-sample blocks let us measure the 8 kHz line
    // exactly. Coarse staircase motion creates an audible tone here.
    let audio = render(&physical_note("nɑnɑn")).unwrap();
    let mut worst = 0.0_f32;
    for window in audio.chunks_exact(at(0.025)) {
        let mut phase = [0.0; 3];
        let mut power = 0.0;
        for (i, &x) in window.iter().enumerate() {
            phase[i % 3] += x;
            power += x * x;
        }
        let [a, b, c] = phase;
        let line = (a - b).powi(2) + (b - c).powi(2) + (c - a).powi(2);
        worst = worst.max(line / (window.len() as f32 * power.max(1e-6)));
    }
    assert!(worst < 1e-4, "8 kHz line at {} dB", 10.0 * worst.log10());
}

#[test]
#[ignore = "requires the local voice pack from scripts/install_voices.py"]
fn the_neural_singer_holds_three_notes_on_the_same_vowel() {
    check_melisma("af_heart");
}

#[test]
fn syllabic_nasals_are_single_sustainable_sounds() {
    for ipa in ["m̩", "n̩", "ŋ̍"] {
        let mut hum = clip(ipa, 1.4);
        hum.pitch = vec![57.0, 62.0, 60.0];
        let mut line = score(hum);
        line.voice = steady_voice();
        let plan = inspect(&line).unwrap();
        assert_eq!(plan.timing.rows[0].vowel, Some(0));
        assert_eq!(plan.timing.rows[0].coda, Some(at(1.4)));
        assert_eq!(plan.timing.rows[0].phones.len(), 1);
        check_pitch(
            &render(&line).unwrap(),
            &[(0.25, 57.0), (0.7, 62.0), (1.15, 60.0)],
        );
    }
    let (ipa, pins) = inline_pins("ˈm̩[420ms].mi").unwrap();
    assert_eq!(pins, [(0, "420ms".into())]);
    assert_eq!(
        phone_index(&ipa, &notation::Selector::Sound("m".into())).unwrap(),
        1
    );
    assert_eq!(
        phone_index("ŋ̍", &notation::Selector::Sound("ŋ̩".into())).unwrap(),
        0
    );
    for bad in ["̩m", "t̩", "ɑ̩", "ŋ̩̍", "m[100ms]̩"] {
        assert!(inline_pins(bad).is_err(), "{bad}");
    }
}

#[test]
#[ignore = "requires the local voice pack from scripts/install_voices.py"]
fn a_closed_hum_carries_the_whole_melody() {
    for (model, start) in [
        ("af_heart", 57.0),
        ("am_michael", 50.0),
        ("af_nicole", 57.0),
    ] {
        let mut hum = clip("m̩", 1.5);
        hum.pitch = vec![start, start + 3.0, start + 2.0];
        let mut line = score(hum);
        line.voice.model = model.into();
        line.voice.vibrato = 0.0;
        let audio = render(&line).unwrap();
        check_pitch(
            &audio,
            &[(0.2, start), (0.75, start + 3.0), (1.25, start + 2.0)],
        );
        assert_eq!(audio[0], 0.0);
        assert_eq!(audio[at(1.5) - 1], 0.0);
        for frame in audio[at(0.12)..at(1.38)].chunks_exact(at(0.05)) {
            assert!(
                frame.iter().any(|x| x.abs() > 0.004),
                "{model} lost the hum"
            );
        }
    }
}

#[test]
fn a_vibrato_rate_change_keeps_phase_and_the_fine_motion_is_reproducible() {
    let mut held = clip("ɑ", 2.0);
    held.pitch = vec![57.0];
    held.vibrato = Some(Curve::constant(0.5));
    held.vibrato_rate = Some(Curve(vec![(0.0, 4.0), (0.91, 4.0), (0.911, 7.0)]));
    let mut line = score(held);
    line.voice = steady_voice();
    let phrase = plan(&line);
    let pitch = |ms| hz_to_midi(phrase.controls(at(ms as f64 / 1_000.0)).hz);
    let crossings = |start, end| {
        (start..end)
            .filter(|&ms| pitch(ms) < 57.0 && pitch(ms + 1) >= 57.0)
            .count()
    };
    assert!((1..=3).contains(&crossings(340, 840)));
    assert!((6..=8).contains(&crossings(960, 1960)));
    assert!((pitch(905) - pitch(915)).abs() < 0.25);
    line.voice.fluctuation = 0.12;
    let take = render(&line).unwrap();
    assert!(take == render(&line).unwrap());
    line.voice.fluctuation = 0.0;
    assert!(take != render(&line).unwrap());
}

#[test]
#[ignore = "requires the local voice pack from scripts/install_voices.py"]
fn an_unvoiced_opening_word_gets_a_second_reading() {
    let read = |ipa: &str| {
        let mut line = score(Syllable {
            ipa: ipa.into(),
            ..Syllable::default()
        });
        line.voice.model = "am_michael".into();
        line
    };
    let line = read("aɪ hˈɪd ðə kˈiz bɪnˈiθ ðə stˈɛɹz.");
    let take = inspect(&line).unwrap();
    assert!(take.notices.iter().any(|n| n.contains("secondary stress")));
    let first = &take.timing.rows[0].phones[0];
    assert!(first.len() > at(0.1));
    let audio = render(&line).unwrap();
    assert!(audio[first.clone()].iter().any(|x| x.abs() > 0.04));

    // Inserting a stress token must leave every phone addressable. A
    // written stress or an already voiced opening needs no intervention.
    let marked = inspect(&read("ˌaɪ hˈɪd ðə kˈiz bɪnˈiθ ðə stˈɛɹz.")).unwrap();
    assert_eq!(take.timing.rows[0].phones, marked.timing.rows[0].phones);
    assert!(marked.notices.is_empty());
    let clear = inspect(&read("aɪ nˈoʊ ɪts lˈeɪt.")).unwrap();
    assert!(clear.notices.is_empty());
}

#[test]
#[ignore = "requires the local voice pack from scripts/install_voices.py"]
fn a_predicted_speech_pause_cannot_swallow_the_middle_of_a_written_note() {
    // In the spoken reading this voice pauses between “fog” and “hid”.
    let words = "θˈɪk wˈaɪt fˈɑɡ hˈɪd hˈæf ðə ɹˈoʊd.";
    let notes = [57.0, 60.0, 62.0, 60.0, 64.0, 62.0, 60.0];
    let lengths = [0.45, 0.45, 0.8, 0.4, 0.6, 0.35, 1.1];
    let mut phrase = Score::default();
    phrase.voice.model = "af_nicole".into();
    for ((word, note), length) in words.split_whitespace().zip(notes).zip(lengths) {
        let mut syllable = clip(word, length);
        syllable.pitch.push(note);
        phrase.segments.push(syllable.into());
    }
    let audio = render(&phrase).unwrap();
    assert_eq!(audio.len(), at(4.15));
    check_pitch(&audio, &[(1.30, 62.0), (1.42, 62.0)]);
}

fn check_spoken_to_sung(model: &str) {
    let mut s = clip("mɑ", 1.9);
    s.pitch = vec![64.0];
    s.sung = Some(Curve(vec![
        (0.25, 0.0),
        (0.85, 1.0),
        (1.05, 1.0),
        (1.65, 0.0),
    ]));
    let mut phrase = score(s);
    phrase.voice = Voice {
        model: model.into(),
        pitch: Some(55.0),
        ..steady_voice()
    };
    let audio = render(&phrase).unwrap();
    // Listen to the output at both ends, at both midpoints and on the note.
    // An abrupt switch between speaking and singing would miss the midpoints.
    check_pitch(
        &audio,
        &[
            (0.19, 55.0),
            (0.55, 59.5),
            (0.95, 64.0),
            (1.35, 59.5),
            (1.71, 55.0),
        ],
    );
    for frame in audio[at(0.19)..at(1.71)].chunks_exact(at(0.025)) {
        assert!(frame.iter().any(|x| x.abs() > 0.005), "broken voicing");
    }
}

#[test]
fn the_same_voiced_sound_can_enter_and_leave_a_melody() {
    for model in ["tract", "physical"] {
        check_spoken_to_sung(model);
    }
}

#[test]
#[ignore = "requires the local voice pack from scripts/install_voices.py"]
fn a_neural_voice_can_enter_and_leave_a_melody() {
    check_spoken_to_sung("af_heart");
}

/// The analysis tracker is designed for recorded voices and stops at 1200 Hz.
/// Compare the cycles directly at the ends of the score's wider pitch range.
fn check_registers(model: &str) {
    let notes = [57.0, 36.0, 24.0, 57.0, 76.0, 84.0, 88.0, 96.0, 60.0];
    let mut syllable = clip("mɑ", 3.6);
    syllable.pitch = notes.to_vec();
    syllable.length = Some(Length::Notes(vec![0.4; notes.len()]));
    let mut phrase = score(syllable);
    phrase.voice = steady_voice();
    phrase.voice.model = model.into();
    phrase.voice.glide = 0.05;
    let audio = render(&phrase).unwrap();
    assert_eq!(audio.len(), at(3.6));
    for (i, note) in notes.iter().enumerate() {
        let lag = (SAMPLE_RATE as f32 / crate::midi_to_hz(*note)).round() as usize;
        let start = at(i as f64 * 0.4 + 0.13);
        let window = &audio[start..start + at(0.16)];
        let delayed = &audio[start + lag..start + lag + window.len()];
        let power = |samples: &[f32]| samples.iter().map(|x| x * x).sum::<f32>();
        let energy = power(window);
        let similarity = window.iter().zip(delayed).map(|(x, y)| x * y).sum::<f32>()
            / (energy * power(delayed)).sqrt();
        assert!(
            energy / window.len() as f32 > 1e-6,
            "{model} dropped note {note}"
        );
        assert!(
            similarity > 0.70,
            "{model} note {note} has cycle similarity {similarity}"
        );
    }
}

#[test]
fn the_tract_follows_the_score_from_c1_to_c7() {
    check_registers("tract");
}

#[test]
fn pressure_driven_register_changes_keep_the_fundamental() {
    check_registers("physical");
}

#[test]
#[ignore = "requires the local voice pack from scripts/install_voices.py"]
fn the_neural_singer_keeps_the_fundamental_through_register_changes() {
    check_registers("af_heart");
}

#[test]
fn invalid_or_ambiguous_scores_fail_instead_of_rendering_silence() {
    let reject = |phrase: Score, expected: &str| {
        let message = render(&phrase).unwrap_err();
        assert!(message.contains(expected), "{message}");
    };
    reject(Score::default(), "at least one");
    reject(score(clip(" /…/ ", 0.2)), "a sound");
    reject(score(clip("miˈ", 0.2)), "vowel after");
    reject(score(clip("t͡k", 0.2)), "unsupported tied");
    reject(score(clip("λ", 0.2)), "unsupported IPA");
    reject(score(clip("i", f64::INFINITY)), "length");
    reject(score(clip("ɑ. i", 0.2)), "needs more time");
    let mut phrase = score(clip("ɑ", 0.3));
    phrase.singing = true;
    reject(phrase.clone(), "needs a pitch");
    phrase.singing = false;
    phrase.voice.mode = Some("flute".into());
    reject(phrase.clone(), "does not know mode");
    phrase.voice = Voice::default();
    phrase.voice.model = "../other".into();
    reject(phrase.clone(), "unknown voice model");
    phrase.voice = Voice::default();
    phrase.sung = Some(Curve::constant(f32::NAN));
    reject(phrase.clone(), "sung");
    phrase.sung = None;
    phrase.segments.push(Segment::Rest(120.0));
    reject(phrase, "at most 120");
}

#[test]
fn phone_and_note_edits_must_fit_their_segment() {
    let mut s = clip("steɪ", 0.5);
    let edit = PhoneEdit {
        index: 2,
        length: Some(0.6),
        ..PhoneEdit::default()
    };
    s.phones = vec![edit.clone()];
    assert!(render(&score(s.clone())).unwrap_err().contains("more time"));
    s.phones.push(edit);
    assert!(render(&score(s.clone())).unwrap_err().contains("twice"));
    s.phones[1].index = 3;
    assert!(render(&score(s.clone())).unwrap_err().contains("3 sounds"));
    s.phones.clear();
    s.pitch = vec![57.0, 60.0];
    s.length = Some(Length::Notes(vec![0.4]));
    assert!(render(&score(s)).unwrap_err().contains("length per pitch"));
}

#[test]
fn offglide_edits_leave_room_for_the_first_vowel_and_stay_local_to_a_phone() {
    let mut s = clip("aʊ", 0.4);
    s.phones.push(PhoneEdit {
        index: 0,
        offglide: Some(0.18),
        ..PhoneEdit::default()
    });
    let row = inspect(&score(s.clone())).unwrap().timing.rows.remove(0);
    assert_eq!(row.phones.len(), 1);
    assert_eq!(row.phones[0], 0..at(0.4));
    assert_eq!(row.offglide, Some(at(0.22)));

    s.ipa = "aʊ.a".into();
    let row = inspect(&score(s.clone())).unwrap().timing.rows.remove(0);
    assert_eq!(row.offglide, None);

    s.ipa = "a".into();
    assert!(inspect(&score(s.clone()))
        .unwrap_err()
        .contains("needs a diphthong"));
    s.ipa = "aʊ".into();
    for (offglide, diagnostic) in [
        (0.0, "positive duration"),
        (f64::NAN, "positive duration"),
        (0.000001, "rounds to zero samples"),
        (0.4, "shorter than its diphthong"),
    ] {
        s.phones[0].offglide = Some(offglide);
        assert!(inspect(&score(s.clone())).unwrap_err().contains(diagnostic));
    }
}

#[test]
fn inhale_uses_rest_timing_without_changing_adjacent_phrases() {
    let mut phrase = Score {
        segments: vec![
            clip("hə", 0.31).into(),
            Segment::Rest(0.2345),
            clip("lu", 0.42).into(),
            Segment::Rest(0.1),
        ],
        rate: 1.25,
        ..Score::default()
    };
    let silent = render(&phrase).unwrap();
    phrase.segments[1] = Segment::Inhale {
        seconds: 0.2345,
        gain: 0.0,
    };
    let breath = render(&phrase).unwrap();
    let start = at(0.31 / 1.25);
    let end = at((0.31 + 0.2345) / 1.25);
    assert_eq!(breath.len(), silent.len());
    assert_eq!(breath[..start], silent[..start]);
    assert_eq!(breath[end..], silent[end..]);
    assert_eq!(breath[start], 0.0);
    assert_eq!(breath[end - 1], 0.0);
    let inhalation = &breath[start..end];
    let rms = (inhalation.iter().map(|x| x * x).sum::<f32>() / inhalation.len() as f32).sqrt();
    assert!((0.008..0.045).contains(&rms), "inhale RMS {rms}");
    assert_eq!(breath, render(&phrase).unwrap());
}

#[test]
fn inhale_can_play_alone_and_follows_segment_and_phrase_gain() {
    let mut phrase = Score {
        segments: vec![Segment::Inhale {
            seconds: 0.2,
            gain: 0.0,
        }],
        voice: Voice {
            model: "af_heart".into(),
            ..Voice::default()
        },
        singing: true,
        ..Score::default()
    };
    let breath = render(&phrase).unwrap();
    assert_eq!(breath.len(), at(0.2));
    phrase.voice.model = "tract".into();
    assert_eq!(render(&phrase).unwrap(), breath);
    phrase.gain = Curve::constant(-6.0);
    phrase.segments[0] = Segment::Inhale {
        seconds: 0.2,
        gain: -6.0,
    };
    let softer = render(&phrase).unwrap();
    let ratio = 10.0_f32.powf(-12.0 / 20.0);
    assert!(breath
        .iter()
        .zip(softer)
        .all(|(x, y)| (x * ratio - y).abs() < 1e-7));
    phrase.segments[0] = Segment::Inhale {
        seconds: 0.2,
        gain: f32::NAN,
    };
    assert!(render(&phrase).unwrap_err().contains("inhale gain"));
}

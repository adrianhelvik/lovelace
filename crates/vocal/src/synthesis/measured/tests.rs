use lovelace_voice::{Voice as Singer, HOP};

use super::{prepare, render, tune::Tune};
use crate::midi_to_hz;
use crate::synthesis::{ipa, Curve, Length, Score, Segment, Syllable, Voice, SAMPLE_RATE};

const RATE: f32 = SAMPLE_RATE as f32;

fn rms(audio: &[f32]) -> f32 {
    (audio.iter().map(|x| x * x).sum::<f32>() / audio.len() as f32).sqrt()
}

/// Period by normalized autocorrelation, refined between samples.
fn pitch(audio: &[f32], low: f32, high: f32) -> f32 {
    let score = |lag: usize| {
        let (a, b) = (&audio[..audio.len() - lag], &audio[lag..]);
        let dot: f32 = a.iter().zip(b).map(|(x, y)| x * y).sum();
        dot / (a.iter().map(|x| x * x).sum::<f32>() * b.iter().map(|x| x * x).sum::<f32>())
            .sqrt()
            .max(1e-12)
    };
    let range = (RATE / high) as usize..(RATE / low) as usize;
    let top = range.clone().map(score).fold(f32::MIN, f32::max);
    let lag = range
        .clone()
        .find(|&lag| {
            score(lag) > 0.93 * top && score(lag) >= score(lag - 1) && score(lag) >= score(lag + 1)
        })
        .expect("a period");
    let (a, b, c) = (score(lag - 1), score(lag), score(lag + 1));
    RATE / (lag as f32 + 0.5 * (a - c) / (a - 2.0 * b + c))
}

/// A note without any movement of its own, for measuring pitch.
fn sung(voice: &str, ipa: &str, midi: f32, seconds: f64) -> Vec<f32> {
    let still = Voice {
        vibrato: 0.0,
        drift: 0.0,
        support: 0.0,
        ..Voice::default()
    };
    sung_by(voice, still, ipa, midi, seconds)
}

fn sung_by(name: &str, voice: Voice, ipa: &str, midi: f32, seconds: f64) -> Vec<f32> {
    let score = Score {
        singing: true,
        segments: vec![Segment::from(Syllable {
            ipa: ipa.into(),
            length: Some(Length::Total(seconds)),
            pitch: vec![midi],
            ..Syllable::default()
        })],
        voice: Voice {
            model: name.into(),
            ..voice
        },
        ..Score::default()
    };
    let phones = ipa::parse(&score).expect("a pronunciation");
    render(&score, &phones).expect("a performance")
}

#[test]
fn voices_load_and_know_every_sound_of_the_score() {
    for voice in ["ada", "byron"] {
        let bank = Singer::named(voice).expect("a voice");
        assert!((90.0..220.0).contains(&bank.register()));
        for symbol in "iɪɛæɑɒɔʊuʌəɚɜaeoAIOWYpbtdkɡfvθðszʃʒhmnŋlɹjwɾʔʧʤ".chars() {
            let name = super::arpabet(symbol);
            assert_ne!(name, "pau", "{symbol}");
            assert!(bank.sound(name).is_some(), "{symbol} in {voice}");
        }
    }
}


#[test]
fn both_voices_sing_in_tune_across_their_range() {
    for (voice, notes) in [("ada", [57.0, 64.0, 72.0]), ("byron", [45.0, 52.0, 60.0])] {
        for midi in notes {
            let audio = sung(voice, "lɑ", midi, 1.2);
            let hz = crate::midi_to_hz(midi);
            let measured = pitch(&audio[12_000..18_000], hz / 1.4, hz * 1.4);
            let cents = 1200.0 * (measured / hz).log2();
            assert!(cents.abs() < 12.0, "{voice} sings {midi} {cents} cents away");
        }
    }
}


#[test]
fn a_long_note_keeps_its_level_and_stays_alive() {
    for (voice, midi) in [("ada", 62.0), ("byron", 50.0)] {
        let natural = Voice {
            support: 0.0,
            ..Voice::default()
        };
        let audio = sung_by(voice, natural, "nɑ", midi, 3.0);
        let levels: Vec<f32> = audio[24_000..60_000]
            .chunks_exact(2400)
            .map(|c| 20.0 * rms(c).log10())
            .collect();
        let (low, high) = levels
            .iter()
            .fold((f32::MAX, f32::MIN), |(l, h), &x| (l.min(x), h.max(x)));
        assert!(high - low < 5.0, "{voice} moves by {} dB", high - low);
        assert!(high - low > 0.3, "{voice} is frozen");
    }
}


/// Reported by ear as “a small detached scrape” after “slow”. The breath came
/// from a spoken word, and was brighter than the note it followed.
#[test]
fn a_note_ends_clean() {
    let treble = |audio: &[f32]| {
        let turns: Vec<f32> = audio.windows(3).map(|w| w[0] - 2.0 * w[1] + w[2]).collect();
        20.0 * rms(&turns).max(1e-7).log10()
    };
    for (voice, midi) in [("ada", 57.0), ("byron", 45.0)] {
        for word in ["slˈoʊ", "ɹˈeɪn", "nˈoʊ", "mˈi"] {
            let audio = sung_by(voice, Voice::default(), word, midi, 2.0);
            let end = 2 * SAMPLE_RATE as usize;
            let note = &audio[end - end / 6..end - end / 20];
            let after = audio[end - end / 20..].chunks_exact(SAMPLE_RATE as usize / 100);
            let faint = after.skip_while(|block| rms(block) > 0.03 * rms(note));
            let most = faint.map(treble).fold(f32::MIN, f32::max);
            let more = most - treble(note);
            assert!(more < 2.0, "{voice} {word}: the breath is {more:.0} dB brighter");
        }
    }
}

#[test]
fn a_rest_is_silent() {
    let word = |ipa: &str| {
        Segment::from(Syllable {
            ipa: ipa.into(),
            ..Syllable::default()
        })
    };
    let score = Score {
        segments: vec![word("stˈɑp."), Segment::Rest(0.8), word("ɡˈoʊ.")],
        voice: Voice {
            model: "ada".into(),
            ..Voice::default()
        },
        ..Score::default()
    };
    let phones = ipa::parse(&score).unwrap();
    let plan = super::plan(&score, &phones).unwrap();
    let audio = render(&score, &phones).unwrap();
    let rest = plan.performance.timing.rows[1].start..plan.performance.timing.rows[1].end;
    let middle = &audio[rest.start + 60 * HOP..rest.end - 40 * HOP];
    assert!(rms(middle) < 1e-3, "{}", rms(middle));
    assert!(rms(&audio[..rest.start]) > 0.02);
    assert!(rms(&audio[rest.end..]) > 0.02);
}

/// What a singer adds to the written notes of a song, in semitones, with the
/// start of each vowel in seconds.
fn tune(rows: &[(&str, f32)], voice: Voice) -> (Tune, Vec<f32>) {
    let score = Score {
        singing: true,
        segments: rows
            .iter()
            .map(|&(ipa, midi)| {
                Segment::from(Syllable {
                    ipa: ipa.into(),
                    length: Some(Length::Total(0.5)),
                    pitch: vec![midi],
                    ..Syllable::default()
                })
            })
            .collect(),
        voice: Voice {
            model: "ada".into(),
            ..voice
        },
        ..Score::default()
    };
    let phones = ipa::parse(&score).expect("a pronunciation");
    let (plan, ..) = prepare(&score, &phones).expect("a plan");
    let rows = &plan.performance.timing.rows;
    let vowels = rows
        .iter()
        .map(|row| row.vowel.expect("a vowel") as f32 / RATE)
        .collect();
    (Tune::new(&score, &phones, &plan), vowels)
}

#[test]
fn a_step_up_lands_with_the_vowel_and_a_step_down_before_it() {
    let exact = Voice {
        drift: 0.0,
        ..Voice::default()
    };
    let (tune, vowels) = tune(&[("lɑ", 60.0), ("lɑ", 64.0), ("lɑ", 60.0)], exact);
    // The written step is at the start of the consonant.
    let up = |ms: f32| tune.at(vowels[1] + ms / 1000.0);
    assert!(up(-60.0) < -3.0, "still below, {:.1}", up(-60.0));
    assert!((-3.2..-0.6).contains(&up(0.0)), "on the way, {:.1}", up(0.0));
    assert!(up(60.0).abs() < 0.5, "there, {:.1}", up(60.0));
    let down = |ms: f32| tune.at(vowels[2] + ms / 1000.0);
    assert!(down(5.0).abs() < 0.5, "already there, {:.1}", down(5.0));
    for (i, vowel) in vowels.iter().enumerate() {
        let held = tune.at(vowel + 0.25);
        assert!(held.abs() < 0.05, "note {i} is {held:.2} off in its middle");
    }
}

#[test]
fn a_repeated_note_gives_way_in_its_consonant() {
    let song = [("mɑ", 60.0), ("mɑ", 60.0), ("sɑ", 60.0)];
    let (tuned, vowels) = tune(&song, Voice::default());
    let held = |i: usize| tuned.at(vowels[i] + 0.2);
    assert!(tuned.at(vowels[1] - 0.02) < held(1).min(held(0)) - 0.3);
    assert!(tuned.at(vowels[1] + 0.03) > held(1) + 0.2);
    assert!(
        tuned.at(vowels[2] - 0.02) > held(2).min(held(1)) - 0.1,
        "an S has no pitch to bend"
    );
    // A score that asks for a machine gets one.
    let still = Voice {
        drift: 0.0,
        glide: 0.0,
        ..Voice::default()
    };
    let (tuned, vowels) = tune(&song, still);
    for vowel in vowels {
        assert_eq!(tuned.at(vowel - 0.02), 0.0);
        assert_eq!(tuned.at(vowel + 0.03), 0.0);
    }
}

/// Reported by ear as auto-tuned. Every note was right in the middle.
#[test]
fn a_singer_lands_near_a_note_and_always_in_the_same_place() {
    let song = [("lɑ", 60.0), ("mi", 64.0), ("lɑ", 62.0), ("mi", 64.0), ("doʊ", 60.0)];
    let landings = |song: &[(&str, f32)], drift: f32| {
        let voice = Voice {
            drift,
            ..Voice::default()
        };
        let (tune, vowels) = tune(song, voice);
        vowels.iter().map(|vowel| tune.at(vowel + 0.2)).collect::<Vec<_>>()
    };
    let take = landings(&song, 1.0);
    assert!(take.iter().all(|miss| miss.abs() <= 0.4), "{take:?}");
    let spread = take.iter().map(|miss| miss.abs()).sum::<f32>() / 5.0;
    assert!((0.03..0.25).contains(&spread), "{take:?}");
    assert_eq!(take, landings(&song, 1.0), "a take can be repeated");
    assert!(landings(&song, 0.0).iter().all(|miss| miss.abs() < 1e-4));

    // Another word in the middle leaves the other notes where they were.
    let mut edited = song;
    edited[2].0 = "noʊ";
    let new = landings(&edited, 1.0);
    for i in [0, 1, 3, 4] {
        assert!((take[i] - new[i]).abs() < 0.01, "note {i}: {take:?}, {new:?}");
    }
}

/// Reported by ear as “stops dead”. The audio ended with the last sound and
/// cut off the breath behind it.
#[test]
fn a_line_dies_away_after_its_last_sound() {
    for model in Singer::NAMES {
        for ipa in ["stˈɪl ɹˈeɪnɪŋ?", "kˈʌm hˈoʊm.", "sˈi"] {
            let score = Score {
                segments: vec![Segment::from(Syllable {
                    ipa: ipa.into(),
                    ..Syllable::default()
                })],
                voice: Voice {
                    model: (*model).into(),
                    ..Voice::default()
                },
                ..Score::default()
            };
            let phones = ipa::parse(&score).expect("a pronunciation");
            let audio = render(&score, &phones).expect("a performance");
            let level = |audio: &[f32]| {
                let power = audio.iter().map(|x| x * x).sum::<f32>() / audio.len() as f32;
                10.0 * power.max(1e-12).log10()
            };
            let blocks: Vec<f32> = audio.chunks_exact(240).map(level).collect();
            let loudest = blocks.iter().copied().fold(-99.0, f32::max);
            let last = blocks.iter().rposition(|b| *b > loudest - 15.0).expect("a voice");
            assert!(blocks.len() > last + 12, "{model} {ipa}: ends at once");
            for (step, pair) in blocks[last..].windows(2).enumerate() {
                let fall = pair[0].max(loudest - 60.0) - pair[1].max(loudest - 60.0);
                assert!(fall < 24.0, "{model} {ipa}: {fall:.0} dB in 10 ms, {step}0 ms after the end");
            }
        }
    }
}

/// Reported by ear as an “electronic choir patch”. Both singers of a duet had
/// the same vibrato, cycle for cycle.
#[test]
fn two_singers_dont_waver_in_step() {
    let vibrato = Voice {
        vibrato: 0.3,
        ..Voice::default()
    };
    // Semitones around the note, every 20 ms of the middle of it.
    let path = |name: &str, midi: f32| {
        let audio = sung_by(name, vibrato.clone(), "ɡˈɔn", midi, 3.0);
        let (low, high) = (midi_to_hz(midi - 3.0), midi_to_hz(midi + 3.0));
        let path: Vec<f32> = (40..130)
            .map(|i| 12.0 * pitch(&audio[i * 480..i * 480 + 960], low, high).log2())
            .collect();
        let middle = path.iter().sum::<f32>() / path.len() as f32;
        path.iter().map(|x| x - middle).collect::<Vec<_>>()
    };
    let alike = |a: &[f32], b: &[f32]| {
        let dot = |a: &[f32], b: &[f32]| a.iter().zip(b).map(|(x, y)| x * y).sum::<f32>();
        dot(a, b) / (dot(a, a) * dot(b, b)).sqrt()
    };
    let (ada, byron) = (path("ada", 64.0), path("byron", 52.0));
    let third = path("ada", 60.0);
    assert!(alike(&ada, &path("ada", 64.0)) > 0.999, "a take can be repeated");
    for (name, other) in [("byron", byron), ("a third below", third)] {
        let alike = alike(&ada, &other);
        assert!(alike < 0.75, "ada and {name}: {alike:.2}");
    }
}

/// Reported by ear as “a bit flat”. A crescendo in a score was a volume knob.
#[test]
fn a_written_crescendo_opens_the_voice() {
    for (voice, midi) in [("ada", 62.0), ("byron", 50.0)] {
        let score = |gain: f32| Score {
            singing: true,
            segments: vec![Segment::from(Syllable {
                ipa: "lɑ".into(),
                length: Some(Length::Total(1.5)),
                pitch: vec![midi],
                gain: Curve(vec![(0.0, gain)]),
                ..Syllable::default()
            })],
            voice: Voice {
                model: voice.into(),
                vibrato: 0.0,
                drift: 0.0,
                support: 0.0,
                ..Voice::default()
            },
            ..Score::default()
        };
        // Everything, and what is left of it above 2 kHz.
        let bands = |gain: f32| {
            let score = score(gain);
            let phones = ipa::parse(&score).expect("a pronunciation");
            let audio = render(&score, &phones).expect("a performance");
            let middle = &audio[14_400..24_000];
            let mut high = middle.to_vec();
            for _ in 0..3 {
                let (mut x1, mut y1) = (0.0, 0.0);
                let pole = (-std::f32::consts::TAU * 2000.0 / RATE).exp();
                for x in &mut high {
                    let y = pole * (y1 + *x - x1);
                    (x1, y1) = (*x, y);
                    *x = y;
                }
            }
            (20.0 * rms(middle).log10(), 20.0 * rms(&high).log10())
        };
        let ((soft, soft_top), (loud, loud_top)) = (bands(-8.0), bands(4.0));
        let (whole, top) = (loud - soft, loud_top - soft_top);
        assert!((whole - 12.0).abs() < 1.5, "{voice} grows by {whole:.1} dB, not 12");
        assert!(top > whole + 3.0, "{voice}: the top grows by {top:.1} of {whole:.1} dB");
    }
}

/// A direction changes the singer and not the song.
#[test]
fn a_direction_leaves_the_note_alone() {
    for name in Singer::NAMES {
        let hz = midi_to_hz(60.0);
        let (soft, loud) = (
            sung(name, "[softly] ɑ", 60.0, 1.2),
            sung(name, "[loudly] ɑ", 60.0, 1.2),
        );
        assert_eq!(soft.len(), loud.len(), "{name}");
        let middle = 7200..19_200;
        for audio in [&soft, &loud] {
            let cents = 1200.0 * (pitch(&audio[middle.clone()], 200.0, 340.0) / hz).log2();
            assert!(cents.abs() < 15.0, "{name} is {cents:.0} cents away");
        }
        let growth = 20.0 * (rms(&loud[middle.clone()]) / rms(&soft[middle])).log10();
        assert!((7.0..15.0).contains(&growth), "{name} grows by {growth:.1} dB");
    }
}

#[test]
fn a_voice_that_cannot_act_says_so() {
    let score = Score {
        segments: vec![Segment::from(Syllable {
            ipa: "[softly] jˈɛs".into(),
            ..Syllable::default()
        })],
        ..Score::default()
    };
    let why = crate::synthesis::render(&score).expect_err("a direction needs a measured voice");
    assert!(why.contains("ada"), "{why}");
}

/// Reported by ear: the two voices of a duet sound “like one organ”. They
/// changed notes in the same sample.
#[test]
fn two_singers_never_change_notes_together() {
    let line = |octave: f32| Score {
        singing: true,
        segments: [("ɹˈeɪn", 60.0), ("kˈʌmz", 62.0), ("dˈaʊn", 64.0), ("nˈaʊ", 60.0)]
            .map(|(ipa, midi)| {
                Segment::from(Syllable {
                    ipa: ipa.into(),
                    length: Some(Length::Notes(vec![0.8, 0.7])),
                    pitch: vec![midi - octave, midi + 2.0 - octave],
                    ..Syllable::default()
                })
            })
            .into(),
        voice: Voice {
            model: if octave > 0.0 { "byron" } else { "ada" }.into(),
            ..Voice::default()
        },
        ..Score::default()
    };
    let changes = |score: &Score| -> (Vec<f32>, usize) {
        let phones = ipa::parse(score).expect("a pronunciation");
        let (plan, ..) = prepare(score, &phones).expect("a plan");
        let rows = &plan.performance.timing.rows;
        let notes = rows.iter().flat_map(|row| row.notes.iter().copied());
        (notes.map(|at| at as f32 / RATE).skip(1).collect(), plan.samples)
    };
    let (ada, byron) = (changes(&line(0.0)), changes(&line(12.0)));
    assert_eq!(ada.1, byron.1, "they still finish together");
    let gaps: Vec<f32> = ada.0.iter().zip(&byron.0).map(|(a, b)| (a - b).abs()).collect();
    let mean = gaps.iter().sum::<f32>() / gaps.len() as f32;
    assert!((0.008..0.04).contains(&mean), "{:.0} ms apart: {gaps:?}", 1000.0 * mean);
    // Nobody drifts away from the beat.
    for (i, at) in ada.0.iter().enumerate() {
        let beat = [0.8, 1.5, 2.3, 3.0, 3.8, 4.5, 5.3][i];
        assert!((at - beat).abs() < 0.046, "change {i} at {at:.3}, beat {beat}");
    }
    let mut strict = line(0.0);
    strict.voice.drift = 0.0;
    assert!((changes(&strict).0[2] - 2.3).abs() < 0.001, "drift 0 is exact");
}

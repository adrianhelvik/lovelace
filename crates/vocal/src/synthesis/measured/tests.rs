use lovelace_voice::{Voice as Singer, HOP};

use super::render;
use crate::synthesis::{ipa, Length, Score, Segment, Syllable, Voice, SAMPLE_RATE};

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

fn sung(voice: &str, ipa: &str, midi: f32, seconds: f64) -> Vec<f32> {
    let score = Score {
        singing: true,
        segments: vec![Segment::from(Syllable {
            ipa: ipa.into(),
            length: Some(Length::Total(seconds)),
            pitch: vec![midi],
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
        let audio = sung(voice, "nɑ", midi, 3.0);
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


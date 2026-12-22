//! Controlled comparisons of a physical singer and a local speech model.
//!
//! cargo run --release -p lovelace-vocal --example voice_lab -- af_heart ./heart
//! cargo run --release -p lovelace-vocal --example voice_lab -- physical ./baseline
//! cargo run --release -p lovelace-vocal --example voice_lab -- --profile af_heart ./calibrated
//!
//! The index keeps the *realized* nucleus of each token. Fitting to the
//! middle of a written beat can otherwise optimize a stop or an offglide.
//!
//! For stationary physical calibration, use
//! `voice_lab --probe SHIFT_SEMITONES LENGTH_MM COUPLING`. Stdin is a
//! headerless stream of at most 1024 rows, each containing 21 little-endian
//! f32 values:
//!
//! 1. Integral zero-based index into VOWELS, then MIDI pitch.
//! 2. Natural log of the pressure ratio, adduction offset, tension offset,
//!    weight offset, natural log of the leakage ratio, and aspiration.
//! 3. Twelve logarithmic radius ratios, ordered from glottis to lips.
//! 4. Change in velum aperture in units of 100 mm².
//!
//! Aspiration and the velum input are floored at zero. The twelve radius
//! ratios become area ratios by exponentiating twice their log values.
//! The physical engine validates the resulting controls. Each row returns
//! the center 1728 samples of a 5544-sample trial as raw 24 kHz mono
//! little-endian f32 audio on stdout. The probe needs no voice pack.

use std::error::Error;
use std::fs::{self, File};
use std::io::{BufWriter, Write};
use std::path::Path;

use lovelace_vocal::synthesis::{inspect, render, Length, Score, Syllable, Voice, SAMPLE_RATE};
use lovelace_vocal::{synthesis::PhysicalVoice, Curve};

#[path = "voice_lab/probe.rs"]
mod probe;

type Result<T> = std::result::Result<T, Box<dyn Error>>;

const VOWELS: [&str; 21] = [
    "i", "ɪ", "e", "ɛ", "æ", "a", "ɑ", "ɒ", "ɔ", "o", "ʊ", "u", "ʌ", "ə", "ɜ", "ɚ", "eɪ", "aɪ",
    "oʊ", "aʊ", "ɔɪ",
];

struct Trial {
    split: &'static str,
    condition: &'static str,
    note: i32,
    score: Score,
    vowels: Vec<&'static str>,
}

impl Trial {
    fn new(split: &'static str, condition: &'static str, note: i32, voice: &Voice) -> Self {
        let mut voice = voice.clone();
        voice.consonant_lead = 0.0;
        voice.vibrato = 0.0;
        voice.drift = 0.0;
        voice.overshoot = 0.0;
        voice.preparation = 0.0;
        match condition {
            "airy" => voice.breath = Curve::constant(0.38),
            "curbing" | "edge" | "overdrive" => voice.mode = Some(condition.into()),
            _ => {}
        }
        Self {
            split,
            condition,
            note,
            score: Score {
                voice,
                ..Score::default()
            },
            vowels: Vec::new(),
        }
    }

    fn push(&mut self, vowel: &'static str, ipa: String, length: f64) {
        self.vowels.push(vowel);
        self.score.segments.push(
            Syllable {
                ipa,
                length: Some(Length::Total(length)),
                pitch: vec![self.note as f32],
                ..Syllable::default()
            }
            .into(),
        );
    }
}

/// Vary the consonant environment and token order independently of pitch.
/// Entire carrier/pitch combinations stay out of the calibration set.
fn trials(voice: &Voice) -> Vec<Trial> {
    let mut trials = Vec::new();
    for (split, notes, carriers) in [
        (
            "fit",
            &[45, 48, 51, 54, 57, 60, 63, 66, 69][..],
            [("b", ""), ("h", "d")],
        ),
        ("dev", &[50, 58, 65][..], [("l", ""), ("f", "m")]),
        (
            "test",
            &[42, 47, 56, 62, 68, 73][..],
            [("s", ""), ("k", "n")],
        ),
    ] {
        for (onset, coda) in carriers {
            for (condition, seconds) in [("short", 0.36), ("long", 1.04)] {
                for &note in notes {
                    for group in 0..3 {
                        let mut trial = Trial::new(split, condition, note, voice);
                        for i in 0..7 {
                            let j = (5 * (group * 7 + i) + note as usize) % VOWELS.len();
                            let vowel = VOWELS[j];
                            trial.push(vowel, format!("{onset}{vowel}{coda}"), seconds);
                        }
                        trials.push(trial);
                    }
                }
            }
        }
    }
    // Repeat the same vowels, pitch and context with a single change of
    // instruction. The reference here is Lovelace's interpretation of
    // these settings on Kokoro. It cannot label how a human sang a note.
    for (split, notes) in [
        ("fit", &[48, 54, 60, 66][..]),
        ("dev", &[58][..]),
        ("test", &[52, 64, 71][..]),
    ] {
        for &note in notes {
            for condition in ["neutral", "airy", "curbing", "overdrive", "edge"] {
                let mut trial = Trial::new(split, condition, note, voice);
                for vowel in ["i", "e", "ɛ", "æ", "ɑ", "ɔ", "u"] {
                    trial.push(vowel, format!("d{vowel}"), 1.14);
                }
                trials.push(trial);
            }
        }
    }
    trials
}

fn capture(voice: &Voice, folder: &Path) -> Result<()> {
    fs::create_dir(folder)?;
    let mut index = BufWriter::new(File::create_new(folder.join("tokens.tsv"))?);
    let mut wave = BufWriter::new(File::create_new(folder.join("mono.f32le"))?);
    writeln!(
        index,
        "take\trow\tsplit\tcondition\tnote\tvowel\tipa\tstart\tnucleus\tcoda\tend"
    )?;
    let mut offset = 0;
    for (take, trial) in trials(voice).iter().enumerate() {
        let plan = inspect(&trial.score).map_err(|e| format!("take {take} timing: {e}"))?;
        let samples = render(&trial.score).map_err(|e| format!("take {take} audio: {e}"))?;
        if samples.len() != plan.timing.samples || plan.timing.rows.len() != trial.vowels.len() {
            return Err(format!("inconsistent timing in take {take}").into());
        }
        for (row, (vowel, t)) in trial.vowels.iter().zip(&plan.timing.rows).enumerate() {
            let (Some(start), Some(end)) = (t.vowel, t.coda) else {
                return Err(format!("ambiguous vowel in take {take}, /{}/", t.ipa).into());
            };
            writeln!(
                index,
                "{take}\t{row}\t{}\t{}\t{}\t{vowel}\t{}\t{}\t{}\t{}\t{}",
                trial.split,
                trial.condition,
                trial.note,
                t.ipa,
                offset + t.start,
                offset + start,
                offset + end,
                offset + t.end
            )?;
        }
        for sample in &samples {
            wave.write_all(&sample.to_le_bytes())?;
        }
        offset += samples.len();
    }
    wave.flush()?;
    index.flush()?;
    eprintln!(
        "{} samples at {SAMPLE_RATE} Hz in {}",
        offset,
        folder.display()
    );
    Ok(())
}

/// Independent stationary trials. The microphone and camera in OPENGLOT
/// recorded different people at different pitches. Offer a dense grid
/// for pitch matching without fitting a person's anatomy to a recording.
fn aperture_trials(path: &Path) -> Result<()> {
    let mut output = BufWriter::new(File::create_new(path)?);
    writeln!(output, "condition\thz\tarea_mm2")?;
    for (condition, pressure, adduction, weight) in [
        ("normal", 950.0, 0.91, 0.0),
        ("breathy", 850.0, 0.68, -0.34),
    ] {
        for hz in (90..=530).step_by(10) {
            let mut instrument = PhysicalVoice::new(&Voice {
                model: "physical".into(),
                ..Voice::default()
            })?;
            let mut target = instrument.vowel('æ').unwrap();
            target.pressure_pa = pressure;
            target.pitch_hz = hz as f32;
            target.adduction = adduction;
            target.weight = weight;
            instrument.set_target(target, 0)?;
            instrument.render(&mut [0.0; 4800]);
            write!(output, "{condition}\t{hz}\t")?;
            for sample in 0..4800 {
                instrument.render(&mut [0.0]);
                if sample > 0 {
                    write!(output, " ")?;
                }
                write!(output, "{:.6}", instrument.probe().glottal_area_mm2)?;
            }
            writeln!(output)?;
        }
    }
    output.flush()?;
    Ok(())
}

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|mode| mode == "--probe") {
        let [_, shift, length, coupling] = args.as_slice() else {
            return Err("usage: voice_lab --probe SHIFT_SEMITONES LENGTH_MM COUPLING".into());
        };
        return probe::run(shift, length, coupling);
    }
    if let [flag, name, directory] = args.as_slice() {
        if flag == "--profile" {
            let voice = Voice {
                model: "physical".into(),
                profile: Some(name.parse()?),
                ..Voice::default()
            };
            return capture(&voice, Path::new(directory));
        }
    }
    let [model, directory] = args.as_slice() else {
        return Err("usage: voice_lab MODEL NEW_DIRECTORY | --profile NAME NEW_DIRECTORY | --folds NEW.tsv | --probe SHIFT_SEMITONES LENGTH_MM COUPLING".into());
    };
    if model == "--folds" {
        return aperture_trials(Path::new(directory));
    }
    capture(
        &Voice {
            model: model.clone(),
            ..Voice::default()
        },
        Path::new(directory),
    )
}

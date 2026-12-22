//! Stationary vowels for calibrating the pressure-driven instrument.

use std::io::{self, BufWriter, Read, Write};

use lovelace_vocal::synthesis::{
    render_motion, Larynx, Length, PhysicalFrame, Score, Syllable, Voice, PHYSICAL_STEP,
    SAMPLE_RATE,
};

use super::{Result, VOWELS};

const MAX_TRIALS: usize = 1024;
const COLUMNS: usize = 21;
const ROW_BYTES: usize = COLUMNS * size_of::<f32>();
const TRIAL_SAMPLES: usize = 5544;
const OUTPUT_SAMPLES: usize = 1728;
const EDGE: usize = (TRIAL_SAMPLES - OUTPUT_SAMPLES) / 2;

fn parameter(value: &str, name: &str, low: f32, high: f32) -> Result<f32> {
    let number: f32 = value
        .parse()
        .map_err(|_| format!("invalid {name} {value:?}"))?;
    if !(low..=high).contains(&number) {
        return Err(format!("{name} must be between {low} and {high}, got {number}").into());
    }
    Ok(number)
}

fn voice(shift: f32, length: f32, coupling: f32) -> Voice {
    Voice {
        model: "physical".into(),
        formant: shift,
        larynx: Some(Larynx {
            length,
            coupling,
            ..Larynx::default()
        }),
        drift: 0.0,
        vibrato: 0.0,
        overshoot: 0.0,
        preparation: 0.0,
        ..Voice::default()
    }
}

struct Trial {
    vowel: &'static str,
    note: f32,
    controls: PhysicalFrame,
}

impl Trial {
    fn decode(row: [f32; COLUMNS]) -> Result<Self> {
        if let Some(column) = row.iter().position(|value| !value.is_finite()) {
            return Err(format!("column {} must be finite", column + 1).into());
        }
        let index = row[0];
        if index < 0.0 || index.fract() != 0.0 || index >= VOWELS.len() as f32 {
            return Err(format!(
                "expected a vowel index from 0 to {}, got {index}",
                VOWELS.len() - 1
            )
            .into());
        }
        let note = row[1];
        if !(24.0..=96.0).contains(&note) {
            return Err(format!("MIDI pitch must be between 24 and 96, got {note}").into());
        }

        Ok(Self {
            vowel: VOWELS[index as usize],
            note,
            // Keep the conversions on the same f32 path as the fit.
            // The renderer checks the transformed controls against its limits.
            controls: PhysicalFrame {
                pitch_hz: 440.0 * ((note - 69.0) / 12.0).exp2(),
                pressure_ratio: row[2].exp(),
                adduction: row[3],
                tension: row[4],
                weight: row[5],
                leakage_ratio: row[6].exp(),
                aspiration: row[7].max(0.0),
                area_ratios: std::array::from_fn(|i| (2.0 * row[8 + i]).exp()),
                velum_delta_mm2: 100.0 * row[20].max(0.0),
                ..PhysicalFrame::default()
            },
        })
    }

    fn render(&self, voice: &Voice) -> Result<Vec<f32>> {
        let score = Score {
            voice: voice.clone(),
            segments: vec![Syllable {
                ipa: self.vowel.into(),
                pitch: vec![self.note],
                length: Some(Length::Total(TRIAL_SAMPLES as f64 / f64::from(SAMPLE_RATE))),
                ..Syllable::default()
            }
            .into()],
            ..Score::default()
        };
        let frames = [self.controls; TRIAL_SAMPLES.div_ceil(PHYSICAL_STEP) + 1];
        Ok(render_motion(&score, &[TRIAL_SAMPLES], &frames)?)
    }
}

fn read_trials(input: impl Read) -> Result<Vec<Trial>> {
    let max_bytes = MAX_TRIALS * ROW_BYTES;
    let mut bytes = Vec::new();
    input.take(max_bytes as u64 + 1).read_to_end(&mut bytes)?;
    if bytes.len() > max_bytes {
        return Err(format!("probe takes at most {MAX_TRIALS} trials per invocation").into());
    }
    let (rows, partial) = bytes.as_chunks::<ROW_BYTES>();
    if !partial.is_empty() {
        return Err(format!("incomplete probe row: each row requires {ROW_BYTES} bytes").into());
    }

    rows.iter()
        .enumerate()
        .map(|(i, bytes)| {
            let row = std::array::from_fn(|column| {
                let start = column * size_of::<f32>();
                f32::from_le_bytes(bytes[start..start + size_of::<f32>()].try_into().unwrap())
            });
            Trial::decode(row).map_err(|error| format!("probe row {}: {error}", i + 1).into())
        })
        .collect()
}

fn render_trials(trials: &[Trial], voice: &Voice) -> Result<Vec<f32>> {
    let mut output = Vec::with_capacity(trials.len() * OUTPUT_SAMPLES);
    for (i, trial) in trials.iter().enumerate() {
        let samples = trial
            .render(voice)
            .map_err(|error| format!("probe row {}: {error}", i + 1))?;
        let central = samples
            .get(EDGE..EDGE + OUTPUT_SAMPLES)
            .ok_or("physical render ended before the probe window")?;
        output.extend_from_slice(central);
    }
    Ok(output)
}

pub(super) fn run(shift: &str, length: &str, coupling: &str) -> Result<()> {
    let shift = parameter(shift, "formant shift in semitones", -12.0, 12.0)?;
    let length = parameter(length, "fold length in mm", 9.0, 22.0)?;
    let coupling = parameter(coupling, "acoustic coupling", 0.0, 1.0)?;
    let trials = read_trials(io::stdin().lock())?;
    let audio = render_trials(&trials, &voice(shift, length, coupling))?;

    let mut output = BufWriter::new(io::stdout().lock());
    for sample in audio {
        output.write_all(&sample.to_le_bytes())?;
    }
    output.flush()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(vowel: f32, note: f32) -> [f32; COLUMNS] {
        let mut row = [0.0; COLUMNS];
        row[0] = vowel;
        row[1] = note;
        row
    }

    fn bytes(row: [f32; COLUMNS]) -> Vec<u8> {
        row.into_iter().flat_map(f32::to_le_bytes).collect()
    }

    #[test]
    fn the_binary_columns_preserve_the_fit_conversions() {
        let mut input = row(18.0, 69.0);
        input[2] = 0.2;
        input[3] = -0.1;
        input[4] = 0.5;
        input[5] = 0.4;
        input[6] = 1.3;
        input[7] = -0.1;
        input[8] = -0.2;
        input[19] = 0.3;
        input[20] = 0.07;
        let raw = bytes(input);
        let trials = read_trials(raw.as_slice()).unwrap();
        let trial = &trials[0];
        assert_eq!(trial.vowel, "oʊ");
        assert_eq!(trial.note, 69.0);
        let controls = trial.controls;
        assert_eq!(controls.pitch_hz, 440.0);
        assert_eq!(controls.pressure_ratio, 0.2f32.exp());
        assert_eq!(controls.adduction, -0.1);
        assert_eq!(controls.tension, 0.5);
        assert_eq!(controls.weight, 0.4);
        assert_eq!(controls.leakage_ratio, 1.3f32.exp());
        assert_eq!(controls.aspiration, 0.0);
        assert_eq!(controls.area_ratios[0], (-0.4f32).exp());
        assert_eq!(controls.area_ratios[11], 0.6f32.exp());
        assert_eq!(controls.velum_delta_mm2, 7.0);
    }

    #[test]
    fn malformed_and_out_of_range_trials_are_rejected() {
        assert!(read_trials(&[0u8; ROW_BYTES - 1][..]).is_err());
        assert!(read_trials(&vec![0u8; MAX_TRIALS * ROW_BYTES + 1][..]).is_err());
        for (vowel, note) in [(21.0, 57.0), (0.5, 57.0), (0.0, f32::NAN), (0.0, 130.0)] {
            assert!(read_trials(bytes(row(vowel, note)).as_slice()).is_err());
        }
        assert!(parameter("NaN", "shift", -12.0, 12.0).is_err());
        let mut invalid = row(4.0, 57.0);
        invalid[2] = 10.0; // The decoded pressure ratio exceeds the instrument's range.
        let trials = read_trials(bytes(invalid).as_slice()).unwrap();
        assert!(render_trials(&trials, &voice(0.0, 14.0, 0.13)).is_err());
    }

    #[test]
    fn the_probe_returns_only_the_center_of_each_trial() {
        let trials = [
            Trial::decode(row(0.0, 55.0)).unwrap(),
            Trial::decode(row(4.0, 61.0)).unwrap(),
        ];
        let voice = voice(0.3, 13.5, 0.13);
        let audio = render_trials(&trials, &voice).unwrap();
        assert_eq!(audio.len(), trials.len() * OUTPUT_SAMPLES);
        for (trial, recorded) in trials.iter().zip(audio.chunks_exact(OUTPUT_SAMPLES)) {
            let full = trial.render(&voice).unwrap();
            assert_eq!(full.len(), TRIAL_SAMPLES);
            assert_eq!(recorded, &full[EDGE..EDGE + OUTPUT_SAMPLES]);
            assert!(recorded.iter().any(|sample| sample.abs() > 0.001));
        }
    }
}

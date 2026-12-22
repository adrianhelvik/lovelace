//! Compare open-loop and airflow-assisted control of a high vowel change.
//!
//! `voice_onset [raw|prepared|feedback] [front|back|easy]` writes 0.8 seconds
//! of mono little-endian f32 audio at 24 kHz. The default is `raw front`.
//! `voice_onset feedback front | ffplay -f f32le -ar 24000 -ch_layout mono -`
//!
//! These are explicit controls for a simulated instrument. The feedback
//! measures flow across its folds, which is separate from microphone level.

use std::error::Error;
use std::io::{self, BufWriter, Write};
use std::process::ExitCode;

use lovelace_vocal::synthesis::{
    PhysicalControls, PhysicalProbe, PhysicalProfile, PhysicalVoice, Voice, SAMPLE_RATE,
};

const USAGE: &str = "usage: voice_onset [raw|prepared|feedback] [front|back|easy]";
const SAMPLES_PER_MS: usize = SAMPLE_RATE as usize / 1000;
const PROBE_HOP: usize = 4;
const PREPARED_ADDUCTION: f32 = 0.84;
const REQUESTED_ADDUCTION: f32 = 0.68;
const MAX_FEEDBACK_ADDUCTION: f32 = 0.90;
const FLOW_REFERENCE_CM3_S: f32 = 95.0;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Raw,
    Prepared,
    Feedback,
}

#[derive(Clone, Copy)]
struct Transition {
    from: char,
    to: char,
    pitch_hz: f32,
}

const FRONT: Transition = Transition {
    from: 'ə',
    to: 'i',
    pitch_hz: 650.0,
};
const BACK: Transition = Transition {
    from: 'ɑ',
    to: 'u',
    pitch_hz: 785.0,
};
const EASY: Transition = Transition {
    pitch_hz: 220.0,
    ..FRONT
};

#[derive(Default)]
struct AirflowFeedback {
    flow_range_cm3_s: Option<(f32, f32)>,
    correction: f32,
    applied: f32,
}

impl AirflowFeedback {
    fn observe(&mut self, flow_m3_s: f32) {
        let flow = flow_m3_s * 1e6;
        self.flow_range_cm3_s = Some(match self.flow_range_cm3_s {
            Some((low, high)) => (low.min(flow), high.max(flow)),
            None => (flow, flow),
        });
    }

    fn adduction(&mut self, desired: f32, time_ms: usize, window_ms: usize) -> f32 {
        if time_ms != 0 && time_ms.is_multiple_of(window_ms) {
            if let Some((low, high)) = self.flow_range_cm3_s.take() {
                // Accumulate contact for weak flow swings, then let it relax more
                // slowly above a 15% dead band. These empirical rates are per ms.
                let margin = (high - low) / FLOW_REFERENCE_CM3_S;
                let change = 0.002 * ease(1.0 - margin) - 0.00024 * ease(margin - 1.15);
                if time_ms > 70 {
                    self.correction = (self.correction + window_ms as f32 * change)
                        .clamp(0.0, (MAX_FEEDBACK_ADDUCTION - desired).max(0.0));
                }
            }
        }
        self.applied = blend(self.applied, self.correction, 0.16);
        desired + self.applied
    }
}

fn ease(value: f32) -> f32 {
    let value = value.clamp(0.0, 1.0);
    value * value * (3.0 - 2.0 * value)
}

fn blend(from: f32, to: f32, fraction: f32) -> f32 {
    from + (to - from) * fraction
}

fn perform(
    mode: Mode,
    change: Transition,
    mut output: impl FnMut([f32; PROBE_HOP], PhysicalProbe, f32) -> io::Result<()>,
) -> Result<(), Box<dyn Error>> {
    let mut voice = PhysicalVoice::new(&Voice {
        model: "physical".into(),
        profile: Some(PhysicalProfile::Heart),
        ..Voice::default()
    })?;
    let vowel = |ipa| {
        voice
            .vowel_at(ipa, change.pitch_hz)
            .ok_or_else(|| format!("no physical target for /{ipa}/ at {} Hz", change.pitch_hz))
    };
    let from = vowel(change.from)?;
    let to = vowel(change.to)?;
    let mut feedback = AirflowFeedback::default();
    // Observe approximately two requested periods, with at least 5 ms of flow.
    let window_ms = (1900.0 / change.pitch_hz).ceil().max(5.0) as usize;

    for time_ms in 0..=800 {
        let time = time_ms as f32;
        let glide = ((time - 300.0) / 200.0).clamp(0.0, 1.0);
        let area = |a: f32, b: f32| blend(a.sqrt(), b.sqrt(), glide).powi(2);
        let pressure = (time / 42.0).min((760.0 - time) / 60.0).clamp(0.0, 1.0);
        let mut adduction = REQUESTED_ADDUCTION;
        if mode == Mode::Feedback {
            adduction = feedback.adduction(adduction, time_ms, window_ms);
        }
        if mode != Mode::Raw {
            // Prepare contact through the attack and release it over 45 ms.
            let preparation = 1.0 - ((time - 72.0) / 45.0).clamp(0.0, 1.0);
            adduction = blend(adduction, adduction.max(PREPARED_ADDUCTION), preparation);
        }

        let target = PhysicalControls {
            pressure_pa: 650.0 * pressure,
            adduction,
            oral_areas_mm2: std::array::from_fn(|i| {
                area(from.oral_areas_mm2[i], to.oral_areas_mm2[i])
            }),
            velum_area_mm2: area(from.velum_area_mm2, to.velum_area_mm2),
            spread: 0.62,
            aspiration: 0.075,
            leakage: 0.003,
            ..from
        };
        if time_ms == 0 {
            voice.set_target(target, 0)?;
            continue;
        }
        voice.set_target(target, SAMPLES_PER_MS as u32)?;
        for _ in 0..SAMPLES_PER_MS / PROBE_HOP {
            let mut audio = [0.0; PROBE_HOP];
            voice.render(&mut audio);
            let probe = voice.probe();
            if mode == Mode::Feedback {
                feedback.observe(probe.glottal_flow_m3_s);
            }
            output(audio, probe, adduction)?;
        }
    }
    Ok(())
}

fn run() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args().skip(1);
    let mode = args.next();
    let demo = args.next();
    if args.next().is_some() {
        return Err(USAGE.into());
    }
    if matches!(mode.as_deref(), Some("-h" | "--help")) && demo.is_none() {
        println!("{USAGE}");
        println!("Output is mono 24 kHz little-endian f32 audio, with no header.");
        println!("front is /ə/ to /i/ at 650 Hz. back is /ɑ/ to /u/ at 785 Hz.");
        println!("easy is /ə/ to /i/ at 220 Hz. Defaults are raw and front.");
        return Ok(());
    }
    let mode = mode.as_deref().unwrap_or("raw");
    let demo = demo.as_deref().unwrap_or("front");
    let mode = match mode {
        "raw" => Mode::Raw,
        "prepared" => Mode::Prepared,
        "feedback" => Mode::Feedback,
        _ => return Err(format!("unknown mode {mode:?}\n{USAGE}").into()),
    };
    let transition = match demo {
        "front" => FRONT,
        "back" => BACK,
        "easy" => EASY,
        _ => return Err(format!("unknown transition {demo:?}\n{USAGE}").into()),
    };
    let mut audio = BufWriter::new(io::stdout().lock());
    perform(mode, transition, |samples, _, _| {
        for sample in samples {
            audio.write_all(&sample.to_le_bytes())?;
        }
        Ok(())
    })?;
    audio.flush()?;
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::TAU;

    const PROBE_RATE: usize = SAMPLE_RATE as usize / PROBE_HOP;

    // Measure the flow component at the requested pitch over a Hann window.
    fn flow_at_pitch(flow: &[f32], start_ms: usize, pitch_hz: f32) -> f32 {
        let first = start_ms * PROBE_RATE / 1000;
        let window = &flow[first..first + 32 * PROBE_RATE / 1000];
        let mean = window.iter().sum::<f32>() / window.len() as f32;
        let (mut sine, mut cosine, mut weight) = (0.0, 0.0, 0.0);
        for (i, &value) in window.iter().enumerate() {
            let taper = 0.5 - 0.5 * (TAU * i as f32 / (window.len() - 1) as f32).cos();
            let phase = TAU * pitch_hz * i as f32 / PROBE_RATE as f32;
            let value = taper * (value - mean);
            sine += value * phase.sin();
            cosine += value * phase.cos();
            weight += taper;
        }
        2.0 * sine.hypot(cosine) / weight
    }

    #[test]
    fn feedback_sustains_oscillation_into_the_high_vowel() {
        let flow = |mode| {
            let mut readings = Vec::new();
            perform(mode, FRONT, |_, probe, _| {
                readings.push(probe.glottal_flow_m3_s * 1e6);
                Ok(())
            })
            .unwrap();
            readings
        };
        let raw = flow(Mode::Raw);
        let prepared = flow(Mode::Prepared);
        let feedback = flow(Mode::Feedback);
        assert!(flow_at_pitch(&raw, 180, FRONT.pitch_hz) < 5.0);
        assert!(flow_at_pitch(&prepared, 180, FRONT.pitch_hz) > 5.0);
        for start_ms in [550, 590, 630] {
            assert!(flow_at_pitch(&prepared, start_ms, FRONT.pitch_hz) < 5.0);
            assert!(flow_at_pitch(&feedback, start_ms, FRONT.pitch_hz) > 30.0);
        }
    }

    #[test]
    fn feedback_leaves_the_easy_note_body_at_the_prepared_contact() {
        let note_body = |mode| {
            let mut samples = Vec::new();
            perform(mode, EASY, |audio, _, adduction| {
                if samples.len() < 700 * SAMPLES_PER_MS {
                    if samples.len() >= 117 * SAMPLES_PER_MS {
                        assert_eq!(adduction, REQUESTED_ADDUCTION);
                    }
                    samples.extend(audio);
                }
                Ok(())
            })
            .unwrap();
            samples
        };
        assert_eq!(note_body(Mode::Prepared), note_body(Mode::Feedback));
    }
}

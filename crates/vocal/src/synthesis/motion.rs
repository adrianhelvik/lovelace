//! Replay the motion of a pressure-driven instrument at 200 control frames
//! per second. Timing and gestures are independent of the reference waveform.

use std::num::NonZeroU32;

use super::{inhale, ipa, tract, validate, Plan, Score, SAMPLE_RATE};

/// Spacing of physical control targets in 24 kHz output samples.
pub const PHYSICAL_STEP: usize = SAMPLE_RATE as usize / 200;

/// One set of directions around a score's pronunciation. Pitch is absolute.
/// Offsets are added to the score's gesture, then the resulting physical
/// controls are limited to the instrument's operating range. Ratios of one
/// and offsets of zero leave the corresponding controls alone.
///
/// No excitation, spectral coefficients or audio samples are stored here.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PhysicalFrame {
    /// Requested pitch in Hz, 32 to 2100.
    pub pitch_hz: f32,
    /// Level of the whole gesture in dB, −48 to 24.
    pub gain_db: f32,
    /// Factor on the driving pressure, 0.3 to 2.
    pub pressure_ratio: f32,
    /// Offset to fold closure, −1 to 1.
    pub adduction: f32,
    /// Offset to fold tension, −2 to 2.
    pub tension: f32,
    /// Offset to fold weight, −2 to 2.
    pub weight: f32,
    /// Relative intensity of turbulent leakage, 0 to 72.
    pub leakage_ratio: f32,
    /// Additional aspiration, 0 to 1.
    pub aspiration: f32,
    /// Cross-sectional area ratios from glottis to lips, 0.08 to 8.
    /// Consonant contacts are imposed after these movements.
    pub area_ratios: [f32; 12],
    /// Change in the area open to the nose, in mm², −200 to 200.
    pub velum_delta_mm2: f32,
    /// Relative level of the glottal path in dB, −34 to 18.
    pub voice_db: f32,
    /// Relative level of oral jets in dB, −30 to 24.
    pub jet_db: f32,
    /// Offset to posterior fold opening, −1 to 1.
    pub spread: f32,
}

impl Default for PhysicalFrame {
    fn default() -> Self {
        Self {
            pitch_hz: 220.0,
            gain_db: 0.0,
            pressure_ratio: 1.0,
            adduction: 0.0,
            tension: 0.0,
            weight: 0.0,
            leakage_ratio: 1.0,
            aspiration: 0.0,
            area_ratios: [1.0; 12],
            velum_delta_mm2: 0.0,
            voice_db: 0.0,
            jet_db: 0.0,
            spread: 0.0,
        }
    }
}

impl PhysicalFrame {
    fn check(&self) -> Result<(), String> {
        for (key, value, low, high) in [
            ("pitch_hz", self.pitch_hz, 32.0, 2100.0),
            ("gain_db", self.gain_db, -48.0, 24.0),
            ("pressure_ratio", self.pressure_ratio, 0.3, 2.0),
            ("adduction", self.adduction, -1.0, 1.0),
            ("tension", self.tension, -2.0, 2.0),
            ("weight", self.weight, -2.0, 2.0),
            ("leakage_ratio", self.leakage_ratio, 0.0, 72.0),
            ("aspiration", self.aspiration, 0.0, 1.0),
            ("velum_delta_mm2", self.velum_delta_mm2, -200.0, 200.0),
            ("voice_db", self.voice_db, -34.0, 18.0),
            ("jet_db", self.jet_db, -30.0, 24.0),
            ("spread", self.spread, -1.0, 1.0),
        ] {
            validate::amount(key, value, low, high)?;
        }
        for ratio in self.area_ratios {
            validate::amount("area ratio", ratio, 0.08, 8.0)?;
        }
        Ok(())
    }

    pub(super) fn at(frames: &[Self], sample: usize) -> Self {
        let index = sample / PHYSICAL_STEP;
        let (a, b) = (&frames[index], &frames[index + 1]);
        let t = (sample % PHYSICAL_STEP) as f32 / PHYSICAL_STEP as f32;
        let mix = |x: f32, y: f32| x + (y - x) * t;
        Self {
            pitch_hz: mix(a.pitch_hz, b.pitch_hz),
            gain_db: mix(a.gain_db, b.gain_db),
            pressure_ratio: mix(a.pressure_ratio, b.pressure_ratio),
            adduction: mix(a.adduction, b.adduction),
            tension: mix(a.tension, b.tension),
            weight: mix(a.weight, b.weight),
            leakage_ratio: mix(a.leakage_ratio, b.leakage_ratio),
            aspiration: mix(a.aspiration, b.aspiration),
            area_ratios: std::array::from_fn(|i| mix(a.area_ratios[i], b.area_ratios[i])),
            velum_delta_mm2: mix(a.velum_delta_mm2, b.velum_delta_mm2),
            voice_db: mix(a.voice_db, b.voice_db),
            jet_db: mix(a.jet_db, b.jet_db),
            spread: mix(a.spread, b.spread),
        }
    }
}

/// Durations of the score's consecutive articulations in output samples.
/// Includes rests, short pauses and separate releases of aspirated stops.
/// Inspecting a pack voice requires the pack. Replaying the resulting
/// durations on a physical score does not.
pub fn articulation_samples(score: &Score) -> Result<Vec<usize>, String> {
    let plan = super::plan(score)?;
    Ok(plan
        .spans
        .iter()
        .map(|span| span.end - span.start)
        .collect())
}

/// The reference clock and the part of the melody that can disambiguate a
/// measured period. This contains no recording or oscillator phase.
#[derive(Debug, Clone, PartialEq)]
pub struct ArticulationGuide {
    /// Same internal gesture lengths as [`articulation_samples`].
    pub durations: Vec<usize>,
    /// One frequency per [`PHYSICAL_STEP`], including the final endpoint.
    /// Zero leaves the recording in charge of speech, transitions and rests.
    pub melody_hz: Vec<f32>,
}

/// Inspect timing and sung pitch in one pass over a score.
pub fn articulation_guide(score: &Score) -> Result<ArticulationGuide, String> {
    let plan = super::plan(score)?;
    let durations = plan.spans.iter().map(|s| s.end - s.start).collect();
    let melody_hz = (0..=plan.samples.div_ceil(PHYSICAL_STEP))
        .map(|i| {
            let controls = plan.controls((i * PHYSICAL_STEP).min(plan.samples - 1));
            if controls.song >= 0.75 {
                controls.hz
            } else {
                0.0
            }
        })
        .collect();
    Ok(ArticulationGuide {
        durations,
        melody_hz,
    })
}

/// Render settings for a captured physical performance.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MotionRenderOptions {
    /// Use a repeatable seed instead of the instrument's default.
    pub seed: Option<NonZeroU32>,
    /// Scale the automatic slow, fast, jaw and tongue drives from 0 to 1.
    /// Turbulence and glottal flutter use their ordinary seeded excitation.
    pub motor_noise: f32,
}

impl Default for MotionRenderOptions {
    fn default() -> Self {
        Self {
            seed: None,
            motor_noise: 1.0,
        }
    }
}

/// Play a captured set of movements through the physical instrument.
/// Pass the same IPA score used for [`articulation_samples`], with its voice
/// set to `physical`. Each articulation retains its internal order of events
/// on the supplied clock. Frame zero is at the first sample. Provide
/// `samples.div_ceil(PHYSICAL_STEP) + 1` targets, including the final endpoint.
pub fn render_motion(
    score: &Score,
    durations: &[usize],
    frames: &[PhysicalFrame],
) -> Result<Vec<f32>, String> {
    render_motion_with_options(score, durations, frames, MotionRenderOptions::default())
}

/// Play the same motion as [`render_motion`] with an explicit noise seed.
///
/// The seed controls turbulence and the small stochastic variations in the
/// physical instrument. A fixed nonzero seed gives repeatable output.
pub fn render_motion_with_seed(
    score: &Score,
    durations: &[usize],
    frames: &[PhysicalFrame],
    seed: u32,
) -> Result<Vec<f32>, String> {
    let seed = NonZeroU32::new(seed).ok_or("motion noise seed must be nonzero")?;
    render_motion_with_options(
        score,
        durations,
        frames,
        MotionRenderOptions {
            seed: Some(seed),
            ..MotionRenderOptions::default()
        },
    )
}

/// Play the same motion as [`render_motion`] with explicit render settings.
pub fn render_motion_with_options(
    score: &Score,
    durations: &[usize],
    frames: &[PhysicalFrame],
    options: MotionRenderOptions,
) -> Result<Vec<f32>, String> {
    validate::amount("motor noise", options.motor_noise, 0.0, 1.0)?;
    if score.voice.model != "physical" {
        return Err("motion playback requires the \"physical\" model".into());
    }
    validate::score(score)?;
    let phones = ipa::parse(score)?;
    let mut plan = Plan::new(score, &phones, None)?;
    plan.retime(durations)?;
    let count = plan.samples.div_ceil(PHYSICAL_STEP) + 1;
    if frames.len() != count {
        return Err(format!("motion needs {count} frames, got {}", frames.len()));
    }
    for (i, frame) in frames.iter().enumerate() {
        frame
            .check()
            .map_err(|error| format!("frame {i} {error}"))?;
    }
    let mut audio = tract::render_motion(&plan, &score.voice, frames, options);
    inhale::render(score, &phones, &plan, &mut audio);
    super::finish(audio)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::synthesis::{Length, Segment, Syllable, Voice};

    fn line() -> Score {
        let syllable = |ipa: &str| {
            Syllable {
                ipa: ipa.into(),
                length: Some(Length::Total(0.3)),
                pitch: vec![57.0],
                ..Syllable::default()
            }
            .into()
        };
        Score {
            voice: Voice {
                model: "physical".into(),
                ..Voice::default()
            },
            segments: vec![syllable("tʰi"), Segment::Rest(0.1), syllable("ɑ")],
            ..Score::default()
        }
    }

    fn targets(samples: usize) -> Vec<PhysicalFrame> {
        vec![PhysicalFrame::default(); samples.div_ceil(PHYSICAL_STEP) + 1]
    }

    #[test]
    fn the_pitch_guide_distinguishes_singing_from_speech_and_rests() {
        let mut score = line();
        let Segment::Syllable(spoken) = &mut score.segments[2] else {
            unreachable!()
        };
        spoken.pitch.clear();
        let guide = articulation_guide(&score).unwrap();
        assert_eq!(guide.durations, articulation_samples(&score).unwrap());
        assert_eq!(guide.melody_hz.len(), targets(16800).len());
        assert!((guide.melody_hz[32] - 220.0).abs() < 10.0);
        assert_eq!(guide.melody_hz[70], 0.0);
        assert_eq!(guide.melody_hz[105], 0.0);
    }

    #[test]
    fn the_clock_keeps_releases_and_rests_separate() {
        let score = line();
        let mut timing = articulation_samples(&score).unwrap();
        assert_eq!(timing.len(), 5);
        assert_eq!(timing.iter().sum::<usize>(), 16800);
        let rest = timing[..3].iter().sum::<usize>();
        timing[3] = 1793;
        timing[4] += 223;
        let length = timing.iter().sum();
        let mut frames = targets(length);
        let split = rest + timing[3];
        let first = render_motion(&score, &timing, &frames).unwrap();
        assert_eq!(first.len(), length);
        assert!(first[rest..split].iter().all(|&x| x == 0.0));

        for frame in &mut frames[split / PHYSICAL_STEP..] {
            frame.pitch_hz = 330.0;
            frame.area_ratios[9] = 0.6;
            frame.velum_delta_mm2 = 8.0;
        }
        let second = render_motion(&score, &timing, &frames).unwrap();
        assert_eq!(&first[..split], &second[..split]);
        assert_ne!(&first[split..], &second[split..]);
        assert_eq!(second, render_motion(&score, &timing, &frames).unwrap());
    }

    #[test]
    fn an_explicit_noise_seed_repeats_the_take_and_leaves_timing_intact() {
        let score = line();
        let timing = articulation_samples(&score).unwrap();
        let frames = targets(timing.iter().sum());
        let play = |seed| render_motion_with_seed(&score, &timing, &frames, seed).unwrap();
        let default = render_motion(&score, &timing, &frames).unwrap();
        assert_eq!(default, play(0xe7d5_38bb));

        let alternate = play(u32::MAX);
        assert_eq!(alternate, play(u32::MAX));
        assert_ne!(alternate, default);
        assert_ne!(alternate, play(1));
        assert_eq!(alternate.len(), default.len());
        let rest = timing[..3].iter().sum::<usize>();
        assert!(alternate[rest..rest + timing[3]]
            .iter()
            .all(|&sample| sample == 0.0));
        assert_eq!(
            render_motion_with_seed(&score, &timing, &frames, 0).unwrap_err(),
            "motion noise seed must be nonzero",
        );
    }

    #[test]
    fn motor_noise_is_opt_in_and_composes_with_the_seed() {
        let score = line();
        let timing = articulation_samples(&score).unwrap();
        let frames = targets(timing.iter().sum());
        let render = |motor_noise, seed| {
            render_motion_with_options(
                &score,
                &timing,
                &frames,
                MotionRenderOptions { seed, motor_noise },
            )
        };
        let seed = NonZeroU32::new(37);
        let default = render_motion(&score, &timing, &frames).unwrap();
        assert_eq!(render(1.0, None).unwrap(), default);
        assert_eq!(
            render(1.0, seed).unwrap(),
            render_motion_with_seed(&score, &timing, &frames, 37).unwrap(),
        );
        let quiet = render(0.0, seed).unwrap();
        assert_eq!(quiet, render(0.0, seed).unwrap());
        assert_ne!(quiet, render(1.0, seed).unwrap());
        assert_ne!(quiet, render(0.0, NonZeroU32::new(83)).unwrap());
        assert_eq!(quiet.len(), default.len());
        for invalid in [f32::NAN, f32::INFINITY, -0.1, 1.1] {
            assert!(render(invalid, None).unwrap_err().contains("motor noise"));
        }
    }

    #[test]
    fn control_frames_interpolate_without_retriggering_the_voice() {
        let mut frames = targets(PHYSICAL_STEP * 2);
        frames[1].pressure_ratio = 0.5;
        frames[1].pitch_hz = 330.0;
        frames[1].area_ratios[4] = 3.0;
        let middle = PhysicalFrame::at(&frames, PHYSICAL_STEP / 2);
        assert_eq!(middle.pressure_ratio, 0.75);
        assert_eq!(middle.pitch_hz, 275.0);
        assert_eq!(middle.area_ratios[4], 2.0);
        assert_eq!(PhysicalFrame::at(&frames, PHYSICAL_STEP), frames[1]);
    }

    #[test]
    fn a_bad_clock_or_corrupt_endpoint_cannot_drive_the_solver() {
        let mut score = line();
        let timing = articulation_samples(&score).unwrap();
        let mut frames = targets(timing.iter().sum());
        let rejected = |durations: &[usize], frames: &[PhysicalFrame]| {
            render_motion(&score, durations, frames).unwrap_err()
        };
        assert!(rejected(&timing[1..], &frames).contains("durations"));
        assert!(rejected(&[1, 2, 3, 4, usize::MAX], &frames).contains("duration"));
        assert!(rejected(&[0, 2, 3, 4, 5], &frames).contains("duration"));
        assert!(rejected(&timing, &frames[1..]).contains("frames"));
        frames.last_mut().unwrap().area_ratios[11] = f32::NAN;
        assert!(rejected(&timing, &frames).contains("area ratio"));
        frames[0].gain_db = 100.0;
        assert!(rejected(&timing, &frames).contains("gain_db"));

        score.voice.model = "af_heart".into();
        assert!(render_motion(&score, &timing, &frames)
            .unwrap_err()
            .contains("physical"));
    }
}

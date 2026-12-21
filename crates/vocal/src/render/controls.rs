//! The per-frame values the render follows, cleaned up and readable at any
//! sample.
//!
//! The analysis and the plan come from other modules and may be imperfect:
//! arrays of the wrong length, values that are not finite, a pitch track with
//! single dropped frames inside a note. This module turns them into one
//! consistent set of curves, so the rest of the render never has to check.

use crate::{frame_count, Analysis, Plan, HOP_SECONDS, MAX_F0_HZ, MIN_F0_HZ};

/// Unvoiced gaps of up to this many frames inside a note are treated as
/// dropouts of the pitch tracker and filled in. A real consonant is longer.
const MAX_DROPOUT_FRAMES: usize = 3;

/// Voiced stretches shorter than this many frames are too short to hold a
/// note and pass through unchanged.
const MIN_VOICED_FRAMES: usize = 3;

/// Limits of the pitch and formant scale factors, two octaves each way.
const MIN_SCALE: f32 = 0.25;
const MAX_SCALE: f32 = 4.0;

/// Seconds the voiced weight takes to rise at the start of a voiced stretch
/// and to fall at its end.
const VOICED_FADE_SECONDS: f64 = 0.008;

/// A stretch of voiced frames, in samples. `end` is exclusive.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct VoicedRun {
    pub start: usize,
    pub end: usize,
}

/// The cleaned per-frame values. Every array has one entry per frame.
pub(super) struct Controls {
    samples_per_frame: f64,
    /// Pitch the voice was sung at, in Hz. `0.0` where unvoiced.
    source_f0: Vec<f32>,
    /// Target pitch divided by sung pitch. `1.0` where unvoiced.
    pitch_ratio: Vec<f32>,
    /// Formant scale. `1.0` leaves the formants.
    formant: Vec<f32>,
    /// Breath, `0.0` to `1.0`.
    breath: Vec<f32>,
    /// Tension, `-1.0` to `1.0`.
    tension: Vec<f32>,
    /// The voiced stretches, in time order.
    pub runs: Vec<VoicedRun>,
}

impl Controls {
    pub fn new(analysis: &Analysis, plan: &Plan, length: usize, sample_rate: u32) -> Self {
        Self::from_pitch(&analysis.f0, plan, length, sample_rate, MAX_SCALE)
    }

    pub(super) fn from_pitch(pitch: &[f32], plan: &Plan, length: usize, sample_rate: u32, max_ratio: f32) -> Self {
        let frames = frame_count(length, sample_rate);
        let samples_per_frame = sample_rate as f64 * HOP_SECONDS;

        let sung: Vec<f32> = (0..frames).map(|i| positive(pitch.get(i))).collect();
        let target: Vec<f32> = (0..frames).map(|i| positive(plan.f0.get(i))).collect();

        // When a frame is voiced and has a target, the ratio is the target over
        // the sung pitch. It is computed from the raw values, so a plan that
        // repeats the analysis gives exactly 1.0.
        let mut source_f0 = sung.clone();
        let mut pitch_ratio: Vec<f32> = sung
            .iter()
            .zip(&target)
            .map(|(&s, &t)| match (s > 0.0, t > 0.0) {
                (true, true) => (t / s).clamp(max_ratio.recip(), max_ratio),
                (true, false) => 1.0,
                _ => 0.0,
            })
            .collect();

        fill_dropouts(&mut source_f0, &mut pitch_ratio);
        remove_short_runs(&mut source_f0);
        for (f0, ratio) in source_f0.iter_mut().zip(pitch_ratio.iter_mut()) {
            if *f0 > 0.0 {
                *f0 = f0.clamp(MIN_F0_HZ, MAX_F0_HZ);
            } else {
                *ratio = 1.0;
            }
        }

        let formant = (0..frames)
            .map(|i| match plan.formant.get(i) {
                Some(&v) if v.is_finite() && v > 0.0 => v.clamp(MIN_SCALE, MAX_SCALE),
                _ => 1.0,
            })
            .collect();
        let breath = (0..frames).map(|i| finite_or_zero(plan.breath.get(i)).clamp(0.0, 1.0)).collect();
        let tension = (0..frames).map(|i| finite_or_zero(plan.tension.get(i)).clamp(-1.0, 1.0)).collect();

        let runs = voiced_runs(&source_f0, samples_per_frame, length);
        Self { samples_per_frame, source_f0, pitch_ratio, formant, breath, tension, runs }
    }

    /// The sung pitch period at `sample`, in samples. Between a voiced and an
    /// unvoiced frame it takes the voiced one. Far from any voiced frame it is
    /// the period of the lowest tracked pitch.
    pub fn source_period(&self, sample: f64) -> f64 {
        let (index, fraction) = self.frame_position(sample);
        let here = self.source_f0.get(index).copied().unwrap_or(0.0);
        let next = self.source_f0.get(index + 1).copied().unwrap_or(0.0);
        let f0 = match (here > 0.0, next > 0.0) {
            (true, true) => here + (next - here) * fraction as f32,
            (true, false) => here,
            (false, true) => next,
            (false, false) => MIN_F0_HZ,
        };
        self.samples_per_frame / HOP_SECONDS / f0 as f64
    }

    /// The target pitch at `sample`, in Hz, or `0.0` when the frame is
    /// unvoiced.
    pub fn target_f0(&self, sample: f64) -> f32 {
        let (index, _) = self.frame_position(sample + 0.5 * self.samples_per_frame);
        let f0 = self.source_f0.get(index).copied().unwrap_or(0.0);
        f0 * self.pitch_ratio.get(index).copied().unwrap_or(1.0)
    }

    pub fn pitch_ratio(&self, sample: f64) -> f32 {
        self.interpolate(&self.pitch_ratio, sample, 1.0)
    }

    pub fn formant(&self, sample: f64) -> f32 {
        self.interpolate(&self.formant, sample, 1.0)
    }

    pub fn breath(&self, sample: f64) -> f32 {
        self.interpolate(&self.breath, sample, 0.0)
    }

    pub fn tension(&self, sample: f64) -> f32 {
        self.interpolate(&self.tension, sample, 0.0)
    }

    /// True when some frame asks for breath.
    pub fn has_breath(&self) -> bool {
        self.breath.iter().any(|&b| b > 0.0)
    }

    /// True when some frame asks to move the formants.
    pub fn has_formant_shift(&self) -> bool {
        self.formant.iter().any(|&f| f != 1.0)
    }

    /// True when some frame asks for tension.
    pub fn has_tension(&self) -> bool {
        self.tension.iter().any(|&t| t != 0.0)
    }

    /// A weight per sample: `1.0` inside a voiced stretch, `0.0` outside, with
    /// a raised-cosine fade at each edge. Breath is scaled by it, and the
    /// formant stage cross-fades from its voiced to its unvoiced warp by it,
    /// so neither clicks at the edge.
    pub fn voiced_weight(&self, length: usize) -> Vec<f32> {
        let mut weight = vec![0.0f32; length];
        let fade = (VOICED_FADE_SECONDS * self.samples_per_frame / HOP_SECONDS).max(1.0);
        for run in &self.runs {
            let span = (run.end - run.start) as f64;
            let fade = fade.min(span * 0.5).max(1.0);
            for (n, w) in weight[run.start..run.end].iter_mut().enumerate() {
                let from_edge = (n as f64 + 0.5).min(span - n as f64 - 0.5);
                let position = (from_edge / fade).min(1.0);
                *w = (0.5 - 0.5 * (std::f64::consts::PI * position).cos()) as f32;
            }
        }
        weight
    }

    /// Linear interpolation of a per-frame array at `sample`.
    fn interpolate(&self, values: &[f32], sample: f64, missing: f32) -> f32 {
        let (index, fraction) = self.frame_position(sample);
        let Some(&here) = values.get(index) else {
            return values.last().copied().unwrap_or(missing);
        };
        let next = values.get(index + 1).copied().unwrap_or(here);
        here + (next - here) * fraction as f32
    }

    /// The frame at or before `sample`, and how far `sample` lies towards the
    /// next frame.
    fn frame_position(&self, sample: f64) -> (usize, f64) {
        let position = (sample / self.samples_per_frame).max(0.0);
        let index = position.floor();
        (index as usize, position - index)
    }
}

/// The value when it is finite and above zero, else `0.0`.
fn positive(value: Option<&f32>) -> f32 {
    match value {
        Some(&v) if v.is_finite() && v > 0.0 => v,
        _ => 0.0,
    }
}

fn finite_or_zero(value: Option<&f32>) -> f32 {
    match value {
        Some(&v) if v.is_finite() => v,
        _ => 0.0,
    }
}

/// For every short unvoiced gap between two voiced frames, fill in the pitch
/// and the pitch ratio by straight lines between the two sides.
fn fill_dropouts(f0: &mut [f32], ratio: &mut [f32]) {
    let mut last_voiced: Option<usize> = None;
    for i in 0..f0.len() {
        if f0[i] <= 0.0 {
            continue;
        }
        if let Some(before) = last_voiced {
            let gap = i - before - 1;
            if (1..=MAX_DROPOUT_FRAMES).contains(&gap) {
                for k in before + 1..i {
                    let position = (k - before) as f32 / (i - before) as f32;
                    f0[k] = f0[before] + (f0[i] - f0[before]) * position;
                    ratio[k] = ratio[before] + (ratio[i] - ratio[before]) * position;
                }
            }
        }
        last_voiced = Some(i);
    }
}

/// Mark voiced stretches shorter than [`MIN_VOICED_FRAMES`] as unvoiced.
fn remove_short_runs(f0: &mut [f32]) {
    let mut i = 0;
    while i < f0.len() {
        if f0[i] <= 0.0 {
            i += 1;
            continue;
        }
        let start = i;
        while i < f0.len() && f0[i] > 0.0 {
            i += 1;
        }
        if i - start < MIN_VOICED_FRAMES {
            f0[start..i].fill(0.0);
        }
    }
}

/// The voiced stretches of `f0`, in samples. A voiced frame covers half a hop
/// on each side of its own time.
fn voiced_runs(f0: &[f32], samples_per_frame: f64, length: usize) -> Vec<VoicedRun> {
    let mut runs = Vec::new();
    let mut i = 0;
    while i < f0.len() {
        if f0[i] <= 0.0 {
            i += 1;
            continue;
        }
        let first = i;
        while i < f0.len() && f0[i] > 0.0 {
            i += 1;
        }
        let last = i - 1;
        let start = ((first as f64 - 0.5) * samples_per_frame).round().max(0.0) as usize;
        let end = (((last as f64 + 0.5) * samples_per_frame).round() as usize).min(length);
        if end > start {
            runs.push(VoicedRun { start, end });
        }
    }
    runs
}

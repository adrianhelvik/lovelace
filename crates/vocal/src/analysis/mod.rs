//! Listening: find the pitch of every frame and group the frames into notes.
//!
//! # Method
//!
//! The pitch track follows pYIN (M. Mauch and S. Dixon, "pYIN: A fundamental
//! frequency estimator using probabilistic threshold distributions", ICASSP
//! 2014), written from the paper:
//!
//! 1. [`candidates`]: for every frame, the YIN difference function and its
//!    cumulative mean normalised form give a few candidate periods. Each one
//!    gets a probability from a prior over the YIN threshold.
//! 2. [`tracking`]: a hidden Markov model over pitch bins, with a voiced and an
//!    unvoiced state per bin, picks the most likely path through the
//!    candidates with the Viterbi algorithm. A frame on an unvoiced state gets
//!    `0.0`.
//! 3. [`refine`]: for every voiced frame, the difference function is computed
//!    again at the input sample rate around the chosen period, and a parabola
//!    through its minimum gives the period to a fraction of a sample.
//!
//! Steps 1 and 2 run on a copy of the signal decimated to about 8 kHz (see
//! [`decimate`]). The fundamental is at most 1200 Hz, so the copy keeps what
//! the candidates need, and the cost no longer grows with the input sample
//! rate. Step 3 uses the full signal, so the decimation does not limit the
//! precision.
//!
//! [`notes`] then groups the voiced frames into notes, and [`energy`] gives
//! the loudness of every frame.
//!
//! Compared with the paper, three things differ. The candidate search runs on
//! a decimated copy, step 3 is added, and the unvoiced states are weighted
//! differently (see [`tracking`] for why).

mod candidates;
mod decimate;
mod energy;
mod notes;
mod refine;
mod tracking;

#[cfg(test)]
mod tests;

use crate::{frame_count, Analysis, HOP_SECONDS};
use candidates::CandidateFinder;

/// Analyse one channel of a take.
///
/// Every per-frame array has `frame_count(mono.len(), sample_rate)` entries.
/// A sample rate of 0 describes no time at all, so it gives empty arrays.
pub fn analyze(mono: &[f32], sample_rate: u32) -> Analysis {
    if sample_rate == 0 {
        return Analysis { sample_rate, f0: Vec::new(), energy: Vec::new(), notes: Vec::new() };
    }
    let frames = frame_count(mono.len(), sample_rate);
    let signal = clean(mono, sample_rate);
    let energy = energy::rms_per_frame(&signal, sample_rate, frames);
    let f0 = pitch_track(&signal, sample_rate, frames);
    let notes = notes::find_notes(&f0);
    Analysis { sample_rate, f0, energy, notes }
}

/// Largest sample value the analysis accepts. Louder samples are clipped here,
/// so that sums of squares stay finite.
const LARGEST_SAMPLE: f32 = 1000.0;

/// Corner frequency of the high-pass filter that removes a DC offset, in Hz.
const DC_CORNER_HZ: f64 = 20.0;

/// Copy the input with non-finite samples set to zero, extreme samples
/// clipped and any DC offset removed.
///
/// Since the difference function ignores a constant offset, only the energy
/// needs this. A one-pole high-pass filter removes the offset and keeps
/// digital silence exactly zero. Its state starts as if the first sample had
/// always been there, so a constant offset gives no click at the start.
fn clean(mono: &[f32], sample_rate: u32) -> Vec<f32> {
    let pole = (-std::f64::consts::TAU * DC_CORNER_HZ / sample_rate as f64).exp();
    let sanitise = |s: f32| if s.is_finite() { s.clamp(-LARGEST_SAMPLE, LARGEST_SAMPLE) as f64 } else { 0.0 };
    let mut previous_in = mono.first().map_or(0.0, |&s| sanitise(s));
    let mut previous_out = 0.0f64;
    mono.iter()
        .map(|&s| {
            let input = sanitise(s);
            previous_out = input - previous_in + pole * previous_out;
            previous_in = input;
            previous_out as f32
        })
        .collect()
}

/// Fundamental per frame in Hz, `0.0` for an unvoiced frame.
fn pitch_track(signal: &[f32], sample_rate: u32, frames: usize) -> Vec<f32> {
    let decimated = decimate::decimate(signal, sample_rate);
    let mut finder = CandidateFinder::new(decimated.rate);
    let candidates: Vec<Vec<candidates::Candidate>> = (0..frames)
        .map(|frame| finder.find(&decimated.samples, frame_time(frame) * decimated.rate))
        .collect();
    let path = tracking::most_likely_pitches(&candidates);
    let rate = sample_rate as f64;
    path.iter()
        .enumerate()
        .map(|(frame, hz)| match hz {
            Some(hz) => in_range(refine::refine_hz(signal, rate, frame_time(frame) * rate, *hz)),
            None => 0.0,
        })
        .collect()
}

/// `hz` when the engine tracks that pitch, else `0.0` for unvoiced. The search
/// works on whole samples of delay, so it can land a little outside the range
/// from [`MIN_F0_HZ`] to [`MAX_F0_HZ`]. Such a frame is left alone as unvoiced.
fn in_range(hz: f32) -> f32 {
    if (crate::MIN_F0_HZ..=crate::MAX_F0_HZ).contains(&hz) { hz } else { 0.0 }
}

/// Time of frame `frame`, in seconds.
fn frame_time(frame: usize) -> f64 {
    frame as f64 * HOP_SECONDS
}

/// For three equally spaced values with the middle one lowest, the position of
/// the lowest point of the parabola through them, relative to the middle, in
/// `-0.5..=0.5` steps. Returns `0.0` when the three values lie on a line.
fn parabola_minimum(left: f64, middle: f64, right: f64) -> f64 {
    let curvature = left - 2.0 * middle + right;
    if curvature <= 0.0 || !curvature.is_finite() {
        return 0.0;
    }
    (0.5 * (left - right) / curvature).clamp(-0.5, 0.5)
}

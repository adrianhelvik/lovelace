//! The most likely pitch path through the candidates: the second stage of
//! pYIN.
//!
//! The pitch range is cut into bins of [`BIN_CENTS`]. A hidden Markov model
//! has two states per bin: voiced at that pitch, and unvoiced with that pitch
//! remembered. From one frame to the next, the pitch moves at most
//! [`MAX_STEP_BINS`] bins, with a triangular preference for small steps, and
//! the voicing changes with probability [`SWITCH_PROBABILITY`]. A voiced state
//! is observed with the summed probability of the frame's candidates in its
//! bin. An unvoiced state is observed with the chance that the frame is
//! unvoiced, divided by [`VOICED_PREFERENCE`]. The Viterbi algorithm then
//! finds the most likely sequence of states (Mauch and Dixon 2014, section
//! 2.2).
//!
//! When the unvoiced chance is spread evenly over all bins instead, a
//! candidate of 1 percent outweighs an unvoiced chance of 99 percent. Then
//! an aperiodic sound, such as the "s" of recorded speech, reads as voiced at
//! a high pitch. Without any divisor, a breathy note whose voice is still
//! louder than its breath reads as unvoiced. A divisor of 20 avoids both.
//!
//! The bins only choose a path. The pitch reported for a voiced frame is the
//! candidate nearest to the bin on the path, at the candidate's own precision.
//!
//! To trace the path back, every state of every frame keeps one byte. With
//! 2 × 261 states and 200 frames a second, that is about 100 kB per second
//! of audio, or 63 MB for ten minutes.

use super::candidates::Candidate;
use crate::{MAX_F0_HZ, MIN_F0_HZ};

/// Width of one pitch bin, in cents.
const BIN_CENTS: f32 = 20.0;
/// Largest pitch step between two frames, in bins.
const MAX_STEP_BINS: usize = 12;
/// Chance that a frame's voicing differs from the frame before.
const SWITCH_PROBABILITY: f32 = 0.01;
/// The unvoiced observation is divided by this, so that a frame counts as
/// voiced more readily than its candidates alone suggest.
const VOICED_PREFERENCE: f32 = 20.0;
/// Smallest observation probability, so that its logarithm stays finite.
const SMALLEST_OBSERVATION: f32 = 1e-20;

/// For every frame, the fundamental in Hz on the most likely path, or `None`
/// when the path is unvoiced there.
pub fn most_likely_pitches(frames: &[Vec<Candidate>]) -> Vec<Option<f32>> {
    let bins = bin_count();
    let states = Viterbi::new(bins).run(frames);
    frames
        .iter()
        .zip(states)
        .map(|(candidates, state)| {
            let bin = state.voiced_bin?;
            candidates
                .iter()
                .min_by_key(|candidate| bin_of(candidate.hz, bins).abs_diff(bin))
                .map(|candidate| candidate.hz)
        })
        .collect()
}

/// Number of pitch bins from `MIN_F0_HZ` to `MAX_F0_HZ`.
fn bin_count() -> usize {
    (cents_above_min(MAX_F0_HZ) / BIN_CENTS).ceil() as usize + 1
}

fn cents_above_min(hz: f32) -> f32 {
    1200.0 * (hz / MIN_F0_HZ).log2()
}

/// The bin a frequency falls in, held to the range.
fn bin_of(hz: f32, bins: usize) -> usize {
    let bin = (cents_above_min(hz) / BIN_CENTS).round();
    if bin.is_finite() {
        (bin.max(0.0) as usize).min(bins - 1)
    } else {
        0
    }
}

/// One state on the path.
#[derive(Debug, Clone, Copy, PartialEq)]
struct State {
    /// The bin, or `None` when the state is unvoiced.
    voiced_bin: Option<usize>,
}

/// Where the best path into a state came from: the step in bins and whether
/// the state before was voiced. Packed into one byte as
/// `(step + MAX_STEP_BINS) * 2 + voiced`.
type Back = u8;

fn pack(step: isize, from_voiced: bool) -> Back {
    ((step + MAX_STEP_BINS as isize) * 2 + from_voiced as isize) as Back
}

fn unpack(back: Back) -> (isize, bool) {
    ((back / 2) as isize - MAX_STEP_BINS as isize, back % 2 == 1)
}

struct Viterbi {
    bins: usize,
    /// Logarithm of the pitch step weight, indexed by `step + MAX_STEP_BINS`.
    step_log: Vec<f32>,
    stay_log: f32,
    switch_log: f32,
}

impl Viterbi {
    fn new(bins: usize) -> Self {
        let weights: Vec<f32> =
            (0..=2 * MAX_STEP_BINS).map(|i| (MAX_STEP_BINS + 1 - i.abs_diff(MAX_STEP_BINS)) as f32).collect();
        let total: f32 = weights.iter().sum();
        Self {
            bins,
            step_log: weights.iter().map(|w| (w / total).ln()).collect(),
            stay_log: (1.0 - SWITCH_PROBABILITY).ln(),
            switch_log: SWITCH_PROBABILITY.ln(),
        }
    }

    fn run(&self, frames: &[Vec<Candidate>]) -> Vec<State> {
        if frames.is_empty() {
            return Vec::new();
        }
        let bins = self.bins;
        // Scores of the voiced and the unvoiced states, as log probabilities.
        let mut voiced = vec![0.0f32; bins];
        let mut unvoiced = vec![0.0f32; bins];
        // Best score into each voicing, before the pitch step.
        let mut into_voiced = vec![(0.0f32, false); bins];
        let mut into_unvoiced = vec![(0.0f32, false); bins];
        let mut next_voiced = vec![0.0f32; bins];
        let mut next_unvoiced = vec![0.0f32; bins];
        let mut voiced_observed = vec![0.0f32; bins];
        // For every frame after the first, a back pointer per state: the voiced
        // states first, then the unvoiced ones.
        let mut back = vec![0 as Back; (frames.len() - 1) * 2 * bins];

        for (frame, candidates) in frames.iter().enumerate() {
            let unvoiced_log = self.observe(candidates, &mut voiced_observed);
            if frame == 0 {
                for bin in 0..bins {
                    voiced[bin] = voiced_observed[bin];
                    unvoiced[bin] = unvoiced_log;
                }
                continue;
            }
            for bin in 0..bins {
                into_voiced[bin] = best_of(voiced[bin] + self.stay_log, unvoiced[bin] + self.switch_log);
                into_unvoiced[bin] = best_of(voiced[bin] + self.switch_log, unvoiced[bin] + self.stay_log);
            }
            let frame_back = &mut back[(frame - 1) * 2 * bins..frame * 2 * bins];
            let (voiced_back, unvoiced_back) = frame_back.split_at_mut(bins);
            for bin in 0..bins {
                let (score, step, from_voiced) = self.best_step(&into_voiced, bin);
                next_voiced[bin] = score + voiced_observed[bin];
                voiced_back[bin] = pack(step, from_voiced);
                let (score, step, from_voiced) = self.best_step(&into_unvoiced, bin);
                next_unvoiced[bin] = score + unvoiced_log;
                unvoiced_back[bin] = pack(step, from_voiced);
            }
            // Only differences between scores matter. Taking off the best one
            // keeps the numbers small over a long take.
            let best = next_voiced.iter().chain(&next_unvoiced).copied().fold(f32::MIN, f32::max);
            for bin in 0..bins {
                voiced[bin] = next_voiced[bin] - best;
                unvoiced[bin] = next_unvoiced[bin] - best;
            }
        }

        self.trace_back(&voiced, &unvoiced, &back, frames.len())
    }

    /// Fill `voiced_log` with the log observation of every voiced state, and
    /// return the log observation shared by all unvoiced states.
    fn observe(&self, candidates: &[Candidate], voiced_log: &mut [f32]) -> f32 {
        let mut voiced = vec![0.0f32; self.bins];
        for candidate in candidates {
            voiced[bin_of(candidate.hz, self.bins)] += candidate.probability;
        }
        for (log, probability) in voiced_log.iter_mut().zip(&voiced) {
            *log = probability.max(SMALLEST_OBSERVATION).ln();
        }
        let voiced_total: f32 = candidates.iter().map(|c| c.probability).sum();
        ((1.0 - voiced_total.min(1.0)) / VOICED_PREFERENCE).max(SMALLEST_OBSERVATION).ln()
    }

    /// The best way into `bin` from the scores in `into`, over every allowed
    /// pitch step: the score, the step and whether it came from a voiced state.
    fn best_step(&self, into: &[(f32, bool)], bin: usize) -> (f32, isize, bool) {
        let low = bin.saturating_sub(MAX_STEP_BINS);
        let high = (bin + MAX_STEP_BINS).min(self.bins - 1);
        let mut best = (f32::MIN, 0isize, false);
        for (from, &(score, from_voiced)) in into.iter().enumerate().take(high + 1).skip(low) {
            let step = bin as isize - from as isize;
            let total = score + self.step_log[(step + MAX_STEP_BINS as isize) as usize];
            if total > best.0 {
                best = (total, step, from_voiced);
            }
        }
        best
    }

    /// Follow the back pointers from the best final state.
    fn trace_back(&self, voiced: &[f32], unvoiced: &[f32], back: &[Back], frames: usize) -> Vec<State> {
        let bins = self.bins;
        let best_voiced = (0..bins).max_by(|&a, &b| voiced[a].total_cmp(&voiced[b])).unwrap_or(0);
        let best_unvoiced = (0..bins).max_by(|&a, &b| unvoiced[a].total_cmp(&unvoiced[b])).unwrap_or(0);
        let (mut bin, mut is_voiced) = if voiced[best_voiced] >= unvoiced[best_unvoiced] {
            (best_voiced, true)
        } else {
            (best_unvoiced, false)
        };
        let mut states = vec![State { voiced_bin: None }; frames];
        for frame in (0..frames).rev() {
            states[frame] = State { voiced_bin: is_voiced.then_some(bin) };
            if frame == 0 {
                break;
            }
            let offset = (frame - 1) * 2 * bins + if is_voiced { 0 } else { bins } + bin;
            let (step, from_voiced) = unpack(back[offset]);
            bin = (bin as isize - step).clamp(0, bins as isize - 1) as usize;
            is_voiced = from_voiced;
        }
        states
    }
}

/// The larger of a score from a voiced and a score from an unvoiced state, and
/// whether it was the voiced one.
fn best_of(from_voiced: f32, from_unvoiced: f32) -> (f32, bool) {
    if from_voiced >= from_unvoiced {
        (from_voiced, true)
    } else {
        (from_unvoiced, false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(hz: f32, probability: f32) -> Vec<Candidate> {
        vec![Candidate { hz, probability }]
    }

    #[test]
    fn back_pointers_pack_and_unpack() {
        for step in -(MAX_STEP_BINS as isize)..=MAX_STEP_BINS as isize {
            for voiced in [false, true] {
                assert_eq!(unpack(pack(step, voiced)), (step, voiced));
            }
        }
    }

    #[test]
    fn a_lone_octave_jump_is_smoothed_away() {
        let mut frames: Vec<Vec<Candidate>> = (0..20).map(|_| frame(220.0, 0.9)).collect();
        frames[10] = vec![Candidate { hz: 440.0, probability: 0.6 }, Candidate { hz: 220.0, probability: 0.3 }];
        let path = most_likely_pitches(&frames);
        assert!(path.iter().all(|hz| *hz == Some(220.0)), "{path:?}");
    }

    #[test]
    fn frames_without_candidates_are_unvoiced() {
        let mut frames: Vec<Vec<Candidate>> = (0..30).map(|_| frame(220.0, 0.9)).collect();
        for silent in &mut frames[10..20] {
            silent.clear();
        }
        let path = most_likely_pitches(&frames);
        assert!(path[10..20].iter().all(Option::is_none));
        assert!(path[..10].iter().chain(&path[20..]).all(|hz| *hz == Some(220.0)));
    }
}

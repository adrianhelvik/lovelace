//! Pitch marks: one instant per pitch period, each at the same point of the
//! waveform's cycle.
//!
//! In a voiced stretch, every local maximum of the waveform is a candidate. A
//! dynamic-programming search picks one candidate per period. It rewards a tall
//! peak and charges for a distance to the previous mark that differs from the
//! tracked period. The charge keeps the marks on the same peak of every cycle,
//! even where a vowel with a strong low formant has two or three peaks of
//! nearly the same height in each period. This follows the consistent pitch
//! marking of Veldhuis (2000) and the peak-picking search of Legát, Matoušek and
//! Tihelka (2007).
//!
//! The polarity of the main excitation depends on the microphone and the
//! voice. Before the search, the waveform is turned so that its skewness is
//! positive, which puts the sharp excitation peaks on top.
//!
//! In unvoiced stretches, marks sit at a fixed spacing. Together the marks
//! cover the whole buffer from its first to its last sample.

use std::ops::Range;

use super::controls::{Controls, VoicedRun};
use super::interpolate::{weighted_sum, Kernel};

/// Spacing of the marks in unvoiced stretches, in seconds.
const UNVOICED_SPACING_SECONDS: f64 = 0.005;

/// Cost of a step between marks that is off the tracked period, per squared
/// relative error. A step of 1.2 periods costs `0.04 * PERIOD_WEIGHT`.
const PERIOD_WEIGHT: f64 = 6.0;

/// Cost of every period in which no mark is placed.
const SKIP_COST: f64 = 2.0;

/// Steps between two marks, in periods, that count as one period.
const SHORTEST_STEP: f64 = 0.5;
const LONGEST_STEP: f64 = 1.5;

/// Longest step the search considers, in periods. Longer steps leave out a
/// period and pay [`SKIP_COST`] for it.
const LONGEST_SKIP: f64 = 3.0;

/// The marks of a whole buffer.
#[derive(Debug, Clone)]
pub(super) struct Marks {
    /// Positions in samples, strictly increasing. The fraction places a mark
    /// between two samples.
    pub positions: Vec<f64>,
    /// For every voiced run that received marks, the indices of its marks.
    pub runs: Vec<Range<usize>>,
}

impl Marks {
    /// The distance from mark `index` to the mark before it and to the mark
    /// after it, in samples. At the ends of the buffer the missing side copies
    /// the other one.
    pub fn half_widths(&self, index: usize) -> (f64, f64) {
        let p = &self.positions;
        let before = (index > 0).then(|| p[index] - p[index - 1]);
        let after = (index + 1 < p.len()).then(|| p[index + 1] - p[index]);
        match (before, after) {
            (Some(b), Some(a)) => (b, a),
            (Some(b), None) => (b, b),
            (None, Some(a)) => (a, a),
            (None, None) => (1.0, 1.0),
        }
    }
}

/// Place the marks for `mono`, which is the average of the channels.
pub(super) fn place(mono: &[f32], controls: &Controls, sample_rate: u32) -> Marks {
    let length = mono.len();
    let mut positions: Vec<f64> = Vec::new();
    let mut runs = Vec::new();
    if length == 0 {
        return Marks { positions, runs };
    }
    let spacing = (UNVOICED_SPACING_SECONDS * sample_rate as f64).max(1.0);

    for run in &controls.runs {
        let mut voiced = pitch_marks(mono, *run, controls);
        if let Some(&last) = positions.last() {
            voiced.retain(|&m| m > last + 1.0);
        }
        if voiced.len() < 2 {
            continue;
        }
        fill_unvoiced(&mut positions, voiced[0], spacing);
        let first = positions.len();
        positions.extend_from_slice(&voiced);
        runs.push(first..positions.len());
    }
    let end = (length - 1) as f64;
    if positions.last().is_none_or(|&last| last < end) {
        fill_unvoiced(&mut positions, end, spacing);
        positions.push(end);
    }
    Marks { positions, runs }
}

/// Add marks at an even spacing near `spacing` from the last mark up to, but
/// not including, `next`. The first mark of the buffer sits at sample 0.
fn fill_unvoiced(positions: &mut Vec<f64>, next: f64, spacing: f64) {
    let from = match positions.last() {
        Some(&last) => last,
        None if next > 0.0 => {
            positions.push(0.0);
            0.0
        }
        None => return,
    };
    let gap = next - from;
    let count = (gap / spacing).round().max(1.0) as usize;
    for k in 1..count {
        positions.push(from + gap * k as f64 / count as f64);
    }
}

/// A local maximum of the turned waveform.
struct Peak {
    /// The sample of the maximum.
    sample: usize,
    /// Position in samples, refined between samples by a parabola. The search
    /// uses it to measure distances.
    position: f64,
    /// Height relative to the tallest peak within half a period, `0.0` to `1.0`.
    height: f64,
}

/// The pitch marks of one voiced run, in samples.
fn pitch_marks(mono: &[f32], run: VoicedRun, controls: &Controls) -> Vec<f64> {
    let segment = &mono[run.start..run.end];
    let (sign, peaks) = find_peaks(segment, run.start, controls);
    if peaks.is_empty() {
        return Vec::new();
    }

    // For every peak, `cost[i]` is the lowest cost of a mark sequence that
    // starts near the beginning of the run and ends on peak `i`.
    let start = run.start as f64;
    let end = run.end as f64;
    let periods: Vec<f64> = peaks.iter().map(|p| controls.source_period(p.position)).collect();
    let mut cost = vec![f64::INFINITY; peaks.len()];
    let mut previous: Vec<Option<usize>> = vec![None; peaks.len()];
    for i in 0..peaks.len() {
        let here = peaks[i].position;
        let period = periods[i];
        let own = 1.0 - peaks[i].height;

        let mut best = own + SKIP_COST * ((here - start) / period - 1.0).max(0.0);
        let mut best_previous = None;
        for k in (0..i).rev() {
            let step = here - peaks[k].position;
            if step > LONGEST_SKIP * period {
                break;
            }
            // The period between two peaks is the mean of the periods at each.
            let local_period = 0.5 * (period + periods[k]);
            let Some(step_cost) = step_cost(step / local_period) else {
                continue;
            };
            let total = cost[k] + step_cost + own;
            if total < best {
                best = total;
                best_previous = Some(k);
            }
        }
        cost[i] = best;
        previous[i] = best_previous;
    }

    // The sequence ends on the peak whose cost, plus the charge for the
    // unmarked periods after it, is lowest.
    let finish = |i: usize| cost[i] + SKIP_COST * ((end - peaks[i].position) / periods[i] - 1.0).max(0.0);
    let Some(last) = (0..peaks.len()).min_by(|&a, &b| finish(a).total_cmp(&finish(b))) else {
        return Vec::new();
    };
    let mut chosen = vec![last];
    while let Some(k) = previous[*chosen.last().unwrap_or(&last)] {
        chosen.push(k);
    }
    chosen.reverse();

    let kernel = Kernel::new();
    let mut weights = Vec::new();
    chosen.iter().map(|&i| band_limited_peak(mono, sign, peaks[i].sample, &kernel, &mut weights)).collect()
}

/// The position of the maximum of `sign * signal` near `sample`, read between
/// samples by band-limited interpolation. A parabola through three samples is
/// off by a few hundredths of a sample, and by a different amount in every
/// period, which roughens a shifted voice. A golden-section search on the
/// interpolated waveform is exact to a millionth of a sample.
fn band_limited_peak(signal: &[f32], sign: f64, sample: usize, kernel: &Kernel, weights: &mut Vec<f32>) -> f64 {
    let mut height = |position: f64| {
        let first = kernel.weights(position, weights);
        sign * weighted_sum(signal, first, weights) as f64
    };
    let ratio = 0.5 * (5f64.sqrt() - 1.0);
    let (mut low, mut high) = (sample as f64 - 0.75, sample as f64 + 0.75);
    let mut left = high - ratio * (high - low);
    let mut right = low + ratio * (high - low);
    let (mut left_height, mut right_height) = (height(left), height(right));
    for _ in 0..30 {
        if left_height < right_height {
            low = left;
            left = right;
            left_height = right_height;
            right = low + ratio * (high - low);
            right_height = height(right);
        } else {
            high = right;
            right = left;
            right_height = left_height;
            left = high - ratio * (high - low);
            left_height = height(left);
        }
    }
    0.5 * (low + high)
}

/// The cost of a step of `periods` tracked periods between two marks, or
/// `None` when the step is too short to be one period.
fn step_cost(periods: f64) -> Option<f64> {
    if periods < SHORTEST_STEP {
        return None;
    }
    let off = (periods.min(LONGEST_STEP) - 1.0).powi(2) * PERIOD_WEIGHT;
    let skipped = (periods - LONGEST_STEP).max(0.0) * SKIP_COST;
    Some(off + skipped)
}

/// Every local maximum of `segment` after turning it to positive skewness,
/// and the sign that turns it. `offset` is the position of the segment in the
/// buffer.
fn find_peaks(segment: &[f32], offset: usize, controls: &Controls) -> (f64, Vec<Peak>) {
    if segment.len() < 3 {
        return (1.0, Vec::new());
    }
    let mean = segment.iter().map(|&x| x as f64).sum::<f64>() / segment.len() as f64;
    let skew: f64 = segment.iter().map(|&x| (x as f64 - mean).powi(3)).sum();
    let sign = if skew < 0.0 { -1.0 } else { 1.0 };
    let turned: Vec<f64> = segment.iter().map(|&x| sign * (x as f64 - mean)).collect();

    let mut peaks: Vec<(usize, f64, f64)> = Vec::new();
    for i in 1..turned.len() - 1 {
        let (left, here, right) = (turned[i - 1], turned[i], turned[i + 1]);
        if here > 0.0 && here >= left && here > right {
            // For a parabola through the three samples, the vertex lies within
            // half a sample of the middle one.
            let curvature = left - 2.0 * here + right;
            let shift = if curvature < 0.0 { (0.5 * (left - right) / curvature).clamp(-0.5, 0.5) } else { 0.0 };
            peaks.push((i, shift, here));
        }
    }

    // For every peak, its height is relative to the tallest peak within half
    // a period on either side.
    let mut result = Vec::with_capacity(peaks.len());
    let mut low = 0;
    let mut high = 0;
    for (index, &(i, shift, value)) in peaks.iter().enumerate() {
        let reach = 0.5 * controls.source_period((offset + i) as f64);
        while (peaks[low].0 as f64) < i as f64 - reach {
            low += 1;
        }
        high = high.max(index);
        while high + 1 < peaks.len() && (peaks[high + 1].0 as f64) <= i as f64 + reach {
            high += 1;
        }
        let tallest = peaks[low..=high].iter().map(|p| p.2).fold(value, f64::max);
        result.push(Peak { sample: offset + i, position: (offset + i) as f64 + shift, height: value / tallest });
    }
    (sign, result)
}

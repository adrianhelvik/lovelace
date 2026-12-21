//! Pitch-synchronous overlap-add (TD-PSOLA, Moulines and Charpentier 1990).
//!
//! Every source mark owns a grain: the samples from the mark before it to the
//! mark after it, under a Hann window whose two halves fit those two
//! distances. The output places grains at its own marks:
//!
//! - In a voiced run, the output marks walk through the source marks at a
//!   speed of one source mark per `1 / ratio` output marks, where `ratio` is
//!   the target pitch over the sung pitch. A ratio of 1.5 puts three output
//!   marks where the source has two. Each output mark is placed at the time of
//!   that fractional source mark, so output time equals source time. It takes
//!   the grain of the nearest source mark.
//! - In an unvoiced stretch, every source mark is an output mark with its own
//!   grain, so the stretch passes through unchanged.
//!
//! With a ratio of exactly 1, every output mark lands on its own source mark
//! and the windows sum to one, so the input comes back to within rounding.
//!
//! An output mark between two samples reads its grain between samples too,
//! by band-limited interpolation.
//!
//! The sum is divided by the summed windows, averaged over each output period.
//! When the grains overlap more than in the source, as for a higher pitch, the
//! average is above one, and the division removes the extra level. With an
//! unchanged pitch it is one. The divisor is the average over a period, not
//! the summed windows at each sample. Since a voice's pulses are one-sided, a
//! divisor that changes within a period weighs the pulse differently from the
//! rest of the cycle, which adds a DC offset of a few percent of the level.
//! Between periods the divisor follows a straight line, so it never steps.

use super::controls::Controls;
use super::interpolate::{weighted_sum, Kernel};
use super::marks::Marks;

/// The smallest divisor, for an output period where the grains barely meet.
/// It matches the lowest pitch ratio, two octaves down.
const SMALLEST_DIVISOR: f64 = 0.25;

/// One grain in the output.
#[derive(Debug, Clone, Copy)]
pub(super) struct Grain {
    /// Where the grain's mark lands in the output, in samples.
    pub centre: f64,
    /// The source mark whose grain is used.
    pub mark: usize,
    /// Source samples per output sample within this grain.
    rate: f64,
}

/// The grains of the output, in time order.
pub(super) fn output_grains(marks: &Marks, controls: &Controls) -> Vec<Grain> {
    let positions = &marks.positions;
    let mut grains = Vec::with_capacity(positions.len());
    let unvoiced = |mark: usize| Grain { centre: positions[mark], mark, rate: 1.0 };

    let mut next = 0;
    for run in &marks.runs {
        grains.extend((next..run.start).map(unvoiced));
        let (first, last) = (run.start, run.end - 1);
        // The walk counts in source marks. Index 3.5 is halfway between source
        // marks 3 and 4.
        let mut index = first as f64;
        while index <= last as f64 {
            let below = index.floor() as usize;
            let fraction = index - below as f64;
            let centre = if below >= last {
                positions[last]
            } else {
                positions[below] + fraction * (positions[below + 1] - positions[below])
            };
            let mark = (index.round() as usize).min(last);
            grains.push(Grain { centre, mark, rate: 1.0 });
            index += 1.0 / controls.pitch_ratio(centre) as f64;
        }
        next = run.end;
    }
    grains.extend((next..positions.len()).map(unvoiced));
    grains
}

/// At the ends of a synthesized singer's range let the resonances move
/// with the pitch. Very long grains would cancel the fundamental on high
/// notes. Very short grains would leave holes between pulses on low notes.
/// Recorded takes keep their original resonances throughout.
pub(super) fn follow_register(grains: &mut [Grain], controls: &Controls) {
    for grain in grains {
        let ratio = f64::from(controls.pitch_ratio(grain.centre));
        grain.rate = ratio / ratio.clamp(0.62, 2.15);
    }
}

/// Overlap-add `grains` taken from `channels`. Every channel gets the same
/// grains and the same windows.
pub(super) fn overlap_add(channels: &[Vec<f32>], marks: &Marks, grains: &[Grain]) -> Vec<Vec<f32>> {
    let length = channels.first().map_or(0, Vec::len);
    let mut sums = vec![vec![0.0f32; length]; channels.len()];
    let mut window_sum = vec![0.0f64; length];
    if length == 0 {
        return sums;
    }
    let kernel = Kernel::new();
    let mut weights = Vec::new();

    for grain in grains {
        let source = marks.positions[grain.mark];
        let (left, right) = marks.half_widths(grain.mark);
        let (before, after) = (left / grain.rate, right / grain.rate);
        let first = (grain.centre - before).ceil().max(0.0) as usize;
        let last = ((grain.centre + after).floor().max(0.0) as usize).min(length - 1);
        if first > last {
            continue;
        }

        // At the original rate the source position is `n - shift`. A
        // whole-sample shift copies samples. Any other shift has the same
        // fraction for every sample, so one set of weights serves the whole
        // grain. `first_tap` is where they start relative to `n - whole`.
        let shift = grain.centre - source;
        let whole = shift.floor();
        let fraction = shift - whole;
        let first_tap = if grain.rate == 1.0 && fraction != 0.0 {
            kernel.weights(-fraction, &mut weights) - whole as isize
        } else {
            0
        };

        for n in first..=last {
            let from_mark = n as f64 - grain.centre;
            let window = if from_mark < 0.0 { half_hann(-from_mark / before) } else { half_hann(from_mark / after) };
            if window <= 0.0 {
                continue;
            }
            window_sum[n] += window;
            let window = window as f32;
            if grain.rate != 1.0 {
                let position = source + from_mark * grain.rate;
                let tap = kernel.weights_at_rate(position, grain.rate, &mut weights);
                for (sum, channel) in sums.iter_mut().zip(channels) {
                    sum[n] += window * weighted_sum(channel, tap, &weights);
                }
            } else if fraction == 0.0 {
                let at = n as f64 - whole;
                if at >= 0.0 {
                    let at = at as usize;
                    for (sum, channel) in sums.iter_mut().zip(channels) {
                        if let Some(&x) = channel.get(at) {
                            sum[n] += window * x;
                        }
                    }
                }
            } else {
                let tap = first_tap + n as isize;
                for (sum, channel) in sums.iter_mut().zip(channels) {
                    sum[n] += window * weighted_sum(channel, tap, &weights);
                }
            }
        }
    }

    let divisor = period_averages(&window_sum, grains);
    for sum in &mut sums {
        for (value, &d) in sum.iter_mut().zip(&divisor) {
            *value = (*value as f64 / d) as f32;
        }
    }
    sums
}

/// The summed windows averaged over every output period, from one grain's
/// centre to the next. The average belongs to the middle of the period, and
/// between middles it follows a straight line.
fn period_averages(window_sum: &[f64], grains: &[Grain]) -> Vec<f64> {
    let length = window_sum.len();
    let mut prefix = Vec::with_capacity(length + 1);
    prefix.push(0.0);
    for &w in window_sum {
        prefix.push(prefix.last().copied().unwrap_or(0.0) + w);
    }
    let mut points: Vec<(f64, f64)> = Vec::with_capacity(grains.len());
    for pair in grains.windows(2) {
        let (from, to) = (pair[0].centre, pair[1].centre);
        let first = (from.ceil().max(0.0) as usize).min(length - 1);
        let last = (to.floor().max(0.0) as usize).min(length - 1);
        let average = if last > first {
            (prefix[last + 1] - prefix[first]) / (last + 1 - first) as f64
        } else {
            window_sum[first]
        };
        points.push((0.5 * (from + to), average.max(SMALLEST_DIVISOR)));
    }
    if points.is_empty() {
        return window_sum.iter().map(|&w| w.max(SMALLEST_DIVISOR)).collect();
    }
    let mut divisor = Vec::with_capacity(length);
    let mut segment = 0;
    for n in 0..length {
        let at = n as f64;
        while segment + 1 < points.len() && points[segment + 1].0 <= at {
            segment += 1;
        }
        let (x0, y0) = points[segment];
        let value = match points.get(segment + 1) {
            Some(&(x1, y1)) if at > x0 => y0 + (y1 - y0) * (at - x0) / (x1 - x0),
            _ => y0,
        };
        divisor.push(value);
    }
    divisor
}

/// One half of a Hann window: `1.0` at `0.0`, falling to `0.0` at `1.0`.
fn half_hann(x: f64) -> f64 {
    if x >= 1.0 {
        0.0
    } else {
        0.5 + 0.5 * (std::f64::consts::PI * x).cos()
    }
}

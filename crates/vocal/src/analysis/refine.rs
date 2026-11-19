//! The period of a voiced frame to a fraction of a sample.
//!
//! The candidate search runs on a decimated copy, so its period is coarse.
//! Here the YIN difference function `d(τ) = Σ_j (x[j] - x[j + τ])²` is
//! computed again at the input sample rate, for the whole lags around the
//! coarse period. Near a period, `d` is close to a parabola, so the vertex of
//! the parabola through the lowest lag and its two neighbours gives the period
//! between samples (de Cheveigné and Kawahara 2002, step 5).
//!
//! The search only looks a few percent around a period that is already
//! known, so it needs no more than the first few harmonics. Before the
//! search, a low-pass filter at [`HARMONICS_KEPT`] times the coarse pitch
//! removes the rest. Breath noise spreads over the whole band and the voice
//! does not, so this raises the signal-to-noise ratio, most of all for a high,
//! quiet note. A filter changes the shape of a periodic wave but never its
//! period, so it adds no error of its own.
//!
//! The window is centred on the frame, so that the pitch belongs to the
//! frame's own time even when it moves, as in vibrato.

/// Shortest window, in seconds.
const MIN_WINDOW_SECONDS: f64 = 0.02;
/// Shortest window, in periods. A low voice needs more than one period for a
/// stable minimum.
const MIN_WINDOW_PERIODS: f64 = 1.5;
/// Longest walk from the coarse period to the lowest lag, as a fraction of the
/// period.
const MAX_WALK_FRACTION: f64 = 0.05;
/// Largest distance between the refined and the coarse pitch, as a ratio. It
/// is about a semitone. A refinement further away found a different dip, and
/// the coarse pitch is kept.
const LARGEST_CORRECTION: f64 = 1.06;
/// The low-pass cutoff, in multiples of the coarse pitch.
const HARMONICS_KEPT: f64 = 4.0;
/// Lowest low-pass cutoff, in Hz.
const LOWEST_CUTOFF_HZ: f64 = 1000.0;
/// Highest low-pass cutoff, as a fraction of the sample rate. Above it the
/// signal is used as it is.
const HIGHEST_CUTOFF: f64 = 0.4;
/// Samples the filter runs before the window, in periods of the cutoff, so that
/// it has settled when the window starts.
const SETTLE_CYCLES: f64 = 8.0;

/// Refine `coarse_hz` for the frame centred on sample `centre` of `signal`.
/// Samples outside `signal` count as zero.
pub fn refine_hz(signal: &[f32], sample_rate: f64, centre: f64, coarse_hz: f32) -> f32 {
    let period = sample_rate / coarse_hz as f64;
    if !period.is_finite() || period < 4.0 {
        return coarse_hz;
    }
    let window = (sample_rate * MIN_WINDOW_SECONDS).max(period * MIN_WINDOW_PERIODS).round() as usize;
    let nearest = period.round() as usize;
    let longest_walk = (period * MAX_WALK_FRACTION).ceil().max(2.0) as usize;
    let cutoff = (coarse_hz as f64 * HARMONICS_KEPT).max(LOWEST_CUTOFF_HZ);
    let settle = if cutoff < sample_rate * HIGHEST_CUTOFF { (SETTLE_CYCLES * sample_rate / cutoff) as usize } else { 0 };

    // The samples of the window and of every lag the walk can reach, after
    // the filter has settled on the samples before them.
    let longest_lag = nearest + longest_walk + 1;
    let window_start = (centre - (window + nearest) as f64 / 2.0).round() as i64;
    let read_start = window_start - settle as i64;
    let mut samples: Vec<f64> = (0..(settle + window + longest_lag) as i64)
        .map(|offset| {
            let index = read_start + offset;
            if index >= 0 { signal.get(index as usize).map_or(0.0, |&s| s as f64) } else { 0.0 }
        })
        .collect();
    if settle > 0 {
        low_pass(&mut samples, cutoff / sample_rate);
    }
    let samples = &samples[settle..];
    let difference = |lag: usize| -> f64 {
        samples[..window]
            .iter()
            .zip(&samples[lag..lag + window])
            .map(|(a, b)| (a - b) * (a - b))
            .sum()
    };

    // From the nearest whole lag, step towards the lower neighbour until both
    // neighbours are higher.
    let mut lag = nearest;
    let (mut left, mut middle, mut right) = (difference(lag - 1), difference(lag), difference(lag + 1));
    for _ in 0..longest_walk {
        if left < middle && left <= right && lag > 3 {
            lag -= 1;
            (right, middle) = (middle, left);
            left = difference(lag - 1);
        } else if right < middle {
            lag += 1;
            (left, middle) = (middle, right);
            right = difference(lag + 1);
        } else {
            break;
        }
    }
    if middle > left || middle > right {
        return coarse_hz;
    }
    let offset = super::parabola_minimum(left, middle, right);
    let refined = sample_rate / (lag as f64 + offset);
    let ratio = refined / coarse_hz as f64;
    if refined.is_finite() && ratio < LARGEST_CORRECTION && ratio > 1.0 / LARGEST_CORRECTION {
        refined as f32
    } else {
        coarse_hz
    }
}

/// Filter `samples` in place with a fourth-order Butterworth low-pass.
/// `cutoff` is a fraction of the sample rate. The filter is two second-order
/// sections, with the coefficients of the Audio EQ Cookbook (R. Bristow-Johnson).
fn low_pass(samples: &mut [f64], cutoff: f64) {
    // The quality factors of the two sections of a fourth-order Butterworth.
    for quality in [0.541_196_100_146_197, 1.306_562_964_876_376_6] {
        let omega = std::f64::consts::TAU * cutoff;
        let alpha = omega.sin() / (2.0 * quality);
        let cos = omega.cos();
        let a0 = 1.0 + alpha;
        let b0 = (1.0 - cos) / 2.0 / a0;
        let b1 = (1.0 - cos) / a0;
        let b2 = b0;
        let a1 = -2.0 * cos / a0;
        let a2 = (1.0 - alpha) / a0;
        let (mut x1, mut x2, mut y1, mut y2) = (0.0, 0.0, 0.0, 0.0);
        for sample in samples.iter_mut() {
            let x = *sample;
            let y = b0 * x + b1 * x1 + b2 * x2 - a1 * y1 - a2 * y2;
            (x2, x1, y2, y1) = (x1, x, y1, y);
            *sample = y;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rough_guess_moves_to_the_true_pitch() {
        let rate = 44_100.0;
        let hz = 311.13;
        let signal: Vec<f32> = (0..8820)
            .map(|i| {
                let phase = std::f64::consts::TAU * hz * i as f64 / rate;
                (phase.sin() + 0.5 * (2.0 * phase).sin() + 0.25 * (3.0 * phase).sin()) as f32
            })
            .collect();
        let refined = refine_hz(&signal, rate, 4410.0, 305.0);
        let cents = 1200.0 * (refined as f64 / hz).log2();
        assert!(cents.abs() < 1.0, "{cents} cents");
    }

    #[test]
    fn the_low_pass_keeps_low_tones_and_removes_high_ones() {
        let rate = 44_100.0;
        let level_after = |hz: f64| {
            let mut tone: Vec<f64> = (0..4410).map(|i| (std::f64::consts::TAU * hz * i as f64 / rate).sin()).collect();
            low_pass(&mut tone, 1000.0 / rate);
            tone[2205..].iter().fold(0.0f64, |peak, s| peak.max(s.abs()))
        };
        assert!((level_after(200.0) - 1.0).abs() < 0.01);
        assert!((level_after(1000.0) - std::f64::consts::FRAC_1_SQRT_2).abs() < 0.01);
        assert!(level_after(4000.0) < 0.01);
    }
}

//! Hann-weighted averages, the smoothing used by steps 3 and 4.

use crate::HOP_SECONDS;

/// The widest window that is built, in frames each side of the centre. It keeps
/// the cost of an absurd `glide` bounded.
const MAX_HALF_WIDTH_FRAMES: f64 = 1000.0;

/// Weights of a Hann window `width_seconds` wide, for the frames from `-k` to
/// `k` around the centre. They add up to 1. A window too narrow to reach the
/// next frame has one weight, `1.0`, so averaging with it changes nothing.
pub fn hann_weights(width_seconds: f64) -> Vec<f64> {
    if width_seconds.is_nan() {
        return vec![1.0];
    }
    let half_width = (width_seconds / 2.0 / HOP_SECONDS).min(MAX_HALF_WIDTH_FRAMES);
    if half_width <= 1.0 {
        return vec![1.0];
    }
    let reach = half_width.ceil() as i64 - 1;
    let weights: Vec<f64> =
        (-reach..=reach).map(|offset| 0.5 + 0.5 * (std::f64::consts::PI * offset as f64 / half_width).cos()).collect();
    let total: f64 = weights.iter().sum();
    weights.iter().map(|weight| weight / total).collect()
}

/// The average of `values` around every index, weighted by `weights`. Past
/// either end of `values`, the edge value is held.
pub fn average(values: &[f64], weights: &[f64]) -> Vec<f64> {
    let reach = (weights.len() / 2) as i64;
    let last = values.len() as i64 - 1;
    (0..values.len() as i64)
        .map(|centre| {
            weights
                .iter()
                .enumerate()
                .map(|(n, weight)| weight * values[(centre + n as i64 - reach).clamp(0, last) as usize])
                .sum()
        })
        .collect()
}

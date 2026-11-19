//! Loudness per frame.

use crate::HOP_SECONDS;

/// Length of the window the RMS is taken over, in seconds. It is centred on
/// the frame.
const WINDOW_SECONDS: f64 = 0.02;

/// RMS of the samples around every frame. Samples outside `signal` count as
/// zero, so the first and last frames are quieter when the take starts or ends
/// loud.
pub fn rms_per_frame(signal: &[f32], sample_rate: u32, frames: usize) -> Vec<f32> {
    let rate = sample_rate as f64;
    let window = ((rate * WINDOW_SECONDS).round() as usize).max(1);
    let mut running = Vec::with_capacity(signal.len() + 1);
    running.push(0.0f64);
    for &s in signal {
        running.push(running.last().copied().unwrap_or(0.0) + (s as f64) * (s as f64));
    }
    let sum_until = |index: i64| running[index.clamp(0, signal.len() as i64) as usize];
    (0..frames)
        .map(|frame| {
            let centre = frame as f64 * HOP_SECONDS * rate;
            let start = (centre - window as f64 / 2.0).round() as i64;
            let sum = (sum_until(start + window as i64) - sum_until(start)).max(0.0);
            (sum / window as f64).sqrt() as f32
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_full_scale_sine_has_an_rms_of_one_over_root_two() {
        let rate = 16_000;
        let sine: Vec<f32> =
            (0..rate).map(|i| (std::f64::consts::TAU * 200.0 * i as f64 / rate as f64).sin() as f32).collect();
        let energy = rms_per_frame(&sine, rate as u32, 201);
        assert!((energy[100] - std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-3);
    }
}

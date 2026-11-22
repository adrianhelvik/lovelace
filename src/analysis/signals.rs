//! Test signals with known answers: sines, white noise and pink noise.
//!
//! The analysis tests measure these signals and compare the result with the
//! value the signal was built to have. The noise is seeded, so every run
//! gives the same samples.

use rustfft::{num_complex::Complex, FftPlanner};
use std::f64::consts::PI;

/// A sine of `amplitude` (linear, 1.0 is full scale) at `hz`, starting at
/// `phase` radians.
pub fn sine(hz: f64, amplitude: f64, phase: f64, frames: usize, rate: u32) -> Vec<f32> {
    (0..frames)
        .map(|n| (amplitude * (2.0 * PI * hz * n as f64 / rate as f64 + phase).sin()) as f32)
        .collect()
}

/// Interleaved stereo sine with the same signal in both channels. The peak
/// is `peak_dbfs`.
pub fn stereo_sine(hz: f64, peak_dbfs: f64, seconds: f64, rate: u32) -> Vec<f32> {
    let frames = (seconds * rate as f64).round() as usize;
    let mono = sine(hz, 10f64.powf(peak_dbfs / 20.0), 0.0, frames, rate);
    interleave(&mono, &mono)
}

/// Interleaves a left and a right channel. The shorter one sets the length.
pub fn interleave(left: &[f32], right: &[f32]) -> Vec<f32> {
    left.iter().zip(right).flat_map(|(&l, &r)| [l, r]).collect()
}

/// A small, seeded random number generator (SplitMix64), so test noise is
/// the same on every run.
#[derive(Clone, Debug)]
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Self(seed)
    }

    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// A uniform value in `[0, 1)`.
    pub fn unit(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 / (1u64 << 53) as f64
    }
}

/// White noise with a flat spectrum: uniform values scaled so the RMS level
/// is `rms` (linear).
pub fn white_noise(frames: usize, rms: f64, seed: u64) -> Vec<f32> {
    let mut rng = Rng::new(seed);
    // A uniform value in [-1, 1) has an RMS of 1/sqrt(3).
    let scale = rms * 3f64.sqrt();
    (0..frames).map(|_| ((rng.unit() * 2.0 - 1.0) * scale) as f32).collect()
}

/// Noise with a power spectrum shaped by `power_at(hz)`, built in the
/// frequency domain: every bin gets the amplitude `sqrt(power_at(f))` and a
/// random phase, and an inverse FFT turns it into samples. The result loops
/// without a click and has an exact spectral shape. It is scaled so its RMS
/// level is `rms`.
pub fn shaped_noise(frames: usize, rate: u32, rms: f64, seed: u64, power_at: impl Fn(f64) -> f64) -> Vec<f32> {
    let n = frames.max(2);
    let mut rng = Rng::new(seed);
    let mut bins = vec![Complex::new(0.0f64, 0.0); n];
    let df = rate as f64 / n as f64;
    for k in 1..n.div_ceil(2) {
        let amplitude = power_at(k as f64 * df).max(0.0).sqrt();
        let angle = rng.unit() * 2.0 * PI;
        let value = Complex::from_polar(amplitude, angle);
        bins[k] = value;
        bins[n - k] = value.conj();
    }
    FftPlanner::new().plan_fft_inverse(n).process(&mut bins);
    let mean_square = bins.iter().map(|c| c.re * c.re).sum::<f64>() / n as f64;
    let scale = if mean_square > 0.0 { rms / mean_square.sqrt() } else { 0.0 };
    bins.iter().take(frames).map(|c| (c.re * scale) as f32).collect()
}

/// Pink noise: equal power in every octave, so its power per hertz falls by
/// 3.01 dB per octave. Content runs from 10 Hz up to the Nyquist frequency.
pub fn pink_noise(frames: usize, rate: u32, rms: f64, seed: u64) -> Vec<f32> {
    shaped_noise(frames, rate, rms, seed, |f| if f < 10.0 { 0.0 } else { 1.0 / f })
}

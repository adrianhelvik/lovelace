//! Pitch candidates for one frame: the first stage of pYIN.
//!
//! YIN (A. de Cheveigné and H. Kawahara, "YIN, a fundamental frequency
//! estimator for speech and music", JASA 2002) compares a window of the signal
//! with the same window moved later by a lag `τ`. The difference function
//!
//! ```text
//! d(τ) = Σ_j (x[j] - x[j + τ])²
//! ```
//!
//! is close to zero when `τ` is a period of the signal. The cumulative mean
//! normalised difference
//!
//! ```text
//! d'(τ) = d(τ) · τ / Σ_{k=1..τ} d(k)
//! ```
//!
//! divides by the running mean, so a dip has the same depth at any loudness.
//! YIN takes the first dip of `d'` that falls below one fixed threshold.
//!
//! pYIN (Mauch and Dixon 2014) replaces the fixed threshold with a prior over
//! 100 thresholds from 0.01 to 1.00, shaped like a beta distribution with mean
//! 0.15. Every threshold picks a dip by the YIN rule, and every dip collects
//! the prior weight of the thresholds that pick it. When no dip falls below a
//! threshold, the lowest dip receives that threshold's weight times 0.01. The
//! result is a few candidate pitches per frame, each with a probability. Their
//! sum is the chance that the frame is voiced.
//!
//! The difference function is computed from the energies and the
//! cross-correlation of the window, and the cross-correlation comes from one
//! forward and one inverse FFT.

use std::sync::Arc;

use rustfft::num_complex::Complex;
use rustfft::{Fft, FftPlanner};

use crate::{MAX_F0_HZ, MIN_F0_HZ};

/// One possible fundamental for a frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Candidate {
    pub hz: f32,
    /// Chance that this is the fundamental. The candidates of one frame sum to
    /// at most 1.
    pub probability: f32,
}

/// Length of the window that is compared with its moved copy, in seconds.
const WINDOW_SECONDS: f64 = 0.025;
/// Number of thresholds in the prior. Threshold `i` is `(i + 1) / 100`.
const THRESHOLD_COUNT: usize = 100;
/// Shape of the beta distribution over thresholds. Its mean is
/// `ALPHA / (ALPHA + BETA)`, which is 0.15.
const BETA_ALPHA: f64 = 2.0;
const BETA_BETA: f64 = 34.0 / 3.0;
/// Share of a threshold's weight that the lowest dip receives when no dip
/// falls below that threshold.
const NO_DIP_SHARE: f32 = 0.01;
/// Below this RMS, taken around the window's mean, a window counts as silence
/// and has no candidates. It is -100 dBFS.
const SILENT_RMS: f64 = 1e-5;

/// Finds the candidates of one frame after another at one sample rate. It keeps
/// the FFT plans and the buffers between frames.
pub struct CandidateFinder {
    rate: f64,
    /// Samples in the window that is compared.
    window: usize,
    /// Shortest and longest lag that can be a period, in samples.
    min_lag: usize,
    max_lag: usize,
    /// Samples read per frame: the window, the longest lag, and one more lag
    /// to tell whether the longest lag is a dip.
    span: usize,
    forward: Arc<dyn Fft<f32>>,
    inverse: Arc<dyn Fft<f32>>,
    threshold_weights: Vec<f32>,
    segment: Vec<f32>,
    spectrum: Vec<Complex<f32>>,
    product: Vec<Complex<f32>>,
    scratch: Vec<Complex<f32>>,
    normalised: Vec<f64>,
    dips: Vec<Dip>,
}

/// A local minimum of the normalised difference.
#[derive(Debug, Clone, Copy)]
struct Dip {
    lag: usize,
    depth: f64,
    probability: f32,
}

impl CandidateFinder {
    pub fn new(rate: f64) -> Self {
        let window = ((rate * WINDOW_SECONDS).round() as usize).max(1);
        let min_lag = ((rate / MAX_F0_HZ as f64).floor() as usize).max(2);
        let max_lag = (rate / MIN_F0_HZ as f64).ceil() as usize;
        let span = window + max_lag + 1;
        let fft_len = span.next_power_of_two();
        let mut planner = FftPlanner::new();
        let forward = planner.plan_fft_forward(fft_len);
        let inverse = planner.plan_fft_inverse(fft_len);
        let scratch_len = forward.get_inplace_scratch_len().max(inverse.get_inplace_scratch_len());
        Self {
            rate,
            window,
            min_lag,
            max_lag,
            span,
            forward,
            inverse,
            threshold_weights: threshold_weights(),
            segment: vec![0.0; span],
            spectrum: vec![Complex::default(); fft_len],
            product: vec![Complex::default(); fft_len],
            scratch: vec![Complex::default(); scratch_len],
            normalised: vec![0.0; max_lag + 2],
            dips: Vec::new(),
        }
    }

    /// Candidates for the frame centred on `centre`, a position in samples of
    /// `signal`. Samples outside `signal` count as zero.
    pub fn find(&mut self, signal: &[f32], centre: f64) -> Vec<Candidate> {
        if self.max_lag < self.min_lag + 2 {
            return Vec::new();
        }
        let start = (centre - self.span as f64 / 2.0).round() as i64;
        for (offset, sample) in self.segment.iter_mut().enumerate() {
            let index = start + offset as i64;
            *sample = if index >= 0 { signal.get(index as usize).copied().unwrap_or(0.0) } else { 0.0 };
        }
        if variance(&self.segment) < SILENT_RMS * SILENT_RMS {
            return Vec::new();
        }
        self.normalised_difference();
        self.find_dips();
        self.weigh_dips();
        self.dips
            .iter()
            .filter(|dip| dip.probability > 0.0)
            .map(|dip| {
                let lag = dip.lag as f64
                    + super::parabola_minimum(
                        self.normalised[dip.lag - 1],
                        self.normalised[dip.lag],
                        self.normalised[dip.lag + 1],
                    );
                Candidate { hz: (self.rate / lag) as f32, probability: dip.probability }
            })
            .collect()
    }

    /// Fill `normalised` with `d'(τ)` for `τ` in `0..=max_lag + 1`.
    fn normalised_difference(&mut self) {
        let correlation = self.cross_correlation();
        let window = self.window;

        // For every lag, the energy of the moved window comes from running sums
        // of squares.
        let mut running = Vec::with_capacity(self.span + 1);
        running.push(0.0f64);
        for &s in &self.segment {
            running.push(running.last().copied().unwrap_or(0.0) + (s as f64) * (s as f64));
        }
        let energy = |lag: usize| running[lag + window] - running[lag];
        let first_energy = energy(0);

        self.normalised[0] = 1.0;
        let mut sum = 0.0f64;
        for (lag, (normalised, &correlation)) in self.normalised.iter_mut().zip(&correlation).enumerate().skip(1) {
            let difference = (first_energy + energy(lag) - 2.0 * correlation as f64).max(0.0);
            sum += difference;
            *normalised = if sum > 0.0 { difference * lag as f64 / sum } else { 1.0 };
        }
    }

    /// `Σ_j a[j] · b[j + τ]` for every lag, where `a` is the first `window`
    /// samples of the segment and `b` the whole segment.
    ///
    /// Both real signals go into one complex FFT, `a` as the real part and `b`
    /// as the imaginary part. Their spectra are separated by the symmetry of a
    /// real signal's spectrum. The FFT is long enough that no lag wraps around.
    fn cross_correlation(&mut self) -> Vec<f32> {
        let len = self.spectrum.len();
        for (index, bin) in self.spectrum.iter_mut().enumerate() {
            let real = if index < self.window { self.segment[index] } else { 0.0 };
            let imaginary = self.segment.get(index).copied().unwrap_or(0.0);
            *bin = Complex::new(real, imaginary);
        }
        self.forward.process_with_scratch(&mut self.spectrum, &mut self.scratch);
        for k in 0..len {
            let here = self.spectrum[k];
            let mirror = self.spectrum[(len - k) % len].conj();
            let a = (here + mirror) * 0.5;
            let b = (here - mirror) * Complex::new(0.0, -0.5);
            self.product[k] = a.conj() * b;
        }
        self.inverse.process_with_scratch(&mut self.product, &mut self.scratch);
        let scale = 1.0 / len as f32;
        self.product[..self.normalised.len()].iter().map(|c| c.re * scale).collect()
    }

    /// Collect the local minima of `d'` between the shortest and longest lag,
    /// in order of lag.
    fn find_dips(&mut self) {
        self.dips.clear();
        let d = &self.normalised;
        for lag in self.min_lag.max(1)..=self.max_lag {
            if d[lag] < d[lag - 1] && d[lag] <= d[lag + 1] {
                self.dips.push(Dip { lag, depth: d[lag], probability: 0.0 });
            }
        }
    }

    /// Give every dip the prior weight of the thresholds that pick it.
    fn weigh_dips(&mut self) {
        let Some(lowest) = (0..self.dips.len()).min_by(|&a, &b| self.dips[a].depth.total_cmp(&self.dips[b].depth))
        else {
            return;
        };
        for (index, weight) in self.threshold_weights.iter().enumerate() {
            let threshold = (index + 1) as f64 / THRESHOLD_COUNT as f64;
            match self.dips.iter_mut().find(|dip| dip.depth < threshold) {
                Some(dip) => dip.probability += weight,
                None => self.dips[lowest].probability += weight * NO_DIP_SHARE,
            }
        }
    }
}

/// Mean square of `samples` around their mean. A constant offset has none, so
/// it counts as silence.
fn variance(samples: &[f32]) -> f64 {
    if samples.is_empty() {
        return 0.0;
    }
    let count = samples.len() as f64;
    let mean = samples.iter().map(|&s| s as f64).sum::<f64>() / count;
    samples.iter().map(|&s| (s as f64 - mean) * (s as f64 - mean)).sum::<f64>() / count
}

/// Prior weight of every threshold: a beta density at the threshold,
/// normalised so the weights sum to 1.
fn threshold_weights() -> Vec<f32> {
    let density: Vec<f64> = (1..=THRESHOLD_COUNT)
        .map(|i| {
            let s = i as f64 / THRESHOLD_COUNT as f64;
            s.powf(BETA_ALPHA - 1.0) * (1.0 - s).powf(BETA_BETA - 1.0)
        })
        .collect();
    let total: f64 = density.iter().sum();
    density.iter().map(|d| (d / total) as f32).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(hz: f64, rate: f64, seconds: f64) -> Vec<f32> {
        let count = (seconds * rate) as usize;
        (0..count).map(|i| (std::f64::consts::TAU * hz * i as f64 / rate).sin() as f32).collect()
    }

    #[test]
    fn the_threshold_weights_sum_to_one() {
        let total: f32 = threshold_weights().iter().sum();
        assert!((total - 1.0).abs() < 1e-5);
    }

    #[test]
    fn a_sine_gives_one_likely_candidate_at_its_frequency() {
        let rate = 22_050.0;
        let mut finder = CandidateFinder::new(rate);
        let candidates = finder.find(&sine(220.0, rate, 0.2), 0.1 * rate);
        let best = candidates.iter().max_by(|a, b| a.probability.total_cmp(&b.probability)).unwrap();
        assert!(best.probability > 0.9, "{candidates:?}");
        let cents = 1200.0 * (best.hz / 220.0).log2();
        assert!(cents.abs() < 5.0, "{cents} cents");
    }

    #[test]
    fn silence_gives_no_candidates() {
        let mut finder = CandidateFinder::new(16_000.0);
        assert!(finder.find(&[0.0; 4000], 2000.0).is_empty());
    }
}

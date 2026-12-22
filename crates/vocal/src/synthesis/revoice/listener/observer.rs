//! Fixed-window, 24 kHz microphone measurements for the physical controller.

use super::HOP;
use crate::synthesis::SAMPLE_RATE;
use rustfft::{num_complex::Complex64, Fft, FftPlanner};
use std::sync::Arc;

const FEATURES: usize = 99;
const RATE: f64 = SAMPLE_RATE as f64;
const HISTORY: usize = 8 * HOP;
const LONG_BANDS: usize = 64;
const SHORT_BANDS: usize = 32;
const BANDS: usize = LONG_BANDS + SHORT_BANDS;

#[derive(Clone, Copy)]
struct WindowSpec {
    length: usize,
    transform: usize,
    future: usize,
    bands: usize,
}

const LONG: WindowSpec = WindowSpec {
    length: HISTORY,
    transform: 1024,
    future: 2 * HOP,
    bands: LONG_BANDS,
};
const SHORT: WindowSpec = WindowSpec {
    length: 288,
    transform: 512,
    future: 144,
    bands: SHORT_BANDS,
};

struct Band {
    first: usize,
    weights: Box<[f64]>,
}

impl Band {
    fn new(axis: &[f64], center: f64, width: f64) -> Self {
        let first = axis.partition_point(|&x| x <= center - width);
        let last = axis.partition_point(|&x| x < center + width);
        let weights = axis[first..last]
            .iter()
            .map(|&x| (1. - ((x - center) / width).abs()).max(0.))
            .collect();
        Self { first, weights }
    }

    fn power(&self, spectrum: &[f64]) -> f64 {
        self.weights
            .iter()
            .zip(&spectrum[self.first..])
            .map(|(weight, power)| weight * power)
            .sum()
    }
}

struct Analysis {
    spec: WindowSpec,
    fft: Arc<dyn Fft<f64>>,
    work: Box<[Complex64]>,
    scratch: Box<[Complex64]>,
    power: Box<[f64]>,
    hann: Box<[f64]>,
    level_divisor: f64,
    filters: Box<[Band]>,
}

impl Analysis {
    fn new(spec: WindowSpec, planner: &mut FftPlanner<f64>) -> Self {
        let fft = planner.plan_fft_forward(spec.transform);
        let scratch = vec![Complex64::default(); fft.get_inplace_scratch_len()].into_boxed_slice();
        let work = vec![Complex64::default(); spec.transform].into_boxed_slice();
        let half = spec.transform / 2 + 1;
        let power = vec![0.; half].into_boxed_slice();
        let hann: Box<[f64]> = (0..spec.length)
            .map(|i| {
                0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / (spec.length - 1) as f64).cos()
            })
            .collect();
        let level_divisor = spec.transform as f64 * hann.iter().map(|x| x * x).sum::<f64>() * 0.5;
        let axis: Vec<_> = (0..half)
            .map(|i| {
                let hz = RATE * i as f64 / spec.transform as f64;
                (hz / 540.).ln_1p()
            })
            .collect();
        let low = (42.0f64 / 540.).ln_1p();
        let high = (10_100.0f64 / 540.).ln_1p();
        let spacing = (high - low) / (spec.bands - 1) as f64;
        let filters = (0..spec.bands)
            .map(|i| Band::new(&axis, low + i as f64 * spacing, 1.22 * spacing))
            .collect();
        Self {
            spec,
            fft,
            work,
            scratch,
            power,
            hann,
            level_divisor,
            filters,
        }
    }

    fn measure(&mut self, history: &[f32; HISTORY], oldest: usize, output: &mut [f32]) -> f64 {
        // Both windows are labeled by the same source center. The long
        // window ends at the newest sample; the short one ends 96 earlier.
        let length = self.spec.length;
        let offset = HISTORY - length - (LONG.future - self.spec.future);
        let start = (oldest + offset) % HISTORY;
        let split = length.min(HISTORY - start);
        let (left, right) = (&history[start..start + split], &history[..length - split]);
        let samples = left.iter().chain(right);
        let mean = samples.clone().map(|&x| f64::from(x)).sum::<f64>() / length as f64;
        for ((bin, &x), &taper) in self.work.iter_mut().zip(samples).zip(self.hann.iter()) {
            *bin = Complex64::new((f64::from(x) - mean) * taper, 0.);
        }
        self.work[length..].fill(Complex64::default());
        self.fft
            .process_with_scratch(&mut self.work, &mut self.scratch);

        let mut total = 0.;
        // NumPy rfft includes DC and Nyquist, with no one-sided doubling.
        for (power, bin) in self.power.iter_mut().zip(self.work.iter()) {
            let real = bin.re;
            let imag = bin.im;
            *power = real * real + imag * imag;
            total += *power;
        }
        let inverse = total.max(1.0e-12).recip();
        for (out, band) in output.iter_mut().zip(self.filters.iter()) {
            let relative = band.power(&self.power) * inverse;
            *out = ((10. * (1.0e-6 + relative).log10() + 26.) / 15.) as f32;
        }
        let level = 10. * (total / self.level_divisor + 1.0e-10).log10();
        (level + 36.) / 20.
    }
}

/// Two clock-aligned spectral windows, with zero microphone prehistory.
///
/// The first complete input hop warms the ring. The second produces frame
/// zero, then every subsequent hop produces one frame. The caller may
/// submit silence when input ends. There is no implicit flush or length.
pub(super) struct Observer {
    history: [f32; HISTORY],
    oldest: usize,
    warmed: bool,
    long: Analysis,
    short: Analysis,
}

impl Observer {
    /// Plan FFTs and allocate all scratch, power, and filter tables.
    pub(super) fn new() -> Self {
        let mut planner = FftPlanner::new();
        let long = Analysis::new(LONG, &mut planner);
        let short = Analysis::new(SHORT, &mut planner);
        Self {
            history: [0.; HISTORY],
            oldest: 0,
            warmed: false,
            long,
            short,
        }
    }

    /// Submit a 5 ms hop of normalized microphone samples. Finite input is
    /// clamped into [-1, 1]; nonfinite input is replaced with digital silence.
    pub(super) fn push(&mut self, microphone: &[f32; HOP]) -> Option<[f32; FEATURES]> {
        // HISTORY is a multiple of HOP, and the cursor advances in whole hops.
        let target = &mut self.history[self.oldest..self.oldest + HOP];
        for (sample, &x) in target.iter_mut().zip(microphone) {
            *sample = if x.is_finite() { x.clamp(-1., 1.) } else { 0. };
        }
        self.oldest = (self.oldest + HOP) % HISTORY;
        if !self.warmed {
            self.warmed = true;
            return None;
        }

        let mut output = [0.; FEATURES];
        let a = self
            .long
            .measure(&self.history, self.oldest, &mut output[..LONG_BANDS]);
        let b = self
            .short
            .measure(&self.history, self.oldest, &mut output[LONG_BANDS..BANDS]);
        // The difference uses unbounded levels, before feature clipping.
        output[BANDS] = a as f32;
        output[BANDS + 1] = b as f32;
        output[BANDS + 2] = (2. * (b - a)) as f32;
        for element in &mut output {
            *element = element.clamp(-3.5, 3.5);
        }
        Some(output)
    }
}

#[cfg(test)]
#[path = "observer_tests.rs"]
mod tests;

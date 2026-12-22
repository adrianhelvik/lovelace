//! The short-time normalized spectrum used by the physical correction.

use rustfft::{num_complex::Complex, Fft, FftPlanner};
use std::{f64::consts::TAU, sync::Arc};

use super::Timing;

pub(super) const MAX_FRAME: usize = Timing::Standard.correction_window();
pub(super) const BANDS: usize = 44;
pub(super) const FFT_SIZE: usize = 1024;
pub(super) const BINS: usize = FFT_SIZE / 2 + 1;
const RATE: f64 = super::RATE as f64;

#[derive(Clone, Copy)]
pub(super) struct Features {
    pub(super) shape: [f64; BANDS],
    pub(super) level: f64,
}

impl Features {
    pub(super) const ZERO: Self = Self {
        shape: [0.0; BANDS],
        level: 0.0,
    };
}

pub(super) struct Band {
    pub(super) first: usize,
    pub(super) weights: Box<[f64]>,
}

pub(super) fn center(i: usize) -> f64 {
    130.0 * (9330.0_f64 / 130.0).powf(i as f64 / (BANDS - 1) as f64)
}

pub(super) struct Spectrum {
    fft: Arc<dyn Fft<f64>>,
    scratch: Vec<Complex<f64>>,
    transform: [Complex<f64>; FFT_SIZE],
    hann: Box<[f64]>,
    pub(super) filters: [Band; BANDS],
    pub(super) power: [f64; BINS],
}

impl Spectrum {
    pub(super) fn new(timing: Timing) -> Self {
        let fft = FftPlanner::new().plan_fft_forward(FFT_SIZE);
        let scratch = vec![Complex::new(0.0, 0.0); fft.get_inplace_scratch_len()];
        let width = timing.correction_window();
        let hann = (0..width)
            .map(|i| 0.5 - 0.5 * (TAU * i as f64 / (width - 1) as f64).cos())
            .collect();
        let filters = std::array::from_fn(|i| {
            let center = center(i);
            let width = 63.0_f64.hypot(0.069 * center);
            let weight = |k| {
                let hz = k as f64 * RATE / FFT_SIZE as f64;
                (-0.5 * ((hz - center) / width).powi(2)).exp()
            };
            let normal = (0..BINS).map(weight).sum::<f64>();
            // The omitted tails contribute less than 1e-13 of any band's mass.
            let first = (0..BINS).find(|&k| weight(k) > normal * 1e-15).unwrap();
            let last = (first..BINS)
                .rfind(|&k| weight(k) > normal * 1e-15)
                .unwrap();
            let weights = (first..=last).map(|k| weight(k) / normal).collect();
            Band { first, weights }
        });
        Self {
            fft,
            scratch,
            transform: [Complex::new(0.0, 0.0); FFT_SIZE],
            hann,
            filters,
            power: [0.; BINS],
        }
    }

    pub(super) fn observe(&mut self, frame: &[f32]) -> Features {
        debug_assert_eq!(frame.len(), self.hann.len());
        let width = frame.len();
        let mean = (frame.iter().map(|&x| f64::from(x)).sum::<f64>() / width as f64) as f32;
        for (bin, (&value, weight)) in self
            .transform
            .iter_mut()
            .zip(frame.iter().zip(self.hann.iter()))
        {
            *bin = Complex::new(f64::from(value - mean) * weight, 0.0);
        }
        self.transform[width..].fill(Complex::new(0.0, 0.0));
        self.fft
            .process_with_scratch(&mut self.transform, &mut self.scratch);
        self.power = std::array::from_fn(|i| self.transform[i].norm_sqr());
        let energy = &self.power;
        let total = energy.iter().sum::<f64>() + 1e-10;
        let shape = std::array::from_fn(|i| {
            let filter = &self.filters[i];
            let band = filter
                .weights
                .iter()
                .zip(&energy[filter.first..])
                .map(|(w, e)| w * e)
                .sum::<f64>();
            10.0 * (band / total + 1e-6).log10()
        });
        let level = 10.0 * (total / (FFT_SIZE as f64 * 0.1875 * width as f64) + 1e-10).log10();
        Features { shape, level }
    }
}

//! Second-order filter sections for the mixing and mastering processors.
//!
//! [`Coeffs`] holds one section's coefficients, made with the formulas of the
//! Audio EQ Cookbook (Robert Bristow-Johnson). [`Section`] holds one channel's
//! memory and runs the section in transposed direct form II. The steep
//! filters, the crossovers and the detector filter of the compressor build on
//! these two.

use std::f64::consts::PI;

use crate::audio::graph::flush_tiny;
use crate::stdlib::filter::cutoff_for_rate;

/// The Q of a second-order Butterworth section: `1 / √2`.
pub const BUTTERWORTH_Q: f64 = std::f64::consts::FRAC_1_SQRT_2;

/// Coefficients of one second-order section, normalised so `a0 = 1`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Coeffs {
    pub b0: f64,
    pub b1: f64,
    pub b2: f64,
    pub a1: f64,
    pub a2: f64,
}

impl Coeffs {
    /// A section that passes the signal unchanged.
    pub const IDENTITY: Coeffs = Coeffs { b0: 1.0, b1: 0.0, b2: 0.0, a1: 0.0, a2: 0.0 };

    /// The angle and the `alpha` of the cookbook formulas for `freq` and `q`.
    fn omega_alpha(freq: f64, q: f64, sample_rate: f64) -> (f64, f64, f64) {
        let omega = 2.0 * PI * cutoff_for_rate(freq, sample_rate) / sample_rate;
        let alpha = omega.sin() / (2.0 * q.max(1e-3));
        (omega.cos(), alpha, 1.0 + alpha)
    }

    /// Low-pass section with cutoff `freq` and quality `q`.
    pub fn low_pass(freq: f64, q: f64, sample_rate: f64) -> Self {
        let (cos, alpha, a0) = Self::omega_alpha(freq, q, sample_rate);
        Coeffs {
            b0: (1.0 - cos) / 2.0 / a0,
            b1: (1.0 - cos) / a0,
            b2: (1.0 - cos) / 2.0 / a0,
            a1: -2.0 * cos / a0,
            a2: (1.0 - alpha) / a0,
        }
    }

    /// High-pass section with cutoff `freq` and quality `q`.
    pub fn high_pass(freq: f64, q: f64, sample_rate: f64) -> Self {
        let (cos, alpha, a0) = Self::omega_alpha(freq, q, sample_rate);
        Coeffs {
            b0: (1.0 + cos) / 2.0 / a0,
            b1: -(1.0 + cos) / a0,
            b2: (1.0 + cos) / 2.0 / a0,
            a1: -2.0 * cos / a0,
            a2: (1.0 - alpha) / a0,
        }
    }

    /// Bell (peaking) section: `gain_db` at `freq`, with width `q`. At 0 dB
    /// it passes the signal unchanged.
    pub fn peak(freq: f64, gain_db: f64, q: f64, sample_rate: f64) -> Self {
        let omega = 2.0 * PI * cutoff_for_rate(freq, sample_rate) / sample_rate;
        let a = 10f64.powf(gain_db / 40.0);
        let alpha = omega.sin() / (2.0 * q.max(0.1));
        let cos = omega.cos();
        let norm = 1.0 + alpha / a;
        Coeffs {
            b0: (1.0 + alpha * a) / norm,
            b1: -2.0 * cos / norm,
            b2: (1.0 - alpha * a) / norm,
            a1: -2.0 * cos / norm,
            a2: (1.0 - alpha / a) / norm,
        }
    }

    /// Low shelf section: `gain_db` below `freq`. `steepness` is the
    /// cookbook's shelf slope S, from 0.1 (a gentle step) to 1 (the steepest
    /// step without a bump). At 0 dB it passes the signal unchanged.
    pub fn low_shelf(freq: f64, gain_db: f64, steepness: f64, sample_rate: f64) -> Self {
        let (a, cos, root) = Self::shelf_terms(freq, gain_db, steepness, sample_rate);
        let a0 = a + 1.0 + (a - 1.0) * cos + root;
        Coeffs {
            b0: a * (a + 1.0 - (a - 1.0) * cos + root) / a0,
            b1: 2.0 * a * (a - 1.0 - (a + 1.0) * cos) / a0,
            b2: a * (a + 1.0 - (a - 1.0) * cos - root) / a0,
            a1: -2.0 * (a - 1.0 + (a + 1.0) * cos) / a0,
            a2: (a + 1.0 + (a - 1.0) * cos - root) / a0,
        }
    }

    /// High shelf section: `gain_db` above `freq`. See [`Coeffs::low_shelf`].
    pub fn high_shelf(freq: f64, gain_db: f64, steepness: f64, sample_rate: f64) -> Self {
        let (a, cos, root) = Self::shelf_terms(freq, gain_db, steepness, sample_rate);
        let a0 = a + 1.0 - (a - 1.0) * cos + root;
        Coeffs {
            b0: a * (a + 1.0 + (a - 1.0) * cos + root) / a0,
            b1: -2.0 * a * (a - 1.0 + (a + 1.0) * cos) / a0,
            b2: a * (a + 1.0 + (a - 1.0) * cos - root) / a0,
            a1: 2.0 * (a - 1.0 - (a + 1.0) * cos) / a0,
            a2: (a + 1.0 - (a - 1.0) * cos - root) / a0,
        }
    }

    /// The amplitude `A`, `cos ω` and `2 √A α` of the cookbook's shelf
    /// formulas.
    fn shelf_terms(freq: f64, gain_db: f64, steepness: f64, sample_rate: f64) -> (f64, f64, f64) {
        let omega = 2.0 * PI * cutoff_for_rate(freq, sample_rate) / sample_rate;
        let a = 10f64.powf(gain_db / 40.0);
        let s = steepness.clamp(0.1, 1.0);
        let alpha = omega.sin() / 2.0 * ((a + 1.0 / a) * (1.0 / s - 1.0) + 2.0).max(0.0).sqrt();
        (a, omega.cos(), 2.0 * a.sqrt() * alpha)
    }

    /// All-pass section centred on `freq`. With the Butterworth Q it has the
    /// phase of a Linkwitz-Riley crossover at `freq`: its low-pass and its
    /// high-pass add up to this section.
    pub fn all_pass(freq: f64, q: f64, sample_rate: f64) -> Self {
        let (cos, alpha, a0) = Self::omega_alpha(freq, q, sample_rate);
        Coeffs {
            b0: (1.0 - alpha) / a0,
            b1: -2.0 * cos / a0,
            b2: (1.0 + alpha) / a0,
            a1: -2.0 * cos / a0,
            a2: (1.0 - alpha) / a0,
        }
    }
}

/// One channel's memory of a second-order section.
#[derive(Debug, Clone, Copy, Default)]
pub struct Section {
    s1: f64,
    s2: f64,
}

impl Section {
    /// Filter one sample. The memory decays to zero, not to denormal numbers.
    #[inline(always)]
    pub fn run(&mut self, x: f64, c: &Coeffs) -> f64 {
        let y = c.b0 * x + self.s1;
        self.s1 = flush_tiny(c.b1 * x - c.a1 * y + self.s2);
        self.s2 = flush_tiny(c.b2 * x - c.a2 * y);
        y
    }

    pub fn clear(&mut self) {
        *self = Section::default();
    }
}

/// A fourth-order Linkwitz-Riley crossover for one channel: two Butterworth
/// low-pass sections and two Butterworth high-pass sections at one
/// frequency. The low and the high output are in phase at every frequency,
/// and they add up to the input passed through [`Coeffs::all_pass`] at the
/// same frequency, so their sum has a flat magnitude.
#[derive(Debug, Clone, Copy, Default)]
pub struct Crossover {
    low: [Section; 2],
    high: [Section; 2],
}

/// The coefficients a [`Crossover`] runs with.
#[derive(Debug, Clone, Copy)]
pub struct CrossoverCoeffs {
    pub low: Coeffs,
    pub high: Coeffs,
    pub all_pass: Coeffs,
}

impl CrossoverCoeffs {
    pub fn new(freq: f64, sample_rate: f64) -> Self {
        Self {
            low: Coeffs::low_pass(freq, BUTTERWORTH_Q, sample_rate),
            high: Coeffs::high_pass(freq, BUTTERWORTH_Q, sample_rate),
            all_pass: Coeffs::all_pass(freq, BUTTERWORTH_Q, sample_rate),
        }
    }
}

impl Crossover {
    /// Split one sample into its low and its high part.
    #[inline(always)]
    pub fn split(&mut self, x: f64, c: &CrossoverCoeffs) -> (f64, f64) {
        let low = self.low[0].run(x, &c.low);
        let low = self.low[1].run(low, &c.low);
        (low, self.high(x, c))
    }

    /// Only the high part of one sample.
    #[inline(always)]
    pub fn high(&mut self, x: f64, c: &CrossoverCoeffs) -> f64 {
        let high = self.high[0].run(x, &c.high);
        self.high[1].run(high, &c.high)
    }

    pub fn clear(&mut self) {
        *self = Crossover::default();
    }
}

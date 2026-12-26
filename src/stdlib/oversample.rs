//! Four-times oversampling for the true-peak limiter and the clipper.
//!
//! Both filters come from one prototype: a 129-tap low-pass at four times
//! the sample rate, a sinc with a Kaiser window (beta 8, about 80 dB of
//! stopband attenuation). Its centre tap sits 64 samples in, which is 16
//! samples at the base rate.
//!
//! [`Interpolator`] makes the three points between two input samples. Its
//! cutoff is the base Nyquist frequency, so every fourth tap of the sinc is
//! zero and the point on the input sample is the input itself, delayed by
//! [`Interpolator::DELAY`] frames. [`Decimator`] filters a four-times signal
//! back to the base rate with a cutoff of 20 kHz at 44.1 kHz, and delays it
//! by [`Decimator::DELAY`] frames.
//!
//! ITU-R BS.1770 measures true peak with four-times oversampling, and this is
//! the rate both filters run at.

use std::f64::consts::PI;
use std::sync::OnceLock;

/// Taps of the prototype filter.
const PROTOTYPE_TAPS: usize = 4 * PHASE_TAPS + 1;
/// Taps of each of the three in-between phases of the interpolator.
const PHASE_TAPS: usize = 32;
/// Kaiser window shape.
const KAISER_BETA: f64 = 8.0;

/// The modified Bessel function of the first kind, order zero, by its power
/// series.
fn bessel_i0(x: f64) -> f64 {
    let mut sum = 1.0;
    let mut term = 1.0;
    let half = x / 2.0;
    for k in 1..50 {
        term *= (half / k as f64) * (half / k as f64);
        sum += term;
        if term < sum * 1e-17 {
            break;
        }
    }
    sum
}

/// The prototype low-pass at four times the base rate. `cutoff` is a share
/// of the base Nyquist frequency.
fn prototype(cutoff: f64) -> [f64; PROTOTYPE_TAPS] {
    let mut h = [0.0; PROTOTYPE_TAPS];
    let centre = (PROTOTYPE_TAPS - 1) as f64 / 2.0;
    let norm = bessel_i0(KAISER_BETA);
    for (k, tap) in h.iter_mut().enumerate() {
        let t = (k as f64 - centre) / 4.0;
        let x = PI * t * cutoff;
        let sinc = if x.abs() < 1e-12 { 1.0 } else { x.sin() / x };
        let r = (k as f64 - centre) / centre;
        let window = bessel_i0(KAISER_BETA * (1.0 - r * r).max(0.0).sqrt()) / norm;
        *tap = cutoff * sinc * window;
    }
    h
}

/// The taps of the three in-between phases, each scaled to a sum of one so
/// a constant input stays constant.
struct InterpolatorTaps {
    phases: [[f64; PHASE_TAPS]; 3],
    /// The largest sum of the sizes of one phase's taps: no point can be
    /// larger than this times the largest input it reads.
    gain_bound: f64,
}

fn interpolator_taps() -> &'static InterpolatorTaps {
    static TAPS: OnceLock<InterpolatorTaps> = OnceLock::new();
    TAPS.get_or_init(|| {
        let h = prototype(1.0);
        let mut phases = [[0.0; PHASE_TAPS]; 3];
        for (p, phase) in phases.iter_mut().enumerate() {
            for (j, tap) in phase.iter_mut().enumerate() {
                *tap = h[p + 1 + 4 * j];
            }
            let sum: f64 = phase.iter().sum();
            for tap in phase.iter_mut() {
                *tap /= sum;
            }
        }
        let gain_bound = phases
            .iter()
            .map(|phase| phase.iter().map(|t| t.abs()).sum::<f64>())
            .fold(1.0, f64::max);
        InterpolatorTaps { phases, gain_bound }
    })
}

fn decimator_taps() -> &'static [f64; PROTOTYPE_TAPS] {
    static TAPS: OnceLock<[f64; PROTOTYPE_TAPS]> = OnceLock::new();
    TAPS.get_or_init(|| {
        let mut h = prototype(20000.0 / 22050.0);
        let sum: f64 = h.iter().sum();
        for tap in h.iter_mut() {
            *tap /= sum;
        }
        h
    })
}

/// Make sure both tap tables exist, so the first block does not compute
/// them. A processor calls this when it is made.
pub fn warm_up() {
    interpolator_taps();
    decimator_taps();
}

/// Four-times interpolation of one channel.
#[derive(Clone)]
pub struct Interpolator {
    /// The last 64 inputs, newest first from `pos`, stored twice so any
    /// [`PHASE_TAPS`] in a row are one slice.
    history: [f64; 128],
    pos: usize,
}

impl Default for Interpolator {
    fn default() -> Self {
        Self { history: [0.0; 128], pos: 0 }
    }
}

impl Interpolator {
    /// Frames between an input and the point that equals it.
    pub const DELAY: usize = PHASE_TAPS / 2;

    /// How many inputs the points of one push read.
    pub const SPAN: usize = PHASE_TAPS;

    /// No point is larger than this times the largest of the last
    /// [`Interpolator::SPAN`] inputs.
    pub fn gain_bound() -> f64 {
        interpolator_taps().gain_bound
    }

    /// Push one input without computing the points, for a caller that knows
    /// they are too small to matter.
    #[inline]
    pub fn push_only(&mut self, x: f64) {
        self.pos = (self.pos + 63) & 63;
        self.history[self.pos] = x;
        self.history[self.pos + 64] = x;
    }

    /// Push one input and return four points at four times the rate: the
    /// input from [`Interpolator::DELAY`] frames ago, then the three points
    /// after it, a quarter of a frame apart.
    #[inline]
    pub fn push(&mut self, x: f64) -> [f64; 4] {
        self.pos = (self.pos + 63) & 63;
        self.history[self.pos] = x;
        self.history[self.pos + 64] = x;
        let window = &self.history[self.pos..self.pos + PHASE_TAPS];
        let taps = interpolator_taps();
        // phases[0] and phases[2] are exact reversals of each other and
        // phases[1] is symmetric; pair mirrored samples and unroll 4-wide
        // so LLVM emits pipelined NEON f64 FMAs with half the loads.
        let p0 = &taps.phases[0];
        let p1 = &taps.phases[1];
        let mut s0a = 0.0;
        let mut s0b = 0.0;
        let mut s1a = 0.0;
        let mut s1b = 0.0;
        let mut s2a = 0.0;
        let mut s2b = 0.0;
        let mut j = 0;
        while j < PHASE_TAPS / 2 {
            let w_lo0 = window[j];
            let w_hi0 = window[PHASE_TAPS - 1 - j];
            let w_lo1 = window[j + 1];
            let w_hi1 = window[PHASE_TAPS - 2 - j];

            let t0_lo0 = p0[j];
            let t0_hi0 = p0[PHASE_TAPS - 1 - j];
            let t0_lo1 = p0[j + 1];
            let t0_hi1 = p0[PHASE_TAPS - 2 - j];

            s0a += t0_lo0 * w_lo0 + t0_hi0 * w_hi0;
            s0b += t0_lo1 * w_lo1 + t0_hi1 * w_hi1;
            s2a += t0_hi0 * w_lo0 + t0_lo0 * w_hi0;
            s2b += t0_hi1 * w_lo1 + t0_lo1 * w_hi1;
            s1a += p1[j] * (w_lo0 + w_hi0);
            s1b += p1[j + 1] * (w_lo1 + w_hi1);
            j += 2;
        }
        [window[Self::DELAY], s0a + s0b, s1a + s1b, s2a + s2b]
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// Take over the history of `other`.
    pub fn copy_from(&mut self, other: &Self) {
        self.history = other.history;
        self.pos = other.pos;
    }
}

/// Filter a four-times signal of one channel back to the base rate.
#[derive(Clone)]
pub struct Decimator {
    /// The last 256 four-times samples, newest first from `pos`, stored
    /// twice.
    history: Box<[f64; 512]>,
    pos: usize,
}

impl Default for Decimator {
    fn default() -> Self {
        Self { history: Box::new([0.0; 512]), pos: 0 }
    }
}

impl Decimator {
    /// Frames the filter delays the four-times signal at the base rate.
    pub const DELAY: usize = PHASE_TAPS / 2;

    /// Push the four points of one frame, oldest first, and return one
    /// output sample.
    #[inline]
    pub fn push(&mut self, points: [f64; 4]) -> f64 {
        for x in points {
            self.pos = (self.pos + 255) & 255;
            self.history[self.pos] = x;
            self.history[self.pos + 256] = x;
        }
        // The newest point is the last of the frame. The filter is centred
        // on the first point of the frame `DELAY` frames ago.
        let window = &self.history[self.pos + 3..self.pos + 3 + PROTOTYPE_TAPS];
        let mut sum = 0.0;
        for (tap, value) in decimator_taps().iter().zip(window) {
            sum += tap * value;
        }
        sum
    }

    pub fn clear(&mut self) {
        self.history.fill(0.0);
        self.pos = 0;
    }

    /// Take over the history of `other`, without allocating.
    pub fn copy_from(&mut self, other: &Self) {
        self.history.copy_from_slice(&other.history[..]);
        self.pos = other.pos;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_point_on_each_input_is_the_input_delayed() {
        let mut up = Interpolator::default();
        let input: Vec<f64> = (0..100).map(|i| ((i * 37) % 11) as f64 - 5.0).collect();
        for (n, &x) in input.iter().enumerate() {
            let points = up.push(x);
            let expected = if n >= Interpolator::DELAY { input[n - Interpolator::DELAY] } else { 0.0 };
            assert_eq!(points[0], expected);
        }
    }

    #[test]
    fn the_points_between_inputs_follow_a_slow_sine() {
        let mut up = Interpolator::default();
        let f = 0.01;
        let mut worst = 0.0f64;
        for n in 0..400 {
            let points = up.push((2.0 * PI * f * n as f64).sin());
            if n > 50 {
                for (p, &value) in points.iter().enumerate() {
                    let t = n as f64 - Interpolator::DELAY as f64 + p as f64 / 4.0;
                    worst = worst.max((value - (2.0 * PI * f * t).sin()).abs());
                }
            }
        }
        assert!(worst < 1e-4, "largest error {worst}");
    }

    #[test]
    fn up_then_down_is_a_delay_for_a_tone_below_20_khz() {
        let mut up = Interpolator::default();
        let mut down = Decimator::default();
        let f = 5000.0 / 44100.0;
        let mut worst = 0.0f64;
        let total = Interpolator::DELAY + Decimator::DELAY;
        for n in 0..2000 {
            let y = down.push(up.push((2.0 * PI * f * n as f64).sin()));
            if n > 200 {
                worst = worst.max((y - (2.0 * PI * f * (n - total) as f64).sin()).abs());
            }
        }
        assert!(worst < 2e-3, "largest error {worst}");
    }
}

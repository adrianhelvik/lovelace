//! Band-limited steps and corners for oscillators.
//!
//! A naive saw or square jumps from one value to another within one sample,
//! and a naive triangle turns a corner within one sample. Both contain partials
//! far above Nyquist, which fold back as aliases. A [`BandLimiter`] adds, at
//! every jump or corner, the difference between the ideal band-limited shape
//! and the naive one (Eli Brandt, "Hard Sync Without Aliasing", ICMC 2001;
//! Välimäki et al., "Antialiasing Oscillators in Subtractive Synthesis", IEEE
//! Signal Processing Magazine 2007).
//!
//! The band-limited step is the integral of a Blackman-Harris windowed sinc
//! that is `2 * ZERO_CROSSINGS` samples long. The window's stopband starts at
//! Nyquist, so a partial above Nyquist is 90 dB down before it folds. The
//! kernel is linear-phase, so the limiter delays the oscillator by
//! `ZERO_CROSSINGS` samples (0.7 ms at 44.1 kHz) and adds no DC.
//!
//! The kernel tables are built once per process.

use std::f64::consts::PI;
use std::sync::OnceLock;

/// Half the kernel length, in samples. The output is delayed by this much.
pub const ZERO_CROSSINGS: usize = 32;

/// Table points per sample.
const OVERSAMPLE: usize = 128;

/// Kernel length in samples.
const SPAN: usize = 2 * ZERO_CROSSINGS;

/// The ring buffer holds every sample a jump at the current time can touch.
const RING: usize = 128;
const MASK: usize = RING - 1;

/// Cutoff of the windowed sinc, in cycles per sample. The Blackman-Harris main
/// lobe is 4 bins wide on each side, so the stopband begins at
/// `CUTOFF + 4 / SPAN` = 0.5, Nyquist.
const CUTOFF: f64 = 0.5 - 4.0 / SPAN as f64;

/// Residuals of the band-limited shapes minus the ideal ones. Each is split
/// at the event: the `before` table is read for the samples before the jump
/// or corner, the `after` table for the samples after it. Both halves are
/// smooth, so linear interpolation between table points stays exact to
/// about 120 dB.
struct Tables {
    /// Band-limited step minus 0, at `t` from `-ZERO_CROSSINGS` to
    /// `ZERO_CROSSINGS` samples after the jump, `OVERSAMPLE` points per sample.
    step_before: Vec<f32>,
    /// Band-limited step minus 1.
    step_after: Vec<f32>,
    /// Band-limited ramp (the integral of the step) minus 0, for a corner
    /// whose slope changes by 1 per sample.
    ramp_before: Vec<f32>,
    /// Band-limited ramp minus `t`.
    ramp_after: Vec<f32>,
}

fn tables() -> &'static Tables {
    static TABLES: OnceLock<Tables> = OnceLock::new();
    TABLES.get_or_init(build_tables)
}

/// Build the kernel tables now, so the first note does not build them on the
/// audio thread. Oscillator constructors call this.
pub fn prepare() {
    let _ = tables();
}

fn build_tables() -> Tables {
    let points = SPAN * OVERSAMPLE + 1;
    let dt = 1.0 / OVERSAMPLE as f64;
    let time = |i: usize| i as f64 * dt - ZERO_CROSSINGS as f64;
    // Windowed sinc impulse, in samples.
    let kernel: Vec<f64> = (0..points)
        .map(|i| {
            let x = 2.0 * CUTOFF * time(i);
            let sinc = if x.abs() < 1e-12 { 1.0 } else { (PI * x).sin() / (PI * x) };
            let w = (i as f64) / (points - 1) as f64;
            let window = 0.35875 - 0.48829 * (2.0 * PI * w).cos() + 0.14128 * (4.0 * PI * w).cos()
                - 0.01168 * (6.0 * PI * w).cos();
            2.0 * CUTOFF * sinc * window
        })
        .collect();

    // Integrate with the trapezoid rule and scale so the step ends at 1.
    let mut step = vec![0.0f64; points];
    for i in 1..points {
        step[i] = step[i - 1] + 0.5 * (kernel[i - 1] + kernel[i]) * dt;
    }
    let total = step[points - 1];
    for v in &mut step {
        *v /= total;
    }

    // The step is symmetric around one half, so its integral over the kernel
    // is exactly ZERO_CROSSINGS. Remove the small drift the numeric
    // integration leaves.
    let mut ramp = vec![0.0f64; points];
    for i in 1..points {
        ramp[i] = ramp[i - 1] + 0.5 * (step[i - 1] + step[i]) * dt;
    }
    let drift = ramp[points - 1] - ZERO_CROSSINGS as f64;
    for (i, r) in ramp.iter_mut().enumerate() {
        *r -= drift * i as f64 / (points - 1) as f64;
    }

    Tables {
        step_before: step.iter().map(|&v| v as f32).collect(),
        step_after: step.iter().map(|&v| (v - 1.0) as f32).collect(),
        ramp_before: ramp.iter().map(|&v| v as f32).collect(),
        ramp_after: ramp.iter().enumerate().map(|(i, &v)| (v - time(i)) as f32).collect(),
    }
}

/// Turns a naive waveform into a band-limited one, sample by sample.
///
/// Each sample: [`push`](Self::push) the naive value, report every jump with
/// [`step`](Self::step) and every corner with [`corner`](Self::corner), then
/// [`pop`](Self::pop) the output, which is `ZERO_CROSSINGS` samples late.
#[derive(Clone)]
pub struct BandLimiter {
    ring: [f32; RING],
    /// Ring index of the current sample.
    now: usize,
}

impl Default for BandLimiter {
    fn default() -> Self {
        prepare();
        Self { ring: [0.0; RING], now: 0 }
    }
}

impl BandLimiter {
    pub fn new() -> Self {
        Self::default()
    }

    /// Silence the limiter and drop every pending correction.
    pub fn clear(&mut self) {
        self.ring = [0.0; RING];
    }

    /// Add the naive value of the current sample.
    #[inline]
    pub fn push(&mut self, naive: f32) {
        self.ring[self.now & MASK] += naive;
    }

    /// A jump of `height` at `ago` samples before the current sample
    /// (0 <= `ago` < 1). The naive values from the current sample on already
    /// include the jump.
    #[inline]
    pub fn step(&mut self, height: f32, ago: f64) {
        if height == 0.0 {
            return;
        }
        let t = tables();
        self.add(&t.step_before, &t.step_after, height, ago);
    }

    /// A corner where the slope changes by `slope_change` per sample, at `ago`
    /// samples before the current sample (0 <= `ago` < 1). The naive values
    /// from the current sample on already follow the new slope.
    #[inline]
    pub fn corner(&mut self, slope_change: f32, ago: f64) {
        if slope_change == 0.0 {
            return;
        }
        let t = tables();
        self.add(&t.ramp_before, &t.ramp_after, slope_change, ago);
    }

    #[inline]
    fn add(&mut self, before: &[f32], after: &[f32], scale: f32, ago: f64) {
        // The event happened at time `now - ago`, so sample `now + k` lies
        // `k + ago` samples after it, at table position
        // `(k + ZERO_CROSSINGS + ago) * OVERSAMPLE`. Samples from
        // `now - ZERO_CROSSINGS` to `now + ZERO_CROSSINGS - 1` are within the
        // kernel and not yet output. Every tap shares the same fraction
        // between table points.
        let pos = ago.clamp(0.0, 0.999_999) * OVERSAMPLE as f64;
        let offset = pos as usize;
        let frac = (pos - offset as f64) as f32;
        let first = self.now.wrapping_sub(ZERO_CROSSINGS);
        for j in 0..ZERO_CROSSINGS {
            let i = j * OVERSAMPLE + offset;
            let v = before[i] + (before[i + 1] - before[i]) * frac;
            self.ring[first.wrapping_add(j) & MASK] += scale * v;
        }
        for j in ZERO_CROSSINGS..SPAN {
            let i = j * OVERSAMPLE + offset;
            let v = after[i] + (after[i + 1] - after[i]) * frac;
            self.ring[first.wrapping_add(j) & MASK] += scale * v;
        }
    }

    /// Output the sample that is `ZERO_CROSSINGS` samples old and move to the
    /// next sample.
    #[inline]
    pub fn pop(&mut self) -> f32 {
        let slot = self.now.wrapping_sub(ZERO_CROSSINGS) & MASK;
        let out = self.ring[slot];
        self.ring[slot] = 0.0;
        self.now = self.now.wrapping_add(1);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_step_settles_to_its_height_after_the_kernel() {
        let mut limiter = BandLimiter::new();
        let mut out = Vec::new();
        for n in 0..200 {
            let naive = if n >= 50 { 1.0 } else { 0.0 };
            limiter.push(naive);
            if n == 50 {
                limiter.step(1.0, 0.25);
            }
            out.push(limiter.pop());
        }
        // Delayed by ZERO_CROSSINGS: before the kernel it is 0, after it 1.
        assert!(out[..50 + ZERO_CROSSINGS - ZERO_CROSSINGS].iter().all(|v| v.abs() < 1e-3));
        assert!(out[50 + 2 * ZERO_CROSSINGS..].iter().all(|v| (v - 1.0).abs() < 1e-3));
    }

    #[test]
    fn a_corner_settles_to_the_new_ramp() {
        let mut limiter = BandLimiter::new();
        let mut out = Vec::new();
        for n in 0..200 {
            let naive = if n >= 50 { (n - 50) as f32 * 0.01 } else { 0.0 };
            limiter.push(naive);
            if n == 50 {
                limiter.corner(0.01, 0.0);
            }
            out.push(limiter.pop());
        }
        let delayed = |n: usize| if n >= 50 + ZERO_CROSSINGS { (n - 50 - ZERO_CROSSINGS) as f32 * 0.01 } else { 0.0 };
        for (n, &got) in out.iter().enumerate().skip(50 + 2 * ZERO_CROSSINGS) {
            assert!((got - delayed(n)).abs() < 1e-4, "sample {n}: {got} vs {}", delayed(n));
        }
    }
}

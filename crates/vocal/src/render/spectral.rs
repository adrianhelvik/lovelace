//! Short overlapping spectra of the output, and the spectral envelope of each.
//!
//! The formant, breath and tension stages work on frames of about 40 ms, a
//! quarter frame apart, under a Hann window. A frame is changed in the
//! frequency domain, windowed again and added back. For a periodic Hann window
//! at a quarter-frame hop the squared windows sum to 1.5 at every sample, so
//! weighted overlap-add with that divisor returns an unchanged frame exactly.
//!
//! The spectral envelope of a voiced frame is read at its harmonics. For every
//! multiple of the frame's pitch, the tallest bin within half a harmonic
//! spacing gives the envelope there. A 40 ms frame resolves the harmonics of
//! every tracked pitch, so the tallest bin is the harmonic itself. Between
//! harmonics the envelope follows a straight line in decibels, which keeps a
//! formant peak as sharp as the harmonics show it.
//!
//! A frame without a pitch, such as a consonant or a breath, has no harmonics
//! to read. Its envelope is the power spectrum averaged over neighbouring
//! bins, a triangle [`SMOOTHING_HZ`] wide on each side. One frame of noise has
//! a ragged spectrum, and the average is what stays of it from frame to frame.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use rustfft::num_complex::Complex;
use rustfft::{Fft, FftPlanner};

use super::controls::Controls;

/// Seconds of one frame, rounded up to a power of two in samples.
const FRAME_SECONDS: f64 = 0.04;

/// Frames start a quarter frame apart.
const HOPS_PER_FRAME: usize = 4;

/// For a periodic Hann window at a quarter-frame hop, the squared windows of
/// overlapping frames sum to this at every sample.
const SQUARED_WINDOW_SUM: f32 = 1.5;

/// The envelope never falls further than this below its tallest harmonic, so
/// a ratio of two envelope values stays finite.
const ENVELOPE_FLOOR: f32 = 1e-6;

/// Width of each of the two box filters that smooth the power spectrum of a
/// frame without a pitch, in Hz. Together they make a triangle that reaches
/// this far on each side.
const SMOOTHING_HZ: f64 = 120.0;

/// Frame size, window and transforms for one sample rate.
pub(super) struct Frames {
    pub size: usize,
    pub hop: usize,
    window: Vec<f32>,
    forward: Arc<dyn Fft<f32>>,
    inverse: Arc<dyn Fft<f32>>,
    scratch_len: usize,
}

static FRAMES_CACHE: OnceLock<Mutex<HashMap<u32, Arc<Frames>>>> = OnceLock::new();

impl Frames {
    pub fn cached(sample_rate: u32) -> Arc<Self> {
        let cache = FRAMES_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
        if let Ok(guard) = cache.lock() {
            if let Some(frames) = guard.get(&sample_rate) {
                return Arc::clone(frames);
            }
        }
        let built = Arc::new(Self::new(sample_rate));
        if let Ok(mut guard) = cache.lock() {
            return Arc::clone(guard.entry(sample_rate).or_insert(built));
        }
        built
    }

    pub fn new(sample_rate: u32) -> Self {
        let size = ((FRAME_SECONDS * sample_rate as f64).ceil() as usize).next_power_of_two().clamp(64, 16_384);
        let window =
            (0..size).map(|i| (0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / size as f64).cos()) as f32).collect();
        let mut planner = FftPlanner::<f32>::new();
        let forward = planner.plan_fft_forward(size);
        let inverse = planner.plan_fft_inverse(size);
        let scratch_len = forward
            .get_inplace_scratch_len()
            .max(inverse.get_inplace_scratch_len());
        Self {
            size,
            hop: size / HOPS_PER_FRAME,
            window,
            forward,
            inverse,
            scratch_len,
        }
    }

    pub fn make_scratch(&self) -> Vec<Complex<f32>> {
        vec![Complex::default(); self.scratch_len]
    }

    /// The first sample of every frame. Frames start one frame minus one hop
    /// before the buffer, so every sample is covered by the same number of
    /// frames.
    pub fn starts(&self, length: usize) -> impl Iterator<Item = isize> {
        let first = -((self.size - self.hop) as isize);
        (first..length as isize).step_by(self.hop)
    }

    /// The samples of `signal` a frame starting at `start` covers.
    pub fn covered(&self, start: isize, length: usize) -> std::ops::Range<usize> {
        let from = start.max(0) as usize;
        let to = ((start + self.size as isize).max(0) as usize).min(length);
        from.min(to)..to
    }

    /// The windowed frame of `signal` starting at `start`, as the real part of
    /// `frame`. Samples outside the signal are silence.
    pub fn read(&self, signal: &[f32], start: isize, frame: &mut [Complex<f32>]) {
        if start >= 0 && (start as usize) + self.size <= signal.len() {
            let src = &signal[start as usize..start as usize + self.size];
            for ((dst, &x), &w) in frame.iter_mut().zip(src).zip(&self.window) {
                *dst = Complex::new(x * w, 0.0);
            }
            return;
        }
        for (i, value) in frame.iter_mut().enumerate() {
            let n = start + i as isize;
            let x = if n >= 0 && (n as usize) < signal.len() { signal[n as usize] } else { 0.0 };
            *value = Complex::new(x * self.window[i], 0.0);
        }
    }

    pub fn forward_with_scratch(&self, frame: &mut [Complex<f32>], scratch: &mut [Complex<f32>]) {
        self.forward.process_with_scratch(frame, scratch);
    }

    /// Turn a changed spectrum back into time, window it again, and add it to
    /// `output` from `start`, times `scale`.
    pub fn add_back_with_scratch(
        &self,
        frame: &mut [Complex<f32>],
        scratch: &mut [Complex<f32>],
        start: isize,
        output: &mut [f32],
        scale: f32,
    ) {
        self.inverse.process_with_scratch(frame, scratch);
        let scale = scale / (self.size as f32 * SQUARED_WINDOW_SUM);
        if start >= 0 && (start as usize) + self.size <= output.len() {
            let dst = &mut output[start as usize..start as usize + self.size];
            for ((out, value), &w) in dst.iter_mut().zip(frame.iter()).zip(&self.window) {
                *out += value.re * w * scale;
            }
            return;
        }
        for (i, value) in frame.iter().enumerate() {
            let n = start + i as isize;
            if n >= 0 && (n as usize) < output.len() {
                output[n as usize] += value.re * self.window[i] * scale;
            }
        }
    }

    /// The target pitch at the middle of a frame. When the middle is unvoiced,
    /// the target pitch nearest to it within a quarter frame.
    pub fn target_f0(&self, controls: &Controls, start: isize) -> f32 {
        let centre = start as f64 + 0.5 * self.size as f64;
        let step = self.hop as f64 / 4.0;
        for k in 0..=8 {
            let offset = (k / 2) as f64 * step * if k % 2 == 0 { 1.0 } else { -1.0 };
            let f0 = controls.target_f0(centre + offset);
            if f0 > 0.0 {
                return f0;
            }
        }
        0.0
    }
}

/// The magnitude envelope of a frame's spectrum, read at the harmonics of
/// `f0`. One value per bin from 0 Hz to Nyquist. All zero when the frame is
/// silent.
pub(super) fn harmonic_envelope(spectrum: &[Complex<f32>], f0: f32, sample_rate: u32) -> Vec<f32> {
    let bins = spectrum.len() / 2 + 1;
    let spacing = (f0 as f64 * spectrum.len() as f64 / sample_rate as f64).max(1.0);
    let mut points: Vec<(f64, f32)> = Vec::new();
    let mut harmonic = 1.0;
    while harmonic * spacing < (bins - 1) as f64 {
        let centre = harmonic * spacing;
        let low = (centre - 0.5 * spacing).round().max(0.0) as usize;
        let high = ((centre + 0.5 * spacing).round() as usize).min(bins - 1);
        let peak_sq = spectrum[low..=high]
            .iter()
            .map(|c| c.norm_sqr())
            .fold(0.0f32, f32::max);
        points.push((centre, peak_sq.sqrt()));
        harmonic += 1.0;
    }
    let tallest = points.iter().map(|p| p.1).fold(0.0f32, f32::max);
    if tallest <= 0.0 || !tallest.is_finite() {
        return vec![0.0; bins];
    }
    let floor = tallest * ENVELOPE_FLOOR;
    let logs: Vec<(f64, f32)> = points.iter().map(|&(bin, peak)| (bin, peak.max(floor).ln())).collect();

    // Before the first harmonic and after the last one the envelope holds.
    // Between two harmonics a straight line in decibels is a fixed ratio from
    // one bin to the next.
    let mut envelope = vec![points[0].1.max(floor); bins];
    for pair in logs.windows(2) {
        let ((x0, y0), (x1, y1)) = (pair[0], pair[1]);
        let first = x0.ceil() as usize;
        let last = (x1.ceil() as usize).min(bins);
        let slope = (y1 - y0) as f64 / (x1 - x0);
        let mut value = (y0 as f64 + slope * (first as f64 - x0)).exp();
        let ratio = slope.exp();
        for bin in &mut envelope[first.min(last)..last] {
            *bin = value as f32;
            value *= ratio;
        }
    }
    if let Some(&(x, y)) = logs.last() {
        let from = (x.ceil() as usize).min(bins);
        envelope[from..].fill(y.exp());
    }
    envelope
}

/// The magnitude envelope of a frame's spectrum by smoothing, for a frame
/// with no pitch. One value per bin from 0 Hz to Nyquist. All zero when the
/// frame is silent.
pub(super) fn smoothed_envelope(spectrum: &[Complex<f32>], sample_rate: u32) -> Vec<f32> {
    let bins = spectrum.len() / 2 + 1;
    let width = ((SMOOTHING_HZ * spectrum.len() as f64 / sample_rate as f64).round() as usize).max(1);
    let power: Vec<f64> = spectrum[..bins].iter().map(|c| c.norm_sqr() as f64).collect();
    let smoothed = box_average(&box_average(&power, width), width);
    let tallest = smoothed.iter().copied().fold(0.0f64, f64::max);
    if tallest <= 0.0 || !tallest.is_finite() {
        return vec![0.0; bins];
    }
    let floor = tallest * (ENVELOPE_FLOOR as f64).powi(2);
    smoothed.iter().map(|&p| p.max(floor).sqrt() as f32).collect()
}

/// The average of `values` over a centred window of `width` entries. Near the
/// ends, the window holds only the entries that exist.
fn box_average(values: &[f64], width: usize) -> Vec<f64> {
    let mut prefix = Vec::with_capacity(values.len() + 1);
    prefix.push(0.0);
    for &v in values {
        prefix.push(prefix.last().copied().unwrap_or(0.0) + v);
    }
    let half = width / 2;
    (0..values.len())
        .map(|n| {
            let low = n.saturating_sub(half);
            let high = (n + width - half).min(values.len());
            (prefix[high] - prefix[low]) / (high - low) as f64
        })
        .collect()
}

/// Apply a time-varying equalizer while keeping each frame's power. The
/// caller writes linear gains from DC to Nyquist and can bypass a frame.
pub(crate) fn equalize(
    audio: &mut [f32],
    sample_rate: u32,
    mut response: impl FnMut(usize, f32, &mut [f32]) -> bool,
) {
    let frames = Frames::cached(sample_rate);
    let bin_hz = sample_rate as f32 / frames.size as f32;
    let mut gains = vec![1.0; frames.size / 2 + 1];
    let mut spectrum = vec![Complex::default(); frames.size];
    let mut scratch = frames.make_scratch();
    let mut change = vec![0.0; audio.len()];
    for start in frames.starts(audio.len()) {
        let center = (start + (frames.size / 2) as isize).max(0) as usize;
        if !response(center.min(audio.len() - 1), bin_hz, &mut gains) {
            continue;
        }
        frames.read(audio, start, &mut spectrum);
        frames.forward_with_scratch(&mut spectrum, &mut scratch);
        let mut before = 0.0;
        let mut after = 0.0;
        for (value, &gain) in spectrum.iter().zip(&gains) {
            let power = value.norm_sqr();
            before += power;
            after += power * gain * gain;
        }
        let balance = ((before + 1e-12) / (after + 1e-12)).sqrt();
        for gain in &mut gains {
            *gain = *gain * balance - 1.0;
        }
        scale_bins(&mut spectrum, &gains);
        frames.add_back_with_scratch(&mut spectrum, &mut scratch, start, &mut change, 1.0);
    }
    for (sample, delta) in audio.iter_mut().zip(change) {
        *sample += delta;
    }
}

/// Multiply bin `k` of a full spectrum by `gains[k]`, for `k` from 0 Hz to
/// Nyquist, and its mirror bin by the same, so the frame stays real.
pub(super) fn scale_bins(spectrum: &mut [Complex<f32>], gains: &[f32]) {
    let size = spectrum.len();
    let half = size / 2;
    for (k, &gain) in gains.iter().enumerate().take(half + 1) {
        spectrum[k] *= gain;
        if k > 0 && k < half {
            spectrum[size - k] *= gain;
        }
    }
}

/// The envelope at a fractional bin, along a straight line between bins.
pub(super) fn envelope_at(envelope: &[f32], bin: f64) -> f32 {
    let Some(&last) = envelope.last() else {
        return 0.0;
    };
    if bin >= (envelope.len() - 1) as f64 {
        return last;
    }
    let below = bin.max(0.0).floor() as usize;
    let fraction = (bin.max(0.0) - below as f64) as f32;
    envelope[below] + (envelope[below + 1] - envelope[below]) * fraction
}

//! Measurements the render tests check against.

use std::f64::consts::TAU;

/// Signal-to-error ratio of `output` against `reference`, in dB.
pub fn signal_to_error_db(reference: &[f32], output: &[f32]) -> f64 {
    assert_eq!(reference.len(), output.len());
    let signal: f64 = reference.iter().map(|&x| (x as f64).powi(2)).sum();
    let error: f64 = reference.iter().zip(output).map(|(&r, &o)| (r as f64 - o as f64).powi(2)).sum();
    10.0 * (signal / error).log10()
}

/// The largest difference between two neighbouring samples.
pub fn largest_step(signal: &[f32]) -> f32 {
    signal.windows(2).map(|p| (p[1] - p[0]).abs()).fold(0.0, f32::max)
}

pub fn rms(signal: &[f32]) -> f64 {
    (signal.iter().map(|&x| (x as f64).powi(2)).sum::<f64>() / signal.len().max(1) as f64).sqrt()
}

/// `20 log10(a / b)`.
pub fn db(a: f64, b: f64) -> f64 {
    20.0 * (a / b).log10()
}

/// The distance from `from` to `to` in cents.
pub fn cents(from: f64, to: f64) -> f64 {
    1200.0 * (to / from).log2()
}

fn hann(length: usize) -> Vec<f64> {
    (0..length).map(|i| 0.5 - 0.5 * (TAU * (i as f64 + 0.5) / length as f64).cos()).collect()
}

/// The cosine and sine amplitudes at `hz` under `window`.
fn projection(signal: &[f32], window: &[f64], sample_rate: u32, hz: f64) -> (f64, f64) {
    let step = TAU * hz / sample_rate as f64;
    let (step_cos, step_sin) = (step.cos(), step.sin());
    let (mut c, mut s) = (1.0f64, 0.0f64);
    let (mut sum_cos, mut sum_sin, mut total) = (0.0, 0.0, 0.0);
    for (&x, &w) in signal.iter().zip(window) {
        sum_cos += w * x as f64 * c;
        sum_sin += w * x as f64 * s;
        total += w;
        (c, s) = (c * step_cos - s * step_sin, c * step_sin + s * step_cos);
    }
    (2.0 * sum_cos / total, 2.0 * sum_sin / total)
}

/// The amplitudes of harmonics 1, 2, 3… of `f0` up to `highest_hz`.
pub fn harmonic_levels(signal: &[f32], sample_rate: u32, f0: f64, highest_hz: f64) -> Vec<f64> {
    let window = hann(signal.len());
    (1..)
        .map(|h| h as f64 * f0)
        .take_while(|&hz| hz <= highest_hz)
        .map(|hz| {
            let (a, b) = projection(signal, &window, sample_rate, hz);
            a.hypot(b)
        })
        .collect()
}

/// Harmonics-to-noise ratio in dB for a steady stretch at a known `f0`. The
/// harmonic part is rebuilt from the projection on every harmonic, and the
/// noise is what remains.
pub fn harmonics_to_noise_db(signal: &[f32], sample_rate: u32, f0: f64) -> f64 {
    let window = hann(signal.len());
    let highest = 0.45 * sample_rate as f64;
    let mut harmonic = vec![0.0f64; signal.len()];
    let mut h = 1.0;
    while h * f0 < highest {
        let hz = h * f0;
        let (a, b) = projection(signal, &window, sample_rate, hz);
        let step = TAU * hz / sample_rate as f64;
        for (n, value) in harmonic.iter_mut().enumerate() {
            let phase = step * n as f64;
            *value += a * phase.cos() + b * phase.sin();
        }
        h += 1.0;
    }
    let mut harmonic_energy = 0.0;
    let mut noise_energy = 0.0;
    for ((&x, &p), &w) in signal.iter().zip(&harmonic).zip(&window) {
        harmonic_energy += w * p * p;
        noise_energy += w * (x as f64 - p).powi(2);
    }
    10.0 * (harmonic_energy / noise_energy).log10()
}

/// Normalised autocorrelation of `signal` at `lag`.
fn autocorrelation(signal: &[f32], lag: usize) -> f64 {
    if lag >= signal.len() {
        return 0.0;
    }
    let (mut cross, mut a, mut b) = (0.0f64, 0.0f64, 0.0f64);
    for i in 0..signal.len() - lag {
        let (x, y) = (signal[i] as f64, signal[i + lag] as f64);
        cross += x * y;
        a += x * x;
        b += y * y;
    }
    if a <= 0.0 || b <= 0.0 {
        0.0
    } else {
        cross / (a * b).sqrt()
    }
}

/// The lag range of tracked pitches, 1200 Hz down to 60 Hz.
fn lag_range(signal: &[f32], sample_rate: u32) -> (usize, usize) {
    let shortest = (sample_rate as f64 / 1200.0).floor().max(2.0) as usize;
    let longest = ((sample_rate as f64 / 60.0).ceil() as usize).min(signal.len() / 2);
    (shortest, longest)
}

/// The tallest local maximum of the normalised autocorrelation in the lag
/// range of tracked pitches, and its lag. A clearly pitched voice gives about
/// 0.9 or more.
pub fn pitch_strength(signal: &[f32], sample_rate: u32) -> (f64, usize) {
    let (shortest, longest) = lag_range(signal, sample_rate);
    let values: Vec<f64> = (shortest - 1..=longest + 1).map(|lag| autocorrelation(signal, lag)).collect();
    let mut best = (f64::MIN, 0);
    for i in 1..values.len() - 1 {
        if values[i] >= values[i - 1] && values[i] >= values[i + 1] && values[i] > best.0 {
            best = (values[i], shortest - 1 + i);
        }
    }
    best
}

/// The pitch of a steady stretch in Hz, by autocorrelation. The first peak
/// within 10 percent of the tallest gives the period, and the peak at the
/// largest multiple of it that fits a third of the stretch refines it.
pub fn pitch_hz(signal: &[f32], sample_rate: u32) -> f64 {
    let (shortest, longest) = lag_range(signal, sample_rate);
    let values: Vec<f64> = (shortest - 1..=longest + 1).map(|lag| autocorrelation(signal, lag)).collect();
    let tallest = values.iter().copied().fold(f64::MIN, f64::max);
    let mut period = 0.0;
    for i in 1..values.len() - 1 {
        if values[i] >= 0.9 * tallest && values[i] >= values[i - 1] && values[i] >= values[i + 1] {
            period = (shortest - 1 + i) as f64 + vertex(values[i - 1], values[i], values[i + 1]);
            break;
        }
    }
    if period <= 0.0 {
        return 0.0;
    }
    let multiple = ((signal.len() as f64 / 3.0) / period).floor().clamp(1.0, 40.0);
    let guess = (period * multiple).round() as usize;
    let mut best = (f64::MIN, guess);
    for lag in guess.saturating_sub(3).max(1)..=guess + 3 {
        let value = autocorrelation(signal, lag);
        if value > best.0 {
            best = (value, lag);
        }
    }
    let lag = best.1;
    let refined = lag as f64
        + vertex(autocorrelation(signal, lag - 1), autocorrelation(signal, lag), autocorrelation(signal, lag + 1));
    sample_rate as f64 * multiple / refined
}

/// The offset of the vertex of the parabola through three equally spaced
/// values, relative to the middle one.
fn vertex(left: f64, middle: f64, right: f64) -> f64 {
    let curvature = left - 2.0 * middle + right;
    if curvature >= 0.0 {
        0.0
    } else {
        (0.5 * (left - right) / curvature).clamp(-0.5, 0.5)
    }
}

/// The first two formant peaks, in Hz, from the levels of harmonics 1, 2, 3…
/// of `f0`.
///
/// The levels are tilted up by 12 dB per octave first, which undoes the fall of
/// the synthetic singer's glottal source, so that the peaks of the vocal tract
/// stand out. The two tallest local maxima are the formants. A parabola through
/// each maximum and its two neighbours places it between harmonics.
pub fn formant_peaks(levels: &[f64], f0: f64) -> Option<(f64, f64)> {
    let tilted: Vec<f64> = levels
        .iter()
        .enumerate()
        .map(|(i, &a)| 20.0 * a.max(1e-12).log10() + 12.0 * ((i + 1) as f64 * f0 / 100.0).log2())
        .collect();
    let mut maxima: Vec<(f64, f64)> = (1..tilted.len().saturating_sub(1))
        .filter(|&i| tilted[i] > tilted[i - 1] && tilted[i] >= tilted[i + 1])
        .map(|i| {
            let harmonic = (i + 1) as f64 + vertex(tilted[i - 1], tilted[i], tilted[i + 1]);
            (tilted[i], harmonic * f0)
        })
        .collect();
    maxima.sort_by(|a, b| b.0.total_cmp(&a.0));
    let (&(_, first), &(_, second)) = (maxima.first()?, maxima.get(1)?);
    Some((first.min(second), first.max(second)))
}

/// The power spectrum of `signal`, averaged over Hann-windowed frames of 4096
/// samples a quarter frame apart. One value per bin from 0 Hz to Nyquist, and
/// the width of a bin in Hz.
pub fn average_power(signal: &[f32], sample_rate: u32) -> (Vec<f64>, f64) {
    use rustfft::{num_complex::Complex, FftPlanner};
    let size = 4096;
    let fft = FftPlanner::new().plan_fft_forward(size);
    let window = hann(size);
    let mut power = vec![0.0f64; size / 2 + 1];
    let mut frame = vec![Complex::new(0.0f64, 0.0); size];
    let mut start = 0;
    while start + size <= signal.len() {
        for (i, value) in frame.iter_mut().enumerate() {
            *value = Complex::new(signal[start + i] as f64 * window[i], 0.0);
        }
        fft.process(&mut frame);
        for (p, c) in power.iter_mut().zip(&frame) {
            *p += c.norm_sqr();
        }
        start += size / 4;
    }
    (power, sample_rate as f64 / size as f64)
}

/// The peaks of an averaged power spectrum below `highest_hz` that rise at
/// least [`PEAK_PROMINENCE_DB`] above the valleys on both sides, in Hz, from
/// low to high. Of those, the `count` tallest are kept. The spectrum is first
/// averaged over 100 Hz, so the ragged detail of noise does not count as a
/// peak. A parabola through each maximum in decibels places it between bins.
pub fn spectral_peaks(power: &[f64], bin_hz: f64, highest_hz: f64, count: usize) -> Vec<f64> {
    let reach = (50.0 / bin_hz).round() as usize;
    let last = ((highest_hz / bin_hz) as usize).min(power.len() - 1);
    let smoothed: Vec<f64> = (0..=last)
        .map(|k| {
            let (low, high) = (k.saturating_sub(reach), (k + reach).min(power.len() - 1));
            10.0 * (power[low..=high].iter().sum::<f64>() / (high + 1 - low) as f64).max(1e-30).log10()
        })
        .collect();
    // The deepest point between a maximum and the next higher point on one
    // side, or the end of the spectrum.
    let valley = |k: usize, side: &mut dyn Iterator<Item = usize>| -> f64 {
        let mut deepest = smoothed[k];
        for i in side {
            if smoothed[i] > smoothed[k] {
                break;
            }
            deepest = deepest.min(smoothed[i]);
        }
        deepest
    };
    let mut maxima: Vec<(f64, f64)> = (1..smoothed.len().saturating_sub(1))
        .filter(|&k| smoothed[k] > smoothed[k - 1] && smoothed[k] >= smoothed[k + 1])
        .filter(|&k| {
            let higher_valley = valley(k, &mut (0..k).rev()).max(valley(k, &mut (k + 1..smoothed.len())));
            smoothed[k] - higher_valley >= PEAK_PROMINENCE_DB
        })
        .map(|k| (smoothed[k], (k as f64 + vertex(smoothed[k - 1], smoothed[k], smoothed[k + 1])) * bin_hz))
        .collect();
    maxima.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut peaks: Vec<f64> = maxima.iter().take(count).map(|m| m.1).collect();
    peaks.sort_by(f64::total_cmp);
    peaks
}

/// How far a spectral peak must rise above the valleys on both sides, in dB.
pub const PEAK_PROMINENCE_DB: f64 = 3.0;

/// The slope of `levels_db` against the octave of `hz`, by least squares, in
/// dB per octave.
pub fn slope_db_per_octave(hz: &[f64], levels_db: &[f64]) -> f64 {
    let x: Vec<f64> = hz.iter().map(|f| f.log2()).collect();
    let count = x.len() as f64;
    let (mean_x, mean_y) = (x.iter().sum::<f64>() / count, levels_db.iter().sum::<f64>() / count);
    let covariance: f64 = x.iter().zip(levels_db).map(|(a, b)| (a - mean_x) * (b - mean_y)).sum();
    let variance: f64 = x.iter().map(|a| (a - mean_x).powi(2)).sum();
    covariance / variance
}

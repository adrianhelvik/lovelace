//! Measurements of a real take before and after the engine, for the render
//! example. A real voice has no ground truth, so every number compares the
//! output with the plan or with the input.

use rustfft::num_complex::Complex;
use rustfft::FftPlanner;

use lovelace_vocal::HOP_SECONDS;

/// Seconds of one spectrum frame, rounded up to a power of two in samples.
const FRAME_SECONDS: f64 = 0.04;

/// The envelopes are read on a grid of this many points per octave.
const POINTS_PER_OCTAVE: f64 = 192.0;

/// The grid runs from here to [`GRID_HIGHEST_HZ`].
const GRID_LOWEST_HZ: f64 = 150.0;
const GRID_HIGHEST_HZ: f64 = 5600.0;

/// The fit compares the envelopes in this range of the output.
const FIT_LOWEST_HZ: f64 = 300.0;
const FIT_HIGHEST_HZ: f64 = 3500.0;

/// The fit tries scales up to half an octave each way.
const LARGEST_SCALE_OCTAVES: f64 = 0.5;

/// Unvoiced frames quieter than this below the loudest frame are silence.
const SILENCE_DB: f64 = 35.0;

/// Half the width of the average over neighbouring bins for an unvoiced
/// frame's envelope, in Hz.
const UNVOICED_SMOOTHING_HZ: f64 = 100.0;

/// The pitch tracked in the output against the plan's target pitch.
pub struct PitchError {
    /// Frames the plan calls voiced.
    pub planned: usize,
    /// Of those, frames where the output is tracked as voiced too.
    pub tracked: usize,
    /// Median and 95th percentile of the distance, in cents.
    pub median_cents: f64,
    pub p95_cents: f64,
    /// Frames more than half an octave off, which are octave errors of the
    /// tracker or of the render.
    pub octave_errors: usize,
}

pub fn pitch_error(target: &[f32], tracked: &[f32]) -> PitchError {
    let planned = target.iter().filter(|&&f| f > 0.0).count();
    let mut cents: Vec<f64> = target
        .iter()
        .zip(tracked)
        .filter(|(&t, &o)| t > 0.0 && o > 0.0)
        .map(|(&t, &o)| (1200.0 * (o as f64 / t as f64).log2()).abs())
        .collect();
    cents.sort_by(f64::total_cmp);
    let at = |fraction: f64| cents.get(((cents.len().max(1) - 1) as f64 * fraction).round() as usize).copied().unwrap_or(f64::NAN);
    PitchError {
        planned,
        tracked: cents.len(),
        median_cents: at(0.5),
        p95_cents: at(0.95),
        octave_errors: cents.iter().filter(|&&c| c > 600.0).count(),
    }
}

/// How far the formants moved between two takes, as the frequency scale that
/// best maps the input's average envelope onto the output's.
pub struct EnvelopeShift {
    pub frames: usize,
    /// The best scale, and the RMS distance between the envelopes at it, in dB.
    pub scale: f64,
    pub residual_db: f64,
    /// The RMS distance at scale 1, for comparison.
    pub unscaled_residual_db: f64,
}

/// Which frames an envelope average reads, and how it reads each one.
#[derive(Clone, Copy, PartialEq)]
pub enum Frames {
    /// Frames voiced in the input and in the plan. The input envelope is read
    /// at the harmonics of the tracked pitch, the output at those of the plan.
    Voiced,
    /// Frames the tracker calls unvoiced that are not silence. The envelope is
    /// the spectrum averaged over neighbouring bins.
    Unvoiced,
}

/// The scale between the average envelope of `input` and of `output` over
/// `kind` frames.
///
/// Each average is the mean in dB over the frames. The fit tries every scale
/// on the grid and, for each, removes the best level offset and the best tilt
/// in dB per octave, since breath and tension change level and tilt but not the
/// formant positions. The scale with the smallest remaining distance wins.
pub fn envelope_shift(input: &[f32], output: &[f32], rate: u32, sung: &[f32], target: &[f32], kind: Frames) -> EnvelopeShift {
    let size = ((FRAME_SECONDS * rate as f64).ceil() as usize).next_power_of_two();
    let fft = FftPlanner::<f64>::new().plan_fft_forward(size);
    let window: Vec<f64> = (0..size).map(|i| 0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / size as f64).cos()).collect();
    let grid: Vec<f64> = grid();
    let bin_hz = rate as f64 / size as f64;

    let centre = |frame: usize| (frame as f64 * HOP_SECONDS * rate as f64) as isize;
    let loudest = (0..sung.len()).map(|i| frame_rms(input, centre(i), size)).fold(0.0f64, f64::max);
    let chosen: Vec<usize> = (0..sung.len().min(target.len()))
        .filter(|&i| match kind {
            Frames::Voiced => sung[i] > 0.0 && target[i] > 0.0,
            Frames::Unvoiced => sung[i] <= 0.0 && frame_rms(input, centre(i), size) > loudest * 10f64.powf(-SILENCE_DB / 20.0),
        })
        .collect();

    let mut sums = [vec![0.0f64; grid.len()], vec![0.0f64; grid.len()]];
    let mut spectrum = vec![Complex::new(0.0f64, 0.0); size];
    for &i in &chosen {
        for (which, (signal, f0)) in [(input, sung[i]), (output, target[i])].into_iter().enumerate() {
            let start = centre(i) - size as isize / 2;
            for (k, value) in spectrum.iter_mut().enumerate() {
                let n = start + k as isize;
                let x = if n >= 0 && (n as usize) < signal.len() { signal[n as usize] as f64 } else { 0.0 };
                *value = Complex::new(x * window[k], 0.0);
            }
            fft.process(&mut spectrum);
            let magnitudes: Vec<f64> = spectrum[..size / 2 + 1].iter().map(|c| c.norm()).collect();
            let envelope = match kind {
                Frames::Voiced => harmonic_envelope_db(&magnitudes, f0 as f64 / bin_hz, &grid, bin_hz),
                Frames::Unvoiced => smoothed_envelope_db(&magnitudes, &grid, bin_hz),
            };
            for (sum, value) in sums[which].iter_mut().zip(envelope) {
                *sum += value;
            }
        }
    }
    let count = chosen.len().max(1) as f64;
    let [before, after] = sums.map(|s| s.into_iter().map(|v| v / count).collect::<Vec<f64>>());

    let fit = |shift: isize| residual_db(&before, &after, &grid, shift);
    let largest = (LARGEST_SCALE_OCTAVES * POINTS_PER_OCTAVE) as isize;
    let best = (-largest..=largest).min_by(|&a, &b| fit(a).total_cmp(&fit(b))).unwrap_or(0);
    EnvelopeShift {
        frames: chosen.len(),
        scale: 2f64.powf(best as f64 / POINTS_PER_OCTAVE),
        residual_db: fit(best),
        unscaled_residual_db: fit(0),
    }
}

fn grid() -> Vec<f64> {
    let octaves = (GRID_HIGHEST_HZ / GRID_LOWEST_HZ).log2();
    (0..=(octaves * POINTS_PER_OCTAVE) as usize).map(|k| GRID_LOWEST_HZ * 2f64.powf(k as f64 / POINTS_PER_OCTAVE)).collect()
}

fn frame_rms(signal: &[f32], centre: isize, size: usize) -> f64 {
    let from = (centre - size as isize / 2).max(0) as usize;
    let to = ((centre + size as isize / 2).max(0) as usize).min(signal.len());
    if to <= from {
        return 0.0;
    }
    (signal[from..to].iter().map(|&x| (x as f64).powi(2)).sum::<f64>() / (to - from) as f64).sqrt()
}

/// The envelope in dB on `grid`, from the tallest bin near every harmonic of a
/// pitch `spacing` bins apart, along straight lines in dB between harmonics.
fn harmonic_envelope_db(magnitudes: &[f64], spacing: f64, grid: &[f64], bin_hz: f64) -> Vec<f64> {
    let mut points: Vec<(f64, f64)> = Vec::new();
    let mut harmonic = 1.0;
    while harmonic * spacing < (magnitudes.len() - 1) as f64 {
        let centre = harmonic * spacing;
        let low = (centre - 0.5 * spacing).round().max(0.0) as usize;
        let high = ((centre + 0.5 * spacing).round() as usize).min(magnitudes.len() - 1);
        let peak = magnitudes[low..=high].iter().copied().fold(0.0f64, f64::max);
        points.push((centre * bin_hz, 20.0 * peak.max(1e-12).log10()));
        harmonic += 1.0;
    }
    grid.iter().map(|&hz| along_line(&points, hz)).collect()
}

/// The envelope in dB on `grid`, from the power averaged over
/// [`UNVOICED_SMOOTHING_HZ`] on each side of every grid point.
fn smoothed_envelope_db(magnitudes: &[f64], grid: &[f64], bin_hz: f64) -> Vec<f64> {
    let reach = (UNVOICED_SMOOTHING_HZ / bin_hz).round() as usize;
    grid.iter()
        .map(|&hz| {
            let k = (hz / bin_hz).round() as usize;
            let (low, high) = (k.saturating_sub(reach), (k + reach).min(magnitudes.len() - 1));
            let power = magnitudes[low..=high].iter().map(|m| m * m).sum::<f64>() / (high + 1 - low) as f64;
            10.0 * power.max(1e-24).log10()
        })
        .collect()
}

/// The value at `x` along straight lines between `points`, held beyond the
/// first and the last.
fn along_line(points: &[(f64, f64)], x: f64) -> f64 {
    match points {
        [] => -240.0,
        [(_, y)] => *y,
        _ => {
            if x <= points[0].0 {
                return points[0].1;
            }
            for pair in points.windows(2) {
                let ((x0, y0), (x1, y1)) = (pair[0], pair[1]);
                if x <= x1 {
                    return y0 + (y1 - y0) * (x - x0) / (x1 - x0);
                }
            }
            points[points.len() - 1].1
        }
    }
}

/// The RMS distance between `after` and `before` moved up by `shift` grid
/// points, over the fit range, once the best level and tilt are removed.
fn residual_db(before: &[f64], after: &[f64], grid: &[f64], shift: isize) -> f64 {
    let mut rows: Vec<(f64, f64)> = Vec::new();
    for (g, &hz) in grid.iter().enumerate() {
        let source = g as isize - shift;
        if !(FIT_LOWEST_HZ..=FIT_HIGHEST_HZ).contains(&hz) || source < 0 || source as usize >= before.len() {
            continue;
        }
        rows.push((hz.log2(), after[g] - before[source as usize]));
    }
    if rows.len() < 3 {
        return f64::INFINITY;
    }
    let count = rows.len() as f64;
    let mean_x = rows.iter().map(|r| r.0).sum::<f64>() / count;
    let mean_y = rows.iter().map(|r| r.1).sum::<f64>() / count;
    let variance: f64 = rows.iter().map(|r| (r.0 - mean_x).powi(2)).sum();
    let slope = rows.iter().map(|r| (r.0 - mean_x) * (r.1 - mean_y)).sum::<f64>() / variance;
    (rows.iter().map(|r| (r.1 - mean_y - slope * (r.0 - mean_x)).powi(2)).sum::<f64>() / count).sqrt()
}

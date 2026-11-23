//! Measured behaviour of the mixing and mastering processors: the true-peak
//! limiter, the compressor's knee, detector modes, detector filter, parallel
//! mix and automatic makeup, the stereo tools, the multiband compressor, the
//! soft clipper, the steep filters and the gain-reduction meters.
//!
//! Every test drives a signal with a known answer and measures the output
//! with code written here, independent of the engine's own filters.

use lovelace::audio::{BufferPool, ProcessContext, Processor};
use lovelace::stdlib::*;
use rustfft::{num_complex::Complex, FftPlanner};
use std::f64::consts::PI;

const SR: f64 = 44100.0;
const BLOCK: usize = 256;

// ── Driving a processor ─────────────────────────────────────────────────────

/// Run `processor` over a stereo signal in 256-frame blocks with
/// `channels = 2`, and return its left and right output.
fn run_stereo(processor: &mut dyn Processor, left: &[f32], right: &[f32]) -> (Vec<f32>, Vec<f32>) {
    assert_eq!(left.len(), right.len());
    processor.prepare(SR, BLOCK);
    let mut pool = BufferPool::new(BLOCK, 4);
    let mut out_l = Vec::with_capacity(left.len());
    let mut out_r = Vec::with_capacity(left.len());
    let mut input = vec![0.0f32; BLOCK * 2];
    let mut output = vec![0.0f32; BLOCK * 2];
    let mut start = 0;
    while start < left.len() {
        let frames = BLOCK.min(left.len() - start);
        for i in 0..frames {
            input[2 * i] = left[start + i];
            input[2 * i + 1] = right[start + i];
        }
        let ctx = ProcessContext {
            sample_rate: SR,
            block_size: frames,
            channels: 2,
            buffers: &mut pool,
            time_samples: start as u64,
            tempo: 120.0,
            time_sig: (4, 4),
            tempo_map: &[],
            mod_sources: None,
        };
        processor.process(&ctx, &[&input[..2 * frames]], &mut output[..2 * frames]);
        for i in 0..frames {
            out_l.push(output[2 * i]);
            out_r.push(output[2 * i + 1]);
        }
        start += frames;
    }
    (out_l, out_r)
}

fn run_both(processor: &mut dyn Processor, x: &[f32]) -> Vec<f32> {
    run_stereo(processor, x, x).0
}

// ── Signals ─────────────────────────────────────────────────────────────────

fn noise(len: usize, seed: u64, amp: f32) -> Vec<f32> {
    let mut state = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
    (0..len)
        .map(|_| {
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            let x = ((state >> 33) as f64 / (1u64 << 31) as f64) * 2.0 - 1.0;
            x as f32 * amp
        })
        .collect()
}

fn sine_at(len: usize, freq: f64, amp: f64, phase: f64) -> Vec<f32> {
    (0..len).map(|i| (amp * (2.0 * PI * freq * i as f64 / SR + phase).sin()) as f32).collect()
}

fn sine(len: usize, freq: f64, amp: f64) -> Vec<f32> {
    sine_at(len, freq, amp, 0.0)
}

fn add(a: &[f32], b: &[f32]) -> Vec<f32> {
    a.iter().zip(b).map(|(x, y)| x + y).collect()
}

// ── Measurements ────────────────────────────────────────────────────────────

fn db(x: f64) -> f64 {
    20.0 * x.max(1e-30).log10()
}

fn from_db(x: f64) -> f64 {
    10f64.powf(x / 20.0)
}

fn rms(x: &[f32]) -> f64 {
    (x.iter().map(|&v| (v as f64).powi(2)).sum::<f64>() / x.len().max(1) as f64).sqrt()
}

fn sample_peak(x: &[f32]) -> f64 {
    x.iter().fold(0.0f32, |m, v| m.max(v.abs())) as f64
}

/// True peak by 8x band-limited interpolation: a sinc with a Kaiser window,
/// 64 input samples either side. It shares nothing with the engine's
/// interpolator, which runs at 4x with 24 taps per phase.
fn true_peak(x: &[f32]) -> f64 {
    true_peak_in(x, 0, x.len())
}

/// [`true_peak`] of the points between `from` and `to`, with the samples
/// around them as context, so a cut signal does not ring at its ends.
fn true_peak_in(x: &[f32], from: usize, to: usize) -> f64 {
    const FACTOR: usize = 8;
    const HALF: isize = 64;
    let beta = 10.0;
    let i0 = |v: f64| {
        let (mut sum, mut term) = (1.0, 1.0);
        for k in 1..60 {
            term *= (v / 2.0 / k as f64).powi(2);
            sum += term;
        }
        sum
    };
    let norm = i0(beta);
    // Taps for each fractional position.
    let mut taps = vec![vec![0.0f64; (2 * HALF) as usize]; FACTOR];
    for (p, phase) in taps.iter_mut().enumerate() {
        let frac = p as f64 / FACTOR as f64;
        for (j, tap) in phase.iter_mut().enumerate() {
            let t = (j as isize - HALF + 1) as f64 - frac;
            let sinc = if t.abs() < 1e-12 { 1.0 } else { (PI * t).sin() / (PI * t) };
            let r = t / (HALF as f64 + 1.0);
            let w = if r.abs() < 1.0 { i0(beta * (1.0 - r * r).sqrt()) / norm } else { 0.0 };
            *tap = sinc * w;
        }
    }
    let mut peak = 0.0f64;
    let n = x.len() as isize;
    for i in from as isize..to as isize {
        for phase in &taps {
            let mut sum = 0.0;
            for (j, tap) in phase.iter().enumerate() {
                let k = i + j as isize - HALF + 1;
                if k >= 0 && k < n {
                    sum += tap * x[k as usize] as f64;
                }
            }
            peak = peak.max(sum.abs());
        }
    }
    peak
}

/// Amplitude of the component of `x` at `freq`, by correlation with a sine
/// and a cosine over a whole number of cycles near the length of `x`.
fn amplitude_at(x: &[f32], freq: f64) -> f64 {
    let cycles = (x.len() as f64 * freq / SR).floor().max(1.0);
    let len = ((cycles * SR / freq).round() as usize).min(x.len());
    let (mut s, mut c) = (0.0, 0.0);
    for (i, &v) in x[..len].iter().enumerate() {
        let a = 2.0 * PI * freq * i as f64 / SR;
        s += v as f64 * a.sin();
        c += v as f64 * a.cos();
    }
    2.0 * (s * s + c * c).sqrt() / len as f64
}

/// Power spectrum of `x` after a 4-term Blackman-Harris window.
fn power_spectrum(x: &[f32]) -> Vec<f64> {
    let n = x.len();
    let a = [0.35875, 0.48829, 0.14128, 0.01168];
    let mut buf: Vec<Complex<f64>> = x
        .iter()
        .enumerate()
        .map(|(i, &v)| {
            let t = 2.0 * PI * i as f64 / (n - 1) as f64;
            let w = a[0] - a[1] * t.cos() + a[2] * (2.0 * t).cos() - a[3] * (3.0 * t).cos();
            Complex::new(v as f64 * w, 0.0)
        })
        .collect();
    FftPlanner::new().plan_fft_forward(n).process(&mut buf);
    buf.iter().take(n / 2).map(|c| c.norm_sqr()).collect()
}

fn thd_db(x: &[f32], f0: f64) -> f64 {
    let spectrum = power_spectrum(x);
    let bin_hz = SR / x.len() as f64;
    let band = |f: f64| -> f64 {
        let centre = (f / bin_hz).round() as isize;
        (centre - 4..=centre + 4)
            .filter(|&k| k >= 0 && (k as usize) < spectrum.len())
            .map(|k| spectrum[k as usize])
            .sum()
    };
    let fundamental = band(f0);
    let harmonics: f64 = (2..=10).map(|h| band(f0 * h as f64)).sum();
    10.0 * (harmonics / fundamental.max(1e-30)).log10()
}

/// Magnitude in dB of the impulse response `h` at `freq`.
fn response_db(h: &[f32], freq: f64) -> f64 {
    let (mut re, mut im) = (0.0, 0.0);
    for (i, &v) in h.iter().enumerate() {
        let a = 2.0 * PI * freq * i as f64 / SR;
        re += v as f64 * a.cos();
        im -= v as f64 * a.sin();
    }
    db((re * re + im * im).sqrt())
}

fn impulse(len: usize, amp: f32) -> Vec<f32> {
    let mut x = vec![0.0; len];
    x[0] = amp;
    x
}

fn mid_side(l: &[f32], r: &[f32]) -> (Vec<f32>, Vec<f32>) {
    (
        l.iter().zip(r).map(|(a, b)| 0.5 * (a + b)).collect(),
        l.iter().zip(r).map(|(a, b)| 0.5 * (a - b)).collect(),
    )
}

// ── 1. True-peak limiter ────────────────────────────────────────────────────

/// The limiter's latency: 5 ms of lookahead (221 frames at 44.1 kHz, one of
/// which is the current frame), 16 frames for the interpolator and 8 frames
/// of spread.
#[test]
fn the_limiter_reports_its_latency() {
    let interpolator = lovelace::stdlib::oversample::Interpolator::DELAY;
    assert_eq!(Limiter::latency_samples(44100.0), 221 - 1 + 8 + interpolator);
    assert_eq!(Limiter::new(-1.0, 0.05).latency(48000.0), 240 - 1 + 8 + interpolator);
}

#[test]
fn a_quarter_rate_sine_between_its_peaks_stays_under_the_true_peak_ceiling() {
    // At a quarter of the sample rate with a 45 degree phase, every sample
    // sits at 0.707 of the true peak: the sample peak reads 3 dB low.
    let ceiling_db = -1.0;
    let amp = from_db(ceiling_db + 6.0);
    let x = sine_at(SR as usize / 2, SR / 4.0, amp, PI / 4.0);
    assert!((db(true_peak_in(&x, 1000, 3000)) - db(amp)).abs() < 0.01, "the meter must read the sine's true peak");
    assert!(db(sample_peak(&x)) < db(amp) - 2.9);
    let mut limiter = Limiter::new(ceiling_db, 0.05);
    let (l, r) = run_stereo(&mut limiter, &x, &x);
    let settled = 2000;
    let end = l.len() - 200;
    let over = db(true_peak_in(&l, settled, end).max(true_peak_in(&r, settled, end))) - ceiling_db;
    assert!(over <= 0.1, "the output's true peak is {over:.3} dB over the ceiling");
    assert!(over > -0.5, "the limiter must not pull the sine far below the ceiling: {over:.3} dB");
}

#[test]
fn fast_transients_stay_under_the_true_peak_ceiling() {
    let ceiling_db = -1.0;
    let len = SR as usize;
    let mut x = noise(len, 21, 0.2);
    for (i, v) in x.iter_mut().enumerate() {
        // Pairs of full-scale samples of one sign, then of the other: the
        // rebuilt wave swings well past the samples.
        match i % 4410 {
            0 | 1 => *v = 1.5,
            2 | 3 => *v = -1.5,
            _ => {}
        }
    }
    // Bursts of a 15 kHz tone that start at full level.
    for burst in 0..5 {
        let start = 2000 + burst * 8000;
        for (k, v) in x[start..start + 300].iter_mut().enumerate() {
            *v += (1.4 * (2.0 * PI * 15000.0 * k as f64 / SR + 0.3).sin()) as f32;
        }
    }
    assert!(db(true_peak(&x)) > db(sample_peak(&x)), "the test signal must have peaks between its samples");
    let mut limiter = Limiter::new(ceiling_db, 0.05);
    let (l, r) = run_stereo(&mut limiter, &x, &noise(len, 22, 0.1));
    let over = db(true_peak(&l).max(true_peak(&r))) - ceiling_db;
    assert!(over <= 0.1, "the output's true peak is {over:.3} dB over the ceiling");
}

#[test]
fn the_limiter_keeps_a_sine_six_db_over_the_ceiling_clean() {
    for freq in [220.0, 1000.0, 5000.0] {
        let ceiling_db = -1.0;
        let x = sine(2 * SR as usize, freq, from_db(ceiling_db + 6.0));
        let mut limiter = Limiter::new(ceiling_db, 0.05);
        let out = run_both(&mut limiter, &x);
        let thd = thd_db(&out[SR as usize..], freq);
        assert!(thd < -60.0, "limiter THD on a {freq} Hz sine 6 dB over the ceiling: {thd:.1} dB");
        let level = db(true_peak_in(&out, SR as usize, SR as usize + 4410));
        assert!(level <= ceiling_db + 0.1 && level > ceiling_db - 0.3, "{freq} Hz: true peak {level:.2} dB");
    }
}

#[test]
fn the_limiter_reports_the_reduction_it_applies() {
    let x = sine(SR as usize, 1000.0, from_db(5.0));
    let mut limiter = Limiter::new(-1.0, 0.05);
    let out = run_both(&mut limiter, &x);
    let meter = &limiter.gain_reduction_meters()[0];
    let reading = meter.read();
    let measured = db(rms(&x[22050..])) - db(rms(&out[22050..]));
    assert!((reading.current_db as f64 - measured).abs() < 0.1, "meter {:.2} dB, measured {measured:.2} dB", reading.current_db);
    assert!((reading.held_peak_db as f64 - 6.0).abs() < 0.2, "held peak {:.2} dB", reading.held_peak_db);
}

// ── 2. Compressor ───────────────────────────────────────────────────────────

/// The static curve as SPEC.md states it: no reduction below the knee,
/// `(1 - 1/ratio)` dB per dB above it, and a quadratic between.
fn spec_curve(level: f64, threshold: f64, ratio: f64, knee: f64) -> f64 {
    let over = level - threshold;
    let slope = 1.0 - 1.0 / ratio;
    if knee > 0.0 && over.abs() < knee / 2.0 {
        slope * (over + knee / 2.0).powi(2) / (2.0 * knee)
    } else if over > 0.0 {
        slope * over
    } else {
        0.0
    }
}

/// Gain in dB a compressor applies to a steady 1 kHz sine of `amp`, measured
/// over the second half of two seconds.
fn steady_gain_db(compressor: &mut Compressor, amp: f64) -> f64 {
    let x = sine(2 * SR as usize, 1000.0, amp);
    let out = run_both(compressor, &x);
    db(rms(&out[SR as usize..])) - db(rms(&x[SR as usize..]))
}

#[test]
fn the_compressor_follows_its_static_curve_for_each_knee_and_detector() {
    let (threshold, ratio) = (-20.0, 4.0);
    for knee in [0.0, 6.0, 12.0] {
        for detector in [Detector::Peak, Detector::Rms] {
            for level in [-40.0, -26.0, -23.0, -20.0, -17.0, -14.0, -6.0, 0.0] {
                // Peak mode reads the sine's peak, RMS mode its RMS: the same
                // level means a sine 3 dB louder in RMS mode.
                let amp = match detector {
                    Detector::Peak => from_db(level),
                    Detector::Rms => from_db(level) * std::f64::consts::SQRT_2,
                };
                let mut compressor = Compressor::new(threshold, ratio, 0.0001, 1.0)
                    .with_knee(knee)
                    .with_detector(detector, 0.01);
                let got = -steady_gain_db(&mut compressor, amp);
                let expected = spec_curve(level, threshold, ratio, knee);
                assert!(
                    (got - expected).abs() < 0.25,
                    "{detector:?}, knee {knee} dB, level {level} dB: reduction {got:.2} dB, the curve gives {expected:.2} dB"
                );
            }
        }
    }
}

#[test]
fn a_detector_high_pass_keeps_a_loud_low_tone_from_pulling_the_mix_down() {
    let len = 2 * SR as usize;
    let x = add(&sine(len, 50.0, from_db(-6.0)), &sine(len, 1000.0, from_db(-30.0)));
    let tail = SR as usize..len;
    let level_1k = |compressor: &mut Compressor| {
        let out = run_both(compressor, &x);
        db(amplitude_at(&out[tail.clone()], 1000.0)) - db(amplitude_at(&x[tail.clone()], 1000.0))
    };
    let mut plain = Compressor::new(-24.0, 4.0, 0.005, 0.1);
    let pulled = level_1k(&mut plain);
    assert!(pulled < -6.0, "without the filter the 50 Hz tone must pull the 1 kHz tone down: {pulled:.2} dB");
    let mut filtered = Compressor::new(-24.0, 4.0, 0.005, 0.1).with_detector_hpf(100.0);
    let kept = level_1k(&mut filtered);
    assert!(kept.abs() < 0.2, "with the filter at 100 Hz the 1 kHz tone must keep its level: {kept:.2} dB");
}

#[test]
fn parallel_mix_blends_the_compressed_and_the_dry_signal() {
    let amp = from_db(-6.0);
    let full = steady_gain_db(&mut Compressor::new(-30.0, 10.0, 0.001, 0.2), amp);
    let half = steady_gain_db(&mut Compressor::new(-30.0, 10.0, 0.001, 0.2).with_mix(0.5), amp);
    let none = steady_gain_db(&mut Compressor::new(-30.0, 10.0, 0.001, 0.2).with_mix(0.0), amp);
    let expected = db(0.5 + 0.5 * from_db(full));
    assert!((half - expected).abs() < 0.05, "mix 0.5 gives {half:.2} dB, the blend gives {expected:.2} dB");
    assert!(none.abs() < 1e-4, "mix 0 must pass the input: {none} dB");
}

#[test]
fn automatic_makeup_adds_the_reduction_halfway_to_full_scale() {
    // Threshold -20 dB at 2:1 with a hard knee: a level of -10 dB is reduced
    // by 5 dB, so the makeup is 5 dB. A quiet sine gets all of it.
    let mut compressor = Compressor::new(-20.0, 2.0, 0.01, 0.1).with_knee(0.0).with_auto_makeup(true);
    assert!((compressor.total_makeup_db() - 5.0).abs() < 1e-9);
    let gain = steady_gain_db(&mut compressor, from_db(-40.0));
    assert!((gain - 5.0).abs() < 0.01, "a sine under the threshold gets {gain:.3} dB");
}

#[test]
fn the_compressor_meter_matches_the_level_change() {
    let amp = from_db(-6.0);
    let mut compressor = Compressor::new(-24.0, 3.0, 0.005, 0.2);
    let gain = steady_gain_db(&mut compressor, amp);
    let reading = compressor.gain_reduction_meters()[0].read();
    assert!((reading.block_mean_db as f64 + gain).abs() < 0.1, "meter {:.2} dB, level change {gain:.2} dB", reading.block_mean_db);
    assert!((reading.current_db as f64 + gain).abs() < 0.1);
}

#[test]
fn the_default_compressor_sounds_as_it_did() {
    // The new parameters are off by default: a peak detector, a 6 dB knee,
    // no detector filter, a full mix and no automatic makeup. The output
    // is that of the plain curve with the old smoothing.
    let x = add(&sine(SR as usize, 110.0, 0.6), &noise(SR as usize, 4, 0.1));
    let mut compressor = Compressor::new(-18.0, 3.0, 0.01, 0.1).with_makeup(2.0);
    let out = run_both(&mut compressor, &x);
    // The same compressor written out: envelope, 12 ms hold, curve, smoothing.
    let (attack, release) = ((-1.0f64 / (0.01 * SR)).exp(), (-1.0f64 / (0.1 * SR)).exp());
    let hold = (0.012 * SR).round() as usize;
    let (mut envelope, mut reduction) = (0.0f64, 0.0f64);
    let mut history: Vec<f64> = Vec::new();
    for (i, &v) in x.iter().enumerate() {
        let level = (v as f64).abs();
        let coef = if level > envelope { attack } else { release };
        envelope = coef * envelope + (1.0 - coef) * level;
        history.push(envelope);
        let top = history[history.len().saturating_sub(hold)..].iter().fold(0.0f64, |m, &e| m.max(e));
        let target = spec_curve(db(top.max(1e-10)), -18.0, 3.0, 6.0);
        let coef = if target > reduction { attack } else { release };
        reduction = target + (reduction - target) * coef;
        let expected = (v as f64 * from_db(2.0 - reduction)) as f32;
        assert!((out[i] - expected).abs() < 1e-5, "frame {i}: {} against {expected}", out[i]);
    }
}

// ── 3. Stereo tools ─────────────────────────────────────────────────────────

fn energy(x: &[f32]) -> f64 {
    x.iter().map(|&v| (v as f64).powi(2)).sum()
}

#[test]
fn width_scales_the_side_and_keeps_the_mid() {
    let len = SR as usize / 2;
    let l = noise(len, 1, 0.5);
    let r = add(&noise(len, 2, 0.3), &l.iter().map(|v| v * 0.5).collect::<Vec<_>>());
    let (mid, side) = mid_side(&l, &r);
    for amount in [0.0, 0.5, 1.0, 2.0] {
        let mut width = Width::new(amount);
        let (ol, or) = run_stereo(&mut width, &l, &r);
        let (omid, oside) = mid_side(&ol, &or);
        let worst = omid.iter().zip(&mid).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
        assert!(worst < 1e-6, "width {amount}: the mid must not change, it moved by {worst}");
        let ratio = energy(&oside) / energy(&side);
        assert!((ratio - amount * amount).abs() < 1e-4, "width {amount}: side energy scaled by {ratio:.5}");
    }
}

/// Energy of `x` between `low` and `high` Hz.
fn band_energy(x: &[f32], low: f64, high: f64) -> f64 {
    let spectrum = power_spectrum(x);
    let bin = SR / x.len() as f64;
    spectrum.iter().enumerate().filter(|(k, _)| (*k as f64 * bin) >= low && (*k as f64 * bin) < high).map(|(_, p)| p).sum()
}

#[test]
fn mono_below_removes_the_low_side_and_keeps_the_rest() {
    let len = 1 << 16;
    let l = noise(len, 7, 0.5);
    let r = noise(len, 8, 0.5);
    let mut mono = MonoBelow::new(120.0);
    let (ol, or) = run_stereo(&mut mono, &l, &r);
    let (mid, side) = mid_side(&l, &r);
    let (omid, oside) = mid_side(&ol, &or);
    let skip = 4096;
    let below = 10.0 * (band_energy(&oside[skip..], 20.0, 60.0) / band_energy(&side[skip..], 20.0, 60.0)).log10();
    assert!(below < -20.0, "the side an octave and more below the crossover must be gone: {below:.1} dB");
    let above = 10.0 * (band_energy(&oside[skip..], 480.0, 20000.0) / band_energy(&side[skip..], 480.0, 20000.0)).log10();
    assert!(above.abs() < 0.1, "the side two octaves and more above the crossover must stay: {above:.2} dB");
    for (low, high) in [(20.0, 60.0), (60.0, 240.0), (240.0, 2000.0), (2000.0, 20000.0)] {
        let change = 10.0 * (band_energy(&omid[skip..], low, high) / band_energy(&mid[skip..], low, high)).log10();
        assert!(change.abs() < 0.02, "the mono sum must keep its level from {low} to {high} Hz: {change:.3} dB");
    }
}

#[test]
fn a_sound_on_one_side_moves_smoothly_to_the_centre_through_the_crossover() {
    // A sine panned hard left: above the crossover the left keeps all of
    // it, below it each side gets half. Through the crossover the left falls
    // and the right rises with no dip or bump, and the mono sum stays flat.
    let mut last_left = f64::MAX;
    for freq in [25.0, 40.0, 60.0, 80.0, 100.0, 120.0, 150.0, 200.0, 300.0, 500.0, 1000.0, 4000.0].iter().rev() {
        let len = 2 * SR as usize;
        let x = sine(len, *freq, 0.5);
        let silent = vec![0.0f32; len];
        let mut mono = MonoBelow::new(120.0);
        let (ol, or) = run_stereo(&mut mono, &x, &silent);
        let tail = SR as usize..len;
        let left = amplitude_at(&ol[tail.clone()], *freq) / 0.5;
        let right = amplitude_at(&or[tail.clone()], *freq) / 0.5;
        let sum: Vec<f32> = ol.iter().zip(&or).map(|(a, b)| a + b).collect();
        let mono_sum = amplitude_at(&sum[tail.clone()], *freq) / 0.5;
        assert!((db(mono_sum)).abs() < 0.01, "{freq} Hz: mono sum {:.3} dB", db(mono_sum));
        assert!(left <= 1.0005 && left >= 0.4995, "{freq} Hz: left at {left:.4}");
        assert!(right <= 0.5005, "{freq} Hz: right at {right:.4}");
        assert!(left <= last_left + 1e-3, "{freq} Hz: the left must fall smoothly toward the low end, {left:.4} after {last_left:.4}");
        last_left = left;
    }
}

#[test]
fn an_effect_on_the_side_leaves_the_mid_untouched() {
    let len = SR as usize / 2;
    let l = noise(len, 11, 0.5);
    let r = noise(len, 12, 0.5);
    let mut ms = MidSide::new(MidSidePart::Side, vec![Box::new(Hpf::new(500.0, 0.0))]);
    let (ol, or) = run_stereo(&mut ms, &l, &r);
    let (mid, side) = mid_side(&l, &r);
    let (omid, oside) = mid_side(&ol, &or);
    let worst_mid = omid.iter().zip(&mid).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
    assert!(worst_mid < 1e-6, "the mid moved by {worst_mid}");
    // The side is the same filter run on the side alone.
    let mut filter = Hpf::new(500.0, 0.0);
    let mut pool = BufferPool::new(BLOCK, 0);
    let mut expected = vec![0.0f32; len];
    for (input, out) in side.chunks(BLOCK).zip(expected.chunks_mut(BLOCK)) {
        let ctx = ProcessContext { sample_rate: SR, block_size: input.len(), channels: 1, buffers: &mut pool, time_samples: 0, tempo: 120.0, time_sig: (4, 4), tempo_map: &[], mod_sources: None };
        filter.process(&ctx, &[input], out);
    }
    let worst_side = oside.iter().zip(&expected).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
    assert!(worst_side < 1e-6, "the side differs from the filtered side by {worst_side}");
}

#[test]
fn a_chain_with_latency_on_the_mid_keeps_the_side_in_time() {
    // A limiter under its ceiling only delays. The side is delayed to match,
    // so the output is the input, delayed by the limiter's latency.
    let len = SR as usize / 4;
    let l = noise(len, 13, 0.2);
    let r = noise(len, 14, 0.2);
    let mut ms = MidSide::new(MidSidePart::Mid, vec![Box::new(Limiter::new(0.0, 0.05))]);
    let latency = Limiter::latency_samples(SR);
    assert_eq!(ms.latency(SR), latency);
    let (ol, or) = run_stereo(&mut ms, &l, &r);
    for i in latency..len {
        assert!((ol[i] - l[i - latency]).abs() < 1e-6 && (or[i] - r[i - latency]).abs() < 1e-6, "frame {i} is out of time");
    }
}

// ── 4. Multiband compressor ─────────────────────────────────────────────────

#[test]
fn the_idle_multiband_compressor_has_a_flat_magnitude() {
    for crossovers in [vec![300.0, 3000.0], vec![120.0, 1000.0, 6000.0], vec![200.0]] {
        let bands: Vec<BandSettings> = (0..=crossovers.len())
            .map(|_| BandSettings { threshold: -20.0, ratio: 2.0, attack: 0.01, release: 0.1, makeup: 0.0 })
            .collect();
        let mut multiband = MultibandCompressor::new(&crossovers, &bands, 6.0);
        // At -60 dB nothing reaches a threshold.
        let h = run_both(&mut multiband, &impulse(1 << 15, 0.001));
        let h: Vec<f32> = h.iter().map(|v| v * 1000.0).collect();
        for freq in [20.0, 50.0, 120.0, 200.0, 300.0, 700.0, 1000.0, 3000.0, 6000.0, 10000.0, 18000.0] {
            let level = response_db(&h, freq);
            assert!(level.abs() < 0.01, "crossovers {crossovers:?}: {level:.4} dB at {freq} Hz");
        }
    }
}

#[test]
fn the_multiband_compressor_compresses_only_the_band_that_is_over() {
    let len = 2 * SR as usize;
    // 30 Hz sits two octaves under the lowest crossover, so nearly all of it
    // is in the low band.
    let x = add(&sine(len, 30.0, from_db(-6.0)), &sine(len, 3000.0, from_db(-40.0)));
    let mut multiband = MultibandCompressor::default_voicing();
    let out = run_both(&mut multiband, &x);
    let tail = SR as usize..len;
    let low = db(amplitude_at(&out[tail.clone()], 30.0)) - db(amplitude_at(&x[tail.clone()], 30.0));
    let high = db(amplitude_at(&out[tail.clone()], 3000.0)) - db(amplitude_at(&x[tail.clone()], 3000.0));
    assert!(low < -3.0, "the low band is 14 dB over its threshold and must come down: {low:.2} dB");
    assert!(high.abs() < 0.1, "the 3 kHz band is under its threshold and must keep its level: {high:.2} dB");
    let meters = multiband.gain_reduction_meters();
    assert_eq!(meters.len(), 5, "one meter for the whole compressor and one per band");
    let band = |i: usize| meters[i + 1].read().block_mean_db as f64;
    assert!((band(0) + low).abs() < 0.3, "the low band's meter reads {:.2} dB, its level fell {:.2} dB", band(0), -low);
    assert!(band(2) < 0.01, "the 3 kHz band's meter must read no reduction: {:.3}", band(2));
    assert!((meters[0].read().block_mean_db as f64 - band(0)).abs() < 1e-3, "the whole meter reads the largest band");
}

// ── 5. Soft clipper ─────────────────────────────────────────────────────────

#[test]
fn the_clipper_passes_a_signal_under_its_knee_bit_for_bit() {
    let len = SR as usize / 2;
    // Ceiling -1 dB (0.891), softness 0.2: the knee is at 0.713. The noise
    // peaks at 0.3, and its peaks between samples stay under the knee.
    let x = noise(len, 17, 0.3);
    let mut clipper = SoftClipper::new(-1.0, 0.2);
    let out = run_both(&mut clipper, &x);
    let latency = SoftClipper::LATENCY;
    assert_eq!(clipper.latency(SR), latency);
    for i in latency..len {
        assert_eq!(out[i], x[i - latency], "frame {i}");
    }
}

/// Power outside the harmonics of `f0`, against the power of `f0`, in dB.
fn alias_db(x: &[f32], f0: f64) -> f64 {
    let spectrum = power_spectrum(x);
    let bin = SR / x.len() as f64;
    let mut fundamental = 0.0;
    let mut other = 0.0;
    for (k, p) in spectrum.iter().enumerate() {
        let f = k as f64 * bin;
        let harmonic = (f / f0).round();
        let near = (f - harmonic * f0).abs() < 6.0 * bin;
        if near && harmonic == 1.0 {
            fundamental += p;
        } else if !(near && harmonic >= 1.0) && f > 20.0 {
            other += p;
        }
    }
    10.0 * (other / fundamental).log10()
}

#[test]
fn the_clipper_does_not_alias() {
    // A 5 kHz sine 6 dB over the ceiling. Its harmonics above 22 kHz would
    // fold back between the harmonics if the clip ran at the sample rate.
    let freq = 4993.0;
    let x = sine(1 << 16, freq, from_db(5.0));
    let mut clipper = SoftClipper::new(-1.0, 0.2);
    let out = run_both(&mut clipper, &x);
    let clean = alias_db(&out[4096..4096 + (1 << 15)], freq);
    // The same curve at the sample rate, for comparison.
    let (ceiling, knee) = (from_db(-1.0), from_db(-1.0) * 0.8);
    let naive: Vec<f32> = x
        .iter()
        .map(|&v| {
            let size = (v as f64).abs();
            let y = if size <= knee { size } else { knee + (ceiling - knee) * ((size - knee) / (ceiling - knee)).tanh() };
            y.copysign(v as f64) as f32
        })
        .collect();
    let folded = alias_db(&naive[4096..4096 + (1 << 15)], freq);
    assert!(clean < -60.0, "aliases at {clean:.1} dB against the fundamental");
    assert!(clean < folded - 20.0, "oversampling must remove the aliases: {clean:.1} dB against {folded:.1} dB without it");
}

#[test]
fn the_clipper_meter_reads_how_far_it_shaved_the_peaks() {
    let x = sine(SR as usize, 1000.0, from_db(2.0));
    let mut clipper = SoftClipper::new(-1.0, 0.0);
    let out = run_both(&mut clipper, &x);
    let reading = clipper.gain_reduction_meters()[0].read();
    let shaved = db(sample_peak(&x)) - db(sample_peak(&out[1000..]));
    assert!((reading.block_peak_db as f64 - 3.0).abs() < 0.05, "meter peak {:.2} dB for a sine 3 dB over a hard ceiling", reading.block_peak_db);
    assert!((shaved - 3.0).abs() < 0.3, "the peaks came down by {shaved:.2} dB");
}

/// One hit of the engine's `kick` synth, mono, at its own level.
fn kick_hit() -> Vec<f32> {
    let config = lovelace::RenderConfig { sample_rate: SR, duration_seconds: 0.5, channels: 1, rng_seed: Some(1) };
    let source = "
        synth k { out = kick(0.5) }
        pattern p = { C2:4 }
        track t { k plays p }
        section main { t:1bars }
        song s { structure { main } }
        play(s)
    ";
    lovelace::render_to_samples(source, &config).expect("the kick renders")
}

#[test]
fn the_clipper_meter_reads_the_largest_reduction_of_a_sample_in_the_output() {
    // A kick's click makes the four-times curve cut deeper than what is left
    // after the filter back to the sample rate.
    let hit = kick_hit();
    let gain = from_db(-13.0) / sample_peak(&hit) * from_db(4.0);
    let x: Vec<f32> = hit.iter().map(|v| v * gain as f32).collect();
    let mut clipper = SoftClipper::new(-13.0, 0.3);
    let out = run_both(&mut clipper, &x);
    let latency = SoftClipper::LATENCY;
    let knee = from_db(-13.0) * 0.7;
    let largest = x
        .iter()
        .zip(&out[latency..])
        .filter(|(i, _)| (**i as f64).abs() > knee)
        .map(|(i, o)| db((*i as f64).abs() / (*o as f64).abs().max(1e-9)))
        .fold(0.0f64, f64::max);
    let held = clipper.gain_reduction_meters()[0].read().held_peak_db as f64;
    assert!(largest > 3.0, "the kick is clipped hard: {largest:.2} dB");
    assert!((held - largest).abs() < 0.2, "the meter holds {held:.2} dB, the output came down by up to {largest:.2} dB");
}

#[test]
fn the_noise_gate_meter_reads_its_range_while_closed_and_nothing_while_open() {
    // A gate with its floor 20 dB down: a quiet tone under the threshold is
    // turned down by 20 dB, a loud one passes.
    let quiet = sine(SR as usize / 2, 440.0, from_db(-50.0));
    let mut gate = Gate::new(-30.0, 0.001, 0.02, 0.1, 1.0);
    run_both(&mut gate, &quiet);
    let closed = gate.gain_reduction_meters()[0].read();
    assert!((closed.current_db as f64 - 20.0).abs() < 0.1, "a closed gate reads {:.2} dB", closed.current_db);

    let loud = sine(SR as usize / 2, 440.0, from_db(-6.0));
    let mut gate = Gate::new(-30.0, 0.001, 0.02, 0.1, 1.0);
    run_both(&mut gate, &loud);
    let open = gate.gain_reduction_meters()[0].read();
    assert!(open.block_peak_db < 0.1, "an open gate reads {:.2} dB", open.block_peak_db);
}

// ── 6. Steep filters ────────────────────────────────────────────────────────

/// The digital Butterworth magnitude at `f` for `order` poles, by the
/// bilinear transform.
fn butterworth_db(f: f64, cutoff: f64, order: i32, high: bool) -> f64 {
    let w = (PI * f / SR).tan() / (PI * cutoff / SR).tan();
    let ratio = if high { 1.0 / w } else { w };
    -10.0 * (1.0 + ratio.powi(2 * order)).log10()
}

#[test]
fn steep_filters_fall_by_their_slope_at_one_and_two_octaves() {
    let cutoff = 1000.0;
    for (slope, order) in [(24, 4), (48, 8)] {
        for kind in [SteepKind::LowPass, SteepKind::HighPass] {
            let mut filter = SteepFilter::new(kind, cutoff, 0.0, slope);
            let h = run_both(&mut filter, &impulse(1 << 15, 1.0));
            let high = kind == SteepKind::HighPass;
            for octaves in [1.0, 2.0] {
                let f = if high { cutoff / 2f64.powf(octaves) } else { cutoff * 2f64.powf(octaves) };
                let got = response_db(&h, f);
                let expected = butterworth_db(f, cutoff, order, high);
                assert!((got - expected).abs() < 0.2, "{kind:?} {slope} dB/oct at {f} Hz: {got:.2} dB, Butterworth {expected:.2} dB");
                assert!(got < -(slope as f64) * octaves + 1.0, "{kind:?} {slope} dB/oct at {f} Hz only falls {got:.1} dB");
            }
            let pass = response_db(&h, if high { 8000.0 } else { 125.0 });
            assert!(pass.abs() < 0.01, "{kind:?} {slope}: passband at {pass:.3} dB");
            assert!((response_db(&h, cutoff) + 3.01).abs() < 0.05, "{kind:?} {slope}: -3 dB at the cutoff");
        }
    }
}

#[test]
fn a_slope_of_12_is_the_filter_it_always_was() {
    let song = |filter: &str| {
        format!(
            "synth S = saw(@pitch) -> {filter} -> adsr(0.01, 0.1, 0.7, 0.1)\npattern p {{ C4:4 >> G3:4 }}\ntrack t {{ S plays p }}\nsection m {{ t }}\nsong s {{ section m {{ t }} }}\nplay(s)"
        )
    };
    let config = lovelace::RenderConfig { sample_rate: SR, duration_seconds: 1.0, channels: 2, rng_seed: Some(1) };
    for (plain, sloped) in [("lpf(800)", "lpf(800, slope: 12)"), ("hpf(300, 0.2)", "hpf(300, 0.2, slope: 12)")] {
        let a = lovelace::render_to_samples(&song(plain), &config).unwrap();
        let b = lovelace::render_to_samples(&song(sloped), &config).unwrap();
        assert_eq!(a, b, "{sloped} must sound like {plain}");
    }
    let steep = lovelace::render_to_samples(&song("lpf(800, slope: 48)"), &config).unwrap();
    assert!(rms(&steep) > 0.001);
    let err = lovelace::render_to_samples(&song("lpf(800, slope: 36)"), &config).unwrap_err().to_string();
    assert!(err.contains("12, 24 or 48"), "{err}");
}

// ── 7. The language and the gain-reduction meters ───────────────────────────

const MASTERED: &str = "synth S = saw(@pitch) -> adsr(0.005, 0.2, 0.8, 0.2)\n\
    pattern p { [C3 G3 C4 E4]:2 >> [F3 A3 C4]:2 }\n\
    track t { S plays p -> compress(-20, 3, 0.005, 0.1, detector: \"rms\", window: 30ms, detector_hpf: 80) }\n\
    section m { t }\n\
    song s { section m { t } }\n\
    master { mix -> mono_below(120) -> side(hpf(150, slope: 24)) -> width(1.2) -> multiband() -> \
    compress(-21, 2.0, 0.01, 0.15, 13.5) -> clip(-0.5, 0.3) -> limit(-1db, 0.05) }\n\
    play(s)";

#[test]
fn a_mastering_chain_builds_plays_and_holds_its_true_peak_ceiling() {
    let config = lovelace::RenderConfig { sample_rate: SR, duration_seconds: 3.0, channels: 2, rng_seed: Some(2) };
    let (samples, series) = lovelace::render_with_gain_reduction(MASTERED, std::env::temp_dir(), &config).expect("the chain must build");
    let left: Vec<f32> = samples.iter().step_by(2).copied().collect();
    let right: Vec<f32> = samples.iter().skip(1).step_by(2).copied().collect();
    assert!(rms(&left) > 0.05, "the song must play");
    let tp = db(true_peak(&left).max(true_peak(&right)));
    assert!(tp <= -0.9, "the master's true peak is {tp:.2} dBTP over a -1 dBTP ceiling");

    use lovelace::audio::meter::ChainPlace;
    let find = |place: ChainPlace, position: usize, band: Option<usize>| {
        series
            .iter()
            .find(|s| s.place == place && s.position == position && s.band == band)
            .unwrap_or_else(|| panic!("no series for {place:?} position {position} band {band:?}"))
    };
    let limiter = find(ChainPlace::Master, 6, None);
    assert_eq!(limiter.effect, "Limiter");
    assert!(limiter.max_db() > 1.0, "the limiter must work on this mix: at most {:.2} dB", limiter.max_db());
    assert!(limiter.mean_db() > 0.0 && limiter.mean_db() <= limiter.max_db());
    assert_eq!(find(ChainPlace::Master, 5, None).effect, "SoftClipper");
    assert!(find(ChainPlace::Master, 4, None).max_db() > 1.0, "the master compressor must reduce");
    assert_eq!(find(ChainPlace::Master, 3, Some(3)).effect, "MultibandCompressor");
    assert!(find(ChainPlace::Track("t".into()), 0, None).max_db() > 1.0, "the track compressor must reduce");
    let blocks = (samples.len() / 2) as f64 / 256.0;
    assert!(limiter.mean_db.len() as f64 >= blocks, "one reading per block");
}

#[test]
fn meters_are_readable_from_another_thread_while_the_engine_plays() {
    let config = lovelace::RenderConfig { sample_rate: SR, duration_seconds: 3.0, channels: 2, rng_seed: Some(2) };
    let mut engine = lovelace::prepare_audio_engine(MASTERED, &config).expect("the chain must build");
    let meters = engine.gain_reduction_meters();
    let limiter = engine.gain_reduction_meter(&lovelace::audio::meter::ChainPlace::Master, 6);
    assert_eq!(limiter.len(), 1);
    let handle = limiter[0].meter.clone();
    let reader = std::thread::spawn(move || {
        let mut largest = 0.0f32;
        for _ in 0..200 {
            largest = largest.max(handle.take_held_peak());
            std::thread::sleep(std::time::Duration::from_micros(200));
        }
        largest
    });
    let mut block = vec![0.0f32; 2 * engine.config.block_size];
    for _ in 0..(2.0 * SR / 256.0) as usize {
        engine.process(&mut block);
    }
    let seen = reader.join().unwrap();
    assert!(meters.len() >= 9, "master and track meters, found {}", meters.len());
    assert!(seen > 0.5 || limiter[0].meter.read().held_peak_db > 0.5, "the reader must see the limiter work");
}

#[test]
fn the_examples_in_the_spec_build() {
    let masters = [
        "mix -> limit(-1db, 0.05)",
        "mix -> compress(-18, 2, 0.03, 0.2, knee: 6, detector_hpf: 100) -> limit(-1db)",
        "mix -> multiband([150, 2500], threshold: [-22, -24, -26], ratio: 1.5) -> limit(-1db)",
        "mix -> clip(-0.5, 0.3) -> limit(-1db)",
        "mix -> side(hpf(150, slope: 24)) -> mid(eq_peak(3000, 1.5, 1)) -> limit(-1db)",
        "mix -> width(1.3) -> mono_below(120)",
    ];
    let config = lovelace::RenderConfig { sample_rate: SR, duration_seconds: 0.5, channels: 2, rng_seed: Some(1) };
    for master in masters {
        let source = format!(
            "synth S = saw(@pitch) -> adsr(0.01, 0.1, 0.7, 0.1)\npattern p {{ C4:4 }}\ntrack t {{ S plays p -> hpf(30, slope: 48) }}\nsection m {{ t }}\nsong s {{ section m {{ t }} }}\nmaster {{ {master} }}\nplay(s)"
        );
        let out = lovelace::render_to_samples_capped(&source, &config).unwrap_or_else(|e| panic!("{master}: {e}"));
        assert!(rms(&out) > 0.001, "{master} must play");
    }
}

#[test]
fn mid_and_side_need_a_chain_of_effects() {
    let config = lovelace::RenderConfig { sample_rate: SR, duration_seconds: 0.5, channels: 2, rng_seed: Some(1) };
    for (master, expected) in [("mix -> side(0.5)", "takes a chain of effects"), ("mix -> mid(saw(220))", "makes its own sound")] {
        let source = format!(
            "synth S = saw(@pitch) -> adsr(0.01, 0.1, 0.7, 0.1)\npattern p {{ C4:4 }}\ntrack t {{ S plays p }}\nsection m {{ t }}\nsong s {{ section m {{ t }} }}\nmaster {{ {master} }}\nplay(s)"
        );
        let err = lovelace::render_to_samples_capped(&source, &config).unwrap_err().to_string();
        assert!(err.contains(expected), "{master}: {err}");
    }
}

//! Measured quality of the built-in effects.
//!
//! Each test drives a processor directly, or renders a song, and measures the
//! property a listener hears: stereo width, reverb density and colour, chorus
//! notches, limiter and compressor distortion, DC, and where a render ends.
//! The thresholds are the targets the effects must meet.

use lovelace::audio::{BufferPool, ProcessContext, Processor};
use lovelace::stdlib::*;
use lovelace::{render_to_samples, render_to_samples_capped, RenderConfig};
use rustfft::{num_complex::Complex, FftPlanner};

const SR: f64 = 44100.0;
const BLOCK: usize = 256;

// ── Driving a processor ─────────────────────────────────────────────────────

/// Run `processor` over a stereo signal in 256-frame blocks with
/// `channels = 2`, and return its left and right output.
fn run_stereo(processor: &mut dyn Processor, left: &[f32], right: &[f32]) -> (Vec<f32>, Vec<f32>) {
    assert_eq!(left.len(), right.len());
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

/// Run `processor` over a mono signal with `channels = 1`.
fn run_mono(processor: &mut dyn Processor, input: &[f32]) -> Vec<f32> {
    let mut pool = BufferPool::new(BLOCK, 4);
    let mut out = Vec::with_capacity(input.len());
    let mut output = vec![0.0f32; BLOCK];
    let mut start = 0;
    while start < input.len() {
        let frames = BLOCK.min(input.len() - start);
        let ctx = ProcessContext {
            sample_rate: SR,
            block_size: frames,
            channels: 1,
            buffers: &mut pool,
            time_samples: start as u64,
            tempo: 120.0,
            time_sig: (4, 4),
            tempo_map: &[],
            mod_sources: None,
        };
        processor.process(&ctx, &[&input[start..start + frames]], &mut output[..frames]);
        out.extend_from_slice(&output[..frames]);
        start += frames;
    }
    out
}

// ── Signals ─────────────────────────────────────────────────────────────────

/// Deterministic white noise in [-amp, amp].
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

fn sine(len: usize, freq: f64, amp: f64) -> Vec<f32> {
    (0..len)
        .map(|i| (amp * (2.0 * std::f64::consts::PI * freq * i as f64 / SR).sin()) as f32)
        .collect()
}

fn impulse(len: usize) -> Vec<f32> {
    let mut v = vec![0.0; len];
    v[0] = 1.0;
    v
}

// ── Measurements ────────────────────────────────────────────────────────────

/// Pearson correlation of two signals.
fn correlation(a: &[f32], b: &[f32]) -> f64 {
    let n = a.len().min(b.len()) as f64;
    let ma = a.iter().map(|&x| x as f64).sum::<f64>() / n;
    let mb = b.iter().map(|&x| x as f64).sum::<f64>() / n;
    let (mut sab, mut saa, mut sbb) = (0.0, 0.0, 0.0);
    for (&x, &y) in a.iter().zip(b) {
        let (x, y) = (x as f64 - ma, y as f64 - mb);
        sab += x * y;
        saa += x * x;
        sbb += y * y;
    }
    sab / (saa * sbb).sqrt().max(1e-30)
}

fn rms(x: &[f32]) -> f64 {
    (x.iter().map(|&v| (v as f64).powi(2)).sum::<f64>() / x.len().max(1) as f64).sqrt()
}

fn db(x: f64) -> f64 {
    20.0 * x.max(1e-30).log10()
}

/// Power spectrum of `x` after a 4-term Blackman-Harris window.
fn power_spectrum(x: &[f32]) -> Vec<f64> {
    let n = x.len();
    let a = [0.35875, 0.48829, 0.14128, 0.01168];
    let mut buf: Vec<Complex<f64>> = x
        .iter()
        .enumerate()
        .map(|(i, &v)| {
            let t = 2.0 * std::f64::consts::PI * i as f64 / (n - 1) as f64;
            let w = a[0] - a[1] * t.cos() + a[2] * (2.0 * t).cos() - a[3] * (3.0 * t).cos();
            Complex::new(v as f64 * w, 0.0)
        })
        .collect();
    FftPlanner::new().plan_fft_forward(n).process(&mut buf);
    buf.iter().take(n / 2).map(|c| c.norm_sqr()).collect()
}

/// Total harmonic distortion of a steady tone at `f0`, in dB: the power in
/// harmonics 2 to 10 over the power of the fundamental.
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
    let harmonics: f64 = (2..=10).map(|h| band(f0 * h as f64)).filter(|_| true).sum();
    10.0 * (harmonics / fundamental.max(1e-30)).log10()
}

/// Normalised echo density (Abel and Huang): the share of samples in a window
/// that lie more than one standard deviation from zero, divided by the share
/// a Gaussian signal has. Near 1 means the tail is as dense as noise.
fn echo_density(h: &[f32], centre: usize, half_window: usize) -> f64 {
    let lo = centre.saturating_sub(half_window);
    let hi = (centre + half_window).min(h.len());
    let w = &h[lo..hi];
    let sd = rms(w);
    let outside = w.iter().filter(|&&v| (v as f64).abs() > sd).count() as f64;
    (outside / w.len() as f64) / 0.317_310_507_862_914_1
}

/// The ratio, in dB, between the highest bin of the tail's averaged spectrum
/// and its median bin, between 100 Hz and 10 kHz.
///
/// The tail is cut into 8192-sample segments, fine enough to resolve the
/// teeth of a comb filter. Each segment's spectrum is
/// scaled to unit power before the average, so late, quiet segments count as
/// much as early ones. A random modal peak moves from segment to segment and
/// averages out. A metallic ring stays at one frequency in every segment and
/// stands out of the average. Segments more than 60 dB under the first are
/// left out.
fn worst_tail_peak_db(tail: &[f32]) -> f64 {
    let seg = 8192;
    let hop = seg / 4;
    let bin_hz = SR / seg as f64;
    let (lo, hi) = ((100.0 / bin_hz) as usize, (10_000.0 / bin_hz) as usize);
    let mut avg = vec![0.0f64; hi - lo];
    let mut count = 0;
    let mut first_power = None;
    let mut start = 0;
    while start + seg <= tail.len() {
        let spectrum = power_spectrum(&tail[start..start + seg]);
        let power: f64 = spectrum[lo..hi].iter().sum();
        let reference = *first_power.get_or_insert(power);
        if power > reference * 1e-6 {
            for (a, p) in avg.iter_mut().zip(&spectrum[lo..hi]) {
                *a += p / power;
            }
            count += 1;
        }
        start += hop;
    }
    assert!(count >= 4, "the tail is too short to average");
    let mut sorted = avg.clone();
    sorted.sort_by(|x, y| x.partial_cmp(y).unwrap());
    let median = sorted[sorted.len() / 2];
    let peak = sorted[sorted.len() - 1];
    10.0 * (peak / median.max(1e-30)).log10()
}

/// Decay time to -60 dB from Schroeder backward integration of `h`, fitted
/// between -5 dB and -25 dB.
fn t60_seconds(h: &[f32]) -> f64 {
    let mut energy: Vec<f64> = h.iter().map(|&v| (v as f64).powi(2)).collect();
    for i in (0..energy.len() - 1).rev() {
        energy[i] += energy[i + 1];
    }
    let total = energy[0];
    let level = |i: usize| 10.0 * (energy[i] / total).log10();
    let t5 = (0..energy.len()).find(|&i| level(i) <= -5.0).unwrap();
    let t25 = (0..energy.len()).find(|&i| level(i) <= -25.0).unwrap();
    (t25 - t5) as f64 / SR * 3.0
}

// ── 1. Stereo width survives every effect ───────────────────────────────────

/// One of each effect kind, set to audible values.
fn every_effect() -> Vec<(&'static str, Box<dyn Processor>)> {
    vec![
        ("lpf", Box::new(Lpf::new(3000.0, 0.3))),
        ("hpf", Box::new(Hpf::new(200.0, 0.3))),
        ("bpf", Box::new(Bpf::new(1000.0, 1.0))),
        ("svf", Box::new(Svf::new(2000.0, 0.5, FilterMode::Lowpass))),
        ("ladder", Box::new(LadderFilter::new(2000.0, 0.3))),
        ("comb", Box::new(CombFilter::new(0.005, 0.5, 0.2, 0.5))),
        ("eq", Box::new(Eq::new().low_shelf(100.0, 3.0).add_band(1000.0, 4.0, 1.0))),
        ("tilt", Box::new(TiltEq::new(3.0, 1000.0, 1.0))),
        ("lr_lpf", Box::new(LrLpf::new(3000.0))),
        ("lr_hpf", Box::new(LrHpf::new(200.0))),
        ("delay", Box::new(Delay::new(0.05, 0.3, 0.5))),
        ("drive", Box::new(Drive::new(2.0))),
        ("saturate", Box::new(Saturate::new(0.5))),
        ("bitcrush", Box::new(Bitcrush::new(8.0, 2.0))),
        ("wavefolder", Box::new(Wavefolder::new(2.0))),
        ("exciter", Box::new(Exciter::new(0.5, 3000.0, 0.5))),
        ("deesser", Box::new(DeEsser::new(6000.0, -30.0, 4.0, 0.001, 0.05, 1.0))),
        ("transient", Box::new(Transient::new(0.5, 0.0, 1.0))),
        ("gate", Box::new(Gate::new(-60.0, 0.001, 0.05, 0.0, 1.0))),
        ("compressor", Box::new(Compressor::new(-20.0, 4.0, 0.005, 0.05))),
        ("limiter", Box::new(Limiter::new(-6.0, 0.05))),
        ("tremolo", Box::new(Tremolo::new(4.0, 0.5, 1.0))),
        ("vibrato", Box::new(Vibrato::new(5.0, 0.002, 1.0))),
        ("doubler", Box::new(Doubler::new(0.02, 0.003, 0.4, 0.5))),
        ("chorus", Box::new(Chorus::new(1.5, 5.0, 0.4))),
        ("flanger", Box::new(Flanger::new(0.5, 0.5, 0.3))),
        ("phaser", Box::new(Phaser::new(0.5, 0.7, 4))),
        ("reverb", Box::new(Reverb::new(0.6, 0.4, 0.3))),
        ("stutter", Box::new(Stutter::new(4410, 8820))),
        ("pitch_shift", Box::new(PitchShift::new(3.0, SR))),
    ]
}

#[test]
fn every_effect_keeps_two_independent_channels_apart() {
    // Two unrelated noise signals have a correlation near 0. An effect that
    // folds them to mono outputs a correlation of 1.
    let len = SR as usize;
    let left = noise(len, 1, 0.3);
    let right = noise(len, 2, 0.3);
    let mut folded = Vec::new();
    for (name, mut fx) in every_effect() {
        let (l, r) = run_stereo(fx.as_mut(), &left, &right);
        let c = correlation(&l[len / 4..], &r[len / 4..]);
        if c.abs() > 0.5 {
            folded.push(format!("{name}: correlation {c:.3}"));
        }
    }
    assert!(folded.is_empty(), "these effects fold stereo to mono:\n{}", folded.join("\n"));
}

#[test]
fn a_mono_source_through_a_per_channel_effect_matches_the_mono_path() {
    // With the same signal on both channels, every effect except the ones
    // that widen on purpose must give each channel exactly what the
    // one-channel path gives.
    let widening = ["chorus", "reverb"];
    let x = noise(SR as usize / 2, 3, 0.4);
    let mut mismatched = Vec::new();
    for ((name, mut stereo), (_, mut mono)) in every_effect().into_iter().zip(every_effect()) {
        if widening.contains(&name) {
            continue;
        }
        let (l, r) = run_stereo(stereo.as_mut(), &x, &x);
        let m = run_mono(mono.as_mut(), &x);
        let worst = l
            .iter()
            .zip(&r)
            .zip(&m)
            .map(|((&a, &b), &c)| (a - c).abs().max((b - c).abs()))
            .fold(0.0f32, f32::max);
        if worst > 1e-6 {
            mismatched.push(format!("{name}: differs by {worst:.2e}"));
        }
    }
    assert!(mismatched.is_empty(), "these effects change a mono source:\n{}", mismatched.join("\n"));
}

#[test]
fn compressor_and_limiter_apply_one_gain_to_both_channels() {
    // A loud left channel and a quiet right channel. The quiet side must be
    // turned down by the same ratio as the loud side, so the image does not
    // move toward the quiet side.
    let len = SR as usize;
    let left = sine(len, 220.0, 0.9);
    let right = sine(len, 330.0, 0.05);
    let mut dynamics: Vec<(&str, Box<dyn Processor>)> = vec![
        ("compressor", Box::new(Compressor::new(-20.0, 4.0, 0.005, 0.05))),
        ("limiter", Box::new(Limiter::new(-6.0, 0.05))),
    ];
    for (name, fx) in dynamics.iter_mut() {
        let (l, r) = run_stereo(fx.as_mut(), &left, &right);
        let gain_l = rms(&l[len / 2..]) / rms(&left[len / 2..]);
        let gain_r = rms(&r[len / 2..]) / rms(&right[len / 2..]);
        assert!(gain_l < 0.9, "{name} must reduce the loud side, gain={gain_l:.3}");
        assert!(
            (db(gain_l) - db(gain_r)).abs() < 0.5,
            "{name} must turn both sides down together: left {:.2} dB, right {:.2} dB",
            db(gain_l),
            db(gain_r)
        );
    }
}

/// Render `source` in stereo to `seconds`, capped.
fn render_stereo(source: &str, seconds: f64) -> (Vec<f32>, Vec<f32>) {
    let config = RenderConfig { sample_rate: SR, duration_seconds: seconds, channels: 2, rng_seed: Some(7) };
    let samples = render_to_samples_capped(source, &config).expect("render");
    let l = samples.iter().step_by(2).copied().collect();
    let r = samples.iter().skip(1).step_by(2).copied().collect();
    (l, r)
}

/// A wide supersaw pad. `chain` follows its `adsr` stage, so it runs on the
/// sum of the track's notes. `extra` is added after the song.
fn wide_pad(chain: &str, extra: &str, routed: bool) -> String {
    let bus = if routed { "bus pad_bus {\n  inputs: [padtrk]\n" } else { "" };
    let bus_end = if routed { format!("{extra}\n}}") } else { extra.to_string() };
    format!(
        "pattern p = {{ C4:1 }}\n\
         synth pad = supersaw(@pitch, 7, 20, 0.9) -> adsr(0.01, 0.1, 0.9, 0.2){chain}\n\
         track padtrk {{ pad plays p }}\n\
         section s {{ padtrk:2bars }}\n\
         song sng {{ ctx tempo = 120\n s }}\n\
         {bus}{bus_end}\n\
         play(sng)\n"
    )
}

fn pad_correlation(source: &str) -> f64 {
    let (l, r) = render_stereo(source, 1.5);
    correlation(&l[(0.3 * SR) as usize..], &r[(0.3 * SR) as usize..])
}

#[test]
fn a_wide_pad_stays_wide_through_track_bus_and_master_effects() {
    let alone = pad_correlation(&wide_pad("", "", false));
    assert!(alone < 0.9, "the pad alone must be wide, correlation={alone:.3}");
    let cases = [
        ("track lpf", wide_pad(" -> lpf(6000, 0.2)", "", false)),
        ("track delay", wide_pad(" -> delay(0.2, 0.3, 0.3)", "", false)),
        ("track compressor", wide_pad(" -> compress(-20db, 3)", "", false)),
        ("bus lpf", wide_pad("", "  -> lpf(6000, 0.2)", true)),
        ("bus compressor", wide_pad("", "  -> compress(-20db, 3)", true)),
        ("master lpf", wide_pad("", "master { mix -> lpf(6000, 0.2) }", false)),
        ("master limiter", wide_pad("", "master { mix -> limit(-3db) }", false)),
    ];
    let mut narrowed = Vec::new();
    for (name, source) in cases.iter() {
        let c = pad_correlation(source);
        if c > alone + 0.1 {
            narrowed.push(format!("{name}: correlation {c:.3} (alone {alone:.3})"));
        }
    }
    assert!(narrowed.is_empty(), "these effects narrow a wide pad:\n{}", narrowed.join("\n"));
}

#[test]
fn a_reverb_on_a_mono_track_comes_out_wide() {
    let source = "pattern p = { C4:4 r:4 r:2 }\n\
                  synth keys = saw(@pitch) -> adsr(0.005, 0.1, 0.5, 0.1) -> reverb(0.7, 0.4, 1.0)\n\
                  track t { keys plays p }\n\
                  section s { t }\n\
                  song sng { ctx tempo = 120\n s }\n\
                  play(sng)\n";
    let (l, r) = render_stereo(source, 2.0);
    let c = correlation(&l[(0.6 * SR) as usize..], &r[(0.6 * SR) as usize..]);
    assert!(c < 0.5, "a reverb tail on a mono track must be wide, correlation={c:.3}");
}

// ── 2. Reverb ───────────────────────────────────────────────────────────────

fn reverb_ir(size: f64, damping: f64, seconds: f64) -> (Vec<f32>, Vec<f32>) {
    let mut reverb = Reverb::new(size, damping, 1.0);
    let x = impulse((seconds * SR) as usize);
    run_stereo(&mut reverb, &x, &x)
}

#[test]
fn reverb_tail_is_dense_by_100_ms() {
    let (l, r) = reverb_ir(0.6, 0.4, 1.0);
    let at = (0.1 * SR) as usize;
    let half = (0.01 * SR) as usize;
    for (side, h) in [("left", &l), ("right", &r)] {
        let d = echo_density(h, at, half);
        assert!(d > 0.85, "{side} echo density at 100 ms must be near 1, got {d:.3}");
    }
}

#[test]
fn reverb_tail_has_no_metallic_ring() {
    // Without damping the tail should be as flat as noise, so any peak far
    // above the median is a ringing mode.
    for size in [0.3, 0.6, 1.0] {
        let (l, r) = reverb_ir(size, 0.0, 2.0);
        for h in [&l, &r] {
            let worst = worst_tail_peak_db(&h[(0.1 * SR) as usize..(1.9 * SR) as usize]);
            assert!(worst < 12.0, "size {size}: a tail peak stands {worst:.1} dB above the median");
        }
    }
}

#[test]
fn reverb_left_and_right_are_decorrelated() {
    let (l, r) = reverb_ir(0.6, 0.4, 2.0);
    let range = (0.05 * SR) as usize..(1.5 * SR) as usize;
    let c = correlation(&l[range.clone()], &r[range]);
    assert!(c.abs() < 0.4, "the wet left and right must be decorrelated, correlation={c:.3}");
}

#[test]
fn reverb_passes_no_dc() {
    // The sum of an impulse response is the gain at 0 Hz.
    let (l, r) = reverb_ir(1.0, 0.0, 12.0);
    for (side, h) in [("left", &l), ("right", &r)] {
        let dc: f64 = h.iter().map(|&v| v as f64).sum();
        let energy = h.iter().map(|&v| (v as f64).powi(2)).sum::<f64>().sqrt();
        assert!(dc.abs() < 0.02 * energy.max(1e-9) + 1e-3, "{side} DC gain {dc:.4} (energy {energy:.4})");
    }
}

#[test]
fn reverb_size_spans_a_third_of_a_second_to_eight_seconds() {
    let (short, _) = reverb_ir(0.1, 0.0, 2.0);
    let (long, _) = reverb_ir(1.0, 0.0, 14.0);
    let t_short = t60_seconds(&short);
    let t_long = t60_seconds(&long);
    assert!((0.2..0.45).contains(&t_short), "size 0.1 must decay in about 0.3 s, got {t_short:.2} s");
    assert!((6.0..10.0).contains(&t_long), "size 1.0 must decay in about 8 s, got {t_long:.2} s");
}

#[test]
fn reverb_is_stable_at_every_parameter_value() {
    let x = noise((0.5 * SR) as usize, 9, 0.5);
    let mut input = x.clone();
    input.extend(std::iter::repeat(0.0).take((3.0 * SR) as usize));
    for size in [0.1, 0.5, 1.0, 2.0] {
        for damping in [0.0, 0.5, 1.0] {
            for diffusion in [0.0, 0.5, 1.0] {
                let mut reverb = Reverb::new(size, damping, 1.0).with_diffusion(diffusion);
                let (l, r) = run_stereo(&mut reverb, &input, &input);
                assert!(l.iter().chain(&r).all(|v| v.is_finite()), "non-finite output at {size}/{damping}/{diffusion}");
                let peak = l.iter().chain(&r).fold(0.0f32, |m, v| m.max(v.abs()));
                assert!(peak < 4.0, "runaway output {peak} at {size}/{damping}/{diffusion}");
                let end = &l[l.len() - (0.2 * SR) as usize..];
                let start = &l[(0.5 * SR) as usize..(0.7 * SR) as usize];
                assert!(rms(end) < rms(start), "the tail must decay at {size}/{damping}/{diffusion}");
            }
        }
    }
}

/// Largest jump between neighbouring samples.
fn max_step(x: &[f32]) -> f32 {
    x.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max)
}

#[test]
fn changing_reverb_parameters_neither_clicks_nor_clears_the_tail() {
    // Ring the reverb with a burst, then sweep every parameter while the
    // tail decays. The tail must keep its level and must not jump.
    let burst = noise((0.3 * SR) as usize, 11, 0.5);
    let mut input = burst.clone();
    input.extend(std::iter::repeat(0.0).take((1.2 * SR) as usize));

    let mut steady = Reverb::new(0.6, 0.4, 1.0);
    let (steady_l, _) = run_stereo(&mut steady, &input, &input);

    let mut swept = Reverb::new(0.6, 0.4, 1.0);
    let mut pool = BufferPool::new(BLOCK, 4);
    let mut out = Vec::new();
    let mut block = vec![0.0f32; BLOCK * 2];
    let mut result = vec![0.0f32; BLOCK * 2];
    for (n, chunk) in input.chunks(BLOCK).enumerate() {
        if n * BLOCK > (0.35 * SR) as usize && n % 8 == 0 {
            let k = (n / 8) % 4;
            swept.set_param("size", [0.2, 1.0, 0.5, 1.5][k]);
            swept.set_param("damping", [0.0, 0.9, 0.3, 0.6][k]);
            swept.set_param("diffusion", [0.2, 1.0, 0.6, 0.0][k]);
            swept.set_param("predelay", [0.0, 0.05, 0.02, 0.1][k]);
        }
        for (i, &v) in chunk.iter().enumerate() {
            block[2 * i] = v;
            block[2 * i + 1] = v;
        }
        let ctx = ProcessContext {
            sample_rate: SR,
            block_size: chunk.len(),
            channels: 2,
            buffers: &mut pool,
            time_samples: (n * BLOCK) as u64,
            tempo: 120.0,
            time_sig: (4, 4),
            tempo_map: &[],
            mod_sources: None,
        };
        swept.process(&ctx, &[&block[..2 * chunk.len()]], &mut result[..2 * chunk.len()]);
        out.extend(result[..2 * chunk.len()].iter().step_by(2));
    }
    let tail = (0.35 * SR) as usize..(1.3 * SR) as usize;
    let steady_step = max_step(&steady_l[tail.clone()]);
    let swept_step = max_step(&out[tail.clone()]);
    assert!(
        swept_step < 2.0 * steady_step,
        "parameter changes must not click: largest step {swept_step:.4}, steady {steady_step:.4}"
    );
    let after = (0.5 * SR) as usize..(0.7 * SR) as usize;
    let ratio = rms(&out[after.clone()]) / rms(&steady_l[after]);
    assert!(ratio > 0.3, "parameter changes must not clear the tail, level ratio {ratio:.3}");
}

// ── 3. Chorus ───────────────────────────────────────────────────────────────

#[test]
fn chorus_widens_a_mono_input() {
    let x = noise(2 * SR as usize, 5, 0.3);
    let mut chorus = Chorus::new(1.5, 5.0, 0.5);
    let (l, r) = run_stereo(&mut chorus, &x, &x);
    let c = correlation(&l[SR as usize / 2..], &r[SR as usize / 2..]);
    assert!(c < 0.8, "a chorus on a mono input must come out wide, correlation={c:.3}");
}

/// Share of 200 Hz to 8 kHz where the chorus' response at one instant lies
/// more than 10 dB under its median. A single swept tap has about a fifth of
/// the band in deep notches.
fn chorus_notch_share(rate: f64, depth: f64, mix: f64) -> f64 {
    let warm = (0.25 * SR) as usize;
    let window = 4096;
    let mut x = vec![0.0f32; warm + window];
    x[warm] = 1.0;
    let mut chorus = Chorus::new(rate, depth, mix);
    let (l, _) = run_stereo(&mut chorus, &x, &x);
    let h = &l[warm..warm + window];
    let mut buf: Vec<Complex<f64>> = h.iter().map(|&v| Complex::new(v as f64, 0.0)).collect();
    FftPlanner::new().plan_fft_forward(window).process(&mut buf);
    let bin_hz = SR / window as f64;
    let mags: Vec<f64> = ((200.0 / bin_hz) as usize..(8000.0 / bin_hz) as usize)
        .map(|k| buf[k].norm())
        .collect();
    let mut sorted = mags.clone();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let median = sorted[sorted.len() / 2];
    mags.iter().filter(|&&m| m < median * 10f64.powf(-10.0 / 20.0)).count() as f64 / mags.len() as f64
}

#[test]
fn chorus_has_no_single_sweeping_notch() {
    let share = chorus_notch_share(0.1, 5.0, 0.5);
    assert!(share < 0.08, "{:.1}% of the band lies in notches deeper than 10 dB", share * 100.0);
}

// ── 4. Limiter and compressor ───────────────────────────────────────────────

#[test]
fn limiter_holds_the_ceiling_without_distorting_a_sine() {
    let ceiling_db = -6.0;
    let ceiling = 10f64.powf(ceiling_db / 20.0);
    let len = 2 * SR as usize;
    let x = sine(len, 220.0, 2.0 * ceiling);
    let mut limiter = Limiter::new(ceiling_db, 0.05);
    let (l, r) = run_stereo(&mut limiter, &x, &x);
    let peak = l.iter().chain(&r).fold(0.0f32, |m, v| m.max(v.abs())) as f64;
    assert!(peak <= ceiling * 1.0001, "the limiter output peaks at {:.3} dB over a {ceiling_db} dB ceiling", db(peak));
    let thd = thd_db(&l[SR as usize..], 220.0);
    assert!(thd < -60.0, "limiter THD on a 220 Hz sine 6 dB over the ceiling: {thd:.1} dB");
}

#[test]
fn limiter_never_exceeds_the_ceiling_on_transients() {
    let ceiling = 10f64.powf(-1.0 / 20.0) as f32;
    let mut x = noise(SR as usize, 21, 0.2);
    for (i, v) in x.iter_mut().enumerate() {
        if i % 5000 < 3 {
            *v = if i % 2 == 0 { 3.0 } else { -3.0 };
        }
    }
    let mut limiter = Limiter::new(-1.0, 0.05);
    let (l, r) = run_stereo(&mut limiter, &x, &x);
    let peak = l.iter().chain(&r).fold(0.0f32, |m, v| m.max(v.abs()));
    assert!(peak <= ceiling * 1.0001, "peak {peak:.4} over ceiling {ceiling:.4}");
}

#[test]
fn compressor_with_fast_settings_keeps_a_low_note_clean() {
    let len = 2 * SR as usize;
    let x = sine(len, 110.0, 0.5);
    let mut compressor = Compressor::new(-20.0, 4.0, 0.005, 0.05);
    let (l, _) = run_stereo(&mut compressor, &x, &x);
    let gain = rms(&l[SR as usize..]) / rms(&x[SR as usize..]);
    assert!(db(gain) < -6.0, "the compressor must compress, gain {:.1} dB", db(gain));
    let thd = thd_db(&l[SR as usize..], 110.0);
    assert!(thd < -40.0, "compressor THD at 5 ms attack / 50 ms release on 110 Hz: {thd:.1} dB");
}

#[test]
fn a_master_limiter_does_not_shift_a_render_in_time() {
    // The limiter looks 5 ms ahead, so it delays what passes through it. A
    // render skips that delay, so a note lands on the same sample with or
    // without the limiter. The ceiling sits above the signal, so the limiter
    // passes it unchanged.
    let song = |master: &str| {
        format!(
            "pattern p = {{ r:4 C4:4 }}\n\
             synth keys = saw(@pitch) -> adsr(0.001, 0.1, 0.5, 0.1)\n\
             track t {{ keys plays p }}\n\
             section s {{ t }}\n\
             song sng {{ ctx tempo = 120\n s }}\n\
             {master}\n\
             play(sng)\n"
        )
    };
    let (plain_l, _) = render_stereo(&song(""), 1.2);
    let (limited_l, _) = render_stereo(&song("master { mix -> limit(0db, 0.05) }"), 1.2);
    let worst = plain_l
        .iter()
        .zip(&limited_l)
        .map(|(a, b)| (a - b).abs())
        .fold(0.0f32, f32::max);
    assert!(worst < 1e-5, "the limited render is shifted or changed: largest difference {worst}");
}

// ── 5. DC ───────────────────────────────────────────────────────────────────

#[test]
fn drive_and_saturate_add_no_dc() {
    let len = 2 * SR as usize;
    // 100 Hz fits a whole number of periods in a second.
    let x = sine(len, 100.0, 0.1);
    let mut stages: Vec<(&str, Box<dyn Processor>)> = vec![
        ("drive", Box::new(Drive::new(3.0))),
        ("saturate tape", Box::new(Saturate::new(0.5).with_mode(SaturateMode::Tape))),
        ("saturate tube", Box::new(Saturate::new(0.5).with_mode(SaturateMode::Tube))),
        ("saturate hard", Box::new(Saturate::new(0.9).with_mode(SaturateMode::Hard))),
        ("exciter", Box::new(Exciter::new(1.0, 1000.0, 1.0).with_color(1.0))),
        ("wavefolder", Box::new(Wavefolder::new(3.0).with_symmetry(0.8))),
    ];
    for (name, fx) in stages.iter_mut() {
        let (l, _) = run_stereo(fx.as_mut(), &x, &x);
        let tail = &l[SR as usize..];
        let mean = tail.iter().map(|&v| v as f64).sum::<f64>() / tail.len() as f64;
        assert!(mean.abs() < 1e-4, "{name} leaves DC {mean:.5} on a 0.1 sine");
    }
}

#[test]
fn saturate_at_amount_zero_passes_the_signal_unchanged() {
    let x = noise(SR as usize / 4, 13, 0.9);
    for mode in [SaturateMode::Tape, SaturateMode::Tube, SaturateMode::Hard] {
        let mut saturate = Saturate::new(0.0).with_mode(mode);
        let (l, _) = run_stereo(&mut saturate, &x, &x);
        let worst = l.iter().zip(&x).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
        assert!(worst < 1e-6, "saturate at amount 0 changes the signal by {worst}");
    }
}

// ── 6. A full render keeps the tail ─────────────────────────────────────────

/// A one-beat note at 120 BPM through a long reverb: the note ends at 0.5 s.
const LONG_TAIL_SONG: &str = "pattern p = { C4:4 }\n\
     synth keys = saw(@pitch) -> adsr(0.005, 0.1, 0.5, 0.3) -> reverb(0.9, 0.3, 0.5)\n\
     track t { keys plays p }\n\
     section s { t }\n\
     song sng { ctx tempo = 120\n s }\n\
     play(sng)\n";

#[test]
fn a_full_render_keeps_the_tail_until_it_is_silent() {
    let config = RenderConfig { sample_rate: SR, duration_seconds: 0.1, channels: 2, rng_seed: Some(1) };
    let samples = render_to_samples(LONG_TAIL_SONG, &config).expect("render");
    let frames = samples.len() / 2;
    let seconds = frames as f64 / SR;
    // The reverb rings for seconds after the note. The render must not stop
    // while it is still audible.
    let at_1_5 = &samples[(1.5 * SR) as usize * 2..(1.6 * SR) as usize * 2];
    assert!(seconds > 1.6, "the render ends at {seconds:.2} s, inside the reverb tail");
    assert!(db(rms(at_1_5)) > -60.0, "the tail at 1.5 s must still sound");
    let last = &samples[samples.len() - (0.05 * SR) as usize * 2..];
    let peak = last.iter().fold(0.0f32, |m, v| m.max(v.abs())) as f64;
    assert!(db(peak) < -72.0, "the render must end once the tail is below -72 dBFS, last peak {:.1} dB", db(peak));
    assert!(seconds < 0.5 + 10.5, "the tail is limited to 10 s, render lasts {seconds:.2} s");
}

#[test]
fn a_capped_render_still_returns_exactly_the_requested_length() {
    let config = RenderConfig { sample_rate: SR, duration_seconds: 0.75, channels: 2, rng_seed: Some(1) };
    let samples = render_to_samples_capped(LONG_TAIL_SONG, &config).expect("render");
    assert_eq!(samples.len(), (0.75 * SR) as usize * 2);
}

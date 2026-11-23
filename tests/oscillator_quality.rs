//! Measured quality of the band-limited oscillators and the plucked string.
//!
//! Aliasing: each oscillator plays an A for one second at 44.1 kHz. Every A
//! from A4 up is a whole number of hertz, so with a one-second window every
//! harmonic, and every alias that folds back from above Nyquist, lands exactly
//! on an FFT bin. The strongest bin that is not a harmonic is the strongest
//! alias, given in dB below the fundamental (dBc).
//!
//! Tuning: the plucked string plays a note and its fundamental is measured
//! from the spectrum, in cents from the note.

use lovelace::audio::{BufferPool, ProcessContext, Processor};
use lovelace::stdlib::*;
use rustfft::{num_complex::Complex, FftPlanner};

const SR: f64 = 44100.0;
const BLOCK: usize = 256;

const A4: f64 = 440.0;
const A5: f64 = 880.0;
const A6: f64 = 1760.0;
const A7: f64 = 3520.0;

/// Render `seconds` of a source processor in mono, in 256-sample blocks.
fn render(osc: &mut dyn Processor, seconds: f64) -> Vec<f32> {
    let mut pool = BufferPool::new(BLOCK, 4);
    let total = (seconds * SR) as usize;
    let mut out = Vec::with_capacity(total);
    let mut block = vec![0.0f32; BLOCK];
    let mut time = 0u64;
    while out.len() < total {
        let ctx = ProcessContext {
            sample_rate: SR,
            block_size: BLOCK,
            channels: 1,
            buffers: &mut pool,
            time_samples: time,
            tempo: 120.0,
            time_sig: (4, 4),
            tempo_map: &[],
            mod_sources: None,
        };
        osc.process(&ctx, &[], &mut block);
        out.extend_from_slice(&block);
        time += BLOCK as u64;
    }
    out.truncate(total);
    out
}

/// The strongest partial that is not a harmonic of `f0`, in dB relative to the
/// fundamental. `signal` must hold at least 1.25 s; the last second is used.
fn strongest_alias_dbc(signal: &[f32], f0: f64) -> f64 {
    let n = SR as usize;
    let seg = &signal[signal.len() - n..];
    let mut buf: Vec<Complex<f64>> = seg.iter().map(|&x| Complex::new(x as f64, 0.0)).collect();
    FftPlanner::new().plan_fft_forward(n).process(&mut buf);
    let mag: Vec<f64> = buf[..n / 2].iter().map(|c| c.norm()).collect();
    let f0_bin = f0.round() as usize;
    let fundamental = mag[f0_bin];
    let mut worst = 0.0f64;
    for (k, &m) in mag.iter().enumerate().skip(20) {
        if k % f0_bin == 0 {
            continue;
        }
        worst = worst.max(m);
    }
    20.0 * (worst / fundamental).log10()
}

fn alias_table(name: &str, make: &dyn Fn(f64) -> Box<dyn Processor>) -> Vec<(f64, f64)> {
    [A4, A5, A6, A7]
        .iter()
        .map(|&f| {
            let mut osc = make(f);
            let x = render(osc.as_mut(), 1.25);
            let dbc = strongest_alias_dbc(&x, f);
            eprintln!("{name:<22} {f:>6.0} Hz  strongest alias {dbc:>7.1} dBc");
            (f, dbc)
        })
        .collect()
}

fn assert_alias_below(name: &str, make: &dyn Fn(f64) -> Box<dyn Processor>, limits: &[(f64, f64)]) {
    let table = alias_table(name, make);
    for &(f, limit) in limits {
        let dbc = table.iter().find(|(g, _)| *g == f).unwrap().1;
        assert!(dbc < limit, "{name} at {f} Hz: strongest alias {dbc:.1} dBc, must be below {limit} dBc");
    }
}

// ── Saw, square, triangle, supersaw ─────────────────────────────────────────

#[test]
fn the_saw_aliases_below_60_dbc_up_to_a6() {
    assert_alias_below("saw", &|f| Box::new(Saw::new(f)), &[(A4, -60.0), (A5, -60.0), (A6, -60.0)]);
}

#[test]
fn the_square_aliases_below_60_dbc_up_to_a6() {
    assert_alias_below("square", &|f| Box::new(Square::new(f)), &[(A4, -60.0), (A5, -60.0), (A6, -60.0)]);
}

#[test]
fn a_narrow_pulse_aliases_below_60_dbc_up_to_a6() {
    assert_alias_below(
        "pulse 25%",
        &|f| Box::new(Square::with_pulse_width(f, 0.25)),
        &[(A4, -60.0), (A5, -60.0), (A6, -60.0)],
    );
}

#[test]
fn the_triangle_aliases_below_60_dbc_up_to_a6() {
    assert_alias_below("triangle", &|f| Box::new(Triangle::new(f)), &[(A4, -60.0), (A5, -60.0), (A6, -60.0)]);
}

/// One supersaw voice is the same band-limited saw.
#[test]
fn a_one_voice_supersaw_aliases_below_60_dbc_up_to_a6() {
    assert_alias_below(
        "supersaw 1 voice",
        &|f| Box::new(SuperSaw::new(f, 1, 0.0)),
        &[(A4, -60.0), (A5, -60.0), (A6, -60.0)],
    );
}

/// The band-limited saw keeps its level and its harmonics: from the
/// fundamental to the 36th harmonic of A4 (15.8 kHz), each sits within 0.5 dB
/// of an ideal saw.
#[test]
fn the_saw_keeps_the_spectrum_of_a_saw() {
    let x = render(&mut Saw::new(A4), 1.25);
    let n = SR as usize;
    let seg = &x[x.len() - n..];
    let mut buf: Vec<Complex<f64>> = seg.iter().map(|&s| Complex::new(s as f64, 0.0)).collect();
    FftPlanner::new().plan_fft_forward(n).process(&mut buf);
    // An ideal saw from -1 to 1 has harmonic amplitudes 2/(pi k).
    for k in [1usize, 5, 20, 36] {
        let amplitude = buf[440 * k].norm() * 2.0 / n as f64;
        let ideal = 2.0 / (std::f64::consts::PI * k as f64);
        let error_db = 20.0 * (amplitude / ideal).log10();
        assert!(error_db.abs() < 0.5, "harmonic {k} of the saw is {error_db:+.2} dB from an ideal saw");
    }
    let mean = seg.iter().map(|&s| s as f64).sum::<f64>() / n as f64;
    assert!(mean.abs() < 1e-3, "the saw must carry no DC: mean {mean}");
}

// ── Wavetable ───────────────────────────────────────────────────────────────

/// Every frame of the built-in morph bank stays below -70 dBc up to A7.
#[test]
fn the_wavetable_bank_aliases_below_70_dbc_up_to_a7() {
    let mut failures = Vec::new();
    for (label, morph) in [("wavetable triangle", 1.0 / 3.0), ("wavetable saw", 2.0 / 3.0), ("wavetable square", 1.0)] {
        for (f, dbc) in alias_table(label, &move |f| Box::new(WavetableMorph::new(f, morph))) {
            if dbc >= -70.0 {
                failures.push(format!("{label} at {f} Hz: {dbc:.1} dBc"));
            }
        }
    }
    assert!(failures.is_empty(), "the wavetable bank must alias below -70 dBc: {failures:?}");
}

/// A frame from a file is band-limited too. A naive (not band-limited) saw
/// cycle has every harmonic up to the table's length.
#[test]
fn a_wavetable_from_frames_aliases_below_70_dbc_up_to_a7() {
    let naive_saw: Vec<f32> = (0..2048).map(|i| 2.0 * i as f32 / 2048.0 - 1.0).collect();
    assert_alias_below(
        "wavetable naive frame",
        &move |f| Box::new(WavetableMorph::from_frames(vec![naive_saw.clone()], f, 0.0)),
        &[(A4, -70.0), (A5, -70.0), (A6, -70.0), (A7, -70.0)],
    );
}

/// Low notes keep their top octave: an A2 saw frame still has harmonics
/// above 12 kHz.
#[test]
fn a_low_wavetable_note_keeps_its_highs() {
    let f = 110.0;
    let x = render(&mut WavetableMorph::new(f, 2.0 / 3.0), 1.25);
    let n = SR as usize;
    let seg = &x[x.len() - n..];
    let mut buf: Vec<Complex<f64>> = seg.iter().map(|&s| Complex::new(s as f64, 0.0)).collect();
    FftPlanner::new().plan_fft_forward(n).process(&mut buf);
    let fundamental = buf[110].norm();
    let high = buf[110 * 110].norm(); // 12.1 kHz
    let db = 20.0 * (high / fundamental).log10();
    assert!(db > -60.0, "the 110th harmonic of an A2 saw frame must sound: {db:.1} dBc");
}

// ── Plucked string ──────────────────────────────────────────────────────────

/// Fundamental of `x` near `f0`, from a zero-padded spectrum with parabolic
/// peak interpolation.
fn measured_fundamental(x: &[f32], f0: f64) -> f64 {
    let n = 1 << 18;
    let len = x.len().min(n);
    let mut buf: Vec<Complex<f64>> = (0..n)
        .map(|i| {
            if i < len {
                let w = 0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / len as f64).cos();
                Complex::new(x[i] as f64 * w, 0.0)
            } else {
                Complex::new(0.0, 0.0)
            }
        })
        .collect();
    FftPlanner::new().plan_fft_forward(n).process(&mut buf);
    let bin = SR / n as f64;
    let lo = (f0 * 0.9 / bin) as usize;
    let hi = (f0 * 1.1 / bin) as usize;
    let k = (lo..hi).max_by(|&a, &b| buf[a].norm().total_cmp(&buf[b].norm())).unwrap();
    let (a, b, c) = (buf[k - 1].norm().ln(), buf[k].norm().ln(), buf[k + 1].norm().ln());
    let delta = 0.5 * (a - c) / (a - 2.0 * b + c);
    (k as f64 + delta) * bin
}

fn cents(measured: f64, target: f64) -> f64 {
    1200.0 * (measured / target).log2()
}

#[test]
fn the_plucked_string_is_in_tune_within_3_cents_up_to_a7() {
    let mut worst: f64 = 0.0;
    for midi in [45u8, 52, 57, 64, 69, 76, 81, 88, 93, 100, 105] {
        let f0 = 440.0 * 2f64.powf((midi as f64 - 69.0) / 12.0);
        for damping in [0.0, 0.5] {
            let mut pluck = Pluck::new(f0, 0.999, damping, 1.0);
            let x = render(&mut pluck, 0.5);
            let error = cents(measured_fundamental(&x, f0), f0);
            eprintln!("pluck midi {midi:>3} {f0:>8.2} Hz damping {damping}: {error:+6.2} cents");
            worst = worst.max(error.abs());
        }
    }
    assert!(worst < 3.0, "the plucked string must stay within 3 cents: worst {worst:.2} cents");
}

/// A pluck retuned through `set_param("freq")` (how a synth voice plays a
/// note) is in tune too.
#[test]
fn a_retuned_pluck_is_in_tune() {
    let mut pluck = Pluck::new(220.0, 0.999, 0.3, 1.0);
    let f0 = 2093.0; // C7
    pluck.set_param("freq", f0 as f32);
    pluck.reset();
    let x = render(&mut pluck, 0.5);
    let error = cents(measured_fundamental(&x, f0), f0);
    assert!(error.abs() < 3.0, "a retuned pluck must be in tune: {error:+.2} cents");
}

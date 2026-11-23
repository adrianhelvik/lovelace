//! Measured responses of the effects the DAW draws, kept in one JSON file
//! that the DAW's TypeScript curves are checked against
//! (`daw/src/effectResponse.fixture.test.ts`).
//!
//! Each case builds the processor the way the `.lace` call the DAW writes
//! builds it (see `define_native_variadic` in `src/vm/dispatch.rs`), runs a
//! test signal through it, and measures the output:
//!
//! - filters and EQs: the impulse response, read at each frequency with a
//!   direct Fourier sum,
//! - dynamics: the output peak of a steady 1 kHz sine at each input peak,
//! - delay: the time and level of each echo of an impulse,
//! - reverb: the time the low end of the tail takes to fall by 60 dB.
//!
//! The test compares the measurements with the committed file. To write the
//! file again after a change to an effect, run
//! `UPDATE_EFFECT_RESPONSE=1 cargo test --test effect_response_fixture`.

use lovelace::audio::{BufferPool, ProcessContext, Processor};
use lovelace::stdlib::*;
use serde_json::{json, Value};
use std::f64::consts::PI;
use std::path::PathBuf;

const SR: f64 = 48000.0;
const BLOCK: usize = 256;

fn fixture_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("daw/src/testing/effectResponse.fixture.json")
}

/// Run `processor` over a stereo signal in blocks, as an effect chain does.
fn run_stereo(processor: &mut dyn Processor, left: &[f32], right: &[f32]) -> (Vec<f32>, Vec<f32>) {
    processor.prepare(SR, BLOCK);
    let mut pool = BufferPool::new(BLOCK, 4);
    let (mut out_l, mut out_r) = (Vec::with_capacity(left.len()), Vec::with_capacity(left.len()));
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

/// The processor a DAW effect plays through, built as its `.lace` call
/// builds it.
fn build(kind: &str, p: &[f64]) -> Box<dyn Processor> {
    match kind {
        "lpf" | "hpf" => {
            let slope = p.get(2).copied().unwrap_or(12.0);
            if slope > 12.0 {
                let steep = if kind == "lpf" { SteepKind::LowPass } else { SteepKind::HighPass };
                Box::new(SteepFilter::new(steep, p[0], p[1], slope as u32))
            } else if kind == "lpf" {
                Box::new(Lpf::new(p[0], p[1]))
            } else {
                Box::new(Hpf::new(p[0], p[1]))
            }
        }
        "bpf" => Box::new(Bpf::new(p[0], p[1])),
        "ladder" => Box::new(LadderFilter::new(p[0], p[1])),
        "eq" => Box::new(Eq::new().low_shelf(p[0], p[1]).high_shelf(p[2], p[3])),
        "eq_peak" => Box::new(Eq::new().add_band(p[0], p[1], p[2])),
        "tilt" => Box::new(TiltEq::new(p[0], p[1], p[2])),
        "equalizer" => Box::new(Equalizer::from_values(p)),
        "mono_below" => Box::new(MonoBelow::new(p[0])),
        "compress" => {
            let detector = if p[6] >= 0.5 { Detector::Rms } else { Detector::Peak };
            Box::new(
                Compressor::new(p[0], p[1], p[2], p[3])
                    .with_makeup(p[4])
                    .with_knee(p[5])
                    .with_detector(detector, 0.05)
                    .with_detector_hpf(p[7])
                    .with_mix(p[8]),
            )
        }
        "gate" => Box::new(Gate::new(p[0], p[1], p[2], 0.0, 1.0)),
        "clip" => Box::new(SoftClipper::new(p[0], p[1])),
        "limit" => Box::new(Limiter::new(p[0], p[1])),
        "delay" => Box::new(Delay::new(p[0], p[1], p[2])),
        "reverb" => Box::new(Reverb::new(p[0], p[1], p[2]).with_diffusion(0.5)),
        other => panic!("no processor for {other}"),
    }
}

/// The 28 stored numbers of an equalizer with the values `changes` sets,
/// by their names in the engine (`bell2_gain`), and every other value at its
/// default.
fn equalizer(changes: &[(&str, f64)]) -> Vec<f64> {
    use lovelace::stdlib::equalizer::{value_of_name, BANDS, VALUES_PER_BAND};
    let mut values: Vec<f64> = BANDS.iter().flat_map(|slot| slot.default.values(slot.kind)).collect();
    for (name, value) in changes {
        let (band, index) = value_of_name(name).unwrap_or_else(|| panic!("the equalizer has no value {name}"));
        values[band * VALUES_PER_BAND + index] = *value;
    }
    values
}

fn db(x: f64) -> f64 {
    20.0 * x.max(1e-12).log10()
}

/// Frequencies from 20 Hz to 20 kHz, three per octave, plus `extra`.
fn frequencies(extra: &[f64]) -> Vec<f64> {
    let mut freqs: Vec<f64> = (0..=30).map(|i| 20.0 * 2f64.powf(i as f64 / 3.0)).filter(|f| *f <= 20000.0).collect();
    freqs.extend_from_slice(extra);
    freqs.sort_by(|a, b| a.partial_cmp(b).unwrap());
    freqs.iter().map(|f| (f * 100.0).round() / 100.0).collect()
}

/// Magnitude in dB of an impulse response at each frequency.
fn magnitudes(impulse: &[f32], scale: f64, freqs: &[f64]) -> Vec<f64> {
    freqs
        .iter()
        .map(|f| {
            let w = 2.0 * PI * f / SR;
            let (mut re, mut im) = (0.0, 0.0);
            for (n, &h) in impulse.iter().enumerate() {
                let phase = w * n as f64;
                re += h as f64 * phase.cos();
                im -= h as f64 * phase.sin();
            }
            round3(db((re * re + im * im).sqrt() / scale))
        })
        .collect()
}

fn round3(x: f64) -> f64 {
    (x * 1000.0).round() / 1000.0
}

/// The frequency response of a filter or an EQ. A ladder filter bends loud
/// signals, so it gets a quiet impulse, and its curve is the quiet-signal
/// response. `mono_below` gets a signal on the side only: its curve is what
/// it leaves of the side.
fn frequency_case(kind: &str, params: &[f64], extra: &[f64]) -> Value {
    let freqs = frequencies(extra);
    let len = (2.0 * SR) as usize;
    let amp = if kind == "ladder" { 1e-4 } else { 1.0 };
    let mut impulse = vec![0.0f32; len];
    impulse[0] = amp as f32;
    let mut processor = build(kind, params);
    let response = if kind == "mono_below" {
        let opposite: Vec<f32> = impulse.iter().map(|x| -x).collect();
        let (l, r) = run_stereo(processor.as_mut(), &impulse, &opposite);
        l.iter().zip(&r).map(|(l, r)| 0.5 * (l - r)).collect::<Vec<f32>>()
    } else {
        run_stereo(processor.as_mut(), &impulse, &impulse).0
    };
    json!({ "effect": { "kind": kind, "params": params }, "freqs": freqs, "db": magnitudes(&response, amp, &freqs) })
}

/// Input peaks in dBFS for the level cases.
fn input_levels() -> Vec<f64> {
    (0..=20).map(|i| -60.0 + 3.0 * i as f64).collect()
}

/// The output peak of a steady 1 kHz sine at each input peak, measured over
/// the last 200 ms of two seconds.
fn level_case(kind: &str, params: &[f64]) -> Value {
    let len = (2.0 * SR) as usize;
    let tail = (0.2 * SR) as usize;
    let levels = input_levels();
    let out: Vec<f64> = levels
        .iter()
        .map(|level| {
            let amp = 10f64.powf(level / 20.0);
            let x: Vec<f32> = (0..len).map(|n| (amp * (2.0 * PI * 1000.0 * n as f64 / SR).sin()) as f32).collect();
            let mut processor = build(kind, params);
            let (y, _) = run_stereo(processor.as_mut(), &x, &x);
            let peak = y[len - tail..].iter().fold(0.0f64, |m, s| m.max(s.abs() as f64));
            round3(db(peak))
        })
        .collect();
    json!({ "effect": { "kind": kind, "params": params }, "inputDb": levels, "outputDb": out })
}

/// The time and the level of each echo of an impulse through a delay with
/// the wet signal only.
fn delay_case(params: &[f64]) -> Value {
    let len = (8.0 * SR) as usize;
    let mut impulse = vec![0.0f32; len];
    impulse[0] = 1.0;
    let mut processor = build("delay", params);
    let (y, _) = run_stereo(processor.as_mut(), &impulse, &impulse);
    let echoes: Vec<Value> = y
        .iter()
        .enumerate()
        .skip(1)
        .filter(|(_, s)| s.abs() > 1e-3)
        .take(16)
        .map(|(n, s)| json!({ "seconds": round3(n as f64 / SR * 1000.0) / 1000.0, "db": round3(db(s.abs() as f64)) }))
        .collect();
    json!({ "effect": { "kind": "delay", "params": params }, "echoes": echoes })
}

/// A one-pole low-pass at `freq`, run over `x`.
fn low_pass(x: &[f32], freq: f64) -> Vec<f64> {
    let a = (-2.0 * PI * freq / SR).exp();
    let mut y = 0.0;
    x.iter().map(|&s| { y = (1.0 - a) * s as f64 + a * y; y }).collect()
}

/// Seconds the energy of `tail` takes to fall from -5 dB to -35 dB, times
/// two: the time to fall by 60 dB.
fn decay_seconds(tail: &[f64]) -> f64 {
    let mut remaining: Vec<f64> = tail.iter().map(|s| s * s).collect();
    for i in (0..remaining.len() - 1).rev() {
        remaining[i] += remaining[i + 1];
    }
    let total = remaining[0];
    let at = |drop_db: f64| remaining.iter().position(|e| db(e.sqrt() / total.sqrt()) <= drop_db).unwrap_or(remaining.len());
    2.0 * (at(-35.0) - at(-5.0)) as f64 / SR
}

/// The decay of a reverb's tail below 300 Hz, from an impulse.
fn reverb_case(params: &[f64]) -> Value {
    let len = (20.0 * SR) as usize;
    let mut impulse = vec![0.0f32; len];
    impulse[0] = 1.0;
    let wet = [params[0], params[1], 1.0];
    let mut processor = build("reverb", &wet);
    let (y, _) = run_stereo(processor.as_mut(), &impulse, &impulse);
    json!({ "effect": { "kind": "reverb", "params": params }, "lowDecaySeconds": round3(decay_seconds(&low_pass(&y, 300.0))) })
}

fn measure() -> Value {
    let frequency = vec![
        frequency_case("lpf", &[1000.0, 0.0], &[1000.0]),
        frequency_case("lpf", &[1000.0, 0.4], &[1000.0]),
        frequency_case("lpf", &[2000.0, 0.4, 24.0], &[2000.0]),
        frequency_case("lpf", &[500.0, 0.7, 48.0], &[500.0]),
        frequency_case("lpf", &[8000.0, 1.0], &[8000.0]),
        frequency_case("hpf", &[150.0, 0.3], &[150.0]),
        frequency_case("hpf", &[400.0, 0.1, 24.0], &[400.0]),
        frequency_case("hpf", &[100.0, 0.0, 48.0], &[100.0]),
        frequency_case("bpf", &[1000.0, 0.5], &[1000.0]),
        frequency_case("bpf", &[3000.0, 1.0], &[3000.0]),
        frequency_case("bpf", &[200.0, 0.1], &[200.0]),
        // A narrow band: 10 is the Q of a sharp peak.
        frequency_case("bpf", &[2000.0, 10.0], &[1800.0, 2000.0, 2200.0]),
        frequency_case("ladder", &[1200.0, 0.5], &[1200.0]),
        frequency_case("ladder", &[500.0, 0.2], &[500.0]),
        frequency_case("ladder", &[3000.0, 0.8], &[3000.0]),
        frequency_case("eq", &[120.0, 6.0, 8000.0, -4.0], &[120.0, 8000.0]),
        frequency_case("eq", &[300.0, -12.0, 3000.0, 9.0], &[300.0, 3000.0]),
        frequency_case("eq_peak", &[1000.0, 6.0, 1.0], &[1000.0]),
        frequency_case("eq_peak", &[250.0, -9.0, 4.0], &[250.0]),
        frequency_case("eq_peak", &[5000.0, 12.0, 0.5], &[5000.0]),
        frequency_case("tilt", &[6.0, 1200.0, 1.0], &[1200.0]),
        frequency_case("tilt", &[-9.0, 300.0, 0.5], &[300.0]),
        frequency_case("mono_below", &[120.0], &[120.0]),
        frequency_case("mono_below", &[300.0], &[300.0]),
        // A bass: cut under 40 Hz and a dip in the low mids.
        frequency_case(
            "equalizer",
            &equalizer(&[("low_cut_on", 1.0), ("bell1_freq", 350.0), ("bell1_gain", -3.0), ("bell1_q", 0.8)]),
            &[40.0, 350.0],
        ),
        // Every band at work.
        frequency_case(
            "equalizer",
            &equalizer(&[
                ("low_cut_on", 1.0), ("low_cut_freq", 80.0), ("low_cut_slope", 48.0), ("low_cut_res", 0.3),
                ("low_shelf_freq", 120.0), ("low_shelf_gain", 4.0), ("low_shelf_q", 0.5),
                ("bell1_freq", 300.0), ("bell1_gain", -6.0), ("bell1_q", 2.0),
                ("bell2_freq", 1200.0), ("bell2_gain", 5.0), ("bell2_q", 0.7),
                ("bell3_freq", 5000.0), ("bell3_gain", -8.0), ("bell3_q", 6.0),
                ("high_shelf_freq", 9000.0), ("high_shelf_gain", 3.0), ("high_shelf_q", 1.0),
                ("high_cut_on", 1.0), ("high_cut_freq", 14000.0), ("high_cut_slope", 12.0), ("high_cut_res", 0.5),
            ]),
            &[80.0, 120.0, 300.0, 1200.0, 5000.0, 9000.0, 14000.0],
        ),
        // A band that is off is not heard, whatever its gain.
        frequency_case(
            "equalizer",
            &equalizer(&[("bell2_gain", 9.0), ("bell2_on", 0.0), ("low_shelf_gain", -12.0), ("high_cut_on", 1.0), ("high_cut_freq", 6000.0), ("high_cut_slope", 48.0)]),
            &[100.0, 1000.0, 6000.0],
        ),
    ];
    let level = vec![
        level_case("compress", &[-20.0, 4.0, 0.01, 0.1, 0.0, 6.0, 0.0, 0.0, 1.0]),
        level_case("compress", &[-30.0, 10.0, 0.001, 0.2, 6.0, 0.0, 0.0, 0.0, 1.0]),
        level_case("compress", &[-12.0, 2.0, 0.005, 0.1, 0.0, 12.0, 0.0, 0.0, 0.5]),
        level_case("compress", &[-24.0, 3.0, 0.02, 0.3, 3.0, 6.0, 1.0, 100.0, 1.0]),
        level_case("gate", &[-36.0, 0.004, 0.08]),
        level_case("gate", &[-20.0, 0.001, 0.3]),
        level_case("clip", &[-1.0, 0.2]),
        level_case("clip", &[-6.0, 0.6]),
        level_case("clip", &[-3.0, 0.0]),
        level_case("limit", &[-1.0, 0.05]),
        level_case("limit", &[-6.0, 0.1]),
    ];
    let delay = vec![delay_case(&[0.25, 0.35, 1.0]), delay_case(&[0.3629, 0.6, 1.0])];
    let reverb = vec![reverb_case(&[0.6, 0.5, 0.3]), reverb_case(&[0.2, 0.2, 1.0]), reverb_case(&[1.0, 0.8, 0.5])];
    json!({ "sampleRate": SR, "frequency": frequency, "level": level, "delay": delay, "reverb": reverb })
}

/// Every number in `measured` within `tolerance` of the one at the same
/// place in `committed`, with the path of the first that is not.
fn compare(measured: &Value, committed: &Value, path: &str, tolerance: f64) -> Result<(), String> {
    match (measured, committed) {
        (Value::Number(a), Value::Number(b)) => {
            let (a, b) = (a.as_f64().unwrap(), b.as_f64().unwrap());
            if (a - b).abs() <= tolerance { Ok(()) } else { Err(format!("{path}: measured {a}, file has {b}")) }
        }
        (Value::Array(a), Value::Array(b)) if a.len() == b.len() => {
            a.iter().zip(b).enumerate().try_for_each(|(i, (a, b))| compare(a, b, &format!("{path}[{i}]"), tolerance))
        }
        (Value::Object(a), Value::Object(b)) if a.len() == b.len() => a.iter().try_for_each(|(key, value)| {
            let other = b.get(key).ok_or_else(|| format!("{path}.{key}: missing from the file"))?;
            compare(value, other, &format!("{path}.{key}"), tolerance)
        }),
        (a, b) if a == b => Ok(()),
        (a, b) => Err(format!("{path}: measured {a}, file has {b}")),
    }
}

#[test]
fn measured_effect_responses_match_the_committed_fixture() {
    let measured = measure();
    let path = fixture_path();
    if std::env::var_os("UPDATE_EFFECT_RESPONSE").is_some() {
        std::fs::write(&path, serde_json::to_string_pretty(&measured).unwrap() + "\n").unwrap();
        return;
    }
    let text = std::fs::read_to_string(&path).unwrap_or_else(|_| {
        panic!("{} is missing. Run UPDATE_EFFECT_RESPONSE=1 cargo test --test effect_response_fixture", path.display())
    });
    let committed: Value = serde_json::from_str(&text).unwrap();
    if let Err(difference) = compare(&measured, &committed, "fixture", 0.01) {
        panic!(
            "An effect sounds different from the committed fixture, so the DAW's pictures may no longer match it.\n{difference}\n\
             Check the change, then run UPDATE_EFFECT_RESPONSE=1 cargo test --test effect_response_fixture"
        );
    }
}

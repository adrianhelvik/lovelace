//! CPU cost of the sources, in nanoseconds per output sample.
//!
//! Run with `cargo test --release --test dsp_cost -- --ignored --nocapture`.
//! The 2-point polyBLEP saw is kept here as the reference the band-limited
//! oscillators are compared with.

use std::time::Instant;

use lovelace::audio::{BufferPool, DrumModel, DrumState, ProcessContext, Processor, SynthVoicePool};
use lovelace::stdlib::*;

const SR: f64 = 44100.0;
const BLOCK: usize = 256;
const SECONDS: f64 = 4.0;
/// Each cost is the fastest of this many runs, which filters out other load
/// on the machine.
const RUNS: usize = 5;

fn ctx<'a>(pool: &'a mut BufferPool, time: u64) -> ProcessContext<'a> {
    ProcessContext {
        sample_rate: SR,
        block_size: BLOCK,
        channels: 1,
        buffers: pool,
        time_samples: time,
        tempo: 120.0,
        time_sig: (4, 4),
        tempo_map: &[],
        mod_sources: None,
    }
}

/// Nanoseconds per sample of `p` over `SECONDS` of audio, the fastest of
/// `RUNS` runs.
fn cost(p: &mut dyn Processor) -> f64 {
    (0..RUNS).map(|_| cost_once(p)).fold(f64::MAX, f64::min)
}

fn cost_once(p: &mut dyn Processor) -> f64 {
    let mut pool = BufferPool::new(BLOCK, 4);
    let mut out = vec![0.0f32; BLOCK];
    let blocks = (SECONDS * SR) as usize / BLOCK;
    let start = Instant::now();
    let mut sink = 0.0f32;
    for b in 0..blocks {
        let c = ctx(&mut pool, (b * BLOCK) as u64);
        p.process(&c, &[], &mut out);
        sink += out[7];
    }
    let ns = start.elapsed().as_nanos() as f64 / (blocks * BLOCK) as f64;
    std::hint::black_box(sink);
    ns
}

/// The 2-point polyBLEP saw (Välimäki 2007) as a reference.
struct PolyBlepSaw {
    phase: f64,
    freq: f64,
}

impl Processor for PolyBlepSaw {
    fn process(&mut self, ctx: &ProcessContext, _inputs: &[&[f32]], output: &mut [f32]) {
        let inc = self.freq / ctx.sample_rate;
        for out in output.iter_mut() {
            let t = self.phase;
            let blep = if t < inc {
                let t = t / inc;
                2.0 * t - t * t - 1.0
            } else if t > 1.0 - inc {
                let t = (t - 1.0) / inc;
                t * t + 2.0 * t + 1.0
            } else {
                0.0
            };
            *out = (2.0 * t - 1.0 - blep) as f32;
            self.phase += inc;
            if self.phase >= 1.0 {
                self.phase -= 1.0;
            }
        }
    }
    fn set_param(&mut self, _name: &str, _value: f32) {}
    fn reset(&mut self) {}
}

#[test]
#[ignore]
fn print_source_costs() {
    for f in [110.0, 440.0, 3520.0] {
        eprintln!("saw, 2-point polyBLEP     {f:>6} Hz: {:>6.1} ns/sample", cost(&mut PolyBlepSaw { phase: 0.0, freq: f }));
        eprintln!("saw                       {f:>6} Hz: {:>6.1} ns/sample", cost(&mut Saw::new(f)));
        eprintln!("square                    {f:>6} Hz: {:>6.1} ns/sample", cost(&mut Square::new(f)));
        eprintln!("triangle                  {f:>6} Hz: {:>6.1} ns/sample", cost(&mut Triangle::new(f)));
        eprintln!("sine                      {f:>6} Hz: {:>6.1} ns/sample", cost(&mut Sine::new(f)));
        eprintln!("supersaw 7 voices         {f:>6} Hz: {:>6.1} ns/sample", cost(&mut SuperSaw::new(f, 7, 25.0)));
        eprintln!("wavetable (saw frame)     {f:>6} Hz: {:>6.1} ns/sample", cost(&mut WavetableMorph::new(f, 2.0 / 3.0)));
        eprintln!("pluck                     {f:>6} Hz: {:>6.1} ns/sample", cost(&mut Pluck::new(f, 0.996, 0.5, 1.0)));
    }

    for (label, model) in [
        ("kick", DrumModel::kick(0.9)),
        ("snare", DrumModel::snare(0.5)),
        ("hat", DrumModel::hat(0.3)),
        ("clap", DrumModel::Clap),
    ] {
        let mut state = DrumState::with_seed(1);
        let mut out = vec![0.0f32; BLOCK];
        let mut samples = 0usize;
        let start = Instant::now();
        for _ in 0..2000 {
            state.trigger(model, 1.0, SR);
            for _ in 0..40 {
                state.render(&mut out);
                samples += BLOCK;
            }
        }
        let ns = start.elapsed().as_nanos() as f64 / samples as f64;
        eprintln!("drum {label:<20}            {ns:>6.1} ns/sample");
    }

    // A synth voice with a filter that follows the envelope runs its chain in
    // 16-sample steps. The same chain with a fixed filter runs once per block.
    for (label, follows) in [("saw -> lpf, one block", false), ("saw -> lpf_env, 16-sample steps", true)] {
        let lpf = if follows { Lpf::new(300.0, 0.3).with_env_depth(4000.0) } else { Lpf::new(300.0, 0.3) };
        let template: Vec<Box<dyn Processor>> = vec![Box::new(Saw::new(220.0)), Box::new(lpf)];
        let mut voices = SynthVoicePool::new(&template, 8, BLOCK, SR).expect("pool");
        let mut pool = BufferPool::new(BLOCK, 4);
        let blocks = (SECONDS * SR) as usize / BLOCK;
        let start = Instant::now();
        for b in 0..blocks {
            if b % 40 == 0 {
                for k in 0..8 {
                    voices.note_on(48 + k * 3, 0.9, Some((0.005, 0.3, 0.4, 0.2)));
                }
            }
            if b % 40 == 30 {
                for k in 0..8 {
                    voices.note_off(48 + k * 3);
                }
            }
            let c = ctx(&mut pool, (b * BLOCK) as u64);
            std::hint::black_box(voices.process(&c));
        }
        let ns = start.elapsed().as_nanos() as f64 / (blocks * BLOCK) as f64 / 8.0;
        eprintln!("voice {label:<32} {ns:>6.1} ns/sample per voice");
    }
}

/// Notes that start and end inside a block split the block for the voice
/// pool. This compares eight voices whose notes change on block boundaries
/// with the same voices when every block holds a note start and a note end at
/// frames inside the block.
#[test]
#[ignore]
fn print_cost_of_notes_inside_a_block() {
    for (label, inside) in [("notes on block boundaries", false), ("a start and an end inside every block", true)] {
        let template: Vec<Box<dyn Processor>> = vec![Box::new(Saw::new(220.0)), Box::new(Lpf::new(1200.0, 0.3))];
        let ns = (0..RUNS)
            .map(|_| {
                let mut voices = SynthVoicePool::new(&template, 8, BLOCK, SR).expect("pool");
                for k in 0..7 {
                    voices.note_on(48 + k * 3, 0.9, Some((0.005, 0.3, 0.4, 0.2)));
                }
                voices.reserve_events(16);
                let mut notes = [lovelace::audio::voice::VoiceId::new(), lovelace::audio::voice::VoiceId::new()];
                let mut pool = BufferPool::new(BLOCK, 4);
                let blocks = (SECONDS * SR) as usize / BLOCK;
                let start = Instant::now();
                for b in 0..blocks {
                    let pitch = 80 + (b % 2) as u8;
                    let previous = 80 + ((b + 1) % 2) as u8;
                    let envelope = Some((0.005, 0.3, 0.4, 0.2));
                    if inside {
                        voices.note_off_at(64, notes[(b + 1) % 2]);
                        notes[b % 2] = lovelace::audio::voice::VoiceId::new();
                        voices.note_on_at(192, notes[b % 2], pitch, 0.9, 0.0, envelope, Default::default());
                    } else {
                        voices.note_off(previous);
                        voices.note_on(pitch, 0.9, envelope);
                    }
                    let c = ctx(&mut pool, (b * BLOCK) as u64);
                    std::hint::black_box(voices.process(&c));
                }
                start.elapsed().as_nanos() as f64 / (blocks * BLOCK) as f64
            })
            .fold(f64::MAX, f64::min);
        eprintln!("eight voices, {label:<40} {ns:>6.1} ns/sample");
    }
}

/// Nanoseconds per stereo frame of the effect `p` on stereo noise, the
/// fastest of `RUNS` runs.
fn effect_cost(p: &mut dyn Processor) -> f64 {
    p.prepare(SR, BLOCK);
    let mut state = 17u64;
    let input: Vec<f32> = (0..2 * BLOCK)
        .map(|_| {
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            ((state >> 33) as f64 / (1u64 << 31) as f64 * 2.0 - 1.0) as f32 * 0.8
        })
        .collect();
    let mut out = vec![0.0f32; 2 * BLOCK];
    let blocks = (SECONDS * SR) as usize / BLOCK;
    (0..RUNS)
        .map(|_| {
            let mut pool = BufferPool::new(BLOCK, 4);
            let start = Instant::now();
            for b in 0..blocks {
                let c = ProcessContext {
                    sample_rate: SR,
                    block_size: BLOCK,
                    channels: 2,
                    buffers: &mut pool,
                    time_samples: (b * BLOCK) as u64,
                    tempo: 120.0,
                    time_sig: (4, 4),
                    tempo_map: &[],
                    mod_sources: None,
                };
                p.process(&c, &[&input], &mut out);
                std::hint::black_box(&out);
            }
            start.elapsed().as_nanos() as f64 / (blocks * BLOCK) as f64
        })
        .fold(f64::MAX, f64::min)
}

#[test]
#[ignore]
fn print_mastering_effect_costs() {
    let effects: Vec<(&str, Box<dyn Processor>)> = vec![
        ("compress (peak)", Box::new(Compressor::new(-20.0, 2.0, 0.01, 0.1))),
        ("compress (rms, detector hpf, mix)", Box::new(
            Compressor::new(-20.0, 2.0, 0.01, 0.1).with_detector(Detector::Rms, 0.05).with_detector_hpf(100.0).with_mix(0.5),
        )),
        ("limit (true peak)", Box::new(Limiter::new(-1.0, 0.05))),
        ("multiband, 4 bands", Box::new(MultibandCompressor::default_voicing())),
        ("clip", Box::new(SoftClipper::new(-1.0, 0.2))),
        ("width", Box::new(Width::new(1.5))),
        ("mono_below", Box::new(MonoBelow::new(120.0))),
        ("side(hpf(120))", Box::new(MidSide::new(MidSidePart::Side, vec![Box::new(Hpf::new(120.0, 0.0))]))),
        ("lpf slope 12", Box::new(Lpf::new(1000.0, 0.0))),
        ("lpf slope 24", Box::new(SteepFilter::new(SteepKind::LowPass, 1000.0, 0.0, 24))),
        ("lpf slope 48", Box::new(SteepFilter::new(SteepKind::LowPass, 1000.0, 0.0, 48))),
    ];
    for (name, mut effect) in effects {
        eprintln!("{name:<40} {:>6.1} ns per stereo frame", effect_cost(effect.as_mut()));
    }
}

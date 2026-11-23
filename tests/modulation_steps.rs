//! Modulation that moves within a note: an envelope that drives a filter's
//! cutoff, a bend or vibrato that drives an oscillator's pitch, and an LFO
//! that drives a filter through `hpf_mod`.
//!
//! The engine renders in blocks of 256 samples (5.8 ms). A modulation value
//! that only changes at block starts moves the cutoff or the pitch in steps
//! that a 50 ms sweep makes audible. Each test compares the engine's output
//! with a reference that updates the modulation at every sample, or with the
//! same render at a block size of 16.

use lovelace::audio::modulation::GraphParamModulator;
use lovelace::audio::{
    BufferPool, NoteExpression, NoteExpressionRange, ProcessContext, Processor, SynthVoicePool,
};
use lovelace::stdlib::*;

const SR: f64 = 44100.0;

fn ctx<'a>(pool: &'a mut BufferPool, block: usize, time: u64) -> ProcessContext<'a> {
    ProcessContext {
        sample_rate: SR,
        block_size: block,
        channels: 1,
        buffers: pool,
        time_samples: time,
        tempo: 120.0,
        time_sig: (4, 4),
        tempo_map: &[],
        mod_sources: None,
    }
}

/// Render `samples` of a voice pool's mono mix in blocks of `block`.
fn render_pool(pool: &mut SynthVoicePool, block: usize, samples: usize) -> Vec<f32> {
    let mut buffers = BufferPool::new(block, 4);
    let mut out = Vec::with_capacity(samples);
    let mut time = 0;
    while out.len() < samples {
        let c = ctx(&mut buffers, block, time);
        out.extend_from_slice(pool.process(&c));
        time += block as u64;
    }
    out.truncate(samples);
    out
}

/// Render `samples` of a processor over `input` in blocks of `block`.
fn render_processor(p: &mut dyn Processor, input: &[f32], block: usize) -> Vec<f32> {
    let mut buffers = BufferPool::new(block, 4);
    let mut out = vec![0.0f32; input.len()];
    let mut start = 0;
    while start < input.len() {
        let n = block.min(input.len() - start);
        let c = ctx(&mut buffers, n, start as u64);
        p.process(&c, &[&input[start..start + n]], &mut out[start..start + n]);
        start += n;
    }
    out
}

fn rms(x: &[f32]) -> f64 {
    (x.iter().map(|&s| s as f64 * s as f64).sum::<f64>() / x.len() as f64).sqrt()
}

/// Level of `a - b` relative to `b`, in dB.
fn error_db(a: &[f32], b: &[f32]) -> f64 {
    let diff: Vec<f32> = a.iter().zip(b).map(|(x, y)| x - y).collect();
    20.0 * (rms(&diff) / rms(b)).log10()
}

/// The exponential decay of SPEC 6.1.1: 1 at the start of the decay, 0 at its
/// end, falling 60 dB over the stage and shifted to end at exactly 0.
fn decay_level(age: usize, decay: usize) -> f32 {
    let pos = age as f32 / decay as f32;
    if pos >= 1.0 {
        return 0.0;
    }
    const K: f32 = 6.907_755;
    ((-K * pos).exp() - 0.001) / (1.0 - 0.001)
}

/// A filter whose cutoff follows the amp envelope (`lpf_env`) sweeps from
/// 8 kHz down to 150 Hz in 50 ms. The voice's output matches a reference that
/// moves the cutoff at every sample to within -30 dB.
#[test]
fn an_envelope_filter_sweep_follows_the_envelope_within_the_block() {
    let f0 = 110.0;
    let decay = (0.05 * SR) as usize;
    let template: Vec<Box<dyn Processor>> = vec![
        Box::new(Saw::new(f0)),
        Box::new(Lpf::new(150.0, 0.2).with_env_depth(8000.0)),
    ];
    let mut pool = SynthVoicePool::new(&template, 4, 256, SR).expect("pool");
    pool.note_on(45, 1.0, Some((0.0, 0.05, 0.0, 0.05)));
    let n = (0.06 * SR) as usize;
    let voice = render_pool(&mut pool, 256, n);

    // Reference: the same saw, and the cutoff moved at every sample.
    let mut saw = Saw::new(f0);
    saw.set_param("freq", f0 as f32);
    saw.reset();
    let raw = {
        let mut buffers = BufferPool::new(256, 4);
        let mut out = vec![0.0f32; n];
        for (i, chunk) in out.chunks_mut(256).enumerate() {
            let c = ctx(&mut buffers, chunk.len(), (i * 256) as u64);
            saw.process(&c, &[], chunk);
        }
        out
    };
    let mut lpf = Lpf::new(150.0, 0.2).with_env_depth(8000.0);
    let mut buffers = BufferPool::new(1, 4);
    let mut reference = vec![0.0f32; n];
    for i in 0..n {
        let env = decay_level(i, decay);
        lpf.set_param("env_mod", env);
        let c = ctx(&mut buffers, 1, i as u64);
        let mut y = [0.0f32];
        lpf.process(&c, &[&raw[i..i + 1]], &mut y);
        reference[i] = y[0] * env * 0.3;
    }

    let error = error_db(&voice, &reference);
    eprintln!("envelope filter sweep: {error:.1} dB against a per-sample sweep");
    assert!(
        error < -30.0,
        "the filter sweep must follow the envelope within the block: error {error:.1} dB against a per-sample sweep"
    );
}

/// A bend moves the pitch within the block: a voice rendered in 256-sample
/// blocks matches the same voice rendered in 16-sample blocks.
#[test]
fn a_bend_moves_the_pitch_within_the_block() {
    let render = |block: usize| {
        let template: Vec<Box<dyn Processor>> = vec![Box::new(Sine::new(440.0))];
        let mut pool = SynthVoicePool::new(&template, 2, block, SR).expect("pool");
        let expression = NoteExpression {
            bend: Some(NoteExpressionRange { from: 0.0, to: 12.0, ..Default::default() }),
            duration_samples: (0.2 * SR) as u64,
            tempo_bpm: 120.0,
            ..Default::default()
        };
        pool.note_on_expressive(57, 1.0, 0.0, Some((0.0, 0.0, 1.0, 0.05)), expression);
        render_pool(&mut pool, block, (0.2 * SR) as usize)
    };
    let coarse = render(256);
    let fine = render(16);
    let error = error_db(&coarse, &fine);
    eprintln!("bend: {error:.1} dB between 256- and 16-sample blocks");
    assert!(
        error < -60.0,
        "a bend must not depend on the block size: error {error:.1} dB between 256- and 16-sample blocks"
    );
}

/// `hpf_mod` moves its cutoff within the block: driven by a fast LFO, its
/// output in 256-sample blocks matches the output in 16-sample blocks.
#[test]
fn an_lfo_on_a_filter_moves_the_cutoff_within_the_block() {
    let input: Vec<f32> = (0..(0.3 * SR) as usize)
        .map(|i| ((i as f64 * 0.37).sin() * 0.5 + (i as f64 * 0.011).sin() * 0.5) as f32)
        .collect();
    let render = |block: usize| {
        let mut m = GraphParamModulator::new(Box::new(Hpf::new(1000.0, 0.3)), "freq", 1000.0, 900.0);
        m.set_mod_source(Box::new(lovelace::audio::Lfo::new(20.0, lovelace::audio::LfoShape::Sine)));
        render_processor(&mut m, &input, block)
    };
    let coarse = render(256);
    let fine = render(16);
    let error = error_db(&coarse, &fine);
    eprintln!("hpf_mod LFO: {error:.1} dB between 256- and 16-sample blocks");
    assert!(
        error < -60.0,
        "an LFO on a filter must not depend on the block size: error {error:.1} dB between 256- and 16-sample blocks"
    );
}

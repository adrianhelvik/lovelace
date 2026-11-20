//! Filters stay stable at every sample rate, and tails decay to zero instead
//! of to denormal numbers.

use lovelace::audio::{BufferPool, ProcessContext};
use lovelace::stdlib::{
    Bpf, Chorus, Delay, Eq, FilterMode, Hpf, LadderFilter, Lpf, LrHpf, LrLpf, Reverb, Svf, TiltEq,
};
use lovelace::Processor;

/// Run `processor` over `input` at `sample_rate`, one channel, in blocks of 256.
fn run(processor: &mut dyn Processor, input: &[f32], sample_rate: f64) -> Vec<f32> {
    let mut pool = BufferPool::new(256, 0);
    let mut out = vec![0.0f32; input.len()];
    for (inp, outp) in input.chunks(256).zip(out.chunks_mut(256)) {
        let ctx = ProcessContext {
            sample_rate,
            block_size: inp.len(),
            channels: 1,
            buffers: &mut pool,
            time_samples: 0,
            tempo: 120.0,
            time_sig: (4, 4),
            mod_sources: None,
        };
        processor.process(&ctx, &[inp], outp);
    }
    out
}

fn impulse(len: usize) -> Vec<f32> {
    let mut x = vec![0.0f32; len];
    x[0] = 1.0;
    x
}

/// Every filter, set to `cutoff`.
fn filters(cutoff: f64) -> Vec<(&'static str, Box<dyn Processor>)> {
    vec![
        ("lpf", Box::new(Lpf::new(cutoff, 0.3))),
        ("hpf", Box::new(Hpf::new(cutoff, 0.3))),
        ("bpf", Box::new(Bpf::new(cutoff, 0.7))),
        ("svf low-pass", Box::new(Svf::new(cutoff, 0.3, FilterMode::Lowpass))),
        ("svf high-pass", Box::new(Svf::new(cutoff, 0.3, FilterMode::Highpass))),
        ("ladder", Box::new(LadderFilter::new(cutoff, 0.3))),
        ("crossover low-pass", Box::new(LrLpf::new(cutoff))),
        ("crossover high-pass", Box::new(LrHpf::new(cutoff))),
        ("eq high shelf", Box::new(Eq::new().high_shelf(cutoff, 6.0))),
        ("eq band", Box::new(Eq::new().add_band(cutoff, 6.0, 1.0))),
        ("tilt eq", Box::new(TiltEq::new(6.0, cutoff, 1.0))),
    ]
}

#[test]
fn every_filter_stays_stable_with_a_cutoff_above_half_the_sample_rate() {
    for (sample_rate, cutoff) in [(22050.0, 15000.0), (8000.0, 5000.0), (44100.0, 30000.0)] {
        for (name, mut filter) in filters(cutoff) {
            let out = run(filter.as_mut(), &impulse(sample_rate as usize), sample_rate);
            let bad = out.iter().filter(|v| !v.is_finite()).count();
            let peak = out.iter().filter(|v| v.is_finite()).fold(0.0f32, |p, v| p.max(v.abs()));
            assert!(
                bad == 0 && peak < 4.0,
                "{name} at {sample_rate} Hz with cutoff {cutoff} Hz must stay stable: {bad} non-finite samples, peak {peak}"
            );
        }
    }
}

/// Every recursive processor whose tail could decay into denormal numbers.
fn tails() -> Vec<(&'static str, Box<dyn Processor>)> {
    let mut list = filters(1000.0);
    list.push(("delay", Box::new(Delay::new(0.05, 0.6, 0.5))));
    list.push(("reverb", Box::new(Reverb::new(0.6, 0.4, 0.5))));
    list.push(("chorus", Box::new(Chorus::new(0.5, 5.0, 0.5))));
    list
}

#[test]
fn filter_and_effect_tails_never_produce_denormal_numbers() {
    for (name, mut processor) in tails() {
        let out = run(processor.as_mut(), &impulse(8 * 44100), 44100.0);
        let denormals = out.iter().filter(|v| v.is_subnormal()).count();
        assert_eq!(denormals, 0, "the tail of {name} must decay to zero, it produced {denormals} denormal samples");
    }
}

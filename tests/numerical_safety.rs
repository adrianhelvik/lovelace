//! Filters stay stable at every sample rate, and tails decay to zero instead
//! of to denormal numbers.

use lovelace::audio::{BufferPool, ProcessContext};
use lovelace::stdlib::{
    Bitcrush, Bpf, Chorus, CombFilter, Compressor, DeEsser, Delay, Doubler, Drive, Eq, Exciter, FilterMode,
    Flanger, FormantFilter, Gate, Hpf, LadderFilter, Limiter, Lpf, LrHpf, LrLpf, Phaser, PitchShift, Reverb,
    Saturate, Stutter, Svf, TiltEq, Transient, Tremolo, Vibrato, Wavefolder, Detector, MidSide, MidSidePart,
    MonoBelow, MultibandCompressor, SoftClipper, SteepFilter, SteepKind, Width,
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
            tempo_map: &[],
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
        ("24 dB low-pass", Box::new(SteepFilter::new(SteepKind::LowPass, cutoff, 0.3, 24))),
        ("48 dB high-pass", Box::new(SteepFilter::new(SteepKind::HighPass, cutoff, 0.3, 48))),
        ("mono below", Box::new(MonoBelow::new(cutoff))),
        ("multiband", Box::new(MultibandCompressor::new(&[cutoff / 4.0, cutoff], &[], 6.0))),
    ]
}

/// Every processor with a recursive path: a filter, a feedback loop, an
/// envelope follower or a smoothing filter.
fn recursive_processors(cutoff: f64) -> Vec<(&'static str, Box<dyn Processor>)> {
    let mut list = filters(cutoff);
    let more: Vec<(&'static str, Box<dyn Processor>)> = vec![
        ("comb", Box::new(CombFilter::new(0.001, 0.9, 0.0, 1.0))),
        ("damped comb", Box::new(CombFilter::new(0.01, 0.9, 0.5, 0.5))),
        ("phaser", Box::new(Phaser::new(0.5, 1.0, 4))),
        ("flanger", Box::new(Flanger::new(0.5, 0.7, 0.9))),
        ("formant", Box::new(FormantFilter::new(0.5, 0.0))),
        ("delay", Box::new(Delay::new(0.05, 0.6, 0.5))),
        ("reverb", Box::new(Reverb::new(0.6, 0.4, 0.5))),
        ("chorus", Box::new(Chorus::new(0.5, 5.0, 0.5))),
        ("vibrato", Box::new(Vibrato::new(5.0, 0.5, 1.0))),
        ("doubler", Box::new(Doubler::new(0.02, 0.5, 0.5, 0.5))),
        ("compressor", Box::new(Compressor::new(-20.0, 4.0, 0.005, 0.1))),
        ("gate", Box::new(Gate::new(-40.0, 0.001, 0.05, 1.0, 1.0))),
        ("limiter", Box::new(Limiter::new(-1.0, 0.05))),
        ("transient", Box::new(Transient::new(0.5, 0.5, 1.0))),
        ("deesser", Box::new(DeEsser::new(6000.0, -20.0, 4.0, 0.001, 0.05, 1.0))),
        ("exciter", Box::new(Exciter::new(0.5, 3000.0, 0.5))),
        ("saturate", Box::new(Saturate::new(0.5))),
        ("drive", Box::new(Drive::new(0.5))),
        ("tremolo", Box::new(Tremolo::new(5.0, 0.5, 1.0))),
        ("wavefolder", Box::new(Wavefolder::new(0.5))),
        ("bitcrush", Box::new(Bitcrush::new(8.0, 2.0))),
        ("stutter", Box::new(Stutter::new(2048, 512))),
        ("pitch shift", Box::new(PitchShift::new(5.0, 44100.0))),
        ("rms compressor with a detector filter", Box::new(
            Compressor::new(-20.0, 4.0, 0.005, 0.1).with_detector(Detector::Rms, 0.02).with_detector_hpf(100.0),
        )),
        ("clipper", Box::new(SoftClipper::new(-6.0, 0.3))),
        ("width", Box::new(Width::new(2.0))),
        ("side chain", Box::new(MidSide::new(MidSidePart::Side, vec![Box::new(Lpf::new(cutoff, 0.3)), Box::new(Reverb::new(0.5, 0.4, 0.5))]))),
    ];
    list.extend(more);
    list
}

#[test]
fn every_filter_stays_stable_with_a_cutoff_above_half_the_sample_rate() {
    for (sample_rate, cutoff) in [(22050.0, 15000.0), (8000.0, 5000.0), (44100.0, 30000.0)] {
        for (name, mut filter) in recursive_processors(cutoff) {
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

#[test]
fn filter_and_effect_tails_never_produce_denormal_numbers() {
    for (name, mut processor) in recursive_processors(1000.0) {
        let out = run(processor.as_mut(), &impulse(8 * 44100), 44100.0);
        let denormals = out.iter().filter(|v| v.is_subnormal()).count();
        assert_eq!(denormals, 0, "the tail of {name} must decay to zero, it produced {denormals} denormal samples");
    }
}

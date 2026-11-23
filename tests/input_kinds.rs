//! Every processor that reads more than one input says what each input
//! carries: audio it processes or adds into its output, or a signal that
//! controls it. A copied chain relies on it to keep a mono layer's level
//! beside a stereo one without scaling a modulation source.

use lovelace::audio::graph::{InputKind, ProcessContext, Processor};
use lovelace::audio::BufferPool;
use lovelace::audio::modulation::GraphParamModulator;
use lovelace::audio::stereo::{StereoFxNode, TrackSend};
use lovelace::audio::Ducker;
use lovelace::stdlib::mix::Fader;
use lovelace::stdlib::{Adsr, BandMerge, BandSplitMid, FormantFilter, Hpf, LadderFilter, Lpf, Mixer, Sine};

use InputKind::{Audio, Control};

fn kinds(processor: &dyn Processor, count: usize) -> Vec<InputKind> {
    (0..count).map(|index| processor.input_kind(index, count)).collect()
}

#[test]
fn every_processor_with_several_inputs_says_what_each_carries() {
    let cases: Vec<(&str, Box<dyn Processor>, Vec<InputKind>)> = vec![
        ("mix", Box::new(Mixer::new()), vec![Audio, Audio, Audio]),
        ("band_merge", Box::new(BandMerge), vec![Audio, Audio, Audio]),
        ("the middle band of band_split", Box::new(BandSplitMid), vec![Audio, Audio, Audio]),
        ("a bus sum", Box::new(lovelace::audio::graph::BusMixer::new()), vec![Audio, Audio, Audio]),
        ("a fader", Box::new(Fader::new(1.0)), vec![Audio, Audio]),
        ("a two-input stereo effect node", Box::new(StereoFxNode::pair(Vec::new(), 64)), vec![Audio, Audio]),
        ("a ducker with one trigger and one target", Box::new(Ducker::new(-6.0)), vec![Control, Audio]),
        ("a ducker with two triggers and two targets", Box::new(Ducker::new(-6.0).with_inputs(2, 2)), vec![Control, Control, Audio, Audio]),
        ("lpf_mod", Box::new(Lpf::new(800.0, 0.3).with_mod_depth(400.0)), vec![Control, Audio]),
        ("an lpf without modulation depth", Box::new(Lpf::new(800.0, 0.3)), vec![Control, Audio]),
        ("a ladder filter with modulation", Box::new(LadderFilter::new(800.0, 0.3)), vec![Control, Audio]),
        ("formant_mod", Box::new(FormantFilter::new(0.5, 1.0)), vec![Control, Audio]),
        ("hpf_mod", Box::new(GraphParamModulator::new(Box::new(Hpf::new(800.0, 0.3)), "freq", 800.0, 400.0)), vec![Control, Audio]),
        ("a track send", Box::new(TrackSend::new(false, 1.0, 0.0, 1.0)), vec![Audio]),
        // A source reads an input only as control: an oscillator as its
        // frequency modulation, an envelope as its gate.
        ("an oscillator", Box::new(Sine::new(440.0)), vec![Control]),
        ("an envelope", Box::new(Adsr::new(0.01, 0.1, 0.7, 0.1)), vec![Control]),
    ];
    for (name, processor, expected) in cases {
        assert_eq!(kinds(processor.as_ref(), expected.len()), expected, "{name}");
    }
}

#[test]
fn a_filter_with_two_inputs_filters_the_last_even_without_modulation_depth() {
    let mut pool = BufferPool::new(64, 0);
    let ctx = ProcessContext {
        sample_rate: 44100.0,
        block_size: 64,
        channels: 1,
        buffers: &mut pool,
        time_samples: 0,
        tempo: 120.0,
        time_sig: (4, 4),
        tempo_map: &[],
        mod_sources: None,
    };
    let control = vec![0.0f32; 64];
    let audio = vec![0.5f32; 64];
    let mut filter = Lpf::new(800.0, 0.3);
    filter.prepare(44100.0, 64);
    let mut output = vec![0.0f32; 64];
    filter.process(&ctx, &[&control, &audio], &mut output);
    assert!(output[63].abs() > 0.1, "the filter must pass the audio of its last input, it gave {}", output[63]);
}

//! The signal graph skips nodes whose output nothing reads. A node that comes
//! back into use must not replay sound from before it was skipped.

use lovelace::audio::graph::{GainNode, InjectableNode};
use lovelace::stdlib::Delay;
use lovelace::{AudioConfig, AudioEngine};

#[test]
fn a_delay_that_is_reconnected_after_a_pause_does_not_replay_old_echoes() {
    let mut engine = AudioEngine::new(AudioConfig { sample_rate: 44100.0, block_size: 256, channels: 2, max_voices: 8 });
    let source = engine.graph.add_node(Box::new(InjectableNode::new(256)));
    let delay = engine.graph.add_node(Box::new(Delay::new(0.1, 0.0, 1.0)));
    let sink = engine.graph.add_node(Box::new(GainNode::new(1.0)));
    engine.graph.connect(source, delay);
    engine.graph.connect(delay, sink);
    engine.graph.pin(sink);
    engine.graph.set_output(sink);

    // One impulse goes into the delay, then the delay is disconnected before
    // its echo (100 ms later) comes out.
    let mut block = vec![0.0f32; 512];
    let mut input = vec![0.0f32; 256];
    input[0] = 1.0;
    engine.graph.inject_audio(source, &input);
    engine.process(&mut block);
    engine.graph.disconnect(delay, sink);
    input.fill(0.0);
    engine.graph.inject_audio(source, &input);

    // A second later the delay is connected again. Its echo is long gone.
    for _ in 0..200 {
        engine.process(&mut block);
    }
    engine.graph.connect(delay, sink);
    let mut late = 0.0f32;
    for _ in 0..30 {
        engine.process(&mut block);
        late = block.iter().fold(late, |p, v| p.max(v.abs()));
    }
    assert!(late < 1e-6, "the reconnected delay must be silent, but it played a peak of {late}");
}

#[test]
fn a_gain_node_that_comes_back_into_use_keeps_its_gain() {
    let mut engine = AudioEngine::new(AudioConfig { sample_rate: 44100.0, block_size: 64, channels: 1, max_voices: 8 });
    let source = engine.graph.add_node(Box::new(lovelace::audio::graph::Constant::new(1.0)));
    let gain = engine.graph.add_node(Box::new(GainNode::new(0.25)));
    let sink = engine.graph.add_node(Box::new(GainNode::new(1.0)));
    engine.graph.connect(source, gain);
    engine.graph.connect(gain, sink);
    engine.graph.pin(sink);
    engine.graph.set_output(sink);
    let mut block = vec![0.0f32; 64];
    engine.process(&mut block);
    engine.graph.disconnect(gain, sink);
    engine.process(&mut block);
    engine.graph.connect(gain, sink);
    engine.process(&mut block);
    let level = engine.graph.get_node_output(sink).unwrap()[10];
    assert!((level - 0.25).abs() < 1e-6, "the gain node must still scale by 0.25, got {level}");
}

#[test]
fn a_filter_that_is_disconnected_and_reconnected_between_two_blocks_keeps_its_state() {
    use lovelace::stdlib::Lpf;
    let mut engine = AudioEngine::new(AudioConfig { sample_rate: 44100.0, block_size: 256, channels: 1, max_voices: 8 });
    let source = engine.graph.add_node(Box::new(lovelace::audio::graph::Constant::new(1.0)));
    let filter = engine.graph.add_node(Box::new(Lpf::new(80.0, 0.3)));
    let sink = engine.graph.add_node(Box::new(GainNode::new(1.0)));
    engine.graph.connect(source, filter);
    engine.graph.connect(filter, sink);
    engine.graph.pin(sink);
    engine.graph.set_output(sink);
    let mut block = vec![0.0f32; 256];
    for _ in 0..100 {
        engine.process(&mut block);
    }
    let settled = engine.graph.get_node_output(sink).unwrap()[255];
    // No block runs between the two edits, so the filter misses nothing.
    engine.graph.disconnect(filter, sink);
    engine.graph.connect(filter, sink);
    engine.process(&mut block);
    let next = engine.graph.get_node_output(sink).unwrap()[0];
    assert!(settled > 0.99, "the filter must have settled on the constant, it is at {settled}");
    assert!((next - settled).abs() < 1e-3, "the output must continue from {settled}, it jumped to {next}");
}

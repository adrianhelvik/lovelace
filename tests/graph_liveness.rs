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

// ── What a built program leaves in the graph ───────────────────────────────

const INSERTS: &str = "lpf(800, 0.3) |> compress(-12db, 3) |> chorus(0.5, 4, 0.35) |> delay(0.2, 0.3, 0.4) |> reverb(0.5, 0.4, 0.3) |> limit(-1db)";

/// A folder with a short tone, and the config the programs render with.
fn tone_folder() -> std::path::PathBuf {
    static FOLDER: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();
    FOLDER
        .get_or_init(|| {
            let dir = std::env::temp_dir().join(format!("lovelace-graph-liveness-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            let samples: Vec<f32> = (0..4410).map(|i| (i as f32 * 0.05).sin() * 0.5).collect();
            lovelace::write_wav(&dir.join("tone.wav"), &samples, 44100, 1).unwrap();
            dir
        })
        .clone()
}

fn config() -> lovelace::RenderConfig {
    lovelace::RenderConfig { sample_rate: 44100.0, duration_seconds: 1.0, channels: 2, rng_seed: Some(1) }
}

/// 200 clips in a row, each with `effects` after it.
fn clips(definitions: &str, effects: &str) -> String {
    let mut source = format!("{definitions}\nsample v = file(\"tone.wav\")\nsong s {{ section m {{\n");
    for i in 0..200 {
        source.push_str(&format!("(v |> {effects} |> volume(0.1)) at beat({})\n", 2 * i));
    }
    source.push_str("} }\nplay(s)\n");
    source
}

#[test]
fn clips_that_share_one_chain_leave_no_copies_in_the_graph() {
    let shared = clips(&format!("let fx = {}", INSERTS.replace("|>", "->")), "fx");
    let separate = clips("", INSERTS);
    let mut counts = Vec::new();
    for source in [&shared, &separate] {
        let engine = lovelace::prepare_audio_engine_with_base(source, tone_folder(), &config()).expect("the program must build");
        counts.push((engine.graph.node_count(), engine.graph.running_node_count()));
    }
    for (name, (nodes, running)) in ["shared", "separate"].iter().zip(&counts) {
        // The clips run their own copies of the effects. The graph keeps at
        // most the one chain a render without tracks plays as its output.
        assert!(*running <= 6, "{name}: the graph runs {running} nodes per block, and the clips need none of them");
        assert_eq!(nodes, running, "{name}: the graph keeps {nodes} nodes and runs {running}; a node nothing reads must go");
    }
    let render = |source: &str| lovelace::render_to_samples_with_base_capped(source, tone_folder(), &config()).expect("render");
    assert_eq!(render(&shared), render(&separate), "the shared chain must sound like separate effects on every clip");
}

#[test]
fn tracks_whose_effects_are_copies_leave_no_template_running_or_kept() {
    let source = "let fx = lpf(900) -> delay(0.2, 0.3, 0.4) -> amp(0.5)\n\
                  fn tone() { lpf(1200) -> amp(0.8) }\n\
                  synth S = saw(@pitch) -> tone() -> adsr(0.01, 0.1, 0.7, 0.1) -> fx\n\
                  pattern p { C4:4 >> E4:4 }\n\
                  track a { S plays p -> fx -> fx }\n\
                  track b { S plays p -> tone() }\n\
                  section m { a b }\n\
                  song s { section m { a b } }\n\
                  play(s)";
    let engine = lovelace::prepare_audio_engine(source, &config()).expect("the program must build");
    let (nodes, running) = (engine.graph.node_count(), engine.graph.running_node_count());
    assert_eq!(nodes, running, "the graph keeps {nodes} nodes and runs {running}; a node nothing reads must go");
}

#[test]
fn an_engine_graph_with_nothing_pinned_runs_no_node_nothing_reads() {
    let mut engine = AudioEngine::new(AudioConfig { sample_rate: 44100.0, block_size: 256, channels: 2, max_voices: 8 });
    let unread = engine.graph.add_node(Box::new(Delay::new(0.1, 0.5, 0.5)));
    let also_unread = engine.graph.add_node(Box::new(GainNode::new(1.0)));
    engine.graph.connect(unread, also_unread);
    assert_eq!(engine.graph.running_node_count(), 0, "the engine reads no node, so none may run");
}

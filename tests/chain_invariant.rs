//! However a chain is written, it either sounds exactly like the same stages
//! written inline or fails to build with a plain error. It never builds and
//! plays part of the chain.

mod audio_fft;

use audio_fft::*;

const ENVELOPE: &str = "adsr(0.001, 0.01, 1, 0.01)";

/// A program with `definitions` before it that plays `C4:4` on `synth S`.
fn program(definitions: &str, synth: &str) -> String {
    format!(
        "{definitions}\n\
         synth S {synth}\n\
         pattern p {{ C4:4 }}\n\
         track t {{ S plays p }}\n\
         section m {{ t }}\n\
         song s {{ section m {{ t }} }}\n\
         play(s)"
    )
}

fn build(source: &str) -> Result<Vec<f32>, String> {
    lovelace::debug::render_to_samples(source, 1.0).map_err(|error| error.to_string())
}

fn largest_difference(a: &[f32], b: &[f32]) -> f32 {
    if a.len() != b.len() {
        return f32::INFINITY;
    }
    a.iter().zip(b).map(|(x, y)| (x - y).abs()).fold(0.0, f32::max)
}

/// The stages every case means, written inline.
fn reference() -> Vec<f32> {
    build(&program("", &format!("= saw(@pitch) -> lpf(80) -> amp(0.5) -> {ENVELOPE}"))).expect("the inline chain must build")
}

/// What a case did: sounded like the inline chain, or failed to build with
/// the chain error.
#[derive(Debug, PartialEq)]
enum Outcome {
    Same,
    Rejected,
}

fn outcome(name: &str, source: &str, reference: &[f32]) -> Outcome {
    match build(source) {
        Ok(samples) => {
            let difference = largest_difference(&samples, reference);
            assert!(
                difference < 1e-6,
                "{name}: the program built but plays something else than the inline chain, difference {difference}\n{source}"
            );
            Outcome::Same
        }
        Err(message) => {
            assert!(
                message.contains("chain"),
                "{name}: the program must build, or fail with the chain error, but it failed with: {message}\n{source}"
            );
            Outcome::Rejected
        }
    }
}

#[test]
fn every_way_of_writing_a_chain_sounds_like_it_or_fails_to_build() {
    let reference = reference();
    assert!(compute_rms(&reference) > 0.0005, "the inline chain must sound");
    let tone = "lpf(80) -> amp(0.5)";
    let cases: Vec<(&str, String, Outcome)> = vec![
        ("function", program(&format!("fn tone() {{ {tone} }}"), &format!("= saw(@pitch) -> tone() -> {ENVELOPE}")), Outcome::Same),
        (
            "let inside a function",
            program(&format!("fn tone() {{ let c = {tone}\n c }}"), &format!("= saw(@pitch) -> tone() -> {ENVELOPE}")),
            Outcome::Same,
        ),
        (
            "function with a parameter",
            program("fn tone(cut) { lpf(cut) -> amp(0.5) }", &format!("= saw(@pitch) -> tone(80) -> {ENVELOPE}")),
            Outcome::Same,
        ),
        (
            "block in a node",
            program("", &format!("{{\n node fx = {{ let cut = 80\n lpf(cut) -> amp(0.5) }}\n out = saw(@pitch) -> fx -> {ENVELOPE}\n}}")),
            Outcome::Same,
        ),
        (
            "conditional in a node",
            program("", &format!("{{\n node fx = if true {{ {tone} }} else {{ hpf(80) }}\n out = saw(@pitch) -> fx -> {ENVELOPE}\n}}")),
            Outcome::Same,
        ),
        (
            "array element",
            program(&format!("let chains = [{tone}]"), &format!("= saw(@pitch) -> chains[0] -> {ENVELOPE}")),
            Outcome::Same,
        ),
        (
            "object field",
            program(&format!("let kit = {{ tone: {tone} }}"), &format!("= saw(@pitch) -> kit.tone -> {ENVELOPE}")),
            Outcome::Same,
        ),
        (
            "a chain that already starts with a source",
            program("let c = saw(220) -> lpf(80)", &format!("= saw(@pitch) -> c -> {ENVELOPE}")),
            Outcome::Rejected,
        ),
    ];
    for (name, source, expected) in cases {
        assert_eq!(outcome(name, &source, &reference), expected, "{name}");
    }
}

#[test]
fn a_chain_stored_once_and_used_twice_runs_its_stages_twice() {
    let used_twice = build(&program("let c = lpf(80) -> amp(0.5)", &format!("= saw(@pitch) -> c -> c -> {ENVELOPE}"))).expect("the chain can be used twice");
    let written_twice = build(&program("", &format!("= saw(@pitch) -> lpf(80) -> amp(0.5) -> lpf(80) -> amp(0.5) -> {ENVELOPE}"))).expect("the inline chain must build");
    assert!(compute_rms(&written_twice) > 0.0005, "the inline chain must sound");
    let difference = largest_difference(&used_twice, &written_twice);
    assert!(difference < 1e-6, "a chain used twice must run its stages twice, difference {difference}");
}

#[test]
fn a_chain_in_a_global_played_by_two_tracks_plays_whole_on_both() {
    let song = |chain: &str, definitions: &str| {
        format!(
            "{definitions}\n\
             synth S = saw(@pitch) -> {chain} -> {ENVELOPE}\n\
             pattern p {{ C4:4 }}\n\
             track a {{ S plays p }}\n\
             track b {{ S plays p }}\n\
             section m {{ a b }}\n\
             song s {{ section m {{ a b }} }}\n\
             play(s)"
        )
    };
    let shared = build(&song("c", "let c = lpf(80) -> amp(0.5)")).expect("two tracks can use one chain");
    let separate = build(&song("lpf(80) -> amp(0.5)", "")).expect("the inline chain must build");
    assert!(compute_rms(&separate) > 0.0005, "the inline chain must sound");
    let difference = largest_difference(&shared, &separate);
    assert!(difference < 1e-6, "each track must play the whole chain, difference {difference}");
}

#[test]
fn a_modulation_chain_moves_the_filter_like_its_source_alone() {
    let render = |modulation: &str| {
        build(&program("", &format!("= saw(@pitch) -> lpf_mod(600, {modulation}, 400, 0.3) -> {ENVELOPE}"))).expect("build")
    };
    let chained = render("sine(3hz) -> amp(0.5) -> amp(2)");
    let direct = render("sine(3hz)");
    let still = build(&program("", &format!("= saw(@pitch) -> lpf(600, 0.3) -> {ENVELOPE}"))).expect("build");
    assert!(largest_difference(&direct, &still) > 0.01, "the direct modulation must move the filter");
    let difference = largest_difference(&chained, &direct);
    assert!(difference < 1e-5, "a modulation chain with unity gain must sound like its source alone, difference {difference}");
}

/// Write a one-second mono WAV of a bright 220 Hz saw and return its path.
fn saw_wav(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("lovelace-chain-invariant-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    let samples: Vec<f32> = (0..44100).map(|i| (0.5 * (2.0 * (i as f64 * 220.0 / 44100.0).fract() - 1.0)) as f32).collect();
    lovelace::write_wav(&path, &samples, 44100, 1).unwrap();
    path
}

#[test]
fn every_way_of_writing_a_chain_after_a_sample_sounds_like_it_or_fails_to_build() {
    let sample = format!("file(\"{}\")", saw_wav("invariant.wav").display());
    let reference = build(&program("", &format!("= {sample} -> lpf(80) -> amp(0.5) -> {ENVELOPE}"))).expect("the inline chain must build");
    assert!(compute_rms(&reference) > 0.0005, "the inline chain must sound");
    let cases: Vec<(&str, String, Outcome)> = vec![
        ("function before the envelope", program("fn tone() { lpf(80) -> amp(0.5) }", &format!("= {sample} -> tone() -> {ENVELOPE}")), Outcome::Same),
        ("function that holds the envelope", program(&format!("fn tone() {{ lpf(80) -> amp(0.5) -> {ENVELOPE} }}"), &format!("= {sample} -> tone()")), Outcome::Same),
        ("function that ends in the envelope", program(&format!("fn env() {{ amp(0.5) -> {ENVELOPE} }}"), &format!("= {sample} -> lpf(80) -> env()")), Outcome::Same),
        ("block", program("", &format!("= {sample} -> {{ let cut = 80\n lpf(cut) -> amp(0.5) -> {ENVELOPE} }}")), Outcome::Same),
        ("array element", program(&format!("let chains = [lpf(80) -> amp(0.5) -> {ENVELOPE}]"), &format!("= {sample} -> chains[0]")), Outcome::Same),
    ];
    for (name, source, expected) in cases {
        assert_eq!(outcome(name, &source, &reference), expected, "{name}");
    }
}

#[test]
fn every_input_of_a_stage_with_several_inputs_is_played_or_the_build_fails() {
    let reference = reference();
    let tone = format!("lpf(80) -> amp(0.5) -> {ENVELOPE}");
    let cases: Vec<(&str, String, Outcome)> = vec![
        ("mix with a silent second input", program("", &format!("= mix(saw(@pitch), saw(@pitch) -> amp(0)) -> {tone}")), Outcome::Same),
        ("mix with a silent first input", program("", &format!("= mix(saw(@pitch) -> amp(0), saw(@pitch)) -> {tone}")), Outcome::Same),
        ("band_merge with silent inputs", program("", &format!("= band_merge(sine(@pitch) -> amp(0), saw(@pitch), sine(@pitch) -> amp(0)) -> {tone}")), Outcome::Same),
        ("mix returned by a function", program("fn both(p) { mix(saw(p), saw(p) -> amp(0)) }", &format!("= both(@pitch) -> {tone}")), Outcome::Same),
    ];
    for (name, source, expected) in cases {
        assert_eq!(outcome(name, &source, &reference), expected, "{name}");
    }
}

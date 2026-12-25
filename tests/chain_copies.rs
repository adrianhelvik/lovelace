//! Every place the engine copies a chain out of the graph: the notes of a
//! synth, its summed part, a track, a bus, the master, a clip's effects, a
//! modulation source, an FM modulator, a drum and a sample synth.
//!
//! In each place, a chain with a stage that has several inputs must sound
//! like the same chain without it. The stage used is `NEUTRAL`, a mix of two
//! silent sources that the chain's audio arrives into last, so it passes
//! that audio on unchanged. It turns the chain into one copied graph while
//! the stage-by-stage copy of the chain without it is the reference. Each
//! case renders at two sample rates, in stereo, with notes of different
//! velocity, pan and pitch, so a copy that drops its input, a per-note value
//! or its state, reports the wrong latency or tail, or is not prepared for
//! the sample rate sounds different.

use lovelace::{render_to_samples_with_base, RenderConfig};

const NEUTRAL: &str = "mix(sine(1hz) -> amp(0), sine(2hz) -> amp(0))";
const ENVELOPE: &str = "adsr(0.005, 0.05, 0.7, 0.05)";
const PATTERN: &str = "C4:8(velocity: 0.3, pan: -0.5) >> E4:8(velocity: 1.0) >> G3:8(pan: 0.7) >> [C4 E4 G4]:8 >> C5:4(velocity: 0.6)";

/// A one-second mono WAV of a bright 220 Hz saw in a new folder.
fn sample_folder() -> std::path::PathBuf {
    static FOLDER: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();
    FOLDER
        .get_or_init(|| {
            let dir = std::env::temp_dir().join(format!("lovelace-chain-copies-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            let samples: Vec<f32> =
                (0..44100).map(|i| (0.5 * (2.0 * (i as f64 * 220.0 / 44100.0).fract() - 1.0)) as f32).collect();
            lovelace::write_wav(&dir.join("tone.wav"), &samples, 44100, 1).unwrap();
            dir
        })
        .clone()
}

fn render(source: &str, sample_rate: f64) -> Vec<f32> {
    let config = RenderConfig { sample_rate, duration_seconds: 2.0, channels: 2, rng_seed: Some(5) };
    render_to_samples_with_base(source, &sample_folder(), &config).unwrap_or_else(|e| panic!("the program must build: {e}\n{source}"))
}

/// `template` with `{n}` replaced by `-> NEUTRAL` must sound like it with
/// `{n}` removed, and both must make sound.
fn assert_neutral(name: &str, template: &str) {
    let with = template.replace("{n}", &format!("-> {NEUTRAL}"));
    let without = template.replace("{n}", "");
    for sample_rate in [44100.0, 48000.0] {
        let expected = render(&without, sample_rate);
        let got = render(&with, sample_rate);
        assert!(expected.iter().any(|s| s.abs() > 0.005), "{name}: the reference must sound\n{without}");
        assert_eq!(got.len(), expected.len(), "{name} at {sample_rate} Hz: both renders must last as long\n{with}");
        let difference = got.iter().zip(&expected).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
        assert!(difference < 1e-5, "{name} at {sample_rate} Hz: the copy must sound like the chain without the mix, difference {difference}\n{with}");
    }
}

/// A song whose track `t` plays `synth`, with `routing` after the track.
fn song(synth: &str, track: &str, routing: &str) -> String {
    format!(
        "synth S = {synth}\npattern p {{ {PATTERN} }}\ntrack t {{ S plays p{track} }}\n{routing}\nsection m {{ t }}\nsong s {{ section m {{ t }} }}\nplay(s)"
    )
}

#[test]
fn the_notes_of_a_synth() {
    let cases = [
        ("velocity and pitch", format!("saw(@pitch * 1.5) -> lpf(500 + @velocity * 4000) {{n}} -> {ENVELOPE}")),
        ("first stage restarted after tuning", format!("pluck(@pitch) {{n}} -> {ENVELOPE}")),
        ("stereo source", format!("supersaw(@pitch, 7, 25, 0.8) {{n}} -> {ENVELOPE}")),
        ("envelope follower", format!("saw(@pitch) -> lpf_env(400, 3000) {{n}} -> {ENVELOPE}")),
        ("key tracking", format!("saw(@pitch) {{n}} -> lpf(800, 0.3, 1.0) -> {ENVELOPE}")),
    ];
    for (name, synth) in cases {
        assert_neutral(name, &song(&synth, "", ""));
    }
}

#[test]
fn the_summed_part_of_a_synth() {
    assert_neutral("summed delay", &song(&format!("saw(@pitch) -> {ENVELOPE} {{n}} -> delay(0.2, 0.5, 0.5) {{n}}"), "", ""));
    assert_neutral("summed limiter", &song(&format!("saw(@pitch) -> {ENVELOPE} -> limit(-6db) {{n}} -> limit(-6db)"), "", ""));
}

#[test]
fn a_track_a_bus_and_the_master() {
    let synth = format!("saw(@pitch) -> {ENVELOPE}");
    // Two limiters in a row: the master's latency is their sum.
    let effects = "amp(1) {n} -> delay(0.2, 0.5, 0.5) {n} -> limit(-3db) {n} -> limit(-3db) {n}";
    assert_neutral("track", &song(&synth, &format!(" -> {effects}"), ""));
    assert_neutral("bus", &song(&synth, "", &format!("bus b {{ inputs: [t]\n -> {effects} }}")));
    assert_neutral("master", &song(&synth, "", &format!("master {{ mix [t: 0db]\n -> {effects} }}")));
}

#[test]
fn a_mid_or_side_chain_on_a_track_a_bus_and_the_master() {
    let synth = format!("supersaw(@pitch, 7, 25, 0.8) -> {ENVELOPE}");
    let effects = "side(lpf(900) {n} -> delay(0.2, 0.5, 0.5) {n}) -> mid(limit(-6db) {n}) {n}";
    assert_neutral("track", &song(&synth, &format!(" -> {effects}"), ""));
    assert_neutral("bus", &song(&synth, "", &format!("bus b {{ inputs: [t]\n -> {effects} }}")));
    assert_neutral("master", &song(&synth, "", &format!("master {{ mix [t: 0db]\n -> {effects} }}")));
}

#[test]
fn a_clip() {
    // A clip's effects follow `|>`, which reads like `->` here.
    assert_neutral(
        "clip",
        "sample v = file(\"tone.wav\")\nsong s { section m { (v |> lpf(800) {n} |> delay(0.2, 0.5, 0.5) {n}) at beat(0) } }\nplay(s)",
    );
}

#[test]
fn a_modulation_source_and_an_fm_modulator() {
    assert_neutral("lpf_mod", &song(&format!("saw(@pitch) -> lpf_mod(600, sine(3hz) {{n}}, 400, 0.3) -> {ENVELOPE}"), "", ""));
    assert_neutral("fm", &song(&format!("fm(sine(@pitch), sine(@pitch * 2) {{n}}, 300) -> {ENVELOPE}"), "", ""));
    assert_neutral("wavetable_mod", &song(&format!("wavetable_mod(@pitch, sine(2hz) {{n}}, 0.5) -> {ENVELOPE}"), "", ""));
}

#[test]
fn a_drum_and_a_sample_synth() {
    assert_neutral("drum", &song("kick() {n} -> delay(0.2, 0.5, 0.5) {n}", "", ""));
    assert_neutral(
        "sample synth",
        &song(&format!("file(\"tone.wav\") -> lpf(900) {{n}} -> {ENVELOPE} {{n}} -> delay(0.2, 0.5, 0.5) {{n}}"), "", ""),
    );
}

/// A modulated stage first in a chain whose audio comes from outside it:
/// after a drum, after a sample, on a clip and on a track.
#[test]
fn a_modulated_stage_first_takes_the_audio_the_chain_is_given() {
    let modulated = "lpf_mod(700, sine(3hz), 500, 0.3)";
    for (name, with, plain) in [
        ("drum", song(&format!("kick() -> {modulated}"), "", ""), song("kick()", "", "")),
        (
            "sample synth",
            song(&format!("file(\"tone.wav\") -> {modulated} -> {ENVELOPE}"), "", ""),
            song(&format!("file(\"tone.wav\") -> {ENVELOPE}"), "", ""),
        ),
        (
            "clip",
            format!("sample v = file(\"tone.wav\")\nsong s {{ section m {{ (v |> {modulated}) at beat(0) }} }}\nplay(s)"),
            "sample v = file(\"tone.wav\")\nsong s { section m { v at beat(0) } }\nplay(s)".to_string(),
        ),
        (
            "track",
            song(&format!("saw(@pitch) -> {ENVELOPE}"), &format!(" -> {modulated}"), ""),
            song(&format!("saw(@pitch) -> {ENVELOPE}"), "", ""),
        ),
    ] {
        let got = render(&with, 44100.0);
        let dry = render(&plain, 44100.0);
        let peak = got.iter().fold(0.0f32, |m, s| m.max(s.abs()));
        let difference = got.iter().zip(&dry).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
        assert!(peak > 0.005, "{name}: the modulated filter must pass the audio on, peak {peak}");
        assert!(difference > 0.005, "{name}: the modulated filter must change the audio, difference {difference}");
    }
}

// ── A stage value used more than once ──────────────────────────────────────

/// Effects that a chain uses more than once: a filter, then a filter with a
/// modulation input, then a delay, so a copy that shares or loses one of
/// them sounds different.
const REUSED: [(&str, &str); 3] = [
    ("f", "lpf(1200, 0.3)"),
    ("m", "lpf_mod(900, sine(3hz), 300, 0.3)"),
    ("d", "delay(0.15, 0.4, 0.4)"),
];

/// `template` with each `{f}`, `{m}` and `{d}` read from one `let` value
/// must sound like it with a separate call in each place.
fn assert_reuse(name: &str, template: &str) {
    let mut definitions = String::new();
    let mut reused = template.to_string();
    let mut separate = template.to_string();
    for (key, call) in REUSED {
        definitions.push_str(&format!("let {key}x = {call}\n"));
        reused = reused.replace(&format!("{{{key}}}"), &format!("{key}x"));
        separate = separate.replace(&format!("{{{key}}}"), call);
    }
    let reused = format!("{definitions}{reused}");
    for sample_rate in [44100.0, 48000.0] {
        let expected = render(&separate, sample_rate);
        let got = render(&reused, sample_rate);
        assert!(expected.iter().any(|s| s.abs() > 0.005), "{name}: the reference must sound\n{separate}");
        assert_eq!(got.len(), expected.len(), "{name} at {sample_rate} Hz: both renders must last as long\n{reused}");
        let difference = got.iter().zip(&expected).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
        assert!(difference < 1e-5, "{name} at {sample_rate} Hz: a value used again must sound like a separate call, difference {difference}\n{reused}");
    }
}

/// Uses of the values: twice in a row, three times, and with another stage
/// between.
const REUSES: [&str; 4] = [
    "{f} -> {f}",
    "{f} -> {f} -> {f}",
    "{f} -> amp(0.9) -> {f}",
    "{m} -> {f} -> {m} -> {d} -> {d}",
];

#[test]
fn a_value_used_again_in_a_chain_is_a_new_stage() {
    for uses in REUSES {
        let piped = uses.replace("->", "|>");
        assert_reuse("notes", &song(&format!("saw(@pitch) -> {uses} -> {ENVELOPE}"), "", ""));
        assert_reuse("summed part", &song(&format!("saw(@pitch) -> {ENVELOPE} -> {uses}"), "", ""));
        assert_reuse("track", &song(&format!("saw(@pitch) -> {ENVELOPE}"), &format!(" -> {uses}"), ""));
        assert_reuse("bus", &song(&format!("saw(@pitch) -> {ENVELOPE}"), "", &format!("bus b {{ inputs: [t]\n -> {uses} }}")));
        assert_reuse("master", &song(&format!("saw(@pitch) -> {ENVELOPE}"), "", &format!("master {{ mix [t: 0db]\n -> {uses} }}")));
        assert_reuse("drum", &song(&format!("kick() -> {uses}"), "", ""));
        assert_reuse("sample synth", &song(&format!("file(\"tone.wav\") -> {uses} -> {ENVELOPE}"), "", ""));
        assert_reuse(
            "clip",
            &format!("sample v = file(\"tone.wav\")\nsong s {{ section m {{ (v |> {piped}) at beat(0) }} }}\nplay(s)"),
        );
    }
}

// ── Stereo audio through a modulated stage ─────────────────────────────────

/// The modulated stages, each with `{lfo}` as its modulation.
const MODULATED: [&str; 5] = [
    "lpf_mod(700, {lfo}, 500, 0.3)",
    "hpf_mod(400, {lfo}, 300, 0.3)",
    "bpf_mod(900, {lfo}, 400)",
    "drive_mod(2, {lfo}, 1)",
    "formant_mod({lfo}, 1)",
];

fn render_pan(synth: &str, pan: f32) -> Vec<f32> {
    let source = format!(
        "synth S = {synth} -> {ENVELOPE} -> amp(0.2)\npattern p {{ C4:2(pan: {pan}) }}\ntrack t {{ S plays p }}\nsection m {{ t }}\nsong s {{ section m {{ t }} }}\nplay(s)"
    );
    render(&source, 44100.0)
}

fn channel(stereo: &[f32], side: usize) -> Vec<f32> {
    stereo.chunks_exact(2).map(|frame| frame[side]).collect()
}

fn largest_difference(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| (x - y).abs()).fold(0.0f32, f32::max)
}

#[test]
fn the_modulation_of_a_stage_on_stereo_audio_does_not_depend_on_pan() {
    let mut synths: Vec<String> =
        MODULATED.iter().map(|stage| format!("supersaw(@pitch, 7, 25, 0.8) -> {}", stage.replace("{lfo}", "sine(3hz)"))).collect();
    synths.push("fm(supersaw(@pitch, 7, 25, 0.8), sine(@pitch * 2), 300)".to_string());
    synths.push("fm(supersaw(@pitch, 7, 25, 0.8), sine(@pitch * 2) -> lpf_mod(900, sine(3hz), 300), 300)".to_string());
    for synth in synths {
        // A stereo voice turns down only the far side: the left side at
        // hard left and the right side at hard right sound as at centre.
        let centre = render_pan(&synth, 0.0);
        let left = render_pan(&synth, -1.0);
        let right = render_pan(&synth, 1.0);
        assert!(centre.iter().any(|s| s.abs() > 0.005), "`{synth}` must sound");
        let difference = largest_difference(&channel(&left, 0), &channel(&centre, 0));
        assert!(difference < 1e-6, "`{synth}`: the left side must not change between pan 0 and -1, difference {difference}");
        let difference = largest_difference(&channel(&right, 1), &channel(&centre, 1));
        assert!(difference < 1e-6, "`{synth}`: the right side must not change between pan 0 and 1, difference {difference}");
    }
}

#[test]
fn a_modulated_stage_after_a_mix_with_a_stereo_layer_moves_like_on_a_mono_voice() {
    // The mono layer meets the stereo one at its panned level, so a stage
    // that bends the level, such as `drive_mod`, sounds as on a mono voice
    // only at centre and hard pan. The filters are linear and match at
    // every pan.
    for stage in MODULATED.iter().filter(|stage| !stage.starts_with("drive_mod")) {
        let stage = stage.replace("{lfo}", "sine(3hz)");
        for pan in [-1.0, -0.4, 0.0, 0.7, 1.0] {
            let mono = render_pan(&format!("saw(@pitch) -> {stage}"), pan);
            let beside = render_pan(&format!("mix(supersaw(@pitch, 7, 25, 0.8) -> amp(0), saw(@pitch)) -> {stage}"), pan);
            let difference = largest_difference(&beside, &mono);
            assert!(difference < 1e-5, "`{stage}` at pan {pan} must move as on a mono voice, difference {difference}");
        }
    }
}

// ── A chain with parallel branches ─────────────────────────────────────────

/// Functions whose chain splits its input into branches and merges them.
const BRANCHES: &str = "fn split() { let a = amp(1)\n a -> mix(a -> lpf(800), a -> hpf(2000)) }\n\
                        fn wet() { let a = amp(1)\n a -> mix(a, a -> delay(0.15, 0.4, 1)) }\n\
                        fn outer() { let b = amp(1)\n b -> mix(b -> split(), b -> hpf(3000)) }\n";

/// The same branches as `split`, `wet` and `outer`, written around `x`.
fn split_inline(x: &str) -> String {
    format!("mix({x}, mix({x} -> lpf(800), {x} -> hpf(2000)))")
}

fn wet_inline(x: &str) -> String {
    format!("mix({x}, {x} -> delay(0.15, 0.4, 1))")
}

fn outer_inline(x: &str) -> String {
    format!("mix({x}, mix({}, {x} -> hpf(3000)))", split_inline(x))
}

fn assert_same(name: &str, got: &str, expected: &str) {
    for sample_rate in [44100.0, 48000.0] {
        let expected_samples = render(expected, sample_rate);
        let got_samples = render(got, sample_rate);
        assert!(expected_samples.iter().any(|s| s.abs() > 0.005), "{name}: the reference must sound\n{expected}");
        assert_eq!(got_samples.len(), expected_samples.len(), "{name}: both renders must last as long");
        let difference = largest_difference(&got_samples, &expected_samples);
        assert!(difference < 1e-5, "{name} at {sample_rate} Hz: the branches must all play, difference {difference}\n{got}");
    }
}

#[test]
fn a_chain_with_branches_plays_every_branch_in_a_synth() {
    let tail = format!("{ENVELOPE} -> amp(0.2)");
    for (name, chain, inline) in [
        ("split", "split()".to_string(), split_inline("a")),
        ("wet and dry", "wet()".to_string(), wet_inline("a")),
        ("nested", "outer()".to_string(), outer_inline("a")),
        ("twice in a row", "split() -> split()".to_string(), format!("{{ let b = {}\n {} }}", split_inline("a"), split_inline("b"))),
    ] {
        let got = format!("{BRANCHES}{}", song(&format!("saw(@pitch) -> {chain} -> {tail}"), "", ""));
        let expected = song(&format!("{{ let a = saw(@pitch)\n {inline} }} -> {tail}"), "", "");
        assert_same(name, &got, &expected);
    }
}

#[test]
fn a_chain_with_branches_plays_every_branch_on_a_track_and_a_clip() {
    let synth = format!("saw(@pitch) -> {ENVELOPE} -> amp(0.2)");
    // On a track: the branches of `split` sound like three tracks, one per
    // branch.
    let got = format!("{BRANCHES}{}", song(&synth, " -> split()", ""));
    let expected = format!(
        "synth S = {synth}\npattern p {{ {PATTERN} }}\ntrack t {{ S plays p }}\ntrack u {{ S plays p -> lpf(800) }}\ntrack w {{ S plays p -> hpf(2000) }}\nsection m {{ t u w }}\nsong s {{ section m {{ t u w }} }}\nplay(s)"
    );
    assert_same("track", &got, &expected);
    // On a clip: they sound like three clips at the same beat.
    let got = format!("{BRANCHES}sample v = file(\"tone.wav\")\nsong s {{ section m {{ ((v |> volume(0.3)) |> split()) at beat(0) }} }}\nplay(s)");
    let expected = "sample v = file(\"tone.wav\")\nsong s { section m { (v |> volume(0.3)) at beat(0)\n (v |> lpf(800) |> volume(0.3)) at beat(0)\n (v |> hpf(2000) |> volume(0.3)) at beat(0) } }\nplay(s)";
    assert_same("clip", &got, expected);
}

// ── Arithmetic on one sound used twice ─────────────────────────────────────

#[test]
fn a_sound_added_to_itself_is_twice_as_loud() {
    for (name, sum, gain) in [
        ("two", "s + s", 2),
        ("three", "s + s + s", 3),
        ("two in a mix", "mix(s, s)", 2),
        ("three in a mix", "mix(s, s, s)", 3),
        ("both scaled", "s * 0.5 + s * 1.5", 2),
        ("a sum added to itself", "{ let two = s + s\n two + two }", 4),
    ] {
        for source in ["saw(@pitch)", "supersaw(@pitch, 7, 25, 0.8)", "saw(@pitch) -> lpf(500 + @velocity * 4000)"] {
            let got = song(&format!("{{ let s = {source}\n {sum} }} -> {ENVELOPE} -> amp(0.1)"), "", "");
            let expected = song(&format!("{source} -> amp({gain}) -> {ENVELOPE} -> amp(0.1)"), "", "");
            assert_same(name, &got, &expected);
        }
    }
}

#[test]
fn a_function_can_add_effects_beside_the_sound_it_is_given() {
    let functions = "fn wide(s) { s + (s -> delay(0.15, 0.4, 1)) * 0.5 }\n\
                     fn split() { let a = amp(1)\n a -> (a -> lpf(800)) + (a -> hpf(2000)) }\n";
    let got = format!("{functions}{}", song(&format!("wide(saw(@pitch) -> {ENVELOPE}) -> amp(0.2)"), "", ""));
    let expected = song(
        &format!("{{ let s = saw(@pitch) -> {ENVELOPE}\n mix(s, s -> delay(0.15, 0.4, 1) -> amp(0.5)) }} -> amp(0.2)"),
        "",
        "",
    );
    assert_same("dry and wet", &got, &expected);
    let got = format!("{functions}{}", song(&format!("saw(@pitch) -> split() -> {ENVELOPE} -> amp(0.2)"), "", ""));
    let expected = song(&format!("{{ let a = saw(@pitch)\n {} }} -> {ENVELOPE} -> amp(0.2)", split_inline("a")), "", "");
    assert_same("split", &got, &expected);
}

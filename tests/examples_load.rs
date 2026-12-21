//! Every song in `examples/` loads: it parses, compiles and runs its program.

use std::path::{Path, PathBuf};

/// A copyrighted clip that stays out of git. An example that needs it
/// cannot load from a fresh checkout.
const OUTSIDE_GIT: &str = "south-park-lorde.mp3";

/// Sketches of the language's design. None of them parsed when it was
/// written. They use syntax the language does not have, such as `node`
/// bindings, typed parameter ranges and `for` inside a pattern.
const DESIGN_SKETCHES: &[&str] = &[
    "ambient_generative/piece.lace",
    "electronic/track.lace",
    "pop_song/song.lace",
    "prog_jazz/song.lace",
    "scary_monsters/fx/effects.lace",
    "scary_monsters/fx/synth_fx.lace",
    "scary_monsters/patterns/bass.lace",
    "scary_monsters/patterns/drums.lace",
    "scary_monsters/synths/bass.lace",
    "scary_monsters/synths/pads.lace",
    "scary_monsters/vocals/chops.lace",
];

fn songs_in(dir: &Path, out: &mut Vec<PathBuf>) {
    let mut entries: Vec<PathBuf> = std::fs::read_dir(dir).expect("read examples").map(|e| e.expect("entry").path()).collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            songs_in(&path, out);
        } else if path.extension().is_some_and(|e| e == "lace") {
            out.push(path);
        }
    }
}

#[test]
fn every_example_loads() {
    let mut songs = Vec::new();
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples");
    let voices = examples.join("voice");
    let pack_absent = lovelace_vocal::synthesis::voice_pack_dir().is_ok_and(|dir| !dir.exists());
    songs_in(&examples, &mut songs);
    songs.retain(|path| !DESIGN_SKETCHES.iter().any(|sketch| path.ends_with(sketch)));
    assert!(!songs.is_empty(), "the examples folder has songs");
    let config = lovelace::RenderConfig { sample_rate: 44100.0, duration_seconds: 0.0, channels: 2, rng_seed: Some(1) };
    let failures: Vec<String> = songs
        .iter()
        .filter_map(|path| {
            let source = std::fs::read_to_string(path).expect("read song");
            if source.contains(OUTSIDE_GIT) {
                return None;
            }
            // Exercise the complete score, even on a fresh checkout with no
            // neural weights. The pack-specific renders live in speech.rs.
            let source = if pack_absent && path.starts_with(&voices) {
                ["af_heart", "af_bella", "af_nicole", "am_michael"]
                    .into_iter()
                    .fold(source, |text, voice| {
                        text.replace(&format!(r#"model: "{voice}""#), r#"model: "tract""#)
                    })
            } else {
                source
            };
            let base = path.parent().expect("a folder");
            lovelace::prepare_audio_engine_with_base(&source, base, &config).err().map(|e| format!("{}: {e}", path.display()))
        })
        .collect();
    assert!(failures.is_empty(), "{} of {} examples do not load:\n{}", failures.len(), songs.len(), failures.join("\n"));
}

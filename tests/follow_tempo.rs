//! A loop placed with `follow(..., tempo: n)` plays its beats on the song's
//! beats, through tempo changes too. Without `follow`, it plays as recorded.

use lovelace::audio::beats::detect_hits;
use lovelace::{render_to_samples_with_base, RenderConfig};

const SR: f64 = 44100.0;

/// A mono 16-bit WAV of a kick on every beat of `beats` beats at `bpm`, with
/// a hat between kicks.
fn write_loop(dir: &std::path::Path, bpm: f64, beats: usize) -> std::path::PathBuf {
    let beat = 60.0 / bpm;
    let n = (beats as f64 * beat * SR).round() as usize;
    let mut x = vec![0.0f32; n];
    let mut seed = 7u32;
    for b in 0..beats {
        let start = (b as f64 * beat * SR).round() as usize;
        let mut phase = 0.0f32;
        for i in 0..(0.3 * SR) as usize {
            if start + i >= n {
                break;
            }
            let t = i as f32 / SR as f32;
            phase += std::f32::consts::TAU * (50.0 + 100.0 * (-t / 0.03).exp()) / SR as f32;
            x[start + i] += 0.8 * phase.sin() * (-t / 0.12).exp();
        }
        let hat = ((b as f64 + 0.5) * beat * SR).round() as usize;
        let mut last = 0.0f32;
        for i in 0..(0.05 * SR) as usize {
            if hat + i >= n {
                break;
            }
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let noise = (seed >> 8) as f32 / (1u32 << 24) as f32 * 2.0 - 1.0;
            x[hat + i] += 0.3 * (noise - last) * (-(i as f32 / SR as f32) / 0.012).exp();
            last = noise;
        }
    }
    let data: Vec<u8> = x.iter().flat_map(|v| ((v.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes()).collect();
    let mut bytes = Vec::new();
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
    bytes.extend_from_slice(b"WAVEfmt ");
    bytes.extend_from_slice(&16u32.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&(SR as u32).to_le_bytes());
    bytes.extend_from_slice(&(SR as u32 * 2).to_le_bytes());
    bytes.extend_from_slice(&2u16.to_le_bytes());
    bytes.extend_from_slice(&16u16.to_le_bytes());
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&(data.len() as u32).to_le_bytes());
    bytes.extend_from_slice(&data);
    let path = dir.join("loop.wav");
    std::fs::write(&path, bytes).unwrap();
    path
}

fn temp_dir(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("lovelace_follow_{tag}_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// The seconds of the kicks (hits with bass) in a render of `source`.
fn kicks(dir: &std::path::Path, source: &str, seconds: f64) -> Vec<f64> {
    let config = RenderConfig { sample_rate: SR, duration_seconds: seconds, channels: 1, rng_seed: Some(1) };
    let x = render_to_samples_with_base(source, dir, &config).unwrap_or_else(|e| panic!("{e}\n{source}"));
    detect_hits(&x, SR).into_iter().filter(|h| h.bass > 0.3).map(|h| h.seconds).collect()
}

fn song(head: &str, clip: &str, at_beat: f64) -> String {
    format!(
        "ctx tempo = 120\nctx time = 4/4\n{head}\nsample l = {clip}\nsection main {{ l at beat({at_beat}) }}\nsong tune {{ ctx tempo = 120  ctx time = 4/4  structure {{ main }} }}\nplay(tune)\n"
    )
}

#[track_caller]
fn assert_kicks(found: &[f64], expected: &[f64]) {
    for &e in expected {
        let nearest = found.iter().map(|f| (f - e).abs()).fold(f64::INFINITY, f64::min);
        assert!(nearest <= 0.001, "no kick within 1 ms of {e:.4} s, found {found:?}");
    }
    assert_eq!(found.len(), expected.len(), "kicks found {found:?}, want {expected:?}");
}

#[test]
fn a_loop_at_128_placed_in_a_song_at_120_plays_on_the_songs_beats() {
    let dir = temp_dir("128");
    write_loop(&dir, 128.0, 8);
    let found = kicks(&dir, &song("", "follow(file(\"loop.wav\"), tempo: 128)", 4.0), 7.0);
    let expected: Vec<f64> = (0..8).map(|b| 2.0 + b as f64 * 0.5).collect();
    assert_kicks(&found, &expected);
}

#[test]
fn a_loop_follows_a_tempo_change_in_the_middle_of_the_clip() {
    let dir = temp_dir("change");
    write_loop(&dir, 128.0, 8);
    let found = kicks(&dir, &song("tempo 60 at bar(1)", "follow(file(\"loop.wav\"), tempo: 128)", 0.0), 7.0);
    // Four beats of 0.5 s, then four of 1 s.
    let expected = [0.0, 0.5, 1.0, 1.5, 2.0, 3.0, 4.0, 5.0];
    assert_kicks(&found, &expected);
}

#[test]
fn a_loop_without_follow_plays_as_recorded() {
    let dir = temp_dir("plain");
    write_loop(&dir, 128.0, 8);
    let found = kicks(&dir, &song("", "file(\"loop.wav\")", 0.0), 5.0);
    let expected: Vec<f64> = (0..8).map(|b| b as f64 * 60.0 / 128.0).collect();
    assert_kicks(&found, &expected);
}

#[test]
fn warp_markers_in_the_text_pull_a_hit_onto_a_beat() {
    let dir = temp_dir("markers");
    write_loop(&dir, 128.0, 8);
    // Tell the clip that the kick of beat 4 is beat 4.5: the song hears it
    // a quarter of a second late, and the beats around it follow.
    let beat4 = 4.0 * 60.0 / 128.0;
    let clip = format!("follow(file(\"loop.wav\"), tempo: 128, markers: [{{ at: 0, beat: 0 }}, {{ at: {beat4}, beat: 4.5 }}])");
    let found = kicks(&dir, &song("", &clip, 0.0), 6.0);
    let expected = [0.0, 0.5625, 1.125, 1.6875, 2.25, 2.75, 3.25, 3.75];
    assert_kicks(&found, &expected);
}

#[test]
fn a_stretch_inside_follow_is_an_error_with_the_fix() {
    let dir = temp_dir("error");
    write_loop(&dir, 128.0, 4);
    let config = RenderConfig { sample_rate: SR, duration_seconds: 1.0, channels: 1, rng_seed: Some(1) };
    let err = render_to_samples_with_base(&song("", "stretch(follow(file(\"loop.wav\"), tempo: 128), 2)", 0.0), &dir, &config).unwrap_err();
    assert!(err.to_string().contains("Write follow() around it"), "{err}");
}

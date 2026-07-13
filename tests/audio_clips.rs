//! End-to-end tests for TRUE linear audio clips: `sample x = file("…")` placed
//! on the timeline with `x at beat(n)`, playing the whole buffer once at its
//! recorded pitch — an Ableton-style audio clip, not a note-triggered
//! instrument. This is the path a hand-authored `.lace` file uses and the one
//! the DAW emits, so both sides round-trip through the same runtime.
//!
//! The regression these guard against: the `Schedule` opcode collected
//! `x at beat(n)` one-shots into a Vec that nothing ever rendered, so a
//! hand-authored clip compiled to *silence*.

mod audio_fft;

use audio_fft::{compute_rms, compute_spectrum, find_dominant_near};
use lovelace::{render_to_samples_with_base, RenderConfig};

const SR: f64 = 44100.0;

fn write_sine_wav(dir: &std::path::Path, name: &str, freq: f64, secs: f64) -> std::path::PathBuf {
    let n = (SR * secs) as usize;
    let mut data = Vec::with_capacity(n * 2);
    for i in 0..n {
        let t = i as f64 / SR;
        let v = (0.5 * (2.0 * std::f64::consts::PI * freq * t).sin() * 32767.0) as i16;
        data.extend_from_slice(&v.to_le_bytes());
    }
    let mut bytes = Vec::new();
    let data_len = data.len() as u32;
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&(36 + data_len).to_le_bytes());
    bytes.extend_from_slice(b"WAVE");
    bytes.extend_from_slice(b"fmt ");
    bytes.extend_from_slice(&16u32.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes()); // PCM
    bytes.extend_from_slice(&1u16.to_le_bytes()); // mono
    bytes.extend_from_slice(&(SR as u32).to_le_bytes());
    bytes.extend_from_slice(&(SR as u32 * 2).to_le_bytes());
    bytes.extend_from_slice(&2u16.to_le_bytes());
    bytes.extend_from_slice(&16u16.to_le_bytes());
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&data_len.to_le_bytes());
    bytes.extend_from_slice(&data);
    let path = dir.join(name);
    std::fs::write(&path, bytes).expect("write wav");
    path
}

fn temp_dir(tag: &str) -> std::path::PathBuf {
    let pid = std::process::id();
    let dir = std::env::temp_dir().join(format!("lovelace_clip_{tag}_{pid}"));
    std::fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

fn left_channel(interleaved: &[f32]) -> Vec<f32> {
    interleaved.iter().step_by(2).copied().collect()
}

/// RMS of the left channel within a [from, to) second window.
fn window_rms(samples: &[f32], from_s: f64, to_s: f64) -> f64 {
    let mono = left_channel(samples);
    let from = (from_s * SR) as usize;
    let to = ((to_s * SR) as usize).min(mono.len());
    if from >= to {
        return 0.0;
    }
    compute_rms(&mono[from..to])
}

#[test]
fn oneshot_plays_at_its_scheduled_beat() {
    // 0.25 s tone scheduled at beat 2. At 120 BPM (0.5 s/beat) that is t=1.0 s.
    let dir = temp_dir("at_beat");
    write_sine_wav(&dir, "tone.wav", 220.0, 0.25);

    let prog = "sample v = file(\"tone.wav\")\n\
                song s { section m { v at beat(2) } }\n\
                play(s)\n";
    let cfg = RenderConfig { sample_rate: SR, duration_seconds: 2.0, channels: 2, rng_seed: None };
    let samples = render_to_samples_with_base(prog, &dir, &cfg).expect("render");

    // Silent before the clip starts...
    assert!(
        window_rms(&samples, 0.1, 0.9) < 1e-4,
        "should be silent before beat 2 (t=1.0s), got rms={}",
        window_rms(&samples, 0.1, 0.9)
    );
    // ...sounding right after it starts...
    assert!(
        window_rms(&samples, 1.0, 1.24) > 0.01,
        "clip should sound from t=1.0s, got rms={}",
        window_rms(&samples, 1.0, 1.24)
    );
    // ...and silent again after the 0.25 s clip ends (well before render end).
    assert!(
        window_rms(&samples, 1.4, 1.9) < 1e-4,
        "should be silent after the clip ends, got rms={}",
        window_rms(&samples, 1.4, 1.9)
    );
}

#[test]
fn oneshot_plays_at_recorded_pitch_not_repitched() {
    // A linear clip plays at its OWN pitch (rate 1.0), unlike the per-note
    // sampler which re-pitches relative to C4. A 330 Hz tone must read ~330 Hz.
    let dir = temp_dir("pitch");
    write_sine_wav(&dir, "tone.wav", 330.0, 0.5);

    let prog = "sample v = file(\"tone.wav\")\n\
                song s { section m { v at beat(0) } }\n\
                play(s)\n";
    let cfg = RenderConfig { sample_rate: SR, duration_seconds: 1.0, channels: 2, rng_seed: None };
    let samples = render_to_samples_with_base(prog, &dir, &cfg).expect("render");

    let spectrum = compute_spectrum(&left_channel(&samples), SR);
    assert!(
        find_dominant_near(&spectrum, 330.0, 25.0).is_some(),
        "linear clip should sound at its recorded 330 Hz"
    );
}

#[test]
fn two_clips_play_at_their_own_positions() {
    // Two different clips on the timeline: one at beat 0, one at beat 2.
    let dir = temp_dir("two");
    write_sine_wav(&dir, "a.wav", 220.0, 0.2);
    write_sine_wav(&dir, "b.wav", 440.0, 0.2);

    let prog = "sample a = file(\"a.wav\")\n\
                sample b = file(\"b.wav\")\n\
                song s { section m { a at beat(0) b at beat(2) } }\n\
                play(s)\n";
    let cfg = RenderConfig { sample_rate: SR, duration_seconds: 2.0, channels: 2, rng_seed: None };
    let samples = render_to_samples_with_base(prog, &dir, &cfg).expect("render");

    // Clip A near t=0, clip B near t=1.0s; a quiet gap between them.
    assert!(window_rms(&samples, 0.0, 0.18) > 0.01, "clip A should sound at t=0");
    assert!(window_rms(&samples, 0.4, 0.9) < 1e-4, "gap between clips should be silent");
    assert!(window_rms(&samples, 1.0, 1.18) > 0.01, "clip B should sound at beat 2");
}

#[test]
fn clip_composes_with_the_edit_chain() {
    // `sample` accepts any sample-valued expression, so a hand-authored clip can
    // carry the full edit chain: trim a phrase, fade, normalize — then place it.
    let dir = temp_dir("edited");
    write_sine_wav(&dir, "take.wav", 220.0, 1.0);

    let prog = "sample v = normalize(fade(trim(file(\"take.wav\"), 0.1, 0.5), 0.01, 0.05))\n\
                song s { section m { v at beat(1) } }\n\
                play(s)\n";
    let cfg = RenderConfig { sample_rate: SR, duration_seconds: 1.5, channels: 2, rng_seed: None };
    let samples = render_to_samples_with_base(prog, &dir, &cfg).expect("render edited clip");

    // The trimmed clip is 0.4 s long, placed at beat 1 (t=0.5s).
    assert!(window_rms(&samples, 0.1, 0.45) < 1e-4, "silent before the clip");
    assert!(window_rms(&samples, 0.55, 0.85) > 0.01, "edited clip should sound at beat 1");
    let spectrum = compute_spectrum(&left_channel(&samples), SR);
    assert!(
        find_dominant_near(&spectrum, 220.0, 25.0).is_some(),
        "editing must preserve the clip's pitch"
    );
}

#[test]
fn clip_strip_volume_scales_output_end_to_end() {
    // Sprint 565: a clip placed with a `|> volume(..)` channel strip is routed
    // through that strip end-to-end (lace → VM → engine). volume(0.5) must
    // halve the clip's RMS vs. the same bare placement.
    let dir = temp_dir("strip_vol");
    write_sine_wav(&dir, "tone.wav", 220.0, 0.5);
    let cfg = RenderConfig { sample_rate: SR, duration_seconds: 1.0, channels: 2, rng_seed: None };

    let bare = "sample v = file(\"tone.wav\")\n\
                song s { section m { v at beat(0) } }\n\
                play(s)\n";
    let bare_rms = window_rms(
        &render_to_samples_with_base(bare, &dir, &cfg).expect("render bare"),
        0.0,
        0.4,
    );

    let scaled = "sample v = file(\"tone.wav\")\n\
                  song s { section m { (v |> volume(0.5)) at beat(0) } }\n\
                  play(s)\n";
    let scaled_rms = window_rms(
        &render_to_samples_with_base(scaled, &dir, &cfg).expect("render scaled"),
        0.0,
        0.4,
    );

    assert!(bare_rms > 0.01, "sanity: bare clip audible, got {bare_rms}");
    let ratio = scaled_rms / bare_rms;
    assert!(
        (ratio - 0.5).abs() < 0.02,
        "volume(0.5) strip should halve RMS: bare={bare_rms} scaled={scaled_rms} ratio={ratio}"
    );
}

#[test]
fn clip_strip_lpf_insert_attenuates_high_frequency_end_to_end() {
    // A `|> lpf(..)` insert in the clip's strip must change its spectrum: a
    // bright 4 kHz tone through a 300 Hz low-pass loses most of its energy.
    let dir = temp_dir("strip_lpf");
    write_sine_wav(&dir, "bright.wav", 4000.0, 0.5);
    let cfg = RenderConfig { sample_rate: SR, duration_seconds: 1.0, channels: 2, rng_seed: None };

    let dry = "sample v = file(\"bright.wav\")\n\
               song s { section m { v at beat(0) } }\n\
               play(s)\n";
    let dry_rms = window_rms(
        &render_to_samples_with_base(dry, &dir, &cfg).expect("render dry"),
        0.05,
        0.4,
    );

    let wet = "sample v = file(\"bright.wav\")\n\
               song s { section m { (v |> lpf(300hz)) at beat(0) } }\n\
               play(s)\n";
    let wet_rms = window_rms(
        &render_to_samples_with_base(wet, &dir, &cfg).expect("render wet"),
        0.05,
        0.4,
    );

    assert!(dry_rms > 0.01, "sanity: dry bright clip audible, got {dry_rms}");
    assert!(
        wet_rms < dry_rms * 0.5,
        "lpf(300hz) insert should attenuate a 4 kHz clip: dry={dry_rms} wet={wet_rms}"
    );
}

#[test]
fn clip_fx_rack_chain_before_fader_end_to_end() {
    // Sprint 566: the exact chain the DAW emitter writes for an audio track
    // with an FX rack + fader — multiple `|> fx(..)` inserts BEFORE
    // `|> volume/pan`. It must parse, render, and audibly filter the clip (the
    // 300 Hz LPF crushes a 4 kHz tone even through the following reverb + fader).
    let dir = temp_dir("rack_chain");
    write_sine_wav(&dir, "bright.wav", 4000.0, 0.5);
    let cfg = RenderConfig { sample_rate: SR, duration_seconds: 1.0, channels: 2, rng_seed: None };

    let dry = "sample v = file(\"bright.wav\")\n\
               song s { section m { v at beat(0) } }\n\
               play(s)\n";
    let dry_rms = window_rms(
        &render_to_samples_with_base(dry, &dir, &cfg).expect("render dry"),
        0.05,
        0.4,
    );

    let wet = "sample v = file(\"bright.wav\")\n\
               song s { section m { \
               (v |> lpf(300, 0.4) |> reverb(0.6, 0.5, 0.3) |> volume(0.8) |> pan(-0.3)) at beat(0) } }\n\
               play(s)\n";
    let wet_rms = window_rms(
        &render_to_samples_with_base(wet, &dir, &cfg).expect("render wet"),
        0.05,
        0.4,
    );

    assert!(dry_rms > 0.01, "sanity: dry bright clip audible, got {dry_rms}");
    assert!(
        wet_rms < dry_rms * 0.5,
        "rack (lpf→reverb→fader) should attenuate a 4 kHz clip: dry={dry_rms} wet={wet_rms}"
    );
}

#[test]
fn bare_clip_unchanged_by_sprint_565() {
    // Backward-compatibility guard: a clip with NO strip must render exactly as
    // before — audible at its position, silent elsewhere.
    let dir = temp_dir("legacy565");
    write_sine_wav(&dir, "tone.wav", 220.0, 0.25);
    let prog = "sample v = file(\"tone.wav\")\n\
                song s { section m { v at beat(0) } }\n\
                play(s)\n";
    let cfg = RenderConfig { sample_rate: SR, duration_seconds: 1.0, channels: 2, rng_seed: None };
    let samples = render_to_samples_with_base(prog, &dir, &cfg).expect("render");
    assert!(window_rms(&samples, 0.0, 0.24) > 0.01, "bare clip should sound at beat 0");
    assert!(window_rms(&samples, 0.4, 0.9) < 1e-4, "bare clip should be silent after it ends");
}

#[test]
fn clip_coexists_with_a_note_track_in_one_section() {
    // Pins the emit contract the DAW relies on: in one section, note-track refs
    // are `+`-joined, and audio-clip `at` placements follow on their OWN lines
    // (NOT `+`-joined — `track + sample` is a type error). The emitter must
    // produce exactly this shape.
    let dir = temp_dir("mixed");
    write_sine_wav(&dir, "tone.wav", 330.0, 0.2);
    let prog = "synth Bass = saw(110hz) -> adsr(0.01, 0.05, 0.7, 0.1)\n\
                pattern p = { C2:1 C2:1 }\n\
                track t { Bass plays p }\n\
                sample v = file(\"tone.wav\")\n\
                song s { section m { t:1bars\n  v at beat(2) } }\n\
                play(s)\n";
    let cfg = RenderConfig { sample_rate: SR, duration_seconds: 2.0, channels: 2, rng_seed: None };
    let samples = render_to_samples_with_base(prog, &dir, &cfg).expect("mixed section should render");
    // Note track sounds early; audio clip at beat 2 (t=1.0s).
    assert!(window_rms(&samples, 0.0, 0.4) > 0.005, "note track should sound");
    assert!(window_rms(&samples, 1.0, 1.18) > 0.005, "audio clip should sound at beat 2");
}

//! A sound with `voices(...)` plays the same notes the same way wherever it
//! plays: in the app's bounce, from the song text on its own, and live from
//! a MIDI keyboard through the note preview.

use crate::project::{base_track, blank_session, clip, note};
use crate::session::Session;

const SR: f64 = crate::audio::SAMPLE_RATE as f64;

/// A legato sound with a 200 ms glide, playing A3 from 0 to 1 s and A4 from
/// 0.5 to 1.5 s, at 120 BPM.
fn gliding_song() -> Session {
    let mut song = blank_session();
    let mut track = base_track(1, "Bass", "sine(@pitch) -> voices(\"legato\", glide: 200ms) -> adsr(0.005, 0.1, 1.0, 0.1)");
    track.clips = vec![clip(10, 0.0, 1.0, false, vec![note(57, 0.0, 2.0, 0.8), note(69, 1.0, 2.0, 0.8)])];
    song.tracks.push(track);
    song
}

fn left(stereo: &[f32]) -> Vec<f32> {
    stereo.chunks(2).map(|frame| frame[0]).collect()
}

/// The level of the partial at `freq` in `x`, through a Hann window.
fn partial(x: &[f32], freq: f64) -> f64 {
    let n = x.len() as f64;
    let w = 2.0 * std::f64::consts::PI * freq / SR;
    let (mut re, mut im) = (0.0, 0.0);
    for (i, &s) in x.iter().enumerate() {
        let hann = 0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / (n - 1.0)).cos();
        re += s as f64 * hann * (w * i as f64).cos();
        im += s as f64 * hann * (w * i as f64).sin();
    }
    2.0 * (re * re + im * im).sqrt() / (n * 0.5)
}

/// The pitch of a pure tone over 12 ms around `at_s`, from its upward zero
/// crossings.
fn pitch_at(x: &[f32], at_s: f64) -> f64 {
    let frame = &x[((at_s - 0.006) * SR) as usize..((at_s + 0.006) * SR) as usize];
    let crossings: Vec<f64> = frame
        .windows(2)
        .enumerate()
        .filter(|(_, w)| w[0] < 0.0 && w[1] >= 0.0)
        .map(|(i, w)| i as f64 + (w[0] / (w[0] - w[1])) as f64)
        .collect();
    (crossings.len() - 1) as f64 * SR / (crossings[crossings.len() - 1] - crossings[0])
}

/// How far A3 is under A4 from 100 to 450 ms after A4 starts at `a4_s`, in
/// dB, and the pitch every 20 ms of the first 300 ms from that start.
fn heard(x: &[f32], a4_s: f64) -> (f64, Vec<f64>) {
    let after = &x[((a4_s + 0.1) * SR) as usize..((a4_s + 0.45) * SR) as usize];
    let under = 20.0 * (partial(after, 220.0) / partial(after, 440.0)).log10();
    let pitches = (1..=15).map(|i| pitch_at(x, a4_s + 0.02 * i as f64)).collect();
    (under, pitches)
}

#[test]
fn the_song_text_plays_the_glide_of_the_bounce() {
    let song = gliding_song();
    let bounce = crate::mixdown::render_mix(&song, &std::env::temp_dir(), None).expect("bounce");
    let text = song.to_song_text().expect("the song text");
    assert!(text.contains("voices(\"legato\", glide: 200ms)"), "the text keeps the voices stage:\n{text}");
    let config = lovelace::RenderConfig { sample_rate: SR, duration_seconds: bounce.len() as f64 / 2.0 / SR, channels: 2, rng_seed: None };
    let played = lovelace::render_to_samples_capped(&text, &config).unwrap_or_else(|e| panic!("{e}\n{text}"));
    let n = bounce.len().min(played.len());
    let worst = bounce[..n].iter().zip(&played[..n]).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
    assert!(worst <= 1e-6, "the text is {worst} off the bounce");
    let (under, pitches) = heard(&left(&bounce), 0.5);
    eprintln!("bounce: A3 {under:.1} dB under A4, pitch every 20 ms {pitches:.1?}");
    assert!(under < -60.0, "the bounce plays one note at a time");
}

#[test]
fn a_keyboard_plays_the_glide_of_the_bounce() {
    let song = gliding_song();
    let bounce = left(&crate::mixdown::render_mix(&song, &std::env::temp_dir(), None).expect("bounce"));

    // The note preview: the track alone, compiled to an engine whose notes
    // the keyboard starts and ends as they are played.
    let lace = song.for_note_preview(1).expect("a preview").to_lace().expect("the preview text");
    let config = lovelace::RenderConfig { sample_rate: SR, duration_seconds: 1.0, channels: 2, rng_seed: None };
    let mut engine = lovelace::prepare_audio_engine(&lace, &config).expect("the preview engine");
    let template = engine.capture_note_templates()[0];
    engine.clear_timeline();
    let block = engine.config.block_size;
    let blocks_at = |seconds: f64| (seconds * SR / block as f64).round() as usize;
    let (a4_on, a3_off, end) = (blocks_at(0.5), blocks_at(1.0), blocks_at(1.6));
    let mut played = Vec::new();
    let mut buffer = vec![0.0f32; 2 * block];
    let a3 = engine.note_on_now(57, 0.8, 0.0, template);
    let mut a4 = None;
    for i in 0..end {
        if i == a4_on {
            a4 = Some(engine.note_on_now(69, 0.8, 0.0, template));
        }
        if i == a3_off {
            engine.note_off_now(a3);
        }
        engine.process(&mut buffer);
        played.extend(left(&buffer));
    }
    engine.note_off_now(a4.expect("A4 started"));

    let (live_under, live) = heard(&played, (a4_on * block) as f64 / SR);
    let (bounce_under, bounced) = heard(&bounce, 0.5);
    eprintln!("keyboard: A3 {live_under:.1} dB under A4, pitch every 20 ms {live:.1?}");
    assert!(live_under < -60.0, "the keyboard plays one note at a time");
    assert!(bounce_under < -60.0, "the bounce plays one note at a time");
    for (i, (l, b)) in live.iter().zip(&bounced).enumerate() {
        assert!((l / b - 1.0).abs() < 0.005, "{} ms into the glide the keyboard plays {l:.2} Hz, the bounce {b:.2} Hz", 20 * (i + 1));
    }
}

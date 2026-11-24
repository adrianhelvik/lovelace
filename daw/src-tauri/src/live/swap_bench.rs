//! How long a track's new sound takes to be heard in the playing song, as
//! when a sound is tried from the sound picker. The new stem renders from the
//! start of the song, so the wait may grow with the playhead's place.
//!
//! `cargo test --release swap_bench -- --ignored --nocapture`

use std::sync::Arc;
use std::time::{Duration, Instant};

use super::drag_bench::{DEVICE_FRAMES, RATE};
use super::*;
use crate::mixdown::tests::{session, track};
use crate::session::Session;

const BARS: u32 = 128;

/// A bass that plays an eighth note on every half beat for `BARS` bars at
/// 120 BPM, and a pad held under it, which the swap leaves alone.
fn long_song(bass: &str) -> Session {
    let eighths: Vec<_> = (0..BARS * 8)
        .map(|i| serde_json::json!({ "pitch": 36 + (i % 4) * 3, "start_beats": i as f64 * 0.5, "length_beats": 0.4, "velocity": 0.8 }))
        .collect();
    let mut bass_track = track(1, bass, serde_json::Value::Array(eighths));
    bass_track.clips[0].length_bars = BARS as f64;
    let mut pad = track(2, "sine(@pitch) -> adsr(0.2, 0.1, 0.8, 0.3)", serde_json::json!([{ "pitch": 60, "start_beats": 0.0, "length_beats": BARS as f64 * 4.0, "velocity": 0.3 }]));
    pad.clips[0].length_bars = BARS as f64;
    let mut s = session(vec![bass_track, pad]);
    s.imports = crate::plugins::resolve_imports(&s, &crate::plugins::plugins_dir());
    s
}

/// Plays `from` at `bar` in real time, hands `to` over as the app does when a
/// sound is tried, and returns the wall time until the new stem has faded in.
/// The fade (`SWAP_FADE_FRAMES`) is shorter than a device buffer, so this is
/// also when the new stem reached the playhead, to within one buffer.
fn swap_latency(from: &str, to: &str, bar: u32) -> Duration {
    let base = crate::plugins::plugins_dir();
    let song = long_song(from);
    let mut cache = SongCache::default();
    let mut player = LivePlayer::new();
    let report: Report = Arc::new(|e| panic!("{e}"));
    let load = cache.prepare(&song, false, &base, false, &mut |job| job(), report.clone()).expect("prepare");
    player.load(load, &mut drop);
    let frame = ((bar - 1) as f64 * 2.0 * RATE) as u64;
    player.start_at(frame, &mut drop);

    let mut edited = song.clone();
    edited.tracks[0].instrument = to.into();
    edited.imports = crate::plugins::resolve_imports(&edited, &base);
    let mut spawn = |job: Box<dyn FnOnce() + Send>| {
        std::thread::spawn(job);
    };
    let begin = Instant::now();
    let load = cache.prepare(&edited, false, &base, true, &mut spawn, report).expect("prepare the edit");
    let new = load.stems.first().cloned().expect("the bass is re-rendered");
    player.load(load, &mut drop);

    let mut buf = vec![0.0f32; DEVICE_FRAMES * 2];
    let mut played = 0usize;
    loop {
        let due = Duration::from_secs_f64(played as f64 / RATE);
        if let Some(wait) = due.checked_sub(begin.elapsed()) {
            std::thread::sleep(wait);
        }
        player.render(&mut buf, None, &mut drop);
        played += DEVICE_FRAMES;
        let slot = player.strips.iter().find(|s| s.id == 1).expect("bass strip");
        if Arc::ptr_eq(&slot.stem, &new) {
            let done = begin.elapsed();
            new.cancel();
            return done;
        }
        assert!(begin.elapsed() < Duration::from_secs(120), "the new sound never came in");
    }
}

#[test]
#[ignore = "a bench: plays in real time"]
fn swap_bench_a_tried_sound_comes_in_at_the_start_and_late_in_a_long_song() {
    let cases = [
        ("analog saw → square", "saw(@pitch) -> lpf(900, 0.3) -> adsr(0.003, 0.2, 0.5, 0.1)", "square(@pitch) -> lpf(1200, 0.2) -> adsr(0.003, 0.2, 0.5, 0.1)"),
        ("analog saw → supersaw", "saw(@pitch) -> lpf(900, 0.3) -> adsr(0.003, 0.2, 0.5, 0.1)", "supersaw(@pitch, 2, 14, 0.3) -> lpf(650, 0.4) -> drive(0.2) -> adsr(0.01, 0.3, 0.85, 0.2)"),
        ("analog saw → plugin round_bass", "saw(@pitch) -> lpf(900, 0.3) -> adsr(0.003, 0.2, 0.5, 0.1)", "round_bass(cutoff: 1500)"),
    ];
    for (name, from, to) in cases {
        for bar in [1, 32, 64, 120] {
            let heard = swap_latency(from, to, bar);
            eprintln!("{name:32} bar {bar:3}: new sound in after {:5.0} ms", heard.as_secs_f64() * 1000.0);
        }
    }
}

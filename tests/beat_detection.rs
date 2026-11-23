//! The hit and tempo detector on drums the engine plays.
//!
//! The unit tests in `src/audio/beats.rs` use drums made in the test. These
//! use the engine's own drum voices, which have clicks, noise and tails of
//! their own.

use lovelace::audio::beats::analyze;
use lovelace::audio::sample::SampleData;
use lovelace::{render_to_samples, RenderConfig};

const SR: f64 = 44100.0;

fn render_beat(bpm: u32, rows: &str, bars: usize) -> SampleData {
    // One bar of the grid, written out for every bar.
    let rows: String = rows
        .lines()
        .filter_map(|line| line.split_once(':'))
        .map(|(name, cells)| format!("{name}: {}\n", vec![cells.trim(); bars].join(" ")))
        .collect();
    let source = format!(
        "drums beat [16] {{\n{rows}\n}}\ntrack d {{ drum_kit() plays beat }}\nsection a {{ d }}\nsong s {{ ctx tempo = {bpm}\n a }}\nplay(s)\n"
    );
    let seconds = bars as f64 * 4.0 * 60.0 / bpm as f64;
    let config = RenderConfig { sample_rate: SR, duration_seconds: seconds, channels: 1, rng_seed: Some(1) };
    let buffer = render_to_samples(&source, &config).unwrap_or_else(|e| panic!("render failed: {e}"));
    SampleData { length_samples: buffer.len(), buffer, channels: 1, sample_rate: SR as u32 }
}

/// The seconds of every 16th step of `bars` bars that has a hit in any row.
fn steps(bpm: u32, rows: &str, bars: usize) -> Vec<f64> {
    let grids: Vec<Vec<bool>> = rows
        .lines()
        .filter_map(|line| line.split_once(':'))
        .map(|(_, cells)| cells.split_whitespace().map(|c| c != ".").collect())
        .collect();
    let step = 60.0 / bpm as f64 / 4.0;
    (0..bars * 16).filter(|&i| grids.iter().any(|g| g[i % 16])).map(|i| i as f64 * step).collect()
}

fn check(bpm: u32, rows: &str, bars: usize) {
    let audio = render_beat(bpm, rows, bars);
    let found = analyze(&audio);
    let tempo = found.tempo.expect("an engine drum beat has a tempo");
    let expected = steps(bpm, rows, bars);
    let worst = expected
        .iter()
        .map(|e| found.hits.iter().map(|h| (h.seconds - e).abs()).fold(f64::INFINITY, f64::min))
        .fold(0.0, f64::max);
    eprintln!("{bpm} BPM: found {:.3} BPM, worst hit {:.2} ms, downbeat {:.4} s", tempo.bpm, worst * 1000.0, tempo.first_downbeat_seconds);
    assert!((tempo.bpm - bpm as f64).abs() <= 0.5, "found {} BPM", tempo.bpm);
    assert!(worst <= 0.005, "a hit is {:.2} ms off", worst * 1000.0);
    assert!(tempo.first_downbeat_seconds < 0.005);
}

#[test]
fn a_house_beat_from_the_drum_kit_has_its_tempo_and_hits() {
    check(
        124,
        "  kick:  x . . . x . . . x . . . x . . .\n  snare: . . . . x . . . . . . . x . . .\n  hat:   . . x . . . x . . . x . . . x .",
        4,
    );
}

#[test]
fn a_drum_and_bass_beat_from_the_drum_kit_is_174() {
    check(
        174,
        "  kick:  x . . . . . . . . . x . . . . .\n  snare: . . . . x . . . . . . . x . . .\n  hat:   . . x . . . x . . . x . . . x .",
        4,
    );
}

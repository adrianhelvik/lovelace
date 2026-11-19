//! Analyse a WAV file: print its notes and a summary of its pitch track.
//!
//! ```text
//! cargo run --release --example analyze -- take.wav
//! cargo run --release --example analyze -- take.wav --track
//! ```
//!
//! With `--track`, every frame is printed too, as time, Hz, MIDI note and
//! energy in dBFS.
//!
//! The summary shows how continuous the track is. Inside a voiced stretch, a
//! sung or spoken pitch moves smoothly, so a step of more than 300 cents from
//! one 5 ms frame to the next is almost always a tracking error, such as an
//! octave jump.

#[path = "support/wav.rs"]
#[allow(dead_code)]
mod wav;

use std::path::Path;
use std::process::ExitCode;
use std::time::Instant;

use lovelace_vocal::analysis::analyze;
use lovelace_vocal::{hz_to_midi, mono, HOP_SECONDS};

/// A step larger than this between two voiced frames counts as a jump, in
/// cents.
const JUMP_CENTS: f32 = 300.0;
/// Jumps listed one by one before the rest are only counted.
const JUMPS_LISTED: usize = 10;

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let print_track = arguments.iter().any(|a| a == "--track");
    let Some(path) = arguments.iter().find(|a| !a.starts_with("--")) else {
        eprintln!("Pass a WAV file: cargo run --release --example analyze -- take.wav [--track]");
        return ExitCode::FAILURE;
    };
    let wav = match wav::read(Path::new(path)) {
        Ok(wav) => wav,
        Err(error) => {
            eprintln!("Cannot read {path}: {error}");
            return ExitCode::FAILURE;
        }
    };

    let audio = mono(&wav.channels);
    let seconds = audio.len() as f64 / wav.sample_rate as f64;
    let started = Instant::now();
    let analysis = analyze(&audio, wav.sample_rate);
    let elapsed = started.elapsed().as_secs_f64();

    println!("{path}: {seconds:.2} s at {} Hz, {} channel(s)", wav.sample_rate, wav.channels.len());
    println!("analysed in {:.3} s, {:.0} times real time", elapsed, seconds / elapsed.max(1e-9));
    println!();

    let f0 = &analysis.f0;
    let voiced: Vec<f32> = f0.iter().copied().filter(|&hz| hz > 0.0).collect();
    let share = voiced.len() as f32 / f0.len().max(1) as f32 * 100.0;
    println!("frames: {}, voiced: {} ({share:.1}%)", f0.len(), voiced.len());
    if !voiced.is_empty() {
        let mut sorted = voiced.clone();
        sorted.sort_by(f32::total_cmp);
        let at = |fraction: f32| sorted[((sorted.len() - 1) as f32 * fraction).round() as usize];
        println!(
            "pitch: lowest {}, 5% {}, median {}, 95% {}, highest {}",
            describe(at(0.0)),
            describe(at(0.05)),
            describe(at(0.5)),
            describe(at(0.95)),
            describe(at(1.0))
        );
    }

    let runs = voiced_runs(f0);
    let longest = runs.iter().map(|run| run.len()).max().unwrap_or(0);
    println!("voiced stretches: {}, longest {:.2} s", runs.len(), longest as f64 * HOP_SECONDS);
    let jumps: Vec<usize> = runs
        .iter()
        .flat_map(|run| run.clone().skip(1))
        .filter(|&frame| step_cents(f0[frame - 1], f0[frame]).abs() > JUMP_CENTS)
        .collect();
    println!("jumps over {JUMP_CENTS} cents inside voiced stretches: {}", jumps.len());
    for &frame in jumps.iter().take(JUMPS_LISTED) {
        println!(
            "  at {:.3} s: {:.1} Hz to {:.1} Hz ({:+.0} cents)",
            frame as f64 * HOP_SECONDS,
            f0[frame - 1],
            f0[frame],
            step_cents(f0[frame - 1], f0[frame])
        );
    }
    println!();

    let tuning = lovelace_vocal::scale::tuning_offset(&analysis.notes, None);
    println!("tuning: {:+.0} cents from concert pitch", tuning * 100.0);
    match lovelace_vocal::scale::estimate_key(&analysis.notes) {
        Some(key) => println!("key: {key}"),
        None => println!("key: not enough notes to tell"),
    }
    println!();

    println!("notes: {}", analysis.notes.len());
    for note in &analysis.notes {
        println!("  {:7.3} s to {:7.3} s  {}", note.start, note.end, describe_midi(note.pitch));
    }

    if print_track {
        println!();
        println!("time      Hz        MIDI    dBFS");
        for (frame, (&hz, &energy)) in f0.iter().zip(&analysis.energy).enumerate() {
            let midi = if hz > 0.0 { format!("{:.2}", hz_to_midi(hz)) } else { "-".to_string() };
            let decibels = 20.0 * energy.max(1e-10).log10();
            println!("{:<9.3} {:<9.2} {midi:<7} {decibels:.1}", frame as f64 * HOP_SECONDS, hz);
        }
    }
    ExitCode::SUCCESS
}

/// Frame ranges where every frame is voiced.
fn voiced_runs(f0: &[f32]) -> Vec<std::ops::Range<usize>> {
    let mut runs = Vec::new();
    let mut start = None;
    for (frame, &hz) in f0.iter().enumerate() {
        match (hz > 0.0, start) {
            (true, None) => start = Some(frame),
            (false, Some(first)) => {
                runs.push(first..frame);
                start = None;
            }
            _ => {}
        }
    }
    if let Some(first) = start {
        runs.push(first..f0.len());
    }
    runs
}

fn step_cents(from_hz: f32, to_hz: f32) -> f32 {
    1200.0 * (to_hz / from_hz).log2()
}

/// A frequency with its note name, such as `220.0 Hz (A3 +0)`.
fn describe(hz: f32) -> String {
    format!("{hz:.1} Hz ({})", describe_midi(hz_to_midi(hz)))
}

/// A MIDI pitch as a note name and cents, such as `A3 -12`.
fn describe_midi(midi: f32) -> String {
    const NAMES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
    let nearest = midi.round();
    let cents = ((midi - nearest) * 100.0).round();
    let index = (nearest as i32).rem_euclid(12) as usize;
    let octave = (nearest as i32).div_euclid(12) - 1;
    format!("{}{octave} {cents:+.0}", NAMES[index])
}

//! Render a take through the whole engine, or render demonstrations of the
//! synthetic singer, to WAV files for a person to listen to.
//!
//! ```text
//! cargo run --release -p lovelace-vocal --example render -- <input.wav> <output.wav> [edit flags]
//! cargo run --release -p lovelace-vocal --example render -- <directory>
//! ```
//!
//! With two WAV files, the input goes through `analyze`, `plan` and `render`
//! with the edit the flags give, and the result is written to the output.
//! The flags are the arguments of `vocal(...)`, each with one number:
//!
//! ```text
//! --key "A minor" --tune 1 --glide 0.02 --vibrato 0.6 --drift 1 --harmony 0
//! --transpose 12 --formant 0 --gender 0.9 --breath 0.12 --tension 0
//! ```
//!
//! It then prints what came out: the share of voiced frames, how far the pitch
//! tracked in the output is from the plan's target, and how far the formants
//! moved on voiced and on unvoiced frames.
//!
//! With a directory, the singer sings a short melody with vibrato. Every file
//! is the same take rendered with one plan: unchanged, shifted, with moved
//! formants, breathy, whispered, pressed, soft, and with the vibrato held
//! still.

// The example only writes WAV files.
#[allow(dead_code)]
#[path = "support/wav.rs"]
mod wav;

#[path = "support/measure.rs"]
mod measure;

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;

use lovelace_vocal::analysis::analyze;
use lovelace_vocal::plan::plan;
use lovelace_vocal::render::render;
use lovelace_vocal::testing::{sing, SungNote, Voice};
use lovelace_vocal::{midi_to_hz, mono, Analysis, Curve, Key, Plan, VocalEdit, HOP_SECONDS};

const SAMPLE_RATE: u32 = 44_100;

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    match arguments.as_slice() {
        [input, output, flags @ ..] if input.ends_with(".wav") => render_take(Path::new(input), Path::new(output), flags),
        [directory] => render_demos(&PathBuf::from(directory)),
        _ => {
            eprintln!("render needs two WAV files and edit flags, or a directory for the demos:");
            eprintln!("  cargo run --release -p lovelace-vocal --example render -- in.wav out.wav --transpose 12 --gender 0.9");
            eprintln!("  cargo run --release -p lovelace-vocal --example render -- <directory>");
            ExitCode::from(2)
        }
    }
}

/// Run `input` through the engine with the edit in `flags`, write the result to
/// `output` and print the measurements.
fn render_take(input: &Path, output: &Path, flags: &[String]) -> ExitCode {
    let edit = match parse_edit(flags) {
        Ok(edit) => edit,
        Err(message) => {
            eprintln!("{message}");
            return ExitCode::from(2);
        }
    };
    let take = match wav::read(input) {
        Ok(take) => take,
        Err(error) => {
            eprintln!("render cannot read {}: {error}", input.display());
            return ExitCode::FAILURE;
        }
    };
    let rate = take.sample_rate;
    let seconds = take.channels.first().map_or(0, Vec::len) as f64 / rate as f64;

    let started = Instant::now();
    let analysis = analyze(&mono(&take.channels), rate);
    let analysed = started.elapsed().as_secs_f64();
    let planned = plan(&analysis, &edit);
    let started = Instant::now();
    let channels = render(&take.channels, rate, &analysis, &planned);
    let rendered = started.elapsed().as_secs_f64();

    if let Err(error) = wav::write(output, &wav::Wav { sample_rate: rate, channels: channels.clone() }) {
        eprintln!("render cannot write {}: {error}", output.display());
        return ExitCode::FAILURE;
    }
    println!("{} -> {}", input.display(), output.display());
    println!("{seconds:.2} s at {rate} Hz, {} channel(s)", take.channels.len());
    println!(
        "analysis {:.0} ms ({:.0} times real time), render {:.0} ms ({:.0} times real time)",
        analysed * 1000.0,
        seconds / analysed.max(1e-9),
        rendered * 1000.0,
        seconds / rendered.max(1e-9)
    );

    let before = mono(&take.channels);
    let after = mono(&channels);
    let voiced = analysis.f0.iter().filter(|&&f| f > 0.0).count();
    println!();
    println!("voiced frames: {voiced} of {} ({:.1} %)", analysis.f0.len(), 100.0 * voiced as f64 / analysis.f0.len().max(1) as f64);

    let tracked = analyze(&after, rate);
    let error = measure::pitch_error(&planned.f0, &tracked.f0);
    if let Ok(path) = std::env::var("VOCAL_FRAMES_CSV") {
        // One line per frame: seconds, then the sung, planned and output pitch in Hz.
        let lines: Vec<String> = (0..planned.f0.len())
            .map(|frame| {
                let heard = tracked.f0.get(frame).copied().unwrap_or(0.0);
                format!("{:.3},{:.2},{:.2},{:.2}", frame as f64 * lovelace_vocal::HOP_SECONDS, analysis.f0[frame], planned.f0[frame], heard)
            })
            .collect();
        if let Err(error) = std::fs::write(&path, lines.join("\n")) {
            eprintln!("Could not write the frames to {path}: {error}");
        }
    }
    println!(
        "pitch in the output against the plan: median {:.1} cents, 95th percentile {:.1} cents, over {} of {} planned voiced frames ({} more than half an octave off)",
        error.median_cents, error.p95_cents, error.tracked, error.planned, error.octave_errors
    );

    let mut formant: Vec<f32> = planned.formant.clone();
    formant.sort_by(f32::total_cmp);
    let asked = formant.get(formant.len() / 2).copied().unwrap_or(1.0) as f64;
    println!("formant scale the plan asks for: {asked:.3} ({:+.2} semitones)", 12.0 * asked.log2());
    for (name, kind) in [("voiced", measure::Frames::Voiced), ("unvoiced", measure::Frames::Unvoiced)] {
        let shift = measure::envelope_shift(&before, &after, rate, &analysis.f0, &planned.f0, kind);
        println!(
            "formant scale measured on {name} frames: {:.3} ({:+.2} semitones) over {} frames, envelopes {:.1} dB apart at that scale and {:.1} dB at scale 1",
            shift.scale,
            12.0 * shift.scale.log2(),
            shift.frames,
            shift.residual_db,
            shift.unscaled_residual_db
        );
    }
    ExitCode::SUCCESS
}

/// The edit the flags give. Every flag takes one value.
fn parse_edit(flags: &[String]) -> Result<VocalEdit, String> {
    let mut edit = VocalEdit::default();
    for pair in flags.chunks(2) {
        let [flag, value] = pair else {
            return Err(format!("render needs a value after {}", pair[0]));
        };
        let number = || value.parse::<f32>().map_err(|_| format!("render needs a number after {flag}, not \"{value}\""));
        match flag.as_str() {
            "--key" => edit.key = Some(Key::parse(value).ok_or_else(|| format!("render does not know the key \"{value}\""))?),
            "--tune" => edit.tune = number()?,
            "--glide" => edit.glide = number()?,
            "--vibrato" => edit.vibrato = number()?,
            "--drift" => edit.drift = number()?,
            "--harmony" => edit.harmony = number()?.round() as i32,
            "--transpose" => edit.transpose = Curve::constant(number()?),
            "--formant" => edit.formant = Curve::constant(number()?),
            "--gender" => edit.gender = Curve::constant(number()?),
            "--breath" => edit.breath = Curve::constant(number()?),
            "--tension" => edit.tension = Curve::constant(number()?),
            _ => return Err(format!("render does not know the flag {flag}")),
        }
    }
    Ok(edit)
}

/// Write the demonstrations of the synthetic singer to `directory`.
fn render_demos(directory: &Path) -> ExitCode {
    if let Err(error) = std::fs::create_dir_all(directory) {
        eprintln!("render cannot create {}: {error}", directory.display());
        return ExitCode::FAILURE;
    }

    let melody = melody();
    let sung = sing(&Voice::ah(), &melody, 4.6, SAMPLE_RATE);
    let analysis = Analysis { sample_rate: SAMPLE_RATE, f0: sung.f0.clone(), energy: Vec::new(), notes: Vec::new() };
    let frames = analysis.f0.len();
    let unchanged = Plan {
        f0: analysis.f0.clone(),
        formant: vec![1.0; frames],
        breath: vec![0.0; frames],
        tension: vec![0.0; frames],
        notes: Vec::new(),
    };
    let shifted = |semitones: f32| Plan {
        f0: analysis.f0.iter().map(|&f| f * 2f32.powf(semitones / 12.0)).collect(),
        ..unchanged.clone()
    };
    // For every voiced frame, the centre pitch of the note sung there.
    let held = analysis
        .f0
        .iter()
        .enumerate()
        .map(|(i, &f)| {
            let time = i as f64 * HOP_SECONDS;
            match melody.iter().find(|n| time >= n.start && time < n.start + n.length) {
                Some(note) if f > 0.0 => midi_to_hz(note.pitch),
                _ => 0.0,
            }
        })
        .collect();

    let demos = [
        ("unchanged", unchanged.clone()),
        ("up-4-semitones", shifted(4.0)),
        ("down-5-semitones", shifted(-5.0)),
        ("down-12-semitones", shifted(-12.0)),
        ("vibrato-held-still", Plan { f0: held, ..unchanged.clone() }),
        ("formants-up-3-semitones", Plan { formant: vec![2f32.powf(3.0 / 12.0); frames], ..unchanged.clone() }),
        ("formants-down-3-semitones", Plan { formant: vec![2f32.powf(-3.0 / 12.0); frames], ..unchanged.clone() }),
        ("breathy", Plan { breath: vec![0.4; frames], ..unchanged.clone() }),
        ("whisper", Plan { breath: vec![1.0; frames], ..unchanged.clone() }),
        ("pressed", Plan { tension: vec![1.0; frames], ..unchanged.clone() }),
        ("soft", Plan { tension: vec![-1.0; frames], ..unchanged.clone() }),
    ];

    let original = wav::Wav { sample_rate: SAMPLE_RATE, channels: vec![sung.audio.clone()] };
    if let Err(code) = write(directory, "original", &original) {
        return code;
    }
    for (name, plan) in &demos {
        let channels = render(std::slice::from_ref(&sung.audio), SAMPLE_RATE, &analysis, plan);
        if let Err(code) = write(directory, name, &wav::Wav { sample_rate: SAMPLE_RATE, channels }) {
            return code;
        }
    }
    ExitCode::SUCCESS
}

/// A short melody in A minor: two phrases, the second one legato.
fn melody() -> Vec<SungNote> {
    let note = |start: f64, length: f64, pitch: f32| SungNote::steady(start, length, pitch).with_vibrato(35.0, 5.5);
    vec![
        note(0.2, 0.45, 57.0),
        note(0.75, 0.45, 60.0),
        note(1.3, 0.45, 64.0),
        note(1.85, 0.7, 62.0),
        note(2.8, 0.4, 64.0),
        note(3.2, 0.4, 62.0),
        note(3.6, 0.8, 57.0),
    ]
}

fn write(directory: &std::path::Path, name: &str, audio: &wav::Wav) -> Result<(), ExitCode> {
    let path = directory.join(format!("{name}.wav"));
    match wav::write(&path, audio) {
        Ok(()) => {
            println!("{}", path.display());
            Ok(())
        }
        Err(error) => {
            eprintln!("render cannot write {}: {error}", path.display());
            Err(ExitCode::FAILURE)
        }
    }
}

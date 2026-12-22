//! Drive the pressure-based voice from a stream of microphone samples.
//!
//! The geometry controller listens with a bank of physically played
//! postures. The movement model uses short spectra and a fixed-delay
//! pitch path. Both support the same capture and replay protocol. The
//! older PHYS49A observer remains available through `--model`.
//!
//!     cargo run --release -p lovelace-vocal --example voice_mirror -- \
//!         --geometry 2 --semitones 3 < input.f32le > output.f32le
//!
//!     cargo run --release -p lovelace-vocal --example voice_mirror -- \
//!         --model examples/voice/imitation/two-voices.model \
//!         --profile am_michael --analysis-scale .914 \
//!         --semitones 3 < input.f32le > output.f32le

#[path = "voice_mirror/follower.rs"]
mod follower;
#[path = "voice_mirror/model.rs"]
mod model;
#[path = "voice_mirror/observer.rs"]
mod observer;
#[path = "voice_mirror/slopes.rs"]
mod slopes;
#[path = "voice_mirror/wire.rs"]
mod wire;

use std::{
    error::Error,
    ffi::OsString,
    io::{self, Read, Write},
    num::{NonZeroU32, NonZeroUsize},
    path::PathBuf,
};

use lovelace_vocal::synthesis::{revoice as renderer, PhysicalProfile};

use follower::{Follower, Predictor};
use model::Model;
use observer::HOP;

const HELP: &str = "\
Usage:
  voice_mirror --geometry PASSES [--timing MODE] [--frication] [--aspirated-vowels]
              [--quiet-notes] [--capture] [--profile NAME] [--semitones N]
  voice_mirror --listen PATH [--capture] [--profile NAME] [--semitones N]
  voice_mirror --model PATH [--profile NAME] [--semitones N] [--analysis-scale FACTOR]
  voice_mirror --capture --model PATH [--semitones N] [--analysis-scale FACTOR]
  voice_mirror --replay [--medial] [--profile NAME] [--batch-frames COUNT]
  voice_mirror --tract-slopes COUNT [--with-gain] [--profile NAME]
  voice_mirror --reflex HZ VARIATION SEED COUNT

Audio is mono 24 kHz f32le. Captures are 39-float f32le movement rows.

  --reflex               Generate a laryngeal vibrato control without audio input.
                         Rate 3.5 to 8.25 Hz, variation 0 to 0.35, nonzero u32
                         seed and 1 to 4200 hops. Return one f32le excursion
                         per 5 ms, with a typical settled peak near 1.
  --listen PATH          Use a VOCMAP1 movement model with a 20 ms delay.
                         Default af_heart. Also supports am_michael.
                         Align and drain at EOF as with --geometry.
  --geometry PASSES      Estimate gestures without a model. Use 0 to 3 correction
                         passes. Preparation takes seconds. Audio is aligned and
                         drained at EOF. Capture writes one row per hop plus a
                         final command for nonempty input.
  --timing MODE          Geometry only. Algorithmic delay in milliseconds is
                         70 + 25 × PASSES for standard (default) or
                         60 + 15 × PASSES for responsive.
  --frication            Geometry only. Refine the color and level of strong
                         oral frication with the existing output delay.
  --aspirated-vowels     Geometry only. Use diffuse breath through measured
                         vowel and nasal postures for unvoiced color.
  --quiet-notes          Geometry only. Recover strongly periodic notes masked
                         by louder input, at the existing output delay.
  --model PATH           Use a PHYS49A observer with a 25 ms control delay.
                         Append silence to preserve the delayed tail.
  --capture              Write movements instead of audio. --model capture needs
                         whole 120-sample hops and starts on the fifth hop.
  --replay               Read movements and write 120 samples per row.
                         Use the capture profile for --geometry or --listen.
                         Skip the first 96 samples and keep the input length.
  --medial               Replay 41-float rows with depth and rounding ratios appended.
  --batch-frames COUNT   Reset replay for each take of COUNT rows.
  --tract-slopes COUNT   Read f32le rows of 22 oral areas and velum area (mm²),
                         then COUNT frequencies (1 to 64, each 0 to 24000 Hz).
                         Return 23 f32le values per frequency in row order:
                         dB per ln(effective oral width) and dB per sqrt(cm²)
                         of velum area. DC gives zeros; the squared transfer
                         magnitude in the denominator is floored at 1e-18.
  --with-gain            Tract slopes only. Append the transfer magnitude in
                         dB to each frequency's reply, with a floor of -180 dB.
  --profile NAME         Voice anatomy such as af_heart, default generic
  --semitones N          Pitch interval from -24 to +24, default 0
  --analysis-scale N     Input formant scale from 0.65 to 1.45, default 1
  -h, --help             Show this message";

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Live,
    Capture,
    Replay,
}

struct Analysis {
    model: PathBuf,
    semitones: f32,
    scale: f32,
}

enum Action {
    Reflex {
        motor: Box<renderer::ReflexVibrato>,
        count: usize,
    },
    Geometry {
        corrections: usize,
        timing: renderer::Timing,
        frication: bool,
        aspirated_vowels: bool,
        quiet_notes: bool,
        semitones: f32,
        capture: bool,
    },
    Listen {
        model: PathBuf,
        semitones: f32,
        capture: bool,
    },
    Live(Analysis),
    Capture(Analysis),
    TractSlopes {
        count: usize,
        with_gain: bool,
    },
    Replay {
        batch_frames: Option<NonZeroUsize>,
        medial: bool,
    },
}

struct Options {
    profile: Option<PhysicalProfile>,
    action: Action,
}

impl Options {
    fn reflex(args: impl Iterator<Item = OsString>) -> Result<Self, String> {
        let values: Vec<_> = args.collect();
        let [rate, variation, seed, count] = values.as_slice() else {
            return Err("expected --reflex HZ VARIATION SEED COUNT on its own".into());
        };
        let rate = number(rate, "rate", 3.5, 8.25)?;
        let variation = number(variation, "variation", 0.0, 0.35)?;
        let seed = seed
            .to_str()
            .and_then(|s| s.parse::<NonZeroU32>().ok())
            .ok_or("seed must be a nonzero unsigned 32-bit integer")?;
        let count = count
            .to_str()
            .and_then(|s| s.parse::<usize>().ok())
            .filter(|n| (1..=4200).contains(n))
            .ok_or("count must be a number of hops from 1 to 4200")?;
        let motor =
            renderer::ReflexVibrato::new(rate, variation, seed).map_err(|e| e.to_string())?;
        Ok(Self {
            profile: None,
            action: Action::Reflex {
                motor: Box::new(motor),
                count,
            },
        })
    }

    fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Option<Self>, String> {
        let mut args = args.into_iter().peekable();
        if args.peek().is_some_and(|arg| arg == "--reflex") {
            return Self::reflex(args.skip(1)).map(Some);
        }
        let (mut model, mut profile, mut semitones, mut analysis_scale) = (None, None, None, None);
        let (mut mode, mut batch_frames, mut geometry, mut timing) = (None, None, None, None);
        let mut listener = None;
        let mut medial = false;
        let (mut frication, mut aspirated_vowels) = (false, false);
        let mut quiet_notes = false;
        let mut tract_slopes = None;
        let mut with_gain = false;
        while let Some(flag) = args.next() {
            let flag = flag.to_str().ok_or("expected an option name")?;
            if matches!(flag, "-h" | "--help") {
                return Ok(None);
            }
            let toggle = match flag {
                "--with-gain" => Some(&mut with_gain),
                "--medial" => Some(&mut medial),
                "--frication" => Some(&mut frication),
                "--aspirated-vowels" => Some(&mut aspirated_vowels),
                "--quiet-notes" => Some(&mut quiet_notes),
                _ => None,
            };
            if let Some(enabled) = toggle {
                if *enabled {
                    return Err(format!("{flag} can be supplied only once"));
                }
                *enabled = true;
                continue;
            }
            let selected = match flag {
                "--capture" => Some(Mode::Capture),
                "--replay" => Some(Mode::Replay),
                _ => None,
            };
            if let Some(selected) = selected {
                if mode.replace(selected).is_some() {
                    return Err("supply --capture or --replay only once".into());
                }
                continue;
            }
            if !matches!(
                flag,
                "--model"
                    | "--listen"
                    | "--geometry"
                    | "--timing"
                    | "--profile"
                    | "--semitones"
                    | "--analysis-scale"
                    | "--batch-frames"
                    | "--tract-slopes"
            ) {
                return Err(format!("unknown option {flag}"));
            }
            let value = args
                .next()
                .ok_or_else(|| format!("expected a value after {flag}"))?;
            let previous = match flag {
                "--timing" => {
                    let choice = match value.to_str() {
                        Some("standard") => renderer::Timing::Standard,
                        Some("responsive") => renderer::Timing::Responsive,
                        _ => return Err("--timing expects standard or responsive".into()),
                    };
                    timing.replace(choice).is_some()
                }
                "--geometry" => {
                    let count = value
                        .to_str()
                        .and_then(|s| s.parse::<usize>().ok())
                        .filter(|n| *n <= 3)
                        .ok_or("--geometry expects a correction count from 0 to 3")?;
                    geometry.replace(count).is_some()
                }
                "--tract-slopes" => {
                    let count = value
                        .to_str()
                        .and_then(|s| s.parse::<usize>().ok())
                        .filter(|n| (1..=slopes::MAX_FREQUENCIES).contains(n))
                        .ok_or("--tract-slopes expects a frequency count from 1 to 64")?;
                    tract_slopes.replace(count).is_some()
                }
                "--listen" => listener.replace(PathBuf::from(value)).is_some(),
                "--model" => model.replace(PathBuf::from(value)).is_some(),
                "--profile" => {
                    let name = value.to_str().ok_or("expected a profile name")?;
                    profile.replace(name.parse()?).is_some()
                }
                "--semitones" => semitones
                    .replace(number(&value, flag, -24.0, 24.0)?)
                    .is_some(),
                "--analysis-scale" => analysis_scale
                    .replace(number(&value, flag, 0.65, 1.45)?)
                    .is_some(),
                _ => batch_frames
                    .replace(
                        value
                            .to_str()
                            .and_then(|value| value.parse::<NonZeroUsize>().ok())
                            .ok_or("--batch-frames must be a positive integer")?,
                    )
                    .is_some(),
            };
            if previous {
                return Err(format!("{flag} can be supplied only once"));
            }
        }
        if let Some(path) = listener {
            if model.is_some()
                || geometry.is_some()
                || timing.is_some()
                || frication
                || aspirated_vowels
                || quiet_notes
                || medial
                || mode == Some(Mode::Replay)
                || batch_frames.is_some()
                || tract_slopes.is_some()
                || with_gain
                || analysis_scale.is_some()
            {
                return Err("--listen accepts only --profile, --semitones and --capture".into());
            }
            let voice = profile.unwrap_or(PhysicalProfile::Heart);
            if !matches!(voice, PhysicalProfile::Heart | PhysicalProfile::Michael) {
                return Err("--listen expects af_heart or am_michael".into());
            }
            return Ok(Some(Self {
                profile: Some(voice),
                action: Action::Listen {
                    model: path,
                    semitones: semitones.unwrap_or(0.0),
                    capture: mode == Some(Mode::Capture),
                },
            }));
        }
        if let Some(count) = tract_slopes {
            if mode.is_some()
                || model.is_some()
                || geometry.is_some()
                || timing.is_some()
                || frication
                || aspirated_vowels
                || quiet_notes
                || medial
                || batch_frames.is_some()
                || semitones.is_some()
                || analysis_scale.is_some()
            {
                return Err("--tract-slopes accepts only --profile and --with-gain".into());
            }
            return Ok(Some(Self {
                profile,
                action: Action::TractSlopes { count, with_gain },
            }));
        }
        if with_gain {
            return Err("--with-gain requires --tract-slopes".into());
        }
        if timing.is_some() && geometry.is_none() {
            return Err("--timing requires --geometry".into());
        }
        if frication && geometry.is_none() {
            return Err("--frication requires --geometry".into());
        }
        if aspirated_vowels && geometry.is_none() {
            return Err("--aspirated-vowels requires --geometry".into());
        }
        if quiet_notes && geometry.is_none() {
            return Err("--quiet-notes requires --geometry".into());
        }
        let mode = mode.unwrap_or(Mode::Live);
        if medial && mode != Mode::Replay {
            return Err("--medial requires --replay".into());
        }
        let action = if let Some(corrections) = geometry {
            if mode == Mode::Replay
                || model.is_some()
                || analysis_scale.is_some()
                || batch_frames.is_some()
            {
                return Err(
                    "--geometry accepts only --timing, --frication, --aspirated-vowels, \
                     --quiet-notes, --capture, --profile and --semitones"
                        .into(),
                );
            }
            Action::Geometry {
                corrections,
                timing: timing.unwrap_or_default(),
                frication,
                aspirated_vowels,
                quiet_notes,
                semitones: semitones.unwrap_or(0.0),
                capture: mode == Mode::Capture,
            }
        } else if mode == Mode::Replay {
            if model.is_some() || semitones.is_some() || analysis_scale.is_some() {
                return Err(
                    "--replay uses recorded controls without model, pitch, or scale options".into(),
                );
            }
            Action::Replay {
                batch_frames,
                medial,
            }
        } else {
            if batch_frames.is_some() {
                return Err("--batch-frames requires --replay".into());
            }
            let settings = Analysis {
                model: model.ok_or("choose --geometry PASSES, --listen PATH or --model PATH")?,
                semitones: semitones.unwrap_or(0.0),
                scale: analysis_scale.unwrap_or(1.0),
            };
            if mode == Mode::Capture {
                if profile.is_some() {
                    return Err("choose an output profile at replay time".into());
                }
                Action::Capture(settings)
            } else {
                Action::Live(settings)
            }
        };
        Ok(Some(Self { profile, action }))
    }
}

fn number(value: &OsString, name: &str, low: f32, high: f32) -> Result<f32, String> {
    value
        .to_str()
        .and_then(|value| value.parse().ok())
        .filter(|number| (low..=high).contains(number))
        .ok_or_else(|| format!("{name} must be a finite value from {low} to {high}"))
}

fn read_bytes(reader: &mut impl Read, bytes: &mut [u8]) -> io::Result<usize> {
    let mut filled = 0;
    while filled < bytes.len() {
        match reader.read(&mut bytes[filled..]) {
            Ok(0) => break,
            Ok(count) => filled += count,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        }
    }

    Ok(filled)
}

fn read_block(
    reader: &mut impl Read,
    bytes: &mut [u8; 4 * HOP],
    input: &mut [f32; HOP],
) -> io::Result<usize> {
    let filled = read_bytes(reader, bytes)?;
    let (samples, tail) = bytes[..filled].as_chunks::<4>();
    if !tail.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "incomplete f32le sample",
        ));
    }
    for (value, bytes) in input.iter_mut().zip(samples) {
        let sample = f32::from_le_bytes(*bytes);
        if !sample.is_finite() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "nonfinite audio sample",
            ));
        }
        *value = sample.clamp(-1.0, 1.0);
    }
    Ok(samples.len())
}

fn write_floats(output: &mut impl Write, bytes: &mut [u8], samples: &[f32]) -> io::Result<()> {
    for (byte, sample) in bytes.as_chunks_mut::<4>().0.iter_mut().zip(samples) {
        *byte = sample.to_le_bytes();
    }
    output.write_all(&bytes[..4 * samples.len()])?;
    output.flush()
}

fn stream(
    mut input: impl Read,
    mut output: impl Write,
    mut follower: Follower,
) -> Result<(), Box<dyn Error>> {
    let mut bytes = [0; 4 * HOP];
    let mut read = [0.0; HOP];
    let mut rendered = [0.0; HOP];
    loop {
        let count = read_block(&mut input, &mut bytes, &mut read)?;
        if count == 0 {
            return Ok(());
        }
        follower.process(&read[..count], &mut rendered[..count])?;
        write_floats(&mut output, &mut bytes, &rendered[..count])?;
    }
}

fn main() -> Result<(), Box<dyn Error>> {
    let Some(options) = Options::parse(std::env::args_os().skip(1))? else {
        println!("{HELP}");
        return Ok(());
    };
    let input = io::stdin().lock();
    let output = io::stdout().lock();
    match options.action {
        Action::Reflex { mut motor, count } => {
            let mut out = io::BufWriter::new(output);
            for _ in 0..count {
                out.write_all(&motor.advance().to_le_bytes())?;
            }
            Ok(out.flush()?)
        }
        Action::Geometry {
            corrections,
            timing,
            frication,
            aspirated_vowels,
            quiet_notes,
            semitones,
            capture,
        } => {
            let voice = renderer::PreparedVoice::new(options.profile)?;
            let voice = if aspirated_vowels {
                voice.with_aspirated_vowels()?
            } else {
                voice
            };
            let voice = if quiet_notes {
                voice.with_quiet_notes()
            } else {
                voice
            };
            let stream = if frication {
                voice.stream_with_frication(corrections, timing)?
            } else {
                voice.stream_with_timing(corrections, timing)?
            };
            wire::follow(input, output, stream, semitones, capture)
        }
        Action::Listen {
            model,
            semitones,
            capture,
        } => {
            let mut bytes = Vec::new();
            std::fs::File::open(model)?
                .take(renderer::MovementModel::MAX_BYTES as u64 + 1)
                .read_to_end(&mut bytes)?;
            let voice = renderer::MovementModel::decode(&bytes)?;
            let stream = voice.stream(options.profile.unwrap_or(PhysicalProfile::Heart))?;
            wire::follow(input, output, stream, semitones, capture)
        }
        Action::Live(settings) => {
            let model = Model::new(&settings.model)?;
            let follower =
                Follower::new(model, settings.semitones, options.profile, settings.scale)?;
            stream(input, output, follower)
        }
        Action::Capture(settings) => {
            let model = Model::new(&settings.model)?;
            let predictor = Predictor::new(model, settings.semitones, settings.scale);
            wire::capture(input, output, predictor)?;
            Ok(())
        }
        Action::TractSlopes { count, with_gain } => {
            slopes::run(input, output, count, options.profile, with_gain)?;
            Ok(())
        }
        Action::Replay {
            batch_frames,
            medial,
        } => wire::replay(input, output, options.profile, batch_frames, medial),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(words: &[&str]) -> Result<Option<Options>, String> {
        Options::parse(words.iter().map(OsString::from))
    }

    #[test]
    fn reflex_runs_without_an_audio_input_or_profile() {
        let args = ["--reflex", "5.4", "0.18", "722", "400"];
        let Action::Reflex { mut motor, count } = parse(&args).unwrap().unwrap().action else {
            panic!("expected a vibrato response");
        };
        assert_eq!(count, 400);
        let mut same =
            renderer::ReflexVibrato::new(5.4, 0.18, NonZeroU32::new(722).unwrap()).unwrap();
        for _ in 0..count {
            assert_eq!(motor.advance(), same.advance());
        }
        for bad in [
            &args[..4],
            &["--reflex", "3", "0", "1", "1"],
            &["--reflex", "NaN", "0", "1", "1"],
            &["--reflex", "6", "-0.1", "1", "1"],
            &["--reflex", "6", "0", "0", "1"],
            &["--reflex", "6", "0", "1", "0"],
            &["--reflex", "6", "0", "1", "4201"],
            &["--reflex", "6", "0", "1", "4200", "--replay"],
            &["--capture", "--reflex", "6", "0", "1", "1"],
        ] {
            assert!(parse(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn settings_are_independent_and_validated() {
        let options = parse(&[
            "--semitones",
            "-7",
            "--model",
            "voice.bin",
            "--analysis-scale",
            ".914",
            "--profile",
            "am_michael",
        ])
        .unwrap()
        .unwrap();
        let Action::Live(settings) = options.action else {
            panic!("expected live settings");
        };
        assert_eq!(settings.model, PathBuf::from("voice.bin"));
        assert_eq!(options.profile, Some(PhysicalProfile::Michael));
        assert_eq!(settings.semitones, -7.0);
        assert_eq!(settings.scale, 0.914);
        assert!(parse(&["--help"]).unwrap().is_none());
        for bad in [
            vec![],
            vec!["--model"],
            vec!["--model", "x", "--semitones", "NaN"],
            vec!["--model", "x", "--analysis-scale", "inf"],
            vec!["--model", "x", "--analysis-scale", "0.0"],
            vec!["--model", "x", "--profile", "invalid"],
            vec!["--model", "x", "--model", "y"],
        ] {
            assert!(parse(&bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn listener_is_an_independent_aligned_stream() {
        let options = parse(&["--capture", "--listen", "listen.model", "--semitones", "-3"])
            .unwrap()
            .unwrap();
        assert_eq!(options.profile, Some(PhysicalProfile::Heart));
        assert!(matches!(
            options.action,
            Action::Listen {
                semitones: -3.0,
                capture: true,
                ..
            }
        ));
        for invalid in [
            &["--geometry", "0"][..],
            &["--model", "x"],
            &["--replay"],
            &["--profile", "af_nicole"],
            &["--timing", "standard"],
            &["--listen", "y"],
            &["--analysis-scale", "0.95"],
            &["--tract-slopes", "3"],
            &["--quiet-notes"],
        ] {
            let args = [&["--listen", "x"][..], invalid].concat();
            assert!(parse(&args).is_err(), "{args:?}");
        }
    }

    #[test]
    fn geometry_prepares_its_own_instrument() {
        let options = parse(&[
            "--geometry",
            "3",
            "--profile",
            "af_heart",
            "--capture",
            "--semitones",
            "-4",
        ])
        .unwrap()
        .unwrap();
        assert_eq!(options.profile, Some(PhysicalProfile::Heart));
        assert!(matches!(
            options.action,
            Action::Geometry {
                corrections: 3,
                timing: renderer::Timing::Standard,
                frication: false,
                aspirated_vowels: false,
                quiet_notes: false,
                semitones: -4.0,
                capture: true
            }
        ));
        let quick = parse(&["--timing", "responsive", "--frication", "--geometry", "2"])
            .unwrap()
            .unwrap();
        assert!(matches!(
            quick.action,
            Action::Geometry {
                corrections: 2,
                timing: renderer::Timing::Responsive,
                frication: true,
                capture: false,
                ..
            }
        ));
        for args in [
            vec!["--geometry", "1", "--timing", "fast"],
            vec!["--frication"],
            vec!["--model", "model.bin", "--frication"],
            vec!["--replay", "--frication"],
            vec!["--geometry", "2", "--frication", "--frication"],
            vec![
                "--timing",
                "standard",
                "--geometry",
                "1",
                "--timing",
                "responsive",
            ],
            vec!["--model", "model.bin", "--timing", "responsive"],
            vec!["--replay", "--timing", "standard"],
            vec!["--geometry"],
            vec!["--geometry", "-1"],
            vec!["--geometry", "4"],
            vec!["--geometry", "2", "--model", "model.bin"],
            vec!["--geometry", "1", "--analysis-scale", "1"],
            vec!["--geometry", "0", "--replay"],
            vec!["--geometry", "1", "--batch-frames", "1"],
            vec!["--geometry", "1", "--geometry", "2"],
        ] {
            assert!(parse(&args).is_err(), "{args:?}");
        }
    }

    #[test]
    fn aspirated_vowels_are_an_independent_geometry_option() {
        for frication in [false, true] {
            let mut args = vec!["--aspirated-vowels", "--geometry", "0", "--capture"];
            if frication {
                args.push("--frication");
            }
            let options = parse(&args).unwrap().unwrap();
            assert!(matches!(
                options.action,
                Action::Geometry {
                    corrections: 0,
                    capture: true,
                    aspirated_vowels: true,
                    frication: enabled,
                    ..
                } if enabled == frication
            ));
        }
        for args in [
            vec!["--aspirated-vowels"],
            vec!["--model", "model.bin", "--aspirated-vowels"],
            vec!["--replay", "--aspirated-vowels"],
            vec!["--tract-slopes", "2", "--aspirated-vowels"],
            vec![
                "--geometry",
                "2",
                "--aspirated-vowels",
                "--aspirated-vowels",
            ],
        ] {
            assert!(parse(&args).is_err(), "{args:?}");
        }
    }

    #[test]
    fn quiet_notes_are_an_independent_geometry_option() {
        for (timing, name) in [
            (renderer::Timing::Standard, "standard"),
            (renderer::Timing::Responsive, "responsive"),
        ] {
            let options = parse(&[
                "--quiet-notes",
                "--geometry",
                "2",
                "--timing",
                name,
                "--aspirated-vowels",
                "--frication",
                "--capture",
            ])
            .unwrap()
            .unwrap();
            assert!(matches!(
                options.action,
                Action::Geometry {
                    corrections: 2,
                    timing: selected,
                    frication: true,
                    aspirated_vowels: true,
                    quiet_notes: true,
                    capture: true,
                    ..
                } if selected == timing
            ));
        }
        for args in [
            vec!["--quiet-notes"],
            vec!["--model", "model.bin", "--quiet-notes"],
            vec!["--capture", "--model", "model.bin", "--quiet-notes"],
            vec!["--replay", "--quiet-notes"],
            vec!["--tract-slopes", "2", "--quiet-notes"],
            vec!["--reflex", "4", "0", "1", "20", "--quiet-notes"],
            vec!["--geometry", "2", "--quiet-notes", "--quiet-notes"],
            vec!["--geometry", "2", "--replay", "--quiet-notes"],
        ] {
            assert!(parse(&args).is_err(), "{args:?}");
        }
    }

    #[test]
    fn capture_and_replay_options_are_checked() {
        let options = parse(&["--capture", "--model", "x"]).unwrap().unwrap();
        assert!(matches!(options.action, Action::Capture(_)));
        let options = parse(&["--replay", "--profile", "af_heart", "--batch-frames", "19"])
            .unwrap()
            .unwrap();
        assert_eq!(options.profile, Some(PhysicalProfile::Heart));
        assert!(
            matches!(options.action, Action::Replay { batch_frames: Some(count), medial: false } if count.get() == 19)
        );

        let options = parse(&["--medial", "--replay"]).unwrap().unwrap();
        assert!(matches!(
            options.action,
            Action::Replay {
                batch_frames: None,
                medial: true
            },
        ));

        for bad in [
            vec!["--capture"],
            vec!["--capture", "--model", "x", "--profile", "af_heart"],
            vec!["--capture", "--model", "x", "--replay"],
            vec!["--capture", "--model", "x", "--batch-frames", "1"],
            vec!["--replay", "--replay"],
            vec!["--medial"],
            vec!["--capture", "--model", "x", "--medial"],
            vec!["--model", "x", "--medial"],
            vec!["--geometry", "0", "--medial"],
            vec!["--replay", "--medial", "--medial"],
            vec!["--replay", "--model", "x"],
            vec!["--replay", "--semitones", "0"],
            vec!["--replay", "--analysis-scale", "1"],
            vec!["--replay", "--batch-frames", "0"],
            vec!["--replay", "--batch-frames", "3.5"],
            vec!["--replay", "--batch-frames", "3", "--batch-frames", "4"],
            vec!["--model", "x", "--batch-frames", "4"],
        ] {
            assert!(parse(&bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn tract_slopes_accepts_a_bounded_count_profile_and_optional_gain() {
        for (count, name) in [(1, "1"), (64, "64")] {
            let options = parse(&["--profile", "am_michael", "--tract-slopes", name])
                .unwrap()
                .unwrap();
            assert!(
                matches!(options.action, Action::TractSlopes {count:n, with_gain:false} if n == count)
            );
            assert_eq!(options.profile, Some(PhysicalProfile::Michael));
        }
        for invalid in ["0", "-1", "65", "1.2", "NaN", "--profile"] {
            assert!(parse(&["--tract-slopes", invalid]).is_err());
        }
        assert!(parse(&["--tract-slopes"]).is_err());
        let settings = parse(&["--with-gain", "--tract-slopes", "64"])
            .unwrap()
            .unwrap();
        assert!(matches!(
            settings.action,
            Action::TractSlopes {
                count: 64,
                with_gain: true
            }
        ));
        assert!(parse(&["--with-gain", "--replay"]).is_err());
        assert!(parse(&["--geometry", "1", "--with-gain"]).is_err());
        for extra in [
            &["--capture"][..],
            &["--replay"],
            &["--medial"],
            &["--frication"],
            &["--model", "voice.bin"],
            &["--geometry", "1"],
            &["--timing", "responsive"],
            &["--batch-frames", "2"],
            &["--semitones", "0"],
            &["--analysis-scale", "1.0"],
            &["--tract-slopes", "3"],
            &["--with-gain", "--with-gain"],
            &["--profile", "unknown"],
        ] {
            let mut command = vec!["--tract-slopes", "2"];
            command.extend_from_slice(extra);
            assert!(parse(&command).is_err(), "{command:?}");
        }
    }

    #[test]
    fn f32le_framing_rejects_bad_input_and_keeps_complete_tail_samples() {
        let mut bytes = [0; 4 * HOP];
        let mut input = [0.0; HOP];
        let valid = [0.125_f32, -0.5, 2.0].map(f32::to_le_bytes).concat();
        assert_eq!(
            read_block(&mut valid.as_slice(), &mut bytes, &mut input).unwrap(),
            3
        );
        assert_eq!(&input[..3], &[0.125, -0.5, 1.0]);
        assert!(read_block(&mut &valid[..11], &mut bytes, &mut input).is_err());
        assert!(read_block(
            &mut f32::INFINITY.to_le_bytes().as_slice(),
            &mut bytes,
            &mut input
        )
        .is_err());
        assert!(read_block(
            &mut f32::NAN.to_le_bytes().as_slice(),
            &mut bytes,
            &mut input
        )
        .is_err());
    }

    #[test]
    fn output_has_the_input_length_and_is_causal_across_callback_sizes() {
        let make_follower = || {
            let model = Model::read(model::fixture_bytes().as_slice()).unwrap();
            Follower::new(model, 3.0, None, 1.0).unwrap()
        };
        let input = (0..3893)
            .map(|i| 0.12 * (std::f32::consts::TAU * 172.0 * i as f32 / 24000.0).sin())
            .collect::<Vec<_>>();
        let run = |source: &[f32], block: usize| {
            let mut follower = make_follower();
            let mut out = vec![0.0; source.len()];
            for (input, output) in source.chunks(block).zip(out.chunks_mut(block)) {
                follower.process(input, output).unwrap();
            }
            out
        };
        let output = run(&input, 89);
        assert_eq!(output, run(&input, 233));
        assert!(output[..HOP * observer::LOOKBACK].iter().all(|&x| x == 0.0));
        assert!(output.iter().any(|sample| sample.abs() > 0.001));

        let mut different = input.clone();
        different[1729..].fill(0.0);
        assert_eq!(output[..1729], run(&different, 47)[..1729]);
        let reflected = input.iter().map(|value| -value).collect::<Vec<_>>();
        assert_eq!(output, run(&reflected, 101));

        let input = input
            .iter()
            .flat_map(|value| value.to_le_bytes())
            .collect::<Vec<_>>();
        let mut written = Vec::new();
        stream(input.as_slice(), &mut written, make_follower()).unwrap();
        assert_eq!(
            written,
            output
                .iter()
                .flat_map(|value| value.to_le_bytes())
                .collect::<Vec<_>>()
        );
    }
}

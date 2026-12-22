//! Drive the pressure-based voice from a stream of microphone samples.
//!
//! The live path uses the PHYS49A observer in examples/voice/imitation and
//! streams mono 24 kHz little-endian f32. Capture writes the inferred
//! movements. Replay needs only these movements and the physical renderer.
//! The acoustic lookback delays the
//! control stream by 25 ms, before audio-device and synthesis response time.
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
#[path = "voice_mirror/renderer.rs"]
mod renderer;
#[path = "voice_mirror/wire.rs"]
mod wire;

use std::{
    error::Error,
    ffi::OsString,
    io::{self, Read, Write},
    num::NonZeroUsize,
    path::PathBuf,
};

use lovelace_vocal::synthesis::PhysicalProfile;

use follower::{Follower, Predictor};
use model::Model;
use observer::HOP;

const HELP: &str = "\
Usage:
  voice_mirror --model PATH [--profile NAME] [--semitones N] [--analysis-scale FACTOR]
  voice_mirror --capture --model PATH [--semitones N] [--analysis-scale FACTOR]
  voice_mirror --replay [--profile NAME] [--batch-frames COUNT]

Live mode reads and writes mono 24 kHz f32le.
Use a PHYS49A model such as examples/voice/imitation/two-voices.model.
The live control delay is 25 ms. Append silence to preserve the delayed tail.

  --capture              Write 39-float f32le actuator rows, one per complete
                         120-sample hop from the fifth hop. Supply whole hops.
  --replay               Read the actuator rows and write 120 samples per row.
                         The silent startup advances internally without output.
  --batch-frames COUNT   Reset replay for each take of COUNT rows.
  --profile NAME         Live or replay voice anatomy, such as af_heart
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
    Live(Analysis),
    Capture(Analysis),
    Replay { batch_frames: Option<NonZeroUsize> },
}

struct Options {
    profile: Option<PhysicalProfile>,
    action: Action,
}

impl Options {
    fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Option<Self>, String> {
        let mut args = args.into_iter();
        let (mut model, mut profile, mut semitones, mut analysis_scale) = (None, None, None, None);
        let (mut mode, mut batch_frames) = (None, None);
        while let Some(flag) = args.next() {
            let flag = flag.to_str().ok_or("expected an option name")?;
            if matches!(flag, "-h" | "--help") {
                return Ok(None);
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
                "--model" | "--profile" | "--semitones" | "--analysis-scale" | "--batch-frames"
            ) {
                return Err(format!("unknown option {flag}"));
            }
            let value = args
                .next()
                .ok_or_else(|| format!("expected a value after {flag}"))?;
            let previous = match flag {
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
        let mode = mode.unwrap_or(Mode::Live);
        let action = if mode == Mode::Replay {
            if model.is_some() || semitones.is_some() || analysis_scale.is_some() {
                return Err(
                    "--replay uses recorded controls without model, pitch, or scale options".into(),
                );
            }
            Action::Replay { batch_frames }
        } else {
            if batch_frames.is_some() {
                return Err("--batch-frames requires --replay".into());
            }
            let settings = Analysis {
                model: model.ok_or("supply the control model with --model PATH")?,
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
        Action::Replay { batch_frames } => {
            wire::replay(input, output, options.profile, batch_frames)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(words: &[&str]) -> Result<Option<Options>, String> {
        Options::parse(words.iter().map(OsString::from))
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
    fn capture_and_replay_options_are_checked() {
        let options = parse(&["--capture", "--model", "x"]).unwrap().unwrap();
        assert!(matches!(options.action, Action::Capture(_)));
        let options = parse(&["--replay", "--profile", "af_heart", "--batch-frames", "19"])
            .unwrap()
            .unwrap();
        assert_eq!(options.profile, Some(PhysicalProfile::Heart));
        assert!(
            matches!(options.action, Action::Replay { batch_frames: Some(count) } if count.get() == 19)
        );

        for bad in [
            vec!["--capture"],
            vec!["--capture", "--model", "x", "--profile", "af_heart"],
            vec!["--capture", "--model", "x", "--replay"],
            vec!["--capture", "--model", "x", "--batch-frames", "1"],
            vec!["--replay", "--replay"],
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

//! Drive the pressure-based voice from a stream of microphone samples.
//!
//! Use the PHYS49A observer in examples/voice/imitation. Input and output
//! are mono 24 kHz little-endian f32. The acoustic lookback delays the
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

use std::{
    error::Error,
    ffi::OsString,
    io::{self, Read, Write},
    path::PathBuf,
};

use lovelace_vocal::synthesis::PhysicalProfile;

use follower::Follower;
use model::Model;
use observer::HOP;

const HELP: &str = "\
Usage: voice_mirror --model PATH [--profile NAME] [--semitones N] [--analysis-scale FACTOR]

Read mono 24 kHz f32le from stdin and write mono 24 kHz f32le to stdout.
Use a PHYS49A model such as examples/voice/imitation/two-voices.model.
There is a 25 ms control delay.
Append silence to the input if you want to capture the delayed tail.

  --profile NAME         Optional output voice anatomy, such as af_heart
  --semitones N          Pitch interval from -24 to +24, default 0
  --analysis-scale N     Input formant scale from 0.65 to 1.45, default 1
  -h, --help             Show this message";

struct Options {
    model: PathBuf,
    profile: Option<PhysicalProfile>,
    semitones: f32,
    analysis_scale: f32,
}

impl Options {
    fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Option<Self>, String> {
        let mut args = args.into_iter();
        let (mut model, mut profile, mut semitones, mut analysis_scale) = (None, None, None, None);
        while let Some(flag) = args.next() {
            let flag = flag.to_str().ok_or("expected an option name")?;
            if matches!(flag, "-h" | "--help") {
                return Ok(None);
            }
            if !matches!(
                flag,
                "--model" | "--profile" | "--semitones" | "--analysis-scale"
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
                _ => analysis_scale
                    .replace(number(&value, flag, 0.65, 1.45)?)
                    .is_some(),
            };
            if previous {
                return Err(format!("{flag} can be supplied only once"));
            }
        }
        Ok(Some(Self {
            model: model.ok_or("supply the control model with --model PATH")?,
            profile,
            semitones: semitones.unwrap_or(0.0),
            analysis_scale: analysis_scale.unwrap_or(1.0),
        }))
    }
}

fn number(value: &OsString, name: &str, low: f32, high: f32) -> Result<f32, String> {
    value
        .to_str()
        .and_then(|value| value.parse().ok())
        .filter(|number| (low..=high).contains(number))
        .ok_or_else(|| format!("{name} must be a finite value from {low} to {high}"))
}

fn read_block(
    reader: &mut impl Read,
    bytes: &mut [u8; 4 * HOP],
    input: &mut [f32; HOP],
) -> io::Result<usize> {
    let mut filled = 0;
    while filled < bytes.len() {
        match reader.read(&mut bytes[filled..]) {
            Ok(0) => break,
            Ok(count) => filled += count,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        }
    }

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
        for (byte, sample) in bytes
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(&rendered[..count])
        {
            *byte = sample.to_le_bytes();
        }
        output.write_all(&bytes[..4 * count])?;
        output.flush()?;
    }
}

fn main() -> Result<(), Box<dyn Error>> {
    let Some(options) = Options::parse(std::env::args_os().skip(1))? else {
        println!("{HELP}");
        return Ok(());
    };
    let model = Model::new(&options.model)?;
    let follower = Follower::new(
        model,
        options.semitones,
        options.profile,
        options.analysis_scale,
    )?;
    stream(io::stdin().lock(), io::stdout().lock(), follower)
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
        assert_eq!(options.model, PathBuf::from("voice.bin"));
        assert_eq!(options.profile, Some(PhysicalProfile::Michael));
        assert_eq!(options.semitones, -7.0);
        assert_eq!(options.analysis_scale, 0.914);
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

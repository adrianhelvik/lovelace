//! Export the passive response of the pressure-driven singer's tract.
//!
//! Supply the 22 oral areas, from the glottis toward the lips, as whitespace-
//! separated mm² on stdin. Stdout contains interleaved lip, nose and wall
//! radiation at 48 kHz, little-endian f32, before voice mixing.

use std::error::Error;
use std::io::{self, BufWriter, Read, Write};
use std::process::ExitCode;

use lovelace_vocal::synthesis::{
    physical_tract_impulse, PhysicalProfile, PhysicalTractRadiation, Voice,
    PHYSICAL_TRACT_SAMPLE_RATE, PHYSICAL_WAVEGUIDE_SECTIONS,
};

const USAGE: &str = "Usage: voice_tract_impulse [SCALE [VELUM_MM2 [SAMPLES]]]
Read 22 whitespace-separated oral areas in mm² from stdin, glottis to lips.
Write interleaved lips, nose and wall radiation in 48 kHz f32le to stdout.
SCALE may also name a profile (af_heart, af_bella, am_michael or af_nicole).
Defaults are 1.0 (unwarped), 0 mm² (closed velum), and 4096 samples.";

fn tract_scale(value: &str) -> Result<f32, String> {
    if let Ok(scale) = value.parse::<f32>() {
        return Ok(scale);
    }
    let profile = value.parse::<PhysicalProfile>()?;
    Ok(Voice {
        profile: Some(profile),
        ..Voice::default()
    }
    .tract_scale())
}

fn run() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args().skip(1);
    let first = args.next();
    if matches!(first.as_deref(), Some("-h" | "--help")) {
        println!("{USAGE}");
        return Ok(());
    }
    let scale = tract_scale(first.as_deref().unwrap_or("1"))?;
    let velum = args.next().as_deref().unwrap_or("0").parse()?;
    let samples = args.next().as_deref().unwrap_or("4096").parse()?;
    if args.next().is_some() || !(1..=PHYSICAL_TRACT_SAMPLE_RATE as usize).contains(&samples) {
        return Err("supply at most three arguments and 1–48000 samples".into());
    }

    let mut input = String::new();
    io::stdin().take(4097).read_to_string(&mut input)?;
    if input.len() > 4096 {
        return Err("oral areas must fit in 4096 bytes".into());
    }
    let areas = input
        .split_whitespace()
        .map(str::parse)
        .collect::<Result<Vec<f32>, _>>()?;
    let areas = <[f32; PHYSICAL_WAVEGUIDE_SECTIONS]>::try_from(areas)
        .map_err(|_| "expected exactly 22 oral areas")?;
    let mut response = vec![PhysicalTractRadiation::default(); samples];
    physical_tract_impulse(&areas, velum, scale, &mut response)?;

    let mut output = BufWriter::new(io::stdout().lock());
    for sample in response {
        for value in [sample.lips, sample.nose, sample.walls] {
            output.write_all(&value.to_le_bytes())?;
        }
    }
    output.flush()?;
    Ok(())
}

#[test]
fn accepts_scaling_or_anatomy() {
    assert_eq!(tract_scale("1.15").unwrap(), 1.15);
    assert!(tract_scale("af_heart").unwrap() > 1.);
    assert!(tract_scale("am_michael").unwrap() < 1.);
    assert!(tract_scale("unknown").is_err());
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}\n{USAGE}");
            ExitCode::FAILURE
        }
    }
}

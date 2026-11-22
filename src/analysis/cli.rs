//! What the engine's and the DAW's `analyze` commands share: the options
//! they both take, reading a WAV file, and printing the report.

use std::path::{Path, PathBuf};

use super::{profiles, Options, Profile, Report};

/// The options both `analyze` commands take.
#[derive(Clone, Debug)]
pub struct CommonArgs {
    pub json: bool,
    pub stems: bool,
    pub profile: Profile,
    pub reference: Option<PathBuf>,
    pub low_end_crossover_hz: f64,
    /// Arguments this parser does not know, in order, for the caller.
    pub rest: Vec<String>,
}

/// The help text for the shared options.
pub const COMMON_HELP: &str = "  --stems                 Also analyse each track on its own
  --reference <file.wav>  Compare with a reference track at the same loudness
  --profile <name>        streaming (default), club or mix
  --low-end-crossover <hz>  Measure the low end's width below this (default 120)
  --json                  Print the full report as JSON";

/// Reads the shared options from `args` and keeps the rest.
pub fn parse_common(args: &[String]) -> Result<CommonArgs, String> {
    let mut out = CommonArgs {
        json: false,
        stems: false,
        profile: profiles::by_id("streaming").expect("streaming profile"),
        reference: None,
        low_end_crossover_hz: super::DEFAULT_LOW_END_CROSSOVER_HZ,
        rest: Vec::new(),
    };
    let mut i = 0;
    let value = |i: usize, flag: &str| args.get(i + 1).cloned().ok_or_else(|| format!("{flag} needs a value."));
    while i < args.len() {
        match args[i].as_str() {
            "--json" => out.json = true,
            "--stems" => out.stems = true,
            "--reference" => {
                out.reference = Some(PathBuf::from(value(i, "--reference")?));
                i += 1;
            }
            "--profile" => {
                let id = value(i, "--profile")?;
                out.profile = profiles::by_id(&id).ok_or_else(|| {
                    let ids: Vec<String> = profiles::all().into_iter().map(|p| p.id).collect();
                    format!("There is no profile `{id}`. Use one of: {}.", ids.join(", "))
                })?;
                i += 1;
            }
            "--low-end-crossover" => {
                let raw = value(i, "--low-end-crossover")?;
                out.low_end_crossover_hz = raw
                    .trim_end_matches("hz")
                    .trim_end_matches("Hz")
                    .parse::<f64>()
                    .ok()
                    .filter(|v| *v > 20.0 && *v < 1000.0)
                    .ok_or_else(|| format!("--low-end-crossover needs a frequency from 20 to 1000 Hz, not `{raw}`."))?;
                i += 1;
            }
            _ => out.rest.push(args[i].clone()),
        }
        i += 1;
    }
    Ok(out)
}

impl CommonArgs {
    /// Analysis options from these arguments, with no grid or sections yet.
    pub fn options(&self) -> Options {
        Options { profile: self.profile.clone(), low_end_crossover_hz: self.low_end_crossover_hz, ..Options::default() }
    }
}

/// Interleaved samples, channel count and sample rate of a WAV file, at its
/// own sample rate.
pub fn read_wav(path: &Path) -> Result<(Vec<f32>, usize, u32), String> {
    let data = crate::audio::sample::SampleData::load_wav(path).map_err(|e| format!("Could not read {}: {e}", path.display()))?;
    Ok((data.buffer, data.channels.max(1) as usize, data.sample_rate))
}

/// Prints the report: JSON when asked, the short text otherwise.
pub fn print(report: &Report, title: &str, json: bool) {
    if json {
        println!("{}", serde_json::to_string_pretty(report).expect("the report serialises"));
    } else {
        print!("{}", super::text::render(report, title));
    }
}

const ANALYZE_USAGE: &str = "Usage: lovelace analyze <song.lace | file.wav> [options]

Measures a song the way the mixing and mastering books describe: loudness,
peaks, tone, stereo, the song over time, and checks with the range of advice
the sources give. A .lace file is rendered first. A WAV file is read at its
own sample rate.

Options:";

/// `lovelace analyze <song.lace | file.wav> [options]`: renders or reads the
/// song, analyses it and prints the report. Returns the process exit code.
pub fn run(args: &[String]) -> i32 {
    use super::{self as analysis, Audio, Input, TimeGrid};
    use crate::{RenderConfig, DEFAULT_RNG_SEED};
    use std::fs;
    if args.iter().any(|a| a == "--help" || a == "-h") || args.is_empty() {
        eprintln!("{ANALYZE_USAGE}\n{}", COMMON_HELP);
        return if args.is_empty() { 1 } else { 0 };
    }
    let common = match parse_common(args) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("{e}");
            return 1;
        }
    };
    let [input] = common.rest.as_slice() else {
        eprintln!("lovelace analyze needs one song file, a .lace or a .wav. It received: {:?}", common.rest);
        return 1;
    };
    if common.stems {
        eprintln!("The engine cannot render stems honestly, because it has no mixer: a stem rendered alone would lose the duck its trigger drives. Use `lovelace-daw analyze <project> --stems` for stems. Analysing the mix only.");
    }
    let path = Path::new(input);
    let is_wav = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("wav"));
    let (samples, channels, rate, grid, gain_reduction) = if is_wav {
        match read_wav(path) {
            Ok((s, c, r)) => (s, c, r, TimeGrid::default(), Vec::new()),
            Err(e) => {
                eprintln!("{e}");
                return 1;
            }
        }
    } else {
        let config = RenderConfig { sample_rate: 44_100.0, duration_seconds: 1.0, channels: 2, rng_seed: Some(DEFAULT_RNG_SEED) };
        let source = match fs::read_to_string(path) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("Could not read {input}: {e}");
                return 1;
            }
        };
        let base = path.parent().map(Path::to_path_buf).unwrap_or_default();
        let (samples, meters) = match crate::render_with_gain_reduction(&source, base.clone(), &config) {
            Ok(r) => r,
            Err(e) => {
                eprintln!("Could not render {input}: {e}");
                return 1;
            }
        };
        // The tempo and meter the program set, for one value per bar.
        let grid = crate::prepare_audio_engine_with_base(&source, base, &config)
            .map(|engine| {
                let duration = samples.len() as f64 / 2.0 / 44_100.0;
                TimeGrid::constant_tempo(engine.tempo, engine.time_sig.0.max(1) as f64, duration)
            })
            .unwrap_or_default();
        (samples, 2, 44_100, grid, super::gain::from_meters(&meters, super::gain::lace_owner))
    };
    let reference = match &common.reference {
        Some(p) => match read_wav(p) {
            Ok(r) => Some(r),
            Err(e) => {
                eprintln!("{e}");
                return 1;
            }
        },
        None => None,
    };
    let mut input_set = Input::mix(Audio::new(&samples, channels, rate));
    input_set.reference = reference.as_ref().map(|(s, c, r)| Audio::new(s, *c, *r));
    input_set.gain_reduction = gain_reduction;
    let options = analysis::Options { grid, ..common.options() };
    let report = analysis::analyze(&input_set, &options);
    print(&report, input, common.json);
    0
}


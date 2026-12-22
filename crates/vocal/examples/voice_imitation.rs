//! Capture the timing of a reference voice or drive the physical voice with a
//! sequence of controls. Each score row contains 1–4 tab-separated fields:
//!
//! 1. IPA text, or `_` for a rest.
//! 2. Optional duration in seconds. Comma-separated durations specify one
//!    length per note. A rest requires one duration.
//! 3. Optional comma-separated MIDI pitches. Use a blank field to omit pitch.
//! 4. Optional sung amount from 0 to 1.
//!
//! Blank lines and lines starting with `#` are ignored. There is no header.
//!
//!     voice_imitation capture af_heart examples/voice/imitation/rain.tsv rain
//!     voice_imitation render examples/voice/imitation/rain.tsv rain/timing.txt < frames.tsv > physical.f32le
//!     voice_imitation plan af_heart examples/voice/imitation/rain.tsv [timing.txt]
//!     voice_imitation play af_heart examples/voice/imitation/rain.tsv timing.txt < frames.tsv > physical.f32le
//!
//! Capture writes one duration in samples per internal gesture to
//! `timing.txt` and 24 kHz mono little-endian f32 samples to
//! `reference.f32le`. The optional pitch cue `melody.f32le` has one f32le Hz
//! value per control target, with zeros outside sung passages.
//! Render uses the physical voice independently of the
//! pack. It reads 24 tab-separated values per motion frame on stdin and
//! writes samples in the same format to stdout. An optional nonzero 32-bit
//! noise seed follows the timing path. Use `--motor-noise N` to scale automatic
//! motor fluctuations from 0 to 1 (default 1). The field order is pitch in
//! Hz, gain in dB, pressure ratio, adduction, tension, weight, leakage ratio,
//! aspiration, 12 oral area ratios from glottis to lips, velum area offset
//! in mm², voice and jet levels in dB, and posterior spread offset. Older rows
//! without the spread column default to zero offset. Provide one frame every
//! 120 samples, starting at zero, through the endpoint rounded up to a frame.
//! Plan and play need no voice pack. Plan prints a versioned header followed
//! by the phone table and one pitch/sung pair per frame. Play accepts zero
//! pitch to follow the score. Both commands accept generic or a named
//! physical profile.

use std::error::Error;
use std::ffi::OsStr;
use std::fs::{self, File};
use std::io::{self, BufWriter, Read, Write};
use std::num::NonZeroU32;
use std::path::Path;

use lovelace_vocal::synthesis::{
    articulation_guide, physical_score_guide, render, render_guided_motion_with_options,
    render_motion_with_options, Length, MotionRenderOptions, PhysicalFrame, Score, Segment,
    Syllable, Voice, PHYSICAL_STEP, SAMPLE_RATE,
};
use lovelace_vocal::Curve;

type Result<T> = std::result::Result<T, Box<dyn Error>>;

const MAX_TEXT_BYTES: usize = 64 * 1024;
const MAX_MOTION_BYTES: usize = 2 * 1024 * 1024;
const MAX_SECONDS: f64 = 20.0;
const MAX_SAMPLES: usize = SAMPLE_RATE as usize * MAX_SECONDS as usize;
const MOTION_COLUMNS: usize = 24;
const USAGE: &str = "usage: voice_imitation capture MODEL SCORE.tsv NEW_DIR
       voice_imitation render SCORE.tsv timing.txt [SEED] [--motor-noise N]
       voice_imitation plan PROFILE SCORE.tsv [TIMING.txt]
       voice_imitation play PROFILE SCORE.tsv TIMING.txt [SEED] [--motor-noise N]";

fn read_text(input: impl Read, max_bytes: usize, name: &str) -> Result<String> {
    let mut bytes = Vec::new();
    input.take(max_bytes as u64 + 1).read_to_end(&mut bytes)?;
    if bytes.len() > max_bytes {
        return Err(format!("{name} exceeds {max_bytes} bytes").into());
    }
    String::from_utf8(bytes).map_err(|err| format!("{name} is not UTF-8: {err}").into())
}

fn number<T: std::str::FromStr>(value: &str, name: &str) -> Result<T> {
    value
        .trim()
        .parse()
        .map_err(|_| format!("invalid {name} {value:?}").into())
}

fn seconds(value: &str) -> Result<f64> {
    let time = number::<f64>(value, "duration")?;
    if !(0.0 < time && time <= MAX_SECONDS) {
        return Err(format!("duration must be positive and at most {MAX_SECONDS} seconds").into());
    }
    Ok(time)
}

fn segment(line: &str) -> Result<(Segment, f64)> {
    let mut fields = line.split('\t').map(str::trim);
    let ipa = fields.next().unwrap_or_default();
    let duration = fields.next().unwrap_or_default();
    let midi = fields.next().unwrap_or_default();
    let sung = fields.next().unwrap_or_default();
    if ipa.is_empty() || fields.next().is_some() {
        return Err("expected IPA and up to three additional tab-separated fields".into());
    }
    if ipa == "_" {
        if !midi.is_empty() || !sung.is_empty() {
            return Err("a rest takes only a duration".into());
        }
        let time = seconds(duration)?;
        return Ok((Segment::Rest(time), time));
    }

    let (length, written_seconds) = if duration.is_empty() {
        (None, 0.0)
    } else if duration.contains(',') {
        let lengths = duration
            .split(',')
            .map(seconds)
            .collect::<Result<Vec<_>>>()?;
        let total = lengths.iter().sum();
        (Some(Length::Notes(lengths)), total)
    } else {
        let time = seconds(duration)?;
        (Some(Length::Total(time)), time)
    };

    let pitch = if midi.is_empty() {
        Vec::new()
    } else {
        midi.split(',')
            .map(|value| number::<f32>(value, "MIDI pitch"))
            .collect::<Result<_>>()?
    };
    if let Some(Length::Notes(notes)) = &length {
        if notes.len() != pitch.len() {
            return Err("supply one pitch per written note duration".into());
        }
    }

    let sung = if sung.is_empty() {
        None
    } else {
        let amount = number::<f32>(sung, "sung amount")?;
        if !(0.0..=1.0).contains(&amount) {
            return Err("sung amount must be from 0 to 1".into());
        }
        Some(Curve::constant(amount))
    };

    Ok((
        Syllable {
            ipa: ipa.to_owned(),
            length,
            pitch,
            sung,
            ..Syllable::default()
        }
        .into(),
        written_seconds,
    ))
}

fn parse_score(input: &str, model: &str) -> Result<Score> {
    let mut score = Score {
        voice: Voice {
            model: model.to_string(),
            ..Voice::default()
        },
        ..Score::default()
    };
    let mut written = 0.0;
    for (row, line) in input.lines().enumerate() {
        if line.trim().is_empty() || line.trim_start().starts_with('#') {
            continue;
        }
        let (part, time) = segment(line).map_err(|err| format!("score row {}: {err}", row + 1))?;
        written += time;
        if written > MAX_SECONDS + 1e-7 {
            return Err(format!("written score exceeds {MAX_SECONDS} seconds").into());
        }
        score.segments.push(part);
    }
    if score.segments.is_empty() {
        return Err("score is empty".into());
    }
    Ok(score)
}

fn load_score(path: &Path, model: &str) -> Result<Score> {
    let source = read_text(File::open(path)?, MAX_TEXT_BYTES, "score file")?;
    parse_score(&source, model)
}

fn sample_count(durations: &[usize]) -> Result<usize> {
    let mut total: usize = 0;
    for &length in durations {
        if length == 0 {
            return Err("articulations require a positive duration".into());
        }
        total = total.saturating_add(length);
        if total > MAX_SAMPLES {
            return Err(format!("performance exceeds {MAX_SAMPLES} samples").into());
        }
    }
    if total == 0 {
        return Err("performance clock is empty".into());
    }
    Ok(total)
}

fn parse_timing(input: &str) -> Result<Vec<usize>> {
    let durations = input
        .split_whitespace()
        .enumerate()
        .map(|(index, value)| {
            number(value, "duration in samples")
                .map_err(|err| format!("articulation {}: {err}", index + 1))
        })
        .collect::<std::result::Result<Vec<_>, _>>()?;
    sample_count(&durations)?;
    Ok(durations)
}

fn physical_frame(values: [f32; MOTION_COLUMNS]) -> PhysicalFrame {
    let mut area_ratios = [0.0; 12];
    area_ratios.copy_from_slice(&values[8..20]);
    PhysicalFrame {
        pitch_hz: values[0],
        gain_db: values[1],
        pressure_ratio: values[2],
        adduction: values[3],
        tension: values[4],
        weight: values[5],
        leakage_ratio: values[6],
        aspiration: values[7],
        area_ratios,
        velum_delta_mm2: values[20],
        voice_db: values[21],
        jet_db: values[22],
        spread: values[23],
    }
}

fn parse_motion(input: &str) -> Result<Vec<PhysicalFrame>> {
    input
        .lines()
        .enumerate()
        .map(|(index, line)| {
            let row = index + 1;
            let wrong_count = || format!("motion row {row}: expected {MOTION_COLUMNS} numbers");
            let mut columns = line.split('\t');
            let mut values = [0.0; MOTION_COLUMNS];
            for (index, value) in values.iter_mut().enumerate() {
                let Some(field) = columns.next() else {
                    if index + 1 == MOTION_COLUMNS {
                        break;
                    }
                    return Err(wrong_count().into());
                };
                *value = number(field, "motion value")
                    .map_err(|err| format!("motion row {row}, column {}: {err}", index + 1))?;
            }
            if columns.next().is_some() {
                return Err(wrong_count().into());
            }
            Ok(physical_frame(values))
        })
        .collect()
}

fn write_audio(writer: impl Write, audio: &[f32]) -> io::Result<()> {
    let mut writer = BufWriter::new(writer);
    for &sample in audio {
        writer.write_all(&sample.to_le_bytes())?;
    }
    writer.flush()
}

fn capture(model: &str, score_path: &Path, directory: &Path) -> Result<()> {
    if directory.try_exists()? {
        return Err(format!("output directory already exists: {}", directory.display()).into());
    }
    let score = load_score(score_path, model)?;
    let guide = articulation_guide(&score)?;
    let timing = guide.durations;
    let count = sample_count(&timing)?;
    let reference = render(&score)?;
    if reference.len() != count {
        return Err(format!(
            "timing spans {count} samples but render has {}",
            reference.len()
        )
        .into());
    }

    fs::create_dir(directory)?;
    let mut clock = BufWriter::new(File::create_new(directory.join("timing.txt"))?);
    for duration in timing {
        writeln!(clock, "{duration}")?;
    }
    clock.flush()?;
    write_audio(
        File::create_new(directory.join("melody.f32le"))?,
        &guide.melody_hz,
    )?;
    write_audio(
        File::create_new(directory.join("reference.f32le"))?,
        &reference,
    )?;
    Ok(())
}

fn parse_seed(seed: &OsStr) -> Result<u32> {
    seed.to_str()
        .and_then(|text| text.parse::<u32>().ok())
        .filter(|&value| value != 0)
        .ok_or_else(|| "motion noise seed must be an integer from 1 to 4294967295".into())
}

fn parse_motor_noise(value: &OsStr) -> Result<f32> {
    let error = "motor noise must be a finite number from 0 to 1";
    let value = value
        .to_str()
        .and_then(|text| text.trim().parse::<f64>().ok())
        .filter(|value| (0.0..=1.0).contains(value))
        .ok_or(error)?;
    Ok(value as f32)
}

fn render_options<'a>(args: impl IntoIterator<Item = &'a OsStr>) -> Result<MotionRenderOptions> {
    let mut args = args.into_iter();
    let mut options = MotionRenderOptions::default();
    while let Some(argument) = args.next() {
        if argument == "--motor-noise" {
            options.motor_noise =
                parse_motor_noise(args.next().ok_or("expected N after --motor-noise")?)?;
        } else if let Some(value) = argument
            .to_str()
            .and_then(|text| text.strip_prefix("--motor-noise="))
        {
            options.motor_noise = parse_motor_noise(OsStr::new(value))?;
        } else if options.seed.is_none() {
            options.seed = NonZeroU32::new(parse_seed(argument)?);
        } else {
            return Err(USAGE.into());
        }
    }
    Ok(options)
}

fn load_physical_score(path: &Path, profile: &OsStr) -> Result<Score> {
    let mut score = load_score(path, "physical")?;
    let profile = profile.to_str().ok_or("physical profile must be UTF-8")?;
    if profile != "generic" {
        score.voice.profile = Some(profile.parse()?);
    }
    Ok(score)
}

fn load_timing(path: &Path) -> Result<Vec<usize>> {
    let timing = read_text(File::open(path)?, MAX_TEXT_BYTES, "timing file")?;
    parse_timing(&timing)
}

fn plan_score(profile: &OsStr, score_path: &Path, timing_path: Option<&Path>) -> Result<()> {
    let score = load_physical_score(score_path, profile)?;
    let timing = timing_path.map(load_timing).transpose()?;
    let guide = physical_score_guide(&score, timing.as_deref())?;
    if guide.samples > MAX_SAMPLES {
        return Err(format!("performance exceeds {MAX_SAMPLES} samples").into());
    }

    let mut output = BufWriter::new(io::stdout().lock());
    writeln!(
        output,
        "physical-score-v1\t{SAMPLE_RATE}\t{PHYSICAL_STEP}\t{}\t{}\t{}",
        guide.samples,
        guide.phones.len(),
        guide.frames.len()
    )?;
    for phone in guide.phones {
        writeln!(
            output,
            "phone\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
            phone.symbol,
            phone.start,
            phone.end,
            phone.block,
            phone.stress,
            u8::from(phone.word_start),
            u8::from(phone.nucleus),
            u8::from(phone.aspiration),
            phone.offglide_samples
        )?;
    }
    for frame in guide.frames {
        writeln!(output, "pitch\t{}\t{}", frame.pitch_hz, frame.sung)?;
    }
    output.flush()?;
    Ok(())
}

fn render_with_motion(
    score: &Score,
    timing_path: &Path,
    options: MotionRenderOptions,
    guided: bool,
) -> Result<()> {
    let timing = load_timing(timing_path)?;
    let motion = read_text(io::stdin().lock(), MAX_MOTION_BYTES, "motion stream")?;
    let motion = parse_motion(&motion)?;
    let audio = if guided {
        render_guided_motion_with_options(score, &timing, &motion, options)?
    } else {
        render_motion_with_options(score, &timing, &motion, options)?
    };
    write_audio(io::stdout().lock(), &audio)?;
    Ok(())
}

fn main() -> Result<()> {
    let args = std::env::args_os().skip(1).collect::<Vec<_>>();
    let help = |value: &OsStr| value == "--help" || value == "-h";
    if match args.as_slice() {
        [option] => help(option),
        [command, option]
            if ["capture", "render", "plan", "play"]
                .iter()
                .any(|name| command == *name) =>
        {
            help(option)
        }
        _ => false,
    } {
        println!("{USAGE}");
        println!("--motor-noise N scales automatic motor fluctuations from 0 to 1 (default 1).");
        return Ok(());
    }
    match args.as_slice() {
        [command, model, score, output] if command == "capture" => capture(
            model.to_str().ok_or("model name must be UTF-8")?,
            Path::new(score),
            Path::new(output),
        ),
        [command, score, timing, options @ ..] if command == "render" => {
            let options = render_options(options.iter().map(|value| value.as_os_str()))?;
            let score = load_score(Path::new(score), "physical")?;
            render_with_motion(&score, Path::new(timing), options, false)
        }
        [command, profile, score] if command == "plan" => {
            plan_score(profile, Path::new(score), None)
        }
        [command, profile, score, timing] if command == "plan" => {
            plan_score(profile, Path::new(score), Some(Path::new(timing)))
        }
        [command, profile, score, timing, options @ ..] if command == "play" => render_with_motion(
            &load_physical_score(Path::new(score), profile)?,
            Path::new(timing),
            render_options(options.iter().map(|value| value.as_os_str()))?,
            true,
        ),
        _ => Err(USAGE.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_explicit_seed_must_be_a_nonzero_u32() {
        assert_eq!(parse_seed(OsStr::new("1")).unwrap(), 1);
        assert_eq!(parse_seed(OsStr::new("4294967295")).unwrap(), u32::MAX);
        for invalid in ["0", "-1", "4294967296", "1.0", "noise", ""] {
            assert!(parse_seed(OsStr::new(invalid)).is_err(), "{invalid:?}");
        }
    }

    #[test]
    fn motor_noise_accepts_both_option_spellings_and_a_seed() {
        let parse = |args: &[&str]| render_options(args.iter().map(OsStr::new));
        assert_eq!(parse(&[]).unwrap(), MotionRenderOptions::default());
        let quiet = parse(&["--motor-noise", "0", "37"]).unwrap();
        assert_eq!(quiet.motor_noise, 0.0);
        assert_eq!(quiet.seed, NonZeroU32::new(37));
        let soft = parse(&["37", "--motor-noise=.25"]).unwrap();
        assert_eq!(soft.motor_noise, 0.25);
        assert_eq!(soft.seed, quiet.seed);
        for invalid in ["", "NaN", "Inf", "-.01", "1.00000001", "0_0.5"] {
            assert!(parse(&["--motor-noise", invalid]).is_err(), "{invalid}");
        }
        assert!(parse(&["--motor-noise"]).is_err());
    }

    #[test]
    fn score_keeps_phone_spelling_note_lengths_and_rest() {
        let score = parse_score(
            "# test take\r\n  ðə ɹˈum  \t0.6\t\t0\nɹaɪz\t0.22,0.6\t61,59\t0.9\n_\t0.2",
            "physical",
        )
        .unwrap();
        let [Segment::Syllable(speech), Segment::Syllable(song), Segment::Rest(rest)] =
            score.segments.as_slice()
        else {
            panic!("expected speech, a melisma, and a rest");
        };
        assert_eq!(speech.ipa, "ðə ɹˈum");
        assert!(speech.pitch.is_empty());
        assert_eq!(song.length, Some(Length::Notes(vec![0.22, 0.6])));
        assert_eq!(song.pitch, [61.0, 59.0]);
        assert_eq!(song.sung.as_ref().unwrap().at(0.0), 0.9);
        assert_eq!(*rest, 0.2);
        assert!(parse_score("e\t0.1,0.2\t60", "physical").is_err());
        assert!(parse_score("_\t0.1\t60", "physical").is_err());
    }

    #[test]
    fn motion_columns_and_float_bytes_are_in_order() {
        let row = (1..=MOTION_COLUMNS)
            .map(|value| value.to_string())
            .collect::<Vec<_>>()
            .join("\t");
        let frames = parse_motion(&row).unwrap();
        let frame = &frames[0];
        assert_eq!(frame.pitch_hz, 1.0);
        assert_eq!(frame.aspiration, 8.0);
        assert_eq!(frame.area_ratios, std::array::from_fn(|i| (i + 9) as f32));
        assert_eq!(
            (frame.velum_delta_mm2, frame.voice_db, frame.jet_db),
            (21.0, 22.0, 23.0)
        );
        assert_eq!(frame.spread, 24.0);
        let legacy = row.rsplit_once('\t').unwrap().0;
        assert_eq!(parse_motion(legacy).unwrap()[0].spread, 0.0);
        assert!(parse_motion(&format!("{row}\t25")).is_err());
        assert!(parse_motion("1\t2").is_err());

        let mut bytes = Vec::new();
        write_audio(&mut bytes, &[1.0, -0.5]).unwrap();
        assert_eq!(bytes, [0, 0, 128, 63, 0, 0, 0, 191]);
    }

    #[test]
    fn timing_accepts_positive_lengths_and_bounds_the_total() {
        assert_eq!(parse_timing("128\n384\n").unwrap(), [128, 384]);
        assert_eq!(parse_timing("128 384\t32\r\n").unwrap(), [128, 384, 32]);
        assert!(parse_timing("128\n0\n384\n").is_err());
        assert!(parse_timing("0\n0\n").is_err());
        assert!(parse_timing("99999999\n1").is_err());
        assert!(read_text("four".as_bytes(), 3, "input").is_err());
    }
}

//! The DAW's commands that run without a window:
//!
//! - `lovelace-daw analyze <project.lvld | song.lace | --demo> [--song <name or number>] [analysis options]`
//! - `lovelace-daw render <project.lvld | song.lace | --demo> -o <out.wav | out.flac> [--song ...] [--format ...] [--normalize <lufs>]`
//! - `lovelace-daw export <project> <out.wav | out.flac> [options]`, the same as `render`.
//!
//! Both render through `mixdown::render_mix`, the path the app plays. They
//! run before any window or audio device is opened.

use crate::export::{ExportFormat, ExportOptions, Normalize};
use crate::project::{default_session, ProjectFile};
use crate::session::Session;

const USAGE: &str = "Usage:
  lovelace-daw analyze <project.lvld | song.lace | --demo> [--song <name or number>] [options]
  lovelace-daw render  <project.lvld | song.lace | --demo> -o <out.wav | out.flac> [--song ...] [--format f] [--normalize lufs]
  lovelace-daw export  <project.lvld | song.lace | --demo> <out.wav | out.flac> [same options as render]

Both render the song the way the app plays it. --song picks a song of a
project by its name or by its number in the project (from 1). Without it,
the first song is used.

render and export write 32-bit float WAV or 24-bit FLAC unless --format
says otherwise: wav16, wav24, wav32f, flac16 or flac24. --normalize sets
the integrated loudness, held under a true peak of -1 dBTP.

Analysis options:";

/// Runs a command-line command when the arguments ask for one. Returns the
/// exit code, or `None` to start the app.
pub fn run_command_line() -> Option<i32> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let code = match args.first().map(String::as_str) {
        Some("analyze") => analyze(&args[1..]),
        Some("render") | Some("export") => render(&args[1..], args[0] == "export"),
        _ => return None,
    };
    Some(match code {
        Ok(()) => 0,
        Err(message) => {
            eprintln!("{message}");
            1
        }
    })
}

/// Takes `--song <value>` out of `args`.
fn take_song(args: &mut Vec<String>) -> Result<Option<String>, String> {
    match args.iter().position(|a| a == "--song") {
        Some(i) => {
            if i + 1 >= args.len() {
                return Err("--song needs a song name or number.".into());
            }
            let value = args.remove(i + 1);
            args.remove(i);
            Ok(Some(value))
        }
        None => Ok(None),
    }
}

/// The session `target` stands for, with its plugin imports applied, and a
/// title for the report.
pub fn load_session(target: &str, song: Option<&str>) -> Result<(Session, String), String> {
    let (mut session, title) = if target == "--demo" || target == "demo" {
        (default_session(), "Demo song".to_string())
    } else if target.ends_with(".lace") {
        let path = std::path::Path::new(target);
        let source = std::fs::read_to_string(path).map_err(|e| format!("Could not read {target}: {e}"))?;
        let session = crate::lace_import::import_lace_source(&source, path.parent()).map_err(|e| format!("Could not import {target}: {e}"))?;
        (session, target.to_string())
    } else {
        let project = ProjectFile::load(target).map_err(|e| format!("Could not open {target}: {e}"))?.project;
        let songs = &project.songs;
        if songs.is_empty() {
            return Err(format!("{target} has no songs."));
        }
        let chosen = match song {
            None => &songs[0],
            Some(wanted) => songs
                .iter()
                .find(|s| s.name == wanted)
                .or_else(|| wanted.parse::<usize>().ok().and_then(|n| n.checked_sub(1)).and_then(|i| songs.get(i)))
                .ok_or_else(|| {
                    let names: Vec<String> = songs.iter().enumerate().map(|(i, s)| format!("{} {}", i + 1, s.name)).collect();
                    format!("{target} has no song `{wanted}`. Its songs: {}.", names.join(", "))
                })?,
        };
        let session = project.project_song_session(chosen.id)?;
        (session, format!("{target}, song {}", chosen.name))
    };
    crate::apply_plugin_imports(&mut session);
    Ok((session, title))
}

fn analyze(args: &[String]) -> Result<(), String> {
    if args.is_empty() || args.iter().any(|a| a == "--help" || a == "-h") {
        return Err(format!("{USAGE}\n{}", lovelace::analysis::cli::COMMON_HELP));
    }
    let mut args = args.to_vec();
    let song = take_song(&mut args)?;
    let common = lovelace::analysis::cli::parse_common(&args)?;
    let [target] = common.rest.as_slice() else {
        return Err(format!("lovelace-daw analyze needs one project, .lace file or --demo. It received: {:?}", common.rest));
    };
    let (session, title) = load_session(target, song.as_deref())?;
    let started = std::time::Instant::now();
    let request = crate::analysis::Request {
        profile: Some(common.profile.id.clone()),
        reference_path: common.reference.as_ref().map(|p| p.to_string_lossy().into_owned()),
        stems: common.stems,
        low_end_crossover_hz: Some(common.low_end_crossover_hz),
    };
    let report = crate::analysis::analyze(&session, &crate::plugins::plugins_dir(), &request)?;
    lovelace::analysis::cli::print(&report, &title, common.json);
    eprintln!("Rendered and analysed in {:.1} s.", started.elapsed().as_secs_f64());
    Ok(())
}

fn render(args: &[String], positional_out: bool) -> Result<(), String> {
    if args.is_empty() || args.iter().any(|a| a == "--help" || a == "-h") {
        return Err(USAGE.trim_end_matches("\n\nAnalysis options:").to_string());
    }
    let mut args = args.to_vec();
    let song = take_song(&mut args)?;
    let (mut target, mut out, mut format, mut normalize) = (None, None, None, None);
    let mut i = 0;
    while i < args.len() {
        let value = || args.get(i + 1).cloned().ok_or_else(|| format!("{} needs a value.", args[i]));
        match args[i].as_str() {
            "-o" | "--output" => {
                out = Some(value()?);
                i += 1;
            }
            "--format" => {
                let raw = value()?;
                format = Some(serde_json::from_value::<ExportFormat>(serde_json::json!(raw)).map_err(|_| {
                    format!("There is no format `{raw}`. Use wav16, wav24, wav32f, flac16 or flac24.")
                })?);
                i += 1;
            }
            "--normalize" => {
                let raw = value()?;
                let target_lufs = raw.trim_end_matches("lufs").trim_end_matches("LUFS").parse::<f64>().map_err(|_| format!("--normalize needs a loudness in LUFS, not `{raw}`."))?;
                normalize = Some(Normalize { target_lufs, ceiling_dbtp: crate::export::DEFAULT_CEILING_DBTP });
                i += 1;
            }
            other if target.is_none() => target = Some(other.to_string()),
            other if positional_out && out.is_none() => out = Some(other.to_string()),
            other => return Err(format!("Unknown argument `{other}`.\n{USAGE}")),
        }
        i += 1;
    }
    let target = target.ok_or("render needs a project, a .lace file or --demo.")?;
    let out = out.ok_or("render needs an output file: -o <out.wav | out.flac>.")?;
    let format = format.unwrap_or(if out.to_lowercase().ends_with(".flac") { ExportFormat::Flac24 } else { ExportFormat::Wav32Float });
    let (session, _) = load_session(&target, song.as_deref())?;
    let samples = crate::mixdown::render_mix(&session, &crate::plugins::plugins_dir(), None)?;
    let report = crate::export::write_audio(
        std::path::Path::new(&out),
        &samples,
        crate::audio::SAMPLE_RATE,
        crate::audio::CHANNELS,
        &ExportOptions { format, normalize },
    )?;
    eprintln!(
        "Wrote {} ({:.1} s, {} LUFS, true peak {} dBTP, gain {:+.1} dB).",
        report.path,
        report.duration_seconds,
        report.integrated_lufs.map_or("-".into(), |v| format!("{v:.1}")),
        report.true_peak_dbtp.map_or("-".into(), |v| format!("{v:.1}")),
        report.gain_db
    );
    Ok(())
}

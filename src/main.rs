use std::env;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process;
use std::time::{SystemTime, UNIX_EPOCH};

use lovelace::lexer::{Lexer, TokenKind};
use lovelace::parser::Parser;
use lovelace::playback;
use lovelace::{render_file_to_samples, write_wav, RenderConfig, DEFAULT_RNG_SEED};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Play,
    Lex,
    Parse,
    Render,
    ListExamples,
    DescribeExample,
}

struct CliOptions {
    path: String,
    mode: Mode,
    output_path: String,
    config: RenderConfig,
    randomize_seed: bool,
    print_seed: bool,
    seed_out: Option<String>,
    analyze_output: bool,
    analyze_json: bool,
    analyze_json_out: Option<String>,
    describe_path: Option<String>,
    list_query: Option<String>,
}

struct ExampleMetadata {
    title: String,
    line_count: usize,
    pattern_count: usize,
    synth_count: usize,
    track_count: usize,
    section_count: usize,
    bus_count: usize,
    master_count: usize,
}

fn complexity_score(meta: &ExampleMetadata) -> usize {
    // Weighted toward structural complexity over raw line count.
    let structural = meta.pattern_count
        + meta.synth_count * 2
        + meta.track_count * 2
        + meta.section_count * 2
        + meta.bus_count * 2
        + meta.master_count * 3;
    structural + meta.line_count / 48
}

fn complexity_label(score: usize) -> &'static str {
    match score {
        0..=16 => "small",
        17..=36 => "medium",
        37..=62 => "large",
        _ => "epic",
    }
}

fn main() {
    let args: Vec<String> = env::args().collect();
    let opts = match parse_args(&args) {
        Ok(opts) => opts,
        Err(exit_code) => process::exit(exit_code),
    };

    match opts.mode {
        Mode::Lex => {
            let source = read_source(&opts.path);
            lex_file(&source);
        }
        Mode::Parse => {
            let source = read_source(&opts.path);
            parse_file(&source);
        }
        Mode::Render => render_to_wav(
            &opts.path,
            &opts.output_path,
            &opts.config,
            opts.randomize_seed,
            opts.print_seed,
            opts.seed_out.as_deref(),
            opts.analyze_output,
            opts.analyze_json,
            opts.analyze_json_out.as_deref(),
        ),
        Mode::Play => play_file(
            &opts.path,
            &opts.config,
            opts.randomize_seed,
            opts.print_seed,
            opts.seed_out.as_deref(),
            opts.analyze_output,
            opts.analyze_json,
            opts.analyze_json_out.as_deref(),
        ),
        Mode::ListExamples => list_examples(opts.list_query.as_deref()),
        Mode::DescribeExample => {
            if let Some(path) = &opts.describe_path {
                describe_example(path);
            }
        }
    }
}

fn read_source(path: &str) -> String {
    match fs::read_to_string(path) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("Error reading {}: {}", path, e);
            process::exit(1);
        }
    }
}

fn default_config() -> RenderConfig {
    RenderConfig {
        sample_rate: 44100.0,
        duration_seconds: 3.0,
        channels: 2,
        rng_seed: None,
    }
}

fn print_usage(binary: &str) {
    eprintln!(
        "Usage: {binary} <file.lace> [--lex | --parse | --render] [options]\n\
         or:    {binary} --example <name|path> [--lex | --parse | --render] [options]\n\
         Options:\n\
         --output <path.wav>     Output path for --render (default: output.wav)\n\
         --duration <seconds>    Render/play duration in seconds (default: 3.0)\n\
         --sample-rate <hz>      Sample rate (default: 44100)\n\
         --channels <n>          Channel count (default: 2)\n\
         --seed <u64>            Set RNG seed for deterministic random() output\n\
         --randomize-seed        Use a fresh RNG seed for this run (prints seed)\n\
         --print-seed            Print effective RNG seed used for this run\n\
         --seed-out <path>       Write effective RNG seed to file\n\
         --analyze               Print overall + per-channel audio stats\n\
         --analyze-json          Print audio stats as single-line JSON\n\
         --analyze-json-out <p>  Write audio stats JSON to path <p>\n\
         --list-examples [query] List available .lace examples (optional filter)\n\
         --describe-example <p>  Print quick metadata for one example\n\
         --help                  Show this help"
    );
}

fn collect_lace_files(dir: &Path, out: &mut Vec<PathBuf>) -> io::Result<()> {
    if !dir.exists() {
        return Ok(());
    }
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if path.is_dir() {
            collect_lace_files(&path, out)?;
        } else if path.extension().and_then(|e| e.to_str()) == Some("lace") {
            out.push(path);
        }
    }
    Ok(())
}

fn example_matches_query(path: &Path, title: &str, query: Option<&str>) -> bool {
    let Some(query) = query else {
        return true;
    };
    let q = query.to_ascii_lowercase();
    let path_match = path.display().to_string().to_ascii_lowercase().contains(&q);
    let title_match = title.to_ascii_lowercase().contains(&q);
    path_match || title_match
}

fn list_examples(query: Option<&str>) {
    let root = Path::new("examples");
    let mut files = Vec::new();
    if let Err(e) = collect_lace_files(root, &mut files) {
        eprintln!("Error reading examples: {}", e);
        process::exit(1);
    }
    files.sort();
    if files.is_empty() {
        println!("No .lace examples found under {}", root.display());
        return;
    }
    let total = files.len();

    println!("Available examples (path | lines | patt/syn/trk/sec/bus/mst | complexity | title):");
    let mut shown = 0usize;
    for path in files {
        match read_example_metadata(&path) {
            Ok(meta) => {
                if !example_matches_query(&path, &meta.title, query) {
                    continue;
                }
                let complexity = complexity_score(&meta);
                println!(
                    "  {:<52} {:>4}L  {:>2}/{:>2}/{:>2}/{:>2}/{:>2}/{:>2}  {:>3} {:<6}  {}",
                    path.display(),
                    meta.line_count,
                    meta.pattern_count,
                    meta.synth_count,
                    meta.track_count,
                    meta.section_count,
                    meta.bus_count,
                    meta.master_count,
                    complexity,
                    complexity_label(complexity),
                    meta.title
                );
                shown += 1;
            }
            Err(err) => {
                if query.is_none() {
                    println!("  {}  [unreadable: {}]", path.display(), err);
                }
            }
        }
    }
    if shown == 0 {
        if let Some(q) = query {
            println!("No examples matched query: {}", q);
        } else {
            println!("No readable examples found.");
        }
    } else if let Some(q) = query {
        println!("Shown {} of {} examples matching '{}'.", shown, total, q);
    } else {
        println!("Shown {} of {} examples.", shown, total);
    }
}

fn describe_example(path: &str) {
    let resolved_path = match resolve_example_path(path) {
        Ok(path) => path,
        Err(e) => {
            eprintln!("{e}");
            process::exit(1);
        }
    };

    let metadata = match read_example_metadata(&resolved_path) {
        Ok(meta) => meta,
        Err(e) => {
            eprintln!("Error reading {}: {}", resolved_path.display(), e);
            process::exit(1);
        }
    };

    println!("Example: {}", resolved_path.display());
    println!("Title: {}", metadata.title);
    println!("Lines: {}", metadata.line_count);
    println!("Patterns: {}", metadata.pattern_count);
    println!("Synths: {}", metadata.synth_count);
    println!("Tracks: {}", metadata.track_count);
    println!("Sections: {}", metadata.section_count);
    println!("Buses: {}", metadata.bus_count);
    println!("Masters: {}", metadata.master_count);
    let complexity = complexity_score(&metadata);
    println!("Complexity: {} ({})", complexity_label(complexity), complexity);
}

fn resolve_example_path(input: &str) -> Result<PathBuf, String> {
    let direct = PathBuf::from(input);
    if direct.exists() {
        return Ok(direct);
    }

    let root = Path::new("examples");
    let mut files = Vec::new();
    collect_lace_files(root, &mut files)
        .map_err(|e| format!("Error reading examples: {}", e))?;

    let query = input.to_ascii_lowercase();

    let mut exact_matches: Vec<PathBuf> = files
        .iter()
        .filter(|path| {
            path.file_stem()
                .and_then(|s| s.to_str())
                .map(|s| s.eq_ignore_ascii_case(input))
                .unwrap_or(false)
                || path
                    .file_name()
                    .and_then(|s| s.to_str())
                    .map(|s| s.eq_ignore_ascii_case(input))
                    .unwrap_or(false)
        })
        .cloned()
        .collect();

    exact_matches.sort();

    match exact_matches.len() {
        0 => {}
        1 => return Ok(exact_matches.remove(0)),
        _ => {
            let list = exact_matches
                .iter()
                .map(|p| p.display().to_string())
                .collect::<Vec<_>>()
                .join(", ");
            return Err(format!(
                "Ambiguous example '{}'; matches: {}",
                input, list
            ));
        }
    }

    // Fallback: allow partial matching by stem or filename.
    let mut fuzzy_matches: Vec<PathBuf> = files
        .iter()
        .filter(|path| {
            let stem = path
                .file_stem()
                .and_then(|s| s.to_str())
                .map(|s| s.to_ascii_lowercase())
                .unwrap_or_default();
            let name = path
                .file_name()
                .and_then(|s| s.to_str())
                .map(|s| s.to_ascii_lowercase())
                .unwrap_or_default();
            stem.contains(&query) || name.contains(&query)
        })
        .cloned()
        .collect();

    fuzzy_matches.sort();

    match fuzzy_matches.len() {
        0 => {
            let mut stems: Vec<String> = files
                .iter()
                .filter_map(|path| path.file_stem().and_then(|s| s.to_str()))
                .map(|s| s.to_string())
                .collect();
            stems.sort();
            stems.dedup();
            let sample_list = stems
                .into_iter()
                .take(6)
                .collect::<Vec<_>>()
                .join(", ");
            if sample_list.is_empty() {
                Err(format!("Example not found: {}", input))
            } else {
                Err(format!(
                    "Example not found: {}. Try --list-examples (e.g. {})",
                    input, sample_list
                ))
            }
        }
        1 => Ok(fuzzy_matches.remove(0)),
        _ => {
            let list = fuzzy_matches
                .iter()
                .map(|p| p.display().to_string())
                .collect::<Vec<_>>()
                .join(", ");
            Err(format!(
                "Ambiguous example '{}'; matches: {}",
                input, list
            ))
        }
    }
}

fn read_example_metadata(path: &Path) -> io::Result<ExampleMetadata> {
    let source = fs::read_to_string(path)?;
    Ok(analyze_example_source(&source))
}

fn analyze_example_source(source: &str) -> ExampleMetadata {
    let title = source
        .lines()
        .map(str::trim)
        .find(|line| {
            line.starts_with("//")
                && line.len() > 2
                && line.chars().any(|c| c.is_alphanumeric())
        })
        .map(|line| line.trim_start_matches('/').trim().to_string())
        .unwrap_or_else(|| "Untitled".to_string());

    ExampleMetadata {
        title,
        line_count: source.lines().count(),
        pattern_count: source
            .lines()
            .filter(|l| l.trim_start().starts_with("pattern "))
            .count(),
        synth_count: source
            .lines()
            .filter(|l| l.trim_start().starts_with("synth "))
            .count(),
        track_count: source
            .lines()
            .filter(|l| l.trim_start().starts_with("track "))
            .count(),
        section_count: source
            .lines()
            .filter(|l| l.trim_start().starts_with("section "))
            .count(),
        bus_count: source
            .lines()
            .filter(|l| l.trim_start().starts_with("bus "))
            .count(),
        master_count: source
            .lines()
            .filter(|l| l.trim_start().starts_with("master"))
            .count(),
    }
}

fn parse_f64_flag(flag: &str, value: &str) -> Result<f64, String> {
    let parsed = value.parse::<f64>().map_err(|_| format!("{flag} expects a number, got '{value}'"))?;
    if parsed <= 0.0 {
        return Err(format!("{flag} must be > 0, got {parsed}"));
    }
    Ok(parsed)
}

fn parse_usize_flag(flag: &str, value: &str) -> Result<usize, String> {
    let parsed = value.parse::<usize>().map_err(|_| format!("{flag} expects an integer, got '{value}'"))?;
    if parsed == 0 {
        return Err(format!("{flag} must be >= 1"));
    }
    Ok(parsed)
}

fn parse_u64_flag(flag: &str, value: &str) -> Result<u64, String> {
    value
        .parse::<u64>()
        .map_err(|_| format!("{flag} expects an unsigned integer, got '{value}'"))
}

fn parse_args(args: &[String]) -> Result<CliOptions, i32> {
    let binary = args.first().map(String::as_str).unwrap_or("lovelace");
    if args.len() >= 2 && args[1] == "--list-examples" {
        let list_query = if args.len() >= 3 {
            if args.len() > 3 {
                eprintln!("--list-examples accepts at most one optional query");
                return Err(1);
            }
            Some(args[2].clone())
        } else {
            None
        };
        return Ok(CliOptions {
            path: String::new(),
            mode: Mode::ListExamples,
            output_path: "output.wav".to_string(),
            config: default_config(),
            randomize_seed: false,
            print_seed: false,
            seed_out: None,
            analyze_output: false,
            analyze_json: false,
            analyze_json_out: None,
            describe_path: None,
            list_query,
        });
    }
    if args.len() == 3 && args[1] == "--describe-example" {
        return Ok(CliOptions {
            path: String::new(),
            mode: Mode::DescribeExample,
            output_path: "output.wav".to_string(),
            config: default_config(),
            randomize_seed: false,
            print_seed: false,
            seed_out: None,
            analyze_output: false,
            analyze_json: false,
            analyze_json_out: None,
            describe_path: Some(args[2].clone()),
            list_query: None,
        });
    }

    if args.len() < 2 || args[1] == "--help" || args[1] == "-h" {
        print_usage(binary);
        return Err(0);
    }

    let (path, mut i) = if args[1] == "--example" {
        if args.len() < 3 {
            eprintln!("--example expects an example name or path");
            return Err(1);
        }
        let resolved = match resolve_example_path(&args[2]) {
            Ok(path) => path,
            Err(e) => {
                eprintln!("{e}");
                return Err(1);
            }
        };
        (resolved.display().to_string(), 3)
    } else if args[1].starts_with('-') {
        eprintln!("Expected <file.lace> as first argument.");
        print_usage(binary);
        return Err(1);
    } else {
        let raw = args[1].clone();
        let path = if Path::new(&raw).exists() {
            raw
        } else if let Ok(resolved) = resolve_example_path(&raw) {
            resolved.display().to_string()
        } else {
            raw
        };
        (path, 2)
    };
    let mut mode = Mode::Play;
    let mut output_path = "output.wav".to_string();
    let mut config = default_config();
    let mut randomize_seed = false;
    let mut print_seed = false;
    let mut seed_out: Option<String> = None;
    let mut analyze_output = false;
    let mut analyze_json = false;
    let mut analyze_json_out: Option<String> = None;

    while i < args.len() {
        match args[i].as_str() {
            "--lex" => mode = Mode::Lex,
            "--parse" => mode = Mode::Parse,
            "--render" => {
                mode = Mode::Render;
                if i + 1 < args.len() && !args[i + 1].starts_with('-') {
                    output_path = args[i + 1].clone();
                    i += 1;
                }
            }
            "--output" => {
                i += 1;
                if i >= args.len() {
                    eprintln!("--output expects a file path");
                    return Err(1);
                }
                output_path = args[i].clone();
            }
            "--duration" => {
                i += 1;
                if i >= args.len() {
                    eprintln!("--duration expects a numeric value");
                    return Err(1);
                }
                match parse_f64_flag("--duration", &args[i]) {
                    Ok(v) => config.duration_seconds = v,
                    Err(e) => {
                        eprintln!("{e}");
                        return Err(1);
                    }
                }
            }
            "--sample-rate" => {
                i += 1;
                if i >= args.len() {
                    eprintln!("--sample-rate expects a numeric value");
                    return Err(1);
                }
                match parse_f64_flag("--sample-rate", &args[i]) {
                    Ok(v) => config.sample_rate = v,
                    Err(e) => {
                        eprintln!("{e}");
                        return Err(1);
                    }
                }
            }
            "--channels" => {
                i += 1;
                if i >= args.len() {
                    eprintln!("--channels expects an integer value");
                    return Err(1);
                }
                match parse_usize_flag("--channels", &args[i]) {
                    Ok(v) => config.channels = v,
                    Err(e) => {
                        eprintln!("{e}");
                        return Err(1);
                    }
                }
            }
            "--seed" => {
                i += 1;
                if i >= args.len() {
                    eprintln!("--seed expects an unsigned integer");
                    return Err(1);
                }
                match parse_u64_flag("--seed", &args[i]) {
                    Ok(v) => config.rng_seed = Some(v),
                    Err(e) => {
                        eprintln!("{e}");
                        return Err(1);
                    }
                }
            }
            "--randomize-seed" => randomize_seed = true,
            "--print-seed" => print_seed = true,
            "--seed-out" => {
                i += 1;
                if i >= args.len() {
                    eprintln!("--seed-out expects a file path");
                    return Err(1);
                }
                seed_out = Some(args[i].clone());
            }
            "--analyze" => analyze_output = true,
            "--analyze-json" => {
                analyze_output = true;
                analyze_json = true;
            }
            "--analyze-json-out" => {
                i += 1;
                if i >= args.len() {
                    eprintln!("--analyze-json-out expects a file path");
                    return Err(1);
                }
                analyze_output = true;
                analyze_json = true;
                analyze_json_out = Some(args[i].clone());
            }
            "--help" | "-h" => {
                print_usage(binary);
                return Err(0);
            }
            other => {
                eprintln!("Unknown argument: {other}");
                print_usage(binary);
                return Err(1);
            }
        }
        i += 1;
    }

    if randomize_seed && config.rng_seed.is_some() {
        eprintln!("--seed and --randomize-seed are mutually exclusive");
        return Err(1);
    }

    Ok(CliOptions {
        path,
        mode,
        output_path,
        config,
        randomize_seed,
        print_seed,
        seed_out,
        analyze_output,
        analyze_json,
        analyze_json_out,
        describe_path: None,
        list_query: None,
    })
}

struct AudioStats {
    peak: f64,
    rms: f64,
    mean_abs: f64,
    crest_factor: f64,
    dc_offset: f64,
    clip_samples: usize,
    silent_samples: usize,
    total_samples: usize,
}

#[derive(Clone, Copy)]
struct StatsAccumulator {
    peak: f64,
    sum_sq: f64,
    sum_abs: f64,
    sum: f64,
    clip_samples: usize,
    silent_samples: usize,
    total_samples: usize,
}

const SILENCE_THRESHOLD: f64 = 1e-4;

impl StatsAccumulator {
    fn update(&mut self, sample: f32) {
        let s = sample as f64;
        let abs = s.abs();
        self.peak = self.peak.max(abs);
        self.sum_sq += s * s;
        self.sum_abs += abs;
        self.sum += s;
        if abs >= 1.0 {
            self.clip_samples += 1;
        }
        if abs <= SILENCE_THRESHOLD {
            self.silent_samples += 1;
        }
        self.total_samples += 1;
    }

    fn finalize(self) -> AudioStats {
        if self.total_samples == 0 {
            return AudioStats {
                peak: 0.0,
                rms: 0.0,
                mean_abs: 0.0,
                crest_factor: 0.0,
                dc_offset: 0.0,
                clip_samples: 0,
                silent_samples: 0,
                total_samples: 0,
            };
        }
        let rms = (self.sum_sq / self.total_samples as f64).sqrt();
        let mean_abs = self.sum_abs / self.total_samples as f64;
        let dc_offset = self.sum / self.total_samples as f64;
        let crest_factor = if rms > 0.0 { self.peak / rms } else { 0.0 };
        AudioStats {
            peak: self.peak,
            rms,
            mean_abs,
            crest_factor,
            dc_offset,
            clip_samples: self.clip_samples,
            silent_samples: self.silent_samples,
            total_samples: self.total_samples,
        }
    }
}

fn analyze_interleaved_audio(samples: &[f32], channels: usize) -> (AudioStats, Vec<AudioStats>) {
    let ch_count = channels.max(1);
    let mut overall = StatsAccumulator {
        peak: 0.0,
        sum_sq: 0.0,
        sum_abs: 0.0,
        sum: 0.0,
        clip_samples: 0,
        silent_samples: 0,
        total_samples: 0,
    };
    let mut per_channel = vec![overall; ch_count];

    for (idx, &sample) in samples.iter().enumerate() {
        overall.update(sample);
        per_channel[idx % ch_count].update(sample);
    }

    let channel_stats = per_channel.into_iter().map(StatsAccumulator::finalize).collect();
    (overall.finalize(), channel_stats)
}

fn linear_to_dbfs(linear: f64) -> f64 {
    if linear <= 0.0 {
        -120.0
    } else {
        20.0 * linear.log10()
    }
}

fn random_u64_seed() -> u64 {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let pid = process::id() as u64;
    let mut x = now.as_secs()
        ^ (now.subsec_nanos() as u64).rotate_left(21)
        ^ pid.rotate_left(37)
        ^ 0x9E37_79B9_7F4A_7C15;
    // SplitMix64 finalizer for better bit diffusion.
    x ^= x >> 30;
    x = x.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x ^= x >> 27;
    x = x.wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^= x >> 31;
    if x == 0 { DEFAULT_RNG_SEED } else { x }
}

fn effective_rng_seed(config: &RenderConfig, randomize_seed: bool) -> (u64, &'static str) {
    if let Some(seed) = config.rng_seed {
        (seed, "explicit")
    } else if randomize_seed {
        (random_u64_seed(), "randomized")
    } else {
        (DEFAULT_RNG_SEED, "default")
    }
}

#[cfg(test)]
fn analyze_audio(samples: &[f32]) -> AudioStats {
    analyze_interleaved_audio(samples, 1).0
}

fn print_audio_stats_line(label: &str, stats: &AudioStats) {
    let clip_pct = if stats.total_samples > 0 {
        (stats.clip_samples as f64 / stats.total_samples as f64) * 100.0
    } else {
        0.0
    };
    let silence_pct = if stats.total_samples > 0 {
        (stats.silent_samples as f64 / stats.total_samples as f64) * 100.0
    } else {
        0.0
    };
    let headroom_db = (-linear_to_dbfs(stats.peak)).max(0.0);
    println!("{label}");
    println!("    Peak:  {:.4} ({:.1} dBFS)", stats.peak, linear_to_dbfs(stats.peak));
    println!("    RMS:   {:.4} ({:.1} dBFS)", stats.rms, linear_to_dbfs(stats.rms));
    println!("    Mean:  {:.4} (abs avg)", stats.mean_abs);
    println!("    Crest: {:.2}x ({:.1} dB)", stats.crest_factor, linear_to_dbfs(stats.crest_factor));
    println!("    Headroom: {:.2} dB", headroom_db);
    println!("    DC:    {:.6}", stats.dc_offset);
    println!(
        "    Clips: {} / {} samples ({:.3}%)",
        stats.clip_samples, stats.total_samples, clip_pct
    );
    println!(
        "    Silence (<= {:.1} dBFS): {} / {} samples ({:.3}%)",
        linear_to_dbfs(SILENCE_THRESHOLD),
        stats.silent_samples,
        stats.total_samples,
        silence_pct
    );
}

fn audio_stats_to_json(stats: &AudioStats) -> String {
    let clip_pct = if stats.total_samples > 0 {
        (stats.clip_samples as f64 / stats.total_samples as f64) * 100.0
    } else {
        0.0
    };
    let silence_pct = if stats.total_samples > 0 {
        (stats.silent_samples as f64 / stats.total_samples as f64) * 100.0
    } else {
        0.0
    };
    let headroom_db = (-linear_to_dbfs(stats.peak)).max(0.0);
    format!(
        "{{\"peak\":{:.6},\"peak_dbfs\":{:.3},\"headroom_db\":{:.3},\"rms\":{:.6},\"rms_dbfs\":{:.3},\"mean_abs\":{:.6},\"crest_factor\":{:.6},\"crest_db\":{:.3},\"dc_offset\":{:.9},\"clip_samples\":{},\"total_samples\":{},\"clip_percent\":{:.6},\"silent_samples\":{},\"silence_percent\":{:.6}}}",
        stats.peak,
        linear_to_dbfs(stats.peak),
        headroom_db,
        stats.rms,
        linear_to_dbfs(stats.rms),
        stats.mean_abs,
        stats.crest_factor,
        linear_to_dbfs(stats.crest_factor),
        stats.dc_offset,
        stats.clip_samples,
        stats.total_samples,
        clip_pct,
        stats.silent_samples,
        silence_pct
    )
}

fn audio_analysis_to_json(
    overall: &AudioStats,
    per_channel: &[AudioStats],
    channels: usize,
    sample_rate: f64,
    rng_seed: u64,
    rng_seed_source: &str,
) -> String {
    let ch_count = channels.max(1);
    let frame_count = overall.total_samples / ch_count;
    let duration_seconds = if sample_rate > 0.0 {
        frame_count as f64 / sample_rate
    } else {
        0.0
    };
    let per_channel_json = per_channel
        .iter()
        .map(audio_stats_to_json)
        .collect::<Vec<_>>()
        .join(",");
    format!(
        "{{\"sample_rate\":{:.1},\"channels\":{},\"frame_count\":{},\"duration_seconds\":{:.6},\"rng_seed\":{},\"rng_seed_source\":\"{}\",\"silence_threshold_dbfs\":{:.1},\"overall\":{},\"per_channel\":[{}]}}",
        sample_rate,
        ch_count,
        frame_count,
        duration_seconds,
        rng_seed,
        rng_seed_source,
        linear_to_dbfs(SILENCE_THRESHOLD),
        audio_stats_to_json(overall),
        per_channel_json
    )
}

fn print_audio_analysis(
    samples: &[f32],
    channels: usize,
    sample_rate: f64,
    rng_seed: u64,
    rng_seed_source: &str,
    as_json: bool,
    json_out: Option<&str>,
) {
    let (overall, per_channel) = analyze_interleaved_audio(samples, channels);
    let ch_count = channels.max(1);
    if as_json {
        let json = audio_analysis_to_json(
            &overall,
            &per_channel,
            ch_count,
            sample_rate,
            rng_seed,
            rng_seed_source,
        );
        if let Some(path) = json_out {
            if let Err(err) = fs::write(path, &json) {
                eprintln!("Failed to write analysis JSON to {}: {}", path, err);
                process::exit(1);
            }
            eprintln!("Audio analysis JSON written to {}", path);
        } else {
            println!("{}", json);
        }
        return;
    }
    println!("Audio Analysis ({} channels):", ch_count);
    println!("  RNG seed: {} ({})", rng_seed, rng_seed_source);
    print_audio_stats_line("  Overall:", &overall);
    if ch_count > 1 {
        for (idx, stats) in per_channel.iter().enumerate() {
            let label = format!("  Channel {}:", idx + 1);
            print_audio_stats_line(&label, stats);
        }
    }
}

fn write_seed_out(path: Option<&str>, rng_seed: u64, rng_seed_source: &str) {
    if let Some(path) = path {
        let payload = format!("{}\t{}\n", rng_seed, rng_seed_source);
        if let Err(err) = fs::write(path, payload) {
            eprintln!("Failed to write seed file to {}: {}", path, err);
            process::exit(1);
        }
        eprintln!("RNG seed written to {}", path);
    }
}

fn play_file(
    path: &str,
    config: &RenderConfig,
    randomize_seed: bool,
    print_seed: bool,
    seed_out: Option<&str>,
    analyze_output: bool,
    analyze_json: bool,
    analyze_json_out: Option<&str>,
) {
    let sample_rate = config.sample_rate as u32;
    let channels = config.channels as u16;
    let (rng_seed, rng_seed_source) = effective_rng_seed(config, randomize_seed);
    let config = RenderConfig {
        sample_rate: config.sample_rate,
        duration_seconds: config.duration_seconds,
        channels: config.channels,
        rng_seed: Some(rng_seed),
    };

    let samples = match render_file_to_samples(path, &config) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("Render error: {}", e);
            process::exit(1);
        }
    };
    write_seed_out(seed_out, rng_seed, rng_seed_source);
    if (print_seed || randomize_seed) && (!analyze_output || analyze_json) {
        eprintln!("RNG seed: {} ({})", rng_seed, rng_seed_source);
    }
    if analyze_output {
        print_audio_analysis(
            &samples,
            config.channels,
            config.sample_rate,
            rng_seed,
            rng_seed_source,
            analyze_json,
            analyze_json_out,
        );
    }

    if let Err(e) = playback::play_samples(&samples, sample_rate, channels) {
        eprintln!("Playback error: {}", e);
        process::exit(1);
    }
}

fn render_to_wav(
    path: &str,
    output_path: &str,
    config: &RenderConfig,
    randomize_seed: bool,
    print_seed: bool,
    seed_out: Option<&str>,
    analyze_output: bool,
    analyze_json: bool,
    analyze_json_out: Option<&str>,
) {
    let (rng_seed, rng_seed_source) = effective_rng_seed(config, randomize_seed);
    let config = RenderConfig {
        sample_rate: config.sample_rate,
        duration_seconds: config.duration_seconds,
        channels: config.channels,
        rng_seed: Some(rng_seed),
    };
    let samples = match render_file_to_samples(path, &config) {
        Ok(samples) => samples,
        Err(e) => {
            eprintln!("Render error: {}", e);
            process::exit(1);
        }
    };
    write_seed_out(seed_out, rng_seed, rng_seed_source);
    if (print_seed || randomize_seed) && (!analyze_output || analyze_json) {
        eprintln!("RNG seed: {} ({})", rng_seed, rng_seed_source);
    }
    if analyze_output {
        print_audio_analysis(
            &samples,
            config.channels,
            config.sample_rate,
            rng_seed,
            rng_seed_source,
            analyze_json,
            analyze_json_out,
        );
    }
    match write_wav(output_path, &samples, config.sample_rate as u32, config.channels as u16) {
        Ok(()) => {
            // Keep stdout clean for machine-readable analysis mode.
            if analyze_json && analyze_json_out.is_none() {
                eprintln!("Rendered to {}", output_path);
            } else {
                println!("Rendered to {}", output_path);
            }
        }
        Err(e) => {
            eprintln!("WAV write error: {}", e);
            process::exit(1);
        }
    }
}

fn lex_file(source: &str) {
    let mut lexer = Lexer::new(source);

    loop {
        let token = lexer.next_token();
        let is_eof = matches!(token.kind, TokenKind::Eof);

        println!(
            "{:4}:{:<3} {:?}{}{}",
            token.span.start.line,
            token.span.start.column,
            token.kind,
            if token.preceded_by_whitespace { " [pre-ws]" } else { "" },
            if token.followed_by_whitespace { " [post-ws]" } else { "" },
        );

        if is_eof {
            break;
        }
    }
}

fn parse_file(source: &str) {
    let result = Parser::parse(source);

    if result.has_errors() {
        eprintln!("Parse errors:");
        for error in &result.errors {
            eprintln!("  {}", error);
        }
    }

    if let Some(ast) = result.ast {
        println!("Parsed {} items:", ast.items.len());
        for item in &ast.items {
            println!("  {:4}:{:<3} {:?}",
                item.span.start.line,
                item.span.start.column,
                item_summary(&item.node),
            );
        }
    }
}

fn item_summary(item: &lovelace::parser::ast::Item) -> String {
    use lovelace::parser::ast::Item;
    match item {
        Item::Const(c) => format!("const {}", c.name.node),
        Item::Let(l) => format!("let {}", l.name.node),
        Item::Var(v) => format!("var {}", v.name.node),
        Item::Ctx(c) => format!("ctx {}", c.name.node),
        Item::Fn(f) => format!("fn {}", f.name.node),
        Item::Type(t) => format!("type {}", t.name.node),
        Item::Synth(s) => format!("synth {}", s.name.node),
        Item::Instrument(i) => format!("instrument {}", i.name.node),
        Item::Effect(e) => format!("effect {}", e.name.node),
        Item::Pattern(p) => format!("pattern {}", p.name.node),
        Item::Drums(d) => format!("drums {}", d.name.node),
        Item::Track(t) => format!("track {}", t.name.node),
        Item::Section(s) => format!("section {}", s.name.node),
        Item::Song(s) => format!("song {}", s.name.node),
        Item::Piece(p) => format!("piece {}", p.name.node),
        Item::Audio(a) => format!("audio {}", a.name.node),
        Item::Sample(s) => format!("sample {}", s.name.node),
        Item::Duck(_) => "duck".to_string(),
        Item::Bus(b) => format!("bus {}", b.name.node),
        Item::Master(_) => "master".to_string(),
        Item::Import(i) => format!("import from \"{}\"", i.path.node),
        Item::Export(_) => "export".to_string(),
        Item::Expr(_) => "expr".to_string(),
        Item::Error => "error".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_resolve_example_path_by_stem() {
        let path = resolve_example_path("arcology_pulse").expect("example stem should resolve");
        let as_str = path.to_string_lossy();
        assert!(
            as_str.ends_with("examples/electronic/arcology_pulse.lace"),
            "unexpected path: {}",
            as_str
        );
    }

    #[test]
    fn test_resolve_example_path_by_partial_stem() {
        let path = resolve_example_path("helios").expect("partial stem should resolve");
        let as_str = path.to_string_lossy();
        assert!(
            as_str.ends_with("examples/electronic/helios_protocol.lace"),
            "unexpected path: {}",
            as_str
        );
    }

    #[test]
    fn test_resolve_example_path_detects_ambiguity() {
        let err = resolve_example_path("song").expect_err("song stem should be ambiguous");
        assert!(
            err.contains("Ambiguous example"),
            "unexpected error: {}",
            err
        );
    }

    #[test]
    fn test_parse_args_supports_example_flag() {
        let args = vec![
            "lovelace".to_string(),
            "--example".to_string(),
            "helios_protocol".to_string(),
            "--parse".to_string(),
        ];

        let opts = parse_args(&args).expect("parse_args should resolve example flag");
        assert_eq!(opts.mode, Mode::Parse);
        assert!(
            opts.path.ends_with("examples/electronic/helios_protocol.lace"),
            "unexpected resolved path: {}",
            opts.path
        );
    }

    #[test]
    fn test_parse_args_resolves_positional_example_name() {
        let args = vec![
            "lovelace".to_string(),
            "cinder_exchange".to_string(),
            "--parse".to_string(),
        ];
        let opts = parse_args(&args).expect("positional example name should resolve");
        assert_eq!(opts.mode, Mode::Parse);
        assert!(
            opts.path.ends_with("examples/electronic/cinder_exchange.lace"),
            "unexpected resolved path: {}",
            opts.path
        );
    }

    #[test]
    fn test_parse_args_supports_list_examples_query() {
        let args = vec![
            "lovelace".to_string(),
            "--list-examples".to_string(),
            "electronic".to_string(),
        ];
        let opts = parse_args(&args).expect("parse_args should accept list query");
        assert_eq!(opts.mode, Mode::ListExamples);
        assert_eq!(opts.list_query.as_deref(), Some("electronic"));
    }

    #[test]
    fn test_parse_args_supports_analyze_flag() {
        let args = vec![
            "lovelace".to_string(),
            "examples/electronic/arcology_pulse.lace".to_string(),
            "--render".to_string(),
            "--analyze".to_string(),
        ];
        let opts = parse_args(&args).expect("parse_args should accept analyze");
        assert_eq!(opts.mode, Mode::Render);
        assert!(opts.analyze_output);
        assert!(!opts.analyze_json);
        assert!(opts.analyze_json_out.is_none());
    }

    #[test]
    fn test_parse_args_supports_analyze_json_flag() {
        let args = vec![
            "lovelace".to_string(),
            "examples/electronic/arcology_pulse.lace".to_string(),
            "--render".to_string(),
            "--analyze-json".to_string(),
        ];
        let opts = parse_args(&args).expect("parse_args should accept analyze-json");
        assert_eq!(opts.mode, Mode::Render);
        assert!(opts.analyze_output, "analyze-json should imply analyze");
        assert!(opts.analyze_json);
        assert!(opts.analyze_json_out.is_none());
    }

    #[test]
    fn test_parse_args_supports_analyze_json_out_flag() {
        let args = vec![
            "lovelace".to_string(),
            "examples/electronic/arcology_pulse.lace".to_string(),
            "--render".to_string(),
            "--analyze-json-out".to_string(),
            "/tmp/lovelace_stats.json".to_string(),
        ];
        let opts = parse_args(&args).expect("parse_args should accept analyze-json-out");
        assert_eq!(opts.mode, Mode::Render);
        assert!(opts.analyze_output);
        assert!(opts.analyze_json);
        assert_eq!(opts.analyze_json_out.as_deref(), Some("/tmp/lovelace_stats.json"));
    }

    #[test]
    fn test_parse_args_supports_seed_flag() {
        let args = vec![
            "lovelace".to_string(),
            "examples/electronic/arcology_pulse.lace".to_string(),
            "--render".to_string(),
            "--seed".to_string(),
            "123456".to_string(),
        ];
        let opts = parse_args(&args).expect("parse_args should accept --seed");
        assert_eq!(opts.config.rng_seed, Some(123456));
    }

    #[test]
    fn test_parse_args_supports_randomize_seed_flag() {
        let args = vec![
            "lovelace".to_string(),
            "examples/electronic/arcology_pulse.lace".to_string(),
            "--render".to_string(),
            "--randomize-seed".to_string(),
        ];
        let opts = parse_args(&args).expect("parse_args should accept --randomize-seed");
        assert!(opts.randomize_seed);
        assert!(opts.config.rng_seed.is_none());
    }

    #[test]
    fn test_parse_args_supports_seed_out_flag() {
        let args = vec![
            "lovelace".to_string(),
            "examples/electronic/arcology_pulse.lace".to_string(),
            "--render".to_string(),
            "--seed-out".to_string(),
            "/tmp/lovelace_seed.txt".to_string(),
        ];
        let opts = parse_args(&args).expect("parse_args should accept --seed-out");
        assert_eq!(opts.seed_out.as_deref(), Some("/tmp/lovelace_seed.txt"));
    }

    #[test]
    fn test_parse_args_seed_out_requires_path() {
        let args = vec![
            "lovelace".to_string(),
            "examples/electronic/arcology_pulse.lace".to_string(),
            "--render".to_string(),
            "--seed-out".to_string(),
        ];
        match parse_args(&args) {
            Ok(_) => panic!("--seed-out without path should fail"),
            Err(code) => assert_eq!(code, 1),
        }
    }

    #[test]
    fn test_parse_args_rejects_seed_and_randomize_seed_combination() {
        let args = vec![
            "lovelace".to_string(),
            "examples/electronic/arcology_pulse.lace".to_string(),
            "--render".to_string(),
            "--seed".to_string(),
            "123456".to_string(),
            "--randomize-seed".to_string(),
        ];
        match parse_args(&args) {
            Ok(_) => panic!("should reject --seed with --randomize-seed"),
            Err(code) => assert_eq!(code, 1),
        }
    }

    #[test]
    fn test_parse_args_supports_print_seed_flag() {
        let args = vec![
            "lovelace".to_string(),
            "examples/electronic/arcology_pulse.lace".to_string(),
            "--render".to_string(),
            "--print-seed".to_string(),
        ];
        let opts = parse_args(&args).expect("parse_args should accept --print-seed");
        assert!(opts.print_seed);
    }

    #[test]
    fn test_example_matches_query_by_title_or_path() {
        let path = PathBuf::from("examples/electronic/helios_protocol.lace");
        assert!(example_matches_query(&path, "Helios Protocol", Some("helios")));
        assert!(example_matches_query(&path, "Helios Protocol", Some("electronic")));
        assert!(!example_matches_query(&path, "Helios Protocol", Some("jazz")));
    }

    #[test]
    fn test_analyze_audio_reports_clip_count_and_peak() {
        let stats = analyze_audio(&[0.0, 0.5, -1.2, 0.2]);
        assert!((stats.peak - 1.2).abs() < 1e-5, "unexpected peak: {}", stats.peak);
        assert_eq!(stats.clip_samples, 1);
        assert_eq!(stats.silent_samples, 1);
        assert_eq!(stats.total_samples, 4);
        assert!(stats.rms > 0.0);
        assert!(stats.mean_abs > 0.0);
    }

    #[test]
    fn test_analyze_interleaved_audio_reports_per_channel_stats() {
        // Stereo interleaved: ch1 = [1.0, -1.0], ch2 = [0.0, 0.0]
        let samples = [1.0f32, 0.0, -1.0, 0.0];
        let (overall, per_channel) = analyze_interleaved_audio(&samples, 2);

        assert_eq!(overall.total_samples, 4);
        assert_eq!(overall.clip_samples, 2);
        assert!((overall.peak - 1.0).abs() < 1e-9);

        assert_eq!(per_channel.len(), 2);
        assert_eq!(per_channel[0].total_samples, 2);
        assert_eq!(per_channel[0].clip_samples, 2);
        assert!((per_channel[0].rms - 1.0).abs() < 1e-9);

        assert_eq!(per_channel[1].total_samples, 2);
        assert_eq!(per_channel[1].clip_samples, 0);
        assert_eq!(per_channel[1].rms, 0.0);
        assert_eq!(per_channel[1].silent_samples, 2);
    }

    #[test]
    fn test_audio_analysis_to_json_contains_expected_keys() {
        let samples = [1.0f32, 0.0, -1.0, 0.0];
        let (overall, per_channel) = analyze_interleaved_audio(&samples, 2);
        let json = audio_analysis_to_json(&overall, &per_channel, 2, 48000.0, 777, "explicit");
        assert!(json.contains("\"sample_rate\":48000.0"), "json should contain sample_rate: {}", json);
        assert!(json.contains("\"channels\":2"), "json should contain channels: {}", json);
        assert!(json.contains("\"frame_count\":2"), "json should contain frame_count: {}", json);
        assert!(json.contains("\"duration_seconds\":"), "json should contain duration_seconds: {}", json);
        assert!(json.contains("\"rng_seed\":777"), "json should contain rng_seed: {}", json);
        assert!(json.contains("\"rng_seed_source\":\"explicit\""), "json should contain rng_seed_source: {}", json);
        assert!(json.contains("\"overall\""), "json should contain overall section: {}", json);
        assert!(json.contains("\"per_channel\""), "json should contain per_channel section: {}", json);
        assert!(json.contains("\"clip_samples\":2"), "json should include clip count: {}", json);
        assert!(json.contains("\"silent_samples\""), "json should include silence stats: {}", json);
        assert!(json.contains("\"headroom_db\""), "json should include headroom: {}", json);
    }

    #[test]
    fn test_write_seed_out_writes_seed_and_source() {
        let path = "/tmp/lovelace_seed_out_test.txt";
        write_seed_out(Some(path), 4242, "explicit");
        let content = fs::read_to_string(path).expect("seed file should be readable");
        assert_eq!(content, "4242\texplicit\n");
        let _ = fs::remove_file(path);
    }

    #[test]
    fn test_analyze_example_source_counts_bus_and_master() {
        let src = r#"
            pattern p { C4:1 }
            synth S = saw(440hz)
            track t { S plays p }
            section a { t }
            song demo { section s { t } }
            bus fx { inputs: [t] -> compress(ratio: 2, threshold: -10db) }
            master { mix [fx: 0db] }
        "#;

        let meta = analyze_example_source(src);
        assert_eq!(meta.pattern_count, 1);
        assert_eq!(meta.synth_count, 1);
        assert_eq!(meta.track_count, 1);
        assert_eq!(meta.section_count, 1);
        assert_eq!(meta.bus_count, 1);
        assert_eq!(meta.master_count, 1);
    }

    #[test]
    fn test_resolve_example_path_not_found_has_hint() {
        let err = resolve_example_path("not_real_example").expect_err("should fail for unknown example");
        assert!(
            err.contains("--list-examples"),
            "expected hint in error message: {}",
            err
        );
    }
}

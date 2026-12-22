use std::env;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use lovelace::audition::{Audition, Passage};
use lovelace::lexer::{Lexer, TokenKind};
use lovelace::parser::Parser;
use lovelace::playback;
use lovelace::{render_file_to_samples_capped, write_wav, RenderConfig, DEFAULT_RNG_SEED};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Play,
    Lex,
    Parse,
    Render,
    ListExamples,
    DescribeExample,
    ExampleSmoke,
    ExampleSmokeRender,
}

struct CliOptions {
    path: String,
    mode: Mode,
    output_path: String,
    config: RenderConfig,
    include_scheduled_tail: bool,
    audition: Audition,
    loop_playback: bool,
    seed_from_file: bool,
    randomize_seed: bool,
    print_seed: bool,
    seed_out: Option<String>,
    analyze_output: bool,
    analyze_json: bool,
    analyze_json_out: Option<String>,
    describe_path: Option<String>,
    list_query: Option<String>,
    smoke_query: Option<String>,
    smoke_fail_on_clipping: bool,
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
    random_call_count: usize,
    send_count: usize,
}

fn complexity_score(meta: &ExampleMetadata) -> usize {
    // Weighted toward structural complexity over raw line count.
    let structural = meta.pattern_count
        + meta.synth_count * 2
        + meta.track_count * 2
        + meta.section_count * 2
        + meta.bus_count * 2
        + meta.master_count * 3
        + meta.random_call_count
        + meta.send_count;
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
    if args.get(1).map(String::as_str) == Some("analyze") {
        process::exit(run_analyze(&args[2..]));
    }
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
        Mode::Render | Mode::Play => {
            if let Err(error) = run_audio(opts) {
                eprintln!("{error}");
                process::exit(1);
            }
        }
        Mode::ListExamples => list_examples(opts.list_query.as_deref()),
        Mode::DescribeExample => {
            if let Some(path) = &opts.describe_path {
                describe_example(path);
            }
        }
        Mode::ExampleSmoke => smoke_examples(opts.smoke_query.as_deref()),
        Mode::ExampleSmokeRender => smoke_render_examples(
            opts.smoke_query.as_deref(),
            &opts.config,
            opts.seed_from_file,
            opts.randomize_seed,
            opts.print_seed,
            opts.seed_out.as_deref(),
            opts.smoke_fail_on_clipping,
        ),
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
         or:    {binary} analyze <song.lace | file.wav> [analysis options] (see {binary} analyze --help)\n\
         or:    {binary} --example <name|path> [--lex | --parse | --render] [options]\n\
         Options:\n\
         --output <path.wav>     Output path for --render (default: output.wav)\n\
         --duration <seconds>    Max render/play duration in seconds (default: 3.0)\n\
         --range <start..end>    Zero-based passage, e.g. 12bars..16bars, 8beats..6s\n\
         --section <name>        First occurrence of a named song section\n\
         --solo <track|group>    Hear only these tracks or groups (repeatable)\n\
         --mute <track|group>    Exclude a track or group (repeatable, wins over solo)\n\
         --loop                  Repeat playback and reload the score on save (Ctrl+C to stop)\n\
         --full-song             Ignore --duration cap and include full scheduled song tail\n\
         --sample-rate <hz>      Sample rate (default: 44100)\n\
         --channels <n>          Channel count (default: 2)\n\
         --seed <u64>            Set RNG seed for deterministic random() output\n\
         --seed-in <path>        Read RNG seed from file generated by --seed-out\n\
         --randomize-seed        Use a fresh RNG seed for this run (prints seed)\n\
         --print-seed            Print effective RNG seed used for this run\n\
         --seed-out <path>       Write effective RNG seed to file\n\
         --analyze               Print the mix analysis report (as `analyze` does)\n\
         --analyze-json          Print the mix analysis report as JSON\n\
         --analyze-json-out <p>  Write the mix analysis JSON to path <p>\n\
         --list-examples [query] List available .lace examples (optional filter)\n\
         --describe-example <p>  Print quick metadata for one example\n\
         --example-smoke [query] Compile-smoke examples (parse/resolve/compile)\n\
         --example-smoke-render [query] Render-smoke examples (short, no output files)\n\
         --fail-on-clipping      With --example-smoke-render: fail if clipping is detected\n\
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

fn example_smoke_skip_reason(path: &Path) -> Option<&'static str> {
    match path.to_string_lossy().as_ref() {
        // Legacy showcase retained for reference; it predates current parser syntax.
        "examples/electronic/track.lace" => Some("legacy syntax example"),
        _ => None,
    }
}

fn example_render_skip_reason(path: &Path) -> Option<&'static str> {
    // The two built-in instruments and the premixed River work on a fresh checkout.
    // A partial or corrupt installation should still fail the render check.
    if path.parent() == Some(Path::new("examples/voice"))
        && matches!(
            path.file_stem().and_then(|s| s.to_str()),
            Some(
                "all-night" | "can-you-hear-me" | "glass" | "river"
                    | "in-a-dream" | "four-colours" | "last-train"
                    | "a-little-longer" | "home" | "long-way-round" | "just-like-that"
            )
        )
        && lovelace_vocal::synthesis::voice_pack_dir().is_ok_and(|dir| !dir.exists())
    {
        return Some("optional voice pack absent, run uv run scripts/install_voices.py");
    }
    example_smoke_skip_reason(path)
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

    println!("Available examples (path | lines | patt/syn/trk/sec/bus/mst/rnd/send | complexity | title):");
    let mut shown = 0usize;
    for path in files {
        match read_example_metadata(&path) {
            Ok(meta) => {
                if !example_matches_query(&path, &meta.title, query) {
                    continue;
                }
                let complexity = complexity_score(&meta);
                println!(
                    "  {:<52} {:>4}L  {:>2}/{:>2}/{:>2}/{:>2}/{:>2}/{:>2}/{:>2}/{:>2}  {:>3} {:<6}  {}",
                    path.display(),
                    meta.line_count,
                    meta.pattern_count,
                    meta.synth_count,
                    meta.track_count,
                    meta.section_count,
                    meta.bus_count,
                    meta.master_count,
                    meta.random_call_count,
                    meta.send_count,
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
    println!("Random calls: {}", metadata.random_call_count);
    println!("Send routes: {}", metadata.send_count);
    println!(
        "Seed-reactive: {}",
        if metadata.random_call_count > 0 { "yes" } else { "no" }
    );
    let complexity = complexity_score(&metadata);
    println!("Complexity: {} ({})", complexity_label(complexity), complexity);
}

fn smoke_examples(query: Option<&str>) {
    let started_all = Instant::now();
    let root = Path::new("examples");
    let mut files = Vec::new();
    if let Err(e) = collect_lace_files(root, &mut files) {
        eprintln!("Error reading examples: {}", e);
        process::exit(1);
    }
    files.sort();

    if files.is_empty() {
        eprintln!("No .lace examples found under {}", root.display());
        process::exit(1);
    }

    let mut selected = Vec::new();
    for path in files {
        match read_example_metadata(&path) {
            Ok(meta) => {
                if example_matches_query(&path, &meta.title, query) {
                    selected.push(path);
                }
            }
            Err(err) => {
                eprintln!("Skipping unreadable example {}: {}", path.display(), err);
            }
        }
    }

    if selected.is_empty() {
        if let Some(q) = query {
            eprintln!("No examples matched query: {}", q);
        } else {
            eprintln!("No readable examples found.");
        }
        process::exit(1);
    }

    println!("Example compile smoke: {} examples", selected.len());

    let total_examples = selected.len();
    let mut skipped = 0usize;
    let mut slowest: Option<(PathBuf, f64)> = None;
    let mut failures = Vec::new();
    for path in selected {
        if let Some(reason) = example_smoke_skip_reason(&path) {
            println!("  [skip] {:<56} [{}]", path.display(), reason);
            skipped += 1;
            continue;
        }

        let started = Instant::now();
        let source = match fs::read_to_string(&path) {
            Ok(source) => source,
            Err(err) => {
                failures.push(format!("{}: read error: {}", path.display(), err));
                let elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;
                update_slowest_example(&mut slowest, &path, elapsed_ms);
                println!("  [fail] {:<56} ({:.1} ms)", path.display(), elapsed_ms);
                continue;
            }
        };

        let parse_result = Parser::parse(&source);
        if !parse_result.errors.is_empty() {
            let joined = parse_result
                .errors
                .iter()
                .map(|e| format!("{}", e))
                .collect::<Vec<_>>()
                .join("; ");
            failures.push(format!("{}: parser error: {}", path.display(), joined));
            let elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;
            update_slowest_example(&mut slowest, &path, elapsed_ms);
            println!("  [fail] {:<56} ({:.1} ms)", path.display(), elapsed_ms);
            continue;
        }

        let ast = match parse_result.ast {
            Some(ast) => ast,
            None => {
                failures.push(format!("{}: parser error: failed to parse program", path.display()));
                let elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;
                update_slowest_example(&mut slowest, &path, elapsed_ms);
                println!("  [fail] {:<56} ({:.1} ms)", path.display(), elapsed_ms);
                continue;
            }
        };

        let base_path = path.parent().unwrap_or(Path::new(".")).to_path_buf();
        let mut lower_ctx = lovelace::hir::lower::LowerCtx::with_module_loader(base_path);
        let hir_program = match lower_ctx.lower_program(&ast) {
            Ok(program) => program,
            Err(errs) => {
                let joined = errs
                    .iter()
                    .map(|e| format!("{}", e))
                    .collect::<Vec<_>>()
                    .join("; ");
                failures.push(format!("{}: resolve error: {}", path.display(), joined));
                let elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;
                update_slowest_example(&mut slowest, &path, elapsed_ms);
                println!("  [fail] {:<56} ({:.1} ms)", path.display(), elapsed_ms);
                continue;
            }
        };

        if let Err(err) = lovelace::compile(&hir_program) {
            failures.push(format!("{}: compile error: {}", path.display(), err));
            let elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;
            update_slowest_example(&mut slowest, &path, elapsed_ms);
            println!("  [fail] {:<56} ({:.1} ms)", path.display(), elapsed_ms);
            continue;
        }

        let elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;
        update_slowest_example(&mut slowest, &path, elapsed_ms);
        println!(
            "  [ok]   {:<56} ({:.1} ms)",
            path.display(),
            elapsed_ms
        );
    }

    let total_elapsed_ms = started_all.elapsed().as_secs_f64() * 1000.0;
    if let Some((path, elapsed_ms)) = &slowest {
        println!(
            "Timing: total {:.1} ms, slowest {} ({:.1} ms).",
            total_elapsed_ms,
            path.display(),
            elapsed_ms
        );
    }

    if failures.is_empty() {
        let passed = total_examples.saturating_sub(skipped);
        println!(
            "Compile smoke passed: {} ok, {} skipped, {} total.",
            passed,
            skipped,
            total_examples
        );
    } else {
        let passed = total_examples.saturating_sub(skipped + failures.len());
        eprintln!(
            "Compile smoke failed: {} failed, {} ok, {} skipped, {} total.",
            failures.len(),
            passed,
            skipped,
            total_examples
        );
        for failure in failures {
            eprintln!("  - {}", failure);
        }
        process::exit(1);
    }
}

const EXAMPLE_SMOKE_RENDER_MAX_DURATION_SECONDS: f64 = 0.35;
const EXAMPLE_SMOKE_CLIP_THRESHOLD: f32 = 1.0;

fn update_slowest_example(slowest: &mut Option<(PathBuf, f64)>, path: &Path, elapsed_ms: f64) {
    let should_update = match slowest {
        Some((_, current)) => elapsed_ms > *current,
        None => true,
    };
    if should_update {
        *slowest = Some((path.to_path_buf(), elapsed_ms));
    }
}

fn peak_and_clip_count(samples: &[f32]) -> (f32, usize) {
    samples.iter().fold((0.0f32, 0usize), |(peak, clips), &sample| {
        let abs = sample.abs();
        (
            peak.max(abs),
            clips + usize::from(abs >= EXAMPLE_SMOKE_CLIP_THRESHOLD),
        )
    })
}

fn smoke_render_examples(
    query: Option<&str>,
    config: &RenderConfig,
    seed_from_file: bool,
    randomize_seed: bool,
    print_seed: bool,
    seed_out: Option<&str>,
    fail_on_clipping: bool,
) {
    let started_all = Instant::now();
    let root = Path::new("examples");
    let mut files = Vec::new();
    if let Err(e) = collect_lace_files(root, &mut files) {
        eprintln!("Error reading examples: {}", e);
        process::exit(1);
    }
    files.sort();

    if files.is_empty() {
        eprintln!("No .lace examples found under {}", root.display());
        process::exit(1);
    }

    let mut selected = Vec::new();
    for path in files {
        match read_example_metadata(&path) {
            Ok(meta) => {
                if example_matches_query(&path, &meta.title, query) {
                    selected.push(path);
                }
            }
            Err(err) => {
                eprintln!("Skipping unreadable example {}: {}", path.display(), err);
            }
        }
    }

    if selected.is_empty() {
        if let Some(q) = query {
            eprintln!("No examples matched query: {}", q);
        } else {
            eprintln!("No readable examples found.");
        }
        process::exit(1);
    }

    let capped_duration = config.duration_seconds.min(EXAMPLE_SMOKE_RENDER_MAX_DURATION_SECONDS);
    let (rng_seed, rng_seed_source) = effective_rng_seed(config, seed_from_file, randomize_seed);
    let smoke_config = RenderConfig {
        sample_rate: config.sample_rate,
        duration_seconds: capped_duration,
        channels: config.channels,
        rng_seed: Some(rng_seed),
    };

    write_seed_out(seed_out, rng_seed, rng_seed_source);
    if print_seed || randomize_seed {
        eprintln!("RNG seed: {} ({})", rng_seed, rng_seed_source);
    }

    println!(
        "Example render smoke: {} examples, {:.3}s, {:.0} Hz, {} channels",
        selected.len(),
        smoke_config.duration_seconds,
        smoke_config.sample_rate,
        smoke_config.channels
    );

    let total_examples = selected.len();
    let mut skipped = 0usize;
    let mut clipped_examples = 0usize;
    let mut clipped_samples = 0usize;
    let mut slowest: Option<(PathBuf, f64)> = None;
    let mut failures = Vec::new();
    for path in selected {
        if let Some(reason) = example_render_skip_reason(&path) {
            println!("  [skip] {:<56} [{}]", path.display(), reason);
            skipped += 1;
            continue;
        }

        let started = Instant::now();
        match render_file_to_samples_capped(&path, &smoke_config) {
            Ok(samples) => {
                let frames = if smoke_config.channels > 0 {
                    samples.len() / smoke_config.channels
                } else {
                    0
                };
                let (peak, clip_count) = peak_and_clip_count(&samples);
                if clip_count > 0 {
                    clipped_examples += 1;
                    clipped_samples += clip_count;
                }
                let elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;
                update_slowest_example(&mut slowest, &path, elapsed_ms);
                println!(
                    "  [ok]   {:<56} {:>7} frames, peak {:>6.3}, clips {:>5} ({:.1} ms)",
                    path.display(),
                    frames,
                    peak,
                    clip_count,
                    elapsed_ms
                );
            }
            Err(err) => {
                let elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;
                update_slowest_example(&mut slowest, &path, elapsed_ms);
                println!("  [fail] {:<56} ({:.1} ms)", path.display(), elapsed_ms);
                failures.push(format!("{}: {}", path.display(), err));
            }
        }
    }

    let total_elapsed_ms = started_all.elapsed().as_secs_f64() * 1000.0;
    if let Some((path, elapsed_ms)) = &slowest {
        println!(
            "Timing: total {:.1} ms, slowest {} ({:.1} ms).",
            total_elapsed_ms,
            path.display(),
            elapsed_ms
        );
    }

    let clipping_failed = fail_on_clipping && clipped_samples > 0;
    if failures.is_empty() && !clipping_failed {
        let passed = total_examples.saturating_sub(skipped);
        println!(
            "Render smoke passed: {} ok, {} skipped, {} total ({} clipped examples, {} clipped samples).",
            passed,
            skipped,
            total_examples,
            clipped_examples,
            clipped_samples
        );
    } else {
        let passed = total_examples.saturating_sub(skipped + failures.len());
        eprintln!(
            "Render smoke failed: {} failed, {} ok, {} skipped, {} total ({} clipped examples, {} clipped samples).",
            failures.len(),
            passed,
            skipped,
            total_examples,
            clipped_examples,
            clipped_samples
        );
        if clipping_failed {
            eprintln!(
                "  - clipping gate triggered (--fail-on-clipping): {} clipped samples detected",
                clipped_samples
            );
        }
        for failure in failures {
            eprintln!("  - {}", failure);
        }
        process::exit(1);
    }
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
        random_call_count: source
            .matches("random(")
            .count()
            + source.matches("randomInt(").count()
            + source.matches("randomChoice(").count(),
        send_count: source
            .lines()
            .filter(|l| l.trim_start().starts_with("send("))
            .count(),
    }
}

fn parse_f64_flag(flag: &str, value: &str) -> Result<f64, String> {
    let parsed = value.parse::<f64>().map_err(|_| format!("{flag} expects a number, got '{value}'"))?;
    if !parsed.is_finite() || parsed <= 0.0 {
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

fn parse_seed_file(path: &str) -> Result<u64, String> {
    let contents = fs::read_to_string(path)
        .map_err(|e| format!("--seed-in failed to read '{}': {}", path, e))?;
    let token = contents
        .split_whitespace()
        .next()
        .ok_or_else(|| format!("--seed-in file '{}' is empty", path))?;
    token
        .parse::<u64>()
        .map_err(|_| format!("--seed-in file '{}' does not start with a valid u64 seed", path))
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
            include_scheduled_tail: false,
            audition: Audition::default(),
            loop_playback: false,
            seed_from_file: false,
            randomize_seed: false,
            print_seed: false,
            seed_out: None,
            analyze_output: false,
            analyze_json: false,
            analyze_json_out: None,
            describe_path: None,
            list_query,
            smoke_query: None,
            smoke_fail_on_clipping: false,
        });
    }
    if args.len() == 3 && args[1] == "--describe-example" {
        return Ok(CliOptions {
            path: String::new(),
            mode: Mode::DescribeExample,
            output_path: "output.wav".to_string(),
            config: default_config(),
            include_scheduled_tail: false,
            audition: Audition::default(),
            loop_playback: false,
            seed_from_file: false,
            randomize_seed: false,
            print_seed: false,
            seed_out: None,
            analyze_output: false,
            analyze_json: false,
            analyze_json_out: None,
            describe_path: Some(args[2].clone()),
            list_query: None,
            smoke_query: None,
            smoke_fail_on_clipping: false,
        });
    }

    if args.len() < 2 || args[1] == "--help" || args[1] == "-h" {
        print_usage(binary);
        return Err(0);
    }

    let mut smoke_query: Option<String> = None;
    let (path, mut i, mut mode) = if args[1] == "--example-smoke" {
        let mut idx = 2;
        if idx < args.len() && !args[idx].starts_with('-') {
            smoke_query = Some(args[idx].clone());
            idx += 1;
        }
        (String::new(), idx, Mode::ExampleSmoke)
    } else if args[1] == "--example-smoke-render" {
        let mut idx = 2;
        if idx < args.len() && !args[idx].starts_with('-') {
            smoke_query = Some(args[idx].clone());
            idx += 1;
        }
        (String::new(), idx, Mode::ExampleSmokeRender)
    } else if args[1] == "--example" {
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
        (resolved.display().to_string(), 3, Mode::Play)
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
        (path, 2, Mode::Play)
    };
    let mut output_path = "output.wav".to_string();
    let mut config = default_config();
    let mut include_scheduled_tail = false;
    let mut explicit_duration = false;
    let mut audition = Audition::default();
    let mut loop_playback = false;
    let mut seed_from_file = false;
    let mut randomize_seed = false;
    let mut explicit_seed_flag = false;
    let mut print_seed = false;
    let mut seed_out: Option<String> = None;
    let mut analyze_output = false;
    let mut analyze_json = false;
    let mut analyze_json_out: Option<String> = None;
    let mut smoke_fail_on_clipping = false;

    while i < args.len() {
        match args[i].as_str() {
            "--lex" => {
                if matches!(mode, Mode::ExampleSmoke | Mode::ExampleSmokeRender) {
                    eprintln!("--lex cannot be combined with --example-smoke* modes");
                    return Err(1);
                }
                mode = Mode::Lex;
            }
            "--parse" => {
                if matches!(mode, Mode::ExampleSmoke | Mode::ExampleSmokeRender) {
                    eprintln!("--parse cannot be combined with --example-smoke* modes");
                    return Err(1);
                }
                mode = Mode::Parse;
            }
            "--render" => {
                if matches!(mode, Mode::ExampleSmoke | Mode::ExampleSmokeRender) {
                    eprintln!("--render cannot be combined with --example-smoke* modes");
                    return Err(1);
                }
                mode = Mode::Render;
                if i + 1 < args.len() && !args[i + 1].starts_with('-') {
                    output_path = args[i + 1].clone();
                    i += 1;
                }
            }
            "--output" => {
                if matches!(mode, Mode::ExampleSmoke | Mode::ExampleSmokeRender) {
                    eprintln!("--output is not supported with --example-smoke* modes");
                    return Err(1);
                }
                i += 1;
                if i >= args.len() {
                    eprintln!("--output expects a file path");
                    return Err(1);
                }
                output_path = args[i].clone();
            }
            "--loop" => loop_playback = true,
            option @ ("--range" | "--section" | "--solo" | "--mute") => {
                i += 1;
                let Some(value) = args.get(i).filter(|v| !v.is_empty() && !v.starts_with('-')) else {
                    eprintln!("{option} expects a value");
                    return Err(1);
                };
                match option {
                    "--solo" => audition.solo.push(value.clone()),
                    "--mute" => audition.mute.push(value.clone()),
                    _ if audition.passage.is_some() => {
                        eprintln!("Choose one passage with either --range or --section");
                        return Err(1);
                    }
                    "--section" => audition.passage = Some(Passage::Section(value.clone())),
                    _ => {
                        audition.passage = Some(value.parse().map_err(|error: String| {
                            eprintln!("Invalid --range: {error}");
                            1
                        })?);
                    }
                }
            }
            "--duration" => {
                explicit_duration = true;
                if mode == Mode::ExampleSmoke {
                    eprintln!("--duration is not supported with --example-smoke");
                    return Err(1);
                }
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
            "--full-song" => {
                if matches!(mode, Mode::ExampleSmoke | Mode::ExampleSmokeRender) {
                    eprintln!("--full-song is not supported with --example-smoke* modes");
                    return Err(1);
                }
                include_scheduled_tail = true;
            }
            "--sample-rate" => {
                if mode == Mode::ExampleSmoke {
                    eprintln!("--sample-rate is not supported with --example-smoke");
                    return Err(1);
                }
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
                if mode == Mode::ExampleSmoke {
                    eprintln!("--channels is not supported with --example-smoke");
                    return Err(1);
                }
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
                if mode == Mode::ExampleSmoke {
                    eprintln!("--seed is not supported with --example-smoke");
                    return Err(1);
                }
                if seed_from_file {
                    eprintln!("--seed and --seed-in are mutually exclusive");
                    return Err(1);
                }
                i += 1;
                if i >= args.len() {
                    eprintln!("--seed expects an unsigned integer");
                    return Err(1);
                }
                match parse_u64_flag("--seed", &args[i]) {
                    Ok(v) => {
                        config.rng_seed = Some(v);
                        explicit_seed_flag = true;
                    }
                    Err(e) => {
                        eprintln!("{e}");
                        return Err(1);
                    }
                }
            }
            "--seed-in" => {
                if mode == Mode::ExampleSmoke {
                    eprintln!("--seed-in is not supported with --example-smoke");
                    return Err(1);
                }
                if explicit_seed_flag {
                    eprintln!("--seed and --seed-in are mutually exclusive");
                    return Err(1);
                }
                i += 1;
                if i >= args.len() {
                    eprintln!("--seed-in expects a file path");
                    return Err(1);
                }
                match parse_seed_file(&args[i]) {
                    Ok(v) => {
                        config.rng_seed = Some(v);
                        seed_from_file = true;
                    }
                    Err(e) => {
                        eprintln!("{e}");
                        return Err(1);
                    }
                }
            }
            "--randomize-seed" => {
                if mode == Mode::ExampleSmoke {
                    eprintln!("--randomize-seed is not supported with --example-smoke");
                    return Err(1);
                }
                randomize_seed = true;
            }
            "--print-seed" => {
                if mode == Mode::ExampleSmoke {
                    eprintln!("--print-seed is not supported with --example-smoke");
                    return Err(1);
                }
                print_seed = true;
            }
            "--seed-out" => {
                if mode == Mode::ExampleSmoke {
                    eprintln!("--seed-out is not supported with --example-smoke");
                    return Err(1);
                }
                i += 1;
                if i >= args.len() {
                    eprintln!("--seed-out expects a file path");
                    return Err(1);
                }
                seed_out = Some(args[i].clone());
            }
            "--analyze" => {
                if matches!(mode, Mode::ExampleSmoke | Mode::ExampleSmokeRender) {
                    eprintln!("--analyze is not supported with --example-smoke* modes");
                    return Err(1);
                }
                analyze_output = true;
            }
            "--analyze-json" => {
                if matches!(mode, Mode::ExampleSmoke | Mode::ExampleSmokeRender) {
                    eprintln!("--analyze-json is not supported with --example-smoke* modes");
                    return Err(1);
                }
                analyze_output = true;
                analyze_json = true;
            }
            "--analyze-json-out" => {
                if matches!(mode, Mode::ExampleSmoke | Mode::ExampleSmokeRender) {
                    eprintln!("--analyze-json-out is not supported with --example-smoke* modes");
                    return Err(1);
                }
                i += 1;
                if i >= args.len() {
                    eprintln!("--analyze-json-out expects a file path");
                    return Err(1);
                }
                analyze_output = true;
                analyze_json = true;
                analyze_json_out = Some(args[i].clone());
            }
            "--fail-on-clipping" => {
                if mode != Mode::ExampleSmokeRender {
                    eprintln!("--fail-on-clipping is only supported with --example-smoke-render");
                    return Err(1);
                }
                smoke_fail_on_clipping = true;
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

    if audition != Audition::default() && !matches!(mode, Mode::Play | Mode::Render) {
        eprintln!("--range, --section, --solo and --mute apply only to playback and --render");
        return Err(1);
    }
    if audition.passage.is_some() && (include_scheduled_tail || explicit_duration) {
        eprintln!("--range and --section already set the duration. Omit --duration and --full-song");
        return Err(1);
    }
    if loop_playback && (mode != Mode::Play || analyze_output) {
        eprintln!("--loop requires playback without analysis");
        return Err(1);
    }
    if randomize_seed && config.rng_seed.is_some() {
        eprintln!("--randomize-seed cannot be combined with --seed or --seed-in");
        return Err(1);
    }

    Ok(CliOptions {
        path,
        mode,
        output_path,
        config,
        include_scheduled_tail,
        audition,
        loop_playback,
        seed_from_file,
        randomize_seed,
        print_seed,
        seed_out,
        analyze_output,
        analyze_json,
        analyze_json_out,
        describe_path: None,
        list_query: None,
        smoke_query,
        smoke_fail_on_clipping,
    })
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

fn effective_rng_seed(
    config: &RenderConfig,
    seed_from_file: bool,
    randomize_seed: bool,
) -> (u64, &'static str) {
    if let Some(seed) = config.rng_seed {
        if seed_from_file {
            (seed, "seed_file")
        } else {
            (seed, "explicit")
        }
    } else if randomize_seed {
        (random_u64_seed(), "randomized")
    } else {
        (DEFAULT_RNG_SEED, "default")
    }
}

/// The mix analysis report of rendered samples. See `lovelace::analysis`.
fn analysis_report(samples: &[f32], channels: usize, sample_rate: f64) -> lovelace::analysis::Report {
    let audio = lovelace::analysis::Audio::new(samples, channels, sample_rate as u32);
    lovelace::analysis::analyze(&lovelace::analysis::Input::mix(audio), &lovelace::analysis::Options::default())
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
    let report = analysis_report(samples, channels, sample_rate);
    if as_json {
        let json = serde_json::to_string(&report).expect("the report serialises");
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
    print!("{}", lovelace::analysis::text::render(&report, &format!("Render (RNG seed {rng_seed}, {rng_seed_source})")));
}

/// `lovelace analyze`: returns the process exit code.
fn run_analyze(args: &[String]) -> i32 {
    lovelace::analysis::cli::run(args)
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

fn run_audio(opts: CliOptions) -> Result<(), String> {
    let (seed, seed_source) =
        effective_rng_seed(&opts.config, opts.seed_from_file, opts.randomize_seed);
    let config = RenderConfig {
        rng_seed: Some(seed),
        ..opts.config
    };
    let path = Path::new(&opts.path);
    let sample_rate = config.sample_rate as u32;
    let channels = config.channels as u16;
    let include_tail = opts.include_scheduled_tail;

    if (opts.print_seed || opts.randomize_seed) && (!opts.analyze_output || opts.analyze_json) {
        eprintln!("RNG seed: {seed} ({seed_source})");
    }

    if opts.mode == Mode::Play {
        write_seed_out(opts.seed_out.as_deref(), seed, seed_source);
        if opts.loop_playback {
            eprintln!("Looping {}. Save to update on a loop boundary, Ctrl+C to stop.", path.display());
            return playback::play_loop(path, sample_rate, channels, || {
                opts.audition
                    .render_file(path, &config, include_tail)
                    .map_err(|e| e.to_string())
            })
            .map_err(|e| format!("Playback error: {e}"));
        }
        if !opts.analyze_output {
            return stream_playback(path, &config, &opts.audition, include_tail);
        }
    }

    let samples = opts.audition
        .render_file(path, &config, include_tail)
        .map_err(|e| format!("Render error: {e}"))?;
    if opts.mode == Mode::Render {
        write_seed_out(opts.seed_out.as_deref(), seed, seed_source);
    }
    if opts.analyze_output {
        print_audio_analysis(
            &samples,
            config.channels,
            config.sample_rate,
            seed,
            seed_source,
            opts.analyze_json,
            opts.analyze_json_out.as_deref(),
        );
    }
    if opts.mode == Mode::Play {
        return playback::play_samples(&samples, sample_rate, channels)
            .map_err(|e| format!("Playback error: {e}"));
    }

    write_wav(&opts.output_path, &samples, sample_rate, channels)
        .map_err(|e| format!("WAV write error: {e}"))?;
    if opts.analyze_json && opts.analyze_json_out.is_none() {
        eprintln!("Rendered to {}", opts.output_path);
    } else {
        println!("Rendered to {}", opts.output_path);
    }
    Ok(())
}

/// Start playback as soon as the first selected block is ready.
fn stream_playback(
    path: &Path,
    config: &RenderConfig,
    audition: &Audition,
    include_tail: bool,
) -> Result<(), String> {
    let (tx, rx) = std::sync::mpsc::sync_channel(32);
    std::thread::scope(|scope| {
        let producer = scope.spawn(move || {
            audition
                .render_file_to_blocks(path, config, include_tail, |block| {
                    tx.send(block.to_vec()).is_ok()
                })
                .map_err(|e| format!("Render error: {e}"))
        });
        let playback =
            playback::play_streamed_samples(rx, config.sample_rate as u32, config.channels as u16);
        producer.join().map_err(|_| "Render worker panicked")??;
        playback.map_err(|e| format!("Playback error: {e}"))
    })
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
        Item::Group(g) => format!("group {}", g.name.node),
        Item::Marker(m) => format!("marker \"{}\"", m.name.node),
        Item::SectionRange(s) => format!("section \"{}\"", s.name.node),
        Item::Change(c) => match c.kind {
            lovelace::parser::ast::ChangeKind::Tempo => "tempo change".to_string(),
            lovelace::parser::ast::ChangeKind::Time => "time change".to_string(),
        },
        Item::Import(i) => format!("import from \"{}\"", i.path.node),
        Item::Export(_) => "export".to_string(),
        Item::Expr(_) => "expr".to_string(),
        Item::Assign(_) => "assign".to_string(),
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
    fn test_resolve_example_path_for_complex_production() {
        let path = resolve_example_path("complex_production")
            .expect("complex production example stem should resolve");
        let as_str = path.to_string_lossy();
        assert!(
            as_str.ends_with("examples/pop_song/complex_production.lace"),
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
    fn audition_flags_combine_with_playback_and_rendering() {
        let parse = |args: &str| {
            let args = format!("lovelace song.lace {args}");
            parse_args(&args.split_whitespace().map(str::to_string).collect::<Vec<_>>())
        };
        let opts = parse("--range 2bars..4bars --solo bell --solo bass --mute low --loop").unwrap();
        assert!(opts.loop_playback);
        assert_eq!(opts.audition.solo, ["bell", "bass"]);
        assert_eq!(opts.audition.mute, ["low"]);
        assert_eq!(opts.audition.passage, Some("2bars..4bars".parse().unwrap()));

        let opts = parse("--section verse --render --analyze").unwrap();
        assert_eq!(opts.audition.passage, Some(Passage::Section("verse".into())));
        for flags in [
            "--range 0..1 --duration 3",
            "--full-song --section intro",
            "--range 1..2 --section verse",
            "--loop --render",
            "--loop --analyze",
            "--parse --mute bass",
            "--solo --render",
            "--range 1bars",
        ] {
            assert!(parse(flags).is_err(), "{flags}");
        }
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
    fn test_parse_args_supports_example_smoke_without_query() {
        let args = vec![
            "lovelace".to_string(),
            "--example-smoke".to_string(),
        ];
        let opts = parse_args(&args).expect("parse_args should accept example smoke");
        assert_eq!(opts.mode, Mode::ExampleSmoke);
        assert!(opts.smoke_query.is_none());
    }

    #[test]
    fn test_parse_args_supports_example_smoke_query() {
        let args = vec![
            "lovelace".to_string(),
            "--example-smoke".to_string(),
            "electronic".to_string(),
        ];
        let opts = parse_args(&args).expect("parse_args should accept smoke query");
        assert_eq!(opts.mode, Mode::ExampleSmoke);
        assert_eq!(opts.smoke_query.as_deref(), Some("electronic"));
    }

    #[test]
    fn test_parse_args_supports_example_smoke_render_with_duration() {
        let args = vec![
            "lovelace".to_string(),
            "--example-smoke-render".to_string(),
            "electronic".to_string(),
            "--duration".to_string(),
            "0.2".to_string(),
            "--seed".to_string(),
            "4242".to_string(),
        ];
        let opts = parse_args(&args).expect("parse_args should accept render smoke options");
        assert_eq!(opts.mode, Mode::ExampleSmokeRender);
        assert_eq!(opts.smoke_query.as_deref(), Some("electronic"));
        assert!((opts.config.duration_seconds - 0.2).abs() < 1e-9);
        assert_eq!(opts.config.rng_seed, Some(4242));
    }

    #[test]
    fn test_parse_args_supports_fail_on_clipping_with_render_smoke() {
        let args = vec![
            "lovelace".to_string(),
            "--example-smoke-render".to_string(),
            "electronic".to_string(),
            "--fail-on-clipping".to_string(),
        ];
        let opts = parse_args(&args).expect("parse_args should accept fail-on-clipping");
        assert_eq!(opts.mode, Mode::ExampleSmokeRender);
        assert_eq!(opts.smoke_query.as_deref(), Some("electronic"));
        assert!(opts.smoke_fail_on_clipping);
    }

    #[test]
    fn test_parse_args_rejects_fail_on_clipping_with_example_smoke() {
        let args = vec![
            "lovelace".to_string(),
            "--example-smoke".to_string(),
            "--fail-on-clipping".to_string(),
        ];
        match parse_args(&args) {
            Ok(_) => panic!("--fail-on-clipping should be rejected with --example-smoke"),
            Err(code) => assert_eq!(code, 1),
        }
    }

    #[test]
    fn test_peak_and_clip_count_detects_clipping() {
        let (peak, clip_count) = peak_and_clip_count(&[-0.1, 0.9, -1.0, 1.2, 0.3]);
        assert!((peak - 1.2).abs() < 1e-6);
        assert_eq!(clip_count, 2);
    }

    #[test]
    fn test_parse_args_rejects_render_with_example_smoke() {
        let args = vec![
            "lovelace".to_string(),
            "--example-smoke".to_string(),
            "--render".to_string(),
        ];
        match parse_args(&args) {
            Ok(_) => panic!("--render should be rejected with --example-smoke"),
            Err(code) => assert_eq!(code, 1),
        }
    }

    #[test]
    fn test_parse_args_rejects_render_with_example_smoke_render() {
        let args = vec![
            "lovelace".to_string(),
            "--example-smoke-render".to_string(),
            "--render".to_string(),
        ];
        match parse_args(&args) {
            Ok(_) => panic!("--render should be rejected with --example-smoke-render"),
            Err(code) => assert_eq!(code, 1),
        }
    }

    #[test]
    fn test_parse_args_rejects_duration_with_example_smoke() {
        let args = vec![
            "lovelace".to_string(),
            "--example-smoke".to_string(),
            "--duration".to_string(),
            "0.2".to_string(),
        ];
        match parse_args(&args) {
            Ok(_) => panic!("--duration should be rejected with --example-smoke"),
            Err(code) => assert_eq!(code, 1),
        }
    }

    #[test]
    fn test_parse_args_defaults_to_duration_capped_render() {
        let args = vec![
            "lovelace".to_string(),
            "examples/scary_monsters/song.lace".to_string(),
        ];
        let opts = parse_args(&args).expect("parse_args should accept positional file");
        assert_eq!(opts.mode, Mode::Play);
        assert!(
            !opts.include_scheduled_tail,
            "full scheduled tail should be opt-in via --full-song"
        );
    }

    #[test]
    fn test_parse_args_supports_full_song_flag() {
        let args = vec![
            "lovelace".to_string(),
            "examples/scary_monsters/song.lace".to_string(),
            "--full-song".to_string(),
        ];
        let opts = parse_args(&args).expect("parse_args should accept --full-song");
        assert_eq!(opts.mode, Mode::Play);
        assert!(opts.include_scheduled_tail);
    }

    #[test]
    fn test_parse_args_rejects_full_song_with_example_smoke_render() {
        let args = vec![
            "lovelace".to_string(),
            "--example-smoke-render".to_string(),
            "--full-song".to_string(),
        ];
        match parse_args(&args) {
            Ok(_) => panic!("--full-song should be rejected with --example-smoke-render"),
            Err(code) => assert_eq!(code, 1),
        }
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
    fn test_parse_args_supports_seed_in_flag() {
        let path = "/tmp/lovelace_seed_in_test.txt";
        fs::write(path, "2468\trandomized\n").expect("seed file should be writable");
        let args = vec![
            "lovelace".to_string(),
            "examples/electronic/arcology_pulse.lace".to_string(),
            "--render".to_string(),
            "--seed-in".to_string(),
            path.to_string(),
        ];
        let opts = parse_args(&args).expect("parse_args should accept --seed-in");
        assert_eq!(opts.config.rng_seed, Some(2468));
        assert!(opts.seed_from_file);
        let _ = fs::remove_file(path);
    }

    #[test]
    fn test_parse_args_seed_in_requires_existing_file() {
        let args = vec![
            "lovelace".to_string(),
            "examples/electronic/arcology_pulse.lace".to_string(),
            "--render".to_string(),
            "--seed-in".to_string(),
            "/tmp/does-not-exist-seed-file.txt".to_string(),
        ];
        match parse_args(&args) {
            Ok(_) => panic!("--seed-in with missing file should fail"),
            Err(code) => assert_eq!(code, 1),
        }
    }

    #[test]
    fn test_parse_args_rejects_seed_and_seed_in_combination() {
        let path = "/tmp/lovelace_seed_in_conflict_test.txt";
        fs::write(path, "1357\n").expect("seed file should be writable");
        let args = vec![
            "lovelace".to_string(),
            "examples/electronic/arcology_pulse.lace".to_string(),
            "--render".to_string(),
            "--seed".to_string(),
            "123456".to_string(),
            "--seed-in".to_string(),
            path.to_string(),
        ];
        match parse_args(&args) {
            Ok(_) => panic!("should reject --seed with --seed-in"),
            Err(code) => assert_eq!(code, 1),
        }
        let _ = fs::remove_file(path);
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
    fn test_example_smoke_skip_reason_for_legacy_track_example() {
        let legacy = Path::new("examples/electronic/track.lace");
        assert_eq!(example_smoke_skip_reason(legacy), Some("legacy syntax example"));
        let modern = Path::new("examples/electronic/arcology_pulse.lace");
        assert_eq!(example_smoke_skip_reason(modern), None);
    }

    #[test]
    fn the_analyze_flags_report_clipping_from_the_analysis_library() {
        // One second of stereo with three full-scale samples in a row on the left.
        let mut samples = vec![0.1f32; 44_100 * 2];
        for i in 0..3 {
            samples[1000 + 2 * i] = 1.0;
        }
        let report = analysis_report(&samples, 2, 44_100.0);
        assert_eq!(report.level.clipped_samples, 3);
        assert_eq!(report.level.clip_runs, 1);
        assert!(report.findings.iter().any(|f| f.id == "clipping"));
        let json = serde_json::to_string(&report).unwrap();
        assert!(json.contains("\"integrated_lufs\""), "{json}");
        assert!(json.contains("\"true_peak_dbtp\""), "{json}");
    }

    #[test]
    fn analyze_needs_one_song_file() {
        assert_eq!(run_analyze(&["a.wav".into(), "b.wav".into()]), 1);
        assert_eq!(run_analyze(&["song.wav".into(), "--profile".into(), "loud".into()]), 1);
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
            pattern p = { C4:1 }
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
        assert_eq!(meta.random_call_count, 0);
        assert_eq!(meta.send_count, 0);
    }

    #[test]
    fn test_analyze_example_source_counts_random_and_send_usage() {
        let src = r#"
            const BPM = randomChoice([120, 128])
            const JITTER = random(0.1, 0.3)
            const STEPS = randomInt(4, 12)
            send(track_a, bus_fx)
            send(track_b, bus_fx)
        "#;

        let meta = analyze_example_source(src);
        assert_eq!(meta.random_call_count, 3);
        assert_eq!(meta.send_count, 2);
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

pub mod analysis;
pub mod audition;
pub mod audio;
pub mod codegen;
pub mod drums;
pub mod debug;
pub mod hir;pub mod lexer;
pub mod module;
pub mod parser;
#[cfg(feature = "playback")]
pub mod playback;
pub mod video;
pub mod plugin;
pub mod runtime;
pub mod stdlib;
pub mod transform;
pub mod types;
pub mod vm;
/// The vocal editing engine, for hosts that send it a `VocalEdit`.
pub use lovelace_vocal as vocal;
pub use audio::{AudioConfig, AudioEngine, NodeId, Processor, SignalGraph};
pub use codegen::{compile, CompileError};
pub use hir::{DefId, HirExpr, HirProgram};

pub use lexer::{Lexer, Token, TokenKind};
pub use module::{ModuleEntry, ModuleError, ModuleLoader};
pub use parser::{ast, error, Parser};
pub use plugin::{
    inspect_package, DeviceKind, DeviceSchema, InspectError, PackageManifest, ParamSchema,
};
pub use runtime::{Builtins, Context, PatternEvaluator};
pub use stdlib::{
    Adsr, Delay, Hpf, Lpf, Mixer, Noise, PitchShift, Reverb, Saw, Sine, Square, Svf, Triangle,};
pub use types::{Type, TypeEnv, TypeError, TypeScheme};
pub use vm::{Chunk, RuntimeError, Value,VM};

use std::collections::HashMap;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// Default RNG seed used when RenderConfig::rng_seed is not specified.
pub const DEFAULT_RNG_SEED: u64 = 12_345;

/// Render error type.
#[derive(Debug)]
pub enum RenderError {
    Lexer(String),
    Parser(String),
    Resolve(String),
    Compile(CompileError),
    Runtime(RuntimeError),
    Io(io::Error),
}

impl std::fmt::Display for RenderError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RenderError::Lexer(s) => write!(f, "Lexer error: {}", s),
            RenderError::Parser(s) => write!(f, "Parser error: {}", s),
            RenderError::Resolve(s) => write!(f, "Resolution error: {}", s),
            RenderError::Compile(e) => write!(f, "{}", e),
            RenderError::Runtime(e) => write!(f, "{}", e),
            RenderError::Io(e) => write!(f, "IO error: {}", e),
        }
    }
}

impl std::error::Error for RenderError {}

impl From<CompileError> for RenderError {
    fn from(e: CompileError) -> Self { RenderError::Compile(e) }
}

impl From<RuntimeError> for RenderError {
    fn from(e: RuntimeError) -> Self { RenderError::Runtime(e) }
}

impl From<io::Error> for RenderError {
    fn from(e: io::Error) -> Self { RenderError::Io(e) }
}

/// Render configuration.
pub struct RenderConfig {
    pub sample_rate: f64,
    pub duration_seconds: f64,
    pub channels: usize,
    /// Optional RNG seed for deterministic random() results in script evaluation.
    pub rng_seed: Option<u64>,
}

impl Default for RenderConfig {
    fn default() -> Self {
        Self {
            sample_rate: 44100.0,
            duration_seconds: 5.0,
            channels: 2,
            rng_seed: None,
        }
    }
}

/// Parse, lower, and compile Lovelace source into a bytecode `Chunk`.
///
/// This is the canonical single implementation of the parse → lower → compile
/// pipeline.  All render functions delegate here instead of duplicating the
/// same ~20-line block four times.
///
/// `base_path` is forwarded to `LowerCtx::with_module_loader` so that
/// `import` statements resolve relative to the source file's directory.
/// Pass `None` when compiling an inline string with no file context.
fn source_to_chunk(source: &str, base_path: Option<PathBuf>) -> Result<Chunk, RenderError> {
    let parse_result = Parser::parse(source);
    if !parse_result.errors.is_empty() {
        return Err(RenderError::Parser(
            parse_result.errors.iter()
                .map(|e| format!("{}", e))   // Display, not Debug — includes line:col
                .collect::<Vec<_>>()
                .join("; "),
        ));
    }
    let ast = parse_result.ast.ok_or_else(||
        RenderError::Parser("failed to parse program".to_string()))?;

    program_to_chunk(&ast, base_path)
}

fn program_to_chunk(program: &ast::Program, base_path: Option<PathBuf>) -> Result<Chunk, RenderError> {
    let mut lower_ctx = match base_path {
        Some(ref p) => hir::lower::LowerCtx::with_module_loader(p.clone()),
        None => hir::lower::LowerCtx::new(),
    };
    let hir_program = lower_ctx.lower_program(program).map_err(|errs| {
        RenderError::Resolve(
            errs.iter()
                .map(|e| format!("{}", e))   // Display, not Debug — includes line:col
                .collect::<Vec<_>>()
                .join("; "),
        )
    })?;

    Ok(compile(&hir_program)?)
}

/// Render Lovelace source code to samples, extending to the full scheduled song.
///
/// **`config.duration_seconds` is a floor here, not a cap.** The render runs for
/// `max(duration_seconds, song_tail)`, so a song scheduled to 99s returns 99s of
/// audio even when the caller asked for 1s. That is the right default for
/// bouncing and exporting — you want the whole song, and `duration_seconds`
/// only guarantees a minimum for sources with no scheduled tail (a bare drone).
///
/// After that, a song keeps rendering while its release and effect tails
/// still sound: the render ends once the output has stayed below -72 dBFS for
/// 0.1 s, and at most 10 s after the song's last event.
///
/// It is the wrong default when you only want to *sample* a song — a test
/// asserting "this renders non-silent" pays for the entire tail. Use
/// [`render_to_samples_capped`] for that; it honours `duration_seconds` exactly.
pub fn render_to_samples(source: &str, config: &RenderConfig) -> Result<Vec<f32>, RenderError> {
    let chunk = source_to_chunk(source, None)?;
    render_chunk_to_samples(&chunk, config, None, true)
}

/// Render Lovelace source to exactly `config.duration_seconds` of audio.
///
/// The capped counterpart to [`render_to_samples`]: the scheduled song tail is
/// ignored, so this returns the requested window and nothing more. Both start at
/// t=0 and share absolute sample coordinates, so a capped render is a prefix of
/// the full one.
///
/// Reach for this whenever the question is "does this produce sound?" rather
/// than "give me the finished bounce" — rendering a 100s song to answer a
/// 1s question is ~100x the work. [`render_to_samples_with_base_capped`] is the
/// same thing for sources whose `import`s need a base directory; this entry
/// point exists because that one is unreachable without a base path.
pub fn render_to_samples_capped(
    source: &str,
    config: &RenderConfig,
) -> Result<Vec<f32>, RenderError> {
    let chunk = source_to_chunk(source, None)?;
    render_chunk_to_samples(&chunk, config, None, false)
}

/// Render in-memory Lovelace source whose `import` statements resolve relative
/// to `base_path`.
///
/// [`render_to_samples`] compiles with no module loader, so any `import` in the
/// source fails to resolve. A host that generates source which pulls in plugin
/// packages (the DAW emitting `from "wobble" import { wobble }`) needs the
/// imports anchored to a directory without first writing the source to a file —
/// this is that entry point.
pub fn render_to_samples_with_base<P: Into<PathBuf>>(
    source: &str,
    base_path: P,
    config: &RenderConfig,
) -> Result<Vec<f32>, RenderError> {
    let base = base_path.into();
    let chunk = source_to_chunk(source, Some(base.clone()))?;
    render_chunk_to_samples(&chunk, config, Some(base), true)
}

/// Render in-memory source (imports anchored to `base_path`) to samples, clamped
/// to `config.duration_seconds` instead of extending to the full scheduled song
/// tail. Used for live re-rendering of a loop window during playback: the caller
/// sets `duration_seconds` to the loop's end so only the audible window is
/// rendered — cheap enough to run on every edit — while the returned buffer still
/// shares absolute sample coordinates with a full-song render (both start at t=0),
/// so loop offsets and the playhead cursor stay valid across a hot-swap.
pub fn render_to_samples_with_base_capped<P: Into<PathBuf>>(
    source: &str,
    base_path: P,
    config: &RenderConfig,
) -> Result<Vec<f32>, RenderError> {
    let base = base_path.into();
    let chunk = source_to_chunk(source, Some(base.clone()))?;
    render_chunk_to_samples(&chunk, config, Some(base), false)
}

/// Render Lovelace source from a file to samples.
///
/// Handles module imports relative to the source file's location.
pub fn render_file_to_samples<P: AsRef<Path>>(
    file_path: P,
    config: &RenderConfig,
) -> Result<Vec<f32>, RenderError> {
    let file_path = file_path.as_ref();
    let source = std::fs::read_to_string(file_path).map_err(RenderError::Io)?;
    let base_path = file_path.parent().unwrap_or(Path::new(".")).to_path_buf();
    let chunk = source_to_chunk(&source, Some(base_path.clone()))?;
    render_chunk_to_samples(&chunk, config, Some(base_path), true)
}

/// Render Lovelace source from a file to samples, clamped to requested duration.
///
/// Unlike [`render_file_to_samples`], this does not extend render length to include
/// the full scheduled song tail and is intended for smoke/perf checks.
pub fn render_file_to_samples_capped<P: AsRef<Path>>(
    file_path: P,
    config: &RenderConfig,
) -> Result<Vec<f32>, RenderError> {
    let file_path = file_path.as_ref();
    let source = std::fs::read_to_string(file_path).map_err(RenderError::Io)?;
    let base_path = file_path.parent().unwrap_or(Path::new(".")).to_path_buf();
    let chunk = source_to_chunk(&source, Some(base_path.clone()))?;
    render_chunk_to_samples(&chunk, config, Some(base_path), false)
}

/// Render Lovelace source from a file and stream interleaved blocks to a callback.
///
/// Returning `false` from `on_block` stops rendering early.
pub fn render_file_to_blocks<P, F>(
    file_path: P,
    config: &RenderConfig,
    include_scheduled_tail: bool,
    mut on_block: F,
) -> Result<(), RenderError>
where
    P: AsRef<Path>,
    F: FnMut(&[f32]) -> bool,
{
    let file_path = file_path.as_ref();
    let source = std::fs::read_to_string(file_path).map_err(RenderError::Io)?;
    let base_path = file_path.parent().unwrap_or(Path::new(".")).to_path_buf();
    let chunk = source_to_chunk(&source, Some(base_path.clone()))?;
    render_chunk_with_callback(&chunk, config, Some(base_path), include_scheduled_tail, &mut on_block,)
}

/// Render in-memory source (imports anchored to `base_path`) and stream the
/// interleaved output to `on_block` as it is produced, block by block.
///
/// This is the streaming twin of [`render_to_samples_with_base`]: it drives the
/// exact same single, continuous engine render, but hands each block to the
/// caller instead of accumulating them into one `Vec`. Concatenating every block
/// passed to `on_block` yields a buffer that is **bit-identical** to
/// `render_to_samples_with_base` over the same duration — the render is one
/// stateful pass (voices, effect tails, scheduled events all carry across block
/// boundaries), so a host can start playing chunk 1 while later chunks are still
/// rendering with no seam. Returning `false` from `on_block` stops the render
/// early (used for cancellation).
pub fn render_to_blocks_with_base<P, F>(
    source: &str,
    base_path: P,
    config: &RenderConfig,
    include_scheduled_tail: bool,
    mut on_block: F,
) -> Result<(), RenderError>
where
    P: Into<PathBuf>,
    F: FnMut(&[f32]) -> bool,
{
    let base = base_path.into();
    let chunk = source_to_chunk(source, Some(base.clone()))?;
    render_chunk_with_callback(&chunk, config, Some(base), include_scheduled_tail, &mut on_block,
    )
}

/// Compile and execute Lovelace source into its configured audio engine without
/// rendering any samples.
///
/// This is the live counterpart to the render helpers: it runs the exact same
/// parser, compiler, VM, graph construction, track routing, and plugin setup,
/// then transfers ownership of the persistent engine to the caller. Scheduled
/// events are intentionally retained so a live host can capture their routing
/// metadata before calling [`AudioEngine::clear_timeline`].
pub fn prepare_audio_engine(
    source: &str,
    config: &RenderConfig,
) -> Result<AudioEngine, RenderError> {
    let chunk = source_to_chunk(source, None)?;
    prepare_chunk_audio_engine(&chunk, config, None)
}

/// Compile an in-memory Lovelace program into a persistent audio engine while
/// resolving imports relative to `base_path`.
pub fn prepare_audio_engine_with_base<P: Into<PathBuf>>(
    source: &str,
    base_path: P,
    config: &RenderConfig,
) -> Result<AudioEngine, RenderError> {
    let base = base_path.into();
    let chunk = source_to_chunk(source, Some(base.clone()))?;
    prepare_chunk_audio_engine(&chunk, config, Some(base))
}

/// Compile and run a parsed program, returning the elapsed duration in seconds
/// of each rendered `sample` declaration. Imports and relative file paths
/// resolve against `base_path`. The timeline is prepared but never played.
pub fn sample_durations_with_base<'a>(
    program: &'a ast::Program,
    base_path: impl Into<PathBuf>,
    config: &RenderConfig,
) -> Result<HashMap<&'a str, f64>, RenderError> {
    let base = base_path.into();
    let chunk = program_to_chunk(program, Some(base.clone()))?;
    let vm = run_audio_chunk(&chunk, config, Some(base))?;
    Ok(program
        .items
        .iter()
        .filter_map(|item| {
            let ast::Item::Sample(decl) = &item.node else {
                return None;
            };
            let name = decl.name.node.as_str();
            let seconds = vm.get_global(name)?.as_sample()?.resolve_data().ok()?.duration_seconds();
            (seconds.is_finite() && seconds > 0.0).then_some((name, seconds))
        })
        .collect())
}

/// The edit of every `vocal(...)` call that `source` makes, in call order.
///
/// The program runs with the vocal engine turned off: each call records its
/// edit and passes its input sample on. The audio engine is present because
/// `line { ... }` arguments are built in it. Relative paths in `file(...)`
/// resolve against `base_path`, so the WAV files must exist there.
pub fn vocal_edits_in(
    source: &str,
    base_path: Option<&Path>,
) -> Result<Vec<lovelace_vocal::VocalEdit>, String> {
    let chunk = source_to_chunk(source, base_path.map(Path::to_path_buf)).map_err(|e| e.to_string())?;
    let mut vm = VM::new().with_audio(AudioConfig::default());
    if let Some(base) = base_path {
        vm = vm.with_base_path(base.to_path_buf());
    }
    vm.set_vocal_dry_run(true);
    vm.run(&chunk).map_err(|e| e.to_string())?;
    Ok(vm.vocal_edits().to_vec())
}

fn prepare_chunk_audio_engine(
    chunk: &Chunk,
    config: &RenderConfig,
    base_path: Option<PathBuf>,
) -> Result<AudioEngine, RenderError> {
    let mut vm = run_audio_chunk(chunk, config, base_path)?;
    let mut audio = vm.audio.take().ok_or_else(|| {
        RenderError::Runtime(RuntimeError::new("program did not configure audio"))
    })?;
    select_render_output_node(&mut audio);
    Ok(audio)
}

fn run_audio_chunk(
    chunk: &Chunk,
    config: &RenderConfig,
    base_path: Option<PathBuf>,
) -> Result<VM, RenderError> {
    let audio_config = AudioConfig {
        sample_rate: config.sample_rate,
        block_size: 256,
        channels: config.channels,
        max_voices: 64,
    };
    let mut vm = VM::new().with_audio(audio_config);
    vm.set_random_seed(config.rng_seed.unwrap_or(DEFAULT_RNG_SEED));
    if let Some(base) = base_path {
        vm = vm.with_base_path(base);
    }
    vm.run(chunk)?;
    Ok(vm)
}

/// Make a built program's graph ready to play: choose its output, then drop
/// the nodes nothing reads, such as the chains that only served as recipes
/// for the copies the tracks, voices and clips play.
fn select_render_output_node(audio: &mut AudioEngine) {
    // Select graph output deterministically.
    // Tracks and timeline clips are already mixed by AudioEngine. Only a
    // graph-only render needs a fallback output. Otherwise a clip's last
    // automation curve can end up in the mix as a DC signal.
    if let Some(master) = audio.master_output {
        audio.graph.set_output(master);
    } else if audio.tracks.is_empty()
        && audio.scheduled_oneshots.is_empty()
        && audio.prepared_oneshot_count() == 0
        && audio.graph.output_node().is_none()
    {
        if let Some(fallback_node) = audio.graph.node_ids().max_by_key(|id| id.0) {
            audio.graph.set_output(fallback_node);
        }
    }
    audio.graph.remove_unread_nodes();
}

/// The longest a full render runs past the song's last event. Before that,
/// the render ends once [`AudioEngine::is_silent`] reports silence.
const SONG_TAIL_MAX_SECONDS: f64 = 10.0;

/// Shared: run a compiled chunk through the audio engine and emit interleaved blocks.
fn render_chunk_with_callback<F>(
    chunk: &Chunk,
    config: &RenderConfig,
    base_path: Option<PathBuf>,
    include_scheduled_tail: bool,
    on_block: &mut F,
) -> Result<(), RenderError>
where
    F: FnMut(&[f32]) -> bool,
{
    render_chunk_observed(
        chunk,
        config,
        base_path,
        include_scheduled_tail,
        &audition::Audition::default(),
        on_block,
        &mut |_| {},
    )
}

/// Render the song in `source`, with imports anchored to `base_path`, and
/// record every gain-reduction meter in its track, bus and master chains
/// after each block. Returns the interleaved samples, as
/// [`render_to_samples_with_base`] does, and one series per meter, with one
/// reading per engine block (256 frames).
pub fn render_with_gain_reduction<P: Into<PathBuf>>(
    source: &str,
    base_path: P,
    config: &RenderConfig,
) -> Result<(Vec<f32>, Vec<audio::meter::GainReductionSeries>), RenderError> {
    let base = base_path.into();
    let chunk = source_to_chunk(source, Some(base.clone()))?;
    let mut output = Vec::new();
    let mut recorder: Option<audio::meter::GainReductionRecorder> = None;
    render_chunk_observed(
        &chunk,
        config,
        Some(base),
        true,
        &audition::Audition::default(),
        &mut |block| {
            output.extend_from_slice(block);
            true
        },
        &mut |engine| {
            recorder
                .get_or_insert_with(|| {
                    let block_seconds = engine.config.block_size as f64 / engine.config.sample_rate;
                    audio::meter::GainReductionRecorder::new(engine.gain_reduction_meters(), block_seconds)
                })
                .record();
        },
    )?;
    Ok((output, recorder.map(|r| r.finish()).unwrap_or_default()))
}

/// [`render_chunk_with_callback`], calling `observe` with the engine after
/// each block it processes, before the block is emitted.
fn render_chunk_observed<F>(
    chunk: &Chunk,
    config: &RenderConfig,
    base_path: Option<PathBuf>,
    include_scheduled_tail: bool,
    audition: &audition::Audition,
    on_block: &mut F,
    observe: &mut dyn FnMut(&AudioEngine),
) -> Result<(), RenderError>
where
    F: FnMut(&[f32]) -> bool,
{
    let block_size = 256;
    let audio_config = AudioConfig {
        sample_rate: config.sample_rate,
        block_size,
        channels: config.channels,
        max_voices: 64,
    };

    let mut vm = VM::new().with_audio(audio_config);
    vm.set_random_seed(config.rng_seed.unwrap_or(DEFAULT_RNG_SEED));
    if let Some(bp) = base_path {
        vm = vm.with_base_path(bp);
    }
    vm.set_audition(&audition.solo, &audition.mute);
    vm.run(chunk)?;

    let block_len = block_size * config.channels;
    let requested_samples = (config.duration_seconds * config.sample_rate) as usize;

    if let Some(audio) = &mut vm.audio {
        let range = audition.passage.as_ref()
            .map(|passage| passage.frames(audio))
            .transpose()
            .map_err(RuntimeError::new)?;
        let include_scheduled_tail = include_scheduled_tail && range.is_none();
        let requested_samples = range.as_ref().map_or(requested_samples, |r| r.end);
        let first_frame = range.map_or(0, |r| r.start);
        // Render for at least the requested duration.
        let total_samples = if include_scheduled_tail {
            let scheduled_samples = audio.song_duration_samples
                .map(|s| s as usize)
                .unwrap_or(0);
            requested_samples.max(scheduled_samples)
        } else {
            requested_samples
        };
        // A full render of a song keeps going after its last event while the
        // output still sounds, up to a limit.
        let tail_limit = if include_scheduled_tail {
            audio.song_last_event_samples.map(|last| {
                let limit = last as usize + (SONG_TAIL_MAX_SECONDS * config.sample_rate) as usize;
                limit.max(total_samples)
            })
        } else {
            None
        };

        select_render_output_node(audio);
        let channels = config.channels;
        if channels == 0 {
            return Ok(());
        }
        // The master chain's lookahead delays the mix. Skipping that many
        // frames at the start keeps the render on the timeline.
        let mut skip = audio.master_latency_samples();
        let mut block = vec![0.0f32; block_len];
        let mut rendered = 0usize;
        loop {
            if rendered >= total_samples {
                match tail_limit {
                    Some(limit) if rendered < limit && !audio.is_silent() => {}
                    _ => break,
                }
            }
            audio.process(&mut block);
            observe(audio);
            let start = skip.min(block_size);
            skip -= start;
            let available = block_size - start;
            // When the song ends inside this block and the engine still
            // sounds, the rest of the block is the start of the tail, so the
            // tail continues the song with no frame dropped.
            let end = match tail_limit {
                Some(limit) if rendered + available > total_samples && !audio.is_silent() => limit,
                _ => total_samples,
            };
            let frames = available.min(end.saturating_sub(rendered));
            if frames == 0 {
                continue;
            }
            let discard = first_frame.saturating_sub(rendered).min(frames);
            let out = &block[(start + discard) * channels..(start + frames) * channels];
            rendered += frames;
            audio.collect_retired();
            if !out.is_empty() && !on_block(out) {
                break;
            }
        }
    } else {
        // No audio engine — emit silence for the configured duration.
        for offset in (0..requested_samples * config.channels).step_by(block_len.max(1)) {
            let len = (requested_samples * config.channels - offset).min(block_len);
            let block = vec![0.0f32; len];
            if !on_block(&block) {
                break;
            }
        }
    }

    Ok(())
}

/// Shared: run a compiled chunk through the audio engine, return interleaved samples.
fn render_chunk_to_samples(
    chunk: &Chunk,
    config: &RenderConfig,
    base_path: Option<PathBuf>,
    include_scheduled_tail: bool,
) -> Result<Vec<f32>, RenderError> {
    let expected_len = (config.duration_seconds * config.sample_rate) as usize * config.channels;
    let mut output = Vec::with_capacity(expected_len);
    render_chunk_with_callback(chunk, config, base_path, include_scheduled_tail, &mut |block| {
        output.extend_from_slice(block);
        true
    })?;
    Ok(output)
}

/// Render Lovelace source code to a WAV file.
pub fn render<P: AsRef<Path>>(
    source: &str,
    output_path: P,
    config: RenderConfig,
) -> Result<(), RenderError> {
    let samples = render_to_samples(source, &config)?;
    write_wav(output_path, &samples, config.sample_rate as u32, config.channels as u16,)?;
    Ok(())
}

/// Render Lovelace source code from a file to a WAV file.
///
/// This is the preferred entry point for rendering files, as it properly
/// handles module imports relative to the source file's location.
pub fn render_file<P: AsRef<Path>, Q: AsRef<Path>>(
    file_path: P,
    output_path: Q,
    config: RenderConfig,
) -> Result<(), RenderError> {
    let samples = render_file_to_samples(&file_path, &config)?;
    write_wav(output_path, &samples, config.sample_rate as u32, config.channels as u16,)?;
    Ok(())
}

/// Write interleaved samples to a WAV file.
pub fn write_wav<P: AsRef<Path>>(
    path: P,
    samples: &[f32],
    sample_rate: u32,
    channels: u16,
) -> io::Result<()> {
    let mut file = std::fs::File::create(path)?;

    let data_size = (samples.len() * 2) as u32; // 16-bit samples
    let file_size = 36 + data_size;
    let byte_rate = sample_rate * channels as u32 * 2;
    let block_align = channels * 2;

    let mut header = [0u8; 44];
    header[0..4].copy_from_slice(b"RIFF");
    header[4..8].copy_from_slice(&file_size.to_le_bytes());
    header[8..12].copy_from_slice(b"WAVE");
    header[12..16].copy_from_slice(b"fmt ");
    header[16..20].copy_from_slice(&16u32.to_le_bytes());
    header[20..22].copy_from_slice(&1u16.to_le_bytes());
    header[22..24].copy_from_slice(&channels.to_le_bytes());
    header[24..28].copy_from_slice(&sample_rate.to_le_bytes());
    header[28..32].copy_from_slice(&byte_rate.to_le_bytes());
    header[32..34].copy_from_slice(&block_align.to_le_bytes());
    header[34..36].copy_from_slice(&16u16.to_le_bytes());
    header[36..40].copy_from_slice(b"data");
    header[40..44].copy_from_slice(&data_size.to_le_bytes());
    file.write_all(&header)?;

    // Convert PCM payload into a pre-sized buffer so LLVM can vectorize the
    // float->i16 conversion and write it in a single syscall.
    let mut pcm_bytes = vec![0u8; samples.len() * 2];
    for (dst, &sample) in pcm_bytes.chunks_exact_mut(2).zip(samples) {
        let clamped = sample.clamp(-1.0, 1.0);
        let i16_sample = (clamped * 32767.0) as i16;
        dst.copy_from_slice(&i16_sample.to_le_bytes());
    }
    file.write_all(&pcm_bytes)?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{prepare_audio_engine,write_wav, RenderConfig};
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    static WAV_TEST_COUNTER: AtomicU64 = AtomicU64::new(0);

    fn temp_wav_path(name: &str) -> PathBuf {
        let pid = std::process::id();
        let id = WAV_TEST_COUNTER.fetch_add(1, Ordering::SeqCst);
        std::env::temp_dir().join(format!("lovelace_{}_{}_{}.wav", name, pid, id))
    }

    #[test]
    fn test_write_wav_writes_expected_header_and_size() {
        let path = temp_wav_path("header");
        let samples = [0.0_f32, 0.5, -0.5, 1.0];

        write_wav(&path, &samples, 44100, 1).expect("write_wav should succeed");
        let bytes = std::fs::read(&path).expect("wav file should be readable");
        std::fs::remove_file(&path).ok();

        assert_eq!(&bytes[0..4], b"RIFF");
        assert_eq!(&bytes[8..12], b"WAVE");
        assert_eq!(&bytes[12..16], b"fmt ");
        assert_eq!(&bytes[36..40], b"data");

        let data_size = u32::from_le_bytes([bytes[40], bytes[41], bytes[42], bytes[43]]);
        assert_eq!(data_size, (samples.len() * 2) as u32);
        assert_eq!(bytes.len(), 44 + samples.len() * 2);
    }

    #[test]
    fn test_write_wav_clamps_samples_to_pcm_range() {
        let path = temp_wav_path("clamp");
        let samples = [-2.0_f32, -1.0, 0.0, 1.0, 2.0];

        write_wav(&path, &samples, 44100, 1).expect("write_wav should succeed");
        let bytes = std::fs::read(&path).expect("wav file should be readable");
        std::fs::remove_file(&path).ok();

        let (pcm, _) = bytes[44..].as_chunks::<2>();
        let decoded: Vec<i16> = pcm.iter().map(|pair| i16::from_le_bytes(*pair)).collect();

        assert_eq!(decoded, vec![-32767, -32767, 0, 32767, 32767]);
    }

    /// Streaming a render block-by-block must produce a buffer bit-identical to
    /// the one-shot `render_to_samples_with_base` over the same range — this is
    /// what lets a host play chunk 1 while later chunks render, with no seam.
    #[test]
    fn streaming_blocks_concatenate_to_full_render() {
        use super::{render_to_blocks_with_base, render_to_samples_with_base, RenderConfig};
        let src = "synth S = saw(220hz) -> lpf(1200hz)\n\
                   pattern p { A3:1 C4:1 E4:1 G4:1 }\n\
                   track t { S plays p }\n\
                   section m { t }\n\
                   song s { section m { t } }\n\
                   play(s)\n";
        let cfg = RenderConfig {
            sample_rate: 44_100.0,
            duration_seconds: 3.0,
            channels: 2,
            rng_seed: Some(1),
        };
        let base = std::env::temp_dir();
        let full = render_to_samples_with_base(src, base.clone(), &cfg)
            .expect("one-shot render should succeed");

        let mut streamed = Vec::new();
        render_to_blocks_with_base(src, base, &cfg, true, |block| {
            streamed.extend_from_slice(block);
            true
        })
        .expect("streaming render should succeed");

        assert_eq!(streamed.len(), full.len(), "streamed length differs");
        assert_eq!(streamed, full, "streamed samples are not bit-identical");
    }

    #[test]
    fn live_note_matches_scheduled_note_through_effect_chain() {
        let src = "synth S = saw(@pitch) -> lpf(1400hz, 0.45) -> drive(0.65)\n\
                   pattern p { A4:4 }\n\
                   track t { S plays p }\n\
                   section m { t }\n\
                   song s { section m { t } }\n\
                   play(s)\n";
        let cfg = RenderConfig {
            sample_rate: 44_100.0,
            duration_seconds: 1.0,
            channels: 2,
            rng_seed: Some(77),
};

        let mut scheduled = prepare_audio_engine(src, &cfg).expect("prepare scheduled engine");
        let templates = scheduled.capture_note_templates();
        assert_eq!(
            templates.len(),
            1,
            "fixture must expose one unambiguous target"
        );
        let template = templates[0];
        let mut scheduled_block = vec![0.0; 256 * 2];
        scheduled.process(&mut scheduled_block);

        let mut live = prepare_audio_engine(src, &cfg).expect("prepare live engine");
        live.clear_timeline();
        let _handle = live.note_on_now(69, 0.8, 0.0, template);
        let mut live_block = vec![0.0; 256 * 2];
        live.process(&mut live_block);

        assert_eq!(
            live_block, scheduled_block,
            "live dispatch must traverse the exact scheduled graph/effect path",
        );
    }
}

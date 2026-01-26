pub mod lexer;
pub mod parser;
pub mod types;
pub mod hir;
pub mod vm;
pub mod codegen;
pub mod audio;
pub mod runtime;
pub mod stdlib;
pub mod module;
pub mod debug;

pub use lexer::{Lexer, Token, TokenKind};
pub use parser::{ast, error, Parser};
pub use types::{Type, TypeEnv, TypeError, TypeScheme};
pub use hir::{HirProgram, HirExpr, DefId};
pub use vm::{VM, Value, Chunk, RuntimeError};
pub use codegen::{compile, CompileError};
pub use audio::{AudioEngine, AudioConfig, SignalGraph, NodeId, Processor};
pub use runtime::{Context, PatternEvaluator, Builtins};
pub use stdlib::{Saw, Sine, Square, Triangle, Noise, Lpf, Hpf, Svf, Adsr, Delay, Reverb, Mixer};
pub use module::{ModuleLoader, ModuleEntry, ModuleError};

use std::io::{self, Write};
use std::path::Path;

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
}

impl Default for RenderConfig {
    fn default() -> Self {
        Self {
            sample_rate: 44100.0,
            duration_seconds: 5.0,
            channels: 2,
        }
    }
}

/// Render Lovelace source code to a WAV file.
pub fn render<P: AsRef<Path>>(
    source: &str,
    output_path: P,
    config: RenderConfig,
) -> Result<(), RenderError> {
    // Parse (includes lexing)
    let parse_result = Parser::parse(source);
    if !parse_result.errors.is_empty() {
        return Err(RenderError::Parser(
            parse_result.errors.iter()
                .map(|e| format!("{:?}", e))
                .collect::<Vec<_>>()
                .join("; ")
        ));
    }
    let ast = parse_result.ast.ok_or_else(|| {
        RenderError::Parser("failed to parse program".to_string())
    })?;

    // Lower to HIR
    let mut lower_ctx = hir::lower::LowerCtx::new();
    let hir_program = lower_ctx.lower_program(&ast).map_err(|errs| {
        RenderError::Resolve(
            errs.iter()
                .map(|e| format!("{:?}", e))
                .collect::<Vec<_>>()
                .join("; ")
        )
    })?;

    // Compile to bytecode
    let chunk = compile(&hir_program)?;

    // Set up audio config
    let audio_config = AudioConfig {
        sample_rate: config.sample_rate,
        block_size: 256,
        channels: config.channels,
        max_voices: 64,
    };

    // Create VM with audio engine
    let mut vm = VM::new().with_audio(audio_config);

    // Execute bytecode (sets up signal graph)
    vm.run(&chunk)?;

    // Render audio
    let total_samples = (config.duration_seconds * config.sample_rate) as usize;
    let block_size = 256;
    let mut output = vec![0.0f32; total_samples * config.channels];

    if let Some(audio) = &mut vm.audio {
        // Set the output node (if there's at least one node in the graph)
        // For a simple test, we set the last added node as output
        if let Some(last_node) = audio.graph.node_ids().last() {
            audio.graph.set_output(last_node);
        }

        for offset in (0..output.len()).step_by(block_size * config.channels) {
            let end = (offset + block_size * config.channels).min(output.len());
            audio.process(&mut output[offset..end]);
        }
    }

    // Write WAV file
    write_wav(output_path, &output, config.sample_rate as u32, config.channels as u16)?;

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
    let file_path = file_path.as_ref();

    // Read the source file
    let source = std::fs::read_to_string(file_path)
        .map_err(RenderError::Io)?;

    // Get the base path for module resolution
    let base_path = file_path.parent().unwrap_or(Path::new(".")).to_path_buf();

    // Parse (includes lexing)
    let parse_result = Parser::parse(&source);
    if !parse_result.errors.is_empty() {
        return Err(RenderError::Parser(
            parse_result.errors.iter()
                .map(|e| format!("{:?}", e))
                .collect::<Vec<_>>()
                .join("; ")
        ));
    }
    let ast = parse_result.ast.ok_or_else(|| {
        RenderError::Parser("failed to parse program".to_string())
    })?;

    // Lower to HIR with module loader for import resolution
    let mut lower_ctx = hir::lower::LowerCtx::with_module_loader(base_path);
    let hir_program = lower_ctx.lower_program(&ast).map_err(|errs| {
        RenderError::Resolve(
            errs.iter()
                .map(|e| format!("{:?}", e))
                .collect::<Vec<_>>()
                .join("; ")
        )
    })?;

    // Compile to bytecode
    let chunk = compile(&hir_program)?;

    // Set up audio config
    let audio_config = AudioConfig {
        sample_rate: config.sample_rate,
        block_size: 256,
        channels: config.channels,
        max_voices: 64,
    };

    // Create VM with audio engine
    let mut vm = VM::new().with_audio(audio_config);

    // Execute bytecode (sets up signal graph)
    vm.run(&chunk)?;

    // Render audio
    let total_samples = (config.duration_seconds * config.sample_rate) as usize;
    let block_size = 256;
    let mut output = vec![0.0f32; total_samples * config.channels];

    if let Some(audio) = &mut vm.audio {
        // Set the output node (if there's at least one node in the graph)
        if let Some(last_node) = audio.graph.node_ids().last() {
            audio.graph.set_output(last_node);
        }

        for offset in (0..output.len()).step_by(block_size * config.channels) {
            let end = (offset + block_size * config.channels).min(output.len());
            audio.process(&mut output[offset..end]);
        }
    }

    // Write WAV file
    write_wav(output_path, &output, config.sample_rate as u32, config.channels as u16)?;

    Ok(())
}

/// Write samples to a WAV file.
fn write_wav<P: AsRef<Path>>(
    path: P,
    samples: &[f32],
    sample_rate: u32,
    channels: u16,
) -> io::Result<()> {
    let mut file = std::fs::File::create(path)?;

    let data_size = (samples.len() * 2) as u32; // 16-bit samples
    let file_size = 36 + data_size;

    // RIFF header
    file.write_all(b"RIFF")?;
    file.write_all(&file_size.to_le_bytes())?;
    file.write_all(b"WAVE")?;

    // fmt chunk
    file.write_all(b"fmt ")?;
    file.write_all(&16u32.to_le_bytes())?; // chunk size
    file.write_all(&1u16.to_le_bytes())?; // PCM format
    file.write_all(&channels.to_le_bytes())?;
    file.write_all(&sample_rate.to_le_bytes())?;
    let byte_rate = sample_rate * channels as u32 * 2;
    file.write_all(&byte_rate.to_le_bytes())?;
    let block_align = channels * 2;
    file.write_all(&block_align.to_le_bytes())?;
    file.write_all(&16u16.to_le_bytes())?; // bits per sample

    // data chunk
    file.write_all(b"data")?;
    file.write_all(&data_size.to_le_bytes())?;

    // Write samples as 16-bit PCM
    for &sample in samples {
        let clamped = sample.clamp(-1.0, 1.0);
        let i16_sample = (clamped * 32767.0) as i16;
        file.write_all(&i16_sample.to_le_bytes())?;
    }

    Ok(())
}

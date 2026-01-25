pub mod lexer;
pub mod parser;
pub mod types;
pub mod hir;
pub mod vm;
pub mod codegen;
pub mod audio;
pub mod runtime;
pub mod stdlib;

pub use lexer::{Lexer, Token, TokenKind};
pub use parser::{ast, error, Parser};
pub use types::{Type, TypeEnv, TypeError, TypeScheme};
pub use hir::{HirProgram, HirExpr, DefId};
pub use vm::{VM, Value, Chunk, RuntimeError};
pub use codegen::{compile, CompileError};
pub use audio::{AudioEngine, AudioConfig, SignalGraph, NodeId, Processor};
pub use runtime::{Context, PatternEvaluator, Builtins};
pub use stdlib::{Saw, Sine, Square, Triangle, Noise, Lpf, Hpf, Svf, Adsr, Delay, Reverb};

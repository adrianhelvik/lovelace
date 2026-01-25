//! Bytecode generation for Lovelace.
//!
//! Compiles HIR to bytecode for the VM.

pub mod bytecode;
pub mod emit;

pub use bytecode::OpCode;
pub use emit::Compiler;

use crate::hir::HirProgram;
use crate::vm::Chunk;

/// Compile a HIR program to bytecode.
pub fn compile(program: &HirProgram) -> Result<Chunk, CompileError> {
    let mut compiler = Compiler::new();
    compiler.compile_program(program)
}

/// Compilation error.
#[derive(Debug, Clone)]
pub struct CompileError {
    pub message: String,
    pub line: Option<u32>,
}

impl CompileError {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            line: None,
        }
    }

    pub fn with_line(mut self, line: u32) -> Self {
        self.line = Some(line);
        self
    }
}

impl std::fmt::Display for CompileError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if let Some(line) = self.line {
            write!(f, "[line {}] Compile error: {}", line, self.message)
        } else {
            write!(f, "Compile error: {}", self.message)
        }
    }
}

impl std::error::Error for CompileError {}

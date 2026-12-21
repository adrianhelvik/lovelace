//! Virtual machine for executing Lovelace bytecode.
//!
//! Stack-based VM with support for closures, garbage collection,
//! and audio signal integration.

pub mod dispatch;
pub mod gc;
pub mod stack;
pub mod value;
mod modulators;
mod speech_args;
mod voice_plan;
mod vocal_args;

use std::cell::RefCell;
use std::collections::HashMap;

pub use dispatch::VM;
pub use gc::{Gc, GcHeap};
pub use stack::Stack;
pub use value::Value;

use crate::hir::DefId;

/// Compiled bytecode chunk.
#[derive(Debug, Clone)]
pub struct Chunk {
    /// Bytecode instructions.
    pub code: Vec<u8>,
    /// Constant pool.
    pub constants: Vec<Value>,
    /// Line number information for debugging.
    pub lines: Vec<u32>,
    /// Local variable count.
    pub locals: u16,
    /// Upvalue count.
    pub upvalues: u16,
    /// Arity (parameter count).
    pub arity: u8,
    /// Name (for debugging).
    pub name: String,
}

impl Chunk {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            code: Vec::new(),
            constants: Vec::new(),
            lines: Vec::new(),
            locals: 0,
            upvalues: 0,
            arity: 0,
            name: name.into(),
        }
    }

    pub fn write(&mut self, byte: u8, line: u32) {
        self.code.push(byte);
        self.lines.push(line);
    }

    pub fn write_u16(&mut self, value: u16, line: u32) {
        self.code.push((value >> 8) as u8);
        self.code.push(value as u8);
        self.lines.push(line);
        self.lines.push(line);
    }

    pub fn add_constant(&mut self, value: Value) -> u16 {
        self.constants.push(value);
        (self.constants.len() - 1) as u16
    }

    pub fn read_u16(&self, offset: usize) -> u16 {
        ((self.code[offset] as u16) << 8) | (self.code[offset + 1] as u16)
    }
}

/// A compiled function/closure.
#[derive(Debug, Clone)]
pub struct Function {
    pub chunk: Chunk,
    pub name: String,
    /// Total local-slot count for parameters (required + optional, +1 if variadic).
    /// For variadic functions this equals `fixed_param_count + 1`.
    pub arity: u8,
    /// Number of required (non-default) fixed parameters.  Calls with fewer than
    /// `min_arity` arguments are a runtime error; calls with between
    /// `min_arity` and `arity` arguments fill in the remaining slots from
    /// `defaults`.  For variadic functions there is no upper bound on arg count.
    pub min_arity: u8,
    /// Pre-evaluated compile-time defaults for optional parameters.
    /// `defaults[i]` is `Some(value)` for the `i`-th parameter when it has a
    /// default expression that could be folded at compile time, and `None`
    /// when the parameter is required or the default wasn't constant-foldable.
    pub defaults: Vec<Option<Value>>,
    pub upvalue_count: u8,
    /// Whether the last parameter is a rest/variadic that collects extra args.
    pub is_variadic: bool,
}

impl Function {
    pub fn new(name: impl Into<String>, arity: u8) -> Self {
        let name = name.into();
        Self {
            chunk: Chunk::new(name.clone()),
            name,
            arity,
            min_arity: arity,
            defaults: Vec::new(),
            upvalue_count: 0,
            is_variadic: false,
        }
    }
}

/// A runtime closure (function + captured upvalues).
#[derive(Debug, Clone)]
pub struct Closure {
    pub function: Gc<Function>,
    pub upvalues: Vec<Gc<RefCell<Upvalue>>>,
}

impl Closure {
    pub fn new(function: Gc<Function>) -> Self {
        Self {
            function,
            upvalues: Vec::new(),
        }
    }
}

/// An upvalue (captured variable).
#[derive(Debug, Clone)]
pub enum Upvalue {
    /// Still on the stack.
    Open(usize),
    /// Moved to heap.
    Closed(Value),
}

impl Upvalue {
    pub fn is_open(&self) -> bool {
        matches!(self, Upvalue::Open(_))
    }
}

/// Native function signature.
pub type NativeFn = fn(&mut VM, &[Value]) -> Result<Value, RuntimeError>;

/// A native (Rust) function.
#[derive(Clone)]
pub struct NativeFunction {
    pub name: String,
    pub arity: u8,
    pub min_arity: u8,
    pub func: NativeFn,
}

impl std::fmt::Debug for NativeFunction {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "<native fn {}>", self.name)
    }
}

/// Global variable state.
#[derive(Debug, Clone, Default)]
pub struct Globals {
    values: HashMap<String, Value>,
    def_map: HashMap<DefId, String>,
}

impl Globals {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn define(&mut self, name: String, value: Value) {
        self.values.insert(name, value);
    }

    pub fn define_with_id(&mut self, id: DefId, name: String, value: Value) {
        self.def_map.insert(id, name.clone());
        self.values.insert(name, value);
    }

    pub fn get(&self, name: &str) -> Option<&Value> {
        self.values.get(name)
    }

    pub fn get_by_id(&self, id: DefId) -> Option<&Value> {
        self.def_map.get(&id).and_then(|name| self.values.get(name))
    }

    pub fn set(&mut self, name: &str, value: Value) -> bool {
        if self.values.contains_key(name) {
            self.values.insert(name.to_string(), value);
            true
        } else {
            false
        }
    }
}

/// Runtime error.
#[derive(Debug, Clone)]
pub struct RuntimeError {
    pub message: String,
    pub line: Option<u32>,
    pub stack_trace: Vec<String>,
}

impl RuntimeError {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            line: None,
            stack_trace: Vec::new(),
        }
    }

    pub fn with_line(mut self, line: u32) -> Self {
        self.line = Some(line);
        self
    }
}

impl std::fmt::Display for RuntimeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if let Some(line) = self.line {
            write!(f, "[line {}] Runtime error: {}", line, self.message)?;
        } else {
            write!(f, "Runtime error: {}", self.message)?;
        }
        for frame in &self.stack_trace {
            write!(f, "\n  at {}", frame)?;
        }
        Ok(())
    }
}

impl std::error::Error for RuntimeError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_chunk() {
        let mut chunk = Chunk::new("test");
        chunk.write(0x01, 1);
        chunk.write(0x02, 1);
        assert_eq!(chunk.code.len(), 2);
    }

    #[test]
    fn test_chunk_constant() {
        let mut chunk = Chunk::new("test");
        let idx = chunk.add_constant(Value::Int(42));
        assert_eq!(idx, 0);
        assert!(matches!(chunk.constants[0], Value::Int(42)));
    }

    #[test]
    fn test_globals() {
        let mut globals = Globals::new();
        globals.define("foo".to_string(), Value::Int(42));
        assert!(matches!(globals.get("foo"), Some(Value::Int(42))));
    }
}

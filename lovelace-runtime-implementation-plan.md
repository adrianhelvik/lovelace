# Lovelace Runtime Implementation Plan

## Overview

Implement a runtime for Lovelace, a music DSL combining signal processing, pattern sequencing, and song arrangement with functional
programming. The existing codebase has a complete lexer and parser producing a rich AST.

## Architecture Decision

**Bytecode VM with native stdlib** - balances live coding requirements (fast iteration) with audio performance (native
oscillators/filters).

```
Source → Lexer → Parser → AST → HIR → Type Check → Bytecode → VM
↓
Audio Engine ← Native Stdlib
```

## Module Structure

```
src/
├── lexer/          # Existing
├── parser/         # Existing
│
├── types/          # NEW: Type system
│   ├── mod.rs      # Type representation
│   ├── infer.rs    # Hindley-Milner inference
│   ├── check.rs    # Type checking pass
│   └── musical.rs  # Musical type operations (Pitch arithmetic, Duration math)
│
├── hir/            # NEW: High-level IR
│   ├── mod.rs      # HIR node definitions
│   ├── lower.rs    # AST → HIR transformation
│   └── resolve.rs  # Name resolution, scope building
│
├── codegen/        # NEW: Bytecode generation
│   ├── mod.rs
│   ├── bytecode.rs # OpCode definitions
│   └── emit.rs     # HIR → bytecode emission
│
├── vm/             # NEW: Virtual machine
│   ├── mod.rs
│   ├── value.rs    # Runtime value representation
│   ├── stack.rs    # Operand stack
│   ├── dispatch.rs # Instruction dispatch loop
│   └── gc.rs       # Mark-and-sweep garbage collector
│
├── audio/          # NEW: Audio engine
│   ├── mod.rs
│   ├── graph.rs    # Signal graph (nodes, topology, hot-swap)
│   ├── buffer.rs   # Buffer pool (pre-allocated, no alloc in audio thread)
│   ├── scheduler.rs # Event scheduling (musical time → samples)
│   └── voice.rs    # Voice management (polyphony, stealing)
│
├── runtime/        # NEW: Runtime support
│   ├── mod.rs
│   ├── context.rs  # Hierarchical context (ctx inheritance, transitions)
│   ├── pattern.rs  # Pattern evaluation (lazy, streaming)
│   └── builtins.rs # Built-in functions (math, array, time)
│
└── stdlib/         # NEW: Standard library (native Rust)
├── mod.rs
├── osc.rs      # saw, sine, square, tri, noise, wavetable
├── filter.rs   # lpf, hpf, bpf, svf, comb
├── env.rs      # adsr, ar, lfo
└── fx.rs       # reverb, delay, compress, drive, chorus
```

## Phase 1: Core Foundation

### 1.1 Type System (`src/types/`)

**Type representation:**
```rust
pub enum Type {
// Primitives
Int, Float, Bool, String,
// Musical (from AST literals)
Pitch, Duration, Time, Frequency, Decibel, Ratio, Key,
// Signal types
Signal(Box<Type>), Instrument, Effect,
// Compound
Array(Box<Type>), Tuple(Vec<Type>), Object(HashMap<String, Type>),
Function { params: Vec<Type>, ret: Box<Type> },
// Gradual typing
Any, Var(TypeVarId),
// Constraints
Range { base: Box<Type>, min: f64, max: f64 },
Union(Vec<Type>),
}
```

**Key operations:**
- Unification for type inference
- Subtype checking for gradual typing (`Any` matches anything)
- Range constraint validation at compile time where possible

### 1.2 HIR Lowering (`src/hir/`)

Transform AST to HIR:
- Resolve all names (variables, functions, imports)
- Desugar method calls → function calls
- Desugar `with { ... }` → object spread
- Build scope chain for context inheritance
- Attach resolved types to nodes

### 1.3 Runtime Values (`src/vm/value.rs`)

```rust
pub enum Value {
Int(i64), Float(f64), Bool(bool), String(Rc<str>),
// Musical - inline for performance
Pitch { midi: u8, cents: i8 },
Duration(DurationRepr),  // Ratio | Seconds | Samples
Frequency(f64),
Decibel(f64),
// Heap-allocated
Array(Gc<Vec<Value>>),
Object(Gc<HashMap<String, Value>>),
Closure(Gc<Closure>),
// Audio references
Signal(SignalId),
Instrument(InstrumentId),
Pattern(Gc<PatternValue>),
// Optional
None, Some(Box<Value>),
}
```

### 1.4 Bytecode (`src/codegen/bytecode.rs`)

```rust
pub enum OpCode {
// Stack
Const(u16), Pop, Dup,
// Variables
GetLocal(u16), SetLocal(u16),
GetUpvalue(u16), SetUpvalue(u16),
GetGlobal(u16), SetGlobal(u16),
GetCtx(u16),  // Context lookup with inheritance
// Operations
Add, Sub, Mul, Div, Mod, Pow, Neg,
Eq, Ne, Lt, Le, Gt, Ge,
Not, And, Or,
// Control flow
Jump(i16), JumpIfFalse(i16), Loop(i16),
Call(u8), Return,
Closure(u16, u8),
// Signal operations
Arrow,      // a -> b (signal chain)
Pipe,       // a |> f (transform)
Sequence,   // a >> b (sequential)
Parallel,   // a + b (parallel)
// Musical
MakeNote, MakeChord, MakePattern,
// Context
PushContext, PopContext,
// Audio
SpawnVoice, ScheduleEvent,
}
```

## Phase 2: Audio Engine

### 2.1 Signal Graph (`src/audio/graph.rs`)

```rust
pub struct SignalGraph {
nodes: SlotMap<NodeId, SignalNode>,
topology: Vec<NodeId>,  // Topologically sorted
buffers: BufferPool,
sample_rate: f64,
block_size: usize,
}

pub struct SignalNode {
processor: Box<dyn Processor>,
inputs: SmallVec<[NodeId; 4]>,
rate: ProcessingRate,  // Audio | Control(interval) | Event
}

pub trait Processor: Send {
fn process(&mut self, ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]);
fn set_param(&mut self, name: &str, value: f32);
fn reset(&mut self);
}
```

**Critical: Hot-swap for live coding**
- Queue node replacements
- Crossfade during block boundaries
- No allocation in audio callback

### 2.2 Buffer Pool (`src/audio/buffer.rs`)

Pre-allocate all buffers at startup:
```rust
pub struct BufferPool {
free: Vec<Box<[f32]>>,
block_size: usize,
}
```

### 2.3 Event Scheduler (`src/audio/scheduler.rs`)

```rust
pub struct Scheduler {
events: BinaryHeap<Reverse<ScheduledEvent>>,
tempo: f64,
time_sig: (u8, u8),
sample_rate: f64,
}

pub enum MusicalEvent {
NoteOn { pitch: u8, velocity: f64, voice: VoiceId },
NoteOff { voice: VoiceId },
ContextChange { name: String, value: Value },
SectionStart { id: SectionId },
}
```

Convert musical time → sample-accurate timing:
- `beat(n)` → samples based on tempo
- `bar(n)` → samples based on tempo + time signature
- Handle tempo transitions (interpolate)

## Phase 3: Musical Runtime

### 3.1 Context System (`src/runtime/context.rs`)

```rust
pub struct Context {
values: HashMap<String, ContextValue>,
parent: Option<Rc<Context>>,
}

pub struct ContextValue {
value: Value,
transition: Option<Transition>,  // For tempo ramps, etc.
}

pub struct Transition {
start: Value, end: Value,
duration: Duration,
easing: EasingFn,
start_time: Time,
}
```

Lookup traverses parent chain. Transitions interpolate based on current time.

### 3.2 Pattern Evaluation (`src/runtime/pattern.rs`)

Lazy evaluation - don't materialize entire patterns upfront:
```rust
pub struct PatternEvaluator {
context: Rc<Context>,
}

impl PatternEvaluator {
fn evaluate(&self, pattern: &PatternValue, start: Time) -> impl Iterator<Item=ScheduledEvent>
}
```

Handle:
- Notes, chords, rests
- `>>` sequential composition
- `+` parallel composition
- `|>` transforms (transpose, humanize, swing, etc.)

### 3.3 Instrument Instantiation

When track plays pattern through instrument:
1. Evaluate pattern → stream of note events
2. Schedule each NoteOn/NoteOff
3. On NoteOn: spawn voice (copy of instrument graph with note params)
4. Bind `@pitch`, `@velocity`, `@gate`, `@duration` in voice context
5. On NoteOff: release envelope, eventually deallocate voice

## Phase 4: Standard Library (Native Rust)

### 4.1 Oscillators (`src/stdlib/osc.rs`)

```rust
// All return Signal producers
fn saw(freq: f64) -> Box<dyn Processor>
fn sine(freq: f64) -> Box<dyn Processor>
fn square(freq: f64, pw: f64) -> Box<dyn Processor>
fn tri(freq: f64) -> Box<dyn Processor>
fn noise() -> Box<dyn Processor>
fn wavetable(table: &[f32], freq: f64) -> Box<dyn Processor>
```

Use SIMD where beneficial (process 4/8 samples at once).

### 4.2 Filters (`src/stdlib/filter.rs`)

```rust
fn lpf(freq: f64, res: f64) -> Box<dyn Processor>  // Butterworth or SVF
fn hpf(freq: f64, res: f64) -> Box<dyn Processor>
fn bpf(freq: f64, q: f64) -> Box<dyn Processor>
fn svf(freq: f64, res: f64, mode: FilterMode) -> Box<dyn Processor>
fn comb(delay: Duration, feedback: f64) -> Box<dyn Processor>
```

### 4.3 Envelopes (`src/stdlib/env.rs`)

```rust
fn adsr(a: Duration, d: Duration, s: f64, r: Duration) -> Box<dyn Processor>
fn ar(a: Duration, r: Duration) -> Box<dyn Processor>
fn lfo(rate: Duration, shape: WaveShape) -> Box<dyn Processor>
```

### 4.4 Effects (`src/stdlib/fx.rs`)

```rust
fn reverb(size: f64, damping: f64, mix: f64) -> Box<dyn Processor>
fn delay(time: Duration, feedback: f64, mix: f64) -> Box<dyn Processor>
fn compress(threshold: Decibel, ratio: f64, attack: Duration, release: Duration) -> Box<dyn Processor>
fn drive(amount: f64) -> Box<dyn Processor>
fn chorus(rate: Duration, depth: f64, mix: f64) -> Box<dyn Processor>
```

## Phase 5: Integration

### 5.1 Main Pipeline

```rust
pub fn run(source: &str) -> Result<AudioOutput, Error> {
// Frontend
let tokens = lexer::lex(source)?;
let ast = parser::parse(&tokens)?;

// Type check
let typed_ast = types::check(&ast)?;

// Lower to HIR
let hir = hir::lower(&typed_ast)?;

// Compile to bytecode
let chunk = codegen::compile(&hir)?;

// Execute
let mut vm = VM::new();
let result = vm.run(&chunk)?;

// If result is Song/Piece, render audio
if let Value::Song(song) = result {
let audio = render(&song, &vm.audio_engine)?;
Ok(audio)
}
}
```

### 5.2 Live Coding Support

- File watcher triggers recompilation
- Diff AST to identify changed definitions
- Hot-swap only changed signal nodes
- Crossfade to avoid clicks
- Preserve context state across reloads

## Critical Files to Modify/Create

| File | Purpose |
|------|---------|
| `src/lib.rs` | Add new module declarations |
| `src/types/mod.rs` | Type system core |
| `src/types/infer.rs` | Type inference (Hindley-Milner) |
| `src/hir/mod.rs` | HIR definitions |
| `src/hir/lower.rs` | AST → HIR |
| `src/vm/mod.rs` | VM core |
| `src/vm/value.rs` | Runtime values |
| `src/vm/dispatch.rs` | Instruction loop |
| `src/audio/graph.rs` | Signal graph |
| `src/audio/scheduler.rs` | Event timing |
| `src/runtime/context.rs` | Context inheritance |
| `src/runtime/pattern.rs` | Pattern evaluation |
| `src/stdlib/*.rs` | Native audio processors |

## Existing Files (Read-Only Reference)

| File | Contains |
|------|----------|
| `src/parser/ast.rs` | All AST node definitions (698 lines) |
| `src/lexer/token.rs` | Token definitions including musical literals |
| `SPEC.md` | Language specification (1298 lines) |
| `examples/` | Test programs for validation |

## Verification Plan

### Unit Tests
1. **Type inference**: Test unification, gradual typing, range constraints
2. **HIR lowering**: Test name resolution, desugaring
3. **Bytecode**: Test each opcode in isolation
4. **Audio**: Test oscillators against known waveforms

### Integration Tests
1. Parse and run `examples/simple.lace` - basic synth + pattern + track
2. Parse and run `examples/pop_song/song.lace` - chord progressions, multiple tracks
3. Parse and run `examples/electronic/track.lace` - higher-order instruments, macros

### Audio Validation
1. Render known patterns, compare against expected waveforms
2. Test real-time factor (must process faster than real-time)
3. Test hot-swap doesn't cause clicks/glitches

### Manual Testing
```bash
# REPL mode
cargo run -- repl

# Render to file
cargo run -- render examples/simple.lace -o output.wav

# Live coding mode
cargo run -- watch examples/simple.lace
```

## Implementation Order

1. **Week 1-2**: Types + HIR (can test with pretty-printer)
2. **Week 3-4**: VM core + bytecode (can run simple expressions)
3. **Week 5-6**: Audio engine skeleton + basic oscillators
4. **Week 7-8**: Context system + pattern evaluation
5. **Week 9-10**: Full stdlib + effects
6. **Week 11-12**: Integration + live coding support

full transcript at: /Users/adrian/.claude/projects/-Users-adrian-Projects-lovelace/7a191b2a-a9f4-4e55-95be-e88f6ff60377.jsonl

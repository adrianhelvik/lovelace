//! Instruction dispatch loop for the Lovelace VM.

use std::collections::HashMap;
use std::rc::Rc;

use super::gc::{Gc, GcHeap};
use super::stack::{CallFrame, Stack};
use super::value::{DurationRepr, PatternEvent, PatternValue, SectionValue, SignalId, SongValue, TrackValue, Value};
use super::{Chunk, Closure, Function, Globals, NativeFunction, RuntimeError, Upvalue};
use crate::audio::{AudioConfig, AudioEngine, MusicalEvent, ScheduledEvent};

/// Opcodes for the Lovelace VM.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpCode {
    // Constants and stack
    Const = 0,
    ConstLong = 1,
    Pop = 2,
    Dup = 3,

    // Variables
    GetLocal = 10,
    SetLocal = 11,
    GetUpvalue = 12,
    SetUpvalue = 13,
    GetGlobal = 14,
    SetGlobal = 15,
    DefineGlobal = 16,
    GetCtx = 17,

    // Arithmetic
    Add = 20,
    Sub = 21,
    Mul = 22,
    Div = 23,
    Mod = 24,
    Pow = 25,
    Neg = 26,

    // Comparison
    Eq = 30,
    Ne = 31,
    Lt = 32,
    Le = 33,
    Gt = 34,
    Ge = 35,

    // Logical
    Not = 40,
    And = 41,
    Or = 42,

    // Control flow
    Jump = 50,
    JumpIfFalse = 51,
    JumpIfTrue = 52,
    Loop = 53,

    // Functions
    Call = 60,
    Return = 61,
    Closure = 62,

    // Signal operations
    Arrow = 70,
    Pipe = 71,
    Sequence = 72,
    Parallel = 73,

    // Musical
    MakePitch = 80,
    MakeDuration = 81,
    MakeRatio = 82,
    MakeArray = 83,
    MakeObject = 84,
    MakePattern = 85,
    MakeTrack = 86,
    MakeSection = 87,
    MakeSong = 88,
    MakeTrackWithEffects = 89,

    // Context
    PushContext = 90,
    PopContext = 91,

    // Misc
    Print = 100,
    None = 101,
    True = 102,
    False = 103,

    // Array/Object operations
    GetIndex = 110,
    SetIndex = 111,
    GetProperty = 112,
    SetProperty = 113,

    // Duration
    SetDuration = 120,
}

impl From<u8> for OpCode {
    fn from(byte: u8) -> Self {
        unsafe { std::mem::transmute(byte) }
    }
}

/// The virtual machine.
pub struct VM {
    stack: Stack,
    frames: Vec<CallFrame>,
    globals: Globals,
    heap: GcHeap,
    closures: Vec<Gc<Closure>>,
    open_upvalues: Vec<Gc<Upvalue>>,
    context_stack: Vec<HashMap<String, Value>>,
    /// Native functions registered with the VM.
    natives: HashMap<String, Gc<NativeFunction>>,
    /// Optional audio engine for signal processing.
    pub audio: Option<AudioEngine>,
}

impl VM {
    pub fn new() -> Self {
        let mut vm = Self {
            stack: Stack::new(),
            frames: Vec::with_capacity(64),
            globals: Globals::new(),
            heap: GcHeap::new(),
            closures: Vec::new(),
            open_upvalues: Vec::new(),
            context_stack: vec![HashMap::new()],
            natives: HashMap::new(),
            audio: None,
        };
        vm.register_natives();
        vm
    }

    /// Configure the VM with an audio engine.
    pub fn with_audio(mut self, config: AudioConfig) -> Self {
        self.audio = Some(AudioEngine::new(config));
        self.register_audio_natives();
        self
    }

    fn register_natives(&mut self) {
        // Math functions
        self.define_native("sin", 1, |_, args| {
            Ok(Value::Float(args[0].as_float().unwrap_or(0.0).sin()))
        });
        self.define_native("cos", 1, |_, args| {
            Ok(Value::Float(args[0].as_float().unwrap_or(0.0).cos()))
        });
        self.define_native("sqrt", 1, |_, args| {
            Ok(Value::Float(args[0].as_float().unwrap_or(0.0).sqrt()))
        });
        self.define_native("abs", 1, |_, args| {
            Ok(Value::Float(args[0].as_float().unwrap_or(0.0).abs()))
        });
        self.define_native("floor", 1, |_, args| {
            Ok(Value::Float(args[0].as_float().unwrap_or(0.0).floor()))
        });
        self.define_native("ceil", 1, |_, args| {
            Ok(Value::Float(args[0].as_float().unwrap_or(0.0).ceil()))
        });
        self.define_native("round", 1, |_, args| {
            Ok(Value::Float(args[0].as_float().unwrap_or(0.0).round()))
        });
        self.define_native("min", 2, |_, args| {
            let a = args[0].as_float().unwrap_or(0.0);
            let b = args[1].as_float().unwrap_or(0.0);
            Ok(Value::Float(a.min(b)))
        });
        self.define_native("max", 2, |_, args| {
            let a = args[0].as_float().unwrap_or(0.0);
            let b = args[1].as_float().unwrap_or(0.0);
            Ok(Value::Float(a.max(b)))
        });
        self.define_native("clamp", 3, |_, args| {
            let x = args[0].as_float().unwrap_or(0.0);
            let min = args[1].as_float().unwrap_or(0.0);
            let max = args[2].as_float().unwrap_or(1.0);
            Ok(Value::Float(x.clamp(min, max)))
        });
        self.define_native("lerp", 3, |_, args| {
            let a = args[0].as_float().unwrap_or(0.0);
            let b = args[1].as_float().unwrap_or(0.0);
            let t = args[2].as_float().unwrap_or(0.0);
            Ok(Value::Float(a + (b - a) * t))
        });

        // Array functions
        self.define_native("len", 1, |_, args| match &args[0] {
            Value::Array(arr) => Ok(Value::Int(arr.len() as i64)),
            Value::String(s) => Ok(Value::Int(s.len() as i64)),
            _ => Err(RuntimeError::new("len() requires array or string")),
        });

        // Musical functions
        self.define_native("beat", 1, |_, args| {
            let n = args[0].as_float().unwrap_or(1.0);
            Ok(Value::Duration(DurationRepr::Beats(n)))
        });
        self.define_native("bar", 1, |_, args| {
            let n = args[0].as_float().unwrap_or(1.0);
            Ok(Value::Duration(DurationRepr::Bars(n)))
        });
        self.define_native("ms", 1, |_, args| {
            let n = args[0].as_float().unwrap_or(0.0);
            Ok(Value::Duration(DurationRepr::Milliseconds(n)))
        });
        self.define_native("s", 1, |_, args| {
            let n = args[0].as_float().unwrap_or(0.0);
            Ok(Value::Duration(DurationRepr::Seconds(n)))
        });
        self.define_native("hz", 1, |_, args| {
            let n = args[0].as_float().unwrap_or(440.0);
            Ok(Value::Frequency(n))
        });
        self.define_native("db", 1, |_, args| {
            let n = args[0].as_float().unwrap_or(0.0);
            Ok(Value::Decibel(n))
        });

        // Debugging
        self.define_native("print", 1, |_, args| {
            println!("{}", args[0]);
            Ok(Value::None)
        });
        self.define_native("dbg", 1, |_, args| {
            println!("[dbg] {:?}", args[0]);
            Ok(args[0].clone())
        });
    }

    fn define_native(
        &mut self,
        name: &str,
        arity: u8,
        func: fn(&mut VM, &[Value]) -> Result<Value, RuntimeError>,
    ) {
        let native = NativeFunction {
            name: name.to_string(),
            arity,
            func,
        };
        let gc = self.heap.alloc(native);
        self.natives.insert(name.to_string(), gc);
        self.globals
            .define(name.to_string(), Value::NativeFunction(gc));
    }

    /// Register audio-related native functions (oscillators, filters, etc.)
    fn register_audio_natives(&mut self) {
        use crate::stdlib::{Saw, Sine, Square, Triangle, Noise, Lpf, Hpf, Bpf};

        // Oscillators - create graph nodes, return Signal
        self.define_native("saw", 1, |vm, args| {
            let freq = args[0].as_float().unwrap_or(440.0);
            let processor = Box::new(Saw::new(freq));

            let audio = vm.audio.as_mut()
                .ok_or_else(|| RuntimeError::new("no audio engine"))?;
            let node_id = audio.graph.add_node(processor);

            Ok(Value::Signal(SignalId(node_id.0)))
        });

        self.define_native("sine", 1, |vm, args| {
            let freq = args[0].as_float().unwrap_or(440.0);
            let processor = Box::new(Sine::new(freq));

            let audio = vm.audio.as_mut()
                .ok_or_else(|| RuntimeError::new("no audio engine"))?;
            let node_id = audio.graph.add_node(processor);

            Ok(Value::Signal(SignalId(node_id.0)))
        });

        self.define_native("square", 1, |vm, args| {
            let freq = args[0].as_float().unwrap_or(440.0);
            let processor = Box::new(Square::new(freq));

            let audio = vm.audio.as_mut()
                .ok_or_else(|| RuntimeError::new("no audio engine"))?;
            let node_id = audio.graph.add_node(processor);

            Ok(Value::Signal(SignalId(node_id.0)))
        });

        self.define_native("triangle", 1, |vm, args| {
            let freq = args[0].as_float().unwrap_or(440.0);
            let processor = Box::new(Triangle::new(freq));

            let audio = vm.audio.as_mut()
                .ok_or_else(|| RuntimeError::new("no audio engine"))?;
            let node_id = audio.graph.add_node(processor);

            Ok(Value::Signal(SignalId(node_id.0)))
        });

        self.define_native("noise", 0, |vm, _args| {
            let processor = Box::new(Noise::new());

            let audio = vm.audio.as_mut()
                .ok_or_else(|| RuntimeError::new("no audio engine"))?;
            let node_id = audio.graph.add_node(processor);

            Ok(Value::Signal(SignalId(node_id.0)))
        });

        // Filters - these create filter nodes but need to be connected to inputs
        self.define_native("lpf", 2, |vm, args| {
            let freq = args[0].as_float().unwrap_or(1000.0);
            let res = args[1].as_float().unwrap_or(0.5);
            let processor = Box::new(Lpf::new(freq, res));

            let audio = vm.audio.as_mut()
                .ok_or_else(|| RuntimeError::new("no audio engine"))?;
            let node_id = audio.graph.add_node(processor);

            Ok(Value::Signal(SignalId(node_id.0)))
        });

        self.define_native("hpf", 2, |vm, args| {
            let freq = args[0].as_float().unwrap_or(1000.0);
            let res = args[1].as_float().unwrap_or(0.5);
            let processor = Box::new(Hpf::new(freq, res));

            let audio = vm.audio.as_mut()
                .ok_or_else(|| RuntimeError::new("no audio engine"))?;
            let node_id = audio.graph.add_node(processor);

            Ok(Value::Signal(SignalId(node_id.0)))
        });

        self.define_native("bpf", 2, |vm, args| {
            let freq = args[0].as_float().unwrap_or(1000.0);
            let q = args[1].as_float().unwrap_or(1.0);
            let processor = Box::new(Bpf::new(freq, q));

            let audio = vm.audio.as_mut()
                .ok_or_else(|| RuntimeError::new("no audio engine"))?;
            let node_id = audio.graph.add_node(processor);

            Ok(Value::Signal(SignalId(node_id.0)))
        });

        // Playback function - schedules a song for audio rendering
        self.define_native("play", 1, |vm, args| {
            let song = match &args[0] {
                Value::Song(s) => s.clone(),
                _ => return Err(RuntimeError::new("play() requires a Song argument")),
            };

            let audio = vm.audio.as_mut()
                .ok_or_else(|| RuntimeError::new("no audio engine for playback"))?;

            // Set song tempo
            audio.set_tempo(song.tempo);
            audio.set_time_signature(song.time_sig.0, song.time_sig.1);

            let mut current_beat: f64 = 0.0;

            // Process each section
            for section_val in &song.sections {
                let section = match section_val {
                    Value::Section(s) => s.clone(),
                    _ => continue,
                };

                // Apply section tempo if specified
                if let Some(tempo_val) = &section.tempo {
                    if let Some(t) = tempo_val.as_float() {
                        audio.set_tempo(t);
                    }
                }

                // Clear effects from previous section
                audio.clear_effects();

                // Process each track in section
                for track_val in &section.tracks {
                    let track = match track_val {
                        Value::Track(t) => t.clone(),
                        _ => continue,
                    };

                    // Extract track effects and add to active effects
                    if let Some(effects) = &track.effects {
                        if let Value::Signal(signal_id) = effects {
                            audio.add_effect(crate::audio::NodeId(signal_id.0));
                        }
                    }

                    // Get pattern from track
                    let pattern = match &track.pattern {
                        Value::Pattern(p) => p.clone(),
                        _ => continue,
                    };

                    // Schedule each pattern event
                    for event in &pattern.elements {
                        match event {
                            PatternEvent::Note { pitch, duration, velocity, offset } => {
                                // Convert pitch to MIDI
                                let midi = match pitch {
                                    Value::Pitch { midi, .. } => *midi,
                                    Value::Int(n) => (*n).clamp(0, 127) as u8,
                                    _ => 60, // Default to C4
                                };

                                // Convert duration to beats
                                let dur_beats = duration
                                    .duration_to_seconds(audio.tempo, audio.time_sig)
                                    .map(|s| s * audio.tempo / 60.0)
                                    .unwrap_or(1.0);

                                let start_beat = current_beat + offset;
                                let dur_samples = audio.beats_to_samples(dur_beats);
                                let start_samples = audio.beats_to_samples(start_beat);

                                audio.schedule_note(midi, *velocity, start_samples, dur_samples);
                            }
                            PatternEvent::Chord { pitches, duration, velocity, offset } => {
                                let dur_beats = duration
                                    .duration_to_seconds(audio.tempo, audio.time_sig)
                                    .map(|s| s * audio.tempo / 60.0)
                                    .unwrap_or(1.0);

                                let start_beat = current_beat + offset;
                                let dur_samples = audio.beats_to_samples(dur_beats);
                                let start_samples = audio.beats_to_samples(start_beat);

                                for pitch in pitches {
                                    let midi = match pitch {
                                        Value::Pitch { midi, .. } => *midi,
                                        Value::Int(n) => (*n).clamp(0, 127) as u8,
                                        _ => 60,
                                    };
                                    audio.schedule_note(midi, *velocity, start_samples, dur_samples);
                                }
                            }
                            PatternEvent::Rest { .. } => {
                                // Rests don't produce events, they just take up time
                            }
                        }
                    }
                }

                // Calculate section duration and advance current_beat
                // For now, assume 4 bars (16 beats) per section
                let section_dur_beats = section.duration
                    .as_ref()
                    .and_then(|d| d.duration_to_seconds(audio.tempo, audio.time_sig))
                    .map(|s| s * audio.tempo / 60.0)
                    .unwrap_or(16.0);

                current_beat += section_dur_beats;
            }

            Ok(Value::None)
        });
    }

    /// Run a compiled chunk.
    pub fn run(&mut self, chunk: &Chunk) -> Result<Value, RuntimeError> {
        // Create a main function from the chunk
        let function = Function {
            chunk: chunk.clone(),
            name: "<main>".to_string(),
            arity: 0,
            upvalue_count: 0,
        };
        let func_gc = self.heap.alloc(function);
        let closure = Closure::new(func_gc);
        let closure_gc = self.heap.alloc(closure);

        self.closures.push(closure_gc);
        self.stack.push(Value::Closure(closure_gc));
        self.frames.push(CallFrame::new(0, 0));

        self.dispatch()
    }

    /// Main dispatch loop.
    fn dispatch(&mut self) -> Result<Value, RuntimeError> {
        loop {
            if self.frames.is_empty() {
                return Ok(if self.stack.is_empty() {
                    Value::None
                } else {
                    self.stack.pop()
                });
            }

            let frame = self.frames.last_mut().unwrap();
            let closure = &self.closures[frame.closure_idx];
            let chunk = &closure.function.chunk;

            if frame.ip >= chunk.code.len() {
                return Ok(Value::None);
            }

            let op = OpCode::from(chunk.code[frame.ip]);
            frame.ip += 1;

            match op {
                OpCode::Const => {
                    let idx = chunk.code[frame.ip] as u16;
                    frame.ip += 1;
                    let value = chunk.constants[idx as usize].clone();
                    self.stack.push(value);
                }

                OpCode::ConstLong => {
                    let idx = chunk.read_u16(frame.ip);
                    frame.ip += 2;
                    let value = chunk.constants[idx as usize].clone();
                    self.stack.push(value);
                }

                OpCode::Pop => {
                    self.stack.pop();
                }

                OpCode::Dup => {
                    self.stack.dup();
                }

                OpCode::GetLocal => {
                    let slot = chunk.code[frame.ip] as usize;
                    frame.ip += 1;
                    let bp = frame.bp;
                    let value = self.stack.get(bp + slot).clone();
                    self.stack.push(value);
                }

                OpCode::SetLocal => {
                    let slot = chunk.code[frame.ip] as usize;
                    frame.ip += 1;
                    let bp = frame.bp;
                    let value = self.stack.peek().clone();
                    self.stack.set(bp + slot, value);
                }

                OpCode::GetUpvalue => {
                    let idx = chunk.code[frame.ip] as usize;
                    frame.ip += 1;
                    let upvalue = &closure.upvalues[idx];
                    let value = match &**upvalue {
                        Upvalue::Open(slot) => self.stack.get(*slot).clone(),
                        Upvalue::Closed(v) => v.clone(),
                    };
                    self.stack.push(value);
                }

                OpCode::SetUpvalue => {
                    let idx = chunk.code[frame.ip] as usize;
                    frame.ip += 1;
                    let value = self.stack.peek().clone();
                    let upvalue = &closure.upvalues[idx];
                    match &**upvalue {
                        Upvalue::Open(slot) => {
                            self.stack.set(*slot, value);
                        }
                        Upvalue::Closed(_) => {
                            // Need to handle closed upvalues differently
                            // This is simplified - proper implementation would
                            // need interior mutability
                        }
                    }
                }

                OpCode::GetGlobal => {
                    let idx = chunk.read_u16(frame.ip);
                    frame.ip += 2;
                    let name = match &chunk.constants[idx as usize] {
                        Value::String(s) => s.clone(),
                        _ => return Err(RuntimeError::new("invalid global name")),
                    };
                    if let Some(value) = self.globals.get(&name) {
                        self.stack.push(value.clone());
                    } else {
                        return Err(RuntimeError::new(format!("undefined variable: {}", name)));
                    }
                }

                OpCode::SetGlobal => {
                    let idx = chunk.read_u16(frame.ip);
                    frame.ip += 2;
                    let name = match &chunk.constants[idx as usize] {
                        Value::String(s) => s.to_string(),
                        _ => return Err(RuntimeError::new("invalid global name")),
                    };
                    let value = self.stack.peek().clone();
                    if !self.globals.set(&name, value) {
                        return Err(RuntimeError::new(format!("undefined variable: {}", name)));
                    }
                }

                OpCode::DefineGlobal => {
                    let idx = chunk.read_u16(frame.ip);
                    frame.ip += 2;
                    let name = match &chunk.constants[idx as usize] {
                        Value::String(s) => s.to_string(),
                        _ => return Err(RuntimeError::new("invalid global name")),
                    };
                    let value = self.stack.pop();
                    self.globals.define(name, value);
                }

                OpCode::GetCtx => {
                    let idx = chunk.read_u16(frame.ip);
                    frame.ip += 2;
                    let name = match &chunk.constants[idx as usize] {
                        Value::String(s) => s.to_string(),
                        _ => return Err(RuntimeError::new("invalid context name")),
                    };
                    // Search context stack from top to bottom
                    let mut found = None;
                    for ctx in self.context_stack.iter().rev() {
                        if let Some(v) = ctx.get(&name) {
                            found = Some(v.clone());
                            break;
                        }
                    }
                    self.stack.push(found.unwrap_or(Value::None));
                }

                OpCode::Add => self.binary_op(|a, b| match (a, b) {
                    (Value::Int(x), Value::Int(y)) => Ok(Value::Int(*x + *y)),
                    (Value::Float(x), Value::Float(y)) => Ok(Value::Float(*x + *y)),
                    (Value::Int(x), Value::Float(y)) => Ok(Value::Float(*x as f64 + *y)),
                    (Value::Float(x), Value::Int(y)) => Ok(Value::Float(*x + *y as f64)),
                    (Value::String(x), Value::String(y)) => {
                        Ok(Value::String(Rc::from(format!("{}{}", x, y))))
                    }
                    (Value::Pitch { midi, cents }, Value::Int(n)) => Ok(Value::Pitch {
                        midi: (*midi as i64 + *n).clamp(0, 127) as u8,
                        cents: *cents,
                    }),
                    (Value::Duration(d1), Value::Duration(d2)) => {
                        // Simplified: just add seconds
                        let s1 = d1.to_seconds(120.0, (4, 4));
                        let s2 = d2.to_seconds(120.0, (4, 4));
                        Ok(Value::Duration(DurationRepr::Seconds(s1 + s2)))
                    }
                    _ => Err(RuntimeError::new(format!(
                        "cannot add {} and {}",
                        a.type_name(),
                        b.type_name()
                    ))),
                })?,

                OpCode::Sub => self.binary_op(|a, b| match (a, b) {
                    (Value::Int(x), Value::Int(y)) => Ok(Value::Int(*x - *y)),
                    (Value::Float(x), Value::Float(y)) => Ok(Value::Float(*x - *y)),
                    (Value::Int(x), Value::Float(y)) => Ok(Value::Float(*x as f64 - *y)),
                    (Value::Float(x), Value::Int(y)) => Ok(Value::Float(*x - *y as f64)),
                    (Value::Pitch { midi: m1, .. }, Value::Pitch { midi: m2, .. }) => {
                        Ok(Value::Int(*m1 as i64 - *m2 as i64))
                    }
                    _ => Err(RuntimeError::new(format!(
                        "cannot subtract {} and {}",
                        a.type_name(),
                        b.type_name()
                    ))),
                })?,

                OpCode::Mul => self.binary_op(|a, b| match (a, b) {
                    (Value::Int(x), Value::Int(y)) => Ok(Value::Int(*x * *y)),
                    (Value::Float(x), Value::Float(y)) => Ok(Value::Float(*x * *y)),
                    (Value::Int(x), Value::Float(y)) => Ok(Value::Float(*x as f64 * *y)),
                    (Value::Float(x), Value::Int(y)) => Ok(Value::Float(*x * *y as f64)),
                    _ => Err(RuntimeError::new(format!(
                        "cannot multiply {} and {}",
                        a.type_name(),
                        b.type_name()
                    ))),
                })?,

                OpCode::Div => self.binary_op(|a, b| match (a, b) {
                    (Value::Int(x), Value::Int(y)) => {
                        if *y == 0 {
                            Err(RuntimeError::new("division by zero"))
                        } else {
                            Ok(Value::Int(*x / *y))
                        }
                    }
                    (Value::Float(x), Value::Float(y)) => Ok(Value::Float(*x / *y)),
                    (Value::Int(x), Value::Float(y)) => Ok(Value::Float(*x as f64 / *y)),
                    (Value::Float(x), Value::Int(y)) => Ok(Value::Float(*x / *y as f64)),
                    _ => Err(RuntimeError::new(format!(
                        "cannot divide {} and {}",
                        a.type_name(),
                        b.type_name()
                    ))),
                })?,

                OpCode::Mod => self.binary_op(|a, b| match (a, b) {
                    (Value::Int(x), Value::Int(y)) => {
                        if *y == 0 {
                            Err(RuntimeError::new("modulo by zero"))
                        } else {
                            Ok(Value::Int(*x % *y))
                        }
                    }
                    (Value::Float(x), Value::Float(y)) => Ok(Value::Float(*x % *y)),
                    _ => Err(RuntimeError::new(format!(
                        "cannot modulo {} and {}",
                        a.type_name(),
                        b.type_name()
                    ))),
                })?,

                OpCode::Pow => self.binary_op(|a, b| {
                    let x = a.as_float().ok_or_else(|| {
                        RuntimeError::new(format!("cannot raise {} to power", a.type_name()))
                    })?;
                    let y = b.as_float().ok_or_else(|| {
                        RuntimeError::new(format!("cannot use {} as exponent", b.type_name()))
                    })?;
                    Ok(Value::Float(x.powf(y)))
                })?,

                OpCode::Neg => {
                    let value = self.stack.pop();
                    let result = match value {
                        Value::Int(n) => Value::Int(-n),
                        Value::Float(f) => Value::Float(-f),
                        Value::Decibel(d) => Value::Decibel(-d),
                        _ => {
                            return Err(RuntimeError::new(format!(
                                "cannot negate {}",
                                value.type_name()
                            )))
                        }
                    };
                    self.stack.push(result);
                }

                OpCode::Eq => self.binary_op(|a, b| Ok(Value::Bool(a == b)))?,

                OpCode::Ne => self.binary_op(|a, b| Ok(Value::Bool(a != b)))?,

                OpCode::Lt => self.comparison_op(|a, b| a < b)?,
                OpCode::Le => self.comparison_op(|a, b| a <= b)?,
                OpCode::Gt => self.comparison_op(|a, b| a > b)?,
                OpCode::Ge => self.comparison_op(|a, b| a >= b)?,

                OpCode::Not => {
                    let value = self.stack.pop();
                    self.stack.push(Value::Bool(!value.is_truthy()));
                }

                OpCode::And | OpCode::Or => {
                    // These are typically handled by jumps, but support direct evaluation
                    let b = self.stack.pop();
                    let a = self.stack.pop();
                    let result = if op == OpCode::And {
                        a.is_truthy() && b.is_truthy()
                    } else {
                        a.is_truthy() || b.is_truthy()
                    };
                    self.stack.push(Value::Bool(result));
                }

                OpCode::Jump => {
                    let offset = chunk.read_u16(frame.ip) as i16;
                    frame.ip = (frame.ip as isize + offset as isize) as usize;
                }

                OpCode::JumpIfFalse => {
                    let offset = chunk.read_u16(frame.ip) as i16;
                    frame.ip += 2;
                    if !self.stack.peek().is_truthy() {
                        frame.ip = (frame.ip as isize + offset as isize - 2) as usize;
                    }
                }

                OpCode::JumpIfTrue => {
                    let offset = chunk.read_u16(frame.ip) as i16;
                    frame.ip += 2;
                    if self.stack.peek().is_truthy() {
                        frame.ip = (frame.ip as isize + offset as isize - 2) as usize;
                    }
                }

                OpCode::Loop => {
                    let offset = chunk.read_u16(frame.ip);
                    frame.ip = frame.ip - offset as usize;
                }

                OpCode::Call => {
                    let arg_count = chunk.code[frame.ip] as usize;
                    frame.ip += 1;
                    self.call_value(arg_count)?;
                }

                OpCode::Return => {
                    let result = self.stack.pop();
                    let frame = self.frames.pop().unwrap();

                    if self.frames.is_empty() {
                        return Ok(result);
                    }

                    // Close upvalues
                    self.close_upvalues(frame.bp);

                    // Restore stack
                    self.stack.truncate(frame.bp);
                    self.stack.push(result);
                }

                OpCode::Closure => {
                    // Extract data from frame first to avoid borrow conflicts
                    let (idx, upvalue_count, bp, closure_idx) = {
                        let frame = self.frames.last_mut().unwrap();
                        let closure = &self.closures[frame.closure_idx];
                        let chunk = &closure.function.chunk;
                        let idx = chunk.read_u16(frame.ip);
                        frame.ip += 2;
                        let upvalue_count = chunk.code[frame.ip];
                        frame.ip += 1;
                        (idx, upvalue_count, frame.bp, frame.closure_idx)
                    };

                    let func = {
                        let closure = &self.closures[closure_idx];
                        match &closure.function.chunk.constants[idx as usize] {
                            Value::Closure(c) => c.function,
                            _ => return Err(RuntimeError::new("invalid closure constant")),
                        }
                    };

                    let mut new_closure = Closure::new(func);

                    for _ in 0..upvalue_count as usize {
                        let (is_local, index) = {
                            let frame = self.frames.last_mut().unwrap();
                            let closure = &self.closures[frame.closure_idx];
                            let chunk = &closure.function.chunk;
                            let is_local = chunk.code[frame.ip] != 0;
                            frame.ip += 1;
                            let index = chunk.code[frame.ip] as usize;
                            frame.ip += 1;
                            (is_local, index)
                        };

                        let upvalue = if is_local {
                            self.capture_upvalue(bp + index)
                        } else {
                            self.closures[closure_idx].upvalues[index]
                        };
                        new_closure.upvalues.push(upvalue);
                    }

                    let closure_gc = self.heap.alloc(new_closure);
                    self.closures.push(closure_gc);
                    self.stack.push(Value::Closure(closure_gc));
                }

                OpCode::Arrow | OpCode::Pipe => {
                    // Signal connection: from -> to (connects output of from to input of to)
                    let right = self.stack.pop();
                    let left = self.stack.pop();

                    match (&left, &right) {
                        (Value::Signal(from_id), Value::Signal(to_id)) => {
                            // Connect in graph
                            if let Some(audio) = &mut self.audio {
                                let from = crate::audio::NodeId(from_id.0);
                                let to = crate::audio::NodeId(to_id.0);
                                audio.graph.connect(from, to);
                            }
                            // Return the destination signal
                            self.stack.push(right);
                        }
                        _ => {
                            // Non-signal arrow - just return right value
                            self.stack.push(right);
                        }
                    }
                }

                OpCode::Sequence => {
                    // Signal sequencing: for now, treat as connection
                    // Full implementation would schedule sequentially
                    let right = self.stack.pop();
                    let left = self.stack.pop();

                    match (&left, &right) {
                        (Value::Signal(from_id), Value::Signal(to_id)) => {
                            if let Some(audio) = &mut self.audio {
                                let from = crate::audio::NodeId(from_id.0);
                                let to = crate::audio::NodeId(to_id.0);
                                audio.graph.connect(from, to);
                            }
                            self.stack.push(right);
                        }
                        _ => {
                            self.stack.push(right);
                        }
                    }
                }

                OpCode::Parallel => {
                    // Signal mixing: combine signals with a mixer
                    let right = self.stack.pop();
                    let left = self.stack.pop();

                    match (&left, &right) {
                        (Value::Signal(a_id), Value::Signal(b_id)) => {
                            if let Some(audio) = &mut self.audio {
                                use crate::stdlib::Mixer;

                                // Create mixer node
                                let mixer = audio.graph.add_node(Box::new(Mixer::new()));

                                // Connect both signals to mixer
                                let a = crate::audio::NodeId(a_id.0);
                                let b = crate::audio::NodeId(b_id.0);
                                audio.graph.connect(a, mixer);
                                audio.graph.connect(b, mixer);

                                self.stack.push(Value::Signal(SignalId(mixer.0)));
                            } else {
                                // No audio engine, just return left
                                self.stack.push(left);
                            }
                        }
                        _ => {
                            self.stack.push(left);
                        }
                    }
                }

                OpCode::MakePitch => {
                    let cents = self.stack.pop().as_int().unwrap_or(0) as i8;
                    let midi = self.stack.pop().as_int().unwrap_or(60) as u8;
                    self.stack.push(Value::Pitch { midi, cents });
                }

                OpCode::MakeDuration => {
                    let unit = chunk.code[frame.ip];
                    frame.ip += 1;
                    let value = self.stack.pop().as_float().unwrap_or(1.0);
                    let dur = match unit {
                        0 => DurationRepr::Seconds(value),
                        1 => DurationRepr::Milliseconds(value),
                        2 => DurationRepr::Bars(value),
                        3 => DurationRepr::Beats(value),
                        _ => DurationRepr::Seconds(value),
                    };
                    self.stack.push(Value::Duration(dur));
                }

                OpCode::MakeRatio => {
                    let denom = self.stack.pop().as_int().unwrap_or(1);
                    let num = self.stack.pop().as_int().unwrap_or(0);
                    self.stack.push(Value::Ratio { num, denom });
                }

                OpCode::MakeArray => {
                    let count = chunk.read_u16(frame.ip) as usize;
                    frame.ip += 2;
                    let mut arr = Vec::with_capacity(count);
                    for _ in 0..count {
                        arr.push(self.stack.pop());
                    }
                    arr.reverse();
                    let gc = self.heap.alloc(arr);
                    self.stack.push(Value::Array(gc));
                }

                OpCode::MakeObject => {
                    let count = chunk.read_u16(frame.ip) as usize;
                    frame.ip += 2;
                    let mut obj = HashMap::with_capacity(count);
                    for _ in 0..count {
                        let value = self.stack.pop();
                        let key = match self.stack.pop() {
                            Value::String(s) => s.to_string(),
                            _ => return Err(RuntimeError::new("object key must be string")),
                        };
                        obj.insert(key, value);
                    }
                    let gc = self.heap.alloc(obj);
                    self.stack.push(Value::Object(gc));
                }

                OpCode::MakePattern => {
                    let count = chunk.read_u16(frame.ip) as usize;
                    frame.ip += 2;
                    let mut elements = Vec::with_capacity(count);
                    // Pop events in reverse order
                    for _ in 0..count {
                        let event = self.stack.pop();
                        // Events are stored as objects with pitch, duration, velocity, offset
                        if let Value::Object(obj) = event {
                            let pitch = obj.get("pitch").cloned().unwrap_or(Value::None);
                            let duration = obj.get("duration").cloned().unwrap_or(Value::Duration(DurationRepr::Beats(1.0)));
                            let velocity = obj.get("velocity").and_then(|v| v.as_float()).unwrap_or(0.8);
                            let offset = obj.get("offset").and_then(|v| v.as_float()).unwrap_or(0.0);
                            let is_rest = obj.get("rest").and_then(|v| v.as_bool()).unwrap_or(false);

                            if is_rest {
                                elements.push(PatternEvent::Rest { duration, offset });
                            } else if let Some(Value::Array(pitches)) = obj.get("pitches") {
                                // Chord
                                elements.push(PatternEvent::Chord {
                                    pitches: pitches.iter().cloned().collect(),
                                    duration,
                                    velocity,
                                    offset,
                                });
                            } else {
                                // Single note
                                elements.push(PatternEvent::Note {
                                    pitch,
                                    duration,
                                    velocity,
                                    offset,
                                });
                            }
                        }
                    }
                    elements.reverse();
                    let pattern = PatternValue { elements };
                    let gc = self.heap.alloc(pattern);
                    self.stack.push(Value::Pattern(gc));
                }

                OpCode::MakeTrack => {
                    let pattern = self.stack.pop();
                    let instrument = self.stack.pop();
                    let track = TrackValue {
                        instrument,
                        pattern,
                        effects: None,
                    };
                    let gc = self.heap.alloc(track);
                    self.stack.push(Value::Track(gc));
                }

                OpCode::MakeTrackWithEffects => {
                    let effects = self.stack.pop();
                    let pattern = self.stack.pop();
                    let instrument = self.stack.pop();
                    let track = TrackValue {
                        instrument,
                        pattern,
                        effects: Some(effects),
                    };
                    let gc = self.heap.alloc(track);
                    self.stack.push(Value::Track(gc));
                }

                OpCode::MakeSection => {
                    let tracks_array = self.stack.pop();
                    let tracks = match tracks_array {
                        Value::Array(arr) => arr.iter().cloned().collect(),
                        _ => vec![tracks_array],
                    };
                    let section = SectionValue {
                        duration: None,
                        tempo: None,
                        tracks,
                    };
                    let gc = self.heap.alloc(section);
                    self.stack.push(Value::Section(gc));
                }

                OpCode::MakeSong => {
                    let count = chunk.read_u16(frame.ip) as usize;
                    frame.ip += 2;
                    let mut sections = Vec::with_capacity(count);
                    // Pop section entries (section, start_time pairs)
                    for _ in 0..count {
                        let _start_time = self.stack.pop(); // start time (for now, we'll just use sequential)
                        let section = self.stack.pop();
                        sections.push(section);
                    }
                    sections.reverse();
                    let song = SongValue {
                        tempo: 120.0,
                        time_sig: (4, 4),
                        key: None,
                        sections,
                    };
                    let gc = self.heap.alloc(song);
                    self.stack.push(Value::Song(gc));
                }

                OpCode::PushContext => {
                    self.context_stack.push(HashMap::new());
                }

                OpCode::PopContext => {
                    if self.context_stack.len() > 1 {
                        self.context_stack.pop();
                    }
                }

                OpCode::Print => {
                    let value = self.stack.pop();
                    println!("{}", value);
                    self.stack.push(Value::None);
                }

                OpCode::None => {
                    self.stack.push(Value::None);
                }

                OpCode::True => {
                    self.stack.push(Value::Bool(true));
                }

                OpCode::False => {
                    self.stack.push(Value::Bool(false));
                }

                OpCode::GetIndex => {
                    let index = self.stack.pop();
                    let object = self.stack.pop();
                    let value = match (&object, &index) {
                        (Value::Array(arr), Value::Int(i)) => {
                            let idx = if *i < 0 {
                                (arr.len() as i64 + i) as usize
                            } else {
                                *i as usize
                            };
                            arr.get(idx).cloned().unwrap_or(Value::None)
                        }
                        (Value::String(s), Value::Int(i)) => {
                            let idx = if *i < 0 {
                                (s.len() as i64 + i) as usize
                            } else {
                                *i as usize
                            };
                            s.chars()
                                .nth(idx)
                                .map(|c| Value::String(Rc::from(c.to_string())))
                                .unwrap_or(Value::None)
                        }
                        (Value::Object(obj), Value::String(key)) => {
                            obj.get(key.as_ref()).cloned().unwrap_or(Value::None)
                        }
                        _ => {
                            return Err(RuntimeError::new(format!(
                                "cannot index {} with {}",
                                object.type_name(),
                                index.type_name()
                            )))
                        }
                    };
                    self.stack.push(value);
                }

                OpCode::SetIndex => {
                    let value = self.stack.pop();
                    let index = self.stack.pop();
                    let object = self.stack.pop();
                    // TODO: Implement actual index setting with interior mutability
                    self.stack.push(value);
                }

                OpCode::GetProperty => {
                    let idx = chunk.read_u16(frame.ip);
                    frame.ip += 2;
                    let name = match &chunk.constants[idx as usize] {
                        Value::String(s) => s.to_string(),
                        _ => return Err(RuntimeError::new("invalid property name")),
                    };
                    let object = self.stack.pop();
                    let value = match &object {
                        Value::Object(obj) => obj.get(&name).cloned().unwrap_or(Value::None),
                        _ => {
                            return Err(RuntimeError::new(format!(
                                "cannot access property of {}",
                                object.type_name()
                            )))
                        }
                    };
                    self.stack.push(value);
                }

                OpCode::SetProperty => {
                    let idx = chunk.read_u16(frame.ip);
                    frame.ip += 2;
                    let _name = match &chunk.constants[idx as usize] {
                        Value::String(s) => s.to_string(),
                        _ => return Err(RuntimeError::new("invalid property name")),
                    };
                    let value = self.stack.pop();
                    let _object = self.stack.pop();
                    // Would need interior mutability to actually set
                    self.stack.push(value);
                }

                OpCode::SetDuration => {
                    let duration = self.stack.pop();
                    let value = self.stack.pop();
                    // Apply duration to Section or Track
                    match value {
                        Value::Section(section) => {
                            let mut new_section = (*section).clone();
                            new_section.duration = Some(duration);
                            let gc = self.heap.alloc(new_section);
                            self.stack.push(Value::Section(gc));
                        }
                        Value::Track(track) => {
                            // For tracks, we'd need a duration field; for now just pass through
                            self.stack.push(Value::Track(track));
                        }
                        _ => {
                            // For other values, just push back (duration doesn't apply)
                            self.stack.push(value);
                        }
                    }
                }
            }

            // Maybe run GC
            if self.heap.should_gc() {
                self.collect_garbage();
            }
        }
    }

    fn binary_op<F>(&mut self, f: F) -> Result<(), RuntimeError>
    where
        F: FnOnce(&Value, &Value) -> Result<Value, RuntimeError>,
    {
        let b = self.stack.pop();
        let a = self.stack.pop();
        let result = f(&a, &b)?;
        self.stack.push(result);
        Ok(())
    }

    fn comparison_op<F>(&mut self, f: F) -> Result<(), RuntimeError>
    where
        F: FnOnce(f64, f64) -> bool,
    {
        let b = self.stack.pop();
        let a = self.stack.pop();
        let result = match (a.as_float(), b.as_float()) {
            (Some(x), Some(y)) => f(x, y),
            _ => {
                return Err(RuntimeError::new(format!(
                    "cannot compare {} and {}",
                    a.type_name(),
                    b.type_name()
                )))
            }
        };
        self.stack.push(Value::Bool(result));
        Ok(())
    }

    fn call_value(&mut self, arg_count: usize) -> Result<(), RuntimeError> {
        let callee = self.stack.peek_at(arg_count).clone();

        match callee {
            Value::Closure(closure) => {
                if arg_count != closure.function.arity as usize {
                    return Err(RuntimeError::new(format!(
                        "expected {} arguments but got {}",
                        closure.function.arity, arg_count
                    )));
                }

                let closure_idx = self.closures.len();
                self.closures.push(closure);

                let bp = self.stack.len() - arg_count - 1;
                self.frames.push(CallFrame::new(closure_idx, bp));
                Ok(())
            }

            Value::NativeFunction(native) => {
                if arg_count != native.arity as usize {
                    return Err(RuntimeError::new(format!(
                        "expected {} arguments but got {}",
                        native.arity, arg_count
                    )));
                }

                let args = self.stack.pop_n(arg_count);
                self.stack.pop(); // Pop the function itself
                let result = (native.func)(self, &args)?;
                self.stack.push(result);
                Ok(())
            }

            _ => Err(RuntimeError::new(format!(
                "cannot call {}",
                callee.type_name()
            ))),
        }
    }

    fn capture_upvalue(&mut self, slot: usize) -> Gc<Upvalue> {
        // Check if we already have an open upvalue for this slot
        for uv in &self.open_upvalues {
            if let Upvalue::Open(s) = &**uv {
                if *s == slot {
                    return *uv;
                }
            }
        }

        // Create new upvalue
        let upvalue = self.heap.alloc(Upvalue::Open(slot));
        self.open_upvalues.push(upvalue);
        upvalue
    }

    fn close_upvalues(&mut self, last: usize) {
        let mut i = 0;
        while i < self.open_upvalues.len() {
            let uv = &self.open_upvalues[i];
            if let Upvalue::Open(slot) = &**uv {
                if *slot >= last {
                    let value = self.stack.get(*slot).clone();
                    // TODO: Actually close the upvalue with this value
                    // Would need to actually close the upvalue here
                    // This is simplified
                    self.open_upvalues.remove(i);
                    continue;
                }
            }
            i += 1;
        }
    }

    fn collect_garbage(&mut self) {
        // Mark roots
        let roots = Vec::new();

        // Stack values
        for i in 0..self.stack.len() {
            self.mark_value(self.stack.get(i));
        }

        // Globals
        for value in self.globals.values.values() {
            self.mark_value(value);
        }

        // Collect
        self.heap.collect(&roots);
    }

    fn mark_value(&self, value: &Value) {
        match value {
            Value::Array(gc) => gc.mark(),
            Value::Object(gc) => gc.mark(),
            Value::Closure(gc) => gc.mark(),
            Value::NativeFunction(gc) => gc.mark(),
            Value::Pattern(gc) => gc.mark(),
            Value::Track(gc) => gc.mark(),
            Value::Section(gc) => gc.mark(),
            Value::Song(gc) => gc.mark(),
            _ => {}
        }
    }

    /// Define a global variable.
    pub fn define_global(&mut self, name: &str, value: Value) {
        self.globals.define(name.to_string(), value);
    }

    /// Get a global variable.
    pub fn get_global(&self, name: &str) -> Option<&Value> {
        self.globals.get(name)
    }

    /// Set a context variable.
    pub fn set_context(&mut self, name: &str, value: Value) {
        if let Some(ctx) = self.context_stack.last_mut() {
            ctx.insert(name.to_string(), value);
        }
    }

    /// Get a context variable.
    pub fn get_context(&self, name: &str) -> Option<&Value> {
        for ctx in self.context_stack.iter().rev() {
            if let Some(v) = ctx.get(name) {
                return Some(v);
            }
        }
        None
    }
}

impl Default for VM {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_vm_new() {
        let vm = VM::new();
        assert!(vm.stack.is_empty());
    }

    #[test]
    fn test_simple_bytecode() {
        let mut vm = VM::new();
        let mut chunk = Chunk::new("test");

        // Push constant 42
        let idx = chunk.add_constant(Value::Int(42));
        chunk.write(OpCode::Const as u8, 1);
        chunk.write(idx as u8, 1);
        chunk.write(OpCode::Return as u8, 1);

        let result = vm.run(&chunk).unwrap();
        assert!(matches!(result, Value::Int(42)));
    }

    #[test]
    fn test_arithmetic() {
        let mut vm = VM::new();
        let mut chunk = Chunk::new("test");

        // 10 + 20
        let idx1 = chunk.add_constant(Value::Int(10));
        let idx2 = chunk.add_constant(Value::Int(20));
        chunk.write(OpCode::Const as u8, 1);
        chunk.write(idx1 as u8, 1);
        chunk.write(OpCode::Const as u8, 1);
        chunk.write(idx2 as u8, 1);
        chunk.write(OpCode::Add as u8, 1);
        chunk.write(OpCode::Return as u8, 1);

        let result = vm.run(&chunk).unwrap();
        assert!(matches!(result, Value::Int(30)));
    }

    #[test]
    fn test_comparison() {
        let mut vm = VM::new();
        let mut chunk = Chunk::new("test");

        // 10 < 20
        let idx1 = chunk.add_constant(Value::Int(10));
        let idx2 = chunk.add_constant(Value::Int(20));
        chunk.write(OpCode::Const as u8, 1);
        chunk.write(idx1 as u8, 1);
        chunk.write(OpCode::Const as u8, 1);
        chunk.write(idx2 as u8, 1);
        chunk.write(OpCode::Lt as u8, 1);
        chunk.write(OpCode::Return as u8, 1);

        let result = vm.run(&chunk).unwrap();
        assert!(matches!(result, Value::Bool(true)));
    }
}

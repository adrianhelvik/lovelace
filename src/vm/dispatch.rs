//! Instruction dispatch loop for the Lovelace VM.

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;

use super::gc::{Gc, GcHeap};
use super::stack::{CallFrame, Stack};
use super::value::{
    BusValue, ClipStripSpec, DrumKitVoices, DrumVoice, DurationRepr, PatternEvent,
    PatternValue, SampleValue, SectionValue, SignalId, SongValue, TrackValue, Value,
};
use super::{Chunk, Closure, Function, Globals, NativeFunction, RuntimeError, Upvalue};
use crate::audio::{
    AudioConfig, AudioEngine, NoteExpression, NoteExpressionCurve, NoteExpressionPoint, NoteExpressionRange,
    NoteExpressionRate, PeriodicNoteExpression,
};
use crate::audio::kit::Envelope;

/// Turns a beat of a section into the seconds where it sounds, for curves
/// that pattern transforms read: at one tempo, or through the song's beat map.
#[derive(Clone)]
enum BeatClock {
    /// Seconds per beat.
    Linear(f64),
    Map(crate::audio::beat_map::BeatMap),
}

impl BeatClock {
    fn seconds_at(&self, beat: f64) -> f64 {
        match self {
            Self::Linear(seconds_per_beat) => beat * seconds_per_beat,
            Self::Map(map) => map.seconds_at(beat),
        }
    }
}

#[derive(Clone)]
enum ResolvedDrums {
    Voice(DrumVoice),
    Kit(Rc<DrumKitVoices>),
}

/// The parts that play a synth: what `voice_recipe` makes of a synth's body.
enum VoiceRecipe {
    /// A drum or a drum kit, played through the VoiceManager.
    Drums { drums: ResolvedDrums, effects: Vec<Box<dyn crate::audio::Processor>> },
    /// A voice pool, with the envelope each note gets. `None` when the pool
    /// could not be built.
    ///
    /// The pool is boxed: its buffers, queues and voicing settings make it
    /// several times the size of every other variant.
    Voices {
        pool: Option<Box<crate::audio::SynthVoicePool>>,
        envelope: Option<Envelope>,
        effects: Vec<Box<dyn crate::audio::Processor>>,
    },
    /// A chain that cannot be copied for each note. Its graph output plays
    /// on the track.
    Graph(crate::audio::NodeId),
    /// A kit whose pads are sounds of their own.
    Kit { pads: Vec<crate::audio::kit::KitPad>, effects: Vec<Box<dyn crate::audio::Processor>> },
}

/// Where one time parameter of an effect sits in its arguments, for
/// [`VM::time_args`]: its name in error messages, its position, and the keys
/// it goes by in the object form (`gate({ release: 80ms })`). A key that ends
/// in `_ms` counts milliseconds.
struct TimeArg {
    name: &'static str,
    slot: usize,
    keys: &'static [&'static str],
    /// What a plain number in the slot counts.
    unit: TimeUnit,
    /// The effect's timeline can move this parameter: it takes a `line { … }`
    /// or `curve { … }`. Every other parameter reads one value, when the
    /// effect is built, and a curve or a modulator on it is an error.
    curve: bool,
}

/// What a plain number counts in a [`TimeArg`].
#[derive(Clone, Copy, PartialEq)]
enum TimeUnit {
    Seconds,
    Milliseconds,
    /// Cycles per second. A duration or a note value written there is the
    /// length of one cycle (see `VM::rate_hz`).
    Hertz,
}

impl TimeArg {
    /// A time in seconds, positional or by key.
    const fn new(name: &'static str, slot: usize, keys: &'static [&'static str]) -> Self {
        Self { name, slot, keys, unit: TimeUnit::Seconds, curve: false }
    }

    /// A positional time whose plain number counts milliseconds.
    const fn in_ms(name: &'static str, slot: usize) -> Self {
        Self { name, slot, keys: &[], unit: TimeUnit::Milliseconds, curve: false }
    }

    /// A rate in Hz, positional or by key. A duration is one cycle.
    const fn rate(name: &'static str, slot: usize, keys: &'static [&'static str]) -> Self {
        Self { name, slot, keys, unit: TimeUnit::Hertz, curve: false }
    }

    /// The same parameter, which the effect's timeline can move.
    const fn with_curve(mut self) -> Self {
        self.curve = true;
        self
    }
}

/// How a track plays the notes of its pattern: through its drums when it
/// has any, otherwise as synth notes with this waveform and these envelopes.
struct TrackVoice {
    track_id: u32,
    /// A drum or a kit. A pitch the kit has no pad for plays nothing.
    drums: Option<ResolvedDrums>,
    waveform: crate::audio::Waveform,
    adsr: Option<Envelope>,
    pitch_env: Option<(f64, f64, f64)>,
}

/// The MIDI note a pitch in a pattern event plays. A number is clamped to
/// 0..=127, and any other value plays middle C.
fn midi_of(pitch: &Value) -> u8 {
    match pitch {
        Value::Pitch { midi, .. } => *midi,
        Value::Int(n) => (*n).clamp(0, 127) as u8,
        _ => 60,
    }
}

/// What `setup_synth_voices` built for a track.
#[derive(Default)]
struct SynthSetup {
    /// A drum or drum kit, played through the VoiceManager.
    drums: Option<ResolvedDrums>,
    /// The envelope of an `adsr` or `ar` stage in the synth's chain.
    amp_envelope: Option<Envelope>,
}

impl ResolvedDrums {
    fn voice_for(&self, pitch: u8) -> Option<DrumVoice> {
        match self {
            Self::Voice(voice) => Some(*voice),
            Self::Kit(voices) => voices[pitch as usize],
        }
    }
}

/// The pad `index` of the kits `object` plays: `kit_track[C2]`, `drums_bus[C2]`
/// or `kit_track[36]`.
fn pad_trigger(object: &Value, index: &Value) -> Result<Value, RuntimeError> {
    use super::value::{PadSource, PadTrigger};
    let source = match object {
        Value::Track(track) => match track.name.as_deref() {
            Some(name) => PadSource::Track(name.to_string()),
            None => return Err(RuntimeError::new("A pad of a track needs a track with a name.")),
        },
        Value::Bus(bus) => PadSource::Bus(bus.name.to_string()),
        _ => return Err(RuntimeError::new(format!("cannot index {} with {}", object.type_name(), index.type_name()))),
    };
    let pitch = match index {
        Value::Pitch { midi, .. } => Some(*midi),
        Value::Int(n) => u8::try_from(*n).ok().filter(|n| *n <= 127),
        _ => None,
    };
    let Some(pitch) = pitch else {
        return Err(RuntimeError::new(format!(
            "A pad is picked by its pitch, like [C2] or [36]. It got {}.",
            index.type_name()
        )));
    };
    Ok(Value::PadTrigger(Rc::new(PadTrigger { source, pitch })))
}

/// A kit pad that a duck listens to. See [`VM::pad_taps`].
struct PadTapRoute {
    trigger: super::value::PadTrigger,
    sidechain: std::sync::Arc<crate::audio::kit::PadSidechain>,
    node: crate::audio::NodeId,
}

/// The nodes a duck reads for `value`: a signal's node, or the left and right
/// outputs of a bus.
fn duck_nodes(
    audio: &crate::audio::AudioEngine,
    value: &Value,
    role: &str,
) -> Result<Vec<crate::audio::NodeId>, RuntimeError> {
    use crate::audio::NodeId;
    match value {
        Value::Signal(signal) => Ok(vec![NodeId(signal.0)]),
        Value::Bus(bus) => Ok(match audio.graph.get_bus(&bus.name) {
            Some(node) => vec![
                node.effect_chain.unwrap_or(node.summing_node),
                node.effect_chain_r.unwrap_or(node.summing_node_r),
            ],
            None => vec![NodeId(bus.node_id.0)],
        }),
        _ => Err(RuntimeError::new(format!(
            "The {role} of a duck must be a signal or a bus. It got {}.",
            value.type_name()
        ))),
    }
}

/// Build a duck of `target` by `trigger`. A target bus sends both of its
/// sides through the duck, and the duck's two outputs become the bus's
/// outputs. Returns the node that carries the ducked signal (the left side of
/// a bus).
fn build_duck(
    audio: &mut crate::audio::AudioEngine,
    trigger: &Value,
    target: &Value,
    amount_db: f64,
    attack: f64,
    release: f64,
) -> Result<crate::audio::NodeId, RuntimeError> {
    let mut triggers = duck_nodes(audio, trigger, "trigger")?;
    triggers.dedup();
    let mut targets = duck_nodes(audio, target, "target")?;
    targets.dedup();
    // The duck reads its trigger and its target as separate inputs. One node
    // cannot be both, and a duck that listened to its own output would only
    // ever turn itself down.
    if triggers.iter().any(|node| targets.contains(node)) {
        return Err(RuntimeError::new(match (trigger, target) {
            (Value::Bus(bus), Value::Bus(_)) => format!(
                "A duck cannot use bus `{}` as both its trigger and its target. Trigger it from another bus.",
                bus.name
            ),
            _ => "A duck cannot use one signal as both its trigger and its target.".to_string(),
        }));
    }
    let duck = audio.graph.create_ducker(&triggers, &targets, amount_db, attack, release);
    if let Value::Bus(bus) = target {
        if targets.len() == 2 {
            let left = audio.graph.add_node(Box::new(crate::audio::graph::LaneTap::new(0)));
            let right = audio.graph.add_node(Box::new(crate::audio::graph::LaneTap::new(1)));
            audio.graph.connect(duck, left);
            audio.graph.connect(duck, right);
            if !audio.graph.set_bus_output_nodes(&bus.name, left, right) {
                return Err(RuntimeError::new(format!("The duck target bus `{}` does not exist.", bus.name)));
            }
            return Ok(left);
        }
    }
    Ok(duck)
}

/// How an error message refers to a drum value: `kick()`, `snare()` or a kit.
fn drum_description(value: &Value) -> &'static str {
    use crate::audio::DrumModel;
    match value {
        Value::DrumSynth { model } => match model {
            DrumModel::Kick { .. } => "kick()",
            DrumModel::Snare { .. } => "snare()",
            DrumModel::Clap => "clap()",
            DrumModel::Hat { .. } => "hat()",
            DrumModel::Tom { .. } => "tom()",
            DrumModel::Cymbal { .. } => "a cymbal",
        },
        _ => "a drum kit",
    }
}

/// The MIDI pitch of a kit pad: a pitch literal such as `C2`, or a number
/// from 0 to 127.
fn kit_pitch(value: &Value) -> Option<u8> {
    match value {
        Value::Pitch { midi, .. } => Some(*midi),
        Value::Int(n) if (0..=127).contains(n) => Some(*n as u8),
        _ => None,
    }
}

fn default_drum_kit() -> Rc<DrumKitVoices> {
    use crate::audio::{CymbalKind, DrumModel};
    let mut voices = [None; 128];
    voices[36] = Some(DrumModel::kick(0.72));
    voices[38] = Some(DrumModel::snare(0.58));
    voices[39] = Some(DrumModel::Clap);
    voices[42] = Some(DrumModel::hat(0.035));
    voices[44] = Some(DrumModel::hat(0.055));
    voices[45] = Some(DrumModel::tom(170.0, 80.0));
    voices[46] = Some(DrumModel::hat(0.3));
    voices[47] = Some(DrumModel::tom(220.0, 105.0));
    voices[49] = Some(DrumModel::Cymbal { kind: CymbalKind::Crash });
    voices[50] = Some(DrumModel::tom(300.0, 145.0));
    voices[51] = Some(DrumModel::Cymbal { kind: CymbalKind::Ride });
    Rc::new(voices)
}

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
    /// Push the built-in function with the given name, or the global of that
    /// name when there is no built-in. Used for the callee of a call to a
    /// built-in, so a section or track with the same name does not hide it.
    GetNative = 18,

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
    /// Jump if top-of-stack is `Value::None` (peeks, does not pop).
    JumpIfNone = 54,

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

    // Stack manipulation
    /// Remove the top-of-stack, discard N items below it, then push it back.
    /// Operand: 1-byte count N. The compiler does not emit it. Bytecode
    /// built elsewhere may still use it.
    Slide = 4,
    /// Close all open upvalues whose stack slot is >= (stack.len() - M), without
    /// disturbing the stack.  Operand: 1-byte count M. The compiler emits
    /// `CloseLocals` instead. Bytecode built elsewhere may still use it.
    CloseUpvalue = 5,
    /// Push N `none` values: the frame's local slots after its arguments.
    /// Operand: 1-byte count N. It is the first instruction of every chunk,
    /// so every local has its slot below any value an expression pushes.
    ReserveLocals = 6,
    /// Close all open upvalues whose slot is at or after local slot S of the
    /// current frame, without changing the stack. Operand: 1-byte slot S.
    /// Emitted where a scope's locals end.
    CloseLocals = 7,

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

    // Scheduling
    Schedule = 130,

    // Bus operations
    MakeBus = 140,
    SetBusEffects = 141,
    SendToBus = 142,
    SetBusInputs = 143,

    // Envelopes
    MakeLineEnvelope = 145,
    MakeCurveEnvelope = 146,

    // Modulation
    MakeModulatedParam = 150,

    // Sidechain/Master
    MakeDuck = 160,
    MakeMaster = 161,
    /// Pop the tail Signal of a master FX chain off the stack and copy the
    /// chain's processors into `audio.master_effects` (so the engine can
    /// apply them post-mix in `process()`). Emitted by codegen at the end
    /// of a `master { mix -> fx... }` block when `effects` is non-None.
    /// PL-000009 plumbing.
    RegisterMasterFX = 162,

    // Context
    SetContext = 170,

    // Type casts (x as float, x as int, x as string, x as bool)
    CastToFloat = 171,
    CastToInt = 172,
    CastToString = 173,
    CastToBool = 174,

    // Track settings and groups
    /// Pop a track, push it with its settings. Operands: 1-byte flags
    /// (`TrackSettings::flags`), then the 2-byte string constant of its
    /// group, or `u16::MAX` for none.
    SetTrackSettings = 175,
    /// Pop a group's level and record the group. Operands: the 2-byte string
    /// constant of its name, then 1-byte flags (1 = mute, 2 = solo).
    DefineGroup = 176,
}

impl TryFrom<u8> for OpCode {
    type Error = u8;

    fn try_from(byte: u8) -> Result<Self, u8> {
        match byte {
            0 => Ok(OpCode::Const),
            1 => Ok(OpCode::ConstLong),
            2 => Ok(OpCode::Pop),
            3 => Ok(OpCode::Dup),
            4 => Ok(OpCode::Slide),
            5 => Ok(OpCode::CloseUpvalue),
            6 => Ok(OpCode::ReserveLocals),
            7 => Ok(OpCode::CloseLocals),
            10 => Ok(OpCode::GetLocal),
            11 => Ok(OpCode::SetLocal),
            12 => Ok(OpCode::GetUpvalue),
            13 => Ok(OpCode::SetUpvalue),
            14 => Ok(OpCode::GetGlobal),
            18 => Ok(OpCode::GetNative),
            15 => Ok(OpCode::SetGlobal),
            16 => Ok(OpCode::DefineGlobal),
            17 => Ok(OpCode::GetCtx),
            20 => Ok(OpCode::Add),
            21 => Ok(OpCode::Sub),
            22 => Ok(OpCode::Mul),
            23 => Ok(OpCode::Div),
            24 => Ok(OpCode::Mod),
            25 => Ok(OpCode::Pow),
            26 => Ok(OpCode::Neg),
            30 => Ok(OpCode::Eq),
            31 => Ok(OpCode::Ne),
            32 => Ok(OpCode::Lt),
            33 => Ok(OpCode::Le),
            34 => Ok(OpCode::Gt),
            35 => Ok(OpCode::Ge),
            40 => Ok(OpCode::Not),
            41 => Ok(OpCode::And),
            42 => Ok(OpCode::Or),
            50 => Ok(OpCode::Jump),
            51 => Ok(OpCode::JumpIfFalse),
            52 => Ok(OpCode::JumpIfTrue),
            53 => Ok(OpCode::Loop),
            54 => Ok(OpCode::JumpIfNone),
            60 => Ok(OpCode::Call),
            61 => Ok(OpCode::Return),
            62 => Ok(OpCode::Closure),
            70 => Ok(OpCode::Arrow),
            71 => Ok(OpCode::Pipe),
            72 => Ok(OpCode::Sequence),
            73 => Ok(OpCode::Parallel),
            80 => Ok(OpCode::MakePitch),
            81 => Ok(OpCode::MakeDuration),
            82 => Ok(OpCode::MakeRatio),
            83 => Ok(OpCode::MakeArray),
            84 => Ok(OpCode::MakeObject),
            85 => Ok(OpCode::MakePattern),
            86 => Ok(OpCode::MakeTrack),
            87 => Ok(OpCode::MakeSection),
            88 => Ok(OpCode::MakeSong),
            89 => Ok(OpCode::MakeTrackWithEffects),
            90 => Ok(OpCode::PushContext),
            91 => Ok(OpCode::PopContext),
            100 => Ok(OpCode::Print),
            101 => Ok(OpCode::None),
            102 => Ok(OpCode::True),
            103 => Ok(OpCode::False),
            110 => Ok(OpCode::GetIndex),
            111 => Ok(OpCode::SetIndex),
            112 => Ok(OpCode::GetProperty),
            113 => Ok(OpCode::SetProperty),
            120 => Ok(OpCode::SetDuration),
            130 => Ok(OpCode::Schedule),
            140 => Ok(OpCode::MakeBus),
            141 => Ok(OpCode::SetBusEffects),
            142 => Ok(OpCode::SendToBus),
            143 => Ok(OpCode::SetBusInputs),
            145 => Ok(OpCode::MakeLineEnvelope),
            146 => Ok(OpCode::MakeCurveEnvelope),
            150 => Ok(OpCode::MakeModulatedParam),
            160 => Ok(OpCode::MakeDuck),
            161 => Ok(OpCode::MakeMaster),
            162 => Ok(OpCode::RegisterMasterFX),
            170 => Ok(OpCode::SetContext),
            171 => Ok(OpCode::CastToFloat),
            172 => Ok(OpCode::CastToInt),
            173 => Ok(OpCode::CastToString),
            174 => Ok(OpCode::CastToBool),
            175 => Ok(OpCode::SetTrackSettings),
            176 => Ok(OpCode::DefineGroup),
            _ => Err(byte),
        }
    }
}

/// The per-note input `value` carries, as it is written in a synth: itself,
/// or an element of an array or a field of an object it holds. `seen` holds
/// the arrays and objects already looked at, so one shared many times is
/// looked at once.
fn per_note_input(value: &Value, seen: &mut HashSet<usize>) -> Option<&'static str> {
    match value {
        Value::NoteParam { .. } => Some("@velocity"),
        Value::NotePitch { .. } => Some("@pitch"),
        Value::Array(items) => {
            if !seen.insert(&**items as *const Vec<Value> as usize) {
                return None;
            }
            items.iter().find_map(|item| per_note_input(item, seen))
        }
        Value::Object(fields) => {
            if !seen.insert(&**fields as *const _ as *const u8 as usize) {
                return None;
            }
            fields.values().find_map(|field| per_note_input(field, seen))
        }
        _ => None,
    }
}

/// The virtual machine.
pub struct VM {
    stack: Stack,
    frames: Vec<CallFrame>,
    globals: Globals,
    heap: GcHeap,
    closures: Vec<Gc<Closure>>,
    open_upvalues: Vec<Gc<RefCell<Upvalue>>>,
    context_stack: Vec<HashMap<String, Value>>,
    /// Native functions registered with the VM.
    natives: HashMap<String, Gc<NativeFunction>>,
    /// Optional audio engine for signal processing.
    pub audio: Option<AudioEngine>,
    /// Bus name -> (track name, level 0.0–1.0) for the tracks that are inputs
    /// of the bus (`bus { inputs: [...] }`). An input reaches the master only
    /// through its buses. The level scales the track's contribution on top of
    /// its own volume and pan.
    bus_track_routes: HashMap<String, Vec<(String, f32)>>,
    /// The kit pads that ducks listen to. Each kit a matching track plays
    /// sends that pad into the sidechain, and the tap node writes it for the
    /// duck.
    pad_taps: Vec<PadTapRoute>,
    /// The tracks and buses an envelope follower on an effect follows. A
    /// drum track among them gets a graph node, so the follower hears it.
    followed: HashSet<String>,
    /// Bus name -> (track name, send level 0.0–1.0) for `send(track, bus)`. A
    /// send adds a copy of the track to the bus, and the track keeps its own
    /// path to the master or to the bus it is an input of.
    bus_track_sends: HashMap<String, Vec<(String, f32)>>,
    /// The `group` declarations, by identifier.
    groups: HashMap<String, super::value::GroupSettings>,
    /// Whether a track or a group of the song being played is soloed.
    song_has_solo: bool,
    audition_solo: Vec<String>,
    audition_mute: Vec<String>,
    audition_found_song: bool,
    /// The `tempo 98 at bar(8)` lines, as `(beat, BPM)` in the order they
    /// were declared.
    tempo_changes: Vec<(f64, f64)>,
    /// VM-level RNG state used by random helpers.
    random_state: u64,
    /// Base path for resolving relative file references (e.g. in `file()`).
    base_path: Option<PathBuf>,
    /// When set, the dispatch loop returns early when a Return opcode
    /// pops frames down to this depth.  Used by `call_closure_sync` so that
    /// re-entrant dispatch only runs the target closure, not the caller.
    return_depth: Option<usize>,
    /// The edit of every `vocal(...)` call that ran in a dry run, in call order.
    vocal_edits: Vec<lovelace_vocal::VocalEdit>,
    /// When set, `vocal(...)` records its edit and returns its input sample
    /// without running the vocal engine.
    vocal_dry_run: bool,
    /// Graph nodes made by `adsr(...)` and `ar(...)`, with their envelope as
    /// (attack_s, decay_s, sustain_level, release_s). Each node passes audio
    /// through unchanged. It marks where the envelope sits in a synth chain.
    amp_envelope_stages: HashMap<u32, Envelope>,
    /// Graph nodes made by `reverb`, `delay`, `reverb_mod` and `delay_mod`.
    /// In a synth chain without an `adsr` stage, the first of these starts the
    /// part that processes the sum of the notes.
    summed_effect_nodes: std::collections::HashSet<u32>,
    /// The drum at the head of a chain of effects, keyed by the chain's first
    /// effect node, as in `kick() -> reverb(0.5)`. A synth whose chain starts
    /// with one of these plays the drum and runs the effects on the track.
    drum_chain_heads: HashMap<u32, Value>,
    /// The stage each arrow fed, keyed by the stage: `a -> b` records that
    /// `a` feeds `b`. Following it back from a chain's last stage finds the
    /// chain's first stage, where a later arrow into the chain connects.
    chain_inputs: HashMap<u32, u32>,
    /// Graph nodes built by a call that received a per-note input, with the
    /// input: `@pitch` or `@velocity`. Such a stage follows each note only
    /// when it runs per note, so the summed part of a synth refuses it.
    per_note_nodes: HashMap<u32, &'static str>,
    /// How many native calls are running, one inside another.
    native_depth: usize,
    /// The node ids handed out while a closure ran inside a native call, one
    /// range per closure call. A native that calls back, such as `map`, did
    /// not build the nodes its callback built.
    callback_node_ranges: Vec<std::ops::Range<u32>>,
}

/// The error for an edit that changes the time of a sample inside `warp`.
fn follow_outside(edit: &str) -> RuntimeError {
    RuntimeError::new(format!(
        "{edit}() cannot change a sample that follows the tempo. Write warp() around it instead, such as warp({edit}(file(\"loop.wav\"), ...), tempo: 128)."
    ))
}

impl VM {
    const DEFAULT_RANDOM_SEED: u64 = 12_345;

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
            bus_track_routes: HashMap::new(),
            pad_taps: Vec::new(),
            followed: HashSet::new(),
            bus_track_sends: HashMap::new(),
            groups: HashMap::new(),
            song_has_solo: false,
            audition_solo: Vec::new(),
            audition_mute: Vec::new(),
            audition_found_song: false,
            tempo_changes: Vec::new(),
            random_state: Self::DEFAULT_RANDOM_SEED,
            base_path: None,
            return_depth: None,
            vocal_edits: Vec::new(),
            vocal_dry_run: false,
            amp_envelope_stages: HashMap::new(),
            summed_effect_nodes: std::collections::HashSet::new(),
            drum_chain_heads: HashMap::new(),
            chain_inputs: HashMap::new(),
            per_note_nodes: HashMap::new(),
            native_depth: 0,
            callback_node_ranges: Vec::new(),
        };
        vm.register_natives();
        // Register `none` as a global constant so that user code can write
        // `let x = none` or use `??` with a none fallback.
        vm.globals.define("none".to_string(), Value::None);
        vm
    }

    /// Configure the VM with an audio engine.
    pub fn with_audio(mut self, config: AudioConfig) -> Self {
        self.audio = Some(AudioEngine::new(config));
        self.register_audio_natives();
        self
    }

    /// Filter the tracks rendered by `play()` by track or group identifier.
    /// The song's own mute and solo settings still apply, and audition mute
    /// takes precedence when both lists match a track.
    pub fn set_audition(&mut self, solo: &[String], mute: &[String]) {
        self.audition_solo = solo.to_vec();
        self.audition_mute = mute.to_vec();
    }

    /// Set the base path for resolving relative file references.
    pub fn with_base_path(mut self, base_path: PathBuf) -> Self {
        self.base_path = Some(base_path);
        self
    }

    /// Turn the dry run of `vocal(...)` on or off. In a dry run the call
    /// records its edit in [`VM::vocal_edits`] and returns its input sample, so
    /// a program can be read for its edits without running the vocal engine.
    pub fn set_vocal_dry_run(&mut self, dry_run: bool) {
        self.vocal_dry_run = dry_run;
    }

    /// The edit of every `vocal(...)` call that ran in a dry run, in call order.
    pub fn vocal_edits(&self) -> &[lovelace_vocal::VocalEdit] {
        &self.vocal_edits
    }

    /// Set RNG seed for deterministic random() / randomInt() / randomChoice().
    pub fn set_random_seed(&mut self, seed: u64) {
        self.random_state = seed;
    }

    /// Override the GC's allocation threshold. Mainly a testing aid — setting it
    /// to `1` forces a collection on (nearly) every allocation, which makes GC
    /// soundness bugs reproduce deterministically rather than only on very large
    /// programs.
    pub fn set_gc_threshold(&mut self, threshold: usize) {
        self.heap.set_threshold(threshold);
    }

    fn next_random_f64(&mut self) -> f64 {
        self.random_state = self
            .random_state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (self.random_state >> 33) as f64 / (1u64 << 31) as f64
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
        self.define_native("tan", 1, |_, args| {
            Ok(Value::Float(args[0].as_float().unwrap_or(0.0).tan()))
        });
        self.define_native("asin", 1, |_, args| {
            Ok(Value::Float(args[0].as_float().unwrap_or(0.0).asin()))
        });
        self.define_native("acos", 1, |_, args| {
            Ok(Value::Float(args[0].as_float().unwrap_or(0.0).acos()))
        });
        self.define_native("atan", 1, |_, args| {
            Ok(Value::Float(args[0].as_float().unwrap_or(0.0).atan()))
        });
        self.define_native("atan2", 2, |_, args| {
            let y = args[0].as_float().unwrap_or(0.0);
            let x = args[1].as_float().unwrap_or(1.0);
            Ok(Value::Float(y.atan2(x)))
        });
        self.define_native("log", 1, |_, args| {
            Ok(Value::Float(args[0].as_float().unwrap_or(1.0).ln()))
        });
        self.define_native("log2", 1, |_, args| {
            Ok(Value::Float(args[0].as_float().unwrap_or(1.0).log2()))
        });
        self.define_native("log10", 1, |_, args| {
            Ok(Value::Float(args[0].as_float().unwrap_or(1.0).log10()))
        });
        self.define_native("exp", 1, |_, args| {
            Ok(Value::Float(args[0].as_float().unwrap_or(0.0).exp()))
        });
        self.define_native("pow", 2, |_, args| {
            let base = args[0].as_float().unwrap_or(0.0);
            let exp = args[1].as_float().unwrap_or(1.0);
            Ok(Value::Float(base.powf(exp)))
        });
        self.define_native("sign", 1, |_, args| {
            let x = args[0].as_float().unwrap_or(0.0);
            Ok(Value::Float(x.signum()))
        });
        self.define_native("fract", 1, |_, args| {
            Ok(Value::Float(args[0].as_float().unwrap_or(0.0).fract()))
        });
        self.define_native("trunc", 1, |_, args| {
            Ok(Value::Float(args[0].as_float().unwrap_or(0.0).trunc()))
        });
        self.define_native_variadic("random", 0, 2, |vm, args| match (&args[0], &args[1]) {
            (Value::None, Value::None) => Ok(Value::Float(vm.next_random_f64())),
            (min, max) if !matches!(min, Value::None) && !matches!(max, Value::None) => {
                let min = min
                    .as_float()
                    .ok_or_else(|| RuntimeError::new("random() min must be numeric"))?;
                let max = max
                    .as_float()
                    .ok_or_else(|| RuntimeError::new("random() max must be numeric"))?;
                Ok(Value::Float(min + vm.next_random_f64() * (max - min)))
            }
            _ => Err(RuntimeError::new("random() expects 0 or 2 arguments")),
        });
        self.define_native("randomInt", 2, |vm, args| {
            let min = args[0]
                .as_int()
                .ok_or_else(|| RuntimeError::new("randomInt() min must be integer"))?;
            let max = args[1]
                .as_int()
                .ok_or_else(|| RuntimeError::new("randomInt() max must be integer"))?;

            let (lo, hi) = if min <= max { (min, max) } else { (max, min) };
            let span = (hi - lo + 1) as f64;
            Ok(Value::Int(
                lo + (vm.next_random_f64() * span).floor() as i64,
            ))
        });
        self.define_native("randomChoice", 1, |vm, args| match &args[0] {
            Value::Array(arr) => {
                if arr.is_empty() {
                    Ok(Value::None)
                } else {
                    let idx = (vm.next_random_f64() * arr.len() as f64).floor() as usize;
                    Ok(arr[idx.min(arr.len() - 1)].clone())
                }
            }
            _ => Err(RuntimeError::new("randomChoice() requires an array")),
        });
        self.define_native("seed", 1, |vm, args| {
            let seed = args[0]
                .as_int()
                .ok_or_else(|| RuntimeError::new("seed() requires an integer"))?;
            vm.set_random_seed(seed as u64);
            Ok(Value::Int(seed))
        });

        // Array / pattern length.
        // For arrays and strings: element count, returned as Int.
        // For patterns: total duration as `Duration::Beats(n)` so it composes
        // with anything that accepts a Duration (e.g., `ramp(.., len(verse))`
        // ramps over exactly the pattern's playback span at the current tempo).
        self.define_native("len", 1, |_, args| match &args[0] {
            Value::Array(arr) => Ok(Value::Int(arr.len() as i64)),
            Value::String(s) => Ok(Value::Int(s.len() as i64)),
            Value::Pattern(pat) => Ok(Value::Duration(
                crate::vm::value::DurationRepr::Beats(Self::pattern_length_beats(pat)),
            )),
            _ => Err(RuntimeError::new("len() requires array, string, or pattern")),
        });

        // ── Array manipulation ────────────────────────────────────────────────
        // These are all copy-on-write: they return a NEW array leaving the
        // original unchanged (consistent with SetIndex / SetProperty semantics).

        // push(arr, elem) — return a new array with `elem` appended.
        self.define_native("push", 2, |vm, args| {
            match &args[0] {
                Value::Array(arr) => {
                    // `(**arr).clone()` forces deref through Gc → Vec before cloning.
                    let mut new_arr: Vec<Value> = (**arr).clone();
                    new_arr.push(args[1].clone());
                    Ok(Value::Array(vm.heap.alloc(new_arr)))
                }
                _ => Err(RuntimeError::new("push() requires an array as first argument")),
            }
        });

        // pop(arr) — return a new array with the last element removed.
        // Returns the original array if it is empty.
        self.define_native("pop", 1, |vm, args| match &args[0] {
            Value::Array(arr) => {
                if arr.is_empty() {
                    return Ok(args[0].clone());
                }
                let mut new_arr: Vec<Value> = (**arr).clone();
                new_arr.pop();
                Ok(Value::Array(vm.heap.alloc(new_arr)))
            }
            _ => Err(RuntimeError::new("pop() requires an array")),
        });

        // concat(a, b) — return a new array that is `a` followed by all
        // elements of `b`.  Both arguments must be arrays.
        self.define_native("concat", 2, |vm, args| match (&args[0], &args[1]) {
            (Value::Array(a), Value::Array(b)) => {
                let mut new_arr: Vec<Value> = (**a).clone();
                new_arr.extend_from_slice(b.as_slice());
                Ok(Value::Array(vm.heap.alloc(new_arr)))
            }
            _ => Err(RuntimeError::new("concat() requires two arrays")),
        });

        // slice(arr, start, end) — return a sub-array `arr[start..end]`.
        // Negative indices wrap from the back.  Out-of-range clamps silently.
        self.define_native("slice", 3, |vm, args| match &args[0] {
            Value::Array(arr) => {
                let len = arr.len() as i64;
                let clamp = |i: i64| -> usize {
                    let j = if i < 0 { len + i } else { i };
                    j.max(0).min(len) as usize
                };
                let start = clamp(args[1].as_int().unwrap_or(0));
                let end = clamp(args[2].as_int().unwrap_or(len));
                let new_arr = if start >= end {
                    vec![]
                } else {
                    arr[start..end].to_vec()
                };
                Ok(Value::Array(vm.heap.alloc(new_arr)))
            }
            _ => Err(RuntimeError::new(
                "slice() requires an array as first argument",
            )),
        });

        // Higher-order array functions.
        // These call user-provided closures synchronously via call_closure_sync,
        // which re-enters the dispatch loop for each element.  They work for any
        // Closure value — anonymous lambdas, named functions, etc.

        // map(arr, f) — apply f to every element; return new array of results.
        self.define_native("map", 2, |vm, args| {
            let arr: Vec<Value> = match &args[0] {
                Value::Array(a) => (**a).clone(),
                _ => return Err(RuntimeError::new("map() first argument must be an array")),
            };
            let closure = match &args[1] {
                Value::Closure(c) => *c,
                _ => {
                    return Err(RuntimeError::new(
                        "map() second argument must be a function",
                    ))
                }
            };
            let mut result = Vec::with_capacity(arr.len());
            for elem in arr {
                let mapped = vm.call_closure_sync(closure, &[elem])?;
                result.push(mapped);
            }
            Ok(Value::Array(vm.heap.alloc(result)))
        });

        // filter(arr, pred) — keep elements for which pred returns truthy.
        self.define_native("filter", 2, |vm, args| {
            let arr: Vec<Value> = match &args[0] {
                Value::Array(a) => (**a).clone(),
                _ => {
                    return Err(RuntimeError::new(
                        "filter() first argument must be an array",
                    ))
                }
            };
            let closure = match &args[1] {
                Value::Closure(c) => *c,
                _ => {
                    return Err(RuntimeError::new(
                        "filter() second argument must be a function",
                    ))
                }
            };
            let mut result = Vec::new();
            for elem in arr {
                let kept = vm.call_closure_sync(closure, std::slice::from_ref(&elem))?;
                if kept.is_truthy() {
                    result.push(elem);
                }
            }
            Ok(Value::Array(vm.heap.alloc(result)))
        });

        // reduce(arr, init, f) — fold left: acc = f(acc, elem) for each elem.
        self.define_native("reduce", 3, |vm, args| {
            let arr: Vec<Value> = match &args[0] {
                Value::Array(a) => (**a).clone(),
                _ => {
                    return Err(RuntimeError::new(
                        "reduce() first argument must be an array",
                    ))
                }
            };
            let mut acc = args[1].clone();
            let closure = match &args[2] {
                Value::Closure(c) => *c,
                _ => {
                    return Err(RuntimeError::new(
                        "reduce() third argument must be a function",
                    ))
                }
            };
            for elem in arr {
                acc = vm.call_closure_sync(closure, &[acc, elem])?;
            }
            Ok(acc)
        });

        // rev(arr) — return a reversed copy of an array.
        // (The existing `reverse` native is a 0-arg pattern transform; `rev`
        //  is its array counterpart to avoid a naming conflict.)
        self.define_native("rev", 1, |vm, args| match &args[0] {
            Value::Array(arr) => {
                let mut new_arr: Vec<Value> = (**arr).clone();
                new_arr.reverse();
                Ok(Value::Array(vm.heap.alloc(new_arr)))
            }
            _ => Err(RuntimeError::new("rev() requires an array")),
        });

        // String operations
        self.define_native("split", 2, |vm, args| {
            let s = match &args[0] {
                Value::String(s) => s.to_string(),
                _ => {
                    return Err(RuntimeError::new(
                        "split() requires a string as first argument",
                    ))
                }
            };
            let sep = match &args[1] {
                Value::String(s) => s.to_string(),
                _ => return Err(RuntimeError::new("split() requires a string separator")),
            };
            let parts: Vec<Value> = s.split(sep.as_str())
                .map(|p| Value::String(Rc::from(p)))
                .collect();
            Ok(Value::Array(vm.heap.alloc(parts)))
        });

        // `join` builds its result string directly — unlike `split`, it never
        // allocates into the heap, so the vm handle goes unused.
        self.define_native("join", 2, |_vm, args| {
            let arr = match &args[0] {
                Value::Array(arr) => *arr,
                _ => {
                    return Err(RuntimeError::new(
                        "join() requires an array as first argument",
                    ))
                }
            };
            let sep = match &args[1] {
                Value::String(s) => s.to_string(),
                _ => return Err(RuntimeError::new("join() requires a string separator")),
            };
            let parts: Vec<String> = arr.iter().map(|v| format!("{}", v)).collect();
            Ok(Value::String(Rc::from(parts.join(&sep).as_str())))
        });

        // trim() is polymorphic: trim a string's whitespace, or cut the region
        // [start_sec, end_sec) out of a sample (comp a phrase from a long take).
        self.define_native_variadic("trim", 1, 3, |vm, args| {
            use crate::audio::edit;
            use std::sync::Arc;
            match &args[0] {
                Value::String(s) => Ok(Value::String(Rc::from(s.trim()))),
                Value::Sample(_) => {
                    let sample = args[0].as_sample().expect("matched Sample");
                    let start = args[1].as_float().ok_or_else(|| {
                        RuntimeError::new(
                            "trim(sample, start_sec, end_sec) requires a start time in seconds",
                        )
                    })?;
                    let end = args[2].as_float().ok_or_else(|| {
                        RuntimeError::new(
                            "trim(sample, start_sec, end_sec) requires an end time in seconds",
                        )
                    })?;
                    let clip = edit::trim(&sample.data, start, end);
                    if sample.follow.is_some() {
                        return Err(follow_outside("trim"));
                    }
                    let value = SampleValue {
                        data: Arc::new(clip),
                        name: sample.name.clone(),
                        strip: sample.strip.clone(),
                        route_bus: sample.route_bus.clone(),
                        follow: sample.follow.clone(),
                    };
                    Ok(Value::Sample(vm.heap.alloc(value)))
                }
                _ => Err(RuntimeError::new("trim() requires a string or a Sample")),
            }
        });

        self.define_native("upper", 1, |_, args| match &args[0] {
            Value::String(s) => Ok(Value::String(Rc::from(s.to_uppercase().as_str()))),
            _ => Err(RuntimeError::new("upper() requires a string")),
        });

        self.define_native("lower", 1, |_, args| match &args[0] {
            Value::String(s) => Ok(Value::String(Rc::from(s.to_lowercase().as_str()))),
            _ => Err(RuntimeError::new("lower() requires a string")),
        });

        self.define_native("starts_with", 2, |_, args| {
            let s = match &args[0] {
                Value::String(s) => s.to_string(),
                _ => return Err(RuntimeError::new("starts_with() requires a string")),
            };
            let prefix = match &args[1] {
                Value::String(s) => s.to_string(),
                _ => return Err(RuntimeError::new("starts_with() requires a string prefix")),
            };
            Ok(Value::Bool(s.starts_with(prefix.as_str())))
        });

        self.define_native("ends_with", 2, |_, args| {
            let s = match &args[0] {
                Value::String(s) => s.to_string(),
                _ => return Err(RuntimeError::new("ends_with() requires a string")),
            };
            let suffix = match &args[1] {
                Value::String(s) => s.to_string(),
                _ => return Err(RuntimeError::new("ends_with() requires a string suffix")),
            };
            Ok(Value::Bool(s.ends_with(suffix.as_str())))
        });

        self.define_native("contains", 2, |_, args| match (&args[0], &args[1]) {
            (Value::String(s), Value::String(needle)) => {
                Ok(Value::Bool(s.contains(needle.as_ref())))
            }
            (Value::Array(arr), needle) => Ok(Value::Bool(arr.iter().any(|v| v == needle))),
            _ => Err(RuntimeError::new("contains() requires a string or array")),
        });

        self.define_native("sort", 1, |vm, args| match &args[0] {
            Value::Array(arr) => {
                let mut new_arr: Vec<Value> = (**arr).clone();
                new_arr.sort_by(|a, b| match (a, b) {
                    (Value::Int(x), Value::Int(y)) => x.cmp(y),
                    (Value::Float(x), Value::Float(y)) => {
                        x.partial_cmp(y).unwrap_or(std::cmp::Ordering::Equal)
                    }
                    (Value::Int(x), Value::Float(y)) => (*x as f64)
                        .partial_cmp(y)
                        .unwrap_or(std::cmp::Ordering::Equal),
                    (Value::Float(x), Value::Int(y)) => x
                        .partial_cmp(&(*y as f64))
                        .unwrap_or(std::cmp::Ordering::Equal),
                    (Value::String(x), Value::String(y)) => x.cmp(y),
                    _ => std::cmp::Ordering::Equal,
                });
                Ok(Value::Array(vm.heap.alloc(new_arr)))
            }
            _ => Err(RuntimeError::new("sort() requires an array")),
        });

        self.define_native("keys", 1, |vm, args| match &args[0] {
            Value::Object(obj) => {
                let ks: Vec<Value> = obj
                    .keys()
                    .map(|k| Value::String(Rc::from(k.as_str())))
                    .collect();
                Ok(Value::Array(vm.heap.alloc(ks)))
            }
            _ => Err(RuntimeError::new("keys() requires an object")),
        });

        self.define_native("values", 1, |vm, args| match &args[0] {
            Value::Object(obj) => {
                let vs: Vec<Value> = obj.values().cloned().collect();
                Ok(Value::Array(vm.heap.alloc(vs)))
            }
            _ => Err(RuntimeError::new("values() requires an object")),
        });

        self.define_native("zip", 2, |vm, args| {
            let a = match &args[0] {
                Value::Array(a) => *a,
                _ => return Err(RuntimeError::new("zip() requires arrays")),
            };
            let b = match &args[1] {
                Value::Array(b) => *b,
                _ => return Err(RuntimeError::new("zip() requires arrays")),
            };
            let pairs: Vec<Value> = a
                .iter()
                .zip(b.iter())
                .map(|(x, y)| {
                    let pair = vec![x.clone(), y.clone()];
                    Value::Array(vm.heap.alloc(pair))
                })
                .collect();
            Ok(Value::Array(vm.heap.alloc(pairs)))
        });

        self.define_native("find", 2, |vm, args| {
            let arr: Vec<Value> = match &args[0] {
                Value::Array(a) => (**a).clone(),
                _ => return Err(RuntimeError::new("find() requires an array")),
            };
            let closure = match &args[1] {
                Value::Closure(c) => *c,
                _ => {
                    return Err(RuntimeError::new(
                        "find() second argument must be a function",
                    ))
                }
            };
            for item in arr {
                let matched = vm.call_closure_sync(closure, std::slice::from_ref(&item))?;
                if matched.is_truthy() {
                    return Ok(item);
                }
            }
            Ok(Value::None)
        });

        self.define_native("first", 1, |_, args| match &args[0] {
            Value::Array(arr) => Ok(arr.first().cloned().unwrap_or(Value::None)),
            _ => Err(RuntimeError::new("first() requires an array")),
        });

        self.define_native("last", 1, |_, args| match &args[0] {
            Value::Array(arr) => Ok(arr.last().cloned().unwrap_or(Value::None)),
            _ => Err(RuntimeError::new("last() requires an array")),
        });

        self.define_native("flat", 1, |vm, args| {
            let arr = match &args[0] {
                Value::Array(a) => *a,
                _ => return Err(RuntimeError::new("flat() requires an array")),
            };
            let mut result = Vec::new();
            for item in arr.iter() {
                match item {
                    Value::Array(inner) => result.extend(inner.iter().cloned()),
                    v => result.push(v.clone()),
                }
            }
            Ok(Value::Array(vm.heap.alloc(result)))
        });

        self.define_native("type_of", 1, |_, args| {
            let ty = match &args[0] {
                Value::Int(_) => "int",
                Value::Float(_) => "float",
                Value::Bool(_) => "bool",
                Value::String(_) => "string",
                Value::Array(_) => "array",
                Value::Object(_) => "object",
                Value::Closure(_) | Value::NativeFunction(_) => "function",
                Value::None => "none",
                _ => "unknown",
            };
            Ok(Value::String(Rc::from(ty)))
        });

        // ── String / type conversion ──────────────────────────────────────────

        // to_string(x) — convert any value to its string representation.
        // Complements `x as string`; useful as a higher-order function.
        self.define_native("to_string", 1, |_, args| {
            let s = match &args[0] {
                Value::String(s) => s.to_string(),
                Value::Int(n)    => n.to_string(),
                Value::Float(f)  => {
                    // Trim trailing zeros so 3.0 → "3" isn't confusing, but keep
                    // at least one decimal digit so 3.5 → "3.5".
                    let raw = format!("{f}");
                    raw
                }
                Value::Bool(b) => {
                    if *b {
                        "true".into()
                    } else {
                        "false".into()
                    }
                }
                Value::None => "none".into(),
                _ => format!("{:?}", args[0]),
            };
            Ok(Value::String(Rc::from(s.as_str())))
        });

        // parse_float(s) — convert a string to float, or none on failure.
        self.define_native("parse_float", 1, |_, args| match &args[0] {
            Value::String(s) => Ok(s.parse::<f64>().map(Value::Float).unwrap_or(Value::None)),
            Value::Int(n) => Ok(Value::Float(*n as f64)),
            Value::Float(f) => Ok(Value::Float(*f)),
            _ => Ok(Value::None),
        });

        // parse_int(s) — convert a string to int (truncating floats), or none.
        self.define_native("parse_int", 1, |_, args| match &args[0] {
            Value::String(s) => Ok(s.parse::<i64>().map(Value::Int).unwrap_or(Value::None)),
            Value::Int(n) => Ok(Value::Int(*n)),
            Value::Float(f) => Ok(Value::Int(*f as i64)),
            _ => Ok(Value::None),
        });

        // range(n) or range(start, end) — produce [start, start+1, ..., end-1].
        // Single argument: range(n) = range(0, n).
        // Note: variadic natives always receive `max_arity` slots; missing args arrive as
        // Value::None, so we check for None rather than args.len().
        self.define_native_variadic("range", 1, 2, |vm, args| {
            let (start, end) = if matches!(&args[1], Value::None) {
                // range(n) — one arg form
                (0i64, args[0].as_int().unwrap_or(0))
            } else {
                // range(start, end) — two arg form
                (args[0].as_int().unwrap_or(0), args[1].as_int().unwrap_or(0))
            };
            let v: Vec<Value> = (start..end).map(Value::Int).collect();
            Ok(Value::Array(vm.heap.alloc(v)))
        });

        // index_of(arr, value) — return first index of value or -1.
        self.define_native("index_of", 2, |_, args| {
            let arr = match &args[0] { Value::Array(a) => *a, _ => return Err(RuntimeError::new("index_of() requires an array")) };
            for (i, item) in arr.iter().enumerate() {
                if item == &args[1] {
                    return Ok(Value::Int(i as i64));
                }
            }
            Ok(Value::Int(-1))
        });

        // Object spread / merge
        self.define_native("object_merge", 2, |vm, args| {
            let mut result: HashMap<String, Value> = HashMap::new();
            // Copy fields from base (first arg)
            match &args[0] {
                Value::Object(obj) => {
                    for (k, v) in obj.iter() {
                        result.insert(k.clone(), v.clone());
                    }
                }
                Value::None => {} // spread of none = empty
                _ => {} // non-objects are silently ignored
            }
            // Override with fields from second arg
            match &args[1] {
                Value::Object(obj) => {
                    for (k, v) in obj.iter() {
                        result.insert(k.clone(), v.clone());
                    }
                }
                Value::None => {}
                _ => {}
            }
            Ok(Value::Object(vm.heap.alloc(result)))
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
        // The clips of a track, `plays [ hook at bar(8) for 8bars, … ]`. The
        // compiler passes them as one array of objects.
        self.define_native("place_clips", 1, |vm, args| vm.place_clips(&args[0]));
        // `tempo 98 at bar(8)` and `time 3/4 at bar(16)`.
        self.define_native("tempo_change", 2, |vm, args| vm.tempo_change(&args[0], &args[1]));
        self.define_native("time_change", 2, |_, args| match (&args[0], &args[1]) {
            (Value::Ratio { num, denom }, Value::Duration(_)) if *num > 0 && *denom > 0 => Ok(Value::None),
            _ => Err(RuntimeError::new("A time change is written `time 3/4 at bar(16)`.")),
        });
        // A track's `delay: 0.25beats`.
        self.define_native("delay_notes", 3, |vm, args| vm.delay_notes(&args[0], &args[1], &args[2]));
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

        // With syntax support: base with { overrides }
        self.define_native("__with__", 2, |vm, args| {
            let base = &args[0];
            let overrides = &args[1];

            match (base, overrides) {
                (Value::Track(track), Value::Object(obj)) => {
                    let mut new_track = (**track).clone();
                    if let Some(p) = obj.get("pattern") {
                        new_track.pattern = p.clone();
                    }
                    if let Some(i) = obj.get("instrument") {
                        new_track.instrument = i.clone();
                    }
                    if let Some(e) = obj.get("effects") {
                        new_track.effects = Some(e.clone());
                    }
                    if let Some(pan) = obj.get("pan").and_then(Value::as_float) {
                        new_track.pan = Some(pan.clamp(-1.0, 1.0));
                    }
                    Ok(Value::Track(vm.heap.alloc(new_track)))
                }
                (Value::Object(base_obj), Value::Object(override_obj)) => {
                    let mut new_obj = (**base_obj).clone();
                    for (k, v) in override_obj.iter() {
                        new_obj.insert(k.clone(), v.clone());
                    }
                    Ok(Value::Object(vm.heap.alloc(new_obj)))
                }
                _ => Err(RuntimeError::new(format!(
                    "cannot apply 'with' to {} and {}",
                    base.type_name(),
                    overrides.type_name()
                ))),
            }
        });
    }

    fn define_native(
        &mut self,
        name: &str,
        arity: u8,
        func: fn(&mut VM, &[Value]) -> Result<Value, RuntimeError>,
    ) {
        self.define_native_variadic(name, arity, arity, func);
    }

    /// Define a native function that accepts between `min_arity` and `max_arity` arguments.
    /// Missing arguments are padded with `Value::None`.
    fn define_native_variadic(
        &mut self,
        name: &str,
        min_arity: u8,
        max_arity: u8,
        func: fn(&mut VM, &[Value]) -> Result<Value, RuntimeError>,
    ) {
        let native = NativeFunction {
            name: name.to_string(),
            arity: max_arity,
            min_arity,
            func,
        };
        let gc = self.heap.alloc(native);
        self.natives.insert(name.to_string(), gc);
        self.globals
            .define(name.to_string(), Value::NativeFunction(gc));
    }

    fn provided_arg_count(args: &[Value]) -> usize {
        args.iter()
            .rposition(|v| !matches!(v, Value::None))
            .map(|idx| idx + 1)
            .unwrap_or(0)
    }

    /// Read the score at the call's clock. An arrangement can reuse a phrase
    /// originally cast at a different tempo without retiming the whole song.
    fn speech_score(
        &mut self,
        name: &str,
        args: &[Value],
    ) -> Result<lovelace_vocal::synthesis::Score, RuntimeError> {
        let [performance @ .., tempo, meter] = args else {
            return Err(RuntimeError::new(format!("{name}() needs a phrase.")));
        };
        let mut clock = HashMap::new();
        if !matches!(tempo, Value::None) {
            let valid = match tempo {
                Value::Int(n) => *n > 0,
                Value::Float(n) => n.is_finite() && *n > 0.0,
                _ => false,
            };
            if !valid {
                return Err(RuntimeError::new(format!(
                    "{name}() tempo needs a positive number of beats per minute."
                )));
            }
            clock.insert("tempo".into(), tempo.clone());
        }
        if !matches!(meter, Value::None) {
            if !matches!(meter, Value::Ratio { num: 1..=255, denom: 1..=255 }) {
                return Err(RuntimeError::new(format!(
                    "{name}() meter needs a time signature such as 4/4 or 6/8."
                )));
            }
            clock.insert("time".into(), meter.clone());
        }
        let depth = self.context_stack.len();
        self.context_stack.push(clock);
        let result = super::speech_args::score_from_args(self, name, performance);
        self.context_stack.truncate(depth);
        result
    }

    fn speech_sample(&mut self, name: &str, args: &[Value]) -> Result<Value, RuntimeError> {
        let score = self.speech_score(name, args)?;
        let data = crate::audio::speech::render(&score)
            .map_err(|error| RuntimeError::new(format!("{name}() {error}")))?;
        let value = SampleValue {
            data,
            name: name.to_owned(),
            strip: Default::default(),
            route_bus: None,
            follow: None,
        };
        Ok(Value::Sample(self.heap.alloc(value)))
    }

    /// A time in seconds, from a plain number of seconds or a duration such as
    /// `5ms`, `0.2s` or `1beat`. A duration is read at the declaration's
    /// tempo. Anything else, or a negative time, is an error that starts with
    /// `subject`, such as "The release of gate()": a time that was written is
    /// never replaced by a default. Every parameter that is a time reads it
    /// through this, so `120ms` means the same everywhere.
    pub(super) fn time_seconds(&self, value: &Value, subject: &str) -> Result<f64, RuntimeError> {
        let (tempo, time_sig, sample_rate) = self.envelope_timing_context();
        let seconds = match value {
            Value::Float(seconds) => Some(*seconds),
            Value::Int(seconds) => Some(*seconds as f64),
            duration => duration.duration_to_seconds(tempo, time_sig, sample_rate),
        };
        match seconds {
            Some(seconds) if seconds.is_finite() && seconds >= 0.0 => Ok(seconds),
            Some(seconds) => Err(RuntimeError::new(format!(
                "{subject} must be a time of zero or more, not {seconds} seconds."
            ))),
            None => Err(RuntimeError::new(format!(
                "{subject} must be a time such as 5ms or 0.2s, not a {}.",
                value.type_name()
            ))),
        }
    }

    /// A rate in Hz, from a plain number of Hz (`5`, `5hz`), a duration such
    /// as `250ms` or `1beat`, or a note value such as `1/8`. A duration or a
    /// note value is the length of ONE CYCLE, so `rate: 250ms` is 4 Hz and
    /// `rate: 1/8` is one cycle per eighth note, which is 4 Hz at 120 BPM.
    /// Beats and note values are read at the declaration's tempo. Anything
    /// else, or a duration of zero, is an error that starts with `subject`,
    /// such as "The rate of tremolo()": a rate that was written is never
    /// replaced by a default. This is `mod_lfo`'s reading of a rate, so
    /// `~ lfo(1/8)` and `tremolo(rate: 1/8)` have the same period.
    pub(super) fn rate_hz(&self, value: &Value, subject: &str) -> Result<f64, RuntimeError> {
        let tempo = self.envelope_timing_context().0;
        let period = match value {
            Value::Float(hz) => return Ok(*hz),
            Value::Int(hz) => return Ok(*hz as f64),
            Value::Frequency(hz) => return Ok(*hz),
            // A note value: 1/4 is one beat, 1/8 half of one.
            Value::Ratio { num, denom } if *denom != 0 && *num > 0 => {
                Some(4.0 * *num as f64 / *denom as f64 * 60.0 / tempo)
            }
            Value::Ratio { .. } => Some(0.0),
            Value::Duration(_) | Value::Time { .. } => Some(self.time_seconds(value, subject)?),
            _ => None,
        };
        match period {
            Some(seconds) if seconds.is_finite() && seconds > 0.0 => Ok(1.0 / seconds),
            Some(_) => Err(RuntimeError::new(format!(
                "{subject} is written as the length of one cycle, which must be longer than zero, such as 250ms or 1/8."
            ))),
            None => Err(RuntimeError::new(format!(
                "{subject} must be a rate such as 5hz, or the length of one cycle such as 250ms or 1/8, not a {}.",
                value.type_name()
            ))),
        }
    }

    /// A curve or a modulator written for a time or a rate. `supported` is
    /// whether the effect's timeline moves this parameter, which it does for
    /// a `line { … }` or a `curve { … }` and nothing else. Every other case is
    /// an error that starts with `subject`: the value would otherwise be
    /// dropped and the parameter would play its default.
    fn refuse_moving_value(&self, value: &Value, subject: &str, supported: bool) -> Result<(), RuntimeError> {
        if supported && matches!(value, Value::Signal(_)) && self.extract_envelope_points(value).is_some() {
            return Ok(());
        }
        let what = match value {
            Value::Signal(_) => "a signal",
            Value::Modulated(_) | Value::ModulatedParam { .. } => "a modulator",
            _ => "a per-note value",
        };
        Err(RuntimeError::new(if supported {
            format!("{subject} can move with a line {{ … }} or a curve {{ … }}, not with {what}.")
        } else {
            format!(
                "{subject} cannot move: it cannot take a curve, a modulator or a per-note value ({what} was given), \
                 so the value would be ignored. It is read once, when the effect is built."
            )
        }))
    }

    /// The time and rate parameters of the effect `effect`, read by
    /// `time_seconds` and `rate_hz`. Every one that was written (a parameter
    /// left out, or `none`, is not touched) comes back as a number: seconds,
    /// milliseconds for a parameter in `_ms`, or Hz for a rate, so the
    /// effect's own parser, clamps and defaults stay as they are. A curve or a
    /// modulator on a parameter that the effect's timeline does not move is an
    /// error (`refuse_moving_value`), never a default.
    fn time_args(&self, args: &[Value], effect: &str, times: &[TimeArg]) -> Result<Vec<Value>, RuntimeError> {
        let read = |value: &Value, time: &TimeArg, unit: TimeUnit| -> Result<Option<Value>, RuntimeError> {
            let subject = format!("The {} of {effect}()", time.name);
            if matches!(value, Value::None) {
                return Ok(None);
            }
            if matches!(
                value,
                Value::Signal(_) | Value::Modulated(_) | Value::ModulatedParam { .. } | Value::NoteParam { .. }
            ) {
                self.refuse_moving_value(value, &subject, time.curve)?;
                return Ok(None);
            }
            if unit == TimeUnit::Hertz {
                return Ok(Some(Value::Float(self.rate_hz(value, &subject)?)));
            }
            let seconds = self.time_seconds(value, &subject)?;
            let is_duration = matches!(value, Value::Duration(_) | Value::Time { .. });
            Ok(Some(match (unit == TimeUnit::Milliseconds, is_duration) {
                (false, _) => Value::Float(seconds),
                (true, true) => Value::Float(seconds * 1000.0),
                // A plain number in a field that counts milliseconds is
                // already in them.
                (true, false) => value.clone(),
            }))
        };
        let mut resolved = args.to_vec();
        if let Some(Value::Object(obj)) = args.first() {
            let mut fields: HashMap<String, Value> = obj.iter().map(|(key, value)| (key.clone(), value.clone())).collect();
            for time in times {
                for key in time.keys {
                    if let Some(value) = obj.get(*key) {
                        let unit = if key.ends_with("_ms") { TimeUnit::Milliseconds } else { time.unit };
                        if let Some(number) = read(value, time, unit)? {
                            fields.insert((*key).to_string(), number);
                        }
                    }
                }
            }
            resolved[0] = Value::Object(self.heap.alloc(fields));
        } else {
            for time in times {
                if let Some(number) = args.get(time.slot).map(|value| read(value, time, time.unit)).transpose()?.flatten() {
                    resolved[time.slot] = number;
                }
            }
        }
        Ok(resolved)
    }

    /// A length in beats, for a parameter whose plain number counts beats
    /// (`seq`'s step, `quantize`'s grid, `humanize`'s jitter). A duration such
    /// as `250ms` is read at the declaration's tempo, and a note value such as
    /// `1/16` is that note: a sixteenth note, a quarter of a beat, as it is
    /// in a pattern (`duration_value_to_beats`). `None` for a parameter left
    /// out. Anything else that is not a number is an error that starts with
    /// `subject`.
    fn beats_arg(&self, value: &Value, subject: &str) -> Result<Option<f64>, RuntimeError> {
        match value {
            Value::None => Ok(None),
            Value::Duration(_) | Value::Time { .. } => {
                let seconds = self.time_seconds(value, subject)?;
                Ok(Some(seconds * self.envelope_timing_context().0 / 60.0))
            }
            Value::Ratio { num, denom } if *denom != 0 => Ok(Some(4.0 * *num as f64 / *denom as f64)),
            Value::Signal(_) | Value::Modulated(_) | Value::ModulatedParam { .. } | Value::NoteParam { .. } => {
                self.refuse_moving_value(value, subject, false).map(|()| None)
            }
            other => other.as_float().filter(|beats| beats.is_finite()).map(Some).ok_or_else(|| {
                RuntimeError::new(format!(
                    "{subject} must be a length such as 1beat, 250ms or 1/16, or a number of beats, not a {}.",
                    other.type_name()
                ))
            }),
        }
    }

    /// Read the sustain level of `adsr`, a number from 0 to 1.
    fn envelope_level(value: &Value) -> Result<f64, RuntimeError> {
        match value.as_float() {
            Some(level) if level.is_finite() => Ok(level.clamp(0.0, 1.0)),
            _ => Err(RuntimeError::new(format!(
                "The sustain level of adsr() must be a number from 0 to 1. It got {}.",
                value.type_name()
            ))),
        }
    }

    /// The name of the processor at `node`, for error messages.
    fn stage_name(&self, node: u32) -> String {
        self.audio
            .as_ref()
            .and_then(|audio| audio.graph.get_node(crate::audio::NodeId(node)))
            .map(|n| n.processor.debug_name().to_lowercase())
            .unwrap_or_else(|| "signal".to_string())
    }

    /// The first stage of the chain whose last stage is `tail`, following
    /// the arrows that built it. A stage that does not take an input, such
    /// as an oscillator, cannot start a chain an arrow leads into.
    fn chain_head(&self, tail: u32) -> Result<u32, RuntimeError> {
        let mut head = tail;
        while let Some(&before) = self.chain_inputs.get(&head) {
            head = before;
        }
        let takes_input = self
            .audio
            .as_ref()
            .and_then(|audio| audio.graph.get_node(crate::audio::NodeId(head)))
            .is_none_or(|n| n.processor.takes_input());
        if takes_input {
            return Ok(head);
        }
        let name = self.stage_name(head);
        Err(RuntimeError::new(if head == tail {
            format!(
                "An arrow leads into `{name}`, which makes its own sound and takes no input, so the chain before it \
                 would be lost. Start the chain with `{name}`, or mix two sounds with `+`."
            )
        } else {
            format!(
                "An arrow leads into a chain that already starts with `{name}`, so nothing could reach its stages. \
                 A chain can be used once. Build a new chain for each use, for example with a function that returns it."
            )
        }))
    }

    /// The stages of the chain whose last stage is `tail`, first to last.
    /// An arrow into the chain must be able to reach its first stage.
    fn chain_stages(&self, tail: u32) -> Result<Vec<u32>, RuntimeError> {
        self.chain_head(tail)?;
        Ok(self.arrow_chain(tail))
    }

    /// The stages the arrows that built the chain ending at `tail` connect,
    /// first to last.
    fn arrow_chain(&self, tail: u32) -> Vec<u32> {
        let mut stages = vec![tail];
        let mut at = tail;
        while let Some(&before) = self.chain_inputs.get(&at) {
            at = before;
            stages.push(at);
        }
        stages.reverse();
        stages
    }

    /// Connect `from` into the first stage of a copy of the chain that ends
    /// at `to`, and return the copy's last stage. `from -> chain` plays every
    /// stage of the chain, the same as the stages written after `from`.
    ///
    /// Every use of a chain gets its own copy, so a chain held in a value
    /// can be used again: `fx -> fx` runs two filters, as two calls of
    /// `lpf` do. A chain with a stage that cannot be copied is connected
    /// itself, and can be used once. A connection the graph refuses, because
    /// it would close a loop, is an error rather than a missing stage.
    fn connect_stage(&mut self, from: u32, to: u32) -> Result<u32, RuntimeError> {
        if self.audio.is_none() {
            return Ok(to);
        }
        self.chain_head(to)?;
        let to = self.copy_chain(to).unwrap_or(to);
        let head = self.chain_head(to)?;
        let audio = self.audio.as_mut().unwrap();
        audio.graph.connect(crate::audio::NodeId(from), crate::audio::NodeId(head));
        let connected = audio
            .graph
            .node_inputs(crate::audio::NodeId(head))
            .is_some_and(|inputs| inputs.contains(&crate::audio::NodeId(from)));
        if !connected {
            return Err(RuntimeError::new(format!(
                "An arrow from `{}` into the chain that starts with `{}` would close a loop, so it cannot connect. \
                 The chain has a stage that cannot be copied, so it can be used once. \
                 Build a new chain for each use, for example with a function that returns it.",
                self.stage_name(from),
                self.stage_name(head)
            )));
        }
        self.chain_inputs.insert(head, from);
        Ok(to)
    }

    /// Copy the chain that ends at `tail` into new graph nodes, and return
    /// the copy's last stage. Every node of the chain that depends on its
    /// first stage is copied, branches included, and reads the copies of the
    /// nodes it read. An input from outside the chain, such as a modulation
    /// source, stays shared. What the VM knows about a stage, such as the
    /// envelope of an `adsr` stage, holds for its copy. `None` when a node
    /// cannot be copied.
    fn copy_chain(&mut self, tail: u32) -> Option<u32> {
        use crate::audio::NodeId;
        let stages = self.arrow_stages(tail);
        let pairs = self.audio.as_mut()?.graph.copy_chain_nodes(&stages)?;
        let copies: HashMap<u32, u32> = pairs.iter().map(|(original, copy)| (original.0, copy.0)).collect();
        for (original, copy) in pairs {
            let (original, copy) = (original.0, copy.0);
            if let Some(&before) = self.chain_inputs.get(&original) {
                if let Some(&before_copy) = copies.get(&before) {
                    self.chain_inputs.insert(copy, before_copy);
                }
            }
            if let Some(envelope) = self.amp_envelope_stages.get(&original).copied() {
                self.amp_envelope_stages.insert(copy, envelope);
            }
            if self.summed_effect_nodes.contains(&original) {
                self.summed_effect_nodes.insert(copy);
            }
            if let Some(input) = self.per_note_nodes.get(&original).copied() {
                self.per_note_nodes.insert(copy, input);
            }
            if let Some(drum) = self.drum_chain_heads.get(&original).cloned() {
                self.drum_chain_heads.insert(copy, drum);
            }
        }
        copies.get(&NodeId(tail).0).copied()
    }

    /// The stages of the chain that ends at `tail`, in the order the arrows
    /// that built it connect them. No arrow leads into the first stage, so a
    /// copy of the stages gives it the audio the copy receives. Its graph
    /// inputs, such as the modulation of `lpf_mod`, are part of the chain.
    fn arrow_stages(&self, tail: u32) -> Vec<crate::audio::NodeId> {
        self.arrow_chain(tail).into_iter().map(crate::audio::NodeId).collect()
    }

    /// The graph input of `stage` that an arrow connected, if any.
    fn arrow_input(&self, stage: crate::audio::NodeId) -> Option<crate::audio::NodeId> {
        self.chain_inputs.get(&stage.0).map(|&id| crate::audio::NodeId(id))
    }

    /// Copy the effects after a sample, as stages that each read the one
    /// before them. The effects are the chains of each `->` or `|>` after
    /// the sample, one after another, so one chain can appear more than
    /// once. Each run of stages an arrow joins is copied on its own.
    fn clone_sample_inserts(&self, inserts: &[crate::audio::NodeId]) -> Option<Vec<Box<dyn crate::audio::Processor>>> {
        let graph = &self.audio.as_ref()?.graph;
        let mut processors = Vec::new();
        let mut start = 0;
        for end in 1..=inserts.len() {
            let joined = end < inserts.len() && self.arrow_input(inserts[end]) == Some(inserts[end - 1]);
            if !joined {
                let run = &inserts[start..end];
                processors.extend(graph.clone_stages(run, self.arrow_input(run[0]))?);
                start = end;
            }
        }
        Some(processors)
    }

    /// Check that the effect chain `chain` of a track, a bus or the master
    /// starts with a stage that takes the incoming audio. A source there,
    /// such as an oscillator, would replace the audio with its own sound.
    fn check_effects_take_input(&self, chain: &[crate::audio::NodeId], what: &str) -> Result<(), RuntimeError> {
        let Some(audio) = self.audio.as_ref() else { return Ok(()) };
        let Some(&head) = chain.first() else { return Ok(()) };
        match audio.graph.get_node(head) {
            Some(node) if !node.processor.takes_input() => Err(RuntimeError::new(format!(
                "{what} start with `{}`, which makes its own sound and would replace the audio. \
                 Start the effects with a stage that takes audio in, such as `lpf`, or play the sound on its own track.",
                self.stage_name(head.0)
            ))),
            _ => Ok(()),
        }
    }

    /// Check that copying `chain` copies every stage that feeds `tail`.
    fn check_whole_chain(
        &self,
        tail: crate::audio::NodeId,
        chain: &[crate::audio::NodeId],
        first_input: Option<crate::audio::NodeId>,
        what: &str,
    ) -> Result<(), RuntimeError> {
        let Some(audio) = self.audio.as_ref() else { return Ok(()) };
        let mut upstream = audio.graph.upstream_of(tail);
        if let Some(input) = first_input {
            for id in audio.graph.upstream_of(input) {
                upstream.remove(&id);
            }
        }
        let copied = audio.graph.nodes_copied(chain, first_input);
        let mut left_out: Vec<String> = upstream.difference(&copied).map(|id| self.stage_name(id.0)).collect();
        if left_out.is_empty() {
            return Ok(());
        }
        left_out.sort();
        Err(RuntimeError::new(format!(
            "{what} has stages that feed its chain from the side: {}. The engine cannot copy them with the chain. \
             Write the chain as one line of `->` stages.",
            left_out.join(", ")
        )))
    }

    /// Make the graph node of an `adsr` or `ar` stage and remember its envelope.
    fn amp_envelope_stage(&mut self, envelope: Envelope) -> Result<Value, RuntimeError> {
        let Some(audio) = self.audio.as_mut() else {
            return Ok(Value::None);
        };
        let node_id = audio.graph.add_node(Box::new(crate::audio::graph::PassThrough));
        self.amp_envelope_stages.insert(node_id.0, envelope);
        Ok(Value::Signal(SignalId(node_id.0)))
    }

    fn is_envelope_stage(stages: &HashMap<u32, Envelope>, value: &Value) -> bool {
        matches!(value, Value::Signal(id) if stages.contains_key(&id.0))
    }

    /// The envelope of a signal made by `adsr(...)` or `ar(...)`.
    fn amp_envelope_of(&self, value: &Value) -> Option<Envelope> {
        match value {
            Value::Signal(id) => self.amp_envelope_stages.get(&id.0).copied(),
            _ => None,
        }
    }

    /// Wrap an oscillator built from `@pitch` so that it follows the played
    /// note at the same ratio. An oscillator with a fixed frequency is returned
    /// as it is.
    fn follow_note_pitch(
        processor: Box<dyn crate::audio::Processor>,
        freq: &Value,
    ) -> Box<dyn crate::audio::Processor> {
        match freq.as_note_pitch() {
            Some((ratio, offset_hz)) => {
                Box::new(crate::stdlib::NotePitchTracker::new(processor, ratio, offset_hz))
            }
            None => processor,
        }
    }

    fn is_note_pitch_operand(a: &Value, b: &Value) -> bool {
        a.as_note_pitch().is_some() || b.as_note_pitch().is_some()
    }

    /// Arithmetic on a frequency that follows the played note.
    ///
    /// The result stays `note_hz * ratio + offset_hz`: multiplying or dividing
    /// by a number scales both terms, and adding or subtracting a number or a
    /// frequency moves the offset. Anything else cannot follow the note, so it
    /// is an error instead of a value read at one fixed note.
    fn note_pitch_arithmetic(op: char, a: &Value, b: &Value) -> Result<Value, RuntimeError> {
        let scalar = |v: &Value| match v {
            Value::Int(n) => Some(*n as f64),
            Value::Float(f) => Some(*f),
            Value::Ratio { num, denom } if *denom != 0 => Some(*num as f64 / *denom as f64),
            _ => None,
        };
        let hz = |v: &Value| match v {
            Value::Frequency(f) => Some(*f),
            other => scalar(other),
        };
        let pitch = |ratio: f64, offset_hz: f64| Ok(Value::NotePitch { ratio, offset_hz });
        let result = match (op, a.as_note_pitch(), b.as_note_pitch()) {
            ('*', Some((r, o)), None) => scalar(b).map(|k| pitch(r * k, o * k)),
            ('*', None, Some((r, o))) => scalar(a).map(|k| pitch(r * k, o * k)),
            ('/', Some((r, o)), None) => scalar(b).filter(|k| *k != 0.0).map(|k| pitch(r / k, o / k)),
            ('+', Some((r, o)), None) => hz(b).map(|c| pitch(r, o + c)),
            ('+', None, Some((r, o))) => hz(a).map(|c| pitch(r, o + c)),
            ('-', Some((r, o)), None) => hz(b).map(|c| pitch(r, o - c)),
            ('-', Some((r1, o1)), Some((r2, o2))) => Some(pitch(r1 - r2, o1 - o2)),
            ('+', Some((r1, o1)), Some((r2, o2))) => Some(pitch(r1 + r2, o1 + o2)),
            _ => None,
        };
        result.unwrap_or_else(|| {
            Err(RuntimeError::new(format!(
                "@pitch can only be scaled by a number or shifted by a frequency, so {} {} {} cannot follow the played note.",
                a.type_name(),
                op,
                b.type_name()
            )))
        })
    }

    /// Read a filter key-tracking reference as a MIDI note. Pitch literals are
    /// preferred; numeric MIDI values and frequency literals are also accepted.
    fn filter_root_note(value: &Value) -> f64 {
        match value {
            Value::Pitch { midi, cents } => *midi as f64 + *cents as f64 / 100.0,
            Value::Frequency(hz) if hz.is_finite() && *hz > 0.0 => {
                69.0 + 12.0 * (*hz / 440.0).log2()
            }
            _ => value.as_float().filter(|v| v.is_finite()).unwrap_or(60.0),
        }
    }

    fn parse_freq_qualified(value: &Value) -> Option<(f64, f64)> {
        if let Value::Object(obj) = value {
            let gain = obj.get("value").and_then(Value::as_float)?;
            let freq = obj.get("freq").and_then(Value::as_float)?;
            Some((gain, freq))
        } else {
            None
        }
    }

    fn parse_compressor_params(args: &[Value]) -> (f64, f64, f64, f64, f64) {
        let default_threshold = -20.0;
        let default_ratio = 4.0;
        let default_attack = 0.01;
        let default_release = 0.1;
        let default_makeup = 0.0;

        if let Value::Object(obj) = &args[0] {
            let threshold = obj
                .get("threshold")
                .or_else(|| obj.get("thresh"))
                .and_then(Value::as_float)
                .unwrap_or(default_threshold);
            let ratio = obj
                .get("ratio")
                .and_then(Value::as_float)
                .unwrap_or(default_ratio)
                .max(1.0);
            let attack = obj
                .get("attack")
                .and_then(Value::as_float)
                .unwrap_or(default_attack);
            let release = obj
                .get("release")
                .and_then(Value::as_float)
                .unwrap_or(default_release);
            let makeup = obj
                .get("makeup")
                .or_else(|| obj.get("gain"))
                .and_then(Value::as_float)
                .unwrap_or(default_makeup);
            return (threshold, ratio, attack, release, makeup);
        }

        let provided = Self::provided_arg_count(args);
        let a0 = args[0].as_float();
        let a1 = args[1].as_float();
        let a2 = args[2].as_float();
        let a3 = args[3].as_float();

        let (threshold, ratio) = match provided {
            0 => (default_threshold, default_ratio),
            1 => (a0.unwrap_or(default_threshold), default_ratio),
            _ => {
                let first = a0.unwrap_or(default_threshold);
                let second = a1.unwrap_or(default_ratio);
                if first > 0.0 && second < 0.0 {
                    (second, first)
                } else {
                    (first, second)
                }
            }
        };

        let attack = if provided >= 3 {
            a2.unwrap_or(default_attack)
        } else {
            default_attack
        };
        let release = if provided >= 4 {
            a3.unwrap_or(default_release)
        } else {
            default_release
        };
        let makeup = if provided >= 5 {
            args[4].as_float().unwrap_or(default_makeup)
        } else {
            default_makeup
        };

        (threshold, ratio.max(1.0), attack, release, makeup)
    }

    /// The slope of `lpf` or `hpf` when it is steeper than 12 dB per octave:
    /// `None` for no slope or 12, the slope for 24 or 48, and an error for
    /// any other value.
    fn filter_slope(args: &[Value], call: &str) -> Result<Option<u32>, RuntimeError> {
        let Some(value) = args.get(4).filter(|v| !matches!(v, Value::None)) else { return Ok(None) };
        match value.as_float() {
            Some(12.0) => Ok(None),
            Some(slope) if slope == 24.0 || slope == 48.0 => Ok(Some(slope as u32)),
            _ => Err(RuntimeError::new(format!(
                "The slope of {call}() is 12, 24 or 48 dB per octave. It got {}.",
                match value.as_float() {
                    Some(slope) => slope.to_string(),
                    None => value.type_name().to_string(),
                }
            ))),
        }
    }

    /// Build a 24 or 48 dB per octave `lpf` or `hpf`. Its resonance defaults
    /// to 0, the plain Butterworth response.
    fn build_steep_filter(
        vm: &mut VM,
        args: &[Value],
        kind: crate::stdlib::SteepKind,
        slope: u32,
    ) -> Result<Value, RuntimeError> {
        use crate::stdlib::SteepFilter;
        let res = args[1].as_float().unwrap_or(0.0);
        let keytrack = args[2].as_float().unwrap_or(0.0);
        let root_note = Self::filter_root_note(&args[3]);
        let processor: Box<dyn crate::audio::Processor> = match &args[0] {
            Value::ModulatedParam { base, source, depth } => {
                let filter = Box::new(SteepFilter::new(kind, *base, res, slope).with_key_tracking(keytrack, root_note));
                Box::new(crate::audio::ModulatedProcessor::new(filter).with_mod("freq", *base, source, *depth))
            }
            value => match value.as_affine() {
                Some((base, vel)) if vel != 0.0 => Box::new(
                    SteepFilter::new(kind, base, res, slope).with_vel_depth(vel).with_key_tracking(keytrack, root_note),
                ),
                _ => {
                    let freq = value.as_float().unwrap_or(1000.0);
                    Box::new(SteepFilter::new(kind, freq, res, slope).with_key_tracking(keytrack, root_note))
                }
            },
        };
        let processor = vm.with_timeline_envelopes(processor, args, &[
            ("cutoff", &["cutoff", "freq", "frequency"]),
            ("resonance", &["resonance", "res", "q"]),
        ]);
        let audio = vm.audio.as_mut().ok_or_else(|| RuntimeError::new("no audio engine"))?;
        let node_id = audio.graph.add_node(processor);
        Ok(Value::Signal(SignalId(node_id.0)))
    }

    /// Add `processor` to the graph as a new stage.
    fn add_effect(vm: &mut VM, processor: Box<dyn crate::audio::Processor>) -> Result<Value, RuntimeError> {
        let audio = vm.audio.as_mut().ok_or_else(|| RuntimeError::new("no audio engine"))?;
        let node_id = audio.graph.add_node(processor);
        Ok(Value::Signal(SignalId(node_id.0)))
    }

    /// Build `mid(chain)` or `side(chain)`: a copy of `chain` that runs on
    /// the mid or the side signal only.
    fn build_mid_side(vm: &mut VM, args: &[Value], part: crate::stdlib::MidSidePart) -> Result<Value, RuntimeError> {
        let call = match part {
            crate::stdlib::MidSidePart::Mid => "mid",
            crate::stdlib::MidSidePart::Side => "side",
        };
        let Some(Value::Signal(tail)) = args.first() else {
            return Err(RuntimeError::new(format!(
                "{call}() takes a chain of effects, such as {call}(hpf(120)) or {call}(eq_peak(3000, 2, 1) -> compress(-20, 2)). It got {}.",
                args.first().map_or("nothing", |v| v.type_name())
            )));
        };
        let stages: Vec<crate::audio::NodeId> = vm.arrow_chain(tail.0).into_iter().map(crate::audio::NodeId).collect();
        let audio = vm.audio.as_ref().ok_or_else(|| RuntimeError::new("no audio engine"))?;
        if let Some(head) = stages.first().and_then(|id| audio.graph.get_node(*id)) {
            if !head.processor.takes_input() {
                let name = head.processor.debug_name().to_lowercase();
                return Err(RuntimeError::new(format!(
                    "{call}() takes a chain of effects that processes the {call} signal, but the chain starts with `{name}`, \
                     which makes its own sound. Start the chain with an effect, such as {call}(hpf(120))."
                )));
            }
        }
        let chain = audio.graph.clone_stages(&stages, None).ok_or_else(|| {
            RuntimeError::new(format!("{call}() cannot copy the chain it got, because a stage in it cannot be copied."))
        })?;
        let summed = stages.iter().any(|id| vm.summed_effect_nodes.contains(&id.0));
        let value = Self::add_effect(vm, Box::new(crate::stdlib::MidSide::new(part, chain)))?;
        if let (true, Value::Signal(id)) = (summed, &value) {
            vm.summed_effect_nodes.insert(id.0);
        }
        Ok(value)
    }

    /// One value per band from `value`: a number for every band, or an
    /// array with one number per band. Times may be durations.
    fn per_band(
        vm: &VM,
        value: Option<&Value>,
        bands: usize,
        name: &str,
        seconds: bool,
        default: impl Fn(usize) -> f64,
    ) -> Result<Vec<f64>, RuntimeError> {
        let read = |v: &Value| -> Result<f64, RuntimeError> {
            if seconds {
                vm.time_seconds(v, &format!("The {name} of multiband()"))
            } else {
                v.as_float().ok_or_else(|| {
                    RuntimeError::new(format!("The {name} of multiband() must be a number. It got {}.", v.type_name()))
                })
            }
        };
        match value {
            None | Some(Value::None) => Ok((0..bands).map(default).collect()),
            Some(Value::Array(items)) => {
                if items.len() != bands {
                    return Err(RuntimeError::new(format!(
                        "multiband() has {bands} bands, so its {name} takes one value or {bands}. It got {}.",
                        items.len()
                    )));
                }
                items.iter().map(read).collect()
            }
            Some(other) => Ok(vec![read(other)?; bands]),
        }
    }

    /// Build `multiband`. `crossovers` is an array of one to three
    /// frequencies, so two to four bands. `threshold`, `ratio`, `attack`,
    /// `release` and `makeup` take one value for every band or an array with
    /// one per band. `knee` is in dB. Every parameter has a default: the
    /// voicing of [`crate::stdlib::MultibandCompressor`].
    fn build_multiband(vm: &mut VM, args: &[Value]) -> Result<Value, RuntimeError> {
        use crate::stdlib::{BandSettings, MultibandCompressor};
        let arg = |key: &str, slot: usize| -> Option<Value> {
            match args.first() {
                Some(Value::Object(obj)) => obj.get(key).cloned(),
                _ => args.get(slot).filter(|v| !matches!(v, Value::None)).cloned(),
            }
        };
        let crossovers: Vec<f64> = match arg("crossovers", 0) {
            None => MultibandCompressor::DEFAULT_CROSSOVERS.to_vec(),
            Some(Value::Array(items)) if (1..=3).contains(&items.len()) => items
                .iter()
                .map(|v| v.as_float().ok_or_else(|| RuntimeError::new("The crossovers of multiband() must be frequencies.")))
                .collect::<Result<_, _>>()?,
            Some(Value::Array(items)) => {
                return Err(RuntimeError::new(format!(
                    "multiband() takes one to three crossovers, for two to four bands. It got {}.",
                    items.len()
                )))
            }
            Some(other) => vec![other.as_float().ok_or_else(|| {
                RuntimeError::new("The crossovers of multiband() must be a frequency or an array of frequencies.")
            })?],
        };
        let bands = crossovers.len() + 1;
        let defaults = MultibandCompressor::DEFAULT_BANDS;
        let voice = |i: usize| defaults[((i * (defaults.len() - 1)) as f64 / (bands - 1) as f64).round() as usize];
        let threshold = Self::per_band(vm, arg("threshold", 1).as_ref(), bands, "threshold", false, |i| voice(i).threshold)?;
        let ratio = Self::per_band(vm, arg("ratio", 2).as_ref(), bands, "ratio", false, |i| voice(i).ratio)?;
        let attack = Self::per_band(vm, arg("attack", 3).as_ref(), bands, "attack", true, |i| voice(i).attack)?;
        let release = Self::per_band(vm, arg("release", 4).as_ref(), bands, "release", true, |i| voice(i).release)?;
        let makeup = Self::per_band(vm, arg("makeup", 5).as_ref(), bands, "makeup", false, |i| voice(i).makeup)?;
        let knee = arg("knee", 6).and_then(|v| v.as_float()).unwrap_or(MultibandCompressor::DEFAULT_KNEE_DB);
        let settings: Vec<BandSettings> = (0..bands)
            .map(|i| BandSettings {
                threshold: threshold[i],
                ratio: ratio[i],
                attack: attack[i],
                release: release[i],
                makeup: makeup[i],
            })
            .collect();
        Self::add_effect(vm, Box::new(MultibandCompressor::new(&crossovers, &settings, knee)))
    }

    /// Build `equalizer`: seven bands, each a named argument holding a record
    /// of its values, such as `low_cut: { freq: 40hz, slope: 24 }`. A band
    /// that is written is on unless its record says `on: false`. A band that
    /// is left out keeps its default: a cut is off and a bell or a shelf is
    /// flat. A value may be a curve (`gain: line { 0: 0, 4bars: -6 }`), which
    /// moves it along the song. The object form `equalizer({ low_cut: … })`
    /// takes the same bands.
    fn build_equalizer(vm: &mut VM, args: &[Value]) -> Result<Value, RuntimeError> {
        use crate::stdlib::equalizer::{value_names, Equalizer, BANDS};
        let object_form = match args.first() {
            Some(Value::Object(obj)) => BANDS.iter().any(|slot| obj.get(slot.name).is_some()),
            _ => false,
        };
        let band_value = |i: usize| -> Option<Value> {
            if object_form {
                let Some(Value::Object(obj)) = args.first() else { return None };
                obj.get(BANDS[i].name).cloned()
            } else {
                args.get(i).filter(|v| !matches!(v, Value::None)).cloned()
            }
        };
        let mut bands = BANDS.map(|slot| slot.default);
        let mut curves: Vec<(String, Box<dyn crate::audio::Processor>)> = Vec::new();
        for (i, slot) in BANDS.iter().enumerate() {
            let Some(value) = band_value(i) else { continue };
            let fields = value_names(slot.kind);
            let example = if slot.kind.is_cut() { "{ freq: 40hz, slope: 24 }" } else { "{ freq: 350hz, gain: -3db, q: 0.8 }" };
            let Value::Object(record) = &value else {
                return Err(RuntimeError::new(format!(
                    "The {} band of equalizer() takes a record of its values, such as {}: {example}. It got {}.",
                    slot.name, slot.name, value.type_name()
                )));
            };
            // A band that is written is on, unless it says otherwise.
            let mut band = bands[i].with_value(slot.kind, 3, 1.0);
            for (key, field_value) in record.iter() {
                let field = match key.as_str() {
                    "frequency" => "freq",
                    "resonance" => "res",
                    other => other,
                };
                let Some(index) = fields.iter().position(|f| *f == field) else {
                    return Err(RuntimeError::new(format!(
                        "The {} band of equalizer() has no value `{key}`. Its values are {}.",
                        slot.name,
                        fields.map(|f| format!("`{f}`")).join(", ")
                    )));
                };
                let number = match field_value {
                    Value::Bool(on) => Some(if *on { 1.0 } else { 0.0 }),
                    Value::Signal(_) => match vm.extract_envelope_points(field_value) {
                        Some(points) => {
                            let envelope = vm.audio.as_ref().and_then(|audio| {
                                let Value::Signal(sid) = field_value else { return None };
                                audio.graph.get_node(crate::audio::NodeId(sid.0))?.processor.clone_processor()
                            });
                            if let Some(envelope) = envelope {
                                curves.push((format!("{}_{field}", slot.name), envelope));
                            }
                            points.first().map(|p| p.1)
                        }
                        None => None,
                    },
                    other => other.as_float(),
                };
                let Some(number) = number else {
                    return Err(RuntimeError::new(format!(
                        "The {field} of the {} band of equalizer() must be a number{}. It got {}.",
                        slot.name,
                        if field == "on" { ", true or false" } else { " or a curve" },
                        field_value.type_name()
                    )));
                };
                band = band.with_value(slot.kind, index, number);
            }
            bands[i] = band;
        }
        let mut processor = crate::audio::modulation::TimelineParamProcessor::new(Box::new(Equalizer::new(bands)));
        for (name, envelope) in curves {
            processor = processor.with_envelope(&name, envelope, 1.0);
        }
        Self::add_effect(vm, processor.into_processor())
    }

    /// Build `compress` from its arguments: the five positional ones, then
    /// `knee` (dB), `detector` ("peak" or "rms"), `window` (seconds, the RMS
    /// window), `detector_hpf` (Hz, 0 for none), `mix` (0 to 1) and
    /// `auto_makeup` (true or false). The object form takes the same keys.
    fn build_compressor(vm: &mut VM, args: &[Value]) -> Result<Value, RuntimeError> {
        use crate::stdlib::{Compressor, Detector};
        let args = &vm.time_args(args, "compress", &[
            TimeArg::new("attack", 2, &["attack"]),
            TimeArg::new("release", 3, &["release"]),
        ])?[..];
        let (threshold, ratio, attack, release, makeup) = Self::parse_compressor_params(args);
        let named = |key: &str, slot: usize| -> Option<&Value> {
            match args.first() {
                Some(Value::Object(obj)) => obj.get(key),
                _ => args.get(slot).filter(|v| !matches!(v, Value::None)),
            }
        };
        let knee = named("knee", 5).and_then(Value::as_float).unwrap_or(6.0);
        let detector = match named("detector", 6) {
            None => Detector::Peak,
            Some(Value::String(mode)) if mode.eq_ignore_ascii_case("peak") => Detector::Peak,
            Some(Value::String(mode)) if mode.eq_ignore_ascii_case("rms") => Detector::Rms,
            Some(other) => {
                return Err(RuntimeError::new(format!(
                    "The detector of compress() is \"peak\" or \"rms\". It got {}.",
                    other.type_name()
                )))
            }
        };
        let window = match named("window", 7) {
            Some(value) => vm.time_seconds(value, "The window of compress()")?,
            None => 0.05,
        };
        let detector_hpf = named("detector_hpf", 8).and_then(Value::as_float).unwrap_or(0.0);
        let mix = named("mix", 9).and_then(Value::as_float).unwrap_or(1.0);
        let auto_makeup = match named("auto_makeup", 10) {
            Some(Value::Bool(on)) => *on,
            Some(other) => other.as_float().is_some_and(|v| v != 0.0),
            None => false,
        };
        let processor = Box::new(
            Compressor::new(threshold, ratio, attack, release)
                .with_makeup(makeup)
                .with_knee(knee)
                .with_detector(detector, window)
                .with_detector_hpf(detector_hpf)
                .with_mix(mix)
                .with_auto_makeup(auto_makeup),
        );
        let audio = vm.audio.as_mut().ok_or_else(|| RuntimeError::new("no audio engine"))?;
        let node_id = audio.graph.add_node(processor);
        Ok(Value::Signal(SignalId(node_id.0)))
    }

    fn parse_gate_params(args: &[Value]) -> (f64, f64, f64, f64, f64) {
        let default_threshold = -36.0;
        let default_attack = 0.004;
        let default_release = 0.08;
        let default_range = 0.0;
        let default_mix = 1.0;

        if let Value::Object(obj) = &args[0] {
            let threshold = obj
                .get("threshold")
                .or_else(|| obj.get("thresh"))
                .and_then(Value::as_float)
                .unwrap_or(default_threshold)
                .clamp(-80.0, 0.0);
            let attack = obj
                .get("attack")
                .and_then(Value::as_float)
                .unwrap_or(default_attack)
                .clamp(0.0001, 0.2);
            let release = obj
                .get("release")
                .and_then(Value::as_float)
                .unwrap_or(default_release)
                .clamp(0.001, 1.0);
            let range = obj
                .get("range")
                .or_else(|| obj.get("floor"))
                .and_then(Value::as_float)
                .unwrap_or(default_range)
                .clamp(0.0, 1.0);
            let mix = obj
                .get("mix")
                .or_else(|| obj.get("wet"))
                .and_then(Value::as_float)
                .unwrap_or(default_mix)
                .clamp(0.0, 1.0);
            return (threshold, attack, release, range, mix);
        }

        let provided = Self::provided_arg_count(args);
        let threshold = args[0].as_float().unwrap_or(default_threshold).clamp(-80.0, 0.0);
        let attack = if provided >= 2 {
            args[1].as_float().unwrap_or(default_attack).clamp(0.0001, 0.2)
        } else {
            default_attack
        };
        let release = if provided >= 3 {
            args[2].as_float().unwrap_or(default_release).clamp(0.001, 1.0)
        } else {
            default_release
        };
        let range = if provided >= 4 {
            args[3].as_float().unwrap_or(default_range).clamp(0.0, 1.0)
        } else {
            default_range
        };
        let mix = if provided >= 5 {
            args[4].as_float().unwrap_or(default_mix).clamp(0.0, 1.0)
        } else {
            default_mix
        };

        (threshold, attack, release, range, mix)
    }

    fn parse_reverb_params(args: &[Value]) -> (f64, f64, f64, f64, Option<f64>) {
        let default_size = 0.8;
        let default_damping = 0.5;
        let default_mix = 0.3;
        let default_diffusion = 0.5;

        if let Value::Object(obj) = &args[0] {
            let size = obj
                .get("size")
                .or_else(|| obj.get("room"))
                .and_then(Value::as_float)
                .unwrap_or(default_size)
                .clamp(0.1, 2.0);
            let damping = obj
                .get("damping")
                .or_else(|| obj.get("damp"))
                .and_then(Value::as_float)
                .unwrap_or(default_damping)
                .clamp(0.0, 1.0);
            let mix = obj
                .get("mix")
                .or_else(|| obj.get("wet"))
                .and_then(Value::as_float)
                .unwrap_or(default_mix)
                .clamp(0.0, 1.0);
            let diffusion = obj
                .get("diffusion")
                .or_else(|| obj.get("diff"))
                .and_then(Value::as_float)
                .unwrap_or(default_diffusion)
                .clamp(0.0, 1.0);

            let predelay = if let Some(v) = obj
                .get("predelay")
                .or_else(|| obj.get("pre_delay"))
                .or_else(|| obj.get("pre"))
                .and_then(Value::as_float)
            {
                Some(v)
            } else {
                obj.get("predelay_ms")
                    .or_else(|| obj.get("pre_ms"))
                    .and_then(Value::as_float)
                    .map(|ms| ms * 0.001)
            };

            return (size, damping, mix, diffusion, predelay);
        }

        let provided = Self::provided_arg_count(args);
        let size = args[0].as_float().unwrap_or(default_size).clamp(0.1, 2.0);
        let damping = args[1].as_float().unwrap_or(default_damping).clamp(0.0, 1.0);
        let mix = args[2].as_float().unwrap_or(default_mix).clamp(0.0, 1.0);
        let diffusion = if provided >= 4 {
            args[3].as_float().unwrap_or(default_diffusion).clamp(0.0, 1.0)
        } else {
            default_diffusion
        };
        let predelay = if provided >= 5 {
            args[4].as_float()
        } else {
            None
        };
        (size, damping, mix, diffusion, predelay)
    }

    fn parse_comb_params(args: &[Value]) -> (f64, f64, f64, f64) {
        let default_time = 0.012;
        let default_feedback = 0.4;
        let default_damping = 0.25;
        let default_mix = 1.0;

        if let Value::Object(obj) = &args[0] {
            let time = obj
                .get("time")
                .or_else(|| obj.get("delay"))
                .and_then(Value::as_float)
                .unwrap_or(default_time)
                .clamp(0.001, 0.1);
            let feedback = obj
                .get("feedback")
                .or_else(|| obj.get("fb"))
                .and_then(Value::as_float)
                .unwrap_or(default_feedback)
                .clamp(-0.99, 0.99);
            let damping = obj
                .get("damping")
                .or_else(|| obj.get("damp"))
                .and_then(Value::as_float)
                .unwrap_or(default_damping)
                .clamp(0.0, 1.0);
            let mix = obj
                .get("mix")
                .or_else(|| obj.get("wet"))
                .and_then(Value::as_float)
                .unwrap_or(default_mix)
                .clamp(0.0, 1.0);
            return (time, feedback, damping, mix);
        }

        let provided = Self::provided_arg_count(args);
        let time = args[0].as_float().unwrap_or(default_time).clamp(0.001, 0.1);
        let feedback = if provided >= 2 {
            args[1].as_float().unwrap_or(default_feedback).clamp(-0.99, 0.99)
        } else {
            default_feedback
        };
        let damping = if provided >= 3 {
            args[2].as_float().unwrap_or(default_damping).clamp(0.0, 1.0)
        } else {
            default_damping
        };
        let mix = if provided >= 4 {
            args[3].as_float().unwrap_or(default_mix).clamp(0.0, 1.0)
        } else {
            default_mix
        };

        (time, feedback, damping, mix)
    }

    fn parse_pluck_params(args: &[Value]) -> (f64, f64, f64, f64) {
        let default_freq = 440.0;
        let default_decay = 0.992;
        let default_damping = 0.25;
        let default_excite = 1.0;

        if let Value::Object(obj) = &args[0] {
            let freq = obj
                .get("freq")
                .or_else(|| obj.get("frequency"))
                .or_else(|| obj.get("pitch"))
                .and_then(Value::as_float)
                .unwrap_or(default_freq)
                .clamp(20.0, 5000.0);
            let decay = obj
                .get("decay")
                .or_else(|| obj.get("feedback"))
                .and_then(Value::as_float)
                .unwrap_or(default_decay)
                .clamp(0.90, 0.9999);
            let damping = obj
                .get("damping")
                .or_else(|| obj.get("damp"))
                .or_else(|| obj.get("tone"))
                .and_then(Value::as_float)
                .unwrap_or(default_damping)
                .clamp(0.0, 1.0);
            let excite = obj
                .get("excite")
                .or_else(|| obj.get("pluck"))
                .or_else(|| obj.get("noise"))
                .and_then(Value::as_float)
                .unwrap_or(default_excite)
                .clamp(0.0, 1.0);
            return (freq, decay, damping, excite);
        }

        let provided = Self::provided_arg_count(args);
        let freq = args[0].as_float().unwrap_or(default_freq).clamp(20.0, 5000.0);
        let decay = if provided >= 2 {
            args[1].as_float().unwrap_or(default_decay).clamp(0.90, 0.9999)
        } else {
            default_decay
        };
        let damping = if provided >= 3 {
            args[2].as_float().unwrap_or(default_damping).clamp(0.0, 1.0)
        } else {
            default_damping
        };
        let excite = if provided >= 4 {
            args[3].as_float().unwrap_or(default_excite).clamp(0.0, 1.0)
        } else {
            default_excite
        };

        (freq, decay, damping, excite)
    }

    fn parse_glottal_params(args: &[Value]) -> (f64, f64, f64) {
        let default_freq = 140.0;
        let default_breath = 0.20;
        let default_tenseness = 0.65;

        if let Value::Object(obj) = &args[0] {
            let freq = obj
                .get("freq")
                .or_else(|| obj.get("frequency"))
                .or_else(|| obj.get("pitch"))
                .and_then(Value::as_float)
                .unwrap_or(default_freq)
                .clamp(20.0, 5000.0);
            let breath = obj
                .get("breath")
                .or_else(|| obj.get("noise"))
                .or_else(|| obj.get("aspiration"))
                .and_then(Value::as_float)
                .unwrap_or(default_breath)
                .clamp(0.0, 1.0);
            let tenseness = obj
                .get("tenseness")
                .or_else(|| obj.get("tension"))
                .or_else(|| obj.get("voice"))
                .and_then(Value::as_float)
                .unwrap_or(default_tenseness)
                .clamp(0.0, 1.0);
            return (freq, breath, tenseness);
        }

        let provided = Self::provided_arg_count(args);
        let freq = args[0].as_float().unwrap_or(default_freq).clamp(20.0, 5000.0);
        let breath = if provided >= 2 {
            args[1].as_float().unwrap_or(default_breath).clamp(0.0, 1.0)
        } else {
            default_breath
        };
        let tenseness = if provided >= 3 {
            args[2].as_float().unwrap_or(default_tenseness).clamp(0.0, 1.0)
        } else {
            default_tenseness
        };
        (freq, breath, tenseness)
    }

    fn parse_noise_pink(args: &[Value]) -> bool {
        let normalize = |name: &str| {
            let key = name.trim().to_ascii_lowercase();
            matches!(key.as_str(), "pink" | "pink_noise" | "pinknoise")
        };

        if let Some(name) = args[0].as_string() {
            return normalize(name);
        }

        if let Value::Object(obj) = &args[0] {
            if let Some(name) = obj
                .get("color")
                .or_else(|| obj.get("type"))
                .or_else(|| obj.get("mode"))
                .and_then(Value::as_string)
            {
                return normalize(name);
            }
        }

        false
    }

    fn parse_doubler_params(args: &[Value]) -> (f64, f64, f64, f64) {
        let default_time = 0.022;
        let default_depth = 0.0035;
        let default_rate = 0.35;
        let default_mix = 0.5;

        if let Value::Object(obj) = &args[0] {
            let time = obj
                .get("time")
                .or_else(|| obj.get("delay"))
                .and_then(Value::as_float)
                .unwrap_or(default_time)
                .clamp(0.005, 0.080);
            let depth = obj
                .get("depth")
                .or_else(|| obj.get("detune"))
                .or_else(|| obj.get("mod"))
                .and_then(Value::as_float)
                .unwrap_or(default_depth)
                .clamp(0.0, 0.020);
            let rate = obj
                .get("rate")
                .or_else(|| obj.get("speed"))
                .and_then(Value::as_float)
                .unwrap_or(default_rate)
                .clamp(0.05, 6.0);
            let mix = obj
                .get("mix")
                .or_else(|| obj.get("wet"))
                .and_then(Value::as_float)
                .unwrap_or(default_mix)
                .clamp(0.0, 1.0);
            return (time, depth, rate, mix);
        }

        let provided = Self::provided_arg_count(args);
        let time = args[0].as_float().unwrap_or(default_time).clamp(0.005, 0.080);
        let depth = if provided >= 2 {
            args[1].as_float().unwrap_or(default_depth).clamp(0.0, 0.020)
        } else {
            default_depth
        };
        let rate = if provided >= 3 {
            args[2].as_float().unwrap_or(default_rate).clamp(0.05, 6.0)
        } else {
            default_rate
        };
        let mix = if provided >= 4 {
            args[3].as_float().unwrap_or(default_mix).clamp(0.0, 1.0)
        } else {
            default_mix
        };

        (time, depth, rate, mix)
    }

    /// The rate of `modulate`: Hz, or a note length for one cycle.
    fn lfo_rate(value: &Value) -> Result<crate::audio::sound_lfo::LfoRate, RuntimeError> {
        use crate::audio::sound_lfo::LfoRate;
        use crate::vm::value::DurationRepr;
        let rate = match value {
            Value::Ratio { num, denom } if *denom != 0 => LfoRate::Beats(4.0 * *num as f64 / *denom as f64),
            Value::Duration(DurationRepr::Beats(b)) => LfoRate::Beats(*b),
            Value::Duration(DurationRepr::Bars(b)) => LfoRate::Beats(4.0 * b),
            Value::Duration(DurationRepr::Seconds(s)) => LfoRate::Hertz(1.0 / s.max(1e-3)),
            Value::Duration(DurationRepr::Milliseconds(ms)) => LfoRate::Hertz(1000.0 / ms.max(1.0)),
            Value::Time { seconds } => LfoRate::Hertz(1.0 / seconds.max(1e-3)),
            other => match other.as_float() {
                Some(hz) => LfoRate::Hertz(hz),
                None => {
                    return Err(RuntimeError::new(format!(
                        "modulate() takes its rate in Hz, such as 5hz, or as a note length, such as 1/8. It got a {}.",
                        other.type_name()
                    )))
                }
            },
        };
        Ok(match rate {
            LfoRate::Hertz(hz) => LfoRate::Hertz(hz.clamp(0.01, 50.0)),
            LfoRate::Beats(b) => LfoRate::Beats(b.clamp(1.0 / 64.0, 256.0)),
        })
    }

    /// An LFO shape from its name.
    fn lfo_shape(name: &str) -> Result<crate::audio::LfoShape, RuntimeError> {
        use crate::audio::LfoShape;
        match name.to_lowercase().as_str() {
            "sine" | "sin" => Ok(LfoShape::Sine),
            "triangle" | "tri" => Ok(LfoShape::Triangle),
            "saw" | "sawtooth" => Ok(LfoShape::Saw),
            "square" | "sq" => Ok(LfoShape::Square),
            "random" => Ok(LfoShape::Random),
            other => Err(RuntimeError::new(format!(
                "modulate() has no shape \"{other}\". Use \"sine\", \"triangle\", \"square\", \"saw\" or \"random\"."
            ))),
        }
    }

    fn parse_tremolo_params(args: &[Value]) -> (f64, f64, f64, crate::stdlib::TremoloShape) {
        use crate::stdlib::TremoloShape;
        let default_rate = 5.0;
        let default_depth = 0.7;
        let default_mix = 1.0;
        let default_shape = TremoloShape::Sine;

        if let Value::Object(obj) = &args[0] {
            let rate = obj
                .get("rate")
                .or_else(|| obj.get("speed"))
                .or_else(|| obj.get("freq"))
                .and_then(Value::as_float)
                .unwrap_or(default_rate)
                .clamp(0.05, 20.0);
            let depth = obj
                .get("depth")
                .or_else(|| obj.get("amount"))
                .and_then(Value::as_float)
                .unwrap_or(default_depth)
                .clamp(0.0, 1.0);
            let mix = obj
                .get("mix")
                .or_else(|| obj.get("wet"))
                .and_then(Value::as_float)
                .unwrap_or(default_mix)
                .clamp(0.0, 1.0);
            let shape = obj
                .get("shape")
                .or_else(|| obj.get("mode"))
                .or_else(|| obj.get("wave"))
                .and_then(Value::as_string)
                .map(TremoloShape::from_str)
                .unwrap_or(default_shape);
            return (rate, depth, mix, shape);
        }

        let provided = Self::provided_arg_count(args);
        let rate = args[0].as_float().unwrap_or(default_rate).clamp(0.05, 20.0);
        let depth = if provided >= 2 {
            args[1].as_float().unwrap_or(default_depth).clamp(0.0, 1.0)
        } else {
            default_depth
        };
        let mix = if provided >= 3 {
            args[2].as_float().unwrap_or(default_mix).clamp(0.0, 1.0)
        } else {
            default_mix
        };
        let shape = if provided >= 4 {
            args[3]
                .as_string()
                .map(TremoloShape::from_str)
                .unwrap_or(default_shape)
        } else {
            default_shape
        };
        (rate, depth, mix, shape)
    }

    fn parse_formant_morph_value(value: &Value) -> Option<f64> {
        if let Some(s) = value.as_string() {
            let morph = match s.to_lowercase().as_str() {
                "a" | "ah" => 0.0,
                "e" | "eh" => 0.25,
                "i" | "ee" => 0.5,
                "o" | "oh" => 0.75,
                "u" | "oo" => 1.0,
                _ => return None,
            };
            return Some(morph);
        }
        value.as_float().map(|v| v.clamp(0.0, 1.0))
    }

    fn parse_formant_params(
        args: &[Value],
        default_morph: f64,
        default_mod_depth: f64,
    ) -> (f64, f64) {
        if let Value::Object(obj) = &args[0] {
            let morph = obj
                .get("vowel")
                .or_else(|| obj.get("morph"))
                .or_else(|| obj.get("formant"))
                .and_then(Self::parse_formant_morph_value)
                .unwrap_or(default_morph)
                .clamp(0.0, 1.0);
            let mod_depth = obj
                .get("mod_depth")
                .or_else(|| obj.get("depth"))
                .and_then(Value::as_float)
                .unwrap_or(default_mod_depth);
            return (morph, mod_depth);
        }

        let provided = Self::provided_arg_count(args);
        let morph = Self::parse_formant_morph_value(&args[0]).unwrap_or(default_morph);
        let mod_depth = if provided >= 2 {
            args[1].as_float().unwrap_or(default_mod_depth)
        } else {
            default_mod_depth
        };
        (morph.clamp(0.0, 1.0), mod_depth)
    }

    fn parse_vibrato_params(args: &[Value]) -> (f64, f64, f64) {
        let default_rate = 5.0;
        let default_depth = 0.003;
        let default_mix = 1.0;

        if let Value::Object(obj) = &args[0] {
            let rate = obj
                .get("rate")
                .or_else(|| obj.get("speed"))
                .or_else(|| obj.get("freq"))
                .and_then(Value::as_float)
                .unwrap_or(default_rate)
                .clamp(0.05, 12.0);
            let depth = if let Some(v) = obj
                .get("depth")
                .or_else(|| obj.get("detune"))
                .or_else(|| obj.get("mod"))
                .and_then(Value::as_float)
            {
                v
            } else {
                obj.get("depth_ms")
                    .and_then(Value::as_float)
                    .map(|ms| ms * 0.001)
                    .unwrap_or(default_depth)
            }
            .clamp(0.0, 0.012);
            let mix = obj
                .get("mix")
                .or_else(|| obj.get("wet"))
                .and_then(Value::as_float)
                .unwrap_or(default_mix)
                .clamp(0.0, 1.0);
            return (rate, depth, mix);
        }

        let provided = Self::provided_arg_count(args);
        let rate = args[0].as_float().unwrap_or(default_rate).clamp(0.05, 12.0);
        let depth = if provided >= 2 {
            args[1].as_float().unwrap_or(default_depth).clamp(0.0, 0.012)
        } else {
            default_depth
        };
        let mix = if provided >= 3 {
            args[2].as_float().unwrap_or(default_mix).clamp(0.0, 1.0)
        } else {
            default_mix
        };
        (rate, depth, mix)
    }

    fn parse_exciter_params(args: &[Value]) -> (f64, f64, f64, f64) {
        let default_amount = 0.5;
        let default_cutoff = 4500.0;
        let default_mix = 1.0;
        let default_color = 0.5;

        if let Value::Object(obj) = &args[0] {
            let amount = obj
                .get("amount")
                .or_else(|| obj.get("drive"))
                .or_else(|| obj.get("harmonics"))
                .and_then(Value::as_float)
                .unwrap_or(default_amount)
                .clamp(0.0, 1.0);
            let cutoff = obj
                .get("freq")
                .or_else(|| obj.get("cutoff"))
                .or_else(|| obj.get("tone"))
                .and_then(Value::as_float)
                .unwrap_or(default_cutoff)
                .clamp(500.0, 12000.0);
            let mix = obj
                .get("mix")
                .or_else(|| obj.get("wet"))
                .and_then(Value::as_float)
                .unwrap_or(default_mix)
                .clamp(0.0, 1.0);
            let color = obj
                .get("color")
                .or_else(|| obj.get("character"))
                .or_else(|| obj.get("bias"))
                .and_then(Value::as_float)
                .unwrap_or(default_color)
                .clamp(0.0, 1.0);
            return (amount, cutoff, mix, color);
        }

        let provided = Self::provided_arg_count(args);
        let amount = args[0].as_float().unwrap_or(default_amount).clamp(0.0, 1.0);
        let cutoff = if provided >= 2 {
            args[1].as_float().unwrap_or(default_cutoff).clamp(500.0, 12000.0)
        } else {
            default_cutoff
        };
        let mix = if provided >= 3 {
            args[2].as_float().unwrap_or(default_mix).clamp(0.0, 1.0)
        } else {
            default_mix
        };
        let color = if provided >= 4 {
            args[3].as_float().unwrap_or(default_color).clamp(0.0, 1.0)
        } else {
            default_color
        };
        (amount, cutoff, mix, color)
    }

    fn parse_deess_params(args: &[Value]) -> (f64, f64, f64, f64, f64, f64) {
        let default_cutoff = 6500.0;
        let default_threshold = -26.0;
        let default_ratio = 4.0;
        let default_attack = 0.002;
        let default_release = 0.08;
        let default_mix = 1.0;

        if let Value::Object(obj) = &args[0] {
            let cutoff = obj
                .get("cutoff")
                .or_else(|| obj.get("freq"))
                .or_else(|| obj.get("tone"))
                .and_then(Value::as_float)
                .unwrap_or(default_cutoff)
                .clamp(2000.0, 12000.0);
            let threshold = obj
                .get("threshold")
                .or_else(|| obj.get("thresh"))
                .or_else(|| obj.get("sensitivity"))
                .and_then(Value::as_float)
                .unwrap_or(default_threshold)
                .clamp(-60.0, -3.0);
            let ratio = obj
                .get("ratio")
                .and_then(Value::as_float)
                .unwrap_or(default_ratio)
                .clamp(1.0, 20.0);
            let attack = obj
                .get("attack")
                .and_then(Value::as_float)
                .unwrap_or(default_attack)
                .clamp(0.0005, 0.05);
            let release = obj
                .get("release")
                .and_then(Value::as_float)
                .unwrap_or(default_release)
                .clamp(0.005, 0.4);
            let mix = obj
                .get("mix")
                .or_else(|| obj.get("wet"))
                .and_then(Value::as_float)
                .unwrap_or(default_mix)
                .clamp(0.0, 1.0);
            return (cutoff, threshold, ratio, attack, release, mix);
        }

        let provided = Self::provided_arg_count(args);
        let cutoff = args[0].as_float().unwrap_or(default_cutoff).clamp(2000.0, 12000.0);
        let threshold = if provided >= 2 {
            args[1].as_float().unwrap_or(default_threshold).clamp(-60.0, -3.0)
        } else {
            default_threshold
        };
        let ratio = if provided >= 3 {
            args[2].as_float().unwrap_or(default_ratio).clamp(1.0, 20.0)
        } else {
            default_ratio
        };
        let attack = if provided >= 4 {
            args[3].as_float().unwrap_or(default_attack).clamp(0.0005, 0.05)
        } else {
            default_attack
        };
        let release = if provided >= 5 {
            args[4].as_float().unwrap_or(default_release).clamp(0.005, 0.4)
        } else {
            default_release
        };
        let mix = if provided >= 6 {
            args[5].as_float().unwrap_or(default_mix).clamp(0.0, 1.0)
        } else {
            default_mix
        };
        (cutoff, threshold, ratio, attack, release, mix)
    }

    fn parse_transient_params(args: &[Value]) -> (f64, f64, f64) {
        let default_attack = 0.5;
        let default_sustain = 0.0;
        let default_mix = 1.0;

        if let Value::Object(obj) = &args[0] {
            let attack = obj
                .get("attack")
                .or_else(|| obj.get("punch"))
                .and_then(Value::as_float)
                .unwrap_or(default_attack)
                .clamp(-1.0, 2.0);
            let sustain = obj
                .get("sustain")
                .or_else(|| obj.get("body"))
                .and_then(Value::as_float)
                .unwrap_or(default_sustain)
                .clamp(-1.0, 2.0);
            let mix = obj
                .get("mix")
                .or_else(|| obj.get("wet"))
                .and_then(Value::as_float)
                .unwrap_or(default_mix)
                .clamp(0.0, 1.0);
            return (attack, sustain, mix);
        }

        let provided = Self::provided_arg_count(args);
        let attack = args[0].as_float().unwrap_or(default_attack).clamp(-1.0, 2.0);
        let sustain = if provided >= 2 {
            args[1].as_float().unwrap_or(default_sustain).clamp(-1.0, 2.0)
        } else {
            default_sustain
        };
        let mix = if provided >= 3 {
            args[2].as_float().unwrap_or(default_mix).clamp(0.0, 1.0)
        } else {
            default_mix
        };
        (attack, sustain, mix)
    }

    fn parse_wavefold_params(args: &[Value]) -> (f64, f64, f64, usize) {
        let default_amount = 2.0;
        let default_symmetry = 0.0;
        let default_mix = 1.0;
        let default_oversample = 1usize;

        if let Value::Object(obj) = &args[0] {
            let amount = obj
                .get("amount")
                .or_else(|| obj.get("fold"))
                .or_else(|| obj.get("drive"))
                .and_then(Value::as_float)
                .unwrap_or(default_amount)
                .clamp(0.0, 10.0);
            let symmetry = obj
                .get("symmetry")
                .or_else(|| obj.get("bias"))
                .or_else(|| obj.get("asymmetry"))
                .and_then(Value::as_float)
                .unwrap_or(default_symmetry)
                .clamp(-1.0, 1.0);
            let mix = obj
                .get("mix")
                .or_else(|| obj.get("wet"))
                .and_then(Value::as_float)
                .unwrap_or(default_mix)
                .clamp(0.0, 1.0);
            let oversample = obj
                .get("oversample")
                .or_else(|| obj.get("os"))
                .or_else(|| obj.get("quality"))
                .and_then(Value::as_float)
                .map(|v| (v.round() as i32).clamp(1, 8) as usize)
                .unwrap_or(default_oversample);
            return (amount, symmetry, mix, oversample);
        }

        let provided = Self::provided_arg_count(args);
        let amount = args[0].as_float().unwrap_or(default_amount).clamp(0.0, 10.0);
        let symmetry = if provided >= 2 {
            args[1].as_float().unwrap_or(default_symmetry).clamp(-1.0, 1.0)
        } else {
            default_symmetry
        };
        let mix = if provided >= 3 {
            args[2].as_float().unwrap_or(default_mix).clamp(0.0, 1.0)
        } else {
            default_mix
        };
        let oversample = if provided >= 4 {
            args[3]
                .as_float()
                .map(|v| (v.round() as i32).clamp(1, 8) as usize)
                .unwrap_or(default_oversample)
        } else {
            default_oversample
        };
        (amount, symmetry, mix, oversample)
    }

    fn parse_drive_params(args: &[Value]) -> (f64, f64) {
        let default_amount = 0.5;
        let default_mix = 1.0;

        if let Value::Object(obj) = &args[0] {
            let amount = obj
                .get("amount")
                .or_else(|| obj.get("drive"))
                .or_else(|| obj.get("gain"))
                .and_then(Value::as_float)
                .unwrap_or(default_amount)
                .clamp(0.0, 10.0);
            let mix = obj
                .get("mix")
                .or_else(|| obj.get("wet"))
                .and_then(Value::as_float)
                .unwrap_or(default_mix)
                .clamp(0.0, 1.0);
            return (amount, mix);
        }

        let provided = Self::provided_arg_count(args);
        let amount = args[0].as_float().unwrap_or(default_amount).clamp(0.0, 10.0);
        let mix = if provided >= 2 {
            args[1].as_float().unwrap_or(default_mix).clamp(0.0, 1.0)
        } else {
            default_mix
        };
        (amount, mix)
    }

    /// Attach owned timeline envelopes to the numeric argument slots a native
    /// explicitly supports. Scalar calls retain their original processor type;
    /// cloned voice/track/master chains retain every automated parameter.
    fn with_timeline_envelopes(
        &self,
        processor: Box<dyn crate::audio::graph::Processor>,
        args: &[Value],
        parameters: &[(&str, &[&str])],
    ) -> Box<dyn crate::audio::graph::Processor> {
        let mut processor = crate::audio::modulation::TimelineParamProcessor::new(processor);
        for (index, (name, aliases)) in parameters.iter().enumerate() {
            let (value, scale) = if let Some(Value::Object(obj)) = args.first() {
                let entry = aliases.iter().find_map(|key| obj.get(*key).map(|value| (value, *key)));
                (entry.map(|(value, _)| value),
                    if entry.is_some_and(|(_, key)| key == "depth_ms") { 0.001 } else { 1.0 })
            } else {
                (args.get(index), 1.0)
            };
            if let Some(value @ Value::Signal(sid)) = value {
                if self.extract_envelope_points(value).is_some() {
                    if let Some(envelope) = self.audio.as_ref()
                        .and_then(|audio| audio.graph.get_node(crate::audio::NodeId(sid.0)))
                        .and_then(|node| node.processor.clone_processor()) {
                        processor = processor.with_envelope(name, envelope, scale);
                    }
                }
            }
        }
        processor.into_processor()
    }

    fn parse_saturate_mode(value: &Value) -> crate::stdlib::SaturateMode {
        use crate::stdlib::SaturateMode;

        if let Some(mode_str) = value.as_string() {
            return match mode_str {
                "tube" => SaturateMode::Tube,
                "hard" => SaturateMode::Hard,
                _ => SaturateMode::Tape,
            };
        }

        match value.as_float().unwrap_or(0.0) as i32 {
            1 => SaturateMode::Tube,
            2 => SaturateMode::Hard,
            _ => SaturateMode::Tape,
        }
    }

    fn parse_saturate_params(args: &[Value]) -> (f64, crate::stdlib::SaturateMode, f64) {
        use crate::stdlib::SaturateMode;

        let default_amount = 0.5;
        let default_mode = SaturateMode::Tape;
        let default_mix = 1.0;

        if let Value::Object(obj) = &args[0] {
            let amount = obj
                .get("amount")
                .or_else(|| obj.get("drive"))
                .or_else(|| obj.get("saturation"))
                .and_then(Value::as_float)
                .unwrap_or(default_amount)
                .clamp(0.0, 1.0);
            let mode = obj
                .get("mode")
                .map(Self::parse_saturate_mode)
                .unwrap_or(default_mode);
            let mix = obj
                .get("mix")
                .or_else(|| obj.get("wet"))
                .and_then(Value::as_float)
                .unwrap_or(default_mix)
                .clamp(0.0, 1.0);
            return (amount, mode, mix);
        }

        let provided = Self::provided_arg_count(args);
        let amount = args[0].as_float().unwrap_or(default_amount).clamp(0.0, 1.0);
        let mode = if provided >= 2 {
            Self::parse_saturate_mode(&args[1])
        } else {
            default_mode
        };
        let mix = if provided >= 3 {
            args[2].as_float().unwrap_or(default_mix).clamp(0.0, 1.0)
        } else {
            default_mix
        };
        (amount, mode, mix)
    }

    fn parse_limiter_params(args: &[Value]) -> (f64, f64) {
        let default_ceiling = -0.3;
        let default_release = 0.05;

        if let Value::Object(obj) = &args[0] {
            let ceiling = obj
                .get("ceiling")
                .or_else(|| obj.get("threshold"))
                .and_then(Value::as_float)
                .unwrap_or(default_ceiling);
            let release = obj
                .get("release")
                .and_then(Value::as_float)
                .unwrap_or(default_release);
            return (ceiling, release);
        }

        let provided = Self::provided_arg_count(args);
        let ceiling = args[0].as_float().unwrap_or(default_ceiling);
        let release = if provided >= 2 {
            args[1].as_float().unwrap_or(default_release)
        } else {
            default_release
        };
        (ceiling, release)
    }

    fn parse_eq_params(args: &[Value]) -> (f64, f64, f64, f64) {
        let default_low_freq = 100.0;
        let default_low_gain = 0.0;
        let default_high_freq = 8000.0;
        let default_high_gain = 0.0;

        let provided = Self::provided_arg_count(args);

        if provided == 1 {
            if let Some((gain, freq)) = Self::parse_freq_qualified(&args[0]) {
                if freq < 1000.0 {
                    return (freq, gain, default_high_freq, default_high_gain);
                }
                return (default_low_freq, default_low_gain, freq, gain);
            }
        }

        if provided == 2 {
            if let Some((high_gain, high_freq)) = Self::parse_freq_qualified(&args[1]) {
                let low_cut = args[0].as_float().unwrap_or(30.0);
                return (low_cut, -24.0, high_freq, high_gain);
            }
            return (
                args[0].as_float().unwrap_or(default_low_freq),
                args[1].as_float().unwrap_or(default_low_gain),
                default_high_freq,
                default_high_gain,
            );
        }

        if provided == 3 {
            return (
                args[0].as_float().unwrap_or(default_low_freq),
                args[1].as_float().unwrap_or(default_low_gain),
                args[2].as_float().unwrap_or(default_high_freq),
                default_high_gain,
            );
        }

        (
            args[0].as_float().unwrap_or(default_low_freq),
            args[1].as_float().unwrap_or(default_low_gain),
            args[2].as_float().unwrap_or(default_high_freq),
            args[3].as_float().unwrap_or(default_high_gain),
        )
    }

    fn parse_tilt_params(args: &[Value]) -> (f64, f64, f64) {
        let default_amount = 0.0;
        let default_pivot = 1200.0;
        let default_mix = 1.0;

        if let Value::Object(obj) = &args[0] {
            let amount = obj
                .get("amount")
                .or_else(|| obj.get("tilt"))
                .or_else(|| obj.get("db"))
                .or_else(|| obj.get("gain"))
                .and_then(Value::as_float)
                .unwrap_or(default_amount)
                .clamp(-24.0, 24.0);
            let pivot = obj
                .get("pivot")
                .or_else(|| obj.get("freq"))
                .or_else(|| obj.get("cutoff"))
                .and_then(Value::as_float)
                .unwrap_or(default_pivot)
                .clamp(60.0, 12000.0);
            let mix = obj
                .get("mix")
                .or_else(|| obj.get("wet"))
                .and_then(Value::as_float)
                .unwrap_or(default_mix)
                .clamp(0.0, 1.0);
            return (amount, pivot, mix);
        }

        let provided = Self::provided_arg_count(args);
        let amount = args[0].as_float().unwrap_or(default_amount).clamp(-24.0, 24.0);
        let pivot = if provided >= 2 {
            args[1].as_float().unwrap_or(default_pivot).clamp(60.0, 12000.0)
        } else {
            default_pivot
        };
        let mix = if provided >= 3 {
            args[2].as_float().unwrap_or(default_mix).clamp(0.0, 1.0)
        } else {
            default_mix
        };

        (amount, pivot, mix)
    }

    fn db_to_linear(db: f64) -> f64 {
        10.0_f64.powf(db / 20.0)
    }

    fn add_track_route(&mut self, bus_name: &str, track_name: &str, level: f32) {
        let routes = self.bus_track_routes.entry(bus_name.to_string()).or_default();
        if !routes.iter().any(|(name, _)| name == track_name) {
            routes.push((track_name.to_string(), level));
        }
    }

    /// The signal a duck reads for `trigger`. A pad of a kit becomes a tap
    /// node that the kits of the matching tracks feed once they play. Every
    /// other value stays as it is.
    fn pad_tap_signal(&mut self, trigger: Value) -> Value {
        let Value::PadTrigger(pad) = &trigger else { return trigger };
        let Some(audio) = self.audio.as_mut() else { return trigger };
        // Room for the largest block the engine runs, with a margin for a
        // caller that runs larger blocks than its configuration says.
        let sidechain = crate::audio::kit::PadSidechain::new(audio.config.block_size.max(4096));
        let node = audio.graph.add_node(Box::new(crate::audio::kit::PadTap::new(sidechain.clone())));
        self.pad_taps.push(PadTapRoute { trigger: (**pad).clone(), sidechain, node });
        Value::Signal(SignalId(node.0))
    }

    /// Send the pads of `kit` that ducks listen to into their taps. Returns
    /// the tap nodes, which the kit's node must feed. A track's own pad
    /// trigger needs the pad, a bus's pad trigger skips a kit without it.
    fn tap_kit_pads(
        &self,
        kit: &mut crate::audio::kit::KitNode,
        track_name: &str,
    ) -> Result<Vec<crate::audio::NodeId>, RuntimeError> {
        use super::value::PadSource;
        let mut taps = Vec::new();
        for route in &self.pad_taps {
            let matches = match &route.trigger.source {
                PadSource::Track(name) => name == track_name,
                PadSource::Bus(bus) => self
                    .bus_track_routes
                    .get(bus)
                    .is_some_and(|tracks| tracks.iter().any(|(name, _)| name == track_name)),
            };
            if !matches {
                continue;
            }
            if kit.tap(route.trigger.pitch, route.sidechain.clone()) {
                taps.push(route.node);
            } else if matches!(route.trigger.source, PadSource::Track(_)) {
                return Err(RuntimeError::new(format!(
                    "A duck listens to the pad on {} of track `{track_name}`, but its kit has no pad there.",
                    crate::drums::pitch_name(route.trigger.pitch)
                )));
            }
        }
        Ok(taps)
    }

    fn add_track_send(&mut self, bus_name: &str, track_name: &str, level: f32) {
        let sends = self.bus_track_sends.entry(bus_name.to_string()).or_default();
        if !sends.iter().any(|(name, _)| name == track_name) {
            sends.push((track_name.to_string(), level));
        }
    }

    /// The (bus name, level) pairs of `routes` that belong to `track_name`.
    fn routes_of_track(
        routes: &HashMap<String, Vec<(String, f32)>>,
        track_name: &str,
    ) -> Vec<(String, f32)> {
        routes
            .iter()
            .flat_map(|(bus_name, tracks)| {
                tracks
                    .iter()
                    .filter(|(name, _)| name == track_name)
                    .map(|(_, level)| (bus_name.clone(), *level))
            })
            .collect()
    }

    fn route_bus_input_value(&mut self, bus_name: &str, input: Value) -> Result<(), RuntimeError> {
        match input {
            Value::Array(values) => {
                for value in values.iter().cloned() {
                    self.route_bus_input_value(bus_name, value)?;
                }
                Ok(())
            }
            Value::Track(track) => {
                if let Some(name) = track.name.as_deref() {
                    self.add_track_route(bus_name, name, 1.0);
                    Ok(())
                } else {
                    Err(RuntimeError::new(format!(
                        "cannot route unnamed track to bus {}",
                        bus_name
                    )))
                }
            }
            Value::Signal(sig_id) => {
                let audio = self.audio.as_mut()
                    .ok_or_else(|| RuntimeError::new("no audio engine"))?;
                use crate::audio::NodeId;
                if audio.graph.send_to_bus(NodeId(sig_id.0), bus_name) {
                    Ok(())
                } else {
                    Err(RuntimeError::new(format!("bus not found: {}", bus_name)))
                }
            }
            Value::Bus(source) => {
                let audio = self
                    .audio
                    .as_mut()
                    .ok_or_else(|| RuntimeError::new("no audio engine"))?;
                if audio.graph.route_bus_to_bus(&source.name, bus_name, true) {
                    Ok(())
                } else {
                    Err(RuntimeError::new(format!(
                        "cannot route bus {} to bus {}",
                        source.name, bus_name
                    )))
                }
            }
            Value::String(name) => {
                self.add_track_route(bus_name, &name, 1.0);
                Ok(())
            }
            other => Err(RuntimeError::new(format!(
                "bus inputs must be track/signal/array, got {}",
                other.type_name()
            ))),
        }
    }

    fn master_gain_for_track(&self, track_name: Option<&str>) -> f32 {
        let Some(track_name) = track_name else {
            return 1.0;
        };
        let Some(audio) = &self.audio else { return 1.0 };
        let levels = audio.graph.master_levels();
        if levels.is_empty() {
            return 1.0;
        }

        // A track that is an input of a bus reaches the master only through
        // that bus, and the engine applies each bus's level at the bus output.
        // The track's own gain must stay at unity, or a track shared by a dry
        // bus and a reverb bus would carry every bus's level into both. A send
        // does not count: a track with only sends reaches the master directly.
        let routed_to_bus = self
            .bus_track_routes
            .values()
            .any(|routes| routes.iter().any(|(name, _)| name == track_name));
        if routed_to_bus {
            return 1.0;
        }

        levels
            .get(track_name)
            .map_or(1.0, |db| Self::db_to_linear(*db) as f32)
    }

    /// Register audio-related native functions (oscillators, filters, etc.)
    fn register_audio_natives(&mut self) {
        use crate::audio::modulation::{Lfo, LfoShape, ModulatedProcessor};
        use crate::stdlib::{
            Bpf, CombFilter, FilterMode, Glottal, Hpf, Lpf, Noise, PinkNoise, Pluck, Saw, Sine,
            Square, Svf, Triangle,
        };

        // Oscillators - create graph nodes, return Signal
        self.define_native("saw", 1, |vm, args| {
            let freq = args[0].as_float().unwrap_or(440.0);
            let processor = Box::new(Saw::new(freq));

            let audio = vm.audio.as_mut()
                .ok_or_else(|| RuntimeError::new("no audio engine"))?;
            let node_id = audio.graph.add_node(Self::follow_note_pitch(processor, &args[0]));

            Ok(Value::Signal(SignalId(node_id.0)))
        });

        self.define_native("sine", 1, |vm, args| {
            let freq = args[0].as_float().unwrap_or(440.0);
            let processor = Box::new(Sine::new(freq));

            let audio = vm.audio.as_mut()
                .ok_or_else(|| RuntimeError::new("no audio engine"))?;
            let node_id = audio.graph.add_node(Self::follow_note_pitch(processor, &args[0]));

            Ok(Value::Signal(SignalId(node_id.0)))
        });

        self.define_native("square", 1, |vm, args| {
            let freq = args[0].as_float().unwrap_or(440.0);
            let processor = Box::new(Square::new(freq));

            let audio = vm.audio.as_mut()
                .ok_or_else(|| RuntimeError::new("no audio engine"))?;
            let node_id = audio.graph.add_node(Self::follow_note_pitch(processor, &args[0]));

            Ok(Value::Signal(SignalId(node_id.0)))
        });

        self.define_native("triangle", 1, |vm, args| {
            let freq = args[0].as_float().unwrap_or(440.0);
            let processor = Box::new(Triangle::new(freq));

            let audio = vm.audio.as_mut()
                .ok_or_else(|| RuntimeError::new("no audio engine"))?;
            let node_id = audio.graph.add_node(Self::follow_note_pitch(processor, &args[0]));

            Ok(Value::Signal(SignalId(node_id.0)))
        });

        self.define_native_variadic("glottal", 1, 3, |vm, args| {
            let (freq, breath, tenseness) = Self::parse_glottal_params(args);
            let processor = Box::new(Glottal::new(freq, breath, tenseness));

            let audio = vm.audio.as_mut()
                .ok_or_else(|| RuntimeError::new("no audio engine"))?;
            let node_id = audio.graph.add_node(Self::follow_note_pitch(processor, &args[0]));

            Ok(Value::Signal(SignalId(node_id.0)))
        });

        self.define_native_variadic("pluck", 1, 4, |vm, args| {
            let (freq, decay, damping, excite) = Self::parse_pluck_params(args);
            let processor = Box::new(Pluck::new(freq, decay, damping, excite));

            let audio = vm.audio.as_mut()
                .ok_or_else(|| RuntimeError::new("no audio engine"))?;
            let node_id = audio.graph.add_node(Self::follow_note_pitch(processor, &args[0]));

            Ok(Value::Signal(SignalId(node_id.0)))
        });

        // Wavetable-morph oscillator.
        //   wavetable(freq)            — morph fixed at 0 (pure sine frame)
        //   wavetable(freq, morph)     — morph in [0,1]: sine→triangle→saw→square
        //
        // Scans a band-limited frame bank; `morph` picks the timbre between the
        // four classic waveforms. For an animated sweep, drive `morph` with an
        // LFO/envelope via `wavetable_mod`.
        self.define_native_variadic("wavetable", 1, 2, |vm, args| {
            use crate::stdlib::WavetableMorph;
            let freq = args[0].as_float().unwrap_or(440.0);
            let morph = args[1].as_float().unwrap_or(0.0);
            let processor = Box::new(WavetableMorph::new(freq, morph));

            let audio = vm.audio.as_mut()
                .ok_or_else(|| RuntimeError::new("no audio engine"))?;
            let node_id = audio.graph.add_node(Self::follow_note_pitch(processor, &args[0]));

            Ok(Value::Signal(SignalId(node_id.0)))
        });

        // Morph-modulated wavetable oscillator:
        //   wavetable_mod(freq, mod_signal, depth)        — base morph 0.5
        //   wavetable_mod(freq, mod_signal, depth, base)  — explicit base
        //
        // The morph position becomes `base + mod_signal * depth`, so an LFO,
        // envelope, or ramp sweeps the timbre across the note's life — the
        // signature wavetable-synth move. The modulator is embedded inside the
        // oscillator (like `fm`), so the oscillator stays the head of its chain
        // and per-note pitch tracking is preserved.
        self.define_native_variadic("wavetable_mod", 3, 4, |vm, args| {
            use crate::stdlib::WavetableMorph;
            let freq = args[0].as_float().unwrap_or(440.0);
            let mod_signal = &args[1];
            let depth = args[2].as_float().unwrap_or(0.5);
            let base = args.get(3).and_then(|v| v.as_float()).unwrap_or(0.5);

            let audio = vm.audio.as_mut()
                .ok_or_else(|| RuntimeError::new("no audio engine"))?;

            // Embed the modulator: copy it with every stage that feeds it,
            // hand it to the oscillator as its morph source, and leave the
            // original node orphaned (its output is never routed). Mirrors
            // `fm()`.
            let mod_proc = match mod_signal {
                Value::Signal(mod_id) => audio.graph.clone_source(crate::audio::NodeId(mod_id.0)),
                _ => return Err(RuntimeError::new(
                    "wavetable_mod() requires a signal modulator: wavetable_mod(freq, mod_signal, depth[, base])",
                )),
            };

            let osc = WavetableMorph::new(freq, base)
                .with_morph_depth(depth)
                .with_morph_source(mod_proc);
            let node_id = audio.graph.add_node(Self::follow_note_pitch(Box::new(osc), &args[0]));

            Ok(Value::Signal(SignalId(node_id.0)))
        });

        // Envelope-tracking wavetable morph:
        //   morph_env(freq, env_depth)        — base morph 0.0
        //   morph_env(freq, env_depth, base)  — explicit base
        //
        // The morph position follows the note's amp envelope to `base + env *
        // env_depth` every 16 samples, so the timbre sweeps through the frame bank as
        // the note attacks and releases — the per-note timbral gesture, the
        // wavetable analogue of `lpf_env`. No signal wiring needed: the synth
        // voice pushes the envelope level via `set_param("env_mod")`.
        self.define_native_variadic("morph_env", 2, 3, |vm, args| {
            use crate::stdlib::WavetableMorph;
            let freq = args[0].as_float().unwrap_or(440.0);
            let env_depth = args[1].as_float().unwrap_or(1.0);
            let base = args.get(2).and_then(|v| v.as_float()).unwrap_or(0.0);
            let processor = Box::new(
                WavetableMorph::new(freq, base).with_env_depth(env_depth),
            );

            let audio = vm.audio.as_mut()
                .ok_or_else(|| RuntimeError::new("no audio engine"))?;
            let node_id = audio.graph.add_node(Self::follow_note_pitch(processor, &args[0]));

            Ok(Value::Signal(SignalId(node_id.0)))
        });

        // Velocity-tracking wavetable morph:
        //   morph_vel(freq, vel_depth)        — base morph 0.0
        //   morph_vel(freq, vel_depth, base)  — explicit base
        //
        // A note-on at velocity `v` sets the morph position to `base + v *
        // vel_depth`, so harder notes land elsewhere in the frame bank — the
        // wavetable analogue of `lpf_vel`.
        self.define_native_variadic("morph_vel", 2, 3, |vm, args| {
            use crate::stdlib::WavetableMorph;
            let freq = args[0].as_float().unwrap_or(440.0);
            let vel_depth = args[1].as_float().unwrap_or(1.0);
            let base = args.get(2).and_then(|v| v.as_float()).unwrap_or(0.0);
            let processor = Box::new(
                WavetableMorph::new(freq, base).with_vel_depth(vel_depth),
            );

            let audio = vm.audio.as_mut()
                .ok_or_else(|| RuntimeError::new("no audio engine"))?;
            let node_id = audio.graph.add_node(Self::follow_note_pitch(processor, &args[0]));

            Ok(Value::Signal(SignalId(node_id.0)))
        });

        // Custom wavetable from a WAV file:
        //   wavetable_file(path, freq)          — morph fixed at 0 (first frame)
        //   wavetable_file(path, freq, morph)   — morph in [0,1] across the frames
        //
        // Serum-style: the WAV is read as N consecutive single-cycle frames of
        // `WAVETABLE_FRAME_SIZE` (2048) samples each (mono-summed if stereo; a
        // trailing partial frame is truncated). The morph position sweeps through
        // the file's own frames instead of the built-in sine→…→square bank. The
        // extracted frames are cached per path so building many voices — each of
        // which clones the oscillator — never re-reads or re-splits the WAV.
        //
        // Env/velocity-driven morph over a *custom* bank (a `wavetable_file_env`)
        // is a straightforward future delta: build with `.with_env_depth()` /
        // `.with_vel_depth()` exactly as `morph_env` / `morph_vel` do. Deferred
        // to keep this sprint's surface to a single native.
        self.define_native_variadic("wavetable_file", 2, 3, |vm, args| {
            use crate::audio::sample::load_wavetable_frames_cached;
            use crate::stdlib::WavetableMorph;
            use std::path::Path;

            let path_str = args[0].as_string().ok_or_else(|| {
                RuntimeError::new("wavetable_file() requires a string path: wavetable_file(\"table.wav\", freq[, morph])")
            })?;
            let freq = args[1].as_float().unwrap_or(440.0);
            let morph = args.get(2).and_then(|v| v.as_float()).unwrap_or(0.0);

            let path = Path::new(path_str);
            let resolved = if path.is_absolute() {
                path.to_path_buf()
            } else if let Some(base) = &vm.base_path {
                base.join(path)
            } else {
                path.to_path_buf()
            };

            let frames = load_wavetable_frames_cached(&resolved).map_err(|e| {
                RuntimeError::new(format!(
                    "failed to load wavetable WAV: {} (path: {})",
                    e,
                    resolved.display()
                ))
            })?;
            let processor = Box::new(WavetableMorph::from_frames((*frames).clone(), freq, morph));

            let audio = vm.audio.as_mut().ok_or_else(|| RuntimeError::new("no audio engine"))?;
            let node_id = audio.graph.add_node(Self::follow_note_pitch(processor, &args[1]));

            Ok(Value::Signal(SignalId(node_id.0)))
        });

        // FM synthesis: fm(carrier, modulator, depth_hz)
        //
        // Connects `modulator` to `carrier`'s FM input.  The carrier's
        // oscillator uses `freq = base_freq + modulator_sample * depth_hz`.
        //
        // `depth_hz` defaults to 1000.0 — at typical oscillator amplitudes
        // (~0.17) this gives ~170 Hz peak frequency deviation, enough for
        // clearly audible sidebands.  Use larger values (e.g. 5000) for
        // bright DX7-style FM timbres.
        //
        // A modulator built from `@pitch` follows the played note at the same
        // ratio, so `sine(@pitch * 2)` stays an octave above every note. A
        // modulator at a fixed frequency stays fixed. The carrier must be a
        // bare oscillator and the modulator a single oscillator. Anything else
        // is an error.
        //
        // Usage:
        //   synth S = fm(sine(@pitch), sine(@pitch * 2), 300)  — 1:2 ratio on every key
        //   synth S = fm(sine(@pitch), sine(880hz))            — fixed modulator
        //   synth S = fm(sine(@pitch), sine(880hz), 5000)      — aggressive FM
        self.define_native_variadic("fm", 2, 3, |vm, args| {
            let carrier = &args[0];
            let modulator = &args[1];
            let depth_hz = args.get(2)
                .and_then(|v| v.as_float())
                .unwrap_or(1000.0);

            let (Value::Signal(carrier_id), Value::Signal(mod_id)) = (carrier, modulator) else {
                return Err(RuntimeError::new(
                    "fm() needs two oscillators: fm(carrier, modulator, depth_hz).",
                ));
            };
            let audio = vm.audio.as_mut()
                .ok_or_else(|| RuntimeError::new("no audio engine"))?;
            let carrier_node = crate::audio::NodeId(carrier_id.0);
            let mod_node = crate::audio::NodeId(mod_id.0);

            // The carrier must be a bare oscillator that reads an embedded
            // modulator. A carrier with a chain in front of it, or a source
            // like noise(), would ignore the modulator.
            let carrier_kind = match audio.graph.get_node(carrier_node) {
                Some(node) if node.processor.supports_fm() && node.inputs.is_empty() => None,
                Some(node) => Some(node.processor.debug_name()),
                None => Some("a missing node"),
            };
            if let Some(kind) = carrier_kind {
                return Err(RuntimeError::new(format!(
                    "fm() needs an oscillator as its carrier, such as sine(@pitch). \
                     It got {kind}. Put filters and effects after fm()."
                )));
            }

            // Embed a copy of the modulator, with every stage that feeds it,
            // inside the carrier instead of connecting them with a graph edge.
            // The voice chain then holds only the carrier, and the carrier
            // drives its modulator in each `process` call. The modulator node
            // stays in the graph unconnected.
            let Some(mod_proc) = audio.graph.clone_source(mod_node) else {
                return Err(RuntimeError::new(
                    "fm() cannot copy its modulator into each voice. Use an oscillator such as sine(@pitch * 2).",
                ));
            };
            if let Some(node) = audio.graph.get_node_mut(carrier_node) {
                node.processor.set_mod_source(mod_proc);
                node.processor.set_param("fm_depth", depth_hz as f32);
            }

            Ok(Value::Signal(SignalId(carrier_id.0)))
        });

        self.define_native_variadic("noise", 0, 1, |vm, args| {
            let processor: Box<dyn crate::audio::Processor> = if Self::parse_noise_pink(args) {
                Box::new(PinkNoise::new())
            } else {
                Box::new(Noise::new())
            };

            let audio = vm.audio.as_mut()
                .ok_or_else(|| RuntimeError::new("no audio engine"))?;
            let node_id = audio.graph.add_node(processor);

            Ok(Value::Signal(SignalId(node_id.0)))
        });

        // Ramp - one-shot scripted parameter automation
        // Usage:
        //   ramp(from, to, over)                       — linear (default)
        //   ramp(from, to, over, "exp_out")            — eased
        //   ramp(from, to, over, ease: "ease_in_out")  — named form
        //
        // `over` accepts a Duration (4bars, 2beats, 1.5s) or a plain float
        // interpreted as seconds. Outputs `from` at t=0, lerps to `to` over
        // the duration (under the chosen curve), then holds at `to`. Feed
        // into `_mod` filters for filter sweeps:
        //   lpf_mod(0hz, ramp(400hz, 1800hz, 4bars, "exp_out"), 1.0, q)
        //
        // Curves: "linear", "ease_in"/"ease_out"/"ease_in_out" (quadratic),
        // "exp_in"/"exp_out"/"exp_in_out" (Penner exponential). Unknown
        // names fall back to linear.
        self.define_native_variadic("ramp", 3, 4, |vm, args| {
            use crate::audio::modulation::{EaseCurve, Ramp, RampDuration};
            use crate::vm::value::DurationRepr;
            let from = args[0].as_float().unwrap_or(0.0);
            let to = args[1].as_float().unwrap_or(1.0);
            let over = match &args[2] {
                Value::Duration(d) => match d {
                    DurationRepr::Seconds(s) => RampDuration::Seconds(*s),
                    DurationRepr::Milliseconds(ms) => RampDuration::Seconds(ms / 1000.0),
                    DurationRepr::Beats(b) => RampDuration::Beats(*b),
                    DurationRepr::Bars(b) => RampDuration::Bars(*b),
                    DurationRepr::Samples(n) => RampDuration::Seconds(*n as f64 / vm.envelope_timing_context().2),
                },
                other => RampDuration::Seconds(vm.time_seconds(other, "The duration of ramp()")?),
            };
            let ease = match args.get(3) {
                Some(Value::String(s)) => EaseCurve::from_str(s),
                Some(Value::Object(obj)) => obj
                    .get("ease")
                    .and_then(|v| match v {
                        Value::String(s) => Some(EaseCurve::from_str(s)),
                        _ => None,
                    })
                    .unwrap_or_default(),
                _ => EaseCurve::default(),
            };
            let processor = Box::new(Ramp::with_ease(from, to, over, ease));

            let audio = vm.audio.as_mut()
                .ok_or_else(|| RuntimeError::new("no audio engine"))?;
            let node_id = audio.graph.add_node(processor);

            Ok(Value::Signal(SignalId(node_id.0)))
        });

        // LFO - Low Frequency Oscillator for modulation
        // Usage: lfo(rate: 2, shape: "sine") or lfo(2) or lfo(rate: 2)
        self.define_native_variadic("lfo", 1, 2, |vm, args| {
            let args = &vm.time_args(args, "lfo", &[TimeArg::rate("rate", 0, &[])])?[..];
            let rate = args[0].as_float().unwrap_or(1.0);
            let shape = match &args[1] {
                Value::String(s) => LfoShape::from_str(s),
                _ => LfoShape::Sine,
            };
            let processor = Box::new(Lfo::new(rate, shape));

            let audio = vm.audio.as_mut()
                .ok_or_else(|| RuntimeError::new("no audio engine"))?;
            let node_id = audio.graph.add_node(processor);

            Ok(Value::Signal(SignalId(node_id.0)))
        });

        // Modulators on an effect value: `lpf(800hz ~ lfo(1/4) * 2oct)`.
        // See `super::modulators`.
        self.define_native("mod_value", 4, super::modulators::value);
        self.define_native_variadic("mod_lfo", 1, 4, super::modulators::lfo);
        self.define_native_variadic("mod_random", 1, 3, super::modulators::random);
        self.define_native_variadic("mod_steps", 2, 2, super::modulators::steps);
        self.define_native_variadic("mod_follow", 1, 3, super::modulators::follow);

        // A second oscillator, a sub and noise for a sound:
        // blend(wave, semitones:, cents:, mix:, sub:, noise:). See
        // `crate::stdlib::blend`. It tunes to the note, so it belongs in a
        // synth's per-note part.
        self.define_native_variadic("blend", 1, 6, |vm, args| {
            use crate::stdlib::blend::{Blend, BlendSettings, BlendWave};
            let wave = match &args[0] {
                Value::String(name) => BlendWave::from_name(name).ok_or_else(|| {
                    RuntimeError::new(format!(
                        "blend() has no wave \"{name}\". Use \"sine\", \"triangle\", \"saw\" or \"square\"."
                    ))
                })?,
                other => {
                    return Err(RuntimeError::new(format!(
                        "blend() takes its wave as a string such as \"saw\", not a {}.",
                        other.type_name()
                    )))
                }
            };
            let number = |index: usize, name: &str, low: f64, high: f64| -> Result<f64, RuntimeError> {
                match &args[index] {
                    Value::None => Ok(0.0),
                    value => value
                        .as_float()
                        .map(|v| v.clamp(low, high))
                        .ok_or_else(|| RuntimeError::new(format!("blend() takes {name} as a number, not a {}.", value.type_name()))),
                }
            };
            let settings = BlendSettings {
                wave,
                semitones: number(1, "semitones", -48.0, 48.0)?,
                cents: number(2, "cents", -100.0, 100.0)?,
                mix: match &args[3] {
                    Value::None => 0.5,
                    _ => number(3, "mix", 0.0, 1.0)?,
                },
                sub: number(4, "sub", 0.0, 1.0)?,
                noise: number(5, "noise", 0.0, 1.0)?,
            };
            let audio = vm.audio.as_mut()
                .ok_or_else(|| RuntimeError::new("no audio engine"))?;
            let node_id = audio.graph.add_node(Box::new(Blend::new(settings)));
            vm.per_note_nodes.insert(node_id.0, "the note's pitch");
            Ok(Value::Signal(SignalId(node_id.0)))
        });

        // A sound's LFO: modulate(rate, shape, pitch:, cutoff:, level:, retrigger:).
        // `rate` is in Hz (`5hz`, `5`) or a note length the LFO takes for one
        // cycle (`1/8`, `1beats`, `2bars`). `pitch` swings the pitch by that
        // many semitones each way, `cutoff` the cutoff of the sound's filters by
        // that many octaves, and `level` dips the level by up to that fraction.
        // In a synth's per-note part every note runs its own LFO, from the
        // start of its cycle unless `retrigger: false`, which runs it with the
        // song. See `crate::audio::sound_lfo`.
        self.define_native_variadic("modulate", 1, 6, |vm, args| {
            use crate::audio::sound_lfo::{Modulate, SoundLfo};
            let rate = Self::lfo_rate(&args[0])?;
            let shape = match &args[1] {
                Value::String(s) => Self::lfo_shape(s)?,
                Value::None => LfoShape::Sine,
                other => {
                    return Err(RuntimeError::new(format!(
                        "modulate() takes its shape as a string such as \"sine\", \"triangle\", \"square\" or \"saw\", not a {}.",
                        other.type_name()
                    )))
                }
            };
            let amount = |index: usize, name: &str, low: f64, high: f64| -> Result<f64, RuntimeError> {
                match &args[index] {
                    Value::None => Ok(0.0),
                    Value::Frequency(_) => Err(RuntimeError::new(format!(
                        "modulate() moves the {name} in {}, not in Hz. Write {name}: 1 for one {} each way.",
                        if name == "cutoff" { "octaves" } else { "semitones" },
                        if name == "cutoff" { "octave" } else { "semitone" },
                    ))),
                    value => value
                        .as_float()
                        .map(|v| v.clamp(low, high))
                        .ok_or_else(|| RuntimeError::new(format!("modulate() takes the {name} as a number, not a {}.", value.type_name()))),
                }
            };
            let lfo = SoundLfo {
                rate,
                shape,
                pitch: amount(2, "pitch", -24.0, 24.0)?,
                cutoff: amount(3, "cutoff", -8.0, 8.0)?,
                level: amount(4, "level", 0.0, 1.0)?,
                retrigger: match &args[5] {
                    Value::None => true,
                    Value::Bool(b) => *b,
                    other => other.as_float().map(|v| v != 0.0).unwrap_or(true),
                },
            };
            let audio = vm.audio.as_mut()
                .ok_or_else(|| RuntimeError::new("no audio engine"))?;
            let node_id = audio.graph.add_node(Box::new(Modulate::new(lfo)));
            // A pitch or a cutoff moves a note, so it belongs in the per-note
            // part of a synth.
            if lfo.moves_a_note() {
                vm.per_note_nodes.insert(node_id.0, "an LFO on the pitch or the cutoff");
            }

            Ok(Value::Signal(SignalId(node_id.0)))
        });

        // How a sound plays its notes:
        // voices(mode, glide:, legato_glide:, unison:, detune:, spread:).
        // `mode` is "poly", "mono" or "legato". `glide` is a time (`80ms`, or
        // seconds as a number). `unison` is 1 to 8 copies of each note,
        // `detune` cents to the outermost copies, `spread` 0 to 1 across the
        // stereo field. The voice pool reads the stage, so it belongs in a
        // synth's per-note part. See `crate::audio::voicing`.
        self.define_native_variadic("voices", 0, 7, |vm, args| {
            use crate::audio::voicing::{VoiceMode, Voices, Voicing, MAX_DRIFT_CENTS, MAX_UNISON};
            use crate::vm::value::DurationRepr;
            let arg = |index: usize| args.get(index).unwrap_or(&Value::None);
            let mode = match arg(0) {
                Value::None => VoiceMode::Poly,
                Value::String(name) => VoiceMode::from_name(name).ok_or_else(|| {
                    RuntimeError::new(format!(
                        "voices() has no mode \"{name}\". Use \"poly\", \"mono\" or \"legato\"."
                    ))
                })?,
                other => {
                    return Err(RuntimeError::new(format!(
                        "voices() takes its mode as a string such as \"mono\", not a {}.",
                        other.type_name()
                    )))
                }
            };
            let glide = match arg(1) {
                Value::None => 0.0,
                Value::Duration(DurationRepr::Milliseconds(ms)) => ms / 1000.0,
                Value::Duration(DurationRepr::Seconds(s)) => *s,
                Value::Time { seconds } => *seconds,
                other => other.as_float().ok_or_else(|| {
                    RuntimeError::new(format!(
                        "voices() takes the glide as a time such as 80ms, not a {}.",
                        other.type_name()
                    ))
                })?,
            };
            let number = |index: usize, name: &str, low: f64, high: f64, default: f64| -> Result<f64, RuntimeError> {
                match arg(index) {
                    Value::None => Ok(default),
                    value => value
                        .as_float()
                        .map(|v| v.clamp(low, high))
                        .ok_or_else(|| RuntimeError::new(format!("voices() takes the {name} as a number, not a {}.", value.type_name()))),
                }
            };
            let voicing = Voicing {
                mode,
                glide: glide.clamp(0.0, 10.0),
                legato_glide: match arg(2) {
                    Value::None => false,
                    Value::Bool(b) => *b,
                    other => other.as_float().map(|v| v != 0.0).unwrap_or(false),
                },
                unison: number(3, "unison", 1.0, MAX_UNISON as f64, 1.0)?.round() as usize,
                detune: number(4, "detune", 0.0, 100.0, 0.0)?,
                spread: number(5, "spread", 0.0, 1.0, 0.0)?,
                drift: number(6, "drift", 0.0, MAX_DRIFT_CENTS, 0.0)?,
            };
            let audio = vm.audio.as_mut()
                .ok_or_else(|| RuntimeError::new("no audio engine"))?;
            let node_id = audio.graph.add_node(Box::new(Voices::new(voicing)));
            vm.per_note_nodes.insert(node_id.0, "the way its notes share voices");
            Ok(Value::Signal(SignalId(node_id.0)))
        });

        // Envelope generators
        //
        // `adsr(attack, decay, sustain, release)` is a synth's amplitude
        // envelope. Times are in seconds (or durations) and sustain is a level
        // from 0 to 1. As a stage in a synth chain, `saw(@pitch) -> adsr(...)`,
        // it makes a graph node that passes audio through and marks the place
        // where the per-note part of the chain ends. `setup_synth_voices`
        // reads the envelope from that node and applies it to every voice.
        // The binding form `amp_env = adsr(...)` is read from the program at
        // compile time instead (see `extract_synth_metadata`).
        self.define_native("adsr", 4, |vm, args| {
            let envelope = (
                vm.time_seconds(&args[0], "The attack of adsr()")?,
                vm.time_seconds(&args[1], "The decay of adsr()")?,
                Self::envelope_level(&args[2])? as f32,
                vm.time_seconds(&args[3], "The release of adsr()")?,
            );
            vm.amp_envelope_stage(envelope)
        });

        // `ar(attack, release)` — an envelope that rises over `attack`, holds
        // full level while the note is held, and falls over `release`.
        self.define_native("ar", 2, |vm, args| {
            let envelope = (
                vm.time_seconds(&args[0], "The attack of ar()")?,
                0.0,
                1.0,
                vm.time_seconds(&args[1], "The release of ar()")?,
            );
            vm.amp_envelope_stage(envelope)
        });

        // Filters - these create filter nodes but need to be connected to inputs
        self.define_native_variadic("lpf", 1, 5, |vm, args| {
            if let Some(slope) = Self::filter_slope(args, "lpf")? {
                return Self::build_steep_filter(vm, args, crate::stdlib::SteepKind::LowPass, slope);
            }
            let res = args[1].as_float().unwrap_or(0.5);
            let keytrack = args[2].as_float().unwrap_or(0.0);
            let root_note = Self::filter_root_note(&args[3]);
            // Per-note velocity modulation: if the cutoff expression referenced
            // `@velocity` (e.g. `lpf(500 + @velocity*4000)`), args[0] arrives as a
            // NoteParam `base + vel*velocity`. Wire the velocity coefficient into
            // the filter's existing per-note vel_depth plumbing so each note-on
            // recomputes the cutoff — the same path `lpf_vel` uses. See sprint 580.
            let processor: Box<Lpf> = match args[0].as_affine() {
                Some((base, vel)) if vel != 0.0 => Box::new(
                    Lpf::new(base, res)
                        .with_vel_depth(vel)
                        .with_key_tracking(keytrack, root_note),
                ),
                _ => {
                    let freq = args[0].as_float().unwrap_or(1000.0);
                    Box::new(Lpf::new(freq, res).with_key_tracking(keytrack, root_note))
                }
            };

            let processor = vm.with_timeline_envelopes(processor, args, &[
                ("cutoff", &["cutoff", "freq", "frequency"]),
                ("resonance", &["resonance", "res", "q"]),
            ]);
            let audio = vm.audio.as_mut()
                .ok_or_else(|| RuntimeError::new("no audio engine"))?;
            let node_id = audio.graph.add_node(processor);

            Ok(Value::Signal(SignalId(node_id.0)))
        });

        // Amplitude scaler for the signal chain: amp(x).
        //
        // `x` may be a plain number (constant gain) or a per-note affine value
        // referencing @velocity. `amp(@velocity)` scales each note by its own
        // velocity; `amp(0.2 + @velocity*0.8)` floors the gain at 0.2. The
        // velocity coefficient is wired into a VelGain node whose gain is
        // recomputed at note-on via the voice's set_param("velocity"). This is
        // the general-mechanism replacement for a dedicated `gain_vel` native.
        self.define_native("amp", 1, |vm, args| {
            let (base, vel) = args[0].as_affine().unwrap_or((1.0, 0.0));
            let processor = Box::new(crate::audio::VelGain::new(base as f32, vel as f32));

            let audio = vm.audio.as_mut()
                .ok_or_else(|| RuntimeError::new("no audio engine"))?;
            let node_id = audio.graph.add_node(processor);

            Ok(Value::Signal(SignalId(node_id.0)))
        });

        // Velocity-tracking lowpass: lpf_vel(base_freq, vel_depth, res).
        // The per-note velocity (0..1) opens the cutoff to
        // `base_freq + velocity * vel_depth` Hz at note-on, so harder notes are
        // brighter — the synth-voice analogue of a velocity→filter mod route.
        self.define_native_variadic("lpf_vel", 1, 5, |vm, args| {
            let base_freq = args[0].as_float().unwrap_or(1000.0);
            let vel_depth = args[1].as_float().unwrap_or(2000.0);
            let res = args[2].as_float().unwrap_or(0.5);
            let keytrack = args[3].as_float().unwrap_or(0.0);
            let root_note = Self::filter_root_note(&args[4]);
            let processor = Box::new(Lpf::new(base_freq, res).with_vel_depth(vel_depth)
                .with_key_tracking(keytrack, root_note));

            let audio = vm.audio.as_mut()
                .ok_or_else(|| RuntimeError::new("no audio engine"))?;
            let node_id = audio.graph.add_node(processor);

            Ok(Value::Signal(SignalId(node_id.0)))
        });

        // Envelope-tracking lowpass: lpf_env(base_freq, env_depth, res). The
        // cutoff follows the note's amp envelope to `base_freq + env * env_depth`
        // Hz every 16 samples, so the filter opens on attack and closes on release —
        // the "plucky / breathing" lead sweep.
        self.define_native_variadic("lpf_env", 1, 5, |vm, args| {
            let base_freq = args[0].as_float().unwrap_or(1000.0);
            let env_depth = args[1].as_float().unwrap_or(3000.0);
            let res = args[2].as_float().unwrap_or(0.5);
            let keytrack = args[3].as_float().unwrap_or(0.0);
            let root_note = Self::filter_root_note(&args[4]);
            let processor = Box::new(Lpf::new(base_freq, res).with_env_depth(env_depth)
                .with_key_tracking(keytrack, root_note));

            let audio = vm.audio.as_mut()
                .ok_or_else(|| RuntimeError::new("no audio engine"))?;
            let node_id = audio.graph.add_node(processor);

            Ok(Value::Signal(SignalId(node_id.0)))
        });

        // Modulated lowpass filter: lpf_mod(base_freq, mod_signal, mod_depth, res)
        // The mod_signal (e.g., LFO output) modulates the cutoff frequency
        self.define_native_variadic("lpf_mod", 3, 4, |vm, args| {
            let base_freq = args[0].as_float().unwrap_or(1000.0);
            let mod_signal = &args[1];
            let mod_depth = args[2].as_float().unwrap_or(1000.0);
            let res = args[3].as_float().unwrap_or(0.5);

            let processor = Box::new(Lpf::new(base_freq, res).with_mod_depth(mod_depth));

            let audio = vm.audio.as_mut()
                .ok_or_else(|| RuntimeError::new("no audio engine"))?;
            let node_id = audio.graph.add_node(processor);

            // Connect modulation signal to filter's second input
            if let Value::Signal(mod_id) = mod_signal {
                audio.graph.connect(
                    crate::audio::NodeId(mod_id.0),
                    node_id,
                );
            }

            Ok(Value::Signal(SignalId(node_id.0)))
        });

        // Generic graph-modulated effect builders. Each wraps the inner
        // processor in a `GraphParamModulator` that intercepts a named
        // parameter via `set_param`, driven by a control signal.
        // hpf_mod(base_freq, mod_signal, mod_depth[, res])
        self.define_native_variadic("hpf_mod", 3, 4, |vm, args| {
            use crate::audio::modulation::GraphParamModulator;
            let base_freq = args[0].as_float().unwrap_or(1000.0);
            let mod_signal = &args[1];
            let mod_depth = args[2].as_float().unwrap_or(1000.0);
            let res = args[3].as_float().unwrap_or(0.5);

            let inner = Box::new(crate::stdlib::Hpf::new(base_freq, res));
            let processor = Box::new(GraphParamModulator::new(inner, "freq", base_freq, mod_depth));

            let audio = vm.audio.as_mut()
                .ok_or_else(|| RuntimeError::new("no audio engine"))?;
            let node_id = audio.graph.add_node(processor);
            if let Value::Signal(mod_id) = mod_signal {
                audio.graph.connect(crate::audio::NodeId(mod_id.0), node_id);
            }
            Ok(Value::Signal(SignalId(node_id.0)))
        });

        // bpf_mod(base_freq, mod_signal, mod_depth[, q])
        self.define_native_variadic("bpf_mod", 3, 4, |vm, args| {
            use crate::audio::modulation::GraphParamModulator;
            let base_freq = args[0].as_float().unwrap_or(1000.0);
            let mod_signal = &args[1];
            let mod_depth = args[2].as_float().unwrap_or(1000.0);
            let q = args[3].as_float().unwrap_or(1.0);

            let inner = Box::new(crate::stdlib::Bpf::new(base_freq, q));
            let processor = Box::new(GraphParamModulator::new(inner, "freq", base_freq, mod_depth));

            let audio = vm.audio.as_mut()
                .ok_or_else(|| RuntimeError::new("no audio engine"))?;
            let node_id = audio.graph.add_node(processor);
            if let Value::Signal(mod_id) = mod_signal {
                audio.graph.connect(crate::audio::NodeId(mod_id.0), node_id);
            }
            Ok(Value::Signal(SignalId(node_id.0)))
        });

        // drive_mod(base_amount, mod_signal, mod_depth) — sweep drive over time.
        self.define_native("drive_mod", 3, |vm, args| {
            use crate::audio::modulation::GraphParamModulator;
            use crate::stdlib::Drive;
            let base = args[0].as_float().unwrap_or(1.0);
            let mod_signal = &args[1];
            let mod_depth = args[2].as_float().unwrap_or(1.0);

            let inner = Box::new(Drive::new(base));
            let processor = Box::new(GraphParamModulator::new(inner, "amount", base, mod_depth));

            let audio = vm.audio.as_mut()
                .ok_or_else(|| RuntimeError::new("no audio engine"))?;
            let node_id = audio.graph.add_node(processor);
            if let Value::Signal(mod_id) = mod_signal {
                audio.graph.connect(crate::audio::NodeId(mod_id.0), node_id);
            }
            Ok(Value::Signal(SignalId(node_id.0)))
        });

        // reverb_mod(size, mod_signal, mod_depth, damping, mix) — sweep the
        // wet `mix` (most musical reverb automation).
        self.define_native("reverb_mod", 5, |vm, args| {
            use crate::audio::modulation::GraphParamModulator;
            use crate::stdlib::Reverb;
            let size = args[0].as_float().unwrap_or(0.5);
            let mod_signal = &args[1];
            let mod_depth = args[2].as_float().unwrap_or(0.5);
            let damping = args[3].as_float().unwrap_or(0.3);
            let mix = args[4].as_float().unwrap_or(0.3);

            let inner = Box::new(Reverb::new(size, damping, mix));
            let processor = Box::new(GraphParamModulator::new(inner, "mix", mix, mod_depth));

            let audio = vm.audio.as_mut()
                .ok_or_else(|| RuntimeError::new("no audio engine"))?;
            let node_id = audio.graph.add_node(processor);
            if let Value::Signal(mod_id) = mod_signal {
                audio.graph.connect(crate::audio::NodeId(mod_id.0), node_id);
            }
            vm.summed_effect_nodes.insert(node_id.0);
            Ok(Value::Signal(SignalId(node_id.0)))
        });

        // delay_mod(time, mod_signal, mod_depth, feedback, mix) — sweep mix.
        self.define_native("delay_mod", 5, |vm, args| {
            use crate::audio::modulation::GraphParamModulator;
            use crate::stdlib::Delay;
            let args = &vm.time_args(args, "delay_mod", &[TimeArg::new("time", 0, &[])])?[..];
            let time = args[0].as_float().unwrap_or(0.3);
            let mod_signal = &args[1];
            let mod_depth = args[2].as_float().unwrap_or(0.5);
            let feedback = args[3].as_float().unwrap_or(0.4);
            let mix = args[4].as_float().unwrap_or(0.5);

            let inner = Box::new(Delay::new(time, feedback, mix));
            let processor = Box::new(GraphParamModulator::new(inner, "mix", mix, mod_depth));

            let audio = vm.audio.as_mut()
                .ok_or_else(|| RuntimeError::new("no audio engine"))?;
            let node_id = audio.graph.add_node(processor);
            if let Value::Signal(mod_id) = mod_signal {
                audio.graph.connect(crate::audio::NodeId(mod_id.0), node_id);
            }
            vm.summed_effect_nodes.insert(node_id.0);
            Ok(Value::Signal(SignalId(node_id.0)))
        });

        self.define_native_variadic("hpf", 1, 5, |vm, args| {
            if let Some(slope) = Self::filter_slope(args, "hpf")? {
                return Self::build_steep_filter(vm, args, crate::stdlib::SteepKind::HighPass, slope);
            }
            let res = args[1].as_float().unwrap_or(0.5);
            let keytrack = args[2].as_float().unwrap_or(0.0);
            let root_note = Self::filter_root_note(&args[3]);

            // Check if frequency is a modulated parameter
            let processor: Box<dyn crate::audio::Processor> = match &args[0] {
                Value::ModulatedParam { base, source, depth } => {
                    let filter = Box::new(Hpf::new(*base, res).with_key_tracking(keytrack, root_note));
                    Box::new(ModulatedProcessor::new(filter)
                        .with_mod("freq", *base, source, *depth))
                }
                _ => {
                    let freq = args[0].as_float().unwrap_or(1000.0);
                    Box::new(Hpf::new(freq, res).with_key_tracking(keytrack, root_note))
                }
            };

            let audio = vm.audio.as_mut()
                .ok_or_else(|| RuntimeError::new("no audio engine"))?;
            let node_id = audio.graph.add_node(processor);

            Ok(Value::Signal(SignalId(node_id.0)))
        });

        self.define_native_variadic("bpf", 1, 4, |vm, args| {
            let q = args[1].as_float().unwrap_or(1.0);
            let keytrack = args[2].as_float().unwrap_or(0.0);
            let root_note = Self::filter_root_note(&args[3]);

            // Check if frequency is a modulated parameter
            let processor: Box<dyn crate::audio::Processor> = match &args[0] {
                Value::ModulatedParam { base, source, depth } => {
                    let filter = Box::new(Bpf::new(*base, q).with_key_tracking(keytrack, root_note));
                    Box::new(ModulatedProcessor::new(filter)
                        .with_mod("freq", *base, source, *depth))
                }
                _ => {
                    let freq = args[0].as_float().unwrap_or(1000.0);
                    Box::new(Bpf::new(freq, q).with_key_tracking(keytrack, root_note))
                }
            };

            let audio = vm.audio.as_mut()
                .ok_or_else(|| RuntimeError::new("no audio engine"))?;
            let node_id = audio.graph.add_node(processor);

            Ok(Value::Signal(SignalId(node_id.0)))
        });

        // State-variable filter: svf(cutoff_hz, resonance)
        // resonance in [0.0, 1.0]: 0.0 = heavily damped (Q≈0.5), 1.0 = self-oscillating.
        // Defaults to lowpass mode.
        self.define_native_variadic("svf", 1, 2, |vm, args| {
            let freq = args[0].as_float().unwrap_or(1000.0);
            let res  = args[1].as_float().unwrap_or(0.5).clamp(0.0, 1.0);
            let processor = Box::new(Svf::new(freq, res, FilterMode::Lowpass));

            let audio = vm.audio.as_mut()
                .ok_or_else(|| RuntimeError::new("no audio engine"))?;
            let node_id = audio.graph.add_node(processor);

            Ok(Value::Signal(SignalId(node_id.0)))
        });

        self.define_native_variadic("comb", 1, 4, |vm, args| {
            let args = &vm.time_args(args, "comb", &[TimeArg::new("time", 0, &["time", "delay"])])?[..];
            let (time, feedback, damping, mix) = Self::parse_comb_params(args);
            let processor = Box::new(CombFilter::new(time, feedback, damping, mix));

            let audio = vm.audio.as_mut()
                .ok_or_else(|| RuntimeError::new("no audio engine"))?;
            let node_id = audio.graph.add_node(processor);

            Ok(Value::Signal(SignalId(node_id.0)))
        });

        // Effects
        // delay(time, feedback, mix). A plain number is seconds. A time in
        // beats or bars, such as `0.75beats`, follows the tempo at the
        // playhead. Other durations are read at the declaration's tempo.
        self.define_native_variadic("delay", 1, 3, |vm, args| {
            use crate::stdlib::Delay;
            let feedback = args[1].as_float().unwrap_or(0.4);
            let mix = args[2].as_float().unwrap_or(0.5);
            let (tempo, time_sig, sample_rate) = vm.envelope_timing_context();
            let delay = match &args[0] {
                Value::Duration(DurationRepr::Beats(beats)) => Delay::in_beats(*beats, tempo, feedback, mix),
                Value::Duration(DurationRepr::Bars(bars)) => {
                    let beats_per_bar = time_sig.0 as f64 * 4.0 / time_sig.1.max(1) as f64;
                    Delay::in_beats(bars * beats_per_bar, tempo, feedback, mix)
                }
                duration @ Value::Duration(_) => {
                    let seconds = duration.duration_to_seconds(tempo, time_sig, sample_rate).unwrap_or(0.3);
                    Delay::new(seconds, feedback, mix)
                }
                // A curve on the time is applied below. Nothing else moves it.
                value @ (Value::Signal(_) | Value::Modulated(_) | Value::ModulatedParam { .. } | Value::NoteParam { .. }) => {
                    vm.refuse_moving_value(value, "The time of delay()", true)?;
                    Delay::new(0.3, feedback, mix)
                }
                value => Delay::new(vm.time_seconds(value, "The time of delay()")?, feedback, mix),
            };
            let processor = Box::new(delay);
            let processor = vm.with_timeline_envelopes(processor, args, &[
                ("time", &["time", "delay"]),
                ("feedback", &["feedback", "fb"]),
                ("mix", &["mix", "wet"]),
            ]);

            let audio = vm.audio.as_mut()
                .ok_or_else(|| RuntimeError::new("no audio engine"))?;
            let node_id = audio.graph.add_node(processor);

            vm.summed_effect_nodes.insert(node_id.0);
            Ok(Value::Signal(SignalId(node_id.0)))
        });

        self.define_native_variadic("reverb", 1, 5, |vm, args| {
            use crate::stdlib::Reverb;
            let args = &vm.time_args(args, "reverb", &[
                TimeArg::new("predelay", 4, &["predelay", "pre_delay", "pre", "predelay_ms", "pre_ms"]),
            ])?[..];
            let (size, damping, mix, diffusion, predelay) = Self::parse_reverb_params(args);
            let mut reverb = Reverb::new(size, damping, mix).with_diffusion(diffusion);
            if let Some(predelay_sec) = predelay {
                reverb = reverb.with_predelay(predelay_sec);
            }
            let processor = Box::new(reverb);

            let audio = vm.audio.as_mut()
                .ok_or_else(|| RuntimeError::new("no audio engine"))?;
            let node_id = audio.graph.add_node(processor);

            vm.summed_effect_nodes.insert(node_id.0);
            Ok(Value::Signal(SignalId(node_id.0)))
        });

        // compress(threshold, ratio, attack, release, makeup) with the
        // optional named parameters knee, detector, window, detector_hpf, mix
        // and auto_makeup. See `build_compressor`.
        self.define_native_variadic("compress", 1, 11, Self::build_compressor);

        // Alias: compressor = compress (for convenience/clarity in user code)
        self.define_native_variadic("compressor", 1, 11, Self::build_compressor);

        self.define_native_variadic("gate", 1, 5, |vm, args| {
            use crate::stdlib::Gate;
            let args = &vm.time_args(args, "gate", &[
                TimeArg::new("attack", 1, &["attack"]),
                TimeArg::new("release", 2, &["release"]),
            ])?[..];
            let (threshold, attack, release, range, mix) = Self::parse_gate_params(args);
            let processor = Box::new(Gate::new(threshold, attack, release, range, mix));

            let audio = vm.audio.as_mut()
                .ok_or_else(|| RuntimeError::new("no audio engine"))?;
            let node_id = audio.graph.add_node(processor);

            Ok(Value::Signal(SignalId(node_id.0)))
        });

        self.define_native_variadic("drive", 1, 2, |vm, args| {
            use crate::stdlib::Drive;
            let (amount, mix) = Self::parse_drive_params(args);
            let processor = Box::new(Drive::new(amount).with_mix(mix));
            let processor = vm.with_timeline_envelopes(processor, args, &[
                ("amount", &["amount", "drive", "gain"]),
                ("mix", &["mix", "wet"]),
            ]);

            let audio = vm.audio.as_mut()
                .ok_or_else(|| RuntimeError::new("no audio engine"))?;
            let node_id = audio.graph.add_node(processor);

            Ok(Value::Signal(SignalId(node_id.0)))
        });

        self.define_native_variadic("chorus", 1, 3, |vm, args| {
            use crate::stdlib::Chorus;
            // The depth is in milliseconds.
            let args = &vm.time_args(args, "chorus", &[
                TimeArg::rate("rate", 0, &[]),
                TimeArg::in_ms("depth", 1),
            ])?[..];
            let rate = args[0].as_float().unwrap_or(1.0);
            let depth = args[1].as_float().unwrap_or(5.0);
            let mix = args[2].as_float().unwrap_or(0.5);
            let processor = Box::new(Chorus::new(rate, depth, mix));

            let audio = vm.audio.as_mut()
                .ok_or_else(|| RuntimeError::new("no audio engine"))?;
            let node_id = audio.graph.add_node(processor);

            Ok(Value::Signal(SignalId(node_id.0)))
        });

        self.define_native_variadic("tremolo", 1, 4, |vm, args| {
            use crate::stdlib::Tremolo;
            let args = &vm.time_args(args, "tremolo", &[
                TimeArg::rate("rate", 0, &["rate", "speed", "freq"]).with_curve(),
            ])?[..];
            let (rate, depth, mix, shape) = Self::parse_tremolo_params(args);
            let processor = Box::new(Tremolo::new(rate, depth, mix).with_shape(shape));
            let processor = vm.with_timeline_envelopes(processor, args, &[
                ("rate", &["rate", "speed", "freq"]),
                ("depth", &["depth", "amount"]),
                ("mix", &["mix", "wet"]),
            ]);

            let audio = vm.audio.as_mut()
                .ok_or_else(|| RuntimeError::new("no audio engine"))?;
            let node_id = audio.graph.add_node(processor);

            Ok(Value::Signal(SignalId(node_id.0)))
        });

        self.define_native_variadic("vibrato", 1, 3, |vm, args| {
            use crate::stdlib::Vibrato;
            let args = &vm.time_args(args, "vibrato", &[
                TimeArg::rate("rate", 0, &["rate", "speed", "freq"]).with_curve(),
                TimeArg::new("depth", 1, &["depth", "detune", "mod", "depth_ms"]).with_curve(),
            ])?[..];
            let (rate, depth, mix) = Self::parse_vibrato_params(args);
            let processor = vm.with_timeline_envelopes(Box::new(Vibrato::new(rate, depth, mix)), args, &[
                ("rate", &["rate", "speed", "freq"]),
                ("depth", &["depth", "detune", "mod", "depth_ms"]),
                ("mix", &["mix", "wet"]),
            ]);

            let audio = vm.audio.as_mut()
                .ok_or_else(|| RuntimeError::new("no audio engine"))?;
            let node_id = audio.graph.add_node(processor);

            Ok(Value::Signal(SignalId(node_id.0)))
        });

        // All doubler parameters have musical defaults, so an imported rack's
        // shorthand `doubler()` is valid in both synth and track-effect chains.
        self.define_native_variadic("doubler", 0, 4, |vm, args| {
            use crate::stdlib::Doubler;
            let args = &vm.time_args(args, "doubler", &[
                TimeArg::new("time", 0, &["time", "delay"]),
                TimeArg::new("depth", 1, &["depth", "detune", "mod"]),
                TimeArg::rate("rate", 2, &["rate", "speed"]),
            ])?[..];
            let (time, depth, rate, mix) = Self::parse_doubler_params(args);
            let processor = Box::new(Doubler::new(time, depth, rate, mix));

            let audio = vm.audio.as_mut()
                .ok_or_else(|| RuntimeError::new("no audio engine"))?;
            let node_id = audio.graph.add_node(processor);

            Ok(Value::Signal(SignalId(node_id.0)))
        });

        self.define_native_variadic("bitcrush", 1, 3, |vm, args| {
            use crate::stdlib::Bitcrush;
            let bits = args[0].as_float().unwrap_or(8.0);
            let rate_reduction = args[1].as_float().unwrap_or(4.0);
            let mix = args[2].as_float().unwrap_or(1.0);
            let processor = Bitcrush::new(bits, rate_reduction).with_mix(mix);

            let audio = vm.audio.as_mut()
                .ok_or_else(|| RuntimeError::new("no audio engine"))?;
            let node_id = audio.graph.add_node(Box::new(processor));

            Ok(Value::Signal(SignalId(node_id.0)))
        });

        self.define_native_variadic("saturate", 1, 3, |vm, args| {
            use crate::stdlib::Saturate;
            let (amount, mode, mix) = Self::parse_saturate_params(args);
            let processor = Box::new(Saturate::new(amount).with_mode(mode).with_mix(mix));

            let audio = vm.audio.as_mut()
                .ok_or_else(|| RuntimeError::new("no audio engine"))?;
            let node_id = audio.graph.add_node(processor);

            Ok(Value::Signal(SignalId(node_id.0)))
        });

        self.define_native_variadic("exciter", 1, 4, |vm, args| {
            use crate::stdlib::Exciter;
            let (amount, cutoff, mix, color) = Self::parse_exciter_params(args);
            let processor = Box::new(Exciter::new(amount, cutoff, mix).with_color(color));

            let audio = vm.audio.as_mut()
                .ok_or_else(|| RuntimeError::new("no audio engine"))?;
            let node_id = audio.graph.add_node(processor);

            Ok(Value::Signal(SignalId(node_id.0)))
        });

        self.define_native_variadic("deess", 1, 6, |vm, args| {
            use crate::stdlib::DeEsser;
            let args = &vm.time_args(args, "deess", &[
                TimeArg::new("attack", 3, &["attack"]),
                TimeArg::new("release", 4, &["release"]),
            ])?[..];
            let (cutoff, threshold, ratio, attack, release, mix) = Self::parse_deess_params(args);
            let processor = Box::new(DeEsser::new(cutoff, threshold, ratio, attack, release, mix));

            let audio = vm.audio.as_mut()
                .ok_or_else(|| RuntimeError::new("no audio engine"))?;
            let node_id = audio.graph.add_node(processor);

            Ok(Value::Signal(SignalId(node_id.0)))
        });

        self.define_native_variadic("transient", 1, 3, |vm, args| {
            use crate::stdlib::Transient;
            let (attack, sustain, mix) = Self::parse_transient_params(args);
            let processor = Box::new(Transient::new(attack, sustain, mix));

            let audio = vm.audio.as_mut()
                .ok_or_else(|| RuntimeError::new("no audio engine"))?;
            let node_id = audio.graph.add_node(processor);

            Ok(Value::Signal(SignalId(node_id.0)))
        });

        self.define_native_variadic("eq", 1, 4, |vm, args| {
            use crate::stdlib::Eq;
            let (low_shelf_freq, low_shelf_gain, high_shelf_freq, high_shelf_gain) =
                Self::parse_eq_params(args);
            let processor = Box::new(Eq::new()
                .low_shelf(low_shelf_freq, low_shelf_gain)
                .high_shelf(high_shelf_freq, high_shelf_gain));

            let audio = vm.audio.as_mut()
                .ok_or_else(|| RuntimeError::new("no audio engine"))?;
            let node_id = audio.graph.add_node(processor);

            Ok(Value::Signal(SignalId(node_id.0)))
        });

        self.define_native_variadic("eq_peak", 2, 3, |vm, args| {
            use crate::stdlib::Eq;
            let freq = args[0].as_float().unwrap_or(1000.0);
            let gain_db = args[1].as_float().unwrap_or(0.0);
            let q = args[2].as_float().unwrap_or(1.0);
            let processor = Box::new(Eq::new().add_band(freq, gain_db, q));

            let audio = vm.audio.as_mut()
                .ok_or_else(|| RuntimeError::new("no audio engine"))?;
            let node_id = audio.graph.add_node(processor);

            Ok(Value::Signal(SignalId(node_id.0)))
        });

        self.define_native_variadic("tilt", 1, 3, |vm, args| {
            use crate::stdlib::TiltEq;
            let (amount, pivot, mix) = Self::parse_tilt_params(args);
            let processor = Box::new(TiltEq::new(amount, pivot, mix));

            let audio = vm.audio.as_mut()
                .ok_or_else(|| RuntimeError::new("no audio engine"))?;
            let node_id = audio.graph.add_node(processor);

            Ok(Value::Signal(SignalId(node_id.0)))
        });

        self.define_native_variadic("limit", 1, 2, |vm, args| {
            use crate::stdlib::Limiter;
            let args = &vm.time_args(args, "limit", &[
                TimeArg::new("release", 1, &["release"]),
            ])?[..];
            let (ceiling, release) = Self::parse_limiter_params(args);
            let processor = Box::new(Limiter::new(ceiling, release));

            let audio = vm.audio.as_mut()
                .ok_or_else(|| RuntimeError::new("no audio engine"))?;
            let node_id = audio.graph.add_node(processor);

            Ok(Value::Signal(SignalId(node_id.0)))
        });

        // width(amount): scale the side signal. 0 is mono, 1 unchanged.
        self.define_native_variadic("width", 1, 1, |vm, args| {
            let amount = args[0].as_float().unwrap_or(1.0);
            Self::add_effect(vm, Box::new(crate::stdlib::Width::new(amount)))
        });

        // mono_below(freq): centre everything below `freq` Hz.
        self.define_native_variadic("mono_below", 1, 1, |vm, args| {
            let freq = args[0].as_float().unwrap_or(120.0);
            Self::add_effect(vm, Box::new(crate::stdlib::MonoBelow::new(freq)))
        });

        // mid(chain) and side(chain): run a chain of effects on the mid or
        // the side signal only, such as `side(hpf(120))`.
        self.define_native("mid", 1, |vm, args| Self::build_mid_side(vm, args, crate::stdlib::MidSidePart::Mid));
        self.define_native("side", 1, |vm, args| Self::build_mid_side(vm, args, crate::stdlib::MidSidePart::Side));

        // multiband(crossovers, threshold, ratio, attack, release, makeup,
        // knee): a compressor with two to four bands. See
        // `build_multiband`.
        self.define_native_variadic("multiband", 0, 7, Self::build_multiband);

        // equalizer(low_cut: { … }, …, high_cut: { … }): seven bands on one
        // curve. See `build_equalizer`.
        self.define_native_variadic("equalizer", 0, 7, Self::build_equalizer);

        // clip(ceiling, softness): an oversampled soft clipper.
        self.define_native_variadic("clip", 0, 2, |vm, args| {
            let ceiling = args.first().and_then(Value::as_float).unwrap_or(-1.0);
            let softness = args.get(1).and_then(Value::as_float).unwrap_or(0.2);
            Self::add_effect(vm, Box::new(crate::stdlib::SoftClipper::new(ceiling, softness)))
        });

        self.define_native_variadic("flanger", 1, 3, |vm, args| {
            use crate::stdlib::Flanger;
            let args = &vm.time_args(args, "flanger", &[TimeArg::rate("rate", 0, &[])])?[..];
            let rate = args[0].as_float().unwrap_or(0.5);
            let depth = args[1].as_float().unwrap_or(0.7);
            let feedback = args[2].as_float().unwrap_or(0.5);
            let processor = Box::new(Flanger::new(rate, depth, feedback));

            let audio = vm.audio.as_mut()
                .ok_or_else(|| RuntimeError::new("no audio engine"))?;
            let node_id = audio.graph.add_node(processor);

            Ok(Value::Signal(SignalId(node_id.0)))
        });

        self.define_native_variadic("phaser", 1, 3, |vm, args| {
            use crate::stdlib::Phaser;
            let args = &vm.time_args(args, "phaser", &[TimeArg::rate("rate", 0, &[])])?[..];
            let rate = args[0].as_float().unwrap_or(0.5);
            let depth = args[1].as_float().unwrap_or(0.7);
            let stages = args[2].as_float().unwrap_or(4.0) as usize;
            let processor = Box::new(Phaser::new(rate, depth, stages));

            let audio = vm.audio.as_mut()
                .ok_or_else(|| RuntimeError::new("no audio engine"))?;
            let node_id = audio.graph.add_node(processor);

            Ok(Value::Signal(SignalId(node_id.0)))
        });

        // Wavefolder - for aggressive harmonic distortion
        // Usage: wavefold(amount) or wavefold(amount, symmetry, mix, oversample)
        self.define_native_variadic("wavefold", 1, 4, |vm, args| {
            use crate::stdlib::Wavefolder;

            let (amount, symmetry, mix, oversample) = Self::parse_wavefold_params(args);

            let processor = Box::new(
                Wavefolder::new(amount)
                    .with_symmetry(symmetry)
                    .with_mix(mix)
                    .with_oversample(oversample)
            );

            let audio = vm.audio.as_mut()
                .ok_or_else(|| RuntimeError::new("no audio engine"))?;
            let node_id = audio.graph.add_node(processor);

            Ok(Value::Signal(SignalId(node_id.0)))
        });

        // Stutter/glitch effect - rhythmic buffer manipulation
        // Usage: stutter(length_seconds, retrigger_seconds)
        // Or: stutter(length_seconds, retrigger_seconds, direction, mix)
        self.define_native_variadic("stutter", 2, 4, |vm, args| {
            use crate::stdlib::{Stutter, StutterDirection};

            let args = &vm.time_args(args, "stutter", &[
                TimeArg::new("length", 0, &[]),
                TimeArg::new("retrigger", 1, &[]),
            ])?[..];
            let length = args[0].as_float().unwrap_or(0.0625); // Default 1/16 at 120bpm
            let retrigger = args[1].as_float().unwrap_or(0.125); // Default 1/8
            let direction = match &args[2] {
                Value::String(s) => StutterDirection::from_str(s),
                Value::Int(i) => match *i {
                    1 => StutterDirection::Reverse,
                    2 => StutterDirection::PingPong,
                    _ => StutterDirection::Forward,
                },
                _ => StutterDirection::Forward,
            };
            let mix = args[3].as_float().unwrap_or(1.0);

            let audio = vm.audio.as_mut()
                .ok_or_else(|| RuntimeError::new("no audio engine"))?;

            // Convert seconds to samples
            let length_samples = (length * audio.config.sample_rate) as usize;
            let retrigger_samples = (retrigger * audio.config.sample_rate) as usize;

            let processor = Box::new(
                Stutter::new(length_samples, retrigger_samples)
                    .with_direction(direction)
                    .with_mix(mix)
            );

            let node_id = audio.graph.add_node(processor);

            Ok(Value::Signal(SignalId(node_id.0)))
        });

        // Ladder filter - 4-pole Moog-style with self-oscillation.
        // Usage: ladder(freq, resonance, drive, mod_depth, keytrack, root)
        self.define_native_variadic("ladder", 2, 6, |vm, args| {
            use crate::stdlib::LadderFilter;

            let freq = args[0].as_float().unwrap_or(1000.0);
            let resonance = args[1].as_float().unwrap_or(0.5);
            let drive = args[2].as_float().unwrap_or(0.0);
            let mod_depth = args[3].as_float().unwrap_or(0.0);
            let keytrack = args[4].as_float().unwrap_or(0.0);
            let root_note = Self::filter_root_note(&args[5]);

            let processor = Box::new(
                LadderFilter::new(freq, resonance)
                    .with_drive(drive)
                    .with_mod_depth(mod_depth)
                    .with_key_tracking(keytrack, root_note)
            );

            let audio = vm.audio.as_mut()
                .ok_or_else(|| RuntimeError::new("no audio engine"))?;
            let node_id = audio.graph.add_node(processor);

            Ok(Value::Signal(SignalId(node_id.0)))
        });

        // Formant filter - vowel-shaped filtering for dubstep growl bass.
        // Usage:
        // - formant(morph) / formant(morph, mod_depth)
        // - formant("ah")
        // - formant({ vowel: "ee", mod_depth: 0.2 })
        self.define_native_variadic("formant", 1, 2, |vm, args| {
            use crate::stdlib::FormantFilter;
            let (morph, mod_depth) = Self::parse_formant_params(args, 0.0, 0.0);
            let processor = Box::new(FormantFilter::new(morph, mod_depth));

            let audio = vm.audio.as_mut()
                .ok_or_else(|| RuntimeError::new("no audio engine"))?;
            let node_id = audio.graph.add_node(processor);

            Ok(Value::Signal(SignalId(node_id.0)))
        });

        // Formant filter with modulation signal input.
        // Usage:
        // - formant_mod(mod_signal)
        // - formant_mod(mod_signal, mod_depth)
        // - formant_mod(mod_signal, mod_depth, "oo")
        // - formant_mod(mod_signal, { vowel: "ah", mod_depth: 0.8 })
        self.define_native_variadic("formant_mod", 1, 3, |vm, args| {
            use crate::stdlib::FormantFilter;
            let mod_signal = &args[0];
            let provided = Self::provided_arg_count(args);
            let (morph, mod_depth) = if provided >= 2 {
                if matches!(&args[1], Value::Object(_)) {
                    Self::parse_formant_params(&args[1..], 0.5, 1.0)
                } else {
                    let mod_depth = args[1].as_float().unwrap_or(1.0);
                    let morph = if provided >= 3 {
                        Self::parse_formant_morph_value(&args[2]).unwrap_or(0.5)
                    } else {
                        0.5
                    };
                    (morph, mod_depth)
                }
            } else {
                (0.5, 1.0)
            };
            let processor = Box::new(FormantFilter::new(morph, mod_depth));

            let audio = vm.audio.as_mut()
                .ok_or_else(|| RuntimeError::new("no audio engine"))?;
            let node_id = audio.graph.add_node(processor);

            // Connect modulation signal
            if let Value::Signal(mod_id) = mod_signal {
                audio.graph.connect(
                    crate::audio::NodeId(mod_id.0),
                    node_id,
                );
            }

            Ok(Value::Signal(SignalId(node_id.0)))
        });

        // Multiband split: splits a signal into low, mid, high bands
        // Usage: band_split(input_signal, low_freq, high_freq) -> Array[low, mid, high]
        self.define_native("band_split", 3, |vm, args| {
            use crate::stdlib::{BandSplitMid, LrHpf, LrLpf};

            let input = match &args[0] {
                Value::Signal(id) => crate::audio::NodeId(id.0),
                _ => return Err(RuntimeError::new("band_split: first arg must be signal")),
            };
            let low_freq = args[1].as_float().unwrap_or(200.0);
            let high_freq = args[2].as_float().unwrap_or(4000.0);

            let audio = vm.audio.as_mut()
                .ok_or_else(|| RuntimeError::new("no audio engine"))?;
            let low_node = audio.graph.add_node(Box::new(LrLpf::new(low_freq)));
            let high_node = audio.graph.add_node(Box::new(LrHpf::new(high_freq)));
            let mid_node = audio.graph.add_node(Box::new(BandSplitMid));

            // input -> low, input -> high
            audio.graph.connect(input, low_node);
            audio.graph.connect(input, high_node);
            // mid = original - low - high
            audio.graph.connect(input, mid_node);      // inputs[0] = original
            audio.graph.connect(low_node, mid_node);   // inputs[1] = low
            audio.graph.connect(high_node, mid_node);  // inputs[2] = high

            let signals = vec![
                Value::Signal(SignalId(low_node.0)),
                Value::Signal(SignalId(mid_node.0)),
                Value::Signal(SignalId(high_node.0)),
            ];
            Ok(Value::Array(vm.heap.alloc(signals)))
        });

        // Multiband merge: sums multiple signals.
        // Usage: band_merge(a, b, ...) -> merged signal
        self.define_native_variadic("band_merge", 2, 8, |vm, args| {
            use crate::stdlib::BandMerge;

            let audio = vm.audio.as_mut()
                .ok_or_else(|| RuntimeError::new("no audio engine"))?;
            let merge_node = audio.graph.add_node(Box::new(BandMerge));
            for arg in args {
                if let Value::Signal(id) = arg {
                    audio.graph.connect(crate::audio::NodeId(id.0), merge_node);
                }
            }
            Ok(Value::Signal(SignalId(merge_node.0)))
        });

        // Supersaw - unison detuned saw oscillator
        // Usage: supersaw(freq, voices, detune) or supersaw(freq, voices, detune, spread)
        self.define_native_variadic("supersaw", 1, 4, |vm, args| {
            use crate::stdlib::SuperSaw;

            let freq = args[0].as_float().unwrap_or(440.0);
            let voices = args[1].as_float().unwrap_or(7.0) as usize;
            let detune = args[2].as_float().unwrap_or(25.0);
            let spread = args[3].as_float().unwrap_or(0.7);

            let processor = Box::new(
                SuperSaw::new(freq, voices, detune)
                    .with_spread(spread)
            );

            let audio = vm.audio.as_mut()
                .ok_or_else(|| RuntimeError::new("no audio engine"))?;
            let node_id = audio.graph.add_node(Self::follow_note_pitch(processor, &args[0]));

            Ok(Value::Signal(SignalId(node_id.0)))
        });

        // Step sequencer - rhythmic parameter control
        // Usage: seq(steps_array) or seq(steps_array, step_duration_beats)
        //        or seq(steps_array, step_duration_beats, glide, mode)
        // min_arity=1 so callers don't have to supply glide/mode defaults.
        self.define_native_variadic("seq", 1, 4, |vm, args| {
            use crate::audio::modulation::{SeqMode, StepSequencer};

            let steps: Vec<f64> = match &args[0] {
                Value::Array(arr) => arr.iter().filter_map(|v| v.as_float()).collect(),
                _ => vec![0.0, 1.0], // Default
            };

            // A plain step is a number of beats. A duration is read at the
            // declaration's tempo.
            let step_duration = vm.beats_arg(&args[1], "The step of seq()")?.unwrap_or(0.25); // Default 1/16 note
            let glide = match &args[2] {
                Value::None => 0.0,
                value => vm.time_seconds(value, "The glide of seq()")?,
            };
            let mode = match &args[3] {
                Value::String(s) => SeqMode::from_str(s),
                Value::Int(i) => match *i {
                    1 => SeqMode::PingPong,
                    2 => SeqMode::Random,
                    3 => SeqMode::OneShot,
                    _ => SeqMode::Loop,
                },
                _ => SeqMode::Loop,
            };

            let processor = Box::new(
                StepSequencer::new(steps, step_duration)
                    .with_glide(glide)
                    .with_mode(mode)
            );

            let audio = vm.audio.as_mut()
                .ok_or_else(|| RuntimeError::new("no audio engine"))?;
            let node_id = audio.graph.add_node(processor);

            Ok(Value::Signal(SignalId(node_id.0)))
        });

        // Sidechain ducking
        // Usage: duck(trigger_signal, target_signal, amount_db)
        // Or: duck(trigger_signal, target_signal, amount_db, attack, release)
        self.define_native("duck", 5, |vm, args| {
            let trigger = &vm.pad_tap_signal(args[0].clone());
            let target = &args[1];
            let amount_db = match &args[2] {
                Value::Decibel(db) => *db,
                Value::Float(f) => *f,
                Value::Int(i) => *i as f64,
                _ => -6.0,
            };
            let attack = vm.time_seconds(&args[3], "A duck's attack")?;
            let release = vm.time_seconds(&args[4], "A duck's release")?;

            let audio = vm
                .audio
                .as_mut()
                .ok_or_else(|| RuntimeError::new("no audio engine"))?;

            let duck = build_duck(audio, trigger, target, amount_db, attack, release)?;
            Ok(Value::Signal(SignalId(duck.0)))
        });

        // Sample loading and playback
        self.define_native("file", 1, |vm, args| {
            use std::path::Path;

            let path_str = args[0]
                .as_string()
                .ok_or_else(|| RuntimeError::new("file() requires a string path"))?;

            let path = Path::new(path_str);
            let resolved = if path.is_absolute() {
                path.to_path_buf()
            } else if let Some(base) = &vm.base_path {
                base.join(path)
            } else {
                path.to_path_buf()
            };
            let sample_data = crate::audio::sample::load_audio_cached(&resolved).map_err(|e| {
                RuntimeError::new(format!(
                    "failed to load the audio file: {} (path: {})",
                    e,
                    resolved.display()
                ))
            })?;

            let name = path
                .file_stem()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_else(|| "sample".to_string());

            let sample_value = SampleValue {
                data: sample_data,
                name,
                strip: ClipStripSpec::default(),
                route_bus: None,
                follow: None,
            };

            Ok(Value::Sample(vm.heap.alloc(sample_value)))
        });

        // Warp a sample's tempo without changing its pitch (WSOLA).
        // stretch(sample, factor): factor > 1 = slower/longer, < 1 = faster/shorter.
        self.define_native("stretch", 2, |vm, args| {
            use crate::audio::warp;
            use std::sync::Arc;

            let sample = args[0].as_sample().ok_or_else(|| {
                RuntimeError::new("stretch() requires a Sample as its first argument")
            })?;
            let factor = args[1].as_float().ok_or_else(|| {
                RuntimeError::new("stretch() requires a number factor (e.g. stretch(s, 1.5))")
            })?;

            let warped = warp::time_stretch(&sample.data, factor);
            if sample.follow.is_some() {
                return Err(follow_outside("stretch"));
            }
            let value = SampleValue {
                data: Arc::new(warped),
                name: sample.name.clone(),
                strip: sample.strip.clone(),
                route_bus: sample.route_bus.clone(),
                follow: sample.follow.clone(),
            };
            Ok(Value::Sample(vm.heap.alloc(value)))
        });

        // Transpose a sample without changing its length (stretch + resample).
        // pitch(sample, semitones): +12 = octave up, -12 = octave down.
        self.define_native("pitch", 2, |vm, args| {
            use crate::audio::warp;
            use std::sync::Arc;

            let sample = args[0].as_sample().ok_or_else(|| {
                RuntimeError::new("pitch() requires a Sample as its first argument")
            })?;
            let semitones = args[1].as_float().ok_or_else(|| {
                RuntimeError::new("pitch() requires a number of semitones (e.g. pitch(s, -3))")
            })?;

            let shifted = warp::pitch_shift(&sample.data, semitones);
            let value = SampleValue {
                data: Arc::new(shifted),
                name: sample.name.clone(),
                strip: sample.strip.clone(),
                route_bus: sample.route_bus.clone(),
                follow: sample.follow.clone(),
            };
            Ok(Value::Sample(vm.heap.alloc(value)))
        });

        self.define_native_variadic("speak", 1, 8, |vm, args| vm.speech_sample("speak", args));
        self.define_native_variadic("sing", 1, 8, |vm, args| vm.speech_sample("sing", args));
        self.define_native_variadic("voice_plan", 1, 8, |vm, args| {
            let score = vm.speech_score("voice_plan", args)?;
            super::voice_plan::inspect(&vm.heap, &score)
        });

        // Pitch correction and voice shaping for a recorded voice.
        // vocal(sample, key, tune, glide, vibrato, drift, harmony, transpose,
        //       bend, formant, gender, breath, tension, notes). See `vocal_args`.
        self.define_native_variadic("vocal", 1, 14, |vm, args| {
            let sample = args[0]
                .as_sample()
                .ok_or_else(super::vocal_args::sample_required)?;
            let edit = super::vocal_args::vocal_edit_from_args(vm, args)?;

            if vm.vocal_dry_run {
                vm.vocal_edits.push(edit);
                return Ok(args[0].clone());
            }

            let edited = crate::audio::vocal::apply(&sample.data, &edit);
            if sample.follow.is_some() {
                return Err(follow_outside("vocal"));
            }
            let value = SampleValue {
                data: edited,
                name: sample.name.clone(),
                strip: sample.strip.clone(),
                route_bus: sample.route_bus.clone(),
                follow: sample.follow.clone(),
            };
            Ok(Value::Sample(vm.heap.alloc(value)))
        });

        // A clip that follows the song's tempo.
        // warp(sample, tempo: 128, markers: [{ at: 0.48, beat: 1 }], mode: "hits")
        self.define_native_variadic("warp", 1, 4, |vm, args| {
            use crate::audio::follow::{FollowTempo, StretchMode, WarpMarker};
            const EXAMPLE: &str = "warp(file(\"loop.wav\"), tempo: 128)";
            let sample = args[0].as_sample().ok_or_else(|| {
                RuntimeError::new(format!("warp() needs a sample first, such as {EXAMPLE}."))
            })?;
            if sample.follow.is_some() {
                return Err(RuntimeError::new(format!("warp() needs a sample that does not follow the tempo yet, such as {EXAMPLE}.")));
            }
            let number = |value: &Value| match value {
                Value::Int(n) => Some(*n as f64),
                Value::Float(f) => Some(*f),
                _ => None,
            };
            let bpm = args.get(1).and_then(number).ok_or_else(|| {
                RuntimeError::new(format!("warp() needs the tempo the audio was played at, such as {EXAMPLE}."))
            })?;
            let markers = match args.get(2) {
                None | Some(Value::None) => Vec::new(),
                Some(Value::Array(entries)) => entries
                    .iter()
                    .enumerate()
                    .map(|(index, entry)| {
                        let fields = match entry {
                            Value::Object(fields) => Some(fields),
                            _ => None,
                        };
                        let field = |name: &str| fields.and_then(|f| f.get(name)).and_then(number);
                        match (field("at"), field("beat")) {
                            (Some(seconds), Some(beat)) => Ok(WarpMarker { seconds, beat }),
                            _ => Err(RuntimeError::new(format!(
                                "warp() needs at and beat in warp marker {}, such as markers: [{{ at: 0.48, beat: 1 }}].",
                                index + 1
                            ))),
                        }
                    })
                    .collect::<Result<Vec<_>, _>>()?,
                Some(_) => {
                    return Err(RuntimeError::new(
                        "warp() needs a list of warp markers, such as markers: [{ at: 0.48, beat: 1 }].",
                    ))
                }
            };
            let mode = match args.get(3) {
                None | Some(Value::None) => None,
                Some(Value::String(text)) => Some(StretchMode::parse(text).ok_or_else(|| {
                    RuntimeError::new(format!("warp() knows the modes \"hits\" and \"smooth\", not \"{text}\"."))
                })?),
                Some(_) => return Err(RuntimeError::new("warp() needs the mode as text, such as mode: \"hits\".")),
            };
            let follow = FollowTempo::new(bpm, markers, mode).map_err(|e| RuntimeError::new(format!("warp(): {e}")))?;
            let value = SampleValue {
                data: sample.data.clone(),
                name: sample.name.clone(),
                strip: sample.strip.clone(),
                route_bus: sample.route_bus.clone(),
                follow: Some(std::sync::Arc::new(follow)),
            };
            Ok(Value::Sample(vm.heap.alloc(value)))
        });

        // ── Clip editing: raw take → usable clip (see audio::edit) ──────────
        // (trim() and reverse() are polymorphic — defined with their string /
        // pattern-transform counterparts above.)

        // Equal-power edge fades to kill clicks at a clip's boundaries.
        // fade(sample, fade_in_sec, fade_out_sec)
        self.define_native("fade", 3, |vm, args| {
            use crate::audio::edit;
            use std::sync::Arc;

            let sample = args[0].as_sample().ok_or_else(|| {
                RuntimeError::new("fade() requires a Sample as its first argument")
            })?;
            let fade_in = args[1].as_float().ok_or_else(|| {
                RuntimeError::new(
                    "fade() requires a fade-in time in seconds (e.g. fade(s, 0.02, 0.1))",
                )
            })?;
            let fade_out = args[2].as_float().ok_or_else(|| {
                RuntimeError::new(
                    "fade() requires a fade-out time in seconds (e.g. fade(s, 0.02, 0.1))",
                )
            })?;

            let faded = edit::fade(&sample.data, fade_in, fade_out);
            let value = SampleValue {
                data: Arc::new(faded),
                name: sample.name.clone(),
                strip: sample.strip.clone(),
                route_bus: sample.route_bus.clone(),
                follow: sample.follow.clone(),
            };
            Ok(Value::Sample(vm.heap.alloc(value)))
        });

        // Peak-normalize a sample to full scale (0 dBFS). normalize(sample)
        self.define_native("normalize", 1, |vm, args| {
            use crate::audio::edit;
            use std::sync::Arc;

            let sample = args[0]
                .as_sample()
                .ok_or_else(|| RuntimeError::new("normalize() requires a Sample argument"))?;

            let out = edit::normalize(&sample.data);
            let value = SampleValue {
                data: Arc::new(out),
                name: sample.name.clone(),
                strip: sample.strip.clone(),
                route_bus: sample.route_bus.clone(),
                follow: sample.follow.clone(),
            };
            Ok(Value::Sample(vm.heap.alloc(value)))
        });

        // Apply a fixed gain in decibels. gain(sample, db): +6 ≈ ×2, -6 ≈ ×0.5.
        self.define_native("gain", 2, |vm, args| {
            use crate::audio::edit;
            use std::sync::Arc;

            let sample = args[0].as_sample().ok_or_else(|| {
                RuntimeError::new("gain() requires a Sample as its first argument")
            })?;
            let db = args[1].as_float().ok_or_else(|| {
                RuntimeError::new("gain() requires a number of decibels (e.g. gain(s, -3))")
            })?;

            let out = edit::gain(&sample.data, db);
            let value = SampleValue {
                data: Arc::new(out),
                name: sample.name.clone(),
                strip: sample.strip.clone(),
                route_bus: sample.route_bus.clone(),
                follow: sample.follow.clone(),
            };
            Ok(Value::Sample(vm.heap.alloc(value)))
        });

        self.define_native("trigger_sample", 1, |vm, args| {
            use crate::stdlib::OneShotSampler;

            let sample = args[0]
                .as_sample()
                .ok_or_else(|| RuntimeError::new("trigger_sample() requires a Sample argument"))?;

            let processor = Box::new(OneShotSampler::new(sample.data.clone()));

            let audio = vm
                .audio
                .as_mut()
                .ok_or_else(|| RuntimeError::new("no audio engine"))?;
            let node_id = audio.graph.add_node(processor);

            Ok(Value::Signal(SignalId(node_id.0)))
        });

        // Preserve a sample's data and channel strip while selecting the bus
        // that its later `at beat(..)` placement feeds.
        self.define_native("route_sample", 2, |vm, args| {
            let sample = args[0].as_sample().ok_or_else(|| {
                RuntimeError::new("route_sample() requires a Sample as its first argument")
            })?;
            let bus = match &args[1] {
                Value::Bus(bus) => bus.name.clone(),
                Value::String(name) => name.to_string(),
                _ => {
                    return Err(RuntimeError::new(
                        "route_sample() requires a Bus or bus name as its second argument",
                    ))
                }
            };
            let value = SampleValue {
                data: sample.data.clone(),
                name: sample.name.clone(),
                strip: sample.strip.clone(),
                route_bus: Some(bus),
                follow: sample.follow.clone(),
            };
            Ok(Value::Sample(vm.heap.alloc(value)))
        });

        // Bus routing
        // send(source, bus[, level])
        //
        // Sends a copy of `source` (a Signal, a named Track or a Bus) into
        // `bus`. A track keeps its own path to the master, or to the bus it is
        // an input of, and the bus receives a copy at the send level.
        //
        // The optional `level` argument (0.0–1.0 linear, default 1.0) is the
        // send amount. For a Signal below 1.0, a GainNode between the source
        // and the bus sums scales the copy.
        self.define_native_variadic("send", 2, 3, |vm, args| {
            // The send level is a LINEAR 0..1 amplitude, but `-3db` is the
            // natural way to write it and `master { bus: -3db }` already means
            // dB elsewhere in the language. `Value::Decibel::as_float` yields the
            // raw dB number, so reading it as a linear level clamped `-3.0` to
            // `0.0` and silenced the whole send — a track routed to a bus at
            // level 0 went completely silent. Honour the unit tag instead: a
            // dB-typed level converts, a bare number stays linear.
            //
            // Boosts are still not expressible (the clamp caps at unity), so a
            // positive dB saturates to full level rather than amplifying.
            let level = args.get(2)
                .and_then(|v| match v {
                    Value::Decibel(db) => Some(Self::db_to_linear(*db)),
                    other => other.as_float(),
                })
                .unwrap_or(1.0)
                .clamp(0.0, 1.0) as f32;

            let bus = args[1].as_bus()
                .ok_or_else(|| RuntimeError::new("send() requires a Bus as second argument"))?;

            match &args[0] {
                Value::Signal(signal) => {
                    use crate::audio::graph::NodeId;
                    let audio = vm.audio.as_mut()
                        .ok_or_else(|| RuntimeError::new("no audio engine"))?;

                    let source_node = NodeId(signal.0);
                    if (level - 1.0).abs() < 1e-6 {
                        // Full-level send: direct connection (no gain node overhead).
                        if !audio.graph.send_to_bus(source_node, &bus.name) {
                            return Err(RuntimeError::new(format!(
                                "bus not found: {}",
                                bus.name
                            )));
                        }
                    } else {
                        // Partial-level send: insert GainNode between source and bus.
                        if audio.graph.send_to_bus_with_gain(source_node, &bus.name, level).is_none() {
                            return Err(RuntimeError::new(format!(
                                "bus not found: {}",
                                bus.name
                            )));
                        }
                    }
                    Ok(Value::Signal(*signal))
                }
                Value::Track(track) => {
                    if let Some(name) = track.name.as_deref() {
                        vm.add_track_send(&bus.name, name, level);
                        Ok(args[0].clone())
                    } else {
                        Err(RuntimeError::new(
                            "send() requires a named track or signal as first argument",
                        ))
                    }
                }
                Value::String(name) => {
                    vm.add_track_send(&bus.name, name, level);
                    Ok(args[0].clone())
                }
                Value::Bus(source) => {
                    let audio = vm
                        .audio
                        .as_mut()
                        .ok_or_else(|| RuntimeError::new("no audio engine"))?;
                    if !audio.graph.route_bus_to_bus_with_gain(
                        &source.name, &bus.name, false, level,
                    ) {
                        return Err(RuntimeError::new(format!(
                            "cannot send bus {} to bus {}",
                            source.name, bus.name
                        )));
                    }
                    Ok(args[0].clone())
                }
                _ => Err(RuntimeError::new(
                    "send() requires a named track, signal, or bus as first argument",
                )),
            }
        });

        self.define_native("create_bus", 1, |vm, args| {
            let name = args[0]
                .as_string()
                .ok_or_else(|| RuntimeError::new("create_bus() requires a string name"))?
                .to_string();

            let node_id = if let Some(audio) = &mut vm.audio {
                Some(audio.create_bus(&name))
            } else {
                None
            };

            let bus_value = BusValue {
                name,
                node_id: SignalId(node_id.map(|n| n.0).unwrap_or(0)),
            };

            Ok(Value::Bus(vm.heap.alloc(bus_value)))
        });

        // Pattern transform functions (return closures that transform patterns)
        // We store the transform data in an Object that can be applied via Pipe
        self.define_native("transpose", 1, |vm, args| {
            // Sprint 371: `transpose(line { … })` / `transpose(curve { … })`
            // — extract the curve's breakpoints (sample-rate-independent
            // values, treated as float semitones) via the shared helper.
            let mut obj = HashMap::new();
            obj.insert("__transform__".to_string(), Value::String(Rc::from("transpose")));
            if let Some(pts) = vm.extract_envelope_points(&args[0]) {
                let mut points: Vec<Value> = Vec::with_capacity(pts.len() * 2);
                for (t, v) in &pts {
                    points.push(Value::Float(*t));
                    points.push(Value::Float(*v));
                }
                obj.insert(
                    "semitones_points".to_string(),
                    Value::Array(vm.heap.alloc(points)),
                );
                obj.insert("semitones".to_string(), Value::Int(0));
            } else {
                let semitones = args[0].as_int().unwrap_or(0);
                obj.insert("semitones".to_string(), Value::Int(semitones));
            }
            let gc = vm.heap.alloc(obj);
            Ok(Value::Object(gc))
        });

        // off(effect): the effect is switched off. It keeps its settings in
        // the text and passes the sound through unchanged.
        self.define_native("off", 1, |vm, args| {
            if !matches!(args[0], Value::Signal(_)) {
                return Err(RuntimeError::new(format!(
                    "off() takes an effect such as `off(lpf(800hz))`, got {}",
                    args[0].type_name()
                )));
            }
            let audio = vm.audio.as_mut().ok_or_else(|| RuntimeError::new("no audio engine"))?;
            let node_id = audio.graph.add_node(Box::new(crate::audio::graph::PassThrough));
            Ok(Value::Signal(SignalId(node_id.0)))
        });

        // fader(level) — a gain stage. `level` is linear (1.0 is unity), a
        // decibel literal (`fader(-3db)`), or a curve (`fader(line { … })`).
        // On a track (`t |> fader(0.7)`) it is the level after the track's
        // effects; in a `->` chain it scales the signal at that point.
        self.define_native("fader", 1, |vm, args| {
            use crate::stdlib::env::{CurveEnvelope, EnvCurve, LineEnvelope};
            use crate::stdlib::mix::Fader;
            let fader = match &args[0] {
                Value::Decibel(db) => Fader::new(10f64.powf(db / 20.0) as f32),
                Value::Signal(sid) => {
                    let audio = vm.audio.as_ref().ok_or_else(|| RuntimeError::new("no audio engine"))?;
                    let any = audio
                        .graph
                        .get_node(crate::audio::NodeId(sid.0))
                        .and_then(|node| node.processor.as_any());
                    let curve = any.and_then(|any| {
                        any.downcast_ref::<CurveEnvelope>().cloned().or_else(|| {
                            any.downcast_ref::<LineEnvelope>()
                                .map(|line| CurveEnvelope::new(line.points().to_vec(), EnvCurve::Linear))
                        })
                    });
                    Fader::with_curve(curve.ok_or_else(|| {
                        RuntimeError::new("fader() takes a level, a dB value or a line { … } / curve { … } envelope")
                    })?)
                }
                other => Fader::new(other.as_float().ok_or_else(|| {
                    RuntimeError::new(format!("fader() takes a level such as 0.7 or -3db, got {}", other.type_name()))
                })? as f32),
            };
            let audio = vm.audio.as_mut().ok_or_else(|| RuntimeError::new("no audio engine"))?;
            let node_id = audio.graph.add_node(Box::new(fader));
            Ok(Value::Signal(SignalId(node_id.0)))
        });

        self.define_native("volume", 1, |vm, args| {
            // PL-000019: when the level is a Signal (`volume(line { … })`
            // or `volume(curve { … })`), stash the breakpoints on the
            // transform object so `apply_pattern_transform` can evaluate
            // them per note-onset. Static path keeps the `level` field
            // for consumers that don't read curves.
            let mut obj = HashMap::new();
            obj.insert("__transform__".to_string(), Value::String(Rc::from("volume")));
            if let Some(pts) = vm.extract_envelope_points(&args[0]) {
                let mut points: Vec<Value> = Vec::with_capacity(pts.len() * 2);
                for (t, v) in &pts {
                    points.push(Value::Float(*t));
                    points.push(Value::Float(*v));
                }
                obj.insert(
                    "level_points".to_string(),
                    Value::Array(vm.heap.alloc(points)),
                );
                obj.insert("level".to_string(), Value::Float(1.0));
            } else {
                let level = args[0].as_float().ok_or_else(|| {
                    RuntimeError::new(format!(
                        "volume() requires a numeric level argument, got {}",
                        args[0].type_name()
                    ))
                })?;
                obj.insert("level".to_string(), Value::Float(level));
            }
            let gc = vm.heap.alloc(obj);
            Ok(Value::Object(gc))
        });

        // reverse() — play the pattern backwards (retrograde).
        //
        // For a pattern with notes at offsets [o₁, o₂, …, oₙ] and durations
        // [d₁, d₂, …, dₙ], the reversed note at old offset oᵢ gets new offset
        //   total_duration − oᵢ − dᵢ
        // where total_duration = max(oᵢ + dᵢ).
        // This preserves the total pattern length and all note durations.
        // reverse() is polymorphic: with a Sample argument it reverses the audio
        // in time (reverse swells/cymbals); with no argument it yields a pattern
        // transform for `|> reverse` (reverse the note order in time).
        self.define_native_variadic("reverse", 0, 1, |vm, args| {
            use crate::audio::edit;
            use std::sync::Arc;
            if let Some(sample) = args.first().and_then(|v| v.as_sample()) {
                let out = edit::reverse(&sample.data);
                if sample.follow.is_some() {
                    return Err(follow_outside("reverse"));
                }
                let value = SampleValue {
                    data: Arc::new(out),
                    name: sample.name.clone(),
                    strip: sample.strip.clone(),
                    route_bus: sample.route_bus.clone(),
                    follow: sample.follow.clone(),
                };
                return Ok(Value::Sample(vm.heap.alloc(value)));
            }
            let mut obj = HashMap::new();
            obj.insert(
                "__transform__".to_string(),
                Value::String(Rc::from("reverse")),
            );
            let gc = vm.heap.alloc(obj);
            Ok(Value::Object(gc))
        });

        self.define_native_variadic("humanize", 1, 2, |vm, args| {
            // A plain jitter is a number of beats, as an offset is.
            let time_jitter = vm.beats_arg(&args[0], "The time of humanize()")?.unwrap_or(0.0).max(0.0);
            let velocity_jitter = args[1].as_float().unwrap_or(0.0).max(0.0);
            let mut obj = HashMap::new();
            obj.insert("__transform__".to_string(), Value::String(Rc::from("humanize")));
            obj.insert("time_jitter".to_string(), Value::Float(time_jitter));
            obj.insert("velocity_jitter".to_string(), Value::Float(velocity_jitter));
            let gc = vm.heap.alloc(obj);
            Ok(Value::Object(gc))
        });

        self.define_native("swing", 1, |vm, args| {
            // Sprint 372: `swing(line { … })` / `swing(curve { … })`
            // extracts the curve's breakpoints via the shared helper.
            let mut obj = HashMap::new();
            obj.insert("__transform__".to_string(), Value::String(Rc::from("swing")));
            if let Some(pts) = vm.extract_envelope_points(&args[0]) {
                let mut points: Vec<Value> = Vec::with_capacity(pts.len() * 2);
                for (t, v) in &pts {
                    points.push(Value::Float(*t));
                    points.push(Value::Float(*v));
                }
                obj.insert(
                    "amount_points".to_string(),
                    Value::Array(vm.heap.alloc(points)),
                );
                obj.insert("amount".to_string(), Value::Float(0.0));
            } else {
                let amount = args[0].as_float().unwrap_or(0.0).clamp(0.0, 1.0);
                obj.insert("amount".to_string(), Value::Float(amount));
            }
            let gc = vm.heap.alloc(obj);
            Ok(Value::Object(gc))
        });

        self.define_native_variadic("quantize", 1, 2, |vm, args| {
            // Sprint 373: `quantize(grid, line { … })` / `quantize(grid,
            // curve { … })` extracts the strength curve via the shared
            // helper. Grid stays static (curve-modulated grid is rare).
            let grid = vm.beats_arg(&args[0], "The grid of quantize()")?.unwrap_or(0.25).max(0.0001);
            let mut obj = HashMap::new();
            obj.insert("__transform__".to_string(), Value::String(Rc::from("quantize")));
            obj.insert("grid".to_string(), Value::Float(grid));
            if let Some(pts) = vm.extract_envelope_points(&args[1]) {
                let mut points: Vec<Value> = Vec::with_capacity(pts.len() * 2);
                for (t, v) in &pts {
                    points.push(Value::Float(*t));
                    points.push(Value::Float(*v));
                }
                obj.insert(
                    "strength_points".to_string(),
                    Value::Array(vm.heap.alloc(points)),
                );
                obj.insert("strength".to_string(), Value::Float(1.0));
            } else {
                let strength = args[1].as_float().unwrap_or(1.0).clamp(0.0, 1.0);
                obj.insert("strength".to_string(), Value::Float(strength));
            }
            let gc = vm.heap.alloc(obj);
            Ok(Value::Object(gc))
        });

        self.define_native("pan", 1, |vm, args| {
            // PL-000021 fix: detect a Signal arg (`pan(line { … })` or
            // `pan(curve { … })`) and stash the envelope's points on the
            // transform object as `position_points`. The pan pattern
            // transform reads them and bakes per-event pan from the curve
            // at each onset. Same shape as the volume native.
            let mut obj = HashMap::new();
            obj.insert("__transform__".to_string(), Value::String(Rc::from("pan")));
            if let Some(pts) = vm.extract_envelope_points(&args[0]) {
                let mut points: Vec<Value> = Vec::with_capacity(pts.len() * 2);
                for (t, v) in &pts {
                    points.push(Value::Float(*t));
                    points.push(Value::Float(*v));
                }
                obj.insert(
                    "position_points".to_string(),
                    Value::Array(vm.heap.alloc(points)),
                );
                obj.insert("position".to_string(), Value::Float(0.0));
            } else {
                let position = args[0].as_float().ok_or_else(|| {
                    RuntimeError::new(format!(
                        "pan() requires a numeric position argument, got {}",
                        args[0].type_name()
                    ))
                })?.clamp(-1.0, 1.0);
                obj.insert("position".to_string(), Value::Float(position));
            }
            let gc = vm.heap.alloc(obj);
            Ok(Value::Object(gc))
        });

        // Pattern fade-in: scale each note's velocity by min(1, offset/duration).
        // Notes inside the fade window are dimmer; notes past the window play
        // at full velocity. `fade_out` does the same from the pattern end.
        //   pattern verse_lifted = verse |> fade_in(2bars)
        //   pattern verse_settled = verse |> fade_out(4beats)
        self.define_native("fade_in", 1, |vm, args| {
            let mut obj = HashMap::new();
            obj.insert("__transform__".to_string(), Value::String(Rc::from("fade_in")));
            obj.insert("duration".to_string(), args[0].clone());
            let gc = vm.heap.alloc(obj);
            Ok(Value::Object(gc))
        });

        self.define_native("fade_out", 1, |vm, args| {
            let mut obj = HashMap::new();
            obj.insert("__transform__".to_string(), Value::String(Rc::from("fade_out")));
            obj.insert("duration".to_string(), args[0].clone());
            let gc = vm.heap.alloc(obj);
            Ok(Value::Object(gc))
        });

        self.define_native("silence", 1, |vm, args| {
            let mut obj = HashMap::new();
            obj.insert("__transform__".to_string(), Value::String(Rc::from("silence")));
            // Store the raw value (Duration literal, float, or int) so that
            // apply_pattern_transform can decode it via duration_value_to_beats,
            // matching the behaviour of fade_in / fade_out.
            obj.insert("duration".to_string(), args[0].clone());
            let gc = vm.heap.alloc(obj);
            Ok(Value::Object(gc))
        });

        self.define_native_variadic("mix", 1, 2, |vm, args| {
            // Master declaration path: mix [bus_a: -1db, ...]
            if let Value::Object(obj) = &args[0] {
                return Ok(Value::Object(*obj));
            }

            // Signal path: mix(signal_a, signal_b)
            let a = args[0].as_signal().ok_or_else(|| {
                RuntimeError::new("mix() requires an object config or two signals")
            })?;
            let b = args[1].as_signal().ok_or_else(|| {
                RuntimeError::new("mix() requires an object config or two signals")
            })?;

            let audio = vm
                .audio
                .as_mut()
                .ok_or_else(|| RuntimeError::new("no audio engine"))?;
            let node_id = audio.graph.add_node(Box::new(crate::stdlib::Mixer::new()));
            use crate::audio::NodeId;
            audio.graph.connect(NodeId(a.0), node_id);
            audio.graph.connect(NodeId(b.0), node_id);
            Ok(Value::Signal(SignalId(node_id.0)))
        });

        self.define_native("drums", 1, |_vm, args| Ok(args[0].clone()));

        // Drum voices return recipes for the VoiceManager path. The same
        // constructors also fill drum_kit(), so a standalone voice and its kit
        // row sound the same.
        //   kick(drive)  drive 0..1: higher starts higher, decays faster and
        //                saturates the body. Default 0.3.
        //   snare(tone)  tone 0..1: higher tunes the body up, brightens the
        //                noise and lengthens it. Default 0.5.
        //   hat(decay)   seconds to fall by 40 dB: short is closed, long is
        //                open. Default 0.05.
        self.define_native_variadic("kick", 0, 1, |_vm, args| {
            let drive = args.first().and_then(|a| a.as_float()).unwrap_or(0.3);
            Ok(Value::DrumSynth { model: crate::audio::DrumModel::kick(drive) })
        });

        self.define_native_variadic("snare", 0, 1, |_vm, args| {
            let tone = args.first().and_then(|a| a.as_float()).unwrap_or(0.5);
            Ok(Value::DrumSynth { model: crate::audio::DrumModel::snare(tone) })
        });

        self.define_native_variadic("hat", 0, 1, |vm, args| {
            let decay = match args.first() {
                None | Some(Value::None) => 0.05,
                Some(value) => vm.time_seconds(value, "The decay of hat()")?,
            };
            Ok(Value::DrumSynth { model: crate::audio::DrumModel::hat(decay) })
        });

        //   tom(high, low)  a tom whose pitch falls from `high` towards
        //                   `low`, in Hz. Default tom(220hz, 105hz).
        //   crash(), ride() the two cymbals.
        self.define_native_variadic("tom", 0, 2, |_vm, args| {
            let high = args.first().and_then(|a| a.as_float()).unwrap_or(220.0);
            let low = args.get(1).and_then(|a| a.as_float()).unwrap_or(high * 0.48);
            Ok(Value::DrumSynth { model: crate::audio::DrumModel::tom(high, low) })
        });

        self.define_native("crash", 0, |_vm, _args| {
            Ok(Value::DrumSynth { model: crate::audio::DrumModel::Cymbal { kind: crate::audio::CymbalKind::Crash } })
        });

        self.define_native("ride", 0, |_vm, _args| {
            Ok(Value::DrumSynth { model: crate::audio::DrumModel::Cymbal { kind: crate::audio::CymbalKind::Ride } })
        });

        // One track, one editor, multiple truthful row sounds. Named arguments
        // from older examples are accepted as a forward-compatible style slot;
        // the current implementation intentionally exposes one stable core kit.
        self.define_native_variadic("drum_kit", 0, 1, |_vm, _args| {
            Ok(Value::DrumKit {
                voices: default_drum_kit(),
            })
        });

        self.define_native("clap", 0, |_vm, _args| {
            Ok(Value::DrumSynth { model: crate::audio::DrumModel::Clap })
        });

        //   pad(name, sound, level: 0db, pan: 0, note: <the pad's pitch>)
        self.define_native_variadic("pad", 2, 5, |_vm, args| {
            let name = match &args[0] {
                Value::String(name) => Some(name.clone()),
                Value::None => None,
                other => {
                    return Err(RuntimeError::new(format!(
                        "The name of a pad is a string, like pad(\"Kick\", kick()). It got {}.",
                        other.type_name()
                    )))
                }
            };
            let level_db = match args.get(2) {
                None | Some(Value::None) => 0.0,
                Some(Value::Decibel(db)) => *db,
                Some(level) => match level.as_float() {
                    Some(linear) if linear > 0.0 => 20.0 * linear.log10(),
                    Some(_) => f64::NEG_INFINITY,
                    None => return Err(RuntimeError::new("The level of a pad is a number or decibels, like -3db.")),
                },
            };
            let pan = match args.get(3) {
                None | Some(Value::None) => 0.0,
                Some(pan) => pan
                    .as_float()
                    .ok_or_else(|| RuntimeError::new("The pan of a pad is a number from -1 (left) to 1 (right)."))?
                    .clamp(-1.0, 1.0),
            };
            let note = match args.get(4) {
                None | Some(Value::None) => None,
                Some(note) => Some(kit_pitch(note).ok_or_else(|| {
                    RuntimeError::new("The note of a pad is a pitch, like C4.")
                })?),
            };
            Ok(Value::Pad(Rc::new(super::value::PadValue {
                name,
                sound: args[1].clone(),
                level_db,
                pan,
                note,
            })))
        });

        // kit { C2: pad("Kick", kick()), D2: snare() } calls kit(C2, pad, D2,
        // snare()). A sound without pad() is a pad with no name.
        self.define_native_variadic("kit", 0, 254, |_vm, args| {
            let used = Self::provided_arg_count(args);
            let mut pads: Vec<(u8, super::value::PadValue)> = Vec::new();
            for entry in args[..used].chunks(2) {
                let pitch = kit_pitch(&entry[0]).ok_or_else(|| {
                    RuntimeError::new(format!(
                        "A pad of a kit starts with a pitch, like C2. It got {}.",
                        entry[0].type_name()
                    ))
                })?;
                if pads.iter().any(|(used, _)| *used == pitch) {
                    return Err(RuntimeError::new(format!(
                        "The kit has two pads on {}. Give each pad its own pitch.",
                        crate::drums::pitch_name(pitch)
                    )));
                }
                let pad = match entry.get(1) {
                    Some(Value::Pad(pad)) => (**pad).clone(),
                    Some(Value::None) | None => {
                        return Err(RuntimeError::new(format!(
                            "The pad on {} of the kit has no sound.",
                            crate::drums::pitch_name(pitch)
                        )))
                    }
                    Some(sound) => super::value::PadValue {
                        name: None,
                        sound: sound.clone(),
                        level_db: 0.0,
                        pan: 0.0,
                        note: None,
                    },
                };
                pads.push((pitch, pad));
            }
            pads.sort_by_key(|(pitch, _)| *pitch);
            Ok(Value::Kit(Rc::new(super::value::KitValue { pads })))
        });

        self.define_native("pitch_shift", 1, |vm, args| {
            let semitones = args[0].as_float().unwrap_or(0.0);
            let audio = vm.audio.as_mut()
                .ok_or_else(|| RuntimeError::new("no audio engine"))?;
            let sample_rate = audio.config.sample_rate;
            let node_id = audio.graph.add_node(
                Box::new(crate::stdlib::PitchShift::new(semitones, sample_rate))
            );
            Ok(Value::Signal(SignalId(node_id.0)))
        });

        // Playback function - schedules a song for audio rendering
        self.define_native("play", 1, |vm, args| {
            let song = match &args[0] {
                Value::Song(s) => *s,
                _ => return Err(RuntimeError::new("play() requires a Song argument")),
            };
            vm.play_song(&song)
        });
    }

    fn play_song(&mut self, song: &SongValue) -> Result<Value, RuntimeError> {
        self.validate_audition(song)?;
        self.audition_found_song = true;
        {
            let audio = self.audio.as_mut()
                .ok_or_else(|| RuntimeError::new("no audio engine for playback"))?;
            audio.set_tempo(song.tempo);
            audio.set_time_signature(song.time_sig.0, song.time_sig.1);
        }

        // Track position in the sample domain so that per-section tempo changes
        // don't corrupt cross-section scheduling offsets.  `current_beat` was the
        // old approach but it converts beats→samples using the *current* tempo,
        // which is wrong when two adjacent sections run at different tempos.
        let mut current_sample: u64 = 0;
        self.song_has_solo = self.groups.values().any(|group| group.solo)
            || song.sections.iter().any(|section| match section {
                Value::Section(section) => {
                    section.tracks.iter().any(|track| matches!(track, Value::Track(t) if t.settings.solo))
                }
                _ => false,
            });

        // Section tempo map for one-shot scheduling (DAW sprint 568): as we walk
        // the sections we record each one's start beat, start sample, and the
        // tempo in force, so a `sample x = …; x at beat(n)` clip placed after a
        // mid-song tempo change is mapped to the correct wall-clock sample —
        // instead of being timed at the song's base tempo for the whole
        // timeline. `cur_beat` accumulates each section's beat-length
        // (`dur_samples / samples_per_beat` at that section's tempo).
        let sample_rate = self.audio.as_ref().unwrap().config.sample_rate;
        let mut timeline: Vec<crate::audio::SectionTiming> = Vec::new();
        let mut cur_beat: f64 = 0.0;

        // A song with `tempo … at bar(n)` lines keeps one clock across its
        // sections: every note, track length and tempo-synced effect reads
        // the tempo of its beat from the beat map.
        let beat_map = self.song_beat_map(song.tempo);
        if let Some(map) = beat_map.clone() {
            let own_tempo = song.sections.iter().any(|section| match section {
                Value::Section(s) => s.tempo.as_ref().and_then(Value::as_float).is_some_and(|t| (t - song.tempo).abs() > 1e-9),
                _ => false,
            });
            if own_tempo {
                return Err(RuntimeError::new(
                    "The song changes tempo with `tempo … at bar(n)` lines, so a section cannot set a tempo of its own. Write the section's tempo as a `tempo` line.",
                ));
            }
            self.audio.as_mut().unwrap().set_beat_map(map);
        }

        let mut named_sections: Vec<crate::audio::NamedSection> = Vec::new();
        let mut audition_last_event = 0;
        for (sec_idx, section_val) in song.sections.iter().enumerate() {
            let section = match section_val {
                Value::Section(s) => *s,
                _ => continue,
            };
            // Tempo in force for this section: its own `ctx tempo`, else the
            // song base tempo (a section without an override runs at the song
            // tempo — play_section restores the tempo after each section).
            let seg_tempo = section
                .tempo
                .as_ref()
                .and_then(|t| t.as_float())
                .unwrap_or(song.tempo);
            let seg_start_sample = current_sample;
            let seg_start_beat = cur_beat;
            timeline.push(crate::audio::SectionTiming {
                start_beat: seg_start_beat,
                start_sample: seg_start_sample,
                tempo: seg_tempo,
            });
            let skipped_note_end = self.play_section(&section, &mut current_sample)?;
            audition_last_event = audition_last_event.max(skipped_note_end);
            let dur_samples = current_sample.saturating_sub(seg_start_sample);
            let spb = sample_rate * 60.0 / seg_tempo.max(1e-9);
            cur_beat += dur_samples as f64 / spb.max(1e-9);
            let sec_name = section
                .name
                .clone()
                .unwrap_or_else(|| format!("section_{}", sec_idx + 1));
            named_sections.push(crate::audio::NamedSection {
                name: sec_name,
                start_beat: seg_start_beat,
                end_beat: cur_beat,
                start_sample: seg_start_sample,
                end_sample: current_sample,
                tempo: seg_tempo,
            });
        }

        // Compute song duration from scheduled events + release tail.
        //
        // The duration gives the last notes 0.4 s to fade after their
        // note-off. A full render (`render_to_samples`) keeps going past it
        // while the output still sounds, so a long release or a reverb tail
        // rings out. The duration itself is the length hosts schedule with.
        if let Some(map) = &beat_map {
            timeline = map
                .starts()
                .map(|(start_beat, start_sample, tempo)| crate::audio::SectionTiming { start_beat, start_sample, tempo })
                .collect();
        }
        let audio = self.audio.as_mut().unwrap();
        // Turn `x at beat(n)` one-shots into linear voices, mapping each beat
        // through the section tempo map so a clip after a tempo change lands at
        // the right wall-clock sample (sprint 568). With no tempo map the
        // timeline is linear at the song tempo, reproducing the old behaviour.
        audio.set_tempo_map(&timeline);
        let oneshot_end = audio.prepare_scheduled_oneshots_mapped(&timeline, song.tempo);
        // A song made entirely of placed clips has no pattern to size its
        // section. Only now do we know the last frame, including resampling
        // and tempo changes. Never move the boundary between two sections.
        if let ([Value::Section(section)], [span]) =
            (song.sections.as_slice(), named_sections.as_mut_slice())
        {
            let has_tracks = section.tracks.iter().any(|v| matches!(v, Value::Track(_)));
            if !has_tracks && section.duration.is_none() && oneshot_end > 0 {
                span.end_sample = oneshot_end;
                span.end_beat = match &beat_map {
                    Some(map) => map.beat_at_frame(oneshot_end),
                    None => oneshot_end as f64 * span.tempo / (60.0 * sample_rate),
                };
            }
        }
        audio.named_sections = named_sections;
        let last_event = audio
            .scheduler
            .last_event_time()
            .max(oneshot_end)
            .max(audition_last_event);
        let release_tail = (audio.config.sample_rate * 0.4) as u64;
        audio.song_duration_samples = Some(last_event + release_tail);
        audio.song_last_event_samples = Some(last_event);
        let globals = &self.globals;
        let declared = |name: &str| matches!(globals.get(name), Some(Value::Track(_) | Value::Bus(_)));
        audio.wire_followers(&declared).map_err(RuntimeError::new)?;
        Ok(Value::None)
    }

    fn audition_enabled(&self) -> bool {
        !self.audition_solo.is_empty() || !self.audition_mute.is_empty()
    }

    fn validate_audition(&self, song: &SongValue) -> Result<(), RuntimeError> {
        if !self.audition_enabled() {
            return Ok(());
        }
        let mut names = BTreeSet::new();
        for section in song.sections.iter() {
            let Value::Section(section) = section else { continue };
            for track in &section.tracks {
                let Value::Track(track) = track else { continue };
                names.extend(track.name.as_deref());
                names.extend(track.settings.group.as_deref());
            }
        }
        for (option, selectors) in [("--solo", &self.audition_solo), ("--mute", &self.audition_mute)] {
            for name in selectors {
                if !names.contains(name.as_str()) {
                    let available = if names.is_empty() {
                        "This song has no named tracks or groups.".to_owned()
                    } else {
                        format!(
                            "Choose from {}.",
                            names
                                .iter()
                                .map(|name| format!("`{name}`"))
                                .collect::<Vec<_>>()
                                .join(", ")
                        )
                    };
                    return Err(RuntimeError::new(format!(
                        "{option} could not find a track or group named `{name}`. {available}"
                    )));
                }
            }
        }
        Ok(())
    }

    fn audition_plays(&self, track: &TrackValue) -> bool {
        let matches = |names: &[String]| {
            names.iter().any(|name| {
                track.name.as_ref() == Some(name) || track.settings.group.as_ref() == Some(name)
            })
        };
        (self.audition_solo.is_empty() || matches(&self.audition_solo))
            && !matches(&self.audition_mute)
    }

    /// Schedule the section and return the latest note end among the tracks
    /// that audition filtering excluded.
    fn play_section(
        &mut self,
        section: &SectionValue,
        current_sample: &mut u64,
    ) -> Result<u64, RuntimeError> {
        // Save previous tempo and time signature so we can restore them after
        // this section finishes (each section is isolated).
        let prev_tempo = self.audio.as_ref().map(|a| a.tempo);
        let prev_time_sig = self.audio.as_ref().map(|a| a.time_sig);

        if let Some(tempo_val) = &section.tempo {
            if let Some(t) = tempo_val.as_float() {
                self.audio.as_mut().unwrap().set_tempo(t);
            }
        }

        if let Some((num, denom)) = section.time_sig {
            self.audio.as_mut().unwrap().set_time_signature(num, denom);
        }

        self.audio.as_mut().unwrap().clear_effects();

        let track_data: Vec<_> = section
            .tracks
            .iter()
            .filter_map(|track_val| match track_val {
                Value::Track(t) if self.track_plays(&t.settings) => Some(*t),
                _ => None,
            })
            .collect();

        // `section_start_sample` is the absolute sample position at which this
        // section begins.  All tracks in this section use this as their base.
        let section_start_sample = *current_sample;

        // Keep the length of tracks excluded by audition so that changing
        // the audition selection leaves later sections and clips in place.
        let mut max_sample_extent: u64 = 0;
        let mut audition_last_event = 0;
        for track in &track_data {
            let extent = if self.audition_plays(track) {
                self.play_track(track, section_start_sample)?
            } else if let Value::Pattern(pattern) = &track.pattern {
                let (extent, last_note) = self.schedule_pattern(pattern, section_start_sample, None)?;
                audition_last_event = audition_last_event.max(last_note);
                self.track_extent(track, section_start_sample, extent)
            } else {
                0
            };
            max_sample_extent = max_sample_extent.max(extent);
        }

        // Compute section duration in samples.  An explicit `section { duration:
        // … }` takes priority; otherwise we use the actual note span.
        let section_dur_samples = {
            let audio = self.audio.as_ref().unwrap();
            let explicit = section.duration.as_ref().and_then(|d| match audio.beat_map() {
                Some(_) => Self::musical_beats(d, audio.time_sig)
                    .map(|beats| audio.sample_after(section_start_sample, beats) - section_start_sample),
                None => None,
            });
            explicit
                .or_else(|| {
                    section
                        .duration
                        .as_ref()
                        .and_then(|d| d.duration_to_seconds(audio.tempo, audio.time_sig, audio.config.sample_rate))
                        .map(|s| (s * audio.config.sample_rate).round() as u64)
                })
                .unwrap_or_else(|| {
                    if max_sample_extent > section_start_sample {
                        max_sample_extent - section_start_sample
                    } else {
                        // Fallback: 4 bars.
                        audio.sample_after(section_start_sample, audio.time_sig.0 as f64 * 4.0) - section_start_sample
                    }
                })
        };

        *current_sample += section_dur_samples;

        // Restore previous tempo/time_sig so the next section starts from
        // the song-level settings, not this section's overrides.
        if let (Some(t), Some(audio)) = (prev_tempo, self.audio.as_mut()) {
            audio.set_tempo(t);
        }
        if let (Some(ts), Some(audio)) = (prev_time_sig, self.audio.as_mut()) {
            audio.set_time_signature(ts.0, ts.1);
        }

        Ok(audition_last_event)
    }

    /// Whether a track with `settings` plays: it is not muted, and its group
    /// is not muted. While anything is soloed, only a soloed track, a track
    /// of a soloed group and a solo safe track play. A solo overrides the
    /// mute of the track's group.
    fn track_plays(&self, settings: &super::value::TrackSettings) -> bool {
        if settings.mute {
            return false;
        }
        let group = settings.group.as_ref().and_then(|name| self.groups.get(name));
        let group_muted = group.is_some_and(|group| group.mute);
        if settings.solo_safe || !self.song_has_solo {
            return !group_muted;
        }
        settings.solo || group.is_some_and(|group| group.solo)
    }

    fn play_track(&mut self, track: &TrackValue, sample_offset: u64) -> Result<u64, RuntimeError> {
        // Register track with cloned effect processors
        let mut track_effect_processors: Vec<Box<dyn crate::audio::Processor>> = Vec::new();
        if let Some(Value::Signal(signal_id)) = track.effects.as_ref().filter(|_| !track.settings.bypass) {
            let tail = crate::audio::NodeId(signal_id.0);
            let chain = self.arrow_stages(tail.0);
            let what = format!("The effects of track `{}`", track.name.as_deref().unwrap_or("?"));
            self.check_effects_take_input(&chain, &what)?;
            self.check_whole_chain(tail, &chain, None, &what)?;
            track_effect_processors = self.audio.as_ref().unwrap().graph.clone_stages(&chain, None).ok_or_else(|| {
                RuntimeError::new(format!("{what} include an effect that cannot be copied onto the track."))
            })?;
        }
        let track_id = self.audio.as_mut().unwrap().register_track(track_effect_processors);
        if let Some(name) = track.name.as_deref() {
            self.audio.as_mut().unwrap().name_track(track_id, name);
        }
        if let Some(group) = track.settings.group.as_deref() {
            self.audio.as_mut().unwrap().set_track_group(track_id, group);
        }
        let gain = self.master_gain_for_track(track.name.as_deref());
        // A group's level scales the track's fader.
        let group_volume = track.settings.group.as_ref().and_then(|name| self.groups.get(name)).map(|group| group.volume);
        match &track.fader {
            Some(fader) if fader.has_curve() => {
                let gain = group_volume.map_or(gain, |level| gain * level as f32);
                self.audio.as_mut().unwrap().set_track_fader(track_id, gain, fader.clone());
            }
            Some(fader) => {
                let level = group_volume.map_or(fader.level_at(0.0), |level| (fader.level_at(0.0) as f64 * level) as f32);
                self.audio.as_mut().unwrap().set_track_volume(track_id, gain * level);
            }
            None => {
                let level = group_volume.map_or(1.0, |level| level as f32);
                self.audio.as_mut().unwrap().set_track_volume(track_id, gain * level);
            }
        }
        let pan = track.pan.unwrap_or(0.0) as f32;
        self.audio.as_mut().unwrap().set_track_pan(track_id, pan);

        let pattern = match &track.pattern {
            Value::Pattern(p) => *p,
            _ => return Ok(0),
        };

        // A kit written in place, `kit { … } plays beat`, builds its pads now.
        let track_name = track.name.as_deref().unwrap_or("?").to_string();
        if let Value::Kit(kit) = &track.instrument {
            let recipe = self.kit_recipe(kit, &track_name, Vec::new())?;
            self.apply_voice_recipe(recipe, track_id, &track_name)?;
        }

        let (synth_closure, mut synth_adsr, synth_pitch_env) = match &track.instrument {
            Value::Synth { closure, adsr, pitch_env, .. } => (Some(*closure), *adsr, *pitch_env),
            _ => (None, None, None),
        };

        // Drums have no clonable signal graph, so resolve either one voice or a
        // pitch-addressed kit before scheduling and route both through the same
        // VoiceManager + track/bus path.
        let mut resolved_drums = match &track.instrument {
            Value::DrumSynth { model } => Some(ResolvedDrums::Voice(*model)),
            Value::DrumKit { voices } => Some(ResolvedDrums::Kit(voices.clone())),
            _ => None,
        };
        if let Some(closure) = synth_closure {
            let setup = self.setup_synth_voices(closure, track_id, &track_name)?;
            if let Some(envelope) = setup.amp_envelope {
                synth_adsr = Some(envelope);
            }
            if let Some(drums) = setup.drums {
                resolved_drums = Some(drums);
            }
        }
        if resolved_drums.is_some() {
            // Drum tracks render in the VoiceManager and have no graph output
            // node, which a bus input or a send needs. When this drum track
            // feeds any bus, an InjectableNode becomes its graph source: the
            // engine writes the drum audio into it each block before
            // graph.process(), so the bus effects see the drums.
            let track_name = track.name.as_deref().unwrap_or("");
            let feeds_track = |routes: &HashMap<String, Vec<(String, f32)>>| {
                routes
                    .values()
                    .any(|routes| routes.iter().any(|(n, _)| n == track_name))
            };
            let is_bus_routed = feeds_track(&self.bus_track_routes)
                || feeds_track(&self.bus_track_sends)
                || self.followed.contains(track_name);
            if is_bus_routed {
                let audio = self.audio.as_mut().unwrap();
                let block_size = audio.config.block_size;
                let node_id =
                    audio
                        .graph
                        .add_node(Box::new(crate::audio::graph::InjectableNode::new(
                            block_size,
                        )));
                audio.set_track_injectable_node(track_id, node_id);
            }
        }

        // Wire this track into the buses it is an input of, and send copies
        // of it to the buses of its send() calls. This runs after
        // setup_synth_voices and the InjectableNode setup above, because both
        // need the track's graph output node.
        if let Some(track_name) = track.name.as_deref() {
            let inputs = Self::routes_of_track(&self.bus_track_routes, track_name);
            let sends = Self::routes_of_track(&self.bus_track_sends, track_name);
            let audio = self.audio.as_mut().unwrap();
            for (bus_name, level) in &inputs {
                audio.wire_track_to_bus(track_id, bus_name, *level);
            }
            for (bus_name, level) in &sends {
                audio.send_track_to_bus(track_id, bus_name, *level);
            }
        }

        let waveform = resolved_drums
            .as_ref()
            .and_then(|drums| drums.voice_for(36))
            .map(|voice| voice.waveform())
            .or(track.waveform)
            .unwrap_or(crate::audio::Waveform::Saw);
        let voice = TrackVoice {
            track_id,
            drums: resolved_drums,
            waveform,
            adsr: synth_adsr,
            pitch_env: synth_pitch_env,
        };
        let (extent, _) = self.schedule_pattern(&pattern, sample_offset, Some(&voice))?;
        Ok(self.track_extent(track, sample_offset, extent))
    }

    fn track_extent(&self, track: &TrackValue, sample_offset: u64, mut extent: u64) -> u64 {
        if let Some(ref dur_val) = track.duration {
            let audio = self.audio.as_ref().unwrap();
            let mapped = audio
                .beat_map()
                .and(Self::musical_beats(dur_val, audio.time_sig))
                .map(|beats| audio.sample_after(sample_offset, beats));
            let end_sample = mapped.or_else(|| {
                dur_val
                    .duration_to_seconds(audio.tempo, audio.time_sig, audio.config.sample_rate)
                    .map(|dur_secs| sample_offset + (dur_secs * audio.config.sample_rate).round() as u64)
            });
            if let Some(end_sample) = end_sample {
                extent = extent.max(end_sample);
            }
        }

        extent
    }

    /// Records `tempo <bpm> at <place>`. The place counts bars in the meter
    /// in force where the line is declared.
    fn tempo_change(&mut self, bpm: &Value, place: &Value) -> Result<Value, RuntimeError> {
        let bpm = bpm.as_float().filter(|bpm| *bpm > 0.0);
        let (_, time_sig, _) = self.envelope_timing_context();
        let beat = Self::musical_beats(place, time_sig).filter(|beat| *beat >= 0.0);
        let (Some(bpm), Some(beat)) = (bpm, beat) else {
            return Err(RuntimeError::new("A tempo change is written `tempo 98 at bar(8)`, with a tempo above 0."));
        };
        self.tempo_changes.push((beat, bpm));
        Ok(Value::None)
    }

    /// The beats of a length in bars or beats, in the meter `time_sig`.
    /// `None` for any other value, such as a length in seconds.
    fn musical_beats(value: &Value, time_sig: (u8, u8)) -> Option<f64> {
        match value {
            Value::Duration(DurationRepr::Beats(n)) => Some(*n),
            Value::Duration(DurationRepr::Bars(n)) => {
                Some(n * time_sig.0 as f64 * 4.0 / time_sig.1.max(1) as f64)
            }
            _ => None,
        }
    }

    /// The beat map of the song's `tempo … at bar(n)` lines, for a song that
    /// starts at `bpm`. `None` when the song has none.
    fn song_beat_map(&self, bpm: f64) -> Option<crate::audio::beat_map::BeatMap> {
        if self.tempo_changes.is_empty() {
            return None;
        }
        let sample_rate = self.audio.as_ref().map_or(44100.0, |audio| audio.config.sample_rate);
        Some(crate::audio::beat_map::BeatMap::new(sample_rate, bpm, &self.tempo_changes))
    }

    /// The seconds into the song where a curve point at `time` sounds. A point
    /// in bars or beats goes through the song's tempo changes. A point in
    /// seconds stays where it is.
    fn curve_point_seconds(&self, time: &Value, tempo: f64, time_sig: (u8, u8), sample_rate: f64) -> f64 {
        if let (Some(map), Some(beats)) = (self.song_beat_map(tempo), Self::musical_beats(time, time_sig)) {
            return map.seconds_at(beats);
        }
        time.as_float().or_else(|| time.duration_to_seconds(tempo, time_sig, sample_rate)).unwrap_or(0.0)
    }

    /// `pattern` with every note `delay` later, or earlier for a delay below
    /// 0. A note the delay would move before the start of the song starts at
    /// the start, and keeps the end it had.
    fn delay_notes(&mut self, pattern: &Value, delay: &Value, sign: &Value) -> Result<Value, RuntimeError> {
        let Value::Pattern(pattern) = pattern else {
            return Ok(pattern.clone());
        };
        let (_, time_sig, _) = self.envelope_timing_context();
        let Some(delay) = Self::musical_beats(delay, time_sig) else {
            return Err(RuntimeError::new("A track's delay is a length in bars or beats, such as `delay: 0.25beats`."));
        };
        let delay = delay * sign.as_float().unwrap_or(1.0).signum();
        let (tempo, sample_rate) = self.audio.as_ref().map_or((120.0, 44100.0), |a| (a.tempo, a.config.sample_rate));
        let elements = pattern
            .elements
            .iter()
            .filter_map(|event| {
                let mut event = event.clone();
                let (offset, duration) = match &mut event {
                    PatternEvent::Note { offset, duration, .. }
                    | PatternEvent::Chord { offset, duration, .. }
                    | PatternEvent::Rest { offset, duration } => (offset, duration),
                };
                let raw = *offset + delay;
                if raw < 0.0 {
                    let beats = Self::duration_value_to_beats(duration, tempo, time_sig, sample_rate).unwrap_or(0.0);
                    let kept = beats + raw;
                    if kept <= 1e-9 {
                        return None;
                    }
                    *duration = Value::Duration(DurationRepr::Beats(kept));
                }
                *offset = raw.max(0.0);
                Some(event)
            })
            .collect();
        Ok(Value::Pattern(self.heap.alloc(PatternValue { elements })))
    }

    /// The one pattern a track's clips play. Each clip is an object with
    /// `pattern`, `at` and `length`, and the settings that change the sound:
    ///
    /// - The clip's notes start at `at` and are cut at `length`. A note that
    ///   starts at or after the end is left out. A note that crosses the end
    ///   ends there.
    /// - `loop: true` repeats the pattern, its trailing rests included, until
    ///   the clip ends. `loop: 2bars` repeats every 2 bars.
    /// - `mute: true` plays nothing.
    /// - `transpose` moves each note by semitones, within MIDI 0 to 127.
    /// - `gain` (0 to 1) scales each note's velocity. `fade_in` and `fade_out`
    ///   scale it from 0 at the clip's start, and to 0 at its end, by the place
    ///   where the note starts.
    ///
    /// The pattern lasts until the end of the last clip.
    fn place_clips(&mut self, clips: &Value) -> Result<Value, RuntimeError> {
        const EPS: f64 = 1e-9;
        let (tempo, time_sig, sample_rate) = match &self.audio {
            Some(audio) => (audio.tempo, audio.time_sig, audio.config.sample_rate),
            None => (120.0, (4_u8, 4_u8), 44100.0_f64),
        };
        let beats = |value: &Value| Self::duration_value_to_beats(value, tempo, time_sig, sample_rate);
        let Value::Array(list) = clips else {
            return Err(RuntimeError::new("The clips of a track are a list in `[ ]`."));
        };
        let mut elements: Vec<PatternEvent> = Vec::new();
        let mut end = 0.0_f64;
        for clip in list.iter() {
            let Value::Object(fields) = clip else {
                return Err(RuntimeError::new("A clip is written `pattern at bar(n) for 4bars`."));
            };
            let Some(Value::Pattern(pattern)) = fields.get("pattern") else {
                return Err(RuntimeError::new("A clip plays a pattern."));
            };
            let at = fields.get("at").and_then(&beats).unwrap_or(0.0);
            let length = fields.get("length").and_then(&beats).unwrap_or(0.0);
            end = end.max(at + length);
            if fields.get("mute").and_then(Value::as_bool) == Some(true) {
                continue;
            }
            let pattern_length = |p: &PatternValue| {
                p.elements
                    .iter()
                    .map(|event| {
                        let (offset, duration) = match event {
                            PatternEvent::Note { offset, duration, .. }
                            | PatternEvent::Rest { offset, duration }
                            | PatternEvent::Chord { offset, duration, .. } => (*offset, duration),
                        };
                        offset + beats(duration).unwrap_or(0.0)
                    })
                    .fold(0.0_f64, f64::max)
            };
            let unit = match fields.get("loop") {
                Some(Value::Bool(true)) => Some(pattern_length(pattern)),
                Some(value @ Value::Duration(_)) => beats(value),
                _ => None,
            };
            let semitones = fields.get("transpose").and_then(Value::as_int).unwrap_or(0);
            let gain = match fields.get("gain") {
                Some(Value::Decibel(db)) => 10f64.powf(db / 20.0),
                Some(value) => value.as_float().unwrap_or(1.0),
                None => 1.0,
            }
            .clamp(0.0, 1.0);
            let fade_in = fields.get("fade_in").and_then(&beats).unwrap_or(0.0).max(0.0);
            let fade_out = fields.get("fade_out").and_then(&beats).unwrap_or(0.0).max(0.0);
            let fade_at = |start: f64| {
                let mut f = 1.0_f64;
                if fade_in > EPS && start < fade_in {
                    f *= (start / fade_in).clamp(0.0, 1.0);
                }
                if fade_out > EPS && length - start < fade_out {
                    f *= ((length - start) / fade_out).clamp(0.0, 1.0);
                }
                f
            };
            let shift = |pitch: &Value| match pitch {
                Value::Pitch { midi, cents } => {
                    Value::Pitch { midi: (*midi as i64 + semitones).clamp(0, 127) as u8, cents: *cents }
                }
                other => other.clone(),
            };
            let changes_velocity = gain < 1.0 || fade_in > EPS || fade_out > EPS;
            let velocity_at = |velocity: f64, start: f64| {
                if changes_velocity { (velocity * gain * fade_at(start)).clamp(0.0, 1.0) } else { velocity }
            };
            // One pass of the pattern, `copy` beats into the clip.
            let place = |copy: f64, out: &mut Vec<PatternEvent>| {
                for event in &pattern.elements {
                    let (offset, duration) = match event {
                        PatternEvent::Note { offset, duration, .. } | PatternEvent::Chord { offset, duration, .. } => {
                            (*offset, duration)
                        }
                        PatternEvent::Rest { .. } => continue,
                    };
                    let start = copy + offset.max(0.0);
                    if start >= length - EPS {
                        continue;
                    }
                    let note_beats = beats(duration).unwrap_or(0.0);
                    let cut = start + note_beats > length;
                    let kept = if cut { length - start } else { note_beats };
                    if kept <= EPS {
                        continue;
                    }
                    let duration =
                        if cut { Value::Duration(crate::vm::value::DurationRepr::Beats(kept)) } else { duration.clone() };
                    let offset = at + start;
                    out.push(match event {
                        PatternEvent::Note { pitch, velocity, pan, expression, .. } => PatternEvent::Note {
                            pitch: shift(pitch),
                            duration,
                            velocity: velocity_at(*velocity, start),
                            offset,
                            pan: *pan,
                            expression: expression.clone(),
                        },
                        PatternEvent::Chord { pitches, velocity, pan, expression, .. } => PatternEvent::Chord {
                            pitches: pitches.iter().map(&shift).collect(),
                            duration,
                            velocity: velocity_at(*velocity, start),
                            offset,
                            pan: *pan,
                            expression: expression.clone(),
                        },
                        PatternEvent::Rest { .. } => unreachable!("rests are skipped above"),
                    });
                }
            };
            match unit {
                Some(unit) if unit > EPS => {
                    let mut copy = 0usize;
                    while (copy as f64) * unit < length - EPS && copy < 100_000 {
                        place(copy as f64 * unit, &mut elements);
                        copy += 1;
                    }
                }
                Some(_) => {}
                None => place(0.0, &mut elements),
            }
        }
        elements.sort_by(|a, b| {
            let offset = |e: &PatternEvent| match e {
                PatternEvent::Note { offset, .. } | PatternEvent::Rest { offset, .. } | PatternEvent::Chord { offset, .. } => {
                    *offset
                }
            };
            offset(a).partial_cmp(&offset(b)).unwrap_or(std::cmp::Ordering::Equal)
        });
        if end > EPS {
            elements.push(PatternEvent::Rest {
                duration: Value::Duration(crate::vm::value::DurationRepr::Beats(end)),
                offset: 0.0,
            });
        }
        Ok(Value::Pattern(self.heap.alloc(PatternValue { elements })))
    }

    /// Total duration of a pattern in beats — the largest `offset + duration`
    /// across all its events. Used by `len(pattern)`.
    ///
    /// Tempo-dependent duration values (Seconds, Milliseconds) assume the
    /// codegen-standard 120 BPM here, matching `estimate_duration_beats_from_expr`
    /// in the compiler. For musical patterns this is rarely the case; bars
    /// and beats are honoured exactly.
    fn pattern_length_beats(pattern: &crate::vm::value::PatternValue) -> f64 {
        const ASSUMED_TEMPO: f64 = 120.0;
        const ASSUMED_TIME_SIG: (u8, u8) = (4, 4);
        let mut max_end = 0.0_f64;
        for event in &pattern.elements {
            let (offset, dur_value) = match event {
                crate::vm::value::PatternEvent::Note { offset, duration, .. } => (*offset, duration),
                crate::vm::value::PatternEvent::Rest { offset, duration } => (*offset, duration),
                crate::vm::value::PatternEvent::Chord { offset, duration, .. } => (*offset, duration),
            };
            let beats =
                // ASSUMED_TEMPO is 120 BPM — see `pattern_length_beats` doc comment.
                // DurationRepr::Samples would be unusual in a pattern length query,
                // but 44100.0 is a safe default here (only affects relative ordering,
                // not scheduling).
                Self::duration_value_to_beats(dur_value, ASSUMED_TEMPO, ASSUMED_TIME_SIG, 44100.0)
                    .unwrap_or(1.0);
            let end = offset + beats;
            if end > max_end {
                max_end = end;
            }
        }
        max_end
    }

    fn duration_value_to_beats(
        value: &Value,
        tempo: f64,
        time_sig: (u8, u8),
        sample_rate: f64,
    ) -> Option<f64> {
        match value {
            Value::Duration(repr) => {
                Some(repr.to_seconds(tempo, time_sig, sample_rate) * tempo / 60.0)
            }
            Value::Time { seconds } => Some(seconds * tempo / 60.0),
            // Musical notation (Tier 2.3): a bare number `:N` is a 1/N note.
            // `:4` = a quarter note = 1 beat, `:1` = whole note = 4 beats,
            // `:8` = 0.5 beats. So beats = 4/N. Guard N==0 (no div-by-zero /
            // infinite duration); raw beats are still available via `Nbeats`.
            Value::Float(f) if *f != 0.0 => Some(4.0 / *f),
            Value::Int(n) if *n != 0 => Some(4.0 / *n as f64),
            Value::Ratio { num, denom } if *denom != 0 => {
                // 1/4 = 1 beat, 1/8 = 0.5 beats, 1/2 = 2 beats.
                Some((*num as f64 / *denom as f64) * 4.0)
            }
            _ => None,
        }
    }

    /// Set up a track's voices from its synth closure.
    ///
    /// The synth's chain is split in two. The part up to and including its
    /// `adsr` stage runs once per note, in a voice pool. The stages after the
    /// `adsr` run once on the sum of the notes, as the first effects of the
    /// track, so they keep running after the notes end. Without an `adsr`
    /// stage, the summed part starts at the first `reverb` or `delay`. Every
    /// track builds its own copy, so a synth played by two tracks has two sets
    /// of effect state.
    ///
    /// A named single drum or kit has no graph output to clone. Return its
    /// recipe so the caller can schedule it through the VoiceManager while
    /// retaining the track's ordinary insert and bus path.
    fn setup_synth_voices(
        &mut self,
        closure: Gc<Closure>,
        track_id: u32,
        track_name: &str,
    ) -> Result<SynthSetup, RuntimeError> {
        let synth_name = closure.function.name.clone();
        let result = self.build_synth_body(closure, &synth_name)?;
        let recipe = self.voice_recipe(result, &synth_name)?;
        self.apply_voice_recipe(recipe, track_id, track_name)
    }

    /// Run a synth's body once and return what it builds: a drum, a kit, a
    /// sample or the last stage of a signal chain.
    fn build_synth_body(&mut self, closure: Gc<Closure>, synth_name: &str) -> Result<Value, RuntimeError> {
        // @pitch is a frequency that follows the note (`NotePitch`), so an
        // oscillator built from it retunes on every note. @velocity is a
        // per-note affine value (`0 + 1*velocity`), so an expression like
        // `500 + @velocity*4000` reaches the consuming native as a `NoteParam`
        // and is wired into the voice's per-note `set_param("velocity")`.
        self
            .call_closure_sync(
                closure,
                &[
                    Value::NotePitch { ratio: 1.0, offset_hz: 0.0 },
                    Value::Float(1.0),
                    Value::NoteParam { base: 0.0, vel: 1.0 },
                ],
            )
            .map_err(|error| {
                RuntimeError::new(format!(
                    "Synth `{synth_name}` could not be built. {}",
                    error.message
                ))
            })
    }

    /// Turn what a synth's body built into the parts that play it: the voices
    /// or drums that play each note, and the effects that run on their sum.
    /// `synth_name` names the synth in errors.
    fn voice_recipe(&mut self, result: Value, synth_name: &str) -> Result<VoiceRecipe, RuntimeError> {
        let synth_name = synth_name.to_string();

        // A named synth whose body is a bare drum generator (`synth s = kick()`)
        // evaluates to a DrumSynth. It has no signal-graph chain to clone into a
        // voice pool. Hand the drum params back so the caller routes it through
        // the VoiceManager drum path and wires it into any bus.
        if let Value::DrumSynth { model } = &result {
            return Ok(VoiceRecipe::Drums { drums: ResolvedDrums::Voice(*model), effects: Vec::new() });
        }
        if let Value::DrumKit { voices } = &result {
            return Ok(VoiceRecipe::Drums { drums: ResolvedDrums::Kit(voices.clone()), effects: Vec::new() });
        }
        if let Value::Kit(kit) = &result {
            return self.kit_recipe(kit, &synth_name, Vec::new());
        }

        // Sample-bodied instrument (`synth Vox = file("vox.wav") -> adsr(...)`,
        // or a warped `stretch(file(...), 1.5)` / `pitch(file(...), -3)`): the
        // body evaluates to a Sample. Each note retriggers the buffer in a
        // one-shot sampler voice, shaped by the voice ADSR and velocity. The
        // stages after the sample follow the same rule as a synth chain: up
        // to the adsr per note, after it on the sum of the notes.
        if let Value::Sample(sample) = &result {
            let inserts: Vec<crate::audio::NodeId> =
                sample.strip.inserts.iter().map(|id| crate::audio::NodeId(id.0)).collect();
            let (amp_envelope, split) = match sample.strip.envelope {
                Some((envelope, at)) => (Some(envelope), at.min(inserts.len())),
                None => (
                    None,
                    inserts
                        .iter()
                        .position(|id| self.summed_effect_nodes.contains(&id.0))
                        .unwrap_or(inserts.len()),
                ),
            };
            let data = sample.data.clone();
            self.check_summed_part(&synth_name, &inserts[split..])?;
            let audio = self.audio.as_mut().unwrap();
            let block_size = audio.config.block_size;
            let sample_rate = audio.config.sample_rate;
            let cannot_copy = || {
                RuntimeError::new(format!(
                    "Synth `{synth_name}` has an effect after its sample that cannot be copied for each note."
                ))
            };
            let mut template: Vec<Box<dyn crate::audio::Processor>> =
                vec![Box::new(crate::stdlib::OneShotSampler::new(data))];
            let per_note = if split > 0 { self.clone_sample_inserts(&inserts[..split]).ok_or_else(cannot_copy)? } else { Vec::new() };
            template.extend(per_note);
            let effects = if split < inserts.len() { self.clone_sample_inserts(&inserts[split..]).ok_or_else(cannot_copy)? } else { Vec::new() };
            let pool = crate::audio::SynthVoicePool::new(&template, crate::audio::synth_voice::POLY_VOICES, block_size, sample_rate);
            return Ok(VoiceRecipe::Voices { pool: pool.map(Box::new), envelope: amp_envelope, effects });
        }

        let Value::Signal(output_id) = result else {
            return Err(RuntimeError::new(format!(
                "Synth `{synth_name}` does not make a sound. Its body gives a {}. \
                 Start the body with a sound source such as saw(@pitch), kick() or file(\"take.wav\").",
                result.type_name()
            )));
        };
        let output_node = crate::audio::NodeId(output_id.0);

        let audio = self.audio.as_mut().unwrap();
        // Register control-rate nodes as named modulation sources
        let node_ids: Vec<_> = audio.graph.node_ids().collect();
        for node_id in node_ids {
            if let Some(node) = audio.graph.get_node(node_id) {
                if node.rate == crate::audio::graph::ProcessingRate::Control {
                    let name = node.processor.debug_name().to_lowercase();
                    if let Some(cloned) = node.processor.clone_processor() {
                        audio.register_mod_source(&name, cloned);
                    }
                }
            }
        }

        let chain = audio.graph.extract_chain(output_node);
        let first_input = audio.graph.node_inputs(chain[0]).and_then(|inputs| inputs.last().copied());
        self.check_whole_chain(output_node, &chain, first_input, &format!("Synth `{synth_name}`"))?;

        // A drum followed by effects (`kick() -> reverb(0.5)`): the drum plays
        // each hit, and every stage after it runs once on the track, so a
        // reverb or a delay rings out after the hit.
        // The arrows give the chain's first stage, which another input of
        // that stage, such as the modulation of `lpf_mod`, does not hide.
        let stages = self.arrow_stages(output_id.0);
        if let Some(drum) = stages.first().and_then(|head| self.drum_chain_heads.get(&head.0)).cloned() {
            if stages.iter().any(|id| self.amp_envelope_stages.contains_key(&id.0)) {
                return Err(RuntimeError::new(format!(
                    "Synth `{synth_name}` has an adsr stage after its drum. A drum has its own envelope. Remove the adsr stage."
                )));
            }
            self.check_summed_part(&synth_name, &stages)?;
            let audio = self.audio.as_mut().unwrap();
            let Some(effects) = audio.graph.clone_stages(&stages, None) else {
                return Err(RuntimeError::new(format!(
                    "Synth `{synth_name}` has an effect after its drum that cannot run on the track."
                )));
            };
            let drums = match drum {
                Value::DrumSynth { model } => ResolvedDrums::Voice(model),
                Value::DrumKit { voices } => ResolvedDrums::Kit(voices),
                Value::Kit(kit) => return self.kit_recipe(&kit, &synth_name, effects),
                _ => unreachable!("only drums are stored as chain heads"),
            };
            return Ok(VoiceRecipe::Drums { drums, effects });
        }

        let envelope_positions: Vec<usize> = chain
            .iter()
            .enumerate()
            .filter(|(_, id)| self.amp_envelope_stages.contains_key(&id.0))
            .map(|(i, _)| i)
            .collect();
        if envelope_positions.len() > 1 {
            return Err(RuntimeError::new(format!(
                "Synth `{synth_name}` has more than one adsr stage. Keep one."
            )));
        }
        let amp_envelope = envelope_positions
            .first()
            .and_then(|&i| self.amp_envelope_stages.get(&chain[i].0).copied());
        // `per_note` ends before the `adsr` stage itself: the voice applies the
        // envelope, so its marker node is not copied.
        let (per_note, summed) = match envelope_positions.first() {
            Some(&i) => (&chain[..i], &chain[i + 1..]),
            None => {
                let split = chain
                    .iter()
                    .position(|id| self.summed_effect_nodes.contains(&id.0))
                    .unwrap_or(chain.len());
                (&chain[..split], &chain[split..])
            }
        };
        if per_note.is_empty() {
            return Err(RuntimeError::new(format!(
                "Synth `{synth_name}` has no sound source before its adsr, reverb or delay stage. \
                 Start the chain with an oscillator such as saw(@pitch)."
            )));
        }

        self.check_summed_part(&synth_name, summed)?;
        let audio = self.audio.as_mut().unwrap();
        let block_size = audio.config.block_size;
        let sample_rate = audio.config.sample_rate;
        let pool = audio
            .graph
            .clone_chain_processors(per_note)
            .and_then(|template| {
                crate::audio::SynthVoicePool::new(&template, crate::audio::synth_voice::POLY_VOICES, block_size, sample_rate)
            });
        match pool {
            Some(pool) => {
                let effects = if summed.is_empty() {
                    Vec::new()
                } else {
                    audio.graph.clone_chain_processors(summed).ok_or_else(|| {
                        RuntimeError::new(format!(
                            "Synth `{synth_name}` has an effect after its adsr stage that cannot run on the track."
                        ))
                    })?
                };
                Ok(VoiceRecipe::Voices { pool: Some(Box::new(pool)), envelope: amp_envelope, effects })
            }
            // A chain with a processor that cannot be copied per voice plays
            // its graph output directly on the track, all stages included.
            None => Ok(VoiceRecipe::Graph(output_node)),
        }
    }

    /// Give a track the parts of `recipe`. The effects of the recipe come
    /// before the track's own effects.
    fn apply_voice_recipe(&mut self, recipe: VoiceRecipe, track_id: u32, track_name: &str) -> Result<SynthSetup, RuntimeError> {
        let audio = self.audio.as_mut().unwrap();
        match recipe {
            VoiceRecipe::Drums { drums, effects } => {
                if !effects.is_empty() {
                    audio.prepend_track_effects(track_id, effects);
                }
                Ok(SynthSetup { drums: Some(drums), amp_envelope: None })
            }
            VoiceRecipe::Voices { pool, envelope, effects } => {
                if !effects.is_empty() {
                    audio.prepend_track_effects(track_id, effects);
                }
                if let Some(pool) = pool {
                    audio.set_track_synth_voices(track_id, *pool);
                }
                Ok(SynthSetup { drums: None, amp_envelope: envelope })
            }
            VoiceRecipe::Graph(output_node) => {
                audio.set_track_synth_output(track_id, output_node);
                Ok(SynthSetup::default())
            }
            VoiceRecipe::Kit { pads, effects } => {
                if !effects.is_empty() {
                    audio.prepend_track_effects(track_id, effects);
                }
                let block_size = audio.config.block_size;
                let mut kit = crate::audio::kit::KitNode::new(pads, block_size);
                let taps = self.tap_kit_pads(&mut kit, track_name)?;
                let audio = self.audio.as_mut().unwrap();
                if let Some(kit_node) = audio.set_track_kit(track_id, kit) {
                    for tap in taps {
                        audio.graph.connect(kit_node, tap);
                    }
                }
                Ok(SynthSetup::default())
            }
        }
    }

    /// Build the pads of `kit`. Each pad's sound becomes its own voices or
    /// drum, with the stages after its envelope run on the pad. `effects`
    /// run on the sum of the kit, as the first effects of the track.
    fn kit_recipe(
        &mut self,
        kit: &super::value::KitValue,
        synth_name: &str,
        effects: Vec<Box<dyn crate::audio::Processor>>,
    ) -> Result<VoiceRecipe, RuntimeError> {
        let block_size = self.audio.as_ref().unwrap().config.block_size;
        let mut pads = Vec::with_capacity(kit.pads.len());
        for (pitch, pad) in &kit.pads {
            let label = match &pad.name {
                Some(name) => format!("{synth_name}` pad `{name}"),
                None => format!("{synth_name}` pad `{}", crate::drums::pitch_name(*pitch)),
            };
            let mut sound = pad.sound.clone();
            // A pad can hold a named synth. Its body is built for this pad.
            if let Value::Synth { closure, .. } = &sound {
                sound = self.build_synth_body(*closure, &label)?;
            }
            // A bare audio file has no envelope, so a hit plays the whole file.
            let one_shot = matches!(&sound, Value::Sample(sample) if sample.strip.envelope.is_none());
            let (sound, pad_effects) = match self.voice_recipe(sound, &label)? {
                VoiceRecipe::Drums { drums: ResolvedDrums::Voice(model), effects } => {
                    (crate::audio::kit::PadSound::Drum { model }, effects)
                }
                VoiceRecipe::Voices { pool: Some(pool), envelope, effects } => {
                    // A one-shot plays at the file's own level from its first
                    // sample: no attack, no decay.
                    let envelope = if one_shot { Some((0.0, 0.0, 1.0, 0.0)) } else { envelope };
                    (crate::audio::kit::PadSound::Voices { pool: *pool, envelope, one_shot }, effects)
                }
                VoiceRecipe::Drums { .. } | VoiceRecipe::Kit { .. } => {
                    return Err(RuntimeError::new(format!(
                        "Synth `{label}` holds a kit. A pad holds one sound, such as kick() or saw(@pitch)."
                    )));
                }
                VoiceRecipe::Voices { pool: None, .. } | VoiceRecipe::Graph(_) => {
                    return Err(RuntimeError::new(format!(
                        "Synth `{label}` has a stage that cannot be copied for each hit."
                    )));
                }
            };
            let gain = if pad.level_db.is_finite() { 10f64.powf(pad.level_db / 20.0) as f32 } else { 0.0 };
            // A voice plays its sound at 0.3 of the note's velocity, and a pad
            // in the centre sends √½ of it to each side. A one-shot makes up
            // for both, so a hit at full velocity plays the file at the
            // file's own level.
            let gain = if one_shot { gain / (0.3 * std::f32::consts::FRAC_1_SQRT_2) } else { gain };
            pads.push(crate::audio::kit::KitPad::new(
                *pitch,
                pad.note.unwrap_or(*pitch),
                gain,
                pad.pan as f32,
                sound,
                crate::audio::stereo::StereoChain::new(pad_effects, block_size),
            ));
        }
        Ok(VoiceRecipe::Kit { pads, effects })
    }

    fn note_expression_from_object(obj: &HashMap<String, Value>) -> NoteExpression {
        let number = |key: &str| obj.get(key).and_then(Value::as_float).map(|v| v as f32);
        let curve = |key: &str| match number(key).unwrap_or(0.0).round() as i32 {
            1 => NoteExpressionCurve::EaseIn,
            2 => NoteExpressionCurve::EaseOut,
            3 => NoteExpressionCurve::EaseInOut,
            _ => NoteExpressionCurve::Linear,
        };
        let range = |prefix: &str| {
            Some(
                NoteExpressionRange {
                    from: number(&format!("{prefix}_from"))?,
                    to: number(&format!("{prefix}_to"))?,
                    curve: curve(&format!("{prefix}_curve")),
                    ..Default::default()
                }
                .with_points(
                    (0..number(&format!("{prefix}_point_count")).unwrap_or(0.0) as usize)
                        .filter_map(|i| {
                            Some(NoteExpressionPoint {
                                position: number(&format!("{prefix}_point_{i}_position"))?,
                                value: number(&format!("{prefix}_point_{i}_value"))?,
                            })
                        })
                        .collect(),
                ),
            )
        };
        let periodic = |prefix: &str| {
            let depth = range(prefix)?;
            let rate = number(&format!("{prefix}_rate_beats"))
                .map(NoteExpressionRate::Beats)
                .or_else(|| number(&format!("{prefix}_rate_hz")).map(NoteExpressionRate::Hertz))
                .unwrap_or_default();
            Some(PeriodicNoteExpression { rate, depth })
        };

        NoteExpression {
            bend: range("bend"),
            vibrato: periodic("vibrato"),
            tremolo: periodic("tremolo"),
            duration_samples: 0,
            tempo_bpm: 0.0,
        }
    }

    /// Schedule all events in `pattern` starting at `sample_offset` (an
    /// absolute sample position) when a voice is provided. Returns the
    /// pattern extent (including rests) and the latest skipped note end.
    fn schedule_pattern(
        &mut self,
        pattern: &PatternValue,
        sample_offset: u64,
        voice: Option<&TrackVoice>,
    ) -> Result<(u64, u64), RuntimeError> {
        let audio = self.audio.as_mut()
            .ok_or_else(|| RuntimeError::new("no audio engine"))?;

        let mut max_sample_extent: u64 = 0;
        let mut last_note = 0;
        for event in &pattern.elements {
            // A rest plays nothing, but its end counts toward the length of
            // the section, so a section that ends in rests keeps its length.
            let (pitches, duration, offset, played) = match event {
                PatternEvent::Note { pitch, duration, velocity, offset, pan, expression } => {
                    (std::slice::from_ref(pitch), duration, *offset, Some((*velocity, *pan, expression)))
                }
                PatternEvent::Chord { pitches, duration, velocity, offset, pan, expression } => {
                    (pitches.as_slice(), duration, *offset, Some((*velocity, *pan, expression)))
                }
                PatternEvent::Rest { duration, offset } => (&[][..], duration, *offset, None),
            };

            // The offset within the section uses the section's own tempo.
            let dur_beats = Self::duration_value_to_beats(duration, audio.tempo, audio.time_sig, audio.config.sample_rate)
                .unwrap_or(1.0);
            let start = audio.sample_after(sample_offset, offset);
            let end = audio.sample_after(start, dur_beats);
            max_sample_extent = max_sample_extent.max(end);

            let Some((velocity, pan, expression)) = played else { continue };
            let Some(voice) = voice else {
                if !pitches.is_empty() {
                    last_note = last_note.max(end);
                }
                continue;
            };
            let pan = pan.map(|p| p as f32);
            for pitch in pitches {
                let midi = midi_of(pitch);
                match &voice.drums {
                    Some(drums) => {
                        if let Some(drum) = drums.voice_for(midi) {
                            audio.schedule_drum_note(
                                midi,
                                velocity,
                                start,
                                end - start,
                                drum,
                                Some(voice.track_id),
                                pan,
                                expression.clone(),
                            );
                        }
                    }
                    None => {
                        audio.schedule_note_expressive(
                            midi,
                            velocity,
                            start,
                            end - start,
                            voice.waveform,
                            voice.adsr,
                            Some(voice.track_id),
                            voice.pitch_env,
                            pan,
                            expression.clone(),
                        );
                    }
                }
            }
        }

        Ok((max_sample_extent, last_note))
    }

    /// Run a compiled chunk.
    pub fn run(&mut self, chunk: &Chunk) -> Result<Value, RuntimeError> {
        self.audition_found_song = false;
        // Create a main function from the chunk
        let function = Function {
            chunk: chunk.clone(),
            name: "<main>".to_string(),
            arity: 0,
            min_arity: 0,
            defaults: Vec::new(),
            upvalue_count: 0,
            is_variadic: false,
        };
        let func_gc = self.heap.alloc(function);
        let closure = Closure::new(func_gc);
        let closure_gc = self.heap.alloc(closure);

        let saved_frames_len = self.frames.len();
        let saved_stack_len = self.stack.len();
        self.closures.push(closure_gc);
        self.stack.push(Value::Closure(closure_gc));
        self.frames.push(CallFrame::new(0, 0));

        match self.dispatch() {
            Ok(_) if self.audition_enabled() && !self.audition_found_song => {
                Err(RuntimeError::new("--solo and --mute require a song played with play()."))
            }
            Ok(v) => Ok(v),
            Err(mut err) => {
                // Enrich the error with line number and stack trace using the
                // call-frame state left intact at the point of failure.
                //
                // Every RuntimeError::new() call site in dispatch() produces an
                // error without a line number (there are ~134 of them and adding
                // `.with_line()` at each site is impractical).  Recovering it
                // here — once, at the outermost boundary — is cleaner and covers
                // all sites with a single change.
                if err.line.is_none() {
                    // The failing frame's IP has already been advanced past the
                    // opcode that failed (frame.ip += 1 happens before the match),
                    // so the failing instruction is at ip - 1.
                    err.line = self.frames.last().and_then(|frame| {
                        self.closures
                            .get(frame.closure_idx)
                            .and_then(|c| {
                                c.function.chunk.lines
                                    .get(frame.ip.saturating_sub(1))
                                    .copied()
                            })
                    });
                }

                // Build a stack trace from innermost (top) to outermost.
                if err.stack_trace.is_empty() {
                    for frame in self.frames.iter().rev() {
                        if let Some(closure) = self.closures.get(frame.closure_idx) {
                            let line = closure.function.chunk.lines
                                .get(frame.ip.saturating_sub(1))
                                .copied()
                                .unwrap_or(0);
                            err.stack_trace.push(format!(
                                "{} (line {})",
                                closure.function.name,
                                line
                            ));
                        }
                    }
                }

                // Leave the VM as it was before the run. A closure made
                // during the run keeps the values of the locals it captured.
                self.close_upvalues(saved_stack_len);
                self.frames.truncate(saved_frames_len);
                self.stack.truncate(saved_stack_len);

                Err(err)
            }
        }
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

            let op = OpCode::try_from(chunk.code[frame.ip])
                .map_err(|b| RuntimeError::new(format!("invalid opcode: {}", b)))?;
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

                OpCode::Slide => {
                    // Slide(N): pop the top-of-stack (the block result), discard
                    // the N local-variable slots immediately below it, then push
                    // the result back.  This lets block codegen clean up scope
                    // locals while preserving the block's computed result value.
                    let n = chunk.code[frame.ip] as usize;
                    frame.ip += 1;
                    let result = self.stack.pop();
                    let new_len = self.stack.len().saturating_sub(n);
                    self.stack.truncate(new_len);
                    self.stack.push(result);
                }

                OpCode::CloseUpvalue => {
                    // CloseUpvalue(M): close all open upvalues whose stack slot is
                    // >= (stack.len() - M).  Does NOT modify the stack; just copies
                    // live values into the upvalue structs so they survive the
                    // upcoming Slide/Pop that will remove those slots.
                    let m = chunk.code[frame.ip] as usize;
                    frame.ip += 1;
                    let first = self.stack.len().saturating_sub(m);
                    self.close_upvalues(first);
                }

                OpCode::ReserveLocals => {
                    let count = chunk.code[frame.ip] as usize;
                    frame.ip += 1;
                    for _ in 0..count {
                        self.stack.push(Value::None);
                    }
                }

                OpCode::CloseLocals => {
                    let slot = chunk.code[frame.ip] as usize;
                    frame.ip += 1;
                    let first = frame.bp + slot;
                    self.close_upvalues(first);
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
                    let value = match &*upvalue.borrow() {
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
                    // Determine whether the upvalue is open (and get its slot)
                    // under a *temporary* immutable borrow, then drop it before
                    // potentially taking a mutable borrow.  Holding both at once
                    // would cause a RefCell panic.
                    let open_slot = match &*upvalue.borrow() {
                        Upvalue::Open(slot) => Some(*slot),
                        Upvalue::Closed(_) => None,
                    };
                    match open_slot {
                        Some(slot) => self.stack.set(slot, value),
                        None => *upvalue.borrow_mut() = Upvalue::Closed(value),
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

                OpCode::GetNative => {
                    let idx = chunk.read_u16(frame.ip);
                    frame.ip += 2;
                    let name = match &chunk.constants[idx as usize] {
                        Value::String(s) => s.clone(),
                        _ => return Err(RuntimeError::new("invalid global name")),
                    };
                    if let Some(native) = self.natives.get(&*name) {
                        self.stack.push(Value::NativeFunction(*native));
                    } else if let Some(value) = self.globals.get(&name) {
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
                    let mut value = self.stack.pop();
                    if let Value::Track(track) = &value {
                        if track.name.as_deref() != Some(name.as_str()) {
                            let mut cloned = (**track).clone();
                            cloned.name = Some(name.clone());
                            value = Value::Track(self.heap.alloc(cloned));
                        }
                    } else if let Value::Section(sec) = &value {
                        if sec.name.as_deref() != Some(name.as_str()) {
                            let mut cloned = (**sec).clone();
                            cloned.name = Some(name.clone());
                            value = Value::Section(self.heap.alloc(cloned));
                        }
                    }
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

                OpCode::Add => {
                    // Peek at stack to check for Track+Track (parallel composition)
                    // before using binary_op, since we need heap access for arrays.
                    let b = self.stack.pop();
                    let a = self.stack.pop();
                    let result = match (&a, &b) {
                        (a, b) if Self::is_note_pitch_operand(a, b) => {
                            Self::note_pitch_arithmetic('+', a, b)?
                        }
                        // Track + Track -> Array (parallel composition in sections)
                        (Value::Track(_), Value::Track(_)) => {
                            let arr = vec![a.clone(), b.clone()];
                            Value::Array(self.heap.alloc(arr))
                        }
                        // Array + Track -> Append
                        (Value::Array(arr), Value::Track(_)) => {
                            let mut new_arr = (**arr).clone();
                            new_arr.push(b.clone());
                            Value::Array(self.heap.alloc(new_arr))
                        }
                        // Track + Array -> Prepend
                        (Value::Track(_), Value::Array(arr)) => {
                            let mut new_arr = vec![a.clone()];
                            new_arr.extend((**arr).clone());
                            Value::Array(self.heap.alloc(new_arr))
                        }
                        // Array + Array -> Concatenate
                        (Value::Array(arr1), Value::Array(arr2)) => {
                            let mut new_arr = (**arr1).clone();
                            new_arr.extend((**arr2).clone());
                            Value::Array(self.heap.alloc(new_arr))
                        }
                        // Per-note affine params: `base + vel*velocity`. Addition
                        // shifts the base, keeps the velocity coefficient(s).
                        (a, b) if a.is_note_param() || b.is_note_param() => {
                            match (a.as_affine(), b.as_affine()) {
                                (Some((ab, av)), Some((bb, bv))) => {
                                    Value::from_affine(ab + bb, av + bv)
                                }
                                _ => {
                                    return Err(RuntimeError::new(format!(
                                        "cannot add {} and {}",
                                        a.type_name(),
                                        b.type_name()
                                    )))
                                }
                            }
                        }
                        // Numeric and other types
                        (Value::Int(x), Value::Int(y)) => Value::Int(*x + *y),
                        (Value::Float(x), Value::Float(y)) => Value::Float(*x + *y),
                        (Value::Int(x), Value::Float(y)) => Value::Float(*x as f64 + *y),
                        (Value::Float(x), Value::Int(y)) => Value::Float(*x + *y as f64),
                        (Value::String(x), Value::String(y)) => {
                            Value::String(Rc::from(format!("{}{}", x, y)))
                        }
                        (Value::Pitch { midi, cents }, Value::Int(n)) => Value::Pitch {
                            midi: (*midi as i64 + *n).clamp(0, 127) as u8,
                            cents: *cents,
                        },
                        (Value::Duration(d1), Value::Duration(d2)) => {
                            // 44100.0 is safe here: both durations become Seconds so
                            // the sample_rate only matters for DurationRepr::Samples,
                            // which is unusual in arithmetic context.
                            let s1 = d1.to_seconds(120.0, (4, 4), 44100.0);
                            let s2 = d2.to_seconds(120.0, (4, 4), 44100.0);
                            Value::Duration(DurationRepr::Seconds(s1 + s2))
                        }
                        _ => {
                            return Err(RuntimeError::new(format!(
                                "cannot add {} and {}",
                                a.type_name(),
                                b.type_name()
                            )))
                        }
                    };
                    self.stack.push(result);
                }

                OpCode::Sub => self.binary_op(|a, b| match (a, b) {
                    (a, b) if Self::is_note_pitch_operand(a, b) => {
                        Self::note_pitch_arithmetic('-', a, b)
                    }
                    (a, b) if a.is_note_param() || b.is_note_param() => {
                        match (a.as_affine(), b.as_affine()) {
                            (Some((ab, av)), Some((bb, bv))) => {
                                Ok(Value::from_affine(ab - bb, av - bv))
                            }
                            _ => Err(RuntimeError::new(format!(
                                "cannot subtract {} and {}", a.type_name(), b.type_name()
                            ))),
                        }
                    }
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

                // `signal * adsr(...)` places the envelope after the signal,
                // the same as `signal -> adsr(...)`.
                OpCode::Mul
                    if Self::is_envelope_stage(&self.amp_envelope_stages, self.stack.peek_at(0))
                        || Self::is_envelope_stage(&self.amp_envelope_stages, self.stack.peek_at(1)) =>
                {
                    let b = self.stack.pop();
                    let a = self.stack.pop();
                    match (&a, &b) {
                        (Value::Signal(x), Value::Signal(y)) => {
                            let (from, to) = if Self::is_envelope_stage(&self.amp_envelope_stages, &b) {
                                (x.0, y.0)
                            } else {
                                (y.0, x.0)
                            };
                            let tail = self.connect_stage(from, to)?;
                            self.stack.push(Value::Signal(SignalId(tail)));
                        }
                        _ => {
                            return Err(RuntimeError::new(format!(
                                "An adsr or ar envelope can only multiply a signal. It got {} * {}.",
                                a.type_name(),
                                b.type_name()
                            )))
                        }
                    }
                }

                OpCode::Mul => self.binary_op(|a, b| match (a, b) {
                    (a, b) if Self::is_note_pitch_operand(a, b) => {
                        Self::note_pitch_arithmetic('*', a, b)
                    }
                    (a, b) if a.is_note_param() || b.is_note_param() => {
                        match (a.as_affine(), b.as_affine()) {
                            (Some((ab, av)), Some((bb, bv))) => {
                                if av != 0.0 && bv != 0.0 {
                                    // Nonlinear (velocity·velocity): the affine form
                                    // can't represent it. Collapse to the value at
                                    // full velocity (documented limit — see sprint 580).
                                    Ok(Value::Float((ab + av) * (bb + bv)))
                                } else if bv == 0.0 {
                                    Ok(Value::from_affine(ab * bb, av * bb))
                                } else {
                                    Ok(Value::from_affine(ab * bb, bv * ab))
                                }
                            }
                            _ => Err(RuntimeError::new(format!(
                                "cannot multiply {} and {}", a.type_name(), b.type_name()
                            ))),
                        }
                    }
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
                    (a, b) if Self::is_note_pitch_operand(a, b) => {
                        Self::note_pitch_arithmetic('/', a, b)
                    }
                    (a, b) if a.is_note_param() || b.is_note_param() => {
                        match (a.as_affine(), b.as_affine()) {
                            (Some((ab, av)), Some((bb, bv))) => {
                                if bv != 0.0 {
                                    // Division by a velocity-dependent value is
                                    // nonlinear; collapse at full velocity (limit).
                                    Ok(Value::Float((ab + av) / (bb + bv)))
                                } else if bb == 0.0 {
                                    Err(RuntimeError::new("division by zero"))
                                } else {
                                    Ok(Value::from_affine(ab / bb, av / bb))
                                }
                            }
                            _ => Err(RuntimeError::new(format!(
                                "cannot divide {} and {}", a.type_name(), b.type_name()
                            ))),
                        }
                    }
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
                        Value::Frequency(hz) => Value::Frequency(-hz),
                        Value::Decibel(d) => Value::Decibel(-d),
                        Value::NoteParam { base, vel } => Value::NoteParam { base: -base, vel: -vel },
                        Value::NotePitch { ratio, offset_hz } => Value::NotePitch { ratio: -ratio, offset_hz: -offset_hz },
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

                OpCode::JumpIfNone => {
                    let offset = chunk.read_u16(frame.ip) as i16;
                    frame.ip += 2;
                    if matches!(self.stack.peek(), Value::None) {
                        frame.ip = (frame.ip as isize + offset as isize - 2) as usize;
                    }
                }

                OpCode::Loop => {
                    let offset = chunk.read_u16(frame.ip);
                    frame.ip -= offset as usize;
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

                    // If call_closure_sync set a return depth, stop here
                    // instead of continuing into the caller's frame.
                    if let Some(depth) = self.return_depth {
                        if self.frames.len() <= depth {
                            self.close_upvalues(frame.bp);
                            self.stack.truncate(frame.bp);
                            return Ok(result);
                        }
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
                            // The left side feeds the first stage of the right
                            // side's chain, and the arrow's value is the
                            // chain's last stage.
                            let tail = self.connect_stage(from_id.0, to_id.0)?;
                            self.stack.push(Value::Signal(SignalId(tail)));
                        }
                        // A drum has its own envelope, so an `adsr` or `ar`
                        // stage after it is an error.
                        (Value::DrumSynth { .. } | Value::DrumKit { .. } | Value::Kit(_), Value::Signal(_))
                            if self.amp_envelope_of(&right).is_some() =>
                        {
                            return Err(RuntimeError::new(format!(
                                "An adsr stage cannot follow {}. A drum has its own envelope. Remove the adsr stage.",
                                drum_description(&left)
                            )));
                        }
                        // Effects after a drum: the drum heads a chain whose
                        // stages run on the drum's track.
                        (Value::DrumSynth { .. } | Value::DrumKit { .. } | Value::Kit(_), Value::Signal(head)) => {
                            self.chain_head(head.0)?;
                            // The drum heads its own copy of the chain.
                            let tail = self.copy_chain(head.0).unwrap_or(head.0);
                            let first = self.chain_head(tail)?;
                            self.drum_chain_heads.insert(first, left.clone());
                            self.stack.push(Value::Signal(SignalId(tail)));
                        }
                        // A chain after a sample: each stage becomes an
                        // insert of the sample, in order, however the chain
                        // was made. An `adsr` or `ar` stage sets the envelope
                        // of a synth built on the sample. The inserts before
                        // it run per note, the ones after it on the sum of the
                        // notes.
                        (Value::Sample(sample), Value::Signal(node_id)) => {
                            let mut new_sample = (**sample).clone();
                            // The sample lists the chain's stages. Each clip
                            // or note copies them when it is built, so a chain
                            // listed twice runs twice.
                            for stage in self.chain_stages(node_id.0)? {
                                match self.amp_envelope_stages.get(&stage).copied() {
                                    Some(_) if new_sample.strip.envelope.is_some() => {
                                        return Err(RuntimeError::new(
                                            "A sample has more than one adsr stage after it. Keep one.",
                                        ));
                                    }
                                    Some(envelope) => {
                                        new_sample.strip.envelope = Some((envelope, new_sample.strip.inserts.len()));
                                    }
                                    None => new_sample.strip.inserts.push(SignalId(stage)),
                                }
                            }
                            self.stack.push(Value::Sample(self.heap.alloc(new_sample)));
                        }
                        (_, Value::Signal(_)) if self.amp_envelope_of(&right).is_some() => {
                            self.stack.push(left);
                        }
                        // Track |> Transform
                        (Value::Track(track), Value::Object(transform_obj)) => {
                            if let Some(Value::String(transform_type)) = transform_obj.get("__transform__") {
                                let result = self.apply_track_transform(*track, transform_obj, transform_type)?;
                                self.stack.push(result);
                            } else {
                                // Not a transform object, just push left
                                self.stack.push(left);
                            }
                        }
                        // Track |> fader(…) — the track's level after its effects.
                        (Value::Track(track), Value::Signal(sid))
                            if self.fader_at(*sid).is_some() =>
                        {
                            let mut new_track = (**track).clone();
                            new_track.fader = self.fader_at(*sid);
                            self.stack.push(Value::Track(self.heap.alloc(new_track)));
                        }
                        // Pattern |> Transform
                        (Value::Pattern(pattern), Value::Object(transform_obj)) => {
                            if let Some(Value::String(transform_type)) = transform_obj.get("__transform__") {
                                let result = self.apply_pattern_transform(*pattern, transform_obj, transform_type)?;
                                self.stack.push(result);
                            } else {
                                // Not a transform object, just push left
                                self.stack.push(left);
                            }
                        }
                        // Pattern |> Closure (call closure with pattern as argument)
                        (Value::Pattern(_), Value::Closure(closure)) => {
                            // Push pattern, then call closure
                            self.stack.push(left);
                            self.stack.push(Value::Closure(*closure));
                            self.call_value(1)?;
                        }
                        // Pattern |> NativeFunction
                        //
                        // Two cases:
                        //  1. The native is a zero-argument transform factory (e.g.
                        //     `reverse`) — it returns a transform Object; apply it.
                        //  2. The native takes the pattern as its argument (generic
                        //     call-with-pattern semantics) — push the result directly.
                        (Value::Pattern(pattern), Value::NativeFunction(native)) => {
                            // Call with 0 args first (transform factory style).
                            // If arity allows it and the result is a transform object,
                            // apply the transform to the pattern.
                            let try_factory = native.min_arity == 0;
                            let result = if try_factory {
                                self.call_native(native, &[])?
                            } else {
                                self.call_native(native, std::slice::from_ref(&left))?
                            };

                            if try_factory {
                                if let Value::Object(ref transform_obj) = result {
                                    if let Some(Value::String(transform_type)) = transform_obj.get("__transform__") {
                                        let applied = self.apply_pattern_transform(
                                            *pattern,
                                            transform_obj,
                                            transform_type,
                                        )?;
                                        self.stack.push(applied);
                                        continue;
                                    }
                                }
                                // Not a transform object — push the raw result.
                                self.stack.push(result);
                            } else {
                                self.stack.push(result);
                            }
                        }
                        // Sample |> volume/pan Transform — accumulate a per-clip
                        // channel strip on the sample so a later `at beat(n)`
                        // one-shot placement is routed through it (its owning
                        // track's volume + pan). Non-strip transform objects
                        // (e.g. a stray pattern transform) leave the sample
                        // untouched. See DAW sprint 565.
                        (Value::Sample(sample), Value::Object(transform_obj)) => {
                            let mut new_sample = (**sample).clone();
                            match transform_obj.get("__transform__") {
                                Some(Value::String(t)) if &**t == "volume" => {
                                    if let Some(level) =
                                        transform_obj.get("level").and_then(Value::as_float)
                                    {
                                        new_sample.strip.volume *= level as f32;
                                    }
                                }
                                Some(Value::String(t)) if &**t == "pan" => {
                                    if let Some(pos) =
                                        transform_obj.get("position").and_then(Value::as_float)
                                    {
                                        new_sample.strip.pan = (pos as f32).clamp(-1.0, 1.0);
                                    }
                                }
                                _ => {}
                            }
                            self.stack.push(Value::Sample(self.heap.alloc(new_sample)));
                        }
                        // General function application: value |> fn → fn(value)
                        (_, Value::Closure(_)) => {
                            self.stack.push(right); // callee first
                            self.stack.push(left);  // then argument
                            self.call_value(1)?;
                        }
                        (_, Value::NativeFunction(native)) => {
                            let result = self.call_native(native, &[left])?;
                            self.stack.push(result);
                        }
                        // A `None` operand is transparent, so the live operand
                        // passes through. `adsr` and `ar` return `None` when no
                        // audio engine runs.
                        (_, Value::None) => {
                            self.stack.push(left);
                        }
                        (Value::None, _) => {
                            self.stack.push(right);
                        }
                        _ => {
                            // Non-signal, non-callable pipe — push right
                            self.stack.push(right);
                        }
                    }
                }

                OpCode::Sequence => {
                    // Signal sequencing / section chaining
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
                        (Value::Pattern(first), Value::Pattern(second)) => {
                            let shift = Self::pattern_length_beats(first);
                            let mut elements = first.elements.clone();
                            elements.extend(second.elements.iter().cloned().map(|mut event| {
                                match &mut event {
                                    PatternEvent::Note { offset, .. }
                                    | PatternEvent::Chord { offset, .. }
                                    | PatternEvent::Rest { offset, .. } => *offset += shift,
                                }
                                event
                            }));
                            self.stack.push(Value::Pattern(self.heap.alloc(PatternValue { elements })));
                        }
                        // Section >> Section -> Array (sequential composition)
                        (Value::Section(_), Value::Section(_)) => {
                            let arr = vec![left.clone(), right.clone()];
                            self.stack.push(Value::Array(self.heap.alloc(arr)));
                        }
                        // Array >> Section -> append
                        (Value::Array(arr), Value::Section(_)) => {
                            let mut new_arr: Vec<Value> = arr.iter().cloned().collect();
                            new_arr.push(right.clone());
                            self.stack.push(Value::Array(self.heap.alloc(new_arr)));
                        }
                        // Section >> Array -> prepend
                        (Value::Section(_), Value::Array(arr)) => {
                            let mut new_arr = vec![left.clone()];
                            new_arr.extend(arr.iter().cloned());
                            self.stack.push(Value::Array(self.heap.alloc(new_arr)));
                        }
                        // Array >> Array -> concat
                        (Value::Array(arr1), Value::Array(arr2)) => {
                            let mut new_arr: Vec<Value> = arr1.iter().cloned().collect();
                            new_arr.extend(arr2.iter().cloned());
                            self.stack.push(Value::Array(self.heap.alloc(new_arr)));
                        }
                        _ => {
                            self.stack.push(right);
                        }
                    }
                }

                OpCode::Parallel => {
                    // Signal mixing: combine signals with a mixer
                    // Also handles Track+Track -> Array for section composition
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
                        // Track + Track -> Array of tracks
                        (Value::Track(_), Value::Track(_)) => {
                            let arr = vec![left, right];
                            self.stack.push(Value::Array(self.heap.alloc(arr)));
                        }
                        // Array + Track -> Append track to array
                        (Value::Array(arr), Value::Track(_)) => {
                            let mut new_arr = (**arr).clone();
                            new_arr.push(right);
                            self.stack.push(Value::Array(self.heap.alloc(new_arr)));
                        }
                        // Track + Array -> Prepend track to array
                        (Value::Track(_), Value::Array(arr)) => {
                            let mut new_arr = vec![left];
                            new_arr.extend((**arr).clone());
                            self.stack.push(Value::Array(self.heap.alloc(new_arr)));
                        }
                        // Array + Array -> Concatenate
                        (Value::Array(arr1), Value::Array(arr2)) => {
                            let mut new_arr = (**arr1).clone();
                            new_arr.extend((**arr2).clone());
                            self.stack.push(Value::Array(self.heap.alloc(new_arr)));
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
                            // Per-note pan override: emitted by `emit_note_event_with_pan` when
                            // the note has a `(pan: N)` attribute.  Absent means use track pan.
                            let note_pan = obj.get("pan").and_then(|v| v.as_float());
                            let expression = Self::note_expression_from_object(&obj);

                            if is_rest {
                                elements.push(PatternEvent::Rest { duration, offset });
                            } else if let Some(Value::Array(pitches)) = obj.get("pitches") {
                                // Chord
                                elements.push(PatternEvent::Chord {
                                    pitches: pitches.iter().cloned().collect(),
                                    duration,
                                    velocity,
                                    offset,
                                    pan: note_pan,
                                    expression,
                                });
                            } else {
                                // Single note
                                elements.push(PatternEvent::Note {
                                    pitch,
                                    duration,
                                    velocity,
                                    offset,
                                    pan: note_pan,
                                    expression,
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
                    // Extract waveform if the instrument is a Synth or DrumSynth
                    let waveform = match &instrument {
                        Value::Synth { waveform, .. } => *waveform,
                        Value::DrumSynth { model } => Some(model.waveform()),
                        Value::DrumKit { voices } => voices[36].map(|voice| voice.waveform()),
                        _ => None,
                    };
                    let track = TrackValue {
                        name: None,
                        instrument,
                        pattern,
                        effects: None,
                        pan: None,
                        fader: None,
                        waveform,
                        duration: None,
                        settings: Default::default(),
                    };
                    let gc = self.heap.alloc(track);
                    self.stack.push(Value::Track(gc));
                }

                OpCode::MakeTrackWithEffects => {
                    let effects = self.stack.pop();
                    let pattern = self.stack.pop();
                    let instrument = self.stack.pop();
                    // Extract waveform if the instrument is a Synth or DrumSynth
                    let waveform = match &instrument {
                        Value::Synth { waveform, .. } => *waveform,
                        Value::DrumSynth { model } => Some(model.waveform()),
                        Value::DrumKit { voices } => voices[36].map(|voice| voice.waveform()),
                        _ => None,
                    };
                    let track = TrackValue {
                        name: None,
                        instrument,
                        pattern,
                        effects: Some(effects),
                        pan: None,
                        fader: None,
                        waveform,
                        duration: None,
                        settings: Default::default(),
                    };
                    let gc = self.heap.alloc(track);
                    self.stack.push(Value::Track(gc));
                }

                OpCode::SetTrackSettings => {
                    let flags = chunk.code[frame.ip];
                    let group_idx = chunk.read_u16(frame.ip + 1);
                    frame.ip += 3;
                    let group = match chunk.constants.get(group_idx as usize) {
                        Some(Value::String(s)) if group_idx != u16::MAX => Some(s.to_string()),
                        _ => None,
                    };
                    let value = self.stack.pop();
                    let Value::Track(track) = &value else {
                        return Err(RuntimeError::new("track settings need a track"));
                    };
                    let mut track = (**track).clone();
                    track.settings = super::value::TrackSettings::from_flags(flags, group);
                    let gc = self.heap.alloc(track);
                    self.stack.push(Value::Track(gc));
                }

                OpCode::DefineGroup => {
                    let name_idx = chunk.read_u16(frame.ip);
                    let flags = chunk.code[frame.ip + 2];
                    frame.ip += 3;
                    let name = match &chunk.constants[name_idx as usize] {
                        Value::String(s) => s.to_string(),
                        _ => return Err(RuntimeError::new("invalid group name")),
                    };
                    let volume = self.stack.pop().as_float().unwrap_or(1.0);
                    self.groups.insert(name, super::value::GroupSettings { volume, mute: flags & 1 != 0, solo: flags & 2 != 0 });
                }

                OpCode::MakeSection => {
                    let tracks_array = self.stack.pop();
                    // Flatten nested arrays from parallel track composition
                    let tracks = match tracks_array {
                        Value::Array(arr) => {
                            let mut flattened = Vec::new();
                            for item in arr.iter() {
                                match item {
                                    Value::Array(inner) => {
                                        // Flatten nested arrays
                                        flattened.extend(inner.iter().cloned());
                                    }
                                    other => flattened.push(other.clone()),
                                }
                            }
                            flattened
                        }
                        _ => vec![tracks_array],
                    };
                    // Read tempo and time signature from the context stack
                    // when set via `ctx tempo = …` / `ctx time = N/M`.
                    let tempo = self.context_stack.iter().rev()
                        .find_map(|ctx| ctx.get("tempo"))
                        .cloned();
                    let time_sig = self.context_stack.iter().rev()
                        .find_map(|ctx| ctx.get("time"))
                        .and_then(|v| match v {
                            Value::Ratio { num, denom } if *denom != 0 => {
                                Some((*num as u8, *denom as u8))
                            }
                            _ => None,
                        });
                    let section = SectionValue {
                        name: None,
                        duration: None,
                        tempo,
                        time_sig,
                        tracks,
                    };
                    let gc = self.heap.alloc(section);
                    self.stack.push(Value::Section(gc));
                }

                OpCode::MakeSong => {
                    let count = chunk.read_u16(frame.ip) as usize;
                    frame.ip += 2;
                    let mut raw_sections = Vec::with_capacity(count);
                    // Pop section entries (section, start_time pairs)
                    for _ in 0..count {
                        let _start_time = self.stack.pop();
                        let section = self.stack.pop();
                        raw_sections.push(section);
                    }
                    raw_sections.reverse();

                    // Flatten arrays from structure expression into individual sections
                    let mut sections = Vec::new();
                    for val in raw_sections {
                        match val {
                            Value::Array(arr) => {
                                for item in arr.iter() {
                                    match item {
                                        Value::Array(inner) => {
                                            sections.extend(inner.iter().cloned());
                                        }
                                        other => sections.push(other.clone()),
                                    }
                                }
                            }
                            other => sections.push(other),
                        }
                    }

                    // Read tempo and time sig from context stack
                    let tempo = self.context_stack.iter().rev()
                        .find_map(|ctx| ctx.get("tempo"))
                        .and_then(|v| v.as_float())
                        .unwrap_or(120.0);
                    let time_sig = self.context_stack.iter().rev()
                        .find_map(|ctx| ctx.get("time"))
                        .and_then(|v| match v {
                            Value::Ratio { num, denom } => Some((*num as u8, *denom as u8)),
                            _ => None,
                        })
                        .unwrap_or((4, 4));

                    let song = SongValue {
                        tempo,
                        time_sig,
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

                OpCode::SetContext => {
                    // Read context variable name from constant pool
                    let name_idx = chunk.read_u16(frame.ip);
                    frame.ip += 2;
                    let name = match &chunk.constants[name_idx as usize] {
                        Value::String(s) => s.to_string(),
                        _ => return Err(RuntimeError::new("invalid context variable name")),
                    };
                    let value = self.stack.pop();
                    self.set_context(&name, value);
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

                OpCode::CastToFloat => {
                    let v = self.stack.pop();
                    let result = match v {
                        Value::Float(f) => Value::Float(f),
                        Value::Int(n) => Value::Float(n as f64),
                        Value::Bool(b) => Value::Float(if b { 1.0 } else { 0.0 }),
                        Value::String(s) => s
                            .parse::<f64>()
                            .map(Value::Float)
                            .unwrap_or(Value::Float(f64::NAN)),
                        _ => {
                            return Err(RuntimeError::new(format!("cannot cast {:?} to float", v)))
                        }
                    };
                    self.stack.push(result);
                }

                OpCode::CastToInt => {
                    let v = self.stack.pop();
                    let result = match v {
                        Value::Int(n) => Value::Int(n),
                        Value::Float(f) => Value::Int(f as i64),
                        Value::Bool(b) => Value::Int(if b { 1 } else { 0 }),
                        Value::String(s) => {
                            s.parse::<i64>().map(Value::Int).unwrap_or(Value::Int(0))
                        }
                        _ => return Err(RuntimeError::new(format!("cannot cast {:?} to int", v))),
                    };
                    self.stack.push(result);
                }

                OpCode::CastToString => {
                    let v = self.stack.pop();
                    let s = match &v {
                        Value::String(s) => s.to_string(),
                        Value::Int(n) => n.to_string(),
                        Value::Float(f) => f.to_string(),
                        Value::Bool(b) => b.to_string(),
                        Value::None => "none".to_string(),
                        _ => format!("{:?}", v),
                    };
                    self.stack.push(Value::String(Rc::from(s.as_str())));
                }

                OpCode::CastToBool => {
                    let v = self.stack.pop();
                    let result = match v {
                        Value::Bool(b) => Value::Bool(b),
                        Value::Int(n) => Value::Bool(n != 0),
                        Value::Float(f) => Value::Bool(f != 0.0),
                        Value::None => Value::Bool(false),
                        Value::String(ref s) => Value::Bool(!s.is_empty()),
                        _ => Value::Bool(true),
                    };
                    self.stack.push(result);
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
                        (Value::Track(_) | Value::Bus(_), _) => pad_trigger(&object, &index)?,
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
                    let updated = match (object, index) {
                        (Value::Array(arr), Value::Int(i)) => {
                            let len = arr.len() as i64;
                            let idx_i64 = if i < 0 { len + i } else { i };
                            if idx_i64 < 0 || idx_i64 >= len {
                                return Err(RuntimeError::new(format!(
                                    "array index out of bounds: {} for len {}",
                                    i, len
                                )));
                            }
                            let mut new_arr = (*arr).clone();
                            new_arr[idx_i64 as usize] = value;
                            Value::Array(self.heap.alloc(new_arr))
                        }
                        (Value::Object(obj), Value::String(key)) => {
                            let mut new_obj = (*obj).clone();
                            new_obj.insert(key.to_string(), value);
                            Value::Object(self.heap.alloc(new_obj))
                        }
                        (object, index) => {
                            return Err(RuntimeError::new(format!(
                                "cannot assign {} with index {}",
                                object.type_name(),
                                index.type_name()
                            )));
                        }
                    };
                    self.stack.push(updated);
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
                    let name = match &chunk.constants[idx as usize] {
                        Value::String(s) => s.to_string(),
                        _ => return Err(RuntimeError::new("invalid property name")),
                    };
                    let value = self.stack.pop();
                    let object = self.stack.pop();
                    let updated = match object {
                        Value::Object(obj) => {
                            let mut new_obj = (*obj).clone();
                            new_obj.insert(name, value);
                            Value::Object(self.heap.alloc(new_obj))
                        }
                        object => {
                            return Err(RuntimeError::new(format!(
                                "cannot set property on {}",
                                object.type_name()
                            )));
                        }
                    };
                    self.stack.push(updated);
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
                            let mut new_track = (*track).clone();
                            new_track.duration = Some(duration);
                            let gc = self.heap.alloc(new_track);
                            self.stack.push(Value::Track(gc));
                        }
                        _ => {
                            // For other values, just push back (duration doesn't apply)
                            self.stack.push(value);
                        }
                    }
                }

                OpCode::Schedule => {
                    // One-shot scheduling: `value at time`
                    let time = self.stack.pop();
                    let value = self.stack.pop();

                    // Extract beat time from duration or float
                    let beat = match &time {
                        Value::Duration(dur) => {
                            // Convert to beats (assuming 120 BPM, 4/4 time for now)
                            dur.to_seconds(120.0, (4, 4), 44100.0) * 2.0 // 120 BPM = 2 beats/sec
                        }
                        Value::Float(f) => *f,
                        Value::Int(n) => *n as f64,
                        _ => 0.0,
                    };

                    // A sample carrying a non-identity channel strip (from
                    // `|> volume/pan/<fx>`) is routed through that strip; a bare
                    // sample keeps the legacy direct-to-master one-shot path.
                    // See DAW sprint 565.
                    let sample = value.as_sample().map(|sample| sample.data.clone());
                    let route_bus = match &value {
                        Value::Sample(sample) => sample.route_bus.clone(),
                        _ => None,
                    };
                    let strip = match &value {
                        Value::Sample(s) if !s.strip.is_identity() => Some(s.strip.clone()),
                        _ => None,
                    };
                    // The clip runs its own copy of the effects after it.
                    let inserts: Vec<Box<dyn crate::audio::graph::Processor>> = match &strip {
                        Some(spec) if self.audio.is_some() && !spec.inserts.is_empty() => {
                            let stages: Vec<_> = spec.inserts.iter().map(|sig| crate::audio::NodeId(sig.0)).collect();
                            self.clone_sample_inserts(&stages).ok_or_else(|| {
                                RuntimeError::new("The effects after a clip include one that cannot be copied onto the clip.")
                            })?
                        }
                        _ => Vec::new(),
                    };
                    let follow = match &value {
                        Value::Sample(sample) => sample.follow.clone(),
                        _ => None,
                    };
                    if let Some(audio) = &mut self.audio {
                        let before = audio.scheduled_oneshots.len();
                        match (sample, route_bus, strip) {
                            (Some(sample), Some(bus_name), Some(spec)) => {
                                audio.schedule_oneshot_with_strip_to_bus(
                                    sample,
                                    beat,
                                    spec.volume,
                                    spec.pan,
                                    inserts,
                                    bus_name,
                                );
                            }
                            (Some(sample), Some(bus_name), None) => {
                                audio.schedule_oneshot_to_bus(sample, beat, bus_name);
                            }
                            (Some(sample), None, Some(spec)) => {
                                audio.schedule_oneshot_with_strip(
                                    sample,
                                    beat,
                                    spec.volume,
                                    spec.pan,
                                    inserts,
                                );
                            }
                            (Some(sample), None, None) => {
                                audio.schedule_oneshot(sample, beat);
                            }
                            (None, _, _) => {}
                        }
                        if let Some(follow) = follow {
                            if audio.scheduled_oneshots.len() > before {
                                audio.follow_last_scheduled(follow);
                            }
                        }
                    }
                    // Return the scheduled value
                    self.stack.push(value);
                }

                OpCode::MakeBus => {
                    // Pop the bus name from stack
                    let name = match self.stack.pop() {
                        Value::String(s) => s.to_string(),
                        _ => return Err(RuntimeError::new("MakeBus expects a string name")),
                    };
                    // A redefined bus starts with no inputs and no sends.
                    self.bus_track_routes.insert(name.clone(), Vec::new());
                    self.bus_track_sends.insert(name.clone(), Vec::new());

                    // Create the bus in the audio graph
                    let node_id = if let Some(audio) = &mut self.audio {
                        Some(audio.create_bus(&name))
                    } else {
                        None
                    };

                    // Create BusValue and push to stack
                    let bus_value = BusValue {
                        name,
                        node_id: SignalId(node_id.map(|n| n.0).unwrap_or(0)),
                    };
                    let gc = self.heap.alloc(bus_value);
                    self.stack.push(Value::Bus(gc));
                }

                OpCode::SetBusEffects => {
                    // Pop effect node/signal, then bus.
                    let effects = self.stack.pop();
                    let bus = self.stack.pop();
                    let bus_val = match &bus {
                        Value::Bus(bus) => bus,
                        other => {
                            return Err(RuntimeError::new(format!(
                                "SetBusEffects expects Bus on stack, got {}",
                                other.type_name()
                            )));
                        }
                    };
                    let effect_sig = match effects {
                        Value::Signal(sig) => sig,
                        other => {
                            return Err(RuntimeError::new(format!(
                                "SetBusEffects expects Signal effect chain, got {}",
                                other.type_name()
                            )));
                        }
                    };
                    self.audio.as_ref().ok_or_else(|| RuntimeError::new("no audio engine"))?;
                    use crate::audio::graph::NodeId;
                    let tail_id = NodeId(effect_sig.0);
                    // The bus runs its chain as one stereo node fed by both of
                    // its sums. The graph nodes the chain expression built are
                    // only its template, so they leave the graph. A chain with
                    // an effect that cannot be copied runs in place on the left
                    // sum, and the right sum passes dry.
                    let chain = self.arrow_stages(tail_id.0);
                    let what = format!("The effects of bus `{}`", bus_val.name);
                    self.check_effects_take_input(&chain, &what)?;
                    self.check_whole_chain(tail_id, &chain, None, &what)?;
                    let audio = self.audio.as_mut().unwrap();
                    let wired = match audio.graph.clone_stages(&chain, None) {
                        Some(processors) => {
                            let wired = audio.graph.set_bus_effects_stereo(&bus_val.name, processors);
                            if wired {
                                for &node in &chain {
                                    audio.graph.remove_node(node);
                                }
                            }
                            wired
                        }
                        None => audio.graph.set_bus_effects(&bus_val.name, tail_id),
                    };
                    if !wired {
                        return Err(RuntimeError::new(format!(
                            "bus not found: {}",
                            bus_val.name
                        )));
                    }

                    // Return the bus value for chaining.
                    self.stack.push(bus);
                }

                OpCode::SetBusInputs => {
                    // Pop inputs, then bus.
                    let inputs = self.stack.pop();
                    let bus = self.stack.pop();
                    let bus_name = match &bus {
                        Value::Bus(bus) => bus.name.clone(),
                        other => {
                            return Err(RuntimeError::new(format!(
                                "SetBusInputs expects Bus on stack, got {}",
                                other.type_name()
                            )));
                        }
                    };

                    self.route_bus_input_value(&bus_name, inputs)?;

                    // Return the bus value for chaining.
                    self.stack.push(bus);
                }

                OpCode::SendToBus => {
                    // Pop the bus, then the signal
                    let bus = self.stack.pop();
                    let signal = self.stack.pop();
                    let sig_id = match &signal {
                        Value::Signal(sig) => *sig,
                        other => {
                            return Err(RuntimeError::new(format!(
                                "SendToBus expects Signal source, got {}",
                                other.type_name()
                            )));
                        }
                    };
                    let bus_val = match &bus {
                        Value::Bus(bus) => bus,
                        other => {
                            return Err(RuntimeError::new(format!(
                                "SendToBus expects Bus destination, got {}",
                                other.type_name()
                            )));
                        }
                    };
                    let audio = self.audio.as_mut()
                        .ok_or_else(|| RuntimeError::new("no audio engine"))?;
                    use crate::audio::graph::NodeId;
                    if !audio.graph.send_to_bus(NodeId(sig_id.0), &bus_val.name) {
                        return Err(RuntimeError::new(format!(
                            "bus not found: {}",
                            bus_val.name
                        )));
                    }

                    // Return the signal (pass-through)
                    self.stack.push(signal);
                }

                OpCode::MakeModulatedParam => {
                    // Pop depth, source name, and base value from stack
                    let depth = self.stack.pop();
                    let source = self.stack.pop();
                    let base = self.stack.pop();

                    let base_val = base.as_float().unwrap_or(0.0);
                    let depth_val = depth.as_float().unwrap_or(0.0);
                    let source_name = match source {
                        Value::String(s) => s,
                        _ => Rc::from("lfo"),
                    };

                    self.stack.push(Value::ModulatedParam {
                        base: base_val,
                        source: source_name,
                        depth: depth_val,
                    });
                }

                OpCode::MakeDuck => {
                    // Pop release, attack, amount, target, trigger from stack
                    let release = self.stack.pop();
                    let attack = self.stack.pop();
                    let release = self.time_seconds(&release, "A duck's release")?;
                    let attack = self.time_seconds(&attack, "A duck's attack")?;
                    let amount = self.stack.pop();
                    let target = self.stack.pop();
                    let trigger = self.stack.pop();
                    let trigger = self.pad_tap_signal(trigger);

                    // Amount is typically in dB (negative)
                    let amount_db = match amount {
                        Value::Decibel(db) => db,
                        Value::Float(f) => f,
                        Value::Int(i) => i as f64,
                        _ => -3.0, // default
                    };

                    // Create a duck/sidechain compressor in the audio graph.
                    if let Some(audio) = &mut self.audio {
                        let routable = |value: &Value| matches!(value, Value::Bus(_) | Value::Signal(_));
                        match build_duck(audio, &trigger, &target, amount_db, attack, release) {
                            Ok(duck) => {
                                // A ducked bus keeps its name. A ducked signal
                                // becomes the duck's output.
                                if matches!(target, Value::Bus(_)) {
                                    self.stack.push(target);
                                } else {
                                    self.stack.push(Value::Signal(SignalId(duck.0)));
                                }
                                continue;
                            }
                            Err(error) if routable(&trigger) && routable(&target) => return Err(error),
                            Err(_) => {}
                        }
                    }

                    // If ducking could not be applied, pass target through unchanged.
                    self.stack.push(target);
                }

                OpCode::RegisterMasterFX => {
                    // Pop the FX chain tail (Signal) and the sentinel pushed by
                    // MakeMaster.  The codegen emits these two opcodes back-to-
                    // back (no Arrow in between) so the stack holds:
                    //   [ … | MakeMaster_sentinel | Signal(limit_id) ]
                    //                                  ↑ pop first (tail)
                    //              ↑ pop second (sentinel, discard)
                    //
                    // The old design used Signal(0) as the sentinel and emitted
                    // an explicit Arrow that wired NodeId(0) into the FX chain.
                    // If NodeId(0) existed in the graph (fresh test process) it
                    // became the last input of limit_node, causing extract_chain
                    // to walk the wrong path and produce an incomplete processor
                    // list.  Removing the Arrow fixes that entirely.
                    let tail = self.stack.pop();
                    let _sentinel = self.stack.pop(); // MakeMaster pushes Value::None
                    let tail_signal = match &tail {
                        Value::Signal(s) => *s,
                        other => {
                            return Err(RuntimeError::new(format!(
                                "RegisterMasterFX expects Signal tail, got {}",
                                other.type_name()
                            )));
                        }
                    };
                    self.audio.as_ref().ok_or_else(|| RuntimeError::new("no audio engine"))?;
                    use crate::audio::NodeId;
                    // The arrows that built the chain give its stages, from
                    // its head (e.g. eq) to its tail (e.g. limit_node).
                    let chain = self.arrow_stages(tail_signal.0);
                    self.check_effects_take_input(&chain, "The effects of the master")?;
                    self.check_whole_chain(NodeId(tail_signal.0), &chain, None, "The master chain")?;
                    let audio = self.audio.as_mut().unwrap();
                    let processors = audio.graph.clone_stages(&chain, None).ok_or_else(|| {
                        RuntimeError::new("The master chain includes an effect that cannot be copied onto the master.")
                    })?;
                    audio.set_master_effects(processors);
                    // Push the sentinel back so DefineGlobal has one value to
                    // consume (master block result is not used by user code).
                    self.stack.push(Value::None);
                }

                OpCode::MakeMaster => {
                    // Pop the mix configuration from stack
                    let mix = self.stack.pop();

                    // Register master levels (bus/track name → dB gain).
                    if let Some(audio) = &mut self.audio {
                        if let Value::Object(fields) = &mix {
                            for (name, level) in fields.iter() {
                                let level_db = match level {
                                    Value::Decibel(db) => *db,
                                    Value::Float(f) => *f,
                                    _ => 0.0,
                                };
                                audio.graph.set_master_level(name, level_db);
                            }
                        }
                    }

                    // Push a sentinel so RegisterMasterFX (when present) has a
                    // second value to pop.  Value::None is safe — user code never
                    // reads the master block's return value.
                    // (Previously this pushed Signal(SignalId(0)), which caused
                    // an explicit Arrow to wire NodeId(0) into the FX chain tail,
                    // corrupting extract_chain's backward walk.)
                    self.stack.push(Value::None);
                }

                OpCode::MakeLineEnvelope => {
                    let frame = self.frames.last_mut().unwrap();
                    let closure = &self.closures[frame.closure_idx];
                    let chunk = &closure.function.chunk;
                    let point_count = chunk.read_u16(frame.ip) as usize;
                    frame.ip += 2;

                    // Musical duration literals resolve in the declaration's
                    // tempo and meter; plain numeric times remain seconds.
                    let (tempo, time_sig, sample_rate) = self.envelope_timing_context();
                    // Pop 2*N values (time, value pairs) in reverse
                    let mut pairs = Vec::with_capacity(point_count);
                    for _ in 0..point_count {
                        let v_val = self.stack.pop();
                        let t_val = self.stack.pop();
                        let value = v_val.as_float().unwrap_or(0.0);
                        let time = self.curve_point_seconds(&t_val, tempo, time_sig, sample_rate);
                        pairs.push((time, value));
                    }
                    pairs.reverse();

                    let processor = Box::new(crate::stdlib::env::LineEnvelope::new(pairs));

                    if let Some(audio) = &mut self.audio {
                        let node_id = audio.graph.add_node(processor);
                        self.stack.push(Value::Signal(SignalId(node_id.0)));
                    } else {
                        self.stack.push(Value::None);
                    }
                }

                OpCode::MakeCurveEnvelope => {
                    let frame = self.frames.last_mut().unwrap();
                    let closure = &self.closures[frame.closure_idx];
                    let chunk = &closure.function.chunk;
                    let point_count = chunk.read_u16(frame.ip) as usize;
                    frame.ip += 2;

                    let (tempo, time_sig, sample_rate) = self.envelope_timing_context();
                    // Pop 2*N values (time, value pairs) in reverse
                    let mut pairs = Vec::with_capacity(point_count);
                    for _ in 0..point_count {
                        let value = self.stack.pop().as_float().unwrap_or(0.0);
                        let time_value = self.stack.pop();
                        let time = self.curve_point_seconds(&time_value, tempo, time_sig, sample_rate);
                        pairs.push((time, value));
                    }
                    pairs.reverse();

                    // Pop easing (pushed before the points)
                    let easing_val = self.stack.pop();
                    let easing = match &easing_val {
                        Value::String(s) => crate::stdlib::env::EnvCurve::from_str(s),
                        _ => crate::stdlib::env::EnvCurve::Linear,
                    };

                    let processor = Box::new(crate::stdlib::env::CurveEnvelope::new(pairs, easing));

                    if let Some(audio) = &mut self.audio {
                        let node_id = audio.graph.add_node(processor);
                        self.stack.push(Value::Signal(SignalId(node_id.0)));
                    } else {
                        self.stack.push(Value::None);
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

    /// Preserve a native argument across any bytecode calls that may collect garbage.
    pub(super) fn with_temporary_root<T>(
        &mut self,
        value: &Value,
        read: impl FnOnce(&mut Self) -> T,
    ) -> T {
        let base = self.stack.len();
        self.stack.push(value.clone());
        let result = read(self);
        self.stack.truncate(base);
        result
    }

    /// Call a closure synchronously with the given arguments and return its result.
    /// This is used by native functions (like play()) that need to invoke user-defined closures.
    pub fn call_closure_sync(&mut self, closure: Gc<Closure>, args: &[Value]) -> Result<Value, RuntimeError> {
        let is_variadic = closure.function.is_variadic;
        let arity = closure.function.arity as usize;
        let fixed_slots = if is_variadic { arity - 1 } else { arity };
        let min_arity = closure.function.min_arity as usize;
        if is_variadic {
            if args.len() < min_arity {
                return Err(RuntimeError::new(format!(
                    "synth closure expects at least {} argument(s) but got {}",
                    min_arity, args.len()
                )));
            }
        } else if args.len() < min_arity || args.len() > arity {
            return Err(RuntimeError::new(format!(
                "synth closure expects {}-{} arguments but got {}",
                min_arity, arity, args.len()
            )));
        }

        // Save current frame state
        let saved_frames_len = self.frames.len();
        let saved_stack_len = self.stack.len();

        // Push the closure and fixed arguments onto the stack.
        self.stack.push(Value::Closure(closure));
        let provided_fixed = args.len().min(fixed_slots);
        for arg in &args[..provided_fixed] {
            self.stack.push(arg.clone());
        }
        // Fill in missing optional fixed arguments
        let defaults = closure.function.defaults.clone();
        for i in provided_fixed..fixed_slots {
            let dv = defaults.get(i).and_then(|d| d.clone()).unwrap_or(Value::None);
            self.stack.push(dv);
        }
        if is_variadic {
            // Pack extra args into an array
            let rest: Vec<Value> = if args.len() > fixed_slots {
                args[fixed_slots..].to_vec()
            } else {
                Vec::new()
            };
            let rest_gc = self.heap.alloc(rest);
            self.stack.push(Value::Array(rest_gc));
        }

        // Set up the call frame
        let closure_idx = self.closures.len();
        self.closures.push(closure);
        let bp = self.stack.len() - arity - 1;
        self.frames.push(CallFrame::new(closure_idx, bp));

        // Tell dispatch to return when the closure's frame pops
        // (prevents re-entrant dispatch from continuing into the caller's frame)
        let saved_return_depth = self.return_depth;
        self.return_depth = Some(saved_frames_len);

        // Run the dispatch loop until we return from this call
        let first_new = crate::audio::graph::next_node_id();
        let result = self.dispatch();
        if self.native_depth > 0 {
            self.callback_node_ranges.push(first_new..crate::audio::graph::next_node_id());
        }

        // Restore previous return depth
        self.return_depth = saved_return_depth;

        // Always clean up frames and stack, even if dispatch returned an error.
        // Without this, a failed closure (e.g., undefined variable) would leak
        // its frame and stack items, corrupting subsequent calls.
        while self.frames.len() > saved_frames_len {
            self.frames.pop();
        }
        // The first call_closure_sync's inner dispatch may consume outer
        // frames (e.g., the main frame), leaving the stack smaller than saved.
        if self.stack.len() >= saved_stack_len {
            // A closure made in a failed frame may outlive it. It keeps the
            // values of the locals it captured.
            self.close_upvalues(saved_stack_len);
            self.stack.truncate(saved_stack_len);
        }

        result
    }

    /// Call a native function. When an argument carries a per-note input,
    /// every graph node the native builds itself is recorded in
    /// `per_note_nodes`. The nodes that a closure it calls builds are not:
    /// they depend on what that closure passes to the natives it calls.
    fn call_native(&mut self, native: &NativeFunction, args: &[Value]) -> Result<Value, RuntimeError> {
        let effect = crate::audio::effect_mod::takes_modulators(&native.name);
        if native.name != "mod_value"
            && args.iter().any(|arg| matches!(arg, Value::Modulated(_)) || (effect && holds_modulator(arg)))
        {
            return self.call_modulated_effect(native, args);
        }
        let first_new = crate::audio::graph::next_node_id();
        let ranges_before = self.callback_node_ranges.len();
        self.native_depth += 1;
        let result = (native.func)(self, args);
        self.native_depth -= 1;
        let callbacks = self.callback_node_ranges.split_off(ranges_before);
        let result = result?;
        // Most calls build no node, and their arguments are not looked at.
        if crate::audio::graph::next_node_id() == first_new {
            return Ok(result);
        }
        let mut seen = HashSet::new();
        let Some(input) = args.iter().find_map(|arg| per_note_input(arg, &mut seen)) else {
            return Ok(result);
        };
        let Some(audio) = self.audio.as_ref() else { return Ok(result) };
        let built: Vec<u32> = audio
            .graph
            .node_ids()
            .map(|id| id.0)
            .filter(|&id| id >= first_new && !callbacks.iter().any(|range| range.contains(&id)))
            .collect();
        for id in built {
            self.per_note_nodes.insert(id, input);
        }
        Ok(result)
    }

    /// Call effect `native` with modulators on some of its values: build the
    /// effect with each value's base, and wrap it in a
    /// [`crate::audio::effect_mod::ModulatedEffect`] that moves the values.
    fn call_modulated_effect(&mut self, native: &NativeFunction, args: &[Value]) -> Result<Value, RuntimeError> {
        use crate::audio::effect_mod::{self as em, ModulatedEffect, Place, Source, Target};
        let name = native.name.as_str();
        if !em::takes_modulators(name) {
            return Err(RuntimeError::new(format!(
                "{name}() cannot take a modulator. A modulator moves a value of an effect, such as the cutoff in `lpf(800hz ~ lfo(1/4) * 2oct)`."
            )));
        }
        // Where each modulated value sits, as (argument, record field or
        // array element), and the value.
        enum At {
            Arg(usize),
            Field(usize, String),
            Element(usize, usize),
        }
        let mut found: Vec<(At, Rc<super::value::ModulatedValue>)> = Vec::new();
        let mut plain = args.to_vec();
        for (i, arg) in args.iter().enumerate() {
            match arg {
                Value::Modulated(m) => {
                    plain[i] = self.modulated_base_arg(m);
                    found.push((At::Arg(i), m.clone()));
                }
                Value::Object(record) if holds_modulator(arg) => {
                    let mut fields = HashMap::new();
                    for (key, value) in record.iter() {
                        let value = match value {
                            Value::Modulated(m) => {
                                found.push((At::Field(i, key.clone()), m.clone()));
                                self.modulated_base_arg(m)
                            }
                            other => other.clone(),
                        };
                        fields.insert(key.clone(), value);
                    }
                    plain[i] = Value::Object(self.heap.alloc(fields));
                }
                Value::Array(items) if holds_modulator(arg) => {
                    let mut values = Vec::with_capacity(items.len());
                    for (j, value) in items.iter().enumerate() {
                        values.push(match value {
                            Value::Modulated(m) => {
                                found.push((At::Element(i, j), m.clone()));
                                self.modulated_base_arg(m)
                            }
                            other => other.clone(),
                        });
                    }
                    plain[i] = Value::Array(self.heap.alloc(values));
                }
                _ => {}
            }
        }
        if plain.iter().any(holds_modulator) {
            return Err(RuntimeError::new(format!(
                "{name}() takes a modulator only on one of its own values, such as `lpf(800hz ~ lfo(1/4) * 2oct)`."
            )));
        }
        let built = self.call_native(native, &plain)?;
        let Value::Signal(node) = built else {
            return Err(RuntimeError::new(format!("{name}() with a modulator must build an effect.")));
        };
        let mut sources: Vec<Source> = Vec::new();
        let mut targets = Vec::new();
        for (at, modulated) in found {
            let (place, what) = match &at {
                At::Arg(i) => (Place::Arg(*i), self.value_name(name, *i, None)),
                At::Field(i, field) => (Place::Field(*i, field), self.value_name(name, *i, Some(field))),
                At::Element(i, j) => (Place::Element(*i, *j), format!("{} {}", self.value_name(name, *i, None), j + 1)),
            };
            let info = em::effect_value(name, place).ok_or_else(|| {
                RuntimeError::new(format!("The {what} of {name}() cannot take a modulator. It cannot move while the effect plays."))
            })?;
            let unit = info.range.scale.unit();
            let mut amounts = Vec::with_capacity(modulated.modulators.len());
            for modulator in &modulated.modulators {
                if &*modulator.unit != unit {
                    let example = match info.range.scale {
                        em::Scale::Octaves => "2oct",
                        em::Scale::Decibels => "6db",
                        em::Scale::Range => "40%",
                    };
                    let moves = match info.range.scale {
                        em::Scale::Octaves => "in octaves",
                        em::Scale::Decibels => "in dB",
                        em::Scale::Range => "by a percent of its range",
                    };
                    return Err(RuntimeError::new(format!(
                        "The {what} of {name}() moves {moves}. Write the amount as {example}."
                    )));
                }
                if let Source::Follow { target, .. } = &modulator.source {
                    self.followed.insert(target.clone());
                }
                let index = match sources.iter().position(|s| *s == modulator.source) {
                    Some(index) => index,
                    None => {
                        sources.push(modulator.source.clone());
                        sources.len() - 1
                    }
                };
                amounts.push((index, modulator.amount));
            }
            let base = self.modulated_base(name, &modulated.base)?;
            targets.push(Target { param: info.param.to_string(), range: info.range, base, amounts, to_param: info.to_param });
        }
        let audio = self.audio.as_mut().ok_or_else(|| RuntimeError::new("no audio engine"))?;
        let slot = audio
            .graph
            .get_node_mut(crate::audio::NodeId(node.0))
            .ok_or_else(|| RuntimeError::new(format!("{name}() with a modulator lost its effect.")))?;
        let inner = std::mem::replace(&mut slot.processor, Box::new(crate::audio::graph::PassThrough));
        slot.processor = Box::new(ModulatedEffect::new(inner, sources, targets));
        Ok(built)
    }

    /// The base of a modulated value, as the effect's native reads the
    /// argument: a curve becomes its first value.
    fn modulated_base_arg(&self, modulated: &super::value::ModulatedValue) -> Value {
        match &modulated.base {
            curve @ Value::Signal(_) => match self.extract_envelope_points(curve) {
                Some(points) => Value::Float(points.first().map_or(0.0, |p| p.1)),
                None => curve.clone(),
            },
            other => other.clone(),
        }
    }

    /// The base of a modulated value of effect `native`, in the value's own
    /// terms: a frequency in Hz, a level in dB, a time in seconds. A `fader`
    /// reads a plain number and a curve as a gain, and a level in dB as it is.
    fn modulated_base(&self, native: &str, base: &Value) -> Result<crate::audio::effect_mod::Base, RuntimeError> {
        use crate::audio::effect_mod::Base;
        fn gain_to_db(gain: f64) -> f64 {
            20.0 * gain.max(1e-6).log10()
        }
        fn same(v: f64) -> f64 {
            v
        }
        let fader = native == "fader";
        Ok(match base {
            Value::Decibel(db) => Base::Fixed(*db),
            Value::Duration(d) => {
                let (tempo, time_sig, rate) = self.envelope_timing_context();
                Base::Fixed(d.to_seconds(tempo, time_sig, rate))
            }
            Value::Signal(sid) => {
                let curve = self
                    .extract_envelope_points(base)
                    .and(self.audio.as_ref())
                    .and_then(|audio| audio.graph.get_node(crate::audio::NodeId(sid.0)))
                    .and_then(|node| node.processor.clone_processor())
                    .ok_or_else(|| {
                        RuntimeError::new(format!(
                            "A modulator on {native}() moves a number or a curve such as line {{ 0: 800, 4bars: 2000 }}."
                        ))
                    })?;
                Base::Curve(curve, if fader { gain_to_db } else { same })
            }
            other => {
                let v = other.as_float().unwrap_or(0.0);
                Base::Fixed(if fader { gain_to_db(v) } else { v })
            }
        })
    }

    /// A value of effect `native` as an error message names it: the
    /// argument's name from the native's signature, or its position.
    fn value_name(&self, native: &str, index: usize, field: Option<&str>) -> String {
        let slot = crate::stdlib::native_params::params_for(native)
            .and_then(|params| params.get(index))
            .and_then(|names| names.first())
            .map(|name| name.to_string())
            .unwrap_or_else(|| format!("argument {}", index + 1));
        match field {
            Some(field) => format!("{field} of {slot}"),
            None => slot,
        }
    }

    /// Refuse a stage built from a per-note input in `summed`, the part of
    /// synth `synth_name` that runs once on the sum of the notes, or in a
    /// chain that feeds one of its stages.
    fn check_summed_part(&self, synth_name: &str, summed: &[crate::audio::NodeId]) -> Result<(), RuntimeError> {
        let Some(audio) = self.audio.as_ref() else { return Ok(()) };
        let mut nodes: Vec<_> = audio.graph.nodes_cloned_for(summed).into_iter().collect();
        nodes.sort();
        match nodes.iter().find_map(|id| self.per_note_nodes.get(&id.0).map(|input| (id, *input))) {
            Some((id, input)) => {
                let stage = self.stage_name(id.0);
                Err(RuntimeError::new(format!(
                    "Synth `{synth_name}` uses {input} in `{stage}`, a stage that runs once on the sum of the notes. \
                     A per-note input works only in the stages up to the adsr stage. Move `{stage}` before the adsr stage."
                )))
            }
            None => Ok(()),
        }
    }

    fn call_value(&mut self, arg_count: usize) -> Result<(), RuntimeError> {
        let callee = self.stack.peek_at(arg_count).clone();

        match callee {
            Value::Closure(closure) => {
                let is_variadic = closure.function.is_variadic;
                // For variadic functions `arity` is the total local slot count
                // (fixed params + 1 variadic slot).  The actual fixed param count
                // is `arity - 1` when variadic.
                let fixed_slots = if is_variadic {
                    closure.function.arity as usize - 1
                } else {
                    closure.function.arity as usize
                };
                let min_arity = closure.function.min_arity as usize;

                let name = if closure.function.name.is_empty() {
                    "<closure>"
                } else {
                    closure.function.name.as_str()
                };

                if is_variadic {
                    // Variadic: require at least min_arity fixed args, no upper bound
                    if arg_count < min_arity {
                        return Err(RuntimeError::new(format!(
                            "{} expected at least {} argument(s) but got {}",
                            name, min_arity, arg_count
                        )));
                    }
                    // Fill in missing optional fixed args
                    let defaults = closure.function.defaults.clone();
                    let provided_fixed = arg_count.min(fixed_slots);
                    for i in provided_fixed..fixed_slots {
                        let dv = defaults.get(i).and_then(|d| d.clone()).unwrap_or(Value::None);
                        self.stack.push(dv);
                    }
                    // Pack the variadic args (everything beyond fixed_slots) into an array.
                    // Those extra args sit on top of the stack (above any filled-in defaults
                    // for missing fixed args, since we only fill fixed slots i >= arg_count).
                    let variadic_count = arg_count.saturating_sub(fixed_slots);
                    let rest_list: Vec<Value> = if variadic_count > 0 {
                        self.stack.pop_n(variadic_count)
                    } else {
                        Vec::new()
                    };
                    let rest_gc = self.heap.alloc(rest_list);
                    self.stack.push(Value::Array(rest_gc));

                    // Total slots: fixed_slots defaults already handled + variadic slot
                    let arity = closure.function.arity as usize;
                    let closure_idx = self.closures.len();
                    self.closures.push(closure);
                    let bp = self.stack.len() - arity - 1;
                    self.frames.push(CallFrame::new(closure_idx, bp));
                } else {
                    let arity = fixed_slots;
                    if arg_count < min_arity || arg_count > arity {
                        if min_arity == arity {
                            return Err(RuntimeError::new(format!(
                                "{} expected {} argument(s) but got {}",
                                name, arity, arg_count
                            )));
                        } else {
                            return Err(RuntimeError::new(format!(
                                "{} expected {}-{} argument(s) but got {}",
                                name, min_arity, arity, arg_count
                            )));
                        }
                    }

                    // Fill in any missing optional arguments with their pre-compiled
                    // defaults (or Value::None if the default wasn't constant-foldable).
                    let defaults = closure.function.defaults.clone();
                    for i in arg_count..arity {
                        let dv = defaults.get(i).and_then(|d| d.clone()).unwrap_or(Value::None);
                        self.stack.push(dv);
                    }

                    let closure_idx = self.closures.len();
                    self.closures.push(closure);

                    // bp accounts for all `arity` args now on the stack
                    let bp = self.stack.len() - arity - 1;
                    self.frames.push(CallFrame::new(closure_idx, bp));
                }
                Ok(())
            }

            Value::NativeFunction(native) => {
                if arg_count < native.min_arity as usize || arg_count > native.arity as usize {
                    if native.min_arity == native.arity {
                        return Err(RuntimeError::new(format!(
                            "{} expected {} arguments but got {}",
                            native.name, native.arity, arg_count
                        )));
                    } else {
                        return Err(RuntimeError::new(format!(
                            "{} expected {}-{} arguments but got {}",
                            native.name, native.min_arity, native.arity, arg_count
                        )));
                    }
                }

                let mut args = self.stack.pop_n(arg_count);
                // Pad with Value::None for optional args
                while args.len() < native.arity as usize {
                    args.push(Value::None);
                }
                self.stack.pop(); // Pop the function itself
                let result = self.call_native(&native, &args)?;
                self.stack.push(result);
                Ok(())
            }

            _ => Err(RuntimeError::new(format!(
                "cannot call {}",
                callee.type_name()
            ))),
        }
    }

    /// Apply a track transform from a pipe expression (`track |> pan(-0.3)`).
    ///
    /// Supported transforms:
    /// - `pan(position)`: Set track pan from -1.0 (left) to 1.0 (right)
    /// - `transpose(semitones)`: Transpose the track pattern
    /// - `volume(level)`: Scale track-pattern velocities
    /// - `humanize(time, velocity)`: Randomize timing/velocity
    /// - `swing(amount)`: Delay off-beat eighth notes
    /// - `quantize(grid, strength)`: Pull events toward a timing grid
    fn apply_track_transform(
        &mut self,
        track: Gc<TrackValue>,
        transform_obj: &HashMap<String, Value>,
        transform_type: &str,
    ) -> Result<Value, RuntimeError> {
        let mut new_track = (*track).clone();

        match transform_type {
            // Reuse pattern transforms when piping a track through pattern transforms.
            "transpose" | "volume" | "humanize" | "swing" | "quantize" | "fade_in" | "fade_out" | "reverse" | "silence" => {
                if let Value::Pattern(pattern) = &new_track.pattern {
                    new_track.pattern =
                        self.apply_pattern_transform(*pattern, transform_obj, transform_type)?;
                } else {
                    return Err(RuntimeError::new(format!(
                        "{}() track transform requires a track pattern",
                        transform_type
                    )));
                }
            }
            "pan" => {
                // PL-000021 fix: when the pan native received a curve
                // (`position_points` is set), delegate to the pattern
                // transform so each event gets per-onset pan baked in.
                // Otherwise apply the scalar position as a track-level
                // pan (existing behaviour).
                let has_curve = matches!(transform_obj.get("position_points"), Some(Value::Array(_)));
                if has_curve {
                    if let Value::Pattern(pattern) = &new_track.pattern {
                        new_track.pattern =
                            self.apply_pattern_transform(*pattern, transform_obj, transform_type)?;
                    }
                } else {
                    let pan = transform_obj
                        .get("position")
                        .and_then(|v| v.as_float())
                        .unwrap_or(0.0)
                        .clamp(-1.0, 1.0);
                    new_track.pan = Some(pan);
                }
            }
            _ => {
                return Err(RuntimeError::new(format!(
                    "unknown track transform: {}",
                    transform_type
                )));
            }
        }

        Ok(Value::Track(self.heap.alloc(new_track)))
    }

    /// The `(time_seconds, value)` breakpoints of the curve in the field
    /// `key` of a transform object, which holds them as a flat array.
    /// Returns an empty Vec when the field is absent or malformed, so the
    /// caller falls back to a static value.
    fn extract_curve_points(transform_obj: &HashMap<String, Value>, key: &str) -> Vec<(f64, f64)> {
        match transform_obj.get(key) {
            Some(Value::Array(arr)) if arr.len() % 2 == 0 => {
                let (pairs, _) = arr.as_chunks::<2>();
                pairs.iter().filter_map(|[t, v]| Some((t.as_float()?, v.as_float()?))).collect()
            }
            _ => Vec::new(),
        }
    }

    /// Piecewise-linear evaluation of a `(time_seconds, value)` breakpoint
    /// list at an arbitrary time. Holds the first value before the first
    /// point and the last value after the last (matches the runtime's
    /// `LineEnvelope::interpolate` semantics).
    fn eval_curve_points(points: &[(f64, f64)], time_s: f64, default: f64) -> f64 {
        if points.is_empty() {
            return default;
        }
        if points.len() == 1 {
            return points[0].1;
        }
        if time_s <= points[0].0 {
            return points[0].1;
        }
        if time_s >= points.last().unwrap().0 {
            return points.last().unwrap().1;
        }
        for i in 0..points.len() - 1 {
            let (t0, v0) = points[i];
            let (t1, v1) = points[i + 1];
            if time_s >= t0 && time_s < t1 {
                let t = if (t1 - t0).abs() < 1e-12 { 0.0 } else { (time_s - t0) / (t1 - t0) };
                return v0 + (v1 - v0) * t;
            }
        }
        points.last().unwrap().1
    }

    /// Resolve duration literals in the declaration's musical context. `ctx`
    /// lives on the VM stack; the engine is updated later, when `play` runs.
    pub(super) fn envelope_timing_context(&self) -> (f64, (u8, u8), f64) {
        let audio = self.audio.as_ref();
        let tempo = self.context_stack.iter().rev()
            .find_map(|ctx| ctx.get("tempo"))
            .and_then(Value::as_float)
            .unwrap_or_else(|| audio.map_or(120.0, |audio| audio.tempo));
        let time_sig = self.context_stack.iter().rev()
            .find_map(|ctx| ctx.get("time"))
            .and_then(|value| match value {
                Value::Ratio { num, denom } => Some((*num as u8, *denom as u8)),
                _ => None,
            })
            .unwrap_or_else(|| audio.map_or((4, 4), |audio| audio.time_sig));
        (tempo, time_sig, audio.map_or(44100.0, |audio| audio.config.sample_rate))
    }

    /// Extract `(time_seconds, value)` breakpoints from a `Value::Signal`
    /// that the parser produced for a `line { … }` or `curve(easing) { … }`
    /// argument. Used by the pattern-transform natives (volume / pan /
    /// transpose / swing / quantize) — both envelope types share the same
    /// breakpoint shape, only `CurveEnvelope` adds an easing curve for the
    /// audio-rate evaluator. Returns `None` when the value isn't a Signal
    /// or doesn't point at a known envelope node, so callers can fall
    /// back to a static value.
    /// The `Fader` behind a signal, when the signal is a `fader(…)` node.
    fn fader_at(&self, sid: SignalId) -> Option<crate::stdlib::mix::Fader> {
        let node = self.audio.as_ref()?.graph.get_node(crate::audio::NodeId(sid.0))?;
        node.processor.as_any()?.downcast_ref::<crate::stdlib::mix::Fader>().cloned()
    }

    fn extract_envelope_points(&self, value: &Value) -> Option<Vec<(f64, f64)>> {
        let sid = match value {
            Value::Signal(sid) => *sid,
            _ => return None,
        };
        let audio = self.audio.as_ref()?;
        let node = audio.graph.get_node(crate::audio::graph::NodeId(sid.0))?;
        let any = node.processor.as_any()?;
        if let Some(env) = any.downcast_ref::<crate::stdlib::env::LineEnvelope>() {
            return Some(env.points().to_vec());
        }
        if let Some(env) = any.downcast_ref::<crate::stdlib::env::CurveEnvelope>() {
            return Some(env.points().to_vec());
        }
        None
    }

    /// The breakpoints of a `line { }` or `curve(...) { }` value, for a reader
    /// that joins breakpoints with straight lines. An eased curve is traced
    /// with a point every `resolution` seconds, so its shape is kept.
    pub(super) fn envelope_as_straight_lines(
        &self,
        value: &Value,
        resolution: f64,
    ) -> Option<Vec<(f64, f64)>> {
        let Value::Signal(sid) = value else { return None };
        let audio = self.audio.as_ref()?;
        let node = audio.graph.get_node(crate::audio::graph::NodeId(sid.0))?;
        let any = node.processor.as_any()?;
        if let Some(line) = any.downcast_ref::<crate::stdlib::env::LineEnvelope>() {
            return Some(line.points().to_vec());
        }
        any.downcast_ref::<crate::stdlib::env::CurveEnvelope>()
            .map(|curve| curve.straight_line_points(resolution))
    }

    /// Beat→seconds conversion factor at the engine's current tempo (or
    /// 0.5 when no engine — 120 BPM equivalent). Used to convert pattern
    /// `offset` beats to the time domain LineEnvelope points live in.
    fn beat_clock(&self) -> BeatClock {
        match &self.audio {
            Some(audio) => match audio.beat_map() {
                Some(map) => BeatClock::Map(map.clone()),
                None => BeatClock::Linear(60.0 / audio.tempo.max(1.0)),
            },
            None => BeatClock::Linear(0.5),
        }
    }

    /// Apply a pattern transform.
    ///
    /// Pattern transforms in Lovelace work via the pipe operator: `pattern |> transpose(5)`.
    /// Transforms like `transpose(5)` return an Object with `__transform__` key indicating
    /// the transform type, plus parameters. This design choice allows transforms to be
    /// composed and inspected at runtime.
    ///
    /// Supported transforms:
    /// - `transpose(semitones)`: Shift all pitches by N semitones
    /// - `volume(level)`: Scale all velocities by a factor
    /// - `humanize(time, velocity)`: Add random timing/velocity variation
    /// - `swing(amount)`: Delay off-beat eighth-note starts
    /// - `quantize(grid, strength)`: Move starts toward a timing grid
    fn apply_pattern_transform(
        &mut self,
        pattern: Gc<PatternValue>,
        transform_obj: &HashMap<String, Value>,
        transform_type: &str,
    ) -> Result<Value, RuntimeError> {
        // Capture live engine tempo/time_sig once upfront so transforms that
        // need to decode duration literals (fade_in, fade_out, reverse) use
        // the real session tempo rather than a hardcoded 120 BPM fallback.
        let (live_tempo, live_time_sig, live_sample_rate) = if let Some(audio) = &self.audio {
            (audio.tempo, audio.time_sig, audio.config.sample_rate)
        } else {
            (120.0, (4_u8, 4_u8), 44100.0_f64)
        };

        let new_elements: Vec<PatternEvent> = match transform_type {
            "transpose" => {
                // Sprint 371 (refactored sprint 374): use shared curve
                // helpers. Per-event semitone offset is the curve's value
                // at this event's onset, rounded to the nearest integer.
                let static_semitones = transform_obj
                    .get("semitones")
                    .and_then(|v| v.as_int())
                    .unwrap_or(0) as i16;
                let curve_points = Self::extract_curve_points(transform_obj, "semitones_points");
                let use_curve = !curve_points.is_empty();
                let beats_to_seconds = self.beat_clock();
                let eval_curve = |time_s: f64| Self::eval_curve_points(&curve_points, time_s, 0.0);

                pattern
                    .elements
                    .iter()
                    .map(|event| match event {
                        PatternEvent::Note {
                            pitch,
                            duration,
                            velocity,
                            offset,
                            pan,
                            expression,
                        } => {
                            let semis = if use_curve {
                                eval_curve(beats_to_seconds.seconds_at(*offset)).round() as i16
                            } else {
                                static_semitones
                            };
                            let new_pitch = match pitch {
                                Value::Pitch { midi, cents } => Value::Pitch {
                                    midi: (*midi as i16 + semis).clamp(0, 127) as u8,
                                    cents: *cents,
                                },
                                other => other.clone(),
                            };
                            PatternEvent::Note {
                                pitch: new_pitch,
                                duration: duration.clone(),
                                velocity: *velocity,
                                offset: *offset,
                                pan: *pan,
                            expression: expression.clone(),
                            }
                        }
                        PatternEvent::Chord { pitches, duration, velocity, offset, pan, expression } => {
                            let semis = if use_curve {
                                eval_curve(beats_to_seconds.seconds_at(*offset)).round() as i16
                            } else {
                                static_semitones
                            };
                            let new_pitches: Vec<Value> = pitches
                                .iter()
                                .map(|p| match p {
                                    Value::Pitch { midi, cents } => Value::Pitch {
                                        midi: (*midi as i16 + semis).clamp(0, 127) as u8,
                                        cents: *cents,
                                    },
                                    other => other.clone(),
                                })
                                .collect();
                            PatternEvent::Chord {
                                pitches: new_pitches,
                                duration: duration.clone(),
                                velocity: *velocity,
                                offset: *offset,
                                pan: *pan,
                                expression: expression.clone(),
                            }
                        }
                        rest @ PatternEvent::Rest { .. } => rest.clone(),
                    })
                    .collect()
            }

            "pan" => {
                // PL-000021 fix: when the user writes `|> pan(line { … })`
                // the position arrives as a curve (stored on the transform
                // object as `position_points` by the pan native). We
                // evaluate the curve at each event's onset time and bake
                // per-event `pan` so the audio engine routes each note's
                // voice with its own pan position. The static path is
                // handled at the track-transform level (sets
                // `new_track.pan` directly).
                let pan_points = Self::extract_curve_points(transform_obj, "position_points");
                let beats_to_seconds = self.beat_clock();
                let eval_curve = |time_s: f64| Self::eval_curve_points(&pan_points, time_s, 0.0);
                pattern
                    .elements
                    .iter()
                    .map(|event| match event {
                        PatternEvent::Note {
                            pitch,
                            duration,
                            velocity,
                            offset,
                            pan: _,
                            expression,
                        } => {
                            let p = eval_curve(beats_to_seconds.seconds_at(*offset)).clamp(-1.0, 1.0);
                            PatternEvent::Note {
                                pitch: pitch.clone(),
                                duration: duration.clone(),
                                velocity: *velocity,
                                offset: *offset,
                                pan: Some(p),
                            expression: expression.clone(),
                            }
                        }
                        PatternEvent::Chord { pitches, duration, velocity, offset, pan: _, expression } => {
                            let p = eval_curve(beats_to_seconds.seconds_at(*offset)).clamp(-1.0, 1.0);
                            PatternEvent::Chord {
                                pitches: pitches.clone(),
                                duration: duration.clone(),
                                velocity: *velocity,
                                offset: *offset,
                                pan: Some(p),
                                expression: expression.clone(),
                            }
                        }
                        rest @ PatternEvent::Rest { .. } => rest.clone(),
                    })
                    .collect()
            }

            "volume" => {
                // PL-000019 fix: when the user writes `|> volume(line { … })`
                // the level arrives as a curve (stored on the transform
                // object as `level_points` by the volume native). Evaluate
                // the curve at each event's onset time (converted from
                // beats to seconds via the audio engine's tempo) and
                // multiply the event's velocity by that. The static path
                // (numeric level) still works through the existing `level`
                // field.
                let static_level = transform_obj
                    .get("level")
                    .and_then(|v| v.as_float())
                    .unwrap_or(1.0);

                let curve_points = Self::extract_curve_points(transform_obj, "level_points");
                let use_curve = !curve_points.is_empty();
                let beats_to_seconds = self.beat_clock();
                let eval_curve = |time_s: f64| Self::eval_curve_points(&curve_points, time_s, 1.0);

                pattern
                    .elements
                    .iter()
                    .map(|event| match event {
                        PatternEvent::Note {
                            pitch,
                            duration,
                            velocity,
                            offset,
                            pan,
                            expression,
                        } => {
                            let level = if use_curve {
                                eval_curve(beats_to_seconds.seconds_at(*offset))
                            } else {
                                static_level
                            };
                            PatternEvent::Note {
                                pitch: pitch.clone(),
                                duration: duration.clone(),
                                velocity: (*velocity * level).clamp(0.0, 1.0),
                                offset: *offset,
                                pan: *pan,
                            expression: expression.clone(),
                            }
                        }
                        PatternEvent::Chord { pitches, duration, velocity, offset, pan, expression } => {
                            let level = if use_curve {
                                eval_curve(beats_to_seconds.seconds_at(*offset))
                            } else {
                                static_level
                            };
                            PatternEvent::Chord {
                                pitches: pitches.clone(),
                                duration: duration.clone(),
                                velocity: (*velocity * level).clamp(0.0, 1.0),
                                offset: *offset,
                                pan: *pan,
                                expression: expression.clone(),
                            }
                        }
                        rest @ PatternEvent::Rest { .. } => rest.clone(),
                    })
                    .collect()
            }

            "humanize" => {
                let time_jitter = transform_obj
                    .get("time_jitter")
                    .and_then(|v| v.as_float())
                    .unwrap_or(0.0)
                    .max(0.0);
                let velocity_jitter = transform_obj
                    .get("velocity_jitter")
                    .and_then(|v| v.as_float())
                    .unwrap_or(0.0)
                    .max(0.0);

                let mut events = Vec::with_capacity(pattern.elements.len());
                for event in &pattern.elements {
                    match event {
                        PatternEvent::Note { pitch, duration, velocity, offset, pan, expression } => {
                            let time_rand = self.next_random_f64() * 2.0 - 1.0;
                            let vel_rand = self.next_random_f64() * 2.0 - 1.0;
                            events.push(PatternEvent::Note {
                                pitch: pitch.clone(),
                                duration: duration.clone(),
                                velocity: (*velocity * (1.0 + vel_rand * velocity_jitter)).clamp(0.0, 1.0),
                                offset: (*offset + time_rand * time_jitter).max(0.0),
                                pan: *pan,
                            expression: expression.clone(),
                            });
                        }
                        PatternEvent::Chord { pitches, duration, velocity, offset, pan, expression } => {
                            let time_rand = self.next_random_f64() * 2.0 - 1.0;
                            let vel_rand = self.next_random_f64() * 2.0 - 1.0;
                            events.push(PatternEvent::Chord {
                                pitches: pitches.clone(),
                                duration: duration.clone(),
                                velocity: (*velocity * (1.0 + vel_rand * velocity_jitter)).clamp(0.0, 1.0),
                                offset: (*offset + time_rand * time_jitter).max(0.0),
                                pan: *pan,
                            expression: expression.clone(),
                            });
                        }
                        PatternEvent::Rest { duration, offset } => {
                            events.push(PatternEvent::Rest {
                                duration: duration.clone(),
                                offset: *offset,
                            });
                        }
                    }
                }
                events
            }

            "swing" => {
                // Sprint 372: `swing(line { … })` — per-event swing amount
                // sampled from the curve at each note's onset. The static
                // path still reads `amount` as before.
                let static_amount = transform_obj
                    .get("amount")
                    .and_then(|v| v.as_float())
                    .unwrap_or(0.0)
                    .clamp(0.0, 1.0);
                let curve_points = Self::extract_curve_points(transform_obj, "amount_points");
                let use_curve = !curve_points.is_empty();
                let beats_to_seconds = self.beat_clock();
                let eval_curve = |time_s: f64| Self::eval_curve_points(&curve_points, time_s, 0.0);

                let apply_swing = |offset: f64| -> f64 {
                    let amount = if use_curve {
                        eval_curve(beats_to_seconds.seconds_at(offset)).clamp(0.0, 1.0)
                    } else {
                        static_amount
                    };
                    let swing_delay = amount * 0.25;
                    let eighth = offset * 2.0;
                    let nearest = eighth.round();
                    if (eighth - nearest).abs() < 1e-6 && (nearest as i64).rem_euclid(2) == 1 {
                        offset + swing_delay
                    } else {
                        offset
                    }
                };

                pattern
                    .elements
                    .iter()
                    .map(|event| match event {
                        PatternEvent::Note {
                            pitch,
                            duration,
                            velocity,
                            offset,
                            pan,
                            expression,
                        } => PatternEvent::Note {
                            pitch: pitch.clone(),
                            duration: duration.clone(),
                            velocity: *velocity,
                            offset: apply_swing(*offset),
                            pan: *pan,
                            expression: expression.clone(),
                        },
                        PatternEvent::Chord {
                            pitches,
                            duration,
                            velocity,
                            offset,
                            pan,
                            expression,
                        } => PatternEvent::Chord {
                            pitches: pitches.clone(),
                            duration: duration.clone(),
                            velocity: *velocity,
                            offset: apply_swing(*offset),
                            pan: *pan,
                            expression: expression.clone(),
                        },
                        PatternEvent::Rest { duration, offset } => PatternEvent::Rest {
                            duration: duration.clone(),
                            offset: apply_swing(*offset),
                        },
                    })
                    .collect()
            }

            "quantize" => {
                let grid = transform_obj
                    .get("grid")
                    .and_then(|v| v.as_float())
                    .unwrap_or(0.25)
                    .max(0.0001);
                let static_strength = transform_obj
                    .get("strength")
                    .and_then(|v| v.as_float())
                    .unwrap_or(1.0)
                    .clamp(0.0, 1.0);
                // Sprint 373: per-event strength when a curve is present.
                let curve_points = Self::extract_curve_points(transform_obj, "strength_points");
                let use_curve = !curve_points.is_empty();
                let beats_to_seconds = self.beat_clock();
                let eval_curve = |time_s: f64| Self::eval_curve_points(&curve_points, time_s, 1.0);

                let quantize_offset = |offset: f64| -> f64 {
                    let strength = if use_curve {
                        eval_curve(beats_to_seconds.seconds_at(offset)).clamp(0.0, 1.0)
                    } else {
                        static_strength
                    };
                    let snapped = (offset / grid).round() * grid;
                    (offset + (snapped - offset) * strength).max(0.0)
                };

                pattern
                    .elements
                    .iter()
                    .map(|event| match event {
                        PatternEvent::Note {
                            pitch,
                            duration,
                            velocity,
                            offset,
                            pan,
                            expression,
                        } => PatternEvent::Note {
                            pitch: pitch.clone(),
                            duration: duration.clone(),
                            velocity: *velocity,
                            offset: quantize_offset(*offset),
                            pan: *pan,
                            expression: expression.clone(),
                        },
                        PatternEvent::Chord {
                            pitches,
                            duration,
                            velocity,
                            offset,
                            pan,
                            expression,
                        } => PatternEvent::Chord {
                            pitches: pitches.clone(),
                            duration: duration.clone(),
                            velocity: *velocity,
                            offset: quantize_offset(*offset),
                            pan: *pan,
                            expression: expression.clone(),
                        },
                        PatternEvent::Rest { duration, offset } => PatternEvent::Rest {
                            duration: duration.clone(),
                            offset: quantize_offset(*offset),
                        },
                    })
                    .collect()
            }

            "fade_in" | "fade_out" => {
                // Scale per-note velocity by a linear ramp over `duration`
                // beats. `fade_in` ramps 0→1 from the pattern start; `fade_out`
                // ramps 1→0 ending at the pattern end. Notes whose offsets lie
                // outside the window pass through at full velocity.
                let dur_value = transform_obj
                    .get("duration")
                    .cloned()
                    .unwrap_or(Value::Int(1));
                let fade_beats = Self::duration_value_to_beats(
                    &dur_value,
                    live_tempo,
                    live_time_sig,
                    live_sample_rate,
                )
                .unwrap_or(1.0)
                .max(1e-6);
                let pattern_end = Self::pattern_length_beats(&pattern);
                let fade_in = transform_type == "fade_in";

                pattern
                    .elements
                    .iter()
                    .map(|event| {
                        let scale = |offset: f64| -> f64 {
                            if fade_in {
                                (offset / fade_beats).clamp(0.0, 1.0)
                            } else {
                                let distance_from_end = (pattern_end - offset).max(0.0);
                                (distance_from_end / fade_beats).clamp(0.0, 1.0)
                            }
                        };
                        match event {
                            PatternEvent::Note {
                                pitch,
                                duration,
                                velocity,
                                offset,
                                pan,
                                expression,
                            } => PatternEvent::Note {
                                pitch: pitch.clone(),
                                duration: duration.clone(),
                                velocity: (*velocity * scale(*offset)).clamp(0.0, 1.0),
                                offset: *offset,
                                pan: *pan,
                                expression: expression.clone(),
                            },
                            PatternEvent::Chord {
                                pitches,
                                duration,
                                velocity,
                                offset,
                                pan,
                                expression,
                            } => PatternEvent::Chord {
                                pitches: pitches.clone(),
                                duration: duration.clone(),
                                velocity: (*velocity * scale(*offset)).clamp(0.0, 1.0),
                                offset: *offset,
                                pan: *pan,
                                expression: expression.clone(),
                            },
                            rest @ PatternEvent::Rest { .. } => rest.clone(),
                        }
                    })
                    .collect()
            }

            "reverse" => {
                // Retrograde: reverse the temporal order of events while
                // preserving each note's duration and the total pattern length.
                //
                // For each event at offset oᵢ with duration dᵢ, the new
                // offset is: total_dur − oᵢ − dᵢ
                // This maps the last note to offset 0 and the first note to
                // total_dur − d_first, exactly reversing the play order.
                let total_dur = Self::pattern_length_beats(&pattern);

                let event_offset_and_dur = |event: &PatternEvent| -> (f64, f64) {
                    let (offset, dur_val) = match event {
                        PatternEvent::Note { offset, duration, .. } => (*offset, duration),
                        PatternEvent::Chord { offset, duration, .. } => (*offset, duration),
                        PatternEvent::Rest { offset, duration } => (*offset, duration),
                    };
                    let dur = Self::duration_value_to_beats(dur_val, live_tempo, live_time_sig, live_sample_rate)
                        .unwrap_or(1.0);
                    (offset, dur)
                };

                let mut new_events: Vec<PatternEvent> = pattern.elements.iter().map(|event| {
                    let (old_offset, dur_beats) = event_offset_and_dur(event);
                    let new_offset = (total_dur - old_offset - dur_beats).max(0.0);
                    match event {
                        PatternEvent::Note { pitch, duration, velocity, pan, expression, .. } =>
                            PatternEvent::Note {
                                pitch: pitch.clone(),
                                duration: duration.clone(),
                                velocity: *velocity,
                                offset: new_offset,
                                pan: *pan,
                            expression: expression.clone(),
                            },
                        PatternEvent::Chord { pitches, duration, velocity, pan, expression, .. } =>
                            PatternEvent::Chord {
                                pitches: pitches.clone(),
                                duration: duration.clone(),
                                velocity: *velocity,
                                offset: new_offset,
                                pan: *pan,
                            expression: expression.clone(),
                            },
                        PatternEvent::Rest { duration, .. } =>
                            PatternEvent::Rest {
                                duration: duration.clone(),
                                offset: new_offset,
                            },
                    }
                }).collect();

                // Sort by the new offset so the scheduler sees events in order.
                new_events.sort_by(|a, b| {
                    let oa = match a {
                        PatternEvent::Note { offset, .. }
                        | PatternEvent::Chord { offset, .. }
                        | PatternEvent::Rest { offset, .. } => *offset,
                    };
                    let ob = match b {
                        PatternEvent::Note { offset, .. }
                        | PatternEvent::Chord { offset, .. }
                        | PatternEvent::Rest { offset, .. } => *offset,
                    };
                    oa.partial_cmp(&ob).unwrap_or(std::cmp::Ordering::Equal)
                });

                new_events
            }

            "silence" => {
                // Zero the velocity of every note/chord whose onset falls
                // within the first `duration` beats, effectively muting that
                // portion of the pattern without removing events.  Notes and
                // chords outside the window (and all rests) pass through
                // unchanged.
                //
                // This is the "hard cut" counterpart to `fade_in`: the
                // in-window notes are silenced completely rather than faded
                // in.  It is useful for delayed-entry textures where the
                // pattern should be silent for N bars and then play normally.
                let dur_value = transform_obj
                    .get("duration")
                    .cloned()
                    .unwrap_or(Value::Int(1));
                let silence_beats = Self::duration_value_to_beats(
                    &dur_value,
                    live_tempo,
                    live_time_sig,
                    live_sample_rate,
                )
                .unwrap_or(1.0)
                .max(0.0);

                pattern
                    .elements
                    .iter()
                    .map(|event| match event {
                        PatternEvent::Note {
                            pitch,
                            duration,
                            velocity,
                            offset,
                            pan,
                            expression,
                        } => PatternEvent::Note {
                            pitch: pitch.clone(),
                            duration: duration.clone(),
                            velocity: if *offset < silence_beats {
                                0.0
                            } else {
                                *velocity
                            },
                            offset: *offset,
                            pan: *pan,
                            expression: expression.clone(),
                        },
                        PatternEvent::Chord {
                            pitches,
                            duration,
                            velocity,
                            offset,
                            pan,
                            expression,
                        } => PatternEvent::Chord {
                            pitches: pitches.clone(),
                            duration: duration.clone(),
                            velocity: if *offset < silence_beats {
                                0.0
                            } else {
                                *velocity
                            },
                            offset: *offset,
                            pan: *pan,
                            expression: expression.clone(),
                        },
                        rest @ PatternEvent::Rest { .. } => rest.clone(),
                    })
                    .collect()
            }

            _ => {
                return Err(RuntimeError::new(format!(
                    "unknown pattern transform: {}",
                    transform_type
                )));
            }
        };

        let new_pattern = PatternValue {
            elements: new_elements,
        };
        let gc = self.heap.alloc(new_pattern);
        Ok(Value::Pattern(gc))
    }

    fn capture_upvalue(&mut self, slot: usize) -> Gc<RefCell<Upvalue>> {
        // Check if we already have an open upvalue for this slot
        for uv in &self.open_upvalues {
            if let Upvalue::Open(s) = &*uv.borrow() {
                if *s == slot {
                    return *uv;
                }
            }
        }

        // Create new upvalue
        let upvalue = self.heap.alloc(RefCell::new(Upvalue::Open(slot)));
        self.open_upvalues.push(upvalue);
        upvalue
    }

    fn close_upvalues(&mut self, last: usize) {
        let mut i = 0;
        while i < self.open_upvalues.len() {
            let uv = &self.open_upvalues[i];
            let should_close = if let Upvalue::Open(slot) = &*uv.borrow() {
                *slot >= last
            } else {
                false
            };
            if should_close {
                let slot = if let Upvalue::Open(s) = &*uv.borrow() { *s } else { 0 };
                let value = self.stack.get(slot).clone();
                *uv.borrow_mut() = Upvalue::Closed(value);
                self.open_upvalues.remove(i);
                continue;
            }
            i += 1;
        }
    }

    fn collect_garbage(&mut self) {
        // Mark phase: trace every GC root the VM holds, transitively. The
        // `heap.collect` call below only sweeps unmarked objects — it does not
        // trace — so anything reachable that we fail to mark here is freed while
        // still live (a use-after-free that has segfaulted on large programs).
        for i in 0..self.stack.len() {
            self.mark_value(self.stack.get(i));
        }
        for value in self.globals.values.values() {
            self.mark_value(value);
        }
        // Closures referenced by live call frames live in `self.closures`, not
        // necessarily on the value stack — the executing frame's chunk is owned
        // by `self.closures[frame.closure_idx].function`.
        for closure in &self.closures {
            self.mark_closure(closure);
        }
        // Open upvalues point at live stack slots (covered above); closed ones
        // own a Value of their own.
        for upvalue in &self.open_upvalues {
            self.mark_upvalue(upvalue);
        }
        for ctx in &self.context_stack {
            for value in ctx.values() {
                self.mark_value(value);
            }
        }
        for native in self.natives.values() {
            native.mark();
        }

        self.heap.collect();
    }

    fn mark_value(&self, value: &Value) {
        match value {
            Value::Array(gc) => {
                if !gc.is_marked() {
                    gc.mark();
                    for element in gc.iter() {
                        self.mark_value(element);
                    }
                }
            }
            Value::Object(gc) => {
                if !gc.is_marked() {
                    gc.mark();
                    for field in gc.values() {
                        self.mark_value(field);
                    }
                }
            }
            Value::Closure(closure) => self.mark_closure(closure),
            Value::Synth { closure, .. } => self.mark_closure(closure),
            Value::NativeFunction(gc) => gc.mark(),
            Value::Pattern(gc) => {
                if !gc.is_marked() {
                    gc.mark();
                    for event in &gc.elements {
                        match event {
                            PatternEvent::Note { pitch, duration, .. } => {
                                self.mark_value(pitch);
                                self.mark_value(duration);
                            }
                            PatternEvent::Rest { duration, .. } => self.mark_value(duration),
                            PatternEvent::Chord { pitches, duration, .. } => {
                                for pitch in pitches {
                                    self.mark_value(pitch);
                                }
                                self.mark_value(duration);
                            }
                        }
                    }
                }
            }
            Value::Track(gc) => {
                if !gc.is_marked() {
                    gc.mark();
                    self.mark_value(&gc.instrument);
                    self.mark_value(&gc.pattern);
                    if let Some(effects) = &gc.effects {
                        self.mark_value(effects);
                    }
                    if let Some(duration) = &gc.duration {
                        self.mark_value(duration);
                    }
                }
            }
            Value::Section(gc) => {
                if !gc.is_marked() {
                    gc.mark();
                    if let Some(duration) = &gc.duration {
                        self.mark_value(duration);
                    }
                    if let Some(tempo) = &gc.tempo {
                        self.mark_value(tempo);
                    }
                    for track in &gc.tracks {
                        self.mark_value(track);
                    }
                }
            }
            Value::Song(gc) => {
                if !gc.is_marked() {
                    gc.mark();
                    if let Some(key) = &gc.key {
                        self.mark_value(key);
                    }
                    for section in &gc.sections {
                        self.mark_value(section);
                    }
                }
            }
            Value::Sample(gc) => gc.mark(),
            Value::Bus(gc) => gc.mark(),
            Value::Pad(pad) => self.mark_value(&pad.sound),
            Value::Kit(kit) => {
                for (_, pad) in &kit.pads {
                    self.mark_value(&pad.sound);
                }
            }
            _ => {}
        }
    }

    /// Mark a closure and everything it keeps alive: its function (which owns
    /// the bytecode chunk) and its captured upvalues.
    fn mark_closure(&self, closure: &Gc<Closure>) {
        if closure.is_marked() {
            return;
        }
        closure.mark();
        closure.function.mark();
        for upvalue in &closure.upvalues {
            self.mark_upvalue(upvalue);
        }
    }

    fn mark_upvalue(&self, upvalue: &Gc<RefCell<Upvalue>>) {
        if upvalue.is_marked() {
            return;
        }
        upvalue.mark();
        if let Upvalue::Closed(value) = &*upvalue.borrow() {
            self.mark_value(value);
        }
    }

    /// Define a global variable.
    pub fn define_global(&mut self, name: &str, value: Value) {
        self.globals.define(name.to_string(), value);
    }

    /// The name and the smallest argument count of every built-in function,
    /// sorted by name.
    pub fn native_signatures(&self) -> Vec<(String, usize)> {
        let mut natives: Vec<(String, usize)> =
            self.natives.values().map(|native| (native.name.clone(), native.min_arity as usize)).collect();
        natives.sort();
        natives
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


/// Whether `value` is an effect value with modulators, or an array or a
/// record that holds one directly, as a band of `equalizer` or a threshold
/// of `multiband` does. Deeper values are not looked at, so a call stays
/// quick however its arguments nest.
fn holds_modulator(value: &Value) -> bool {
    let modulated = |v: &Value| matches!(v, Value::Modulated(_));
    match value {
        Value::Modulated(_) => true,
        Value::Array(items) => items.iter().any(modulated),
        Value::Object(record) => record.values().any(modulated),
        _ => false,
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
    fn pattern_length_sums_event_offsets() {
        use crate::vm::value::{DurationRepr, PatternEvent, PatternValue};

        // Musical notation (Tier 2.3): a bare integer `:N` is a 1/N note ⇒ 4/N
        // beats. Pattern `C4:4 >> D4:2 >> r:4` is a quarter note (1 beat) then a
        // half note (2 beats) then a quarter rest (1 beat) — total 4 beats. The
        // offsets advance by each note's musical length. (Previously this used
        // `:1 >> :2 >> :1` under the old "integer = N beats" convention, which
        // also summed to 4; the integer values are updated to the musical
        // tokens that yield the same 4-beat total.)
        let pattern = PatternValue {
            elements: vec![
                PatternEvent::Note {
                    pitch: Value::Int(60),
                    duration: Value::Int(4), // quarter note = 1 beat
                    velocity: 0.8,
                    offset: 0.0,
                    pan: None,
                    expression: NoteExpression::default(),
                },
                PatternEvent::Note {
                    pitch: Value::Int(62),
                    duration: Value::Int(2), // half note = 2 beats
                    velocity: 0.8,
                    offset: 1.0,
                    pan: None,
                    expression: NoteExpression::default(),
                },
                PatternEvent::Rest {
                    duration: Value::Int(4), // quarter rest = 1 beat
                    offset: 3.0,
                },
            ],
        };
        let len = VM::pattern_length_beats(&pattern);
        assert!((len - 4.0).abs() < 1e-9, "expected 4 beats, got {}", len);

        // Bars/ratio mix: offset 0 with 2 bars = 8 beats, ratio 1/4 at offset 8 = 9 beats.
        let pat2 = PatternValue {
            elements: vec![
                PatternEvent::Note {
                    pitch: Value::Int(60),
                    duration: Value::Duration(DurationRepr::Bars(2.0)),
                    velocity: 0.8,
                    offset: 0.0,
                    pan: None,
                    expression: NoteExpression::default(),
                },
                PatternEvent::Note {
                    pitch: Value::Int(60),
                    duration: Value::Ratio { num: 1, denom: 4 },
                    velocity: 0.8,
                    offset: 8.0,
                    pan: None,
                    expression: NoteExpression::default(),
                },
            ],
        };
        let len2 = VM::pattern_length_beats(&pat2);
        assert!((len2 - 9.0).abs() < 1e-9, "expected 9 beats, got {}", len2);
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

    /// Regression for a GC soundness bug: the mark phase marked the *value
    /// stack* shallowly, so although the executing closure's box stayed live,
    /// the `Gc<Function>` it points at (which owns the bytecode chunk) was not
    /// marked and got swept — the dispatch loop then kept reading opcodes out of
    /// freed memory. With the GC threshold pinned to 1, the very first
    /// allocation in any program used to free the running function.
    #[test]
    fn gc_under_pressure_keeps_the_running_function_alive() {
        let mut chunk = Chunk::new("gc_stress");
        let one = chunk.add_constant(Value::Int(1));
        let two = chunk.add_constant(Value::Int(2));

        // Build a couple of throwaway arrays — each is a heap allocation, and
        // with the threshold at 1 each one triggers a full collection while this
        // very chunk is the running function.
        for _ in 0..3 {
            chunk.write(OpCode::Const as u8, 1);
            chunk.write(one as u8, 1);
            chunk.write(OpCode::Const as u8, 1);
            chunk.write(two as u8, 1);
            chunk.write(OpCode::MakeArray as u8, 1);
            chunk.write_u16(2, 1);
            chunk.write(OpCode::Pop as u8, 1);
        }
        chunk.write(OpCode::Const as u8, 1);
        chunk.write(one as u8, 1);
        chunk.write(OpCode::Return as u8, 1);

        let mut vm = VM::new();
        vm.set_gc_threshold(1); // collect on (almost) every allocation
        let result = vm
            .run(&chunk)
            .expect("GC must not free the function that is currently executing");
        assert_eq!(result, Value::Int(1));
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

    #[test]
    fn test_audio_native_optional_arities() {
        let vm = VM::new().with_audio(AudioConfig {
            sample_rate: 44100.0,
            block_size: 256,
            channels: 2,
            max_voices: 64,
        });

        let native = vm.natives.get("lfo").expect("lfo should exist");
        assert_eq!(native.min_arity, 1);
        assert_eq!(native.arity, 2);

        let native = vm.natives.get("eq_peak").expect("eq_peak should exist");
        assert_eq!(native.min_arity, 2);
        assert_eq!(native.arity, 3);

        let native = vm.natives.get("formant").expect("formant should exist");
        assert_eq!(native.min_arity, 1);
        assert_eq!(native.arity, 2);

        let native = vm.natives.get("formant_mod").expect("formant_mod should exist");
        assert_eq!(native.min_arity, 1);
        assert_eq!(native.arity, 3);

        let native = vm.natives.get("band_merge").expect("band_merge should exist");
        assert_eq!(native.min_arity, 2);
        assert_eq!(native.arity, 8);

        let native = vm.natives.get("comb").expect("comb should exist");
        assert_eq!(native.min_arity, 1);
        assert_eq!(native.arity, 4);

        let native = vm.natives.get("pluck").expect("pluck should exist");
        assert_eq!(native.min_arity, 1);
        assert_eq!(native.arity, 4);

        let native = vm.natives.get("glottal").expect("glottal should exist");
        assert_eq!(native.min_arity, 1);
        assert_eq!(native.arity, 3);

        let native = vm.natives.get("noise").expect("noise should exist");
        assert_eq!(native.min_arity, 0);
        assert_eq!(native.arity, 1);

        let native = vm.natives.get("reverb").expect("reverb should exist");
        assert_eq!(native.min_arity, 1); // room size only; damping/mix/diffusion/predelay optional
        assert_eq!(native.arity, 5);

        let native = vm.natives.get("compress").expect("compress should exist");
        assert_eq!(native.min_arity, 1);
        assert_eq!(native.arity, 11);

        let native = vm.natives.get("compressor").expect("compressor should exist");
        assert_eq!(native.min_arity, 1);
        assert_eq!(native.arity, 11);

        let native = vm.natives.get("eq").expect("eq should exist");
        assert_eq!(native.min_arity, 1);
        assert_eq!(native.arity, 4);

        let native = vm.natives.get("tilt").expect("tilt should exist");
        assert_eq!(native.min_arity, 1);
        assert_eq!(native.arity, 3);

        let native = vm.natives.get("bitcrush").expect("bitcrush should exist");
        assert_eq!(native.min_arity, 1);
        assert_eq!(native.arity, 3);

        let native = vm.natives.get("drive").expect("drive should exist");
        assert_eq!(native.min_arity, 1);
        assert_eq!(native.arity, 2);

        let native = vm.natives.get("tremolo").expect("tremolo should exist");
        assert_eq!(native.min_arity, 1);
        assert_eq!(native.arity, 4);

        let native = vm.natives.get("vibrato").expect("vibrato should exist");
        assert_eq!(native.min_arity, 1);
        assert_eq!(native.arity, 3);

        let native = vm.natives.get("saturate").expect("saturate should exist");
        assert_eq!(native.min_arity, 1);
        assert_eq!(native.arity, 3);

        let native = vm.natives.get("exciter").expect("exciter should exist");
        assert_eq!(native.min_arity, 1);
        assert_eq!(native.arity, 4);

        let native = vm.natives.get("deess").expect("deess should exist");
        assert_eq!(native.min_arity, 1);
        assert_eq!(native.arity, 6);

        let native = vm.natives.get("transient").expect("transient should exist");
        assert_eq!(native.min_arity, 1);
        assert_eq!(native.arity, 3);

        let native = vm.natives.get("wavefold").expect("wavefold should exist");
        assert_eq!(native.min_arity, 1);
        assert_eq!(native.arity, 4);

        let native = vm.natives.get("random").expect("random should exist");
        assert_eq!(native.min_arity, 0);
        assert_eq!(native.arity, 2);

        let native = vm.natives.get("limit").expect("limit should exist");
        assert_eq!(native.min_arity, 1);
        assert_eq!(native.arity, 2);

        let native = vm.natives.get("mix").expect("mix should exist");
        assert_eq!(native.min_arity, 1);
        assert_eq!(native.arity, 2);

        let native = vm.natives.get("kick").expect("kick should exist");
        assert_eq!(native.min_arity, 0);
        assert_eq!(native.arity, 1);

        let native = vm.natives.get("snare").expect("snare should exist");
        assert_eq!(native.min_arity, 0);
        assert_eq!(native.arity, 1);

        let native = vm.natives.get("hat").expect("hat should exist");
        assert_eq!(native.min_arity, 0);
        assert_eq!(native.arity, 1);
    }

    #[test]
    fn test_parse_compressor_params_supports_positional_makeup() {
        let args = [
            Value::Float(-18.0),
            Value::Float(3.0),
            Value::Float(0.02),
            Value::Float(0.20),
            Value::Float(4.5),
        ];
        let (threshold, ratio, attack, release, makeup) = VM::parse_compressor_params(&args);
        assert_eq!(threshold, -18.0);
        assert_eq!(ratio, 3.0);
        assert_eq!(attack, 0.02);
        assert_eq!(release, 0.20);
        assert_eq!(makeup, 4.5);
    }

    #[test]
    fn test_parse_compressor_params_supports_object_makeup() {
        let vm = VM::new();
        let mut obj = HashMap::new();
        obj.insert("threshold".to_string(), Value::Float(-12.0));
        obj.insert("ratio".to_string(), Value::Float(2.5));
        obj.insert("attack".to_string(), Value::Float(0.03));
        obj.insert("release".to_string(), Value::Float(0.40));
        obj.insert("makeup".to_string(), Value::Float(6.0));
        let args = [Value::Object(vm.heap.alloc(obj)), Value::None, Value::None, Value::None, Value::None];

        let (threshold, ratio, attack, release, makeup) = VM::parse_compressor_params(&args);
        assert_eq!(threshold, -12.0);
        assert_eq!(ratio, 2.5);
        assert_eq!(attack, 0.03);
        assert_eq!(release, 0.40);
        assert_eq!(makeup, 6.0);
    }

    #[test]
    fn test_parse_reverb_params_supports_positional_predelay() {
        let args = [
            Value::Float(0.9),
            Value::Float(0.2),
            Value::Float(0.4),
            Value::Float(0.8),
            Value::Float(0.03),
        ];
        let (size, damping, mix, diffusion, predelay) = VM::parse_reverb_params(&args);
        assert_eq!(size, 0.9);
        assert_eq!(damping, 0.2);
        assert_eq!(mix, 0.4);
        assert_eq!(diffusion, 0.8);
        assert_eq!(predelay, Some(0.03));
    }

    #[test]
    fn test_parse_reverb_params_supports_object_predelay_ms() {
        let vm = VM::new();
        let mut obj = HashMap::new();
        obj.insert("size".to_string(), Value::Float(1.2));
        obj.insert("damping".to_string(), Value::Float(0.25));
        obj.insert("mix".to_string(), Value::Float(0.45));
        obj.insert("diffusion".to_string(), Value::Float(0.9));
        obj.insert("predelay_ms".to_string(), Value::Float(36.0));
        let args = [
            Value::Object(vm.heap.alloc(obj)),
            Value::None,
            Value::None,
            Value::None,
            Value::None,
        ];

        let (size, damping, mix, diffusion, predelay) = VM::parse_reverb_params(&args);
        assert_eq!(size, 1.2);
        assert_eq!(damping, 0.25);
        assert_eq!(mix, 0.45);
        assert_eq!(diffusion, 0.9);
        let predelay = predelay.expect("predelay should be parsed");
        assert!(
            (predelay - 0.036).abs() < 1e-9,
            "unexpected predelay value: {}",
            predelay
        );
    }

    #[test]
    fn test_parse_comb_params_supports_positional_args() {
        let args = [
            Value::Float(0.018),
            Value::Float(-0.35),
            Value::Float(0.42),
            Value::Float(0.6),
        ];
        let (time, feedback, damping, mix) = VM::parse_comb_params(&args);
        assert_eq!(time, 0.018);
        assert_eq!(feedback, -0.35);
        assert_eq!(damping, 0.42);
        assert_eq!(mix, 0.6);
    }

    #[test]
    fn test_parse_comb_params_supports_object_args() {
        let vm = VM::new();
        let mut obj = HashMap::new();
        obj.insert("delay".to_string(), Value::Float(0.014));
        obj.insert("fb".to_string(), Value::Float(0.55));
        obj.insert("damp".to_string(), Value::Float(0.33));
        obj.insert("wet".to_string(), Value::Float(0.72));
        let args = [
            Value::Object(vm.heap.alloc(obj)),
            Value::None,
            Value::None,
            Value::None,
        ];

        let (time, feedback, damping, mix) = VM::parse_comb_params(&args);
        assert_eq!(time, 0.014);
        assert_eq!(feedback, 0.55);
        assert_eq!(damping, 0.33);
        assert_eq!(mix, 0.72);
    }

    #[test]
    fn test_parse_pluck_params_supports_positional_args() {
        let args = [
            Value::Float(330.0),
            Value::Float(0.987),
            Value::Float(0.42),
            Value::Float(0.66),
        ];
        let (freq, decay, damping, excite) = VM::parse_pluck_params(&args);
        assert_eq!(freq, 330.0);
        assert_eq!(decay, 0.987);
        assert_eq!(damping, 0.42);
        assert_eq!(excite, 0.66);
    }

    #[test]
    fn test_parse_pluck_params_supports_object_args() {
        let vm = VM::new();
        let mut obj = HashMap::new();
        obj.insert("pitch".to_string(), Value::Float(550.0));
        obj.insert("feedback".to_string(), Value::Float(0.993));
        obj.insert("tone".to_string(), Value::Float(0.31));
        obj.insert("pluck".to_string(), Value::Float(0.74));
        let args = [
            Value::Object(vm.heap.alloc(obj)),
            Value::None,
            Value::None,
            Value::None,
        ];

        let (freq, decay, damping, excite) = VM::parse_pluck_params(&args);
        assert_eq!(freq, 550.0);
        assert_eq!(decay, 0.993);
        assert_eq!(damping, 0.31);
        assert_eq!(excite, 0.74);
    }

    #[test]
    fn test_parse_glottal_params_supports_positional_args() {
        let args = [
            Value::Float(180.0),
            Value::Float(0.26),
            Value::Float(0.72),
        ];
        let (freq, breath, tenseness) = VM::parse_glottal_params(&args);
        assert_eq!(freq, 180.0);
        assert_eq!(breath, 0.26);
        assert_eq!(tenseness, 0.72);
    }

    #[test]
    fn test_parse_glottal_params_supports_object_args() {
        let vm = VM::new();
        let mut obj = HashMap::new();
        obj.insert("pitch".to_string(), Value::Float(155.0));
        obj.insert("aspiration".to_string(), Value::Float(0.34));
        obj.insert("tension".to_string(), Value::Float(0.58));
        let args = [
            Value::Object(vm.heap.alloc(obj)),
            Value::None,
            Value::None,
        ];
        let (freq, breath, tenseness) = VM::parse_glottal_params(&args);
        assert_eq!(freq, 155.0);
        assert_eq!(breath, 0.34);
        assert_eq!(tenseness, 0.58);
    }

    #[test]
    fn test_parse_noise_pink_supports_string_arg() {
        let args = [Value::String(Rc::from("pink"))];
        assert!(VM::parse_noise_pink(&args));
    }

    #[test]
    fn test_parse_noise_pink_supports_object_args() {
        let vm = VM::new();
        let mut obj = HashMap::new();
        obj.insert("color".to_string(), Value::String(Rc::from("pink_noise")));
        let args = [Value::Object(vm.heap.alloc(obj))];
        assert!(VM::parse_noise_pink(&args));
    }

    #[test]
    fn test_parse_doubler_params_supports_positional_args() {
        let args = [
            Value::Float(0.024),
            Value::Float(0.0045),
            Value::Float(0.42),
            Value::Float(0.65),
        ];

        let (time, depth, rate, mix) = VM::parse_doubler_params(&args);
        assert_eq!(time, 0.024);
        assert_eq!(depth, 0.0045);
        assert_eq!(rate, 0.42);
        assert_eq!(mix, 0.65);
    }

    #[test]
    fn test_parse_doubler_params_supports_object_args() {
        let vm = VM::new();
        let mut obj = HashMap::new();
        obj.insert("delay".to_string(), Value::Float(0.026));
        obj.insert("detune".to_string(), Value::Float(0.0038));
        obj.insert("speed".to_string(), Value::Float(0.33));
        obj.insert("wet".to_string(), Value::Float(0.58));
        let args = [
            Value::Object(vm.heap.alloc(obj)),
            Value::None,
            Value::None,
            Value::None,
        ];

        let (time, depth, rate, mix) = VM::parse_doubler_params(&args);
        assert_eq!(time, 0.026);
        assert_eq!(depth, 0.0038);
        assert_eq!(rate, 0.33);
        assert_eq!(mix, 0.58);
    }

    #[test]
    fn test_parse_tremolo_params_supports_positional_args() {
        let args = [
            Value::Float(6.5),
            Value::Float(0.82),
            Value::Float(0.42),
            Value::String(Rc::from("square")),
        ];

        let (rate, depth, mix, shape) = VM::parse_tremolo_params(&args);
        assert_eq!(rate, 6.5);
        assert_eq!(depth, 0.82);
        assert_eq!(mix, 0.42);
        assert_eq!(shape, crate::stdlib::TremoloShape::Square);
    }

    #[test]
    fn test_parse_tremolo_params_supports_object_args() {
        let vm = VM::new();
        let mut obj = HashMap::new();
        obj.insert("speed".to_string(), Value::Float(4.2));
        obj.insert("amount".to_string(), Value::Float(0.66));
        obj.insert("wet".to_string(), Value::Float(0.58));
        obj.insert("shape".to_string(), Value::String(Rc::from("tri")));
        let args = [
            Value::Object(vm.heap.alloc(obj)),
            Value::None,
            Value::None,
            Value::None,
        ];

        let (rate, depth, mix, shape) = VM::parse_tremolo_params(&args);
        assert_eq!(rate, 4.2);
        assert_eq!(depth, 0.66);
        assert_eq!(mix, 0.58);
        assert_eq!(shape, crate::stdlib::TremoloShape::Triangle);
    }

    #[test]
    fn test_parse_formant_morph_value_supports_vowel_strings() {
        assert_eq!(
            VM::parse_formant_morph_value(&Value::String(Rc::from("ah"))),
            Some(0.0)
        );
        assert_eq!(
            VM::parse_formant_morph_value(&Value::String(Rc::from("ee"))),
            Some(0.5)
        );
        assert_eq!(
            VM::parse_formant_morph_value(&Value::String(Rc::from("oo"))),
            Some(1.0)
        );
    }

    #[test]
    fn test_parse_formant_params_supports_object_vowel_aliases() {
        let vm = VM::new();
        let mut obj = HashMap::new();
        obj.insert("vowel".to_string(), Value::String(Rc::from("oh")));
        obj.insert("depth".to_string(), Value::Float(0.22));
        let args = [Value::Object(vm.heap.alloc(obj)), Value::None];

        let (morph, mod_depth) = VM::parse_formant_params(&args, 0.0, 0.0);
        assert_eq!(morph, 0.75);
        assert_eq!(mod_depth, 0.22);
    }

    #[test]
    fn test_parse_vibrato_params_supports_positional_args() {
        let args = [
            Value::Float(6.2),
            Value::Float(0.004),
            Value::Float(0.72),
        ];

        let (rate, depth, mix) = VM::parse_vibrato_params(&args);
        assert_eq!(rate, 6.2);
        assert_eq!(depth, 0.004);
        assert_eq!(mix, 0.72);
    }

    #[test]
    fn test_parse_vibrato_params_supports_object_depth_ms() {
        let vm = VM::new();
        let mut obj = HashMap::new();
        obj.insert("freq".to_string(), Value::Float(4.6));
        obj.insert("depth_ms".to_string(), Value::Float(3.5));
        obj.insert("wet".to_string(), Value::Float(0.66));
        let args = [
            Value::Object(vm.heap.alloc(obj)),
            Value::None,
            Value::None,
        ];

        let (rate, depth, mix) = VM::parse_vibrato_params(&args);
        assert_eq!(rate, 4.6);
        assert!((depth - 0.0035).abs() < 1e-9);
        assert_eq!(mix, 0.66);
    }

    #[test]
    fn test_parse_gate_params_supports_positional_args() {
        let args = [
            Value::Float(-42.0),
            Value::Float(0.006),
            Value::Float(0.11),
            Value::Float(0.15),
            Value::Float(0.75),
        ];

        let (threshold, attack, release, range, mix) = VM::parse_gate_params(&args);
        assert_eq!(threshold, -42.0);
        assert_eq!(attack, 0.006);
        assert_eq!(release, 0.11);
        assert_eq!(range, 0.15);
        assert_eq!(mix, 0.75);
    }

    #[test]
    fn test_parse_gate_params_supports_object_args() {
        let vm = VM::new();
        let mut obj = HashMap::new();
        obj.insert("thresh".to_string(), Value::Float(-34.0));
        obj.insert("attack".to_string(), Value::Float(0.003));
        obj.insert("release".to_string(), Value::Float(0.09));
        obj.insert("floor".to_string(), Value::Float(0.12));
        obj.insert("wet".to_string(), Value::Float(0.66));
        let args = [
            Value::Object(vm.heap.alloc(obj)),
            Value::None,
            Value::None,
            Value::None,
            Value::None,
        ];

        let (threshold, attack, release, range, mix) = VM::parse_gate_params(&args);
        assert_eq!(threshold, -34.0);
        assert_eq!(attack, 0.003);
        assert_eq!(release, 0.09);
        assert_eq!(range, 0.12);
        assert_eq!(mix, 0.66);
    }

    #[test]
    fn test_parse_exciter_params_supports_positional_args() {
        let args = [
            Value::Float(0.8),
            Value::Float(5200.0),
            Value::Float(0.4),
            Value::Float(0.9),
        ];
        let (amount, cutoff, mix, color) = VM::parse_exciter_params(&args);
        assert_eq!(amount, 0.8);
        assert_eq!(cutoff, 5200.0);
        assert_eq!(mix, 0.4);
        assert_eq!(color, 0.9);
    }

    #[test]
    fn test_parse_exciter_params_supports_object_args() {
        let vm = VM::new();
        let mut obj = HashMap::new();
        obj.insert("harmonics".to_string(), Value::Float(0.65));
        obj.insert("tone".to_string(), Value::Float(6100.0));
        obj.insert("wet".to_string(), Value::Float(0.35));
        obj.insert("color".to_string(), Value::Float(0.72));
        let args = [
            Value::Object(vm.heap.alloc(obj)),
            Value::None,
            Value::None,
            Value::None,
        ];
        let (amount, cutoff, mix, color) = VM::parse_exciter_params(&args);
        assert_eq!(amount, 0.65);
        assert_eq!(cutoff, 6100.0);
        assert_eq!(mix, 0.35);
        assert_eq!(color, 0.72);
    }

    #[test]
    fn test_parse_deess_params_supports_positional_args() {
        let args = [
            Value::Float(6200.0),
            Value::Float(-30.0),
            Value::Float(5.5),
            Value::Float(0.003),
            Value::Float(0.10),
            Value::Float(0.7),
        ];
        let (cutoff, threshold, ratio, attack, release, mix) = VM::parse_deess_params(&args);
        assert_eq!(cutoff, 6200.0);
        assert_eq!(threshold, -30.0);
        assert_eq!(ratio, 5.5);
        assert_eq!(attack, 0.003);
        assert_eq!(release, 0.10);
        assert_eq!(mix, 0.7);
    }

    #[test]
    fn test_parse_deess_params_supports_object_args() {
        let vm = VM::new();
        let mut obj = HashMap::new();
        obj.insert("freq".to_string(), Value::Float(7000.0));
        obj.insert("thresh".to_string(), Value::Float(-24.0));
        obj.insert("ratio".to_string(), Value::Float(6.0));
        obj.insert("attack".to_string(), Value::Float(0.0025));
        obj.insert("release".to_string(), Value::Float(0.09));
        obj.insert("wet".to_string(), Value::Float(0.65));
        let args = [
            Value::Object(vm.heap.alloc(obj)),
            Value::None,
            Value::None,
            Value::None,
            Value::None,
            Value::None,
        ];

        let (cutoff, threshold, ratio, attack, release, mix) = VM::parse_deess_params(&args);
        assert_eq!(cutoff, 7000.0);
        assert_eq!(threshold, -24.0);
        assert_eq!(ratio, 6.0);
        assert_eq!(attack, 0.0025);
        assert_eq!(release, 0.09);
        assert_eq!(mix, 0.65);
    }

    #[test]
    fn test_parse_transient_params_supports_positional_args() {
        let args = [
            Value::Float(0.9),
            Value::Float(-0.25),
            Value::Float(0.55),
        ];
        let (attack, sustain, mix) = VM::parse_transient_params(&args);
        assert_eq!(attack, 0.9);
        assert_eq!(sustain, -0.25);
        assert_eq!(mix, 0.55);
    }

    #[test]
    fn test_parse_transient_params_supports_object_args() {
        let vm = VM::new();
        let mut obj = HashMap::new();
        obj.insert("punch".to_string(), Value::Float(0.75));
        obj.insert("body".to_string(), Value::Float(-0.30));
        obj.insert("wet".to_string(), Value::Float(0.66));
        let args = [
            Value::Object(vm.heap.alloc(obj)),
            Value::None,
            Value::None,
        ];

        let (attack, sustain, mix) = VM::parse_transient_params(&args);
        assert_eq!(attack, 0.75);
        assert_eq!(sustain, -0.30);
        assert_eq!(mix, 0.66);
    }

    #[test]
    fn test_parse_wavefold_params_supports_positional_args() {
        let args = [
            Value::Float(3.2),
            Value::Float(0.18),
            Value::Float(0.42),
            Value::Float(4.0),
        ];
        let (amount, symmetry, mix, oversample) = VM::parse_wavefold_params(&args);
        assert_eq!(amount, 3.2);
        assert_eq!(symmetry, 0.18);
        assert_eq!(mix, 0.42);
        assert_eq!(oversample, 4);
    }

    #[test]
    fn test_parse_wavefold_params_supports_object_args() {
        let vm = VM::new();
        let mut obj = HashMap::new();
        obj.insert("fold".to_string(), Value::Float(2.6));
        obj.insert("bias".to_string(), Value::Float(-0.12));
        obj.insert("wet".to_string(), Value::Float(0.55));
        obj.insert("quality".to_string(), Value::Float(6.0));
        let args = [
            Value::Object(vm.heap.alloc(obj)),
            Value::None,
            Value::None,
            Value::None,
        ];
        let (amount, symmetry, mix, oversample) = VM::parse_wavefold_params(&args);
        assert_eq!(amount, 2.6);
        assert_eq!(symmetry, -0.12);
        assert_eq!(mix, 0.55);
        assert_eq!(oversample, 6);
    }

    #[test]
    fn test_parse_tilt_params_supports_positional_args() {
        let args = [
            Value::Float(6.0),
            Value::Float(1800.0),
            Value::Float(0.62),
        ];
        let (amount, pivot, mix) = VM::parse_tilt_params(&args);
        assert_eq!(amount, 6.0);
        assert_eq!(pivot, 1800.0);
        assert_eq!(mix, 0.62);
    }

    #[test]
    fn test_parse_tilt_params_supports_object_args() {
        let vm = VM::new();
        let mut obj = HashMap::new();
        obj.insert("db".to_string(), Value::Float(-4.0));
        obj.insert("pivot".to_string(), Value::Float(950.0));
        obj.insert("wet".to_string(), Value::Float(0.48));
        let args = [
            Value::Object(vm.heap.alloc(obj)),
            Value::None,
            Value::None,
        ];

        let (amount, pivot, mix) = VM::parse_tilt_params(&args);
        assert_eq!(amount, -4.0);
        assert_eq!(pivot, 950.0);
        assert_eq!(mix, 0.48);
    }

    #[test]
    fn test_parse_drive_params_supports_mix() {
        let args = [Value::Float(2.4), Value::Float(0.35)];
        let (amount, mix) = VM::parse_drive_params(&args);
        assert_eq!(amount, 2.4);
        assert_eq!(mix, 0.35);
    }

    #[test]
    fn test_parse_drive_params_supports_object_mix() {
        let vm = VM::new();
        let mut obj = HashMap::new();
        obj.insert("drive".to_string(), Value::Float(1.8));
        obj.insert("wet".to_string(), Value::Float(0.22));
        let args = [Value::Object(vm.heap.alloc(obj)), Value::None];

        let (amount, mix) = VM::parse_drive_params(&args);
        assert_eq!(amount, 1.8);
        assert_eq!(mix, 0.22);
    }

    #[test]
    fn test_parse_saturate_params_supports_string_mode_and_mix() {
        let args = [
            Value::Float(0.7),
            Value::String(Rc::from("tube")),
            Value::Float(0.45),
        ];
        let (amount, mode, mix) = VM::parse_saturate_params(&args);
        assert_eq!(amount, 0.7);
        assert!(matches!(mode, crate::stdlib::SaturateMode::Tube));
        assert_eq!(mix, 0.45);
    }

    #[test]
    fn test_parse_saturate_params_supports_object_mode() {
        let vm = VM::new();
        let mut obj = HashMap::new();
        obj.insert("saturation".to_string(), Value::Float(0.55));
        obj.insert("mode".to_string(), Value::String(Rc::from("hard")));
        obj.insert("mix".to_string(), Value::Float(0.30));
        let args = [Value::Object(vm.heap.alloc(obj)), Value::None, Value::None];

        let (amount, mode, mix) = VM::parse_saturate_params(&args);
        assert_eq!(amount, 0.55);
        assert!(matches!(mode, crate::stdlib::SaturateMode::Hard));
        assert_eq!(mix, 0.30);
    }

    #[test]
    fn test_random_sequence_reproducible_with_seed() {
        let mut vm_a = VM::new();
        vm_a.set_random_seed(42);
        let random_a = *vm_a.natives.get("random").expect("random should exist");

        let mut seq_a = Vec::new();
        for _ in 0..4 {
            let out = (random_a.func)(&mut vm_a, &[Value::None, Value::None]).expect("random() should succeed");
            seq_a.push(out.as_float().expect("random() should return number"));
        }

        let mut vm_b = VM::new();
        vm_b.set_random_seed(42);
        let random_b = *vm_b.natives.get("random").expect("random should exist");

        let mut seq_b = Vec::new();
        for _ in 0..4 {
            let out = (random_b.func)(&mut vm_b, &[Value::None, Value::None]).expect("random() should succeed");
            seq_b.push(out.as_float().expect("random() should return number"));
        }

        assert_eq!(seq_a, seq_b, "same seed should produce identical random sequence");
    }

    #[test]
    fn test_seed_native_resets_random_sequence() {
        let mut vm = VM::new();
        let seed = *vm.natives.get("seed").expect("seed should exist");
        let random = *vm.natives.get("random").expect("random should exist");

        (seed.func)(&mut vm, &[Value::Int(99)]).expect("seed(99) should succeed");
        let first = (random.func)(&mut vm, &[Value::None, Value::None])
            .expect("random() should succeed")
            .as_float()
            .expect("random should return float");

        (seed.func)(&mut vm, &[Value::Int(99)]).expect("seed(99) should succeed");
        let second = (random.func)(&mut vm, &[Value::None, Value::None])
            .expect("random() should succeed")
            .as_float()
            .expect("random should return float");

        assert!(
            (first - second).abs() < 1e-12,
            "seeding should reset random sequence: first={}, second={}",
            first,
            second
        );
    }

    #[test]
    fn test_apply_pattern_transform_swing_delays_offbeats() {
        let mut vm = VM::new();
        let pattern = PatternValue {
            elements: vec![
                PatternEvent::Note {
                    pitch: Value::Pitch { midi: 60, cents: 0 },
                    duration: Value::Duration(DurationRepr::Beats(0.5)),
                    velocity: 0.8,
                    offset: 0.0,
                    pan: None,
                    expression: NoteExpression::default(),
                },
                PatternEvent::Note {
                    pitch: Value::Pitch { midi: 62, cents: 0 },
                    duration: Value::Duration(DurationRepr::Beats(0.5)),
                    velocity: 0.8,
                    offset: 0.5,
                    pan: None,
                    expression: NoteExpression::default(),
                },
            ],
        };
        let gc = vm.heap.alloc(pattern);
        let mut transform = HashMap::new();
        transform.insert("amount".to_string(), Value::Float(1.0));

        let out = vm
            .apply_pattern_transform(gc, &transform, "swing")
            .expect("swing transform should succeed");
        let Value::Pattern(swung) = out else {
            panic!("expected pattern result");
        };

        match &swung.elements[0] {
            PatternEvent::Note { offset, .. } => assert!((*offset - 0.0).abs() < 1e-9),
            _ => panic!("expected note"),
        }
        match &swung.elements[1] {
            PatternEvent::Note { offset, .. } => assert!((*offset - 0.75).abs() < 1e-9),
            _ => panic!("expected note"),
        }
    }

    #[test]
    fn test_apply_pattern_transform_quantize_snaps_to_grid() {
        let mut vm = VM::new();
        let pattern = PatternValue {
            elements: vec![PatternEvent::Note {
                pitch: Value::Pitch { midi: 60, cents: 0 },
                duration: Value::Duration(DurationRepr::Beats(0.25)),
                velocity: 0.8,
                offset: 0.37,
                pan: None,
                expression: NoteExpression::default(),
            }],
        };
        let gc = vm.heap.alloc(pattern);
        let mut transform = HashMap::new();
        transform.insert("grid".to_string(), Value::Float(0.25));
        transform.insert("strength".to_string(), Value::Float(1.0));

        let out = vm
            .apply_pattern_transform(gc, &transform, "quantize")
            .expect("quantize transform should succeed");
        let Value::Pattern(quantized) = out else {
            panic!("expected pattern result");
        };

        match &quantized.elements[0] {
            PatternEvent::Note { offset, .. } => assert!((*offset - 0.25).abs() < 1e-9),
            _ => panic!("expected note"),
        }
    }

    #[test]
    fn test_apply_pattern_transform_humanize_is_seed_reproducible() {
        let pattern = PatternValue {
            elements: vec![
                PatternEvent::Note {
                    pitch: Value::Pitch { midi: 60, cents: 0 },
                    duration: Value::Duration(DurationRepr::Beats(0.5)),
                    velocity: 0.7,
                    offset: 0.0,
                    pan: None,
                    expression: NoteExpression::default(),
                },
                PatternEvent::Chord {
                    pitches: vec![
                        Value::Pitch { midi: 64, cents: 0 },
                        Value::Pitch { midi: 67, cents: 0 },
                    ],
                    duration: Value::Duration(DurationRepr::Beats(0.5)),
                    velocity: 0.75,
                    offset: 0.5,
                    pan: None,
                    expression: NoteExpression::default(),
                },
            ],
        };

        let mut vm_a = VM::new();
        vm_a.set_random_seed(2026);
        let pattern_a = vm_a.heap.alloc(pattern.clone());
        let mut transform = HashMap::new();
        transform.insert("time_jitter".to_string(), Value::Float(0.02));
        transform.insert("velocity_jitter".to_string(), Value::Float(0.10));
        let out_a = vm_a
            .apply_pattern_transform(pattern_a, &transform, "humanize")
            .expect("humanize transform should succeed");

        let mut vm_b = VM::new();
        vm_b.set_random_seed(2026);
        let pattern_b = vm_b.heap.alloc(pattern);
        let out_b = vm_b
            .apply_pattern_transform(pattern_b, &transform, "humanize")
            .expect("humanize transform should succeed");

        let Value::Pattern(pa) = out_a else {
            panic!("expected pattern result");
        };
        let Value::Pattern(pb) = out_b else {
            panic!("expected pattern result");
        };

        assert_eq!(pa.elements.len(), pb.elements.len());
        for (a, b) in pa.elements.iter().zip(pb.elements.iter()) {
            match (a, b) {
                (
                    PatternEvent::Note { velocity: va, offset: oa, .. },
                    PatternEvent::Note { velocity: vb, offset: ob, .. },
                ) => {
                    assert!((va - vb).abs() < 1e-12);
                    assert!((oa - ob).abs() < 1e-12);
                }
                (
                    PatternEvent::Chord { velocity: va, offset: oa, .. },
                    PatternEvent::Chord { velocity: vb, offset: ob, .. },
                ) => {
                    assert!((va - vb).abs() < 1e-12);
                    assert!((oa - ob).abs() < 1e-12);
                }
                _ => panic!("mismatched event types"),
            }
        }
    }

    #[test]
    fn test_set_bus_effects_connects_effect_node() {
        use std::rc::Rc;

        let mut vm = VM::new().with_audio(AudioConfig {
            sample_rate: 44100.0,
            block_size: 256,
            channels: 2,
            max_voices: 64,
        });

        let mut chunk = Chunk::new("set_bus_effects");
        let bus_name_idx = chunk.add_constant(Value::String(Rc::from("fx_bus")));
        let lpf_name_idx = chunk.add_constant(Value::String(Rc::from("lpf")));
        let cutoff_idx = chunk.add_constant(Value::Float(800.0));

        // bus fx_bus { ... }
        chunk.write(OpCode::Const as u8, 1);
        chunk.write(bus_name_idx as u8, 1);
        chunk.write(OpCode::MakeBus as u8, 1);

        // lpf(800)
        chunk.write(OpCode::GetGlobal as u8, 1);
        chunk.write_u16(lpf_name_idx, 1);
        chunk.write(OpCode::Const as u8, 1);
        chunk.write(cutoff_idx as u8, 1);
        chunk.write(OpCode::Call as u8, 1);
        chunk.write(1, 1); // arg_count

        // bus -> lpf(800)
        chunk.write(OpCode::SetBusEffects as u8, 1);
        chunk.write(OpCode::Return as u8, 1);

        let result = vm.run(&chunk).expect("dispatch should run");
        assert!(matches!(result, Value::Bus(_)));

        let audio = vm.audio.as_ref().expect("audio engine should be present");
        let bus = audio.graph.get_bus("fx_bus").expect("bus should exist");
        let effect_chain = bus.effect_chain.expect("effect chain should be connected");
        assert_ne!(effect_chain, bus.summing_node, "effect chain should not be the summing node");
    }

    #[test]
    fn test_set_bus_effects_requires_signal_effect() {
        use std::rc::Rc;

        let mut vm = VM::new().with_audio(AudioConfig {
            sample_rate: 44100.0,
            block_size: 256,
            channels: 2,
            max_voices: 64,
        });

        let mut chunk = Chunk::new("set_bus_effects_type_error");
        let bus_name_idx = chunk.add_constant(Value::String(Rc::from("fx_bus")));
        let one_idx = chunk.add_constant(Value::Int(1));

        chunk.write(OpCode::Const as u8, 1);
        chunk.write(bus_name_idx as u8, 1);
        chunk.write(OpCode::MakeBus as u8, 1);

        // Invalid: effect must be Signal
        chunk.write(OpCode::Const as u8, 1);
        chunk.write(one_idx as u8, 1);
        chunk.write(OpCode::SetBusEffects as u8, 1);
        chunk.write(OpCode::Return as u8, 1);

        let err = vm.run(&chunk).expect_err("SetBusEffects should reject non-signal effect");
        assert!(
            err.to_string().contains("expects Signal"),
            "unexpected error: {}",
            err
        );
    }

    #[test]
    fn test_make_duck_retargets_bus_output_chain() {
        use std::rc::Rc;

        let mut vm = VM::new().with_audio(AudioConfig {
            sample_rate: 44100.0,
            block_size: 256,
            channels: 2,
            max_voices: 64,
        });

        let mut chunk = Chunk::new("make_duck_bus");
        let drum_name_idx = chunk.add_constant(Value::String(Rc::from("drum_bus")));
        let bass_name_idx = chunk.add_constant(Value::String(Rc::from("bass_bus")));
        let drum_var_idx = chunk.add_constant(Value::String(Rc::from("drum")));
        let bass_var_idx = chunk.add_constant(Value::String(Rc::from("bass")));
        let amount_idx = chunk.add_constant(Value::Float(-9.0));
        let attack_idx = chunk.add_constant(Value::Float(0.005));
        let release_idx = chunk.add_constant(Value::Float(0.12));

        // drum = make_bus("drum_bus")
        chunk.write(OpCode::Const as u8, 1);
        chunk.write(drum_name_idx as u8, 1);
        chunk.write(OpCode::MakeBus as u8, 1);
        chunk.write(OpCode::DefineGlobal as u8, 1);
        chunk.write_u16(drum_var_idx, 1);

        // bass = make_bus("bass_bus")
        chunk.write(OpCode::Const as u8, 1);
        chunk.write(bass_name_idx as u8, 1);
        chunk.write(OpCode::MakeBus as u8, 1);
        chunk.write(OpCode::DefineGlobal as u8, 1);
        chunk.write_u16(bass_var_idx, 1);

        // duck { trigger: drum, target: bass, amount: -9, attack: 5ms, release: 120ms }
        chunk.write(OpCode::GetGlobal as u8, 1);
        chunk.write_u16(drum_var_idx, 1);
        chunk.write(OpCode::GetGlobal as u8, 1);
        chunk.write_u16(bass_var_idx, 1);
        chunk.write(OpCode::Const as u8, 1);
        chunk.write(amount_idx as u8, 1);
        chunk.write(OpCode::Const as u8, 1);
        chunk.write(attack_idx as u8, 1);
        chunk.write(OpCode::Const as u8, 1);
        chunk.write(release_idx as u8, 1);
        chunk.write(OpCode::MakeDuck as u8, 1);
        chunk.write(OpCode::Return as u8, 1);

        let result = vm.run(&chunk).expect("dispatch should run");
        assert!(matches!(result, Value::Bus(_)));

        let audio = vm.audio.as_ref().expect("audio engine should be present");
        let drum_bus = audio.graph.get_bus("drum_bus").expect("drum bus should exist");
        let bass_bus = audio.graph.get_bus("bass_bus").expect("bass bus should exist");
        let left_out = bass_bus.effect_chain.expect("the duck must become the bass bus's left output");
        let right_out = bass_bus.effect_chain_r.expect("the duck must become the bass bus's right output");
        let ducker_node = audio.graph.node_inputs(left_out).unwrap()[0];
        assert_eq!(
            audio.graph.node_inputs(right_out).unwrap(),
            &[ducker_node],
            "both bass bus outputs must read the one duck"
        );
        assert_eq!(
            audio.graph.node_inputs(ducker_node).unwrap(),
            &[drum_bus.summing_node, drum_bus.summing_node_r, bass_bus.summing_node, bass_bus.summing_node_r],
            "the duck must read both sides of the trigger bus, then both sides of the target bus"
        );
    }

    #[test]
    fn test_send_to_bus_requires_signal_source() {
        use std::rc::Rc;

        let mut vm = VM::new().with_audio(AudioConfig {
            sample_rate: 44100.0,
            block_size: 256,
            channels: 2,
            max_voices: 64,
        });

        let mut chunk = Chunk::new("send_to_bus_type_error");
        let bus_name_idx = chunk.add_constant(Value::String(Rc::from("fx_bus")));
        let bus_var_idx = chunk.add_constant(Value::String(Rc::from("bus")));
        let one_idx = chunk.add_constant(Value::Int(1));

        // bus = make_bus("fx_bus")
        chunk.write(OpCode::Const as u8, 1);
        chunk.write(bus_name_idx as u8, 1);
        chunk.write(OpCode::MakeBus as u8, 1);
        chunk.write(OpCode::DefineGlobal as u8, 1);
        chunk.write_u16(bus_var_idx, 1);

        // Invalid: source must be Signal
        chunk.write(OpCode::Const as u8, 1);
        chunk.write(one_idx as u8, 1);
        chunk.write(OpCode::GetGlobal as u8, 1);
        chunk.write_u16(bus_var_idx, 1);
        chunk.write(OpCode::SendToBus as u8, 1);
        chunk.write(OpCode::Return as u8, 1);

        let err = vm.run(&chunk).expect_err("SendToBus should reject non-signal source");
        assert!(
            err.to_string().contains("expects Signal source"),
            "unexpected error: {}",
            err
        );
    }

    #[test]
    fn test_send_native_errors_for_missing_bus() {
        let mut vm = VM::new().with_audio(AudioConfig {
            sample_rate: 44100.0,
            block_size: 256,
            channels: 2,
            max_voices: 64,
        });

        let native = *vm.natives.get("send").expect("send native should exist");
        let ghost_bus = Value::Bus(vm.heap.alloc(BusValue {
            name: "ghost_bus".to_string(),
            node_id: SignalId(0),
        }));

        let err = (native.func)(&mut vm, &[Value::Signal(SignalId(1)), ghost_bus])
            .expect_err("send() should fail if bus doesn't exist");
        assert!(
            err.to_string().contains("bus not found"),
            "unexpected error: {}",
            err
        );
    }

    #[test]
    fn send_native_accepts_deferred_track_name() {
        let mut vm = VM::new().with_audio(AudioConfig {
            sample_rate: 44100.0,
            block_size: 256,
            channels: 2,
            max_voices: 64,
        });
        let native = *vm.natives.get("send").expect("send native should exist");
        let bus = Value::Bus(vm.heap.alloc(BusValue {
            name: "delay".to_string(),
            node_id: SignalId(1),
        }));
        let source = Value::String(Rc::from("phrase_lane_3"));

        (native.func)(&mut vm, &[source, bus, Value::Float(0.5)]).expect("deferred send");
        assert_eq!(vm.bus_track_routes.get("delay"), None);
        assert_eq!(
            vm.bus_track_sends.get("delay"),
            Some(&vec![("phrase_lane_3".to_string(), 0.5)]),
        );
    }

    #[test]
    fn route_sample_preserves_audio_and_strip_metadata() {
        let mut vm = VM::new().with_audio(AudioConfig {
            sample_rate: 44100.0,
            block_size: 256,
            channels: 2,
            max_voices: 64,
        });
        let native = *vm
            .natives
            .get("route_sample")
            .expect("route_sample native should exist");
        let data = std::sync::Arc::new(crate::audio::sample::SampleData::empty());
        let sample = Value::Sample(vm.heap.alloc(SampleValue {
            data: data.clone(),
            name: "voice".to_string(),
            strip: ClipStripSpec {
                volume: 0.4,
                pan: -0.25,
                inserts: vec![SignalId(7)],
                envelope: None,
            },
            route_bus: None,
            follow: None,
        }));
        let bus = Value::Bus(vm.heap.alloc(BusValue {
            name: "phrase_lane_2".to_string(),
            node_id: SignalId(9),
        }));

        let routed = (native.func)(&mut vm, &[sample, bus]).expect("route sample");
        let routed = routed.as_sample().expect("Sample result");
        assert!(std::sync::Arc::ptr_eq(&routed.data, &data));
        assert_eq!(routed.name, "voice");
        assert_eq!(routed.strip.volume, 0.4);
        assert_eq!(routed.strip.pan, -0.25);
        assert_eq!(routed.strip.inserts, vec![SignalId(7)]);
        assert_eq!(routed.route_bus.as_deref(), Some("phrase_lane_2"));
    }

    #[test]
    fn test_set_index_updates_array_without_mutating_original() {
        use std::rc::Rc;

        let mut vm = VM::new();
        let mut chunk = Chunk::new("set_index_cow");

        let one = chunk.add_constant(Value::Int(1));
        let zero = chunk.add_constant(Value::Int(0));
        let nine = chunk.add_constant(Value::Int(9));
        let arr_name = chunk.add_constant(Value::String(Rc::from("arr")));
        let arr2_name = chunk.add_constant(Value::String(Rc::from("arr2")));

        // arr = [1]
        chunk.write(OpCode::Const as u8, 1);
        chunk.write(one as u8, 1);
        chunk.write(OpCode::MakeArray as u8, 1);
        chunk.write_u16(1, 1);
        chunk.write(OpCode::DefineGlobal as u8, 1);
        chunk.write_u16(arr_name, 1);

        // arr2 = arr[0] <- 9
        chunk.write(OpCode::GetGlobal as u8, 1);
        chunk.write_u16(arr_name, 1);
        chunk.write(OpCode::Const as u8, 1);
        chunk.write(zero as u8, 1);
        chunk.write(OpCode::Const as u8, 1);
        chunk.write(nine as u8, 1);
        chunk.write(OpCode::SetIndex as u8, 1);
        chunk.write(OpCode::DefineGlobal as u8, 1);
        chunk.write_u16(arr2_name, 1);

        // Read arr[0]
        chunk.write(OpCode::GetGlobal as u8, 1);
        chunk.write_u16(arr_name, 1);
        chunk.write(OpCode::Const as u8, 1);
        chunk.write(zero as u8, 1);
        chunk.write(OpCode::GetIndex as u8, 1);

        // Read arr2[0]
        chunk.write(OpCode::GetGlobal as u8, 1);
        chunk.write_u16(arr2_name, 1);
        chunk.write(OpCode::Const as u8, 1);
        chunk.write(zero as u8, 1);
        chunk.write(OpCode::GetIndex as u8, 1);

        // Return [arr[0], arr2[0]]
        chunk.write(OpCode::MakeArray as u8, 1);
        chunk.write_u16(2, 1);
        chunk.write(OpCode::Return as u8, 1);

        let result = vm.run(&chunk).expect("SetIndex should produce a new array");
        let pair = match result {
            Value::Array(values) => values,
            other => panic!("expected array result, got {}", other.type_name()),
        };
        assert_eq!(pair.len(), 2);
        assert_eq!(pair[0], Value::Int(1), "original array should remain unchanged");
        assert_eq!(pair[1], Value::Int(9), "updated array should contain new value");
    }

    #[test]
    fn test_set_property_updates_object_without_mutating_original() {
        use std::rc::Rc;

        let mut vm = VM::new();
        let mut chunk = Chunk::new("set_property_cow");

        let key = chunk.add_constant(Value::String(Rc::from("tone")));
        let v1 = chunk.add_constant(Value::Int(1));
        let v2 = chunk.add_constant(Value::Int(2));
        let obj_name = chunk.add_constant(Value::String(Rc::from("obj")));
        let obj2_name = chunk.add_constant(Value::String(Rc::from("obj2")));

        // obj = { tone: 1 }
        chunk.write(OpCode::Const as u8, 1);
        chunk.write(key as u8, 1);
        chunk.write(OpCode::Const as u8, 1);
        chunk.write(v1 as u8, 1);
        chunk.write(OpCode::MakeObject as u8, 1);
        chunk.write_u16(1, 1);
        chunk.write(OpCode::DefineGlobal as u8, 1);
        chunk.write_u16(obj_name, 1);

        // obj2 = obj.tone <- 2
        chunk.write(OpCode::GetGlobal as u8, 1);
        chunk.write_u16(obj_name, 1);
        chunk.write(OpCode::Const as u8, 1);
        chunk.write(v2 as u8, 1);
        chunk.write(OpCode::SetProperty as u8, 1);
        chunk.write_u16(key, 1);
        chunk.write(OpCode::DefineGlobal as u8, 1);
        chunk.write_u16(obj2_name, 1);

        // Read obj.tone
        chunk.write(OpCode::GetGlobal as u8, 1);
        chunk.write_u16(obj_name, 1);
        chunk.write(OpCode::GetProperty as u8, 1);
        chunk.write_u16(key, 1);

        // Read obj2.tone
        chunk.write(OpCode::GetGlobal as u8, 1);
        chunk.write_u16(obj2_name, 1);
        chunk.write(OpCode::GetProperty as u8, 1);
        chunk.write_u16(key, 1);

        // Return [obj.tone, obj2.tone]
        chunk.write(OpCode::MakeArray as u8, 1);
        chunk.write_u16(2, 1);
        chunk.write(OpCode::Return as u8, 1);

        let result = vm.run(&chunk).expect("SetProperty should produce a new object");
        let pair = match result {
            Value::Array(values) => values,
            other => panic!("expected array result, got {}", other.type_name()),
        };
        assert_eq!(pair.len(), 2);
        assert_eq!(pair[0], Value::Int(1), "original object should remain unchanged");
        assert_eq!(pair[1], Value::Int(2), "updated object should contain new property value");
    }

    #[test]
    fn drum_constructors_keep_their_argument() {
        use crate::audio::DrumModel;
        let mut vm = VM::new().with_audio(AudioConfig {
            sample_rate: 44100.0,
            block_size: 256,
            channels: 2,
            max_voices: 64,
        });
        let mut call = |name: &str, args: &[Value]| {
            let native = *vm.natives.get(name).expect("drum native should exist");
            match (native.func)(&mut vm, args).expect("drum native should work") {
                Value::DrumSynth { model } => model,
                other => panic!("{name}() should return a DrumSynth, got {}", other.type_name()),
            }
        };
        assert_eq!(call("kick", &[Value::Float(0.9)]), DrumModel::kick(0.9));
        assert_eq!(call("kick", &[]), DrumModel::kick(0.3));
        assert_eq!(call("snare", &[Value::Float(0.82)]), DrumModel::snare(0.82));
        assert_eq!(call("snare", &[]), DrumModel::snare(0.5));
        assert_eq!(call("hat", &[Value::Float(0.3)]), DrumModel::hat(0.3));
        assert_eq!(call("hat", &[]), DrumModel::hat(0.05));
    }

    // ─── Sprint 458: compound lvalue assignment ───────────────────────────────

    /// `var x = 1; x = 42; x` evaluates to 42.
    ///
    /// Bytecode sequence:
    ///   Const(1)           → push 1
    ///   (local slot 0 = x via callee convention: value is already on stack)
    ///   Const(42)          → push 42
    ///   SetLocal(0)        → peek stack top (42), store in slot 0; stack stays [1, 42]
    ///   Pop                → discard assignment result; stack = [1]
    ///   GetLocal(0)        → push slot 0 (42); stack = [1, 42]
    ///   Return             → return 42
    ///
    /// Note: locals live above the function base pointer (frame.slot).
    /// In the main frame the base pointer is 1 (slot 0 = the closure itself).
    #[test]
    fn feature_var_simple_reassign() {
        let mut vm = VM::new();
        let mut chunk = Chunk::new("var_reassign");

        let v1 = chunk.add_constant(Value::Int(1));
        let v42 = chunk.add_constant(Value::Int(42));

        // push 1 (this becomes local slot 0 relative to frame base)
        chunk.write(OpCode::Const as u8, 1);
        chunk.write(v1 as u8, 1);

        // push 42
        chunk.write(OpCode::Const as u8, 1);
        chunk.write(v42 as u8, 1);

        // SetLocal slot 0 — peek top (42), write to slot 0
        chunk.write(OpCode::SetLocal as u8, 1);
        chunk.write(0, 1);

        // Pop — discard SetLocal's peeked value
        chunk.write(OpCode::Pop as u8, 1);

        // GetLocal slot 0 — read mutated value
        chunk.write(OpCode::GetLocal as u8, 1);
        chunk.write(0, 1);

        chunk.write(OpCode::Return as u8, 1);

        let result = vm.run(&chunk).expect("var reassign should succeed");
        assert_eq!(result, Value::Int(42), "reassigned variable should return 42");
    }

    /// `var arr = [1, 2, 3]; arr[1] = 99; arr[1]` evaluates to 99.
    ///
    /// The VM call convention places the closure at `stack[bp+0]` and the first
    /// user local at `stack[bp+1]`.  In the raw bytecode we push a dummy None at
    /// slot 0 to mimic the compiler's `add_local("", None)` reservation, so the
    /// array ends up at slot 1.
    ///
    /// Bytecode:
    ///   None               → [closure, None]      (dummy closure slot)
    ///   MakeArray(3)       → [closure, None, arr]  arr at bp+2? No — see below.
    ///
    /// Actually: the VM frame bp=0, stack[0]=closure (pushed in run()).
    /// We push None as a placeholder (slot 0 relative to stack top before,
    /// but actually at index 1 in the stack).
    /// The array goes to stack[2] = bp+2.
    ///
    /// Simpler: don't use a placeholder. Just build the array and use slot 1
    /// (stack index 1 = bp+1) since the array is pushed right after the closure.
    #[test]
    fn feature_array_index_assign() {
        let mut vm = VM::new();
        let mut chunk = Chunk::new("arr_index_assign");

        let v1 = chunk.add_constant(Value::Int(1));
        let v2 = chunk.add_constant(Value::Int(2));
        let v3 = chunk.add_constant(Value::Int(3));
        let idx1 = chunk.add_constant(Value::Int(1));
        let v99 = chunk.add_constant(Value::Int(99));

        // Build [1, 2, 3] — this becomes stack[1] (bp+1) since stack[0]=closure.
        chunk.write(OpCode::Const as u8, 1); chunk.write(v1 as u8, 1);
        chunk.write(OpCode::Const as u8, 1); chunk.write(v2 as u8, 1);
        chunk.write(OpCode::Const as u8, 1); chunk.write(v3 as u8, 1);
        chunk.write(OpCode::MakeArray as u8, 1); chunk.write_u16(3, 1);
        // stack: [closure, [1,2,3]]  — arr is at bp+1 = slot 1

        // arr[1] = 99  →  GetLocal(1), idx, val, SetIndex, SetLocal(1), Pop
        chunk.write(OpCode::GetLocal as u8, 1); chunk.write(1, 1);
        chunk.write(OpCode::Const as u8, 1);    chunk.write(idx1 as u8, 1);
        chunk.write(OpCode::Const as u8, 1);    chunk.write(v99 as u8, 1);
        chunk.write(OpCode::SetIndex as u8, 1);
        chunk.write(OpCode::SetLocal as u8, 1); chunk.write(1, 1);
        chunk.write(OpCode::Pop as u8, 1);

        // arr[1]  →  GetLocal(1), idx, GetIndex
        chunk.write(OpCode::GetLocal as u8, 1); chunk.write(1, 1);
        chunk.write(OpCode::Const as u8, 1);    chunk.write(idx1 as u8, 1);
        chunk.write(OpCode::GetIndex as u8, 1);

        chunk.write(OpCode::Return as u8, 1);

        let result = vm.run(&chunk).expect("array index assign should succeed");
        assert_eq!(result, Value::Int(99), "arr[1] after arr[1]=99 should be 99");
    }

    /// `var obj = {a: 1}; obj.a = 42; obj.a` evaluates to 42.
    ///
    /// Same slot-1 convention as `feature_array_index_assign`: the object ends
    /// up at `stack[bp+1]` immediately after the MakeObject, so we use slot 1.
    #[test]
    fn feature_obj_prop_assign() {
        use std::rc::Rc;
        let mut vm = VM::new();
        let mut chunk = Chunk::new("obj_prop_assign");

        let key_a = chunk.add_constant(Value::String(Rc::from("a")));
        let v1 = chunk.add_constant(Value::Int(1));
        let v42 = chunk.add_constant(Value::Int(42));

        // Build {a: 1} — ends up at stack[1] = bp+1 = slot 1
        chunk.write(OpCode::Const as u8, 1); chunk.write(key_a as u8, 1);
        chunk.write(OpCode::Const as u8, 1); chunk.write(v1 as u8, 1);
        chunk.write(OpCode::MakeObject as u8, 1); chunk.write_u16(1, 1);
        // stack: [closure, {a:1}]

        // obj.a = 42  →  GetLocal(1), val, SetProperty("a"), SetLocal(1), Pop
        chunk.write(OpCode::GetLocal as u8, 1); chunk.write(1, 1);
        chunk.write(OpCode::Const as u8, 1);    chunk.write(v42 as u8, 1);
        chunk.write(OpCode::SetProperty as u8, 1); chunk.write_u16(key_a, 1);
        chunk.write(OpCode::SetLocal as u8, 1); chunk.write(1, 1);
        chunk.write(OpCode::Pop as u8, 1);

        // obj.a  →  GetLocal(1), GetProperty("a")
        chunk.write(OpCode::GetLocal as u8, 1); chunk.write(1, 1);
        chunk.write(OpCode::GetProperty as u8, 1); chunk.write_u16(key_a, 1);

        chunk.write(OpCode::Return as u8, 1);

        let result = vm.run(&chunk).expect("object prop assign should succeed");
        assert_eq!(result, Value::Int(42), "obj.a after obj.a=42 should be 42");
    }
}

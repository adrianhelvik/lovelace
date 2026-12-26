//! Runtime value representation for Lovelace.

use std::collections::HashMap;
use std::fmt;
use std::rc::Rc;
use std::sync::Arc;

use super::gc::Gc;
use super::{Closure, NativeFunction};
use crate::audio::sample::SampleData;
use crate::audio::NoteExpression;

/// Unique identifier for signal nodes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SignalId(pub u32);

/// Unique identifier for instruments.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct InstrumentId(pub u32);

/// Unique identifier for voices.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct VoiceId(pub u32);

/// One pitch-addressed voice in a [`Value::DrumKit`]. The recipe is
/// copyable, so scheduled playback and live preview choose the exact row
/// sound without building audio graphs on the realtime thread.
pub type DrumVoice = crate::audio::DrumModel;

pub type DrumKitVoices = [Option<DrumVoice>; 128];

/// One pad of a [`Value::Kit`]: a sound that plays when a note hits the
/// pad's pitch.
#[derive(Debug, Clone)]
pub struct PadValue {
    /// The name the editor shows for the pad, like "Kick".
    pub name: Option<Rc<str>>,
    /// What the pad plays: a drum, a synth chain, a sample or a named synth.
    pub sound: Value,
    /// The pad's level in decibels. 0 is unity.
    pub level_db: f64,
    /// The pad's place in the stereo field, from -1 (left) to 1 (right).
    pub pan: f64,
    /// The pitch the pad's sound plays at. `None` plays it at the pad's own
    /// pitch.
    pub note: Option<u8>,
}

/// A drum kit made of sounds: `kit { C2: pad("Kick", kick()), … }`. A note's
/// pitch picks the pad. The pads are in pitch order.
#[derive(Debug, Clone)]
pub struct KitValue {
    pub pads: Vec<(u8, PadValue)>,
}

/// One pad of the kits a track or a bus plays, as a duck trigger:
/// `kit_track[C2]` or `drums_bus[C2]`.
#[derive(Debug, Clone, PartialEq)]
pub struct PadTrigger {
    pub source: PadSource,
    /// The pitch the pad sits on.
    pub pitch: u8,
}

/// Where a [`PadTrigger`] finds its kits.
#[derive(Debug, Clone, PartialEq)]
pub enum PadSource {
    /// The kit of the track with this name.
    Track(String),
    /// The kits of the tracks that are inputs of the bus with this name.
    Bus(String),
}

/// An effect value with moving sources: `800hz ~ lfo(1/4) * 2oct`. See
/// [`crate::audio::effect_mod`].
#[derive(Debug, Clone)]
pub struct ModulatedValue {
    /// The value before the first `~`: a number, a frequency, a level in dB,
    /// a duration, or a curve (`line { … }`).
    pub base: Value,
    pub modulators: Vec<Modulator>,
}

/// One `~ source * amount` of a [`ModulatedValue`].
#[derive(Debug, Clone, PartialEq)]
pub struct Modulator {
    pub source: crate::audio::effect_mod::Source,
    pub amount: f64,
    /// The amount's unit as written: `"oct"`, `"db"`, `"%"`, or `""`.
    pub unit: Rc<str>,
}

/// The note a synth is built at. A `NotePitch` reads as this frequency
/// wherever a plain number is needed.
pub const NOTE_PITCH_BUILD_HZ: f64 = 440.0;

/// Runtime value.
#[derive(Debug, Clone)]
pub enum Value {
    // Primitives
    None,
    Bool(bool),
    Int(i64),
    Float(f64),
    String(Rc<str>),

    // Musical types (inline for performance)
    Pitch { midi: u8, cents: i8 },
    Duration(DurationRepr),
    Frequency(f64),
    Decibel(f64),
    Ratio { num: i64, denom: i64 },
    Time { seconds: f64 },
    Key { root: u8, mode: Rc<str> },

    // Heap-allocated compound types
    Array(Gc<Vec<Value>>),
    Object(Gc<HashMap<String, Value>>),
    Closure(Gc<Closure>),
    NativeFunction(Gc<NativeFunction>),

    // Audio references
    Signal(SignalId),
    Instrument(InstrumentId),
    /// A synth value containing both the closure and extracted waveform metadata.
    Synth {
        closure: Gc<Closure>,
        waveform: Option<crate::audio::Waveform>,
        /// Optional ADSR override (attack, decay, sustain, release in seconds).
        adsr: Option<(f64, f64, f32, f64)>,
        /// Optional pitch envelope (start_hz, end_hz, decay_seconds) for drum synthesis.
        pitch_env: Option<(f64, f64, f64)>,
    },
    /// A drum voice (`kick()`, `snare()`, `hat()`). It has no closure and
    /// renders through the VoiceManager.
    DrumSynth {
        model: crate::audio::DrumModel,
    },
    /// A pitch-addressed drum instrument. MIDI/GM row identity selects a
    /// distinct synthesis recipe at note-on, so one track can carry an actual
    /// kit instead of painting labelled rows through one timbre.
    DrumKit {
        voices: Rc<DrumKitVoices>,
    },
    /// One pad of a kit, made by `pad(name, sound, level:, pan:, note:)`.
    Pad(Rc<PadValue>),
    /// A kit whose pads are sounds of their own.
    Kit(Rc<KitValue>),
    /// One pad of the kits a track or a bus plays, as a duck trigger.
    PadTrigger(Rc<PadTrigger>),
    Pattern(Gc<PatternValue>),
    Track(Gc<TrackValue>),
    Section(Gc<SectionValue>),
    Song(Gc<SongValue>),
    Sample(Gc<SampleValue>),
    Bus(Gc<BusValue>),

    /// A per-note parameter carrying an affine form in the note's velocity:
    /// `base + vel * velocity`, where `velocity` (0..1) is only known at note-on.
    ///
    /// Produced when `@velocity` appears in a synth param expression (e.g.
    /// `lpf(500 + @velocity * 4000)`). Instead of baking `@velocity` to its
    /// build-time placeholder, the VM threads a `NoteParam` through affine
    /// arithmetic (add/sub/mul/div by scalars) so the native that finally
    /// consumes it can wire the coefficient into the voice's existing
    /// per-note `set_param("velocity")` plumbing (see `SynthVoice::note_on`).
    /// See `planning/sprint-580-per-note-expression-modulation.md`.
    NoteParam { base: f64, vel: f64 },

    /// A frequency that follows the played note: `note_hz * ratio + offset_hz`.
    ///
    /// A synth body receives `@pitch` as `NotePitch { ratio: 1, offset_hz: 0 }`.
    /// Multiplying or dividing by a number scales both terms, and adding or
    /// subtracting a frequency moves the offset, so `@pitch * 2` stays tied to
    /// the note. An oscillator built from a `NotePitch` retunes on every note
    /// (see `NotePitchTracker`). Everything else reads it at the build-time
    /// note A4 through `as_float`.
    NotePitch { ratio: f64, offset_hz: f64 },

    /// An effect value with moving sources. See [`ModulatedValue`].
    Modulated(Rc<ModulatedValue>),
    /// A source for a modulator: `lfo(…)`, `random(…)`, `steps(…)` or
    /// `follow(…)` after a `~`.
    ModSource(Rc<crate::audio::effect_mod::Source>),

    // Modulation
    /// A parameter that can be modulated by an LFO or envelope.
    ModulatedParam {
        /// Base value when no modulation is applied.
        base: f64,
        /// Name of the modulation source (e.g., "lfo", "env").
        source: Rc<str>,
        /// Modulation depth (how much the source affects the value).
        depth: f64,
    },
}

impl Value {
    pub fn is_truthy(&self) -> bool {
        match self {
            Value::None => false,
            Value::Bool(b) => *b,
            Value::Int(n) => *n != 0,
            Value::Float(f) => *f != 0.0,
            Value::String(s) => !s.is_empty(),
            Value::Array(a) => !a.is_empty(),
            _ => true,
        }
    }

    pub fn type_name(&self) -> &'static str {
        match self {
            Value::None => "none",
            Value::Bool(_) => "bool",
            Value::Int(_) => "int",
            Value::Float(_) => "float",
            Value::String(_) => "string",
            Value::Pitch { .. } => "Pitch",
            Value::Duration(_) => "Duration",
            Value::Frequency(_) => "Frequency",
            Value::Decibel(_) => "Decibel",
            Value::Ratio { .. } => "Ratio",
            Value::Time { .. } => "Time",
            Value::Key { .. } => "Key",
            Value::Array(_) => "Array",
            Value::Object(_) => "Object",
            Value::Closure(_) => "function",
            Value::NativeFunction(_) => "native function",
            Value::Signal(_) => "Signal",
            Value::Instrument(_) => "Instrument",
            Value::Synth { .. } => "Synth",
            Value::DrumSynth { .. } => "DrumSynth",
            Value::DrumKit { .. } => "DrumKit",
            Value::Pad(_) => "Pad",
            Value::Kit(_) => "Kit",
            Value::PadTrigger(_) => "PadTrigger",
            Value::Pattern(_) => "Pattern",
            Value::Track(_) => "Track",
            Value::Section(_) => "Section",
            Value::Song(_) => "Song",
            Value::Sample(_) => "Sample",
            Value::Bus(_) => "Bus",
            Value::ModulatedParam { .. } => "ModulatedParam",
            Value::Modulated(_) => "modulated value",
            Value::ModSource(_) => "modulator source",
            Value::NoteParam { .. } => "NoteParam",
            Value::NotePitch { .. } => "@pitch",
        }
    }

    /// Decompose a value into affine coefficients `(base, vel)` in the note's
    /// velocity: the value equals `base + vel * velocity`. Plain scalars have
    /// `vel == 0`. Returns `None` for non-numeric values. Used by the VM's
    /// arithmetic ops and by natives that support per-note velocity modulation.
    pub fn as_affine(&self) -> Option<(f64, f64)> {
        match self {
            Value::NoteParam { base, vel } => Some((*base, *vel)),
            Value::Int(n) => Some((*n as f64, 0.0)),
            Value::Float(f) => Some((*f, 0.0)),
            Value::Frequency(f) => Some((*f, 0.0)),
            Value::Decibel(d) => Some((*d, 0.0)),
            Value::NotePitch { .. } => self.as_float().map(|hz| (hz, 0.0)),
            _ => None,
        }
    }

    /// The `(ratio, offset_hz)` of a frequency that follows the played note.
    pub fn as_note_pitch(&self) -> Option<(f64, f64)> {
        match self {
            Value::NotePitch { ratio, offset_hz } => Some((*ratio, *offset_hz)),
            _ => None,
        }
    }

    pub fn is_note_param(&self) -> bool {
        matches!(self, Value::NoteParam { .. })
    }

    /// Build a value from affine coefficients, collapsing to a plain `Float`
    /// when there is no velocity dependence so downstream code that expects a
    /// scalar keeps working unchanged.
    pub fn from_affine(base: f64, vel: f64) -> Value {
        if vel == 0.0 {
            Value::Float(base)
        } else {
            Value::NoteParam { base, vel }
        }
    }

    pub fn as_int(&self) -> Option<i64> {
        match self {
            Value::Int(n) => Some(*n),
            Value::Float(f) => Some(*f as i64),
            _ => None,
        }
    }

    pub fn as_float(&self) -> Option<f64> {
        match self {
            Value::Float(f) => Some(*f),
            Value::Int(n) => Some(*n as f64),
            Value::Frequency(f) => Some(*f),
            Value::Decibel(d) => Some(*d),
            Value::Ratio { num, denom } => Some(*num as f64 / *denom as f64),
            Value::ModulatedParam { base, .. } => Some(*base),
            Value::Modulated(m) => m.base.as_float(),
            Value::NotePitch { ratio, offset_hz } => Some(NOTE_PITCH_BUILD_HZ * ratio + offset_hz),
            _ => None,
        }
    }

    pub fn as_string(&self) -> Option<&str> {
        match self {
            Value::String(s) => Some(s),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Value::Bool(b) => Some(*b),
            _ => None,
        }
    }

    pub fn as_sample(&self) -> Option<&SampleValue> {
        match self {
            Value::Sample(s) => Some(s),
            _ => None,
        }
    }

    pub fn as_bus(&self) -> Option<&BusValue> {
        match self {
            Value::Bus(b) => Some(b),
            _ => None,
        }
    }

    pub fn as_signal(&self) -> Option<SignalId> {
        match self {
            Value::Signal(id) => Some(*id),
            _ => None,
        }
    }

    /// Convert pitch to frequency in Hz.
    pub fn pitch_to_frequency(&self) -> Option<f64> {
        match self {
            Value::Pitch { midi, cents } => {
                let midi_float = *midi as f64 + (*cents as f64 / 100.0);
                Some(440.0 * 2.0_f64.powf((midi_float - 69.0) / 12.0))
            }
            Value::Frequency(f) => Some(*f),
            _ => None,
        }
    }

    /// Convert duration to seconds given tempo, time signature, and sample rate.
    ///
    /// `sample_rate` is only used when `self` is a `DurationRepr::Samples`
    /// value — the other variants depend only on musical time.
    pub fn duration_to_seconds(&self, bpm: f64, time_sig: (u8, u8), sample_rate: f64) -> Option<f64> {
        match self {
            Value::Duration(repr) => Some(repr.to_seconds(bpm, time_sig, sample_rate)),
            Value::Time { seconds } => Some(*seconds),
            _ => None,
        }
    }
}

impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Value::None => write!(f, "none"),
            Value::Bool(b) => write!(f, "{}", b),
            Value::Int(n) => write!(f, "{}", n),
            Value::Float(n) => write!(f, "{}", n),
            Value::String(s) => write!(f, "{}", s),
            Value::Pitch { midi, cents } => {
                let note_names = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
                let octave = midi / 12 - 1;
                let note = note_names[(*midi % 12) as usize];
                if *cents != 0 {
                    write!(f, "{}{}{:+}", note, octave, cents)
                } else {
                    write!(f, "{}{}", note, octave)
                }
            }
            Value::Duration(d) => write!(f, "{}", d),
            Value::Frequency(hz) => write!(f, "{}hz", hz),
            Value::Decibel(db) => write!(f, "{}db", db),
            Value::Ratio { num, denom } => write!(f, "{}/{}", num, denom),
            Value::Time { seconds } => {
                let mins = (*seconds / 60.0) as u32;
                let secs = *seconds % 60.0;
                write!(f, "{}:{:05.2}", mins, secs)
            }
            Value::Key { root, mode } => {
                let note_names = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
                write!(f, "{} {}", note_names[(*root % 12) as usize], mode)
            }
            Value::Array(arr) => {
                write!(f, "[")?;
                for (i, v) in arr.iter().enumerate() {
                    if i > 0 {
                        write!(f, ", ")?;
                    }
                    write!(f, "{}", v)?;
                }
                write!(f, "]")
            }
            Value::Object(obj) => {
                write!(f, "{{ ")?;
                for (i, (k, v)) in obj.iter().enumerate() {
                    if i > 0 {
                        write!(f, ", ")?;
                    }
                    write!(f, "{}: {}", k, v)?;
                }
                write!(f, " }}")
            }
            Value::Closure(c) => write!(f, "<fn {}>", c.function.name),
            Value::NativeFunction(nf) => write!(f, "<native fn {}>", nf.name),
            Value::Signal(id) => write!(f, "<signal {}>", id.0),
            Value::Instrument(id) => write!(f, "<instrument {}>", id.0),
            Value::Synth { closure, waveform, .. } => {
                let wf_name = match waveform {
                    Some(crate::audio::Waveform::Sine) => "sine",
                    Some(crate::audio::Waveform::Saw) => "saw",
                    Some(crate::audio::Waveform::Square) => "square",
                    Some(crate::audio::Waveform::Triangle) => "triangle",
                    None => "default",
                };
                write!(f, "<synth {} [{}]>", closure.function.name, wf_name)
            }
            Value::DrumSynth { model } => write!(f, "<drum {:?}>", model),
            Value::DrumKit { .. } => write!(f, "<drum kit>"),
            Value::Pad(pad) => write!(f, "<pad {}>", pad.name.as_deref().unwrap_or("")),
            Value::Kit(kit) => write!(f, "<kit of {} pads>", kit.pads.len()),
            Value::PadTrigger(pad) => write!(f, "<pad {} of {:?}>", crate::drums::pitch_name(pad.pitch), pad.source),
            Value::Pattern(_) => write!(f, "<pattern>"),
            Value::Track(_) => write!(f, "<track>"),
            Value::Section(_) => write!(f, "<section>"),
            Value::Song(_) => write!(f, "<song>"),
            Value::Sample(s) => write!(f, "<sample {}>", s.name),
            Value::Bus(b) => write!(f, "<bus {}>", b.name),
            Value::ModulatedParam { base, source, depth } => {
                write!(f, "{} + ~{} * {}", base, source, depth)
            }
            Value::Modulated(m) => {
                write!(f, "{}", m.base)?;
                for modulator in &m.modulators {
                    write!(f, " ~ {:?} * {}{}", modulator.source, modulator.amount, modulator.unit)?;
                }
                Ok(())
            }
            Value::ModSource(source) => write!(f, "{source:?}"),
            Value::NoteParam { base, vel } => {
                write!(f, "{} + {} * @velocity", base, vel)
            }
            Value::NotePitch { ratio, offset_hz } => {
                write!(f, "@pitch * {} + {}hz", ratio, offset_hz)
            }
        }
    }
}

impl PartialEq for Value {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Value::None, Value::None) => true,
            (Value::Bool(a), Value::Bool(b)) => a == b,
            (Value::Int(a), Value::Int(b)) => a == b,
            (Value::Float(a), Value::Float(b)) => a == b,
            (Value::Int(a), Value::Float(b)) | (Value::Float(b), Value::Int(a)) => {
                (*a as f64) == *b
            }
            (Value::String(a), Value::String(b)) => a == b,
            (
                Value::Pitch {
                    midi: m1,
                    cents: c1,
                },
                Value::Pitch {
                    midi: m2,
                    cents: c2,
                },
            ) => m1 == m2 && c1 == c2,
            (Value::Frequency(a), Value::Frequency(b)) => a == b,
            (Value::Decibel(a), Value::Decibel(b)) => a == b,
            (Value::DrumKit { voices: a }, Value::DrumKit { voices: b }) => a == b,
            (Value::Ratio { num: n1, denom: d1 }, Value::Ratio { num: n2, denom: d2 }) => {
                n1 * d2 == n2 * d1
            }
            _ => false,
        }
    }
}

#[cfg(test)]
mod note_param_tests {
    use super::*;

    #[test]
    fn scalars_are_affine_with_zero_velocity() {
        assert_eq!(Value::Float(500.0).as_affine(), Some((500.0, 0.0)));
        assert_eq!(Value::Int(3).as_affine(), Some((3.0, 0.0)));
        assert_eq!(Value::Frequency(440.0).as_affine(), Some((440.0, 0.0)));
        assert_eq!(Value::String("x".into()).as_affine(), None);
    }

    #[test]
    fn note_param_reports_its_coefficients() {
        let v = Value::NoteParam { base: 500.0, vel: 4000.0 };
        assert_eq!(v.as_affine(), Some((500.0, 4000.0)));
        assert!(v.is_note_param());
    }

    #[test]
    fn from_affine_collapses_to_float_without_velocity() {
        match Value::from_affine(1200.0, 0.0) {
            Value::Float(f) => assert_eq!(f, 1200.0),
            other => panic!("expected Float, got {other:?}"),
        }
        assert!(Value::from_affine(500.0, 4000.0).is_note_param());
    }
}

/// Duration representation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum DurationRepr {
    /// Seconds
    Seconds(f64),
    /// Milliseconds
    Milliseconds(f64),
    /// Musical bars
    Bars(f64),
    /// Musical beats
    Beats(f64),
    /// Sample count
    Samples(u64),
}

impl DurationRepr {
    /// Convert to seconds given tempo, time signature, and sample rate.
    ///
    /// `sample_rate` is only used by the `Samples` variant. All other variants
    /// depend purely on musical time. Callers that are certain they will never
    /// encounter a `Samples` duration (e.g. pure musical-time arithmetic) can
    /// pass `44100.0` as a safe default, but callers that might receive
    /// user-authored `Samples` values must pass the actual engine sample rate.
    pub fn to_seconds(self, bpm: f64, time_sig: (u8, u8), sample_rate: f64) -> f64 {
        let beat_duration = 60.0 / bpm;
        let bar_duration = beat_duration * (4.0 / time_sig.1 as f64) * time_sig.0 as f64;

        match self {
            DurationRepr::Seconds(s) => s,
            DurationRepr::Milliseconds(ms) => ms / 1000.0,
            DurationRepr::Bars(bars) => bars * bar_duration,
            DurationRepr::Beats(beats) => beats * beat_duration,
            DurationRepr::Samples(samples) => samples as f64 / sample_rate,
        }
    }

    pub fn to_samples(self, bpm: f64, time_sig: (u8, u8), sample_rate: f64) -> u64 {
        (self.to_seconds(bpm, time_sig, sample_rate) * sample_rate) as u64
    }
}

impl fmt::Display for DurationRepr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DurationRepr::Seconds(s) => write!(f, "{}s", s),
            DurationRepr::Milliseconds(ms) => write!(f, "{}ms", ms),
            DurationRepr::Bars(bars) => write!(f, "{}bars", bars),
            DurationRepr::Beats(beats) => write!(f, "{}beats", beats),
            DurationRepr::Samples(samples) => write!(f, "{}samples", samples),
        }
    }
}

/// Pattern runtime value.
#[derive(Debug, Clone)]
pub struct PatternValue {
    pub elements: Vec<PatternEvent>,
}

/// A single event in a pattern.
///
/// `pan` (sprint 369 / PL-000021) is an optional per-event stereo balance
/// override. `None` means "use the track's static pan"; `Some(p)` overrides
/// it with a per-event value (used by the pan pattern transform when given
/// an automation curve so each onset hears the curve at its time).
#[derive(Debug, Clone)]
pub enum PatternEvent {
    Note {
        pitch: Value,
        duration: Value,
        velocity: f64,
        offset: f64, // Offset in beats from pattern start
        #[doc = "Per-event pan override (-1..1). None = use track pan."]
        pan: Option<f64>,
        expression: NoteExpression,
    },
    Rest {
        duration: Value,
        offset: f64,
    },
    Chord {
        pitches: Vec<Value>,
        duration: Value,
        velocity: f64,
        offset: f64,
        pan: Option<f64>,
        expression: NoteExpression,
    },
}

/// Track runtime value.
#[derive(Debug, Clone)]
pub struct TrackValue {
    /// Optional declared track name (set when bound as a global).
    pub name: Option<String>,
    pub instrument: Value,
    pub pattern: Value,
    pub effects: Option<Value>,
    /// Optional track pan override (-1.0 left, 0.0 center, 1.0 right).
    pub pan: Option<f64>,
    /// Level after the track's effects, from `|> fader(…)`.
    pub fader: Option<crate::stdlib::mix::Fader>,
    /// Waveform extracted from the synth definition, used for voice synthesis.
    pub waveform: Option<crate::audio::Waveform>,
    /// Duration override (e.g., from `track_name:8bars` in section body).
    pub duration: Option<Value>,
    /// The `key: value` settings of the track declaration.
    pub settings: TrackSettings,
}

/// The settings a track declaration carries that change how it plays.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TrackSettings {
    /// `mute: true`: the track plays nothing.
    pub mute: bool,
    /// `solo: true`: while any track or group is soloed, only soloed tracks play.
    pub solo: bool,
    /// `solo_safe: true`: the track plays while others are soloed.
    pub solo_safe: bool,
    /// `bypass: true`: the track's effects pass the sound through unchanged.
    pub bypass: bool,
    /// `group: drums`: the group whose level, mute and solo act on the track.
    pub group: Option<String>,
}

impl TrackSettings {
    pub(crate) const MUTE: u8 = 1;
    pub(crate) const SOLO: u8 = 2;
    pub(crate) const SOLO_SAFE: u8 = 4;
    pub(crate) const BYPASS: u8 = 8;

    pub(crate) fn flags(&self) -> u8 {
        (self.mute as u8 * Self::MUTE)
            | (self.solo as u8 * Self::SOLO)
            | (self.solo_safe as u8 * Self::SOLO_SAFE)
            | (self.bypass as u8 * Self::BYPASS)
    }

    pub(crate) fn from_flags(flags: u8, group: Option<String>) -> Self {
        Self {
            mute: flags & Self::MUTE != 0,
            solo: flags & Self::SOLO != 0,
            solo_safe: flags & Self::SOLO_SAFE != 0,
            bypass: flags & Self::BYPASS != 0,
            group,
        }
    }
}

/// A `group` declaration: its level, mute and solo act on its tracks.
#[derive(Debug, Clone, PartialEq)]
pub struct GroupSettings {
    /// Linear level that scales each member track's fader.
    pub volume: f64,
    pub mute: bool,
    pub solo: bool,
}

/// Section runtime value.
#[derive(Debug, Clone)]
pub struct SectionValue {
    pub name: Option<String>,
    pub duration: Option<Value>,
    pub tempo: Option<Value>,
    /// Optional per-section time signature override from `ctx time = N/M`.
    pub time_sig: Option<(u8, u8)>,
    pub tracks: Vec<Value>,
}

/// Song runtime value.
#[derive(Debug, Clone)]
pub struct SongValue {
    pub tempo: f64,
    pub time_sig: (u8, u8),
    pub key: Option<Value>,
    pub sections: Vec<Value>,
}

/// Backing audio buffer for a [`SampleValue`]: either immediately available or
/// synthesizing on a background thread (for concurrent `speak()`/`sing()`).
#[derive(Debug, Clone)]
pub enum SampleBuffer {
    Ready(Arc<SampleData>),
    Pending {
        call_name: &'static str,
        pending: crate::audio::speech::PendingSpeech,
    },
}

impl SampleBuffer {
    pub fn resolve(&self) -> Result<Arc<SampleData>, String> {
        match self {
            Self::Ready(data) => Ok(Arc::clone(data)),
            Self::Pending { call_name, pending } => pending
                .resolve()
                .map_err(|error| format!("{call_name}() {error}")),
        }
    }
}

impl From<Arc<SampleData>> for SampleBuffer {
    fn from(data: Arc<SampleData>) -> Self {
        Self::Ready(data)
    }
}

/// Sample runtime value.
#[derive(Debug, Clone)]
pub struct SampleValue {
    /// The loaded (or concurrently rendering) sample data.
    pub data: SampleBuffer,
    /// The name of the sample.
    pub name: String,
    /// Channel-strip routing accumulated by piping this sample through
    /// `|> volume(..)`, `|> pan(..)`, or `|> <effect>` before it is placed on
    /// the timeline with `at beat(n)`. When non-default, a one-shot placement
    /// of this sample is rendered through the strip (its owning track's
    /// inserts + volume + pan) instead of straight to the master mix. A bare
    /// sample keeps the default (identity) strip and the legacy behaviour.
    /// See DAW sprint 565.
    pub strip: ClipStripSpec,
    /// Optional destination bus selected by `route_sample(sample, bus)`.
    /// Kept on the immutable sample value until `at beat(..)` schedules it.
    pub route_bus: Option<String>,
    /// The clip's own tempo and warp markers, from `follow(...)`. A placed
    /// clip with them is stretched so its beats land on the song's beats.
    pub follow: Option<Arc<crate::audio::follow::FollowTempo>>,
}

impl SampleValue {
    pub fn resolve_data(&self) -> Result<Arc<SampleData>, crate::RuntimeError> {
        self.data.resolve().map_err(crate::RuntimeError::new)
    }
}

/// A per-clip channel strip specification carried on a [`SampleValue`].
///
/// This is the *authoring-time* description (volume, pan, and insert effects as
/// graph node ids). At schedule time the engine clones the referenced
/// processors into an owned per-channel chain so the one-shot gets the same
/// inserts + volume + pan as any synth track, with the stereo image preserved.
#[derive(Debug, Clone)]
pub struct ClipStripSpec {
    /// Linear volume (1.0 = unity).
    pub volume: f32,
    /// Constant-power pan position (-1 = hard left, 0 = centre, 1 = right).
    pub pan: f32,
    /// Insert effect graph node ids, in signal order (source → sink).
    pub inserts: Vec<SignalId>,
    /// The envelope of an `adsr` or `ar` stage after the sample, and how many
    /// inserts come before it. A synth built on the sample plays the inserts
    /// before the envelope once per note and the ones after it on the sum of
    /// the notes.
    pub envelope: Option<((f64, f64, f32, f64), usize)>,
}

impl Default for ClipStripSpec {
    fn default() -> Self {
        Self { volume: 1.0, pan: 0.0, inserts: Vec::new(), envelope: None }
    }
}

impl ClipStripSpec {
    /// True when the strip is the identity (no routing): a bare clip that
    /// should keep the legacy direct-to-master one-shot behaviour.
    pub fn is_identity(&self) -> bool {
        self.volume == 1.0 && self.pan == 0.0 && self.inserts.is_empty()
    }
}

/// Bus runtime value.
#[derive(Debug, Clone)]
pub struct BusValue {
    /// The name of the bus.
    pub name: String,
    /// The signal node ID for this bus.
    pub node_id: SignalId,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_value_truthy() {
        assert!(!Value::None.is_truthy());
        assert!(!Value::Bool(false).is_truthy());
        assert!(Value::Bool(true).is_truthy());
        assert!(!Value::Int(0).is_truthy());
        assert!(Value::Int(1).is_truthy());
    }

    #[test]
    fn test_value_as_float() {
        assert_eq!(Value::Int(42).as_float(), Some(42.0));
        assert_eq!(Value::Float(2.5).as_float(), Some(2.5));
    }

    #[test]
    fn test_pitch_to_frequency() {
        let a4 = Value::Pitch { midi: 69, cents: 0 };
        assert!((a4.pitch_to_frequency().unwrap() - 440.0).abs() < 0.01);

        let c4 = Value::Pitch { midi: 60, cents: 0 };
        assert!((c4.pitch_to_frequency().unwrap() - 261.63).abs() < 0.1);
    }

    #[test]
    fn test_duration_to_seconds() {
        let dur = Value::Duration(DurationRepr::Beats(1.0));
        // At 120 BPM, 1 beat = 0.5 seconds
        assert!((dur.duration_to_seconds(120.0, (4, 4), 44100.0).unwrap() - 0.5).abs() < 0.001);

        // DurationRepr::Samples correctly uses the provided sample rate
        let samples_dur = Value::Duration(DurationRepr::Samples(48000));
        assert!((samples_dur.duration_to_seconds(120.0, (4, 4), 48000.0).unwrap() - 1.0).abs() < 0.001);
        assert!((samples_dur.duration_to_seconds(120.0, (4, 4), 44100.0).unwrap() - 48000.0 / 44100.0).abs() < 0.001);
    }

    #[test]
    fn test_value_display() {
        assert_eq!(format!("{}", Value::Int(42)), "42");
        assert_eq!(format!("{}", Value::Pitch { midi: 60, cents: 0 }), "C4");
        assert_eq!(
            format!("{}", Value::Ratio { num: 1, denom: 4 }),
            "1/4"
        );
    }
}

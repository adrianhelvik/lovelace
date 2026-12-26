//! Signal graph for audio processing.
//!
//! Manages nodes and their connections, handles topological sorting
//! and hot-swapping for live coding.

use std::cell::UnsafeCell;
use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap, HashSet};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;

use super::BufferPool;

/// Unique identifier for signal graph nodes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NodeId(pub u32);

static NODE_ID_COUNTER: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

impl NodeId {
    pub fn new() -> Self {
        // Relaxed ordering suffices: uniqueness comes from fetch_add atomicity,
        // not from ordering guarantees. SeqCst is needlessly expensive here.
        Self(NODE_ID_COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed))
    }
}

/// The id the next node made anywhere gets. Every node made after this call
/// has this id or a higher one.
pub fn next_node_id() -> u32 {
    NODE_ID_COUNTER.load(std::sync::atomic::Ordering::Relaxed)
}

impl Default for NodeId {
    fn default() -> Self {
        Self::new()
    }
}

/// Processing rate for a node.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProcessingRate {
    /// Audio rate (every sample).
    Audio,
    /// Control rate (once per block).
    Control,
    /// Event rate (on demand).
    Event,
}

/// Context passed to processors during processing.
///
/// `block_size` is the FRAME count (one frame = one sample across all
/// channels). `channels` is how many samples make up a frame. The audio
/// buffer length is therefore `channels * block_size`, and processors must
/// iterate by frame (`output.chunks_exact_mut(channels)`) rather than by
/// sample. This is the pair-of-channels interleaved-stereo contract that
/// makes the entire signal graph stereo-capable. Mono processors should write
/// the same value to every channel of each frame; true stereo processors
/// maintain per-channel state.
pub struct ProcessContext<'a> {
    pub sample_rate: f64,
    pub block_size: usize,
    /// Number of channels per frame in the audio buffers. Always >= 1. The
    /// signal graph runs with one channel and carries stereo in two-lane
    /// nodes (see [`Processor::lanes`]). Effect chains run with two channels
    /// inside a [`super::stereo::StereoChain`].
    pub channels: usize,
    pub buffers: &'a mut BufferPool,
    pub time_samples: u64,
    pub tempo: f64,
    pub time_sig: (u8, u8),
    /// Where each tempo of the song starts, as `(start frame, BPM)` in time
    /// order. Empty when the song keeps `tempo` throughout.
    pub tempo_map: &'a [(u64, f64)],
    /// Modulation source buffers, keyed by name (e.g., "lfo", "env").
    /// Each buffer contains per-sample modulation values in range [-1, 1].
    pub mod_sources: Option<&'a std::collections::HashMap<String, Vec<f32>>>,
}

impl ProcessContext<'_> {
    /// The song's position in beats at frame `frame`, through the tempo map.
    pub fn beats_at(&self, frame: u64) -> f64 {
        beats_at(self.tempo_map, self.tempo, self.sample_rate, frame)
    }
}

/// The song's position in beats at frame `frame`: at `tempo` throughout
/// when `tempo_map` is empty, and through the map's tempos otherwise. The
/// first tempo of the map holds from frame 0.
pub fn beats_at(tempo_map: &[(u64, f64)], tempo: f64, sample_rate: f64, frame: u64) -> f64 {
    let per_frame = |bpm: f64| bpm.max(1.0) / 60.0 / sample_rate.max(1.0);
    if tempo_map.is_empty() {
        return frame as f64 * per_frame(tempo);
    }
    let mut beats = 0.0;
    for (i, &(start, bpm)) in tempo_map.iter().enumerate() {
        let start = if i == 0 { 0 } else { start };
        if frame <= start {
            break;
        }
        let end = tempo_map.get(i + 1).map_or(frame, |next| next.0.min(frame));
        beats += end.saturating_sub(start) as f64 * per_frame(bpm);
    }
    beats
}

/// What one input of a processor carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputKind {
    /// Audio the processor processes or adds into its output.
    Audio,
    /// A signal that controls the processor, such as the modulation of
    /// `lpf_mod`. Its value matters, not its loudness.
    Control,
}

/// Trait for audio processors.
pub trait Processor: Send {
    /// Process audio.
    fn process(&mut self, ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]);

    /// Optional downcast to a concrete type for runtime introspection — used
    /// by callers that need to read processor-specific state without going
    /// through the audio loop (e.g. `LineEnvelope::points()` for the
    /// `|> volume(line { … })` curve-evaluation path; see PL-000019).
    /// Default: not downcastable.
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        None
    }

    /// [`Processor::as_any`] for changing the processor. Default: not
    /// downcastable.
    fn as_any_mut(&mut self) -> Option<&mut dyn std::any::Any> {
        None
    }

    /// Set a parameter by name.
    fn set_param(&mut self, name: &str, value: f32);

    /// Move a parameter to `value` while the processor plays, as a hand on a
    /// control does. A processor that can glide reaches the value within
    /// about 20 ms with no click. Default: [`Processor::set_param`], which
    /// takes the value at the next block.
    fn glide_param(&mut self, name: &str, value: f32) {
        self.set_param(name, value);
    }

    /// Reset state (e.g., after voice steal).
    fn reset(&mut self);

    /// The processor this one wraps, such as an effect with its values on
    /// curves or modulators. A processor of the wrapped kind takes over its
    /// state through it, see [`state_source`]. Default: none.
    fn wrapped(&self) -> Option<&dyn Processor> {
        None
    }

    /// After `new`, the processor that replaces this one, has taken over its
    /// state, hand it the values this one played, so a value that this one
    /// moved and `new` does not glides from where it was. The audio thread
    /// calls it, so it must not allocate. Default: nothing.
    fn hand_values_to(&self, _new: &mut dyn Processor) {}

    /// The values a modulator moves, by the processor's name for each, with
    /// the meter that holds the value it plays at. Default: none.
    fn value_meters(&self) -> Vec<(String, super::effect_mod::ValueMeter)> {
        Vec::new()
    }

    /// [`Processor::wrapped`], to change.
    fn wrapped_mut(&mut self) -> Option<&mut dyn Processor> {
        None
    }

    /// Hand the processor the audio of input `index` of the sounds it
    /// hears beside its own input, such as the track an envelope follower
    /// follows, as one slice per lane. It runs before every block, on the
    /// audio thread, so it must not allocate. Default: ignore it.
    fn hear(&mut self, _index: usize, _lanes: &[&[f32]]) {}

    /// The names of the tracks and buses the processor hears, in the order
    /// [`Processor::hear`] receives them. Default: none.
    fn heard(&self) -> Vec<String> {
        Vec::new()
    }

    /// Take over the running state of `other`, a processor of the same kind
    /// in the same place of an older graph: its delay lines, filter
    /// memories, envelopes, LFO phases and noise generators. The parameters
    /// stay this processor's own, so a processor built with new values plays
    /// on from the sound the old one was making. Returns false, and changes
    /// nothing, when `other` is of another kind or its state does not fit,
    /// such as a delay line of another length. The audio thread calls it,
    /// so it must not allocate. Default: false.
    fn copy_state_from(&mut self, _other: &dyn Processor) -> bool {
        false
    }

    /// Take over the running state of `other` as
    /// [`Processor::copy_state_from`] does, where `other` plays at most
    /// `frames` more frames before it is dropped. A processor with long
    /// buffers can then move them over instead of copying them, and give
    /// `other` back only what it reads in those frames. The audio thread
    /// calls it, so it must not allocate. Default: copy.
    fn take_state_from(&mut self, other: &mut dyn Processor, _frames: usize) -> bool {
        self.copy_state_from(other)
    }

    /// Get the processing rate.
    fn rate(&self) -> ProcessingRate {
        ProcessingRate::Audio
    }

    /// Get debug description for this processor.
    fn debug_name(&self) -> &'static str {
        "Unknown"
    }

    /// Clone this processor into a fresh instance with the same parameters but reset state.
    /// Used for polyphonic voice cloning. Returns None if this processor doesn't support cloning.
    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        None
    }

    /// Whether this processor is a *natively stereo* source — it produces a
    /// genuinely decorrelated L/R image when handed an interleaved stereo buffer
    /// (`ctx.channels >= 2`), rather than the same sample on both channels.
    ///
    /// The synth voice pool reads this from the head of a voice's chain. When
    /// it is `true`, the whole per-note chain runs in stereo into the voice's
    /// L/R pair instead of in mono with a pan law. Only sources whose width is
    /// intrinsic return `true`: a spread `SuperSaw`, a stereo sample. Every
    /// mono generator keeps the default.
    fn is_stereo_source(&self) -> bool {
        false
    }

    /// Whether the processor reads its input. A source, such as an
    /// oscillator, makes its own sound, so an arrow into it would connect a
    /// signal that is never heard. Default: `true`.
    fn takes_input(&self) -> bool {
        true
    }

    /// Whether this processor reads the note's amp envelope through
    /// `set_param("env_mod")`. A synth voice whose chain has one pushes the
    /// envelope every 16 samples instead of once per block. Default: `false`.
    fn follows_envelope(&self) -> bool {
        false
    }

    /// Whether `fm(carrier, modulator, depth)` can use this processor as its
    /// carrier: it must read an embedded modulator set by `set_mod_source` as
    /// a frequency offset. Default: `false`.
    fn supports_fm(&self) -> bool {
        false
    }

    /// Inject external audio into this processor before the graph processes it.
    ///
    /// Default: no-op. Only `InjectableNode` overrides this. Used by the engine
    /// to feed VoiceManager-rendered drum audio into the graph so bus effects
    /// can process it (sprint 400).
    fn inject(&mut self, _src: &[f32]) {}

    /// What input `index` of the `count` inputs the processor receives
    /// carries. Default: a processor that takes no audio input, such as an
    /// oscillator, reads every input as control. Any other reads its last
    /// input as the audio it works on, and each earlier one controls it, as
    /// the modulation of `lpf_mod` does.
    fn input_kind(&self, index: usize, count: usize) -> InputKind {
        if self.takes_input() && index + 1 == count {
            InputKind::Audio
        } else {
            InputKind::Control
        }
    }

    /// Start over for a new note. A synth voice calls it on the first
    /// processor of its chain when a note starts, after tuning it to the
    /// note. Default: [`Processor::reset`].
    fn restart(&mut self) {
        self.reset();
    }

    /// A note starts on the synth voice this processor plays in. The voice
    /// calls it on every stage of its chain, after it told them the note.
    /// A stage with oscillators of its own, such as `blend`, starts them
    /// here. Default: nothing.
    fn note_started(&mut self) {}

    /// Attach an embedded modulation source (e.g., an LFO for cutoff modulation).
    /// Used during voice pool template extraction to preserve modulation connections
    /// that would otherwise be lost when leaving the signal graph.
    fn set_mod_source(&mut self, _source: Box<dyn Processor>) {
        // Default: ignore. Only processors that support modulation override this.
    }

    /// Trigger a note on this processor. Used by the scheduler to route note-on
    /// events through the graph for voice-aware processors (voice pools, mono
    /// synths with gates, etc.). Default: ignore — most processors are stateless
    /// w.r.t. notes.
    fn note_on(&mut self, _pitch: u8, _velocity: f64, _adsr: Option<(f64, f64, f32, f64)>) {}

    /// Trigger a note carrying a per-note pan position (−1..+1). Default:
    /// discard the pan and fall back to the centred `note_on`. Only the voice
    /// pool honours it (per-voice pan at the stereo voice sum, sprint 592).
    fn note_on_panned(&mut self, pitch: u8, velocity: f64, _pan: f32, adsr: Option<(f64, f64, f32, f64)>) {
        self.note_on(pitch, velocity, adsr);
    }

    /// Trigger a note with structured per-note pitch/amplitude expression.
    /// Processors that are not voice pools retain the panned-note behaviour.
    fn note_on_expressive(
        &mut self,
        pitch: u8,
        velocity: f64,
        pan: f32,
        adsr: Option<(f64, f64, f32, f64)>,
        _expression: super::scheduler::NoteExpression,
    ) {
        self.note_on_panned(pitch, velocity, pan, adsr);
    }

    /// Trigger note `note` `offset` frames into the next block this
    /// processor renders. A voice pool starts the note at that frame, and
    /// releases it only on a note-off for the same `note`. Default: start it
    /// now, as [`Processor::note_on_expressive`] does.
    #[allow(clippy::too_many_arguments)]
    fn note_on_at(
        &mut self,
        _offset: usize,
        _note: super::voice::VoiceId,
        pitch: u8,
        velocity: f64,
        pan: f32,
        adsr: Option<(f64, f64, f32, f64)>,
        expression: super::scheduler::NoteExpression,
    ) {
        self.note_on_expressive(pitch, velocity, pan, adsr, expression);
    }

    /// Release a note on this processor. Default: ignore.
    fn note_off(&mut self, _pitch: u8) {}

    /// Start note `note` now, before the next block. A voice pool uses the
    /// note's identity for its note-off. Default: start it as
    /// [`Processor::note_on_expressive`] does.
    #[allow(clippy::too_many_arguments)]
    fn start_note(
        &mut self,
        _note: super::voice::VoiceId,
        pitch: u8,
        velocity: f64,
        pan: f32,
        adsr: Option<(f64, f64, f32, f64)>,
        expression: super::scheduler::NoteExpression,
    ) {
        self.note_on_expressive(pitch, velocity, pan, adsr, expression);
    }

    /// Release note `note` now. Default: release every note at `pitch`.
    fn release_note(&mut self, _note: super::voice::VoiceId, pitch: u8) {
        self.note_off(pitch);
    }

    /// Release note `note` `offset` frames into the next block this
    /// processor renders. Default: release every note at `pitch` now.
    fn note_off_at(&mut self, _offset: usize, _note: super::voice::VoiceId, pitch: u8) {
        self.note_off(pitch);
    }

    /// Make room for `events` note events queued for one block, so queueing
    /// them never allocates. Default: nothing to make room for.
    fn reserve_events(&mut self, _events: usize) {}

    /// Whether the processor wrote any sound in the latest block. The engine
    /// skips reading a voice pool's output when it wrote none. Default: the
    /// processor has an active voice.
    fn sounded_last_block(&self) -> bool {
        self.active_count() > 0
    }

    /// Hand what the processor stopped using during the block to `retirer`,
    /// instead of freeing it. The graph calls it after each block. A voice
    /// pool hands back the expressions its voices replaced. Default: nothing
    /// to hand back.
    fn hand_back(&mut self, _retirer: &mut super::retire::Retirer) {}

    /// Allocate everything the processor needs to run at `sample_rate` with
    /// blocks of up to `max_frames` frames of up to two channels, so that
    /// `process` never allocates. The graph and the engine call it before the
    /// first block. Default: nothing to allocate.
    fn prepare(&mut self, _sample_rate: f64, _max_frames: usize) {}

    /// Whether the processor still holds sound that it will play without new
    /// input, such as an echo in a delay line, even while its output is
    /// silent. Sound under [`HOLD_LEVEL`] does not count. Default: `false`.
    fn holds_sound(&self) -> bool {
        false
    }

    /// Apply a pitch bend, expressed as a signed semitone offset, to active
    /// voices and retain it for notes triggered afterwards. Default: ignore.
    fn pitch_bend(&mut self, _semitones: f32) {}

    /// Release every currently held voice while preserving its normal release
    /// envelope. Default: ignore.
    fn stop_all(&mut self) {}

    /// How many signals this processor writes, one block after another, into
    /// its output buffer. Most processors write one. A two-lane processor (a
    /// voice pool, a stereo effect chain) writes its left signal to the first
    /// block and its right signal to the second, so the one-channel graph can
    /// carry a stereo image. Read the lanes with [`LaneTap`] or with the
    /// engine's lane-aware track reads.
    fn lanes(&self) -> usize {
        1
    }

    /// How many frames this processor delays its input at `sample_rate`. A
    /// lookahead limiter reports its lookahead. Default: 0.
    fn latency(&self, _sample_rate: f64) -> usize {
        0
    }

    /// Number of currently active voices (including release tails). Used by the
    /// engine to skip per-track work on silent tracks. Default: 0 (treat as
    /// inactive — non-voice processors don't gate the per-track loop).
    fn active_count(&self) -> usize {
        0
    }

    /// Handles to the gain-reduction meters the processor writes each block
    /// (see [`super::meter`]). A compressor, a limiter, a clipper and a noise gate have
    /// one. A multiband compressor has one for the whole processor first,
    /// then one per band from the lowest. Default: none.
    fn gain_reduction_meters(&self) -> Vec<super::meter::GainReductionMeter> {
        Vec::new()
    }
}

/// [`Processor::as_any`] and [`Processor::as_any_mut`] that return the
/// processor itself, for use inside an `impl Processor`.
macro_rules! downcastable {
    () => {
        fn as_any(&self) -> Option<&dyn std::any::Any> {
            Some(self)
        }

        fn as_any_mut(&mut self) -> Option<&mut dyn std::any::Any> {
            Some(self)
        }
    };
}
pub(crate) use downcastable;

/// `other` as a `T`, when it is one. A [`Processor::copy_state_from`] starts
/// with it.
pub fn state_source<T: 'static>(other: &dyn Processor) -> Option<&T> {
    match other.as_any().and_then(|any| any.downcast_ref::<T>()) {
        Some(found) => Some(found),
        None => state_source(other.wrapped()?),
    }
}

/// `other` as a `T` to change, when it is one. A
/// [`Processor::take_state_from`] starts with it.
pub fn state_source_mut<T: 'static>(other: &mut dyn Processor) -> Option<&mut T> {
    if other.as_any().is_some_and(|any| any.is::<T>()) {
        return other.as_any_mut()?.downcast_mut::<T>();
    }
    state_source_mut(other.wrapped_mut()?)
}

/// Whether each buffer of `to` has the length of the buffer of `from` at the
/// same index, so [`copy_buffers`] can copy them.
pub fn buffers_fit<T>(to: &[Vec<T>], from: &[Vec<T>]) -> bool {
    to.len() == from.len() && to.iter().zip(from).all(|(a, b)| a.len() == b.len())
}

/// Copy each buffer of `from` into the buffer of `to` at the same index,
/// without allocating. The lengths must fit, see [`buffers_fit`].
pub fn copy_buffers<T: Copy>(to: &mut [Vec<T>], from: &[Vec<T>]) {
    for (a, b) in to.iter_mut().zip(from) {
        a.copy_from_slice(b);
    }
}

/// Level under which sound counts as silence for the end of a render and for
/// [`Processor::holds_sound`]: -72 dBFS.
pub const QUIET_LEVEL: f32 = 2.511_886_4e-4;

/// Level above which a processor counts as holding sound (see
/// [`Processor::holds_sound`]): -120 dBFS. It is far below [`QUIET_LEVEL`],
/// because gain after the processor can make a quiet echo audible.
pub const HOLD_LEVEL: f32 = 1e-6;

/// `x`, or zero when its size is below 1e-20 (-400 dB). Recursive filters and
/// delay lines pass their state through this, so a decaying tail reaches zero
/// instead of turning into denormal numbers, which are slow on most CPUs.
#[inline(always)]
pub fn flush_tiny(x: f64) -> f64 {
    if x.abs() < 1e-20 { 0.0 } else { x }
}

/// [`flush_tiny`] for `f32` state.
#[inline(always)]
pub fn flush_tiny_f32(x: f32) -> f32 {
    if x.abs() < 1e-20 { 0.0 } else { x }
}

/// Most channels an effect keeps separate state for. The engine drives
/// effects with one channel (mono) or two (stereo).
pub const MAX_CHANNELS: usize = 2;

/// Run a per-channel effect over an interleaved buffer.
///
/// `step(channel, dry)` returns the wet sample for one channel of one frame.
/// It is called frame by frame, channel 0 first, so an effect keeps one state
/// per channel and indexes it with `channel`. Each channel sees only its own
/// input, so a stereo image passes through intact.
///
/// The engine never drives more than two channels. If a context does, the
/// channels after the second receive the mean of the first two outputs.
pub fn process_per_channel<F>(
    ctx: &ProcessContext,
    inputs: &[&[f32]],
    output: &mut [f32],
    mut step: F,
) where
    F: FnMut(usize, f32) -> f32,
{
    let channels = ctx.channels.max(1);
    let frames = output.len() / channels;
    let input = inputs.first().copied().unwrap_or(&[]);
    let own = channels.min(MAX_CHANNELS);
    for frame_idx in 0..frames {
        let base = frame_idx * channels;
        for ch in 0..own {
            let dry = input.get(base + ch).copied().unwrap_or(0.0);
            output[base + ch] = step(ch, dry);
        }
        if channels > MAX_CHANNELS {
            let mean = 0.5 * (output[base] + output[base + 1]);
            for ch in MAX_CHANNELS..channels {
                output[base + ch] = mean;
            }
        }
    }
}

/// Run an effect that needs both channels of a frame at once: a linked
/// compressor, a stereo reverb, a chorus with offset sides.
///
/// `step(left, right)` returns the wet `(left, right)` of one frame. With one
/// channel the input goes to both sides and the left result is written, so a
/// mono context hears the left side of the effect. Channels after the second
/// receive the mean of left and right.
pub fn process_stereo_frames<F>(
    ctx: &ProcessContext,
    inputs: &[&[f32]],
    output: &mut [f32],
    mut step: F,
) where
    F: FnMut(f32, f32) -> (f32, f32),
{
    let channels = ctx.channels.max(1);
    let frames = output.len() / channels;
    let input = inputs.first().copied().unwrap_or(&[]);
    for frame_idx in 0..frames {
        let base = frame_idx * channels;
        let left = input.get(base).copied().unwrap_or(0.0);
        if channels == 1 {
            output[base] = step(left, left).0;
            continue;
        }
        let right = input.get(base + 1).copied().unwrap_or(0.0);
        let (wet_l, wet_r) = step(left, right);
        output[base] = wet_l;
        output[base + 1] = wet_r;
        if channels > 2 {
            let mean = 0.5 * (wet_l + wet_r);
            for ch in 2..channels {
                output[base + ch] = mean;
            }
        }
    }
}

/// Copy one lane of a two-lane node's output into a one-lane output.
///
/// A two-lane node (see [`Processor::lanes`]) writes its left signal to the
/// first block of its output and its right signal to the second. A lane tap
/// gives the rest of the one-lane graph a plain view of one side. When the
/// input has one lane only, both taps copy it.
pub struct LaneTap {
    lane: usize,
}

impl LaneTap {
    pub fn new(lane: usize) -> Self {
        Self { lane }
    }
}

impl Processor for LaneTap {
    fn process(&mut self, _ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
        let input = inputs.last().copied().unwrap_or(&[]);
        let len = output.len();
        let start = if input.len() >= (self.lane + 1) * len { self.lane * len } else { 0 };
        let available = input.len().saturating_sub(start).min(len);
        output[..available].copy_from_slice(&input[start..start + available]);
        output[available..].fill(0.0);
    }

    fn set_param(&mut self, _name: &str, _value: f32) {}

    fn reset(&mut self) {}

    fn debug_name(&self) -> &'static str {
        "LaneTap"
    }

    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        Some(Box::new(LaneTap { lane: self.lane }))
    }

    fn active_count(&self) -> usize {
        1
    }
}

/// A node in the signal graph.
pub struct SignalNode {
    pub id: NodeId,
    pub processor: Box<dyn Processor>,
    pub inputs: Vec<NodeId>,
    pub rate: ProcessingRate,
    /// Output buffer (filled during processing).
    output: Vec<f32>,
    /// Whether the node has processed a block since it last joined the
    /// nodes the graph runs.
    ran: bool,
    /// The graph's block count when the node left the nodes the graph runs
    /// after it had run. A different count when it returns means it missed
    /// at least one block. The count wraps, so only inequality is compared.
    left_at_block: Option<u64>,
}

impl SignalNode {
    /// Allocate a node with an output buffer sized for `channels * block_size`
    /// interleaved samples — the pair-of-channels stereo contract documented on
    /// `ProcessContext`. Callers passing `channels = 1` get the historical mono
    /// behaviour; the production engine threads its `AudioConfig.channels`
    /// through `SignalGraph::new` so every node in the graph agrees on width.
    pub fn new(processor: Box<dyn Processor>, block_size: usize, channels: usize) -> Self {
        let rate = processor.rate();
        let len = processor.lanes().max(1) * channels.max(1) * block_size;
        Self {
            id: NodeId::new(),
            processor,
            inputs: Vec::new(),
            rate,
            output: vec![0.0; len],
            ran: false,
            left_at_block: None,
        }
    }

    pub fn add_input(&mut self, input: NodeId) -> bool {
        if self.inputs.contains(&input) {
            return false;
        }
        self.inputs.push(input);
        true
    }

    pub fn output(&self) -> &[f32] {
        &self.output
    }
}

/// A mixing bus for send/return routing.
#[derive(Debug)]
pub struct BusNode {
    /// The LEFT-channel summing node — receives pre-panned L contributions
    /// from each track in the bus (via `send_stereo_to_bus`).
    pub summing_node: NodeId,
    /// The RIGHT-channel summing node — receives pre-panned R contributions.
    /// When `send_to_bus` (non-stereo) is called, both `summing_node` and
    /// `summing_node_r` receive the same signal so the bus is centred.
    pub summing_node_r: NodeId,
    /// All nodes that feed into the LEFT summing node (for empty-bus detection).
    pub inputs: Vec<NodeId>,
    /// Left output of the bus after its effects (or a duck).
    /// `get_bus_output` returns this, or `summing_node` when None.
    pub effect_chain: Option<NodeId>,
    /// The node the left sum feeds: the bus's stereo effect node, or the
    /// head of a one-channel chain. Stored so a replacement chain can
    /// disconnect it.
    pub effect_chain_head: Option<NodeId>,
    /// Right-channel output of the bus's effects, and the node that reads the
    /// right sum. With a stereo chain the head is the same node as
    /// `effect_chain_head`.
    pub effect_chain_r: Option<NodeId>,
    pub effect_chain_head_r: Option<NodeId>,
    /// Destination bus summing pairs fed by this bus's current post-FX output.
    downstream_busses: Vec<(NodeId, NodeId)>,
}

impl BusNode {
    /// The left and right nodes the bus's audio leaves from: its effect
    /// chain's two outputs, a duck, or its two sums when it has no effects.
    pub fn outputs(&self) -> (NodeId, NodeId) {
        (self.effect_chain.unwrap_or(self.summing_node), self.effect_chain_r.unwrap_or(self.summing_node_r))
    }
}

/// A simple gain-multiplier node, used for send levels between buses.
pub struct GainNode {
    pub gain: f32,
}

impl GainNode {
    pub fn new(gain: f32) -> Self {
        Self { gain }
    }
}

impl Processor for GainNode {
    fn process(&mut self, _ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
        output.fill(0.0);
        if let Some(input) = inputs.first() {
            for (out, &inp) in output.iter_mut().zip(input.iter()) {
                *out = inp * self.gain;
            }
        }
    }

    fn set_param(&mut self, name: &str, value: f32) {
        if name == "gain" {
            self.gain = value;
        }
    }

    fn reset(&mut self) {}

    fn debug_name(&self) -> &'static str {
        "Gain"
    }

    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        Some(Box::new(GainNode { gain: self.gain }))
    }

    /// Always report one active voice so the engine never skips the gain node
    /// while its track is still playing.
    fn active_count(&self) -> usize {
        1
    }
}

/// A velocity-aware amplitude scaler: `gain = base + vel_depth * velocity`,
/// recomputed at each note-on from the voice's `set_param("velocity")` push.
///
/// This is the amplitude analogue of a velocity-tracking `Lpf` (`with_vel_depth`).
/// It backs the `amp(x)` native: `amp(@velocity)` yields `base = 0, vel_depth = 1`
/// so louder notes are louder; `amp(0.5)` is a plain constant scaler. Per-note
/// only (like `lpf_vel`), not per-sample. See sprint 580.
pub struct VelGain {
    /// Amplitude when velocity is 0.
    base: f32,
    /// How much a full-velocity note adds to the amplitude. 0 ⇒ constant gain.
    vel_depth: f32,
    /// Current effective gain (base + vel_depth * velocity), set at note-on.
    gain: f32,
}

impl VelGain {
    pub fn new(base: f32, vel_depth: f32) -> Self {
        // Until the first note-on, use the base gain (velocity 0).
        Self { base, vel_depth, gain: base }
    }
}

impl Processor for VelGain {
    fn process(&mut self, _ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
        output.fill(0.0);
        if let Some(input) = inputs.first() {
            for (out, &inp) in output.iter_mut().zip(input.iter()) {
                *out = inp * self.gain;
            }
        }
    }

    fn set_param(&mut self, name: &str, value: f32) {
        if name == "velocity" {
            self.gain = self.base + self.vel_depth * value;
        }
    }

    fn reset(&mut self) {}

    fn debug_name(&self) -> &'static str {
        "Amp"
    }

    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        Some(Box::new(VelGain { base: self.base, vel_depth: self.vel_depth, gain: self.gain }))
    }

    fn active_count(&self) -> usize {
        1
    }
}

/// A graph source node that receives audio injected from outside the graph.
///
/// Before each call to `SignalGraph::process`, the engine calls
/// `SignalGraph::inject_audio(id, &drum_buffer)` to write the current block of
/// audio (e.g., VoiceManager-rendered drum tracks) into this node's `pending`
/// buffer.  When the graph processes the node, `process()` copies `pending`
/// into `output` so downstream nodes (GainNodes, bus summing, FX chains) see
/// the injected audio as if it came from a regular synthesiser node.
///
/// This bridges the VoiceManager path (DrumSynth: kick, snare, hats) and the
/// signal-graph bus system, enabling drum bus effects (compressor, transient
/// shaper) to process drum audio — a requirement for professional mixing.
pub struct InjectableNode {
    pending: Vec<f32>,
}

impl InjectableNode {
    pub fn new(block_size: usize) -> Self {
        Self {
            pending: vec![0.0; block_size.max(1)],
        }
    }
}

impl Processor for InjectableNode {
    fn inject(&mut self, src: &[f32]) {
        let len = self.pending.len().min(src.len());
        self.pending[..len].copy_from_slice(&src[..len]);
        if len < self.pending.len() {
            self.pending[len..].fill(0.0);
        }
    }

    fn process(&mut self, _ctx: &ProcessContext, _inputs: &[&[f32]], output: &mut [f32]) {
        let len = output.len().min(self.pending.len());
        output[..len].copy_from_slice(&self.pending[..len]);
        if len < output.len() {
            output[len..].fill(0.0);
        }
    }

    fn takes_input(&self) -> bool {
        false
    }

    fn set_param(&mut self, _name: &str, _value: f32) {}

    fn reset(&mut self) {
        self.pending.fill(0.0);
    }

    fn debug_name(&self) -> &'static str {
        "Injectable"
    }

    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        Some(Box::new(InjectableNode {
            pending: vec![0.0; self.pending.len()],
        }))
    }

    /// Always report one active "voice" so the engine never skips this node
    /// while its track is potentially still playing (the engine's skip logic
    /// applies to VoiceManager tracks; injectable nodes use the graph fast-path).
    fn active_count(&self) -> usize {
        1
    }
}

/// The signal graph.
pub struct SignalGraph {
    nodes: HashMap<NodeId, SignalNode>,
    /// Topologically sorted node order.
    topology: Vec<NodeId>,
    /// The nodes of `topology` that `process` runs, in the same order. A node
    /// runs only if its output reaches a pinned node, a bus or the output
    /// node, unless nothing is pinned and `runs_unread` is on: then every
    /// node runs.
    live: Vec<NodeId>,
    /// Nodes whose output is read from outside the graph (a track's output,
    /// a voice pool).
    pinned: HashSet<NodeId>,
    /// Whether every node runs while nothing is pinned. A graph used on its
    /// own reads any node after `process`. The engine reads only pinned
    /// nodes, buses and the output, so it turns this off.
    runs_unread: bool,
    /// Cached outgoing adjacency (from -> [to...]) for fast cycle checks.
    outgoing: HashMap<NodeId, Vec<NodeId>>,
    /// Output node (final mix point).
    output_node: Option<NodeId>,
    _sample_rate: f64,
    block_size: usize,
    /// Channels per frame for every node's output buffer. The single source of
    /// truth for the graph's channel count — every `SignalNode` allocates its
    /// output as `channels * block_size`, and every `ProcessContext` driving
    /// this graph should pass `ctx.channels = self.channels`.
    channels: usize,
    /// Pending node replacements for hot-swap: the new processor, prepared,
    /// and an output buffer sized for it.
    pending_replacements: Vec<(NodeId, Box<dyn Processor>, Vec<f32>)>,
    /// The only writer of the engine's hand-back ring. Processors and
    /// buffers a replacement takes out of the graph go into it, and so does
    /// what each node hands back (see [`Processor::hand_back`]).
    retirer: super::retire::Retirer,
    /// A reader of the same ring, for [`SignalGraph::collect_retired`].
    collector: super::retire::RetireCollector,
    /// The input slices of the node being processed. Its capacity covers the
    /// node with the most inputs, so filling it never allocates. It is empty
    /// between blocks.
    input_scratch: Vec<&'static [f32]>,
    /// How many blocks `process` has run.
    blocks_processed: u64,
    /// Named mixing busses, in name order so every render sums them in the
    /// same order and two renders of one program are bit-identical.
    busses: std::collections::BTreeMap<String, BusNode>,
    /// Master mix levels per bus/track.
    master_levels: HashMap<String, f64>,
    /// Buses consumed as direct inputs of another bus are not also mixed dry.
    exclusive_bus_inputs: HashSet<String>,
    /// Precomputed topological waves of independent linear node chains for
    /// parallel execution in [`SignalGraph::process`].
    stages: Vec<Vec<Vec<NodeId>>>,
    /// Persistent spin-then-park worker pool, created lazily once a multi-chain
    /// graph has run enough blocks to amortize thread creation.
    worker_pool: Option<GraphWorkerPool>,
}

/// One node step inside a linear chain task executed by [`GraphWorkerPool`].
struct StepTask {
    node: *mut SignalNode,
    inputs: Vec<&'static [f32]>,
}

/// A linear sequence of nodes with no external fan-in/fan-out between them.
struct ChainTask {
    steps: Vec<StepTask>,
}

/// Read-only block context shared across worker threads for one stage dispatch.
#[derive(Clone, Copy)]
struct SharedCtx {
    sample_rate: f64,
    block_size: usize,
    channels: usize,
    time_samples: u64,
    tempo: f64,
    time_sig: (u8, u8),
    tempo_map_ptr: *const (u64, f64),
    tempo_map_len: usize,
    mod_sources_ptr: *const HashMap<String, Vec<f32>>,
}

struct BatchJob {
    tasks_ptr: *const ChainTask,
    tasks_len: usize,
    ctx: SharedCtx,
}

struct PoolShared {
    job: UnsafeCell<Option<BatchJob>>,
    generation: AtomicUsize,
    next_task: AtomicUsize,
    done_tasks: AtomicUsize,
    finished_workers: AtomicUsize,
    sleeping_workers: AtomicUsize,
    main_waiting: AtomicUsize,
    wake_lock: Mutex<usize>,
    wake_cv: Condvar,
    done_lock: Mutex<()>,
    done_cv: Condvar,
}

// SAFETY: `BatchJob` is only written by the owning thread while all workers are
// waiting at the previous generation, and read immutably by workers during the
// active generation. Each `ChainTask` owns disjoint `*mut SignalNode` pointers
// (verified by stage construction) and reads only completed earlier-stage or
// earlier-in-chain slices.
unsafe impl Sync for PoolShared {}
unsafe impl Send for PoolShared {}

struct GraphWorkerPool {
    shared: Arc<PoolShared>,
    workers: Vec<JoinHandle<()>>,
    generation: usize,
    /// Reusable per-stage task buffer so dispatch allocates nothing in steady state.
    task_scratch: Vec<ChainTask>,
}

impl GraphWorkerPool {
    fn new(worker_count: usize) -> Self {
        let shared = Arc::new(PoolShared {
            job: UnsafeCell::new(None),
            generation: AtomicUsize::new(0),
            next_task: AtomicUsize::new(0),
            done_tasks: AtomicUsize::new(0),
            finished_workers: AtomicUsize::new(0),
            sleeping_workers: AtomicUsize::new(0),
            main_waiting: AtomicUsize::new(0),
            wake_lock: Mutex::new(0),
            wake_cv: Condvar::new(),
            done_lock: Mutex::new(()),
            done_cv: Condvar::new(),
        });
        let mut workers = Vec::with_capacity(worker_count);
        for _ in 0..worker_count {
            let shared_w = Arc::clone(&shared);
            workers.push(std::thread::spawn(move || {
                let mut pool = BufferPool::new(0, 0);
                let mut seen_gen = 0usize;
                loop {
                    let mut cur_gen = shared_w.generation.load(Ordering::Acquire);
                    if cur_gen == seen_gen {
                        // Brief spin keeps consecutive 256-sample offline blocks sub-microsecond
                        // without touching the wake mutex.
                        for _ in 0..1024 {
                            std::hint::spin_loop();
                            cur_gen = shared_w.generation.load(Ordering::Acquire);
                            if cur_gen != seen_gen {
                                break;
                            }
                        }
                    }
                    if cur_gen == seen_gen {
                        shared_w.sleeping_workers.fetch_add(1, Ordering::SeqCst);
                        let mut guard = shared_w.wake_lock.lock().unwrap();
                        while {
                            cur_gen = shared_w.generation.load(Ordering::Acquire);
                            cur_gen == seen_gen
                        } {
                            guard = shared_w.wake_cv.wait(guard).unwrap();
                        }
                        drop(guard);
                        shared_w.sleeping_workers.fetch_sub(1, Ordering::Relaxed);
                    }
                    if cur_gen == usize::MAX {
                        break;
                    }
                    seen_gen = cur_gen;
                    Self::run_work(&shared_w, &mut pool);
                    let prev_done = shared_w.finished_workers.fetch_add(1, Ordering::SeqCst);
                    if prev_done + 1 == worker_count
                        && shared_w.main_waiting.load(Ordering::SeqCst) != 0
                    {
                        let _g = shared_w.done_lock.lock().unwrap();
                        shared_w.done_cv.notify_one();
                    }
                }
            }));
        }
        Self {
            shared,
            workers,
            generation: 0,
            task_scratch: Vec::new(),
        }
    }

    #[inline]
    fn run_work(shared: &PoolShared, pool: &mut BufferPool) {
        // SAFETY: While `generation` is active, `job` is immutable and valid.
        let Some(job) = (unsafe { &*shared.job.get() }) else {
            return;
        };
        let tasks = if job.tasks_len == 0 {
            &[]
        } else {
            unsafe { std::slice::from_raw_parts(job.tasks_ptr, job.tasks_len) }
        };
        let tempo_map = if job.ctx.tempo_map_len == 0 {
            &[]
        } else {
            unsafe { std::slice::from_raw_parts(job.ctx.tempo_map_ptr, job.ctx.tempo_map_len) }
        };
        let mod_sources = unsafe { job.ctx.mod_sources_ptr.as_ref() };
        let ctx = ProcessContext {
            sample_rate: job.ctx.sample_rate,
            block_size: job.ctx.block_size,
            channels: job.ctx.channels,
            buffers: pool,
            time_samples: job.ctx.time_samples,
            tempo: job.ctx.tempo,
            time_sig: job.ctx.time_sig,
            tempo_map,
            mod_sources,
        };
        loop {
            let idx = shared.next_task.fetch_add(1, Ordering::Relaxed);
            if idx >= tasks.len() {
                break;
            }
            for step in &tasks[idx].steps {
                // SAFETY: Each `SignalNode` pointer belongs exclusively to this task.
                let node = unsafe { &mut *step.node };
                node.processor.process(&ctx, &step.inputs, &mut node.output);
                node.ran = true;
            }
            shared.done_tasks.fetch_add(1, Ordering::Release);
        }
    }

    fn execute(&mut self, tasks: &[ChainTask], ctx: SharedCtx, main_pool: &mut BufferPool) {
        let len = tasks.len();
        if len == 0 {
            return;
        }
        self.shared.next_task.store(0, Ordering::Relaxed);
        self.shared.done_tasks.store(0, Ordering::Relaxed);
        self.shared.finished_workers.store(0, Ordering::Relaxed);
        // SAFETY: All workers have signalled `finished_workers` from the previous generation.
        unsafe {
            *self.shared.job.get() = Some(BatchJob {
                tasks_ptr: tasks.as_ptr(),
                tasks_len: len,
                ctx,
            });
        }
        self.generation += 1;
        let next_gen = self.generation;
        self.shared.generation.store(next_gen, Ordering::SeqCst);
        // Only lock the wake mutex if at least one worker actually went to sleep.
        if self.shared.sleeping_workers.load(Ordering::SeqCst) > 0 {
            let mut guard = self.shared.wake_lock.lock().unwrap();
            *guard = next_gen;
            drop(guard);
            self.shared.wake_cv.notify_all();
        }

        // Main thread also steals and executes tasks.
        Self::run_work(&self.shared, main_pool);

        let target_workers = self.workers.len();
        let mut spins = 0u32;
        while self.shared.done_tasks.load(Ordering::Acquire) < len
            || self.shared.finished_workers.load(Ordering::Acquire) < target_workers
        {
            if spins < 2048 {
                std::hint::spin_loop();
                spins += 1;
            } else {
                self.shared.main_waiting.store(1, Ordering::SeqCst);
                let mut guard = self.shared.done_lock.lock().unwrap();
                while self.shared.finished_workers.load(Ordering::Acquire) < target_workers {
                    guard = self.shared.done_cv.wait(guard).unwrap();
                }
                drop(guard);
                self.shared.main_waiting.store(0, Ordering::Relaxed);
                break;
            }
        }
        // SAFETY: Every worker has exited `run_work` for this generation.
        unsafe {
            *self.shared.job.get() = None;
        }
    }
}

impl Drop for GraphWorkerPool {
    fn drop(&mut self) {
        self.shared.generation.store(usize::MAX, Ordering::Release);
        {
            let mut guard = self.shared.wake_lock.lock().unwrap();
            *guard = usize::MAX;
        }
        self.shared.wake_cv.notify_all();
        for handle in self.workers.drain(..) {
            let _ = handle.join();
        }
    }
}

impl SignalGraph {
    /// Construct a graph with a fixed channel count. Every node allocated via
    /// `add_node` will have an output buffer sized `channels * block_size` —
    /// see `SignalNode::new`. `channels` is clamped to a minimum of 1.
    pub fn new(sample_rate: f64, block_size: usize, channels: usize) -> Self {
        let (mut retirer, collector) = super::retire::retire_channel(super::retire::RETIRE_CAPACITY);
        // Room for items handed back without a reservation, so even those
        // are freed when the graph is dropped.
        retirer.reserve_overflow(super::retire::RETIRE_CAPACITY);
        Self {
            nodes: HashMap::new(),
            topology: Vec::new(),
            live: Vec::new(),
            pinned: HashSet::new(),
            runs_unread: true,
            outgoing: HashMap::new(),
            output_node: None,
            _sample_rate: sample_rate,
            block_size,
            channels: channels.max(1),
            pending_replacements: Vec::new(),
            retirer,
            collector,
            input_scratch: Vec::new(),
            blocks_processed: 0,
            busses: std::collections::BTreeMap::new(),
            master_levels: HashMap::new(),
            exclusive_bus_inputs: HashSet::new(),
            stages: Vec::new(),
            worker_pool: None,
        }
    }

    /// Channels per frame for every node's output buffer in this graph.
    pub fn channels(&self) -> usize {
        self.channels
    }

    /// Block size (frames per process call) for every node in this graph.
    pub fn block_size(&self) -> usize {
        self.block_size
    }

    /// Add a node to the graph.
    #[must_use = "the NodeId is the only handle for connecting, reading, or removing the node"]
    pub fn add_node(&mut self, mut processor: Box<dyn Processor>) -> NodeId {
        processor.prepare(self._sample_rate, self.block_size);
        let node = SignalNode::new(processor, self.block_size, self.channels);
        let id = node.id;
        self.nodes.insert(id, node);
        self.rebuild_topology();
        id
    }

    /// Remove a node from the graph.
    pub fn remove_node(&mut self, id: NodeId) {
        self.nodes.remove(&id);
        self.pinned.remove(&id);
        // Remove references to this node
        for node in self.nodes.values_mut() {
            node.inputs.retain(|&input| input != id);
        }
        self.rebuild_topology();
    }

    /// Connect two nodes.
    pub fn connect(&mut self, from: NodeId, to: NodeId) {
        // Reject invalid connections that would create undefined processing order.
        if from == to {
            return;
        }
        if !self.nodes.contains_key(&from) || !self.nodes.contains_key(&to) {
            return;
        }
        if self.nodes.get(&to).is_some_and(|node| node.inputs.contains(&from)) {
            return;
        }
        if self.path_exists(to, from) {
            return;
        }

        let mut changed = false;
        if let Some(node) = self.nodes.get_mut(&to) {
            changed = node.add_input(from);
        }
        if changed {
            self.rebuild_topology();
        }
    }

    /// Disconnect two nodes.
    pub fn disconnect(&mut self, from: NodeId, to: NodeId) {
        let mut changed = false;
        if let Some(node) = self.nodes.get_mut(&to) {
            let before = node.inputs.len();
            node.inputs.retain(|&id| id != from);
            changed = node.inputs.len() != before;
        }
        if changed {
            self.rebuild_topology();
        }
    }

    /// Set the output node.
    pub fn set_output(&mut self, id: NodeId) {
        self.output_node = Some(id);
        self.refresh_live();
    }

    /// Run only the nodes whose output is read: those that reach a pinned
    /// node, a bus or the output node. The engine reads nothing else.
    pub fn run_only_read_nodes(&mut self) {
        self.runs_unread = false;
        self.refresh_live();
    }

    /// How many nodes `process` runs each block.
    pub fn running_node_count(&self) -> usize {
        self.live.len()
    }

    /// Remove every node that `process` does not run, such as a chain that
    /// served only as the recipe for copies. Call it once a program has
    /// built everything, never on the audio thread: it frees the nodes.
    pub fn remove_unread_nodes(&mut self) {
        let live: HashSet<NodeId> = self.live.iter().copied().collect();
        let before = self.nodes.len();
        self.nodes.retain(|id, _| live.contains(id));
        if self.nodes.len() == before {
            return;
        }
        for node in self.nodes.values_mut() {
            node.inputs.retain(|input| live.contains(input));
        }
        self.pinned.retain(|id| live.contains(id));
        self.rebuild_topology();
    }

    /// Copy the nodes of the chain `stages` that depend on its first stage
    /// into new nodes, and return each original with its copy. The chain's
    /// nodes are the ones a copy of the chain for a voice holds (see
    /// [`SignalGraph::clone_stages`]). A copied node reads the copy of every
    /// copied node it reads, and every other input, such as a modulation
    /// source shared with other chains, as the original does. The first
    /// stage's copy has no input from before the chain. `None` when a node
    /// cannot be copied.
    pub fn copy_chain_nodes(&mut self, stages: &[NodeId]) -> Option<Vec<(NodeId, NodeId)>> {
        let plan = CopyPlan::new(self, stages, None)?;
        let first = *stages.first()?;
        let mut inside: HashSet<NodeId> = HashSet::new();
        for id in &plan.order {
            let reads_inside = plan
                .inputs
                .get(id)?
                .iter()
                .any(|input| matches!(input, PlanInput::Node(from) if inside.contains(from)));
            if *id == first || reads_inside {
                inside.insert(*id);
            }
        }
        let processors = plan
            .order
            .iter()
            .filter(|id| inside.contains(id))
            .map(|&id| Some((id, self.nodes.get(&id)?.processor.clone_processor()?)))
            .collect::<Option<Vec<_>>>()?;
        let mut copies: HashMap<NodeId, NodeId> = HashMap::new();
        let mut pairs = Vec::with_capacity(processors.len());
        for (id, processor) in processors {
            let copy = self.add_node(processor);
            for input in plan.inputs.get(&id)? {
                if let PlanInput::Node(from) = input {
                    self.connect(copies.get(from).copied().unwrap_or(*from), copy);
                }
            }
            copies.insert(id, copy);
            pairs.push((id, copy));
        }
        Some(pairs)
    }

    /// Mark a node whose output is read from outside the graph. Once any node
    /// is pinned, `process` skips the nodes whose output reaches no pinned
    /// node, no bus and not the output node, such as a synth's template
    /// chain.
    pub fn pin(&mut self, id: NodeId) {
        if self.pinned.insert(id) {
            self.refresh_live();
        }
    }

    /// Recompute which nodes `process` runs.
    ///
    /// A node that stops running after it has run keeps the state of its last
    /// block. When it runs again after it missed at least one block, it is
    /// reset first, so it starts from silence instead of replaying sound from
    /// before the pause. A node taken out and put back between two blocks
    /// missed nothing and keeps its state.
    fn refresh_live(&mut self) {
        let live: Vec<NodeId> = if self.pinned.is_empty() && self.runs_unread {
            self.topology.clone()
        } else {
            let mut stack: Vec<NodeId> = self.pinned.iter().copied().collect();
            stack.extend(self.output_node);
            for bus in self.busses.values() {
                stack.extend([bus.summing_node, bus.summing_node_r]);
                stack.extend(bus.effect_chain);
                stack.extend(bus.effect_chain_r);
            }
            let mut reached: HashSet<NodeId> = HashSet::new();
            while let Some(id) = stack.pop() {
                if !reached.insert(id) {
                    continue;
                }
                if let Some(node) = self.nodes.get(&id) {
                    stack.extend(node.inputs.iter().copied());
                }
            }
            self.topology.iter().copied().filter(|id| reached.contains(id)).collect()
        };
        let now: HashSet<NodeId> = live.iter().copied().collect();
        for id in &self.live {
            if now.contains(id) {
                continue;
            }
            if let Some(node) = self.nodes.get_mut(id) {
                if node.ran {
                    node.ran = false;
                    node.left_at_block = Some(self.blocks_processed);
                }
            }
        }
        for id in &live {
            if let Some(node) = self.nodes.get_mut(id) {
                if let Some(left_at) = node.left_at_block.take() {
                    if left_at != self.blocks_processed {
                        node.processor.reset();
                        node.output.fill(0.0);
                    } else {
                        node.ran = true;
                    }
                }
            }
        }
        self.live = live;
        self.rebuild_stages();
    }

    /// Partition `self.live` into topological waves of independent linear chains
    /// so independent tracks (e.g. voice pool -> stereo FX) run concurrently.
    fn rebuild_stages(&mut self) {
        self.stages.clear();
        if self.live.is_empty() {
            return;
        }
        let live_set: HashSet<NodeId> = self.live.iter().copied().collect();
        let mut live_in: HashMap<NodeId, Vec<NodeId>> = HashMap::with_capacity(self.live.len());
        let mut live_out: HashMap<NodeId, Vec<NodeId>> = HashMap::with_capacity(self.live.len());
        for &id in &self.live {
            let ins: Vec<NodeId> = self
                .nodes
                .get(&id)
                .map(|n| n.inputs.iter().copied().filter(|inp| live_set.contains(inp)).collect())
                .unwrap_or_default();
            for &inp in &ins {
                live_out.entry(inp).or_default().push(id);
            }
            live_in.insert(id, ins);
        }

        // Fuse linear 1-to-1 chains in topological order.
        let mut chains: Vec<Vec<NodeId>> = Vec::new();
        let mut node_to_chain: HashMap<NodeId, usize> = HashMap::with_capacity(self.live.len());
        for &id in &self.live {
            let ins = &live_in[&id];
            let continued = if ins.len() == 1 {
                let prev = ins[0];
                if live_out.get(&prev).is_some_and(|outs| outs.len() == 1) {
                    node_to_chain.get(&prev).copied()
                } else {
                    None
                }
            } else {
                None
            };
            if let Some(cidx) = continued {
                chains[cidx].push(id);
                node_to_chain.insert(id, cidx);
            } else {
                let cidx = chains.len();
                chains.push(vec![id]);
                node_to_chain.insert(id, cidx);
            }
        }

        // Compute topological depth (stage) of each chain.
        let mut chain_stage = vec![0usize; chains.len()];
        let mut max_stage = 0usize;
        for (cidx, chain) in chains.iter().enumerate() {
            let head = chain[0];
            let mut stage = 0usize;
            for &inp in &live_in[&head] {
                if let Some(&pred_chain) = node_to_chain.get(&inp) {
                    if pred_chain != cidx {
                        stage = stage.max(chain_stage[pred_chain] + 1);
                    }
                }
            }
            chain_stage[cidx] = stage;
            max_stage = max_stage.max(stage);
        }

        self.stages.resize_with(max_stage + 1, Vec::new);
        for (cidx, chain) in chains.into_iter().enumerate() {
            self.stages[chain_stage[cidx]].push(chain);
        }
    }

    /// Whether a node the graph runs still holds sound (see
    /// [`Processor::holds_sound`]).
    pub fn holds_sound(&self) -> bool {
        self.live
            .iter()
            .any(|id| self.nodes.get(id).is_some_and(|node| node.processor.holds_sound()))
    }

    /// Queue a node replacement for hot-swap. The new processor is prepared
    /// and its output buffer is allocated here, so the swap at the next block
    /// boundary only moves pointers. The replaced processor goes into the
    /// hand-back ring, and [`SignalGraph::collect_retired`] frees it.
    pub fn queue_replacement(&mut self, id: NodeId, mut processor: Box<dyn Processor>) {
        processor.prepare(self._sample_rate, self.block_size);
        self.retirer.reserve(1);
        let len = processor.lanes().max(1) * self.channels * self.block_size;
        self.pending_replacements.push((id, processor, vec![0.0; len]));
    }

    /// The writer of the hand-back ring, for the engine's own hand-backs.
    pub fn retirer_mut(&mut self) -> &mut super::retire::Retirer {
        &mut self.retirer
    }

    /// A reader of the hand-back ring, to free its items from any thread.
    pub fn retire_collector(&self) -> super::retire::RetireCollector {
        self.collector.clone()
    }

    /// Free everything the audio thread handed back: replaced processors,
    /// and note expressions voices stopped using. Returns how many items it
    /// freed. Call it from a thread other than the audio thread, or between
    /// blocks of an offline render.
    pub fn collect_retired(&self) -> usize {
        self.collector.collect()
    }

    /// Process the graph and return the output node's buffer.
    pub fn process(&mut self, ctx: &mut ProcessContext) -> Option<&[f32]> {
        // Apply pending replacements at the block boundary. Each swap hands
        // the old processor and, when the width changes, the old buffer back.
        for (id, processor, buffer) in self.pending_replacements.drain(..) {
            if let Some(node) = self.nodes.get_mut(&id) {
                let old = std::mem::replace(&mut node.processor, processor);
                let old_buffer = if node.output.len() != buffer.len() {
                    std::mem::replace(&mut node.output, buffer)
                } else {
                    buffer
                };
                self.retirer.retire(super::retire::Retired::Processor(old, old_buffer));
            } else {
                self.retirer.retire(super::retire::Retired::Processor(processor, buffer));
            }
        }

        let has_parallel_stage = self.stages.iter().any(|s| s.len() >= 2);
        if has_parallel_stage && self.blocks_processed >= 8 && self.worker_pool.is_none() {
            let avail = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1);
            if avail >= 2 {
                self.worker_pool = Some(GraphWorkerPool::new((avail.min(6) - 1).max(1)));
            }
        }

        if let Some(mut pool) = self.worker_pool.take() {
            let shared_ctx = SharedCtx {
                sample_rate: ctx.sample_rate,
                block_size: ctx.block_size,
                channels: ctx.channels,
                time_samples: ctx.time_samples,
                tempo: ctx.tempo,
                time_sig: ctx.time_sig,
                tempo_map_ptr: ctx.tempo_map.as_ptr(),
                tempo_map_len: ctx.tempo_map.len(),
                mod_sources_ptr: ctx.mod_sources.map_or(std::ptr::null(), |m| m as *const _),
            };
            let mut tasks = std::mem::take(&mut pool.task_scratch);
            for stage in &self.stages {
                if stage.len() == 1 {
                    let mut inputs = std::mem::take(&mut self.input_scratch);
                    for &id in &stage[0] {
                        inputs.clear();
                        if let Some(node) = self.nodes.get(&id) {
                            for input_id in &node.inputs {
                                if let Some(input_node) = self.nodes.get(input_id) {
                                    let slice: &'static [f32] = unsafe {
                                        std::slice::from_raw_parts(
                                            input_node.output.as_ptr(),
                                            input_node.output.len(),
                                        )
                                    };
                                    inputs.push(slice);
                                }
                            }
                        }
                        if let Some(node) = self.nodes.get_mut(&id) {
                            node.processor.process(ctx, &inputs, &mut node.output);
                            node.ran = true;
                        }
                    }
                    inputs.clear();
                    self.input_scratch = inputs;
                } else {
                    // Reuse existing `ChainTask` / `StepTask` / `inputs` Vec capacities
                    // so steady-state 256-sample blocks do zero heap allocations.
                    if tasks.len() < stage.len() {
                        tasks.resize_with(stage.len(), || ChainTask { steps: Vec::new() });
                    }
                    let task_count = stage.len();
                    for (task_slot, chain) in tasks[..task_count].iter_mut().zip(stage.iter()) {
                        let mut step_count = 0usize;
                        for &id in chain {
                            if let Some(node_ref) = self.nodes.get(&id) {
                                let node_ptr = node_ref as *const SignalNode as *mut SignalNode;
                                if step_count >= task_slot.steps.len() {
                                    task_slot.steps.push(StepTask {
                                        node: node_ptr,
                                        inputs: Vec::with_capacity(node_ref.inputs.len()),
                                    });
                                } else {
                                    task_slot.steps[step_count].node = node_ptr;
                                    task_slot.steps[step_count].inputs.clear();
                                }
                                let step_inputs = &mut task_slot.steps[step_count].inputs;
                                for input_id in &node_ref.inputs {
                                    if let Some(input_node) = self.nodes.get(input_id) {
                                        let slice: &'static [f32] = unsafe {
                                            std::slice::from_raw_parts(
                                                input_node.output.as_ptr(),
                                                input_node.output.len(),
                                            )
                                        };
                                        step_inputs.push(slice);
                                    }
                                }
                                step_count += 1;
                            }
                        }
                        task_slot.steps.truncate(step_count);
                    }
                    pool.execute(&tasks[..task_count], shared_ctx, ctx.buffers);
                }
            }
            for task in &mut tasks {
                for step in &mut task.steps {
                    step.inputs.clear();
                }
            }
            pool.task_scratch = tasks;
            self.worker_pool = Some(pool);
        } else {
            let mut inputs = std::mem::take(&mut self.input_scratch);
            for idx in 0..self.live.len() {
                let id = self.live[idx];
                inputs.clear();
                if let Some(node) = self.nodes.get(&id) {
                    for input_id in &node.inputs {
                        if let Some(input_node) = self.nodes.get(input_id) {
                            // SAFETY: a node is never its own input, so the
                            // slice does not alias the output written below, and
                            // the node map is not changed while the slice lives.
                            // `inputs` is cleared before this block returns.
                            let slice: &'static [f32] = unsafe {
                                std::slice::from_raw_parts(input_node.output.as_ptr(), input_node.output.len())
                            };
                            inputs.push(slice);
                        }
                    }
                }
                if let Some(node) = self.nodes.get_mut(&id) {
                    node.processor.process(ctx, &inputs, &mut node.output);
                    node.ran = true;
                }
            }
            inputs.clear();
            self.input_scratch = inputs;
        }
        for idx in 0..self.live.len() {
            if let Some(node) = self.nodes.get_mut(&self.live[idx]) {
                node.processor.hand_back(&mut self.retirer);
            }
        }
        self.blocks_processed = self.blocks_processed.wrapping_add(1);

        // Return output node's buffer
        self.output_node.and_then(|id|
            self.nodes.get(&id).map(|n| n.output.as_slice()))
    }

    /// Whether sound from `from` reaches `to` through the graph's edges.
    pub fn feeds(&self, from: NodeId, to: NodeId) -> bool {
        from == to || self.path_exists(from, to)
    }

    /// Return true if `target` is reachable from `start` by following node outputs.
    fn path_exists(&self, start: NodeId, target: NodeId) -> bool {
        if start == target {
            return true;
        }

        let mut stack = vec![start];
        let mut visited: HashSet<NodeId> = HashSet::new();

        while let Some(current) = stack.pop() {
            if !visited.insert(current) {
                continue;
            }

            if let Some(successors) = self.outgoing.get(&current) {
                for &succ in successors {
                    if succ == target {
                        return true;
                    }
                    stack.push(succ);
                }
            }
        }

        false
    }

    fn can_add_edges_atomically(&self, edges: &[(NodeId, NodeId)]) -> bool {
        for &(from, to) in edges {
            if from == to || !self.nodes.contains_key(&from) || !self.nodes.contains_key(&to) {
                return false;
            }
            let exists = self.nodes.get(&to).is_some_and(|node| node.inputs.contains(&from));
            if !exists && self.path_exists(to, from) {
                return false;
            }
        }
        for (index, &(from, to)) in edges.iter().enumerate() {
            let exists = self.nodes.get(&to).is_some_and(|node| node.inputs.contains(&from));
            if exists {
                continue;
            }
            for &(other_from, other_to) in &edges[index + 1..] {
                let other_exists = self.nodes.get(&other_to)
                    .is_some_and(|node| node.inputs.contains(&other_from));
                if !other_exists
                    && self.path_exists(to, other_from)
                    && self.path_exists(other_to, from)
                {
                    return false;
                }
            }
        }
        true
    }

    /// Rebuild topological sort after graph changes.
    fn rebuild_topology(&mut self) {
        // Deterministic topological sort (Kahn's algorithm + min-heap).
        let mut in_degree: HashMap<NodeId, usize> = HashMap::new();
        let mut edges: HashMap<NodeId, Vec<NodeId>> = HashMap::new();

        // Initialize
        for (&id, node) in &self.nodes {
            in_degree.entry(id).or_insert(0);
            for &input in &node.inputs {
                *in_degree.entry(id).or_insert(0) += 1;
                edges.entry(input).or_default().push(id);
            }
        }

        // Keep successor visitation order deterministic.
        for successors in edges.values_mut() {
            successors.sort_unstable();
        }

        // Find nodes with no inputs.
        let mut queue: BinaryHeap<Reverse<NodeId>> = in_degree
            .iter()
            .filter(|(_, &degree)| degree == 0)
            .map(|(&id, _)| Reverse(id))
            .collect();

        let mut sorted = Vec::with_capacity(self.nodes.len());

        while let Some(Reverse(id)) = queue.pop() {
            sorted.push(id);
            if let Some(successors) = edges.get(&id) {
                for &succ in successors {
                    if let Some(degree) = in_degree.get_mut(&succ) {
                        *degree -= 1;
                        if *degree == 0 {
                            queue.push(Reverse(succ));
                        }
                    }
                }
            }
        }

        // Cycles are not valid, but keep output deterministic if one slips in.
        if sorted.len() < self.nodes.len() {
            let sorted_set: HashSet<NodeId> = sorted.iter().copied().collect();
            let mut remaining: Vec<NodeId> = self.nodes
                .keys()
                .copied()
                .filter(|id| !sorted_set.contains(id))
                .collect();
            remaining.sort_unstable();
            sorted.extend(remaining);
        }

        self.outgoing = edges;
        self.topology = sorted;
        let most_inputs = self.nodes.values().map(|node| node.inputs.len()).max().unwrap_or(0);
        self.input_scratch.reserve(most_inputs);
        self.refresh_live();
    }

    /// Get a reference to a node.
    pub fn get_node(&self, id: NodeId) -> Option<&SignalNode> {
        self.nodes.get(&id)
    }

    /// Get a mutable reference to a node.
    pub fn get_node_mut(&mut self, id: NodeId) -> Option<&mut SignalNode> {
        self.nodes.get_mut(&id)
    }

    /// Bring every processor back to rest, as if no audio had gone through.
    pub fn reset_processors(&mut self) {
        for node in self.nodes.values_mut() {
            node.processor.reset();
        }
    }

    /// Get all node IDs.
    pub fn node_ids(&self) -> impl Iterator<Item = NodeId> + '_ {
        self.nodes.keys().copied()
    }

    /// Get node count.
    pub fn node_count(&self) -> usize {
        self.nodes.len()
    }

    /// Get topology order.
    pub fn topology(&self) -> &[NodeId] {
        &self.topology
    }

    /// Get output node ID.
    pub fn output_node(&self) -> Option<NodeId> {
        self.output_node
    }

    /// Get a node's output buffer (available after processing).
    pub fn get_node_output(&self, id: NodeId) -> Option<&[f32]> {
        self.nodes.get(&id).map(|n| n.output())
    }

    /// Inject external audio into a node's processor before `graph.process()`.
    ///
    /// Calls `Processor::inject(src)` on the node's processor. Only
    /// `InjectableNode` implements this non-trivially; all other processors
    /// ignore it. Returns `true` if the node exists.
    ///
    /// Used by the engine to feed VoiceManager drum-track audio into the graph
    /// so it can propagate through bus summing nodes and bus effect chains.
    pub fn inject_audio(&mut self, id: NodeId, src: &[f32]) -> bool {
        if let Some(node) = self.nodes.get_mut(&id) {
            node.processor.inject(src);
            true
        } else {
            false
        }
    }

    /// Get all connections as (from, to) pairs.
    pub fn connections(&self) -> Vec<(NodeId, NodeId)> {
        let mut conns = Vec::new();
        for (&id, node) in &self.nodes {
            for &input in &node.inputs {
                conns.push((input, id));
            }
        }
        conns
    }

    /// Each bus's name and the node that runs its stereo effect chain, for
    /// the buses that have one, in name order.
    pub fn bus_effect_nodes(&self) -> impl Iterator<Item = (&str, NodeId)> + '_ {
        self.busses.iter().filter_map(|(name, bus)| bus.effect_chain_head.map(|head| (name.as_str(), head)))
    }

    /// Get input node IDs for a given node.
    pub fn node_inputs(&self, id: NodeId) -> Option<&[NodeId]> {
        self.nodes.get(&id).map(|n| n.inputs.as_slice())
    }

    /// Extract a linear signal chain ending at the given output node.
    /// Returns processors in order from source (oscillator) to sink (output).
    /// Only works for simple linear chains (each node has at most one audio input).
    pub fn extract_chain(&self, output: NodeId) -> Vec<NodeId> {
        let mut chain = Vec::new();
        let mut current = output;

        // Walk backwards from output to source
        loop {
            chain.push(current);
            match self.nodes.get(&current) {
                Some(node) if !node.inputs.is_empty() => {
                    // Follow the last input (audio path from Arrow operator).
                    // Earlier inputs are modulation side-chains (from lpf_mod, etc.).
                    current = *node.inputs.last().unwrap();
                }
                _ => break,
            }
        }

        chain.reverse(); // Source first, output last
        chain
    }

    /// Clone processors from a chain of node IDs, from source to sink, as
    /// [`SignalGraph::extract_chain`] gives it: the first stage's last input,
    /// when it has one, is the audio the copy receives. Returns `None` if any
    /// processor in the chain, or in a chain that feeds one of them, cannot
    /// be cloned. The caller then plays the graph's own nodes instead, which
    /// keeps every stage.
    #[must_use = "None means a processor in the chain cannot be cloned; ignoring it produces a silent voice pool"]
    pub fn clone_chain_processors(&self, chain: &[NodeId]) -> Option<Vec<Box<dyn Processor>>> {
        self.clone_stages(chain, self.last_input_of_first(chain))
    }

    /// Clone the stages of a chain, from first to last. Each stage reads the
    /// stage before it. The first stage reads the audio the copy receives, in
    /// place of its graph input `first_input` when it has one there.
    ///
    /// A chain whose stages read nothing else is copied stage by stage. When
    /// a stage has other inputs, such as `mix` or `lpf_mod`, the chain is
    /// copied as the graph it is, into one [`CopiedGraph`]: every node that
    /// feeds the chain is copied once, and a node that feeds several inputs
    /// runs once per block.
    #[must_use = "None means a processor in the chain cannot be cloned"]
    pub fn clone_stages(&self, stages: &[NodeId], first_input: Option<NodeId>) -> Option<Vec<Box<dyn Processor>>> {
        let plan = CopyPlan::new(self, stages, first_input)?;
        if plan.is_series(stages) {
            return stages.iter().map(|id| self.nodes.get(id)?.processor.clone_processor()).collect();
        }
        Some(vec![Box::new(self.copy_graph(&plan)?) as Box<dyn Processor>])
    }

    /// A copy of the signal `id` carries, with every stage that feeds it, as
    /// one processor that takes no input.
    pub fn clone_source(&self, id: NodeId) -> Option<Box<dyn Processor>> {
        let chain = self.extract_chain(id);
        Some(Box::new(SeriesChain::new(self.clone_chain_processors(&chain)?)))
    }

    fn last_input_of_first(&self, chain: &[NodeId]) -> Option<NodeId> {
        chain.first().and_then(|first| self.nodes.get(first)).and_then(|node| node.inputs.last().copied())
    }

    /// Copy the nodes of `plan` as one processor.
    fn copy_graph(&self, plan: &CopyPlan) -> Option<CopiedGraph> {
        let index: HashMap<NodeId, usize> = plan.order.iter().enumerate().map(|(i, &id)| (id, i)).collect();
        let mut nodes = Vec::with_capacity(plan.order.len());
        for &id in &plan.order {
            let inputs = plan.inputs.get(&id)?;
            if inputs.len() > MAX_NODE_INPUTS {
                return None;
            }
            let at = nodes.len();
            let inputs = inputs
                .iter()
                .map(|input| match input {
                    PlanInput::Node(from) => index.get(from).filter(|&&j| j < at).map(|&from| CopiedInput::Node { from, edge: None }),
                    PlanInput::Outside => Some(CopiedInput::Outside),
                })
                .collect::<Option<Vec<_>>>()?;
            nodes.push(CopiedNode { processor: self.nodes.get(&id)?.processor.clone_processor()?, inputs });
        }
        Some(CopiedGraph::new(nodes, *index.get(&plan.first)?))
    }

    /// Every node whose output reaches `id`, through any input, with `id`.
    pub fn upstream_of(&self, id: NodeId) -> HashSet<NodeId> {
        let mut reached = HashSet::new();
        let mut stack = vec![id];
        while let Some(at) = stack.pop() {
            if reached.insert(at) {
                if let Some(node) = self.nodes.get(&at) {
                    stack.extend(node.inputs.iter().copied());
                }
            }
        }
        reached
    }

    /// The nodes [`SignalGraph::clone_chain_processors`] copies for `chain`:
    /// the chain and every node that feeds another input of one of its
    /// stages.
    pub fn nodes_cloned_for(&self, chain: &[NodeId]) -> HashSet<NodeId> {
        self.nodes_copied(chain, self.last_input_of_first(chain))
    }

    /// The nodes [`SignalGraph::clone_stages`] copies for `stages`.
    pub fn nodes_copied(&self, stages: &[NodeId], first_input: Option<NodeId>) -> HashSet<NodeId> {
        let mut copied: HashSet<NodeId> = stages.iter().copied().collect();
        if let Some(plan) = CopyPlan::new(self, stages, first_input) {
            copied.extend(plan.order);
        }
        copied
    }

    /// Create a new mixing bus.
    /// Returns the node ID of the bus's summing node.
    #[must_use = "the NodeId is needed to route signals into or out of the bus"]
    pub fn create_bus(&mut self, name: &str) -> NodeId {
        // Reuse existing bus if already created for this name.
        // This avoids leaking orphan summing nodes when users redefine a bus.
        if let Some(bus) = self.busses.get(name) {
            return bus.summing_node;
        }

        // Create separate L and R summing nodes for the bus.
        // Having two dedicated summing nodes lets each track's signal be
        // pre-panned BEFORE the bus effects chain, giving true per-track
        // stereo positioning within the bus (vs. the old "aggregate pan on
        // a single mono output" approach that collapsed all pans to one value).
        let l_mixer = Box::new(BusMixer::new());
        let r_mixer = Box::new(BusMixer::new());
        let summing_node   = self.add_node(l_mixer);
        let summing_node_r = self.add_node(r_mixer);

        self.busses.insert(
            name.to_string(),
            BusNode {
                summing_node,
                summing_node_r,
                inputs: Vec::new(),
                effect_chain: None,
                effect_chain_head: None,
                effect_chain_r: None,
                effect_chain_head_r: None,
                downstream_busses: Vec::new(),
            },
        );
        self.refresh_live();

        summing_node
    }

    /// Send a signal to a bus (centred, equal L and R contribution).
    ///
    /// Routes `from` into BOTH the L and R summing nodes of the bus so the
    /// signal appears centred in the stereo field.  Use `send_stereo_to_bus`
    /// when you have separately pre-panned L and R nodes.
    ///
    /// Returns `true` if the bus existed and the connections were made.
    #[must_use = "false means the named bus does not exist and the signal is unrouted"]
    pub fn send_to_bus(&mut self, from: NodeId, bus_name: &str) -> bool {
        let nodes = if let Some(bus) = self.busses.get_mut(bus_name) {
            if !bus.inputs.contains(&from) {
                bus.inputs.push(from);
            }
            Some((bus.summing_node, bus.summing_node_r))
        } else {
            None
        };

        if let Some((sum_l, sum_r)) = nodes {
            self.connect(from, sum_l);
            self.connect(from, sum_r);
            true
        } else {
            false
        }
    }

    /// Like [`send_to_bus`] but inserts a [`GainNode`] so the signal arrives at
    /// the bus summing nodes scaled by `gain` (0.0 = silent, 1.0 = full level).
    ///
    /// This is the primitive that backs the `send(signal, bus, level)` three-arg
    /// form.  The returned `NodeId` is the gain node, which can later be automated.
    ///
    /// Returns `None` if the named bus does not exist.
    pub fn send_to_bus_with_gain(
        &mut self,
        from: NodeId,
        bus_name: &str,
        gain: f32,
    ) -> Option<NodeId> {
        let sum_nodes = if let Some(bus) = self.busses.get_mut(bus_name) {
            if !bus.inputs.contains(&from) {
                bus.inputs.push(from);
            }
            Some((bus.summing_node, bus.summing_node_r))
        } else {
            None
        };

        let (sum_l, sum_r) = sum_nodes?;
        let gain_node = self.add_node(Box::new(GainNode::new(gain)));
        self.connect(from, gain_node);
        self.connect(gain_node, sum_l);
        self.connect(gain_node, sum_r);
        Some(gain_node)
    }

    /// Send pre-panned L and R signals into a bus for true per-track stereo.
    ///
    /// `from_l` should already carry the L-channel gain (e.g. `volume × pan_l`)
    /// and `from_r` should carry the R-channel gain (`volume × pan_r`).  This
    /// lets each track maintain its own stereo position even when multiple tracks
    /// share the same bus and its effect chain.
    ///
    /// Returns `true` if the bus existed and both connections were made.
    #[must_use = "false means the named bus does not exist and the signals are unrouted"]
    pub fn send_stereo_to_bus(
        &mut self,
        from_l: NodeId,
        from_r: NodeId,
        bus_name: &str,
    ) -> bool {
        let nodes = if let Some(bus) = self.busses.get_mut(bus_name) {
            if !bus.inputs.contains(&from_l) {
                bus.inputs.push(from_l);
            }
            Some((bus.summing_node, bus.summing_node_r))
        } else {
            None
        };
        if let Some((sum_l, sum_r)) = nodes {
            self.connect(from_l, sum_l);
            self.connect(from_r, sum_r);
            true
        } else {
            false
        }
    }

    /// Set the effects chain for a bus.
    /// Returns true if the bus existed and was updated.
    #[must_use = "false means the named bus does not exist and no effects were attached"]
    pub fn set_bus_effects(&mut self, bus_name: &str, effect_node: NodeId) -> bool {
        // Fetch the bus metadata we need before any mutation.
        // Crucially, we read `effect_chain_head` (not `effect_chain`) because
        // audio flows summing_node → HEAD → … → TAIL.  The previous
        // implementation wired summing_node to the TAIL, so any multi-node FX
        // chain had its head starved of input and produced silence.
        let (summing_node, old_head, replacing) = if let Some(bus) = self.busses.get_mut(bus_name) {
            let old_head = bus.effect_chain_head;
            let replacing = bus.effect_chain.is_some_and(|t| t != effect_node);
            bus.effect_chain = Some(effect_node);
            (Some(bus.summing_node), old_head, replacing)
        } else {
            (None, None, false)
        };

        let summing_node = match summing_node {
            Some(n) => n,
            None => return false,
        };

        // Disconnect summing_node from the HEAD of the old chain on replacement.
        // We stored the head separately so this lookup is O(1) and doesn't
        // walk into the graph after the summing→head edge was already added.
        if replacing {
            if let Some(old_head) = old_head {
                self.disconnect(summing_node, old_head);
            }
        }

        // Walk backward from the new tail to find the head (first node in the
        // chain), then wire summing_node → head so audio flows correctly:
        //   summing_node → head → … → effect_node (tail / bus output)
        // At this point summing_node is NOT yet connected to the new chain, so
        // extract_chain's backward walk is unambiguous.
        let new_chain = self.extract_chain(effect_node);
        let new_head = new_chain.first().copied().unwrap_or(effect_node);

        // Persist the head so the next replacement can disconnect cleanly.
        if let Some(bus) = self.busses.get_mut(bus_name) {
            bus.effect_chain_head = Some(new_head);
        }

        self.connect(summing_node, new_head);
        self.refresh_live();
        true
    }

    /// Give a bus a stereo effect chain. One [`StereoFxNode`] reads the
    /// bus's left and right sums together, so linked dynamics see both sides
    /// and a reverb or chorus can widen the bus. Two [`LaneTap`]s become the
    /// bus's left and right outputs. A chain set earlier is disconnected, and
    /// downstream buses follow the new outputs.
    ///
    /// [`StereoFxNode`]: super::stereo::StereoFxNode
    pub fn set_bus_effects_stereo(&mut self, bus_name: &str, processors: Vec<Box<dyn Processor>>) -> bool {
        let Some((sum_l, sum_r, old_head, old_head_r)) = self.busses.get(bus_name).map(|bus| {
            (bus.summing_node, bus.summing_node_r, bus.effect_chain_head, bus.effect_chain_head_r)
        }) else {
            return false;
        };
        for head in [old_head, old_head_r].into_iter().flatten() {
            self.disconnect(sum_l, head);
            self.disconnect(sum_r, head);
        }
        let fx = self.add_node(Box::new(super::stereo::StereoFxNode::pair(processors, self.block_size)));
        self.connect(sum_l, fx);
        self.connect(sum_r, fx);
        let tap_l = self.add_node(Box::new(LaneTap::new(0)));
        let tap_r = self.add_node(Box::new(LaneTap::new(1)));
        self.connect(fx, tap_l);
        self.connect(fx, tap_r);
        self.set_bus_output_nodes(bus_name, tap_l, tap_r);
        if let Some(bus) = self.busses.get_mut(bus_name) {
            bus.effect_chain_head = Some(fx);
            bus.effect_chain_head_r = Some(fx);
        }
        true
    }

    /// Route a named bus's post-FX stereo output into another bus.
    pub fn route_bus_to_bus(&mut self, source: &str, destination: &str, exclusive: bool) -> bool {
        self.route_bus_to_bus_with_gain(source, destination, exclusive, 1.0)
    }

    /// Route a bus into another through independent stereo gain nodes.
    pub fn route_bus_to_bus_with_gain(
        &mut self,
        source: &str,
        destination: &str,
        exclusive: bool,
        gain: f32,
    ) -> bool {
        if source == destination {
            return false;
        }
        let Some((left, right)) = self.busses.get(source).map(|bus| {
            (
                bus.effect_chain.unwrap_or(bus.summing_node),
                bus.effect_chain_r.unwrap_or(bus.summing_node_r),
            )
        }) else {
            return false;
        };
        let Some((sum_l, sum_r)) = self
            .busses
            .get(destination)
            .map(|bus| (bus.summing_node, bus.summing_node_r))
        else {
            return false;
        };
        if !self.can_add_edges_atomically(&[(left, sum_l), (right, sum_r)]) {
            return false;
        }
        let (route_l, route_r, inlet_l, inlet_r) = if (gain - 1.0).abs() < 1e-6 {
            (left, right, sum_l, sum_r)
        } else {
            let gain_l = self.add_node(Box::new(GainNode::new(gain)));
            let gain_r = self.add_node(Box::new(GainNode::new(gain)));
            self.connect(left, gain_l);
            self.connect(right, gain_r);
            (gain_l, gain_r, gain_l, gain_r)
        };
        self.connect(route_l, sum_l);
        self.connect(route_r, sum_r);
        if let Some(bus) = self.busses.get_mut(source) {
            if !bus.downstream_busses.contains(&(inlet_l, inlet_r)) {
                bus.downstream_busses.push((inlet_l, inlet_r));
            }
        }
        if let Some(bus) = self.busses.get_mut(destination) {
            if !bus.inputs.contains(&route_l) {
                bus.inputs.push(route_l);
            }
        }
        if exclusive {
            self.exclusive_bus_inputs.insert(source.to_string());
        }
        true
    }

    pub fn bus_is_exclusive_input(&self, name: &str) -> bool {
        self.exclusive_bus_inputs.contains(name)
    }

    pub fn bus_has_downstreams(&self, name: &str) -> bool {
        self.busses.get(name).is_some_and(|bus| !bus.downstream_busses.is_empty())
    }

    /// Retarget both channels of a bus and every downstream bus edge.
    pub fn set_bus_output_nodes(&mut self, bus_name: &str, left: NodeId, right: NodeId) -> bool {
        let Some((old_l, old_r, downstream)) = self.busses.get(bus_name).map(|bus| (
            bus.effect_chain.unwrap_or(bus.summing_node),
            bus.effect_chain_r.unwrap_or(bus.summing_node_r),
            bus.downstream_busses.clone(),
        )) else { return false };
        for (dest_l, dest_r) in &downstream {
            self.disconnect(old_l, *dest_l);
            self.disconnect(old_r, *dest_r);
            self.connect(left, *dest_l);
            self.connect(right, *dest_r);
        }
        if let Some(bus) = self.busses.get_mut(bus_name) {
            bus.effect_chain = Some(left);
            bus.effect_chain_r = Some(right);
        }
        self.refresh_live();
        true
    }

    /// Override the bus output node without rewiring the existing bus chain.
    ///
    /// This is useful for post-bus processors (e.g., ducking) that already have
    /// an explicit input connection from the previous bus output.
    #[must_use = "false means the named bus does not exist and the output node was not wired"]
    pub fn set_bus_output_node(&mut self, bus_name: &str, output_node: NodeId) -> bool {
        let Some((old_left, downstream)) = self.busses.get(bus_name).map(|bus| (
            bus.effect_chain.unwrap_or(bus.summing_node),
            bus.downstream_busses.clone(),
        )) else { return false };
        for (dest_left, _) in downstream {
            self.disconnect(old_left, dest_left);
            self.connect(output_node, dest_left);
        }
        if let Some(bus) = self.busses.get_mut(bus_name) {
            bus.effect_chain = Some(output_node);
        }
        self.refresh_live();
        true
    }

    /// Get a bus by name.
    pub fn get_bus(&self, name: &str) -> Option<&BusNode> {
        self.busses.get(name)
    }

    /// Get the output node ID for a bus (either effect chain output or summing node).
    pub fn get_bus_output(&self, name: &str) -> Option<NodeId> {
        self.busses.get(name).map(|bus|
            bus.effect_chain.unwrap_or(bus.summing_node))
    }

    /// Iterate over all named bus entries in the graph.
    pub fn bus_entries(&self) -> impl Iterator<Item = (&str, &BusNode)> {
        self.busses.iter().map(|(k, v)| (k.as_str(), v))
    }

    /// Return the number of buses currently registered.
    pub fn bus_count(&self) -> usize {
        self.busses.len()
    }

    /// Create a ducker (sidechain compressor) that ducks the target signal
    /// based on the trigger signal level.
    ///
    /// `triggers` holds one node, or the left and right outputs of a bus.
    /// `targets` holds one node, or the left and right outputs of a bus. With
    /// two targets the ducker writes two lanes, the ducked left and right.
    #[must_use = "the NodeId is needed to set this as the graph output or connect downstream"]
    pub fn create_ducker(
        &mut self,
        triggers: &[NodeId],
        targets: &[NodeId],
        amount_db: f64,
        attack: f64,
        release: f64,
    ) -> NodeId {
        let ducker = crate::audio::ducker::Ducker::new(amount_db)
            .with_attack(attack)
            .with_release(release)
            .with_inputs(triggers.len(), targets.len());
        let ducker_node = self.add_node(Box::new(ducker));
        // The ducker reads its inputs in order: the trigger, then the target.
        for &node in triggers.iter().chain(targets) {
            self.connect(node, ducker_node);
        }
        ducker_node
    }

    /// Set the level for a bus/track in the master mix.
    pub fn set_master_level(&mut self, name: &str, level_db: f64) {
        // Store master levels in a simple hash map for now
        // The actual mixing happens during rendering
        self.master_levels.insert(name.to_string(), level_db);
    }

    /// Get configured master levels by bus/track name.
    pub fn master_levels(&self) -> &HashMap<String, f64> {
        &self.master_levels
    }
}

/// Processors run one after another as one processor. A modulation source
/// that is a chain of stages is embedded in a voice this way.
pub struct SeriesChain {
    processors: Vec<Box<dyn Processor>>,
    /// Two buffers the stages write in turn. `prepare` sizes them.
    scratch: [Vec<f32>; 2],
}

impl SeriesChain {
    pub fn new(processors: Vec<Box<dyn Processor>>) -> Self {
        Self { processors, scratch: [Vec::new(), Vec::new()] }
    }

}

/// Most inputs a node copied out of the graph can have.
pub(crate) const MAX_NODE_INPUTS: usize = 16;

/// Where a node of a chain copy reads one of its inputs.
#[derive(Clone, Copy, PartialEq)]
enum PlanInput {
    Node(NodeId),
    /// The audio the copy receives.
    Outside,
}

/// What a copy of a chain holds: each node with the inputs it reads, in an
/// order where every node comes after the nodes that feed it. The last node
/// is the chain's last stage.
struct CopyPlan {
    first: NodeId,
    order: Vec<NodeId>,
    inputs: HashMap<NodeId, Vec<PlanInput>>,
}

impl CopyPlan {
    fn new(graph: &SignalGraph, stages: &[NodeId], first_input: Option<NodeId>) -> Option<Self> {
        let (&first, &last) = (stages.first()?, stages.last()?);
        let position: HashMap<NodeId, usize> = stages.iter().enumerate().map(|(i, &id)| (id, i)).collect();
        // A stage listed twice would read itself. The VM gives every use of
        // a stage its own node, so a list like that cannot be copied.
        if position.len() != stages.len() {
            return None;
        }
        // The inputs a node reads in the copy. The first stage reads the
        // audio the copy receives, in place of `first_input`, or after its
        // graph inputs when `first_input` is none of them. A later stage
        // reads the stage before it, as a graph input or after them. Any node
        // that reads `first_input` reads the received audio too, such as the
        // sum of a sound and its own delay in `v + (v -> delay(0.2))`.
        let inputs_of = |id: NodeId| -> Option<Vec<PlanInput>> {
            let graph_inputs = &graph.nodes.get(&id)?.inputs;
            let mut inputs: Vec<PlanInput> = graph_inputs
                .iter()
                .map(|&input| if Some(input) == first_input { PlanInput::Outside } else { PlanInput::Node(input) })
                .collect();
            let main = match position.get(&id) {
                Some(0) => Some((first_input, PlanInput::Outside)),
                Some(&k) => Some((Some(stages[k - 1]), PlanInput::Node(stages[k - 1]))),
                None => None,
            };
            if let Some((in_graph, reads)) = main {
                match in_graph.and_then(|input| graph_inputs.iter().position(|&i| i == input)) {
                    Some(at) => inputs[at] = reads,
                    None => inputs.push(reads),
                }
            }
            Some(inputs)
        };
        let mut inputs = HashMap::new();
        let mut order = Vec::new();
        // Depth first, a node is placed once every node that feeds it is.
        let mut stack = vec![(last, false)];
        while let Some((id, inputs_placed)) = stack.pop() {
            if inputs_placed {
                order.push(id);
                continue;
            }
            if inputs.contains_key(&id) {
                continue;
            }
            let reads = inputs_of(id)?;
            stack.push((id, true));
            for input in reads.iter().rev() {
                if let PlanInput::Node(from) = input {
                    if !inputs.contains_key(from) {
                        stack.push((*from, false));
                    }
                }
            }
            inputs.insert(id, reads);
        }
        Some(Self { first, order, inputs })
    }

    /// Whether each stage reads only the stage before it, and the first only
    /// the audio the copy receives.
    fn is_series(&self, stages: &[NodeId]) -> bool {
        self.order.len() == stages.len()
            && stages.iter().enumerate().all(|(k, id)| {
                let expected = if k == 0 { PlanInput::Outside } else { PlanInput::Node(stages[k - 1]) };
                self.inputs.get(id).is_some_and(|inputs| inputs[..] == [expected])
            })
    }
}

/// Where a copied node reads one of its inputs.
enum CopiedInput {
    /// The output of an earlier node of the copy. `edge` is the buffer of a
    /// mono signal that meets a stereo one there (see
    /// [`CopiedGraph::mono_in_stereo`]).
    Node { from: usize, edge: Option<usize> },
    /// The audio the copy receives. The chain's first stage reads it, and so
    /// does every node beside it that reads the same signal.
    Outside,
}

struct CopiedNode {
    processor: Box<dyn Processor>,
    inputs: Vec<CopiedInput>,
}

/// A chain with stages that have several inputs, copied out of the graph as
/// the graph it is. Each node runs once per block, in an order where the
/// nodes that feed it run first, and receives its inputs in the order the
/// graph gives them. The chain's first stage receives the audio the copy is
/// given. The output is the last node's output.
pub struct CopiedGraph {
    nodes: Vec<CopiedNode>,
    /// The node of the chain's first stage.
    head: usize,
    /// One output buffer per node. `prepare` sizes them.
    buffers: Vec<Vec<f32>>,
    /// Whether each node's output is stereo: the node is a stereo source,
    /// or a stereo signal reaches it.
    stereo: Vec<bool>,
    /// One buffer per input where a mono signal meets a stereo one.
    edge_buffers: Vec<Vec<f32>>,
    /// The left and right gain of a mono signal that meets a stereo one,
    /// set by a synth voice that runs the copy in stereo. A mono voice
    /// places its signal with the constant-power pan law, and a stereo voice
    /// only with a balance, so these gains keep a mono signal at the level
    /// and place it has on a mono voice. `None` outside a stereo voice.
    mono_in_stereo: Option<(f32, f32)>,
}

impl CopiedGraph {
    fn new(mut nodes: Vec<CopiedNode>, head: usize) -> Self {
        // Stereo travels through audio inputs. A control input, such as a
        // modulation source, does not make a node stereo, and its value is
        // never scaled.
        let mut stereo: Vec<bool> = Vec::with_capacity(nodes.len());
        for node in &nodes {
            let count = node.inputs.len();
            let from_stereo = node.inputs.iter().enumerate().any(|(k, input)| match input {
                CopiedInput::Node { from, .. } => {
                    node.processor.input_kind(k, count) == InputKind::Audio && stereo.get(*from).copied().unwrap_or(false)
                }
                CopiedInput::Outside => false,
            });
            stereo.push(node.processor.is_stereo_source() || from_stereo);
        }
        let mut edges = 0;
        for (i, node) in nodes.iter_mut().enumerate() {
            let count = node.inputs.len();
            for (k, input) in node.inputs.iter_mut().enumerate() {
                if let CopiedInput::Node { from, edge } = input {
                    let audio = node.processor.input_kind(k, count) == InputKind::Audio;
                    let mono = !stereo.get(*from).copied().unwrap_or(false);
                    *edge = (audio && stereo[i] && mono).then(|| {
                        edges += 1;
                        edges - 1
                    });
                }
            }
        }
        let buffers = nodes.iter().map(|_| Vec::new()).collect();
        Self { nodes, head, buffers, stereo, edge_buffers: vec![Vec::new(); edges], mono_in_stereo: None }
    }

    /// How many nodes the copy runs.
    pub fn node_count(&self) -> usize {
        self.nodes.len()
    }
}

impl Processor for CopiedGraph {
    /// Each node takes over the state of the node at the same place, when
    /// the two copies have the same nodes.
    fn copy_state_from(&mut self, other: &dyn Processor) -> bool {
        let Some(other) = state_source::<Self>(other) else { return false };
        if self.nodes.len() != other.nodes.len() {
            return false;
        }
        for (to, from) in self.nodes.iter_mut().zip(&other.nodes) {
            to.processor.copy_state_from(from.processor.as_ref());
        }
        true
    }

    fn process(&mut self, ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
        let len = output.len();
        for buffer in self.buffers.iter_mut().chain(self.edge_buffers.iter_mut()) {
            if buffer.len() < len {
                buffer.resize(len, 0.0);
            }
        }
        let outside = inputs.last().copied();
        let gains = self.mono_in_stereo.filter(|_| ctx.channels == 2);
        let Self { nodes, buffers, edge_buffers, .. } = self;
        for (i, node) in nodes.iter_mut().enumerate() {
            let (done, rest) = buffers.split_at_mut(i);
            if let Some((left, right)) = gains {
                for input in &node.inputs {
                    if let CopiedInput::Node { from, edge: Some(edge) } = input {
                        let scaled = &mut edge_buffers[*edge][..len];
                        let sources = done[*from][..len].as_chunks::<2>().0;
                        for (frame, &[l, r]) in scaled.as_chunks_mut::<2>().0.iter_mut().zip(sources) {
                            *frame = [l * left, r * right];
                        }
                    }
                }
            }
            let mut all: [&[f32]; MAX_NODE_INPUTS] = [&[]; MAX_NODE_INPUTS];
            let mut count = 0;
            for input in &node.inputs {
                all[count] = match input {
                    CopiedInput::Node { edge: Some(edge), .. } if gains.is_some() => &edge_buffers[*edge][..len],
                    CopiedInput::Node { from, .. } => &done[*from][..len],
                    CopiedInput::Outside => match outside {
                        Some(slice) => slice,
                        None => continue,
                    },
                };
                count += 1;
            }
            node.processor.process(ctx, &all[..count], &mut rest[0][..len]);
        }
        match buffers.last() {
            Some(last) => output.copy_from_slice(&last[..len]),
            None => output.fill(0.0),
        }
    }

    /// `freq` tunes the chain's first stage, the one a synth voice tunes to
    /// the note. `mono_in_stereo_left` and `mono_in_stereo_right` set the
    /// gains of [`CopiedGraph::mono_in_stereo`]. Every other parameter
    /// reaches every node.
    fn set_param(&mut self, name: &str, value: f32) {
        match name {
            "freq" | "frequency" => self.nodes[self.head].processor.set_param(name, value),
            "mono_in_stereo_left" => self.mono_in_stereo = Some((value, self.mono_in_stereo.map_or(value, |g| g.1))),
            "mono_in_stereo_right" => self.mono_in_stereo = Some((self.mono_in_stereo.map_or(value, |g| g.0), value)),
            _ => {
                for node in &mut self.nodes {
                    node.processor.set_param(name, value);
                }
            }
        }
    }

    fn reset(&mut self) {
        for node in &mut self.nodes {
            node.processor.reset();
        }
    }

    /// Restart every source of the copy, the nodes that read no other node,
    /// as a voice restarts the first stage of a chain of separate stages.
    /// The other stages keep their state.
    fn restart(&mut self) {
        for node in &mut self.nodes {
            if !node.inputs.iter().any(|input| matches!(input, CopiedInput::Node { .. })) {
                node.processor.restart();
            }
        }
    }

    fn prepare(&mut self, sample_rate: f64, max_frames: usize) {
        for buffer in self.buffers.iter_mut().chain(self.edge_buffers.iter_mut()) {
            if buffer.len() < 2 * max_frames {
                buffer.resize(2 * max_frames, 0.0);
            }
        }
        for node in &mut self.nodes {
            node.processor.prepare(sample_rate, max_frames);
        }
    }

    /// The copy is stereo when a stereo signal reaches its output.
    fn is_stereo_source(&self) -> bool {
        self.stereo.last().copied().unwrap_or(false)
    }

    fn holds_sound(&self) -> bool {
        self.nodes.iter().any(|node| node.processor.holds_sound())
    }

    fn takes_input(&self) -> bool {
        self.nodes[self.head].processor.takes_input()
    }

    fn follows_envelope(&self) -> bool {
        self.nodes.iter().any(|node| node.processor.follows_envelope())
    }

    /// The delay of the slowest path from an input to the output. The copy
    /// does not delay faster paths to match.
    fn latency(&self, sample_rate: f64) -> usize {
        let mut delays: Vec<usize> = Vec::with_capacity(self.nodes.len());
        for node in &self.nodes {
            let before = node
                .inputs
                .iter()
                .filter_map(|input| match input {
                    CopiedInput::Node { from, .. } => Some(delays[*from]),
                    CopiedInput::Outside => None,
                })
                .max()
                .unwrap_or(0);
            delays.push(before + node.processor.latency(sample_rate));
        }
        delays.last().copied().unwrap_or(0)
    }

    fn debug_name(&self) -> &'static str {
        "CopiedGraph"
    }

    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }

    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        let nodes = self
            .nodes
            .iter()
            .map(|node| {
                Some(CopiedNode {
                    processor: node.processor.clone_processor()?,
                    inputs: node
                        .inputs
                        .iter()
                        .map(|input| match input {
                            CopiedInput::Node { from, .. } => CopiedInput::Node { from: *from, edge: None },
                            CopiedInput::Outside => CopiedInput::Outside,
                        })
                        .collect(),
                })
            })
            .collect::<Option<Vec<_>>>()?;
        Some(Box::new(CopiedGraph::new(nodes, self.head)))
    }
}

impl Processor for SeriesChain {
    downcastable!();

    /// Each stage takes over the state of the stage at the same place, when
    /// the two chains have the same number of stages.
    fn copy_state_from(&mut self, other: &dyn Processor) -> bool {
        let Some(other) = state_source::<Self>(other) else { return false };
        if self.processors.len() != other.processors.len() {
            return false;
        }
        for (to, from) in self.processors.iter_mut().zip(&other.processors) {
            to.copy_state_from(from.as_ref());
        }
        true
    }

    fn process(&mut self, ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
        let len = output.len();
        for buffer in &mut self.scratch {
            if buffer.len() < len {
                buffer.resize(len, 0.0);
            }
        }
        let [first, second] = &mut self.scratch;
        let mut current: &mut [f32] = &mut first[..len];
        let mut other: &mut [f32] = &mut second[..len];
        for (i, processor) in self.processors.iter_mut().enumerate() {
            if i == 0 {
                processor.process(ctx, inputs, current);
            } else {
                processor.process(ctx, &[&*current], other);
                std::mem::swap(&mut current, &mut other);
            }
        }
        if self.processors.is_empty() {
            let input = inputs.last().copied().unwrap_or(&[]);
            let n = input.len().min(len);
            output[..n].copy_from_slice(&input[..n]);
            output[n..].fill(0.0);
        } else {
            output.copy_from_slice(current);
        }
    }

    fn set_param(&mut self, name: &str, value: f32) {
        for processor in &mut self.processors {
            processor.set_param(name, value);
        }
    }

    fn reset(&mut self) {
        for processor in &mut self.processors {
            processor.reset();
        }
    }

    fn follows_envelope(&self) -> bool {
        self.processors.iter().any(|p| p.follows_envelope())
    }

    fn is_stereo_source(&self) -> bool {
        self.processors.first().is_some_and(|p| p.is_stereo_source())
    }

    fn prepare(&mut self, sample_rate: f64, max_frames: usize) {
        for buffer in &mut self.scratch {
            if buffer.len() < 2 * max_frames {
                buffer.resize(2 * max_frames, 0.0);
            }
        }
        for processor in &mut self.processors {
            processor.prepare(sample_rate, max_frames);
        }
    }

    fn holds_sound(&self) -> bool {
        self.processors.iter().any(|p| p.holds_sound())
    }

    fn takes_input(&self) -> bool {
        self.processors.first().is_none_or(|p| p.takes_input())
    }

    fn debug_name(&self) -> &'static str {
        "SeriesChain"
    }

    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        let processors = self.processors.iter().map(|p| p.clone_processor()).collect::<Option<Vec<_>>>()?;
        Some(Box::new(SeriesChain::new(processors)))
    }
}

/// A pass-through processor for testing.
pub struct PassThrough;

impl Processor for PassThrough {
    fn process(&mut self, _ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
        if let Some(input) = inputs.first() {
            output.copy_from_slice(input);
        } else {
            output.fill(0.0);
        }
    }

    fn set_param(&mut self, _name: &str, _value: f32) {}

    fn reset(&mut self) {}

    fn debug_name(&self) -> &'static str {
        "PassThrough"
    }

    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        Some(Box::new(PassThrough))
    }
}

/// A constant value processor.
pub struct Constant {
    value: f32,
}

impl Constant {
    pub fn new(value: f32) -> Self {
        Self { value }
    }
}

impl Processor for Constant {
    fn process(&mut self, _ctx: &ProcessContext, _inputs: &[&[f32]], output: &mut [f32]) {
        output.fill(self.value);
    }

    fn takes_input(&self) -> bool {
        false
    }

    fn set_param(&mut self, name: &str, value: f32) {
        if name == "value" {
            self.value = value;
        }
    }

    fn reset(&mut self) {}

    fn rate(&self) -> ProcessingRate {
        ProcessingRate::Control
    }

    fn debug_name(&self) -> &'static str {
        "Constant"
    }

    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        Some(Box::new(Constant::new(self.value)))
    }
}

/// A bus mixer that sums multiple inputs.
pub struct BusMixer {
    gain: f32,
}

impl BusMixer {
    pub fn new() -> Self {
        Self { gain: 1.0 }
    }
}

impl Default for BusMixer {
    fn default() -> Self {
        Self::new()
    }
}

impl Processor for BusMixer {
    fn input_kind(&self, _index: usize, _count: usize) -> InputKind {
        InputKind::Audio
    }

    fn process(&mut self, _ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
        // Clear output buffer
        output.fill(0.0);

        // Sum all inputs
        for input in inputs {
            for (out, &inp) in output.iter_mut().zip(input.iter()) {
                *out += inp * self.gain;
            }
        }
    }

    fn set_param(&mut self, name: &str, value: f32) {
        if name == "gain" || name == "volume" {
            self.gain = value;
        }
    }

    fn reset(&mut self) {}

    fn debug_name(&self) -> &'static str {
        "BusMixer"
    }

    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        Some(Box::new(BusMixer { gain: self.gain }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_node_id() {
        let id1 = NodeId::new();
        let id2 = NodeId::new();
        assert_ne!(id1, id2);
    }

    #[test]
    fn a_node_that_missed_a_block_is_reset_when_the_block_count_wraps() {
        let mut graph = SignalGraph::new(44100.0, 4, 1);
        let source = graph.add_node(Box::new(Constant::new(1.0)));
        let delay = graph.add_node(Box::new(crate::stdlib::Delay::new(0.0001, 0.0, 1.0)));
        let sink = graph.add_node(Box::new(PassThrough));
        graph.connect(source, delay);
        graph.connect(delay, sink);
        graph.pin(sink);
        graph.set_output(sink);
        graph.blocks_processed = u64::MAX;
        let mut pool = BufferPool::new(4, 0);
        let mut run = |graph: &mut SignalGraph| {
            let mut ctx = ProcessContext {
                sample_rate: 44100.0,
                block_size: 4,
                channels: 1,
                buffers: &mut pool,
                time_samples: 0,
                tempo: 120.0,
                time_sig: (4, 4),
                tempo_map: &[],
                mod_sources: None,
            };
            graph.process(&mut ctx);
        };
        run(&mut graph);
        graph.disconnect(delay, sink);
        run(&mut graph);
        graph.connect(delay, sink);
        assert!(
            graph.get_node_output(delay).unwrap().iter().all(|v| *v == 0.0),
            "the delay missed a block while the count wrapped to 0, so it must start clean"
        );
    }

    #[test]
    fn test_signal_graph_add_node() {
        let mut graph = SignalGraph::new(44100.0, 256, 1);
        let id = graph.add_node(Box::new(Constant::new(1.0)));
        assert!(graph.get_node(id).is_some());
    }

    #[test]
    fn test_signal_graph_connect() {
        let mut graph = SignalGraph::new(44100.0, 256, 1);
        let a = graph.add_node(Box::new(Constant::new(1.0)));
        let b = graph.add_node(Box::new(PassThrough));

        graph.connect(a, b);

        let node_b = graph.get_node(b).unwrap();
        assert!(node_b.inputs.contains(&a));
    }

    #[test]
    fn test_signal_graph_rejects_self_loop_connection() {
        let mut graph = SignalGraph::new(44100.0, 256, 1);
        let a = graph.add_node(Box::new(PassThrough));

        graph.connect(a, a);

        let node_a = graph.get_node(a).unwrap();
        assert!(node_a.inputs.is_empty(), "self-loop should be ignored");
    }

    #[test]
    fn test_signal_graph_rejects_connection_that_creates_cycle() {
        let mut graph = SignalGraph::new(44100.0, 256, 1);
        let a = graph.add_node(Box::new(Constant::new(1.0)));
        let b = graph.add_node(Box::new(PassThrough));
        let c = graph.add_node(Box::new(PassThrough));

        graph.connect(a, b);
        graph.connect(b, c);
        graph.connect(c, a); // would create cycle, should be ignored

        let node_a = graph.get_node(a).unwrap();
        assert!(
            !node_a.inputs.contains(&c),
            "cycle-closing edge should be rejected"
        );
    }

    #[test]
    fn test_extract_chain_follows_audio_not_modulation() {
        // Simulate lpf_mod: LFO connected first (modulation), Saw connected last (audio)
        let mut graph = SignalGraph::new(44100.0, 256, 1);
        let lfo = graph.add_node(Box::new(Constant::new(0.5))); // stand-in for LFO
        let saw = graph.add_node(Box::new(Constant::new(1.0))); // stand-in for Saw
        let filter = graph.add_node(Box::new(PassThrough));      // stand-in for Lpf

        // lpf_mod connects LFO first, then Arrow connects Saw
        graph.connect(lfo, filter);
        graph.connect(saw, filter);

        let chain = graph.extract_chain(filter);
        // Should follow audio path: [Saw, Filter], not [LFO, Filter]
        assert_eq!(chain.len(), 2);
        assert_eq!(chain[0], saw, "chain should start with audio source (saw), not modulation (lfo)");
        assert_eq!(chain[1], filter);
    }

    /// A source that counts how often it is copied and run. Its output is
    /// a ramp that moves on every run, so a run too many changes the sound.
    struct CountingRamp {
        copies: std::sync::Arc<std::sync::atomic::AtomicUsize>,
        runs: std::sync::Arc<std::sync::atomic::AtomicUsize>,
        value: f32,
    }

    impl Processor for CountingRamp {
        fn process(&mut self, _ctx: &ProcessContext, _inputs: &[&[f32]], output: &mut [f32]) {
            self.runs.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            for sample in output.iter_mut() {
                self.value = (self.value + 0.01) % 1.0;
                *sample = self.value;
            }
        }
        fn takes_input(&self) -> bool {
            false
        }
        fn set_param(&mut self, _name: &str, _value: f32) {}
        fn reset(&mut self) {
            self.value = 0.0;
        }
        fn clone_processor(&self) -> Option<Box<dyn Processor>> {
            self.copies.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            Some(Box::new(CountingRamp { copies: self.copies.clone(), runs: self.runs.clone(), value: 0.0 }))
        }
    }

    /// Run `copy` on an impulse and return where its output starts.
    fn first_output(copy: &mut dyn Processor, rate: f64) -> Option<usize> {
        let mut pool = BufferPool::new(2048, 0);
        let ctx = ProcessContext {
            sample_rate: rate,
            block_size: 2048,
            channels: 1,
            buffers: &mut pool,
            time_samples: 0,
            tempo: 120.0,
            time_sig: (4, 4),
            tempo_map: &[],
            mod_sources: None,
        };
        copy.prepare(rate, 2048);
        let mut impulse = vec![0.0f32; 2048];
        impulse[0] = 0.1;
        let mut output = vec![0.0f32; 2048];
        copy.process(&ctx, &[&impulse], &mut output);
        output.iter().position(|x| x.abs() > 1e-10)
    }

    #[test]
    fn a_copied_graph_reports_the_latency_of_its_slowest_path() {
        use crate::stdlib::{Limiter, Lpf};
        for rate in [44100.0, 48000.0] {
            let one = Limiter::latency_samples(rate);
            // A modulated filter, then two limiters in a row.
            let mut graph = SignalGraph::new(rate, 2048, 1);
            let modulation = graph.add_node(Box::new(Constant::new(0.0)));
            let filter = graph.add_node(Box::new(Lpf::new(15000.0, 0.0).with_mod_depth(100.0)));
            let first = graph.add_node(Box::new(Limiter::new(0.0, 0.05)));
            let second = graph.add_node(Box::new(Limiter::new(0.0, 0.05)));
            graph.connect(modulation, filter);
            graph.connect(filter, first);
            graph.connect(first, second);
            let mut copies = graph.clone_stages(&[filter, first, second], None).expect("the chain can be copied");
            assert_eq!(copies.len(), 1, "a chain with a modulated stage is copied as one graph");
            assert_eq!(copies[0].latency(rate), 2 * one, "at {rate} Hz the copy delays by both limiters");
            assert_eq!(first_output(copies[0].as_mut(), rate), Some(2 * one), "at {rate} Hz the output starts where the latency says");

            // Two parallel paths, one through a limiter: the slowest decides.
            let mut graph = SignalGraph::new(rate, 2048, 1);
            let head = graph.add_node(Box::new(PassThrough));
            let slow = graph.add_node(Box::new(Limiter::new(0.0, 0.05)));
            let fast = graph.add_node(Box::new(PassThrough));
            let merge = graph.add_node(Box::new(crate::stdlib::Mixer::new()));
            graph.connect(head, slow);
            graph.connect(head, fast);
            graph.connect(slow, merge);
            graph.connect(fast, merge);
            let copies = graph.clone_stages(&[head, fast, merge], None).expect("the chain can be copied");
            assert_eq!(copies[0].latency(rate), one, "at {rate} Hz the slower of two parallel paths decides");
        }
    }

    #[test]
    fn a_chain_of_splits_and_merges_copies_and_runs_its_source_once() {
        use std::sync::atomic::Ordering::Relaxed;
        let copies = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let runs = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let mut graph = SignalGraph::new(44100.0, 64, 1);
        let source = graph.add_node(Box::new(CountingRamp { copies: copies.clone(), runs: runs.clone(), value: 0.0 }));
        // Eight times: split into two halves and merge them again.
        let mut at = source;
        for _ in 0..8 {
            let a = graph.add_node(Box::new(VelGain::new(0.5, 0.0)));
            let b = graph.add_node(Box::new(VelGain::new(0.5, 0.0)));
            let merge = graph.add_node(Box::new(crate::stdlib::Mixer::new()));
            graph.connect(at, a);
            graph.connect(at, b);
            graph.connect(a, merge);
            graph.connect(b, merge);
            at = merge;
        }
        graph.set_output(at);

        let chain = graph.extract_chain(at);
        let mut copy = SeriesChain::new(graph.clone_chain_processors(&chain).expect("the chain can be copied"));
        assert_eq!(copies.load(Relaxed), 1, "the copy must hold one copy of the source");
        assert_eq!(graph.nodes_cloned_for(&chain).len(), 25, "the copy holds every node once");

        let mut pool = BufferPool::new(64, 0);
        let mut ctx = ProcessContext {
            sample_rate: 44100.0,
            block_size: 64,
            channels: 1,
            buffers: &mut pool,
            time_samples: 0,
            tempo: 120.0,
            time_sig: (4, 4),
            tempo_map: &[],
            mod_sources: None,
        };
        copy.prepare(44100.0, 64);
        let mut copied = vec![0.0f32; 64];
        for block in 0..4 {
            let expected = graph.process(&mut ctx).expect("the graph has an output").to_vec();
            runs.store(0, Relaxed);
            copy.process(&ctx, &[], &mut copied);
            assert_eq!(runs.load(Relaxed), 1, "block {block}: the copy must run its source once");
            let difference = expected.iter().zip(&copied).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
            assert!(difference < 1e-6, "block {block}: the copy must sound like the graph, difference {difference}");
        }
    }

    #[test]
    fn test_clone_chain_embeds_modulation() {
        let mut graph = SignalGraph::new(44100.0, 256, 1);
        let lfo = graph.add_node(Box::new(Constant::new(0.5)));
        let saw = graph.add_node(Box::new(Constant::new(1.0)));
        let filter = graph.add_node(Box::new(PassThrough));

        graph.connect(lfo, filter); // modulation
        graph.connect(saw, filter); // audio

        let chain = graph.extract_chain(filter);
        let processors = graph.clone_chain_processors(&chain).expect("chain should be cloneable");
        assert_eq!(processors.len(), 1, "a chain with a modulated stage is copied as one graph");
        let copy = processors[0].as_any().and_then(|any| any.downcast_ref::<CopiedGraph>()).expect("a copied graph");
        assert_eq!(copy.node_count(), 3, "the copy holds the modulation, the audio and the filter");
    }

    #[test]
    fn test_topology_is_deterministic_for_independent_subgraphs() {
        let mut graph = SignalGraph::new(44100.0, 256, 1);

        // Two independent chains: a -> b and c -> d.
        let a = graph.add_node(Box::new(Constant::new(1.0)));
        let b = graph.add_node(Box::new(PassThrough));
        let c = graph.add_node(Box::new(Constant::new(2.0)));
        let d = graph.add_node(Box::new(PassThrough));

        graph.connect(a, b);
        graph.connect(c, d);

        // With deterministic sorting, node order should be stable.
        assert_eq!(graph.topology(), &[a, b, c, d]);
    }

    #[test]
    fn test_topology_remains_stable_across_rebuilds() {
        let mut graph = SignalGraph::new(44100.0, 256, 1);
        let a = graph.add_node(Box::new(Constant::new(1.0)));
        let b = graph.add_node(Box::new(PassThrough));
        let c = graph.add_node(Box::new(Constant::new(2.0)));
        let d = graph.add_node(Box::new(PassThrough));
        graph.connect(a, b);
        graph.connect(c, d);

        let expected = graph.topology().to_vec();

        // Trigger multiple topology rebuilds.
        for _ in 0..8 {
            graph.disconnect(a, b);
            graph.connect(a, b);
            graph.disconnect(c, d);
            graph.connect(c, d);
            assert_eq!(graph.topology(), expected.as_slice());
        }
    }

    #[test]
    fn test_disconnect_refreshes_cycle_checks() {
        let mut graph = SignalGraph::new(44100.0, 256, 1);
        let a = graph.add_node(Box::new(Constant::new(1.0)));
        let b = graph.add_node(Box::new(PassThrough));
        let c = graph.add_node(Box::new(PassThrough));

        graph.connect(a, b);
        graph.connect(b, c);
        graph.disconnect(b, c);
        graph.connect(c, a); // Should be allowed: no remaining path a -> c.

        let node_a = graph.get_node(a).unwrap();
        assert!(
            node_a.inputs.contains(&c),
            "disconnect should refresh adjacency so valid edge is accepted"
        );
    }

    #[test]
    fn test_send_to_bus_deduplicates_inputs() {
        let mut graph = SignalGraph::new(44100.0, 256, 1);
        let src = graph.add_node(Box::new(Constant::new(1.0)));
        let _ = graph.create_bus("mix");

        assert!(graph.send_to_bus(src, "mix"));
        assert!(graph.send_to_bus(src, "mix"));

        let bus = graph.get_bus("mix").expect("bus should exist");
        assert_eq!(bus.inputs.len(), 1, "bus input list should not duplicate sources");
    }

    #[test]
    fn test_set_bus_effects_replaces_old_chain_connection() {
        let mut graph = SignalGraph::new(44100.0, 256, 1);
        let _ = graph.create_bus("fx");
        let fx_a = graph.add_node(Box::new(PassThrough));
        let fx_b = graph.add_node(Box::new(PassThrough));

        assert!(graph.set_bus_effects("fx", fx_a));
        assert!(graph.set_bus_effects("fx", fx_b));

        let bus = graph.get_bus("fx").expect("bus should exist");
        assert_eq!(bus.effect_chain, Some(fx_b), "latest effect chain should be active");

        let conns = graph.connections();
        assert!(
            !conns.contains(&(bus.summing_node, fx_a)),
            "old summing->effect link should be removed"
        );
        assert!(
            conns.contains(&(bus.summing_node, fx_b)),
            "new summing->effect link should exist"
        );
    }

    #[test]
    fn test_set_bus_output_node_retargets_without_rewiring_chain() {
        let mut graph = SignalGraph::new(44100.0, 256, 1);
        let _ = graph.create_bus("fx");
        let fx_chain = graph.add_node(Box::new(PassThrough));
        let post_fx = graph.add_node(Box::new(PassThrough));

        assert!(graph.set_bus_effects("fx", fx_chain));
        assert!(graph.set_bus_output_node("fx", post_fx));

        let bus = graph.get_bus("fx").expect("bus should exist");
        assert_eq!(bus.effect_chain, Some(post_fx), "bus output should be retargeted");
        assert_eq!(
            bus.effect_chain_r, None,
            "a left-only retarget must preserve the legacy right-channel path"
        );

        let conns = graph.connections();
        assert!(
            conns.contains(&(bus.summing_node, fx_chain)),
            "retargeting output should not remove existing summing->chain link"
        );
        assert!(
            !conns.contains(&(bus.summing_node, post_fx)),
            "retargeting output should not add a new direct summing->post link"
        );
    }

    #[test]
    fn test_create_bus_reuses_existing_named_bus() {
        let mut graph = SignalGraph::new(44100.0, 256, 1);
        let id_a = graph.create_bus("dup");
        let count_after_first = graph.node_count();
        let id_b = graph.create_bus("dup");
        let count_after_second = graph.node_count();

        assert_eq!(id_a, id_b, "same bus name should return same summing node");
        assert_eq!(
            count_after_first, count_after_second,
            "re-creating existing bus should not allocate a new node"
        );
    }

    #[test]
    fn bus_can_feed_another_bus_exclusively_or_as_a_send() {
        let mut graph = SignalGraph::new(48_000.0, 64, 2);
        let _ = graph.create_bus("lane");
        let _ = graph.create_bus("master_lane");
        assert!(graph.route_bus_to_bus("lane", "master_lane", true));
        assert!(graph.bus_is_exclusive_input("lane"));
        let destination = graph.get_bus("master_lane").unwrap();
        assert_eq!(destination.inputs.len(), 1);

        let _ = graph.create_bus("send_source");
        let _ = graph.create_bus("reverb");
        assert!(graph.route_bus_to_bus("send_source", "reverb", false));
        assert!(!graph.bus_is_exclusive_input("send_source"));
        assert!(!graph.route_bus_to_bus("reverb", "reverb", true));

        let replacement_l = graph.add_node(Box::new(GainNode::new(0.5)));
        let replacement_r = graph.add_node(Box::new(GainNode::new(0.5)));
        let old_l = graph.get_bus_output("lane").unwrap();
        assert!(graph.set_bus_output_nodes("lane", replacement_l, replacement_r));
        let master = graph.get_bus("master_lane").unwrap();
        assert!(!graph.get_node(master.summing_node).unwrap().inputs.contains(&old_l));
        assert!(graph.get_node(master.summing_node).unwrap().inputs.contains(&replacement_l));
    }

    #[test]
    fn cyclic_bus_route_is_rejected_without_mutating_the_audible_graph() {
        let mut graph = SignalGraph::new(48_000.0, 64, 2);
        let _ = graph.create_bus("a");
        let _ = graph.create_bus("b");
        assert!(graph.route_bus_to_bus("a", "b", true));

        let nodes_before = graph.node_count();
        let connections_before = graph.connections();
        let a_downstreams = graph.get_bus("a").unwrap().downstream_busses.clone();
        let a_inputs = graph.get_bus("a").unwrap().inputs.clone();
        let b_inputs = graph.get_bus("b").unwrap().inputs.clone();

        assert!(!graph.route_bus_to_bus_with_gain("b", "a", true, 0.5));
        assert_eq!(graph.node_count(), nodes_before, "a rejected gain route must not allocate nodes");
        assert_eq!(graph.connections(), connections_before, "a rejected route must preserve wiring");
        assert_eq!(graph.get_bus("a").unwrap().downstream_busses, a_downstreams);
        assert_eq!(graph.get_bus("a").unwrap().inputs, a_inputs);
        assert_eq!(graph.get_bus("b").unwrap().inputs, b_inputs);
        assert!(graph.bus_is_exclusive_input("a"));
        assert!(!graph.bus_is_exclusive_input("b"), "a rejected route must not suppress the source dry mix");
    }
}

//! Signal graph for audio processing.
//!
//! Manages nodes and their connections, handles topological sorting
//! and hot-swapping for live coding.

use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap, HashSet};

use smallvec::SmallVec;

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
    /// Number of channels per frame in the audio buffers. Always >= 1.
    /// Today the engine sets this to 1 (mono); α.3's later commits flip it
    /// to 2 (interleaved stereo) once every stdlib processor honours it.
    pub channels: usize,
    pub buffers: &'a mut BufferPool,
    pub time_samples: u64,
    pub tempo: f64,
    pub time_sig: (u8, u8),
    /// Modulation source buffers, keyed by name (e.g., "lfo", "env").
    /// Each buffer contains per-sample modulation values in range [-1, 1].
    pub mod_sources: Option<&'a std::collections::HashMap<String, Vec<f32>>>,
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

    /// Set a parameter by name.
    fn set_param(&mut self, name: &str, value: f32);

    /// Reset state (e.g., after voice steal).
    fn reset(&mut self);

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
    /// The synth voice pool reads this to decide whether a single-processor
    /// chain head (e.g. a spread `SuperSaw`) should be rendered in stereo into
    /// the voice's L/R pair instead of collapsed to mono then pan-placed. Only
    /// sources whose width is intrinsic (detuned-voice oscillator stacks) return
    /// `true`; every mono generator keeps the default. See sprint 592.
    fn is_stereo_source(&self) -> bool {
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

    /// Release a note on this processor. Default: ignore.
    fn note_off(&mut self, _pitch: u8) {}

    /// Apply a pitch bend, expressed as a signed semitone offset, to active
    /// voices and retain it for notes triggered afterwards. Default: ignore.
    fn pitch_bend(&mut self, _semitones: f32) {}

    /// Release every currently held voice while preserving its normal release
    /// envelope. Default: ignore.
    fn stop_all(&mut self) {}

    /// The processor's stereo (L, R) output from the most recent `process`
    /// block, if it maintains a genuine stereo image internally. Default: `None`
    /// (mono processors expose their single output through the graph node buffer
    /// as usual). Only the voice pool overrides this so the engine's stereo
    /// per-track sum can read per-voice pan / native-stereo width that the mono
    /// graph-node buffer folds away. See sprint 592.
    fn stereo_out(&self) -> Option<(&[f32], &[f32])> {
        None
    }

    /// Number of currently active voices (including release tails). Used by the
    /// engine to skip per-track work on silent tracks. Default: 0 (treat as
    /// inactive — non-voice processors don't gate the per-track loop).
    fn active_count(&self) -> usize {
        0
    }

    /// Drive this processor's block *outside* the graph's topological pass and
    /// hand back its genuine stereo (L, R). Default: `None`.
    ///
    /// Only `VoicePoolNode` overrides it (sprint 593): the engine calls this
    /// pre-graph for a pure voice-pool track routed to a bus, then dual-injects
    /// the pool's L/R (mid/side-panned) into the bus's separate L/R summing
    /// nodes so per-voice pan and native-stereo (super-saw) width survive the
    /// mono-per-node graph and the in-graph duck scales both sides coherently.
    /// Pair with `set_external_render(true)` so the in-graph `process` becomes a
    /// no-op and the pool is not advanced twice per block.
    fn render_external_stereo(&mut self, _ctx: &ProcessContext) -> Option<(&[f32], &[f32])> {
        None
    }

    /// Toggle external-render mode (see `render_external_stereo`). When on, the
    /// processor's in-graph `process` must not advance its state. Default: no-op.
    fn set_external_render(&mut self, _on: bool) {}
}

/// Drive a per-frame mono processor function over a (mono-in-stereo or true
/// mono) interleaved buffer. The caller provides a `step` closure that takes
/// one mono dry sample and returns one mono wet sample. The helper writes
/// that wet sample to every channel of the same frame.
///
/// Use this in `Processor::process` impls to gain pair-of-channels stereo
/// support for free, without each effect having to know about `ctx.channels`.
/// When the effect needs true per-channel state (real stereo processing), it
/// should not use this helper and instead iterate frames itself with per-channel
/// state.
///
/// Contract:
/// - `output.len()` must be a multiple of `ctx.channels.max(1)`.
/// - Inputs are downmixed to mono (averaged across channels) before `step`.
/// - The same wet sample is written to every channel of each frame, producing
///   mono-in-stereo output (L == R).
pub fn process_per_frame<F>(
    ctx: &ProcessContext,
    inputs: &[&[f32]],
    output: &mut [f32],
    mut step: F,
) where
    F: FnMut(f32) -> f32,
{
    let channels = ctx.channels.max(1);
    let frames = output.len() / channels;
    let input = inputs.first().copied().unwrap_or(&[]);
    let inv_ch = 1.0 / channels as f32;
    for frame_idx in 0..frames {
        let base = frame_idx * channels;
        let dry = if input.is_empty() {
            0.0
        } else if channels == 1 {
            input.get(base).copied().unwrap_or(0.0)
        } else {
            let mut sum = 0.0;
            for ch in 0..channels {
                sum += input.get(base + ch).copied().unwrap_or(0.0);
            }
            sum * inv_ch
        };
        let wet = step(dry);
        for ch in 0..channels {
            output[base + ch] = wet;
        }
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
}

impl SignalNode {
    /// Allocate a node with an output buffer sized for `channels * block_size`
    /// interleaved samples — the pair-of-channels stereo contract documented on
    /// `ProcessContext`. Callers passing `channels = 1` get the historical mono
    /// behaviour; the production engine threads its `AudioConfig.channels`
    /// through `SignalGraph::new` so every node in the graph agrees on width.
    pub fn new(processor: Box<dyn Processor>, block_size: usize, channels: usize) -> Self {
        let rate = processor.rate();
        let channels = channels.max(1);
        Self {
            id: NodeId::new(),
            processor,
            inputs: Vec::new(),
            rate,
            output: vec![0.0; channels * block_size],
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
    /// Tail (output end) of the L FX chain applied to the bus output.
    /// `get_bus_output` returns this, or `summing_node` when None.
    pub effect_chain: Option<NodeId>,
    /// Head (input end) of the L FX chain — the node that `summing_node` feeds
    /// into. Stored separately so `set_bus_effects` can disconnect the correct
    /// node on replacement without re-running `extract_chain` after the
    /// summing→head edge has already been added (which would confuse the walk).
    pub effect_chain_head: Option<NodeId>,
    /// Tail/head of the independently cloned right-channel effect chain.
    pub effect_chain_r: Option<NodeId>,
    pub effect_chain_head_r: Option<NodeId>,
    /// Destination bus summing pairs fed by this bus's current post-FX output.
    downstream_busses: Vec<(NodeId, NodeId)>,
}

/// A simple gain-multiplier node. Inserted between a track's output node and
/// the bus summing node so that the track's volume (and, implicitly, pan) is
/// applied before the bus effects chain sees the signal.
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

    fn reset(&mut self) {
        self.gain = 1.0;
    }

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
        "VelGain"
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
    /// Pending node replacements for hot-swap.
    pending_replacements: Vec<(NodeId, Box<dyn Processor>)>,
    /// Named mixing busses, in name order so every render sums them in the
    /// same order and two renders of one program are bit-identical.
    busses: std::collections::BTreeMap<String, BusNode>,
    /// Master mix levels per bus/track.
    master_levels: HashMap<String, f64>,
    /// Buses consumed as direct inputs of another bus are not also mixed dry.
    exclusive_bus_inputs: HashSet<String>,
}

impl SignalGraph {
    /// Construct a graph with a fixed channel count. Every node allocated via
    /// `add_node` will have an output buffer sized `channels * block_size` —
    /// see `SignalNode::new`. `channels` is clamped to a minimum of 1.
    pub fn new(sample_rate: f64, block_size: usize, channels: usize) -> Self {
        Self {
            nodes: HashMap::new(),
            topology: Vec::new(),
            outgoing: HashMap::new(),
            output_node: None,
            _sample_rate: sample_rate,
            block_size,
            channels: channels.max(1),
            pending_replacements: Vec::new(),
            busses: std::collections::BTreeMap::new(),
            master_levels: HashMap::new(),
            exclusive_bus_inputs: HashSet::new(),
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
    pub fn add_node(&mut self, processor: Box<dyn Processor>) -> NodeId {
        let node = SignalNode::new(processor, self.block_size, self.channels);
        let id = node.id;
        self.nodes.insert(id, node);
        self.rebuild_topology();
        id
    }

    /// Remove a node from the graph.
    pub fn remove_node(&mut self, id: NodeId) {
        self.nodes.remove(&id);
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
    }

    /// Queue a node replacement for hot-swap.
    pub fn queue_replacement(&mut self, id: NodeId, processor: Box<dyn Processor>) {
        self.pending_replacements.push((id, processor));
    }

    /// Process the graph and return the output node's buffer.
    pub fn process(&mut self, ctx: &mut ProcessContext) -> Option<&[f32]> {
        // Apply pending replacements at block boundary
        for (id, processor) in self.pending_replacements.drain(..) {
            if let Some(node) = self.nodes.get_mut(&id) {
                node.processor = processor;
            }
        }

        // Use stack-first temporary buffers to avoid frequent small heap allocations
        // in per-block processing.
        let mut input_ptrs: SmallVec<[(*const f32, usize); 16]> = SmallVec::new();
        let mut inputs: SmallVec<[&[f32]; 16]> = SmallVec::new();

        // Process nodes in topological order
        for idx in 0..self.topology.len() {
            let id = self.topology[idx];
            input_ptrs.clear();
            inputs.clear();

            // Collect input buffer pointers before mutating.
            if let Some(node) = self.nodes.get(&id) {
                for &input_id in &node.inputs {
                    if let Some(input_node) = self.nodes.get(&input_id) {
                        input_ptrs.push((input_node.output.as_ptr(), input_node.output.len()));
                    }
                }
            }

            // Process the node
            if let Some(node) = self.nodes.get_mut(&id) {
                // Reconstruct slices from pointers (safe because nodes HashMap is stable).
                for &(ptr, len) in &input_ptrs {
                    inputs.push(unsafe { std::slice::from_raw_parts(ptr, len) });
                }

                node.processor.process(ctx, &inputs, &mut node.output);
            }
        }

        // Return output node's buffer
        self.output_node.and_then(|id|
            self.nodes.get(&id).map(|n| n.output.as_slice()))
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
    }

    /// Get a reference to a node.
    pub fn get_node(&self, id: NodeId) -> Option<&SignalNode> {
        self.nodes.get(&id)
    }

    /// Get a mutable reference to a node.
    pub fn get_node_mut(&mut self, id: NodeId) -> Option<&mut SignalNode> {
        self.nodes.get_mut(&id)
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

    /// Clone processors from a chain of node IDs.
    /// Returns None if any processor in the chain doesn't support cloning.
    ///
    /// When a node has multiple inputs, the last input is the audio chain
    /// (from Arrow operator) and earlier inputs are modulation side-chains
    /// (from lpf_mod, etc.). Modulation sources are cloned and embedded
    /// into the processor via `set_mod_source()` so they survive outside
    /// the signal graph (e.g., in a polyphonic voice pool).
    #[must_use = "None means a processor in the chain cannot be cloned; ignoring it produces a silent voice pool"]
    pub fn clone_chain_processors(&self, chain: &[NodeId]) -> Option<Vec<Box<dyn Processor>>> {
        let mut processors = Vec::with_capacity(chain.len());
        for &id in chain {
            if let Some(node) = self.nodes.get(&id) {
                let mut cloned = node.processor.clone_processor()?;

                // Embed modulation side-chain inputs.
                // The last input is audio (followed by extract_chain);
                // earlier inputs are modulation sources.
                if node.inputs.len() > 1 {
                    for &mod_input_id in &node.inputs[..node.inputs.len() - 1] {
                        if let Some(mod_node) = self.nodes.get(&mod_input_id) {
                            if let Some(mod_proc) = mod_node.processor.clone_processor() {
                                cloned.set_mod_source(mod_proc);
                            }
                        }
                    }
                }

                processors.push(cloned);
            } else {
                return None;
            }
        }
        Some(processors)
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
        true
    }

    /// Install a separately owned right-channel chain for a stereo bus.
    pub fn set_bus_effects_right(
        &mut self,
        bus_name: &str,
        processors: Vec<Box<dyn Processor>>,
    ) -> bool {
        let Some(sum_r) = self.busses.get(bus_name).map(|bus| bus.summing_node_r) else {
            return false;
        };
        let mut previous = sum_r;
        let mut head = None;
        for processor in processors {
            let node = self.add_node(processor);
            head.get_or_insert(node);
            self.connect(previous, node);
            previous = node;
        }
        if let Some(bus) = self.busses.get_mut(bus_name) {
            bus.effect_chain_head_r = head;
            bus.effect_chain_r = head.map(|_| previous);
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
    /// Pass `gain_output = Some(shared_env)` to wire this ducker's per-frame
    /// gain values into a [`SharedDuckerEnvelope`] so a [`DuckerSlave`] on the
    /// R channel can apply matching gain without a second envelope follower.
    #[must_use = "the NodeId is needed to set this as the graph output or connect downstream"]
    pub fn create_ducker(
        &mut self,
        trigger: NodeId,
        target: NodeId,
        amount_db: f64,
        attack: f64,
        release: f64,
        gain_output: Option<crate::audio::ducker::SharedDuckerEnvelope>,
    ) -> NodeId {
        // Create a ducker processor using builder pattern
        let mut d = crate::audio::ducker::Ducker::new(amount_db)
            .with_attack(attack)
            .with_release(release);
        if let Some(shared) = gain_output {
            d = d.with_gain_output(shared);
        }
        let ducker_node = self.add_node(Box::new(d));

        // Connect trigger and target to ducker
        // The ducker takes two inputs: [trigger, target]
        self.connect(trigger, ducker_node);
        self.connect(target, ducker_node);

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

    #[test]
    fn test_clone_chain_embeds_modulation() {
        let mut graph = SignalGraph::new(44100.0, 256, 1);
        let lfo = graph.add_node(Box::new(Constant::new(0.5)));
        let saw = graph.add_node(Box::new(Constant::new(1.0)));
        let filter = graph.add_node(Box::new(PassThrough));

        graph.connect(lfo, filter); // modulation
        graph.connect(saw, filter); // audio

        let chain = graph.extract_chain(filter);
        let processors = graph.clone_chain_processors(&chain);
        assert!(processors.is_some(), "chain should be cloneable");
        assert_eq!(processors.unwrap().len(), 2);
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

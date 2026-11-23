//! Modulation system for Lovelace.
//!
//! Provides LFO, envelope, and modulated parameter wrappers for
//! real-time parameter modulation (wobble bass, etc.).

use std::collections::HashMap;
use std::f64::consts::PI;

use super::graph::{state_source, Processor, ProcessContext, ProcessingRate};
use super::BufferPool;

/// Frames between updates of a modulated parameter. A parameter that moves
/// once per 256-sample block steps audibly on a fast sweep. At 16 frames
/// (0.36 ms at 44.1 kHz) the steps are far above what a sweep resolves.
pub const MOD_STEP: usize = 16;

/// Most inputs [`process_in_steps`] passes on to the processor it drives.
const MAX_STEP_INPUTS: usize = 8;

/// Run `inner` over the block in chunks of [`MOD_STEP`] frames. Before each
/// chunk, `before(inner, first_frame)` sets the parameters the chunk uses.
/// Every chunk gets its own context, with `pool` as its buffer pool, so
/// nothing allocates.
pub(crate) fn process_in_steps(
    inner: &mut dyn Processor,
    pool: &mut BufferPool,
    ctx: &ProcessContext,
    inputs: &[&[f32]],
    output: &mut [f32],
    mut before: impl FnMut(&mut dyn Processor, usize),
) {
    let channels = ctx.channels.max(1);
    let frames = output.len() / channels;
    let count = inputs.len().min(MAX_STEP_INPUTS);
    let mut start = 0;
    while start < frames {
        let n = MOD_STEP.min(frames - start);
        before(inner, start);
        let (lo, hi) = (start * channels, (start + n) * channels);
        let mut chunk_inputs: [&[f32]; MAX_STEP_INPUTS] = [&[]; MAX_STEP_INPUTS];
        for (slot, input) in chunk_inputs.iter_mut().zip(&inputs[..count]) {
            *slot = &input[lo.min(input.len())..hi.min(input.len())];
        }
        let sub = ProcessContext {
            sample_rate: ctx.sample_rate,
            block_size: n,
            channels,
            buffers: pool,
            time_samples: ctx.time_samples + start as u64,
            tempo: ctx.tempo,
            time_sig: ctx.time_sig,
            tempo_map: ctx.tempo_map,
            mod_sources: ctx.mod_sources,
        };
        inner.process(&sub, &chunk_inputs[..count], &mut output[lo..hi]);
        start += n;
    }
}

/// Effect automation evaluated against transport time, including after a seek
/// or a live graph swap. Envelopes are owned so cloning a track/master FX chain
/// cannot lose their graph connections. Multiple parameters can run together.
pub struct TimelineParamProcessor {
    inner: Box<dyn Processor>,
    envelopes: Vec<(String, Box<dyn Processor>, f64)>,
}

impl TimelineParamProcessor {
    pub fn new(inner: Box<dyn Processor>) -> Self {
        Self { inner, envelopes: Vec::new() }
    }

    pub fn with_envelope(mut self, name: &str, envelope: Box<dyn Processor>, scale: f64) -> Self {
        self.envelopes.push((name.to_owned(), envelope, scale));
        self
    }

    /// Keep ordinary scalar effects as their original processor type.
    pub fn into_processor(self) -> Box<dyn Processor> {
        if self.envelopes.is_empty() { self.inner } else { Box::new(self) }
    }
}

/// The value of a `line { … }` or `curve(…) { … }` envelope at `seconds`
/// into the song, or `None` for any other processor.
pub(crate) fn curve_value(envelope: &dyn Processor, seconds: f64) -> Option<f64> {
    envelope.as_any().and_then(|any| {
        if let Some(line) = any.downcast_ref::<crate::stdlib::env::LineEnvelope>() {
            Some(line.value_at(seconds))
        } else {
            any.downcast_ref::<crate::stdlib::env::CurveEnvelope>().map(|curve| curve.value_at(seconds))
        }
    })
}

impl Processor for TimelineParamProcessor {
    fn process(&mut self, ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
        let time = ctx.time_samples as f64 / ctx.sample_rate;
        for (name, envelope, scale) in &self.envelopes {
            if let Some(value) = curve_value(envelope.as_ref(), time) {
                self.inner.set_param(name, (value * scale) as f32);
            }
        }
        self.inner.process(ctx, inputs, output);
    }

    super::graph::downcastable!();

    /// The inner processor takes over the state of `other`'s inner one, or of
    /// `other` itself when it has no curves around it.
    fn copy_state_from(&mut self, other: &dyn Processor) -> bool {
        let other = state_source::<Self>(other).map_or(other, |o| o.inner.as_ref());
        self.inner.copy_state_from(other)
    }

    fn take_state_from(&mut self, other: &mut dyn Processor, frames: usize) -> bool {
        match other.as_any_mut().and_then(|o| o.downcast_mut::<Self>()) {
            Some(o) => self.inner.take_state_from(o.inner.as_mut(), frames),
            None => self.inner.take_state_from(other, frames),
        }
    }

    fn wrapped(&self) -> Option<&dyn Processor> { Some(self.inner.as_ref()) }
    fn wrapped_mut(&mut self) -> Option<&mut dyn Processor> { Some(self.inner.as_mut()) }
    fn prepare(&mut self, sample_rate: f64, max_frames: usize) { self.inner.prepare(sample_rate, max_frames); }
    fn holds_sound(&self) -> bool { self.inner.holds_sound() }
    fn takes_input(&self) -> bool { self.inner.takes_input() }
    fn set_param(&mut self, name: &str, value: f32) { self.inner.set_param(name, value); }
    fn glide_param(&mut self, name: &str, value: f32) { self.inner.glide_param(name, value); }
    fn latency(&self, sample_rate: f64) -> usize { self.inner.latency(sample_rate) }
    fn reset(&mut self) { self.inner.reset(); }
    fn rate(&self) -> ProcessingRate { self.inner.rate() }
    fn debug_name(&self) -> &'static str { self.inner.debug_name() }
    fn follows_envelope(&self) -> bool { self.inner.follows_envelope() }
    fn gain_reduction_meters(&self) -> Vec<super::meter::GainReductionMeter> { self.inner.gain_reduction_meters() }
    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        let mut cloned = Self::new(self.inner.clone_processor()?);
        for (name, envelope, scale) in &self.envelopes {
            cloned = cloned.with_envelope(name, envelope.clone_processor()?, *scale);
        }
        Some(Box::new(cloned))
    }
}

/// Modulation parameter specification.
/// Describes how a parameter should be modulated.
#[derive(Debug, Clone)]
pub struct ModParam {
    /// Base value when no modulation is applied.
    pub base: f64,
    /// Name of the modulation source (e.g., "lfo").
    pub source: String,
    /// Modulation depth (how much the source affects the value).
    pub depth: f64,
}

/// A processor wrapper that applies modulation to an inner processor's parameters.
pub struct ModulatedProcessor {
    inner: Box<dyn Processor>,
    /// Map of parameter name -> modulation spec.
    param_mods: HashMap<String, ModParam>,
    /// Engine time of the first frame of the modulation buffers in
    /// `ctx.mod_sources`. A synth voice can call this processor several times
    /// per engine block, each time on a later part of the block.
    buffer_start: u64,
    pool: BufferPool,
}

impl ModulatedProcessor {
    pub fn new(inner: Box<dyn Processor>) -> Self {
        Self {
            inner,
            param_mods: HashMap::new(),
            buffer_start: u64::MAX,
            pool: BufferPool::new(0, 0),
        }
    }

    /// Add a modulated parameter.
    pub fn with_mod(mut self, param_name: &str, base: f64, source: &str, depth: f64) -> Self {
        self.param_mods.insert(
            param_name.to_string(),
            ModParam {
                base,
                source: source.to_string(),
                depth,
            },
        );
        self
    }

    /// Add multiple modulated parameters.
    pub fn with_mods(mut self, mods: impl IntoIterator<Item = (String, ModParam)>) -> Self {
        self.param_mods.extend(mods);
        self
    }
}

impl Processor for ModulatedProcessor {
    super::graph::downcastable!();

    /// The inner processor takes over the state of `other`'s inner one, or of
    /// `other` itself when it is not modulated.
    fn copy_state_from(&mut self, other: &dyn Processor) -> bool {
        let other = state_source::<Self>(other).map_or(other, |o| o.inner.as_ref());
        self.inner.copy_state_from(other)
    }

    fn take_state_from(&mut self, other: &mut dyn Processor, frames: usize) -> bool {
        match other.as_any_mut().and_then(|o| o.downcast_mut::<Self>()) {
            Some(o) => self.inner.take_state_from(o.inner.as_mut(), frames),
            None => self.inner.take_state_from(other, frames),
        }
    }

    fn process(&mut self, ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
        let Some(mod_sources) = ctx.mod_sources else {
            self.inner.process(ctx, inputs, output);
            return;
        };
        // Modulation buffers hold one value per frame of the engine block.
        // The registry records where that block starts, so a call for a later
        // part of the block, such as a voice that starts inside it, reads the
        // values of its own frames.
        let offset = match ModulationRegistry::block_start(mod_sources) {
            Some(start) => ctx.time_samples.saturating_sub(start) as usize,
            None => {
                let buffer_len = self
                    .param_mods
                    .values()
                    .find_map(|m| mod_sources.get(&m.source))
                    .map_or(0, |b| b.len()) as u64;
                let within = ctx.time_samples >= self.buffer_start
                    && ctx.time_samples < self.buffer_start.saturating_add(buffer_len);
                if !within {
                    self.buffer_start = ctx.time_samples;
                }
                (ctx.time_samples - self.buffer_start) as usize
            }
        };

        // The parameters move every MOD_STEP frames, each chunk reading the
        // modulation at its first frame.
        let param_mods = &self.param_mods;
        process_in_steps(self.inner.as_mut(), &mut self.pool, ctx, inputs, output, |inner, frame| {
            for (param_name, mod_param) in param_mods {
                if let Some(mod_buffer) = mod_sources.get(&mod_param.source) {
                    let mod_value = mod_buffer.get(offset + frame).copied().unwrap_or(0.0) as f64;
                    let value = mod_param.base + mod_value * mod_param.depth;
                    inner.set_param(param_name, value as f32);
                }
            }
        });
    }

    fn prepare(&mut self, sample_rate: f64, max_frames: usize) {
        self.inner.prepare(sample_rate, max_frames);
    }

    fn holds_sound(&self) -> bool {
        self.inner.holds_sound()
    }

    fn takes_input(&self) -> bool {
        self.inner.takes_input()
    }

    fn set_param(&mut self, name: &str, value: f32) {
        // Update base value if this is a modulated param
        if let Some(mod_param) = self.param_mods.get_mut(name) {
            mod_param.base = value as f64;
        } else {
            self.inner.set_param(name, value);
        }
    }

    fn glide_param(&mut self, name: &str, value: f32) {
        if self.param_mods.contains_key(name) {
            self.set_param(name, value);
        } else {
            self.inner.glide_param(name, value);
        }
    }

    fn reset(&mut self) {
        self.inner.reset();
    }

    fn latency(&self, sample_rate: f64) -> usize {
        self.inner.latency(sample_rate)
    }

    fn rate(&self) -> ProcessingRate {
        self.inner.rate()
    }

    fn debug_name(&self) -> &'static str {
        "ModulatedProcessor"
    }

    fn follows_envelope(&self) -> bool {
        self.inner.follows_envelope()
    }

    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        let inner = self.inner.clone_processor()?;
        let mut cloned = ModulatedProcessor::new(inner);
        cloned.param_mods = self.param_mods.clone();
        Some(Box::new(cloned))
    }
}

/// Wraps any [`Processor`] so that one of its parameters is driven by a
/// graph-connected control signal, updated every [`MOD_STEP`] frames.
///
/// This is the bridge between Lovelace's two modulation systems:
///   • The named-source style (`~modref`, [`ModulatedProcessor`]) reads from
///     `ProcessContext::mod_sources` — pre-registered LFO/env buffers.
///   • The graph-connected style (used by `lpf_mod`, our new `ramp`) feeds a
///     Signal through a graph edge into the target node's inputs.
///
/// `GraphParamModulator` accepts a graph-connected Signal as `inputs[0]`.
/// It runs the inner processor in steps of [`MOD_STEP`] frames and, before
/// each step, writes the signal's value at the step's first frame to it via
/// `inner.set_param(param_name, base + sample * depth)`. The audio is taken
/// from the *other* inputs (typically `inputs[1]`). This means any effect
/// with a `set_param` handler for the target name can be automated by a
/// `ramp` or LFO without per-effect plumbing.
///
/// For audio-rate FM, use processor-native mod paths.
pub struct GraphParamModulator {
    inner: Box<dyn Processor>,
    param_name: String,
    base: f64,
    depth: f64,
    /// Modulation source, embedded when the wrapper is cloned into a voice
    /// pool (via [`Processor::set_mod_source`]). Outside a voice pool the
    /// modulation comes through the graph as `inputs[0]`.
    mod_source: Option<Box<dyn Processor>>,
    /// Scratch buffer for the embedded mod source's output.
    mod_buffer: Vec<f32>,
    pool: BufferPool,
}

impl GraphParamModulator {
    pub fn new(inner: Box<dyn Processor>, param_name: &str, base: f64, depth: f64) -> Self {
        Self {
            inner,
            param_name: param_name.to_string(),
            base,
            depth,
            mod_source: None,
            mod_buffer: Vec::new(),
            pool: BufferPool::new(0, 0),
        }
    }
}

impl Processor for GraphParamModulator {
    super::graph::downcastable!();

    /// The inner processor and the embedded modulation source take over the
    /// state of `other`'s.
    fn copy_state_from(&mut self, other: &dyn Processor) -> bool {
        let Some(other) = state_source::<Self>(other) else { return self.inner.copy_state_from(other) };
        if let (Some(to), Some(from)) = (self.mod_source.as_mut(), other.mod_source.as_ref()) {
            to.copy_state_from(from.as_ref());
        }
        self.inner.copy_state_from(other.inner.as_ref())
    }

    fn process(&mut self, ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
        // Two paths depending on how this wrapper is being run:
        //
        //   • Top-level graph: the audio engine feeds inputs[0] = mod signal,
        //     inputs[1] = audio (Lpf convention).
        //   • Voice pool: the engine flattens the chain into a linear list of
        //     processors and embeds modulation sources via set_mod_source().
        //     Here inputs[0] = audio, no mod input; we run mod_source
        //     ourselves into a scratch buffer.
        let channels = ctx.channels.max(1);
        let embedded = self.mod_source.is_some();
        let (graph_mod, audio_inputs): (Option<&[f32]>, &[&[f32]]) = if let Some(mod_source) = self.mod_source.as_mut() {
            // The source writes interleaved frames, so the buffer holds every
            // channel of the block.
            self.mod_buffer.resize(output.len().max(1), 0.0);
            mod_source.process(ctx, &[], &mut self.mod_buffer[..output.len().max(1)]);
            (None, inputs)
        } else if inputs.len() > 1 {
            (Some(inputs[0]), &inputs[1..])
        } else {
            // No modulation reachable: pass through with the base value.
            self.inner.set_param(&self.param_name, self.base as f32);
            self.inner.process(ctx, inputs, output);
            return;
        };

        // The parameter moves every MOD_STEP frames, each chunk reading the
        // modulation at its first frame.
        let (base, depth) = (self.base, self.depth);
        let name = self.param_name.as_str();
        let mod_buffer = &self.mod_buffer;
        process_in_steps(self.inner.as_mut(), &mut self.pool, ctx, audio_inputs, output, |inner, frame| {
            let index = frame * channels;
            let sample = if embedded {
                mod_buffer.get(index).copied().unwrap_or(0.0)
            } else {
                graph_mod.and_then(|m| m.get(index).or_else(|| m.first())).copied().unwrap_or(0.0)
            };
            inner.set_param(name, (base + sample as f64 * depth) as f32);
        });
    }

    fn prepare(&mut self, sample_rate: f64, max_frames: usize) {
        if self.mod_buffer.capacity() < 2 * max_frames {
            self.mod_buffer.reserve(2 * max_frames - self.mod_buffer.len());
        }
        if let Some(source) = self.mod_source.as_mut() {
            source.prepare(sample_rate, max_frames);
        }
        self.inner.prepare(sample_rate, max_frames);
    }

    fn holds_sound(&self) -> bool {
        self.inner.holds_sound()
    }

    fn takes_input(&self) -> bool {
        self.inner.takes_input()
    }

    fn set_param(&mut self, name: &str, value: f32) {
        if name == self.param_name {
            self.base = value as f64;
        } else {
            self.inner.set_param(name, value);
        }
    }

    fn glide_param(&mut self, name: &str, value: f32) {
        if name == self.param_name {
            self.set_param(name, value);
        } else {
            self.inner.glide_param(name, value);
        }
    }

    fn set_mod_source(&mut self, source: Box<dyn Processor>) {
        // The graph clones the upstream modulation processor and hands it to
        // us so we can keep modulating even after we've been ripped out of
        // the graph and cloned into a voice's linear chain.
        self.mod_source = Some(source);
    }

    fn reset(&mut self) {
        self.inner.reset();
        if let Some(mod_source) = self.mod_source.as_mut() {
            mod_source.reset();
        }
    }

    fn rate(&self) -> ProcessingRate {
        self.inner.rate()
    }

    fn latency(&self, sample_rate: f64) -> usize {
        self.inner.latency(sample_rate)
    }

    fn debug_name(&self) -> &'static str {
        "GraphParamModulator"
    }

    fn follows_envelope(&self) -> bool {
        self.inner.follows_envelope()
    }

    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        let inner = self.inner.clone_processor()?;
        let mut cloned = GraphParamModulator::new(inner, &self.param_name, self.base, self.depth);
        if let Some(source) = &self.mod_source {
            cloned.mod_source = source.clone_processor();
        }
        Some(Box::new(cloned))
    }
}

/// LFO waveform shapes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LfoShape {
    #[default]
    Sine,
    Triangle,
    Saw,
    Square,
    Random,
}

impl LfoShape {
    pub fn from_str(s: &str) -> Self {
        match s.to_lowercase().as_str() {
            "sine" | "sin" => LfoShape::Sine,
            "triangle" | "tri" => LfoShape::Triangle,
            "saw" | "sawtooth" => LfoShape::Saw,
            "square" | "sq" => LfoShape::Square,
            "random" | "rand" | "noise" => LfoShape::Random,
            _ => LfoShape::Sine,
        }
    }
}

/// Low Frequency Oscillator for modulation.
pub struct Lfo {
    /// Oscillation rate in Hz.
    rate: f64,
    /// Waveform shape.
    shape: LfoShape,
    /// Current phase (0.0 to 1.0).
    phase: f64,
    /// Phase offset for sync.
    phase_offset: f64,
    /// Random state for S&H.
    random_state: u64,
    /// Last random value (for sample-and-hold).
    last_random: f32,
}

impl Lfo {
    pub fn new(rate: f64, shape: LfoShape) -> Self {
        Self {
            rate,
            shape,
            phase: 0.0,
            phase_offset: 0.0,
            random_state: 12345,
            last_random: 0.0,
        }
    }

    pub fn with_offset(mut self, offset: f64) -> Self {
        self.phase_offset = offset;
        self
    }

    /// Generate next sample value in range [-1, 1].
    fn generate_sample(&mut self) -> f32 {
        let effective_phase = (self.phase + self.phase_offset) % 1.0;

        let value = match self.shape {
            LfoShape::Sine => (effective_phase * 2.0 * PI).sin(),
            LfoShape::Triangle => {
                if effective_phase < 0.5 {
                    4.0 * effective_phase - 1.0
                } else {
                    3.0 - 4.0 * effective_phase
                }
            }
            LfoShape::Saw => 2.0 * effective_phase - 1.0,
            LfoShape::Square => {
                if effective_phase < 0.5 {
                    1.0
                } else {
                    -1.0
                }
            }
            LfoShape::Random => {
                // Sample-and-hold random
                self.last_random as f64
            }
        };

        value as f32
    }

    /// Advance phase by one sample.
    fn advance(&mut self, sample_rate: f64) {
        self.phase += self.rate / sample_rate;

        // Handle phase wrap and update random value
        if self.phase >= 1.0 {
            self.phase -= 1.0;

            // Update random value on phase wrap
            if self.shape == LfoShape::Random {
                self.random_state ^= self.random_state << 13;
                self.random_state ^= self.random_state >> 7;
                self.random_state ^= self.random_state << 17;
                self.last_random = (self.random_state as f32 / u64::MAX as f32) * 2.0 - 1.0;
            }
        }
    }
}

impl Processor for Lfo {
    super::graph::downcastable!();

    fn copy_state_from(&mut self, other: &dyn Processor) -> bool {
        let Some(other) = state_source::<Self>(other) else { return false };
        self.phase = other.phase;
        self.random_state = other.random_state;
        self.last_random = other.last_random;
        true
    }

    fn process(&mut self, ctx: &ProcessContext, _inputs: &[&[f32]], output: &mut [f32]) {
        let channels = ctx.channels.max(1);
        let frames = output.len() / channels;
        for frame_idx in 0..frames {
            let wet = self.generate_sample();
            self.advance(ctx.sample_rate);
            let base = frame_idx * channels;
            for ch in 0..channels {
                output[base + ch] = wet;
            }
        }
    }

    fn takes_input(&self) -> bool {
        false
    }

    fn set_param(&mut self, name: &str, value: f32) {
        match name {
            "rate" | "freq" | "frequency" => self.rate = value as f64,
            "phase" | "offset" => self.phase_offset = value as f64,
            _ => {}
        }
    }

    fn reset(&mut self) {
        self.phase = 0.0;
        self.last_random = 0.0;
    }

    fn rate(&self) -> ProcessingRate {
        ProcessingRate::Control
    }

    fn debug_name(&self) -> &'static str {
        "Lfo"
    }

    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        Some(Box::new(Lfo::new(self.rate, self.shape).with_offset(self.phase_offset)))
    }
}

/// Easing curve for `Ramp` progression. Based on Robert Penner's easing
/// equations (2001) — the same set used in CSS, Flash, iOS, and most
/// animation libraries. For audio specifically:
///   • Linear is right for spectral sweeps (filter cutoffs, pitch).
///   • ExpOut feels natural for any "settling" parameter — its rapid
///     start matches the way our ears perceive level changes (Pirkle,
///     "Designing Audio Effect Plugins", ch. on parameter smoothing).
///   • EaseInOut is a good default for fades, where a perceptually-flat
///     start and end avoid clicks.
///
/// All curves take a normalised `t ∈ [0, 1]` and return a value in `[0, 1]`
/// — the caller then lerps that into [from, to].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EaseCurve {
    #[default]
    Linear,
    /// Quadratic ease-in: t².  Slow start, fast end.
    EaseIn,
    /// Quadratic ease-out: 1 − (1−t)².  Fast start, slow end.
    EaseOut,
    /// Quadratic ease-in-out: symmetric S-curve.
    EaseInOut,
    /// Exponential ease-in (Penner): 2^(10(t−1)). Stays near zero, then
    /// jumps. Useful for risers / anticipations.
    ExpIn,
    /// Exponential ease-out (Penner): 1 − 2^(−10t). Rapid start, smooth
    /// settle — natural for decays and any parameter the ear judges
    /// logarithmically.
    ExpOut,
    /// Exponential ease-in-out (Penner): joined Exp curves.
    ExpInOut,
}

impl EaseCurve {
    /// Parse from a Lovelace string literal.
    pub fn from_str(s: &str) -> Self {
        match s.to_lowercase().as_str() {
            "linear" => EaseCurve::Linear,
            "ease_in" | "in" | "ease-in" => EaseCurve::EaseIn,
            "ease_out" | "out" | "ease-out" => EaseCurve::EaseOut,
            "ease_in_out" | "in_out" | "ease-in-out" => EaseCurve::EaseInOut,
            "exp_in" | "exp-in" => EaseCurve::ExpIn,
            "exp_out" | "exp" | "exp-out" => EaseCurve::ExpOut,
            "exp_in_out" | "exp-in-out" => EaseCurve::ExpInOut,
            _ => EaseCurve::Linear,
        }
    }

    /// Apply the curve to a normalised progress `t ∈ [0, 1]`.
    pub fn apply(self, t: f64) -> f64 {
        let t = t.clamp(0.0, 1.0);
        match self {
            EaseCurve::Linear => t,
            EaseCurve::EaseIn => t * t,
            EaseCurve::EaseOut => {
                let inv = 1.0 - t;
                1.0 - inv * inv
            }
            EaseCurve::EaseInOut => {
                if t < 0.5 {
                    2.0 * t * t
                } else {
                    let inv = 1.0 - t;
                    1.0 - 2.0 * inv * inv
                }
            }
            EaseCurve::ExpIn => {
                if t == 0.0 {
                    0.0
                } else {
                    2.0_f64.powf(10.0 * (t - 1.0))
                }
            }
            EaseCurve::ExpOut => {
                if t >= 1.0 {
                    1.0
                } else {
                    1.0 - 2.0_f64.powf(-10.0 * t)
                }
            }
            EaseCurve::ExpInOut => {
                if t == 0.0 {
                    0.0
                } else if t >= 1.0 {
                    1.0
                } else if t < 0.5 {
                    0.5 * 2.0_f64.powf(20.0 * t - 10.0)
                } else {
                    1.0 - 0.5 * 2.0_f64.powf(-20.0 * t + 10.0)
                }
            }
        }
    }
}

/// Duration unit for a ramp's `over` parameter.
///
/// Beats and bars are resolved per-block from `ProcessContext::tempo` so the
/// ramp moves at musical time, not wall-clock time. Seconds are absolute.
#[derive(Debug, Clone, Copy)]
pub enum RampDuration {
    Seconds(f64),
    Beats(f64),
    Bars(f64),
}

impl RampDuration {
    /// Convert this duration to the number of samples it spans, given the
    /// current sample rate and tempo.
    pub fn to_samples(self, sample_rate: f64, tempo: f64, time_sig: (u8, u8)) -> f64 {
        let beats_per_second = (tempo / 60.0).max(1e-6);
        let beats_per_bar = (time_sig.0 as f64).max(1.0);
        match self {
            RampDuration::Seconds(s) => s * sample_rate,
            RampDuration::Beats(b) => b * sample_rate / beats_per_second,
            RampDuration::Bars(bars) => bars * beats_per_bar * sample_rate / beats_per_second,
        }
    }
}

/// A scripted, one-shot ramp from one value to another over a musical duration.
///
/// Unlike [`Lfo`] (which is continuous and audio-rate-aware), `Ramp` plays
/// once: it lerps from `from` to `to` over `over`, then holds at `to`. It
/// emits its output directly (not in [-1, 1]); the user picks the value
/// range. Typical use: filter cutoff sweeps, reverb size builds.
///
/// Tempo-aware via `ProcessContext`, so `Bars(4)` always means four musical
/// bars even if tempo is changing.
pub struct Ramp {
    from: f64,
    to: f64,
    over: RampDuration,
    ease: EaseCurve,
    elapsed_samples: u64,
}

impl Ramp {
    pub fn new(from: f64, to: f64, over: RampDuration) -> Self {
        Self::with_ease(from, to, over, EaseCurve::Linear)
    }

    pub fn with_ease(from: f64, to: f64, over: RampDuration, ease: EaseCurve) -> Self {
        Self {
            from,
            to,
            over,
            ease,
            elapsed_samples: 0,
        }
    }
}

impl Processor for Ramp {
    super::graph::downcastable!();

    fn copy_state_from(&mut self, other: &dyn Processor) -> bool {
        let Some(other) = state_source::<Self>(other) else { return false };
        self.elapsed_samples = other.elapsed_samples;
        true
    }

    fn process(&mut self, ctx: &ProcessContext, _inputs: &[&[f32]], output: &mut [f32]) {
        let channels = ctx.channels.max(1);
        let frames = output.len() / channels;
        // Re-compute span each block so live tempo changes are honoured.
        let over_samples = self
            .over
            .to_samples(ctx.sample_rate, ctx.tempo, ctx.time_sig)
            .max(1.0);
        let span = self.to - self.from;

        for frame_idx in 0..frames {
            let raw_t = (self.elapsed_samples as f64 / over_samples).clamp(0.0, 1.0);
            let t = self.ease.apply(raw_t);
            let value = (self.from + span * t) as f32;
            let base = frame_idx * channels;
            for ch in 0..channels {
                output[base + ch] = value;
            }
            self.elapsed_samples = self.elapsed_samples.saturating_add(1);
        }
    }

    fn takes_input(&self) -> bool {
        false
    }

    fn set_param(&mut self, name: &str, value: f32) {
        match name {
            "from" | "start" => self.from = value as f64,
            "to" | "end" => self.to = value as f64,
            _ => {}
        }
    }

    fn reset(&mut self) {
        self.elapsed_samples = 0;
    }

    fn rate(&self) -> ProcessingRate {
        ProcessingRate::Control
    }

    fn debug_name(&self) -> &'static str {
        "Ramp"
    }

    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        Some(Box::new(Ramp::with_ease(
            self.from, self.to, self.over, self.ease,
        )))
    }
}

#[cfg(test)]
mod ramp_tests {
    use super::*;
    use crate::audio::buffer::BufferPool;

    fn ctx_at(sample_rate: f64, tempo: f64) -> (BufferPool, f64, f64) {
        (BufferPool::new(64, 1), sample_rate, tempo)
    }

    #[test]
    fn ramp_outputs_from_at_start() {
        let mut ramp = Ramp::new(100.0, 1000.0, RampDuration::Seconds(1.0));
        let (mut buffers, sr, bpm) = ctx_at(1000.0, 120.0);
        let ctx = ProcessContext {
            sample_rate: sr,
            block_size: 16,
            channels: 1,
            buffers: &mut buffers,
            time_samples: 0,
            tempo: bpm,
            time_sig: (4, 4),
            tempo_map: &[],
            mod_sources: None,
        };
        let mut out = vec![0.0; 16];
        ramp.process(&ctx, &[], &mut out);
        assert!((out[0] - 100.0).abs() < 0.5, "first sample should ~= from");
    }

    #[test]
    fn ramp_reaches_to_by_end() {
        // 1s ramp at 1000 Hz sample rate = 1000 samples.
        let mut ramp = Ramp::new(100.0, 1000.0, RampDuration::Seconds(1.0));
        let (mut buffers, sr, bpm) = ctx_at(1000.0, 120.0);
        // Process 1100 samples in chunks; the last should equal `to`.
        let mut last_sample = 0.0;
        for _ in 0..69 {
            let ctx = ProcessContext {
                sample_rate: sr,
                block_size: 16,
                channels: 1,
                buffers: &mut buffers,
                time_samples: 0,
                tempo: bpm,
                time_sig: (4, 4),
                tempo_map: &[],
                mod_sources: None,
            };
            let mut out = vec![0.0; 16];
            ramp.process(&ctx, &[], &mut out);
            last_sample = *out.last().unwrap();
        }
        assert!(
            (last_sample - 1000.0).abs() < 1.0,
            "should reach `to` after the duration elapses (got {})",
            last_sample
        );
    }

    #[test]
    fn ease_curves_obey_endpoints() {
        // All curves must hit 0 at t=0 and 1 at t=1.
        for curve in [
            EaseCurve::Linear,
            EaseCurve::EaseIn,
            EaseCurve::EaseOut,
            EaseCurve::EaseInOut,
            EaseCurve::ExpIn,
            EaseCurve::ExpOut,
            EaseCurve::ExpInOut,
        ] {
            assert!((curve.apply(0.0)).abs() < 1e-6, "{:?} at 0 should be 0", curve);
            assert!((curve.apply(1.0) - 1.0).abs() < 1e-6, "{:?} at 1 should be 1", curve);
        }
    }

    #[test]
    fn ease_in_lags_linear_lags_ease_out() {
        // At the midpoint t=0.5:
        //   ease_in (quad)  → 0.25  (still ramping up)
        //   linear          → 0.50
        //   ease_out (quad) → 0.75  (already past halfway)
        let mid = 0.5;
        let ein = EaseCurve::EaseIn.apply(mid);
        let lin = EaseCurve::Linear.apply(mid);
        let eout = EaseCurve::EaseOut.apply(mid);
        assert!(ein < lin, "ease_in({}) should be below linear({})", ein, lin);
        assert!(lin < eout, "linear({}) should be below ease_out({})", lin, eout);
    }

    #[test]
    fn ease_in_out_is_symmetric() {
        // f(t) + f(1-t) should equal 1 for any symmetric in-out curve.
        for &t in &[0.1, 0.25, 0.4, 0.6, 0.75, 0.9] {
            let v = EaseCurve::EaseInOut.apply(t);
            let mirror = EaseCurve::EaseInOut.apply(1.0 - t);
            assert!(
                (v + mirror - 1.0).abs() < 1e-6,
                "EaseInOut should be symmetric at t={}: {} + {} != 1",
                t,
                v,
                mirror
            );
        }
    }

    #[test]
    fn ease_curve_from_str_handles_common_spellings() {
        assert_eq!(EaseCurve::from_str("linear"), EaseCurve::Linear);
        assert_eq!(EaseCurve::from_str("ease_out"), EaseCurve::EaseOut);
        assert_eq!(EaseCurve::from_str("ease-out"), EaseCurve::EaseOut);
        assert_eq!(EaseCurve::from_str("out"), EaseCurve::EaseOut);
        assert_eq!(EaseCurve::from_str("exp"), EaseCurve::ExpOut);
        // Unknown → linear (don't surprise the user with a wrong curve).
        assert_eq!(EaseCurve::from_str("bogus"), EaseCurve::Linear);
    }

    #[test]
    fn ramp_in_bars_scales_with_tempo() {
        // 1 bar at 120 BPM 4/4 = 2 seconds = 2000 samples at sr=1000.
        let ramp = Ramp::new(0.0, 1.0, RampDuration::Bars(1.0));
        let samples_120 = ramp.over.to_samples(1000.0, 120.0, (4, 4));
        assert!((samples_120 - 2000.0).abs() < 0.5);

        // Same bar at 60 BPM should take twice as long.
        let samples_60 = ramp.over.to_samples(1000.0, 60.0, (4, 4));
        assert!((samples_60 - 4000.0).abs() < 0.5);
    }
}

/// Step sequencer playback mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SeqMode {
    /// Loop through steps forward.
    #[default]
    Loop,
    /// Ping-pong back and forth through steps.
    PingPong,
    /// Random step selection.
    Random,
    /// One-shot, then hold last value.
    OneShot,
}

impl SeqMode {
    pub fn from_str(s: &str) -> Self {
        match s.to_lowercase().as_str() {
            "pingpong" | "ping-pong" | "pp" => SeqMode::PingPong,
            "random" | "rand" => SeqMode::Random,
            "oneshot" | "one-shot" | "once" => SeqMode::OneShot,
            _ => SeqMode::Loop,
        }
    }
}

/// Step sequencer for rhythmic parameter control.
///
/// Outputs stepped values synchronized to tempo, perfect for
/// controlling filter cutoff, volume, or other parameters rhythmically.
pub struct StepSequencer {
    /// Array of step values (0.0 - 1.0).
    steps: Vec<f64>,
    /// Current step index.
    current_step: usize,
    /// Step duration in beats (e.g., 0.25 for 1/16 note).
    step_duration: f64,
    /// Glide/smoothing time in seconds.
    glide: f64,
    /// Playback mode.
    mode: SeqMode,
    /// Ping-pong direction (true = forward).
    ping_pong_forward: bool,
    /// Random state.
    random_state: u64,
    /// Current output value (for glide).
    current_value: f64,
    /// Target value (next step value).
    target_value: f64,
    /// Samples elapsed in current step.
    step_samples: usize,
    /// Total samples per step (calculated from tempo).
    samples_per_step: usize,
    /// Has completed one-shot playback.
    finished: bool,
}

impl StepSequencer {
    /// Create a new step sequencer.
    ///
    /// # Arguments
    /// * `steps` - Array of step values (0.0 - 1.0).
    /// * `step_duration` - Duration of each step in beats.
    pub fn new(steps: Vec<f64>, step_duration: f64) -> Self {
        let first_value = steps.first().copied().unwrap_or(0.0);
        Self {
            steps,
            current_step: 0,
            step_duration: step_duration.max(0.001),
            glide: 0.0,
            mode: SeqMode::Loop,
            ping_pong_forward: true,
            random_state: 12345,
            current_value: first_value,
            target_value: first_value,
            step_samples: 0,
            samples_per_step: 1,
            finished: false,
        }
    }

    /// Set glide time in seconds.
    pub fn with_glide(mut self, glide: f64) -> Self {
        self.glide = glide.max(0.0);
        self
    }

    /// Set playback mode.
    pub fn with_mode(mut self, mode: SeqMode) -> Self {
        self.mode = mode;
        self
    }

    fn advance_step(&mut self) {
        if self.steps.is_empty() {
            return;
        }

        let num_steps = self.steps.len();

        match self.mode {
            SeqMode::Loop => {
                self.current_step = (self.current_step + 1) % num_steps;
            }
            SeqMode::PingPong => {
                if self.ping_pong_forward {
                    if self.current_step < num_steps - 1 {
                        self.current_step += 1;
                    } else {
                        self.ping_pong_forward = false;
                        if num_steps > 1 {
                            self.current_step -= 1;
                        }
                    }
                } else {
                    if self.current_step > 0 {
                        self.current_step -= 1;
                    } else {
                        self.ping_pong_forward = true;
                        if num_steps > 1 {
                            self.current_step += 1;
                        }
                    }
                }
            }
            SeqMode::Random => {
                self.random_state ^= self.random_state << 13;
                self.random_state ^= self.random_state >> 7;
                self.random_state ^= self.random_state << 17;
                self.current_step = (self.random_state as usize) % num_steps;
            }
            SeqMode::OneShot => {
                if self.current_step < num_steps - 1 {
                    self.current_step += 1;
                } else {
                    self.finished = true;
                }
            }
        }

        self.target_value = self.steps[self.current_step];
    }
}

impl Processor for StepSequencer {
    super::graph::downcastable!();

    fn copy_state_from(&mut self, other: &dyn Processor) -> bool {
        let Some(other) = state_source::<Self>(other) else { return false };
        self.current_step = other.current_step.min(self.steps.len().saturating_sub(1));
        self.ping_pong_forward = other.ping_pong_forward;
        self.random_state = other.random_state;
        self.current_value = other.current_value;
        self.target_value = other.target_value;
        self.step_samples = other.step_samples;
        self.finished = other.finished;
        true
    }

    fn process(&mut self, ctx: &ProcessContext, _inputs: &[&[f32]], output: &mut [f32]) {
        if self.steps.is_empty() {
            output.fill(0.0);
            return;
        }

        // Calculate samples per step from tempo
        let beat_samples = (60.0 / ctx.tempo) * ctx.sample_rate;
        self.samples_per_step = (self.step_duration * beat_samples) as usize;
        self.samples_per_step = self.samples_per_step.max(1);

        // Calculate glide rate (amount to change per sample)
        let glide_samples = (self.glide * ctx.sample_rate).max(1.0);

        let channels = ctx.channels.max(1);
        let frames = output.len() / channels;
        for frame_idx in 0..frames {
            if self.step_samples >= self.samples_per_step && !self.finished {
                self.step_samples = 0;
                self.advance_step();
            }

            if self.glide > 0.0 {
                let diff = self.target_value - self.current_value;
                let rate = 1.0 / glide_samples;
                self.current_value += diff * rate;
            } else {
                self.current_value = self.target_value;
            }

            let wet = self.current_value as f32;
            self.step_samples += 1;

            let base = frame_idx * channels;
            for ch in 0..channels {
                output[base + ch] = wet;
            }
        }
    }

    fn takes_input(&self) -> bool {
        false
    }

    fn set_param(&mut self, name: &str, value: f32) {
        match name {
            "step_duration" | "duration" | "division" => {
                self.step_duration = (value as f64).max(0.001);
            }
            "glide" | "smoothing" | "portamento" => {
                self.glide = (value as f64).max(0.0);
            }
            "mode" => {
                self.mode = match value as i32 {
                    1 => SeqMode::PingPong,
                    2 => SeqMode::Random,
                    3 => SeqMode::OneShot,
                    _ => SeqMode::Loop,
                };
            }
            "reset" => {
                self.current_step = 0;
                self.step_samples = 0;
                self.finished = false;
                self.ping_pong_forward = true;
                if let Some(&first) = self.steps.first() {
                    self.current_value = first;
                    self.target_value = first;
                }
            }
            _ => {
                // Handle step<N> parameters (e.g., "step0", "step1")
                if let Some(step_str) = name.strip_prefix("step") {
                    if let Ok(idx) = step_str.parse::<usize>() {
                        if idx < self.steps.len() {
                            self.steps[idx] = (value as f64).clamp(0.0, 1.0);
                        }
                    }
                }
            }
        }
    }

    fn reset(&mut self) {
        self.current_step = 0;
        self.step_samples = 0;
        self.finished = false;
        self.ping_pong_forward = true;
        if let Some(&first) = self.steps.first() {
            self.current_value = first;
            self.target_value = first;
        }
    }

    fn rate(&self) -> ProcessingRate {
        ProcessingRate::Control
    }

    fn debug_name(&self) -> &'static str {
        "StepSequencer"
    }

    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        Some(Box::new(
            StepSequencer::new(self.steps.clone(), self.step_duration)
                .with_glide(self.glide)
                .with_mode(self.mode)
        ))
    }
}

/// The entry of the modulation sources that holds the engine time of the
/// block the buffers belong to, in three parts of 21 bits each. Each part is
/// a whole number below 2^21, which an `f32` holds exactly.
pub const BLOCK_START_SOURCE: &str = "@block_start";

/// Modulation source registry.
/// Stores named modulation buffers that can be referenced by ModulatedProcessors.
#[derive(Default)]
pub struct ModulationRegistry {
    sources: HashMap<String, Vec<f32>>,
    processors: HashMap<String, Box<dyn Processor>>,
}

impl ModulationRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// Register a modulation source with a processor.
    pub fn register(&mut self, name: &str, processor: Box<dyn Processor>) {
        self.processors.insert(name.to_string(), processor);
        self.sources.insert(name.to_string(), Vec::new());
        self.sources
            .entry(BLOCK_START_SOURCE.to_string())
            .or_insert_with(|| vec![0.0; 3]);
    }

    /// The engine time of the first frame of the modulation buffers, when
    /// `sources` comes from a registry.
    pub fn block_start(sources: &HashMap<String, Vec<f32>>) -> Option<u64> {
        let parts = sources.get(BLOCK_START_SOURCE)?;
        let part = |i: usize| parts.get(i).copied().unwrap_or(0.0) as u64;
        Some(part(0) | (part(1) << 21) | (part(2) << 42))
    }

    /// Size every source buffer for blocks of `block_size` frames and prepare
    /// the sources for `sample_rate`.
    pub fn prepare(&mut self, sample_rate: f64, block_size: usize) {
        for buffer in self.sources.values_mut() {
            buffer.resize(block_size, 0.0);
        }
        for processor in self.processors.values_mut() {
            processor.prepare(sample_rate, block_size);
        }
    }

    /// Process all modulation sources and update their buffers.
    pub fn process(
        &mut self,
        sample_rate: f64,
        block_size: usize,
        buffers: &mut crate::audio::BufferPool,
        time_samples: u64,
        tempo: f64,
        time_sig: (u8, u8),
        tempo_map: &[(u64, f64)],
    ) {
        if let Some(parts) = self.sources.get_mut(BLOCK_START_SOURCE) {
            const PART: u64 = (1 << 21) - 1;
            for (i, part) in parts.iter_mut().take(3).enumerate() {
                *part = ((time_samples >> (21 * i)) & PART) as f32;
            }
        }
        for (name, processor) in &mut self.processors {
            // `sources` is always in sync with `processors` (invariant upheld
            // by `register()`).  Use `get_mut` on the hot path — allocation-
            // free, no key clone.  Fall back to `entry` only if the maps have
            // somehow diverged (a bug), inserting a silent buffer instead of
            // panicking so the audio thread continues without a dropout.
            let buffer = if let Some(b) = self.sources.get_mut(name.as_str()) {
                b
            } else {
                self.sources.entry(name.clone()).or_default()
            };
            buffer.resize(block_size, 0.0);

            // Modulation sources do not recursively read from other sources.
            let temp_ctx = ProcessContext {
                sample_rate,
                block_size,
                channels: 1,
                buffers,
                time_samples,
                tempo,
                time_sig,
                tempo_map,
                mod_sources: None,
            };

            processor.process(&temp_ctx, &[], buffer);
        }
    }

    /// Get the current modulation source buffers.
    pub fn sources(&self) -> &HashMap<String, Vec<f32>> {
        &self.sources
    }

    /// Get a specific modulation buffer.
    pub fn get_buffer(&self, name: &str) -> Option<&Vec<f32>> {
        self.sources.get(name)
    }

    /// The name of every source.
    pub fn source_names(&self) -> impl Iterator<Item = &str> {
        self.processors.keys().map(String::as_str)
    }

    /// The source `name` takes over the state of the source of that name in
    /// `old`. See [`Processor::copy_state_from`]. It does not allocate.
    pub fn copy_source_state(&mut self, old: &ModulationRegistry, name: &str) -> bool {
        match (self.processors.get_mut(name), old.processors.get(name)) {
            (Some(to), Some(from)) => to.copy_state_from(from.as_ref()),
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::BufferPool;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};

    struct TestCtx {
        buffers: BufferPool,
        sample_rate: f64,
        block_size: usize,
    }

    impl TestCtx {
        fn new(sample_rate: f64, block_size: usize) -> Self {
            Self { buffers: BufferPool::new(block_size, 4), sample_rate, block_size }
        }

        fn ctx(&mut self) -> ProcessContext<'_> {
            ProcessContext {
                sample_rate: self.sample_rate,
                block_size: self.block_size,
                channels: 1,
                buffers: &mut self.buffers,
                time_samples: 0,
                tempo: 120.0,
                time_sig: (4, 4),
                tempo_map: &[],
                mod_sources: None,
            }
        }
    }

    #[test]
    fn test_lfo_sine_range() {
        let mut tc = TestCtx::new(44100.0, 256);
        let ctx = tc.ctx();
        let mut lfo = Lfo::new(1.0, LfoShape::Sine);
        let mut output = vec![0.0f32; 256];

        lfo.process(&ctx, &[], &mut output);

        for sample in &output {
            assert!(*sample >= -1.0 && *sample <= 1.0);
        }
    }

    #[test]
    fn test_lfo_triangle_range() {
        let mut tc = TestCtx::new(44100.0, 256);
        let ctx = tc.ctx();
        let mut lfo = Lfo::new(1.0, LfoShape::Triangle);
        let mut output = vec![0.0f32; 256];

        lfo.process(&ctx, &[], &mut output);

        for sample in &output {
            assert!(*sample >= -1.0 && *sample <= 1.0);
        }
    }

    #[test]
    fn test_lfo_square_values() {
        let mut tc = TestCtx::new(44100.0, 44100); // 1 second at 1Hz
        let ctx = tc.ctx();
        let mut lfo = Lfo::new(1.0, LfoShape::Square);
        let mut output = vec![0.0f32; 44100];

        lfo.process(&ctx, &[], &mut output);

        // First half should be 1.0, second half should be -1.0
        for (i, sample) in output.iter().enumerate() {
            if i < 22050 {
                assert!((*sample - 1.0).abs() < 0.01, "sample {} = {}", i, sample);
            } else {
                assert!((*sample - (-1.0)).abs() < 0.01, "sample {} = {}", i, sample);
            }
        }
    }

    #[test]
    fn test_modulation_registry() {
        let mut registry = ModulationRegistry::new();
        let mut buffers = BufferPool::new(256, 4);

        registry.register("lfo", Box::new(Lfo::new(2.0, LfoShape::Sine)));
        registry.process(44100.0, 256, &mut buffers, 0, 120.0, (4, 4), &[]);

        let buffer = registry.get_buffer("lfo").unwrap();
        assert_eq!(buffer.len(), 256);

        // Check that values are in range
        for sample in buffer {
            assert!(*sample >= -1.0 && *sample <= 1.0);
        }
    }

    #[test]
    fn test_step_sequencer_output_range() {
        let mut tc = TestCtx::new(44100.0, 4410); // 100ms (tempo already 120.0)
        let ctx = tc.ctx();

        let steps = vec![0.0, 0.5, 1.0, 0.25];
        let mut seq = StepSequencer::new(steps, 0.25); // 1/16 note at 120bpm
        let mut output = vec![0.0f32; 4410];

        seq.process(&ctx, &[], &mut output);

        // All values should be in [0, 1] range
        for sample in &output {
            assert!(*sample >= 0.0 && *sample <= 1.0);
        }
    }

    #[test]
    fn test_step_sequencer_steps_through() {
        let mut tc = TestCtx::new(44100.0, 44100); // 1 second, tempo = 120
        let ctx = tc.ctx();

        // Each step is 1 beat = 0.5s = 22050 samples at 120 BPM
        let steps = vec![0.0, 1.0];
        let mut seq = StepSequencer::new(steps, 1.0); // 1 beat per step
        let mut output = vec![0.0f32; 44100];

        seq.process(&ctx, &[], &mut output);

        // First ~22050 samples should be 0.0, second half should be 1.0
        assert!(output[0] < 0.1, "Start should be 0, got {}", output[0]);
        assert!(output[30000] > 0.9, "After first step should be 1, got {}", output[30000]);
    }

    #[test]
    fn test_step_sequencer_glide() {
        let mut tc = TestCtx::new(44100.0, 44100); // 1 second, tempo = 120
        let ctx = tc.ctx();

        let steps = vec![0.0, 1.0];
        // 1 beat per step = 0.5s = 22050 samples
        let mut seq = StepSequencer::new(steps, 1.0).with_glide(0.05); // 50ms glide
        let mut output = vec![0.0f32; 44100];

        seq.process(&ctx, &[], &mut output);

        // First step outputs 0.0, second step starts transitioning to 1.0
        // After step change at ~22050 samples, glide should be happening
        let after_step_change = output[25000]; // A bit after second step starts

        // With glide, value should be between 0 and 1 (transitioning)
        // Due to glide, won't instantly jump to 1.0
        assert!(after_step_change > 0.0 && after_step_change < 1.0,
            "Glide should create smooth transition, got {}", after_step_change);
    }

    struct CountingProcessor {
        set_param_calls: Arc<AtomicUsize>,
        last_cutoff_bits: Arc<AtomicU32>,
    }

    impl Processor for CountingProcessor {
        fn process(&mut self, _ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
            if let Some(input) = inputs.first() {
                let len = output.len().min(input.len());
                output[..len].copy_from_slice(&input[..len]);
                if len < output.len() {
                    output[len..].fill(0.0);
                }
            } else {
                output.fill(0.0);
            }
        }

        fn set_param(&mut self, name: &str, value: f32) {
            if name == "cutoff" {
                self.set_param_calls.fetch_add(1, Ordering::SeqCst);
                self.last_cutoff_bits.store(value.to_bits(), Ordering::SeqCst);
            }
        }

        fn reset(&mut self) {}
    }

    #[test]
    fn test_modulated_processor_updates_params_every_mod_step() {
        let block_size = 64usize;
        let mut _owned_buffers = BufferPool::new(block_size, 4);
        let buffers = &mut _owned_buffers;

        // The LFO jumps to 1 at the start of the last 16-frame step.
        let mut mod_sources = HashMap::new();
        let mut lfo = vec![0.0f32; block_size];
        lfo[block_size - MOD_STEP] = 1.0;
        mod_sources.insert("lfo".to_string(), lfo);

        let ctx = ProcessContext {
            sample_rate: 44100.0,
            block_size,
            channels: 1,
            buffers,
            time_samples: 0,
            tempo: 120.0,
            time_sig: (4, 4),
            tempo_map: &[],
            mod_sources: Some(&mod_sources),
        };

        let calls = Arc::new(AtomicUsize::new(0));
        let last_cutoff_bits = Arc::new(AtomicU32::new(0));
        let inner = CountingProcessor {
            set_param_calls: Arc::clone(&calls),
            last_cutoff_bits: Arc::clone(&last_cutoff_bits),
        };
        let mut proc = ModulatedProcessor::new(Box::new(inner))
            .with_mod("cutoff", 1000.0, "lfo", 500.0);

        let input = vec![0.25f32; block_size];
        let mut output = vec![0.0f32; block_size];
        proc.process(&ctx, &[&input], &mut output);

        assert_eq!(
            calls.load(Ordering::SeqCst),
            block_size / MOD_STEP,
            "the modulated parameter must be set once per MOD_STEP frames"
        );
        let last_cutoff = f32::from_bits(last_cutoff_bits.load(Ordering::SeqCst));
        assert!(
            (last_cutoff - 1500.0).abs() < 1e-3,
            "the last step must read the LFO at its first frame (1500 Hz), got {}",
            last_cutoff
        );
        assert_eq!(input, output, "inner processor should still process audio");
    }
}

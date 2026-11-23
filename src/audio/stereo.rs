//! Stereo effect chains inside a one-channel signal graph.
//!
//! The graph's nodes carry one channel. Stereo travels in two ways: as a pair
//! of one-lane nodes (a bus has a left and a right sum), or as one two-lane
//! node whose output holds the left block followed by the right block (see
//! [`Processor::lanes`]).
//!
//! An effect chain runs on interleaved stereo frames with `channels = 2`, so
//! each effect keeps its own state per channel and linked effects see both
//! sides. [`StereoChain`] runs such a chain on buffers the engine owns.
//! [`StereoFxNode`] runs it as a graph node. [`TrackSend`] places a track's
//! output into a bus with its volume, pan and send level.
//!
//! A two-lane track signal follows one convention: a mono signal `x` is the
//! pair `(x, x)`. A pan law then treats the mid `(L + R) / 2` as the mono
//! signal it used to place, so a centred mono source sounds the same whether
//! it travels as one lane or two.

use std::collections::HashMap;

use super::graph::{InputKind, ProcessContext, Processor};
use super::BufferPool;

/// The timing and modulation of one block, without the buffer pool a
/// [`ProcessContext`] borrows.
#[derive(Clone, Copy)]
pub struct BlockClock<'a> {
    pub sample_rate: f64,
    pub time_samples: u64,
    pub tempo: f64,
    pub time_sig: (u8, u8),
    pub tempo_map: &'a [(u64, f64)],
    pub mod_sources: Option<&'a HashMap<String, Vec<f32>>>,
}

impl<'a> BlockClock<'a> {
    pub fn of(ctx: &ProcessContext<'a>) -> Self {
        Self {
            sample_rate: ctx.sample_rate,
            time_samples: ctx.time_samples,
            tempo: ctx.tempo,
            time_sig: ctx.time_sig,
            tempo_map: ctx.tempo_map,
            mod_sources: ctx.mod_sources,
        }
    }

    /// The context for processing blocks of `block_size` frames of
    /// `channels` channels at this clock, drawing from `pool`.
    pub fn context<'p>(&self, pool: &'p mut BufferPool, block_size: usize, channels: usize) -> ProcessContext<'p>
    where
        'a: 'p,
    {
        ProcessContext {
            sample_rate: self.sample_rate,
            block_size,
            channels,
            buffers: pool,
            time_samples: self.time_samples,
            tempo: self.tempo,
            time_sig: self.time_sig,
            tempo_map: self.tempo_map,
            mod_sources: self.mod_sources,
        }
    }
}

/// Run `processors` in series over interleaved stereo `buf` (left, right,
/// left, …), in place. `scratch` grows to the buffer's length if needed.
pub fn run_chain_interleaved(
    processors: &mut [Box<dyn Processor>],
    clock: BlockClock,
    pool: &mut BufferPool,
    buf: &mut [f32],
    scratch: &mut Vec<f32>,
) {
    if processors.is_empty() {
        return;
    }
    if scratch.len() < buf.len() {
        scratch.resize(buf.len(), 0.0);
    }
    let scratch = &mut scratch[..buf.len()];
    let ctx = clock.context(pool, buf.len() / 2, 2);
    let mut in_buf = true;
    for processor in processors.iter_mut() {
        if in_buf {
            processor.process(&ctx, &[&*buf], scratch);
        } else {
            processor.process(&ctx, &[&*scratch], buf);
        }
        in_buf = !in_buf;
    }
    if !in_buf {
        buf.copy_from_slice(scratch);
    }
}

/// An owned effect chain that processes stereo.
pub struct StereoChain {
    processors: Vec<Box<dyn Processor>>,
    frames: Vec<f32>,
    scratch: Vec<f32>,
    /// Backs the context the chain's processors receive. Effects do not draw
    /// from it, so it stays empty.
    pool: BufferPool,
}

impl StereoChain {
    pub fn new(processors: Vec<Box<dyn Processor>>, block_size: usize) -> Self {
        Self {
            processors,
            frames: vec![0.0; 2 * block_size],
            scratch: vec![0.0; 2 * block_size],
            pool: BufferPool::new(block_size, 0),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.processors.is_empty()
    }

    pub fn processors(&self) -> &[Box<dyn Processor>] {
        &self.processors
    }

    pub fn processors_mut(&mut self) -> &mut [Box<dyn Processor>] {
        &mut self.processors
    }

    /// Process a left and a right buffer of equal length in place.
    pub fn process(&mut self, clock: BlockClock, left: &mut [f32], right: &mut [f32]) {
        if self.processors.is_empty() {
            return;
        }
        let frames = left.len().min(right.len());
        if self.frames.len() < 2 * frames {
            self.frames.resize(2 * frames, 0.0);
        }
        let buf = &mut self.frames[..2 * frames];
        for i in 0..frames {
            buf[2 * i] = left[i];
            buf[2 * i + 1] = right[i];
        }
        run_chain_interleaved(&mut self.processors, clock, &mut self.pool, buf, &mut self.scratch);
        for i in 0..frames {
            left[i] = buf[2 * i];
            right[i] = buf[2 * i + 1];
        }
    }

    pub fn reset(&mut self) {
        for processor in &mut self.processors {
            processor.reset();
        }
    }

    /// Prepare every processor for `sample_rate` and blocks of up to
    /// `max_frames` frames, and size the chain's own buffers.
    pub fn prepare(&mut self, sample_rate: f64, max_frames: usize) {
        for buffer in [&mut self.frames, &mut self.scratch] {
            if buffer.len() < 2 * max_frames {
                buffer.resize(2 * max_frames, 0.0);
            }
        }
        for processor in &mut self.processors {
            processor.prepare(sample_rate, max_frames);
        }
    }

    /// Whether a processor in the chain still holds sound.
    pub fn holds_sound(&self) -> bool {
        self.processors.iter().any(|p| p.holds_sound())
    }

    /// How many frames the chain delays its input.
    pub fn latency(&self, sample_rate: f64) -> usize {
        self.processors.iter().map(|p| p.latency(sample_rate)).sum()
    }

    /// A copy with the same parameters and fresh state, or `None` when an
    /// effect in the chain cannot be copied.
    pub fn try_clone(&self, block_size: usize) -> Option<Self> {
        let processors = self
            .processors
            .iter()
            .map(|p| p.clone_processor())
            .collect::<Option<Vec<_>>>()?;
        Some(Self::new(processors, block_size))
    }
}

/// Where a [`StereoFxNode`] finds its stereo input.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum StereoInput {
    /// The last input is a one-lane signal (used on both sides) or a
    /// two-lane signal.
    Lanes,
    /// The first input is the left signal and the second the right.
    Pair,
}

/// A graph node that runs a stereo effect chain and writes two lanes.
pub struct StereoFxNode {
    chain: StereoChain,
    input: StereoInput,
    /// A mixer strip's fader and pan after the chain, when the mixer runs
    /// the chain of a track live.
    strip: Option<StripStage>,
    /// The sounds the chain's effects hear beside the node's audio, such as
    /// the track an envelope follower follows. Their inputs come after the
    /// audio inputs.
    heard: Vec<HeardInput>,
    /// How many of the node's inputs, at the end, are sounds in `heard`.
    side_inputs: usize,
}

/// One sound an effect of a [`StereoFxNode`] hears: input `inputs` of the
/// node go to [`Processor::hear`] of effect `effect` as its sound `index`.
#[derive(Clone, Debug, PartialEq)]
pub struct HeardInput {
    pub effect: usize,
    pub index: usize,
    /// Positions among the node's inputs, counted from its first side input.
    pub inputs: Vec<usize>,
}

/// A fader and a pan on two lanes, as a mixer strip places a stereo stem:
/// `l' = a·mid + c·side` and `r' = b·mid − c·side`, with
/// `mid = (l + r)·√½` and `side = (l − r)·½`.
pub struct StripStage {
    pub a: super::mixer::Ramp,
    pub b: super::mixer::Ramp,
    pub c: super::mixer::Ramp,
    /// The largest sample of the last block on each side, at the level of a
    /// stem: the lanes carry `√2` times a stem's level.
    pub peak: [f32; 2],
}

impl StripStage {
    pub fn new() -> Self {
        use super::mixer::Ramp;
        Self {
            a: Ramp::new(std::f32::consts::FRAC_1_SQRT_2),
            b: Ramp::new(std::f32::consts::FRAC_1_SQRT_2),
            c: Ramp::new(1.0),
            peak: [0.0; 2],
        }
    }

    fn run(&mut self, left: &mut [f32], right: &mut [f32]) {
        const SQRT_HALF: f32 = std::f32::consts::FRAC_1_SQRT_2;
        let mut peak = [0.0f32; 2];
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let mid = (*l + *r) * SQRT_HALF;
            let side = (*l - *r) * 0.5;
            let (a, b, c) = (self.a.advance(), self.b.advance(), self.c.advance());
            *l = a * mid + c * side;
            *r = b * mid - c * side;
            peak[0] = peak[0].max(l.abs());
            peak[1] = peak[1].max(r.abs());
        }
        self.peak = peak.map(|p| p * SQRT_HALF);
    }
}

impl Default for StripStage {
    fn default() -> Self {
        Self::new()
    }
}

impl StereoFxNode {
    /// A node fed by one node: a one-lane signal or a two-lane signal.
    pub fn lanes(processors: Vec<Box<dyn Processor>>, block_size: usize) -> Self {
        Self { chain: StereoChain::new(processors, block_size), input: StereoInput::Lanes, strip: None, heard: Vec::new(), side_inputs: 0 }
    }

    /// A node fed by two one-lane nodes, left first.
    pub fn pair(processors: Vec<Box<dyn Processor>>, block_size: usize) -> Self {
        Self { chain: StereoChain::new(processors, block_size), input: StereoInput::Pair, strip: None, heard: Vec::new(), side_inputs: 0 }
    }

    /// Let effect `effect` hear side inputs `inputs` as its sound `index`.
    /// `side_inputs` is how many side inputs the node has in all.
    pub fn hear(&mut self, heard: HeardInput, side_inputs: usize) {
        self.heard.push(heard);
        self.side_inputs = side_inputs;
    }

    /// The sounds the chain's effects hear. See [`HeardInput`].
    pub fn heard(&self) -> &[HeardInput] {
        &self.heard
    }

    pub fn side_inputs(&self) -> usize {
        self.side_inputs
    }

    /// Add a fader and pan after the chain. See [`StripStage`].
    pub fn add_strip(&mut self) {
        self.strip = Some(StripStage::new());
    }

    pub fn strip_mut(&mut self) -> Option<&mut StripStage> {
        self.strip.as_mut()
    }

    pub fn chain(&self) -> &StereoChain {
        &self.chain
    }

    pub fn chain_mut(&mut self) -> &mut StereoChain {
        &mut self.chain
    }

    /// Take over the fader and pan ramps of `other`'s strip, when both
    /// nodes have a strip.
    pub fn copy_strip_from(&mut self, other: &StereoFxNode) {
        if let (Some(to), Some(from)) = (self.strip.as_mut(), other.strip.as_ref()) {
            to.a = from.a;
            to.b = from.b;
            to.c = from.c;
            to.peak = from.peak;
        }
    }
}

impl Processor for StereoFxNode {
    /// Two inputs are the left and the right audio. One input carries both.
    fn input_kind(&self, _index: usize, _count: usize) -> InputKind {
        InputKind::Audio
    }

    fn process(&mut self, ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
        let frames = output.len() / 2;
        let (audio, side) = inputs.split_at(inputs.len().saturating_sub(self.side_inputs));
        for heard in &self.heard {
            let mut lanes: [&[f32]; 8] = [&[]; 8];
            let count = split_lanes(heard.inputs.iter().filter_map(|&i| side.get(i).copied()), frames, &mut lanes);
            if let Some(effect) = self.chain.processors.get_mut(heard.effect) {
                effect.hear(heard.index, &lanes[..count]);
            }
        }
        let inputs = audio;
        let (out_l, out_r) = output.split_at_mut(frames);
        let (in_l, in_r): (&[f32], &[f32]) = match self.input {
            StereoInput::Pair => (
                inputs.first().copied().unwrap_or(&[]),
                inputs.get(1).copied().unwrap_or(&[]),
            ),
            StereoInput::Lanes => {
                let input = inputs.last().copied().unwrap_or(&[]);
                if input.len() >= 2 * frames {
                    input.split_at(frames)
                } else {
                    (input, input)
                }
            }
        };
        for i in 0..frames {
            out_l[i] = in_l.get(i).copied().unwrap_or(0.0);
            out_r[i] = in_r.get(i).copied().unwrap_or(0.0);
        }
        self.chain.process(BlockClock::of(ctx), out_l, out_r);
        if let Some(strip) = self.strip.as_mut() {
            strip.run(out_l, out_r);
        }
    }

    fn lanes(&self) -> usize {
        2
    }

    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }

    fn as_any_mut(&mut self) -> Option<&mut dyn std::any::Any> {
        Some(self)
    }

    fn latency(&self, sample_rate: f64) -> usize {
        self.chain.latency(sample_rate)
    }

    fn set_param(&mut self, name: &str, value: f32) {
        for processor in &mut self.chain.processors {
            processor.set_param(name, value);
        }
    }

    fn reset(&mut self) {
        self.chain.reset();
    }

    fn prepare(&mut self, sample_rate: f64, max_frames: usize) {
        self.chain.prepare(sample_rate, max_frames);
    }

    fn holds_sound(&self) -> bool {
        self.chain.holds_sound()
    }

    fn debug_name(&self) -> &'static str {
        "StereoFx"
    }

    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        let block_size = self.chain.frames.len() / 2;
        let chain = self.chain.try_clone(block_size)?;
        Some(Box::new(Self {
            chain,
            input: self.input,
            strip: self.strip.as_ref().map(|_| StripStage::new()),
            heard: self.heard.clone(),
            side_inputs: self.side_inputs,
        }))
    }

    /// Effects keep ringing after their input stops, so the node always
    /// counts as active.
    fn active_count(&self) -> usize {
        1
    }
}

/// Split `outputs`, the output buffers of nodes, into lanes of `frames`
/// frames: a one-lane output is one lane, and a two-lane output is its left
/// and its right. Fills `lanes` from the start and returns how many it
/// filled.
pub fn split_lanes<'a>(outputs: impl Iterator<Item = &'a [f32]>, frames: usize, lanes: &mut [&'a [f32]]) -> usize {
    let mut count = 0;
    for output in outputs {
        let parts = if frames > 0 && output.len() >= 2 * frames { 2 } else { 1 };
        for part in 0..parts {
            if count == lanes.len() {
                return count;
            }
            let start = (part * frames).min(output.len());
            lanes[count] = &output[start..(start + frames).min(output.len())];
            count += 1;
        }
    }
    count
}

/// Constant-power pan gains for a mono signal: `(cos θ, sin θ)` with
/// `θ = (pan + 1)·π/4`. Centre is `√½` on each side.
#[inline]
pub fn constant_power_pan_gains(pan: f32) -> (f32, f32) {
    let clamped = pan.clamp(-1.0, 1.0) as f64;
    let angle = (clamped + 1.0) * std::f64::consts::FRAC_PI_4;
    (angle.cos() as f32, angle.sin() as f32)
}

/// Place one frame of a two-lane track signal in the stereo field.
///
/// The mid `(L + R) / 2` gets the constant-power pan law a mono track gets.
/// The side `(L − R) / 2` keeps the source's own width and is added to the
/// left and taken from the right at `√½`, so at centre the pair comes out at
/// `√½·(L, R)`, the same level a mono signal gets at centre.
#[inline]
pub fn place_stereo(left: f32, right: f32, pan_l: f32, pan_r: f32) -> (f32, f32) {
    const FRAC_1_SQRT_2: f32 = std::f32::consts::FRAC_1_SQRT_2;
    let mid = (left + right) * 0.5;
    let side = (left - right) * 0.5 * FRAC_1_SQRT_2;
    (mid * pan_l + side, mid * pan_r - side)
}

/// One side of a track's feed into a bus: the track's output scaled by its
/// volume, pan and send level.
///
/// A one-lane input is scaled by `volume · pan · send`. A two-lane input is
/// placed with [`place_stereo`] and scaled by `volume · send`. A bus gets two
/// of these, one per side.
///
/// In a mono render the engine adds a track to the mix without a pan law,
/// and folds a bus down as the mean of its two sides. A send for a mono
/// render therefore skips the pan law too, so a track sounds as loud
/// through a unity bus as it does directly.
pub struct TrackSend {
    right: bool,
    volume: f32,
    pan: f32,
    send: f32,
    mono_render: bool,
    /// `volume · pan gain · send` for a one-lane input.
    mono_gain: f32,
    pan_l: f32,
    pan_r: f32,
}

impl TrackSend {
    pub fn new(right: bool, volume: f32, pan: f32, send: f32) -> Self {
        let mut send_node =
            Self { right, volume, pan, send, mono_render: false, mono_gain: 0.0, pan_l: 0.0, pan_r: 0.0 };
        send_node.update();
        send_node
    }

    /// A send for an engine that renders one channel. It applies no pan law.
    pub fn for_mono_render(mut self, mono_render: bool) -> Self {
        self.mono_render = mono_render;
        self.update();
        self
    }

    fn update(&mut self) {
        if self.mono_render {
            self.pan_l = 1.0;
            self.pan_r = 1.0;
            self.mono_gain = self.volume * self.send;
            return;
        }
        let (pan_l, pan_r) = constant_power_pan_gains(self.pan);
        self.pan_l = pan_l;
        self.pan_r = pan_r;
        let side = if self.right { pan_r } else { pan_l };
        self.mono_gain = self.volume * side * self.send;
    }
}

impl Processor for TrackSend {
    fn process(&mut self, _ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
        let input = inputs.last().copied().unwrap_or(&[]);
        let frames = output.len();
        if input.len() >= 2 * frames {
            let (left, right) = input.split_at(frames);
            let gain = self.volume * self.send;
            if self.mono_render {
                let side = if self.right { right } else { left };
                for i in 0..frames {
                    output[i] = side[i] * gain;
                }
                return;
            }
            for i in 0..frames {
                let (l, r) = place_stereo(left[i], right[i], self.pan_l, self.pan_r);
                output[i] = (if self.right { r } else { l }) * gain;
            }
        } else {
            for (i, out) in output.iter_mut().enumerate() {
                *out = input.get(i).copied().unwrap_or(0.0) * self.mono_gain;
            }
        }
    }

    fn set_param(&mut self, name: &str, value: f32) {
        match name {
            "volume" => self.volume = value.max(0.0),
            "pan" => self.pan = value.clamp(-1.0, 1.0),
            "send" => self.send = value.max(0.0),
            _ => return,
        }
        self.update();
    }

    fn reset(&mut self) {}

    fn debug_name(&self) -> &'static str {
        "TrackSend"
    }

    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        Some(Box::new(Self::new(self.right, self.volume, self.pan, self.send).for_mono_render(self.mono_render)))
    }

    fn active_count(&self) -> usize {
        1
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::graph::{LaneTap, SignalGraph};
    use crate::stdlib::{Delay, Lpf};

    fn clock() -> BlockClock<'static> {
        BlockClock { sample_rate: 44100.0, time_samples: 0, tempo: 120.0, time_sig: (4, 4), tempo_map: &[], mod_sources: None }
    }

    #[test]
    fn a_stereo_chain_keeps_left_and_right_apart() {
        let mut chain = StereoChain::new(vec![Box::new(Lpf::new(2000.0, 0.3)), Box::new(Delay::new(0.001, 0.0, 1.0))], 64);
        let mut left = vec![0.0f32; 64];
        let mut right = vec![0.0f32; 64];
        left[0] = 1.0;
        chain.process(clock(), &mut left, &mut right);
        assert!(left.iter().any(|v| v.abs() > 1e-3), "the left impulse must come through");
        assert!(right.iter().all(|v| v.abs() < 1e-9), "nothing may leak into the right side");
    }

    #[test]
    fn a_stereo_node_with_a_mono_input_writes_the_same_two_lanes() {
        let mut graph = SignalGraph::new(44100.0, 32, 1);
        let src = graph.add_node(Box::new(crate::audio::graph::Constant::new(0.5)));
        let fx = graph.add_node(Box::new(StereoFxNode::lanes(vec![Box::new(Lpf::new(1000.0, 0.2))], 32)));
        let tap_r = graph.add_node(Box::new(LaneTap::new(1)));
        graph.connect(src, fx);
        graph.connect(fx, tap_r);
        let mut pool = BufferPool::new(32, 1);
        let mut ctx = ProcessContext {
            sample_rate: 44100.0,
            block_size: 32,
            channels: 1,
            buffers: &mut pool,
            time_samples: 0,
            tempo: 120.0,
            time_sig: (4, 4),
            tempo_map: &[],
            mod_sources: None,
        };
        graph.process(&mut ctx);
        let both = graph.get_node_output(fx).unwrap();
        assert_eq!(both.len(), 64);
        assert_eq!(&both[..32], &both[32..]);
        assert_eq!(graph.get_node_output(tap_r).unwrap(), &both[32..]);
    }

    #[test]
    fn a_centred_track_send_matches_the_constant_power_law_for_mono_and_stereo() {
        let mono = [0.4f32; 8];
        let mut out = [0.0f32; 8];
        let ctx_pool = &mut BufferPool::new(8, 0);
        let ctx = ProcessContext {
            sample_rate: 44100.0,
            block_size: 8,
            channels: 1,
            buffers: ctx_pool,
            time_samples: 0,
            tempo: 120.0,
            time_sig: (4, 4),
            tempo_map: &[],
            mod_sources: None,
        };
        let mut send = TrackSend::new(false, 0.5, 0.0, 1.0);
        send.process(&ctx, &[&mono], &mut out);
        let expected = 0.4 * 0.5 * std::f32::consts::FRAC_1_SQRT_2;
        assert!((out[0] - expected).abs() < 1e-7);
        let stereo = [0.4f32; 16];
        send.process(&ctx, &[&stereo], &mut out);
        assert!((out[0] - expected).abs() < 1e-7, "a two-lane mono pair must sound like one lane");
    }
}

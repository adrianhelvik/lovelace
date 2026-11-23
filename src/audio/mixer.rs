//! The mixer: per-strip gain, pan, mute and solo in front of a compiled mix
//! program (buses, sends, ducks, master mix, master FX).
//!
//! A *strip* is one DAW track. Its audio arrives as a stereo stem, rendered
//! somewhere else with the track's instrument at unity. The mixer scales and
//! places each stem, injects it into the mix program through a [`StemInput`]
//! node, and runs the program. Offline export and live playback drive the
//! same [`Mixer::process`], so they mix by one rule.
//!
//! A track's insert effects either come baked into its stem, or run in the
//! mix program, after the track's input. Then the mixer injects the stem as
//! it is, and the fader and pan run after the effects, in a [`StripStage`] at
//! the end of the chain. A change to such an effect reaches the running
//! processor through [`Mixer::glide_effect`], as a change to a bus or master
//! effect does.

use super::graph::{NodeId, ProcessContext, Processor};
use super::hand_over::{Adopted, HandOver, Layout};
use super::meter::ChainPlace;
use super::stereo::{StereoFxNode, StripStage};
use super::AudioEngine;
use crate::stdlib::env::{CurveEnvelope, EnvCurve};

/// Length of every gain and pan ramp: 10 ms at 44.1 kHz. Long enough to hide
/// the step of a fader jump or a mute, short enough to feel immediate.
pub const RAMP_FRAMES: usize = 441;

/// A value that moves linearly to its target over a fixed number of frames.
#[derive(Clone, Copy, Debug)]
pub struct Ramp {
    value: f32,
    target: f32,
    step: f32,
    left: u32,
}

impl Ramp {
    pub const fn new(value: f32) -> Self {
        Self { value, target: value, step: 0.0, left: 0 }
    }

    /// Head for `target`, arriving after `frames` calls to [`Ramp::advance`].
    /// A new target mid-ramp starts a fresh ramp from the current value.
    pub fn set_target(&mut self, target: f32, frames: u32) {
        if target == self.target {
            return;
        }
        self.target = target;
        if frames == 0 {
            self.value = target;
            self.left = 0;
        } else {
            self.step = (target - self.value) / frames as f32;
            self.left = frames;
        }
    }

    /// Jump to `value` with no ramp.
    pub fn snap(&mut self, value: f32) {
        self.value = value;
        self.target = value;
        self.left = 0;
    }

    /// Advance one frame and return the value for it. At rest this is exactly
    /// the target, so a unity ramp leaves samples bit-identical.
    #[inline]
    pub fn advance(&mut self) -> f32 {
        if self.left > 0 {
            self.left -= 1;
            self.value = if self.left == 0 { self.target } else { self.value + self.step };
        }
        self.value
    }

    pub fn value(&self) -> f32 {
        self.value
    }

    pub fn target(&self) -> f32 {
        self.target
    }
}

/// A parameter curve over song time, with the same interpolation as the
/// language's `line { … }` and `curve("…") { … }` envelopes.
#[derive(Clone)]
pub struct Automation {
    envelope: CurveEnvelope,
}

impl Automation {
    /// `points` are `(seconds, value)` pairs. One easing applies to the whole
    /// curve, as in the language.
    pub fn new(points: Vec<(f64, f64)>, easing: EnvCurve) -> Self {
        Self { envelope: CurveEnvelope::new(points, easing) }
    }

    pub fn value_at(&self, seconds: f64) -> f32 {
        self.envelope.value_at(seconds) as f32
    }
}

impl std::fmt::Debug for Automation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Automation")
    }
}

/// What the user set on one strip.
#[derive(Clone, Debug)]
pub struct StripParams {
    /// Linear gain after the track's FX. 1.0 is unity; above 1.0 boosts.
    pub gain: f32,
    /// -1.0 hard left, 0.0 centre, 1.0 hard right.
    pub pan: f32,
    pub mute: bool,
    pub solo: bool,
    /// Audible even while other strips are soloed.
    pub solo_defeat: bool,
    /// Replaces `gain` while present.
    pub gain_automation: Option<Automation>,
    /// Replaces `pan` while present.
    pub pan_automation: Option<Automation>,
}

impl Default for StripParams {
    fn default() -> Self {
        Self {
            gain: 1.0,
            pan: 0.0,
            mute: false,
            solo: false,
            solo_defeat: false,
            gain_automation: None,
            pan_automation: None,
        }
    }
}

/// What the user set on the master strip. Applied after the master FX.
#[derive(Clone, Debug)]
pub struct MasterParams {
    pub gain: f32,
    /// Balance: -1.0 keeps only the left channel, 1.0 only the right.
    pub pan: f32,
    pub mute: bool,
    pub gain_automation: Option<Automation>,
    pub pan_automation: Option<Automation>,
}

impl Default for MasterParams {
    fn default() -> Self {
        Self { gain: 1.0, pan: 0.0, mute: false, gain_automation: None, pan_automation: None }
    }
}

/// Is a strip heard, given whether any strip is soloed?
pub fn strip_audible(params: &StripParams, any_solo: bool) -> bool {
    !params.mute && (!any_solo || params.solo || params.solo_defeat)
}

/// A stereo source fed from outside the graph. It stands in for a mix
/// program's input track: [`Processor::inject`] receives one block of
/// interleaved stereo, and the node writes it as two lanes, like the voice
/// pool it replaces. So a stem reaches the master or a bus with its stereo
/// image intact.
pub struct StemInput {
    left: Vec<f32>,
    right: Vec<f32>,
}

impl StemInput {
    pub fn new(block_size: usize) -> Self {
        Self { left: vec![0.0; block_size], right: vec![0.0; block_size] }
    }
}

impl Processor for StemInput {
    fn process(&mut self, _ctx: &ProcessContext, _inputs: &[&[f32]], output: &mut [f32]) {
        // The lanes use the voice pool's scale: a centred stem of level `v`
        // gives `√2·v·√½ = v` on both lanes.
        const SQRT_2: f32 = std::f32::consts::SQRT_2;
        let frames = output.len() / 2;
        let (out_l, out_r) = output.split_at_mut(frames);
        for i in 0..frames {
            out_l[i] = self.left.get(i).copied().unwrap_or(0.0) * SQRT_2;
            out_r[i] = self.right.get(i).copied().unwrap_or(0.0) * SQRT_2;
        }
    }

    fn lanes(&self) -> usize {
        2
    }

    fn inject(&mut self, src: &[f32]) {
        let frames = self.left.len();
        for i in 0..frames {
            self.left[i] = src.get(2 * i).copied().unwrap_or(0.0);
            self.right[i] = src.get(2 * i + 1).copied().unwrap_or(0.0);
        }
    }

    fn takes_input(&self) -> bool {
        false
    }

    fn set_param(&mut self, _name: &str, _value: f32) {}

    fn reset(&mut self) {
        self.left.fill(0.0);
        self.right.fill(0.0);
    }

    fn debug_name(&self) -> &'static str {
        "StemInput"
    }

    fn active_count(&self) -> usize {
        1
    }
}

/// What a mixer holds that carries state from block to block, without the
/// state itself. See [`super::hand_over`].
#[derive(Clone, Debug, Default)]
pub struct MixerLayout {
    mixer: u64,
    engine: Layout,
    /// The name of the first input of each strip.
    strips: Vec<Option<String>>,
}

/// Which state of an older mixer each part of a new mixer takes over.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MixerHandOver {
    /// The number of the mixer whose state this is.
    from: u64,
    engine: HandOver,
    /// `(old strip, new strip)`.
    strips: Vec<(usize, usize)>,
}

impl MixerHandOver {
    /// Pair each part of the mixer `new` describes with its counterpart in
    /// the mixer `old` describes. It allocates, so it runs off the audio
    /// thread.
    pub fn between(old: &MixerLayout, new: &MixerLayout) -> Self {
        let strips = new
            .strips
            .iter()
            .enumerate()
            .filter_map(|(to, name)| {
                let from = old.strips.iter().position(|o| o.is_some() && o == name)?;
                Some((from, to))
            })
            .collect();
        Self { from: old.mixer, engine: HandOver::between(&old.engine, &new.engine), strips }
    }
}

/// Every mixer gets its own number, so a hand-over finds the mixer it was
/// made for.
static NEXT_MIXER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

struct Strip {
    /// The `.lace` name of the strip's first input track.
    name: Option<String>,
    /// `StemInput` nodes of every engine track that carries this strip. The
    /// first receives the stem; the rest (extra voice lanes or sections of the
    /// same DAW track) receive silence, so routing is kept and nothing doubles.
    nodes: Vec<NodeId>,
    /// The track's effect chain in the mix program, which ends in the
    /// strip's fader and pan. `None` when the effects are in the stem.
    chain: Option<NodeId>,
    params: StripParams,
    /// out_l = a·mid + c·side, out_r = b·mid − c·side
    a: Ramp,
    b: Ramp,
    c: Ramp,
    peak: [f32; 2],
}

/// Per-strip gain, pan, mute and solo in front of a compiled mix program.
pub struct Mixer {
    /// See [`NEXT_MIXER`].
    number: u64,
    engine: AudioEngine,
    strips: Vec<Strip>,
    /// Name of every bus of the mix program, in name order.
    bus_names: Vec<String>,
    /// Peak of each bus in `bus_names` over the last block, left and right,
    /// after its effects and its level in the master mix.
    bus_peaks: Vec<[f32; 2]>,
    master: MasterParams,
    block: Vec<f32>,
    silence: Vec<f32>,
    started: bool,
}

impl Mixer {
    /// Take over a compiled mix program. `inputs[i]` lists the `.lace` track
    /// names that carry strip `i`. Each of those tracks must be an input: a
    /// voice pool with no FX of its own, or the one track of its strip with
    /// its effects in one stereo chain after the voice pool.
    pub fn new(mut engine: AudioEngine, inputs: &[Vec<String>]) -> Result<Self, String> {
        engine.clear_timeline();
        let block_size = engine.config.block_size;
        let mut strips = Vec::with_capacity(inputs.len());
        for names in inputs {
            let mut nodes = Vec::new();
            let mut chain = None;
            for name in names {
                let graph = &engine.graph;
                let tracks: Vec<(NodeId, Option<NodeId>)> = engine
                    .tracks
                    .iter()
                    .filter(|t| t.name.as_deref() == Some(name.as_str()))
                    .map(|t| match (t.voice_node, t.track_output_node) {
                        (Some(node), Some(out)) if out == node && t.effects.is_empty() => Ok((node, None)),
                        (Some(node), Some(out))
                            if t.effects.is_empty()
                                && graph.node_inputs(out).is_some_and(|inputs| inputs.first() == Some(&node))
                                && graph.get_node(out).and_then(|n| n.processor.as_any()).is_some_and(|p| p.is::<StereoFxNode>()) =>
                        {
                            Ok((node, Some(out)))
                        }
                        _ => Err(format!("mix input `{name}` is not an input track")),
                    })
                    .collect::<Result<_, _>>()?;
                if tracks.is_empty() {
                    return Err(format!("mix program has no input track `{name}`"));
                }
                for (node, fx) in tracks {
                    if let Some(fx) = fx {
                        if names.len() > 1 || chain.is_some() || !nodes.is_empty() {
                            return Err(format!("mix input `{name}` has effects, and its strip has more than one input"));
                        }
                        Self::stereo_fx(&mut engine, fx).ok_or_else(|| format!("mix input `{name}` lost its effects"))?.add_strip();
                        chain = Some(fx);
                    }
                    let slot = engine
                        .graph
                        .get_node_mut(node)
                        .ok_or_else(|| format!("mix input `{name}` lost its node"))?;
                    slot.processor = Box::new(StemInput::new(block_size));
                    nodes.push(node);
                }
            }
            strips.push(Strip {
                name: names.first().cloned(),
                nodes,
                chain,
                params: StripParams::default(),
                a: Ramp::new(std::f32::consts::FRAC_1_SQRT_2),
                b: Ramp::new(std::f32::consts::FRAC_1_SQRT_2),
                c: Ramp::new(1.0),
                peak: [0.0; 2],
            });
        }
        let bus_names: Vec<String> = engine.graph.bus_entries().map(|(name, _)| name.to_string()).collect();
        Ok(Self {
            number: NEXT_MIXER.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            bus_peaks: vec![[0.0; 2]; bus_names.len()],
            bus_names,
            block: vec![0.0; block_size * 2],
            silence: vec![0.0; block_size * 2],
            strips,
            master: MasterParams::default(),
            started: false,
            engine,
        })
    }

    fn stereo_fx(engine: &mut AudioEngine, node: NodeId) -> Option<&mut StereoFxNode> {
        engine.graph.get_node_mut(node)?.processor.as_any_mut()?.downcast_mut::<StereoFxNode>()
    }

    fn strip_stage(engine: &mut AudioEngine, node: NodeId) -> Option<&mut StripStage> {
        Self::stereo_fx(engine, node)?.strip_mut()
    }

    /// Move a value of the effect at `position` in the chain at `place` while
    /// the mix plays. A track's chain is found by the `.lace` name of its
    /// input track. Returns false when there is no such effect.
    pub fn glide_effect(&mut self, place: &ChainPlace, position: usize, name: &str, value: f32) -> bool {
        match self.engine.effect_mut(place, position) {
            Some(effect) => {
                effect.glide_param(name, value);
                true
            }
            None => false,
        }
    }

    /// Describe what of this mixer carries state, for a
    /// [`MixerHandOver`] to a mixer that replaces it. It allocates.
    pub fn layout(&self) -> MixerLayout {
        MixerLayout { mixer: self.number, engine: Layout::of(&self.engine), strips: self.strips.iter().map(|s| s.name.clone()).collect() }
    }

    /// Take over the running state of `old`, the mixer this one replaces,
    /// as `hand_over` pairs them: every effect, duck, LFO and fader ramp.
    /// A reverb tail, an echo, a compressor's envelope or a duck then plays
    /// on across the change. A hand-over made for another mixer than `old`
    /// changes nothing. `old` plays at most `frames` more frames, such as
    /// while it fades out, see [`AudioEngine::adopt_state`]. The audio
    /// thread calls this, so it neither allocates nor frees.
    pub fn adopt_state(&mut self, old: &mut Mixer, hand_over: &MixerHandOver, frames: usize) -> Adopted {
        if hand_over.from != old.number {
            return Adopted::default();
        }
        for &(from, to) in &hand_over.strips {
            let (Some(from), Some(to)) = (old.strips.get(from), self.strips.get_mut(to)) else { continue };
            (to.a, to.b, to.c, to.peak) = (from.a, from.b, from.c, from.peak);
        }
        self.started = old.started;
        self.engine.adopt_state(&mut old.engine, &hand_over.engine, frames)
    }

    /// Whether strip `index` runs its track's effects in the mix program.
    pub fn strip_runs_effects(&self, index: usize) -> bool {
        self.strips.get(index).is_some_and(|s| s.chain.is_some())
    }

    /// True when the mix has gone quiet and nothing in its buses or master
    /// chain still holds sound, such as an echo on its way. A caller that
    /// renders a song's tail asks this after each block.
    pub fn is_silent(&self) -> bool {
        self.engine.is_silent()
    }

    /// Free what the mixer's engine handed back while it processed. See
    /// [`AudioEngine::collect_retired`]. An export calls it between blocks.
    pub fn collect_retired(&self) -> usize {
        self.engine.collect_retired()
    }

    /// Frames per [`Mixer::process`] call.
    pub fn block_frames(&self) -> usize {
        self.engine.config.block_size
    }

    pub fn channels(&self) -> usize {
        self.engine.config.channels
    }

    pub fn sample_rate(&self) -> f64 {
        self.engine.config.sample_rate
    }

    pub fn strip_count(&self) -> usize {
        self.strips.len()
    }

    /// The frame the next block starts at.
    pub fn position(&self) -> u64 {
        self.engine.time_samples
    }

    /// Move the mixer's clock. Automation follows; FX state (reverb tails,
    /// compressor and duck envelopes) carries on.
    pub fn seek(&mut self, frame: u64) {
        self.engine.time_samples = frame;
    }

    /// Bring every effect of the mix back to rest, as a new mixer starts.
    pub fn reset_effects(&mut self) {
        self.engine.reset_effects();
    }

    pub fn set_strip(&mut self, index: usize, params: StripParams) {
        if let Some(strip) = self.strips.get_mut(index) {
            strip.params = params;
        }
    }

    pub fn set_master(&mut self, params: MasterParams) {
        self.master = params;
    }

    /// Give strip `index` the settings in `params`, and leave its old
    /// settings there, so the caller decides where they are freed.
    pub fn swap_strip(&mut self, index: usize, params: &mut StripParams) {
        if let Some(strip) = self.strips.get_mut(index) {
            std::mem::swap(&mut strip.params, params);
        }
    }

    /// Give the master the settings in `params`, and leave its old settings
    /// there.
    pub fn swap_master(&mut self, params: &mut MasterParams) {
        std::mem::swap(&mut self.master, params);
    }

    /// Every gain-reduction meter in the mix program's track, bus and master
    /// chains. See [`AudioEngine::gain_reduction_meters`].
    pub fn gain_reduction_meters(&self) -> Vec<super::meter::PlacedMeter> {
        self.engine.gain_reduction_meters()
    }

    /// See [`AudioEngine::value_meters`].
    pub fn value_meters(&self) -> Vec<super::meter::PlacedValue> {
        self.engine.value_meters()
    }

    /// Peak level after the fader of each strip's last block, left and right.
    pub fn strip_peaks(&self) -> impl Iterator<Item = [f32; 2]> + '_ {
        self.strips.iter().map(|s| s.peak)
    }

    /// Name of every bus of the mix program, in the order of [`Mixer::bus_peaks`].
    pub fn bus_names(&self) -> &[String] {
        &self.bus_names
    }

    /// Peak level of each bus over the last block, left and right, after its
    /// effects and its level in the master mix. A bus that no track feeds
    /// reads 0.
    pub fn bus_peaks(&self) -> &[[f32; 2]] {
        &self.bus_peaks
    }

    /// Write the output of the bus `name` in the block the engine just ran,
    /// after its effects and its level in the master mix, as interleaved
    /// stereo into `out`. A bus that does not exist or that no track feeds
    /// writes silence. Returns false when there is no such bus.
    pub fn bus_block(&self, name: &str, out: &mut [f32]) -> bool {
        out.fill(0.0);
        let graph = &self.engine.graph;
        let Some(bus) = graph.get_bus(name) else { return false };
        if bus.inputs.is_empty() {
            return true;
        }
        let level = graph.master_levels().get(name).copied().unwrap_or(0.0);
        let gain = 10.0f64.powf(level / 20.0) as f32;
        let (left, right) = bus.outputs();
        for (channel, node) in [left, right].into_iter().enumerate() {
            let Some(samples) = graph.get_node_output(node) else { continue };
            for (frame, s) in samples.iter().take(out.len() / 2).enumerate() {
                out[frame * 2 + channel] = s * gain;
            }
        }
        true
    }

    /// Measure every bus output of the block the engine just ran.
    fn measure_buses(&mut self) {
        let frames = self.block_frames();
        let graph = &self.engine.graph;
        let levels = graph.master_levels();
        for (name, peak) in self.bus_names.iter().zip(self.bus_peaks.iter_mut()) {
            *peak = [0.0; 2];
            let Some(bus) = graph.get_bus(name) else { continue };
            if bus.inputs.is_empty() {
                continue;
            }
            let gain = 10.0f64.powf(levels.get(name.as_str()).copied().unwrap_or(0.0) / 20.0) as f32;
            let (left, right) = bus.outputs();
            for (channel, node) in [left, right].into_iter().enumerate() {
                let Some(out) = graph.get_node_output(node) else { continue };
                let loudest = out[..out.len().min(frames)].iter().fold(0.0f32, |m, s| m.max(s.abs()));
                peak[channel] = loudest * gain;
            }
        }
    }

    /// Mix one block. `stems[i]` is strip `i`'s interleaved stereo audio for
    /// this block (`block_frames() * 2` samples); a shorter slice is padded
    /// with silence. `out` receives `block_frames() * channels()` samples.
    pub fn process<S: AsRef<[f32]>>(&mut self, stems: &[S], out: &mut [f32]) {
        let frames = self.block_frames();
        let seconds = self.engine.time_samples as f64 / self.engine.config.sample_rate;
        // The first block starts at the requested values instead of ramping
        // up from unity, so a song that begins with a quiet fader is quiet.
        let ramp = if self.started { RAMP_FRAMES as u32 } else { 0 };
        self.started = true;

        let any_solo = self.strips.iter().any(|s| s.params.solo);
        for (index, strip) in self.strips.iter_mut().enumerate() {
            let audible = strip_audible(&strip.params, any_solo);
            let gain = if audible {
                strip
                    .params
                    .gain_automation
                    .as_ref()
                    .map_or(strip.params.gain, |curve| curve.value_at(seconds))
                    .max(0.0)
            } else {
                0.0
            };
            let pan = strip
                .params
                .pan_automation
                .as_ref()
                .map_or(strip.params.pan, |curve| curve.value_at(seconds));
            let (cp_l, cp_r) = AudioEngine::constant_power_pan_gains(pan);
            let stem: &[f32] = stems.get(index).map_or(&[], |s| s.as_ref());
            if let Some(stage) = strip.chain.and_then(|fx| Self::strip_stage(&mut self.engine, fx)) {
                stage.a.set_target(gain * cp_l, ramp);
                stage.b.set_target(gain * cp_r, ramp);
                stage.c.set_target(gain, ramp);
                for (i, out) in self.block.iter_mut().enumerate() {
                    *out = stem.get(i).copied().unwrap_or(0.0);
                }
                self.engine.graph.inject_audio(strip.nodes[0], &self.block);
                continue;
            }
            strip.a.set_target(gain * cp_l, ramp);
            strip.b.set_target(gain * cp_r, ramp);
            strip.c.set_target(gain, ramp);

            let mut peak = [0.0f32; 2];
            for i in 0..frames {
                let l = stem.get(2 * i).copied().unwrap_or(0.0);
                let r = stem.get(2 * i + 1).copied().unwrap_or(0.0);
                let mid = (l + r) * std::f32::consts::FRAC_1_SQRT_2;
                let side = (l - r) * 0.5;
                let (a, b, c) = (strip.a.advance(), strip.b.advance(), strip.c.advance());
                let out_l = a * mid + c * side;
                let out_r = b * mid - c * side;
                self.block[2 * i] = out_l;
                self.block[2 * i + 1] = out_r;
                peak[0] = peak[0].max(out_l.abs());
                peak[1] = peak[1].max(out_r.abs());
            }
            strip.peak = peak;
            for (n, &node) in strip.nodes.iter().enumerate() {
                let src = if n == 0 { &self.block } else { &self.silence };
                self.engine.graph.inject_audio(node, src);
            }
        }

        let master_gain = if self.master.mute {
            0.0
        } else {
            self.master
                .gain_automation
                .as_ref()
                .map_or(self.master.gain, |curve| curve.value_at(seconds))
                .max(0.0)
        };
        let master_pan = self
            .master
            .pan_automation
            .as_ref()
            .map_or(self.master.pan, |curve| curve.value_at(seconds));
        let (bal_l, bal_r) = AudioEngine::stereo_balance_gains(master_pan);
        if ramp == 0 {
            self.engine.master_out[0].snap(master_gain * bal_l);
            self.engine.master_out[1].snap(master_gain * bal_r);
        } else {
            self.engine.set_master_output_gain(master_gain * bal_l, master_gain * bal_r);
        }

        self.engine.process(out);
        for strip in &mut self.strips {
            if let Some(stage) = strip.chain.and_then(|fx| Self::strip_stage(&mut self.engine, fx)) {
                strip.peak = stage.peak;
            }
        }
        self.measure_buses();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ramp_reaches_target_in_exactly_its_length() {
        let mut ramp = Ramp::new(1.0);
        ramp.set_target(0.0, 4);
        let values: Vec<f32> = (0..6).map(|_| ramp.advance()).collect();
        assert_eq!(values, vec![0.75, 0.5, 0.25, 0.0, 0.0, 0.0]);
    }

    #[test]
    fn ramp_retarget_continues_from_the_current_value() {
        let mut ramp = Ramp::new(0.0);
        ramp.set_target(1.0, 10);
        for _ in 0..5 {
            ramp.advance();
        }
        ramp.set_target(0.0, 10);
        let first = ramp.advance();
        assert!((first - 0.45).abs() < 1e-6, "got {first}");
    }

    #[test]
    fn solo_defeat_stays_audible_and_mute_always_wins() {
        let plain = StripParams::default();
        let soloed = StripParams { solo: true, ..StripParams::default() };
        let defeat = StripParams { solo_defeat: true, ..StripParams::default() };
        let muted_defeat = StripParams { solo_defeat: true, mute: true, ..StripParams::default() };
        let muted_solo = StripParams { solo: true, mute: true, ..StripParams::default() };

        assert!(strip_audible(&plain, false));
        assert!(!strip_audible(&plain, true));
        assert!(strip_audible(&soloed, true));
        assert!(strip_audible(&defeat, true));
        assert!(!strip_audible(&muted_defeat, true));
        assert!(!strip_audible(&muted_solo, true));
    }
}

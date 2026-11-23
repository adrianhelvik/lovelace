//! Modulators on the values of an effect.
//!
//! In the song text, `lpf(800hz ~ lfo(1/4) * 2oct, 0.3)` is a low-pass
//! filter whose cutoff swings two octaves each way around 800 Hz, once per
//! quarter note. The value before the `~` is the base. Each `~ source *
//! amount` after it adds a moving source:
//!
//! - `lfo(rate, shape, phase:, free:)` repeats a wave.
//! - `random(rate, smooth:, seed:)` picks a new value every step and holds it.
//! - `steps(rate, [values])` plays up to sixteen values in turn.
//! - `follow(track, attack:, release:)` follows the level of a track or a bus.
//!
//! [`ModulatedEffect`] wraps the effect. Every [`MOD_STEP`] frames it works
//! out each value from its base and its sources, and sets it on the effect
//! through [`Processor::set_param`].
//!
//! The amount is in the value's own terms (see [`Scale`]): octaves for a
//! frequency, decibels for a level, and percent of the value's range for the
//! rest. The result stays inside the value's range.
//!
//! An LFO that restarts with the song, a random source and a step sequence
//! read their position from the song's time, so a render, a bounce and live
//! playback give the same values at the same moment, and a new mixer of the
//! same song plays on from the same point.

use std::f64::consts::TAU;

use super::graph::{downcastable, state_source, ProcessContext, Processor, ProcessingRate};
use super::modulation::{process_in_steps, MOD_STEP};
use super::BufferPool;

/// How fast a source runs: a rate in Hz, or one cycle per a number of beats
/// of the song's tempo.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Rate {
    Hertz(f64),
    Beats(f64),
}

impl Rate {
    /// Cycles since the start of the song at `seconds` and `beats`.
    fn cycles(self, seconds: f64, beats: f64) -> f64 {
        match self {
            Rate::Hertz(hz) => seconds * hz.max(0.0),
            Rate::Beats(length) => beats / length.max(1e-6),
        }
    }

    /// Cycles in `frames` frames at `tempo`.
    fn cycles_in(self, frames: usize, sample_rate: f64, tempo: f64) -> f64 {
        let seconds = frames as f64 / sample_rate.max(1.0);
        match self {
            Rate::Hertz(hz) => seconds * hz.max(0.0),
            Rate::Beats(length) => seconds * tempo.max(1.0) / 60.0 / length.max(1e-6),
        }
    }

    /// How long one cycle lasts at `tempo`, in seconds.
    fn period(self, tempo: f64) -> f64 {
        match self {
            Rate::Hertz(hz) => 1.0 / hz.max(1e-6),
            Rate::Beats(length) => length * 60.0 / tempo.max(1.0),
        }
    }
}

/// The wave of an LFO.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wave {
    Sine,
    Triangle,
    Square,
    SawUp,
    SawDown,
}

impl Wave {
    pub const ALL: [Wave; 5] = [Wave::Sine, Wave::Triangle, Wave::Square, Wave::SawUp, Wave::SawDown];

    /// The wave a song text names: `"sine"`, `"triangle"`, `"square"`,
    /// `"saw up"` (or `"saw"`) and `"saw down"`.
    pub fn from_name(name: &str) -> Option<Self> {
        match name.trim().to_lowercase().as_str() {
            "sine" => Some(Wave::Sine),
            "triangle" => Some(Wave::Triangle),
            "square" => Some(Wave::Square),
            "saw up" | "saw" => Some(Wave::SawUp),
            "saw down" => Some(Wave::SawDown),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Wave::Sine => "sine",
            Wave::Triangle => "triangle",
            Wave::Square => "square",
            Wave::SawUp => "saw up",
            Wave::SawDown => "saw down",
        }
    }

    /// The wave's value, from -1 to 1, at `phase` cycles. Every wave starts
    /// at 0 and moves up, except the square, which starts high, and the
    /// falling saw, which moves down.
    pub fn value_at(self, phase: f64) -> f64 {
        let p = phase.rem_euclid(1.0);
        match self {
            Wave::Sine => (p * TAU).sin(),
            Wave::Triangle => {
                if p < 0.25 {
                    4.0 * p
                } else if p < 0.75 {
                    2.0 - 4.0 * p
                } else {
                    4.0 * p - 4.0
                }
            }
            Wave::Square => {
                if p < 0.5 {
                    1.0
                } else {
                    -1.0
                }
            }
            Wave::SawUp => 2.0 * (p + 0.5).rem_euclid(1.0) - 1.0,
            Wave::SawDown => 1.0 - 2.0 * (p + 0.5).rem_euclid(1.0),
        }
    }
}

/// Most values a step sequence holds.
pub const MAX_STEPS: usize = 16;

/// A moving source, as the song text writes it.
#[derive(Debug, Clone, PartialEq)]
pub enum Source {
    /// A repeating wave, from -1 to 1. `phase` moves the start of the wave,
    /// in cycles. With `free`, the wave runs from when the mix starts to
    /// play. Without it, its position follows from the song's position.
    Lfo { rate: Rate, wave: Wave, phase: f64, free: bool },
    /// A new value from -1 to 1 at every cycle of `rate`. The value glides to
    /// the next one over `smooth` seconds. `seed` picks the values: the same
    /// seed gives the same values on every render.
    Random { rate: Rate, smooth: f64, seed: u64 },
    /// `values`, from -1 to 1, one per cycle of `rate`, in turn.
    Steps { rate: Rate, values: Vec<f64> },
    /// The level of a track or a bus, from 0 (silence, or below -48 dB) to 1
    /// (full scale). It rises in `attack` seconds and falls in `release`.
    Follow { target: String, attack: f64, release: f64 },
}

/// The level a follower reads as 0, in dB. Full scale reads as 1.
pub const FOLLOW_FLOOR_DB: f64 = -48.0;

/// One value from -1 to 1 for step `step` of seed `seed`, the same on
/// every run.
fn random_value(seed: u64, step: i64) -> f64 {
    let mut x = (step as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ seed.wrapping_mul(0xD1B5_4A32_D192_ED03);
    x ^= x >> 31;
    x = x.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x ^= x >> 29;
    x = x.wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^= x >> 32;
    (x >> 11) as f64 / (1u64 << 53) as f64 * 2.0 - 1.0
}

impl Source {
    /// The value of a source that keeps no state, at `seconds` and `beats`
    /// into the song, at `tempo`. `None` for a free LFO and a follower.
    pub fn value_at(&self, seconds: f64, beats: f64, tempo: f64) -> Option<f64> {
        match self {
            Source::Lfo { rate, wave, phase, free: false } => Some(wave.value_at(rate.cycles(seconds, beats) + phase)),
            Source::Lfo { free: true, .. } | Source::Follow { .. } => None,
            Source::Random { rate, smooth, seed } => {
                let cycles = rate.cycles(seconds, beats);
                let step = cycles.floor();
                let now = random_value(*seed, step as i64);
                if *smooth <= 0.0 {
                    return Some(now);
                }
                let before = random_value(*seed, step as i64 - 1);
                let since = (cycles - step) * rate.period(tempo);
                let t = (since / smooth).min(1.0);
                // A smooth step, so the glide starts and ends without a corner.
                let t = t * t * (3.0 - 2.0 * t);
                Some(before + (now - before) * t)
            }
            Source::Steps { rate, values } => {
                if values.is_empty() {
                    return Some(0.0);
                }
                let step = rate.cycles(seconds, beats).floor() as i64;
                Some(values[step.rem_euclid(values.len() as i64) as usize].clamp(-1.0, 1.0))
            }
        }
    }

    /// Whether the source can take a negative value. A follower cannot.
    pub fn is_bipolar(&self) -> bool {
        !matches!(self, Source::Follow { .. })
    }
}

/// How an amount moves a value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scale {
    /// A frequency. The amount is in octaves.
    Octaves,
    /// A level in dB. The amount is in dB.
    Decibels,
    /// Anything else. The amount is a percent of the value's range.
    Range,
}

impl Scale {
    /// The unit an amount of this scale is written in: `oct`, `db` or `%`.
    pub fn unit(self) -> &'static str {
        match self {
            Scale::Octaves => "oct",
            Scale::Decibels => "db",
            Scale::Range => "%",
        }
    }
}

/// The range a value stays in, and how an amount moves it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ValueRange {
    pub min: f64,
    pub max: f64,
    pub scale: Scale,
}

impl ValueRange {
    /// `base` moved by `offset`, in the terms of [`Scale`] (octaves, dB or
    /// percent), inside the range.
    pub fn apply(&self, base: f64, offset: f64) -> f64 {
        let value = match self.scale {
            Scale::Octaves => base * 2f64.powf(offset),
            Scale::Decibels => base + offset,
            Scale::Range => base + offset / 100.0 * (self.max - self.min),
        };
        value.clamp(self.min.min(self.max), self.max.max(self.min))
    }
}

/// The value a modulated value plays at, written by the audio thread at
/// every step and read by a host to show it. It neither locks nor
/// allocates.
#[derive(Debug, Clone, Default)]
pub struct ValueMeter(std::sync::Arc<std::sync::atomic::AtomicU32>);

impl ValueMeter {
    pub fn set(&self, value: f64) {
        self.0.store((value as f32).to_bits(), std::sync::atomic::Ordering::Relaxed);
    }

    pub fn get(&self) -> f32 {
        f32::from_bits(self.0.load(std::sync::atomic::Ordering::Relaxed))
    }
}

/// The base of a modulated value: a number, or a curve over the song.
pub enum Base {
    Fixed(f64),
    /// A `line { … }` or `curve(…) { … }` envelope, read at the song's time,
    /// and what turns its values into the value's own terms, such as a
    /// curve of gains into decibels.
    Curve(Box<dyn Processor>, fn(f64) -> f64),
}

impl Base {
    fn value_at(&self, seconds: f64) -> f64 {
        match self {
            Base::Fixed(v) => *v,
            Base::Curve(curve, convert) => convert(super::modulation::curve_value(curve.as_ref(), seconds).unwrap_or(0.0)),
        }
    }

    fn try_clone(&self) -> Option<Self> {
        Some(match self {
            Base::Fixed(v) => Base::Fixed(*v),
            Base::Curve(curve, convert) => Base::Curve(curve.clone_processor()?, *convert),
        })
    }
}

/// One value of the effect that sources move.
pub struct Target {
    /// The effect's name for the value, see [`Processor::set_param`].
    pub param: String,
    pub range: ValueRange,
    pub base: Base,
    /// `(source, amount)`: an index into the effect's sources, and the amount
    /// in the terms of the range's [`Scale`].
    pub amounts: Vec<(usize, f64)>,
    /// Converts the value to what [`Processor::set_param`] takes, such as a
    /// level in dB to a gain.
    pub to_param: fn(f64) -> f64,
}

/// The time a value takes to glide to a new base, and a new modulator to
/// fade in: 20 ms.
const GLIDE_SECONDS: f64 = 0.02;
/// The time constant of the smoothing on each value, so a square wave or a
/// jump of a step sequence moves a value without a click: 1 ms.
const SMOOTH_SECONDS: f64 = 0.001;

/// The running state of one target.
#[derive(Debug, Clone, Copy, Default)]
struct TargetState {
    /// The base a glide started from, and how far the glide is, 0 to 1.
    glide_from: f64,
    glide: f64,
    /// The offset the value had at the last step, in the scale's terms.
    offset: f64,
    /// The value set on the effect at the last step, for a host to show.
    value: f64,
    started: bool,
}

/// The running state of one source.
#[derive(Debug, Clone, Default)]
struct SourceState {
    /// A free LFO's position, in cycles.
    phase: f64,
    /// A follower's envelope, as a linear level.
    envelope: f64,
    /// The audio a follower hears this block, as `lanes` lanes.
    heard: Vec<f32>,
    lanes: usize,
    /// The source's value at the last step.
    value: f64,
}

/// An effect with modulated values. See the module documentation.
pub struct ModulatedEffect {
    inner: Box<dyn Processor>,
    sources: Vec<Source>,
    targets: Vec<Target>,
    source_state: Vec<SourceState>,
    target_state: Vec<TargetState>,
    /// How far the modulators have faded in, 0 to 1. A modulator added while
    /// the song plays starts at 0, see [`Processor::copy_state_from`].
    depth: f64,
    /// One per target, see [`Processor::value_meters`].
    meters: Vec<ValueMeter>,
    pool: BufferPool,
}

impl ModulatedEffect {
    pub fn new(inner: Box<dyn Processor>, sources: Vec<Source>, targets: Vec<Target>) -> Self {
        let source_state = sources
            .iter()
            .map(|s| SourceState {
                phase: match s {
                    Source::Lfo { phase, .. } => *phase,
                    _ => 0.0,
                },
                ..Default::default()
            })
            .collect();
        let target_state = vec![TargetState::default(); targets.len()];
        let meters = vec![ValueMeter::default(); targets.len()];
        Self { inner, sources, targets, source_state, target_state, depth: 1.0, meters, pool: BufferPool::new(0, 0) }
    }

    pub fn inner(&self) -> &dyn Processor {
        self.inner.as_ref()
    }

    pub fn sources(&self) -> &[Source] {
        &self.sources
    }

    pub fn targets(&self) -> &[Target] {
        &self.targets
    }

    /// The value each target was set to at the last step: `(name, value)`.
    pub fn current_values(&self) -> impl Iterator<Item = (&str, f64)> + '_ {
        self.targets.iter().zip(&self.target_state).map(|(t, s)| (t.param.as_str(), s.value))
    }

    /// Work out every value at frame `frame` of the block and set it on
    /// `inner`. `n` frames pass until the next step.
    #[allow(clippy::too_many_arguments)]
    fn step(
        inner: &mut dyn Processor,
        sources: &[Source],
        targets: &[Target],
        source_state: &mut [SourceState],
        target_state: &mut [TargetState],
        meters: &[ValueMeter],
        depth: &mut f64,
        ctx: &ProcessContext,
        frame: usize,
        n: usize,
    ) {
        let sr = ctx.sample_rate.max(1.0);
        let at = ctx.time_samples + frame as u64;
        let seconds = at as f64 / sr;
        let beats = ctx.beats_at(at);
        for (source, state) in sources.iter().zip(source_state.iter_mut()) {
            state.value = match source {
                Source::Lfo { rate, wave, free: true, .. } => {
                    let v = wave.value_at(state.phase);
                    state.phase = (state.phase + rate.cycles_in(n, sr, ctx.tempo)).rem_euclid(1.0);
                    v
                }
                Source::Follow { attack, release, .. } => {
                    let lanes = state.lanes.max(1);
                    let frames = state.heard.len() / lanes;
                    let (up, down) = (follow_coefficient(*attack, sr), follow_coefficient(*release, sr));
                    for i in frame..(frame + n).min(frames) {
                        let level = (0..lanes).map(|l| state.heard[l * frames + i].abs()).fold(0.0f32, f32::max) as f64;
                        let k = if level > state.envelope { up } else { down };
                        state.envelope += (level - state.envelope) * k;
                    }
                    let db = 20.0 * state.envelope.max(1e-9).log10();
                    (1.0 - db / FOLLOW_FLOOR_DB).clamp(0.0, 1.0)
                }
                other => other.value_at(seconds, beats, ctx.tempo).unwrap_or(0.0),
            };
        }
        let glide_step = n as f64 / (GLIDE_SECONDS * sr);
        let smooth = 1.0 - (-(n as f64) / (SMOOTH_SECONDS * sr)).exp();
        for ((target, state), meter) in targets.iter().zip(target_state.iter_mut()).zip(meters) {
            let offset: f64 = target.amounts.iter().map(|&(s, amount)| source_state[s].value * amount).sum::<f64>() * *depth;
            let base = target.base.value_at(seconds);
            if !state.started {
                state.started = true;
                state.offset = offset;
                state.glide = 1.0;
            }
            state.offset += (offset - state.offset) * smooth;
            let base = if state.glide < 1.0 {
                state.glide = (state.glide + glide_step).min(1.0);
                state.glide_from + (base - state.glide_from) * state.glide
            } else {
                base
            };
            let value = target.range.apply(base, state.offset);
            state.value = value;
            meter.set(value);
            inner.set_param(&target.param, (target.to_param)(value) as f32);
        }
        if *depth < 1.0 {
            *depth = (*depth + glide_step).min(1.0);
        }
    }

    fn set_base(&mut self, index: usize, value: f64, glide: bool) {
        let seconds = 0.0;
        let state = &mut self.target_state[index];
        if glide && state.started {
            state.glide_from = if state.glide < 1.0 {
                state.glide_from + (self.targets[index].base.value_at(seconds) - state.glide_from) * state.glide
            } else {
                self.targets[index].base.value_at(seconds)
            };
            state.glide = 0.0;
        }
        self.targets[index].base = Base::Fixed(value);
    }
}

/// The share of the way a follower moves to a new level in one frame, for a
/// rise or fall in `seconds`.
fn follow_coefficient(seconds: f64, sample_rate: f64) -> f64 {
    1.0 - (-1.0 / (seconds.max(1e-5) * sample_rate)).exp()
}

impl Processor for ModulatedEffect {
    downcastable!();

    fn process(&mut self, ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
        let Self { inner, sources, targets, source_state, target_state, depth, meters, pool } = self;
        let channels = ctx.channels.max(1);
        let frames = output.len() / channels;
        process_in_steps(inner.as_mut(), pool, ctx, inputs, output, |inner, frame| {
            let n = MOD_STEP.min(frames - frame);
            Self::step(inner, sources, targets, source_state, target_state, meters, depth, ctx, frame, n);
        });
        for state in source_state.iter_mut() {
            state.heard.clear();
        }
    }

    fn hear(&mut self, index: usize, lanes: &[&[f32]]) {
        let Some(state) = self
            .sources
            .iter()
            .zip(self.source_state.iter_mut())
            .filter(|(s, _)| matches!(s, Source::Follow { .. }))
            .nth(index)
            .map(|(_, state)| state)
        else {
            return;
        };
        state.heard.clear();
        state.lanes = lanes.len();
        for lane in lanes {
            state.heard.extend_from_slice(lane);
        }
    }

    fn prepare(&mut self, sample_rate: f64, max_frames: usize) {
        for state in &mut self.source_state {
            // A follower hears at most eight lanes, see `stereo::split_lanes`.
            let room = 8 * max_frames;
            if state.heard.capacity() < room {
                state.heard.reserve(room - state.heard.len());
            }
        }
        self.inner.prepare(sample_rate, max_frames);
    }

    /// The effect, its followers' envelopes and its free LFOs take over the
    /// state of `other`'s. When `other` is the same effect without
    /// modulators, the modulators fade in.
    fn copy_state_from(&mut self, other: &dyn Processor) -> bool {
        let Some(old) = state_source::<Self>(other) else {
            self.depth = 0.0;
            return self.inner.copy_state_from(other);
        };
        for (i, source) in self.sources.iter().enumerate() {
            let Some(j) = old.sources.iter().position(|s| same_source(s, source)) else { continue };
            let (from, to) = (&old.source_state[j], &mut self.source_state[i]);
            to.phase = from.phase;
            to.envelope = from.envelope;
            to.value = from.value;
        }
        for (i, target) in self.targets.iter().enumerate() {
            let Some(j) = old.targets.iter().position(|t| t.param == target.param) else { continue };
            let from = old.target_state[j];
            let to = &mut self.target_state[i];
            to.offset = from.offset;
            to.started = from.started;
            to.value = from.value;
            // A new base glides from the old one.
            to.glide_from = old.targets[j].base.value_at(0.0);
            to.glide = if from.started { 0.0 } else { 1.0 };
        }
        self.depth = old.depth;
        self.inner.copy_state_from(old.inner.as_ref())
    }

    /// A value this effect moved and `new` does not starts in `new` where
    /// this effect left it, and glides to `new`'s own value.
    fn hand_values_to(&self, new: &mut dyn Processor) {
        if state_source::<Self>(new).is_some() {
            return;
        }
        for (target, state) in self.targets.iter().zip(&self.target_state) {
            let Base::Fixed(base) = target.base else { continue };
            if !state.started {
                continue;
            }
            new.set_param(&target.param, (target.to_param)(state.value) as f32);
            new.glide_param(&target.param, (target.to_param)(base) as f32);
        }
    }

    fn value_meters(&self) -> Vec<(String, ValueMeter)> {
        self.targets.iter().zip(&self.meters).map(|(t, m)| (t.param.clone(), m.clone())).collect()
    }

    fn heard(&self) -> Vec<String> {
        self.sources
            .iter()
            .filter_map(|s| match s {
                Source::Follow { target, .. } => Some(target.clone()),
                _ => None,
            })
            .collect()
    }

    fn wrapped(&self) -> Option<&dyn Processor> {
        Some(self.inner.as_ref())
    }

    fn wrapped_mut(&mut self) -> Option<&mut dyn Processor> {
        Some(self.inner.as_mut())
    }

    fn set_param(&mut self, name: &str, value: f32) {
        match self.targets.iter().position(|t| t.param == name) {
            Some(i) => self.set_base(i, value as f64, false),
            None => self.inner.set_param(name, value),
        }
    }

    fn glide_param(&mut self, name: &str, value: f32) {
        match self.targets.iter().position(|t| t.param == name) {
            Some(i) => self.set_base(i, value as f64, true),
            None => self.inner.glide_param(name, value),
        }
    }

    fn reset(&mut self) {
        self.inner.reset();
        for (source, state) in self.sources.iter().zip(&mut self.source_state) {
            state.phase = match source {
                Source::Lfo { phase, .. } => *phase,
                _ => 0.0,
            };
            state.envelope = 0.0;
        }
        for state in &mut self.target_state {
            *state = TargetState::default();
        }
    }

    fn holds_sound(&self) -> bool {
        self.inner.holds_sound()
    }

    fn takes_input(&self) -> bool {
        self.inner.takes_input()
    }

    fn rate(&self) -> ProcessingRate {
        self.inner.rate()
    }

    fn latency(&self, sample_rate: f64) -> usize {
        self.inner.latency(sample_rate)
    }

    /// The wrapped effect's name, so a hand-over pairs it with the same
    /// effect without modulators.
    fn debug_name(&self) -> &'static str {
        self.inner.debug_name()
    }

    fn follows_envelope(&self) -> bool {
        self.inner.follows_envelope()
    }

    fn gain_reduction_meters(&self) -> Vec<super::meter::GainReductionMeter> {
        self.inner.gain_reduction_meters()
    }

    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        let targets = self
            .targets
            .iter()
            .map(|t| {
                Some(Target {
                    param: t.param.clone(),
                    range: t.range,
                    base: t.base.try_clone()?,
                    amounts: t.amounts.clone(),
                    to_param: t.to_param,
                })
            })
            .collect::<Option<Vec<_>>>()?;
        Some(Box::new(Self::new(self.inner.clone_processor()?, self.sources.clone(), targets)))
    }
}

/// Whether two sources are the same one for a hand-over: the same kind,
/// following the same track.
fn same_source(a: &Source, b: &Source) -> bool {
    match (a, b) {
        (Source::Follow { target: x, .. }, Source::Follow { target: y, .. }) => x == y,
        _ => std::mem::discriminant(a) == std::mem::discriminant(b),
    }
}

/// A value of an effect that a modulator can move.
#[derive(Debug, Clone, Copy)]
pub struct EffectValue {
    /// The effect's name for the value, see [`Processor::set_param`].
    pub param: &'static str,
    pub range: ValueRange,
    /// Converts the value to what [`Processor::set_param`] takes.
    pub to_param: fn(f64) -> f64,
}

/// Where a value sits in the call of an effect, after its named arguments
/// have gone to their slots.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place<'a> {
    /// Argument `n`.
    Arg(usize),
    /// A value of the record in argument `n`, such as `freq` in the band
    /// `bell1: { freq: 350hz }` of an `equalizer`.
    Field(usize, &'a str),
    /// Element `i` of the array in argument `n`, such as one threshold of a
    /// `multiband`.
    Element(usize, usize),
}

fn same(v: f64) -> f64 {
    v
}

fn db_to_gain(db: f64) -> f64 {
    10f64.powf(db / 20.0)
}

const fn value(param: &'static str, min: f64, max: f64, scale: Scale) -> EffectValue {
    EffectValue { param, range: ValueRange { min, max, scale }, to_param: same }
}

const fn hz(param: &'static str, min: f64, max: f64) -> EffectValue {
    value(param, min, max, Scale::Octaves)
}

const fn db(param: &'static str, min: f64, max: f64) -> EffectValue {
    value(param, min, max, Scale::Decibels)
}

const fn part(param: &'static str, min: f64, max: f64) -> EffectValue {
    value(param, min, max, Scale::Range)
}

/// The value of `native` at `place` that a modulator can move, or `None`
/// for a value that cannot move while the effect plays, such as a filter's
/// slope. The ranges are those of the DAW's effect catalogue, so a value
/// moves over the range its control shows.
pub fn effect_value(native: &str, place: Place) -> Option<EffectValue> {
    use Place::{Arg, Element, Field};
    Some(match (native, place) {
        ("lpf", Arg(0)) => hz("freq", 20.0, 18000.0),
        ("hpf", Arg(0)) => hz("freq", 20.0, 8000.0),
        ("lpf" | "hpf", Arg(1)) => part("res", 0.0, 1.0),
        ("bpf", Arg(0)) => hz("freq", 50.0, 16000.0),
        ("bpf", Arg(1)) => part("q", 0.1, 20.0),
        ("ladder", Arg(0)) => hz("freq", 50.0, 16000.0),
        ("ladder", Arg(1)) => part("res", 0.0, 1.0),
        ("compress" | "compressor", Arg(0)) => db("threshold", -60.0, 0.0),
        ("compress" | "compressor", Arg(1)) => part("ratio", 1.0, 20.0),
        ("compress" | "compressor", Arg(2)) => part("attack", 0.001, 0.5),
        ("compress" | "compressor", Arg(3)) => part("release", 0.01, 1.0),
        ("compress" | "compressor", Arg(4)) => db("makeup", 0.0, 24.0),
        ("compress" | "compressor", Arg(5)) => db("knee", 0.0, 24.0),
        // The detector's high-pass starts at 0, where it is off, so it
        // moves by a share of its range rather than by octaves.
        ("compress" | "compressor", Arg(8)) => part("detector_hpf", 0.0, 500.0),
        ("compress" | "compressor", Arg(9)) => part("mix", 0.0, 1.0),
        ("multiband", Element(0, i)) => {
            let (param, min, max) = [("crossover_0", 40.0, 500.0), ("crossover_1", 300.0, 5000.0), ("crossover_2", 2000.0, 16000.0)].get(i).copied()?;
            hz(param, min, max)
        }
        ("multiband", Element(1, i)) => db(["threshold_0", "threshold_1", "threshold_2", "threshold_3"].get(i).copied()?, -60.0, 0.0),
        ("multiband", Arg(2)) => part("ratio", 1.0, 10.0),
        ("multiband", Arg(3)) => part("attack", 0.001, 0.2),
        ("multiband", Arg(4)) => part("release", 0.01, 1.0),
        ("multiband", Arg(5)) => db("makeup", 0.0, 12.0),
        ("multiband", Arg(6)) => db("knee", 0.0, 24.0),
        ("limit", Arg(0)) => db("ceiling", -12.0, 0.0),
        ("limit", Arg(1)) => part("release", 0.01, 1.0),
        ("clip", Arg(0)) => db("ceiling", -36.0, 0.0),
        ("clip", Arg(1)) => part("softness", 0.0, 1.0),
        ("gate", Arg(0)) => db("threshold", -80.0, 0.0),
        ("gate", Arg(1)) => part("attack", 0.0001, 0.2),
        ("gate", Arg(2)) => part("release", 0.001, 1.0),
        ("transient", Arg(0)) => part("attack", -1.0, 2.0),
        ("transient", Arg(1)) => part("sustain", -1.0, 2.0),
        ("transient", Arg(2)) => part("mix", 0.0, 1.0),
        ("width", Arg(0)) => part("amount", 0.0, 4.0),
        ("mono_below", Arg(0)) => hz("freq", 20.0, 500.0),
        ("fader", Arg(0)) => EffectValue { to_param: db_to_gain, ..db("level", -24.0, 24.0) },
        ("equalizer", Field(band, field)) => return equalizer_value(band, field),
        ("eq", Arg(0)) => hz("low_shelf_freq", 30.0, 1000.0),
        ("eq", Arg(1)) => db("low_shelf_gain", -24.0, 24.0),
        ("eq", Arg(2)) => hz("high_shelf_freq", 1000.0, 16000.0),
        ("eq", Arg(3)) => db("high_shelf_gain", -24.0, 24.0),
        ("eq_peak", Arg(0)) => hz("peak_freq", 30.0, 16000.0),
        ("eq_peak", Arg(1)) => db("peak_gain", -24.0, 24.0),
        ("eq_peak", Arg(2)) => part("peak_q", 0.3, 10.0),
        ("tilt", Arg(0)) => db("amount", -24.0, 24.0),
        ("tilt", Arg(1)) => hz("pivot", 60.0, 12000.0),
        ("tilt", Arg(2)) => part("mix", 0.0, 1.0),
        ("drive", Arg(0)) => part("amount", 0.0, 1.0),
        ("drive", Arg(1)) => part("mix", 0.0, 1.0),
        ("saturate", Arg(0)) => part("amount", 0.0, 1.0),
        ("exciter", Arg(0)) => part("amount", 0.0, 1.0),
        ("exciter", Arg(1)) => hz("freq", 500.0, 12000.0),
        ("exciter", Arg(2)) => part("mix", 0.0, 1.0),
        ("wavefold", Arg(0)) => part("amount", 0.0, 10.0),
        ("wavefold", Arg(1)) => part("symmetry", -1.0, 1.0),
        ("wavefold", Arg(2)) => part("mix", 0.0, 1.0),
        ("bitcrush", Arg(0)) => part("bits", 1.0, 16.0),
        ("bitcrush", Arg(1)) => part("reduction", 1.0, 32.0),
        ("chorus", Arg(0)) => hz("rate", 0.1, 8.0),
        ("chorus", Arg(1)) => part("depth", 0.0, 15.0),
        ("chorus", Arg(2)) => part("mix", 0.0, 1.0),
        ("doubler", Arg(0)) => part("time", 0.005, 0.08),
        ("doubler", Arg(1)) => part("depth", 0.0, 0.02),
        ("doubler", Arg(2)) => hz("rate", 0.05, 3.0),
        ("doubler", Arg(3)) => part("mix", 0.0, 1.0),
        ("tremolo", Arg(0)) => hz("rate", 0.1, 20.0),
        ("tremolo", Arg(1)) => part("depth", 0.0, 1.0),
        ("tremolo", Arg(2)) => part("mix", 0.0, 1.0),
        ("vibrato", Arg(0)) => hz("rate", 0.05, 12.0),
        ("vibrato", Arg(1)) => part("depth", 0.0, 0.01),
        ("vibrato", Arg(2)) => part("mix", 0.0, 1.0),
        ("flanger", Arg(0)) => hz("rate", 0.05, 5.0),
        ("flanger", Arg(1)) => part("depth", 0.0, 1.0),
        ("flanger", Arg(2)) => part("feedback", 0.0, 0.95),
        ("phaser", Arg(0)) => hz("rate", 0.05, 5.0),
        ("phaser", Arg(1)) => part("depth", 0.0, 1.0),
        ("delay", Arg(0)) => part("time", 0.02, 1.5),
        ("delay", Arg(1)) => part("feedback", 0.0, 0.95),
        ("delay", Arg(2)) => part("mix", 0.0, 1.0),
        ("reverb", Arg(0)) => part("size", 0.0, 1.0),
        ("reverb", Arg(1)) => part("damping", 0.0, 1.0),
        ("reverb", Arg(2)) => part("mix", 0.0, 1.0),
        _ => return None,
    })
}

/// Whether `native` is an effect with values a modulator can move.
pub fn takes_modulators(native: &str) -> bool {
    matches!(
        native,
        "lpf" | "hpf" | "bpf" | "ladder" | "compress" | "compressor" | "multiband" | "limit" | "clip" | "gate"
            | "transient" | "width" | "mono_below" | "fader" | "equalizer" | "eq" | "eq_peak" | "tilt" | "drive"
            | "saturate" | "exciter" | "wavefold" | "bitcrush" | "chorus" | "doubler" | "tremolo" | "vibrato"
            | "flanger" | "phaser" | "delay" | "reverb"
    )
}

/// A value of a band of `equalizer(…)`. `band` is the band's slot, from
/// `low_cut` (0) to `high_cut` (6).
fn equalizer_value(band: usize, field: &str) -> Option<EffectValue> {
    const NAMES: [[&str; 4]; 7] = [
        ["low_cut_freq", "low_cut_res", "", ""],
        ["low_shelf_freq", "", "low_shelf_gain", "low_shelf_q"],
        ["bell1_freq", "", "bell1_gain", "bell1_q"],
        ["bell2_freq", "", "bell2_gain", "bell2_q"],
        ["bell3_freq", "", "bell3_gain", "bell3_q"],
        ["high_shelf_freq", "", "high_shelf_gain", "high_shelf_q"],
        ["high_cut_freq", "high_cut_res", "", ""],
    ];
    let names = NAMES.get(band)?;
    let shelf = band == 1 || band == 5;
    let (param, v) = match field {
        "freq" => (names[0], hz("", 20.0, 20000.0)),
        "res" => (names[1], part("", 0.0, 1.0)),
        "gain" => (names[2], db("", -24.0, 24.0)),
        "q" if shelf => (names[3], part("", 0.1, 1.0)),
        "q" => (names[3], part("", 0.1, 18.0)),
        _ => return None,
    };
    (!param.is_empty()).then_some(EffectValue { param, ..v })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Records the last value set for "freq".
    struct Probe(std::sync::Arc<std::sync::Mutex<Vec<f32>>>);

    impl Processor for Probe {
        fn process(&mut self, _ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
            output.copy_from_slice(&inputs[0][..output.len()]);
        }
        fn set_param(&mut self, name: &str, value: f32) {
            if name == "freq" {
                self.0.lock().unwrap().push(value);
            }
        }
        fn reset(&mut self) {}
    }

    /// The values a 800 Hz cutoff with `source` at `amount` octaves takes
    /// over `seconds`, one per step, at `tempo` with `tempo_map`.
    fn values(source: Source, amount: f64, seconds: f64, tempo: f64, tempo_map: &[(u64, f64)]) -> Vec<f32> {
        let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let target = Target {
            param: "freq".into(),
            range: ValueRange { min: 20.0, max: 18000.0, scale: Scale::Octaves },
            base: Base::Fixed(800.0),
            amounts: vec![(0, amount)],
            to_param: |v| v,
        };
        let mut effect = ModulatedEffect::new(Box::new(Probe(seen.clone())), vec![source], vec![target]);
        let mut pool = BufferPool::new(256, 2);
        let input = vec![0.0f32; 512];
        let mut output = vec![0.0f32; 512];
        let blocks = (seconds * 44100.0 / 256.0) as u64;
        for b in 0..blocks {
            let ctx = ProcessContext {
                sample_rate: 44100.0,
                block_size: 256,
                channels: 2,
                buffers: &mut pool,
                time_samples: b * 256,
                tempo,
                time_sig: (4, 4),
                tempo_map,
                mod_sources: None,
            };
            effect.process(&ctx, &[&input], &mut output);
        }
        let v = seen.lock().unwrap().clone();
        v
    }

    fn rising_crossings(values: &[f32], level: f32) -> usize {
        values.windows(2).filter(|w| w[0] < level && w[1] >= level).count()
    }

    #[test]
    fn every_effect_with_a_value_to_move_is_in_the_list_of_effects_that_take_modulators() {
        for native in [
            "lpf", "hpf", "bpf", "ladder", "compress", "compressor", "multiband", "limit", "clip", "gate", "transient",
            "width", "mono_below", "fader", "equalizer", "eq", "eq_peak", "tilt", "drive", "saturate", "exciter",
            "wavefold", "bitcrush", "chorus", "doubler", "tremolo", "vibrato", "flanger", "phaser", "delay", "reverb",
        ] {
            let has_value = (0..12).any(|i| effect_value(native, Place::Arg(i)).is_some())
                || effect_value(native, Place::Field(2, "freq")).is_some()
                || effect_value(native, Place::Element(1, 0)).is_some();
            assert!(has_value, "{native}");
            assert!(takes_modulators(native), "{native}");
        }
        assert!(!takes_modulators("saw"));
    }

    #[test]
    fn a_2hz_lfo_crosses_its_base_twice_a_second_and_reaches_an_octave_each_way() {
        let lfo = Source::Lfo { rate: Rate::Hertz(2.0), wave: Wave::Sine, phase: 0.0, free: false };
        let v = values(lfo, 1.0, 4.0, 120.0, &[]);
        let (lo, hi) = v.iter().fold((f32::MAX, f32::MIN), |(a, b), &x| (a.min(x), b.max(x)));
        assert!((lo - 400.0).abs() < 2.0 && (hi - 1600.0).abs() < 8.0, "{lo} {hi}");
        // The wave starts on its base and rises, so it crosses the base
        // upward once a cycle after the first: seven times in four seconds.
        assert_eq!(rising_crossings(&v, 800.0), 7);
    }
}

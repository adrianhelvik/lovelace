//! Modulation system for Lovelace.
//!
//! Provides LFO, envelope, and modulated parameter wrappers for
//! real-time parameter modulation (wobble bass, etc.).

use std::collections::HashMap;
use std::f64::consts::PI;

use super::graph::{Processor, ProcessContext, ProcessingRate};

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
}

impl ModulatedProcessor {
    pub fn new(inner: Box<dyn Processor>) -> Self {
        Self {
            inner,
            param_mods: HashMap::new(),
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
    fn process(&mut self, ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
        // The inner processor runs once per block, so apply each modulated
        // parameter once using the most recent modulation sample in this block.
        if let Some(mod_sources) = ctx.mod_sources {
            let sample_idx = output.len().saturating_sub(1);
            for (param_name, mod_param) in &self.param_mods {
                if let Some(mod_buffer) = mod_sources.get(&mod_param.source) {
                    let mod_value = mod_buffer.get(sample_idx).copied().unwrap_or(0.0) as f64;
                    let value = mod_param.base + mod_value * mod_param.depth;
                    self.inner.set_param(param_name, value as f32);
                }
            }
        }

        // Process the inner processor
        self.inner.process(ctx, inputs, output);
    }

    fn set_param(&mut self, name: &str, value: f32) {
        // Update base value if this is a modulated param
        if let Some(mod_param) = self.param_mods.get_mut(name) {
            mod_param.base = value as f64;
        } else {
            self.inner.set_param(name, value);
        }
    }

    fn reset(&mut self) {
        self.inner.reset();
    }

    fn rate(&self) -> ProcessingRate {
        self.inner.rate()
    }

    fn debug_name(&self) -> &'static str {
        "ModulatedProcessor"
    }

    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        let inner = self.inner.clone_processor()?;
        let mut cloned = ModulatedProcessor::new(inner);
        cloned.param_mods = self.param_mods.clone();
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
    elapsed_samples: u64,
}

impl Ramp {
    pub fn new(from: f64, to: f64, over: RampDuration) -> Self {
        Self {
            from,
            to,
            over,
            elapsed_samples: 0,
        }
    }
}

impl Processor for Ramp {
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
            let t = (self.elapsed_samples as f64 / over_samples).clamp(0.0, 1.0);
            let value = (self.from + span * t) as f32;
            let base = frame_idx * channels;
            for ch in 0..channels {
                output[base + ch] = value;
            }
            self.elapsed_samples = self.elapsed_samples.saturating_add(1);
        }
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
        Some(Box::new(Ramp::new(self.from, self.to, self.over)))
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
    ) {
        for (name, processor) in &mut self.processors {
            let buffer = self.sources.get_mut(name).unwrap();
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
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::BufferPool;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};

    fn make_ctx(sample_rate: f64, block_size: usize) -> ProcessContext<'static> {
        let buffers = Box::leak(Box::new(BufferPool::new(block_size, 4)));
        ProcessContext {
            sample_rate,
            block_size,
            channels: 1,
            buffers,
            time_samples: 0,
            tempo: 120.0,
            time_sig: (4, 4),
            mod_sources: None,
        }
    }

    #[test]
    fn test_lfo_sine_range() {
        let ctx = make_ctx(44100.0, 256);
        let mut lfo = Lfo::new(1.0, LfoShape::Sine);
        let mut output = vec![0.0f32; 256];

        lfo.process(&ctx, &[], &mut output);

        for sample in &output {
            assert!(*sample >= -1.0 && *sample <= 1.0);
        }
    }

    #[test]
    fn test_lfo_triangle_range() {
        let ctx = make_ctx(44100.0, 256);
        let mut lfo = Lfo::new(1.0, LfoShape::Triangle);
        let mut output = vec![0.0f32; 256];

        lfo.process(&ctx, &[], &mut output);

        for sample in &output {
            assert!(*sample >= -1.0 && *sample <= 1.0);
        }
    }

    #[test]
    fn test_lfo_square_values() {
        let ctx = make_ctx(44100.0, 44100); // 1 second at 1Hz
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
        registry.process(44100.0, 256, &mut buffers, 0, 120.0, (4, 4));

        let buffer = registry.get_buffer("lfo").unwrap();
        assert_eq!(buffer.len(), 256);

        // Check that values are in range
        for sample in buffer {
            assert!(*sample >= -1.0 && *sample <= 1.0);
        }
    }

    #[test]
    fn test_step_sequencer_output_range() {
        let ctx = make_ctx(44100.0, 4410); // 100ms (tempo already 120.0)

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
        let ctx = make_ctx(44100.0, 44100); // 1 second, tempo = 120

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
        let ctx = make_ctx(44100.0, 44100); // 1 second, tempo = 120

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
    fn test_modulated_processor_updates_params_once_per_block() {
        let block_size = 64usize;
        let buffers = Box::leak(Box::new(BufferPool::new(block_size, 4)));

        let mut mod_sources = HashMap::new();
        let mut lfo = vec![0.0f32; block_size];
        lfo[block_size - 1] = 1.0;
        mod_sources.insert("lfo".to_string(), lfo);

        let ctx = ProcessContext {
            sample_rate: 44100.0,
            block_size,
            channels: 1,
            buffers,
            time_samples: 0,
            tempo: 120.0,
            time_sig: (4, 4),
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
            1,
            "modulated parameter should be set once per block"
        );
        let last_cutoff = f32::from_bits(last_cutoff_bits.load(Ordering::SeqCst));
        assert!(
            (last_cutoff - 1500.0).abs() < 1e-3,
            "expected cutoff of 1500Hz from final LFO sample, got {}",
            last_cutoff
        );
        assert_eq!(input, output, "inner processor should still process audio");
    }
}

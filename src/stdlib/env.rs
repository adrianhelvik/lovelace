//! Envelope generators.
//!
//! ADSR, AR, and LFO for modulation.

use std::f64::consts::PI;

use crate::audio::graph::{Processor, ProcessContext, ProcessingRate};

/// Envelope curve shape.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EnvCurve {
    /// Linear interpolation.
    #[default]
    Linear,
    /// Exponential curve (fast start, slow end for attack; fast start for decay/release).
    Exponential,
    /// Logarithmic curve (slow start, fast end for attack; slow start for decay/release).
    Logarithmic,
    /// Step (sample-and-hold): the value HOLDS at the earlier breakpoint until
    /// the next breakpoint's time, then jumps. No interpolation between points.
    Step,
}

impl EnvCurve {
    pub fn from_str(s: &str) -> Self {
        match s.to_lowercase().as_str() {
            "exp" | "exponential" => EnvCurve::Exponential,
            "log" | "logarithmic" => EnvCurve::Logarithmic,
            "step" | "hold" => EnvCurve::Step,
            _ => EnvCurve::Linear,
        }
    }
}

/// Envelope stage.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EnvStage {
    Idle,
    Attack,
    Decay,
    Sustain,
    Release,
}

/// ADSR envelope generator.
pub struct Adsr {
    attack: f64,  // seconds
    decay: f64,   // seconds
    sustain: f64, // level (0-1)
    release: f64, // seconds
    stage: EnvStage,
    level: f64,
    sample_rate: f64,
    gate: bool,
    /// Curve shape for attack stage.
    attack_curve: EnvCurve,
    /// Curve shape for decay stage.
    decay_curve: EnvCurve,
    /// Curve shape for release stage.
    release_curve: EnvCurve,
    /// Progress through current stage (0.0 to 1.0).
    stage_progress: f64,
    /// Level at stage start (for decay/release calculations).
    stage_start_level: f64,
}

impl Adsr {
    pub fn new(attack: f64, decay: f64, sustain: f64, release: f64) -> Self {
        Self {
            attack: attack.max(0.001),
            decay: decay.max(0.001),
            sustain: sustain.clamp(0.0, 1.0),
            release: release.max(0.001),
            stage: EnvStage::Idle,
            level: 0.0,
            sample_rate: 44100.0,
            gate: false,
            attack_curve: EnvCurve::Linear,
            decay_curve: EnvCurve::Linear,
            release_curve: EnvCurve::Linear,
            stage_progress: 0.0,
            stage_start_level: 0.0,
        }
    }

    /// Create an ADSR with specified curves.
    pub fn with_curves(
        attack: f64,
        decay: f64,
        sustain: f64,
        release: f64,
        attack_curve: EnvCurve,
        decay_curve: EnvCurve,
        release_curve: EnvCurve,
    ) -> Self {
        Self {
            attack_curve,
            decay_curve,
            release_curve,
            ..Self::new(attack, decay, sustain, release)
        }
    }

    /// Set all curves to the same type.
    pub fn with_curve(mut self, curve: EnvCurve) -> Self {
        self.attack_curve = curve;
        self.decay_curve = curve;
        self.release_curve = curve;
        self
    }

    /// Trigger the envelope.
    pub fn trigger(&mut self) {
        self.stage = EnvStage::Attack;
        self.stage_progress = 0.0;
        self.stage_start_level = self.level;
        self.gate = true;
    }

    /// Release the envelope.
    pub fn release(&mut self) {
        if self.stage != EnvStage::Idle {
            self.stage = EnvStage::Release;
            self.stage_progress = 0.0;
            self.stage_start_level = self.level;
        }
        self.gate = false;
    }

    /// Check if envelope is idle (finished).
    pub fn is_idle(&self) -> bool {
        self.stage == EnvStage::Idle
    }

    /// Get current level.
    pub fn level(&self) -> f64 {
        self.level
    }

    /// Apply curve shaping to a linear 0-1 progress value.
    /// For attack: maps progress to output level (0 -> 0, 1 -> 1)
    /// For decay/release: maps progress to remaining amount (0 -> 1, 1 -> 0)
    fn apply_curve(progress: f64, curve: EnvCurve, is_attack: bool) -> f64 {
        let t = progress.clamp(0.0, 1.0);
        match curve {
            EnvCurve::Linear => {
                if is_attack { t } else { 1.0 - t }
            }
            EnvCurve::Exponential => {
                // Exponential curves feel more natural for audio
                // Attack: fast start, slow approach to 1.0
                // Decay/Release: fast initial drop, slow tail
                const TAU: f64 = 5.0; // Time constant factor
                if is_attack {
                    // 1 - e^(-t * tau) normalized
                    1.0 - (-t * TAU).exp()
                } else {
                    // e^(-t * tau) for decay/release
                    (-t * TAU).exp()
                }
            }
            EnvCurve::Logarithmic => {
                // Opposite of exponential
                // Attack: slow start, fast approach to 1.0
                // Decay/Release: slow initial drop, fast tail
                const TAU: f64 = 5.0;
                if is_attack {
                    // Logarithmic attack
                    let scaled = t * (TAU.exp() - 1.0) + 1.0;
                    scaled.ln() / TAU
                } else {
                    // Logarithmic decay/release
                    let scaled = (1.0 - t) * (TAU.exp() - 1.0) + 1.0;
                    scaled.ln() / TAU
                }
            }
            EnvCurve::Step => {
                // Sample-and-hold: hold the starting level for the whole stage,
                // jumping only when the stage completes. Attack returns the
                // level-fraction (held at 0); decay/release returns the
                // remaining amount (held at 1.0 = no movement). The stage-end
                // logic in `process` snaps to the target level on completion.
                if is_attack { 0.0 } else { 1.0 }
            }
        }
    }
}

impl Processor for Adsr {
    fn process(&mut self, ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
        self.sample_rate = ctx.sample_rate;

        // Check for gate input
        let gate_input = inputs.first().copied();
        let channels = ctx.channels.max(1);
        let frames = output.len() / channels;

        for frame_idx in 0..frames {
            let base = frame_idx * channels;
            // Gate input is downmixed: any channel > 0.5 triggers gate
            if let Some(gate) = gate_input {
                let mut gate_val = 0.0;
                for ch in 0..channels {
                    gate_val += gate.get(base + ch).copied().unwrap_or(0.0);
                }
                gate_val /= channels as f32;
                let gate_on = gate_val > 0.5;
                if gate_on && !self.gate {
                    self.trigger();
                } else if !gate_on && self.gate {
                    self.release();
                }
            }

            match self.stage {
                EnvStage::Idle => {
                    self.level = 0.0;
                }
                EnvStage::Attack => {
                    // Advance progress through attack stage
                    let rate = 1.0 / (self.attack * self.sample_rate);
                    self.stage_progress += rate;

                    if self.stage_progress >= 1.0 {
                        self.level = 1.0;
                        self.stage = EnvStage::Decay;
                        self.stage_progress = 0.0;
                        self.stage_start_level = 1.0;
                    } else {
                        // Apply curve from start level to 1.0
                        let curve_val = Self::apply_curve(self.stage_progress, self.attack_curve, true);
                        self.level = self.stage_start_level + (1.0 - self.stage_start_level) * curve_val;
                    }
                }
                EnvStage::Decay => {
                    // Advance progress through decay stage
                    let rate = 1.0 / (self.decay * self.sample_rate);
                    self.stage_progress += rate;

                    if self.stage_progress >= 1.0 {
                        self.level = self.sustain;
                        self.stage = EnvStage::Sustain;
                    } else {
                        // Apply curve from 1.0 to sustain
                        let curve_val = Self::apply_curve(self.stage_progress, self.decay_curve, false);
                        self.level = self.sustain + (1.0 - self.sustain) * curve_val;
                    }
                }
                EnvStage::Sustain => {
                    self.level = self.sustain;
                }
                EnvStage::Release => {
                    // Advance progress through release stage
                    let rate = 1.0 / (self.release * self.sample_rate);
                    self.stage_progress += rate;

                    if self.stage_progress >= 1.0 {
                        self.level = 0.0;
                        self.stage = EnvStage::Idle;
                    } else {
                        // Apply curve from start level to 0.0
                        let curve_val = Self::apply_curve(self.stage_progress, self.release_curve, false);
                        self.level = self.stage_start_level * curve_val;
                    }
                }
            }

            let wet = self.level as f32;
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
            "attack" | "a" => self.attack = (value as f64).max(0.001),
            "decay" | "d" => self.decay = (value as f64).max(0.001),
            "sustain" | "s" => self.sustain = (value as f64).clamp(0.0, 1.0),
            "release" | "r" => self.release = (value as f64).max(0.001),
            "gate" => {
                if value > 0.5 && !self.gate {
                    self.trigger();
                } else if value <= 0.5 && self.gate {
                    self.release();
                }
            }
            "curve" => {
                // Set all curves based on value: 0=linear, 1=exp, 2=log
                let curve = match value as i32 {
                    1 => EnvCurve::Exponential,
                    2 => EnvCurve::Logarithmic,
                    _ => EnvCurve::Linear,
                };
                self.attack_curve = curve;
                self.decay_curve = curve;
                self.release_curve = curve;
            }
            "attack_curve" => {
                self.attack_curve = match value as i32 {
                    1 => EnvCurve::Exponential,
                    2 => EnvCurve::Logarithmic,
                    _ => EnvCurve::Linear,
                };
            }
            "decay_curve" => {
                self.decay_curve = match value as i32 {
                    1 => EnvCurve::Exponential,
                    2 => EnvCurve::Logarithmic,
                    _ => EnvCurve::Linear,
                };
            }
            "release_curve" => {
                self.release_curve = match value as i32 {
                    1 => EnvCurve::Exponential,
                    2 => EnvCurve::Logarithmic,
                    _ => EnvCurve::Linear,
                };
            }
            _ => {}
        }
    }

    fn reset(&mut self) {
        self.stage = EnvStage::Idle;
        self.level = 0.0;
        self.gate = false;
        self.stage_progress = 0.0;
        self.stage_start_level = 0.0;
    }

    fn rate(&self) -> ProcessingRate {
        ProcessingRate::Control
    }

    fn debug_name(&self) -> &'static str {
        "Adsr"
    }

    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        Some(Box::new(Adsr::with_curves(
            self.attack,
            self.decay,
            self.sustain,
            self.release,
            self.attack_curve,
            self.decay_curve,
            self.release_curve,
        )))
    }
}

/// Simple attack-release envelope.
pub struct Ar {
    attack: f64,
    release: f64,
    level: f64,
    stage: EnvStage,
    sample_rate: f64,
    gate: bool,
}

impl Ar {
    pub fn new(attack: f64, release: f64) -> Self {
        Self {
            attack: attack.max(0.001),
            release: release.max(0.001),
            level: 0.0,
            stage: EnvStage::Idle,
            sample_rate: 44100.0,
            gate: false,
        }
    }

    pub fn trigger(&mut self) {
        self.stage = EnvStage::Attack;
        self.gate = true;
    }

    pub fn release(&mut self) {
        if self.stage != EnvStage::Idle {
            self.stage = EnvStage::Release;
        }
        self.gate = false;
    }

    pub fn is_idle(&self) -> bool {
        self.stage == EnvStage::Idle
    }
}

impl Processor for Ar {
    fn process(&mut self, ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
        self.sample_rate = ctx.sample_rate;

        let gate_input = inputs.first().map(|i| *i);
        let channels = ctx.channels.max(1);
        let frames = output.len() / channels;

        for frame_idx in 0..frames {
            let base = frame_idx * channels;
            if let Some(gate) = gate_input {
                let mut gate_val = 0.0;
                for ch in 0..channels {
                    gate_val += gate.get(base + ch).copied().unwrap_or(0.0);
                }
                gate_val /= channels as f32;
                let gate_on = gate_val > 0.5;
                if gate_on && !self.gate {
                    self.trigger();
                } else if !gate_on && self.gate {
                    self.release();
                }
            }

            match self.stage {
                EnvStage::Idle => {
                    self.level = 0.0;
                }
                EnvStage::Attack => {
                    let rate = 1.0 / (self.attack * self.sample_rate);
                    self.level += rate;
                    if self.level >= 1.0 {
                        self.level = 1.0;
                    }
                }
                EnvStage::Release | EnvStage::Decay | EnvStage::Sustain => {
                    let rate = self.level / (self.release * self.sample_rate);
                    self.level -= rate;
                    if self.level <= 0.001 {
                        self.level = 0.0;
                        self.stage = EnvStage::Idle;
                    }
                }
            }

            let wet = self.level as f32;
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
            "attack" | "a" => self.attack = (value as f64).max(0.001),
            "release" | "r" => self.release = (value as f64).max(0.001),
            "gate" => {
                if value > 0.5 && !self.gate {
                    self.trigger();
                } else if value <= 0.5 && self.gate {
                    self.release();
                }
            }
            _ => {}
        }
    }

    fn reset(&mut self) {
        self.stage = EnvStage::Idle;
        self.level = 0.0;
        self.gate = false;
    }

    fn rate(&self) -> ProcessingRate {
        ProcessingRate::Control
    }

    fn debug_name(&self) -> &'static str {
        "Ar"
    }

    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        Some(Box::new(Ar::new(self.attack, self.release)))
    }
}

/// LFO waveform shape.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LfoShape {
    Sine,
    Triangle,
    Saw,
    Square,
    SampleHold,
}

/// Low-frequency oscillator.
pub struct Lfo {
    freq: f64,
    shape: LfoShape,
    phase: f64,
    // For sample & hold
    sh_value: f64,
    sh_state: u64,
}

impl Lfo {
    pub fn new(freq: f64, shape: LfoShape) -> Self {
        Self {
            freq,
            shape,
            phase: 0.0,
            sh_value: 0.0,
            sh_state: 12345,
        }
    }

    pub fn sine(freq: f64) -> Self {
        Self::new(freq, LfoShape::Sine)
    }

    pub fn triangle(freq: f64) -> Self {
        Self::new(freq, LfoShape::Triangle)
    }

    pub fn saw(freq: f64) -> Self {
        Self::new(freq, LfoShape::Saw)
    }

    pub fn square(freq: f64) -> Self {
        Self::new(freq, LfoShape::Square)
    }

    pub fn sample_hold(freq: f64) -> Self {
        Self::new(freq, LfoShape::SampleHold)
    }
}

impl Processor for Lfo {
    fn process(&mut self, ctx: &ProcessContext, _inputs: &[&[f32]], output: &mut [f32]) {
        let phase_inc = self.freq / ctx.sample_rate;
        let channels = ctx.channels.max(1);
        let frames = output.len() / channels;

        for frame_idx in 0..frames {
            self.phase += phase_inc;
            if self.phase >= 1.0 {
                self.phase -= 1.0;

                // Update sample & hold on cycle
                if self.shape == LfoShape::SampleHold {
                    self.sh_state ^= self.sh_state << 13;
                    self.sh_state ^= self.sh_state >> 7;
                    self.sh_state ^= self.sh_state << 17;
                    self.sh_value = (self.sh_state as f64 / u64::MAX as f64) * 2.0 - 1.0;
                }
            }

            let out = match self.shape {
                LfoShape::Sine => (self.phase * 2.0 * PI).sin(),
                LfoShape::Triangle => {
                    if self.phase < 0.5 {
                        4.0 * self.phase - 1.0
                    } else {
                        3.0 - 4.0 * self.phase
                    }
                }
                LfoShape::Saw => 2.0 * self.phase - 1.0,
                LfoShape::Square => if self.phase < 0.5 { 1.0 } else { -1.0 },
                LfoShape::SampleHold => self.sh_value,
            };

            let wet = out as f32;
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
            "freq" | "frequency" | "rate" => {
                self.freq = (value as f64).max(0.001);
            }
            "shape" => {
                self.shape = match value as i32 {
                    0 => LfoShape::Sine,
                    1 => LfoShape::Triangle,
                    2 => LfoShape::Saw,
                    3 => LfoShape::Square,
                    _ => LfoShape::SampleHold,
                };
            }
            _ => {}
        }
    }

    fn reset(&mut self) {
        self.phase = 0.0;
        self.sh_value = 0.0;
    }

    fn rate(&self) -> ProcessingRate {
        ProcessingRate::Control
    }

    fn debug_name(&self) -> &'static str {
        "Lfo"
    }

    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        Some(Box::new(Lfo::new(self.freq, self.shape)))
    }
}

/// Line envelope: piecewise linear interpolation between breakpoints.
///
/// Each breakpoint is `(time_seconds, value)`. The envelope outputs the
/// linearly interpolated value at the current position.
pub struct LineEnvelope {
    points: Vec<(f64, f64)>,
    sample_rate: f64,
    position: u64,
}

impl LineEnvelope {
    pub fn new(points: Vec<(f64, f64)>) -> Self {
        let mut sorted = points;
        sorted.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
        Self {
            points: sorted,
            sample_rate: 44100.0,
            position: 0,
        }
    }

    /// Read-only access to the (time_seconds, value) breakpoints — used by
    /// `|> volume(line { … })` to evaluate the curve at each note's onset
    /// time outside the audio loop (the bug PL-000019 fix).
    pub fn points(&self) -> &[(f64, f64)] {
        &self.points
    }

    /// Public version of `interpolate` so callers outside the audio loop
    /// (e.g. the volume pattern transform) can read the curve value at
    /// arbitrary time without sample-rate dependence.
    pub fn value_at(&self, time_seconds: f64) -> f64 {
        self.interpolate(time_seconds)
    }

    fn interpolate(&self, time: f64) -> f64 {
        if self.points.is_empty() {
            return 0.0;
        }
        if self.points.len() == 1 {
            return self.points[0].1;
        }
        // Before first point
        if time <= self.points[0].0 {
            return self.points[0].1;
        }
        // After last point
        if time >= self.points.last().unwrap().0 {
            return self.points.last().unwrap().1;
        }
        // Find segment
        for i in 0..self.points.len() - 1 {
            let (t0, v0) = self.points[i];
            let (t1, v1) = self.points[i + 1];
            if time >= t0 && time < t1 {
                let t = if (t1 - t0).abs() < 1e-12 { 0.0 } else { (time - t0) / (t1 - t0) };
                return v0 + (v1 - v0) * t;
            }
        }
        self.points.last().unwrap().1
    }
}

impl Processor for LineEnvelope {
    fn process(&mut self, ctx: &ProcessContext, _inputs: &[&[f32]], output: &mut [f32]) {
        self.sample_rate = ctx.sample_rate;
        let channels = ctx.channels.max(1);
        let frames = output.len() / channels;
        for frame_idx in 0..frames {
            let time = self.position as f64 / self.sample_rate;
            let wet = self.interpolate(time) as f32;
            self.position += 1;
            let base = frame_idx * channels;
            for ch in 0..channels {
                output[base + ch] = wet;
            }
        }
    }

    fn takes_input(&self) -> bool {
        false
    }

    fn set_param(&mut self, _name: &str, _value: f32) {}

    fn reset(&mut self) {
        self.position = 0;
    }

    fn rate(&self) -> ProcessingRate {
        ProcessingRate::Control
    }

    fn debug_name(&self) -> &'static str {
        "LineEnvelope"
    }

    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        Some(Box::new(LineEnvelope::new(self.points.clone())))
    }

    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }
}

/// Curve envelope: interpolation with a shaping curve between breakpoints.
#[derive(Clone)]
pub struct CurveEnvelope {
    points: Vec<(f64, f64)>,
    easing: EnvCurve,
    sample_rate: f64,
    position: u64,
}

impl CurveEnvelope {
    pub fn new(points: Vec<(f64, f64)>, easing: EnvCurve) -> Self {
        let mut sorted = points;
        sorted.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
        Self {
            points: sorted,
            easing,
            sample_rate: 44100.0,
            position: 0,
        }
    }

    /// Read-only access to the (time_seconds, value) breakpoints — mirrors
    /// `LineEnvelope::points()`. Used by the pattern-transform branches in
    /// dispatch.rs (`volume` / `pan` / `transpose` / `swing` / `quantize`)
    /// so a `curve { … }` envelope can be evaluated at each event's onset
    /// time, same as `line { … }`. Without this accessor a `|> volume(curve
    /// (exponential) { … })` would silently fall back to 1.0.
    pub fn points(&self) -> &[(f64, f64)] {
        &self.points
    }

    /// Public version of `interpolate` for callers outside the audio loop
    /// (the pattern transforms — mirrors `LineEnvelope::value_at`). Uses
    /// the same eased interpolation `process()` does internally.
    pub fn value_at(&self, time_seconds: f64) -> f64 {
        self.interpolate(time_seconds)
    }

    /// Breakpoints that trace this curve when they are joined with straight
    /// lines, for a reader that only knows straight lines.
    ///
    /// A linear curve gives its own points. A step gives two points at the
    /// time of each jump. Any other easing is sampled every `resolution`
    /// seconds inside each segment.
    pub fn straight_line_points(&self, resolution: f64) -> Vec<(f64, f64)> {
        if self.easing == EnvCurve::Linear || self.points.len() < 2 {
            return self.points.clone();
        }
        let mut traced = vec![self.points[0]];
        for pair in self.points.windows(2) {
            let (t0, v0) = pair[0];
            let (t1, v1) = pair[1];
            if self.easing == EnvCurve::Step {
                traced.push((t1, v0));
            } else if resolution > 0.0 {
                let pieces = ((t1 - t0) / resolution).ceil().clamp(1.0, 10_000.0) as usize;
                for piece in 1..pieces {
                    let time = t0 + (t1 - t0) * piece as f64 / pieces as f64;
                    traced.push((time, self.interpolate(time)));
                }
            }
            traced.push((t1, v1));
        }
        traced
    }

    fn interpolate(&self, time: f64) -> f64 {
        if self.points.is_empty() {
            return 0.0;
        }
        if self.points.len() == 1 {
            return self.points[0].1;
        }
        if time <= self.points[0].0 {
            return self.points[0].1;
        }
        if time >= self.points.last().unwrap().0 {
            return self.points.last().unwrap().1;
        }
        for i in 0..self.points.len() - 1 {
            let (t0, v0) = self.points[i];
            let (t1, v1) = self.points[i + 1];
            if time >= t0 && time < t1 {
                // Step (sample-and-hold): the value HOLDS at the earlier
                // breakpoint for the whole segment, jumping to the next value
                // exactly at the next breakpoint's time. `time < t1` above means
                // we never reach `t1` here, so holding at `v0` gives the jump at
                // `t1` (handled by the `time >= last.0` / next-segment branches).
                if self.easing == EnvCurve::Step {
                    return v0;
                }
                let linear_t = if (t1 - t0).abs() < 1e-12 { 0.0 } else { (time - t0) / (t1 - t0) };
                let shaped_t = self.shape(linear_t, v1 >= v0);
                return v0 + (v1 - v0) * shaped_t;
            }
        }
        self.points.last().unwrap().1
    }

    fn shape(&self, t: f64, is_rising: bool) -> f64 {
        match self.easing {
            EnvCurve::Linear => t,
            EnvCurve::Exponential => {
                const TAU: f64 = 5.0;
                if is_rising {
                    (1.0 - (-t * TAU).exp()) / (1.0 - (-TAU).exp())
                } else {
                    ((t * TAU).exp() - 1.0) / (TAU.exp() - 1.0)
                }
            }
            EnvCurve::Logarithmic => {
                const TAU: f64 = 5.0;
                if is_rising {
                    let scaled = t * (TAU.exp() - 1.0) + 1.0;
                    scaled.ln() / TAU
                } else {
                    let scaled = (1.0 - t) * (TAU.exp() - 1.0) + 1.0;
                    1.0 - scaled.ln() / TAU
                }
            }
            // Step is short-circuited in `interpolate` (returns `v0` directly,
            // never reaching here), but handle it for exhaustiveness: a shaped
            // fraction of 0.0 holds the value at the earlier breakpoint.
            EnvCurve::Step => 0.0,
        }
    }
}

impl Processor for CurveEnvelope {
    fn process(&mut self, ctx: &ProcessContext, _inputs: &[&[f32]], output: &mut [f32]) {
        self.sample_rate = ctx.sample_rate;
        let channels = ctx.channels.max(1);
        let frames = output.len() / channels;
        for frame_idx in 0..frames {
            let time = self.position as f64 / self.sample_rate;
            let wet = self.interpolate(time) as f32;
            self.position += 1;
            let base = frame_idx * channels;
            for ch in 0..channels {
                output[base + ch] = wet;
            }
        }
    }

    fn takes_input(&self) -> bool {
        false
    }

    fn set_param(&mut self, _name: &str, _value: f32) {}

    fn reset(&mut self) {
        self.position = 0;
    }

    fn rate(&self) -> ProcessingRate {
        ProcessingRate::Control
    }

    fn debug_name(&self) -> &'static str {
        "CurveEnvelope"
    }

    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        Some(Box::new(CurveEnvelope::new(self.points.clone(), self.easing)))
    }

    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::BufferPool;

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
            tempo_map: &[],
            mod_sources: None,
        }
    }

    #[test]
    fn test_adsr_attack() {
        let ctx = make_ctx(44100.0, 4410); // 100ms
        let mut env = Adsr::new(0.1, 0.1, 0.5, 0.1);
        let mut output = vec![0.0f32; 4410];

        env.trigger();
        env.process(&ctx, &[], &mut output);

        // After 100ms attack, should be at or near 1.0
        assert!(output[4409] > 0.9);
    }

    #[test]
    fn test_curve_step_holds_then_jumps() {
        // Two breakpoints: t=0 -> 0.0, t=1.0s -> 1.0. Step easing must HOLD at
        // the earlier value (0.0) for the whole open interval [0, 1.0), then
        // jump to 1.0 exactly at t=1.0 — never the linear midpoint (0.5).
        let env = CurveEnvelope::new(vec![(0.0, 0.0), (1.0, 1.0)], EnvCurve::Step);

        // Strictly between breakpoints: held at the earlier value, NOT 0.5.
        assert_eq!(env.value_at(0.25), 0.0, "step holds at earlier value at 25%");
        assert_eq!(env.value_at(0.5), 0.0, "step holds at earlier value at midpoint (not 0.5 linear)");
        assert_eq!(env.value_at(0.999), 0.0, "step still held just before the next breakpoint");

        // At and after the next breakpoint: jumped to the later value.
        assert_eq!(env.value_at(1.0), 1.0, "step jumps exactly at the breakpoint time");
        assert_eq!(env.value_at(2.0), 1.0, "step holds the last value after the end");

        // At the very start it sits on the first value.
        assert_eq!(env.value_at(0.0), 0.0, "step starts on the first value");

        // Contrast: Linear at the midpoint interpolates to 0.5 — proving the
        // step branch genuinely changes behaviour and isn't a no-op.
        let lin = CurveEnvelope::new(vec![(0.0, 0.0), (1.0, 1.0)], EnvCurve::Linear);
        assert_eq!(lin.value_at(0.5), 0.5, "linear interpolates to the midpoint");
    }

    #[test]
    fn test_curve_step_multi_segment() {
        // Three breakpoints, each segment holds its own left value.
        let env = CurveEnvelope::new(
            vec![(0.0, 0.2), (1.0, 0.8), (2.0, 0.5)],
            EnvCurve::Step,
        );
        assert_eq!(env.value_at(0.5), 0.2, "first segment holds 0.2");
        assert_eq!(env.value_at(1.0), 0.8, "jumps to 0.8 at t=1.0");
        assert_eq!(env.value_at(1.5), 0.8, "second segment holds 0.8");
        assert_eq!(env.value_at(2.0), 0.5, "jumps to 0.5 at t=2.0");
    }

    #[test]
    fn shaped_envelopes_are_bounded_monotone_and_continuous_at_endpoints() {
        for easing in [EnvCurve::Linear, EnvCurve::Exponential, EnvCurve::Logarithmic] {
            for (from, to) in [(0.0, 1.0), (1.0, 0.0)] {
                let envelope = CurveEnvelope::new(vec![(0.0, from), (1.0, to)], easing);
                assert_eq!(envelope.value_at(0.0), from);
                assert_eq!(envelope.value_at(1.0), to);
                let mut previous = from;
                for sample in 1..=1000 {
                    let value = envelope.value_at(sample as f64 / 1000.0);
                    assert!((0.0..=1.0).contains(&value), "{easing:?}: overshoot {value}");
                    assert!((value - previous) * (to - from) >= 0.0,
                        "{easing:?}: envelope reverses direction");
                    previous = value;
                }
                assert!((envelope.value_at(0.000000001) - from).abs() < 0.000001);
                assert!((envelope.value_at(0.999999999) - to).abs() < 0.000001);
            }
        }
    }

    #[test]
    fn test_env_curve_from_str_step() {
        assert_eq!(EnvCurve::from_str("step"), EnvCurve::Step);
        assert_eq!(EnvCurve::from_str("hold"), EnvCurve::Step);
        assert_eq!(EnvCurve::from_str("STEP"), EnvCurve::Step);
        assert_eq!(EnvCurve::from_str("linear"), EnvCurve::Linear);
    }

    #[test]
    fn test_lfo_range() {
        let ctx = make_ctx(44100.0, 44100); // 1 second
        let mut lfo = Lfo::sine(1.0); // 1 Hz
        let mut output = vec![0.0f32; 44100];

        lfo.process(&ctx, &[], &mut output);

        let min = output.iter().cloned().fold(f32::INFINITY, f32::min);
        let max = output.iter().cloned().fold(f32::NEG_INFINITY, f32::max);

        assert!(min >= -1.0);
        assert!(max <= 1.0);
    }
}

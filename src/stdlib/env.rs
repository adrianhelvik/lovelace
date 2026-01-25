//! Envelope generators.
//!
//! ADSR, AR, and LFO for modulation.

use std::f64::consts::PI;

use crate::audio::graph::{Processor, ProcessContext, ProcessingRate};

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
        }
    }

    /// Trigger the envelope.
    pub fn trigger(&mut self) {
        self.stage = EnvStage::Attack;
        self.gate = true;
    }

    /// Release the envelope.
    pub fn release(&mut self) {
        if self.stage != EnvStage::Idle {
            self.stage = EnvStage::Release;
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
}

impl Processor for Adsr {
    fn process(&mut self, ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
        self.sample_rate = ctx.sample_rate;

        // Check for gate input
        let gate_input = inputs.first().map(|i| *i);

        for (i, sample) in output.iter_mut().enumerate() {
            // Check gate from input
            if let Some(gate) = gate_input.and_then(|g| g.get(i)) {
                let gate_on = *gate > 0.5;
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
                        self.stage = EnvStage::Decay;
                    }
                }
                EnvStage::Decay => {
                    let rate = (1.0 - self.sustain) / (self.decay * self.sample_rate);
                    self.level -= rate;
                    if self.level <= self.sustain {
                        self.level = self.sustain;
                        self.stage = EnvStage::Sustain;
                    }
                }
                EnvStage::Sustain => {
                    self.level = self.sustain;
                }
                EnvStage::Release => {
                    let rate = self.level / (self.release * self.sample_rate);
                    self.level -= rate;
                    if self.level <= 0.001 {
                        self.level = 0.0;
                        self.stage = EnvStage::Idle;
                    }
                }
            }

            *sample = self.level as f32;
        }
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

        for (i, sample) in output.iter_mut().enumerate() {
            if let Some(gate) = gate_input.and_then(|g| g.get(i)) {
                let gate_on = *gate > 0.5;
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
                        // AR stays at 1.0 until release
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

            *sample = self.level as f32;
        }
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

        for sample in output.iter_mut() {
            let prev_phase = self.phase;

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

            *sample = out as f32;
        }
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
            buffers,
            time_samples: 0,
            tempo: 120.0,
            time_sig: (4, 4),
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

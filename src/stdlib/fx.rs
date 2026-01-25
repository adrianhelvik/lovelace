//! Audio effects.
//!
//! Delay, reverb, compressor, drive, and chorus effects.

use std::f64::consts::PI;

use crate::audio::graph::{Processor, ProcessContext, ProcessingRate};

/// Simple delay effect.
pub struct Delay {
    buffer: Vec<f32>,
    write_pos: usize,
    delay_samples: usize,
    feedback: f64,
    mix: f64,
    sample_rate: f64,
}

impl Delay {
    /// Create a new delay with time in seconds.
    pub fn new(time: f64, feedback: f64, mix: f64) -> Self {
        // Allocate for up to 2 seconds
        let max_samples = 88200;
        let delay_samples = (time * 44100.0) as usize;

        Self {
            buffer: vec![0.0; max_samples],
            write_pos: 0,
            delay_samples: delay_samples.min(max_samples - 1),
            feedback: feedback.clamp(0.0, 0.99),
            mix: mix.clamp(0.0, 1.0),
            sample_rate: 44100.0,
        }
    }

    fn set_delay_time(&mut self, time: f64) {
        let max_samples = self.buffer.len() - 1;
        self.delay_samples = ((time * self.sample_rate) as usize).min(max_samples);
    }
}

impl Processor for Delay {
    fn process(&mut self, ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
        if self.sample_rate != ctx.sample_rate {
            self.sample_rate = ctx.sample_rate;
            // Recalculate delay time at new sample rate
        }

        let input = inputs.first().map(|i| *i).unwrap_or(&[]);

        for (i, sample) in output.iter_mut().enumerate() {
            let dry = input.get(i).copied().unwrap_or(0.0);

            // Read from delay buffer
            let read_pos = if self.write_pos >= self.delay_samples {
                self.write_pos - self.delay_samples
            } else {
                self.buffer.len() - self.delay_samples + self.write_pos
            };

            let delayed = self.buffer[read_pos];

            // Write to delay buffer with feedback
            self.buffer[self.write_pos] = dry + delayed * self.feedback as f32;

            // Advance write position
            self.write_pos = (self.write_pos + 1) % self.buffer.len();

            // Mix dry and wet
            *sample = dry * (1.0 - self.mix as f32) + delayed * self.mix as f32;
        }
    }

    fn set_param(&mut self, name: &str, value: f32) {
        match name {
            "time" | "delay" => self.set_delay_time(value as f64),
            "feedback" | "fb" => self.feedback = (value as f64).clamp(0.0, 0.99),
            "mix" | "wet" => self.mix = (value as f64).clamp(0.0, 1.0),
            _ => {}
        }
    }

    fn reset(&mut self) {
        self.buffer.fill(0.0);
        self.write_pos = 0;
    }
}

/// Simple reverb using Schroeder algorithm.
pub struct Reverb {
    // Comb filters
    comb_buffers: [Vec<f32>; 4],
    comb_write: [usize; 4],
    comb_feedback: f64,

    // Allpass filters
    ap_buffers: [Vec<f32>; 2],
    ap_write: [usize; 2],

    size: f64,
    damping: f64,
    mix: f64,
    sample_rate: f64,
}

impl Reverb {
    pub fn new(size: f64, damping: f64, mix: f64) -> Self {
        // Comb filter delay times (in samples at 44100 Hz)
        let comb_times = [1557, 1617, 1491, 1422];
        let ap_times = [225, 556];

        let scale = size.clamp(0.1, 2.0);

        Self {
            comb_buffers: [
                vec![0.0; (comb_times[0] as f64 * scale) as usize],
                vec![0.0; (comb_times[1] as f64 * scale) as usize],
                vec![0.0; (comb_times[2] as f64 * scale) as usize],
                vec![0.0; (comb_times[3] as f64 * scale) as usize],
            ],
            comb_write: [0; 4],
            comb_feedback: 0.84,

            ap_buffers: [
                vec![0.0; (ap_times[0] as f64 * scale) as usize],
                vec![0.0; (ap_times[1] as f64 * scale) as usize],
            ],
            ap_write: [0; 2],

            size,
            damping: damping.clamp(0.0, 1.0),
            mix: mix.clamp(0.0, 1.0),
            sample_rate: 44100.0,
        }
    }

    fn process_comb(&mut self, idx: usize, input: f32) -> f32 {
        let buf = &mut self.comb_buffers[idx];
        let write = &mut self.comb_write[idx];

        let output = buf[*write];
        let filtered = output * (1.0 - self.damping as f32) + input * self.damping as f32;
        buf[*write] = input + filtered * self.comb_feedback as f32;

        *write = (*write + 1) % buf.len();
        output
    }

    fn process_allpass(&mut self, idx: usize, input: f32) -> f32 {
        let buf = &mut self.ap_buffers[idx];
        let write = &mut self.ap_write[idx];

        let buffered = buf[*write];
        let output = -input + buffered;
        buf[*write] = input + buffered * 0.5;

        *write = (*write + 1) % buf.len();
        output
    }
}

impl Processor for Reverb {
    fn process(&mut self, ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
        self.sample_rate = ctx.sample_rate;

        let input = inputs.first().map(|i| *i).unwrap_or(&[]);

        for (i, sample) in output.iter_mut().enumerate() {
            let dry = input.get(i).copied().unwrap_or(0.0);

            // Sum comb filter outputs
            let mut wet = 0.0;
            for j in 0..4 {
                wet += self.process_comb(j, dry);
            }
            wet *= 0.25;

            // Chain allpass filters
            for j in 0..2 {
                wet = self.process_allpass(j, wet);
            }

            *sample = dry * (1.0 - self.mix as f32) + wet * self.mix as f32;
        }
    }

    fn set_param(&mut self, name: &str, value: f32) {
        match name {
            "size" | "room" => self.size = (value as f64).clamp(0.1, 2.0),
            "damping" | "damp" => self.damping = (value as f64).clamp(0.0, 1.0),
            "mix" | "wet" => self.mix = (value as f64).clamp(0.0, 1.0),
            _ => {}
        }
    }

    fn reset(&mut self) {
        for buf in &mut self.comb_buffers {
            buf.fill(0.0);
        }
        for buf in &mut self.ap_buffers {
            buf.fill(0.0);
        }
        self.comb_write = [0; 4];
        self.ap_write = [0; 2];
    }
}

/// Simple compressor.
pub struct Compressor {
    threshold: f64, // dB
    ratio: f64,
    attack: f64,    // seconds
    release: f64,   // seconds
    makeup: f64,    // dB
    envelope: f64,
    sample_rate: f64,
}

impl Compressor {
    pub fn new(threshold: f64, ratio: f64, attack: f64, release: f64) -> Self {
        Self {
            threshold,
            ratio: ratio.max(1.0),
            attack: attack.max(0.0001),
            release: release.max(0.001),
            makeup: 0.0,
            envelope: 0.0,
            sample_rate: 44100.0,
        }
    }

    fn db_to_linear(db: f64) -> f64 {
        10.0_f64.powf(db / 20.0)
    }

    fn linear_to_db(linear: f64) -> f64 {
        20.0 * linear.abs().max(1e-10).log10()
    }
}

impl Processor for Compressor {
    fn process(&mut self, ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
        self.sample_rate = ctx.sample_rate;

        let attack_coef = (-1.0 / (self.attack * self.sample_rate)).exp();
        let release_coef = (-1.0 / (self.release * self.sample_rate)).exp();

        let input = inputs.first().map(|i| *i).unwrap_or(&[]);

        for (i, sample) in output.iter_mut().enumerate() {
            let x = input.get(i).copied().unwrap_or(0.0) as f64;
            let x_abs = x.abs();

            // Envelope follower
            let coef = if x_abs > self.envelope {
                attack_coef
            } else {
                release_coef
            };
            self.envelope = coef * self.envelope + (1.0 - coef) * x_abs;

            // Convert to dB
            let env_db = Self::linear_to_db(self.envelope);

            // Calculate gain reduction
            let gain_db = if env_db > self.threshold {
                let over = env_db - self.threshold;
                self.threshold + over / self.ratio - env_db
            } else {
                0.0
            };

            // Apply gain
            let gain = Self::db_to_linear(gain_db + self.makeup);
            *sample = (x * gain) as f32;
        }
    }

    fn set_param(&mut self, name: &str, value: f32) {
        match name {
            "threshold" | "thresh" => self.threshold = value as f64,
            "ratio" => self.ratio = (value as f64).max(1.0),
            "attack" => self.attack = (value as f64).max(0.0001),
            "release" => self.release = (value as f64).max(0.001),
            "makeup" | "gain" => self.makeup = value as f64,
            _ => {}
        }
    }

    fn reset(&mut self) {
        self.envelope = 0.0;
    }
}

/// Soft clipping distortion.
pub struct Drive {
    amount: f64,
    mix: f64,
}

impl Drive {
    pub fn new(amount: f64) -> Self {
        Self {
            amount: amount.clamp(0.0, 10.0),
            mix: 1.0,
        }
    }
}

impl Processor for Drive {
    fn process(&mut self, _ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
        let input = inputs.first().map(|i| *i).unwrap_or(&[]);

        for (i, sample) in output.iter_mut().enumerate() {
            let dry = input.get(i).copied().unwrap_or(0.0);

            // Apply gain
            let gained = dry * (1.0 + self.amount as f32);

            // Soft clipping using tanh
            let wet = gained.tanh();

            // Mix
            *sample = dry * (1.0 - self.mix as f32) + wet * self.mix as f32;
        }
    }

    fn set_param(&mut self, name: &str, value: f32) {
        match name {
            "amount" | "drive" | "gain" => self.amount = (value as f64).clamp(0.0, 10.0),
            "mix" | "wet" => self.mix = (value as f64).clamp(0.0, 1.0),
            _ => {}
        }
    }

    fn reset(&mut self) {}
}

/// Simple chorus effect.
pub struct Chorus {
    buffer: Vec<f32>,
    write_pos: usize,
    rate: f64,      // Hz
    depth: f64,     // samples
    mix: f64,
    phase: f64,
    sample_rate: f64,
}

impl Chorus {
    pub fn new(rate: f64, depth: f64, mix: f64) -> Self {
        Self {
            buffer: vec![0.0; 4410], // ~100ms
            write_pos: 0,
            rate,
            depth: depth.clamp(0.0, 20.0),
            mix: mix.clamp(0.0, 1.0),
            phase: 0.0,
            sample_rate: 44100.0,
        }
    }

    fn read_interpolated(&self, delay: f64) -> f32 {
        let pos = if self.write_pos as f64 >= delay {
            self.write_pos as f64 - delay
        } else {
            self.buffer.len() as f64 - delay + self.write_pos as f64
        };

        let idx0 = pos as usize % self.buffer.len();
        let idx1 = (idx0 + 1) % self.buffer.len();
        let frac = pos - pos.floor();

        self.buffer[idx0] * (1.0 - frac) as f32 + self.buffer[idx1] * frac as f32
    }
}

impl Processor for Chorus {
    fn process(&mut self, ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
        self.sample_rate = ctx.sample_rate;
        let phase_inc = self.rate / self.sample_rate;

        let input = inputs.first().map(|i| *i).unwrap_or(&[]);

        for (i, sample) in output.iter_mut().enumerate() {
            let dry = input.get(i).copied().unwrap_or(0.0);

            // Write to buffer
            self.buffer[self.write_pos] = dry;
            self.write_pos = (self.write_pos + 1) % self.buffer.len();

            // Calculate modulated delay
            let lfo = (self.phase * 2.0 * PI).sin();
            let delay = 20.0 + self.depth * (1.0 + lfo) * 0.5;

            self.phase += phase_inc;
            if self.phase >= 1.0 {
                self.phase -= 1.0;
            }

            // Read with interpolation
            let wet = self.read_interpolated(delay);

            *sample = dry * (1.0 - self.mix as f32) + wet * self.mix as f32;
        }
    }

    fn set_param(&mut self, name: &str, value: f32) {
        match name {
            "rate" | "freq" => self.rate = (value as f64).clamp(0.1, 10.0),
            "depth" => self.depth = (value as f64).clamp(0.0, 20.0),
            "mix" | "wet" => self.mix = (value as f64).clamp(0.0, 1.0),
            _ => {}
        }
    }

    fn reset(&mut self) {
        self.buffer.fill(0.0);
        self.write_pos = 0;
        self.phase = 0.0;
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
    fn test_delay_passthrough() {
        let ctx = make_ctx(44100.0, 256);
        let mut delay = Delay::new(0.0, 0.0, 0.0); // No delay, no mix
        let input = vec![1.0f32; 256];
        let mut output = vec![0.0f32; 256];

        delay.process(&ctx, &[&input], &mut output);

        // With 0 mix, output should equal input
        assert!((output[0] - 1.0).abs() < 0.01);
    }

    #[test]
    fn test_drive_soft_clip() {
        let ctx = make_ctx(44100.0, 256);
        let mut drive = Drive::new(5.0);
        let input = vec![1.0f32; 256];
        let mut output = vec![0.0f32; 256];

        drive.process(&ctx, &[&input], &mut output);

        // Output should be clipped below input * gain
        assert!(output[0] < 6.0);
        assert!(output[0] > 0.9);
    }

    #[test]
    fn test_compressor_reduction() {
        let ctx = make_ctx(44100.0, 4410);
        let mut comp = Compressor::new(-20.0, 4.0, 0.01, 0.1);
        let input = vec![1.0f32; 4410]; // Well above -20dB threshold
        let mut output = vec![0.0f32; 4410];

        comp.process(&ctx, &[&input], &mut output);

        // Should compress the signal
        assert!(output[4409] < 1.0);
    }
}

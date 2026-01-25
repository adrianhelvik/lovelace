//! Oscillator implementations.
//!
//! Band-limited oscillators for audio synthesis.

use std::f64::consts::PI;

use crate::audio::graph::{Processor, ProcessContext, ProcessingRate};

/// Sawtooth oscillator.
pub struct Saw {
    phase: f64,
    freq: f64,
}

impl Saw {
    pub fn new(freq: f64) -> Self {
        Self { phase: 0.0, freq }
    }
}

impl Processor for Saw {
    fn process(&mut self, ctx: &ProcessContext, _inputs: &[&[f32]], output: &mut [f32]) {
        let phase_inc = self.freq / ctx.sample_rate;

        for sample in output.iter_mut() {
            // Band-limited saw using polyBLEP
            let mut out = 2.0 * self.phase - 1.0;
            out -= poly_blep(self.phase, phase_inc);

            *sample = out as f32;

            self.phase += phase_inc;
            if self.phase >= 1.0 {
                self.phase -= 1.0;
            }
        }
    }

    fn set_param(&mut self, name: &str, value: f32) {
        if name == "freq" || name == "frequency" {
            self.freq = value as f64;
        }
    }

    fn reset(&mut self) {
        self.phase = 0.0;
    }
}

/// Sine oscillator.
pub struct Sine {
    phase: f64,
    freq: f64,
}

impl Sine {
    pub fn new(freq: f64) -> Self {
        Self { phase: 0.0, freq }
    }
}

impl Processor for Sine {
    fn process(&mut self, ctx: &ProcessContext, _inputs: &[&[f32]], output: &mut [f32]) {
        let phase_inc = self.freq / ctx.sample_rate;

        for sample in output.iter_mut() {
            *sample = (self.phase * 2.0 * PI).sin() as f32;

            self.phase += phase_inc;
            if self.phase >= 1.0 {
                self.phase -= 1.0;
            }
        }
    }

    fn set_param(&mut self, name: &str, value: f32) {
        if name == "freq" || name == "frequency" {
            self.freq = value as f64;
        }
    }

    fn reset(&mut self) {
        self.phase = 0.0;
    }
}

/// Square oscillator with pulse width.
pub struct Square {
    phase: f64,
    freq: f64,
    pulse_width: f64,
}

impl Square {
    pub fn new(freq: f64) -> Self {
        Self {
            phase: 0.0,
            freq,
            pulse_width: 0.5,
        }
    }

    pub fn with_pulse_width(freq: f64, pw: f64) -> Self {
        Self {
            phase: 0.0,
            freq,
            pulse_width: pw.clamp(0.01, 0.99),
        }
    }
}

impl Processor for Square {
    fn process(&mut self, ctx: &ProcessContext, _inputs: &[&[f32]], output: &mut [f32]) {
        let phase_inc = self.freq / ctx.sample_rate;

        for sample in output.iter_mut() {
            // Band-limited square using polyBLEP
            let mut out = if self.phase < self.pulse_width {
                1.0
            } else {
                -1.0
            };

            out += poly_blep(self.phase, phase_inc);
            out -= poly_blep((self.phase + 1.0 - self.pulse_width) % 1.0, phase_inc);

            *sample = out as f32;

            self.phase += phase_inc;
            if self.phase >= 1.0 {
                self.phase -= 1.0;
            }
        }
    }

    fn set_param(&mut self, name: &str, value: f32) {
        match name {
            "freq" | "frequency" => self.freq = value as f64,
            "pw" | "pulse_width" => self.pulse_width = (value as f64).clamp(0.01, 0.99),
            _ => {}
        }
    }

    fn reset(&mut self) {
        self.phase = 0.0;
    }
}

/// Triangle oscillator.
pub struct Triangle {
    phase: f64,
    freq: f64,
}

impl Triangle {
    pub fn new(freq: f64) -> Self {
        Self { phase: 0.0, freq }
    }
}

impl Processor for Triangle {
    fn process(&mut self, ctx: &ProcessContext, _inputs: &[&[f32]], output: &mut [f32]) {
        let phase_inc = self.freq / ctx.sample_rate;

        for sample in output.iter_mut() {
            // Triangle from integrated square
            let out = if self.phase < 0.5 {
                4.0 * self.phase - 1.0
            } else {
                3.0 - 4.0 * self.phase
            };

            *sample = out as f32;

            self.phase += phase_inc;
            if self.phase >= 1.0 {
                self.phase -= 1.0;
            }
        }
    }

    fn set_param(&mut self, name: &str, value: f32) {
        if name == "freq" || name == "frequency" {
            self.freq = value as f64;
        }
    }

    fn reset(&mut self) {
        self.phase = 0.0;
    }
}

/// White noise generator.
pub struct Noise {
    state: u64,
}

impl Noise {
    pub fn new() -> Self {
        Self { state: 12345 }
    }
}

impl Default for Noise {
    fn default() -> Self {
        Self::new()
    }
}

impl Processor for Noise {
    fn process(&mut self, _ctx: &ProcessContext, _inputs: &[&[f32]], output: &mut [f32]) {
        for sample in output.iter_mut() {
            // Simple xorshift
            self.state ^= self.state << 13;
            self.state ^= self.state >> 7;
            self.state ^= self.state << 17;

            // Convert to float in range [-1, 1]
            *sample = (self.state as f32 / u64::MAX as f32) * 2.0 - 1.0;
        }
    }

    fn set_param(&mut self, _name: &str, _value: f32) {}

    fn reset(&mut self) {
        self.state = 12345;
    }
}

/// Wavetable oscillator.
pub struct Wavetable {
    table: Vec<f32>,
    phase: f64,
    freq: f64,
}

impl Wavetable {
    pub fn new(table: Vec<f32>, freq: f64) -> Self {
        Self {
            table,
            phase: 0.0,
            freq,
        }
    }

    /// Create a wavetable from a function.
    pub fn from_fn<F>(size: usize, freq: f64, f: F) -> Self
    where
        F: Fn(f64) -> f32,
    {
        let table: Vec<f32> = (0..size)
            .map(|i| f(i as f64 / size as f64))
            .collect();
        Self::new(table, freq)
    }

    /// Create a sine wavetable.
    pub fn sine(size: usize, freq: f64) -> Self {
        Self::from_fn(size, freq, |phase| (phase * 2.0 * PI).sin() as f32)
    }
}

impl Processor for Wavetable {
    fn process(&mut self, ctx: &ProcessContext, _inputs: &[&[f32]], output: &mut [f32]) {
        if self.table.is_empty() {
            output.fill(0.0);
            return;
        }

        let phase_inc = self.freq / ctx.sample_rate;
        let table_len = self.table.len() as f64;

        for sample in output.iter_mut() {
            // Linear interpolation
            let pos = self.phase * table_len;
            let idx0 = pos as usize;
            let idx1 = (idx0 + 1) % self.table.len();
            let frac = pos - idx0 as f64;

            *sample = self.table[idx0] * (1.0 - frac) as f32
                + self.table[idx1] * frac as f32;

            self.phase += phase_inc;
            if self.phase >= 1.0 {
                self.phase -= 1.0;
            }
        }
    }

    fn set_param(&mut self, name: &str, value: f32) {
        if name == "freq" || name == "frequency" {
            self.freq = value as f64;
        }
    }

    fn reset(&mut self) {
        self.phase = 0.0;
    }
}

/// PolyBLEP (polynomial band-limited step) for anti-aliasing.
fn poly_blep(phase: f64, phase_inc: f64) -> f64 {
    let t = phase;

    if t < phase_inc {
        // Rising edge
        let t = t / phase_inc;
        2.0 * t - t * t - 1.0
    } else if t > 1.0 - phase_inc {
        // Falling edge
        let t = (t - 1.0) / phase_inc;
        t * t + 2.0 * t + 1.0
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::BufferPool;

    fn make_ctx(sample_rate: f64, block_size: usize) -> (ProcessContext<'static>, BufferPool) {
        let buffers = Box::leak(Box::new(BufferPool::new(block_size, 4)));
        let ctx = ProcessContext {
            sample_rate,
            block_size,
            buffers,
            time_samples: 0,
            tempo: 120.0,
            time_sig: (4, 4),
        };
        (ctx, BufferPool::new(block_size, 4))
    }

    #[test]
    fn test_sine_output_range() {
        let (ctx, _) = make_ctx(44100.0, 256);
        let mut osc = Sine::new(440.0);
        let mut output = vec![0.0f32; 256];

        osc.process(&ctx, &[], &mut output);

        for sample in &output {
            assert!(*sample >= -1.0 && *sample <= 1.0);
        }
    }

    #[test]
    fn test_noise_output_range() {
        let (ctx, _) = make_ctx(44100.0, 256);
        let mut noise = Noise::new();
        let mut output = vec![0.0f32; 256];

        noise.process(&ctx, &[], &mut output);

        for sample in &output {
            assert!(*sample >= -1.0 && *sample <= 1.0);
        }
    }

    #[test]
    fn test_wavetable() {
        let (ctx, _) = make_ctx(44100.0, 256);
        let mut wt = Wavetable::sine(1024, 440.0);
        let mut output = vec![0.0f32; 256];

        wt.process(&ctx, &[], &mut output);

        for sample in &output {
            assert!(*sample >= -1.0 && *sample <= 1.0);
        }
    }
}

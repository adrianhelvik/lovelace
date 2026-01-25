//! Filter implementations.
//!
//! Various filter types for sound shaping.

use std::f64::consts::PI;

use crate::audio::graph::{Processor, ProcessContext, ProcessingRate};

/// Filter mode for SVF.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FilterMode {
    Lowpass,
    Highpass,
    Bandpass,
    Notch,
}

/// Lowpass filter (2-pole).
pub struct Lpf {
    freq: f64,
    resonance: f64,
    // State variables
    y1: f64,
    y2: f64,
    // Coefficients
    a0: f64,
    a1: f64,
    a2: f64,
    b1: f64,
    b2: f64,
    needs_update: bool,
    sample_rate: f64,
}

impl Lpf {
    pub fn new(freq: f64, resonance: f64) -> Self {
        Self {
            freq,
            resonance: resonance.clamp(0.0, 1.0),
            y1: 0.0,
            y2: 0.0,
            a0: 0.0,
            a1: 0.0,
            a2: 0.0,
            b1: 0.0,
            b2: 0.0,
            needs_update: true,
            sample_rate: 44100.0,
        }
    }

    fn update_coefficients(&mut self) {
        let omega = 2.0 * PI * self.freq / self.sample_rate;
        let sin_omega = omega.sin();
        let cos_omega = omega.cos();
        let q = 0.5 + self.resonance * 10.0; // Q from 0.5 to 10.5
        let alpha = sin_omega / (2.0 * q);

        let a0 = 1.0 + alpha;
        self.a0 = (1.0 - cos_omega) / 2.0 / a0;
        self.a1 = (1.0 - cos_omega) / a0;
        self.a2 = (1.0 - cos_omega) / 2.0 / a0;
        self.b1 = -2.0 * cos_omega / a0;
        self.b2 = (1.0 - alpha) / a0;

        self.needs_update = false;
    }
}

impl Processor for Lpf {
    fn process(&mut self, ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
        if self.sample_rate != ctx.sample_rate {
            self.sample_rate = ctx.sample_rate;
            self.needs_update = true;
        }

        if self.needs_update {
            self.update_coefficients();
        }

        let input = inputs.first().map(|i| *i).unwrap_or(&[]);

        for (i, sample) in output.iter_mut().enumerate() {
            let x = input.get(i).copied().unwrap_or(0.0) as f64;

            let y = self.a0 * x + self.a1 * self.y1 + self.a2 * self.y2
                - self.b1 * self.y1 - self.b2 * self.y2;

            self.y2 = self.y1;
            self.y1 = y;

            *sample = y as f32;
        }
    }

    fn set_param(&mut self, name: &str, value: f32) {
        match name {
            "freq" | "frequency" | "cutoff" => {
                self.freq = (value as f64).clamp(20.0, 20000.0);
                self.needs_update = true;
            }
            "res" | "resonance" | "q" => {
                self.resonance = (value as f64).clamp(0.0, 1.0);
                self.needs_update = true;
            }
            _ => {}
        }
    }

    fn reset(&mut self) {
        self.y1 = 0.0;
        self.y2 = 0.0;
    }
}

/// Highpass filter (2-pole).
pub struct Hpf {
    freq: f64,
    resonance: f64,
    // State variables
    y1: f64,
    y2: f64,
    // Coefficients
    a0: f64,
    a1: f64,
    a2: f64,
    b1: f64,
    b2: f64,
    needs_update: bool,
    sample_rate: f64,
}

impl Hpf {
    pub fn new(freq: f64, resonance: f64) -> Self {
        Self {
            freq,
            resonance: resonance.clamp(0.0, 1.0),
            y1: 0.0,
            y2: 0.0,
            a0: 0.0,
            a1: 0.0,
            a2: 0.0,
            b1: 0.0,
            b2: 0.0,
            needs_update: true,
            sample_rate: 44100.0,
        }
    }

    fn update_coefficients(&mut self) {
        let omega = 2.0 * PI * self.freq / self.sample_rate;
        let sin_omega = omega.sin();
        let cos_omega = omega.cos();
        let q = 0.5 + self.resonance * 10.0;
        let alpha = sin_omega / (2.0 * q);

        let a0 = 1.0 + alpha;
        self.a0 = (1.0 + cos_omega) / 2.0 / a0;
        self.a1 = -(1.0 + cos_omega) / a0;
        self.a2 = (1.0 + cos_omega) / 2.0 / a0;
        self.b1 = -2.0 * cos_omega / a0;
        self.b2 = (1.0 - alpha) / a0;

        self.needs_update = false;
    }
}

impl Processor for Hpf {
    fn process(&mut self, ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
        if self.sample_rate != ctx.sample_rate {
            self.sample_rate = ctx.sample_rate;
            self.needs_update = true;
        }

        if self.needs_update {
            self.update_coefficients();
        }

        let input = inputs.first().map(|i| *i).unwrap_or(&[]);

        for (i, sample) in output.iter_mut().enumerate() {
            let x = input.get(i).copied().unwrap_or(0.0) as f64;

            let y = self.a0 * x + self.a1 * self.y1 + self.a2 * self.y2
                - self.b1 * self.y1 - self.b2 * self.y2;

            self.y2 = self.y1;
            self.y1 = y;

            *sample = y as f32;
        }
    }

    fn set_param(&mut self, name: &str, value: f32) {
        match name {
            "freq" | "frequency" | "cutoff" => {
                self.freq = (value as f64).clamp(20.0, 20000.0);
                self.needs_update = true;
            }
            "res" | "resonance" | "q" => {
                self.resonance = (value as f64).clamp(0.0, 1.0);
                self.needs_update = true;
            }
            _ => {}
        }
    }

    fn reset(&mut self) {
        self.y1 = 0.0;
        self.y2 = 0.0;
    }
}

/// Bandpass filter.
pub struct Bpf {
    freq: f64,
    q: f64,
    // State variables
    y1: f64,
    y2: f64,
    // Coefficients
    a0: f64,
    a1: f64,
    a2: f64,
    b1: f64,
    b2: f64,
    needs_update: bool,
    sample_rate: f64,
}

impl Bpf {
    pub fn new(freq: f64, q: f64) -> Self {
        Self {
            freq,
            q: q.max(0.1),
            y1: 0.0,
            y2: 0.0,
            a0: 0.0,
            a1: 0.0,
            a2: 0.0,
            b1: 0.0,
            b2: 0.0,
            needs_update: true,
            sample_rate: 44100.0,
        }
    }

    fn update_coefficients(&mut self) {
        let omega = 2.0 * PI * self.freq / self.sample_rate;
        let sin_omega = omega.sin();
        let cos_omega = omega.cos();
        let alpha = sin_omega / (2.0 * self.q);

        let a0 = 1.0 + alpha;
        self.a0 = alpha / a0;
        self.a1 = 0.0;
        self.a2 = -alpha / a0;
        self.b1 = -2.0 * cos_omega / a0;
        self.b2 = (1.0 - alpha) / a0;

        self.needs_update = false;
    }
}

impl Processor for Bpf {
    fn process(&mut self, ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
        if self.sample_rate != ctx.sample_rate {
            self.sample_rate = ctx.sample_rate;
            self.needs_update = true;
        }

        if self.needs_update {
            self.update_coefficients();
        }

        let input = inputs.first().map(|i| *i).unwrap_or(&[]);

        for (i, sample) in output.iter_mut().enumerate() {
            let x = input.get(i).copied().unwrap_or(0.0) as f64;

            let y = self.a0 * x + self.a1 * self.y1 + self.a2 * self.y2
                - self.b1 * self.y1 - self.b2 * self.y2;

            self.y2 = self.y1;
            self.y1 = y;

            *sample = y as f32;
        }
    }

    fn set_param(&mut self, name: &str, value: f32) {
        match name {
            "freq" | "frequency" | "cutoff" => {
                self.freq = (value as f64).clamp(20.0, 20000.0);
                self.needs_update = true;
            }
            "q" => {
                self.q = (value as f64).max(0.1);
                self.needs_update = true;
            }
            _ => {}
        }
    }

    fn reset(&mut self) {
        self.y1 = 0.0;
        self.y2 = 0.0;
    }
}

/// State Variable Filter.
pub struct Svf {
    freq: f64,
    resonance: f64,
    mode: FilterMode,
    // State variables
    ic1eq: f64,
    ic2eq: f64,
    sample_rate: f64,
}

impl Svf {
    pub fn new(freq: f64, resonance: f64, mode: FilterMode) -> Self {
        Self {
            freq,
            resonance: resonance.clamp(0.0, 1.0),
            mode,
            ic1eq: 0.0,
            ic2eq: 0.0,
            sample_rate: 44100.0,
        }
    }

    pub fn lowpass(freq: f64, resonance: f64) -> Self {
        Self::new(freq, resonance, FilterMode::Lowpass)
    }

    pub fn highpass(freq: f64, resonance: f64) -> Self {
        Self::new(freq, resonance, FilterMode::Highpass)
    }

    pub fn bandpass(freq: f64, resonance: f64) -> Self {
        Self::new(freq, resonance, FilterMode::Bandpass)
    }

    pub fn notch(freq: f64, resonance: f64) -> Self {
        Self::new(freq, resonance, FilterMode::Notch)
    }
}

impl Processor for Svf {
    fn process(&mut self, ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
        self.sample_rate = ctx.sample_rate;

        let g = (PI * self.freq / self.sample_rate).tan();
        let k = 2.0 - 2.0 * self.resonance; // Q from 0.5 to infinity

        let a1 = 1.0 / (1.0 + g * (g + k));
        let a2 = g * a1;
        let a3 = g * a2;

        let input = inputs.first().map(|i| *i).unwrap_or(&[]);

        for (i, sample) in output.iter_mut().enumerate() {
            let v0 = input.get(i).copied().unwrap_or(0.0) as f64;

            let v3 = v0 - self.ic2eq;
            let v1 = a1 * self.ic1eq + a2 * v3;
            let v2 = self.ic2eq + a2 * self.ic1eq + a3 * v3;

            self.ic1eq = 2.0 * v1 - self.ic1eq;
            self.ic2eq = 2.0 * v2 - self.ic2eq;

            let out = match self.mode {
                FilterMode::Lowpass => v2,
                FilterMode::Highpass => v0 - k * v1 - v2,
                FilterMode::Bandpass => v1,
                FilterMode::Notch => v0 - k * v1,
            };

            *sample = out as f32;
        }
    }

    fn set_param(&mut self, name: &str, value: f32) {
        match name {
            "freq" | "frequency" | "cutoff" => {
                self.freq = (value as f64).clamp(20.0, 20000.0);
            }
            "res" | "resonance" | "q" => {
                self.resonance = (value as f64).clamp(0.0, 1.0);
            }
            "mode" => {
                self.mode = match value as i32 {
                    0 => FilterMode::Lowpass,
                    1 => FilterMode::Highpass,
                    2 => FilterMode::Bandpass,
                    _ => FilterMode::Notch,
                };
            }
            _ => {}
        }
    }

    fn reset(&mut self) {
        self.ic1eq = 0.0;
        self.ic2eq = 0.0;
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
    fn test_lpf_passes_dc() {
        let ctx = make_ctx(44100.0, 256);
        let mut filter = Lpf::new(1000.0, 0.5);
        let input = vec![1.0f32; 256];
        let mut output = vec![0.0f32; 256];

        // Process multiple times to let filter settle
        for _ in 0..10 {
            filter.process(&ctx, &[&input], &mut output);
        }

        // DC should pass through LP filter
        assert!(output[255] > 0.9);
    }

    #[test]
    fn test_svf_modes() {
        let ctx = make_ctx(44100.0, 256);
        let input = vec![1.0f32; 256];
        let mut output = vec![0.0f32; 256];

        let mut lp = Svf::lowpass(1000.0, 0.5);
        let mut hp = Svf::highpass(1000.0, 0.5);

        // Let filters settle
        for _ in 0..10 {
            lp.process(&ctx, &[&input], &mut output);
        }
        let lp_out = output[255];

        for _ in 0..10 {
            hp.process(&ctx, &[&input], &mut output);
        }
        let hp_out = output[255];

        // LP should pass DC, HP should block it
        assert!(lp_out > 0.5);
        assert!(hp_out.abs() < 0.1);
    }
}

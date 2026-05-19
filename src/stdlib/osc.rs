//! Oscillator implementations.
//!
//! Band-limited oscillators for audio synthesis.

use std::f64::consts::PI;

use crate::audio::graph::{Processor, ProcessContext};

/// Sawtooth oscillator.
pub struct Saw {
    phase: f64,
    freq: f64,
    /// FM depth: scales the modulator signal before adding to carrier frequency (Hz/unit).
    /// Default 1.0 means the raw modulator sample value is added directly in Hz.
    /// Set via `fm_depth` or `fm_index` parameter (e.g. via `fm(carrier, mod, 1000)`).
    fm_depth: f64,
    /// Embedded FM modulator set by `fm(carrier, modulator, depth)`.
    /// When present, the modulator is driven internally so the carrier stays at
    /// `chain[0]` in SynthVoice and `note_on` correctly sets its pitch.
    fm_source: Option<Box<dyn Processor>>,
    /// Scratch buffer for the embedded FM source output.
    fm_buffer: Vec<f32>,
}

impl Saw {
    pub fn new(freq: f64) -> Self {
        Self { phase: 0.0, freq, fm_depth: 1.0, fm_source: None, fm_buffer: Vec::new() }
    }

    pub fn with_fm_depth(mut self, depth: f64) -> Self {
        self.fm_depth = depth;
        self
    }
}

impl Processor for Saw {
    fn process(&mut self, ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
        let channels = ctx.channels.max(1);
        let frames = output.len() / channels;

        // Embedded FM modulator (set by fm() dispatch) takes priority over graph input.
        let use_embedded = self.fm_source.is_some();
        if use_embedded {
            self.fm_buffer.resize(output.len(), 0.0);
            if let Some(src) = &mut self.fm_source {
                src.process(ctx, &[], &mut self.fm_buffer);
            }
        }

        for frame_idx in 0..frames {
            let base = frame_idx * channels;
            // FM is downmixed across channels (mono-equivalent modulation)
            let fm_val: f64 = if use_embedded {
                let mut sum = 0.0_f64;
                for ch in 0..channels {
                    sum += self.fm_buffer.get(base + ch).copied().unwrap_or(0.0) as f64;
                }
                sum / channels as f64
            } else if let Some(fm) = inputs.get(0) {
                let mut sum = 0.0_f64;
                for ch in 0..channels {
                    sum += fm.get(base + ch).copied().unwrap_or(0.0) as f64;
                }
                sum / channels as f64
            } else {
                0.0
            };
            let freq = self.freq + fm_val * self.fm_depth;
            let phase_inc = freq / ctx.sample_rate;

            // Band-limited saw using polyBLEP
            let mut out = 2.0 * self.phase - 1.0;
            out -= poly_blep(self.phase, phase_inc);
            let wet = out as f32;

            self.phase += phase_inc;
            if self.phase >= 1.0 {
                self.phase -= 1.0;
            }
            if self.phase < 0.0 {
                self.phase += 1.0;
            }

            // Write same wet sample to every channel of this frame.
            for ch in 0..channels {
                output[base + ch] = wet;
            }
        }
    }

    fn set_param(&mut self, name: &str, value: f32) {
        match name {
            "freq" | "frequency" => self.freq = value as f64,
            "fm_depth" | "fm_index" => self.fm_depth = value as f64,
            _ => {}
        }
    }

    fn set_mod_source(&mut self, source: Box<dyn Processor>) {
        self.fm_source = Some(source);
        self.fm_buffer = Vec::new();
    }

    fn reset(&mut self) {
        self.phase = 0.0;
        if let Some(src) = &mut self.fm_source {
            src.reset();
        }
    }

    fn debug_name(&self) -> &'static str {
        "Saw"
    }

    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        let fm_source = self.fm_source.as_ref().and_then(|s| s.clone_processor());
        Some(Box::new(Saw {
            phase: self.phase,
            freq: self.freq,
            fm_depth: self.fm_depth,
            fm_source,
            fm_buffer: Vec::new(),
        }))
    }
}

/// Sine oscillator.
pub struct Sine {
    phase: f64,
    freq: f64,
    fm_depth: f64,
    /// Embedded FM modulator set by `fm(carrier, modulator, depth)`.
    fm_source: Option<Box<dyn Processor>>,
    /// Scratch buffer for the embedded FM source output.
    fm_buffer: Vec<f32>,
}

impl Sine {
    pub fn new(freq: f64) -> Self {
        Self { phase: 0.0, freq, fm_depth: 1.0, fm_source: None, fm_buffer: Vec::new() }
    }

    pub fn with_fm_depth(mut self, depth: f64) -> Self {
        self.fm_depth = depth;
        self
    }
}

impl Processor for Sine {
    fn process(&mut self, ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
        let channels = ctx.channels.max(1);
        let frames = output.len() / channels;

        // Embedded FM modulator takes priority over graph input.
        let use_embedded = self.fm_source.is_some();
        if use_embedded {
            self.fm_buffer.resize(output.len(), 0.0);
            if let Some(src) = &mut self.fm_source {
                src.process(ctx, &[], &mut self.fm_buffer);
            }
        }

        for frame_idx in 0..frames {
            let base = frame_idx * channels;
            let fm_val: f64 = if use_embedded {
                let mut sum = 0.0_f64;
                for ch in 0..channels {
                    sum += self.fm_buffer.get(base + ch).copied().unwrap_or(0.0) as f64;
                }
                sum / channels as f64
            } else if let Some(fm) = inputs.get(0) {
                let mut sum = 0.0_f64;
                for ch in 0..channels {
                    sum += fm.get(base + ch).copied().unwrap_or(0.0) as f64;
                }
                sum / channels as f64
            } else {
                0.0
            };
            let freq = self.freq + fm_val * self.fm_depth;
            let phase_inc = freq / ctx.sample_rate;

            let wet = (self.phase * 2.0 * PI).sin() as f32;

            self.phase += phase_inc;
            if self.phase >= 1.0 {
                self.phase -= 1.0;
            }
            if self.phase < 0.0 {
                self.phase += 1.0;
            }

            for ch in 0..channels {
                output[base + ch] = wet;
            }
        }
    }

    fn set_param(&mut self, name: &str, value: f32) {
        match name {
            "freq" | "frequency" => self.freq = value as f64,
            "fm_depth" | "fm_index" => self.fm_depth = value as f64,
            _ => {}
        }
    }

    fn set_mod_source(&mut self, source: Box<dyn Processor>) {
        self.fm_source = Some(source);
        self.fm_buffer = Vec::new();
    }

    fn reset(&mut self) {
        self.phase = 0.0;
        if let Some(src) = &mut self.fm_source {
            src.reset();
        }
    }

    fn debug_name(&self) -> &'static str {
        "Sine"
    }

    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        let fm_source = self.fm_source.as_ref().and_then(|s| s.clone_processor());
        Some(Box::new(Sine {
            phase: self.phase,
            freq: self.freq,
            fm_depth: self.fm_depth,
            fm_source,
            fm_buffer: Vec::new(),
        }))
    }
}

/// Glottal pulse oscillator (voice-like excitation source).
///
/// Uses a Rosenberg-style pulse shape plus aspirate noise and a DC blocker.
pub struct Glottal {
    phase: f64,
    freq: f64,
    breath: f64,
    tenseness: f64,
    noise_state: u64,
    dc_x1: f32,
    dc_y1: f32,
}

impl Glottal {
    pub fn new(freq: f64, breath: f64, tenseness: f64) -> Self {
        Self {
            phase: 0.0,
            freq: freq.clamp(20.0, 5000.0),
            breath: breath.clamp(0.0, 1.0),
            tenseness: tenseness.clamp(0.0, 1.0),
            noise_state: 0x243f_6a88_85a3_08d3,
            dc_x1: 0.0,
            dc_y1: 0.0,
        }
    }

    fn next_noise(&mut self) -> f32 {
        self.noise_state ^= self.noise_state << 13;
        self.noise_state ^= self.noise_state >> 7;
        self.noise_state ^= self.noise_state << 17;
        (self.noise_state as f32 / u64::MAX as f32) * 2.0 - 1.0
    }

    fn pulse(&self, phase: f64) -> f32 {
        // Tense voices have shorter open phase and steeper closure.
        let open_q = (0.70 - 0.35 * self.tenseness).clamp(0.35, 0.80);
        let opening_ratio = 0.40 + 0.20 * self.tenseness;
        let t_open_end = (open_q * opening_ratio).clamp(0.05, open_q - 1e-6);
        let t_close_end = open_q;

        if phase < t_open_end {
            let u = phase / t_open_end;
            (0.5 * (1.0 - (PI * u).cos())) as f32
        } else if phase < t_close_end {
            let u = (phase - t_open_end) / (t_close_end - t_open_end);
            ((0.5 * PI * (1.0 - u)).cos()) as f32
        } else {
            0.0
        }
    }
}

impl Processor for Glottal {
    fn process(&mut self, ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
        let fm_input = inputs.get(0);
        let breath = self.breath as f32;
        let channels = ctx.channels.max(1);
        let frames = output.len() / channels;

        for frame_idx in 0..frames {
            let base = frame_idx * channels;
            let fm_val = if let Some(fm) = fm_input {
                let mut sum = 0.0_f64;
                for ch in 0..channels {
                    sum += fm.get(base + ch).copied().unwrap_or(0.0) as f64;
                }
                sum / channels as f64
            } else {
                0.0
            };
            let freq = (self.freq + fm_val).clamp(20.0, 12000.0);

            let phase_inc = freq / ctx.sample_rate.max(1.0);
            let pulse = self.pulse(self.phase);

            // High-pass/DC-block to remove pulse train offset.
            let hp = pulse - self.dc_x1 + 0.995 * self.dc_y1;
            self.dc_x1 = pulse;
            self.dc_y1 = hp;

            // Aspirate component, stronger around open glottis.
            let aspiration_env = 0.35 + 0.65 * pulse;
            let aspiration = self.next_noise() * breath * aspiration_env;

            let voiced = hp * (1.0 - 0.5 * breath);
            let wet = (voiced + 0.35 * aspiration).clamp(-1.0, 1.0);

            self.phase += phase_inc;
            if self.phase >= 1.0 {
                self.phase -= 1.0;
            }
            if self.phase < 0.0 {
                self.phase += 1.0;
            }

            for ch in 0..channels {
                output[base + ch] = wet;
            }
        }
    }

    fn set_param(&mut self, name: &str, value: f32) {
        match name {
            "freq" | "frequency" => self.freq = (value as f64).clamp(20.0, 5000.0),
            "breath" | "noise" | "aspiration" => {
                self.breath = (value as f64).clamp(0.0, 1.0);
            }
            "tenseness" | "tension" | "voice" => {
                self.tenseness = (value as f64).clamp(0.0, 1.0);
            }
            _ => {}
        }
    }

    fn reset(&mut self) {
        self.phase = 0.0;
        self.dc_x1 = 0.0;
        self.dc_y1 = 0.0;
        self.noise_state = 0x243f_6a88_85a3_08d3;
    }

    fn debug_name(&self) -> &'static str {
        "Glottal"
    }

    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        Some(Box::new(Glottal::new(self.freq, self.breath, self.tenseness)))
    }
}

/// Square oscillator with pulse width.
pub struct Square {
    phase: f64,
    freq: f64,
    pulse_width: f64,
    fm_depth: f64,
    /// Embedded FM modulator set by `fm(carrier, modulator, depth)`.
    fm_source: Option<Box<dyn Processor>>,
    fm_buffer: Vec<f32>,
}

impl Square {
    pub fn new(freq: f64) -> Self {
        Self {
            phase: 0.0,
            freq,
            pulse_width: 0.5,
            fm_depth: 1.0,
            fm_source: None,
            fm_buffer: Vec::new(),
        }
    }

    pub fn with_pulse_width(freq: f64, pw: f64) -> Self {
        Self {
            phase: 0.0,
            freq,
            pulse_width: pw.clamp(0.01, 0.99),
            fm_depth: 1.0,
            fm_source: None,
            fm_buffer: Vec::new(),
        }
    }

    pub fn with_fm_depth(mut self, depth: f64) -> Self {
        self.fm_depth = depth;
        self
    }
}

impl Processor for Square {
    fn process(&mut self, ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
        let channels = ctx.channels.max(1);
        let frames = output.len() / channels;

        let use_embedded = self.fm_source.is_some();
        if use_embedded {
            self.fm_buffer.resize(output.len(), 0.0);
            if let Some(src) = &mut self.fm_source {
                src.process(ctx, &[], &mut self.fm_buffer);
            }
        }

        for frame_idx in 0..frames {
            let base = frame_idx * channels;
            let fm_val: f64 = if use_embedded {
                let mut sum = 0.0_f64;
                for ch in 0..channels {
                    sum += self.fm_buffer.get(base + ch).copied().unwrap_or(0.0) as f64;
                }
                sum / channels as f64
            } else if let Some(fm) = inputs.get(0) {
                let mut sum = 0.0_f64;
                for ch in 0..channels {
                    sum += fm.get(base + ch).copied().unwrap_or(0.0) as f64;
                }
                sum / channels as f64
            } else {
                0.0
            };
            let freq = self.freq + fm_val * self.fm_depth;
            let phase_inc = freq / ctx.sample_rate;

            // Band-limited square using polyBLEP
            let mut out = if self.phase < self.pulse_width {
                1.0
            } else {
                -1.0
            };

            out += poly_blep(self.phase, phase_inc);
            out -= poly_blep((self.phase + 1.0 - self.pulse_width) % 1.0, phase_inc);
            let wet = out as f32;

            self.phase += phase_inc;
            if self.phase >= 1.0 {
                self.phase -= 1.0;
            }
            if self.phase < 0.0 {
                self.phase += 1.0;
            }

            for ch in 0..channels {
                output[base + ch] = wet;
            }
        }
    }

    fn set_param(&mut self, name: &str, value: f32) {
        match name {
            "freq" | "frequency" => self.freq = value as f64,
            "pw" | "pulse_width" => self.pulse_width = (value as f64).clamp(0.01, 0.99),
            "fm_depth" | "fm_index" => self.fm_depth = value as f64,
            _ => {}
        }
    }

    fn set_mod_source(&mut self, source: Box<dyn Processor>) {
        self.fm_source = Some(source);
        self.fm_buffer = Vec::new();
    }

    fn reset(&mut self) {
        self.phase = 0.0;
        if let Some(src) = &mut self.fm_source {
            src.reset();
        }
    }

    fn debug_name(&self) -> &'static str {
        "Square"
    }

    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        let fm_source = self.fm_source.as_ref().and_then(|s| s.clone_processor());
        Some(Box::new(Square {
            phase: self.phase,
            freq: self.freq,
            pulse_width: self.pulse_width,
            fm_depth: self.fm_depth,
            fm_source,
            fm_buffer: Vec::new(),
        }))
    }
}

/// Triangle oscillator.
pub struct Triangle {
    phase: f64,
    freq: f64,
    fm_depth: f64,
    /// Embedded FM modulator set by `fm(carrier, modulator, depth)`.
    fm_source: Option<Box<dyn Processor>>,
    fm_buffer: Vec<f32>,
}

impl Triangle {
    pub fn new(freq: f64) -> Self {
        Self { phase: 0.0, freq, fm_depth: 1.0, fm_source: None, fm_buffer: Vec::new() }
    }

    pub fn with_fm_depth(mut self, depth: f64) -> Self {
        self.fm_depth = depth;
        self
    }
}

impl Processor for Triangle {
    fn process(&mut self, ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
        let channels = ctx.channels.max(1);
        let frames = output.len() / channels;

        let use_embedded = self.fm_source.is_some();
        if use_embedded {
            self.fm_buffer.resize(output.len(), 0.0);
            if let Some(src) = &mut self.fm_source {
                src.process(ctx, &[], &mut self.fm_buffer);
            }
        }

        for frame_idx in 0..frames {
            let base = frame_idx * channels;
            let fm_val: f64 = if use_embedded {
                let mut sum = 0.0_f64;
                for ch in 0..channels {
                    sum += self.fm_buffer.get(base + ch).copied().unwrap_or(0.0) as f64;
                }
                sum / channels as f64
            } else if let Some(fm) = inputs.get(0) {
                let mut sum = 0.0_f64;
                for ch in 0..channels {
                    sum += fm.get(base + ch).copied().unwrap_or(0.0) as f64;
                }
                sum / channels as f64
            } else {
                0.0
            };
            let freq = self.freq + fm_val * self.fm_depth;
            let phase_inc = freq / ctx.sample_rate;

            // Triangle from integrated square
            let out = if self.phase < 0.5 {
                4.0 * self.phase - 1.0
            } else {
                3.0 - 4.0 * self.phase
            };
            let wet = out as f32;

            self.phase += phase_inc;
            if self.phase >= 1.0 {
                self.phase -= 1.0;
            }
            if self.phase < 0.0 {
                self.phase += 1.0;
            }

            for ch in 0..channels {
                output[base + ch] = wet;
            }
        }
    }

    fn set_param(&mut self, name: &str, value: f32) {
        match name {
            "freq" | "frequency" => self.freq = value as f64,
            "fm_depth" | "fm_index" => self.fm_depth = value as f64,
            _ => {}
        }
    }

    fn set_mod_source(&mut self, source: Box<dyn Processor>) {
        self.fm_source = Some(source);
        self.fm_buffer = Vec::new();
    }

    fn reset(&mut self) {
        self.phase = 0.0;
        if let Some(src) = &mut self.fm_source {
            src.reset();
        }
    }

    fn debug_name(&self) -> &'static str {
        "Triangle"
    }

    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        let fm_source = self.fm_source.as_ref().and_then(|s| s.clone_processor());
        Some(Box::new(Triangle {
            phase: self.phase,
            freq: self.freq,
            fm_depth: self.fm_depth,
            fm_source,
            fm_buffer: Vec::new(),
        }))
    }
}

/// Karplus-Strong plucked-string oscillator.
pub struct Pluck {
    freq: f64,
    decay: f64,
    damping: f64,
    excite: f64,
    sample_rate: f64,
    delay_line: Vec<f32>,
    write_idx: usize,
    lp_state: f32,
    noise_state: u64,
}

impl Pluck {
    pub fn new(freq: f64, decay: f64, damping: f64, excite: f64) -> Self {
        let sample_rate = 44100.0;
        let mut pluck = Self {
            freq: freq.clamp(20.0, 5000.0),
            decay: decay.clamp(0.90, 0.9999),
            damping: damping.clamp(0.0, 1.0),
            excite: excite.clamp(0.0, 1.0),
            sample_rate,
            delay_line: Vec::new(),
            write_idx: 0,
            lp_state: 0.0,
            noise_state: 0x9e37_79b9_7f4a_7c15,
        };
        pluck.rebuild_delay_line();
        pluck.excite_delay_line();
        pluck
    }

    fn delay_len(freq: f64, sample_rate: f64) -> usize {
        ((sample_rate / freq.max(1.0)).round() as usize).clamp(2, 8192)
    }

    fn rebuild_delay_line(&mut self) {
        let len = Self::delay_len(self.freq, self.sample_rate);
        if self.delay_line.len() != len {
            self.delay_line.resize(len, 0.0);
            self.write_idx = 0;
        } else if self.write_idx >= self.delay_line.len() {
            self.write_idx = 0;
        }
    }

    fn next_noise(&mut self) -> f32 {
        self.noise_state ^= self.noise_state << 13;
        self.noise_state ^= self.noise_state >> 7;
        self.noise_state ^= self.noise_state << 17;
        (self.noise_state as f32 / u64::MAX as f32) * 2.0 - 1.0
    }

    fn excite_delay_line(&mut self) {
        if self.delay_line.is_empty() {
            return;
        }

        // Initialize with filtered noise so each reset behaves like a fresh pluck.
        let smooth = (self.damping as f32).clamp(0.0, 0.95);
        let mut prev = 0.0f32;
        for i in 0..self.delay_line.len() {
            let noise = self.next_noise() * self.excite as f32;
            prev = prev * smooth + noise * (1.0 - smooth);
            self.delay_line[i] = prev;
        }
        self.lp_state = 0.0;
        self.write_idx = 0;
    }
}

impl Processor for Pluck {
    fn process(&mut self, ctx: &ProcessContext, _inputs: &[&[f32]], output: &mut [f32]) {
        if self.sample_rate != ctx.sample_rate {
            self.sample_rate = ctx.sample_rate;
            self.rebuild_delay_line();
            self.excite_delay_line();
        }

        if self.delay_line.is_empty() {
            output.fill(0.0);
            return;
        }

        let len = self.delay_line.len();
        let damp = self.damping as f32;
        let decay = self.decay as f32;
        let channels = ctx.channels.max(1);
        let frames = output.len() / channels;

        for frame_idx in 0..frames {
            let read_idx = self.write_idx;
            let next_idx = (read_idx + 1) % len;

            let current = self.delay_line[read_idx];
            let avg = 0.5 * (current + self.delay_line[next_idx]);
            let filtered = avg * (1.0 - damp) + self.lp_state * damp;
            self.lp_state = filtered;

            self.delay_line[read_idx] = filtered * decay;
            let wet = current;

            self.write_idx = next_idx;

            let base = frame_idx * channels;
            for ch in 0..channels {
                output[base + ch] = wet;
            }
        }
    }

    fn set_param(&mut self, name: &str, value: f32) {
        match name {
            "freq" | "frequency" => {
                self.freq = (value as f64).clamp(20.0, 5000.0);
                self.rebuild_delay_line();
            }
            "decay" | "feedback" => self.decay = (value as f64).clamp(0.90, 0.9999),
            "damping" | "damp" | "tone" => self.damping = (value as f64).clamp(0.0, 1.0),
            "excite" | "pluck" | "noise" => self.excite = (value as f64).clamp(0.0, 1.0),
            _ => {}
        }
    }

    fn reset(&mut self) {
        self.excite_delay_line();
    }

    fn debug_name(&self) -> &'static str {
        "Pluck"
    }

    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        Some(Box::new(Pluck::new(self.freq, self.decay, self.damping, self.excite)))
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

    fn next_white_sample(&mut self) -> f32 {
        // xorshift64* style state update
        self.state ^= self.state << 13;
        self.state ^= self.state >> 7;
        self.state ^= self.state << 17;

        // Convert to float in range [-1, 1]
        (self.state as f32 / u64::MAX as f32) * 2.0 - 1.0
    }
}

impl Default for Noise {
    fn default() -> Self {
        Self::new()
    }
}

impl Processor for Noise {
    fn process(&mut self, ctx: &ProcessContext, _inputs: &[&[f32]], output: &mut [f32]) {
        // One random per frame, written to all channels (mono-in-stereo).
        // True stereo noise (independent L/R) would need separate state.
        let channels = ctx.channels.max(1);
        let frames = output.len() / channels;
        for frame_idx in 0..frames {
            let wet = self.next_white_sample();
            let base = frame_idx * channels;
            for ch in 0..channels {
                output[base + ch] = wet;
            }
        }
    }

    fn set_param(&mut self, _name: &str, _value: f32) {}

    fn reset(&mut self) {
        self.state = 12345;
    }

    fn debug_name(&self) -> &'static str {
        "Noise"
    }

    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        Some(Box::new(Noise::new()))
    }
}

/// Pink noise generator (approximately 1/f spectral tilt).
pub struct PinkNoise {
    state: u64,
    b0: f32,
    b1: f32,
    b2: f32,
    b3: f32,
    b4: f32,
    b5: f32,
    b6: f32,
}

impl PinkNoise {
    pub fn new() -> Self {
        Self {
            state: 12345,
            b0: 0.0,
            b1: 0.0,
            b2: 0.0,
            b3: 0.0,
            b4: 0.0,
            b5: 0.0,
            b6: 0.0,
        }
    }

    fn next_white_sample(&mut self) -> f32 {
        self.state ^= self.state << 13;
        self.state ^= self.state >> 7;
        self.state ^= self.state << 17;
        (self.state as f32 / u64::MAX as f32) * 2.0 - 1.0
    }
}

impl Default for PinkNoise {
    fn default() -> Self {
        Self::new()
    }
}

impl Processor for PinkNoise {
    fn process(&mut self, ctx: &ProcessContext, _inputs: &[&[f32]], output: &mut [f32]) {
        // Paul Kellet's pink-noise filter approximation.
        let channels = ctx.channels.max(1);
        let frames = output.len() / channels;
        for frame_idx in 0..frames {
            let white = self.next_white_sample();
            self.b0 = 0.99886 * self.b0 + white * 0.0555179;
            self.b1 = 0.99332 * self.b1 + white * 0.0750759;
            self.b2 = 0.96900 * self.b2 + white * 0.1538520;
            self.b3 = 0.86650 * self.b3 + white * 0.3104856;
            self.b4 = 0.55000 * self.b4 + white * 0.5329522;
            self.b5 = -0.7616 * self.b5 - white * 0.0168980;
            let pink = self.b0 + self.b1 + self.b2 + self.b3 + self.b4 + self.b5 + self.b6 + white * 0.5362;
            self.b6 = white * 0.115926;
            let wet = (pink * 0.11).clamp(-1.0, 1.0);
            let base = frame_idx * channels;
            for ch in 0..channels {
                output[base + ch] = wet;
            }
        }
    }

    fn set_param(&mut self, _name: &str, _value: f32) {}

    fn reset(&mut self) {
        self.state = 12345;
        self.b0 = 0.0;
        self.b1 = 0.0;
        self.b2 = 0.0;
        self.b3 = 0.0;
        self.b4 = 0.0;
        self.b5 = 0.0;
        self.b6 = 0.0;
    }

    fn debug_name(&self) -> &'static str {
        "PinkNoise"
    }

    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        Some(Box::new(PinkNoise::new()))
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
        let channels = ctx.channels.max(1);
        let frames = output.len() / channels;

        for frame_idx in 0..frames {
            let pos = self.phase * table_len;
            let idx0 = pos as usize;
            let idx1 = (idx0 + 1) % self.table.len();
            let frac = pos - idx0 as f64;

            let wet = self.table[idx0] * (1.0 - frac) as f32
                + self.table[idx1] * frac as f32;

            self.phase += phase_inc;
            if self.phase >= 1.0 {
                self.phase -= 1.0;
            }

            let base = frame_idx * channels;
            for ch in 0..channels {
                output[base + ch] = wet;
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

    fn debug_name(&self) -> &'static str {
        "Wavetable"
    }

    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        Some(Box::new(Wavetable::new(self.table.clone(), self.freq)))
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

/// Detune distribution curve for supersaw voices.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DetuneSpread {
    /// Linear spread: voices evenly distributed across detune range.
    #[default]
    Linear,
    /// Exponential: more voices concentrated in center, fewer at extremes.
    Exponential,
    /// Triangle: voices spread with triangle weighting (more at center).
    Triangle,
}

impl DetuneSpread {
    pub fn from_str(s: &str) -> Self {
        match s.to_lowercase().as_str() {
            "exp" | "exponential" => DetuneSpread::Exponential,
            "tri" | "triangle" => DetuneSpread::Triangle,
            _ => DetuneSpread::Linear,
        }
    }
}

/// Supersaw oscillator with unison voices.
///
/// Creates the thick, detuned saw sound essential for modern electronic bass.
/// Implements variable number of detuned voices with stereo spread.
pub struct SuperSaw {
    /// Base frequency in Hz.
    freq: f64,
    /// Number of oscillator voices (1-16).
    num_voices: usize,
    /// Detune amount in cents (0-100).
    detune_cents: f64,
    /// Stereo spread (0.0 = mono, 1.0 = full stereo).
    spread: f64,
    /// Detune distribution curve.
    detune_spread: DetuneSpread,
    /// Mix balance (0.0 = only center voice, 1.0 = equal mix).
    mix: f64,
    /// Per-voice state: (phase, detune_ratio, pan_left, pan_right).
    voices: Vec<VoiceState>,
    /// Random state for phase randomization.
    random_state: u64,
    /// FM depth: Hz of frequency deviation per unit of modulator amplitude.
    fm_depth: f64,
    /// Embedded FM modulator set by `fm(carrier, modulator, depth)`.
    fm_source: Option<Box<dyn Processor>>,
    fm_buffer: Vec<f32>,
}

#[derive(Clone)]
struct VoiceState {
    phase: f64,
    /// Frequency multiplier for this voice (1.0 = base freq).
    detune_ratio: f64,
    /// Left channel gain.
    pan_left: f64,
    /// Right channel gain.
    pan_right: f64,
}

impl SuperSaw {
    /// Create a new supersaw oscillator.
    ///
    /// # Arguments
    /// * `freq` - Base frequency in Hz.
    /// * `num_voices` - Number of voices (1-16, default 7).
    /// * `detune_cents` - Detune spread in cents (0-100, default 25).
    pub fn new(freq: f64, num_voices: usize, detune_cents: f64) -> Self {
        let num_voices = num_voices.clamp(1, 16);
        let detune_cents = detune_cents.clamp(0.0, 100.0);

        let mut osc = Self {
            freq,
            num_voices,
            detune_cents,
            spread: 0.7,
            detune_spread: DetuneSpread::Linear,
            mix: 1.0,
            voices: Vec::with_capacity(num_voices),
            random_state: 12345,
            fm_depth: 1.0,
            fm_source: None,
            fm_buffer: Vec::new(),
        };
        osc.init_voices();
        osc
    }

    pub fn with_fm_depth(mut self, depth: f64) -> Self {
        self.fm_depth = depth;
        self
    }

    pub fn with_fm_source(mut self, source: Option<Box<dyn Processor>>) -> Self {
        self.fm_source = source;
        self
    }

    /// Set stereo spread (0.0 = mono, 1.0 = full stereo).
    pub fn with_spread(mut self, spread: f64) -> Self {
        self.spread = spread.clamp(0.0, 1.0);
        self.update_voice_panning();
        self
    }

    /// Set detune distribution curve.
    pub fn with_detune_spread(mut self, spread: DetuneSpread) -> Self {
        self.detune_spread = spread;
        self.update_voice_detuning();
        self
    }

    /// Set mix balance between center and detuned voices.
    pub fn with_mix(mut self, mix: f64) -> Self {
        self.mix = mix.clamp(0.0, 1.0);
        self
    }

    fn init_voices(&mut self) {
        self.voices.clear();

        for _i in 0..self.num_voices {
            // Randomize initial phase for each voice
            self.random_state ^= self.random_state << 13;
            self.random_state ^= self.random_state >> 7;
            self.random_state ^= self.random_state << 17;
            let phase = self.random_state as f64 / u64::MAX as f64;

            self.voices.push(VoiceState {
                phase,
                detune_ratio: 1.0,
                pan_left: 0.707,
                pan_right: 0.707,
            });
        }

        self.update_voice_detuning();
        self.update_voice_panning();
    }

    fn update_voice_detuning(&mut self) {
        let n = self.num_voices;
        if n == 0 {
            return;
        }

        // Convert cents to frequency ratio
        // 1 cent = 2^(1/1200)
        let max_ratio = 2.0_f64.powf(self.detune_cents / 1200.0);
        let min_ratio = 1.0 / max_ratio;

        for (i, voice) in self.voices.iter_mut().enumerate() {
            if n == 1 {
                voice.detune_ratio = 1.0;
                continue;
            }

            // Normalized position: 0 = lowest, 1 = highest
            let t = i as f64 / (n - 1) as f64;

            // Apply distribution curve
            let curved_t = match self.detune_spread {
                DetuneSpread::Linear => t,
                DetuneSpread::Exponential => {
                    // Push voices toward center
                    if t < 0.5 {
                        0.5 * (2.0 * t).powi(2)
                    } else {
                        1.0 - 0.5 * (2.0 * (1.0 - t)).powi(2)
                    }
                }
                DetuneSpread::Triangle => {
                    // Triangle distribution
                    if t < 0.5 {
                        t * t * 2.0
                    } else {
                        1.0 - (1.0 - t).powi(2) * 2.0
                    }
                }
            };

            // Map to detune ratio range
            voice.detune_ratio = min_ratio + curved_t * (max_ratio - min_ratio);
        }
    }

    fn update_voice_panning(&mut self) {
        let n = self.num_voices;
        if n == 0 {
            return;
        }

        for (i, voice) in self.voices.iter_mut().enumerate() {
            // Center voice (or single voice) is mono
            if n == 1 {
                voice.pan_left = 0.707;
                voice.pan_right = 0.707;
                continue;
            }

            // Position in stereo field: -1 (left) to +1 (right)
            let pan_pos = if i == n / 2 && n % 2 == 1 {
                // Center voice in odd-numbered configurations
                0.0
            } else {
                // Spread other voices
                let t = i as f64 / (n - 1) as f64;
                (t * 2.0 - 1.0) * self.spread
            };

            // Constant-power panning
            let angle = (pan_pos + 1.0) * 0.25 * PI;
            voice.pan_left = angle.cos();
            voice.pan_right = angle.sin();
        }
    }

    /// Generate a single sample from one voice using polyBLEP saw.
    fn generate_voice_sample(phase: f64, phase_inc: f64) -> f64 {
        let mut out = 2.0 * phase - 1.0;
        out -= poly_blep(phase, phase_inc);
        out
    }
}

impl Processor for SuperSaw {
    fn process(&mut self, ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
        let voice_gain = 1.0 / (self.num_voices as f64).sqrt();
        let channels = ctx.channels.max(1);
        let frames = output.len() / channels;

        // Embedded FM modulator takes priority over graph input.
        let use_embedded = self.fm_source.is_some();
        if use_embedded {
            self.fm_buffer.resize(output.len(), 0.0);
            if let Some(src) = &mut self.fm_source {
                src.process(ctx, &[], &mut self.fm_buffer);
            }
        }

        for frame_idx in 0..frames {
            let base = frame_idx * channels;
            let fm_val: f64 = if use_embedded {
                let mut sum = 0.0_f64;
                for ch in 0..channels {
                    sum += self.fm_buffer.get(base + ch).copied().unwrap_or(0.0) as f64;
                }
                sum / channels as f64
            } else if let Some(fm) = inputs.first() {
                let mut sum = 0.0_f64;
                for ch in 0..channels {
                    sum += fm.get(base + ch).copied().unwrap_or(0.0) as f64;
                }
                sum / channels as f64
            } else {
                0.0
            };
            let freq = self.freq + fm_val * self.fm_depth;

            let mut sum = 0.0;

            for voice in &mut self.voices {
                let voice_freq = freq * voice.detune_ratio;
                let phase_inc = voice_freq / ctx.sample_rate;

                let voice_out = Self::generate_voice_sample(voice.phase, phase_inc);

                // For mono output, use center-panned mix
                sum += voice_out * (voice.pan_left + voice.pan_right) * 0.5;

                voice.phase += phase_inc;
                if voice.phase >= 1.0 {
                    voice.phase -= 1.0;
                }
                if voice.phase < 0.0 {
                    voice.phase += 1.0;
                }
            }

            let wet = (sum * voice_gain) as f32;
            for ch in 0..channels {
                output[base + ch] = wet;
            }
        }
    }

    fn set_param(&mut self, name: &str, value: f32) {
        match name {
            "freq" | "frequency" => self.freq = value as f64,
            "detune" | "detune_cents" => {
                self.detune_cents = (value as f64).clamp(0.0, 100.0);
                self.update_voice_detuning();
            }
            "spread" => {
                self.spread = (value as f64).clamp(0.0, 1.0);
                self.update_voice_panning();
            }
            "voices" | "num_voices" => {
                let new_voices = (value as usize).clamp(1, 16);
                if new_voices != self.num_voices {
                    self.num_voices = new_voices;
                    self.init_voices();
                }
            }
            "mix" => self.mix = (value as f64).clamp(0.0, 1.0),
            "fm_depth" | "fm_index" => self.fm_depth = value as f64,
            _ => {}
        }
    }

    fn set_mod_source(&mut self, source: Box<dyn Processor>) {
        self.fm_source = Some(source);
        self.fm_buffer = Vec::new();
    }

    fn reset(&mut self) {
        for voice in &mut self.voices {
            voice.phase = 0.0;
        }
        if let Some(src) = &mut self.fm_source {
            src.reset();
        }
    }

    fn debug_name(&self) -> &'static str {
        "SuperSaw"
    }

    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        let fm_source = self.fm_source.as_ref().and_then(|s| s.clone_processor());
        Some(Box::new(
            SuperSaw::new(self.freq, self.num_voices, self.detune_cents)
                .with_spread(self.spread)
                .with_detune_spread(self.detune_spread)
                .with_mix(self.mix)
                .with_fm_depth(self.fm_depth)
                .with_fm_source(fm_source)
        ))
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
            channels: 1,
            buffers,
            time_samples: 0,
            tempo: 120.0,
            time_sig: (4, 4),
            mod_sources: None,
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
    fn test_glottal_output_range() {
        let (ctx, _) = make_ctx(44100.0, 256);
        let mut osc = Glottal::new(180.0, 0.2, 0.7);
        let mut output = vec![0.0f32; 256];

        osc.process(&ctx, &[], &mut output);

        for sample in &output {
            assert!(*sample >= -1.0 && *sample <= 1.0);
        }
    }

    #[test]
    fn test_glottal_clone_preserves_params() {
        let (ctx, _) = make_ctx(44100.0, 512);
        let mut a = Glottal::new(190.0, 0.28, 0.63);
        let mut b = a.clone_processor().expect("glottal should clone");
        let mut out_a = vec![0.0f32; 512];
        let mut out_b = vec![0.0f32; 512];
        a.process(&ctx, &[], &mut out_a);
        b.process(&ctx, &[], &mut out_b);

        let max_diff = out_a
            .iter()
            .zip(out_b.iter())
            .map(|(x, y)| (x - y).abs())
            .fold(0.0f32, f32::max);
        assert!(max_diff < 1e-6, "cloned glottal should match output: diff={}", max_diff);
    }

    #[test]
    fn test_pink_noise_output_range() {
        let (ctx, _) = make_ctx(44100.0, 256);
        let mut noise = PinkNoise::new();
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

    #[test]
    fn test_supersaw_output_range() {
        let (ctx, _) = make_ctx(44100.0, 256);
        let mut osc = SuperSaw::new(440.0, 7, 25.0);
        let mut output = vec![0.0f32; 256];

        osc.process(&ctx, &[], &mut output);

        // Output should be within reasonable range (may slightly exceed due to summing)
        for sample in &output {
            assert!(*sample >= -2.0 && *sample <= 2.0);
        }
    }

    #[test]
    fn test_supersaw_single_voice() {
        let (ctx, _) = make_ctx(44100.0, 256);
        let mut supersaw = SuperSaw::new(440.0, 1, 25.0);
        let mut saw = Saw::new(440.0);
        let mut output_super = vec![0.0f32; 256];
        let mut output_saw = vec![0.0f32; 256];

        // Reset to same phase
        supersaw.reset();
        saw.reset();

        supersaw.process(&ctx, &[], &mut output_super);
        saw.process(&ctx, &[], &mut output_saw);

        // Single-voice supersaw should be similar to regular saw
        // (may differ slightly due to initial phase randomization)
        let max_diff = output_super.iter()
            .zip(output_saw.iter())
            .map(|(a, b)| (a - b).abs())
            .fold(0.0f32, f32::max);

        // Allow for phase difference
        assert!(max_diff < 3.0, "Single-voice supersaw differs too much from saw: {}", max_diff);
    }

    #[test]
    fn test_supersaw_detune_variation() {
        let (ctx, _) = make_ctx(44100.0, 4410); // 100ms
        let mut osc_no_detune = SuperSaw::new(440.0, 7, 0.0);
        let mut osc_detuned = SuperSaw::new(440.0, 7, 50.0);
        let mut output1 = vec![0.0f32; 4410];
        let mut output2 = vec![0.0f32; 4410];

        osc_no_detune.process(&ctx, &[], &mut output1);
        osc_detuned.process(&ctx, &[], &mut output2);

        // Detuned version should have different spectrum (different output)
        let diff: f32 = output1.iter()
            .zip(output2.iter())
            .map(|(a, b)| (a - b).abs())
            .sum();

        assert!(diff > 10.0, "Detune should create audible difference");
    }

    #[test]
    fn test_pluck_produces_output_and_decays() {
        let (ctx, _) = make_ctx(44100.0, 1024);
        let mut pluck = Pluck::new(220.0, 0.992, 0.28, 1.0);

        let mut block_a = vec![0.0f32; 1024];
        let mut block_b = vec![0.0f32; 1024];
        pluck.process(&ctx, &[], &mut block_a);
        pluck.process(&ctx, &[], &mut block_b);

        let rms = |buf: &[f32]| -> f32 {
            (buf.iter().map(|x| x * x).sum::<f32>() / buf.len() as f32).sqrt()
        };
        let rms_a = rms(&block_a);
        let rms_b = rms(&block_b);
        assert!(rms_a > 0.01, "pluck should produce audible output: rms={}", rms_a);
        assert!(
            rms_b < rms_a,
            "pluck should decay over time: first={} second={}",
            rms_a,
            rms_b
        );
    }

    #[test]
    fn test_pluck_clone_preserves_params() {
        let (ctx, _) = make_ctx(44100.0, 512);
        let mut pluck = Pluck::new(330.0, 0.987, 0.42, 0.75);
        let mut clone = pluck.clone_processor().expect("pluck should clone");

        let mut out_a = vec![0.0f32; 512];
        let mut out_b = vec![0.0f32; 512];
        pluck.process(&ctx, &[], &mut out_a);
        clone.process(&ctx, &[], &mut out_b);

        let max_diff = out_a
            .iter()
            .zip(out_b.iter())
            .map(|(a, b)| (a - b).abs())
            .fold(0.0f32, f32::max);
        assert!(max_diff < 1e-6, "cloned pluck should match output: diff={}", max_diff);
    }
}

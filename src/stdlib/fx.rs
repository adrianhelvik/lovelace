//! Audio effects.
//!
//! Delay, reverb, compressor, drive, and chorus effects.

use std::f64::consts::PI;

use crate::audio::graph::{Processor, ProcessContext};

/// Simple delay effect.
pub struct Delay {
    buffer: Vec<f32>,
    write_pos: usize,
    delay_samples: usize,
    delay_time: f64,
    feedback: f64,
    mix: f64,
    sample_rate: f64,
}

impl Delay {
    const MAX_DELAY_SECONDS: f64 = 2.0;

    /// Create a new delay with time in seconds.
    pub fn new(time: f64, feedback: f64, mix: f64) -> Self {
        let sample_rate = 44100.0;
        // Allocate for up to MAX_DELAY_SECONDS at the initial sample rate.
        let max_samples = Self::max_delay_samples(sample_rate).max(2);
        let delay_samples = Self::clamp_delay_samples(time, sample_rate, max_samples);

        Self {
            buffer: vec![0.0; max_samples],
            write_pos: 0,
            delay_samples,
            delay_time: time,
            feedback: feedback.clamp(0.0, 0.99),
            mix: mix.clamp(0.0, 1.0),
            sample_rate,
        }
    }

    fn max_delay_samples(sample_rate: f64) -> usize {
        (Self::MAX_DELAY_SECONDS * sample_rate).round() as usize
    }

    fn clamp_delay_samples(delay_time: f64, sample_rate: f64, max_samples: usize) -> usize {
        let max_delay = max_samples.saturating_sub(1).max(1);
        let raw = (delay_time.max(0.0) * sample_rate) as usize;
        raw.clamp(1, max_delay)
    }

    fn rebuild_buffer_for_sample_rate(&mut self, sample_rate: f64) {
        let new_len = Self::max_delay_samples(sample_rate).max(2);
        if self.buffer.len() != new_len {
            self.buffer = vec![0.0; new_len];
            self.write_pos = 0;
        } else if self.write_pos >= new_len {
            self.write_pos = 0;
        }
    }

    fn recalculate_delay(&mut self) {
        self.delay_samples = Self::clamp_delay_samples(
            self.delay_time,
            self.sample_rate,
            self.buffer.len(),
        );
    }
}

impl Processor for Delay {
    fn process(&mut self, ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
        if self.sample_rate != ctx.sample_rate {
            self.sample_rate = ctx.sample_rate;
            self.rebuild_buffer_for_sample_rate(self.sample_rate);
            self.recalculate_delay();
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
            "time" | "delay" => {
                self.delay_time = value as f64;
                self.recalculate_delay();
            }
            "feedback" | "fb" => self.feedback = (value as f64).clamp(0.0, 0.99),
            "mix" | "wet" => self.mix = (value as f64).clamp(0.0, 1.0),
            _ => {}
        }
    }

    fn reset(&mut self) {
        self.buffer.fill(0.0);
        self.write_pos = 0;
    }

    fn debug_name(&self) -> &'static str {
        "Delay"
    }

    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        Some(Box::new(Delay::new(self.delay_time, self.feedback, self.mix)))
    }
}

/// Simple reverb using Schroeder algorithm.
pub struct Reverb {
    // Comb filters
    comb_buffers: [Vec<f32>; 4],
    comb_write: [usize; 4],
    comb_filter_state: [f32; 4],
    comb_feedback: f64,

    // Allpass filters
    ap_buffers: [Vec<f32>; 2],
    ap_write: [usize; 2],
    allpass_gain: f32,
    diffusion: f64,

    // Early reflection spacing before dense tail buildup.
    predelay_buffer: Vec<f32>,
    predelay_write: usize,
    predelay_time: f64,
    predelay_is_manual: bool,

    size: f64,
    damping: f64,
    mix: f64,
    sample_rate: f64,
}

impl Reverb {
    const COMB_BASE_TIMES: [f64; 4] = [1557.0, 1617.0, 1491.0, 1422.0];
    const AP_BASE_TIMES: [f64; 2] = [225.0, 556.0];
    const PREDELAY_AUTO_MIN_SEC: f64 = 0.004;
    const PREDELAY_AUTO_MAX_SEC: f64 = 0.028;
    const PREDELAY_MAX_SEC: f64 = 0.120;

    pub fn new(size: f64, damping: f64, mix: f64) -> Self {
        Self::with_sample_rate(size, damping, mix, 44100.0)
    }

    /// Set allpass diffusion (0.0..1.0).
    pub fn with_diffusion(mut self, diffusion: f64) -> Self {
        self.diffusion = diffusion.clamp(0.0, 1.0);
        self.update_allpass_gain();
        self
    }

    /// Override predelay explicitly in seconds.
    pub fn with_predelay(mut self, predelay_sec: f64) -> Self {
        self.predelay_time = predelay_sec.clamp(0.0, Self::PREDELAY_MAX_SEC);
        self.predelay_is_manual = true;
        self.rebuild_delay_lines();
        self
    }

    fn allpass_gain_from_params(diffusion: f64, size: f64) -> f32 {
        let d = diffusion.clamp(0.0, 1.0);
        let room_norm = ((size.clamp(0.1, 2.0) - 0.1) / 1.9).clamp(0.0, 1.0);
        // Larger rooms can sustain denser diffusion without metallic ringing.
        let max_gain = 0.55 + 0.30 * room_norm; // [0.55, 0.85]
        (d * max_gain).clamp(0.0, 0.90) as f32
    }

    fn update_allpass_gain(&mut self) {
        self.allpass_gain = Self::allpass_gain_from_params(self.diffusion, self.size);
    }

    fn default_predelay_seconds(size: f64) -> f64 {
        let room_norm = ((size.clamp(0.1, 2.0) - 0.1) / 1.9).clamp(0.0, 1.0);
        Self::PREDELAY_AUTO_MIN_SEC + room_norm * (Self::PREDELAY_AUTO_MAX_SEC - Self::PREDELAY_AUTO_MIN_SEC)
    }

    fn delay_len(base_samples: f64, size: f64, sample_rate: f64) -> usize {
        let scale = size.clamp(0.1, 2.0);
        let sr_ratio = sample_rate / 44100.0;
        ((base_samples * scale * sr_ratio).round() as usize).max(1)
    }

    fn rebuild_delay_lines(&mut self) {
        let c0 = Self::delay_len(Self::COMB_BASE_TIMES[0], self.size, self.sample_rate);
        let c1 = Self::delay_len(Self::COMB_BASE_TIMES[1], self.size, self.sample_rate);
        let c2 = Self::delay_len(Self::COMB_BASE_TIMES[2], self.size, self.sample_rate);
        let c3 = Self::delay_len(Self::COMB_BASE_TIMES[3], self.size, self.sample_rate);
        let a0 = Self::delay_len(Self::AP_BASE_TIMES[0], self.size, self.sample_rate);
        let a1 = Self::delay_len(Self::AP_BASE_TIMES[1], self.size, self.sample_rate);
        let predelay_len = ((self.predelay_time * self.sample_rate).round() as usize).max(1);

        self.comb_buffers = [
            vec![0.0; c0],
            vec![0.0; c1],
            vec![0.0; c2],
            vec![0.0; c3],
        ];
        self.ap_buffers = [vec![0.0; a0], vec![0.0; a1]];
        self.predelay_buffer = vec![0.0; predelay_len];
        self.comb_write = [0; 4];
        self.comb_filter_state = [0.0; 4];
        self.ap_write = [0; 2];
        self.predelay_write = 0;
    }

    fn with_sample_rate(size: f64, damping: f64, mix: f64, sample_rate: f64) -> Self {
        let mut reverb = Self {
            comb_buffers: [vec![0.0; 1], vec![0.0; 1], vec![0.0; 1], vec![0.0; 1]],
            comb_write: [0; 4],
            comb_filter_state: [0.0; 4],
            comb_feedback: 0.84,

            ap_buffers: [vec![0.0; 1], vec![0.0; 1]],
            ap_write: [0; 2],
            allpass_gain: 0.0,
            diffusion: 0.75,
            predelay_buffer: vec![0.0; 1],
            predelay_write: 0,
            predelay_time: Self::default_predelay_seconds(size),
            predelay_is_manual: false,

            size: size.clamp(0.1, 2.0),
            damping: damping.clamp(0.0, 1.0),
            mix: mix.clamp(0.0, 1.0),
            sample_rate,
        };
        reverb.update_allpass_gain();
        reverb.rebuild_delay_lines();
        reverb
    }

    fn process_comb(&mut self, idx: usize, input: f32) -> f32 {
        let buf = &mut self.comb_buffers[idx];
        let write = &mut self.comb_write[idx];

        let delayed = buf[*write];
        // Frequency-dependent decay in the feedback loop: higher damping means
        // stronger low-pass smoothing for a darker reverb tail.
        let filtered =
            delayed * (1.0 - self.damping as f32) + self.comb_filter_state[idx] * self.damping as f32;
        self.comb_filter_state[idx] = filtered;
        buf[*write] = input + filtered * self.comb_feedback as f32;

        *write = (*write + 1) % buf.len();
        delayed
    }

    fn process_allpass(&mut self, idx: usize, input: f32) -> f32 {
        let buf = &mut self.ap_buffers[idx];
        let write = &mut self.ap_write[idx];
        let g = self.allpass_gain;

        // Schroeder allpass:
        // y[n] = d[n] - g * x[n]
        // d[n+N] = x[n] + g * y[n]
        let delayed = buf[*write];
        let output = delayed - g * input;
        buf[*write] = input + g * output;

        *write = (*write + 1) % buf.len();
        output
    }

    fn process_predelay(&mut self, input: f32) -> f32 {
        let delayed = self.predelay_buffer[self.predelay_write];
        self.predelay_buffer[self.predelay_write] = input;
        self.predelay_write = (self.predelay_write + 1) % self.predelay_buffer.len();
        delayed
    }
}

impl Processor for Reverb {
    fn process(&mut self, ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
        if self.sample_rate != ctx.sample_rate {
            self.sample_rate = ctx.sample_rate;
            self.rebuild_delay_lines();
        }

        let input = inputs.first().map(|i| *i).unwrap_or(&[]);

        for (i, sample) in output.iter_mut().enumerate() {
            let dry = input.get(i).copied().unwrap_or(0.0);
            let predelayed = self.process_predelay(dry);

            // Sum comb filter outputs
            let mut wet = 0.0;
            for j in 0..4 {
                wet += self.process_comb(j, predelayed);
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
            "size" | "room" => {
                let new_size = (value as f64).clamp(0.1, 2.0);
                if self.size != new_size {
                    self.size = new_size;
                    if !self.predelay_is_manual {
                        self.predelay_time = Self::default_predelay_seconds(self.size);
                    }
                    self.update_allpass_gain();
                    self.rebuild_delay_lines();
                }
            }
            "damping" | "damp" => self.damping = (value as f64).clamp(0.0, 1.0),
            "mix" | "wet" => self.mix = (value as f64).clamp(0.0, 1.0),
            "diffusion" | "diff" => {
                self.diffusion = (value as f64).clamp(0.0, 1.0);
                self.update_allpass_gain();
            }
            "predelay" | "pre_delay" | "pre" => {
                self.predelay_time = (value as f64).clamp(0.0, Self::PREDELAY_MAX_SEC);
                self.predelay_is_manual = true;
                self.rebuild_delay_lines();
            }
            "predelay_ms" | "pre_ms" => {
                self.predelay_time = ((value as f64) * 0.001).clamp(0.0, Self::PREDELAY_MAX_SEC);
                self.predelay_is_manual = true;
                self.rebuild_delay_lines();
            }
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
        self.predelay_buffer.fill(0.0);
        self.comb_write = [0; 4];
        self.comb_filter_state = [0.0; 4];
        self.ap_write = [0; 2];
        self.predelay_write = 0;
    }

    fn debug_name(&self) -> &'static str {
        "Reverb"
    }

    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        let mut cloned = Reverb::with_sample_rate(self.size, self.damping, self.mix, self.sample_rate);
        cloned.diffusion = self.diffusion;
        cloned.predelay_time = self.predelay_time;
        cloned.predelay_is_manual = self.predelay_is_manual;
        cloned.update_allpass_gain();
        cloned.rebuild_delay_lines();
        Some(Box::new(cloned))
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

    pub fn with_makeup(mut self, makeup: f64) -> Self {
        self.makeup = makeup;
        self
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

    fn debug_name(&self) -> &'static str {
        "Compressor"
    }

    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        let mut cloned = Compressor::new(self.threshold, self.ratio, self.attack, self.release);
        cloned.makeup = self.makeup;
        Some(Box::new(cloned))
    }
}

/// Noise gate: attenuates low-level signal while preserving transients.
pub struct Gate {
    threshold_db: f64,
    attack: f64,  // seconds
    release: f64, // seconds
    range: f64,   // 0.0 = full mute when closed, 1.0 = no attenuation
    mix: f64,
    envelope: f64,
    sample_rate: f64,
}

impl Gate {
    pub fn new(threshold_db: f64, attack: f64, release: f64, range: f64, mix: f64) -> Self {
        Self {
            threshold_db: threshold_db.clamp(-80.0, 0.0),
            attack: attack.clamp(0.0001, 0.2),
            release: release.clamp(0.001, 1.0),
            range: range.clamp(0.0, 1.0),
            mix: mix.clamp(0.0, 1.0),
            envelope: 0.0,
            sample_rate: 44100.0,
        }
    }

    fn db_to_linear(db: f64) -> f64 {
        10.0_f64.powf(db / 20.0)
    }
}

impl Processor for Gate {
    fn process(&mut self, ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
        self.sample_rate = ctx.sample_rate;
        let threshold = Self::db_to_linear(self.threshold_db).max(1e-6);
        let attack_coef = (-1.0 / (self.attack * self.sample_rate.max(1.0))).exp();
        let release_coef = (-1.0 / (self.release * self.sample_rate.max(1.0))).exp();

        let input = inputs.first().map(|i| *i).unwrap_or(&[]);
        for (i, sample) in output.iter_mut().enumerate() {
            let dry = input.get(i).copied().unwrap_or(0.0);
            let detector = dry.abs() as f64;
            let target = if detector >= threshold { 1.0 } else { 0.0 };

            let coef = if target > self.envelope {
                attack_coef
            } else {
                release_coef
            };
            self.envelope = coef * self.envelope + (1.0 - coef) * target;

            let gain = self.range + (1.0 - self.range) * self.envelope;
            let wet = dry * gain as f32;
            *sample = dry * (1.0 - self.mix as f32) + wet * self.mix as f32;
        }
    }

    fn set_param(&mut self, name: &str, value: f32) {
        match name {
            "threshold" | "thresh" => self.threshold_db = (value as f64).clamp(-80.0, 0.0),
            "attack" => self.attack = (value as f64).clamp(0.0001, 0.2),
            "release" => self.release = (value as f64).clamp(0.001, 1.0),
            "range" | "floor" => self.range = (value as f64).clamp(0.0, 1.0),
            "mix" | "wet" => self.mix = (value as f64).clamp(0.0, 1.0),
            _ => {}
        }
    }

    fn reset(&mut self) {
        self.envelope = 0.0;
    }

    fn debug_name(&self) -> &'static str {
        "Gate"
    }

    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        Some(Box::new(Gate::new(
            self.threshold_db,
            self.attack,
            self.release,
            self.range,
            self.mix,
        )))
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

    pub fn with_mix(mut self, mix: f64) -> Self {
        self.mix = mix.clamp(0.0, 1.0);
        self
    }
}

impl Processor for Drive {
    fn process(&mut self, _ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
        let input = inputs.first().map(|i| *i).unwrap_or(&[]);
        let amount = self.amount as f32;
        let drive = 1.0 + amount;
        let normalize = drive.tanh().max(1e-6);
        let transparent = amount <= f32::EPSILON;

        for (i, sample) in output.iter_mut().enumerate() {
            let dry = input.get(i).copied().unwrap_or(0.0);

            // Keep amount=0 fully transparent while normalizing wet output
            // so higher drive doesn't collapse output level unpredictably.
            let wet = if transparent {
                dry
            } else {
                (dry * drive).tanh() / normalize
            };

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

    fn debug_name(&self) -> &'static str {
        "Drive"
    }

    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        let mut cloned = Drive::new(self.amount);
        cloned.mix = self.mix;
        Some(Box::new(cloned))
    }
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

    fn modulated_delay_samples(&self, lfo: f64) -> f64 {
        // Preserve the same chorus timing in milliseconds across sample rates.
        let sr_scale = self.sample_rate / 44100.0;
        let base_delay = 20.0 * sr_scale;
        let depth = self.depth * sr_scale;
        base_delay + depth * (1.0 + lfo) * 0.5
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
            let delay = self.modulated_delay_samples(lfo);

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

    fn debug_name(&self) -> &'static str {
        "Chorus"
    }

    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        Some(Box::new(Chorus::new(self.rate, self.depth, self.mix)))
    }
}

/// Amplitude modulation effect.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TremoloShape {
    #[default]
    Sine,
    Triangle,
    Square,
}

impl TremoloShape {
    pub fn from_str(s: &str) -> Self {
        match s.to_lowercase().as_str() {
            "triangle" | "tri" => TremoloShape::Triangle,
            "square" | "sq" | "chop" | "gate" => TremoloShape::Square,
            _ => TremoloShape::Sine,
        }
    }
}

pub struct Tremolo {
    rate: f64,  // Hz
    depth: f64, // 0..1
    mix: f64,
    shape: TremoloShape,
    phase: f64,
    sample_rate: f64,
}

impl Tremolo {
    pub fn new(rate: f64, depth: f64, mix: f64) -> Self {
        Self {
            rate: rate.clamp(0.05, 20.0),
            depth: depth.clamp(0.0, 1.0),
            mix: mix.clamp(0.0, 1.0),
            shape: TremoloShape::Sine,
            phase: 0.0,
            sample_rate: 44100.0,
        }
    }

    pub fn with_shape(mut self, shape: TremoloShape) -> Self {
        self.shape = shape;
        self
    }

    fn lfo(&self) -> f64 {
        match self.shape {
            TremoloShape::Sine => 0.5 * (1.0 + (self.phase * 2.0 * PI).sin()),
            TremoloShape::Triangle => {
                if self.phase < 0.5 {
                    self.phase * 2.0
                } else {
                    (1.0 - self.phase) * 2.0
                }
            }
            TremoloShape::Square => {
                if self.phase < 0.5 { 1.0 } else { 0.0 }
            }
        }
    }
}

impl Processor for Tremolo {
    fn process(&mut self, ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
        self.sample_rate = ctx.sample_rate.max(1.0);
        let phase_inc = self.rate / self.sample_rate;
        let input = inputs.first().map(|i| *i).unwrap_or(&[]);

        for (i, sample) in output.iter_mut().enumerate() {
            let dry = input.get(i).copied().unwrap_or(0.0);
            let lfo = self.lfo();
            let gain = (1.0 - self.depth) + self.depth * lfo;
            let wet = dry * gain as f32;
            *sample = dry * (1.0 - self.mix as f32) + wet * self.mix as f32;

            self.phase += phase_inc;
            if self.phase >= 1.0 {
                self.phase -= 1.0;
            }
        }
    }

    fn set_param(&mut self, name: &str, value: f32) {
        match name {
            "rate" | "freq" | "speed" => self.rate = (value as f64).clamp(0.05, 20.0),
            "depth" | "amount" => self.depth = (value as f64).clamp(0.0, 1.0),
            "mix" | "wet" => self.mix = (value as f64).clamp(0.0, 1.0),
            _ => {}
        }
    }

    fn reset(&mut self) {
        self.phase = 0.0;
    }

    fn debug_name(&self) -> &'static str {
        "Tremolo"
    }

    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        Some(Box::new(Tremolo::new(self.rate, self.depth, self.mix).with_shape(self.shape)))
    }
}

/// Pitch modulation effect using a short modulated delay line.
pub struct Vibrato {
    buffer: Vec<f32>,
    write_pos: usize,
    rate: f64,      // Hz
    depth: f64,     // seconds
    mix: f64,
    phase: f64,
    sample_rate: f64,
}

impl Vibrato {
    const BASE_DELAY: f64 = 0.005;
    const MAX_DEPTH: f64 = 0.012;
    const EXTRA_HEADROOM: f64 = 0.002;

    pub fn new(rate: f64, depth: f64, mix: f64) -> Self {
        let sample_rate = 44100.0;
        let buffer_len = Self::buffer_len_for_sample_rate(sample_rate);
        Self {
            buffer: vec![0.0; buffer_len],
            write_pos: 0,
            rate: rate.clamp(0.05, 12.0),
            depth: depth.clamp(0.0, Self::MAX_DEPTH),
            mix: mix.clamp(0.0, 1.0),
            phase: 0.0,
            sample_rate,
        }
    }

    fn buffer_len_for_sample_rate(sample_rate: f64) -> usize {
        ((Self::BASE_DELAY + Self::MAX_DEPTH + Self::EXTRA_HEADROOM) * sample_rate)
            .round()
            .max(2.0) as usize
    }

    fn rebuild_buffer_for_sample_rate(&mut self, sample_rate: f64) {
        let new_len = Self::buffer_len_for_sample_rate(sample_rate);
        if self.buffer.len() != new_len {
            self.buffer = vec![0.0; new_len];
            self.write_pos = 0;
        } else if self.write_pos >= new_len {
            self.write_pos = 0;
        }
    }

    fn read_interpolated(&self, delay_samples: f64) -> f32 {
        let pos = if self.write_pos as f64 >= delay_samples {
            self.write_pos as f64 - delay_samples
        } else {
            self.buffer.len() as f64 - delay_samples + self.write_pos as f64
        };

        let idx0 = pos as usize % self.buffer.len();
        let idx1 = (idx0 + 1) % self.buffer.len();
        let frac = pos - pos.floor();

        self.buffer[idx0] * (1.0 - frac) as f32 + self.buffer[idx1] * frac as f32
    }

    fn modulated_delay_samples(&self, lfo: f64) -> f64 {
        let base = Self::BASE_DELAY * self.sample_rate;
        let depth = self.depth * self.sample_rate;
        (base + depth * (0.5 + 0.5 * lfo)).max(1.0)
    }
}

impl Processor for Vibrato {
    fn process(&mut self, ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
        if self.sample_rate != ctx.sample_rate {
            self.sample_rate = ctx.sample_rate;
            self.rebuild_buffer_for_sample_rate(self.sample_rate);
        }

        let phase_inc = self.rate / self.sample_rate.max(1.0);
        let input = inputs.first().map(|i| *i).unwrap_or(&[]);

        for (i, sample) in output.iter_mut().enumerate() {
            let dry = input.get(i).copied().unwrap_or(0.0);

            self.buffer[self.write_pos] = dry;
            self.write_pos = (self.write_pos + 1) % self.buffer.len();

            let lfo = (self.phase * 2.0 * PI).sin();
            let delay = self.modulated_delay_samples(lfo);
            let wet = self.read_interpolated(delay);

            self.phase += phase_inc;
            if self.phase >= 1.0 {
                self.phase -= 1.0;
            }

            *sample = dry * (1.0 - self.mix as f32) + wet * self.mix as f32;
        }
    }

    fn set_param(&mut self, name: &str, value: f32) {
        match name {
            "rate" | "freq" | "speed" => self.rate = (value as f64).clamp(0.05, 12.0),
            "depth" | "detune" | "mod" => self.depth = (value as f64).clamp(0.0, Self::MAX_DEPTH),
            "depth_ms" => self.depth = ((value as f64) * 0.001).clamp(0.0, Self::MAX_DEPTH),
            "mix" | "wet" => self.mix = (value as f64).clamp(0.0, 1.0),
            _ => {}
        }
    }

    fn reset(&mut self) {
        self.buffer.fill(0.0);
        self.write_pos = 0;
        self.phase = 0.0;
    }

    fn debug_name(&self) -> &'static str {
        "Vibrato"
    }

    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        Some(Box::new(Vibrato::new(self.rate, self.depth, self.mix)))
    }
}

/// Vocal doubler / ADT-style effect using dual modulated short delays.
pub struct Doubler {
    buffer: Vec<f32>,
    write_pos: usize,
    delay_time: f64, // seconds
    depth: f64,      // seconds
    rate: f64,       // Hz
    mix: f64,
    phase: f64,
    sample_rate: f64,
}

impl Doubler {
    const MAX_DELAY_TIME: f64 = 0.080;
    const MAX_DEPTH: f64 = 0.020;
    const STATIC_SPREAD: f64 = 0.0015; // 1.5ms static separation between taps

    pub fn new(delay_time: f64, depth: f64, rate: f64, mix: f64) -> Self {
        let sample_rate = 44100.0;
        let buffer_len = Self::buffer_len_for_sample_rate(sample_rate);
        Self {
            buffer: vec![0.0; buffer_len],
            write_pos: 0,
            delay_time: delay_time.clamp(0.005, Self::MAX_DELAY_TIME),
            depth: depth.clamp(0.0, Self::MAX_DEPTH),
            rate: rate.clamp(0.05, 6.0),
            mix: mix.clamp(0.0, 1.0),
            phase: 0.0,
            sample_rate,
        }
    }

    fn buffer_len_for_sample_rate(sample_rate: f64) -> usize {
        ((Self::MAX_DELAY_TIME + Self::MAX_DEPTH + Self::STATIC_SPREAD) * sample_rate)
            .round()
            .max(2.0) as usize
    }

    fn rebuild_buffer_for_sample_rate(&mut self, sample_rate: f64) {
        let new_len = Self::buffer_len_for_sample_rate(sample_rate);
        if self.buffer.len() != new_len {
            self.buffer = vec![0.0; new_len];
            self.write_pos = 0;
        } else if self.write_pos >= new_len {
            self.write_pos = 0;
        }
    }

    fn read_interpolated(&self, delay_samples: f64) -> f32 {
        let pos = if self.write_pos as f64 >= delay_samples {
            self.write_pos as f64 - delay_samples
        } else {
            self.buffer.len() as f64 - delay_samples + self.write_pos as f64
        };

        let idx0 = pos as usize % self.buffer.len();
        let idx1 = (idx0 + 1) % self.buffer.len();
        let frac = pos - pos.floor();

        self.buffer[idx0] * (1.0 - frac) as f32 + self.buffer[idx1] * frac as f32
    }

    fn tap_delays_samples(&self, lfo: f64) -> (f64, f64) {
        let base = (self.delay_time * self.sample_rate).max(1.0);
        let depth = (self.depth * self.sample_rate).max(0.0);
        let spread = (Self::STATIC_SPREAD * self.sample_rate).max(1.0);

        let d1 = (base + spread + depth * (0.5 + 0.5 * lfo)).max(1.0);
        let d2 = (base - spread + depth * (0.5 - 0.5 * lfo)).max(1.0);
        (d1, d2)
    }
}

impl Processor for Doubler {
    fn process(&mut self, ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
        if self.sample_rate != ctx.sample_rate {
            self.sample_rate = ctx.sample_rate;
            self.rebuild_buffer_for_sample_rate(self.sample_rate);
        }

        let phase_inc = self.rate / self.sample_rate.max(1.0);
        let input = inputs.first().map(|i| *i).unwrap_or(&[]);

        for (i, sample) in output.iter_mut().enumerate() {
            let dry = input.get(i).copied().unwrap_or(0.0);

            self.buffer[self.write_pos] = dry;
            self.write_pos = (self.write_pos + 1) % self.buffer.len();

            let lfo = (self.phase * 2.0 * PI).sin();
            let (delay_a, delay_b) = self.tap_delays_samples(lfo);
            let wet_a = self.read_interpolated(delay_a);
            let wet_b = self.read_interpolated(delay_b);
            let wet = 0.5 * (wet_a + wet_b);

            self.phase += phase_inc;
            if self.phase >= 1.0 {
                self.phase -= 1.0;
            }

            *sample = dry * (1.0 - self.mix as f32) + wet * self.mix as f32;
        }
    }

    fn set_param(&mut self, name: &str, value: f32) {
        match name {
            "time" | "delay" => self.delay_time = (value as f64).clamp(0.005, Self::MAX_DELAY_TIME),
            "depth" | "detune" | "mod" => self.depth = (value as f64).clamp(0.0, Self::MAX_DEPTH),
            "rate" | "speed" => self.rate = (value as f64).clamp(0.05, 6.0),
            "mix" | "wet" => self.mix = (value as f64).clamp(0.0, 1.0),
            _ => {}
        }
    }

    fn reset(&mut self) {
        self.buffer.fill(0.0);
        self.write_pos = 0;
        self.phase = 0.0;
    }

    fn debug_name(&self) -> &'static str {
        "Doubler"
    }

    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        Some(Box::new(Doubler::new(self.delay_time, self.depth, self.rate, self.mix)))
    }
}

/// Bit crusher / sample rate reducer.
pub struct Bitcrush {
    bits: f64,
    rate_reduction: f64,
    mix: f64,
    sample_hold: f32,
    sample_count: usize,
}

impl Bitcrush {
    /// Create a new bitcrusher.
    /// bits: 1-16 (lower = more crushed)
    /// rate_reduction: 1.0-64.0 (higher = more lo-fi)
    pub fn new(bits: f64, rate_reduction: f64) -> Self {
        Self {
            bits: bits.clamp(1.0, 16.0),
            rate_reduction: Self::clamp_rate_reduction(rate_reduction),
            mix: 1.0,
            sample_hold: 0.0,
            sample_count: 0,
        }
    }

    pub fn with_mix(mut self, mix: f64) -> Self {
        self.mix = mix.clamp(0.0, 1.0);
        self
    }

    fn clamp_rate_reduction(rate_reduction: f64) -> f64 {
        rate_reduction.clamp(1.0, 64.0)
    }

    fn normalized_rate_to_reduction(rate: f64) -> f64 {
        let rate = if rate.is_finite() { rate } else { 1.0 };
        // Accept normalized sample-rate values (0..1], where 1 = no reduction.
        // Example: rate=0.5 => hold every 2 samples.
        if rate <= 1.0 {
            let min_rate = 1.0 / 64.0;
            let safe_rate = rate.max(min_rate);
            Self::clamp_rate_reduction(1.0 / safe_rate)
        } else {
            // Backward-compatible absolute reduction factor mode.
            Self::clamp_rate_reduction(rate)
        }
    }
}

impl Processor for Bitcrush {
    fn process(&mut self, _ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
        let input = inputs.first().map(|i| *i).unwrap_or(&[]);

        let levels = (2.0_f64.powf(self.bits) - 1.0) as f32;
        let hold_period = self.rate_reduction.round().max(1.0) as usize;
        let mix = self.mix as f32;

        for (i, sample) in output.iter_mut().enumerate() {
            let dry = input.get(i).copied().unwrap_or(0.0);

            // Sample rate reduction (sample-and-hold)
            if self.sample_count == 0 {
                // Bit depth reduction - quantize to fewer levels
                self.sample_hold = (dry * levels).round() / levels;
            }

            self.sample_count = (self.sample_count + 1) % hold_period.max(1);

            let wet = self.sample_hold;
            *sample = dry * (1.0 - mix) + wet * mix;
        }
    }

    fn set_param(&mut self, name: &str, value: f32) {
        match name {
            "bits" | "depth" => self.bits = (value as f64).clamp(1.0, 16.0),
            "rate" => self.rate_reduction = Self::normalized_rate_to_reduction(value as f64),
            "reduction" => self.rate_reduction = Self::clamp_rate_reduction(value as f64),
            "mix" | "wet" => self.mix = (value as f64).clamp(0.0, 1.0),
            _ => {}
        }
    }

    fn reset(&mut self) {
        self.sample_hold = 0.0;
        self.sample_count = 0;
    }

    fn debug_name(&self) -> &'static str {
        "Bitcrush"
    }

    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        let mut cloned = Bitcrush::new(self.bits, self.rate_reduction);
        cloned.mix = self.mix;
        Some(Box::new(cloned))
    }
}

/// Soft saturation (tape/tube-style).
pub struct Saturate {
    amount: f64,
    mode: SaturateMode,
    mix: f64,
}

#[derive(Clone, Copy)]
pub enum SaturateMode {
    Tape,
    Tube,
    Hard,
}

impl Saturate {
    pub fn new(amount: f64) -> Self {
        Self {
            amount: amount.clamp(0.0, 1.0),
            mode: SaturateMode::Tape,
            mix: 1.0,
        }
    }

    pub fn with_mode(mut self, mode: SaturateMode) -> Self {
        self.mode = mode;
        self
    }

    pub fn with_mix(mut self, mix: f64) -> Self {
        self.mix = mix.clamp(0.0, 1.0);
        self
    }
}

impl Processor for Saturate {
    fn process(&mut self, _ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
        let input = inputs.first().map(|i| *i).unwrap_or(&[]);

        for (i, sample) in output.iter_mut().enumerate() {
            let dry = input.get(i).copied().unwrap_or(0.0);

            // Pre-gain based on amount
            let gained = dry * (1.0 + self.amount as f32 * 3.0);

            let wet = match self.mode {
                SaturateMode::Tape => {
                    // Tape saturation: soft, warm clipping with asymmetry
                    let x = gained;
                    if x >= 0.0 {
                        1.0 - (-x * 1.5).exp()
                    } else {
                        -1.0 + (x * 1.2).exp()
                    }
                }
                SaturateMode::Tube => {
                    // Tube saturation: even harmonics, smooth
                    let x = gained;
                    x / (1.0 + x.abs()).sqrt()
                }
                SaturateMode::Hard => {
                    // Hard clipping
                    gained.clamp(-1.0, 1.0)
                }
            };

            *sample = dry * (1.0 - self.mix as f32) + wet * self.mix as f32;
        }
    }

    fn set_param(&mut self, name: &str, value: f32) {
        match name {
            "amount" | "drive" | "saturation" => self.amount = (value as f64).clamp(0.0, 1.0),
            "mix" | "wet" => self.mix = (value as f64).clamp(0.0, 1.0),
            "mode" => {
                self.mode = match value as i32 {
                    0 => SaturateMode::Tape,
                    1 => SaturateMode::Tube,
                    _ => SaturateMode::Hard,
                }
            }
            _ => {}
        }
    }

    fn reset(&mut self) {}

    fn debug_name(&self) -> &'static str {
        "Saturate"
    }

    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        let mut cloned = Saturate::new(self.amount).with_mode(self.mode);
        cloned.mix = self.mix;
        Some(Box::new(cloned))
    }
}

/// Harmonic exciter: high-band extraction + nonlinear enhancement mixed back in.
pub struct Exciter {
    amount: f64,
    cutoff: f64,
    mix: f64,
    color: f64,
    sample_rate: f64,
    hp_x1: f32,
    hp_y1: f32,
    hp2_x1: f32,
    hp2_y1: f32,
}

impl Exciter {
    pub fn new(amount: f64, cutoff: f64, mix: f64) -> Self {
        Self {
            amount: amount.clamp(0.0, 1.0),
            cutoff: cutoff.clamp(500.0, 12000.0),
            mix: mix.clamp(0.0, 1.0),
            color: 0.5,
            sample_rate: 44100.0,
            hp_x1: 0.0,
            hp_y1: 0.0,
            hp2_x1: 0.0,
            hp2_y1: 0.0,
        }
    }

    pub fn with_color(mut self, color: f64) -> Self {
        self.color = color.clamp(0.0, 1.0);
        self
    }

    fn highpass_alpha(&self) -> f64 {
        let sr = self.sample_rate.max(1.0);
        let fc = self.cutoff.clamp(20.0, sr * 0.45);
        let rc = 1.0 / (2.0 * PI * fc);
        let dt = 1.0 / sr;
        rc / (rc + dt)
    }
}

impl Processor for Exciter {
    fn process(&mut self, ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
        self.sample_rate = ctx.sample_rate;
        let alpha = self.highpass_alpha() as f32;
        let amount = self.amount as f32;
        let mix = self.mix as f32;
        let color = self.color as f32;
        let even_bias = (color - 0.5) * (0.30 * (0.35 + amount * 0.65));
        let harmonic_gain = amount * (0.55 + 0.45 * color);

        let input = inputs.first().map(|i| *i).unwrap_or(&[]);

        for (i, sample) in output.iter_mut().enumerate() {
            let dry = input.get(i).copied().unwrap_or(0.0);

            // Two cascaded one-pole highpass stages reduce low-band bleed into
            // the nonlinear path.
            let high1 = alpha * (self.hp_y1 + dry - self.hp_x1);
            self.hp_x1 = dry;
            self.hp_y1 = high1;
            let high = alpha * (self.hp2_y1 + high1 - self.hp2_x1);
            self.hp2_x1 = high1;
            self.hp2_y1 = high;

            // Nonlinear enhancement from the high band only.
            // `color` introduces controlled asymmetry to tilt odd/even balance.
            let drive = 1.0 + amount * 14.0;
            let shaped = (high * drive + even_bias).tanh() - even_bias.tanh();
            let harmonic = (shaped - high) * harmonic_gain;
            let wet = dry + harmonic;

            *sample = dry * (1.0 - mix) + wet * mix;
        }
    }

    fn set_param(&mut self, name: &str, value: f32) {
        match name {
            "amount" | "drive" | "harmonics" => {
                self.amount = (value as f64).clamp(0.0, 1.0);
            }
            "freq" | "cutoff" | "tone" => {
                self.cutoff = (value as f64).clamp(500.0, 12000.0);
            }
            "mix" | "wet" => {
                self.mix = (value as f64).clamp(0.0, 1.0);
            }
            "color" | "character" | "bias" => {
                self.color = (value as f64).clamp(0.0, 1.0);
            }
            _ => {}
        }
    }

    fn reset(&mut self) {
        self.hp_x1 = 0.0;
        self.hp_y1 = 0.0;
        self.hp2_x1 = 0.0;
        self.hp2_y1 = 0.0;
    }

    fn debug_name(&self) -> &'static str {
        "Exciter"
    }

    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        Some(Box::new(
            Exciter::new(self.amount, self.cutoff, self.mix).with_color(self.color),
        ))
    }
}

/// De-esser: dynamic attenuation of high-frequency sibilance.
pub struct DeEsser {
    cutoff: f64,
    threshold_db: f64,
    ratio: f64,
    attack: f64,
    release: f64,
    mix: f64,
    sample_rate: f64,
    hp_x1: f32,
    hp_y1: f32,
    envelope: f32,
}

impl DeEsser {
    pub fn new(cutoff: f64, threshold_db: f64, ratio: f64, attack: f64, release: f64, mix: f64) -> Self {
        Self {
            cutoff: cutoff.clamp(2000.0, 12000.0),
            threshold_db: threshold_db.clamp(-60.0, -3.0),
            ratio: ratio.clamp(1.0, 20.0),
            attack: attack.clamp(0.0005, 0.05),
            release: release.clamp(0.005, 0.4),
            mix: mix.clamp(0.0, 1.0),
            sample_rate: 44100.0,
            hp_x1: 0.0,
            hp_y1: 0.0,
            envelope: 0.0,
        }
    }

    fn highpass_alpha(&self) -> f64 {
        let sr = self.sample_rate.max(1.0);
        let fc = self.cutoff.clamp(20.0, sr * 0.45);
        let rc = 1.0 / (2.0 * PI * fc);
        let dt = 1.0 / sr;
        rc / (rc + dt)
    }

    fn time_coeff(time_sec: f64, sample_rate: f64) -> f32 {
        (-1.0 / (time_sec.max(1e-4) * sample_rate.max(1.0))).exp() as f32
    }
}

impl Processor for DeEsser {
    fn process(&mut self, ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
        self.sample_rate = ctx.sample_rate;

        let alpha = self.highpass_alpha() as f32;
        let attack_coeff = Self::time_coeff(self.attack, self.sample_rate);
        let release_coeff = Self::time_coeff(self.release, self.sample_rate);
        let threshold_lin = 10.0_f32.powf(self.threshold_db as f32 / 20.0).max(1e-6);
        let ratio_factor = 1.0_f32 - (1.0_f32 / self.ratio as f32);
        let mix = self.mix as f32;
        let input = inputs.first().map(|i| *i).unwrap_or(&[]);

        for (i, sample) in output.iter_mut().enumerate() {
            let dry = input.get(i).copied().unwrap_or(0.0);

            // Isolate the sibilance band with a one-pole highpass detector path.
            let high = alpha * (self.hp_y1 + dry - self.hp_x1);
            self.hp_x1 = dry;
            self.hp_y1 = high;

            let detector = high.abs();
            let coeff = if detector > self.envelope {
                attack_coeff
            } else {
                release_coeff
            };
            self.envelope = coeff * self.envelope + (1.0 - coeff) * detector;

            let mut gain = 1.0_f32;
            if self.envelope > threshold_lin {
                let over = (self.envelope / threshold_lin).max(1.0 + f32::EPSILON);
                let over_db = 20.0 * over.log10();
                let reduction_db = over_db * ratio_factor;
                gain = 10.0_f32.powf(-reduction_db / 20.0);
            }

            let wet = dry - high + high * gain;
            *sample = dry * (1.0 - mix) + wet * mix;
        }
    }

    fn set_param(&mut self, name: &str, value: f32) {
        match name {
            "cutoff" | "freq" | "tone" => self.cutoff = (value as f64).clamp(2000.0, 12000.0),
            "threshold" | "thresh" | "sensitivity" => {
                self.threshold_db = (value as f64).clamp(-60.0, -3.0)
            }
            "ratio" => self.ratio = (value as f64).clamp(1.0, 20.0),
            "attack" => self.attack = (value as f64).clamp(0.0005, 0.05),
            "release" => self.release = (value as f64).clamp(0.005, 0.4),
            "mix" | "wet" => self.mix = (value as f64).clamp(0.0, 1.0),
            _ => {}
        }
    }

    fn reset(&mut self) {
        self.hp_x1 = 0.0;
        self.hp_y1 = 0.0;
        self.envelope = 0.0;
    }

    fn debug_name(&self) -> &'static str {
        "DeEsser"
    }

    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        Some(Box::new(DeEsser::new(
            self.cutoff,
            self.threshold_db,
            self.ratio,
            self.attack,
            self.release,
            self.mix,
        )))
    }
}

/// Transient shaper: independent attack/sustain emphasis control.
pub struct Transient {
    attack: f64,
    sustain: f64,
    mix: f64,
    sample_rate: f64,
    env_fast: f32,
    env_slow: f32,
}

impl Transient {
    pub fn new(attack: f64, sustain: f64, mix: f64) -> Self {
        Self {
            attack: attack.clamp(-1.0, 2.0),
            sustain: sustain.clamp(-1.0, 2.0),
            mix: mix.clamp(0.0, 1.0),
            sample_rate: 44100.0,
            env_fast: 0.0,
            env_slow: 0.0,
        }
    }

    fn coeff(time_sec: f64, sample_rate: f64) -> f32 {
        (-1.0 / (time_sec.max(1e-4) * sample_rate.max(1.0))).exp() as f32
    }
}

impl Processor for Transient {
    fn process(&mut self, ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
        self.sample_rate = ctx.sample_rate;
        let fast_coeff = Self::coeff(0.003, self.sample_rate);
        let slow_coeff = Self::coeff(0.060, self.sample_rate);
        let attack_amt = self.attack as f32;
        let sustain_amt = self.sustain as f32;
        let mix = self.mix as f32;
        let input = inputs.first().map(|i| *i).unwrap_or(&[]);

        for (i, sample) in output.iter_mut().enumerate() {
            let dry = input.get(i).copied().unwrap_or(0.0);
            let level = dry.abs();

            self.env_fast = fast_coeff * self.env_fast + (1.0 - fast_coeff) * level;
            self.env_slow = slow_coeff * self.env_slow + (1.0 - slow_coeff) * level;

            // Normalize by slow envelope so shaping responds consistently across levels.
            let delta = self.env_fast - self.env_slow;
            let norm = delta / (self.env_slow + 0.02);
            let attack_term = norm.max(0.0);
            let sustain_term = (-norm).max(0.0);

            let gain = ((1.0 + attack_amt * attack_term) * (1.0 + sustain_amt * sustain_term))
                .clamp(0.0, 4.0);
            let wet = dry * gain;
            *sample = dry * (1.0 - mix) + wet * mix;
        }
    }

    fn set_param(&mut self, name: &str, value: f32) {
        match name {
            "attack" | "punch" => self.attack = (value as f64).clamp(-1.0, 2.0),
            "sustain" | "body" => self.sustain = (value as f64).clamp(-1.0, 2.0),
            "mix" | "wet" => self.mix = (value as f64).clamp(0.0, 1.0),
            _ => {}
        }
    }

    fn reset(&mut self) {
        self.env_fast = 0.0;
        self.env_slow = 0.0;
    }

    fn debug_name(&self) -> &'static str {
        "Transient"
    }

    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        Some(Box::new(Transient::new(self.attack, self.sustain, self.mix)))
    }
}

/// Parametric EQ with low shelf, high shelf, and peak bands.
pub struct Eq {
    low_shelf_freq: f64,
    low_shelf_gain: f64,
    high_shelf_freq: f64,
    high_shelf_gain: f64,
    // Peak bands (freq, gain, q)
    bands: Vec<EqBand>,
    sample_rate: f64,
    // Filter state (biquads)
    low_shelf_state: [f64; 2],
    high_shelf_state: [f64; 2],
    band_states: Vec<[f64; 2]>,
}

struct EqBand {
    freq: f64,
    gain: f64,
    q: f64,
}

impl Eq {
    /// Create a new parametric EQ.
    pub fn new() -> Self {
        Self {
            low_shelf_freq: 100.0,
            low_shelf_gain: 0.0,
            high_shelf_freq: 8000.0,
            high_shelf_gain: 0.0,
            bands: Vec::new(),
            sample_rate: 44100.0,
            low_shelf_state: [0.0; 2],
            high_shelf_state: [0.0; 2],
            band_states: Vec::new(),
        }
    }

    /// Set low shelf parameters.
    pub fn low_shelf(mut self, freq: f64, gain_db: f64) -> Self {
        self.low_shelf_freq = freq;
        self.low_shelf_gain = gain_db;
        self
    }

    /// Set high shelf parameters.
    pub fn high_shelf(mut self, freq: f64, gain_db: f64) -> Self {
        self.high_shelf_freq = freq;
        self.high_shelf_gain = gain_db;
        self
    }

    /// Add a peak band.
    pub fn add_band(mut self, freq: f64, gain_db: f64, q: f64) -> Self {
        self.bands.push(EqBand {
            freq,
            gain: gain_db,
            q: q.max(0.1),
        });
        self.band_states.push([0.0; 2]);
        self
    }

    fn db_to_linear(db: f64) -> f64 {
        10.0_f64.powf(db / 20.0)
    }

    fn process_biquad(x: f64, state: &mut [f64; 2], b0: f64, b1: f64, b2: f64, a1: f64, a2: f64) -> f64 {
        let y = b0 * x + state[0];
        state[0] = b1 * x - a1 * y + state[1];
        state[1] = b2 * x - a2 * y;
        y
    }
}

impl Processor for Eq {
    fn process(&mut self, ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
        self.sample_rate = ctx.sample_rate;
        let input = inputs.first().map(|i| *i).unwrap_or(&[]);

        // Calculate coefficients for shelves
        let w0_low = 2.0 * PI * self.low_shelf_freq / self.sample_rate;
        let a_low = Self::db_to_linear(self.low_shelf_gain / 2.0);
        let cos_w0_low = w0_low.cos();
        let sin_w0_low = w0_low.sin();
        let alpha_low = sin_w0_low / 2.0 * ((a_low + 1.0 / a_low) * (1.0 / 0.707 - 1.0) + 2.0).sqrt();

        let b0_low = a_low * ((a_low + 1.0) - (a_low - 1.0) * cos_w0_low + 2.0 * a_low.sqrt() * alpha_low);
        let b1_low = 2.0 * a_low * ((a_low - 1.0) - (a_low + 1.0) * cos_w0_low);
        let b2_low = a_low * ((a_low + 1.0) - (a_low - 1.0) * cos_w0_low - 2.0 * a_low.sqrt() * alpha_low);
        let a0_low = (a_low + 1.0) + (a_low - 1.0) * cos_w0_low + 2.0 * a_low.sqrt() * alpha_low;
        let a1_low = -2.0 * ((a_low - 1.0) + (a_low + 1.0) * cos_w0_low);
        let a2_low = (a_low + 1.0) + (a_low - 1.0) * cos_w0_low - 2.0 * a_low.sqrt() * alpha_low;

        // Normalize low shelf
        let b0_low = b0_low / a0_low;
        let b1_low = b1_low / a0_low;
        let b2_low = b2_low / a0_low;
        let a1_low = a1_low / a0_low;
        let a2_low = a2_low / a0_low;

        // High shelf coefficients
        let w0_high = 2.0 * PI * self.high_shelf_freq / self.sample_rate;
        let a_high = Self::db_to_linear(self.high_shelf_gain / 2.0);
        let cos_w0_high = w0_high.cos();
        let sin_w0_high = w0_high.sin();
        let alpha_high = sin_w0_high / 2.0 * ((a_high + 1.0 / a_high) * (1.0 / 0.707 - 1.0) + 2.0).sqrt();

        let b0_high = a_high * ((a_high + 1.0) + (a_high - 1.0) * cos_w0_high + 2.0 * a_high.sqrt() * alpha_high);
        let b1_high = -2.0 * a_high * ((a_high - 1.0) + (a_high + 1.0) * cos_w0_high);
        let b2_high = a_high * ((a_high + 1.0) + (a_high - 1.0) * cos_w0_high - 2.0 * a_high.sqrt() * alpha_high);
        let a0_high = (a_high + 1.0) - (a_high - 1.0) * cos_w0_high + 2.0 * a_high.sqrt() * alpha_high;
        let a1_high = 2.0 * ((a_high - 1.0) - (a_high + 1.0) * cos_w0_high);
        let a2_high = (a_high + 1.0) - (a_high - 1.0) * cos_w0_high - 2.0 * a_high.sqrt() * alpha_high;

        // Normalize high shelf
        let b0_high = b0_high / a0_high;
        let b1_high = b1_high / a0_high;
        let b2_high = b2_high / a0_high;
        let a1_high = a1_high / a0_high;
        let a2_high = a2_high / a0_high;

        // Pre-compute peak band coefficients (Audio EQ Cookbook peaking EQ)
        let band_coeffs: Vec<_> = self.bands.iter().map(|band| {
            let w0 = 2.0 * PI * band.freq / self.sample_rate;
            let a = Self::db_to_linear(band.gain / 2.0);
            let alpha = w0.sin() / (2.0 * band.q);
            let cos_w0 = w0.cos();
            let norm = 1.0 + alpha / a;
            (
                (1.0 + alpha * a) / norm,   // b0
                (-2.0 * cos_w0) / norm,      // b1
                (1.0 - alpha * a) / norm,    // b2
                (-2.0 * cos_w0) / norm,      // a1
                (1.0 - alpha / a) / norm,    // a2
            )
        }).collect();

        for (i, sample) in output.iter_mut().enumerate() {
            let mut x = input.get(i).copied().unwrap_or(0.0) as f64;

            // Apply low shelf if gain is non-zero
            if self.low_shelf_gain.abs() > 0.001 {
                x = Self::process_biquad(x, &mut self.low_shelf_state, b0_low, b1_low, b2_low, a1_low, a2_low);
            }

            // Apply high shelf if gain is non-zero
            if self.high_shelf_gain.abs() > 0.001 {
                x = Self::process_biquad(x, &mut self.high_shelf_state, b0_high, b1_high, b2_high, a1_high, a2_high);
            }

            // Apply peak bands
            for (j, &(b0, b1, b2, a1, a2)) in band_coeffs.iter().enumerate() {
                if self.bands[j].gain.abs() > 0.001 {
                    x = Self::process_biquad(x, &mut self.band_states[j], b0, b1, b2, a1, a2);
                }
            }

            *sample = x as f32;
        }
    }

    fn set_param(&mut self, name: &str, value: f32) {
        match name {
            "low_shelf_freq" => self.low_shelf_freq = (value as f64).clamp(20.0, 500.0),
            "low_shelf_gain" => self.low_shelf_gain = (value as f64).clamp(-24.0, 24.0),
            "high_shelf_freq" => self.high_shelf_freq = (value as f64).clamp(2000.0, 20000.0),
            "high_shelf_gain" => self.high_shelf_gain = (value as f64).clamp(-24.0, 24.0),
            _ => {}
        }
    }

    fn reset(&mut self) {
        self.low_shelf_state = [0.0; 2];
        self.high_shelf_state = [0.0; 2];
        for state in &mut self.band_states {
            *state = [0.0; 2];
        }
    }

    fn debug_name(&self) -> &'static str {
        "Eq"
    }

    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        let mut eq = Eq::new()
            .low_shelf(self.low_shelf_freq, self.low_shelf_gain)
            .high_shelf(self.high_shelf_freq, self.high_shelf_gain);
        for band in &self.bands {
            eq = eq.add_band(band.freq, band.gain, band.q);
        }
        Some(Box::new(eq))
    }
}

impl Default for Eq {
    fn default() -> Self {
        Self::new()
    }
}

/// One-knob tilt EQ.
///
/// Positive amount brightens (boost highs / cut lows), negative amount darkens.
/// Internally this splits the signal into low/high components around a pivot
/// frequency and applies opposite gains.
pub struct TiltEq {
    amount_db: f64,
    pivot_freq: f64,
    mix: f64,
    sample_rate: f64,
    low_state: f64,
    low_coeff: f64,
    needs_update: bool,
}

impl TiltEq {
    pub fn new(amount_db: f64, pivot_freq: f64, mix: f64) -> Self {
        Self {
            amount_db: amount_db.clamp(-24.0, 24.0),
            pivot_freq: pivot_freq.clamp(60.0, 12000.0),
            mix: mix.clamp(0.0, 1.0),
            sample_rate: 44100.0,
            low_state: 0.0,
            low_coeff: 0.0,
            needs_update: true,
        }
    }

    fn db_to_linear(db: f64) -> f64 {
        10.0_f64.powf(db / 20.0)
    }

    fn update_coeff(&mut self) {
        let omega = 2.0 * PI * self.pivot_freq / self.sample_rate.max(1.0);
        self.low_coeff = (-omega).exp().clamp(0.0, 0.999999);
        self.needs_update = false;
    }
}

impl Processor for TiltEq {
    fn process(&mut self, ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
        if self.sample_rate != ctx.sample_rate {
            self.sample_rate = ctx.sample_rate;
            self.needs_update = true;
        }
        if self.needs_update {
            self.update_coeff();
        }

        let input = inputs.first().map(|i| *i).unwrap_or(&[]);
        let a = self.low_coeff;
        let low_gain = Self::db_to_linear(-0.5 * self.amount_db) as f32;
        let high_gain = Self::db_to_linear(0.5 * self.amount_db) as f32;
        let mix = self.mix as f32;
        let dry_mix = 1.0 - mix;

        for (i, sample) in output.iter_mut().enumerate() {
            let dry = input.get(i).copied().unwrap_or(0.0);
            let low = ((1.0 - a) as f32) * dry + (a as f32) * self.low_state as f32;
            self.low_state = low as f64;
            let high = dry - low;
            let wet = low * low_gain + high * high_gain;
            *sample = dry * dry_mix + wet * mix;
        }
    }

    fn set_param(&mut self, name: &str, value: f32) {
        match name {
            "amount" | "tilt" | "db" | "gain" => {
                self.amount_db = (value as f64).clamp(-24.0, 24.0);
            }
            "pivot" | "freq" | "cutoff" => {
                self.pivot_freq = (value as f64).clamp(60.0, 12000.0);
                self.needs_update = true;
            }
            "mix" | "wet" => {
                self.mix = (value as f64).clamp(0.0, 1.0);
            }
            _ => {}
        }
    }

    fn reset(&mut self) {
        self.low_state = 0.0;
    }

    fn debug_name(&self) -> &'static str {
        "TiltEq"
    }

    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        Some(Box::new(TiltEq::new(self.amount_db, self.pivot_freq, self.mix)))
    }
}

/// Brick-wall limiter.
pub struct Limiter {
    ceiling: f64,      // dB
    release: f64,      // seconds
    envelope: f64,
    sample_rate: f64,
}

impl Limiter {
    pub fn new(ceiling: f64, release: f64) -> Self {
        Self {
            ceiling: ceiling.min(0.0),
            release: release.max(0.001),
            envelope: 0.0,
            sample_rate: 44100.0,
        }
    }

    fn db_to_linear(db: f64) -> f64 {
        10.0_f64.powf(db / 20.0)
    }
}

impl Processor for Limiter {
    fn process(&mut self, ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
        self.sample_rate = ctx.sample_rate;
        let input = inputs.first().map(|i| *i).unwrap_or(&[]);

        let ceiling_linear = Self::db_to_linear(self.ceiling);
        let release_coef = (-1.0 / (self.release * self.sample_rate)).exp();

        for (i, sample) in output.iter_mut().enumerate() {
            let x = input.get(i).copied().unwrap_or(0.0);
            let x_abs = x.abs() as f64;

            // Calculate required gain reduction
            let target_envelope = if x_abs > ceiling_linear {
                x_abs / ceiling_linear
            } else {
                1.0
            };

            // Attack is instant (brick-wall), release is smooth
            if target_envelope > self.envelope {
                self.envelope = target_envelope;
            } else {
                self.envelope = release_coef * self.envelope + (1.0 - release_coef) * target_envelope;
            }

            // Apply limiting
            let gain = 1.0 / self.envelope.max(1.0);
            *sample = (x as f64 * gain) as f32;
        }
    }

    fn set_param(&mut self, name: &str, value: f32) {
        match name {
            "ceiling" | "threshold" => self.ceiling = (value as f64).min(0.0),
            "release" => self.release = (value as f64).max(0.001),
            _ => {}
        }
    }

    fn reset(&mut self) {
        self.envelope = 0.0;
    }

    fn debug_name(&self) -> &'static str {
        "Limiter"
    }

    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        Some(Box::new(Limiter::new(self.ceiling, self.release)))
    }
}

/// Flanger effect.
pub struct Flanger {
    buffer: Vec<f32>,
    write_pos: usize,
    rate: f64,
    depth: f64,
    feedback: f64,
    mix: f64,
    phase: f64,
    sample_rate: f64,
}

impl Flanger {
    pub fn new(rate: f64, depth: f64, feedback: f64) -> Self {
        Self {
            buffer: vec![0.0; 4410], // ~100ms
            write_pos: 0,
            rate: rate.clamp(0.05, 5.0),
            depth: depth.clamp(0.0, 1.0),
            feedback: feedback.clamp(0.0, 0.95),
            mix: 0.5,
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

    fn modulated_delay_samples(&self, lfo: f64) -> f64 {
        // Preserve flanger timing (in milliseconds) across sample rates.
        let sr_scale = self.sample_rate / 44100.0;
        let base_delay = 1.0 * sr_scale;
        let max_depth = 200.0 * sr_scale; // ~4.5ms at 44.1kHz
        base_delay + (1.0 + lfo) * 0.5 * self.depth * max_depth
    }
}

impl Processor for Flanger {
    fn process(&mut self, ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
        self.sample_rate = ctx.sample_rate;
        let input = inputs.first().map(|i| *i).unwrap_or(&[]);

        let phase_inc = self.rate / self.sample_rate;

        for (i, sample) in output.iter_mut().enumerate() {
            let dry = input.get(i).copied().unwrap_or(0.0);

            // Calculate modulated delay using triangle LFO for flanger characteristic
            let lfo = (self.phase * 2.0 * PI).sin();
            let delay = self.modulated_delay_samples(lfo);

            // Read delayed sample
            let delayed = self.read_interpolated(delay);

            // Write to buffer with feedback
            self.buffer[self.write_pos] = dry + delayed * self.feedback as f32;
            self.write_pos = (self.write_pos + 1) % self.buffer.len();

            self.phase += phase_inc;
            if self.phase >= 1.0 {
                self.phase -= 1.0;
            }

            // Mix
            *sample = dry * (1.0 - self.mix as f32) + delayed * self.mix as f32;
        }
    }

    fn set_param(&mut self, name: &str, value: f32) {
        match name {
            "rate" | "freq" => self.rate = (value as f64).clamp(0.05, 5.0),
            "depth" => self.depth = (value as f64).clamp(0.0, 1.0),
            "feedback" | "fb" => self.feedback = (value as f64).clamp(0.0, 0.95),
            "mix" | "wet" => self.mix = (value as f64).clamp(0.0, 1.0),
            _ => {}
        }
    }

    fn reset(&mut self) {
        self.buffer.fill(0.0);
        self.write_pos = 0;
        self.phase = 0.0;
    }

    fn debug_name(&self) -> &'static str {
        "Flanger"
    }

    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        let mut cloned = Flanger::new(self.rate, self.depth, self.feedback);
        cloned.mix = self.mix;
        Some(Box::new(cloned))
    }
}

/// Phaser effect.
pub struct Phaser {
    allpass_states: Vec<[f64; 2]>,
    rate: f64,
    depth: f64,
    stages: usize,
    feedback: f64,
    mix: f64,
    phase: f64,
    last_output: f64,
    sample_rate: f64,
}

impl Phaser {
    pub fn new(rate: f64, depth: f64, stages: usize) -> Self {
        let stages = stages.clamp(2, 12);
        Self {
            allpass_states: vec![[0.0; 2]; stages],
            rate: rate.clamp(0.05, 5.0),
            depth: depth.clamp(0.0, 1.0),
            stages,
            feedback: 0.5,
            mix: 0.5,
            phase: 0.0,
            last_output: 0.0,
            sample_rate: 44100.0,
        }
    }

    fn process_allpass(x: f64, state: &mut [f64; 2], coef: f64) -> f64 {
        let y = -coef * x + state[0] + coef * state[1];
        state[0] = x;
        state[1] = y;
        y
    }
}

impl Processor for Phaser {
    fn process(&mut self, ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
        self.sample_rate = ctx.sample_rate;
        let input = inputs.first().map(|i| *i).unwrap_or(&[]);

        let phase_inc = self.rate / self.sample_rate;

        for (i, sample) in output.iter_mut().enumerate() {
            let dry = input.get(i).copied().unwrap_or(0.0);

            // LFO modulates the allpass frequency
            let lfo = (self.phase * 2.0 * PI).sin();
            let min_freq = 200.0;
            let max_freq = 4000.0;
            let freq = min_freq + (1.0 + lfo) * 0.5 * self.depth * (max_freq - min_freq);

            // Calculate allpass coefficient
            let w0 = 2.0 * PI * freq / self.sample_rate;
            let coef = (w0.tan() - 1.0) / (w0.tan() + 1.0);

            // Apply cascaded allpass filters
            let mut x = dry as f64 + self.last_output * self.feedback;
            for state in &mut self.allpass_states {
                x = Self::process_allpass(x, state, coef);
            }
            self.last_output = x;

            self.phase += phase_inc;
            if self.phase >= 1.0 {
                self.phase -= 1.0;
            }

            // Mix
            *sample = dry * (1.0 - self.mix as f32) + x as f32 * self.mix as f32;
        }
    }

    fn set_param(&mut self, name: &str, value: f32) {
        match name {
            "rate" | "freq" => self.rate = (value as f64).clamp(0.05, 5.0),
            "depth" => self.depth = (value as f64).clamp(0.0, 1.0),
            "feedback" | "fb" => self.feedback = (value as f64).clamp(0.0, 0.95),
            "mix" | "wet" => self.mix = (value as f64).clamp(0.0, 1.0),
            _ => {}
        }
    }

    fn reset(&mut self) {
        for state in &mut self.allpass_states {
            *state = [0.0; 2];
        }
        self.phase = 0.0;
        self.last_output = 0.0;
    }

    fn debug_name(&self) -> &'static str {
        "Phaser"
    }

    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        let mut cloned = Phaser::new(self.rate, self.depth, self.stages);
        cloned.feedback = self.feedback;
        cloned.mix = self.mix;
        Some(Box::new(cloned))
    }
}

/// Wavefolder effect for aggressive harmonic distortion.
///
/// Folds the waveform back on itself when it exceeds a threshold,
/// creating complex harmonic content essential for aggressive bass sounds.
pub struct Wavefolder {
    /// Fold amount (1.0 = single fold, higher = more folds).
    amount: f64,
    /// Symmetry (-1.0 to 1.0, 0.0 = symmetric).
    symmetry: f64,
    /// Dry/wet mix (0.0 = dry, 1.0 = wet).
    mix: f64,
    /// Oversampling factor (1, 2, or 4).
    oversample: usize,
    /// DC blocker state.
    dc_state: [f64; 2],
    /// Previous dry sample for sub-sample interpolation.
    prev_input: f64,
}

impl Wavefolder {
    /// Create a new wavefolder.
    ///
    /// # Arguments
    /// * `amount` - Fold amount (1.0 - 10.0). Higher values create more folds.
    pub fn new(amount: f64) -> Self {
        Self {
            amount: amount.clamp(1.0, 10.0),
            symmetry: 0.0,
            mix: 1.0,
            oversample: 1,
            dc_state: [0.0; 2],
            prev_input: 0.0,
        }
    }

    /// Set symmetry (-1.0 to 1.0).
    pub fn with_symmetry(mut self, symmetry: f64) -> Self {
        self.symmetry = symmetry.clamp(-1.0, 1.0);
        self
    }

    /// Set dry/wet mix.
    pub fn with_mix(mut self, mix: f64) -> Self {
        self.mix = mix.clamp(0.0, 1.0);
        self
    }

    /// Enable oversampling for reduced aliasing.
    pub fn with_oversample(mut self, factor: usize) -> Self {
        self.oversample = factor.clamp(1, 4);
        self
    }

    /// Sine-based wavefold algorithm.
    /// Folds signal by wrapping through sine function.
    #[inline]
    fn fold(x: f64, amount: f64) -> f64 {
        // Scale input by fold amount
        let scaled = x * amount;

        // Use sine for smooth folding
        // The sine naturally wraps the signal, creating folds
        (scaled * PI * 0.5).sin()
    }

    /// Apply asymmetric wavefold with symmetry parameter.
    #[inline]
    fn asymmetric_fold(x: f64, amount: f64, symmetry: f64) -> f64 {
        // Apply asymmetry by adjusting fold amount for positive/negative
        let asym = symmetry * 0.5;
        if x >= 0.0 {
            Self::fold(x, amount * (1.0 + asym))
        } else {
            Self::fold(x, amount * (1.0 - asym))
        }
    }

    /// DC blocking filter to remove DC offset introduced by asymmetric folding.
    #[inline]
    fn dc_block(&mut self, x: f64) -> f64 {
        // Simple first-order DC blocker
        const COEF: f64 = 0.995;
        let y = x - self.dc_state[0] + COEF * self.dc_state[1];
        self.dc_state[0] = x;
        self.dc_state[1] = y;
        y
    }
}

impl Processor for Wavefolder {
    fn process(&mut self, _ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
        let input = inputs.first().copied().unwrap_or(&[]);
        let os = self.oversample.clamp(1, 4);
        let os_inv = 1.0 / os as f64;

        for (i, sample) in output.iter_mut().enumerate() {
            let dry = input.get(i).copied().unwrap_or(0.0) as f64;

            // Optional oversampling: interpolate sub-samples between previous
            // and current input, fold at the higher rate, then average.
            let mut wet_sum = 0.0;
            for sub in 0..os {
                let t = (sub + 1) as f64 * os_inv;
                let x = self.prev_input + (dry - self.prev_input) * t;
                let folded = if self.symmetry.abs() < 0.01 {
                    Self::fold(x, self.amount)
                } else {
                    Self::asymmetric_fold(x, self.amount, self.symmetry)
                };
                wet_sum += folded;
            }
            self.prev_input = dry;
            let wet = wet_sum * os_inv;

            // DC block the folded signal
            let wet = self.dc_block(wet);

            // Mix
            *sample = (dry * (1.0 - self.mix) + wet * self.mix) as f32;
        }
    }

    fn set_param(&mut self, name: &str, value: f32) {
        match name {
            "amount" | "fold" | "folds" => self.amount = (value as f64).clamp(1.0, 10.0),
            "symmetry" | "sym" => self.symmetry = (value as f64).clamp(-1.0, 1.0),
            "mix" | "wet" => self.mix = (value as f64).clamp(0.0, 1.0),
            "oversample" | "os" => self.oversample = (value as usize).clamp(1, 4),
            _ => {}
        }
    }

    fn reset(&mut self) {
        self.dc_state = [0.0; 2];
        self.prev_input = 0.0;
    }

    fn debug_name(&self) -> &'static str {
        "Wavefolder"
    }

    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        Some(Box::new(
            Wavefolder::new(self.amount)
                .with_symmetry(self.symmetry)
                .with_mix(self.mix)
                .with_oversample(self.oversample)
        ))
    }
}

/// Stutter/glitch effect for rhythmic buffer manipulation.
///
/// Captures audio into a buffer and replays it with various patterns,
/// creating the characteristic glitchy, stuttering effects of modern electronic music.
pub struct Stutter {
    /// Circular buffer for audio capture.
    buffer: Vec<f32>,
    /// Write position in buffer.
    write_pos: usize,
    /// Read position in buffer.
    read_pos: usize,
    /// Stutter length in samples.
    stutter_length: usize,
    /// Number of samples until next retrigger.
    retrigger_countdown: usize,
    /// Retrigger interval in samples.
    retrigger_samples: usize,
    /// Playback direction.
    direction: StutterDirection,
    /// Current direction state (for ping-pong).
    current_forward: bool,
    /// Is stuttering active?
    active: bool,
    /// Crossfade length in samples.
    crossfade_length: usize,
    /// Crossfade position.
    crossfade_pos: usize,
    /// Previous sample for crossfade.
    crossfade_from: f32,
    /// Mix amount (0.0 = bypass, 1.0 = full effect).
    mix: f64,
    /// Sample rate for tempo sync.
    sample_rate: f64,
}

/// Stutter playback direction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum StutterDirection {
    #[default]
    Forward,
    Reverse,
    PingPong,
}

impl StutterDirection {
    pub fn from_str(s: &str) -> Self {
        match s.to_lowercase().as_str() {
            "reverse" | "rev" | "backwards" => StutterDirection::Reverse,
            "pingpong" | "ping-pong" | "pp" => StutterDirection::PingPong,
            _ => StutterDirection::Forward,
        }
    }
}

impl Stutter {
    /// Create a new stutter effect.
    ///
    /// # Arguments
    /// * `length_samples` - Length of stutter in samples.
    /// * `retrigger_samples` - Interval between retriggers in samples.
    pub fn new(length_samples: usize, retrigger_samples: usize) -> Self {
        // Allocate buffer for up to 2 seconds at 48kHz
        let max_samples = 96000;
        let length = length_samples.min(max_samples);
        let retrigger = retrigger_samples.max(1);

        Self {
            buffer: vec![0.0; max_samples],
            write_pos: 0,
            read_pos: 0,
            stutter_length: length,
            retrigger_countdown: retrigger,
            retrigger_samples: retrigger,
            direction: StutterDirection::Forward,
            current_forward: true,
            active: true,
            crossfade_length: 64, // ~1.5ms at 44.1kHz
            crossfade_pos: 0,
            crossfade_from: 0.0,
            mix: 1.0,
            sample_rate: 44100.0,
        }
    }

    /// Create with tempo-synced parameters.
    ///
    /// # Arguments
    /// * `length_beats` - Length in beats (e.g., 0.25 for 1/16 note).
    /// * `retrigger_beats` - Retrigger interval in beats.
    /// * `tempo` - BPM.
    /// * `sample_rate` - Sample rate in Hz.
    pub fn tempo_synced(length_beats: f64, retrigger_beats: f64, tempo: f64, sample_rate: f64) -> Self {
        let beat_samples = (60.0 / tempo) * sample_rate;
        let length_samples = (length_beats * beat_samples) as usize;
        let retrigger_samples = (retrigger_beats * beat_samples) as usize;
        Self::new(length_samples, retrigger_samples)
    }

    /// Set playback direction.
    pub fn with_direction(mut self, direction: StutterDirection) -> Self {
        self.direction = direction;
        self.current_forward = direction != StutterDirection::Reverse;
        self
    }

    /// Set mix amount.
    pub fn with_mix(mut self, mix: f64) -> Self {
        self.mix = mix.clamp(0.0, 1.0);
        self
    }

    fn retrigger(&mut self) {
        // Store sample for crossfade
        self.crossfade_from = self.buffer[self.read_pos % self.buffer.len()];
        self.crossfade_pos = 0;

        // Reset read position
        match self.direction {
            StutterDirection::Forward => {
                self.read_pos = self.write_pos.saturating_sub(self.stutter_length);
                self.current_forward = true;
            }
            StutterDirection::Reverse => {
                self.read_pos = self.write_pos;
                self.current_forward = false;
            }
            StutterDirection::PingPong => {
                if self.current_forward {
                    self.read_pos = self.write_pos;
                    self.current_forward = false;
                } else {
                    self.read_pos = self.write_pos.saturating_sub(self.stutter_length);
                    self.current_forward = true;
                }
            }
        }

        self.retrigger_countdown = self.retrigger_samples;
    }
}

impl Processor for Stutter {
    fn process(&mut self, ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
        self.sample_rate = ctx.sample_rate;
        let input = inputs.first().copied().unwrap_or(&[]);

        let buf_len = self.buffer.len();

        for (i, sample) in output.iter_mut().enumerate() {
            let dry = input.get(i).copied().unwrap_or(0.0);

            // Always write to buffer (continuous capture)
            let write_idx = self.write_pos % buf_len;
            self.buffer[write_idx] = dry;
            self.write_pos = (self.write_pos + 1) % buf_len;

            if !self.active {
                *sample = dry;
                continue;
            }

            // Read from buffer
            let read_idx = self.read_pos % buf_len;
            let mut wet = self.buffer[read_idx];

            // Apply crossfade at retrigger points
            if self.crossfade_pos < self.crossfade_length {
                let fade = self.crossfade_pos as f32 / self.crossfade_length as f32;
                wet = self.crossfade_from * (1.0 - fade) + wet * fade;
                self.crossfade_pos += 1;
            }

            // Advance read position
            if self.current_forward {
                self.read_pos = (self.read_pos + 1) % buf_len;
            } else {
                self.read_pos = if self.read_pos > 0 {
                    self.read_pos - 1
                } else {
                    buf_len - 1
                };
            }

            // Check for retrigger
            self.retrigger_countdown = self.retrigger_countdown.saturating_sub(1);
            if self.retrigger_countdown == 0 {
                self.retrigger();
            }

            // Mix
            *sample = dry * (1.0 - self.mix as f32) + wet * self.mix as f32;
        }
    }

    fn set_param(&mut self, name: &str, value: f32) {
        match name {
            "length" | "stutter_length" => {
                self.stutter_length = ((value as f64) * self.sample_rate) as usize;
                self.stutter_length = self.stutter_length.clamp(1, self.buffer.len() - 1);
            }
            "retrigger" | "retrigger_rate" => {
                self.retrigger_samples = ((value as f64) * self.sample_rate) as usize;
                self.retrigger_samples = self.retrigger_samples.max(1);
            }
            "direction" | "dir" => {
                self.direction = match value as i32 {
                    1 => StutterDirection::Reverse,
                    2 => StutterDirection::PingPong,
                    _ => StutterDirection::Forward,
                };
            }
            "active" | "on" => self.active = value > 0.5,
            "mix" | "wet" => self.mix = (value as f64).clamp(0.0, 1.0),
            _ => {}
        }
    }

    fn reset(&mut self) {
        self.buffer.fill(0.0);
        self.write_pos = 0;
        self.read_pos = 0;
        self.retrigger_countdown = self.retrigger_samples;
        self.crossfade_pos = self.crossfade_length; // No crossfade at start
    }

    fn debug_name(&self) -> &'static str {
        "Stutter"
    }

    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        Some(Box::new(
            Stutter::new(self.stutter_length, self.retrigger_samples)
                .with_direction(self.direction)
                .with_mix(self.mix)
        ))
    }
}

/// Granular pitch shifter.
///
/// Uses two read heads with crossfading to shift pitch by a given number of semitones.
pub struct PitchShift {
    buffer: Vec<f32>,
    write_pos: usize,
    read_pos_a: f64,
    read_pos_b: f64,
    pitch_ratio: f64,
    grain_size: usize,
    grain_pos: usize,
    sample_rate: f64,
}

impl PitchShift {
    /// Create a new pitch shifter.
    ///
    /// # Arguments
    /// * `semitones` - Number of semitones to shift (positive = up, negative = down).
    /// * `sample_rate` - Sample rate in Hz.
    pub fn new(semitones: f64, sample_rate: f64) -> Self {
        let pitch_ratio = 2.0_f64.powf(semitones / 12.0);
        let grain_size = (0.02 * sample_rate) as usize; // 20ms grains
        let buf_size = grain_size * 4;

        Self {
            buffer: vec![0.0; buf_size],
            write_pos: 0,
            read_pos_a: 0.0,
            read_pos_b: grain_size as f64 / 2.0,
            pitch_ratio,
            grain_size,
            grain_pos: 0,
            sample_rate,
        }
    }

    fn read_interpolated(&self, pos: f64) -> f32 {
        let buf_len = self.buffer.len();
        let idx = pos.rem_euclid(buf_len as f64);
        let i0 = idx as usize % buf_len;
        let i1 = (i0 + 1) % buf_len;
        let frac = idx - idx.floor();
        self.buffer[i0] * (1.0 - frac) as f32 + self.buffer[i1] * frac as f32
    }

    fn crossfade_gain(pos: usize, grain_size: usize) -> f32 {
        // Hann window for smooth crossfade
        let phase = pos as f64 / grain_size as f64;
        (PI * phase).sin() as f32
    }
}

impl Processor for PitchShift {
    fn process(&mut self, ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
        self.sample_rate = ctx.sample_rate;
        let input = inputs.first().copied().unwrap_or(&[]);
        let buf_len = self.buffer.len();

        for (i, sample) in output.iter_mut().enumerate() {
            let dry = input.get(i).copied().unwrap_or(0.0);

            self.buffer[self.write_pos] = dry;
            self.write_pos = (self.write_pos + 1) % buf_len;

            // Read from two grains with crossfade
            let a = self.read_interpolated(self.read_pos_a);
            let b = self.read_interpolated(self.read_pos_b);

            let gain_a = Self::crossfade_gain(self.grain_pos, self.grain_size);
            let gain_b = Self::crossfade_gain(
                (self.grain_pos + self.grain_size / 2) % self.grain_size,
                self.grain_size,
            );

            *sample = a * gain_a + b * gain_b;

            // Advance read heads by pitch ratio
            self.read_pos_a += self.pitch_ratio;
            self.read_pos_b += self.pitch_ratio;
            if self.read_pos_a >= buf_len as f64 {
                self.read_pos_a -= buf_len as f64;
            }
            if self.read_pos_b >= buf_len as f64 {
                self.read_pos_b -= buf_len as f64;
            }

            self.grain_pos = (self.grain_pos + 1) % self.grain_size;
        }
    }

    fn set_param(&mut self, name: &str, value: f32) {
        match name {
            "semitones" | "pitch" => {
                self.pitch_ratio = 2.0_f64.powf(value as f64 / 12.0);
            }
            _ => {}
        }
    }

    fn reset(&mut self) {
        self.buffer.fill(0.0);
        self.write_pos = 0;
        self.read_pos_a = 0.0;
        self.read_pos_b = self.grain_size as f64 / 2.0;
        self.grain_pos = 0;
    }

    fn debug_name(&self) -> &'static str {
        "PitchShift"
    }

    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        let semitones = 12.0 * self.pitch_ratio.log2();
        Some(Box::new(PitchShift::new(semitones, self.sample_rate)))
    }
}

/// Linkwitz-Riley 4th-order lowpass filter.
///
/// Two cascaded Butterworth biquads at Q=0.707 for flat frequency summation
/// in crossover applications.
pub struct LrLpf {
    freq: f64,
    states: [[f64; 2]; 2],
    coeffs: [f64; 5], // b0, b1, b2, a1, a2 (same for both stages)
    sample_rate: f64,
}

impl LrLpf {
    pub fn new(freq: f64) -> Self {
        let mut filter = Self {
            freq: freq.clamp(20.0, 20000.0),
            states: [[0.0; 2]; 2],
            coeffs: [0.0; 5],
            sample_rate: 44100.0,
        };
        filter.update_coefficients();
        filter
    }

    fn update_coefficients(&mut self) {
        let omega = 2.0 * PI * self.freq / self.sample_rate;
        let sin_omega = omega.sin();
        let cos_omega = omega.cos();
        let alpha = sin_omega / (2.0 * 0.707); // Butterworth Q

        let a0 = 1.0 + alpha;
        self.coeffs = [
            (1.0 - cos_omega) / 2.0 / a0,  // b0
            (1.0 - cos_omega) / a0,          // b1
            (1.0 - cos_omega) / 2.0 / a0,  // b2
            -2.0 * cos_omega / a0,           // a1
            (1.0 - alpha) / a0,              // a2
        ];
    }

    fn process_biquad(x: f64, state: &mut [f64; 2], c: &[f64; 5]) -> f64 {
        let y = c[0] * x + state[0];
        state[0] = c[1] * x - c[3] * y + state[1];
        state[1] = c[2] * x - c[4] * y;
        y
    }
}

impl Processor for LrLpf {
    fn process(&mut self, ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
        if self.sample_rate != ctx.sample_rate {
            self.sample_rate = ctx.sample_rate;
            self.update_coefficients();
        }

        let input = inputs.first().copied().unwrap_or(&[]);

        for (i, sample) in output.iter_mut().enumerate() {
            let mut x = input.get(i).copied().unwrap_or(0.0) as f64;
            // Two cascaded stages for 4th-order (24dB/oct)
            x = Self::process_biquad(x, &mut self.states[0], &self.coeffs);
            x = Self::process_biquad(x, &mut self.states[1], &self.coeffs);
            *sample = x as f32;
        }
    }

    fn set_param(&mut self, name: &str, value: f32) {
        if matches!(name, "freq" | "frequency" | "cutoff") {
            self.freq = (value as f64).clamp(20.0, 20000.0);
            self.update_coefficients();
        }
    }

    fn reset(&mut self) {
        self.states = [[0.0; 2]; 2];
    }

    fn debug_name(&self) -> &'static str {
        "LrLpf"
    }

    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        Some(Box::new(LrLpf::new(self.freq)))
    }
}

/// Linkwitz-Riley 4th-order highpass filter.
pub struct LrHpf {
    freq: f64,
    states: [[f64; 2]; 2],
    coeffs: [f64; 5],
    sample_rate: f64,
}

impl LrHpf {
    pub fn new(freq: f64) -> Self {
        let mut filter = Self {
            freq: freq.clamp(20.0, 20000.0),
            states: [[0.0; 2]; 2],
            coeffs: [0.0; 5],
            sample_rate: 44100.0,
        };
        filter.update_coefficients();
        filter
    }

    fn update_coefficients(&mut self) {
        let omega = 2.0 * PI * self.freq / self.sample_rate;
        let sin_omega = omega.sin();
        let cos_omega = omega.cos();
        let alpha = sin_omega / (2.0 * 0.707);

        let a0 = 1.0 + alpha;
        self.coeffs = [
            (1.0 + cos_omega) / 2.0 / a0,  // b0
            -(1.0 + cos_omega) / a0,         // b1
            (1.0 + cos_omega) / 2.0 / a0,  // b2
            -2.0 * cos_omega / a0,           // a1
            (1.0 - alpha) / a0,              // a2
        ];
    }

    fn process_biquad(x: f64, state: &mut [f64; 2], c: &[f64; 5]) -> f64 {
        let y = c[0] * x + state[0];
        state[0] = c[1] * x - c[3] * y + state[1];
        state[1] = c[2] * x - c[4] * y;
        y
    }
}

impl Processor for LrHpf {
    fn process(&mut self, ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
        if self.sample_rate != ctx.sample_rate {
            self.sample_rate = ctx.sample_rate;
            self.update_coefficients();
        }

        let input = inputs.first().copied().unwrap_or(&[]);

        for (i, sample) in output.iter_mut().enumerate() {
            let mut x = input.get(i).copied().unwrap_or(0.0) as f64;
            x = Self::process_biquad(x, &mut self.states[0], &self.coeffs);
            x = Self::process_biquad(x, &mut self.states[1], &self.coeffs);
            *sample = x as f32;
        }
    }

    fn set_param(&mut self, name: &str, value: f32) {
        if matches!(name, "freq" | "frequency" | "cutoff") {
            self.freq = (value as f64).clamp(20.0, 20000.0);
            self.update_coefficients();
        }
    }

    fn reset(&mut self) {
        self.states = [[0.0; 2]; 2];
    }

    fn debug_name(&self) -> &'static str {
        "LrHpf"
    }

    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        Some(Box::new(LrHpf::new(self.freq)))
    }
}

/// Mid-band extractor for multiband split.
///
/// Computes `mid = original - low - high` for perfect reconstruction.
/// Expects inputs: [original, low, high].
pub struct BandSplitMid;

impl Processor for BandSplitMid {
    fn process(&mut self, _ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
        let original = inputs.first().copied().unwrap_or(&[]);
        let low = inputs.get(1).copied().unwrap_or(&[]);
        let high = inputs.get(2).copied().unwrap_or(&[]);

        for (i, sample) in output.iter_mut().enumerate() {
            let o = original.get(i).copied().unwrap_or(0.0);
            let l = low.get(i).copied().unwrap_or(0.0);
            let h = high.get(i).copied().unwrap_or(0.0);
            *sample = o - l - h;
        }
    }

    fn set_param(&mut self, _name: &str, _value: f32) {}
    fn reset(&mut self) {}

    fn debug_name(&self) -> &'static str {
        "BandSplitMid"
    }

    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        Some(Box::new(BandSplitMid))
    }
}

/// Summing node for multiband merge.
///
/// Sums all input signals sample-by-sample.
pub struct BandMerge;

impl Processor for BandMerge {
    fn process(&mut self, _ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
        for (i, sample) in output.iter_mut().enumerate() {
            let mut sum = 0.0f32;
            for input in inputs {
                sum += input.get(i).copied().unwrap_or(0.0);
            }
            *sample = sum;
        }
    }

    fn set_param(&mut self, _name: &str, _value: f32) {}
    fn reset(&mut self) {}

    fn debug_name(&self) -> &'static str {
        "BandMerge"
    }

    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        Some(Box::new(BandMerge))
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
            mod_sources: None,
        }
    }

    fn assert_buffers_close(a: &[f32], b: &[f32], eps: f32) {
        assert_eq!(a.len(), b.len(), "buffer length mismatch");
        for (idx, (&x, &y)) in a.iter().zip(b.iter()).enumerate() {
            assert!(
                (x - y).abs() <= eps,
                "buffers differ at sample {}: {} vs {} (eps={})",
                idx,
                x,
                y,
                eps
            );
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
    fn test_delay_zero_time_clamps_to_one_sample() {
        let ctx = make_ctx(44100.0, 8);
        let mut delay = Delay::new(0.0, 0.0, 1.0); // Fully wet
        let input = vec![1.0f32, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];
        let mut output = vec![0.0f32; 8];

        delay.process(&ctx, &[&input], &mut output);

        // With minimum one-sample delay: first sample is empty, second carries the impulse.
        assert!(output[0].abs() < 1e-6, "expected silent first sample, got {}", output[0]);
        assert!(
            (output[1] - 1.0).abs() < 1e-6,
            "expected delayed impulse at sample 1, got {}",
            output[1]
        );
    }

    #[test]
    fn test_delay_time_param_clamps_to_minimum_one_sample() {
        let mut delay = Delay::new(0.25, 0.0, 0.5);
        delay.set_param("time", -1.0);
        assert_eq!(delay.delay_samples, 1);
    }

    #[test]
    fn test_delay_resizes_for_sample_rate_change() {
        let mut delay = Delay::new(1.0, 0.2, 0.5);
        assert_eq!(delay.buffer.len(), 88200);

        // Trigger sample-rate update path.
        let ctx_48k = make_ctx(48000.0, 256);
        let input = vec![0.0f32; 256];
        let mut output = vec![0.0f32; 256];
        delay.process(&ctx_48k, &[&input], &mut output);

        assert_eq!(delay.buffer.len(), 96000);
        assert_eq!(delay.delay_samples, 48000);
    }

    #[test]
    fn test_chorus_delay_time_scales_with_sample_rate() {
        let mut chorus = Chorus::new(0.8, 20.0, 0.5);

        chorus.sample_rate = 44100.0;
        let delay_44k = chorus.modulated_delay_samples(1.0);
        let ms_44k = delay_44k * 1000.0 / chorus.sample_rate;

        chorus.sample_rate = 96000.0;
        let delay_96k = chorus.modulated_delay_samples(1.0);
        let ms_96k = delay_96k * 1000.0 / chorus.sample_rate;

        assert!(
            (ms_44k - ms_96k).abs() < 1e-9,
            "chorus delay should be sample-rate invariant: 44.1k={}ms 96k={}ms",
            ms_44k,
            ms_96k
        );
    }

    #[test]
    fn test_flanger_delay_time_scales_with_sample_rate() {
        let mut flanger = Flanger::new(0.5, 1.0, 0.2);

        flanger.sample_rate = 44100.0;
        let delay_44k = flanger.modulated_delay_samples(1.0);
        let ms_44k = delay_44k * 1000.0 / flanger.sample_rate;

        flanger.sample_rate = 96000.0;
        let delay_96k = flanger.modulated_delay_samples(1.0);
        let ms_96k = delay_96k * 1000.0 / flanger.sample_rate;

        assert!(
            (ms_44k - ms_96k).abs() < 1e-9,
            "flanger delay should be sample-rate invariant: 44.1k={}ms 96k={}ms",
            ms_44k,
            ms_96k
        );
    }

    #[test]
    fn test_doubler_delay_time_scales_with_sample_rate() {
        let mut doubler = Doubler::new(0.024, 0.004, 0.35, 0.5);

        doubler.sample_rate = 44100.0;
        let (d1_44k, d2_44k) = doubler.tap_delays_samples(0.75);
        let avg_ms_44k = ((d1_44k + d2_44k) * 0.5) * 1000.0 / doubler.sample_rate;

        doubler.sample_rate = 96000.0;
        let (d1_96k, d2_96k) = doubler.tap_delays_samples(0.75);
        let avg_ms_96k = ((d1_96k + d2_96k) * 0.5) * 1000.0 / doubler.sample_rate;

        assert!(
            (avg_ms_44k - avg_ms_96k).abs() < 1e-9,
            "doubler delay should be sample-rate invariant: 44.1k={}ms 96k={}ms",
            avg_ms_44k,
            avg_ms_96k
        );
    }

    #[test]
    fn test_tremolo_mix_zero_passthrough() {
        let ctx = make_ctx(44100.0, 64);
        let input: Vec<f32> = (0..64).map(|i| (i as f32 / 64.0) * 0.8 - 0.4).collect();

        let mut tremolo = Tremolo::new(5.0, 0.8, 0.0);
        let mut output = vec![0.0f32; 64];
        tremolo.process(&ctx, &[&input], &mut output);

        assert_buffers_close(&input, &output, 1e-7);
    }

    #[test]
    fn test_tremolo_depth_zero_passthrough() {
        let ctx = make_ctx(44100.0, 64);
        let input: Vec<f32> = (0..64).map(|i| (i as f32 / 64.0) * 0.8 - 0.4).collect();

        let mut tremolo = Tremolo::new(8.0, 0.0, 1.0);
        let mut output = vec![0.0f32; 64];
        tremolo.process(&ctx, &[&input], &mut output);

        assert_buffers_close(&input, &output, 1e-7);
    }

    #[test]
    fn test_tremolo_clone_preserves_params() {
        let ctx = make_ctx(44100.0, 128);
        let input = vec![0.6f32; 128];

        let mut tremolo = Tremolo::new(6.4, 0.72, 0.55);
        let mut cloned = tremolo.clone_processor().expect("tremolo should clone");

        let mut out_a = vec![0.0f32; 128];
        let mut out_b = vec![0.0f32; 128];
        tremolo.process(&ctx, &[&input], &mut out_a);
        cloned.process(&ctx, &[&input], &mut out_b);
        assert_buffers_close(&out_a, &out_b, 1e-6);
    }

    #[test]
    fn test_tremolo_square_shape_creates_hard_chop() {
        let ctx = make_ctx(8.0, 8);
        let input = vec![1.0f32; 8];

        let mut tremolo = Tremolo::new(1.0, 1.0, 1.0).with_shape(TremoloShape::Square);
        let mut output = vec![0.0f32; 8];
        tremolo.process(&ctx, &[&input], &mut output);

        let min = output.iter().copied().fold(f32::INFINITY, f32::min);
        let max = output.iter().copied().fold(f32::NEG_INFINITY, f32::max);
        assert!(min < 0.01, "square tremolo should mute half-cycle: min={}", min);
        assert!(max > 0.99, "square tremolo should pass half-cycle: max={}", max);
    }

    #[test]
    fn test_vibrato_delay_time_scales_with_sample_rate() {
        let mut vibrato = Vibrato::new(5.0, 0.003, 1.0);

        vibrato.sample_rate = 44100.0;
        let delay_44k = vibrato.modulated_delay_samples(1.0);
        let ms_44k = delay_44k * 1000.0 / vibrato.sample_rate;

        vibrato.sample_rate = 96000.0;
        let delay_96k = vibrato.modulated_delay_samples(1.0);
        let ms_96k = delay_96k * 1000.0 / vibrato.sample_rate;

        assert!(
            (ms_44k - ms_96k).abs() < 1e-9,
            "vibrato delay should be sample-rate invariant: 44.1k={}ms 96k={}ms",
            ms_44k,
            ms_96k
        );
    }

    #[test]
    fn test_vibrato_mix_zero_passthrough() {
        let ctx = make_ctx(44100.0, 64);
        let input: Vec<f32> = (0..64).map(|i| (i as f32 / 64.0) * 0.8 - 0.4).collect();

        let mut vibrato = Vibrato::new(5.5, 0.003, 0.0);
        let mut output = vec![0.0f32; 64];
        vibrato.process(&ctx, &[&input], &mut output);

        assert_buffers_close(&input, &output, 1e-7);
    }

    #[test]
    fn test_vibrato_clone_preserves_params() {
        let ctx = make_ctx(44100.0, 128);
        let input = vec![0.6f32; 128];

        let mut vibrato = Vibrato::new(4.8, 0.0034, 0.73);
        let mut cloned = vibrato.clone_processor().expect("vibrato should clone");

        let mut out_a = vec![0.0f32; 128];
        let mut out_b = vec![0.0f32; 128];
        vibrato.process(&ctx, &[&input], &mut out_a);
        cloned.process(&ctx, &[&input], &mut out_b);
        assert_buffers_close(&out_a, &out_b, 1e-6);
    }

    #[test]
    fn test_doubler_mix_zero_passthrough() {
        let ctx = make_ctx(44100.0, 64);
        let input: Vec<f32> = (0..64).map(|i| (i as f32 / 64.0) * 0.8 - 0.4).collect();

        let mut doubler = Doubler::new(0.024, 0.004, 0.35, 0.0);
        let mut output = vec![0.0f32; 64];
        doubler.process(&ctx, &[&input], &mut output);

        assert_buffers_close(&input, &output, 1e-7);
    }

    #[test]
    fn test_doubler_clone_preserves_params() {
        let ctx = make_ctx(44100.0, 128);
        let input = vec![0.5f32; 128];

        let mut doubler = Doubler::new(0.022, 0.003, 0.41, 0.57);
        let mut cloned = doubler.clone_processor().expect("doubler should clone");

        let mut out_a = vec![0.0f32; 128];
        let mut out_b = vec![0.0f32; 128];
        doubler.process(&ctx, &[&input], &mut out_a);
        cloned.process(&ctx, &[&input], &mut out_b);
        assert_buffers_close(&out_a, &out_b, 1e-6);
    }

    #[test]
    fn test_gate_mix_zero_passthrough() {
        let ctx = make_ctx(44100.0, 64);
        let input: Vec<f32> = (0..64).map(|i| (i as f32 / 64.0) * 0.8 - 0.4).collect();

        let mut gate = Gate::new(-36.0, 0.004, 0.08, 0.0, 0.0);
        let mut output = vec![0.0f32; 64];
        gate.process(&ctx, &[&input], &mut output);

        assert_buffers_close(&input, &output, 1e-7);
    }

    #[test]
    fn test_gate_attenuates_below_threshold_with_zero_range() {
        let ctx = make_ctx(44100.0, 128);
        let input = vec![0.03f32; 128];

        let mut gate = Gate::new(-18.0, 0.003, 0.08, 0.0, 1.0);
        let mut output = vec![0.0f32; 128];
        gate.process(&ctx, &[&input], &mut output);

        let peak = output.iter().map(|x| x.abs()).fold(0.0_f32, f32::max);
        assert!(
            peak < 1e-6,
            "gate should mute below-threshold signal when range=0, peak={}",
            peak
        );
    }

    #[test]
    fn test_gate_clone_preserves_params() {
        let ctx = make_ctx(44100.0, 128);
        let input: Vec<f32> = (0..128)
            .map(|i| if i % 2 == 0 { 0.7 } else { 0.04 })
            .collect();

        let mut gate = Gate::new(-30.0, 0.002, 0.12, 0.08, 0.74);
        let mut cloned = gate.clone_processor().expect("gate should clone");

        let mut out_a = vec![0.0f32; 128];
        let mut out_b = vec![0.0f32; 128];
        gate.process(&ctx, &[&input], &mut out_a);
        cloned.process(&ctx, &[&input], &mut out_b);
        assert_buffers_close(&out_a, &out_b, 1e-6);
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
    fn test_drive_clone_preserves_mix() {
        let ctx = make_ctx(44100.0, 64);
        let input = vec![0.6f32; 64];

        let mut drive = Drive::new(2.5);
        drive.set_param("mix", 0.25);
        let mut cloned = drive.clone_processor().expect("drive should clone");

        let mut out_a = vec![0.0f32; 64];
        let mut out_b = vec![0.0f32; 64];
        drive.process(&ctx, &[&input], &mut out_a);
        cloned.process(&ctx, &[&input], &mut out_b);
        assert_buffers_close(&out_a, &out_b, 1e-6);
    }

    #[test]
    fn test_saturate_clone_preserves_mix() {
        let ctx = make_ctx(44100.0, 64);
        let input = vec![0.6f32; 64];

        let mut sat = Saturate::new(0.7).with_mode(SaturateMode::Tube);
        sat.set_param("mix", 0.35);
        let mut cloned = sat.clone_processor().expect("saturate should clone");

        let mut out_a = vec![0.0f32; 64];
        let mut out_b = vec![0.0f32; 64];
        sat.process(&ctx, &[&input], &mut out_a);
        cloned.process(&ctx, &[&input], &mut out_b);
        assert_buffers_close(&out_a, &out_b, 1e-6);
    }

    #[test]
    fn test_exciter_zero_amount_is_transparent() {
        let ctx = make_ctx(44100.0, 64);
        let input: Vec<f32> = (0..64).map(|i| (i as f32 / 64.0) * 0.8 - 0.4).collect();

        let mut exciter = Exciter::new(0.0, 4500.0, 1.0);
        let mut output = vec![0.0f32; 64];
        exciter.process(&ctx, &[&input], &mut output);

        assert_buffers_close(&input, &output, 1e-7);
    }

    #[test]
    fn test_exciter_increases_high_band_energy() {
        let sample_rate = 44100.0;
        let block = 1024;
        let ctx = make_ctx(sample_rate, block);
        let input: Vec<f32> = (0..block)
            .map(|i| {
                let t = i as f64 / sample_rate;
                (2.0 * PI * 4000.0 * t).sin() as f32 * 0.45
            })
            .collect();

        let mut dry_exciter = Exciter::new(0.0, 3500.0, 1.0);
        let mut wet_exciter = Exciter::new(1.0, 3500.0, 1.0);
        let mut dry_out = vec![0.0f32; block];
        let mut wet_out = vec![0.0f32; block];
        dry_exciter.process(&ctx, &[&input], &mut dry_out);
        wet_exciter.process(&ctx, &[&input], &mut wet_out);

        let rms = |buf: &[f32]| -> f32 {
            (buf.iter().map(|x| x * x).sum::<f32>() / buf.len() as f32).sqrt()
        };
        assert!(
            rms(&wet_out) > rms(&dry_out) * 1.01,
            "exciter should increase high-band energy"
        );
    }

    #[test]
    fn test_exciter_clone_preserves_params() {
        let ctx = make_ctx(44100.0, 64);
        let input = vec![0.25f32; 64];

        let mut exciter = Exciter::new(0.72, 5200.0, 0.41).with_color(0.83);
        let mut cloned = exciter.clone_processor().expect("exciter should clone");

        let mut out_a = vec![0.0f32; 64];
        let mut out_b = vec![0.0f32; 64];
        exciter.process(&ctx, &[&input], &mut out_a);
        cloned.process(&ctx, &[&input], &mut out_b);
        assert_buffers_close(&out_a, &out_b, 1e-6);
    }

    #[test]
    fn test_exciter_color_changes_output() {
        let sample_rate = 44100.0;
        let block = 1024;
        let ctx = make_ctx(sample_rate, block);
        let input: Vec<f32> = (0..block)
            .map(|i| {
                let t = i as f64 / sample_rate;
                ((2.0 * PI * 2500.0 * t).sin() * 0.35 + (2.0 * PI * 5200.0 * t).sin() * 0.2)
                    as f32
            })
            .collect();

        let mut neutral = Exciter::new(0.85, 3200.0, 1.0).with_color(0.0);
        let mut bright = Exciter::new(0.85, 3200.0, 1.0).with_color(1.0);
        let mut out_neutral = vec![0.0f32; block];
        let mut out_bright = vec![0.0f32; block];
        neutral.process(&ctx, &[&input], &mut out_neutral);
        bright.process(&ctx, &[&input], &mut out_bright);

        let mean_abs_delta = out_neutral
            .iter()
            .zip(out_bright.iter())
            .map(|(a, b)| (a - b).abs())
            .sum::<f32>()
            / block as f32;
        assert!(
            mean_abs_delta > 1e-4,
            "exciter color should produce measurably different output"
        );
    }

    #[test]
    fn test_deesser_mix_zero_passthrough() {
        let ctx = make_ctx(44100.0, 64);
        let input: Vec<f32> = (0..64).map(|i| (i as f32 / 64.0) * 0.8 - 0.4).collect();

        let mut deess = DeEsser::new(6500.0, -28.0, 6.0, 0.002, 0.08, 0.0);
        let mut output = vec![0.0f32; 64];
        deess.process(&ctx, &[&input], &mut output);

        assert_buffers_close(&input, &output, 1e-7);
    }

    #[test]
    fn test_deesser_reduces_high_band_energy() {
        let sample_rate = 44100.0;
        let block = 2048;
        let ctx = make_ctx(sample_rate, block);

        let input: Vec<f32> = (0..block)
            .map(|i| {
                let t = i as f64 / sample_rate;
                (2.0 * PI * 7000.0 * t).sin() as f32 * 0.85
            })
            .collect();

        let mut deess = DeEsser::new(6000.0, -30.0, 8.0, 0.001, 0.05, 1.0);
        let mut output = vec![0.0f32; block];
        deess.process(&ctx, &[&input], &mut output);

        let rms = |buf: &[f32]| -> f32 {
            (buf.iter().map(|x| x * x).sum::<f32>() / buf.len() as f32).sqrt()
        };
        assert!(
            rms(&output) < rms(&input) * 0.90,
            "de-esser should attenuate strong high-band content"
        );
    }

    #[test]
    fn test_deesser_clone_preserves_params() {
        let ctx = make_ctx(44100.0, 64);
        let input = vec![0.7f32; 64];

        let mut deess = DeEsser::new(6800.0, -26.0, 4.5, 0.003, 0.09, 0.77);
        let mut cloned = deess.clone_processor().expect("deesser should clone");

        let mut out_a = vec![0.0f32; 64];
        let mut out_b = vec![0.0f32; 64];
        deess.process(&ctx, &[&input], &mut out_a);
        cloned.process(&ctx, &[&input], &mut out_b);
        assert_buffers_close(&out_a, &out_b, 1e-6);
    }

    #[test]
    fn test_transient_mix_zero_passthrough() {
        let ctx = make_ctx(44100.0, 64);
        let input: Vec<f32> = (0..64).map(|i| (i as f32 / 64.0) * 0.8 - 0.4).collect();

        let mut transient = Transient::new(1.0, -0.5, 0.0);
        let mut output = vec![0.0f32; 64];
        transient.process(&ctx, &[&input], &mut output);

        assert_buffers_close(&input, &output, 1e-7);
    }

    #[test]
    fn test_transient_attack_increases_onset() {
        let ctx = make_ctx(44100.0, 128);
        let mut input = vec![0.0f32; 128];
        input[0] = 1.0;
        for sample in input.iter_mut().take(80).skip(1) {
            *sample = 0.25;
        }

        let mut neutral = Transient::new(0.0, 0.0, 1.0);
        let mut boosted = Transient::new(1.6, -0.2, 1.0);
        let mut out_neutral = vec![0.0f32; 128];
        let mut out_boosted = vec![0.0f32; 128];

        neutral.process(&ctx, &[&input], &mut out_neutral);
        boosted.process(&ctx, &[&input], &mut out_boosted);

        let mean_abs_diff: f32 = out_neutral
            .iter()
            .zip(out_boosted.iter())
            .map(|(a, b)| (a - b).abs())
            .sum::<f32>() / out_neutral.len() as f32;

        let peak_neutral = out_neutral.iter().fold(0.0_f32, |acc, &x| acc.max(x.abs()));
        let peak_boosted = out_boosted.iter().fold(0.0_f32, |acc, &x| acc.max(x.abs()));

        assert!(
            mean_abs_diff > 1e-4,
            "transient shaper should modify burst signal"
        );
        assert!(
            peak_boosted >= peak_neutral,
            "attack emphasis should not reduce peak transient level"
        );
    }

    #[test]
    fn test_transient_clone_preserves_params() {
        let ctx = make_ctx(44100.0, 64);
        let input = vec![0.7f32; 64];

        let mut transient = Transient::new(0.8, -0.4, 0.66);
        let mut cloned = transient.clone_processor().expect("transient should clone");

        let mut out_a = vec![0.0f32; 64];
        let mut out_b = vec![0.0f32; 64];
        transient.process(&ctx, &[&input], &mut out_a);
        cloned.process(&ctx, &[&input], &mut out_b);
        assert_buffers_close(&out_a, &out_b, 1e-6);
    }

    #[test]
    fn test_bitcrush_mix_zero_passthrough() {
        let ctx = make_ctx(44100.0, 64);
        let input: Vec<f32> = (0..64).map(|i| i as f32 / 64.0).collect();

        let mut bitcrush = Bitcrush::new(4.0, 8.0);
        bitcrush.set_param("mix", 0.0);

        let mut output = vec![0.0f32; 64];
        bitcrush.process(&ctx, &[&input], &mut output);
        assert_buffers_close(&input, &output, 1e-7);
    }

    #[test]
    fn test_bitcrush_rate_param_accepts_normalized_values() {
        let mut bitcrush = Bitcrush::new(16.0, 1.0);
        bitcrush.set_param("rate", 0.5);
        assert!(
            (bitcrush.rate_reduction - 2.0).abs() < 1e-9,
            "rate=0.5 should map to a 2-sample hold period, got {}",
            bitcrush.rate_reduction
        );
    }

    #[test]
    fn test_bitcrush_clone_preserves_mix() {
        let ctx = make_ctx(44100.0, 64);
        let input = vec![0.6f32; 64];

        let mut bitcrush = Bitcrush::new(6.0, 8.0);
        bitcrush.set_param("mix", 0.35);
        let mut cloned = bitcrush.clone_processor().expect("bitcrush should clone");

        let mut out_a = vec![0.0f32; 64];
        let mut out_b = vec![0.0f32; 64];
        bitcrush.process(&ctx, &[&input], &mut out_a);
        cloned.process(&ctx, &[&input], &mut out_b);
        assert_buffers_close(&out_a, &out_b, 1e-6);
    }

    #[test]
    fn test_flanger_clone_preserves_mix() {
        let ctx = make_ctx(44100.0, 64);
        let input = vec![0.4f32; 64];

        let mut flanger = Flanger::new(0.8, 0.6, 0.2);
        flanger.set_param("mix", 0.12);
        let mut cloned = flanger.clone_processor().expect("flanger should clone");

        let mut out_a = vec![0.0f32; 64];
        let mut out_b = vec![0.0f32; 64];
        flanger.process(&ctx, &[&input], &mut out_a);
        cloned.process(&ctx, &[&input], &mut out_b);
        assert_buffers_close(&out_a, &out_b, 1e-6);
    }

    #[test]
    fn test_phaser_clone_preserves_feedback_and_mix() {
        let ctx = make_ctx(44100.0, 64);
        let input = vec![0.4f32; 64];

        let mut phaser = Phaser::new(0.7, 0.5, 6);
        phaser.set_param("feedback", 0.77);
        phaser.set_param("mix", 0.21);
        let mut cloned = phaser.clone_processor().expect("phaser should clone");

        let mut out_a = vec![0.0f32; 64];
        let mut out_b = vec![0.0f32; 64];
        phaser.process(&ctx, &[&input], &mut out_a);
        cloned.process(&ctx, &[&input], &mut out_b);
        assert_buffers_close(&out_a, &out_b, 1e-6);
    }

    #[test]
    fn test_compressor_clone_preserves_makeup_gain() {
        let ctx = make_ctx(44100.0, 256);
        let input = vec![0.5f32; 256];

        let mut comp = Compressor::new(-20.0, 3.0, 0.01, 0.1);
        comp.set_param("makeup", 6.0);
        let mut cloned = comp.clone_processor().expect("compressor should clone");

        let mut out_a = vec![0.0f32; 256];
        let mut out_b = vec![0.0f32; 256];
        comp.process(&ctx, &[&input], &mut out_a);
        cloned.process(&ctx, &[&input], &mut out_b);
        assert_buffers_close(&out_a, &out_b, 1e-6);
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

    #[test]
    fn test_reverb_diffusion_parameter_changes_tail() {
        let ctx = make_ctx(44100.0, 2048);
        let mut low_diff = Reverb::new(0.8, 0.3, 1.0);
        let mut high_diff = Reverb::new(0.8, 0.3, 1.0);
        low_diff.set_param("diffusion", 0.1);
        high_diff.set_param("diffusion", 0.9);

        let mut impulse = vec![0.0f32; 2048];
        impulse[0] = 1.0;

        let mut low_out = vec![0.0f32; 2048];
        let mut high_out = vec![0.0f32; 2048];

        // Process a few blocks to expose the reverb tail behavior.
        for _ in 0..4 {
            low_diff.process(&ctx, &[&impulse], &mut low_out);
            high_diff.process(&ctx, &[&impulse], &mut high_out);
        }

        let diff: f32 = low_out
            .iter()
            .zip(high_out.iter())
            .map(|(a, b)| (a - b).abs())
            .sum();
        assert!(diff > 0.01, "diffusion should alter reverb tail shape, diff={}", diff);
        assert!(high_out.iter().all(|s| s.is_finite()), "reverb output should stay finite");
    }

    #[test]
    fn test_reverb_damping_reduces_tail_high_frequency_content() {
        let ctx = make_ctx(44100.0, 2048);
        let mut low_damp = Reverb::new(1.0, 0.1, 1.0);
        let mut high_damp = Reverb::new(1.0, 0.9, 1.0);

        let mut impulse = vec![0.0f32; 2048];
        impulse[0] = 1.0;

        let mut low_out = vec![0.0f32; 2048];
        let mut high_out = vec![0.0f32; 2048];

        // Render enough blocks to evaluate the reverb tail.
        for _ in 0..6 {
            low_damp.process(&ctx, &[&impulse], &mut low_out);
            high_damp.process(&ctx, &[&impulse], &mut high_out);
        }

        let hf_energy = |buf: &[f32]| -> f32 {
            buf.windows(2)
                .map(|w| (w[1] - w[0]).abs())
                .sum::<f32>()
        };

        let low_hf = hf_energy(&low_out);
        let high_hf = hf_energy(&high_out);
        assert!(
            high_hf < low_hf * 0.95,
            "higher damping should darken tail (less HF): low={} high={}",
            low_hf,
            high_hf
        );
    }

    #[test]
    fn test_reverb_size_param_rebuilds_delay_lines() {
        let mut reverb = Reverb::new(0.3, 0.2, 0.4);
        let old_len = reverb.comb_buffers[0].len();
        reverb.set_param("size", 1.8);
        let new_len = reverb.comb_buffers[0].len();
        assert!(new_len > old_len, "larger room size should increase delay length");
    }

    #[test]
    fn test_reverb_sample_rate_change_rebuilds_delay_lines() {
        let mut reverb = Reverb::new(1.0, 0.2, 0.4);
        let old_len = reverb.comb_buffers[0].len();
        let old_predelay = reverb.predelay_buffer.len();

        let ctx = make_ctx(48000.0, 256);
        let input = vec![0.0f32; 256];
        let mut output = vec![0.0f32; 256];
        reverb.process(&ctx, &[&input], &mut output);

        let new_len = reverb.comb_buffers[0].len();
        let new_predelay = reverb.predelay_buffer.len();
        assert_ne!(new_len, old_len, "delay length should update with sample rate");
        assert_ne!(
            new_predelay, old_predelay,
            "predelay length should update with sample rate"
        );
    }

    #[test]
    fn test_reverb_diffusion_zero_sets_zero_allpass_gain() {
        let mut reverb = Reverb::new(0.8, 0.3, 0.4);
        reverb.set_param("diffusion", 0.0);
        assert_eq!(reverb.allpass_gain, 0.0);
    }

    #[test]
    fn test_reverb_allpass_gain_increases_with_room_size() {
        let mut reverb = Reverb::new(0.3, 0.3, 0.4).with_diffusion(1.0);
        let small_gain = reverb.allpass_gain;
        reverb.set_param("size", 2.0);
        let large_gain = reverb.allpass_gain;
        assert!(
            large_gain > small_gain,
            "larger rooms should allow stronger allpass diffusion: small={} large={}",
            small_gain,
            large_gain
        );
    }

    #[test]
    fn test_reverb_predelay_increases_with_room_size() {
        let mut reverb = Reverb::new(0.2, 0.3, 0.4);
        let small_room_predelay = reverb.predelay_buffer.len();
        reverb.set_param("size", 2.0);
        let large_room_predelay = reverb.predelay_buffer.len();
        assert!(
            large_room_predelay > small_room_predelay,
            "larger room should increase predelay: small={} large={}",
            small_room_predelay,
            large_room_predelay
        );
    }

    #[test]
    fn test_reverb_predelay_param_rebuilds_delay_line() {
        let mut reverb = Reverb::new(0.8, 0.3, 0.4);
        let old_len = reverb.predelay_buffer.len();
        reverb.set_param("predelay", 0.06);
        let new_len = reverb.predelay_buffer.len();
        assert!(
            new_len > old_len,
            "explicit predelay should increase delay length: old={} new={}",
            old_len,
            new_len
        );
    }

    #[test]
    fn test_reverb_manual_predelay_persists_across_size_change() {
        let mut reverb = Reverb::new(0.8, 0.3, 0.4);
        reverb.set_param("predelay", 0.05);
        let manual_len = reverb.predelay_buffer.len();
        reverb.set_param("size", 1.8);
        let resized_len = reverb.predelay_buffer.len();
        assert_eq!(
            resized_len,
            manual_len,
            "manual predelay should remain stable after room-size changes"
        );
    }

    #[test]
    fn test_wavefolder_folds() {
        let ctx = make_ctx(44100.0, 256);
        let mut folder = Wavefolder::new(3.0);

        // Create input that exceeds folding threshold
        let input: Vec<f32> = (0..256).map(|i| (i as f32 / 64.0).sin() * 2.0).collect();
        let mut output = vec![0.0f32; 256];

        folder.process(&ctx, &[&input], &mut output);

        // Folded output should be within [-1, 1] range despite large input
        for sample in &output {
            assert!(*sample >= -1.5 && *sample <= 1.5, "Wavefolder output out of range: {}", sample);
        }
    }

    #[test]
    fn test_wavefolder_passthrough_low_input() {
        let ctx = make_ctx(44100.0, 256);
        let mut folder = Wavefolder::new(1.0);

        // Low input should be modified by sine folding
        let input = vec![0.3f32; 256];
        let mut output = vec![0.0f32; 256];

        folder.process(&ctx, &[&input], &mut output);

        // At amount=1.0, input 0.3 -> sin(0.3 * PI * 0.5) = sin(0.47) ≈ 0.454
        // But DC blocker will affect the output, so just check it's reasonable
        let last = output[255];
        assert!(last.abs() < 1.0, "Output should be bounded, got {}", last);
        // The folded signal should differ from input
        assert!((last - 0.3).abs() < 0.5, "Wavefolder output should be close to expected range");
    }

    #[test]
    fn test_wavefolder_oversample_changes_output() {
        let ctx = make_ctx(44100.0, 1024);
        let input: Vec<f32> = (0..1024)
            .map(|i| {
                // High-frequency content makes aliasing behavior easier to observe.
                let t = i as f64 / 44100.0;
                (2.0 * PI * 7000.0 * t).sin() as f32 * 0.9
            })
            .collect();

        let mut low_os = Wavefolder::new(4.0).with_symmetry(0.2).with_mix(1.0).with_oversample(1);
        let mut high_os = Wavefolder::new(4.0).with_symmetry(0.2).with_mix(1.0).with_oversample(4);

        let mut out_low = vec![0.0f32; 1024];
        let mut out_high = vec![0.0f32; 1024];
        low_os.process(&ctx, &[&input], &mut out_low);
        high_os.process(&ctx, &[&input], &mut out_high);

        let mean_abs_diff: f32 = out_low
            .iter()
            .zip(out_high.iter())
            .map(|(a, b)| (a - b).abs())
            .sum::<f32>() / out_low.len() as f32;

        assert!(
            mean_abs_diff > 0.001,
            "oversampling should materially change folded output (diff={})",
            mean_abs_diff
        );
    }

    #[test]
    fn test_stutter_output() {
        let ctx = make_ctx(44100.0, 1024);
        let mut stutter = Stutter::new(256, 512); // 256 samples length, 512 samples retrigger

        // Create a recognizable pattern
        let input: Vec<f32> = (0..1024).map(|i| i as f32 / 1024.0).collect();
        let mut output = vec![0.0f32; 1024];

        stutter.process(&ctx, &[&input], &mut output);

        // Output should differ from input due to stuttering
        let diff: f32 = input.iter().zip(output.iter())
            .map(|(a, b)| (a - b).abs())
            .sum();

        assert!(diff > 1.0, "Stutter should modify the signal");
    }

    #[test]
    fn test_eq_peak_boost() {
        let sample_rate = 44100.0;
        let block_size = 4096;
        let ctx = make_ctx(sample_rate, block_size);

        let mut eq = Eq::new().add_band(1000.0, 12.0, 2.0);

        // Generate 1kHz sine (should be boosted)
        let input_1k: Vec<f32> = (0..block_size)
            .map(|i| (2.0 * PI * 1000.0 * i as f64 / sample_rate).sin() as f32)
            .collect();
        let mut output_1k = vec![0.0f32; block_size];
        eq.process(&ctx, &[&input_1k], &mut output_1k);

        // Generate 500Hz sine (should not be boosted much)
        eq.reset();
        let input_500: Vec<f32> = (0..block_size)
            .map(|i| (2.0 * PI * 500.0 * i as f64 / sample_rate).sin() as f32)
            .collect();
        let mut output_500 = vec![0.0f32; block_size];
        eq.process(&ctx, &[&input_500], &mut output_500);

        // RMS of boosted 1kHz should exceed RMS of 500Hz
        let rms_1k: f64 = (output_1k.iter().map(|s| (*s as f64).powi(2)).sum::<f64>() / block_size as f64).sqrt();
        let rms_500: f64 = (output_500.iter().map(|s| (*s as f64).powi(2)).sum::<f64>() / block_size as f64).sqrt();
        assert!(rms_1k > rms_500, "1kHz boosted RMS ({}) should exceed 500Hz RMS ({})", rms_1k, rms_500);
    }

    #[test]
    fn test_eq_peak_zero_gain_passthrough() {
        let sample_rate = 44100.0;
        let block_size = 256;
        let ctx = make_ctx(sample_rate, block_size);

        let mut eq = Eq::new().add_band(1000.0, 0.0, 1.0);

        let input: Vec<f32> = (0..block_size)
            .map(|i| (2.0 * PI * 440.0 * i as f64 / sample_rate).sin() as f32)
            .collect();
        let mut output = vec![0.0f32; block_size];
        eq.process(&ctx, &[&input], &mut output);

        // 0dB gain should be pass-through
        for (inp, out) in input.iter().zip(output.iter()) {
            assert!((inp - out).abs() < 0.001, "0dB peak band should pass through, got diff {}", (inp - out).abs());
        }
    }

    fn goertzel_mag(samples: &[f32], sample_rate: f64, target_freq: f64) -> f64 {
        let omega = 2.0 * PI * target_freq / sample_rate;
        let coeff = 2.0 * omega.cos();
        let mut s_prev = 0.0;
        let mut s_prev2 = 0.0;

        for &x in samples {
            let s = x as f64 + coeff * s_prev - s_prev2;
            s_prev2 = s_prev;
            s_prev = s;
        }

        let real = s_prev - s_prev2 * omega.cos();
        let imag = s_prev2 * omega.sin();
        (real * real + imag * imag).sqrt()
    }

    #[test]
    fn test_tilt_eq_mix_zero_passthrough() {
        let ctx = make_ctx(44100.0, 128);
        let input: Vec<f32> = (0..128)
            .map(|i| ((2.0 * PI * 440.0 * i as f64 / 44100.0).sin() * 0.4) as f32)
            .collect();

        let mut tilt = TiltEq::new(8.0, 1200.0, 0.0);
        let mut output = vec![0.0f32; 128];
        tilt.process(&ctx, &[&input], &mut output);

        assert_buffers_close(&input, &output, 1e-7);
    }

    #[test]
    fn test_tilt_eq_positive_amount_brightens_relative_balance() {
        let sample_rate = 44100.0;
        let block_size = 4096;
        let ctx = make_ctx(sample_rate, block_size);
        let input: Vec<f32> = (0..block_size)
            .map(|i| {
                let t = i as f64 / sample_rate;
                ((2.0 * PI * 220.0 * t).sin() * 0.45 + (2.0 * PI * 5500.0 * t).sin() * 0.35) as f32
            })
            .collect();

        let mut bright = TiltEq::new(12.0, 1400.0, 1.0);
        let mut dark = TiltEq::new(-12.0, 1400.0, 1.0);
        let mut bright_out = vec![0.0f32; block_size];
        let mut dark_out = vec![0.0f32; block_size];
        bright.process(&ctx, &[&input], &mut bright_out);
        dark.process(&ctx, &[&input], &mut dark_out);

        let bright_low = goertzel_mag(&bright_out, sample_rate, 220.0);
        let bright_high = goertzel_mag(&bright_out, sample_rate, 5500.0);
        let dark_low = goertzel_mag(&dark_out, sample_rate, 220.0);
        let dark_high = goertzel_mag(&dark_out, sample_rate, 5500.0);

        let bright_ratio = bright_high / bright_low.max(1e-9);
        let dark_ratio = dark_high / dark_low.max(1e-9);
        assert!(
            bright_ratio > dark_ratio * 2.0,
            "positive tilt should raise high/low balance: bright={} dark={}",
            bright_ratio,
            dark_ratio
        );
    }

    #[test]
    fn test_lr_lpf_attenuates_high_freq() {
        let sample_rate = 44100.0;
        let block_size = 4096;
        let ctx = make_ctx(sample_rate, block_size);

        let mut lpf = LrLpf::new(200.0);

        // 5kHz sine should be heavily attenuated by a 200Hz LR4 lowpass
        let input: Vec<f32> = (0..block_size)
            .map(|i| (2.0 * PI * 5000.0 * i as f64 / sample_rate).sin() as f32)
            .collect();
        let mut output = vec![0.0f32; block_size];

        // Let filter settle
        for _ in 0..5 {
            lpf.process(&ctx, &[&input], &mut output);
        }

        let rms_out: f64 = (output.iter().map(|s| (*s as f64).powi(2)).sum::<f64>() / block_size as f64).sqrt();
        let rms_in: f64 = (input.iter().map(|s| (*s as f64).powi(2)).sum::<f64>() / block_size as f64).sqrt();
        let attenuation_db = 20.0 * (rms_out / rms_in).log10();
        assert!(attenuation_db < -40.0,
            "LR4 LPF at 200Hz should attenuate 5kHz by >40dB, got {}dB", attenuation_db);
    }

    #[test]
    fn test_lr_hpf_attenuates_low_freq() {
        let sample_rate = 44100.0;
        let block_size = 4096;
        let ctx = make_ctx(sample_rate, block_size);

        let mut hpf = LrHpf::new(4000.0);

        // 100Hz sine should be heavily attenuated by a 4kHz LR4 highpass
        let input: Vec<f32> = (0..block_size)
            .map(|i| (2.0 * PI * 100.0 * i as f64 / sample_rate).sin() as f32)
            .collect();
        let mut output = vec![0.0f32; block_size];

        for _ in 0..5 {
            hpf.process(&ctx, &[&input], &mut output);
        }

        let rms_out: f64 = (output.iter().map(|s| (*s as f64).powi(2)).sum::<f64>() / block_size as f64).sqrt();
        let rms_in: f64 = (input.iter().map(|s| (*s as f64).powi(2)).sum::<f64>() / block_size as f64).sqrt();
        let attenuation_db = 20.0 * (rms_out / rms_in).log10();
        assert!(attenuation_db < -35.0,
            "LR4 HPF at 4kHz should attenuate 100Hz by >35dB, got {}dB", attenuation_db);
    }

    #[test]
    fn test_band_split_perfect_reconstruction() {
        // low + mid + high should approximately equal the original signal
        let sample_rate = 44100.0;
        let block_size = 4096;
        let ctx = make_ctx(sample_rate, block_size);

        let low_freq = 200.0;
        let high_freq = 4000.0;

        let mut lpf = LrLpf::new(low_freq);
        let mut hpf = LrHpf::new(high_freq);

        // Use a broadband signal (white noise-like from a deterministic source)
        let input: Vec<f32> = (0..block_size)
            .map(|i| {
                // Mix of several frequencies for broadband content
                let t = i as f64 / sample_rate;
                (  (2.0 * PI * 100.0 * t).sin()
                 + (2.0 * PI * 800.0 * t).sin()
                 + (2.0 * PI * 3000.0 * t).sin()
                 + (2.0 * PI * 8000.0 * t).sin()
                ) as f32 * 0.25
            })
            .collect();

        let mut low_out = vec![0.0f32; block_size];
        let mut high_out = vec![0.0f32; block_size];

        // Settle filters
        for _ in 0..10 {
            lpf.process(&ctx, &[&input], &mut low_out);
            hpf.process(&ctx, &[&input], &mut high_out);
        }

        // mid = original - low - high
        let mut mid_out = vec![0.0f32; block_size];
        let mut mid = BandSplitMid;
        mid.process(&ctx, &[&input, &low_out, &high_out], &mut mid_out);

        // Reconstruct: low + mid + high
        let mut merge = BandMerge;
        let mut merged = vec![0.0f32; block_size];
        merge.process(&ctx, &[&low_out, &mid_out, &high_out], &mut merged);

        // Should closely match original (after filter settling)
        let start = block_size / 2; // Skip transient
        let max_diff: f32 = input[start..].iter().zip(merged[start..].iter())
            .map(|(a, b)| (a - b).abs())
            .fold(0.0f32, |a, b| a.max(b));
        assert!(max_diff < 0.01,
            "Perfect reconstruction failed: max sample diff = {}", max_diff);
    }
}

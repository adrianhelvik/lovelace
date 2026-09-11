//! Filter implementations.
//!
//! Various filter types for sound shaping.

use std::f64::consts::PI;

use crate::audio::graph::{Processor, ProcessContext};

/// Map normalized resonance (0.0–1.0) to Q factor.
/// Starts at Butterworth Q (0.707) for flat response, ramps to 10 for resonant peak.
/// Quadratic curve keeps low resonance near-flat (musical default).
fn resonance_to_q(resonance: f64) -> f64 {
    0.707 + resonance * resonance * 9.293
}

/// Apply keyboard tracking to a filter cutoff. `amount = 1` follows pitch at
/// one octave of cutoff per octave of note pitch; `0` leaves the cutoff fixed.
fn key_tracked_freq(base_freq: f64, note: f64, amount: f64, root_note: f64) -> f64 {
    // Preserve the exact legacy cutoff when tracking is disabled. In
    // particular, modulation filters intentionally use a 0 Hz base and add the
    // modulation signal later; eagerly clamping that base changes their sweep.
    if amount == 0.0 { return base_freq; }
    (base_freq * 2.0_f64.powf((note - root_note) * amount / 12.0)).clamp(20.0, 20000.0)
}

/// Filter mode for SVF.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FilterMode {
    Lowpass,
    Highpass,
    Bandpass,
    Notch,
}

/// Lowpass filter (2-pole).
///
/// Supports optional cutoff modulation via inputs[1].
/// When a modulation signal is connected, the cutoff frequency is:
/// `base_freq + mod_signal * mod_depth`
pub struct Lpf {
    freq: f64,
    resonance: f64,
    /// Modulation depth in Hz (how much the mod signal affects cutoff)
    mod_depth: f64,
    /// Cutoff at velocity 0 (the "base"). When `vel_depth != 0`, a note-on sets
    /// `freq = base_freq + velocity * vel_depth` (see `set_param("velocity")`),
    /// so harder notes open the filter. Equals `freq` for a non-velocity filter.
    base_freq: f64,
    /// How many Hz a full-velocity note adds to the cutoff. 0 ⇒ the filter
    /// ignores velocity entirely (the default; `lpf` behaves exactly as before).
    vel_depth: f64,
    /// How many Hz the amp envelope adds to the cutoff at its peak. 0 ⇒ no
    /// envelope tracking. When set, the synth voice pushes its current envelope
    /// value each block (`set_param("env_mod")`), so the filter opens and closes
    /// with the note — the classic "plucky / breathing" filter sweep.
    env_depth: f64,
    /// Retained per-note sources so velocity, envelope, and key tracking compose.
    velocity: f64,
    env_level: f64,
    keytrack: f64,
    root_note: f64,
    note: f64,
    // State variables
    x1: f64,
    x2: f64,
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
    /// Last computed frequency (for coefficient caching)
    last_freq: f64,
    /// Embedded modulation source (e.g., LFO) for voice pool use.
    /// When present, this processor runs each block and its output
    /// drives cutoff modulation — replacing the graph connection
    /// that would normally provide the modulation signal.
    mod_source: Option<Box<dyn Processor>>,
    /// Scratch buffer for embedded mod_source output.
    mod_buffer: Vec<f32>,
}

impl Lpf {
    pub fn new(freq: f64, resonance: f64) -> Self {
        Self {
            freq,
            resonance: resonance.clamp(0.0, 1.0),
            mod_depth: 0.0,
            base_freq: freq,
            vel_depth: 0.0,
            env_depth: 0.0,
            velocity: 0.0,
            env_level: 0.0,
            keytrack: 0.0,
            root_note: 60.0,
            note: 60.0,
            x1: 0.0,
            x2: 0.0,
            y1: 0.0,
            y2: 0.0,
            a0: 0.0,
            a1: 0.0,
            a2: 0.0,
            b1: 0.0,
            b2: 0.0,
            needs_update: true,
            sample_rate: 44100.0,
            last_freq: 0.0,
            mod_source: None,
            mod_buffer: Vec::new(),
        }
    }

    /// Create a filter with modulation depth.
    pub fn with_mod_depth(mut self, depth: f64) -> Self {
        self.mod_depth = depth;
        self
    }

    /// Make this a velocity-tracking filter: a note-on at velocity `v` sets the
    /// cutoff to `base_freq + v * depth` Hz. `depth` of 0 leaves the filter
    /// velocity-independent.
    pub fn with_vel_depth(mut self, depth: f64) -> Self {
        self.vel_depth = depth;
        self
    }

    /// Make this an envelope-tracking filter: the cutoff follows the note's amp
    /// envelope, `base_freq + env * depth` Hz, so it opens on attack and closes
    /// on release. `depth` of 0 leaves the cutoff fixed.
    pub fn with_env_depth(mut self, depth: f64) -> Self {
        self.env_depth = depth;
        self
    }

    /// `amount = 1.0` is conventional 100% tracking: cutoff doubles per octave.
    pub fn with_key_tracking(mut self, amount: f64, root_note: f64) -> Self {
        self.keytrack = amount.clamp(-2.0, 2.0);
        self.root_note = root_note;
        self.recompute_freq();
        self
    }

    fn recompute_freq(&mut self) {
        let base = self.base_freq + self.velocity * self.vel_depth + self.env_level * self.env_depth;
        self.freq = key_tracked_freq(base, self.note, self.keytrack, self.root_note);
        self.needs_update = true;
    }

    fn update_coefficients(&mut self) {
        self.update_coefficients_for_freq(self.freq);
    }

    fn update_coefficients_for_freq(&mut self, freq: f64) {
        let freq = freq.clamp(20.0, 20000.0);
        if !self.needs_update && (freq - self.last_freq).abs() < 0.1 {
            return; // Resonance and sample-rate changes also invalidate coefficients.
        }
        self.last_freq = freq;

        let omega = 2.0 * PI * freq / self.sample_rate;
        let sin_omega = omega.sin();
        let cos_omega = omega.cos();
        let q = resonance_to_q(self.resonance);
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

        // Process embedded modulation source (voice pool path)
        if self.mod_source.is_some() && self.mod_depth != 0.0 {
            self.mod_buffer.resize(ctx.block_size, 0.0);
            self.mod_source.as_mut().unwrap().process(ctx, &[], &mut self.mod_buffer);
        }

        // Determine audio input and modulation source.
        // Priority: graph connections > embedded mod_source > none.
        //
        // Graph path (lpf_mod + Arrow): inputs = [modulation, audio]
        // Voice pool path: inputs = [audio], mod from embedded mod_source
        let (input, graph_mod) = if inputs.len() >= 2 && self.mod_depth != 0.0 {
            (inputs.last().map(|i| *i).unwrap_or(&[]), Some(inputs[0]))
        } else {
            (inputs.first().map(|i| *i).unwrap_or(&[]), None)
        };

        let has_embedded_mod = self.mod_source.is_some() && self.mod_depth != 0.0;
        let has_modulation = graph_mod.is_some() || has_embedded_mod;

        if !has_modulation && self.needs_update {
            self.update_coefficients();
        }

        let channels = ctx.channels.max(1);
        let frames = output.len() / channels;
        for frame_idx in 0..frames {
            let base = frame_idx * channels;
            if has_modulation {
                let mod_val = if let Some(gm) = graph_mod {
                    let mut sum = 0.0_f64;
                    for ch in 0..channels {
                        sum += gm.get(base + ch).copied().unwrap_or(0.0) as f64;
                    }
                    sum / channels as f64
                } else {
                    self.mod_buffer.get(frame_idx).copied().unwrap_or(0.0) as f64
                };
                let modulated_freq = self.freq + mod_val * self.mod_depth;
                self.update_coefficients_for_freq(modulated_freq);
            }

            // Downmix input to mono for per-frame filter state.
            let x = if input.is_empty() {
                0.0_f64
            } else {
                let mut sum = 0.0_f64;
                for ch in 0..channels {
                    sum += input.get(base + ch).copied().unwrap_or(0.0) as f64;
                }
                sum / channels as f64
            };

            let y = self.a0 * x + self.a1 * self.x1 + self.a2 * self.x2
                - self.b1 * self.y1 - self.b2 * self.y2;

            self.x2 = self.x1;
            self.x1 = x;
            self.y2 = self.y1;
            self.y1 = y;

            let wet = y as f32;
            for ch in 0..channels {
                output[base + ch] = wet;
            }
        }
    }

    fn set_param(&mut self, name: &str, value: f32) {
        match name {
            "freq" | "frequency" | "cutoff" => {
                self.base_freq = (value as f64).clamp(20.0, 20000.0);
                self.recompute_freq();
            }
            "res" | "resonance" | "q" => {
                self.resonance = (value as f64).clamp(0.0, 1.0);
                self.needs_update = true;
            }
            "mod_depth" | "depth" => {
                self.mod_depth = value as f64;
            }
            // Per-note velocity (0..1), pushed by the synth voice at note-on.
            // Only moves the cutoff when this is a velocity-tracking filter.
            "velocity" => {
                if self.vel_depth != 0.0 {
                    self.velocity = (value as f64).clamp(0.0, 1.0);
                    self.recompute_freq();
                }
            }
            // Current amp-envelope level (0..1), pushed by the voice each block.
            // Only moves the cutoff when this is an envelope-tracking filter.
            "env_mod" => {
                if self.env_depth != 0.0 {
                    self.env_level = (value as f64).clamp(0.0, 1.0);
                    self.recompute_freq();
                }
            }
            "note" | "midi_note" => {
                self.note = value as f64;
                if self.keytrack != 0.0 {
                    self.recompute_freq();
                }
            }
            _ => {}
        }
    }

    fn reset(&mut self) {
        self.x1 = 0.0;
        self.x2 = 0.0;
        self.y1 = 0.0;
        self.y2 = 0.0;
    }

    fn debug_name(&self) -> &'static str {
        "Lpf"
    }

    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        let mut filter = Lpf::new(self.freq, self.resonance)
            .with_mod_depth(self.mod_depth)
            .with_vel_depth(self.vel_depth)
            .with_env_depth(self.env_depth)
            .with_key_tracking(self.keytrack, self.root_note);
        filter.base_freq = self.base_freq;
        filter.freq = key_tracked_freq(filter.base_freq, filter.note, filter.keytrack, filter.root_note);
        if let Some(ref source) = self.mod_source {
            filter.mod_source = source.clone_processor();
        }
        Some(Box::new(filter))
    }

    fn set_mod_source(&mut self, source: Box<dyn Processor>) {
        self.mod_source = Some(source);
    }
}

/// Highpass filter (2-pole).
pub struct Hpf {
    freq: f64,
    base_freq: f64,
    keytrack: f64,
    root_note: f64,
    note: f64,
    resonance: f64,
    // State variables
    x1: f64,
    x2: f64,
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
            base_freq: freq,
            keytrack: 0.0,
            root_note: 60.0,
            note: 60.0,
            resonance: resonance.clamp(0.0, 1.0),
            x1: 0.0,
            x2: 0.0,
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

    pub fn with_key_tracking(mut self, amount: f64, root_note: f64) -> Self {
        self.keytrack = amount.clamp(-2.0, 2.0);
        self.root_note = root_note;
        self.recompute_freq();
        self
    }

    fn recompute_freq(&mut self) {
        self.freq = key_tracked_freq(self.base_freq, self.note, self.keytrack, self.root_note);
        self.needs_update = true;
    }

    fn update_coefficients(&mut self) {
        let omega = 2.0 * PI * self.freq / self.sample_rate;
        let sin_omega = omega.sin();
        let cos_omega = omega.cos();
        let q = resonance_to_q(self.resonance);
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
        let channels = ctx.channels.max(1);
        let frames = output.len() / channels;

        for frame_idx in 0..frames {
            let base = frame_idx * channels;
            let x = if input.is_empty() {
                0.0_f64
            } else {
                let mut sum = 0.0_f64;
                for ch in 0..channels {
                    sum += input.get(base + ch).copied().unwrap_or(0.0) as f64;
                }
                sum / channels as f64
            };

            let y = self.a0 * x + self.a1 * self.x1 + self.a2 * self.x2
                - self.b1 * self.y1 - self.b2 * self.y2;

            self.x2 = self.x1;
            self.x1 = x;
            self.y2 = self.y1;
            self.y1 = y;

            let wet = y as f32;
            for ch in 0..channels {
                output[base + ch] = wet;
            }
        }
    }

    fn set_param(&mut self, name: &str, value: f32) {
        match name {
            "freq" | "frequency" | "cutoff" => {
                self.base_freq = (value as f64).clamp(20.0, 20000.0);
                self.recompute_freq();
            }
            "res" | "resonance" | "q" => {
                self.resonance = (value as f64).clamp(0.0, 1.0);
                self.needs_update = true;
            }
            "note" | "midi_note" => {
                self.note = value as f64;
                if self.keytrack != 0.0 { self.recompute_freq(); }
            }
            _ => {}
        }
    }

    fn reset(&mut self) {
        self.x1 = 0.0;
        self.x2 = 0.0;
        self.y1 = 0.0;
        self.y2 = 0.0;
    }

    fn debug_name(&self) -> &'static str {
        "Hpf"
    }

    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        Some(Box::new(Hpf::new(self.base_freq, self.resonance)
            .with_key_tracking(self.keytrack, self.root_note)))
    }
}

/// Bandpass filter.
pub struct Bpf {
    freq: f64,
    base_freq: f64,
    keytrack: f64,
    root_note: f64,
    note: f64,
    q: f64,
    // State variables
    x1: f64,
    x2: f64,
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
            base_freq: freq,
            keytrack: 0.0,
            root_note: 60.0,
            note: 60.0,
            q: q.max(0.1),
            x1: 0.0,
            x2: 0.0,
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

    pub fn with_key_tracking(mut self, amount: f64, root_note: f64) -> Self {
        self.keytrack = amount.clamp(-2.0, 2.0);
        self.root_note = root_note;
        self.recompute_freq();
        self
    }

    fn recompute_freq(&mut self) {
        self.freq = key_tracked_freq(self.base_freq, self.note, self.keytrack, self.root_note);
        self.needs_update = true;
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
        let channels = ctx.channels.max(1);
        let frames = output.len() / channels;

        for frame_idx in 0..frames {
            let base = frame_idx * channels;
            let x = if input.is_empty() {
                0.0_f64
            } else {
                let mut sum = 0.0_f64;
                for ch in 0..channels {
                    sum += input.get(base + ch).copied().unwrap_or(0.0) as f64;
                }
                sum / channels as f64
            };

            let y = self.a0 * x + self.a1 * self.x1 + self.a2 * self.x2
                - self.b1 * self.y1 - self.b2 * self.y2;

            self.x2 = self.x1;
            self.x1 = x;
            self.y2 = self.y1;
            self.y1 = y;

            let wet = y as f32;
            for ch in 0..channels {
                output[base + ch] = wet;
            }
        }
    }

    fn set_param(&mut self, name: &str, value: f32) {
        match name {
            "freq" | "frequency" | "cutoff" => {
                self.base_freq = (value as f64).clamp(20.0, 20000.0);
                self.recompute_freq();
            }
            "q" => {
                self.q = (value as f64).max(0.1);
                self.needs_update = true;
            }
            "note" | "midi_note" => {
                self.note = value as f64;
                if self.keytrack != 0.0 { self.recompute_freq(); }
            }
            _ => {}
        }
    }

    fn reset(&mut self) {
        self.x1 = 0.0;
        self.x2 = 0.0;
        self.y1 = 0.0;
        self.y2 = 0.0;
    }

    fn debug_name(&self) -> &'static str {
        "Bpf"
    }

    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        Some(Box::new(Bpf::new(self.base_freq, self.q)
            .with_key_tracking(self.keytrack, self.root_note)))
    }
}

/// Comb filter (short feedback delay).
pub struct CombFilter {
    buffer: Vec<f32>,
    write_pos: usize,
    delay_samples: usize,
    delay_time: f64, // seconds
    feedback: f64,   // -0.99..0.99
    damping: f64,    // 0..1 (high values are darker)
    mix: f64,
    feedback_state: f32,
    sample_rate: f64,
}

impl CombFilter {
    const MAX_DELAY_SECONDS: f64 = 0.1;

    pub fn new(delay_time: f64, feedback: f64, damping: f64, mix: f64) -> Self {
        let sample_rate = 44100.0;
        let max_samples = Self::max_delay_samples(sample_rate).max(2);
        let delay_samples = Self::clamp_delay_samples(delay_time, sample_rate, max_samples);
        Self {
            buffer: vec![0.0; max_samples],
            write_pos: 0,
            delay_samples,
            delay_time: delay_time.clamp(0.001, Self::MAX_DELAY_SECONDS),
            feedback: feedback.clamp(-0.99, 0.99),
            damping: damping.clamp(0.0, 1.0),
            mix: mix.clamp(0.0, 1.0),
            feedback_state: 0.0,
            sample_rate,
        }
    }

    fn max_delay_samples(sample_rate: f64) -> usize {
        (Self::MAX_DELAY_SECONDS * sample_rate).round() as usize
    }

    fn clamp_delay_samples(delay_time: f64, sample_rate: f64, max_samples: usize) -> usize {
        let max_delay = max_samples.saturating_sub(1).max(1);
        let raw = (delay_time.max(0.0) * sample_rate).round() as usize;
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

impl Processor for CombFilter {
    fn process(&mut self, ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
        if self.sample_rate != ctx.sample_rate {
            self.sample_rate = ctx.sample_rate;
            self.rebuild_buffer_for_sample_rate(self.sample_rate);
            self.recalculate_delay();
        }

        let input = inputs.first().map(|i| *i).unwrap_or(&[]);
        let channels = ctx.channels.max(1);
        let frames = output.len() / channels;

        for frame_idx in 0..frames {
            let base = frame_idx * channels;
            // Downmix input to mono
            let dry = if input.is_empty() {
                0.0_f32
            } else {
                let mut sum = 0.0_f32;
                for ch in 0..channels {
                    sum += input.get(base + ch).copied().unwrap_or(0.0);
                }
                sum / channels as f32
            };

            let read_pos = if self.write_pos >= self.delay_samples {
                self.write_pos - self.delay_samples
            } else {
                self.buffer.len() - self.delay_samples + self.write_pos
            };
            let delayed = self.buffer[read_pos];
            let filtered = delayed * (1.0 - self.damping as f32) + self.feedback_state * self.damping as f32;
            self.feedback_state = filtered;

            self.buffer[self.write_pos] = dry + filtered * self.feedback as f32;
            self.write_pos = (self.write_pos + 1) % self.buffer.len();

            let wet = dry * (1.0 - self.mix as f32) + delayed * self.mix as f32;
            for ch in 0..channels {
                output[base + ch] = wet;
            }
        }
    }

    fn set_param(&mut self, name: &str, value: f32) {
        match name {
            "time" | "delay" => {
                self.delay_time = (value as f64).clamp(0.001, Self::MAX_DELAY_SECONDS);
                self.recalculate_delay();
            }
            "feedback" | "fb" => self.feedback = (value as f64).clamp(-0.99, 0.99),
            "damping" | "damp" => self.damping = (value as f64).clamp(0.0, 1.0),
            "mix" | "wet" => self.mix = (value as f64).clamp(0.0, 1.0),
            _ => {}
        }
    }

    fn reset(&mut self) {
        self.buffer.fill(0.0);
        self.write_pos = 0;
        self.feedback_state = 0.0;
    }

    fn debug_name(&self) -> &'static str {
        "CombFilter"
    }

    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        Some(Box::new(CombFilter::new(
            self.delay_time,
            self.feedback,
            self.damping,
            self.mix,
        )))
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
        let channels = ctx.channels.max(1);
        let frames = output.len() / channels;

        for frame_idx in 0..frames {
            let base = frame_idx * channels;
            let v0 = if input.is_empty() {
                0.0_f64
            } else {
                let mut sum = 0.0_f64;
                for ch in 0..channels {
                    sum += input.get(base + ch).copied().unwrap_or(0.0) as f64;
                }
                sum / channels as f64
            };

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

            let wet = out as f32;
            for ch in 0..channels {
                output[base + ch] = wet;
            }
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

    fn debug_name(&self) -> &'static str {
        "Svf"
    }

    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        Some(Box::new(Svf::new(self.freq, self.resonance, self.mode)))
    }
}

/// 4-pole Moog-style ladder filter with self-oscillation.
///
/// This filter can self-oscillate at high resonance values (> 1.0),
/// creating screaming, aggressive filter sweeps essential for dubstep/brostep bass.
///
/// Based on the Huovilainen improved model with tanh saturation for stability.
pub struct LadderFilter {
    /// Cutoff frequency in Hz.
    freq: f64,
    base_freq: f64,
    keytrack: f64,
    root_note: f64,
    note: f64,
    /// Resonance (0.0 - 1.25+). Values > 1.0 enable self-oscillation.
    resonance: f64,
    /// Input drive for saturation (0.0 - 1.0).
    drive: f64,
    /// Modulation depth for cutoff.
    mod_depth: f64,
    /// 4 filter stages state variables.
    stage: [f64; 4],
    /// Delayed samples for feedback compensation.
    delay: [f64; 4],
    /// Last frequency for coefficient caching.
    last_freq: f64,
    /// Cached filter coefficient.
    g: f64,
    /// Sample rate.
    sample_rate: f64,
    /// Embedded modulation source for voice pool use.
    mod_source: Option<Box<dyn Processor>>,
    /// Scratch buffer for embedded mod_source output.
    mod_buffer: Vec<f32>,
}

impl LadderFilter {
    /// Create a new ladder filter.
    ///
    /// # Arguments
    /// * `freq` - Cutoff frequency in Hz (20-20000)
    /// * `resonance` - Resonance amount (0.0-1.25+). Values > 1.0 cause self-oscillation.
    pub fn new(freq: f64, resonance: f64) -> Self {
        let mut filter = Self {
            freq: freq.clamp(20.0, 20000.0),
            base_freq: freq.clamp(20.0, 20000.0),
            keytrack: 0.0,
            root_note: 60.0,
            note: 60.0,
            resonance: resonance.clamp(0.0, 1.25),
            drive: 0.0,
            mod_depth: 0.0,
            stage: [0.0; 4],
            delay: [0.0; 4],
            last_freq: 0.0,
            g: 0.0,
            sample_rate: 44100.0,
            mod_source: None,
            mod_buffer: Vec::new(),
        };
        filter.update_coefficients(freq);
        filter
    }

    /// Create a ladder filter with drive.
    pub fn with_drive(mut self, drive: f64) -> Self {
        self.drive = drive.clamp(0.0, 1.0);
        self
    }

    /// Create a ladder filter with modulation depth.
    pub fn with_mod_depth(mut self, depth: f64) -> Self {
        self.mod_depth = depth;
        self
    }

    pub fn with_key_tracking(mut self, amount: f64, root_note: f64) -> Self {
        self.keytrack = amount.clamp(-2.0, 2.0);
        self.root_note = root_note;
        self.recompute_freq();
        self
    }

    fn recompute_freq(&mut self) {
        self.freq = key_tracked_freq(self.base_freq, self.note, self.keytrack, self.root_note);
        self.last_freq = 0.0;
    }

    fn update_coefficients(&mut self, freq: f64) {
        let freq = freq.clamp(20.0, self.sample_rate * 0.45); // Nyquist limit
        if (freq - self.last_freq).abs() < 0.1 {
            return;
        }
        self.last_freq = freq;

        // Compute filter coefficient using bilinear transform
        let wc = 2.0 * PI * freq / self.sample_rate;
        self.g = (wc * 0.5).tan();
    }

    /// Fast tanh approximation for saturation.
    #[inline]
    fn fast_tanh(x: f64) -> f64 {
        let x2 = x * x;
        x * (27.0 + x2) / (27.0 + 9.0 * x2)
    }
}

impl Processor for LadderFilter {
    fn process(&mut self, ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
        if self.sample_rate != ctx.sample_rate {
            self.sample_rate = ctx.sample_rate;
            self.last_freq = 0.0; // Force coefficient recalculation
        }

        // Process embedded modulation source (voice pool path)
        if self.mod_source.is_some() && self.mod_depth != 0.0 {
            self.mod_buffer.resize(ctx.block_size, 0.0);
            self.mod_source.as_mut().unwrap().process(ctx, &[], &mut self.mod_buffer);
        }

        // Handle input routing: graph connections > embedded mod_source > none
        let (input, graph_mod) = if inputs.len() >= 2 && self.mod_depth != 0.0 {
            (inputs.last().copied().unwrap_or(&[]), Some(inputs[0]))
        } else {
            (inputs.first().copied().unwrap_or(&[]), None)
        };

        let has_embedded_mod = self.mod_source.is_some() && self.mod_depth != 0.0;
        let has_modulation = graph_mod.is_some() || has_embedded_mod;

        if !has_modulation {
            self.update_coefficients(self.freq);
        }

        // Resonance compensation - scale resonance to get proper feedback amount
        // 4.0 is the theoretical maximum for Moog ladder, but we allow >1.0 for self-oscillation
        let k = self.resonance * 4.0;

        let channels = ctx.channels.max(1);
        let frames = output.len() / channels;

        for frame_idx in 0..frames {
            let base = frame_idx * channels;
            // Apply cutoff modulation if present
            if has_modulation {
                let mod_val = if let Some(gm) = graph_mod {
                    let mut sum = 0.0_f64;
                    for ch in 0..channels {
                        sum += gm.get(base + ch).copied().unwrap_or(0.0) as f64;
                    }
                    sum / channels as f64
                } else {
                    self.mod_buffer.get(frame_idx).copied().unwrap_or(0.0) as f64
                };
                let modulated_freq = self.freq + mod_val * self.mod_depth;
                self.update_coefficients(modulated_freq);
            }

            // Downmix input to mono for the shared filter state
            let x = if input.is_empty() {
                0.0_f64
            } else {
                let mut sum = 0.0_f64;
                for ch in 0..channels {
                    sum += input.get(base + ch).copied().unwrap_or(0.0) as f64;
                }
                sum / channels as f64
            };

            let driven = if self.drive > 0.0 {
                Self::fast_tanh(x * (1.0 + self.drive * 4.0))
            } else {
                x
            };

            let feedback = self.delay[3];
            let input_stage = driven - k * feedback;
            let g = self.g;
            let g1 = g / (1.0 + g);

            let v1 = g1 * (Self::fast_tanh(input_stage) - self.delay[0]);
            self.stage[0] = v1 + self.delay[0];
            self.delay[0] = self.stage[0] + v1;

            let v2 = g1 * (Self::fast_tanh(self.stage[0]) - self.delay[1]);
            self.stage[1] = v2 + self.delay[1];
            self.delay[1] = self.stage[1] + v2;

            let v3 = g1 * (Self::fast_tanh(self.stage[1]) - self.delay[2]);
            self.stage[2] = v3 + self.delay[2];
            self.delay[2] = self.stage[2] + v3;

            let v4 = g1 * (Self::fast_tanh(self.stage[2]) - self.delay[3]);
            self.stage[3] = v4 + self.delay[3];
            self.delay[3] = self.stage[3] + v4;

            let out = self.stage[3];
            let wet = Self::fast_tanh(out) as f32;
            for ch in 0..channels {
                output[base + ch] = wet;
            }
        }
    }

    fn set_param(&mut self, name: &str, value: f32) {
        match name {
            "freq" | "frequency" | "cutoff" => {
                self.base_freq = (value as f64).clamp(20.0, 20000.0);
                self.recompute_freq();
            }
            "res" | "resonance" | "q" => {
                self.resonance = (value as f64).clamp(0.0, 1.25);
            }
            "drive" => {
                self.drive = (value as f64).clamp(0.0, 1.0);
            }
            "mod_depth" | "depth" => {
                self.mod_depth = value as f64;
            }
            "note" | "midi_note" => {
                self.note = value as f64;
                if self.keytrack != 0.0 { self.recompute_freq(); }
            }
            _ => {}
        }
    }

    fn reset(&mut self) {
        self.stage = [0.0; 4];
        self.delay = [0.0; 4];
    }

    fn debug_name(&self) -> &'static str {
        "LadderFilter"
    }

    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        let mut filter = LadderFilter::new(self.base_freq, self.resonance)
            .with_drive(self.drive)
            .with_mod_depth(self.mod_depth)
            .with_key_tracking(self.keytrack, self.root_note);
        if let Some(ref source) = self.mod_source {
            filter.mod_source = source.clone_processor();
        }
        Some(Box::new(filter))
    }

    fn set_mod_source(&mut self, source: Box<dyn Processor>) {
        self.mod_source = Some(source);
    }
}

/// Vowel formant data: 3 formant frequencies and gains per vowel.
struct VowelFormant {
    freqs: [f64; 3],
    gains: [f64; 3],
}

const VOWEL_TABLE: [VowelFormant; 5] = [
    VowelFormant { freqs: [800.0, 1150.0, 2900.0], gains: [1.0, 0.5, 0.25] },   // A
    VowelFormant { freqs: [350.0, 2000.0, 2800.0], gains: [1.0, 0.4, 0.2] },     // E
    VowelFormant { freqs: [270.0, 2300.0, 3000.0], gains: [1.0, 0.3, 0.15] },    // I
    VowelFormant { freqs: [450.0, 800.0, 2830.0], gains: [1.0, 0.4, 0.2] },      // O
    VowelFormant { freqs: [325.0, 700.0, 2530.0], gains: [1.0, 0.3, 0.15] },     // U
];

/// Formant filter for vowel-shaped filtering.
///
/// Uses 3 parallel bandpass filters at vowel-specific frequencies.
/// The `morph` parameter (0.0–1.0) interpolates across vowels A→E→I→O→U.
pub struct FormantFilter {
    /// Biquad coefficients per formant band [b0, b1, b2, a1, a2].
    bands: [[f64; 5]; 3],
    /// Biquad state per band (transposed direct form II).
    states: [[f64; 2]; 3],
    /// Per-band interpolated gain.
    gains: [f64; 3],
    /// Current morph position 0.0–1.0.
    morph: f64,
    /// Modulation depth (how much mod source affects morph).
    mod_depth: f64,
    /// Last morph value used for coefficient computation.
    last_morph: f64,
    sample_rate: f64,
    /// Embedded modulation source (e.g., LFO).
    mod_source: Option<Box<dyn Processor>>,
    /// Scratch buffer for mod source output.
    mod_buffer: Vec<f32>,
}

impl FormantFilter {
    /// Create a new formant filter.
    ///
    /// # Arguments
    /// * `morph` - Vowel morph position (0.0 = A, 0.25 = E, 0.5 = I, 0.75 = O, 1.0 = U)
    /// * `mod_depth` - How much modulation affects the morph parameter
    pub fn new(morph: f64, mod_depth: f64) -> Self {
        let mut filter = Self {
            bands: [[0.0; 5]; 3],
            states: [[0.0; 2]; 3],
            gains: [1.0, 0.5, 0.25],
            morph: morph.clamp(0.0, 1.0),
            mod_depth,
            last_morph: -1.0, // Force initial computation
            sample_rate: 44100.0,
            mod_source: None,
            mod_buffer: Vec::new(),
        };
        filter.update_coefficients(filter.morph);
        filter
    }

    /// Interpolate between two vowels and compute bandpass coefficients.
    fn update_coefficients(&mut self, morph: f64) {
        let morph = morph.clamp(0.0, 1.0);
        if (morph - self.last_morph).abs() < 0.001 {
            return;
        }
        self.last_morph = morph;

        // Map morph 0–1 to vowel pair
        let pos = morph * 4.0; // 5 vowels, 4 intervals
        let idx_a = (pos.floor() as usize).min(3);
        let idx_b = idx_a + 1;
        let frac = pos - pos.floor();

        let va = &VOWEL_TABLE[idx_a];
        let vb = &VOWEL_TABLE[idx_b];

        let q = 8.0; // Narrow resonant peaks characteristic of vocal tracts

        for band in 0..3 {
            let freq = va.freqs[band] * (1.0 - frac) + vb.freqs[band] * frac;
            self.gains[band] = va.gains[band] * (1.0 - frac) + vb.gains[band] * frac;

            // Bandpass biquad coefficients (same formula as Bpf)
            let omega = 2.0 * PI * freq / self.sample_rate;
            let sin_omega = omega.sin();
            let cos_omega = omega.cos();
            let alpha = sin_omega / (2.0 * q);

            let a0 = 1.0 + alpha;
            self.bands[band] = [
                alpha / a0,           // b0
                0.0,                  // b1
                -alpha / a0,          // b2
                -2.0 * cos_omega / a0, // a1
                (1.0 - alpha) / a0,   // a2
            ];
        }
    }

    fn process_biquad(x: f64, state: &mut [f64; 2], coeffs: &[f64; 5]) -> f64 {
        let y = coeffs[0] * x + state[0];
        state[0] = coeffs[1] * x - coeffs[3] * y + state[1];
        state[1] = coeffs[2] * x - coeffs[4] * y;
        y
    }
}

impl Processor for FormantFilter {
    fn process(&mut self, ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
        if self.sample_rate != ctx.sample_rate {
            self.sample_rate = ctx.sample_rate;
            self.last_morph = -1.0; // Force recalculation
        }

        // Process embedded modulation source
        if self.mod_source.is_some() && self.mod_depth != 0.0 {
            self.mod_buffer.resize(ctx.block_size, 0.0);
            self.mod_source.as_mut().unwrap().process(ctx, &[], &mut self.mod_buffer);
        }

        let (input, graph_mod) = if inputs.len() >= 2 && self.mod_depth != 0.0 {
            (inputs.last().copied().unwrap_or(&[]), Some(inputs[0]))
        } else {
            (inputs.first().copied().unwrap_or(&[]), None)
        };

        let has_embedded_mod = self.mod_source.is_some() && self.mod_depth != 0.0;
        let has_modulation = graph_mod.is_some() || has_embedded_mod;

        if !has_modulation {
            self.update_coefficients(self.morph);
        }

        let channels = ctx.channels.max(1);
        let frames = output.len() / channels;

        for frame_idx in 0..frames {
            let base = frame_idx * channels;
            if has_modulation {
                let mod_val = if let Some(gm) = graph_mod {
                    let mut s = 0.0_f64;
                    for ch in 0..channels {
                        s += gm.get(base + ch).copied().unwrap_or(0.0) as f64;
                    }
                    s / channels as f64
                } else {
                    self.mod_buffer.get(frame_idx).copied().unwrap_or(0.0) as f64
                };
                let effective_morph = (self.morph + mod_val * self.mod_depth).clamp(0.0, 1.0);
                self.update_coefficients(effective_morph);
            }

            let x = if input.is_empty() {
                0.0_f64
            } else {
                let mut s = 0.0_f64;
                for ch in 0..channels {
                    s += input.get(base + ch).copied().unwrap_or(0.0) as f64;
                }
                s / channels as f64
            };

            let mut sum = 0.0;
            for band in 0..3 {
                let coeffs = &self.bands[band];
                let y = Self::process_biquad(x, &mut self.states[band], coeffs);
                sum += y * self.gains[band];
            }

            let wet = sum as f32;
            for ch in 0..channels {
                output[base + ch] = wet;
            }
        }
    }

    fn set_param(&mut self, name: &str, value: f32) {
        match name {
            "morph" | "vowel" => {
                self.morph = (value as f64).clamp(0.0, 1.0);
                self.last_morph = -1.0;
            }
            "mod_depth" | "depth" => {
                self.mod_depth = value as f64;
            }
            _ => {}
        }
    }

    fn reset(&mut self) {
        self.states = [[0.0; 2]; 3];
    }

    fn debug_name(&self) -> &'static str {
        "FormantFilter"
    }

    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        let mut filter = FormantFilter::new(self.morph, self.mod_depth);
        if let Some(ref source) = self.mod_source {
            filter.mod_source = source.clone_processor();
        }
        Some(Box::new(filter))
    }

    fn set_mod_source(&mut self, source: Box<dyn Processor>) {
        self.mod_source = Some(source);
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

    /// Brightness probe: how much of a 3.5 kHz tone survives the filter (RMS
    /// after settling). 3.5 kHz sits between the two test cutoffs (~1.1 kHz at
    /// low velocity, ~8.3 kHz at full), so a velocity-opened filter passes it
    /// while a closed one rejects it.
    fn brightness(filter: &mut dyn Processor, ctx: &ProcessContext) -> f32 {
        let sr = ctx.sample_rate as f32;
        let mut phase = 0u64;
        let mut output = vec![0.0f32; 256];
        let mut last = 0.0f32;
        for _ in 0..8 {
            let input: Vec<f32> = (0..256)
                .map(|i| (2.0 * std::f32::consts::PI * 3500.0 * (phase + i as u64) as f32 / sr).sin())
                .collect();
            filter.process(ctx, &[&input], &mut output);
            phase += 256;
            last = (output.iter().map(|s| s * s).sum::<f32>() / output.len() as f32).sqrt();
        }
        last
    }

    #[test]
    fn lpf_vel_velocity_opens_the_cutoff() {
        let ctx = make_ctx(44100.0, 256);
        // base 300 Hz, +8000 Hz at full velocity.
        let mut quiet = Lpf::new(300.0, 0.3).with_vel_depth(8000.0);
        let mut loud = Lpf::new(300.0, 0.3).with_vel_depth(8000.0);
        quiet.set_param("velocity", 0.1); // cutoff ≈ 1100 Hz
        loud.set_param("velocity", 1.0); // cutoff ≈ 8300 Hz
        let bq = brightness(&mut quiet, &ctx);
        let bl = brightness(&mut loud, &ctx);
        assert!(bl > bq * 2.0, "louder note should be much brighter: quiet={bq}, loud={bl}");
    }

    #[test]
    fn plain_lpf_ignores_velocity() {
        let ctx = make_ctx(44100.0, 256);
        // vel_depth defaults to 0 → a velocity push must not move the cutoff.
        let mut a = Lpf::new(1500.0, 0.3);
        let mut b = Lpf::new(1500.0, 0.3);
        a.set_param("velocity", 0.1);
        b.set_param("velocity", 1.0);
        let ba = brightness(&mut a, &ctx);
        let bb = brightness(&mut b, &ctx);
        assert!((ba - bb).abs() < 1e-4, "plain lpf must be velocity-independent: {ba} vs {bb}");
    }

    #[test]
    fn lpf_env_envelope_sweeps_the_cutoff() {
        let ctx = make_ctx(44100.0, 256);
        // base 300 Hz, +7000 Hz at the envelope peak.
        let mut closed = Lpf::new(300.0, 0.3).with_env_depth(7000.0);
        let mut open = Lpf::new(300.0, 0.3).with_env_depth(7000.0);
        closed.set_param("env_mod", 0.05); // attack just starting → ~650 Hz
        open.set_param("env_mod", 1.0); // peak → ~7300 Hz
        let bc = brightness(&mut closed, &ctx);
        let bo = brightness(&mut open, &ctx);
        assert!(bo > bc * 2.0, "open envelope should be much brighter: closed={bc}, open={bo}");
    }

    #[test]
    fn plain_lpf_ignores_env_mod() {
        let ctx = make_ctx(44100.0, 256);
        let mut a = Lpf::new(1500.0, 0.3);
        let mut b = Lpf::new(1500.0, 0.3);
        a.set_param("env_mod", 0.05);
        b.set_param("env_mod", 1.0);
        let ba = brightness(&mut a, &ctx);
        let bb = brightness(&mut b, &ctx);
        assert!((ba - bb).abs() < 1e-4, "plain lpf must ignore env_mod: {ba} vs {bb}");
    }

    #[test]
    fn lpf_vel_survives_clone() {
        // Voices are built by cloning a template (SynthVoice::from_template), so
        // the velocity behaviour must round-trip through clone_processor or
        // pooled playback would silently lose it.
        let ctx = make_ctx(44100.0, 256);
        let template = Lpf::new(300.0, 0.3).with_vel_depth(8000.0);
        let mut quiet = template.clone_processor().expect("Lpf is clonable");
        let mut loud = template.clone_processor().expect("Lpf is clonable");
        quiet.set_param("velocity", 0.1);
        loud.set_param("velocity", 1.0);
        assert!(
            brightness(loud.as_mut(), &ctx) > brightness(quiet.as_mut(), &ctx) * 2.0,
            "cloned velocity-filter must still open with velocity",
        );
    }

    #[test]
    fn lpf_key_tracking_follows_each_note_in_semitones() {
        let mut filter = Lpf::new(1000.0, 0.3).with_key_tracking(1.0, 60.0);
        filter.set_param("note", 48.0);
        assert!((filter.freq - 500.0).abs() < 1e-9);
        filter.set_param("note", 60.0);
        assert!((filter.freq - 1000.0).abs() < 1e-9);
        filter.set_param("note", 72.0);
        assert!((filter.freq - 2000.0).abs() < 1e-9);
    }

    #[test]
    fn zero_key_tracking_preserves_fixed_cutoff() {
        let mut filter = Lpf::new(1000.0, 0.3).with_key_tracking(0.0, 60.0);
        filter.set_param("note", 84.0);
        assert!((filter.freq - 1000.0).abs() < 1e-9);
    }

    #[test]
    fn key_tracking_composes_with_velocity_and_envelope() {
        let mut filter = Lpf::new(500.0, 0.3)
            .with_vel_depth(1000.0)
            .with_env_depth(500.0)
            .with_key_tracking(1.0, 60.0);
        filter.set_param("velocity", 0.5);
        filter.set_param("env_mod", 1.0);
        filter.set_param("note", 72.0);
        assert!((filter.freq - 3000.0).abs() < 1e-9);
    }

    #[test]
    fn key_tracking_survives_voice_clone() {
        let template = Lpf::new(1000.0, 0.3).with_key_tracking(0.5, 60.0);
        let mut voice_filter = template.clone_processor().expect("Lpf is clonable");
        voice_filter.set_param("note", 84.0);
        let ctx = make_ctx(44100.0, 256);
        let mut reference = Lpf::new(2000.0, 0.3);
        let tracked_brightness = brightness(voice_filter.as_mut(), &ctx);
        let reference_brightness = brightness(&mut reference, &ctx);
        assert!((tracked_brightness - reference_brightness).abs() < 1e-4);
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

    #[test]
    fn test_comb_mix_zero_passthrough() {
        let ctx = make_ctx(44100.0, 64);
        let input: Vec<f32> = (0..64).map(|i| (i as f32 / 64.0) * 0.8 - 0.4).collect();
        let mut comb = CombFilter::new(0.012, 0.45, 0.25, 0.0);
        let mut output = vec![0.0f32; 64];

        comb.process(&ctx, &[&input], &mut output);

        let max_diff = input.iter().zip(output.iter())
            .map(|(a, b)| (a - b).abs())
            .fold(0.0_f32, f32::max);
        assert!(max_diff < 1e-6, "comb mix=0 should be transparent: max_diff={}", max_diff);
    }

    #[test]
    fn test_comb_delay_time_scales_with_sample_rate() {
        let mut comb = CombFilter::new(0.015, 0.4, 0.2, 1.0);

        comb.sample_rate = 44100.0;
        comb.recalculate_delay();
        let ms_44k = comb.delay_samples as f64 * 1000.0 / comb.sample_rate;

        comb.sample_rate = 96000.0;
        comb.recalculate_delay();
        let ms_96k = comb.delay_samples as f64 * 1000.0 / comb.sample_rate;

        assert!(
            (ms_44k - ms_96k).abs() < 0.05,
            "comb delay should be sample-rate invariant: 44.1k={}ms 96k={}ms",
            ms_44k,
            ms_96k
        );
    }

    #[test]
    fn test_comb_clone_preserves_params() {
        let ctx = make_ctx(44100.0, 128);
        let input = vec![0.5f32; 128];

        let mut comb = CombFilter::new(0.013, -0.36, 0.42, 0.73);
        let mut cloned = comb.clone_processor().expect("comb should clone");

        let mut out_a = vec![0.0f32; 128];
        let mut out_b = vec![0.0f32; 128];
        comb.process(&ctx, &[&input], &mut out_a);
        cloned.process(&ctx, &[&input], &mut out_b);

        let max_diff = out_a.iter().zip(out_b.iter())
            .map(|(a, b)| (a - b).abs())
            .fold(0.0_f32, f32::max);
        assert!(max_diff < 1e-6, "cloned comb should match output: max_diff={}", max_diff);
    }

    #[test]
    fn test_ladder_passes_dc() {
        let ctx = make_ctx(44100.0, 256);
        let mut filter = LadderFilter::new(1000.0, 0.3); // Lower resonance for DC pass
        let input = vec![0.5f32; 256];
        let mut output = vec![0.0f32; 256];

        // Process multiple times to let filter settle
        for _ in 0..50 {
            filter.process(&ctx, &[&input], &mut output);
        }

        // DC should pass through LP filter (with some attenuation due to saturation)
        // At high resonance, DC gets more attenuated
        assert!(output[255] > 0.2, "Expected DC to pass through, got {}", output[255]);
    }

    #[test]
    fn test_ladder_self_oscillation() {
        let ctx = make_ctx(44100.0, 4410); // 100ms at 44.1kHz
        let mut filter = LadderFilter::new(440.0, 1.1); // Above 1.0 for self-oscillation
        let input = vec![0.0f32; 4410]; // No input - let it self-oscillate
        let mut output = vec![0.0f32; 4410];

        // Give it a tiny kick to start oscillation
        let mut kick = vec![0.0f32; 4410];
        kick[0] = 0.1;
        filter.process(&ctx, &[&kick], &mut output);

        // Process with no input
        for _ in 0..5 {
            filter.process(&ctx, &[&input], &mut output);
        }

        // Should have some oscillation (non-zero output)
        let max = output.iter().cloned().fold(0.0f32, |a, b| a.max(b.abs()));
        assert!(max > 0.01, "Expected self-oscillation, got max amplitude: {}", max);
    }

    #[test]
    fn test_lpf_embedded_mod_source_varies_output() {
        use crate::audio::modulation::{Lfo, LfoShape};

        let block_size = 4410; // 100ms at 44.1kHz — enough for LFO at 4Hz to sweep
        let ctx = make_ctx(44100.0, block_size);

        // Unmodulated filter: constant cutoff
        let mut static_filter = Lpf::new(300.0, 0.7);
        let input = vec![0.5f32; block_size]; // constant audio input
        let mut static_output = vec![0.0f32; block_size];
        static_filter.process(&ctx, &[&input], &mut static_output);

        // Modulated filter: LFO sweeping cutoff
        let lfo = Box::new(Lfo::new(4.0, LfoShape::Sine));
        let mut mod_filter = Lpf::new(300.0, 0.7).with_mod_depth(2000.0);
        mod_filter.set_mod_source(lfo);
        let mut mod_output = vec![0.0f32; block_size];
        mod_filter.process(&ctx, &[&input], &mut mod_output);

        // The modulated output should differ from the static output
        let diff: f32 = static_output.iter().zip(mod_output.iter())
            .map(|(a, b)| (a - b).abs())
            .sum();
        assert!(diff > 0.1, "embedded LFO should cause output to differ from static filter, diff={}", diff);
    }

    #[test]
    fn test_lpf_clone_preserves_mod_source() {
        use crate::audio::modulation::{Lfo, LfoShape};

        let lfo = Box::new(Lfo::new(4.0, LfoShape::Sine));
        let mut filter = Lpf::new(300.0, 0.7).with_mod_depth(2000.0);
        filter.set_mod_source(lfo);

        let cloned = filter.clone_processor().expect("Lpf should be cloneable");

        // Process the clone — it should produce modulated output (not silence or static)
        let block_size = 4410;
        let ctx = make_ctx(44100.0, block_size);
        let input = vec![0.5f32; block_size];

        let mut static_output = vec![0.0f32; block_size];
        let mut cloned_output = vec![0.0f32; block_size];

        // Static reference (no mod)
        let mut static_filter = Lpf::new(300.0, 0.7);
        static_filter.process(&ctx, &[&input], &mut static_output);

        // Cloned modulated filter
        let ctx2 = make_ctx(44100.0, block_size);
        cloned.clone_processor().unwrap().process(&ctx2, &[&input], &mut cloned_output);

        let diff: f32 = static_output.iter().zip(cloned_output.iter())
            .map(|(a, b)| (a - b).abs())
            .sum();
        assert!(diff > 0.1, "cloned filter should preserve mod_source, diff={}", diff);
    }

    #[test]
    fn test_formant_vowel_a_peaks() {
        // morph=0 (vowel A): output spectrum should peak near 800Hz and 1150Hz
        let sample_rate = 44100.0;
        let block_size = 4096;
        let ctx = make_ctx(sample_rate, block_size);

        let mut formant = FormantFilter::new(0.0, 0.0);

        // Generate 800Hz sine (near formant A's F1) — should pass well
        let input_800: Vec<f32> = (0..block_size)
            .map(|i| (2.0 * PI * 800.0 * i as f64 / sample_rate).sin() as f32)
            .collect();
        let mut output_800 = vec![0.0f32; block_size];
        formant.process(&ctx, &[&input_800], &mut output_800);

        // Generate 100Hz sine (far from any A formant) — should be attenuated
        formant.reset();
        let input_100: Vec<f32> = (0..block_size)
            .map(|i| (2.0 * PI * 100.0 * i as f64 / sample_rate).sin() as f32)
            .collect();
        let mut output_100 = vec![0.0f32; block_size];
        formant.process(&ctx, &[&input_100], &mut output_100);

        let rms_800: f64 = (output_800.iter().map(|s| (*s as f64).powi(2)).sum::<f64>() / block_size as f64).sqrt();
        let rms_100: f64 = (output_100.iter().map(|s| (*s as f64).powi(2)).sum::<f64>() / block_size as f64).sqrt();
        assert!(rms_800 > rms_100 * 2.0,
            "800Hz should be much louder than 100Hz at vowel A, got rms_800={}, rms_100={}", rms_800, rms_100);
    }

    #[test]
    fn test_formant_vowel_u_peaks() {
        // morph=1 (vowel U): spectrum should peak near 325Hz and 700Hz
        let sample_rate = 44100.0;
        let block_size = 4096;
        let ctx = make_ctx(sample_rate, block_size);

        let mut formant = FormantFilter::new(1.0, 0.0);

        // Generate 325Hz sine (near formant U's F1)
        let input_325: Vec<f32> = (0..block_size)
            .map(|i| (2.0 * PI * 325.0 * i as f64 / sample_rate).sin() as f32)
            .collect();
        let mut output_325 = vec![0.0f32; block_size];
        formant.process(&ctx, &[&input_325], &mut output_325);

        // Generate 5000Hz sine (far from U formants)
        formant.reset();
        let input_5k: Vec<f32> = (0..block_size)
            .map(|i| (2.0 * PI * 5000.0 * i as f64 / sample_rate).sin() as f32)
            .collect();
        let mut output_5k = vec![0.0f32; block_size];
        formant.process(&ctx, &[&input_5k], &mut output_5k);

        let rms_325: f64 = (output_325.iter().map(|s| (*s as f64).powi(2)).sum::<f64>() / block_size as f64).sqrt();
        let rms_5k: f64 = (output_5k.iter().map(|s| (*s as f64).powi(2)).sum::<f64>() / block_size as f64).sqrt();
        assert!(rms_325 > rms_5k * 2.0,
            "325Hz should be much louder than 5kHz at vowel U, got rms_325={}, rms_5k={}", rms_325, rms_5k);
    }

    #[test]
    fn test_formant_clone_preserves_mod_source() {
        use crate::audio::modulation::{Lfo, LfoShape};

        let lfo = Box::new(Lfo::new(4.0, LfoShape::Sine));
        let mut filter = FormantFilter::new(0.5, 1.0);
        filter.set_mod_source(lfo);

        let cloned = filter.clone_processor().expect("FormantFilter should be cloneable");

        // Process clone — should produce modulated output
        let block_size = 4410;
        let ctx = make_ctx(44100.0, block_size);
        let input = vec![0.5f32; block_size];

        let mut static_output = vec![0.0f32; block_size];
        let mut cloned_output = vec![0.0f32; block_size];

        let mut static_filter = FormantFilter::new(0.5, 0.0);
        static_filter.process(&ctx, &[&input], &mut static_output);

        let ctx2 = make_ctx(44100.0, block_size);
        cloned.clone_processor().unwrap().process(&ctx2, &[&input], &mut cloned_output);

        let diff: f32 = static_output.iter().zip(cloned_output.iter())
            .map(|(a, b)| (a - b).abs())
            .sum();
        assert!(diff > 0.01, "cloned formant filter should preserve mod_source, diff={}", diff);
    }
}

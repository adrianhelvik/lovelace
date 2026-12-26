//! Filter implementations.
//!
//! Various filter types for sound shaping.

use std::f64::consts::PI;

use crate::audio::graph::{flush_tiny, flush_tiny_f32};
use crate::audio::graph::{buffers_fit, copy_buffers, downcastable, state_source, Processor, ProcessContext};
use crate::stdlib::glide::Glide;

/// While a control glides, a filter works out new coefficients this often.
const GLIDE_STEP_FRAMES: usize = 16;

/// Map normalized resonance (0.0–1.0) to Q factor.
/// Starts at Butterworth Q (0.707) for flat response, ramps to 10 for resonant peak.
/// Quadratic curve keeps low resonance near-flat (musical default).
pub(crate) fn resonance_to_q(resonance: f64) -> f64 {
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

/// `freq` moved by `octaves`. A sound's LFO moves a cutoff this way. With no
/// LFO, the cutoff stays exactly as it was.
fn with_lfo(freq: f64, octaves: f64) -> f64 {
    if octaves == 0.0 { freq } else { freq * octaves.exp2() }
}

/// Number of channels that get their own filter state. Channel 0 is left and
/// channel 1 is right. Any further channel receives the mean of the two.
const FILTER_CHANNELS: usize = 2;

/// Reads one input sample as `f64`. A missing input or a short buffer reads as
/// silence.
#[inline]
fn input_sample(input: &[f32], idx: usize) -> f64 {
    input.get(idx).copied().unwrap_or(0.0) as f64
}

/// Writes the mean of channels 0 and 1 to every channel after them in one
/// frame. A frame with two channels or fewer is left as is.
#[inline]
fn fill_extra_channels(frame: &mut [f32]) {
    if frame.len() > FILTER_CHANNELS {
        let mean = (frame[0] + frame[1]) * 0.5;
        for sample in &mut frame[FILTER_CHANNELS..] {
            *sample = mean;
        }
    }
}

/// Averages the channels of one frame of a control signal, such as a cutoff
/// modulation input.
#[inline]
fn control_value(signal: &[f32], base: usize, channels: usize) -> f64 {
    let mut sum = 0.0_f64;
    for ch in 0..channels {
        sum += signal.get(base + ch).copied().unwrap_or(0.0) as f64;
    }
    sum / channels as f64
}

/// `freq` limited to what a filter at `sample_rate` can reach: 20 Hz up to
/// 20 kHz, and never above 45 % of the sample rate. A cutoff at or above half
/// the sample rate has no meaning and makes a recursive filter unstable.
pub fn cutoff_for_rate(freq: f64, sample_rate: f64) -> f64 {
    let top = (0.45 * sample_rate).min(20000.0);
    freq.clamp(20.0_f64.min(top), top)
}

/// Memory of one channel of a direct-form-I biquad: the last two inputs and
/// the last two outputs.
#[derive(Debug, Clone, Copy, Default)]
struct BiquadState {
    x1: f64,
    x2: f64,
    y1: f64,
    y2: f64,
}

impl BiquadState {
    #[inline]
    fn process(&mut self, x: f64, a0: f64, a1: f64, a2: f64, b1: f64, b2: f64) -> f64 {
        let y = flush_tiny(a0 * x + a1 * self.x1 + a2 * self.x2 - b1 * self.y1 - b2 * self.y2);
        self.x2 = self.x1;
        self.x1 = x;
        self.y2 = self.y1;
        self.y1 = y;
        y
    }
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
    /// How many octaves a sound's LFO moves the cutoff, pushed by the synth
    /// voice through `set_param("lfo_cutoff")`.
    lfo_octaves: f64,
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
    /// value every 16 samples (`set_param("env_mod")`), so the filter opens and closes
    /// with the note — the classic "plucky / breathing" filter sweep.
    env_depth: f64,
    /// Retained per-note sources so velocity, envelope, and key tracking compose.
    velocity: f64,
    env_level: f64,
    keytrack: f64,
    root_note: f64,
    note: f64,
    /// Filter memory, one per channel.
    state: [BiquadState; FILTER_CHANNELS],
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
    /// The cutoff as a base-2 logarithm and the resonance, while a hand
    /// moves them.
    cutoff_glide: Glide,
    res_glide: Glide,
}

impl Lpf {
    pub fn new(freq: f64, resonance: f64) -> Self {
        Self {
            freq,
            resonance: resonance.clamp(0.0, 1.0),
            mod_depth: 0.0,
            lfo_octaves: 0.0,
            base_freq: freq,
            vel_depth: 0.0,
            env_depth: 0.0,
            velocity: 0.0,
            env_level: 0.0,
            keytrack: 0.0,
            root_note: 60.0,
            note: 60.0,
            state: [BiquadState::default(); FILTER_CHANNELS],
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
            cutoff_glide: Glide::new(0.0),
            res_glide: Glide::new(0.0),
        }
    }

    /// Move the gliding cutoff and resonance on by `frames` frames.
    fn step_glides(&mut self, frames: u32) {
        if self.cutoff_glide.is_moving() {
            self.base_freq = self.cutoff_glide.advance(frames).exp2();
            self.recompute_freq();
        }
        if self.res_glide.is_moving() {
            self.resonance = self.res_glide.advance(frames);
            self.needs_update = true;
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
        self.freq = with_lfo(key_tracked_freq(base, self.note, self.keytrack, self.root_note), self.lfo_octaves);
        self.needs_update = true;
    }

    fn update_coefficients(&mut self) {
        self.update_coefficients_for_freq(self.freq);
    }

    fn update_coefficients_for_freq(&mut self, freq: f64) {
        let freq = cutoff_for_rate(freq, self.sample_rate);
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
    downcastable!();

    fn copy_state_from(&mut self, other: &dyn Processor) -> bool {
        let Some(other) = state_source::<Self>(other) else { return false };
        self.state = other.state;
        true
    }

    fn process(&mut self, ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
        if self.sample_rate != ctx.sample_rate {
            self.sample_rate = ctx.sample_rate;
            self.needs_update = true;
        }

        let channels = ctx.channels.max(1);

        // Process embedded modulation source (voice pool path). It writes
        // interleaved frames like any other processor.
        if let Some(source) = self.mod_source.as_mut().filter(|_| self.mod_depth != 0.0) {
            self.mod_buffer.resize(ctx.block_size * channels, 0.0);
            source.process(ctx, &[], &mut self.mod_buffer);
        }

        // Determine audio input and modulation source.
        // Priority: graph connections > embedded mod_source > none.
        //
        // Graph path (lpf_mod + Arrow): inputs = [modulation, audio]
        // Voice pool path: inputs = [audio], mod from embedded mod_source
        // The audio is the last input. With two, the first is the
        // modulation, which moves the cutoff when there is a depth.
        let input = inputs.last().copied().unwrap_or(&[]);
        let graph_mod = (inputs.len() >= 2 && self.mod_depth != 0.0).then(|| inputs[0]);

        let has_embedded_mod = self.mod_source.is_some() && self.mod_depth != 0.0;
        let has_modulation = graph_mod.is_some() || has_embedded_mod;

        if !has_modulation && self.needs_update {
            self.update_coefficients();
        }

        let filtered = channels.min(FILTER_CHANNELS);
        let frames = output.len() / channels;
        let gliding = self.cutoff_glide.is_moving() || self.res_glide.is_moving();

        if !has_modulation && !gliding && input.len() >= output.len() && channels <= FILTER_CHANNELS {
            let (a0, a1, a2, b1, b2) = (self.a0, self.a1, self.a2, self.b1, self.b2);
            if channels == 1 {
                let st = &mut self.state[0];
                if st.x1 == 0.0 && st.x2 == 0.0 && st.y1 == 0.0 && st.y2 == 0.0
                    && input[..frames].iter().all(|&x| x == 0.0)
                {
                    output[..frames].fill(0.0);
                    return;
                }
                let (mut x1, mut x2, mut y1, mut y2) = (st.x1, st.x2, st.y1, st.y2);
                for (out, &inp) in output[..frames].iter_mut().zip(&input[..frames]) {
                    let x = inp as f64;
                    let y = a0 * x + a1 * x1 + a2 * x2 - b1 * y1 - b2 * y2;
                    x2 = x1;
                    x1 = x;
                    y2 = y1;
                    y1 = y;
                    *out = y as f32;
                }
                (st.x1, st.x2, st.y1, st.y2) = (x1, x2, flush_tiny(y1), flush_tiny(y2));
                return;
            }
            if channels == 2 {
                let s0 = self.state[0];
                let s1 = self.state[1];
                let len = frames * 2;
                if s0.x1 == 0.0 && s0.x2 == 0.0 && s0.y1 == 0.0 && s0.y2 == 0.0
                    && s1.x1 == 0.0 && s1.x2 == 0.0 && s1.y1 == 0.0 && s1.y2 == 0.0
                    && input[..len].iter().all(|&x| x == 0.0)
                {
                    output[..len].fill(0.0);
                    return;
                }
                let (mut lx1, mut lx2, mut ly1, mut ly2) = (s0.x1, s0.x2, s0.y1, s0.y2);
                let (mut rx1, mut rx2, mut ry1, mut ry2) = (s1.x1, s1.x2, s1.y1, s1.y2);
                for (out_pair, in_pair) in output[..len].chunks_exact_mut(2).zip(input[..len].chunks_exact(2)) {
                    let lx = in_pair[0] as f64;
                    let rx = in_pair[1] as f64;
                    let ly = a0 * lx + a1 * lx1 + a2 * lx2 - b1 * ly1 - b2 * ly2;
                    let ry = a0 * rx + a1 * rx1 + a2 * rx2 - b1 * ry1 - b2 * ry2;
                    lx2 = lx1; lx1 = lx; ly2 = ly1; ly1 = ly;
                    rx2 = rx1; rx1 = rx; ry2 = ry1; ry1 = ry;
                    out_pair[0] = ly as f32;
                    out_pair[1] = ry as f32;
                }
                self.state[0] = BiquadState { x1: lx1, x2: lx2, y1: flush_tiny(ly1), y2: flush_tiny(ly2) };
                self.state[1] = BiquadState { x1: rx1, x2: rx2, y1: flush_tiny(ry1), y2: flush_tiny(ry2) };
                return;
            }
        }

        for frame_idx in 0..frames {
            let base = frame_idx * channels;
            if gliding && frame_idx % GLIDE_STEP_FRAMES == 0 {
                self.step_glides(GLIDE_STEP_FRAMES as u32);
                if !has_modulation {
                    self.update_coefficients();
                }
            }
            // One cutoff per frame, shared by every channel.
            if has_modulation {
                let mod_val = if let Some(gm) = graph_mod {
                    control_value(gm, base, channels)
                } else {
                    self.mod_buffer.get(base).copied().unwrap_or(0.0) as f64
                };
                let modulated_freq = self.freq + mod_val * self.mod_depth;
                self.update_coefficients_for_freq(modulated_freq);
            }

            for ch in 0..filtered {
                let x = input_sample(input, base + ch);
                let y = self.state[ch].process(x, self.a0, self.a1, self.a2, self.b1, self.b2);
                output[base + ch] = y as f32;
            }
            fill_extra_channels(&mut output[base..base + channels]);
        }
    }

    fn prepare(&mut self, sample_rate: f64, max_frames: usize) {
        if self.mod_buffer.capacity() < 2 * max_frames {
            self.mod_buffer.reserve(2 * max_frames - self.mod_buffer.len());
        }
        if let Some(source) = self.mod_source.as_mut() {
            source.prepare(sample_rate, max_frames);
        }
    }

    fn glide_param(&mut self, name: &str, value: f32) {
        match name {
            "freq" | "frequency" | "cutoff" => {
                if !self.cutoff_glide.is_moving() {
                    self.cutoff_glide.set(self.base_freq.log2());
                }
                self.cutoff_glide.glide_to((value as f64).clamp(20.0, 20000.0).log2(), self.sample_rate);
            }
            "res" | "resonance" | "q" => {
                if !self.res_glide.is_moving() {
                    self.res_glide.set(self.resonance);
                }
                self.res_glide.glide_to((value as f64).clamp(0.0, 1.0), self.sample_rate);
            }
            _ => self.set_param(name, value),
        }
    }

    fn set_param(&mut self, name: &str, value: f32) {
        match name {
            "freq" | "frequency" | "cutoff" => {
                self.cutoff_glide.set(0.0);
                self.base_freq = (value as f64).clamp(20.0, 20000.0);
                self.recompute_freq();
            }
            "res" | "resonance" | "q" => {
                self.res_glide.set(0.0);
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
            // Current amp-envelope level (0..1), pushed by the voice every 16 samples.
            // Only moves the cutoff when this is an envelope-tracking filter.
            "env_mod" => {
                if self.env_depth != 0.0 {
                    self.env_level = (value as f64).clamp(0.0, 1.0);
                    self.recompute_freq();
                }
            }
            "lfo_cutoff" => {
                self.lfo_octaves = value as f64;
                self.recompute_freq();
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
        self.state = [BiquadState::default(); FILTER_CHANNELS];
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

    fn follows_envelope(&self) -> bool {
        self.env_depth != 0.0
    }

    fn set_mod_source(&mut self, source: Box<dyn Processor>) {
        self.mod_source = Some(source);
    }
}

/// Highpass filter (2-pole).
pub struct Hpf {
    /// How many octaves a sound's LFO moves the cutoff, pushed by the synth
    /// voice through `set_param("lfo_cutoff")`.
    lfo_octaves: f64,
    freq: f64,
    base_freq: f64,
    keytrack: f64,
    root_note: f64,
    note: f64,
    resonance: f64,
    /// Filter memory, one per channel.
    state: [BiquadState; FILTER_CHANNELS],
    // Coefficients
    a0: f64,
    a1: f64,
    a2: f64,
    b1: f64,
    b2: f64,
    needs_update: bool,
    sample_rate: f64,
    /// The cutoff as a base-2 logarithm and the resonance, while a hand
    /// moves them.
    cutoff_glide: Glide,
    res_glide: Glide,
}

impl Hpf {
    pub fn new(freq: f64, resonance: f64) -> Self {
        Self {
            freq,
            base_freq: freq,
            lfo_octaves: 0.0,
            keytrack: 0.0,
            root_note: 60.0,
            note: 60.0,
            resonance: resonance.clamp(0.0, 1.0),
            state: [BiquadState::default(); FILTER_CHANNELS],
            a0: 0.0,
            a1: 0.0,
            a2: 0.0,
            b1: 0.0,
            b2: 0.0,
            needs_update: true,
            sample_rate: 44100.0,
            cutoff_glide: Glide::new(0.0),
            res_glide: Glide::new(0.0),
        }
    }

    pub fn with_key_tracking(mut self, amount: f64, root_note: f64) -> Self {
        self.keytrack = amount.clamp(-2.0, 2.0);
        self.root_note = root_note;
        self.recompute_freq();
        self
    }

    fn recompute_freq(&mut self) {
        self.freq = with_lfo(key_tracked_freq(self.base_freq, self.note, self.keytrack, self.root_note), self.lfo_octaves);
        self.needs_update = true;
    }

    /// Move the gliding cutoff and resonance on by `frames` frames.
    fn step_glides(&mut self, frames: u32) {
        if self.cutoff_glide.is_moving() {
            self.base_freq = self.cutoff_glide.advance(frames).exp2();
            self.recompute_freq();
        }
        if self.res_glide.is_moving() {
            self.resonance = self.res_glide.advance(frames);
            self.needs_update = true;
        }
    }

    fn update_coefficients(&mut self) {
        let omega = 2.0 * PI * cutoff_for_rate(self.freq, self.sample_rate) / self.sample_rate;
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
    downcastable!();

    fn copy_state_from(&mut self, other: &dyn Processor) -> bool {
        let Some(other) = state_source::<Self>(other) else { return false };
        self.state = other.state;
        true
    }

    fn process(&mut self, ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
        if self.sample_rate != ctx.sample_rate {
            self.sample_rate = ctx.sample_rate;
            self.needs_update = true;
        }

        if self.needs_update {
            self.update_coefficients();
        }

        let input = inputs.first().copied().unwrap_or(&[]);
        let channels = ctx.channels.max(1);
        let filtered = channels.min(FILTER_CHANNELS);
        let frames = output.len() / channels;
        let gliding = self.cutoff_glide.is_moving() || self.res_glide.is_moving();

        if !gliding && input.len() >= output.len() && channels <= FILTER_CHANNELS {
            let (a0, a1, a2, b1, b2) = (self.a0, self.a1, self.a2, self.b1, self.b2);
            if channels == 1 {
                let st = &mut self.state[0];
                if st.x1 == 0.0 && st.x2 == 0.0 && st.y1 == 0.0 && st.y2 == 0.0
                    && input[..frames].iter().all(|&x| x == 0.0)
                {
                    output[..frames].fill(0.0);
                    return;
                }
                let (mut x1, mut x2, mut y1, mut y2) = (st.x1, st.x2, st.y1, st.y2);
                for (out, &inp) in output[..frames].iter_mut().zip(&input[..frames]) {
                    let x = inp as f64;
                    let y = a0 * x + a1 * x1 + a2 * x2 - b1 * y1 - b2 * y2;
                    x2 = x1;
                    x1 = x;
                    y2 = y1;
                    y1 = y;
                    *out = y as f32;
                }
                (st.x1, st.x2, st.y1, st.y2) = (x1, x2, flush_tiny(y1), flush_tiny(y2));
                return;
            }
            if channels == 2 {
                let s0 = self.state[0];
                let s1 = self.state[1];
                let len = frames * 2;
                if s0.x1 == 0.0 && s0.x2 == 0.0 && s0.y1 == 0.0 && s0.y2 == 0.0
                    && s1.x1 == 0.0 && s1.x2 == 0.0 && s1.y1 == 0.0 && s1.y2 == 0.0
                    && input[..len].iter().all(|&x| x == 0.0)
                {
                    output[..len].fill(0.0);
                    return;
                }
                let (mut lx1, mut lx2, mut ly1, mut ly2) = (s0.x1, s0.x2, s0.y1, s0.y2);
                let (mut rx1, mut rx2, mut ry1, mut ry2) = (s1.x1, s1.x2, s1.y1, s1.y2);
                for (out_pair, in_pair) in output[..len].chunks_exact_mut(2).zip(input[..len].chunks_exact(2)) {
                    let lx = in_pair[0] as f64;
                    let rx = in_pair[1] as f64;
                    let ly = a0 * lx + a1 * lx1 + a2 * lx2 - b1 * ly1 - b2 * ly2;
                    let ry = a0 * rx + a1 * rx1 + a2 * rx2 - b1 * ry1 - b2 * ry2;
                    lx2 = lx1; lx1 = lx; ly2 = ly1; ly1 = ly;
                    rx2 = rx1; rx1 = rx; ry2 = ry1; ry1 = ry;
                    out_pair[0] = ly as f32;
                    out_pair[1] = ry as f32;
                }
                self.state[0] = BiquadState { x1: lx1, x2: lx2, y1: flush_tiny(ly1), y2: flush_tiny(ly2) };
                self.state[1] = BiquadState { x1: rx1, x2: rx2, y1: flush_tiny(ry1), y2: flush_tiny(ry2) };
                return;
            }
        }

        for frame_idx in 0..frames {
            let base = frame_idx * channels;
            if gliding && frame_idx % GLIDE_STEP_FRAMES == 0 {
                self.step_glides(GLIDE_STEP_FRAMES as u32);
                self.update_coefficients();
            }
            for ch in 0..filtered {
                let x = input_sample(input, base + ch);
                let y = self.state[ch].process(x, self.a0, self.a1, self.a2, self.b1, self.b2);
                output[base + ch] = y as f32;
            }
            fill_extra_channels(&mut output[base..base + channels]);
        }
    }

    fn glide_param(&mut self, name: &str, value: f32) {
        match name {
            "freq" | "frequency" | "cutoff" => {
                if !self.cutoff_glide.is_moving() {
                    self.cutoff_glide.set(self.base_freq.log2());
                }
                self.cutoff_glide.glide_to((value as f64).clamp(20.0, 20000.0).log2(), self.sample_rate);
            }
            "res" | "resonance" | "q" => {
                if !self.res_glide.is_moving() {
                    self.res_glide.set(self.resonance);
                }
                self.res_glide.glide_to((value as f64).clamp(0.0, 1.0), self.sample_rate);
            }
            _ => self.set_param(name, value),
        }
    }

    fn set_param(&mut self, name: &str, value: f32) {
        match name {
            "freq" | "frequency" | "cutoff" => {
                self.cutoff_glide.set(0.0);
                self.base_freq = (value as f64).clamp(20.0, 20000.0);
                self.recompute_freq();
            }
            "res" | "resonance" | "q" => {
                self.res_glide.set(0.0);
                self.resonance = (value as f64).clamp(0.0, 1.0);
                self.needs_update = true;
            }
            "lfo_cutoff" => {
                self.lfo_octaves = value as f64;
                self.recompute_freq();
            }
            "note" | "midi_note" => {
                self.note = value as f64;
                if self.keytrack != 0.0 { self.recompute_freq(); }
            }
            _ => {}
        }
    }

    fn reset(&mut self) {
        self.state = [BiquadState::default(); FILTER_CHANNELS];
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
    /// How many octaves a sound's LFO moves the cutoff, pushed by the synth
    /// voice through `set_param("lfo_cutoff")`.
    lfo_octaves: f64,
    freq: f64,
    base_freq: f64,
    keytrack: f64,
    root_note: f64,
    note: f64,
    q: f64,
    /// Filter memory, one per channel.
    state: [BiquadState; FILTER_CHANNELS],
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
            lfo_octaves: 0.0,
            keytrack: 0.0,
            root_note: 60.0,
            note: 60.0,
            q: q.max(0.1),
            state: [BiquadState::default(); FILTER_CHANNELS],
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
        self.freq = with_lfo(key_tracked_freq(self.base_freq, self.note, self.keytrack, self.root_note), self.lfo_octaves);
        self.needs_update = true;
    }

    fn update_coefficients(&mut self) {
        let omega = 2.0 * PI * cutoff_for_rate(self.freq, self.sample_rate) / self.sample_rate;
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
    downcastable!();

    fn copy_state_from(&mut self, other: &dyn Processor) -> bool {
        let Some(other) = state_source::<Self>(other) else { return false };
        self.state = other.state;
        true
    }

    fn process(&mut self, ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
        if self.sample_rate != ctx.sample_rate {
            self.sample_rate = ctx.sample_rate;
            self.needs_update = true;
        }

        if self.needs_update {
            self.update_coefficients();
        }

        let input = inputs.first().copied().unwrap_or(&[]);
        let channels = ctx.channels.max(1);
        let filtered = channels.min(FILTER_CHANNELS);
        let frames = output.len() / channels;

        for frame_idx in 0..frames {
            let base = frame_idx * channels;
            for ch in 0..filtered {
                let x = input_sample(input, base + ch);
                let y = self.state[ch].process(x, self.a0, self.a1, self.a2, self.b1, self.b2);
                output[base + ch] = y as f32;
            }
            fill_extra_channels(&mut output[base..base + channels]);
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
            "lfo_cutoff" => {
                self.lfo_octaves = value as f64;
                self.recompute_freq();
            }
            "note" | "midi_note" => {
                self.note = value as f64;
                if self.keytrack != 0.0 { self.recompute_freq(); }
            }
            _ => {}
        }
    }

    fn reset(&mut self) {
        self.state = [BiquadState::default(); FILTER_CHANNELS];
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
    /// Delay line, one per channel. Every line has the same length.
    buffers: [Vec<f32>; FILTER_CHANNELS],
    /// Write position, shared by every delay line.
    write_pos: usize,
    delay_samples: usize,
    delay_time: f64, // seconds
    feedback: f64,   // -0.99..0.99
    damping: f64,    // 0..1 (high values are darker)
    mix: f64,
    /// Damping filter memory, one per channel.
    feedback_state: [f32; FILTER_CHANNELS],
    sample_rate: f64,
}

impl CombFilter {
    const MAX_DELAY_SECONDS: f64 = 0.1;

    pub fn new(delay_time: f64, feedback: f64, damping: f64, mix: f64) -> Self {
        let sample_rate = 44100.0;
        let max_samples = Self::max_delay_samples(sample_rate).max(2);
        let delay_samples = Self::clamp_delay_samples(delay_time, sample_rate, max_samples);
        Self {
            buffers: std::array::from_fn(|_| vec![0.0; max_samples]),
            write_pos: 0,
            delay_samples,
            delay_time: delay_time.clamp(0.001, Self::MAX_DELAY_SECONDS),
            feedback: feedback.clamp(-0.99, 0.99),
            damping: damping.clamp(0.0, 1.0),
            mix: mix.clamp(0.0, 1.0),
            feedback_state: [0.0; FILTER_CHANNELS],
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
        if self.buffers[0].len() != new_len {
            self.buffers = std::array::from_fn(|_| vec![0.0; new_len]);
            self.write_pos = 0;
        } else if self.write_pos >= new_len {
            self.write_pos = 0;
        }
    }

    fn recalculate_delay(&mut self) {
        self.delay_samples = Self::clamp_delay_samples(
            self.delay_time,
            self.sample_rate,
            self.buffers[0].len(),
        );
    }
}

impl Processor for CombFilter {
    downcastable!();

    fn copy_state_from(&mut self, other: &dyn Processor) -> bool {
        let Some(other) = state_source::<Self>(other) else { return false };
        if !buffers_fit(&self.buffers, &other.buffers) {
            return false;
        }
        copy_buffers(&mut self.buffers, &other.buffers);
        self.write_pos = other.write_pos;
        self.feedback_state = other.feedback_state;
        true
    }

    fn process(&mut self, ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
        if self.sample_rate != ctx.sample_rate {
            self.sample_rate = ctx.sample_rate;
            self.rebuild_buffer_for_sample_rate(self.sample_rate);
            self.recalculate_delay();
        }

        let input = inputs.first().copied().unwrap_or(&[]);
        let channels = ctx.channels.max(1);
        let filtered_channels = channels.min(FILTER_CHANNELS);
        let frames = output.len() / channels;
        let len = self.buffers[0].len();

        for frame_idx in 0..frames {
            let base = frame_idx * channels;
            let read_pos = if self.write_pos >= self.delay_samples {
                self.write_pos - self.delay_samples
            } else {
                len - self.delay_samples + self.write_pos
            };

            for ch in 0..filtered_channels {
                let dry = input.get(base + ch).copied().unwrap_or(0.0);
                let buffer = &mut self.buffers[ch];
                let delayed = buffer[read_pos];
                let filtered = flush_tiny_f32(
                    delayed * (1.0 - self.damping as f32) + self.feedback_state[ch] * self.damping as f32,
                );
                self.feedback_state[ch] = filtered;
                buffer[self.write_pos] = flush_tiny_f32(dry + filtered * self.feedback as f32);

                output[base + ch] = dry * (1.0 - self.mix as f32) + delayed * self.mix as f32;
            }
            fill_extra_channels(&mut output[base..base + channels]);

            self.write_pos = (self.write_pos + 1) % len;
        }
    }

    fn prepare(&mut self, sample_rate: f64, _max_frames: usize) {
        if self.sample_rate != sample_rate {
            self.sample_rate = sample_rate;
            self.rebuild_buffer_for_sample_rate(sample_rate);
            self.recalculate_delay();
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
        for buffer in &mut self.buffers {
            buffer.fill(0.0);
        }
        self.write_pos = 0;
        self.feedback_state = [0.0; FILTER_CHANNELS];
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
    /// Integrator memory `[ic1eq, ic2eq]`, one pair per channel.
    state: [[f64; 2]; FILTER_CHANNELS],
    sample_rate: f64,
}

impl Svf {
    pub fn new(freq: f64, resonance: f64, mode: FilterMode) -> Self {
        Self {
            freq,
            resonance: resonance.clamp(0.0, 1.0),
            mode,
            state: [[0.0; 2]; FILTER_CHANNELS],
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
    downcastable!();

    fn copy_state_from(&mut self, other: &dyn Processor) -> bool {
        let Some(other) = state_source::<Self>(other) else { return false };
        self.state = other.state;
        true
    }

    fn process(&mut self, ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
        self.sample_rate = ctx.sample_rate;

        let g = (PI * cutoff_for_rate(self.freq, self.sample_rate) / self.sample_rate).tan();
        let k = 2.0 - 2.0 * self.resonance; // Q from 0.5 to infinity

        let a1 = 1.0 / (1.0 + g * (g + k));
        let a2 = g * a1;
        let a3 = g * a2;

        let input = inputs.first().copied().unwrap_or(&[]);
        let channels = ctx.channels.max(1);
        let filtered = channels.min(FILTER_CHANNELS);
        let frames = output.len() / channels;

        for frame_idx in 0..frames {
            let base = frame_idx * channels;
            for ch in 0..filtered {
                let v0 = input_sample(input, base + ch);
                let [ic1eq, ic2eq] = &mut self.state[ch];

                let v3 = v0 - *ic2eq;
                let v1 = a1 * *ic1eq + a2 * v3;
                let v2 = *ic2eq + a2 * *ic1eq + a3 * v3;

                *ic1eq = flush_tiny(2.0 * v1 - *ic1eq);
                *ic2eq = flush_tiny(2.0 * v2 - *ic2eq);

                let out = match self.mode {
                    FilterMode::Lowpass => v2,
                    FilterMode::Highpass => v0 - k * v1 - v2,
                    FilterMode::Bandpass => v1,
                    FilterMode::Notch => v0 - k * v1,
                };
                output[base + ch] = out as f32;
            }
            fill_extra_channels(&mut output[base..base + channels]);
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
        self.state = [[0.0; 2]; FILTER_CHANNELS];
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
    /// How many octaves a sound's LFO moves the cutoff, pushed by the synth
    /// voice through `set_param("lfo_cutoff")`.
    lfo_octaves: f64,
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
    /// 4 filter stages state variables, one set per channel.
    stage: [[f64; 4]; FILTER_CHANNELS],
    /// Delayed samples for feedback compensation, one set per channel.
    delay: [[f64; 4]; FILTER_CHANNELS],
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
            lfo_octaves: 0.0,
            keytrack: 0.0,
            root_note: 60.0,
            note: 60.0,
            resonance: resonance.clamp(0.0, 1.25),
            drive: 0.0,
            mod_depth: 0.0,
            stage: [[0.0; 4]; FILTER_CHANNELS],
            delay: [[0.0; 4]; FILTER_CHANNELS],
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
        self.freq = with_lfo(key_tracked_freq(self.base_freq, self.note, self.keytrack, self.root_note), self.lfo_octaves);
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
    downcastable!();

    fn copy_state_from(&mut self, other: &dyn Processor) -> bool {
        let Some(other) = state_source::<Self>(other) else { return false };
        self.stage = other.stage;
        self.delay = other.delay;
        true
    }

    fn process(&mut self, ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
        if self.sample_rate != ctx.sample_rate {
            self.sample_rate = ctx.sample_rate;
            self.last_freq = 0.0; // Force coefficient recalculation
        }

        let channels = ctx.channels.max(1);

        // Process embedded modulation source (voice pool path). It writes
        // interleaved frames like any other processor.
        if let Some(source) = self.mod_source.as_mut().filter(|_| self.mod_depth != 0.0) {
            self.mod_buffer.resize(ctx.block_size * channels, 0.0);
            source.process(ctx, &[], &mut self.mod_buffer);
        }

        // Handle input routing: graph connections > embedded mod_source > none
        // The audio is the last input. With two, the first is the
        // modulation, which moves the cutoff when there is a depth.
        let input = inputs.last().copied().unwrap_or(&[]);
        let graph_mod = (inputs.len() >= 2 && self.mod_depth != 0.0).then(|| inputs[0]);

        let has_embedded_mod = self.mod_source.is_some() && self.mod_depth != 0.0;
        let has_modulation = graph_mod.is_some() || has_embedded_mod;

        if !has_modulation {
            self.update_coefficients(self.freq);
        }

        // Resonance compensation - scale resonance to get proper feedback amount
        // 4.0 is the theoretical maximum for Moog ladder, but we allow >1.0 for self-oscillation
        let k = self.resonance * 4.0;

        let filtered = channels.min(FILTER_CHANNELS);
        let frames = output.len() / channels;

        for frame_idx in 0..frames {
            let base = frame_idx * channels;
            // Apply cutoff modulation if present. One cutoff per frame, shared
            // by every channel.
            if has_modulation {
                let mod_val = if let Some(gm) = graph_mod {
                    control_value(gm, base, channels)
                } else {
                    self.mod_buffer.get(base).copied().unwrap_or(0.0) as f64
                };
                let modulated_freq = self.freq + mod_val * self.mod_depth;
                self.update_coefficients(modulated_freq);
            }

            let g = self.g;
            let g1 = g / (1.0 + g);

            for ch in 0..filtered {
                let x = input_sample(input, base + ch);
                let driven = if self.drive > 0.0 {
                    Self::fast_tanh(x * (1.0 + self.drive * 4.0))
                } else {
                    x
                };

                let stage = &mut self.stage[ch];
                let delay = &mut self.delay[ch];

                let feedback = delay[3];
                let input_stage = driven - k * feedback;

                let v1 = g1 * (Self::fast_tanh(input_stage) - delay[0]);
                stage[0] = v1 + delay[0];
                delay[0] = flush_tiny(stage[0] + v1);

                let v2 = g1 * (Self::fast_tanh(stage[0]) - delay[1]);
                stage[1] = v2 + delay[1];
                delay[1] = flush_tiny(stage[1] + v2);

                let v3 = g1 * (Self::fast_tanh(stage[1]) - delay[2]);
                stage[2] = v3 + delay[2];
                delay[2] = flush_tiny(stage[2] + v3);

                let v4 = g1 * (Self::fast_tanh(stage[2]) - delay[3]);
                stage[3] = v4 + delay[3];
                delay[3] = flush_tiny(stage[3] + v4);

                output[base + ch] = Self::fast_tanh(stage[3]) as f32;
            }
            fill_extra_channels(&mut output[base..base + channels]);
        }
    }

    fn prepare(&mut self, sample_rate: f64, max_frames: usize) {
        if self.mod_buffer.capacity() < 2 * max_frames {
            self.mod_buffer.reserve(2 * max_frames - self.mod_buffer.len());
        }
        if let Some(source) = self.mod_source.as_mut() {
            source.prepare(sample_rate, max_frames);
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
            "lfo_cutoff" => {
                self.lfo_octaves = value as f64;
                self.recompute_freq();
            }
            "note" | "midi_note" => {
                self.note = value as f64;
                if self.keytrack != 0.0 { self.recompute_freq(); }
            }
            _ => {}
        }
    }

    fn reset(&mut self) {
        self.stage = [[0.0; 4]; FILTER_CHANNELS];
        self.delay = [[0.0; 4]; FILTER_CHANNELS];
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
    /// Biquad state per band (transposed direct form II), one set per channel.
    states: [[[f64; 2]; 3]; FILTER_CHANNELS],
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
            states: [[[0.0; 2]; 3]; FILTER_CHANNELS],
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
            let omega = 2.0 * PI * cutoff_for_rate(freq, self.sample_rate) / self.sample_rate;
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
        state[0] = flush_tiny(coeffs[1] * x - coeffs[3] * y + state[1]);
        state[1] = flush_tiny(coeffs[2] * x - coeffs[4] * y);
        y
    }
}

impl Processor for FormantFilter {
    downcastable!();

    /// The filter memories, and the vowel the coefficients were made for,
    /// with the coefficients themselves, so a moving vowel goes on from
    /// where it was.
    fn copy_state_from(&mut self, other: &dyn Processor) -> bool {
        let Some(other) = state_source::<Self>(other) else { return false };
        self.states = other.states;
        self.bands = other.bands;
        self.gains = other.gains;
        self.last_morph = other.last_morph;
        if let (Some(to), Some(from)) = (self.mod_source.as_mut(), other.mod_source.as_ref()) {
            to.copy_state_from(from.as_ref());
        }
        true
    }

    fn process(&mut self, ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
        if self.sample_rate != ctx.sample_rate {
            self.sample_rate = ctx.sample_rate;
            self.last_morph = -1.0; // Force recalculation
        }

        let channels = ctx.channels.max(1);

        // Process embedded modulation source. It writes interleaved frames
        // like any other processor.
        if let Some(source) = self.mod_source.as_mut().filter(|_| self.mod_depth != 0.0) {
            self.mod_buffer.resize(ctx.block_size * channels, 0.0);
            source.process(ctx, &[], &mut self.mod_buffer);
        }

        // The audio is the last input. With two, the first is the
        // modulation, which moves the cutoff when there is a depth.
        let input = inputs.last().copied().unwrap_or(&[]);
        let graph_mod = (inputs.len() >= 2 && self.mod_depth != 0.0).then(|| inputs[0]);

        let has_embedded_mod = self.mod_source.is_some() && self.mod_depth != 0.0;
        let has_modulation = graph_mod.is_some() || has_embedded_mod;

        if !has_modulation {
            self.update_coefficients(self.morph);
        }

        let filtered = channels.min(FILTER_CHANNELS);
        let frames = output.len() / channels;

        for frame_idx in 0..frames {
            let base = frame_idx * channels;
            // One vowel position per frame, shared by every channel.
            if has_modulation {
                let mod_val = if let Some(gm) = graph_mod {
                    control_value(gm, base, channels)
                } else {
                    self.mod_buffer.get(base).copied().unwrap_or(0.0) as f64
                };
                let effective_morph = (self.morph + mod_val * self.mod_depth).clamp(0.0, 1.0);
                self.update_coefficients(effective_morph);
            }

            for ch in 0..filtered {
                let x = input_sample(input, base + ch);
                let mut sum = 0.0;
                for band in 0..3 {
                    let coeffs = &self.bands[band];
                    let y = Self::process_biquad(x, &mut self.states[ch][band], coeffs);
                    sum += y * self.gains[band];
                }
                output[base + ch] = sum as f32;
            }
            fill_extra_channels(&mut output[base..base + channels]);
        }
    }

    fn prepare(&mut self, sample_rate: f64, max_frames: usize) {
        if self.mod_buffer.capacity() < 2 * max_frames {
            self.mod_buffer.reserve(2 * max_frames - self.mod_buffer.len());
        }
        if let Some(source) = self.mod_source.as_mut() {
            source.prepare(sample_rate, max_frames);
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
        self.states = [[[0.0; 2]; 3]; FILTER_CHANNELS];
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

/// Which side of the cutoff a [`SteepFilter`] passes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SteepKind {
    LowPass,
    HighPass,
}

/// Most second-order sections a [`SteepFilter`] chains: eight poles, 48 dB
/// per octave.
const STEEP_SECTIONS: usize = 4;

/// A Butterworth low-pass or high-pass of 24 or 48 dB per octave: two or four
/// second-order sections in a row, each with the Q of one pole pair, so the
/// passband is as flat as it can be and the response falls by the slope
/// beyond the cutoff. `lpf` and `hpf` build one when they get a slope above
/// 12.
///
/// `res` 0 is the plain Butterworth response. A higher `res` raises the Q of
/// the section with the highest Q by the factor `lpf` and `hpf` use at
/// 12 dB per octave, which adds a peak at the cutoff.
pub struct SteepFilter {
    /// How many octaves a sound's LFO moves the cutoff, pushed by the synth
    /// voice through `set_param("lfo_cutoff")`.
    lfo_octaves: f64,
    kind: SteepKind,
    /// 2 or 4.
    sections: usize,
    base_freq: f64,
    freq: f64,
    resonance: f64,
    keytrack: f64,
    root_note: f64,
    note: f64,
    vel_depth: f64,
    velocity: f64,
    coeffs: [crate::stdlib::biquad::Coeffs; STEEP_SECTIONS],
    state: [[crate::stdlib::biquad::Section; STEEP_SECTIONS]; FILTER_CHANNELS],
    sample_rate: f64,
    needs_update: bool,
}

impl SteepFilter {
    /// A filter of `slope` dB per octave: 24 or 48. Any other slope gives 24.
    pub fn new(kind: SteepKind, freq: f64, resonance: f64, slope: u32) -> Self {
        Self {
            kind,
            sections: if slope >= 48 { 4 } else { 2 },
            base_freq: freq,
            lfo_octaves: 0.0,
            freq,
            resonance: resonance.clamp(0.0, 1.0),
            keytrack: 0.0,
            root_note: 60.0,
            note: 60.0,
            vel_depth: 0.0,
            velocity: 0.0,
            coeffs: [crate::stdlib::biquad::Coeffs::IDENTITY; STEEP_SECTIONS],
            state: Default::default(),
            sample_rate: 44100.0,
            needs_update: true,
        }
    }

    /// The slope in dB per octave.
    pub fn slope(&self) -> u32 {
        12 * self.sections as u32
    }

    pub fn with_key_tracking(mut self, amount: f64, root_note: f64) -> Self {
        self.keytrack = amount.clamp(-2.0, 2.0);
        self.root_note = root_note;
        self.recompute_freq();
        self
    }

    /// A note-on at velocity `v` sets the cutoff to `base + v · depth`.
    pub fn with_vel_depth(mut self, depth: f64) -> Self {
        self.vel_depth = depth;
        self
    }

    fn recompute_freq(&mut self) {
        let base = self.base_freq + self.velocity * self.vel_depth;
        self.freq = with_lfo(key_tracked_freq(base, self.note, self.keytrack, self.root_note), self.lfo_octaves);
        self.needs_update = true;
    }

    /// The Q of pole pair `k` of a Butterworth filter of `order` poles.
    fn butterworth_q(order: usize, k: usize) -> f64 {
        let angle = PI * (2 * k + 1) as f64 / (2 * order) as f64;
        1.0 / (2.0 * angle.cos())
    }

    fn update_coefficients(&mut self) {
        use crate::stdlib::biquad::Coeffs;
        let order = 2 * self.sections;
        let boost = resonance_to_q(self.resonance) / resonance_to_q(0.0);
        for k in 0..self.sections {
            let mut q = Self::butterworth_q(order, k);
            // The last pole pair has the highest Q.
            if k + 1 == self.sections {
                q *= boost;
            }
            self.coeffs[k] = match self.kind {
                SteepKind::LowPass => Coeffs::low_pass(self.freq, q, self.sample_rate),
                SteepKind::HighPass => Coeffs::high_pass(self.freq, q, self.sample_rate),
            };
        }
        self.needs_update = false;
    }
}

impl Processor for SteepFilter {
    downcastable!();

    fn copy_state_from(&mut self, other: &dyn Processor) -> bool {
        let Some(other) = state_source::<Self>(other) else { return false };
        self.state = other.state;
        true
    }

    fn process(&mut self, ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
        if self.sample_rate != ctx.sample_rate {
            self.sample_rate = ctx.sample_rate;
            self.needs_update = true;
        }
        if self.needs_update {
            self.update_coefficients();
        }
        let input = inputs.last().copied().unwrap_or(&[]);
        let channels = ctx.channels.max(1);
        let filtered = channels.min(FILTER_CHANNELS);
        let frames = output.len() / channels;
        let sections = self.sections;
        for frame_idx in 0..frames {
            let base = frame_idx * channels;
            for ch in 0..filtered {
                let mut x = input_sample(input, base + ch);
                for (section, coeffs) in self.state[ch].iter_mut().zip(&self.coeffs).take(sections) {
                    x = section.run(x, coeffs);
                }
                output[base + ch] = x as f32;
            }
            fill_extra_channels(&mut output[base..base + channels]);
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
            "velocity" => {
                if self.vel_depth != 0.0 {
                    self.velocity = (value as f64).clamp(0.0, 1.0);
                    self.recompute_freq();
                }
            }
            "lfo_cutoff" => {
                self.lfo_octaves = value as f64;
                self.recompute_freq();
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
        self.state = Default::default();
    }

    fn debug_name(&self) -> &'static str {
        match self.kind {
            SteepKind::LowPass => "Lpf",
            SteepKind::HighPass => "Hpf",
        }
    }

    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        let mut filter = SteepFilter::new(self.kind, self.base_freq, self.resonance, self.slope())
            .with_vel_depth(self.vel_depth)
            .with_key_tracking(self.keytrack, self.root_note);
        filter.base_freq = self.base_freq;
        filter.recompute_freq();
        Some(Box::new(filter))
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

    // ---- Per-channel filter state ----

    const STEREO_BLOCK: usize = 256;
    const STEREO_BLOCKS: usize = 4;

    fn make_ctx_with_channels(channels: usize) -> ProcessContext<'static> {
        let mut ctx = make_ctx(44100.0, STEREO_BLOCK);
        ctx.channels = channels;
        ctx
    }

    /// Deterministic white noise in -1..1 from a 32-bit LCG.
    fn noise(seed: u32, len: usize) -> Vec<f32> {
        let mut state = seed;
        (0..len)
            .map(|_| {
                state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (state >> 8) as f32 / (1u32 << 23) as f32 - 1.0
            })
            .collect()
    }

    fn interleave(left: &[f32], right: &[f32]) -> Vec<f32> {
        left.iter().zip(right).flat_map(|(l, r)| [*l, *r]).collect()
    }

    fn channel(interleaved: &[f32], ch: usize) -> Vec<f32> {
        interleaved.iter().skip(ch).step_by(2).copied().collect()
    }

    /// Runs `input` through `filter` block by block and returns the output.
    fn run(filter: &mut dyn Processor, channels: usize, input: &[f32]) -> Vec<f32> {
        let ctx = make_ctx_with_channels(channels);
        let block_len = STEREO_BLOCK * channels;
        let mut output = vec![0.0f32; input.len()];
        for (inp, out) in input.chunks(block_len).zip(output.chunks_mut(block_len)) {
            filter.process(&ctx, &[inp], out);
        }
        output
    }

    fn max_diff(a: &[f32], b: &[f32]) -> f32 {
        assert_eq!(a.len(), b.len());
        a.iter().zip(b).map(|(x, y)| (x - y).abs()).fold(0.0, f32::max)
    }

    /// With different signals on left and right, each output channel must
    /// equal what a fresh filter produces from that channel alone in mono.
    fn assert_channels_filter_independently(label: &str, make: impl Fn() -> Box<dyn Processor>) {
        let frames = STEREO_BLOCK * STEREO_BLOCKS;
        let left = noise(1, frames);
        let right = noise(2, frames);

        let mut stereo = make();
        let out = run(stereo.as_mut(), 2, &interleave(&left, &right));

        let mut mono_left = make();
        let mut mono_right = make();
        let expected_left = run(mono_left.as_mut(), 1, &left);
        let expected_right = run(mono_right.as_mut(), 1, &right);

        let diff_left = max_diff(&channel(&out, 0), &expected_left);
        let diff_right = max_diff(&channel(&out, 1), &expected_right);
        assert!(
            diff_left < 1e-6 && diff_right < 1e-6,
            "{label}: each stereo channel must match its own mono run: left diff={diff_left}, right diff={diff_right}",
        );
    }

    /// With the same signal on both channels, each output channel must equal
    /// the mono output exactly.
    fn assert_same_signal_matches_mono(label: &str, make: impl Fn() -> Box<dyn Processor>) {
        let frames = STEREO_BLOCK * STEREO_BLOCKS;
        let signal = noise(3, frames);

        let mut stereo = make();
        let out = run(stereo.as_mut(), 2, &interleave(&signal, &signal));

        let mut mono = make();
        let expected = run(mono.as_mut(), 1, &signal);

        assert_eq!(channel(&out, 0), expected, "{label}: left channel must equal the mono output");
        assert_eq!(channel(&out, 1), expected, "{label}: right channel must equal the mono output");
    }

    /// Builds a fresh filter, so a test can compare a used one with a new one.
    type MakeFilter = fn() -> Box<dyn Processor>;

    fn lpf() -> Box<dyn Processor> { Box::new(Lpf::new(1200.0, 0.6)) }
    fn hpf() -> Box<dyn Processor> { Box::new(Hpf::new(800.0, 0.4)) }
    fn bpf() -> Box<dyn Processor> { Box::new(Bpf::new(1000.0, 2.0)) }
    fn comb() -> Box<dyn Processor> { Box::new(CombFilter::new(0.003, 0.6, 0.3, 0.5)) }
    fn ladder() -> Box<dyn Processor> { Box::new(LadderFilter::new(900.0, 0.7).with_drive(0.3)) }
    fn formant() -> Box<dyn Processor> { Box::new(FormantFilter::new(0.3, 0.0)) }
    fn svf_modes() -> [(&'static str, FilterMode); 4] {
        [
            ("svf lowpass", FilterMode::Lowpass),
            ("svf highpass", FilterMode::Highpass),
            ("svf bandpass", FilterMode::Bandpass),
            ("svf notch", FilterMode::Notch),
        ]
    }

    fn lfo_modulated_lpf() -> Box<dyn Processor> {
        use crate::audio::modulation::{Lfo, LfoShape};
        let mut filter = Lpf::new(600.0, 0.6).with_mod_depth(1500.0);
        filter.set_mod_source(Box::new(Lfo::new(7.0, LfoShape::Sine)));
        Box::new(filter)
    }

    fn lfo_modulated_ladder() -> Box<dyn Processor> {
        use crate::audio::modulation::{Lfo, LfoShape};
        let mut filter = LadderFilter::new(600.0, 0.6).with_mod_depth(1500.0);
        filter.set_mod_source(Box::new(Lfo::new(7.0, LfoShape::Sine)));
        Box::new(filter)
    }

    fn lfo_modulated_formant() -> Box<dyn Processor> {
        use crate::audio::modulation::{Lfo, LfoShape};
        let mut filter = FormantFilter::new(0.5, 0.5);
        filter.set_mod_source(Box::new(Lfo::new(7.0, LfoShape::Sine)));
        Box::new(filter)
    }

    #[test]
    fn lpf_filters_left_and_right_independently() {
        assert_channels_filter_independently("lpf", lpf);
    }

    #[test]
    fn lpf_with_the_same_signal_on_both_channels_matches_mono() {
        assert_same_signal_matches_mono("lpf", lpf);
    }

    #[test]
    fn hpf_filters_left_and_right_independently() {
        assert_channels_filter_independently("hpf", hpf);
    }

    #[test]
    fn hpf_with_the_same_signal_on_both_channels_matches_mono() {
        assert_same_signal_matches_mono("hpf", hpf);
    }

    #[test]
    fn bpf_filters_left_and_right_independently() {
        assert_channels_filter_independently("bpf", bpf);
    }

    #[test]
    fn bpf_with_the_same_signal_on_both_channels_matches_mono() {
        assert_same_signal_matches_mono("bpf", bpf);
    }

    #[test]
    fn comb_filters_left_and_right_independently() {
        assert_channels_filter_independently("comb", comb);
    }

    #[test]
    fn comb_with_the_same_signal_on_both_channels_matches_mono() {
        assert_same_signal_matches_mono("comb", comb);
    }

    #[test]
    fn svf_filters_left_and_right_independently_in_every_mode() {
        for (label, mode) in svf_modes() {
            assert_channels_filter_independently(label, || Box::new(Svf::new(1000.0, 0.5, mode)));
        }
    }

    #[test]
    fn svf_with_the_same_signal_on_both_channels_matches_mono_in_every_mode() {
        for (label, mode) in svf_modes() {
            assert_same_signal_matches_mono(label, || Box::new(Svf::new(1000.0, 0.5, mode)));
        }
    }

    #[test]
    fn ladder_filters_left_and_right_independently() {
        assert_channels_filter_independently("ladder", ladder);
    }

    #[test]
    fn ladder_with_the_same_signal_on_both_channels_matches_mono() {
        assert_same_signal_matches_mono("ladder", ladder);
    }

    #[test]
    fn formant_filters_left_and_right_independently() {
        assert_channels_filter_independently("formant", formant);
    }

    #[test]
    fn formant_with_the_same_signal_on_both_channels_matches_mono() {
        assert_same_signal_matches_mono("formant", formant);
    }

    #[test]
    fn lfo_modulated_filters_sweep_the_same_in_stereo_and_mono() {
        assert_same_signal_matches_mono("lfo lpf", lfo_modulated_lpf);
        assert_same_signal_matches_mono("lfo ladder", lfo_modulated_ladder);
        assert_same_signal_matches_mono("lfo formant", lfo_modulated_formant);
    }

    #[test]
    fn lfo_modulated_filters_filter_left_and_right_independently() {
        assert_channels_filter_independently("lfo lpf", lfo_modulated_lpf);
        assert_channels_filter_independently("lfo ladder", lfo_modulated_ladder);
        assert_channels_filter_independently("lfo formant", lfo_modulated_formant);
    }

    #[test]
    fn channels_after_the_second_carry_the_mean_of_left_and_right() {
        let channels = 3;
        let frames = STEREO_BLOCK;
        let left = noise(4, frames);
        let right = noise(5, frames);
        let input: Vec<f32> = left.iter().zip(&right).flat_map(|(l, r)| [*l, *r, 0.0]).collect();

        let mut filter = Lpf::new(1200.0, 0.6);
        let out = run(&mut filter, channels, &input);
        for frame in out.chunks(channels) {
            assert_eq!(frame[2], (frame[0] + frame[1]) * 0.5);
        }

        let mut mono_left = Lpf::new(1200.0, 0.6);
        let expected_left = run(&mut mono_left, 1, &left);
        let got_left: Vec<f32> = out.iter().step_by(channels).copied().collect();
        assert!(max_diff(&got_left, &expected_left) < 1e-6);
    }

    #[test]
    fn reset_clears_the_state_of_every_channel() {
        let frames = STEREO_BLOCK;
        let input = interleave(&noise(6, frames), &noise(7, frames));
        let filters: [(&str, MakeFilter); 6] = [
            ("lpf", lpf), ("hpf", hpf), ("bpf", bpf),
            ("comb", comb), ("ladder", ladder), ("formant", formant),
        ];
        for (label, make) in filters {
            let mut used = make();
            run(used.as_mut(), 2, &input);
            used.reset();
            let mut fresh = make();
            assert_eq!(
                run(used.as_mut(), 2, &input),
                run(fresh.as_mut(), 2, &input),
                "{label}: a reset filter must behave like a fresh one",
            );
        }
    }
}

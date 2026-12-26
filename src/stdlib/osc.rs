//! Oscillator implementations.
//!
//! Band-limited oscillators for audio synthesis.

use std::f64::consts::PI;

use crate::audio::graph::{Processor, ProcessContext};
use crate::stdlib::blep::{BandLimiter, ZERO_CROSSINGS};

/// Sawtooth oscillator, band-limited with [`BandLimiter`].
pub struct Saw {
    core: SawCore,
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
        Self { core: SawCore::new(0.0), freq, fm_depth: 1.0, fm_source: None, fm_buffer: Vec::new() }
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
        self.core.preroll(self.freq / ctx.sample_rate);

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
            let wet = self.core.next(freq / ctx.sample_rate);

            // Write same wet sample to every channel of this frame.
            for ch in 0..channels {
                output[base + ch] = wet;
            }
        }
    }

    fn prepare(&mut self, sample_rate: f64, max_frames: usize) {
        if self.fm_buffer.capacity() < 2 * max_frames {
            self.fm_buffer.reserve(2 * max_frames - self.fm_buffer.len());
        }
        if let Some(source) = self.fm_source.as_mut() {
            source.prepare(sample_rate, max_frames);
        }
    }

    fn takes_input(&self) -> bool {
        false
    }

    fn set_param(&mut self, name: &str, value: f32) {
        match name {
            "freq" | "frequency" => self.freq = value as f64,
            "fm_depth" | "fm_index" => self.fm_depth = value as f64,
            // The embedded FM modulator follows the played note when it was
            // built from `@pitch`.
            "note" => {
                if let Some(src) = &mut self.fm_source {
                    src.set_param("note", value);
                }
            }
            _ => {}
        }
    }

    fn supports_fm(&self) -> bool {
        true
    }

    fn set_mod_source(&mut self, source: Box<dyn Processor>) {
        self.fm_source = Some(source);
        self.fm_buffer = Vec::new();
    }

    fn reset(&mut self) {
        self.core.reset(0.0);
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
            core: self.core.clone(),
            freq: self.freq,
            fm_depth: self.fm_depth,
            fm_source,
            fm_buffer: Vec::new(),
        }))
    }
}

/// Fast sine of phase in turns (`[0, 1)` -> `sin(2π·p)`), accurate to < 1e-7 (>140 dB SNR).
#[inline(always)]
fn fast_sin_turns(phase: f64) -> f32 {
    // Fold `p` in `[0, 1)` into `t` in `[-0.25, 0.25]` where `sin(2πp) == sin(2πt)`.
    let p = phase - phase.floor();
    let t = if p < 0.25 {
        p
    } else if p < 0.75 {
        0.5 - p
    } else {
        p - 1.0
    };
    let x = t * (2.0 * PI);
    let x2 = x * x;
    (x * (1.0 + x2 * (-1.0 / 6.0 + x2 * (1.0 / 120.0 + x2 * (-1.0 / 5040.0 + x2 * (1.0 / 362_880.0)))))) as f32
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

        // Fast path: no FM input -> exact complex phasor recurrence (no sin() per sample).
        if !use_embedded && inputs.is_empty() {
            let phase_inc = self.freq / ctx.sample_rate;
            let (mut s, mut c) = (self.phase * 2.0 * PI).sin_cos();
            let (ds, dc) = (phase_inc * 2.0 * PI).sin_cos();
            if channels == 1 {
                for out in &mut output[..frames] {
                    *out = s as f32;
                    let nc = c * dc - s * ds;
                    let ns = s * dc + c * ds;
                    c = nc;
                    s = ns;
                }
            } else {
                for frame in output[..frames * channels].chunks_exact_mut(channels) {
                    let wet = s as f32;
                    frame.fill(wet);
                    let nc = c * dc - s * ds;
                    let ns = s * dc + c * ds;
                    c = nc;
                    s = ns;
                }
            }
            self.phase = (self.phase + phase_inc * frames as f64).rem_euclid(1.0);
            return;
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
            let phase_inc = freq / ctx.sample_rate;

            // Fast minimax sine of `phase` in `[0, 1)` (max error < 2e-7, >130 dB SNR).
            let wet = fast_sin_turns(self.phase);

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

    fn prepare(&mut self, sample_rate: f64, max_frames: usize) {
        if self.fm_buffer.capacity() < 2 * max_frames {
            self.fm_buffer.reserve(2 * max_frames - self.fm_buffer.len());
        }
        if let Some(source) = self.fm_source.as_mut() {
            source.prepare(sample_rate, max_frames);
        }
    }

    fn takes_input(&self) -> bool {
        false
    }

    fn set_param(&mut self, name: &str, value: f32) {
        match name {
            "freq" | "frequency" => self.freq = value as f64,
            "fm_depth" | "fm_index" => self.fm_depth = value as f64,
            // The embedded FM modulator follows the played note when it was
            // built from `@pitch`.
            "note" => {
                if let Some(src) = &mut self.fm_source {
                    src.set_param("note", value);
                }
            }
            _ => {}
        }
    }

    fn supports_fm(&self) -> bool {
        true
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
        let fm_input = inputs.first();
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

    fn takes_input(&self) -> bool {
        false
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

/// Square oscillator with pulse width, band-limited with [`BandLimiter`].
pub struct Square {
    core: PulseCore,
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
            core: PulseCore::new(),
            freq,
            pulse_width: 0.5,
            fm_depth: 1.0,
            fm_source: None,
            fm_buffer: Vec::new(),
        }
    }

    pub fn with_pulse_width(freq: f64, pw: f64) -> Self {
        Self {
            core: PulseCore::new(),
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
        self.core.preroll(self.freq / ctx.sample_rate, self.pulse_width);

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
            let wet = self.core.next(freq / ctx.sample_rate, self.pulse_width);

            for ch in 0..channels {
                output[base + ch] = wet;
            }
        }
    }

    fn prepare(&mut self, sample_rate: f64, max_frames: usize) {
        if self.fm_buffer.capacity() < 2 * max_frames {
            self.fm_buffer.reserve(2 * max_frames - self.fm_buffer.len());
        }
        if let Some(source) = self.fm_source.as_mut() {
            source.prepare(sample_rate, max_frames);
        }
    }

    fn takes_input(&self) -> bool {
        false
    }

    fn set_param(&mut self, name: &str, value: f32) {
        match name {
            "freq" | "frequency" => self.freq = value as f64,
            "pw" | "pulse_width" => self.pulse_width = (value as f64).clamp(0.01, 0.99),
            "fm_depth" | "fm_index" => self.fm_depth = value as f64,
            // The embedded FM modulator follows the played note when it was
            // built from `@pitch`.
            "note" => {
                if let Some(src) = &mut self.fm_source {
                    src.set_param("note", value);
                }
            }
            _ => {}
        }
    }

    fn supports_fm(&self) -> bool {
        true
    }

    fn set_mod_source(&mut self, source: Box<dyn Processor>) {
        self.fm_source = Some(source);
        self.fm_buffer = Vec::new();
    }

    fn reset(&mut self) {
        self.core.reset();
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
            core: self.core.clone(),
            freq: self.freq,
            pulse_width: self.pulse_width,
            fm_depth: self.fm_depth,
            fm_source,
            fm_buffer: Vec::new(),
        }))
    }
}

/// Triangle oscillator, band-limited with [`BandLimiter`].
pub struct Triangle {
    core: TriangleCore,
    freq: f64,
    fm_depth: f64,
    /// Embedded FM modulator set by `fm(carrier, modulator, depth)`.
    fm_source: Option<Box<dyn Processor>>,
    fm_buffer: Vec<f32>,
}

impl Triangle {
    pub fn new(freq: f64) -> Self {
        Self { core: TriangleCore::new(), freq, fm_depth: 1.0, fm_source: None, fm_buffer: Vec::new() }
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
        self.core.preroll(self.freq / ctx.sample_rate);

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
            let wet = self.core.next(freq / ctx.sample_rate);

            for ch in 0..channels {
                output[base + ch] = wet;
            }
        }
    }

    fn prepare(&mut self, sample_rate: f64, max_frames: usize) {
        if self.fm_buffer.capacity() < 2 * max_frames {
            self.fm_buffer.reserve(2 * max_frames - self.fm_buffer.len());
        }
        if let Some(source) = self.fm_source.as_mut() {
            source.prepare(sample_rate, max_frames);
        }
    }

    fn takes_input(&self) -> bool {
        false
    }

    fn set_param(&mut self, name: &str, value: f32) {
        match name {
            "freq" | "frequency" => self.freq = value as f64,
            "fm_depth" | "fm_index" => self.fm_depth = value as f64,
            // The embedded FM modulator follows the played note when it was
            // built from `@pitch`.
            "note" => {
                if let Some(src) = &mut self.fm_source {
                    src.set_param("note", value);
                }
            }
            _ => {}
        }
    }

    fn supports_fm(&self) -> bool {
        true
    }

    fn set_mod_source(&mut self, source: Box<dyn Processor>) {
        self.fm_source = Some(source);
        self.fm_buffer = Vec::new();
    }

    fn reset(&mut self) {
        self.core.reset();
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
            core: self.core.clone(),
            freq: self.freq,
            fm_depth: self.fm_depth,
            fm_source,
            fm_buffer: Vec::new(),
        }))
    }
}

/// Karplus-Strong plucked-string oscillator (Jaffe and Smith, "Extensions of
/// the Karplus-Strong Plucked-String Algorithm", Computer Music Journal 1983).
///
/// The loop is a delay line, a two-point average, a one-pole low-pass
/// (`damping`), a first-order allpass and a gain (`decay`). The allpass adds
/// the fraction of a sample the whole-sample delay line cannot, after the
/// delays of the average and the low-pass at the played pitch are taken out,
/// so the string is in tune at every pitch.
pub struct Pluck {
    freq: f64,
    decay: f64,
    damping: f64,
    excite: f64,
    sample_rate: f64,
    /// Ring buffer, long enough for the lowest pitch at 192 kHz. It is
    /// allocated once, in `new`.
    delay_line: Vec<f32>,
    write_idx: usize,
    /// Whole samples of delay in the ring buffer.
    delay: usize,
    /// Coefficient of the tuning allpass.
    allpass_coef: f32,
    prev_in: f32,
    lp_state: f32,
    ap_x1: f32,
    ap_y1: f32,
    noise_state: u64,
}

/// Lowest pitch the string plays.
const PLUCK_MIN_HZ: f64 = 20.0;
/// Highest pitch the string plays.
const PLUCK_MAX_HZ: f64 = 5000.0;
/// Ring buffer length: a power of two above 192 kHz / 20 Hz.
const PLUCK_RING: usize = 16384;

impl Pluck {
    pub fn new(freq: f64, decay: f64, damping: f64, excite: f64) -> Self {
        let mut pluck = Self {
            freq: freq.clamp(PLUCK_MIN_HZ, PLUCK_MAX_HZ),
            decay: decay.clamp(0.90, 0.9999),
            damping: damping.clamp(0.0, 1.0),
            excite: excite.clamp(0.0, 1.0),
            sample_rate: 44100.0,
            delay_line: vec![0.0; PLUCK_RING],
            write_idx: 0,
            delay: 2,
            allpass_coef: 0.0,
            prev_in: 0.0,
            lp_state: 0.0,
            ap_x1: 0.0,
            ap_y1: 0.0,
            noise_state: 0x9e37_79b9_7f4a_7c15,
        };
        pluck.tune();
        pluck.excite_delay_line();
        pluck
    }

    /// Set the whole-sample delay and the allpass so the string sounds at
    /// `freq`.
    ///
    /// The loop's phase delay is first made one period long at the pitch.
    /// The low-pass also loses more at higher frequencies, which pulls the
    /// resonance slightly flat, so the pitch the loop is tuned for is then
    /// corrected until the loop's pole sits at `freq`.
    fn tune(&mut self) {
        let target = 2.0 * PI * self.freq / self.sample_rate;
        let mut aim = target;
        for _ in 0..6 {
            self.tune_phase_delay(aim);
            match self.pole_angle(target) {
                Some(angle) => aim = (aim + target - angle).clamp(1e-4, PI * 0.95),
                None => break,
            }
        }
    }

    /// Make the loop's phase delay one period long at `w` radians per sample.
    fn tune_phase_delay(&mut self, w: f64) {
        let period = 2.0 * PI / w;
        // Phase delay of the one-pole low-pass y = (1 - d) x + d y[n-1] at w.
        let d = self.damping_coef() as f64;
        let lowpass_delay = (d * w.sin()).atan2(1.0 - d * w.cos()) / w;
        // The two-point average delays every frequency by half a sample.
        let rest = period - 0.5 - lowpass_delay;
        // Keep the allpass delay between 0.5 and 1.5 samples, where its
        // coefficient stays well inside (-1, 1).
        let whole = ((rest - 0.5).floor().max(1.0) as usize).min(PLUCK_RING - 2);
        let fraction = (rest - whole as f64).clamp(0.1, 1.9);
        // First-order allpass (a + z^-1) / (1 + a z^-1) with phase delay
        // `fraction` at w: a = sin(t) / sin(w - t), t = (1 - fraction) w / 2.
        let t = (1.0 - fraction) * w / 2.0;
        let coef = t.sin() / (w - t).sin();
        self.delay = whole;
        self.allpass_coef = coef.clamp(-0.999, 0.999) as f32;
    }

    fn damping_coef(&self) -> f32 {
        (self.damping as f32).clamp(0.0, 0.95)
    }

    /// Angle, in radians per sample, of the loop's pole nearest `w`: the
    /// frequency the string rings at. Newton's method on `L(z) = 1`, where
    /// `L` is the loop's transfer function.
    fn pole_angle(&self, w: f64) -> Option<f64> {
        use rustfft::num_complex::Complex;
        let d = self.damping_coef() as f64;
        let a = self.allpass_coef as f64;
        let g = self.decay;
        let n = self.delay as i32;
        let one = Complex::new(1.0, 0.0);
        let loop_gain = |z: Complex<f64>| {
            let zi = one / z;
            g * zi.powi(n) * (one + zi) * 0.5 * (1.0 - d) / (one - zi * d) * (zi + a) / (one + zi * a)
        };
        // Start on the pole's likely radius: the loop's gain at w, spread over
        // the period.
        let unit_gain = loop_gain(Complex::from_polar(1.0, w)).norm();
        let mut z = Complex::from_polar(unit_gain.powf(1.0 / (n as f64 + 1.5)), w);
        for _ in 0..12 {
            let f = loop_gain(z) - one;
            let h = Complex::new(1e-7, 0.0) * z.norm();
            let slope = (loop_gain(z + h) - loop_gain(z - h)) / (h * 2.0);
            if slope.norm() < 1e-12 {
                return None;
            }
            z -= f / slope;
        }
        let angle = z.arg();
        (angle.is_finite() && (angle - w).abs() < 0.2 * w).then_some(angle)
    }

    fn next_noise(&mut self) -> f32 {
        self.noise_state ^= self.noise_state << 13;
        self.noise_state ^= self.noise_state >> 7;
        self.noise_state ^= self.noise_state << 17;
        (self.noise_state as f32 / u64::MAX as f32) * 2.0 - 1.0
    }

    /// Fill one period of the loop with filtered noise, so each reset sounds
    /// like a fresh pluck.
    fn excite_delay_line(&mut self) {
        self.delay_line.fill(0.0);
        let smooth = (self.damping as f32).clamp(0.0, 0.95);
        let mut prev = 0.0f32;
        // The next `delay` reads come from the `delay` slots before the
        // write position.
        for k in 0..self.delay {
            let noise = self.next_noise() * self.excite as f32;
            prev = prev * smooth + noise * (1.0 - smooth);
            let slot = (self.write_idx + PLUCK_RING - self.delay + k) % PLUCK_RING;
            self.delay_line[slot] = prev;
        }
        self.prev_in = 0.0;
        self.lp_state = 0.0;
        self.ap_x1 = 0.0;
        self.ap_y1 = 0.0;
    }
}

impl Processor for Pluck {
    fn process(&mut self, ctx: &ProcessContext, _inputs: &[&[f32]], output: &mut [f32]) {
        if self.sample_rate != ctx.sample_rate {
            self.sample_rate = ctx.sample_rate;
            self.tune();
            self.excite_delay_line();
        }

        let damp = self.damping_coef();
        let decay = self.decay as f32;
        let a = self.allpass_coef;
        let channels = ctx.channels.max(1);
        let frames = output.len() / channels;

        for frame_idx in 0..frames {
            let read_idx = (self.write_idx + PLUCK_RING - self.delay) % PLUCK_RING;
            let current = self.delay_line[read_idx];

            let avg = 0.5 * (current + self.prev_in);
            self.prev_in = current;
            let filtered = avg * (1.0 - damp) + self.lp_state * damp;
            self.lp_state = filtered;
            let tuned = a * filtered + self.ap_x1 - a * self.ap_y1;
            self.ap_x1 = filtered;
            self.ap_y1 = tuned;

            self.delay_line[self.write_idx] = tuned * decay;
            self.write_idx = (self.write_idx + 1) % PLUCK_RING;

            let base = frame_idx * channels;
            for ch in 0..channels {
                output[base + ch] = current;
            }
        }
    }

    fn takes_input(&self) -> bool {
        false
    }

    fn set_param(&mut self, name: &str, value: f32) {
        match name {
            "freq" | "frequency" => {
                self.freq = (value as f64).clamp(PLUCK_MIN_HZ, PLUCK_MAX_HZ);
                self.tune();
            }
            "decay" | "feedback" => {
                self.decay = (value as f64).clamp(0.90, 0.9999);
                self.tune();
            }
            "damping" | "damp" | "tone" => {
                self.damping = (value as f64).clamp(0.0, 1.0);
                self.tune();
            }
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

    fn takes_input(&self) -> bool {
        false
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
            self.b2 = 0.96900 * self.b2 + white * 0.153852;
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

    fn takes_input(&self) -> bool {
        false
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

/// Wavetable oscillator over one single-cycle table. The table is
/// band-limited per pitch through a [`MipFrame`].
pub struct Wavetable {
    frame: std::sync::Arc<MipFrame>,
    phase: f64,
    freq: f64,
}

impl Wavetable {
    /// A wavetable over `table`, one cycle of any length.
    pub fn new(table: Vec<f32>, freq: f64) -> Self {
        let cycle = if table.is_empty() {
            vec![0.0; MORPH_TABLE_SIZE]
        } else {
            resample_cycle(&table, MORPH_TABLE_SIZE)
        };
        Self {
            frame: std::sync::Arc::new(MipFrame::from_cycle(&cycle)),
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
        let phase_inc = self.freq / ctx.sample_rate;
        let table = self.frame.level(mip_level(phase_inc));
        let channels = ctx.channels.max(1);
        let frames = output.len() / channels;

        for frame_idx in 0..frames {
            let wet = sample_table(table, self.phase);
            self.phase = (self.phase + phase_inc).rem_euclid(1.0);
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
        Some(Box::new(Wavetable { frame: self.frame.clone(), phase: self.phase, freq: self.freq }))
    }
}

/// Samples per single-cycle table. Large enough that linear interpolation
/// between table points stays 80 dB below the harmonics it reads.
pub const MORPH_TABLE_SIZE: usize = 2048;

/// Harmonic counts of the band-limited copies of a frame, about half an
/// octave apart. A note reads the copy with the most harmonics that all lie
/// below Nyquist, so it never aliases and loses at most the top half octave.
const MIP_HARMONICS: [usize; 16] = [1, 2, 3, 4, 6, 8, 11, 16, 23, 32, 45, 64, 91, 128, 181, 256];

/// The copy of [`MIP_HARMONICS`] to read at a phase step of `phase_inc`
/// cycles per sample: the most harmonics `h` with `h * phase_inc < 0.5`.
fn mip_level(phase_inc: f64) -> usize {
    let inc = phase_inc.abs();
    if inc <= 0.0 {
        return MIP_HARMONICS.len() - 1;
    }
    let allowed = 0.5 / inc;
    MIP_HARMONICS
        .iter()
        .rposition(|&h| (h as f64) < allowed)
        .unwrap_or(0)
}

/// One single-cycle frame as band-limited copies, one per entry of
/// [`MIP_HARMONICS`], each `MORPH_TABLE_SIZE` long.
pub struct MipFrame {
    levels: Vec<Vec<f32>>,
}

impl MipFrame {
    /// Band-limited copies of `cycle`, which is `MORPH_TABLE_SIZE` long.
    fn from_cycle(cycle: &[f32]) -> Self {
        use rustfft::{num_complex::Complex, FftPlanner};
        let n = cycle.len();
        let mut spectrum: Vec<Complex<f64>> = cycle.iter().map(|&x| Complex::new(x as f64, 0.0)).collect();
        FftPlanner::new().plan_fft_forward(n).process(&mut spectrum);
        for c in &mut spectrum {
            *c /= n as f64;
        }
        Self::from_spectrum(&spectrum)
    }

    /// Band-limited copies of the cycle whose normalised spectrum (bin `h` is
    /// harmonic `h`, bin `n - h` its mirror) is `spectrum`.
    fn from_spectrum(spectrum: &[rustfft::num_complex::Complex<f64>]) -> Self {
        use rustfft::{num_complex::Complex, FftPlanner};
        let n = spectrum.len();
        let inverse = FftPlanner::new().plan_fft_inverse(n);
        let mut levels: Vec<Vec<f32>> = MIP_HARMONICS
            .iter()
            .map(|&harmonics| {
                let mut bins: Vec<Complex<f64>> = (0..n)
                    .map(|k| {
                        let h = k.min(n - k);
                        if h <= harmonics { spectrum[k] } else { Complex::new(0.0, 0.0) }
                    })
                    .collect();
                inverse.process(&mut bins);
                bins.iter().map(|c| c.re as f32).collect()
            })
            .collect();
        // Every copy keeps the same gain, so a note's level does not jump
        // when it changes copy. Only a copy that would peak above 1 is
        // scaled down.
        for level in &mut levels {
            let peak = level.iter().fold(0.0f32, |m, &s| m.max(s.abs()));
            if peak > 1.0 {
                for s in level.iter_mut() {
                    *s /= peak;
                }
            }
        }
        Self { levels }
    }

    /// A frame built from harmonic amplitudes: `amp(h)` is the amplitude of
    /// `sin(h * theta)`. The full-band copy peaks at 1.
    fn additive<F: Fn(usize) -> f64>(amp: F) -> Self {
        use rustfft::num_complex::Complex;
        let n = MORPH_TABLE_SIZE;
        let top = *MIP_HARMONICS.last().unwrap();
        let mut spectrum = vec![Complex::new(0.0, 0.0); n];
        for h in 1..=top {
            let a = amp(h);
            spectrum[h] = Complex::new(0.0, -a / 2.0);
            spectrum[n - h] = Complex::new(0.0, a / 2.0);
        }
        let full = Self::from_spectrum(&spectrum);
        let peak = full.levels.last().unwrap().iter().fold(0.0f32, |m, &s| m.max(s.abs()));
        if peak > 1e-9 {
            for c in &mut spectrum {
                *c /= peak as f64;
            }
        }
        Self::from_spectrum(&spectrum)
    }

    #[inline]
    fn level(&self, index: usize) -> &[f32] {
        &self.levels[index.min(self.levels.len() - 1)]
    }
}

/// Wavetable-morph oscillator.
///
/// Holds a *bank* of single-cycle waveforms ("frames") and a `morph` position
/// in `[0, 1]` that scans through them, cross-fading between the two adjacent
/// frames. This continuous timbral sweep — and, crucially, a `morph` position
/// you can *modulate* with an LFO or envelope — is the defining gesture of a
/// wavetable synth (Serum, Massive, the PPG Wave).
///
/// The default bank is built additively from a truncated Fourier series, so
/// every frame is band-limited by construction: **sine → triangle → saw →
/// square** as `morph` runs 0 → 1. Linear cross-fade between adjacent frames is
/// the baseline morph (DAFX, "wavetable synthesis"); spectral/phase morphing is
/// a future refinement.
pub struct WavetableMorph {
    /// One band-limited frame per bank entry, shared between the voices.
    frames: std::sync::Arc<Vec<MipFrame>>,
    phase: f64,
    freq: f64,
    /// Morph position in `[0, 1]` across the frame bank.
    morph: f64,
    /// How far the embedded modulator displaces the morph position (morph units
    /// per unit modulator amplitude).
    morph_depth: f64,
    /// How far the note's amp envelope displaces the morph position at its peak
    /// (morph units). 0 ⇒ no envelope tracking. When set, the synth voice pushes
    /// its current envelope level every 16 samples (`set_param("env_mod")`), so the
    /// timbre evolves with the note — the wavetable analogue of `lpf_env`.
    env_depth: f64,
    /// Latest amp-envelope level (0..1) pushed by the voice.
    env_level: f64,
    /// How far a full-velocity note displaces the morph position (morph units).
    /// 0 ⇒ velocity-independent. Mirrors `lpf_vel`: harder notes land brighter
    /// (or wherever `vel_depth` points) in the frame bank.
    vel_depth: f64,
    /// Per-note velocity (0..1) captured at note-on via `set_param("velocity")`.
    velocity: f64,
    /// Embedded morph modulator (set by `wavetable_mod`), driven internally each
    /// block — mirrors the FM `fm_source` pattern so the oscillator stays the
    /// clean head of its chain and `note_on` still sets its pitch.
    morph_source: Option<Box<dyn Processor>>,
    morph_buffer: Vec<f32>,
}

impl WavetableMorph {
    /// Build a morph oscillator over the default sine→triangle→saw→square bank.
    pub fn new(freq: f64, morph: f64) -> Self {
        Self {
            frames: Self::default_bank(),
            phase: 0.0,
            freq,
            morph: morph.clamp(0.0, 1.0),
            morph_depth: 0.0,
            env_depth: 0.0,
            env_level: 0.0,
            vel_depth: 0.0,
            velocity: 0.0,
            morph_source: None,
            morph_buffer: Vec::new(),
        }
    }

    /// Build over a caller-supplied bank of single-cycle frames. Each frame is
    /// resampled to `MORPH_TABLE_SIZE` and peak-normalised so cross-fades hold a
    /// steady level. Empty banks fall back to the default.
    pub fn from_frames(frames: Vec<Vec<f32>>, freq: f64, morph: f64) -> Self {
        let frames: Vec<MipFrame> = frames
            .into_iter()
            .filter(|f| !f.is_empty())
            .map(|f| MipFrame::from_cycle(&normalize(resample_cycle(&f, MORPH_TABLE_SIZE))))
            .collect();
        Self {
            frames: if frames.is_empty() { Self::default_bank() } else { std::sync::Arc::new(frames) },
            phase: 0.0,
            freq,
            morph: morph.clamp(0.0, 1.0),
            morph_depth: 0.0,
            env_depth: 0.0,
            env_level: 0.0,
            vel_depth: 0.0,
            velocity: 0.0,
            morph_source: None,
            morph_buffer: Vec::new(),
        }
    }

    /// Modulation depth: how far the embedded morph modulator sweeps the morph
    /// position (in morph units, i.e. fractions of the full bank).
    pub fn with_morph_depth(mut self, depth: f64) -> Self {
        self.morph_depth = depth;
        self
    }

    /// Envelope-tracking morph: the note's amp envelope displaces the morph
    /// position by `env * depth`, so the timbre sweeps through the frame bank as
    /// the note evolves (`morph_env`). The synth voice pushes the envelope level
    /// every 16 samples via `set_param("env_mod")`. Mirrors `Lpf::with_env_depth`.
    pub fn with_env_depth(mut self, depth: f64) -> Self {
        self.env_depth = depth;
        self
    }

    /// Velocity-tracking morph: a note-on at velocity `v` displaces the morph
    /// position by `v * depth` (`morph_vel`). Mirrors `Lpf::with_vel_depth`.
    pub fn with_vel_depth(mut self, depth: f64) -> Self {
        self.vel_depth = depth;
        self
    }

    pub fn with_morph_source(mut self, source: Option<Box<dyn Processor>>) -> Self {
        self.morph_source = source;
        self
    }

    /// The default sine → triangle → saw → square frame bank, each frame
    /// built from its Fourier series and peak-normalised to ±1. Built once
    /// and shared.
    fn default_bank() -> std::sync::Arc<Vec<MipFrame>> {
        static BANK: std::sync::OnceLock<std::sync::Arc<Vec<MipFrame>>> = std::sync::OnceLock::new();
        BANK.get_or_init(|| {
            std::sync::Arc::new(vec![
                MipFrame::additive(|n| if n == 1 { 1.0 } else { 0.0 }),       // sine
                MipFrame::additive(triangle_harmonic),                         // triangle
                MipFrame::additive(|n| 1.0 / n as f64),                        // saw
                MipFrame::additive(|n| if n % 2 == 1 { 1.0 / n as f64 } else { 0.0 }), // square
            ])
        })
        .clone()
    }

    /// Sample the bank at the current phase, an effective morph position and
    /// the band-limited copy `level`.
    fn sample(&self, morph_eff: f64, level: usize) -> f32 {
        let n = self.frames.len();
        if n == 0 {
            return 0.0;
        }
        if n == 1 {
            return sample_table(self.frames[0].level(level), self.phase);
        }
        // Map morph 0..1 onto the frame index range, cross-fading neighbours.
        let pos = morph_eff.clamp(0.0, 1.0) * (n - 1) as f64;
        let idx0 = pos.floor() as usize;
        let idx1 = (idx0 + 1).min(n - 1);
        let blend = (pos - idx0 as f64) as f32;
        let a = sample_table(self.frames[idx0].level(level), self.phase);
        let b = sample_table(self.frames[idx1].level(level), self.phase);
        a * (1.0 - blend) + b * blend
    }
}

impl Processor for WavetableMorph {
    fn process(&mut self, ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
        let channels = ctx.channels.max(1);
        let frames = output.len() / channels;

        // Drive the embedded morph modulator (set by `wavetable_mod`); graph
        // input is the fallback when one is wired in directly.
        let use_embedded = self.morph_source.is_some();
        if use_embedded {
            self.morph_buffer.resize(output.len(), 0.0);
            if let Some(src) = &mut self.morph_source {
                src.process(ctx, &[], &mut self.morph_buffer);
            }
        }

        let phase_inc = self.freq / ctx.sample_rate;
        let level = mip_level(phase_inc);

        for frame_idx in 0..frames {
            let base = frame_idx * channels;
            let mod_val: f64 = if use_embedded {
                let mut sum = 0.0_f64;
                for ch in 0..channels {
                    sum += self.morph_buffer.get(base + ch).copied().unwrap_or(0.0) as f64;
                }
                sum / channels as f64
            } else if let Some(m) = inputs.first() {
                let mut sum = 0.0_f64;
                for ch in 0..channels {
                    sum += m.get(base + ch).copied().unwrap_or(0.0) as f64;
                }
                sum / channels as f64
            } else {
                0.0
            };
            // Effective morph = static base + signal modulator + amp-envelope
            // tracking + velocity tracking. `sample()` clamps to [0,1].
            let morph_eff = self.morph
                + mod_val * self.morph_depth
                + self.env_level * self.env_depth
                + self.velocity * self.vel_depth;
            let wet = self.sample(morph_eff, level);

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

    fn prepare(&mut self, sample_rate: f64, max_frames: usize) {
        if self.morph_buffer.capacity() < 2 * max_frames {
            self.morph_buffer.reserve(2 * max_frames - self.morph_buffer.len());
        }
        if let Some(source) = self.morph_source.as_mut() {
            source.prepare(sample_rate, max_frames);
        }
    }

    fn takes_input(&self) -> bool {
        false
    }

    fn set_param(&mut self, name: &str, value: f32) {
        match name {
            "freq" | "frequency" => self.freq = value as f64,
            "morph" | "position" | "wave" => self.morph = (value as f64).clamp(0.0, 1.0),
            "morph_depth" => self.morph_depth = value as f64,
            "morph_env_depth" => self.env_depth = value as f64,
            "morph_vel_depth" => self.vel_depth = value as f64,
            // Pushed by the synth voice every 16 samples / at note-on. Inert unless
            // this oscillator was built with an env/vel depth.
            "env_mod" => self.env_level = value as f64,
            "velocity" => self.velocity = value as f64,
            _ => {}
        }
    }

    fn set_mod_source(&mut self, source: Box<dyn Processor>) {
        self.morph_source = Some(source);
        self.morph_buffer = Vec::new();
    }

    fn follows_envelope(&self) -> bool {
        self.env_depth != 0.0
    }

    fn reset(&mut self) {
        self.phase = 0.0;
        if let Some(src) = &mut self.morph_source {
            src.reset();
        }
    }

    fn debug_name(&self) -> &'static str {
        "WavetableMorph"
    }

    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        let morph_source = self.morph_source.as_ref().and_then(|s| s.clone_processor());
        Some(Box::new(WavetableMorph {
            frames: self.frames.clone(),
            phase: self.phase,
            freq: self.freq,
            morph: self.morph,
            morph_depth: self.morph_depth,
            env_depth: self.env_depth,
            env_level: self.env_level,
            vel_depth: self.vel_depth,
            velocity: self.velocity,
            morph_source,
            morph_buffer: Vec::new(),
        }))
    }
}

/// Linear-interpolated read of a single-cycle `table` at normalised `phase`.
fn sample_table(table: &[f32], phase: f64) -> f32 {
    if table.is_empty() {
        return 0.0;
    }
    let len = table.len();
    let pos = phase * len as f64;
    let idx0 = pos as usize % len;
    let idx1 = (idx0 + 1) % len;
    let frac = (pos - pos.floor()) as f32;
    table[idx0] * (1.0 - frac) + table[idx1] * frac
}

/// Triangle harmonic amplitudes: odd harmonics only, 1/n² with alternating sign
/// (the Fourier series of a triangle wave).
fn triangle_harmonic(n: usize) -> f64 {
    if n.is_multiple_of(2) {
        return 0.0;
    }
    let k = (n - 1) / 2;
    let sign = if k.is_multiple_of(2) { 1.0 } else { -1.0 };
    sign / (n as f64 * n as f64)
}

/// Peak-normalise a table to ±1 (no-op for a silent table).
fn normalize(mut table: Vec<f32>) -> Vec<f32> {
    let peak = table.iter().fold(0.0f32, |m, &s| m.max(s.abs()));
    if peak > 1e-9 {
        let g = 1.0 / peak;
        for s in &mut table {
            *s *= g;
        }
    }
    table
}

/// Resample an arbitrary single-cycle waveform to `size` points by linear
/// interpolation (used when a caller supplies custom frames).
fn resample_cycle(src: &[f32], size: usize) -> Vec<f32> {
    if src.is_empty() || size == 0 {
        return vec![0.0; size];
    }
    (0..size)
        .map(|i| sample_table(src, i as f64 / size as f64))
        .collect()
}

/// Largest phase step per sample. Above it a waveform would wrap more than
/// once per sample, so FM is limited to Nyquist.
const MAX_PHASE_INC: f64 = 0.5;

/// Phase and band limiter of a saw from -1 to 1.
///
/// The limiter delays its output by `ZERO_CROSSINGS` samples. After a reset,
/// the first block runs the saw that many samples ahead, so a note's first
/// output sample is the waveform at its start phase.
#[derive(Clone)]
struct SawCore {
    phase: f64,
    start_phase: f64,
    limiter: BandLimiter,
    needs_preroll: bool,
}

impl SawCore {
    fn new(start_phase: f64) -> Self {
        Self { phase: start_phase, start_phase, limiter: BandLimiter::new(), needs_preroll: true }
    }

    fn reset(&mut self, start_phase: f64) {
        self.phase = start_phase;
        self.start_phase = start_phase;
        self.limiter.clear();
        self.needs_preroll = true;
    }

    fn preroll(&mut self, inc: f64) {
        if std::mem::take(&mut self.needs_preroll) {
            for _ in 0..ZERO_CROSSINGS {
                self.advance(inc);
                self.limiter.pop();
            }
        }
    }

    /// Advance the phase and feed the limiter, without taking output.
    #[inline]
    fn advance(&mut self, inc: f64) {
        let inc = inc.clamp(-MAX_PHASE_INC, MAX_PHASE_INC);
        let mut p = self.phase + inc;
        let mut jump = 0.0;
        let mut ago = 0.0;
        if p >= 1.0 {
            p -= 1.0;
            jump = -2.0;
            ago = p / inc;
        } else if p < 0.0 {
            p += 1.0;
            jump = 2.0;
            ago = (1.0 - p) / -inc;
        }
        self.phase = p;
        self.limiter.push((2.0 * p - 1.0) as f32);
        self.limiter.step(jump, ago.min(0.999_999));
    }

    /// The next output sample for a phase step of `inc` cycles per sample.
    #[inline]
    fn next(&mut self, inc: f64) -> f32 {
        self.advance(inc);
        self.limiter.pop()
    }
}

/// Phase and band limiter of a pulse wave: 1 below the pulse width, -1 above.
#[derive(Clone)]
struct PulseCore {
    phase: f64,
    limiter: BandLimiter,
    needs_preroll: bool,
}

impl PulseCore {
    fn new() -> Self {
        Self { phase: 0.0, limiter: BandLimiter::new(), needs_preroll: true }
    }

    fn reset(&mut self) {
        self.phase = 0.0;
        self.limiter.clear();
        self.needs_preroll = true;
    }

    fn preroll(&mut self, inc: f64, width: f64) {
        if std::mem::take(&mut self.needs_preroll) {
            for _ in 0..ZERO_CROSSINGS {
                self.advance(inc, width);
                self.limiter.pop();
            }
        }
    }

    #[inline]
    fn advance(&mut self, inc: f64, width: f64) {
        let inc = inc.clamp(-MAX_PHASE_INC, MAX_PHASE_INC);
        let start = self.phase;
        let unwrapped = start + inc;
        if inc > 0.0 {
            // Falling edge where the phase passes the pulse width, rising edge
            // where it wraps to 0.
            if start < width && unwrapped >= width {
                self.limiter.step(-2.0, ((unwrapped - width) / inc).min(0.999_999));
            }
            if unwrapped >= 1.0 {
                self.limiter.step(2.0, ((unwrapped - 1.0) / inc).min(0.999_999));
                if unwrapped - 1.0 >= width {
                    self.limiter.step(-2.0, ((unwrapped - 1.0 - width) / inc).min(0.999_999));
                }
            }
        } else if inc < 0.0 {
            let speed = -inc;
            if start >= width && unwrapped < width {
                self.limiter.step(2.0, ((width - unwrapped) / speed).min(0.999_999));
            }
            if unwrapped < 0.0 {
                self.limiter.step(-2.0, (-unwrapped / speed).min(0.999_999));
                if unwrapped + 1.0 < width {
                    self.limiter.step(2.0, ((width - unwrapped - 1.0) / speed).min(0.999_999));
                }
            }
        }
        let p = unwrapped.rem_euclid(1.0);
        self.phase = p;
        self.limiter.push(if p < width { 1.0 } else { -1.0 });
    }

    #[inline]
    fn next(&mut self, inc: f64, width: f64) -> f32 {
        self.advance(inc, width);
        self.limiter.pop()
    }
}

/// Phase and band limiter of a triangle from -1 to 1: rising over the first
/// half of the cycle, falling over the second.
#[derive(Clone)]
struct TriangleCore {
    phase: f64,
    limiter: BandLimiter,
    needs_preroll: bool,
}

impl TriangleCore {
    fn new() -> Self {
        Self { phase: 0.0, limiter: BandLimiter::new(), needs_preroll: true }
    }

    fn reset(&mut self) {
        self.phase = 0.0;
        self.limiter.clear();
        self.needs_preroll = true;
    }

    fn preroll(&mut self, inc: f64) {
        if std::mem::take(&mut self.needs_preroll) {
            for _ in 0..ZERO_CROSSINGS {
                self.advance(inc);
                self.limiter.pop();
            }
        }
    }

    #[inline]
    fn advance(&mut self, inc: f64) {
        let inc = inc.clamp(-MAX_PHASE_INC, MAX_PHASE_INC);
        // Fast path for the common positive-frequency case (`0 < inc < 0.5`):
        // `start` is in `[0, 1)`, so only corners at `0.5` and `1.0` can be
        // crossed, avoiding the 5-corner loop and `rem_euclid` per sample.
        if inc > 0.0 {
            let start = self.phase;
            let unwrapped = start + inc;
            if start < 0.5 && unwrapped >= 0.5 {
                let ago = ((unwrapped - 0.5) / inc).min(0.999_999);
                self.limiter.corner((-8.0 * inc) as f32, ago);
            }
            let p = if unwrapped >= 1.0 {
                let ago = ((unwrapped - 1.0) / inc).min(0.999_999);
                self.limiter.corner((8.0 * inc) as f32, ago);
                unwrapped - 1.0
            } else {
                unwrapped
            };
            self.phase = p;
            let naive = if p < 0.5 { 4.0 * p - 1.0 } else { 3.0 - 4.0 * p };
            self.limiter.push(naive as f32);
            return;
        }
        let speed = inc.abs();
        let turn = (8.0 * speed) as f32;
        let start = self.phase;
        let unwrapped = start + inc;
        if speed > 0.0 {
            let (lo, hi) = (unwrapped, start);
            for corner in [0.5, 1.0, 1.5, 0.0, -0.5] {
                if !(lo < corner && corner <= hi) {
                    continue;
                }
                let ago = (unwrapped - corner).abs() / speed;
                let is_peak = (corner - 0.5f64).rem_euclid(1.0) == 0.0;
                let change = if is_peak { -turn } else { turn };
                self.limiter.corner(change, ago.min(0.999_999));
            }
        }
        let p = unwrapped.rem_euclid(1.0);
        self.phase = p;
        let naive = if p < 0.5 { 4.0 * p - 1.0 } else { 3.0 - 4.0 * p };
        self.limiter.push(naive as f32);
    }

    #[inline]
    fn next(&mut self, inc: f64) -> f32 {
        self.advance(inc);
        self.limiter.pop()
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
    /// Band limiters of the left and right sums. Every voice adds its jumps,
    /// scaled by its pan gains, to the same two limiters.
    limiter_l: BandLimiter,
    limiter_r: BandLimiter,
    needs_preroll: bool,
}

#[derive(Clone)]
struct VoiceState {
    phase: f64,
    /// Phase the voice has when a note starts. Each voice has its own, so the
    /// voices never start lined up.
    start_phase: f64,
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
            mix: 1.0,
            voices: Vec::with_capacity(num_voices),
            random_state: 12345,
            fm_depth: 1.0,
            fm_source: None,
            fm_buffer: Vec::new(),
            limiter_l: BandLimiter::new(),
            limiter_r: BandLimiter::new(),
            needs_preroll: true,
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
                start_phase: phase,
                detune_ratio: 1.0,
                pan_left: 0.707,
                pan_right: 0.707,
            });
        }

        self.update_voice_detuning();
        self.update_voice_panning();
    }

    /// Detune of voice `i` of `n`, from -1 (lowest) to 1 (highest).
    ///
    /// The steps between voices are uneven on purpose. With equal steps every
    /// pair of voices beats at a multiple of one rate, so each harmonic fades
    /// out and back on a strict cycle and the stack sounds like a flanger.
    /// Uneven steps give every pair its own beat rate, and the stack shimmers
    /// without a cycle (the JP-8000 super saw is voiced the same way: Adam
    /// Szabo, "How to Emulate the Super Saw", KTH 2010, §3.1).
    fn detune_position(i: usize, n: usize) -> f64 {
        if n < 2 {
            return 0.0;
        }
        let shaped = |i: usize| -> f64 {
            let linear = 2.0 * i as f64 / (n - 1) as f64 - 1.0;
            if linear == 0.0 {
                return 0.0;
            }
            // Golden-ratio steps never repeat, so no two voices get the same nudge.
            let nudge = ((i + 1) as f64 * 0.618_033_988_75).fract() * 2.0 - 1.0;
            linear.signum() * linear.abs().powf(1.3) * (1.0 + 0.25 * nudge)
        };
        let widest = (0..n).map(|i| shaped(i).abs()).fold(0.0, f64::max);
        shaped(i) / widest
    }

    fn update_voice_detuning(&mut self) {
        let n = self.num_voices;
        for (i, voice) in self.voices.iter_mut().enumerate() {
            let cents = self.detune_cents * Self::detune_position(i, n);
            voice.detune_ratio = 2.0_f64.powf(cents / 1200.0);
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

    /// Advance every voice by one sample at base frequency `freq` and feed
    /// the left and right limiters. Each voice is a saw from -1 to 1.
    #[inline]
    fn advance_voices(&mut self, freq: f64, sample_rate: f64) {
        let (mut sum_l, mut sum_r) = (0.0f32, 0.0f32);
        for voice in &mut self.voices {
            let inc = (freq * voice.detune_ratio / sample_rate).clamp(-MAX_PHASE_INC, MAX_PHASE_INC);
            let mut p = voice.phase + inc;
            let mut jump = 0.0f32;
            let mut ago = 0.0;
            if p >= 1.0 {
                p -= 1.0;
                jump = -2.0;
                ago = p / inc;
            } else if p < 0.0 {
                p += 1.0;
                jump = 2.0;
                ago = (1.0 - p) / -inc;
            }
            voice.phase = p;
            let naive = (2.0 * p - 1.0) as f32;
            let (gl, gr) = (voice.pan_left as f32, voice.pan_right as f32);
            sum_l += naive * gl;
            sum_r += naive * gr;
            if jump != 0.0 {
                let ago = ago.min(0.999_999);
                self.limiter_l.step(jump * gl, ago);
                self.limiter_r.step(jump * gr, ago);
            }
        }
        self.limiter_l.push(sum_l);
        self.limiter_r.push(sum_r);
    }
}

impl Processor for SuperSaw {
    fn process(&mut self, ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
        let voice_gain = 1.0 / (self.num_voices as f64).sqrt();
        let channels = ctx.channels.max(1);
        let frames = output.len() / channels;
        if std::mem::take(&mut self.needs_preroll) {
            // The limiters delay by ZERO_CROSSINGS samples. Running the voices
            // that far ahead puts a note's start phases at its first sample.
            for _ in 0..ZERO_CROSSINGS {
                self.advance_voices(self.freq, ctx.sample_rate);
                self.limiter_l.pop();
                self.limiter_r.pop();
            }
        }

        // Embedded FM modulator takes priority over graph input.
        let use_embedded = self.fm_source.is_some();
        if use_embedded {
            self.fm_buffer.resize(output.len(), 0.0);
            if let Some(src) = &mut self.fm_source {
                src.process(ctx, &[], &mut self.fm_buffer);
            }
        }

        // Fast path: no FM input (the common case for supersaw pads/leads).
        // Voice-outer loop accumulates naive linear ramps in contiguous
        // wrap-free segments (auto-vectorizing in NEON) while collecting the
        // rare wrap events per frame for exact BandLimiter step stamping.
        if !use_embedded
            && inputs.is_empty()
            && self.voices.len() <= 16
            && frames <= 256
            && self.freq > 0.0
        {
            let n_voices = self.voices.len();
            let inv_sr = 1.0 / ctx.sample_rate;
            let mut sum_l = [0.0f32; 256];
            let mut sum_r = [0.0f32; 256];
            // Record (frame_idx, step_l, step_r, ago) for every wrap in this block.
            let mut wraps: Vec<(u16, f32, f32, f64)> = Vec::new();
            for voice in self.voices.iter_mut().take(n_voices) {
                let inc = (self.freq * voice.detune_ratio * inv_sr).clamp(0.0, MAX_PHASE_INC);
                let inv_inc = if inc > 0.0 { 1.0 / inc } else { 0.0 };
                let gl = voice.pan_left as f32;
                let gr = voice.pan_right as f32;
                let inc_f32 = inc as f32;
                let d_l = 2.0 * inc_f32 * gl;
                let d_r = 2.0 * inc_f32 * gr;
                let mut p = voice.phase;
                let mut f = 0usize;
                while f < frames {
                    // How many steps from `p` until `p + inc >= 1.0`?
                    let rem = frames - f;
                    let safe = if inc > 0.0 {
                        let until = ((1.0 - p) * inv_inc) as usize;
                        // Subtract 1 to guard against f64 rounding on the boundary.
                        until.saturating_sub(1).min(rem)
                    } else {
                        rem
                    };
                    if safe >= 4 {
                        let base_naive = (2.0 * (p + inc) - 1.0) as f32;
                        let base_l = base_naive * gl;
                        let base_r = base_naive * gr;
                        let sl = &mut sum_l[f..f + safe];
                        let sr = &mut sum_r[f..f + safe];
                        for k in 0..safe {
                            let kf = k as f32;
                            sl[k] += base_l + kf * d_l;
                            sr[k] += base_r + kf * d_r;
                        }
                        p += inc * (safe as f64);
                        f += safe;
                    } else {
                        p += inc;
                        if p >= 1.0 {
                            p -= 1.0;
                            let ago = (p * inv_inc).min(0.999_999);
                            wraps.push((f as u16, -2.0 * gl, -2.0 * gr, ago));
                        }
                        let naive = (2.0 * p - 1.0) as f32;
                        sum_l[f] += naive * gl;
                        sum_r[f] += naive * gr;
                        f += 1;
                    }
                }
                voice.phase = p;
            }
            if wraps.len() > 1 {
                wraps.sort_unstable_by_key(|w| w.0);
            }
            let vg = voice_gain as f32;
            let mut wi = 0usize;
            for frame_idx in 0..frames {
                while wi < wraps.len() && wraps[wi].0 as usize == frame_idx {
                    let (_, sl, sr, ago) = wraps[wi];
                    self.limiter_l.step(sl, ago);
                    self.limiter_r.step(sr, ago);
                    wi += 1;
                }
                self.limiter_l.push(sum_l[frame_idx]);
                self.limiter_r.push(sum_r[frame_idx]);
                let out_l = self.limiter_l.pop() * vg;
                let out_r = self.limiter_r.pop() * vg;
                let base = frame_idx * channels;
                if channels == 2 {
                    output[base] = out_l;
                    output[base + 1] = out_r;
                } else if channels > 2 {
                    output[base] = out_l;
                    output[base + 1] = out_r;
                    let center = (out_l + out_r) * 0.5;
                    for ch in 2..channels {
                        output[base + ch] = center;
                    }
                } else {
                    output[base] = (out_l + out_r) * 0.5;
                }
            }
            return;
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

            // Accumulate the detuned voices with their constant-power L/R pan
            // weights kept separate, so a stereo bus receives the classic
            // JP-8000 super-saw image — voices splayed symmetrically across the
            // field (Adam Szabo, "How to Emulate the Super Saw", KTH 2010, §3.2;
            // cf. DAFX 2e §7 on detuned-oscillator stacks). A mono bus collapses
            // to the center mix, which cannot exceed the stereo channel sums, so
            // the mono fold-down stays bounded and free of comb artifacts.
            self.advance_voices(freq, ctx.sample_rate);
            let sum_l = self.limiter_l.pop() as f64;
            let sum_r = self.limiter_r.pop() as f64;

            if channels >= 2 {
                let left = (sum_l * voice_gain) as f32;
                let right = (sum_r * voice_gain) as f32;
                output[base] = left;
                output[base + 1] = right;
                // Any surplus channels (rare) get the centered fold-down.
                let center = ((sum_l + sum_r) * 0.5 * voice_gain) as f32;
                for ch in 2..channels {
                    output[base + ch] = center;
                }
            } else {
                // Mono: center-panned fold-down of the same voices.
                let wet = ((sum_l + sum_r) * 0.5 * voice_gain) as f32;
                output[base] = wet;
            }
        }
    }

    fn prepare(&mut self, sample_rate: f64, max_frames: usize) {
        if self.fm_buffer.capacity() < 2 * max_frames {
            self.fm_buffer.reserve(2 * max_frames - self.fm_buffer.len());
        }
        if let Some(source) = self.fm_source.as_mut() {
            source.prepare(sample_rate, max_frames);
        }
    }

    fn takes_input(&self) -> bool {
        false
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
            // The embedded FM modulator follows the played note when it was
            // built from `@pitch`.
            "note" => {
                if let Some(src) = &mut self.fm_source {
                    src.set_param("note", value);
                }
            }
            _ => {}
        }
    }

    fn supports_fm(&self) -> bool {
        true
    }

    fn set_mod_source(&mut self, source: Box<dyn Processor>) {
        self.fm_source = Some(source);
        self.fm_buffer = Vec::new();
    }

    fn reset(&mut self) {
        for voice in &mut self.voices {
            voice.phase = voice.start_phase;
        }
        self.limiter_l.clear();
        self.limiter_r.clear();
        self.needs_preroll = true;
        if let Some(src) = &mut self.fm_source {
            src.reset();
        }
    }

    fn debug_name(&self) -> &'static str {
        "SuperSaw"
    }

    /// A supersaw is a genuinely stereo source only when its detuned voices are
    /// actually splayed across the field: `spread > 0` AND more than one voice.
    /// At `spread == 0` or a single voice every voice pans to centre, so the
    /// stereo render would equal the mono fold-down — report mono so the voice
    /// pool takes the cheaper centred path.
    fn is_stereo_source(&self) -> bool {
        self.spread > 0.0 && self.num_voices > 1
    }

    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        let fm_source = self.fm_source.as_ref().and_then(|s| s.clone_processor());
        Some(Box::new(
            SuperSaw::new(self.freq, self.num_voices, self.detune_cents)
                .with_spread(self.spread)
                .with_mix(self.mix)
                .with_fm_depth(self.fm_depth)
                .with_fm_source(fm_source)
        ))
    }
}

/// An oscillator whose frequency follows the played note.
///
/// The oscillator was built from `@pitch` arithmetic, so its frequency is
/// `note_hz * ratio + offset_hz`. Both ways a voice tells its processors the
/// note reach the oscillator through this mapping: `freq` (sent to the first
/// processor of a voice) and `note` (sent to every processor of a voice, and
/// passed on by an FM carrier to its modulator). A retune only happens when
/// the target frequency changes.
pub struct NotePitchTracker {
    inner: Box<dyn Processor>,
    ratio: f64,
    offset_hz: f64,
    applied_hz: f32,
}

impl NotePitchTracker {
    pub fn new(inner: Box<dyn Processor>, ratio: f64, offset_hz: f64) -> Self {
        Self { inner, ratio, offset_hz, applied_hz: f32::NAN }
    }

    fn retune(&mut self, note_hz: f64) {
        let target = (note_hz * self.ratio + self.offset_hz) as f32;
        let unchanged = (target - self.applied_hz).abs() <= 1e-4 * target.abs().max(1.0);
        if !unchanged {
            self.applied_hz = target;
            self.inner.set_param("freq", target);
        }
    }
}

impl Processor for NotePitchTracker {
    fn process(&mut self, ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
        self.inner.process(ctx, inputs, output);
    }

    fn as_any(&self) -> Option<&dyn std::any::Any> {
        self.inner.as_any()
    }

    fn prepare(&mut self, sample_rate: f64, max_frames: usize) {
        self.inner.prepare(sample_rate, max_frames);
    }

    fn takes_input(&self) -> bool {
        self.inner.takes_input()
    }

    fn set_param(&mut self, name: &str, value: f32) {
        match name {
            "freq" | "frequency" => self.retune(value as f64),
            "note" => {
                self.inner.set_param("note", value);
                self.retune(440.0 * 2.0_f64.powf((value as f64 - 69.0) / 12.0));
            }
            _ => self.inner.set_param(name, value),
        }
    }

    fn reset(&mut self) {
        self.inner.reset();
    }

    fn rate(&self) -> crate::audio::graph::ProcessingRate {
        self.inner.rate()
    }

    fn debug_name(&self) -> &'static str {
        self.inner.debug_name()
    }

    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        Some(Box::new(Self {
            inner: self.inner.clone_processor()?,
            ratio: self.ratio,
            offset_hz: self.offset_hz,
            applied_hz: self.applied_hz,
        }))
    }

    fn is_stereo_source(&self) -> bool {
        self.inner.is_stereo_source()
    }

    fn follows_envelope(&self) -> bool {
        self.inner.follows_envelope()
    }

    fn supports_fm(&self) -> bool {
        self.inner.supports_fm()
    }

    fn set_mod_source(&mut self, source: Box<dyn Processor>) {
        self.inner.set_mod_source(source);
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
            tempo_map: &[],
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

    /// The loop's pole, the frequency the string rings at, lies on the played
    /// pitch for every pitch and damping. A heavily damped high note rings
    /// for only a few cycles, so this checks the loop itself rather than a
    /// measured spectrum.
    #[test]
    fn the_pluck_loop_rings_at_the_played_pitch() {
        for damping in [0.0, 0.5, 0.9, 1.0] {
            for midi in [33.0, 45.0, 57.0, 69.0, 81.0, 93.0, 100.0, 105.0, 110.0] {
                let freq = 440.0 * 2f64.powf((midi - 69.0) / 12.0);
                let pluck = Pluck::new(freq, 0.996, damping, 1.0);
                let target = 2.0 * PI * freq / 44100.0;
                let angle = pluck
                    .pole_angle(target)
                    .unwrap_or_else(|| panic!("midi {midi} damping {damping}: the loop has no pole near the pitch"));
                let cents = 1200.0 * (angle / target).log2();
                assert!(cents.abs() < 1.0, "midi {midi} damping {damping}: the loop rings {cents:+.3} cents off");
            }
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
    fn test_wavetable_morph_output_range() {
        let (ctx, _) = make_ctx(44100.0, 512);
        // Sweep the morph endpoints and the midpoints between frames.
        for morph in [0.0, 0.33, 0.5, 0.66, 1.0] {
            let mut osc = WavetableMorph::new(220.0, morph);
            let mut output = vec![0.0f32; 512];
            osc.process(&ctx, &[], &mut output);
            for sample in &output {
                assert!(
                    *sample >= -1.001 && *sample <= 1.001,
                    "morph={morph} produced out-of-range sample {sample}"
                );
            }
        }
    }

    #[test]
    fn test_wavetable_morph_changes_timbre() {
        // The whole point: a different morph position is a different spectrum,
        // so the rendered block must differ. Compare morph=0 (sine) vs
        // morph=1 (square) over a full block.
        let (ctx, _) = make_ctx(44100.0, 4410);
        let mut sine_end = WavetableMorph::new(220.0, 0.0);
        let mut square_end = WavetableMorph::new(220.0, 1.0);
        let mut a = vec![0.0f32; 4410];
        let mut b = vec![0.0f32; 4410];
        sine_end.process(&ctx, &[], &mut a);
        square_end.process(&ctx, &[], &mut b);

        let diff: f32 = a.iter().zip(b.iter()).map(|(x, y)| (x - y).abs()).sum();
        assert!(diff > 10.0, "morph endpoints should sound different, diff={diff}");

        // morph=0 must be (near) a pure sine: little energy beyond the fundamental.
        // A sine's samples should trace sin closely — check it never exceeds 1.
        let peak = a.iter().map(|s| s.abs()).fold(0.0f32, f32::max);
        assert!(peak <= 1.001 && peak > 0.5, "sine frame peak should be ~1, got {peak}");
    }

    #[test]
    fn test_wavetable_morph_clone_preserves_output() {
        let (ctx, _) = make_ctx(44100.0, 512);
        let mut a = WavetableMorph::new(330.0, 0.42);
        let mut b = a.clone_processor().expect("morph osc should clone");
        let mut out_a = vec![0.0f32; 512];
        let mut out_b = vec![0.0f32; 512];
        a.process(&ctx, &[], &mut out_a);
        b.process(&ctx, &[], &mut out_b);
        let max_diff = out_a
            .iter()
            .zip(out_b.iter())
            .map(|(x, y)| (x - y).abs())
            .fold(0.0f32, f32::max);
        assert!(max_diff < 1e-6, "cloned morph osc should match output: diff={max_diff}");
    }

    #[test]
    fn test_wavetable_morph_modulation_animates_timbre() {
        // An embedded modulator should make the morph position (and thus the
        // timbre) move within a single render, so the first and last quarters
        // of the block differ measurably.
        use crate::audio::modulation::{Lfo, LfoShape};
        let (ctx, _) = make_ctx(44100.0, 8820);
        let lfo: Box<dyn Processor> = Box::new(Lfo::new(3.0, LfoShape::Sine));
        let mut osc = WavetableMorph::new(220.0, 0.5).with_morph_depth(0.5);
        osc.set_mod_source(lfo);
        let mut out = vec![0.0f32; 8820];
        osc.process(&ctx, &[], &mut out);

        let energy = |s: &[f32]| s.iter().map(|x| x * x).sum::<f32>() / s.len() as f32;
        let q1 = energy(&out[..2205]);
        let q3 = energy(&out[4410..6615]);
        assert!((q1 - q3).abs() > 1e-5, "morph LFO should animate timbre: q1={q1} q3={q3}");
    }

    #[test]
    fn test_wavetable_from_custom_frames_morph_endpoints_match_frames() {
        // A two-frame custom bank: frame 0 a pure sine, frame 1 a (band-limited)
        // saw. morph=0 must read as the sine (little upper-harmonic energy);
        // morph=1 as the saw (rich in harmonics). This is the custom-wavetable
        // analogue of test_wavetable_morph_changes_timbre, driving the same
        // `from_frames` path a `wavetable_file(...)` instrument uses.
        let size = MORPH_TABLE_SIZE;
        let sine_frame: Vec<f32> = (0..size)
            .map(|i| (i as f64 / size as f64 * 2.0 * PI).sin() as f32)
            .collect();
        // Band-limited saw single cycle: sum 1/n over the first 32 harmonics.
        let saw_frame: Vec<f32> = (0..size)
            .map(|i| {
                let theta = i as f64 / size as f64 * 2.0 * PI;
                let mut acc = 0.0;
                for n in 1..=32 {
                    acc += (1.0 / n as f64) * (n as f64 * theta).sin();
                }
                acc as f32
            })
            .collect();

        let (ctx, _) = make_ctx(44100.0, 4410);
        let mut sine_end = WavetableMorph::from_frames(vec![sine_frame.clone(), saw_frame.clone()], 220.0, 0.0);
        let mut saw_end = WavetableMorph::from_frames(vec![sine_frame, saw_frame], 220.0, 1.0);
        let mut a = vec![0.0f32; 4410];
        let mut b = vec![0.0f32; 4410];
        sine_end.process(&ctx, &[], &mut a);
        saw_end.process(&ctx, &[], &mut b);

        let sine_bright = upper_harmonic_energy(&a, 44100.0, 220.0);
        let saw_bright = upper_harmonic_energy(&b, 44100.0, 220.0);
        assert!(
            saw_bright > sine_bright * 5.0,
            "custom saw frame should be far brighter than the sine frame: sine={sine_bright} saw={saw_bright}"
        );
    }

    /// Magnitude of the `harmonic`-th partial via a single-bin DFT (Goertzel-
    /// style). Used to probe spectral content without pulling in an FFT crate.
    fn harmonic_magnitude(buf: &[f32], sample_rate: f64, fundamental: f64, harmonic: usize) -> f32 {
        let freq = fundamental * harmonic as f64;
        let w = 2.0 * PI * freq / sample_rate;
        let (mut re, mut im) = (0.0f64, 0.0f64);
        for (n, &s) in buf.iter().enumerate() {
            let ph = w * n as f64;
            re += s as f64 * ph.cos();
            im -= s as f64 * ph.sin();
        }
        ((re * re + im * im).sqrt() / buf.len() as f64) as f32
    }

    /// "Brightness": summed magnitude of the 3rd + 5th partials. A pure sine
    /// frame has almost none; a square is rich in odd harmonics.
    fn upper_harmonic_energy(buf: &[f32], sample_rate: f64, fundamental: f64) -> f32 {
        harmonic_magnitude(buf, sample_rate, fundamental, 3)
            + harmonic_magnitude(buf, sample_rate, fundamental, 5)
    }

    #[test]
    fn test_morph_env_sweeps_timbre_with_envelope() {
        // morph_env: env_mod pushes the morph position from base(0=sine) toward
        // square(1). At env=0 we should sit near sine (few zero crossings beyond
        // the fundamental); at env=1 near square (many more). Same phase/freq, so
        // the only difference is the pushed envelope level.
        let (ctx, _) = make_ctx(44100.0, 4410);
        let make = || WavetableMorph::new(220.0, 0.0).with_env_depth(1.0);

        let mut closed = make();
        let mut open = make();
        closed.set_param("env_mod", 0.0); // base → sine frame
        open.set_param("env_mod", 1.0); // peak → square frame

        let mut a = vec![0.0f32; 4410];
        let mut b = vec![0.0f32; 4410];
        closed.process(&ctx, &[], &mut a);
        open.process(&ctx, &[], &mut b);

        let sine_bright = upper_harmonic_energy(&a, 44100.0, 220.0);
        let square_bright = upper_harmonic_energy(&b, 44100.0, 220.0);
        // A square is rich in odd harmonics; the sine frame is nearly pure.
        assert!(
            square_bright > sine_bright * 10.0,
            "envelope peak should be much brighter (squarer): sine={sine_bright}, square={square_bright}"
        );
    }

    #[test]
    fn test_morph_env_depth_zero_is_static() {
        // With env_depth 0 the oscillator ignores env_mod entirely — a plain
        // static morph, so pushing the envelope changes nothing.
        let (ctx, _) = make_ctx(44100.0, 1024);
        let mut a = WavetableMorph::new(220.0, 0.3);
        let mut b = WavetableMorph::new(220.0, 0.3);
        b.set_param("env_mod", 1.0);
        let mut out_a = vec![0.0f32; 1024];
        let mut out_b = vec![0.0f32; 1024];
        a.process(&ctx, &[], &mut out_a);
        b.process(&ctx, &[], &mut out_b);
        let max_diff = out_a
            .iter()
            .zip(out_b.iter())
            .map(|(x, y)| (x - y).abs())
            .fold(0.0f32, f32::max);
        assert!(max_diff < 1e-6, "env_mod must be inert without env_depth: diff={max_diff}");
    }

    #[test]
    fn test_morph_vel_positions_by_velocity() {
        // morph_vel: a harder note lands further along the frame bank, so its
        // timbre differs from a soft note. Same base, same phase.
        let (ctx, _) = make_ctx(44100.0, 4410);
        let mut soft = WavetableMorph::new(220.0, 0.0).with_vel_depth(1.0);
        let mut hard = WavetableMorph::new(220.0, 0.0).with_vel_depth(1.0);
        soft.set_param("velocity", 0.1);
        hard.set_param("velocity", 1.0);
        let mut a = vec![0.0f32; 4410];
        let mut b = vec![0.0f32; 4410];
        soft.process(&ctx, &[], &mut a);
        hard.process(&ctx, &[], &mut b);
        let diff: f32 = a.iter().zip(b.iter()).map(|(x, y)| (x - y).abs()).sum();
        assert!(diff > 10.0, "velocity should reposition the morph: diff={diff}");
    }

    #[test]
    fn test_morph_env_clamps_out_of_range_position() {
        // Overshooting env (base + env*depth > 1) must clamp to the top frame,
        // never index past the bank or blow up the output range.
        let (ctx, _) = make_ctx(44100.0, 512);
        let mut osc = WavetableMorph::new(220.0, 0.8).with_env_depth(2.0);
        osc.set_param("env_mod", 1.0); // 0.8 + 2.0 = 2.8, clamps to 1.0
        let mut out = vec![0.0f32; 512];
        osc.process(&ctx, &[], &mut out);
        for s in &out {
            assert!(*s >= -1.001 && *s <= 1.001, "clamped morph out of range: {s}");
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

    /// How closely the level of one harmonic repeats itself over time: 1.0 for
    /// a strict cycle, near 0 for none. The level is tracked in 40 ms windows
    /// over 6 seconds, and compared with itself at every shift from 0.2 s to 3 s.
    fn harmonic_level_cycle(osc: &mut SuperSaw, freq: f64, harmonic: f64) -> f64 {
        let sample_rate = 44100.0;
        let (ctx, _) = make_ctx(sample_rate, 44100 * 6);
        let mut output = vec![0.0f32; 44100 * 6];
        osc.process(&ctx, &[], &mut output);

        let window = 1764; // 40 ms: wide enough in frequency to hold every detuned voice
        let hop = 441; // 10 ms
        let step = 2.0 * PI * harmonic * freq / sample_rate;
        let levels: Vec<f64> = (0..(output.len() - window) / hop)
            .map(|w| {
                let start = w * hop;
                let (mut re, mut im) = (0.0, 0.0);
                for i in 0..window {
                    let hann = 0.5 - 0.5 * (2.0 * PI * i as f64 / window as f64).cos();
                    let x = output[start + i] as f64 * hann;
                    re += x * (step * (start + i) as f64).cos();
                    im += x * (step * (start + i) as f64).sin();
                }
                (re * re + im * im).sqrt()
            })
            .collect();

        let mean = levels.iter().sum::<f64>() / levels.len() as f64;
        let centred: Vec<f64> = levels.iter().map(|l| l - mean).collect();
        let energy: f64 = centred.iter().map(|c| c * c).sum();
        (20..300)
            .map(|shift| {
                let overlap = centred.len() - shift;
                let sum: f64 = (0..overlap).map(|i| centred[i] * centred[i + shift]).sum();
                // Scale to the full length, so a shorter overlap is not penalised.
                sum / energy * centred.len() as f64 / overlap as f64
            })
            .fold(f64::MIN, f64::max)
    }

    /// Detuned voices must shimmer, not sweep. When the voices drift in and out
    /// of line on a fixed cycle, each harmonic fades and returns in step with
    /// it, which is heard as a flanger on the raw oscillator.
    #[test]
    fn test_supersaw_harmonics_do_not_fade_on_a_cycle() {
        for harmonic in [4.0, 8.0, 12.0] {
            let mut pad = SuperSaw::new(174.61, 9, 20.0);
            let cycle = harmonic_level_cycle(&mut pad, 174.61, harmonic);
            assert!(cycle < 0.6, "harmonic {harmonic} repeats its level on a cycle: match {cycle:.2}");
        }
    }

    /// A note must not start with every voice lined up, or it opens with a
    /// loud click followed by a sweep as the voices drift apart.
    #[test]
    fn test_supersaw_voices_start_out_of_line() {
        let (ctx, _) = make_ctx(44100.0, 64);
        let mut osc = SuperSaw::new(220.0, 9, 20.0);
        osc.reset();
        let mut output = vec![0.0f32; 64];
        osc.process(&ctx, &[], &mut output);
        // Nine lined-up saws start at 9 / sqrt(9) = 3 times one saw's level.
        assert!(output[0].abs() < 1.5, "voices start lined up: first sample {}", output[0]);
    }

    /// A stereo-context supersaw with real spread must produce a genuinely
    /// different left and right channel — the detuned voices are splayed across
    /// the field, so L and R cannot be identical (that was the old mono bug).
    #[test]
    fn test_supersaw_stereo_channels_differ() {
        let (mut ctx, _) = make_ctx(44100.0, 4410);
        ctx.channels = 2;
        let frames = 4410;
        let mut osc = SuperSaw::new(220.0, 7, 25.0).with_spread(0.9);
        let mut out = vec![0.0f32; frames * 2];
        osc.process(&ctx, &[], &mut out);

        let mut side_energy = 0.0f64;
        let mut mid_energy = 0.0f64;
        for f in 0..frames {
            let l = out[f * 2] as f64;
            let r = out[f * 2 + 1] as f64;
            let side = (l - r) * 0.5;
            let mid = (l + r) * 0.5;
            side_energy += side * side;
            mid_energy += mid * mid;
            assert!(l.is_finite() && r.is_finite(), "supersaw produced non-finite output");
        }
        assert!(side_energy > 0.0, "stereo supersaw has zero side energy (still mono)");
        // With heavy spread the side channel should carry real, non-trivial
        // energy relative to the mid — well above a rounding-noise floor.
        let side_mid = 10.0 * (side_energy / mid_energy).log10();
        assert!(side_mid > -12.0, "supersaw width too narrow: side/mid = {side_mid:.1} dB");
    }

    /// Zero spread collapses the image: L and R must be identical (all voices
    /// centered), and the mono fold-down stays finite and bounded.
    #[test]
    fn test_supersaw_zero_spread_is_mono_and_finite() {
        let (mut ctx, _) = make_ctx(44100.0, 1024);
        ctx.channels = 2;
        let mut osc = SuperSaw::new(220.0, 7, 25.0).with_spread(0.0);
        let mut out = vec![0.0f32; 1024 * 2];
        osc.process(&ctx, &[], &mut out);
        for f in 0..1024 {
            let l = out[f * 2];
            let r = out[f * 2 + 1];
            assert!((l - r).abs() < 1e-6, "zero-spread supersaw should be mono: L={l} R={r}");
            assert!(l.is_finite() && l.abs() <= 2.0, "output out of range: {l}");
        }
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

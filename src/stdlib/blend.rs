//! `blend(wave, semitones:, cents:, mix:, sub:, noise:)`: a second
//! oscillator, a sub oscillator and noise added to a sound's oscillator.
//!
//! The stage follows the sound's oscillator in the chain and mixes into it:
//!
//! - a second oscillator of `wave` (`"sine"`, `"triangle"`, `"saw"`,
//!   `"square"`), `semitones` and `cents` away from the note, at `mix` (0 is
//!   only the first oscillator, 1 only the second),
//! - a sine one octave below the note, at `sub`,
//! - white noise, at `noise`.
//!
//! The sum is divided by `1 + sub + noise`, so it never peaks above what the
//! first oscillator alone could. The synth voice tells the stage the note
//! through `set_param("note")`, with its bend and vibrato, and starts the
//! stage's oscillators with every note through
//! [`Processor::note_started`], so they start in step with the first.

use crate::audio::graph::{ProcessContext, Processor};
use crate::stdlib::{Noise, Saw, Sine, Square, Triangle};

/// The wave of a blend's second oscillator.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlendWave {
    Sine,
    Triangle,
    Saw,
    Square,
}

impl BlendWave {
    pub fn from_name(name: &str) -> Option<Self> {
        match name.to_lowercase().as_str() {
            "sine" | "sin" => Some(Self::Sine),
            "triangle" | "tri" => Some(Self::Triangle),
            "saw" | "sawtooth" => Some(Self::Saw),
            "square" | "sq" => Some(Self::Square),
            _ => None,
        }
    }

    fn oscillator(self, freq: f64) -> Box<dyn Processor> {
        match self {
            Self::Sine => Box::new(Sine::new(freq)),
            Self::Triangle => Box::new(Triangle::new(freq)),
            Self::Saw => Box::new(Saw::new(freq)),
            Self::Square => Box::new(Square::new(freq)),
        }
    }
}

/// The settings of a blend.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BlendSettings {
    pub wave: BlendWave,
    pub semitones: f64,
    pub cents: f64,
    pub mix: f64,
    pub sub: f64,
    pub noise: f64,
}

/// The `blend(...)` stage. See the module documentation.
pub struct Blend {
    settings: BlendSettings,
    second: Box<dyn Processor>,
    sub: Sine,
    noise: Noise,
    /// The note (MIDI number with bend) the oscillators are tuned to.
    note: f64,
    second_buffer: Vec<f32>,
    sub_buffer: Vec<f32>,
    noise_buffer: Vec<f32>,
}

fn note_hz(note: f64) -> f64 {
    440.0 * ((note - 69.0) / 12.0).exp2()
}

impl Blend {
    pub fn new(settings: BlendSettings) -> Self {
        let mut blend = Self {
            settings,
            second: settings.wave.oscillator(440.0),
            sub: Sine::new(220.0),
            noise: Noise::new(),
            note: 69.0,
            second_buffer: Vec::new(),
            sub_buffer: Vec::new(),
            noise_buffer: Vec::new(),
        };
        blend.tune();
        blend
    }

    pub fn settings(&self) -> BlendSettings {
        self.settings
    }

    fn tune(&mut self) {
        let offset = self.settings.semitones + self.settings.cents / 100.0;
        self.second.set_param("freq", note_hz(self.note + offset) as f32);
        self.sub.set_param("freq", note_hz(self.note - 12.0) as f32);
    }
}

impl Processor for Blend {
    fn process(&mut self, ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
        let input = inputs.last().copied().unwrap_or(&[]);
        let n = output.len();
        let BlendSettings { mix, sub, noise, .. } = self.settings;
        for buffer in [&mut self.second_buffer, &mut self.sub_buffer, &mut self.noise_buffer] {
            buffer.resize(n, 0.0);
        }
        if mix > 0.0 {
            self.second.process(ctx, &[], &mut self.second_buffer);
        }
        if sub > 0.0 {
            self.sub.process(ctx, &[], &mut self.sub_buffer);
        }
        if noise > 0.0 {
            self.noise.process(ctx, &[], &mut self.noise_buffer);
        }
        let scale = 1.0 / (1.0 + sub + noise);
        let (first, second) = ((1.0 - mix) * scale, mix * scale);
        let (sub, noise) = (sub * scale, noise * scale);
        for i in 0..n {
            let dry = input.get(i).copied().unwrap_or(0.0) as f64;
            let other = if mix > 0.0 { self.second_buffer[i] as f64 } else { 0.0 };
            let low = if sub > 0.0 { self.sub_buffer[i] as f64 } else { 0.0 };
            let hiss = if noise > 0.0 { self.noise_buffer[i] as f64 } else { 0.0 };
            output[i] = (dry * first + other * second + low * sub + hiss * noise) as f32;
        }
    }

    fn prepare(&mut self, sample_rate: f64, max_frames: usize) {
        for buffer in [&mut self.second_buffer, &mut self.sub_buffer, &mut self.noise_buffer] {
            if buffer.capacity() < 2 * max_frames {
                buffer.reserve(2 * max_frames - buffer.len());
            }
        }
        self.second.prepare(sample_rate, max_frames);
        self.sub.prepare(sample_rate, max_frames);
    }

    fn set_param(&mut self, name: &str, value: f32) {
        if name == "note" || name == "midi_note" {
            self.note = value as f64;
            self.tune();
        }
    }

    fn reset(&mut self) {
        self.second.reset();
        self.sub.reset();
        self.noise.reset();
    }

    fn note_started(&mut self) {
        self.second.restart();
        self.sub.restart();
    }

    fn debug_name(&self) -> &'static str {
        "Blend"
    }

    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        Some(Box::new(Blend::new(self.settings)))
    }
}

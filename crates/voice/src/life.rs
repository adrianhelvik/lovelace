//! A held note is never still. Breath, folds, jaw and tongue all wander a
//! little, mostly slower than once a second. In held notes from VocalSet
//! each band moves by 2 to 6 dB and over half of that motion is below 1 Hz.

use crate::Colour;

/// Slow, unrepeating motion between about -1 and 1.
fn wander(t: f32, seed: f32) -> f32 {
    const PARTS: [(f32, f32); 5] = [
        (0.23, 0.42),
        (0.61, 0.30),
        (1.37, 0.16),
        (2.9, 0.08),
        (5.3, 0.04),
    ];
    PARTS
        .iter()
        .enumerate()
        .map(|(i, (hz, weight))| {
            let phase = seed * (1.7 + i as f32) + 0.9 * i as f32;
            // A gentle bend in time keeps the parts from lining up again.
            let bent = t + 0.31 * (0.53 * t + phase).sin();
            weight * (std::f32::consts::TAU * hz * bent + phase).sin()
        })
        .sum()
}

/// How far trained singers drift from a note they hold, in semitones. This
/// is the median of 390 held notes from 20 singers, by how fast it moves.
/// A voice without it sounds tuned by a machine.
fn stray(t: f32, seed: f32) -> f32 {
    const PARTS: [(f32, f32); 12] = [
        (0.37, 0.050),
        (0.79, 0.050),
        (1.23, 0.050),
        (1.71, 0.050),
        (2.57, 0.055),
        (3.43, 0.055),
        (4.7, 0.040),
        (6.9, 0.040),
        (9.7, 0.028),
        (13.1, 0.028),
        (19.3, 0.012),
        (29.9, 0.012),
    ];
    PARTS
        .iter()
        .enumerate()
        .map(|(i, (hz, depth))| {
            let phase = seed * (2.3 + 1.1 * i as f32) + 1.3 * i as f32;
            let bent = t + 0.17 / hz * (0.41 * hz * t + phase).sin();
            depth * (std::f32::consts::TAU * hz * bent + phase).sin()
        })
        .sum()
}

/// Small involuntary movements at one moment.
#[derive(Clone, Copy, Debug)]
pub struct Life {
    /// Semitones.
    pub pitch: f32,
    /// dB.
    pub level: f32,
    /// Multiplies the depth of a vibrato.
    pub vibrato: f32,
    /// Multiplies its rate.
    pub rate: f32,
    tension: f32,
    jaw: f32,
    tongue: f32,
}

impl Life {
    /// `amount` is zero in speech, where the words already keep a mouth busy.
    pub fn at(seconds: f32, seed: f32, amount: f32) -> Self {
        let effort = wander(seconds, seed);
        Self {
            pitch: amount * (stray(seconds, seed + 11.0) + 0.03 * effort),
            level: amount * 1.3 * effort,
            vibrato: 1.0 + amount * 0.45 * wander(seconds, seed + 23.0),
            rate: 1.0 + amount * 0.16 * wander(1.7 * seconds, seed + 29.0),
            tension: amount * 0.22 * effort,
            jaw: amount * 0.05 * wander(seconds, seed + 37.0),
            tongue: amount * 0.045 * wander(seconds, seed + 41.0),
        }
    }

    /// Add a vibrato that is `semitones` above the note right now. The folds
    /// close harder at the top of each cycle, so it is louder and brighter
    /// there. In 281 notes with vibrato the median singer gained half a dB at
    /// the fundamental and 2 dB between 1 and 2 kHz for each semitone.
    /// Tighter folds alone would weaken the fundamental, so the breath rises
    /// with them.
    pub fn sway(self, semitones: f32) -> Self {
        Self {
            pitch: self.pitch + semitones,
            level: self.level + 1.6 * semitones,
            tension: self.tension + 0.05 * semitones,
            ..self
        }
    }

    pub fn touch(&self, colour: &Colour) -> Colour {
        Colour {
            tension: colour.tension + self.tension,
            jaw: colour.jaw + self.jaw,
            tongue: colour.tongue + self.tongue,
            ..*colour
        }
    }
}

pub fn smooth(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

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
            pitch: amount * (0.07 * wander(seconds, seed + 11.0) + 0.03 * effort),
            level: amount * 1.3 * effort,
            vibrato: 1.0 + amount * 0.45 * wander(seconds, seed + 23.0),
            rate: 1.0 + amount * 0.16 * wander(1.7 * seconds, seed + 29.0),
            tension: amount * 0.22 * effort,
            jaw: amount * 0.10 * wander(seconds, seed + 37.0),
            tongue: amount * 0.09 * wander(seconds, seed + 41.0),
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

//! A voice made of measured movements and a glottal source. Each voice file
//! describes how one speaker moves between sounds, measured while they read
//! aloud, and performs any words on any melody. Choosing movements uses
//! decision trees and a shortest path. The sound is computed cycle by cycle.
//! There is no neural network and no recorded waveform in the program.
//!
//! [`Voice`] knows one person. [`Voice::perform`] turns sounds into a
//! [`Performance`] whose timing can still change. [`Palette::mix`] turns a
//! mouth [`Shape`] and a [`Colour`] into a [`Posture`], and a [`Throat`]
//! makes that audible within a hundredth of a second.

mod bank;
mod choose;
mod colour;
mod context;
mod ear;
mod ending;
mod forest;
mod glottis;
mod life;
pub mod live;
mod mood;
mod motion;
mod note;
#[cfg(test)]
mod tests;
mod throat;
mod words;

#[cfg(feature = "voices")]
use std::sync::OnceLock;

pub use bank::{band_hz, Shape, AIR, AIR_HZ, BANDS};
pub use colour::{Colour, Palette};
pub use context::Sound;
pub use ear::{Ear, LAG};
pub use life::Life;
pub use mood::Mood;
pub use motion::{between, Slot, HOP};
pub use note::{Effort, Moment};
pub use throat::{Posture, Throat, LATENCY};
pub use words::{check, transcribe};

use bank::Bank;
use choose::Choice;

/// Samples per second in and out of the voice.
pub const SAMPLE_RATE: u32 = 24_000;

/// Read a piecewise linear curve. Its ends extend as constants.
fn interpolate(x: f32, points: &[(f32, f32)]) -> f32 {
    let i = points.partition_point(|&(at, _)| at <= x);
    match (i.checked_sub(1).map(|i| points[i]), points.get(i)) {
        (Some((a, u)), Some(&(b, v))) => u + (v - u) * (x - a) / (b - a),
        (Some((_, u)), None) => u,
        (None, Some(&(_, v))) => v,
        (None, None) => 0.0,
    }
}

/// One person's way of moving, ready to say anything.
pub struct Voice(Bank);

impl Voice {
    pub const NAMES: [&'static str; 2] = ["ada", "byron"];

    /// A built-in voice, decoded on first use.
    #[cfg(feature = "voices")]
    pub fn named(name: &str) -> Result<&'static Self, String> {
        static ADA: OnceLock<Result<Voice, String>> = OnceLock::new();
        static BYRON: OnceLock<Result<Voice, String>> = OnceLock::new();
        let (slot, bytes): (_, &[u8]) = match name {
            "ada" => (&ADA, include_bytes!("../voices/ada.voice")),
            "byron" => (&BYRON, include_bytes!("../voices/byron.voice")),
            _ => return Err(format!("unknown voice {name:?}. Choose ada or byron.")),
        };
        slot.get_or_init(|| Self::read(bytes))
            .as_ref()
            .map_err(Clone::clone)
    }

    pub fn read(bytes: &[u8]) -> Result<Self, String> {
        Bank::read(bytes).map(Self)
    }

    /// The middle of the speaking range, in Hz.
    pub fn register(&self) -> f32 {
        self.0.register.exp2()
    }

    /// Look up an ARPABET name in lower case. “pau” is silence.
    pub fn sound(&self, name: &str) -> Option<u8> {
        self.0.symbol(name)
    }

    /// Choose movements for a phrase. Start and end it with silence.
    pub fn perform(&self, sounds: &[Sound]) -> Performance<'_> {
        let mut sounds = sounds.to_vec();
        // “Here” is written with either vowel. The voices know one.
        if let (Some(long), Some(short), Some(r)) =
            (self.sound("iy"), self.sound("ih"), self.sound("r"))
        {
            for i in 1..sounds.len() {
                if sounds[i].symbol == r
                    && sounds[i - 1].symbol == long
                    && sounds[i - 1].word == sounds[i].word
                {
                    sounds[i - 1].symbol = short;
                }
            }
        }
        Performance {
            bank: &self.0,
            choice: choose::choose(&self.0, &sounds),
        }
    }
}

/// Chosen movements, before they are placed on a clock.
pub struct Performance<'a> {
    bank: &'a Bank,
    choice: Choice,
}

impl Performance<'_> {
    /// How long this speaker would take over a sound.
    pub fn seconds(&self, sound: usize) -> f64 {
        choose::seconds(choose::natural_frames(self.bank, &self.choice, sound))
    }

    /// Mouth shapes at every [`HOP`] samples, with the natural pitch of the
    /// phrase in octaves above the register.
    pub fn trace(&self, slots: &[Slot], samples: usize) -> Vec<Shape> {
        let mut shapes = motion::trace(self.bank, &self.choice, slots, samples);
        let melody = motion::intonation(&self.choice, slots, &shapes);
        for (shape, (pitch, push)) in shapes.iter_mut().zip(melody) {
            shape.pitch = pitch;
            shape.push = push;
        }
        motion::feel(&self.choice, slots, &mut shapes);
        shapes
    }
}

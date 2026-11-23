//! How a sound plays its notes: `voices(mode, glide:, legato_glide:,
//! unison:, detune:, spread:)`.
//!
//! The stage sits in a synth's per-note part. The voice pool reads its
//! settings when it is built, and the stage itself passes its input through.
//!
//! - `mode` is `"poly"`, `"mono"` or `"legato"`. A poly sound plays every
//!   note on a voice of its own. A mono sound plays one note at a time: a
//!   new note cuts the one before it and starts the envelope again. A legato
//!   sound plays one note at a time too, but a note that starts while the
//!   one before it is still held takes over its voice: the pitch moves and
//!   the envelope carries on.
//! - `glide` is the time the pitch takes to slide from the last note played
//!   to a new one. `legato_glide: true` slides only when the notes overlap.
//! - `unison` plays each note as that many copies (1 to 8), `detune` cents
//!   apart at the outermost copies each way, and `spread` places them across
//!   the stereo field, from 0 (all in the middle) to 1 (the outermost copies
//!   at the sides).

use super::graph::{downcastable, ProcessContext, Processor};

/// How a sound shares its notes among its voices.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum VoiceMode {
    #[default]
    Poly,
    Mono,
    Legato,
}

impl VoiceMode {
    pub fn from_name(name: &str) -> Option<Self> {
        match name.to_lowercase().as_str() {
            "poly" => Some(Self::Poly),
            "mono" => Some(Self::Mono),
            "legato" => Some(Self::Legato),
            _ => None,
        }
    }

    /// Whether the sound plays one note at a time.
    pub fn is_mono(self) -> bool {
        self != Self::Poly
    }
}

/// The most copies unison plays of a note.
pub const MAX_UNISON: usize = 8;

/// The settings of a `voices(...)` stage.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Voicing {
    pub mode: VoiceMode,
    /// The time the pitch takes to slide to a new note, in seconds.
    pub glide: f64,
    /// True when the pitch slides only to a note that starts while another
    /// is held.
    pub legato_glide: bool,
    /// How many copies of each note play, from 1 to [`MAX_UNISON`].
    pub unison: usize,
    /// How far the outermost copies are from the note each way, in cents.
    pub detune: f64,
    /// How far the outermost copies are from the middle of the stereo field,
    /// from 0 to 1.
    pub spread: f64,
}

impl Default for Voicing {
    fn default() -> Self {
        Self { mode: VoiceMode::Poly, glide: 0.0, legato_glide: false, unison: 1, detune: 0.0, spread: 0.0 }
    }
}

impl Voicing {
    /// Where copy `i` of the unison stack sits, from -1 (the lowest pitch, on
    /// the left) to 1 (the highest, on the right). The copies are evenly
    /// spaced. One copy sits in the middle.
    pub fn position(&self, i: usize) -> f64 {
        let n = self.unison.max(1);
        if n == 1 {
            0.0
        } else {
            2.0 * i as f64 / (n - 1) as f64 - 1.0
        }
    }

    /// How far copy `i` is from the note, in cents.
    pub fn cents(&self, i: usize) -> f64 {
        self.detune * self.position(i)
    }

    /// Where copy `i` sits in the stereo field, from -1 to 1.
    pub fn pan(&self, i: usize) -> f64 {
        self.spread * self.position(i)
    }

    /// The gain of each copy. Detuned copies add in power, so `1 / √n` keeps
    /// the stack as loud as one copy alone.
    pub fn copy_gain(&self) -> f32 {
        1.0 / (self.unison.max(1) as f32).sqrt()
    }
}

/// The `voices(...)` stage. See the module documentation.
pub struct Voices {
    voicing: Voicing,
}

impl Voices {
    pub fn new(voicing: Voicing) -> Self {
        Self { voicing }
    }

    pub fn voicing(&self) -> Voicing {
        self.voicing
    }
}

impl Processor for Voices {
    downcastable!();

    fn process(&mut self, _ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
        let input = inputs.last().copied().unwrap_or(&[]);
        for (i, out) in output.iter_mut().enumerate() {
            *out = input.get(i).copied().unwrap_or(0.0);
        }
    }

    fn set_param(&mut self, _name: &str, _value: f32) {}

    fn reset(&mut self) {}

    fn debug_name(&self) -> &'static str {
        "Voices"
    }

    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        Some(Box::new(Voices::new(self.voicing)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_copies_are_evenly_spaced_from_the_lowest_on_the_left_to_the_highest_on_the_right() {
        let v = Voicing { unison: 3, detune: 20.0, spread: 0.5, ..Voicing::default() };
        assert_eq!([v.cents(0), v.cents(1), v.cents(2)], [-20.0, 0.0, 20.0]);
        assert_eq!([v.pan(0), v.pan(1), v.pan(2)], [-0.5, 0.0, 0.5]);
        let one = Voicing { unison: 1, detune: 20.0, spread: 1.0, ..Voicing::default() };
        assert_eq!((one.cents(0), one.pan(0)), (0.0, 0.0));
    }
}

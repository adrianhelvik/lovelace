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
//! - `drift` lets each copy wander slowly off its tuning, by that many cents
//!   rms, the way a player's pitch never holds still. Unlike `detune`, which
//!   is fixed, the wander is slow random noise, and each copy wanders on its
//!   own. It works on one copy too. A note wanders the same way in every
//!   render, because its noise is seeded by where the note starts.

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

/// The most a copy can drift, in cents rms. Past a quarter tone the sound is
/// out of tune, not alive.
pub const MAX_DRIFT_CENTS: f64 = 50.0;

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
    /// How far each copy wanders from its tuning over time, in cents rms.
    pub drift: f64,
}

impl Default for Voicing {
    fn default() -> Self {
        Self { mode: VoiceMode::Poly, glide: 0.0, legato_glide: false, unison: 1, detune: 0.0, spread: 0.0, drift: 0.0 }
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

/// The seed of copy `copy` of a note that starts at song sample `start` on
/// `pitch`. The same note always gets the same seed, whichever voice plays it.
pub fn drift_seed(start: u64, pitch: u8, copy: usize) -> u64 {
    mix64(mix64(start ^ ((pitch as u64) << 56)) ^ (copy as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15))
}

/// How far a copy with `seed` has wandered `seconds` into its note, in units
/// of its rms: multiply by `drift` for cents. The wander is two layers of
/// smooth random noise, a slow one and one about three times faster at half
/// the size. Most of its movement is below 2 Hz, as measured in held sung
/// notes, which drift by about 5 cents rms below 1 Hz (Cook 1995). It depends
/// only on `seed` and `seconds`, so it runs the same in every render.
pub fn drift_at(seed: u64, seconds: f64) -> f64 {
    const SLOW_HZ: f64 = 0.6;
    const FAST_HZ: f64 = 1.7;
    // Scales the sum to an rms of 1. See the test that measures it.
    const NORMALIZE: f64 = 1.80;
    (smooth_noise(seed, seconds * SLOW_HZ) + 0.5 * smooth_noise(mix64(seed ^ 0xD1B5_4A32_D192_ED03), seconds * FAST_HZ)) * NORMALIZE
}

/// Random values from -1 to 1 at whole `x`, joined by smoothstep curves.
fn smooth_noise(seed: u64, x: f64) -> f64 {
    let knot = x.floor();
    let t = x - knot;
    let at = |k: f64| (mix64(seed ^ (k as i64 as u64).wrapping_mul(0xBF58_476D_1CE4_E5B9)) >> 11) as f64 / (1u64 << 53) as f64 * 2.0 - 1.0;
    let (a, b) = (at(knot), at(knot + 1.0));
    a + (b - a) * t * t * (3.0 - 2.0 * t)
}

/// The splitmix64 finaliser: spreads every input bit over the output.
fn mix64(mut z: u64) -> u64 {
    z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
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

    #[test]
    fn a_drift_is_the_same_in_every_render_and_differs_between_copies() {
        let seed = drift_seed(44_100, 60, 0);
        assert_eq!(drift_at(seed, 1.25), drift_at(drift_seed(44_100, 60, 0), 1.25));
        assert_ne!(drift_at(seed, 1.25), drift_at(drift_seed(44_100, 60, 1), 1.25));
        assert_ne!(drift_at(seed, 1.25), drift_at(drift_seed(88_200, 60, 0), 1.25));
    }

    #[test]
    fn a_drift_has_an_rms_of_one_and_moves_slowly() {
        let (mut sum, mut count, mut fastest) = (0.0, 0.0, 0.0f64);
        for copy in 0..64 {
            let seed = drift_seed(copy * 1000, 60, copy as usize);
            let mut last = drift_at(seed, 0.0);
            for step in 1..2000 {
                let value = drift_at(seed, step as f64 * 0.01);
                sum += value * value;
                count += 1.0;
                fastest = fastest.max((value - last).abs() / 0.01);
                last = value;
            }
        }
        let rms = (sum / count).sqrt();
        assert!((rms - 1.0).abs() < 0.1, "rms {rms}");
        // Never faster than a few rms per second: a wander, not a wobble.
        assert!(fastest < 8.0, "fastest {fastest} rms per second");
    }
}

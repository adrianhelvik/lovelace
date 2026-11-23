//! A sound's LFO: `modulate(rate, shape, pitch:, cutoff:, level:,
//! retrigger:)`.
//!
//! The stage sits in a synth's chain. In the per-note part, the synth voice
//! reads its settings and runs the LFO for each note: it moves the
//! oscillator's pitch, the cutoff of every filter in the chain, and the
//! note's level. The stage itself then passes its input through.
//!
//! In the part that runs on the sum of the notes, on a track, a bus or the
//! master, there is no note to retune, so only `level` moves. The LFO there
//! runs free with the song.
//!
//! The LFO keeps no running state. Its phase follows from the note's age, or
//! from the song's position when it runs free. A new mixer of the same song
//! therefore plays on from the same phase.

use super::graph::{downcastable, state_source, ProcessContext, Processor};
use super::modulation::LfoShape;

/// How fast an LFO runs: a rate in Hz, or one cycle per a number of beats
/// of the song's tempo.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum LfoRate {
    Hertz(f64),
    Beats(f64),
}

impl LfoRate {
    /// The rate in Hz at `tempo` beats per minute.
    pub fn hz(self, tempo: f64) -> f64 {
        match self {
            LfoRate::Hertz(hz) => hz,
            LfoRate::Beats(beats) => tempo.max(1.0) / 60.0 / beats.max(1e-4),
        }
    }
}

/// The settings of one LFO in a sound.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SoundLfo {
    pub rate: LfoRate,
    pub shape: LfoShape,
    /// How far the pitch swings each way, in semitones.
    pub pitch: f64,
    /// How far the cutoff swings each way, in octaves.
    pub cutoff: f64,
    /// How deep the level dips, from 0 (no dip) to 1 (down to silence).
    pub level: f64,
    /// True when every note starts the LFO from the start of its cycle. False
    /// when the LFO runs free with the song, so all notes share its phase.
    pub retrigger: bool,
}

impl SoundLfo {
    /// The LFO's value, from -1 to 1, `cycles` cycles after its start. Every
    /// shape starts at 0 and rises, except the square, which starts high.
    pub fn value_at(&self, cycles: f64) -> f64 {
        let p = cycles.rem_euclid(1.0);
        match self.shape {
            LfoShape::Sine => (p * std::f64::consts::TAU).sin(),
            LfoShape::Triangle => {
                if p < 0.25 {
                    4.0 * p
                } else if p < 0.75 {
                    2.0 - 4.0 * p
                } else {
                    4.0 * p - 4.0
                }
            }
            LfoShape::Saw => 2.0 * (p + 0.5).rem_euclid(1.0) - 1.0,
            LfoShape::Square => if p < 0.5 { 1.0 } else { -1.0 },
            // Sample-and-hold: one value per cycle, the same for the same
            // cycle on every run.
            LfoShape::Random => {
                let mut x = (cycles.floor() as i64 as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0xD1B5_4A32_D192_ED03;
                x ^= x >> 31;
                x = x.wrapping_mul(0xBF58_476D_1CE4_E5B9);
                x ^= x >> 29;
                (x >> 11) as f64 / (1u64 << 53) as f64 * 2.0 - 1.0
            }
        }
    }

    /// Cycles since the LFO's start for a note `age` samples old at song
    /// position `time` (in samples).
    pub fn cycles(&self, age: u64, time: u64, sample_rate: f64, tempo: f64) -> f64 {
        let clock = if self.retrigger { age } else { time };
        clock as f64 * self.rate.hz(tempo) / sample_rate.max(1.0)
    }

    /// The gain `level` gives at LFO value `value`: 1 at the top of the
    /// cycle, `1 - level` at the bottom.
    pub fn gain(&self, value: f64) -> f64 {
        1.0 - self.level * (1.0 - value) * 0.5
    }

    /// Whether the LFO moves the pitch or the cutoff, which only a note has.
    pub fn moves_a_note(&self) -> bool {
        self.pitch != 0.0 || self.cutoff != 0.0
    }
}

/// The `modulate(...)` stage. See the module documentation.
pub struct Modulate {
    lfo: SoundLfo,
    /// True when a synth voice runs this stage's LFO. The stage then passes
    /// its input through.
    in_voice: bool,
}

impl Modulate {
    pub fn new(lfo: SoundLfo) -> Self {
        Self { lfo, in_voice: false }
    }

    pub fn lfo(&self) -> SoundLfo {
        self.lfo
    }
}

impl Processor for Modulate {
    downcastable!();

    fn copy_state_from(&mut self, other: &dyn Processor) -> bool {
        // The phase follows from the song's position. There is nothing to copy.
        state_source::<Self>(other).is_some()
    }

    fn process(&mut self, ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
        let input = inputs.last().copied().unwrap_or(&[]);
        if self.in_voice || self.lfo.level == 0.0 {
            for (i, out) in output.iter_mut().enumerate() {
                *out = input.get(i).copied().unwrap_or(0.0);
            }
            return;
        }
        let channels = ctx.channels.max(1);
        for (frame, outs) in output.chunks_mut(channels).enumerate() {
            // Away from a note, the LFO runs with the song.
            let time = ctx.time_samples + frame as u64;
            let cycles = time as f64 * self.lfo.rate.hz(ctx.tempo) / ctx.sample_rate.max(1.0);
            let gain = self.lfo.gain(self.lfo.value_at(cycles)) as f32;
            for (ch, out) in outs.iter_mut().enumerate() {
                *out = input.get(frame * channels + ch).copied().unwrap_or(0.0) * gain;
            }
        }
    }

    fn set_param(&mut self, name: &str, value: f32) {
        if name == "in_voice" {
            self.in_voice = value != 0.0;
        }
    }

    fn reset(&mut self) {}

    fn debug_name(&self) -> &'static str {
        "Modulate"
    }

    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        Some(Box::new(Modulate::new(self.lfo)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lfo(shape: LfoShape) -> SoundLfo {
        SoundLfo { rate: LfoRate::Hertz(1.0), shape, pitch: 0.0, cutoff: 0.0, level: 0.0, retrigger: true }
    }

    #[test]
    fn every_shape_spans_minus_one_to_one_and_starts_at_its_rest() {
        for shape in [LfoShape::Sine, LfoShape::Triangle, LfoShape::Saw, LfoShape::Square] {
            let l = lfo(shape);
            let values: Vec<f64> = (0..1000).map(|i| l.value_at(i as f64 / 1000.0)).collect();
            let (lo, hi) = values.iter().fold((f64::MAX, f64::MIN), |(lo, hi), v| (lo.min(*v), hi.max(*v)));
            assert!(lo <= -0.99 && hi >= 0.99, "{shape:?} spans {lo}..{hi}");
            let start = if shape == LfoShape::Square { 1.0 } else { 0.0 };
            assert!((values[0] - start).abs() < 1e-9, "{shape:?} starts at {}", values[0]);
        }
    }

    #[test]
    fn a_rate_in_beats_follows_the_tempo() {
        // One cycle per eighth note at 120 BPM is 4 Hz.
        assert!((LfoRate::Beats(0.5).hz(120.0) - 4.0).abs() < 1e-9);
        assert!((LfoRate::Hertz(5.0).hz(90.0) - 5.0).abs() < 1e-9);
    }

    #[test]
    fn the_level_dips_by_its_depth() {
        let l = SoundLfo { level: 0.5, ..lfo(LfoShape::Sine) };
        assert!((l.gain(1.0) - 1.0).abs() < 1e-12);
        assert!((l.gain(-1.0) - 0.5).abs() < 1e-12);
    }
}

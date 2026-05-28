//! Pattern evaluation for musical sequences.
//!
//! Implements lazy evaluation of patterns, handling sequential and
//! parallel composition, transforms, and streaming event generation.

use crate::vm::value::{PatternValue, PatternEvent as VmPatternEvent, DurationRepr, Value};

/// A scheduled pattern event for output.
#[derive(Debug, Clone)]
pub struct PatternEvent {
    /// Time offset in beats from pattern start.
    pub time_beats: f64,
    /// Duration in beats.
    pub duration_beats: f64,
    /// Event kind.
    pub kind: EventKind,
}

/// The kind of pattern event.
#[derive(Debug, Clone)]
pub enum EventKind {
    /// A note with pitch and velocity.
    Note {
        pitch: u8,
        velocity: f64,
    },
    /// A chord (multiple pitches).
    Chord {
        pitches: Vec<u8>,
        velocity: f64,
    },
    /// A rest (silence).
    Rest,
}

/// Pattern evaluator that generates events.
pub struct PatternEvaluator {
    /// Sample rate for timing calculations.
    sample_rate: f64,
    /// Current tempo.
    tempo: f64,
    /// Time signature.
    time_sig: (u8, u8),
}

impl PatternEvaluator {
    /// Create a new pattern evaluator.
    pub fn new(sample_rate: f64, tempo: f64) -> Self {
        Self {
            sample_rate,
            tempo,
            time_sig: (4, 4),
        }
    }

    /// Set the tempo.
    pub fn set_tempo(&mut self, tempo: f64) {
        self.tempo = tempo;
    }

    /// Set the time signature.
    pub fn set_time_sig(&mut self, time_sig: (u8, u8)) {
        self.time_sig = time_sig;
    }

    /// Evaluate a pattern and return all events.
    pub fn evaluate(&self, pattern: &PatternValue) -> Vec<PatternEvent> {
        let mut events = Vec::new();

        for vm_event in &pattern.elements {
            match vm_event {
                VmPatternEvent::Note { pitch, duration, velocity, offset, pan: _ } => {
                    let pitch_midi = self.value_to_pitch(pitch);
                    let duration_beats = self.value_to_beats(duration);

                    events.push(PatternEvent {
                        time_beats: *offset,
                        duration_beats,
                        kind: EventKind::Note {
                            pitch: pitch_midi,
                            velocity: *velocity,
                        },
                    });
                }
                VmPatternEvent::Rest { duration, offset } => {
                    let duration_beats = self.value_to_beats(duration);

                    events.push(PatternEvent {
                        time_beats: *offset,
                        duration_beats,
                        kind: EventKind::Rest,
                    });
                }
                VmPatternEvent::Chord { pitches, duration, velocity, offset, pan: _ } => {
                    let pitch_midis: Vec<u8> = pitches
                        .iter()
                        .map(|p| self.value_to_pitch(p))
                        .collect();
                    let duration_beats = self.value_to_beats(duration);

                    events.push(PatternEvent {
                        time_beats: *offset,
                        duration_beats,
                        kind: EventKind::Chord {
                            pitches: pitch_midis,
                            velocity: *velocity,
                        },
                    });
                }
            }
        }

        events
    }

    /// Convert a Value to MIDI pitch.
    fn value_to_pitch(&self, value: &Value) -> u8 {
        match value {
            Value::Pitch { midi, .. } => *midi,
            Value::Int(n) => (*n).clamp(0, 127) as u8,
            Value::Float(f) => (*f).clamp(0.0, 127.0) as u8,
            _ => 60, // Default to middle C
        }
    }

    /// Convert a Value to beats.
    fn value_to_beats(&self, value: &Value) -> f64 {
        match value {
            Value::Duration(repr) => self.duration_to_beats(repr),
            // Musical notation (Tier 2.3): a bare number `:N` is a 1/N note ⇒
            // 4/N beats (`:4` = 1 beat). Matches the VM scheduler. Guard 0.
            Value::Float(f) if *f != 0.0 => 4.0 / *f,
            Value::Int(n) if *n != 0 => 4.0 / *n as f64,
            _ => 1.0, // Default to 1 beat
        }
    }

    /// Convert a duration representation to beats.
    fn duration_to_beats(&self, duration: &DurationRepr) -> f64 {
        match duration {
            DurationRepr::Beats(beats) => *beats,
            DurationRepr::Bars(bars) => {
                let beats_per_bar = self.time_sig.0 as f64 * (4.0 / self.time_sig.1 as f64);
                bars * beats_per_bar
            }
            DurationRepr::Seconds(secs) => secs * self.tempo / 60.0,
            DurationRepr::Milliseconds(ms) => ms / 1000.0 * self.tempo / 60.0,
            DurationRepr::Samples(samples) => {
                let secs = *samples as f64 / self.sample_rate;
                secs * self.tempo / 60.0
            }
        }
    }

    /// Get the total duration of a pattern in beats.
    pub fn pattern_duration(&self, pattern: &PatternValue) -> f64 {
        pattern
            .elements
            .iter()
            .map(|event| {
                let (offset, duration) = match event {
                    VmPatternEvent::Note { offset, duration, .. } => {
                        (*offset, self.value_to_beats(duration))
                    }
                    VmPatternEvent::Rest { offset, duration } => {
                        (*offset, self.value_to_beats(duration))
                    }
                    VmPatternEvent::Chord { offset, duration, .. } => {
                        (*offset, self.value_to_beats(duration))
                    }
                };
                offset + duration
            })
            .fold(0.0, f64::max)
    }

    /// Convert beats to samples.
    pub fn beats_to_samples(&self, beats: f64) -> u64 {
        let seconds = beats * 60.0 / self.tempo;
        (seconds * self.sample_rate) as u64
    }

    /// Convert samples to beats.
    pub fn samples_to_beats(&self, samples: u64) -> f64 {
        let seconds = samples as f64 / self.sample_rate;
        seconds * self.tempo / 60.0
    }
}

/// Convenience functions for creating durations.
pub mod duration {
    use super::DurationRepr;

    /// Whole note (4 beats in 4/4).
    pub fn whole() -> DurationRepr {
        DurationRepr::Beats(4.0)
    }

    /// Half note (2 beats in 4/4).
    pub fn half() -> DurationRepr {
        DurationRepr::Beats(2.0)
    }

    /// Quarter note (1 beat in 4/4).
    pub fn quarter() -> DurationRepr {
        DurationRepr::Beats(1.0)
    }

    /// Eighth note (0.5 beat in 4/4).
    pub fn eighth() -> DurationRepr {
        DurationRepr::Beats(0.5)
    }

    /// Sixteenth note.
    pub fn sixteenth() -> DurationRepr {
        DurationRepr::Beats(0.25)
    }

    /// Dotted duration (1.5x).
    pub fn dotted(dur: DurationRepr) -> DurationRepr {
        match dur {
            DurationRepr::Beats(b) => DurationRepr::Beats(b * 1.5),
            DurationRepr::Bars(b) => DurationRepr::Bars(b * 1.5),
            DurationRepr::Seconds(s) => DurationRepr::Seconds(s * 1.5),
            DurationRepr::Milliseconds(ms) => DurationRepr::Milliseconds(ms * 1.5),
            DurationRepr::Samples(s) => DurationRepr::Samples((s as f64 * 1.5) as u64),
        }
    }

    /// Triplet duration (2/3x).
    pub fn triplet(dur: DurationRepr) -> DurationRepr {
        match dur {
            DurationRepr::Beats(b) => DurationRepr::Beats(b * 2.0 / 3.0),
            DurationRepr::Bars(b) => DurationRepr::Bars(b * 2.0 / 3.0),
            DurationRepr::Seconds(s) => DurationRepr::Seconds(s * 2.0 / 3.0),
            DurationRepr::Milliseconds(ms) => DurationRepr::Milliseconds(ms * 2.0 / 3.0),
            DurationRepr::Samples(s) => DurationRepr::Samples((s as f64 * 2.0 / 3.0) as u64),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_pattern_evaluator_new() {
        let evaluator = PatternEvaluator::new(44100.0, 120.0);
        assert_eq!(evaluator.tempo, 120.0);
    }

    #[test]
    fn test_beats_to_samples() {
        let evaluator = PatternEvaluator::new(44100.0, 120.0);
        // At 120 BPM, 1 beat = 0.5 seconds = 22050 samples
        assert_eq!(evaluator.beats_to_samples(1.0), 22050);
        assert_eq!(evaluator.beats_to_samples(4.0), 88200);
    }

    #[test]
    fn test_duration_to_beats() {
        let evaluator = PatternEvaluator::new(44100.0, 120.0);

        // Direct beats
        assert_eq!(evaluator.duration_to_beats(&DurationRepr::Beats(2.0)), 2.0);

        // Bars to beats (4/4 time: 1 bar = 4 beats)
        assert_eq!(evaluator.duration_to_beats(&DurationRepr::Bars(1.0)), 4.0);

        // Seconds to beats (at 120 BPM: 1 second = 2 beats)
        assert!((evaluator.duration_to_beats(&DurationRepr::Seconds(1.0)) - 2.0).abs() < 0.001);
    }
}

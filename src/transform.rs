//! What a pattern transform does to each note.
//!
//! The runtime plays a score from its pattern values, and the DAW edits it as
//! notes in clips. Both move their notes with the functions here, so
//! `|> reverse` is the same music in a render and on the piano roll.

/// Where a note sits in its pattern, in beats, and how hard it is played.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Moment {
    pub start: f64,
    pub length: f64,
    pub velocity: f64,
}

/// A note that starts late keeps at least this much of its length, in beats.
const SHORTEST: f64 = 1.0 / 16.0;

/// A transform with its arguments read. Lengths are in beats.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Transform {
    /// Move every pitch by this many semitones.
    Transpose(f64),
    /// Mirror every pitch around this one: what went up goes down.
    Invert { around: f64 },
    /// Play the pattern from its end to its beginning.
    Reverse,
    /// Make the pattern this many times as long.
    Stretch(f64),
    /// Scale the velocity.
    Volume(f64),
    /// Move notes at random by up to `time`, and vary the velocity by up to
    /// `velocity`, where 0.1 is 10%.
    Humanize { time: f64, velocity: f64 },
    /// Delay the off-beat eighths. 1 is a full triplet-like quarter beat.
    Swing(f64),
    /// Pull notes toward a grid. A strength of 1 puts them on it.
    Quantize { grid: f64, strength: f64 },
    /// Rise from silence over the first beats.
    FadeIn(f64),
    /// Fall to silence over the last beats.
    FadeOut(f64),
    /// Leave the first beats silent.
    Silence(f64),
}

impl Transform {
    /// The note after the transform. `pattern` is the length of the whole
    /// pattern with its rests. `random` returns numbers from 0 to 1.
    pub fn moment(self, note: Moment, pattern: f64, random: &mut dyn FnMut() -> f64) -> Moment {
        let Moment { start, length, velocity } = note;
        let louder = |scale: f64| Moment { velocity: (velocity * scale).clamp(0.0, 1.0), ..note };
        // A note played late still ends with the phrase, so the next phrase
        // comes in on time.
        let nudged = |start: f64| {
            let start = start.clamp(0.0, (pattern - length.min(SHORTEST)).max(0.0));
            Moment { start, length: length.min(pattern - start), velocity }
        };
        match self {
            Transform::Transpose(_) | Transform::Invert { .. } => note,
            Transform::Reverse => Moment { start: (pattern - start - length).max(0.0), ..note },
            Transform::Stretch(factor) => Moment { start: start * factor, length: length * factor, velocity },
            Transform::Volume(level) => louder(level),
            Transform::Humanize { time, velocity: amount } => {
                let moved = start + (random() * 2.0 - 1.0) * time;
                let scale = 1.0 + (random() * 2.0 - 1.0) * amount;
                Moment { velocity: louder(scale).velocity, ..nudged(moved) }
            }
            Transform::Swing(amount) => {
                let eighth = (start * 2.0).round();
                let on_grid = (start * 2.0 - eighth).abs() < 1e-6;
                if on_grid && (eighth as i64).rem_euclid(2) == 1 {
                    nudged(start + amount.clamp(0.0, 1.0) * 0.25)
                } else {
                    note
                }
            }
            Transform::Quantize { grid, strength } => {
                let snapped = (start / grid).round() * grid;
                nudged(start + (snapped - start) * strength.clamp(0.0, 1.0))
            }
            Transform::FadeIn(beats) if beats > 0.0 => louder((start / beats).clamp(0.0, 1.0)),
            Transform::FadeOut(beats) if beats > 0.0 => louder(((pattern - start) / beats).clamp(0.0, 1.0)),
            Transform::FadeIn(_) | Transform::FadeOut(_) => note,
            Transform::Silence(beats) if start < beats => louder(0.0),
            Transform::Silence(_) => note,
        }
    }

    /// The pitch after the transform, as a MIDI note number.
    pub fn pitch(self, midi: u8) -> u8 {
        let moved = match self {
            Transform::Transpose(semitones) => f64::from(midi) + semitones,
            Transform::Invert { around } => 2.0 * around - f64::from(midi),
            _ => return midi,
        };
        moved.round().clamp(0.0, 127.0) as u8
    }

    /// The length of the pattern after the transform.
    pub fn pattern_length(self, beats: f64) -> f64 {
        match self {
            Transform::Stretch(factor) => beats * factor,
            _ => beats,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const QUIET: fn() -> f64 = || 0.5;

    fn note(start: f64, length: f64) -> Moment {
        Moment { start, length, velocity: 0.8 }
    }

    #[test]
    fn reversing_twice_is_the_original() {
        for n in [note(0.0, 1.0), note(1.0, 0.5), note(3.0, 1.0)] {
            let once = Transform::Reverse.moment(n, 4.0, &mut QUIET.clone());
            assert_eq!(Transform::Reverse.moment(once, 4.0, &mut QUIET.clone()), n);
        }
        assert_eq!(Transform::Reverse.moment(note(0.0, 1.0), 4.0, &mut QUIET.clone()).start, 3.0);
    }

    #[test]
    fn inverting_mirrors_around_the_pitch_that_stays() {
        let invert = Transform::Invert { around: 60.0 };
        assert_eq!([60, 64, 67, 55].map(|p| invert.pitch(p)), [60, 56, 53, 65]);
    }

    #[test]
    fn stretching_keeps_the_rhythm_in_proportion() {
        let double = Transform::Stretch(2.0);
        assert_eq!(double.moment(note(1.5, 0.5), 4.0, &mut QUIET.clone()), note(3.0, 1.0));
        assert_eq!(double.pattern_length(4.0), 8.0);
    }

    #[test]
    fn a_note_played_late_ends_with_its_phrase() {
        let late = [
            (Transform::Humanize { time: 0.2, velocity: 0.0 }, note(3.0, 1.0)),
            (Transform::Swing(1.0), note(3.5, 0.5)),
            (Transform::Quantize { grid: 0.5, strength: 1.0 }, note(3.4, 0.6)),
        ];
        for (transform, last) in late {
            let played = transform.moment(last, 4.0, &mut || 1.0);
            assert!(played.start > last.start, "{transform:?}");
            assert!((played.start + played.length - 4.0).abs() < 1e-12, "{transform:?} ends at {played:?}");
        }
    }

    #[test]
    fn humanizing_stays_inside_its_limits() {
        let loose = Transform::Humanize { time: 0.1, velocity: 0.25 };
        for random in [0.0, 0.3, 1.0] {
            let played = loose.moment(note(2.0, 1.0), 4.0, &mut || random);
            assert!((played.start - 2.0).abs() <= 0.1 + 1e-12);
            assert!((played.velocity / 0.8 - 1.0).abs() <= 0.25 + 1e-12);
        }
    }
}

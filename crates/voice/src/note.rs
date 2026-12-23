//! How a singer spends one breath on a note. A note is struck and let go: it
//! is strongest right after the consonant and eases off from there. The
//! numbers come from 479 notes in 40 songs (Vocadito, CC BY 4.0), lined up by
//! their own loudness.

use crate::life::smooth;
use crate::Colour;

/// Vibrato is there almost from the start, in seconds. In 70 long notes with
/// vibrato half had 60% of its depth within 0.1 s, and three in four within
/// 0.2. A slow growth leaves most notes standing still.
const STRAIGHT: f32 = 0.05;
const GROWTH: f32 = 0.28;

/// The first tenth of a second is this much stronger, in dB.
const STRIKE: f32 = 1.2;
/// From there to the end the push falls by this much, whatever the length.
/// But a quarter of all notes don't fall, and a quarter fall by 4.5 dB or
/// more, so each note has its own way.
const EASE: f32 = 2.4;
const OWN: f32 = 4.0;
/// Halfway through the last note before a breath, a singer starts to let go.
/// In 23 long ones the voice was 2 dB softer at three quarters of the note and
/// 7 dB at seven eighths, and darker. A quarter of them fell by 12 dB there and
/// a quarter by 3.
const EMPTY: f32 = 6.0;
const EMPTY_OWN: f32 = 3.0;
/// A long note also swells or sinks in the middle, by up to this much. Notes
/// of more than 0.6 s travel 4 dB in the median song and 8 in some.
const ARC: f32 = 5.0;

/// A higher note takes a harder push. Singers in 40 songs grew 0.5 dB for
/// each semitone, and ten singers of “Row, row, row your boat” 0.8 dB.
const CLIMB: f32 = 0.65;
/// The easy middle of a singing voice, in semitones above its speech.
const EASY: f32 = 7.0;

/// A place in a note, in seconds.
#[derive(Clone, Copy, Debug)]
pub struct Moment {
    pub since: f32,
    /// Time to the end, when the player knows it.
    pub left: Option<f32>,
    /// The note comes out of a silence.
    pub fresh: bool,
    /// A silence follows, so the breath can run out.
    pub last: bool,
    /// How this singer takes this note, from -1 to 1. A low one is struck and
    /// dropped, and a high one is carried through. No two notes in a song
    /// have quite the same shape, and no two singers.
    pub habit: f32,
    /// How far this note swells in its middle, from -1 to 1.
    pub arc: f32,
}

/// What the body adds at that moment.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Effort {
    /// See [`Colour::force`].
    pub force: f32,
    /// Semitones.
    pub pitch: f32,
    /// Share of the vibrato that has arrived, from 0 to 1.
    pub vibrato: f32,
    pub breath: f32,
}

impl Effort {
    pub fn at(moment: Moment) -> Self {
        let Moment {
            since,
            left,
            fresh,
            last,
            habit,
            arc,
        } = moment;
        let since = since.max(0.0);
        let strike = STRIKE * (1.0 - 0.6 * habit) * (1.0 - smooth((since - 0.05) / 0.14));
        let mut effort = Self {
            force: strike,
            vibrato: smooth((since - STRAIGHT * (1.0 + 0.8 * habit)) / GROWTH),
            ..Self::default()
        };
        if fresh {
            // Air moves before the folds meet.
            let onset = 1.0 - smooth(since / 0.05);
            effort.force -= 4.0 * onset;
            effort.breath += 0.1 * onset;
            effort.pitch -= 0.1 * onset;
        }
        match left {
            Some(left) => {
                let left = left.max(0.0);
                let length = (since + left).max(0.001);
                let ease = EASE - OWN * habit;
                if last {
                    let late = (2.0 * since / length - 1.0).max(0.0);
                    let empty = (EMPTY - EMPTY_OWN * habit) * smooth((length - 0.2) / 0.6);
                    effort.force -= empty * late.powf(1.5);
                    let gone = 1.0 - smooth(left / 0.16);
                    effort.force -= 3.0 * gone;
                    effort.breath += 0.08 * gone;
                }
                effort.force -= ease * smooth(length / 0.3) * (since / length - 0.4);
                let long = smooth((length - 0.5) / 0.7);
                effort.force += ARC * arc * long * (std::f32::consts::PI * since / length).sin();
                effort.vibrato *= 0.3 + 0.7 * smooth(left / 0.28);
            }
            // A player who doesn't know the end keeps something in reserve.
            None => effort.force -= 0.5 * EASE * smooth(since / 1.2),
        }
        effort
    }

    /// Sing a note this many semitones above the speaking register.
    pub fn climb(self, semitones: f32) -> Self {
        let above = (semitones - EASY).clamp(-12.0, 14.0);
        Self {
            force: self.force + CLIMB * above,
            ..self
        }
    }

    /// The breath is fullest at the start of a phrase. `turn` counts its notes
    /// from zero, and `place` runs from 0 to 1 over the phrase.
    pub fn spend(self, turn: usize, place: f32) -> Self {
        Self {
            force: self.force + 1.4 * (-(turn as f32) / 1.3).exp() - 0.6 * place,
            ..self
        }
    }

    pub fn scale(self, amount: f32) -> Self {
        Self {
            force: self.force * amount,
            pitch: self.pitch * amount,
            // Without a gesture the vibrato is simply there.
            vibrato: 1.0 + amount.min(1.0) * (self.vibrato - 1.0),
            breath: self.breath * amount,
        }
    }

    pub fn touch(&self, colour: &Colour) -> Colour {
        Colour {
            force: colour.force + self.force,
            breath: (colour.breath + self.breath * (1.0 - colour.breath)).max(0.0),
            ..*colour
        }
    }
}

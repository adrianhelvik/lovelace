//! How a singer spends one breath on a note. Effort rises into the note and
//! drains away before it ends, and the loudness, the closure of the folds,
//! the jaw and the vibrato all follow it. Pitch alone doesn't make a held
//! note alive.

use crate::life::smooth;
use crate::Colour;

/// Vibrato waits for the note to settle, then grows, in seconds.
const STRAIGHT: f32 = 0.28;
const GROWTH: f32 = 0.75;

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
}

/// What the body adds at that moment.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Effort {
    /// dB.
    pub level: f32,
    /// Semitones.
    pub pitch: f32,
    /// Share of the vibrato that has arrived, from 0 to 1.
    pub vibrato: f32,
    pub tension: f32,
    pub breath: f32,
    pub jaw: f32,
}

impl Effort {
    pub fn at(moment: Moment) -> Self {
        let Moment {
            since,
            left,
            fresh,
            last,
        } = moment;
        let since = since.max(0.0);
        // A player who doesn't know the end leans in and stays there.
        let (swell, long) = match left {
            Some(left) => {
                let length = since + left.max(0.0);
                let u = since / length.max(0.001);
                (
                    smooth(u / 0.45) * smooth((1.0 - u) / 0.6),
                    smooth((length - 0.35) / 0.9),
                )
            }
            None => (smooth(since / 0.9), smooth(since / 0.5)),
        };
        let mut effort = Self {
            level: long * (4.2 * swell - 1.8),
            tension: long * (0.34 * swell - 0.14),
            breath: long * 0.05 * (1.0 - swell),
            jaw: long * 0.14 * (swell - 0.3),
            vibrato: smooth((since - STRAIGHT) / GROWTH),
            pitch: 0.0,
        };
        if fresh {
            // Air moves before the folds meet.
            let onset = 1.0 - smooth(since / 0.11);
            effort.level -= 5.0 * onset;
            effort.breath += 0.16 * onset;
            effort.tension -= 0.2 * onset;
            effort.pitch -= 0.35 * onset;
        }
        if let Some(left) = left {
            let length = since + left;
            effort.vibrato *= 0.3 + 0.7 * smooth(left / 0.28);
            if last {
                let fall = (0.36 * length).clamp(0.06, 0.55);
                let gone = 1.0 - smooth(left / fall);
                effort.level -= 5.5 * gone;
                effort.breath += 0.2 * gone;
                effort.tension -= 0.3 * gone;
                effort.pitch -= 0.25 * (1.0 - smooth(left / 0.1));
            }
        }
        effort
    }

    pub fn scale(self, amount: f32) -> Self {
        Self {
            level: self.level * amount,
            pitch: self.pitch * amount,
            // Without a gesture the vibrato is simply there.
            vibrato: 1.0 + amount.min(1.0) * (self.vibrato - 1.0),
            tension: self.tension * amount,
            breath: self.breath * amount,
            jaw: self.jaw * amount,
        }
    }

    pub fn touch(&self, colour: &Colour) -> Colour {
        Colour {
            tension: colour.tension + self.tension,
            breath: (colour.breath + self.breath * (1.0 - colour.breath)).max(0.0),
            jaw: colour.jaw + self.jaw,
            ..*colour
        }
    }
}

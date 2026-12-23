//! What a speaker feels changes the whole body at once, and for longer than
//! a word. The sizes come from 28 actors who said the same twelve sentences
//! in six ways (CREMA-D), each against their own neutral reading.
//!
//! The median actor is a poor teacher. From the voice alone a crowd named the
//! intended feeling in 24% (sad) to 55% (angry) of the votes. So the numbers
//! lean on the performances that most listeners did recognise. They push
//! harder and climb higher, and they don't fall away towards the end.
//!
//! A direction such as `[softly]` or `[a little angry, slowly]` in a text
//! sets the mood of the words after it, until the next one.

/// The state of a speaker, against an ordinary reading. The default changes
/// nothing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mood {
    /// How hard the lungs push, in dB. See [`Colour::force`](crate::Colour::force).
    pub force: f32,
    /// Pitch of the whole phrase, in semitones. A written note ignores it.
    pub height: f32,
    /// Scale of the melody. Zero is a monotone.
    pub reach: f32,
    /// How much the melody climbs from the start of a sentence to its end, in
    /// semitones. A plain reading falls.
    pub build: f32,
    /// Speed. A written length ignores it.
    pub pace: f32,
    /// Air through the folds, from 0 to a whisper at 1.
    pub breath: f32,
}

impl Default for Mood {
    fn default() -> Self {
        Self {
            force: 0.0,
            height: 0.0,
            reach: 1.0,
            build: 0.0,
            pace: 1.0,
            breath: 0.0,
        }
    }
}

/// Names, then force, height, reach, build, pace and breath.
type Direction = (&'static [&'static str], [f32; 6]);

const DIRECTIONS: [Direction; 15] = [
    (&["plainly", "plain", "neutral", "normal", "normally"], [0.0, 0.0, 1.0, 0.0, 1.0, 0.0]),
    // Fear is high and narrow. Joy is high too, but wide, and it builds. Without
    // that difference nobody can tell them apart.
    (&["angry", "angrily", "furious"], [13.0, 6.5, 0.8, 3.0, 1.2, 0.0]),
    (&["happy", "happily", "excited", "excitedly", "cheerful"], [8.0, 5.8, 1.7, 7.0, 1.12, 0.0]),
    (&["afraid", "scared", "anxious", "worried"], [7.5, 6.5, 0.7, 4.0, 1.04, 0.05]),
    (&["sad", "sadly"], [-4.5, 0.4, 1.35, 4.0, 0.92, 0.05]),
    (&["disgusted"], [1.0, 0.3, 1.03, -0.5, 0.87, 0.0]),
    // Up and down the same line of effort. Above an ordinary voice the actors'
    // pitch rose by 0.44 semitones for each dB. Below it hardly moved.
    (&["loudly", "loud"], [7.0, 3.1, 1.0, 0.0, 1.0, 0.0]),
    (&["shouting", "shouted", "yelling"], [14.0, 6.2, 0.85, 2.0, 1.0, 0.0]),
    (&["softly", "soft", "quietly", "quiet"], [-7.0, -0.3, 0.95, 0.0, 0.97, 0.05]),
    (&["gently", "gentle", "tenderly", "tender", "warmly"], [-5.0, -0.3, 1.0, 0.0, 0.93, 0.1]),
    // One thing at a time.
    (&["whispering", "whispered", "whisper"], [-3.0, 0.0, 1.0, 0.0, 0.92, 1.0]),
    (&["breathy", "breathless", "breathlessly"], [-2.0, 0.0, 1.0, 0.0, 1.0, 0.3]),
    (&["slowly", "slow"], [0.0, 0.0, 1.0, 0.0, 0.8, 0.0]),
    (&["quickly", "quick", "fast", "hurried"], [0.0, 0.0, 1.0, 0.0, 1.25, 0.0]),
    (&["flatly", "flat", "coldly", "cold"], [0.0, 0.0, 0.4, 0.0, 1.0, 0.0]),
];

/// A sentence with an exclamation mark, against the plain sentences of the
/// same 17 readers of LibriTTS. They do less than an actor.
pub const EXCLAIMED: Mood = Mood {
    force: 1.5,
    height: 0.9,
    reach: 1.1,
    build: 0.0,
    pace: 1.0,
    breath: 0.0,
};

/// Words that say how much, before a direction.
const AMOUNTS: [(&str, f32); 6] = [
    ("a little ", 0.5),
    ("a bit ", 0.5),
    ("slightly ", 0.5),
    ("rather ", 0.75),
    ("very ", 1.5),
    ("extremely ", 2.0),
];

impl Mood {
    /// Read a direction, such as `softly` or `very angry, slowly`. Several of
    /// them add up.
    ///
    /// ```
    /// use lovelace_voice::Mood;
    ///
    /// let angry = Mood::read("angry").unwrap();
    /// assert!(Mood::read("very angry").unwrap().force > angry.force);
    /// assert!(Mood::read("agnry").unwrap_err().contains("angry"));
    /// ```
    pub fn read(directions: &str) -> Result<Self, String> {
        let written = directions.to_lowercase();
        let mut mood = Self::default();
        for part in written.split([',', ';']).flat_map(|part| part.split(" and ")) {
            let part = part.trim();
            let (name, amount) = AMOUNTS
                .iter()
                .find_map(|(word, amount)| Some((part.strip_prefix(word)?.trim(), *amount)))
                .unwrap_or((part, 1.0));
            let Some((_, [force, height, reach, build, pace, breath])) =
                DIRECTIONS.iter().find(|(names, _)| names.contains(&name))
            else {
                let known: Vec<_> = DIRECTIONS.iter().map(|(names, _)| names[0]).collect();
                return Err(format!(
                    "doesn't know the direction [{part}]. Try {}.",
                    known.join(", ")
                ));
            };
            mood = mood.and(Self {
                force: amount * force,
                height: amount * height,
                reach: reach.powf(amount),
                build: amount * build,
                pace: pace.powf(amount),
                breath: amount * breath,
            });
        }
        Ok(mood)
    }

    /// Both at once, as far as a body goes.
    pub fn and(self, other: Self) -> Self {
        Self {
            force: (self.force + other.force).clamp(-14.0, 18.0),
            height: (self.height + other.height).clamp(-6.0, 9.0),
            reach: self.reach * other.reach,
            build: self.build + other.build,
            pace: self.pace * other.pace,
            breath: (self.breath + other.breath).clamp(0.0, 1.0),
        }
    }
}

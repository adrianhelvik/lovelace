//! How a phrase ends. The two speakers read long statements, 1,132 each, and
//! never a question or a one-word answer. These rules come from about 60
//! readers of LibriTTS, who asked 342 questions and made 277 statements of
//! one to six words.
//!
//! “Is it raining?” climbs at the end and so does “Tomorrow?”. “Where is it
//! raining?” falls like a statement. A short statement falls further than
//! the end of a long one, and a word on its own takes its time.

use std::ops::Range;

use super::bank::Bank;
use super::context::{class, Class};
use super::life::smooth;
use super::Sound;

/// The accented word of a question waits this low, in octaves around the
/// middle of the phrase, and the last sound ends this high.
const LOW: f32 = -1.4 / 12.0;
const HIGH: f32 = 4.9 / 12.0;
/// Seconds before the end where the climb starts and where it arrives.
const START: f32 = 0.29;
const ARRIVE: f32 = 0.04;
/// A short word keeps this share of its length for the low part.
const WAIT: f32 = 0.35;

/// A statement drops from here to there between its accent and its end.
const TOP: f32 = 2.2 / 12.0;
const BOTTOM: f32 = -4.8 / 12.0;
/// The trees know phrases of this many syllables. Below the first number
/// they have only guessed.
const SHORT: f32 = 4.0;
const LONG: f32 = 9.0;

/// How much longer a phrase of a single syllable lasts. People held theirs
/// for 0.31 s and the trees for 0.19.
pub const ALONE: f32 = 1.5;

/// The end of a phrase, from its last accent.
#[derive(Clone, Debug, PartialEq)]
pub struct Ending {
    pub phrase: Range<usize>,
    pub accent: usize,
    pub climbs: bool,
    /// Share of this rule against what the trees expect.
    pub weight: f32,
    /// The phrase has a single syllable.
    pub alone: bool,
}

impl Ending {
    /// Pitch in octaves around the middle of the phrase, this many seconds
    /// before its end. The accent was `length` seconds before it.
    pub fn pitch(&self, left: f32, length: f32) -> f32 {
        if self.climbs {
            let start = START.min((1.0 - WAIT) * length).max(ARRIVE + 0.01);
            LOW + (HIGH - LOW) * smooth((start - left) / (start - ARRIVE))
        } else {
            TOP + (BOTTOM - TOP) * smooth(1.0 - left / length.max(0.01))
        }
    }
}

pub fn endings(bank: &Bank, sounds: &[Sound]) -> Vec<Ending> {
    let kind = |i: usize| class(&bank.names[usize::from(sounds[i].symbol)]);
    let mut endings = Vec::new();
    // Phrases since the last full stop.
    let mut asked_for_a_word = false;
    let mut start = 0;
    while start < sounds.len() {
        let end = (start..sounds.len())
            .find(|&i| kind(i) == Class::Pause)
            .unwrap_or(sounds.len());
        let phrase = start..end;
        start = end + 1;
        if phrase.is_empty() {
            continue;
        }
        asked_for_a_word |= asks_for_a_word(bank, &sounds[phrase.clone()]);
        let mark = sounds[end - 1].punctuation;
        let vowels = || phrase.clone().filter(|&i| kind(i).vowel());
        let accent = vowels()
            .rfind(|&i| sounds[i].stress == 1 && !sounds[i].function)
            .or_else(|| vowels().next_back());
        // After a comma there is more to come.
        let over = matches!(mark, Some('.' | '!' | '?')) || mark.is_none() && start >= sounds.len();
        let climbs = mark == Some('?') && !asked_for_a_word;
        if let (true, Some(accent)) = (over, accent) {
            let syllables = vowels().count() as f32;
            let weight = if climbs {
                1.0
            } else {
                1.0 - smooth((syllables - SHORT) / (LONG - SHORT))
            };
            if sounds[accent].note.is_none() && weight > 0.0 {
                endings.push(Ending {
                    phrase,
                    accent,
                    climbs,
                    weight,
                    alone: syllables < 2.0,
                });
            }
        }
        if matches!(mark, Some('.' | '!' | '?')) {
            asked_for_a_word = false;
        }
    }
    endings
}

/// Does this begin with “who”, “what”, “when”, “where”, “why”, “which” or
/// “how”? A little word like “and” may come first.
fn asks_for_a_word(bank: &Bank, sounds: &[Sound]) -> bool {
    let words = sounds.chunk_by(|a, b| a.word == b.word).map(|word| {
        word.iter()
            .map(|sound| bank.names[usize::from(sound.symbol)].as_str())
            .collect::<Vec<_>>()
    });
    for word in words.take(3) {
        match &word[..] {
            ["w", "ah" | "aa" | "ax", "t", ..]
            | ["w", "eh", "r" | "n", ..]
            | ["w", "ih", "ch" | "n"]
            | ["w", "ay"]
            | ["hh", "uw" | "aw"]
            | ["hh", "uw", "m" | "z" | "l" | "d"]
            | ["hh", "aw", "z" | "d"] => return true,
            ["ae" | "ax" | "ah", "n"]
            | ["ae" | "ax" | "ah", "n", "d"]
            | ["b", "ah" | "ax", "t"]
            | ["s", "ow"]
            | ["dh", "eh", "n"]
            | ["w", "eh", "l"]
            | ["n", "aw"]
            | ["ow"] => {}
            _ => return false,
        }
    }
    false
}

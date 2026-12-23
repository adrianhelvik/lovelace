//! What a sound knows about its place in a phrase. The questions here are
//! the ones the decision trees were grown on. Their order is part of the
//! voice file format.

use super::bank::Bank;
use super::mood::Mood;

/// A sound to perform, before anything is known about its timing.
#[derive(Clone, Debug)]
pub struct Sound {
    pub symbol: u8,
    pub word: usize,
    /// 1 primary, 2 secondary, 0 none. -1 on consonants.
    pub stress: i8,
    /// An unaccented little word, like “the”.
    pub function: bool,
    /// How hard the speaker leans on this vowel, from 0 to 1. A word like
    /// “never” gets half of it, and a word written `*so*` gets it all.
    pub lean: f32,
    pub punctuation: Option<char>,
    pub mood: Mood,
    /// A written note, in octaves from the speaker's register.
    pub note: Option<f32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    Affricate,
    VoicedFricative,
    Fricative,
    Glide,
    Liquid,
    Nasal,
    Pause,
    Stop,
    VoicedStop,
    BackVowel,
    CentralVowel,
    Diphthong,
    FrontVowel,
}

impl Class {
    pub fn vowel(self) -> bool {
        matches!(
            self,
            Self::BackVowel | Self::CentralVowel | Self::Diphthong | Self::FrontVowel
        )
    }

    pub fn sonorant(self) -> bool {
        self.vowel() || matches!(self, Self::Nasal | Self::Liquid | Self::Glide)
    }

    fn number(self) -> f32 {
        // Alphabetical by the short names used in training.
        match self {
            Self::Affricate => 0.0,
            Self::Fricative => 1.0,
            Self::VoicedFricative => 2.0,
            Self::Glide => 3.0,
            Self::Liquid => 4.0,
            Self::Nasal => 5.0,
            Self::Pause => 6.0,
            Self::Stop => 7.0,
            Self::VoicedStop => 8.0,
            Self::BackVowel => 9.0,
            Self::CentralVowel => 10.0,
            Self::Diphthong => 11.0,
            Self::FrontVowel => 12.0,
        }
    }
}

/// Vowels that travel. A singer waits near the start and turns late.
pub fn glides(name: &str) -> bool {
    matches!(name, "ey" | "ay" | "ow" | "aw" | "oy")
}

pub fn class(name: &str) -> Class {
    match name {
        "pau" => Class::Pause,
        "b" | "d" | "g" => Class::VoicedStop,
        "p" | "t" | "k" => Class::Stop,
        "v" | "dh" | "z" | "zh" => Class::VoicedFricative,
        "f" | "th" | "s" | "sh" | "hh" => Class::Fricative,
        "ch" | "jh" => Class::Affricate,
        "m" | "n" | "ng" => Class::Nasal,
        "l" | "r" => Class::Liquid,
        "w" | "y" => Class::Glide,
        "iy" | "ih" | "ey" | "eh" | "ae" => Class::FrontVowel,
        "uw" | "uh" | "ow" | "ao" | "aa" => Class::BackVowel,
        "ay" | "aw" | "oy" => Class::Diphthong,
        _ => Class::CentralVowel,
    }
}

/// Where the mouth closes, as an index in alphabetical order.
pub fn place(name: &str) -> Option<u8> {
    Some(match name {
        "t" | "d" | "n" | "s" | "z" | "l" => 0,
        "th" | "dh" => 1,
        "hh" => 2,
        "b" | "p" | "m" | "f" | "v" | "w" => 3,
        "y" | "iy" => 4,
        "ch" | "jh" | "sh" | "zh" | "r" => 5,
        "k" | "g" | "ng" => 6,
        _ => return None,
    })
}

/// Shared context, for the trees and for choosing between takes.
#[derive(Clone, Debug)]
pub struct Setting {
    pub class: Class,
    pub previous: u8,
    pub next: u8,
    pub stress: u8,
    pub word_start: bool,
    pub word_end: bool,
    pub left: u8,
    pub features: [f32; FEATURES],
}

/// An H between two voiced sounds. It is only breath, and in nine of ten
/// recordings the voice goes on below it.
pub fn sigh(bank: &Bank, symbol: u8, setting: &Setting) -> bool {
    let name = |symbol: u8| bank.names[usize::from(symbol)].as_str();
    name(symbol) == "hh"
        && class(name(setting.previous)).sonorant()
        && class(name(setting.next)).sonorant()
}

/// Features that describe a sound's place, for the shape of its movement.
const PLACES: usize = 37;
/// And the small words around it, which only rhythm and melody listen to.
pub const FEATURES: usize = PLACES + 5;

/// Small words in the order that the trees know them. A speaker slows down in
/// front of “and” and hurries over “of the”.
const SMALL: [&str; 72] = [
    "dh ax", "ax", "t ax", "ah v", "ih z", "ay", "ax n d", "ih n", "y uw", "aa r",
    "f ao r", "dh ae t", "ih t", "w aa z", "w ih dh", "aa n", "hh ae v", "dh ey", "hh iy",
    "b iy", "n aa t", "w iy", "dh ih s", "dh eh r", "m ay", "d uw", "hh ih z", "y ao r",
    "w ah t", "ae n", "t uw", "k ae n", "f r ah m", "ae z", "hh ae z", "ae t", "b ay",
    "m iy", "sh iy", "b ah t", "n ow", "hh er", "ih f", "hh uw", "b ih n", "hh ae d",
    "w er", "dh ae n", "w uh d", "ao r", "w eh n", "w ih l", "s ow", "aw er", "k uh d",
    "d ih d", "dh eh m", "hh ih m", "d ah z", "ih t s", "sh uh d", "w eh r", "ah s",
    "dh iy z", "dh ow z", "m ey", "w ih ch", "dh eh n", "m ah s t", "m ay t", "ae m",
    "hh uw m",
];

/// Which small word this is. 0 is silence and 1 is any other word.
fn small(bank: &Bank, word: &[Sound]) -> f32 {
    let name = |sound: &Sound| bank.names[usize::from(sound.symbol)].as_str();
    match word {
        [only] if name(only) == "pau" => 0.0,
        [first, ..] if first.function => {
            let known = |small: &&str| small.split(' ').eq(word.iter().map(name));
            SMALL.iter().position(|small| known(&small)).map_or(1.0, |i| i as f32 + 2.0)
        }
        _ => 1.0,
    }
}

#[derive(Clone, Default)]
struct Seat {
    before: usize,
    left: usize,
    total: usize,
    fraction: f32,
    accent: bool,
    first_accent: bool,
    last_accent: bool,
    last_phrase: bool,
    question: bool,
    comma: bool,
}

pub fn settings(bank: &Bank, sounds: &[Sound]) -> Vec<Setting> {
    let n = sounds.len();
    let class_at = |i: usize| class(&bank.names[usize::from(sounds[i].symbol)]);
    let classes: Vec<Class> = (0..n).map(class_at).collect();
    let vowel = |i: usize| classes[i].vowel();
    let pause = |i: usize| classes[i] == Class::Pause;
    let silence = bank.symbol("pau").unwrap_or(0);
    let mut seats = vec![Seat::default(); n];
    let mut start = 0;
    while start < n {
        let end = (start..n).find(|&i| pause(i)).unwrap_or(n);
        let nuclei: Vec<usize> = (start..end).filter(|&i| vowel(i)).collect();
        let accents: Vec<usize> = nuclei
            .iter()
            .copied()
            .filter(|&i| sounds[i].stress == 1 && !sounds[i].function)
            .collect();
        let total = nuclei.len().max(1);
        let mark = (start..end).next_back().and_then(|i| sounds[i].punctuation);
        let mut before = 0;
        for i in start..end {
            seats[i] = Seat {
                before,
                left: (total - before).saturating_sub(usize::from(vowel(i))),
                total,
                fraction: if total > 1 {
                    before as f32 / total as f32
                } else {
                    0.5
                },
                accent: accents.contains(&i),
                first_accent: accents.first() == Some(&i),
                last_accent: accents.last() == Some(&i),
                last_phrase: end + 1 >= n,
                question: mark == Some('?'),
                comma: matches!(mark, Some(',' | ';' | ':' | '—')),
            };
            before += usize::from(vowel(i));
        }
        start = end + 1;
    }
    let same = |a: usize, b: usize| sounds[a].word == sounds[b].word;
    let mut words = Vec::new();
    let mut inside = Vec::with_capacity(n);
    for i in 0..n {
        if i == 0 || pause(i) || pause(i - 1) || !same(i - 1, i) {
            let end = (i + 1..n).find(|&k| pause(k) || !same(k, i)).unwrap_or(n);
            words.push(small(bank, &sounds[i..if pause(i) { i + 1 } else { end }]));
        }
        inside.push(words.len() - 1);
    }
    let around = |i: usize, by: isize| {
        let word = inside[i].checked_add_signed(by);
        word.and_then(|word| words.get(word)).copied().unwrap_or(0.0)
    };
    let category = |i: Option<usize>| i.filter(|&i| i < n).map_or(Class::Pause, |i| classes[i]);
    let closes = |i: Option<usize>| {
        i.filter(|&i| i < n)
            .and_then(|i| place(&bank.names[usize::from(sounds[i].symbol)]))
            .map_or(f32::NAN, f32::from)
    };
    let known = |stress: i8| {
        if stress < 0 {
            f32::NAN
        } else {
            f32::from(stress)
        }
    };
    (0..n)
        .map(|i| {
            let sound = &sounds[i];
            let seat = &seats[i];
            let first = (0..=i).rev().take_while(|&k| same(k, i)).last().unwrap_or(i);
            let last = (i..n).take_while(|&k| same(k, i)).last().unwrap_or(i);
            let onset_end = (i..n)
                .find(|&k| vowel(k) || pause(k) || !same(k, i))
                .unwrap_or(n);
            let onset = onset_end < n && vowel(onset_end) && same(onset_end, i);
            let stress = if vowel(i) {
                sound.stress.max(0)
            } else {
                (i + 1..(i + 4).min(n))
                    .find(|&k| vowel(k))
                    .filter(|&k| same(k, i))
                    .map_or(0, |k| sounds[k].stress.max(0))
            };
            let previous = i.checked_sub(1);
            let before = (0..i).rev().find(|&k| vowel(k));
            let after = (i + 1..n).find(|&k| vowel(k));
            let symbol = |k: Option<usize>| k.filter(|&k| k < n).map_or(silence, |k| sounds[k].symbol);
            let word_start = first == i;
            let word_end = last == i;
            let flag = |b: bool| f32::from(u8::from(b));
            let near = |k: Option<usize>| known(k.map_or(-1, |k| sounds[k].stress.max(0)));
            let accents = (0..=i)
                .filter(|&k| vowel(k) && sounds[k].stress == 1 && !sounds[k].function)
                .count();
            Setting {
                class: classes[i],
                previous: symbol(previous),
                next: symbol(Some(i + 1)),
                stress: stress as u8,
                word_start,
                word_end,
                left: seat.left.min(3) as u8,
                features: [
                    f32::from(sound.symbol),
                    f32::from(symbol(previous)),
                    f32::from(symbol(Some(i + 1))),
                    category(previous).number(),
                    category(Some(i + 1)).number(),
                    category(i.checked_sub(2)).number(),
                    category(Some(i + 2)).number(),
                    closes(previous),
                    closes(Some(i + 1)),
                    f32::from(stress),
                    known(sound.stress),
                    near(before),
                    near(after),
                    flag(sound.function),
                    flag(!vowel(i) && !onset),
                    (onset_end - i) as f32,
                    (i - first) as f32,
                    (last - i) as f32,
                    (last - first + 1) as f32,
                    (first..=last).filter(|&k| vowel(k)).count() as f32,
                    seat.before as f32,
                    seat.left as f32,
                    seat.total as f32,
                    seat.fraction,
                    flag(seat.accent),
                    flag(seat.last_accent),
                    flag(seat.first_accent),
                    flag(seat.last_phrase),
                    flag(seat.question),
                    flag(seat.comma),
                    flag(word_start),
                    flag(word_end),
                    accents as f32,
                    flag(last + 1 < n && pause(last + 1)),
                    flag(last + 1 < n && sounds[last + 1].function),
                    flag(first > 0 && sounds[first - 1].function),
                    i as f32 / n as f32,
                    around(i, 0),
                    around(i, -1),
                    around(i, 1),
                    around(i, -2),
                    around(i, 2),
                ],
            }
        })
        .collect()
}

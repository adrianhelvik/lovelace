//! Pick a sequence of measured movements. A movement runs from the middle
//! of one sound to the middle of the next, where a mouth holds still or
//! closed. The best takes suit their surroundings and meet without a jump.

use std::ops::Range;

use super::bank::{Bank, Course, HOP_SECONDS, MOVES};
use super::context::{class, place, settings, sigh, Class, Setting, Sound};
use super::ending::{endings, Ending, ALONE};
use super::mood::{Mood, EXCLAIMED};

/// How much accented vowels differ in level in a lively voice, in dB. In the
/// same sentences the syllables of 60 readers varied by 4.0 dB, Byron's by 3.6
/// and Ada's by 2.4.
const LIVELY: f32 = 7.2;

/// Consider this many takes for every movement.
const CANDIDATES: usize = 100;
/// The takes around a candidate join it for free, up to this many in all.
const CROWD: usize = 400;
/// Cost of each dB between the mouth this context asks for and the take's.
/// Without it a vowel can be right on its own and wrong between its
/// neighbours, which sounds like sand on the voice.
const FIT: f32 = 0.3;
/// The same for a consonant that isn't hummed. There are several kinds of T,
/// and the one in “tea” breaks “it isn't” and “want to” apart.
const FIT_HARD: f32 = 0.5;
/// A sung vowel comes from a take with time to reach its shape.
const SUNG_VOWEL_FRAMES: f32 = 44.0;

/// Cost of a voice that stops for an H in the middle of a phrase.
const SIGH: f32 = 3.0;

pub struct Choice {
    pub settings: Vec<Setting>,
    /// Take `takes[i]` holds sound i, and the take after it sound i + 1.
    pub takes: Vec<usize>,
    /// Predicted length of each sound in frames.
    pub frames: Vec<f32>,
    /// The colour that each sound's surroundings ask for.
    pub courses: Vec<Option<Course>>,
    /// Predicted pitch early, midway and late in each sound, in octaves.
    pub pitch: Vec<[f32; 3]>,
    /// How questions and short answers end.
    pub endings: Vec<Ending>,
    pub accents: Vec<Accent>,
    pub moods: Vec<Mood>,
    /// Each with the silence before it.
    pub sentences: Vec<Range<usize>>,
    /// Which sounds have a note.
    pub sung: Vec<bool>,
    /// Extra contrast between loud and soft syllables, for an even reader.
    pub widen: f32,
}

/// What somebody leaned on, for each sound.
#[derive(Clone, Copy, Debug, Default)]
pub struct Accent {
    /// See [`Sound::lean`].
    pub lean: f32,
    /// From 0 to 1 after a word somebody leaned on, until the phrase ends.
    pub after: f32,
}

/// Consonants belong to the vowel after them, and at the end of a word to the
/// one before.
fn accents(sounds: &[Sound], settings: &[Setting]) -> Vec<Accent> {
    let vowel = |i: usize| settings[i].class.vowel();
    let near = |i: usize| {
        let same = |k: &usize| sounds[*k].word == sounds[i].word;
        let next = (i..sounds.len()).take_while(same).find(|&k| vowel(k));
        next.or_else(|| (0..i).rev().take_while(same).find(|&k| vowel(k)))
    };
    // The word that was leaned on, and how hard.
    let (mut word, mut leaned) = (usize::MAX, 0.0);
    (0..sounds.len())
        .map(|i| {
            let Some(k) = near(i).filter(|_| settings[i].class != Class::Pause) else {
                leaned = 0.0;
                return Accent::default();
            };
            let lean = sounds[k].lean;
            if lean > 0.0 {
                (word, leaned) = (sounds[i].word, lean);
            }
            Accent {
                lean,
                after: if sounds[i].word == word { 0.0 } else { leaned },
            }
        })
        .collect()
}

/// A silence belongs to the words before it, and the first one to the words
/// after. A note has its own length.
fn moods(sounds: &[Sound], settings: &[Setting]) -> Vec<Mood> {
    let spoken = |i: &usize| settings[*i].class != Class::Pause;
    let mark = |i: usize| sounds[i].punctuation.filter(|mark| matches!(mark, '.' | '!' | '?'));
    (0..sounds.len())
        .map(|i| {
            let from = (0..=i).rev().find(spoken).or_else(|| (i..sounds.len()).find(spoken));
            let mut mood = from.map_or_else(Mood::default, |from| sounds[from].mood);
            if (from.unwrap_or(i)..sounds.len()).find_map(mark) == Some('!') {
                mood = mood.and(EXCLAIMED);
            }
            if sounds[i].note.is_some() {
                mood.pace = 1.0;
            }
            mood
        })
        .collect()
}

fn sentences(sounds: &[Sound]) -> Vec<Range<usize>> {
    let mut start = 0;
    sounds
        .split_inclusive(|sound| matches!(sound.punctuation, Some('.' | '!' | '?')))
        .map(|sentence| {
            start += sentence.len();
            start - sentence.len()..start
        })
        .collect()
}

struct Alphabet {
    class: Vec<Class>,
    place: Vec<Option<u8>>,
}

impl Alphabet {
    /// A neighbour colours a sound mostly through where it closes.
    fn distance(&self, a: u8, b: u8) -> f32 {
        let (i, j) = (usize::from(a), usize::from(b));
        if a == b {
            0.0
        } else if self.class[i] == self.class[j] {
            0.35
        } else if self.place[i].is_some() && self.place[i] == self.place[j] {
            0.5
        } else {
            1.0
        }
    }
}

pub fn choose(bank: &Bank, sounds: &[Sound]) -> Choice {
    let settings = settings(bank, sounds);
    let alphabet = Alphabet {
        class: bank.names.iter().map(|n| class(n)).collect(),
        place: bank.names.iter().map(|n| place(n)).collect(),
    };
    let mut frames = Vec::with_capacity(sounds.len());
    let mut pitch = Vec::with_capacity(sounds.len());
    let mut courses = Vec::with_capacity(sounds.len());
    for (sound, setting) in sounds.iter().zip(&settings) {
        let mut length = bank.durations.predict(&setting.features).exp();
        let mut contour = [0.0; 3];
        if setting.class.sonorant() {
            let mut features = [0.0; super::context::FEATURES + 1];
            features[..setting.features.len()].copy_from_slice(&setting.features);
            for (third, value) in contour.iter_mut().enumerate() {
                features[setting.features.len()] = third as f32;
                *value = bank.melody.predict(&features);
            }
        }
        if let Some(note) = sound.note {
            contour = [note; 3];
            if setting.class.vowel() {
                length = length.max(SUNG_VOWEL_FRAMES);
            }
        }
        frames.push(length);
        pitch.push(contour);
        courses.push(
            (setting.class != Class::Pause).then(|| bank.coarticulation.expect(&setting.features)),
        );
    }
    // Ask for takes from the right part of the voice. The end of a long
    // statement creaks, and a question ends high.
    let endings = endings(bank, sounds);
    for ending in &endings {
        let end = ending.phrase.end;
        if ending.alone {
            for i in ending.accent..end {
                frames[i] *= linger(&settings[i]);
            }
        }
        let spoken = || ending.phrase.clone().filter(|&i| settings[i].class.sonorant());
        let middle = spoken().map(|i| pitch[i][1]).sum::<f32>() / spoken().count().max(1) as f32;
        let length = |from: usize| seconds(frames[from..end].iter().sum()) as f32;
        for i in ending.accent..end {
            for (third, value) in pitch[i].iter_mut().enumerate() {
                let gone = (third as f32 + 0.5) / 3.0 * seconds(frames[i]) as f32;
                let goal = middle + ending.pitch(length(i) - gone, length(ending.accent));
                *value += ending.weight * (goal - *value);
            }
        }
    }
    let mut lanes = Vec::with_capacity(sounds.len().saturating_sub(1));
    for i in 0..sounds.len().saturating_sub(1) {
        let takes = bank
            .pairs
            .get(&(sounds[i].symbol, sounds[i + 1].symbol))
            .map(Vec::as_slice)
            .unwrap_or_else(|| nearest(bank, &alphabet, sounds[i].symbol, sounds[i + 1].symbol));
        let mut lane: Vec<(f32, usize)> = takes
            .iter()
            .map(|&take| {
                let take = take as usize;
                let mut cost = 0.8
                    * (alphabet.distance(bank.takes[take].previous, settings[i].previous)
                        + alphabet.distance(bank.takes[take + 1].next, settings[i + 1].next));
                for side in 0..2 {
                    if let Some(want) = &courses[i + side] {
                        let weight = if settings[i + side].class.sonorant() {
                            FIT
                        } else {
                            FIT_HARD
                        };
                        cost += weight * misfit(&bank.courses[take + side], want, side);
                    }
                    cost += suit(
                        bank,
                        take + side,
                        &sounds[i + side],
                        &settings[i + side],
                        frames[i + side],
                        pitch[i + side][1],
                    );
                }
                (cost, take)
            })
            .collect();
        lane.sort_by_key(|&(_, take)| take);
        lanes.push(lane);
    }
    shortlist(&mut lanes);
    let accents = accents(sounds, &settings);
    let moods = moods(sounds, &settings);
    let sentences = sentences(sounds);
    Choice {
        takes: shortest(bank, sounds, &settings, &lanes),
        settings,
        frames,
        courses,
        pitch,
        endings,
        accents,
        moods,
        sentences,
        sung: sounds.iter().map(|sound| sound.note.is_some()).collect(),
        widen: (LIVELY / bank.evenness - 1.0).clamp(0.0, 0.8),
    }
}

/// A word on its own stretches where the voice can.
fn linger(setting: &Setting) -> f32 {
    if setting.class.sonorant() {
        ALONE
    } else {
        1.0
    }
}

/// Distance in dB between two courses, in the half that a take supplies.
fn misfit(have: &Course, want: &Course, side: usize) -> f32 {
    let weights = [[0.0, 0.4, 0.6], [0.6, 0.4, 0.0]][side];
    (0..3)
        .map(|moment| {
            let square: f32 = have[moment]
                .iter()
                .zip(&want[moment])
                .map(|(a, b)| (a - b) * (a - b))
                .sum();
            weights[moment] * (square / MOVES as f32).sqrt()
        })
        .sum()
}

/// Keep the best takes for each movement, and whatever came right before
/// and after them in the recording if it fits there too. A natural run
/// needs no joins. Each lane is in order of takes.
fn shortlist(lanes: &mut [Vec<(f32, usize)>]) {
    let mut keep: Vec<Vec<bool>> = lanes
        .iter()
        .map(|lane| {
            let mut order: Vec<usize> = (0..lane.len()).collect();
            order.sort_by(|&a, &b| lane[a].0.total_cmp(&lane[b].0));
            let mut keep = vec![false; lane.len()];
            for &i in order.iter().take(CANDIDATES) {
                keep[i] = true;
            }
            keep
        })
        .collect();
    let mut spread = |from: usize, to: usize| {
        for i in 0..lanes[from].len() {
            if !keep[from][i] {
                continue;
            }
            let take = (lanes[from][i].1 + to).wrapping_sub(from);
            if let Ok(j) = lanes[to].binary_search_by_key(&take, |&(_, take)| take) {
                keep[to][j] = true;
            }
        }
    };
    for i in 1..lanes.len() {
        spread(i - 1, i);
    }
    for i in (1..lanes.len()).rev() {
        spread(i, i - 1);
    }
    for (lane, keep) in lanes.iter_mut().zip(keep) {
        let mut keep = keep.into_iter();
        lane.retain(|_| keep.next().unwrap_or(false));
        lane.sort_by(|a, b| a.0.total_cmp(&b.0));
        lane.truncate(CROWD);
    }
}

/// Every English pair is in the files. A made-up word can still ask for
/// one that is not. Borrow the most similar movement.
fn nearest<'a>(bank: &'a Bank, alphabet: &Alphabet, a: u8, b: u8) -> &'a [u32] {
    let cost = |x: u8, y: u8| {
        let (i, j) = (usize::from(x), usize::from(y));
        if x == y {
            0
        } else if alphabet.class[i] == alphabet.class[j] {
            2
        } else if alphabet.class[i].vowel() == alphabet.class[j].vowel() {
            5
        } else {
            9
        }
    };
    bank.pairs
        .iter()
        .min_by_key(|((x, y), _)| (cost(*x, a) + cost(*y, b), *x, *y))
        .map_or(&[], |(_, takes)| takes.as_slice())
}

/// How well a recorded sound fits the place it is wanted.
fn suit(bank: &Bank, take: usize, sound: &Sound, want: &Setting, frames: f32, pitch: f32) -> f32 {
    let take = &bank.takes[take];
    let vowel = want.class.vowel();
    let differs = |a, b| f32::from(u8::from(a != b));
    let stress = if vowel {
        0.7
    } else if want.class == Class::Stop {
        0.9
    } else {
        0.4
    };
    let start = if matches!(want.class, Class::Stop | Class::VoicedStop) {
        0.8
    } else {
        0.25
    };
    let ending = if want.left < 2 { 1.0 } else { 0.4 };
    let mut cost = stress * differs(take.stress, want.stress)
        + 0.3 * differs(u8::from(take.function), u8::from(sound.function))
        + start * differs(u8::from(take.word_start), u8::from(want.word_start))
        + 0.25 * differs(u8::from(take.word_end), u8::from(want.word_end))
        + 0.3 * ending * (f32::from(take.left) - f32::from(want.left)).abs();
    if want.class != Class::Pause {
        let sung = sound.note.is_some();
        let ratio = (take.frames as f32 / frames).ln();
        // A melody gives the vowel its length. Only a short take can hurt.
        let ratio = if sung && vowel {
            ratio.min(0.0)
        } else {
            ratio
        };
        cost += if vowel { 1.2 } else { 0.8 } * ratio.abs();
        if !take.voiced && sigh(bank, sound.symbol, want) {
            cost += SIGH;
        }
        if take.voiced && (want.class.sonorant() || !sung) {
            cost += 2.0 * (take.pitch - pitch).abs().min(0.8);
        }
        if sung && vowel {
            if !take.voiced {
                cost += 3.0;
            }
            // A mouth that never arrived has no vowel to hold. An R colours
            // the vowel before it from the start, so there the right
            // neighbour matters more than length.
            let r = |symbol: u8| bank.names[usize::from(symbol)] == "r";
            let coloured = r(want.next);
            if coloured && !r(take.next) {
                cost += 4.0;
            }
            let enough = if coloured { 16.0 } else { 24.0 };
            cost += 8.0 * (enough / take.frames as f32).ln().max(0.0);
        }
    }
    cost
}

fn shortest(
    bank: &Bank,
    sounds: &[Sound],
    settings: &[Setting],
    lanes: &[Vec<(f32, usize)>],
) -> Vec<usize> {
    let Some(first) = lanes.first() else {
        return Vec::new();
    };
    let mut best: Vec<f32> = first.iter().map(|&(cost, _)| cost).collect();
    let mut back: Vec<Vec<usize>> = Vec::with_capacity(lanes.len());
    for (i, pair) in lanes.windows(2).enumerate() {
        let shared = &settings[i + 1];
        // A join is heard most where the voice is open and hardly at all in
        // a silence.
        let ease = match shared.class {
            Class::Pause => 0.06,
            Class::Nasal => 1.0,
            class if class.sonorant() => 1.6,
            // In song the voice carries on through /v/ and /ð/. In speech
            // they pass too quickly to be worth a poorer take.
            Class::VoicedFricative if sounds[i + 1].note.is_some() => 3.0,
            _ => 0.6,
        };
        let mut costs = Vec::with_capacity(pair[1].len());
        let mut from = Vec::with_capacity(pair[1].len());
        for &(cost, take) in &pair[1] {
            let mut choice = (f32::INFINITY, 0);
            for (j, &(_, previous)) in pair[0].iter().enumerate() {
                if best[j] >= choice.0 {
                    continue;
                }
                let total = best[j] + ease * meet(bank, previous + 1, take);
                if total < choice.0 {
                    choice = (total, j);
                }
            }
            costs.push(choice.0 + cost);
            from.push(choice.1);
        }
        best = costs;
        back.push(from);
    }
    let mut at = (0..best.len())
        .min_by(|&a, &b| best[a].total_cmp(&best[b]))
        .unwrap_or(0);
    let mut path = Vec::with_capacity(lanes.len());
    for i in (0..lanes.len()).rev() {
        path.push(lanes[i][at].1);
        if i > 0 {
            at = back[i - 1][at];
        }
    }
    path.reverse();
    path
}

/// The jump a listener would hear between two takes of the same sound.
fn meet(bank: &Bank, a: usize, b: usize) -> f32 {
    if a == b {
        return 0.0;
    }
    let distance: f32 = bank.joins[a]
        .iter()
        .zip(&bank.joins[b])
        .map(|(x, y)| (x - y) * (x - y))
        .sum();
    let (p, q) = (&bank.takes[a], &bank.takes[b]);
    let pitch = if p.voiced && q.voiced {
        (p.pitch - q.pitch).abs()
    } else {
        0.0
    };
    2.0 * (0.22 * distance.sqrt()
        + 4.0 * pitch
        + 1.5 * f32::from(u8::from(p.voiced != q.voiced))
        + 0.25)
}

/// Trees and shared takes pull every vowel toward the usual length, and the
/// beat of a sentence goes flat. In 33 sentences that aren't in the voice
/// files the lengths vary by 15% more, on a log scale, when their speakers
/// read them. This gives it back, around the usual vowel.
const BEAT: f32 = 1.15;
const VOWEL_FRAMES: f32 = 15.0;
/// One in ten of the recorded B, D and G lasts more frames than this.
const CLOSED: f32 = 20.0;
/// How much longer the vowel gets in a word that somebody leans on.
const LINGER: f32 = 0.15;

/// The rest of a length is the take's own. A take comes from another sentence,
/// with another rhythm.
const TRUST: f32 = 0.8;
/// The trees learned the logarithm of a length, and its mean is a little low.
const MEAN: f32 = 1.02;

/// Natural length of a sound when its two halves come from these takes.
pub fn natural_frames(bank: &Bank, choice: &Choice, i: usize) -> f32 {
    let mut frames = 0.0;
    let mut halves = 0;
    if i > 0 {
        let take = &bank.takes[choice.takes[i - 1] + 1];
        frames += (take.anchor - take.start) as f32;
        halves += 1;
    }
    if let Some(&take) = choice.takes.get(i) {
        let take = &bank.takes[take];
        frames += (take.start + take.frames - take.anchor) as f32;
        halves += 1;
    }
    if halves == 1 {
        frames *= 2.0;
    }
    let frames = frames.max(1.0);
    let alone = |ending: &&Ending| ending.alone && (ending.accent..ending.phrase.end).contains(&i);
    let setting = &choice.settings[i];
    let frames = frames * choice.endings.iter().find(alone).map_or(1.0, |_| linger(setting));
    let frames = ((1.0 - TRUST) * frames.ln() + TRUST * (MEAN * choice.frames[i]).ln()).exp();
    let frames = if setting.class == Class::VoicedStop && frames > CLOSED {
        CLOSED + 0.3 * (frames - CLOSED)
    } else if setting.class.vowel() {
        let lean = 1.0 + LINGER * choice.accents[i].lean;
        VOWEL_FRAMES * (frames / VOWEL_FRAMES).powf(BEAT) * lean
    } else {
        frames
    };
    frames / choice.moods[i].pace
}

pub fn seconds(frames: f32) -> f64 {
    f64::from(frames * HOP_SECONDS)
}

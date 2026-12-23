//! How a singer gets from one note to the next. The numbers are medians of
//! 123 note changes and 69 repeated notes by ten singers, each singing “Row,
//! row, row your boat” with a straight tone (VocalSet, CC BY 4.0).
//!
//! A step up arrives with the vowel. A step down is over before it. The
//! consonant hides most of the way. A note that repeats is never flat: the
//! pitch gives way in a voiced consonant and springs back a little too far.
//! And nobody hits the middle of every note. Half of 223 notes were more than
//! 0.15 semitones off, so a voice that never is sounds tuned by a machine.

use std::collections::HashMap;

use lovelace_voice::SAMPLE_RATE;

use super::super::performance::smooth;
use super::{Phone, Plan, Score, Segment};

/// The middle of a step, in seconds after the start of the vowel.
const UP: f32 = -0.005;
const DOWN: f32 = -0.042;
/// The whole of a step, in units of the written glide. At the usual glide,
/// 10 to 90% of the way takes 55 ms.
const STEP: f32 = 1.3;
/// Inside a vowel nothing hides the way, so it's slower.
const SLUR: f32 = 2.0;
/// Semitones.
const GIVE: f32 = 0.9;
const SPRING: f32 = 0.5;
/// The furthest a note may land from where it's written.
const MISS: f32 = 0.4;

struct Step {
    /// Where the score puts the change, in seconds.
    written: f32,
    middle: f32,
    half: f32,
    interval: f32,
    /// Change in how far off the singer lands.
    miss: f32,
}

struct Onset {
    vowel: f32,
    voiced: bool,
    spring: f32,
}

pub(super) struct Tune {
    steps: Vec<Step>,
    onsets: Vec<Onset>,
    life: f32,
    overshoot: f32,
    preparation: f32,
}

impl Tune {
    pub fn new(score: &Score, phones: &[Phone], plan: &Plan) -> Self {
        let seconds = |samples: usize| samples as f32 / SAMPLE_RATE as f32;
        let voice = &score.voice;
        let rows = &plan.performance.timing.rows;
        let (mut steps, mut onsets) = (Vec::new(), Vec::new());
        let mut before: Option<f32> = None;
        let mut aim = Aim::default();
        let mut missed = 0.0;
        for (i, (row, segment)) in rows.iter().zip(&score.segments).enumerate() {
            let Segment::Syllable(syllable) = segment else {
                before = None;
                continue;
            };
            let glide = syllable.glide.unwrap_or(voice.glide) as f32;
            let start = seconds(row.start);
            let vowel = row.vowel.map_or(start, seconds);
            let mut from = before;
            for (n, &to) in syllable.pitch.iter().enumerate() {
                let written = row.notes.get(n).map_or(start, |&at| seconds(at));
                let (written, middle, half) = match from {
                    None => (start, start, 0.0),
                    Some(_) if n > 0 => (written, written, 0.5 * SLUR * glide),
                    Some(_) if vowel <= start => (start, start, 0.5 * STEP * glide),
                    Some(from) if to > from => (start, vowel + UP, 0.5 * STEP * glide),
                    Some(_) => (start, (vowel + DOWN).max(start), 0.5 * STEP * glide),
                };
                let miss = aim.at(&syllable.ipa, n, from, to);
                steps.push(Step {
                    written,
                    middle,
                    half,
                    interval: from.map_or(0.0, |from| to - from),
                    miss: miss - missed,
                });
                missed = miss;
                from = Some(to);
            }
            if let (Some(&note), true) = (syllable.pitch.first(), vowel > start) {
                let own = || phones.iter().filter(|p| p.block == i);
                let last = own().take_while(|p| !p.nucleus()).last();
                onsets.push(Onset {
                    vowel,
                    voiced: last.is_some_and(|p| "bdɡvðzʒʤmnŋlɹwjɾ".contains(p.symbol)),
                    spring: match before {
                        Some(from) if from > note => 0.0,
                        Some(from) if from < note => 0.7 * SPRING,
                        _ => SPRING,
                    },
                });
            }
            before = syllable.pitch.last().copied();
        }
        Self {
            steps,
            onsets,
            life: voice.drift.min(1.0),
            overshoot: voice.overshoot,
            preparation: voice.preparation,
        }
    }

    /// Semitones to add to the written notes.
    pub fn at(&self, seconds: f32) -> f32 {
        let steps = self.steps.iter().map(|step| {
            let since = seconds - step.middle;
            let written = f32::from(u8::from(seconds >= step.written));
            if step.half <= 0.0 {
                return self.life * step.miss * written;
            }
            let done = smooth(0.5 + 0.5 * since / step.half);
            // A singer leans away from a wide step before taking it.
            let lean = (step.interval * 0.045).clamp(-0.26, 0.26) * self.preparation;
            step.interval * (done - written) - lean * bump((since + step.half) / 0.05)
                + self.life * step.miss * done
        });
        let onsets = self.onsets.iter().map(|onset| {
            let since = seconds - onset.vowel;
            let give = if onset.voiced { GIVE } else { 0.0 };
            let spring = if since < 0.025 {
                smooth(since / 0.025)
            } else {
                1.0 - smooth((since - 0.025) / 0.07)
            };
            self.life
                * (self.overshoot * onset.spring * spring - give * bump((since + 0.02) / 0.03))
        });
        steps.sum::<f32>() + onsets.sum::<f32>()
    }
}

/// Where each note lands. It depends on the word, the notes and how many times
/// they have come by, so a change to one word leaves the rest of a take alone.
#[derive(Default)]
struct Aim(HashMap<u64, u64>);

impl Aim {
    fn at(&mut self, ipa: &str, slot: usize, from: Option<f32>, to: f32) -> f32 {
        let notes = [from.unwrap_or(-1.0), to].map(f32::to_bits);
        let key = ipa
            .bytes()
            .chain(notes.iter().flat_map(|bits| bits.to_le_bytes()))
            .chain([slot as u8])
            .fold(0xcbf2_9ce4_8422_2325, mix);
        let turn = self.0.entry(key).or_default();
        *turn += 1;
        let seed = turn.to_le_bytes().into_iter().fold(key, mix);
        // Two throws together land near the middle more often than not.
        let throw = |bits: u64| (bits & 0xffff) as f32 / 65_535.0 - 0.5;
        MISS * (throw(seed >> 40) + throw(seed >> 16))
    }
}

/// One step of the FNV-1a hash.
fn mix(hash: u64, byte: u8) -> u64 {
    (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
}

/// One at zero and nothing beyond one on either side.
fn bump(x: f32) -> f32 {
    1.0 - smooth(x.abs())
}

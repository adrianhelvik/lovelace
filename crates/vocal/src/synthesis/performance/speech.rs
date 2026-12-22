//! Speech pitch, syllable pressure and breath release on the performance clock.

use super::super::timing::at;
use super::{seconds, smooth, Phone, Span, Targets, SAMPLE_RATE, STEP};

const REGISTER: f32 = 1.0;

#[derive(Clone, Copy, Default)]
pub(super) struct Frame {
    pub pitch: f32,
    pub gain: f32,
    pub accent: f32,
    pub release: f32,
}

#[derive(Clone, Copy)]
struct Boundary {
    turn: f32,
    release: f32,
}

impl Boundary {
    const MELODY: Self = Self {
        turn: 0.0,
        release: 0.05,
    };

    fn spoken(punctuation: Option<char>) -> Self {
        let (turn, release) = match punctuation {
            Some('?') => (6.1, 0.43),
            Some(',' | ';' | '—') => (2.8, 0.60),
            Some('!') => (-4.0, 1.0),
            Some('…') => (-0.7, 1.0),
            _ => (-2.65, 1.0),
        };
        Self { turn, release }
    }
}

pub(super) fn contour(phones: &[Phone], spans: &[Span], targets: &[Targets]) -> Vec<Frame> {
    let mut frames = vec![Frame::default(); targets.len()];
    let mut first = 0;
    let mut previous = None;
    for (i, (phone, span)) in phones.iter().zip(spans).enumerate() {
        // In a mixed take a sustained written note separates neighbouring
        // spoken phrases. A short melodic turn can stay inside one phrase.
        let melodic_hold = phone.nucleus()
            && span.end - span.start > at(0.26)
            && targets[span.start.div_ceil(STEP)..span.end.div_ceil(STEP)]
                .iter()
                .all(|target| target.sung >= 1.0);
        if phone.pause() || melodic_hold {
            if first < i {
                let boundary = if melodic_hold {
                    Boundary::MELODY
                } else {
                    Boundary::spoken(None)
                };
                clause(
                    &phones[first..i],
                    &spans[first..i],
                    &mut frames,
                    boundary,
                    previous,
                );
                previous = None;
            }
            first = i + 1;
            // A comma's brief pause can keep a little of the last turn.
            previous = previous
                .filter(|_| phone.pause() && span.end - span.start < at(0.19))
                .map(|pitch| REGISTER + 0.44 * (pitch - REGISTER));
        } else if phone.punctuation.is_some() || i + 1 == phones.len() {
            previous = Some(clause(
                &phones[first..=i],
                &spans[first..=i],
                &mut frames,
                Boundary::spoken(phone.punctuation),
                previous,
            ));
            first = i + 1;
        }
    }
    frames
}

fn clause(
    phones: &[Phone],
    spans: &[Span],
    frames: &mut [Frame],
    boundary: Boundary,
    previous: Option<f32>,
) -> f32 {
    let start = spans[0].start;
    let end = spans[spans.len() - 1].end;
    let duration = seconds(end - start) as f32;
    let first_vowel = phones.iter().position(Phone::nucleus);
    let onset = first_vowel.map_or(0.0, |i| seconds(spans[i].start - start) as f32);
    let last_vowel = phones.iter().rposition(Phone::nucleus);
    let turn_end = last_vowel.map_or(end, |i| spans[i].end);
    let turn_end = seconds(turn_end - start) as f32;
    let accents = accents(phones);
    let nuclear = accents
        .iter()
        .rposition(|&accent| accent >= 0.55)
        .or_else(|| accents.iter().rposition(|&accent| accent > 0.0));
    let opening = accents
        .iter()
        .position(|&accent| accent >= 0.55)
        .or_else(|| accents.iter().position(|&accent| accent > 0.0));
    // Keep pressure through the first stress, then ease it as the
    // phrase closes. A short call still uses its single accent.
    let connected = if opening != nuclear {
        smooth((duration - 0.68) / 0.64)
    } else {
        0.0
    };
    let effort = 0.42 * connected;
    let breath_release = 0.12 * connected;
    let opening_end = opening.map_or(onset, |i| seconds(spans[i].end - start) as f32);
    let turn_length = (turn_end * 0.67).min(0.25);
    let declination = (2.4 + 1.25 * duration.sqrt()).min(4.5);
    let from = start.div_ceil(STEP);
    let to = end.div_ceil(STEP);
    for (i, frame) in frames[from..to].iter_mut().enumerate() {
        let sample = (from + i) * STEP;
        let elapsed = seconds(sample - start) as f32;
        let turn = smooth(1.0 - (turn_end - elapsed) / turn_length);
        let entry = previous.map_or_else(
            || -1.85 * (1.0 - smooth((elapsed - 0.55 * onset) / 0.134)),
            |pitch| (pitch - REGISTER) * (1.0 - smooth(elapsed / 0.14)),
        );
        let progress = elapsed / duration;
        // Small changes continue through the gaps between stresses. Their
        // phase follows the performance clock rather than the syllable rate.
        let t = seconds(sample) as f32;
        let wander = 0.14 * (t * 33.0 + (t * 4.1).sin()).sin() + 0.07 * (t * 61.0).sin();
        let room = smooth(elapsed / 0.045) * smooth((duration - elapsed) / 0.045);
        frame.pitch =
            REGISTER + entry - declination * progress + boundary.turn * turn + room * wander;
        frame.release = boundary.release * smooth(1.0 - (duration - elapsed) / duration.min(0.23));
        let opening_release = smooth((elapsed - opening_end) / 0.35);
        let closes = f32::from(boundary.release > 0.1);
        let breath = breath_release * turn;
        frame.release += 0.47 * (1.0 - frame.release) * breath * closes;
        frame.gain = -1.65 - 4.15 * frame.release
            + 0.22 * room * (t * 19.6).sin()
            + effort * (-1.2 * progress + 1.47 * (1.0 - opening_release))
            - 3.2 * (effort * turn) * closes;
    }

    let explicitly_stressed = phones.iter().any(|phone| phone.stress > 0.0);
    for (i, (phone, &span)) in phones.iter().zip(spans).enumerate() {
        if !phone.nucleus() {
            continue;
        }
        let deaccented = explicitly_stressed && phone.stress == 0.0;
        let reduced = phone.stress == 0.0 && matches!(phone.symbol, 'ə' | 'ɚ');
        let falloff = match (deaccented, reduced, nuclear.is_some_and(|last| i > last)) {
            (_, true, _) => 2.05,
            (true, false, true) => 2.4,
            (true, false, false) => 1.2,
            _ => 0.0,
        };
        let preceding = i.checked_sub(1).map(|i| phones[i].symbol);
        nucleus(
            frames,
            span,
            phone.symbol,
            preceding,
            falloff * (1.0 - 0.46 * effort),
        );
        if accents[i] > 0.0 {
            let is_nuclear = nuclear == Some(i);
            let inferred = if deaccented { 0.67 } else { 1.0 };
            let lead_in = nuclear.filter(|&last| last > i).map_or(1.0, |last| {
                let separation = seconds(spans[last].start - span.start) as f32;
                1.0 - 0.32 * smooth(separation / 0.64)
            });
            Accent {
                strength: accents[i] * inferred * lead_in,
                nuclear: is_nuclear,
                late: is_nuclear && boundary.turn > 0.0,
                effort,
            }
            .shape(frames, start, end, span);
        }
    }
    frames[from..to]
        .last()
        .map_or(previous.unwrap_or(REGISTER), |frame| frame.pitch)
}

/// A full vowel can carry an accent in unmarked IPA. If a word already has
/// lexical stress, only the marks establish its main and secondary beats.
fn accents(phones: &[Phone]) -> Vec<f32> {
    let mut accents = vec![0.0; phones.len()];
    let mut offset = 0;
    for word in phones.chunk_by(|_, next| !next.word_start) {
        let strengths = &mut accents[offset..offset + word.len()];
        offset += word.len();
        if word.iter().any(|p| p.stress > 0.0) {
            for (strength, phone) in strengths.iter_mut().zip(word) {
                *strength = phone.stress;
            }
        } else if let Some(i) = word
            .iter()
            .position(|p| p.nucleus() && !matches!(p.symbol, 'ə' | 'ɚ'))
        {
            strengths[i] = 0.40;
        }
    }
    accents
}

fn nucleus(frames: &mut [Frame], span: Span, symbol: char, preceding: Option<char>, falloff: f32) {
    let duration = seconds(span.end - span.start) as f32;
    let colour = match symbol {
        'i' | 'u' | 'ɪ' | 'ʊ' => 0.24,
        'æ' | 'ɑ' | 'ɒ' => -0.18,
        _ => 0.0,
    };
    let onset = match preceding {
        Some('p' | 't' | 'k' | 's' | 'ʃ' | 'f' | 'θ' | 'h' | 'ʧ') => 0.49,
        Some('b' | 'd' | 'ɡ' | 'ɾ' | 'ʤ') => -0.38,
        _ => 0.0,
    };
    let from = span.start.div_ceil(STEP);
    let to = span.end.div_ceil(STEP);
    for (i, frame) in frames[from..to].iter_mut().enumerate() {
        let elapsed = seconds((from + i) * STEP - span.start) as f32;
        let body = smooth(elapsed / duration.min(0.039))
            * smooth((duration - elapsed) / duration.min(0.050));
        let onset = onset * smooth(elapsed / 0.008) * (1.0 - smooth(elapsed / duration.min(0.060)));
        frame.pitch += colour * body + onset;
        // The less prominent syllables use a little less pressure even
        // when they have a full vowel, especially after the main accent.
        frame.gain -= falloff * body;
    }
}

struct Accent {
    strength: f32,
    nuclear: bool,
    late: bool,
    effort: f32,
}

impl Accent {
    fn shape(&self, frames: &mut [Frame], start: usize, end: usize, span: Span) {
        let core = span.end - span.start - span.offglide_samples.unwrap_or_default();
        let duration = seconds(core);
        let alignment = if self.late { 0.63 } else { 0.39 };
        let crest = span.start
            + at((duration * alignment + 0.012)
                .min(duration * 0.86)
                .min(0.17));
        let effort = span.start + at((duration * 0.25 + 0.008).min(duration * 0.68).min(0.086));
        let lead = (0.072 + 0.58 * duration).min(0.19);
        let trail = (0.086 + 0.73 * duration).min(0.24);
        let pitch = if self.nuclear { 6.75 } else { 5.55 } * self.strength;
        let pressure = 1.0 - self.effort * if self.nuclear { 0.37 } else { 0.28 };
        let from = effort.saturating_sub(at(lead)).max(start).div_ceil(STEP);
        let to = (crest + at(1.45 * trail)).min(end).div_ceil(STEP);
        for (i, frame) in frames[from..to].iter_mut().enumerate() {
            let sample = (from + i) * STEP;
            let edge = smooth(seconds(sample - start) as f32 / 0.026)
                * smooth(seconds(end - sample) as f32 / 0.042);
            let pitch_age = (sample as f64 - crest as f64) / f64::from(SAMPLE_RATE);
            let effort_age = (sample as f64 - effort as f64) / f64::from(SAMPLE_RATE);
            let side = if pitch_age < 0.0 { lead } else { trail };
            let crest = (1.0 - (pitch_age / side).abs()) as f32;
            let pitch_shape = arch(pitch_age, lead, trail) * (0.35 + 0.65 * crest);
            // Pitch releases a little past its resting level after an
            // accent. Air pressure peaks earlier and has no such rebound.
            let recovery = arch(pitch_age - 0.87 * trail, 0.48 * trail, 0.58 * trail);
            frame.pitch += pitch * (pitch_shape - 0.13 * recovery) * edge;
            frame.accent = frame
                .accent
                .max(self.strength * pressure * arch(effort_age, lead, trail) * edge);
        }
    }
}

fn arch(age: f64, lead: f64, trail: f64) -> f32 {
    smooth((1.0 + age / lead) as f32) * smooth((1.0 - age / trail) as f32)
}

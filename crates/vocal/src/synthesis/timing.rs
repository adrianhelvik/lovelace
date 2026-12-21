//! Fit articulations into their allotted time. Only a vowel acquires a long
//! sustain. Edits that pin a particular consonant are never squeezed away.

use super::ipa::{LengthMark, Phone};
use super::{validate::MAX_SECONDS, Score, Segment, Syllable, SAMPLE_RATE};

const ASPIRATION_SECONDS: f64 = 0.038;
const ASPIRATED_STOP_SECONDS: f64 = 0.056 + ASPIRATION_SECONDS;

#[derive(Clone, Copy, Debug)]
pub(super) struct Span {
    pub start: usize,
    pub end: usize,
    pub offglide_samples: Option<usize>,
    pub symbol: char,
    pub stress: f32,
    pub syllabic: bool,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Timing {
    pub seconds: f64,
    pub register: f32,
}

pub(super) struct Schedule {
    pub spans: Vec<Span>,
    /// Keep the unrounded clock until all note boundaries are known.
    pub beats: Vec<f64>,
}

pub(super) fn at(seconds: f64) -> usize {
    (seconds * f64::from(SAMPLE_RATE)).round() as usize
}

pub(super) fn schedule(
    score: &Score,
    phones: &[Phone],
    observed: Option<&[Timing]>,
) -> Result<Schedule, String> {
    let mut spans = Vec::with_capacity(phones.len());
    let mut beats = Vec::with_capacity(score.segments.len());
    let mut seconds = 0.0;
    let mut sample = 0;
    let rate = f64::from(score.rate);
    for group in phones.chunk_by(|a, b| a.block == b.block) {
        beats.push(seconds);
        let block = group[0].block;
        let offset = spans.len();
        let lengths = match &score.segments[block] {
            Segment::Rest(duration)
            | Segment::Inhale {
                seconds: duration, ..
            } => vec![*duration],
            Segment::Syllable(s) => {
                let natural = observed.map(|all| &all[offset..offset + group.len()]);
                fit(group, s, score.voice.articulation, natural)
                    .map_err(|e| format!("{} {e}", score.location(block)))?
            }
        };
        let mut parts = group.iter().zip(lengths).peekable();
        while let Some((phone, duration)) = parts.next() {
            // Quantize absolute boundaries once. Rounding every phone would
            // eventually move the vocal off the beat.
            seconds += duration / rate;
            if seconds > MAX_SECONDS + 1e-7 {
                return Err(format!("takes at most {MAX_SECONDS} seconds per phrase"));
            }
            let mut end = at(seconds);
            if let Some((_, release)) = parts.peek().filter(|(part, _)| part.aspiration) {
                // Quantization may take the last sample from a very short
                // stop or release. Move only the internal boundary.
                let stop_end = at(seconds + release / rate);
                if stop_end >= sample + 2 {
                    end = end.clamp(sample + 1, stop_end - 1);
                } else {
                    return Err(format!(
                        "segment {} is too short for an aspirated stop",
                        block + 1
                    ));
                }
            }
            if end <= sample {
                return Err(format!("segment {} is too short for its sounds", block + 1));
            }
            let offglide_samples = phone.edit.and_then(|edit| edit.offglide);
            let offglide_samples = if let Some(offglide) = offglide_samples {
                let length = at(offglide / rate);
                if length == 0 {
                    return Err(format!(
                        "{} offglide rounds to zero samples",
                        score.location(block)
                    ));
                }
                if offglide >= duration || length >= end - sample {
                    return Err(format!(
                        "{} offglide needs to be shorter than its diphthong ({:.1} ms before rate)",
                        score.location(block),
                        duration * 1000.0
                    ));
                }
                Some(length)
            } else {
                None
            };
            spans.push(Span {
                start: sample,
                end,
                offglide_samples,
                symbol: phone.symbol,
                stress: phone.stress,
                syllabic: phone.syllabic,
            });
            sample = end;
        }
    }
    Ok(Schedule { spans, beats })
}

fn pinned(phone: &Phone, next: Option<&Phone>) -> Option<f64> {
    if phone.pause() {
        return Some(phone.rest);
    }
    let duration = phone.edit.and_then(|edit| edit.length)?;
    // Keep the release short on long pins, and share short pins between the
    // stop and its release. The written length covers the whole gesture.
    let release =
        (duration * (ASPIRATION_SECONDS / ASPIRATED_STOP_SECONDS)).min(ASPIRATION_SECONDS);
    if phone.aspiration {
        Some(release)
    } else if next.is_some_and(|phone| phone.aspiration) {
        Some(duration - release)
    } else {
        Some(duration)
    }
}

fn fit(
    group: &[Phone],
    s: &Syllable,
    articulation: f32,
    natural: Option<&[Timing]>,
) -> Result<Vec<f64>, String> {
    let mut lengths = Vec::with_capacity(group.len());
    let mut fixed = 0.0;
    let mut vowels = 0.0;
    let mut consonants = 0.0;
    let mut free = 0;
    for (i, phone) in group.iter().enumerate() {
        let next = group.get(i + 1);
        if let Some(duration) = pinned(phone, next) {
            lengths.push(duration);
            fixed += duration;
            continue;
        }
        free += usize::from(!phone.aspiration);
        let natural_duration = match natural {
            // A nasal target may come from a few milliseconds of closure.
            // Its speech duration follows the syllable, not that short window.
            _ if phone.syllabic => phone_duration(phone, next),
            Some(values) => values[i].seconds,
            None => phone_duration(phone, next),
        };
        let natural_duration = if phone.aspiration {
            natural_duration.min(ASPIRATION_SECONDS)
        } else {
            natural_duration
        };
        let mut duration = natural_duration
            * match phone.length_mark {
                LengthMark::ExtraShort => 0.55,
                LengthMark::Normal => 1.0,
                LengthMark::HalfLong => 1.17,
                LengthMark::Long => 1.35,
            };
        if phone.nucleus() {
            duration *= 1.0 + 0.25 * f64::from(s.emphasis);
            vowels += duration;
        } else {
            duration *= f64::from(articulation);
            consonants += duration;
        }
        lengths.push(duration);
    }
    let Some(target) = s.length.as_ref().map(|length| length.seconds()) else {
        return Ok(lengths);
    };
    let room = target - fixed;
    if free == 0 {
        if room.abs() > 1e-7 {
            return Err("has fixed phone lengths that do not add up to its length".into());
        }
        return Ok(lengths);
    }
    if room < 0.001 * free as f64 - 1e-9 {
        return Err(format!(
            "needs more time for its sounds after the fixed phone lengths and pauses. They take {:.1} ms of {:.1} ms. Shorten a pin or extend the row.",
            fixed * 1000.0, target * 1000.0
        ));
    }

    // For short notes compress the consonants too, leaving at least a third
    // of the available time for the vowel. For long notes let the vowel grow.
    let consonant_time = if vowels > 0.0 {
        consonants.min(room * 0.65)
    } else {
        room
    };
    for (i, (phone, length)) in group.iter().zip(&mut lengths).enumerate() {
        if pinned(phone, group.get(i + 1)).is_none() {
            *length *= if phone.nucleus() {
                (room - consonant_time) / vowels
            } else {
                consonant_time / consonants
            };
        }
    }
    Ok(lengths)
}

fn phone_duration(phone: &Phone, next: Option<&Phone>) -> f64 {
    let ms = match phone.symbol {
        _ if phone.syllabic => 152.0,
        'A' | 'I' | 'O' | 'Y' | 'W' => 142.0,
        'ə' | 'ɚ' => 69.0,
        'ɪ' | 'ʊ' | 'ʌ' => 81.0,
        's' | 'ʃ' | 'ʧ' => 103.0,
        'z' | 'ʒ' | 'ʤ' | 'f' | 'θ' => 80.0,
        'p' | 't' | 'k' => 71.0,
        'n' | 'm' | 'ŋ' | 'l' | 'ɹ' => 68.0,
        'b' | 'd' | 'ɡ' | 'h' | 'j' | 'w' | 'v' | 'ð' => 54.0,
        'ɾ' | 'ʔ' => 36.0,
        _ => 104.0,
    };
    let mut seconds = ms * 0.001;
    if phone.nucleus() {
        seconds *= 1.0 + f64::from(phone.stress) * 0.38;
        if next.is_none_or(|p| p.pause()) || phone.punctuation.is_some() {
            seconds *= 1.42;
        } else if next.is_some_and(|p| "ptkfsθʃʧ".contains(p.symbol)) {
            seconds *= 0.83;
        }
    } else if next.is_some_and(|p| !p.nucleus() && !p.pause()) {
        seconds *= 0.82;
    }
    seconds
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::synthesis::{ipa, Length, PhoneEdit};

    fn score(syllable: Syllable) -> Score {
        Score {
            segments: vec![syllable.into()],
            ..Score::default()
        }
    }

    fn timing<const N: usize>(seconds: [f64; N]) -> [Timing; N] {
        seconds.map(|seconds| Timing {
            seconds,
            register: 55.0,
        })
    }

    fn durations(score: &Score, natural: Option<&[Timing]>) -> Vec<usize> {
        schedule(score, &ipa::parse(score).unwrap(), natural)
            .unwrap()
            .spans
            .iter()
            .map(|span| span.end - span.start)
            .collect()
    }

    #[test]
    fn one_pin_sets_the_stop_and_release_length_for_both_renderers() {
        let score = score(Syllable {
            ipa: "tʰɪl".into(),
            length: Some(Length::Total(0.4)),
            phones: vec![
                PhoneEdit {
                    index: 0,
                    length: Some(0.094),
                    ..PhoneEdit::default()
                },
                PhoneEdit {
                    index: 2,
                    length: Some(0.090),
                    ..PhoneEdit::default()
                },
            ],
            ..Syllable::default()
        });
        let observed = timing([0.090, 0.105, 0.120, 0.040]);
        let samples = [56, 38, 216, 90].map(|ms| ms * SAMPLE_RATE as usize / 1000);
        assert_eq!(durations(&score, None), samples);
        assert_eq!(durations(&score, Some(&observed)), samples);
    }

    #[test]
    fn a_free_release_stays_short_and_model_timing_stays_aligned() {
        let score = score(Syllable {
            ipa: "pʰɑ".into(),
            ..Syllable::default()
        });
        let release = 38 * SAMPLE_RATE as usize / 1000;
        assert_eq!(durations(&score, None)[1], release);
        let observed = timing([0.075, 0.105, 0.120]);
        assert_eq!(durations(&score, Some(&observed)), [1800, release, 2880]);
        let observed = timing([0.075, 0.025, 0.120]);
        assert_eq!(durations(&score, Some(&observed)), [1800, 600, 2880]);
    }

    #[test]
    fn a_very_short_stop_keeps_both_parts_on_the_sample_clock() {
        let mut score = score(Syllable {
            ipa: "kʰ".into(),
            length: Some(Length::Total(0.001)),
            ..Syllable::default()
        });
        score.rate = 4.0;
        let observed = timing([0.1, 0.001]);
        let samples = durations(&score, None);
        assert_eq!(samples.iter().sum::<usize>(), 6);
        assert!(samples.iter().all(|&length| length > 0));
        assert_eq!(durations(&score, Some(&observed)), [5, 1]);
    }

    #[test]
    fn length_marks_scale_tract_and_observed_durations_in_order() {
        let samples = |ipa: &str, natural| {
            durations(
                &score(Syllable {
                    ipa: ipa.into(),
                    ..Syllable::default()
                }),
                natural,
            )[0]
        };
        let observed = timing([0.1]);
        for natural in [None, Some(observed.as_slice())] {
            let marks = ["i\u{0306}", "i", "iˑ", "iː"];
            let lengths = marks.map(|ipa| samples(ipa, natural));
            assert!(lengths.windows(2).all(|pair| pair[0] < pair[1]));
            assert_eq!(lengths[0], samples("ĭ", natural));
            assert_eq!(lengths[3], samples("i:", natural));
        }
    }
}

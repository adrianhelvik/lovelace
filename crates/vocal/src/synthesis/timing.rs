//! Fit articulations into their allotted time. Only a vowel acquires a long
//! sustain. Edits that pin a particular consonant are never squeezed away.

use super::ipa::{LengthMark, Phone};
use super::{validate::MAX_SECONDS, Length, Score, Segment, Syllable, SAMPLE_RATE};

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
    pub aspiration: bool,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Timing {
    pub seconds: f64,
    pub register: f32,
    /// How many times longer the sound may get after the vowel of a long
    /// note. One keeps the observed length.
    pub give: f64,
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
    let rhythm = (observed.is_none() && !score.singing).then(|| speech_rhythm(phones));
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
                // A written turn depends on the allotted duration of
                // its vowel. Don't steal time from it for a longer coda.
                let timed_turn = s.phones.iter().any(|edit| edit.offglide.is_some());
                let weights = rhythm
                    .as_ref()
                    .filter(|_| s.pitch.is_empty() && !timed_turn)
                    .map(|all| &all[offset..offset + group.len()]);
                let mut lengths = fit(group, s, score.voice.articulation, natural, weights)
                    .map_err(|e| format!("{} {e}", score.location(block)))?;
                // A speaker's pace applies only to untimed speech. Preserve
                // written rests, pinned stops and their aspiration together.
                if !score.singing
                    && natural.is_none()
                    && s.pitch.is_empty()
                    && s.length.is_none()
                    && !timed_turn
                {
                    if let Some(profile) = score.voice.profile {
                        for (i, duration) in lengths.iter_mut().enumerate() {
                            if pinned(&group[i], group.get(i + 1)).is_none() {
                                *duration *= profile.duration();
                            }
                        }
                    }
                }
                if natural.is_none() && score.voice.self_contained() {
                    if let Some(note) = score.timed_note(block).filter(|_| !timed_turn) {
                        let next = phones.get(offset + group.len());
                        lengthen_final_sonorant(group, next, note, &mut lengths);
                    }
                }
                lengths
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
                aspiration: phone.aspiration,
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

fn lengthen_final_sonorant(
    group: &[Phone],
    next: Option<&Phone>,
    note: &Syllable,
    lengths: &mut [f64],
) {
    let Some(coda) = group.iter().rposition(|phone| !phone.pause()) else {
        return;
    };
    let Some(vowel) = coda.checked_sub(1) else {
        return;
    };
    let (head, tail) = (&group[vowel], &group[coda]);
    let next = group.get(coda + 1).or(next);
    if !head.vowel()
        || tail.nucleus()
        || tail.word_start
        || tail.length_mark != LengthMark::Normal
        || pinned(head, Some(tail)).is_some()
        || pinned(tail, next).is_some()
        || (tail.punctuation.is_none() && next.is_some_and(|phone| !phone.pause()))
    {
        return;
    }
    let target = match tail.symbol {
        'm' | 'n' | 'ŋ' => 0.145,
        'l' | 'ɹ' => 0.112,
        _ => return,
    };
    let written = note.length.as_ref().expect("a timed note has a length");
    let duration = written.seconds();
    let weight = ((duration - 0.30) / (0.82 - 0.30)).clamp(0.0, 1.0);
    let extra = ((target - lengths[coda]) * weight).max(0.0);
    // Leave vowel time on the last written pitch and retain any pause
    // already accounted for inside the row.
    let available = match written {
        Length::Total(_) => lengths[vowel],
        Length::Notes(notes) => {
            let after_vowel: f64 = lengths[coda..].iter().sum();
            lengths[vowel].min(notes.last().copied().unwrap_or_default() - after_vowel)
        }
    };
    if available - extra >= 0.001 {
        lengths[vowel] -= extra;
        lengths[coda] += extra;
    }
}

/// Lengthen the last spoken syllable, including its closing consonants.
/// Locate it before splitting the score into rows. A row break alone
/// doesn't give the speaker a reason to slow down.
fn speech_rhythm(phones: &[Phone]) -> Vec<f64> {
    let mut weights = vec![1.0; phones.len()];
    let mut offset = 0;
    for clause in phones.split_inclusive(|p| p.pause() || p.punctuation.is_some()) {
        let start = offset;
        offset += clause.len();
        let Some(last) = clause.iter().rposition(Phone::nucleus) else {
            continue;
        };
        let earlier = &clause[..last];
        if !earlier.iter().any(Phone::nucleus) {
            continue;
        }
        // With no stress marks the score doesn't tell us which full
        // vowels are weak. Schwas can still reduce between accents.
        let stressed = clause.iter().any(|phone| phone.stress > 0.0);
        for (i, phone) in clause.iter().enumerate() {
            let next = clause.get(i + 1);
            weights[start + i] = match phone.symbol {
                _ if phone.pause() || phone.aspiration || next.is_some_and(|p| p.aspiration) => 1.0,
                _ if i > last => 1.28,
                // A final vowel without a coda is already long in phone_duration.
                _ if i == last && next.is_some_and(|p| !p.pause()) => 1.37,
                _ if i == last => 1.0,
                _ if phone.stress > 0.0 => 1.0 + 0.09 * f64::from(phone.stress),
                'ə' | 'ɚ' => 0.86,
                _ if phone.nucleus() && stressed => 0.79,
                _ if phone.nucleus() => 1.0,
                'h' => 1.21,
                's' | 'z' | 'ʃ' | 'ʒ' | 'ʧ' | 'ʤ' => 1.0,
                _ => 0.93,
            };
        }
    }
    weights
}

fn fit(
    group: &[Phone],
    s: &Syllable,
    articulation: f32,
    natural: Option<&[Timing]>,
    rhythm: Option<&[f64]>,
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
            None => phone_duration(phone, next) * rhythm.map_or(1.0, |weights| weights[i]),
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

    if let (Some(values), Some(nucleus)) = (natural, group.iter().rposition(Phone::nucleus)) {
        let stretch = ((room - consonants) / vowels.max(0.001)).max(1.0);
        for i in nucleus + 1..group.len() {
            if pinned(&group[i], group.get(i + 1)).is_none() {
                let more = lengths[i] * (stretch.sqrt().min(values[i].give) - 1.0);
                lengths[i] += more;
                consonants += more;
            }
        }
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
            give: 1.0,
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
    fn a_spoken_phrase_lengthens_its_last_vowel_and_coda_across_rows() {
        let word = Syllable {
            ipa: "mˈin".into(),
            ..Syllable::default()
        };
        let mut phrase = score(word.clone());
        phrase.segments.push(word.into());
        let lengths = durations(&phrase, None);
        assert!(lengths[4] > lengths[1]);
        assert!(lengths[5] > lengths[2]);

        // Timing supplied by a model has its own phrasing.
        let observed = timing([0.07; 6]);
        assert_eq!(durations(&phrase, Some(&observed)), [at(0.07); 6]);
        phrase.singing = true;
        let sung = durations(&phrase, None);
        for i in 0..3 {
            assert!(sung[i].abs_diff(sung[i + 3]) <= 1);
        }
    }

    fn sung_coda(ipa: &str, duration: f64) -> Syllable {
        Syllable {
            ipa: ipa.into(),
            pitch: vec![220.0],
            length: Some(Length::Total(duration)),
            ..Syllable::default()
        }
    }

    #[test]
    fn sung_final_sonorants_borrow_from_the_vowel_before_a_pause() {
        for (ipa, target) in [
            ("mɑn", 0.145),
            ("mɑm", 0.145),
            ("mɑŋ", 0.145),
            ("mɑl", 0.112),
            ("mɑɹ", 0.112),
        ] {
            let row = sung_coda(ipa, 0.86);
            let mut phrase = score(row.clone());
            phrase.segments.push(row.into());
            phrase.segments.push(Segment::Rest(0.2));
            let timed = durations(&phrase, None);
            assert_eq!(timed[2], at(0.068), "{ipa} inside a phrase");
            assert_eq!(timed[5], at(target), "{ipa} before a rest");
            assert_eq!(timed[..3].iter().sum::<usize>(), at(0.86));
            assert_eq!(timed[3..6].iter().sum::<usize>(), at(0.86));
            assert_eq!(timed[6], at(0.2));
        }
        let coda = |duration| durations(&score(sung_coda("ɑn", duration)), None)[1];
        assert_eq!(coda(0.25), at(0.068));
        assert!(coda(0.56) > coda(0.25));
        assert!(coda(0.56) < coda(0.86));
        assert_eq!(coda(0.86), at(0.145));
    }

    #[test]
    fn written_and_observed_codas_keep_their_timing() {
        let coda = |row| *durations(&score(row), None).last().unwrap();
        let row = sung_coda("ɑn", 0.86);
        assert_eq!(coda(sung_coda("ɑnˑ", 0.86)), at(0.068 * 1.17));
        let mut syllabic = score(sung_coda("ɑn̩", 0.86));
        let sung = durations(&syllabic, None);
        syllabic.sung = Some(crate::Curve(vec![(0.0, 0.0)]));
        assert_eq!(sung, durations(&syllabic, None));

        let mut pinned = row.clone();
        pinned.phones.push(PhoneEdit {
            index: 1,
            length: Some(0.095),
            ..PhoneEdit::default()
        });
        assert_eq!(coda(pinned), at(0.095));

        let mut diphthong = sung_coda("aʊn", 0.86);
        diphthong.phones.push(PhoneEdit {
            index: 0,
            offglide: Some(0.15),
            ..PhoneEdit::default()
        });
        assert_eq!(coda(diphthong), at(0.068));

        let mut turn = row.clone();
        turn.pitch.push(247.0);
        turn.length = Some(Length::Notes(vec![0.76, 0.10]));
        assert_eq!(coda(turn), at(0.068));

        let mut disabled = score(row.clone());
        disabled.sung = Some(crate::Curve(vec![(0.0, 0.0)]));
        assert_eq!(durations(&disabled, None)[1], at(0.068));
        assert_eq!(
            durations(&score(row), Some(&timing([0.1, 0.05])))[1],
            at(0.05)
        );
    }

    #[test]
    fn a_sound_with_give_takes_a_share_of_a_long_note() {
        let coda = |row: &Syllable, give| {
            let mut observed = timing([0.1, 0.05]);
            observed[1].give = give;
            durations(&score(row.clone()), Some(&observed))[1]
        };
        let row = |seconds| sung_coda("ɑɹ", seconds);
        assert_eq!(coda(&row(0.15), 2.6), at(0.05), "no room to spare");
        assert!(coda(&row(0.4), 2.6) > at(0.05));
        assert!(coda(&row(0.86), 2.6) > coda(&row(0.4), 2.6));
        assert_eq!(coda(&row(3.0), 2.6), at(0.05 * 2.6), "no longer than it may");
        let mut pinned = row(3.0);
        pinned.phones.push(PhoneEdit {
            index: 1,
            length: Some(0.08),
            ..PhoneEdit::default()
        });
        assert_eq!(coda(&pinned, 2.6), at(0.08), "a pin wins");
    }

    #[test]
    fn speech_timing_respects_a_pin_and_the_room_for_a_written_turn() {
        let mut row = Syllable {
            ipa: "aʊ mˈi".into(),
            length: Some(Length::Total(0.4)),
            phones: vec![PhoneEdit {
                index: 1,
                length: Some(0.06),
                ..PhoneEdit::default()
            }],
            ..Syllable::default()
        };
        let spoken = durations(&score(row.clone()), None);
        assert_eq!(spoken.iter().sum::<usize>(), at(0.4));
        assert_eq!(spoken[1], at(0.06));
        row.phones.push(PhoneEdit {
            index: 0,
            offglide: Some(0.13),
            ..PhoneEdit::default()
        });
        let pinned = durations(&score(row), None);
        assert_eq!(pinned.iter().sum::<usize>(), at(0.4));
        assert!(pinned[0] > at(0.13));
        assert_eq!(pinned[1], at(0.06));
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

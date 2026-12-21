//! Pronunciation and musical time meet here. The singer may move an onset,
//! but every named note keeps its place on the original score clock.

use std::ops::Range;

use super::ipa::Phone;
use super::timing::{at, Schedule, Span};
use super::{Length, ResolvedMovement, Score, Segment, SAMPLE_RATE};

#[cfg(test)]
mod tests;

/// The timing used by the renderer, before measuring the resulting waveform.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Performance {
    pub timing: Landmarks,
    pub movements: Vec<ResolvedMovement>,
    pub notices: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Landmarks {
    pub rows: Vec<RowTimes>,
    pub samples: usize,
}

/// Absolute samples, with exclusive ends. A row has a named nucleus only
/// when it contains one vowel or syllabic nasal. A rest or inhale has no phones.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RowTimes {
    pub ipa: String,
    pub start: usize,
    pub beat: usize,
    pub end: usize,
    pub vowel: Option<usize>,
    /// Start of an explicitly timed glide in a single-nucleus row.
    pub offglide: Option<usize>,
    pub coda: Option<usize>,
    pub notes: Vec<usize>,
    pub phones: Vec<Range<usize>>,
}

impl Landmarks {
    pub(super) fn new(
        score: &Score,
        phones: &[Phone],
        schedule: &mut Schedule,
        notices: &mut Vec<String>,
    ) -> Result<Self, String> {
        let Schedule { spans, beats } = schedule;
        lead_consonants(score, phones, spans, beats, notices);
        let mut rows = Vec::with_capacity(beats.len());
        let mut offset = 0;
        for group in phones.chunk_by(|a, b| a.block == b.block) {
            let index = group[0].block;
            let times = &spans[offset..offset + group.len()];
            offset += group.len();
            let mut row = RowTimes {
                start: times[0].start,
                beat: at(beats[index]),
                end: times[times.len() - 1].end,
                ..RowTimes::default()
            };
            if let Segment::Syllable(s) = &score.segments[index] {
                row.ipa.clone_from(&s.ipa);
                let mut nuclei = group.iter().zip(times).filter(|(p, _)| p.nucleus());
                let nucleus = nuclei.next().map(|(_, span)| span);
                let first = nucleus.map(|span| span.start);
                let last = group.iter().rposition(Phone::nucleus).map(|i| times[i].end);
                if nuclei.next().is_none() {
                    row.vowel = first;
                    row.coda = last;
                    row.offglide = nucleus
                        .and_then(|span| span.offglide_samples.map(|length| span.end - length));
                }
                for (p, span) in group.iter().zip(times) {
                    if p.aspiration {
                        row.phones.last_mut().expect("an aspirated stop").end = span.end;
                    } else if !p.pause() {
                        row.phones.push(span.start..span.end);
                    }
                }
                if !s.pitch.is_empty() {
                    row.notes.push(row.beat);
                    if let Some(Length::Notes(lengths)) = &s.length {
                        let mut elapsed = beats[index];
                        for length in lengths.iter().take(lengths.len() - 1) {
                            elapsed += length / f64::from(score.rate);
                            row.notes.push(at(elapsed));
                        }
                    } else {
                        // In an array with one total length, share the entire
                        // sustained part evenly among the pitches.
                        let start = first.unwrap_or(row.start);
                        let end = last.unwrap_or(row.end);
                        row.notes.extend(
                            (1..s.pitch.len()).map(|i| start + (end - start) * i / s.pitch.len()),
                        );
                    }
                    if score.notation.is_some() {
                        row.check_notes()
                            .map_err(|e| format!("{} {e}", score.location(index)))?;
                    }
                }
            }
            rows.push(row);
        }
        Ok(Self {
            samples: spans.last().expect("nonempty pronunciation").end,
            rows,
        })
    }
}

impl RowTimes {
    fn check_notes(&self) -> Result<(), String> {
        let (Some(vowel), Some(coda)) = (self.vowel, self.coda) else {
            return Err(format!(
                "/{}/ needs exactly one vowel or syllabic nasal for a pitched row. Split the syllables across rows.",
                self.ipa
            ));
        };
        for (i, &start) in self.notes.iter().enumerate() {
            let end = self.notes.get(i + 1).copied().unwrap_or(self.end);
            if start >= end {
                return Err(format!(
                    "note({i}) has no time left after fitting the sounds"
                ));
            }
            if end <= vowel {
                return Err(format!(
                    "note({i}) ends {:.1} ms before the vowel can sound. Lengthen the note, shorten the onset or start it earlier.",
                    millis(vowel - end)
                ));
            }
            if start >= coda {
                return Err(format!(
                    "note({i}) starts {:.1} ms after the vowel ends. Lengthen the last note or shorten the closing consonants.",
                    millis(start - coda)
                ));
            }
        }
        Ok(())
    }
}

fn millis(samples: usize) -> f64 {
    samples as f64 * 1000.0 / f64::from(SAMPLE_RATE)
}

/// Move a closing cluster and the following attack as one unit. No pinned
/// duration changes and no more than half the unpinned portion is lent.
fn lead_consonants(
    score: &Score,
    phones: &[Phone],
    spans: &mut [Span],
    beats: &[f64],
    notices: &mut Vec<String>,
) {
    for i in 0..phones.len() {
        let current = phones[i].block;
        if (i > 0 && phones[i - 1].block == current) || phones[i].nucleus() {
            continue;
        }
        let Some(incoming) = score.timed_note(current) else {
            continue;
        };
        let lead = incoming
            .consonant_lead
            .unwrap_or(score.voice.consonant_lead);
        if lead == 0.0 {
            continue;
        }
        let Some(head) = (i..phones.len())
            .take_while(|&j| phones[j].block == current && !phones[j].pause())
            .find(|&j| phones[j].nucleus())
        else {
            continue;
        };
        let beat = spans[i].start;
        let wanted = ((spans[head].start - beat) as f64 * f64::from(lead)).round() as usize;
        let mut advance = 0;
        if let Some(tail) = lending_vowel(score, phones, i, head) {
            let previous = phones[tail].block;
            let outgoing = score.timed_note(previous).unwrap();
            let mut last_note = beats[previous];
            if let Some(Length::Notes(lengths)) = &outgoing.length {
                last_note = beats[current] - lengths.last().unwrap() / f64::from(score.rate);
            }
            let earliest = spans[tail].start.max(at(last_note));
            let unpinned_end = spans[tail].end - spans[tail].offglide_samples.unwrap_or_default();
            let available = unpinned_end.saturating_sub(earliest) / 2;
            advance = available.min(wanted);
            spans[tail].end -= advance;
            for span in &mut spans[tail + 1..head] {
                span.start -= advance;
                span.end -= advance;
            }
            spans[head].start -= advance;
        }
        if advance < wanted {
            notices.push(format!(
                "{} requested {:.1} ms of consonant lead and received {:.1} ms. Its vowel starts {:.1} ms after the beat.",
                score.location(current), millis(wanted), millis(advance), millis(spans[head].start - beat)
            ));
        }
    }
}

fn lending_vowel(score: &Score, phones: &[Phone], first: usize, head: usize) -> Option<usize> {
    let last = first.checked_sub(1)?;
    let previous = phones[last].block;
    score.timed_note(previous)?;
    if phones[last].punctuation.is_some() {
        return None;
    }
    let tail = (0..first)
        .rev()
        .take_while(|&j| phones[j].block == previous && !phones[j].pause())
        .find(|&j| phones[j].nucleus())?;
    let pinned = |index: usize| phones[index].edit.and_then(|edit| edit.length).is_some();
    (!pinned(tail) && !pinned(head)).then_some(tail)
}

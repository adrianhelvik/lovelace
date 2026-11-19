//! Step 1: the notes of the take, with the note edits applied.

use std::ops::Range;

use super::frame_range;
use crate::{Note, NoteEdit};

/// A found note that a note edit cuts keeps its remaining part only when that
/// part is at least this long, in seconds.
const MIN_REMAINDER_SECONDS: f64 = 0.03;

/// Rounding slack when a remainder is compared with the minimum length.
const TIME_ROUNDING: f64 = 1e-9;

/// What a `NoteEdit` sets on a note. A found note has none of it.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoteChange {
    /// True when a note edit defined the note.
    pub edited: bool,
    pub pitch: Option<f32>,
    pub vibrato: Option<f32>,
    pub drift: Option<f32>,
}

/// A note with at least one voiced frame.
#[derive(Debug, Clone)]
pub struct SungNote {
    /// Start and end in seconds.
    pub start: f64,
    pub end: f64,
    /// The frames that belong to the note.
    pub frames: Range<usize>,
    /// Median pitch of the voiced frames, as a MIDI number.
    pub sung: f64,
    pub change: NoteChange,
}

/// A stretch of time that is a note, before its pitch is measured.
#[derive(Debug, Clone, Copy)]
struct Span {
    start: f64,
    end: f64,
    change: NoteChange,
}

/// The notes found in the take, replaced by the note edits where they overlap.
/// The result is in time order and its notes never overlap.
///
/// Edits apply in the order given. When two edits overlap, the later one
/// replaces the part of the earlier one that it covers.
pub fn find_notes(sung: &[Option<f64>], found: &[Note], edits: &[NoteEdit]) -> Vec<SungNote> {
    let mut spans: Vec<Span> = found.iter().filter_map(found_span).collect();
    for edit in edits {
        if let Some(stretch) = edit_span(edit, sung) {
            replace_stretch(&mut spans, stretch);
        }
    }
    spans.sort_by(|a, b| a.start.total_cmp(&b.start));
    remove_overlaps(spans).into_iter().filter_map(|span| measure(span, sung)).collect()
}

fn found_span(note: &Note) -> Option<Span> {
    (note.start.is_finite() && note.end.is_finite() && note.start < note.end).then_some(Span {
        start: note.start,
        end: note.end,
        change: NoteChange::default(),
    })
}

/// The stretch of a note edit. An edit with no length, or with no voiced frame
/// inside, is ignored.
fn edit_span(edit: &NoteEdit, sung: &[Option<f64>]) -> Option<Span> {
    let end = edit.at + edit.length;
    if edit.length.is_nan() || edit.length <= 0.0 || !edit.at.is_finite() || !end.is_finite() {
        return None;
    }
    if !sung[frame_range(edit.at, end, sung.len())].iter().any(Option::is_some) {
        return None;
    }
    Some(Span {
        start: edit.at,
        end,
        change: NoteChange {
            edited: true,
            pitch: edit.pitch.filter(|pitch| pitch.is_finite()),
            vibrato: edit.vibrato.filter(|amount| amount.is_finite()),
            drift: edit.drift.filter(|amount| amount.is_finite()),
        },
    })
}

/// Make `stretch` a note. It replaces what the notes have inside it, and a note
/// that sticks out on either side keeps that part if it is long enough.
fn replace_stretch(spans: &mut Vec<Span>, stretch: Span) {
    let mut kept = Vec::with_capacity(spans.len() + 2);
    for old in spans.drain(..) {
        if old.end <= stretch.start || old.start >= stretch.end {
            kept.push(old);
            continue;
        }
        if old.start < stretch.start {
            kept.extend(remainder(old, old.start, stretch.start));
        }
        if stretch.end < old.end {
            kept.extend(remainder(old, stretch.end, old.end));
        }
    }
    kept.push(stretch);
    *spans = kept;
}

/// The part of `note` from `start` to `end`, when it is long enough to keep.
fn remainder(note: Span, start: f64, end: f64) -> Option<Span> {
    (end - start >= MIN_REMAINDER_SECONDS - TIME_ROUNDING).then_some(Span { start, end, ..note })
}

/// Shorten every note that runs into the next one, so no two notes overlap.
/// The analysis never gives overlapping notes, but a plan stays well formed
/// when it does.
fn remove_overlaps(spans: Vec<Span>) -> Vec<Span> {
    let mut result: Vec<Span> = Vec::with_capacity(spans.len());
    for span in spans {
        if let Some(previous) = result.last_mut() {
            previous.end = previous.end.min(span.start);
        }
        result.push(span);
    }
    result.retain(|span| span.end > span.start);
    result
}

/// The note with its frames and sung pitch. `None` when it has no voiced frame.
fn measure(span: Span, sung: &[Option<f64>]) -> Option<SungNote> {
    let frames = frame_range(span.start, span.end, sung.len());
    let mut voiced: Vec<f64> = sung[frames.clone()].iter().flatten().copied().collect();
    if voiced.is_empty() {
        return None;
    }
    Some(SungNote { start: span.start, end: span.end, frames, sung: median(&mut voiced), change: span.change })
}

/// The middle of `values`, or the mean of the two middle ones. `values` is not
/// empty.
fn median(values: &mut [f64]) -> f64 {
    values.sort_by(f64::total_cmp);
    let middle = values.len() / 2;
    if values.len() % 2 == 1 {
        values[middle]
    } else {
        (values[middle - 1] + values[middle]) / 2.0
    }
}

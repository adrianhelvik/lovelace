//! Step 3: how far every frame moves, smoothed between notes.

use super::smooth::{average, hann_weights};
use super::target::TargetedNote;
use super::frame_time;

/// The shift of every frame that comes from correcting its note, in semitones.
///
/// A frame in a note has the note's offset. A voiced frame outside every note
/// has the offset of the nearest note in time. Then each unbroken run of voiced
/// frames is averaged with a Hann window `glide_seconds` wide, so the offset
/// slides from one note to the next.
pub fn frame_offsets(notes: &[TargetedNote], sung: &[Option<f64>], glide_seconds: f64) -> Vec<f64> {
    let mut offsets = note_offsets(notes, sung);
    let weights = hann_weights(glide_seconds);
    for run in voiced_runs(sung) {
        let smoothed = average(&offsets[run.clone()], &weights);
        offsets[run].copy_from_slice(&smoothed);
    }
    offsets
}

/// The offset of the note that owns each frame, before smoothing.
fn note_offsets(notes: &[TargetedNote], sung: &[Option<f64>]) -> Vec<f64> {
    let mut offsets = vec![0.0; sung.len()];
    let mut owned = vec![false; sung.len()];
    for note in notes {
        for frame in note.note.frames.clone() {
            offsets[frame] = note.offset();
            owned[frame] = true;
        }
    }
    for (frame, offset) in offsets.iter_mut().enumerate() {
        if sung[frame].is_some() && !owned[frame] {
            *offset = nearest_note(notes, frame_time(frame)).map_or(0.0, TargetedNote::offset);
        }
    }
    offsets
}

/// The note closest to `seconds`. When two are equally close, the earlier one.
fn nearest_note(notes: &[TargetedNote], seconds: f64) -> Option<&TargetedNote> {
    let next_index = notes.partition_point(|note| note.note.start <= seconds);
    let previous = next_index.checked_sub(1).map(|index| &notes[index]);
    let next = notes.get(next_index);
    match (previous, next) {
        (Some(previous), Some(next)) => {
            let after_previous = (seconds - previous.note.end).max(0.0);
            let before_next = (next.note.start - seconds).max(0.0);
            Some(if after_previous <= before_next { previous } else { next })
        }
        (previous, next) => previous.or(next),
    }
}

/// The frame ranges in which every frame is voiced, each one as long as it can be.
pub fn voiced_runs(sung: &[Option<f64>]) -> Vec<std::ops::Range<usize>> {
    let mut runs = Vec::new();
    let mut start = None;
    for (frame, pitch) in sung.iter().enumerate() {
        match (pitch.is_some(), start) {
            (true, None) => start = Some(frame),
            (false, Some(first)) => {
                runs.push(first..frame);
                start = None;
            }
            _ => {}
        }
    }
    if let Some(first) = start {
        runs.push(first..sung.len());
    }
    runs
}

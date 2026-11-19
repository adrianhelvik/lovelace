//! Deciding: turn what was sung and a `VocalEdit` into what should sound.
//!
//! The plan works in six steps, and each step is one submodule:
//!
//! 1. [`notes`]: the notes of the take, with the note edits applied.
//! 2. [`target`]: the pitch every note should end up on.
//! 3. [`offset`]: how far every frame moves, smoothed between notes.
//! 4. [`movement`]: the singer's own vibrato and drift, scaled.
//! 5. [`pitch`]: the target fundamental of every frame.
//! 6. [`timbre`]: formant, breath and tension of every frame.
//!
//! Pitches are MIDI numbers with fractions, held in `f64`. Only the result is
//! `f32`.

mod movement;
mod notes;
mod offset;
mod pitch;
mod smooth;
mod target;
mod timbre;

#[cfg(test)]
mod tests;

use std::ops::Range;

use crate::{Analysis, Curve, Plan, PlannedNote, VocalEdit, HOP_SECONDS};

/// Work out the target pitch, formant shift, breath and tension of every frame.
pub fn plan(analysis: &Analysis, edit: &VocalEdit) -> Plan {
    let sung = sung_pitches(&analysis.f0);
    let found = notes::find_notes(&sung, &analysis.notes, &edit.notes);
    let tuning = f64::from(crate::scale::tuning_offset(&analysis.notes, edit.key));
    let notes = target::choose_targets(found, edit, tuning);
    let offsets = offset::frame_offsets(&notes, &sung, f64::from(edit.glide));
    let movement = movement::frame_movement(&notes, &sung, edit);
    let timbre = timbre::frame_timbre(analysis.f0.len(), edit);
    Plan {
        f0: pitch::target_f0(&analysis.f0, &offsets, &movement, &edit.transpose, &edit.bend),
        formant: timbre.formant,
        breath: timbre.breath,
        tension: timbre.tension,
        notes: notes.iter().map(|note| planned_note(note, &edit.transpose)).collect(),
    }
}

/// The note as an editor draws it. The block sits where the note sounds, so
/// its target includes `transpose` at the middle of the note. Both pitches are
/// held to the same limits as the pitch of the frames, so a block never shows
/// a pitch that cannot sound.
fn planned_note(note: &target::TargetedNote, transpose: &Curve) -> PlannedNote {
    let middle = (note.note.start + note.note.end) * 0.5;
    let sung = note.note.sung;
    let wanted = note.target + curve_value(transpose, middle);
    PlannedNote {
        start: note.note.start,
        end: note.note.end,
        sung: sung as f32,
        tuned: pitch::reachable_pitch(sung, note.tuned) as f32,
        target: pitch::reachable_pitch(sung, wanted) as f32,
        edited: note.note.change.edited,
    }
}

/// The time of frame `index`, in seconds.
fn frame_time(index: usize) -> f64 {
    index as f64 * HOP_SECONDS
}

/// Frames that start a hair before a boundary, by rounding of the division,
/// still count as at the boundary.
const FRAME_ROUNDING: f64 = 1e-9;

/// The frames whose time is in `[start, end)`, cut to the `frame_count` frames
/// that exist.
fn frame_range(start: f64, end: f64, frame_count: usize) -> Range<usize> {
    if start.is_nan() || end.is_nan() {
        return 0..0;
    }
    let first = first_frame_from(start, frame_count);
    let after_last = first_frame_from(end, frame_count);
    first..after_last.max(first)
}

/// The index of the first frame at or after `seconds`, never past `frame_count`.
fn first_frame_from(seconds: f64, frame_count: usize) -> usize {
    (seconds / HOP_SECONDS - FRAME_ROUNDING).ceil().clamp(0.0, frame_count as f64) as usize
}

/// The sung pitch of every frame as a MIDI number, `None` for an unvoiced frame.
fn sung_pitches(f0: &[f32]) -> Vec<Option<f64>> {
    f0.iter().map(|&hz| is_voiced(hz).then(|| hz_to_midi(f64::from(hz)))).collect()
}

/// True when `hz` is a frequency. Zero marks an unvoiced frame.
fn is_voiced(hz: f32) -> bool {
    hz.is_finite() && hz > 0.0
}

fn hz_to_midi(hz: f64) -> f64 {
    69.0 + 12.0 * (hz / 440.0).log2()
}

/// `value`, or `fallback` when `value` is not a finite number.
fn finite_or(value: f32, fallback: f64) -> f64 {
    if value.is_finite() {
        f64::from(value)
    } else {
        fallback
    }
}

/// The value of `curve` at `seconds`, or `0.0` when it is not a finite number.
fn curve_value(curve: &Curve, seconds: f64) -> f64 {
    finite_or(curve.at(seconds), 0.0)
}

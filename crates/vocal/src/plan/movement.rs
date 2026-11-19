//! Step 4: the singer's own movement inside a note, scaled.

use super::finite_or;
use super::smooth::{average, hann_weights};
use super::target::TargetedNote;
use crate::VocalEdit;

/// Width of the window that separates slow drift from fast vibrato, in seconds.
const DRIFT_WINDOW_SECONDS: f64 = 0.25;

/// The shift of every frame that comes from scaling vibrato and drift, in
/// semitones. Frames outside every note have none.
///
/// Inside a note, the sung pitch minus the note's centre is the deviation. Its
/// Hann-weighted average over the drift window is the drift, and what remains
/// is the vibrato. Scaling them by `d` and `v` shifts the frame by
/// `(d - 1) * drift + (v - 1) * vibrato`. At `1.0` the singer's movement stays
/// as it was.
pub fn frame_movement(notes: &[TargetedNote], sung: &[Option<f64>], edit: &VocalEdit) -> Vec<f64> {
    let weights = hann_weights(DRIFT_WINDOW_SECONDS);
    let mut movement = vec![0.0; sung.len()];
    for targeted in notes {
        let note = &targeted.note;
        let drift_amount = finite_or(note.change.drift.unwrap_or(edit.drift), 1.0);
        let vibrato_amount = finite_or(note.change.vibrato.unwrap_or(edit.vibrato), 1.0);
        let deviation = deviation_from_centre(&sung[note.frames.clone()], note.sung);
        let drift = average(&deviation, &weights);
        for (n, frame) in note.frames.clone().enumerate() {
            let vibrato = deviation[n] - drift[n];
            movement[frame] = (drift_amount - 1.0) * drift[n] + (vibrato_amount - 1.0) * vibrato;
        }
    }
    movement
}

/// The sung pitch minus `centre`, for every frame of a note. An unvoiced frame
/// inside the note takes the deviation of the voiced frame before it, or of the
/// first voiced frame when it comes first.
fn deviation_from_centre(sung: &[Option<f64>], centre: f64) -> Vec<f64> {
    let first_voiced = sung.iter().flatten().next().map_or(0.0, |pitch| pitch - centre);
    let mut last = first_voiced;
    sung.iter()
        .map(|pitch| {
            if let Some(pitch) = pitch {
                last = pitch - centre;
            }
            last
        })
        .collect()
}

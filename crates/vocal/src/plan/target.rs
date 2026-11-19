//! Step 2: the pitch every note should end up on.

use super::finite_or;
use super::notes::SungNote;
use crate::{Key, Scale, VocalEdit};

/// A note and the pitch it moves to.
#[derive(Debug, Clone)]
pub struct TargetedNote {
    pub note: SungNote,
    /// The pitch the note is tuned to, as a MIDI number, before `harmony`
    /// moves it.
    pub tuned: f64,
    /// The pitch of the note after the edit, as a MIDI number. `transpose` is
    /// not part of it.
    pub target: f64,
}

impl TargetedNote {
    /// How far the whole note moves, in semitones.
    pub fn offset(&self) -> f64 {
        self.target - self.note.sung
    }
}

/// Give every note its target pitch. `tuning` is how far the take sits from
/// concert pitch, in semitones, see [`crate::scale::tuning_offset`].
pub fn choose_targets(notes: Vec<SungNote>, edit: &VocalEdit, tuning: f64) -> Vec<TargetedNote> {
    let key = edit.key.unwrap_or(Key::new(0, Scale::CHROMATIC));
    let tune = finite_or(edit.tune, 0.0);
    notes
        .into_iter()
        .map(|note| {
            let (tuned, in_key) = tuned_pitch(&note, key, tune, tuning);
            let target = with_harmony(tuned, in_key, key, edit.harmony);
            TargetedNote { note, tuned, target }
        })
        .collect()
}

/// The pitch a note is tuned to, and the pitch of the key the note is read as.
///
/// A note edit gives the pitch itself. Without one, the sung pitch moves `tune`
/// of the way to the pitch of the key it is read as. The note is read against
/// the tuning of the take: in a take sung 40 cents sharp, a note 45 cents
/// above D is a D, and it moves down to the D of concert pitch.
fn tuned_pitch(note: &SungNote, key: Key, tune: f64, tuning: f64) -> (f64, i32) {
    if let Some(pitch) = note.change.pitch {
        return (f64::from(pitch), key.snap(pitch).round() as i32);
    }
    let in_key = key.snap((note.sung - tuning) as f32).round();
    (note.sung + tune * (f64::from(in_key) - note.sung), in_key as i32)
}

/// `tuned` moved by `harmony` scale steps from `in_key`, the pitch of the key
/// the note is read as. The note keeps its distance from that pitch, so a note
/// that is slightly out of tune stays so.
fn with_harmony(tuned: f64, in_key: i32, key: Key, harmony: i32) -> f64 {
    if harmony == 0 {
        return tuned;
    }
    tuned + (i64::from(key.step(in_key, harmony)) - i64::from(in_key)) as f64
}

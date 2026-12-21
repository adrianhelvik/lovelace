//! Synthesize a voice from a phonetic score or edit a recorded voice.
//!
//! [`synthesis`] turns one score into speech, song or a continuous transition
//! between them. It shares the timbre processors below with recorded vocals.
//!
//! A take goes through three steps, and each step is one module:
//!
//! ```text
//! audio ──analyze──▶ Analysis ──plan(edit)──▶ Plan ──render──▶ audio
//!                    what was sung            what should sound
//! ```
//!
//! - [`analysis`] listens. It finds the pitch of every 5 ms frame and groups
//!   the frames into notes. It never looks at the edit, so one take is analysed
//!   once however often the edit changes.
//! - [`plan`] decides. Given the analysis and a [`VocalEdit`], it computes the
//!   pitch, formant shift, breath and tension every frame should end up with.
//!   It is arithmetic on curves and touches no audio.
//! - [`render`] sings. It moves the audio to the planned pitch and timbre.
//!
//! [`process`] runs all three for callers that only want the result.
//!
//! # Conventions
//!
//! - **Time** is in seconds from the start of the take.
//! - **Frames** are [`HOP_SECONDS`] apart. Frame `i` describes time
//!   `i * HOP_SECONDS`. Every per-frame array in [`Analysis`] and [`Plan`] has
//!   [`frame_count`] entries.
//! - **Frequency tracks** are in Hz, and `0.0` means the frame is unvoiced
//!   (silence, breath or a consonant).
//! - **Pitches** that a person reads or edits are MIDI note numbers with
//!   fractions: `69.0` is A4 at 440 Hz and `69.5` is 50 cents above it.

pub mod analysis;
pub mod curve;
pub mod plan;
pub mod render;
pub mod scale;
pub mod synthesis;
pub mod testing;

pub use curve::Curve;
pub use scale::{Key, Scale};

/// Distance between two analysis frames, in seconds.
pub const HOP_SECONDS: f64 = 0.005;

/// Lowest and highest fundamental the engine tracks, in Hz (about F#1 to D6).
pub const MIN_F0_HZ: f32 = 45.0;
pub const MAX_F0_HZ: f32 = 1200.0;

/// Number of analysis frames for `samples` samples of audio.
pub fn frame_count(samples: usize, sample_rate: u32) -> usize {
    if samples == 0 {
        return 0;
    }
    (samples as f64 / sample_rate as f64 / HOP_SECONDS).floor() as usize + 1
}

/// Convert a frequency in Hz to a MIDI note number with fractions.
pub fn hz_to_midi(hz: f32) -> f32 {
    69.0 + 12.0 * (hz / 440.0).log2()
}

/// Convert a MIDI note number with fractions to a frequency in Hz.
pub fn midi_to_hz(midi: f32) -> f32 {
    440.0 * 2f32.powf((midi - 69.0) / 12.0)
}

/// What was sung: the result of [`analysis::analyze`].
#[derive(Debug, Clone, PartialEq)]
pub struct Analysis {
    pub sample_rate: u32,
    /// Fundamental frequency per frame, in Hz. `0.0` for an unvoiced frame.
    pub f0: Vec<f32>,
    /// Loudness per frame, as the RMS of the samples around it.
    pub energy: Vec<f32>,
    /// The notes found in `f0`, in time order, never overlapping.
    pub notes: Vec<Note>,
}

/// One sung note: a stretch of voiced frames around one pitch.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Note {
    /// Start and end, in seconds.
    pub start: f64,
    pub end: f64,
    /// The pitch the singer held, as a MIDI note number with fractions. It is
    /// the centre of the note, so vibrato and drift do not move it.
    pub pitch: f32,
}

/// Everything a user can change about a take. The default changes nothing.
///
/// Pitch correction works on notes. For every note it picks a target pitch,
/// then moves the whole note by the difference. The singer's own movement
/// inside the note (vibrato, drift, the slide into the note) stays, scaled by
/// `vibrato` and `drift`.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(default))]
pub struct VocalEdit {
    /// The scale that notes are corrected to. `None` corrects to the nearest
    /// semitone.
    pub key: Option<Key>,
    /// How far each note moves to its target pitch. `0.0` leaves the note where
    /// it was sung and `1.0` puts its centre exactly on the target.
    pub tune: f32,
    /// Seconds a correction takes to slide from one note's amount to the
    /// next. `0.0` jumps, which is the hard "auto-tune" sound.
    pub glide: f32,
    /// Scale of the singer's vibrato. `1.0` keeps it, `0.0` removes it and
    /// `2.0` doubles its depth.
    pub vibrato: f32,
    /// Scale of the singer's slow pitch drift inside a note. `1.0` keeps it and
    /// `0.0` holds each note steady.
    pub drift: f32,
    /// Moves every note this many steps along the scale in `key`, to build a
    /// harmony line from a lead. With no key, a step is a semitone.
    pub harmony: i32,
    /// Shifts the pitch, in semitones.
    pub transpose: Curve,
    /// Bends the pitch line by hand, in semitones. It is added to the pitch of
    /// every frame after everything else, so a point at `+0.5` lifts the line
    /// by 50 cents at that time. Unlike `transpose` it is fine work on the
    /// line itself: it does not move the notes an editor draws.
    pub bend: Curve,
    /// Shifts the formants, in semitones. Positive values sound like a smaller
    /// vocal tract. The pitch does not change.
    pub formant: Curve,
    /// One control from a deeper, darker voice (`-1.0`) to a lighter, brighter
    /// one (`1.0`). It moves formant, breath and tension together and leaves
    /// the pitch alone.
    pub gender: Curve,
    /// Air in the voice. `0.0` leaves it, `1.0` is a whisper.
    pub breath: Curve,
    /// Vocal effort. `-1.0` is soft and dull, `1.0` is pressed and bright.
    pub tension: Curve,
    /// Edits to single notes. They win over the automatic choices above.
    pub notes: Vec<NoteEdit>,
}

impl Default for VocalEdit {
    fn default() -> Self {
        Self {
            key: None,
            tune: 0.0,
            glide: 0.04,
            vibrato: 1.0,
            drift: 1.0,
            harmony: 0,
            transpose: Curve::default(),
            bend: Curve::default(),
            formant: Curve::default(),
            gender: Curve::default(),
            breath: Curve::default(),
            tension: Curve::default(),
            notes: Vec::new(),
        }
    }
}

impl VocalEdit {
    /// True when the edit changes nothing, so the audio can pass untouched.
    pub fn is_neutral(&self) -> bool {
        self.tune == 0.0
            && self.vibrato == 1.0
            && self.drift == 1.0
            && self.harmony == 0
            && self.transpose.is_zero()
            && self.bend.is_zero()
            && self.formant.is_zero()
            && self.gender.is_zero()
            && self.breath.is_zero()
            && self.tension.is_zero()
            && self.notes.iter().all(NoteEdit::is_neutral)
    }
}

/// An edit to one stretch of the take.
///
/// The stretch is given in time, not as "note number 7", so the edit means the
/// same thing after the take is analysed again. The stretch becomes one note:
/// it replaces whatever notes the analysis found inside it. Two edits next to
/// each other therefore split a note, and one edit across two notes joins them.
#[derive(Debug, Clone, PartialEq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(default))]
pub struct NoteEdit {
    /// Start of the stretch, in seconds.
    pub at: f64,
    /// Length of the stretch, in seconds.
    pub length: f64,
    /// The pitch this note is moved to, as a MIDI note number with fractions.
    /// `None` leaves the choice to `VocalEdit::tune`.
    pub pitch: Option<f32>,
    /// Replaces `VocalEdit::vibrato` for this note.
    pub vibrato: Option<f32>,
    /// Replaces `VocalEdit::drift` for this note.
    pub drift: Option<f32>,
}

impl NoteEdit {
    fn is_neutral(&self) -> bool {
        self.pitch.is_none() && self.vibrato.is_none() && self.drift.is_none()
    }
}

/// What should sound: the result of [`plan::plan`]. Every array has one entry
/// per analysis frame.
#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    /// Target fundamental per frame, in Hz. `0.0` exactly where the analysis is
    /// unvoiced.
    pub f0: Vec<f32>,
    /// Formant scale per frame. `1.0` leaves the formants, `1.19` moves them up
    /// three semitones.
    pub formant: Vec<f32>,
    /// Breath per frame, `0.0` to `1.0`.
    pub breath: Vec<f32>,
    /// Tension per frame, `-1.0` to `1.0`.
    pub tension: Vec<f32>,
    /// The notes the plan worked with, for an editor to draw.
    pub notes: Vec<PlannedNote>,
}

/// One note as the plan sees it: where it was sung and where it is going.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct PlannedNote {
    pub start: f64,
    pub end: f64,
    /// The sung centre pitch, as a MIDI note number with fractions.
    pub sung: f32,
    /// The pitch the note is tuned to, before `harmony` and `transpose` move
    /// it. This is the pitch a [`NoteEdit`] sets.
    pub tuned: f32,
    /// The centre pitch that sounds: `tuned` moved by `harmony` and by
    /// `transpose` at the middle of the note. `bend` is not part of it.
    pub target: f32,
    /// True when a [`NoteEdit`] defined this note.
    pub edited: bool,
}

/// Apply `edit` to a take. `channels` holds one buffer per channel, all the
/// same length. The result has the same shape.
///
/// The pitch is tracked on the sum of the channels, and every channel gets the
/// same treatment, so a stereo take keeps its image.
pub fn process(channels: &[Vec<f32>], sample_rate: u32, edit: &VocalEdit) -> Vec<Vec<f32>> {
    if edit.is_neutral() || channels.is_empty() {
        return channels.to_vec();
    }
    let analysis = analysis::analyze(&mono(channels), sample_rate);
    let plan = plan::plan(&analysis, edit);
    render::render(channels, sample_rate, &analysis, &plan)
}

/// Average the channels into one buffer for analysis. When the channels
/// differ in length, the result is as long as the shortest.
pub fn mono(channels: &[Vec<f32>]) -> Vec<f32> {
    match channels {
        [] => Vec::new(),
        [only] => only.clone(),
        _ => {
            let scale = 1.0 / channels.len() as f32;
            let length = channels.iter().map(Vec::len).min().unwrap_or(0);
            (0..length)
                .map(|i| channels.iter().map(|c| c[i]).sum::<f32>() * scale)
                .collect()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_edit_is_neutral() {
        assert!(VocalEdit::default().is_neutral());
    }

    #[test]
    fn an_edit_with_only_a_region_and_no_change_is_neutral() {
        let edit = VocalEdit {
            notes: vec![NoteEdit { at: 1.0, length: 0.5, ..NoteEdit::default() }],
            ..VocalEdit::default()
        };
        assert!(edit.is_neutral());
    }

    #[test]
    fn a_bend_makes_the_edit_active() {
        let edit = VocalEdit { bend: Curve(vec![(1.0, 0.0), (1.1, 0.3), (1.2, 0.0)]), ..VocalEdit::default() };
        assert!(!edit.is_neutral());
    }

    #[test]
    fn a_note_pitch_makes_the_edit_active() {
        let edit = VocalEdit {
            notes: vec![NoteEdit { at: 1.0, length: 0.5, pitch: Some(62.0), ..NoteEdit::default() }],
            ..VocalEdit::default()
        };
        assert!(!edit.is_neutral());
    }

    #[test]
    fn mono_of_channels_that_differ_in_length_is_as_long_as_the_shortest() {
        assert_eq!(mono(&[vec![0.2, 0.4], vec![0.4]]), vec![0.3]);
    }

    #[test]
    fn midi_and_hz_convert_both_ways() {
        assert!((midi_to_hz(69.0) - 440.0).abs() < 1e-3);
        assert!((hz_to_midi(880.0) - 81.0).abs() < 1e-4);
    }

    #[test]
    fn frame_count_covers_the_last_sample() {
        // One second at 5 ms per frame: frames 0..=200.
        assert_eq!(frame_count(44_100, 44_100), 201);
        assert_eq!(frame_count(0, 44_100), 0);
    }
}

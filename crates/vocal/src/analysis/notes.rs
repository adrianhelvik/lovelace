//! Notes from the pitch track.
//!
//! A note is a stretch of voiced frames around one pitch. The segmenter works
//! on the pitch in semitones and follows four rules:
//!
//! 1. **Runs.** Voiced frames that follow each other form a run. A gap of up
//!    to [`LONGEST_BRIDGED_GAP`] unvoiced frames inside a run is bridged, with
//!    the pitch drawn straight across it. Any longer gap ends the run, and a
//!    note never crosses it.
//! 2. **Changes of pitch.** For every frame of a run, the mean pitch of the
//!    next [`SIDE_SECONDS`] minus the mean pitch of the previous
//!    [`SIDE_SECONDS`] gives the step at that frame. A held note gives a small
//!    step, even with vibrato, because each side spans about one vibrato
//!    cycle and its mean is near the centre. A change of note gives a step
//!    close to the interval sung. Where the step peaks above
//!    [`SMALLEST_STEP`], a note ends and the next one starts.
//! 3. **Short pieces.** A piece shorter than [`SHORTEST_NOTE_SECONDS`] joins
//!    the neighbour nearer in pitch. A run shorter than that is no note.
//!    Neighbours whose pitches differ by less than [`SMALLEST_INTERVAL`] are
//!    joined too.
//! 4. **Pitch.** A note's pitch is the median of its frame pitches over its
//!    stable part, which leaves out the frames at both ends where the voice
//!    slides in and out. A median ignores vibrato and drift, as in Tony
//!    (Mauch et al., "Computer-aided melody note transcription using the Tony
//!    software", TENOR 2015).
//!
//! A cut needs [`SIDE_SECONDS`] of voiced frames on both sides. Notes sung
//! faster than that, and a short note at the start or end of a run, are
//! therefore not split from their neighbours.

use crate::{hz_to_midi, Note, HOP_SECONDS};

/// Longest gap of unvoiced frames inside a run.
const LONGEST_BRIDGED_GAP: usize = 3;
/// Length of the stretch averaged on each side of a frame, in seconds.
const SIDE_SECONDS: f64 = 0.15;
/// Smallest change of mean pitch that starts a new note, in semitones.
const SMALLEST_STEP: f32 = 0.5;
/// Smallest pitch difference between two notes that touch, in semitones.
const SMALLEST_INTERVAL: f32 = 0.35;
/// Shortest note, in seconds.
const SHORTEST_NOTE_SECONDS: f64 = 0.06;
/// Frames left out at each end of a note when its pitch is taken, at most.
/// It covers the slide between two notes sung legato.
const SLIDE_FRAMES: usize = 8;

/// Group the voiced frames of `f0` into notes.
pub fn find_notes(f0: &[f32]) -> Vec<Note> {
    let shortest = frames_in(SHORTEST_NOTE_SECONDS);
    let mut notes = Vec::new();
    for run in voiced_runs(f0) {
        if run.pitches.len() < shortest {
            continue;
        }
        let mut pieces = split_at_steps(&run.pitches);
        join_short_and_close_pieces(&mut pieces, &run.pitches, shortest);
        for piece in pieces {
            notes.push(Note {
                start: (run.start + piece.start) as f64 * HOP_SECONDS,
                end: (run.start + piece.end) as f64 * HOP_SECONDS,
                pitch: stable_pitch(&run.pitches[piece.start..piece.end]),
            });
        }
    }
    notes
}

fn frames_in(seconds: f64) -> usize {
    (seconds / HOP_SECONDS).round() as usize
}

/// Frames that follow each other with a pitch, in semitones.
struct Run {
    /// Index of the first frame.
    start: usize,
    /// Pitch of every frame from `start` on, as a MIDI note number.
    pitches: Vec<f32>,
}

/// The runs of voiced frames, with short gaps bridged.
fn voiced_runs(f0: &[f32]) -> Vec<Run> {
    let mut runs: Vec<Run> = Vec::new();
    let mut last_voiced: Option<usize> = None;
    for (frame, &hz) in f0.iter().enumerate() {
        if hz <= 0.0 || !hz.is_finite() {
            continue;
        }
        let pitch = hz_to_midi(hz);
        match (last_voiced, runs.last_mut()) {
            (Some(last), Some(run)) if frame - last <= LONGEST_BRIDGED_GAP + 1 => {
                let before = run.pitches.last().copied().unwrap_or(pitch);
                let gap = frame - last;
                for step in 1..gap {
                    run.pitches.push(before + (pitch - before) * step as f32 / gap as f32);
                }
                run.pitches.push(pitch);
            }
            _ => runs.push(Run { start: frame, pitches: vec![pitch] }),
        }
        last_voiced = Some(frame);
    }
    runs
}

/// A stretch of a run, as frame indices `start..end` into its pitches.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Piece {
    start: usize,
    end: usize,
}

impl Piece {
    fn len(&self) -> usize {
        self.end - self.start
    }
}

/// Cut a run where its mean pitch steps.
fn split_at_steps(pitches: &[f32]) -> Vec<Piece> {
    let side = frames_in(SIDE_SECONDS);
    let steps = steps_per_frame(pitches, side);

    // A cut needs a full side on both sides. With fewer frames, the mean of a
    // side follows the vibrato instead of the note.
    let mut cuts = Vec::new();
    for frame in side..pitches.len().saturating_sub(side - 1) {
        let size = steps[frame].abs();
        if size < SMALLEST_STEP {
            continue;
        }
        let low = frame.saturating_sub(side);
        let high = (frame + side).min(pitches.len() - 1);
        // A peak is the largest step within one side's length. On a tie, the
        // first frame wins.
        let is_peak = (low..=high).all(|other| {
            let other_size = steps[other].abs();
            other_size < size || (other_size == size && other >= frame)
        });
        if is_peak {
            cuts.push(frame);
        }
    }

    let mut pieces = Vec::with_capacity(cuts.len() + 1);
    let mut start = 0;
    for cut in cuts {
        pieces.push(Piece { start, end: cut });
        start = cut;
    }
    pieces.push(Piece { start, end: pitches.len() });
    pieces
}

/// For every frame, the mean pitch of up to `side` frames from it on, minus
/// the mean pitch of up to `side` frames before it. At either end of the run,
/// a side holds what is there. A frame with an empty side has a step of 0.
fn steps_per_frame(pitches: &[f32], side: usize) -> Vec<f32> {
    let mut running = Vec::with_capacity(pitches.len() + 1);
    running.push(0.0f64);
    for &p in pitches {
        running.push(running.last().copied().unwrap_or(0.0) + p as f64);
    }
    let mean = |from: usize, to: usize| (running[to] - running[from]) / (to - from) as f64;
    (0..pitches.len())
        .map(|frame| {
            if frame == 0 {
                return 0.0;
            }
            let before = mean(frame.saturating_sub(side), frame);
            let after = mean(frame, (frame + side).min(pitches.len()));
            (after - before) as f32
        })
        .collect()
}

/// Join every piece shorter than `shortest` frames to its neighbour nearer in
/// pitch, then join neighbours closer than [`SMALLEST_INTERVAL`].
fn join_short_and_close_pieces(pieces: &mut Vec<Piece>, pitches: &[f32], shortest: usize) {
    let pitch_of = |piece: &Piece| stable_pitch(&pitches[piece.start..piece.end]);
    while pieces.len() > 1 {
        let Some(short) = (0..pieces.len()).filter(|&i| pieces[i].len() < shortest).min_by_key(|&i| pieces[i].len())
        else {
            break;
        };
        let own = pitch_of(&pieces[short]);
        let distance = |i: usize| (pitch_of(&pieces[i]) - own).abs();
        let neighbour = match (short.checked_sub(1), (short + 1 < pieces.len()).then_some(short + 1)) {
            (Some(before), Some(after)) if distance(after) < distance(before) => after,
            (Some(before), _) => before,
            (None, Some(after)) => after,
            (None, None) => break,
        };
        join(pieces, short.min(neighbour));
    }
    let mut index = 0;
    while index + 1 < pieces.len() {
        if (pitch_of(&pieces[index]) - pitch_of(&pieces[index + 1])).abs() < SMALLEST_INTERVAL {
            join(pieces, index);
        } else {
            index += 1;
        }
    }
}

/// Join piece `index` and the piece after it.
fn join(pieces: &mut Vec<Piece>, index: usize) {
    let next = pieces.remove(index + 1);
    pieces[index].end = next.end;
}

/// The median pitch of a note without the frames at its ends.
fn stable_pitch(pitches: &[f32]) -> f32 {
    let trim = SLIDE_FRAMES.min(pitches.len() / 5);
    let mut stable = pitches[trim..pitches.len() - trim].to_vec();
    median(&mut stable)
}

fn median(values: &mut [f32]) -> f32 {
    if values.is_empty() {
        return 0.0;
    }
    values.sort_by(f32::total_cmp);
    let middle = values.len() / 2;
    if values.len() % 2 == 1 {
        values[middle]
    } else {
        0.5 * (values[middle - 1] + values[middle])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::midi_to_hz;

    fn track(segments: &[(usize, f32)]) -> Vec<f32> {
        segments
            .iter()
            .flat_map(|&(frames, midi)| std::iter::repeat_n(if midi > 0.0 { midi_to_hz(midi) } else { 0.0 }, frames))
            .collect()
    }

    #[test]
    fn a_short_dropout_inside_a_note_does_not_split_it() {
        let notes = find_notes(&track(&[(10, 0.0), (40, 60.0), (2, 0.0), (40, 60.0), (10, 0.0)]));
        assert_eq!(notes.len(), 1, "{notes:?}");
    }

    #[test]
    fn a_step_of_a_semitone_splits_a_run() {
        let notes = find_notes(&track(&[(60, 60.0), (60, 61.0)]));
        assert_eq!(notes.len(), 2, "{notes:?}");
        assert!((notes[0].end - 0.3).abs() < 1e-9);
        assert!((notes[1].pitch - 61.0).abs() < 1e-4);
    }

    #[test]
    fn a_run_shorter_than_the_shortest_note_is_dropped() {
        assert!(find_notes(&track(&[(10, 0.0), (8, 60.0), (10, 0.0)])).is_empty());
    }
}

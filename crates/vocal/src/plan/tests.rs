//! Tests of the plan. Pitches are MIDI numbers and tolerances are in cents.

use super::smooth::{average, hann_weights};
use super::*;
use crate::{hz_to_midi, midi_to_hz, Curve, Key, Note, NoteEdit, Scale};

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

/// The pitch of a sound at a time, as a MIDI number.
type Pitch = Box<dyn Fn(f64) -> f32>;

fn steady(midi: f32) -> Pitch {
    Box::new(move |_| midi)
}

/// A pitch that swings `depth` semitones either way of `centre`, `hz` times a second.
fn vibrato(centre: f32, depth: f32, hz: f64) -> Pitch {
    Box::new(move |t| centre + depth * (2.0 * std::f64::consts::PI * hz * t).sin() as f32)
}

/// A pitch that rises `rate` semitones a second, from `from` at time `start`,
/// with a vibrato on top.
fn rising_with_vibrato(from: f32, rate: f32, start: f64, depth: f32, hz: f64) -> Pitch {
    Box::new(move |t| {
        from + rate * (t - start) as f32 + depth * (2.0 * std::f64::consts::PI * hz * t).sin() as f32
    })
}

/// A take of `total_seconds`. Each part is voiced from its start to its end at
/// the pitch its function gives. The analysis lists every part as a note.
fn take(total_seconds: f64, parts: Vec<(f64, f64, Pitch)>) -> Analysis {
    let frames = (total_seconds / HOP_SECONDS).round() as usize + 1;
    let mut f0 = vec![0.0; frames];
    let mut notes = Vec::new();
    for (start, end, pitch) in &parts {
        for (i, hz) in f0.iter_mut().enumerate() {
            let t = frame_time(i);
            if t >= start - 1e-9 && t < end - 1e-9 {
                *hz = midi_to_hz(pitch(t));
            }
        }
        notes.push(Note { start: *start, end: *end, pitch: pitch((start + end) / 2.0) });
    }
    Analysis { sample_rate: 44_100, f0, energy: vec![0.1; frames], notes }
}

fn a_minor() -> Option<Key> {
    Key::parse("A minor")
}

fn frame_at(seconds: f64) -> usize {
    (seconds / HOP_SECONDS).round() as usize
}

fn sung_midi(analysis: &Analysis, frame: usize) -> f32 {
    hz_to_midi(analysis.f0[frame])
}

fn planned_midi(plan: &Plan, frame: usize) -> f32 {
    hz_to_midi(plan.f0[frame])
}

/// How far the plan moved `frame`, in semitones.
fn shift_at(analysis: &Analysis, plan: &Plan, frame: usize) -> f32 {
    planned_midi(plan, frame) - sung_midi(analysis, frame)
}

fn voiced_frames(analysis: &Analysis, seconds: std::ops::Range<f64>) -> Vec<usize> {
    (frame_at(seconds.start)..frame_at(seconds.end)).filter(|&i| analysis.f0[i] > 0.0).collect()
}

#[track_caller]
fn assert_cents(actual_midi: f32, expected_midi: f32, tolerance_cents: f32) {
    let cents = (actual_midi - expected_midi) * 100.0;
    assert!(
        cents.abs() <= tolerance_cents,
        "expected {expected_midi}, got {actual_midi}, which is {cents:.3} cents away (limit {tolerance_cents})"
    );
}

/// Every frame of `frames` is at `expected_midi` in the plan.
#[track_caller]
fn assert_all_at(plan: &Plan, frames: &[usize], expected_midi: f32, tolerance_cents: f32) {
    assert!(!frames.is_empty(), "no voiced frames to check");
    for &frame in frames {
        assert_cents(planned_midi(plan, frame), expected_midi, tolerance_cents);
    }
}

/// The result has the shape and the ranges the contract promises, with no NaN.
#[track_caller]
fn assert_well_formed(analysis: &Analysis, plan: &Plan) {
    let n = analysis.f0.len();
    assert_eq!(plan.f0.len(), n);
    assert_eq!(plan.formant.len(), n);
    assert_eq!(plan.breath.len(), n);
    assert_eq!(plan.tension.len(), n);
    for i in 0..n {
        let voiced = analysis.f0[i].is_finite() && analysis.f0[i] > 0.0;
        if voiced {
            assert!((40.0..=2000.0).contains(&plan.f0[i]), "frame {i}: {} Hz", plan.f0[i]);
        } else {
            assert_eq!(plan.f0[i], 0.0, "frame {i} is unvoiced");
        }
        assert!(plan.formant[i].is_finite() && plan.formant[i] > 0.0);
        assert!((0.0..=1.0).contains(&plan.breath[i]));
        assert!((-1.0..=1.0).contains(&plan.tension[i]));
    }
    for note in &plan.notes {
        assert!(note.start.is_finite() && note.end.is_finite() && note.start < note.end);
        assert!(note.sung.is_finite() && note.target.is_finite());
    }
    for pair in plan.notes.windows(2) {
        assert!(pair[0].end <= pair[1].start, "notes overlap: {pair:?}");
    }
}

fn with(configure: impl FnOnce(&mut VocalEdit)) -> VocalEdit {
    let mut edit = VocalEdit::default();
    configure(&mut edit);
    edit
}

fn note_edit(at: f64, length: f64) -> NoteEdit {
    NoteEdit { at, length, ..NoteEdit::default() }
}

/// One note at `midi` from 0.2 s to 1.0 s, in a take of 1.2 s.
fn one_note(midi: f32) -> Analysis {
    take(1.2, vec![(0.2, 1.0, steady(midi))])
}

// ---------------------------------------------------------------------------
// The default edit and unvoiced frames
// ---------------------------------------------------------------------------

#[test]
fn the_default_edit_returns_the_sung_pitch_exactly() {
    let analysis = take(
        2.0,
        vec![(0.2, 0.9, vibrato(69.3, 0.4, 6.0)), (0.9, 1.5, rising_with_vibrato(64.2, 0.5, 0.9, 0.2, 5.5))],
    );
    let plan = plan(&analysis, &VocalEdit::default());
    assert_eq!(plan.f0, analysis.f0);
    assert!(plan.formant.iter().all(|&x| x == 1.0));
    assert!(plan.breath.iter().all(|&x| x == 0.0));
    assert!(plan.tension.iter().all(|&x| x == 0.0));
    assert_well_formed(&analysis, &plan);
}

#[test]
fn a_key_without_tune_returns_the_sung_pitch_exactly() {
    let analysis = take(1.5, vec![(0.2, 1.4, vibrato(61.4, 0.3, 6.0))]);
    let plan = plan(&analysis, &with(|e| e.key = a_minor()));
    assert_eq!(plan.f0, analysis.f0);
}

#[test]
fn unvoiced_frames_stay_zero_under_every_edit() {
    let analysis = take(2.0, vec![(0.3, 0.8, steady(61.4)), (1.0, 1.7, vibrato(69.3, 0.3, 6.0))]);
    let edits = [
        VocalEdit::default(),
        with(|e| {
            e.key = a_minor();
            e.tune = 1.0;
            e.glide = 0.2;
        }),
        with(|e| {
            e.harmony = 3;
            e.transpose = Curve::constant(7.0);
        }),
        with(|e| {
            e.transpose = Curve(vec![(0.0, -30.0), (2.0, 30.0)]);
            e.formant = Curve::constant(5.0);
            e.breath = Curve::constant(1.0);
        }),
        with(|e| e.notes = vec![NoteEdit { pitch: Some(80.0), ..note_edit(0.0, 2.0) }]),
        with(|e| {
            e.vibrato = 0.0;
            e.drift = 0.0;
            e.tune = 1.0;
        }),
    ];
    for edit in &edits {
        let plan = plan(&analysis, edit);
        assert_well_formed(&analysis, &plan);
        for i in 0..analysis.f0.len() {
            if analysis.f0[i] == 0.0 {
                assert_eq!(plan.f0[i], 0.0);
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Tuning
// ---------------------------------------------------------------------------

#[test]
fn tune_one_puts_a_note_on_the_nearest_pitch_of_the_key() {
    let analysis = take(1.2, vec![(0.1, 0.5, steady(69.30)), (0.6, 1.0, steady(61.4))]);
    let plan = plan(&analysis, &with(|e| {
        e.key = a_minor();
        e.tune = 1.0;
    }));
    assert_all_at(&plan, &voiced_frames(&analysis, 0.1..0.5), 69.0, 0.05);
    // C# is not in A minor. D (62) is 0.6 away and C (60) is 1.4 away.
    assert_all_at(&plan, &voiced_frames(&analysis, 0.6..1.0), 62.0, 0.05);
}

#[test]
fn tune_one_picks_the_lower_pitch_when_the_key_has_a_tie() {
    // The long A and E show that the take is in tune. 61.0 then lies exactly
    // between C (60) and D (62) in A minor.
    let analysis = take(2.6, vec![(0.1, 1.0, steady(69.0)), (1.1, 2.0, steady(64.0)), (2.1, 2.5, steady(61.0))]);
    let plan = plan(&analysis, &with(|e| {
        e.key = a_minor();
        e.tune = 1.0;
    }));
    assert_all_at(&plan, &voiced_frames(&analysis, 2.1..2.5), 60.0, 0.05);
}

#[test]
fn a_take_sung_sharp_is_read_against_its_own_tuning() {
    // Every note is 45 to 55 cents above concert pitch: the singer sings
    // A, A, C, E, half a semitone sharp. Each pitch rounded on its own would
    // read the two A's as A and A#.
    let analysis = take(
        2.2,
        vec![(0.1, 0.5, steady(57.45)), (0.6, 1.0, steady(57.55)), (1.1, 1.5, steady(60.5)), (1.6, 2.0, steady(64.48))],
    );
    let plan = plan(&analysis, &with(|e| e.tune = 1.0));
    let targets: Vec<f32> = plan.notes.iter().map(|note| note.target).collect();
    assert_eq!(targets[1] - targets[0], 0.0, "the two A's must stay one note, and the targets are {targets:?}");
    assert_eq!(targets[2] - targets[1], 3.0, "A to C is three semitones, and the targets are {targets:?}");
    assert_eq!(targets[3] - targets[2], 4.0, "C to E is four semitones, and the targets are {targets:?}");
}

#[test]
fn a_singer_who_is_sharp_on_some_notes_and_flat_on_others_is_read_note_by_note() {
    // A, C, E and D of A minor, sung 30 sharp, 40 flat, 25 sharp and 30 flat.
    // No one tuning explains that, so each note goes to the pitch nearest to it.
    let analysis = take(
        2.2,
        vec![(0.1, 0.5, steady(45.3)), (0.6, 1.0, steady(47.6)), (1.1, 1.5, steady(52.25)), (1.6, 2.0, steady(49.7))],
    );
    let plan = plan(&analysis, &with(|e| {
        e.key = a_minor();
        e.tune = 1.0;
    }));
    let targets: Vec<f32> = plan.notes.iter().map(|note| note.target).collect();
    assert_eq!(targets, vec![45.0, 48.0, 52.0, 50.0]);
}

#[test]
fn a_take_sung_flat_in_a_key_lands_on_the_notes_the_singer_meant() {
    // A, C, E and D of A minor, all 40 to 55 cents flat. Rounded on its own,
    // the flat C (59.45) is nearer to B, which is also in the key.
    let analysis = take(
        2.2,
        vec![(0.1, 0.5, steady(56.6)), (0.6, 1.0, steady(59.45)), (1.1, 1.5, steady(63.55)), (1.6, 2.0, steady(61.6))],
    );
    let plan = plan(&analysis, &with(|e| {
        e.key = a_minor();
        e.tune = 1.0;
    }));
    let targets: Vec<f32> = plan.notes.iter().map(|note| note.target).collect();
    assert_eq!(targets, vec![57.0, 60.0, 64.0, 62.0]);
}

#[test]
fn tune_half_moves_a_note_half_way() {
    let analysis = take(1.2, vec![(0.1, 0.5, steady(69.30)), (0.6, 1.0, steady(61.4))]);
    let plan = plan(&analysis, &with(|e| {
        e.key = a_minor();
        e.tune = 0.5;
    }));
    assert_all_at(&plan, &voiced_frames(&analysis, 0.1..0.5), 69.15, 0.05);
    assert_all_at(&plan, &voiced_frames(&analysis, 0.6..1.0), 61.7, 0.05);
}

#[test]
fn tune_zero_leaves_a_note_where_it_was_sung() {
    let analysis = one_note(61.4);
    let plan = plan(&analysis, &with(|e| e.key = a_minor()));
    assert_all_at(&plan, &voiced_frames(&analysis, 0.2..1.0), 61.4, 0.05);
}

#[test]
fn without_a_key_tune_one_rounds_to_the_nearest_semitone() {
    // The long first note shows that the take is in tune.
    let analysis = take(
        2.5,
        vec![(0.1, 1.2, steady(60.0)), (1.3, 1.6, steady(62.3)), (1.7, 2.0, steady(62.7)), (2.1, 2.4, steady(61.5))],
    );
    let plan = plan(&analysis, &with(|e| e.tune = 1.0));
    assert_all_at(&plan, &voiced_frames(&analysis, 1.3..1.6), 62.0, 0.05);
    assert_all_at(&plan, &voiced_frames(&analysis, 1.7..2.0), 63.0, 0.05);
    // 61.5 is a tie, and the lower pitch wins.
    assert_all_at(&plan, &voiced_frames(&analysis, 2.1..2.4), 61.0, 0.05);
}

#[test]
fn the_sung_pitch_of_a_note_is_the_median_of_its_frames() {
    // One frame in five is far off. The median ignores them.
    let wobble: Pitch = Box::new(|t| if ((t / HOP_SECONDS).round() as usize).is_multiple_of(5) { 75.0 } else { 69.3 });
    let analysis = take(1.2, vec![(0.2, 1.0, wobble)]);
    let plan = plan(&analysis, &with(|e| {
        e.key = a_minor();
        e.tune = 1.0;
    }));
    assert_cents(plan.notes[0].sung, 69.3, 0.01);
    assert_cents(plan.notes[0].target, 69.0, 0.01);
}

// ---------------------------------------------------------------------------
// Movement inside a note
// ---------------------------------------------------------------------------

#[test]
fn a_corrected_note_keeps_its_vibrato() {
    let analysis = take(1.5, vec![(0.2, 1.2, vibrato(69.3, 0.4, 6.0))]);
    let plan = plan(&analysis, &with(|e| {
        e.key = a_minor();
        e.tune = 1.0;
    }));
    let note = plan.notes[0];
    assert_cents(note.target, 69.0, 0.05);
    let frames = voiced_frames(&analysis, 0.2..1.2);
    for &i in &frames {
        let before = sung_midi(&analysis, i) - note.sung;
        let after = planned_midi(&plan, i) - note.target;
        assert_cents(after, before, 0.05);
    }
    // The vibrato is there to keep: it swings by more than 60 cents.
    let widest = frames.iter().map(|&i| (planned_midi(&plan, i) - 69.0).abs()).fold(0.0, f32::max);
    assert!(widest > 0.35, "vibrato depth {widest}");
}

#[test]
fn vibrato_zero_removes_the_fast_movement_and_keeps_the_slow_drift() {
    // A slow rise of 0.3 semitones a second with an 8 Hz vibrato of 30 cents.
    // A Hann window 0.25 s wide has its first zero at 8 Hz.
    let analysis = take(1.6, vec![(0.2, 1.4, rising_with_vibrato(69.0, 0.3, 0.2, 0.3, 8.0))]);
    let plan = plan(&analysis, &with(|e| e.vibrato = 0.0));
    // Away from the ends of the note, the result is the slow rise alone.
    for i in voiced_frames(&analysis, 0.35..1.25) {
        let rise = 69.0 + 0.3 * (frame_time(i) as f32 - 0.2);
        assert_cents(planned_midi(&plan, i), rise, 1.0);
    }
    // The sung pitch itself is far from that line.
    let sung_error = voiced_frames(&analysis, 0.35..1.25)
        .iter()
        .map(|&i| (sung_midi(&analysis, i) - (69.0 + 0.3 * (frame_time(i) as f32 - 0.2))).abs())
        .fold(0.0, f32::max);
    assert!(sung_error > 0.25);
}

#[test]
fn drift_zero_removes_the_slow_movement_and_keeps_the_vibrato() {
    let analysis = take(1.6, vec![(0.2, 1.4, rising_with_vibrato(69.0, 0.3, 0.2, 0.3, 8.0))]);
    let plan = plan(&analysis, &with(|e| e.drift = 0.0));
    let note = plan.notes[0];
    // Without the rise, every frame is the note centre plus the vibrato alone.
    for i in voiced_frames(&analysis, 0.35..1.25) {
        let vibrato = 0.3 * (2.0 * std::f64::consts::PI * 8.0 * frame_time(i)).sin() as f32;
        assert_cents(planned_midi(&plan, i), note.sung + vibrato, 1.5);
    }
}

#[test]
fn with_no_drift_and_no_vibrato_every_frame_is_on_the_target() {
    let analysis = take(1.6, vec![(0.2, 1.4, rising_with_vibrato(69.1, 0.4, 0.2, 0.3, 6.0))]);
    let plan = plan(&analysis, &with(|e| {
        e.key = a_minor();
        e.tune = 1.0;
        e.vibrato = 0.0;
        e.drift = 0.0;
    }));
    assert_all_at(&plan, &voiced_frames(&analysis, 0.2..1.4), plan.notes[0].target, 0.05);
}

#[test]
fn vibrato_two_doubles_the_vibrato_depth() {
    let analysis = take(1.6, vec![(0.2, 1.4, vibrato(69.3, 0.2, 8.0))]);
    let plan = plan(&analysis, &with(|e| e.vibrato = 2.0));
    let centre = plan.notes[0].sung;
    for i in voiced_frames(&analysis, 0.35..1.25) {
        let deviation = sung_midi(&analysis, i) - centre;
        assert_cents(planned_midi(&plan, i) - centre, 2.0 * deviation, 1.5);
    }
}

#[test]
fn a_note_edit_vibrato_replaces_the_global_vibrato_for_that_note_only() {
    let analysis = take(2.0, vec![(0.2, 0.9, vibrato(64.0, 0.4, 8.0)), (1.0, 1.7, vibrato(67.0, 0.4, 8.0))]);
    let edit = with(|e| e.notes = vec![NoteEdit { vibrato: Some(0.0), ..note_edit(1.0, 0.7) }]);
    let plan = plan(&analysis, &edit);
    // The first note keeps its vibrato.
    for i in voiced_frames(&analysis, 0.35..0.8) {
        assert_cents(planned_midi(&plan, i), sung_midi(&analysis, i), 0.05);
    }
    // The second note holds still at the true centre of its vibrato, within
    // the leakage of the drift window.
    for i in voiced_frames(&analysis, 1.15..1.6) {
        assert_cents(planned_midi(&plan, i), 67.0, 2.0);
    }
    assert!(!plan.notes[0].edited);
    assert!(plan.notes[1].edited);
}

#[test]
fn a_note_edit_drift_replaces_the_global_drift_for_that_note_only() {
    let analysis = take(
        2.0,
        vec![
            (0.2, 0.9, rising_with_vibrato(64.0, 0.6, 0.2, 0.0, 8.0)),
            (1.0, 1.7, rising_with_vibrato(67.0, 0.6, 1.0, 0.0, 8.0)),
        ],
    );
    let edit = with(|e| e.notes = vec![NoteEdit { drift: Some(0.0), ..note_edit(1.0, 0.7) }]);
    let plan = plan(&analysis, &edit);
    // The first note keeps its rise.
    for i in voiced_frames(&analysis, 0.35..0.8) {
        assert_cents(planned_midi(&plan, i), sung_midi(&analysis, i), 0.05);
    }
    // The second note has lost it.
    for i in voiced_frames(&analysis, 1.15..1.6) {
        assert_cents(planned_midi(&plan, i), plan.notes[1].sung, 1.0);
    }
}

#[test]
fn a_global_vibrato_zero_can_be_undone_for_one_note() {
    let analysis = take(2.0, vec![(0.2, 0.9, vibrato(64.0, 0.4, 8.0)), (1.0, 1.7, vibrato(67.0, 0.4, 8.0))]);
    let edit = with(|e| {
        e.vibrato = 0.0;
        e.notes = vec![NoteEdit { vibrato: Some(1.0), ..note_edit(1.0, 0.7) }];
    });
    let plan = plan(&analysis, &edit);
    for i in voiced_frames(&analysis, 1.15..1.6) {
        assert_cents(planned_midi(&plan, i), sung_midi(&analysis, i), 0.05);
    }
    for i in voiced_frames(&analysis, 0.35..0.8) {
        assert_cents(planned_midi(&plan, i), 64.0, 2.0);
    }
}

// ---------------------------------------------------------------------------
// Glide
// ---------------------------------------------------------------------------

/// Two notes that touch at 0.6 s. Tuned to A minor, the first moves up by 0.6
/// semitones (61.4 to 62) and the second down by 0.3 (69.3 to 69).
fn touching_notes() -> Analysis {
    take(1.2, vec![(0.2, 0.6, steady(61.4)), (0.6, 1.0, steady(69.3))])
}

fn glide_edit(glide: f32) -> VocalEdit {
    with(|e| {
        e.key = a_minor();
        e.tune = 1.0;
        e.glide = glide;
    })
}

#[test]
fn glide_zero_makes_the_offset_jump_between_two_frames() {
    let analysis = touching_notes();
    let plan = plan(&analysis, &glide_edit(0.0));
    let boundary = frame_at(0.6);
    for i in voiced_frames(&analysis, 0.2..0.6) {
        assert_cents(shift_at(&analysis, &plan, i), 0.6, 0.05);
    }
    for i in voiced_frames(&analysis, 0.6..1.0) {
        assert_cents(shift_at(&analysis, &plan, i), -0.3, 0.05);
    }
    assert_cents(planned_midi(&plan, boundary - 1), 62.0, 0.05);
    assert_cents(planned_midi(&plan, boundary), 69.0, 0.05);
}

#[test]
fn glide_slides_the_offset_over_the_glide_time_around_the_boundary() {
    let analysis = touching_notes();
    let plan = plan(&analysis, &glide_edit(0.1));
    let boundary = frame_at(0.6);
    // Further than 60 ms from the boundary, a frame has its note's full offset.
    for i in boundary - 40..=boundary - 13 {
        assert_cents(shift_at(&analysis, &plan, i), 0.6, 0.05);
    }
    for i in boundary + 13..boundary + 40 {
        assert_cents(shift_at(&analysis, &plan, i), -0.3, 0.05);
    }
    // In between, the offset falls steadily and in small steps.
    let slide: Vec<f32> = (boundary - 13..boundary + 13).map(|i| shift_at(&analysis, &plan, i)).collect();
    for pair in slide.windows(2) {
        assert!(pair[1] <= pair[0] + 1e-6, "the offset rises: {slide:?}");
        assert!(pair[0] - pair[1] < 0.15, "the offset jumps: {slide:?}");
    }
    // It is halfway at the boundary, and it moves through every value in between.
    assert_cents(shift_at(&analysis, &plan, boundary - 1) + shift_at(&analysis, &plan, boundary), 0.3, 1.0);
    assert!(shift_at(&analysis, &plan, boundary - 6) < 0.6 - 0.02);
    assert!(shift_at(&analysis, &plan, boundary + 5) > -0.3 + 0.02);
    // The slide takes about 100 ms: it has started 40 ms before the boundary.
    assert!(shift_at(&analysis, &plan, boundary - 8) < 0.6 - 0.001);
    assert!(shift_at(&analysis, &plan, boundary + 8) > -0.3 + 0.001);
}

#[test]
fn a_wider_glide_slides_over_more_time() {
    let analysis = touching_notes();
    let narrow = plan(&analysis, &glide_edit(0.04));
    let wide = plan(&analysis, &glide_edit(0.2));
    let boundary = frame_at(0.6);
    // 60 ms before the boundary the narrow slide is over and the wide one is on.
    assert_cents(shift_at(&analysis, &narrow, boundary - 13), 0.6, 0.05);
    assert!(shift_at(&analysis, &wide, boundary - 13) < 0.6 - 0.02);
}

#[test]
fn notes_with_unvoiced_frames_between_them_do_not_smooth_into_each_other() {
    let analysis = take(1.3, vec![(0.2, 0.6, steady(61.4)), (0.7, 1.1, steady(69.3))]);
    let plan = plan(&analysis, &glide_edit(0.1));
    for i in voiced_frames(&analysis, 0.2..0.6) {
        assert_cents(shift_at(&analysis, &plan, i), 0.6, 0.05);
    }
    for i in voiced_frames(&analysis, 0.7..1.1) {
        assert_cents(shift_at(&analysis, &plan, i), -0.3, 0.05);
    }
}

#[test]
fn glide_does_not_move_a_note_that_needs_no_correction() {
    let analysis = touching_notes();
    let plan = plan(&analysis, &with(|e| {
        e.glide = 0.3;
        e.key = a_minor();
    }));
    assert_eq!(plan.f0, analysis.f0);
}

#[test]
fn hann_weights_add_up_to_one_and_are_symmetric() {
    let weights = hann_weights(0.1);
    assert_eq!(weights.len(), 19);
    assert!((weights.iter().sum::<f64>() - 1.0).abs() < 1e-12);
    for k in 0..weights.len() {
        assert!((weights[k] - weights[weights.len() - 1 - k]).abs() < 1e-15);
    }
    assert!(weights[9] > weights[8]);
}

#[test]
fn a_window_too_narrow_for_the_next_frame_changes_nothing() {
    assert_eq!(hann_weights(0.0), vec![1.0]);
    assert_eq!(hann_weights(0.009), vec![1.0]);
    assert_eq!(hann_weights(f64::NAN), vec![1.0]);
    assert_eq!(hann_weights(-1.0), vec![1.0]);
    assert_eq!(average(&[1.0, 5.0, 2.0], &[1.0]), vec![1.0, 5.0, 2.0]);
}

#[test]
fn averaging_holds_the_edge_values() {
    let weights = hann_weights(0.04);
    let flat = average(&[3.0; 10], &weights);
    assert!(flat.iter().all(|&x| (x - 3.0).abs() < 1e-12));
    let step = average(&[0.0, 0.0, 0.0, 0.0, 0.0, 6.0, 6.0, 6.0, 6.0, 6.0], &weights);
    assert!((step[0] - 0.0).abs() < 1e-12);
    assert!((step[9] - 6.0).abs() < 1e-12);
    assert!(step[4] > 0.0 && step[4] < 3.0 && step[5] > 3.0 && step[5] < 6.0);
}

// ---------------------------------------------------------------------------
// Harmony
// ---------------------------------------------------------------------------

fn three_notes() -> Analysis {
    take(1.5, vec![(0.1, 0.4, steady(69.0)), (0.5, 0.8, steady(71.0)), (0.9, 1.2, steady(72.0))])
}

#[test]
fn harmony_two_in_a_minor_moves_notes_up_a_third_of_the_scale() {
    let analysis = three_notes();
    let plan = plan(&analysis, &with(|e| {
        e.key = a_minor();
        e.tune = 1.0;
        e.harmony = 2;
    }));
    // A to C is 3 semitones, B to D is 3, C to E is 4.
    assert_all_at(&plan, &voiced_frames(&analysis, 0.1..0.4), 72.0, 0.05);
    assert_all_at(&plan, &voiced_frames(&analysis, 0.5..0.8), 74.0, 0.05);
    assert_all_at(&plan, &voiced_frames(&analysis, 0.9..1.2), 76.0, 0.05);
    let targets: Vec<f32> = plan.notes.iter().map(|n| n.target).collect();
    assert_eq!(targets, vec![72.0, 74.0, 76.0]);
}

#[test]
fn harmony_minus_one_moves_a_down_to_g() {
    let analysis = take(0.6, vec![(0.1, 0.4, steady(69.0))]);
    let plan = plan(&analysis, &with(|e| {
        e.key = a_minor();
        e.tune = 1.0;
        e.harmony = -1;
    }));
    assert_all_at(&plan, &voiced_frames(&analysis, 0.1..0.4), 67.0, 0.05);
}

#[test]
fn harmony_without_a_key_moves_by_semitones() {
    let analysis = three_notes();
    let plan = plan(&analysis, &with(|e| e.harmony = 2));
    assert_all_at(&plan, &voiced_frames(&analysis, 0.1..0.4), 71.0, 0.05);
    assert_all_at(&plan, &voiced_frames(&analysis, 0.5..0.8), 73.0, 0.05);
    assert_all_at(&plan, &voiced_frames(&analysis, 0.9..1.2), 74.0, 0.05);
}

#[test]
fn harmony_keeps_how_far_a_note_is_from_the_scale() {
    // A note 30 cents sharp of A, not tuned, moves up to C and stays 30 cents sharp.
    let analysis = take(0.6, vec![(0.1, 0.4, steady(69.3))]);
    let plan = plan(&analysis, &with(|e| {
        e.key = a_minor();
        e.harmony = 2;
    }));
    assert_all_at(&plan, &voiced_frames(&analysis, 0.1..0.4), 72.3, 0.05);
}

#[test]
fn harmony_keeps_the_vibrato() {
    let analysis = take(1.5, vec![(0.2, 1.2, vibrato(69.2, 0.4, 6.0))]);
    let plan = plan(&analysis, &with(|e| {
        e.key = a_minor();
        e.tune = 1.0;
        e.harmony = 2;
    }));
    let note = plan.notes[0];
    assert_cents(note.target, 72.0, 0.05);
    for i in voiced_frames(&analysis, 0.2..1.2) {
        assert_cents(planned_midi(&plan, i) - note.target, sung_midi(&analysis, i) - note.sung, 0.05);
    }
}

// ---------------------------------------------------------------------------
// Transpose
// ---------------------------------------------------------------------------

#[test]
fn a_constant_transpose_shifts_every_voiced_frame() {
    let analysis = take(1.5, vec![(0.2, 0.7, vibrato(65.0, 0.3, 6.0)), (0.8, 1.3, steady(70.0))]);
    let plan = plan(&analysis, &with(|e| e.transpose = Curve::constant(5.0)));
    let frames = voiced_frames(&analysis, 0.0..1.5);
    assert!(!frames.is_empty());
    for i in frames {
        assert_cents(shift_at(&analysis, &plan, i), 5.0, 0.05);
    }
}

#[test]
fn a_bend_lifts_the_line_only_where_its_points_are() {
    let analysis = one_note(60.0);
    let plan = plan(&analysis, &with(|e| e.bend = Curve(vec![(0.4, 0.0), (0.5, 0.5), (0.6, 0.0)])));
    // Before and after the bend the note is where it was sung.
    assert_all_at(&plan, &voiced_frames(&analysis, 0.2..0.4), 60.0, 0.01);
    assert_all_at(&plan, &voiced_frames(&analysis, 0.6..1.0), 60.0, 0.01);
    // At its middle point the line is 50 cents up, and halfway there 25 cents.
    assert_all_at(&plan, &voiced_frames(&analysis, 0.5..0.5049), 60.5, 0.01);
    assert_all_at(&plan, &voiced_frames(&analysis, 0.45..0.4549), 60.25, 0.01);
}

#[test]
fn a_bend_adds_to_tuning_and_transpose_and_leaves_the_notes_where_they_are() {
    let analysis = one_note(60.3);
    let plan = plan(&analysis, &with(|e| {
        e.tune = 1.0;
        e.drift = 0.0;
        e.vibrato = 0.0;
        e.transpose = Curve::constant(12.0);
        e.bend = Curve::constant(-0.2);
    }));
    assert_all_at(&plan, &voiced_frames(&analysis, 0.2..1.0), 71.8, 0.01);
    assert_eq!(plan.notes[0].tuned, 60.0);
    assert_eq!(plan.notes[0].target, 72.0, "a bend does not move the block of a note");
}

#[test]
fn a_note_set_three_octaves_up_is_drawn_where_it_sounds() {
    // A note sung at 57 and set to 93. A frame moves at most 24 semitones, so
    // the note sounds at 81, and its block must say 81 too.
    let analysis = one_note(57.0);
    let plan = plan(&analysis, &with(|e| {
        e.drift = 0.0;
        e.vibrato = 0.0;
        e.notes = vec![NoteEdit { at: 0.0, length: 1.2, pitch: Some(93.0), ..NoteEdit::default() }];
    }));
    assert_all_at(&plan, &voiced_frames(&analysis, 0.2..1.0), 81.0, 0.01);
    assert_eq!(plan.notes[0].target, 81.0);
    assert_eq!(plan.notes[0].tuned, 81.0);
}

#[test]
fn a_note_with_a_pitch_beyond_all_numbers_still_has_a_block_with_a_finite_pitch() {
    let analysis = one_note(57.0);
    for pitch in [f32::MAX, f32::MIN, f32::INFINITY, f32::NAN] {
        let plan = plan(&analysis, &with(|e| {
            e.transpose = Curve::constant(f32::MAX);
            e.notes = vec![NoteEdit { at: 0.0, length: 1.2, pitch: Some(pitch), ..NoteEdit::default() }];
        }));
        let note = plan.notes[0];
        for (name, shown) in [("target", note.target), ("tuned", note.tuned)] {
            assert!((20.0..=110.0).contains(&shown), "pitch {pitch} gives the block a {name} of {shown}");
        }
        assert!(plan.f0.iter().all(|hz| hz.is_finite()));
    }
}

#[test]
fn a_transpose_curve_is_evaluated_at_each_frames_time() {
    let analysis = take(1.5, vec![(0.2, 1.3, steady(60.0))]);
    // Rises from 0 at 0 s to 12 semitones at 1 s, then holds.
    let plan = plan(&analysis, &with(|e| e.transpose = Curve(vec![(0.0, 0.0), (1.0, 12.0)])));
    for i in voiced_frames(&analysis, 0.2..1.3) {
        let expected = (12.0 * frame_time(i)).min(12.0) as f32;
        assert_cents(shift_at(&analysis, &plan, i), expected, 0.05);
    }
}

#[test]
fn transpose_adds_to_the_correction() {
    let analysis = one_note(61.4);
    let plan = plan(&analysis, &with(|e| {
        e.key = a_minor();
        e.tune = 1.0;
        e.transpose = Curve::constant(-12.0);
    }));
    assert_all_at(&plan, &voiced_frames(&analysis, 0.2..1.0), 50.0, 0.05);
    // An editor draws the note where it sounds, and writes a note edit at the
    // tuned pitch.
    assert_cents(plan.notes[0].target, 50.0, 0.01);
    assert_cents(plan.notes[0].tuned, 62.0, 0.01);
}

#[test]
fn harmony_moves_the_target_of_a_note_and_not_its_tuned_pitch() {
    let analysis = one_note(69.2);
    let plan = plan(&analysis, &with(|e| {
        e.key = a_minor();
        e.tune = 1.0;
        e.harmony = 2;
    }));
    assert_cents(plan.notes[0].tuned, 69.0, 0.01);
    assert_cents(plan.notes[0].target, 72.0, 0.01);
}

// ---------------------------------------------------------------------------
// Note edits
// ---------------------------------------------------------------------------

#[test]
fn a_note_edit_pitch_wins_over_tune() {
    let analysis = one_note(67.3);
    for tune in [0.0, 0.5, 1.0] {
        let edit = with(|e| {
            e.key = a_minor();
            e.tune = tune;
            e.notes = vec![NoteEdit { pitch: Some(64.2), ..note_edit(0.2, 0.8) }];
        });
        let plan = plan(&analysis, &edit);
        assert_all_at(&plan, &voiced_frames(&analysis, 0.2..1.0), 64.2, 0.05);
        assert_eq!(plan.notes.len(), 1);
        assert!(plan.notes[0].edited);
        assert_cents(plan.notes[0].target, 64.2, 0.01);
    }
}

#[test]
fn a_note_edit_over_a_part_of_a_note_covers_all_of_its_voiced_frames() {
    // The stretch is a little wider than the note.
    let analysis = one_note(67.3);
    let edit = with(|e| e.notes = vec![NoteEdit { pitch: Some(60.0), ..note_edit(0.1, 1.0) }]);
    let plan = plan(&analysis, &edit);
    assert_all_at(&plan, &voiced_frames(&analysis, 0.0..1.2), 60.0, 0.05);
}

#[test]
fn a_note_edit_over_the_second_half_of_a_note_splits_it() {
    let analysis = take(1.5, vec![(0.2, 1.2, steady(61.4))]);
    let edit = with(|e| {
        e.key = a_minor();
        e.tune = 1.0;
        e.notes = vec![NoteEdit { pitch: Some(65.0), ..note_edit(0.7, 0.5) }];
    });
    let plan = plan(&analysis, &edit);
    assert_eq!(plan.notes.len(), 2);
    let (first, second) = (plan.notes[0], plan.notes[1]);
    assert_eq!((first.start, first.end, first.edited), (0.2, 0.7, false));
    assert_eq!((second.start, second.end, second.edited), (0.7, 1.2, true));
    // The first half keeps the automatic choice.
    assert_cents(first.target, 62.0, 0.01);
    assert_cents(second.target, 65.0, 0.01);
    let sloped = with(|e| {
        *e = edit.clone();
        e.glide = 0.0;
    });
    let plan = super::plan(&analysis, &sloped);
    assert_all_at(&plan, &voiced_frames(&analysis, 0.2..0.7), 62.0, 0.05);
    assert_all_at(&plan, &voiced_frames(&analysis, 0.7..1.2), 65.0, 0.05);
}

#[test]
fn a_note_edit_across_two_notes_joins_them_into_one_note_with_one_offset() {
    let analysis = take(1.2, vec![(0.2, 0.6, steady(61.4)), (0.6, 1.0, steady(69.3))]);
    let edit = with(|e| {
        e.key = a_minor();
        e.tune = 1.0;
        e.notes = vec![note_edit(0.2, 0.8)];
    });
    let plan = plan(&analysis, &edit);
    assert_eq!(plan.notes.len(), 1);
    let note = plan.notes[0];
    assert!(note.edited);
    assert_eq!((note.start, note.end), (0.2, 1.0));
    // The note centre is half way between the two pitches, and the correction
    // moves both halves by the same amount.
    assert_cents(note.sung, (61.4 + 69.3) / 2.0, 0.1);
    let offset = note.target - note.sung;
    for i in voiced_frames(&analysis, 0.2..1.0) {
        assert_cents(shift_at(&analysis, &plan, i), offset, 0.05);
    }
}

#[test]
fn a_note_edit_over_unvoiced_frames_is_ignored() {
    let analysis = take(1.3, vec![(0.2, 0.6, steady(61.4))]);
    let base = with(|e| {
        e.key = a_minor();
        e.tune = 1.0;
    });
    let with_edit = with(|e| {
        *e = base.clone();
        e.notes = vec![NoteEdit { pitch: Some(80.0), vibrato: Some(0.0), ..note_edit(0.8, 0.3) }];
    });
    assert_eq!(plan(&analysis, &with_edit), plan(&analysis, &base));
}

#[test]
fn a_note_edit_over_an_unvoiced_hole_inside_a_note_does_not_cut_the_note() {
    let mut analysis = take(1.3, vec![(0.2, 1.0, steady(61.4))]);
    for i in frame_at(0.5)..frame_at(0.6) {
        analysis.f0[i] = 0.0;
    }
    let edit = with(|e| e.notes = vec![NoteEdit { pitch: Some(80.0), ..note_edit(0.5, 0.1) }]);
    let plan = plan(&analysis, &edit);
    assert_eq!(plan.notes.len(), 1);
    assert!(!plan.notes[0].edited);
    assert_eq!((plan.notes[0].start, plan.notes[0].end), (0.2, 1.0));
}

#[test]
fn a_note_edit_with_zero_or_negative_length_is_ignored() {
    let analysis = take(1.3, vec![(0.2, 1.0, steady(61.4))]);
    let base = with(|e| {
        e.key = a_minor();
        e.tune = 1.0;
    });
    for length in [0.0, -0.3, -100.0, f64::NAN] {
        let edit = with(|e| {
            *e = base.clone();
            e.notes = vec![NoteEdit { pitch: Some(80.0), ..note_edit(0.5, length) }];
        });
        assert_eq!(plan(&analysis, &edit), plan(&analysis, &base), "length {length}");
    }
}

#[test]
fn a_cut_remainder_shorter_than_30_ms_is_dropped() {
    let analysis = take(1.0, vec![(0.1, 0.5, steady(64.0))]);
    let edit = with(|e| e.notes = vec![NoteEdit { pitch: Some(70.0), ..note_edit(0.12, 0.2) }]);
    let plan = plan(&analysis, &edit);
    // The left remainder is 20 ms and goes. The right one is 180 ms and stays.
    let spans: Vec<(f64, f64, bool)> = plan.notes.iter().map(|n| (n.start, n.end, n.edited)).collect();
    assert_eq!(spans.len(), 2);
    assert_eq!(spans[0], (0.12, 0.32, true));
    assert!((spans[1].0 - 0.32).abs() < 1e-12 && spans[1].1 == 0.5 && !spans[1].2);
    // The frames of the dropped part take the offset of the nearest note.
    for i in voiced_frames(&analysis, 0.1..0.12) {
        assert_cents(planned_midi(&plan, i), 70.0, 0.05);
    }
}

#[test]
fn a_cut_remainder_of_30_ms_or_more_is_kept() {
    let analysis = take(1.0, vec![(0.1, 0.5, steady(64.0))]);
    let edit = with(|e| e.notes = vec![NoteEdit { pitch: Some(70.0), ..note_edit(0.13, 0.2) }]);
    let plan = plan(&analysis, &edit);
    let spans: Vec<(f64, f64, bool)> = plan.notes.iter().map(|n| (n.start, n.end, n.edited)).collect();
    assert_eq!(spans.len(), 3);
    assert_eq!(spans[0], (0.1, 0.13, false));
    assert_eq!(spans[1], (0.13, 0.33, true));
    assert_eq!(spans[2].1, 0.5);
}

#[test]
fn the_notes_of_the_plan_say_what_was_sung_and_where_it_goes_in_time_order() {
    let analysis = take(
        2.5,
        vec![(0.1, 0.5, steady(69.3)), (0.6, 1.0, steady(61.4)), (1.1, 1.5, steady(71.2)), (1.6, 2.0, steady(60.2))],
    );
    let edit = with(|e| {
        e.key = a_minor();
        e.tune = 1.0;
        e.notes = vec![
            NoteEdit { pitch: Some(65.0), ..note_edit(1.1, 0.4) },
            // A later edit that overlaps the first one replaces the part it covers.
            NoteEdit { pitch: Some(66.0), ..note_edit(1.3, 0.6) },
        ];
    });
    let plan = plan(&analysis, &edit);
    let rows: Vec<(f64, f64, f32, f32, bool)> =
        plan.notes.iter().map(|n| (n.start, n.end, n.sung, n.target, n.edited)).collect();
    assert_eq!(rows.len(), 5);
    assert_eq!((rows[0].0, rows[0].1, rows[0].4), (0.1, 0.5, false));
    assert_cents(rows[0].2, 69.3, 0.01);
    assert_cents(rows[0].3, 69.0, 0.01);
    assert_cents(rows[1].2, 61.4, 0.01);
    assert_cents(rows[1].3, 62.0, 0.01);
    assert_eq!((rows[2].0, rows[2].1, rows[2].4), (1.1, 1.3, true));
    assert_cents(rows[2].3, 65.0, 0.01);
    assert_eq!((rows[3].0, rows[3].1, rows[3].4), (1.3, 1.9, true));
    assert_cents(rows[3].3, 66.0, 0.01);
    // The last found note is cut to 1.9 s and what is left of it, 1.9 s to 2.0 s, is kept.
    assert_eq!((rows[4].0, rows[4].1, rows[4].4), (1.9, 2.0, false));
    assert_cents(rows[4].2, 60.2, 0.01);
    assert_cents(rows[4].3, 60.0, 0.01);
    assert_well_formed(&analysis, &plan);
}

#[test]
fn notes_in_the_analysis_that_overlap_are_made_not_to_overlap() {
    let mut analysis = take(1.5, vec![(0.2, 1.0, steady(64.0))]);
    analysis.notes = vec![
        Note { start: 0.2, end: 0.8, pitch: 64.0 },
        Note { start: 0.5, end: 1.0, pitch: 64.0 },
    ];
    let plan = plan(&analysis, &VocalEdit::default());
    assert_eq!(plan.notes.len(), 2);
    assert_eq!((plan.notes[0].start, plan.notes[0].end), (0.2, 0.5));
    assert_eq!((plan.notes[1].start, plan.notes[1].end), (0.5, 1.0));
}

// ---------------------------------------------------------------------------
// Frames outside notes
// ---------------------------------------------------------------------------

#[test]
fn a_voiced_frame_outside_every_note_takes_the_offset_of_the_nearest_note() {
    let mut analysis = take(1.5, vec![(0.2, 1.2, steady(65.0))]);
    // Notes cover 0.2 s to 0.4 s (offset +0.6) and 0.9 s to 1.1 s (offset -0.3).
    // Frames from 0.4 s to 0.9 s are sung but belong to no note.
    for i in voiced_frames(&take(1.5, vec![(0.2, 0.4, steady(61.4))]), 0.2..0.4) {
        analysis.f0[i] = midi_to_hz(61.4);
    }
    for i in frame_at(0.9)..frame_at(1.1) {
        analysis.f0[i] = midi_to_hz(69.3);
    }
    analysis.notes = vec![Note { start: 0.2, end: 0.4, pitch: 61.4 }, Note { start: 0.9, end: 1.1, pitch: 69.3 }];
    let plan = plan(&analysis, &glide_edit(0.0));
    for i in voiced_frames(&analysis, 0.4..0.6) {
        assert_cents(shift_at(&analysis, &plan, i), 0.6, 0.05);
    }
    for i in voiced_frames(&analysis, 0.7..0.9) {
        assert_cents(shift_at(&analysis, &plan, i), -0.3, 0.05);
    }
    // After the last note and before the first one, the nearest note is the only choice.
    for i in voiced_frames(&analysis, 1.1..1.2) {
        assert_cents(shift_at(&analysis, &plan, i), -0.3, 0.05);
    }
    assert_eq!(plan.notes.len(), 2);
}

#[test]
fn a_voiced_frame_before_the_first_note_takes_the_offset_of_that_note() {
    let mut analysis = take(1.5, vec![(0.5, 1.0, steady(61.4))]);
    for i in frame_at(0.2)..frame_at(0.5) {
        analysis.f0[i] = midi_to_hz(61.4);
    }
    let plan = plan(&analysis, &glide_edit(0.0));
    for i in voiced_frames(&analysis, 0.2..1.0) {
        assert_cents(shift_at(&analysis, &plan, i), 0.6, 0.05);
    }
}

#[test]
fn with_no_notes_the_offset_is_zero_and_only_transpose_applies() {
    let mut analysis = take(1.5, vec![(0.2, 1.2, vibrato(61.4, 0.3, 6.0))]);
    analysis.notes.clear();
    let edit = with(|e| {
        e.key = a_minor();
        e.tune = 1.0;
        e.harmony = 2;
        e.vibrato = 0.0;
        e.drift = 0.0;
        e.transpose = Curve::constant(3.0);
    });
    let plan = plan(&analysis, &edit);
    assert!(plan.notes.is_empty());
    for i in voiced_frames(&analysis, 0.2..1.2) {
        assert_cents(shift_at(&analysis, &plan, i), 3.0, 0.05);
    }
}

// ---------------------------------------------------------------------------
// Limits
// ---------------------------------------------------------------------------

#[test]
fn a_transpose_of_plus_40_is_held_to_plus_24() {
    let analysis = one_note(60.0);
    let plan = plan(&analysis, &with(|e| e.transpose = Curve::constant(40.0)));
    assert_all_at(&plan, &voiced_frames(&analysis, 0.2..1.0), 84.0, 0.05);
    let plan = super::plan(&analysis, &with(|e| e.transpose = Curve::constant(-40.0)));
    assert_all_at(&plan, &voiced_frames(&analysis, 0.2..1.0), 36.0, 0.05);
}

#[test]
fn the_total_shift_is_held_to_24_semitones() {
    // A note edit moves the note up 40 semitones, and the transpose adds 10 more.
    let analysis = one_note(60.0);
    let edit = with(|e| {
        e.transpose = Curve::constant(10.0);
        e.notes = vec![NoteEdit { pitch: Some(100.0), ..note_edit(0.2, 0.8) }];
    });
    let plan = plan(&analysis, &edit);
    assert_all_at(&plan, &voiced_frames(&analysis, 0.2..1.0), 84.0, 0.05);
}

#[test]
fn the_result_never_leaves_40_hz_to_2000_hz() {
    let high = take(1.2, vec![(0.2, 1.0, steady(80.0))]);
    let plan = plan(&high, &with(|e| e.transpose = Curve::constant(24.0)));
    for i in voiced_frames(&high, 0.2..1.0) {
        assert_eq!(plan.f0[i], 2000.0);
    }
    let low = take(1.2, vec![(0.2, 1.0, steady(36.0))]);
    let plan = super::plan(&low, &with(|e| e.transpose = Curve::constant(-24.0)));
    for i in voiced_frames(&low, 0.2..1.0) {
        assert_eq!(plan.f0[i], 40.0);
    }
}

// ---------------------------------------------------------------------------
// Timbre
// ---------------------------------------------------------------------------

fn silent_take() -> Analysis {
    take(1.0, vec![])
}

#[track_caller]
fn assert_every_frame(values: &[f32], expected: f32) {
    assert!(!values.is_empty());
    for (i, &value) in values.iter().enumerate() {
        assert!((value - expected).abs() < 1e-6, "frame {i}: {value}, expected {expected}");
    }
}

#[test]
fn formant_three_scales_every_frame_by_three_semitones() {
    let analysis = take(1.0, vec![(0.2, 0.6, steady(64.0))]);
    let plan = plan(&analysis, &with(|e| e.formant = Curve::constant(3.0)));
    // Unvoiced frames get the value too.
    assert_every_frame(&plan.formant, 2f32.powf(3.0 / 12.0));
    assert_eq!(plan.formant.len(), analysis.f0.len());
}

#[test]
fn gender_one_makes_a_lighter_voice() {
    let plan = plan(&silent_take(), &with(|e| e.gender = Curve::constant(1.0)));
    assert_every_frame(&plan.formant, 2f32.powf(3.5 / 12.0));
    assert_every_frame(&plan.breath, 0.15);
    assert_every_frame(&plan.tension, -0.3);
}

#[test]
fn gender_minus_one_makes_a_deeper_voice() {
    let plan = plan(&silent_take(), &with(|e| e.gender = Curve::constant(-1.0)));
    assert_every_frame(&plan.formant, 2f32.powf(-3.5 / 12.0));
    assert_every_frame(&plan.breath, 0.0);
    assert_every_frame(&plan.tension, 0.3);
}

#[test]
fn gender_does_not_move_the_pitch() {
    let analysis = one_note(64.0);
    let plan = plan(&analysis, &with(|e| e.gender = Curve::constant(1.0)));
    assert_eq!(plan.f0, analysis.f0);
}

#[test]
fn timbre_values_are_clamped() {
    let analysis = silent_take();
    let plan = plan(&analysis, &with(|e| e.formant = Curve::constant(20.0)));
    assert_every_frame(&plan.formant, 2.0);
    let plan = super::plan(&analysis, &with(|e| e.formant = Curve::constant(-20.0)));
    assert_every_frame(&plan.formant, 0.5);
    // Formant and gender add before the semitones are held to 12.
    let plan = super::plan(&analysis, &with(|e| {
        e.formant = Curve::constant(10.0);
        e.gender = Curve::constant(1.0);
    }));
    assert_every_frame(&plan.formant, 2.0);
    let plan = super::plan(&analysis, &with(|e| {
        e.breath = Curve::constant(1.0);
        e.gender = Curve::constant(1.0);
        e.tension = Curve::constant(-1.0);
    }));
    assert_every_frame(&plan.breath, 1.0);
    assert_every_frame(&plan.tension, -1.0);
    let plan = super::plan(&analysis, &with(|e| {
        e.breath = Curve::constant(-0.5);
        e.gender = Curve::constant(-1.0);
        e.tension = Curve::constant(1.0);
    }));
    assert_every_frame(&plan.breath, 0.0);
    assert_every_frame(&plan.tension, 1.0);
}

#[test]
fn breath_and_tension_pass_through_when_gender_is_zero() {
    let plan = plan(&silent_take(), &with(|e| {
        e.breath = Curve::constant(0.4);
        e.tension = Curve::constant(-0.6);
    }));
    assert_every_frame(&plan.breath, 0.4);
    assert_every_frame(&plan.tension, -0.6);
    assert_every_frame(&plan.formant, 1.0);
}

#[test]
fn timbre_curves_are_evaluated_for_every_frame() {
    let analysis = silent_take();
    let plan = plan(&analysis, &with(|e| {
        e.formant = Curve(vec![(0.0, 0.0), (1.0, 12.0)]);
        e.breath = Curve(vec![(0.0, 0.0), (1.0, 1.0)]);
        e.tension = Curve(vec![(0.0, -1.0), (1.0, 1.0)]);
        e.gender = Curve(vec![(0.0, 0.0), (0.5, 0.0), (0.5, 1.0)]);
    }));
    for i in 0..analysis.f0.len() {
        let t = frame_time(i);
        let gender = if t <= 0.5 { 0.0 } else { 1.0 };
        let formant_semitones = (12.0 * t + 3.5 * gender).min(12.0);
        let breath = (t + 0.15 * gender).min(1.0);
        let tension = (2.0 * t - 1.0 - 0.3 * gender).clamp(-1.0, 1.0);
        assert!((plan.formant[i] as f64 - (formant_semitones / 12.0).exp2()).abs() < 1e-5, "formant at {t}");
        assert!((plan.breath[i] as f64 - breath).abs() < 1e-5, "breath at {t}");
        assert!((plan.tension[i] as f64 - tension).abs() < 1e-5, "tension at {t}");
    }
}

// ---------------------------------------------------------------------------
// Edge cases
// ---------------------------------------------------------------------------

fn busy_edit() -> VocalEdit {
    with(|e| {
        e.key = a_minor();
        e.tune = 1.0;
        e.glide = 0.1;
        e.vibrato = 0.5;
        e.drift = 0.5;
        e.harmony = 2;
        e.transpose = Curve(vec![(0.0, -3.0), (1.0, 3.0)]);
        e.formant = Curve::constant(2.0);
        e.gender = Curve::constant(0.5);
        e.breath = Curve::constant(0.2);
        e.tension = Curve::constant(0.2);
        e.notes = vec![NoteEdit { pitch: Some(66.0), vibrato: Some(0.0), drift: Some(0.0), ..note_edit(0.3, 0.4) }];
    })
}

#[test]
fn an_empty_analysis_gives_an_empty_plan() {
    let analysis = Analysis { sample_rate: 44_100, f0: vec![], energy: vec![], notes: vec![] };
    for edit in [VocalEdit::default(), busy_edit()] {
        let plan = plan(&analysis, &edit);
        assert!(plan.f0.is_empty() && plan.formant.is_empty() && plan.breath.is_empty() && plan.tension.is_empty());
        assert!(plan.notes.is_empty());
    }
}

#[test]
fn an_analysis_with_notes_but_no_frames_gives_an_empty_plan() {
    let analysis = Analysis {
        sample_rate: 44_100,
        f0: vec![],
        energy: vec![],
        notes: vec![Note { start: 0.0, end: 1.0, pitch: 60.0 }],
    };
    let plan = plan(&analysis, &busy_edit());
    assert!(plan.f0.is_empty());
    assert!(plan.notes.is_empty());
}

#[test]
fn a_note_that_extends_past_the_end_of_the_frames_is_planned_for_the_frames_that_exist() {
    let mut analysis = take(1.0, vec![(0.5, 1.0, vibrato(61.4, 0.2, 6.0))]);
    analysis.notes = vec![Note { start: 0.5, end: 100.0, pitch: 61.4 }];
    let plan = plan(&analysis, &glide_edit(0.04));
    assert_eq!(plan.f0.len(), analysis.f0.len());
    assert_eq!(plan.notes.len(), 1);
    assert_cents(plan.notes[0].target, 62.0, 0.01);
    assert_well_formed(&analysis, &plan);
    // A note edit past the end behaves the same way.
    let edit = with(|e| e.notes = vec![NoteEdit { pitch: Some(70.0), ..note_edit(0.6, 50.0) }]);
    let plan = super::plan(&analysis, &edit);
    assert_well_formed(&analysis, &plan);
    assert_eq!(plan.notes.last().map(|n| n.edited), Some(true));
}

#[test]
fn a_note_that_starts_after_the_end_of_the_frames_is_ignored() {
    let mut analysis = take(1.0, vec![(0.2, 0.8, steady(61.4))]);
    analysis.notes.push(Note { start: 5.0, end: 6.0, pitch: 70.0 });
    let edit = with(|e| e.notes = vec![NoteEdit { pitch: Some(70.0), ..note_edit(9.0, 1.0) }]);
    let plan = plan(&analysis, &edit);
    assert_eq!(plan.notes.len(), 1);
    assert_well_formed(&analysis, &plan);
}

#[test]
fn a_note_edit_before_the_start_of_the_take_still_covers_the_frames_it_reaches() {
    let analysis = take(1.0, vec![(0.0, 0.5, steady(61.4))]);
    let edit = with(|e| e.notes = vec![NoteEdit { pitch: Some(70.0), ..note_edit(-1.0, 1.3) }]);
    let plan = plan(&analysis, &edit);
    // Frames within the glide time of the cut at 0.3 s slide to the next note.
    assert_all_at(&plan, &voiced_frames(&analysis, 0.0..0.25), 70.0, 0.05);
    assert_well_formed(&analysis, &plan);
}

#[test]
fn a_note_that_is_one_voiced_frame_long_is_planned() {
    let analysis = take(1.0, vec![(0.2, 0.205, steady(61.4))]);
    let plan = plan(&analysis, &glide_edit(0.1));
    assert_eq!(plan.notes.len(), 1);
    assert_all_at(&plan, &voiced_frames(&analysis, 0.2..0.21), 62.0, 0.05);
}

#[test]
fn a_note_with_no_voiced_frame_is_left_out() {
    let mut analysis = take(1.0, vec![(0.2, 0.5, steady(61.4))]);
    analysis.notes.push(Note { start: 0.6, end: 0.8, pitch: 70.0 });
    analysis.notes.push(Note { start: 0.9, end: 0.9, pitch: 70.0 });
    let plan = plan(&analysis, &VocalEdit::default());
    assert_eq!(plan.notes.len(), 1);
}

#[test]
fn every_array_is_as_long_as_f0_and_nothing_is_nan_for_odd_input() {
    let mut analysis = take(1.5, vec![(0.2, 0.7, steady(61.4)), (0.8, 1.3, vibrato(69.3, 0.3, 6.0))]);
    analysis.f0[10] = f32::NAN;
    analysis.f0[11] = -5.0;
    analysis.f0[12] = f32::INFINITY;
    analysis.f0[13] = 1e-30;
    analysis.f0[14] = 1e30;
    analysis.notes.push(Note { start: f64::NAN, end: 1.0, pitch: 60.0 });
    analysis.notes.push(Note { start: 0.0, end: f64::INFINITY, pitch: f32::NAN });
    let nan = f32::NAN;
    let edits = [
        VocalEdit::default(),
        busy_edit(),
        with(|e| {
            e.tune = nan;
            e.glide = nan;
            e.vibrato = nan;
            e.drift = nan;
            e.transpose = Curve(vec![(0.0, nan), (1.0, 1.0)]);
            e.formant = Curve(vec![(f64::NAN, 1.0)]);
            e.gender = Curve::constant(f32::INFINITY);
            e.breath = Curve::constant(f32::NEG_INFINITY);
            e.tension = Curve::constant(nan);
        }),
        with(|e| {
            e.tune = f32::INFINITY;
            e.glide = f32::INFINITY;
            e.vibrato = f32::INFINITY;
            e.drift = -f32::INFINITY;
            e.harmony = i32::MAX;
            e.formant = Curve::constant(f32::INFINITY);
            e.gender = Curve::constant(f32::NEG_INFINITY);
            e.key = Some(Key::new(3, Scale(0)));
        }),
        with(|e| {
            e.harmony = i32::MIN;
            e.glide = 1e9;
            e.tune = 1e9;
            e.vibrato = 1e30;
            e.drift = -1e30;
            e.notes = vec![
                NoteEdit { pitch: Some(nan), vibrato: Some(nan), drift: Some(f32::INFINITY), ..note_edit(0.3, 0.3) },
                NoteEdit { pitch: Some(f32::INFINITY), ..note_edit(0.8, 0.2) },
                NoteEdit { pitch: Some(-1e30), ..note_edit(1.0, 0.2) },
                note_edit(f64::NAN, 1.0),
                note_edit(0.0, f64::INFINITY),
                note_edit(f64::NEG_INFINITY, f64::INFINITY),
                note_edit(1e300, 1e300),
            ];
        }),
        with(|e| e.glide = -1.0),
        with(|e| e.glide = 100.0),
    ];
    for (n, edit) in edits.iter().enumerate() {
        let plan = plan(&analysis, edit);
        assert_eq!(plan.f0.len(), analysis.f0.len(), "edit {n}");
        assert!(plan.f0.iter().chain(&plan.formant).chain(&plan.breath).chain(&plan.tension).all(|x| x.is_finite()), "edit {n}");
        assert!(plan.notes.iter().all(|n| n.sung.is_finite() && n.target.is_finite()), "edit {n}");
        for pair in plan.notes.windows(2) {
            assert!(pair[0].end <= pair[1].start);
        }
        for i in 0..plan.f0.len() {
            assert!(plan.f0[i] == 0.0 || (40.0..=2000.0).contains(&plan.f0[i]), "edit {n} frame {i}");
        }
        assert!((0..analysis.f0.len()).all(|i| plan.breath[i] >= 0.0 && plan.breath[i] <= 1.0));
    }
}

#[test]
fn a_take_with_no_voiced_frame_has_a_plan_of_zeros() {
    let analysis = silent_take();
    let plan = plan(&analysis, &busy_edit());
    assert!(plan.f0.iter().all(|&hz| hz == 0.0));
    assert!(plan.notes.is_empty());
    assert_well_formed(&analysis, &plan);
}

#[test]
fn a_long_take_with_a_wide_glide_is_planned_quickly_and_stays_well_formed() {
    let analysis = take(
        120.0,
        (0..200).map(|n| (n as f64 * 0.6, n as f64 * 0.6 + 0.5, steady(60.0 + (n % 12) as f32 + 0.3))).collect(),
    );
    let edit = with(|e| {
        e.key = a_minor();
        e.tune = 1.0;
        e.glide = 0.3;
    });
    let plan = plan(&analysis, &edit);
    assert_eq!(plan.notes.len(), 200);
    assert_well_formed(&analysis, &plan);
}

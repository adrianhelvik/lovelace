//! Acceptance tests for the analysis, against the synthetic singer.

use super::analyze;
use crate::testing::{sing, Noise, Performance, SungNote, Voice};
use crate::{frame_count, hz_to_midi, Analysis, Note, HOP_SECONDS};

/// Frames this close to a note edge or closer are left out of pitch and
/// voicing checks.
const EDGE_FRAMES: usize = 4;

fn cents(estimate: f32, truth: f32) -> f32 {
    1200.0 * (estimate / truth).log2()
}

/// Absolute pitch errors in cents over the frames more than `EDGE_FRAMES`
/// inside a note, where both the truth and the analysis are voiced.
fn inner_errors(sung: &Performance, analysis: &Analysis) -> Vec<f32> {
    inner_frames(&sung.f0)
        .filter(|&i| analysis.f0[i] > 0.0)
        .map(|i| cents(analysis.f0[i], sung.f0[i]).abs())
        .collect()
}

/// Frames whose neighbours `EDGE_FRAMES` either side are all voiced in the
/// truth.
fn inner_frames(truth: &[f32]) -> impl Iterator<Item = usize> + '_ {
    (EDGE_FRAMES..truth.len().saturating_sub(EDGE_FRAMES))
        .filter(|&i| truth[i - EDGE_FRAMES..=i + EDGE_FRAMES].iter().all(|&hz| hz > 0.0))
}

fn percentile(values: &[f32], fraction: f32) -> f32 {
    let mut sorted = values.to_vec();
    sorted.sort_by(f32::total_cmp);
    let index = ((sorted.len() - 1) as f32 * fraction).round() as usize;
    sorted[index]
}

struct Errors {
    median: f32,
    p95: f32,
    worst: f32,
}

fn errors(values: &[f32]) -> Errors {
    assert!(!values.is_empty(), "no frame to compare");
    Errors {
        median: percentile(values, 0.5),
        p95: percentile(values, 0.95),
        worst: values.iter().copied().fold(0.0, f32::max),
    }
}

/// Share of frames more than `EDGE_FRAMES` away from any note edge where the
/// analysis disagrees with the truth about voicing.
fn voicing_error_rate(sung: &Performance, analysis: &Analysis) -> f32 {
    let truth = &sung.f0;
    let far_from_edges: Vec<usize> = (EDGE_FRAMES..truth.len().saturating_sub(EDGE_FRAMES))
        .filter(|&i| {
            let voiced = truth[i] > 0.0;
            truth[i - EDGE_FRAMES..=i + EDGE_FRAMES].iter().all(|&hz| (hz > 0.0) == voiced)
        })
        .collect();
    let wrong = far_from_edges.iter().filter(|&&i| (truth[i] > 0.0) != (analysis.f0[i] > 0.0)).count();
    wrong as f32 / far_from_edges.len() as f32
}

/// Check what every analysis must satisfy, whatever the input.
fn check_shape(analysis: &Analysis, samples: usize, sample_rate: u32) {
    let frames = frame_count(samples, sample_rate);
    assert_eq!(analysis.f0.len(), frames);
    assert_eq!(analysis.energy.len(), frames);
    assert!(analysis.f0.iter().chain(&analysis.energy).all(|v| v.is_finite()));
    assert!(analysis.f0.iter().all(|&hz| hz >= 0.0));
    for note in &analysis.notes {
        assert!(note.start.is_finite() && note.end.is_finite() && note.pitch.is_finite(), "{note:?}");
        assert!(note.end - note.start >= 0.06 - 1e-9, "a note shorter than 60 ms: {note:?}");
    }
    for pair in analysis.notes.windows(2) {
        assert!(pair[0].end <= pair[1].start + 1e-9, "notes overlap or are out of order: {pair:?}");
    }
}

/// Every semitone from E2 to C6, 350 ms each, with 100 ms of silence between.
fn steady_scale() -> Vec<SungNote> {
    (40..=84).enumerate().map(|(i, midi)| SungNote::steady(0.1 + i as f64 * 0.45, 0.35, midi as f32)).collect()
}

fn steady_scale_errors(voice: Voice, sample_rate: u32) {
    let notes = steady_scale();
    let seconds = notes.last().map_or(0.0, |n| n.start + n.length) + 0.1;
    let sung = sing(&voice, &notes, seconds, sample_rate);
    let analysis = analyze(&sung.audio, sample_rate);
    check_shape(&analysis, sung.audio.len(), sample_rate);

    let found = errors(&inner_errors(&sung, &analysis));
    let voicing = voicing_error_rate(&sung, &analysis);
    // Print the worst notes, so a failure shows where the tracker struggles.
    for note in &notes {
        let first = (note.start / HOP_SECONDS).ceil() as usize + EDGE_FRAMES + 1;
        let last = ((note.start + note.length) / HOP_SECONDS).floor() as usize - EDGE_FRAMES - 1;
        let note_errors: Vec<f32> = (first..=last)
            .filter(|&i| analysis.f0[i] > 0.0)
            .map(|i| cents(analysis.f0[i], sung.f0[i]).abs())
            .collect();
        let unvoiced = (first..=last).filter(|&i| analysis.f0[i] == 0.0).count();
        if note_errors.is_empty() || unvoiced > 0 || percentile(&note_errors, 0.5) > 3.0 {
            eprintln!(
                "  MIDI {}: median {:.1} cents, worst {:.1} cents, {unvoiced} unvoiced frames",
                note.pitch,
                if note_errors.is_empty() { f32::NAN } else { percentile(&note_errors, 0.5) },
                note_errors.iter().copied().fold(0.0, f32::max),
            );
        }
    }
    eprintln!(
        "steady notes at {sample_rate} Hz: median {:.2} cents, p95 {:.2} cents, worst {:.1} cents, voicing errors {:.2}%",
        found.median,
        found.p95,
        found.worst,
        voicing * 100.0
    );
    assert!(found.median <= 3.0, "median error {} cents", found.median);
    assert!(found.p95 <= 15.0, "95th percentile error {} cents", found.p95);
    assert!(found.worst <= 600.0, "an octave error: {} cents", found.worst);
    assert!(voicing <= 0.02, "voicing wrong in {}% of frames", voicing * 100.0);
}

#[test]
fn steady_ah_notes_at_44100_hz_are_tracked_to_a_few_cents() {
    steady_scale_errors(Voice::ah(), 44_100);
}

#[test]
fn steady_ee_notes_at_44100_hz_are_tracked_to_a_few_cents() {
    steady_scale_errors(Voice::ee(), 44_100);
}

#[test]
fn steady_ah_notes_at_48000_hz_are_tracked_to_a_few_cents() {
    steady_scale_errors(Voice::ah(), 48_000);
}

#[test]
fn steady_ee_notes_at_48000_hz_are_tracked_to_a_few_cents() {
    steady_scale_errors(Voice::ee(), 48_000);
}

#[test]
fn steady_ah_notes_at_16000_hz_are_tracked_to_a_few_cents() {
    steady_scale_errors(Voice::ah(), 16_000);
}

#[test]
fn steady_ee_notes_at_16000_hz_are_tracked_to_a_few_cents() {
    steady_scale_errors(Voice::ee(), 16_000);
}

#[test]
fn steady_notes_at_96000_hz_are_tracked_to_a_few_cents() {
    steady_scale_errors(Voice::ah(), 96_000);
}

/// Notes across the range, one second each, with 100 ms of silence between.
fn spread_notes(change: impl Fn(SungNote) -> SungNote) -> Vec<SungNote> {
    [43.0, 50.0, 57.0, 64.0, 69.0, 76.0, 81.0]
        .iter()
        .enumerate()
        .map(|(i, &pitch)| change(SungNote::steady(0.1 + i as f64 * 1.1, 1.0, pitch)))
        .collect()
}

/// Pitch errors of the frames inside the notes, and the voicing error rate.
fn pitch_and_voicing_errors(voice: &Voice, notes: &[SungNote]) -> (Errors, f32) {
    let seconds = notes.last().map_or(0.0, |n| n.start + n.length) + 0.1;
    let sung = sing(voice, notes, seconds, 44_100);
    let analysis = analyze(&sung.audio, 44_100);
    check_shape(&analysis, sung.audio.len(), 44_100);
    (errors(&inner_errors(&sung, &analysis)), voicing_error_rate(&sung, &analysis))
}

#[test]
fn the_track_follows_vibrato() {
    for voice in [Voice::ah(), Voice::ee()] {
        let (found, voicing) = pitch_and_voicing_errors(&voice, &spread_notes(|n| n.with_vibrato(60.0, 6.0)));
        eprintln!(
            "vibrato: median {:.2} cents, worst {:.1} cents, voicing errors {:.2}%",
            found.median,
            found.worst,
            voicing * 100.0
        );
        assert!(found.median <= 6.0, "median error {} cents", found.median);
        assert!(found.worst <= 600.0, "an octave error: {} cents", found.worst);
    }
}

#[test]
fn a_breathy_voice_is_tracked() {
    for base in [Voice::ah(), Voice::ee()] {
        let voice = Voice { breath: 0.3, ..base };
        let (found, _) = pitch_and_voicing_errors(&voice, &spread_notes(|n| n));
        eprintln!("breathy: median {:.2} cents, worst {:.1} cents", found.median, found.worst);
        assert!(found.median <= 6.0, "median error {} cents", found.median);
        assert!(found.worst <= 600.0, "an octave error: {} cents", found.worst);
    }
}

/// Up to A4, the synthetic voice is at least 3 dB louder than its breath noise
/// below 4 kHz. Above A4 its harmonics fall under the noise (to -15 dB for
/// "ee" at A5), and an unvoiced reading is fair, so those notes are left out.
#[test]
fn a_breathy_voice_is_voiced_where_it_is_louder_than_its_breath() {
    for base in [Voice::ah(), Voice::ee()] {
        let voice = Voice { breath: 0.3, ..base };
        let notes: Vec<SungNote> = spread_notes(|n| n).into_iter().filter(|n| n.pitch <= 69.0).collect();
        let (_, voicing) = pitch_and_voicing_errors(&voice, &notes);
        eprintln!("breathy: voicing errors {:.2}%", voicing * 100.0);
        assert!(voicing <= 0.02, "voicing wrong in {}% of frames", voicing * 100.0);
    }
}

#[test]
fn silence_is_unvoiced_and_has_no_notes() {
    let silence = vec![0.0f32; 44_100];
    let analysis = analyze(&silence, 44_100);
    check_shape(&analysis, silence.len(), 44_100);
    assert!(analysis.f0.iter().all(|&hz| hz == 0.0));
    assert!(analysis.notes.is_empty());
}

#[test]
fn white_noise_is_unvoiced_and_has_no_long_notes() {
    for sample_rate in [16_000, 44_100, 48_000] {
        let mut noise = Noise::new(42);
        let audio: Vec<f32> = (0..sample_rate * 3).map(|_| 0.5 * noise.sample()).collect();
        let analysis = analyze(&audio, sample_rate);
        check_shape(&analysis, audio.len(), sample_rate);
        let unvoiced = analysis.f0.iter().filter(|&&hz| hz == 0.0).count() as f32 / analysis.f0.len() as f32;
        eprintln!("white noise at {sample_rate} Hz: {:.1}% unvoiced", unvoiced * 100.0);
        assert!(unvoiced >= 0.95, "only {}% unvoiced", unvoiced * 100.0);
        for note in &analysis.notes {
            assert!(note.end - note.start <= 0.1, "a note in noise: {note:?}");
        }
    }
}

#[test]
fn odd_inputs_give_finite_arrays_of_the_right_length() {
    let tone = sing(&Voice::ah(), &[SungNote::steady(0.05, 0.4, 57.0)], 0.5, 44_100).audio;
    let with_offset: Vec<f32> = tone.iter().map(|s| s + 0.4).collect();
    let mut with_bad_samples = tone.clone();
    with_bad_samples[5000] = f32::NAN;
    with_bad_samples[6000] = f32::INFINITY;
    with_bad_samples[7000] = 1e30;
    let inputs: Vec<(Vec<f32>, u32)> = vec![
        (Vec::new(), 44_100),
        (vec![0.3; 100], 44_100),
        (vec![0.5; 44_100], 44_100),
        (with_offset.clone(), 44_100),
        (with_bad_samples, 44_100),
        (tone.clone(), 8_000),
        (tone.clone(), 192_000),
        (vec![1.0; 3], 1),
    ];
    for (audio, sample_rate) in &inputs {
        let analysis = analyze(audio, *sample_rate);
        check_shape(&analysis, audio.len(), *sample_rate);
    }
    let offset_analysis = analyze(&with_offset, 44_100);
    assert_eq!(offset_analysis.notes.len(), 1, "{:?}", offset_analysis.notes);
    assert!((offset_analysis.notes[0].pitch - 57.0).abs() < 0.05);
    assert!(analyze(&[0.1; 50], 0).f0.is_empty());
}

/// Check notes found against notes sung: the same count, each edge within
/// `edge_seconds` and each pitch within `pitch_cents`.
fn check_notes(found: &[Note], sung: &[SungNote], edge_seconds: f64, pitch_cents: f32) {
    eprintln!("found {found:?}");
    assert_eq!(found.len(), sung.len(), "found {found:?}");
    for (note, truth) in found.iter().zip(sung) {
        let start_error = (note.start - truth.start).abs();
        let end_error = (note.end - (truth.start + truth.length)).abs();
        let pitch_error = (note.pitch - truth.pitch).abs() * 100.0;
        assert!(start_error <= edge_seconds, "start off by {start_error} s: {note:?} for {truth:?}");
        assert!(end_error <= edge_seconds, "end off by {end_error} s: {note:?} for {truth:?}");
        assert!(pitch_error <= pitch_cents, "pitch off by {pitch_error} cents: {note:?} for {truth:?}");
    }
}

#[test]
fn notes_separated_by_silence_are_found_with_their_edges_and_pitch() {
    for voice in [Voice::ah(), Voice::ee()] {
        let notes = [SungNote::steady(0.2, 0.5, 57.0), SungNote::steady(0.85, 0.4, 62.3), SungNote::steady(1.4, 0.6, 52.8)];
        let sung = sing(&voice, &notes, 2.2, 44_100);
        let analysis = analyze(&sung.audio, 44_100);
        check_shape(&analysis, sung.audio.len(), 44_100);
        check_notes(&analysis.notes, &notes, 0.03, 5.0);
    }
}

#[test]
fn a_legato_melody_gives_one_note_per_sung_note() {
    // Steps of +1, +2, +3, +5, -7, -5, -3, -2 and -1 semitones.
    let pitches = [55.0, 56.0, 58.0, 61.0, 66.0, 59.0, 54.0, 51.0, 49.0, 48.0];
    let notes: Vec<SungNote> =
        pitches.iter().enumerate().map(|(i, &p)| SungNote::steady(0.2 + i as f64 * 0.3, 0.3, p)).collect();
    for voice in [Voice::ah(), Voice::ee()] {
        let sung = sing(&voice, &notes, 3.6, 44_100);
        let analysis = analyze(&sung.audio, 44_100);
        check_shape(&analysis, sung.audio.len(), 44_100);
        check_notes(&analysis.notes, &notes, 0.04, 8.0);
    }
}

#[test]
fn a_long_note_with_wide_vibrato_stays_one_note() {
    for pitch in [45.0, 60.0, 72.0] {
        let note = SungNote::steady(0.2, 1.5, pitch).with_vibrato(80.0, 5.5);
        let sung = sing(&Voice::ah(), &[note], 1.9, 44_100);
        let analysis = analyze(&sung.audio, 44_100);
        check_shape(&analysis, sung.audio.len(), 44_100);
        assert_eq!(analysis.notes.len(), 1, "{:?}", analysis.notes);
        let error = (analysis.notes[0].pitch - pitch).abs() * 100.0;
        assert!(error <= 8.0, "pitch off by {error} cents");
    }
}

#[test]
fn a_note_that_drifts_stays_one_note() {
    for length in [0.3, 1.0] {
        let note = SungNote::steady(0.2, length, 60.0).with_drift(60.0);
        let sung = sing(&Voice::ah(), &[note], length + 0.4, 44_100);
        let analysis = analyze(&sung.audio, 44_100);
        check_shape(&analysis, sung.audio.len(), 44_100);
        assert_eq!(analysis.notes.len(), 1, "{:?}", analysis.notes);
    }
}

/// Run with `cargo test --release -- --ignored --nocapture analysis_speed`.
#[test]
#[ignore]
fn analysis_runs_30_times_faster_than_real_time() {
    let notes: Vec<SungNote> = (0..100)
        .map(|i| SungNote::steady(i as f64 * 0.6, 0.5, 45.0 + (i % 30) as f32).with_vibrato(40.0, 5.5))
        .collect();
    let seconds = 60.0;
    let sung = sing(&Voice::ah(), &notes, seconds, 44_100);
    let started = std::time::Instant::now();
    let analysis = analyze(&sung.audio, 44_100);
    let elapsed = started.elapsed().as_secs_f64();
    assert_eq!(analysis.f0.len(), frame_count(sung.audio.len(), 44_100));
    let speed = seconds / elapsed;
    eprintln!("analysed {seconds} s of 44.1 kHz audio in {elapsed:.3} s: {speed:.0} times real time");
    assert!(speed >= 30.0, "only {speed:.1} times real time");
}

#[test]
fn every_note_is_inside_the_voiced_frames() {
    let notes = steady_scale();
    let sung = sing(&Voice::ah(), &notes[..6], 3.0, 44_100);
    let analysis = analyze(&sung.audio, 44_100);
    for note in &analysis.notes {
        let first = (note.start / HOP_SECONDS).round() as usize;
        let last = (note.end / HOP_SECONDS).round() as usize;
        let voiced = analysis.f0[first..last].iter().filter(|&&hz| hz > 0.0).count();
        assert!(voiced * 10 >= (last - first) * 9, "{note:?}");
        assert!((hz_to_midi(analysis.f0[(first + last) / 2]) - note.pitch).abs() < 0.5);
    }
}

#[test]
fn no_frame_has_a_pitch_outside_the_tracked_range() {
    // A tone a little above the highest tracked pitch, and one a little below
    // the lowest.
    for rate in [8_000u32, 44_100, 192_000] {
        for hz in [crate::MAX_F0_HZ * 1.11, crate::MIN_F0_HZ * 0.93] {
            let tone: Vec<f32> = (0..rate as usize)
                .map(|i| 0.5 * (std::f32::consts::TAU * hz * i as f32 / rate as f32).sin())
                .collect();
            let analysis = analyze(&tone, rate);
            for (frame, &f0) in analysis.f0.iter().enumerate() {
                assert!(
                    f0 == 0.0 || (crate::MIN_F0_HZ..=crate::MAX_F0_HZ).contains(&f0),
                    "a {hz} Hz tone at {rate} Hz gives frame {frame} a pitch of {f0} Hz"
                );
            }
        }
    }
}

//! The engine on a recording of a real singer.
//!
//! The take is a man singing "Drunken Sailor" with no accompaniment, from the
//! vocadito dataset (see `examples/vocal/CREDITS.md`). People checked its pitch
//! by hand, frame by frame, so the tracker has a real answer to be held to.

// The test only reads WAV files. The examples that share this module also
// write them.
#[path = "../examples/support/wav.rs"]
#[allow(dead_code)]
mod wav;

use std::path::PathBuf;

use lovelace_vocal::{analysis, hz_to_midi, mono, plan, render, Analysis, Curve, Key, VocalEdit, HOP_SECONDS};

fn example(file: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/vocal").join(file)
}

/// The take and its sample rate.
fn sailor() -> (Vec<f32>, u32) {
    let take = wav::read(&example("sailor.wav")).expect("read examples/vocal/sailor.wav");
    (mono(&take.channels), take.sample_rate)
}

/// The pitch people marked: `(seconds, Hz)`, with `0.0` where nobody sings.
fn marked_pitch() -> Vec<(f64, f32)> {
    std::fs::read_to_string(example("sailor_f0.csv"))
        .expect("read examples/vocal/sailor_f0.csv")
        .lines()
        .map(|line| {
            let (seconds, hz) = line.split_once(',').expect("two columns");
            (seconds.parse().expect("seconds"), hz.parse().expect("Hz"))
        })
        .collect()
}

/// The tracked pitch at `seconds`, in Hz.
fn tracked_at(analysis: &Analysis, seconds: f64) -> f32 {
    let frame = ((seconds / HOP_SECONDS).round() as usize).min(analysis.f0.len() - 1);
    analysis.f0[frame]
}

fn cents_between(a: f32, b: f32) -> f32 {
    (hz_to_midi(a) - hz_to_midi(b)) * 100.0
}

#[test]
fn the_tracker_agrees_with_the_pitch_people_marked() {
    let (take, sample_rate) = sailor();
    let heard = analysis::analyze(&take, sample_rate);

    let sung: Vec<(f64, f32)> = marked_pitch().into_iter().filter(|&(_, hz)| hz > 0.0).collect();
    let found = sung.iter().filter(|&&(seconds, _)| tracked_at(&heard, seconds) > 0.0).count();
    let close = sung
        .iter()
        .filter(|&&(seconds, hz)| {
            let tracked = tracked_at(&heard, seconds);
            tracked > 0.0 && cents_between(tracked, hz).abs() <= 50.0
        })
        .count();

    let found_share = found as f64 / sung.len() as f64;
    let close_share = close as f64 / sung.len() as f64;
    assert!(found_share >= 0.95, "the tracker must hear a voice in 95 percent of the sung frames, and it hears {:.1} percent", found_share * 100.0);
    assert!(close_share >= 0.92, "the tracker must be within 50 cents on 92 percent of the sung frames, and it is on {:.1} percent", close_share * 100.0);
}

#[test]
fn the_take_as_a_female_lead_sounds_at_the_planned_pitch() {
    let (take, sample_rate) = sailor();
    let edit = VocalEdit {
        key: Key::parse("C# minor"),
        tune: 1.0,
        glide: 0.03,
        vibrato: 0.6,
        transpose: Curve::constant(12.0),
        gender: Curve::constant(0.9),
        breath: Curve::constant(0.12),
        ..VocalEdit::default()
    };
    let heard = analysis::analyze(&take, sample_rate);
    let planned = plan::plan(&heard, &edit);
    let lead = render::render(&[take], sample_rate, &heard, &planned).remove(0);
    let heard_in_lead = analysis::analyze(&lead, sample_rate);

    let mut errors: Vec<f32> = planned
        .f0
        .iter()
        .zip(&heard_in_lead.f0)
        .filter(|(&wanted, &got)| wanted > 0.0 && got > 0.0)
        .map(|(&wanted, &got)| cents_between(got, wanted).abs())
        .collect();
    errors.sort_by(f32::total_cmp);
    let planned_voiced = planned.f0.iter().filter(|&&hz| hz > 0.0).count();

    assert!(
        errors.len() * 10 >= planned_voiced * 8,
        "the lead must be heard as a voice on 80 percent of the planned frames, and it is on {} of {planned_voiced}",
        errors.len()
    );
    let median = errors[errors.len() / 2];
    assert!(median < 15.0, "the lead must sit within 15 cents of the plan on most frames, and the median is {median:.1} cents");
    let octave_off = errors.iter().filter(|&&cents| cents > 600.0).count();
    assert!(octave_off * 100 <= errors.len(), "at most 1 percent of the frames may be half an octave off, and {octave_off} of {} are", errors.len());
}

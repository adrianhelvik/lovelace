use super::*;
use std::{array, f32::consts::TAU};

// Use actual gesture rows with a flat measurement table to exercise the
// streaming clock without playing 1,207 calibration sounds in debug builds.
fn instrument() -> PreparedVoice {
    PreparedVoice {
        profile: None,
        bank: Arc::new(Bank::test_postures()),
    }
}

fn vowel(i: usize) -> AudioHop {
    array::from_fn(|j| {
        let phase = (i * HOP + j) as f32 * TAU * 207.0 / RATE as f32;
        0.16 * phase.sin() - 0.05 * (2.0 * phase).cos()
    })
}

fn drain(stream: &mut Revoicer) -> Vec<Frame> {
    let mut tail = Vec::new();
    while let Some(frame) = stream.finish().unwrap() {
        tail.push(frame);
    }
    assert_eq!(stream.finish().unwrap(), None);
    assert_eq!(stream.push(&vowel(0), 0.0), Err(StreamError::Finished));
    tail
}

#[test]
fn every_accepted_block_is_returned_once_including_short_takes() {
    let instrument = instrument();
    assert!(instrument.stream(4).is_err());
    for (passes, count) in [(0, 0), (1, 1), (2, 10), (3, 34)] {
        let mut stream = instrument.stream(passes).unwrap();
        assert_eq!(stream.delay_hops(), 14 + 5 * passes);
        let mut heard = Vec::new();
        for i in 0..count {
            let result = stream.push(&vowel(i), 0.0).unwrap();
            assert_eq!(result.is_some(), i >= stream.delay_hops());
            heard.extend(result);
        }
        assert!(stream.trailing_target().is_none());
        heard.extend(drain(&mut stream));
        assert_eq!(heard.len(), count);
        for (i, frame) in heard.iter().enumerate() {
            assert_eq!(frame.index, i);
            assert!(frame.audio.iter().all(|x| x.is_finite()));
        }
        assert_eq!(stream.trailing_target().is_some(), count > 0);
    }
}

#[test]
fn movements_alone_reproduce_the_first_and_last_samples() {
    let mut stream = instrument().stream(1).unwrap();
    let mut frames = Vec::new();
    for i in 0..55 {
        let interval = if i < 27 { 0.0 } else { -3.5 };
        frames.extend(stream.push(&vowel(i), interval).unwrap());
    }
    frames.extend(drain(&mut stream));

    let mut replay = Renderer::primed(None).unwrap();
    let mut played = Vec::new();
    for target in frames
        .iter()
        .map(|frame| frame.target)
        .chain(stream.trailing_target())
    {
        replay.set_target(target).unwrap();
        // The size of an output device's request need not be a full hop.
        let mut data = [0.0; HOP];
        for chunk in data.chunks_mut(37) {
            replay.render(chunk);
        }
        played.extend(data);
    }
    let expected = frames
        .iter()
        .flat_map(|frame| frame.audio)
        .collect::<Vec<_>>();
    assert!(expected.iter().any(|v| v.abs() > 1e-6));
    assert_eq!(expected, played[RESPONSE..RESPONSE + expected.len()]);
}

#[test]
fn pitch_edits_stay_on_the_input_clock_and_leave_future_estimates_alone() {
    let voice = instrument();
    let mut a = voice.stream(1).unwrap();
    let mut b = voice.stream(1).unwrap();
    let mut plain = Vec::new();
    let mut shifted = Vec::new();
    let change = 17..29;
    for i in 0..42 {
        let up = if change.contains(&i) { 12.0 } else { 0.0 };
        plain.extend(a.push(&vowel(i), 0.0).unwrap());
        shifted.extend(b.push(&vowel(i), up).unwrap());
    }
    plain.extend(drain(&mut a));
    shifted.extend(drain(&mut b));
    for (i, (x, y)) in plain.iter().zip(&shifted).enumerate() {
        let mut expected = x.target;
        if change.contains(&i) {
            expected.voice.pitch_hz *= 2.0;
            expected.gains[0] *= 2.0_f32.powf(-1.09);
        }
        assert_eq!(expected, y.target);
    }
    assert_eq!(a.trailing_target(), b.trailing_target());
}

#[test]
fn invalid_input_does_not_advance_the_controller() {
    let mut stream = instrument().stream(0).unwrap();
    for i in 0..stream.delay_hops() {
        assert!(stream.push(&vowel(i), 0.0).unwrap().is_none());
    }
    let mut rejected = vowel(16);
    rejected[4] = f32::NAN;
    assert_eq!(stream.push(&rejected, 0.0), Err(StreamError::NonFinite(4)));
    assert_eq!(
        stream.push(&vowel(16), 25.0),
        Err(StreamError::Interval(25.0))
    );
    assert_eq!(drain(&mut stream).len(), stream.delay_hops());
}

#[test]
fn silence_stays_silent_through_correction_and_rejected_gains_are_atomic() {
    let mut stream = instrument().stream(1).unwrap();
    for _ in 0..3 {
        stream.push(&[0.0; HOP], 0.0).unwrap();
    }
    assert!(drain(&mut stream)
        .iter()
        .all(|f| f.audio.iter().all(|&x| x == 0.0)));
    let mut target = stream.trailing_target().unwrap();
    let mut a = Renderer::primed(None).unwrap();
    let mut b = Renderer::primed(None).unwrap();
    target.voice.pressure_pa = 900.0;
    target.voice.adduction = 0.86;
    target.gains = [0.9, 0.0];
    a.set_target(target).unwrap();
    b.set_target(target).unwrap();
    target.voice.pitch_hz = 550.0;
    target.gains[1] = f32::NAN;
    assert!(a.set_target(target).is_err());
    let mut x = [0.0; HOP * 9];
    let mut y = [0.0; HOP * 9];
    a.render(&mut x);
    b.render(&mut y);
    assert!(x.iter().any(|v| v.abs() > 1e-6));
    assert_eq!(x, y);
}

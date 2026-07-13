use lovelace::{render_to_samples, RenderConfig};

fn render_stereo_pan(position: f64) -> Vec<f32> {
    let source = format!(
        r#"
pattern riff = {{
  A4:4
}}

synth tone = saw(440hz)
  -> lpf(3200hz, 0.10)

track lead {{
  tone plays riff
}}

section test {{
  lead |> pan({})
}}

song pan_song {{
  ctx tempo = 120
  test
}}

play(pan_song)
"#,
        position
    );

    let config = RenderConfig {
        sample_rate: 44100.0,
        duration_seconds: 1.2,
        channels: 2,
        rng_seed: Some(12345),
    };

    render_to_samples(&source, &config).expect("stereo pan render should succeed")
}

fn stereo_rms(samples: &[f32]) -> (f64, f64) {
    let mut sum_l = 0.0;
    let mut sum_r = 0.0;
    let mut frames = 0usize;

    for frame in samples.chunks_exact(2) {
        sum_l += (frame[0] as f64).powi(2);
        sum_r += (frame[1] as f64).powi(2);
        frames += 1;
    }

    if frames == 0 {
        return (0.0, 0.0);
    }

    (
        (sum_l / frames as f64).sqrt(),
        (sum_r / frames as f64).sqrt(),
    )
}

#[test]
fn test_track_pan_transform_routes_signal_left_and_right() {
    let left = render_stereo_pan(-1.0);
    let right = render_stereo_pan(1.0);

    let (left_l, left_r) = stereo_rms(&left);
    let (right_l, right_r) = stereo_rms(&right);

    assert!(left_l > left_r * 2.0, "hard-left pan should bias left channel");
    assert!(right_r > right_l * 2.0, "hard-right pan should bias right channel");
}

/// Sprint 591: a per-note `(pan: …)` attribute must move the stereo image —
/// the expression-lane demo ("draw a pan ramp, hear the line sweep L→R") is
/// only real if the engine renders it, not just the preview.
///
/// This drives the FULL pipeline (parse → HIR → VM → schedule_note_full →
/// engine) with a two-note run: the first note hard-left, the second hard-right.
/// The first half of the render must bias the left channel and the second half
/// the right — i.e. channel energy migrates across time, an audible sweep.
///
/// HONEST SCOPE: per-note pan is applied by mutating the whole track's
/// constant-power pan at each note-on (`set_track_pan`), not by a truly
/// independent per-voice panner at the voice-sum stage (the voice pool mixes
/// mono). For a sequential melody — the demo case — this is indistinguishable
/// from per-voice pan. Two notes of *different* pan sounding *simultaneously*
/// would collapse to the later note's pan; that limitation is out of scope here
/// and documented in the sprint doc.
#[test]
fn test_per_note_pan_sweeps_left_to_right() {
    let source = r#"
pattern riff = {
  A4:2(pan: -1) >> A4:2(pan: 1)
}

synth tone = saw(440hz)
  -> lpf(3200hz, 0.10)

track lead {
  tone plays riff
}

section test {
  lead
}

song pan_song {
  ctx tempo = 120
  test
}

play(pan_song)
"#;

    let config = RenderConfig {
        sample_rate: 44100.0,
        duration_seconds: 2.2,
        channels: 2,
        rng_seed: Some(12345),
    };
    let samples = render_to_samples(source, &config).expect("per-note pan render should succeed");

    // Split into first note (0..1s, panned left) and second note (1..2s, right).
    // Use the middle of each note to avoid the note-on transient / release tail.
    let frame = |secs: f64| (secs * 44100.0) as usize * 2;
    let first = &samples[frame(0.2)..frame(0.8)];
    let second = &samples[frame(1.2)..frame(1.8)];

    let (first_l, first_r) = stereo_rms(first);
    let (second_l, second_r) = stereo_rms(second);

    assert!(
        first_l > first_r * 2.0,
        "first note (pan -1) should bias LEFT: l={first_l}, r={first_r}"
    );
    assert!(
        second_r > second_l * 2.0,
        "second note (pan +1) should bias RIGHT: l={second_l}, r={second_r}"
    );
    // The image must actually MOVE — left dominance in note 1, right in note 2.
    assert!(
        first_l > second_l && second_r > first_r,
        "energy should migrate L→R across the two notes"
    );
}

#[test]
fn test_default_track_pan_is_centered() {
    let source = r#"
pattern riff = {
  A4:4
}

synth tone = saw(440hz)

track lead {
  tone plays riff
}

section test {
  lead
}

song pan_song {
  ctx tempo = 120
  test
}

play(pan_song)
"#;

    let config = RenderConfig {
        sample_rate: 44100.0,
        duration_seconds: 1.2,
        channels: 2,
        rng_seed: Some(12345),
    };
    let samples = render_to_samples(source, &config).expect("center pan render should succeed");
    let (l, r) = stereo_rms(&samples);
    let ratio = if r > 0.0 { l / r } else { 0.0 };

    assert!(ratio > 0.9 && ratio < 1.1, "default pan should be centered");
}

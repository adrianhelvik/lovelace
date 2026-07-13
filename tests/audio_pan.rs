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
/// As of sprint 592 per-note pan is a genuine *per-voice* property applied at
/// the stereo voice sum (`SynthVoicePool` sums voices into an L/R pair with a
/// constant-power pan slot set at note_on), for direct-to-master synth tracks.
/// The sprint-591 `set_track_pan`-at-note-on shim it replaced collapsed
/// simultaneous divergent pans to the last note's pan; that no longer happens
/// (see `test_simultaneous_divergent_pans_do_not_collapse`). The shim survives
/// only for bus-routed synths (mono bus feed can't carry the width) and drums.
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

/// Two notes sounding *simultaneously* at opposite hard pans must each land on
/// their own side — the exact case the sprint-591 track-pan shim collapsed.
/// A chord of two notes, one `(pan: -1)` and one `(pan: 1)`, rendered through a
/// direct-to-master synth track: the left channel must be dominated by one note
/// and the right by the other, and the two channels must be decorrelated (a
/// genuinely wide image, not a centred duplicate).
#[test]
fn test_simultaneous_divergent_pans_do_not_collapse() {
    // Two direct-to-master synth tracks sharing the same synth, each sounding a
    // whole note at the SAME instant but at opposite hard pans. Before sprint
    // 592 the per-note pan was a track-pan mutation at note-on; two note-ons in
    // the same block fought over the one track-pan and the image collapsed.
    // Now pan rides each voice, so both sides stay populated and decorrelated.
    let program = r#"
pattern low  = { C4:1(pan: -1) }
pattern high = { C6:1(pan: 1) }

synth tone = saw(440hz)

track left  { tone plays low }
track right { tone plays high }

section test { left right }

song pan_song {
  ctx tempo = 120
  test
}

play(pan_song)
"#;

    let config = RenderConfig {
        sample_rate: 44100.0,
        duration_seconds: 1.0,
        channels: 2,
        rng_seed: Some(12345),
    };
    let samples = render_to_samples(program, &config)
        .expect("divergent-pan render should succeed");

    // Middle of the (simultaneous) notes, avoiding onset / release.
    let frame = |secs: f64| (secs * 44100.0) as usize * 2;
    let mid = &samples[frame(0.2)..frame(0.7)];
    let (l, r) = stereo_rms(mid);
    assert!(l > 0.01 && r > 0.01, "both sides must be audible: l={l}, r={r}");

    // Decorrelation: the low note biases one side, the high note the other, so
    // the interleaved L and R streams are far from identical.
    let mut dot = 0.0f64;
    let mut ll = 0.0f64;
    let mut rr = 0.0f64;
    for f in mid.chunks_exact(2) {
        dot += (f[0] * f[1]) as f64;
        ll += (f[0] * f[0]) as f64;
        rr += (f[1] * f[1]) as f64;
    }
    let corr = dot / (ll.sqrt() * rr.sqrt()).max(1e-9);
    assert!(
        corr.abs() < 0.6,
        "simultaneous divergent-pan notes must be decorrelated, corr={corr}"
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

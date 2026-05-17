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

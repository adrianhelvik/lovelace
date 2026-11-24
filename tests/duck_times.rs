//! A duck's attack and release are the times the song gives it: a duck that
//! recovers over 20 ms sounds different from one that recovers over a second.

use lovelace::{render_to_samples, RenderConfig};

const SAMPLE_RATE: f64 = 44100.0;

/// A steady sine pad on its own bus, ducked by one kick at the start of the
/// song. `duck` is the body of the `duck { … }` declaration after `amount`,
/// or `None` for the pad without a duck.
fn try_render(duck: Option<&str>) -> Result<Vec<f32>, String> {
    let duck_block = duck.map_or(String::new(), |times| {
        format!("duck {{\n  trigger: kick_bus\n  target: pad_bus\n  amount: -12.0db\n  {times}\n}}\n")
    });
    let source = format!(
        r#"
pattern pad_p = {{
  C4:1
}}

pattern kick_p = {{
  C1:4
}}

synth pad = sine(@pitch)
synth k = kick(0.9)

track padtrk {{
  pad plays pad_p
}}

track kicktrk {{
  k plays kick_p
}}

section s {{
  padtrk:2bars + kicktrk:2bars
}}

song sng {{
  ctx tempo = 120
  s
}}

bus kick_bus {{
  inputs: [kicktrk]
}}

bus pad_bus {{
  inputs: [padtrk]
}}

{duck_block}
master {{ mix [kick_bus: -120db, pad_bus: 0db] }}
play(sng)
"#
    );
    let config = RenderConfig {
        sample_rate: SAMPLE_RATE,
        duration_seconds: 2.0,
        channels: 2,
        rng_seed: Some(12345),
    };
    render_to_samples(&source, &config).map_err(|error| error.to_string())
}

fn render(duck: Option<&str>) -> Vec<f32> {
    try_render(duck).expect("duck render should succeed")
}

/// The pad's level between `from` and `to` seconds, ducked against dry: 1.0
/// is no duck, 0.25 is the full −12 dB.
fn gain(ducked: &[f32], dry: &[f32], from: f64, to: f64) -> f64 {
    let window = |samples: &[f32]| -> f64 {
        let (start, end) = ((from * SAMPLE_RATE) as usize * 2, (to * SAMPLE_RATE) as usize * 2);
        let slice = &samples[start..end];
        (slice.iter().map(|s| (*s as f64).powi(2)).sum::<f64>() / slice.len() as f64).sqrt()
    };
    window(ducked) / window(dry)
}

#[test]
fn a_short_release_recovers_fast_and_a_long_one_slowly() {
    let dry = render(None);
    let short = render(Some("attack: 1ms\n  release: 20ms"));
    let long = render(Some("attack: 1ms\n  release: 1000ms"));

    // The kick has stopped ducking by 0.15 s. A 20 ms release has given the
    // pad back long before 0.6 s. A 1 s release has not.
    let short_gain = gain(&short, &dry, 0.60, 0.65);
    let long_gain = gain(&long, &dry, 0.60, 0.65);
    assert!(short_gain > 0.95, "a 20 ms release must be back by 0.6 s, gain {short_gain:.3}");
    assert!(long_gain < 0.7, "a 1000 ms release must still be down at 0.6 s, gain {long_gain:.3}");
}

#[test]
fn a_release_in_seconds_is_the_same_as_in_milliseconds() {
    let dry = render(None);
    let ms = render(Some("attack: 1ms\n  release: 1000ms"));
    let s = render(Some("attack: 1ms\n  release: 1s"));
    let plain = render(Some("attack: 0.001\n  release: 1.0"));
    let reference = gain(&ms, &dry, 0.60, 0.65);
    for (name, render) in [("1s", &s), ("a plain 1.0", &plain)] {
        let g = gain(render, &dry, 0.60, 0.65);
        assert!((g - reference).abs() < 0.02, "a release of {name} must match 1000ms: {g:.3} vs {reference:.3}");
    }
}

#[test]
fn a_short_attack_ducks_at_once_and_a_long_one_gives_in_slowly() {
    let dry = render(None);
    let fast = render(Some("attack: 1ms\n  release: 200ms"));
    let slow = render(Some("attack: 150ms\n  release: 200ms"));

    // 10 to 20 ms into the kick: a 1 ms attack is fully down, a 150 ms
    // attack has barely begun.
    let fast_gain = gain(&fast, &dry, 0.010, 0.020);
    let slow_gain = gain(&slow, &dry, 0.010, 0.020);
    assert!(fast_gain < 0.35, "a 1 ms attack must be down by 10 ms, gain {fast_gain:.3}");
    assert!(slow_gain > 0.8, "a 150 ms attack must barely have begun at 10 ms, gain {slow_gain:.3}");
}

#[test]
fn a_time_that_is_not_a_time_is_an_error_not_a_default() {
    for (times, wrong) in [
        ("attack: \"fast\"\n  release: 100ms", "attack"),
        ("attack: 5ms\n  release: -12.0db", "release"),
        ("attack: 5ms\n  release: -0.5", "release"),
    ] {
        let error = try_render(Some(times)).expect_err("a duck with a bad time must not render");
        assert!(
            error.contains(&format!("duck's {wrong}")),
            "the error must name the {wrong}, got: {error}"
        );
    }
}

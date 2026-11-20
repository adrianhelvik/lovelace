//! Stereo through a synth's per-note chain, a sample synth, a bus and a duck.
//!
//! Every test renders a full program, so it checks the path a song takes, not
//! one processor on its own.

use lovelace::{render_to_samples_capped, RenderConfig};

const SR: f64 = 44100.0;

fn config(channels: usize, seconds: f64) -> RenderConfig {
    RenderConfig { sample_rate: SR, duration_seconds: seconds, channels, rng_seed: Some(7) }
}

fn render(source: &str, channels: usize, seconds: f64) -> Vec<f32> {
    render_to_samples_capped(source, &config(channels, seconds)).expect("the program must render")
}

/// Left and right of an interleaved stereo render.
fn split(samples: &[f32]) -> (Vec<f32>, Vec<f32>) {
    let left = samples.iter().step_by(2).copied().collect();
    let right = samples.iter().skip(1).step_by(2).copied().collect();
    (left, right)
}

fn rms(x: &[f32]) -> f64 {
    (x.iter().map(|&v| (v as f64).powi(2)).sum::<f64>() / x.len().max(1) as f64).sqrt()
}

fn peak(x: &[f32]) -> f32 {
    x.iter().fold(0.0f32, |p, v| p.max(v.abs()))
}

/// RMS of `left - right`: zero for a mono image.
fn side_rms(samples: &[f32]) -> f64 {
    let (l, r) = split(samples);
    let side: Vec<f32> = l.iter().zip(&r).map(|(a, b)| a - b).collect();
    rms(&side)
}

fn song(synth: &str, extra: &str) -> String {
    format!(
        "synth S = {synth}\n\
         pattern p {{ C4:4 >> E4:4 }}\n\
         track t {{ S plays p }}\n\
         section m {{ t }}\n\
         song s {{ section m {{ t }} }}\n\
         {extra}\n\
         play(s)"
    )
}

// ── A wide source keeps its width through the per-note stages ───────────────

#[test]
fn a_wide_supersaw_stays_wide_through_a_filter_before_its_adsr() {
    let bare = side_rms(&render(&song("supersaw(@pitch, 7, 25, 1) -> adsr(0.01, 0.1, 1, 0.1)", ""), 2, 1.0));
    let filtered = side_rms(&render(
        &song("supersaw(@pitch, 7, 25, 1) -> lpf(18000) -> adsr(0.01, 0.1, 1, 0.1)", ""),
        2,
        1.0,
    ));
    assert!(bare > 0.01, "the bare supersaw must be wide, side rms={bare:.5}");
    assert!(
        filtered > 0.7 * bare,
        "an open filter before the adsr must keep the width: side rms {filtered:.5}, without the filter {bare:.5}"
    );
}

// ── A sample synth keeps the file's stereo image ────────────────────────────

/// Write a one-second stereo WAV with a sine on the left and its inverse on
/// the right, and return its path.
fn out_of_phase_wav(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("lovelace-stereo-routing-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    let frames = SR as usize;
    let mut samples = Vec::with_capacity(2 * frames);
    for i in 0..frames {
        let v = (0.5 * (2.0 * std::f64::consts::PI * 330.0 * i as f64 / SR).sin()) as f32;
        samples.push(v);
        samples.push(-v);
    }
    lovelace::write_wav(&path, &samples, SR as u32, 2).unwrap();
    path
}

#[test]
fn a_sample_synth_keeps_an_out_of_phase_stereo_file_audible() {
    let path = out_of_phase_wav("out_of_phase.wav");
    let source = song(&format!("file(\"{}\") -> adsr(0.01, 0.1, 1, 0.1)", path.display()), "");
    let samples = render(&source, 2, 0.8);
    let (l, r) = split(&samples);
    assert!(peak(&l) > 0.05, "the left side must sound, peak={}", peak(&l));
    let mirrored = l.iter().zip(&r).map(|(a, b)| (a + b).abs()).fold(0.0f32, f32::max);
    assert!(
        mirrored < 0.05 * peak(&l),
        "the right side must stay the inverse of the left: |L+R| peak {mirrored}, left peak {}",
        peak(&l)
    );
}

// ── A unity bus keeps the level ─────────────────────────────────────────────

#[test]
fn a_unity_bus_keeps_the_level_of_a_mono_render() {
    let synth = "sine(@pitch) -> adsr(0.01, 0.1, 1, 0.1)";
    for channels in [1, 2] {
        let direct = rms(&render(&song(synth, ""), channels, 1.0));
        let bussed = rms(&render(&song(synth, "bus b { inputs: [t] }"), channels, 1.0));
        let db = 20.0 * (bussed / direct).log10();
        assert!(
            db.abs() < 0.1,
            "with {channels} channel(s), a unity bus must keep the level: direct rms {direct:.5}, bus rms {bussed:.5} ({db:+.2} dB)"
        );
    }
}

// ── A duck hears both sides of its trigger bus ──────────────────────────────

fn duck_song(trigger_pan: f64, with_duck: bool) -> String {
    let duck = if with_duck {
        "duck { trigger: kick_bus  target: pad_bus  amount: -18.0db  attack: 4.0ms  release: 150.0ms }"
    } else {
        ""
    };
    format!(
        "synth k = sine(@pitch) -> adsr(0.001, 0.05, 1, 0.05)\n\
         synth p = saw(@pitch) -> lpf(1200, 0.4) -> adsr(0.01, 0.1, 1, 0.1)\n\
         pattern pk = {{ C2:4(pan: {trigger_pan}) >> C2:4(pan: {trigger_pan}) >> C2:4(pan: {trigger_pan}) >> C2:4(pan: {trigger_pan}) }}\n\
         pattern pp = {{ C4:1 }}\n\
         track kt {{ k plays pk }}\n\
         track pt {{ p plays pp }}\n\
         section main {{ kt:1bars + pt:1bars }}\n\
         song s {{ ctx tempo = 120; structure {{ main }} }}\n\
         bus kick_bus {{ inputs: [kt] }}\n\
         bus pad_bus {{ inputs: [pt] }}\n\
         {duck}\n\
         play(s)"
    )
}

#[test]
fn a_duck_reacts_to_a_trigger_on_the_right_side_only() {
    // The kick is muted at the master so only the pad is measured.
    let measure = |pan: f64, duck: bool| {
        let source = duck_song(pan, duck).replace("play(s)", "master { mix [kick_bus: -120db, pad_bus: 0db] }\nplay(s)");
        rms(&render(&source, 2, 2.0))
    };
    let mut ratios = Vec::new();
    for pan in [-1.0, 1.0] {
        let dry = measure(pan, false);
        let ducked = measure(pan, true);
        assert!(
            ducked < 0.8 * dry && ducked > 0.05 * dry,
            "a trigger panned to {pan} must duck the pad but not silence it: ducked rms {ducked:.5}, dry rms {dry:.5}"
        );
        ratios.push(ducked / dry);
    }
    assert!(
        (ratios[0] - ratios[1]).abs() < 0.05,
        "a trigger on the left and one on the right must duck the pad the same: {ratios:?}"
    );
}

#[test]
fn a_duck_whose_trigger_and_target_are_one_bus_is_an_error() {
    let source = duck_song(0.0, false).replace(
        "play(s)",
        "duck { trigger: pad_bus  target: pad_bus  amount: -12db  attack: 1ms  release: 200ms }\nplay(s)",
    );
    match render_to_samples_capped(&source, &config(2, 1.0)) {
        Ok(_) => panic!("ducking a bus by itself must be an error"),
        Err(error) => {
            let message = error.to_string();
            assert!(message.contains("pad_bus"), "the error must mention the bus: {message}");
        }
    }
}

#[test]
fn a_duck_whose_trigger_and_target_share_a_track_still_ducks() {
    // The pad track feeds both buses, so the trigger bus hears it too.
    let program = |duck: bool| {
        duck_song(0.0, duck)
            .replace("bus kick_bus { inputs: [kt] }", "bus kick_bus { inputs: [kt, pt] }")
            .replace("play(s)", "master { mix [kick_bus: -120db, pad_bus: 0db] }\nplay(s)")
    };
    let dry = rms(&render(&program(false), 2, 2.0));
    let ducked = rms(&render(&program(true), 2, 2.0));
    assert!(dry > 0.01, "the pad must sound, rms {dry:.5}");
    assert!(
        ducked < 0.9 * dry && ducked > 0.05 * dry,
        "the duck must turn the pad down without silencing it: ducked rms {ducked:.5}, dry rms {dry:.5}"
    );
}

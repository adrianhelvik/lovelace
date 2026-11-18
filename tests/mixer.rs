//! The mixer stage: per-strip gain, pan, mute and solo in front of a compiled
//! mix program. Each test feeds known stems and reads the mixed output.

use lovelace::audio::mixer::{Mixer, MasterParams, StripParams, RAMP_FRAMES};
use lovelace::{prepare_audio_engine, RenderConfig};

const SR: f64 = 44100.0;

fn config() -> RenderConfig {
    RenderConfig { sample_rate: SR, duration_seconds: 1.0, channels: 2, rng_seed: Some(1) }
}

/// A mix program with one silent input track per name, plus `extra` source
/// (buses, ducks, master) after the song.
fn mix_program(names: &[&str], extra: &str) -> String {
    let mut src = String::from("synth s_in {\n  out = sine(@pitch)\n}\n\npattern p_in = {\n  r:1bars\n}\n\n");
    for name in names {
        src.push_str(&format!("track {name} {{\n  s_in plays p_in\n}}\n\n"));
    }
    let lines = names.iter().map(|n| format!("{n}:1bars")).collect::<Vec<_>>().join("\n  + ");
    src.push_str(&format!("section main {{\n  {lines}\n}}\n\nsong s {{\n  ctx tempo = 120\n  structure {{ main }}\n}}\n\n{extra}\nplay(s)\n"));
    src
}

fn mixer(names: &[&str], extra: &str) -> Mixer {
    let engine = prepare_audio_engine(&mix_program(names, extra), &config()).expect("mix program compiles");
    let inputs: Vec<Vec<String>> = names.iter().map(|n| vec![n.to_string()]).collect();
    Mixer::new(engine, &inputs).expect("mixer takes over the input tracks")
}

/// A steady stereo tone: left and right at the given amplitudes.
fn tone(frames: usize, start: usize, left: f32, right: f32) -> Vec<f32> {
    (0..frames)
        .flat_map(|i| {
            let s = ((start + i) as f32 * 440.0 * std::f32::consts::TAU / SR as f32).sin();
            [s * left, s * right]
        })
        .collect()
}

/// Run `blocks` blocks; `stem(strip, block)` gives each strip's input.
fn run(mixer: &mut Mixer, blocks: usize, mut stem: impl FnMut(usize, usize) -> Vec<f32>, mut before: impl FnMut(&mut Mixer, usize)) -> Vec<f32> {
    let frames = mixer.block_frames();
    let mut out = Vec::new();
    let mut block = vec![0.0; frames * 2];
    for b in 0..blocks {
        before(mixer, b);
        let stems: Vec<Vec<f32>> = (0..mixer.strip_count()).map(|s| stem(s, b)).collect();
        let refs: Vec<&[f32]> = stems.iter().map(|s| s.as_slice()).collect();
        mixer.process(&refs, &mut block);
        out.extend_from_slice(&block);
    }
    out
}

fn peak(samples: &[f32]) -> f32 {
    samples.iter().fold(0.0f32, |m, s| m.max(s.abs()))
}

fn channel(samples: &[f32], c: usize) -> Vec<f32> {
    samples.chunks_exact(2).map(|f| f[c]).collect()
}

#[test]
fn centred_unity_strip_passes_its_stem_unchanged() {
    let mut m = mixer(&["t_1"], "");
    let frames = m.block_frames();
    let out = run(&mut m, 8, |_, b| tone(frames, b * frames, 0.3, 0.2), |_, _| {});
    let expected: Vec<f32> = (0..8).flat_map(|b| tone(frames, b * frames, 0.3, 0.2)).collect();
    let max_err = out.iter().zip(&expected).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
    assert!(max_err < 1e-6, "a centred unity strip must not change its stem, max error {max_err}");
}

#[test]
fn gain_above_unity_raises_the_level() {
    let mut m = mixer(&["t_1"], "");
    let frames = m.block_frames();
    m.set_strip(0, StripParams { gain: 2.0, ..StripParams::default() });
    let out = run(&mut m, 8, |_, b| tone(frames, b * frames, 0.2, 0.2), |_, _| {});
    let p = peak(&out);
    assert!((p - 0.4).abs() < 1e-3, "gain 2.0 on a 0.2 peak stem should peak at 0.4, got {p}");
}

#[test]
fn gain_is_a_pure_scale_of_the_stem() {
    let frames;
    let quiet = {
        let mut m = mixer(&["t_1"], "");
        frames = m.block_frames();
        m.set_strip(0, StripParams { gain: 0.25, ..StripParams::default() });
        run(&mut m, 8, |_, b| tone(frames, b * frames, 0.5, 0.5), |_, _| {})
    };
    let full = {
        let mut m = mixer(&["t_1"], "");
        run(&mut m, 8, |_, b| tone(frames, b * frames, 0.5, 0.5), |_, _| {})
    };
    for (q, f) in quiet.iter().zip(&full) {
        assert!((q - f * 0.25).abs() < 1e-6, "the fader must only scale: {q} vs {}", f * 0.25);
    }
}

#[test]
fn pan_hard_left_moves_a_centred_mono_stem_to_the_left() {
    let mut m = mixer(&["t_1"], "");
    let frames = m.block_frames();
    m.set_strip(0, StripParams { pan: -1.0, ..StripParams::default() });
    // A mono source as the engine renders it at centre: both sides at -3 dB.
    let out = run(&mut m, 8, |_, b| tone(frames, b * frames, 0.5_f32.sqrt() * 0.5, 0.5_f32.sqrt() * 0.5), |_, _| {});
    let (l, r) = (peak(&channel(&out, 0)), peak(&channel(&out, 1)));
    assert!((l - 0.5).abs() < 1e-3, "hard left keeps the full mono level on the left, got {l}");
    assert!(r < 1e-4, "hard left leaves the right silent, got {r}");
}

#[test]
fn mute_solo_and_solo_defeat_choose_who_is_heard() {
    let mut m = mixer(&["t_1", "t_2", "t_3"], "");
    let frames = m.block_frames();
    // Each strip plays a different level so the sum tells who is audible.
    let levels = [0.1f32, 0.2, 0.4];
    m.set_strip(0, StripParams { solo: true, ..StripParams::default() });
    m.set_strip(2, StripParams { solo_defeat: true, ..StripParams::default() });
    let out = run(&mut m, 8, |s, b| tone(frames, b * frames, levels[s], levels[s]), |_, _| {});
    let p = peak(&channel(&out, 0));
    assert!((p - 0.5).abs() < 2e-3, "soloed t_1 (0.1) plus solo-defeat t_3 (0.4) should peak at 0.5, got {p}");

    m.set_strip(2, StripParams { solo_defeat: true, mute: true, ..StripParams::default() });
    let out = run(&mut m, 8, |s, b| tone(frames, b * frames, levels[s], levels[s]), |_, _| {});
    let tail = &out[out.len() / 2..];
    let p = peak(&channel(tail, 0));
    assert!((p - 0.1).abs() < 2e-3, "muting the solo-defeat strip leaves only the solo, got {p}");
}

#[test]
fn a_gain_change_ramps_without_a_step_and_settles_within_the_ramp() {
    let mut m = mixer(&["t_1"], "");
    let frames = m.block_frames();
    // DC stem: the output is the gain, so the ramp shape is visible directly.
    let out = run(
        &mut m,
        12,
        |_, _| vec![0.5; frames * 2],
        |m, b| {
            if b == 4 {
                m.set_strip(0, StripParams { gain: 0.0, ..StripParams::default() });
            }
        },
    );
    let left = channel(&out, 0);
    let change = 4 * frames;
    assert!((left[change - 1] - 0.5).abs() < 1e-6, "before the change the level is the stem");
    let max_step = left.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0f32, f32::max);
    assert!(max_step <= 0.5 / RAMP_FRAMES as f32 + 1e-6, "the gain must ramp, largest step {max_step}");
    assert_eq!(left[change + RAMP_FRAMES - 1], 0.0, "the ramp must end within {RAMP_FRAMES} frames");
}

#[test]
fn master_gain_and_mute_apply_after_the_mix() {
    let mut m = mixer(&["t_1", "t_2"], "");
    let frames = m.block_frames();
    m.set_master(MasterParams { gain: 0.5, ..MasterParams::default() });
    let out = run(&mut m, 8, |_, b| tone(frames, b * frames, 0.2, 0.2), |_, _| {});
    let p = peak(&out);
    assert!((p - 0.2).abs() < 1e-3, "two 0.2 stems at master 0.5 should peak at 0.2, got {p}");

    m.set_master(MasterParams { mute: true, ..MasterParams::default() });
    let out = run(&mut m, 8, |_, b| tone(frames, b * frames, 0.2, 0.2), |_, _| {});
    assert_eq!(peak(&out[out.len() / 2..]), 0.0, "master mute silences the output");
}

#[test]
fn a_strip_routed_to_a_bus_reaches_the_output_through_the_bus_fx() {
    // The bus low-pass sits far below the 440 Hz tone, so a bus-routed strip
    // is much quieter than a direct one.
    let direct = {
        let mut m = mixer(&["t_1"], "");
        let frames = m.block_frames();
        peak(&run(&mut m, 8, |_, b| tone(frames, b * frames, 0.4, 0.4), |_, _| {}))
    };
    let bussed = {
        let mut m = mixer(&["t_1"], "bus b {\n  inputs: [t_1]\n  -> lpf(60hz, 0.0)\n}\n");
        let frames = m.block_frames();
        peak(&run(&mut m, 8, |_, b| tone(frames, b * frames, 0.4, 0.4), |_, _| {}))
    };
    assert!(direct > 0.39, "direct strip should be heard at its level, got {direct}");
    assert!(bussed < direct * 0.3, "the bus FX must process the strip: direct {direct}, bussed {bussed}");
    assert!(bussed > 1e-3, "the bus output must reach the master, got {bussed}");
}

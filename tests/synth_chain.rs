//! How a synth's chain becomes sound: the `adsr` stage, the stages that run
//! once for all notes, and FM.
//!
//! The rule under test: a synth's chain is per note up to and including its
//! `adsr` stage. Stages after the `adsr` process the sum of the synth's notes
//! once and keep running after the notes end. Without an `adsr` stage, the
//! chain is per note up to the first `reverb` or `delay`.
//!
//! Every test renders audio at 120 BPM, so a `:4` note lasts 0.5 s and a `:1`
//! note lasts 2 s.

mod audio_fft;

use audio_fft::*;

const SAMPLE_RATE: f64 = 44100.0;

/// A program that plays `pattern` on `synth S = <chain>`.
fn song(chain: &str, pattern: &str) -> String {
    format!(
        "synth S = {chain}\n\
         pattern p {{ {pattern} }}\n\
         track t {{ S plays p }}\n\
         section m {{ t }}\n\
         song s {{ section m {{ t }} }}\n\
         play(s)"
    )
}

fn render(chain: &str, pattern: &str, seconds: f64) -> Vec<f32> {
    render_to_samples(&song(chain, pattern), seconds)
}

/// The error message a program fails with.
fn render_error(source: &str) -> String {
    match lovelace::debug::render_to_samples(source, 1.0) {
        Ok(_) => panic!("the program must fail to render:\n{source}"),
        Err(error) => error.to_string(),
    }
}

/// RMS of the samples between `start` and `end` seconds.
fn rms_between(samples: &[f32], start: f64, end: f64) -> f64 {
    compute_rms(&extract_time_range(samples, SAMPLE_RATE, start, end))
}

/// RMS levels of consecutive 20 ms windows from `start` to `end` seconds.
fn level_curve(samples: &[f32], start: f64, end: f64) -> Vec<f64> {
    let step = 0.02;
    let mut levels = Vec::new();
    let mut t = start;
    while t + step <= end + 1e-9 {
        levels.push(rms_between(samples, t, t + step));
        t += step;
    }
    levels
}

// ── The adsr stage is the synth's amplitude envelope ────────────────────────

#[test]
fn a_one_second_attack_is_below_half_level_at_0_3_s() {
    let samples = render("sine(@pitch) -> adsr(1.0, 0.1, 1.0, 0.1)", "C4:1", 3.0);
    let at_0_3 = rms_between(&samples, 0.28, 0.32);
    let held = rms_between(&samples, 1.5, 1.9);
    assert!(held > 0.01, "the held note must sound, rms={held:.4}");
    assert!(
        at_0_3 < 0.5 * held,
        "a 1 s attack must still be below half level at 0.3 s: at_0_3={at_0_3:.4}, held={held:.4}"
    );
}

#[test]
fn an_adsr_stage_sounds_like_the_same_amp_env_binding() {
    let envelope = "adsr(0.3, 0.2, 0.5, 0.4)";
    let stage = render(&format!("saw(@pitch) -> lpf(1200, 0.4) -> {envelope}"), "C4:4", 1.5);
    let binding = render(
        &format!("saw(@pitch) -> lpf(1200, 0.4) {{\n amp_env = {envelope}\n }}"),
        "C4:4",
        1.5,
    );
    let stage_curve = level_curve(&stage, 0.0, 1.2);
    let binding_curve = level_curve(&binding, 0.0, 1.2);
    let loudest = binding_curve.iter().cloned().fold(0.0, f64::max);
    assert!(loudest > 0.01, "the note must sound, loudest={loudest:.4}");
    for (i, (a, b)) in stage_curve.iter().zip(&binding_curve).enumerate() {
        assert!(
            (a - b).abs() < 0.05 * loudest,
            "window {i} ({:.2} s): stage level {a:.4} differs from binding level {b:.4}",
            i as f64 * 0.02
        );
    }
}

#[test]
fn adsr_before_or_after_a_filter_gives_the_same_envelope() {
    let after = render("saw(@pitch) -> lpf(1500, 0.3) -> adsr(0.4, 0.1, 1.0, 0.2)", "C4:2", 1.5);
    let before = render("saw(@pitch) -> adsr(0.4, 0.1, 1.0, 0.2) -> lpf(1500, 0.3)", "C4:2", 1.5);

    for samples in [&after, &before] {
        let early = rms_between(samples, 0.08, 0.12);
        let held = rms_between(samples, 0.6, 0.9);
        assert!(
            early < 0.4 * held,
            "a 0.4 s attack must be quiet at 0.1 s: early={early:.4}, held={held:.4}"
        );
    }

    let after_curve = level_curve(&after, 0.0, 1.3);
    let before_curve = level_curve(&before, 0.0, 1.3);
    let loudest = after_curve.iter().cloned().fold(0.0, f64::max);
    for (i, (a, b)) in after_curve.iter().zip(&before_curve).enumerate() {
        assert!(
            (a - b).abs() < 0.05 * loudest,
            "window {i}: adsr after lpf gives {a:.4}, adsr before lpf gives {b:.4}"
        );
    }
}

#[test]
fn an_ar_stage_shapes_attack_and_release() {
    let samples = render("sine(@pitch) -> ar(0.5, 0.3)", "C4:1", 3.0);
    let early = rms_between(&samples, 0.08, 0.12);
    let held = rms_between(&samples, 1.0, 1.5);
    assert!(early < 0.4 * held, "a 0.5 s attack must be quiet at 0.1 s: early={early:.4}, held={held:.4}");
    assert!(held > 0.01, "the held note must sound at full level, held={held:.4}");
}

#[test]
fn a_synth_with_two_adsr_stages_is_an_error() {
    let message = render_error(&song(
        "saw(@pitch) -> adsr(0.1, 0.1, 0.5, 0.1) -> lpf(800) -> adsr(0.2, 0.1, 0.5, 0.1)",
        "C4:4",
    ));
    assert!(message.contains("adsr"), "the error must mention adsr: {message}");
}

#[test]
fn a_synth_with_an_adsr_stage_and_an_amp_env_binding_is_an_error() {
    let message = render_error(&song(
        "saw(@pitch) -> adsr(0.1, 0.1, 0.5, 0.1) {\n amp_env = adsr(0.2, 0.1, 0.5, 0.1)\n }",
        "C4:4",
    ));
    assert!(message.contains("amp_env"), "the error must mention amp_env: {message}");
}

// ── Decay and release are exponential, attack is linear ─────────────────────

#[test]
fn the_attack_rises_in_a_straight_line() {
    let samples = render("sine(@pitch) -> adsr(1.0, 0.01, 1.0, 0.1)", "C4:1", 3.0);
    let held = rms_between(&samples, 1.3, 1.7);
    let quarter = rms_between(&samples, 0.24, 0.26) / held;
    let half = rms_between(&samples, 0.49, 0.51) / held;
    assert!((quarter - 0.25).abs() < 0.07, "level at 0.25 s of a 1 s attack is {quarter:.3}, expected about 0.25");
    assert!((half - 0.5).abs() < 0.07, "level at 0.5 s of a 1 s attack is {half:.3}, expected about 0.5");
}

#[test]
fn the_decay_falls_exponentially_and_reaches_sustain_on_time() {
    // Attack 1 ms, decay 1 s to a sustain of 0.2.
    let samples = render("sine(@pitch) -> adsr(0.001, 1.0, 0.2, 0.1)", "C4:1", 3.0);
    let peak = rms_between(&samples, 0.002, 0.012);
    let half_way = rms_between(&samples, 0.49, 0.51) / peak;
    let sustain = rms_between(&samples, 1.2, 1.6) / peak;
    // A straight line is at 0.6 half way. An exponential curve is much closer
    // to the sustain level by then.
    assert!(half_way < 0.35, "half way through the decay the level is {half_way:.3}, expected near the sustain of 0.2");
    assert!(half_way > 0.19, "the decay must not undershoot the sustain level: {half_way:.3}");
    assert!((sustain - 0.2).abs() < 0.03, "the sustain level is {sustain:.3}, expected 0.2");
}

#[test]
fn the_release_falls_exponentially_reaches_silence_on_time_and_does_not_click() {
    // A 0.5 s note, then a 0.5 s release.
    let samples = render("sine(@pitch) -> adsr(0.005, 0.01, 1.0, 0.5)", "C4:4", 2.0);
    let held = rms_between(&samples, 0.3, 0.48);
    let early = rms_between(&samples, 0.59, 0.61) / held;
    assert!(early > 0.1, "a 0.5 s release must still sound 0.1 s after the note, level {early:.3}");
    let half_way = rms_between(&samples, 0.74, 0.76) / held;
    assert!(half_way < 0.25, "half way through the release the level is {half_way:.3}, a straight line gives 0.5");

    let after = rms_between(&samples, 1.02, 1.3);
    assert!(after < 1e-4, "the release must be silent shortly after 0.5 s, rms={after:.6}");

    // A sine at C4 moves at most about 0.04 of its amplitude per sample. A
    // click is a larger jump.
    let peak = compute_peak(&extract_time_range(&samples, SAMPLE_RATE, 0.3, 0.48));
    let release = extract_time_range(&samples, SAMPLE_RATE, 0.45, 1.3);
    let largest_step = release.windows(2).map(|w| (w[1] - w[0]).abs() as f64).fold(0.0, f64::max);
    assert!(
        largest_step < 0.06 * peak,
        "the release must not click: largest step {largest_step:.5}, peak {peak:.5}"
    );
}

// ── Stages after the adsr run once for all notes and ring out ───────────────

#[test]
fn a_reverb_after_the_adsr_rings_out_after_the_note() {
    let samples = render(
        "sine(@pitch) -> adsr(0.005, 0.05, 0.8, 0.05) -> reverb(0.8, 0.3, 0.5)",
        "C4:4",
        2.0,
    );
    let note = rms_between(&samples, 0.1, 0.45);
    let tail = rms_between(&samples, 0.8, 1.2);
    assert!(note > 0.01, "the note must sound, rms={note:.4}");
    assert!(
        tail > 0.01 * note,
        "the reverb tail must still sound between 0.8 and 1.2 s: tail={tail:.6}, note={note:.4}"
    );
}

#[test]
fn a_delay_after_the_adsr_repeats_after_the_note() {
    // A 0.05 s note and a 0.4 s delay: the first repeat starts at 0.4 s.
    let samples = render(
        "sine(@pitch) -> adsr(0.001, 0.01, 1.0, 0.01) -> delay(0.4, 0.3, 0.5)",
        "C4:1/40",
        2.0,
    );
    let silence = rms_between(&samples, 0.2, 0.35);
    let repeat = rms_between(&samples, 0.4, 0.46);
    assert!(
        repeat > 0.005 && repeat > 10.0 * silence,
        "the delay must repeat the note at 0.4 s: repeat={repeat:.5}, before it={silence:.6}"
    );
}

#[test]
fn without_an_adsr_stage_a_reverb_still_rings_out() {
    let samples = render(
        "sine(@pitch) -> lpf(2000) -> reverb(0.8, 0.3, 0.5) {\n amp_env = adsr(0.005, 0.05, 0.8, 0.05)\n }",
        "C4:4",
        2.0,
    );
    let note = rms_between(&samples, 0.1, 0.45);
    let tail = rms_between(&samples, 0.8, 1.2);
    assert!(
        tail > 0.01 * note,
        "the reverb tail must still sound between 0.8 and 1.2 s: tail={tail:.6}, note={note:.4}"
    );
}

#[test]
fn the_stages_after_the_adsr_are_one_track_effect_and_not_part_of_each_note() {
    let source = song(
        "saw(@pitch) -> lpf(1200, 0.4) -> adsr(0.01, 0.2, 0.6, 0.3) -> reverb(0.5, 0.3, 0.2)",
        "C4:4 >> E4:4",
    );
    let config = lovelace::RenderConfig {
        sample_rate: SAMPLE_RATE,
        duration_seconds: 1.0,
        channels: 2,
        rng_seed: None,
    };
    let engine = lovelace::prepare_audio_engine(&source, &config).expect("prepare engine");
    let synth_tracks: Vec<_> = engine.tracks.iter().filter(|t| t.voice_node.is_some()).collect();
    assert_eq!(synth_tracks.len(), 1, "one track plays the synth");
    // The track's effects run as one stereo chain node after the voice pool.
    let effect_names: Vec<&str> = synth_tracks[0]
        .effect_nodes
        .iter()
        .flat_map(|id| {
            let node = engine.graph.get_node(*id).expect("effect node");
            let chain = node
                .processor
                .as_any()
                .and_then(|any| any.downcast_ref::<lovelace::audio::stereo::StereoFxNode>())
                .expect("track effects run in a stereo chain node");
            chain.chain().processors().iter().map(|p| p.debug_name()).collect::<Vec<_>>()
        })
        .collect();
    assert_eq!(effect_names, vec!["Reverb"], "the reverb must run once, after the voices");
}

#[test]
fn two_tracks_playing_one_synth_each_get_their_own_reverb() {
    let source = "synth S = sine(@pitch) -> adsr(0.01, 0.1, 0.8, 0.1) -> reverb(0.6, 0.3, 0.4)\n\
                  pattern p { C4:4 }\n\
                  pattern q { E4:4 }\n\
                  track a { S plays p }\n\
                  track b { S plays q }\n\
                  section m { a b }\n\
                  song s { section m { a b } }\n\
                  play(s)";
    let config = lovelace::RenderConfig {
        sample_rate: SAMPLE_RATE,
        duration_seconds: 1.0,
        channels: 2,
        rng_seed: None,
    };
    let engine = lovelace::prepare_audio_engine(source, &config).expect("prepare engine");
    let reverbs: Vec<_> = engine
        .tracks
        .iter()
        .filter(|t| t.voice_node.is_some())
        .flat_map(|t| t.effect_nodes.iter().copied())
        .collect();
    assert_eq!(reverbs.len(), 2, "each track must have its own reverb, found {reverbs:?}");
    assert_ne!(reverbs[0], reverbs[1]);
}

#[test]
fn velocity_after_the_adsr_is_a_compile_error() {
    let message = render_error(&song(
        "saw(@pitch) -> adsr(0.01, 0.1, 0.7, 0.2) -> lpf(500 + @velocity * 4000)",
        "C4:4",
    ));
    assert!(message.contains("@velocity"), "the error must mention @velocity: {message}");
    assert!(message.contains("lpf"), "the error must mention the stage: {message}");
}

#[test]
fn pitch_after_the_first_reverb_is_a_compile_error_when_there_is_no_adsr() {
    let message = render_error(&song("saw(@pitch) -> reverb(0.5, 0.3, 0.3) -> lpf(@pitch * 4)", "C4:4"));
    assert!(message.contains("@pitch"), "the error must mention @pitch: {message}");
}

#[test]
fn velocity_before_the_adsr_is_allowed() {
    let samples = render(
        "saw(@pitch) -> lpf(500 + @velocity * 4000) -> adsr(0.01, 0.1, 0.7, 0.2) -> reverb(0.4, 0.3, 0.2)",
        "C4:4",
        1.0,
    );
    assert!(compute_rms(&samples) > 0.005, "the synth must sound");
}

// ── FM follows the played note ──────────────────────────────────────────────

/// Frequencies of the strongest spectral peaks of the held part of a note,
/// loudest first, as multiples of `carrier_hz`.
fn peak_ratios(samples: &[f32], carrier_hz: f64, count: usize) -> Vec<f64> {
    let window = extract_time_range(samples, SAMPLE_RATE, 0.2, 0.2 + 32768.0 / SAMPLE_RATE);
    let spectrum = compute_spectrum(&hanning_window(&window), SAMPLE_RATE);
    let mut peaks: Vec<(f64, f64)> = (1..spectrum.len() - 1)
        .filter(|&i| spectrum[i].0 > 20.0)
        .filter(|&i| spectrum[i].1 > spectrum[i - 1].1 && spectrum[i].1 >= spectrum[i + 1].1)
        .map(|i| spectrum[i])
        .collect();
    peaks.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap());
    peaks.iter().take(count).map(|(hz, _)| hz / carrier_hz).collect()
}

fn is_multiple(ratio: f64) -> bool {
    (ratio - ratio.round()).abs() < 0.03 && ratio.round() >= 1.0
}

#[test]
fn fm_with_a_one_to_two_ratio_keeps_its_sidebands_on_every_key() {
    for (note, hz) in [("C2", 65.406), ("C4", 261.626)] {
        let samples = render("fm(sine(@pitch), sine(@pitch * 2), 300)", &format!("{note}:1"), 2.0);
        // With the modulator at twice the carrier, every sideband sits at an
        // odd multiple of the carrier: fc, 3fc, 5fc and so on.
        let ratios = peak_ratios(&samples, hz, 3);
        for r in &ratios {
            assert!(
                is_multiple(*r) && (r.round() as i64) % 2 == 1,
                "1:2 FM at {note}: a strong peak at {r:.3}x the carrier is not an odd multiple, peaks {ratios:.3?}"
            );
        }
    }
}

#[test]
fn fm_with_a_one_to_one_ratio_keeps_its_sidebands_on_every_key() {
    for (note, hz) in [("C2", 65.406), ("C4", 261.626)] {
        let samples = render("fm(sine(@pitch), sine(@pitch), 300)", &format!("{note}:1"), 2.0);
        // With the modulator at the carrier, every sideband is a harmonic.
        let ratios = peak_ratios(&samples, hz, 3);
        for r in &ratios {
            assert!(
                is_multiple(*r),
                "1:1 FM at {note}: a strong peak at {r:.3}x the carrier is not a harmonic, peaks {ratios:.3?}"
            );
        }
    }
}

#[test]
fn fm_with_a_fixed_modulator_keeps_the_modulator_fixed() {
    let carrier = 261.626;
    let samples = render("fm(sine(@pitch), sine(880hz), 300)", "C4:1", 2.0);
    let ratios = peak_ratios(&samples, carrier, 3);
    // The sidebands of a fixed 880 Hz modulator sit at 880 - fc and 880 + fc.
    for want in [1.0, (880.0 - carrier) / carrier, (880.0 + carrier) / carrier] {
        assert!(
            ratios.iter().any(|r| (r - want).abs() < 0.03 * want),
            "fixed modulator: expected a strong peak at {want:.3}x the carrier, peaks {ratios:.3?}"
        );
    }
}

#[test]
fn an_oscillator_at_twice_the_pitch_plays_an_octave_up() {
    let samples = render("sine(@pitch * 2)", "C4:1", 2.0);
    let ratios = peak_ratios(&samples, 261.626, 1);
    assert!(
        (ratios[0] - 2.0).abs() < 0.03,
        "sine(@pitch * 2) at C4 must sound at 523 Hz, the loudest peak is at {:.3}x",
        ratios[0]
    );
}

#[test]
fn fm_with_a_carrier_that_is_not_an_oscillator_is_an_error() {
    let message = render_error(&song("fm(noise(), sine(@pitch), 300)", "C4:4"));
    assert!(message.contains("fm()"), "the error must mention fm(): {message}");
}

#[test]
fn fm_hears_every_stage_of_a_modulator_chain() {
    let fm = |modulator: &str| render(&format!("fm(sine(@pitch), {modulator}, 300) -> adsr(0.01, 0.1, 0.7, 0.1)"), "C4:4", 1.0);
    let silenced = fm("sine(@pitch * 2) -> amp(0)");
    let plain = render("sine(@pitch) -> adsr(0.01, 0.1, 0.7, 0.1)", "C4:4", 1.0);
    let difference = silenced.iter().zip(&plain).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
    assert!(difference < 1e-4, "a modulator turned down to 0 must leave the carrier alone, difference {difference}");
    let modulated = fm("sine(@pitch * 2)");
    let difference = modulated.iter().zip(&plain).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
    assert!(difference > 0.1, "the modulator must change the carrier, difference {difference}");
}

#[test]
fn a_synth_that_fails_to_build_is_an_error_and_not_a_default_saw() {
    let message = render_error(&song("sine(@pitch * @pitch)", "C4:4"));
    assert!(message.contains("S"), "the error must mention the synth: {message}");
}

#[test]
fn effects_and_oscillators_build_with_their_optional_arguments_left_out() {
    // Each short call must sound the same as the call with its defaults
    // written out.
    for (short, full) in [
        ("chorus(0.4)", "chorus(0.4, 5.0, 0.5)"),
        ("phaser(0.4, 0.7)", "phaser(0.4, 0.7, 4)"),
        ("flanger(0.15)", "flanger(0.15, 0.7, 0.5)"),
    ] {
        let chain = |effect: &str| format!("saw(@pitch) -> lpf(2000, 0.4) -> {effect} -> adsr(0.01, 0.2, 0.7, 0.2)");
        let a = render(&chain(short), "C4:4", 1.0);
        let b = render(&chain(full), "C4:4", 1.0);
        assert!(compute_rms(&a) > 0.005, "`{short}` must sound");
        let largest_difference = a.iter().zip(&b).map(|(x, y)| (x - y).abs()).fold(0.0, f32::max);
        assert!(largest_difference < 1e-4, "`{short}` must sound like `{full}`, difference {largest_difference}");
    }
    for (short, full) in [
        ("supersaw(@pitch, 5, 12)", "supersaw(@pitch, 5, 12, 0.7)"),
        ("supersaw(@pitch)", "supersaw(@pitch, 7, 25, 0.7)"),
    ] {
        let a = render(&format!("{short} -> adsr(0.01, 0.2, 0.7, 0.2)"), "C4:4", 1.0);
        let b = render(&format!("{full} -> adsr(0.01, 0.2, 0.7, 0.2)"), "C4:4", 1.0);
        assert!(compute_rms(&a) > 0.005, "`{short}` must sound");
        let largest_difference = a.iter().zip(&b).map(|(x, y)| (x - y).abs()).fold(0.0, f32::max);
        assert!(largest_difference < 1e-4, "`{short}` must sound like `{full}`, difference {largest_difference}");
    }
}

// ── A synth built from an instrument template ───────────────────────────────

/// A program where `synth S = round(<arguments>)` plays one held C3.
fn instrument_song(arguments: &str) -> String {
    format!(
        "instrument round(cutoff: 200hz..6000hz = 1200hz, punch: 0.02..0.6 = 0.18) {{\n\
           node osc = saw(freq: @pitch)\n\
           out = osc -> lpf(freq: cutoff, res: 0.4) -> adsr(a: 0.005, d: punch, s: 0.6, r: 0.15)\n\
         }}\n\
         synth S = round({arguments})\n\
         pattern p {{ C3:1 }}\n\
         track t {{ S plays p }}\n\
         section m {{ t }}\n\
         song s {{ section m {{ t }} }}\n\
         play(s)"
    )
}

#[test]
fn a_synth_made_from_an_instrument_plays_the_note_with_its_parameters() {
    let dark = render_to_samples(&instrument_song("cutoff: 300"), 2.5);
    let bright = render_to_samples(&instrument_song("cutoff: 4000"), 2.5);
    let c3 = 130.813;

    let ratios = peak_ratios(&dark, c3, 1);
    assert!((ratios[0] - 1.0).abs() < 0.03, "the instrument must play C3, loudest peak at {:.3}x", ratios[0]);

    let centroid = |samples: &[f32]| {
        let held = extract_time_range(samples, SAMPLE_RATE, 0.3, 1.5);
        spectral_centroid(&compute_spectrum(&held, SAMPLE_RATE))
    };
    let (dark_centroid, bright_centroid) = (centroid(&dark), centroid(&bright));
    assert!(
        bright_centroid > 2.0 * dark_centroid,
        "the cutoff parameter must reach the filter: centroid at 300 Hz is {dark_centroid:.0}, at 4000 Hz {bright_centroid:.0}"
    );
}

#[test]
fn a_synth_made_from_an_instrument_uses_its_defaults_and_rejects_unknown_parameters() {
    let samples = render_to_samples(&instrument_song(""), 2.5);
    assert!(compute_rms(&samples) > 0.005, "the instrument with default parameters must sound");
    let message = render_error(&instrument_song("brightness: 2"));
    assert!(message.contains("brightness"), "the error must mention the parameter: {message}");
}

#[test]
fn a_section_named_like_an_effect_does_not_hide_the_effect() {
    let program = |section: &str| {
        format!(
            "synth S = saw(@pitch) -> chorus(0.4, 5.0, 0.5) -> adsr(0.01, 0.2, 0.7, 0.2)\n\
             pattern p {{ C4:4 }}\n\
             track t {{ S plays p }}\n\
             section {section} {{ t }}\n\
             song s {{ {section} }}\n\
             play(s)"
        )
    };
    let named_chorus = render_to_samples(&program("chorus"), 1.0);
    let named_verse = render_to_samples(&program("verse"), 1.0);
    let largest_difference = named_chorus
        .iter()
        .zip(&named_verse)
        .map(|(a, b)| (a - b).abs())
        .fold(0.0, f32::max);
    assert!(compute_rms(&named_chorus) > 0.005, "the synth must sound");
    assert!(
        largest_difference < 1e-4,
        "a section named `chorus` must not change the synth's chorus effect, difference {largest_difference}"
    );
}

// ── A parenthesised chain is the same chain ─────────────────────────────────

fn largest_difference(a: &[f32], b: &[f32]) -> f32 {
    assert_eq!(a.len(), b.len(), "the two renders must have the same length");
    a.iter().zip(b).map(|(x, y)| (x - y).abs()).fold(0.0, f32::max)
}

#[test]
fn a_parenthesised_chain_sounds_like_the_same_chain_without_parentheses() {
    for (grouped, flat) in [
        (
            "saw(@pitch) -> (lpf(80) -> adsr(0.01, 0.1, 1, 0.1))",
            "saw(@pitch) -> lpf(80) -> adsr(0.01, 0.1, 1, 0.1)",
        ),
        (
            "sine(@pitch) -> (adsr(0.01, 0.1, 1, 0.1) -> reverb(0.5))",
            "sine(@pitch) -> adsr(0.01, 0.1, 1, 0.1) -> reverb(0.5)",
        ),
        (
            "saw(@pitch) -> (lpf(800) -> (hpf(200) -> adsr(0.01, 0.1, 1, 0.1)))",
            "saw(@pitch) -> lpf(800) -> hpf(200) -> adsr(0.01, 0.1, 1, 0.1)",
        ),
    ] {
        let a = render(grouped, "C4:4", 1.0);
        let b = render(flat, "C4:4", 1.0);
        assert!(compute_rms(&b) > 0.001, "`{flat}` must sound");
        let difference = largest_difference(&a, &b);
        assert!(difference < 1e-6, "`{grouped}` must sound like `{flat}`, difference {difference}");
    }
}

// ── The per-note rule holds for every way of writing a chain ────────────────

#[test]
fn velocity_after_a_multiplied_envelope_is_a_compile_error() {
    let message = render_error(&song(
        "(saw(@pitch) * adsr(0.01, 0.1, 1, 0.1)) -> lpf(500 + @velocity * 4000)",
        "C4:4",
    ));
    assert!(message.contains("@velocity"), "the error must mention @velocity: {message}");
}

#[test]
fn a_multiplied_envelope_and_an_amp_env_binding_is_an_error() {
    let message = render_error(&song(
        "saw(@pitch) * adsr(0.01, 0.1, 1, 0.1) {\n amp_env = adsr(0.8, 0.1, 1, 0.1)\n }",
        "C4:4",
    ));
    assert!(message.contains("amp_env"), "the error must mention amp_env: {message}");
}

#[test]
fn a_per_note_input_after_the_adsr_of_an_instrument_is_a_compile_error() {
    for (input, name) in [("@pitch * 4", "@pitch"), ("500 + @velocity * 4000", "@velocity")] {
        let source = format!(
            "instrument I() {{\n\
               node o = saw(@pitch)\n\
               out = o -> adsr(0.01, 0.1, 1, 0.1) -> lpf({input})\n\
             }}\n\
             synth S = I()\n\
             pattern p {{ C4:4 }}\n\
             track t {{ S plays p }}\n\
             section m {{ t }}\n\
             song s {{ section m {{ t }} }}\n\
             play(s)"
        );
        let message = render_error(&source);
        assert!(message.contains(name), "the error must mention {name}: {message}");
    }
}

// ── A sample synth runs its stages ──────────────────────────────────────────

/// Write a one-second mono WAV of a bright 220 Hz saw and return its path.
fn saw_wav(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("lovelace-synth-chain-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    let samples: Vec<f32> = (0..SAMPLE_RATE as usize)
        .map(|i| (0.5 * (2.0 * (i as f64 * 220.0 / SAMPLE_RATE).fract() - 1.0)) as f32)
        .collect();
    lovelace::write_wav(&path, &samples, SAMPLE_RATE as u32, 1).unwrap();
    path
}

#[test]
fn a_delay_after_the_adsr_of_a_sample_synth_repeats_the_note() {
    let file = saw_wav("delayed.wav");
    let chain = format!("file(\"{}\") -> adsr(0.001, 0.05, 1, 0.05) -> delay(0.5, 0.5, 1)", file.display());
    let samples = render(&chain, "C4:8", 1.5);
    let before = rms_between(&samples, 0.0, 0.4);
    let repeat = rms_between(&samples, 0.55, 0.7);
    assert!(
        repeat > 0.01 && before < 0.05 * repeat,
        "a fully wet 0.5 s delay must hold the note until 0.5 s: before={before:.5}, repeat={repeat:.5}"
    );
}

#[test]
fn a_filter_before_the_adsr_of_a_sample_synth_shapes_each_note() {
    let file = saw_wav("filtered.wav");
    let bright = render(&format!("file(\"{}\") -> adsr(0.01, 0.1, 1, 0.1)", file.display()), "C4:4", 1.0);
    let dark = render(&format!("file(\"{}\") -> lpf(300) -> adsr(0.01, 0.1, 1, 0.1)", file.display()), "C4:4", 1.0);
    let centroid = |samples: &[f32]| {
        spectral_centroid(&compute_spectrum(&extract_time_range(samples, SAMPLE_RATE, 0.1, 0.4), SAMPLE_RATE))
    };
    let (bright_centroid, dark_centroid) = (centroid(&bright), centroid(&dark));
    assert!(
        dark_centroid < 0.5 * bright_centroid,
        "lpf(300) must darken the sample: centroid {dark_centroid:.0} Hz, unfiltered {bright_centroid:.0} Hz"
    );
}

#[test]
fn a_sample_synth_plays_every_stage_of_a_chain_however_it_was_made() {
    let file = saw_wav("returned.wav");
    let sample = format!("file(\"{}\")", file.display());
    let envelope = "adsr(0.001, 0.01, 1, 0.01)";
    for (definitions, made, inline) in [
        (
            format!("fn fx() {{ lpf(80) -> {envelope} }}"),
            format!("{sample} -> fx()"),
            format!("{sample} -> lpf(80) -> {envelope}"),
        ),
        (
            format!("fn fx() {{ lpf(80) -> {envelope} -> amp(0.5) }}"),
            format!("{sample} -> fx()"),
            format!("{sample} -> lpf(80) -> {envelope} -> amp(0.5)"),
        ),
        (
            format!("fn fx() {{ {envelope} -> delay(0.1, 0.4, 0.5) }}"),
            format!("{sample} -> lpf(80) -> fx()"),
            format!("{sample} -> lpf(80) -> {envelope} -> delay(0.1, 0.4, 0.5)"),
        ),
        (
            String::new(),
            format!("{sample} -> {{ let c = 80\n lpf(c) -> {envelope} }}"),
            format!("{sample} -> lpf(80) -> {envelope}"),
        ),
    ] {
        let program = |chain: &str| {
            format!(
                "{definitions}\nsynth S = {chain}\npattern p {{ A4:4 >> A4:4 }}\ntrack t {{ S plays p }}\nsection m {{ t }}\nsong s {{ section m {{ t }} }}\nplay(s)"
            )
        };
        let got = render_to_samples(&program(&made), 1.5);
        let expected = render_to_samples(&program(&inline), 1.5);
        assert!(expected.iter().any(|s| s.abs() > 0.005), "`{inline}` must sound");
        let difference = got.iter().zip(&expected).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
        assert!(difference < 1e-6, "`{made}` with `{definitions}` must sound like `{inline}`, difference {difference}");
    }
}

#[test]
fn an_adsr_inside_a_chain_after_a_drum_is_an_error() {
    let message = render_error(&format!(
        "fn fx() {{ lpf(800) -> adsr(0.001, 0.01, 1, 0.01) -> amp(0.5) }}\n{}",
        song("kick() -> fx()", "C2:4")
    ));
    assert!(message.contains("adsr"), "the error must mention the adsr stage: {message}");
}

// ── A drum with effects ─────────────────────────────────────────────────────

#[test]
fn a_reverb_after_a_drum_rings_out_after_the_hit() {
    let dry = render("kick()", "C2:4", 1.5);
    let wet = render("kick() -> reverb(0.9, 0.3, 0.5)", "C2:4", 1.5);
    let hit = rms_between(&wet, 0.0, 0.1);
    let dry_tail = rms_between(&dry, 0.8, 1.2);
    let wet_tail = rms_between(&wet, 0.8, 1.2);
    assert!(hit > 0.01, "the kick must sound, rms={hit:.4}");
    assert!(
        wet_tail > 0.002 && wet_tail > 10.0 * dry_tail,
        "the reverb tail must ring after the kick: tail {wet_tail:.5}, dry tail {dry_tail:.6}"
    );
}

#[test]
fn a_delay_after_a_drum_repeats_the_hit() {
    let samples = render("snare() -> delay(0.4, 0.3, 0.5)", "C2:1/40", 1.5);
    let gap = rms_between(&samples, 0.3, 0.38);
    let repeat = rms_between(&samples, 0.4, 0.5);
    assert!(
        repeat > 0.005 && repeat > 5.0 * gap,
        "the delay must repeat the snare at 0.4 s: repeat={repeat:.5}, before it={gap:.6}"
    );
}

#[test]
fn an_adsr_stage_after_a_drum_is_an_error() {
    let message = render_error(&song("kick() -> adsr(1, 0.1, 0, 0.1)", "C2:4"));
    assert!(message.contains("kick"), "the error must mention the drum: {message}");
    assert!(message.contains("adsr"), "the error must mention the adsr stage: {message}");
}

// ── A synth must make a sound ───────────────────────────────────────────────

#[test]
fn a_synth_whose_body_is_a_number_is_an_error() {
    let message = render_error(&song("42", "C4:4"));
    assert!(message.contains("`S`"), "the error must mention the synth: {message}");
}

// ── A chain held in a node binding is the same chain written inline ────────

/// A program that plays `pattern` on a synth in graph form with `body`.
fn graph_song(body: &str, pattern: &str) -> String {
    format!(
        "synth S {{\n{body}\n}}\n\
         pattern p {{ {pattern} }}\n\
         track t {{ S plays p }}\n\
         section m {{ t }}\n\
         song s {{ section m {{ t }} }}\n\
         play(s)"
    )
}

#[test]
fn a_chain_in_a_node_binding_sounds_like_the_same_chain_inline() {
    for (body, inline) in [
        (
            "node fx = lpf(80) -> adsr(0.01, 0.1, 1, 0.1)\nout = saw(@pitch) -> fx",
            "saw(@pitch) -> lpf(80) -> adsr(0.01, 0.1, 1, 0.1)",
        ),
        (
            "node tone = lpf(800) -> hpf(300)\nout = saw(@pitch) -> tone -> tone -> adsr(0.01, 0.1, 1, 0.1)",
            "saw(@pitch) -> lpf(800) -> hpf(300) -> lpf(800) -> hpf(300) -> adsr(0.01, 0.1, 1, 0.1)",
        ),
        (
            "node tail = adsr(0.01, 0.1, 1, 0.1) -> reverb(0.5)\nout = sine(@pitch) -> lpf(2000) -> tail",
            "sine(@pitch) -> lpf(2000) -> adsr(0.01, 0.1, 1, 0.1) -> reverb(0.5)",
        ),
    ] {
        let named = render_to_samples(&graph_song(body, "C4:4"), 1.0);
        let flat = render(inline, "C4:4", 1.0);
        assert!(compute_rms(&flat) > 0.001, "`{inline}` must sound");
        let difference = largest_difference(&named, &flat);
        assert!(difference < 1e-6, "`{body}` must sound like `{inline}`, difference {difference}");
    }
}

#[test]
fn chains_built_from_named_chains_keep_every_stage() {
    let envelope = "adsr(0.001, 0.01, 1, 0.01)";
    for (body, inline) in [
        (
            format!("node fx = lpf(80) -> amp(0.5)\nout = saw(@pitch) -> fx -> fx -> {envelope}"),
            format!("saw(@pitch) -> lpf(80) -> amp(0.5) -> lpf(80) -> amp(0.5) -> {envelope}"),
        ),
        (
            format!("node fx = lpf(80)\nout = saw(@pitch) -> fx -> {envelope}"),
            format!("saw(@pitch) -> lpf(80) -> {envelope}"),
        ),
        (
            format!("node fx = lpf(80)\nout = saw(@pitch) -> fx -> fx -> {envelope}"),
            format!("saw(@pitch) -> lpf(80) -> lpf(80) -> {envelope}"),
        ),
        (
            format!("node fx = saw(@pitch) -> lpf(80)\nout = fx -> {envelope}"),
            format!("saw(@pitch) -> lpf(80) -> {envelope}"),
        ),
        (
            format!("node low = lpf(80) -> amp(0.5)\nnode fx = low -> amp(0.5)\nout = saw(@pitch) -> fx -> {envelope}"),
            format!("saw(@pitch) -> lpf(80) -> amp(0.5) -> amp(0.5) -> {envelope}"),
        ),
        (
            format!("node low = lpf(80)\nnode fx = amp(0.5) -> low -> hpf(40)\nout = saw(@pitch) -> (fx -> low) -> {envelope}"),
            format!("saw(@pitch) -> amp(0.5) -> lpf(80) -> hpf(40) -> lpf(80) -> {envelope}"),
        ),
    ] {
        let named = render_to_samples(&graph_song(&body, "C4:4"), 1.0);
        let flat = render(&inline, "C4:4", 1.0);
        assert!(compute_rms(&flat) > 0.0005, "`{inline}` must sound");
        let difference = largest_difference(&named, &flat);
        assert!(difference < 1e-6, "`{body}` must sound like `{inline}`, difference {difference}");
    }
}

#[test]
fn named_chains_inside_arithmetic_and_call_arguments_keep_every_stage() {
    let envelope = "adsr(0.001, 0.01, 1, 0.01)";
    for (body, inline) in [
        (
            format!("node fx = lpf(80) -> amp(0.5)\nout = (saw(@pitch) -> fx) * {envelope}"),
            format!("saw(@pitch) -> lpf(80) -> amp(0.5) -> {envelope}"),
        ),
        (
            format!("node fx = lpf(80)\nout = (saw(@pitch) -> fx -> fx) * {envelope}"),
            format!("saw(@pitch) -> lpf(80) -> lpf(80) -> {envelope}"),
        ),
        (
            format!("node fx = lpf(80) -> amp(0.5)\nout = ((saw(@pitch) -> fx) * {envelope}) -> reverb(0.5)"),
            format!("saw(@pitch) -> lpf(80) -> amp(0.5) -> {envelope} -> reverb(0.5)"),
        ),
        (
            format!("node wobble = amp(0.5) -> amp(2)\nout = saw(@pitch) -> lpf_mod(600, sine(3hz) -> wobble, 400, 0.3) -> {envelope}"),
            format!("saw(@pitch) -> lpf_mod(600, sine(3hz) -> amp(0.5) -> amp(2), 400, 0.3) -> {envelope}"),
        ),
    ] {
        let named = render_to_samples(&graph_song(&body, "C4:4"), 1.0);
        let flat = render(&inline, "C4:4", 1.0);
        assert!(compute_rms(&flat) > 0.0005, "`{inline}` must sound");
        let difference = largest_difference(&named, &flat);
        assert!(difference < 1e-6, "`{body}` must sound like `{inline}`, difference {difference}");
    }
}

#[test]
fn velocity_after_the_adsr_inside_a_block_or_a_conditional_is_a_compile_error() {
    for body in [
        "out = { saw(@pitch) -> adsr(0.001, 0.01, 1, 0.01) -> lpf(500 + @velocity * 4000) }",
        "out = if true { saw(@pitch) -> adsr(0.001, 0.01, 1, 0.01) -> lpf(500 + @velocity * 4000) } else { saw(@pitch) }",
        "node fx = { adsr(0.001, 0.01, 1, 0.01) -> lpf(500 + @velocity * 4000) }\nout = saw(@pitch) -> fx",
    ] {
        let message = render_error(&graph_song(body, "C4:4"));
        assert!(message.contains("@velocity"), "`{body}` must be rejected for @velocity: {message}");
    }
}

#[test]
fn velocity_applied_to_the_summed_part_through_arithmetic_is_a_compile_error() {
    let message = render_error(&song(
        "(saw(@pitch) -> adsr(0.01, 0.1, 1, 0.1)) * (0.5 + @velocity * 0.5)",
        "C4:4",
    ));
    assert!(message.contains("@velocity"), "the error must mention @velocity: {message}");
}

#[test]
fn a_named_chain_built_in_a_block_with_locals_is_copied_for_each_use() {
    let envelope = "adsr(0.001, 0.01, 1, 0.01)";
    let body = format!("node fx = {{ let c = 80\n lpf(c) -> amp(0.5) }}\nout = saw(@pitch) -> fx -> fx -> {envelope}");
    let inline = format!("saw(@pitch) -> lpf(80) -> amp(0.5) -> lpf(80) -> amp(0.5) -> {envelope}");
    let named = render_to_samples(&graph_song(&body, "C4:4"), 1.0);
    let flat = render(&inline, "C4:4", 1.0);
    let difference = largest_difference(&named, &flat);
    assert!(difference < 1e-6, "`{body}` must sound like `{inline}`, difference {difference}");
}

#[test]
fn an_instrument_with_a_named_chain_plays_the_same_in_two_synths() {
    let program = "instrument I() {\n\
                     node fx = lpf(80) -> amp(0.5)\n\
                     out = saw(@pitch) -> fx -> fx -> adsr(0.001, 0.01, 1, 0.01)\n\
                   }\n\
                   synth A = I()\n\
                   synth B = I()\n\
                   pattern p { C4:4 }\n\
                   track a { A plays p }\n\
                   track b { B plays p }\n\
                   section m { a b }\n\
                   song s { section m { a b } }\n\
                   play(s)";
    let both = render_to_samples(program, 1.0);
    let one = render("saw(@pitch) -> lpf(80) -> amp(0.5) -> lpf(80) -> amp(0.5) -> adsr(0.001, 0.01, 1, 0.01)", "C4:4", 1.0);
    let doubled: Vec<f32> = one.iter().map(|v| 2.0 * v).collect();
    let difference = largest_difference(&both, &doubled);
    assert!(difference < 1e-5, "two synths from one instrument must each play the whole chain, difference {difference}");
}

#[test]
fn a_named_chain_that_refers_to_itself_is_a_compile_error() {
    let message = render_error(&graph_song("node fx = lpf(80) -> fx\nout = saw(@pitch) -> fx", "C4:4"));
    assert!(message.contains("fx"), "the error must mention the binding: {message}");
}

#[test]
fn velocity_after_the_adsr_of_a_chain_in_a_node_binding_is_a_compile_error() {
    let message = render_error(&graph_song(
        "node fx = adsr(0.01, 0.1, 1, 0.1) -> lpf(500 + @velocity * 4000)\nout = saw(@pitch) -> fx",
        "C4:4",
    ));
    assert!(message.contains("@velocity"), "the error must mention @velocity: {message}");
}

#[test]
fn velocity_after_the_adsr_on_any_path_through_nested_conditionals_is_a_compile_error() {
    let good = "saw(@pitch) -> adsr(0.001, 0.01, 1, 0.01)";
    let bad = "saw(@pitch) -> adsr(0.001, 0.01, 1, 0.01) -> lpf(500 + @velocity * 4000)";
    for body in [
        format!("out = if true {{ if false {{ {good} }} else {{ {bad} }} }} else {{ {good} }}"),
        format!("out = if false {{ {good} }} else {{ if true {{ {bad} }} else {{ {good} }} }}"),
        format!("out = saw(@pitch) -> adsr(0.001, 0.01, 1, 0.01) -> if true {{ if false {{ lpf(800) }} else {{ lpf(500 + @velocity * 4000) }} }} else {{ lpf(800) }}"),
    ] {
        let message = render_error(&graph_song(&body, "C4:4"));
        assert!(message.contains("@velocity"), "`{body}` must be rejected for @velocity: {message}");
    }
}

#[test]
fn a_per_note_input_that_reaches_the_summed_part_through_a_function_fails_to_build() {
    let envelope = "adsr(0.001, 0.01, 1, 0.01)";
    let sample = format!("file(\"{}\")", saw_wav("summed_velocity.wav").display());
    for (definitions, chain, input) in [
        (format!("fn fx(v) {{ {envelope} -> lpf(500 + v * 4000) }}"), "saw(@pitch) -> fx(@velocity)".to_string(), "@velocity"),
        (format!("fn fx(p) {{ {envelope} -> lpf(p * 2) }}"), "saw(@pitch) -> fx(@pitch)".to_string(), "@pitch"),
        ("fn fx(v) { lpf(500 + v * 4000) }".to_string(), format!("saw(@pitch) -> {envelope} -> fx(@velocity)"), "@velocity"),
        ("fn fx(v) { amp(v) }".to_string(), format!("saw(@pitch) -> {envelope} -> fx(@velocity) -> lpf(800)"), "@velocity"),
        ("fn fx(v) { lpf(500 + v * 4000) }".to_string(), format!("{sample} -> {envelope} -> fx(@velocity)"), "@velocity"),
        ("fn fx(v) { lpf(500 + v * 4000) }".to_string(), "kick() -> fx(@velocity)".to_string(), "@velocity"),
        ("fn fx(v) { lpf_mod(600, sine(3hz) -> amp(v), 400) }".to_string(), format!("saw(@pitch) -> {envelope} -> fx(@velocity)"), "@velocity"),
    ] {
        let message = render_error(&format!("{definitions}\n{}", song(&chain, "C4:4")));
        assert!(
            message.contains(input) && (message.contains("sum of the notes") || message.contains("all notes together")),
            "`{chain}` with `{definitions}` must fail because {input} reaches the summed part: {message}"
        );
    }
}

#[test]
fn a_per_note_input_through_a_function_before_the_adsr_still_follows_each_note() {
    let envelope = "adsr(0.001, 0.01, 1, 0.01)";
    let program = |definitions: &str, chain: &str| format!("{definitions}\n{}", song(chain, "C4:4(velocity: 0.2) >> C4:4(velocity: 1.0)"));
    let through_function = render_to_samples(
        &program("fn fx(v) { lpf(500 + v * 4000) }", &format!("saw(@pitch) -> fx(@velocity) -> {envelope}")),
        1.0,
    );
    let inline = render_to_samples(&program("", &format!("saw(@pitch) -> lpf(500 + @velocity * 4000) -> {envelope}")), 1.0);
    assert!(compute_rms(&inline) > 0.001, "the inline chain must sound");
    let difference = largest_difference(&through_function, &inline);
    assert!(difference < 1e-6, "the filter through a function must follow each note's velocity, difference {difference}");
}

#[test]
fn a_valid_chain_built_by_the_callback_of_map_filter_or_reduce_sounds_like_it_inline() {
    let envelope = "adsr(0.001, 0.01, 1, 0.01)";
    let inline = format!("saw(@pitch) -> lpf(500 + @velocity * 4000) -> {envelope} -> reverb(0.5)");
    let pattern = "C4:4(velocity: 0.2) >> E4:4(velocity: 1.0)";
    let expected = render(&inline, pattern, 1.5);
    assert!(compute_rms(&expected) > 0.001, "the inline chain must sound");
    for built in [
        format!("map([[@pitch, @velocity]], fn(pv) {{ saw(pv[0]) -> lpf(500 + pv[1] * 4000) -> {envelope} -> reverb(0.5) }})[0]"),
        format!("reduce([[@pitch, @velocity]], 0, fn(acc, pv) {{ saw(pv[0]) -> lpf(500 + pv[1] * 4000) -> {envelope} -> reverb(0.5) }})"),
        format!("{{ let keep = filter([@pitch, @velocity], fn(x) {{ let unused = reverb(0.5)\n true }})\n saw(keep[0]) -> lpf(500 + keep[1] * 4000) -> {envelope} -> reverb(0.5) }}"),
    ] {
        let got = render_to_samples(&song(&built, pattern), 1.5);
        let difference = largest_difference(&got, &expected);
        assert!(difference < 1e-6, "`{built}` must sound like `{inline}`, difference {difference}");
    }
    // A callback that ignores the per-note value it receives.
    let fixed = format!("saw(220hz) -> {envelope} -> reverb(0.5)");
    let ignored = format!("map([@pitch, @velocity], fn(unused) {{ saw(220hz) -> {envelope} -> reverb(0.5) }})[1]");
    let difference = largest_difference(&render_to_samples(&song(&ignored, pattern), 1.5), &render(&fixed, pattern, 1.5));
    assert!(difference < 1e-6, "`{ignored}` must sound like `{fixed}`, difference {difference}");
}

#[test]
fn velocity_that_reaches_a_summed_stage_inside_a_callback_fails_to_build() {
    let envelope = "adsr(0.001, 0.01, 1, 0.01)";
    for built in [
        format!("map([[@pitch, @velocity]], fn(pv) {{ saw(pv[0]) -> {envelope} -> lpf(500 + pv[1] * 4000) }})[0]"),
        format!("reduce([@velocity], saw(@pitch) -> {envelope}, fn(chain, v) {{ chain -> lpf(500 + v * 4000) }})"),
    ] {
        let message = render_error(&song(&built, "C4:4"));
        assert!(
            message.contains("@velocity") && message.contains("sum of the notes"),
            "`{built}` must fail because @velocity reaches a summed stage: {message}"
        );
    }
}

#[test]
fn len_of_a_deeply_shared_array_is_quick() {
    let source = "fn f() { var a = [1]\n for i in 0..35 { a = [a, a] }\n len(a) }\nlet result = f()\n";
    let started = std::time::Instant::now();
    let parsed = lovelace::Parser::parse(source);
    let program = lovelace::hir::lower::LowerCtx::new().lower_program(&parsed.ast.unwrap()).unwrap();
    let chunk = lovelace::compile(&program).unwrap();
    let mut vm = lovelace::VM::new();
    vm.run(&chunk).unwrap();
    let elapsed = started.elapsed();
    assert_eq!(vm.get_global("result").and_then(|v| v.as_float()), Some(2.0));
    assert!(elapsed.as_millis() < 500, "`len` of a shared nested array must not walk every path, it took {elapsed:?}");
}

// ── A sound source where effects go ────────────────────────────────────────

/// A song whose synth plays through `routing`, the track, bus and master lines.
fn routed_song(routing: &str) -> String {
    format!(
        "fn tone() {{ sine(440) -> lpf(800) }}\n\
         synth S = saw(@pitch) -> adsr(0.001, 0.01, 1, 0.01)\n\
         pattern p {{ C4:1 }}\n\
         {routing}\n\
         song s {{ section m {{ t }} }}\n\
         play(s)"
    )
}

#[test]
fn a_sound_source_as_a_track_bus_or_master_effect_is_an_error() {
    for (routing, place) in [
        ("track t { S plays p -> sine(440) }", "track `t`"),
        ("track t { S plays p -> sine(440) -> lpf(800) }", "track `t`"),
        ("track t { S plays p -> tone() }", "track `t`"),
        ("track t { S plays p }\nbus b { inputs: [t]\n -> sine(440) }", "bus `b`"),
        ("track t { S plays p }\nbus b { inputs: [t]\n -> tone() }", "bus `b`"),
        ("track t { S plays p }\nmaster { mix [t: 0db]\n -> sine(440) }", "master"),
        ("track t { S plays p }\nmaster { mix [t: 0db]\n -> tone() }", "master"),
    ] {
        let message = render_error(&routed_song(routing));
        assert!(
            message.contains(place) && message.to_lowercase().contains("sine"),
            "`{routing}` must fail with an error about the sine in the {place}: {message}"
        );
    }
}

#[test]
fn effects_on_a_track_bus_and_master_still_build() {
    for routing in [
        "track t { S plays p -> lpf(800) }",
        "track t { S plays p }\nbus b { inputs: [t]\n -> lpf(800) -> amp(0.5) }",
        "track t { S plays p }\nmaster { mix [t: 0db]\n -> lpf(800) }",
    ] {
        let samples = render_to_samples(&routed_song(routing), 0.5);
        assert!(samples.iter().any(|s| s.abs() > 0.01), "`{routing}` must sound");
    }
}

// ── Arithmetic on sounds ───────────────────────────────────────────────────

const ENVELOPE: &str = "adsr(0.01, 0.1, 1, 0.1)";

/// `got` must sound like `expected`, and `expected` must make sound.
fn assert_sounds_like(got: &str, expected: &str, pattern: &str) {
    let reference = render(expected, pattern, 1.0);
    assert!(compute_rms(&reference) > 0.001, "`{expected}` must sound");
    let difference = largest_difference(&render(got, pattern, 1.0), &reference);
    assert!(difference < 1e-4, "`{got}` must sound like `{expected}`, difference {difference}");
}

/// The error of a synth whose chain is `chain`.
fn chain_error(chain: &str) -> String {
    render_error(&song(chain, "C4:4"))
}

/// Every one of `words` must be in the error of `chain`.
fn assert_error_says(chain: &str, words: &[&str]) {
    let message = chain_error(chain);
    for word in words {
        assert!(message.contains(word), "the error of `{chain}` must say `{word}`: {message}");
    }
}

#[test]
fn a_gain_sounds_the_same_before_and_after_the_adsr() {
    let reference = format!("sine(@pitch) -> amp(0.5) -> {ENVELOPE}");
    for chain in [
        format!("sine(@pitch) * 0.5 -> {ENVELOPE}"),
        format!("(sine(@pitch) -> {ENVELOPE}) * 0.5"),
        format!("0.5 * (sine(@pitch) -> {ENVELOPE})"),
        format!("(sine(@pitch) -> {ENVELOPE}) / 2"),
        format!("(sine(@pitch) * {ENVELOPE}) * 0.5"),
        format!("sine(@pitch) * {ENVELOPE} * 0.5"),
        format!("sine(@pitch) -> {ENVELOPE} -> amp(-0.5) * -1"),
        format!("-(sine(@pitch) -> {ENVELOPE}) * -0.5"),
    ] {
        assert_sounds_like(&chain, &reference, "C4:4 >> E4:4");
    }
}

#[test]
fn an_envelope_multiplies_a_sound_as_an_arrow_does() {
    let reference = format!("sine(220hz) -> lpf(900) -> {ENVELOPE}");
    for chain in [
        format!("(sine(220hz) -> lpf(900)) * {ENVELOPE}"),
        format!("{ENVELOPE} * (sine(220hz) -> lpf(900))"),
        format!("sine(220hz) * (lpf(900) -> {ENVELOPE})"),
    ] {
        assert_sounds_like(&chain, &reference, "C4:4");
    }
    let file = saw_wav("multiplied.wav");
    let sample = format!("file(\"{}\")", file.display());
    assert_sounds_like(&format!("{sample} * {ENVELOPE}"), &format!("{sample} -> {ENVELOPE}"), "C4:4");
}

#[test]
fn velocity_scales_a_sound_before_the_adsr() {
    let pattern = "C4:4(velocity: 0.25) >> E4:4(velocity: 1.0)";
    for (chain, gain) in [
        ("sine(@pitch) * @velocity", "@velocity"),
        ("@velocity * sine(@pitch)", "@velocity"),
        ("sine(@pitch) * (0.2 + @velocity * 0.8)", "0.2 + @velocity * 0.8"),
        ("sine(@pitch) * -6db * @velocity", "@velocity * 0.5011872"),
        ("-6db * @velocity * sine(@pitch)", "@velocity * 0.5011872"),
    ] {
        assert_sounds_like(&format!("{chain} -> {ENVELOPE}"), &format!("sine(@pitch) -> amp({gain}) -> {ENVELOPE}"), pattern);
    }
    // The gain follows each note: the first note is played softer.
    let plain = render(&format!("sine(@pitch) -> {ENVELOPE}"), pattern, 1.0);
    let scaled = render(&format!("sine(@pitch) * @velocity -> {ENVELOPE}"), pattern, 1.0);
    let ratio = |start, end| rms_between(&scaled, start, end) / rms_between(&plain, start, end);
    assert!((ratio(0.2, 0.4) - 0.25).abs() < 0.01, "the soft note must play at 0.25 of its level, got {}", ratio(0.2, 0.4));
    assert!((ratio(0.7, 0.9) - 1.0).abs() < 0.01, "the loud note must keep its level, got {}", ratio(0.7, 0.9));
}

#[test]
fn velocity_that_scales_a_sound_after_the_adsr_is_an_error() {
    for chain in [
        format!("(sine(@pitch) -> {ENVELOPE}) * @velocity"),
        format!("@velocity * (sine(@pitch) -> {ENVELOPE})"),
        format!("-(sine(@pitch) -> {ENVELOPE}) * @velocity"),
        format!("(sine(@pitch) + saw(@pitch) -> {ENVELOPE}) * @velocity"),
        format!("{{ let s = sine(@pitch) -> {ENVELOPE}\n s * @velocity }}"),
        format!("{{ let s = sine(@pitch) -> {ENVELOPE}\n s + s * @velocity }}"),
    ] {
        assert_error_says(&chain, &["@velocity", "before"]);
    }
}

#[test]
fn a_sum_can_share_one_envelope() {
    let expected = format!("sine(@pitch) -> {ENVELOPE} -> amp(1.5)");
    assert_sounds_like(&format!("{{ let v = sine(@pitch) -> {ENVELOPE}\n v + v * 0.5 }}"), &expected, "C4:4");
    let nodes = |out: &str| graph_song(&format!("node v = sine(@pitch) -> {ENVELOPE}\n out = {out}"), "C4:4");
    let got = render_to_samples(&nodes("v + (v -> amp(0.5))"), 1.0);
    let difference = largest_difference(&got, &render(&expected, "C4:4", 1.0));
    assert!(difference < 1e-4, "a node beside its own effect must play both, difference {difference}");
}

#[test]
fn a_sum_with_an_envelope_on_one_part_says_where_the_envelope_goes() {
    let voice = |source: &str| format!("({source} -> {ENVELOPE})");
    for chain in [
        format!("{} + {}", voice("saw(@pitch)"), voice("sine(@pitch)")),
        format!("{} - {}", voice("saw(@pitch)"), voice("sine(@pitch)")),
        format!("{} + sine(@pitch)", voice("saw(@pitch)")),
        format!("sine(@pitch) + {}", voice("saw(@pitch)")),
        format!("{} + noise()", voice("saw(@pitch)")),
        format!("noise() + {}", voice("saw(@pitch)")),
        format!("{} + {} -> lpf(800)", voice("saw(@pitch)"), voice("sine(@pitch)")),
        format!("mix({}, {})", voice("saw(@pitch)"), voice("sine(@pitch)")),
        format!("mix(saw(@pitch), sine(@pitch), {})", voice("noise()")),
        format!("band_merge({}, sine(@pitch))", voice("saw(@pitch)")),
    ] {
        assert_error_says(&chain, &["A synth has one envelope. Put adsr after the sum, or use two tracks."]);
        assert!(!chain_error(&chain).contains("@pitch"), "@pitch is not the mistake in `{chain}`: {}", chain_error(&chain));
    }
}

#[test]
fn a_sound_times_a_sound_names_the_effects_that_do_it() {
    for chain in ["sine(@pitch) * sine(5hz)".to_string(), format!("(sine(@pitch) -> {ENVELOPE}) * sine(5hz)")] {
        assert_error_says(&chain, &["tremolo", "fm", "adsr"]);
    }
    assert_error_says("sine(@pitch) / sine(5hz)", &["divide", "tremolo"]);
    assert_error_says("2 / sine(@pitch)", &["divide"]);
}

#[test]
fn a_number_plus_a_sound_names_the_stage_that_moves_a_filter() {
    for chain in [
        "saw(@pitch) -> lpf(600 + sine(3hz) * 400)",
        "saw(@pitch) -> lpf(sine(3hz) * 400 + 600)",
        "saw(@pitch) -> lpf(600hz - sine(3hz))",
        "saw(@pitch) + @velocity",
        "sine(@pitch + sine(5hz))",
    ] {
        assert_error_says(chain, &["lpf_mod(600, sine(3hz), 400)"]);
    }
}

#[test]
fn an_envelope_that_is_added_or_scaled_alone_is_told_to_follow_a_sound() {
    for chain in [
        format!("{ENVELOPE} + saw(@pitch)"),
        format!("saw(@pitch) + {ENVELOPE}"),
        format!("saw(@pitch) - {ENVELOPE}"),
        format!("1 + {ENVELOPE}"),
        format!("saw(@pitch) -> {ENVELOPE} * 0.5"),
        format!("saw(@pitch) -> 0.5 * {ENVELOPE}"),
        format!("saw(@pitch) -> {ENVELOPE} / 2"),
        format!("saw(@pitch) -> -{ENVELOPE}"),
    ] {
        assert_error_says(&chain, &["envelope", "after the sound", "-> adsr("]);
    }
}

#[test]
fn a_gain_that_is_not_a_level_is_an_error() {
    assert_error_says("440hz * sine(@pitch)", &["Frequency", "0.5", "-6db", "@velocity"]);
    assert_error_says("sine(@pitch) * 440hz", &["Frequency", "0.5", "-6db", "@velocity"]);
    assert_error_says("sine(@pitch) * @pitch", &["@pitch", "0.5", "-6db", "@velocity"]);
    assert_error_says("sine(@pitch) * \"loud\"", &["string", "0.5", "-6db", "@velocity"]);
    assert_error_says("sine(@pitch) / @velocity", &["divide", "@velocity"]);
    for zero in ["0", "0.0"] {
        assert_error_says(&format!("sine(@pitch) / {zero}"), &["division by zero"]);
    }
    // A curve is a list of values, not a sound.
    assert_error_says("saw(@pitch) -> lpf(line { 0: 200, 1: 800 } * 2)", &["line", "values"]);
}

#[test]
fn a_drum_or_a_sample_in_a_sum_is_an_error_and_not_silence() {
    for chain in ["kick() + sine(@pitch)", "sine(@pitch) + (kick() -> lpf(800))", "mix(kick() -> lpf(800), sine(@pitch))"] {
        assert_error_says(chain, &["drum", "own track"]);
    }
    let file = saw_wav("summed.wav");
    assert_error_says(&format!("file(\"{}\") + sine(@pitch)", file.display()), &["sample", "own track"]);
}

#[test]
fn an_arrow_into_a_sum_of_effects_is_an_error_and_not_a_bypass() {
    for chain in [
        format!("saw(@pitch) -> lpf(300) + hpf(9000) -> {ENVELOPE}"),
        format!("saw(@pitch) -> lpf(300) + sine(@pitch) -> {ENVELOPE}"),
        format!("saw(@pitch) -> lpf_mod(600, sine(3hz), 400) + sine(@pitch) -> {ENVELOPE}"),
        format!("saw(@pitch) -> {ENVELOPE} -> mix(lpf(300), hpf(9000))"),
        "kick() -> lpf(300) + hpf(9000)".to_string(),
    ] {
        assert_error_says(&chain, &["pf", "gets no sound", "(x -> lpf(800)) + (x -> hpf(2000))"]);
    }
    for routing in [
        "track t { S plays p -> lpf(300) + hpf(9000) }",
        "track t { S plays p }\nmaster { mix [t: 0db]\n -> lpf(300) + hpf(9000) }",
    ] {
        let message = render_error(&routed_song(routing));
        assert!(message.contains("gets no sound"), "`{routing}` must say which effect gets no sound: {message}");
    }
}

#[test]
fn effects_after_a_drum_can_be_scaled() {
    assert_sounds_like("(kick() -> lpf(800)) * 0.5", "kick() -> lpf(800) -> amp(0.5)", "C2:4");
}

#[test]
fn the_dry_sound_and_its_own_reverb_share_one_envelope() {
    let chain = "{\n let dry = saw(@pitch) -> adsr(0.01, 0.2, 0.6, 0.3)\n dry + (dry -> reverb(0.7, 0.3, 1.0)) * -9db\n}";
    let samples = render(chain, "C4:8", 1.5);
    let tail = rms_between(&samples, 0.8, 1.2);
    assert!(tail > 0.0005, "the reverb must ring out after the note, rms={tail:.5}");
}

#[test]
fn mix_takes_two_to_sixteen_sounds() {
    assert_error_says("mix(sine(@pitch))", &["mix()", "2 to 16"]);
    assert_error_says("mix(sine(@pitch), 3)", &["mix()", "2 to 16", "int"]);
    // An arrow into a mix adds a sound to it.
    let mix_of = |count: usize| format!("mix({})", vec!["sine(@pitch) -> amp(0.05)"; count].join(", "));
    assert_sounds_like(&format!("sine(@pitch) -> amp(0.05) -> {}", mix_of(15)), "sine(@pitch) -> amp(0.8)", "C4:4 >> E4:4");
    assert_error_says(&format!("saw(@pitch) -> {}", mix_of(16)), &["mix of 16 sounds", "`+`"]);
}

#[test]
fn arithmetic_on_numbers_pitches_and_drums_is_unchanged() {
    assert_sounds_like("sine(@pitch * 2 / 2 + 0hz)", "sine(@pitch)", "C4:4");
    assert_sounds_like("sine(100hz) -> amp((1 + 3) * 0.25 / 2 - 0.25)", "sine(100hz) -> amp(0.25)", "C4:4");
    assert_error_says("kick() * 0.5", &["cannot multiply DrumSynth and float"]);
}

#[test]
fn a_pattern_can_be_piped_into_a_function() {
    let source = |pipe: &str| {
        format!(
            "synth S = sine(@pitch)\npattern p {{ C4:4 }}\npattern q = p{pipe}\ntrack t {{ S plays q }}\n\
             section m {{ t }}\nsong s {{ section m {{ t }} }}\nplay(s)"
        )
    };
    let expected = render_to_samples(&source(" |> transpose(12)"), 1.0);
    let got = render_to_samples(&source(" |> fn(x) { x |> transpose(12) }"), 1.0);
    assert!(compute_rms(&expected) > 0.001, "the pattern must sound");
    assert!(largest_difference(&got, &expected) < 1e-6, "the function must transpose the pattern");
}

// ── A keyword used as a name ────────────────────────────────────────────────

#[test]
fn a_keyword_used_as_a_name_is_named_in_the_error_with_another_name() {
    for keyword in ["drums", "layer", "master", "audio", "over", "pattern", "sample", "at", "track"] {
        for source in [
            format!("synth {keyword} = saw(@pitch)"),
            format!("synth S = saw(@pitch)\npattern p {{ C4:4 }}\ntrack {keyword} {{ S plays p }}"),
            format!("let {keyword} = 1"),
        ] {
            let message = render_error(&source);
            let says = format!("`{keyword}` is a keyword; use another name, such as `");
            let Some((_, rest)) = message.split_once(&says) else {
                panic!("the error must say `{says}…`: {message}\n{source}")
            };
            let suggestion = rest.split('`').next().unwrap();
            assert!(
                lovelace::debug::render_to_samples(&format!("let {suggestion} = 1"), 0.1).is_ok(),
                "the suggested name `{suggestion}` must work"
            );
        }
    }
    let message = render_error("synth drums = saw(@pitch)");
    assert!(message.contains("`drums` is a keyword; use another name, such as `kit`"), "{message}");
    // A missing name is still a missing name.
    let message = render_error("synth = saw(@pitch)");
    assert!(message.contains("expected identifier"), "{message}");
}

// ── amp needs a level ───────────────────────────────────────────────────────

#[test]
fn amp_says_so_when_it_does_not_get_a_level() {
    for bad in ["\"loud\"", "1/0", "[0.5]", "sine(2hz)", "pow(10.0, 400.0)"] {
        let source = song(&format!("saw(@pitch) -> amp({bad}) -> adsr(0.01, 0.1, 0.8, 0.05)"), "A4:4");
        let error = render_error(&source);
        assert!(error.contains("amp() needs a level"), "amp({bad}): {error}");
    }
}

#[test]
fn amp_takes_every_kind_of_level() {
    let level = |gain: &str| {
        let samples = render(&format!("sine(@pitch) -> amp({gain}) -> adsr(0.001, 0.01, 1, 0.01)"), "A4:4", 0.5);
        rms_between(&samples, 0.1, 0.4)
    };
    let full = level("1");
    for (gain, expected) in [("0.5", 0.5), ("1/2", 0.5), ("-6db", 0.501), ("0", 0.0), ("0.5 * @velocity / @velocity", 0.5)] {
        let heard = level(gain) / full;
        assert!((heard - expected).abs() < 0.01, "amp({gain}) is {heard}, not {expected}");
    }
}

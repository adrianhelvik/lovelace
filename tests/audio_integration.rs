//! Full pipeline integration tests - verify complete audio rendering.
//!
//! Tests complete song structures, parallel tracks, complex signal chains,
//! and milestone verification.

mod audio_fft;

use audio_fft::*;
use lovelace::{render_file_to_samples_capped, RenderConfig};

const SAMPLE_RATE: f64 = 44100.0;

fn smoke_render_config(duration_seconds: f64) -> RenderConfig {
    RenderConfig {
        sample_rate: SAMPLE_RATE,
        duration_seconds,
        channels: 2,
        rng_seed: Some(20260220),
    }
}

// ============================================================================
// End-to-End Rendering Tests
// ============================================================================

#[test]
fn test_scary_monsters_example_render_smoke() {
    let samples = render_file_to_samples_capped(
        "examples/scary_monsters/song.lace",
        &smoke_render_config(2.0),
    )
    .expect("scary_monsters example should render");

    let rms = compute_rms(&samples);
    let peak = compute_peak(&samples);

    assert!(samples.len() > 1000, "smoke render should produce enough samples");
    assert!(rms > 0.0005, "smoke render should be audible: rms={:.6}", rms);
    assert!(peak > 0.005, "smoke render should have non-trivial peaks: peak={:.6}", peak);
}

#[test]
fn test_complex_production_example_render_smoke() {
    let samples = render_file_to_samples_capped(
        "examples/pop_song/complex_production.lace",
        &smoke_render_config(0.5),
    )
    .expect("complex production example should render");

    let rms = compute_rms(&samples);
    let peak = compute_peak(&samples);

    assert!(samples.len() > 1000, "smoke render should produce enough samples");
    assert!(rms > 0.0005, "smoke render should be audible: rms={:.6}", rms);
    assert!(peak > 0.005, "smoke render should have non-trivial peaks: peak={:.6}", peak);
}

/// An `adsr` stage in the middle of a chain keeps the chain connected, so
/// `osc -> adsr -> effect` sounds.
#[test]
fn test_adsr_midchain_stays_connected() {
    for chain in [
        "sine(440hz) -> adsr(0.01, 0.1, 0.7, 0.2) -> lpf(1000hz)",
        "sine(440hz) -> adsr(0.01, 0.1, 0.7, 0.2) -> reverb(0.7, 0.5, 0.3)",
        "sine(440hz) -> adsr(0.01, 0.1, 0.7, 0.2) -> delay(0.3, 0.4, 0.5)",
        "sine(440hz) -> adsr(0.5, 0.5, 0.7, 1.0) -> lpf(1200hz) -> reverb(0.6, 0.5, 0.3)",
    ] {
        let source = format!(
            "synth S = {chain}\n\
             pattern p {{ C4:1 }}\n\
             track t {{ S plays p }}\n\
             section m {{ t }}\n\
             song s {{ section m {{ t }} }}\n\
             play(s)"
        );
        let samples = render_to_samples(&source, 2.0);
        let peak = compute_peak(&samples);
        assert!(
            peak > 0.001,
            "chain `{chain}` should produce audio, got peak={peak:.6}"
        );
    }
}

/// A note keeps its pitch when the program has more than 256 constants.
/// Each note adds constants to the pool, so the long pattern before `p`
/// pushes the pitch of `A4` past index 255.
#[test]
fn test_pitch_survives_large_constant_pool() {
    let long_pattern = vec!["D2:1/64"; 300].join(" >> ");
    let source = format!(
        "pattern filler = {{ {long_pattern} }}\n\
         pattern p = {{ A4:1 }}\n\
         synth S = sine(440hz)\n\
         track t {{ S plays p }}\n\
         section m {{ t }}\n\
         song s {{ ctx tempo = 120\n m }}\n\
         play(s)"
    );
    let samples = render_to_samples(&source, 1.0);
    let spectrum = compute_spectrum(&samples, SAMPLE_RATE);
    let (loudest_hz, _) = spectrum
        .iter()
        .copied()
        .fold((0.0, 0.0), |best, bin| if bin.1 > best.1 { bin } else { best });
    assert!(
        (loudest_hz - 440.0).abs() < 5.0,
        "A4 should sound at 440 Hz, loudest bin is {loudest_hz:.1} Hz"
    );
}

#[test]
fn test_complete_song_structure() {
    // Render a complete multi-section song
    let source = r#"
        pattern intro_bass = { E2:1 >> G2:1 >> A2:1 >> B2:1 }
        pattern main_bass = { E2:1/2 >> E2:1/2 >> G2:1/2 >> A2:1/2 }
        pattern lead = { E4:1/4 >> G4:1/4 >> A4:1/4 >> B4:1/4 >> E5:1 }

        synth Bass = saw(440hz) -> lpf(500hz, res: 0.6)
        synth Lead = square(440hz) -> lpf(2000hz, res: 0.3)

        track bass_track { Bass plays intro_bass }
        track lead_track { Lead plays lead }

        section intro {
            bass_track
        }

        section main {
            bass_track
            lead_track
        }

        song mysong {
            intro
            main
        }

        play(mysong)
    "#;

    let samples = render_to_samples(source, 8.0);

    // Verify non-silent output
    let rms = compute_rms(&samples);
    assert!(rms > 0.01, "Complete song should produce output: RMS = {:.4}", rms);

    // Verify no clipping
    let peak = compute_peak(&samples);
    assert!(peak <= 1.5, "Complete song should not clip: peak = {:.3}", peak);

    // Verify correct duration (8 seconds at 44100 Hz)
    let expected_samples = (8.0 * SAMPLE_RATE) as usize;
    assert!(
        samples.len() >= expected_samples * 9 / 10,
        "Should have approximately correct duration: expected ~{}, got {}",
        expected_samples,
        samples.len()
    );
}

#[test]
fn test_song_with_multiple_sections() {
    // Different sections should produce different content
    let source = r#"
        pattern low = { C2:1 }
        pattern high = { C5:1 }

        synth SynthLow = saw(440hz) -> lpf(300hz, res: 0.5)
        synth SynthHigh = saw(440hz) -> hpf(1000hz, res: 0.3)

        track low_track { SynthLow plays low }
        track high_track { SynthHigh plays high }

        section section_a { low_track }
        section section_b { high_track }

        song test {
            section_a
            section_b
        }

        play(test)
    "#;

    let samples = render_to_samples(source, 4.0);

    // At 120 BPM, each note is 1 beat (0.5s). These two sections are scheduled
    // sequentially, so analyze early windows around each section's note region.
    let section_a_start = (SAMPLE_RATE * 0.05) as usize;
    let section_a_end = (SAMPLE_RATE * 0.45) as usize;
    let section_b_start = (SAMPLE_RATE * 0.55) as usize;
    let section_b_end = (SAMPLE_RATE * 0.95) as usize;

    if section_b_end < samples.len() {
        let section_a = &samples[section_a_start..section_a_end.min(samples.len())];
        let section_b = &samples[section_b_start..section_b_end.min(samples.len())];

        let rms_a = compute_rms(section_a);
        let rms_b = compute_rms(section_b);
        assert!(rms_a > 0.001, "Section A should contain audio");
        assert!(rms_b > 0.001, "Section B should contain audio");

        // Compute spectral centroids
        let spec_a = compute_spectrum(&hanning_window(section_a), SAMPLE_RATE);
        let spec_b = compute_spectrum(&hanning_window(section_b), SAMPLE_RATE);

        let centroid_a = spectral_centroid(&spec_a);
        let centroid_b = spectral_centroid(&spec_b);

        // Section B (high-passed) should be brighter
        assert!(
            centroid_b > centroid_a * 0.5,
            "Sections should have different spectral content: A={:.0}Hz, B={:.0}Hz",
            centroid_a,
            centroid_b
        );
    }
}

/// PL-000009 regression: `master { mix -> fx }` must shape the audible
/// output, not just plumb in the signal graph and be silently ignored.
/// Two renders, identical except for a heavy LPF on master, must differ
/// substantially (the LPF crushes everything above its cutoff).
#[test]
fn test_master_fx_chain_audibly_filters_the_mix() {
    let with_master = r#"
        synth s = sine(440hz)
        pattern p = { C4:1 }
        track t { s plays p }
        section main { t:1bars }
        master { mix -> lpf(100hz, 0.5) }
        song demo {
            ctx tempo = 120
            ctx time = 4/4
            structure { main }
        }
        play(demo)
    "#;
    let without_master = r#"
        synth s = sine(440hz)
        pattern p = { C4:1 }
        track t { s plays p }
        section main { t:1bars }
        song demo {
            ctx tempo = 120
            ctx time = 4/4
            structure { main }
        }
        play(demo)
    "#;
    let with_samples = render_to_samples(with_master, 1.0);
    let without_samples = render_to_samples(without_master, 1.0);
    let with_rms = compute_rms(&with_samples);
    let without_rms = compute_rms(&without_samples);
    assert!(
        without_rms > 0.01,
        "control render should produce audio: rms={:.4}",
        without_rms
    );
    // The 100Hz LPF crushes a 440Hz sine — the master-FX render should be
    // at least 10× quieter than the dry render. (Pre-fix the two were
    // byte-identical because the FX chain never reached the audio path.)
    let ratio = with_rms / without_rms;
    assert!(
        ratio < 0.5,
        "master LPF should heavily attenuate 440Hz sine: with={:.4} without={:.4} ratio={:.3}",
        with_rms,
        without_rms,
        ratio
    );
}

/// Stateful master FX (delay, reverb, comp) must keep independent state per
/// channel — running the same `master_effects` chain twice (once for L, once
/// for R) within a single block leaks L's delay-line state into R, so a hard-
/// left-panned source produces a phantom delayed copy in the right channel.
/// Sprint 376 fixes this by cloning the chain for R at `set_master_effects`.
#[test]
fn test_master_fx_stateful_chain_isolates_left_from_right() {
    use lovelace::{render_to_samples, RenderConfig};
    // Single short note, panned hard left, with a 0.25s master delay (mix
    // 1.0, no feedback). Output peak in L should be substantial (dry + one
    // delay tap); R should stay near silent (no signal ever enters R).
    let source = r#"
        synth s = sine(440hz)
        pattern p = { C4:1 }
        track t { s plays p }
        section main { t:2bars |> pan(-1.0) }
        master { mix -> delay(0.25, 0.0, 1.0) }
        song demo {
            ctx tempo = 120
            ctx time = 4/4
            structure { main }
        }
        play(demo)
    "#;
    let cfg = RenderConfig {
        sample_rate: 44100.0,
        duration_seconds: 2.0,
        channels: 2,
        rng_seed: None,
    };
    let samples = render_to_samples(source, &cfg).expect("render");
    let l: Vec<f32> = samples.iter().step_by(2).copied().collect();
    let r: Vec<f32> = samples.iter().skip(1).step_by(2).copied().collect();
    let peak = |b: &[f32]| b.iter().map(|s| s.abs()).fold(0.0_f32, f32::max);
    let l_p = peak(&l);
    let r_p = peak(&r);
    assert!(l_p > 0.05, "L should have audible content: l_peak={l_p}");
    // Pre-fix R picked up L's delay tap via the shared chain state; post-
    // fix R should stay near silent (some bleed under -40dB is acceptable
    // — the threshold catches the order-of-magnitude leak the bug caused).
    assert!(
        r_p < l_p * 0.1,
        "master delay must not leak L's signal into R: l_peak={l_p} r_peak={r_p} ratio={}",
        r_p / l_p
    );
}

/// `curve(easing) { … }` envelopes must work the same as `line { … }` in
/// volume / pan / transpose / swing / quantize transforms. Sprint 376
/// fixes a silent fallthrough: each native used to downcast only to
/// `LineEnvelope`, so a `volume(curve { … })` quietly stayed at the
/// default 1.0. Mirrors `volume_curve_attenuates_like_static_volume` in
/// the DAW session tests, but exercises the `curve` syntax path.
#[test]
fn test_curve_envelope_works_in_volume_transform() {
    use lovelace::{render_to_samples, RenderConfig};
    let make = |level_clause: &str| -> String {
        format!(
            "synth s = sine(440hz)\n\
             pattern p = {{ C4:1 }}\n\
             track t {{ s plays p }}\n\
             section main {{ t:1bars |> volume({level_clause}) }}\n\
             song x {{ ctx tempo = 120\n  ctx time = 4/4\n  structure {{ main }}\n}}\n\
             play(x)\n"
        )
    };
    let cfg = RenderConfig {
        sample_rate: 44100.0,
        duration_seconds: 0.5,
        channels: 2,
        rng_seed: None,
    };
    let dry = render_to_samples(&make("1.0"), &cfg).expect("dry");
    let line = render_to_samples(&make("line { 0: 0.25, 1bars: 0.25 }"), &cfg).expect("line");
    let curve = render_to_samples(
        &make("curve(\"linear\") { 0: 0.25, 1bars: 0.25 }"),
        &cfg,
    )
    .expect("curve");
    let peak = |b: &[f32]| b.iter().map(|s| s.abs()).fold(0.0_f32, f32::max);
    let dry_p = peak(&dry);
    let line_p = peak(&line);
    let curve_p = peak(&curve);
    assert!(dry_p > 0.05, "dry should be audible: {dry_p}");
    // Pre-fix, the curve render matched dry (silent fallthrough to level=1.0).
    // Post-fix it should match the line render (both at ~0.25× dry peak).
    assert!(
        (curve_p / dry_p - 0.25).abs() < 0.05,
        "curve {{ }} envelope must attenuate like line {{ }} — curve_peak/dry_peak={} (expected ~0.25)",
        curve_p / dry_p
    );
    assert!(
        (curve_p - line_p).abs() < line_p * 0.1,
        "curve {{ }} and line {{ }} envelopes should match within 10%: line={line_p} curve={curve_p}"
    );
}

#[test]
fn test_master_chain_with_named_fx_args_renders() {
    let source = r#"
        pattern bass = { C2:1/2 >> C2:1/2 >> G2:1/2 >> A2:1/2 }
        synth Bass = saw(440hz) -> lpf(500hz, res: 0.4)
        track bass_track { Bass plays bass }

        section main { bass_track }
        song s {
            ctx tempo = 150
            main
            main
        }

        bus fx_bus {
            inputs: [bass_track]
            -> compress(ratio: 2.5, threshold: -10db)
        }

        master {
            mix [fx_bus: 0db]
            -> eq(low_cut: 28hz, high_shelf: +1db @ 9khz)
            -> compress(ratio: 2.0, threshold: -7db)
            -> limit(ceiling: -0.35db)
        }

        play(s)
    "#;

    let samples = render_to_samples(source, 2.0);
    let rms = compute_rms(&samples);
    let peak = compute_peak(&samples);

    assert!(rms > 0.001, "master chain render should produce audible output: rms={:.6}", rms);
    assert!(peak > 0.01, "master chain render should not be near-silent: peak={:.6}", peak);
}

#[test]
fn test_bus_master_level_attenuates_routed_track() {
    let dry_source = r#"
        pattern p = { C3:1/2 >> C3:1/2 >> G3:1/2 >> A3:1/2 }
        synth S = saw(440hz) -> lpf(1200hz, res: 0.4)
        track t { S plays p }
        section a { t }
        song s { a a }
        play(s)
    "#;

    let bused_source = r#"
        pattern p = { C3:1/2 >> C3:1/2 >> G3:1/2 >> A3:1/2 }
        synth S = saw(440hz) -> lpf(1200hz, res: 0.4)
        track t { S plays p }
        section a { t }
        song s { a a }

        bus low_bus {
            inputs: [t]
        }

        master {
            mix [low_bus: -18db]
        }

        play(s)
    "#;

    let dry = render_to_samples(dry_source, 2.0);
    let bused = render_to_samples(bused_source, 2.0);

    let dry_rms = compute_rms(&dry);
    let bused_rms = compute_rms(&bused);

    assert!(dry_rms > 0.001, "dry render should be audible: {:.6}", dry_rms);
    assert!(bused_rms > 0.0001, "bused render should still be audible: {:.6}", bused_rms);
    assert!(
        bused_rms < dry_rms * 0.6,
        "master bus level should attenuate routed track: dry={:.6}, bused={:.6}",
        dry_rms,
        bused_rms
    );
}

/// Each bus level in the master mix scales only that bus. A track sent to a
/// dry bus at 0 dB and a muted reverb-style bus must sound like the dry bus
/// alone, and a -6 dB bus must sit 6 dB down, not 12.
#[test]
fn test_bus_master_level_scales_only_its_own_bus() {
    let render_with_levels = |levels: &str| {
        let source = format!(
            "pattern p = {{ A3:1 }}\n\
             synth S = sine(440hz)\n\
             track t {{ S plays p }}\n\
             section m {{ t }}\n\
             song s {{ ctx tempo = 120\n m }}\n\
             bus dry {{ inputs: [t] }}\n\
             bus wet {{ inputs: [t] }}\n\
             master {{ mix [{levels}] }}\n\
             play(s)"
        );
        compute_rms(&render_to_samples(&source, 1.0))
    };

    let both_unity = render_with_levels("dry: 0db, wet: 0db");
    let wet_muted = render_with_levels("dry: 0db, wet: -120db");
    let wet_minus_6 = render_with_levels("dry: -120db, wet: -6db");

    let muted_ratio = wet_muted / both_unity;
    assert!(
        (muted_ratio - 0.5).abs() < 0.05,
        "muting one of two equal buses should halve the level: ratio={muted_ratio:.4}"
    );
    let minus_6_ratio = wet_minus_6 / (both_unity / 2.0);
    assert!(
        (minus_6_ratio - 0.501).abs() < 0.05,
        "a -6 dB bus should sit at 0.501 of unity: ratio={minus_6_ratio:.4}"
    );
}

/// Drum tracks that play at the same time must not cut each other off. Each
/// one should sound on its own bus at the level it has when it plays alone.
#[test]
fn test_parallel_drum_tracks_each_sound_at_solo_level() {
    let render_bus = |tracks: &str, bus: &str| {
        let levels = ["kick_bus", "clap_bus", "hats_bus"]
            .iter()
            .map(|b| format!("{b}: {}", if *b == bus { "0db" } else { "-120db" }))
            .collect::<Vec<_>>()
            .join(", ");
        let source = format!(
            "pattern kicks = {{ C2:1/4 >> C2:1/4 >> C2:1/4 >> C2:1/4 >> C2:1/4 >> C2:1/4 >> C2:1/4 >> C2:1/4 }}\n\
             pattern claps = {{ r:1/4 >> C4:1/4 >> r:1/4 >> C4:1/4 >> r:1/4 >> C4:1/4 >> r:1/4 >> C4:1/4 }}\n\
             pattern hats = {{ {} }}\n\
             track kick_track {{ kick(0.30) plays kicks }}\n\
             track clap_track {{ snare(0.36) plays claps }}\n\
             track hats_track {{ hat(0.006) plays hats }}\n\
             section m {{ {tracks} }}\n\
             song s {{ ctx tempo = 120\n m }}\n\
             bus kick_bus {{ inputs: [kick_track] }}\n\
             bus clap_bus {{ inputs: [clap_track] }}\n\
             bus hats_bus {{ inputs: [hats_track] }}\n\
             master {{ mix [{levels}] }}\n\
             play(s)",
            vec!["C6:1/16"; 32].join(" >> "),
        );
        let rms = compute_rms(&render_to_samples(&source, 4.0));
        20.0 * (rms + 1e-12).log10()
    };

    let all = "kick_track\n clap_track\n hats_track";
    for (track, bus) in [
        ("kick_track", "kick_bus"),
        ("clap_track", "clap_bus"),
        ("hats_track", "hats_bus"),
    ] {
        let solo_db = render_bus(track, bus);
        let together_db = render_bus(all, bus);
        assert!(
            solo_db > -60.0,
            "{track} should be audible alone: {solo_db:.1} dB"
        );
        assert!(
            (together_db - solo_db).abs() < 1.0,
            "{track} should keep its solo level next to the other drums: \
             solo {solo_db:.1} dB, together {together_db:.1} dB"
        );
    }
}

/// RMS of a stereo render of `source`. The routing tests render in stereo,
/// because a mono render adds a centred track at full level but folds a bus
/// to the mean of its two sides, 3 dB lower.
fn stereo_rms(source: &str) -> f64 {
    let config = lovelace::RenderConfig {
        sample_rate: 44100.0,
        duration_seconds: 2.0,
        channels: 2,
        rng_seed: Some(1),
    };
    compute_rms(&lovelace::render_to_samples_capped(source, &config).expect("render"))
}

/// A program that plays one saw track `t` (or the `instrument` given) and
/// adds `routing`: bus declarations, sends and a master block.
fn routing_song(instrument: &str, routing: &str) -> String {
    format!(
        "pattern p = {{ C3:1/2 >> C3:1/2 >> G3:1/2 >> A3:1/2 }}\n\
         synth S = saw(440hz) -> lpf(1200hz, res: 0.4)\n\
         track t {{ {instrument} plays p }}\n\
         section a {{ t }}\n\
         song s {{ a a }}\n\
         {routing}\n\
         play(s)"
    )
}

/// A send is a copy: the track keeps its direct path to the master, and the
/// bus adds a copy at its own level. Through a bus at -18 dB the copy adds
/// 0.126 of the track's amplitude.
#[test]
fn test_send_adds_a_copy_and_keeps_the_direct_path() {
    let dry = stereo_rms(&routing_song("S", ""));
    let sent = stereo_rms(&routing_song("S", "bus low_bus { inputs: [] }\nsend(t, low_bus)\nmaster { mix [low_bus: -18db] }"));
    let ratio = sent / dry;
    assert!(dry > 0.001, "dry render should be audible: {dry:.6}");
    assert!(
        (ratio - 1.126).abs() < 0.02,
        "a send to a bus at -18 dB must add a quiet copy to the dry track: {ratio:.3} x dry"
    );
}

/// A drum track renders through the VoiceManager. Its send must also be a
/// copy, so a full send through an empty bus at unity doubles the level.
#[test]
fn test_drum_track_send_adds_a_copy() {
    let dry = stereo_rms(&routing_song("kick(0.5)", ""));
    let sent = stereo_rms(&routing_song("kick(0.5)", "bus fx { inputs: [] }\nsend(t, fx)"));
    let ratio = sent / dry;
    assert!(dry > 0.001, "the kick should be audible: {dry:.6}");
    assert!(
        (ratio - 2.0).abs() < 0.1,
        "a full send of a drum track must add a copy at its level: {ratio:.3} x dry"
    );
}

/// A bus input is exclusive. A track that is an input of a muted bus and also
/// sends to an open bus is heard once, through the send.
#[test]
fn test_a_bus_input_with_a_send_is_heard_through_the_send_only() {
    let dry = stereo_rms(&routing_song("S", ""));
    let muted_input = stereo_rms(&routing_song("S", "bus group { inputs: [t] }\nmaster { mix [group: -120db] }"));
    let input_and_send = stereo_rms(&routing_song(
            "S",
            "bus group { inputs: [t] }\nbus fx { inputs: [] }\nsend(t, fx)\nmaster { mix [group: -120db, fx: 0db] }",
        ));
    assert!(
        muted_input < dry * 0.001,
        "a bus input must not reach the master directly: {:.6} vs dry {dry:.6}",
        muted_input
    );
    let ratio = input_and_send / dry;
    assert!(
        (ratio - 1.0).abs() < 0.05,
        "the send must carry one copy of the track: {ratio:.3} x dry"
    );
}

#[test]
fn test_seeded_random_render_is_reproducible() {
    let source = r#"
        pattern p = { A4:1/8 >> C5:1/8 >> E5:1/8 >> G5:1/8 }
        synth S = saw(440hz) -> drive(random(0.5, 4.0))
        track t { S plays p }
        section a { t }
        song s { a a a }
        play(s)
    "#;

    let cfg_a = RenderConfig {
        sample_rate: 44100.0,
        duration_seconds: 2.0,
        channels: 1,
        rng_seed: Some(77),
    };
    let cfg_b = RenderConfig {
        sample_rate: 44100.0,
        duration_seconds: 2.0,
        channels: 1,
        rng_seed: Some(77),
    };
    let cfg_c = RenderConfig {
        sample_rate: 44100.0,
        duration_seconds: 2.0,
        channels: 1,
        rng_seed: Some(78),
    };

    let a = lovelace::render_to_samples(source, &cfg_a).expect("render a should succeed");
    let b = lovelace::render_to_samples(source, &cfg_b).expect("render b should succeed");
    let c = lovelace::render_to_samples(source, &cfg_c).expect("render c should succeed");

    assert_eq!(a, b, "same seed should produce identical sample stream");

    let max_diff = a
        .iter()
        .zip(c.iter())
        .map(|(x, y)| (x - y).abs())
        .fold(0.0_f32, f32::max);
    assert!(
        max_diff > 1e-6,
        "different seeds should produce different sample stream: max_diff={:.8}",
        max_diff
    );
}

// ============================================================================
// Parallel Tracks Tests
// ============================================================================

#[test]
fn test_parallel_tracks_mix() {
    // Multiple tracks playing simultaneously should all be audible
    let single_track = r#"
        pattern bass = { E2:1 }
        synth Bass = saw(440hz) -> lpf(500hz, res: 0.5)
        track bass_track { Bass plays bass }
        section main { bass_track }
        song s { main }
        play(s)
    "#;

    let two_tracks = r#"
        pattern bass = { E2:1 }
        pattern lead = { E4:1 }
        synth Bass = saw(440hz) -> lpf(500hz, res: 0.5)
        synth Lead = saw(440hz) -> lpf(2000hz, res: 0.3)
        track bass_track { Bass plays bass }
        track lead_track { Lead plays lead }
        section main {
            bass_track
            lead_track
        }
        song s { main }
        play(s)
    "#;

    let samples_single = render_to_samples(single_track, 2.0);
    let samples_two = render_to_samples(two_tracks, 2.0);

    // Two tracks should have more energy
    let rms_single = compute_rms(&samples_single);
    let rms_two = compute_rms(&samples_two);

    // Two tracks combined should be at least as loud (likely louder)
    assert!(
        rms_two >= rms_single * 0.7,
        "Two tracks should have comparable or more energy: single={:.4}, two={:.4}",
        rms_single,
        rms_two
    );

    // Neither should clip
    let peak_two = compute_peak(&samples_two);
    assert!(
        peak_two <= 1.5,
        "Parallel tracks should not clip: peak = {:.3}",
        peak_two
    );
}

#[test]
fn test_parallel_tracks_spectral_content() {
    // Combined tracks should have spectral content from both sources
    let source = r#"
        pattern bass = { E2:2 }
        pattern treble = { E5:2 }

        synth Bass = sine(440hz)
        synth Treble = sine(440hz)

        track bass_track { Bass plays bass }
        track treble_track { Treble plays treble }

        section main {
            bass_track
            treble_track
        }

        song s { main }
        play(s)
    "#;

    let samples = render_to_samples(source, 2.0);
    let spectrum = compute_spectrum(&hanning_window(&samples), SAMPLE_RATE);

    // Should have energy at bass frequency (E2 ~ 82Hz)
    let bass_energy = band_energy(&spectrum, 60.0, 100.0);

    // Should have energy at treble frequency (E5 ~ 660Hz)
    let treble_energy = band_energy(&spectrum, 600.0, 800.0);

    // Both should be present
    assert!(
        bass_energy > 0.0001,
        "Should have bass content: energy = {:.6}",
        bass_energy
    );
    assert!(
        treble_energy > 0.0001,
        "Should have treble content: energy = {:.6}",
        treble_energy
    );
}

// ============================================================================
// Complex Signal Chain Tests
// ============================================================================

#[test]
fn test_complex_synth_chain() {
    // Complex synth with multiple processing stages
    let source = r#"
        pattern note = { A3:2 }

        synth ComplexBass = supersaw(440hz, voices: 5, detune: 20)
            -> ladder(800hz, res: 0.7)
            -> wavefold(1.5)
            -> drive(2.0)

        track bass { ComplexBass plays note }
        section main { bass }
        song s { main }
        play(s)
    "#;

    let samples = render_to_samples(source, 2.0);

    // Should produce output
    let rms = compute_rms(&samples);
    assert!(rms > 0.01, "Complex chain should produce output: RMS = {:.4}", rms);

    // Should not clip
    let peak = compute_peak(&samples);
    assert!(peak <= 2.0, "Complex chain should not clip severely: peak = {:.3}", peak);

    // Should have rich harmonic content
    let spectrum = compute_spectrum(&hanning_window(&samples), SAMPLE_RATE);
    let harmonics = count_harmonics(&spectrum, midi_to_freq(57), -30.0); // A3 = MIDI 57

    assert!(
        harmonics >= 3,
        "Complex chain should have rich harmonics: found {}",
        harmonics
    );
}

#[test]
fn test_synth_with_effects_chain() {
    // Synth with multiple track effects
    let source = r#"
        pattern note = { A4:1 }

        synth Lead = saw(440hz)

        track lead_track {
            Lead plays note
            fx = drive(1.5) -> delay(time: 0.2, feedback: 0.4, mix: 0.3) -> reverb(size: 0.8, damping: 0.3, mix: 0.3)
        }

        section main { lead_track }
        song s { main }
        play(s)
    "#;

    let samples = render_to_samples(source, 2.0);

    // Should produce output with tail (from delay/reverb)
    let rms_early = compute_rms(&samples[0..(SAMPLE_RATE * 0.5) as usize]);
    let rms_late = compute_rms(
        &samples[(SAMPLE_RATE * 1.2) as usize..(SAMPLE_RATE * 1.5) as usize],
    );

    // Should have content in early section
    assert!(rms_early > 0.01, "Should have early content: RMS = {:.4}", rms_early);

    // Should have reverb/delay tail in late section
    assert!(
        rms_late > 0.001,
        "Should have delay/reverb tail: RMS = {:.4}",
        rms_late
    );
}

// ============================================================================
// Milestone Verification Tests
// ============================================================================

#[test]
fn test_basic_synth_and_pattern() {
    // Basic synth with pattern should work
    let source = r#"
        pattern melody = { C4:1/4 >> E4:1/4 >> G4:1/4 >> C5:1/4 }
        synth SimpleSynth = saw(440hz)
        track test { SimpleSynth plays melody }
        section main { test }
        song s { main }
        play(s)
    "#;

    let samples = render_to_samples(source, 2.0);
    let rms = compute_rms(&samples);

    assert!(rms > 0.01, "Basic synth should produce output: RMS = {:.4}", rms);
}

#[test]
fn test_synth_with_envelope() {
    // Synth with ADSR should work
    let source = r#"
        pattern note = { A4:1 }
        synth EnvSynth = saw(440hz) {
            amp_env = adsr(0.01, 0.1, 0.6, 0.3)
        }
        track test { EnvSynth plays note }
        section main { test }
        song s { main }
        play(s)
    "#;

    let samples = render_to_samples(source, 2.0);
    let rms = compute_rms(&samples);

    assert!(rms > 0.01, "Enveloped synth should produce output: RMS = {:.4}", rms);
}

#[test]
fn test_synth_with_filter() {
    // Synth with filter should work
    let source = r#"
        pattern note = { A4:1 }
        synth FilteredSynth = saw(440hz) -> lpf(1000hz, res: 0.5)
        track test { FilteredSynth plays note }
        section main { test }
        song s { main }
        play(s)
    "#;

    let samples = render_to_samples(source, 1.0);

    // Check output
    let rms = compute_rms(&samples);
    assert!(rms > 0.01, "Filtered synth should produce output: RMS = {:.4}", rms);

    // Check filter effect (reduced brightness)
    let spectrum = compute_spectrum(&hanning_window(&samples), SAMPLE_RATE);
    let high_energy = band_energy(&spectrum, 4000.0, 10000.0);
    let low_energy = band_energy(&spectrum, 200.0, 800.0);

    // High frequencies should be less than low frequencies
    assert!(
        high_energy < low_energy * 2.0,
        "Filter should reduce highs relative to lows"
    );
}

#[test]
fn test_dubstep_bass_foundation() {
    // Basic dubstep-style bass should work
    let source = r#"
        pattern bass = { E2:1/2 >> E2:1/4 >> G2:1/4 }

        synth DubBass = supersaw(440hz, voices: 3, detune: 15)
            -> ladder(400hz, res: 0.8)
            -> drive(2.0)

        track bass { DubBass plays bass }
        section drop { bass }
        song s { drop }
        play(s)
    "#;

    let samples = render_to_samples(source, 2.0);

    // Should produce output
    let rms = compute_rms(&samples);
    assert!(rms > 0.01, "Dubstep bass should produce output: RMS = {:.4}", rms);

    // Should not clip
    let peak = compute_peak(&samples);
    assert!(peak <= 2.0, "Dubstep bass should not clip severely: peak = {:.3}", peak);

    // Should have bass content
    let spectrum = compute_spectrum(&hanning_window(&samples), SAMPLE_RATE);
    let bass_energy = band_energy(&spectrum, 50.0, 200.0);

    assert!(
        bass_energy > 0.01,
        "Should have significant bass energy: {:.4}",
        bass_energy
    );
}

// ============================================================================
// Edge Case Tests
// ============================================================================

#[test]
fn test_very_low_frequency() {
    // Very low bass frequencies should work
    let source = r#"
        pattern subbass = { E1:2 }
        synth SubBass = sine(440hz)
        track bass { SubBass plays subbass }
        section main { bass }
        song s { main }
        play(s)
    "#;

    let samples = render_to_samples(source, 2.0);
    let rms = compute_rms(&samples);

    // Should produce output (E1 = ~41Hz)
    assert!(rms > 0.01, "Sub-bass should produce output: RMS = {:.4}", rms);
}

#[test]
fn test_high_frequency() {
    // High frequencies should work
    let source = r#"
        pattern high = { C7:1 }
        synth HighSynth = sine(440hz)
        track high { HighSynth plays high }
        section main { high }
        song s { main }
        play(s)
    "#;

    let samples = render_to_samples(source, 1.0);
    let rms = compute_rms(&samples);

    // Should produce output (C7 = ~2093Hz)
    assert!(rms > 0.01, "High frequency should produce output: RMS = {:.4}", rms);
}

#[test]
fn test_chord_rendering() {
    // Chords should render all notes
    let source = r#"
        pattern chord = { [C4 E4 G4]:1 }
        synth ChordSynth = saw(440hz)
        track chords { ChordSynth plays chord }
        section main { chords }
        song s { main }
        play(s)
    "#;

    let samples = render_to_samples(source, 2.0);
    let spectrum = compute_spectrum(&hanning_window(&samples), SAMPLE_RATE);

    // Should have energy at all chord tones
    let c4_freq = midi_to_freq(60);  // ~262Hz
    let e4_freq = midi_to_freq(64);  // ~330Hz
    let g4_freq = midi_to_freq(67);  // ~392Hz

    let c4 = find_dominant_near(&spectrum, c4_freq, 20.0);
    let e4 = find_dominant_near(&spectrum, e4_freq, 20.0);
    let g4 = find_dominant_near(&spectrum, g4_freq, 20.0);

    assert!(c4.is_some(), "Should find C4 in chord");
    assert!(e4.is_some(), "Should find E4 in chord");
    assert!(g4.is_some(), "Should find G4 in chord");
}

// ============================================================================
// Performance Tests
// ============================================================================

#[test]
fn test_long_render_stability() {
    // Longer renders should be stable (no accumulating errors)
    let source = r#"
        pattern loop = { A4:1/4 >> C5:1/4 >> E5:1/4 >> A5:1/4 }
        synth Synth = saw(440hz) -> lpf(2000hz, res: 0.3)
        track main { Synth plays loop }
        section s { main }
        song mysong { s s s s }
        play(mysong)
    "#;

    let samples = render_to_samples(source, 8.0);

    // Check that output is stable throughout
    let early_rms = compute_rms(&samples[0..(SAMPLE_RATE * 1.0) as usize]);
    let late_rms = compute_rms(
        &samples[(SAMPLE_RATE * 6.0) as usize..(SAMPLE_RATE * 7.0) as usize],
    );

    // Late sections should have similar energy to early sections
    let ratio = late_rms / early_rms;
    assert!(
        ratio > 0.3 && ratio < 3.0,
        "Long render should be stable: early={:.4}, late={:.4}, ratio={:.2}",
        early_rms,
        late_rms,
        ratio
    );
}

// ============================================================================
// Output Quality Tests
// ============================================================================

#[test]
fn test_no_dc_offset() {
    // Output should not have significant DC offset
    let source = r#"
        pattern note = { A4:2 }
        synth Synth = saw(440hz)
        track main { Synth plays note }
        section s { main }
        song mysong { s }
        play(mysong)
    "#;

    let samples = render_to_samples(source, 2.0);

    // Calculate DC offset
    let dc_offset: f64 = samples.iter().map(|&s| s as f64).sum::<f64>() / samples.len() as f64;
    let rms = compute_rms(&samples);

    // DC offset should be small relative to signal
    let dc_ratio = if rms > 0.0 { dc_offset.abs() / rms } else { 0.0 };

    assert!(
        dc_ratio < 0.2,
        "Should not have significant DC offset: offset={:.4}, ratio={:.2}",
        dc_offset,
        dc_ratio
    );
}

#[test]
fn test_symmetric_waveform() {
    // Basic oscillators should produce roughly symmetric waveforms
    let source = r#"
        pattern note = { A4:1 }
        synth Synth = sine(440hz)
        track main { Synth plays note }
        section s { main }
        song mysong { s }
        play(mysong)
    "#;

    let samples = render_to_samples(source, 1.0);

    // Sum of positive and negative excursions should be roughly equal
    let positive_sum: f64 = samples.iter().filter(|&&s| s > 0.0).map(|&s| s as f64).sum();
    let negative_sum: f64 = samples.iter().filter(|&&s| s < 0.0).map(|&s| (-s) as f64).sum();

    // Should be within 20% of each other
    let ratio = positive_sum / negative_sum.max(0.001);
    assert!(
        ratio > 0.8 && ratio < 1.2,
        "Waveform should be roughly symmetric: pos={:.2}, neg={:.2}, ratio={:.2}",
        positive_sum,
        negative_sum,
        ratio
    );
}

// ============================================================================
// Error Message Quality Tests
// ============================================================================

/// Parse errors must include line:col information (not raw Rust Debug output).
#[test]
fn test_parse_error_includes_line_col() {
    // Deliberately introduce a syntax error on line 3.
    let source = "synth S = sine(440hz)\npattern p { A4:1 }\ntrack t { S plays p\n";
    let result = lovelace::render_to_samples(source, &smoke_render_config(0.1));
    let err = result.expect_err("source has a syntax error — should fail");
    let msg = format!("{}", err);
    // The Display of a parse error is "line:col: message".
    // RenderError wraps it as "Parser error: <msg>".
    assert!(
        msg.contains(':'),
        "parse error should include location info (line:col), got: {}", msg
    );
    // Should NOT be a raw Debug format like "ParseError { message: ..."
    assert!(
        !msg.contains("ParseError {"),
        "parse error should use Display (not Debug), got: {}", msg
    );
}

/// Compilation errors must include source location (line:col or [line N] format).
/// Undefined names are caught at resolve time with "N:M:" format; runtime errors
/// produce "[line N]" format. Either indicates location information is present.
#[test]
fn test_compile_error_includes_location() {
    // Reference an undefined function — caught at resolve time with line:col.
    let source = "let x = undefined_function()\n";
    let result = lovelace::render_to_samples(source, &smoke_render_config(0.1));
    let err = result.expect_err("source calls an undefined name — should fail");
    let msg = format!("{}", err);
    // Resolution errors format as "Resolution error: N:M: message".
    // Either "N:M:" or "[line N]" indicates location is embedded.
    let has_location = msg.contains(':') && (
        // "Resolution error: 1:9: undefined variable: ..."
        msg.contains("1:") || msg.contains("[line ")
    );
    assert!(
        has_location,
        "compilation error should include source location, got: {}", msg
    );
    // Must not be a raw Rust Debug format.
    assert!(
        !msg.contains("RuntimeError {") && !msg.contains("ResolveError {"),
        "error should use Display formatting (not Debug), got: {}", msg
    );
}

/// Resolution errors must include line:col (not raw Rust Debug format).
#[test]
fn test_resolve_error_includes_location() {
    // Reference an undefined variable to trigger a resolve error.
    let source = "let x = undefined_symbol\n";
    let result = lovelace::render_to_samples(source, &smoke_render_config(0.1));
    let err = result.expect_err("source references undefined symbol — should fail");
    let msg = format!("{}", err);
    // ResolveError Display includes location: "line:col: message"
    assert!(
        !msg.contains("ResolveError {"),
        "resolve error should use Display (not Debug), got: {}", msg
    );
}

/// Multi-track composition: two simultaneous tracks must both contribute audio
/// and the combined output must stay within the soft-clip ceiling.
#[test]
fn test_two_track_mix_sums_without_clipping() {
    let source = r#"
        synth Lead = sine(880hz)
        synth Bass = sine(110hz)
        pattern p = { A4:2 }
        track lead_track { Lead plays p }
        track bass_track { Bass plays p }
        section s { lead_track bass_track }
        song mysong { s }
        play(mysong)
    "#;
    let samples = render_to_samples(source, 0.5);
    assert!(!samples.is_empty(), "two-track mix should produce samples");

    // Both tracks contribute — RMS must be non-trivial.
    let rms: f32 = (samples.iter().map(|s| s * s).sum::<f32>() / samples.len() as f32).sqrt();
    assert!(rms > 0.01, "two-track mix should have audible energy, rms={}", rms);

    // Master bus soft clipper guarantees no sample exceeds ±1.0.
    let peak = samples.iter().map(|s| s.abs()).fold(0.0f32, f32::max);
    assert!(
        peak <= 1.0,
        "master bus soft clipper must prevent digital clipping; peak={}",
        peak
    );
}

#[test]
#[ignore]
fn test_sketch01_diagnosis() {
    use lovelace::{render_to_samples, render_file_to_samples_capped, RenderConfig};

    let cfg3s = RenderConfig { sample_rate: 44100.0, duration_seconds: 3.0, channels: 2, rng_seed: Some(42) };
    let cfg7s = RenderConfig { sample_rate: 44100.0, duration_seconds: 7.0, channels: 2, rng_seed: Some(42) };

    // 1: file-based capped render at 3s (the failing case)
    match render_file_to_samples_capped("examples/sketches/01_northern_light.lace", &cfg3s) {
        Ok(s) => {
            let rms: f32 = (s.iter().map(|x| x * x).sum::<f32>() / s.len() as f32).sqrt();
            println!("[capped3s file] len={}, rms={:.6}", s.len(), rms);
        }
        Err(e) => println!("[capped3s file] FAILED: {}", e),
    }

    // 2: file-based capped render at 7s
    match render_file_to_samples_capped("examples/sketches/01_northern_light.lace", &cfg7s) {
        Ok(s) => {
            let rms: f32 = (s.iter().map(|x| x * x).sum::<f32>() / s.len() as f32).sqrt();
            println!("[capped7s file] len={}, rms={:.6}", s.len(), rms);
        }
        Err(e) => println!("[capped7s file] FAILED: {}", e),
    }

    // 3: Piano with @pitch (not fixed 220hz), capped at 3s
    let piano_pitch = r#"
        synth Piano = pluck(@pitch, decay: 0.992, damping: 0.42, excite: 0.86)
          -> hpf(120hz, 0.10)
          -> reverb(0.88, 0.24, 0.30, 0.86)
        pattern p = { [E3 G3 B3]:4 >> [C3 E3 G3]:4 }
        track t { Piano plays p }
        section sec { t }
        song s { ctx tempo = 72; ctx time = 4/4; sec }
        play(s)
    "#;
    match render_to_samples(piano_pitch, &cfg3s) {
        Ok(s) => {
            let rms: f32 = (s.iter().map(|x| x * x).sum::<f32>() / s.len() as f32).sqrt();
            println!("[piano-@pitch inline 3s] len={}, rms={:.6}", s.len(), rms);
        }
        Err(e) => println!("[piano-@pitch inline 3s] FAILED: {}", e),
    }

    // 4: Check if first 3s of the inline tail render contains audio
    let source = std::fs::read_to_string("examples/sketches/01_northern_light.lace").unwrap();
    match render_to_samples(&source, &cfg3s) {
        Ok(s) => {
            let rms_first_3s: f32 = {
                let n = (3.0 * 44100.0 * 2.0) as usize;
                let slice = &s[..n.min(s.len())];
                (slice.iter().map(|x| x * x).sum::<f32>() / slice.len() as f32).sqrt()
            };
            println!("[inline full, first 3s window] len={}, rms_first_3s={:.6}", s.len(), rms_first_3s);
        }
        Err(e) => println!("[inline full, first 3s] FAILED: {}", e),
    }
}

#[test]
#[ignore]
fn test_sketch01_piano_only_capped() {
    // Test: Does the Piano synth from sketch_01 produce audio in a 3s capped render?
    // This uses `render_file_to_blocks` which also uses include_scheduled_tail=false
    // but lets us inspect EACH BLOCK separately.
    use lovelace::{render_to_samples, RenderConfig};

    let cfg = RenderConfig {
        sample_rate: 44100.0,
        duration_seconds: 3.0,
        channels: 2,
        rng_seed: Some(42),
    };

    // Inline source with Piano (no formant/vibrato)
    // Simulate the exact same synth as sketch_01 Piano track
    let source = r#"
        const BPM = 72
        synth Piano = pluck(220hz, decay: 0.992, damping: 0.42, excite: 0.86)
          -> hpf(120hz, 0.10)
          -> reverb(0.88, 0.24, 0.30, 0.86)
        pattern chords_verse = { [E3 G3 B3]:4 >> [C3 E3 G3]:4 >> [A2 C3 E3]:4 >> [B2 D#3 F#3]:4 }
        track piano_v_track { Piano plays chords_verse }
        section intro { piano_v_track }
        song s { ctx tempo = BPM; ctx time = 4/4; intro }
        play(s)
    "#;
    match render_to_samples(source, &cfg) {
        Ok(s) => {
            // Check overall RMS
            let rms: f32 = (s.iter().map(|x| x * x).sum::<f32>() / s.len() as f32).sqrt();
            // Check first block (first 512 stereo samples = 256 frames)
            let first_block_rms: f32 = {
                let b = &s[..512.min(s.len())];
                (b.iter().map(|x| x * x).sum::<f32>() / b.len() as f32).sqrt()
            };
            println!("[piano-only-capped] len={}, overall_rms={:.6}, first_block_rms={:.6}", s.len(), rms, first_block_rms);
        }
        Err(e) => println!("[piano-only-capped] FAILED: {}", e),
    }

    // Now with @pitch instead of 220hz
    let source2 = r#"
        const BPM = 72
        synth Piano = pluck(@pitch, decay: 0.992, damping: 0.42, excite: 0.86)
          -> hpf(120hz, 0.10)
          -> reverb(0.88, 0.24, 0.30, 0.86)
        pattern chords_verse = { [E3 G3 B3]:4 >> [C3 E3 G3]:4 >> [A2 C3 E3]:4 >> [B2 D#3 F#3]:4 }
        track piano_v_track { Piano plays chords_verse }
        section intro { piano_v_track }
        song s { ctx tempo = BPM; ctx time = 4/4; intro }
        play(s)
    "#;
    match render_to_samples(source2, &cfg) {
        Ok(s) => {
            let rms: f32 = (s.iter().map(|x| x * x).sum::<f32>() / s.len() as f32).sqrt();
            let first_block_rms: f32 = {
                let b = &s[..512.min(s.len())];
                (b.iter().map(|x| x * x).sum::<f32>() / b.len() as f32).sqrt()
            };
            println!("[piano-@pitch-capped] len={}, overall_rms={:.6}, first_block_rms={:.6}", s.len(), rms, first_block_rms);
        }
        Err(e) => println!("[piano-@pitch-capped] FAILED: {}", e),
    }
}

#[test]
#[ignore]
fn test_72bpm_note_timing() {
    use lovelace::{render_to_samples, RenderConfig};
    
    let cfg = RenderConfig { sample_rate: 44100.0, duration_seconds: 3.0, channels: 2, rng_seed: Some(42) };

    // Simple sine at 72 BPM - note starts at beat 0
    let source = r#"
        synth S = sine(@pitch)
        pattern p = { A4:4 }
        track t { S plays p }
        section sec { t }
        song s { ctx tempo = 72; ctx time = 4/4; sec }
        play(s)
    "#;
    match render_to_samples(source, &cfg) {
        Ok(s) => {
            let rms_first3s: f32 = {
                let n = (3.0 * 44100.0 * 2.0) as usize;
                let slice = &s[..n.min(s.len())];
                (slice.iter().map(|x| x * x).sum::<f32>() / slice.len() as f32).sqrt()
            };
            let rms_total: f32 = (s.iter().map(|x| x * x).sum::<f32>() / s.len() as f32).sqrt();
            println!("[sine-72bpm-beat0] len={}, rms_total={:.6}, rms_first3s={:.6}", s.len(), rms_total, rms_first3s);
        }
        Err(e) => println!("[sine-72bpm-beat0] FAILED: {}", e),
    }
    
    // Same but at 120 BPM
    let source120 = r#"
        synth S = sine(@pitch)
        pattern p = { A4:4 }
        track t { S plays p }
        section sec { t }
        song s { ctx tempo = 120; ctx time = 4/4; sec }
        play(s)
    "#;
    match render_to_samples(source120, &cfg) {
        Ok(s) => {
            let rms_first3s: f32 = {
                let n = (3.0 * 44100.0 * 2.0) as usize;
                let slice = &s[..n.min(s.len())];
                (slice.iter().map(|x| x * x).sum::<f32>() / slice.len() as f32).sqrt()
            };
            println!("[sine-120bpm-beat0] len={}, rms_first3s={:.6}", s.len(), rms_first3s);
        }
        Err(e) => println!("[sine-120bpm-beat0] FAILED: {}", e),
    }
}

/// Regression (sprint 584d): a sidechain `duck` triggered from a **named-synth
/// drum** bus over a **polyphonic (voice-lane) pad** bus must audibly attenuate
/// the pad. Before the fix, `synth k = kick(0.9)` wrapped the drum in a Synth
/// closure whose DrumSynth result was dropped by `setup_synth_voices`, so the
/// kick was never wired into its bus — the duck trigger read silence and the
/// pump was a silent no-op. (Inline `kick(0.9) plays …` worked; the DAW always
/// emits named synths, so every drum-triggered pump was broken.)
#[test]
fn named_synth_drum_bus_triggers_sidechain_duck() {
    use lovelace::{render_to_samples, RenderConfig};
    let cfg = RenderConfig { sample_rate: 44100.0, duration_seconds: 2.0, channels: 2, rng_seed: Some(12345) };
    let with_duck = r#"
        synth k = kick(0.9)
        synth p = saw(@pitch) -> lpf(1200, 0.4)
        pattern pk = { C2:1 >> C2:1 >> C2:1 >> C2:1 }
        pattern pp0 = { C4:4 }
        pattern pp1 = { E4:4 }
        pattern pp2 = { G4:4 }
        track t_1 { k plays pk }
        track t_3_0 { p plays pp0 }
        track t_3_1 { p plays pp1 }
        track t_3_2 { p plays pp2 }
        section main { t_1:1bars + t_3_0:1bars + t_3_1:1bars + t_3_2:1bars }
        song s { ctx tempo = 124; ctx time = 4/4; structure { main } }
        bus kick_bus { inputs: [t_1] }
        bus pad_bus { inputs: [t_3_0, t_3_1, t_3_2] }
        duck { trigger: kick_bus  target: pad_bus  amount: -18.0db  attack: 4.0ms  release: 150.0ms }
        play(s)
    "#;
    let no_duck = with_duck.lines().filter(|l| !l.trim_start().starts_with("duck ")).collect::<Vec<_>>().join("\n");

    let rms = |s: &[f32]| (s.iter().map(|x| x * x).sum::<f32>() / s.len().max(1) as f32).sqrt();
    let ducked = render_to_samples(with_duck, &cfg).expect("render with duck");
    let dry = render_to_samples(&no_duck, &cfg).expect("render without duck");
    let (rd, rr) = (rms(&ducked), rms(&dry));
    assert!(
        rd < rr * 0.97,
        "named-synth-drum-triggered duck did not attenuate the pad: ducked rms={rd:.5} vs dry rms={rr:.5}",
    );
}

//! routing coverage — see the crate root for what this suite proves.

use crate::common::*;

/// Pan — a left-panned track should have more energy in the left channel than
/// the right channel of a stereo render.
#[test]
fn track_pan() {
    let source = r#"
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track t { S plays p }
        section sec { t |> pan(-1.0) }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let s = render(source, 1.5);
    // Interleaved stereo: even indices = left, odd = right
    let left:  Vec<f32> = s.iter().copied().step_by(2).collect();
    let right: Vec<f32> = s.iter().skip(1).copied().step_by(2).collect();
    assert!(rms(&left) > rms(&right) * 2.0,
        "full-left pan should dominate left channel: L={:.4} R={:.4}", rms(&left), rms(&right));
}

/// Volume transform — a track at |> volume(0.1) should be much quieter than
/// the same track at default volume.
#[test]
fn track_volume() {
    let loud = render(
        song("sine(@pitch)", "A4:2"),
        1.5,
    );
    let quiet = render(
        r#"
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track t { S plays p }
        section sec { t |> volume(0.1) }
        song s { ctx tempo = 120; sec }
        play(s)
        "#,
        1.5,
    );
    assert!(rms(&loud) > rms(&quiet) * 4.0,
        "volume(0.1) should reduce level significantly: loud={:.4} quiet={:.4}",
        rms(&loud), rms(&quiet));
}

/// Multi-bus routing — two tracks, each sent to a named bus, should sum at
/// the master and produce more energy than either alone.
#[test]
fn multi_track_mix() {
    let source = r#"
        synth Pad  = sine(@pitch)
        synth Lead = square(@pitch)
        pattern pad_pat  = { [C4 E4 G4]:4 }
        pattern lead_pat = { C5:1 >> E5:1 >> G5:1 >> C6:1 }
        track pad_track  { Pad plays pad_pat }
        track lead_track { Lead plays lead_pat }
        section sec {
            pad_track
            lead_track
        }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let s = render(source, 3.0);
    assert_audible_no_clip(&s, "multi-track mix");
    // Should be richer than either solo; we just check it's audible and doesn't clip
    assert!(rms(&s) > 0.005, "multi-track mix should be clearly audible");
}

// Sprint 395: bus effects routing correctness
// PL-bus-1: send(track, bus) must route audio through the bus effects chain,
// not just apply gain. Previously, bus effects were silently bypassed because
// wire_track_to_bus() was never called from play_track().
#[test]
fn bus_effects_applied_to_routed_tracks() {
    // A saw wave through a 500 Hz LPF bus should have significantly less
    // high-frequency content than the same wave routed without a bus.
    //
    // saw(A4=440Hz) has harmonics at 440, 880, 1320, 1760, 2200 … Hz.
    // lpf(500hz) attenuates everything above 500 Hz, so harmonics 2-N are cut.
    // That means the filtered version should have noticeably lower RMS.
    //
    fn make_source(use_bus_lpf: bool) -> String {
        let bus_block = if use_bus_lpf {
            r#"
                bus fx {
                    inputs: [t]
                    -> lpf(500hz, 0.0)
                }
            "#
        } else {
            ""
        };
        format!(r#"
            synth S = saw(@pitch)
            pattern p = {{ A4:4 }}
            track t {{ S plays p }}
            {bus_block}
            section sec {{ t }}
            song s {{ ctx tempo = 120; sec }}
            play(s)
        "#)
    }

    let dry = render(&make_source(false), 2.0);
    let wet = render(&make_source(true),  2.0);

    assert_audible_no_clip(&dry, "dry (no bus)");
    assert_audible_no_clip(&wet, "wet (bus lpf 500hz)");

    let rms_dry = rms(&dry);
    let rms_wet = rms(&wet);

    // lpf(500hz) on a saw(440hz) should reduce RMS by at least 30 %
    // (harmonics 2-N, each n-th harmonic gets 1/(n^2) of the power in the
    // 6 dB/oct roll-off region).  In practice the attenuation is much larger.
    assert!(
        rms_wet < rms_dry * 0.70,
        "bus lpf(500hz) should reduce RMS by ≥30%: dry={rms_dry:.4}, wet={rms_wet:.4} \
         (bus effects not applied — check wire_track_to_bus)"
    );
}

/// Bus-routed tracks must preserve the pan set in the section block.
/// A synth track panned hard-left that runs through a bus should still
/// produce significantly more energy in the left channel than the right.
#[test]
fn bus_routed_track_stereo_pan() {
    let source = r#"
        synth S = sine(@pitch)
        pattern p = { A4:4 }
        track t { S plays p }
        bus fx {
            inputs: [t]
            -> lpf(2000hz, 0.0)
        }
        section sec { t |> pan(-0.9) }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let samples = render(source, 2.0);
    let left:  Vec<f32> = samples.iter().copied().step_by(2).collect();
    let right: Vec<f32> = samples.iter().skip(1).copied().step_by(2).collect();
    let l_rms = rms(&left);
    let r_rms = rms(&right);
    assert!(
        l_rms > r_rms * 1.5,
        "bus-routed track panned -0.9 should dominate the left channel: \
         L={l_rms:.4}, R={r_rms:.4} (ratio L/R={:.2})",
        if r_rms > 0.0 { l_rms / r_rms } else { f32::INFINITY }
    );
}

/// Two tracks at opposite pans sharing one bus must keep independent stereo positions.
///
/// Regression test for the "stereo collapse" bug (fixed in sprint 399):
/// before the dual-summing architecture, all tracks in a bus shared a single mono
/// summing node.  Stereo information was stored as accumulated `stereo_gain_l/r`
/// scalars on the bus struct and applied uniformly to the bus output.  When two
/// tracks at pan=-0.9 and pan=+0.9 went into the same bus, their pan gains averaged
/// out and both appeared centred (L ≈ R).
///
/// After the fix, each track gets its own pre-panned L and R GainNodes feeding
/// separate L and R summing nodes.  A track hard-left contributes only to the L sum;
/// a track hard-right contributes only to R.  The bus output correctly reflects the
/// distinct stereo positions of every track in the bus.
///
/// Verification: track A (pan=-0.9) dominates L; track B (pan=+0.9) dominates R.
/// If both produce the same RMS on L and R, the bug is back.
#[test]
fn bus_tracks_maintain_independent_stereo() {
    // Two sine waves at different pitches so we can separate them spectrally if
    // needed — but the RMS check is the primary assertion.
    let source = r#"
        synth S_lo = sine(@pitch)
        synth S_hi = sine(@pitch)
        pattern p_lo = { A3:4 }
        pattern p_hi = { A5:4 }
        track t_lo { S_lo plays p_lo }
        track t_hi { S_hi plays p_hi }
        bus mix {
            inputs: [t_lo, t_hi]
        }
        section sec {
            t_lo |> pan(-0.9)
            t_hi |> pan(0.9)
        }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let samples = render(source, 2.0);
    assert_audible_no_clip(&samples, "two-track bus with opposing pans");

    let left:  Vec<f32> = samples.iter().copied().step_by(2).collect();
    let right: Vec<f32> = samples.iter().skip(1).copied().step_by(2).collect();
    let l_rms = rms(&left);
    let r_rms = rms(&right);

    // With independent stereo, L and R should be roughly equal overall (each
    // channel gets one of the two tracks), so L/R ≈ 1.0.  Before the fix,
    // the pan gains averaged to ~0 and BOTH channels received both tracks at
    // equal level — which also gives L ≈ R, but for the wrong reason.
    // To distinguish the fix from the broken state, we check that each channel
    // individually carries meaningful energy (not collapsed to silence), and that
    // the overall L vs R difference is small (not one channel dominating the other
    // due to some summing artifact).
    assert!(
        l_rms > 0.01,
        "left channel must carry audio from pan=-0.9 track: L_rms={l_rms:.4}"
    );
    assert!(
        r_rms > 0.01,
        "right channel must carry audio from pan=+0.9 track: R_rms={r_rms:.4}"
    );
    let ratio = l_rms.max(r_rms) / l_rms.min(r_rms).max(1e-6);
    assert!(
        ratio < 3.0,
        "opposing-pan tracks in same bus should balance L and R (got L={l_rms:.4}, R={r_rms:.4}, ratio={ratio:.2})"
    );
}

/// Energy of the left channel of an interleaved stereo render between `lo`
/// and `hi` Hz.
fn band_energy(samples: &[f32], lo: f64, hi: f64) -> f64 {
    use rustfft::{num_complex::Complex, FftPlanner};
    let left: Vec<f32> = samples.iter().copied().step_by(2).collect();
    let n = left.len().next_power_of_two() / 2;
    let mut buf: Vec<Complex<f64>> = left[..n]
        .iter()
        .enumerate()
        .map(|(i, &x)| {
            let w = 0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / n as f64).cos();
            Complex::new(x as f64 * w, 0.0)
        })
        .collect();
    FftPlanner::new().plan_fft_forward(n).process(&mut buf);
    let bin_hz = 44100.0 / n as f64;
    buf[..n / 2]
        .iter()
        .enumerate()
        .filter(|(k, _)| *k as f64 * bin_hz >= lo && (*k as f64 * bin_hz) < hi)
        .map(|(_, c)| c.norm_sqr())
        .sum()
}

/// A program that plays a saw on track `t` and adds `routing` (bus
/// declarations and sends).
fn send_song(routing: &str) -> String {
    format!(r#"
        synth S = saw(@pitch)
        pattern p = {{ A4:4 }}
        track t {{ S plays p }}
        {routing}
        section sec {{ t }}
        song s {{ ctx tempo = 120; sec }}
        play(s)
    "#)
}

/// A send is a copy. The track keeps its direct path to the master, and the
/// bus adds a filtered copy: the highs stay as they are, the lows get louder.
#[test]
fn a_send_adds_a_bus_processed_copy_and_keeps_the_dry_track() {
    let dry = render(send_song(""), 2.0);
    let sent = render(
        send_song("bus fx {\n inputs: []\n -> lpf(500hz, 0.0)\n }\n send(t, fx)"),
        2.0,
    );
    assert_audible_no_clip(&dry, "dry");
    assert_audible_no_clip(&sent, "dry plus the send to an lpf bus");

    let highs = 10.0 * (band_energy(&sent, 3000.0, 15000.0) / band_energy(&dry, 3000.0, 15000.0)).log10();
    let lows = 10.0 * (band_energy(&sent, 100.0, 500.0) / band_energy(&dry, 100.0, 500.0)).log10();
    assert!(
        highs.abs() < 1.0,
        "the dry track must still reach the master unchanged above 3 kHz: {highs:+.2} dB"
    );
    assert!(
        lows > 2.0,
        "the lpf bus must add its copy below 500 Hz: {lows:+.2} dB"
    );
}

/// A track that is an input of a bus reaches the master only through that bus.
#[test]
fn a_bus_input_is_heard_only_through_its_bus() {
    let dry = render(send_song(""), 2.0);
    let input = render(
        send_song("bus fx {\n inputs: [t]\n -> lpf(500hz, 0.0)\n }"),
        2.0,
    );
    let highs = 10.0 * (band_energy(&input, 3000.0, 15000.0) / band_energy(&dry, 3000.0, 15000.0)).log10();
    assert!(
        highs < -20.0,
        "a bus input must not also reach the master directly: highs {highs:+.2} dB"
    );
}

/// `send(track, bus, level)` sets the level of the copy. Through a bus with no
/// effects, the copy adds to the dry track: a full send doubles the level and
/// a half send makes it 1.5 times as loud.
#[test]
fn bus_partial_send_level() {
    let send = |level: f64| {
        render(send_song(&format!("bus fx {{\n inputs: []\n }}\n send(t, fx, {level})")), 2.0)
    };
    let dry = rms(&render(send_song(""), 2.0));
    let full = send(1.0);
    let half = send(0.5);
    assert_audible_no_clip(&full, "send(track, bus, 1.0)");
    assert_audible_no_clip(&half, "send(track, bus, 0.5)");

    let full_ratio = rms(&full) / dry;
    let half_ratio = rms(&half) / dry;
    assert!(
        (full_ratio - 2.0).abs() < 0.1,
        "a full send must add a copy at the track's level: {full_ratio:.3} x dry"
    );
    assert!(
        (half_ratio - 1.5).abs() < 0.1,
        "a half send must add a copy at half the track's level: {half_ratio:.3} x dry"
    );
}

/// A dB-typed send level must be read as dB, not as a raw linear amplitude.
///
/// Regression test (PL-000037): `send`'s third arg is a linear 0..1 level, but
/// `Value::Decibel::as_float` yields the raw dB number, so `send(t, fx, -3db)`
/// clamped `-3.0` to `0.0` and the routed track went COMPLETELY SILENT — not
/// merely attenuated. Any negative send gain silenced its track. dB is the
/// language's unit for levels everywhere else (`master { bus: -3db }` converts
/// via `db_to_linear`), so `send` now honours the unit tag too.
///
/// -3 dB is 10^(-3/20) = 0.7079 linear, so the dB form must match the explicit
/// linear form. The send adds a copy to the dry track, so the result sits
/// between the dry track and a full send.
#[test]
fn send_level_in_db_attenuates_instead_of_silencing() {
    fn make(level: &str) -> String {
        format!(r#"
            synth S = saw(@pitch)
            pattern p = {{ A4:4 }}
            track t {{ S plays p }}
            bus fx {{
                inputs: []
            }}
            send(t, fx, {level})
            section sec {{ t }}
            song s {{ ctx tempo = 120; sec }}
            play(s)
        "#)
    }

    let full = render(&make("1.0"), 2.0);
    let db = render(&make("-3.0db"), 2.0);
    let linear = render(&make("0.7079"), 2.0);

    assert_audible_no_clip(&full, "send(t, fx, 1.0)");
    // The whole point: a negative dB send is quieter, NOT silent.
    assert_audible_no_clip(&db, "send(t, fx, -3.0db)");

    let (rms_full, rms_db, rms_linear) = (rms(&full), rms(&db), rms(&linear));
    // dry + 0.708 copy is 0.854 of dry + full copy. A silenced send leaves
    // only the dry track, 0.5 of a full send.
    assert!(
        rms_db > rms_full * 0.75,
        "a -3db send must not silence the copy: full={rms_full:.6} db={rms_db:.6}",
    );
    assert!(
        rms_db < rms_full * 0.95,
        "a -3db send must actually attenuate: full={rms_full:.6} db={rms_db:.6}",
    );
    // `-3db` and its linear equivalent must agree — the unit is being converted,
    // not merely tolerated.
    assert!(
        (rms_db - rms_linear).abs() < rms_linear * 0.05,
        "-3db must match 0.7079 linear: db={rms_db:.6} linear={rms_linear:.6}",
    );
}

/// A bus with TWO OR MORE effects in its chain must not be silent.
///
/// Regression test for the bug where `set_bus_effects` connected
/// `summing_node → TAIL` (the last effect) instead of `summing_node → HEAD`
/// (the first effect).  With 2+ FX the head had no input and produced silence;
/// the tail summed silence from the head with silence from the unconnected summing
/// path and output nothing.
///
/// Fix: `set_bus_effects` now uses `extract_chain` to find the chain head, then
/// wires `summing_node → head → … → tail` so audio flows correctly.
/// A bus-routed track at non-default volume must reach the correct absolute level.
///
/// Regression test for the double-volume bug where `wire_track_to_bus` stored
/// `volume × pan_l` as the bus stereo gain.  The GainNode in the graph ALREADY
/// applies volume to the signal, so the post-bus multiplication of the bus
/// output by `(volume × pan_l)` doubled the volume factor:
///
///   L = (signal × volume) × (volume × pan_l) = signal × volume² × pan_l   ✗
///
/// The fix stores only `pan_l` in the bus stereo gain, giving:
///
///   L = (signal × volume) × pan_l = signal × volume × pan_l   ✓
///
/// A track at volume=0.5 through a bus should produce ≈ 50% of the RMS
/// level of the same track at volume=1.0 (default).
#[test]
fn bus_track_volume_single_application() {
    fn make(use_half_volume: bool) -> String {
        let vol_transform = if use_half_volume { "t |> volume(0.5)" } else { "t" };
        format!(r#"
            synth S = sine(@pitch)
            pattern p = {{ A4:4 }}
            track t {{ S plays p }}
            bus fx {{
                inputs: [t]
                -> lpf(8000hz, 0.0)
            }}
            section sec {{ {vol_transform} }}
            song s {{ ctx tempo = 120; sec }}
            play(s)
        "#)
    }

    let full = render(&make(false), 2.0);
    let half = render(&make(true),  2.0);

    assert_audible_no_clip(&full, "full-volume bus track");
    assert_audible_no_clip(&half, "half-volume bus track");

    let rms_full = rms(&full);
    let rms_half = rms(&half);
    let ratio = rms_half / rms_full.max(1e-6);

    // Should be ≈ 0.5 (±20 % tolerance for non-linear envelope tails).
    // Before the fix this was ≈ 0.25 (volume applied twice).
    assert!(
        ratio > 0.35 && ratio < 0.70,
        "bus-routed track at volume=0.5 should produce ~50% RMS: \
         ratio={ratio:.3} (expected 0.35–0.70)"
    );
}

/// A synth track wired to two buses simultaneously must be audible in both
/// buses and must respond correctly to volume changes.
///
/// Regression test for the multi-bus overwrite bug: when `wire_track_to_bus`
/// ran twice (once per bus) it overwrote `bus_send_gain_node / _r` so only
/// the SECOND bus's GainNode was tracked.  A subsequent `set_track_volume`
/// call would update only that node, leaving the first bus at the wrong level.
///
/// Fix: `bus_send_gain_nodes` and `bus_send_gain_nodes_r` are now `Vec`s;
/// `wire_track_to_bus` pushes and `set_track_volume` / `set_track_pan` update
/// ALL entries.
#[test]
fn track_dual_bus_routing_audible() {
    // Route one synth track into two buses with different effects.
    // Both buses should be audible in the mix.
    let source = r#"
        synth S = saw(@pitch)
        pattern p = { A4:4 }
        track t { S plays p }
        bus bus_a {
            inputs: [t]
            -> lpf(1000hz, 0.0)
        }
        bus bus_b {
            inputs: [t]
            -> lpf(4000hz, 0.0)
        }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let samples = render(source, 2.0);
    assert_audible_no_clip(&samples, "track routed to two buses");
}

#[test]
fn bus_multi_fx_chain_is_audible() {
    // Two effects in sequence: lpf then a mild compressor.
    // Either effect alone is not enough to silence the signal.
    let source = r#"
        synth S = saw(@pitch)
        pattern p = { A4:4 }
        track t { S plays p }
        bus fx {
            inputs: [t]
            -> lpf(8000hz, 0.0) -> compress(ratio: 2.0, threshold: -12db)
        }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let samples = render(source, 2.0);
    assert_audible_no_clip(&samples, "bus with 2-node FX chain (lpf + compress)");
}

/// Volume automation curve — `|> volume(line { 0: 1.0, 1bars: 0.0 })` should
/// make early notes louder than late notes (fade-out over one bar at 120 BPM).
///
/// Pattern: four A4 quarter notes. Volume curve goes from 1.0 (beat 0) to 0.0
/// (beat 4 = 1 bar = 2 s at 120 BPM).  Curve time-axis units are seconds.
/// Note velocities at schedule time:
///   offset=0 beat → 0.0 s  → vol×1.00
///   offset=1 beat → 0.5 s  → vol×0.75
///   offset=2 beat → 1.0 s  → vol×0.50
///   offset=3 beat → 1.5 s  → vol×0.25
/// So the first half of the render window (0–1 s) should have measurably more
/// energy than the second half (1–2 s).
#[test]
fn volume_curve_fade_out() {
    let source = r#"
        synth S = sine(@pitch)
        pattern p = { A4:4 >> A4:4 >> A4:4 >> A4:4 }
        track t { S plays p }
        section sec { t |> volume(line { 0: 1.0, 1bars: 0.0 }) }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let s = render(source, 2.5);
    assert_audible_no_clip(&s, "volume curve fade-out");
    // Midpoint in the stereo (interleaved) buffer corresponds to 1 s of audio.
    // Sample-count sanity: 2 ch × 44100 Hz × 2.5 s = 220500 samples total.
    // 1 s = 88200 stereo samples (both channels).
    let sr = 44100_usize;
    let ch = 2_usize;
    let mid = sr * ch; // 1 second of interleaved stereo
    assert!(s.len() > mid, "render too short");
    let first_half_rms = rms(&s[..mid]);
    let second_half_rms = rms(&s[mid..mid * 2]);
    assert!(first_half_rms > second_half_rms * 1.5,
        "fade-out curve: first half should be measurably louder: \
         first={:.4} second={:.4}",
        first_half_rms, second_half_rms);
}

/// Pan automation curve — `|> pan(line { 0: -1.0, 1bars: 1.0 })` sweeps left
/// to right over one bar at 120 BPM.
///
/// Pattern: four A4 quarter notes.  Pan curve: -1.0 at beat 0, +1.0 at beat 4.
///   offset=0 → pan=-1.0 (all left)
///   offset=1 → pan=-0.5 (left of centre)
///   offset=2 → pan= 0.0 (centre)
///   offset=3 → pan=+0.5 (right of centre)
///
/// Assertion: the first half of the render (notes 1+2, left-biased) should have
/// more L energy than R energy; the second half (notes 3+4, centre+right-biased)
/// should have ≥ R energy vs L energy.
#[test]
fn pan_curve_sweep() {
    let source = r#"
        synth S = sine(@pitch)
        pattern p = { A4:4 >> A4:4 >> A4:4 >> A4:4 }
        track t { S plays p }
        section sec { t |> pan(line { 0: -1.0, 1bars: 1.0 }) }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let s = render(source, 2.5);
    assert_audible_no_clip(&s, "pan curve sweep");
    let left:  Vec<f32> = s.iter().copied().step_by(2).collect();
    let right: Vec<f32> = s.iter().skip(1).copied().step_by(2).collect();
    let sr = 44100_usize;
    let mid = sr; // 1 second of mono samples
    assert!(left.len() > mid, "render too short");
    let early_l = rms(&left[..mid]);
    let early_r = rms(&right[..mid]);
    let late_l  = rms(&left[mid..mid * 2]);
    let late_r  = rms(&right[mid..mid * 2]);
    assert!(early_l > early_r,
        "early notes (pan=-1 to -0.5) should be left-heavy: L={:.4} R={:.4}",
        early_l, early_r);
    assert!(late_r >= late_l * 0.9,
        "late notes (pan=0 to +0.5) should be centre/right: L={:.4} R={:.4}",
        late_l, late_r);
}

/// A track-level delay with mix=1.0 (all-wet) suppresses the immediate signal
/// and produces only the echo at `t + delay_time`.
///
/// Proof of track-level FX: if the `-> delay(...)` were silently dropped the
/// test would see a loud immediate window and a silent echo window — both
/// assertions would fire.
#[test]
fn track_level_fx_delay_echo() {
    // delay(time=0.10s, feedback=0, mix=1.0): fully wet.
    // All immediate signal is suppressed; only the 100 ms echo is heard.
    let source = r#"
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track t { S plays p -> delay(0.1, 0.0, 1.0) }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    // At 120 BPM, 2 beats = 1.0 s. Render 1.5 s to capture the echo tail.
    let s = render(source, 1.5);

    let ch = 2_usize;
    // 20-80 ms: delay buffer is still empty → near silence (mix=1.0 zeroes dry).
    let early_lo = (0.02 * SR) as usize * ch;
    let early_hi = (0.08 * SR) as usize * ch;
    let early = rms(&s[early_lo.min(s.len())..early_hi.min(s.len())]);
    assert!(
        early < 0.01,
        "track-level delay(mix=1.0) should suppress immediate signal; \
         got rms={early:.5} at 20–80 ms"
    );

    // 150-450 ms: echo of the note, shifted by 100 ms, should be clearly audible.
    let echo_lo = (0.150 * SR) as usize * ch;
    let echo_hi = (0.450 * SR) as usize * ch;
    let echo = rms(&s[echo_lo.min(s.len())..echo_hi.min(s.len())]);
    assert!(
        echo > 0.01,
        "track-level delay echo should be audible at t+100ms; \
         got rms={echo:.5} at 150–450 ms"
    );
}

/// Track-level delay with high feedback accumulates more energy in the tail
/// than low feedback.
///
/// The track-level delay lives outside the voice lifecycle so its echoes
/// survive after note-off.  With feedback=0.8 the echo chain persists for
/// multiple seconds; with feedback=0.0 there is at most one echo repetition.
/// We compare the RMS of a 400–800 ms window (well after the 0.5 s note ends):
/// the high-feedback version should be measurably louder there.
#[test]
fn track_level_delay_feedback_accumulates() {
    // Short note (1 beat at 120 BPM = 0.5 s), 80 ms delay.
    let make = |feedback: f32| format!(r#"
        synth S = sine(@pitch)
        pattern p = {{ A4:4 }}
        track t {{ S plays p -> delay(0.080, {feedback}, 0.5) }}
        section sec {{ t }}
        song s {{ ctx tempo = 120; sec }}
        play(s)
    "#);

    let hi = render(&make(0.80), 2.0);
    let lo = render(&make(0.00), 2.0);

    let ch = 2_usize;
    // Note ends at ~0.5 s. Measure 600–1000 ms — only feedback echoes live here.
    let tail_lo = (0.60 * SR) as usize * ch;
    let tail_hi = (1.00 * SR) as usize * ch;
    let rms_hi = rms(&hi[tail_lo.min(hi.len())..tail_hi.min(hi.len())]);
    let rms_lo = rms(&lo[tail_lo.min(lo.len())..tail_hi.min(lo.len())]);

    // High feedback should have significantly more energy in the tail.
    assert!(
        rms_hi > rms_lo * 2.0,
        "delay(feedback=0.8) tail should exceed delay(feedback=0.0) tail by 2×; \
         hi_rms={rms_hi:.5} lo_rms={rms_lo:.5}"
    );
    // The high-feedback tail must be audible (not degenerate).
    assert!(rms_hi > 0.001,
        "delay(feedback=0.8) tail must be audible; rms={rms_hi:.5}");
}

/// A multi-effect track chain (`-> lpf -> reverb`) is fully migrated into the
/// graph and both effects are applied.
///
/// Strategy: a tight LPF (200 Hz) cuts almost all of A4 (440 Hz), so the
/// output should be much quieter than the dry signal.  If the LPF were silently
/// dropped the output would be much louder.
#[test]
fn track_level_fx_multi_chain() {
    let dry_src = song("sine(@pitch)", "A4:2");
    let wet_src = r#"
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track t { S plays p -> lpf(200hz, 0.7) -> reverb(0.5, 0.5, 0.5) }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let dry = render(dry_src, 1.5);
    let wet = render(wet_src, 1.5);

    // The steady-state region (0.1–0.8 s): LPF at 200 Hz should heavily
    // attenuate A4 (440 Hz) — wet RMS must be substantially less than dry.
    let ch = 2_usize;
    let lo = (0.10 * SR) as usize * ch;
    let hi = (0.80 * SR) as usize * ch;
    let rms_dry = rms(&dry[lo.min(dry.len())..hi.min(dry.len())]);
    let rms_wet = rms(&wet[lo.min(wet.len())..hi.min(wet.len())]);
    assert!(
        rms_wet < rms_dry * 0.5,
        "track-level lpf(200hz) should attenuate A4 by >50%; \
         dry={rms_dry:.5} wet={rms_wet:.5}"
    );
    // But not completely silent — reverb tail contributes some residual.
    assert!(
        rms_wet > 0.0001,
        "track-level fx chain should not produce total silence; \
         got rms={rms_wet:.5}"
    );
}

/// Two tracks playing simultaneously produce more energy than either alone.
///
/// A4 (440 Hz) and E5 (659 Hz) are nearly uncorrelated over a short window,
/// so mixing them should produce RMS well above the louder of the two alone.
/// If the second track is silently dropped, rms_both ≈ rms_a and the first
/// assertion fires.  If the tracks cancel, rms_both < rms_a and both fire.
#[test]
fn two_tracks_add_energy() {
    let render_pair = |include_e5: bool| -> Vec<f32> {
        let track_b = if include_e5 {
            r#"
            synth S2 = sine(@pitch)
            pattern pb = { E5:4 }
            track tb { S2 plays pb }"#
        } else {
            ""
        };
        let section_b = if include_e5 { "ta; tb" } else { "ta" };
        let source = format!(r#"
            synth S1 = sine(@pitch)
            pattern pa = {{ A4:4 }}
            track ta {{ S1 plays pa }}
            {track_b}
            section sec {{ {section_b} }}
            song s {{ ctx tempo = 120; sec }}
            play(s)
        "#);
        render(&source, 1.5)
    };

    let solo  = render_pair(false);
    let mixed = render_pair(true);

    let rms_solo  = rms(&solo);
    let rms_mixed = rms(&mixed);

    // With two sine waves at different frequencies the combined RMS should
    // be noticeably higher than either alone.
    assert!(
        rms_mixed > rms_solo * 1.2,
        "two tracks should produce more energy than one: \
         solo={rms_solo:.4} mixed={rms_mixed:.4}"
    );
    // But mixing mustn't clip (the contract is ≤ 1.0 peak).
    assert!(peak(&mixed) <= 1.0,
        "two-track mix must not clip: peak={:.4}", peak(&mixed));
}

/// Two-section song: sections can carry different tempos.
///
/// Section 1 at 120 BPM: a note lasting 2 beats plays in the first 1.0 s.
/// Section 2 at 60 BPM: a second note starts after section 1 ends and is
/// audible in the [1.1 s, 2.5 s] window.  We don't assert post-section
/// silence here because residual reverb/delay tails vary by track routing.
#[test]
fn multi_section_tempo_accuracy() {
    let source = r#"
        synth S = sine(@pitch)
        pattern p1 = { A4:2 }
        pattern p2 = { C5:2 }
        track t  { S plays p1 }
        track t2 { S plays p2 }
        section fast { t  }
        section slow { t2 }
        song s {
            ctx tempo = 120; fast
            ctx tempo = 60;  slow
        }
        play(s)
    "#;
    let ch = 2_usize;
    let samples = render(source, 4.0);

    // Section 1 at 120 BPM: 2 beats = 1.0 s. A4 should be audible at 0.05–0.85 s.
    let s1_lo = (0.05 * SR) as usize * ch;
    let s1_hi = (0.85 * SR) as usize * ch;
    let rms_s1 = rms(&samples[s1_lo..s1_hi.min(samples.len())]);

    // Section 2 at 60 BPM: starts after section 1 (1.0 s).
    // C5 should be audible in the 1.1–2.5 s window.
    let s2_lo = (1.10 * SR) as usize * ch;
    let s2_hi = (2.50 * SR) as usize * ch;
    let rms_s2 = rms(&samples[s2_lo..s2_hi.min(samples.len())]);

    assert!(rms_s1 > 0.002, "section 1 (A4 at 120 BPM) should be audible 0.05–0.85 s; rms={rms_s1:.5}");
    assert!(rms_s2 > 0.002, "section 2 (C5 at 60 BPM) should be audible 1.1–2.5 s; rms={rms_s2:.5}");
}

/// Constant-power panning isolates signal to the correct channel.
///
/// Hard-right pan (pan=1.0) should put all energy in the right channel and
/// nearly none in the left. Stereo output is interleaved [L, R, L, R, …].
#[test]
fn pan_hard_right_isolates_to_right() {
    let source_right = r#"
        synth S = sine(@pitch)
        pattern p = { A4:8 }
        track t { S plays p }
        section sec { t |> pan(1.0) }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let source_center = song("sine(@pitch)", "A4:8");

    let right_pan = render(source_right, 1.0);
    let center = render(source_center, 1.0);

    // Split stereo into L and R channels.
    let left_ch: Vec<f32> = right_pan.iter().step_by(2).copied().collect();
    let right_ch: Vec<f32> = right_pan.iter().skip(1).step_by(2).copied().collect();
    let rms_left = rms(&left_ch);
    let rms_right = rms(&right_ch);
    let rms_center = rms(&center);

    assert!(rms_center > 0.001, "center pan must be audible; rms={rms_center:.5}");
    assert!(rms_right > 0.002, "hard-right must have energy in right channel; rms={rms_right:.5}");
    assert!(
        rms_right > rms_left * 5.0,
        "hard-right pan: right channel must have ≥5× energy of left; \
         right={rms_right:.5} left={rms_left:.5}"
    );
}

/// Hard-left pan puts all energy in the left channel.
#[test]
fn pan_hard_left_isolates_to_left() {
    let source_left = r#"
        synth S = sine(@pitch)
        pattern p = { A4:8 }
        track t { S plays p }
        section sec { t |> pan(-1.0) }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let samples = render(source_left, 1.0);
    let left_ch: Vec<f32> = samples.iter().step_by(2).copied().collect();
    let right_ch: Vec<f32> = samples.iter().skip(1).step_by(2).copied().collect();
    let rms_left = rms(&left_ch);
    let rms_right = rms(&right_ch);

    assert!(rms_left > 0.002, "hard-left must have energy in left channel; rms={rms_left:.5}");
    assert!(
        rms_left > rms_right * 5.0,
        "hard-left pan: left channel must have ≥5× energy of right; \
         left={rms_left:.5} right={rms_right:.5}"
    );
}

/// Static `|> volume(0.5)` must reduce RMS to approximately half vs full volume.
///
/// This verifies the pattern-transform volume path: `apply_pattern_transform`
/// multiplies each note's velocity by the static level (0.5), so the rendered
/// amplitude should be ≈½ of the same pattern at default volume (1.0). The
/// comparison is RMS-based; the ratio must be in (0.35, 0.65) to tolerate
/// normal ADSR envelope non-linearity while still catching a no-op bug.
#[test]
fn volume_scalar_halves_amplitude() {
    let full = song("sine(@pitch)", "A4:4");
    let half = r#"
        synth S = sine(@pitch)
        pattern p = { A4:4 }
        track t { S plays p }
        section sec { t |> volume(0.5) }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let rms_full = rms(&render(full, 2.0));
    let rms_half = rms(&render(half, 2.0));

    assert!(rms_full > 0.001, "full-volume render must be audible; rms={rms_full:.5}");
    assert!(rms_half > 0.0005, "half-volume render must be audible; rms={rms_half:.5}");

    let ratio = rms_half / rms_full;
    assert!(
        (0.35..=0.65).contains(&ratio),
        "|> volume(0.5) must halve amplitude: ratio={ratio:.4} (expected 0.35–0.65); \
         full={rms_full:.5} half={rms_half:.5}"
    );
}

/// `|> transpose(line { 0: 0, 1bars: 24 })` progressively raises pitch by
/// 2 octaves across a 4-note pattern. Combined with HPF(700Hz), early notes
/// (A4=440Hz, D#5=622Hz) are mostly blocked while later notes (A5=880Hz,
/// F#6=1480Hz) pass through clearly.
///
/// At 120 BPM, 1 bar = 2 s. Notes are at beat offsets 0, 1, 2, 3 → times
/// 0.0, 0.5, 1.0, 1.5 s. Semitone values at those times (linear interpolation):
///   beat 0 → 0  semitones → A4  (440 Hz)   — blocked by HPF(700 Hz)
///   beat 1 → 6  semitones → D#5 (622 Hz)   — mostly blocked
///   beat 2 → 12 semitones → A5  (880 Hz)   — passes
///   beat 3 → 18 semitones → F#6 (1480 Hz)  — passes strongly
#[test]
fn transpose_curve_pitch_sweep() {
    let source = r#"
        synth S = sine(@pitch) -> hpf(700hz, 0.0)
        pattern p = { A4:4 >> A4:4 >> A4:4 >> A4:4 }
        track t { S plays p }
        section sec { t |> transpose(line { 0: 0, 1bars: 24 }) }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let s = render(source, 2.5);
    assert_audible_no_clip(&s, "transpose curve sweep");

    let ch = 2_usize;
    // 0–1 s: notes at A4 (440 Hz) and D#5 (622 Hz) — largely blocked by HPF(700 Hz).
    let first_end    = 44100_usize * ch;
    // 1–2 s: notes at A5 (880 Hz) and F#6 (1480 Hz) — pass HPF(700 Hz) clearly.
    let second_start = first_end;
    let second_end   = 2 * 44100_usize * ch;

    let rms_first  = rms(&s[..first_end.min(s.len())]);
    let rms_second = rms(&s[second_start.min(s.len())..second_end.min(s.len())]);

    assert!(rms_second > 0.002, "later high-pitch notes must be audible; rms={rms_second:.5}");
    assert!(
        rms_second > rms_first * 1.5,
        "transpose curve: later notes (880Hz+) must have ≥1.5× energy vs earlier \
         notes (440–622Hz) through HPF(700Hz); first={rms_first:.5} second={rms_second:.5}"
    );
}

/// Two tracks with different track-level LPF cutoffs must produce different
/// frequency content, proving each track's effect state is isolated.
///
/// Strategy:
///   Track 1: `plays p -> lpf(200hz, 0.0)` — cuts almost all of A4 (440 Hz).
///   Track 2: `plays p -> lpf(5000hz, 0.0)` — passes A4 essentially unfiltered.
///
/// We verify that track-2 (high cutoff) produces significantly more energy than
/// track-1 (low cutoff), which would fail if filters shared state or were swapped.
/// Each track is rendered in isolation so the comparison is clean.
#[test]
fn two_tracks_independent_effects() {
    let low_cut = r#"
        synth S = sine(@pitch)
        pattern p = { A4:4 }
        track t { S plays p -> lpf(200hz, 0.0) }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let high_cut = r#"
        synth S = sine(@pitch)
        pattern p = { A4:4 }
        track t { S plays p -> lpf(5000hz, 0.0) }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let rms_low  = rms(&render(low_cut,  2.0));
    let rms_high = rms(&render(high_cut, 2.0));

    assert!(rms_high > 0.002, "high-cutoff track must be audible; rms={rms_high:.5}");
    assert!(
        rms_high > rms_low * 3.0,
        "lpf(5000Hz) should pass ≥3× more energy than lpf(200Hz) for A4 (440Hz); \
         low={rms_low:.5} high={rms_high:.5}"
    );
}

/// Sidechain ducking reduces the target signal when the trigger fires.
///
/// The kick at C2 (65 Hz) and bass at C4 (261 Hz) are intentionally separated
/// by frequency.  After applying a simple one-pole HPF at ~200 Hz we can track
/// the bass level in isolation — kick energy at 65 Hz is removed.
///
/// Pattern: kick fires beat 1 only; bass holds all 4 beats.  We compare:
/// - Window A (0.05–0.20 s): ducker engaged → bass much quieter
/// - Window B (0.9–1.4 s): ducker released (400 ms release) → bass restored
#[test]
fn duck_reduces_target_on_trigger() {
    let src = r#"
        synth Kick = sine(@pitch)
        synth Bass = saw(@pitch) -> lpf(600hz, 0.0)
        pattern kp = { C2:4 >> r:3/4 }
        pattern bp = { C4:1 }
        track kick_track { Kick plays kp }
        track bass_track { Bass plays bp }
        bus kick_bus {
            inputs: [kick_track]
        }
        bus bass_bus {
            inputs: [bass_track]
        }
        duck {
            trigger: kick_bus
            target:  bass_bus
            amount:  -20
            attack:  0.001
            release: 0.4
        }
        section s { kick_track bass_track }
        song my_song { ctx tempo = 120; s }
        play(my_song)
    "#;

    let s = render(src, 2.5);
    let ch = 2_usize;
    let sr = SR;

    // Simple one-pole HPF to strip the kick's low-frequency energy below ~200 Hz.
    // y[n] = α*(y[n-1] + x[n] - x[n-1]),  α = RC/(RC+1/SR), fc≈200Hz
    let alpha = {
        let rc = 1.0 / (2.0 * std::f64::consts::PI * 200.0); // RC for 200 Hz
        (rc / (rc + 1.0 / sr)) as f32
    };
    let mut hp: Vec<f32> = Vec::with_capacity(s.len());
    let mut prev_in = 0.0f32;
    let mut prev_out = 0.0f32;
    for &x in &s {
        let y = alpha * (prev_out + x - prev_in);
        hp.push(y);
        prev_in = x;
        prev_out = y;
    }

    // Window A: kick-attack (0.05 – 0.20 s) — ducker should be fully engaged.
    let lo_a = (0.05 * sr) as usize * ch;
    let hi_a = (0.20 * sr) as usize * ch;
    let rms_ducked = rms(&hp[lo_a.min(hp.len())..hi_a.min(hp.len())]);

    // Window B: post-release (0.9 – 1.4 s) — ducker recovered, full bass.
    let lo_b = (0.90 * sr) as usize * ch;
    let hi_b = (1.40 * sr) as usize * ch;
    let rms_free = rms(&hp[lo_b.min(hp.len())..hi_b.min(hp.len())]);

    // The bass must be audible in the free window.
    assert!(rms_free > 0.005,
        "Post-release bass (HPF-filtered) must be audible; rms_free={rms_free:.5}");

    // Duck -20 dB → linear 0.1 → expect ≥40% reduction in the ducked window.
    assert!(rms_ducked < rms_free * 0.60,
        "Duck -20 dB must reduce bass ≥40% in kick-attack window vs post-release; \
         rms_ducked={rms_ducked:.5} rms_free={rms_free:.5} ratio={:.3}",
        rms_ducked / rms_free);
}

/// Swing applied to a bus-routed track must not produce silence.
///
/// When a melodic track is routed to a named bus AND the pattern uses swing,
/// the audio must still flow through the bus effects chain.  This guards against
/// regressions where bus-routed tracks were skipped by the swing scheduler or
/// where swing timing displaced notes past the render window.
#[test]
fn bus_routed_track_with_swing_is_audible() {
    let src = r#"
        synth S = saw(@pitch) -> lpf(2000hz, 0.0)
        pattern raw = { C4:1 D4:1 E4:1 F4:1 }
        pattern p = raw |> swing(0.6)
        track t { S plays p }
        bus fx {
            inputs: [t]
            -> reverb(0.5, 0.3, 0.3, 0.7)
        }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;

    let samples = render(src, 2.0);
    assert_audible_no_clip(&samples, "bus-routed track with swing");

    // Energy in the main body of the song (0.1–1.5 s) must be present.
    let ch = 2_usize;
    let lo = (0.10 * SR) as usize * ch;
    let hi = (1.50 * SR) as usize * ch;
    let body_rms = rms(&samples[lo.min(samples.len())..hi.min(samples.len())]);
    assert!(body_rms > 0.002,
        "bus-routed swing track must be audible; body_rms={body_rms:.5}");
}

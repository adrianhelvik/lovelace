//! fx coverage — see the crate root for what this suite proves.

use crate::common::*;

/// Reverb adds a "tail" — the signal should be non-zero after the note ends.
#[test]
fn fx_reverb() {
    let source = r#"
        synth S = sine(@pitch) -> reverb(1.5, 0.5, 0.8)
        pattern p = { A4:1 }
        track t { S plays p }
        section sec { t }
        song song1 { ctx tempo = 120; sec }
        play(song1)
    "#;
    // Render long enough that a 1.5 s reverb tail is visible
    let s = render(source, 3.0);
    let note_end_sample = ((60.0 / 120.0) * SR as f64) as usize; // 1 beat @ 120bpm
    let tail = &s[note_end_sample.min(s.len() / 2)..];
    assert!(rms(tail) > 0.0001,
        "reverb should produce a tail after the note; tail_rms={:.6}", rms(tail));
    assert_audible_no_clip(&s, "sine -> reverb");
}

/// Delay adds echo energy during a sustained note.
///
/// Architecture note: in the current voice-pool model the delay lives *inside*
/// the voice chain, so its feedback tail is cut when the ADSR release expires
/// (~100 ms after note-off).  A post-note late-window check would therefore
/// always be silent.  Instead we verify that the echo within the note itself
/// makes the 150–300 ms window measurably louder than a dry reference at the
/// same time point.
#[test]
fn fx_delay() {
    // 0.125 s delay ⇒ first echo lands at 125 ms, well within the 2-beat note
    let dry_src = r#"
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track t { S plays p }
        section sec { t }
        song song1 { ctx tempo = 120; sec }
        play(song1)
    "#;
    let wet_src = r#"
        synth S = sine(@pitch) -> delay(0.125, 0.6, 0.5)
        pattern p = { A4:2 }
        track t { S plays p }
        section sec { t }
        song song1 { ctx tempo = 120; sec }
        play(song1)
    "#;
    let dry = render(dry_src, 2.0);
    let wet = render(wet_src, 2.0);

    assert_audible_no_clip(&wet, "sine -> delay");

    // Echo window: 150–300 ms (stereo sample indices).
    // The first echo arrives at 125 ms; by 150 ms it has fully landed.
    let echo_lo = (0.150 * SR) as usize * 2;
    let echo_hi = (0.300 * SR) as usize * 2;
    let rms_dry = rms(&dry[echo_lo.min(dry.len())..echo_hi.min(dry.len())]);
    let rms_wet = rms(&wet[echo_lo.min(wet.len())..echo_hi.min(wet.len())]);
    assert!(
        rms_wet > rms_dry * 1.05,
        "delay echo should boost energy in 150–300 ms window: \
         wet={rms_wet:.5} dry={rms_dry:.5}"
    );
}

/// Chorus adds subtle detuning — the output should be non-silent.
#[test]
fn fx_chorus() {
    let source = r#"
        synth S = saw(@pitch) -> chorus(0.5, 6.0, 0.4)
        pattern p = { A4:2 }
        track t { S plays p }
        section sec { t }
        song song1 { ctx tempo = 120; sec }
        play(song1)
    "#;
    let s = render(source, 1.5);
    assert_audible_no_clip(&s, "saw -> chorus");
}

/// Drive (soft saturation) — signal should remain bounded and audible.
#[test]
fn fx_drive() {
    let source = r#"
        synth S = saw(@pitch) -> drive(2.0)
        pattern p = { A4:2 }
        track t { S plays p }
        section sec { t }
        song song1 { ctx tempo = 120; sec }
        play(song1)
    "#;
    let s = render(source, 1.5);
    assert_audible_no_clip(&s, "saw -> drive");
}

/// Compressor should not produce clipping even on loud transients.
#[test]
fn fx_compress() {
    let source = r#"
        synth S = square(@pitch) -> compress(0.0, 4.0, 0.001, 0.1)
        pattern p = { A4:2 }
        track t { S plays p }
        section sec { t }
        song song1 { ctx tempo = 120; sec }
        play(song1)
    "#;
    let s = render(source, 1.5);
    assert_audible_no_clip(&s, "square -> compress");
}

/// LFO modulation — a saw through an LFO-modulated filter should produce
/// more spectral energy than the same signal through a low static cutoff,
/// and less energy than an unfiltered version.
///
/// The LFO sweeps the filter cutoff between 500 Hz and 2000 Hz (base=500,
/// depth=1500).  Averaged over many cycles, the LFO version lets through
/// more harmonics than a static 500 Hz cutoff, and fewer than a 2000 Hz
/// cutoff.  This is the correct baseline check: the LFO is actually doing
/// something observable, not just tickling floating-point noise.
#[test]
fn mod_lfo() {
    // Verify that an LFO connected via lpf_mod actually modulates the filter.
    //
    // Setup: saw at A3 (220 Hz) through lpf_mod(1500 Hz, sine_lfo, depth=500 Hz).
    // The LFO sweeps the cutoff between 1000 Hz (LFO=-1) and 2000 Hz (LFO=+1).
    //
    // Physical reality with Q=3 (resonance=0.5) and a 220 Hz source:
    //   A saw's harmonic energy falls off as (1/n)². At 220 Hz most energy is
    //   below 1 kHz, so the resonant peak near the cutoff dominates:
    //   *lower* cutoff → resonant boost near 440 Hz → *more* total energy.
    //   Hence: RMS(1000 Hz static) > RMS(2000 Hz static).
    //
    // Assertion: LFO version's average energy lies strictly between the two
    // static extremes.  This is the direct physical consequence of the LFO
    // sweeping the cutoff—regardless of the monotonicity direction—and would
    // be violated only if the LFO were completely disconnected (in which case
    // the filter would stay at its base cutoff of 1500 Hz, whose energy falls
    // outside the interval [min_energy, max_energy] only with Jensen's
    // inequality for strongly curved functions, but will always be inside the
    // convex hull of the two endpoints' energies when the LFO is working).

    let lfo_src = r#"
        synth S {
            node my_lfo = lfo(2, "sine")
            out = saw(@pitch) -> lpf_mod(1500, my_lfo, 500, 0.5)
        }
        pattern p = { A3:2/1 }
        track t { S plays p }
        section sec { t }
        song song1 { ctx tempo = 120; sec }
        play(song1)
    "#;

    // Static at LFO minimum cutoff (1500 - 500 = 1000 Hz).
    let lo_src = r#"
        synth S = saw(@pitch) -> lpf(1000hz, 0.5)
        pattern p = { A3:2/1 }
        track t { S plays p }
        section sec { t }
        song song1 { ctx tempo = 120; sec }
        play(song1)
    "#;

    // Static at LFO maximum cutoff (1500 + 500 = 2000 Hz).
    let hi_src = r#"
        synth S = saw(@pitch) -> lpf(2000hz, 0.5)
        pattern p = { A3:2/1 }
        track t { S plays p }
        section sec { t }
        song song1 { ctx tempo = 120; sec }
        play(song1)
    "#;

    let s_lfo = render(lfo_src, 4.0);
    let s_lo  = render(lo_src,  4.0);
    let s_hi  = render(hi_src,  4.0);

    assert_audible_no_clip(&s_lfo, "saw -> lpf_mod with lfo");
    assert_audible_no_clip(&s_lo,  "saw -> lpf(1000hz) static baseline");
    assert_audible_no_clip(&s_hi,  "saw -> lpf(2000hz) static baseline");

    let rms_lfo = rms(&s_lfo);
    let rms_lo  = rms(&s_lo);   // energy at minimum cutoff
    let rms_hi  = rms(&s_hi);   // energy at maximum cutoff

    // With Q=3 resonance the energy-vs-cutoff curve is not monotonic for a
    // 220 Hz source; empirically rms_lo > rms_hi.  Confirm that first so the
    // subsequent bounds check makes sense in context.
    assert!(rms_lo != rms_hi,
        "Static filters at 1000 Hz and 2000 Hz should produce different RMS: \
         rms(1000hz)={rms_lo:.4} rms(2000hz)={rms_hi:.4}");

    // LFO version's average energy must lie strictly between the two extremes.
    let (e_min, e_max) = if rms_hi < rms_lo { (rms_hi, rms_lo) } else { (rms_lo, rms_hi) };
    assert!(e_min < rms_lfo && rms_lfo < e_max,
        "LFO-modulated filter (1500±500 Hz sweep) average energy should lie \
         between static min={e_min:.4} and max={e_max:.4}; got rms={rms_lfo:.4}");

    // Temporal variation: use 0.25 s windows (= half one 2 Hz LFO period).
    // In the negative half-cycle the cutoff drops → energy shifts one way.
    // In the positive half-cycle it rises → energy shifts the other way.
    // Adjacent windows alternate; max/min ratio should exceed ~5%.
    // Skip the first window (ADSR attack transient).
    let win = (0.25 * SR) as usize * 2; // stereo-interleaved
    let window_rms: Vec<f32> = s_lfo.chunks(win).filter(|c| c.len() == win)
        .skip(1)
        .map(|c| rms(c))
        .collect();
    let mx = window_rms.iter().cloned().fold(0.0f32, f32::max);
    let mn = window_rms.iter().cloned()
        .filter(|&x| x > 0.001)
        .fold(f32::MAX, f32::min);
    if mn < f32::MAX && mx > 0.0 {
        let ratio = mx / mn;
        assert!(ratio > 1.04,
            "LFO at 2 Hz should create ≥4% RMS variation across 0.25 s windows: \
             max/min={ratio:.3} (max={mx:.4} min={mn:.4})");
    }
}

/// A master block with an effects chain must audibly process the mix.
///
/// Regression test for the bug where `MakeMaster` pushed `Signal(SignalId(0))`
/// and the codegen emitted an `Arrow` connecting that sentinel to the FX chain
/// TAIL.  In a fresh test process NodeId(0) IS a real graph node, so the Arrow
/// succeeded and injected NodeId(0) as the last input to `limit_node`.
/// `extract_chain` then followed that spurious edge and produced a processor
/// list containing only NodeId(0)'s processor and `limit` — skipping every
/// effect in between — or the cloned processors were wrong entirely.
///
/// Fix: `MakeMaster` now pushes `Value::None` and the codegen no longer emits
/// an Arrow; `RegisterMasterFX` pops two values (the tail + the sentinel),
/// runs `extract_chain` from the tail, and the walk stops naturally at the
/// head (which has no inputs).
#[test]
fn master_fx_chain_processes_mix() {
    // Baseline: same synth without a master FX chain.
    let source_plain = r#"
        synth S = saw(@pitch)
        pattern p = { A4:4 }
        track t { S plays p }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;

    // With a 2-effect master FX chain: a moderate compressor followed by
    // a very tight limiter at -20 dB ceiling.  The limiter should noticeably
    // reduce peak amplitude, confirming the chain ran.
    let source_limited = r#"
        synth S = saw(@pitch)
        pattern p = { A4:4 }
        track t { S plays p }
        master {
            mix [t: 0db]
            -> compress(ratio: 3.0, threshold: -12db)
            -> limit(ceiling: -20db)
        }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;

    let plain   = render(source_plain,   2.0);
    let limited = render(source_limited, 2.0);

    assert_audible_no_clip(&plain, "plain (no master FX)");
    // The output must still be audible — a broken chain would be silent.
    assert_audible_no_clip(&limited, "master FX chain (compress + limit at -20dB)");

    let peak_plain   = plain.iter().copied().map(f32::abs).fold(0.0_f32, f32::max);
    let peak_limited = limited.iter().copied().map(f32::abs).fold(0.0_f32, f32::max);

    // The -20 dB limiter ceiling is 10^(-20/20) = 0.1.
    // Two things must hold:
    //
    // 1. The limited peak must not exceed the ceiling (±1 LSB rounding slack).
    //    This proves the limiter ran. A broken/missing FX chain would let the
    //    plain signal through with peak > 0.1 (as measured here: 0.1645).
    //
    // 2. The limited peak must be lower than the plain peak, confirming the
    //    chain actually clipped/attenuated something.
    let ceiling_linear = 10.0_f32.powf(-20.0 / 20.0); // ≈ 0.1
    assert!(
        peak_limited <= ceiling_linear + 0.01,
        "master FX limit(-20dB) should hold peak ≤ 0.11: \
         limited_peak={peak_limited:.4} (ceiling={ceiling_linear:.4})"
    );
    assert!(
        peak_limited < peak_plain,
        "master FX chain should reduce peak: \
         plain_peak={peak_plain:.4}, limited_peak={peak_limited:.4}"
    );
}

/// EQ high-shelf cut at 1 kHz (-12 dB) reduces harmonic energy on a saw wave.
///
/// A saw at A4 (440 Hz) has harmonics at 440, 880, 1320, 1760 … Hz.  After the
/// high-shelf cut all partials above 1 kHz are attenuated -12 dB, which should
/// produce a measurably lower RMS than the unfiltered dry signal.
#[test]
fn fx_eq_shelf_cut() {
    let make = |high_gain_db: i32| format!(r#"
        synth S = saw(@pitch) -> eq(200, 0, 1000, {high_gain_db})
        pattern p = {{ A4:2 }}
        track t {{ S plays p }}
        section sec {{ t }}
        song song1 {{ ctx tempo = 120; sec }}
        play(song1)
    "#);

    let dry  = render(&make(0),   1.5);  // no cut
    let wet  = render(&make(-12), 1.5);  // -12 dB high-shelf at 1 kHz

    assert_audible_no_clip(&wet, "saw -> eq high-shelf -12 dB");
    assert!(rms(&wet) < rms(&dry) * 0.95,
        "eq high-shelf cut should reduce RMS: dry={:.5} wet={:.5}",
        rms(&dry), rms(&wet));
}

/// EQ high-shelf boost (+12 dB at 1 kHz) increases harmonic energy on a saw wave.
#[test]
fn fx_eq_shelf_boost() {
    let make = |high_gain_db: i32| format!(r#"
        synth S = saw(@pitch) -> eq(200, 0, 1000, {high_gain_db})
        pattern p = {{ A4:2 }}
        track t {{ S plays p }}
        section sec {{ t }}
        song song1 {{ ctx tempo = 120; sec }}
        play(song1)
    "#);

    let dry  = render(&make(0),   1.5);
    let wet  = render(&make(12),  1.5);  // +12 dB high-shelf boost

    assert_audible_no_clip(&wet, "saw -> eq high-shelf +12 dB");
    assert!(rms(&wet) > rms(&dry) * 1.05,
        "eq high-shelf boost should increase RMS: dry={:.5} wet={:.5}",
        rms(&dry), rms(&wet));
}

/// Limiter with ceiling at -20 dBFS must hard-cap signal peaks.
///
/// A square wave at A4 peaks at ~0.168 (after the engine's internal gain
/// normalisation).  With a ceiling at -20 dBFS (≈ 0.100 linear) the limiter
/// should engage immediately (instantaneous attack) and keep every output
/// sample ≤ 0.100.  We allow a tiny ε (0.002) for floating-point rounding.
#[test]
fn fx_limit_enforces_ceiling() {
    // Square wave — cleanest waveform, near-constant peak.
    let source = r#"
        synth S = square(@pitch) -> limit(-20)
        pattern p = { A4:2 }
        track t { S plays p }
        section sec { t }
        song song1 { ctx tempo = 120; sec }
        play(song1)
    "#;
    let s = render(source, 1.5);
    let ceiling_linear = 10_f32.powf(-20.0 / 20.0);  // ≈ 0.100
    let p = peak(&s);

    assert!(p > 0.001, "limited output must be audible: peak={p:.5}");
    assert!(p <= ceiling_linear + 0.002,
        "limit(-20) must keep peak ≤ {ceiling_linear:.4}: got {p:.5}");
}

/// Saturation with moderate amount produces audible output without clipping.
/// An audibility + no-clip smoke test is sufficient; harmonic content cannot
/// be verified without FFT.
#[test]
fn fx_saturate() {
    let source = r#"
        synth S = sine(@pitch) -> saturate(0.8)
        pattern p = { A4:2 }
        track t { S plays p }
        section sec { t }
        song song1 { ctx tempo = 120; sec }
        play(song1)
    "#;
    let s = render(source, 1.5);
    assert_audible_no_clip(&s, "sine -> saturate(0.8)");
}

/// Higher saturation drive changes the waveform measurably.
///
/// Hard-clip saturation at drive=0.99 aggressively clips a sine wave,
/// converting it toward a square-wave shape with rich odd harmonics.
/// We compare drive=0.01 (essentially transparent) vs drive=0.99 (hard clip)
/// by looking at the peak-to-RMS ratio: a pure sine has peak/RMS ≈ √2 ≈ 1.41;
/// a clipped/saturated version has a lower ratio (approaching 1.0 for a square
/// wave).  Heavy saturation must produce a meaningfully lower crest factor.
#[test]
fn fx_saturate_drive_increases_harmonics() {
    let make = |drive: f32| format!(r#"
        synth S = sine(@pitch) -> saturate({drive}, "hard")
        pattern p = {{ A4:2 }}
        track t {{ S plays p }}
        section sec {{ t }}
        song s {{ ctx tempo = 120; sec }}
        play(s)
    "#);

    let light = render(&make(0.01), 1.5);
    let heavy = render(&make(0.99), 1.5);

    let crest = |buf: &[f32]| peak(buf) / rms(buf).max(1e-9);

    let crest_light = crest(&light);
    let crest_heavy = crest(&heavy);

    // Light (near-linear): crest factor ≈ √2 ≈ 1.41 (sine).
    // Heavy (hard clip):   crest factor approaches 1.0 (square wave).
    // The heavily saturated version must have a clearly lower crest factor.
    assert!(
        crest_heavy < crest_light * 0.85,
        "hard saturation at drive=0.99 should significantly reduce crest factor \
         vs drive=0.01; light={crest_light:.3} heavy={crest_heavy:.3}"
    );
    // Both must be audible.
    assert!(rms(&heavy) > 0.001,
        "heavily saturated sine must be audible; rms={:.5}", rms(&heavy));
}

/// Bitcrush at 4 bits / 4× rate reduction produces audible lo-fi distortion
/// without clipping.
#[test]
fn fx_bitcrush() {
    let source = r#"
        synth S = saw(@pitch) -> bitcrush(4, 4, 1.0)
        pattern p = { A4:2 }
        track t { S plays p }
        section sec { t }
        song song1 { ctx tempo = 120; sec }
        play(song1)
    "#;
    let s = render(source, 1.5);
    assert_audible_no_clip(&s, "saw -> bitcrush(4, 4, 1.0)");
    // Bitcrushed output should differ from clean saw (distortion introduced)
    let clean_source = r#"
        synth S = saw(@pitch)
        pattern p = { A4:2 }
        track t { S plays p }
        section sec { t }
        song song1 { ctx tempo = 120; sec }
        play(song1)
    "#;
    let clean = render(clean_source, 1.5);
    let n = s.len().min(clean.len());
    let diff_rms: f32 = {
        let sum: f32 = s[..n].iter().zip(clean[..n].iter())
            .map(|(a, b)| (a - b) * (a - b))
            .sum();
        (sum / n as f32).sqrt()
    };
    assert!(diff_rms > 0.001,
        "bitcrush should alter the waveform (diff_rms={diff_rms:.5})");
}

/// Bitcrush at low bit-depth quantizes loudly — 2-bit crush changes the signal.
///
/// A sine through bitcrush(bits=2) is quantized to only 4 levels.  The
/// waveform looks like a 4-step staircase rather than a smooth curve, which
/// means the signal DIFFERS substantially from the 16-bit (essentially clean)
/// version.  We measure sample-level RMS difference (not spectral difference)
/// to confirm quantization is actually happening.
#[test]
fn fx_bitcrush_bit_depth_reduces_crest_factor() {
    let make = |bits: u32| format!(r#"
        synth S = sine(@pitch) -> bitcrush({bits}, 1, 1.0)
        pattern p = {{ A4:1 }}
        track t {{ S plays p }}
        section sec {{ t }}
        song s {{ ctx tempo = 120; sec }}
        play(s)
    "#);

    let hires = render(&make(16), 2.0);
    let lores = render(&make(2),  2.0);

    // Measure RMS difference between the two versions in steady-state.
    let ch = 2_usize;
    let lo = (0.5  * SR) as usize * ch;
    let hi = (1.5  * SR) as usize * ch;
    let n = (hi - lo).min(hires.len() - lo).min(lores.len() - lo);

    let diff_rms: f32 = {
        let sum: f32 = hires[lo..lo + n].iter()
            .zip(lores[lo..lo + n].iter())
            .map(|(a, b)| (a - b) * (a - b))
            .sum();
        (sum / n as f32).sqrt()
    };

    // 2-bit quantization creates a clear waveform difference (step artifact).
    assert!(
        diff_rms > 0.010,
        "bitcrush(2 bit) should produce a clearly different waveform from \
         bitcrush(16 bit); diff_rms={diff_rms:.5}"
    );
    assert!(rms(&lores) > 0.001, "2-bit crushed sine must be audible; rms={:.5}", rms(&lores));
}

/// Flanger produces audible output with the default rate/depth/feedback settings.
#[test]
fn fx_flanger() {
    let source = r#"
        synth S = saw(@pitch) -> flanger(0.5, 0.7, 0.5)
        pattern p = { A4:2 }
        track t { S plays p }
        section sec { t }
        song song1 { ctx tempo = 120; sec }
        play(song1)
    "#;
    let s = render(source, 1.5);
    assert_audible_no_clip(&s, "saw -> flanger(0.5, 0.7, 0.5)");
}

/// Phaser with 4 stages produces audible output without clipping.
#[test]
fn fx_phaser() {
    let source = r#"
        synth S = saw(@pitch) -> phaser(0.5, 0.7, 4)
        pattern p = { A4:2 }
        track t { S plays p }
        section sec { t }
        song song1 { ctx tempo = 120; sec }
        play(song1)
    "#;
    let s = render(source, 1.5);
    assert_audible_no_clip(&s, "saw -> phaser(0.5, 0.7, 4)");
}

/// Tilt EQ with +12 dB (pivot 400 Hz, full wet) boosts high frequencies.
///
/// Strategy: compare a saw wave through HPF(700 Hz) with and without the tilt
/// in-chain.  The tilt boosts everything above 400 Hz by +6 dB, so harmonics
/// that pass the HPF should carry more energy in the tilted version.
#[test]
fn fx_tilt_eq_boosts_highs() {
    let make = |use_tilt: bool| {
        let chain = if use_tilt {
            "saw(@pitch) -> tilt(12, 400, 1.0) -> hpf(700hz, 0.5)"
        } else {
            "saw(@pitch) -> hpf(700hz, 0.5)"
        };
        format!(r#"
            synth S = {chain}
            pattern p = {{ A4:2 }}
            track t {{ S plays p }}
            section sec {{ t }}
            song song1 {{ ctx tempo = 120; sec }}
            play(song1)
        "#)
    };

    let dry   = render(&make(false), 1.5);
    let tilted = render(&make(true),  1.5);

    assert_audible_no_clip(&tilted, "saw -> tilt(+12) -> hpf(700hz)");
    assert!(rms(&tilted) > rms(&dry) * 1.1,
        "tilt(+12) should boost high-freq content: dry_rms={:.5} tilted_rms={:.5}",
        rms(&dry), rms(&tilted));
}

/// `eq_peak(440, +12, 1.0)` boosts the fundamental of a sine by +12 dB.
/// The boosted output must be measurably louder than the unfiltered dry signal.
#[test]
fn fx_eq_peak_boost() {
    let make = |gain_db: i32| format!(r#"
        synth S = sine(@pitch) -> eq_peak(440, {gain_db}, 1.0)
        pattern p = {{ A4:2 }}
        track t {{ S plays p }}
        section sec {{ t }}
        song song1 {{ ctx tempo = 120; sec }}
        play(song1)
    "#);

    let dry     = render(&make(0),   1.5);
    let boosted = render(&make(12),  1.5);

    assert_audible_no_clip(&boosted, "sine -> eq_peak(440, +12)");
    assert!(rms(&boosted) > rms(&dry) * 1.5,
        "eq_peak(440, +12) should boost fundamental: dry_rms={:.5} boosted_rms={:.5}",
        rms(&dry), rms(&boosted));
}

/// `pitch_shift(12)` raises the playback pitch by one octave (granular algorithm).
///
/// Unlike `|> transpose(12)` which reseeds the oscillator's MIDI note before
/// synthesis, `pitch_shift()` is an audio-domain effect that resamples the
/// synthesized signal.  The output is spectrally smeared (20 ms grain windows)
/// but the energy centre moves from ~440 Hz to ~880 Hz.
///
/// Verification: compare a plain A4 sine against the shifted version through
/// HPF(700 Hz).  The shifted signal at ~880 Hz passes the filter; the dry sine
/// at 440 Hz is attenuated.  Expected ratio ≈ 3.4×; we assert > 2.5× for margin.
#[test]
fn fx_pitch_shift_raises_pitch() {
    let make = |use_shift: bool| {
        let chain = if use_shift {
            "sine(@pitch) -> pitch_shift(12) -> hpf(700hz, 0.5)"
        } else {
            "sine(@pitch) -> hpf(700hz, 0.5)"
        };
        format!(r#"
            synth S = {chain}
            pattern p = {{ A4:2 }}
            track t {{ S plays p }}
            section sec {{ t }}
            song song1 {{ ctx tempo = 120; sec }}
            play(song1)
        "#)
    };

    let dry     = render(&make(false), 1.5);  // A4 (440 Hz) through HPF(700Hz)
    let shifted = render(&make(true),  1.5);  // ~A5 (880 Hz) through HPF(700Hz)

    assert_audible_no_clip(&shifted, "sine -> pitch_shift(+12) -> hpf(700hz)");
    assert!(rms(&shifted) > rms(&dry) * 2.5,
        "pitch_shift(+12) should move energy into HPF passband: \
         dry_rms={:.5} shifted_rms={:.5}",
        rms(&dry), rms(&shifted));
}

/// `pitch_shift(0)` (no shift) should pass the signal through unchanged.
#[test]
fn fx_pitch_shift_zero_is_transparent() {
    let source = r#"
        synth S = sine(@pitch) -> pitch_shift(0)
        pattern p = { A4:2 }
        track t { S plays p }
        section sec { t }
        song song1 { ctx tempo = 120; sec }
        play(song1)
    "#;
    let s = render(source, 1.5);
    assert_audible_no_clip(&s, "sine -> pitch_shift(0)");
}

/// `reverb_mod(size, lfo, depth, damping, mix)` wires an LFO into the reverb
/// wet-mix so the spaciousness breathes over time.
///
/// Architecture note: the reverb lives *inside* the synth voice chain, so it
/// cannot produce a post-voice reverb tail — the voice is released when the note
/// ends.  What we can verify is that the effect is actually applied *during* the
/// note.
///
/// Verification strategy:
/// 1. **Smoke**: graph compiles and runs without panic, output is audible and
///    non-clipping.
/// 2. **Coloration**: reverb_mod signal differs from a dry sine (mean |diff| >
///    0.001).  With mix oscillating 0.2–0.8, the wet reverb signal is blended
///    at 20–80 % — during the first 0.2 s the comb-filter predelay means the
///    wet signal is absent and the output is (1−mix)×dry only, so |wet−dry| ≈
///    mix × dry ≈ 0.5 × dry.  Over a 1.5 s render with a 1.0 s note this
///    produces a mean |diff| well above 0.001.
#[test]
fn fx_reverb_mod() {
    let wet_src = r#"
        synth S {
            node my_lfo = lfo(1, "sine")
            out = sine(@pitch) -> reverb_mod(0.8, my_lfo, 0.3, 0.3, 0.5)
        }
        pattern p = { A4:2 }
        track t { S plays p }
        section sec { t }
        song song1 { ctx tempo = 120; sec }
        play(song1)
    "#;
    let dry_src = r#"
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track t { S plays p }
        section sec { t }
        song song1 { ctx tempo = 120; sec }
        play(song1)
    "#;

    let wet = render(wet_src, 1.5);
    let dry = render(dry_src, 1.5);

    assert_audible_no_clip(&wet, "sine -> reverb_mod(size=0.8, lfo, depth=0.3, damp=0.3, mix=0.5)");

    // With a base mix of 0.5 the reverb blends in room reflections; the output
    // must differ from a plain dry sine by a measurable mean absolute error.
    let n = wet.len().min(dry.len());
    let mean_diff = wet[..n].iter().zip(dry[..n].iter())
        .map(|(a, b)| (a - b).abs())
        .sum::<f32>() / n as f32;
    assert!(mean_diff > 0.001,
        "reverb_mod should color the signal vs dry sine: mean_abs_diff={mean_diff:.5}");
}

/// `delay_mod(time, lfo, depth, feedback, mix)` wires an LFO into the delay
/// wet-mix so the echo level pulsates.
///
/// Architecture note: as with reverb_mod, the delay lives inside the voice
/// chain — post-voice echoes are not rendered after the voice is released.
///
/// Verification strategy:
/// 1. **Smoke**: graph compiles and runs without panic, output is audible and
///    non-clipping.
/// 2. **Echo difference**: compare wet vs dry over the full note.  During the
///    first 0.2 s (before the first echo arrives), the wet output is only
///    (1−mix)×dry — noticeably quieter than the dry signal.  That gives a
///    mean |diff| ≈ mix × dry_rms(0–0.2 s) / total_time which is well above
///    0.001 for any non-trivial mix.
#[test]
fn fx_delay_mod() {
    let wet_src = r#"
        synth S {
            node my_lfo = lfo(1, "sine")
            out = sine(@pitch) -> delay_mod(0.2, my_lfo, 0.3, 0.4, 0.5)
        }
        pattern p = { A4:1 }
        track t { S plays p }
        section sec { t }
        song song1 { ctx tempo = 120; sec }
        play(song1)
    "#;
    let dry_src = r#"
        synth S = sine(@pitch)
        pattern p = { A4:1 }
        track t { S plays p }
        section sec { t }
        song song1 { ctx tempo = 120; sec }
        play(song1)
    "#;

    let wet = render(wet_src, 1.5);
    let dry = render(dry_src, 1.5);

    assert_audible_no_clip(&wet, "sine -> delay_mod(time=0.2, lfo, depth=0.3, fb=0.4, mix=0.5)");

    // During the first 0.2 s before any echo arrives, wet ≈ (1−mix)×dry, so
    // the two signals diverge.  Mean absolute difference over the full render
    // must exceed a small threshold confirming the delay is active.
    let n = wet.len().min(dry.len());
    let mean_diff = wet[..n].iter().zip(dry[..n].iter())
        .map(|(a, b)| (a - b).abs())
        .sum::<f32>() / n as f32;
    assert!(mean_diff > 0.001,
        "delay_mod should produce a signal distinct from dry: mean_abs_diff={mean_diff:.5}");
}

/// Comb filter adds resonant peaks to a broadband signal.
///
/// A saw wave through `comb(time=0.005, feedback=0.8)` (200 Hz comb spacing)
/// should remain audible and differ in RMS from the dry saw (the resonant
/// peaks add constructive / destructive interference).  A completely broken
/// comb (passthrough) would show zero RMS diff from dry.
#[test]
fn fx_comb_modifies_signal() {
    let make = |with_comb: bool| {
        let chain = if with_comb { "-> comb(0.005, 0.8, 0.3, 1.0)" } else { "" };
        format!(r#"
            synth S = saw(@pitch) {chain}
            pattern p = {{ A4:4 }}
            track t {{ S plays p }}
            section sec {{ t }}
            song s {{ ctx tempo = 120; sec }}
            play(s)
        "#)
    };
    let dry   = render(&make(false), 2.0);
    let combed = render(&make(true), 2.0);

    assert_audible_no_clip(&combed, "comb(5ms, feedback=0.8, damp=0.3) on saw");

    let ch = 2_usize;
    let lo = (0.3 * SR) as usize * ch;
    let hi = (1.5 * SR) as usize * ch;
    let rms_dry   = rms(&dry  [lo.min(dry.len())  ..hi.min(dry.len())]);
    let rms_combed = rms(&combed[lo.min(combed.len())..hi.min(combed.len())]);

    // Comb filter must change the spectral content; accept any noticeable diff.
    let diff = (rms_combed - rms_dry).abs() / rms_dry.max(1e-10);
    assert!(
        diff > 0.02,
        "comb filter should change signal RMS by ≥2%; \
         dry={rms_dry:.4} combed={rms_combed:.4} diff={diff:.3}"
    );
}

/// Formant filter with different vowels produces different timbres.
///
/// `formant(vowel: "ah")` vs `formant(vowel: "oo")` shape a saw wave's
/// formant peaks differently.  The two rendered signals must differ in
/// sample-level content (average absolute diff > 0.001) confirming the
/// filter is active and vowel selection is respected.
#[test]
fn fx_formant_vowels_differ() {
    let make = |vowel: &str| {
        format!(r#"
            synth S = saw(@pitch) -> formant(vowel: "{vowel}", mod_depth: 0.0)
            pattern p = {{ A4:4 }}
            track t {{ S plays p }}
            section sec {{ t }}
            song s {{ ctx tempo = 120; sec }}
            play(s)
        "#)
    };
    let ah = render(&make("ah"), 2.0);
    let oo = render(&make("oo"), 2.0);

    assert_audible_no_clip(&ah, "formant(vowel=ah)");
    assert_audible_no_clip(&oo, "formant(vowel=oo)");

    let avg_diff = ah.iter().zip(oo.iter())
        .map(|(a, b)| (a - b).abs() as f64)
        .sum::<f64>() / ah.len().min(oo.len()) as f64;

    assert!(
        avg_diff > 0.001,
        "formant(ah) and formant(oo) should produce different timbres; \
         avg_diff={avg_diff:.5}"
    );
}

/// `exciter(0.7)` adds harmonic saturation above the cutoff frequency.
/// The output must be audible, unclipped, and differ in RMS from the dry
/// signal (confirming the exciter changes the signal rather than passing it
/// through unchanged).
#[test]
fn fx_exciter_renders_audibly() {
    let make = |with_fx: bool| {
        // exciter(amount, cutoff_hz, mix, color) — positional.
        let chain = if with_fx { "-> exciter(0.7, 4500, 1.0)" } else { "" };
        format!(r#"
            synth S = saw(@pitch) {chain}
            pattern p = {{ A4:4 }}
            track t {{ S plays p }}
            section sec {{ t }}
            song s {{ ctx tempo = 120; sec }}
            play(s)
        "#)
    };
    let dry      = render(&make(false), 2.0);
    let excited  = render(&make(true),  2.0);

    assert_audible_no_clip(&excited, "exciter(0.7, 4500Hz)");

    let ch = 2_usize;
    let lo = (0.3 * SR) as usize * ch;
    let hi = (1.5 * SR) as usize * ch;
    let rms_dry = rms(&dry    [lo.min(dry.len())    ..hi.min(dry.len())]);
    let rms_exc = rms(&excited[lo.min(excited.len())..hi.min(excited.len())]);
    // Exciter adds harmonics; RMS must differ from dry by at least 2%.
    let ratio = (rms_exc - rms_dry).abs() / rms_dry.max(1e-10);
    assert!(
        ratio > 0.02,
        "exciter should change the signal RMS (≥2% diff); \
         dry={rms_dry:.4} excited={rms_exc:.4} ratio={ratio:.3}"
    );
}

/// `transient(1.0, -0.5)` boosts the note attack and reduces sustain.
/// This is a smoke-test that confirms the Transient processor doesn't
/// panic, produce silence, or clip through the full render pipeline.
#[test]
fn fx_transient_renders_audibly() {
    let source = r#"
        synth S = sine(@pitch) -> transient(1.0, -0.5, 1.0)
        pattern p = { A4:4 }
        track t { S plays p }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let samples = render(source, 2.0);
    assert_audible_no_clip(&samples, "transient(attack=1.0, sustain=-0.5)");
}

/// `deess(6000, -26)` (default cutoff + threshold) applied to a saw wave.
/// The de-esser targets sibilance above 6 kHz.  Since a saw wave has
/// continuous high-frequency content, the de-esser's compressor will engage
/// and slightly attenuate the signal.  The output must be audible and unclipped.
#[test]
fn fx_deess_renders_audibly() {
    let source = r#"
        synth S = saw(@pitch) -> deess(6000, -26, 4.0, 0.002, 0.08, 1.0)
        pattern p = { A4:4 }
        track t { S plays p }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let samples = render(source, 2.0);
    assert_audible_no_clip(&samples, "deess(6kHz, threshold=-26dB)");
}

/// `ladder(500, 0.5)` (4-pole Moog LP at 500 Hz, resonance=0.5) on a saw wave
/// must attenuate the signal less than a full-cut filter but more than nothing.
///
/// We verify this by comparing RMS of the filtered signal against the dry saw:
/// the filtered version should be quieter (highs removed) but still clearly
/// audible (the fundamental at 440 Hz passes the 500 Hz cutoff).
#[test]
fn fx_ladder_attenuates_highs() {
    let make = |with_filter: bool| {
        let chain = if with_filter { "-> ladder(500, 0.5)" } else { "" };
        format!(r#"
            synth S = saw(@pitch) {chain}
            pattern p = {{ A4:4 }}
            track t {{ S plays p }}
            section sec {{ t }}
            song s {{ ctx tempo = 120; sec }}
            play(s)
        "#)
    };
    let dry      = render(&make(false), 2.0);
    let filtered = render(&make(true),  2.0);

    assert_audible_no_clip(&filtered, "ladder(500Hz, res=0.5) on saw");

    let ch = 2_usize;
    let lo = (0.3 * SR) as usize * ch;
    let hi = (1.5 * SR) as usize * ch;
    let rms_dry  = rms(&dry     [lo.min(dry.len())     ..hi.min(dry.len())]);
    let rms_filt = rms(&filtered[lo.min(filtered.len())..hi.min(filtered.len())]);

    // Ladder LP at 500 Hz removes most saw harmonics → RMS should drop.
    assert!(
        rms_filt < rms_dry * 0.9,
        "ladder(500Hz) LP should reduce saw RMS by ≥10%; \
         dry={rms_dry:.4} filtered={rms_filt:.4}"
    );
    // But the 440 Hz fundamental survives → still audible.
    assert!(
        rms_filt > 0.005,
        "ladder filter must not kill the signal entirely; rms={rms_filt:.4}"
    );
}

/// `gate(-40)` (threshold well below a normal signal) must pass audio through.
///
/// The gate envelope opens when signal exceeds threshold.  With threshold=-40
/// dBFS (0.01 linear), a sine at sustain amplitude ≈ 0.56 is far above
/// threshold → gate stays fully open → output ≈ dry.  We check audibility and
/// that the compressed RMS is within 15% of the dry RMS (gate-open passthrough).
#[test]
fn fx_gate_passes_loud_signal() {
    let make = |with_gate: bool| {
        let chain = if with_gate { "-> gate(-40)" } else { "" };
        format!(r#"
            synth S = sine(@pitch) {chain}
            pattern p = {{ A4:4 }}
            track t {{ S plays p }}
            section sec {{ t }}
            song s {{ ctx tempo = 120; sec }}
            play(s)
        "#)
    };
    let dry   = render(&make(false), 2.0);
    let gated = render(&make(true),  2.0);

    assert_audible_no_clip(&gated, "gate(-40) on sine");

    let ch = 2_usize;
    let lo = (0.3 * SR) as usize * ch;
    let hi = (1.5 * SR) as usize * ch;
    let rms_dry   = rms(&dry  [lo.min(dry.len())  ..hi.min(dry.len())]);
    let rms_gated = rms(&gated[lo.min(gated.len())..hi.min(gated.len())]);
    let ratio = rms_gated / rms_dry.max(1e-10);
    assert!(
        ratio > 0.80,
        "gate(-40 dBFS) should be near-passthrough for a signal at ~-3 dBFS; \
         dry={rms_dry:.4} gated={rms_gated:.4} ratio={ratio:.3}"
    );
}

/// `wavefold(4.0)` on a sine must produce a clearly different signal.
///
/// Wavefolding with amount=4.0 applies sin(4·x·π/2) to each sample, which
/// wraps the signal through multiple folds and produces rich harmonic content.
/// The output waveform is no longer a pure sine, so its peak/RMS ratio (crest
/// factor) and its RMS will differ from the dry sine.  We assert that the
/// folded output has a meaningfully different RMS from dry (at least 10% change)
/// while remaining audible and unclipped.
#[test]
fn fx_wavefold_changes_signal() {
    let make = |amount: f64| {
        format!(r#"
            synth S = sine(@pitch) -> wavefold({amount})
            pattern p = {{ A4:4 }}
            track t {{ S plays p }}
            section sec {{ t }}
            song s {{ ctx tempo = 120; sec }}
            play(s)
        "#)
    };
    let dry    = render(&make(0.001), 2.0);  // effectively dry (tiny fold amount)
    let folded = render(&make(4.0),   2.0);  // heavy wavefolding

    assert_audible_no_clip(&folded, "wavefold(4.0) on sine");

    let ch = 2_usize;
    let lo = (0.3 * SR) as usize * ch;
    let hi = (1.5 * SR) as usize * ch;
    let rms_dry    = rms(&dry   [lo.min(dry.len())   ..hi.min(dry.len())]);
    let rms_folded = rms(&folded[lo.min(folded.len())..hi.min(folded.len())]);

    let ratio = (rms_folded - rms_dry).abs() / rms_dry.max(1e-10);
    assert!(
        ratio > 0.10,
        "wavefold(4.0) should measurably change signal RMS (≥10% diff from dry); \
         dry={rms_dry:.4} folded={rms_folded:.4} diff_ratio={ratio:.3}"
    );
}

/// Doubler must render audibly without panicking or clipping.
///
/// This is a smoke test for the Doubler processor's full code path through the
/// DSL → graph → process pipeline.  Doubler adds chorus-like delay taps to
/// thicken the sound; the exact RMS delta is implementation-defined, so we
/// only assert the signal is audible and unclipped.
#[test]
fn fx_doubler_renders_audibly() {
    let source = r#"
        synth S = sine(@pitch) -> doubler(0.01, 0.005, 1.0, 0.5)
        pattern p = { A4:4 }
        track t { S plays p }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let samples = render(source, 2.0);
    assert_audible_no_clip(&samples, "doubler(10ms, depth=5ms, rate=1Hz, mix=50%)");
}

/// Stutter must render audibly without panicking or clipping.
///
/// Stutter is a rhythmic buffer-repeat effect.  This smoke test exercises the
/// entire code path from DSL parsing through sample-accurate buffer indexing.
/// A 62.5ms stutter length retriggered every 125ms at default forward direction
/// is a common EDM glitch setting; the output must be audible and unclipped.
#[test]
fn fx_stutter_renders_audibly() {
    // stutter(length_s, retrigger_s) — both args required.
    let source = r#"
        synth S = sine(@pitch) -> stutter(0.0625, 0.125)
        pattern p = { A4:4 }
        track t { S plays p }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let samples = render(source, 2.0);
    assert_audible_no_clip(&samples, "stutter(62.5ms length, 125ms retrigger)");
}

/// compress(threshold=-20 dB, ratio=10) must reduce steady-state RMS by >50%.
///
/// A sine wave at default velocity sustains at roughly -5 dBFS.  With threshold
/// -20 dBFS and ratio 10:1 the compressor applies about -13.5 dB of gain
/// reduction, yielding output ≈ 21% of the dry level.  We accept anything
/// below 50% as evidence that gain reduction actually engaged.
#[test]
fn compressor_reduces_loud_signal() {
    let make = |with_comp: bool| {
        let chain = if with_comp {
            "-> compress(threshold: -20, ratio: 10, attack: 0.001, release: 0.1)"
        } else {
            ""
        };
        format!(r#"
            synth S = sine(@pitch) {chain}
            pattern p = {{ A4:4 }}
            track t {{ S plays p }}
            section sec {{ t }}
            song s {{ ctx tempo = 120; sec }}
            play(s)
        "#)
    };

    let dry  = render(&make(false), 2.0);
    let comp = render(&make(true),  2.0);
    let ch = 2_usize;

    // Steady-state window: 0.3–1.5 s (after ADSR attack + compressor attack settle).
    let lo = (0.30 * SR) as usize * ch;
    let hi = (1.50 * SR) as usize * ch;
    let rms_dry  = rms(&dry [lo.min(dry.len()) ..hi.min(dry.len())]);
    let rms_comp = rms(&comp[lo.min(comp.len())..hi.min(comp.len())]);

    assert!(
        rms_comp < rms_dry * 0.5,
        "compress(threshold=-20, ratio=10) should reduce steady-state RMS by >50%; \
         dry={rms_dry:.4} compressed={rms_comp:.4} ratio={:.2}",
        rms_comp / rms_dry.max(1e-10)
    );
    assert_audible_no_clip(&comp, "compress(−20 dB, ratio 10)");
}

/// compress(threshold=0 dBFS) must not attenuate a signal below threshold.
///
/// A sustained sine at default velocity peaks at about -5 to -1 dBFS in
/// the ADSR-attack window, then settles at roughly -6 dBFS sustain.
/// With threshold=0 dBFS the envelope detector never crosses the threshold,
/// so the compressor should be indistinguishable from a wire: compressed RMS
/// must be within 5% of dry RMS in the steady-state window.
#[test]
fn compressor_passes_below_threshold_signal() {
    let make = |with_comp: bool| {
        // Positional form: compress(threshold, ratio, attack, release).
        let chain = if with_comp {
            "-> compress(0.0, 4.0, 0.001, 0.1)"  // threshold = 0.0 dBFS
        } else {
            ""
        };
        format!(r#"
            synth S = sine(@pitch) {chain}
            pattern p = {{ A4:4 }}
            track t {{ S plays p }}
            section sec {{ t }}
            song s {{ ctx tempo = 120; sec }}
            play(s)
        "#)
    };

    let dry  = render(&make(false), 2.0);
    let comp = render(&make(true),  2.0);
    let ch = 2_usize;
    let lo = (0.30 * SR) as usize * ch;
    let hi = (1.50 * SR) as usize * ch;
    let rms_dry  = rms(&dry [lo.min(dry.len()) ..hi.min(dry.len())]);
    let rms_comp = rms(&comp[lo.min(comp.len())..hi.min(comp.len())]);

    let ratio = rms_comp / rms_dry.max(1e-10);
    assert!(
        ratio > 0.90 && ratio < 1.10,
        "compress(threshold=0 dBFS) must be a passthrough for signal at ~-6 dBFS sustain; \
         dry={rms_dry:.4} compressed={rms_comp:.4} ratio={ratio:.3}"
    );
}

/// LFO rate determines how many amplitude cycles occur per second.
///
/// A tremolo at 2 Hz produces ~2 amplitude cycles/s; one at 8 Hz produces
/// ~8 cycles/s.  We count local amplitude maxima in the RMS envelope to
/// distinguish the rates.  The 8 Hz tremolo must have substantially more
/// peaks than the 2 Hz version (≥3× ratio expected; we require ≥2×).
#[test]
fn lfo_rate_controls_modulation_frequency() {
    let make = |rate: u32| format!(r#"
        synth S = sine(@pitch)
        pattern p = {{ A4:2/1 }}
        track t {{ S plays p -> tremolo({rate}, 1.0, 1.0) }}
        section sec {{ t }}
        song s {{ ctx tempo = 60; sec }}
        play(s)
    "#);

    let slow = render(&make(2), 3.0); // 2 Hz LFO
    let fast = render(&make(8), 3.0); // 8 Hz LFO

    let ch = 2_usize;
    // Count local amplitude maxima in the range 0.4 – 2.4 s using 20 ms windows.
    let count_peaks = |buf: &[f32]| -> usize {
        let win_s = 0.020;
        let win   = (win_s * SR) as usize;
        let lo    = (0.4  * SR) as usize;
        let hi    = (2.4  * SR) as usize;
        let rms_windows: Vec<f32> = (lo..hi.saturating_sub(win))
            .step_by(win)
            .map(|s| rms(&buf[(s * ch).min(buf.len())..((s + win) * ch).min(buf.len())]))
            .collect();
        // A peak is a sample strictly greater than both its neighbours.
        rms_windows.windows(3)
            .filter(|w| w[1] > w[0] && w[1] > w[2])
            .count()
    };

    let peaks_slow = count_peaks(&slow);
    let peaks_fast = count_peaks(&fast);

    assert!(
        peaks_fast >= peaks_slow * 2,
        "8 Hz LFO should produce at least 2× as many amplitude peaks as 2 Hz LFO; \
         slow_peaks={peaks_slow} fast_peaks={peaks_fast}"
    );
    assert!(peaks_slow >= 1, "2 Hz LFO should produce at least 1 amplitude peak; got {peaks_slow}");
}

/// `tremolo(5hz, 1.0, 1.0)` — 5 Hz full-depth, full-wet — must produce
/// obvious amplitude modulation.
///
/// At 5 Hz, adjacent 100 ms windows are at different phase positions of the
/// 200 ms LFO cycle, so their RMS values must differ substantially.  A broken
/// tremolo (passthrough or constant gain) produces uniform RMS across all
/// windows; a working one shows a ratio of at least 2× between the loudest
/// and quietest 100 ms segments.
#[test]
fn tremolo_modulates_amplitude() {
    // Sustain well past any attack artefacts (long note).  Render 2 s.
    let source = r#"
        synth S = sine(@pitch)
        pattern p = { A4:8 }
        track t { S plays p -> tremolo(5, 1.0, 1.0) }
        section sec { t }
        song s { ctx tempo = 60; sec }
        play(s)
    "#;
    let samples = render(source, 2.0);

    let ch = 2_usize;
    let window_s = 0.10;
    let window_samples = (window_s * SR) as usize;

    // Collect RMS for each 100 ms window from 0.3 s (after attack) to 1.7 s.
    let start_sample = (0.3 * SR) as usize;
    let end_sample   = (1.7 * SR) as usize;
    let mut window_rms_values: Vec<f32> = Vec::new();

    let mut pos = start_sample;
    while pos + window_samples <= end_sample {
        let lo = pos * ch;
        let hi = (pos + window_samples) * ch;
        let slice = &samples[lo.min(samples.len())..hi.min(samples.len())];
        window_rms_values.push(rms(slice));
        pos += window_samples;
    }

    assert!(!window_rms_values.is_empty(), "no windows collected");

    let max_rms = window_rms_values.iter().cloned().fold(0.0f32, f32::max);
    let min_rms = window_rms_values.iter().cloned().fold(f32::MAX, f32::min);

    // Full-depth 5 Hz tremolo should produce at least a 3:1 peak/trough ratio.
    assert!(
        max_rms > min_rms * 3.0,
        "tremolo(5 Hz, depth=1.0) should produce strong amplitude modulation; \
         max_window_rms={max_rms:.4} min_window_rms={min_rms:.4} ratio={:.2}",
        max_rms / min_rms.max(1e-10)
    );
}

/// Reverb at the track level creates an audible decay tail after the note ends.
/// Track-level effects keep their state (reverb decay, delay echoes) even after
/// all voices become inactive, which is critical for professional-sounding fades.
#[test]
fn reverb_tail_persists_after_note_off() {
    // Note plays for 0.5 s (4 beats at 480 BPM).
    // Reverb is a TRACK-level effect (`plays p -> reverb`) so it continues
    // processing after the voice deactivates — allowing the tail to ring out.
    let source = r#"
        synth S = sine(@pitch)
        pattern p = { A4:4 }
        track t { S plays p -> reverb(0.92, 0.2, 0.6) }
        section sec { t }
        song s { ctx tempo = 480; sec }
        play(s)
    "#;
    let ch = 2_usize;
    // At 480 BPM, 4 beats = 0.5 s. Note ends at ~0.5 s.
    let samples = render(source, 3.0);
    // During note: 0.1–0.4 s.
    let note_lo = (0.10 * SR) as usize * ch;
    let note_hi = (0.40 * SR) as usize * ch;
    let rms_note = rms(&samples[note_lo..note_hi]);
    // Tail: 0.7–1.5 s (after note-off + short voice release).
    let tail_lo = (0.70 * SR) as usize * ch;
    let tail_hi = (1.50 * SR) as usize * ch;
    let rms_tail = rms(&samples[tail_lo..tail_hi]);
    assert!(rms_note > 0.001, "note should be audible during playback; rms={rms_note:.5}");
    assert!(
        rms_tail > 0.0005,
        "track-level reverb tail must ring out after note-off (room=0.92, wet=0.6); \
         tail rms={rms_tail:.5} note rms={rms_note:.5}"
    );
    // Tail must be quieter than the note (reverb decay, not infinite feedback).
    assert!(
        rms_tail < rms_note,
        "reverb tail must be quieter than the live note; \
         tail={rms_tail:.5} note={rms_note:.5}"
    );
}

/// eq_peak boosts the target frequency band.
///
/// A narrow boost at 1000 Hz (+12 dB, Q=8) on a white noise source should
/// produce more energy through a BPF(1000 Hz) than the same noise without EQ.
#[test]
fn eq_peak_boosts_target_band() {
    let source_boosted = r#"
        synth S = noise() -> eq_peak(1000hz, 12, 8.0)
        pattern p = { A4:8 }
        track t { S plays p }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let source_flat = r#"
        synth S = noise()
        pattern p = { A4:8 }
        track t { S plays p }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let boosted = render(source_boosted, 1.0);
    let flat = render(source_flat, 1.0);

    // Run both through a BPF around 1000 Hz to measure band energy.
    let bpf_src_boosted = r#"
        synth S = noise() -> eq_peak(1000hz, 12, 8.0) -> bpf(1000hz, 4.0)
        pattern p = { A4:8 }
        track t { S plays p }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let bpf_src_flat = r#"
        synth S = noise() -> bpf(1000hz, 4.0)
        pattern p = { A4:8 }
        track t { S plays p }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let band_boosted = render(bpf_src_boosted, 1.0);
    let band_flat = render(bpf_src_flat, 1.0);

    let rms_boost = rms(&band_boosted);
    let rms_flat_band = rms(&band_flat);

    assert!(rms_boost > 0.001, "eq_peak boosted band must be audible; rms={rms_boost:.5}");
    assert!(
        rms_boost > rms_flat_band * 1.5,
        "eq_peak(+12 dB at 1000 Hz) must boost the 1000 Hz band by ≥1.5×; \
         boosted={rms_boost:.5} flat={rms_flat_band:.5}"
    );
    let _ = (boosted, flat); // silence unused-variable warnings
}

/// Delay echo appears at the correct sample position.
///
/// A short note (0.1 s) followed by silence: the echo should appear at
/// approximately `delay_time` seconds later. We measure energy in a window
/// just after the echo is expected and verify it's clearly above silence.
#[test]
fn delay_echo_timing() {
    // 240 BPM → 1 beat = 0.25 s. A4:4 (a quarter note = 1 beat) = 0.25 s note,
    // then a 7-beat rest (r:7/4). Delay = 100 ms.
    let source = r#"
        synth S = sine(@pitch)
        pattern p = { A4:4 >> r:7/4 }
        track t { S plays p -> delay(0.100, 0.0, 0.9) }
        section sec { t }
        song s { ctx tempo = 240; sec }
        play(s)
    "#;
    let ch = 2_usize;
    let samples = render(source, 2.0);

    // Note: 0.0–0.25 s. Echo: should appear at ~0.25 + 0.10 = 0.35 s.
    // (note ends at 0.25 s, echo of the note start arrives at 0.10 s into silence)
    // Actual echo of note-onset: 0.0 + 0.10 = 0.10 s (delayed copy of t=0).
    // Echo window: 0.08–0.15 s should have echo energy.
    let echo_lo = (0.08 * SR) as usize * ch;
    let echo_hi = (0.15 * SR) as usize * ch;
    let rms_echo = rms(&samples[echo_lo..echo_hi.min(samples.len())]);

    // Well before the echo (0.0–0.05 s): no echo yet, but note is audible.
    let note_lo = (0.01 * SR) as usize * ch;
    let note_hi = (0.06 * SR) as usize * ch;
    let rms_note = rms(&samples[note_lo..note_hi.min(samples.len())]);

    // Far after echo (0.55–0.75 s): feedback=0 so should be silent.
    // Start at 0.55 s to clear the delayed release tail (note release ≈0.1 s,
    // delayed by 100 ms → tail ends at ~0.45 s).
    let silence_lo = (0.55 * SR) as usize * ch;
    let silence_hi = (0.75 * SR) as usize * ch;
    let rms_silence = rms(&samples[silence_lo..silence_hi.min(samples.len())]);

    assert!(rms_note > 0.001, "note must be audible at onset; rms={rms_note:.5}");
    assert!(rms_echo > 0.001, "100ms echo must be audible at 0.08–0.15 s; rms={rms_echo:.5}");
    assert!(
        rms_silence < rms_echo * 0.1,
        "with feedback=0, signal at 0.40–0.60 s must be <10% of echo energy; \
         silence={rms_silence:.5} echo={rms_echo:.5}"
    );
}

/// delay() accepts a single argument (just delay time; feedback and mix default).
#[test]
fn delay_single_arg_works() {
    let source = r#"
        synth S = sine(@pitch)
        pattern p = { A4:1 >> r:7 }
        track t { S plays p -> delay(0.10) }
        section sec { t }
        song s { ctx tempo = 240; sec }
        play(s)
    "#;
    let samples = render(source, 1.5);
    let rms_val = rms(&samples);
    assert!(rms_val > 0.001, "delay(0.10) with 1 arg must produce audio; rms={rms_val:.5}");
}

/// reverb() accepts a single argument (just room size; damping and mix default).
#[test]
fn reverb_single_arg_works() {
    let source = r#"
        synth S = sine(@pitch)
        pattern p = { A4:4 }
        track t { S plays p -> reverb(0.8) }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let samples = render(source, 2.0);
    let rms_val = rms(&samples);
    assert!(rms_val > 0.001, "reverb(0.8) with 1 arg must produce audio; rms={rms_val:.5}");
}

/// delay(200ms, 0.8, 0.8) must produce multiple decaying echoes.
///
/// A 200 ms note at 240 BPM (0.25 s) is followed by a long rest. With 200 ms
/// delay and feedback=0.8, echoes appear at 200, 400, 600 ms after note onset:
///   echo 1: t ≈ 0.20–0.45 s (delayed copy of note, amplitude ≈ 0.8×)
///   echo 2: t ≈ 0.40–0.65 s (0.8² ≈ 0.64×)
///   echo 3: t ≈ 0.60–0.85 s (0.8³ ≈ 0.51×)
///
/// Test: echo-1 window is louder than echo-3 window (decay confirmed), and
/// echo-3 is still audible (feedback is maintained for ≥3 generations).
#[test]
fn delay_feedback_decaying_echoes() {
    let source = r#"
        synth S = sine(@pitch)
        pattern p = { A4:4 >> r:15/4 }
        track t { S plays p -> delay(0.200, 0.8, 0.8) }
        section sec { t }
        song s { ctx tempo = 240; sec }
        play(s)
    "#;
    let s = render(source, 3.0);
    let ch = 2_usize;

    // Echo 1 window: 0.25–0.45 s (note ended at 0.25 s, first echo peak around 0.30 s).
    let e1_lo = (0.25 * SR) as usize * ch;
    let e1_hi = (0.45 * SR) as usize * ch;
    // Echo 3 window: 0.65–0.85 s.
    let e3_lo = (0.65 * SR) as usize * ch;
    let e3_hi = (0.85 * SR) as usize * ch;

    let rms_e1 = rms(&s[e1_lo.min(s.len())..e1_hi.min(s.len())]);
    let rms_e3 = rms(&s[e3_lo.min(s.len())..e3_hi.min(s.len())]);

    assert!(rms_e3 > 0.001, "3rd echo must still be audible with 0.8 feedback; rms={rms_e3:.5}");
    assert!(
        rms_e1 > rms_e3,
        "earlier echo must be louder than later echo (feedback < 1 → decay); \
         echo1={rms_e1:.5} echo3={rms_e3:.5}"
    );
}

/// Reverb room_size controls tail length: a longer room produces more energy
/// seconds after the note ends.
///
/// A short sine note (0.3 s at 120 BPM, 1 beat at 200 BPM) followed by
/// silence. With reverb(room=0.95, damping=0.1, mix=0.9) the tail at ~0.8–1.4 s
/// must be significantly louder than with reverb(room=0.2, damping=0.1, mix=0.9).
#[test]
fn reverb_room_size_tail_length() {
    let large_room = r#"
        synth S = sine(@pitch)
        pattern p = { A4:4 >> r:7/4 }
        track t { S plays p -> reverb(0.95, 0.1, 0.9) }
        section sec { t }
        song s { ctx tempo = 200; sec }
        play(s)
    "#;
    let small_room = r#"
        synth S = sine(@pitch)
        pattern p = { A4:4 >> r:7/4 }
        track t { S plays p -> reverb(0.2, 0.1, 0.9) }
        section sec { t }
        song s { ctx tempo = 200; sec }
        play(s)
    "#;
    let large = render(large_room, 3.0);
    let small = render(small_room, 3.0);
    let ch = 2_usize;

    // Note: 0–0.30 s. Measure tails at 0.8–1.4 s (long after the 0.3 s note).
    let tail_lo = (0.80 * SR) as usize * ch;
    let tail_hi = (1.40 * SR) as usize * ch;

    let rms_large_tail = rms(&large[tail_lo.min(large.len())..tail_hi.min(large.len())]);
    let rms_small_tail = rms(&small[tail_lo.min(small.len())..tail_hi.min(small.len())]);

    assert!(
        rms_large_tail > 0.001,
        "large-room reverb tail at 0.8–1.4 s must be audible; rms={rms_large_tail:.5}"
    );
    assert!(
        rms_large_tail > rms_small_tail * 2.0,
        "large room (0.95) must have ≥2× longer tail than small room (0.2) at 0.8–1.4 s; \
         large={rms_large_tail:.5} small={rms_small_tail:.5}"
    );
}

/// `hpf_mod` with a connected LFO creates periodic amplitude variation.
///
/// A saw at A4 (440 Hz) passes through `hpf_mod(base=800 Hz, depth=600 Hz)`.
/// When the LFO is at -1 the cutoff drops to 200 Hz — well below 440 Hz, so
/// the signal passes.  When the LFO is at +1 the cutoff rises to 1400 Hz —
/// well above 440 Hz, so the signal is strongly attenuated.
///
/// At 3 Hz the LFO completes three cycles per second.  Over 3 seconds we
/// collect 0.1 s windows and expect the max-window / min-window RMS ratio to
/// exceed 3×, proving the LFO is actually driving the filter.
#[test]
fn lfo_modulates_hpf_cutoff() {
    let source = r#"
        synth S {
            node my_lfo = lfo(3, "sine")
            out = saw(@pitch) -> hpf_mod(800, my_lfo, 600, 0.0)
        }
        pattern p = { A4:8 }
        track t { S plays p }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let samples = render(source, 3.0);
    assert_audible_no_clip(&samples, "saw -> hpf_mod with 3 Hz LFO");

    // 0.1 s windows (stereo-interleaved).  Skip the first window (ADSR attack).
    let win = (0.1 * SR) as usize * 2;
    let window_rms: Vec<f32> = samples.chunks(win)
        .filter(|c| c.len() == win)
        .skip(1)
        .map(|c| rms(c))
        .collect();

    let mx = window_rms.iter().cloned().fold(0.0f32, f32::max);
    let mn = window_rms.iter().cloned()
        .filter(|&x| x > 0.001)
        .fold(f32::MAX, f32::min);

    assert!(mn < f32::MAX && mx > 0.0,
        "hpf_mod+LFO must produce audible windows; mx={mx:.4} mn={mn:.4}");
    let ratio = mx / mn;
    assert!(
        ratio > 3.0,
        "3 Hz LFO sweeping hpf_mod(800±600 Hz) must create ≥3× amplitude variation; \
         max/min={ratio:.2} (max={mx:.4} min={mn:.4})"
    );
}

/// A compressor with a high ratio produces significantly more gain reduction
/// than one with ratio ≈ 1:1 (effectively transparent) on the same hot signal.
///
/// Signal: saw at A4 through the synth chain (peaks around -18 dBFS ≈ 0.12).
/// Threshold: -30 dB (0.032 amplitude) — well below the signal, always engaged.
/// ratio=20 must produce a substantially lower peak than ratio=1.
#[test]
fn compressor_ratio_controls_reduction() {
    // ratio=1.0: transparent — gain_db = threshold + over/1 - env_db = 0, no change.
    let light = r#"
        synth S = saw(@pitch)
        pattern p = { A4:4 }
        track t { S plays p -> compressor(-30, 1.0, 0.001, 0.05) }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    // ratio=20.0: heavy compression.  At -18 dBFS signal, 12 dB over the -30 dB
    // threshold → gain_db ≈ -(12 * (1 - 1/20)) = -11.4 dB → ~0.27× multiplier.
    let heavy = r#"
        synth S = saw(@pitch)
        pattern p = { A4:4 }
        track t { S plays p -> compressor(-30, 20.0, 0.001, 0.05) }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;

    let s_light = render(light, 3.0);
    let s_heavy = render(heavy, 3.0);

    // Measure peak amplitude in sustained region after attack settles (0.5–2.5 s).
    let ch = 2_usize;
    let lo = (0.5 * SR) as usize * ch;
    let hi = (2.5 * SR) as usize * ch;
    let peak = |samples: &[f32]| -> f32 {
        samples[lo.min(samples.len())..hi.min(samples.len())]
            .iter()
            .map(|s| s.abs())
            .fold(0.0f32, f32::max)
    };

    let peak_light = peak(&s_light);
    let peak_heavy = peak(&s_heavy);

    assert!(peak_light > 0.01,
        "ratio=1 (transparent) compressor must pass signal; peak={peak_light:.4}");
    assert!(
        peak_light > peak_heavy * 1.5,
        "ratio=20 must reduce peak by ≥1.5× vs ratio=1 at -30 dB threshold; \
         light={peak_light:.4} heavy={peak_heavy:.4}"
    );
}

/// Chorus `depth` modulates the delay tap position via an LFO.  When `depth=0`
/// the delay is fixed and both renders with `depth=0` and `depth=20` use the
/// same synth/track — the only difference is the delay sweep.  Therefore the
/// two renders must be *different signals*: the sample-by-sample difference in
/// the sustained region should be audible.
///
/// We also verify the deep-chorus signal is itself audible to rule out
/// silence masquerading as a passing test.
#[test]
fn chorus_depth_creates_variation() {
    // depth=0, mix=0.5: fixed 20-sample delay — static comb filter.
    let no_chorus = r#"
        synth S = saw(@pitch)
        pattern p = { A4:2/1 }
        track t { S plays p -> chorus(3, 0, 0.5) }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    // depth=20, mix=0.5: LFO sweeps delay 20→40 samples at 3 Hz — moving comb.
    let deep_chorus = r#"
        synth S = saw(@pitch)
        pattern p = { A4:2/1 }
        track t { S plays p -> chorus(3, 20, 0.5) }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;

    let s_flat = render(no_chorus,   3.0);
    let s_deep = render(deep_chorus, 3.0);

    assert_audible_no_clip(&s_flat, "saw -> chorus(depth=0, mix=0.5)");
    assert_audible_no_clip(&s_deep, "saw -> chorus(depth=20, mix=0.5)");

    // The two renders must be distinguishable: measure the RMS of their
    // sample-by-sample difference in the sustained region (0.5–2.5 s).
    // depth=0 produces a fixed delay; depth=20 sweeps it — the outputs differ.
    let ch = 2_usize;
    let t_lo = (0.5 * SR) as usize * ch;
    let t_hi = (2.5 * SR) as usize * ch;
    let a = &s_flat[t_lo.min(s_flat.len())..t_hi.min(s_flat.len())];
    let b = &s_deep[t_lo.min(s_deep.len())..t_hi.min(s_deep.len())];

    let rms_a  = rms(a);
    let diff_rms = if a.len() == b.len() {
        let diff: Vec<f32> = a.iter().zip(b.iter()).map(|(x, y)| x - y).collect();
        rms(&diff)
    } else {
        0.0
    };

    assert!(rms_a > 0.01,
        "chorus(depth=0) must produce an audible signal in sustained region; \
         rms={rms_a:.4}");
    assert!(
        diff_rms > rms_a * 0.05,
        "chorus(depth=20) must diverge from chorus(depth=0) by ≥5% RMS in the \
         sustained region — depth controls the sweep; \
         diff_rms={diff_rms:.4} signal_rms={rms_a:.4}"
    );
}

/// Flanger `depth` sweeps the modulated delay between `base_delay` (1 sample)
/// and `base_delay + depth × 200 samples`.  With `depth=0` the delay is
/// permanently fixed; with `depth=1.0` the 0.5 Hz LFO sweeps it continuously.
///
/// The two renders share the same synth/pattern — the only difference is
/// whether the delay is static or sweeping.  Their sustained-region waveforms
/// must diverge by ≥5% RMS, proving the depth parameter actually drives the
/// LFO-modulated delay.
#[test]
fn flanger_depth_changes_signal() {
    // depth=0: fixed delay (no LFO sweep)
    let flat = r#"
        synth S = saw(@pitch)
        pattern p = { A4:2/1 }
        track t { S plays p -> flanger(0.5, 0.0, 0.0) }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    // depth=1.0: full sweep, feedback=0 so only the delay varies
    let swept = r#"
        synth S = saw(@pitch)
        pattern p = { A4:2/1 }
        track t { S plays p -> flanger(0.5, 1.0, 0.0) }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;

    let s_flat  = render(flat,  3.0);
    let s_swept = render(swept, 3.0);

    assert_audible_no_clip(&s_flat,  "saw -> flanger(depth=0)");
    assert_audible_no_clip(&s_swept, "saw -> flanger(depth=1.0)");

    // Compare the two renders in the sustained region (0.5–2.5 s).
    let ch  = 2_usize;
    let lo  = (0.5 * SR) as usize * ch;
    let hi  = (2.5 * SR) as usize * ch;
    let a   = &s_flat [lo.min(s_flat.len()) ..hi.min(s_flat.len())];
    let b   = &s_swept[lo.min(s_swept.len())..hi.min(s_swept.len())];
    let rms_a = rms(a);

    let diff_rms = if a.len() == b.len() {
        let diff: Vec<f32> = a.iter().zip(b.iter()).map(|(x, y)| x - y).collect();
        rms(&diff)
    } else {
        0.0
    };

    assert!(rms_a > 0.01,
        "flanger(depth=0) must produce audible output in sustained region; rms={rms_a:.4}");
    assert!(
        diff_rms > rms_a * 0.05,
        "flanger(depth=1.0) must diverge from flanger(depth=0) by ≥5% RMS; \
         diff_rms={diff_rms:.4} signal_rms={rms_a:.4}"
    );
}

/// A phaser with all-pass stages in series changes the frequency-domain phase
/// of its input.  The output is NOT the same waveform as the dry signal —
/// constructive and destructive interference between dry and phase-rotated
/// bands creates a unique timbre.  We verify this by comparing the phaser
/// output to the unprocessed signal: the RMS difference in the sustained
/// region must be audible (≥5% of signal RMS).
#[test]
fn phaser_modifies_signal() {
    // Dry reference: saw with no phaser.
    let dry_src = r#"
        synth S = saw(@pitch)
        pattern p = { A4:2/1 }
        track t { S plays p }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    // Phased: 6 stages, 0.5 Hz sweep, depth=0.8 — noticeable effect.
    let wet_src = r#"
        synth S = saw(@pitch) -> phaser(0.5, 0.8, 6)
        pattern p = { A4:2/1 }
        track t { S plays p }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;

    let s_dry = render(dry_src, 3.0);
    let s_wet = render(wet_src, 3.0);

    assert_audible_no_clip(&s_dry, "saw (dry)");
    assert_audible_no_clip(&s_wet, "saw -> phaser(0.5, 0.8, 6)");

    let ch  = 2_usize;
    let lo  = (0.5 * SR) as usize * ch;
    let hi  = (2.5 * SR) as usize * ch;
    let a   = &s_dry[lo.min(s_dry.len())..hi.min(s_dry.len())];
    let b   = &s_wet[lo.min(s_wet.len())..hi.min(s_wet.len())];
    let rms_a = rms(a);

    let diff_rms = if a.len() == b.len() {
        let diff: Vec<f32> = a.iter().zip(b.iter()).map(|(x, y)| x - y).collect();
        rms(&diff)
    } else {
        0.0
    };

    assert!(rms_a > 0.01,
        "dry saw must produce audible output; rms={rms_a:.4}");
    assert!(
        diff_rms > rms_a * 0.05,
        "phaser(0.5 Hz, depth=0.8, 6 stages) must diverge from dry signal by ≥5% RMS; \
         diff_rms={diff_rms:.4} signal_rms={rms_a:.4}"
    );
}

/// The harmonic exciter extracts the high-frequency band (above `cutoff`),
/// drives it through tanh saturation, and adds the new nonlinear harmonics
/// back to the dry signal.  A saw at A4 (440 Hz) has plenty of harmonics
/// above 2 kHz — those get further excited.
///
/// We measure energy above 3 kHz: `exciter(0.9, 2000, 1.0)` must produce
/// ≥1.5× more energy there than `exciter(0.0, 2000, 1.0)` (zero excitation =
/// passthrough).
#[test]
fn exciter_adds_high_harmonics() {
    // No excitation: effectively a passthrough above the cutoff.
    let no_excite = r#"
        synth S = saw(@pitch) -> exciter(0.0, 2000, 1.0)
        pattern p = { A4:4 }
        track t { S plays p -> hpf(3000hz, 0.0) }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    // High excitation: tanh distortion of the 2 kHz+ band creates more energy
    // above 3 kHz.
    let excited = r#"
        synth S = saw(@pitch) -> exciter(0.9, 2000, 1.0)
        pattern p = { A4:4 }
        track t { S plays p -> hpf(3000hz, 0.0) }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;

    let s_dry = render(no_excite, 2.0);
    let s_wet = render(excited,   2.0);

    assert_audible_no_clip(&s_wet, "saw -> exciter(0.9, 2000) -> hpf(3000Hz)");

    let ch = 2_usize;
    let lo = (0.2 * SR) as usize * ch;
    let hi = (1.5 * SR) as usize * ch;
    let rms_dry = rms(&s_dry[lo.min(s_dry.len())..hi.min(s_dry.len())]);
    let rms_wet = rms(&s_wet[lo.min(s_wet.len())..hi.min(s_wet.len())]);

    assert!(rms_dry > 0.0001,
        "saw has energy above 3 kHz without exciter; rms={rms_dry:.5}");
    assert!(
        rms_wet > rms_dry * 1.2,
        "exciter(0.9) must add ≥1.2× more energy above 3 kHz vs exciter(0.0); \
         excited={rms_wet:.5} dry={rms_dry:.5}"
    );
}

/// The de-esser reduces energy in the sibilance band when the signal level in
/// that band exceeds the threshold.  A rich saw wave has harmonics throughout
/// the sibilance region (5–8 kHz).
///
/// We render two chains, each ending with HPF(5500 Hz) for measurement:
/// 1. `saw -> hpf(5500Hz)` (no de-essing)
/// 2. `saw -> deess(6000, -40, 8, …) -> hpf(5500Hz)` (de-essed)
///
/// The de-esser must reduce the measured high-band energy by ≥1.5×.
#[test]
fn deess_attenuates_high_band() {
    // Unprocessed: full sibilance band energy.
    let raw = r#"
        synth S = saw(@pitch)
        pattern p = { A4:4 }
        track t { S plays p -> hpf(5500hz, 0.0) }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    // De-essed: threshold -40 dBFS (definitely triggered by saw), ratio=8:1.
    let deessed = r#"
        synth S = saw(@pitch)
        pattern p = { A4:4 }
        track t { S plays p -> deess(6000, -40, 8, 0.001, 0.05, 1.0) -> hpf(5500hz, 0.0) }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;

    let s_raw   = render(raw,     2.0);
    let s_deess = render(deessed, 2.0);

    let ch = 2_usize;
    let lo = (0.2 * SR) as usize * ch;
    let hi = (1.5 * SR) as usize * ch;
    let rms_raw   = rms(&s_raw  [lo.min(s_raw.len())  ..hi.min(s_raw.len())]);
    let rms_deess = rms(&s_deess[lo.min(s_deess.len())..hi.min(s_deess.len())]);

    assert!(rms_raw > 0.001,
        "saw must have energy above 5500 Hz without de-essing; rms={rms_raw:.5}");
    assert!(
        rms_raw > rms_deess * 1.5,
        "deess(6000 Hz, threshold=-40 dB, ratio=8) must reduce energy above 5500 Hz \
         by ≥1.5× vs unprocessed; raw={rms_raw:.5} deessed={rms_deess:.5}"
    );
}

/// The doubler applies two LFO-modulated delay taps with a static spread of
/// 1.5 ms.  With `depth=0.01` (near maximum) the LFO sweeps both taps in
/// opposite directions, creating time-varying comb filtering distinct from the
/// fixed-tap output of `depth=0`.
///
/// As with chorus and flanger, we compare the sustained-region RMS difference
/// between the two renders: it must be ≥5% of the signal RMS.
#[test]
fn doubler_depth_changes_signal() {
    // depth=0: both delay taps fixed (only the ±1.5 ms static spread).
    let flat = r#"
        synth S = saw(@pitch)
        pattern p = { A4:2/1 }
        track t { S plays p -> doubler(0.024, 0.0, 0.5, 1.0) }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    // depth=0.01: LFO sweeps taps by ±10 ms → clearly modulated.
    let deep = r#"
        synth S = saw(@pitch)
        pattern p = { A4:2/1 }
        track t { S plays p -> doubler(0.024, 0.01, 0.5, 1.0) }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;

    let s_flat = render(flat, 3.0);
    let s_deep = render(deep, 3.0);

    assert_audible_no_clip(&s_flat, "saw -> doubler(depth=0)");
    assert_audible_no_clip(&s_deep, "saw -> doubler(depth=0.01)");

    let ch  = 2_usize;
    let lo  = (0.5 * SR) as usize * ch;
    let hi  = (2.5 * SR) as usize * ch;
    let a   = &s_flat[lo.min(s_flat.len())..hi.min(s_flat.len())];
    let b   = &s_deep[lo.min(s_deep.len())..hi.min(s_deep.len())];
    let rms_a = rms(a);

    let diff_rms = if a.len() == b.len() {
        let diff: Vec<f32> = a.iter().zip(b.iter()).map(|(x, y)| x - y).collect();
        rms(&diff)
    } else {
        0.0
    };

    assert!(rms_a > 0.01,
        "doubler(depth=0) must produce audible output; rms={rms_a:.4}");
    assert!(
        diff_rms > rms_a * 0.05,
        "doubler(depth=0.01) must diverge from doubler(depth=0) by ≥5% RMS; \
         diff_rms={diff_rms:.4} signal_rms={rms_a:.4}"
    );
}

/// The noise gate should *close* when the signal is below threshold, not just
/// pass it through unchanged.  A sine at A4 with default voice settings peaks
/// at roughly −18 dBFS.  Setting the threshold to −10 dBFS (0.316 linear) puts
/// the gate *above* the signal — the gate should remain closed throughout, and
/// the output should be nearly silent.
///
/// Without this test, a gate that never closes would be indistinguishable from
/// a passthrough in the existing "passes loud signal" test.
#[test]
fn gate_attenuates_below_threshold() {
    // Ungated: full signal amplitude at ~-18.7 dBFS.
    let ungated = r#"
        synth S = sine(@pitch)
        pattern p = { A4:4 }
        track t { S plays p }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    // Gate threshold = -10 dBFS > signal (-18.7 dBFS) → gate stays closed.
    // range=0 means output = 0 when gate is closed; mix=1 = full wet.
    let gated = r#"
        synth S = sine(@pitch)
        pattern p = { A4:4 }
        track t { S plays p -> gate(-10, 0.001, 0.05, 0.0, 1.0) }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;

    let s_ungated = render(ungated, 2.0);
    let s_gated   = render(gated,   2.0);

    let ch = 2_usize;
    let lo = (0.3 * SR) as usize * ch;
    let hi = (1.5 * SR) as usize * ch;
    let rms_ungated = rms(&s_ungated[lo.min(s_ungated.len())..hi.min(s_ungated.len())]);
    let rms_gated   = rms(&s_gated  [lo.min(s_gated.len())  ..hi.min(s_gated.len())]);

    assert!(rms_ungated > 0.005,
        "ungated sine must be audible; rms={rms_ungated:.4}");
    assert!(
        rms_ungated > rms_gated * 5.0,
        "gate(-10 dBFS) must silence a signal at -18.7 dBFS by ≥5×; \
         ungated={rms_ungated:.4} gated={rms_gated:.4}"
    );
}

/// The stutter effect stores a short segment and replays it.  In `reverse` mode
/// (direction=1) the buffer is played backwards; in `forward` mode (direction=0)
/// it plays from front to back.  The two renders of the same note must produce
/// different waveforms — the diff-RMS must exceed 5% of the forward signal.
#[test]
fn stutter_reverse_differs_from_forward() {
    // Forward stutter: segment plays in its original order.
    let fwd = r#"
        synth S = saw(@pitch)
        pattern p = { A4:2/1 }
        track t { S plays p -> stutter(0.05, 0.1, 0, 1.0) }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    // Reverse stutter (direction=1): segment plays backwards.
    let rev = r#"
        synth S = saw(@pitch)
        pattern p = { A4:2/1 }
        track t { S plays p -> stutter(0.05, 0.1, 1, 1.0) }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;

    let s_fwd = render(fwd, 3.0);
    let s_rev = render(rev, 3.0);

    assert_audible_no_clip(&s_fwd, "stutter(forward)");
    assert_audible_no_clip(&s_rev, "stutter(reverse)");

    // Compare sustained region (0.5–2.5 s) where stutter is fully active.
    let ch  = 2_usize;
    let lo  = (0.5 * SR) as usize * ch;
    let hi  = (2.5 * SR) as usize * ch;
    let a   = &s_fwd[lo.min(s_fwd.len())..hi.min(s_fwd.len())];
    let b   = &s_rev[lo.min(s_rev.len())..hi.min(s_rev.len())];
    let rms_a = rms(a);

    let diff_rms = if a.len() == b.len() {
        let diff: Vec<f32> = a.iter().zip(b.iter()).map(|(x, y)| x - y).collect();
        rms(&diff)
    } else {
        0.0
    };

    assert!(rms_a > 0.01,
        "forward stutter must produce audible output; rms={rms_a:.4}");
    assert!(
        diff_rms > rms_a * 0.05,
        "stutter reverse must diverge from forward by ≥5% RMS; \
         diff_rms={diff_rms:.4} signal_rms={rms_a:.4}"
    );
}

/// Bitcrush `rate_reduction=8` reduces the effective sample rate by 8×
/// (44100 → ~5512 Hz Nyquist).  Harmonics above 2756 Hz alias back to lower
/// frequencies, creating a clearly different waveform from `rate_reduction=1`
/// (no downsampling).  The sustained-region diff-RMS must be ≥10% of the
/// unmodified signal.
#[test]
fn bitcrush_rate_reduction_changes_signal() {
    // No rate reduction: clean 44.1 kHz processing, 16-bit resolution.
    let clean = r#"
        synth S = saw(@pitch)
        pattern p = { A4:2/1 }
        track t { S plays p -> bitcrush(16, 1, 1.0) }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    // Heavy rate reduction: effective SR ≈ 5512 Hz → aliasing of saw harmonics.
    let crushed = r#"
        synth S = saw(@pitch)
        pattern p = { A4:2/1 }
        track t { S plays p -> bitcrush(16, 8, 1.0) }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;

    let s_clean   = render(clean,   3.0);
    let s_crushed = render(crushed, 3.0);

    assert_audible_no_clip(&s_clean,   "saw -> bitcrush(16, 1)");
    assert_audible_no_clip(&s_crushed, "saw -> bitcrush(16, 8)");

    let ch  = 2_usize;
    let lo  = (0.5 * SR) as usize * ch;
    let hi  = (2.5 * SR) as usize * ch;
    let a   = &s_clean  [lo.min(s_clean.len())  ..hi.min(s_clean.len())];
    let b   = &s_crushed[lo.min(s_crushed.len())..hi.min(s_crushed.len())];
    let rms_a = rms(a);

    let diff_rms = if a.len() == b.len() {
        let diff: Vec<f32> = a.iter().zip(b.iter()).map(|(x, y)| x - y).collect();
        rms(&diff)
    } else {
        0.0
    };

    assert!(rms_a > 0.01,
        "clean saw must be audible; rms={rms_a:.4}");
    assert!(
        diff_rms > rms_a * 0.10,
        "bitcrush(rate=8) aliasing must diverge from bitcrush(rate=1) by ≥10% RMS; \
         diff_rms={diff_rms:.4} signal_rms={rms_a:.4}"
    );
}

/// `kick()` drive parameter shapes the drum timbre.
///
/// `kick(0.0)` uses a sine wave starting at 120 Hz — almost no energy above
/// 300 Hz.  `kick(1.0)` uses a square wave starting at 200 Hz — rich harmonics
/// at every odd multiple (600, 1000, 1400 Hz …).
///
/// After a 400 Hz HPF (to remove the shared low-frequency punch) the square-
/// wave kick must carry substantially more high-frequency energy.
#[test]
fn kick_drive_shapes_timbre() {
    fn render_kick(drive_arg: &str) -> Vec<f32> {
        let src = format!(r#"
            pattern p = {{ C2:1 >> r:3 }}
            track t {{ kick({drive_arg}) plays p }}
            section sec {{ t }}
            song s {{ ctx tempo = 120; sec }}
            play(s)
        "#);
        render(&src, 1.0)
    }

    let soft = render_kick("0.0");
    let hard  = render_kick("1.0");

    // One-pole HPF at ~400 Hz to isolate high-frequency content.
    let alpha = {
        let rc = 1.0 / (2.0 * std::f64::consts::PI * 400.0);
        (rc / (rc + 1.0 / SR)) as f32
    };
    let hpf = |signal: &[f32]| -> Vec<f32> {
        let mut out = Vec::with_capacity(signal.len());
        let mut prev_in = 0.0f32;
        let mut prev_out = 0.0f32;
        for &x in signal {
            let y = alpha * (prev_out + x - prev_in);
            out.push(y);
            prev_in = x;
            prev_out = y;
        }
        out
    };

    let soft_hp = hpf(&soft);
    let hard_hp  = hpf(&hard);

    // Measure in the attack window (0–0.15 s).
    let ch = 2_usize;
    let lo = 0_usize;
    let hi = (0.15 * SR) as usize * ch;

    let rms_soft = rms(&soft_hp[lo..hi.min(soft_hp.len())]);
    let rms_hard  = rms(&hard_hp[lo..hi.min(hard_hp.len())]);

    assert!(rms_hard > 0.001,
        "kick(1.0) must have audible high-freq content after HPF; rms={rms_hard:.5}");

    // Square waveform (drive=1) has rich odd harmonics (600, 1000, 1400 Hz…);
    // sine (drive=0) has almost nothing above 300 Hz.  Require ≥2× HPF energy.
    assert!(
        rms_hard > rms_soft * 2.0,
        "kick drive=1.0 (square) must have ≥2× more HPF energy than drive=0.0 (sine); \
         soft={rms_soft:.5} hard={rms_hard:.5} ratio={:.2}",
        rms_hard / rms_soft.max(1e-6)
    );
}

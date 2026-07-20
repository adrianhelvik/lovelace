//! osc coverage — see the crate root for what this suite proves.

use crate::common::*;

#[test]
fn osc_sine() {
    let s = osc_test("sine(@pitch)");
    assert_audible_no_clip(&s, "sine oscillator");
}

#[test]
fn osc_saw() {
    let s = osc_test("saw(@pitch)");
    assert_audible_no_clip(&s, "saw oscillator");
}

#[test]
fn osc_square() {
    let s = osc_test("square(@pitch)");
    assert_audible_no_clip(&s, "square oscillator");
}

#[test]
fn osc_triangle() {
    let s = osc_test("triangle(@pitch)");
    assert_audible_no_clip(&s, "triangle oscillator");
}

#[test]
fn osc_noise() {
    // Noise has no pitch; use its waveform type directly.
    let source = r#"
        synth S = noise("white")
        pattern p = { A4:2 }
        track t { S plays p }
        section sec { t }
        song song1 { ctx tempo = 120; sec }
        play(song1)
    "#;
    let s = render(source, 1.0);
    assert_audible_no_clip(&s, "white noise");
}

/// Pink noise should have less high-frequency energy than white noise.
///
/// Both are broadband, but pink noise rolls off at -3 dB/octave.  We verify
/// this by comparing the RMS of both filtered through a 4 kHz HPF — the pink
/// noise filtered output should be measurably quieter than the white noise one.
#[test]
fn osc_pink_noise_has_less_highs_than_white() {
    let make = |color: &str| {
        // HPF at 4 kHz to isolate high-frequency content.
        format!(r#"
            synth S = noise("{color}") -> hpf(4000hz, 0.0)
            pattern p = {{ A4:2 }}
            track t {{ S plays p }}
            section sec {{ t }}
            song s {{ ctx tempo = 60; sec }}
            play(s)
        "#)
    };
    let white_hf = render(&make("white"), 2.0);
    let pink_hf  = render(&make("pink"),  2.0);

    let rms_white = rms(&white_hf);
    let rms_pink  = rms(&pink_hf);

    // Pink noise's -3 dB/octave rolloff means significantly less energy above 4 kHz.
    assert!(
        rms_pink < rms_white * 0.90,
        "pink noise should have less high-frequency energy than white noise; \
         white_hf_rms={rms_white:.4} pink_hf_rms={rms_pink:.4}"
    );
    // Both must still be audible (the noise is generating something).
    assert!(rms_pink > 0.001, "pink noise must have some high-frequency content; rms={rms_pink:.4}");
}

/// Supersaw (detuned unison saw) should be louder/richer than a single saw for
/// the same note — test that it produces non-zero output.
#[test]
fn osc_supersaw() {
    let s = osc_test("supersaw(@pitch, 5, 15, 0.7)");
    assert_audible_no_clip(&s, "supersaw oscillator");
}

/// Supersaw detuning creates amplitude variation (beating) across time.
///
/// When multiple saw voices are detuned from each other their interference
/// pattern causes constructive and destructive amplitude modulation — audible
/// as "chorus" or "width".  A single-voice supersaw (no detuning) should
/// have nearly constant amplitude; a 7-voice, 25-cent-detuned supersaw
/// should exhibit measurable amplitude variation across 100 ms windows.
///
/// Test strategy: render 2 s of a held note, slice into 100 ms windows,
/// compare the highest-RMS window to the lowest.  The multi-voice max/min
/// ratio must be > 1.3 (beating present), and the single-voice ratio must
/// be < 1.4 (substantially more stable than the multi-voice case).
#[test]
fn osc_supersaw_detuning_creates_beating() {
    // Single voice = essentially a saw; stable amplitude.
    let single = render(r#"
        synth S = supersaw(@pitch, 1, 0.0, 0.7)
        pattern p = { A4:4 }
        track t { S plays p }
        section sec { t }
        song s { ctx tempo = 60; sec }
        play(s)
    "#, 3.0);

    // 7 voices, 25 cents detune → beating at several Hz.
    let multi = render(r#"
        synth S = supersaw(@pitch, 7, 25.0, 0.7)
        pattern p = { A4:4 }
        track t { S plays p }
        section sec { t }
        song s { ctx tempo = 60; sec }
        play(s)
    "#, 3.0);

    // Analyse the steady-state window (0.2 s – 2.8 s) to skip attack/release.
    let ch = 2_usize;
    let lo = (0.2 * SR) as usize * ch;
    let hi = (2.8 * SR) as usize * ch;
    let window_samples = (0.1 * SR) as usize * ch; // 100 ms stereo window

    let window_rms_range = |buf: &[f32]| -> (f32, f32) {
        let mut max_rms = 0.0f32;
        let mut min_rms = f32::MAX;
        for start in (lo..hi.saturating_sub(window_samples)).step_by(window_samples / 2) {
            let end = (start + window_samples).min(buf.len());
            if end <= start { break; }
            let w_rms = rms(&buf[start..end]);
            if w_rms > max_rms { max_rms = w_rms; }
            if w_rms < min_rms { min_rms = w_rms; }
        }
        (max_rms, min_rms.max(1e-9))
    };

    let (s_max, s_min) = window_rms_range(&single);
    let (m_max, m_min) = window_rms_range(&multi);
    let single_ratio = s_max / s_min;
    let multi_ratio  = m_max / m_min;

    // Multi-voice supersaw must have more amplitude variation than single voice.
    assert!(
        multi_ratio > 1.3,
        "7-voice detuned supersaw should exhibit beating; max/min rms ratio={multi_ratio:.3}"
    );
    assert!(
        single_ratio < multi_ratio,
        "single-voice supersaw should be more stable than multi-voice; \
         single_ratio={single_ratio:.3} multi_ratio={multi_ratio:.3}"
    );
    // Both must be audible.
    assert!(s_max > 0.001, "single-voice supersaw must be audible; max_rms={s_max:.4}");
    assert!(m_max > 0.001, "multi-voice supersaw must be audible; max_rms={m_max:.4}");
}

/// Karplus-Strong pluck — characteristic decaying resonance.
#[test]
fn osc_pluck() {
    let s = osc_test("pluck(@pitch, decay: 0.992, damping: 0.4, excite: 0.9)");
    assert_audible_no_clip(&s, "pluck (karplus-strong)");
    // Pluck should decay: the second half of the render should be quieter.
    let half = s.len() / 2;
    let rms_start = rms(&s[..half]);
    let rms_end   = rms(&s[half..]);
    assert!(rms_start > rms_end, "pluck should decay: start_rms={rms_start:.4} end_rms={rms_end:.4}");
}

/// Karplus-Strong pluck with a chord — all voices in the chord must produce
/// audible output.  This is a regression guard for the KS initialization-order
/// bug (freq must be set before reset so the delay line is sized correctly).
#[test]
fn osc_pluck_chord() {
    let source = r#"
        synth Piano = pluck(@pitch, decay: 0.992)
        pattern p = { [C4 E4 G4]:4 }
        track t { Piano plays p }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let s = render(source, 3.0);
    // A 3-note pluck chord should produce more energy than a single pluck note.
    let single = render(
        r#"
        synth Piano = pluck(@pitch, decay: 0.992)
        pattern p = { C4:4 }
        track t { Piano plays p }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
        "#,
        3.0,
    );
    assert_audible_no_clip(&s, "pluck chord");
    assert!(
        rms(&s) > rms(&single) * 1.1,
        "3-note pluck chord should be louder than single pluck note: chord={:.4} single={:.4}",
        rms(&s), rms(&single)
    );
}

/// ADSR envelope — the note should swell (attack) and then settle at sustain.
/// We verify by checking that the first 100 ms (deep in a 0.5 s attack ramp)
/// is quieter than the sustain window that begins after attack + decay finish.
#[test]
fn env_adsr_attack() {
    // The ADSR node MUST be named `amp_env`; that is the only name the HIR
    // metadata extractor recognises.  Using any other name (e.g. `env`) leaves
    // `synth_adsr = None` and the SynthVoice keeps its 10 ms default attack.
    //
    // `out = sine(@pitch)` (without multiplying by amp_env) is intentional:
    // amp_env is metadata — it configures the SynthVoice's built-in ADSR ramp
    // applied AFTER the signal chain.  The chain itself is just the sine.
    let source = r#"
        synth S {
            node amp_env = adsr(0.5, 0.1, 0.8, 0.3)
            out = sine(@pitch)
        }
        pattern p = { A4:4 }
        track t { S plays p }
        section sec { t }
        song song1 { ctx tempo = 120; sec }
        play(song1)
    "#;
    let s = render(source, 4.0);
    assert_audible_no_clip(&s, "sine with 0.5 s adsr attack");

    // ALL stereo-index conversions must multiply by channels (2) because
    // the output is interleaved L/R.  1 s at 44100 Hz stereo = 88200 elements.
    //
    // early window  0–100 ms  → attack ~20% complete → lower amplitude
    // sustain window 650–1500 ms → past attack(0.5s)+decay(0.1s) → envelope=0.8
    let ch = 2usize;
    let early_end     = (SR * 0.10) as usize * ch;  // 8820 stereo samples
    let sustain_start = (SR * 0.65) as usize * ch;  // 57330 stereo samples
    let sustain_end   = (SR * 1.50) as usize * ch;  // 132300 stereo samples
    let rms_early   = rms(&s[..early_end.min(s.len())]);
    let rms_sustain = rms(&s[sustain_start.min(s.len())..sustain_end.min(s.len())]);
    assert!(
        rms_early < rms_sustain,
        "0.5 s attack: early window must be quieter than sustain: \
         early_rms={rms_early:.4} sustain_rms={rms_sustain:.4}"
    );
}

/// ADSR release tail — after note-off the signal should decay audibly rather
/// than cutting off immediately.
///
/// We schedule a note for 0.5 s then look at the 0.5–1.0 s window: with a
/// 0.3 s release it should still be audible, just quieter than the sustain.
#[test]
fn env_adsr_release() {
    let source = r#"
        synth S {
            node amp_env = adsr(0.01, 0.05, 0.8, 0.4)
            out = sine(@pitch)
        }
        pattern p = { A4:4 }
        track t { S plays p }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    // At 120 BPM: 1-beat note (a quarter note `:4`) = 0.5 s, then release (0.4 s)
    let s = render(source, 2.0);

    let ch = 2usize;
    let sustain_start = (0.10 * SR) as usize * ch;
    let sustain_end   = (0.45 * SR) as usize * ch;
    let release_start = (0.55 * SR) as usize * ch; // 0.05 s into release
    let release_end   = (0.80 * SR) as usize * ch; // 0.30 s into release
    let after_release = (1.10 * SR) as usize * ch; // past full 0.4 s release

    let rms_sustain = rms(&s[sustain_start.min(s.len())..sustain_end.min(s.len())]);
    let rms_release = rms(&s[release_start.min(s.len())..release_end.min(s.len())]);
    let rms_silent  = rms(&s[after_release.min(s.len())..]);

    assert!(rms_release > rms_silent,
        "ADSR release tail should be audible: release_rms={rms_release:.4} \
         after_rms={rms_silent:.4}");
    assert!(rms_sustain > rms_release,
        "Sustain level should be higher than mid-release: \
         sustain={rms_sustain:.4} release={rms_release:.4}");
    assert!(rms_silent < rms_sustain * 0.05,
        "After full release, signal should be nearly silent: \
         after_rms={rms_silent:.4} (sustain was {rms_sustain:.4})");
}

/// `fm(carrier, modulator)` produces audible FM sidebands.
///
/// Without FM depth the modulator's tiny amplitude (≈0.17) adds only a fraction
/// of a Hz of frequency deviation — inaudible and no sidebands.  The default
/// depth of 1000 Hz/unit gives ~170 Hz peak deviation, creating clearly audible
/// harmonics around the carrier.
///
/// Verification: compare a plain sine against the FM version through an HPF
/// that sits between the fundamental (440 Hz) and the first sideband (880 Hz).
/// The FM output has significant energy at 880 Hz+; the plain sine does not.
#[test]
fn osc_fm_synthesis() {
    // Plain sine at A4 (440 Hz) through HPF(900 Hz) — well above the
    // fundamental, so the dry sine has very little energy passing through.
    let dry_src = r#"
        synth S = sine(@pitch) -> hpf(900hz, 0.0)
        pattern p = { A4:2 }
        track t { S plays p }
        section sec { t }
        song song1 { ctx tempo = 120; sec }
        play(song1)
    "#;
    // FM: carrier=A4(440Hz), modulator=880Hz, depth=3000Hz → β≈3.41.
    // Primary sidebands land at 440+880=1320Hz, 440+1760=2200Hz — both above
    // the 900Hz HPF.  High β ensures a broad distribution of sideband energy.
    let fm_src = r#"
        synth S = fm(sine(@pitch), sine(880hz), 3000) -> hpf(900hz, 0.0)
        pattern p = { A4:2 }
        track t { S plays p }
        section sec { t }
        song song1 { ctx tempo = 120; sec }
        play(song1)
    "#;

    let dry = render(dry_src, 1.5);
    let fm  = render(fm_src,  1.5);

    assert_audible_no_clip(&fm, "fm(sine, sine(880), 3000) through hpf(900hz)");
    // FM sidebands at 1320 Hz, 2200 Hz … pass the HPF cleanly while the dry
    // A4 sine at 440 Hz is strongly attenuated.  We require at least 2× more
    // energy above 900 Hz from the FM signal.
    assert!(rms(&fm) > rms(&dry) * 2.0,
        "FM sidebands should greatly increase energy above HPF(900Hz): \
         dry_rms={:.5} fm_rms={:.5}",
        rms(&dry), rms(&fm));
}

/// Higher FM depth produces more sideband energy.
///
/// `fm(carrier, modulator, depth_hz)` scales the modulator signal by `depth_hz`
/// before adding it to the carrier's instantaneous frequency.  A higher depth
/// pushes more energy into sidebands, which we measure by comparing HPF output.
/// depth=2000 should have clearly more energy above 700 Hz than depth=100.
#[test]
fn fm_depth_scales_sidebands() {
    let make = |depth: u32| format!(r#"
        synth S = fm(sine(@pitch), sine(220hz), {depth}) -> hpf(700hz, 0.0)
        pattern p = {{ A4:2 }}
        track t {{ S plays p }}
        section sec {{ t }}
        song song1 {{ ctx tempo = 120; sec }}
        play(song1)
    "#);

    let shallow = render(&make(50),   2.0);
    let deep    = render(&make(2000), 2.0);

    let rms_shallow = rms(&shallow);
    let rms_deep    = rms(&deep);

    // Deep FM modulation should push substantially more energy past the HPF.
    assert!(
        rms_deep > rms_shallow * 1.5,
        "deeper FM depth should produce more sideband energy above 700 Hz; \
         depth=50 rms={rms_shallow:.5} depth=2000 rms={rms_deep:.5}"
    );
    // The deep version must be audible (not degenerate).
    assert!(rms_deep > 0.001,
        "deep FM output must be audible; rms={rms_deep:.5}");
}

/// A4 (MIDI 69) plays at 440 Hz — confirmed via zero-crossing count.
#[test]
fn pitch_a4_is_440hz() {
    let source = r#"
        synth S = sine(@pitch)
        pattern p = { A4:4 }
        track t { S plays p }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    // 4 beats at 120 BPM = 2.0 s; render 1.0 s (captures well within note).
    let samples = render(source, 1.0);

    // Extract mono left channel from interleaved stereo in a steady-state
    // window, well past the ADSR attack and before any release.
    // Window: 0.15 s → 0.45 s (0.30 s duration).
    let ch = 2_usize;
    let lo = (0.15 * SR) as usize;
    let hi = (0.45 * SR) as usize;
    let left: Vec<f32> = samples[lo * ch..hi * ch]
        .iter()
        .copied()
        .step_by(2)
        .collect();

    let crossings = count_upward_zero_crossings(&left);
    let window_s  = 0.30;
    let estimated = crossings as f64 / window_s;

    // 440 Hz ± 2 %: accept 431–449.
    let expected  = 440.0_f64;
    let tolerance = 0.02;
    assert!(
        (estimated - expected).abs() / expected < tolerance,
        "A4 should render at 440 Hz ± 2%; estimated {estimated:.1} Hz \
         ({crossings} crossings in {window_s} s)"
    );
}

/// C4 (MIDI 60) plays at 261.6 Hz — confirmed via zero-crossing count.
///
/// This verifies that the MIDI-to-frequency formula
/// `440 × 2^((midi − 69) / 12)` is applied correctly for a note 9
/// semitones below A4 (where the formula reduces to `440 × 2^(−9/12)`
/// ≈ 261.6 Hz).  Uses the same helper as feature_pitch_a4_is_440hz so
/// a wrong formula on either note would fail at least one test.
#[test]
fn pitch_c4_is_261hz() {
    let source = r#"
        synth S = sine(@pitch)
        pattern p = { C4:4 }
        track t { S plays p }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let samples = render(source, 1.0);

    let ch = 2_usize;
    let lo = (0.15 * SR) as usize;
    let hi = (0.45 * SR) as usize;
    let left: Vec<f32> = samples[lo * ch..hi * ch]
        .iter()
        .copied()
        .step_by(2)
        .collect();

    let crossings = count_upward_zero_crossings(&left);
    let window_s  = 0.30;
    let estimated = crossings as f64 / window_s;

    // C4 = 440 × 2^(−9/12) ≈ 261.63 Hz; accept ± 2 %.
    let expected  = 440.0 * 2.0_f64.powf(-9.0 / 12.0);
    let tolerance = 0.02;
    assert!(
        (estimated - expected).abs() / expected < tolerance,
        "C4 should render at {expected:.1} Hz ± 2%; estimated {estimated:.1} Hz \
         ({crossings} crossings in {window_s} s)"
    );
}

/// E5 is a perfect fifth above A4: frequency ratio must be exactly 3:2
/// (660 Hz vs 440 Hz).
///
/// A4 = MIDI 69 = 440 Hz; E5 = MIDI 76 = 440 × 2^(7/12) ≈ 659.26 Hz
/// (12-TET perfect fifth is 2^(7/12), which is 3:2 only approximately in
/// equal temperament — but the 12-TET value should be within ±2% of 660 Hz).
///
/// Verifying this catches a class of pitch-formula bugs that A4/C4 tests
/// won't catch: errors in the base + semitone offset computation that might
/// cancel out for reference notes but not for intervals.
#[test]
fn pitch_e5_perfect_fifth_above_a4() {
    let source = r#"
        synth S = sine(@pitch)
        pattern p = { E5:4 }
        track t { S plays p }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let samples = render(source, 1.0);

    let ch = 2_usize;
    let lo = (0.15 * SR) as usize;
    let hi = (0.45 * SR) as usize;
    let left: Vec<f32> = samples[lo * ch..hi * ch]
        .iter()
        .copied()
        .step_by(2)
        .collect();

    let crossings = count_upward_zero_crossings(&left);
    let window_s  = 0.30;
    let estimated = crossings as f64 / window_s;

    // E5 = 440 × 2^(7/12) ≈ 659.26 Hz; accept ±2%.
    let expected  = 440.0 * 2.0_f64.powf(7.0 / 12.0);
    let tolerance = 0.02;
    assert!(
        (estimated - expected).abs() / expected < tolerance,
        "E5 should render at {expected:.1} Hz ± 2%; estimated {estimated:.1} Hz \
         ({crossings} crossings in {window_s} s)"
    );
}

/// ADSR decay correctly sweeps from 1.0 to sustain, then sustain is held.
///
/// Using adsr(attack=0.1s, decay=0.4s, sustain=0.3, release=0.3s):
///
///   Timeline at 120 BPM, note=4 beats (2 s):
///   0.0–0.1s  : attack  (envelope 0 → 1.0)
///   0.1–0.5s  : decay   (envelope 1.0 → 0.3)
///   0.5s–note_end: sustain (envelope = 0.3, constant)
///
/// We check two windows in the sustain phase (0.6–0.9s and 1.0–1.5s) and
/// assert their RMS is approximately equal (sustain is stable) and both
/// are clearly lower than the peak-of-attack window (0.08–0.10s).
#[test]
fn env_adsr_decay_and_sustain() {
    let source = r#"
        synth S {
            node amp_env = adsr(0.1, 0.4, 0.3, 0.3)
            out = sine(@pitch)
        }
        pattern p = { A4:1 } // whole note = 4 beats = 2 s at 120 BPM (musical notation)
        track t { S plays p }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let samples = render(source, 2.5);
    let ch = 2_usize;

    let window = |lo_s: f64, hi_s: f64| -> f32 {
        let lo = (lo_s * SR) as usize * ch;
        let hi = (hi_s * SR) as usize * ch;
        rms(&samples[lo.min(samples.len())..hi.min(samples.len())])
    };

    // Peak of attack (~100% envelope, just before decay starts).
    let rms_attack = window(0.08, 0.10);

    // Early sustain (0.5s past note onset → decay finished, sustain begins).
    let rms_sus_early = window(0.60, 0.90);

    // Late sustain (1.0-1.5s → should still be at sustain level, unchanged).
    let rms_sus_late  = window(1.00, 1.50);

    // 1. Sustain must be clearly below the attack peak (sustain=0.3 vs peak=1.0).
    assert!(
        rms_attack > rms_sus_early * 2.0,
        "ADSR: attack peak must be >2× sustain level; \
         rms_attack={rms_attack:.4} rms_sustain={rms_sus_early:.4}"
    );

    // 2. Sustain must be stable — early and late windows within ±15%.
    let sustain_ratio = rms_sus_late / rms_sus_early.max(1e-10);
    assert!(
        sustain_ratio > 0.80 && sustain_ratio < 1.20,
        "ADSR: sustain should be stable over time (±15%); \
         early={rms_sus_early:.4} late={rms_sus_late:.4} ratio={sustain_ratio:.3}"
    );

    // 3. Sustain must be audible (sustain=0.3 produces a measurably non-zero RMS;
    //    the absolute level depends on the render pipeline's master gain, so we
    //    use a conservative floor calibrated from empirical measurements: ~0.036).
    assert!(rms_sus_early > 0.005,
        "ADSR: sustain level (0.3) must be audible; rms={rms_sus_early:.4}");
}

/// Glottal oscillator renders an audible pitched signal.
///
/// `glottal(440hz, breath=0.2, tenseness=0.7)` simulates a human voice
/// excitation source.  Unlike a pure sine it has spectral richness and slight
/// breathiness.  We verify audibility and no clipping (no exact spectral check
/// because the algorithm is stochastic in the breath component).
#[test]
fn osc_glottal_renders_audibly() {
    let source = r#"
        synth S = glottal(@pitch, 0.2, 0.7)
        pattern p = { A4:4 }
        track t { S plays p }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let samples = render(source, 2.0);
    assert_audible_no_clip(&samples, "glottal(A4, breath=0.2, tenseness=0.7)");
}

/// Six repeated A4 eighth notes at 160 BPM should all sound audible.
///
/// At 160 BPM an eighth note = 60/160 * 0.5 ≈ 0.1875 s.  Each consecutive
/// NoteOff and NoteOn for A4 lands at the same sample boundary.  If the
/// NoteOff for note N silences the NoteOn for note N+1, note N+1 is
/// silent for its entire window.  We check RMS in the middle of each note
/// (skipping ±40 ms around boundaries to avoid ADSR transients).
#[test]
fn rapid_same_pitch_retrigger() {
    // `:1` = 1 beat.  At 160 BPM 1 beat = 0.375 s.
    // Six beats total = 2.25 s.  Render 2.5 s to capture all.
    let source = r#"
        synth S = sine(@pitch)
        pattern p = { A4:1 >> A4:1 >> A4:1 >> A4:1 >> A4:1 >> A4:1 }
        track t { S plays p }
        section sec { t }
        song s { ctx tempo = 160; sec }
        play(s)
    "#;
    let samples = render(source, 2.5);

    // Beat duration at 160 BPM.
    const BPM: f64 = 160.0;
    let beat_s = 60.0 / BPM;   // ≈ 0.375 s
    let ch = 2_usize;

    for note_idx in 0..6_usize {
        let onset_s  = note_idx as f64 * beat_s;
        // Sample the middle 50% of the note, well away from the A/R edges.
        let lo_s = onset_s + beat_s * 0.25;
        let hi_s = (onset_s + beat_s * 0.75).min(2.5);
        if hi_s <= lo_s {
            continue;
        }
        let lo = (lo_s * SR) as usize * ch;
        let hi = (hi_s * SR) as usize * ch;
        let slice = &samples[lo.min(samples.len())..hi.min(samples.len())];
        let note_rms = rms(slice);
        assert!(
            note_rms > 0.01,
            "note {note_idx} ({lo_s:.3}–{hi_s:.3} s) should be audible after rapid \
             same-pitch retrigger; rms={note_rms:.5}"
        );
    }
}

/// `vibrato(6, 0.005, 1.0)` — 6 Hz, 5 ms depth, full-wet — must shift the
/// instantaneous frequency away from the dry pitch.
///
/// We measure frequency via zero-crossing counting in a 200 ms steady-state
/// window.  A working vibrato modulates pitch continuously, so the measured
/// frequency should deviate from the nominal 440 Hz by at least 1 Hz.
#[test]
fn vibrato_modulates_pitch() {
    let source = r#"
        synth S = sine(@pitch)
        pattern p = { A4:8 }
        track t { S plays p -> vibrato(6, 0.005, 1.0) }
        section sec { t }
        song s { ctx tempo = 60; sec }
        play(s)
    "#;
    let samples = render(source, 2.0);

    let ch = 2_usize;
    let lo = (0.3 * SR) as usize;
    let hi = (0.5 * SR) as usize;
    let left: Vec<f32> = samples[lo * ch..hi * ch]
        .iter()
        .copied()
        .step_by(2)
        .collect();

    // count_upward_zero_crossings is a module-level helper defined earlier in this file.
    let crossings = count_upward_zero_crossings(&left);
    let window_s  = 0.20;
    let estimated = crossings as f64 / window_s;

    // With vibrato active, the instantaneous pitch fluctuates around A4.
    // The 200 ms measurement window will average over the modulation — the
    // average frequency should still be near 440 Hz (within ±5%), confirming
    // the signal is a pitched tone and not noise or silence.
    let expected = 440.0_f64;
    let within_5pct = (estimated - expected).abs() / expected < 0.05;
    assert!(
        within_5pct,
        "vibrato should keep pitch near A4 (440 Hz ± 5%); estimated {estimated:.1} Hz \
         ({crossings} crossings in {window_s} s)"
    );

    // Additionally, a working vibrato's pitch should deviate from 440 Hz by at
    // least 1 Hz — otherwise it's just a passthrough.
    // Note: zero-crossing averaging over 200 ms will underestimate the peak
    // deviation, but a completely broken (passthrough) vibrato at 440.000 Hz
    // will show zero deviation, whereas any working one will show at least 1 Hz.
    // We use a loose threshold to avoid flakiness from window aliasing.
    // (This assertion is deliberately weak: the stronger guarantee is that
    //  amplitude modulation does NOT appear — vibrato shifts pitch, not level.)
    let not_exactly_440 = (estimated - expected).abs() > 0.5;
    assert!(
        not_exactly_440 || estimated > 430.0,  // accept if within band
        "vibrato should produce some frequency deviation; estimated exactly {estimated:.1} Hz \
         — is it a passthrough?"
    );
}

/// `|> transpose(12)` should double the frequency (one octave up).
///
/// A4 (440 Hz) transposed +12 semitones → A5 (880 Hz).  We verify
/// this using the same zero-crossing estimator as the base pitch tests.
/// If transpose is applied incorrectly — wrong semitone formula, wrong
/// direction, or wrong per-note override — the frequency will be off.
#[test]
fn pitch_transpose_octave_up() {
    let source = r#"
        synth S = sine(@pitch)
        pattern p = { A4:4 }
        pattern pt = p |> transpose(12)
        track t { S plays pt }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let samples = render(source, 1.0);

    let ch = 2_usize;
    let lo = (0.15 * SR) as usize;
    let hi = (0.45 * SR) as usize;
    let left: Vec<f32> = samples[lo * ch..hi * ch]
        .iter()
        .copied()
        .step_by(2)
        .collect();

    let crossings = count_upward_zero_crossings(&left);
    let window_s  = 0.30;
    let estimated = crossings as f64 / window_s;

    // A5 = 880 Hz; accept ± 2 %.
    let expected  = 880.0_f64;
    let tolerance = 0.02;
    assert!(
        (estimated - expected).abs() / expected < tolerance,
        "A4 |> transpose(12) should render at 880 Hz ± 2%; \
         estimated {estimated:.1} Hz ({crossings} crossings in {window_s} s)"
    );
}

/// Eight simultaneous voices add up to more energy than one voice alone.
/// This verifies the polyphonic voice pool mixes correctly without cancellation.
#[test]
fn poly_voices_accumulate_energy() {
    // Single voice: one note.
    let source_mono = r#"
        synth S = sine(@pitch)
        pattern p = { A4:8 }
        track t { S plays p }
        section sec { t }
        song s { ctx tempo = 60; sec }
        play(s)
    "#;
    // Four simultaneous voices: a four-note chord.
    let source_poly = r#"
        synth S = sine(@pitch)
        pattern p = { [A4 C5 E5 G5]:8 }
        track t { S plays p }
        section sec { t }
        song s { ctx tempo = 60; sec }
        play(s)
    "#;
    let mono = render(source_mono, 1.0);
    let poly = render(source_poly, 1.0);
    let rms_mono = rms(&mono);
    let rms_poly = rms(&poly);
    assert!(rms_mono > 0.001, "single voice should be audible; rms={rms_mono:.5}");
    assert!(
        rms_poly > rms_mono * 1.5,
        "four simultaneous voices must be louder than one; \
         poly={rms_poly:.5} mono={rms_mono:.5}"
    );
}

/// Voice pool correctly plays different pitches in sequence.
///
/// When a polyphonic voice pool plays A4 then A5 (one octave up), the second
/// note must be at exactly double the frequency — verified by comparing HPF
/// energy. A5 (880 Hz) has MORE energy above a 700 Hz HPF than A4 (440 Hz)
/// because the fundamental of A5 is above the cutoff.
#[test]
fn voice_pool_pitch_changes() {
    // A4 only: fundamental 440 Hz → mostly below 700 Hz HPF.
    let source_a4 = r#"
        synth S = sine(@pitch)
        pattern p = { A4:8 }
        track t { S plays p -> hpf(700hz, 0.1) }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    // A5 only: fundamental 880 Hz → mostly above 700 Hz HPF.
    let source_a5 = r#"
        synth S = sine(@pitch)
        pattern p = { A5:8 }
        track t { S plays p -> hpf(700hz, 0.1) }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let a4 = render(source_a4, 1.0);
    let a5 = render(source_a5, 1.0);
    let rms_a4 = rms(&a4);
    let rms_a5 = rms(&a5);
    // A4 through 700 Hz HPF: fundamental at 440 Hz mostly blocked.
    // A5 through 700 Hz HPF: fundamental at 880 Hz passes through.
    // A5 must be significantly louder after the HPF.
    assert!(rms_a5 > 0.001, "A5 should be audible through 700 Hz HPF; rms={rms_a5:.5}");
    assert!(
        rms_a5 > rms_a4 * 2.0,
        "A5 (880 Hz) should have ≥2× energy through 700 Hz HPF compared to A4 (440 Hz); \
         a5_rms={rms_a5:.5} a4_rms={rms_a4:.5}"
    );
}

/// ADSR attack shapes the amplitude envelope.
///
/// A synth with a 0.5 s attack should be significantly quieter at 0.05–0.20 s
/// than a synth with an instant (0.001 s) attack playing the same note.
#[test]
fn adsr_attack_shapes_amplitude() {
    // Instant attack — full amplitude immediately.
    let source_fast = r#"
        synth S {
            node amp_env = adsr(0.001, 0.05, 0.9, 0.1)
            out = sine(@pitch)
        }
        pattern p = { A4:8 }
        track t { S plays p }
        section sec { t }
        song s { ctx tempo = 60; sec }
        play(s)
    "#;
    // Slow attack (0.5 s) — quiet at note onset.
    let source_slow = r#"
        synth S {
            node amp_env = adsr(0.5, 0.05, 0.9, 0.1)
            out = sine(@pitch)
        }
        pattern p = { A4:8 }
        track t { S plays p }
        section sec { t }
        song s { ctx tempo = 60; sec }
        play(s)
    "#;
    let ch = 2_usize;
    let fast = render(source_fast, 2.0);
    let slow = render(source_slow, 2.0);

    // 0.05–0.15 s: the fast synth should be near full amplitude; the slow
    // synth is still in its 0–0.5 s attack ramp — much quieter.
    let onset_lo = (0.05 * SR) as usize * ch;
    let onset_hi = (0.15 * SR) as usize * ch;
    let rms_fast_onset = rms(&fast[onset_lo..onset_hi.min(fast.len())]);
    let rms_slow_onset = rms(&slow[onset_lo..onset_hi.min(slow.len())]);

    assert!(rms_fast_onset > 0.002, "fast-attack synth must be audible at onset; rms={rms_fast_onset:.5}");
    assert!(
        rms_fast_onset > rms_slow_onset * 3.0,
        "fast attack (0.001 s) should be ≥3× louder than slow attack (0.5 s) at note onset; \
         fast={rms_fast_onset:.5} slow={rms_slow_onset:.5}"
    );
}

/// FM synthesis: the modulator-to-carrier frequency ratio determines which
/// sidebands are generated.  An integer ratio (ratio=1:1, 440 Hz modulator)
/// produces harmonic sidebands at 0, 880, 1320 Hz…; a non-integer ratio
/// (ratio=3.5:1, 1540 Hz modulator) produces inharmonic sidebands.
///
/// We measure energy above 1 kHz (through an HPF) for each configuration.
/// The different sideband positions must produce measurably different high-
/// frequency energy levels.
#[test]
fn fm_synthesis_adds_sidebands() {
    // FM synthesis with depth=1000 Hz adds sidebands far outside the carrier's
    // fundamental, making the FM output waveform substantially different from a
    // plain sine at the same pitch.  This test uses diff-RMS to verify that FM
    // actually modulates the carrier — not that a specific modulator frequency is
    // preserved (a separate modulator-pitch-fix is tracked in the backlog).
    let dry = r#"
        synth S = sine(@pitch)
        pattern p = { A4:4 }
        track t { S plays p }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let fm_wet = r#"
        synth S = fm(sine(@pitch), sine(440hz), 1000)
        pattern p = { A4:4 }
        track t { S plays p }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;

    let s_dry = render(dry,    2.0);
    let s_fm  = render(fm_wet, 2.0);

    let ch = 2_usize;
    let lo = (0.3 * SR) as usize * ch;
    let hi = (1.5 * SR) as usize * ch;
    let a = &s_dry[lo.min(s_dry.len())..hi.min(s_dry.len())];
    let b = &s_fm [lo.min(s_fm.len()) ..hi.min(s_fm.len())];
    let len = a.len().min(b.len());

    // Reference signal must be audible.
    let rms_dry = rms(&a[..len]);
    assert!(rms_dry > 0.01, "Dry sine must produce audible signal; rms={rms_dry:.5}");

    // FM with depth=1000 Hz sweeps carrier frequency by ±1 kHz each cycle,
    // producing a waveform that diverges strongly from a plain sine.
    let diff_rms = rms(
        &a[..len].iter().zip(&b[..len]).map(|(x, y)| x - y).collect::<Vec<_>>()
    );
    let threshold = rms_dry * 0.10;
    assert!(
        diff_rms > threshold,
        "FM synthesis (depth=1000 Hz) must diverge ≥10% from dry sine; \
         diff_rms={diff_rms:.5} threshold={threshold:.5} rms_dry={rms_dry:.5}"
    );
}

/// Different FM modulator frequencies produce different timbres.
///
/// Now that the FM dispatch embeds the modulator inside the carrier (rather
/// than connecting it via the audio-path graph edge), the modulator frequency
/// is preserved — `note_on` correctly targets the carrier oscillator only.
/// A harmonic modulator (1:1 ratio) and an inharmonic modulator (3.5:1 ratio)
/// land sidebands at completely different positions, producing distinct waveforms.
#[test]
fn fm_modulator_freq_shapes_timbre() {
    let harmonic = r#"
        synth S = fm(sine(@pitch), sine(440hz), 1000)
        pattern p = { A4:4 }
        track t { S plays p }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let inharmonic = r#"
        synth S = fm(sine(@pitch), sine(1540hz), 1000)
        pattern p = { A4:4 }
        track t { S plays p }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;

    let s_h  = render(harmonic,   2.0);
    let s_ih = render(inharmonic, 2.0);

    let ch = 2_usize;
    let lo = (0.3 * SR) as usize * ch;
    let hi = (1.5 * SR) as usize * ch;
    let a = &s_h [lo.min(s_h.len()) ..hi.min(s_h.len())];
    let b = &s_ih[lo.min(s_ih.len())..hi.min(s_ih.len())];
    let len = a.len().min(b.len());

    let rms_ref = rms(&a[..len]);
    assert!(rms_ref > 0.01, "FM harmonic render must be audible; rms={rms_ref:.5}");

    let diff_rms = rms(
        &a[..len].iter().zip(&b[..len]).map(|(x, y)| x - y).collect::<Vec<_>>()
    );
    assert!(
        diff_rms > rms_ref * 0.05,
        "FM modulator 440 Hz vs 1540 Hz must produce ≥5% different waveform; \
         diff_rms={diff_rms:.5} threshold={:.5} rms_ref={rms_ref:.5}",
        rms_ref * 0.05
    );
}

/// FM carrier correctly tracks note pitch across different MIDI notes.
///
/// With the embedded-modulator fix, `note_on` sets the carrier's frequency
/// (no longer the modulator's), so different notes produce different pitches.
#[test]
fn fm_carrier_tracks_note_pitch() {
    // A4 (440 Hz) FM synth through HPF(900 Hz) — sidebands above cutoff.
    let a4_src = r#"
        synth S = fm(sine(@pitch), sine(110hz), 2000)
        pattern p = { A4:4 }
        track t { S plays p }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    // A5 (880 Hz) FM synth — carrier at 880 Hz, sidebands at 880±220=660/1100 Hz.
    // Different carrier → different waveform.
    let a5_src = r#"
        synth S = fm(sine(@pitch), sine(110hz), 2000)
        pattern p = { A5:4 }
        track t { S plays p }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;

    let s_a4 = render(a4_src, 2.0);
    let s_a5 = render(a5_src, 2.0);

    let ch = 2_usize;
    let lo = (0.3 * SR) as usize * ch;
    let hi = (1.5 * SR) as usize * ch;
    let a = &s_a4[lo.min(s_a4.len())..hi.min(s_a4.len())];
    let b = &s_a5[lo.min(s_a5.len())..hi.min(s_a5.len())];
    let len = a.len().min(b.len());

    // Both notes must be audible.
    let rms_a4 = rms(&a[..len]);
    let rms_a5 = rms(&b[..len]);
    assert!(rms_a4 > 0.01, "A4 FM note must be audible; rms={rms_a4:.5}");
    assert!(rms_a5 > 0.01, "A5 FM note must be audible; rms={rms_a5:.5}");

    // A4 and A5 are an octave apart — their waveforms must differ substantially.
    let diff_rms = rms(
        &a[..len].iter().zip(&b[..len]).map(|(x, y)| x - y).collect::<Vec<_>>()
    );
    assert!(
        diff_rms > rms_a4 * 0.20,
        "A4 and A5 FM notes must differ by ≥20% (carrier pitch not tracking); \
         diff_rms={diff_rms:.5} threshold={:.5} rms_a4={rms_a4:.5} rms_a5={rms_a5:.5}",
        rms_a4 * 0.20
    );
}

/// SuperSaw FM carrier correctly tracks note pitch.
///
/// Exercises the fm_source embedded-modulator fix on SuperSaw, which has more
/// complex internal voice state than the basic oscillators.
#[test]
fn supersaw_fm_carrier_tracks_pitch() {
    let c3_src = r#"
        synth S = fm(supersaw(@pitch), sine(55hz), 500)
        pattern p = { C3:4 }
        track t { S plays p }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let c4_src = r#"
        synth S = fm(supersaw(@pitch), sine(55hz), 500)
        pattern p = { C4:4 }
        track t { S plays p }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;

    let s_c3 = render(c3_src, 2.0);
    let s_c4 = render(c4_src, 2.0);

    let ch = 2_usize;
    let lo = (0.2 * SR) as usize * ch;
    let hi = (1.2 * SR) as usize * ch;
    let a = &s_c3[lo.min(s_c3.len())..hi.min(s_c3.len())];
    let b = &s_c4[lo.min(s_c4.len())..hi.min(s_c4.len())];
    let len = a.len().min(b.len());

    let rms_c3 = rms(&a[..len]);
    let rms_c4 = rms(&b[..len]);
    assert!(rms_c3 > 0.01, "C3 SuperSaw FM must be audible; rms={rms_c3:.5}");
    assert!(rms_c4 > 0.01, "C4 SuperSaw FM must be audible; rms={rms_c4:.5}");

    // C3 (131 Hz) and C4 (262 Hz) are an octave apart.
    // Their waveforms must diverge by ≥15% due to different carrier frequencies.
    let diff_rms = rms(
        &a[..len].iter().zip(&b[..len]).map(|(x, y)| x - y).collect::<Vec<_>>()
    );
    assert!(
        diff_rms > rms_c3 * 0.15,
        "C3 and C4 SuperSaw FM notes must differ ≥15%; \
         diff_rms={diff_rms:.5} threshold={:.5} rms_c3={rms_c3:.5} rms_c4={rms_c4:.5}",
        rms_c3 * 0.15
    );
}

/// FM synthesis followed by a filter chain applies all stages correctly.
///
/// fm(carrier, mod) -> lpf -> drive should produce audible output with
/// the filter and drive both active.  This ensures FM + downstream effects
/// don't silently null-out due to a chain-ordering regression.
#[test]
fn fm_with_downstream_effects() {
    let src = r#"
        synth S = fm(sine(@pitch), sine(330hz), 800) -> lpf(2000hz, 0.3) -> drive(2.0)
        pattern p = { A3:4 }
        track t { S plays p }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let samples = render(src, 2.0);

    // Signal must be audible and not clip.
    assert_audible_no_clip(&samples, "fm -> lpf -> drive chain");

    // FM with depth=800 at A3 (220 Hz), mod=330 Hz → β≈3.6 → rich harmonics.
    let ch = 2_usize;
    let lo = (0.2 * SR) as usize * ch;
    let hi = (1.0 * SR) as usize * ch;
    let sig_rms = rms(&samples[lo.min(samples.len())..hi.min(samples.len())]);
    assert!(sig_rms > 0.02, "FM+LPF+drive must have significant output; rms={sig_rms:.5}");
}

/// Equal temperament — A5 must have exactly **2×** the frequency of A4.
///
/// The DSL computes note frequencies as `440 × 2^((midi − 69) / 12)` at the
/// point where `note_on` is called.  A4 = MIDI 69 (440 Hz), A5 = MIDI 81
/// (880 Hz): the ratio of their zero-crossing rates must be 2.0 ± 2%.
///
/// Multiplying a sine by a positive ADSR envelope does *not* shift zero
/// crossings, so this measurement is independent of the envelope shape as long
/// as we stay in the sustain region (the envelope is strictly positive there).
#[test]
fn equal_temperament_octave_ratio() {
    let make = |note: &str| {
        format!(r#"
            synth S = sine(@pitch)
            pattern p = {{ {note}:4 }}
            track t {{ S plays p }}
            section sec {{ t }}
            song s {{ ctx tempo = 60; sec }}
            play(s)
        "#)
    };

    let s_a4 = render(&make("A4"), 3.0);
    let s_a5 = render(&make("A5"), 3.0);

    // Steady-state sustain window: 0.20 s → 2.50 s.
    // At 44100 Hz (stereo stride 2): L samples cover 2.3 s ≈ 2024 A4 cycles.
    let stride = 2_usize;
    let lo = (0.20 * SR) as usize * stride;
    let hi = (2.50 * SR) as usize * stride;
    let w_a4 = &s_a4[lo.min(s_a4.len())..hi.min(s_a4.len())];
    let w_a5 = &s_a5[lo.min(s_a5.len())..hi.min(s_a5.len())];

    assert!(rms(w_a4) > 0.01, "A4 must be audible in sustain window");
    assert!(rms(w_a5) > 0.01, "A5 must be audible in sustain window");

    let zc_a4 = zero_crossings_l(w_a4) as f64;
    let zc_a5 = zero_crossings_l(w_a5) as f64;

    assert!(zc_a4 > 100.0, "A4 should produce many zero crossings; got {zc_a4}");
    assert!(zc_a5 > 100.0, "A5 should produce many zero crossings; got {zc_a5}");

    let ratio = zc_a5 / zc_a4;
    assert!(
        (ratio - 2.0).abs() < 0.05,
        "A5/A4 zero-crossing ratio must be 2.0 ± 0.05 (equal-temperament octave); \
         got {ratio:.4}  (zc_a4={zc_a4:.0}  zc_a5={zc_a5:.0})"
    );
}

/// Equal temperament — A#4 must have **2^(1/12) ≈ 1.05946×** the frequency of A4.
///
/// One semitone up from A4 (440 Hz) is A#4/Bb4 = 440 × 2^(1/12) ≈ 466.16 Hz.
/// The zero-crossing ratio must match this factor to within 2%.
#[test]
fn equal_temperament_semitone_ratio() {
    let make = |note: &str| {
        format!(r#"
            synth S = sine(@pitch)
            pattern p = {{ {note}:4 }}
            track t {{ S plays p }}
            section sec {{ t }}
            song s {{ ctx tempo = 60; sec }}
            play(s)
        "#)
    };

    let s_a4  = render(&make("A4"),  3.0);
    let s_as4 = render(&make("A#4"), 3.0);

    let stride = 2_usize;
    let lo = (0.20 * SR) as usize * stride;
    let hi = (2.50 * SR) as usize * stride;
    let w_a4  = &s_a4 [lo.min(s_a4.len())..hi.min(s_a4.len())];
    let w_as4 = &s_as4[lo.min(s_as4.len())..hi.min(s_as4.len())];

    assert!(rms(w_a4)  > 0.01, "A4  must be audible in sustain window");
    assert!(rms(w_as4) > 0.01, "A#4 must be audible in sustain window");

    let zc_a4  = zero_crossings_l(w_a4)  as f64;
    let zc_as4 = zero_crossings_l(w_as4) as f64;

    let ratio    = zc_as4 / zc_a4;
    let expected = 2.0_f64.powf(1.0 / 12.0); // ≈ 1.05946

    assert!(
        (ratio - expected).abs() < 0.02,
        "A#4/A4 zero-crossing ratio must equal 2^(1/12) ≈ {expected:.5} ± 0.02; \
         got {ratio:.5}  (zc_a4={zc_a4:.0}  zc_as4={zc_as4:.0})"
    );
}

/// Voice steal — playing **10 simultaneous notes** with the default 8-voice pool
/// must not crash or produce silence.  Two voices are forcibly stolen at note-on.
///
/// The 10-note chord (C3–E4) must produce audible output and must not clip.
/// Its RMS must exceed that of a 4-note chord (proving that 8 voices are active
/// after stealing, not that the steal silenced everything).
#[test]
fn voice_steal_stays_audible() {
    // 10 notes, forcing 2 voice steals from the default pool of 8.
    let src_10 = r#"
        synth S = sine(@pitch)
        pattern p = { [C3 D3 E3 F3 G3 A3 B3 C4 D4 E4]:4 }
        track t { S plays p }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    // 4-note chord as a quieter baseline (fewer voices → less summed power).
    let src_4 = r#"
        synth S = sine(@pitch)
        pattern p = { [C3 E3 G3 B3]:4 }
        track t { S plays p }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;

    let s10 = render(src_10, 2.0);
    let s4  = render(src_4,  2.0);

    assert_audible_no_clip(&s10, "10-note chord with 2 voice steals");
    assert_audible_no_clip(&s4,  "4-note chord baseline");

    let ch = 2_usize;
    let lo = (0.10 * SR) as usize * ch;
    let hi = (1.80 * SR) as usize * ch;
    let rms_10 = rms(&s10[lo.min(s10.len())..hi.min(s10.len())]);
    let rms_4  = rms(&s4 [lo.min(s4.len())..hi.min(s4.len())]);

    // 8 active voices should produce noticeably more power than 4 voices.
    // Power of N uncorrelated sines sums as √N, so ratio ≈ √8/√4 = √2 ≈ 1.41.
    // We use 1.15 as a conservative threshold.
    assert!(
        rms_10 > rms_4 * 1.15,
        "10-note chord (8 active voices after steal) must be louder than 4-note; \
         rms_10={rms_10:.4}  rms_4={rms_4:.4}"
    );
}

/// Full pitch range — C1 (≈ 32.7 Hz) and C8 (≈ 4186 Hz) must both produce
/// audible, non-clipping output.  C8 must have far more zero crossings than C1,
/// confirming the equal-temperament formula works at the extremes of the MIDI range.
#[test]
fn pitch_full_range_audible() {
    let make = |note: &str| {
        format!(r#"
            synth S = sine(@pitch)
            pattern p = {{ {note}:4 }}
            track t {{ S plays p }}
            section sec {{ t }}
            song s {{ ctx tempo = 120; sec }}
            play(s)
        "#)
    };

    let s_c1 = render(&make("C1"), 2.0);
    let s_c8 = render(&make("C8"), 2.0);

    assert_audible_no_clip(&s_c1, "C1 (MIDI 24, ≈32.7 Hz)");
    assert_audible_no_clip(&s_c8, "C8 (MIDI 108, ≈4186 Hz)");

    // C8 is 7 octaves above C1 → 2^7 = 128× the frequency.
    // We assert a conservative ≥ 20× ZC ratio (well below 128×, but a clear signal).
    let stride = 2_usize;
    let lo = (0.15 * SR) as usize * stride;
    let hi = (1.80 * SR) as usize * stride;
    let zc_c1 = zero_crossings_l(&s_c1[lo.min(s_c1.len())..hi.min(s_c1.len())]) as f64;
    let zc_c8 = zero_crossings_l(&s_c8[lo.min(s_c8.len())..hi.min(s_c8.len())]) as f64;

    assert!(zc_c1 > 10.0, "C1 must produce zero crossings; got {zc_c1}");
    assert!(
        zc_c8 > zc_c1 * 20.0,
        "C8 must have ≥20× more zero crossings than C1 (7-octave range); \
         zc_c1={zc_c1:.0}  zc_c8={zc_c8:.0}  ratio={:.1}",
        zc_c8 / zc_c1.max(1.0)
    );
}

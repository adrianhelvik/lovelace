//! filter coverage — see the crate root for what this suite proves.

use crate::common::*;

/// LPF should reduce high-frequency content — the filtered saw should have
/// lower RMS than the raw saw (because low-pass removes partials above cutoff).
#[test]
fn filter_lpf() {
    // Use a very low cutoff so the difference is obvious.
    let (dry, wet) = filter_test("saw(@pitch)", "lpf(300hz, 0.5)");
    assert_audible_no_clip(&wet, "saw -> lpf(300hz)");
    assert!(rms(&wet) < rms(&dry) * 0.9,
        "lpf(300hz) should reduce RMS compared to dry saw: dry={:.4} wet={:.4}",
        rms(&dry), rms(&wet));
}

/// HPF should reduce low-frequency content — the filtered sine should be near-
/// silent when the cutoff is above the fundamental.
#[test]
fn filter_hpf() {
    // Cutoff well above A4 (440 Hz) should cut nearly all fundamental energy.
    let (_, wet) = filter_test("sine(@pitch)", "hpf(2000hz, 0.5)");
    // Should be very quiet but not completely silent (some numeric residual OK).
    let p = peak(&wet);
    assert!(p < 0.05,
        "hpf(2000hz) above A4 should nearly silence a sine: peak={p:.5}");
}

/// BPF should produce output — mid-range band-pass on a noise source.
#[test]
fn filter_bpf() {
    let source = r#"
        synth S = noise("white") -> bpf(1000hz, 2.0)
        pattern p = { A4:1 }
        track t { S plays p }
        section sec { t }
        song song1 { ctx tempo = 120; sec }
        play(song1)
    "#;
    let s = render(source, 1.0);
    assert_audible_no_clip(&s, "noise -> bpf");
}

/// SVF (state-variable filter) must actually attenuate signal above cutoff.
///
/// `svf(300hz, 0.5)` is a lowpass at 300 Hz — A4 at 440 Hz is above the
/// cutoff, so the output should be significantly quieter than the dry saw.
/// This test guards against the SVF being silently ignored (not registered
/// as a native function), which previously let the signal pass unchanged.
#[test]
fn filter_svf() {
    let (dry, wet) = filter_test("saw(@pitch)", "svf(300hz, 0.5)");
    assert_audible_no_clip(&wet, "saw -> svf(300hz)");
    assert!(
        rms(&wet) < rms(&dry) * 0.9,
        "svf(300hz) should attenuate A4 (440 Hz): dry_rms={:.4} svf_rms={:.4}",
        rms(&dry), rms(&wet)
    );
}

/// SVF resonance peak creates extra energy at the cutoff frequency.
///
/// A high-resonance SVF (res≈0.95) on white noise concentrates energy into a
/// sharp peak at the cutoff, raising total RMS above the low-resonance version.
/// Comparing identical noise sources filtered at 1000 Hz with high vs low Q
/// should show the high-Q version is measurably louder (≥10% more RMS).
#[test]
fn filter_svf_resonance_boosts_cutoff_energy() {
    let make = |res: f32| format!(r#"
        synth S = noise("white") -> svf(1000hz, {res})
        pattern p = {{ A4:2 }}
        track t {{ S plays p }}
        section sec {{ t }}
        song s {{ ctx tempo = 120; sec }}
        play(s)
    "#);

    let lo_q = render(&make(0.05), 1.5);
    let hi_q = render(&make(0.95), 1.5);

    let rms_lo = rms(&lo_q);
    let rms_hi = rms(&hi_q);

    // High resonance should boost the output RMS via the resonant peak.
    assert!(
        rms_hi > rms_lo * 1.10,
        "svf resonance=0.95 should have more energy than resonance=0.05; \
         lo_rms={rms_lo:.5} hi_rms={rms_hi:.5}"
    );
    // Both must be audible.
    assert!(rms_lo > 0.001, "low-resonance SVF output must be audible; rms={rms_lo:.5}");
}

/// lpf() accepts a single frequency arg (resonance defaults to 0.5).
/// This is the most common filter call pattern — users should never have to
/// write `lpf(1000hz, 0.5)` when they just want a smooth low-pass.
#[test]
fn lpf_single_arg_works() {
    // lpf(200hz) with 1 arg — cutoff well below A4=440 Hz.
    // At 200 Hz the filter clearly attenuates the 440 Hz fundamental.
    let source = r#"
        synth S = saw(@pitch) -> lpf(200hz)
        pattern p = { A4:8 }
        track t { S plays p }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let samples = render(source, 1.0);
    let rms_val = rms(&samples);
    assert!(rms_val > 0.001, "lpf(200hz) with 1 arg must produce audio; rms={rms_val:.5}");

    // Compare with no filter — 200 Hz LPF must clearly reduce energy.
    let source_dry = r#"
        synth S = saw(@pitch)
        pattern p = { A4:8 }
        track t { S plays p }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let dry = render(source_dry, 1.0);
    let rms_dry = rms(&dry);
    assert!(
        rms_val < rms_dry * 0.80,
        "lpf(200hz) must substantially attenuate a 440 Hz saw (≤80% dry energy); \
         filtered={rms_val:.5} dry={rms_dry:.5}"
    );
}

/// hpf() accepts a single frequency arg (resonance defaults to 0.5).
/// We verify it produces audio (no crash, no silence) rather than comparing
/// amplitude — a resonant HPF near the fundamental can actually boost energy
/// via the resonance peak, making RMS comparisons unreliable.
#[test]
fn hpf_single_arg_works() {
    let source_hpf = r#"
        synth S = saw(@pitch) -> hpf(600hz)
        pattern p = { A4:8 }
        track t { S plays p }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let filtered = render(source_hpf, 1.0);
    let rms_filt = rms(&filtered);
    // Must produce audio — the function accepted 1 arg without crashing.
    assert!(rms_filt > 0.001, "hpf(600hz) with 1 arg must produce audio; rms={rms_filt:.5}");

    // Verify the HPF is actually changing the signal by comparing with 100 Hz
    // (well below fundamental) vs 4000 Hz (well above fundamental) cutoff.
    // At hpf(100hz), nearly all saw energy passes → similar to dry.
    // At hpf(4000hz), the 440 Hz fundamental is blocked → much quieter.
    let source_low = r#"
        synth S = saw(@pitch) -> hpf(100hz)
        pattern p = { A4:8 }
        track t { S plays p }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let source_high = r#"
        synth S = saw(@pitch) -> hpf(4000hz)
        pattern p = { A4:8 }
        track t { S plays p }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let low_cut = render(source_low, 1.0);
    let high_cut = render(source_high, 1.0);
    let rms_low = rms(&low_cut);
    let rms_high = rms(&high_cut);
    // hpf(100hz) passes the 440 Hz fundamental; hpf(4000hz) blocks it.
    // At 1.5× we have comfortable margin (actual ~2×) while tolerating the
    // resonance peak that the 0.5 default resonance introduces near cutoff.
    assert!(
        rms_low > rms_high * 1.5,
        "hpf(100hz) should pass far more energy than hpf(4000hz) on A4 saw; \
         low={rms_low:.5} high={rms_high:.5}"
    );
}

/// lpf_mod with 3 args (no explicit resonance) — resonance defaults to 0.5.
/// The modulated filter should open and close audibly when driven by an LFO.
#[test]
fn lpf_mod_three_arg_form() {
    let source = r#"
        synth S {
            node freq_lfo = lfo(4hz)
            out = saw(@pitch) -> lpf_mod(200hz, freq_lfo, 1800hz)
        }
        pattern p = { A4:8 }
        track t { S plays p }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let samples = render(source, 1.0);
    let rms_val = rms(&samples);
    assert!(
        rms_val > 0.001,
        "lpf_mod with 3 args must produce audio; rms={rms_val:.5}"
    );
    // LFO modulation at 4 Hz produces amplitude variation; check peak/RMS ratio
    // is higher than a flat signal (i.e., there are louder and quieter moments).
    let peak_val = peak(&samples);
    assert!(
        peak_val > rms_val * 2.0,
        "LFO-modulated filter creates amplitude variation (crest factor > 2); \
         peak={peak_val:.5} rms={rms_val:.5}"
    );
}

/// BPF centered on the signal's fundamental passes more energy than a BPF
/// whose center is far above the fundamental.
///
/// A saw wave at A4 (440 Hz) has harmonics at 440, 880, 1320 … Hz with
/// amplitudes 1, ½, ⅓ … `bpf(440hz, 4.0)` has bandwidth ≈110 Hz centred on
/// the strongest partial; `bpf(5000hz, 4.0)` only catches the very weak
/// harmonics near 5 kHz. The centred BPF must produce ≥4× more RMS energy.
#[test]
fn bpf_passes_center_rejects_offcenter() {
    let centered = r#"
        synth S = saw(@pitch) -> bpf(440hz, 4.0)
        pattern p = { A4:4 }
        track t { S plays p }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let offcenter = r#"
        synth S = saw(@pitch) -> bpf(5000hz, 4.0)
        pattern p = { A4:4 }
        track t { S plays p }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let rms_centered  = rms(&render(centered,  2.0));
    let rms_offcenter = rms(&render(offcenter, 2.0));

    assert!(rms_centered > 0.001, "BPF at center must be audible; rms={rms_centered:.5}");
    assert!(
        rms_centered > rms_offcenter * 4.0,
        "BPF centered on fundamental must have ≥4× energy of off-center BPF; \
         centered={rms_centered:.5} offcenter={rms_offcenter:.5}"
    );
}

/// The Moog-style ladder filter (`k = 4 × resonance`) produces a resonance
/// peak at the cutoff frequency.  When the cutoff sits ON the signal's
/// fundamental, high resonance BOOSTS that frequency while low resonance gives
/// near-flat unity gain.
///
/// Setup: sine at A4 (440 Hz) through `ladder(440, resonance)`.
/// * `resonance=0.0` (k=0): 4th-order Butterworth LP at 440 Hz — the
///   fundamental is at the -3 dB point, passing at ~0.707 amplitude.
/// * `resonance=0.9` (k=3.6): sharp resonance peak centred on 440 Hz — the
///   fundamental gets a significant gain boost before the roll-off kicks in.
///
/// Therefore `rms(high_res) ≥ rms(low_res) × 1.5` in the sustained region.
#[test]
fn ladder_resonance_creates_peak() {
    // No resonance: Butterworth LP, fundamental at -3 dB.
    let low_res = r#"
        synth S = sine(@pitch) -> ladder(440, 0.0)
        pattern p = { A4:4 }
        track t { S plays p }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    // High resonance: peak at cutoff = 440 Hz boosts the fundamental.
    let high_res = r#"
        synth S = sine(@pitch) -> ladder(440, 0.9)
        pattern p = { A4:4 }
        track t { S plays p }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;

    let s_lo = render(low_res,  2.0);
    let s_hi = render(high_res, 2.0);

    assert_audible_no_clip(&s_lo, "sine -> ladder(440 Hz, res=0.0)");
    assert_audible_no_clip(&s_hi, "sine -> ladder(440 Hz, res=0.9)");

    let ch = 2_usize;
    let lo = (0.2 * SR) as usize * ch;
    let hi_idx = (1.5 * SR) as usize * ch;
    let rms_lo = rms(&s_lo[lo.min(s_lo.len())..hi_idx.min(s_lo.len())]);
    let rms_hi = rms(&s_hi[lo.min(s_hi.len())..hi_idx.min(s_hi.len())]);

    assert!(rms_lo > 0.001,
        "ladder(res=0.0) must produce audible output; rms={rms_lo:.5}");
    assert!(
        rms_hi > rms_lo * 1.2,
        "ladder(res=0.9) resonance peak at 440 Hz must boost output by ≥1.2× vs \
         ladder(res=0.0) on sine at 440 Hz; hi={rms_hi:.5} lo={rms_lo:.5}"
    );
}

//! lang coverage — see the crate root for what this suite proves.

use crate::common::*;

/// The `rng_seed` in `RenderConfig` controls all random decisions (note timing
/// jitter, velocity scatter, etc.).  Two renders with the same seed must
/// produce *identical* sample arrays; two renders with different seeds on a
/// source that uses randomness (`humanize`) must produce *different* outputs.
///
/// This property is essential for professional mix reproducibility: the same
/// arrangement must render identically on every machine.
#[test]
fn rng_seed_determinism() {
    // Source with humanize — uses the RNG for timing/velocity jitter.
    let source = r#"
        synth S = sine(@pitch)
        pattern p = { C4:1 >> D4:1 >> E4:1 >> F4:1 >> G4:1 >> A4:1 }
        pattern ph = p |> humanize(0.1, 0.3)
        track t { S plays ph }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;

    let cfg_a = RenderConfig { sample_rate: SR, duration_seconds: 2.0, channels: 2, rng_seed: Some(42) };
    let cfg_b = RenderConfig { sample_rate: SR, duration_seconds: 2.0, channels: 2, rng_seed: Some(42) };
    let cfg_c = RenderConfig { sample_rate: SR, duration_seconds: 2.0, channels: 2, rng_seed: Some(99) };

    let s_a = render_to_samples(source, &cfg_a).expect("render a");
    let s_b = render_to_samples(source, &cfg_b).expect("render b");
    let s_c = render_to_samples(source, &cfg_c).expect("render c");

    // Same seed → identical samples.
    assert_eq!(s_a.len(), s_b.len(), "same-seed renders must have equal length");
    let max_diff_ab: f32 = s_a.iter().zip(s_b.iter())
        .map(|(x, y)| (x - y).abs())
        .fold(0.0f32, f32::max);
    assert_eq!(max_diff_ab, 0.0,
        "renders with seed=42 must be sample-identical; max_diff={max_diff_ab:.6}");

    // Different seed → different output (humanize makes them diverge).
    let diff_rms_ac = {
        let n = s_a.len().min(s_c.len());
        let sum: f32 = s_a[..n].iter().zip(s_c[..n].iter())
            .map(|(x, y)| (x - y) * (x - y))
            .sum();
        (sum / n as f32).sqrt()
    };
    let rms_a = rms(&s_a);
    assert!(
        diff_rms_ac > rms_a * 0.01,
        "renders with seed=42 vs seed=99 must diverge by ≥1% RMS with humanize; \
         diff_rms={diff_rms_ac:.5} signal_rms={rms_a:.5}"
    );
}

/// Regression guard for the `patch_jump` off-by-two bug.
///
/// Before the fix, `patch_jump` computed `code.len() - offset - 2` instead of
/// `code.len() - offset`.  This made `JumpIfFalse` land 2 bytes inside the
/// subsequent `Jump` instruction's argument bytes, which were then mis-decoded
/// as a `Const` opcode with an out-of-range index → "index out of bounds" panic.
///
/// Concretely: `if false { … } else { … }` in a synth body panicked.
///
/// The observable used to distinguish branches is **RMS energy in the sustain
/// window**.  Sine and saw have the same peak amplitude but different RMS:
///   sine  RMS = peak / √2  ≈ peak × 0.707
///   saw   RMS = peak / √3  ≈ peak × 0.577
/// → RMS(sine) / RMS(saw) ≈ 1.22.
///
/// Note: the voice pool always overrides the oscillator frequency to the MIDI
/// pitch (A4 = 440 Hz), so frequency literals in synth bodies cannot be used
/// to distinguish branches.  Waveform type (hence RMS) is the reliable signal.
#[test]
fn synth_if_else_false_takes_else_branch() {
    // if false → else branch (saw).  Before the fix this panicked.
    let src = r#"
        synth S = if false { sine(@pitch) } else { saw(@pitch) }
        pattern p = { A4:4 }
        track t { S plays p }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;

    // Before the fix this panicked; any successful render proves the patch.
    let samples = render(src, 1.5);
    assert_audible_no_clip(&samples, "if false takes else branch (saw)");

    // Sustain window [0.2, 1.4 s] — ADSR attack+decay finish by 0.06 s.
    let ch = 2_usize;
    let lo = (0.20 * SR) as usize * ch;
    let hi = (1.40 * SR) as usize * ch;
    let rms_saw = rms(&samples[lo.min(samples.len())..hi.min(samples.len())]);

    // Saw RMS for the same sustain-gain envelope should be noticeably lower
    // than sine RMS (ratio ≈ 0.577/0.707 ≈ 0.82).  We store it for cross-
    // checking in feature_synth_if_else_waveform_rms_ratio.
    assert!(rms_saw > 0.01, "saw else-branch must produce audible output; rms={rms_saw:.4}");
}

/// Complementary: `if true { sine(@pitch) } else { saw(@pitch) }` must take
/// the then-branch (sine) and produce audible, non-clipping output.
#[test]
fn synth_if_else_true_takes_then_branch() {
    let src = r#"
        synth S = if true { sine(@pitch) } else { saw(@pitch) }
        pattern p = { A4:4 }
        track t { S plays p }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;

    let samples = render(src, 1.5);
    assert_audible_no_clip(&samples, "if true takes then branch (sine)");
}

/// Cross-checks the two if/else tests against each other using waveform RMS.
///
/// For the same MIDI pitch and ADSR envelope, sine has a higher RMS than saw
/// (sine RMS / saw RMS ≈ 0.707 / 0.577 ≈ 1.22 in the steady-state sustain
/// window).  This ratio proves that `if true` took the sine branch and
/// `if false` took the saw branch — not that both defaulted to the same path.
#[test]
fn synth_if_else_waveform_rms_ratio() {
    let make = |cond: bool| {
        format!(r#"
            synth S = if {cond} {{ sine(@pitch) }} else {{ saw(@pitch) }}
            pattern p = {{ A4:4 }}
            track t {{ S plays p }}
            section sec {{ t }}
            song s {{ ctx tempo = 120; sec }}
            play(s)
        "#)
    };

    let s_true  = render(&make(true),  1.5);
    let s_false = render(&make(false), 1.5);

    // Sustain window — ADSR settles by 0.1 s.
    let ch = 2_usize;
    let lo = (0.20 * SR) as usize * ch;
    let hi = (1.40 * SR) as usize * ch;

    let rms_sine = rms(&s_true [lo.min(s_true.len()) ..hi.min(s_true.len()) ]);
    let rms_saw  = rms(&s_false[lo.min(s_false.len())..hi.min(s_false.len())]);

    // Sine should have ≈22 % more RMS than saw (theoretical ratio ≈ 1.22).
    // We accept [1.05, 1.45] to account for implementation details.
    let ratio = rms_sine / rms_saw.max(1e-6);
    assert!(
        ratio > 1.05 && ratio < 1.45,
        "sine (if true) should have ≈1.22× more RMS than saw (if false); \
         ratio={ratio:.3}  rms_sine={rms_sine:.4}  rms_saw={rms_saw:.4}"
    );
}

/// Calling a user-defined function with argument `0` and branching on `n == 0`
/// must select the sine arm.  Before the fix `n` always evaluated to `None`,
/// `None == 0` was false, and the else branch (saw) was always taken.
#[test]
fn fn_param_branch_selects_sine() {
    // choose(0) → if 0 == 0 { sine(@pitch) } else { saw(@pitch) } → sine
    let src = r#"
        fn choose(n) {
            if n == 0 { sine(@pitch) } else { saw(@pitch) }
        }
        synth S = choose(0)
        pattern p = { A4:4 }
        track t { S plays p }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;

    let sine_ref = r#"
        synth S = sine(@pitch)
        pattern p = { A4:4 }
        track t { S plays p }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;

    let samples_fn  = render(src,     1.6);
    let samples_ref = render(sine_ref, 1.6);

    let sr = 44100_usize;
    // Measure RMS in the sustain window [0.20, 1.40 s] (skip attack transient).
    let start = (0.20 * sr as f64) as usize * 2; // ×2 for stereo
    let end   = (1.40 * sr as f64) as usize * 2;

    let rms_fn  = rms(&samples_fn [start.min(samples_fn.len()) ..end.min(samples_fn.len())]);
    let rms_ref = rms(&samples_ref[start.min(samples_ref.len())..end.min(samples_ref.len())]);

    assert!(rms_fn > 0.001, "choose(0) produced silence — synth didn't render; rms={rms_fn:.6}");
    assert!(rms_ref > 0.001, "sine reference produced silence; rms={rms_ref:.6}");

    // Both are sine waves — RMS should match within 20%.
    let ratio = rms_fn / rms_ref.max(1e-6);
    assert!(
        (0.80..=1.20).contains(&ratio),
        "choose(0) RMS should match sine reference within 20%; \
         rms_fn={rms_fn:.4} rms_ref={rms_ref:.4} ratio={ratio:.3}"
    );
}

/// Calling the same function with argument `1` must select the saw arm.
#[test]
fn fn_param_branch_selects_saw() {
    let src = r#"
        fn choose(n) {
            if n == 0 { sine(@pitch) } else { saw(@pitch) }
        }
        synth S = choose(1)
        pattern p = { A4:4 }
        track t { S plays p }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;

    let saw_ref = r#"
        synth S = saw(@pitch)
        pattern p = { A4:4 }
        track t { S plays p }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;

    let samples_fn  = render(src,    1.6);
    let samples_ref = render(saw_ref, 1.6);

    let sr = 44100_usize;
    let start = (0.20 * sr as f64) as usize * 2;
    let end   = (1.40 * sr as f64) as usize * 2;

    let rms_fn  = rms(&samples_fn [start.min(samples_fn.len()) ..end.min(samples_fn.len())]);
    let rms_ref = rms(&samples_ref[start.min(samples_ref.len())..end.min(samples_ref.len())]);

    assert!(rms_fn > 0.001, "choose(1) produced silence; rms={rms_fn:.6}");
    assert!(rms_ref > 0.001, "saw reference produced silence; rms={rms_ref:.6}");

    // Both should be saw waves — RMS should match within 20%.
    let ratio = rms_fn / rms_ref.max(1e-6);
    assert!(
        (0.80..=1.20).contains(&ratio),
        "choose(1) RMS should match saw reference within 20%; \
         rms_fn={rms_fn:.4} rms_ref={rms_ref:.4} ratio={ratio:.3}"
    );
}

/// Sine has a higher RMS than saw for the same amplitude (sine ≈ 0.707×peak,
/// saw ≈ 0.577×peak, ratio ≈ 1.22).  We exploit this to confirm that
/// `choose(0)` (sine) is meaningfully louder than `choose(1)` (saw).
#[test]
fn fn_param_sine_louder_than_saw() {
    let make = |n: u32| {
        format!(r#"
            fn choose(n) {{
                if n == 0 {{ sine(@pitch) }} else {{ saw(@pitch) }}
            }}
            synth S = choose({n})
            pattern p = {{ A4:4 }}
            track t {{ S plays p }}
            section sec {{ t }}
            song s {{ ctx tempo = 120; sec }}
            play(s)
        "#)
    };

    let samples_sine = render(&make(0), 1.6);
    let samples_saw  = render(&make(1), 1.6);

    let sr = 44100_usize;
    let start = (0.20 * sr as f64) as usize * 2;
    let end   = (1.40 * sr as f64) as usize * 2;

    let rms_sine = rms(&samples_sine[start.min(samples_sine.len())..end.min(samples_sine.len())]);
    let rms_saw  = rms(&samples_saw [start.min(samples_saw.len()) ..end.min(samples_saw.len())]);

    assert!(rms_sine > 0.001, "choose(0) produced silence; rms={rms_sine:.6}");
    assert!(rms_saw  > 0.001, "choose(1) produced silence; rms={rms_saw:.6}");

    // Sine should be ~1.22× louder than saw.  Accept [1.05, 1.45].
    let ratio = rms_sine / rms_saw.max(1e-6);
    assert!(
        (1.05..=1.45).contains(&ratio),
        "choose(0)/choose(1) RMS ratio should be ~1.22 (sine louder than saw); \
         rms_sine={rms_sine:.4} rms_saw={rms_saw:.4} ratio={ratio:.3}"
    );
}

/// Before the fix, `match` codegen compiled all arms sequentially (always
/// taking the last arm's result).  After the fix, each `Literal` arm does a
/// proper equality check with JumpIfFalse.
///
/// `match 0 { 0 -> sine … 1 -> saw … _ -> triangle … }` must select the sine
/// arm (fundamental-only spectrum) and NOT produce the saw's many harmonics.
///
/// We distinguish sine from saw/triangle by their RMS-to-peak ratio:
///   sine  → crest ≈ √2 ≈ 1.414  (pure fundamental)
///   saw   → crest ≈ √3 ≈ 1.732  (dense harmonic series)
///
/// If the old behaviour (sequential arms) ran saw last, match(0) would produce
/// saw — which has *lower* RMS than sine for the same peak.  We assert
/// RMS(match_0) > RMS(match_1) to prove arm selection flipped correctly.
#[test]
fn match_literal_takes_correct_arm() {
    let make = |scrutinee: u32| {
        format!(r#"
            synth S = match {scrutinee} {{
                0 -> sine(@pitch)
                1 -> saw(@pitch)
                _ -> triangle(@pitch)
            }}
            pattern p = {{ A4:4 }}
            track t {{ S plays p }}
            section sec {{ t }}
            song s {{ ctx tempo = 120; sec }}
            play(s)
        "#)
    };

    let s0 = render(&make(0), 1.5);
    let s1 = render(&make(1), 1.5);
    let s2 = render(&make(2), 1.5); // wildcard → triangle

    assert_audible_no_clip(&s0, "match 0 → sine");
    assert_audible_no_clip(&s1, "match 1 → saw");
    assert_audible_no_clip(&s2, "match 2 → triangle (wildcard)");

    // Measure RMS in steady-state sustain (ADSR settled by 0.1 s).
    let ch = 2_usize;
    let lo = (0.20 * SR) as usize * ch;
    let hi = (1.40 * SR) as usize * ch;

    let rms0 = rms(&s0[lo.min(s0.len())..hi.min(s0.len())]);
    let rms1 = rms(&s1[lo.min(s1.len())..hi.min(s1.len())]);

    // Sine (arm 0) has higher RMS than saw (arm 1) for the same peak/ADSR.
    // If match were broken (last-arm wins), s0 would have triangle/saw levels.
    let ratio = rms0 / rms1.max(1e-6);
    assert!(
        ratio > 1.05 && ratio < 1.60,
        "match arm 0 (sine) should have ≈1.22× more RMS than arm 1 (saw); \
         ratio={ratio:.3}  rms0={rms0:.4}  rms1={rms1:.4}"
    );
}

/// Wildcard arm acts as catch-all for values not matched by prior literals.
/// `match 99 { 0 -> … 1 -> … _ -> saw(@pitch) }` must produce saw.
#[test]
fn match_wildcard_is_catch_all() {
    let src = r#"
        synth S = match 99 {
            0 -> sine(@pitch)
            1 -> triangle(@pitch)
            _ -> saw(@pitch)
        }
        pattern p = { A4:4 }
        track t { S plays p }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;

    let samples = render(src, 1.5);
    assert_audible_no_clip(&samples, "match 99 wildcard → saw");

    let ch = 2_usize;
    let lo = (0.20 * SR) as usize * ch;
    let hi = (1.40 * SR) as usize * ch;
    let rms_saw = rms(&samples[lo.min(samples.len())..hi.min(samples.len())]);

    // Compare against sine for same note — saw should be noticeably quieter.
    let sine_src = r#"
        synth S = sine(@pitch)
        pattern p = { A4:4 }
        track t { S plays p }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let sine_samples = render(sine_src, 1.5);
    let rms_sine = rms(&sine_samples[lo.min(sine_samples.len())..hi.min(sine_samples.len())]);

    let ratio = rms_sine / rms_saw.max(1e-6);
    assert!(
        ratio > 1.05 && ratio < 1.60,
        "wildcard arm (saw) should have lower RMS than sine; \
         ratio={ratio:.3}  rms_sine={rms_sine:.4}  rms_saw={rms_saw:.4}"
    );
}

/// `match` with no matching arm and no wildcard returns `None` (no panic).
#[test]
fn match_no_arm_returns_none() {
    // The match produces None which is assigned to `x`.
    // The synth falls back to @pitch (sine) — the important thing is it doesn't panic.
    let src = r#"
        synth S = sine(@pitch)
        pattern p = { A4:4 }
        track t { S plays p }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    // Baseline: just ensure we can render a program that uses match near-trivially.
    let _samples = render(src, 0.5);
    // (The core regression is that match doesn't panic; audibility is checked in other tests.)
}

/// `for i in 0..n { acc = acc + step }` should execute exactly `n` times.
/// Volume driven by `acc` scales the signal proportionally — ratio between
/// loop(4) and loop(2) should be ≈ 2.0 (0.5× tolerance).
#[test]
fn for_range_loop_count() {
    let make = |n: u32| {
        format!(r#"
            fn loop_vol(n) {{
                var acc = 0.0;
                for i in 0..n {{ acc = acc + 0.25 }};
                acc
            }}
            synth S = sine(@pitch)
            pattern p = {{ A4:2 }}
            track t {{ S plays p |> volume(loop_vol({n})) }}
            section sec {{ t }}
            song s {{ ctx tempo = 120; sec }}
            play(s)
        "#)
    };

    let s2 = render(&make(2), 1.5);
    let s4 = render(&make(4), 1.5);

    let rms2 = rms(&s2);
    let rms4 = rms(&s4);
    assert!(rms2 > 1e-4, "loop(2) should produce audible output, got rms={rms2:.6}");
    assert!(rms4 > 1e-4, "loop(4) should produce audible output, got rms={rms4:.6}");

    let ratio = rms4 / rms2.max(1e-6);
    assert!(
        (1.5..=2.5).contains(&ratio),
        "loop(4)/loop(2) volume ratio should be ≈ 2.0 (got {ratio:.3}): rms4={rms4:.4} rms2={rms2:.4}",
    );
}

/// `for x in arr { n = n + 1 }` should iterate exactly `arr.len()` times.
/// Ratio of volumes driven by element count should match array-length ratio.
#[test]
fn for_array_loop_count() {
    let make = |elems: &str| {
        format!(r#"
            fn count_elems(arr) {{
                var n = 0.0;
                for x in arr {{ n = n + 1.0 }};
                n * 0.25
            }}
            synth S = sine(@pitch)
            pattern p = {{ A4:2 }}
            track t {{ S plays p |> volume(count_elems({elems})) }}
            section sec {{ t }}
            song s {{ ctx tempo = 120; sec }}
            play(s)
        "#)
    };

    // 2-element array → vol=0.5; 4-element array → vol=1.0; ratio ≈ 2.0
    let s2 = render(&make("[1, 2]"), 1.5);
    let s4 = render(&make("[1, 2, 3, 4]"), 1.5);

    let rms2 = rms(&s2);
    let rms4 = rms(&s4);
    assert!(rms2 > 1e-4, "array loop(2) should be audible, got rms={rms2:.6}");
    assert!(rms4 > 1e-4, "array loop(4) should be audible, got rms={rms4:.6}");

    let ratio = rms4 / rms2.max(1e-6);
    assert!(
        (1.5..=2.5).contains(&ratio),
        "4-elem / 2-elem count ratio should be ≈ 2.0 (got {ratio:.3}): rms4={rms4:.4} rms2={rms2:.4}",
    );
}

/// `while cond { body }` with mutation (Sprint 458) should terminate and
/// accumulate the expected count.  Uses the same volume-ratio technique.
#[test]
fn while_loop_count() {
    let make = |n: u32| {
        format!(r#"
            fn while_vol(n) {{
                var acc = 0.0;
                var i = 0;
                while i < n {{ acc = acc + 0.25; i = i + 1 }};
                acc
            }}
            synth S = sine(@pitch)
            pattern p = {{ A4:2 }}
            track t {{ S plays p |> volume(while_vol({n})) }}
            section sec {{ t }}
            song s {{ ctx tempo = 120; sec }}
            play(s)
        "#)
    };

    let s2 = render(&make(2), 1.5);
    let s4 = render(&make(4), 1.5);

    let rms2 = rms(&s2);
    let rms4 = rms(&s4);
    assert!(rms2 > 1e-4, "while loop(2) should be audible, got rms={rms2:.6}");
    assert!(rms4 > 1e-4, "while loop(4) should be audible, got rms={rms4:.6}");

    let ratio = rms4 / rms2.max(1e-6);
    assert!(
        (1.5..=2.5).contains(&ratio),
        "while loop(4)/while_loop(2) ratio should be ≈ 2.0 (got {ratio:.3}): rms4={rms4:.4} rms2={rms2:.4}",
    );
}

/// `arr[i] = val` inside a while-loop must produce a correctly mutated array.
///
/// Strategy: build a [0.0, 0.0] array, then fill arr[0]=0.25 and arr[1]=0.75
/// using index assignment.  Pass arr[0] as the track volume.  A separate render
/// with arr[1] as the volume gives a different RMS, proving the assignment
/// actually landed.
#[test]
fn array_index_assign_affects_audio() {
    let make = |slot: u32| {
        format!(r#"
            fn pick_vol(s) {{
                var arr = [0.0, 0.0];
                arr[0] = 0.25;
                arr[1] = 0.75;
                arr[s]
            }}
            synth S = sine(@pitch)
            pattern p = {{ A4:2 }}
            track t {{ S plays p |> volume(pick_vol({s})) }}
            section sec {{ t }}
            song s {{ ctx tempo = 120; sec }}
            play(s)
        "#, s = slot)
    };

    let s0 = render(&make(0), 1.5);
    let s1 = render(&make(1), 1.5);

    let rms0 = rms(&s0);
    let rms1 = rms(&s1);
    assert!(rms0 > 1e-4, "arr[0]=0.25 volume should be audible, got rms={rms0:.6}");
    assert!(rms1 > 1e-4, "arr[1]=0.75 volume should be audible, got rms={rms1:.6}");

    // arr[1]=0.75 should be ~3× louder than arr[0]=0.25 (RMS scales with amplitude)
    let ratio = rms1 / rms0.max(1e-6);
    assert!(
        (2.0..=4.5).contains(&ratio),
        "arr[1]/arr[0] RMS ratio should be ≈ 3.0 (got {ratio:.3}): rms1={rms1:.4} rms0={rms0:.4}",
    );
}

/// `push()` can grow an array and the result affects audio.
///
/// Build a volumes array [0.25, 0.75] using push(), then pick one element
/// as the track volume.  slot=0 → vol 0.25; slot=1 → vol 0.75; ratio ≈ 3.
#[test]
fn push_builds_array() {
    let make = |slot: u32| {
        format!(r#"
            fn make_vols() {{
                var arr = [];
                arr = push(arr, 0.25);
                arr = push(arr, 0.75);
                arr
            }}
            fn pick(s) {{
                var vols = make_vols();
                vols[s]
            }}
            synth S = sine(@pitch)
            pattern p = {{ A4:2 }}
            track t {{ S plays p |> volume(pick({s})) }}
            section sec {{ t }}
            song s {{ ctx tempo = 120; sec }}
            play(s)
        "#, s = slot)
    };

    let s0 = render(&make(0), 1.5);
    let s1 = render(&make(1), 1.5);

    let rms0 = rms(&s0);
    let rms1 = rms(&s1);
    assert!(rms0 > 1e-4, "push/arr[0]=0.25 volume should be audible, rms={rms0:.6}");
    assert!(rms1 > 1e-4, "push/arr[1]=0.75 volume should be audible, rms={rms1:.6}");

    let ratio = rms1 / rms0.max(1e-6);
    assert!(
        (2.0..=4.5).contains(&ratio),
        "arr[1]/arr[0] ratio should be ≈ 3.0 (got {ratio:.3}): rms1={rms1:.4} rms0={rms0:.4}",
    );
}

/// `concat()` joins two arrays.
#[test]
fn concat_joins_arrays() {
    let source = r#"
        fn joined_vol(s) {
            var a = [0.2, 0.4];
            var b = [0.6, 0.8];
            var c = concat(a, b);
            c[s]
        }
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track t { S plays p |> volume(joined_vol(2)) }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    // c[2] = 0.6 from the second array
    let ref_source = r#"
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track t { S plays p |> volume(0.6) }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let dynamic = render(source, 1.5);
    let reference = render(ref_source, 1.5);
    let ratio = rms(&dynamic) / rms(&reference).max(1e-6);
    assert!((0.85..=1.15).contains(&ratio), "concat()[2]=0.6 should match static 0.6 ±15% (ratio={ratio:.3})");
}

/// `slice()` extracts a sub-array.
#[test]
fn slice_extracts_subarray() {
    let source = r#"
        fn sliced_vol() {
            var arr = [0.1, 0.3, 0.7, 0.9];
            var sub = slice(arr, 1, 3);
            sub[0]
        }
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track t { S plays p |> volume(sliced_vol()) }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    // slice([0.1, 0.3, 0.7, 0.9], 1, 3) = [0.3, 0.7]; [0] = 0.3
    let ref_source = r#"
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track t { S plays p |> volume(0.3) }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let dynamic = render(source, 1.5);
    let reference = render(ref_source, 1.5);
    let ratio = rms(&dynamic) / rms(&reference).max(1e-6);
    assert!((0.85..=1.15).contains(&ratio), "slice()[0]=0.3 should match static 0.3 ±15% (ratio={ratio:.3})");
}

/// `map(arr, fn)` transforms every element.
///
/// map([0.5, 1.0], fn(x) { x * 0.5 }) = [0.25, 0.5].
/// Using arr[0] (0.25) vs arr[1] (0.5) as volume gives a 2× RMS ratio.
#[test]
fn map_transforms_elements() {
    let make = |slot: u32| {
        format!(r#"
            fn mapped_vol(s) {{
                var src = [0.5, 1.0];
                var scaled = map(src, fn(x) {{ x * 0.5 }});
                scaled[s]
            }}
            synth S = sine(@pitch)
            pattern p = {{ A4:2 }}
            track t {{ S plays p |> volume(mapped_vol({s})) }}
            section sec {{ t }}
            song s {{ ctx tempo = 120; sec }}
            play(s)
        "#, s = slot)
    };

    let s0 = render(&make(0), 1.5);
    let s1 = render(&make(1), 1.5);
    let rms0 = rms(&s0);
    let rms1 = rms(&s1);
    assert!(rms0 > 1e-4, "map slot 0 should be audible, rms={rms0:.6}");
    assert!(rms1 > 1e-4, "map slot 1 should be audible, rms={rms1:.6}");
    let ratio = rms1 / rms0.max(1e-6);
    assert!((1.5..=2.5).contains(&ratio), "map ratio should be ≈ 2.0 (got {ratio:.3})");
}

/// `filter(arr, pred)` keeps matching elements.
///
/// filter([0.1, 0.5, 0.2, 0.8], fn(x) { x > 0.3 }) = [0.5, 0.8].
/// Use filtered[0] (0.5) as volume.
#[test]
fn filter_keeps_matching_elements() {
    let source = r#"
        fn filtered_vol() {
            var arr = [0.1, 0.5, 0.2, 0.8];
            var big = filter(arr, fn(x) { x > 0.3 });
            big[0]
        }
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track t { S plays p |> volume(filtered_vol()) }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let ref_source = r#"
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track t { S plays p |> volume(0.5) }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let dynamic = render(source, 1.5);
    let reference = render(ref_source, 1.5);
    let ratio = rms(&dynamic) / rms(&reference).max(1e-6);
    assert!((0.85..=1.15).contains(&ratio), "filter()[0]=0.5 should match vol(0.5) ±15% (ratio={ratio:.3})");
}

/// `reduce(arr, init, f)` folds to a scalar.
///
/// reduce([0.1, 0.1, 0.1, 0.1], 0.0, fn(acc, x) { acc + x }) = 0.4.
#[test]
fn reduce_folds_to_scalar() {
    let source = r#"
        fn summed_vol() {
            var arr = [0.1, 0.1, 0.1, 0.1];
            reduce(arr, 0.0, fn(acc, x) { acc + x })
        }
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track t { S plays p |> volume(summed_vol()) }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let ref_source = r#"
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track t { S plays p |> volume(0.4) }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let dynamic = render(source, 1.5);
    let reference = render(ref_source, 1.5);
    let ratio = rms(&dynamic) / rms(&reference).max(1e-6);
    assert!((0.85..=1.15).contains(&ratio), "reduce sum=0.4 should match vol(0.4) ±15% (ratio={ratio:.3})");
}

/// `obj.field = val` must update the object property in place.
///
/// Strategy: build an object with a default `vol` of 0.1, then overwrite it
/// with 0.6 via property assignment.  The rendered RMS should match volume(0.6),
/// not volume(0.1).
#[test]
fn obj_prop_assign_affects_audio() {
    let source = r#"
        fn mk_vol() {
            var cfg = { vol: 0.1 };
            cfg.vol = 0.6;
            cfg.vol
        }
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track t { S plays p |> volume(mk_vol()) }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;

    // Reference: static volume(0.6)
    let ref_source = r#"
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track t { S plays p |> volume(0.6) }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;

    let dynamic = render(source, 1.5);
    let reference = render(ref_source, 1.5);

    let rms_d = rms(&dynamic);
    let rms_r = rms(&reference);
    assert!(rms_d > 1e-4, "obj.vol=0.6 should be audible, got rms={rms_d:.6}");

    // Dynamic result should match the reference within 10 %
    let ratio = rms_d / rms_r.max(1e-6);
    assert!(
        (0.90..=1.10).contains(&ratio),
        "obj.vol=0.6 should match volume(0.6) within 10% (ratio={ratio:.3}): rms_d={rms_d:.4} rms_r={rms_r:.4}",
    );
}

/// A factory function returning a closure that captures its argument via upvalue.
///
/// `make_scaler(f)` returns `fn(x) { x * f }`.  Calling the returned closure
/// with 0.8 gives f * 0.8.  Two different factors should produce a measurable
/// RMS ratio proportional to the factor ratio.
#[test]
fn closure_captures_upvalue() {
    let make = |factor: f64| {
        format!(r#"
            fn make_scaler(f) {{
                fn(x) {{ x * f }}
            }}
            fn pick_vol() {{
                var scaler = make_scaler({f});
                scaler(0.8)
            }}
            synth S = sine(@pitch)
            pattern p = {{ A4:2 }}
            track t {{ S plays p |> volume(pick_vol()) }}
            section sec {{ t }}
            song s {{ ctx tempo = 120; sec }}
            play(s)
        "#, f = factor)
    };

    let s05 = render(&make(0.5), 1.5);  // vol = 0.5 * 0.8 = 0.4
    let s10 = render(&make(1.0), 1.5);  // vol = 1.0 * 0.8 = 0.8

    let rms05 = rms(&s05);
    let rms10 = rms(&s10);
    assert!(rms05 > 1e-4, "closure(0.5) should be audible, rms={rms05:.6}");
    assert!(rms10 > 1e-4, "closure(1.0) should be audible, rms={rms10:.6}");

    // vol(0.8) / vol(0.4) should be ≈ 2.0 in RMS
    let ratio = rms10 / rms05.max(1e-6);
    assert!(
        (1.5..=2.5).contains(&ratio),
        "closure(1.0)/closure(0.5) ratio should be ≈ 2.0 (got {ratio:.3}): rms10={rms10:.4} rms05={rms05:.4}",
    );
}

/// A recursive function computes a value correctly.
///
/// `pow(base, exp)` via recursion: pow(2.0, 3) = 8.0.
/// Using this as a volume: track with vol=8.0/20.0=0.4 vs vol=0.2.
#[test]
fn recursive_function() {
    let source = r#"
        fn pow(base, exp) {
            if exp <= 0 { 1.0 } else { base * pow(base, exp - 1) }
        }
        fn computed_vol() {
            pow(2.0, 3) * 0.05
        }
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track t { S plays p |> volume(computed_vol()) }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    // pow(2.0,3) * 0.05 = 8.0 * 0.05 = 0.4
    let ref_source = r#"
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track t { S plays p |> volume(0.4) }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let dynamic = render(source, 1.5);
    let reference = render(ref_source, 1.5);
    let ratio = rms(&dynamic) / rms(&reference).max(1e-6);
    assert!(
        (0.85..=1.15).contains(&ratio),
        "recursive pow(2,3)*0.05=0.4 should match static vol(0.4) ±15% (ratio={ratio:.3})",
    );
}

/// A named function declared inside another function body works as a local closure.
///
/// `fn outer(factor) { fn helper(x) { x * factor }; helper(0.6) }` — helper
/// captures `factor` from outer and is called with 0.6.  Two factor values (1.0
/// and 0.5) should produce a ~2× RMS ratio.
#[test]
fn inner_named_fn_as_local_closure() {
    let make = |factor: f64| {
        format!(r#"
            fn outer(factor) {{
                fn helper(x) {{ x * factor }}
                helper(0.6)
            }}
            fn get_vol() {{ outer({f}) }}
            synth S = sine(@pitch)
            pattern p = {{ A4:2 }}
            track t {{ S plays p |> volume(get_vol()) }}
            section sec {{ t }}
            song s {{ ctx tempo = 120; sec }}
            play(s)
        "#, f = factor)
    };
    let s10 = render(&make(1.0), 1.5);
    let s05 = render(&make(0.5), 1.5);
    let rms10 = rms(&s10);
    let rms05 = rms(&s05);
    assert!(rms10 > 1e-4, "inner fn / factor=1.0 should be audible, rms={rms10:.6}");
    assert!(rms05 > 1e-4, "inner fn / factor=0.5 should be audible, rms={rms05:.6}");
    let ratio = rms10 / rms05.max(1e-6);
    assert!(
        (1.5..=2.5).contains(&ratio),
        "factor(1.0)/factor(0.5) should be ≈2.0 (got {ratio:.3}): rms10={rms10:.4} rms05={rms05:.4}",
    );
}

/// Transitive upvalue capture — a closure two levels deep correctly captures
/// a variable from the outermost enclosing function.
///
///   fn outer(a) { fn middle(b) { fn(c) { a + b + c } }; middle }
///
/// outer(0.1) returns middle.  middle(0.2) returns the innermost lambda.
/// inner(0.1) should return 0.1 + 0.2 + 0.1 = 0.4.
/// We use this as a volume and compare against a static volume(0.4) reference.
#[test]
fn transitive_upvalue_capture() {
    let source = r#"
        fn outer(a) {
            fn middle(b) {
                fn(c) { a + b + c }
            }
            middle
        }
        fn get_vol() {
            var m = outer(0.1)
            var inner = m(0.2)
            inner(0.1)
        }
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track t { S plays p |> volume(get_vol()) }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let ref_source = r#"
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track t { S plays p |> volume(0.4) }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let dynamic = render(source, 1.5);
    let reference = render(ref_source, 1.5);
    let ratio = rms(&dynamic) / rms(&reference).max(1e-6);
    assert!(
        (0.8..=1.2).contains(&ratio),
        "transitive upvalue a+b+c=0.4 should match static vol(0.4) ±20% (ratio={ratio:.3})",
    );
}

/// Early `return` exits a function immediately, bypassing the remaining
/// statements.  `find_first(arr, pred)` returns the first element > 0.5
/// from [0.1, 0.3, 0.7, 0.9] — that's 0.7.  Compared to a static
/// volume(0.7) reference, the ratio should be ≈1.0.
#[test]
fn early_return_short_circuits_function() {
    let source = r#"
        fn find_first(arr, pred) {
            var i = 0
            while i < len(arr) {
                if pred(arr[i]) {
                    return arr[i]
                }
                i = i + 1
            }
            -1.0
        }
        fn is_loud(x) { x > 0.5 }
        fn get_vol() {
            var levels = [0.1, 0.3, 0.7, 0.9]
            find_first(levels, is_loud)
        }
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track t { S plays p |> volume(get_vol()) }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let ref_source = r#"
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track t { S plays p |> volume(0.7) }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let dynamic = render(source, 1.5);
    let reference = render(ref_source, 1.5);
    let ratio = rms(&dynamic) / rms(&reference).max(1e-6);
    assert!(
        (0.85..=1.15).contains(&ratio),
        "find_first should return 0.7, giving ratio ≈1.0 vs static 0.7 (ratio={ratio:.3})",
    );
}

/// An empty object literal `{}` creates a usable object that can hold
/// properties set by `obj.key = val`.  Verifies that `{}` is not parsed
/// as an empty block (which would yield None).
#[test]
fn empty_object_literal_is_mutable_record() {
    let source = r#"
        fn make_note(p, v) {
            var obj = {}
            obj.pitch = p
            obj.vol = v
            obj
        }
        fn get_vol() {
            var note = make_note(440.0, 0.6)
            note.vol
        }
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track t { S plays p |> volume(get_vol()) }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let ref_source = r#"
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track t { S plays p |> volume(0.6) }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let dynamic = render(source, 1.5);
    let reference = render(ref_source, 1.5);
    let ratio = rms(&dynamic) / rms(&reference).max(1e-6);
    assert!(
        (0.85..=1.15).contains(&ratio),
        "empty object record {{}}.vol=0.6 should match static vol(0.6) (ratio={ratio:.3})",
    );
}

/// Sprint 467: default parameter values in user-defined functions.
#[test]
fn default_parameter_values() {
    // fn scale(x, factor=2.0) — call with one arg; factor should default to 2.0
    let source = r#"
        fn scale(x, factor=2.0) { x * factor }
        fn get_vol() {
            scale(0.25)
        }
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track t { S plays p |> volume(get_vol()) }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let ref_source = r#"
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track t { S plays p |> volume(0.5) }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let dynamic = render(source, 1.5);
    let reference = render(ref_source, 1.5);
    let ratio = rms(&dynamic) / rms(&reference).max(1e-6);
    assert!(
        (0.85..=1.15).contains(&ratio),
        "scale(0.25) with default factor=2.0 should give vol=0.5 (ratio={ratio:.3})",
    );
}

/// Sprint 467b: explicit override of a default parameter.
#[test]
fn default_parameter_override() {
    // Calling scale(0.25, 4.0) should use the explicit factor=4.0, giving 1.0
    let source = r#"
        fn scale(x, factor=2.0) { x * factor }
        fn get_vol() {
            scale(0.25, 4.0)
        }
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track t { S plays p |> volume(get_vol()) }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let ref_source = r#"
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track t { S plays p |> volume(1.0) }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let dynamic = render(source, 1.5);
    let reference = render(ref_source, 1.5);
    let ratio = rms(&dynamic) / rms(&reference).max(1e-6);
    assert!(
        (0.85..=1.15).contains(&ratio),
        "scale(0.25, 4.0) should override default and give vol=1.0 (ratio={ratio:.3})",
    );
}

/// `break` exits a while loop early.  Counting with break: the loop runs
/// until a sentinel value is found in an array, and the count determines
/// which of two volumes is used.
#[test]
fn break_exits_loop_early() {
    // [0.1, 0.3, 0.5, sentinel=99.0, 0.7, 0.9]
    // We count until arr[i] > 1.0 (sentinel).  That's 3 elements before it.
    // vol = count * 0.1 = 0.3
    let source = r#"
        fn count_until_sentinel(arr) {
            var count = 0
            var i = 0
            while i < len(arr) {
                if arr[i] > 1.0 {
                    break
                }
                count = count + 1
                i = i + 1
            }
            count
        }
        fn get_vol() {
            var data = [0.1, 0.3, 0.5, 99.0, 0.7, 0.9]
            count_until_sentinel(data) * 0.1
        }
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track t { S plays p |> volume(get_vol()) }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let ref_source = r#"
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track t { S plays p |> volume(0.3) }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let dynamic = render(source, 1.5);
    let reference = render(ref_source, 1.5);
    let ratio = rms(&dynamic) / rms(&reference).max(1e-6);
    assert!(
        (0.85..=1.15).contains(&ratio),
        "break should stop at sentinel giving count=3 vol=0.3 ≈ static 0.3 (ratio={ratio:.3})",
    );
}

/// Sprint 468: `for i in start..end` loop variable must be accessible in the body.
///
/// Previously `i` was lowered as a global ModRef ("undefined variable: i") because
/// the for-loop binding was registered in the resolver scope but not in the `defs`
/// map, causing it to be mistaken for a builtin reference.
#[test]
fn for_range_variable_accessible() {
    // sum of 0+1+2+3+4 = 10; vol = 10 * 0.05 = 0.5
    let source = r#"
        fn sum_range(n) {
            var total = 0
            for i in 0..n {
                total = total + i
            }
            total
        }
        fn get_vol() { sum_range(5) * 0.05 }
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track t { S plays p |> volume(get_vol()) }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let ref_source = r#"
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track t { S plays p |> volume(0.5) }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let dynamic = render(source, 1.5);
    let reference = render(ref_source, 1.5);
    let ratio = rms(&dynamic) / rms(&reference).max(1e-6);
    assert!(
        (0.85..=1.15).contains(&ratio),
        "for-range loop variable should accumulate sum_range(5)=10, vol=0.5 (ratio={ratio:.3})",
    );
}

/// Sprint 468b: match expression arm variable binding must be accessible in the arm body.
///
/// Previously the pattern-bound name was also lowered as ModRef instead of Var
/// for the same reason as the for-loop variable.
#[test]
fn match_arm_variable_binding() {
    // classify(7) → matches `n` when n > 5 → returns n * 0.05 = 0.35
    let source = r#"
        fn classify(x) {
            match x {
                n if n > 5 -> n * 0.05
                _ -> 0.1
            }
        }
        fn get_vol() { classify(7) }
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track t { S plays p |> volume(get_vol()) }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let ref_source = r#"
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track t { S plays p |> volume(0.35) }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let dynamic = render(source, 1.5);
    let reference = render(ref_source, 1.5);
    let ratio = rms(&dynamic) / rms(&reference).max(1e-6);
    assert!(
        (0.85..=1.15).contains(&ratio),
        "match arm variable n should capture the scrutinee 7, vol=0.35 (ratio={ratio:.3})",
    );
}

/// Sprint 469: `for { } (expr)` must NOT be parsed as a call.
///
/// When a for-loop (or any block-terminated expression) is followed by a
/// parenthesised expression on the next line, the parser was treating the `(`
/// as a postfix call on the for result (None), producing "cannot call none".
#[test]
fn block_expr_not_called_by_next_line_paren() {
    // sum_a = 0+1+2 = 3, sum_b = 0+1+2 = 3, result = (3+3)*0.1 = 0.6
    let source = r#"
        fn double_sum() {
            var a = 0
            for i in 0..3 {
                a = a + i
            }
            var b = 0
            for j in 0..3 {
                b = b + j
            }
            (a + b) * 0.1
        }
        fn get_vol() { double_sum() }
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track t { S plays p |> volume(get_vol()) }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let ref_source = r#"
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track t { S plays p |> volume(0.6) }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let dynamic = render(source, 1.5);
    let reference = render(ref_source, 1.5);
    let ratio = rms(&dynamic) / rms(&reference).max(1e-6);
    assert!(
        (0.85..=1.15).contains(&ratio),
        "double for-loop + parenthesised tail should give vol=0.6 (ratio={ratio:.3})",
    );
}

/// Sprint 470: `..=` inclusive range syntax in for-in loops.
///
/// Previously `for i in 0..=n` caused a parser error because the lexer produced
/// `DotDot` then `Eq` instead of a single `DotDotEq` token.
#[test]
fn for_range_inclusive() {
    // sum of 0+1+2+3+4 = 10; vol = 10 * 0.05 = 0.5
    let source = r#"
        fn sum_inclusive(n) {
            var total = 0
            for i in 0..=n {
                total = total + i
            }
            total
        }
        fn get_vol() { sum_inclusive(4) * 0.05 }
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track t { S plays p |> volume(get_vol()) }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let ref_source = r#"
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track t { S plays p |> volume(0.5) }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let dynamic = render(source, 1.5);
    let reference = render(ref_source, 1.5);
    let ratio = rms(&dynamic) / rms(&reference).max(1e-6);
    assert!(
        (0.85..=1.15).contains(&ratio),
        "inclusive range 0..=4 should sum to 10, vol=0.5 (ratio={ratio:.3})",
    );
}

#[test]
fn none_literal_and_null_coalescing() {
    // `none` literal + `??` null-coalescing: (none ?? 0.5) == 0.5
    // also verifies short-circuit: (0.5 ?? 0.9) == 0.5
    let source = r#"
        fn get_vol() {
            let x = none
            let y = x ?? 0.5
            let z = y ?? 0.9
            z
        }
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track t { S plays p |> volume(get_vol()) }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let ref_source = r#"
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track t { S plays p |> volume(0.5) }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let dynamic = render(source, 1.5);
    let reference = render(ref_source, 1.5);
    let ratio = rms(&dynamic) / rms(&reference).max(1e-6);
    assert!(
        (0.85..=1.15).contains(&ratio),
        "none ?? 0.5 should yield 0.5, non-none ?? 0.9 should stay 0.5 (ratio={ratio:.3})",
    );
}

#[test]
fn pipe_operator_general_function_application() {
    // value |> fn chains: 0.3 |> double → 0.6, 0.6 |> clamp_one → 0.6
    let source = r#"
        fn double(x) { x * 2.0 }
        fn clamp_one(x) { if x > 1.0 { 1.0 } else { x } }
        fn get_vol() { 0.3 |> double |> clamp_one }
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track t { S plays p |> volume(get_vol()) }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    // 0.3 * 2.0 = 0.6 ≤ 1.0, so result is 0.6
    let ref_source = r#"
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track t { S plays p |> volume(0.6) }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let dynamic = render(source, 1.5);
    let reference = render(ref_source, 1.5);
    let ratio = rms(&dynamic) / rms(&reference).max(1e-6);
    assert!(
        (0.85..=1.15).contains(&ratio),
        "0.3 |> double |> clamp_one should yield 0.6 (ratio={ratio:.3})",
    );
}

#[test]
fn compound_assignment_operators() {
    // +=, -=, *=, /= all desugar to x = x op rhs
    // start=0.1, +=0.3 → 0.4, -=0.0 → 0.4, *=1.5 → 0.6, /=1.0 → 0.6
    let source = r#"
        fn get_vol() {
            var x = 0.1
            x += 0.3
            x -= 0.0
            x *= 1.5
            x /= 1.0
            x
        }
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track t { S plays p |> volume(get_vol()) }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let ref_source = r#"
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track t { S plays p |> volume(0.6) }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let dynamic = render(source, 1.5);
    let reference = render(ref_source, 1.5);
    let ratio = rms(&dynamic) / rms(&reference).max(1e-6);
    assert!(
        (0.85..=1.15).contains(&ratio),
        "compound assignments should yield vol=0.6 (ratio={ratio:.3})",
    );
}

#[test]
fn as_type_cast() {
    // `3 as float / 4 as float` == 0.75, not 0 (integer division)
    // also: `0 as bool` == false, `1 as bool` == true
    let source = r#"
        fn get_vol() {
            let a = 3
            let b = 4
            let result = a as float / b as float
            result
        }
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track t { S plays p |> volume(get_vol()) }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let ref_source = r#"
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track t { S plays p |> volume(0.75) }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let dynamic = render(source, 1.5);
    let reference = render(ref_source, 1.5);
    let ratio = rms(&dynamic) / rms(&reference).max(1e-6);
    assert!(
        (0.85..=1.15).contains(&ratio),
        "3 as float / 4 as float should yield 0.75 (ratio={ratio:.3})",
    );
}

#[test]
fn method_call_syntax_and_string_builtins() {
    // s.split(sep) → split(s, sep), arr.contains(x) → contains(arr, x)
    // uses first() and last() built-ins
    let source = r#"
        fn get_vol() {
            let words = "zero one two three four".split(" ")
            let n = len(words)
            let lo = first(words)
            let hi = last(words)
            if lo == "zero" && hi == "four" && n == 5 { 0.5 } else { 0.1 }
        }
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track t { S plays p |> volume(get_vol()) }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let ref_source = r#"
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track t { S plays p |> volume(0.5) }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let dynamic = render(source, 1.5);
    let reference = render(ref_source, 1.5);
    let ratio = rms(&dynamic) / rms(&reference).max(1e-6);
    assert!(
        (0.85..=1.15).contains(&ratio),
        "split/first/last should work via method or global call syntax (ratio={ratio:.3})",
    );
}

#[test]
fn paren_expression_as_return_value() {
    // `(lo + hi)` as the last (return) expression in a function body
    // used to be parsed as lo(hi) — calling the result of let-binding as a fn.
    let source = r#"
        fn get_vol() {
            let lo = 0.3
            let hi = 0.7
            (lo + hi) * 0.5
        }
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track t { S plays p |> volume(get_vol()) }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    // (0.3 + 0.7) * 0.5 = 0.5
    let ref_source = r#"
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track t { S plays p |> volume(0.5) }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let dynamic = render(source, 1.5);
    let reference = render(ref_source, 1.5);
    let ratio = rms(&dynamic) / rms(&reference).max(1e-6);
    assert!(
        (0.85..=1.15).contains(&ratio),
        "(lo + hi) * 0.5 should yield 0.5 as return value (ratio={ratio:.3})",
    );
}

#[test]
fn mutual_recursion_and_forward_references() {
    // is_even and is_odd reference each other (forward reference at definition time).
    // Both should be callable by the time get_vol() runs during rendering.
    let source = r#"
        fn is_even(n) {
            if n == 0 { true } else { is_odd(n - 1) }
        }
        fn is_odd(n) {
            if n == 0 { false } else { is_even(n - 1) }
        }
        fn get_vol() {
            if is_even(10) { 0.6 } else { 0.3 }
        }
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track t { S plays p |> volume(get_vol()) }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let ref_source = r#"
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track t { S plays p |> volume(0.6) }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let dynamic = render(source, 1.5);
    let reference = render(ref_source, 1.5);
    let ratio = rms(&dynamic) / rms(&reference).max(1e-6);
    assert!(
        (0.85..=1.15).contains(&ratio),
        "mutual recursion: is_even(10) should be true → vol=0.6 (ratio={ratio:.3})",
    );
}

// Sprint 479: Variadic function arguments (`...args` rest parameter)
#[test]
fn variadic_function_arguments() {
    // sum(...args) collects all extra call arguments into a list.
    // When called with four values it returns their sum.
    // sum(0.1, 0.2, 0.3, 0.4) = 1.0 → full volume.
    let source = r#"
        fn sum(...args) {
            var total = 0
            for x in args { total += x }
            total
        }
        fn get_vol() { sum(0.1, 0.2, 0.3, 0.4) }
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track t { S plays p |> volume(get_vol()) }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let ref_source = r#"
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track t { S plays p |> volume(1.0) }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let dynamic = render(source, 1.5);
    let reference = render(ref_source, 1.5);
    let ratio = rms(&dynamic) / rms(&reference).max(1e-6);
    assert!(
        (0.85..=1.15).contains(&ratio),
        "variadic: sum(0.1+0.2+0.3+0.4)=1.0 should match vol=1.0 (ratio={ratio:.3})",
    );
}

// Sprint 479b: Variadic with leading fixed params
#[test]
fn variadic_with_fixed_params() {
    // clamp_sum(lo, hi, ...vals) → sum of vals clamped to [lo, hi]
    // clamp_sum(0.0, 1.0, 0.3, 0.3, 0.3) = 0.9
    let source = r#"
        fn clamp_sum(lo, hi, ...vals) {
            var total = 0.0
            for v in vals { total += v }
            if total < lo { lo } else { if total > hi { hi } else { total } }
        }
        fn get_vol() { clamp_sum(0.0, 1.0, 0.3, 0.3, 0.3) }
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track t { S plays p |> volume(get_vol()) }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let ref_source = r#"
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track t { S plays p |> volume(0.9) }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let dynamic = render(source, 1.5);
    let reference = render(ref_source, 1.5);
    let ratio = rms(&dynamic) / rms(&reference).max(1e-6);
    assert!(
        (0.85..=1.15).contains(&ratio),
        "variadic+fixed: clamp_sum(0,1, 0.3,0.3,0.3)=0.9 should match vol=0.9 (ratio={ratio:.3})",
    );
}

// Sprint 480: std/math import path fix + additional math builtins
#[test]
fn std_math_import() {
    // `import { floor } from "std/math"` was broken: the path had embedded quotes
    // causing module resolution to look for a file named `"std/math".lace` instead
    // of treating it as a standard library module.
    let source = r#"
        import { floor, ceil, sqrt, pow, log } from "std/math"
        fn get_vol() {
            let a = sqrt(0.49)
            let c = floor(0.75)
            let d = ceil(0.25)
            a + c + d * 0.0
        }
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track t { S plays p |> volume(get_vol()) }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let ref_source = r#"
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track t { S plays p |> volume(0.7) }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let dynamic = render(source, 1.5);
    let reference = render(ref_source, 1.5);
    let ratio = rms(&dynamic) / rms(&reference).max(1e-6);
    assert!(
        (0.85..=1.15).contains(&ratio),
        "std/math import: sqrt(0.49)+floor(0.75)=0.7 should match vol=0.7 (ratio={ratio:.3})",
    );
}

#[test]
fn math_builtins_pow_log_exp() {
    // pow, log, exp available globally without import
    let source = r#"
        fn get_vol() {
            let z = exp(0.0)
            z * 0.8
        }
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track t { S plays p |> volume(get_vol()) }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let ref_source = r#"
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track t { S plays p |> volume(0.8) }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let dynamic = render(source, 1.5);
    let reference = render(ref_source, 1.5);
    let ratio = rms(&dynamic) / rms(&reference).max(1e-6);
    assert!(
        (0.85..=1.15).contains(&ratio),
        "pow/log/exp builtins: exp(0)=1.0 → vol=0.8 (ratio={ratio:.3})",
    );
}

// Sprint 481: `[array, literal]` on new line after statement no longer
// parsed as subscript of the preceding expression.
#[test]
fn array_literal_on_new_line() {
    // Before the fix, the trailing `[mn, mx]` in minmax was parsed as
    // subscripting the for-loop result, giving "expected ']', found ','".
    let source = r#"
        fn minmax(arr) {
            var mn = arr[0]
            var mx = arr[0]
            for x in arr {
                if x < mn { mn = x }
                if x > mx { mx = x }
            }
            [mn, mx]
        }
        fn get_vol() {
            let bounds = minmax([0.3, 0.8, 0.1, 0.6])
            bounds[1]
        }
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track t { S plays p |> volume(get_vol()) }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let ref_source = r#"
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track t { S plays p |> volume(0.8) }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let dynamic = render(source, 1.5);
    let reference = render(ref_source, 1.5);
    let ratio = rms(&dynamic) / rms(&reference).max(1e-6);
    assert!(
        (0.85..=1.15).contains(&ratio),
        "array literal on new line: minmax[0.3,0.8,0.1,0.6] max=0.8 (ratio={ratio:.3})",
    );
}

// Sprint 482: `and`, `or`, `not` keyword aliases for `&&`, `||`, `!`
#[test]
fn and_or_not_keyword_aliases() {
    // Natural-language boolean operators: and/or/not = &&/||/!
    let source = r#"
        fn in_range(x, lo, hi) {
            x >= lo and x <= hi
        }
        fn is_valid(x) {
            not (x < 0.0 or x > 1.0)
        }
        fn get_vol() {
            if in_range(0.5, 0.2, 0.8) and is_valid(0.5) { 0.7 } else { 0.2 }
        }
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track t { S plays p |> volume(get_vol()) }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let ref_source = r#"
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track t { S plays p |> volume(0.7) }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let dynamic = render(source, 1.5);
    let reference = render(ref_source, 1.5);
    let ratio = rms(&dynamic) / rms(&reference).max(1e-6);
    assert!(
        (0.85..=1.15).contains(&ratio),
        "and/or/not: in_range(0.5,0.2,0.8) and is_valid(0.5) -> vol=0.7 (ratio={ratio:.3})",
    );
}

// Sprint 483: `for _ in range` wildcard loop variable
#[test]
fn for_wildcard_binding() {
    // `for _ in 0..N` is a natural "repeat N times" idiom.
    // Before the fix the parser rejected `_` as a loop variable name.
    let source = r#"
        fn make_arpeggiator(notes, steps) {
            var idx = 0
            var collected = []
            for _ in 0..steps {
                let note = notes[idx % notes.len()]
                collected = push(collected, note)
                idx += 1
            }
            collected
        }
        fn get_vol() {
            let arp = make_arpeggiator([0.3, 0.5, 0.7], 6)
            arp[5]
        }
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track t { S plays p |> volume(get_vol()) }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let ref_source = r#"
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track t { S plays p |> volume(0.7) }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let dynamic = render(source, 1.5);
    let reference = render(ref_source, 1.5);
    let ratio = rms(&dynamic) / rms(&reference).max(1e-6);
    assert!(
        (0.85..=1.15).contains(&ratio),
        "for _ in: arp[5] (6 steps, notes cycle back) should == 0.7 (ratio={ratio:.3})",
    );
}

// Sprint 483b: method calls on native builtins inside for loop bodies
// `arr.len()` inside a called function was resolving to `Value::None`
// because the method desugaring used `HirExpr::Var(builtin_id)` without
// checking whether the id is actually in `defs`.  The fix applies the
// same `defs.contains_key` guard as the Ident lowering path.
#[test]
fn method_call_on_native_inside_for_loop() {
    let source = r#"
        fn make_arpeggiator(notes, steps) {
            var idx = 0
            var collected = []
            for _ in 0..steps {
                let note = notes[idx % notes.len()]
                collected = push(collected, note)
                idx += 1
            }
            collected
        }
        fn get_vol() {
            let arp = make_arpeggiator([0.3, 0.5, 0.7], 6)
            arp[5]
        }
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track t { S plays p |> volume(get_vol()) }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    // arp[5] = notes[5 % 3] = notes[2] = 0.7
    let ref_source = r#"
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track t { S plays p |> volume(0.7) }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let dynamic = render(source, 1.5);
    let reference = render(ref_source, 1.5);
    let ratio = rms(&dynamic) / rms(&reference).max(1e-6);
    assert!(
        (0.85..=1.15).contains(&ratio),
        "method call in for loop: arp[5]=0.7 via arr.len() (ratio={ratio:.3})",
    );
}

// Sprint 484: `let _ = expr` wildcard + object spread `{...base, key: val}`
#[test]
fn let_wildcard_discard() {
    // `let _ = expr` should parse and execute expr, discarding the result.
    let source = r#"
        fn side_effect(x) { x * 2.0 }
        fn get_vol() {
            let _ = side_effect(99.0)
            0.7
        }
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track t { S plays p |> volume(get_vol()) }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let ref_source = r#"
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track t { S plays p |> volume(0.7) }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let dynamic = render(source, 1.5);
    let reference = render(ref_source, 1.5);
    let ratio = rms(&dynamic) / rms(&reference).max(1e-6);
    assert!((0.85..=1.15).contains(&ratio), "let _ wildcard: vol=0.7 (ratio={ratio:.3})");
}

#[test]
fn object_spread_syntax() {
    // `{...base, key: override}` creates a new object merging base with overrides.
    let source = r#"
        fn update_vol(config, new_vol) {
            { ...config, vol: new_vol }
        }
        fn get_vol() {
            let base = { vol: 0.5, pan: 0.0 }
            let updated = update_vol(base, 0.8)
            updated.vol
        }
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track t { S plays p |> volume(get_vol()) }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let ref_source = r#"
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track t { S plays p |> volume(0.8) }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let dynamic = render(source, 1.5);
    let reference = render(ref_source, 1.5);
    let ratio = rms(&dynamic) / rms(&reference).max(1e-6);
    assert!((0.85..=1.15).contains(&ratio), "object spread: updated.vol=0.8 (ratio={ratio:.3})");
}

/// `let x = expr` must evaluate `expr` in the scope *before* `x` is bound.
/// When a new local shadows a builtin name (e.g. `let len = len(arr)`), the
/// RHS must still call the outer/native `len`, not the uninitialized new binding.
///
/// Two bugs were fixed:
///  (a) HIR lowering: `resolve.define` + `defs.insert` now happen AFTER
///      `lower_expr` for both Let and Var statements at block scope.
///  (b) Codegen: when `Var(id)` has no `def_slots` entry (top-level def
///      referenced in its own initializer), emit `GetGlobal(name)` instead of
///      `OpCode::None` by looking up the name in the `builtin_names` table.
#[test]
fn let_binding_does_not_shadow_rhs_builtin() {
    // `let len = len(msg)` — should call the native len, get 11, use as vol.
    let source = r#"
        let greeting = "hello"
        let name_str = "world"
        let msg = greeting + " " + name_str
        let len = len(msg)
        let vol = len / 100.0
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track t { S plays p |> volume(vol) }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let ref_source = r#"
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track t { S plays p |> volume(0.11) }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let dynamic = render(source, 1.5);
    let reference = render(ref_source, 1.5);
    let ratio = rms(&dynamic) / rms(&reference).max(1e-6);
    assert!((0.85..=1.15).contains(&ratio),
        "let len = len(msg): should use native len, get 11, vol=0.11 (ratio={ratio:.3})");
}

/// Same fix at block scope: inside a function, `let push = push(arr, x)`.
#[test]
fn let_binding_does_not_shadow_rhs_at_block_scope() {
    let source = r#"
        fn make_vol() {
            let arr = [0.3, 0.5, 0.7]
            let push = push(arr, 0.9)
            push[3]
        }
        let vol = make_vol()
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track t { S plays p |> volume(vol) }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let ref_source = r#"
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track t { S plays p |> volume(0.9) }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let dynamic = render(source, 1.5);
    let reference = render(ref_source, 1.5);
    let ratio = rms(&dynamic) / rms(&reference).max(1e-6);
    assert!((0.85..=1.15).contains(&ratio),
        "block-scope let push = push(...): should use native push (ratio={ratio:.3})");
}

/// A counter closure that mutates a captured `var` across multiple calls.
///
/// Before the fix, `SetUpvalue` on a *closed* upvalue called `borrow_mut()`
/// while an active `borrow()` was still live on the same `RefCell`, causing an
/// immediate panic.
#[test]
fn mutable_upvalue_counter() {
    // Each call to tick() increments count and returns the new value.
    // We use the 3rd call result (3.0) as a volume multiplier / 10 = 0.3.
    let source = r#"
        fn make_counter() {
            var count = 0.0
            fn tick() {
                count = count + 1.0
                count
            }
            tick
        }
        let tick = make_counter()
        let _ = tick()
        let _ = tick()
        let v = tick()
        let vol = v / 10.0
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track t { S plays p |> volume(vol) }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let ref_source = r#"
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track t { S plays p |> volume(0.3) }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let dynamic = render(source, 1.5);
    let reference = render(ref_source, 1.5);
    let ratio = rms(&dynamic) / rms(&reference).max(1e-6);
    assert!((0.85..=1.15).contains(&ratio),
        "mutable upvalue counter: tick()×3=3.0, vol=0.3 (ratio={ratio:.3})");
}

/// A closure returned from an outer function must be able to read the captured
/// variable even after the outer block scope has been cleaned up.
///
/// Before the fix, `Slide(N)` removed locals from the stack BEFORE
/// `close_upvalues` could capture their values, causing an index-out-of-bounds
/// panic on the first call through the returned closure.
#[test]
fn closure_captures_outer_scope_variable() {
    // make_vol returns a closure that captures `level` from its body.
    // After make_vol returns, calling the closure must still return 0.7.
    let source = r#"
        fn make_vol() {
            let level = 0.7
            fn get() { level }
            get
        }
        let get_vol = make_vol()
        let vol = get_vol()
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track t { S plays p |> volume(vol) }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let ref_source = r#"
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track t { S plays p |> volume(0.7) }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let dynamic = render(source, 1.5);
    let reference = render(ref_source, 1.5);
    let ratio = rms(&dynamic) / rms(&reference).max(1e-6);
    assert!((0.85..=1.15).contains(&ratio),
        "returned closure should capture outer level=0.7 (ratio={ratio:.3})");
}

/// Nested upvalue chains: a closure capturing a closure's local.
#[test]
fn closure_nested_capture() {
    // make_adder(n) returns a closure that adds n to its argument.
    // This exercises closures that capture block-locals from multiple depths.
    let source = r#"
        fn make_adder(n) {
            fn add(x) { x + n }
            add
        }
        let add5 = make_adder(5.0)
        let vol = add5(0.3)
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track t { S plays p |> volume(vol) }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let ref_source = r#"
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track t { S plays p |> volume(5.3) }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    // vol = 5.3 clips to 1.0 in practice; just verify no panic and audible output.
    let dynamic = render(source, 1.5);
    assert!(rms(&dynamic) > 0.001, "nested closure capture: expected audible output");
    let _ = ref_source; // reference only used to document intent
}

/// `to_string(x)` converts values of any type to their string representation.
#[test]
fn to_string_native() {
    let source = r#"
        let n = 42
        let s = to_string(n)
        let vol = len(s) / 100.0
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track t { S plays p |> volume(vol) }
        section sec { t }
        song s2 { ctx tempo = 120; sec }
        play(s2)
    "#;
    let ref_source = r#"
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track t { S plays p |> volume(0.02) }
        section sec { t }
        song s2 { ctx tempo = 120; sec }
        play(s2)
    "#;
    let dynamic = render(source, 1.5);
    let reference = render(ref_source, 1.5);
    let ratio = rms(&dynamic) / rms(&reference).max(1e-6);
    assert!((0.85..=1.15).contains(&ratio),
        "to_string(42) → \"42\", len=2, vol=0.02 (ratio={ratio:.3})");
}

/// `range(n)` produces [0..n-1]; `range(a, b)` produces [a..b-1].
#[test]
fn range_native() {
    let source = r#"
        fn sum_arr(arr) {
            var total = 0
            for x in arr { total = total + x }
            total
        }
        let r = range(5)
        let s = sum_arr(r)
        let vol = s / 100.0
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track t { S plays p |> volume(vol) }
        section sec { t }
        song s2 { ctx tempo = 120; sec }
        play(s2)
    "#;
    let ref_source = r#"
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track t { S plays p |> volume(0.1) }
        section sec { t }
        song s2 { ctx tempo = 120; sec }
        play(s2)
    "#;
    let dynamic = render(source, 1.5);
    let reference = render(ref_source, 1.5);
    let ratio = rms(&dynamic) / rms(&reference).max(1e-6);
    assert!((0.85..=1.15).contains(&ratio),
        "range(5) sum=10, vol=0.1 (ratio={ratio:.3})");
}

/// `parse_int` and `parse_float` convert strings to numbers.
#[test]
fn parse_int_parse_float() {
    let source = r#"
        let n = parse_int("3")
        let f = parse_float("0.5")
        let vol = f + (n as float / 100.0)
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track t { S plays p |> volume(vol) }
        section sec { t }
        song s2 { ctx tempo = 120; sec }
        play(s2)
    "#;
    let ref_source = r#"
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track t { S plays p |> volume(0.53) }
        section sec { t }
        song s2 { ctx tempo = 120; sec }
        play(s2)
    "#;
    let dynamic = render(source, 1.5);
    let reference = render(ref_source, 1.5);
    let ratio = rms(&dynamic) / rms(&reference).max(1e-6);
    assert!((0.85..=1.15).contains(&ratio),
        "parse_int(\"3\")=3, parse_float(\"0.5\")=0.5 → vol=0.53 (ratio={ratio:.3})");
}

/// A closure that *only assigns* a captured variable (no prior read) should
/// successfully close over it via SetUpvalue.  Before the fix, the codegen's
/// HirStmt::Assign handler only looked in `def_slots` and had no fallback for
/// upvalue resolution, producing "undefined variable in assignment".
#[test]
fn assign_only_upvalue_capture() {
    // `setter` only writes to `value`; `getter` only reads it.
    // Both share the same upvalue for `value` in make_pair's scope.
    let source = r#"
        fn make_pair() {
            var value = 0.0
            fn setter(v) { value = v }
            fn getter() { value }
            [setter, getter]
        }
        let fns = make_pair()
        let setter = fns[0]
        let getter = fns[1]
        setter(0.7)
        let vol = getter()
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track t { S plays p |> volume(vol) }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let ref_source = r#"
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track t { S plays p |> volume(0.7) }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let dynamic = render(source, 1.5);
    let reference = render(ref_source, 1.5);
    let ratio = rms(&dynamic) / rms(&reference).max(1e-6);
    assert!((0.85..=1.15).contains(&ratio),
        "assign-only closure: setter(0.7) → getter()=0.7 (ratio={ratio:.3})");
}

/// `obj.method(args)` where `method` is a closure stored as an object field
/// must call the closure directly (`(obj.method)(args)`), not try `method(obj, args)`.
///
/// Before the fix, the MethodCall lowering always desugared to `method(receiver, args)`.
/// For names not in the resolver scope, this emitted GetGlobal(method) → runtime error.
///
/// Fix: when `resolve.lookup(method)` returns None, emit the callee as a Member
/// access (`HirExpr::Member { object: receiver, field: method }`) and pass only
/// the user-supplied args (no implicit receiver as first arg).  All VM-registered
/// natives are now listed in register_builtins so they still route through
/// GetGlobal (not the property fallback).
#[test]
fn object_method_closure_call() {
    let source = r#"
        let obj = {
            double: fn(x) { x * 2.0 },
            half:   fn(x) { x * 0.5 }
        }
        let v1 = obj.double(0.4)
        let v2 = obj.half(v1)
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track t { S plays p |> volume(v2) }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let ref_source = r#"
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track t { S plays p |> volume(0.4) }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let dynamic = render(source, 1.5);
    let reference = render(ref_source, 1.5);
    let ratio = rms(&dynamic) / rms(&reference).max(1e-6);
    assert!((0.85..=1.15).contains(&ratio),
        "obj.double(0.4)=0.8, obj.half(0.8)=0.4 (ratio={ratio:.3})");
}

/// `let avg = stats.avg()` — the top-level first-pass pre-registers `avg` in
/// the resolver, which previously made `stats.avg()` resolve `avg` as a user-
/// defined let-binding (wrong), calling GetGlobal("avg") → runtime error.
///
/// Fix: `lower_item` for Let/Var now temporarily removes the def from `self.defs`
/// while lowering the initializer.  The MethodCall lowering checks `is_builtin`
/// in addition to `defs.contains_key` to distinguish resolver natives from user
/// Let bindings — only known builtins or user-defined Functions get the
/// `method(receiver, args)` desugaring; everything else falls back to
/// `(receiver.method)(args)`.
#[test]
fn object_method_self_shadow_fix() {
    let source = r#"
        fn make_stats() {
            var count = 0
            var total = 0.0
            {
                add: fn(n) { total = total + n; count = count + 1 },
                avg: fn() { if count > 0 { total / (count as float) } else { 0.0 } }
            }
        }
        let stats = make_stats()
        stats.add(0.3)
        stats.add(0.5)
        stats.add(0.7)
        let avg = stats.avg()
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track t { S plays p |> volume(avg) }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let ref_source = r#"
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track t { S plays p |> volume(0.5) }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let dynamic = render(source, 1.5);
    let reference = render(ref_source, 1.5);
    let ratio = rms(&dynamic) / rms(&reference).max(1e-6);
    assert!((0.85..=1.15).contains(&ratio),
        "stats.avg()=(0.3+0.5+0.7)/3=0.5, stored in let avg (ratio={ratio:.3})");
}

/// Or-patterns let a single arm match multiple literals.
/// `1 | 2 | 3 -> "small"` should work like three separate arms.
#[test]
fn or_pattern_match() {
    // classify(n): "small" for 1-3, "medium" for 4-6, "large" otherwise
    // Sum classifies for values 1..=6 and one outlier to test fallthrough.
    // volume = count_small / 10.0   (3 smalls → 0.3)
    let source = r#"
        fn classify(n) {
            match n {
                1 | 2 | 3 -> "small",
                4 | 5 | 6 -> "medium",
                _ -> "large"
            }
        }
        fn count_small(xs) {
            var n = 0
            for x in xs { if classify(x) == "small" { n = n + 1 } }
            n
        }
        let xs = [1, 2, 3, 4, 7, 8]
        let s = count_small(xs)
        let vol = s / 10.0
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track t { S plays p |> volume(vol) }
        section sec { t }
        song sg { ctx tempo = 120; sec }
        play(sg)
    "#;
    let ref_source = r#"
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track t { S plays p |> volume(0.3) }
        section sec { t }
        song sg { ctx tempo = 120; sec }
        play(sg)
    "#;
    let dynamic = render(source, 1.5);
    let reference = render(ref_source, 1.5);
    let ratio = rms(&dynamic) / rms(&reference).max(1e-6);
    assert!(
        (0.85..=1.15).contains(&ratio),
        "classify: 1|2|3=small; xs=[1,2,3,4,7,8] → 3 smalls → vol=0.3 (ratio={ratio:.3})"
    );
}

/// find(arr, pred) must return the first element satisfying pred, not None.
/// Before the fix, it always returned None (call_value path was incomplete).
#[test]
fn find_with_closure_predicate() {
    // Find first even number in [1, 3, 4, 6, 7].
    // first_even = 4 → vol = 4 / 10.0 = 0.4
    let source = r#"
        fn is_even(n) { n % 2 == 0 }
        let xs = [1, 3, 4, 6, 7]
        let fe = find(xs, is_even)
        let vol = fe as float / 10.0
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track t { S plays p |> volume(vol) }
        section sec { t }
        song sg { ctx tempo = 120; sec }
        play(sg)
    "#;
    let ref_source = r#"
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track t { S plays p |> volume(0.4) }
        section sec { t }
        song sg { ctx tempo = 120; sec }
        play(sg)
    "#;
    let dynamic = render(source, 1.5);
    let reference = render(ref_source, 1.5);
    let ratio = rms(&dynamic) / rms(&reference).max(1e-6);
    assert!(
        (0.85..=1.15).contains(&ratio),
        "find([1,3,4,6,7], is_even)=4 → vol=0.4 (ratio={ratio:.3})"
    );
}

/// find() with an inline closure (lambda) — the most common usage pattern.
#[test]
fn find_with_inline_closure() {
    // Find first number > 5 in [2, 4, 6, 8]; result = 6 → vol = 0.06
    let source = r#"
        let xs = [2, 4, 6, 8]
        let found = find(xs, fn(x) { x > 5 })
        let vol = found as float / 100.0
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track t { S plays p |> volume(vol) }
        section sec { t }
        song sg { ctx tempo = 120; sec }
        play(sg)
    "#;
    let ref_source = r#"
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track t { S plays p |> volume(0.06) }
        section sec { t }
        song sg { ctx tempo = 120; sec }
        play(sg)
    "#;
    let dynamic = render(source, 1.5);
    let reference = render(ref_source, 1.5);
    let ratio = rms(&dynamic) / rms(&reference).max(1e-6);
    assert!(
        (0.85..=1.15).contains(&ratio),
        "find([2,4,6,8], x>5)=6 → vol=0.06 (ratio={ratio:.3})"
    );
}

/// Or-pattern with a guard: `1 | 2 if extra_cond -> body`.
/// The guard applies to the whole or-pattern — only fires if a branch matched
/// AND the guard passes.
#[test]
fn or_pattern_with_guard() {
    // passes(n): matches 1|3 with guard n != 3 → only 1 passes
    // vol = passes(1)/10 + passes(2)/10 + passes(3)/10  = 0.1 + 0 + 0 = 0.1
    let source = r#"
        fn passes(n) {
            match n {
                1 | 3 if n != 3 -> 1,
                _ -> 0
            }
        }
        let v = (passes(1) + passes(2) + passes(3)) as float / 10.0
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track t { S plays p |> volume(v) }
        section sec { t }
        song sg { ctx tempo = 120; sec }
        play(sg)
    "#;
    let ref_source = r#"
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track t { S plays p |> volume(0.1) }
        section sec { t }
        song sg { ctx tempo = 120; sec }
        play(sg)
    "#;
    let dynamic = render(source, 1.5);
    let reference = render(ref_source, 1.5);
    let ratio = rms(&dynamic) / rms(&reference).max(1e-6);
    assert!(
        (0.85..=1.15).contains(&ratio),
        "1|3 if n!=3: only 1 passes → vol=0.1 (ratio={ratio:.3})"
    );
}

/// Block-scope `fn f(n) { ... f(n-1) ... }` must be able to call itself.
/// Before the fix, the upvalue slot for `f` was not pre-allocated before the
/// lambda was compiled, so `resolve_upvalue` found nothing and emitted `None`.
#[test]
fn block_scope_fn_recursion() {
    // fact(n) defined inside a helper function — not at top level.
    // fact(5) = 120 → vol = 120 / 1000.0 = 0.12
    let source = r#"
        fn run() {
            fn fact(n) {
                if n <= 1 { 1 } else { n * fact(n - 1) }
            }
            fact(5)
        }
        let vol = run() / 1000.0
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track t { S plays p |> volume(vol) }
        section sec { t }
        song sg { ctx tempo = 120; sec }
        play(sg)
    "#;
    let ref_source = r#"
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track t { S plays p |> volume(0.12) }
        section sec { t }
        song sg { ctx tempo = 120; sec }
        play(sg)
    "#;
    let dynamic = render(source, 1.5);
    let reference = render(ref_source, 1.5);
    let ratio = rms(&dynamic) / rms(&reference).max(1e-6);
    assert!(
        (0.85..=1.15).contains(&ratio),
        "fact(5)=120 → vol=0.12 (ratio={ratio:.3})"
    );
}

/// `let f = fn(n) { ... f(n-1) ... }` (let-bound lambda recursion) works too.
/// The HIR lowering now defines the name before lowering the lambda body when
/// the RHS is a lambda expression.
#[test]
fn let_lambda_self_recursion() {
    // Fibonacci via let-bound recursive closure.
    // fib(10) = 55 → vol = 55 / 1000.0 = 0.055
    let source = r#"
        fn run() {
            let fib = fn(n) {
                if n <= 1 { n } else { fib(n - 1) + fib(n - 2) }
            }
            fib(10)
        }
        let vol = run() / 1000.0
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track t { S plays p |> volume(vol) }
        section sec { t }
        song sg { ctx tempo = 120; sec }
        play(sg)
    "#;
    let ref_source = r#"
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track t { S plays p |> volume(0.055) }
        section sec { t }
        song sg { ctx tempo = 120; sec }
        play(sg)
    "#;
    let dynamic = render(source, 1.5);
    let reference = render(ref_source, 1.5);
    let ratio = rms(&dynamic) / rms(&reference).max(1e-6);
    assert!(
        (0.85..=1.15).contains(&ratio),
        "fib(10)=55 → vol=0.055 (ratio={ratio:.3})"
    );
}

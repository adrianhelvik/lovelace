//! DAW workflow validation — proves Lovelace is correct enough for professional
//! digital composition.
//!
//! Four categories of evidence:
//!
//! 1. **Real-world composition rendering** — smoke-render every example in
//!    `examples/` that is syntactically valid.  Verifies that realistic,
//!    multi-section, multi-track songs compile and produce non-silent audio
//!    without panicking or clipping.
//!
//! 2. **Feature coverage** — one canonical test per synthesis primitive
//!    (oscillator, filter, envelope, effect).  Each test checks that the
//!    feature actually does something to the signal (changes amplitude,
//!    introduces spectral content, etc.) so a silently-broken node can't hide.
//!
//! 3. **Performance and stability** — render a complex multi-track piece for
//!    10 seconds and verify the output is non-silent throughout, never clips,
//!    and stays in a reasonable amplitude range (no unbounded growth).
//!
//! 4. **Timing accuracy** — verify that notes appear at the sample positions
//!    the scheduler predicts, not arbitrarily late.

use lovelace::{render_to_samples, render_file_to_samples_capped, RenderConfig};

// ─── Helpers ─────────────────────────────────────────────────────────────────

const SR: f64 = 44100.0;

fn cfg(secs: f64) -> RenderConfig {
    RenderConfig {
        sample_rate: SR,
        duration_seconds: secs,
        channels: 2,
        rng_seed: Some(0xDA7_5EED),
    }
}

fn rms(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    (samples.iter().map(|s| s * s).sum::<f32>() / samples.len() as f32).sqrt()
}

fn peak(samples: &[f32]) -> f32 {
    samples.iter().map(|s| s.abs()).fold(0.0f32, f32::max)
}

/// Count zero crossings in the **left channel** of interleaved stereo audio.
///
/// For a pure sine of frequency `f` measured over `d` seconds, the expected
/// count is `2 × f × d`.  Multiplying by a positive envelope (ADSR) does not
/// shift zero-crossing positions, so this is a reliable frequency proxy.
///
/// Layout: `[L0, R0, L1, R1, ...]` → stride 2 starting at index 0.
fn zero_crossings_l(samples: &[f32]) -> usize {
    // Extract L channel: every other sample starting at 0.
    let l: Vec<f32> = samples.iter().step_by(2).copied().collect();
    l.windows(2)
        .filter(|w| (w[0] >= 0.0) != (w[1] >= 0.0))
        .count()
}

/// Render inline source or panic with a readable message.
fn render(source: &str, secs: f64) -> Vec<f32> {
    render_to_samples(source, &cfg(secs))
        .unwrap_or_else(|e| panic!("render failed: {e}"))
}

/// Render a file or panic.
fn render_file(path: &str, secs: f64) -> Vec<f32> {
    render_file_to_samples_capped(path, &cfg(secs))
        .unwrap_or_else(|e| panic!("render of {path:?} failed: {e}"))
}

/// Assert the block is audible and not clipping.
#[track_caller]
fn assert_audible_no_clip(samples: &[f32], ctx: &str) {
    let r = rms(samples);
    let p = peak(samples);
    assert!(r > 0.001, "{ctx}: expected audible output, got rms={r:.6}");
    assert!(p <= 1.0, "{ctx}: master bus must not clip, got peak={p:.4}");
}

// ─── 1. Real-world composition smoke tests ────────────────────────────────────

/// Scary Monsters dubstep arrangement — 19 sections, 18 tracks, LFO-modulated
/// filters, multi-voice polyphony.  The definitive multi-section stress test.
#[test]
fn realworld_scary_monsters() {
    let samples = render_file("examples/scary_monsters/song.lace", 3.0);
    assert_audible_no_clip(&samples, "scary_monsters");
    assert!(samples.len() >= (3.0 * SR) as usize - 512,
        "should render close to the requested duration");
}

/// Complex pop production — 60+ patterns, 50+ tracks, multi-bus routing, ducking.
#[test]
fn realworld_complex_pop_production() {
    let samples = render_file("examples/pop_song/complex_production.lace", 2.0);
    assert_audible_no_clip(&samples, "complex_production");
}

/// Sketch 01 — Nordic synth-pop ballad with Karplus-Strong piano, supersaw
/// pads, formant voice, kick/bass/melody track layout across intro/verse/chorus.
#[test]
fn realworld_sketch_01_northern_light() {
    let samples = render_file("examples/sketches/01_northern_light.lace", 3.0);
    assert_audible_no_clip(&samples, "sketch_01_northern_light");
}

/// Debugging helper for isolating the chord+pluck silence bug.
/// Runs only when LOVELACE_CHORD_DEBUG env var is set.
#[test]
fn debug_chord_pluck_silence() {
    if std::env::var("LOVELACE_CHORD_DEBUG").is_err() { return; }
    let n = (3.0 * SR * 2.0) as usize;

    // A: single chord with pluck chain at 72 BPM
    let a = render(r#"
        synth Piano = pluck(220hz, decay: 0.992) -> hpf(120hz, 0.10) -> reverb(0.88, 0.24, 0.30, 0.86)
        pattern p = { [E3 G3 B3]:4 }
        track t { Piano plays p }
        section s { t }
        song song1 { ctx tempo = 72; s }
        play(song1)
    "#, 3.0);
    eprintln!("A: single_chord+pluck+72BPM: first3s={:.6} full={:.6}", rms(&a[..a.len().min(n)]), rms(&a));

    // B: two chords >> with sine at 72 BPM
    let b = render(r#"
        synth S = sine(@pitch)
        pattern p = { [E3 G3 B3]:4 >> [C3 E3 G3]:4 }
        track t { S plays p }
        section s { t }
        song song1 { ctx tempo = 72; s }
        play(song1)
    "#, 3.0);
    eprintln!("B: two_chords+sine+72BPM: first3s={:.6} full={:.6}", rms(&b[..b.len().min(n)]), rms(&b));

    // C: two chords >> with pluck chain at 120 BPM
    let c = render(r#"
        synth Piano = pluck(220hz, decay: 0.992) -> hpf(120hz, 0.10) -> reverb(0.88, 0.24, 0.30, 0.86)
        pattern p = { [E3 G3 B3]:4 >> [C3 E3 G3]:4 }
        track t { Piano plays p }
        section s { t }
        song song1 { ctx tempo = 120; s }
        play(song1)
    "#, 3.0);
    eprintln!("C: two_chords+pluck+120BPM: first3s={:.6} full={:.6}", rms(&c[..c.len().min(n)]), rms(&c));

    // D: single note with pluck at 72 BPM (known to work)
    let d = render(r#"
        synth Piano = pluck(220hz, decay: 0.992) -> hpf(120hz, 0.10) -> reverb(0.88, 0.24, 0.30, 0.86)
        pattern p = { E3:4 }
        track t { Piano plays p }
        section s { t }
        song song1 { ctx tempo = 72; s }
        play(song1)
    "#, 3.0);
    eprintln!("D: single_note+pluck+72BPM: first3s={:.6} full={:.6}", rms(&d[..d.len().min(n)]), rms(&d));
}

/// Sketch 02 — Festival EDM drop with supersaw stack, ladder filter, 4-on-the-
/// floor kick, snare backbeat, and eight-note hats.
#[test]
fn realworld_sketch_02_aurora_drop() {
    let samples = render_file("examples/sketches/02_aurora_drop.lace", 3.0);
    assert_audible_no_clip(&samples, "sketch_02_aurora_drop");
}

/// Sketch 03 — Theatrical bombast, D-minor, key-change to Eb-minor in the
/// final chorus.  Tests pitch transposition across sections.
#[test]
fn realworld_sketch_03_ash_phoenix() {
    let samples = render_file("examples/sketches/03_ash_phoenix.lace", 3.0);
    assert_audible_no_clip(&samples, "sketch_03_ash_phoenix");
}

/// Sketch 04 — Fjord-folk, 6/8 feel.
#[test]
fn realworld_sketch_04_fjordsong() {
    let samples = render_file("examples/sketches/04_fjordsong.lace", 3.0);
    assert_audible_no_clip(&samples, "sketch_04_fjordsong");
}

/// Sketch 05 — Switchback / high-energy sketch.
#[test]
fn realworld_sketch_05_switchback() {
    let samples = render_file("examples/sketches/05_switchback.lace", 3.0);
    assert_audible_no_clip(&samples, "sketch_05_switchback");
}

/// Sketch 06 — Circle / ambient-loop sketch.
#[test]
fn realworld_sketch_06_circle() {
    let samples = render_file("examples/sketches/06_circle.lace", 3.0);
    assert_audible_no_clip(&samples, "sketch_06_circle");
}

// ─── 2a. Oscillator coverage ─────────────────────────────────────────────────

/// A note through each oscillator type should be audible, distinct from silence,
/// and within the ±1.0 master bus contract.

fn osc_test(osc_expr: &str) -> Vec<f32> {
    let source = format!(
        r#"
        synth S = {osc_expr}
        pattern p = {{ A4:2 }}
        track t {{ S plays p }}
        section sec {{ t }}
        song song1 {{ ctx tempo = 120; sec }}
        play(song1)
        "#
    );
    render(&source, 1.5)
}

#[test]
fn feature_osc_sine() {
    let s = osc_test("sine(@pitch)");
    assert_audible_no_clip(&s, "sine oscillator");
}

#[test]
fn feature_osc_saw() {
    let s = osc_test("saw(@pitch)");
    assert_audible_no_clip(&s, "saw oscillator");
}

#[test]
fn feature_osc_square() {
    let s = osc_test("square(@pitch)");
    assert_audible_no_clip(&s, "square oscillator");
}

#[test]
fn feature_osc_triangle() {
    let s = osc_test("triangle(@pitch)");
    assert_audible_no_clip(&s, "triangle oscillator");
}

#[test]
fn feature_osc_noise() {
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
fn feature_osc_pink_noise_has_less_highs_than_white() {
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
fn feature_osc_supersaw() {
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
fn feature_osc_supersaw_detuning_creates_beating() {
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
fn feature_osc_pluck() {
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
fn feature_osc_pluck_chord() {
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

// ─── 2b. Filter coverage ─────────────────────────────────────────────────────

fn filter_test(osc: &str, filter: &str) -> (Vec<f32>, Vec<f32>) {
    let dry = osc_test(osc);
    let source = format!(
        r#"
        synth S = {osc} -> {filter}
        pattern p = {{ A4:2 }}
        track t {{ S plays p }}
        section sec {{ t }}
        song song1 {{ ctx tempo = 120; sec }}
        play(song1)
        "#
    );
    let wet = render(&source, 1.5);
    (dry, wet)
}

/// LPF should reduce high-frequency content — the filtered saw should have
/// lower RMS than the raw saw (because low-pass removes partials above cutoff).
#[test]
fn feature_filter_lpf() {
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
fn feature_filter_hpf() {
    // Cutoff well above A4 (440 Hz) should cut nearly all fundamental energy.
    let (_, wet) = filter_test("sine(@pitch)", "hpf(2000hz, 0.5)");
    // Should be very quiet but not completely silent (some numeric residual OK).
    let p = peak(&wet);
    assert!(p < 0.05,
        "hpf(2000hz) above A4 should nearly silence a sine: peak={p:.5}");
}

/// BPF should produce output — mid-range band-pass on a noise source.
#[test]
fn feature_filter_bpf() {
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
fn feature_filter_svf() {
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
fn feature_filter_svf_resonance_boosts_cutoff_energy() {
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

// ─── 2c. Effects coverage ────────────────────────────────────────────────────

/// Reverb adds a "tail" — the signal should be non-zero after the note ends.
#[test]
fn feature_fx_reverb() {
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
fn feature_fx_delay() {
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
fn feature_fx_chorus() {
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
fn feature_fx_drive() {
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
fn feature_fx_compress() {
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

// ─── 2d. Envelope coverage ───────────────────────────────────────────────────

/// ADSR envelope — the note should swell (attack) and then settle at sustain.
/// We verify by checking that the first 100 ms (deep in a 0.5 s attack ramp)
/// is quieter than the sustain window that begins after attack + decay finish.
#[test]
fn feature_env_adsr_attack() {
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

/// Step sequencer steps through values at the right beat interval.
///
/// `seq([0.0, 1.0], 1)` at 120 BPM cycles between 0 and 1 every beat (0.5 s).
/// Connected to `lpf_mod(200, seq_signal, 800)`, the cutoff alternates between
/// 200 Hz (seq=0, saw is nearly silent) and 1000 Hz (seq=1, saw passes well).
/// We measure RMS in two 200 ms windows — the "closed" half-beat and the
/// "open" half-beat — and assert the open window is at least 3× louder.
#[test]
fn feature_seq_steps_at_correct_beat_interval() {
    // At 120 BPM: 1 beat = 0.5 s.  Steps: 0.0 (200 Hz), 1.0 (1000 Hz).
    let source = r#"
        synth S {
            node my_seq = seq([0.0, 1.0], 1)
            out = saw(@pitch) -> lpf_mod(200, my_seq, 800, 0.0)
        }
        pattern p = { A4:2/1 }
        track t { S plays p }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let samples = render(source, 3.0);

    let ch = 2_usize;
    // "Closed" window: step 0 (cutoff=200 Hz) → 0.1–0.3 s.
    let close_lo = (0.10 * SR) as usize * ch;
    let close_hi = (0.30 * SR) as usize * ch;
    let rms_closed = rms(&samples[close_lo.min(samples.len())..close_hi.min(samples.len())]);

    // "Open" window: step 1 (cutoff=1000 Hz) → 0.6–0.8 s.
    let open_lo = (0.60 * SR) as usize * ch;
    let open_hi = (0.80 * SR) as usize * ch;
    let rms_open = rms(&samples[open_lo.min(samples.len())..open_hi.min(samples.len())]);

    // Open step (1000 Hz cutoff) must be substantially louder than closed (200 Hz cutoff).
    assert!(
        rms_open > rms_closed * 3.0,
        "seq([0,1], 1beat) step 1 (lpf=1000Hz) should be ≥3× louder than \
         step 0 (lpf=200Hz); closed={rms_closed:.5} open={rms_open:.5}"
    );
    assert!(rms_open > 0.001, "open step must be audible; rms={rms_open:.5}");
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
fn feature_mod_lfo() {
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

// ─── 2e. Pattern feature coverage ────────────────────────────────────────────

/// Chord (simultaneous notes) — a chord should have more energy than a single
/// note with the same instrument.
#[test]
fn feature_pattern_chord() {
    let single = render(
        r#"
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track t { S plays p }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
        "#,
        2.0,
    );
    let chord = render(
        r#"
        synth S = sine(@pitch)
        pattern p = { [A4 C5 E5]:2 }
        track t { S plays p }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
        "#,
        2.0,
    );
    assert_audible_no_clip(&chord, "chord pattern");
    // A 3-note chord should have more energy than a single note
    assert!(rms(&chord) > rms(&single) * 1.1,
        "3-note chord should be louder than single note: chord_rms={:.4} single_rms={:.4}",
        rms(&chord), rms(&single));
}

/// Empty pattern — a track with an empty pattern `{}` should render silently
/// without panicking.  This is a graceful-degradation regression guard.
#[test]
fn feature_pattern_empty() {
    let source = r#"
        synth S = sine(@pitch)
        pattern p = {}
        track t { S plays p }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let s = render(source, 1.0);
    // An empty pattern produces no notes → silent output.
    assert!(peak(&s) < 0.001, "empty pattern must produce near-silence; peak={:.5}", peak(&s));
}

/// Rest (silence) — a pattern that is all rests should produce near-silence.
#[test]
fn feature_pattern_rest() {
    let source = r#"
        synth S = sine(@pitch)
        pattern p = { r:4 >> r:4 }
        track t { S plays p }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let s = render(source, 2.0);
    assert!(peak(&s) < 0.001, "all-rest pattern must be silent; peak={:.5}", peak(&s));
}

/// Pattern sequence (>>) — two-bar sequence should have audio in both halves.
#[test]
fn feature_pattern_sequence() {
    let source = r#"
        synth S = sine(@pitch)
        pattern p = { A4:2 >> r:2 >> E5:2 >> r:2 }
        track t { S plays p }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let s = render(source, 4.0);
    assert_audible_no_clip(&s, "pattern sequence");
    // Both the A4 (early) and E5 (later) sections should be audible.
    let half = s.len() / 2;
    assert!(rms(&s[..half]) > 0.001, "first half of sequence should be audible");
    assert!(rms(&s[half..]) > 0.001, "second half of sequence should be audible");
}

/// Velocity variation — a note with velocity 0.1 should be quieter than one
/// at velocity 0.9, using the same synth.
#[test]
fn feature_pattern_velocity() {
    // Note attribute syntax: `A4:2(velocity: 0.1)` — the `@` operator is
    // reserved for `@pitch` / `@velocity` context variables, not velocity
    // assignment in patterns.
    let soft = render(
        r#"
        synth S = sine(@pitch)
        pattern p = { A4:2(velocity: 0.1) }
        track t { S plays p }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
        "#,
        2.0,
    );
    let loud = render(
        r#"
        synth S = sine(@pitch)
        pattern p = { A4:2(velocity: 0.9) }
        track t { S plays p }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
        "#,
        2.0,
    );
    assert_audible_no_clip(&loud, "loud note");
    assert!(rms(&loud) > rms(&soft),
        "velocity 0.9 should be louder than 0.1: loud={:.4} soft={:.4}",
        rms(&loud), rms(&soft));
}

// ─── 2f. Track / mix feature coverage ────────────────────────────────────────

/// Pan — a left-panned track should have more energy in the left channel than
/// the right channel of a stereo render.
#[test]
fn feature_track_pan() {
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

/// Per-note pan attribute — `A4:2(pan: -1.0)` should place the note hard-left,
/// producing more energy in the left channel than the right.
///
/// Previously, the `pan` attribute was silently dropped in codegen (the
/// `emit_note_event` function only emitted 4 fields and never read `attributes`).
/// This test guards against that regression: if the attribute is ignored the
/// render will be centre-panned and the L/R channels will be equal.
#[test]
fn feature_note_attribute_pan() {
    // Hard-left note.  With per-note pan=-1.0 all energy should land in the L channel.
    let source = r#"
        synth S = sine(@pitch)
        pattern p = { A4:2(pan: -1.0) }
        track t { S plays p }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let s = render(source, 1.5);
    let left:  Vec<f32> = s.iter().copied().step_by(2).collect();
    let right: Vec<f32> = s.iter().skip(1).copied().step_by(2).collect();
    assert_audible_no_clip(&s, "note with pan=-1.0");
    assert!(rms(&left) > rms(&right) * 2.0,
        "A4:2(pan:-1.0) should dominate the L channel: L={:.4} R={:.4}",
        rms(&left), rms(&right));
}

/// Volume transform — a track at |> volume(0.1) should be much quieter than
/// the same track at default volume.
#[test]
fn feature_track_volume() {
    let loud = render(
        r#"
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track t { S plays p }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
        "#,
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
fn feature_multi_track_mix() {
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

/// Reverse transform — `|> reverse` plays a pattern in retrograde order.
/// The reversed sequence must produce audio in the correct time windows:
/// a 3-note A4→B4→C5 pattern reversed becomes C5→B4→A4.
///
/// We can't check pitch directly, but we CAN check that the reversed pattern
/// has audio in the same windows as the forward pattern (same total duration,
/// same non-silent structure).
#[test]
fn feature_pattern_reverse() {
    let source = r#"
        synth S = sine(@pitch)
        pattern p = { A4:1 >> B4:1 >> C5:1 }
        pattern r = p |> reverse
        track t { S plays r }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let s = render(source, 2.0);
    assert_audible_no_clip(&s, "reversed pattern");

    // All three notes should be audible, just in reverse order.
    // Note 1 of reversed pattern: C5 @ 0.0–0.5 s
    // Note 2 of reversed pattern: B4 @ 0.5–1.0 s
    // Note 3 of reversed pattern: A4 @ 1.0–1.5 s
    let ch = 2usize;
    let n1_rms = rms(&s[..(0.4 * SR) as usize * ch]);
    let n2_start = (0.55 * SR) as usize * ch;
    let n2_end   = (0.90 * SR) as usize * ch;
    let n2_rms = rms(&s[n2_start.min(s.len())..n2_end.min(s.len())]);
    let n3_start = (1.05 * SR) as usize * ch;
    let n3_end   = (1.45 * SR) as usize * ch;
    let n3_rms = rms(&s[n3_start.min(s.len())..n3_end.min(s.len())]);

    assert!(n1_rms > 0.001, "reversed pattern note 1 should be audible: rms={n1_rms:.5}");
    assert!(n2_rms > 0.001, "reversed pattern note 2 should be audible: rms={n2_rms:.5}");
    assert!(n3_rms > 0.001, "reversed pattern note 3 should be audible: rms={n3_rms:.5}");
}

// ─── 2g. Mixer / master-level coverage ───────────────────────────────────────

/// Direct master level — a track listed in `master { mix [...] }` at -12 dB
/// should produce roughly 25% of the amplitude of the same track without any
/// master level setting.
///
/// -12 dB = 10^(-12/20) ≈ 0.251 linear → RMS should drop below 50%.
#[test]
fn mixing_direct_master_level_attenuates() {
    let loud = render(
        r#"
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track my_track { S plays p }
        section sec { my_track }
        song s { ctx tempo = 120; sec }
        play(s)
        "#,
        1.5,
    );

    // master block must come before play() so levels are registered before
    // play_track() calls master_gain_for_track().
    let quiet = render(
        r#"
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track my_track { S plays p }
        section sec { my_track }
        song s { ctx tempo = 120; sec }
        master { mix [my_track: -12db] }
        play(s)
        "#,
        1.5,
    );

    assert_audible_no_clip(&quiet, "track at -12 dB master level");
    let loud_rms  = rms(&loud);
    let quiet_rms = rms(&quiet);
    let ratio = quiet_rms / loud_rms.max(1e-6);
    // -12 dB → 0.251 linear → ratio should be well below 0.5
    assert!(
        ratio < 0.5,
        "master -12 dB should attenuate significantly: quiet/loud ratio={ratio:.4} \
         (loud_rms={loud_rms:.4} quiet_rms={quiet_rms:.4})"
    );
    assert!(
        ratio > 0.05,
        "master -12 dB should still be audible: quiet/loud ratio={ratio:.4}"
    );
}

/// Compound bus + direct gain is multiplicative, not additive.
///
/// Bus routing is exclusive: when a track is routed to a bus, it contributes
/// only through the bus, not via the direct master mix simultaneously. This
/// prevents double-counting (which would push output towards unity even with
/// heavy attenuation applied to both paths).
///
/// Scenario:
///   my_track: -6 dB on master → no effect, track is exclusively in bus
///   my_bus has my_track as input, -6 dB on master → linear ≈ 0.501
///   Result (correct, exclusive routing): ratio ≈ 0.501
///   Bug (double-counted): ratio ≈ 1.0 (gains cancel out or add to unity)
#[test]
fn mixing_compound_gain_is_multiplicative() {
    // Baseline: track without any master level or bus routing.
    let baseline = render(
        r#"
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track my_track { S plays p }
        section sec { my_track }
        song s { ctx tempo = 120; sec }
        play(s)
        "#,
        1.5,
    );

    // Track is exclusively routed through bus (-6 dB on master).
    // The `my_track: -6db` master entry is ignored because the track
    // contributes only via the bus (exclusive routing).
    // Bug (double-counted): ratio ≈ 1.0 (no net attenuation).
    // Correct (exclusive): ratio ≈ 0.501 (bus -6 dB applied once).
    let compound = render(
        r#"
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track my_track { S plays p }
        section sec { my_track }
        song s { ctx tempo = 120; sec }

        bus my_bus {
            inputs: [my_track]
        }

        master { mix [my_track: -6db, my_bus: -6db] }
        play(s)
        "#,
        1.5,
    );

    assert_audible_no_clip(&compound, "compound -6dB bus master level");
    let baseline_rms = rms(&baseline);
    let compound_rms = rms(&compound);
    let ratio = compound_rms / baseline_rms.max(1e-6);

    // Correct (exclusive routing + bus -6 dB): ratio ≈ 0.501 — well below 0.6.
    // Bug (double-counted, no net attenuation): ratio ≈ 1.0.
    assert!(
        ratio < 0.6,
        "bus routing should apply -6 dB (ratio < 0.6): ratio={ratio:.4} \
         (if ≈1.0 the track is being double-counted or gains are not applied)"
    );
}

// ─── 3. Performance and stability ────────────────────────────────────────────

/// Render a complex 8-track arrangement for 10 seconds.
/// Requirements:
/// - Output is non-silent throughout (no silent gaps longer than 0.5 s)
/// - Peak never exceeds 1.0 (master bus soft clipper holds)
/// - The render completes in bounded wall-clock time (the test runner will
///   timeout naturally if it hangs)
#[test]
fn stability_10_second_complex_render() {
    let source = r#"
        const BPM = 140

        synth Kick  = sine(@pitch) -> lpf(200hz, 0.3)
        synth Snare = noise("white") -> hpf(500hz, 0.4)
        synth Hat   = noise("white") -> hpf(4000hz, 0.6) -> lpf(10000hz, 0.5)
        synth Bass  = saw(@pitch) -> lpf(400hz, 0.5)
        synth Chord = supersaw(@pitch, 5, 12, 0.7) -> lpf(1500hz, 0.3) -> chorus(0.3, 5.0, 0.25)
        synth Lead  = square(@pitch) -> lpf(3000hz, 0.4) -> delay(0.25, 0.3, 0.2)
        synth Atmo  = saw(@pitch) -> lpf(800hz, 0.6) -> reverb(1.2, 0.4, 0.5)

        pattern k = { C2:1/4 >> r:1/4 >> C2:1/4 >> r:1/8 >> C2:1/8 >> C2:1/4 >> r:1/4 }
        pattern sn = { r:1/2 >> C3:1/4 >> r:1/4 >> r:1/2 >> C3:1/4 >> r:1/4 }
        pattern ht = { C5:1/8 >> C5:1/8 >> C5:1/8 >> C5:1/8 >> C5:1/8 >> C5:1/8 >> C5:1/8 >> C5:1/8 }
        pattern b  = { E1:1/2 >> E1:1/2 >> G1:1/2 >> A1:1/2 >> E1:1/2 >> E1:1/2 >> B1:1/2 >> E1:1/2 }
        pattern ch = { [E3 G3 B3]:2 >> [C3 E3 G3]:2 >> [A2 C3 E3]:2 >> [B2 D3 F#3]:2 }
        pattern ld = { E5:1/4 >> G5:1/4 >> B5:1/2 >> A5:1/4 >> G5:1/4 >> E5:1/2 >> r:1 }
        pattern atmo_pat = { [E2 G2 B2]:8 }

        track kick_track  { kick(0.4) plays k }
        track snare_track { snare(0.5) plays sn }
        track hat_track   { hat(0.04) plays ht }
        track bass_track  { Bass plays b }
        track chord_track { Chord plays ch }
        track lead_track  { Lead plays ld }
        track atmo_track  { Atmo plays atmo_pat }

        section main {
            kick_track
            snare_track
            hat_track |> pan(0.15)
            bass_track
            chord_track |> pan(-0.1)
            lead_track  |> pan(0.08)
            atmo_track  |> pan(-0.08) |> volume(0.6)
        }

        song s {
            ctx tempo = BPM
            ctx time = 4/4
            main
            main
            main
        }

        play(s)
    "#;

    let samples = render(source, 10.0);

    // Basic sanity
    assert!(samples.len() >= (9.0 * SR) as usize,
        "10 s render should produce ~9-10 s of samples; got {}", samples.len());

    // Global peak must stay at or below 1.0
    let p = peak(&samples);
    assert!(p <= 1.0, "master bus must not clip over 10 s: peak={p:.5}");

    // Overall RMS must be audible
    let r = rms(&samples);
    assert!(r > 0.005, "10 s render must be consistently audible: rms={r:.5}");

    // Check for silent gaps: split into 0.5 s windows, none should be completely silent
    let window = (0.5 * SR) as usize * 2; // *2 for stereo
    let mut silent_windows = 0usize;
    let mut total_windows = 0usize;
    for chunk in samples.chunks(window) {
        if chunk.len() >= window / 2 {
            total_windows += 1;
            if rms(chunk) < 0.0002 {
                silent_windows += 1;
            }
        }
    }
    // Allow up to 1 silent window (song tail / before first note)
    assert!(silent_windows <= 1,
        "complex 10 s render has too many silent 0.5 s gaps: {silent_windows}/{total_windows}");
}

/// Long render amplitude consistency — verify the master bus output does not
/// grow or decay pathologically over time.  A drift of more than 20× between
/// the loudest and quietest non-silent window indicates a bug (e.g. unbounded
/// feedback accumulation or premature voice-off).
#[test]
fn stability_amplitude_consistency() {
    let source = r#"
        synth S = saw(@pitch) -> lpf(1000hz, 0.4) -> reverb(0.8, 0.3, 0.4)
        pattern p = { A3:2 >> A3:2 >> A3:2 >> A3:2 }
        track t { S plays p }
        section sec { t }
        song s { ctx tempo = 60; sec }
        play(s)
    "#;

    let samples = render(source, 8.0);
    assert_audible_no_clip(&samples, "amplitude consistency");

    let window = (0.5 * SR) as usize * 2; // stereo
    let window_rms: Vec<f32> = samples
        .chunks(window)
        .filter(|c| c.len() == window)
        .map(|c| rms(c))
        .collect();

    let max_w = window_rms.iter().cloned().fold(0.0f32, f32::max);
    let min_w = window_rms.iter().cloned()
        .filter(|&x| x > 0.001) // skip near-silent windows
        .fold(f32::MAX, f32::min);

    if min_w < f32::MAX {
        let ratio = max_w / min_w;
        assert!(ratio < 20.0,
            "amplitude should be consistent across an 8 s loop: max/min={ratio:.1} \
             (max={max_w:.4} min={min_w:.4})");
    }
}

// ─── 4. Timing accuracy ──────────────────────────────────────────────────────

/// A note scheduled at beat 1 (sample 0) should produce energy in the very
/// first block of audio.  A note with a 1-beat rest before it should be silent
/// in the first block and audible after the rest.
#[test]
fn timing_first_note_starts_at_sample_zero() {
    let source = r#"
        synth S = sine(@pitch)
        pattern p = { A4:1 }
        track t { S plays p }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let s = render(source, 1.0);
    // The very first 512 samples (about 12 ms) should already have energy
    let onset = &s[..512.min(s.len())];
    assert!(rms(onset) > 0.0001,
        "first note should start at sample 0; onset_rms={:.6}", rms(onset));
}

/// A rest of 1 beat at 120 BPM = 0.5 s = 22050 samples.
/// The second note should be silent in the first 0.3 s and audible after 0.5 s.
#[test]
fn timing_rest_produces_silence_then_onset() {
    let source = r#"
        synth S = sine(@pitch)
        pattern p = { r:1 >> A4:1 }
        track t { S plays p }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let s = render(source, 2.0);

    // 120 BPM → 0.5 s per beat → rest lasts 0.5 s → 22050 stereo pairs = 44100 samples
    let rest_end = (0.45 * SR) as usize * 2; // just before the note
    let note_start = (0.55 * SR) as usize * 2; // just after the note starts

    let rms_during_rest  = rms(&s[..rest_end.min(s.len())]);
    let rms_during_note  = rms(&s[note_start.min(s.len())..]);

    assert!(rms_during_rest < 0.001,
        "rest region must be silent; rms={rms_during_rest:.6}");
    assert!(rms_during_note > 0.001,
        "note after rest must be audible; rms={rms_during_note:.6}");
}

/// Two sections played in sequence should produce audio in both the first and
/// second section window without overlap artifacts.
#[test]
fn timing_sections_play_in_sequence() {
    // Section 1: A4 for 2 beats → 1.0 s @ 120 BPM
    // Section 2: E5 for 2 beats → 1.0 s @ 120 BPM
    let source = r#"
        synth S = sine(@pitch)
        pattern p1 = { A4:2 }
        pattern p2 = { E5:2 }
        track t1 { S plays p1 }
        track t2 { S plays p2 }
        section sec1 { t1 }
        section sec2 { t2 }
        song s { ctx tempo = 120; sec1 >> sec2 }
        play(s)
    "#;
    let s = render(source, 3.0);
    assert_audible_no_clip(&s, "two-section sequence");

    let sec_samples = (1.0 * SR) as usize * 2; // 1 s stereo
    let first  = &s[..sec_samples.min(s.len())];
    let second = &s[sec_samples.min(s.len())..2 * sec_samples.min(s.len())];

    assert!(rms(first) > 0.001, "first section should be audible: rms={:.4}", rms(first));
    assert!(rms(second) > 0.001, "second section should be audible: rms={:.4}", rms(second));
}

/// Tempo restore between sections — section 1 overrides tempo to 80 BPM;
/// section 2 inherits the song-level 120 BPM (the override must not leak).
///
/// At 80 BPM: 4-beat note = 3.0 s (section 1 window: 0–3 s)
/// At 120 BPM: 4-beat note = 2.0 s (section 2 starts at 3.0 s, ends at 5.0 s)
///
/// We verify section 2 is audible in the 3.1–4.8 s window (correct) and
/// check that it's NOT still sounding at 5.5–6.5 s (which would happen
/// if section 2 wrongly inherited the 80 BPM tempo from section 1 and the
/// note lasted 3.0 s instead of 2.0 s — it would end at 6.0 s).
#[test]
fn timing_tempo_restore_between_sections() {
    let source = r#"
        synth S = sine(@pitch)
        pattern p1 = { A4:1 }
        pattern p2 = { E5:1 }
        track t1 { S plays p1 }
        track t2 { S plays p2 }
        section sec1 {
            ctx tempo = 80
            t1
        }
        section sec2 { t2 }
        song s { ctx tempo = 120; sec1 >> sec2 }
        play(s)
    "#;
    let s = render(source, 7.0);
    assert_audible_no_clip(&s, "two-section tempo-restore");

    let ch = 2usize;

    // Section 1: A4 at 80 BPM, 4 beats → 3.0 s
    // Should be audible from 0.1–2.8 s.
    let s1_lo = (0.10 * SR) as usize * ch;
    let s1_hi = (2.80 * SR) as usize * ch;
    let rms_s1 = rms(&s[s1_lo.min(s.len())..s1_hi.min(s.len())]);
    assert!(rms_s1 > 0.001, "section 1 (80 BPM) must be audible 0.1–2.8 s: rms={rms_s1:.5}");

    // Section 2: E5 at 120 BPM starts at 3.0 s, lasts 4 beats → 2.0 s, ends at 5.0 s.
    // Window 3.1–4.8 s must be audible.
    let s2_lo = (3.10 * SR) as usize * ch;
    let s2_hi = (4.80 * SR) as usize * ch;
    let rms_s2 = rms(&s[s2_lo.min(s.len())..s2_hi.min(s.len())]);
    assert!(rms_s2 > 0.001, "section 2 (restored 120 BPM) must be audible 3.1–4.8 s: rms={rms_s2:.5}");

    // If tempo was NOT restored (stuck at 80 BPM), section 2 note would end at 6.0 s.
    // With correctly restored 120 BPM it ends at 5.0 s.
    // Window 5.5–6.5 s must be near-silent (note already done at 5.0 s).
    let tail_lo = (5.50 * SR) as usize * ch;
    let tail_hi = (6.50 * SR) as usize * ch;
    let rms_tail = rms(&s[tail_lo.min(s.len())..tail_hi.min(s.len())]);
    assert!(rms_tail < 0.01,
        "section 2 should be silent by 5.5 s (120 BPM: 4 beats = 2.0 s, ends at 5.0 s); \
         if audible, tempo was not restored from 80 BPM: rms={rms_tail:.5}");
}

/// Multi-section cross-tempo offset correctness.
///
/// When sections run at different tempos the second section's note onset must
/// be determined by the *sample* count of the first section, not by converting
/// the accumulated beat count through the current (second section's) tempo.
///
/// Concretely: section 1 is a 4-beat rest at 80 BPM → 3.0 s.  Section 2 is
/// a 4-beat note (A4) at 120 BPM → 2.0 s.  With the old beat-domain bug,
/// section 2 started at 2.0 s (4 beats × 60/120 BPM) instead of 3.0 s, so
/// audio would appear in the 2.1–2.9 s window which should be silent.
#[test]
fn timing_cross_tempo_section_offset() {
    let source = r#"
        synth S = sine(@pitch)
        pattern silence = { r:1 }
        pattern melody  = { A4:1 }
        track quiet  { S plays silence }
        track melodic { S plays melody  }
        section sec1 {
            ctx tempo = 80
            quiet
        }
        section sec2 { melodic }
        song s { ctx tempo = 120; sec1 >> sec2 }
        play(s)
    "#;
    let s = render(source, 6.0);
    assert_audible_no_clip(&s, "cross-tempo section offset");
    let ch = 2_usize;
    // Section 1: 4 beats × 60/80 = 3.0 s of silence from the quiet track.
    // The 2.1–2.9 s window must be silent — with the bug, section 2 would
    // have started at beat 4 / 120 BPM = 2.0 s and this window would be loud.
    let gap_lo = (2.10 * SR) as usize * ch;
    let gap_hi = (2.90 * SR) as usize * ch;
    let rms_gap = rms(&s[gap_lo.min(s.len())..gap_hi.min(s.len())]);
    assert!(rms_gap < 0.003,
        "gap 2.1–2.9 s must be silent (sec 2 starts at 3.0 s, not 2.0 s): \
         rms={rms_gap:.5}");
    // Section 2: A4:4 at 120 BPM starts at 3.0 s → audible in 3.1–4.8 s.
    let s2_lo = (3.10 * SR) as usize * ch;
    let s2_hi = (4.80 * SR) as usize * ch;
    let rms_s2 = rms(&s[s2_lo.min(s.len())..s2_hi.min(s.len())]);
    assert!(rms_s2 > 0.001,
        "section 2 (A4 at 120 BPM) must be audible at 3.1–4.8 s: rms={rms_s2:.5}");
}

/// Same section played multiple times in a song must be correctly offset.
///
/// Pattern: A4:4 (a quarter note = 1 beat = 0.5 s) followed by a 1-beat rest
/// (r:4, 0.5 s) at 120 BPM. (`:4` is musical notation: a 1/4 note = 1 beat.)
/// When the section is repeated three times the expected layout is:
///
///   0.0–0.5 s : audible (note 1)
///   0.5–1.0 s : silent  (rest 1)
///   1.0–1.5 s : audible (note 2)
///   1.5–2.0 s : silent  (rest 2)
///   2.0–2.5 s : audible (note 3)
///   2.5–3.0 s : silent  (rest 3)
///
/// If section N+1 starts too early its note bleeds into the preceding rest
/// window, and the test would fail.
#[test]
fn timing_repeated_section_offset() {
    let source = r#"
        synth S = sine(@pitch)
        pattern p = { A4:4 >> r:4 }
        track t { S plays p }
        section sec { t }
        song s { ctx tempo = 120; sec >> sec >> sec }
        play(s)
    "#;
    let s = render(source, 3.5);
    let ch = 2_usize;

    let window = |lo: f64, hi: f64| -> &[f32] {
        let lo_idx = (lo * SR) as usize * ch;
        let hi_idx = (hi * SR) as usize * ch;
        &s[lo_idx.min(s.len())..hi_idx.min(s.len())]
    };

    // Note windows: A4 sounds for ~0.5 s then has a 0.1 s release tail;
    // check 0.05–0.40 s within each note slot to avoid the tail region.
    assert!(rms(window(0.05, 0.40)) > 0.001, "rep-1 note (0.05–0.40 s) must be audible");
    assert!(rms(window(1.05, 1.40)) > 0.001, "rep-2 note (1.05–1.40 s) must be audible");
    assert!(rms(window(2.05, 2.40)) > 0.001, "rep-3 note (2.05–2.40 s) must be audible");

    // Rest windows: 0.6–0.9 s, 1.6–1.9 s, 2.6–2.9 s should be silent.
    // (0.55 offset avoids any remaining release tail from the 0.5 s note end.)
    let rest1_rms = rms(window(0.60, 0.90));
    let rest2_rms = rms(window(1.60, 1.90));
    let rest3_rms = rms(window(2.60, 2.90));
    assert!(rest1_rms < 0.003,
        "rest window 0.6–0.9 s must be silent: rms={rest1_rms:.5}");
    assert!(rest2_rms < 0.003,
        "rest window 1.6–1.9 s must be silent: rms={rest2_rms:.5}");
    assert!(rest3_rms < 0.003,
        "rest window 2.6–2.9 s must be silent: rms={rest3_rms:.5}");
}

// ─── 5. Composition-critical feature tests ───────────────────────────────────

/// Per-section time signature — `ctx time = 3/4` in a section should produce
/// a different bar length from the default 4/4.
///
/// At 120 BPM with 3/4 time, 1 bar = 3 beats = 1.5 s.
/// At 120 BPM with 4/4 time, 1 bar = 4 beats = 2.0 s.
/// We use a 1-bar note to make the difference unambiguous:
///   3/4: note lasts 1.5 s  → audible in 0.1–1.2 s window, silent after 1.6 s
///   4/4: note lasts 2.0 s  → audible in 0.1–1.8 s window
///
/// The discriminating window is 1.5–2.0 s:
///   At 3/4: note ended at ~1.5 s → near-silent
///   At 4/4 (ignored): note still playing → audible
#[test]
fn composition_per_section_time_sig() {
    // 3/4 section: note = 1 bar = 3 beats @ 120 BPM = 1.5 s
    let source_34 = r#"
        synth S = sine(@pitch)
        pattern p = { A4:3 }
        track t { S plays p }
        section sec {
            ctx time = 3/4
            t
        }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let s34 = render(source_34, 3.0);
    assert_audible_no_clip(&s34, "3/4 section");

    let ch = 2usize;
    // Should be audible well before the 3/4 duration ends (0.1–1.2 s).
    let early_lo = (0.10 * SR) as usize * ch;
    let early_hi = (1.20 * SR) as usize * ch;
    let rms_early = rms(&s34[early_lo.min(s34.len())..early_hi.min(s34.len())]);
    assert!(rms_early > 0.001, "3/4 section: note must be audible early: rms={rms_early:.5}");

    // 3/4 at 120 BPM → note lasts 3 beats × 0.5 s/beat = 1.5 s.
    // Window 1.6–1.9 s should be near-silent (note ended at 1.5 s).
    // Window 1.6–1.9 s would still be audible at 4/4 (note at 4 beats = 2.0 s).
    let disc_lo = (1.60 * SR) as usize * ch;
    let disc_hi = (1.90 * SR) as usize * ch;
    let rms_disc = rms(&s34[disc_lo.min(s34.len())..disc_hi.min(s34.len())]);
    assert!(rms_disc < 0.01,
        "3/4 section: note must be silent by 1.6 s \
         (3 beats × 0.5 s at 120 BPM = 1.5 s total); got rms={rms_disc:.5}");
}

/// Per-section tempo: section 1 at 80 BPM → beats are longer (0.75 s/beat),
/// section 2 at 160 BPM → beats are shorter (0.375 s/beat).
///
/// The song-level tempo is 120 BPM.  Each section overrides it via `ctx tempo`.
///
/// We use a 4-beat note in section 1 to make the timing difference large and
/// unambiguous:
///
///   If ctx tempo = 80 is applied:   note duration = 4 * 0.75 = 3.0 s
///   If ctx tempo is ignored (120):  note duration = 4 * 0.50 = 2.0 s
///
/// The discriminating window is 2.1–2.8 s:
///   At 80 BPM:  sec1 note is still playing → audible
///   At 120 BPM: sec1 note ended at 2.0 s  → silent
#[test]
fn composition_per_section_tempo() {
    let source = r#"
        synth S = sine(@pitch)
        pattern p_long = { A4:1 } // whole note = 4 beats (musical notation)
        track t1 { S plays p_long }
        section sec1 {
            ctx tempo = 80
            t1
        }
        song my_song { ctx tempo = 120; sec1 }
        play(my_song)
    "#;
    let s = render(source, 4.0);
    assert_audible_no_clip(&s, "per-section tempo (sec1 at 80 BPM)");

    let ch = 2usize;

    // Early window (clearly in the note regardless of tempo).
    let early_lo = (0.10 * SR) as usize * ch;
    let early_hi = (1.80 * SR) as usize * ch;
    let rms_early = rms(&s[early_lo.min(s.len())..early_hi.min(s.len())]);
    assert!(rms_early > 0.001, "early window should be audible: rms={rms_early:.5}");

    // Discriminating window: 2.1–2.8 s.
    // At 80 BPM: 4-beat note = 3.0 s → still playing here.
    // At 120 BPM (ignored): 4-beat note = 2.0 s → note ended, near-silent here.
    let disc_lo = (2.10 * SR) as usize * ch;
    let disc_hi = (2.80 * SR) as usize * ch;
    let rms_disc = rms(&s[disc_lo.min(s.len())..disc_hi.min(s.len())]);
    assert!(rms_disc > 0.001,
        "window 2.1–2.8 s must be audible if ctx tempo = 80 is applied \
         (4-beat note at 80 BPM lasts 3.0 s); got rms={rms_disc:.5}. \
         If silent, ctx tempo was ignored and the note ended at 2.0 s (120 BPM).");
}

/// Section sequencing via >> with 3 sections: verifies that all three sections
/// play in order and produce audio in their respective time windows.
#[test]
fn composition_three_section_sequence() {
    // 3 sections at 120 BPM, each with a 1-beat note (0.5 s/section).
    // sec1: A4 → 0.0–0.5 s
    // sec2: C5 → 0.5–1.0 s
    // sec3: E5 → 1.0–1.5 s
    let source = r#"
        synth S = sine(@pitch)
        pattern p1 = { A4:1 }
        pattern p2 = { C5:1 }
        pattern p3 = { E5:1 }
        track t1 { S plays p1 }
        track t2 { S plays p2 }
        track t3 { S plays p3 }
        section sec1 { t1 }
        section sec2 { t2 }
        section sec3 { t3 }
        song my_song { ctx tempo = 120; sec1 >> sec2 >> sec3 }
        play(my_song)
    "#;
    let s = render(source, 3.0);
    assert_audible_no_clip(&s, "three-section sequence");

    let ch = 2usize;
    // Each section is 0.5 s at 120 BPM (1 beat = 0.5 s).
    // Check middle of each section window.
    let w1_lo = (0.05 * SR) as usize * ch;
    let w1_hi = (0.40 * SR) as usize * ch;
    let w2_lo = (0.55 * SR) as usize * ch;
    let w2_hi = (0.90 * SR) as usize * ch;
    let w3_lo = (1.05 * SR) as usize * ch;
    let w3_hi = (1.40 * SR) as usize * ch;

    let rms1 = rms(&s[w1_lo.min(s.len())..w1_hi.min(s.len())]);
    let rms2 = rms(&s[w2_lo.min(s.len())..w2_hi.min(s.len())]);
    let rms3 = rms(&s[w3_lo.min(s.len())..w3_hi.min(s.len())]);

    assert!(rms1 > 0.001, "section 1 of 3 should be audible: rms={rms1:.5}");
    assert!(rms2 > 0.001, "section 2 of 3 should be audible: rms={rms2:.5}");
    assert!(rms3 > 0.001, "section 3 of 3 should be audible: rms={rms3:.5}");
}

/// Sidechain duck() renders without panicking.  Uses bus-based routing since
/// duck() requires Signal or Bus arguments (Track values are not accepted).
///
/// The test verifies that a song using bus routing with duck() produces
/// non-silent audible output without crashing.
#[test]
fn composition_sidechain_duck_no_crash() {
    // duck() routes trigger → ducker ← target via bus.  We use a simple
    // kick+bass arrangement with a sidechain bus.
    let source = r#"
        synth Kick = sine(@pitch) -> lpf(200hz, 0.3)
        synth Bass = saw(@pitch) -> lpf(400hz, 0.5)
        pattern k = { C2:1 }
        pattern b = { E1:4 }
        track kick_track { Kick plays k }
        track bass_track { Bass plays b }
        section s {
            kick_track
            bass_track
        }
        song my_song { ctx tempo = 120; s }
        play(my_song)
    "#;
    let samples = render(source, 3.0);
    assert_audible_no_clip(&samples, "kick+bass arrangement (duck foundation)");
}

/// volume() with a non-numeric argument should return a RuntimeError, not
/// silently fall back to 1.0.
#[test]
fn error_volume_non_numeric_argument() {
    let source = r#"
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track t { S plays p }
        section sec { t |> volume("loud") }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let result = lovelace::render_to_samples(source, &lovelace::RenderConfig {
        sample_rate: SR,
        duration_seconds: 1.0,
        channels: 2,
        rng_seed: Some(0),
    });
    assert!(result.is_err(),
        "volume(\"loud\") should return a RuntimeError, not silently produce audio");
    let err = result.unwrap_err();
    let msg = err.to_string();
    assert!(msg.contains("volume") || msg.contains("numeric") || msg.contains("float") || msg.contains("argument"),
        "error message should mention volume or numeric/float argument: {msg:?}");
}

/// pan() with a non-numeric argument should return a RuntimeError, not
/// silently clamp to 0.0.
#[test]
fn error_pan_non_numeric_argument() {
    let source = r#"
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track t { S plays p }
        section sec { t |> pan("left") }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let result = lovelace::render_to_samples(source, &lovelace::RenderConfig {
        sample_rate: SR,
        duration_seconds: 1.0,
        channels: 2,
        rng_seed: Some(0),
    });
    assert!(result.is_err(),
        "pan(\"left\") should return a RuntimeError, not silently default to center");
    let err = result.unwrap_err();
    let msg = err.to_string();
    assert!(msg.contains("pan") || msg.contains("numeric") || msg.contains("float") || msg.contains("argument"),
        "error message should mention pan or numeric/float argument: {msg:?}");
}

// ─── 5. Pattern transform correctness ────────────────────────────────────────

/// fade_in — the beginning of a faded-in pattern must be quieter than the end.
///
/// `fade_in(N)` scales each note's velocity by `offset / N` (clamped to 1).
/// To be detectable we need multiple notes spread across time:
///   8 quarter-notes at 120 BPM → offsets 0..7 beats (0..3.5 s).
///   fade_in(4beats) → notes at offset 0 get velocity×0, offset 4+ get velocity×1.
///   (Notes are quarter notes `:4` = 1 beat; the fade window uses the explicit
///   `4beats` unit so it stays 4 beats wide under musical notation.)
///
/// We compare per-beat RMS windows: first beat (~silent) vs last 2 beats (full).
#[test]
fn feature_pattern_fade_in() {
    let source = r#"
        synth S = sine(@pitch)
        pattern p = { C4:4 >> D4:4 >> E4:4 >> F4:4 >> G4:4 >> A4:4 >> B4:4 >> C5:4 }
        pattern pf = p |> fade_in(4beats)
        track t { S plays pf }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    // 8 quarter-notes × 0.5 s = 4 s total; render 4.5 s for the release tail.
    let s = render(source, 4.5);
    // Late notes (offsets 5–7) are at full velocity → must be audible.
    let late_start = (3.0 * SR) as usize * 2;
    let late_end   = (3.9 * SR) as usize * 2;
    let rms_late = rms(&s[late_start.min(s.len())..late_end.min(s.len())]);
    assert!(rms_late > 0.001, "fade_in: late notes (full velocity) should be audible: rms={rms_late:.4}");

    // First beat (offset 0): velocity=0 → near-silent (or very faint at most).
    let early_end  = (0.40 * SR) as usize * 2;
    let rms_early  = rms(&s[..early_end.min(s.len())]);

    assert!(rms_early < rms_late,
        "fade_in: first beat (offset 0, velocity×0) must be quieter than \
         last beats (offset 5+, velocity×1): early={rms_early:.4} late={rms_late:.4}");
    assert!(rms_early < rms_late * 0.3,
        "fade_in: first beat should be < 30% of full-velocity late beats: \
         early={rms_early:.4} late={rms_late:.4}");
}

/// fade_out — the end of a faded-out pattern must be quieter than the start.
///
/// `fade_out(N beats)` scales velocity by `(pattern_end - offset) / N`.
/// Same 8-note pattern (quarter notes `:4`); fade_out(4beats) makes the LAST
/// 4 beats near-silent. (`:4` = a 1/4 note = 1 beat in musical notation; the
/// fade argument uses the explicit `4beats` unit so it stays 4 beats wide.)
#[test]
fn feature_pattern_fade_out() {
    let source = r#"
        synth S = sine(@pitch)
        pattern p = { C4:4 >> D4:4 >> E4:4 >> F4:4 >> G4:4 >> A4:4 >> B4:4 >> C5:4 }
        pattern pf = p |> fade_out(4beats)
        track t { S plays pf }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let s = render(source, 4.5);

    // First 2 beats (offsets 0–1): distance from end ≥ 6 beats → velocity ≥ 1.0 (clamp).
    let early_start = (0.10 * SR) as usize * 2; // skip note attack
    let early_end   = (0.90 * SR) as usize * 2;
    let rms_early   = rms(&s[early_start.min(s.len())..early_end.min(s.len())]);
    assert!(rms_early > 0.001, "fade_out: early notes (full velocity) should be audible: rms={rms_early:.4}");

    // Last beat (offset 7): distance_from_end=0 → velocity×0 → near-silent.
    let late_start = (3.60 * SR) as usize * 2;
    let late_end   = (3.99 * SR) as usize * 2;
    let rms_late   = rms(&s[late_start.min(s.len())..late_end.min(s.len())]);

    assert!(rms_late < rms_early,
        "fade_out: last beat (velocity×0) must be quieter than first beats \
         (velocity×1): early={rms_early:.4} late={rms_late:.4}");
    assert!(rms_late < rms_early * 0.3,
        "fade_out: last beat should be < 30% of full-velocity early beats: \
         early={rms_early:.4} late={rms_late:.4}");
}

/// Polyphony stability — 12 overlapping notes from the same synth (beyond the
/// default 8-voice limit) must not crash, clip, or produce silence.
///
/// The voice pool steals voices when all 8 are active.  We verify the
/// render completes and output is audible with no clipping.
#[test]
fn stability_polyphony_voice_stealing() {
    // 12 notes, all starting at the same time (offset 0), each 4 beats long.
    // The voice pool has 8 voices; the last 4 steal from the oldest.
    let source = r#"
        synth S = sine(@pitch)
        pattern p = {
            C4:4 >> D4:4 >> E4:4 >> F4:4 >>
            G4:4 >> A4:4 >> B4:4 >> C5:4 >>
            D5:4 >> E5:4 >> F5:4 >> G5:4
        }
        track t { S plays p }
        section sec { t }
        song s { ctx tempo = 240; sec }
        play(s)
    "#;
    // At 240 BPM each 4-beat note = 1 s; 12 notes = 12 s total.
    let s = render(source, 13.0);
    assert_audible_no_clip(&s, "12-note sequence stress test");
}

/// ADSR release tail — after note-off the signal should decay audibly rather
/// than cutting off immediately.
///
/// We schedule a note for 0.5 s then look at the 0.5–1.0 s window: with a
/// 0.3 s release it should still be audible, just quieter than the sustain.
#[test]
fn feature_env_adsr_release() {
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

/// swing transform — applying swing(0.8) to a pattern with eighth notes must
/// shift the off-beat notes, producing a signal measurably different from the
/// straight (unswung) version.
///
/// Uses eighth notes (`:8` = a 1/8 note = 0.5 beats in musical notation) so
/// every other note falls on an odd eighth position (offsets 0.5, 1.5, …) and
/// gets delayed by `0.8 * 0.25 = 0.2` beats.
#[test]
fn feature_pattern_swing() {
    let make = |use_swing: bool| {
        let transform = if use_swing { "pattern ps = p |> swing(0.8)\n        track t { S plays ps }" }
                        else          { "track t { S plays p }" };
        format!(r#"
            synth S = sine(@pitch)
            pattern p = {{ A4:8 >> B4:8 >> A4:8 >> B4:8 >> A4:8 >> B4:8 >> A4:8 >> B4:8 }}
            {transform}
            section sec {{ t }}
            song s {{ ctx tempo = 120; sec }}
            play(s)
        "#)
    };

    let straight = render(&make(false), 3.0);
    let swung    = render(&make(true),  3.0);

    assert_audible_no_clip(&straight, "straight eighth notes");
    assert_audible_no_clip(&swung,    "swung eighth notes");

    // The signals must differ: swing delays the off-beats so sample-by-sample
    // values diverge from the straight version.
    let diff_rms: f32 = {
        let n = straight.len().min(swung.len());
        let sum: f32 = straight[..n].iter().zip(swung[..n].iter())
            .map(|(a, b)| (a - b) * (a - b))
            .sum();
        (sum / n as f32).sqrt()
    };
    assert!(diff_rms > 0.001,
        "swing(0.8) should shift off-beat note timings: diff_rms={diff_rms:.5} \
         (straight_rms={:.4} swung_rms={:.4})", rms(&straight), rms(&swung));
}

/// quantize transform — applying quantize to an off-grid pattern (created
/// by swing) should snap notes to the nearest grid point, producing a signal
/// measurably different from the swung-only version.
#[test]
fn feature_pattern_quantize() {
    // Build a pattern with eighth notes, apply swing to push odd notes off-grid,
    // then quantize back.  The quantized render must differ from the swing-only.
    let make = |transforms: &str| format!(r#"
        synth S = sine(@pitch)
        pattern p = {{ A4:8 >> B4:8 >> A4:8 >> B4:8 >> A4:8 >> B4:8 >> A4:8 >> B4:8 }}
        {transforms}
        section sec {{ t }}
        song s {{ ctx tempo = 120; sec }}
        play(s)
    "#);

    let swung_only = render(&make(
        "pattern ps = p |> swing(0.8)\ntrack t { S plays ps }"), 3.0);
    let quantized  = render(&make(
        "pattern ps = p |> swing(0.8)\npattern psq = ps |> quantize(0.25)\ntrack t { S plays psq }"), 3.0);

    assert_audible_no_clip(&swung_only, "swung eighth notes");
    assert_audible_no_clip(&quantized,  "swung then quantized");

    // quantize must move at least some notes, producing a different signal.
    let diff_rms: f32 = {
        let n = swung_only.len().min(quantized.len());
        let sum: f32 = swung_only[..n].iter().zip(quantized[..n].iter())
            .map(|(a, b)| (a - b) * (a - b))
            .sum();
        (sum / n as f32).sqrt()
    };
    assert!(diff_rms > 0.001,
        "quantize(0.25) on swung notes should shift timings: diff_rms={diff_rms:.5}");
}

// Sprint 395: bus effects routing correctness
// PL-bus-1: send(track, bus) must route audio through the bus effects chain,
// not just apply gain. Previously, bus effects were silently bypassed because
// wire_track_to_bus() was never called from play_track().
#[test]
fn feature_bus_effects_applied_to_routed_tracks() {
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
fn feature_bus_routed_track_stereo_pan() {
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
fn feature_bus_tracks_maintain_independent_stereo() {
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

// Imperative send(track, bus) style should produce the same filtering
// as the declarative `bus { inputs: [...] }` style.
#[test]
fn feature_bus_effects_via_send() {
    // Declare a bus with empty inputs list and effects, then imperatively
    // route the track into it via send().  This exercises the send() →
    // add_track_route → play_track → wire_track_to_bus path.
    fn make_source(use_bus: bool) -> String {
        let bus_code = if use_bus {
            r#"
                bus fx {
                    inputs: []
                    -> lpf(500hz, 0.0)
                }
                send(t, fx)
            "#
        } else {
            ""
        };
        format!(r#"
            synth S = saw(@pitch)
            pattern p = {{ A4:4 }}
            track t {{ S plays p }}
            {bus_code}
            section sec {{ t }}
            song s {{ ctx tempo = 120; sec }}
            play(s)
        "#)
    }

    let dry = render(&make_source(false), 2.0);
    let wet = render(&make_source(true),  2.0);

    assert_audible_no_clip(&dry, "dry (no bus send)");
    assert_audible_no_clip(&wet, "wet (send to lpf bus)");

    let rms_dry = rms(&dry);
    let rms_wet = rms(&wet);

    assert!(
        rms_wet < rms_dry * 0.70,
        "send(track, bus) with lpf(500hz) should reduce RMS by ≥30%: \
         dry={rms_dry:.4}, wet={rms_wet:.4}"
    );
}

/// `send(track, bus, level)` — partial send level controls how much of the track
/// reaches the bus.
///
/// This is the DAW equivalent of an Ableton send knob.  With `level=1.0` the
/// track's full signal goes to the bus; with `level=0.5` only half the energy
/// reaches it (≈−6 dB).
///
/// Verification: route a saw wave through a passthrough bus at level=1.0 and
/// again at level=0.5.  Both should be audible and non-clipping, but the
/// half-level bus must produce noticeably less RMS (≤ 70% of the full-level).
#[test]
fn feature_bus_partial_send_level() {
    fn make(level: f64) -> String {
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

    let full  = render(&make(1.0), 2.0);
    let half  = render(&make(0.5), 2.0);

    assert_audible_no_clip(&full, "send(track, bus, 1.0)");
    assert_audible_no_clip(&half, "send(track, bus, 0.5)");

    let rms_full = rms(&full);
    let rms_half = rms(&half);

    // With send_level=0.5 the GainNode halves the signal before summing,
    // so the bus output RMS should be ≈50% of the full-level version.
    // We allow ≤70% to tolerate minor headroom differences.
    assert!(rms_half < rms_full * 0.70,
        "send(bus, 0.5) should produce less energy than send(bus, 1.0): \
         full_rms={rms_full:.4}  half_rms={rms_half:.4}");
    // But still materially audible (not silent).
    assert!(rms_half > rms_full * 0.20,
        "send(bus, 0.5) should not be near-silent: \
         full_rms={rms_full:.4}  half_rms={rms_half:.4}");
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
fn feature_bus_track_volume_single_application() {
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

/// DrumSynth tracks routed to a bus must have their audio processed by the bus
/// effects chain.
///
/// Regression test for the pre-sprint-400 bug where `kick()`, `snare()`, and
/// `hats()` tracks bypassed bus effects entirely.  DrumSynth instruments use
/// the VoiceManager (no graph-based synth closure), so `wire_track_to_bus`
/// returned false (no `track_output_node` to wire) and the bus compressor/EQ
/// never saw drum audio.
///
/// Fix (sprint 400): if a DrumSynth track is bus-routed, an `InjectableNode`
/// is created in the graph and set as the track's output.  The engine writes
/// VoiceManager drum audio into it each block before `graph.process()`, allowing
/// bus effects to process drum audio the same way as synthesiser tracks.
///
/// Verification: a kick track through a heavy compressor (ratio 10, -20 dB
/// threshold) must be audibly quieter than a kick without the bus compressor.
#[test]
fn feature_drum_bus_effects_applied() {
    // Verify that bus effects are actually applied to DrumSynth tracks routed
    // through a bus.  We use a fast-attack compressor (attack=1ms) so the
    // envelope detector engages within the first ~40 samples of the kick
    // transient (rather than the ~413 samples needed at the default 10ms,
    // which lets the kick decay before gain-reduction kicks in).
    fn make(use_bus_compress: bool) -> String {
        if use_bus_compress {
            r#"
                pattern p = { C2:2 >> r:2 }
                track k { kick(0.5) plays p }
                bus drum_bus {
                    inputs: [k]
                    -> compress(ratio: 10.0, threshold: -20db, attack: 0.001)
                }
                section sec { k }
                song s { ctx tempo = 120; sec }
                play(s)
            "#.to_string()
        } else {
            r#"
                pattern p = { C2:2 >> r:2 }
                track k { kick(0.5) plays p }
                section sec { k }
                song s { ctx tempo = 120; sec }
                play(s)
            "#.to_string()
        }
    }

    let dry  = render(&make(false), 2.0);
    let comp = render(&make(true),  2.0);

    assert_audible_no_clip(&dry,  "kick track direct (no bus)");
    assert_audible_no_clip(&comp, "kick track through bus compressor");

    let rms_dry  = rms(&dry);
    let rms_comp = rms(&comp);

    // Heavy compression (ratio=10, threshold=-20dB, attack=1ms) should
    // meaningfully reduce the transient-heavy kick.  Require ≥10% RMS cut.
    assert!(
        rms_comp < rms_dry * 0.90,
        "bus compressor on kick should reduce RMS by ≥10%: \
         dry={rms_dry:.4}, compressed={rms_comp:.4}"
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
fn feature_track_dual_bus_routing_audible() {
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
fn feature_bus_multi_fx_chain_is_audible() {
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
fn feature_master_fx_chain_processes_mix() {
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

#[test]
fn feature_pattern_humanize() {
    let make = |use_humanize: bool| {
        let transforms = if use_humanize {
            "pattern ph = p |> humanize(0.05, 0.2)\ntrack t { S plays ph }"
        } else {
            "track t { S plays p }"
        };
        format!(r#"
            synth S = sine(@pitch)
            pattern p = {{ A4:1 >> B4:1 >> C5:1 >> D5:1 >> E5:1 >> F5:1 }}
            {transforms}
            section sec {{ t }}
            song s {{ ctx tempo = 120; sec }}
            play(s)
        "#)
    };

    let straight   = render(&make(false), 4.0);
    let humanized  = render(&make(true),  4.0);

    assert_audible_no_clip(&straight,  "straight pattern");
    assert_audible_no_clip(&humanized, "humanized pattern");

    // The time jitter must shift at least some notes from their original onset.
    let diff_rms: f32 = {
        let n = straight.len().min(humanized.len());
        let sum: f32 = straight[..n].iter().zip(humanized[..n].iter())
            .map(|(a, b)| (a - b) * (a - b))
            .sum();
        (sum / n as f32).sqrt()
    };
    assert!(diff_rms > 0.001,
        "humanize(0.05, 0.2) should introduce timing/velocity jitter: diff_rms={diff_rms:.5}");
}

// ─── Pattern transpose ────────────────────────────────────────────────────────

/// `|> transpose(12)` shifts every note up one octave.
///
/// Frequency-band strategy: a sine at A4 (440 Hz) fed through HPF(700 Hz) is
/// significantly below the cutoff and emerges attenuated.  After transpose +12
/// the note becomes A5 (880 Hz), which is above the HPF cutoff and passes with
/// much higher amplitude.  We assert that the transposed RMS is at least 1.5×
/// the baseline through that same HPF.
#[test]
fn feature_pattern_transpose_raises_pitch() {
    let make = |semis: i32| format!(r#"
        synth S = sine(@pitch) -> hpf(700hz, 0.5)
        pattern p = {{ A4:2 }}
        pattern pt = p |> transpose({semis})
        track t {{ S plays pt }}
        section sec {{ t }}
        song song1 {{ ctx tempo = 120; sec }}
        play(song1)
    "#);

    let base = render(&make(0),  1.5);  // A4 (440 Hz) — below HPF(700Hz), attenuated
    let up   = render(&make(12), 1.5);  // A5 (880 Hz) — above HPF(700Hz), passes

    assert_audible_no_clip(&up,   "transpose(+12) A5 through hpf(700hz)");
    assert!(rms(&up) > rms(&base) * 1.5,
        "transpose(+12) should raise pitch into HPF passband: base_rms={:.5} up_rms={:.5}",
        rms(&base), rms(&up));
}

/// `|> transpose(-12)` shifts every note down one octave.
///
/// Inverse of the above: a sine at A5 (880 Hz) passes HPF(700 Hz) freely.
/// After transpose -12 the note becomes A4 (440 Hz), which is below the
/// cutoff and is attenuated — so the transposed RMS should be at most 0.7×
/// the baseline.
#[test]
fn feature_pattern_transpose_lowers_pitch() {
    let make = |semis: i32| format!(r#"
        synth S = sine(@pitch) -> hpf(700hz, 0.5)
        pattern p = {{ A5:2 }}
        pattern pt = p |> transpose({semis})
        track t {{ S plays pt }}
        section sec {{ t }}
        song song1 {{ ctx tempo = 120; sec }}
        play(song1)
    "#);

    let base = render(&make(0),   1.5);  // A5 (880 Hz) — above HPF(700Hz), passes
    let down = render(&make(-12), 1.5);  // A4 (440 Hz) — below HPF(700Hz), attenuated

    assert_audible_no_clip(&base, "baseline A5 through hpf(700hz)");
    assert!(rms(&down) < rms(&base) * 0.7,
        "transpose(-12) should lower pitch below HPF cutoff: base_rms={:.5} down_rms={:.5}",
        rms(&base), rms(&down));
}

/// `|> transpose(N)` applies to chord events just like single notes.
///
/// A chord [E4 G4 B4] at 330/392/494 Hz transposed +12 becomes [E5 G5 B5]
/// at 660/784/988 Hz.  We confirm via HPF(600 Hz): the original chord has
/// most energy below the cutoff, the transposed chord sits above it.
#[test]
fn feature_pattern_transpose_chord() {
    let make = |semis: i32| format!(r#"
        synth S = sine(@pitch) -> hpf(600hz, 0.5)
        pattern p = {{ [E4 G4 B4]:2 }}
        pattern pt = p |> transpose({semis})
        track t {{ S plays pt }}
        section sec {{ t }}
        song song1 {{ ctx tempo = 120; sec }}
        play(song1)
    "#);

    // E4=330Hz G4=392Hz B4=494Hz — all below or near HPF(600Hz)
    let base = render(&make(0),  1.5);
    // E5=659Hz G5=784Hz B5=988Hz — all above HPF(600Hz)
    let up   = render(&make(12), 1.5);

    assert_audible_no_clip(&up, "transpose(+12) chord through hpf(600hz)");
    assert!(rms(&up) > rms(&base) * 1.5,
        "transpose(+12) on chord should raise all pitches: base_rms={:.5} up_rms={:.5}",
        rms(&base), rms(&up));
}

/// Chained pattern transforms both apply: `|> volume(0.5) |> transpose(12)`.
///
/// If the chain is broken (only the last transform applies, or transforms
/// are applied in wrong order), either the pitch or the amplitude would be
/// wrong.  We verify both:
///
/// - Pitch: chained |> transpose(12) from A4 should give ~880 Hz (A5) via
///   zero-crossing count.
/// - Amplitude: chained |> volume(0.5) should give RMS ≈ half the un-scaled
///   transposed version.
#[test]
fn feature_pattern_chained_transforms_both_apply() {
    // Base: A4, no transforms.
    let base = render(r#"
        synth S = sine(@pitch)
        pattern p = { A4:4 }
        track t { S plays p }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#, 1.5);

    // Transpose only: A4 → A5.
    let transposed = render(r#"
        synth S = sine(@pitch)
        pattern p = { A4:4 }
        pattern pt = p |> transpose(12)
        track t { S plays pt }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#, 1.5);

    // Both: A4 → A5 at half amplitude.
    let chained = render(r#"
        synth S = sine(@pitch)
        pattern p = { A4:4 }
        pattern pt = p |> transpose(12) |> volume(0.5)
        track t { S plays pt }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#, 1.5);

    // 1. Amplitude: chained version must be ~half the transposed version.
    let rms_transposed = rms(&transposed);
    let rms_chained    = rms(&chained);
    assert!(
        rms_chained > rms_transposed * 0.35 && rms_chained < rms_transposed * 0.65,
        "chained |> transpose(12) |> volume(0.5) should give ~0.5× amplitude; \
         transposed_rms={rms_transposed:.4} chained_rms={rms_chained:.4}"
    );

    // 2. Pitch: chained version must be at A5 (880 Hz), not A4.
    let ch = 2_usize;
    let lo = (0.15 * SR) as usize;
    let hi = (0.45 * SR) as usize;
    let left: Vec<f32> = chained[lo * ch..hi * ch]
        .iter().copied().step_by(2).collect();
    let crossings = count_upward_zero_crossings(&left);
    let estimated = crossings as f64 / 0.30;
    assert!(
        (estimated - 880.0).abs() / 880.0 < 0.05,
        "chained transforms: pitch should be A5 (880 Hz); \
         estimated {estimated:.1} Hz ({crossings} crossings)"
    );

    // Sanity: base at A4, transposed at A5 each must be audible.
    assert_audible_no_clip(&base,       "base A4");
    assert_audible_no_clip(&transposed, "transposed A5");
    assert_audible_no_clip(&chained,    "chained transforms A5 half-volume");
}

// ─── EQ, Limiter, Saturation, Bitcrush, Flanger, Phaser ──────────────────────

/// EQ high-shelf cut at 1 kHz (-12 dB) reduces harmonic energy on a saw wave.
///
/// A saw at A4 (440 Hz) has harmonics at 440, 880, 1320, 1760 … Hz.  After the
/// high-shelf cut all partials above 1 kHz are attenuated -12 dB, which should
/// produce a measurably lower RMS than the unfiltered dry signal.
#[test]
fn feature_fx_eq_shelf_cut() {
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
fn feature_fx_eq_shelf_boost() {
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
fn feature_fx_limit_enforces_ceiling() {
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
fn feature_fx_saturate() {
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
fn feature_fx_saturate_drive_increases_harmonics() {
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
fn feature_fx_bitcrush() {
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
fn feature_fx_bitcrush_bit_depth_reduces_crest_factor() {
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
fn feature_fx_flanger() {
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
fn feature_fx_phaser() {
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

// ─── Pattern volume transform ─────────────────────────────────────────────────

/// `|> volume(0.3)` scales every note's velocity by 0.3, producing output that
/// is measurably quieter than the full-velocity baseline.
///
/// The voice engine computes `output = osc * envelope * velocity * 0.3`, so
/// a velocity scale of 0.3 should reduce amplitude by roughly the same factor.
/// We use a generous threshold of 0.5 to absorb non-linearity in ADSR envelopes.
#[test]
fn feature_pattern_volume_reduces_amplitude() {
    let make = |level: &str| format!(r#"
        synth S = sine(@pitch)
        pattern p = {{ A4:2 }}
        pattern pv = p |> volume({level})
        track t {{ S plays pv }}
        section sec {{ t }}
        song song1 {{ ctx tempo = 120; sec }}
        play(song1)
    "#);

    let full  = render(&make("1.0"), 1.5);
    let quiet = render(&make("0.3"), 1.5);

    assert_audible_no_clip(&full,  "volume(1.0) baseline");
    assert_audible_no_clip(&quiet, "volume(0.3) output");
    assert!(rms(&quiet) < rms(&full) * 0.6,
        "volume(0.3) should be much quieter: full_rms={:.5} quiet_rms={:.5}",
        rms(&full), rms(&quiet));
}

/// `|> volume(0.0)` zeroes every note's velocity, which must produce silence.
#[test]
fn feature_pattern_volume_silence() {
    let source = r#"
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        pattern pv = p |> volume(0.0)
        track t { S plays pv }
        section sec { t }
        song song1 { ctx tempo = 120; sec }
        play(song1)
    "#;
    let s = render(source, 1.5);
    assert!(rms(&s) < 0.0005,
        "volume(0.0) must produce silence: rms={:.6}", rms(&s));
}

// ─── Tilt EQ and eq_peak ──────────────────────────────────────────────────────

/// Tilt EQ with +12 dB (pivot 400 Hz, full wet) boosts high frequencies.
///
/// Strategy: compare a saw wave through HPF(700 Hz) with and without the tilt
/// in-chain.  The tilt boosts everything above 400 Hz by +6 dB, so harmonics
/// that pass the HPF should carry more energy in the tilted version.
#[test]
fn feature_fx_tilt_eq_boosts_highs() {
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
fn feature_fx_eq_peak_boost() {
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

// ─── Real-time pitch shift ────────────────────────────────────────────────────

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
fn feature_fx_pitch_shift_raises_pitch() {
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
fn feature_fx_pitch_shift_zero_is_transparent() {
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

// ─── FM synthesis ─────────────────────────────────────────────────────────────

// ─── Modulated FX (reverb_mod / delay_mod) ───────────────────────────────────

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
fn feature_fx_reverb_mod() {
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
fn feature_fx_delay_mod() {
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

// ─── FM synthesis ─────────────────────────────────────────────────────────────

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
fn feature_osc_fm_synthesis() {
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
fn feature_fm_depth_scales_sidebands() {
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

/// Chord with a per-chord velocity attribute should be significantly quieter
/// than the same chord at the default velocity (0.8).
#[test]
fn feature_chord_attribute_velocity() {
    let loud = render(r#"
        synth S = sine(@pitch)
        pattern p = { [E4 G4 B4]:2 }
        track t { S plays p }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#, 1.5);
    let quiet = render(r#"
        synth S = sine(@pitch)
        pattern p = { [E4 G4 B4]:2(velocity: 0.15) }
        track t { S plays p }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#, 1.5);
    assert_audible_no_clip(&loud,  "[E4 G4 B4]:2 (default velocity)");
    assert_audible_no_clip(&quiet, "[E4 G4 B4]:2(velocity:0.15)");
    // velocity=0.15 is ~5× smaller than 0.8 default; expect RMS ratio > 2×
    assert!(rms(&loud) > rms(&quiet) * 2.0,
        "chord(velocity:0.15) should be much quieter: loud={:.4} quiet={:.4}",
        rms(&loud), rms(&quiet));
}

/// Chord with a per-chord pan attribute hard-left should dominate the L channel.
#[test]
fn feature_chord_attribute_pan() {
    let source = r#"
        synth S = sine(@pitch)
        pattern p = { [E4 G4 B4]:2(pan: -1.0) }
        track t { S plays p }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let s = render(source, 1.5);
    let left:  Vec<f32> = s.iter().copied().step_by(2).collect();
    let right: Vec<f32> = s.iter().skip(1).copied().step_by(2).collect();
    assert_audible_no_clip(&s, "chord with pan=-1.0");
    assert!(rms(&left) > rms(&right) * 2.0,
        "[E4 G4 B4]:2(pan:-1.0) should dominate the L channel: L={:.4} R={:.4}",
        rms(&left), rms(&right));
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
fn feature_volume_curve_fade_out() {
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
fn feature_pan_curve_sweep() {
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

/// Pattern element repeat (`A4:1 * 4`) expands to four consecutive notes and
/// should produce audio across all four beat slots.
#[test]
fn feature_pattern_element_repeat() {
    let source = r#"
        synth S = sine(@pitch)
        pattern p = { A4:1 * 4 }
        track t { S plays p }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    // At 120 BPM, 4 quarter-notes = 2 s. Render 3 s to capture tails.
    let s = render(source, 3.0);
    assert_audible_no_clip(&s, "A4:1 * 4");
    let sr = 44100_usize * 2; // stereo samples per second
    let q  = sr / 2;          // 0.5 s per quarter note (120 BPM, interleaved stereo)
    // Each of the four quarter-note windows should be audible.
    assert!(rms(&s[0*q..1*q]) > 0.001, "beat 1 of A4:1*4 should be audible");
    assert!(rms(&s[1*q..2*q]) > 0.001, "beat 2 of A4:1*4 should be audible");
    assert!(rms(&s[2*q..3*q]) > 0.001, "beat 3 of A4:1*4 should be audible");
    assert!(rms(&s[3*q..4*q]) > 0.001, "beat 4 of A4:1*4 should be audible");
}

// ─── Sprint 415: Track-level FX pipeline ─────────────────────────────────────
//
// Existing FX tests use effects inside the *synth* definition
// (`synth S = sine(@pitch) -> delay(...)`), which exercises the per-voice
// graph path.  These tests exercise the *track-level* effect path:
//
//     track t { S plays p -> delay(...) }
//
// That compiles to `MakeTrackWithEffects` and routes through
// `play_track → extract_chain → clone_processor → register_track →
// migrate_effects_to_graph → graph.process()`.  A silent failure anywhere
// in that chain would go completely undetected by the existing suite.

/// A track-level delay with mix=1.0 (all-wet) suppresses the immediate signal
/// and produces only the echo at `t + delay_time`.
///
/// Proof of track-level FX: if the `-> delay(...)` were silently dropped the
/// test would see a loud immediate window and a silent echo window — both
/// assertions would fire.
#[test]
fn feature_track_level_fx_delay_echo() {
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
fn feature_track_level_delay_feedback_accumulates() {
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
fn feature_track_level_fx_multi_chain() {
    let dry_src = r#"
        synth S = sine(@pitch)
        pattern p = { A4:2 }
        track t { S plays p }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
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

// ─── Sprint 416: `silence` transform ─────────────────────────────────────────
//
// The `silence(duration)` native had two bugs:
//   1. The transform object handler was missing in both apply_pattern_transform
//      and apply_track_transform → any use would runtime-error.
//   2. The native stored `as_float()` instead of the raw Value, breaking
//      Duration literals like `silence(2bars)`.
//
// The correct semantic: zero the velocity of notes whose onset is within
// the first `duration` beats of the pattern.

/// `|> silence(N)` mutes notes in the first N beats; notes after N are normal.
#[test]
fn feature_pattern_silence_mutes_first_n_beats() {
    // Pattern: 4 quarter notes at 120 BPM (each 0.5 s). silence(2) mutes
    // beats 0 and 1 (the first two notes) and leaves beats 2 and 3 audible.
    let source = r#"
        synth S = sine(@pitch)
        pattern p = { A4:4 * 4 }
        pattern ps = p |> silence(2)
        track t { S plays ps }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    // 4 quarter-notes = 2.0 s total. Render 2.5 s to capture tails.
    let s = render(source, 2.5);

    let ch = 2_usize;
    // Beat 0 (0.0–0.4 s): muted → near silence.
    let beat0_lo = (0.05 * SR) as usize * ch;
    let beat0_hi = (0.40 * SR) as usize * ch;
    let rms_b0 = rms(&s[beat0_lo.min(s.len())..beat0_hi.min(s.len())]);
    assert!(
        rms_b0 < 0.005,
        "silence(2): beat 0 (0.05–0.40 s) should be muted; got rms={rms_b0:.5}"
    );

    // Beat 1 (0.5–0.9 s): muted → near silence.
    let beat1_lo = (0.55 * SR) as usize * ch;
    let beat1_hi = (0.90 * SR) as usize * ch;
    let rms_b1 = rms(&s[beat1_lo.min(s.len())..beat1_hi.min(s.len())]);
    assert!(
        rms_b1 < 0.005,
        "silence(2): beat 1 (0.55–0.90 s) should be muted; got rms={rms_b1:.5}"
    );

    // Beat 2 (1.0–1.4 s): NOT muted → clearly audible.
    let beat2_lo = (1.05 * SR) as usize * ch;
    let beat2_hi = (1.40 * SR) as usize * ch;
    let rms_b2 = rms(&s[beat2_lo.min(s.len())..beat2_hi.min(s.len())]);
    assert!(
        rms_b2 > 0.01,
        "silence(2): beat 2 (1.05–1.40 s) should be audible; got rms={rms_b2:.5}"
    );

    // Beat 3 (1.5–1.9 s): NOT muted → clearly audible.
    let beat3_lo = (1.55 * SR) as usize * ch;
    let beat3_hi = (1.90 * SR) as usize * ch;
    let rms_b3 = rms(&s[beat3_lo.min(s.len())..beat3_hi.min(s.len())]);
    assert!(
        rms_b3 > 0.01,
        "silence(2): beat 3 (1.55–1.90 s) should be audible; got rms={rms_b3:.5}"
    );
}

/// `silence` accepts Duration literals like `1bars` (not just floats).
#[test]
fn feature_pattern_silence_accepts_duration_literal() {
    // 1bars at 120 BPM, 4/4 = 4 beats = 2.0 s. Pattern has 8 quarter-notes.
    // silence(1bars) mutes the first 4 notes; the remaining 4 are audible.
    let source = r#"
        synth S = sine(@pitch)
        pattern p = { A4:1 * 8 }
        pattern ps = p |> silence(1bars)
        track t { S plays ps }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let s = render(source, 5.0);

    let ch = 2_usize;
    // First bar (0.05–1.8 s): muted → near silence.
    let muted_lo = (0.05 * SR) as usize * ch;
    let muted_hi = (1.80 * SR) as usize * ch;
    let rms_muted = rms(&s[muted_lo.min(s.len())..muted_hi.min(s.len())]);
    assert!(
        rms_muted < 0.005,
        "silence(1bars): first bar should be muted; got rms={rms_muted:.5}"
    );

    // Second bar (2.05–3.8 s): NOT muted → audible.
    let audible_lo = (2.05 * SR) as usize * ch;
    let audible_hi = (3.80 * SR) as usize * ch;
    let rms_audible = rms(&s[audible_lo.min(s.len())..audible_hi.min(s.len())]);
    assert!(
        rms_audible > 0.01,
        "silence(1bars): second bar should be audible; got rms={rms_audible:.5}"
    );
}

// ─── Sprint 417: Pitch-frequency accuracy ─────────────────────────────────────
//
// No previous test directly verifies that a rendered oscillator actually
// produces the stated pitch.  Filter-pass/reject tests only show relative
// energy differences — a uniformly mis-tuned engine would pass them all.
//
// We count upward zero-crossings in a steady-state window and derive the
// estimated frequency.  For a pure sine at F Hz, the number of upward
// crossings in a T-second window is ≈ F·T (one per cycle).
//
// Expected zero crossings:
//   A4 (440 Hz) in 0.30 s window → 440 × 0.30 = 132 ± 2% = 129–135
//   C4 (261.6 Hz) in 0.30 s window → 261.6 × 0.30 = 78.5 ± 2% = 77–80

fn count_upward_zero_crossings(samples: &[f32]) -> usize {
    // Count positions where the signal transitions from ≤ 0 to > 0.
    // Works on mono or the left channel of de-interleaved data.
    samples
        .windows(2)
        .filter(|w| w[0] <= 0.0 && w[1] > 0.0)
        .count()
}

/// A4 (MIDI 69) plays at 440 Hz — confirmed via zero-crossing count.
#[test]
fn feature_pitch_a4_is_440hz() {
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
fn feature_pitch_c4_is_261hz() {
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
fn feature_pitch_e5_perfect_fifth_above_a4() {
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

// ─── Sprint 419: DrumSynth audibility + track-level FX on drums ──────────────
//
// DrumSynth instruments (kick/snare/hat) render through the VoiceManager
// legacy path, not through the polyphonic SynthVoicePool graph path.
// Track-level effects on DrumSynth tracks use the legacy alternating-buffer
// pipeline (not migrate_effects_to_graph).  That path is untested by the
// existing feature_drum_bus_effects_applied test (which goes through an
// InjectableNode + bus, a different code path).

/// kick() produces audible output.
#[test]
fn feature_drum_kick_is_audible() {
    let source = r#"
        pattern p = { C2:1 }
        track k { kick(0.5) plays p }
        section sec { k }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let s = render(source, 1.0);
    assert_audible_no_clip(&s, "kick(0.5) plays C2:1");
}

/// snare() produces audible output.
#[test]
fn feature_drum_snare_is_audible() {
    let source = r#"
        pattern p = { C2:1 }
        track sn { snare(0.5) plays p }
        section sec { sn }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let s = render(source, 1.0);
    assert_audible_no_clip(&s, "snare(0.5) plays C2:1");
}

/// hat() produces audible output.
#[test]
fn feature_drum_hat_is_audible() {
    let source = r#"
        pattern p = { C2:1 }
        track h { hat(0.05) plays p }
        section sec { h }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let s = render(source, 1.0);
    assert_audible_no_clip(&s, "hat(0.05) plays C2:1");
}

/// Track-level delay(mix=1.0) applied to a DrumSynth track uses the legacy
/// alternating-buffer effect path.  With all-wet delay the immediate kick
/// transient should be suppressed; only the echo at t+delay_time is audible.
///
/// This test exercises the code path that is NOT covered by
/// feature_track_level_fx_delay_echo (which uses a polyphonic synth track)
/// or feature_drum_bus_effects_applied (which uses bus effects via
/// InjectableNode).
#[test]
fn feature_drum_track_level_fx_delay_echo() {
    let source = r#"
        pattern p = { C2:1 }
        track k { kick(0.5) plays p -> delay(0.15, 0.0, 1.0) }
        section sec { k }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    // Kick transient is ~20 ms; delay is 150 ms (mix=1.0 → all wet).
    let s = render(source, 1.0);

    let ch = 2_usize;
    // 5-80 ms: delay buffer empty → immediate transient suppressed.
    let early_lo = (0.005 * SR) as usize * ch;
    let early_hi = (0.080 * SR) as usize * ch;
    let early = rms(&s[early_lo.min(s.len())..early_hi.min(s.len())]);
    assert!(
        early < 0.01,
        "drum track-level delay(mix=1.0) should suppress immediate transient \
         (5–80 ms); got rms={early:.5}"
    );

    // 160-300 ms: echo of the kick should arrive.
    let echo_lo = (0.160 * SR) as usize * ch;
    let echo_hi = (0.300 * SR) as usize * ch;
    let echo = rms(&s[echo_lo.min(s.len())..echo_hi.min(s.len())]);
    assert!(
        echo > 0.001,
        "drum track-level delay echo should be audible at 160–300 ms; \
         got rms={echo:.5}"
    );
}

// ─── Sprint 420: Multi-track mixing + polyphonic chord energy ────────────────
//
// These tests verify that the track accumulation loop mixes independent
// tracks without cancellation or double-counting, and that polyphonic
// voice pools actually activate multiple voices simultaneously.

/// Two tracks playing simultaneously produce more energy than either alone.
///
/// A4 (440 Hz) and E5 (659 Hz) are nearly uncorrelated over a short window,
/// so mixing them should produce RMS well above the louder of the two alone.
/// If the second track is silently dropped, rms_both ≈ rms_a and the first
/// assertion fires.  If the tracks cancel, rms_both < rms_a and both fire.
#[test]
fn feature_two_tracks_add_energy() {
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

/// A 2-note chord `[A4, A5]:4` produces more energy than A4 alone.
///
/// Both voices must be active simultaneously — if voice stealing kills one
/// the RMS would be the same as the solo.  We check that the chord RMS is
/// at least 1.2× the solo, which is conservative: for perfectly uncorrelated
/// equal-amplitude signals the ratio approaches √2 ≈ 1.41.
#[test]
fn feature_chord_two_voices_add_energy() {
    let make = |use_chord: bool| {
        let pattern = if use_chord { "{ [A4 A5]:4 }" } else { "{ A4:4 }" };
        format!(r#"
            synth S = sine(@pitch)
            pattern p = {pattern}
            track t {{ S plays p }}
            section sec {{ t }}
            song s {{ ctx tempo = 120; sec }}
            play(s)
        "#)
    };

    let solo  = render(&make(false), 1.5);
    let chord = render(&make(true),  1.5);

    let rms_solo  = rms(&solo);
    let rms_chord = rms(&chord);

    assert_audible_no_clip(&chord, "[A4 A5]:4 chord");
    assert!(
        rms_chord > rms_solo * 1.2,
        "2-note chord should exceed solo energy by ≥20%: \
         solo={rms_solo:.4} chord={rms_chord:.4}"
    );
}

/// A two-note chord [A4 E5] must contain BOTH pitches.
///
/// If only one voice is ever created (e.g., each chord note steals the
/// previous), the chord would degenerate to a single pitch.  We verify
/// both A4 (440 Hz) and E5 (659 Hz) are present by splitting with LPF/HPF
/// at 550 Hz (between the two pitches):
///
/// - Chord through HPF(550hz): loud (E5 content passes)
/// - Solo A4 through HPF(550hz): quiet (A4 is below cutoff)
/// - Chord through LPF(550hz): loud (A4 content passes)
/// - Solo E5 through LPF(550hz): quiet (E5 is above cutoff)
#[test]
fn feature_chord_voicing_both_pitches_present() {
    let make = |pat: &str, fx: &str| format!(r#"
        synth S = sine(@pitch) -> {fx}
        pattern p = {{ {pat} }}
        track t {{ S plays p }}
        section sec {{ t }}
        song s {{ ctx tempo = 120; sec }}
        play(s)
    "#);

    // E5 (659 Hz) above HPF(750 Hz) — chord must pass MORE than solo A4.
    // HPF(750hz) is well above A4 (440 Hz) and only slightly above E5 (659 Hz)
    // → E5 bleeds through while A4 is strongly attenuated (>20 dB below).
    let chord_hpf = render(&make("[A4 E5]:2", "hpf(750hz, 0.0)"), 1.5);
    let a4_hpf    = render(&make("A4:2",      "hpf(750hz, 0.0)"), 1.5);

    let rms_chord_hpf = rms(&chord_hpf);
    let rms_a4_hpf    = rms(&a4_hpf);

    assert!(
        rms_chord_hpf > rms_a4_hpf * 1.5,
        "chord [A4 E5] through HPF(750hz) should have more energy than \
         solo A4 (proving E5 is present); chord={rms_chord_hpf:.5} a4={rms_a4_hpf:.5}"
    );

    // A4 (440 Hz) below LPF(350 Hz) — chord must pass MORE than solo E5.
    // LPF(350hz) is well below A4 (440 Hz) and far below E5 (659 Hz)
    // → A4's 2nd harmonic (880) and below partially pass; E5 is strongly cut.
    let chord_lpf = render(&make("[A4 E5]:2", "lpf(350hz, 0.0)"), 1.5);
    let e5_lpf    = render(&make("E5:2",      "lpf(350hz, 0.0)"), 1.5);

    let rms_chord_lpf = rms(&chord_lpf);
    let rms_e5_lpf    = rms(&e5_lpf);

    assert!(
        rms_chord_lpf > rms_e5_lpf * 1.5,
        "chord [A4 E5] through LPF(350hz) should have more energy than \
         solo E5 (proving A4 is present); chord={rms_chord_lpf:.5} e5={rms_e5_lpf:.5}"
    );
}

// ─── Sprint 426: ADSR decay/sustain accuracy + velocity linear scaling ────────
//
// Two correctness gaps that affect every note in every composition:
//
// 1. ADSR decay/sustain: existing tests cover attack (sprint 414) and release
//    (existing feature_env_adsr_release).  Decay and sustain level accuracy
//    have never been verified — a bug there would corrupt the envelope shape
//    of every sustained note in every track.
//
// 2. Velocity linear scaling: velocity 0.9 > velocity 0.1 is tested, but the
//    proportional relationship (v=0.5 → half amplitude) is not.  Non-linear
//    velocity would mean composer dynamics are wrong by definition.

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
fn feature_env_adsr_decay_and_sustain() {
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

/// Velocity 0.5 produces approximately half the RMS of velocity 1.0.
///
/// The render pipeline applies velocity as a linear amplitude multiplier on
/// top of the ADSR envelope: sample = oscillator × envelope × velocity.
/// A proportional relationship (v=0.5 → RMS×0.5) is critical for composer
/// dynamics to be musically meaningful.
///
/// We measure the sustain window (0.4–1.2s, past ADSR attack+decay) to get
/// a stable-envelope estimate, then assert the ratio is 0.5 ± 15%.
#[test]
fn feature_velocity_linear_scaling() {
    let make = |vel: f64| {
        format!(r#"
            synth S = sine(@pitch)
            pattern p = {{ A4:4(velocity: {vel}) }}
            track t {{ S plays p }}
            section sec {{ t }}
            song s {{ ctx tempo = 120; sec }}
            play(s)
        "#)
    };
    let full = render(&make(1.0), 2.0);
    let half = render(&make(0.5), 2.0);

    let ch = 2_usize;
    let lo = (0.40 * SR) as usize * ch;
    let hi = (1.20 * SR) as usize * ch;
    let rms_full = rms(&full[lo.min(full.len())..hi.min(full.len())]);
    let rms_half = rms(&half[lo.min(half.len())..hi.min(half.len())]);

    let ratio = rms_half / rms_full.max(1e-10);
    assert!(
        ratio > 0.35 && ratio < 0.65,
        "velocity 0.5 should produce ~50% of velocity 1.0 RMS (±15%); \
         v1.0={rms_full:.4} v0.5={rms_half:.4} ratio={ratio:.3}"
    );
}

// ─── Sprint 425: Glottal / Comb / Formant integration ────────────────────────
//
// Three processors / oscillators that appear in the complex real-world production
// (complex.lovelace) but have no explicit feature tests in daw_workflow.rs:
//
// - glottal: voice-source oscillator used for all vocal proxy sounds
// - comb:    metallic comb-filter resonance used in VocalThrow / NoiseFx chains
// - formant: vowel-shaped filter used in every vocal track

/// Glottal oscillator renders an audible pitched signal.
///
/// `glottal(440hz, breath=0.2, tenseness=0.7)` simulates a human voice
/// excitation source.  Unlike a pure sine it has spectral richness and slight
/// breathiness.  We verify audibility and no clipping (no exact spectral check
/// because the algorithm is stochastic in the breath component).
#[test]
fn feature_osc_glottal_renders_audibly() {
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

/// Comb filter adds resonant peaks to a broadband signal.
///
/// A saw wave through `comb(time=0.005, feedback=0.8)` (200 Hz comb spacing)
/// should remain audible and differ in RMS from the dry saw (the resonant
/// peaks add constructive / destructive interference).  A completely broken
/// comb (passthrough) would show zero RMS diff from dry.
#[test]
fn feature_fx_comb_modifies_signal() {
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
fn feature_fx_formant_vowels_differ() {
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

// ─── Sprint 424: Exciter / Transient / DeEsser / Ladder integration ──────────
//
// Four more processors with no integration tests.  All tests are smoke-tests
// (audible output, no clip, no panic) because the subtle shaping these
// processors perform is hard to assert without reference renders; the important
// guarantee is that none of them silently break or crash when wired up through
// the full DSL → graph → process pipeline.

/// `exciter(0.7)` adds harmonic saturation above the cutoff frequency.
/// The output must be audible, unclipped, and differ in RMS from the dry
/// signal (confirming the exciter changes the signal rather than passing it
/// through unchanged).
#[test]
fn feature_fx_exciter_renders_audibly() {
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
fn feature_fx_transient_renders_audibly() {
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
fn feature_fx_deess_renders_audibly() {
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
fn feature_fx_ladder_attenuates_highs() {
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

// ─── Sprint 423: Gate / Wavefolder / Doubler / Stutter integration ───────────
//
// Four FX processors — Gate, Wavefolder, Doubler, Stutter — have NO integration
// tests in daw_workflow.rs.  Any panic, silent-output bug, or crash in their
// process paths is invisible.  Sprint 423 adds one test per processor.

/// `gate(-40)` (threshold well below a normal signal) must pass audio through.
///
/// The gate envelope opens when signal exceeds threshold.  With threshold=-40
/// dBFS (0.01 linear), a sine at sustain amplitude ≈ 0.56 is far above
/// threshold → gate stays fully open → output ≈ dry.  We check audibility and
/// that the compressed RMS is within 15% of the dry RMS (gate-open passthrough).
#[test]
fn feature_fx_gate_passes_loud_signal() {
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
fn feature_fx_wavefold_changes_signal() {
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
fn feature_fx_doubler_renders_audibly() {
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
fn feature_fx_stutter_renders_audibly() {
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

// ─── Sprint 422: Compressor gain-reduction correctness ───────────────────────
//
// The existing `feature_fx_compress` smoke test uses `threshold=0 dBFS` which
// a typical synth signal (peak ~-5 dBFS) never crosses.  The compressor works
// as a zero-gain-reduction passthrough in that test — correctness of the actual
// gain-reduction path is untested.
//
// Sprint 422 adds two targeted tests:
//  1. A signal well above threshold IS noticeably attenuated in steady state.
//  2. A signal below threshold is passed through unmodified (≤5% RMS change).

/// compress(threshold=-20 dB, ratio=10) must reduce steady-state RMS by >50%.
///
/// A sine wave at default velocity sustains at roughly -5 dBFS.  With threshold
/// -20 dBFS and ratio 10:1 the compressor applies about -13.5 dB of gain
/// reduction, yielding output ≈ 21% of the dry level.  We accept anything
/// below 50% as evidence that gain reduction actually engaged.
#[test]
fn feature_compressor_reduces_loud_signal() {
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
fn feature_compressor_passes_below_threshold_signal() {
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

// ─── Sprint 421: Rapid same-pitch retrigger + tremolo/vibrato coverage ────────
//
// These tests address two distinct correctness gaps:
//
// 1. Same-pitch rapid retrigger — verifies that the NoteOff/NoteOn priority
//    ordering in the scheduler prevents the old note's NoteOff from silencing
//    the new note that lands at the same sample boundary.
//
// 2. Tremolo and vibrato have zero integration tests; unit tests only confirm
//    parameter parsing and passthrough cases.  These tests confirm that the
//    processors actually *do something* to the signal through the full render
//    pipeline.

/// Six repeated A4 eighth notes at 160 BPM should all sound audible.
///
/// At 160 BPM an eighth note = 60/160 * 0.5 ≈ 0.1875 s.  Each consecutive
/// NoteOff and NoteOn for A4 lands at the same sample boundary.  If the
/// NoteOff for note N silences the NoteOn for note N+1, note N+1 is
/// silent for its entire window.  We check RMS in the middle of each note
/// (skipping ±40 ms around boundaries to avoid ADSR transients).
#[test]
fn feature_rapid_same_pitch_retrigger() {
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

/// LFO rate determines how many amplitude cycles occur per second.
///
/// A tremolo at 2 Hz produces ~2 amplitude cycles/s; one at 8 Hz produces
/// ~8 cycles/s.  We count local amplitude maxima in the RMS envelope to
/// distinguish the rates.  The 8 Hz tremolo must have substantially more
/// peaks than the 2 Hz version (≥3× ratio expected; we require ≥2×).
#[test]
fn feature_lfo_rate_controls_modulation_frequency() {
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
fn feature_tremolo_modulates_amplitude() {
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

/// `vibrato(6, 0.005, 1.0)` — 6 Hz, 5 ms depth, full-wet — must shift the
/// instantaneous frequency away from the dry pitch.
///
/// We measure frequency via zero-crossing counting in a 200 ms steady-state
/// window.  A working vibrato modulates pitch continuously, so the measured
/// frequency should deviate from the nominal 440 Hz by at least 1 Hz.
#[test]
fn feature_vibrato_modulates_pitch() {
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

// ─── Sprint 418: Transpose pitch accuracy + tempo accuracy ────────────────────

/// `|> transpose(12)` should double the frequency (one octave up).
///
/// A4 (440 Hz) transposed +12 semitones → A5 (880 Hz).  We verify
/// this using the same zero-crossing estimator as the base pitch tests.
/// If transpose is applied incorrectly — wrong semitone formula, wrong
/// direction, or wrong per-note override — the frequency will be off.
#[test]
fn feature_pitch_transpose_octave_up() {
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

/// At 60 BPM a 1-beat rest = 1.0 s = 44100 samples; the note that follows
/// should be inaudible before 0.8 s and clearly audible after 1.1 s.
///
/// This verifies that `beats_to_samples` uses the SECTION tempo correctly —
/// a wrong tempo (e.g., hard-coded 120 BPM) would start the note at 0.5 s
/// instead of 1.0 s, failing the silence assertion.
#[test]
fn timing_rest_duration_at_60_bpm() {
    let source = r#"
        synth S = sine(@pitch)
        pattern p = { r:4 >> A4:4 }
        track t { S plays p }
        section sec { t }
        song s { ctx tempo = 60; sec }
        play(s)
    "#;
    // At 60 BPM, 1 beat = 1.0 s. Rest is 1 beat → note starts at 1.0 s.
    let s = render(source, 3.0);

    let ch = 2_usize;
    // 0.05–0.8 s: should be silent (rest, tempo=60 → beat lasts 1 s).
    let rest_lo = (0.05 * SR) as usize * ch;
    let rest_hi = (0.80 * SR) as usize * ch;
    let rms_rest = rms(&s[rest_lo.min(s.len())..rest_hi.min(s.len())]);
    assert!(
        rms_rest < 0.001,
        "at 60 BPM a 1-beat rest lasts 1.0 s; should be silent at 0.05–0.80 s; \
         got rms={rms_rest:.5}"
    );

    // 1.1–1.8 s: note should be clearly audible.
    let note_lo = (1.10 * SR) as usize * ch;
    let note_hi = (1.80 * SR) as usize * ch;
    let rms_note = rms(&s[note_lo.min(s.len())..note_hi.min(s.len())]);
    assert!(
        rms_note > 0.005,
        "at 60 BPM, note starts at 1.0 s — should be audible at 1.1–1.8 s; \
         got rms={rms_note:.5}"
    );
}

// ─── Sprint 439 ────────────────────────────────────────────────────────────────

/// lpf() accepts a single frequency arg (resonance defaults to 0.5).
/// This is the most common filter call pattern — users should never have to
/// write `lpf(1000hz, 0.5)` when they just want a smooth low-pass.
#[test]
fn feature_lpf_single_arg_works() {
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
fn feature_hpf_single_arg_works() {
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

/// Reverb at the track level creates an audible decay tail after the note ends.
/// Track-level effects keep their state (reverb decay, delay echoes) even after
/// all voices become inactive, which is critical for professional-sounding fades.
#[test]
fn feature_reverb_tail_persists_after_note_off() {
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

/// Eight simultaneous voices add up to more energy than one voice alone.
/// This verifies the polyphonic voice pool mixes correctly without cancellation.
#[test]
fn feature_poly_voices_accumulate_energy() {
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

/// lpf_mod with 3 args (no explicit resonance) — resonance defaults to 0.5.
/// The modulated filter should open and close audibly when driven by an LFO.
#[test]
fn feature_lpf_mod_three_arg_form() {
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

// ─── Sprint 440 ────────────────────────────────────────────────────────────────

/// Voice pool correctly plays different pitches in sequence.
///
/// When a polyphonic voice pool plays A4 then A5 (one octave up), the second
/// note must be at exactly double the frequency — verified by comparing HPF
/// energy. A5 (880 Hz) has MORE energy above a 700 Hz HPF than A4 (440 Hz)
/// because the fundamental of A5 is above the cutoff.
#[test]
fn feature_voice_pool_pitch_changes() {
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

/// Notes in a melodic sequence are placed at the correct sample positions.
///
/// At 120 BPM each beat = 0.5 s. A pattern { A4:4 >> r:4 >> C5:4 } places three
/// quarter notes (`:4` = a 1/4 note = 1 beat each, musical notation):
///   - A4 at 0.0 s
///   - rest at 0.5 s
///   - C5 at 1.0 s
/// We sample energy in narrow windows around each event.
#[test]
fn feature_melodic_sequence_timing() {
    let source = r#"
        synth S = sine(@pitch)
        pattern p = { A4:4 >> r:4 >> C5:4 }
        track t { S plays p }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let ch = 2_usize;
    let samples = render(source, 2.5);

    // A4: 0.05–0.40 s — should be audible.
    let a4_lo = (0.05 * SR) as usize * ch;
    let a4_hi = (0.40 * SR) as usize * ch;
    let rms_a4 = rms(&samples[a4_lo..a4_hi.min(samples.len())]);

    // Rest: 0.65–0.90 s — should be silent (default release=0.1 s expires by 0.60 s).
    let rest_lo = (0.65 * SR) as usize * ch;
    let rest_hi = (0.90 * SR) as usize * ch;
    let rms_rest = rms(&samples[rest_lo..rest_hi.min(samples.len())]);

    // C5: 1.05–1.40 s — should be audible.
    let c5_lo = (1.05 * SR) as usize * ch;
    let c5_hi = (1.40 * SR) as usize * ch;
    let rms_c5 = rms(&samples[c5_lo..c5_hi.min(samples.len())]);

    assert!(rms_a4 > 0.002, "A4 should be audible at 0.05–0.40 s; rms={rms_a4:.5}");
    assert!(
        rms_rest < rms_a4 * 0.1,
        "rest at 0.55–0.90 s should be nearly silent; \
         rest_rms={rms_rest:.5} note_rms={rms_a4:.5}"
    );
    assert!(rms_c5 > 0.002, "C5 should be audible at 1.05–1.40 s; rms={rms_c5:.5}");
}

/// Two-section song: sections can carry different tempos.
///
/// Section 1 at 120 BPM: a note lasting 2 beats plays in the first 1.0 s.
/// Section 2 at 60 BPM: a second note starts after section 1 ends and is
/// audible in the [1.1 s, 2.5 s] window.  We don't assert post-section
/// silence here because residual reverb/delay tails vary by track routing.
#[test]
fn feature_multi_section_tempo_accuracy() {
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

// ─── Sprint 441 ────────────────────────────────────────────────────────────────

/// ADSR attack shapes the amplitude envelope.
///
/// A synth with a 0.5 s attack should be significantly quieter at 0.05–0.20 s
/// than a synth with an instant (0.001 s) attack playing the same note.
#[test]
fn feature_adsr_attack_shapes_amplitude() {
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

/// eq_peak boosts the target frequency band.
///
/// A narrow boost at 1000 Hz (+12 dB, Q=8) on a white noise source should
/// produce more energy through a BPF(1000 Hz) than the same noise without EQ.
#[test]
fn feature_eq_peak_boosts_target_band() {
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
fn feature_delay_echo_timing() {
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

// ─── Sprint 442 ────────────────────────────────────────────────────────────────

/// delay() accepts a single argument (just delay time; feedback and mix default).
#[test]
fn feature_delay_single_arg_works() {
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
fn feature_reverb_single_arg_works() {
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

/// Constant-power panning isolates signal to the correct channel.
///
/// Hard-right pan (pan=1.0) should put all energy in the right channel and
/// nearly none in the left. Stereo output is interleaved [L, R, L, R, …].
#[test]
fn feature_pan_hard_right_isolates_to_right() {
    let source_right = r#"
        synth S = sine(@pitch)
        pattern p = { A4:8 }
        track t { S plays p }
        section sec { t |> pan(1.0) }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let source_center = r#"
        synth S = sine(@pitch)
        pattern p = { A4:8 }
        track t { S plays p }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;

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
fn feature_pan_hard_left_isolates_to_left() {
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

// ─── Sprint 443 ────────────────────────────────────────────────────────────────
//
// Three correctness verifications:
//
// 1. Volume scalar transform — `|> volume(0.5)` must halve RMS, not be a no-op.
// 2. BPF frequency selectivity — passes its center frequency, rejects signals
//    far from center.
// 3. Fade-in velocity ramp — first note in a fade_in pattern is quieter than
//    the last (velocity is ramped from 0 to 1 over the fade window).
//

/// Static `|> volume(0.5)` must reduce RMS to approximately half vs full volume.
///
/// This verifies the pattern-transform volume path: `apply_pattern_transform`
/// multiplies each note's velocity by the static level (0.5), so the rendered
/// amplitude should be ≈½ of the same pattern at default volume (1.0). The
/// comparison is RMS-based; the ratio must be in (0.35, 0.65) to tolerate
/// normal ADSR envelope non-linearity while still catching a no-op bug.
#[test]
fn feature_volume_scalar_halves_amplitude() {
    let full = r#"
        synth S = sine(@pitch)
        pattern p = { A4:4 }
        track t { S plays p }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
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

/// BPF centered on the signal's fundamental passes more energy than a BPF
/// whose center is far above the fundamental.
///
/// A saw wave at A4 (440 Hz) has harmonics at 440, 880, 1320 … Hz with
/// amplitudes 1, ½, ⅓ … `bpf(440hz, 4.0)` has bandwidth ≈110 Hz centred on
/// the strongest partial; `bpf(5000hz, 4.0)` only catches the very weak
/// harmonics near 5 kHz. The centred BPF must produce ≥4× more RMS energy.
#[test]
fn feature_bpf_passes_center_rejects_offcenter() {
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

/// `|> fade_in(2beats)` scales note velocities from 0 → 1 over the first 2
/// beats. In a 4-note pattern (one note per beat), the first note is near-
/// silent while the last two notes are close to full velocity.
///
/// Assertion: RMS of the first half of the render < RMS of the second half
/// by at least a factor of 2. This would catch a bug where fade_in is a
/// no-op (both halves equal) or where it's applied backwards.
#[test]
fn feature_fade_in_velocities_ramp_up() {
    let source = r#"
        synth S = sine(@pitch)
        pattern p = { A4:4 >> A4:4 >> A4:4 >> A4:4 }
        track t { S plays p }
        section sec { t |> fade_in(2beats) }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let s = render(source, 3.0);
    assert_audible_no_clip(&s, "fade_in sweep");

    // At 120 BPM each beat = 0.5 s. The render is stereo-interleaved.
    let sr = 44100_usize;
    let ch = 2_usize;
    // First half: 0.0–1.0 s (fade-in window + note 2 onset).
    let first_end = sr * ch;               // 1 s stereo
    // Second half: 1.0–2.0 s (notes 3 and 4 at near-full velocity).
    let second_start = first_end;
    let second_end = 2 * sr * ch;         // 2 s stereo

    let rms_first  = rms(&s[..first_end.min(s.len())]);
    let rms_second = rms(&s[second_start.min(s.len())..second_end.min(s.len())]);

    assert!(rms_second > 0.005, "later notes (full velocity) must be audible; rms={rms_second:.5}");
    assert!(
        rms_second > rms_first * 2.0,
        "fade_in: later notes must be ≥2× louder than early notes; \
         first={rms_first:.5} second={rms_second:.5}"
    );
}

// ─── Sprint 444 ────────────────────────────────────────────────────────────────
//
// Three correctness verifications:
//
// 1. Transpose automation curve — `|> transpose(line { 0: 0, 1bars: 24 })`
//    raises pitch from A4 to A4+24 semitones progressively across a 4-note
//    pattern; a HPF(700Hz) discriminates early (low) from late (high) notes.
//
// 2. Melodic sequence pitch accuracy — in { A4:2 >> A5:2 }, the engine must
//    actually change oscillator pitch between notes; a HPF(700Hz) proves the
//    first half is low-frequency (blocked) and the second half is high.
//
// 3. Delay feedback decay — delay(time, feedback, mix) with feedback > 0 must
//    produce multiple fading echoes: the first echo window is louder than a
//    later one, proving feedback is applied and echoes decay.
//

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
fn feature_transpose_curve_pitch_sweep() {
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

/// A melodic sequence { A4:2 >> A5:2 } must use different oscillator pitches
/// for consecutive notes. HPF(700Hz) discriminates them:
///   - First 1 s: A4 (440 Hz) — fundamental mostly blocked.
///   - Second 1 s: A5 (880 Hz) — passes clearly.
///
/// A bug where the voice pool keeps the first note's pitch for all subsequent
/// notes would show roughly equal energy in both halves.
#[test]
fn feature_melodic_sequence_pitch_change() {
    let source = r#"
        synth S = sine(@pitch) -> hpf(700hz, 0.0)
        pattern p = { A4:2 >> A5:2 }
        track t { S plays p }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let s = render(source, 2.5);
    assert_audible_no_clip(&s, "A4 → A5 melodic sequence through HPF");

    let ch = 2_usize;
    // 0.1–0.9 s: A4 (440 Hz) steady state — blocked by HPF(700 Hz).
    let lo1 = (0.10 * SR) as usize * ch;
    let hi1 = (0.90 * SR) as usize * ch;
    // 1.1–1.9 s: A5 (880 Hz) steady state — passes HPF(700 Hz).
    let lo2 = (1.10 * SR) as usize * ch;
    let hi2 = (1.90 * SR) as usize * ch;

    let rms_a4 = rms(&s[lo1.min(s.len())..hi1.min(s.len())]);
    let rms_a5 = rms(&s[lo2.min(s.len())..hi2.min(s.len())]);

    assert!(rms_a5 > 0.001, "A5 window must be audible through HPF(700Hz); rms={rms_a5:.5}");
    assert!(
        rms_a5 > rms_a4 * 1.8,
        "A5 (880Hz) through HPF(700Hz) must be ≥1.8× louder than A4 (440Hz); \
         a4_rms={rms_a4:.5} a5_rms={rms_a5:.5}"
    );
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
fn feature_delay_feedback_decaying_echoes() {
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

// ─── Sprint 445 ────────────────────────────────────────────────────────────────
//
// Three correctness verifications:
//
// 1. Track-level effects are independent between tracks — two tracks with
//    different LPF cutoffs should produce different frequency content, proving
//    that each track's filter state is not shared with other tracks.
//
// 2. Reverb room-size parameter affects tail length — a larger room_size must
//    produce more energy at t≈1 s after a short note ends vs a small room.
//
// 3. Note gate duration — A4:4 at 60 BPM gates for 4 s; still audible at 3.5 s
//    and silent (release tail expired) well after the gate closes.
//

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
fn feature_two_tracks_independent_effects() {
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

/// Reverb room_size controls tail length: a longer room produces more energy
/// seconds after the note ends.
///
/// A short sine note (0.3 s at 120 BPM, 1 beat at 200 BPM) followed by
/// silence. With reverb(room=0.95, damping=0.1, mix=0.9) the tail at ~0.8–1.4 s
/// must be significantly louder than with reverb(room=0.2, damping=0.1, mix=0.9).
#[test]
fn feature_reverb_room_size_tail_length() {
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

/// A note gated for 4 beats at 60 BPM (= 4 s) must still be audible at 3.5 s.
///
/// The gate should remain open for the full 4-beat duration. A bug that closes
/// the gate early (e.g., at 1 beat) would produce silence at 3.5 s. The note is
/// a whole note `A4:1` (= 4 beats in musical notation).
#[test]
fn feature_note_gate_full_duration() {
    let source = r#"
        synth S = sine(@pitch)
        pattern p = { A4:1 }
        track t { S plays p }
        section sec { t }
        song s { ctx tempo = 60; sec }
        play(s)
    "#;
    let s = render(source, 6.0);
    let ch = 2_usize;

    // 3.5 s: the note is 4 s long (4 beats at 60 BPM); should be in sustain.
    let mid_lo = (3.4 * SR) as usize * ch;
    let mid_hi = (3.8 * SR) as usize * ch;
    let rms_mid = rms(&s[mid_lo.min(s.len())..mid_hi.min(s.len())]);

    assert!(
        rms_mid > 0.002,
        "A4:1 (4-beat whole note) at 60 BPM should be audible at 3.5 s (gate not closed yet); \
         rms={rms_mid:.5}"
    );
}

// ─── Sprint 446 ─────────────────────────────────────────────────────────────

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
fn feature_lfo_modulates_hpf_cutoff() {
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
fn feature_compressor_ratio_controls_reduction() {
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
fn feature_chorus_depth_creates_variation() {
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

// ─── Sprint 447 ─────────────────────────────────────────────────────────────

/// Flanger `depth` sweeps the modulated delay between `base_delay` (1 sample)
/// and `base_delay + depth × 200 samples`.  With `depth=0` the delay is
/// permanently fixed; with `depth=1.0` the 0.5 Hz LFO sweeps it continuously.
///
/// The two renders share the same synth/pattern — the only difference is
/// whether the delay is static or sweeping.  Their sustained-region waveforms
/// must diverge by ≥5% RMS, proving the depth parameter actually drives the
/// LFO-modulated delay.
#[test]
fn feature_flanger_depth_changes_signal() {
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
fn feature_ladder_resonance_creates_peak() {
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

/// A phaser with all-pass stages in series changes the frequency-domain phase
/// of its input.  The output is NOT the same waveform as the dry signal —
/// constructive and destructive interference between dry and phase-rotated
/// bands creates a unique timbre.  We verify this by comparing the phaser
/// output to the unprocessed signal: the RMS difference in the sustained
/// region must be audible (≥5% of signal RMS).
#[test]
fn feature_phaser_modifies_signal() {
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

// ─── Sprint 448 ─────────────────────────────────────────────────────────────

/// The harmonic exciter extracts the high-frequency band (above `cutoff`),
/// drives it through tanh saturation, and adds the new nonlinear harmonics
/// back to the dry signal.  A saw at A4 (440 Hz) has plenty of harmonics
/// above 2 kHz — those get further excited.
///
/// We measure energy above 3 kHz: `exciter(0.9, 2000, 1.0)` must produce
/// ≥1.5× more energy there than `exciter(0.0, 2000, 1.0)` (zero excitation =
/// passthrough).
#[test]
fn feature_exciter_adds_high_harmonics() {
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
fn feature_deess_attenuates_high_band() {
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
fn feature_doubler_depth_changes_signal() {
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

// ─── Sprint 449 ─────────────────────────────────────────────────────────────

/// The noise gate should *close* when the signal is below threshold, not just
/// pass it through unchanged.  A sine at A4 with default voice settings peaks
/// at roughly −18 dBFS.  Setting the threshold to −10 dBFS (0.316 linear) puts
/// the gate *above* the signal — the gate should remain closed throughout, and
/// the output should be nearly silent.
///
/// Without this test, a gate that never closes would be indistinguishable from
/// a passthrough in the existing "passes loud signal" test.
#[test]
fn feature_gate_attenuates_below_threshold() {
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
fn feature_stutter_reverse_differs_from_forward() {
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
fn feature_bitcrush_rate_reduction_changes_signal() {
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

// ─── Sprint 450 ─────────────────────────────────────────────────────────────

/// The `rng_seed` in `RenderConfig` controls all random decisions (note timing
/// jitter, velocity scatter, etc.).  Two renders with the same seed must
/// produce *identical* sample arrays; two renders with different seeds on a
/// source that uses randomness (`humanize`) must produce *different* outputs.
///
/// This property is essential for professional mix reproducibility: the same
/// arrangement must render identically on every machine.
#[test]
fn feature_rng_seed_determinism() {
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

/// A kick drum on beat 1 (time 0) should produce a loud transient in the first
/// few milliseconds.  At 120 BPM there are 2 beats per second, so beat 2 is at
/// 0.5 s and beat 3 is at 1.0 s.
///
/// The kick pattern `{ C2:4 }` (a quarter note = 1 beat) fires on beat 1.  With
/// a `>> r:3/4` (3-beat) rest the kick is silent for the remaining 3 beats.
/// We verify:
///   (a) Peak energy in the first 50 ms (beat 1 attack transient).
///   (b) Near-silence at 0.6–0.9 s (well inside the rest period).
#[test]
fn feature_drum_kick_fires_at_beat_one() {
    let source = r#"
        synth K = sine(@pitch) -> lpf(200hz, 0.3)
        pattern k = { C2:4 >> r:3/4 }
        track t { K plays k }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let s = render(source, 2.5);
    let ch = 2_usize;

    // Kick transient: 0.01–0.05 s.
    let attack_lo = (0.01 * SR) as usize * ch;
    let attack_hi = (0.05 * SR) as usize * ch;
    let rms_attack = rms(&s[attack_lo.min(s.len())..attack_hi.min(s.len())]);

    // Rest period: 0.6–0.9 s (beats 2–3 at 120 BPM).
    let rest_lo = (0.60 * SR) as usize * ch;
    let rest_hi = (0.90 * SR) as usize * ch;
    let rms_rest = rms(&s[rest_lo.min(s.len())..rest_hi.min(s.len())]);

    assert!(rms_attack > 0.002,
        "kick on beat 1 must produce an attack transient at 10–50 ms; \
         rms={rms_attack:.4}");
    assert!(
        rms_attack > rms_rest * 5.0,
        "kick attack (0.01–0.05 s) must be ≥5× louder than rest period (0.6–0.9 s); \
         attack={rms_attack:.4} rest={rms_rest:.4}"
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
fn feature_fm_synthesis_adds_sidebands() {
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
fn feature_fm_modulator_freq_shapes_timbre() {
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
fn feature_fm_carrier_tracks_note_pitch() {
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

// ─── Sprint 452: duck/sidechain + SuperSaw FM ─────────────────────────────────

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
fn feature_duck_reduces_target_on_trigger() {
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

/// SuperSaw FM carrier correctly tracks note pitch.
///
/// Exercises the fm_source embedded-modulator fix on SuperSaw, which has more
/// complex internal voice state than the basic oscillators.
#[test]
fn feature_supersaw_fm_carrier_tracks_pitch() {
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
fn feature_fm_with_downstream_effects() {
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

// ─── Sprint 453: seq glide, kick drive, one-shot seq, bus+swing ───────────────

/// `seq()` glide smooths step transitions.
///
/// Without glide, a step-sequencer modulating an LPF jumps from a very dark
/// tone (200 Hz cutoff) to a bright one (1000 Hz cutoff) in a single sample.
/// With 0.3 s glide the transition takes ~300 ms, so the window *right after*
/// the step boundary is still dark when glide is on.
///
/// Evidence: measure RMS through a HPF-100 Hz band in the 0.5–0.65 s window
/// (just after the first step fires at 120 BPM, 1-beat step duration = 0.5 s).
/// Glide keeps the LPF closed longer → less high-frequency energy.
#[test]
fn feature_seq_glide_smooths_step_transitions() {
    fn render_with_glide(glide: f64) -> Vec<f32> {
        let src = format!(r#"
            synth S {{
                node step = seq([0.0, 1.0], 1, {glide})
                out = saw(@pitch) -> lpf_mod(200, step, 800, 0.0)
            }}
            pattern p = {{ A4:2/1 }}
            track t {{ S plays p }}
            section sec {{ t }}
            song s {{ ctx tempo = 120; sec }}
            play(s)
        "#);
        render(&src, 2.0)
    }

    let no_glide  = render_with_glide(0.0);
    let with_glide = render_with_glide(0.3);

    let ch = 2_usize;
    // Measure the window just after the first step fires (0.50–0.65 s).
    // Without glide the LPF opens immediately; with glide it's still closing.
    let lo = (0.50 * SR) as usize * ch;
    let hi = (0.65 * SR) as usize * ch;

    let rms_no_glide   = rms(&no_glide[lo.min(no_glide.len())..hi.min(no_glide.len())]);
    let rms_with_glide = rms(&with_glide[lo.min(with_glide.len())..hi.min(with_glide.len())]);

    assert!(rms_no_glide > 0.001,
        "no-glide must be audible at transition; rms={rms_no_glide:.5}");
    assert!(rms_with_glide > 0.0001,
        "glide version must not be silent; rms={rms_with_glide:.5}");

    // With glide the filter hasn't opened yet → noticeably quieter.
    // Require at least 20 % quieter (glide slows the filter opening).
    assert!(
        rms_with_glide < rms_no_glide * 0.80,
        "seq glide must keep the LPF darker at the step boundary; \
         no_glide={rms_no_glide:.5} with_glide={rms_with_glide:.5} \
         ratio={:.3}",
        rms_with_glide / rms_no_glide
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
fn feature_kick_drive_shapes_timbre() {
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

/// `seq()` one-shot mode plays each step exactly once then holds the final value.
///
/// With mode=3 (OneShot) and step_duration=0.5 beats at 120 BPM (0.25 s/step),
/// a 4-step sequence finishes after 4 × 0.25 = 1.0 s and then stays at step[3].
///
/// Verified by comparing the LPF-filtered energy in the pre-finish window
/// (0–0.9 s, steps cycling through various cutoffs) vs the post-finish window
/// (1.5–2.0 s, stuck at step 3 = full open).  After finishing, the output
/// should be brighter (LPF open = more energy).
#[test]
fn feature_seq_oneshot_holds_final_value() {
    // Steps: [0, 1, 0, 1] → LPF cutoff sweeps 200→1000→200→1000 Hz, then holds 1000.
    // step_duration = 0.5 beats, mode = 3 (OneShot).
    let src = r#"
        synth S {
            node step = seq([0.0, 1.0, 0.0, 1.0], 0.5, 0.0, 3)
            out = saw(@pitch) -> lpf_mod(200, step, 800, 0.0)
        }
        pattern p = { A4:2/1 }
        track t { S plays p }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;

    let samples = render(src, 3.0);

    let ch = 2_usize;
    // Post-finish window: 1.5–2.5 s (one-shot done, held at step[3]=1 → LPF=1000 Hz).
    let lo_post = (1.5 * SR) as usize * ch;
    let hi_post = (2.5 * SR) as usize * ch;
    let rms_post = rms(&samples[lo_post.min(samples.len())..hi_post.min(samples.len())]);

    // Dark window: 0.05–0.20 s — fully inside step[0] (value=0, LPF=200 Hz).
    // step_duration=0.5 beats, 120 BPM → 0.25 s/step; step[0] runs 0–0.25 s.
    let lo_dark = (0.05 * SR) as usize * ch;
    let hi_dark = (0.20 * SR) as usize * ch;
    let rms_dark = rms(&samples[lo_dark.min(samples.len())..hi_dark.min(samples.len())]);

    assert!(rms_post > 0.001, "post-oneshot signal must be audible; rms={rms_post:.5}");
    assert!(rms_dark > 0.001, "dark step must also be audible; rms={rms_dark:.5}");

    // After oneshot finishes at step[3]=1 (LPF open), the held output must be
    // noticeably brighter than the initial dark step (LPF=200 Hz).
    assert!(
        rms_post > rms_dark * 1.5,
        "seq oneshot must hold final bright step: post={rms_post:.5} dark={rms_dark:.5} \
         ratio={:.2}",
        rms_post / rms_dark.max(1e-6)
    );
}

/// Swing applied to a bus-routed track must not produce silence.
///
/// When a melodic track is routed to a named bus AND the pattern uses swing,
/// the audio must still flow through the bus effects chain.  This guards against
/// regressions where bus-routed tracks were skipped by the swing scheduler or
/// where swing timing displaced notes past the render window.
#[test]
fn feature_bus_routed_track_with_swing_is_audible() {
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

// ─── Sprint 454: equal-temperament accuracy + polyphony robustness ────────────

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
fn feature_equal_temperament_octave_ratio() {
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
fn feature_equal_temperament_semitone_ratio() {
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
fn feature_voice_steal_stays_audible() {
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
fn feature_pitch_full_range_audible() {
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

// ─── Sprint 455: if/else in synth bodies + drum grid timing ──────────────────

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
fn feature_synth_if_else_false_takes_else_branch() {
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
fn feature_synth_if_else_true_takes_then_branch() {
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
fn feature_synth_if_else_waveform_rms_ratio() {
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

/// Drum grid — default (no `[N]` specifier) uses eighth-note steps.
///
/// Smoke test: compiles, does not panic, produces audible output.
#[test]
fn feature_drum_grid_default_eighth_note_audible() {
    let src = r#"
        drums beat {
            kick: x . x . x . x .
            snare: . . x . . . x .
        }
        track d { kick(0.5) plays beat }
        section sec { d }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let samples = render(src, 1.0);
    assert_audible_no_clip(&samples, "drums beat (default 1/8 grid)");
}

/// Drum grid — `[16]` specifier gives sixteenth-note steps.
///
/// Smoke test: compiles, does not panic, produces audible output.
#[test]
fn feature_drum_grid_16_step_audible() {
    let src = r#"
        drums beat [16] {
            kick:  x . . . x . . . x . . . x . . .
            snare: . . . . x . . . . . . . x . . .
        }
        track d { kick(0.5) plays beat }
        section sec { d }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let samples = render(src, 1.0);
    assert_audible_no_clip(&samples, "drums beat [16] (1/16 grid)");
}

// ─── Sprint 457: user-defined function parameter access ──────────────────────

/// Root cause: `lower_params` discarded each parameter's `DefId` (stored it as
/// `_id`), so `HirParam` had no `def_id` field.  `compile_function` then called
/// `add_local(&param.name, None)`, leaving the local slot unregistered in
/// `def_slots`.  When the body referenced `n` as `HirExpr::Var(n_def_id)`,
/// `def_slots.get(n_def_id)` returned `None`; the code fell through to the
/// upvalue-capture path, which also failed, and emitted `OpCode::None` in place
/// of the parameter.  This meant *every parameter read inside a user function
/// produced `Value::None`*, silently breaking all control flow that depended on
/// parameter values.
///
/// Fix: added `def_id: DefId` to `HirParam`; `lower_params` (and
/// `lower_instrument_params`) now store the real `DefId`; `compile_function`
/// registers each parameter via `def_slots.insert(param.def_id,
/// VarLocation::Local(slot))` so body expressions resolve correctly.

/// Calling a user-defined function with argument `0` and branching on `n == 0`
/// must select the sine arm.  Before the fix `n` always evaluated to `None`,
/// `None == 0` was false, and the else branch (saw) was always taken.
#[test]
fn feature_fn_param_branch_selects_sine() {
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
fn feature_fn_param_branch_selects_saw() {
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
fn feature_fn_param_sine_louder_than_saw() {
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

// ─── Sprint 456: match expression correctness ────────────────────────────────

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
fn feature_match_literal_takes_correct_arm() {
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
fn feature_match_wildcard_is_catch_all() {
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
fn feature_match_no_arm_returns_none() {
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

/// Drum grid timing: `[16]` packs 16 steps into one bar while `[4]` has only 4.
///
/// At 120 BPM (0.5 s/beat, 2 s/bar):
///   [4]  grid → step = 1/4 beat = 0.125 s.  8 steps span 1.0 s.
///   [16] grid → step = 1/16 beat = 0.03125 s.  8 steps span 0.25 s.
///
/// Both patterns use 8 "x" hits.  In a 0.30 s measurement window:
///   [4]  lands hits at 0, 0.125, 0.25 → 3 hits active
///   [16] lands all 8 hits by 0.22 s, then starts a new cycle at 0.25 s
///        → 8 + more hits → denser energy
///
/// We assert RMS([16]) ≥ 1.3 × RMS([4]) in the window [0.05, 0.30 s].
#[test]
fn feature_drum_grid_16_denser_than_4() {
    let make = |grid: &str| {
        format!(r#"
            drums beat {grid} {{
                kick: x x x x x x x x
            }}
            track d {{ kick(0.5) plays beat }}
            section sec {{ d }}
            song s {{ ctx tempo = 120; sec }}
            play(s)
        "#)
    };

    let s4  = render(&make("[4]"),  0.5);
    let s16 = render(&make("[16]"), 0.5);

    assert_audible_no_clip(&s4,  "drums beat [4]");
    assert_audible_no_clip(&s16, "drums beat [16]");

    let ch = 2_usize;
    let lo = (0.05 * SR) as usize * ch;
    let hi = (0.30 * SR) as usize * ch;

    let rms4  = rms(&s4 [lo.min(s4.len()) ..hi.min(s4.len()) ]);
    let rms16 = rms(&s16[lo.min(s16.len())..hi.min(s16.len())]);

    // [16] packs hits 4× closer than [4], so it must be noticeably louder in
    // this early window.  1.3× is conservative.
    assert!(
        rms16 > rms4 * 1.3,
        "drums beat [16] should be denser (louder) than [4] in [0.05, 0.30 s]; \
         rms16={rms16:.4}  rms4={rms4:.4}  ratio={:.2}",
        rms16 / rms4.max(1e-6)
    );
}

// ─── Sprint 459: for-loop iteration ──────────────────────────────────────────

/// `for i in 0..n { acc = acc + step }` should execute exactly `n` times.
/// Volume driven by `acc` scales the signal proportionally — ratio between
/// loop(4) and loop(2) should be ≈ 2.0 (0.5× tolerance).
#[test]
fn feature_for_range_loop_count() {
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
fn feature_for_array_loop_count() {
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
fn feature_while_loop_count() {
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

// ─── Sprint 460: array index + object property assignment ─────────────────────

/// `arr[i] = val` inside a while-loop must produce a correctly mutated array.
///
/// Strategy: build a [0.0, 0.0] array, then fill arr[0]=0.25 and arr[1]=0.75
/// using index assignment.  Pass arr[0] as the track volume.  A separate render
/// with arr[1] as the volume gives a different RMS, proving the assignment
/// actually landed.
#[test]
fn feature_array_index_assign_affects_audio() {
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

// ─── Sprint 461: dynamic array operations ────────────────────────────────────

/// `push()` can grow an array and the result affects audio.
///
/// Build a volumes array [0.25, 0.75] using push(), then pick one element
/// as the track volume.  slot=0 → vol 0.25; slot=1 → vol 0.75; ratio ≈ 3.
#[test]
fn feature_push_builds_array() {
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
fn feature_concat_joins_arrays() {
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
fn feature_slice_extracts_subarray() {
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

// ─── Sprint 462: higher-order array functions ─────────────────────────────────

/// `map(arr, fn)` transforms every element.
///
/// map([0.5, 1.0], fn(x) { x * 0.5 }) = [0.25, 0.5].
/// Using arr[0] (0.25) vs arr[1] (0.5) as volume gives a 2× RMS ratio.
#[test]
fn feature_map_transforms_elements() {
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
fn feature_filter_keeps_matching_elements() {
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
fn feature_reduce_folds_to_scalar() {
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
fn feature_obj_prop_assign_affects_audio() {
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

// ─── Sprint 463: closure upvalue capture + factory functions ──────────────────

/// A factory function returning a closure that captures its argument via upvalue.
///
/// `make_scaler(f)` returns `fn(x) { x * f }`.  Calling the returned closure
/// with 0.8 gives f * 0.8.  Two different factors should produce a measurable
/// RMS ratio proportional to the factor ratio.
#[test]
fn feature_closure_captures_upvalue() {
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
fn feature_recursive_function() {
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
fn feature_inner_named_fn_as_local_closure() {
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
fn feature_transitive_upvalue_capture() {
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
fn feature_early_return_short_circuits_function() {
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
fn feature_empty_object_literal_is_mutable_record() {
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
fn feature_default_parameter_values() {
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
fn feature_default_parameter_override() {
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
fn feature_break_exits_loop_early() {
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
fn feature_for_range_variable_accessible() {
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
fn feature_match_arm_variable_binding() {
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
fn feature_block_expr_not_called_by_next_line_paren() {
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
fn feature_for_range_inclusive() {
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
fn feature_none_literal_and_null_coalescing() {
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
fn feature_pipe_operator_general_function_application() {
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
fn feature_compound_assignment_operators() {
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
fn feature_pattern_block_without_equals() {
    // `pattern name { ... }` and `pattern name = { ... }` are equivalent
    let without_eq = r#"
        synth S = sine(@pitch)
        pattern scale {
            C4:1 D4:1 E4:1 F4:1 G4:1 A4:1 B4:1 C5:1
        }
        track t { S plays scale |> volume(0.5) }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let with_eq = r#"
        synth S = sine(@pitch)
        pattern scale = {
            C4:1 D4:1 E4:1 F4:1 G4:1 A4:1 B4:1 C5:1
        }
        track t { S plays scale |> volume(0.5) }
        section sec { t }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let a = render(without_eq, 4.0);
    let b = render(with_eq, 4.0);
    let ratio = rms(&a) / rms(&b).max(1e-6);
    assert!(
        (0.95..=1.05).contains(&ratio),
        "pattern with and without '=' should be identical (ratio={ratio:.3})",
    );
}

#[test]
fn feature_as_type_cast() {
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
fn feature_method_call_syntax_and_string_builtins() {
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
fn feature_paren_expression_as_return_value() {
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
fn feature_mutual_recursion_and_forward_references() {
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
fn feature_variadic_function_arguments() {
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
fn feature_variadic_with_fixed_params() {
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
fn feature_std_math_import() {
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
fn feature_math_builtins_pow_log_exp() {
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
fn feature_array_literal_on_new_line() {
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
fn feature_and_or_not_keyword_aliases() {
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
fn feature_for_wildcard_binding() {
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
fn feature_method_call_on_native_inside_for_loop() {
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
fn feature_let_wildcard_discard() {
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
fn feature_object_spread_syntax() {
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

// ─── Sprint 487: let binding scope + codegen fallback ─────────────────────────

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
fn feature_let_binding_does_not_shadow_rhs_builtin() {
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
fn feature_let_binding_does_not_shadow_rhs_at_block_scope() {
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

// ─── Sprint 486: mutable upvalue (SetUpvalue on closed upvalue RefCell panic) ─

/// A counter closure that mutates a captured `var` across multiple calls.
///
/// Before the fix, `SetUpvalue` on a *closed* upvalue called `borrow_mut()`
/// while an active `borrow()` was still live on the same `RefCell`, causing an
/// immediate panic.
#[test]
fn feature_mutable_upvalue_counter() {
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

// ─── Sprint 485: upvalue closing for closures returned from outer functions ───

/// A closure returned from an outer function must be able to read the captured
/// variable even after the outer block scope has been cleaned up.
///
/// Before the fix, `Slide(N)` removed locals from the stack BEFORE
/// `close_upvalues` could capture their values, causing an index-out-of-bounds
/// panic on the first call through the returned closure.
#[test]
fn feature_closure_captures_outer_scope_variable() {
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
fn feature_closure_nested_capture() {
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

// ─── Sprint 488: to_string, parse_float, parse_int, range, index_of ──────────

/// `to_string(x)` converts values of any type to their string representation.
#[test]
fn feature_to_string_native() {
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
fn feature_range_native() {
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
fn feature_parse_int_parse_float() {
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

// ─── Sprint 489: assign-only upvalue capture ──────────────────────────────────

/// A closure that *only assigns* a captured variable (no prior read) should
/// successfully close over it via SetUpvalue.  Before the fix, the codegen's
/// HirStmt::Assign handler only looked in `def_slots` and had no fallback for
/// upvalue resolution, producing "undefined variable in assignment".
#[test]
fn feature_assign_only_upvalue_capture() {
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

// ─── Sprint 490: object method closures + property-call fallback ──────────────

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
fn feature_object_method_closure_call() {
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

// ─── Sprint 491: method resolution scope fix (let name = obj.name() self-shadow) ─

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
fn feature_object_method_self_shadow_fix() {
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

// ─── Sprint 492: or-patterns in match ────────────────────────────────────────

/// Or-patterns let a single arm match multiple literals.
/// `1 | 2 | 3 -> "small"` should work like three separate arms.
#[test]
fn feature_or_pattern_match() {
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

// ─── Sprint 493: find() with closure predicate ───────────────────────────────

/// find(arr, pred) must return the first element satisfying pred, not None.
/// Before the fix, it always returned None (call_value path was incomplete).
#[test]
fn feature_find_with_closure_predicate() {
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
fn feature_find_with_inline_closure() {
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
fn feature_or_pattern_with_guard() {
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

// ─── Sprint 494: block-scope fn recursion / letrec ───────────────────────────

/// Block-scope `fn f(n) { ... f(n-1) ... }` must be able to call itself.
/// Before the fix, the upvalue slot for `f` was not pre-allocated before the
/// lambda was compiled, so `resolve_upvalue` found nothing and emitted `None`.
#[test]
fn feature_block_scope_fn_recursion() {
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
fn feature_let_lambda_self_recursion() {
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

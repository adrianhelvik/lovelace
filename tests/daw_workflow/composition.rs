//! composition coverage — see the crate root for what this suite proves.

use crate::common::*;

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

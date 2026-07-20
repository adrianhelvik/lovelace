//! timing coverage — see the crate root for what this suite proves.

use crate::common::*;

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

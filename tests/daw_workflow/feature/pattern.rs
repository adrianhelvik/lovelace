//! pattern coverage — see the crate root for what this suite proves.

use crate::common::*;

/// Step sequencer steps through values at the right beat interval.
///
/// `seq([0.0, 1.0], 1)` at 120 BPM cycles between 0 and 1 every beat (0.5 s).
/// Connected to `lpf_mod(200, seq_signal, 800)`, the cutoff alternates between
/// 200 Hz (seq=0, saw is nearly silent) and 1000 Hz (seq=1, saw passes well).
/// We measure RMS in two 200 ms windows — the "closed" half-beat and the
/// "open" half-beat — and assert the open window is at least 3× louder.
#[test]
fn seq_steps_at_correct_beat_interval() {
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

/// Chord (simultaneous notes) — a chord should have more energy than a single
/// note with the same instrument.
#[test]
fn pattern_chord() {
    let single = render(
        song("sine(@pitch)", "A4:2"),
        2.0,
    );
    let chord = render(
        song("sine(@pitch)", "[A4 C5 E5]:2"),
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
fn pattern_empty() {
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
fn pattern_rest() {
    let source = song("sine(@pitch)", "r:4 >> r:4");
    let s = render(source, 2.0);
    assert!(peak(&s) < 0.001, "all-rest pattern must be silent; peak={:.5}", peak(&s));
}

/// Pattern sequence (>>) — two-bar sequence should have audio in both halves.
#[test]
fn pattern_sequence() {
    let source = song("sine(@pitch)", "A4:2 >> r:2 >> E5:2 >> r:2");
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
fn pattern_velocity() {
    // Note attribute syntax: `A4:2(velocity: 0.1)` — the `@` operator is
    // reserved for `@pitch` / `@velocity` context variables, not velocity
    // assignment in patterns.
    let soft = render(
        song("sine(@pitch)", "A4:2(velocity: 0.1)"),
        2.0,
    );
    let loud = render(
        song("sine(@pitch)", "A4:2(velocity: 0.9)"),
        2.0,
    );
    assert_audible_no_clip(&loud, "loud note");
    assert!(rms(&loud) > rms(&soft),
        "velocity 0.9 should be louder than 0.1: loud={:.4} soft={:.4}",
        rms(&loud), rms(&soft));
}

/// Per-note pan attribute — `A4:2(pan: -1.0)` should place the note hard-left,
/// producing more energy in the left channel than the right.
///
/// Previously, the `pan` attribute was silently dropped in codegen (the
/// `emit_note_event` function only emitted 4 fields and never read `attributes`).
/// This test guards against that regression: if the attribute is ignored the
/// render will be centre-panned and the L/R channels will be equal.
#[test]
fn note_attribute_pan() {
    // Hard-left note.  With per-note pan=-1.0 all energy should land in the L channel.
    let source = song("sine(@pitch)", "A4:2(pan: -1.0)");
    let s = render(source, 1.5);
    let left:  Vec<f32> = s.iter().copied().step_by(2).collect();
    let right: Vec<f32> = s.iter().skip(1).copied().step_by(2).collect();
    assert_audible_no_clip(&s, "note with pan=-1.0");
    assert!(rms(&left) > rms(&right) * 2.0,
        "A4:2(pan:-1.0) should dominate the L channel: L={:.4} R={:.4}",
        rms(&left), rms(&right));
}

/// The pitch in the middle of each slot of `slot` seconds, in Hz.
fn melody(transform: &str, notes: usize, slot: f64) -> Vec<f64> {
    let source = format!(
        "synth S = sine(@pitch)
        pattern p = {{ A3:4 >> C#4:4 >> E4:4 >> A4:4 }}
        pattern played = p {transform}
        track t {{ S plays played }}
        section sec {{ t }}
        song s {{ ctx tempo = 120; sec }}
        play(s)"
    );
    let samples = render(source, notes as f64 * slot + 0.5);
    let frame = |seconds: f64| (seconds * SR) as usize * 2;
    (0..notes)
        .map(|n| {
            let (from, to) = ((n as f64 + 0.25) * slot, (n as f64 + 0.75) * slot);
            count_upward_zero_crossings(&samples[frame(from)..frame(to)]) as f64 / (to - from)
        })
        .collect()
}

fn assert_melody(transform: &str, slot: f64, wanted: [f64; 4]) {
    let heard = melody(transform, wanted.len(), slot);
    for (heard, wanted) in heard.iter().zip(wanted) {
        // Counting whole periods over half a slot is right to one period.
        assert!((heard - wanted).abs() <= 2.0 / slot + 1.0, "`p {transform}` plays {heard:.0} Hz where {wanted:.0} Hz belongs");
    }
}

#[test]
fn pattern_reverse_plays_the_last_note_first() {
    assert_melody("", 0.5, [220.0, 277.2, 329.6, 440.0]);
    assert_melody("|> reverse", 0.5, [440.0, 329.6, 277.2, 220.0]);
}

#[test]
fn pattern_invert_turns_every_step_up_into_a_step_down() {
    // Up 4, 7 and 12 semitones from A3 becomes down 4, 7 and 12.
    assert_melody("|> invert", 0.5, [220.0, 174.6, 146.8, 110.0]);
    // Around E4 the melody starts as far above it as it was below.
    assert_melody("|> invert(E4)", 0.5, [493.9, 392.0, 329.6, 246.9]);
}

#[test]
fn pattern_stretch_changes_the_speed_and_keeps_the_pitch() {
    assert_melody("|> stretch(2)", 1.0, [220.0, 277.2, 329.6, 440.0]);
    assert_melody("|> stretch(0.5) |> reverse", 0.25, [440.0, 329.6, 277.2, 220.0]);
}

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
fn pattern_fade_in() {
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
fn pattern_fade_out() {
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

/// swing transform — applying swing(0.8) to a pattern with eighth notes must
/// shift the off-beat notes, producing a signal measurably different from the
/// straight (unswung) version.
///
/// Uses eighth notes (`:8` = a 1/8 note = 0.5 beats in musical notation) so
/// every other note falls on an odd eighth position (offsets 0.5, 1.5, …) and
/// gets delayed by `0.8 * 0.25 = 0.2` beats.
#[test]
fn pattern_swing() {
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
fn pattern_quantize() {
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
fn drum_bus_effects_applied() {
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

#[test]
fn pattern_humanize() {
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

/// `|> transpose(12)` shifts every note up one octave.
///
/// Frequency-band strategy: a sine at A4 (440 Hz) fed through HPF(700 Hz) is
/// significantly below the cutoff and emerges attenuated.  After transpose +12
/// the note becomes A5 (880 Hz), which is above the HPF cutoff and passes with
/// much higher amplitude.  We assert that the transposed RMS is at least 1.5×
/// the baseline through that same HPF.
#[test]
fn pattern_transpose_raises_pitch() {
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
fn pattern_transpose_lowers_pitch() {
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
fn pattern_transpose_chord() {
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
fn pattern_chained_transforms_both_apply() {
    // Base: A4, no transforms.
    let base = render(song("sine(@pitch)", "A4:4"), 1.5);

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

/// `|> volume(0.3)` scales every note's velocity by 0.3, producing output that
/// is measurably quieter than the full-velocity baseline.
///
/// The voice engine computes `output = osc * envelope * velocity * 0.3`, so
/// a velocity scale of 0.3 should reduce amplitude by roughly the same factor.
/// We use a generous threshold of 0.5 to absorb non-linearity in ADSR envelopes.
#[test]
fn pattern_volume_reduces_amplitude() {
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
fn pattern_volume_silence() {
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

/// Chord with a per-chord velocity attribute should be significantly quieter
/// than the same chord at the default velocity (0.8).
#[test]
fn chord_attribute_velocity() {
    let loud = render(song("sine(@pitch)", "[E4 G4 B4]:2"), 1.5);
    let quiet = render(song("sine(@pitch)", "[E4 G4 B4]:2(velocity: 0.15)"), 1.5);
    assert_audible_no_clip(&loud,  "[E4 G4 B4]:2 (default velocity)");
    assert_audible_no_clip(&quiet, "[E4 G4 B4]:2(velocity:0.15)");
    // velocity=0.15 is ~5× smaller than 0.8 default; expect RMS ratio > 2×
    assert!(rms(&loud) > rms(&quiet) * 2.0,
        "chord(velocity:0.15) should be much quieter: loud={:.4} quiet={:.4}",
        rms(&loud), rms(&quiet));
}

/// Chord with a per-chord pan attribute hard-left should dominate the L channel.
#[test]
fn chord_attribute_pan() {
    let source = song("sine(@pitch)", "[E4 G4 B4]:2(pan: -1.0)");
    let s = render(source, 1.5);
    let left:  Vec<f32> = s.iter().copied().step_by(2).collect();
    let right: Vec<f32> = s.iter().skip(1).copied().step_by(2).collect();
    assert_audible_no_clip(&s, "chord with pan=-1.0");
    assert!(rms(&left) > rms(&right) * 2.0,
        "[E4 G4 B4]:2(pan:-1.0) should dominate the L channel: L={:.4} R={:.4}",
        rms(&left), rms(&right));
}

/// Pattern element repeat (`A4:1 * 4`) expands to four consecutive notes and
/// should produce audio across all four beat slots.
#[test]
fn pattern_element_repeat() {
    let source = song("sine(@pitch)", "A4:1 * 4");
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

/// `|> silence(N)` mutes notes in the first N beats; notes after N are normal.
#[test]
fn pattern_silence_mutes_first_n_beats() {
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
fn pattern_silence_accepts_duration_literal() {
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

/// kick() produces audible output.
#[test]
fn drum_kick_is_audible() {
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
fn drum_snare_is_audible() {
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
fn drum_hat_is_audible() {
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
fn drum_track_level_fx_delay_echo() {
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

/// A 2-note chord `[A4, A5]:4` produces more energy than A4 alone.
///
/// Both voices must be active simultaneously — if voice stealing kills one
/// the RMS would be the same as the solo.  We check that the chord RMS is
/// at least 1.2× the solo, which is conservative: for perfectly uncorrelated
/// equal-amplitude signals the ratio approaches √2 ≈ 1.41.
#[test]
fn chord_two_voices_add_energy() {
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
fn chord_voicing_both_pitches_present() {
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
fn velocity_linear_scaling() {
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

/// Notes in a melodic sequence are placed at the correct sample positions.
///
/// At 120 BPM each beat = 0.5 s. A pattern { A4:4 >> r:4 >> C5:4 } places three
/// quarter notes (`:4` = a 1/4 note = 1 beat each, musical notation):
///   - A4 at 0.0 s
///   - rest at 0.5 s
///   - C5 at 1.0 s
/// We sample energy in narrow windows around each event.
#[test]
fn melodic_sequence_timing() {
    let source = song("sine(@pitch)", "A4:4 >> r:4 >> C5:4");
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

/// `|> fade_in(2beats)` scales note velocities from 0 → 1 over the first 2
/// beats. In a 4-note pattern (one note per beat), the first note is near-
/// silent while the last two notes are close to full velocity.
///
/// Assertion: RMS of the first half of the render < RMS of the second half
/// by at least a factor of 2. This would catch a bug where fade_in is a
/// no-op (both halves equal) or where it's applied backwards.
#[test]
fn fade_in_velocities_ramp_up() {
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

/// A melodic sequence { A4:2 >> A5:2 } must use different oscillator pitches
/// for consecutive notes. HPF(700Hz) discriminates them:
///   - First 1 s: A4 (440 Hz) — fundamental mostly blocked.
///   - Second 1 s: A5 (880 Hz) — passes clearly.
///
/// A bug where the voice pool keeps the first note's pitch for all subsequent
/// notes would show roughly equal energy in both halves.
#[test]
fn melodic_sequence_pitch_change() {
    let source = song("sine(@pitch) -> hpf(700hz, 0.0)", "A4:2 >> A5:2");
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

/// A note gated for 4 beats at 60 BPM (= 4 s) must still be audible at 3.5 s.
///
/// The gate should remain open for the full 4-beat duration. A bug that closes
/// the gate early (e.g., at 1 beat) would produce silence at 3.5 s. The note is
/// a whole note `A4:1` (= 4 beats in musical notation).
#[test]
fn note_gate_full_duration() {
    let source = song_at("sine(@pitch)", "A4:1", 60);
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
fn drum_kick_fires_at_beat_one() {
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
fn seq_glide_smooths_step_transitions() {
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
fn seq_oneshot_holds_final_value() {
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

/// Drum grid — default (no `[N]` specifier) uses eighth-note steps.
///
/// Smoke test: compiles, does not panic, produces audible output.
#[test]
fn drum_grid_default_eighth_note_audible() {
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
fn drum_grid_16_step_audible() {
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

/// A drum grid's row names must select distinct voices in one kit track. This
/// is the shared GUI/DSL contract: C2/Kick, D2/Snare, and F#2/closed hat cannot
/// all fall through the track's first timbre while the editor claims a kit.
#[test]
fn drum_grid_rows_select_distinct_kit_voices() {
    let source = r#"
        drums beat [4] {
            kick:  x . . .
            snare: . x . .
            hat:   . . x .
        }
        track d { drum_kit() plays beat }
        section sec { d }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let samples = render(source, 1.5);
    let window = |start: f64, end: f64| {
        let lo = (start * SR) as usize * 2;
        let hi = (end * SR) as usize * 2;
        &samples[lo.min(samples.len())..hi.min(samples.len())]
    };
    let kick = window(0.01, 0.12);
    let snare = window(0.51, 0.62);
    let hat = window(1.01, 1.12);

    for (name, hit) in [("kick", kick), ("snare", snare), ("hat", hat)] {
        assert!(rms(hit) > 0.001, "{name} row must produce an audible hit");
    }

    // Spectral centroid of the left channel: a kick is low, a snare's noise
    // sits in the middle, and a hat is high.
    let centroid = |hit: &[f32]| {
        use rustfft::{num_complex::Complex, FftPlanner};
        let left: Vec<f32> = hit.iter().copied().step_by(2).collect();
        let n = left.len();
        let mut buf: Vec<Complex<f64>> = left.iter().map(|&x| Complex::new(x as f64, 0.0)).collect();
        FftPlanner::new().plan_fft_forward(n).process(&mut buf);
        let (mut weighted, mut total) = (0.0, 0.0);
        for (k, c) in buf[..n / 2].iter().enumerate() {
            let power = c.norm_sqr();
            weighted += k as f64 * SR / n as f64 * power;
            total += power;
        }
        weighted / total
    };
    let (kick_hz, snare_hz, hat_hz) = (centroid(kick), centroid(snare), centroid(hat));
    assert!(
        snare_hz > kick_hz * 3.0,
        "snare must be brighter than kick: kick={kick_hz:.0} Hz, snare={snare_hz:.0} Hz"
    );
    assert!(
        hat_hz > snare_hz * 1.5,
        "hat must be brighter than snare: snare={snare_hz:.0} Hz, hat={hat_hz:.0} Hz"
    );
}

/// Grid glyphs carry dynamics instead of being alternate spellings for the
/// same trigger: X is an accent, x a normal hit, and o a ghost note.
#[test]
fn drum_grid_accents_and_ghosts_are_audible_dynamics() {
    let source = r#"
        drums beat [4] { kick: X x o . }
        track d { drum_kit() plays beat }
        section sec { d }
        song s { ctx tempo = 120; sec }
        play(s)
    "#;
    let samples = render(source, 1.5);
    let hit_rms = |start: f64| {
        let lo = ((start + 0.01) * SR) as usize * 2;
        let hi = ((start + 0.12) * SR) as usize * 2;
        rms(&samples[lo.min(samples.len())..hi.min(samples.len())])
    };
    let accent = hit_rms(0.0);
    let normal = hit_rms(0.5);
    let ghost = hit_rms(1.0);
    assert!(
        accent > normal * 1.15,
        "accent must be louder than normal: accent={accent:.5}, normal={normal:.5}"
    );
    assert!(
        normal > ghost * 1.5,
        "normal must be louder than ghost: normal={normal:.5}, ghost={ghost:.5}"
    );
}

/// Drum grid timing: `[16]` packs 16 steps into one bar while `[4]` has only 4.
///
/// At 120 BPM (0.5 s/beat, 2 s/bar):
///   [4]  grid → quarter-note steps = 0.5 s.  8 steps span 4.0 s.
///   [16] grid → sixteenth-note steps = 0.125 s.  8 steps span 1.0 s.
///
/// Both patterns use 8 "x" hits.  In a 0.30 s measurement window:
///   [4]  lands only the first hit
///   [16] lands hits at 0, 0.125, 0.25 → denser energy
///
/// We assert RMS([16]) ≥ 1.3 × RMS([4]) in the window [0.05, 0.30 s].
#[test]
fn drum_grid_16_denser_than_4() {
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

#[test]
fn pattern_block_without_equals() {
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

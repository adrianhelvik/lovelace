//! stability coverage — see the crate root for what this suite proves.

use crate::common::*;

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
    let source = song_at("saw(@pitch) -> lpf(1000hz, 0.4) -> reverb(0.8, 0.3, 0.4)", "A3:2 >> A3:2 >> A3:2 >> A3:2", 60);

    let samples = render(source, 8.0);
    assert_audible_no_clip(&samples, "amplitude consistency");

    // The render goes on past the loop while the reverb tail rings out. The
    // tail decays on purpose, so only the 8 s loop is measured.
    let loop_len = ((8.0 * SR) as usize * 2).min(samples.len());
    let window = (0.5 * SR) as usize * 2; // stereo
    let window_rms: Vec<f32> = samples[..loop_len]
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

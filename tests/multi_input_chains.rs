//! A stage with several inputs, such as `mix` or a filter with a modulation
//! input, hears every input when its chain is copied for each note, for the
//! summed part of a synth, and inside a modulation source. Each test compares
//! the synth with a reference built another way.

use lovelace::debug::render_to_samples;

const ENVELOPE: &str = "adsr(0.001, 0.01, 1, 0.01)";

fn song(synth: &str) -> String {
    format!(
        "synth S = {synth}\n\
         pattern p {{ C4:1 >> E4:1 >> G3:2 }}\n\
         track t {{ S plays p }}\n\
         section m {{ t }}\n\
         song s {{ section m {{ t }} }}\n\
         play(s)"
    )
}

fn render(synth: &str) -> Vec<f32> {
    render_to_samples(&song(synth), 2.0).unwrap_or_else(|e| panic!("`{synth}` must build: {e:?}"))
}

fn peak(samples: &[f32]) -> f32 {
    samples.iter().fold(0.0f32, |m, s| m.max(s.abs()))
}

fn largest_difference(a: &[f32], b: &[f32]) -> f32 {
    assert_eq!(a.len(), b.len(), "both renders must have the same length");
    a.iter().zip(b).map(|(x, y)| (x - y).abs()).fold(0.0f32, f32::max)
}

/// `synth` must sound like `reference`, and both must make sound.
fn assert_sounds_like(synth: &str, reference: &str) {
    let got = render(synth);
    let expected = render(reference);
    assert!(peak(&expected) > 0.01, "the reference `{reference}` must make sound");
    let difference = largest_difference(&got, &expected);
    assert!(difference < 1e-4, "`{synth}` must sound like `{reference}`, the largest difference is {difference}");
}

/// `synth` must sound like the sum of the two `parts`, each rendered alone.
fn assert_sounds_like_sum(synth: &str, parts: [&str; 2]) {
    let got = render(synth);
    let a = render(parts[0]);
    let b = render(parts[1]);
    assert!(peak(&a) > 0.01 && peak(&b) > 0.01, "both parts must make sound");
    // A part without an effect that rings out ends sooner, and is silent then.
    let at = |part: &[f32], i: usize| part.get(i).copied().unwrap_or(0.0);
    let sum: Vec<f32> = (0..a.len().max(b.len())).map(|i| at(&a, i) + at(&b, i)).collect();
    let difference = largest_difference(&got, &sum);
    assert!(difference < 1e-4, "`{synth}` must sound like the sum of its parts, the largest difference is {difference}");
}

#[test]
fn mix_sounds_like_the_sum_of_its_inputs() {
    assert_sounds_like_sum(
        &format!("mix(saw(@pitch), sine(@pitch * 2)) -> {ENVELOPE} -> amp(0.2)"),
        [&format!("saw(@pitch) -> {ENVELOPE} -> amp(0.2)"), &format!("sine(@pitch * 2) -> {ENVELOPE} -> amp(0.2)")],
    );
}

#[test]
fn band_merge_sounds_like_the_sum_of_its_inputs() {
    assert_sounds_like_sum(
        &format!("band_merge(saw(@pitch), sine(@pitch * 2)) -> {ENVELOPE} -> amp(0.2)"),
        [&format!("saw(@pitch) -> {ENVELOPE} -> amp(0.2)"), &format!("sine(@pitch * 2) -> {ENVELOPE} -> amp(0.2)")],
    );
}

#[test]
fn the_three_bands_of_band_split_add_up_to_the_input() {
    assert_sounds_like(
        &format!(
            "{{ let bands = band_split(saw(@pitch), 300, 3000)\n band_merge(bands[0], bands[1], bands[2]) }} -> {ENVELOPE} -> amp(0.2)"
        ),
        &format!("saw(@pitch) -> {ENVELOPE} -> amp(0.2)"),
    );
}

#[test]
fn a_mix_inside_a_mix() {
    assert_sounds_like_sum(
        &format!("mix(mix(saw(@pitch), sine(@pitch * 3)), sine(@pitch * 2)) -> {ENVELOPE} -> amp(0.2)"),
        [
            &format!("mix(saw(@pitch), sine(@pitch * 3)) -> {ENVELOPE} -> amp(0.2)"),
            &format!("sine(@pitch * 2) -> {ENVELOPE} -> amp(0.2)"),
        ],
    );
}

/// A modulation input that is `mix(lfo, silence)` must act like `lfo` alone.
/// The `lfo` is the mix's first input, the one a copy used to drop.
const MIXED_LFO: &str = "mix(sine(3hz), sine(5hz) -> amp(0))";
const LFO: &str = "sine(3hz)";

#[test]
fn a_mixed_modulation_source_reaches_every_modulated_filter_in_the_notes() {
    for filter in ["lpf_mod(600, {lfo}, 400, 0.3)", "hpf_mod(600, {lfo}, 400, 0.3)", "bpf_mod(800, {lfo}, 400)", "drive_mod(2, {lfo}, 1)"] {
        let with = |lfo: &str| format!("saw(@pitch) -> {} -> {ENVELOPE} -> amp(0.3)", filter.replace("{lfo}", lfo));
        assert_sounds_like(&with(MIXED_LFO), &with(LFO));
    }
}

#[test]
fn a_mixed_modulation_source_reaches_a_modulated_effect_after_the_envelope() {
    for effect in ["lpf_mod(600, {lfo}, 400, 0.3)", "reverb_mod(0.5, {lfo}, 0.3, 0.5, 0.3)", "delay_mod(0.1, {lfo}, 0.3, 0.3, 0.3)"] {
        let with = |lfo: &str| format!("saw(@pitch) -> {ENVELOPE} -> {} -> amp(0.3)", effect.replace("{lfo}", lfo));
        assert_sounds_like(&with(MIXED_LFO), &with(LFO));
    }
}

#[test]
fn a_mixed_modulation_source_reaches_the_formant_filter() {
    let with = |lfo: &str| format!("saw(@pitch) -> formant_mod({lfo}, 1) -> {ENVELOPE} -> amp(0.3)");
    assert_sounds_like(&with(MIXED_LFO), &with(LFO));
}

#[test]
fn a_mixed_modulator_reaches_fm_and_the_wavetable_morph() {
    let fm = |modulator: &str| format!("fm(sine(@pitch), {modulator}, 200) -> {ENVELOPE} -> amp(0.3)");
    assert_sounds_like(&fm("mix(sine(@pitch * 2), sine(@pitch * 3) -> amp(0))"), &fm("sine(@pitch * 2)"));
    let morph = |modulator: &str| format!("wavetable_mod(@pitch, {modulator}, 0.5) -> {ENVELOPE} -> amp(0.3)");
    assert_sounds_like(&morph(&format!("mix({LFO}, sine(5hz) -> amp(0))")), &morph(LFO));
}

#[test]
fn a_chain_as_the_modulator_of_fm_sounds_like_the_bare_oscillator() {
    let fm = |modulator: &str| format!("fm(sine(@pitch), {modulator}, 200) -> {ENVELOPE} -> amp(0.3)");
    assert_sounds_like(&fm("sine(@pitch * 2) -> amp(0.5) -> amp(2)"), &fm("sine(@pitch * 2)"));
}

// ── Stereo sources in a mix ────────────────────────────────────────────────

/// Render `synth` in stereo, interleaved left and right.
fn render_stereo(synth: &str) -> Vec<f32> {
    let config = lovelace::RenderConfig { sample_rate: 44100.0, channels: 2, duration_seconds: 1.0, rng_seed: Some(7) };
    lovelace::render_to_samples(&song(synth), &config).unwrap_or_else(|e| panic!("`{synth}` must build: {e:?}"))
}

/// The largest difference between the left and the right channel.
fn width(stereo: &[f32]) -> f32 {
    stereo.chunks_exact(2).map(|frame| (frame[0] - frame[1]).abs()).fold(0.0f32, f32::max)
}

#[test]
fn a_mix_with_a_stereo_source_stays_stereo_whatever_the_order_of_its_inputs() {
    let wide = "supersaw(@pitch, 7, 25, 0.8)";
    let silent = "sine(@pitch) -> amp(0)";
    let reference = render_stereo(&format!("{wide} -> {ENVELOPE} -> amp(0.2)"));
    assert!(width(&reference) > 0.01, "the supersaw alone must be wide");
    for synth in [
        format!("mix({wide}, {silent}) -> {ENVELOPE} -> amp(0.2)"),
        format!("mix({silent}, {wide}) -> {ENVELOPE} -> amp(0.2)"),
        format!("band_merge({silent}, {wide}, {silent}) -> {ENVELOPE} -> amp(0.2)"),
    ] {
        let got = render_stereo(&synth);
        let difference = largest_difference(&got, &reference);
        assert!(difference < 1e-4, "`{synth}` must sound like the supersaw alone in stereo, difference {difference}");
    }
}

#[test]
fn a_mix_of_mono_sources_stays_mono() {
    let got = render_stereo(&format!("mix(saw(@pitch), sine(@pitch * 2)) -> {ENVELOPE} -> amp(0.2)"));
    assert!(peak(&got) > 0.01, "the mix must sound");
    assert_eq!(width(&got), 0.0, "a mix of mono sources must give the same left and right");
}

// ── A source shared by several inputs ──────────────────────────────────────

#[test]
fn a_source_that_feeds_two_inputs_runs_once_per_block() {
    // A shared oscillator run twice per block would play an octave up. A
    // shared filter run twice would filter its input twice.
    assert_sounds_like(
        &format!("{{ let s = saw(@pitch)\n mix(s, s -> amp(0)) }} -> {ENVELOPE} -> amp(0.3)"),
        &format!("saw(@pitch) -> {ENVELOPE} -> amp(0.3)"),
    );
    assert_sounds_like(
        &format!("{{ let s = saw(@pitch)\n mix(s -> amp(0), s) }} -> {ENVELOPE} -> amp(0.3)"),
        &format!("saw(@pitch) -> {ENVELOPE} -> amp(0.3)"),
    );
    assert_sounds_like(
        &format!("{{ let f = saw(@pitch) -> lpf(800, 0.5)\n mix(f -> amp(0.5), f -> amp(0.5)) }} -> {ENVELOPE} -> amp(0.3)"),
        &format!("saw(@pitch) -> lpf(800, 0.5) -> {ENVELOPE} -> amp(0.3)"),
    );
    assert_sounds_like(
        &format!("{{ let f = saw(@pitch) -> {ENVELOPE} -> delay(0.1, 0.5, 0.5)\n mix(f -> amp(0.5), f -> amp(0.5)) }} -> amp(0.3)"),
        &format!("saw(@pitch) -> {ENVELOPE} -> delay(0.1, 0.5, 0.5) -> amp(0.3)"),
    );
}

#[test]
fn eight_serial_splits_and_merges_of_one_source_sound_like_the_source() {
    let mut definitions = String::from("fn stage(s) { mix(s -> amp(0.5), s -> amp(0.5)) }\n");
    definitions.push_str("synth S = {\n let s0 = saw(@pitch)\n");
    for i in 1..=8 {
        definitions.push_str(&format!(" let s{i} = stage(s{})\n", i - 1));
    }
    definitions.push_str(&format!(" s8 -> {ENVELOPE} -> amp(0.3)\n}}"));
    let source = format!(
        "{definitions}\npattern p {{ C4:1 >> E4:1 >> G3:2 }}\ntrack t {{ S plays p }}\nsection m {{ t }}\nsong s {{ section m {{ t }} }}\nplay(s)"
    );
    let got = render_to_samples(&source, 2.0).expect("the program must build");
    let expected = render(&format!("saw(@pitch) -> {ENVELOPE} -> amp(0.3)"));
    let difference = largest_difference(&got, &expected);
    assert!(difference < 1e-4, "eight splits and merges must sound like the saw, difference {difference}");
}

// ── Effects chains of a track, a bus and the master ────────────────────────

/// A song whose one track plays `S` and runs `effects` at `place`: on the
/// track, on a bus the track feeds, or on the master.
fn effects_song(place: &str, synth: &str, effects: &str) -> String {
    let routing = match place {
        "track" => format!("track t {{ S plays p -> {effects} }}"),
        "bus" => format!("track t {{ S plays p }}\nbus b {{ inputs: [t]\n -> {effects} }}"),
        "master" => format!("track t {{ S plays p }}\nmaster {{ mix [t: 0db]\n -> {effects} }}"),
        _ => "track t { S plays p }".to_string(),
    };
    format!(
        "synth S = {synth}\n\
         pattern p {{ C4:1 >> E4:1 >> G3:2 }}\n\
         {routing}\n\
         section m {{ t }}\n\
         song s {{ section m {{ t }} }}\n\
         play(s)"
    )
}

#[test]
fn an_effects_chain_with_a_modulated_stage_processes_the_audio_it_is_given() {
    let tone = format!("saw(@pitch) -> {ENVELOPE} -> amp(0.2)");
    let modulated = "lpf_mod(600, sine(3hz), 400, 0.3)";
    let mixed = "lpf_mod(600, mix(sine(3hz), sine(5hz) -> amp(0)), 400, 0.3)";
    let dry = render_to_samples(&effects_song("none", &tone, ""), 2.0).expect("the dry song must build");
    for effects in [
        format!("amp(1) -> {modulated}"),
        format!("{modulated} -> amp(1)"),
        format!("amp(1) -> {modulated} -> amp(1)"),
        format!("amp(1) -> {mixed}"),
        format!("{mixed} -> amp(1)"),
        format!("amp(1) -> {mixed} -> amp(1)"),
    ] {
        // The same stages after the synth's adsr run on the track's sum too,
        // with the synth's notes as their input.
        let reference = render_to_samples(&effects_song("none", &format!("{tone} -> {effects}"), ""), 2.0)
            .expect("the reference must build");
        assert!(peak(&reference) > 0.01, "`{effects}` after the synth must sound");
        assert!(largest_difference(&reference, &dry) > 0.01, "`{effects}` must change the sound");
        for place in ["track", "bus", "master"] {
            let got = render_to_samples(&effects_song(place, &tone, &effects), 2.0)
                .unwrap_or_else(|e| panic!("`{effects}` on the {place} must build: {e}"));
            let difference = largest_difference(&got, &reference);
            assert!(
                difference < 1e-4,
                "`{effects}` on the {place} must process the track like it does after the synth, peak {}, difference {difference}",
                peak(&got)
            );
        }
    }
}

// ── A mono source beside a stereo source ───────────────────────────────────

#[test]
fn a_mono_source_keeps_its_level_beside_a_stereo_source() {
    let wide = "supersaw(@pitch, 7, 25, 0.8)";
    let narrow = "sine(@pitch * 2)";
    let pattern = "C4:4(pan: -0.6) >> E4:4 >> G4:4(pan: 0.5) >> C5:4(pan: 1)";
    let song = |synth: &str| {
        format!(
            "synth S = {synth} -> {ENVELOPE} -> amp(0.2)\npattern p {{ {pattern} }}\ntrack t {{ S plays p }}\nsection m {{ t }}\nsong s {{ section m {{ t }} }}\nplay(s)"
        )
    };
    for channels in [1, 2] {
        let config = lovelace::RenderConfig { sample_rate: 44100.0, channels, duration_seconds: 2.0, rng_seed: Some(7) };
        let render = |synth: &str| lovelace::render_to_samples(&song(synth), &config).unwrap();
        let alone = render(narrow);
        assert!(peak(&alone) > 0.01, "the sine must sound");
        // Beside a silent stereo source, the sine sounds as it does alone.
        for synth in [format!("mix({wide} -> amp(0), {narrow})"), format!("mix({narrow}, {wide} -> amp(0))")] {
            let difference = largest_difference(&render(&synth), &alone);
            assert!(difference < 1e-5, "`{synth}` in {channels} channels must sound like the sine alone, difference {difference}");
        }
        // Beside an audible stereo source, the mix is the sum of both alone.
        let wide_alone = render(wide);
        let sum: Vec<f32> = alone.iter().zip(&wide_alone).map(|(a, b)| a + b).collect();
        let difference = largest_difference(&render(&format!("mix({wide}, {narrow})")), &sum);
        assert!(difference < 1e-4, "the mix in {channels} channels must be the sum of both sources alone, difference {difference}");
    }
}

// ── Arithmetic on sounds ───────────────────────────────────────────────────

/// The gain of -6 dB.
const MINUS_6_DB: f64 = 0.501_187_233_627_272_2;

/// A synth of `body`, with one envelope and a level that leaves headroom.
fn enveloped(body: &str) -> String {
    format!("({body}) -> {ENVELOPE} -> amp(0.2)")
}

#[test]
fn a_sum_of_sounds_plays_both() {
    let (saw, sine) = (enveloped("saw(@pitch)"), enveloped("sine(@pitch * 2)"));
    let parts = [saw.as_str(), sine.as_str()];
    assert_sounds_like_sum(&enveloped("saw(@pitch) + sine(@pitch * 2)"), parts);
    assert_sounds_like_sum(&enveloped("sine(@pitch * 2) + saw(@pitch)"), parts);
    assert_sounds_like(&enveloped("saw(@pitch) + sine(@pitch * 2)"), &enveloped("mix(saw(@pitch), sine(@pitch * 2))"));
}

#[test]
fn a_difference_of_sounds_turns_the_second_one_over() {
    assert_sounds_like_sum(
        &enveloped("saw(@pitch) - sine(@pitch * 2)"),
        [&enveloped("saw(@pitch)"), &enveloped("sine(@pitch * 2) -> amp(-1)")],
    );
    let silence = render(&enveloped("{ let s = saw(@pitch)\n s - s }"));
    assert!(peak(&silence) < 1e-6, "a sound minus itself must be silent, peak {}", peak(&silence));
}

#[test]
fn a_number_or_decibels_scale_a_sound() {
    for (scaled, gain) in [
        ("saw(@pitch) * 0.5", 0.5),
        ("0.5 * saw(@pitch)", 0.5),
        ("saw(@pitch) * 2", 2.0),
        ("saw(@pitch) / 2", 0.5),
        ("saw(@pitch) / 0.5", 2.0),
        ("saw(@pitch) * 1/4", 0.25),
        ("-saw(@pitch)", -1.0),
        ("saw(@pitch) * -6db", MINUS_6_DB),
        ("-6db * saw(@pitch)", MINUS_6_DB),
        ("saw(@pitch) * 0db", 1.0),
        ("saw(@pitch) / -6db", 1.0 / MINUS_6_DB),
        ("-(saw(@pitch) * 0.5) * 3 / 2", -0.75),
    ] {
        assert_sounds_like(&enveloped(scaled), &enveloped(&format!("saw(@pitch) -> amp({gain})")));
    }
}

#[test]
fn amp_reads_decibels_and_ratios_as_a_gain() {
    // Measured against the plain saw, so the test does not rest on `amp`.
    let plain = render(&format!("saw(@pitch) -> {ENVELOPE}"));
    assert!(peak(&plain) > 0.01, "the saw must sound");
    for (amp, gain) in [("-6db", MINUS_6_DB), ("0db", 1.0), ("-20db", 0.1), ("1/2", 0.5)] {
        let got = render(&format!("saw(@pitch) -> amp({amp}) -> {ENVELOPE}"));
        let expected: Vec<f32> = plain.iter().map(|s| s * gain as f32).collect();
        let difference = largest_difference(&got, &expected);
        assert!(difference < 1e-4, "amp({amp}) must be a gain of {gain}, the largest difference is {difference}");
    }
}

#[test]
fn a_longer_sum_and_a_mix_of_many_play_every_sound() {
    let nested = enveloped("mix(mix(saw(@pitch), sine(@pitch * 2)), triangle(@pitch * 3))");
    assert_sounds_like(&enveloped("saw(@pitch) + sine(@pitch * 2) + triangle(@pitch * 3)"), &nested);
    assert_sounds_like(&enveloped("saw(@pitch) + (sine(@pitch * 2) + triangle(@pitch * 3))"), &nested);
    assert_sounds_like(&enveloped("mix(saw(@pitch), sine(@pitch * 2), triangle(@pitch * 3))"), &nested);
    assert_sounds_like(
        &enveloped("saw(@pitch) * 0.5 + 0.3 * sine(@pitch * 2) - triangle(@pitch * 3) / 4"),
        &enveloped("mix(saw(@pitch) -> amp(0.5), sine(@pitch * 2) -> amp(0.3), triangle(@pitch * 3) -> amp(-0.25))"),
    );
    // Sixteen sounds, the most one stage reads.
    let sixteen = vec!["sine(@pitch) -> amp(0.0625)"; 16].join(", ");
    assert_sounds_like(&enveloped(&format!("mix({sixteen})")), &enveloped("sine(@pitch)"));
}

#[test]
fn a_sum_feeds_the_stages_after_it() {
    // `+` binds tighter than `->`, so the filter hears the whole sum.
    for effect in ["lpf(900, 0.3)", "lpf_mod(600, sine(3hz), 400, 0.3)", "drive(3)"] {
        assert_sounds_like(
            &format!("saw(@pitch) + sine(@pitch * 2) -> {effect} -> {ENVELOPE} -> amp(0.2)"),
            &format!("mix(saw(@pitch), sine(@pitch * 2)) -> {effect} -> {ENVELOPE} -> amp(0.2)"),
        );
        assert_sounds_like(
            &format!("saw(@pitch) + sine(@pitch * 2) -> {ENVELOPE} -> {effect} -> amp(0.2)"),
            &format!("mix(saw(@pitch), sine(@pitch * 2)) -> {ENVELOPE} -> {effect} -> amp(0.2)"),
        );
    }
}

#[test]
fn a_scaled_effect_is_the_effect_and_then_the_gain() {
    assert_sounds_like(
        &format!("saw(@pitch) -> lpf(800) * 0.5 -> {ENVELOPE}"),
        &format!("saw(@pitch) -> lpf(800) -> amp(0.5) -> {ENVELOPE}"),
    );
}

#[test]
fn every_note_of_a_chord_plays_the_whole_sum() {
    let chord = |notes: &str, synth: &str| {
        let source = song(synth).replace("C4:1 >> E4:1 >> G3:2", notes);
        render_to_samples(&source, 1.0).unwrap_or_else(|e| panic!("`{synth}` must build: {e:?}"))
    };
    let synth = enveloped("saw(@pitch) + sine(@pitch * 2) * 0.5");
    let together = chord("[C4 E4 G4]:1", &synth);
    let mut apart = vec![0.0f32; together.len()];
    for note in ["C4:1", "E4:1", "G4:1"] {
        let alone = chord(note, &synth);
        assert!(peak(&alone) > 0.01, "{note} must sound");
        apart.iter_mut().zip(&alone).for_each(|(sum, s)| *sum += s);
    }
    let difference = largest_difference(&together, &apart);
    assert!(difference < 1e-4, "a chord must be the sum of its notes, the largest difference is {difference}");
    let mixed = chord("[C4 E4 G4]:1", &enveloped("mix(saw(@pitch), sine(@pitch * 2) -> amp(0.5))"));
    let difference = largest_difference(&together, &mixed);
    assert!(difference < 1e-4, "a chord must play like the same `mix`, the largest difference is {difference}");
}

#[test]
fn the_order_of_a_sum_with_a_reverb_or_a_delay_does_not_matter() {
    for effect in ["reverb(0.5, 0.3, 0.5)", "delay(0.1, 0.4, 0.5)"] {
        // Another sound beside the effect plays with each note.
        for other in ["sine(@pitch * 2)", "sine(110hz)"] {
            assert_sounds_like(
                &format!("({other} + (saw(@pitch) -> {effect})) -> amp(0.2)"),
                &format!("((saw(@pitch) -> {effect}) + {other}) -> amp(0.2)"),
            );
        }
        // The dry sound beside its own effect: both run on all notes together.
        assert_sounds_like(
            &format!("{{ let v = saw(@pitch)\n (v -> {effect}) + v }} -> amp(0.2)"),
            &format!("{{ let v = saw(@pitch)\n v + (v -> {effect}) }} -> amp(0.2)"),
        );
        assert_sounds_like_sum(
            &format!("{{ let v = saw(@pitch) -> {ENVELOPE}\n (v -> {effect}) + v }} -> amp(0.2)"),
            [&format!("saw(@pitch) -> {ENVELOPE} -> {effect} -> amp(0.2)"), &format!("saw(@pitch) -> {ENVELOPE} -> amp(0.2)")],
        );
    }
}

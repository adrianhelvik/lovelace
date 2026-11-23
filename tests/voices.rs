//! How a sound plays its notes: `voices(mode, glide:, legato_glide:, unison:,
//! detune:, spread:)`, and how the voices of a track share their limit.
//!
//! Each test renders a sound through the whole engine and measures what a
//! musician would hear: which fundamentals sound at once, whether a note
//! starts with a new attack, where the pitch is while it glides, which
//! partials a unison stack has on each side, and whether a voice that has to
//! make room for a new note clicks.

use lovelace::{render_to_samples, RenderConfig, DEFAULT_RNG_SEED};

const SR: f64 = 44_100.0;

/// Renders `sound` playing `pattern` (a pattern body, such as `A3:1/4 >>
/// E4:1/4`) at 120 BPM, where a whole note lasts 2 seconds. Returns the
/// left and the right channel from the song's start.
fn render_stereo(sound: &str, pattern: &str, seconds: f64) -> Result<(Vec<f32>, Vec<f32>), String> {
    let lace = format!(
        "ctx tempo = 120\nctx time = 4/4\n\n\
         synth s {{\n  out = {sound}\n}}\n\n\
         pattern p = {{\n  {pattern}\n}}\n\n\
         track t {{\n  s plays p\n}}\n\n\
         section main {{\n  t:8bars\n}}\n\n\
         song tune {{\n  ctx tempo = 120\n  ctx time = 4/4\n  structure {{ main }}\n}}\n\n\
         play(tune)\n"
    );
    let config = RenderConfig { sample_rate: SR, duration_seconds: seconds, channels: 2, rng_seed: Some(DEFAULT_RNG_SEED) };
    let samples = render_to_samples(&lace, &config).map_err(|e| e.to_string())?;
    Ok((samples.chunks(2).map(|f| f[0]).collect(), samples.chunks(2).map(|f| f[1]).collect()))
}

fn render(sound: &str, pattern: &str, seconds: f64) -> Vec<f32> {
    render_stereo(sound, pattern, seconds).unwrap_or_else(|e| panic!("`{sound}` does not render: {e}")).0
}

fn window(x: &[f32], from_s: f64, to_s: f64) -> &[f32] {
    &x[(from_s * SR) as usize..((to_s * SR) as usize).min(x.len())]
}

/// The level of the partial at `freq` in `x`, through a Hann window
/// (Goertzel), as an amplitude.
fn partial(x: &[f32], freq: f64) -> f64 {
    let n = x.len() as f64;
    let w = 2.0 * std::f64::consts::PI * freq / SR;
    let (mut re, mut im) = (0.0, 0.0);
    for (i, &s) in x.iter().enumerate() {
        let hann = 0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / (n - 1.0)).cos();
        let v = s as f64 * hann;
        re += v * (w * i as f64).cos();
        im += v * (w * i as f64).sin();
    }
    2.0 * (re * re + im * im).sqrt() / (n * 0.5)
}

fn db(ratio: f64) -> f64 {
    20.0 * ratio.max(1e-12).log10()
}

fn rms(x: &[f32]) -> f64 {
    (x.iter().map(|&s| (s as f64).powi(2)).sum::<f64>() / x.len().max(1) as f64).sqrt()
}

fn peak(x: &[f32]) -> f64 {
    x.iter().fold(0.0f64, |m, &s| m.max(s.abs() as f64))
}

/// The frequency of a pure tone in `frame`, from its upward zero crossings,
/// with the fraction of a sample between two samples.
fn tone_frequency(frame: &[f32]) -> f64 {
    let crossings: Vec<f64> = frame
        .windows(2)
        .enumerate()
        .filter(|(_, w)| w[0] < 0.0 && w[1] >= 0.0)
        .map(|(i, w)| i as f64 + (w[0] / (w[0] - w[1])) as f64)
        .collect();
    if crossings.len() < 2 {
        return 0.0;
    }
    (crossings.len() - 1) as f64 * SR / (crossings[crossings.len() - 1] - crossings[0])
}

/// The pitch of a pure tone at `at_s`, over 12 ms around it.
fn pitch_at(x: &[f32], at_s: f64) -> f64 {
    tone_frequency(window(x, at_s - 0.006, at_s + 0.006))
}

const A3: f64 = 220.0;
const E4: f64 = 329.627_556;
const A4: f64 = 440.0;

/// A3 from 0 to 1 s, and E4 from 0.5 s to 1.5 s: the notes overlap from 0.5
/// to 1 s.
const OVERLAPPING: &str = "A3:1/2 >> r:1/2\n  + r:1/4 >> E4:1/2 >> r:1/4";

/// A3 from 0 to 0.5 s, and E4 from 1 to 1.5 s: the notes do not overlap.
const APART: &str = "A3:1/4 >> r:1/4 >> E4:1/4 >> r:1/4";

// ── Mono ────────────────────────────────────────────────────────────────────

#[test]
fn a_mono_sound_plays_one_note_at_a_time() {
    let poly = render("sine(@pitch) -> adsr(0.005, 0.1, 0.8, 0.3)", OVERLAPPING, 2.0);
    let mono = render("sine(@pitch) -> voices(\"mono\") -> adsr(0.005, 0.1, 0.8, 0.3)", OVERLAPPING, 2.0);
    let both = |x: &[f32], from: f64, to: f64| {
        let w = window(x, from, to);
        (partial(w, A3), partial(w, E4))
    };
    let (poly_a, poly_e) = both(&poly, 0.6, 0.95);
    let (mono_a, mono_e) = both(&mono, 0.6, 0.95);
    let (cut_a, cut_e) = both(&mono, 0.51, 0.6);
    eprintln!(
        "while the notes overlap: poly A3 {:.1} dB, E4 {:.1} dB; mono A3 {:.1} dB, E4 {:.1} dB; mono A3 against E4 in the 90 ms after the cut {:.1} dB",
        db(poly_a), db(poly_e), db(mono_a), db(mono_e), db(cut_a / cut_e)
    );
    assert!(db(poly_a / poly_e).abs() < 3.0, "a poly sound plays both notes: A3 {:.1} dB, E4 {:.1} dB", db(poly_a), db(poly_e));
    assert!(db(mono_a / mono_e) < -60.0, "a mono sound lets go of A3 when E4 starts: A3 is {:.1} dB under E4", db(mono_a / mono_e));
    assert!(db(cut_a / cut_e) < -30.0, "the cut A3 is gone within 10 ms: A3 is {:.1} dB under E4", db(cut_a / cut_e));
    assert!(db(mono_e / poly_e).abs() < 1.0, "E4 plays at its own level: {:.1} dB off", db(mono_e / poly_e));
}

/// The largest second difference of `x`: how sharply the signal turns from
/// one sample to the next. A sine of amplitude `a` at `f` turns by at most
/// `a·(2πf/SR)²`. A step turns by the size of the step.
fn sharpest_turn(x: &[f32]) -> f64 {
    x.windows(3).fold(0.0f64, |m, w| m.max((w[2] as f64 - 2.0 * w[1] as f64 + w[0] as f64).abs()))
}

#[test]
fn a_mono_sound_cuts_the_old_note_without_a_click() {
    let mono = render("sine(@pitch) -> voices(\"mono\") -> adsr(0.005, 0.1, 0.8, 0.3)", OVERLAPPING, 2.0);
    let around_cut = window(&mono, 0.49, 0.53);
    let held = window(&mono, 0.3, 0.45);
    let (cut, smooth) = (sharpest_turn(around_cut), sharpest_turn(held));
    eprintln!("sharpest turn: {cut:.5} around the cut, {smooth:.5} while A3 is held (peak {:.3})", peak(held));
    // A3 alone turns by about 0.0010 at this level. A cut at a peak of the
    // wave would turn by the whole amplitude, 0.17.
    assert!(cut < 0.01, "the cut turns by {cut:.5}, a click");
}

#[test]
fn a_mono_sound_goes_back_to_a_note_still_held() {
    // A3 is held from 0 to 1.5 s, E4 from 0.5 to 1 s.
    let pattern = "A3:3/4 >> r:1/4\n  + r:1/4 >> E4:1/4 >> r:1/2";
    let mono = render("sine(@pitch) -> voices(\"mono\") -> adsr(0.005, 0.1, 0.8, 0.3)", pattern, 2.0);
    let back = window(&mono, 1.1, 1.45);
    eprintln!("after E4 ends: A3 {:.1} dB, E4 {:.1} dB", db(partial(back, A3)), db(partial(back, E4)));
    assert!(partial(back, A3) > 0.05, "A3 sounds again when E4 ends: {:.1} dB", db(partial(back, A3)));
    assert!(db(partial(back, E4) / partial(back, A3)) < -40.0, "E4 has ended");
}

// ── Legato ──────────────────────────────────────────────────────────────────

/// The level of a tone in 5 ms frames every 2.5 ms from `from_s` to `to_s`:
/// the peak of each frame. A frame holds a whole cycle of A3 and above, so
/// it reads the tone's amplitude.
fn levels(x: &[f32], from_s: f64, to_s: f64) -> Vec<f64> {
    let mut out = Vec::new();
    let mut t = from_s;
    while t + 0.005 <= to_s {
        out.push(peak(window(x, t, t + 0.005)));
        t += 0.0025;
    }
    out
}

#[test]
fn a_legato_note_carries_on_the_envelope_of_the_note_it_takes_over() {
    // A 100 ms attack: a new attack at 0.5 s would dip to silence.
    let mono = render("sine(@pitch) -> voices(\"mono\") -> adsr(0.1, 0.1, 1.0, 0.3)", OVERLAPPING, 2.0);
    let legato = render("sine(@pitch) -> voices(\"legato\") -> adsr(0.1, 0.1, 1.0, 0.3)", OVERLAPPING, 2.0);
    let held = levels(&legato, 0.3, 0.45).into_iter().fold(0.0, f64::max);
    let lowest = |x: &[f32]| levels(x, 0.45, 0.7).into_iter().fold(f64::MAX, f64::min);
    let (mono_low, legato_low) = (lowest(&mono), lowest(&legato));
    eprintln!("held level {held:.4}; lowest level from 0.45 to 0.7 s: mono {mono_low:.4}, legato {legato_low:.4}");
    assert!(mono_low < 0.2 * held, "a mono note starts its envelope again: lowest {mono_low:.4} of {held:.4}");
    assert!(legato_low > 0.95 * held, "a legato note has no new attack: lowest {legato_low:.4} of {held:.4}");
    let after = window(&legato, 0.6, 0.95);
    assert!(db(partial(after, A3) / partial(after, E4)) < -60.0, "a legato sound plays one note at a time");
}

#[test]
fn a_legato_note_after_a_gap_starts_with_its_attack() {
    let legato = render("sine(@pitch) -> voices(\"legato\") -> adsr(0.1, 0.1, 1.0, 0.05)", APART, 2.0);
    let held = levels(&legato, 0.3, 0.45).into_iter().fold(0.0, f64::max);
    let start = peak(window(&legato, 1.0, 1.01));
    eprintln!("level in the first 10 ms of E4: {start:.4} of {held:.4}");
    assert!(start < 0.15 * held, "E4 starts from silence: {start:.4} of {held:.4}");
    assert!(partial(window(&legato, 1.2, 1.45), E4) > 0.05, "E4 plays");
}

// ── Glide ───────────────────────────────────────────────────────────────────

/// A3 from 0 to 1 s and A4 from 0.5 to 1.5 s.
const OVERLAPPING_OCTAVE: &str = "A3:1/2 >> r:1/2\n  + r:1/4 >> A4:1/2 >> r:1/4";

/// Where a glide of `seconds` from `from` to `to` Hz is `t` seconds after it
/// starts: a straight line in semitones.
fn glide_pitch(from: f64, to: f64, seconds: f64, t: f64) -> f64 {
    from * (to / from).powf((t / seconds).clamp(0.0, 1.0))
}

/// Checks that `x` glides from `from` to `to` Hz over `seconds` from
/// `start` on, within 1.5 %, and holds `to` afterwards.
fn assert_glides(x: &[f32], start: f64, from: f64, to: f64, seconds: f64) {
    let mut worst: f64 = 0.0;
    let mut t = 0.02;
    while t <= seconds + 0.1 {
        let want = glide_pitch(from, to, seconds, t);
        let got = pitch_at(x, start + t);
        eprintln!("  {:>4.0} ms: {got:7.2} Hz, want {want:7.2} Hz", t * 1000.0);
        worst = worst.max((got / want - 1.0).abs());
        t += 0.02;
    }
    assert!(worst < 0.015, "the pitch strays {:.1} % from the glide", worst * 100.0);
}

#[test]
fn a_mono_glide_slides_the_pitch_to_the_new_note_over_the_glide_time() {
    let x = render("sine(@pitch) -> voices(\"mono\", glide: 200ms) -> adsr(0.005, 0.1, 1.0, 0.1)", OVERLAPPING_OCTAVE, 2.0);
    assert_glides(&x, 0.5, A3, A4, 0.2);
}

#[test]
fn a_legato_glide_slides_the_pitch_without_a_new_attack() {
    let x = render("sine(@pitch) -> voices(\"legato\", glide: 200ms) -> adsr(0.1, 0.1, 1.0, 0.1)", OVERLAPPING_OCTAVE, 2.0);
    assert_glides(&x, 0.5, A3, A4, 0.2);
    let held = levels(&x, 0.3, 0.45).into_iter().fold(0.0, f64::max);
    let lowest = levels(&x, 0.45, 0.8).into_iter().fold(f64::MAX, f64::min);
    assert!(lowest > 0.95 * held, "the level holds through the glide: lowest {lowest:.4} of {held:.4}");
}

/// A3 from 0 to 0.5 s and A4 from 1 to 1.5 s.
const APART_OCTAVE: &str = "A3:1/4 >> r:1/4 >> A4:1/4 >> r:1/4";

#[test]
fn a_poly_glide_slides_each_new_note_from_the_last_note_played() {
    let x = render("sine(@pitch) -> voices(glide: 200ms) -> adsr(0.005, 0.1, 1.0, 0.05)", APART_OCTAVE, 2.0);
    assert_glides(&x, 1.0, A3, A4, 0.2);
}

#[test]
fn a_glide_only_on_overlapping_notes_lets_a_note_after_a_gap_start_on_its_pitch() {
    for mode in ["poly", "mono"] {
        let apart = render(&format!("sine(@pitch) -> voices(\"{mode}\", glide: 200ms, legato_glide: true) -> adsr(0.005, 0.1, 1.0, 0.05)"), APART_OCTAVE, 2.0);
        for t in [1.02, 1.1, 1.2] {
            let got = pitch_at(&apart, t);
            assert!((got / A4 - 1.0).abs() < 0.005, "{mode}: A4 after a gap plays at {got:.2} Hz {:.0} ms in", (t - 1.0) * 1000.0);
        }
    }
    // A poly sound plays both overlapping notes, so the glide is measured
    // on a mono one.
    let overlapping = render("sine(@pitch) -> voices(\"mono\", glide: 200ms, legato_glide: true) -> adsr(0.005, 0.1, 1.0, 0.05)", OVERLAPPING_OCTAVE, 2.0);
    assert_glides(&overlapping, 0.5, A3, A4, 0.2);
}

#[test]
fn the_second_oscillator_glides_with_the_note() {
    // Only the second oscillator sounds, an octave up.
    let x = render(
        "sine(@pitch) -> blend(\"sine\", semitones: 12, mix: 1) -> voices(\"legato\", glide: 200ms) -> adsr(0.005, 0.1, 1.0, 0.1)",
        OVERLAPPING_OCTAVE,
        2.0,
    );
    assert_glides(&x, 0.5, 2.0 * A3, 2.0 * A4, 0.2);
}

// ── Unison ──────────────────────────────────────────────────────────────────

/// 50 cents down and up from A4.
const A4_DOWN: f64 = 427.474_054;
const A4_UP: f64 = 452.892_984;

fn held_a4(sound: &str) -> (Vec<f32>, Vec<f32>) {
    render_stereo(sound, "A4:1/1", 2.5).unwrap_or_else(|e| panic!("`{sound}` does not render: {e}"))
}

#[test]
fn unison_plays_copies_of_the_note_at_the_detuned_pitches() {
    for source in ["sine(@pitch)", "wavetable(@pitch, 0)", "fm(sine(@pitch), sine(@pitch * 2), 120)", "sine(@pitch) -> blend(\"sine\", mix: 0.5)"] {
        let (one, _) = held_a4(&format!("{source} -> adsr(0.005, 0.1, 1.0, 0.1)"));
        let (three, _) = held_a4(&format!("{source} -> voices(unison: 3, detune: 50) -> adsr(0.005, 0.1, 1.0, 0.1)"));
        let (one, three) = (window(&one, 0.2, 1.8), window(&three, 0.2, 1.8));
        let alone = partial(one, A4);
        let rel = |f: f64| db(partial(three, f) / alone);
        eprintln!(
            "{source}: unison 3 at 50 cents against one voice: {:.1} dB down, {:.1} dB at the note, {:.1} dB up, {:.1} dB between",
            rel(A4_DOWN), rel(A4), rel(A4_UP), rel(433.7)
        );
        // Each of three copies has 1 / √3 of the level: -4.8 dB.
        for f in [A4_DOWN, A4, A4_UP] {
            assert!((rel(f) - -4.8).abs() < 1.5, "{source}: the copy at {f:.1} Hz is at {:.1} dB, want -4.8 dB", rel(f));
        }
        assert!(rel(433.7) < -30.0, "{source}: nothing sounds between the copies: {:.1} dB", rel(433.7));
        assert!(db(partial(one, A4_DOWN) / alone) < -40.0, "{source}: one voice has no detuned copy");
    }
}

#[test]
fn spread_places_the_copies_across_the_stereo_field() {
    let side = |spread: f64| {
        let (l, r) = held_a4(&format!("sine(@pitch) -> voices(unison: 2, detune: 50, spread: {spread}) -> adsr(0.005, 0.1, 1.0, 0.1)"));
        let (l, r) = (window(&l, 0.2, 1.8), window(&r, 0.2, 1.8));
        // How much louder the lower copy is on the left than on the right,
        // and the upper copy on the right than on the left.
        (db(partial(l, A4_DOWN) / partial(r, A4_DOWN)), db(partial(r, A4_UP) / partial(l, A4_UP)))
    };
    let (none_down, none_up) = side(0.0);
    let (half_down, half_up) = side(0.5);
    let (full_down, full_up) = side(1.0);
    eprintln!("left over right for the lower copy, right over left for the upper: spread 0 {none_down:.1}/{none_up:.1} dB, 0.5 {half_down:.1}/{half_up:.1} dB, 1 {full_down:.1}/{full_up:.1} dB");
    assert!(none_down.abs() < 0.1 && none_up.abs() < 0.1, "without spread both sides are the same");
    // At spread 0.5 the copies sit at pan -0.5 and 0.5: cos(π/8) against
    // sin(π/8) is 7.7 dB.
    assert!((half_down - 7.7).abs() < 0.5 && (half_up - 7.7).abs() < 0.5, "spread 0.5 gives 7.7 dB");
    assert!(full_down > 40.0 && full_up > 40.0, "full spread puts each copy on its own side");
}

#[test]
fn unison_is_as_loud_as_one_voice() {
    let level = |n: u32| {
        let (l, r) = render_stereo(
            &format!("saw(@pitch) -> voices(unison: {n}, detune: 25, spread: 0.7) -> adsr(0.005, 0.1, 1.0, 0.1)"),
            "A2:2/1",
            4.0,
        )
        .unwrap();
        let (left, right) = (rms(window(&l, 0.1, 3.9)), rms(window(&r, 0.1, 3.9)));
        (peak(&l).max(peak(&r)), (left * left + right * right).sqrt())
    };
    let (one_peak, one_rms) = level(1);
    for n in 2..=8 {
        let (p, r) = level(n);
        eprintln!("unison {n}: peak {:.2} dB, level {:.2} dB against one voice", db(p / one_peak), db(r / one_rms));
        assert!(db(r / one_rms).abs() < 1.5, "unison {n} is {:.1} dB away from the level of one voice", db(r / one_rms));
        // The copies can line up at most all at once, which is √n above one voice.
        assert!(p <= one_peak * (n as f64).sqrt() * 1.01, "unison {n} peaks {:.2} dB above one voice", db(p / one_peak));
    }
}

// ── The voice limit ─────────────────────────────────────────────────────────

/// A2 held for 4 s under 24 short notes in a row, each ringing out for 3 s.
const CROWDED: &str = "A2:2/1\n  + C4:1/16 >> D4:1/16 >> E4:1/16 >> F4:1/16 >> G4:1/16 >> A4:1/16 >> B4:1/16 >> C5:1/16 \
    >> C4:1/16 >> D4:1/16 >> E4:1/16 >> F4:1/16 >> G4:1/16 >> A4:1/16 >> B4:1/16 >> C5:1/16 \
    >> C4:1/16 >> D4:1/16 >> E4:1/16 >> F4:1/16 >> G4:1/16 >> A4:1/16 >> B4:1/16 >> C5:1/16";

#[test]
fn a_held_note_outlasts_released_notes_when_the_voices_run_out() {
    let x = render("sine(@pitch) -> adsr(0.005, 0.1, 0.8, 3.0)", CROWDED, 4.0);
    let before = partial(window(&x, 0.05, 0.12), 110.0);
    let after = partial(window(&x, 3.0, 3.9), 110.0);
    eprintln!("held A2: {:.1} dB at the start, {:.1} dB after 24 notes", db(before), db(after));
    assert!(db(after / before).abs() < 1.0, "the held A2 lost {:.1} dB to the notes after it", db(before / after));
}

#[test]
fn a_voice_that_makes_room_for_a_new_note_does_not_click() {
    let x = render("sine(@pitch) -> adsr(0.005, 0.1, 0.8, 3.0)", CROWDED, 4.0);
    let turn = sharpest_turn(&x);
    eprintln!("sharpest turn over 24 notes: {turn:.5} (peak {:.3})", peak(&x));
    // The notes reach C5 (523 Hz). Twelve of them at full level would turn
    // by about 0.004. A voice cut at its peak turns by 0.17.
    assert!(turn < 0.015, "a voice clicks: the signal turns by {turn:.5}");
}

// ── The text ────────────────────────────────────────────────────────────────

#[test]
fn voices_after_the_envelope_do_not_build() {
    let error = render_stereo("saw(@pitch) -> adsr(0.01, 0.1, 0.8, 0.1) -> voices(\"mono\")", "A4:4", 0.5)
        .expect_err("voices on the sum of the notes have no note to play");
    assert!(error.contains("Move `voices` before the adsr stage"), "{error}");
}

#[test]
fn an_unknown_voice_mode_says_which_modes_there_are() {
    let error = render_stereo("saw(@pitch) -> voices(\"drone\") -> adsr(0.01, 0.1, 0.8, 0.1)", "A4:4", 0.5)
        .expect_err("there is no drone mode");
    assert!(error.contains("\"poly\", \"mono\" or \"legato\""), "{error}");
}

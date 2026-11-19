//! `vocal(...)` in the language: how its arguments become a `VocalEdit`, which
//! errors it gives, and what a render of it sounds like.
//!
//! Tests of the arguments read the edit with `vocal_edits_in`, which runs the
//! program with the vocal engine turned off. The tests at the end render audio
//! and need the engine.

use lovelace::vocal::testing::{sing, SungNote, Voice};
use lovelace::vocal::{Curve, Key, NoteEdit, Scale, VocalEdit};
use lovelace::{render_to_samples_with_base, vocal_edits_in, write_wav, RenderConfig};
use std::path::PathBuf;

const SAMPLE_RATE: u32 = 44_100;

/// A fresh directory holding `take.wav`, a short mono sine.
fn directory_with_take(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("lovelace_vocal_{tag}_{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create temp dir");
    let seconds = 0.5;
    let samples: Vec<f32> = (0..(SAMPLE_RATE as f64 * seconds) as usize)
        .map(|i| 0.4 * (std::f32::consts::TAU * 220.0 * i as f32 / SAMPLE_RATE as f32).sin())
        .collect();
    write_wav(dir.join("take.wav"), &samples, SAMPLE_RATE, 1).expect("write take.wav");
    dir
}

/// The edits that `sample s = <expression>` records.
fn edits_of(dir: &std::path::Path, expression: &str) -> Result<Vec<VocalEdit>, String> {
    vocal_edits_in(&format!("sample s = {expression}"), Some(dir))
}

/// The one edit that `vocal(file("take.wav"), <arguments>)` records.
fn edit_of(dir: &std::path::Path, arguments: &str) -> VocalEdit {
    let call = format!("vocal(file(\"take.wav\"), {arguments})");
    let mut edits = edits_of(dir, &call).unwrap_or_else(|error| panic!("{call} failed: {error}"));
    assert_eq!(edits.len(), 1, "{call} must record one edit");
    edits.remove(0)
}

/// The error message that `vocal(file("take.wav"), <arguments>)` fails with.
fn error_of(dir: &std::path::Path, arguments: &str) -> String {
    let call = format!("vocal(file(\"take.wav\"), {arguments})");
    match edits_of(dir, &call) {
        Ok(edits) => panic!("{call} must fail, but recorded {edits:?}"),
        Err(error) => error,
    }
}

fn a_minor() -> Key {
    Key::new(9, Scale::MINOR)
}

// ── Arguments become a VocalEdit ────────────────────────────────────────────

#[test]
fn a_call_with_only_a_sample_records_the_default_edit() {
    let dir = directory_with_take("default");
    let edits = edits_of(&dir, "vocal(file(\"take.wav\"))").expect("run");
    assert_eq!(edits, vec![VocalEdit::default()]);
}

#[test]
fn numbers_fill_tune_vibrato_and_drift() {
    let dir = directory_with_take("numbers");
    let edit = edit_of(&dir, "tune: 0.8, vibrato: 0.5, drift: 0");
    assert_eq!(edit, VocalEdit { tune: 0.8, vibrato: 0.5, drift: 0.0, ..VocalEdit::default() });
}

#[test]
fn a_whole_number_fills_harmony_and_may_be_negative() {
    let dir = directory_with_take("harmony");
    assert_eq!(edit_of(&dir, "harmony: 2").harmony, 2);
    assert_eq!(edit_of(&dir, "harmony: -3").harmony, -3);
}

#[test]
fn a_key_written_as_text_and_as_a_literal_are_the_same_key() {
    let dir = directory_with_take("key");
    let text = edit_of(&dir, "key: \"A minor\"");
    let literal = edit_of(&dir, "key: A minor");
    assert_eq!(text.key, Some(a_minor()));
    assert_eq!(text, literal);
}

#[test]
fn a_key_literal_with_a_flat_root_and_a_major_scale_reads_correctly() {
    let dir = directory_with_take("key_flat");
    assert_eq!(edit_of(&dir, "key: Bb major").key, Some(Key::new(10, Scale::MAJOR)));
    assert_eq!(edit_of(&dir, "key: \"F# dorian\"").key, Some(Key::new(6, Scale::DORIAN)));
}

#[test]
fn glide_takes_seconds_or_a_duration() {
    let dir = directory_with_take("glide");
    assert_eq!(edit_of(&dir, "glide: 0.1").glide, 0.1);
    assert_eq!(edit_of(&dir, "glide: 0").glide, 0.0);
    assert_eq!(edit_of(&dir, "glide: 40ms").glide, 0.04);
    assert_eq!(edit_of(&dir, "glide: 2s").glide, 2.0);
}

#[test]
fn a_number_for_a_curve_holds_for_the_whole_take() {
    let dir = directory_with_take("curve_number");
    let edit = edit_of(&dir, "transpose: -12, gender: -0.4, tension: 0.25, breath: 1, formant: 3");
    assert_eq!(edit.transpose, Curve(vec![(0.0, -12.0)]));
    assert_eq!(edit.gender, Curve(vec![(0.0, -0.4)]));
    assert_eq!(edit.tension, Curve(vec![(0.0, 0.25)]));
    assert_eq!(edit.breath, Curve(vec![(0.0, 1.0)]));
    assert_eq!(edit.formant, Curve(vec![(0.0, 3.0)]));
}

#[test]
fn a_written_zero_for_a_curve_is_the_same_as_writing_nothing() {
    let dir = directory_with_take("curve_zero");
    let written = edit_of(&dir, "transpose: 0, formant: 0, gender: 0, breath: 0, tension: 0");
    assert_eq!(written, VocalEdit::default());
}

#[test]
fn a_line_gives_its_breakpoints_in_seconds() {
    let dir = directory_with_take("line");
    let edit = edit_of(&dir, "formant: line { 0: 0, 1.5: 3, 4: -2 }, breath: line { 0: 0, 4: 0.6 }");
    assert_eq!(edit.formant, Curve(vec![(0.0, 0.0), (1.5, 3.0), (4.0, -2.0)]));
    assert_eq!(edit.breath, Curve(vec![(0.0, 0.0), (4.0, 0.6)]));
}

#[test]
fn a_bend_gives_its_breakpoints_in_seconds() {
    let dir = directory_with_take("bend");
    let edit = edit_of(&dir, "bend: line { 1.12: 0, 1.24: 0.35, 1.36: 0 }");
    assert_eq!(edit.bend, Curve(vec![(1.12, 0.0), (1.24, 0.35), (1.36, 0.0)]));
    assert_eq!(edit.transpose, Curve::default());
}

#[test]
fn a_curve_with_an_easing_keeps_its_shape() {
    let dir = directory_with_take("curve_easing");
    let edit = edit_of(&dir, "transpose: curve(\"exponential\") { 0: 0, 2: 7 }");
    assert_eq!(edit.transpose.at(0.0), 0.0);
    assert_eq!(edit.transpose.at(2.0), 7.0);
    // A rising exponential curve is `(1 - e^(-5t)) / (1 - e^(-5))` of the way
    // at fraction `t`. Halfway in time that is 92.4 percent of the way up.
    let halfway = 7.0 * (1.0 - (-2.5f32).exp()) / (1.0 - (-5.0f32).exp());
    assert!(
        (edit.transpose.at(1.0) - halfway).abs() < 0.01,
        "the curve is at {} halfway, and the easing asks for {halfway}",
        edit.transpose.at(1.0)
    );
}

#[test]
fn a_step_curve_holds_each_value_until_the_next_point() {
    let dir = directory_with_take("curve_step");
    let edit = edit_of(&dir, "transpose: curve(\"step\") { 0: 0, 2: 7 }");
    assert_eq!(edit.transpose.at(1.0), 0.0);
    assert_eq!(edit.transpose.at(1.999), 0.0);
    assert_eq!(edit.transpose.at(2.001), 7.0);
}

#[test]
fn a_line_with_times_in_milliseconds_gives_seconds() {
    let dir = directory_with_take("line_ms");
    let edit = edit_of(&dir, "gender: line { 0: 0, 500ms: 1 }");
    assert_eq!(edit.gender, Curve(vec![(0.0, 0.0), (0.5, 1.0)]));
}

#[test]
fn notes_give_their_times_and_the_fields_that_were_written() {
    let dir = directory_with_take("notes");
    let edit = edit_of(
        &dir,
        "notes: [{ at: 1.2, length: 0.45, pitch: 62 }, \
                 { at: 2.05, length: 0.3, pitch: 64.3, vibrato: 0.5 }, \
                 { at: 3, length: 0.25, drift: 0 }]",
    );
    assert_eq!(
        edit.notes,
        vec![
            NoteEdit { at: 1.2, length: 0.45, pitch: Some(62.0), vibrato: None, drift: None },
            NoteEdit { at: 2.05, length: 0.3, pitch: Some(64.3), vibrato: Some(0.5), drift: None },
            NoteEdit { at: 3.0, length: 0.25, pitch: None, vibrato: None, drift: Some(0.0) },
        ]
    );
}

#[test]
fn an_mp3_file_is_a_take_like_a_wav_file() {
    let fixtures = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let edits = vocal_edits_in("sample s = vocal(file(\"sine_440_mono.mp3\"), tune: 1)", Some(&fixtures))
        .expect("an MP3 file must load as a sample");
    assert_eq!(edits, vec![VocalEdit { tune: 1.0, ..VocalEdit::default() }]);
}

#[test]
fn the_fields_of_a_note_need_no_comma_between_them() {
    let dir = directory_with_take("note_no_comma");
    let edit = edit_of(&dir, "notes: [{\n  length: 0.45\n  at: 1.2\n  pitch: 62\n}]");
    assert_eq!(
        edit.notes,
        vec![NoteEdit { at: 1.2, length: 0.45, pitch: Some(62.0), vibrato: None, drift: None }]
    );
}

#[test]
fn the_fields_of_a_note_may_come_in_any_order() {
    let dir = directory_with_take("note_order");
    let edit = edit_of(&dir, "notes: [{ pitch: 62, length: 0.45, at: 1.2 }]");
    assert_eq!(
        edit.notes,
        vec![NoteEdit { at: 1.2, length: 0.45, pitch: Some(62.0), vibrato: None, drift: None }]
    );
}

#[test]
fn a_pitch_literal_in_a_note_is_its_midi_number() {
    let dir = directory_with_take("note_pitch");
    let edit = edit_of(&dir, "notes: [{ at: 1, length: 0.5, pitch: D4 }, { at: 2, length: 0.5, pitch: A4 }]");
    assert_eq!(edit.notes[0].pitch, Some(62.0));
    assert_eq!(edit.notes[1].pitch, Some(69.0));
}

#[test]
fn an_empty_array_of_notes_is_no_notes() {
    let dir = directory_with_take("notes_empty");
    assert_eq!(edit_of(&dir, "notes: []"), VocalEdit::default());
}

#[test]
fn named_arguments_mean_the_same_in_any_order() {
    let dir = directory_with_take("order");
    let forward = edit_of(&dir, "key: \"A minor\", tune: 1, glide: 40ms, harmony: 2, gender: -0.4");
    let backward = edit_of(&dir, "gender: -0.4, harmony: 2, glide: 40ms, tune: 1, key: \"A minor\"");
    let shuffled = edit_of(&dir, "tune: 1, gender: -0.4, key: \"A minor\", harmony: 2, glide: 40ms");
    assert_eq!(forward.key, Some(a_minor()));
    assert_eq!(forward.harmony, 2);
    assert_eq!(forward, backward);
    assert_eq!(forward, shuffled);
}

#[test]
fn positional_arguments_follow_the_slot_order() {
    let dir = directory_with_take("positional");
    let edits = edits_of(&dir, "vocal(file(\"take.wav\"), \"A minor\", 0.8, 0.1)").expect("run");
    assert_eq!(
        edits,
        vec![VocalEdit { key: Some(a_minor()), tune: 0.8, glide: 0.1, ..VocalEdit::default() }]
    );
}

#[test]
fn an_unknown_argument_name_is_a_compile_error() {
    let dir = directory_with_take("unknown_name");
    let error = error_of(&dir, "volume: 1");
    assert!(error.contains("`vocal` has no parameter `volume`"), "{error}");
}

#[test]
fn every_call_in_a_program_is_recorded_in_call_order() {
    let dir = directory_with_take("order_of_calls");
    let source = "sample a = vocal(file(\"take.wav\"), tune: 0.2)\n\
                  sample b = vocal(file(\"take.wav\"), tune: 0.4)\n\
                  sample c = vocal(a, tune: 0.6)\n";
    let edits = vocal_edits_in(source, Some(&dir)).expect("run");
    let tunes: Vec<f32> = edits.iter().map(|edit| edit.tune).collect();
    assert_eq!(tunes, vec![0.2, 0.4, 0.6]);
}

#[test]
fn a_call_inside_the_edit_chain_of_a_clip_is_found() {
    let dir = directory_with_take("chain");
    let edits = edits_of(
        &dir,
        "gain(normalize(fade(trim(vocal(file(\"take.wav\"), key: \"A minor\", tune: 0.8), 0.1, 0.4), 0.01, 0.02)), -3)",
    )
    .expect("run");
    assert_eq!(edits, vec![VocalEdit { key: Some(a_minor()), tune: 0.8, ..VocalEdit::default() }]);
}

#[test]
fn the_examples_in_the_spec_read_as_written() {
    let dir = directory_with_take("spec");
    std::fs::create_dir_all(dir.join("takes")).expect("create takes");
    std::fs::copy(dir.join("take.wav"), dir.join("takes/verse.wav")).expect("copy take");
    let source = r#"
sample take = file("takes/verse.wav")

// Fix the pitch.
sample lead = vocal(take, key: "A minor", tune: 0.8)

// The hard auto-tune sound.
sample robot = vocal(take, key: "A minor", tune: 1, glide: 0, vibrato: 0, drift: 0)

// A harmony a third above, with a darker voice.
sample third = vocal(take, key: "A minor", tune: 1, harmony: 2, gender: -0.4)

// A voice that changes while it sings.
sample morph = vocal(take, formant: line { 0: 0, 4: 3 }, breath: line { 0: 0, 4: 0.6 })

// Move single notes by hand.
sample fixed = vocal(take, notes: [
  { at: 1.20, length: 0.45, pitch: D4 },
  { at: 2.05, length: 0.30, pitch: 64.3, vibrato: 0.5 },
])
"#;
    let edits = vocal_edits_in(source, Some(&dir)).expect("the examples run");
    let key = Some(a_minor());
    assert_eq!(edits.len(), 5);
    assert_eq!(edits[0], VocalEdit { key, tune: 0.8, ..VocalEdit::default() });
    assert_eq!(
        edits[1],
        VocalEdit { key, tune: 1.0, glide: 0.0, vibrato: 0.0, drift: 0.0, ..VocalEdit::default() }
    );
    assert_eq!(
        edits[2],
        VocalEdit { key, tune: 1.0, harmony: 2, gender: Curve::constant(-0.4), ..VocalEdit::default() }
    );
    assert_eq!(edits[3].formant, Curve(vec![(0.0, 0.0), (4.0, 3.0)]));
    assert_eq!(edits[3].breath, Curve(vec![(0.0, 0.0), (4.0, 0.6)]));
    assert_eq!(edits[4].notes.len(), 2);
    assert_eq!(edits[4].notes[1].vibrato, Some(0.5));
}

#[test]
fn a_program_without_a_call_records_no_edit() {
    let dir = directory_with_take("none");
    assert_eq!(edits_of(&dir, "file(\"take.wav\")").expect("run"), Vec::<VocalEdit>::new());
}

#[test]
fn a_program_that_does_not_parse_is_an_error() {
    let dir = directory_with_take("parse_error");
    let error = vocal_edits_in("sample s = vocal(file(", Some(&dir)).expect_err("must fail");
    assert!(!error.is_empty());
}

// ── Errors ──────────────────────────────────────────────────────────────────

#[test]
fn a_first_argument_that_is_not_a_sample_is_an_error() {
    let dir = directory_with_take("error_sample");
    let error = vocal_edits_in("sample s = vocal(3, tune: 1)", Some(&dir)).expect_err("must fail");
    assert!(
        error.contains("vocal() needs a sample as its first argument, such as vocal(file(\"take.wav\"), tune: 1)."),
        "{error}"
    );
}

#[test]
fn text_that_is_not_a_key_is_an_error() {
    let dir = directory_with_take("error_key_text");
    let error = error_of(&dir, "key: \"H minor\"");
    assert!(
        error.contains("vocal() could not read \"H minor\" as a key. Write a root and a scale, such as key: \"A minor\"."),
        "{error}"
    );
}

#[test]
fn a_key_of_the_wrong_type_is_an_error() {
    let dir = directory_with_take("error_key_type");
    let error = error_of(&dir, "key: 3");
    assert!(
        error.contains("vocal() needs a key for key, such as key: \"A minor\" or key: A minor. It received a value of type int."),
        "{error}"
    );
}

#[test]
fn a_number_argument_of_the_wrong_type_is_an_error() {
    let dir = directory_with_take("error_number");
    let error = error_of(&dir, "tune: \"high\"");
    assert!(
        error.contains("vocal() needs a number for tune, such as tune: 0.8. It received a value of type string."),
        "{error}"
    );
    let error = error_of(&dir, "vibrato: 440hz");
    assert!(
        error.contains("vocal() needs a number for vibrato, such as vibrato: 0.5. It received a value of type Frequency."),
        "{error}"
    );
}

#[test]
fn a_fraction_for_harmony_is_an_error() {
    let dir = directory_with_take("error_harmony");
    let error = error_of(&dir, "harmony: 1.5");
    assert!(
        error.contains("vocal() needs a whole number for harmony, such as harmony: 2. It received a value of type float."),
        "{error}"
    );
}

#[test]
fn a_glide_of_the_wrong_type_is_an_error() {
    let dir = directory_with_take("error_glide");
    let error = error_of(&dir, "glide: \"slow\"");
    assert!(
        error.contains(
            "vocal() needs a number of seconds or a duration for glide, such as glide: 0.04 or glide: 40ms. It received a value of type string."
        ),
        "{error}"
    );
}

#[test]
fn a_curve_argument_of_the_wrong_type_is_an_error() {
    let dir = directory_with_take("error_curve");
    let error = error_of(&dir, "transpose: \"up\"");
    assert!(
        error.contains(
            "vocal() needs a number or a line for transpose, such as transpose: 2 or transpose: line { 0: 0, 4: 2 }. It received a value of type string."
        ),
        "{error}"
    );
}

#[test]
fn notes_that_are_not_an_array_are_an_error() {
    let dir = directory_with_take("error_notes_type");
    let error = error_of(&dir, "notes: 5");
    assert!(
        error.contains(
            "vocal() needs an array of notes for notes, such as notes: [{ at: 1.2, length: 0.45, pitch: 62 }]. It received a value of type int."
        ),
        "{error}"
    );
}

#[test]
fn a_note_that_is_not_an_object_is_an_error() {
    let dir = directory_with_take("error_note_type");
    let error = error_of(&dir, "notes: [{ at: 1, length: 1 }, 7]");
    assert!(
        error.contains(
            "vocal() needs an object for note 2 in notes, such as notes: [{ at: 1.2, length: 0.45, pitch: 62 }]. It received a value of type int."
        ),
        "{error}"
    );
}

#[test]
fn a_note_without_at_is_an_error() {
    let dir = directory_with_take("error_note_at");
    let error = error_of(&dir, "notes: [{ length: 0.5, pitch: 62 }]");
    assert!(
        error.contains("vocal() needs at in note 1 of notes, such as notes: [{ at: 1.2, length: 0.45, pitch: 62 }]."),
        "{error}"
    );
}

#[test]
fn a_note_without_length_is_an_error() {
    let dir = directory_with_take("error_note_length");
    let error = error_of(&dir, "notes: [{ at: 1, length: 0.5 }, { at: 2, pitch: 62 }]");
    assert!(
        error.contains("vocal() needs length in note 2 of notes, such as notes: [{ at: 1.2, length: 0.45, pitch: 62 }]."),
        "{error}"
    );
}

#[test]
fn a_note_pitch_of_the_wrong_type_is_an_error() {
    let dir = directory_with_take("error_note_pitch");
    let error = error_of(&dir, "notes: [{ at: 1, length: 0.5, pitch: \"D4\" }]");
    assert!(
        error.contains(
            "vocal() needs a number or a pitch for pitch in note 1, such as pitch: 62 or pitch: D4. It received a value of type string."
        ),
        "{error}"
    );
}

#[test]
fn a_misspelled_note_field_is_an_error() {
    let dir = directory_with_take("error_note_field");
    let error = error_of(&dir, "notes: [{ at: 1, length: 0.5, pich: 62 }]");
    assert!(
        error.contains(
            "vocal() does not know the field \"pich\" in note 1. A note takes at, length, pitch, vibrato, drift, such as notes: [{ at: 1.2, length: 0.45, pitch: 62 }]."
        ),
        "{error}"
    );
}

// ── Rendering ───────────────────────────────────────────────────────────────

fn render_config(seconds: f64) -> RenderConfig {
    RenderConfig { sample_rate: SAMPLE_RATE as f64, duration_seconds: seconds, channels: 2, rng_seed: None }
}

fn left_channel(interleaved: &[f32]) -> Vec<f32> {
    interleaved.iter().step_by(2).copied().collect()
}

#[test]
fn a_neutral_call_renders_exactly_like_no_call() {
    let dir = directory_with_take("neutral");
    let song = "song s { section m { v at beat(0) } }\nplay(s)\n";
    let render = |definition: &str| {
        let program = format!("sample v = {definition}\n{song}");
        render_to_samples_with_base(&program, &dir, &render_config(0.6)).expect("render")
    };

    let plain = render("file(\"take.wav\")");
    assert!(plain.iter().any(|sample| sample.abs() > 0.01), "the take must be audible");

    let bare_call = render("vocal(file(\"take.wav\"))");
    let written_defaults = render(
        "vocal(file(\"take.wav\"), tune: 0, vibrato: 1, drift: 1, harmony: 0, transpose: 0, formant: 0, gender: 0, breath: 0, tension: 0)",
    );
    let note_without_a_change = render("vocal(file(\"take.wav\"), notes: [{ at: 0.1, length: 0.2 }])");
    assert_eq!(bare_call, plain);
    assert_eq!(written_defaults, plain);
    assert_eq!(note_without_a_change, plain);
}

/// The pitch of `signal` in Hz, from the peak of its autocorrelation between
/// `min_hz` and `max_hz`. The peak is refined to a fraction of a sample.
fn pitch_by_autocorrelation(signal: &[f32], min_hz: f64, max_hz: f64) -> f64 {
    let rate = SAMPLE_RATE as f64;
    let shortest = (rate / max_hz).floor() as usize;
    let longest = (rate / min_hz).ceil() as usize;
    let usable = signal.len() - longest - 1;

    let correlation: Vec<f64> = (0..=longest + 1)
        .map(|lag| {
            if lag < shortest - 1 {
                return f64::MIN;
            }
            let (mut shared, mut first, mut second) = (0.0f64, 0.0f64, 0.0f64);
            for i in 0..usable {
                let (a, b) = (signal[i] as f64, signal[i + lag] as f64);
                shared += a * b;
                first += a * a;
                second += b * b;
            }
            shared / (first * second).sqrt().max(1e-12)
        })
        .collect();

    // The first lag that is a local peak and reaches 90% of the best one. The
    // lags of whole multiples of the period peak as high, and the shortest wins.
    let best = correlation[shortest..=longest].iter().cloned().fold(f64::MIN, f64::max);
    let lag = (shortest..=longest)
        .find(|&lag| {
            correlation[lag] >= 0.9 * best
                && correlation[lag] >= correlation[lag - 1]
                && correlation[lag] >= correlation[lag + 1]
        })
        .expect("the signal has a periodic peak");

    let (before, peak, after) = (correlation[lag - 1], correlation[lag], correlation[lag + 1]);
    let offset = 0.5 * (before - after) / (before - 2.0 * peak + after);
    rate / (lag as f64 + offset)
}

fn cents_between(measured_hz: f64, expected_hz: f64) -> f64 {
    1200.0 * (measured_hz / expected_hz).log2()
}

/// Write a steady note at MIDI pitch `midi` for `seconds` to `take.wav` and
/// return the directory.
fn directory_with_sung_take(tag: &str, midi: f32, seconds: f64) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("lovelace_vocal_{tag}_{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create temp dir");
    let performance = sing(&Voice::ah(), &[SungNote::steady(0.0, seconds, midi)], seconds, SAMPLE_RATE);
    write_wav(dir.join("take.wav"), &performance.audio, SAMPLE_RATE, 1).expect("write take.wav");
    dir
}

/// Render `sample s = <expression>` placed at beat 0, and return the pitch of
/// its middle second.
fn rendered_pitch(dir: &std::path::Path, expression: &str, min_hz: f64, max_hz: f64) -> f64 {
    let program = format!("sample s = {expression}\nsong t {{ section m {{ s at beat(0) }} }}\nplay(t)\n");
    let rendered = render_to_samples_with_base(&program, dir, &render_config(2.0)).expect("render");
    let middle = &left_channel(&rendered)[SAMPLE_RATE as usize / 2..SAMPLE_RATE as usize * 3 / 2];
    pitch_by_autocorrelation(middle, min_hz, max_hz)
}

#[test]
fn the_pitch_measurement_reads_an_untouched_take_within_two_cents() {
    // The two tests below trust this measurement, and it needs no engine.
    let dir = directory_with_sung_take("measure", 57.3, 2.0);
    let expected = lovelace::vocal::midi_to_hz(57.3) as f64;
    let measured = rendered_pitch(&dir, "file(\"take.wav\")", 100.0, 600.0);
    let error = cents_between(measured, expected);
    assert!(error.abs() < 2.0, "measured {measured} Hz instead of {expected} Hz ({error:+.1} cents)");
}

// Waiting for the engine: the tests below call analysis, planning and rendering.

#[test]
fn tune_one_in_a_minor_pulls_a_sharp_a3_down_to_a3() {
    // MIDI 57.3 is A3 (220 Hz) and 30 cents.
    let dir = directory_with_sung_take("tune", 57.3, 2.0);
    let measured = rendered_pitch(&dir, "vocal(file(\"take.wav\"), key: \"A minor\", tune: 1)", 100.0, 600.0);
    let error = cents_between(measured, 220.0);
    assert!(error.abs() < 10.0, "the pitch should be A3 within 10 cents, but it is {measured} Hz ({error:+.1} cents)");
}

#[test]
fn transpose_twelve_raises_the_voice_an_octave() {
    let dir = directory_with_sung_take("octave", 57.3, 2.0);
    let sung = lovelace::vocal::midi_to_hz(57.3) as f64;

    let measured = rendered_pitch(&dir, "vocal(file(\"take.wav\"), transpose: 12)", 200.0, 1000.0);
    let error = cents_between(measured, sung * 2.0);
    assert!(
        error.abs() < 10.0,
        "the pitch should be an octave above {sung} Hz within 10 cents, but it is {measured} Hz ({error:+.1} cents)"
    );
}

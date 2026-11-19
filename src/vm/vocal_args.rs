//! Reading the arguments of `vocal(...)` into a [`VocalEdit`].
//!
//! The slots follow the signature in `stdlib::native_params`: the sample, then
//! `key`, `tune`, `glide`, `vibrato`, `drift`, `harmony`, `transpose`, `bend`,
//! `formant`, `gender`, `breath`, `tension` and `notes`. A slot the program did
//! not fill holds `Value::None` and keeps the default of [`VocalEdit`].
//!
//! Every error message starts with `vocal()`, says what the program must
//! write, and gives an example.

use lovelace_vocal::{Curve, Key, NoteEdit, Scale, VocalEdit};

use super::dispatch::VM;
use super::value::Value;
use super::RuntimeError;

const SAMPLE_EXAMPLE: &str = "vocal(file(\"take.wav\"), tune: 1)";
const NOTES_EXAMPLE: &str = "notes: [{ at: 1.2, length: 0.45, pitch: 62 }]";
const NOTE_FIELDS: [&str; 5] = ["at", "length", "pitch", "vibrato", "drift"];

/// The edit that the arguments of one `vocal(...)` call describe. `args` holds
/// all fourteen slots, the sample first.
pub(super) fn vocal_edit_from_args(vm: &VM, args: &[Value]) -> Result<VocalEdit, RuntimeError> {
    let mut edit = VocalEdit::default();
    let [_sample, key, tune, glide, vibrato, drift, harmony, transpose, bend, formant, gender, breath, tension, notes] =
        args
    else {
        return Err(RuntimeError::new(format!(
            "vocal() takes a sample and up to thirteen named arguments, such as {SAMPLE_EXAMPLE}."
        )));
    };

    if is_given(key) {
        edit.key = key_from(key)?;
    }
    if is_given(tune) {
        edit.tune = number("tune", tune, "tune: 0.8")? as f32;
    }
    if is_given(glide) {
        edit.glide = glide_seconds(vm, glide)? as f32;
    }
    if is_given(vibrato) {
        edit.vibrato = number("vibrato", vibrato, "vibrato: 0.5")? as f32;
    }
    if is_given(drift) {
        edit.drift = number("drift", drift, "drift: 0.5")? as f32;
    }
    if is_given(harmony) {
        edit.harmony = whole_number("harmony", harmony, "harmony: 2")?;
    }
    for (name, value, target) in [
        ("transpose", transpose, &mut edit.transpose),
        ("bend", bend, &mut edit.bend),
        ("formant", formant, &mut edit.formant),
        ("gender", gender, &mut edit.gender),
        ("breath", breath, &mut edit.breath),
        ("tension", tension, &mut edit.tension),
    ] {
        if is_given(value) {
            *target = curve_from(vm, name, value)?;
        }
    }
    if is_given(notes) {
        edit.notes = notes_from(notes)?;
    }
    Ok(edit)
}

fn is_given(value: &Value) -> bool {
    !matches!(value, Value::None)
}

/// The error for a value of the wrong type.
fn wrong_type(argument: &str, what: &str, example: &str, received: &Value) -> RuntimeError {
    RuntimeError::new(format!(
        "vocal() needs {what} for {argument}, such as {example}. It received a value of type {}.",
        received.type_name()
    ))
}

/// A written number. Units such as `440hz` and `3db` are not numbers here.
fn number(argument: &str, value: &Value, example: &str) -> Result<f64, RuntimeError> {
    match value {
        Value::Int(n) => Ok(*n as f64),
        Value::Float(f) => Ok(*f),
        other => Err(wrong_type(argument, "a number", example, other)),
    }
}

fn whole_number(argument: &str, value: &Value, example: &str) -> Result<i32, RuntimeError> {
    let requirement = "a whole number";
    match value {
        Value::Int(n) => i32::try_from(*n).map_err(|_| wrong_type(argument, requirement, example, value)),
        Value::Float(f) if f.fract() == 0.0 && f.abs() <= f64::from(i32::MAX) => Ok(*f as i32),
        other => Err(wrong_type(argument, requirement, example, other)),
    }
}

fn key_from(value: &Value) -> Result<Option<Key>, RuntimeError> {
    const EXAMPLE: &str = "key: \"A minor\"";
    match value {
        Value::String(text) => Key::parse(text).map(Some).ok_or_else(|| {
            RuntimeError::new(format!(
                "vocal() could not read \"{text}\" as a key. Write a root and a scale, such as {EXAMPLE}."
            ))
        }),
        Value::Key { root, mode } => {
            let scale = Scale::NAMED
                .iter()
                .find(|(name, _)| *name == &**mode)
                .map(|(_, scale)| *scale)
                .ok_or_else(|| {
                    RuntimeError::new(format!(
                        "vocal() could not read the scale \"{mode}\" in its key. Write a root and a scale, such as {EXAMPLE}."
                    ))
                })?;
            // The root arrives as a pitch class in a byte. A flat root such as
            // `Cb` wraps around to 255, which is -1 as a signed byte.
            let root = (*root as i8).rem_euclid(12) as u8;
            Ok(Some(Key::new(root, scale)))
        }
        other => Err(wrong_type("key", "a key", "key: \"A minor\" or key: A minor", other)),
    }
}

/// Seconds from a number of seconds or from a duration such as `40ms`.
fn glide_seconds(vm: &VM, value: &Value) -> Result<f64, RuntimeError> {
    const EXAMPLE: &str = "glide: 0.04 or glide: 40ms";
    match value {
        Value::Int(n) => Ok(*n as f64),
        Value::Float(f) => Ok(*f),
        Value::Duration(_) | Value::Time { .. } => {
            let (tempo, time_signature, sample_rate) = vm.envelope_timing_context();
            value
                .duration_to_seconds(tempo, time_signature, sample_rate)
                .ok_or_else(|| wrong_type("glide", "a time", EXAMPLE, value))
        }
        other => Err(wrong_type("glide", "a number of seconds or a duration", EXAMPLE, other)),
    }
}

/// Seconds between the points that trace a `curve(...) { }` with an easing.
/// The engine joins the points of a curve with straight lines and works in
/// frames of 5 ms, so two frames per point follow any easing closely.
const EASED_CURVE_RESOLUTION_SECONDS: f64 = 0.01;

/// A curve from a number, which holds for the whole take, or from a
/// `line { ... }` or `curve(...) { ... }`. The number `0` is the empty curve,
/// which is the default, so writing `0` and writing nothing mean the same.
fn curve_from(vm: &VM, argument: &str, value: &Value) -> Result<Curve, RuntimeError> {
    let example = format!("{argument}: 2 or {argument}: line {{ 0: 0, 4: 2 }}");
    match value {
        Value::Int(_) | Value::Float(_) => {
            let amount = number(argument, value, &example)?;
            Ok(if amount == 0.0 { Curve::default() } else { Curve::constant(amount as f32) })
        }
        Value::Signal(_) => {
            let mut points = vm
                .envelope_as_straight_lines(value, EASED_CURVE_RESOLUTION_SECONDS)
                .ok_or_else(|| wrong_type(argument, "a number or a line", &example, value))?;
            // The engine reads breakpoints in time order. The sort keeps the
            // order of two points that share a time, which is a step.
            points.sort_by(|a, b| a.0.total_cmp(&b.0));
            Ok(Curve(points.into_iter().map(|(seconds, amount)| (seconds, amount as f32)).collect()))
        }
        other => Err(wrong_type(argument, "a number or a line", &example, other)),
    }
}

fn notes_from(value: &Value) -> Result<Vec<NoteEdit>, RuntimeError> {
    let Value::Array(entries) = value else {
        return Err(wrong_type("notes", "an array of notes", NOTES_EXAMPLE, value));
    };
    entries
        .iter()
        .enumerate()
        .map(|(index, entry)| note_from(index + 1, entry))
        .collect()
}

/// One note edit. `position` counts from 1, as a person counts.
fn note_from(position: usize, entry: &Value) -> Result<NoteEdit, RuntimeError> {
    let Value::Object(fields) = entry else {
        return Err(RuntimeError::new(format!(
            "vocal() needs an object for note {position} in notes, such as {NOTES_EXAMPLE}. It received a value of type {}.",
            entry.type_name()
        )));
    };

    let mut unknown: Vec<&String> = fields.keys().filter(|key| !NOTE_FIELDS.contains(&key.as_str())).collect();
    unknown.sort();
    if let Some(field) = unknown.first() {
        return Err(RuntimeError::new(format!(
            "vocal() does not know the field \"{field}\" in note {position}. A note takes {}, such as {NOTES_EXAMPLE}.",
            NOTE_FIELDS.join(", ")
        )));
    }

    let required = |field: &str| -> Result<f64, RuntimeError> {
        match fields.get(field) {
            None | Some(Value::None) => Err(RuntimeError::new(format!(
                "vocal() needs {field} in note {position} of notes, such as {NOTES_EXAMPLE}."
            ))),
            Some(value) => number(
                &format!("{field} in note {position}"),
                value,
                &format!("{field}: 1.5"),
            ),
        }
    };
    let optional_amount = |field: &str| -> Result<Option<f32>, RuntimeError> {
        match fields.get(field) {
            None | Some(Value::None) => Ok(None),
            Some(value) => number(
                &format!("{field} in note {position}"),
                value,
                &format!("{field}: 0.5"),
            )
            .map(|amount| Some(amount as f32)),
        }
    };

    let pitch = match fields.get("pitch") {
        None | Some(Value::None) => None,
        Some(Value::Pitch { midi, cents }) => Some(f32::from(*midi) + f32::from(*cents) / 100.0),
        Some(value @ (Value::Int(_) | Value::Float(_))) => {
            Some(number("pitch", value, "pitch: 62")? as f32)
        }
        Some(other) => {
            return Err(wrong_type(
                &format!("pitch in note {position}"),
                "a number or a pitch",
                "pitch: 62 or pitch: D4",
                other,
            ))
        }
    };

    Ok(NoteEdit {
        at: required("at")?,
        length: required("length")?,
        pitch,
        vibrato: optional_amount("vibrato")?,
        drift: optional_amount("drift")?,
    })
}

/// The error for a first argument that is not a sample.
pub(super) fn sample_required() -> RuntimeError {
    RuntimeError::new(format!(
        "vocal() needs a sample as its first argument, such as {SAMPLE_EXAMPLE}."
    ))
}

//! Convert an authored score at the render call's tempo and meter, while
//! leaving phonetic anchors for the singer to place on its planned timeline.

use std::collections::{BTreeMap, HashMap, HashSet};

use lovelace_vocal::synthesis::notation::{
    Anchor, Assignment, Control, Keyframe, Lane, Movement, Notation, Point, Position, Row, Scope,
    Selector, Shape,
};
use lovelace_vocal::synthesis::{inline_pins, phone_index, PhoneEdit};

use crate::lexer::{DurationUnit, Lexer, TokenKind};
use crate::parser::phrase::{BASE, GESTURE, PHRASE};
use crate::vm::value::DurationRepr;

use super::{
    hertz, number, phone_index as index, pitch, read_words, string, wrong_type, Fields, Length,
    RuntimeError, Score, Segment, Syllable, Value, VM,
};

type Result<T> = std::result::Result<T, RuntimeError>;

pub(super) fn is_notated(value: &Value) -> bool {
    matches!(value, Value::Object(fields) if fields.contains_key(PHRASE))
}

pub(super) fn read(vm: &mut VM, subject: &str, value: &Value, score: &mut Score) -> Result<()> {
    let fields = Fields::new(subject, value)?;
    let rows = fields.required(PHRASE, array)?;
    let mut notation = Notation::default();
    let mut may_join = false;
    for row in rows {
        let (segment, row) = read_row(vm, subject, row)?;
        if let Segment::Syllable(syllable) = &segment {
            if syllable.ipa.trim_start().starts_with('-') && !may_join {
                return Err(error(
                    &format!("{subject} row at {}", row.source),
                    "a syllable join needs a preceding pronunciation without a rest or inhale in between",
                ));
            }
            may_join = true;
        } else {
            may_join = false;
        }
        score.segments.push(segment);
        notation.rows.push(row);
    }
    let movements = fields.required("movements", array)?;
    notation.movements = movements
        .iter()
        .map(|value| read_movement(vm, subject, value, score.rate))
        .collect::<Result<_>>()?;
    score.notation = Some(notation);
    Ok(())
}

fn read_row(vm: &VM, subject: &str, value: &Value) -> Result<(Segment, Row)> {
    let fields = Fields::new(subject, value)?;
    let source = fields.required("source", string)?;
    let subject = format!("{subject} row at {source}");
    let fields = Fields::new(&subject, value)?;
    let mut row = Row {
        source,
        label: fields.optional("label", string)?,
        caption: fields.optional("caption", string)?,
        ..Row::default()
    };
    let time = |value: &Value, subject: &str| duration(vm, value, subject);
    if let Some(seconds) = fields.optional("rest", time)? {
        return Ok((Segment::Rest(seconds), row));
    }
    if let Some(seconds) = fields.optional("inhale", time)? {
        let gain = fields
            .optional("gain", |value, subject| {
                control_value(Control::Gain, false, value, subject)
            })?
            .unwrap_or_default();
        return Ok((Segment::Inhale { seconds, gain }, row));
    }
    let authored = match (fields.optional("ipa", string)?, &row.caption) {
        (Some(ipa), _) => ipa,
        (None, Some(words)) => read_words(&subject, words)?,
        (None, None) => fields.required("ipa", string)?,
    };
    let (ipa, pins) = inline_pins(&authored).map_err(|message| error(&subject, message))?;
    let phones = read_phones(vm, &fields, &ipa, pins)?;
    let mut syllable = Syllable {
        ipa,
        phones,
        mode: fields.optional("mode", mode)?,
        glide: fields.optional("glide", |value, subject| {
            let seconds = explicit_seconds(vm, value, subject)?;
            if seconds <= 2.0 {
                Ok(seconds)
            } else {
                Err(error(subject, "choose a glide between 0 and 2 seconds"))
            }
        })?,
        consonant_lead: fields.optional("consonant_lead", unit_interval)?,
        ..Syllable::default()
    };
    fields.set("emphasis", &mut syllable.emphasis, unit_interval)?;
    if let Some(pitches) = fields.optional("pitch", array)? {
        syllable.pitch = pitches
            .iter()
            .map(|value| pitch(value, &format!("{subject} pitch")))
            .collect::<Result<_>>()?;
        let lengths = fields.required("length", array)?;
        let lengths = lengths
            .iter()
            .map(|value| note_duration(vm, value, &format!("{subject} note length")))
            .collect::<Result<_>>()?;
        syllable.length = Some(Length::Notes(lengths));
        row.labels = fields.required("labels", |value, subject| {
            let labels = Fields::new(subject, value)?;
            let mut labels = labels
                .values
                .iter()
                .map(|(name, value)| index(value, subject).map(|index| (name.clone(), index)))
                .collect::<Result<Vec<_>>>()?;
            labels.sort_by_key(|(_, index)| *index);
            Ok(labels)
        })?;
    } else {
        syllable.length = fields.optional("length", time)?.map(Length::Total);
    }
    Ok((syllable.into(), row))
}

fn read_phones(
    vm: &VM,
    row: &Fields<'_>,
    ipa: &str,
    pins: Vec<(usize, String)>,
) -> Result<Vec<PhoneEdit>> {
    let mut edits = BTreeMap::new();
    let mut assigned = HashSet::new();
    for (index, literal) in pins {
        let subject = format!("{} phone({index}) length", row.subject);
        let value = pin_duration(&literal, &subject)?;
        edits.insert(
            index,
            PhoneEdit {
                index,
                length: Some(duration(vm, &value, &subject)?),
                ..PhoneEdit::default()
            },
        );
        assigned.insert((index, "length"));
    }
    for value in row.optional("phones", array)?.unwrap_or_default() {
        let fields = Fields::new(row.subject, value)?;
        let source = fields.required("source", string)?;
        let subject = format!("{} phone edit at {source}", row.subject);
        let fields = Fields::new(&subject, value)?;
        let selector = fields.required("selector", read_selector)?;
        let index = phone_index(ipa, &selector).map_err(|message| error(&subject, message))?;
        for field in ["length", "offglide", "gain", "bend", "breath", "roughness"] {
            if fields.values.contains_key(field) && !assigned.insert((index, field)) {
                return Err(error(
                    &subject,
                    format!("phone({index}) already has an explicit {field}"),
                ));
            }
        }
        let edit = edits.entry(index).or_insert_with(|| PhoneEdit {
            index,
            ..PhoneEdit::default()
        });
        if let Some(length) =
            fields.optional("length", |value, subject| duration(vm, value, subject))?
        {
            edit.length = Some(length);
        }
        if let Some(offglide) =
            fields.optional("offglide", |value, subject| duration(vm, value, subject))?
        {
            edit.offglide = Some(offglide);
        }
        if let Some(breath) = fields.optional("breath", unit_interval)? {
            edit.breath = Some(breath);
        }
        if let Some(roughness) = fields.optional("roughness", unit_interval)? {
            edit.roughness = Some(roughness);
        }
        fields.set("gain", &mut edit.gain, |value, subject| {
            control_value(Control::Gain, false, value, subject)
        })?;
        fields.set("bend", &mut edit.bend, |value, subject| {
            control_value(Control::Bend, false, value, subject)
        })?;
    }
    Ok(edits.into_values().collect())
}

fn read_movement(vm: &mut VM, subject: &str, value: &Value, rate: f32) -> Result<Movement> {
    let fields = Fields::new(subject, value)?;
    let source = fields.required("source", string)?;
    let subject = format!("{subject} movement at {source}");
    let fields = Fields::new(&subject, value)?;
    let scope = match fields.optional("row", index)? {
        None => Scope::Phrase,
        Some(row) if fields.optional("local", boolean)?.unwrap_or_default() => Scope::Local(row),
        Some(row) => Scope::Row(row),
    };
    let start = fields.required("start", |value, subject| {
        read_point(vm, value, subject, rate)
    })?;
    let end = fields.required("end", |value, subject| read_point(vm, value, subject, rate))?;
    let (gesture, strength, shape) = if let Some(usage) = fields.values.get("use") {
        let (name, strength, shape) = instantiate_gesture(vm, usage, &subject)?;
        (Some(name), strength, shape)
    } else {
        (
            None,
            1.0,
            fields.required("shape", |value, _| Ok(value.clone()))?,
        )
    };
    let (shape, smooth) = read_shape(vm, &shape, &subject, rate)?;
    Ok(Movement {
        scope,
        start,
        end,
        gesture,
        strength,
        smooth,
        shape,
        source,
    })
}

fn instantiate_gesture(vm: &mut VM, usage: &Value, subject: &str) -> Result<(String, f32, Value)> {
    let fields = Fields::new(subject, usage)?;
    let name = fields.required("name", string)?;
    let subject = format!("{subject} using {name}");
    let fields = Fields::new(&subject, usage)?;
    let strength = fields.optional("strength", unit_interval)?.unwrap_or(1.0);
    let thunk = fields.required("definition", closure)?;
    let definition = vm
        .call_closure_sync(thunk, &[])
        .map_err(|cause| error(&subject, cause.message))?;
    let definition = Fields::new(&subject, &definition)?;
    let shape = definition
        .required(GESTURE, closure)
        .map_err(|_| error(&subject, "expected a gesture declaration"))?;
    let defaults = definition.required("defaults", array)?;
    let args = fields.required("params", |value, _| Fields::new(&subject, value))?;
    let mut names = HashSet::new();
    let mut values = Vec::with_capacity(defaults.len());
    for entry in defaults {
        let param = Fields::new(&subject, entry)?;
        let name = param.required("name", string)?;
        let default = param.required("value", |value, _| Ok(value))?;
        let label = format!("{subject} parameter {name}");
        let expected = ParameterKind::read(default, &label)?;
        let value = args.values.get(&name).unwrap_or(default);
        if ParameterKind::read(value, &label)? != expected {
            return Err(error(
                &label,
                format!("use {} like its default", expected.name()),
            ));
        }
        values.push(value.clone());
        names.insert(name);
    }
    if let Some(unknown) = args
        .values
        .keys()
        .filter(|name| !names.contains(*name))
        .min()
    {
        return Err(error(
            &subject,
            format!("unknown gesture parameter {unknown}"),
        ));
    }
    let shape = vm
        .call_closure_sync(shape, &values)
        .map_err(|cause| error(&subject, cause.message))?;
    Ok((name, strength, shape))
}

fn closure(value: &Value, subject: &str) -> Result<crate::vm::gc::Gc<crate::vm::Closure>> {
    if let Value::Closure(value) = value {
        Ok(*value)
    } else {
        Err(wrong_type(subject, "a gesture definition", value))
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ParameterKind {
    Number,
    Decibels,
    Frequency,
    ElapsedTime,
    MusicalTime,
}

impl ParameterKind {
    fn read(value: &Value, subject: &str) -> Result<Self> {
        match value {
            Value::Int(_) => Ok(Self::Number),
            Value::Float(n) if n.is_finite() => Ok(Self::Number),
            Value::Decibel(n) if n.is_finite() => Ok(Self::Decibels),
            Value::Frequency(n) if n.is_finite() => Ok(Self::Frequency),
            Value::Duration(DurationRepr::Milliseconds(n) | DurationRepr::Seconds(n))
            | Value::Time { seconds: n }
                if n.is_finite() =>
            {
                Ok(Self::ElapsedTime)
            }
            Value::Duration(DurationRepr::Beats(n) | DurationRepr::Bars(n)) if n.is_finite() => {
                Ok(Self::MusicalTime)
            }
            _ => Err(wrong_type(subject, "a finite numeric value", value)),
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Number => "a number",
            Self::Decibels => "a value in dB",
            Self::Frequency => "a frequency in Hz",
            Self::ElapsedTime => "elapsed time in seconds or milliseconds",
            Self::MusicalTime => "musical time in beats or bars",
        }
    }
}

fn read_shape(vm: &VM, value: &Value, subject: &str, rate: f32) -> Result<(Shape, bool)> {
    let fields = Fields::new(subject, value)?;
    let smooth = fields.optional("smooth", boolean)?.unwrap_or_default();
    if let Some(lanes) = fields.optional("lanes", array)? {
        let lanes = lanes
            .iter()
            .map(|value| read_lane(value, subject))
            .collect::<Result<_>>()?;
        return Ok((Shape::Lanes(lanes), smooth));
    }
    let mut operators = HashMap::new();
    let frames = fields.required("frames", array)?.iter().map(|value| {
        let fields = Fields::new(subject, value)?;
        let position = if let Some(value) = fields.values.get("fraction") {
            let fraction = value.as_float().filter(|position| (0.0..=1.0).contains(position))
                .ok_or_else(|| error(subject, "keyframe percentages run from 0% to 100%"))?;
            Position::Fraction(fraction)
        } else {
            fields.required("at", |value, subject| read_point(vm, value, subject, rate)).map(Position::At)?
        };
        let fields = fields.required("fields", array)?.iter().map(|value| {
            let Lane { control, relative, values } = read_lane(value, subject)?;
            if operators.insert(control, relative).is_some_and(|earlier| earlier != relative) {
                return Err(error(subject, format!("use one assignment operator for {control:?} throughout the keyframes")));
            }
            let [value] = values.as_slice() else {
                return Err(error(subject, "a keyframe takes one value per control"));
            };
            Ok(Assignment { control, relative, value: *value })
        }).collect::<Result<_>>()?;
        Ok(Keyframe { position, fields })
    }).collect::<Result<_>>()?;
    Ok((Shape::Frames(frames), smooth))
}

fn read_lane(value: &Value, subject: &str) -> Result<Lane> {
    let fields = Fields::new(subject, value)?;
    let field = fields.required("control", string)?;
    let control = match field.as_str() {
        "sung" => Control::Sung,
        "bend" => Control::Bend,
        "gain" => Control::Gain,
        "vibrato" => Control::Vibrato,
        "vibrato_rate" => Control::VibratoRate,
        "breath" => Control::Breath,
        "roughness" => Control::Roughness,
        "tension" => Control::Tension,
        "density" => Control::Density,
        "metal" => Control::Metal,
        "twang" => Control::Twang,
        _ => {
            return Err(error(
                subject,
                format!("{field} is not a continuous vocal control"),
            ));
        }
    };
    let relative = fields.required("relative", boolean)?;
    let subject = format!("{subject} {field}");
    if relative && matches!(control, Control::Bend | Control::Gain) {
        return Err(error(
            &subject,
            "use : because this control already adds an offset",
        ));
    }
    let values = fields
        .required("values", array)?
        .iter()
        .map(|value| {
            if matches!(value, Value::String(marker) if marker.as_ref() == BASE) {
                Ok(None)
            } else {
                control_value(control, relative, value, &subject).map(Some)
            }
        })
        .collect::<Result<_>>()?;
    Ok(Lane {
        control,
        relative,
        values,
    })
}

fn control_value(control: Control, relative: bool, value: &Value, subject: &str) -> Result<f32> {
    let value = match (control, value) {
        (Control::Gain, Value::Decibel(db)) => *db as f32,
        (Control::Gain, _) => return Err(wrong_type(subject, "a level such as -4db", value)),
        (Control::VibratoRate, _) => hertz(value, subject)?,
        _ => number(value, subject)?,
    };
    let (min, max) = control.bounds();
    let (min, max) = if relative {
        (min - max, max - min)
    } else {
        (min, max)
    };
    bounded(value, min, max, subject)
}

fn read_point(vm: &VM, value: &Value, subject: &str, rate: f32) -> Result<Point> {
    let fields = Fields::new(subject, value)?;
    let source = fields.required("source", string)?;
    let subject = format!("{subject} anchor at {source}");
    let fields = Fields::new(&subject, value)?;
    let anchor = fields.required("anchor", string)?;
    let anchor = match anchor.as_str() {
        "start" => Anchor::Start,
        "end" => Anchor::End,
        "beat" => Anchor::Beat,
        "vowel" => Anchor::Vowel,
        "offglide" => Anchor::Offglide,
        "coda" => Anchor::Coda,
        "note" => Anchor::Note(fields.required("value", index)?),
        "named_note" => Anchor::NamedNote(fields.required("value", string)?),
        "phone_start" => Anchor::PhoneStart(fields.required("value", read_selector)?),
        "phone_end" => Anchor::PhoneEnd(fields.required("value", read_selector)?),
        _ => return Err(error(&subject, format!("unknown anchor {anchor}"))),
    };
    let mut offset = fields
        .optional("offset", |value, subject| {
            let seconds = explicit_seconds(vm, value, subject)?;
            if matches!(
                value,
                Value::Duration(DurationRepr::Bars(_) | DurationRepr::Beats(_))
            ) {
                Ok(seconds / f64::from(rate))
            } else {
                Ok(seconds)
            }
        })?
        .unwrap_or_default();
    if fields.optional("minus", boolean)?.unwrap_or_default() {
        offset = -offset;
    }
    Ok(Point {
        row: fields.optional("row", string)?,
        anchor,
        offset,
    })
}

fn read_selector(value: &Value, subject: &str) -> Result<Selector> {
    match value {
        Value::String(_) => string(value, subject).map(Selector::Sound),
        _ => index(value, subject).map(Selector::Index),
    }
}

fn unit_interval(value: &Value, subject: &str) -> Result<f32> {
    bounded(number(value, subject)?, 0.0, 1.0, subject)
}

fn bounded(value: f32, min: f32, max: f32, subject: &str) -> Result<f32> {
    if (min..=max).contains(&value) {
        Ok(value)
    } else {
        Err(error(
            subject,
            format!("use a value from {min} to {max}, received {value}"),
        ))
    }
}

fn mode(value: &Value, subject: &str) -> Result<String> {
    let mode = string(value, subject)?;
    if matches!(mode.as_str(), "neutral" | "curbing" | "overdrive" | "edge") {
        Ok(mode)
    } else {
        Err(error(
            subject,
            "choose neutral, curbing, overdrive, or edge",
        ))
    }
}

fn pin_duration(literal: &str, subject: &str) -> Result<Value> {
    let tokens = Lexer::new(literal).tokenize();
    if let [token, eof] = tokens.as_slice() {
        if let (TokenKind::Duration { value, unit }, TokenKind::Eof) = (&token.kind, &eof.kind) {
            let duration = match unit {
                DurationUnit::Ms => DurationRepr::Milliseconds(*value),
                DurationUnit::S => DurationRepr::Seconds(*value),
                DurationUnit::Beats => DurationRepr::Beats(*value),
                DurationUnit::Bars => DurationRepr::Bars(*value),
            };
            return Ok(Value::Duration(duration));
        }
    }
    Err(error(
        subject,
        format!(
            "write a single unit-bearing duration such as 60ms inside the pin, received [{literal}]"
        ),
    ))
}

fn explicit_seconds(vm: &VM, value: &Value, subject: &str) -> Result<f64> {
    if matches!(value, Value::Duration(_) | Value::Time { .. }) {
        vm.time_seconds(value, subject)
    } else {
        Err(wrong_type(
            subject,
            "a duration with a unit such as 50ms or 0.5beats",
            value,
        ))
    }
}

fn duration(vm: &VM, value: &Value, subject: &str) -> Result<f64> {
    let seconds = explicit_seconds(vm, value, subject)?;
    if seconds > 0.0 {
        Ok(seconds)
    } else {
        Err(error(
            subject,
            "a written duration must be greater than zero",
        ))
    }
}

fn note_duration(vm: &VM, value: &Value, subject: &str) -> Result<f64> {
    let beats = match value {
        Value::Int(divisor) if *divisor > 0 => 4.0 / *divisor as f64,
        Value::Ratio { num, denom } if *num > 0 && *denom > 0 => 4.0 * *num as f64 / *denom as f64,
        Value::Int(_) | Value::Ratio { .. } => {
            return Err(error(
                subject,
                "a note value must have a positive numerator and denominator",
            ));
        }
        _ => return duration(vm, value, subject),
    };
    duration(vm, &Value::Duration(DurationRepr::Beats(beats)), subject)
}

fn array<'a>(value: &'a Value, subject: &str) -> Result<&'a [Value]> {
    if let Value::Array(values) = value {
        Ok(values.as_slice())
    } else {
        Err(wrong_type(subject, "an array", value))
    }
}

fn boolean(value: &Value, subject: &str) -> Result<bool> {
    if let Value::Bool(value) = value {
        Ok(*value)
    } else {
        Err(wrong_type(subject, "a boolean", value))
    }
}

fn error(subject: &str, message: impl std::fmt::Display) -> RuntimeError {
    RuntimeError::new(format!("{subject} {message}"))
}

//! Read the phrase, performance and pronunciation controls for speak() and sing().

use std::collections::HashMap;

use lovelace_vocal::synthesis::{
    transcribe, Anatomy, Larynx, Length, Lungs, PhoneEdit, PhysicalProfile, Score, Segment,
    Syllable, Voice, Vowel,
};
use lovelace_vocal::Curve;

use super::{RuntimeError, Value, VM};

mod phrase;

pub(super) fn score_from_args(
    vm: &mut VM,
    name: &str,
    args: &[Value],
    text: &Value,
) -> Result<Score, RuntimeError> {
    let [phrase, voice, rate, bend, gain, sung] = args else {
        return Err(RuntimeError::new(format!(
            "{name}() needs a phrase and up to five optional arguments."
        )));
    };
    let subject = format!("{name}()");
    let singing = name == "sing";
    let notated = phrase::is_notated(phrase);
    let mut score = Score {
        singing,
        ..Score::default()
    };
    score.segments = match (phrase, text) {
        (Value::None, Value::String(words)) if singing => {
            return Err(RuntimeError::new(format!(
                "{subject} needs a note for each lyric, such as [{{ text: {words:?}, pitch: C4 }}]."
            )))
        }
        (Value::None, Value::String(words)) => vec![spoken(read_words(&subject, words)?)],
        (_, Value::None) if notated => Vec::new(),
        (_, Value::None) => segments(vm, &subject, phrase, singing)?,
        (Value::None, _) => return Err(wrong_type(&format!("{subject} text"), "a string", text)),
        _ => {
            return Err(RuntimeError::new(format!(
                "{subject} takes either a phrase or \"text\", not both."
            )))
        }
    };
    if !matches!(voice, Value::None) {
        score.voice = read_voice(vm, &format!("{subject} voice"), voice)?;
    }
    if !matches!(rate, Value::None) {
        score.rate = number(rate, &format!("{subject} rate"))?;
    }
    if !matches!(bend, Value::None) {
        score.bend = curve(vm, bend, &format!("{subject} bend"))?;
    }
    if !matches!(gain, Value::None) {
        score.gain = gain_curve(vm, gain, &format!("{subject} gain"))?;
    }
    if !matches!(sung, Value::None) {
        score.sung = Some(curve(vm, sung, &format!("{subject} sung"))?);
    }
    if notated {
        vm.with_temporary_root(phrase, |vm| phrase::read(vm, &subject, phrase, &mut score))?;
    }
    Ok(score)
}

fn segments(
    vm: &VM,
    subject: &str,
    phrase: &Value,
    singing: bool,
) -> Result<Vec<Segment>, RuntimeError> {
    if let Value::String(ipa) = phrase {
        if !singing {
            return Ok(vec![spoken(&**ipa)]);
        }
    }
    let Value::Array(entries) = phrase else {
        let expected = if singing {
            "an array of sung syllables"
        } else {
            "an IPA string or an array of syllables"
        };
        return Err(wrong_type(&format!("{subject} phrase"), expected, phrase));
    };
    entries
        .iter()
        .enumerate()
        .map(|(index, entry)| {
            let subject = format!("{subject} segment {}", index + 1);
            if let Value::String(ipa) = entry {
                if !singing {
                    return Ok(spoken(&**ipa));
                }
            }
            read_segment(vm, &subject, entry)
        })
        .collect()
}

fn spoken(ipa: impl Into<String>) -> Segment {
    Syllable {
        ipa: ipa.into(),
        ..Syllable::default()
    }
    .into()
}

/// Ordinary English as IPA. The dictionary decides how it is said.
fn read_words(subject: &str, words: &str) -> Result<String, RuntimeError> {
    let ipa = transcribe(words);
    if ipa.is_empty() {
        return Err(RuntimeError::new(format!(
            "{subject} cannot read {words:?} as English. Write its sounds as IPA."
        )));
    }
    Ok(ipa)
}

fn read_segment(vm: &VM, subject: &str, entry: &Value) -> Result<Segment, RuntimeError> {
    const FIELDS: &[&str] = &[
        "ipa",
        "text",
        "length",
        "pitch",
        "emphasis",
        "bend",
        "gain",
        "breath",
        "tension",
        "vibrato",
        "vibrato_rate",
        "glide",
        "phones",
        "sung",
        "mode",
        "metal",
        "density",
        "twang",
        "consonant_lead",
        "roughness",
    ];
    let fields = Fields::new(subject, entry)?;
    if fields.values.contains_key("rest") {
        fields.check(&["rest"])?;
        return fields
            .required("rest", |value, subject| vm.time_seconds(value, subject))
            .map(Segment::Rest);
    }
    if fields.values.contains_key("inhale") {
        fields.check(&["inhale", "gain"])?;
        let seconds =
            fields.required("inhale", |value, subject| vm.time_seconds(value, subject))?;
        let gain = fields.optional("gain", decibels)?.unwrap_or_default();
        return Ok(Segment::Inhale { seconds, gain });
    }
    fields.check(FIELDS)?;

    let read_curve = |value: &Value, subject: &str| curve(vm, value, subject);
    let mut syllable = Syllable {
        ipa: match (fields.optional("ipa", string)?, fields.optional("text", string)?) {
            (None, Some(words)) => read_words(subject, &words)?,
            (Some(_), Some(_)) => {
                return Err(RuntimeError::new(format!(
                    "{subject} takes either \"text\" or \"ipa\", not both."
                )))
            }
            (Some(ipa), None) => ipa,
            (None, None) => fields.required("ipa", string)?,
        },
        length: fields.optional("length", |value, subject| length(vm, value, subject))?,
        breath: fields.optional("breath", read_curve)?,
        roughness: fields.optional("roughness", read_curve)?,
        tension: fields.optional("tension", read_curve)?,
        vibrato: fields.optional("vibrato", read_curve)?,
        vibrato_rate: fields.optional("vibrato_rate", |value, subject| match value {
            Value::Frequency(hz) => Ok(Curve::constant(*hz as f32)),
            _ => read_curve(value, subject),
        })?,
        glide: fields.optional("glide", |value, subject| vm.time_seconds(value, subject))?,
        consonant_lead: fields.optional("consonant_lead", number)?,
        sung: fields.optional("sung", read_curve)?,
        mode: fields.optional("mode", string)?,
        metal: fields.optional("metal", read_curve)?,
        density: fields.optional("density", read_curve)?,
        twang: fields.optional("twang", read_curve)?,
        ..Syllable::default()
    };
    fields.set("pitch", &mut syllable.pitch, pitches)?;
    fields.set("emphasis", &mut syllable.emphasis, number)?;
    fields.set("bend", &mut syllable.bend, read_curve)?;
    fields.set("gain", &mut syllable.gain, |value, subject| {
        gain_curve(vm, value, subject)
    })?;
    fields.set("phones", &mut syllable.phones, |value, subject| {
        read_phones(vm, value, subject)
    })?;
    Ok(syllable.into())
}

fn read_voice(vm: &VM, subject: &str, voice: &Value) -> Result<Voice, RuntimeError> {
    let fields = Fields::new(subject, voice)?;
    fields.check(&[
        "model",
        "profile",
        "pitch",
        "formant",
        "vowels",
        "larynx",
        "lungs",
        "anatomy",
        "breath",
        "tension",
        "roughness",
        "support",
        "articulation",
        "consonant_lead",
        "sibilance",
        "vibrato",
        "vibrato_rate",
        "vibrato_delay",
        "glide",
        "drift",
        "fluctuation",
        "mode",
        "metal",
        "density",
        "twang",
        "overshoot",
        "preparation",
    ])?;
    let read_curve = |value: &Value, subject: &str| curve(vm, value, subject);
    let profile = fields.optional("profile", |value, subject| {
        string(value, subject)?
            .parse::<PhysicalProfile>()
            .map_err(RuntimeError::new)
    })?;
    let mut voice = Voice {
        profile,
        pitch: fields.optional("pitch", pitch)?,
        larynx: fields.optional("larynx", |value, subject| {
            let defaults = profile.map(PhysicalProfile::larynx).unwrap_or_default();
            read_larynx(value, subject, defaults)
        })?,
        lungs: fields.optional("lungs", read_lungs)?,
        anatomy: fields.optional("anatomy", read_anatomy)?,
        mode: fields.optional("mode", string)?,
        metal: fields.optional("metal", read_curve)?,
        density: fields.optional("density", read_curve)?,
        twang: fields.optional("twang", read_curve)?,
        ..Voice::default()
    };
    fields.set("model", &mut voice.model, string)?;
    fields.set("vowels", &mut voice.vowels, read_vowels)?;
    fields.set("breath", &mut voice.breath, read_curve)?;
    fields.set("tension", &mut voice.tension, read_curve)?;
    for (field, target) in [
        ("formant", &mut voice.formant),
        ("roughness", &mut voice.roughness),
        ("support", &mut voice.support),
        ("articulation", &mut voice.articulation),
        ("consonant_lead", &mut voice.consonant_lead),
        ("sibilance", &mut voice.sibilance),
        ("vibrato", &mut voice.vibrato),
        ("drift", &mut voice.drift),
        ("fluctuation", &mut voice.fluctuation),
        ("overshoot", &mut voice.overshoot),
        ("preparation", &mut voice.preparation),
    ] {
        fields.set(field, target, number)?;
    }
    fields.set("vibrato_rate", &mut voice.vibrato_rate, hertz)?;
    fields.set(
        "vibrato_delay",
        &mut voice.vibrato_delay,
        |value, subject| vm.time_seconds(value, subject),
    )?;
    fields.set("glide", &mut voice.glide, |value, subject| {
        vm.time_seconds(value, subject)
    })?;
    Ok(voice)
}

fn read_larynx(value: &Value, subject: &str, mut larynx: Larynx) -> Result<Larynx, RuntimeError> {
    let fields = Fields::new(subject, value)?;
    fields.check(&[
        "pressure",
        "adduction",
        "coupling",
        "length",
        "weight",
        "spread",
        "h_opening",
    ])?;
    fields.set("pressure", &mut larynx.pressure, number)?;
    fields.set("adduction", &mut larynx.adduction, number)?;
    fields.set("coupling", &mut larynx.coupling, number)?;
    fields.set("length", &mut larynx.length, number)?;
    fields.set("weight", &mut larynx.weight, number)?;
    fields.set("spread", &mut larynx.spread, number)?;
    fields.set("h_opening", &mut larynx.h_opening, number)?;
    Ok(larynx)
}

fn read_lungs(value: &Value, subject: &str) -> Result<Lungs, RuntimeError> {
    let fields = Fields::new(subject, value)?;
    fields.check(&["capacity", "fill", "compensation"])?;
    let mut lungs = Lungs::default();
    fields.set("capacity", &mut lungs.capacity, number)?;
    fields.set("fill", &mut lungs.fill, number)?;
    fields.set("compensation", &mut lungs.compensation, number)?;
    Ok(lungs)
}

fn read_anatomy(value: &Value, subject: &str) -> Result<Anatomy, RuntimeError> {
    let fields = Fields::new(subject, value)?;
    fields.check(&["pharynx", "mouth", "lips", "velum", "modification"])?;
    let mut anatomy = Anatomy::default();
    fields.set("pharynx", &mut anatomy.pharynx, number)?;
    fields.set("mouth", &mut anatomy.mouth, number)?;
    fields.set("lips", &mut anatomy.lips, number)?;
    fields.set("velum", &mut anatomy.velum, number)?;
    fields.set("modification", &mut anatomy.modification, number)?;
    Ok(anatomy)
}

fn read_vowels(value: &Value, subject: &str) -> Result<Vec<Vowel>, RuntimeError> {
    let Value::Array(vowels) = value else {
        return Err(wrong_type(subject, "an array of vowel tunings", value));
    };
    vowels
        .iter()
        .enumerate()
        .map(|(index, value)| {
            let subject = format!("{subject} entry {}", index + 1);
            let fields = Fields::new(&subject, value)?;
            fields.check(&["ipa", "formants", "bandwidths"])?;
            Ok(Vowel {
                symbol: fields.required("ipa", vowel_symbol)?,
                formants: fields.required("formants", hertz_triple)?,
                bandwidths: fields.optional("bandwidths", hertz_triple)?,
            })
        })
        .collect()
}

fn vowel_symbol(value: &Value, subject: &str) -> Result<char, RuntimeError> {
    let ipa = string(value, subject)?;
    let mut chars = ipa.chars();
    match (chars.next(), chars.next()) {
        (Some(symbol), None) => Ok(symbol),
        _ => Err(RuntimeError::new(format!(
            "{subject} needs a single IPA vowel such as \"e\", got {ipa:?}."
        ))),
    }
}

fn hertz_triple(value: &Value, subject: &str) -> Result<[f32; 3], RuntimeError> {
    let Value::Array(values) = value else {
        return Err(wrong_type(
            subject,
            "an array of three frequencies in Hz",
            value,
        ));
    };
    let [first, second, third] = values.as_slice() else {
        return Err(RuntimeError::new(format!(
            "{subject} needs exactly three frequencies in Hz, got {}.",
            values.len()
        )));
    };
    let read = |value, index| {
        read_hertz(
            value,
            &format!("{subject} value {index}"),
            "a frequency in Hz",
        )
    };
    Ok([read(first, 1)?, read(second, 2)?, read(third, 3)?])
}

fn read_phones(vm: &VM, value: &Value, subject: &str) -> Result<Vec<PhoneEdit>, RuntimeError> {
    let Value::Array(phones) = value else {
        return Err(wrong_type(subject, "an array of phone edits", value));
    };
    phones
        .iter()
        .enumerate()
        .map(|(position, value)| {
            let subject = format!("{subject} edit {}", position + 1);
            let fields = Fields::new(&subject, value)?;
            fields.check(&[
                "index",
                "length",
                "offglide",
                "gain",
                "bend",
                "breath",
                "roughness",
            ])?;
            let mut edit = PhoneEdit {
                index: fields.required("index", phone_index)?,
                length: fields
                    .optional("length", |value, subject| vm.time_seconds(value, subject))?,
                offglide: fields
                    .optional("offglide", |value, subject| vm.time_seconds(value, subject))?,
                breath: fields.optional("breath", number)?,
                roughness: fields.optional("roughness", number)?,
                ..PhoneEdit::default()
            };
            fields.set("gain", &mut edit.gain, decibels)?;
            fields.set("bend", &mut edit.bend, number)?;
            Ok(edit)
        })
        .collect()
}

fn phone_index(value: &Value, subject: &str) -> Result<usize, RuntimeError> {
    if let Value::Int(index) = value {
        if let Ok(index) = usize::try_from(*index) {
            return Ok(index);
        }
    }
    Err(wrong_type(
        subject,
        "a nonnegative integer, counted from zero",
        value,
    ))
}

fn number(value: &Value, subject: &str) -> Result<f32, RuntimeError> {
    match value {
        Value::Int(number) => Ok(*number as f32),
        Value::Float(number) => Ok(*number as f32),
        _ => Err(wrong_type(subject, "a number", value)),
    }
}

fn hertz(value: &Value, subject: &str) -> Result<f32, RuntimeError> {
    read_hertz(value, subject, "a rate in Hz such as 5.3hz")
}

fn read_hertz(value: &Value, subject: &str, expected: &str) -> Result<f32, RuntimeError> {
    match value {
        Value::Frequency(hz) => Ok(*hz as f32),
        _ => number(value, subject).map_err(|_| wrong_type(subject, expected, value)),
    }
}

fn decibels(value: &Value, subject: &str) -> Result<f32, RuntimeError> {
    match value {
        Value::Decibel(db) => Ok(*db as f32),
        _ => number(value, subject),
    }
}

fn string(value: &Value, subject: &str) -> Result<String, RuntimeError> {
    value
        .as_string()
        .map(str::to_owned)
        .ok_or_else(|| wrong_type(subject, "a string", value))
}

fn pitch(value: &Value, subject: &str) -> Result<f32, RuntimeError> {
    match value {
        Value::Pitch { midi, cents } => Ok(f32::from(*midi) + f32::from(*cents) / 100.0),
        Value::Frequency(hz) => Ok((69.0 + 12.0 * (hz / 440.0).log2()) as f32),
        _ => number(value, subject).map_err(|_| {
            wrong_type(
                subject,
                "a pitch such as A3, a frequency such as 220hz, or a MIDI number",
                value,
            )
        }),
    }
}

fn pitches(value: &Value, subject: &str) -> Result<Vec<f32>, RuntimeError> {
    match value {
        Value::Array(notes) if notes.is_empty() => Err(RuntimeError::new(format!(
            "{subject} needs at least one note."
        ))),
        Value::Array(notes) => notes
            .iter()
            .enumerate()
            .map(|(index, note)| pitch(note, &format!("{subject} note {}", index + 1)))
            .collect(),
        _ => Ok(vec![pitch(value, subject)?]),
    }
}

fn length(vm: &VM, value: &Value, subject: &str) -> Result<Length, RuntimeError> {
    match value {
        Value::Array(notes) => notes
            .iter()
            .enumerate()
            .map(|(index, note)| vm.time_seconds(note, &format!("{subject} note {}", index + 1)))
            .collect::<Result<_, _>>()
            .map(Length::Notes),
        _ => vm.time_seconds(value, subject).map(Length::Total),
    }
}

fn curve(vm: &VM, value: &Value, subject: &str) -> Result<Curve, RuntimeError> {
    if let Ok(amount) = number(value, subject) {
        return Ok(Curve::constant(amount));
    }
    let mut points = vm.envelope_as_straight_lines(value, 0.01).ok_or_else(|| {
        wrong_type(
            subject,
            "a number or a line such as line { 0: 0, 1: 2 }",
            value,
        )
    })?;
    points.sort_by(|a, b| a.0.total_cmp(&b.0));
    Ok(Curve(
        points
            .into_iter()
            .map(|(seconds, amount)| (seconds, amount as f32))
            .collect(),
    ))
}

fn gain_curve(vm: &VM, value: &Value, subject: &str) -> Result<Curve, RuntimeError> {
    if let Value::Decibel(db) = value {
        return Ok(Curve::constant(*db as f32));
    }
    curve(vm, value, subject)
}

fn wrong_type(subject: &str, expected: &str, value: &Value) -> RuntimeError {
    RuntimeError::new(format!(
        "{subject} needs {expected}. It received {}.",
        value.type_name()
    ))
}

struct Fields<'a> {
    subject: &'a str,
    values: &'a HashMap<String, Value>,
}

impl<'a> Fields<'a> {
    fn new(subject: &'a str, value: &'a Value) -> Result<Self, RuntimeError> {
        match value {
            Value::Object(values) => Ok(Self { subject, values }),
            _ => Err(wrong_type(subject, "an object", value)),
        }
    }

    fn check(&self, allowed: &[&str]) -> Result<(), RuntimeError> {
        let unknown = self
            .values
            .keys()
            .filter(|field| !allowed.contains(&field.as_str()))
            .min();
        if let Some(field) = unknown {
            return Err(RuntimeError::new(format!(
                "{} does not know the field \"{field}\". It takes {}.",
                self.subject,
                allowed.join(", ")
            )));
        }
        Ok(())
    }

    fn required<T>(
        &self,
        field: &str,
        read: impl FnOnce(&'a Value, &str) -> Result<T, RuntimeError>,
    ) -> Result<T, RuntimeError> {
        self.optional(field, read)?.ok_or_else(|| {
            RuntimeError::new(format!("{} needs the field \"{field}\".", self.subject))
        })
    }

    fn optional<T>(
        &self,
        field: &str,
        read: impl FnOnce(&'a Value, &str) -> Result<T, RuntimeError>,
    ) -> Result<Option<T>, RuntimeError> {
        self.values
            .get(field)
            .filter(|value| !matches!(value, Value::None))
            .map(|value| read(value, &format!("{} {field}", self.subject)))
            .transpose()
    }

    fn set<T>(
        &self,
        field: &str,
        target: &mut T,
        read: impl FnOnce(&'a Value, &str) -> Result<T, RuntimeError>,
    ) -> Result<(), RuntimeError> {
        if let Some(value) = self.optional(field, read)? {
            *target = value;
        }
        Ok(())
    }
}

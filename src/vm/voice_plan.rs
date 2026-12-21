//! Turn a singer's timing plan into ordinary Lovelace values. The editor
//! and renderer count samples internally. A score works in seconds.

use lovelace_vocal::synthesis::notation::{Row, Scope};
use lovelace_vocal::synthesis::{self, ResolvedMovement, RowTimes, Score, SAMPLE_RATE};

use super::{GcHeap, RuntimeError, Value};

pub(super) fn inspect(heap: &GcHeap, score: &Score) -> Result<Value, RuntimeError> {
    let plan = synthesis::inspect(score)
        .map_err(|message| RuntimeError::new(format!("voice_plan() {message}")))?;
    let rows = plan.timing.rows.iter().enumerate().map(|(i, timing)| {
        let row = score.notation.as_ref().map(|n| &n.rows[i]);
        row_value(heap, timing, row)
    });
    let movements = plan.movements.iter().map(|m| movement_value(heap, m));
    let notices = plan.notices.iter().map(|text| string(text));
    Ok(object(
        heap,
        [
            ("length", seconds(plan.timing.samples)),
            ("rows", array(heap, rows)),
            ("movements", array(heap, movements)),
            ("notices", array(heap, notices)),
        ],
    ))
}

fn row_value(heap: &GcHeap, timing: &RowTimes, row: Option<&Row>) -> Value {
    let phones = timing
        .phones
        .iter()
        .map(|p| object(heap, [("start", seconds(p.start)), ("end", seconds(p.end))]));
    let named = row
        .into_iter()
        .flat_map(|r| &r.labels)
        .map(|(name, i)| (name.as_str(), seconds(timing.notes[*i])));
    object(
        heap,
        [
            (
                "label",
                row.and_then(|r| r.label.as_deref())
                    .map_or(Value::None, string),
            ),
            (
                "caption",
                row.and_then(|r| r.caption.as_deref())
                    .map_or(Value::None, string),
            ),
            ("ipa", string(&timing.ipa)),
            ("start", seconds(timing.start)),
            ("beat", seconds(timing.beat)),
            ("vowel", timing.vowel.map_or(Value::None, seconds)),
            ("offglide", timing.offglide.map_or(Value::None, seconds)),
            ("coda", timing.coda.map_or(Value::None, seconds)),
            ("end", seconds(timing.end)),
            ("phones", array(heap, phones)),
            (
                "notes",
                array(heap, timing.notes.iter().copied().map(seconds)),
            ),
            ("named", object(heap, named)),
        ],
    )
}

fn movement_value(heap: &GcHeap, movement: &ResolvedMovement) -> Value {
    let (scope, row) = match movement.scope {
        Scope::Phrase => ("phrase", Value::None),
        Scope::Row(i) => ("row", Value::Int(i as i64)),
        Scope::Local(i) => ("local", Value::Int(i as i64)),
    };
    let knots = movement.controls.iter().map(|control| {
        let times = array(heap, control.knots.iter().copied().map(seconds));
        (control.control.name(), times)
    });
    let relative = movement
        .controls
        .iter()
        .filter(|c| c.relative)
        .map(|c| string(c.control.name()));
    object(
        heap,
        [
            ("source", string(&movement.source)),
            ("scope", string(scope)),
            ("row", row),
            ("start", seconds(movement.start)),
            ("end", seconds(movement.end)),
            (
                "gesture",
                movement.gesture.as_deref().map_or(Value::None, string),
            ),
            ("strength", Value::Float(f64::from(movement.strength))),
            ("smooth", Value::Bool(movement.smooth)),
            ("knots", object(heap, knots)),
            ("relative", array(heap, relative)),
        ],
    )
}

fn string(text: &str) -> Value {
    Value::String(text.into())
}

fn seconds(sample: usize) -> Value {
    Value::Float(sample as f64 / f64::from(SAMPLE_RATE))
}

fn array(heap: &GcHeap, items: impl IntoIterator<Item = Value>) -> Value {
    Value::Array(heap.alloc(items.into_iter().collect()))
}

fn object<'a>(heap: &GcHeap, fields: impl IntoIterator<Item = (&'a str, Value)>) -> Value {
    let fields = fields.into_iter().map(|(k, v)| (k.to_owned(), v));
    Value::Object(heap.alloc(fields.collect()))
}

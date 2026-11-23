//! The natives behind a modulator on an effect value:
//! `lpf(800hz ~ lfo(1/4, "sine") * 2oct)`.
//!
//! The compiler writes `base ~ source * amount` as `mod_value(base, source,
//! amount, unit)`, and the sources `lfo`, `random`, `steps` and `follow`
//! after a `~` as `mod_lfo`, `mod_random`, `mod_steps` and `mod_follow`.
//! Their slots follow the signatures in `stdlib::native_params`.
//!
//! Every error message names what the program must write and gives an
//! example.

use std::rc::Rc;

use crate::audio::effect_mod::{Rate, Source, Wave, MAX_STEPS};

use super::dispatch::VM;
use super::value::{DurationRepr, ModulatedValue, Modulator, Value};
use super::RuntimeError;

/// A source's rate: Hz, such as `2hz`, or a note length for one cycle, such
/// as `1/4`. A plain number is Hz.
fn rate(source: &str, value: &Value) -> Result<Rate, RuntimeError> {
    let rate = match value {
        Value::Ratio { num, denom } if *denom != 0 && *num > 0 => Rate::Beats(4.0 * *num as f64 / *denom as f64),
        Value::Duration(DurationRepr::Beats(b)) => Rate::Beats(*b),
        Value::Duration(DurationRepr::Bars(b)) => Rate::Beats(4.0 * b),
        Value::Duration(DurationRepr::Seconds(s)) => Rate::Hertz(1.0 / s.max(1e-3)),
        Value::Duration(DurationRepr::Milliseconds(ms)) => Rate::Hertz(1000.0 / ms.max(1.0)),
        other => match other.as_float() {
            Some(hz) if hz > 0.0 => Rate::Hertz(hz),
            _ => {
                return Err(RuntimeError::new(format!(
                    "{source}() takes its rate in Hz, such as 2hz, or as a note length, such as 1/4. It got {}.",
                    describe(other)
                )))
            }
        },
    };
    Ok(match rate {
        Rate::Hertz(hz) => Rate::Hertz(hz.clamp(0.01, 50.0)),
        Rate::Beats(b) => Rate::Beats(b.clamp(1.0 / 64.0, 256.0)),
    })
}

fn describe(value: &Value) -> String {
    match value {
        Value::None => "nothing".to_string(),
        other => format!("a {}", other.type_name()),
    }
}

/// A time in seconds: `30ms`, `0.2s`, or a plain number of seconds.
fn seconds(source: &str, name: &str, value: &Value, default: f64) -> Result<f64, RuntimeError> {
    let seconds = match value {
        Value::None => return Ok(default),
        Value::Duration(DurationRepr::Milliseconds(ms)) => ms / 1000.0,
        Value::Duration(DurationRepr::Seconds(s)) => *s,
        other => other.as_float().ok_or_else(|| {
            RuntimeError::new(format!("{source}() takes {name} as a time, such as 20ms. It got {}.", describe(other)))
        })?,
    };
    Ok(seconds.clamp(0.0, 10.0))
}

/// `lfo(rate, shape, phase:, free:)`: a repeating wave. `shape` is
/// `"sine"` (the default), `"triangle"`, `"square"`, `"saw up"` or `"saw
/// down"`. `phase` moves the start of the wave, in degrees. With `free:
/// true` the wave runs from when the mix starts to play. Without it, the
/// wave follows the song's position.
pub(super) fn lfo(_vm: &mut VM, args: &[Value]) -> Result<Value, RuntimeError> {
    let rate = rate("lfo", &args[0])?;
    let wave = match &args[1] {
        Value::None => Wave::Sine,
        Value::String(name) => Wave::from_name(name).ok_or_else(|| {
            RuntimeError::new(format!(
                "lfo() has no shape \"{name}\". Use \"sine\", \"triangle\", \"square\", \"saw up\" or \"saw down\"."
            ))
        })?,
        other => {
            return Err(RuntimeError::new(format!(
                "lfo() takes its shape as a string, such as \"triangle\". It got {}.",
                describe(other)
            )))
        }
    };
    let phase = match &args[2] {
        Value::None => 0.0,
        other => other.as_float().ok_or_else(|| {
            RuntimeError::new(format!("lfo() takes its phase in degrees, such as phase: 90. It got {}.", describe(other)))
        })? / 360.0,
    };
    let free = match &args[3] {
        Value::None => false,
        Value::Bool(free) => *free,
        other => {
            return Err(RuntimeError::new(format!(
                "lfo() takes free: true or free: false. It got {}.",
                describe(other)
            )))
        }
    };
    Ok(Value::ModSource(Rc::new(Source::Lfo { rate, wave, phase: phase.rem_euclid(1.0), free })))
}

/// `random(rate, smooth:, seed:)`: a new value at every cycle of `rate`,
/// held until the next. `smooth` is the time a value takes to glide to the
/// next. `seed` picks the values, and the same seed gives the same values on
/// every render.
pub(super) fn random(_vm: &mut VM, args: &[Value]) -> Result<Value, RuntimeError> {
    let rate = rate("random", &args[0])?;
    let smooth = seconds("random", "smooth", &args[1], 0.0)?;
    let seed = match &args[2] {
        Value::None => 1,
        other => match other.as_float() {
            Some(seed) if seed >= 0.0 && seed.fract() == 0.0 => seed as u64,
            _ => {
                return Err(RuntimeError::new(format!(
                    "random() takes its seed as a whole number, such as seed: 7. It got {}.",
                    describe(other)
                )))
            }
        },
    };
    Ok(Value::ModSource(Rc::new(Source::Random { rate, smooth, seed })))
}

/// `steps(rate, [values])`: up to sixteen values from -1 to 1, one per
/// cycle of `rate`, in turn.
pub(super) fn steps(_vm: &mut VM, args: &[Value]) -> Result<Value, RuntimeError> {
    let rate = rate("steps", &args[0])?;
    let Value::Array(values) = &args[1] else {
        return Err(RuntimeError::new(format!(
            "steps() takes its values as a list, such as steps(1/16, [1, 0, -1, 0]). It got {}.",
            describe(&args[1])
        )));
    };
    if values.is_empty() || values.len() > MAX_STEPS {
        return Err(RuntimeError::new(format!(
            "steps() takes 1 to {MAX_STEPS} values. It got {}.",
            values.len()
        )));
    }
    let values = values
        .iter()
        .map(|v| {
            v.as_float().map(|x| x.clamp(-1.0, 1.0)).ok_or_else(|| {
                RuntimeError::new(format!("steps() takes numbers from -1 to 1. It got {}.", describe(v)))
            })
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Value::ModSource(Rc::new(Source::Steps { rate, values })))
}

/// `follow(track, attack:, release:)`: the level of a track or a bus.
/// The compiler passes the track's name.
pub(super) fn follow(_vm: &mut VM, args: &[Value]) -> Result<Value, RuntimeError> {
    let target = match &args[0] {
        Value::String(name) => name.to_string(),
        Value::Track(track) if track.name.is_some() => track.name.clone().unwrap_or_default(),
        Value::Bus(bus) => bus.name.clone(),
        other => {
            return Err(RuntimeError::new(format!(
                "follow() takes the name of a track or a bus, such as follow(kick). It got {}.",
                describe(other)
            )))
        }
    };
    let attack = seconds("follow", "attack", &args[1], 0.01)?.max(0.0001);
    let release = seconds("follow", "release", &args[2], 0.15)?.max(0.001);
    Ok(Value::ModSource(Rc::new(Source::Follow { target, attack, release })))
}

/// `mod_value(base, source, amount, unit)`: `base ~ source * amount`.
pub(super) fn value(_vm: &mut VM, args: &[Value]) -> Result<Value, RuntimeError> {
    let Value::ModSource(source) = &args[1] else {
        return Err(RuntimeError::new(format!(
            "A modulator's source is lfo(…), random(…), steps(…) or follow(…), as in `800hz ~ lfo(1/4) * 2oct`. It got {}.",
            describe(&args[1])
        )));
    };
    let amount = args[2].as_float().filter(|a| a.is_finite()).ok_or_else(|| {
        RuntimeError::new(format!(
            "A modulator's amount is a number with its unit, such as 2oct, 6db or 40%. It got {}.",
            describe(&args[2])
        ))
    })?;
    let unit: Rc<str> = args[3].as_string().unwrap_or("").into();
    let modulator = Modulator { source: Source::clone(source), amount, unit };
    let modulated = match &args[0] {
        Value::Modulated(m) => {
            let mut m = ModulatedValue::clone(m);
            m.modulators.push(modulator);
            m
        }
        base @ (Value::Int(_)
        | Value::Float(_)
        | Value::Frequency(_)
        | Value::Decibel(_)
        | Value::Duration(_)
        | Value::Signal(_)) => ModulatedValue { base: base.clone(), modulators: vec![modulator] },
        other => {
            return Err(RuntimeError::new(format!(
                "A modulator moves a number, such as 800hz in `800hz ~ lfo(1/4) * 2oct`. It got {}.",
                describe(other)
            )))
        }
    };
    Ok(Value::Modulated(Rc::new(modulated)))
}

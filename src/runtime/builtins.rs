//! Built-in functions for the Lovelace runtime.
//!
//! Provides math, array, string, time, and musical operations.

use std::collections::HashMap;

use crate::vm::{Value, RuntimeError};
use crate::vm::gc::Gc;

/// Type alias for built-in function implementations.
pub type BuiltinFn = fn(&[Value]) -> Result<Value, RuntimeError>;

/// Collection of built-in functions.
pub struct Builtins {
    functions: HashMap<&'static str, BuiltinFn>,
}

impl Builtins {
    /// Create a new builtins collection with all standard functions.
    pub fn new() -> Self {
        let mut functions: HashMap<&'static str, BuiltinFn> = HashMap::new();

        // Math functions
        functions.insert("abs", builtin_abs);
        functions.insert("floor", builtin_floor);
        functions.insert("ceil", builtin_ceil);
        functions.insert("round", builtin_round);
        functions.insert("min", builtin_min);
        functions.insert("max", builtin_max);
        functions.insert("clamp", builtin_clamp);
        functions.insert("sqrt", builtin_sqrt);
        functions.insert("pow", builtin_pow);
        functions.insert("exp", builtin_exp);
        functions.insert("log", builtin_log);
        functions.insert("log10", builtin_log10);
        functions.insert("sin", builtin_sin);
        functions.insert("cos", builtin_cos);
        functions.insert("tan", builtin_tan);
        functions.insert("asin", builtin_asin);
        functions.insert("acos", builtin_acos);
        functions.insert("atan", builtin_atan);
        functions.insert("atan2", builtin_atan2);

        // Random
        functions.insert("random", builtin_random);
        functions.insert("randomInt", builtin_random_int);
        functions.insert("randomChoice", builtin_random_choice);

        // Array functions
        functions.insert("len", builtin_len);
        functions.insert("first", builtin_first);
        functions.insert("last", builtin_last);
        functions.insert("take", builtin_take);
        functions.insert("drop", builtin_drop);
        functions.insert("reverse", builtin_reverse);
        functions.insert("concat", builtin_concat);
        functions.insert("contains", builtin_contains);
        functions.insert("indexOf", builtin_index_of);
        functions.insert("flatten", builtin_flatten);

        // String functions
        functions.insert("str", builtin_str);
        functions.insert("split", builtin_split);
        functions.insert("join", builtin_join);
        functions.insert("trim", builtin_trim);
        functions.insert("upper", builtin_upper);
        functions.insert("lower", builtin_lower);

        // Type conversion
        functions.insert("int", builtin_int);
        functions.insert("float", builtin_float);
        functions.insert("bool", builtin_bool);

        // Musical conversions
        functions.insert("mtof", builtin_mtof);
        functions.insert("ftom", builtin_ftom);
        functions.insert("dbToAmp", builtin_db_to_amp);
        functions.insert("ampToDb", builtin_amp_to_db);
        functions.insert("bpmToHz", builtin_bpm_to_hz);
        functions.insert("hzToBpm", builtin_hz_to_bpm);

        // Utility
        functions.insert("print", builtin_print);
        functions.insert("typeof", builtin_typeof);

        Self { functions }
    }

    /// Get a built-in function by name.
    pub fn get(&self, name: &str) -> Option<BuiltinFn> {
        self.functions.get(name).copied()
    }

    /// Check if a function exists.
    pub fn has(&self, name: &str) -> bool {
        self.functions.contains_key(name)
    }

    /// Get all function names.
    pub fn names(&self) -> impl Iterator<Item = &&'static str> {
        self.functions.keys()
    }
}

impl Default for Builtins {
    fn default() -> Self {
        Self::new()
    }
}

// Helper to convert Value to f64
fn to_float(v: &Value) -> Result<f64, RuntimeError> {
    match v {
        Value::Float(f) => Ok(*f),
        Value::Int(i) => Ok(*i as f64),
        Value::Frequency(f) => Ok(*f),
        Value::Decibel(d) => Ok(*d),
        Value::Pitch { midi, cents } => Ok(*midi as f64 + *cents as f64 / 100.0),
        _ => Err(RuntimeError::new(format!(
            "Expected number, got {}",
            v.type_name()
        ))),
    }
}

// Helper to convert Value to i64
fn to_int(v: &Value) -> Result<i64, RuntimeError> {
    match v {
        Value::Int(i) => Ok(*i),
        Value::Float(f) => Ok(*f as i64),
        Value::Pitch { midi, .. } => Ok(*midi as i64),
        _ => Err(RuntimeError::new(format!(
            "Expected integer, got {}",
            v.type_name()
        ))),
    }
}

fn check_arity(name: &str, args: &[Value], expected: usize) -> Result<(), RuntimeError> {
    if args.len() != expected {
        Err(RuntimeError::new(format!(
            "{} expects {} arguments, got {}",
            name, expected, args.len()
        )))
    } else {
        Ok(())
    }
}

// Math functions
fn builtin_abs(args: &[Value]) -> Result<Value, RuntimeError> {
    check_arity("abs", args, 1)?;
    match &args[0] {
        Value::Int(i) => Ok(Value::Int(i.abs())),
        Value::Float(f) => Ok(Value::Float(f.abs())),
        _ => Err(RuntimeError::new(format!(
            "abs expects number, got {}",
            args[0].type_name()
        ))),
    }
}

fn builtin_floor(args: &[Value]) -> Result<Value, RuntimeError> {
    check_arity("floor", args, 1)?;
    Ok(Value::Float(to_float(&args[0])?.floor()))
}

fn builtin_ceil(args: &[Value]) -> Result<Value, RuntimeError> {
    check_arity("ceil", args, 1)?;
    Ok(Value::Float(to_float(&args[0])?.ceil()))
}

fn builtin_round(args: &[Value]) -> Result<Value, RuntimeError> {
    check_arity("round", args, 1)?;
    Ok(Value::Float(to_float(&args[0])?.round()))
}

fn builtin_min(args: &[Value]) -> Result<Value, RuntimeError> {
    if args.is_empty() {
        return Err(RuntimeError::new("min expects at least 1 argument"));
    }
    let mut result = to_float(&args[0])?;
    for arg in &args[1..] {
        result = result.min(to_float(arg)?);
    }
    Ok(Value::Float(result))
}

fn builtin_max(args: &[Value]) -> Result<Value, RuntimeError> {
    if args.is_empty() {
        return Err(RuntimeError::new("max expects at least 1 argument"));
    }
    let mut result = to_float(&args[0])?;
    for arg in &args[1..] {
        result = result.max(to_float(arg)?);
    }
    Ok(Value::Float(result))
}

fn builtin_clamp(args: &[Value]) -> Result<Value, RuntimeError> {
    check_arity("clamp", args, 3)?;
    let value = to_float(&args[0])?;
    let min = to_float(&args[1])?;
    let max = to_float(&args[2])?;
    Ok(Value::Float(value.clamp(min, max)))
}

fn builtin_sqrt(args: &[Value]) -> Result<Value, RuntimeError> {
    check_arity("sqrt", args, 1)?;
    Ok(Value::Float(to_float(&args[0])?.sqrt()))
}

fn builtin_pow(args: &[Value]) -> Result<Value, RuntimeError> {
    check_arity("pow", args, 2)?;
    Ok(Value::Float(to_float(&args[0])?.powf(to_float(&args[1])?)))
}

fn builtin_exp(args: &[Value]) -> Result<Value, RuntimeError> {
    check_arity("exp", args, 1)?;
    Ok(Value::Float(to_float(&args[0])?.exp()))
}

fn builtin_log(args: &[Value]) -> Result<Value, RuntimeError> {
    check_arity("log", args, 1)?;
    Ok(Value::Float(to_float(&args[0])?.ln()))
}

fn builtin_log10(args: &[Value]) -> Result<Value, RuntimeError> {
    check_arity("log10", args, 1)?;
    Ok(Value::Float(to_float(&args[0])?.log10()))
}

fn builtin_sin(args: &[Value]) -> Result<Value, RuntimeError> {
    check_arity("sin", args, 1)?;
    Ok(Value::Float(to_float(&args[0])?.sin()))
}

fn builtin_cos(args: &[Value]) -> Result<Value, RuntimeError> {
    check_arity("cos", args, 1)?;
    Ok(Value::Float(to_float(&args[0])?.cos()))
}

fn builtin_tan(args: &[Value]) -> Result<Value, RuntimeError> {
    check_arity("tan", args, 1)?;
    Ok(Value::Float(to_float(&args[0])?.tan()))
}

fn builtin_asin(args: &[Value]) -> Result<Value, RuntimeError> {
    check_arity("asin", args, 1)?;
    Ok(Value::Float(to_float(&args[0])?.asin()))
}

fn builtin_acos(args: &[Value]) -> Result<Value, RuntimeError> {
    check_arity("acos", args, 1)?;
    Ok(Value::Float(to_float(&args[0])?.acos()))
}

fn builtin_atan(args: &[Value]) -> Result<Value, RuntimeError> {
    check_arity("atan", args, 1)?;
    Ok(Value::Float(to_float(&args[0])?.atan()))
}

fn builtin_atan2(args: &[Value]) -> Result<Value, RuntimeError> {
    check_arity("atan2", args, 2)?;
    Ok(Value::Float(to_float(&args[0])?.atan2(to_float(&args[1])?)))
}

// Random functions (using simple pseudo-random for now)
static RANDOM_STATE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(12345);

fn next_random() -> f64 {
    let mut state = RANDOM_STATE.load(std::sync::atomic::Ordering::SeqCst);
    state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
    RANDOM_STATE.store(state, std::sync::atomic::Ordering::SeqCst);
    (state >> 33) as f64 / (1u64 << 31) as f64
}

fn builtin_random(args: &[Value]) -> Result<Value, RuntimeError> {
    match args.len() {
        0 => Ok(Value::Float(next_random())),
        2 => {
            let min = to_float(&args[0])?;
            let max = to_float(&args[1])?;
            Ok(Value::Float(min + next_random() * (max - min)))
        }
        _ => Err(RuntimeError::new("random expects 0 or 2 arguments")),
    }
}

fn builtin_random_int(args: &[Value]) -> Result<Value, RuntimeError> {
    check_arity("randomInt", args, 2)?;
    let min = to_int(&args[0])?;
    let max = to_int(&args[1])?;
    let range = (max - min + 1) as f64;
    Ok(Value::Int(min + (next_random() * range) as i64))
}

fn builtin_random_choice(args: &[Value]) -> Result<Value, RuntimeError> {
    check_arity("randomChoice", args, 1)?;
    match &args[0] {
        Value::Array(arr) => {
            if arr.is_empty() {
                Ok(Value::None)
            } else {
                let idx = (next_random() * arr.len() as f64) as usize;
                Ok(arr[idx].clone())
            }
        }
        _ => Err(RuntimeError::new(format!(
            "randomChoice expects array, got {}",
            args[0].type_name()
        ))),
    }
}

// Array functions (immutable - return new arrays)
fn builtin_len(args: &[Value]) -> Result<Value, RuntimeError> {
    check_arity("len", args, 1)?;
    match &args[0] {
        Value::Array(arr) => Ok(Value::Int(arr.len() as i64)),
        Value::String(s) => Ok(Value::Int(s.len() as i64)),
        _ => Err(RuntimeError::new(format!(
            "len expects array or string, got {}",
            args[0].type_name()
        ))),
    }
}

fn builtin_first(args: &[Value]) -> Result<Value, RuntimeError> {
    check_arity("first", args, 1)?;
    match &args[0] {
        Value::Array(arr) => Ok(arr.first().cloned().unwrap_or(Value::None)),
        _ => Err(RuntimeError::new(format!(
            "first expects array, got {}",
            args[0].type_name()
        ))),
    }
}

fn builtin_last(args: &[Value]) -> Result<Value, RuntimeError> {
    check_arity("last", args, 1)?;
    match &args[0] {
        Value::Array(arr) => Ok(arr.last().cloned().unwrap_or(Value::None)),
        _ => Err(RuntimeError::new(format!(
            "last expects array, got {}",
            args[0].type_name()
        ))),
    }
}

fn builtin_take(args: &[Value]) -> Result<Value, RuntimeError> {
    check_arity("take", args, 2)?;
    let n = to_int(&args[1])? as usize;
    match &args[0] {
        Value::Array(arr) => {
            let taken: Vec<Value> = arr.iter().take(n).cloned().collect();
            Ok(Value::Array(Gc::new(taken)))
        }
        _ => Err(RuntimeError::new(format!(
            "take expects array, got {}",
            args[0].type_name()
        ))),
    }
}

fn builtin_drop(args: &[Value]) -> Result<Value, RuntimeError> {
    check_arity("drop", args, 2)?;
    let n = to_int(&args[1])? as usize;
    match &args[0] {
        Value::Array(arr) => {
            let dropped: Vec<Value> = arr.iter().skip(n).cloned().collect();
            Ok(Value::Array(Gc::new(dropped)))
        }
        _ => Err(RuntimeError::new(format!(
            "drop expects array, got {}",
            args[0].type_name()
        ))),
    }
}

fn builtin_reverse(args: &[Value]) -> Result<Value, RuntimeError> {
    check_arity("reverse", args, 1)?;
    match &args[0] {
        Value::Array(arr) => {
            let reversed: Vec<Value> = arr.iter().rev().cloned().collect();
            Ok(Value::Array(Gc::new(reversed)))
        }
        _ => Err(RuntimeError::new(format!(
            "reverse expects array, got {}",
            args[0].type_name()
        ))),
    }
}

fn builtin_concat(args: &[Value]) -> Result<Value, RuntimeError> {
    check_arity("concat", args, 2)?;
    match (&args[0], &args[1]) {
        (Value::Array(a), Value::Array(b)) => {
            let mut result: Vec<Value> = a.iter().cloned().collect();
            result.extend(b.iter().cloned());
            Ok(Value::Array(Gc::new(result)))
        }
        (Value::String(a), Value::String(b)) => {
            Ok(Value::String(format!("{}{}", a, b).into()))
        }
        _ => Err(RuntimeError::new(format!(
            "concat expects arrays or strings, got {} and {}",
            args[0].type_name(),
            args[1].type_name()
        ))),
    }
}

fn builtin_contains(args: &[Value]) -> Result<Value, RuntimeError> {
    check_arity("contains", args, 2)?;
    match &args[0] {
        Value::Array(arr) => {
            let found = arr.iter().any(|v| values_equal(v, &args[1]));
            Ok(Value::Bool(found))
        }
        Value::String(s) => {
            if let Value::String(needle) = &args[1] {
                Ok(Value::Bool(s.contains(needle.as_ref())))
            } else {
                Err(RuntimeError::new(format!(
                    "contains on string expects string needle, got {}",
                    args[1].type_name()
                )))
            }
        }
        _ => Err(RuntimeError::new(format!(
            "contains expects array or string, got {}",
            args[0].type_name()
        ))),
    }
}

fn builtin_index_of(args: &[Value]) -> Result<Value, RuntimeError> {
    check_arity("indexOf", args, 2)?;
    match &args[0] {
        Value::Array(arr) => {
            let idx = arr.iter().position(|v| values_equal(v, &args[1]));
            Ok(idx.map_or(Value::Int(-1), |i| Value::Int(i as i64)))
        }
        _ => Err(RuntimeError::new(format!(
            "indexOf expects array, got {}",
            args[0].type_name()
        ))),
    }
}

fn builtin_flatten(args: &[Value]) -> Result<Value, RuntimeError> {
    check_arity("flatten", args, 1)?;
    match &args[0] {
        Value::Array(arr) => {
            let mut result = Vec::new();
            for item in arr.iter() {
                if let Value::Array(inner) = item {
                    result.extend(inner.iter().cloned());
                } else {
                    result.push(item.clone());
                }
            }
            Ok(Value::Array(Gc::new(result)))
        }
        _ => Err(RuntimeError::new(format!(
            "flatten expects array, got {}",
            args[0].type_name()
        ))),
    }
}

// String functions
fn builtin_str(args: &[Value]) -> Result<Value, RuntimeError> {
    check_arity("str", args, 1)?;
    Ok(Value::String(format!("{}", args[0]).into()))
}

fn builtin_split(args: &[Value]) -> Result<Value, RuntimeError> {
    check_arity("split", args, 2)?;
    match (&args[0], &args[1]) {
        (Value::String(s), Value::String(sep)) => {
            let parts: Vec<Value> = s
                .split(sep.as_ref())
                .map(|part| Value::String(part.into()))
                .collect();
            Ok(Value::Array(Gc::new(parts)))
        }
        _ => Err(RuntimeError::new(format!(
            "split expects strings, got {} and {}",
            args[0].type_name(),
            args[1].type_name()
        ))),
    }
}

fn builtin_join(args: &[Value]) -> Result<Value, RuntimeError> {
    check_arity("join", args, 2)?;
    match (&args[0], &args[1]) {
        (Value::Array(arr), Value::String(sep)) => {
            let parts: Vec<String> = arr.iter().map(|v| format!("{}", v)).collect();
            Ok(Value::String(parts.join(sep.as_ref()).into()))
        }
        _ => Err(RuntimeError::new(format!(
            "join expects array and string, got {} and {}",
            args[0].type_name(),
            args[1].type_name()
        ))),
    }
}

fn builtin_trim(args: &[Value]) -> Result<Value, RuntimeError> {
    check_arity("trim", args, 1)?;
    match &args[0] {
        Value::String(s) => Ok(Value::String(s.trim().into())),
        _ => Err(RuntimeError::new(format!(
            "trim expects string, got {}",
            args[0].type_name()
        ))),
    }
}

fn builtin_upper(args: &[Value]) -> Result<Value, RuntimeError> {
    check_arity("upper", args, 1)?;
    match &args[0] {
        Value::String(s) => Ok(Value::String(s.to_uppercase().into())),
        _ => Err(RuntimeError::new(format!(
            "upper expects string, got {}",
            args[0].type_name()
        ))),
    }
}

fn builtin_lower(args: &[Value]) -> Result<Value, RuntimeError> {
    check_arity("lower", args, 1)?;
    match &args[0] {
        Value::String(s) => Ok(Value::String(s.to_lowercase().into())),
        _ => Err(RuntimeError::new(format!(
            "lower expects string, got {}",
            args[0].type_name()
        ))),
    }
}

// Type conversion
fn builtin_int(args: &[Value]) -> Result<Value, RuntimeError> {
    check_arity("int", args, 1)?;
    Ok(Value::Int(to_int(&args[0])?))
}

fn builtin_float(args: &[Value]) -> Result<Value, RuntimeError> {
    check_arity("float", args, 1)?;
    Ok(Value::Float(to_float(&args[0])?))
}

fn builtin_bool(args: &[Value]) -> Result<Value, RuntimeError> {
    check_arity("bool", args, 1)?;
    Ok(Value::Bool(args[0].is_truthy()))
}

// Musical conversions
fn builtin_mtof(args: &[Value]) -> Result<Value, RuntimeError> {
    check_arity("mtof", args, 1)?;
    let midi = to_float(&args[0])?;
    // A4 (MIDI 69) = 440 Hz
    let freq = 440.0 * 2.0_f64.powf((midi - 69.0) / 12.0);
    Ok(Value::Frequency(freq))
}

fn builtin_ftom(args: &[Value]) -> Result<Value, RuntimeError> {
    check_arity("ftom", args, 1)?;
    let freq = to_float(&args[0])?;
    // A4 (MIDI 69) = 440 Hz
    let midi = 69.0 + 12.0 * (freq / 440.0).log2();
    Ok(Value::Float(midi))
}

fn builtin_db_to_amp(args: &[Value]) -> Result<Value, RuntimeError> {
    check_arity("dbToAmp", args, 1)?;
    let db = to_float(&args[0])?;
    Ok(Value::Float(10.0_f64.powf(db / 20.0)))
}

fn builtin_amp_to_db(args: &[Value]) -> Result<Value, RuntimeError> {
    check_arity("ampToDb", args, 1)?;
    let amp = to_float(&args[0])?;
    Ok(Value::Decibel(20.0 * amp.log10()))
}

fn builtin_bpm_to_hz(args: &[Value]) -> Result<Value, RuntimeError> {
    check_arity("bpmToHz", args, 1)?;
    let bpm = to_float(&args[0])?;
    Ok(Value::Frequency(bpm / 60.0))
}

fn builtin_hz_to_bpm(args: &[Value]) -> Result<Value, RuntimeError> {
    check_arity("hzToBpm", args, 1)?;
    let hz = to_float(&args[0])?;
    Ok(Value::Float(hz * 60.0))
}

// Utility
fn builtin_print(args: &[Value]) -> Result<Value, RuntimeError> {
    for (i, arg) in args.iter().enumerate() {
        if i > 0 {
            print!(" ");
        }
        print!("{}", arg);
    }
    println!();
    Ok(Value::None)
}

fn builtin_typeof(args: &[Value]) -> Result<Value, RuntimeError> {
    check_arity("typeof", args, 1)?;
    Ok(Value::String(args[0].type_name().into()))
}

fn values_equal(a: &Value, b: &Value) -> bool {
    a == b
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_builtin_abs() {
        assert_eq!(builtin_abs(&[Value::Int(-5)]).unwrap(), Value::Int(5));
        assert_eq!(builtin_abs(&[Value::Float(-3.14)]).unwrap(), Value::Float(3.14));
    }

    #[test]
    fn test_builtin_min_max() {
        assert_eq!(
            builtin_min(&[Value::Int(3), Value::Int(1), Value::Int(2)]).unwrap(),
            Value::Float(1.0)
        );
        assert_eq!(
            builtin_max(&[Value::Int(3), Value::Int(1), Value::Int(2)]).unwrap(),
            Value::Float(3.0)
        );
    }

    #[test]
    fn test_builtin_mtof() {
        // A4 = MIDI 69 = 440 Hz
        if let Ok(Value::Frequency(f)) = builtin_mtof(&[Value::Int(69)]) {
            assert!((f - 440.0).abs() < 0.001);
        } else {
            panic!("Expected frequency");
        }
    }

    #[test]
    fn test_builtin_len() {
        let arr = Value::Array(Gc::new(vec![
            Value::Int(1),
            Value::Int(2),
            Value::Int(3),
        ]));
        assert_eq!(builtin_len(&[arr]).unwrap(), Value::Int(3));
    }

    #[test]
    fn test_builtin_typeof() {
        assert_eq!(
            builtin_typeof(&[Value::Int(42)]).unwrap(),
            Value::String("int".into())
        );
        assert_eq!(
            builtin_typeof(&[Value::Float(3.14)]).unwrap(),
            Value::String("float".into())
        );
    }
}

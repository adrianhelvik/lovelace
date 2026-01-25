//! Hierarchical context system for musical parameters.
//!
//! Supports context inheritance, transitions (for tempo ramps, etc.),
//! and special musical bindings like @pitch, @velocity, @gate.

use std::collections::HashMap;
use std::rc::Rc;

use crate::vm::Value;

/// Easing function for transitions.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum EasingFn {
    /// Linear interpolation.
    Linear,
    /// Ease in (slow start).
    EaseIn,
    /// Ease out (slow end).
    EaseOut,
    /// Ease in and out.
    EaseInOut,
    /// Exponential.
    Exponential,
    /// Step (no interpolation).
    Step,
}

impl EasingFn {
    /// Apply easing to a normalized time value (0.0 to 1.0).
    pub fn apply(&self, t: f64) -> f64 {
        match self {
            EasingFn::Linear => t,
            EasingFn::EaseIn => t * t,
            EasingFn::EaseOut => 1.0 - (1.0 - t) * (1.0 - t),
            EasingFn::EaseInOut => {
                if t < 0.5 {
                    2.0 * t * t
                } else {
                    1.0 - (-2.0 * t + 2.0).powi(2) / 2.0
                }
            }
            EasingFn::Exponential => {
                if t == 0.0 {
                    0.0
                } else {
                    2.0_f64.powf(10.0 * (t - 1.0))
                }
            }
            EasingFn::Step => if t >= 1.0 { 1.0 } else { 0.0 },
        }
    }
}

/// A value transition over time.
#[derive(Debug, Clone)]
pub struct Transition {
    /// Starting value.
    pub start: Value,
    /// Ending value.
    pub end: Value,
    /// Duration in samples.
    pub duration_samples: u64,
    /// Easing function.
    pub easing: EasingFn,
    /// Start time in samples.
    pub start_time: u64,
}

impl Transition {
    /// Create a new transition.
    pub fn new(start: Value, end: Value, duration_samples: u64, easing: EasingFn) -> Self {
        Self {
            start,
            end,
            duration_samples,
            easing,
            start_time: 0,
        }
    }

    /// Start the transition at the given time.
    pub fn start_at(&mut self, time: u64) {
        self.start_time = time;
    }

    /// Get the interpolated value at the given time.
    pub fn value_at(&self, time: u64) -> Value {
        if time <= self.start_time {
            return self.start.clone();
        }

        let elapsed = time - self.start_time;
        if elapsed >= self.duration_samples {
            return self.end.clone();
        }

        let t = elapsed as f64 / self.duration_samples as f64;
        let eased = self.easing.apply(t);

        self.interpolate(eased)
    }

    /// Check if the transition is complete.
    pub fn is_complete(&self, time: u64) -> bool {
        time >= self.start_time + self.duration_samples
    }

    /// Interpolate between start and end values.
    fn interpolate(&self, t: f64) -> Value {
        match (&self.start, &self.end) {
            (Value::Float(a), Value::Float(b)) => {
                Value::Float(a + (b - a) * t)
            }
            (Value::Int(a), Value::Int(b)) => {
                Value::Int((*a as f64 + (*b - *a) as f64 * t) as i64)
            }
            (Value::Frequency(a), Value::Frequency(b)) => {
                Value::Frequency(a + (b - a) * t)
            }
            (Value::Decibel(a), Value::Decibel(b)) => {
                Value::Decibel(a + (b - a) * t)
            }
            (Value::Time { seconds: a }, Value::Time { seconds: b }) => {
                Value::Time { seconds: a + (b - a) * t }
            }
            // For non-interpolatable types, snap to end at t >= 0.5
            _ => {
                if t >= 0.5 {
                    self.end.clone()
                } else {
                    self.start.clone()
                }
            }
        }
    }
}

/// A context value with optional transition.
#[derive(Debug, Clone)]
pub struct ContextValue {
    /// Current value.
    pub value: Value,
    /// Active transition, if any.
    pub transition: Option<Transition>,
}

impl ContextValue {
    /// Create a new static context value.
    pub fn new(value: Value) -> Self {
        Self {
            value,
            transition: None,
        }
    }

    /// Create a context value with a transition.
    pub fn with_transition(value: Value, transition: Transition) -> Self {
        Self {
            value,
            transition: Some(transition),
        }
    }

    /// Get the value at the given time.
    pub fn value_at(&self, time: u64) -> Value {
        if let Some(ref transition) = self.transition {
            transition.value_at(time)
        } else {
            self.value.clone()
        }
    }

    /// Update the transition state.
    pub fn update(&mut self, time: u64) {
        if let Some(ref transition) = self.transition {
            if transition.is_complete(time) {
                self.value = transition.end.clone();
                self.transition = None;
            }
        }
    }
}

/// Hierarchical context for musical parameters.
///
/// Contexts form a chain where lookups traverse up to parent contexts.
/// This implements the `ctx` inheritance model from the Lovelace spec.
#[derive(Debug, Clone)]
pub struct Context {
    /// Local values in this context.
    values: HashMap<String, ContextValue>,
    /// Parent context (for inheritance).
    parent: Option<Rc<Context>>,
    /// Current time in samples (for transitions).
    current_time: u64,
}

impl Context {
    /// Create a new root context.
    pub fn new() -> Self {
        Self {
            values: HashMap::new(),
            parent: None,
            current_time: 0,
        }
    }

    /// Create a child context.
    pub fn child(parent: Rc<Context>) -> Self {
        let current_time = parent.current_time;
        Self {
            values: HashMap::new(),
            parent: Some(parent),
            current_time,
        }
    }

    /// Set the current time.
    pub fn set_time(&mut self, time: u64) {
        self.current_time = time;
    }

    /// Get a value from the context (searches parent chain).
    pub fn get(&self, name: &str) -> Option<Value> {
        if let Some(cv) = self.values.get(name) {
            Some(cv.value_at(self.current_time))
        } else if let Some(ref parent) = self.parent {
            parent.get(name)
        } else {
            None
        }
    }

    /// Set a value in this context.
    pub fn set(&mut self, name: String, value: Value) {
        self.values.insert(name, ContextValue::new(value));
    }

    /// Set a value with a transition.
    pub fn set_with_transition(
        &mut self,
        name: String,
        value: Value,
        mut transition: Transition,
    ) {
        transition.start_at(self.current_time);
        self.values.insert(name, ContextValue::with_transition(value, transition));
    }

    /// Check if a value exists in this context (not parents).
    pub fn has_local(&self, name: &str) -> bool {
        self.values.contains_key(name)
    }

    /// Check if a value exists anywhere in the context chain.
    pub fn has(&self, name: &str) -> bool {
        self.values.contains_key(name)
            || self.parent.as_ref().map_or(false, |p| p.has(name))
    }

    /// Remove a value from this context.
    pub fn remove(&mut self, name: &str) -> Option<Value> {
        self.values.remove(name).map(|cv| cv.value)
    }

    /// Update all transitions.
    pub fn update(&mut self) {
        for cv in self.values.values_mut() {
            cv.update(self.current_time);
        }
    }

    /// Get all local keys.
    pub fn local_keys(&self) -> impl Iterator<Item = &String> {
        self.values.keys()
    }

    /// Merge another context's values into this one.
    pub fn merge(&mut self, other: &Context) {
        for (key, cv) in &other.values {
            self.values.insert(key.clone(), cv.clone());
        }
    }

    /// Create a snapshot of current values (flattened, no transitions).
    pub fn snapshot(&self) -> HashMap<String, Value> {
        let mut result = HashMap::new();

        // Start with parent values
        if let Some(ref parent) = self.parent {
            result = parent.snapshot();
        }

        // Override with local values
        for (key, cv) in &self.values {
            result.insert(key.clone(), cv.value_at(self.current_time));
        }

        result
    }
}

impl Default for Context {
    fn default() -> Self {
        Self::new()
    }
}

/// Standard context keys for musical parameters.
pub mod keys {
    /// Current pitch (MIDI note number).
    pub const PITCH: &str = "@pitch";
    /// Current velocity (0.0-1.0).
    pub const VELOCITY: &str = "@velocity";
    /// Gate signal (1.0 while held, 0.0 after release).
    pub const GATE: &str = "@gate";
    /// Note duration in beats.
    pub const DURATION: &str = "@duration";
    /// Current tempo in BPM.
    pub const TEMPO: &str = "tempo";
    /// Time signature numerator.
    pub const TIME_SIG_NUM: &str = "timeSig.num";
    /// Time signature denominator.
    pub const TIME_SIG_DENOM: &str = "timeSig.denom";
    /// Current key root.
    pub const KEY_ROOT: &str = "key.root";
    /// Current key mode.
    pub const KEY_MODE: &str = "key.mode";
    /// Master volume.
    pub const VOLUME: &str = "volume";
    /// Pan position (-1.0 to 1.0).
    pub const PAN: &str = "pan";
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_easing_linear() {
        assert_eq!(EasingFn::Linear.apply(0.0), 0.0);
        assert_eq!(EasingFn::Linear.apply(0.5), 0.5);
        assert_eq!(EasingFn::Linear.apply(1.0), 1.0);
    }

    #[test]
    fn test_easing_step() {
        assert_eq!(EasingFn::Step.apply(0.0), 0.0);
        assert_eq!(EasingFn::Step.apply(0.99), 0.0);
        assert_eq!(EasingFn::Step.apply(1.0), 1.0);
    }

    #[test]
    fn test_transition_float() {
        let transition = Transition::new(
            Value::Float(0.0),
            Value::Float(100.0),
            100,
            EasingFn::Linear,
        );

        assert_eq!(transition.value_at(0), Value::Float(0.0));
        assert_eq!(transition.value_at(50), Value::Float(50.0));
        assert_eq!(transition.value_at(100), Value::Float(100.0));
        assert_eq!(transition.value_at(150), Value::Float(100.0));
    }

    #[test]
    fn test_context_inheritance() {
        let mut parent = Context::new();
        parent.set("tempo".to_string(), Value::Float(120.0));
        parent.set("key".to_string(), Value::String("C".into()));

        let parent_rc = Rc::new(parent);

        let mut child = Context::child(parent_rc);
        child.set("key".to_string(), Value::String("G".into()));

        // Child overrides parent
        assert_eq!(child.get("key"), Some(Value::String("G".into())));
        // Child inherits from parent
        assert_eq!(child.get("tempo"), Some(Value::Float(120.0)));
        // Non-existent key
        assert_eq!(child.get("nonexistent"), None);
    }

    #[test]
    fn test_context_transition() {
        let mut ctx = Context::new();
        ctx.set_time(0);

        let transition = Transition::new(
            Value::Float(120.0),
            Value::Float(140.0),
            1000,
            EasingFn::Linear,
        );
        ctx.set_with_transition("tempo".to_string(), Value::Float(120.0), transition);

        ctx.set_time(500);
        if let Some(Value::Float(v)) = ctx.get("tempo") {
            assert!((v - 130.0).abs() < 0.1);
        } else {
            panic!("Expected Float value");
        }
    }
}

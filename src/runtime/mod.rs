//! Runtime support for Lovelace.
//!
//! Provides context management, pattern evaluation, and built-in functions.

pub mod builtins;
pub mod context;
pub mod pattern;

pub use builtins::{BuiltinFn, Builtins};
pub use context::{Context, ContextValue, Transition, EasingFn};
pub use pattern::{PatternEvaluator, PatternEvent, EventKind};

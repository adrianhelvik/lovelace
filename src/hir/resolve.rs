//! Name resolution for Lovelace.
//!
//! Resolves all identifiers to their definitions and builds scope chains.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};

use super::DefId;
use crate::lexer::Span;

/// Counter for generating unique definition IDs.
static DEF_ID_COUNTER: AtomicU32 = AtomicU32::new(0);

impl DefId {
    pub fn fresh() -> Self {
        Self(DEF_ID_COUNTER.fetch_add(1, Ordering::SeqCst))
    }
}

/// A scope containing definitions.
#[derive(Debug, Clone)]
pub struct Scope {
    bindings: HashMap<String, DefId>,
    parent: Option<Box<Scope>>,
    kind: ScopeKind,
}

/// Kind of scope (affects variable capture).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScopeKind {
    /// Module scope (top-level)
    Module,
    /// Function scope (captures become upvalues)
    Function,
    /// Block scope (no capture boundary)
    Block,
    /// Instrument scope (special @ and ~ bindings)
    Instrument,
    /// Pattern scope
    Pattern,
}

impl Scope {
    pub fn new(kind: ScopeKind) -> Self {
        Self {
            bindings: HashMap::new(),
            parent: None,
            kind,
        }
    }

    pub fn with_parent(parent: Scope, kind: ScopeKind) -> Self {
        Self {
            bindings: HashMap::new(),
            parent: Some(Box::new(parent)),
            kind,
        }
    }

    /// Define a name in this scope.
    pub fn define(&mut self, name: String) -> DefId {
        let id = DefId::fresh();
        self.bindings.insert(name, id);
        id
    }

    /// Define a name with a specific DefId.
    pub fn define_with_id(&mut self, name: String, id: DefId) {
        self.bindings.insert(name, id);
    }

    /// Look up a name, searching parent scopes.
    pub fn lookup(&self, name: &str) -> Option<DefId> {
        self.bindings
            .get(name)
            .copied()
            .or_else(|| self.parent.as_ref().and_then(|p| p.lookup(name)))
    }

    /// Look up a name, returning the scope depth where it was found.
    pub fn lookup_with_depth(&self, name: &str) -> Option<(DefId, usize)> {
        if let Some(&id) = self.bindings.get(name) {
            return Some((id, 0));
        }
        self.parent
            .as_ref()
            .and_then(|p| p.lookup_with_depth(name).map(|(id, d)| (id, d + 1)))
    }

    /// Check if a name is defined locally (not in parent).
    pub fn is_local(&self, name: &str) -> bool {
        self.bindings.contains_key(name)
    }

    /// Get the scope kind.
    pub fn kind(&self) -> ScopeKind {
        self.kind
    }

    /// Check if we need to capture a variable from this scope.
    pub fn needs_capture(&self, name: &str) -> bool {
        if self.bindings.contains_key(name) {
            return false;
        }
        match self.kind {
            ScopeKind::Function | ScopeKind::Instrument => {
                self.parent.as_ref().is_some_and(|p| p.lookup(name).is_some())
            }
            _ => self.parent.as_ref().is_some_and(|p| p.needs_capture(name)),
        }
    }
}

/// Resolution context.
pub struct ResolveCtx {
    scope: Scope,
    /// Collected errors.
    pub errors: Vec<ResolveError>,
    /// Built-in definitions.
    builtins: HashMap<String, DefId>,
}

/// A resolution error.
#[derive(Debug, Clone)]
pub struct ResolveError {
    pub message: String,
    pub span: Option<Span>,
}

impl ResolveError {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            span: None,
        }
    }

    pub fn with_span(mut self, span: Span) -> Self {
        self.span = Some(span);
        self
    }
}

impl std::fmt::Display for ResolveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if let Some(span) = &self.span {
            write!(
                f,
                "{}:{}: {}",
                span.start.line, span.start.column, self.message
            )
        } else {
            write!(f, "{}", self.message)
        }
    }
}

impl std::error::Error for ResolveError {}

impl ResolveCtx {
    pub fn new() -> Self {
        let mut ctx = Self {
            scope: Scope::new(ScopeKind::Module),
            errors: Vec::new(),
            builtins: HashMap::new(),
        };
        ctx.register_builtins();
        ctx
    }

    fn register_builtins(&mut self) {
        // Register standard library functions
        let builtins = [
            // Oscillators
            "saw", "sine", "square", "triangle", "tri", "glottal", "pluck", "noise", "wavetable",
            "wavetable_mod",  // morph-swept wavetable oscillator
            "wavetable_file",  // custom wavetable from a WAV file
            "morph_env", "morph_vel",  // envelope-/velocity-driven wavetable morph
            "supersaw",  // Phase 1: Unison supersaw
            // Filters
            "lpf", "lpf_mod", "hpf", "hpf_mod", "bpf", "bpf_mod", "svf", "comb",
            "ladder",    // Phase 1: Self-oscillating ladder filter
            "amp",       // velocity-aware amplitude scaler (per-note @velocity)
            // Envelopes & automation
            "adsr", "ar", "lfo",
            "ramp",      // α.5: one-shot scripted automation (filter sweeps, etc.)
            "seq",       // Phase 2: Step sequencer
            // Effects
            "reverb", "reverb_mod", "delay", "delay_mod",
            "compress", "compressor", "gate",
            "drive", "drive_mod", "chorus", "tremolo", "vibrato", "doubler",
            "bitcrush", "saturate", "exciter", "deess", "transient", "eq", "eq_peak", "equalizer", "tilt", "limit", "flanger", "phaser",
            "wavefold", "stutter",
            "formant", "formant_mod", "band_split", "band_merge",
            // Synthesis
            "fm", "duck",
            // Sample
            "file", "stretch", "pitch", "vocal", "speak", "sing", "voice_plan", "warp",
            // Math
            "sin", "cos", "tan", "sqrt", "abs", "floor", "ceil", "round",
            "min", "max", "pow", "clamp", "lerp",
            "asin", "acos", "atan", "atan2", "log", "log2", "log10", "exp",
            "sign", "fract", "trunc",
            // Random
            "random", "randomInt", "randomChoice", "seed",
            // Array / collection
            "len", "push", "pop", "concat", "slice", "rev", "map", "filter",
            "reduce", "reverse", "sort", "flat", "first", "last", "find",
            "zip", "index_of",
            // String
            "split", "join", "trim", "upper", "lower",
            "starts_with", "ends_with", "contains",
            // Object
            "keys", "values", "object_merge",
            // Type conversion / inspection
            "to_string", "parse_int", "parse_float", "type_of",
            "range",
            // Pattern
            "transpose", "humanize", "swing", "quantize", "volume", "pan",
            "fade_in", "fade_out", "reverse", "invert",
            // Mixing
            "mix", "send", "create_bus", "off",
            // Silence
            "silence",
            // Pitch
            "pitch_shift",
            // Drums reference
            "drums",
            // Drum synthesis
            "kick", "snare", "clap", "hat", "tom", "crash", "ride", "drum_kit", "kit", "pad",
            // Timing
            "beat", "bar", "ms", "s", "hz", "db",
            // Playback
            "play",
            // Utilities
            "print", "dbg",
        ];

        for name in builtins {
            let id = DefId::fresh();
            self.builtins.insert(name.to_string(), id);
            self.scope.define_with_id(name.to_string(), id);
        }
    }

    /// Enter a new scope.
    pub fn enter_scope(&mut self, kind: ScopeKind) {
        let old = std::mem::replace(&mut self.scope, Scope::new(kind));
        self.scope = Scope::with_parent(old, kind);
    }

    /// Exit the current scope.
    pub fn exit_scope(&mut self) {
        if let Some(parent) = self.scope.parent.take() {
            self.scope = *parent;
        }
    }

    /// Define a name in the current scope.
    pub fn define(&mut self, name: &str) -> DefId {
        self.scope.define(name.to_string())
    }

    /// Define with a specific ID.
    pub fn define_with_id(&mut self, name: &str, id: DefId) {
        self.scope.define_with_id(name.to_string(), id);
    }

    /// Look up a name.
    pub fn lookup(&self, name: &str) -> Option<DefId> {
        self.scope.lookup(name)
    }

    /// Look up a name and record an error if not found.
    pub fn resolve(&mut self, name: &str, span: Span) -> Option<DefId> {
        match self.scope.lookup(name) {
            Some(id) => Some(id),
            None => {
                self.errors
                    .push(ResolveError::new(format!("undefined variable: {}", name)).with_span(span));
                None
            }
        }
    }

    /// Check if a variable needs to be captured.
    pub fn needs_capture(&self, name: &str) -> bool {
        self.scope.needs_capture(name)
    }

    /// Check if a name is a builtin.
    pub fn is_builtin(&self, name: &str) -> bool {
        self.builtins.contains_key(name)
    }

    /// Get the current scope kind.
    pub fn scope_kind(&self) -> ScopeKind {
        self.scope.kind()
    }
}

impl Default for ResolveCtx {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_scope_define_lookup() {
        let mut scope = Scope::new(ScopeKind::Module);
        let id = scope.define("foo".to_string());
        assert_eq!(scope.lookup("foo"), Some(id));
        assert_eq!(scope.lookup("bar"), None);
    }

    #[test]
    fn test_scope_parent() {
        let mut parent = Scope::new(ScopeKind::Module);
        let parent_id = parent.define("foo".to_string());

        let mut child = Scope::with_parent(parent, ScopeKind::Block);
        let child_id = child.define("bar".to_string());

        assert_eq!(child.lookup("foo"), Some(parent_id));
        assert_eq!(child.lookup("bar"), Some(child_id));
    }

    #[test]
    fn test_scope_shadowing() {
        let mut parent = Scope::new(ScopeKind::Module);
        let _parent_id = parent.define("foo".to_string());

        let mut child = Scope::with_parent(parent, ScopeKind::Block);
        let child_id = child.define("foo".to_string());

        // Child shadows parent
        assert_eq!(child.lookup("foo"), Some(child_id));
    }

    #[test]
    fn test_resolve_ctx_builtins() {
        let ctx = ResolveCtx::new();
        assert!(ctx.is_builtin("saw"));
        assert!(ctx.is_builtin("lpf"));
        assert!(ctx.is_builtin("send"));
        assert!(ctx.is_builtin("random"));
        assert!(ctx.lookup("saw").is_some());
    }

    #[test]
    fn test_resolve_ctx_scopes() {
        let mut ctx = ResolveCtx::new();
        let id = ctx.define("foo");
        ctx.enter_scope(ScopeKind::Function);
        assert_eq!(ctx.lookup("foo"), Some(id));
        ctx.exit_scope();
    }
}

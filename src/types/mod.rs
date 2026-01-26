//! Type system for the Lovelace music DSL.
//!
//! Provides type representation, inference, and checking for gradual typing.

pub mod check;
pub mod infer;
pub mod musical;

use std::collections::HashMap;
use std::fmt;
use std::sync::atomic::{AtomicU32, Ordering};

/// Counter for generating unique type variable IDs.
static TYPE_VAR_COUNTER: AtomicU32 = AtomicU32::new(0);

/// Unique identifier for type variables.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TypeVarId(pub u32);

impl TypeVarId {
    pub fn fresh() -> Self {
        Self(TYPE_VAR_COUNTER.fetch_add(1, Ordering::SeqCst))
    }
}

/// Type representation for Lovelace.
#[derive(Debug, Clone, PartialEq)]
pub enum Type {
    // Primitives
    Int,
    Float,
    Bool,
    String,
    Unit,

    // Musical types (from AST literals)
    Pitch,
    Duration,
    Time,
    Frequency,
    Decibel,
    Ratio,
    Key,
    /// Frequency-qualified value (e.g., +1db @ 60hz for EQ parameters)
    FreqQualified,

    // Signal types
    Signal(Box<Type>),
    Instrument,
    Effect,
    Pattern,
    Track,
    Section,
    Song,

    // Compound types
    Array(Box<Type>),
    Tuple(Vec<Type>),
    Object(HashMap<String, Type>),
    Function {
        params: Vec<Type>,
        ret: Box<Type>,
    },

    // Gradual typing support
    Any,
    Var(TypeVarId),

    // Constraint types
    Range {
        base: Box<Type>,
        min: f64,
        max: f64,
    },
    Union(Vec<Type>),

    // Error type for recovery
    Error,
}

impl Type {
    /// Check if this type is a numeric type.
    pub fn is_numeric(&self) -> bool {
        matches!(
            self,
            Type::Int | Type::Float | Type::Frequency | Type::Decibel | Type::Duration
        )
    }

    /// Check if this type is a musical type.
    pub fn is_musical(&self) -> bool {
        matches!(
            self,
            Type::Pitch
                | Type::Duration
                | Type::Time
                | Type::Frequency
                | Type::Decibel
                | Type::Ratio
                | Type::Key
        )
    }

    /// Check if this type is a signal-related type.
    pub fn is_signal_related(&self) -> bool {
        matches!(
            self,
            Type::Signal(_) | Type::Instrument | Type::Effect | Type::Pattern | Type::Track
        )
    }

    /// Check if this type is the dynamic `Any` type.
    pub fn is_any(&self) -> bool {
        matches!(self, Type::Any)
    }

    /// Check if this type is a type variable.
    pub fn is_var(&self) -> bool {
        matches!(self, Type::Var(_))
    }

    /// Check if this type is the error type.
    pub fn is_error(&self) -> bool {
        matches!(self, Type::Error)
    }

    /// Create a function type.
    pub fn function(params: Vec<Type>, ret: Type) -> Self {
        Type::Function {
            params,
            ret: Box::new(ret),
        }
    }

    /// Create an array type.
    pub fn array(elem: Type) -> Self {
        Type::Array(Box::new(elem))
    }

    /// Create a signal type.
    pub fn signal(inner: Type) -> Self {
        Type::Signal(Box::new(inner))
    }

    /// Create a range-constrained type.
    pub fn range(base: Type, min: f64, max: f64) -> Self {
        Type::Range {
            base: Box::new(base),
            min,
            max,
        }
    }

    /// Substitute type variables according to a substitution map.
    pub fn substitute(&self, subst: &HashMap<TypeVarId, Type>) -> Type {
        match self {
            Type::Var(id) => subst.get(id).cloned().unwrap_or_else(|| self.clone()),
            Type::Array(elem) => Type::Array(Box::new(elem.substitute(subst))),
            Type::Tuple(elems) => {
                Type::Tuple(elems.iter().map(|e| e.substitute(subst)).collect())
            }
            Type::Object(fields) => Type::Object(
                fields
                    .iter()
                    .map(|(k, v)| (k.clone(), v.substitute(subst)))
                    .collect(),
            ),
            Type::Function { params, ret } => Type::Function {
                params: params.iter().map(|p| p.substitute(subst)).collect(),
                ret: Box::new(ret.substitute(subst)),
            },
            Type::Signal(inner) => Type::Signal(Box::new(inner.substitute(subst))),
            Type::Range { base, min, max } => Type::Range {
                base: Box::new(base.substitute(subst)),
                min: *min,
                max: *max,
            },
            Type::Union(types) => {
                Type::Union(types.iter().map(|t| t.substitute(subst)).collect())
            }
            _ => self.clone(),
        }
    }

    /// Collect all free type variables in this type.
    pub fn free_vars(&self) -> Vec<TypeVarId> {
        let mut vars = Vec::new();
        self.collect_free_vars(&mut vars);
        vars
    }

    fn collect_free_vars(&self, vars: &mut Vec<TypeVarId>) {
        match self {
            Type::Var(id) => {
                if !vars.contains(id) {
                    vars.push(*id);
                }
            }
            Type::Array(elem) => elem.collect_free_vars(vars),
            Type::Tuple(elems) => {
                for e in elems {
                    e.collect_free_vars(vars);
                }
            }
            Type::Object(fields) => {
                for v in fields.values() {
                    v.collect_free_vars(vars);
                }
            }
            Type::Function { params, ret } => {
                for p in params {
                    p.collect_free_vars(vars);
                }
                ret.collect_free_vars(vars);
            }
            Type::Signal(inner) => inner.collect_free_vars(vars),
            Type::Range { base, .. } => base.collect_free_vars(vars),
            Type::Union(types) => {
                for t in types {
                    t.collect_free_vars(vars);
                }
            }
            _ => {}
        }
    }
}

impl fmt::Display for Type {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Type::Int => write!(f, "int"),
            Type::Float => write!(f, "float"),
            Type::Bool => write!(f, "bool"),
            Type::String => write!(f, "string"),
            Type::Unit => write!(f, "()"),
            Type::Pitch => write!(f, "Pitch"),
            Type::Duration => write!(f, "Duration"),
            Type::Time => write!(f, "Time"),
            Type::Frequency => write!(f, "Frequency"),
            Type::Decibel => write!(f, "Decibel"),
            Type::Ratio => write!(f, "Ratio"),
            Type::Key => write!(f, "Key"),
            Type::FreqQualified => write!(f, "FreqQualified"),
            Type::Signal(inner) => write!(f, "Signal<{}>", inner),
            Type::Instrument => write!(f, "Instrument"),
            Type::Effect => write!(f, "Effect"),
            Type::Pattern => write!(f, "Pattern"),
            Type::Track => write!(f, "Track"),
            Type::Section => write!(f, "Section"),
            Type::Song => write!(f, "Song"),
            Type::Array(elem) => write!(f, "[{}]", elem),
            Type::Tuple(elems) => {
                write!(f, "(")?;
                for (i, e) in elems.iter().enumerate() {
                    if i > 0 {
                        write!(f, ", ")?;
                    }
                    write!(f, "{}", e)?;
                }
                write!(f, ")")
            }
            Type::Object(fields) => {
                write!(f, "{{ ")?;
                for (i, (k, v)) in fields.iter().enumerate() {
                    if i > 0 {
                        write!(f, ", ")?;
                    }
                    write!(f, "{}: {}", k, v)?;
                }
                write!(f, " }}")
            }
            Type::Function { params, ret } => {
                write!(f, "fn(")?;
                for (i, p) in params.iter().enumerate() {
                    if i > 0 {
                        write!(f, ", ")?;
                    }
                    write!(f, "{}", p)?;
                }
                write!(f, ") -> {}", ret)
            }
            Type::Any => write!(f, "any"),
            Type::Var(id) => write!(f, "?{}", id.0),
            Type::Range { base, min, max } => write!(f, "{}[{}..{}]", base, min, max),
            Type::Union(types) => {
                for (i, t) in types.iter().enumerate() {
                    if i > 0 {
                        write!(f, " | ")?;
                    }
                    write!(f, "{}", t)?;
                }
                Ok(())
            }
            Type::Error => write!(f, "<error>"),
        }
    }
}

/// Type scheme for polymorphic types (forall quantification).
#[derive(Debug, Clone)]
pub struct TypeScheme {
    /// Quantified type variables.
    pub vars: Vec<TypeVarId>,
    /// The underlying type.
    pub ty: Type,
}

impl TypeScheme {
    pub fn mono(ty: Type) -> Self {
        Self { vars: vec![], ty }
    }

    pub fn poly(vars: Vec<TypeVarId>, ty: Type) -> Self {
        Self { vars, ty }
    }

    /// Instantiate this scheme with fresh type variables.
    pub fn instantiate(&self) -> Type {
        if self.vars.is_empty() {
            return self.ty.clone();
        }

        let subst: HashMap<TypeVarId, Type> = self
            .vars
            .iter()
            .map(|&v| (v, Type::Var(TypeVarId::fresh())))
            .collect();

        self.ty.substitute(&subst)
    }
}

/// Type environment mapping names to type schemes.
#[derive(Debug, Clone, Default)]
pub struct TypeEnv {
    bindings: HashMap<String, TypeScheme>,
    parent: Option<Box<TypeEnv>>,
}

impl TypeEnv {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_parent(parent: TypeEnv) -> Self {
        Self {
            bindings: HashMap::new(),
            parent: Some(Box::new(parent)),
        }
    }

    pub fn bind(&mut self, name: String, scheme: TypeScheme) {
        self.bindings.insert(name, scheme);
    }

    pub fn lookup(&self, name: &str) -> Option<&TypeScheme> {
        self.bindings
            .get(name)
            .or_else(|| self.parent.as_ref().and_then(|p| p.lookup(name)))
    }

    /// Generalize a type to a type scheme, quantifying over all free variables
    /// not present in the environment.
    pub fn generalize(&self, ty: &Type) -> TypeScheme {
        let env_vars = self.free_vars();
        let ty_vars = ty.free_vars();
        let vars: Vec<TypeVarId> = ty_vars
            .into_iter()
            .filter(|v| !env_vars.contains(v))
            .collect();
        TypeScheme::poly(vars, ty.clone())
    }

    fn free_vars(&self) -> Vec<TypeVarId> {
        let mut vars = Vec::new();
        for scheme in self.bindings.values() {
            for v in scheme.ty.free_vars() {
                if !scheme.vars.contains(&v) && !vars.contains(&v) {
                    vars.push(v);
                }
            }
        }
        if let Some(parent) = &self.parent {
            for v in parent.free_vars() {
                if !vars.contains(&v) {
                    vars.push(v);
                }
            }
        }
        vars
    }
}

/// Type error.
#[derive(Debug, Clone)]
pub struct TypeError {
    pub message: String,
    pub span: Option<crate::lexer::Span>,
}

impl TypeError {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            span: None,
        }
    }

    pub fn with_span(mut self, span: crate::lexer::Span) -> Self {
        self.span = Some(span);
        self
    }
}

impl fmt::Display for TypeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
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

impl std::error::Error for TypeError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_type_display() {
        assert_eq!(Type::Int.to_string(), "int");
        assert_eq!(Type::array(Type::Float).to_string(), "[float]");
        assert_eq!(
            Type::function(vec![Type::Int, Type::Int], Type::Int).to_string(),
            "fn(int, int) -> int"
        );
    }

    #[test]
    fn test_type_var_fresh() {
        let v1 = TypeVarId::fresh();
        let v2 = TypeVarId::fresh();
        assert_ne!(v1, v2);
    }

    #[test]
    fn test_type_scheme_instantiate() {
        let var = TypeVarId::fresh();
        let scheme = TypeScheme::poly(vec![var], Type::Var(var));
        let ty = scheme.instantiate();
        assert!(matches!(ty, Type::Var(_)));
        if let Type::Var(id) = ty {
            assert_ne!(id, var);
        }
    }
}

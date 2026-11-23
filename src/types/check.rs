//! Type checking pass for Lovelace.
//!
//! Validates types and produces typed AST/HIR.

use super::{Type, TypeEnv, TypeError};
use crate::parser::ast::{self, Expr, Item, Program};

/// Type checking context.
pub struct CheckCtx {
    #[allow(dead_code)]
    env: TypeEnv,
    errors: Vec<TypeError>,
}

impl CheckCtx {
    pub fn new() -> Self {
        Self {
            env: TypeEnv::new(),
            errors: Vec::new(),
        }
    }

    /// Check a program and collect any type errors.
    pub fn check_program(&mut self, program: &Program) -> Result<(), Vec<TypeError>> {
        for item in &program.items {
            if let Err(e) = self.check_item(&item.node) {
                self.errors.push(e);
            }
        }

        if self.errors.is_empty() {
            Ok(())
        } else {
            Err(std::mem::take(&mut self.errors))
        }
    }

    /// Check an item.
    fn check_item(&mut self, item: &Item) -> Result<(), TypeError> {
        match item {
            Item::Const(decl) => {
                self.check_expr(&decl.value.node)?;
                Ok(())
            }
            Item::Let(decl) => {
                self.check_expr(&decl.value.node)?;
                Ok(())
            }
            Item::Var(decl) => {
                self.check_expr(&decl.value.node)?;
                Ok(())
            }
            Item::Ctx(decl) => {
                self.check_expr(&decl.value.node)?;
                if let Some(trans) = &decl.transition {
                    self.check_expr(&trans.target.node)?;
                    self.check_expr(&trans.duration.node)?;
                    if let Some(easing) = &trans.easing {
                        self.check_expr(&easing.node)?;
                    }
                }
                Ok(())
            }
            Item::Fn(decl) => {
                self.check_expr(&decl.body.node)?;
                Ok(())
            }
            Item::Synth(decl) => self.check_synth_body(&decl.body),
            Item::Instrument(decl) => self.check_instrument_body(&decl.body),
            Item::Effect(decl) => self.check_effect_body(&decl.body),
            Item::Pattern(decl) => {
                for elem in &decl.body {
                    self.check_pattern_element(&elem.node)?;
                }
                Ok(())
            }
            Item::Drums(_) => Ok(()),
            Item::Track(decl) => {
                self.check_expr(&decl.body.instrument.node)?;
                self.check_expr(&decl.body.pattern.node)?;
                if let Some(fx) = &decl.body.effects {
                    self.check_expr(&fx.node)?;
                }
                Ok(())
            }
            Item::Section(decl) => {
                for ctx in &decl.body.ctx {
                    self.check_expr(&ctx.value.node)?;
                }
                for content in &decl.body.content {
                    self.check_expr(&content.node)?;
                }
                Ok(())
            }
            Item::Song(decl) => {
                for ctx in &decl.body.ctx {
                    self.check_expr(&ctx.value.node)?;
                }
                for section in &decl.body.sections {
                    self.check_item(&section.node)?;
                }
                if let Some(structure) = &decl.body.structure {
                    self.check_expr(&structure.node)?;
                }
                Ok(())
            }
            Item::Piece(decl) => {
                self.check_expr(&decl.body.node)?;
                Ok(())
            }
            Item::Audio(decl) => {
                self.check_expr(&decl.value.node)?;
                Ok(())
            }
            Item::Sample(decl) => {
                self.check_expr(&decl.source.node)?;
                Ok(())
            }
            Item::Type(_) => Ok(()),
            Item::Group(_) | Item::Marker(_) | Item::SectionRange(_) | Item::Change(_) => Ok(()),
            Item::Duck(decl) => {
                self.check_expr(&decl.trigger.node)?;
                self.check_expr(&decl.target.node)?;
                self.check_expr(&decl.amount.node)?;
                if let Some(attack) = &decl.attack {
                    self.check_expr(&attack.node)?;
                }
                if let Some(release) = &decl.release {
                    self.check_expr(&release.node)?;
                }
                Ok(())
            }
            Item::Bus(decl) => {
                self.check_expr(&decl.inputs.node)?;
                if let Some(fx) = &decl.effects {
                    self.check_expr(&fx.node)?;
                }
                Ok(())
            }
            Item::Master(decl) => {
                self.check_expr(&decl.mix.node)?;
                if let Some(fx) = &decl.effects {
                    self.check_expr(&fx.node)?;
                }
                Ok(())
            }
            Item::Import(_) | Item::Export(_) => Ok(()),
            Item::Expr(expr) => {
                self.check_expr(&expr.node)?;
                Ok(())
            }
            Item::Assign(stmt) => {
                self.check_expr(&stmt.value.node)?;
                Ok(())
            }
            Item::Error => Ok(()),
        }
    }

    fn check_synth_body(&mut self, body: &ast::SynthBody) -> Result<(), TypeError> {
        match body {
            ast::SynthBody::Chain(expr) => self.check_expr(&expr.node),
            ast::SynthBody::Graph(graph) => {
                for node in &graph.nodes {
                    self.check_expr(&node.value.node)?;
                }
                for m in &graph.mods {
                    self.check_expr(&m.value.node)?;
                }
                self.check_expr(&graph.out.node)
            }
        }
    }

    fn check_instrument_body(&mut self, body: &ast::InstrumentBody) -> Result<(), TypeError> {
        for node in &body.nodes {
            self.check_expr(&node.value.node)?;
        }
        for m in &body.mods {
            self.check_expr(&m.value.node)?;
        }
        for l in &body.lets {
            self.check_expr(&l.value.node)?;
        }
        self.check_expr(&body.out.node)?;
        Ok(())
    }

    fn check_effect_body(&mut self, body: &ast::EffectBody) -> Result<(), TypeError> {
        match body {
            ast::EffectBody::Chain(expr) => self.check_expr(&expr.node),
            ast::EffectBody::Function { body, .. } => self.check_expr(&body.node),
        }
    }

    fn check_pattern_element(&mut self, elem: &ast::PatternElement) -> Result<(), TypeError> {
        match elem {
            ast::PatternElement::Note(note) => {
                self.check_expr(&note.pitch.node)?;
                self.check_expr(&note.duration.node)?;
                for (_, value) in &note.attributes {
                    self.check_expr(&value.node)?;
                }
                Ok(())
            }
            ast::PatternElement::Chord(chord) => {
                for pitch in &chord.pitches {
                    self.check_expr(&pitch.node)?;
                }
                self.check_expr(&chord.duration.node)?;
                for (_, value) in &chord.attributes {
                    self.check_expr(&value.node)?;
                }
                Ok(())
            }
            ast::PatternElement::Rest(dur) => self.check_expr(&dur.node),
            ast::PatternElement::PatternRef(_) => Ok(()),
            ast::PatternElement::Sequence(elems) => {
                for e in elems {
                    self.check_pattern_element(&e.node)?;
                }
                Ok(())
            }
            ast::PatternElement::Parallel(elems) => {
                for e in elems {
                    self.check_pattern_element(&e.node)?;
                }
                Ok(())
            }
            ast::PatternElement::Pipeline(elem, transform) => {
                self.check_pattern_element(&elem.node)?;
                self.check_expr(&transform.node)
            }
            ast::PatternElement::Repeat(elem, _) => self.check_pattern_element(&elem.node),
        }
    }

    fn check_expr(&mut self, expr: &Expr) -> Result<(), TypeError> {
        match expr {
            // Literals are always valid
            Expr::Integer(_)
            | Expr::Float(_)
            | Expr::String(_)
            | Expr::Bool(_)
            | Expr::None
            | Expr::Pitch { .. }
            | Expr::Frequency { .. }
            | Expr::Duration { .. }
            | Expr::Decibel(_)
            | Expr::Octaves(_)
            | Expr::Percent(_)
            | Expr::Ratio { .. }
            | Expr::AdditiveRatio { .. }
            | Expr::Time { .. }
            | Expr::Key { .. } => Ok(()),
            Expr::Cast { expr, .. } => self.check_expr(&expr.node),

            Expr::Ident(_) | Expr::AtRef(_) | Expr::ModRef(_) => Ok(()),

            Expr::Array(elems) => {
                for e in elems {
                    self.check_expr(&e.node)?;
                }
                Ok(())
            }

            Expr::Tuple(elems) => {
                for e in elems {
                    self.check_expr(&e.node)?;
                }
                Ok(())
            }

            Expr::Object(fields) => {
                for (_, v) in fields {
                    self.check_expr(&v.node)?;
                }
                Ok(())
            }

            Expr::Binary { left, right, .. } => {
                self.check_expr(&left.node)?;
                self.check_expr(&right.node)
            }

            Expr::Unary { operand, .. } => self.check_expr(&operand.node),

            Expr::Call { callee, args } => {
                self.check_expr(&callee.node)?;
                for arg in args {
                    self.check_expr(&arg.value.node)?;
                }
                Ok(())
            }

            Expr::MethodCall { receiver, args, .. } => {
                self.check_expr(&receiver.node)?;
                for arg in args {
                    self.check_expr(&arg.value.node)?;
                }
                Ok(())
            }

            Expr::Member { object, .. } => self.check_expr(&object.node),

            Expr::Index { object, index } => {
                self.check_expr(&object.node)?;
                self.check_expr(&index.node)
            }

            Expr::If {
                condition,
                then_branch,
                else_branch,
            } => {
                self.check_expr(&condition.node)?;
                self.check_expr(&then_branch.node)?;
                if let Some(e) = else_branch {
                    self.check_expr(&e.node)?;
                }
                Ok(())
            }

            Expr::Match { scrutinee, arms } => {
                self.check_expr(&scrutinee.node)?;
                for arm in arms {
                    if let Some(guard) = &arm.guard {
                        self.check_expr(&guard.node)?;
                    }
                    self.check_expr(&arm.body.node)?;
                }
                Ok(())
            }

            Expr::For { iterable, body, .. } => {
                self.check_expr(&iterable.node)?;
                self.check_expr(&body.node)
            }

            Expr::While { condition, body } => {
                self.check_expr(&condition.node)?;
                self.check_expr(&body.node)
            }

            Expr::Lambda { body, .. } => self.check_expr(&body.node),

            Expr::Block { statements, result } => {
                for stmt in statements {
                    self.check_item(&stmt.node)?;
                }
                if let Some(r) = result {
                    self.check_expr(&r.node)?;
                }
                Ok(())
            }

            Expr::Line { points } | Expr::Kit { pads: points } => {
                for (time, value) in points {
                    self.check_expr(&time.node)?;
                    self.check_expr(&value.node)?;
                }
                Ok(())
            }

            Expr::Curve { easing, points } => {
                self.check_expr(&easing.node)?;
                for (time, value) in points {
                    self.check_expr(&time.node)?;
                    self.check_expr(&value.node)?;
                }
                Ok(())
            }

            Expr::Range { start, end, .. } => {
                self.check_expr(&start.node)?;
                self.check_expr(&end.node)
            }

            Expr::With { base, overrides } => {
                self.check_expr(&base.node)?;
                for (_, v) in overrides {
                    self.check_expr(&v.node)?;
                }
                Ok(())
            }

            Expr::At { expr, time } => {
                self.check_expr(&expr.node)?;
                self.check_expr(&time.node)
            }

            Expr::DurationSuffix { expr, duration } => {
                self.check_expr(&expr.node)?;
                self.check_expr(&duration.node)
            }

            Expr::Paren(inner) => self.check_expr(&inner.node),

            Expr::Return(value) => {
                if let Some(v) = value { self.check_expr(&v.node)?; }
                Ok(())
            }
            Expr::Break | Expr::Continue => Ok(()),

            Expr::Error => Ok(()),
        }
    }
}

impl Default for CheckCtx {
    fn default() -> Self {
        Self::new()
    }
}

/// Validate range constraints at compile time where possible.
pub fn validate_range(value: f64, min: f64, max: f64) -> Result<(), TypeError> {
    if value >= min && value <= max {
        Ok(())
    } else {
        Err(TypeError::new(format!(
            "value {} is outside range [{}..{}]",
            value, min, max
        )))
    }
}

/// Check if a type is assignable to another (subtype check with gradual typing).
pub fn is_assignable(from: &Type, to: &Type) -> bool {
    // Any is assignable to/from anything
    if matches!(from, Type::Any) || matches!(to, Type::Any) {
        return true;
    }

    // Error type propagates
    if matches!(from, Type::Error) || matches!(to, Type::Error) {
        return true;
    }

    // Same type
    if from == to {
        return true;
    }

    // Numeric coercion
    if matches!(from, Type::Int) && matches!(to, Type::Float) {
        return true;
    }

    // Array covariance
    if let (Type::Array(f), Type::Array(t)) = (from, to) {
        return is_assignable(f, t);
    }

    // Function contravariant in params, covariant in return
    if let (
        Type::Function {
            params: fp,
            ret: fr,
        },
        Type::Function {
            params: tp,
            ret: tr,
        },
    ) = (from, to)
    {
        if fp.len() != tp.len() {
            return false;
        }
        // Contravariant: to params must be assignable to from params
        for (f, t) in fp.iter().zip(tp.iter()) {
            if !is_assignable(t, f) {
                return false;
            }
        }
        // Covariant: from return must be assignable to to return
        return is_assignable(fr, tr);
    }

    // Union: from must be assignable to at least one variant
    if let Type::Union(variants) = to {
        return variants.iter().any(|v| is_assignable(from, v));
    }

    // Range: check base type
    if let (Type::Range { base: fb, .. }, Type::Range { base: tb, .. }) = (from, to) {
        return is_assignable(fb, tb);
    }
    if let (Type::Range { base, .. }, t) | (t, Type::Range { base, .. }) = (from, to) {
        return is_assignable(base, t);
    }

    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_is_assignable_same() {
        assert!(is_assignable(&Type::Int, &Type::Int));
        assert!(is_assignable(&Type::String, &Type::String));
    }

    #[test]
    fn test_is_assignable_any() {
        assert!(is_assignable(&Type::Any, &Type::Int));
        assert!(is_assignable(&Type::Int, &Type::Any));
    }

    #[test]
    fn test_is_assignable_numeric() {
        assert!(is_assignable(&Type::Int, &Type::Float));
        assert!(!is_assignable(&Type::Float, &Type::Int));
    }

    #[test]
    fn test_is_assignable_array() {
        assert!(is_assignable(
            &Type::array(Type::Int),
            &Type::array(Type::Int)
        ));
    }

    #[test]
    fn test_validate_range() {
        assert!(validate_range(0.5, 0.0, 1.0).is_ok());
        assert!(validate_range(1.5, 0.0, 1.0).is_err());
    }
}

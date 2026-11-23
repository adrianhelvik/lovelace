//! Hindley-Milner type inference for Lovelace.
//!
//! Implements unification-based type inference with support for gradual typing.

use std::collections::HashMap;

use super::{Type, TypeEnv, TypeError, TypeScheme, TypeVarId};
use crate::parser::ast::{self, BinaryOp, Expr, Item, Program, Spanned, UnaryOp};

/// Type inference context.
pub struct InferCtx {
    /// Current type environment.
    pub env: TypeEnv,
    /// Substitution accumulated during unification.
    subst: HashMap<TypeVarId, Type>,
    /// Collected errors.
    errors: Vec<TypeError>,
}

impl InferCtx {
    pub fn new() -> Self {
        let mut env = TypeEnv::new();

        // Register built-in types
        env.bind("int".to_string(), TypeScheme::mono(Type::Int));
        env.bind("float".to_string(), TypeScheme::mono(Type::Float));
        env.bind("bool".to_string(), TypeScheme::mono(Type::Bool));
        env.bind("string".to_string(), TypeScheme::mono(Type::String));

        // Register standard library functions
        Self::register_stdlib(&mut env);

        Self {
            env,
            subst: HashMap::new(),
            errors: Vec::new(),
        }
    }

    fn register_stdlib(env: &mut TypeEnv) {
        // Oscillators: fn(freq: Frequency) -> Signal<float>
        let osc_type = Type::function(vec![Type::Frequency], Type::signal(Type::Float));
        for name in ["saw", "sine", "square", "tri", "noise"] {
            env.bind(name.to_string(), TypeScheme::mono(osc_type.clone()));
        }

        // Filter: fn(freq: Frequency, res: float) -> Effect
        let filter_type = Type::function(vec![Type::Frequency, Type::Float], Type::Effect);
        for name in ["lpf", "hpf", "bpf", "svf"] {
            env.bind(name.to_string(), TypeScheme::mono(filter_type.clone()));
        }

        // ADSR: fn(a: Duration, d: Duration, s: float, r: Duration) -> Effect
        let adsr_type = Type::function(
            vec![Type::Duration, Type::Duration, Type::Float, Type::Duration],
            Type::Effect,
        );
        env.bind("adsr".to_string(), TypeScheme::mono(adsr_type));

        // Reverb, delay, etc.: fn(...) -> Effect
        let reverb_type =
            Type::function(vec![Type::Float, Type::Float, Type::Float], Type::Effect);
        env.bind("reverb".to_string(), TypeScheme::mono(reverb_type));

        let delay_type = Type::function(
            vec![Type::Duration, Type::Float, Type::Float],
            Type::Effect,
        );
        env.bind("delay".to_string(), TypeScheme::mono(delay_type));

        let compress_type = Type::function(
            vec![Type::Float, Type::Decibel, Type::Duration, Type::Duration],
            Type::Effect,
        );
        env.bind("compress".to_string(), TypeScheme::mono(compress_type));

        // Math functions
        let math_unary = Type::function(vec![Type::Float], Type::Float);
        for name in ["sin", "cos", "tan", "sqrt", "abs", "floor", "ceil", "round"] {
            env.bind(name.to_string(), TypeScheme::mono(math_unary.clone()));
        }

        let math_binary = Type::function(vec![Type::Float, Type::Float], Type::Float);
        for name in ["min", "max", "pow"] {
            env.bind(name.to_string(), TypeScheme::mono(math_binary.clone()));
        }

        // Pattern transforms
        let pattern_transform = Type::function(vec![Type::Pattern], Type::Pattern);
        for name in ["transpose", "reverse", "humanize", "swing"] {
            env.bind(name.to_string(), TypeScheme::mono(pattern_transform.clone()));
        }

        // Timing functions
        env.bind(
            "beat".to_string(),
            TypeScheme::mono(Type::function(vec![Type::Float], Type::Duration)),
        );
        env.bind(
            "bar".to_string(),
            TypeScheme::mono(Type::function(vec![Type::Float], Type::Duration)),
        );
    }

    /// Generate a fresh type variable.
    pub fn fresh_var(&mut self) -> Type {
        Type::Var(TypeVarId::fresh())
    }

    /// Apply the current substitution to a type.
    pub fn apply(&self, ty: &Type) -> Type {
        let mut result = ty.clone();
        loop {
            let next = result.substitute(&self.subst);
            if next == result {
                break;
            }
            result = next;
        }
        result
    }

    /// Unify two types.
    pub fn unify(&mut self, t1: &Type, t2: &Type) -> Result<(), TypeError> {
        let t1 = self.apply(t1);
        let t2 = self.apply(t2);

        match (&t1, &t2) {
            // Same type
            _ if t1 == t2 => Ok(()),

            // Any matches everything (gradual typing)
            (Type::Any, _) | (_, Type::Any) => Ok(()),

            // Error propagates
            (Type::Error, _) | (_, Type::Error) => Ok(()),

            // Type variable binding
            (Type::Var(id), t) | (t, Type::Var(id)) => {
                if self.occurs_check(*id, t) {
                    Err(TypeError::new(format!(
                        "infinite type: ?{} occurs in {}",
                        id.0, t
                    )))
                } else {
                    self.subst.insert(*id, t.clone());
                    Ok(())
                }
            }

            // Numeric coercion: Int can be used where Float is expected
            (Type::Int, Type::Float) | (Type::Float, Type::Int) => Ok(()),

            // Array types
            (Type::Array(e1), Type::Array(e2)) => self.unify(e1, e2),

            // Tuple types
            (Type::Tuple(t1), Type::Tuple(t2)) if t1.len() == t2.len() => {
                for (a, b) in t1.iter().zip(t2.iter()) {
                    self.unify(a, b)?;
                }
                Ok(())
            }

            // Function types
            (
                Type::Function {
                    params: p1,
                    ret: r1,
                },
                Type::Function {
                    params: p2,
                    ret: r2,
                },
            ) if p1.len() == p2.len() => {
                for (a, b) in p1.iter().zip(p2.iter()) {
                    self.unify(a, b)?;
                }
                self.unify(r1, r2)
            }

            // Signal types
            (Type::Signal(s1), Type::Signal(s2)) => self.unify(s1, s2),

            // Range types: check base type matches
            (Type::Range { base: b1, .. }, Type::Range { base: b2, .. }) => self.unify(b1, b2),
            (Type::Range { base, .. }, t) | (t, Type::Range { base, .. }) => self.unify(base, t),

            // Union types: t1 is subtype of Union if it matches any variant
            (t, Type::Union(variants)) | (Type::Union(variants), t) => {
                for v in variants {
                    if self.unify(t, v).is_ok() {
                        return Ok(());
                    }
                }
                Err(TypeError::new(format!(
                    "type {} is not in union {}",
                    t1, t2
                )))
            }

            _ => Err(TypeError::new(format!(
                "cannot unify {} with {}",
                t1, t2
            ))),
        }
    }

    /// Check if a type variable occurs in a type (for infinite type prevention).
    fn occurs_check(&self, var: TypeVarId, ty: &Type) -> bool {
        match ty {
            Type::Var(id) => *id == var,
            Type::Array(elem) => self.occurs_check(var, elem),
            Type::Tuple(elems) => elems.iter().any(|e| self.occurs_check(var, e)),
            Type::Object(fields) => fields.values().any(|v| self.occurs_check(var, v)),
            Type::Function { params, ret } => {
                params.iter().any(|p| self.occurs_check(var, p)) || self.occurs_check(var, ret)
            }
            Type::Signal(inner) => self.occurs_check(var, inner),
            Type::Range { base, .. } => self.occurs_check(var, base),
            Type::Union(types) => types.iter().any(|t| self.occurs_check(var, t)),
            _ => false,
        }
    }

    /// Infer the type of a program.
    pub fn infer_program(&mut self, program: &Program) -> Result<Type, Vec<TypeError>> {
        let mut last_type = Type::Unit;

        for item in &program.items {
            match self.infer_item(&item.node) {
                Ok(ty) => last_type = ty,
                Err(e) => self.errors.push(e),
            }
        }

        if self.errors.is_empty() {
            Ok(last_type)
        } else {
            Err(std::mem::take(&mut self.errors))
        }
    }

    /// Infer the type of an item.
    pub fn infer_item(&mut self, item: &Item) -> Result<Type, TypeError> {
        match item {
            Item::Const(decl) => {
                let ty = self.infer_expr(&decl.value.node)?;
                self.env
                    .bind(decl.name.node.clone(), TypeScheme::mono(ty.clone()));
                Ok(ty)
            }
            Item::Let(decl) => {
                let ty = self.infer_expr(&decl.value.node)?;
                if let Some(ann) = &decl.ty {
                    let ann_ty = self.type_expr_to_type(&ann.node);
                    self.unify(&ty, &ann_ty)?;
                }
                let generalized = self.env.generalize(&self.apply(&ty));
                self.env.bind(decl.name.node.clone(), generalized);
                Ok(self.apply(&ty))
            }
            Item::Var(decl) => {
                let ty = self.infer_expr(&decl.value.node)?;
                if let Some(ann) = &decl.ty {
                    let ann_ty = self.type_expr_to_type(&ann.node);
                    self.unify(&ty, &ann_ty)?;
                }
                self.env
                    .bind(decl.name.node.clone(), TypeScheme::mono(self.apply(&ty)));
                Ok(self.apply(&ty))
            }
            Item::Ctx(decl) => {
                let ty = self.infer_expr(&decl.value.node)?;
                self.env
                    .bind(decl.name.node.clone(), TypeScheme::mono(ty.clone()));
                Ok(ty)
            }
            Item::Fn(decl) => self.infer_fn_decl(decl),
            Item::Synth(decl) => {
                self.env
                    .bind(decl.name.node.clone(), TypeScheme::mono(Type::Instrument));
                Ok(Type::Instrument)
            }
            Item::Instrument(decl) => {
                self.env
                    .bind(decl.name.node.clone(), TypeScheme::mono(Type::Instrument));
                Ok(Type::Instrument)
            }
            Item::Effect(decl) => {
                self.env
                    .bind(decl.name.node.clone(), TypeScheme::mono(Type::Effect));
                Ok(Type::Effect)
            }
            Item::Pattern(decl) => {
                self.env
                    .bind(decl.name.node.clone(), TypeScheme::mono(Type::Pattern));
                Ok(Type::Pattern)
            }
            Item::Drums(decl) => {
                self.env
                    .bind(decl.name.node.clone(), TypeScheme::mono(Type::Pattern));
                Ok(Type::Pattern)
            }
            Item::Track(decl) => {
                self.env
                    .bind(decl.name.node.clone(), TypeScheme::mono(Type::Track));
                Ok(Type::Track)
            }
            Item::Section(decl) => {
                self.env
                    .bind(decl.name.node.clone(), TypeScheme::mono(Type::Section));
                Ok(Type::Section)
            }
            Item::Song(decl) => {
                self.env
                    .bind(decl.name.node.clone(), TypeScheme::mono(Type::Song));
                Ok(Type::Song)
            }
            Item::Piece(decl) => {
                let ty = self.infer_expr(&decl.body.node)?;
                self.env
                    .bind(decl.name.node.clone(), TypeScheme::mono(ty.clone()));
                Ok(ty)
            }
            Item::Audio(decl) => {
                let ty = self.infer_expr(&decl.value.node)?;
                self.env
                    .bind(decl.name.node.clone(), TypeScheme::mono(ty.clone()));
                Ok(ty)
            }
            Item::Sample(decl) => {
                self.env
                    .bind(decl.name.node.clone(), TypeScheme::mono(Type::signal(Type::Float)));
                Ok(Type::signal(Type::Float))
            }
            Item::Type(decl) => {
                let ty = self.type_expr_to_type(&decl.value.node);
                self.env
                    .bind(decl.name.node.clone(), TypeScheme::mono(ty.clone()));
                Ok(ty)
            }
            Item::Import(_) | Item::Export(_) => Ok(Type::Unit),
            Item::Duck(_) | Item::Bus(_) | Item::Master(_) => Ok(Type::Unit),
            Item::Group(_) | Item::Marker(_) | Item::SectionRange(_) | Item::Change(_) => Ok(Type::Unit),
            Item::Expr(expr) => self.infer_expr(&expr.node),
            Item::Assign(stmt) => self.infer_expr(&stmt.value.node),
            Item::Error => Ok(Type::Error),
        }
    }

    fn infer_fn_decl(&mut self, decl: &ast::FnDecl) -> Result<Type, TypeError> {
        let mut param_types = Vec::new();
        let mut env = TypeEnv::with_parent(self.env.clone());

        for param in &decl.params {
            let ty = if let Some(ann) = &param.ty {
                self.type_expr_to_type(&ann.node)
            } else {
                self.fresh_var()
            };
            param_types.push(ty.clone());
            env.bind(param.name.node.clone(), TypeScheme::mono(ty));
        }

        let old_env = std::mem::replace(&mut self.env, env);
        let body_ty = self.infer_expr(&decl.body.node)?;
        self.env = old_env;

        let ret_ty = if let Some(ann) = &decl.return_ty {
            let ann_ty = self.type_expr_to_type(&ann.node);
            self.unify(&body_ty, &ann_ty)?;
            ann_ty
        } else {
            body_ty
        };

        let fn_ty = Type::function(param_types, self.apply(&ret_ty));
        let generalized = self.env.generalize(&fn_ty);
        self.env.bind(decl.name.node.clone(), generalized);

        Ok(fn_ty)
    }

    /// Infer the type of an expression.
    pub fn infer_expr(&mut self, expr: &Expr) -> Result<Type, TypeError> {
        match expr {
            // Literals
            Expr::Integer(_) => Ok(Type::Int),
            Expr::Float(_) => Ok(Type::Float),
            Expr::String(_) => Ok(Type::String),
            Expr::Bool(_) => Ok(Type::Bool),
            Expr::None => Ok(Type::Any),
            Expr::Cast { ty, .. } => match ty.as_str() {
                "float" => Ok(Type::Float),
                "int" => Ok(Type::Int),
                "string" => Ok(Type::String),
                "bool" => Ok(Type::Bool),
                _ => Ok(Type::Any),
            },
            Expr::Pitch { .. } => Ok(Type::Pitch),
            Expr::Frequency { .. } => Ok(Type::Frequency),
            Expr::Duration { .. } => Ok(Type::Duration),
            Expr::Decibel(_) => Ok(Type::Decibel),
            Expr::Octaves(_) | Expr::Percent(_) => Ok(Type::Float),
            Expr::Ratio { .. } | Expr::AdditiveRatio { .. } => Ok(Type::Ratio),
            Expr::Time { .. } => Ok(Type::Time),
            Expr::Key { .. } => Ok(Type::Key),

            // Identifiers
            Expr::Ident(name) => {
                if let Some(scheme) = self.env.lookup(name) {
                    Ok(scheme.instantiate())
                } else {
                    Err(TypeError::new(format!("undefined variable: {}", name)))
                }
            }

            // @ and ~ references resolve to their bound types
            Expr::AtRef(name) | Expr::ModRef(name) => {
                if let Some(scheme) = self.env.lookup(name) {
                    Ok(scheme.instantiate())
                } else {
                    // In instrument context, these are implicitly available
                    Ok(Type::Any)
                }
            }

            // Compound
            Expr::Array(elems) => {
                if elems.is_empty() {
                    Ok(Type::array(self.fresh_var()))
                } else {
                    let elem_ty = self.infer_expr(&elems[0].node)?;
                    for elem in elems.iter().skip(1) {
                        let ty = self.infer_expr(&elem.node)?;
                        self.unify(&elem_ty, &ty)?;
                    }
                    Ok(Type::array(self.apply(&elem_ty)))
                }
            }

            Expr::Tuple(elems) => {
                let types: Result<Vec<_>, _> =
                    elems.iter().map(|e| self.infer_expr(&e.node)).collect();
                Ok(Type::Tuple(types?))
            }

            Expr::Object(fields) => {
                let mut field_types = HashMap::new();
                for (name, value) in fields {
                    let ty = self.infer_expr(&value.node)?;
                    field_types.insert(name.node.clone(), ty);
                }
                Ok(Type::Object(field_types))
            }

            // Operations
            Expr::Binary { op, left, right } => self.infer_binary(*op, left, right),
            Expr::Unary { op, operand } => self.infer_unary(*op, operand),

            Expr::Call { callee, args } => {
                let callee_ty = self.infer_expr(&callee.node)?;
                let arg_types: Result<Vec<_>, _> =
                    args.iter().map(|a| self.infer_expr(&a.value.node)).collect();
                let arg_types = arg_types?;

                let ret_ty = self.fresh_var();
                let expected_fn_ty = Type::function(arg_types, ret_ty.clone());
                self.unify(&callee_ty, &expected_fn_ty)?;

                Ok(self.apply(&ret_ty))
            }

            Expr::MethodCall {
                receiver,
                method,
                args,
            } => {
                let _receiver_ty = self.infer_expr(&receiver.node)?;
                let _arg_types: Result<Vec<_>, _> =
                    args.iter().map(|a| self.infer_expr(&a.value.node)).collect();

                // Method resolution depends on receiver type
                // For now, return a fresh type variable
                if let Some(scheme) = self.env.lookup(&method.node) {
                    Ok(scheme.instantiate())
                } else {
                    Ok(self.fresh_var())
                }
            }

            Expr::Member { object, field } => {
                let obj_ty = self.infer_expr(&object.node)?;
                match self.apply(&obj_ty) {
                    Type::Object(fields) => {
                        if let Some(ty) = fields.get(&field.node) {
                            Ok(ty.clone())
                        } else {
                            Err(TypeError::new(format!(
                                "object has no field '{}'",
                                field.node
                            )))
                        }
                    }
                    Type::Any => Ok(Type::Any),
                    _ => Ok(self.fresh_var()),
                }
            }

            Expr::Index { object, index } => {
                let obj_ty = self.infer_expr(&object.node)?;
                let idx_ty = self.infer_expr(&index.node)?;
                self.unify(&idx_ty, &Type::Int)?;

                match self.apply(&obj_ty) {
                    Type::Array(elem) => Ok(*elem),
                    Type::String => Ok(Type::String),
                    Type::Any => Ok(Type::Any),
                    _ => Err(TypeError::new(format!("cannot index type {}", obj_ty))),
                }
            }

            // Control flow
            Expr::If {
                condition,
                then_branch,
                else_branch,
            } => {
                let cond_ty = self.infer_expr(&condition.node)?;
                self.unify(&cond_ty, &Type::Bool)?;

                let then_ty = self.infer_expr(&then_branch.node)?;

                if let Some(else_expr) = else_branch {
                    let else_ty = self.infer_expr(&else_expr.node)?;
                    self.unify(&then_ty, &else_ty)?;
                    Ok(self.apply(&then_ty))
                } else {
                    Ok(Type::Unit)
                }
            }

            Expr::Match { scrutinee, arms } => {
                let scrut_ty = self.infer_expr(&scrutinee.node)?;
                let result_ty = self.fresh_var();

                for arm in arms {
                    // Pattern matching adds bindings
                    let _pattern_ty = self.infer_pattern(&arm.pattern.node, &scrut_ty)?;
                    if let Some(guard) = &arm.guard {
                        let guard_ty = self.infer_expr(&guard.node)?;
                        self.unify(&guard_ty, &Type::Bool)?;
                    }
                    let body_ty = self.infer_expr(&arm.body.node)?;
                    self.unify(&result_ty, &body_ty)?;
                }

                Ok(self.apply(&result_ty))
            }

            Expr::For {
                binding,
                iterable,
                body,
            } => {
                let iter_ty = self.infer_expr(&iterable.node)?;
                let elem_ty = match self.apply(&iter_ty) {
                    Type::Array(elem) => *elem,
                    Type::Range { base, .. } => *base,
                    _ => self.fresh_var(),
                };

                let mut env = TypeEnv::with_parent(self.env.clone());
                env.bind(binding.node.clone(), TypeScheme::mono(elem_ty));
                let old_env = std::mem::replace(&mut self.env, env);
                let _body_ty = self.infer_expr(&body.node)?;
                self.env = old_env;

                Ok(Type::Unit)
            }

            Expr::While { condition, body } => {
                let cond_ty = self.infer_expr(&condition.node)?;
                self.unify(&cond_ty, &Type::Bool)?;
                let _body_ty = self.infer_expr(&body.node)?;
                Ok(Type::Unit)
            }

            Expr::Lambda { params, body } => {
                let mut param_types = Vec::new();
                let mut env = TypeEnv::with_parent(self.env.clone());

                for param in params {
                    let ty = if let Some(ann) = &param.ty {
                        self.type_expr_to_type(&ann.node)
                    } else {
                        self.fresh_var()
                    };
                    param_types.push(ty.clone());
                    env.bind(param.name.node.clone(), TypeScheme::mono(ty));
                }

                let old_env = std::mem::replace(&mut self.env, env);
                let body_ty = self.infer_expr(&body.node)?;
                self.env = old_env;

                Ok(Type::function(param_types, self.apply(&body_ty)))
            }

            Expr::Block { statements, result } => {
                let env = TypeEnv::with_parent(self.env.clone());
                let old_env = std::mem::replace(&mut self.env, env);

                for stmt in statements {
                    self.infer_item(&stmt.node)?;
                }

                let result_ty = if let Some(expr) = result {
                    self.infer_expr(&expr.node)?
                } else {
                    Type::Unit
                };

                self.env = old_env;
                Ok(result_ty)
            }

            // Music-specific
            Expr::Kit { pads } => {
                for (pitch, pad) in pads {
                    self.infer_expr(&pitch.node)?;
                    self.infer_expr(&pad.node)?;
                }
                Ok(Type::Any)
            }
            Expr::Line { points } => {
                for (time, value) in points {
                    let time_ty = self.infer_expr(&time.node)?;
                    let value_ty = self.infer_expr(&value.node)?;
                    // Time should be Duration or numeric
                    if !matches!(
                        self.apply(&time_ty),
                        Type::Duration | Type::Int | Type::Float | Type::Any
                    ) {
                        return Err(TypeError::new("line point time must be a duration"));
                    }
                    // Value should be numeric
                    if !self.apply(&value_ty).is_numeric() && !self.apply(&value_ty).is_any() {
                        return Err(TypeError::new("line point value must be numeric"));
                    }
                }
                Ok(Type::signal(Type::Float))
            }

            Expr::Curve { easing, points } => {
                let _easing_ty = self.infer_expr(&easing.node)?;
                for (time, value) in points {
                    let _time_ty = self.infer_expr(&time.node)?;
                    let _value_ty = self.infer_expr(&value.node)?;
                }
                Ok(Type::signal(Type::Float))
            }

            Expr::Range { start, end, .. } => {
                let start_ty = self.infer_expr(&start.node)?;
                let end_ty = self.infer_expr(&end.node)?;
                self.unify(&start_ty, &end_ty)?;
                Ok(Type::Range {
                    base: Box::new(self.apply(&start_ty)),
                    min: 0.0, // Actual values determined at runtime
                    max: 0.0,
                })
            }

            Expr::With { base, overrides } => {
                let base_ty = self.infer_expr(&base.node)?;
                for (_, value) in overrides {
                    let _value_ty = self.infer_expr(&value.node)?;
                }
                Ok(base_ty)
            }

            Expr::At { expr, time } => {
                let expr_ty = self.infer_expr(&expr.node)?;
                let time_ty = self.infer_expr(&time.node)?;
                // Time should be Duration or timing value
                if !matches!(
                    self.apply(&time_ty),
                    Type::Duration | Type::Time | Type::Any | Type::Var(_)
                ) {
                    return Err(TypeError::new("at timing must be a duration or time"));
                }
                Ok(expr_ty)
            }

            Expr::DurationSuffix { expr, duration } => {
                let expr_ty = self.infer_expr(&expr.node)?;
                let dur_ty = self.infer_expr(&duration.node)?;
                self.unify(&dur_ty, &Type::Duration)?;
                Ok(expr_ty)
            }

            Expr::Paren(inner) => self.infer_expr(&inner.node),

            Expr::Return(value) => {
                if let Some(v) = value { self.infer_expr(&v.node)?; }
                Ok(Type::Any)
            }
            Expr::Break | Expr::Continue => Ok(Type::Any),

            Expr::Error => Ok(Type::Error),
        }
    }

    fn infer_binary(
        &mut self,
        op: BinaryOp,
        left: &Spanned<Expr>,
        right: &Spanned<Expr>,
    ) -> Result<Type, TypeError> {
        let left_ty = self.infer_expr(&left.node)?;
        let right_ty = self.infer_expr(&right.node)?;

        match op {
            // Arithmetic
            BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul | BinaryOp::Div | BinaryOp::Mod => {
                // Special handling for musical type arithmetic
                let result = super::musical::arithmetic_result(&left_ty, &right_ty, op);
                if result != Type::Error {
                    return Ok(result);
                }

                // Fallback to numeric unification
                self.unify(&left_ty, &right_ty)?;
                let unified = self.apply(&left_ty);
                if unified.is_numeric() || unified.is_any() || unified.is_var() {
                    Ok(unified)
                } else {
                    Err(TypeError::new(format!(
                        "cannot apply {:?} to {} and {}",
                        op, left_ty, right_ty
                    )))
                }
            }

            BinaryOp::Pow => {
                self.unify(&left_ty, &Type::Float)?;
                self.unify(&right_ty, &Type::Float)?;
                Ok(Type::Float)
            }

            // Comparison
            BinaryOp::Eq | BinaryOp::Ne => {
                self.unify(&left_ty, &right_ty)?;
                Ok(Type::Bool)
            }

            BinaryOp::Lt | BinaryOp::Le | BinaryOp::Gt | BinaryOp::Ge => {
                self.unify(&left_ty, &right_ty)?;
                let unified = self.apply(&left_ty);
                if unified.is_numeric()
                    || matches!(unified, Type::String | Type::Pitch | Type::Any)
                    || unified.is_var()
                {
                    Ok(Type::Bool)
                } else {
                    Err(TypeError::new(format!("cannot compare {}", unified)))
                }
            }

            // Logical
            BinaryOp::And | BinaryOp::Or => {
                self.unify(&left_ty, &Type::Bool)?;
                self.unify(&right_ty, &Type::Bool)?;
                Ok(Type::Bool)
            }

            BinaryOp::NullCoalesce => {
                self.unify(&left_ty, &right_ty)?;
                Ok(self.apply(&left_ty))
            }

            // Signal flow
            BinaryOp::Arrow => {
                // signal -> effect/processor
                if left_ty.is_signal_related() || right_ty.is_signal_related() {
                    Ok(Type::signal(Type::Float))
                } else {
                    Ok(Type::signal(Type::Float))
                }
            }

            BinaryOp::Sequence => {
                // >> for patterns or sections
                self.unify(&left_ty, &right_ty)?;
                Ok(self.apply(&left_ty))
            }

            BinaryOp::Pipe => {
                // |> pipe transform
                Ok(right_ty)
            }

            BinaryOp::Range | BinaryOp::RangeInclusive => {
                self.unify(&left_ty, &right_ty)?;
                Ok(Type::Range {
                    base: Box::new(self.apply(&left_ty)),
                    min: 0.0,
                    max: 0.0,
                })
            }

            // A value with modulators: `800hz ~ lfo(1/4) * 2oct`.
            BinaryOp::Modulate => Ok(Type::Any),

            BinaryOp::At => {
                // Frequency qualification: value @ frequency
                // E.g., +1db @ 60hz creates a frequency-qualified dB value
                Ok(Type::FreqQualified)
            }
        }
    }

    fn infer_unary(&mut self, op: UnaryOp, operand: &Spanned<Expr>) -> Result<Type, TypeError> {
        let operand_ty = self.infer_expr(&operand.node)?;

        match op {
            UnaryOp::Neg => {
                if operand_ty.is_numeric() || operand_ty.is_any() || operand_ty.is_var() {
                    Ok(operand_ty)
                } else {
                    Err(TypeError::new(format!("cannot negate {}", operand_ty)))
                }
            }
            UnaryOp::Not => {
                self.unify(&operand_ty, &Type::Bool)?;
                Ok(Type::Bool)
            }
            UnaryOp::AtRef | UnaryOp::ModRef => Ok(operand_ty),
        }
    }

    fn infer_pattern(&mut self, pattern: &ast::Pattern, expected: &Type) -> Result<Type, TypeError> {
        match pattern {
            ast::Pattern::Wildcard => Ok(expected.clone()),
            ast::Pattern::Ident(name) => {
                self.env
                    .bind(name.clone(), TypeScheme::mono(expected.clone()));
                Ok(expected.clone())
            }
            ast::Pattern::Literal(expr) => {
                let ty = self.infer_expr(expr)?;
                self.unify(&ty, expected)?;
                Ok(ty)
            }
            ast::Pattern::Tuple(patterns) => {
                if let Type::Tuple(types) = expected {
                    if patterns.len() != types.len() {
                        return Err(TypeError::new("tuple pattern length mismatch"));
                    }
                    for (p, t) in patterns.iter().zip(types.iter()) {
                        self.infer_pattern(&p.node, t)?;
                    }
                    Ok(expected.clone())
                } else {
                    Err(TypeError::new("expected tuple type for tuple pattern"))
                }
            }
            ast::Pattern::Array(patterns) => {
                if let Type::Array(elem) = expected {
                    for p in patterns {
                        self.infer_pattern(&p.node, elem)?;
                    }
                    Ok(expected.clone())
                } else {
                    Err(TypeError::new("expected array type for array pattern"))
                }
            }
            ast::Pattern::Constructor { name, args } => {
                // Constructor pattern - look up the constructor type
                if let Some(scheme) = self.env.lookup(&name.node) {
                    let ctor_ty = scheme.instantiate();
                    if let Type::Function { params, ret } = ctor_ty {
                        self.unify(&ret, expected)?;
                        if args.len() != params.len() {
                            return Err(TypeError::new("constructor argument count mismatch"));
                        }
                        for (p, t) in args.iter().zip(params.iter()) {
                            self.infer_pattern(&p.node, t)?;
                        }
                        Ok(expected.clone())
                    } else {
                        Err(TypeError::new(format!("{} is not a constructor", name.node)))
                    }
                } else {
                    Err(TypeError::new(format!("unknown constructor: {}", name.node)))
                }
            }
            ast::Pattern::Or(patterns) => {
                // All alternatives must typecheck against the expected type.
                for p in patterns {
                    self.infer_pattern(&p.node, expected)?;
                }
                Ok(expected.clone())
            }
        }
    }

    /// Convert a type expression AST node to a Type.
    fn type_expr_to_type(&mut self, type_expr: &ast::TypeExpr) -> Type {
        match type_expr {
            ast::TypeExpr::Named { name, args } => {
                let base = match name.node.as_str() {
                    "int" => Type::Int,
                    "float" => Type::Float,
                    "bool" => Type::Bool,
                    "string" => Type::String,
                    "Pitch" => Type::Pitch,
                    "Duration" => Type::Duration,
                    "Time" => Type::Time,
                    "Frequency" => Type::Frequency,
                    "Decibel" => Type::Decibel,
                    "Ratio" => Type::Ratio,
                    "Key" => Type::Key,
                    "Signal" => {
                        let inner = if args.is_empty() {
                            Type::Float
                        } else {
                            self.type_expr_to_type(&args[0].node)
                        };
                        return Type::Signal(Box::new(inner));
                    }
                    "Instrument" => Type::Instrument,
                    "Effect" => Type::Effect,
                    "Pattern" => Type::Pattern,
                    "Track" => Type::Track,
                    "Section" => Type::Section,
                    "Song" => Type::Song,
                    "any" => Type::Any,
                    _ => {
                        if let Some(scheme) = self.env.lookup(&name.node) {
                            return scheme.instantiate();
                        }
                        Type::Any
                    }
                };

                if !args.is_empty() && !matches!(base, Type::Signal(_)) {
                    // Generic type application
                    Type::Any
                } else {
                    base
                }
            }

            ast::TypeExpr::Function { params, ret } => {
                let param_types: Vec<_> =
                    params.iter().map(|p| self.type_expr_to_type(&p.node)).collect();
                let ret_type = self.type_expr_to_type(&ret.node);
                Type::Function {
                    params: param_types,
                    ret: Box::new(ret_type),
                }
            }

            ast::TypeExpr::Tuple(elems) => {
                Type::Tuple(elems.iter().map(|e| self.type_expr_to_type(&e.node)).collect())
            }

            ast::TypeExpr::Array(elem) => Type::Array(Box::new(self.type_expr_to_type(&elem.node))),

            ast::TypeExpr::Union(variants) => {
                Type::Union(variants.iter().map(|v| self.type_expr_to_type(&v.node)).collect())
            }

            ast::TypeExpr::Range { .. } => {
                // Range constraints are handled during checking
                Type::Float
            }

            ast::TypeExpr::Literal(_s) => {
                // String literal types (for union enums)
                Type::Union(vec![Type::String]) // Simplified
            }
        }
    }
}

impl Default for InferCtx {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_unify_same() {
        let mut ctx = InferCtx::new();
        assert!(ctx.unify(&Type::Int, &Type::Int).is_ok());
    }

    #[test]
    fn test_unify_any() {
        let mut ctx = InferCtx::new();
        assert!(ctx.unify(&Type::Any, &Type::Int).is_ok());
        assert!(ctx.unify(&Type::Float, &Type::Any).is_ok());
    }

    #[test]
    fn test_unify_var() {
        let mut ctx = InferCtx::new();
        let var = ctx.fresh_var();
        assert!(ctx.unify(&var, &Type::Int).is_ok());
        assert_eq!(ctx.apply(&var), Type::Int);
    }

    #[test]
    fn test_unify_array() {
        let mut ctx = InferCtx::new();
        assert!(ctx
            .unify(&Type::array(Type::Int), &Type::array(Type::Int))
            .is_ok());
    }

    #[test]
    fn test_unify_function() {
        let mut ctx = InferCtx::new();
        let f1 = Type::function(vec![Type::Int], Type::Bool);
        let f2 = Type::function(vec![Type::Int], Type::Bool);
        assert!(ctx.unify(&f1, &f2).is_ok());
    }

    #[test]
    fn test_unify_failure() {
        let mut ctx = InferCtx::new();
        assert!(ctx.unify(&Type::Int, &Type::String).is_err());
    }

    #[test]
    fn test_numeric_coercion() {
        let mut ctx = InferCtx::new();
        assert!(ctx.unify(&Type::Int, &Type::Float).is_ok());
    }
}

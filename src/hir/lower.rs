//! AST to HIR lowering for Lovelace.
//!
//! Transforms the AST into HIR by:
//! - Resolving names
//! - Desugaring constructs
//! - Building the definition table

use std::collections::HashMap;
use std::path::PathBuf;

use super::resolve::{ResolveCtx, ResolveError, ScopeKind};
use super::*;
use crate::lexer::{Accidental, DurationUnit, NoteName, Span};
use crate::module::ModuleLoader;
use crate::parser::ast::{self, Program, Spanned};
use crate::types::Type;

/// Lowering context.
pub struct LowerCtx {
    resolve: ResolveCtx,
    defs: HashMap<DefId, HirDef>,
    module_loader: Option<ModuleLoader>,
    /// Child module items accumulated during import resolution, to be spliced into the parent.
    pending_child_items: Vec<HirItem>,
    /// Top-level names whose item can never be called: sections, tracks,
    /// songs, patterns and the like. A call to such a name that is also a
    /// built-in function calls the built-in, so a section named `chorus`
    /// leaves `chorus(...)` the effect.
    uncallable_names: std::collections::HashSet<String>,
}

impl LowerCtx {
    pub fn new() -> Self {
        Self {
            resolve: ResolveCtx::new(),
            defs: HashMap::new(),
            module_loader: None,
            pending_child_items: Vec::new(),
            uncallable_names: std::collections::HashSet::new(),
        }
    }

    /// Create a new lowering context with a module loader for import resolution.
    pub fn with_module_loader(base_path: PathBuf) -> Self {
        Self {
            resolve: ResolveCtx::new(),
            defs: HashMap::new(),
            module_loader: Some(ModuleLoader::new(base_path)),
            pending_child_items: Vec::new(),
            uncallable_names: std::collections::HashSet::new(),
        }
    }

    /// Lower a program to HIR.
    pub fn lower_program(&mut self, program: &Program) -> Result<HirProgram, Vec<ResolveError>> {
        let mut hir = HirProgram::new();

        // First pass: collect all top-level definitions
        for item in &program.items {
            if let Some(name) = Self::item_name(&item.node) {
                if matches!(
                    item.node,
                    ast::Item::Pattern(_)
                        | ast::Item::Drums(_)
                        | ast::Item::Track(_)
                        | ast::Item::Section(_)
                        | ast::Item::Song(_)
                        | ast::Item::Piece(_)
                        | ast::Item::Bus(_)
                ) {
                    self.uncallable_names.insert(name.clone());
                }
                let id = self.resolve.define(&name);
                // Pre-register the definition
                self.defs.insert(
                    id,
                    HirDef {
                        id,
                        name: name.clone(),
                        kind: DefKind::Const(HirNode::untyped(HirExpr::Error, item.span)),
                        span: item.span,
                        ty: Type::Any,
                    },
                );
            }
        }

        // Second pass: lower all items
        for item in &program.items {
            match self.lower_item(&item.node, item.span) {
                Ok(hir_item) => {
                    // Drain any child items accumulated during import resolution.
                    // These appear before the import item so child defs compile first.
                    if !self.pending_child_items.is_empty() {
                        hir.items.extend(std::mem::take(&mut self.pending_child_items));
                    }
                    hir.items.push(hir_item);
                }
                Err(e) => self.resolve.errors.push(e),
            }
        }

        // Collect definitions
        hir.defs = std::mem::take(&mut self.defs);

        if self.resolve.errors.is_empty() {
            Ok(hir)
        } else {
            Err(std::mem::take(&mut self.resolve.errors))
        }
    }

    fn item_name(item: &ast::Item) -> Option<String> {
        match item {
            ast::Item::Const(d) => Some(d.name.node.clone()),
            ast::Item::Let(d) => Some(d.name.node.clone()),
            ast::Item::Var(d) => Some(d.name.node.clone()),
            ast::Item::Ctx(d) => Some(d.name.node.clone()),
            ast::Item::Fn(d) => Some(d.name.node.clone()),
            ast::Item::Synth(d) => Some(d.name.node.clone()),
            ast::Item::Instrument(d) => Some(d.name.node.clone()),
            ast::Item::Effect(d) => Some(d.name.node.clone()),
            ast::Item::Pattern(d) => Some(d.name.node.clone()),
            ast::Item::Drums(d) => Some(d.name.node.clone()),
            ast::Item::Track(d) => Some(d.name.node.clone()),
            ast::Item::Section(d) => Some(d.name.node.clone()),
            ast::Item::Song(d) => Some(d.name.node.clone()),
            ast::Item::Piece(d) => Some(d.name.node.clone()),
            ast::Item::Audio(d) => Some(d.name.node.clone()),
            ast::Item::Sample(d) => Some(d.name.node.clone()),
            ast::Item::Type(d) => Some(d.name.node.clone()),
            ast::Item::Bus(d) => Some(d.name.node.clone()),
            _ => None,
        }
    }

    fn lower_item(&mut self, item: &ast::Item, span: Span) -> Result<HirItem, ResolveError> {
        match item {
            ast::Item::Const(decl) => {
                let id = self.resolve.lookup(&decl.name.node).unwrap();
                let value = self.lower_expr(&decl.value)?;
                self.defs.get_mut(&id).unwrap().kind = DefKind::Const(value);
                Ok(HirItem::Def(id))
            }

            ast::Item::Let(decl) => {
                let id = self.resolve.lookup(&decl.name.node).unwrap();
                // Temporarily remove the def from `self.defs` while lowering the
                // RHS so that the binding's own name is not visible during its
                // initializer.  Without this, `let avg = stats.avg()` would see
                // `avg` in defs (from the first pass) and try to call it as a
                // user-defined function instead of falling through to property access.
                let placeholder = self.defs.remove(&id);
                let value = self.lower_expr(&decl.value)?;
                let mut def = placeholder.unwrap_or_else(|| HirDef {
                    id,
                    name: decl.name.node.clone(),
                    kind: DefKind::Let { mutable: false, value: HirNode::new(HirExpr::Int(0), decl.name.span, Type::Any) },
                    span: decl.name.span,
                    ty: Type::Any,
                });
                def.kind = DefKind::Let { mutable: false, value };
                self.defs.insert(id, def);
                Ok(HirItem::Def(id))
            }

            ast::Item::Var(decl) => {
                let id = self.resolve.lookup(&decl.name.node).unwrap();
                // Same as Let: hide the binding from its own initializer.
                let placeholder = self.defs.remove(&id);
                let value = self.lower_expr(&decl.value)?;
                let mut def = placeholder.unwrap_or_else(|| HirDef {
                    id,
                    name: decl.name.node.clone(),
                    kind: DefKind::Let { mutable: true, value: HirNode::new(HirExpr::Int(0), decl.name.span, Type::Any) },
                    span: decl.name.span,
                    ty: Type::Any,
                });
                def.kind = DefKind::Let { mutable: true, value };
                self.defs.insert(id, def);
                Ok(HirItem::Def(id))
            }

            ast::Item::Ctx(decl) => {
                let id = self.resolve.lookup(&decl.name.node).unwrap();
                let value = self.lower_expr(&decl.value)?;
                let transition = if let Some(t) = &decl.transition {
                    Some(CtxTransition {
                        target: self.lower_expr(&t.target)?,
                        duration: self.lower_expr(&t.duration)?,
                        easing: t.easing.as_ref().map(|e| self.lower_expr(e)).transpose()?,
                    })
                } else {
                    None
                };
                self.defs.get_mut(&id).unwrap().kind = DefKind::Ctx { value, transition };
                Ok(HirItem::Def(id))
            }

            ast::Item::Fn(decl) => {
                let id = self.resolve.lookup(&decl.name.node).unwrap();
                self.resolve.enter_scope(ScopeKind::Function);

                let params = self.lower_params(&decl.params)?;
                let body = self.lower_expr(&decl.body)?;

                self.resolve.exit_scope();

                self.defs.get_mut(&id).unwrap().kind = DefKind::Function(HirFunction {
                    params,
                    body,
                    captures: vec![],
                });
                Ok(HirItem::Def(id))
            }

            ast::Item::Synth(decl) => {
                let id = self.resolve.lookup(&decl.name.node).unwrap();
                let mut graph = self.lower_synth_body(&decl.body)?;
                inline_chain_bindings(&mut graph)?;
                // Extract metadata from the synth's output expression
                let metadata = extract_synth_metadata(&graph.output.node, &graph.nodes);
                check_synth_chain(&decl.name.node, &graph, &std::collections::HashMap::new()).map_err(|e| match e.span {
                    Some(_) => e,
                    None => e.with_span(decl.name.span),
                })?;
                self.defs.get_mut(&id).unwrap().kind = DefKind::Synth(HirSynth { graph, metadata });
                self.defs.get_mut(&id).unwrap().ty = Type::Instrument;
                Ok(HirItem::Def(id))
            }

            ast::Item::Instrument(decl) => {
                let id = self.resolve.lookup(&decl.name.node).unwrap();
                self.resolve.enter_scope(ScopeKind::Instrument);

                // Register special instrument bindings
                let mut per_note_defs = std::collections::HashMap::new();
                for name in PER_NOTE_INPUTS {
                    per_note_defs.insert(self.resolve.define(&format!("@{name}")), name.to_string());
                }
                self.resolve.define("@duration");

                let params = self.lower_instrument_params(&decl.params)?;
                let mut graph = self.lower_instrument_body(&decl.body)?;
                inline_chain_bindings(&mut graph)?;
                let macros = self.lower_macros(&decl.body.macros)?;
                // An instrument plays as a synth, so its chain follows the
                // same per-note rule.
                check_synth_chain(&decl.name.node, &graph, &per_note_defs).map_err(|e| match e.span {
                    Some(_) => e,
                    None => e.with_span(decl.name.span),
                })?;

                self.resolve.exit_scope();

                self.defs.get_mut(&id).unwrap().kind = DefKind::Instrument(HirInstrument {
                    params,
                    graph,
                    macros,
                });
                self.defs.get_mut(&id).unwrap().ty = Type::Instrument;
                Ok(HirItem::Def(id))
            }

            ast::Item::Effect(decl) => {
                let id = self.resolve.lookup(&decl.name.node).unwrap();
                self.resolve.enter_scope(ScopeKind::Function);

                let params = self.lower_params(&decl.params)?;
                let body = match &decl.body {
                    ast::EffectBody::Chain(expr) => HirEffectBody::Chain(self.lower_expr(expr)?),
                    ast::EffectBody::Function { param, body } => {
                        self.resolve.define(&param.node);
                        HirEffectBody::Function {
                            input_name: param.node.clone(),
                            body: self.lower_expr(body)?,
                        }
                    }
                };

                self.resolve.exit_scope();

                self.defs.get_mut(&id).unwrap().kind = DefKind::Effect(HirEffect { params, body });
                self.defs.get_mut(&id).unwrap().ty = Type::Effect;
                Ok(HirItem::Def(id))
            }

            ast::Item::Pattern(decl) => {
                let id = self.lookup_decl_id(&decl.name.node, span).unwrap();
                self.resolve.enter_scope(ScopeKind::Pattern);

                let elements = decl
                    .body
                    .iter()
                    .map(|e| self.lower_pattern_element(e))
                    .collect::<Result<Vec<_>, _>>()?;

                self.resolve.exit_scope();

                self.defs.get_mut(&id).unwrap().kind = DefKind::Pattern(HirPattern { elements });
                self.defs.get_mut(&id).unwrap().ty = Type::Pattern;
                Ok(HirItem::Def(id))
            }

            ast::Item::Drums(decl) => {
                let id = self.lookup_decl_id(&decl.name.node, span).unwrap();
                // Drums are lowered to patterns
                let elements = self.lower_drum_lines(&decl.lines, decl.grid.as_ref())?;
                self.defs.get_mut(&id).unwrap().kind = DefKind::Pattern(HirPattern { elements });
                self.defs.get_mut(&id).unwrap().ty = Type::Pattern;
                Ok(HirItem::Def(id))
            }

            ast::Item::Track(decl) => {
                let id = self.lookup_decl_id(&decl.name.node, span).unwrap();
                let pattern = match (&decl.body.clips, &decl.body.pattern.node) {
                    (Some(clips), _) => self.lower_clips(clips, decl.body.pattern.span)?,
                    // In `track x { Synth plays x }`, prefer the Pattern/Drums definition
                    // named `x` over the Track definition named `x`.
                    (None, ast::Expr::Ident(name)) => {
                        if let Some(pattern_id) = self.find_pattern_def_id(name) {
                            HirNode::new(HirExpr::Var(pattern_id), decl.body.pattern.span, Type::Pattern)
                        } else {
                            self.lower_expr(&decl.body.pattern)?
                        }
                    }
                    (None, _) => self.lower_expr(&decl.body.pattern)?,
                };
                // `delay: 0.25beats` moves every note of the track by that
                // length, through the native `delay_notes`.
                let pattern = match decl.settings.iter().find(|s| s.key.node == "delay") {
                    Some(delay) => {
                        let span = pattern.span;
                        let callee = HirNode::new(HirExpr::ModRef("delay_notes".to_string()), span, Type::Any);
                        // A length cannot be negated at run time, so an
                        // earlier delay passes its length and the sign apart.
                        let (length, sign) = match &delay.value.node {
                            ast::Expr::Unary { op: ast::UnaryOp::Neg, operand } => (operand.as_ref(), -1.0),
                            _ => (&delay.value, 1.0),
                        };
                        let args = vec![
                            HirArg { name: None, value: pattern },
                            HirArg { name: None, value: self.lower_expr(length)? },
                            HirArg { name: None, value: HirNode::new(HirExpr::Float(sign), delay.value.span, Type::Float) },
                        ];
                        HirNode::new(HirExpr::Call { callee: Box::new(callee), args }, span, Type::Pattern)
                    }
                    None => pattern,
                };
                let track = HirTrack {
                    instrument: self.lower_expr(&decl.body.instrument)?,
                    pattern,
                    effects: decl
                        .body
                        .effects
                        .as_ref()
                        .map(|e| self.lower_expr(e))
                        .transpose()?,
                    settings: track_settings(&decl.settings),
                };
                self.defs.get_mut(&id).unwrap().kind = DefKind::Track(track);
                self.defs.get_mut(&id).unwrap().ty = Type::Track;
                Ok(HirItem::Def(id))
            }

            ast::Item::Section(decl) => {
                let id = self.resolve.lookup(&decl.name.node).unwrap();
                let section = HirSection {
                    duration: decl
                        .time_spec
                        .as_ref()
                        .map(|t| self.lower_expr(&t.duration))
                        .transpose()?,
                    tempo: decl
                        .time_spec
                        .as_ref()
                        .map(|t| self.lower_expr(&t.tempo))
                        .transpose()?,
                    ctx: decl
                        .body
                        .ctx
                        .iter()
                        .map(|c| Ok((c.name.node.clone(), self.lower_expr(&c.value)?)))
                        .collect::<Result<Vec<_>, _>>()?,
                    content: decl
                        .body
                        .content
                        .iter()
                        .map(|e| self.lower_expr(e))
                        .collect::<Result<Vec<_>, _>>()?,
                };
                self.defs.get_mut(&id).unwrap().kind = DefKind::Section(section);
                self.defs.get_mut(&id).unwrap().ty = Type::Section;
                Ok(HirItem::Def(id))
            }

            ast::Item::Song(decl) => {
                let id = self.resolve.lookup(&decl.name.node).unwrap();

                // Lower nested sections
                let mut section_ids = Vec::new();
                let mut section_defs = Vec::new();

                for section_item in &decl.body.sections {
                    if let ast::Item::Section(s) = &section_item.node {
                        let section_id = self.resolve.define(&s.name.node);

                        // Lower expressions first
                        let duration = s
                            .time_spec
                            .as_ref()
                            .map(|t| self.lower_expr(&t.duration))
                            .transpose()?;
                        let tempo = s
                            .time_spec
                            .as_ref()
                            .map(|t| self.lower_expr(&t.tempo))
                            .transpose()?;
                        let ctx = s
                            .body
                            .ctx
                            .iter()
                            .map(|c| Ok((c.name.node.clone(), self.lower_expr(&c.value)?)))
                            .collect::<Result<Vec<_>, _>>()?;
                        let content = s
                            .body
                            .content
                            .iter()
                            .map(|e| self.lower_expr(e))
                            .collect::<Result<Vec<_>, _>>()?;

                        section_defs.push((
                            section_id,
                            HirDef {
                                id: section_id,
                                name: s.name.node.clone(),
                                kind: DefKind::Section(HirSection {
                                    duration,
                                    tempo,
                                    ctx,
                                    content,
                                }),
                                span: section_item.span,
                                ty: Type::Section,
                            },
                        ));
                        section_ids.push(section_id);
                    }
                }

                // Now insert all section definitions
                for (section_id, def) in section_defs {
                    self.defs.insert(section_id, def);
                }

                let song = HirSong {
                    ctx: decl
                        .body
                        .ctx
                        .iter()
                        .map(|c| Ok((c.name.node.clone(), self.lower_expr(&c.value)?)))
                        .collect::<Result<Vec<_>, _>>()?,
                    sections: section_ids,
                    structure: decl
                        .body
                        .structure
                        .as_ref()
                        .map(|e| self.lower_expr(e))
                        .transpose()?,
                };
                self.defs.get_mut(&id).unwrap().kind = DefKind::Song(song);
                self.defs.get_mut(&id).unwrap().ty = Type::Song;
                Ok(HirItem::Def(id))
            }

            ast::Item::Piece(decl) => {
                let id = self.resolve.lookup(&decl.name.node).unwrap();
                let value = self.lower_expr(&decl.body)?;
                self.defs.get_mut(&id).unwrap().kind = DefKind::Const(value);
                Ok(HirItem::Def(id))
            }

            ast::Item::Audio(decl) => {
                let id = self.resolve.lookup(&decl.name.node).unwrap();
                let value = self.lower_expr(&decl.value)?;
                self.defs.get_mut(&id).unwrap().kind = DefKind::Const(value);
                Ok(HirItem::Def(id))
            }

            ast::Item::Sample(decl) => {
                let id = self.resolve.lookup(&decl.name.node).unwrap();
                let source = self.lower_expr(&decl.source)?;
                self.defs.get_mut(&id).unwrap().kind = DefKind::Sample { source };
                self.defs.get_mut(&id).unwrap().ty = Type::signal(Type::Float);
                Ok(HirItem::Def(id))
            }

            ast::Item::Type(decl) => {
                let id = self.resolve.lookup(&decl.name.node).unwrap();
                self.defs.get_mut(&id).unwrap().kind = DefKind::Type { value: Type::Any };
                Ok(HirItem::Def(id))
            }

            ast::Item::Import(decl) => {
                let path = &decl.path.node;
                let items = self.resolve_imports(path, &decl.items, span)?;

                Ok(HirItem::Import(Import {
                    path: path.clone(),
                    items,
                    span,
                }))
            }

            ast::Item::Export(decl) => {
                // The parser builds one item per `export` declaration.
                let kind = match decl.items.first() {
                    Some(ast::ExportItem::Named { kind: _, name }) => {
                        let Some(def_id) = self.resolve.lookup(&name.node) else {
                            return Err(ResolveError::new(format!(
                                "cannot export undefined: {}",
                                name.node
                            ))
                            .with_span(name.span));
                        };
                        ExportKind::Named { def_id, name: name.node.clone() }
                    }
                    Some(ast::ExportItem::Master) | None => ExportKind::Master,
                };
                Ok(HirItem::Export(Export { kind, span }))
            }

            ast::Item::Bus(decl) => {
                let id = self.resolve.lookup(&decl.name.node).unwrap();
                let effects = decl.effects.as_ref().map(|e| self.lower_expr(e)).transpose()?;
                let inputs_expr = self.lower_expr(&decl.inputs)?;

                self.defs.get_mut(&id).unwrap().kind = DefKind::Bus(HirBus {
                    inputs: vec![inputs_expr],
                    effects,
                });
                self.defs.get_mut(&id).unwrap().ty = Type::signal(Type::Float);
                Ok(HirItem::Def(id))
            }

            ast::Item::Duck(decl) => {
                let id = DefId::fresh();
                let duck = HirDuck {
                    trigger: self.lower_expr(&decl.trigger)?,
                    target: self.lower_expr(&decl.target)?,
                    amount: self.lower_expr(&decl.amount)?,
                    attack: decl.attack.as_ref().map(|e| self.lower_expr(e)).transpose()?,
                    release: decl.release.as_ref().map(|e| self.lower_expr(e)).transpose()?,
                };
                self.defs.insert(
                    id,
                    HirDef {
                        id,
                        name: "__duck__".to_string(),
                        kind: DefKind::Duck(duck),
                        span,
                        ty: Type::Effect,
                    },
                );
                Ok(HirItem::Def(id))
            }

            ast::Item::Master(decl) => {
                let id = DefId::fresh();
                let master = HirMaster {
                    mix: self.lower_expr(&decl.mix)?,
                    effects: decl.effects.as_ref().map(|e| self.lower_expr(e)).transpose()?,
                };
                self.defs.insert(
                    id,
                    HirDef {
                        id,
                        name: "__master__".to_string(),
                        kind: DefKind::Master(master),
                        span,
                        ty: Type::signal(Type::Float),
                    },
                );
                Ok(HirItem::Def(id))
            }

            ast::Item::Expr(expr) => {
                let hir_expr = self.lower_expr(expr)?;
                Ok(HirItem::Expr(hir_expr))
            }

            // Top-level assignment: treat as expression statement (value of the rhs)
            ast::Item::Assign(stmt) => {
                let hir_expr = self.lower_expr(&stmt.value)?;
                Ok(HirItem::Expr(hir_expr))
            }

            ast::Item::Group(decl) => {
                let id = DefId::fresh();
                let bool_of = |key: &str| setting(&decl.settings, key).is_some_and(|v| matches!(v, ast::Expr::Bool(true)));
                let settings = crate::vm::value::GroupSettings {
                    volume: setting(&decl.settings, "volume").and_then(crate::parser::level).unwrap_or(1.0),
                    mute: bool_of("mute"),
                    solo: bool_of("solo"),
                };
                self.defs.insert(
                    id,
                    HirDef { id, name: decl.name.node.clone(), kind: DefKind::Group(HirGroup { settings }), span, ty: Type::Unit },
                );
                Ok(HirItem::Def(id))
            }

            // A marker and a named stretch of the timeline play nothing.
            ast::Item::Marker(_) | ast::Item::SectionRange(_) => Ok(HirItem::Def(DefId::fresh())),

            // A change calls the native `tempo_change` or `time_change`, which
            // the song's playback follows.
            ast::Item::Change(decl) => {
                let native = match decl.kind {
                    ast::ChangeKind::Tempo => "tempo_change",
                    ast::ChangeKind::Time => "time_change",
                };
                let args = vec![
                    HirArg { name: None, value: self.lower_expr(&decl.value)? },
                    HirArg { name: None, value: self.lower_expr(&decl.at)? },
                ];
                let callee = HirNode::new(HirExpr::ModRef(native.to_string()), span, Type::Any);
                Ok(HirItem::Expr(HirNode::new(HirExpr::Call { callee: Box::new(callee), args }, span, Type::Unit)))
            }

            ast::Item::Error => Ok(HirItem::Def(DefId::fresh())),
        }
    }

    /// The clips of a track as a call of the native `place_clips`, with one
    /// object per clip. A clip's pattern is the pattern of that name, even
    /// when a track has the same name. Settings that change nothing that
    /// plays (`color`, `note`, `locked`) are left out.
    fn lower_clips(&mut self, clips: &[ast::ClipPlacement], span: Span) -> Result<HirNode<HirExpr>, ResolveError> {
        let mut objects = Vec::with_capacity(clips.len());
        for clip in clips {
            let pattern = match self.find_pattern_def_id(&clip.pattern.node) {
                Some(id) => HirNode::new(HirExpr::Var(id), clip.pattern.span, Type::Pattern),
                None => self.lower_expr(&Spanned::new(ast::Expr::Ident(clip.pattern.node.clone()), clip.pattern.span))?,
            };
            let mut fields = vec![
                ("pattern".to_string(), pattern),
                ("at".to_string(), self.lower_expr(&clip.at)?),
                ("length".to_string(), self.lower_expr(&clip.length)?),
            ];
            for setting in &clip.settings {
                if matches!(setting.key.node.as_str(), "loop" | "mute" | "transpose" | "gain" | "fade_in" | "fade_out") {
                    fields.push((setting.key.node.clone(), self.lower_expr(&setting.value)?));
                }
            }
            objects.push(HirNode::new(HirExpr::Object(fields), clip.span, Type::Any));
        }
        let list = HirNode::new(HirExpr::Array(objects), span, Type::Any);
        let callee = HirNode::new(HirExpr::ModRef("place_clips".to_string()), span, Type::Any);
        Ok(HirNode::new(
            HirExpr::Call { callee: Box::new(callee), args: vec![HirArg { name: None, value: list }] },
            span,
            Type::Pattern,
        ))
    }

    fn find_pattern_def_id(&self, name: &str) -> Option<DefId> {
        self.defs.iter().find_map(|(id, def)| {
            if def.name == name && matches!(def.kind, DefKind::Pattern(_)) {
                Some(*id)
            } else {
                None
            }
        })
    }

    fn lookup_decl_id(&self, name: &str, span: Span) -> Option<DefId> {
        self.defs.iter().find_map(|(id, def)| {
            if def.name == name && def.span == span {
                Some(*id)
            } else {
                None
            }
        }).or_else(|| self.resolve.lookup(name))
    }

    fn lower_params(&mut self, params: &[ast::Param]) -> Result<Vec<HirParam>, ResolveError> {
        params
            .iter()
            .map(|p| {
                let def_id = self.resolve.define(&p.name.node);
                // Register a dummy HirDef so that lower_expr can distinguish this
                // parameter from a builtin when it encounters `Ident(param_name)` in
                // the function body.  Without this entry, lower_expr sees the name
                // resolves to `def_id` but `defs.contains_key(def_id)` is false, so
                // it falls back to `HirExpr::ModRef(name)` (→ GetGlobal), which
                // fails at runtime with "undefined variable: n".
                self.defs.insert(def_id, HirDef {
                    id: def_id,
                    name: p.name.node.clone(),
                    kind: DefKind::Let {
                        mutable: false,
                        value: HirNode::new(HirExpr::Int(0), p.name.span, Type::Any),
                    },
                    span: p.name.span,
                    ty: Type::Any,
                });
                Ok(HirParam {
                    name: p.name.node.clone(),
                    def_id,
                    ty: Type::Any,
                    default: p.default.as_ref().map(|d| self.lower_expr(d)).transpose()?,
                    span: p.name.span,
                    variadic: p.variadic,
                })
            })
            .collect()
    }

    /// Resolve imports from a path.
    /// - std/* paths resolve to builtins
    /// - ./* paths resolve via module loader
    fn resolve_imports(
        &mut self,
        path: &str,
        items: &[ast::ImportItem],
        span: Span,
    ) -> Result<Vec<ImportItem>, ResolveError> {
        let mut resolved_items = Vec::new();

        // Check if this is a std/ import
        if path.starts_with("std/") {
            let module_name = path.strip_prefix("std/").unwrap();
            for item in items {
                let name = &item.name.node;
                let local_name = item.alias.as_ref().map(|a| &a.node).unwrap_or(name);

                // Map std imports to builtins based on module
                let def_id = self.resolve_std_import(module_name, name);

                if let Some(id) = def_id {
                    // Register the import in scope with the local name
                    self.resolve.define_with_id(local_name, id);
                    resolved_items.push(ImportItem {
                        name: name.clone(),
                        alias: item.alias.as_ref().map(|a| a.node.clone()),
                        def_id: Some(id),
                    });
                } else {
                    // Unknown import - register as placeholder
                    let id = DefId::fresh();
                    self.resolve.define_with_id(local_name, id);
                    resolved_items.push(ImportItem {
                        name: name.clone(),
                        alias: item.alias.as_ref().map(|a| a.node.clone()),
                        def_id: Some(id),
                    });
                }
            }
        } else {
            // File-based import: load via module_loader.
            // Borrow-checker strategy: take() the loader out of self so we can
            // call load() without borrowing self, then put it back.
            let mut loader = self.module_loader.take();

            if let Some(ref mut ml) = loader {
                match ml.load(path) {
                    Ok(entry) => {
                        // Clone child data while loader is borrowed out of self
                        let child_defs: HashMap<DefId, HirDef> = entry.hir.defs.clone();
                        let child_items: Vec<HirItem> = entry.hir.items.clone();
                        let exports = entry.exports.clone();

                        // Restore loader before using self.resolve / self.defs
                        self.module_loader = loader;

                        // Merge child defs into parent def table
                        for (id, def) in child_defs {
                            self.defs.entry(id).or_insert(def);
                        }

                        // Queue child items so they get compiled before code that references them
                        self.pending_child_items.extend(child_items);

                        // Resolve each imported name against child exports
                        for item in items {
                            let name = &item.name.node;
                            let local_name =
                                item.alias.as_ref().map(|a| &a.node).unwrap_or(name);

                            if let Some(&child_def_id) = exports.get(name.as_str()) {
                                self.resolve.define_with_id(local_name, child_def_id);
                                resolved_items.push(ImportItem {
                                    name: name.clone(),
                                    alias: item.alias.as_ref().map(|a| a.node.clone()),
                                    def_id: Some(child_def_id),
                                });
                            } else {
                                return Err(ResolveError::new(format!(
                                    "module '{}' does not export '{}'",
                                    path, name
                                ))
                                .with_span(span));
                            }
                        }
                    }
                    Err(e) => {
                        self.module_loader = loader;
                        return Err(ResolveError::new(format!(
                            "failed to load module '{}': {}",
                            path, e
                        ))
                        .with_span(span));
                    }
                }
            } else {
                self.module_loader = loader;
                // No module loader available — create placeholders as fallback.
                // TODO: nested file imports (child importing another file) need
                // the child's LowerCtx to also have a ModuleLoader.
                for item in items {
                    let name = &item.name.node;
                    let local_name = item.alias.as_ref().map(|a| &a.node).unwrap_or(name);
                    let id = DefId::fresh();
                    self.resolve.define_with_id(local_name, id);
                    resolved_items.push(ImportItem {
                        name: name.clone(),
                        alias: item.alias.as_ref().map(|a| a.node.clone()),
                        def_id: Some(id),
                    });
                }
            }
        }

        Ok(resolved_items)
    }

    /// Resolve a standard library import to a builtin DefId.
    fn resolve_std_import(&self, module: &str, name: &str) -> Option<DefId> {
        // Map std modules to builtin names
        let builtin_name = match module {
            "oscillators" => match name {
                "saw" | "sine" | "square" | "triangle" | "tri" | "glottal" | "pluck" | "noise" | "wavetable" | "wavetable_mod" | "wavetable_file" | "supersaw" => Some(name),
                _ => None,
            },
            "filters" => match name {
                "lpf" | "lpf_mod" | "hpf" | "bpf" | "svf" | "comb" | "ladder" => Some(name),
                _ => None,
            },
            "envelopes" => match name {
                "adsr" | "ar" | "lfo" | "seq" => Some(name),
                _ => None,
            },
            "effects" => match name {
                "reverb" | "delay" | "compress" | "compressor" | "gate" | "drive" | "chorus" | "tremolo" | "vibrato" | "doubler"
                | "bitcrush" | "saturate" | "exciter" | "deess" | "transient"
                | "eq" | "eq_peak" | "equalizer" | "tilt" | "limit" | "flanger" | "phaser"
                | "wavefold" | "stutter" | "formant" | "formant_mod"
                | "band_split" | "band_merge" => {
                    // Handle compressor alias
                    if name == "compressor" { Some("compress") } else { Some(name) }
                },
                _ => None,
            },
            "synthesis" => match name {
                "fm" | "duck" => Some(name),
                _ => None,
            },
            "sample" => match name {
                "file" => Some(name),
                _ => None,
            },
            "math" => match name {
                "sin" | "cos" | "tan" | "asin" | "acos" | "atan" | "atan2"
                | "sqrt" | "abs" | "floor" | "ceil" | "round" | "trunc" | "fract" | "sign"
                | "min" | "max" | "pow" | "clamp" | "lerp"
                | "log" | "log2" | "log10" | "exp"
                | "random" | "randomInt" | "randomChoice" | "seed" => Some(name),
                _ => None,
            },
            "array" => match name {
                "len" | "push" | "pop" | "concat" | "slice" | "rev" | "map" | "filter" | "reduce" | "reverse" => Some(name),
                _ => None,
            },
            "pattern" => match name {
                "transpose" | "humanize" | "swing" | "quantize" | "reverse" | "invert" | "stretch" => Some(name),
                _ => None,
            },
            "timing" => match name {
                "beat" | "bar" | "ms" | "s" | "hz" | "db" => Some(name),
                _ => None,
            },
            "playback" => match name {
                "play" => Some(name),
                _ => None,
            },
            _ => None,
        };

        builtin_name.and_then(|n| self.resolve.lookup(n))
    }

    fn lower_instrument_params(
        &mut self,
        params: &[ast::InstrumentParam],
    ) -> Result<Vec<HirParam>, ResolveError> {
        params
            .iter()
            .map(|p| {
                let def_id = self.resolve.define(&p.name.node);
                // Same fix as lower_params: register a dummy HirDef so body
                // expressions see this as Var(def_id), not ModRef("name").
                self.defs.insert(def_id, HirDef {
                    id: def_id,
                    name: p.name.node.clone(),
                    kind: DefKind::Let {
                        mutable: false,
                        value: HirNode::new(HirExpr::Int(0), p.name.span, Type::Any),
                    },
                    span: p.name.span,
                    ty: Type::Any,
                });
                Ok(HirParam {
                    name: p.name.node.clone(),
                    def_id,
                    ty: Type::Any,
                    default: p.default.as_ref().map(|d| self.lower_expr(d)).transpose()?,
                    span: p.name.span,
                    variadic: false, // instrument params cannot be variadic
                })
            })
            .collect()
    }

    fn lower_synth_body(&mut self, body: &ast::SynthBody) -> Result<HirSignalGraph, ResolveError> {
        match body {
            ast::SynthBody::Chain(expr) => Ok(HirSignalGraph {
                nodes: vec![],
                mods: vec![],
                output: self.lower_expr(expr)?,
            }),
            ast::SynthBody::Graph(graph) => {
                let nodes = graph
                    .nodes
                    .iter()
                    .map(|n| {
                        let def_id = self.resolve.define(&n.name.node);
                        // Register in defs so lower_expr resolves as Var(DefId)
                        // instead of ModRef (which would emit GetGlobal at runtime)
                        self.defs.insert(def_id, HirDef {
                            id: def_id,
                            name: n.name.node.clone(),
                            kind: DefKind::Let { mutable: false, value: HirNode::new(HirExpr::Int(0), n.name.span, Type::Any) },
                            span: n.name.span,
                            ty: Type::Any,
                        });
                        Ok((n.name.node.clone(), def_id, self.lower_expr(&n.value)?))
                    })
                    .collect::<Result<Vec<_>, _>>()?;

                let mods = graph
                    .mods
                    .iter()
                    .map(|m| {
                        let def_id = self.resolve.define(&m.name.node);
                        self.defs.insert(def_id, HirDef {
                            id: def_id,
                            name: m.name.node.clone(),
                            kind: DefKind::Let { mutable: false, value: HirNode::new(HirExpr::Int(0), m.name.span, Type::Any) },
                            span: m.name.span,
                            ty: Type::Any,
                        });
                        Ok((m.name.node.clone(), def_id, self.lower_expr(&m.value)?))
                    })
                    .collect::<Result<Vec<_>, _>>()?;

                let output = self.lower_expr(&graph.out)?;

                // A binding only reaches the audio path if `out` (or another
                // binding) references it — codegen compiles bindings to locals
                // and keeps whatever `out` names. So an unreferenced binding is
                // silently dead: `amp_mod = lfo(2hz)` compiles, renders, and
                // modulates nothing. That is the worst way for a music DSL to
                // fail, because the song still plays. Reject it instead.
                let mut referenced = HirReferences::default();
                collect_referenced_defs(&output.node, &mut referenced);
                for (_, _, value) in nodes.iter().chain(mods.iter()) {
                    collect_referenced_defs(&value.node, &mut referenced);
                }
                let referenced = referenced.defs;
                for (decl, (name, def_id, _)) in graph
                    .nodes
                    .iter()
                    .map(|n| &n.name)
                    .chain(graph.mods.iter().map(|m| &m.name))
                    .zip(nodes.iter().chain(mods.iter()))
                {
                    if referenced.contains(def_id) || ENGINE_READ_BINDINGS.contains(&name.as_str()) {
                        continue;
                    }
                    return Err(ResolveError::new(format!(
                        "synth binding `{name}` is never used — nothing in `out` refers to it, \
                         so it is dropped and modulates nothing. Reference it from `out` \
                         (e.g. `out = saw(440hz) * {name}`) or remove it."
                    ))
                    .with_span(decl.span));
                }

                Ok(HirSignalGraph { nodes, mods, output })
            }
        }
    }

    fn lower_instrument_body(
        &mut self,
        body: &ast::InstrumentBody,
    ) -> Result<HirSignalGraph, ResolveError> {
        // Register nodes first to allow forward references. Each binding gets
        // a placeholder def, so a reference to it lowers to `Var(def_id)` (a
        // local of the instrument closure) and not to a global lookup.
        let define_binding = |ctx: &mut Self, name: &Spanned<String>| {
            let def_id = ctx.resolve.define(&name.node);
            ctx.defs.insert(def_id, HirDef {
                id: def_id,
                name: name.node.clone(),
                kind: DefKind::Let { mutable: false, value: HirNode::new(HirExpr::Int(0), name.span, Type::Any) },
                span: name.span,
                ty: Type::Any,
            });
            def_id
        };
        let node_ids: Vec<_> = body.nodes.iter()
            .map(|n| define_binding(self, &n.name))
            .collect();
        let mod_ids: Vec<_> = body.mods.iter()
            .map(|m| define_binding(self, &m.name))
            .collect();
        for l in &body.lets {
            self.resolve.define(&l.name.node);
        }

        let nodes = body
            .nodes
            .iter()
            .zip(node_ids)
            .map(|(n, def_id)| Ok((n.name.node.clone(), def_id, self.lower_expr(&n.value)?)))
            .collect::<Result<Vec<_>, _>>()?;

        let mods = body
            .mods
            .iter()
            .zip(mod_ids)
            .map(|(m, def_id)| Ok((m.name.node.clone(), def_id, self.lower_expr(&m.value)?)))
            .collect::<Result<Vec<_>, _>>()?;

        Ok(HirSignalGraph {
            nodes,
            mods,
            output: self.lower_expr(&body.out)?,
        })
    }

    fn lower_macros(&mut self, macros: &[ast::MacroDecl]) -> Result<Vec<HirMacro>, ResolveError> {
        macros
            .iter()
            .map(|m| {
                Ok(HirMacro {
                    name: m.name.node.clone(),
                    range: m.param_range.as_ref().map(|r| self.lower_expr(r)).transpose()?,
                    mappings: m
                        .mappings
                        .iter()
                        .map(|mp| Ok((mp.target.node.clone(), self.lower_expr(&mp.value)?)))
                        .collect::<Result<Vec<_>, _>>()?,
                })
            })
            .collect()
    }

    fn lower_pattern_element(
        &mut self,
        elem: &Spanned<ast::PatternElement>,
    ) -> Result<HirNode<HirPatternElement>, ResolveError> {
        let hir_elem = match &elem.node {
            ast::PatternElement::Note(note) => HirPatternElement::Note {
                pitch: self.lower_expr(&note.pitch)?,
                duration: self.lower_expr(&note.duration)?,
                velocity: note
                    .attributes
                    .iter()
                    .find(|(n, _)| n.node == "velocity")
                    .map(|(_, v)| self.lower_expr(v))
                    .transpose()?,
                attributes: note
                    .attributes
                    .iter()
                    .filter(|(n, _)| n.node != "velocity")
                    .map(|(n, v)| Ok((n.node.clone(), self.lower_expr(v)?)))
                    .collect::<Result<HashMap<_, _>, _>>()?,
            },

            ast::PatternElement::Chord(chord) => HirPatternElement::Chord {
                pitches: chord
                    .pitches
                    .iter()
                    .map(|p| self.lower_expr(p))
                    .collect::<Result<Vec<_>, _>>()?,
                duration: self.lower_expr(&chord.duration)?,
                attributes: chord
                    .attributes
                    .iter()
                    .map(|(n, v)| Ok((n.node.clone(), self.lower_expr(v)?)))
                    .collect::<Result<HashMap<_, _>, _>>()?,
            },

            ast::PatternElement::Rest(dur) => HirPatternElement::Rest {
                duration: self.lower_expr(dur)?,
            },

            ast::PatternElement::PatternRef(name) => {
                if let Some(id) = self.resolve.lookup(&name.node) {
                    HirPatternElement::Reference(id)
                } else {
                    return Err(ResolveError::new(format!("undefined pattern: {}", name.node))
                        .with_span(name.span));
                }
            }

            ast::PatternElement::Sequence(elems) => HirPatternElement::Sequence(
                elems
                    .iter()
                    .map(|e| self.lower_pattern_element(e))
                    .collect::<Result<Vec<_>, _>>()?,
            ),

            ast::PatternElement::Parallel(elems) => HirPatternElement::Parallel(
                elems
                    .iter()
                    .map(|e| self.lower_pattern_element(e))
                    .collect::<Result<Vec<_>, _>>()?,
            ),

            ast::PatternElement::Pipeline(pattern, transform) => HirPatternElement::Transform {
                pattern: Box::new(self.lower_pattern_element(pattern)?),
                transform: self.lower_expr(transform)?,
            },

            // `pattern * N` lowers to a Sequence of N clones of the inner
            // element. This is equivalent to writing `inner >> inner >> …`
            // by hand, which means codegen and HIR consumers don't need any
            // new awareness of repetition.
            ast::PatternElement::Repeat(inner, count) => {
                let lowered_once = self.lower_pattern_element(inner)?;
                let copies: Vec<_> = (0..*count).map(|_| lowered_once.clone()).collect();
                HirPatternElement::Sequence(copies)
            }
        };

        Ok(HirNode::untyped(hir_elem, elem.span))
    }

    fn lower_drum_lines(
        &mut self,
        lines: &[ast::DrumLine],
        grid: Option<&Spanned<ast::Expr>>,
    ) -> Result<Vec<HirNode<HirPatternElement>>, ResolveError> {
        // Determine step duration from the optional `[N]` grid specifier.
        // `drums beat [16] { ... }` means each character is a 1/16-note step.
        // When the grid is omitted, default to 1/8 (eighth-note grid).
        let step_denom: i64 = match grid {
            Some(sp) => match &sp.node {
                ast::Expr::Integer(n) if *n > 0 => *n,
                _ => 8, // non-literal grid — fall back to eighth-note default
            },
            None => 8,
        };

        // Convert drum notation to pattern elements
        let mut elements = Vec::new();

        for line in lines {
            // Resolve the instrument (sample or synth)
            let instrument_id = self.resolve
                .lookup(&line.instrument.node)
                .unwrap_or(DefId::fresh());
            let pitch = crate::drums::gm_pitch_for_name(&line.instrument.node).unwrap_or(60);

            let hits: Vec<HirNode<HirPatternElement>> = line
                .pattern
                .node
                .chars()
                .filter(|c| !c.is_whitespace())
                .map(|c| {
                    let velocity = match c {
                        'x' => Some(0.8),
                        'X' => Some(1.0),
                        'o' | 'O' => Some(0.45),
                        _ => None,
                    };
                    let elem = if let Some(velocity) = velocity {
                        HirPatternElement::DrumHit {
                            instrument: instrument_id,
                            pitch,
                            duration: HirNode::untyped(
                                HirExpr::Ratio { num: 1, denom: step_denom },
                                line.pattern.span,
                            ),
                            velocity: Some(HirNode::untyped(
                                HirExpr::Float(velocity),
                                line.pattern.span,
                            )),
                        }
                    } else {
                        HirPatternElement::Rest {
                            duration: HirNode::untyped(
                                HirExpr::Ratio { num: 1, denom: step_denom },
                                line.pattern.span,
                            ),
                        }
                    };
                    HirNode::untyped(elem, line.pattern.span)
                })
                .collect();

            if !hits.is_empty() {
                elements.push(HirNode::untyped(
                    HirPatternElement::Sequence(hits),
                    line.pattern.span,
                ));
            }
        }

        // Combine lines in parallel
        if elements.len() > 1 {
            Ok(vec![HirNode::untyped(
                HirPatternElement::Parallel(elements),
                lines[0].pattern.span,
            )])
        } else {
            Ok(elements)
        }
    }

    /// `base ~ source * amount` as a call of the native `mod_value(base,
    /// source, amount, unit)`. The unit is the amount's: `"oct"`, `"db"`,
    /// `"%"`, or `""` for a plain number. A source written as `lfo(…)`,
    /// `random(…)`, `steps(…)` or `follow(…)` calls the native
    /// `mod_lfo`, `mod_random`, `mod_steps` or `mod_follow`, so `lfo` and
    /// `random` keep their meaning elsewhere. `follow` takes the name of the
    /// track or bus it follows, which a mix may declare after the effect.
    fn lower_modulated(
        &mut self,
        left: &Spanned<ast::Expr>,
        right: &Spanned<ast::Expr>,
        span: crate::lexer::Span,
    ) -> Result<HirNode<HirExpr>, ResolveError> {
        let ast::Expr::Binary { op: ast::BinaryOp::Mul, left: source, right: amount } = &right.node else {
            return Err(ResolveError::new(
                "A modulator needs an amount after its source, such as `800hz ~ lfo(1/4) * 2oct`.",
            ));
        };
        let base = self.lower_expr(left)?;
        let source = match &source.node {
            ast::Expr::Call { callee, args } => match &callee.node {
                ast::Expr::Ident(name) if matches!(name.as_str(), "lfo" | "random" | "steps" | "follow") => {
                    let mut lowered = Vec::with_capacity(args.len());
                    for (i, arg) in args.iter().enumerate() {
                        let value = match &arg.value.node {
                            ast::Expr::Ident(target) if name == "follow" && i == 0 && arg.name.is_none() => {
                                HirNode::new(HirExpr::String(target.clone()), arg.value.span, Type::Any)
                            }
                            _ => self.lower_expr(&arg.value)?,
                        };
                        lowered.push(HirArg { name: arg.name.as_ref().map(|n| n.node.clone()), value });
                    }
                    let callee = HirNode::new(HirExpr::ModRef(format!("mod_{name}")), callee.span, Type::Any);
                    HirNode::new(HirExpr::Call { callee: Box::new(callee), args: lowered }, source.span, Type::Any)
                }
                _ => self.lower_expr(source)?,
            },
            _ => self.lower_expr(source)?,
        };
        let (negative, unsigned) = match &amount.node {
            ast::Expr::Unary { op: ast::UnaryOp::Neg, operand } => (true, &**operand),
            _ => (false, &**amount),
        };
        let sign = if negative { -1.0 } else { 1.0 };
        let (amount, unit) = match &unsigned.node {
            ast::Expr::Octaves(v) => (HirNode::new(HirExpr::Float(sign * v), unsigned.span, Type::Any), "oct"),
            ast::Expr::Percent(v) => (HirNode::new(HirExpr::Float(sign * v), unsigned.span, Type::Any), "%"),
            ast::Expr::Decibel(v) => (HirNode::new(HirExpr::Float(sign * v), unsigned.span, Type::Any), "db"),
            _ => (self.lower_expr(amount)?, ""),
        };
        let arg = |value| HirArg { name: None, value };
        let unit = HirNode::new(HirExpr::String(unit.to_string()), span, Type::Any);
        let callee = HirNode::new(HirExpr::ModRef("mod_value".to_string()), span, Type::Any);
        Ok(HirNode::new(
            HirExpr::Call { callee: Box::new(callee), args: vec![arg(base), arg(source), arg(amount), arg(unit)] },
            span,
            Type::Any,
        ))
    }

    fn lower_expr(&mut self, expr: &Spanned<ast::Expr>) -> Result<HirNode<HirExpr>, ResolveError> {
        let hir = match &expr.node {
            ast::Expr::Integer(n) => HirExpr::Int(*n),
            ast::Expr::Float(n) => HirExpr::Float(*n),
            ast::Expr::Bool(b) => HirExpr::Bool(*b),
            ast::Expr::None => HirExpr::None,
            ast::Expr::String(s) => HirExpr::String(s.clone()),

            ast::Expr::Pitch {
                note,
                accidental,
                octave,
            } => {
                let midi = note_to_midi(*note, *accidental, *octave);
                HirExpr::Pitch { midi, cents: 0 }
            }

            ast::Expr::Frequency { value, unit } => {
                let hz = match unit {
                    crate::lexer::FrequencyUnit::Hz => *value,
                    crate::lexer::FrequencyUnit::Khz => value * 1000.0,
                };
                HirExpr::Frequency(hz)
            }

            ast::Expr::Duration { value, unit } => {
                let dur = match unit {
                    DurationUnit::Ms => DurationLiteral::Milliseconds(*value),
                    DurationUnit::S => DurationLiteral::Seconds(*value),
                    DurationUnit::Beats => DurationLiteral::Beats(*value),
                    DurationUnit::Bars => DurationLiteral::Bars(*value),
                };
                HirExpr::Duration(dur)
            }

            ast::Expr::Decibel(db) => HirExpr::Decibel(*db),
            ast::Expr::Octaves(v) => HirExpr::Float(*v),
            ast::Expr::Percent(v) => HirExpr::Float(*v),

            ast::Expr::Ratio { num, denom } => HirExpr::Ratio {
                num: *num,
                denom: *denom,
            },

            ast::Expr::AdditiveRatio { parts, denom } => {
                let num: i64 = parts.iter().sum();
                HirExpr::Ratio { num, denom: *denom }
            }

            ast::Expr::Time {
                hours,
                minutes,
                seconds,
            } => {
                let total_seconds =
                    hours.unwrap_or(0) as f64 * 3600.0 + *minutes as f64 * 60.0 + *seconds as f64;
                HirExpr::Time {
                    seconds: total_seconds,
                }
            }

            ast::Expr::Key { root, mode } => {
                let root_midi = parse_note_name(&root.node).unwrap_or(0);
                HirExpr::Key {
                    root: root_midi,
                    mode: mode.node.clone(),
                }
            }

            ast::Expr::Ident(name) => {
                if let Some(id) = self.resolve.lookup(name) {
                    // Found in scope. If it has a real HirDef, emit Var; otherwise
                    // it's a builtin registered only in the resolver, emit ModRef → GetGlobal.
                    if self.defs.contains_key(&id) {
                        HirExpr::Var(id)
                    } else {
                        HirExpr::ModRef(name.clone())
                    }
                } else {
                    // Not in resolver scope — treat as global reference (native function,
                    // none literal registered in VM, etc.).  If the name truly doesn't
                    // exist the VM will produce a runtime error, which is clearer than
                    // a compile-time "undefined variable" that gets the entire fallback
                    // path confused.
                    HirExpr::ModRef(name.clone())
                }
            }

            ast::Expr::AtRef(name) => HirExpr::CtxRef(name.clone()),

            ast::Expr::ModRef(name) => HirExpr::ModRef(name.clone()),

            ast::Expr::Array(elems) => HirExpr::Array(
                elems
                    .iter()
                    .map(|e| self.lower_expr(e))
                    .collect::<Result<Vec<_>, _>>()?,
            ),

            ast::Expr::Tuple(elems) => HirExpr::Tuple(
                elems
                    .iter()
                    .map(|e| self.lower_expr(e))
                    .collect::<Result<Vec<_>, _>>()?,
            ),

            ast::Expr::Object(fields) => HirExpr::Object(
                fields
                    .iter()
                    .map(|(n, v)| Ok((n.node.clone(), self.lower_expr(v)?)))
                    .collect::<Result<Vec<_>, _>>()?,
            ),

            ast::Expr::Binary { op: ast::BinaryOp::Modulate, left, right } => {
                return self.lower_modulated(left, right, expr.span);
            }

            ast::Expr::Binary { op, left, right } => {
                let left_hir = self.lower_expr(left)?;
                let right_hir = self.lower_expr(right)?;

                match op {
                    ast::BinaryOp::Arrow => arrow_chain(left_hir, right_hir),
                    ast::BinaryOp::Sequence => HirExpr::Sequence {
                        left: Box::new(left_hir),
                        right: Box::new(right_hir),
                    },
                    ast::BinaryOp::Pipe => HirExpr::Pipe {
                        value: Box::new(left_hir),
                        transform: Box::new(right_hir),
                    },
                    ast::BinaryOp::Range => HirExpr::Range {
                        start: Box::new(left_hir),
                        end: Box::new(right_hir),
                        inclusive: false,
                    },
                    ast::BinaryOp::RangeInclusive => HirExpr::Range {
                        start: Box::new(left_hir),
                        end: Box::new(right_hir),
                        inclusive: true,
                    },
                    ast::BinaryOp::At => HirExpr::FreqQualified {
                        value: Box::new(left_hir),
                        freq: Box::new(right_hir),
                    },
                    _ => HirExpr::Binary {
                        op: lower_binary_op(*op),
                        left: Box::new(left_hir),
                        right: Box::new(right_hir),
                    },
                }
            }

            ast::Expr::Unary { op, operand } => {
                let operand_hir = self.lower_expr(operand)?;
                match op {
                    ast::UnaryOp::Neg => HirExpr::Unary {
                        op: UnaryOp::Neg,
                        operand: Box::new(operand_hir),
                    },
                    ast::UnaryOp::Not => HirExpr::Unary {
                        op: UnaryOp::Not,
                        operand: Box::new(operand_hir),
                    },
                    ast::UnaryOp::AtRef => {
                        if let HirExpr::Var(_) = operand_hir.node {
                            operand_hir.node
                        } else {
                            HirExpr::Error
                        }
                    }
                    ast::UnaryOp::ModRef => {
                        if let HirExpr::Var(_) = operand_hir.node {
                            operand_hir.node
                        } else {
                            HirExpr::Error
                        }
                    }
                }
            }

            ast::Expr::Cast { expr, ty } => {
                let expr_hir = self.lower_expr(expr)?;
                HirExpr::Cast {
                    expr: Box::new(expr_hir),
                    ty: ty.clone(),
                }
            }

            ast::Expr::Call { callee, args } => {
                let callee_hir = match &callee.node {
                    ast::Expr::Ident(name)
                        if self.uncallable_names.contains(name) && self.resolve.is_builtin(name) =>
                    {
                        HirNode::new(HirExpr::ModRef(name.clone()), callee.span, Type::Any)
                    }
                    _ => self.lower_expr(callee)?,
                };
                let args_hir = args
                    .iter()
                    .map(|a| {
                        Ok(HirArg {
                            name: a.name.as_ref().map(|n| n.node.clone()),
                            value: self.lower_expr(&a.value)?,
                        })
                    })
                    .collect::<Result<Vec<_>, _>>()?;

                HirExpr::Call {
                    callee: Box::new(callee_hir),
                    args: args_hir,
                }
            }

            ast::Expr::MethodCall {
                receiver,
                method,
                args,
            } => {
                // Desugar method call to function call
                let receiver_hir = self.lower_expr(receiver)?;
                let mut all_args = vec![HirArg {
                    name: None,
                    value: receiver_hir,
                }];
                for a in args {
                    all_args.push(HirArg {
                        name: a.name.as_ref().map(|n| n.node.clone()),
                        value: self.lower_expr(&a.value)?,
                    });
                }

                // Resolve the method name to decide how to desugar the call:
                //
                //  (a) Known user-defined function  → `method(receiver, args)`
                //      (resolve finds a def-id that is in self.defs)
                //
                //  (b) Known builtin / native       → `method(receiver, args)`
                //      (resolve finds a builtin def-id that is NOT in self.defs,
                //       all native names are listed in register_builtins so
                //       GetGlobal will find them at runtime)
                //
                //  (c) Unknown name (not in resolver scope at all) → property call
                //      `(receiver.method)(args)`  WITHOUT receiver as first arg.
                //      This handles closures stored as object fields, e.g.:
                //          let obj = { double: fn(x) { x * 2.0 } }
                //          obj.double(0.5)   // calls obj.double as a closure
                //
                // IMPORTANT: all VM-registered natives that can be used via method
                // syntax (sort, join, split, …) MUST appear in register_builtins so
                // that resolve.lookup() returns Some — otherwise they'd fall into
                // case (c) and try a property lookup instead of a global call.
                //
                // `all_args[0]` is the lowered receiver; `all_args[1..]` are the
                // user-provided arguments.  We split them here so case (c) can
                // reuse the already-lowered receiver without double-evaluating it.
                let receiver_arg = all_args.remove(0); // all_args now = [arg1, arg2, ...]

                let lookup_result = self.resolve.lookup(&method.node);
                let is_known_function = match lookup_result {
                    Some(id) if self.defs.contains_key(&id) => {
                        // Case (a): user-defined function in defs.
                        true
                    }
                    Some(_) if self.resolve.is_builtin(&method.node) => {
                        // Case (b): registered builtin / native (in builtins table).
                        true
                    }
                    _ => false,
                };

                if is_known_function {
                    // Desugar to `method(receiver, args)`.
                    let callee_hir = match lookup_result {
                        Some(id) if self.defs.contains_key(&id) => HirExpr::Var(id),
                        _ => HirExpr::ModRef(method.node.clone()),
                    };
                    let mut call_args = vec![receiver_arg];
                    call_args.extend(all_args);
                    HirExpr::Call {
                        callee: Box::new(HirNode::untyped(callee_hir, method.span)),
                        args: call_args,
                    }
                } else {
                    // Case (c): unknown name or non-builtin global — call the property.
                    // e.g. `obj.double(args)` → `(obj.double)(args)` without receiver.
                    let prop_access = HirNode::untyped(
                        HirExpr::Member {
                            object: Box::new(receiver_arg.value),
                            field: method.node.clone(),
                        },
                        method.span,
                    );
                    HirExpr::Call {
                        callee: Box::new(prop_access),
                        args: all_args, // already excludes receiver
                    }
                }
            }

            ast::Expr::Member { object, field } => HirExpr::Member {
                object: Box::new(self.lower_expr(object)?),
                field: field.node.clone(),
            },

            ast::Expr::Index { object, index } => HirExpr::Index {
                object: Box::new(self.lower_expr(object)?),
                index: Box::new(self.lower_expr(index)?),
            },

            ast::Expr::If {
                condition,
                then_branch,
                else_branch,
            } => HirExpr::If {
                condition: Box::new(self.lower_expr(condition)?),
                then_branch: Box::new(self.lower_expr(then_branch)?),
                else_branch: else_branch
                    .as_ref()
                    .map(|e| self.lower_expr(e))
                    .transpose()?
                    .map(Box::new),
            },

            ast::Expr::Match { scrutinee, arms } => HirExpr::Match {
                scrutinee: Box::new(self.lower_expr(scrutinee)?),
                arms: arms
                    .iter()
                    .map(|a| self.lower_match_arm(a))
                    .collect::<Result<Vec<_>, _>>()?,
            },

            ast::Expr::For {
                binding,
                iterable,
                body,
            } => {
                self.resolve.enter_scope(ScopeKind::Block);
                let binding_id = self.resolve.define(&binding.node);
                // Register a placeholder HirDef so that references to the loop
                // variable inside the body are resolved as HirExpr::Var(binding_id)
                // rather than being treated as builtins/globals (ModRef).
                self.defs.insert(binding_id, HirDef {
                    id: binding_id,
                    name: binding.node.clone(),
                    kind: DefKind::Let {
                        mutable: false,
                        value: HirNode::new(HirExpr::Int(0), binding.span, Type::Any),
                    },
                    span: binding.span,
                    ty: Type::Any,
                });
                let iterable_hir = self.lower_expr(iterable)?;
                let body_hir = self.lower_expr(body)?;
                self.resolve.exit_scope();

                HirExpr::For {
                    binding: binding.node.clone(),
                    binding_id,
                    iterable: Box::new(iterable_hir),
                    body: Box::new(body_hir),
                }
            }

            ast::Expr::While { condition, body } => HirExpr::While {
                condition: Box::new(self.lower_expr(condition)?),
                body: Box::new(self.lower_expr(body)?),
            },

            ast::Expr::Return(value) => HirExpr::Return(
                value
                    .as_ref()
                    .map(|v| self.lower_expr(v).map(Box::new))
                    .transpose()?,
            ),

            ast::Expr::Break => HirExpr::Break,
            ast::Expr::Continue => HirExpr::Continue,

            ast::Expr::Lambda { params, body } => {
                self.resolve.enter_scope(ScopeKind::Function);
                let params_hir = self.lower_params(params)?;
                let body_hir = self.lower_expr(body)?;
                self.resolve.exit_scope();

                HirExpr::Lambda {
                    params: params_hir,
                    body: Box::new(body_hir),
                    captures: vec![],
                }
            }

            ast::Expr::Block { statements, result } => {
                self.resolve.enter_scope(ScopeKind::Block);
                let stmts = statements
                    .iter()
                    .filter_map(|s| self.lower_stmt(&s.node, s.span).ok())
                    .collect();
                let result_hir = result
                    .as_ref()
                    .map(|r| self.lower_expr(r))
                    .transpose()?
                    .map(Box::new);
                self.resolve.exit_scope();

                HirExpr::Block {
                    stmts,
                    result: result_hir,
                }
            }

            ast::Expr::Line { points } => HirExpr::Line {
                points: points
                    .iter()
                    .map(|(t, v)| Ok((self.lower_expr(t)?, self.lower_expr(v)?)))
                    .collect::<Result<Vec<_>, _>>()?,
            },

            // A kit is a call of the `kit` built-in with each pitch followed by
            // its pad.
            ast::Expr::Kit { pads } => HirExpr::Call {
                callee: Box::new(HirNode::new(HirExpr::ModRef("kit".to_string()), expr.span, Type::Any)),
                args: pads
                    .iter()
                    .flat_map(|(pitch, pad)| [pitch, pad])
                    .map(|value| Ok(HirArg { name: None, value: self.lower_expr(value)? }))
                    .collect::<Result<Vec<_>, _>>()?,
            },

            ast::Expr::Curve { easing, points } => HirExpr::Curve {
                easing: Box::new(self.lower_expr(easing)?),
                points: points
                    .iter()
                    .map(|(t, v)| Ok((self.lower_expr(t)?, self.lower_expr(v)?)))
                    .collect::<Result<Vec<_>, _>>()?,
            },

            ast::Expr::Range {
                start,
                end,
                inclusive,
            } => HirExpr::Range {
                start: Box::new(self.lower_expr(start)?),
                end: Box::new(self.lower_expr(end)?),
                inclusive: *inclusive,
            },

            ast::Expr::With { base, overrides } => {
                // Desugar `base with { ... }` to object spread
                let base_hir = self.lower_expr(base)?;
                let overrides_hir: Vec<_> = overrides
                    .iter()
                    .map(|(n, v)| Ok((n.node.clone(), self.lower_expr(v)?)))
                    .collect::<Result<Vec<_>, _>>()?;

                HirExpr::Call {
                    callee: Box::new(HirNode::untyped(
                        HirExpr::Var(self.resolve.lookup("__with__").unwrap_or(DefId::fresh())),
                        expr.span,
                    )),
                    args: vec![
                        HirArg {
                            name: None,
                            value: base_hir,
                        },
                        HirArg {
                            name: None,
                            value: HirNode::untyped(HirExpr::Object(overrides_hir), expr.span),
                        },
                    ],
                }
            }

            ast::Expr::At { expr: e, time } => HirExpr::At {
                expr: Box::new(self.lower_expr(e)?),
                time: Box::new(self.lower_expr(time)?),
            },

            ast::Expr::DurationSuffix { expr: e, duration } => HirExpr::WithDuration {
                expr: Box::new(self.lower_expr(e)?),
                duration: Box::new(self.lower_expr(duration)?),
            },

            ast::Expr::Paren(inner) => return self.lower_expr(inner),

            ast::Expr::Error => HirExpr::Error,
        };

        Ok(HirNode::untyped(hir, expr.span))
    }

    fn lower_stmt(&mut self, item: &ast::Item, span: Span) -> Result<HirStmt, ResolveError> {
        match item {
            ast::Item::Let(decl) => {
                // When the RHS is a lambda, define the name *before* lowering the
                // body so that the closure can recursively refer to itself.  This
                // is the standard "letrec" semantic for named closures:
                //   let fib = fn(n) { if n <= 1 { n } else { fib(n-1) + fib(n-2) } }
                //
                // For all other RHS shapes, define *after* lowering so that the
                // new name does not shadow names of the same spelling already
                // visible in the enclosing scope:
                //   let len = len(arr)   ← outer `len` must be the builtin
                let is_lambda = matches!(&decl.value.node, ast::Expr::Lambda { .. });
                let (value, id) = if is_lambda {
                    let id = self.resolve.define(&decl.name.node);
                    self.defs.insert(id, HirDef {
                        id,
                        name: decl.name.node.clone(),
                        kind: DefKind::Let {
                            mutable: false,
                            value: HirNode::new(HirExpr::Int(0), decl.name.span, Type::Any),
                        },
                        span: decl.name.span,
                        ty: Type::Any,
                    });
                    let value = self.lower_expr(&decl.value)?;
                    (value, id)
                } else {
                    let value = self.lower_expr(&decl.value)?;
                    let id = self.resolve.define(&decl.name.node);
                    self.defs.insert(id, HirDef {
                        id,
                        name: decl.name.node.clone(),
                        kind: DefKind::Let {
                            mutable: false,
                            value: HirNode::new(HirExpr::Int(0), decl.name.span, Type::Any),
                        },
                        span: decl.name.span,
                        ty: Type::Any,
                    });
                    (value, id)
                };
                Ok(HirStmt::Let {
                    id,
                    name: decl.name.node.clone(),
                    mutable: false,
                    value,
                })
            }
            ast::Item::Var(decl) => {
                // Same semantics as Let — lambdas see their own name for recursion;
                // non-lambda initializers see the outer scope.
                let is_lambda = matches!(&decl.value.node, ast::Expr::Lambda { .. });
                let (value, id) = if is_lambda {
                    let id = self.resolve.define(&decl.name.node);
                    self.defs.insert(id, HirDef {
                        id,
                        name: decl.name.node.clone(),
                        kind: DefKind::Let {
                            mutable: true,
                            value: HirNode::new(HirExpr::Int(0), decl.name.span, Type::Any),
                        },
                        span: decl.name.span,
                        ty: Type::Any,
                    });
                    let value = self.lower_expr(&decl.value)?;
                    (value, id)
                } else {
                    let value = self.lower_expr(&decl.value)?;
                    let id = self.resolve.define(&decl.name.node);
                    self.defs.insert(id, HirDef {
                        id,
                        name: decl.name.node.clone(),
                        kind: DefKind::Let {
                            mutable: true,
                            value: HirNode::new(HirExpr::Int(0), decl.name.span, Type::Any),
                        },
                        span: decl.name.span,
                        ty: Type::Any,
                    });
                    (value, id)
                };
                Ok(HirStmt::Let {
                    id,
                    name: decl.name.node.clone(),
                    mutable: true,
                    value,
                })
            }
            ast::Item::Expr(e) => Ok(HirStmt::Expr(self.lower_expr(e)?)),
            ast::Item::Assign(stmt) => {
                let value = self.lower_expr(&stmt.value)?;
                match &stmt.target {
                    ast::AssignTarget::Var(name) => {
                        if let Some(id) = self.resolve.resolve(&name.node, name.span) {
                            Ok(HirStmt::Assign { id, value })
                        } else {
                            Err(ResolveError::new(format!("undefined variable: {}", name.node))
                                .with_span(name.span))
                        }
                    }
                    ast::AssignTarget::Index { object, index } => {
                        if let Some(object_id) = self.resolve.resolve(&object.node, object.span) {
                            let index_expr = self.lower_expr(index)?;
                            Ok(HirStmt::IndexAssign {
                                object_id,
                                index: index_expr,
                                value,
                            })
                        } else {
                            Err(ResolveError::new(format!("undefined variable: {}", object.node))
                                .with_span(object.span))
                        }
                    }
                    ast::AssignTarget::Prop { object, field } => {
                        if let Some(object_id) = self.resolve.resolve(&object.node, object.span) {
                            Ok(HirStmt::PropAssign {
                                object_id,
                                field: field.node.clone(),
                                value,
                            })
                        } else {
                            Err(ResolveError::new(format!("undefined variable: {}", object.node))
                                .with_span(object.span))
                        }
                    }
                }
            }
            ast::Item::Fn(decl) => {
                // A named function declared inside a block body is lowered as a
                // local variable binding whose value is a lambda.  This lets inner
                // helper functions capture variables from enclosing scopes via the
                // normal upvalue mechanism.
                //
                //   fn helper(x) { x * factor }   ← inside another fn's body
                //   ↓ equivalent to
                //   let helper = fn(x) { x * factor }
                let id = self.resolve.define(&decl.name.node);
                // Register a dummy HirDef so that references to `helper` in the
                // remainder of the block are treated as user-defined locals rather
                // than unknowns.
                self.defs.insert(id, HirDef {
                    id,
                    name: decl.name.node.clone(),
                    kind: DefKind::Let {
                        mutable: false,
                        value: HirNode::new(HirExpr::Int(0), decl.name.span, Type::Any),
                    },
                    span: decl.name.span,
                    ty: Type::Any,
                });

                // Lower the function body in a function scope so that params and
                // upvalue references are resolved correctly.
                self.resolve.enter_scope(ScopeKind::Function);
                let params = self.lower_params(&decl.params)?;
                let body = self.lower_expr(&decl.body)?;
                self.resolve.exit_scope();

                let lambda = HirNode::new(
                    HirExpr::Lambda { params, body: Box::new(body), captures: vec![] },
                    decl.name.span,
                    Type::Any,
                );
                Ok(HirStmt::Let { id, name: decl.name.node.clone(), mutable: false, value: lambda })
            }
            _ => Err(ResolveError::new("unexpected item in block").with_span(span)),
        }
    }

    fn lower_match_arm(&mut self, arm: &ast::MatchArm) -> Result<HirMatchArm, ResolveError> {
        self.resolve.enter_scope(ScopeKind::Block);
        let pattern = self.lower_match_pattern(&arm.pattern)?;
        let guard = arm
            .guard
            .as_ref()
            .map(|g| self.lower_expr(g))
            .transpose()?;
        let body = self.lower_expr(&arm.body)?;
        self.resolve.exit_scope();

        Ok(HirMatchArm {
            pattern,
            guard,
            body,
        })
    }

    fn lower_match_pattern(
        &mut self,
        pattern: &Spanned<ast::Pattern>,
    ) -> Result<HirNode<HirMatchPattern>, ResolveError> {
        let hir = match &pattern.node {
            ast::Pattern::Wildcard => HirMatchPattern::Wildcard,
            ast::Pattern::Ident(name) => {
                let id = self.resolve.define(name);
                // Register a placeholder HirDef so that references to the pattern
                // variable inside the arm body are resolved as HirExpr::Var(id)
                // rather than falling through to the ModRef (global) path.
                self.defs.insert(id, HirDef {
                    id,
                    name: name.clone(),
                    kind: DefKind::Let {
                        mutable: false,
                        value: HirNode::new(HirExpr::Int(0), pattern.span, Type::Any),
                    },
                    span: pattern.span,
                    ty: Type::Any,
                });
                HirMatchPattern::Var(id)
            }
            ast::Pattern::Literal(expr) => {
                let hir_expr = self.lower_expr(&Spanned::new((**expr).clone(), pattern.span))?;
                HirMatchPattern::Literal(Box::new(hir_expr.node))
            }
            ast::Pattern::Tuple(patterns) => HirMatchPattern::Tuple(
                patterns
                    .iter()
                    .map(|p| self.lower_match_pattern(p))
                    .collect::<Result<Vec<_>, _>>()?,
            ),
            ast::Pattern::Array(patterns) => HirMatchPattern::Array(
                patterns
                    .iter()
                    .map(|p| self.lower_match_pattern(p))
                    .collect::<Result<Vec<_>, _>>()?,
            ),
            ast::Pattern::Constructor { name, args } => {
                if let Some(id) = self.resolve.resolve(&name.node, name.span) {
                    HirMatchPattern::Constructor {
                        ctor: id,
                        args: args
                            .iter()
                            .map(|a| self.lower_match_pattern(a))
                            .collect::<Result<Vec<_>, _>>()?,
                    }
                } else {
                    return Err(
                        ResolveError::new(format!("unknown constructor: {}", name.node))
                            .with_span(name.span),
                    );
                }
            }
            ast::Pattern::Or(patterns) => {
                // Validate: variable bindings in or-patterns are ambiguous
                // (which branch matched determines which binding is live) — not yet supported.
                for p in patterns {
                    if matches!(&p.node, ast::Pattern::Ident(_)) {
                        return Err(ResolveError::new(
                            "variable bindings inside or-patterns are not yet supported; \
                             use a wildcard `_` or restructure the match arm",
                        )
                        .with_span(p.span));
                    }
                }
                HirMatchPattern::Or(
                    patterns
                        .iter()
                        .map(|p| self.lower_match_pattern(p))
                        .collect::<Result<Vec<_>, _>>()?,
                )
            }
        };

        Ok(HirNode::untyped(hir, pattern.span))
    }
}

impl Default for LowerCtx {
    fn default() -> Self {
        Self::new()
    }
}

fn lower_binary_op(op: ast::BinaryOp) -> BinaryOp {
    match op {
        ast::BinaryOp::Add => BinaryOp::Add,
        ast::BinaryOp::Sub => BinaryOp::Sub,
        ast::BinaryOp::Mul => BinaryOp::Mul,
        ast::BinaryOp::Div => BinaryOp::Div,
        ast::BinaryOp::Mod => BinaryOp::Mod,
        ast::BinaryOp::Pow => BinaryOp::Pow,
        ast::BinaryOp::Eq => BinaryOp::Eq,
        ast::BinaryOp::Ne => BinaryOp::Ne,
        ast::BinaryOp::Lt => BinaryOp::Lt,
        ast::BinaryOp::Le => BinaryOp::Le,
        ast::BinaryOp::Gt => BinaryOp::Gt,
        ast::BinaryOp::Ge => BinaryOp::Ge,
        ast::BinaryOp::And => BinaryOp::And,
        ast::BinaryOp::Or => BinaryOp::Or,
        ast::BinaryOp::NullCoalesce => BinaryOp::NullCoalesce,
        ast::BinaryOp::Arrow | ast::BinaryOp::Sequence | ast::BinaryOp::Pipe | ast::BinaryOp::Range | ast::BinaryOp::RangeInclusive | ast::BinaryOp::At | ast::BinaryOp::Modulate => {
            unreachable!("handled separately")
        }
    }
}

fn note_to_midi(note: NoteName, accidental: Option<Accidental>, octave: i8) -> u8 {
    let semitone: u8 = match note {
        NoteName::C => 0,
        NoteName::D => 2,
        NoteName::E => 4,
        NoteName::F => 5,
        NoteName::G => 7,
        NoteName::A => 9,
        NoteName::B => 11,
    };

    let adjusted = match accidental {
        Some(Accidental::Sharp) => semitone + 1,
        Some(Accidental::Flat) => semitone.saturating_sub(1),
        None => semitone,
    };

    // Widen before the arithmetic: `B9` is 131, which overflows i8, and `C-1`
    // is 0, which underflows u8 — neither fits the operand types on its own.
    let midi = (octave as i32 + 1) * 12 + adjusted as i32;
    midi.clamp(0, 127) as u8
}

fn parse_note_name(s: &str) -> Option<u8> {
    let mut chars = s.chars();
    let note = match chars.next()? {
        'C' | 'c' => 0,
        'D' | 'd' => 2,
        'E' | 'e' => 4,
        'F' | 'f' => 5,
        'G' | 'g' => 7,
        'A' | 'a' => 9,
        'B' | 'b' => 11,
        _ => return None,
    };

    let accidental = match chars.next() {
        Some('#') => 1i8,
        Some('b') => -1,
        _ => 0,
    };

    Some((note as i8 + accidental) as u8)
}

/// Extract synthesizer metadata from a HIR expression.
/// Walks the expression tree to find oscillator calls and extract waveform info.
fn extract_synth_metadata(expr: &HirExpr, nodes: &[(String, DefId, HirNode<HirExpr>)]) -> SynthMetadata {
    let mut metadata = SynthMetadata::default();
    walk_for_waveform(expr, &mut metadata);

    // Look for `amp_env = adsr(a, d, s, r)` in the node bindings
    for (name, _, node_expr) in nodes {
        if name == "amp_env" {
            if let HirExpr::Call { callee, args } = &node_expr.node {
                if let HirExpr::ModRef(fname) = &callee.node {
                    if fname == "adsr" && args.len() == 4 {
                        if let (HirExpr::Float(a), HirExpr::Float(d), HirExpr::Float(s), HirExpr::Float(r)) =
                            (&args[0].value.node, &args[1].value.node, &args[2].value.node, &args[3].value.node)
                        {
                            metadata.adsr = Some((*a, *d, *s as f32, *r));
                        }
                    }
                }
            }
        }
    }

    metadata
}

/// `left -> right` as one flat chain. An arrow into a parenthesised chain,
/// `a -> (b -> c)`, becomes `(a -> b) -> c`, so `a` feeds the first stage of
/// the inner chain and every stage stays in the signal path.
fn arrow_chain(left: HirNode<HirExpr>, right: HirNode<HirExpr>) -> HirExpr {
    match right.node {
        HirExpr::Arrow { left: inner_left, right: inner_right } => {
            let span = Span { start: left.span.start, end: inner_left.span.end };
            let head = HirNode::untyped(arrow_chain(left, *inner_left), span);
            HirExpr::Arrow { left: Box::new(head), right: inner_right }
        }
        node => HirExpr::Arrow {
            left: Box::new(left),
            right: Box::new(HirNode { node, span: right.span, ty: right.ty }),
        },
    }
}

/// Make every node binding that a chain uses as a stage behave like its
/// expression written at that place.
///
/// `node fx = lpf(80) -> adsr(...)` followed by `saw(@pitch) -> fx` becomes
/// `saw(@pitch) -> lpf(80) -> adsr(...)`, so the saw feeds the `lpf`. A stage
/// is an operand of `->`, on either side and at any depth of the chain, also
/// inside another binding. Each use gets its own copy of the stages, so
/// `saw(@pitch) -> fx -> fx` runs two filters.
///
/// A binding that is also read as a value, such as an argument of another
/// call, keeps its one instance. It may then be a stage once, where that one
/// instance gives the same sound. Any other mix is a compile error, and so is
/// a binding that uses itself as a stage.
fn inline_chain_bindings(graph: &mut HirSignalGraph) -> Result<(), ResolveError> {
    use std::collections::{HashMap, HashSet};
    let bindings: HashMap<DefId, (String, HirNode<HirExpr>)> = graph
        .nodes
        .iter()
        .chain(graph.mods.iter())
        .map(|(name, id, value)| (*id, (name.clone(), value.clone())))
        .collect();

    // Where each binding is used: as a stage, and how, or as a value.
    let mut stage_uses: HashMap<DefId, Vec<bool>> = HashMap::new();
    let mut value_uses = HirReferences::default();
    let roots: Vec<&HirNode<HirExpr>> =
        std::iter::once(&graph.output).chain(graph.nodes.iter().chain(graph.mods.iter()).map(|(_, _, v)| v)).collect();
    for root in &roots {
        let stripped = strip_stage_uses(root, &bindings, &mut stage_uses);
        collect_referenced_defs(&stripped.node, &mut value_uses);
    }

    // The bindings whose stage uses get their own copies.
    let mut inline: HashSet<DefId> = HashSet::new();
    for (id, uses) in &stage_uses {
        let (name, value) = &bindings[id];
        if !value_uses.defs.contains(id) {
            inline.insert(*id);
            continue;
        }
        let one_instance_is_right = uses.len() == 1
            && (!uses[0] || !matches!(value.node, HirExpr::Arrow { .. }));
        if !one_instance_is_right {
            return Err(ResolveError::new(format!(
                "The node `{name}` is a stage of a chain and is also read as a value. \
                 Make a separate node for each use."
            ))
            .with_span(value.span));
        }
    }
    if inline.is_empty() {
        return Ok(());
    }

    let span = graph.output.span;
    let output = std::mem::replace(&mut graph.output, HirNode::untyped(HirExpr::None, span));
    graph.output = inline_stages(output, &bindings, &inline, &mut Vec::new())?;
    for (_, _, value) in graph.nodes.iter_mut().chain(graph.mods.iter_mut()) {
        let span = value.span;
        let current = std::mem::replace(value, HirNode::untyped(HirExpr::None, span));
        *value = inline_stages(current, &bindings, &inline, &mut Vec::new())?;
    }
    Ok(())
}

/// `expr` with `f` applied to each of its direct child expressions.
///
/// The match is exhaustive, with no `_` arm, so a new `HirExpr` variant is a
/// compile error here until it is handled, and no kind of expression is
/// skipped by the walks built on it.
fn map_children(
    expr: HirNode<HirExpr>,
    f: &mut dyn FnMut(HirNode<HirExpr>) -> Result<HirNode<HirExpr>, ResolveError>,
) -> Result<HirNode<HirExpr>, ResolveError> {
    let HirNode { node, span, ty } = expr;
    let boxed = |child: Box<HirNode<HirExpr>>, f: &mut dyn FnMut(HirNode<HirExpr>) -> Result<HirNode<HirExpr>, ResolveError>| {
        f(*child).map(Box::new)
    };
    let node = match node {
        leaf @ (HirExpr::Int(_)
        | HirExpr::Float(_)
        | HirExpr::Bool(_)
        | HirExpr::None
        | HirExpr::String(_)
        | HirExpr::Pitch { .. }
        | HirExpr::Frequency(_)
        | HirExpr::Duration(_)
        | HirExpr::Decibel(_)
        | HirExpr::Ratio { .. }
        | HirExpr::Time { .. }
        | HirExpr::Key { .. }
        | HirExpr::Var(_)
        | HirExpr::CtxRef(_)
        | HirExpr::ModRef(_)
        | HirExpr::Break
        | HirExpr::Continue
        | HirExpr::Error) => leaf,
        HirExpr::Array(items) => HirExpr::Array(items.into_iter().map(&mut *f).collect::<Result<_, _>>()?),
        HirExpr::Tuple(items) => HirExpr::Tuple(items.into_iter().map(&mut *f).collect::<Result<_, _>>()?),
        HirExpr::Object(fields) => HirExpr::Object(
            fields.into_iter().map(|(name, value)| Ok((name, f(value)?))).collect::<Result<_, ResolveError>>()?,
        ),
        HirExpr::Binary { op, left, right } => HirExpr::Binary { op, left: boxed(left, f)?, right: boxed(right, f)? },
        HirExpr::Unary { op, operand } => HirExpr::Unary { op, operand: boxed(operand, f)? },
        HirExpr::Cast { expr, ty } => HirExpr::Cast { expr: boxed(expr, f)?, ty },
        HirExpr::Call { callee, args } => HirExpr::Call {
            callee: boxed(callee, f)?,
            args: args
                .into_iter()
                .map(|arg| Ok(HirArg { name: arg.name, value: f(arg.value)? }))
                .collect::<Result<_, ResolveError>>()?,
        },
        HirExpr::Member { object, field } => HirExpr::Member { object: boxed(object, f)?, field },
        HirExpr::Index { object, index } => HirExpr::Index { object: boxed(object, f)?, index: boxed(index, f)? },
        HirExpr::If { condition, then_branch, else_branch } => HirExpr::If {
            condition: boxed(condition, f)?,
            then_branch: boxed(then_branch, f)?,
            else_branch: else_branch.map(|e| boxed(e, f)).transpose()?,
        },
        HirExpr::Match { scrutinee, arms } => HirExpr::Match {
            scrutinee: boxed(scrutinee, f)?,
            arms: arms
                .into_iter()
                .map(|arm| {
                    Ok(HirMatchArm {
                        pattern: arm.pattern,
                        guard: arm.guard.map(&mut *f).transpose()?,
                        body: f(arm.body)?,
                    })
                })
                .collect::<Result<_, ResolveError>>()?,
        },
        HirExpr::For { binding, binding_id, iterable, body } => {
            HirExpr::For { binding, binding_id, iterable: boxed(iterable, f)?, body: boxed(body, f)? }
        }
        HirExpr::While { condition, body } => HirExpr::While { condition: boxed(condition, f)?, body: boxed(body, f)? },
        HirExpr::Return(value) => HirExpr::Return(value.map(|v| boxed(v, f)).transpose()?),
        HirExpr::Lambda { params, body, captures } => HirExpr::Lambda {
            params: params
                .into_iter()
                .map(|param| Ok(HirParam { default: param.default.map(&mut *f).transpose()?, ..param }))
                .collect::<Result<_, ResolveError>>()?,
            body: boxed(body, f)?,
            captures,
        },
        HirExpr::Block { stmts, result } => HirExpr::Block {
            stmts: stmts
                .into_iter()
                .map(|stmt| {
                    Ok(match stmt {
                        HirStmt::Let { id, name, mutable, value } => HirStmt::Let { id, name, mutable, value: f(value)? },
                        HirStmt::Expr(value) => HirStmt::Expr(f(value)?),
                        HirStmt::Assign { id, value } => HirStmt::Assign { id, value: f(value)? },
                        HirStmt::IndexAssign { object_id, index, value } => {
                            HirStmt::IndexAssign { object_id, index: f(index)?, value: f(value)? }
                        }
                        HirStmt::PropAssign { object_id, field, value } => {
                            HirStmt::PropAssign { object_id, field, value: f(value)? }
                        }
                    })
                })
                .collect::<Result<_, ResolveError>>()?,
            result: result.map(|r| boxed(r, f)).transpose()?,
        },
        HirExpr::Line { points } => HirExpr::Line {
            points: points.into_iter().map(|(a, b)| Ok((f(a)?, f(b)?))).collect::<Result<_, ResolveError>>()?,
        },
        HirExpr::Curve { easing, points } => HirExpr::Curve {
            easing: boxed(easing, f)?,
            points: points.into_iter().map(|(a, b)| Ok((f(a)?, f(b)?))).collect::<Result<_, ResolveError>>()?,
        },
        HirExpr::Range { start, end, inclusive } => HirExpr::Range { start: boxed(start, f)?, end: boxed(end, f)?, inclusive },
        HirExpr::Arrow { left, right } => HirExpr::Arrow { left: boxed(left, f)?, right: boxed(right, f)? },
        HirExpr::Pipe { value, transform } => HirExpr::Pipe { value: boxed(value, f)?, transform: boxed(transform, f)? },
        HirExpr::Parallel { left, right } => HirExpr::Parallel { left: boxed(left, f)?, right: boxed(right, f)? },
        HirExpr::Sequence { left, right } => HirExpr::Sequence { left: boxed(left, f)?, right: boxed(right, f)? },
        HirExpr::At { expr, time } => HirExpr::At { expr: boxed(expr, f)?, time: boxed(time, f)? },
        HirExpr::WithDuration { expr, duration } => {
            HirExpr::WithDuration { expr: boxed(expr, f)?, duration: boxed(duration, f)? }
        }
        HirExpr::FreqQualified { value, freq } => HirExpr::FreqQualified { value: boxed(value, f)?, freq: boxed(freq, f)? },
    };
    Ok(HirNode { node, span, ty })
}

/// A copy of `expr` with every binding used as a stage of a chain left out,
/// and those uses noted in `stage_uses` (`true` for the right side of an
/// arrow). A chain anywhere in `expr` counts: inside arithmetic, inside the
/// arguments of a call, inside another chain.
fn strip_stage_uses(
    expr: &HirNode<HirExpr>,
    bindings: &std::collections::HashMap<DefId, (String, HirNode<HirExpr>)>,
    stage_uses: &mut std::collections::HashMap<DefId, Vec<bool>>,
) -> HirNode<HirExpr> {
    fn walk(
        expr: HirNode<HirExpr>,
        bindings: &std::collections::HashMap<DefId, (String, HirNode<HirExpr>)>,
        stage_uses: &mut std::collections::HashMap<DefId, Vec<bool>>,
    ) -> HirNode<HirExpr> {
        if let HirExpr::Arrow { .. } = expr.node {
            let HirNode { node: HirExpr::Arrow { left, right }, span, ty } = expr else { unreachable!() };
            let mut side = |operand: HirNode<HirExpr>, on_right: bool| match &operand.node {
                HirExpr::Var(id) if bindings.contains_key(id) => {
                    stage_uses.entry(*id).or_default().push(on_right);
                    HirNode::untyped(HirExpr::None, operand.span)
                }
                _ => walk(operand, bindings, stage_uses),
            };
            let left = side(*left, false);
            let right = side(*right, true);
            return HirNode { node: HirExpr::Arrow { left: Box::new(left), right: Box::new(right) }, span, ty };
        }
        map_children(expr, &mut |child| Ok(walk(child, bindings, stage_uses)))
            .unwrap_or_else(|_| unreachable!("the walk never fails"))
    }
    walk(expr.clone(), bindings, stage_uses)
}

/// `expr` with each stage use of a binding in `inline` replaced by a copy
/// of the binding's own expression, wherever the chain is in `expr`. `path`
/// holds the bindings being copied, to catch one that uses itself.
fn inline_stages(
    expr: HirNode<HirExpr>,
    bindings: &std::collections::HashMap<DefId, (String, HirNode<HirExpr>)>,
    inline: &std::collections::HashSet<DefId>,
    path: &mut Vec<DefId>,
) -> Result<HirNode<HirExpr>, ResolveError> {
    if !matches!(expr.node, HirExpr::Arrow { .. }) {
        return map_children(expr, &mut |child| inline_stages(child, bindings, inline, path));
    }
    let HirNode { node: HirExpr::Arrow { left, right }, span, ty } = expr else { unreachable!() };
    let side = |operand: HirNode<HirExpr>, path: &mut Vec<DefId>| -> Result<HirNode<HirExpr>, ResolveError> {
        match &operand.node {
            HirExpr::Var(id) if inline.contains(id) => {
                let (name, value) = &bindings[id];
                if path.contains(id) {
                    return Err(ResolveError::new(format!("The node `{name}` uses itself as a stage of its chain."))
                        .with_span(value.span));
                }
                path.push(*id);
                let copy = inline_stages(value.clone(), bindings, inline, path);
                path.pop();
                copy
            }
            _ => inline_stages(operand, bindings, inline, path),
        }
    };
    let left = side(*left, path)?;
    let right = side(*right, path)?;
    Ok(HirNode { node: arrow_chain(left, right), span, ty })
}

/// Calls that start the part of a synth chain that processes the sum of the
/// notes, when the chain has no `adsr` stage. The VM marks the graph nodes of
/// the same calls in `VM::summed_effect_nodes`.
const SUMMED_EFFECT_CALLS: [&str; 4] = ["reverb", "delay", "reverb_mod", "delay_mod"];

/// Calls that are a synth's amplitude envelope when used as a chain stage.
const AMP_ENVELOPE_CALLS: [&str; 2] = ["adsr", "ar"];

/// `@` references that differ for every note.
const PER_NOTE_INPUTS: [&str; 3] = ["pitch", "velocity", "gate"];

/// Most paths through a synth chain's conditionals that the per-note check
/// walks. A chain with more is checked on these, and the engine refuses a
/// per-note input in the summed part when it builds the synth.
const MAX_CHAIN_PATHS: usize = 64;

/// The stages of a synth chain, in order, once for each path through its
/// conditionals. `a -> b -> c` gives `[[a, b, c]]`. A binding used as a stage
/// is replaced by its value.
fn synth_chain_paths<'a>(
    expr: &'a HirNode<HirExpr>,
    bindings: &std::collections::HashMap<DefId, &'a HirNode<HirExpr>>,
    depth: usize,
) -> Vec<Vec<&'a HirNode<HirExpr>>> {
    // Every path of `first` followed by every path of `second`.
    let then = |first: Vec<Vec<&'a HirNode<HirExpr>>>, second: Vec<Vec<&'a HirNode<HirExpr>>>| {
        let mut paths = Vec::new();
        for a in &first {
            for b in &second {
                if paths.len() < MAX_CHAIN_PATHS {
                    paths.push(a.iter().chain(b).copied().collect());
                }
            }
        }
        paths
    };
    match &expr.node {
        HirExpr::Arrow { left, right } => {
            then(synth_chain_paths(left, bindings, depth), synth_chain_paths(right, bindings, depth))
        }
        // `signal * adsr(...)` places the envelope after the signal, the same
        // as `signal -> adsr(...)`.
        HirExpr::Binary { op: BinaryOp::Mul, left, right }
            if is_envelope_call(&right.node) || is_envelope_call(&left.node) =>
        {
            let (signal, envelope) = if is_envelope_call(&right.node) { (left, right) } else { (right, left) };
            then(synth_chain_paths(signal, bindings, depth), vec![vec![&**envelope]])
        }
        // Each part of a sum is a path of its own to the stages after the sum.
        // What a part does is not a stage after the other part.
        HirExpr::Binary { op: BinaryOp::Add | BinaryOp::Sub, left, right }
            if is_chain(&left.node, bindings) || is_chain(&right.node, bindings) =>
        {
            let mut paths = synth_chain_paths(left, bindings, depth);
            paths.extend(synth_chain_paths(right, bindings, depth));
            paths.truncate(MAX_CHAIN_PATHS);
            paths
        }
        HirExpr::Unary { op: UnaryOp::Neg, operand } if is_chain(&operand.node, bindings) => {
            synth_chain_paths(operand, bindings, depth)
        }
        // Scaling a chain continues the chain: `(saw -> adsr) * 0.5`
        // is the chain's stages and then the other operand.
        HirExpr::Binary { left, right, .. } if is_chain(&left.node, bindings) || is_chain(&right.node, bindings) => {
            let (chain, other) = if is_chain(&left.node, bindings) { (left, right) } else { (right, left) };
            then(synth_chain_paths(chain, bindings, depth), vec![vec![&**other]])
        }
        HirExpr::Var(id) if depth < 16 && bindings.contains_key(id) => synth_chain_paths(bindings[id], bindings, depth + 1),
        // A block yields its result. Its statements run first and are not
        // stages.
        HirExpr::Block { result: Some(result), .. } => synth_chain_paths(result, bindings, depth),
        // A conditional yields one of its branches, so each branch adds its
        // own paths.
        HirExpr::If { then_branch, else_branch, .. } => {
            let mut paths = synth_chain_paths(then_branch, bindings, depth);
            if let Some(other) = else_branch {
                paths.extend(synth_chain_paths(other, bindings, depth));
                paths.truncate(MAX_CHAIN_PATHS);
            }
            paths
        }
        _ => vec![vec![expr]],
    }
}

/// Whether `expr` is a chain of stages: an arrow, arithmetic on a chain, or
/// a binding.
fn is_chain(expr: &HirExpr, bindings: &std::collections::HashMap<DefId, &HirNode<HirExpr>>) -> bool {
    match expr {
        HirExpr::Arrow { .. } => true,
        HirExpr::Var(id) => bindings.contains_key(id),
        HirExpr::Binary { left, right, .. } => is_chain(&left.node, bindings) || is_chain(&right.node, bindings),
        HirExpr::Unary { op: UnaryOp::Neg, operand } => is_chain(&operand.node, bindings),
        _ => false,
    }
}

/// Whether `expr` is a call of `adsr` or `ar`.
fn is_envelope_call(expr: &HirExpr) -> bool {
    synth_stage_call(expr).is_some_and(|call| AMP_ENVELOPE_CALLS.contains(&call))
}

/// The function a chain stage calls, as in `lpf` for `lpf(800)`.
fn synth_stage_call(stage: &HirExpr) -> Option<&str> {
    match stage {
        HirExpr::Call { callee, .. } => match &callee.node {
            HirExpr::ModRef(name) => Some(name.as_str()),
            _ => None,
        },
        _ => None,
    }
}

/// Check the rule of a synth chain: the chain is per note up to and including
/// its `adsr` stage, and the stages after it process the sum of the notes.
/// Without an `adsr` stage, the summed part starts at the first `reverb` or
/// `delay`. The summed part runs once for all notes, so it cannot use a
/// per-note input such as `@velocity`.
fn check_synth_chain(
    synth: &str,
    graph: &HirSignalGraph,
    per_note_defs: &std::collections::HashMap<DefId, String>,
) -> Result<(), ResolveError> {
    let bindings: std::collections::HashMap<DefId, &HirNode<HirExpr>> = graph
        .nodes
        .iter()
        .chain(graph.mods.iter())
        .map(|(_, id, value)| (*id, value))
        .collect();

    // The per-note inputs each binding uses, directly or through other bindings.
    let mut binding_inputs: std::collections::HashMap<DefId, std::collections::BTreeSet<String>> =
        std::collections::HashMap::new();
    let direct: Vec<(DefId, HirReferences)> = bindings
        .iter()
        .map(|(id, value)| {
            let mut refs = HirReferences::default();
            collect_referenced_defs(&value.node, &mut refs);
            (*id, refs)
        })
        .collect();
    loop {
        let mut changed = false;
        for (id, refs) in &direct {
            let mut inputs = per_note_inputs(refs, per_note_defs);
            for def in &refs.defs {
                if let Some(more) = binding_inputs.get(def) {
                    inputs.extend(more.iter().cloned());
                }
            }
            if binding_inputs.get(id) != Some(&inputs) {
                binding_inputs.insert(*id, inputs);
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }

    // A conditional yields one of its branches, so the check runs on every
    // path through the conditionals.
    for stages in synth_chain_paths(&graph.output, &bindings, 0) {
        let envelopes: Vec<usize> = stages
            .iter()
            .enumerate()
            .filter(|(_, stage)| synth_stage_call(&stage.node).is_some_and(|c| AMP_ENVELOPE_CALLS.contains(&c)))
            .map(|(i, _)| i)
            .collect();
        if envelopes.len() > 1 {
            return Err(ResolveError::new(format!(
                "Synth `{synth}` has more than one adsr stage. Keep one."
            )));
        }
        if !envelopes.is_empty() && graph.nodes.iter().any(|(name, _, _)| name == "amp_env") {
            return Err(ResolveError::new(format!(
                "Synth `{synth}` has an adsr stage and an amp_env binding. Keep one of them."
            )));
        }

        let (split, boundary, after) = match envelopes.first() {
            Some(&i) => (i + 1, synth_stage_call(&stages[i].node).unwrap_or("adsr"), true),
            None => match stages
                .iter()
                .position(|stage| synth_stage_call(&stage.node).is_some_and(|c| SUMMED_EFFECT_CALLS.contains(&c)))
            {
                Some(i) => (i, synth_stage_call(&stages[i].node).unwrap_or("reverb"), false),
                None => continue,
            },
        };

        for stage in &stages[split..] {
            let mut refs = HirReferences::default();
            collect_referenced_defs(&stage.node, &mut refs);
            let mut inputs = per_note_inputs(&refs, per_note_defs);
            for def in &refs.defs {
                if let Some(more) = binding_inputs.get(def) {
                    inputs.extend(more.iter().cloned());
                }
            }
            if let Some(input) = inputs.iter().next() {
                let name = synth_stage_call(&stage.node).map_or("this stage".to_string(), |call| format!("`{call}`"));
                let message = if after {
                    format!(
                        "In synth `{synth}`, the stages after `{boundary}` process all notes together, \
                         so {name} cannot use @{input}. Move it before `{boundary}`."
                    )
                } else {
                    format!(
                        "In synth `{synth}`, the stages from `{boundary}` on process all notes together, \
                         so {name} cannot use @{input}. Move it before `{boundary}`."
                    )
                };
                return Err(ResolveError::new(message).with_span(stage.span));
            }
        }
    }
    Ok(())
}

/// The per-note inputs `refs` uses directly: `@pitch`, `@velocity` and
/// `@gate`, written as context references in a synth or as the instrument's
/// own bindings of those names.
fn per_note_inputs(
    refs: &HirReferences,
    per_note_defs: &std::collections::HashMap<DefId, String>,
) -> std::collections::BTreeSet<String> {
    let mut inputs: std::collections::BTreeSet<String> = refs
        .ctx
        .iter()
        .filter(|name| PER_NOTE_INPUTS.contains(&name.as_str()))
        .cloned()
        .collect();
    inputs.extend(refs.defs.iter().filter_map(|def| per_note_defs.get(def).cloned()));
    inputs
}

/// Synth-body bindings the engine reads by *name* rather than through the `out`
/// expression. A binding named one of these is live even though nothing
/// references it — see `extract_synth_metadata`.
const ENGINE_READ_BINDINGS: [&str; 1] = ["amp_env"];

/// The bindings and `@` references used inside an expression.
#[derive(Default)]
struct HirReferences {
    defs: std::collections::HashSet<DefId>,
    /// Names of `@` references, without the `@`: `pitch`, `velocity`.
    ctx: std::collections::HashSet<String>,
}

/// Collect every [`DefId`] and `@` reference used anywhere inside `expr`.
///
/// The match is deliberately **exhaustive** — no `_` arm. A binding is reported
/// as unused when its `DefId` is absent here, so a variant this walker forgot to
/// descend into would reject *valid* code. Making a new `HirExpr` variant a
/// compile error is the only way to keep that from happening quietly.
fn collect_referenced_defs(expr: &HirExpr, out: &mut HirReferences) {
    macro_rules! walk {
        ($e:expr) => {
            collect_referenced_defs(&$e.node, out)
        };
    }
    match expr {
        HirExpr::Var(id) => {
            out.defs.insert(*id);
        }

        HirExpr::CtxRef(name) => {
            out.ctx.insert(name.clone());
        }

        // Leaves: nothing to descend into.
        HirExpr::Int(_)
        | HirExpr::Float(_)
        | HirExpr::Bool(_)
        | HirExpr::None
        | HirExpr::String(_)
        | HirExpr::Pitch { .. }
        | HirExpr::Frequency(_)
        | HirExpr::Duration(_)
        | HirExpr::Decibel(_)
        | HirExpr::Ratio { .. }
        | HirExpr::Time { .. }
        | HirExpr::Key { .. }
        | HirExpr::ModRef(_)
        | HirExpr::Break
        | HirExpr::Continue
        | HirExpr::Error => {}

        HirExpr::Array(items) | HirExpr::Tuple(items) => {
            for item in items {
                walk!(item);
            }
        },
        HirExpr::Object(fields) => {
            for (_, v) in fields {
                walk!(v);
            }
        },

        HirExpr::Binary { left, right, .. }
        | HirExpr::Arrow { left, right }
        | HirExpr::Parallel { left, right }
        | HirExpr::Sequence { left, right } => {
            walk!(left);
            walk!(right);
        }
        HirExpr::Unary { operand, .. } => walk!(operand),
        HirExpr::Cast { expr, .. } => walk!(expr),
        HirExpr::Call { callee, args } => {
            walk!(callee);
            for a in args {
                walk!(&a.value);
            }
        }
        HirExpr::Member { object, .. } => walk!(object),
        HirExpr::Index { object, index } => {
            walk!(object);
            walk!(index);
        }

        HirExpr::If { condition, then_branch, else_branch } => {
            walk!(condition);
            walk!(then_branch);
            if let Some(e) = else_branch {
                walk!(e);
            }
        }
        HirExpr::Match { scrutinee, arms } => {
            walk!(scrutinee);
            for arm in arms {
                if let Some(g) = &arm.guard {
                    walk!(g);
                }
                walk!(&arm.body);
            }
        }
        HirExpr::For { iterable, body, .. } => {
            walk!(iterable);
            walk!(body);
        }
        HirExpr::While { condition, body } => {
            walk!(condition);
            walk!(body);
        }
        HirExpr::Return(value) => {
            if let Some(e) = value {
                walk!(e);
            }
        }
        HirExpr::Lambda { body, captures, .. } => {
            out.defs.extend(captures.iter().copied());
            walk!(body);
        }
        HirExpr::Block { stmts, result } => {
            for stmt in stmts {
                match stmt {
                    HirStmt::Let { value, .. } | HirStmt::Expr(value) => walk!(value),
                    HirStmt::Assign { id, value } => {
                        out.defs.insert(*id);
                        walk!(value);
                    }
                    HirStmt::IndexAssign { object_id, index, value } => {
                        out.defs.insert(*object_id);
                        walk!(index);
                        walk!(value);
                    }
                    HirStmt::PropAssign { object_id, value, .. } => {
                        out.defs.insert(*object_id);
                        walk!(value);
                    }
                }
            }
            if let Some(e) = result {
                walk!(e);
            }
        }

        HirExpr::Line { points } => {
            for (t, v) in points {
                walk!(t);
                walk!(v);
            }
        }
        HirExpr::Curve { easing, points } => {
            walk!(easing);
            for (t, v) in points {
                walk!(t);
                walk!(v);
            }
        }
        HirExpr::Range { start, end, .. } => {
            walk!(start);
            walk!(end);
        }

        HirExpr::Pipe { value, transform } => {
            walk!(value);
            walk!(transform);
        }
        HirExpr::At { expr, time } => {
            walk!(expr);
            walk!(time);
        }
        HirExpr::WithDuration { expr, duration } => {
            walk!(expr);
            walk!(duration);
        }
        HirExpr::FreqQualified { value, freq } => {
            walk!(value);
            walk!(freq);
        }
    }
}

/// Recursively walk an expression tree looking for oscillator calls.
fn walk_for_waveform(expr: &HirExpr, metadata: &mut SynthMetadata) {
    match expr {
        // Check for oscillator function calls by looking at ModRef (builtin names)
        HirExpr::Call { callee, .. } => {
            if let HirExpr::ModRef(name) = &callee.node {
                match name.as_str() {
                    "sine" => metadata.waveform = Some(WaveformKind::Sine),
                    "saw" => metadata.waveform = Some(WaveformKind::Saw),
                    "square" => metadata.waveform = Some(WaveformKind::Square),
                    "triangle" => metadata.waveform = Some(WaveformKind::Triangle),
                    _ => {}
                }
            }
            // Also walk callee in case it's a nested call
            walk_for_waveform(&callee.node, metadata);
        }
        // The left operand of a chain or an operation is where the source
        // usually sits, so it comes first.
        HirExpr::Arrow { left, right }
        | HirExpr::Parallel { left, right }
        | HirExpr::Binary { left, right, .. }
        | HirExpr::Pipe { value: left, transform: right } => {
            walk_for_waveform(&left.node, metadata);
            if metadata.waveform.is_none() {
                walk_for_waveform(&right.node, metadata);
            }
        }
        HirExpr::Block { result: Some(result), .. } => {
            walk_for_waveform(&result.node, metadata);
        }
        _ => {}
    }
}

/// The value of the setting `key`, when the block sets it.
fn setting<'s>(settings: &'s [ast::Setting], key: &str) -> Option<&'s ast::Expr> {
    settings.iter().find(|s| s.key.node == key).map(|s| &s.value.node)
}

/// The settings of a track declaration. The parser has checked their values.
fn track_settings(settings: &[ast::Setting]) -> crate::vm::value::TrackSettings {
    let on = |key: &str| matches!(setting(settings, key), Some(ast::Expr::Bool(true)));
    crate::vm::value::TrackSettings {
        mute: on("mute"),
        solo: on("solo"),
        solo_safe: on("solo_safe"),
        bypass: on("bypass"),
        group: match setting(settings, "group") {
            Some(ast::Expr::Ident(name)) => Some(name.clone()),
            _ => None,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_note_to_midi() {
        assert_eq!(note_to_midi(NoteName::C, None, 4), 60);
        assert_eq!(note_to_midi(NoteName::A, None, 4), 69);
        assert_eq!(note_to_midi(NoteName::C, Some(Accidental::Sharp), 4), 61);
        assert_eq!(note_to_midi(NoteName::B, Some(Accidental::Flat), 4), 70);
    }

    #[test]
    fn test_lower_ctx() {
        let ctx = LowerCtx::new();
        assert!(ctx.resolve.lookup("saw").is_some());
    }

    fn lower(source: &str) -> Result<HirProgram, Vec<ResolveError>> {
        let parsed = crate::parser::Parser::parse(source);
        assert!(parsed.errors.is_empty(), "the program must parse: {:?}", parsed.errors);
        LowerCtx::new().lower_program(&parsed.ast.unwrap())
    }

    fn exports(program: &HirProgram) -> Vec<&ExportKind> {
        program
            .items
            .iter()
            .filter_map(|item| match item {
                HirItem::Export(export) => Some(&export.kind),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn an_export_of_a_definition_refers_to_it() {
        let program = lower("let tempo = 120\nexport tempo\nexport master").unwrap();
        let exports = exports(&program);
        assert!(matches!(exports[..], [ExportKind::Named { name, .. }, ExportKind::Master] if name == "tempo"));
    }

    #[test]
    fn an_export_of_an_undefined_name_is_an_error() {
        let errors = lower("export nothing_here").unwrap_err();
        assert!(errors.iter().any(|e| e.message.contains("cannot export undefined: nothing_here")), "{errors:?}");
    }
}

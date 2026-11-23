//! HIR to bytecode emission for Lovelace.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use super::bytecode::OpCode;
use super::CompileError;
use crate::audio::{
    NoteExpression, NoteExpressionCurve, NoteExpressionPoint, NoteExpressionRange, NoteExpressionRate,
    PeriodicNoteExpression,
};
use crate::hir::{
    BinaryOp, DefId, DefKind, DurationLiteral, HirArg, HirDef, HirExpr, HirItem, HirMatchPattern,
    HirNode, HirPattern, HirPatternElement, HirProgram, HirStmt, HirSynth, UnaryOp,
};
use crate::vm::value::DurationRepr;
use crate::vm::{Chunk, Value};

/// Describes how a captured upvalue is resolved.
#[derive(Debug, Clone)]
struct UpvalueDesc {
    /// If true, captures a local from the immediately enclosing function.
    /// If false, captures an upvalue from the enclosing function.
    is_local: bool,
    /// The index of the local or upvalue in the enclosing function.
    index: u8,
}

/// Compiler state.
pub struct Compiler {
    /// Current chunk being compiled.
    chunk: Chunk,
    /// Local variables in scope.
    locals: Vec<Local>,
    /// Current scope depth.
    scope_depth: u32,
    /// Mapping from DefId to local slot or global name.
    def_slots: HashMap<DefId, VarLocation>,
    /// Constants already added (for deduplication).
    constant_cache: HashMap<ConstantKey, u16>,
    /// Mapping from DefId to name for builtins (to emit GetGlobal).
    builtin_names: HashMap<DefId, String>,
    /// Mapping from context variable names to local slots (for synth/instrument bodies).
    /// When inside a synth, @pitch becomes a local lookup instead of context lookup.
    ctx_to_local: HashMap<String, u16>,
    /// Upvalue descriptors for the current function being compiled.
    upvalues: Vec<UpvalueDesc>,
    /// Stack of parent locals (pushed when entering a nested function).
    parent_locals: Vec<Vec<Local>>,
    /// Stack of parent upvalue descriptors.
    parent_upvalues: Vec<Vec<UpvalueDesc>>,
    /// Patterns currently being expanded via reference — used to detect cycles
    /// like `pattern a = b` / `pattern b = a` before they blow the stack.
    expanding_patterns: HashSet<DefId>,
    /// Stack of active loop contexts for `break`/`continue` codegen.
    loop_contexts: Vec<LoopContext>,
    /// The values the current frame's code has pushed and not used yet.
    operands: OperandDepth,
    /// The operand depth where each open scope began.
    scope_operands: Vec<Option<u32>>,
    /// The parameters of every `instrument` definition, imported ones too.
    /// A call to an instrument inside a synth or instrument body passes the
    /// caller's `@pitch`, `@gate` and `@velocity`, then these by name.
    instrument_params: HashMap<DefId, Vec<crate::hir::HirParam>>,
}

/// Location of a variable.
#[derive(Debug, Clone)]
enum VarLocation {
    Local(u16),
    Global(String),
    Upvalue(u16),
}

/// A local variable.
#[derive(Debug, Clone)]
struct Local {
    _name: String,
    depth: u32,
    def_id: Option<DefId>,
    _is_captured: bool,
}

/// Where a frame's `ReserveLocals` instruction is, and how many slots the
/// call itself fills.
struct FrameStart {
    operand: usize,
    filled_by_call: u16,
    /// The operand count of the frame whose code was being compiled before.
    outer_operands: OperandDepth,
}

/// Counts the values the code of one frame has pushed and not used yet.
/// They sit above the frame's local slots. A `break` or `continue` pops the
/// ones pushed since its loop began, and an expression must leave exactly one.
///
/// The count follows the instructions as they are emitted, so it holds for
/// every way of compiling an expression.
#[derive(Default)]
struct OperandDepth {
    /// `None` where no code can run: after a jump, a loop back or a return,
    /// until a forward jump lands.
    depth: Option<u32>,
    /// The depth at each forward jump that is not patched yet, keyed by the
    /// position of the jump's operand.
    jumps: HashMap<usize, Option<u32>>,
    /// The instruction whose operand bytes are still to come, how many it
    /// has, and the bytes so far.
    partial: Option<(OpCode, usize, Vec<u8>)>,
}

impl OperandDepth {
    fn new_frame() -> Self {
        Self { depth: Some(0), ..Self::default() }
    }

    /// Follow one emitted byte.
    fn track(&mut self, byte: u8) {
        let (op, operands) = match self.partial.take() {
            Some((op, need, mut bytes)) => {
                bytes.push(byte);
                // A closure's third byte is its capture count, and each
                // capture adds two bytes.
                let need = if op == OpCode::Closure && bytes.len() == 3 {
                    3 + 2 * bytes[2] as usize
                } else {
                    need
                };
                if bytes.len() < need {
                    self.partial = Some((op, need, bytes));
                    return;
                }
                (op, bytes)
            }
            None => {
                let op = OpCode::try_from(byte)
                    .unwrap_or_else(|b| panic!("the compiler emitted the unknown instruction {b}"));
                let need = operand_len(op);
                if need > 0 {
                    self.partial = Some((op, need, Vec::with_capacity(need)));
                    return;
                }
                (op, Vec::new())
            }
        };
        let Some(depth) = self.depth else { return };
        self.depth = stack_effect(op, &operands).map(|(pops, pushes)| {
            debug_assert!(
                depth >= pops,
                "`{op:?}` pops {pops} values, and the frame has only {depth} above its locals"
            );
            depth.saturating_sub(pops) + pushes
        });
    }

    /// Code where a forward jump lands is reached with the depth the jump had.
    fn land(&mut self, at_jump: Option<u32>) {
        match (self.depth, at_jump) {
            (None, at) => self.depth = at,
            (Some(here), Some(at)) => debug_assert_eq!(
                here, at,
                "a jump lands with {at} values above the locals, and the code before it has {here}"
            ),
            (Some(_), None) => {}
        }
    }
}

/// The number of operand bytes after an instruction. A closure has more
/// after these, one pair per capture.
fn operand_len(op: OpCode) -> usize {
    use OpCode::*;
    match op {
        Const | Slide | CloseUpvalue | ReserveLocals | CloseLocals | GetLocal | SetLocal
        | GetUpvalue | SetUpvalue | Call | MakeDuration => 1,
        ConstLong | GetGlobal | GetNative | SetGlobal | DefineGlobal | GetCtx | Jump
        | JumpIfFalse | JumpIfTrue | JumpIfNone | Loop | MakeArray | MakeObject | MakePattern
        | MakeSong | SetContext | GetProperty | SetProperty | MakeLineEnvelope
        | MakeCurveEnvelope => 2,
        Closure | SetTrackSettings | DefineGroup => 3,
        _ => 0,
    }
}

/// How many values an instruction pops and pushes, or `None` when the code
/// right after it cannot run. `ReserveLocals` counts as neither: its values
/// are the frame's local slots, below every operand.
fn stack_effect(op: OpCode, operands: &[u8]) -> Option<(u32, u32)> {
    use OpCode::*;
    let byte = || operands[0] as u32;
    let wide = || ((operands[0] as u32) << 8) | operands[1] as u32;
    Some(match op {
        Jump | Loop | Return => return Option::None,
        Const | ConstLong | GetLocal | GetUpvalue | GetGlobal | GetNative | GetCtx | Closure
        | None | True | False => (0, 1),
        Pop | DefineGlobal | SetContext => (1, 0),
        Dup => (1, 2),
        Slide => (byte() + 1, 1),
        CloseUpvalue | ReserveLocals | CloseLocals | SetLocal | SetUpvalue | SetGlobal
        | JumpIfFalse | JumpIfTrue | JumpIfNone | PushContext | PopContext => (0, 0),
        Neg | Not | MakeDuration | MakeSection | Print | CastToFloat | CastToInt
        | CastToString | CastToBool | GetProperty | MakeBus | MakeMaster | SetTrackSettings => (1, 1),
        DefineGroup => (1, 0),
        Add | Sub | Mul | Div | Mod | Pow | Eq | Ne | Lt | Le | Gt | Ge | And | Or | Arrow
        | Pipe | Sequence | Parallel | MakePitch | MakeRatio | MakeTrack | GetIndex
        | SetProperty | SetDuration | Schedule | SetBusEffects | SetBusInputs | SendToBus
        | RegisterMasterFX => (2, 1),
        MakeTrackWithEffects | SetIndex | MakeModulatedParam => (3, 1),
        MakeDuck => (5, 1),
        Call => (byte() + 1, 1),
        MakeArray | MakePattern => (wide(), 1),
        MakeObject | MakeSong | MakeLineEnvelope => (2 * wide(), 1),
        MakeCurveEnvelope => (2 * wide() + 1, 1),
    })
}

/// Active loop context for break/continue patching.
struct LoopContext {
    /// Code position of the loop's condition check (target for `continue`).
    loop_start: usize,
    /// Number of locals when the loop began. `break` and `continue` close the
    /// upvalues of the locals after it.
    locals_len: usize,
    /// The operand depth when the loop began. `break` and `continue` pop the
    /// values above it.
    operand_depth: Option<u32>,
    /// Placeholder offsets for `break` forward-jumps; patched to the loop exit.
    break_jumps: Vec<usize>,
    /// For a `for` loop, placeholder offsets for `continue` forward-jumps,
    /// patched to the step that moves to the next element. A `while` loop
    /// has none: its `continue` jumps back to `loop_start`.
    continue_jumps: Option<Vec<usize>>,
}

/// Key for constant deduplication.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum ConstantKey {
    Int(i64),
    String(String),
}

/// Attempt to fold a default parameter expression to a compile-time `Value`.
///
/// Only literal expressions are supported; anything involving function calls,
/// variable references, or arithmetic returns `None`, which tells the runtime
/// to treat the slot as `Value::None` when not provided.
fn const_fold_default(expr: &HirExpr) -> Option<Value> {
    match expr {
        HirExpr::Int(n) => Some(Value::Int(*n)),
        HirExpr::Float(f) => Some(Value::Float(*f)),
        HirExpr::Bool(b) => Some(Value::Bool(*b)),
        HirExpr::None => Some(Value::None),
        HirExpr::String(s) => Some(Value::String(s.as_str().into())),
        _ => None,
    }
}

impl Compiler {
    pub fn new() -> Self {
        Self {
            chunk: Chunk::new("<main>"),
            locals: Vec::new(),
            scope_depth: 0,
            def_slots: HashMap::new(),
            constant_cache: HashMap::new(),
            builtin_names: HashMap::new(),
            ctx_to_local: HashMap::new(),
            upvalues: Vec::new(),
            parent_locals: Vec::new(),
            parent_upvalues: Vec::new(),
            expanding_patterns: HashSet::new(),
            loop_contexts: Vec::new(),
            operands: OperandDepth::new_frame(),
            scope_operands: Vec::new(),
            instrument_params: HashMap::new(),
        }
    }

    /// Compile a HIR program to a bytecode chunk.
    pub fn compile_program(&mut self, program: &HirProgram) -> Result<Chunk, CompileError> {
        // Register all *top-level* definitions in `builtin_names` so that any
        // `HirExpr::Var(id)` that lacks a `def_slots` entry can fall back to
        // a `GetGlobal(name)` instruction rather than emitting `OpCode::None`.
        //
        // Only top-level defs (those appearing as HirItem::Def in program.items) become
        // globals via DefineGlobal.  Block-scoped defs (locals, parameters, inner
        // function defs) must NOT be in builtin_names — their Var(id) references must
        // go through the upvalue-capture path inside nested functions.
        //
        // This covers three cases:
        //  1. Native builtins: defs whose kind is the Error placeholder (registered in
        //     the VM at runtime, not compiled here).
        //  2. Top-level function/synth/etc. defs: forward references from inside function
        //     bodies (mutual recursion) must resolve to GetGlobal.
        //  3. Top-level let/var/const defs: `let len = len(arr)` — the first pass pre-
        //     registers `len` in the resolver, so when the RHS `len(arr)` is lowered it
        //     sees Var(len_id) instead of ModRef("len").  Without this entry, codegen
        //     would fall through to OpCode::None; with it, GetGlobal("len") resolves the
        //     *native* `len` correctly because DefineGlobal for the new binding hasn't
        //     run yet.
        let top_level_ids: std::collections::HashSet<DefId> = program.items.iter()
            .filter_map(|item| if let HirItem::Def(id) = item { Some(*id) } else { None })
            .collect();
        for (id, def) in &program.defs {
            let is_native_placeholder = matches!(def.kind, DefKind::Const(HirNode { node: HirExpr::Error, .. }));
            if is_native_placeholder || top_level_ids.contains(id) {
                self.builtin_names.insert(*id, def.name.clone());
            }
        }

        for (id, def) in &program.defs {
            if let DefKind::Instrument(inst) = &def.kind {
                self.instrument_params.insert(*id, inst.params.clone());
            }
        }

        // The main frame's slot 0 holds its own closure, as in every frame.
        self.add_local("", None);
        let frame = self.begin_frame(0);

        // Compile all items
        for item in &program.items {
            self.compile_item(item, program)?;
        }

        // Emit return at end
        self.emit_byte(OpCode::None as u8, 0);
        self.emit_byte(OpCode::Return as u8, 0);
        self.finish_frame(frame)?;
        self.locals.clear();

        Ok(std::mem::replace(&mut self.chunk, Chunk::new("<main>")))
    }

    fn compile_item(&mut self, item: &HirItem, program: &HirProgram) -> Result<(), CompileError> {
        match item {
            HirItem::Def(def_id) => {
                if let Some(def) = program.defs.get(def_id) {
                    self.compile_def(def, program)?;
                }
            }
            HirItem::Import(_) => {
                // Imports are handled at an earlier stage
            }
            HirItem::Export(_) => {
                // Exports are metadata, don't generate code
            }
            HirItem::Expr(expr) => {
                // Top-level expression statement (like `play(demo)`)
                let line = expr.span.start.line;
                self.compile_expr(&expr.node, line)?;
                // Pop the result (expression statement discards its value)
                self.emit_byte(OpCode::Pop as u8, line);
            }
        }
        Ok(())
    }

    fn compile_def(&mut self, def: &HirDef, program: &HirProgram) -> Result<(), CompileError> {
        let line = def.span.start.line;

        match &def.kind {
            DefKind::Const(expr) | DefKind::Let { value: expr, .. } => {
                // Compile the value expression
                self.compile_expr(&expr.node, line)?;

                // Define as global (top-level)
                if self.scope_depth == 0 {
                    let name_idx = self.add_string_constant(&def.name);
                    self.emit_byte(OpCode::DefineGlobal as u8, line);
                    self.emit_u16(name_idx, line);
                    self.def_slots
                        .insert(def.id, VarLocation::Global(def.name.clone()));
                } else {
                    // Local variable
                    let slot = self.store_new_local(&def.name, Some(def.id), line);
                    self.def_slots.insert(def.id, VarLocation::Local(slot));
                }
            }

            DefKind::Ctx { value, .. } => {
                // Keep the global binding available to expressions, and also
                // establish the musical context for declarations (including
                // envelope duration literals) that follow it.
                self.compile_expr(&value.node, line)?;
                let name_idx = self.add_string_constant(&def.name);
                self.emit_byte(OpCode::Dup as u8, line);
                self.emit_byte(OpCode::SetContext as u8, line);
                self.emit_u16(name_idx, line);
                self.emit_byte(OpCode::DefineGlobal as u8, line);
                self.emit_u16(name_idx, line);
                self.def_slots
                    .insert(def.id, VarLocation::Global(def.name.clone()));
            }

            DefKind::Function(func) => {
                // Pre-register the function's name as a global *before* compiling
                // its body so that self-references inside the body (recursion) emit
                // `GetGlobal "<name>"` rather than resolving to None.  The
                // `DefineGlobal` opcode below is what actually assigns the value at
                // runtime, which always executes before the function is ever called.
                self.def_slots
                    .insert(def.id, VarLocation::Global(def.name.clone()));

                // Compile function as a closure (leaves value on stack)
                self.compile_function(&def.name, &func.params, &func.body, line)?;
                let name_idx = self.add_string_constant(&def.name);
                self.emit_byte(OpCode::DefineGlobal as u8, line);
                self.emit_u16(name_idx, line);
            }

            DefKind::Pattern(pat) => {
                // Special case: pattern body is a (possibly chained) top-level
                // pipeline transform (`pattern X = a |> t1 |> t2 …`).
                //
                // Transform nodes don't fit the events-on-stack model — each one
                // needs a whole Pattern value to operate on.  We walk the chain
                // from innermost to outermost:
                //   1. Compile the innermost non-Transform pattern → push events
                //   2. Emit MakePattern to wrap those events into a Pattern value
                //   3. For each Transform layer (inside-out order), compile the
                //      transform expression and emit Arrow to apply it.
                //
                // This correctly handles any depth of chaining, e.g.:
                //   pattern pt = base |> transpose(12) |> volume(0.5)
                if pat.elements.len() == 1 {
                    if matches!(&pat.elements[0].node, HirPatternElement::Transform { .. }) {
                        // Collect the chain of transforms (innermost first after
                        // peeling the nested Transform wrapper).
                        let mut transforms_innermost_first = Vec::new();
                        let mut current = &pat.elements[0].node;
                        let mut followed_references = HashSet::new();
                        loop {
                            if let HirPatternElement::Transform { pattern: inner, transform } = current {
                                transforms_innermost_first.push(transform);
                                current = &inner.node;
                                continue;
                            }
                            // A transformed pattern can itself reference another
                            // transformed pattern (`p |> swing`, then `ps |>
                            // quantize`). Inline that single-element pipeline so
                            // neither layer is dropped at the reference boundary.
                            let HirPatternElement::Reference(id) = current else {
                                break;
                            };
                            if !followed_references.insert(*id) {
                                break;
                            }
                            let Some(DefKind::Pattern(target)) =
                                program.defs.get(id).map(|def| &def.kind)
                            else {
                                break;
                            };
                            if target.elements.len() != 1
                                || !matches!(target.elements[0].node, HirPatternElement::Transform { .. })
                            {
                                break;
                            }
                            current = &target.elements[0].node;
                        }
                        // `current` is now the innermost non-Transform element.
                        // `transforms_innermost_first` holds transforms outermost-first
                        // (last-pushed = innermost transform in the chain).
                        // We need them innermost-first for correct application order:
                        transforms_innermost_first.reverse();

                        // Note-local expression is compiled into each event;
                        // ordinary transforms still operate on the completed
                        // Pattern value. Partitioning the same source-ordered
                        // chain preserves both instead of letting the presence
                        // of bend/vibrato/tremolo disable transpose, swing, etc.
                        let mut expression = NoteExpression::default();
                        let mut pattern_transforms = Vec::new();
                        for transform in transforms_innermost_first {
                            if let Some(next) =
                                self.with_note_transform(expression.clone(), &transform.node, program)
                            {
                                expression = next;
                            } else {
                                pattern_transforms.push(transform);
                            }
                        }

                        self.expanding_patterns.insert(def.id);
                        let mut current_offset = 0.0;
                        let inner_count = self.compile_pattern_element_with_expression(
                            current,
                            &mut current_offset,
                            program,
                            line,
                            expression.clone(),
                        )?;
                        self.expanding_patterns.remove(&def.id);
                        self.emit_byte(OpCode::MakePattern as u8, line);
                        self.emit_u16(inner_count as u16, line);

                        // Apply each transform layer in order (innermost first).
                        for transform in pattern_transforms {
                            self.compile_expr(&transform.node, line)?;
                            self.emit_byte(OpCode::Arrow as u8, line);
                        }

                        let name_idx = self.add_string_constant(&def.name);
                        self.emit_byte(OpCode::DefineGlobal as u8, line);
                        self.emit_u16(name_idx, line);
                        self.def_slots
                            .insert(def.id, VarLocation::Global(def.name.clone()));
                        return Ok(());
                    }
                }

                self.expanding_patterns.insert(def.id);
                let event_count = self.compile_pattern(&pat, program, line)?;
                self.expanding_patterns.remove(&def.id);
                self.emit_byte(OpCode::MakePattern as u8, line);
                self.emit_u16(event_count as u16, line);

                let name_idx = self.add_string_constant(&def.name);
                self.emit_byte(OpCode::DefineGlobal as u8, line);
                self.emit_u16(name_idx, line);
                self.def_slots
                    .insert(def.id, VarLocation::Global(def.name.clone()));
            }

            DefKind::Synth(synth) => {
                self.compile_synth(&synth, &def.name, line)?;

                let name_idx = self.add_string_constant(&def.name);
                self.emit_byte(OpCode::DefineGlobal as u8, line);
                self.emit_u16(name_idx, line);
                self.def_slots
                    .insert(def.id, VarLocation::Global(def.name.clone()));
            }

            DefKind::Track(track) => {
                // Load instrument reference
                self.compile_expr(&track.instrument.node, track.instrument.span.start.line)?;
                // Load pattern reference
                self.compile_expr(&track.pattern.node, track.pattern.span.start.line)?;

                // Check if track has effects
                if let Some(effects) = &track.effects {
                    // Compile effects chain
                    self.compile_expr(&effects.node, effects.span.start.line)?;
                    self.emit_byte(OpCode::MakeTrackWithEffects as u8, line);
                } else {
                    self.emit_byte(OpCode::MakeTrack as u8, line);
                }
                if track.settings != crate::vm::value::TrackSettings::default() {
                    let group = match &track.settings.group {
                        Some(group) => self.add_string_constant(group),
                        None => u16::MAX,
                    };
                    self.emit_byte(OpCode::SetTrackSettings as u8, line);
                    self.emit_byte(track.settings.flags(), line);
                    self.emit_u16(group, line);
                }

                let name_idx = self.add_string_constant(&def.name);
                self.emit_byte(OpCode::DefineGlobal as u8, line);
                self.emit_u16(name_idx, line);
                self.def_slots
                    .insert(def.id, VarLocation::Global(def.name.clone()));
            }

            DefKind::Section(section) => {
                // Push a fresh context scope so that `ctx tempo`/`ctx time`
                // declared inside this section don't leak into surrounding code.
                let has_ctx = !section.ctx.is_empty();
                if has_ctx {
                    self.emit_byte(OpCode::PushContext as u8, line);
                    for (name, expr) in &section.ctx {
                        self.compile_expr(&expr.node, expr.span.start.line)?;
                        let name_idx = self.add_string_constant(name);
                        self.emit_byte(OpCode::SetContext as u8, line);
                        self.emit_u16(name_idx, line);
                    }
                }

                // Compile each track/content reference
                for content in &section.content {
                    self.compile_expr(&content.node, content.span.start.line)?;
                }
                // Make array of tracks
                self.emit_byte(OpCode::MakeArray as u8, line);
                self.emit_u16(section.content.len() as u16, line);

                self.emit_byte(OpCode::MakeSection as u8, line);

                if has_ctx {
                    self.emit_byte(OpCode::PopContext as u8, line);
                }

                let name_idx = self.add_string_constant(&def.name);
                self.emit_byte(OpCode::DefineGlobal as u8, line);
                self.emit_u16(name_idx, line);
                self.def_slots
                    .insert(def.id, VarLocation::Global(def.name.clone()));
            }

            DefKind::Song(song) => {
                // Emit context values (tempo, time signature, etc.)
                for (name, expr) in &song.ctx {
                    self.compile_expr(&expr.node, expr.span.start.line)?;
                    let name_idx = self.add_string_constant(name);
                    self.emit_byte(OpCode::SetContext as u8, line);
                    self.emit_u16(name_idx, line);
                }

                // First, compile any inline sections that haven't been compiled yet
                for section_id in &song.sections {
                    if !self.def_slots.contains_key(section_id) {
                        // This section hasn't been compiled yet (it's an inline section)
                        if let Some(section_def) = program.defs.get(section_id) {
                            self.compile_def(section_def, program)?;
                        }
                    }
                }

                let mut total_sections = 0usize;

                // Compile each inline section reference with start time
                for (idx, section_id) in song.sections.iter().enumerate() {
                    if let Some(location) = self.def_slots.get(section_id).cloned() {
                        match location {
                            VarLocation::Global(name) => {
                                let name_idx = self.add_string_constant(&name);
                                self.emit_byte(OpCode::GetGlobal as u8, line);
                                self.emit_u16(name_idx, line);
                            }
                            VarLocation::Local(slot) => {
                                self.emit_byte(OpCode::GetLocal as u8, line);
                                self.emit_byte(slot as u8, line);
                            }
                            _ => {
                                self.emit_byte(OpCode::None as u8, line);
                            }
                        }
                    } else {
                        self.emit_byte(OpCode::None as u8, line);
                    }
                    // Start time (sequential for now - each section follows previous)
                    let start_idx = self.chunk.add_constant(Value::Float(idx as f64 * 4.0));
                    self.emit_const(start_idx, line);
                    total_sections += 1;
                }

                // Handle structure expression (external section references)
                if let Some(ref structure_expr) = song.structure {
                    self.compile_expr(&structure_expr.node, structure_expr.span.start.line)?;
                    // Start time for this section (sequential after inline sections)
                    let start_idx = self.chunk.add_constant(Value::Float(total_sections as f64 * 4.0));
                    self.emit_const(start_idx, line);
                    total_sections += 1;
                }

                self.emit_byte(OpCode::MakeSong as u8, line);
                self.emit_u16(total_sections as u16, line);

                let name_idx = self.add_string_constant(&def.name);
                self.emit_byte(OpCode::DefineGlobal as u8, line);
                self.emit_u16(name_idx, line);
                self.def_slots
                    .insert(def.id, VarLocation::Global(def.name.clone()));
            }

            DefKind::Instrument(inst) => {
                self.compile_instrument(&inst, &def.name, line)?;

                let name_idx = self.add_string_constant(&def.name);
                self.emit_byte(OpCode::DefineGlobal as u8, line);
                self.emit_u16(name_idx, line);
                self.def_slots
                    .insert(def.id, VarLocation::Global(def.name.clone()));
            }

            DefKind::Effect(effect) => {
                self.compile_effect(&effect, &def.name, line)?;

                let name_idx = self.add_string_constant(&def.name);
                self.emit_byte(OpCode::DefineGlobal as u8, line);
                self.emit_u16(name_idx, line);
                self.def_slots
                    .insert(def.id, VarLocation::Global(def.name.clone()));
            }

            DefKind::Sample { source } => {
                // Compile the source expression (e.g., file("path.wav"))
                self.compile_expr(&source.node, line)?;

                // Define as global
                let name_idx = self.add_string_constant(&def.name);
                self.emit_byte(OpCode::DefineGlobal as u8, line);
                self.emit_u16(name_idx, line);
                self.def_slots
                    .insert(def.id, VarLocation::Global(def.name.clone()));
            }

            DefKind::Bus(bus) => {
                // Compile the bus name as a string constant
                let bus_name_idx = self.add_string_constant(&def.name);
                self.emit_const(bus_name_idx, line);

                // Emit MakeBus opcode
                self.emit_byte(OpCode::MakeBus as u8, line);

                // Compile and route inputs to this bus.
                // SetBusInputs preserves the bus value on stack for chaining.
                for input in &bus.inputs {
                    self.compile_expr(&input.node, input.span.start.line)?;
                    self.emit_byte(OpCode::SetBusInputs as u8, line);
                }

                // If there are effects, compile and apply them
                if let Some(effects) = &bus.effects {
                    self.compile_expr(&effects.node, effects.span.start.line)?;
                    self.emit_byte(OpCode::SetBusEffects as u8, line);
                }

                // Define as global
                let name_idx = self.add_string_constant(&def.name);
                self.emit_byte(OpCode::DefineGlobal as u8, line);
                self.emit_u16(name_idx, line);
                self.def_slots
                    .insert(def.id, VarLocation::Global(def.name.clone()));
            }

            DefKind::Group(group) => {
                let idx = self.chunk.add_constant(Value::Float(group.settings.volume));
                self.emit_const(idx, line);
                let name_idx = self.add_string_constant(&def.name);
                self.emit_byte(OpCode::DefineGroup as u8, line);
                self.emit_u16(name_idx, line);
                self.emit_byte(group.settings.mute as u8 | (group.settings.solo as u8) << 1, line);
            }

            DefKind::Duck(duck) => {
                // Compile duck (sidechain compression) configuration
                // Compile trigger, target, amount, attack, release
                self.compile_expr(&duck.trigger.node, duck.trigger.span.start.line)?;
                self.compile_expr(&duck.target.node, duck.target.span.start.line)?;
                self.compile_expr(&duck.amount.node, duck.amount.span.start.line)?;

                // Attack (optional, default 10ms)
                if let Some(attack) = &duck.attack {
                    self.compile_expr(&attack.node, attack.span.start.line)?;
                } else {
                    let idx = self.chunk.add_constant(Value::Float(0.01)); // 10ms default
                    self.emit_const(idx, line);
                }

                // Release (optional, default 100ms)
                if let Some(release) = &duck.release {
                    self.compile_expr(&release.node, release.span.start.line)?;
                } else {
                    let idx = self.chunk.add_constant(Value::Float(0.1)); // 100ms default
                    self.emit_const(idx, line);
                }

                // Emit MakeDuck opcode
                self.emit_byte(OpCode::MakeDuck as u8, line);

                // Define as global (anonymous duck)
                let name_idx = self.add_string_constant(&def.name);
                self.emit_byte(OpCode::DefineGlobal as u8, line);
                self.emit_u16(name_idx, line);
                self.def_slots
                    .insert(def.id, VarLocation::Global(def.name.clone()));
            }

            DefKind::Master(master) => {
                // Compile the mix configuration
                self.compile_expr(&master.mix.node, master.mix.span.start.line)?;

                // Emit MakeMaster opcode
                self.emit_byte(OpCode::MakeMaster as u8, line);

                // If there are effects, compile the FX chain and register it.
                // Stack contract (RegisterMasterFX pops TWO values):
                //   [ … | None (sentinel from MakeMaster) | Signal(tail_id) ]
                //
                // Do NOT emit Arrow between MakeMaster and compile_expr(effects):
                // the old approach wired a sentinel Signal(0) into the FX chain
                // tail, corrupting extract_chain's backward walk when NodeId(0)
                // happened to exist in the graph (fresh test process).  The FX
                // chain is self-contained — its head naturally has no inputs,
                // so extract_chain stops correctly without a source sentinel.
                if let Some(effects) = &master.effects {
                    self.compile_expr(&effects.node, effects.span.start.line)?;
                    self.emit_byte(OpCode::RegisterMasterFX as u8, line);
                }

                // Define as global (anonymous master)
                let name_idx = self.add_string_constant(&def.name);
                self.emit_byte(OpCode::DefineGlobal as u8, line);
                self.emit_u16(name_idx, line);
                self.def_slots
                    .insert(def.id, VarLocation::Global(def.name.clone()));
            }

            DefKind::Type { .. } => {
                // Type definitions don't generate code
            }
        }

        Ok(())
    }

    fn compile_function(
        &mut self,
        name: &str,
        params: &[crate::hir::HirParam],
        body: &HirNode<HirExpr>,
        line: u32,
    ) -> Result<(), CompileError> {
        // Save current state — including constant_cache so the new chunk
        // builds its own constants pool from scratch.
        let old_chunk = std::mem::replace(&mut self.chunk, Chunk::new(name));
        let old_locals = std::mem::take(&mut self.locals);
        let old_scope = self.scope_depth;
        let old_constant_cache = std::mem::take(&mut self.constant_cache);

        // Push current locals and upvalues onto parent stacks for upvalue resolution
        self.parent_locals.push(old_locals.clone());
        self.parent_upvalues.push(std::mem::take(&mut self.upvalues));

        // Save def_slots and expose only Global entries to the nested function.
        // Local/Upvalue entries from the parent are frame-specific (they encode
        // slot indices within the *parent's* call frame) and must NOT be visible
        // when compiling a nested function — otherwise an inner reference to an
        // outer variable would silently resolve to a wrong local slot instead of
        // going through the upvalue-capture path.
        let old_def_slots = self.def_slots.clone();
        self.def_slots.retain(|_, loc| matches!(loc, VarLocation::Global(_)));

        // Nested functions have their own loop context; outer break/continue
        // jumps must not bleed through function boundaries.
        let old_loop_contexts = std::mem::take(&mut self.loop_contexts);

        // Start new scope for function
        self.scope_depth = 1;

        // Reserve slot 0 for the closure/function itself.
        // The VM's call convention places the closure at bp+0 and arguments
        // starting at bp+1, so locals must start at slot 1.
        self.add_local("", None);

        // Add parameters as locals, registering each under its resolver DefId so
        // that body expressions using HirExpr::Var(def_id) can look them up.
        // Simultaneously compute min_arity (first param with a default) and
        // pre-evaluate any constant-foldable default expressions.
        //
        // Variadic handling: the last param (if variadic) gets one local slot
        // like any other param — the VM packs extra call args into a list and
        // stores it there before executing the body.
        let is_variadic = params.last().map(|p| p.variadic).unwrap_or(false);
        let fixed_count = if is_variadic { params.len() - 1 } else { params.len() };
        let mut min_arity = fixed_count; // defaults tracking only over fixed params
        let mut defaults: Vec<Option<Value>> = Vec::new();
        for (i, param) in params.iter().enumerate() {
            let slot = self.add_local(&param.name, Some(param.def_id));
            self.def_slots.insert(param.def_id, VarLocation::Local(slot));

            if !param.variadic {
                if let Some(default_expr) = &param.default {
                    if min_arity == fixed_count {
                        min_arity = i; // mark the first optional param
                    }
                    defaults.push(const_fold_default(&default_expr.node));
                } else {
                    defaults.push(None);
                }
            }
        }
        // arity = number of local slots (fixed params + 1 variadic slot if any)
        let total_slots = params.len(); // fixed + variadic already = params.len()
        self.chunk.arity = total_slots as u8;
        self.chunk.locals = total_slots as u16 + 1; // +1 for closure slot
        let frame = self.begin_frame(line);

        // Compile body
        self.compile_expr(&body.node, body.span.start.line)?;

        // Emit return
        self.emit_byte(OpCode::Return as u8, line);
        self.finish_frame(frame)?;

        // Capture upvalue info before restoring state
        let func_upvalues = std::mem::take(&mut self.upvalues);
        let upvalue_count = func_upvalues.len();

        // Restore state
        let func_chunk = std::mem::replace(&mut self.chunk, old_chunk);
        self.locals = old_locals;
        self.scope_depth = old_scope;
        self.constant_cache = old_constant_cache;

        // Restore parent stacks
        self.upvalues = self.parent_upvalues.pop().unwrap_or_default();
        self.parent_locals.pop();

        // Restore parent def_slots.  Merge in any new Global entries the nested
        // function may have installed (e.g. top-level fn declarations compiled
        // while processing the nested body), but reclaim all parent
        // Local/Upvalue entries that were temporarily hidden.
        let nested_globals: std::collections::HashMap<_, _> = self
            .def_slots
            .drain()
            .filter(|(_, loc)| matches!(loc, VarLocation::Global(_)))
            .collect();
        self.def_slots = old_def_slots;
        self.def_slots.extend(nested_globals);

        // Restore outer loop contexts.
        self.loop_contexts = old_loop_contexts;

        // Create function value and add to constants
        let func = crate::vm::Function {
            chunk: func_chunk,
            name: name.to_string(),
            arity: total_slots as u8,
            min_arity: min_arity as u8,
            defaults,
            upvalue_count: upvalue_count as u8,
            is_variadic,
        };

        if upvalue_count == 0 {
            // No captures — emit as a simple closure constant (existing path)
            let func_gc = crate::vm::gc::Gc::new(func);
            let closure = crate::vm::Closure::new(func_gc);
            let closure_gc = crate::vm::gc::Gc::new(closure);
            let idx = self.chunk.add_constant(Value::Closure(closure_gc));

            self.emit_byte(OpCode::ConstLong as u8, line);
            self.emit_u16(idx, line);
        } else {
            // Has captures — emit Closure opcode + upvalue descriptors
            let func_gc = crate::vm::gc::Gc::new(func);
            let closure = crate::vm::Closure::new(func_gc);
            let closure_gc = crate::vm::gc::Gc::new(closure);
            let idx = self.chunk.add_constant(Value::Closure(closure_gc));

            self.emit_byte(OpCode::Closure as u8, line);
            self.emit_u16(idx, line);
            self.emit_byte(upvalue_count as u8, line);

            for desc in &func_upvalues {
                self.emit_byte(if desc.is_local { 1 } else { 0 }, line);
                self.emit_byte(desc.index, line);
            }
        }

        Ok(())
    }

    /// Resolve an upvalue for the given `def_id` by searching all enclosing
    /// function scopes (stored in `parent_locals`).
    ///
    /// Handles transitive capture: if the variable lives two or more function
    /// frames up, we insert upvalue descriptors into each intermediate frame's
    /// `parent_upvalues` entry so the runtime can chain through closures.
    ///
    ///   outer(a) → middle(b) → inner(c) { a + b + c }
    ///                                     ^           ^
    ///   inner captures b directly         b: is_local = true,  index = b's slot in middle
    ///   inner captures a transitively     a: is_local = false, index = middle.upvalues[0]
    ///   middle's Closure opcode captures  a from outer: is_local = true, index = a's slot in outer
    fn resolve_upvalue(&mut self, def_id: DefId) -> Option<u8> {
        let n = self.parent_locals.len();
        if n == 0 {
            return None;
        }

        // De-duplication: if self.upvalues already has a direct (is_local=true) upvalue
        // whose backing local in the immediate parent carries this def_id, reuse it.
        if let Some(pl) = self.parent_locals.last() {
            for (i, uv) in self.upvalues.iter().enumerate() {
                if uv.is_local && pl.get(uv.index as usize).and_then(|l| l.def_id) == Some(def_id) {
                    return Some(i as u8);
                }
            }
        }

        // Search from the innermost enclosing scope outward.
        // `parent_locals[n-1]` = immediate parent, `parent_locals[0]` = outermost.
        'outer: for depth in (0..n).rev() {
            for (slot, local) in self.parent_locals[depth].iter().enumerate() {
                if local.def_id != Some(def_id) {
                    continue;
                }

                // Found at `depth`.  We need to chain the capture through every
                // intermediate frame between `depth` and `n-1` (the immediate parent),
                // building or reusing UpvalueDesc entries in `parent_upvalues[level]`
                // for each level.  Then the final descriptor goes into `self.upvalues`.
                //
                // Invariant during the loop:
                //   (cur_is_local, cur_index) describes how the variable is captured at
                //   the *previous* level (starting from `depth`).
                let mut cur_is_local = true;
                let mut cur_index = slot as u8;

                for level in (depth + 1)..n {
                    // Check if parent_upvalues[level] already has a matching descriptor
                    // (avoids adding duplicate upvalues to an intermediate frame).
                    let uvs = &self.parent_upvalues[level];
                    let existing = uvs
                        .iter()
                        .enumerate()
                        .find(|(_, uv)| uv.is_local == cur_is_local && uv.index == cur_index)
                        .map(|(i, _)| i as u8);

                    let uv_at_level = existing.unwrap_or_else(|| {
                        let i = self.parent_upvalues[level].len() as u8;
                        self.parent_upvalues[level].push(UpvalueDesc {
                            is_local: cur_is_local,
                            index: cur_index,
                        });
                        i
                    });

                    // The next frame sees this as a non-local upvalue.
                    cur_is_local = false;
                    cur_index = uv_at_level;
                }

                // Add the final descriptor to self.upvalues (deduplicate).
                let existing = self
                    .upvalues
                    .iter()
                    .enumerate()
                    .find(|(_, uv)| uv.is_local == cur_is_local && uv.index == cur_index)
                    .map(|(i, _)| i as u8);

                let uv_idx = existing.unwrap_or_else(|| {
                    let i = self.upvalues.len() as u8;
                    self.upvalues.push(UpvalueDesc {
                        is_local: cur_is_local,
                        index: cur_index,
                    });
                    i
                });

                return Some(uv_idx);
            }
            // Only check the outermost scope if deeper searches failed; the `break`
            // above already jumped out of the inner loop on a match.
            let _ = depth; // suppress unreachable warning hint
            continue 'outer;
        }

        None
    }

    /// Compile an expression. Its code leaves exactly one value on the stack.
    fn compile_expr(&mut self, expr: &HirExpr, line: u32) -> Result<(), CompileError> {
        let before = self.operands.depth;
        self.compile_expr_code(expr, line)?;
        match (before, self.operands.depth) {
            (Some(before), Some(after)) => debug_assert_eq!(
                after,
                before + 1,
                "an expression on line {line} leaves {} values and must leave one",
                after as i64 - before as i64
            ),
            // Code after a jump or return cannot run. What follows it is
            // compiled as if the expression had left its value.
            (Some(before), None) => self.operands.depth = Some(before + 1),
            _ => {}
        }
        Ok(())
    }

    fn compile_expr_code(&mut self, expr: &HirExpr, line: u32) -> Result<(), CompileError> {
        match expr {
            HirExpr::Int(n) => {
                let idx = self.add_int_constant(*n);
                if idx < 256 {
                    self.emit_byte(OpCode::Const as u8, line);
                    self.emit_byte(idx as u8, line);
                } else {
                    self.emit_byte(OpCode::ConstLong as u8, line);
                    self.emit_u16(idx, line);
                }
            }

            HirExpr::Float(f) => {
                let idx = self.chunk.add_constant(Value::Float(*f));
                self.emit_const(idx, line);
            }

            HirExpr::Bool(b) => {
                self.emit_byte(
                    if *b {
                        OpCode::True as u8
                    } else {
                        OpCode::False as u8
                    },
                    line,
                );
            }

            HirExpr::None => {
                self.emit_byte(OpCode::None as u8, line);
            }

            HirExpr::String(s) => {
                let idx = self.add_string_constant(s);
                self.emit_const(idx, line);
            }

            HirExpr::Pitch { midi, cents } => {
                let idx = self
                    .chunk
                    .add_constant(Value::Pitch { midi: *midi, cents: *cents });
                self.emit_const(idx, line);
            }

            HirExpr::Frequency(hz) => {
                let idx = self.chunk.add_constant(Value::Frequency(*hz));
                self.emit_const(idx, line);
            }

            HirExpr::Duration(dur) => {
                let repr = match dur {
                    DurationLiteral::Seconds(s) => DurationRepr::Seconds(*s),
                    DurationLiteral::Milliseconds(ms) => DurationRepr::Milliseconds(*ms),
                    DurationLiteral::Bars(b) => DurationRepr::Bars(*b),
                    DurationLiteral::Beats(b) => DurationRepr::Beats(*b),
                };
                let idx = self.chunk.add_constant(Value::Duration(repr));
                self.emit_const(idx, line);
            }

            HirExpr::Decibel(db) => {
                let idx = self.chunk.add_constant(Value::Decibel(*db));
                self.emit_const(idx, line);
            }

            HirExpr::Ratio { num, denom } => {
                let idx = self
                    .chunk
                    .add_constant(Value::Ratio { num: *num, denom: *denom });
                self.emit_const(idx, line);
            }

            HirExpr::Time { seconds } => {
                let idx = self
                    .chunk
                    .add_constant(Value::Time { seconds: *seconds });
                self.emit_const(idx, line);
            }

            HirExpr::Key { root, mode } => {
                let idx = self.chunk.add_constant(Value::Key {
                    root: *root,
                    mode: Rc::from(mode.as_str()),
                });
                self.emit_const(idx, line);
            }

            HirExpr::Var(def_id) => {
                if let Some(location) = self.def_slots.get(def_id).cloned() {
                    match location {
                        VarLocation::Local(slot) => {
                            self.emit_byte(OpCode::GetLocal as u8, line);
                            self.emit_byte(slot as u8, line);
                        }
                        VarLocation::Global(name) => {
                            let idx = self.add_string_constant(&name);
                            self.emit_byte(OpCode::GetGlobal as u8, line);
                            self.emit_u16(idx, line);
                        }
                        VarLocation::Upvalue(slot) => {
                            self.emit_byte(OpCode::GetUpvalue as u8, line);
                            self.emit_byte(slot as u8, line);
                        }
                    }
                } else if let Some(name) = self.builtin_names.get(def_id).cloned() {
                    // Builtin reference - emit as global lookup
                    let idx = self.add_string_constant(&name);
                    self.emit_byte(OpCode::GetGlobal as u8, line);
                    self.emit_u16(idx, line);
                } else if !self.parent_locals.is_empty() {
                    // Inside a nested function — try upvalue capture
                    if let Some(uv_slot) = self.resolve_upvalue(*def_id) {
                        self.def_slots.insert(*def_id, VarLocation::Upvalue(uv_slot as u16));
                        self.emit_byte(OpCode::GetUpvalue as u8, line);
                        self.emit_byte(uv_slot, line);
                    } else if let Some(name) = self.builtin_names.get(def_id).cloned() {
                        // Defined at global scope but not yet compiled into def_slots.
                        // Emit GetGlobal so the runtime can resolve it.
                        let idx = self.add_string_constant(&name);
                        self.emit_byte(OpCode::GetGlobal as u8, line);
                        self.emit_u16(idx, line);
                    } else {
                        // Truly unknown — emit None so subsequent type errors surface.
                        self.emit_byte(OpCode::None as u8, line);
                    }
                } else if let Some(name) = self.builtin_names.get(def_id).cloned() {
                    // Top-level def referenced before its DefineGlobal has been emitted
                    // (e.g. `let len = len(arr)` — the def id for `len` is pre-registered
                    // by the first pass but not yet in def_slots).  Emit GetGlobal; by the
                    // time this instruction actually runs, either the native or the
                    // previously-DefineGlobal'd value will be present.
                    let idx = self.add_string_constant(&name);
                    self.emit_byte(OpCode::GetGlobal as u8, line);
                    self.emit_u16(idx, line);
                } else {
                    // Truly unknown — emit None so subsequent type errors surface.
                    self.emit_byte(OpCode::None as u8, line);
                }
            }

            HirExpr::CtxRef(name) => {
                // Check if this context variable is mapped to a local (inside synth/instrument)
                if let Some(&slot) = self.ctx_to_local.get(name) {
                    self.emit_byte(OpCode::GetLocal as u8, line);
                    self.emit_byte(slot as u8, line);
                } else {
                    let idx = self.add_string_constant(name);
                    self.emit_byte(OpCode::GetCtx as u8, line);
                    self.emit_u16(idx, line);
                }
            }

            HirExpr::ModRef(name) => {
                // Modulator references are resolved at audio runtime
                let idx = self.add_string_constant(name);
                self.emit_byte(OpCode::GetGlobal as u8, line);
                self.emit_u16(idx, line);
            }

            HirExpr::Array(elements) => {
                for elem in elements {
                    self.compile_expr(&elem.node, elem.span.start.line)?;
                }
                self.emit_byte(OpCode::MakeArray as u8, line);
                self.emit_u16(elements.len() as u16, line);
            }

            HirExpr::Tuple(elements) => {
                for elem in elements {
                    self.compile_expr(&elem.node, elem.span.start.line)?;
                }
                self.emit_byte(OpCode::MakeArray as u8, line);
                self.emit_u16(elements.len() as u16, line);
            }

            HirExpr::Object(fields) => {
                for (name, value) in fields {
                    let name_idx = self.add_string_constant(name);
                    self.emit_const(name_idx, line);
                    self.compile_expr(&value.node, value.span.start.line)?;
                }
                self.emit_byte(OpCode::MakeObject as u8, line);
                self.emit_u16(fields.len() as u16, line);
            }

            HirExpr::Binary { op, left, right } => {
                // Check for modulation pattern: base + ~modref * depth
                // Pattern: Add(literal, Mul(ModRef, literal)) or Add(Mul(ModRef, literal), literal)
                if *op == BinaryOp::Add {
                    if let Some((base, source, depth)) = self.extract_modulation_pattern(&left.node, &right.node) {
                        // Emit base, source name, depth, then MakeModulatedParam
                        let base_idx = self.chunk.add_constant(Value::Float(base));
                        self.emit_const(base_idx, line);

                        let source_idx = self.add_string_constant(&source);
                        self.emit_const(source_idx, line);

                        let depth_idx = self.chunk.add_constant(Value::Float(depth));
                        self.emit_const(depth_idx, line);

                        self.emit_byte(OpCode::MakeModulatedParam as u8, line);
                        return Ok(());
                    }
                }

                // `??` is short-circuit null-coalescing: return left if not None, else right.
                if *op == BinaryOp::NullCoalesce {
                    // Stack after compiling left: [..., left]
                    self.compile_expr(&left.node, left.span.start.line)?;
                    // JumpIfNone skip_to_right — peeks, doesn't pop
                    let skip_jump = self.emit_jump(OpCode::JumpIfNone, line);
                    // left is not None: jump over right
                    let end_jump = self.emit_jump(OpCode::Jump, line);
                    // skip_to_right:
                    self.patch_jump(skip_jump);
                    self.emit_byte(OpCode::Pop as u8, line); // discard None
                    self.compile_expr(&right.node, right.span.start.line)?;
                    // end:
                    self.patch_jump(end_jump);
                    return Ok(());
                }

                self.compile_expr(&left.node, left.span.start.line)?;
                self.compile_expr(&right.node, right.span.start.line)?;

                let opcode = match op {
                    BinaryOp::Add => OpCode::Add,
                    BinaryOp::Sub => OpCode::Sub,
                    BinaryOp::Mul => OpCode::Mul,
                    BinaryOp::Div => OpCode::Div,
                    BinaryOp::Mod => OpCode::Mod,
                    BinaryOp::Pow => OpCode::Pow,
                    BinaryOp::Eq => OpCode::Eq,
                    BinaryOp::Ne => OpCode::Ne,
                    BinaryOp::Lt => OpCode::Lt,
                    BinaryOp::Le => OpCode::Le,
                    BinaryOp::Gt => OpCode::Gt,
                    BinaryOp::Ge => OpCode::Ge,
                    BinaryOp::And => OpCode::And,
                    BinaryOp::Or => OpCode::Or,
                    BinaryOp::NullCoalesce => unreachable!("handled above"),
                };
                self.emit_byte(opcode as u8, line);
            }

            HirExpr::Unary { op, operand } => {
                self.compile_expr(&operand.node, operand.span.start.line)?;
                let opcode = match op {
                    UnaryOp::Neg => OpCode::Neg,
                    UnaryOp::Not => OpCode::Not,
                };
                self.emit_byte(opcode as u8, line);
            }

            HirExpr::Cast { expr, ty } => {
                self.compile_expr(&expr.node, expr.span.start.line)?;
                let opcode = match ty.as_str() {
                    "float" => OpCode::CastToFloat,
                    "int" => OpCode::CastToInt,
                    "string" => OpCode::CastToString,
                    "bool" => OpCode::CastToBool,
                    other => {
                        return Err(CompileError::new(
                            format!("unknown cast target type '{}'", other),
                        ))
                    }
                };
                self.emit_byte(opcode as u8, line);
            }

            HirExpr::Call { callee, args }
                if self.instrument_call_params(&callee.node).is_some() =>
            {
                self.compile_instrument_call(callee, args, line)?;
            }

            HirExpr::Call { callee, args } => {
                // A built-in callee is looked up among the built-ins first, so
                // a section or track with the same name cannot hide it.
                match &callee.node {
                    HirExpr::ModRef(name) => {
                        let idx = self.add_string_constant(name);
                        self.emit_byte(OpCode::GetNative as u8, line);
                        self.emit_u16(idx, line);
                    }
                    _ => self.compile_expr(&callee.node, callee.span.start.line)?,
                }

                // Natives read their arguments positionally, so a named
                // argument has to be moved to the slot its name occupies in the
                // signature. Without this it was pushed in *written* order with
                // the name thrown away, which silently swapped arguments:
                // `lpf_mod(340, res: 0.7, mod_depth: 2500)` put 0.7 in the depth
                // slot and stopped the filter moving. Only natives with a
                // declared signature are reordered; the rest keep the old
                // behaviour until they are audited.
                let native = match &callee.node {
                    HirExpr::ModRef(name) => Some(name.as_str()),
                    _ => None,
                };
                let reordered = native.and_then(|name| {
                    let pairs = args
                        .iter()
                        .map(|a| (a.name.clone(), &a.value))
                        .collect::<Vec<_>>();
                    crate::stdlib::native_params::reorder(name, pairs)
                });

                let arg_count = match reordered {
                    Some(Ok(slots)) => {
                        for slot in &slots {
                            match slot {
                                Some(value) => {
                                    self.compile_expr(&value.node, value.span.start.line)?
                                }
                                // An unfilled slot before a filled one — the
                                // native reads it as an absent argument.
                                None => self.emit_byte(OpCode::None as u8, line),
                            }
                        }
                        slots.len()
                    }
                    Some(Err(err)) => return Err(CompileError::new(err.to_string())),
                    None => {
                        for arg in args {
                            self.compile_expr(&arg.value.node, arg.value.span.start.line)?;
                        }
                        args.len()
                    }
                };

                // Emit call
                self.emit_byte(OpCode::Call as u8, line);
                self.emit_byte(arg_count as u8, line);
            }

            HirExpr::Member { object, field } => {
                self.compile_expr(&object.node, object.span.start.line)?;
                let idx = self.add_string_constant(field);
                self.emit_byte(OpCode::GetProperty as u8, line);
                self.emit_u16(idx, line);
            }

            HirExpr::Index { object, index } => {
                self.compile_expr(&object.node, object.span.start.line)?;
                self.compile_expr(&index.node, index.span.start.line)?;
                self.emit_byte(OpCode::GetIndex as u8, line);
            }

            HirExpr::If {
                condition,
                then_branch,
                else_branch,
            } => {
                // Compile condition
                self.compile_expr(&condition.node, condition.span.start.line)?;

                // Jump if false to else branch
                let else_jump = self.emit_jump(OpCode::JumpIfFalse, line);

                // Pop condition value and compile then branch
                self.emit_byte(OpCode::Pop as u8, line);
                self.compile_expr(&then_branch.node, then_branch.span.start.line)?;

                // Jump over else branch
                let end_jump = self.emit_jump(OpCode::Jump, line);

                // Patch else jump
                self.patch_jump(else_jump);

                // Pop condition value and compile else branch (or None)
                self.emit_byte(OpCode::Pop as u8, line);
                if let Some(else_expr) = else_branch {
                    self.compile_expr(&else_expr.node, else_expr.span.start.line)?;
                } else {
                    self.emit_byte(OpCode::None as u8, line);
                }

                // Patch end jump
                self.patch_jump(end_jump);
            }

            HirExpr::Match { scrutinee, arms } => {
                // The subject lives in its own frame slot for the whole match.
                // Each arm tests it and leaves nothing else on the stack, so a
                // body runs with only the values of the enclosing expression
                // below it.
                //
                //   arm:   [test: GetLocal subject; pattern; Eq]  JumpIfFalse fail; Pop
                //          [guard]                                JumpIfFalse fail; Pop
                //          body; Jump end
                //   fail:  Pop                  (the false of the test or the guard)
                //          ...next arm...
                //   None                        (no arm matched)
                //   end:   CloseLocals subject
                self.compile_expr(&scrutinee.node, scrutinee.span.start.line)?;
                let subject = self.store_new_local("__match__", None, line);

                let mut end_jumps: Vec<usize> = Vec::new();
                let mut always_matched = false;

                for arm in arms {
                    // Jumps taken when this arm does not match. Each leaves a
                    // false on the stack.
                    let mut fails: Vec<usize> = Vec::new();

                    match &arm.pattern.node {
                        HirMatchPattern::Wildcard => {}
                        HirMatchPattern::Var(def_id) => {
                            // The binding is the subject's slot. Its local
                            // record carries the binding, so a closure in the
                            // arm captures it.
                            self.locals[subject as usize].def_id = Some(*def_id);
                            self.def_slots.insert(*def_id, VarLocation::Local(subject));
                        }
                        HirMatchPattern::Literal(pattern) => {
                            self.emit_byte(OpCode::GetLocal as u8, line);
                            self.emit_byte(subject as u8, line);
                            self.compile_expr(pattern, line)?;
                            self.emit_byte(OpCode::Eq as u8, line);
                            fails.push(self.emit_jump(OpCode::JumpIfFalse, line));
                            self.emit_byte(OpCode::Pop as u8, line);
                        }
                        HirMatchPattern::Or(alternatives) => {
                            // Each alternative that matches jumps to `hit`
                            // with a true on the stack.
                            let mut hits: Vec<usize> = Vec::new();
                            let mut wildcard = false;
                            for alternative in alternatives {
                                match &alternative.node {
                                    HirMatchPattern::Literal(pattern) => {
                                        self.emit_byte(OpCode::GetLocal as u8, line);
                                        self.emit_byte(subject as u8, line);
                                        self.compile_expr(pattern, line)?;
                                        self.emit_byte(OpCode::Eq as u8, line);
                                        hits.push(self.emit_jump(OpCode::JumpIfTrue, line));
                                        self.emit_byte(OpCode::Pop as u8, line);
                                    }
                                    HirMatchPattern::Wildcard => {
                                        wildcard = true;
                                        break;
                                    }
                                    // Lowering accepts only literals and `_`
                                    // in an or-pattern.
                                    _ => {}
                                }
                            }
                            if wildcard {
                                self.emit_byte(OpCode::True as u8, line);
                            } else {
                                self.emit_byte(OpCode::False as u8, line);
                                fails.push(self.emit_jump(OpCode::Jump, line));
                            }
                            for hit in hits {
                                self.patch_jump(hit);
                            }
                            self.emit_byte(OpCode::Pop as u8, line);
                        }
                        // Structural patterns are not tested yet: the arm
                        // always matches.
                        HirMatchPattern::Tuple(_)
                        | HirMatchPattern::Array(_)
                        | HirMatchPattern::Constructor { .. } => {}
                    }

                    if let Some(guard) = &arm.guard {
                        self.compile_expr(&guard.node, guard.span.start.line)?;
                        fails.push(self.emit_jump(OpCode::JumpIfFalse, line));
                        self.emit_byte(OpCode::Pop as u8, line);
                    }

                    self.compile_expr(&arm.body.node, arm.body.span.start.line)?;
                    end_jumps.push(self.emit_jump(OpCode::Jump, line));

                    if fails.is_empty() {
                        // This arm matches every value, so no later arm runs.
                        always_matched = true;
                        break;
                    }
                    for fail in fails {
                        self.patch_jump(fail);
                    }
                    self.emit_byte(OpCode::Pop as u8, line);
                }

                if !always_matched {
                    self.emit_byte(OpCode::None as u8, line);
                }
                for end_jump in end_jumps {
                    self.patch_jump(end_jump);
                }
                self.emit_byte(OpCode::CloseLocals as u8, line);
                self.emit_byte(subject as u8, line);
                self.locals.pop();
            }

            HirExpr::For {
                binding,
                binding_id,
                iterable,
                body,
            } => {
                // Two code paths:
                //  (a) Range iteration: `for i in start..end` — binding walks an integer range.
                //      Stack layout: [__idx__(=start), __end__]
                //  (b) Array iteration: `for x in arr` — binding walks array elements.
                //      Stack layout: [__iter__, __len__, __idx__, binding]
                //
                // All Set* opcodes peek (don't pop) the stack top; every Set is
                // followed by a Pop so we don't accumulate values.

                self.begin_scope();

                if let HirExpr::Range { start, end, inclusive } = &iterable.node {
                    // ── (a) Range iteration ──────────────────────────────────────────
                    //
                    // Stack layout:
                    //   [bp+N]   __idx__ / binding  (starts at start_val)
                    //   [bp+N+1] __end__             (end_val, fixed for the loop)
                    //
                    // The binding and __idx__ share the same slot so that body
                    // expressions using HirExpr::Var(binding_id) → GetLocal(N) work.

                    // The start value goes into the __idx__ slot.
                    self.compile_expr(&start.node, start.span.start.line)?;
                    let idx_slot = self.store_new_local("__idx__", Some(*binding_id), line);
                    self.def_slots
                        .insert(*binding_id, VarLocation::Local(idx_slot));

                    // The end value goes into the __end__ slot.
                    self.compile_expr(&end.node, end.span.start.line)?;
                    let end_slot = self.store_new_local("__end__", None, line);

                    let loop_start = self.chunk.code.len();
                    self.loop_contexts.push(LoopContext {
                        loop_start,
                        locals_len: self.locals.len(),
                        operand_depth: self.operands.depth,
                        break_jumps: Vec::new(),
                        continue_jumps: Some(Vec::new()),
                    });

                    // Condition: __idx__ < __end__  (or <= for inclusive)
                    self.emit_byte(OpCode::GetLocal as u8, line);
                    self.emit_byte(idx_slot as u8, line);
                    self.emit_byte(OpCode::GetLocal as u8, line);
                    self.emit_byte(end_slot as u8, line);
                    if *inclusive {
                        self.emit_byte(OpCode::Le as u8, line);
                    } else {
                        self.emit_byte(OpCode::Lt as u8, line);
                    }
                    let exit_jump = self.emit_jump(OpCode::JumpIfFalse, line);
                    self.emit_byte(OpCode::Pop as u8, line); // pop true condition

                    // Execute body.  Body references `binding` as Var(binding_id)
                    // → GetLocal(idx_slot), which is the current __idx__ value.
                    self.compile_expr(&body.node, body.span.start.line)?;
                    self.emit_byte(OpCode::Pop as u8, line); // discard body result

                    // `continue` lands here, at the step to the next element.
                    let continues = self.loop_contexts.last_mut().and_then(|ctx| ctx.continue_jumps.take()).unwrap_or_default();
                    for j in continues {
                        self.patch_jump(j);
                    }

                    // idx++
                    self.emit_byte(OpCode::GetLocal as u8, line);
                    self.emit_byte(idx_slot as u8, line);
                    let one = self.add_int_constant(1);
                    self.emit_const(one, line);
                    self.emit_byte(OpCode::Add as u8, line);
                    self.emit_byte(OpCode::SetLocal as u8, line);
                    self.emit_byte(idx_slot as u8, line);
                    self.emit_byte(OpCode::Pop as u8, line);

                    self.emit_loop(loop_start, line);

                    self.patch_jump(exit_jump);
                    self.emit_byte(OpCode::Pop as u8, line); // pop false condition

                    // Patch break jumps.
                    let ctx = self.loop_contexts.pop().unwrap();
                    for j in ctx.break_jumps {
                        self.patch_jump(j);
                    }
                } else {
                    // ── (b) Array / string iteration ─────────────────────────────────
                    //
                    // Stack layout:
                    //   [bp+N]   __iter__  (the iterable value)
                    //   [bp+N+1] __len__   (len(iterable), computed once before the loop)
                    //   [bp+N+2] __idx__   (current index, starts at 0)
                    //   [bp+N+3] binding   (current element, updated each iteration)

                    // The iterable goes into the __iter__ slot.
                    self.compile_expr(&iterable.node, iterable.span.start.line)?;
                    let iter_slot = self.store_new_local("__iter__", None, line);

                    // Compute len(iterable) once and store in __len__.
                    let len_name_idx = self.add_string_constant("len");
                    self.emit_byte(OpCode::GetGlobal as u8, line);
                    self.emit_u16(len_name_idx, line);
                    self.emit_byte(OpCode::GetLocal as u8, line);
                    self.emit_byte(iter_slot as u8, line);
                    self.emit_byte(OpCode::Call as u8, line);
                    self.emit_byte(1, line); // 1 argument
                    let len_slot = self.store_new_local("__len__", None, line);

                    // 0 goes into the __idx__ slot.
                    let zero = self.add_int_constant(0);
                    self.emit_const(zero, line);
                    let idx_slot = self.store_new_local("__idx__", None, line);

                    // The binding's slot. Each iteration stores the element.
                    let binding_slot = self.add_local(binding, Some(*binding_id));
                    self.def_slots
                        .insert(*binding_id, VarLocation::Local(binding_slot));

                    let loop_start = self.chunk.code.len();
                    self.loop_contexts.push(LoopContext {
                        loop_start,
                        locals_len: self.locals.len(),
                        operand_depth: self.operands.depth,
                        break_jumps: Vec::new(),
                        continue_jumps: Some(Vec::new()),
                    });

                    // Condition: __idx__ < __len__
                    self.emit_byte(OpCode::GetLocal as u8, line);
                    self.emit_byte(idx_slot as u8, line);
                    self.emit_byte(OpCode::GetLocal as u8, line);
                    self.emit_byte(len_slot as u8, line);
                    self.emit_byte(OpCode::Lt as u8, line);
                    let exit_jump = self.emit_jump(OpCode::JumpIfFalse, line);
                    self.emit_byte(OpCode::Pop as u8, line); // pop true condition

                    // binding = __iter__[__idx__]
                    self.emit_byte(OpCode::GetLocal as u8, line);
                    self.emit_byte(iter_slot as u8, line);
                    self.emit_byte(OpCode::GetLocal as u8, line);
                    self.emit_byte(idx_slot as u8, line);
                    self.emit_byte(OpCode::GetIndex as u8, line);
                    self.emit_byte(OpCode::SetLocal as u8, line);
                    self.emit_byte(binding_slot as u8, line);
                    self.emit_byte(OpCode::Pop as u8, line); // SetLocal peeks; pop result

                    // Execute body
                    self.compile_expr(&body.node, body.span.start.line)?;
                    self.emit_byte(OpCode::Pop as u8, line); // discard body result

                    // `continue` lands here, at the step to the next element.
                    let continues = self.loop_contexts.last_mut().and_then(|ctx| ctx.continue_jumps.take()).unwrap_or_default();
                    for j in continues {
                        self.patch_jump(j);
                    }

                    // idx++
                    self.emit_byte(OpCode::GetLocal as u8, line);
                    self.emit_byte(idx_slot as u8, line);
                    let one = self.add_int_constant(1);
                    self.emit_const(one, line);
                    self.emit_byte(OpCode::Add as u8, line);
                    self.emit_byte(OpCode::SetLocal as u8, line);
                    self.emit_byte(idx_slot as u8, line);
                    self.emit_byte(OpCode::Pop as u8, line);

                    self.emit_loop(loop_start, line);

                    self.patch_jump(exit_jump);
                    self.emit_byte(OpCode::Pop as u8, line); // pop false condition

                    // Patch break jumps.
                    let ctx = self.loop_contexts.pop().unwrap();
                    for j in ctx.break_jumps {
                        self.patch_jump(j);
                    }
                }

                // End the loop's locals and push None as the loop's result value.
                self.end_scope(0, line);
                self.emit_byte(OpCode::None as u8, line);
            }

            HirExpr::While { condition, body } => {
                let loop_start = self.chunk.code.len();
                self.loop_contexts.push(LoopContext {
                    loop_start,
                    locals_len: self.locals.len(),
                    operand_depth: self.operands.depth,
                    break_jumps: Vec::new(),
                    continue_jumps: None,
                });

                // Compile condition
                self.compile_expr(&condition.node, condition.span.start.line)?;

                // Jump if false
                let exit_jump = self.emit_jump(OpCode::JumpIfFalse, line);
                self.emit_byte(OpCode::Pop as u8, line);

                // Compile body
                self.compile_expr(&body.node, body.span.start.line)?;
                self.emit_byte(OpCode::Pop as u8, line);

                // Loop back
                self.emit_loop(loop_start, line);

                // Patch exit (false condition)
                self.patch_jump(exit_jump);
                self.emit_byte(OpCode::Pop as u8, line);

                // Patch all `break` jumps to land here.
                let ctx = self.loop_contexts.pop().unwrap();
                for j in ctx.break_jumps {
                    self.patch_jump(j);
                }

                // Result is None
                self.emit_byte(OpCode::None as u8, line);
            }

            HirExpr::Return(value) => {
                // Compile return value (or None if absent).
                if let Some(v) = value {
                    self.compile_expr(&v.node, v.span.start.line)?;
                } else {
                    self.emit_byte(OpCode::None as u8, line);
                }
                // Return pops TOS, truncates to bp, pushes result — handles
                // all outstanding scopes automatically.
                self.emit_byte(OpCode::Return as u8, line);
                // Emit a None so the type checker sees a value after `return`
                // (the code is unreachable but the compiler still needs to
                // produce a well-typed instruction stream).
                self.emit_byte(OpCode::None as u8, line);
            }

            HirExpr::Break => {
                if !self.loop_contexts.is_empty() {
                    self.leave_loop_body(line);
                    let j = self.emit_jump(OpCode::Jump, line);
                    self.loop_contexts.last_mut().unwrap().break_jumps.push(j);
                }
                self.emit_byte(OpCode::None as u8, line);
            }

            HirExpr::Continue => {
                let loop_start = self.loop_contexts.last().map_or(0, |ctx| ctx.loop_start);
                if !self.loop_contexts.is_empty() {
                    self.leave_loop_body(line);
                    let forward = self.loop_contexts.last().is_some_and(|ctx| ctx.continue_jumps.is_some());
                    if forward {
                        // A `for` loop moves to its next element first.
                        let j = self.emit_jump(OpCode::Jump, line);
                        if let Some(jumps) = self.loop_contexts.last_mut().and_then(|ctx| ctx.continue_jumps.as_mut()) {
                            jumps.push(j);
                        }
                    } else if !self.loop_contexts.is_empty() {
                        self.emit_loop(loop_start, line);
                    }
                }
                self.emit_byte(OpCode::None as u8, line);
            }

            HirExpr::Lambda { params, body, .. } => {
                self.compile_function("<lambda>", params, body, line)?;
            }

            HirExpr::Block { stmts, result } => {
                self.begin_scope();

                for stmt in stmts {
                    self.compile_stmt(stmt, line)?;
                }

                if let Some(result_expr) = result {
                    // The block's locals are in their frame slots, so the
                    // result is the only value the block leaves on the stack.
                    self.compile_expr(&result_expr.node, result_expr.span.start.line)?;
                    self.end_scope(1, line);
                } else {
                    self.emit_byte(OpCode::None as u8, line);
                    self.end_scope(1, line);
                }
            }

            HirExpr::Line { points } => {
                // Compile each (time, value) pair onto the stack
                for (time_expr, value_expr) in points {
                    self.compile_expr(&time_expr.node, time_expr.span.start.line)?;
                    self.compile_expr(&value_expr.node, value_expr.span.start.line)?;
                }
                self.emit_byte(OpCode::MakeLineEnvelope as u8, line);
                self.emit_u16(points.len() as u16, line);
            }

            HirExpr::Curve { easing, points } => {
                // Compile easing expression first
                self.compile_expr(&easing.node, easing.span.start.line)?;
                // Then compile each (time, value) pair
                for (time_expr, value_expr) in points {
                    self.compile_expr(&time_expr.node, time_expr.span.start.line)?;
                    self.compile_expr(&value_expr.node, value_expr.span.start.line)?;
                }
                self.emit_byte(OpCode::MakeCurveEnvelope as u8, line);
                self.emit_u16(points.len() as u16, line);
            }

            HirExpr::Range {
                start,
                end,
                inclusive: _,
            } => {
                self.compile_expr(&start.node, start.span.start.line)?;
                self.compile_expr(&end.node, end.span.start.line)?;
                // Create range object (simplified)
                self.emit_byte(OpCode::MakeArray as u8, line);
                self.emit_u16(2, line);
            }

            HirExpr::Arrow { left, right } => {
                self.compile_expr(&left.node, left.span.start.line)?;
                self.compile_expr(&right.node, right.span.start.line)?;
                self.emit_byte(OpCode::Arrow as u8, line);
            }

            HirExpr::Pipe { value, transform } => {
                self.compile_expr(&value.node, value.span.start.line)?;
                self.compile_expr(&transform.node, transform.span.start.line)?;
                self.emit_byte(OpCode::Pipe as u8, line);
            }

            HirExpr::Parallel { left, right } => {
                self.compile_expr(&left.node, left.span.start.line)?;
                self.compile_expr(&right.node, right.span.start.line)?;
                self.emit_byte(OpCode::Parallel as u8, line);
            }

            HirExpr::Sequence { left, right } => {
                self.compile_expr(&left.node, left.span.start.line)?;
                self.compile_expr(&right.node, right.span.start.line)?;
                self.emit_byte(OpCode::Sequence as u8, line);
            }

            HirExpr::At { expr, time } => {
                self.compile_expr(&expr.node, expr.span.start.line)?;
                self.compile_expr(&time.node, time.span.start.line)?;
                self.emit_byte(OpCode::Schedule as u8, line);
            }

            HirExpr::WithDuration { expr, duration } => {
                self.compile_expr(&expr.node, expr.span.start.line)?;
                self.compile_expr(&duration.node, duration.span.start.line)?;
                self.emit_byte(OpCode::SetDuration as u8, line);
            }

            HirExpr::FreqQualified { value, freq } => {
                // Frequency-qualified value (e.g., +1db @ 60hz)
                // Compile as an object with value and freq properties
                let value_idx = self.add_string_constant("value");
                let freq_idx = self.add_string_constant("freq");

                // Stack order for MakeObject expects [key, value, key, value].
                self.emit_const(value_idx, line);
                self.compile_expr(&value.node, value.span.start.line)?;
                self.emit_const(freq_idx, line);
                self.compile_expr(&freq.node, freq.span.start.line)?;
                self.emit_byte(OpCode::MakeObject as u8, line);
                self.emit_u16(2, line); // 2 key-value pairs
            }

            HirExpr::Error => {
                self.emit_byte(OpCode::None as u8, line);
            }
        }

        Ok(())
    }

    fn compile_stmt(&mut self, stmt: &HirStmt, line: u32) -> Result<(), CompileError> {
        match stmt {
            HirStmt::Let {
                id,
                name,
                mutable: _,
                value,
            } => {
                // Every local has its own slot in the frame, reserved when the
                // frame starts. A `let` computes its value and stores it there.
                //
                // For lambda values, the slot is registered *before* compiling
                // the lambda so that the closure body can capture itself as an
                // upvalue (enabling block-scope recursive functions):
                //
                //   let fib = fn(n) { ... fib(n-1) ... }
                //
                // For other values (e.g. `let len = len(arr)`) the slot is
                // registered after the value, so the new name does not shadow
                // same-spelled builtins in its own initializer.
                if matches!(&value.node, HirExpr::Lambda { .. }) {
                    // Register the slot first, so the lambda can capture it.
                    let slot = self.add_local(name, Some(*id));
                    self.def_slots.insert(*id, VarLocation::Local(slot));
                    // Compile the lambda — parent_locals now includes this slot.
                    self.compile_expr(&value.node, value.span.start.line)?;
                    // Write the closure into its slot.
                    self.emit_byte(OpCode::SetLocal as u8, line);
                    self.emit_byte(slot as u8, line);
                    self.emit_byte(OpCode::Pop as u8, line);
                } else {
                    self.compile_expr(&value.node, value.span.start.line)?;
                    let slot = self.store_new_local(name, Some(*id), line);
                    self.def_slots.insert(*id, VarLocation::Local(slot));
                }
            }
            HirStmt::Expr(expr) => {
                self.compile_expr(&expr.node, expr.span.start.line)?;
                self.emit_byte(OpCode::Pop as u8, line);
            }
            HirStmt::Assign { id, value } => {
                self.compile_expr(&value.node, value.span.start.line)?;
                // If the variable isn't in def_slots yet but we're inside a nested
                // function, attempt upvalue resolution (same path as HirExpr::Var).
                // This matters for closures that *write* a captured variable without
                // reading it first — e.g. `fn(f) { freq = f }` where `freq` is only
                // assigned, not read.  The read path inserts Upvalue into def_slots;
                // without this fallback the write path would fail with "undefined".
                if !self.def_slots.contains_key(id) && !self.parent_locals.is_empty() {
                    if let Some(uv_slot) = self.resolve_upvalue(*id) {
                        self.def_slots.insert(*id, VarLocation::Upvalue(uv_slot as u16));
                    }
                }
                match self.def_slots.get(id).cloned() {
                    Some(VarLocation::Local(slot)) => {
                        self.emit_byte(OpCode::SetLocal as u8, line);
                        self.emit_byte(slot as u8, line);
                    }
                    Some(VarLocation::Upvalue(slot)) => {
                        self.emit_byte(OpCode::SetUpvalue as u8, line);
                        self.emit_byte(slot as u8, line);
                    }
                    Some(VarLocation::Global(name)) => {
                        let idx = self.add_string_constant(&name);
                        self.emit_byte(OpCode::SetGlobal as u8, line);
                        self.emit_u16(idx, line);
                    }
                    None => {
                        return Err(CompileError::new(format!(
                            "undefined variable in assignment: {:?}",
                            id
                        )));
                    }
                }
                // All Set* opcodes peek (don't pop) — pop the result
                self.emit_byte(OpCode::Pop as u8, line);
            }
            HirStmt::IndexAssign {
                object_id,
                index,
                value,
            } => {
                // Stack sequence for every target kind:
                //   Get<kind>(slot/name) → [arr]
                //   compile(index)       → [arr, idx]
                //   compile(value)       → [arr, idx, val]
                //   SetIndex             → [arr'] (pops all three, pushes updated arr)
                //   Set<kind>(slot/name) → [arr'] (peeks, writes back to variable)
                //   Pop                  → []
                match self.def_slots.get(object_id).cloned() {
                    Some(VarLocation::Local(slot)) => {
                        self.emit_byte(OpCode::GetLocal as u8, line);
                        self.emit_byte(slot as u8, line);
                        self.compile_expr(&index.node, index.span.start.line)?;
                        self.compile_expr(&value.node, value.span.start.line)?;
                        self.emit_byte(OpCode::SetIndex as u8, line);
                        self.emit_byte(OpCode::SetLocal as u8, line);
                        self.emit_byte(slot as u8, line);
                        self.emit_byte(OpCode::Pop as u8, line);
                    }
                    Some(VarLocation::Upvalue(slot)) => {
                        self.emit_byte(OpCode::GetUpvalue as u8, line);
                        self.emit_byte(slot as u8, line);
                        self.compile_expr(&index.node, index.span.start.line)?;
                        self.compile_expr(&value.node, value.span.start.line)?;
                        self.emit_byte(OpCode::SetIndex as u8, line);
                        self.emit_byte(OpCode::SetUpvalue as u8, line);
                        self.emit_byte(slot as u8, line);
                        self.emit_byte(OpCode::Pop as u8, line);
                    }
                    Some(VarLocation::Global(name)) => {
                        let name_idx = self.add_string_constant(&name);
                        self.emit_byte(OpCode::GetGlobal as u8, line);
                        self.emit_u16(name_idx, line);
                        self.compile_expr(&index.node, index.span.start.line)?;
                        self.compile_expr(&value.node, value.span.start.line)?;
                        self.emit_byte(OpCode::SetIndex as u8, line);
                        self.emit_byte(OpCode::SetGlobal as u8, line);
                        self.emit_u16(name_idx, line);
                        self.emit_byte(OpCode::Pop as u8, line);
                    }
                    None => {
                        return Err(CompileError::new(format!(
                            "undefined variable in index assignment: {:?}",
                            object_id
                        )));
                    }
                }
            }
            HirStmt::PropAssign {
                object_id,
                field,
                value,
            } => {
                // Stack sequence for every target kind:
                //   Get<kind>(slot/name)   → [obj]
                //   compile(value)         → [obj, val]
                //   SetProperty(field_idx) → [obj'] (pops both, pushes updated obj)
                //   Set<kind>(slot/name)   → [obj'] (peeks, writes back)
                //   Pop                    → []
                match self.def_slots.get(object_id).cloned() {
                    Some(VarLocation::Local(slot)) => {
                        self.emit_byte(OpCode::GetLocal as u8, line);
                        self.emit_byte(slot as u8, line);
                        self.compile_expr(&value.node, value.span.start.line)?;
                        let field_idx = self.add_string_constant(field);
                        self.emit_byte(OpCode::SetProperty as u8, line);
                        self.emit_u16(field_idx, line);
                        self.emit_byte(OpCode::SetLocal as u8, line);
                        self.emit_byte(slot as u8, line);
                        self.emit_byte(OpCode::Pop as u8, line);
                    }
                    Some(VarLocation::Upvalue(slot)) => {
                        self.emit_byte(OpCode::GetUpvalue as u8, line);
                        self.emit_byte(slot as u8, line);
                        self.compile_expr(&value.node, value.span.start.line)?;
                        let field_idx = self.add_string_constant(field);
                        self.emit_byte(OpCode::SetProperty as u8, line);
                        self.emit_u16(field_idx, line);
                        self.emit_byte(OpCode::SetUpvalue as u8, line);
                        self.emit_byte(slot as u8, line);
                        self.emit_byte(OpCode::Pop as u8, line);
                    }
                    Some(VarLocation::Global(name)) => {
                        let name_idx = self.add_string_constant(&name);
                        self.emit_byte(OpCode::GetGlobal as u8, line);
                        self.emit_u16(name_idx, line);
                        self.compile_expr(&value.node, value.span.start.line)?;
                        let field_idx = self.add_string_constant(field);
                        self.emit_byte(OpCode::SetProperty as u8, line);
                        self.emit_u16(field_idx, line);
                        self.emit_byte(OpCode::SetGlobal as u8, line);
                        self.emit_u16(name_idx, line);
                        self.emit_byte(OpCode::Pop as u8, line);
                    }
                    None => {
                        return Err(CompileError::new(format!(
                            "undefined variable in property assignment: {:?}",
                            object_id
                        )));
                    }
                }
            }
        }
        Ok(())
    }

    // =========================================================================
    // Music construct compilation
    // =========================================================================

    fn literal_number(&self, expr: &HirExpr, program: &HirProgram) -> Option<f32> {
        match expr {
            HirExpr::Int(v) => Some(*v as f32),
            HirExpr::Float(v) => Some(*v as f32),
            HirExpr::Var(id) => match &program.defs.get(id)?.kind {
                DefKind::Const(value) => self.literal_number(&value.node, program),
                _ => None,
            },
            HirExpr::Unary {
                op: UnaryOp::Neg,
                operand,
            } => self.literal_number(&operand.node, program).map(|v| -v),
            HirExpr::Binary { op, left, right } => {
                let left = self.literal_number(&left.node, program)?;
                let right = self.literal_number(&right.node, program)?;
                match op {
                    BinaryOp::Add => Some(left + right),
                    BinaryOp::Sub => Some(left - right),
                    BinaryOp::Mul => Some(left * right),
                    BinaryOp::Div if right != 0.0 => Some(left / right),
                    BinaryOp::Mod if right != 0.0 => Some(left % right),
                    BinaryOp::Pow => Some(left.powf(right)),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    fn literal_range(&self, expr: &HirExpr, program: &HirProgram) -> Option<(f32, f32)> {
        match expr {
            HirExpr::Range { start, end, .. } => Some((
                self.literal_number(&start.node, program)?,
                self.literal_number(&end.node, program)?,
            )),
            HirExpr::Var(id) => match &program.defs.get(id)?.kind {
                DefKind::Const(value) => self.literal_range(&value.node, program),
                _ => None,
            },
            _ => self.literal_number(expr, program).map(|v| (v, v)),
        }
    }

    fn note_range(
        &self,
        expr: Option<&HirExpr>,
        defaults: (f32, f32),
        curve: NoteExpressionCurve,
        program: &HirProgram,
    ) -> NoteExpressionRange {
        if let Some(HirExpr::Var(id)) = expr {
            if let Some(DefKind::Const(value)) = program.defs.get(id).map(|def| &def.kind) {
                return self.note_range(Some(&value.node), defaults, curve, program);
            }
        }
        let (from, to) = expr
            .and_then(|value| self.literal_range(value, program))
            .unwrap_or(defaults);
        let range = NoteExpressionRange {
            from,
            to,
            curve,
            ..Default::default()
        };
        match expr {
            Some(HirExpr::Line { points }) => range.with_points(
                points
                    .iter()
                    .filter_map(|(position, value)| {
                        Some(NoteExpressionPoint {
                            position: self.literal_number(&position.node, program)?,
                            value: self.literal_number(&value.node, program)?,
                        })
                    })
                    .collect(),
            ),
            _ => range,
        }
    }

    fn note_arg<'a>(args: &'a [HirArg], name: &str, positional: usize) -> Option<&'a HirExpr> {
        args.iter()
            .find(|arg| arg.name.as_deref() == Some(name))
            .or_else(|| args.iter().filter(|arg| arg.name.is_none()).nth(positional))
            .map(|arg| &arg.value.node)
    }

    fn note_curve(&self, expr: Option<&HirExpr>, program: &HirProgram) -> NoteExpressionCurve {
        match expr {
            Some(HirExpr::String(name)) => match name.as_str() {
                "ease_in" | "exponential" => NoteExpressionCurve::EaseIn,
                "ease_out" | "logarithmic" => NoteExpressionCurve::EaseOut,
                "ease_in_out" | "smooth" => NoteExpressionCurve::EaseInOut,
                _ => NoteExpressionCurve::Linear,
            },
            Some(HirExpr::Var(id)) => match program.defs.get(id).map(|d| &d.kind) {
                Some(DefKind::Const(value)) => self.note_curve(Some(&value.node), program),
                _ => NoteExpressionCurve::Linear,
            },
            _ => NoteExpressionCurve::Linear,
        }
    }

    fn note_rate(&self, expr: Option<&HirExpr>, program: &HirProgram) -> NoteExpressionRate {
        match expr {
            Some(HirExpr::Frequency(hz)) => NoteExpressionRate::Hertz(*hz as f32),
            Some(HirExpr::Duration(_)) | Some(HirExpr::Ratio { .. }) => {
                NoteExpressionRate::Beats(self.estimate_note_rate_beats(expr.unwrap(), program).max(1e-4))
            }
            Some(HirExpr::Var(id)) => match program.defs.get(id).map(|d| &d.kind) {
                Some(DefKind::Const(value)) => self.note_rate(Some(&value.node), program),
                _ => NoteExpressionRate::default(),
            },
            Some(other) => NoteExpressionRate::Hertz(
                self.literal_number(other, program).unwrap_or(5.0),
            ),
            None => NoteExpressionRate::Beats(0.5),
        }
    }

    fn estimate_note_rate_beats(&self, expr: &HirExpr, program: &HirProgram) -> f32 {
        match expr {
            HirExpr::Duration(DurationLiteral::Beats(v)) => *v as f32,
            HirExpr::Duration(DurationLiteral::Bars(v)) => (*v * 4.0) as f32,
            HirExpr::Duration(DurationLiteral::Seconds(v)) => (v * 2.0) as f32,
            HirExpr::Duration(DurationLiteral::Milliseconds(v)) => (v / 500.0) as f32,
            HirExpr::Ratio { num, denom } if *denom != 0 => {
                (4.0 * *num as f64 / *denom as f64) as f32
            }
            HirExpr::Var(id) => match program.defs.get(id).map(|d| &d.kind) {
                Some(DefKind::Const(value)) => self.estimate_note_rate_beats(&value.node, program),
                _ => 0.5,
            },
            _ => 0.5,
        }
    }

    fn note_transform_name(&self, transform: &HirExpr, program: &HirProgram) -> Option<String> {
        let HirExpr::Call { callee, .. } = transform else {
            return None;
        };
        match &callee.node {
            HirExpr::Var(id) => program
                .defs
                .get(id)
                .map(|def| def.name.clone())
                .or_else(|| self.builtin_names.get(id).cloned()),
            HirExpr::ModRef(name) => Some(name.clone()),
            _ => None,
        }
    }

    fn with_note_transform(
        &self,
        mut expression: NoteExpression,
        transform: &HirExpr,
        program: &HirProgram,
    ) -> Option<NoteExpression> {
        let HirExpr::Call { args, .. } = transform else {
            return None;
        };
        let name = self.note_transform_name(transform, program)?;
        let curve = self.note_curve(Self::note_arg(args, "curve", usize::MAX), program);

        match name.as_str() {
            "bend" => {
                expression.bend = Some(self.note_range(
                    Self::note_arg(args, "semitones", 0),
                    (0.0, 0.0),
                    curve,
                    program,
                ));
            }
            "vibrato" | "tremolo" => {
                let vibrato = name == "vibrato";
                let mut depth = self.note_range(
                    Self::note_arg(args, if vibrato { "cents" } else { "depth" }, 1),
                    (0.0, if vibrato { 25.0 } else { 0.5 }),
                    curve,
                    program,
                );
                if !vibrato {
                    depth.from = depth.from.clamp(0.0, 1.0);
                    depth.to = depth.to.clamp(0.0, 1.0);
                    for point in std::sync::Arc::make_mut(&mut depth.points) {
                        point.value = point.value.clamp(0.0, 1.0);
                    }
                }
                let periodic = Some(PeriodicNoteExpression {
                    rate: self.note_rate(Self::note_arg(args, "rate", 0), program),
                    depth,
                });
                if vibrato {
                    expression.vibrato = periodic;
                } else {
                    expression.tremolo = periodic;
                }
            }
            _ => return None,
        }
        Some(expression)
    }

    fn emit_note_expression_pairs(&mut self, expression: NoteExpression, line: u32) -> usize {
        let mut count = 0;
        let mut emit = |this: &mut Self, key: &str, value: f64| {
            let key_idx = this.add_string_constant(key);
            this.emit_const(key_idx, line);
            let value_idx = this.chunk.add_constant(Value::Float(value));
            this.emit_const(value_idx, line);
            count += 1;
        };
        let curve_code = |curve: NoteExpressionCurve| match curve {
            NoteExpressionCurve::Linear => 0.0,
            NoteExpressionCurve::EaseIn => 1.0,
            NoteExpressionCurve::EaseOut => 2.0,
            NoteExpressionCurve::EaseInOut => 3.0,
        };

        if let Some(bend) = expression.bend {
            emit(self, "bend_from", bend.from as f64);
            emit(self, "bend_to", bend.to as f64);
            emit(self, "bend_curve", curve_code(bend.curve));
            emit(self, "bend_point_count", bend.points.len() as f64);
            for (i, point) in bend.points.iter().enumerate() {
                emit(
                    self,
                    &format!("bend_point_{i}_position"),
                    point.position as f64,
                );
                emit(self, &format!("bend_point_{i}_value"), point.value as f64);
            }
        }
        for (prefix, periodic) in [
            ("vibrato", expression.vibrato),
            ("tremolo", expression.tremolo),
        ] {
            let Some(periodic) = periodic else { continue };
            match periodic.rate {
                NoteExpressionRate::Beats(v) => {
                    emit(self, &format!("{prefix}_rate_beats"), v as f64)
                }
                NoteExpressionRate::Hertz(v) => emit(self, &format!("{prefix}_rate_hz"), v as f64),
            }
            emit(
                self,
                &format!("{prefix}_point_count"),
                periodic.depth.points.len() as f64,
            );
            for (i, point) in periodic.depth.points.iter().enumerate() {
                emit(
                    self,
                    &format!("{prefix}_point_{i}_position"),
                    point.position as f64,
                );
                emit(
                    self,
                    &format!("{prefix}_point_{i}_value"),
                    point.value as f64,
                );
            }
            emit(self, &format!("{prefix}_from"), periodic.depth.from as f64);
            emit(self, &format!("{prefix}_to"), periodic.depth.to as f64);
            emit(
                self,
                &format!("{prefix}_curve"),
                curve_code(periodic.depth.curve),
            );
        }
        count
    }

    /// Compile a pattern definition to bytecode.
    /// Returns the number of events compiled.
    fn compile_pattern(
        &mut self,
        pattern: &HirPattern,
        program: &HirProgram,
        line: u32,
    ) -> Result<usize, CompileError> {
        let mut event_count = 0;
        let mut current_offset: f64 = 0.0;

        for element in &pattern.elements {
            let events =
                self.compile_pattern_element(&element.node, &mut current_offset, program, line)?;
            event_count += events;
        }

        Ok(event_count)
    }

    /// Compile a single pattern element.
    /// Returns the number of events generated.
    fn compile_pattern_element(
        &mut self,
        element: &HirPatternElement,
        current_offset: &mut f64,
        program: &HirProgram,
        line: u32,
    ) -> Result<usize, CompileError> {
        self.compile_pattern_element_with_expression(
            element,
            current_offset,
            program,
            line,
            NoteExpression::default(),
        )
    }

    fn compile_pattern_element_with_expression(
        &mut self,
        element: &HirPatternElement,
        current_offset: &mut f64,
        program: &HirProgram,
        line: u32,
        expression: NoteExpression,
    ) -> Result<usize, CompileError> {
        match element {
            HirPatternElement::Note {
                pitch,
                duration,
                velocity,
                attributes,
            } => {
                // Handle the case where the pitch is actually a Sequence of notes
                // (due to parser quirk where C4:1/4 >> E4:1/4 becomes a single Note with Sequence pitch)
                if let HirExpr::Sequence { left, right } = &pitch.node {
                    // This is actually multiple notes - extract them
                    let left_count = self.compile_note_from_expr(&left.node, current_offset, velocity, line)?;
                    let right_count = self.compile_note_from_expr(&right.node, current_offset, velocity, line)?;
                    return Ok(left_count + right_count);
                }

                // Use the HIR's duration field directly; fall back to the WithDuration
                // wrapper on the pitch node for the legacy codegen path.  The old code
                // always called extract_pitch_and_duration(&pitch.node) which returns
                // (pitch, pitch) for bare Pitch nodes — using the MIDI number as the
                // duration and causing every note to fall back to 1.0 beats.
                let (actual_pitch, actual_duration): (&HirExpr, &HirExpr) =
                    match &pitch.node {
                        HirExpr::WithDuration { expr: inner, duration: dur_inner } => {
                            // Legacy: pitch expression itself carries the duration.
                            (&inner.node, &dur_inner.node)
                        }
                        _ => {
                            // Normal: pitch and duration are separate HIR fields.
                            (&pitch.node, &duration.node)
                        }
                    };
                // Extract per-note pan from the note's attribute map, if present.
                // e.g. `A4:2(pan: -0.8)` sets pan=-0.8 for just this note.
                let pan = attributes.get("pan");
                self.emit_note_event_with_pan(
                    actual_pitch,
                    actual_duration,
                    velocity,
                    current_offset,
                    line,
                    pan,
                    expression.clone(),
                )?;
                *current_offset += self.estimate_duration_beats_from_expr(actual_duration);
                Ok(1)
            }

            HirPatternElement::Rest { duration } => {
                // Create a rest event object
                let dur_key = self.add_string_constant("duration");
                self.emit_const(dur_key, line);
                self.compile_expr(&duration.node, duration.span.start.line)?;

                let offset_key = self.add_string_constant("offset");
                self.emit_const(offset_key, line);
                let offset_idx = self.chunk.add_constant(Value::Float(*current_offset));
                self.emit_const(offset_idx, line);

                let rest_key = self.add_string_constant("rest");
                self.emit_const(rest_key, line);
                self.emit_byte(OpCode::True as u8, line);

                self.emit_byte(OpCode::MakeObject as u8, line);
                self.emit_u16(3, line);

                *current_offset += self.estimate_duration_beats(&duration.node);

                Ok(1)
            }

            HirPatternElement::Chord {
                pitches,
                duration,
                attributes,
            } => {
                // Create pitches array
                for pitch in pitches {
                    self.compile_expr(&pitch.node, pitch.span.start.line)?;
                }
                self.emit_byte(OpCode::MakeArray as u8, line);
                self.emit_u16(pitches.len() as u16, line);

                // Stash the pitches array in a temp local so we can push it after
                // the "pitches" key.  The array is currently on top of the stack.
                // We must do SetLocal *before* pushing any key string, because
                // SetLocal peeks the stack top — an earlier version mistakenly
                // emitted `push "pitches"` before SetLocal, which caused SetLocal
                // to capture the key string instead of the array.
                let temp_slot = self.add_local("__chord_pitches__", None);
                self.emit_byte(OpCode::SetLocal as u8, line);
                self.emit_byte(temp_slot as u8, line);
                self.emit_byte(OpCode::Pop as u8, line);

                // Build the chord event object: key first, then value.
                let pitches_key = self.add_string_constant("pitches");
                self.emit_const(pitches_key, line);
                self.emit_byte(OpCode::GetLocal as u8, line);
                self.emit_byte(temp_slot as u8, line);

                let dur_key = self.add_string_constant("duration");
                self.emit_const(dur_key, line);
                self.compile_expr(&duration.node, duration.span.start.line)?;

                let vel_key = self.add_string_constant("velocity");
                self.emit_const(vel_key, line);
                // Use per-chord velocity attribute if present; otherwise default to 0.8.
                if let Some(vel_node) = attributes.get("velocity") {
                    self.compile_expr(&vel_node.node, vel_node.span.start.line)?;
                } else {
                    let vel_idx = self.chunk.add_constant(Value::Float(0.8));
                    self.emit_const(vel_idx, line);
                }

                let offset_key = self.add_string_constant("offset");
                self.emit_const(offset_key, line);
                let offset_idx = self.chunk.add_constant(Value::Float(*current_offset));
                self.emit_const(offset_idx, line);

                // Per-chord pan attribute: `[E4 G4]:2(pan: -0.5)` places the
                // entire chord in the L channel.
                let mut num_pairs = if let Some(pan_node) = attributes.get("pan") {
                    let pan_key = self.add_string_constant("pan");
                    self.emit_const(pan_key, line);
                    self.compile_expr(&pan_node.node, pan_node.span.start.line)?;
                    5
                } else {
                    4
                };

                num_pairs += self.emit_note_expression_pairs(expression, line);

                self.emit_byte(OpCode::MakeObject as u8, line);
                self.emit_u16(num_pairs as u16, line);

                *current_offset += self.estimate_duration_beats(&duration.node);

                // Clean up temp local
                self.locals.pop();

                Ok(1)
            }

            HirPatternElement::Sequence(elements) => {
                let mut count = 0;
                for elem in elements {
                    count += self.compile_pattern_element_with_expression(
                        &elem.node,
                        current_offset,
                        program,
                        line,
                        expression.clone(),
                    )?;
                }
                Ok(count)
            }

            HirPatternElement::Parallel(elements) => {
                let start_offset = *current_offset;
                let mut max_end: f64 = start_offset;
                let mut count = 0;

                for elem in elements {
                    let elem_start = start_offset;
                    *current_offset = elem_start;
                    count += self.compile_pattern_element_with_expression(
                        &elem.node,
                        current_offset,
                        program,
                        line,
                        expression.clone(),
                    )?;
                    if *current_offset > max_end {
                        max_end = *current_offset;
                    }
                }
                *current_offset = max_end;
                Ok(count)
            }

            HirPatternElement::Reference(def_id) => {
                // Inline the referenced pattern's elements at the current offset.
                // Cycles (`pattern a = b` / `pattern b = a`) would otherwise blow
                // the stack, so we maintain a visited set of patterns currently
                // being expanded.
                if !self.expanding_patterns.insert(*def_id) {
                    let name = program
                        .defs
                        .get(def_id)
                        .map(|d| d.name.clone())
                        .unwrap_or_else(|| "<unknown>".into());
                    return Err(CompileError::new(format!(
                        "cyclic pattern reference: `{}` ultimately references itself",
                        name
                    )));
                }

                let result = match program.defs.get(def_id).map(|d| &d.kind) {
                    Some(DefKind::Pattern(target)) => {
                        let mut count = 0;
                        for elem in &target.elements {
                            count += self.compile_pattern_element_with_expression(
                                &elem.node,
                                current_offset,
                                program,
                                line,
                                expression.clone(),
                            )?;
                        }
                        Ok(count)
                    }
                    Some(other) => Err(CompileError::new(format!(
                        "pattern reference points to non-pattern definition (kind: {:?})",
                        std::mem::discriminant(other)
                    ))),
                    None => Err(CompileError::new(
                        "pattern reference points to unknown DefId".to_string(),
                    )),
                };

                self.expanding_patterns.remove(def_id);
                result
            }

            HirPatternElement::Transform { pattern, transform } => {
                let Some(next) =
                    self.with_note_transform(expression.clone(), &transform.node, program)
                else {
                    return Err(CompileError::new(
                        "a pattern-wide transform cannot be nested inside a sequence; group the complete pattern pipeline instead",
                    ));
                };
                self.compile_pattern_element_with_expression(
                    &pattern.node,
                    current_offset,
                    program,
                    line,
                    next,
                )
            }

            HirPatternElement::DrumHit {
                instrument,
                pitch,
                duration,
                velocity,
            } => {
                // Create a pitch-addressed drum-hit event while retaining the
                // row instrument DefId for a future custom-row model.

                // Type marker for drum hit
                let type_key = self.add_string_constant("type");
                self.emit_const(type_key, line);
                let type_val = self.add_string_constant("drum_hit");
                self.emit_const(type_val, line);

                // DefId for runtime lookup
                let def_id_key = self.add_string_constant("def_id");
                self.emit_const(def_id_key, line);
                let def_id_idx = self.chunk.add_constant(Value::Int(instrument.0 as i64));
                self.emit_const(def_id_idx, line);

                // Pitch-addressed kits use the same GM row mapping as the DAW.
                // Keep the DefId metadata above for a future custom-row
                // instrument model, but make today's event a normal scheduled
                // note rather than silently defaulting every row to MIDI 60.
                let pitch_key = self.add_string_constant("pitch");
                self.emit_const(pitch_key, line);
                let pitch_idx = self.chunk.add_constant(Value::Int(*pitch as i64));
                self.emit_const(pitch_idx, line);

                // Velocity
                let vel_key = self.add_string_constant("velocity");
                self.emit_const(vel_key, line);
                if let Some(vel) = velocity {
                    self.compile_expr(&vel.node, vel.span.start.line)?;
                } else {
                    let default_vel = self.chunk.add_constant(Value::Float(1.0));
                    self.emit_const(default_vel, line);
                }

                // Duration
                let dur_key = self.add_string_constant("duration");
                self.emit_const(dur_key, line);
                self.compile_expr(&duration.node, duration.span.start.line)?;

                // Offset
                let offset_key = self.add_string_constant("offset");
                self.emit_const(offset_key, line);
                let offset_idx = self.chunk.add_constant(Value::Float(*current_offset));
                self.emit_const(offset_idx, line);

                self.emit_byte(OpCode::MakeObject as u8, line);
                self.emit_u16(6, line);

                *current_offset += self.estimate_duration_beats(&duration.node);

                Ok(1)
            }
        }
    }

    /// Compile a note from an expression (handles WithDuration, Sequence, etc.)
    fn compile_note_from_expr(
        &mut self,
        expr: &HirExpr,
        current_offset: &mut f64,
        velocity: &Option<HirNode<HirExpr>>,
        line: u32,
    ) -> Result<usize, CompileError> {
        match expr {
            HirExpr::Sequence { left, right } => {
                let left_count = self.compile_note_from_expr(&left.node, current_offset, velocity, line)?;
                let right_count = self.compile_note_from_expr(&right.node, current_offset, velocity, line)?;
                Ok(left_count + right_count)
            }
            HirExpr::WithDuration { expr: inner, duration } => {
                // This is a note with explicit duration
                let pitch = &inner.node;
                let dur = &duration.node;
                self.emit_note_event(pitch, dur, velocity, current_offset, line)?;
                *current_offset += self.estimate_duration_beats_from_expr(dur);
                Ok(1)
            }
            HirExpr::Pitch { .. } => {
                // Just a pitch, use default duration (quarter note)
                let default_dur = HirExpr::Ratio { num: 1, denom: 4 };
                self.emit_note_event(expr, &default_dur, velocity, current_offset, line)?;
                *current_offset += 1.0;
                Ok(1)
            }
            _ => {
                // Unknown expression type, try to emit it as a pitch
                let default_dur = HirExpr::Ratio { num: 1, denom: 4 };
                self.emit_note_event(expr, &default_dur, velocity, current_offset, line)?;
                *current_offset += 1.0;
                Ok(1)
            }
        }
    }



    /// Emit a single note event object
    fn emit_note_event(
        &mut self,
        pitch: &HirExpr,
        duration: &HirExpr,
        velocity: &Option<HirNode<HirExpr>>,
        current_offset: &f64,
        line: u32,
    ) -> Result<(), CompileError> {
        self.emit_note_event_with_pan(
            pitch,
            duration,
            velocity,
            current_offset,
            line,
            None,
            NoteExpression::default(),
        )
    }

    /// Emit a single note event object, with an optional per-note pan override.
    ///
    /// Pan is expressed as a `HirNode<HirExpr>` so it can be any expression
    /// (float literal, `@velocity` context, etc.).  When `None`, the note
    /// inherits the track's pan at scheduling time.
    fn emit_note_event_with_pan(
        &mut self,
        pitch: &HirExpr,
        duration: &HirExpr,
        velocity: &Option<HirNode<HirExpr>>,
        current_offset: &f64,
        line: u32,
        pan: Option<&HirNode<HirExpr>>,
        expression: NoteExpression,
    ) -> Result<(), CompileError> {
        // Push key-value pairs for the note object
        let pitch_key = self.add_string_constant("pitch");
        self.emit_const(pitch_key, line);
        self.compile_expr(pitch, line)?;

        let dur_key = self.add_string_constant("duration");
        self.emit_const(dur_key, line);
        self.compile_expr(duration, line)?;

        let vel_key = self.add_string_constant("velocity");
        self.emit_const(vel_key, line);
        if let Some(vel) = velocity {
            self.compile_expr(&vel.node, vel.span.start.line)?;
        } else {
            let vel_idx = self.chunk.add_constant(Value::Float(0.8));
            self.emit_const(vel_idx, line);
        }

        let offset_key = self.add_string_constant("offset");
        self.emit_const(offset_key, line);
        let offset_idx = self.chunk.add_constant(Value::Float(*current_offset));
        self.emit_const(offset_idx, line);

        let mut num_pairs = if let Some(pan_node) = pan {
            let pan_key = self.add_string_constant("pan");
            self.emit_const(pan_key, line);
            self.compile_expr(&pan_node.node, pan_node.span.start.line)?;
            5
        } else {
            4
        };

        num_pairs += self.emit_note_expression_pairs(expression, line);

        self.emit_byte(OpCode::MakeObject as u8, line);
        self.emit_u16(num_pairs as u16, line);

        Ok(())
    }

    /// Estimate duration in beats from a duration expression.
    fn estimate_duration_beats_from_expr(&self, expr: &HirExpr) -> f64 {
        match expr {
            HirExpr::Duration(dur) => match dur {
                DurationLiteral::Beats(b) => *b,
                DurationLiteral::Bars(b) => *b * 4.0, // Assume 4/4 time
                DurationLiteral::Seconds(s) => *s * 2.0, // Assume 120 BPM
                DurationLiteral::Milliseconds(ms) => *ms / 500.0, // Assume 120 BPM
            },
            HirExpr::Ratio { num, denom } => {
                // Ratio like 1/4 = quarter note = 1 beat
                (*num as f64 / *denom as f64) * 4.0
            }
            // Musical notation (Tier 2.3): a bare number `:N` in duration
            // position is a 1/N note ⇒ 4/N beats (`:4` = 1 beat = a quarter
            // note). This MUST match the runtime scheduler
            // (`duration_value_to_beats` in dispatch.rs); otherwise the
            // compile-time offset advancement disagrees with the played
            // duration and sequential notes overlap or gap. Guard 0 to mirror
            // the runtime (falls back to the 1.0 default).
            HirExpr::Int(n) if *n != 0 => 4.0 / *n as f64,
            HirExpr::Float(f) if *f != 0.0 => 4.0 / *f,
            _ => 1.0,
        }
    }

    /// Estimate duration in beats from a duration expression (old version for compatibility).
    fn estimate_duration_beats(&self, expr: &HirExpr) -> f64 {
        self.estimate_duration_beats_from_expr(expr)
    }

    /// Compile a synth definition as a closure.
    fn compile_synth(
        &mut self,
        synth: &HirSynth,
        name: &str,
        line: u32,
    ) -> Result<(), CompileError> {
        // Save current state — including constant_cache so the new chunk
        // builds its own constants pool from scratch.
        let old_chunk = std::mem::replace(&mut self.chunk, Chunk::new(name));
        let old_locals = std::mem::take(&mut self.locals);
        let old_scope = self.scope_depth;
        let old_ctx_to_local = std::mem::take(&mut self.ctx_to_local);
        let old_constant_cache = std::mem::take(&mut self.constant_cache);

        // Start new scope for synth
        self.scope_depth = 1;

        // Reserve slot 0 for the closure/function itself.
        // The VM's call convention places the closure at bp+0 and arguments
        // starting at bp+1, so locals must start at slot 1.
        self.add_local("", None);

        // Add implicit parameters: @pitch, @gate, @velocity
        // These will be available as context variables in the synth body
        let pitch_slot = self.add_local("@pitch", None);
        let gate_slot = self.add_local("@gate", None);
        let vel_slot = self.add_local("@velocity", None);

        // Map context names to their local slots so @pitch compiles to GetLocal
        self.ctx_to_local.insert("pitch".to_string(), pitch_slot);
        self.ctx_to_local.insert("gate".to_string(), gate_slot);
        self.ctx_to_local.insert("velocity".to_string(), vel_slot);

        self.chunk.arity = 3; // pitch, gate, velocity
        self.chunk.locals = 4; // 1 (closure) + 3 (params)

        // Compile the signal graph
        // First compile all node bindings
        let frame = self.begin_frame(line);
        for (node_name, def_id, node_expr) in &synth.graph.nodes {
            self.compile_expr(&node_expr.node, node_expr.span.start.line)?;
            let slot = self.store_new_local(node_name, Some(*def_id), line);
            self.def_slots.insert(*def_id, VarLocation::Local(slot));
        }

        // Compile mod bindings
        for (mod_name, def_id, mod_expr) in &synth.graph.mods {
            self.compile_expr(&mod_expr.node, mod_expr.span.start.line)?;
            let slot = self.store_new_local(mod_name, Some(*def_id), line);
            self.def_slots.insert(*def_id, VarLocation::Local(slot));
        }

        // Compile the output expression
        self.compile_expr(&synth.graph.output.node, synth.graph.output.span.start.line)?;

        // Emit return
        self.emit_byte(OpCode::Return as u8, line);
        self.finish_frame(frame)?;

        // Restore state
        let func_chunk = std::mem::replace(&mut self.chunk, old_chunk);
        self.locals = old_locals;
        self.scope_depth = old_scope;
        self.ctx_to_local = old_ctx_to_local;
        self.constant_cache = old_constant_cache;

        // Create function value
        let func = crate::vm::Function {
            chunk: func_chunk,
            name: name.to_string(),
            arity: 3, // pitch, gate, velocity
            min_arity: 3,
            defaults: Vec::new(),
            upvalue_count: 0,
            is_variadic: false,
        };

        let func_gc = crate::vm::gc::Gc::new(func);
        let closure = crate::vm::Closure::new(func_gc);
        let closure_gc = crate::vm::gc::Gc::new(closure);

        // Convert HIR waveform kind to audio Waveform
        let waveform = synth.metadata.waveform.map(|wk| {
            use crate::hir::WaveformKind;
            match wk {
                WaveformKind::Sine => crate::audio::Waveform::Sine,
                WaveformKind::Saw => crate::audio::Waveform::Saw,
                WaveformKind::Square => crate::audio::Waveform::Square,
                WaveformKind::Triangle => crate::audio::Waveform::Triangle,
            }
        });

        // Emit as Synth value (closure + waveform metadata)
        let idx = self.chunk.add_constant(Value::Synth {
            closure: closure_gc,
            waveform,
            adsr: synth.metadata.adsr,
            pitch_env: None,
        });

        self.emit_byte(OpCode::ConstLong as u8, line);
        self.emit_u16(idx, line);

        Ok(())
    }

    /// The parameters of the instrument that `callee` refers to, when the
    /// call sits in a synth or instrument body that has its own `@pitch`.
    fn instrument_call_params(&self, callee: &HirExpr) -> Option<Vec<crate::hir::HirParam>> {
        let HirExpr::Var(id) = callee else {
            return None;
        };
        let params = self.instrument_params.get(id)?;
        let in_note_body = ["pitch", "gate", "velocity"]
            .iter()
            .all(|name| self.ctx_to_local.contains_key(*name));
        in_note_body.then(|| params.clone())
    }

    /// Compile `instrument_name(param: value, …)` inside a synth or instrument
    /// body. The instrument's closure takes `@pitch`, `@gate`, `@velocity` and
    /// then its own parameters, so the call passes the caller's three note
    /// inputs, then each parameter: by name, else by position, else its
    /// default.
    fn compile_instrument_call(
        &mut self,
        callee: &HirNode<HirExpr>,
        args: &[crate::hir::HirArg],
        line: u32,
    ) -> Result<(), CompileError> {
        let params = self.instrument_call_params(&callee.node).unwrap_or_default();
        let instrument = match &callee.node {
            HirExpr::Var(id) => self.builtin_names.get(id).cloned().unwrap_or_default(),
            _ => String::new(),
        };
        for arg in args {
            if let Some(name) = &arg.name {
                if !params.iter().any(|p| &p.name == name) {
                    return Err(CompileError::new(format!(
                        "Instrument `{instrument}` has no parameter `{name}`."
                    )));
                }
            }
        }
        let positional: Vec<_> = args.iter().filter(|a| a.name.is_none()).collect();
        if positional.len() > params.len() {
            return Err(CompileError::new(format!(
                "Instrument `{instrument}` takes {} parameters, but the call passes {}.",
                params.len(),
                positional.len()
            )));
        }

        self.compile_expr(&callee.node, callee.span.start.line)?;
        for note_input in ["pitch", "gate", "velocity"] {
            let slot = self.ctx_to_local[note_input];
            self.emit_byte(OpCode::GetLocal as u8, line);
            self.emit_byte(slot as u8, line);
        }
        let mut positional = positional.into_iter();
        for param in &params {
            let named = args.iter().find(|a| a.name.as_deref() == Some(param.name.as_str()));
            match named.or_else(|| positional.next()) {
                Some(arg) => self.compile_expr(&arg.value.node, arg.value.span.start.line)?,
                None => match &param.default {
                    Some(default) => self.compile_expr(&default.node, default.span.start.line)?,
                    None => self.emit_byte(OpCode::None as u8, line),
                },
            }
        }
        self.emit_byte(OpCode::Call as u8, line);
        self.emit_byte((3 + params.len()) as u8, line);
        Ok(())
    }

    /// Compile an instrument definition as a closure.
    fn compile_instrument(
        &mut self,
        inst: &crate::hir::HirInstrument,
        name: &str,
        line: u32,
    ) -> Result<(), CompileError> {
        // Save current state — including constant_cache so the new chunk
        // builds its own constants pool from scratch.
        let old_chunk = std::mem::replace(&mut self.chunk, Chunk::new(name));
        let old_locals = std::mem::take(&mut self.locals);
        let old_scope = self.scope_depth;
        let old_ctx_to_local = std::mem::take(&mut self.ctx_to_local);
        let old_constant_cache = std::mem::take(&mut self.constant_cache);

        // Start new scope for instrument
        self.scope_depth = 1;

        // Reserve slot 0 for the closure/function itself.
        // The VM's call convention places the closure at bp+0 and arguments
        // starting at bp+1, so locals must start at slot 1.
        self.add_local("", None);

        // Instruments have implicit parameters: @pitch, @gate, @velocity
        // Plus any user-defined parameters
        let pitch_slot = self.add_local("@pitch", None);
        let gate_slot = self.add_local("@gate", None);
        let vel_slot = self.add_local("@velocity", None);

        // Map context names to their local slots so @pitch compiles to GetLocal
        self.ctx_to_local.insert("pitch".to_string(), pitch_slot);
        self.ctx_to_local.insert("gate".to_string(), gate_slot);
        self.ctx_to_local.insert("velocity".to_string(), vel_slot);

        // Add user-defined parameters
        for param in &inst.params {
            let slot = self.add_local(&param.name, Some(param.def_id));
            self.def_slots.insert(param.def_id, VarLocation::Local(slot));
        }

        let total_params = 3 + inst.params.len();
        self.chunk.arity = total_params as u8;
        self.chunk.locals = total_params as u16 + 1; // +1 for closure slot

        // Compile the signal graph
        // First compile all node bindings
        let frame = self.begin_frame(line);
        for (node_name, def_id, node_expr) in &inst.graph.nodes {
            self.compile_expr(&node_expr.node, node_expr.span.start.line)?;
            let slot = self.store_new_local(node_name, Some(*def_id), line);
            self.def_slots.insert(*def_id, VarLocation::Local(slot));
        }

        // Compile mod bindings
        for (mod_name, def_id, mod_expr) in &inst.graph.mods {
            self.compile_expr(&mod_expr.node, mod_expr.span.start.line)?;
            let slot = self.store_new_local(mod_name, Some(*def_id), line);
            self.def_slots.insert(*def_id, VarLocation::Local(slot));
        }

        // Compile the output expression
        self.compile_expr(&inst.graph.output.node, inst.graph.output.span.start.line)?;

        // Emit return
        self.emit_byte(OpCode::Return as u8, line);
        self.finish_frame(frame)?;

        // Restore state
        let func_chunk = std::mem::replace(&mut self.chunk, old_chunk);
        self.locals = old_locals;
        self.scope_depth = old_scope;
        self.ctx_to_local = old_ctx_to_local;
        self.constant_cache = old_constant_cache;

        // Create function value
        let func = crate::vm::Function {
            chunk: func_chunk,
            name: name.to_string(),
            arity: total_params as u8,
            min_arity: total_params as u8,
            defaults: Vec::new(),
            upvalue_count: 0,
            is_variadic: false,
        };

        let func_gc = crate::vm::gc::Gc::new(func);
        let closure = crate::vm::Closure::new(func_gc);
        let closure_gc = crate::vm::gc::Gc::new(closure);
        let idx = self.chunk.add_constant(Value::Closure(closure_gc));

        self.emit_byte(OpCode::ConstLong as u8, line);
        self.emit_u16(idx, line);

        Ok(())
    }

    /// Compile an effect definition as a closure.
    fn compile_effect(
        &mut self,
        effect: &crate::hir::HirEffect,
        name: &str,
        line: u32,
    ) -> Result<(), CompileError> {
        // Save current state — including constant_cache so the new chunk
        // builds its own constants pool from scratch.
        let old_chunk = std::mem::replace(&mut self.chunk, Chunk::new(name));
        let old_locals = std::mem::take(&mut self.locals);
        let old_scope = self.scope_depth;
        let old_constant_cache = std::mem::take(&mut self.constant_cache);

        // Start new scope for effect
        self.scope_depth = 1;

        // Effects have implicit @input parameter plus user-defined parameters
        let _input_slot = self.add_local("@input", None);

        // Add user-defined parameters
        for param in &effect.params {
            self.add_local(&param.name, None);
        }

        let total_params = 1 + effect.params.len();
        self.chunk.arity = total_params as u8;
        self.chunk.locals = total_params as u16;
        let frame = self.begin_frame(line);

        // Compile the effect body
        match &effect.body {
            crate::hir::HirEffectBody::Chain(expr) => {
                // Chain: the expression is the entire signal chain
                self.compile_expr(&expr.node, expr.span.start.line)?;
            }
            crate::hir::HirEffectBody::Function { input_name, body } => {
                // Function style: has explicit input binding
                // Add the input name as a local aliasing @input
                // Load @input to initialize the alias
                self.emit_byte(OpCode::GetLocal as u8, line);
                self.emit_byte(0, line); // @input is at slot 0
                let _alias_slot = self.store_new_local(input_name, None, line);

                self.compile_expr(&body.node, body.span.start.line)?;
            }
        }

        // Emit return
        self.emit_byte(OpCode::Return as u8, line);
        self.finish_frame(frame)?;

        // Restore state
        let func_chunk = std::mem::replace(&mut self.chunk, old_chunk);
        self.locals = old_locals;
        self.scope_depth = old_scope;
        self.constant_cache = old_constant_cache;

        // Create function value
        let func = crate::vm::Function {
            chunk: func_chunk,
            name: name.to_string(),
            arity: total_params as u8,
            min_arity: total_params as u8,
            defaults: Vec::new(),
            upvalue_count: 0,
            is_variadic: false,
        };

        let func_gc = crate::vm::gc::Gc::new(func);
        let closure = crate::vm::Closure::new(func_gc);
        let closure_gc = crate::vm::gc::Gc::new(closure);
        let idx = self.chunk.add_constant(Value::Closure(closure_gc));

        self.emit_byte(OpCode::ConstLong as u8, line);
        self.emit_u16(idx, line);

        Ok(())
    }

    // =========================================================================
    // Helper methods
    // =========================================================================

    fn emit_byte(&mut self, byte: u8, line: u32) {
        self.chunk.write(byte, line);
        self.operands.track(byte);
    }

    fn emit_u16(&mut self, value: u16, line: u32) {
        self.chunk.write_u16(value, line);
        self.operands.track((value >> 8) as u8);
        self.operands.track(value as u8);
    }

    fn emit_const(&mut self, idx: u16, line: u32) {
        if idx < 256 {
            self.emit_byte(OpCode::Const as u8, line);
            self.emit_byte(idx as u8, line);
        } else {
            self.emit_byte(OpCode::ConstLong as u8, line);
            self.emit_u16(idx, line);
        }
    }

    fn emit_jump(&mut self, op: OpCode, line: u32) -> usize {
        let depth = self.operands.depth;
        self.emit_byte(op as u8, line);
        self.emit_byte(0xff, line);
        self.emit_byte(0xff, line);
        let offset = self.chunk.code.len() - 2;
        self.operands.jumps.insert(offset, depth);
        offset
    }

    fn patch_jump(&mut self, offset: usize) {
        // `offset` is the byte position of the first placeholder argument byte (returned by
        // emit_jump).  Both `Jump` and `JumpIfFalse` compute their target as
        //   frame.ip_at_handler_start + stored_offset
        // where frame.ip_at_handler_start == offset.  We want the target to be code.len(),
        // so stored_offset = code.len() - offset.  The former `- 2` was incorrect and caused
        // every jump to land 2 bytes before its intended target.
        let jump = self.chunk.code.len() - offset;
        if jump > u16::MAX as usize {
            // Jump too large - would need better error handling
            return;
        }
        self.chunk.code[offset] = (jump >> 8) as u8;
        self.chunk.code[offset + 1] = jump as u8;
        if let Some(depth) = self.operands.jumps.remove(&offset) {
            self.operands.land(depth);
        }
    }

    fn emit_loop(&mut self, loop_start: usize, line: u32) {
        self.emit_byte(OpCode::Loop as u8, line);
        // The Loop handler at runtime subtracts `offset` from `frame.ip`, where
        // `frame.ip` is already one past the Loop opcode byte (pointing at the
        // first operand byte).  It does NOT advance `frame.ip` past the operand
        // before subtracting, so the target is:
        //   frame.ip - offset = (code.len()) - offset
        // We want the target to be `loop_start`, so:
        //   offset = code.len() - loop_start
        // The former `+ 2` was incorrect — it caused every loop to land 2 bytes
        // before the intended target (into local-init code instead of the condition).
        let offset = self.chunk.code.len() - loop_start;
        if offset > u16::MAX as usize {
            return;
        }
        self.emit_u16(offset as u16, line);
    }

    fn add_int_constant(&mut self, value: i64) -> u16 {
        let key = ConstantKey::Int(value);
        if let Some(&idx) = self.constant_cache.get(&key) {
            return idx;
        }
        let idx = self.chunk.add_constant(Value::Int(value));
        self.constant_cache.insert(key, idx);
        idx
    }

    fn add_string_constant(&mut self, value: &str) -> u16 {
        let key = ConstantKey::String(value.to_string());
        if let Some(&idx) = self.constant_cache.get(&key) {
            return idx;
        }
        let idx = self.chunk.add_constant(Value::String(Rc::from(value)));
        self.constant_cache.insert(key, idx);
        idx
    }

    fn begin_scope(&mut self) {
        self.scope_depth += 1;
        self.scope_operands.push(self.operands.depth);
    }

    /// End the innermost scope, which leaves `results` values on the stack.
    /// Its locals stay in their frame slots, which later locals reuse, so no
    /// value is popped. Closures that captured one of them get a copy of its
    /// current value.
    fn end_scope(&mut self, results: u32, line: u32) {
        self.scope_depth -= 1;
        if let (Some(Some(start)), Some(now)) = (self.scope_operands.pop(), self.operands.depth) {
            debug_assert_eq!(
                now,
                start + results,
                "a scope that leaves {results} values began with {start} values above the locals and ends with {now}"
            );
        }
        let n = self.locals.iter().rev()
            .take_while(|l| l.depth > self.scope_depth)
            .count();
        if n > 0 {
            let first = self.locals.len() - n;
            self.emit_byte(OpCode::CloseLocals as u8, line);
            self.emit_byte(first as u8, line);
            self.locals.truncate(first);
        }
    }

    /// Code for a `break` or `continue` before its jump: close the captured
    /// locals declared in the loop, and pop the values that expressions
    /// pushed since the loop began.
    fn leave_loop_body(&mut self, line: u32) {
        let Some(ctx) = self.loop_contexts.last() else { return };
        let first = ctx.locals_len;
        let pending = match (self.operands.depth, ctx.operand_depth) {
            (Some(now), Some(start)) => now.saturating_sub(start),
            _ => 0,
        };
        if self.locals.len() > first {
            self.emit_byte(OpCode::CloseLocals as u8, line);
            self.emit_byte(first as u8, line);
        }
        for _ in 0..pending {
            self.emit_byte(OpCode::Pop as u8, line);
        }
    }

    /// Register a local in the next free frame slot and return the slot.
    ///
    /// Every local of a frame has its own slot. The frame reserves the slots
    /// when it starts (see [`Compiler::begin_frame`]), so a slot never sits
    /// above a value an expression has pushed and not used yet. A scope that
    /// ends gives its slots back for later locals.
    fn add_local(&mut self, name: &str, def_id: Option<DefId>) -> u16 {
        let slot = self.locals.len() as u16;
        self.locals.push(Local {
            _name: name.to_string(),
            depth: self.scope_depth,
            def_id,
            _is_captured: false,
        });
        if slot >= self.chunk.locals {
            self.chunk.locals = slot + 1;
        }
        slot
    }

    /// Register a local and store the value on top of the stack into its
    /// slot, popping it.
    fn store_new_local(&mut self, name: &str, def_id: Option<DefId>, line: u32) -> u16 {
        let slot = self.add_local(name, def_id);
        self.emit_byte(OpCode::SetLocal as u8, line);
        self.emit_byte(slot as u8, line);
        self.emit_byte(OpCode::Pop as u8, line);
        slot
    }

    /// Start a frame's code: reserve the slots of its locals, after the ones
    /// the call fills (the closure and the arguments). The count is known
    /// only at the end, so [`Compiler::finish_frame`] writes it in.
    fn begin_frame(&mut self, line: u32) -> FrameStart {
        let filled_by_call = self.locals.len() as u16;
        let outer_operands = std::mem::replace(&mut self.operands, OperandDepth::new_frame());
        self.emit_byte(OpCode::ReserveLocals as u8, line);
        self.emit_byte(0, line);
        FrameStart { operand: self.chunk.code.len() - 1, filled_by_call, outer_operands }
    }

    /// Write the number of reserved slots into the frame's first instruction.
    fn finish_frame(&mut self, frame: FrameStart) -> Result<(), CompileError> {
        let inner = std::mem::replace(&mut self.operands, frame.outer_operands);
        debug_assert!(inner.partial.is_none(), "a frame ends inside an instruction");
        let slots = self.chunk.locals.max(frame.filled_by_call);
        if slots > 256 {
            return Err(CompileError::new(format!(
                "`{}` has {slots} local values alive at once, and a function can hold 256. \
                 Split it into smaller functions.",
                self.chunk.name
            )));
        }
        self.chunk.code[frame.operand] = (slots - frame.filled_by_call) as u8;
        Ok(())
    }

    /// Extract modulation pattern from an Add expression.
    /// Looks for patterns like: base + ~modref * depth
    /// Returns (base, source_name, depth) if found.
    fn extract_modulation_pattern(&self, left: &HirExpr, right: &HirExpr) -> Option<(f64, String, f64)> {
        // Pattern 1: literal + (~modref * literal)
        if let (Some(base), Some((source, depth))) = (
            self.extract_literal_value(left),
            self.extract_modref_mul(right),
        ) {
            return Some((base, source, depth));
        }

        // Pattern 2: (~modref * literal) + literal
        if let (Some((source, depth)), Some(base)) = (
            self.extract_modref_mul(left),
            self.extract_literal_value(right),
        ) {
            return Some((base, source, depth));
        }

        None
    }

    /// Extract a literal numeric value from an expression.
    fn extract_literal_value(&self, expr: &HirExpr) -> Option<f64> {
        match expr {
            HirExpr::Int(n) => Some(*n as f64),
            HirExpr::Float(f) => Some(*f),
            HirExpr::Frequency(f) => Some(*f),
            _ => None,
        }
    }

    /// Extract modref * literal pattern.
    /// Returns (source_name, depth) if found.
    fn extract_modref_mul(&self, expr: &HirExpr) -> Option<(String, f64)> {
        match expr {
            HirExpr::Binary { op: BinaryOp::Mul, left, right } => {
                // Try modref * literal
                if let (Some(source), Some(depth)) = (
                    self.extract_modref_name(&left.node),
                    self.extract_literal_value(&right.node),
                ) {
                    return Some((source, depth));
                }

                // Try literal * modref
                if let (Some(depth), Some(source)) = (
                    self.extract_literal_value(&left.node),
                    self.extract_modref_name(&right.node),
                ) {
                    return Some((source, depth));
                }

                None
            }
            _ => None,
        }
    }

    /// Extract the name from a ModRef expression.
    fn extract_modref_name(&self, expr: &HirExpr) -> Option<String> {
        match expr {
            HirExpr::ModRef(name) => Some(name.clone()),
            _ => None,
        }
    }
}

impl Default for Compiler {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_compiler_new() {
        let compiler = Compiler::new();
        assert_eq!(compiler.scope_depth, 0);
    }
}

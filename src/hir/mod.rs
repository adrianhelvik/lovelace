//! High-level Intermediate Representation (HIR) for Lovelace.
//!
//! The HIR is produced after:
//! - Name resolution
//! - Desugaring (method calls to function calls, `with` to spreads, etc.)
//! - Scope building
//! - Type attachment

pub mod lower;
pub mod resolve;

use std::collections::HashMap;

use crate::lexer::Span;
use crate::types::Type;

/// Unique identifier for definitions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct DefId(pub u32);

/// Unique identifier for expressions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ExprId(pub u32);

/// A HIR node with span and type information.
#[derive(Debug, Clone)]
pub struct HirNode<T> {
    pub node: T,
    pub span: Span,
    pub ty: Type,
}

impl<T> HirNode<T> {
    pub fn new(node: T, span: Span, ty: Type) -> Self {
        Self { node, span, ty }
    }

    pub fn untyped(node: T, span: Span) -> Self {
        Self {
            node,
            span,
            ty: Type::Any,
        }
    }
}

/// A complete HIR program.
#[derive(Debug, Clone)]
pub struct HirProgram {
    pub items: Vec<HirItem>,
    pub defs: HashMap<DefId, HirDef>,
    pub exports: Vec<Export>,
}

impl HirProgram {
    pub fn new() -> Self {
        Self {
            items: Vec::new(),
            defs: HashMap::new(),
            exports: Vec::new(),
        }
    }
}

impl Default for HirProgram {
    fn default() -> Self {
        Self::new()
    }
}

/// A top-level item in HIR.
#[derive(Debug, Clone)]
pub enum HirItem {
    Def(DefId),
    Import(Import),
    Export(Export),
    /// A top-level expression statement (like `play(demo)`).
    Expr(HirNode<HirExpr>),
}

/// A definition (function, synth, instrument, etc.).
#[derive(Debug, Clone)]
pub struct HirDef {
    pub id: DefId,
    pub name: String,
    pub kind: DefKind,
    pub span: Span,
    pub ty: Type,
}

/// Kind of definition.
#[derive(Debug, Clone)]
pub enum DefKind {
    Const(HirNode<HirExpr>),
    Let {
        mutable: bool,
        value: HirNode<HirExpr>,
    },
    Ctx {
        value: HirNode<HirExpr>,
        transition: Option<CtxTransition>,
    },
    Function(HirFunction),
    Synth(HirSynth),
    Instrument(HirInstrument),
    Effect(HirEffect),
    Pattern(HirPattern),
    Track(HirTrack),
    Section(HirSection),
    Song(HirSong),
    Sample {
        source: HirNode<HirExpr>,
    },
    Bus(HirBus),
    Duck(HirDuck),
    Master(HirMaster),
    Group(HirGroup),
    Type {
        value: Type,
    },
}

/// Context transition for animated values.
#[derive(Debug, Clone)]
pub struct CtxTransition {
    pub target: HirNode<HirExpr>,
    pub duration: HirNode<HirExpr>,
    pub easing: Option<HirNode<HirExpr>>,
}

/// A function definition.
#[derive(Debug, Clone)]
pub struct HirFunction {
    pub params: Vec<HirParam>,
    pub body: HirNode<HirExpr>,
    pub captures: Vec<DefId>,
}

/// A function parameter.
#[derive(Debug, Clone)]
pub struct HirParam {
    pub name: String,
    /// The `DefId` assigned to this parameter by the resolver.  Stored here
    /// so that `compile_function` can register the parameter's local slot
    /// under the correct `DefId`, allowing body expressions that reference
    /// the parameter via `HirExpr::Var(def_id)` to find it.
    pub def_id: DefId,
    pub ty: Type,
    pub default: Option<HirNode<HirExpr>>,
    pub span: Span,
    /// Whether this is a rest/variadic parameter (`...name`).
    /// A variadic parameter collects all extra call arguments into a list.
    pub variadic: bool,
}

/// A synth definition.
#[derive(Debug, Clone)]
pub struct HirSynth {
    pub graph: HirSignalGraph,
    pub metadata: SynthMetadata,
}

/// Metadata extracted from a synth definition for runtime use.
#[derive(Debug, Clone, Default)]
pub struct SynthMetadata {
    /// The primary waveform used by this synth (extracted from oscillator calls).
    pub waveform: Option<WaveformKind>,
    /// Optional ADSR envelope parameters: (attack_s, decay_s, sustain_level, release_s).
    pub adsr: Option<(f64, f64, f32, f64)>,
}

/// Waveform types that can be detected in synth definitions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WaveformKind {
    Sine,
    Saw,
    Square,
    Triangle,
}

/// An instrument definition.
#[derive(Debug, Clone)]
pub struct HirInstrument {
    pub params: Vec<HirParam>,
    pub graph: HirSignalGraph,
    pub macros: Vec<HirMacro>,
}

/// An effect definition.
#[derive(Debug, Clone)]
pub struct HirEffect {
    pub params: Vec<HirParam>,
    pub body: HirEffectBody,
}

/// Effect body (chain or function).
#[derive(Debug, Clone)]
pub enum HirEffectBody {
    Chain(HirNode<HirExpr>),
    Function {
        input_name: String,
        body: HirNode<HirExpr>,
    },
}

/// A pattern definition.
#[derive(Debug, Clone)]
pub struct HirPattern {
    pub elements: Vec<HirNode<HirPatternElement>>,
}

/// A track definition.
#[derive(Debug, Clone)]
pub struct HirTrack {
    pub instrument: HirNode<HirExpr>,
    pub pattern: HirNode<HirExpr>,
    pub effects: Option<HirNode<HirExpr>>,
    pub settings: crate::vm::value::TrackSettings,
}

/// A `group` declaration. Its tracks name it with `group: <name>`.
#[derive(Debug, Clone)]
pub struct HirGroup {
    pub settings: crate::vm::value::GroupSettings,
}

/// A section definition.
#[derive(Debug, Clone)]
pub struct HirSection {
    pub duration: Option<HirNode<HirExpr>>,
    pub tempo: Option<HirNode<HirExpr>>,
    pub ctx: Vec<(String, HirNode<HirExpr>)>,
    pub content: Vec<HirNode<HirExpr>>,
}

/// A song definition.
#[derive(Debug, Clone)]
pub struct HirSong {
    pub ctx: Vec<(String, HirNode<HirExpr>)>,
    pub sections: Vec<DefId>,
    pub structure: Option<HirNode<HirExpr>>,
}

/// A bus definition (mixing bus with send/return routing).
#[derive(Debug, Clone)]
pub struct HirBus {
    /// Inputs routed to this bus.
    pub inputs: Vec<HirNode<HirExpr>>,
    /// Effects chain applied to the bus output.
    pub effects: Option<HirNode<HirExpr>>,
}

/// A duck (sidechain compression) definition.
#[derive(Debug, Clone)]
pub struct HirDuck {
    /// The signal that triggers ducking.
    pub trigger: HirNode<HirExpr>,
    /// The signal to apply ducking to.
    pub target: HirNode<HirExpr>,
    /// Amount to duck (in dB, typically negative).
    pub amount: HirNode<HirExpr>,
    /// Attack time for the ducker.
    pub attack: Option<HirNode<HirExpr>>,
    /// Release time for the ducker.
    pub release: Option<HirNode<HirExpr>>,
}

/// A master output definition.
#[derive(Debug, Clone)]
pub struct HirMaster {
    /// The mix configuration (object with channel levels).
    pub mix: HirNode<HirExpr>,
    /// Effects chain applied to the master output.
    pub effects: Option<HirNode<HirExpr>>,
}

/// A macro definition (instrument parameter macro).
#[derive(Debug, Clone)]
pub struct HirMacro {
    pub name: String,
    pub range: Option<HirNode<HirExpr>>,
    pub mappings: Vec<(String, HirNode<HirExpr>)>,
}

/// Signal graph nodes.
#[derive(Debug, Clone)]
pub struct HirSignalGraph {
    /// Node bindings with their DefIds for variable resolution.
    pub nodes: Vec<(String, DefId, HirNode<HirExpr>)>,
    /// Modulator bindings with their DefIds.
    pub mods: Vec<(String, DefId, HirNode<HirExpr>)>,
    pub output: HirNode<HirExpr>,
}

/// Pattern element in HIR.
#[derive(Debug, Clone)]
pub enum HirPatternElement {
    Note {
        pitch: HirNode<HirExpr>,
        duration: HirNode<HirExpr>,
        velocity: Option<HirNode<HirExpr>>,
        attributes: HashMap<String, HirNode<HirExpr>>,
    },
    Chord {
        pitches: Vec<HirNode<HirExpr>>,
        duration: HirNode<HirExpr>,
        attributes: HashMap<String, HirNode<HirExpr>>,
    },
    Rest {
        duration: HirNode<HirExpr>,
    },
    /// A drum hit that triggers a sample or synth at a specific position.
    /// Used by drum pattern notation (e.g., `kick | x . . . |`).
    DrumHit {
        /// Reference to the instrument (sample or synth).
        instrument: DefId,
        /// GM pitch used by pitch-addressed kit instruments. The DefId remains
        /// available for future user-supplied row instruments; today the
        /// canonical drum names map to the same rows as the DAW editor.
        pitch: u8,
        /// Duration of the hit (for scheduling).
        duration: HirNode<HirExpr>,
        /// Optional velocity (defaults to 1.0).
        velocity: Option<HirNode<HirExpr>>,
    },
    Reference(DefId),
    Sequence(Vec<HirNode<HirPatternElement>>),
    Parallel(Vec<HirNode<HirPatternElement>>),
    Transform {
        pattern: Box<HirNode<HirPatternElement>>,
        transform: HirNode<HirExpr>,
    },
}

/// HIR expression.
#[derive(Debug, Clone)]
pub enum HirExpr {
    // Literals
    Int(i64),
    Float(f64),
    Bool(bool),
    None,
    String(String),
    Pitch {
        midi: u8,
        cents: i8,
    },
    Frequency(f64),
    Duration(DurationLiteral),
    Decibel(f64),
    Ratio {
        num: i64,
        denom: i64,
    },
    Time {
        seconds: f64,
    },
    Key {
        root: u8,
        mode: String,
    },

    // References
    Var(DefId),
    CtxRef(String),
    ModRef(String),

    // Compound
    Array(Vec<HirNode<HirExpr>>),
    Tuple(Vec<HirNode<HirExpr>>),
    Object(Vec<(String, HirNode<HirExpr>)>),

    // Operations
    Binary {
        op: BinaryOp,
        left: Box<HirNode<HirExpr>>,
        right: Box<HirNode<HirExpr>>,
    },
    Unary {
        op: UnaryOp,
        operand: Box<HirNode<HirExpr>>,
    },
    Cast {
        expr: Box<HirNode<HirExpr>>,
        ty: String,
    },
    Call {
        callee: Box<HirNode<HirExpr>>,
        args: Vec<HirArg>,
    },
    Member {
        object: Box<HirNode<HirExpr>>,
        field: String,
    },
    Index {
        object: Box<HirNode<HirExpr>>,
        index: Box<HirNode<HirExpr>>,
    },

    // Control flow
    If {
        condition: Box<HirNode<HirExpr>>,
        then_branch: Box<HirNode<HirExpr>>,
        else_branch: Option<Box<HirNode<HirExpr>>>,
    },
    Match {
        scrutinee: Box<HirNode<HirExpr>>,
        arms: Vec<HirMatchArm>,
    },
    For {
        binding: String,
        binding_id: DefId,
        iterable: Box<HirNode<HirExpr>>,
        body: Box<HirNode<HirExpr>>,
    },
    While {
        condition: Box<HirNode<HirExpr>>,
        body: Box<HirNode<HirExpr>>,
    },
    /// Early return from the current function.
    Return(Option<Box<HirNode<HirExpr>>>),
    /// Break out of the enclosing loop.
    Break,
    /// Continue to the next iteration of the enclosing loop.
    Continue,
    Lambda {
        params: Vec<HirParam>,
        body: Box<HirNode<HirExpr>>,
        captures: Vec<DefId>,
    },
    Block {
        stmts: Vec<HirStmt>,
        result: Option<Box<HirNode<HirExpr>>>,
    },

    // Music-specific
    Line {
        points: Vec<(HirNode<HirExpr>, HirNode<HirExpr>)>,
    },
    Curve {
        easing: Box<HirNode<HirExpr>>,
        points: Vec<(HirNode<HirExpr>, HirNode<HirExpr>)>,
    },
    Range {
        start: Box<HirNode<HirExpr>>,
        end: Box<HirNode<HirExpr>>,
        inclusive: bool,
    },

    // Signal
    Arrow {
        left: Box<HirNode<HirExpr>>,
        right: Box<HirNode<HirExpr>>,
    },
    Pipe {
        value: Box<HirNode<HirExpr>>,
        transform: Box<HirNode<HirExpr>>,
    },
    Parallel {
        left: Box<HirNode<HirExpr>>,
        right: Box<HirNode<HirExpr>>,
    },
    Sequence {
        left: Box<HirNode<HirExpr>>,
        right: Box<HirNode<HirExpr>>,
    },

    // Scheduling
    At {
        expr: Box<HirNode<HirExpr>>,
        time: Box<HirNode<HirExpr>>,
    },
    WithDuration {
        expr: Box<HirNode<HirExpr>>,
        duration: Box<HirNode<HirExpr>>,
    },

    // Audio parameters
    /// Frequency-qualified value (e.g., +1db @ 60hz)
    FreqQualified {
        value: Box<HirNode<HirExpr>>,
        freq: Box<HirNode<HirExpr>>,
    },

    // Error
    Error,
}

/// Duration literal with various representations.
#[derive(Debug, Clone, Copy)]
pub enum DurationLiteral {
    Seconds(f64),
    Milliseconds(f64),
    Bars(f64),
    Beats(f64),
}

/// Binary operators (simplified from AST).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinaryOp {
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    Pow,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    And,
    Or,
    NullCoalesce,
}

/// Unary operators.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnaryOp {
    Neg,
    Not,
}

/// Function call argument.
#[derive(Debug, Clone)]
pub struct HirArg {
    pub name: Option<String>,
    pub value: HirNode<HirExpr>,
}

/// Match arm.
#[derive(Debug, Clone)]
pub struct HirMatchArm {
    pub pattern: HirNode<HirMatchPattern>,
    pub guard: Option<HirNode<HirExpr>>,
    pub body: HirNode<HirExpr>,
}

/// Match pattern.
#[derive(Debug, Clone)]
pub enum HirMatchPattern {
    Wildcard,
    Var(DefId),
    Literal(Box<HirExpr>),
    Tuple(Vec<HirNode<HirMatchPattern>>),
    Array(Vec<HirNode<HirMatchPattern>>),
    Constructor {
        ctor: DefId,
        args: Vec<HirNode<HirMatchPattern>>,
    },
    /// Or-pattern: matches if any alternative matches (`1 | 2 | 3`).
    Or(Vec<HirNode<HirMatchPattern>>),
}

/// Statement in a block.
#[derive(Debug, Clone)]
pub enum HirStmt {
    Let {
        id: DefId,
        name: String,
        mutable: bool,
        value: HirNode<HirExpr>,
    },
    Expr(HirNode<HirExpr>),
    /// `name = val` — reassignment of a mutable local
    Assign {
        id: DefId,
        value: HirNode<HirExpr>,
    },
    /// `arr[idx] = val` — index assignment (value written back to the object variable)
    IndexAssign {
        object_id: DefId,
        index: HirNode<HirExpr>,
        value: HirNode<HirExpr>,
    },
    /// `obj.field = val` — property assignment (value written back to the object variable)
    PropAssign {
        object_id: DefId,
        field: String,
        value: HirNode<HirExpr>,
    },
}

/// Import declaration.
#[derive(Debug, Clone)]
pub struct Import {
    pub path: String,
    pub items: Vec<ImportItem>,
    pub span: Span,
}

/// Single imported item.
#[derive(Debug, Clone)]
pub struct ImportItem {
    pub name: String,
    pub alias: Option<String>,
    pub def_id: Option<DefId>,
}

/// Export declaration.
#[derive(Debug, Clone)]
pub struct Export {
    pub kind: ExportKind,
    pub span: Span,
}

/// Kind of export.
#[derive(Debug, Clone)]
pub enum ExportKind {
    Named { def_id: DefId, name: String },
    Master,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lexer::Location;

    fn test_span() -> Span {
        Span::new(Location::new(0, 1, 1), Location::new(1, 1, 2))
    }

    #[test]
    fn test_hir_node() {
        let node = HirNode::new(HirExpr::Int(42), test_span(), Type::Int);
        assert!(matches!(node.node, HirExpr::Int(42)));
        assert_eq!(node.ty, Type::Int);
    }

    #[test]
    fn test_hir_program() {
        let prog = HirProgram::new();
        assert!(prog.items.is_empty());
        assert!(prog.defs.is_empty());
    }
}

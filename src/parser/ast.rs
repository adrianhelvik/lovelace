//! Abstract Syntax Tree definitions for the Lovelace music DSL.

use crate::lexer::{Accidental, DurationUnit, FrequencyUnit, NoteName, Span};

/// A node wrapped with span information.
#[derive(Debug, Clone)]
pub struct Spanned<T> {
    pub node: T,
    pub span: Span,
}

impl<T> Spanned<T> {
    pub fn new(node: T, span: Span) -> Self {
        Self { node, span }
    }
}

/// The root of the AST representing a complete source file.
#[derive(Debug, Clone)]
pub struct Program {
    pub items: Vec<Spanned<Item>>,
}

impl Program {
    pub fn new(items: Vec<Spanned<Item>>) -> Self {
        Self { items }
    }
}

/// A top-level declaration in a program.
#[derive(Debug, Clone)]
pub enum Item {
    /// `const NAME = expr`
    Const(ConstDecl),
    /// `let name [: Type] = expr`
    Let(LetDecl),
    /// `var name [: Type] = expr`
    Var(VarDecl),
    /// `ctx name = expr [-> expr over expr [easing]]`
    Ctx(CtxDecl),
    /// `fn name[<T>](params) [-> Type] { body }`
    Fn(FnDecl),
    /// `type Name = TypeExpr`
    Type(TypeDecl),
    /// `synth name = expr` or `synth name { ... }`
    Synth(SynthDecl),
    /// `instrument name(params) { ... }`
    Instrument(InstrumentDecl),
    /// `effect name = expr` or `effect name { ... }`
    Effect(EffectDecl),
    /// `pattern name = { ... }` or `pattern name = pattern_expr`
    Pattern(PatternDecl),
    /// `drums name [grid] { ... }`
    Drums(DrumsDecl),
    /// `track name { ... }`
    Track(TrackDecl),
    /// `section name [time @ tempo] { ... }`
    Section(SectionDecl),
    /// `song name { ... }`
    Song(SongDecl),
    /// `piece name { ... }`
    Piece(PieceDecl),
    /// `audio name = ...`
    Audio(AudioDecl),
    /// `sample name = file(...)`
    Sample(SampleDecl),
    /// `duck { ... }`
    Duck(DuckDecl),
    /// `bus name { ... }`
    Bus(BusDecl),
    /// `master { ... }`
    Master(MasterDecl),
    /// `group name { volume: … mute: … }`
    Group(GroupDecl),
    /// `marker "Drop" at bar(8)`
    Marker(MarkerDecl),
    /// `section "Intro" at bar(0) to bar(8)`
    SectionRange(SectionRangeDecl),
    /// `tempo 98 at bar(8)` or `time 3/4 at bar(16)`
    Change(ChangeDecl),
    /// `import { ... } from "path"` or `from "path" import { ... }`
    Import(ImportDecl),
    /// `export ...`
    Export(ExportDecl),
    /// Expression statement (for REPL or implicit returns)
    Expr(Spanned<Expr>),
    /// Assignment: `lvalue = expr`
    Assign(AssignStmt),
    /// Error recovery placeholder
    Error,
}

/// Assignment statement: `name = val`, `arr[i] = val`, `obj.field = val`
#[derive(Debug, Clone)]
pub struct AssignStmt {
    pub target: AssignTarget,
    pub value: Spanned<Expr>,
}

/// The lvalue target of an assignment.
#[derive(Debug, Clone)]
pub enum AssignTarget {
    /// `name = val`
    Var(Spanned<String>),
    /// `name[idx] = val`
    Index {
        object: Spanned<String>,
        index: Spanned<Expr>,
    },
    /// `name.field = val`
    Prop {
        object: Spanned<String>,
        field: Spanned<String>,
    },
}

// =============================================================================
// Declaration types
// =============================================================================

#[derive(Debug, Clone)]
pub struct ConstDecl {
    pub name: Spanned<String>,
    pub value: Spanned<Expr>,
}

#[derive(Debug, Clone)]
pub struct LetDecl {
    pub name: Spanned<String>,
    pub ty: Option<Spanned<TypeExpr>>,
    pub value: Spanned<Expr>,
}

#[derive(Debug, Clone)]
pub struct VarDecl {
    pub name: Spanned<String>,
    pub ty: Option<Spanned<TypeExpr>>,
    pub value: Spanned<Expr>,
}

#[derive(Debug, Clone)]
pub struct CtxDecl {
    pub name: Spanned<String>,
    pub value: Spanned<Expr>,
    pub transition: Option<CtxTransition>,
}

#[derive(Debug, Clone)]
pub struct CtxTransition {
    pub target: Spanned<Expr>,
    pub duration: Spanned<Expr>,
    pub easing: Option<Spanned<Expr>>,
}

#[derive(Debug, Clone)]
pub struct FnDecl {
    pub name: Spanned<String>,
    pub type_params: Vec<Spanned<String>>,
    pub params: Vec<Param>,
    pub return_ty: Option<Spanned<TypeExpr>>,
    pub body: Spanned<Expr>,
}

#[derive(Debug, Clone)]
pub struct Param {
    pub name: Spanned<String>,
    pub ty: Option<Spanned<TypeExpr>>,
    pub default: Option<Spanned<Expr>>,
    /// Whether this is a rest/variadic parameter (`...name`).
    /// A variadic parameter collects all remaining arguments into a list.
    /// It must be the last parameter and cannot have a default value.
    pub variadic: bool,
}

#[derive(Debug, Clone)]
pub struct TypeDecl {
    pub name: Spanned<String>,
    pub value: Spanned<TypeExpr>,
}

#[derive(Debug, Clone)]
pub struct SynthDecl {
    pub name: Spanned<String>,
    /// The name a person gave it, written as a string after the identifier:
    /// `track lead_vocal "Lead Vocal" { … }`. `None` when the identifier is the name.
    pub label: Option<Spanned<String>>,
    pub body: SynthBody,
}

#[derive(Debug, Clone)]
pub enum SynthBody {
    /// Chain form: `= expr`
    Chain(Spanned<Expr>),
    /// Graph form: `{ nodes; out = expr }`
    Graph(SynthGraph),
}

#[derive(Debug, Clone)]
pub struct SynthGraph {
    pub nodes: Vec<NodeDecl>,
    pub mods: Vec<ModDecl>,
    pub out: Spanned<Expr>,
}

#[derive(Debug, Clone)]
pub struct NodeDecl {
    pub name: Spanned<String>,
    pub value: Spanned<Expr>,
}

#[derive(Debug, Clone)]
pub struct ModDecl {
    pub name: Spanned<String>,
    pub value: Spanned<Expr>,
}

#[derive(Debug, Clone)]
pub struct InstrumentDecl {
    pub name: Spanned<String>,
    pub params: Vec<InstrumentParam>,
    pub body: InstrumentBody,
}

#[derive(Debug, Clone)]
pub struct InstrumentParam {
    pub name: Spanned<String>,
    pub constraint: Option<Spanned<Expr>>,
    pub default: Option<Spanned<Expr>>,
}

#[derive(Debug, Clone)]
pub struct InstrumentBody {
    pub nodes: Vec<NodeDecl>,
    pub mods: Vec<ModDecl>,
    pub lets: Vec<LetDecl>,
    pub out: Spanned<Expr>,
    pub macros: Vec<MacroDecl>,
}

#[derive(Debug, Clone)]
pub struct MacroDecl {
    pub name: Spanned<String>,
    pub param_range: Option<Spanned<Expr>>,
    pub mappings: Vec<MacroMapping>,
}

#[derive(Debug, Clone)]
pub struct MacroMapping {
    pub target: Spanned<String>,
    pub value: Spanned<Expr>,
}

#[derive(Debug, Clone)]
pub struct EffectDecl {
    pub name: Spanned<String>,
    pub params: Vec<Param>,
    pub body: EffectBody,
}

#[derive(Debug, Clone)]
pub enum EffectBody {
    /// Chain form: `= expr`
    Chain(Spanned<Expr>),
    /// Function form: `fn(sig) { ... }`
    Function {
        param: Spanned<String>,
        body: Spanned<Expr>,
    },
}

#[derive(Debug, Clone)]
pub struct PatternDecl {
    pub name: Spanned<String>,
    /// The name a person gave it, written as a string after the identifier:
    /// `track lead_vocal "Lead Vocal" { … }`. `None` when the identifier is the name.
    pub label: Option<Spanned<String>>,
    pub body: Vec<Spanned<PatternElement>>,
}

#[derive(Debug, Clone)]
pub enum PatternElement {
    /// A single note: `C4:1/4(velocity: 0.8)`
    Note(NoteExpr),
    /// A chord: `[C4 E4 G4]:1/2`
    Chord(ChordExpr),
    /// A rest: `r:1/4`
    Rest(Spanned<Expr>),
    /// Reference to another pattern
    PatternRef(Spanned<String>),
    /// Sequence operator: `>>` between elements
    Sequence(Vec<Spanned<PatternElement>>),
    /// Parallel operator: `+` between elements
    Parallel(Vec<Spanned<PatternElement>>),
    /// Pipeline operation on pattern: `pattern |> transform`
    Pipeline(Box<Spanned<PatternElement>>, Spanned<Expr>),
    /// Repetition: `pattern * N` — inline N copies of the inner pattern.
    /// Binds tighter than `>>`, so `A >> B * 2` parses as `A >> (B * 2)`.
    Repeat(Box<Spanned<PatternElement>>, u32),
}

/// A `name: value` pair: a field of an object literal `{ gain: 0.5 }`, an
/// attribute of a note `A4:2(pan: -0.8)` or an override in `with { … }`.
pub type Field = (Spanned<String>, Spanned<Expr>);

/// A `time: value` point of a `line { … }` or `curve(…) { … }` envelope.
pub type EnvelopePoint = (Spanned<Expr>, Spanned<Expr>);

#[derive(Debug, Clone)]
pub struct NoteExpr {
    pub pitch: Spanned<Expr>,
    pub duration: Spanned<Expr>,
    pub attributes: Vec<Field>,
}

#[derive(Debug, Clone)]
pub struct ChordExpr {
    pub pitches: Vec<Spanned<Expr>>,
    pub duration: Spanned<Expr>,
    pub attributes: Vec<Field>,
}

#[derive(Debug, Clone)]
pub struct DrumsDecl {
    pub name: Spanned<String>,
    /// The name a person gave it, written as a string after the identifier:
    /// `track lead_vocal "Lead Vocal" { … }`. `None` when the identifier is the name.
    pub label: Option<Spanned<String>>,
    pub grid: Option<Spanned<Expr>>,
    pub lines: Vec<DrumLine>,
}

#[derive(Debug, Clone)]
pub struct DrumLine {
    pub instrument: Spanned<String>,
    pub pattern: Spanned<String>,
}

#[derive(Debug, Clone)]
pub struct TrackDecl {
    pub name: Spanned<String>,
    /// The name a person gave it, written as a string after the identifier:
    /// `track lead_vocal "Lead Vocal" { … }`. `None` when the identifier is the name.
    pub label: Option<Spanned<String>>,
    pub body: TrackBody,
    /// The `key: value` lines after the play line: `mute: true`, `group: drums`.
    pub settings: Vec<Setting>,
}

/// One `key: value` line of a block of settings.
#[derive(Debug, Clone)]
pub struct Setting {
    pub key: Spanned<String>,
    pub value: Spanned<Expr>,
}

/// `group drums "Drums" { volume: 0.8  mute: true }`: tracks that share a
/// level, a mute and a solo. A group has no sound of its own.
#[derive(Debug, Clone)]
pub struct GroupDecl {
    pub name: Spanned<String>,
    pub label: Option<Spanned<String>>,
    pub settings: Vec<Setting>,
}

/// `marker "Drop" at bar(8)`: a named place on the timeline. It plays nothing.
#[derive(Debug, Clone)]
pub struct MarkerDecl {
    pub name: Spanned<String>,
    pub at: Spanned<Expr>,
    pub settings: Vec<Setting>,
}

/// `section "Intro" at bar(0) to bar(8)`: a named stretch of the timeline. It
/// plays nothing.
#[derive(Debug, Clone)]
pub struct SectionRangeDecl {
    pub name: Spanned<String>,
    pub start: Spanned<Expr>,
    pub end: Spanned<Expr>,
}

/// What a [`ChangeDecl`] changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChangeKind {
    /// `tempo 98 at bar(8)`: the tempo in BPM.
    Tempo,
    /// `time 3/4 at bar(16)`: the time signature.
    Time,
}

/// `tempo 98 at bar(8)` or `time 3/4 at bar(16)`: from that bar on, the song
/// plays at another tempo or in another meter. Tracks run across the change.
#[derive(Debug, Clone)]
pub struct ChangeDecl {
    pub kind: ChangeKind,
    /// The new tempo, `98`, or the new time signature, `3/4`.
    pub value: Spanned<Expr>,
    /// `bar(n)`, counted from the start of the song.
    pub at: Spanned<Expr>,
}

#[derive(Debug, Clone)]
pub struct TrackBody {
    pub instrument: Spanned<Expr>,
    /// What the track plays. For a list of clips, an empty array: the clips
    /// are in `clips`.
    pub pattern: Spanned<Expr>,
    /// `plays [ hook at bar(8) for 8bars { loop: true }, … ]`: the clips of the
    /// track, each a pattern placed on the timeline. `None` when the track
    /// plays one pattern expression.
    pub clips: Option<Vec<ClipPlacement>>,
    pub effects: Option<Spanned<Expr>>,
}

/// One clip of a track: `hook "Hook" at bar(8) for 8bars { loop: true }`.
#[derive(Debug, Clone)]
pub struct ClipPlacement {
    /// The pattern the clip plays.
    pub pattern: Spanned<String>,
    /// The clip's name, written as a string after the pattern.
    pub label: Option<Spanned<String>>,
    /// Where the clip starts: `bar(n)` or `beat(n)`, from the start of the
    /// section that plays the track.
    pub at: Spanned<Expr>,
    /// How long the clip lasts: `8bars`, `6beats`.
    pub length: Spanned<Expr>,
    /// `loop`, `mute`, `transpose`, `gain`, `fade_in`, `fade_out`, `color`,
    /// `note` and `locked`.
    pub settings: Vec<Setting>,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct SectionDecl {
    pub name: Spanned<String>,
    /// The name a person gave it, written as a string after the identifier:
    /// `track lead_vocal "Lead Vocal" { … }`. `None` when the identifier is the name.
    pub label: Option<Spanned<String>>,
    pub time_spec: Option<TimeSpec>,
    pub body: SectionBody,
}

#[derive(Debug, Clone)]
pub struct TimeSpec {
    pub duration: Spanned<Expr>,
    pub tempo: Spanned<Expr>,
}

#[derive(Debug, Clone)]
pub struct SectionBody {
    pub ctx: Vec<CtxDecl>,
    pub content: Vec<Spanned<Expr>>,
}

#[derive(Debug, Clone)]
pub struct SongDecl {
    pub name: Spanned<String>,
    /// The song's title, written as a string after the identifier:
    /// `song daw_session "Copper Sunrise" { … }`.
    pub label: Option<Spanned<String>>,
    pub body: SongBody,
}

#[derive(Debug, Clone)]
pub struct SongBody {
    pub ctx: Vec<CtxDecl>,
    pub sections: Vec<Spanned<Item>>,
    pub structure: Option<Spanned<Expr>>,
}

#[derive(Debug, Clone)]
pub struct PieceDecl {
    pub name: Spanned<String>,
    pub body: Spanned<Expr>,
}

#[derive(Debug, Clone)]
pub struct AudioDecl {
    pub name: Spanned<String>,
    pub value: Spanned<Expr>,
}

#[derive(Debug, Clone)]
pub struct SampleDecl {
    pub name: Spanned<String>,
    pub source: Spanned<Expr>,
}

#[derive(Debug, Clone)]
pub struct DuckDecl {
    pub trigger: Spanned<Expr>,
    pub target: Spanned<Expr>,
    pub amount: Spanned<Expr>,
    pub attack: Option<Spanned<Expr>>,
    pub release: Option<Spanned<Expr>>,
}

#[derive(Debug, Clone)]
pub struct BusDecl {
    pub name: Spanned<String>,
    /// The name a person gave it, written as a string after the identifier:
    /// `track lead_vocal "Lead Vocal" { … }`. `None` when the identifier is the name.
    pub label: Option<Spanned<String>>,
    pub inputs: Spanned<Expr>,
    pub effects: Option<Spanned<Expr>>,
}

#[derive(Debug, Clone)]
pub struct MasterDecl {
    pub mix: Spanned<Expr>,
    pub effects: Option<Spanned<Expr>>,
}

#[derive(Debug, Clone)]
pub struct ImportDecl {
    pub path: Spanned<String>,
    pub items: Vec<ImportItem>,
}

#[derive(Debug, Clone)]
pub struct ImportItem {
    pub name: Spanned<String>,
    pub alias: Option<Spanned<String>>,
}

#[derive(Debug, Clone)]
pub struct ExportDecl {
    pub items: Vec<ExportItem>,
}

#[derive(Debug, Clone)]
pub enum ExportItem {
    /// `export song name`
    Named {
        kind: Option<Spanned<String>>,
        name: Spanned<String>,
    },
    /// `export master`
    Master,
}

// =============================================================================
// Expression types
// =============================================================================

/// An expression in the Lovelace DSL.
#[derive(Debug, Clone)]
pub enum Expr {
    // Literals
    /// Integer: `42`
    Integer(i64),
    /// Float: `3.14`
    Float(f64),
    /// String: `"hello"`
    String(String),
    /// Boolean: `true`, `false`
    Bool(bool),
    /// Null literal: `none`
    None,
    /// Pitch: `C4`, `F#3`, `C-1`
    Pitch {
        note: NoteName,
        accidental: Option<Accidental>,
        /// Signed: octave −1 holds MIDI 0–11. See [`crate::lexer::TokenKind::Pitch`].
        octave: i8,
    },
    /// Frequency: `440hz`, `2.5khz`
    Frequency { value: f64, unit: FrequencyUnit },
    /// Duration: `100ms`, `2.5s`, `8bars`
    Duration { value: f64, unit: DurationUnit },
    /// Decibel: `6db`, `-3db`
    Decibel(f64),
    /// Octaves: `2oct`
    Octaves(f64),
    /// Percent: `40%`
    Percent(f64),
    /// Ratio: `4/4`, `1/8`
    Ratio { num: i64, denom: i64 },
    /// Additive ratio: `3+3+2/8`
    AdditiveRatio { parts: Vec<i64>, denom: i64 },
    /// Time: `1:30`, `0:01:30`
    Time {
        hours: Option<u32>,
        minutes: u32,
        seconds: u32,
    },

    // References
    /// Identifier: `foo`
    Ident(String),
    /// Pitch reference: `@pitch`
    AtRef(String),
    /// Modulator reference: `~lfo`
    ModRef(String),

    // Compound
    /// Array: `[1, 2, 3]`
    Array(Vec<Spanned<Expr>>),
    /// Object: `{ foo: 1, bar: 2 }`
    Object(Vec<Field>),
    /// Tuple: `(a, b, c)`
    Tuple(Vec<Spanned<Expr>>),

    // Operations
    /// Binary operation: `a + b`
    Binary {
        op: BinaryOp,
        left: Box<Spanned<Expr>>,
        right: Box<Spanned<Expr>>,
    },
    /// Unary operation: `-x`, `!x`
    Unary {
        op: UnaryOp,
        operand: Box<Spanned<Expr>>,
    },
    /// Type cast: `x as float`, `x as int`, `x as string`, `x as bool`
    Cast {
        expr: Box<Spanned<Expr>>,
        ty: String,
    },
    /// Function call: `foo(a, b)`
    Call {
        callee: Box<Spanned<Expr>>,
        args: Vec<CallArg>,
    },
    /// Method call: `x.foo(a, b)`
    MethodCall {
        receiver: Box<Spanned<Expr>>,
        method: Spanned<String>,
        args: Vec<CallArg>,
    },
    /// Member access: `x.foo`
    Member {
        object: Box<Spanned<Expr>>,
        field: Spanned<String>,
    },
    /// Index access: `x[0]`
    Index {
        object: Box<Spanned<Expr>>,
        index: Box<Spanned<Expr>>,
    },

    // Control flow
    /// If expression: `if cond { ... } else { ... }`
    If {
        condition: Box<Spanned<Expr>>,
        then_branch: Box<Spanned<Expr>>,
        else_branch: Option<Box<Spanned<Expr>>>,
    },
    /// Match expression: `match x { ... }`
    Match {
        scrutinee: Box<Spanned<Expr>>,
        arms: Vec<MatchArm>,
    },
    /// For loop: `for i in 0..10 { ... }`
    For {
        binding: Spanned<String>,
        iterable: Box<Spanned<Expr>>,
        body: Box<Spanned<Expr>>,
    },
    /// While loop: `while cond { ... }`
    While {
        condition: Box<Spanned<Expr>>,
        body: Box<Spanned<Expr>>,
    },
    /// Early return: `return expr?`
    Return(Option<Box<Spanned<Expr>>>),
    /// Break out of a loop: `break`
    Break,
    /// Continue to next loop iteration: `continue`
    Continue,
    /// Lambda: `fn(x) { x * 2 }` or `|x| x * 2`
    Lambda {
        params: Vec<Param>,
        body: Box<Spanned<Expr>>,
    },
    /// Block: `{ stmt; stmt; expr }`
    Block {
        statements: Vec<Spanned<Item>>,
        result: Option<Box<Spanned<Expr>>>,
    },

    // Music-specific
    /// Line envelope: `line { 0: 0, 1s: 1, 2s: 0 }`
    Line {
        points: Vec<EnvelopePoint>,
    },
    /// Curve envelope: `curve(ease) { 0: 0, 1s: 1 }`
    Curve {
        easing: Box<Spanned<Expr>>,
        points: Vec<EnvelopePoint>,
    },
    /// Drum kit: `kit { C2: pad("Kick", kick()), D2: snare() }`. Each entry
    /// is a pitch and the pad that plays at it.
    Kit {
        pads: Vec<(Spanned<Expr>, Spanned<Expr>)>,
    },
    /// Range: `0..10`
    Range {
        start: Box<Spanned<Expr>>,
        end: Box<Spanned<Expr>>,
        inclusive: bool,
    },
    /// Key specification: `C major`, `F# minor`
    Key {
        root: Spanned<String>,
        mode: Spanned<String>,
    },
    /// With modifier: `track with { pattern: alt }`
    With {
        base: Box<Spanned<Expr>>,
        overrides: Vec<Field>,
    },
    /// At timing: `sample at beat(0)`
    At {
        expr: Box<Spanned<Expr>>,
        time: Box<Spanned<Expr>>,
    },
    /// Duration suffix: `track:8bars`
    DurationSuffix {
        expr: Box<Spanned<Expr>>,
        duration: Box<Spanned<Expr>>,
    },

    // Grouping
    /// Parenthesized expression
    Paren(Box<Spanned<Expr>>),

    // Error
    /// Error placeholder for recovery
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinaryOp {
    // Arithmetic
    Add,      // +
    Sub,      // -
    Mul,      // *
    Div,      // /
    Mod,      // %
    Pow,      // ^

    // Comparison
    Eq,       // ==
    Ne,       // !=
    Lt,       // <
    Le,       // <=
    Gt,       // >
    Ge,       // >=

    // Logical
    And,      // &&
    Or,       // ||
    NullCoalesce, // ??

    // Signal flow
    Arrow,    // ->
    Sequence, // >>
    Pipe,     // |>

    // Modulation: `800hz ~ lfo(1/4) * 2oct`
    Modulate, // ~

    // Range
    Range,          // ..
    RangeInclusive, // ..=

    // Frequency qualification
    At,       // @
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnaryOp {
    Neg,      // -
    Not,      // !
    AtRef,    // @
    ModRef,   // ~
}

#[derive(Debug, Clone)]
pub struct CallArg {
    pub name: Option<Spanned<String>>,
    pub value: Spanned<Expr>,
}

#[derive(Debug, Clone)]
pub struct MatchArm {
    pub pattern: Spanned<Pattern>,
    pub guard: Option<Spanned<Expr>>,
    pub body: Spanned<Expr>,
}

/// A pattern for matching (in match expressions, function parameters, etc.)
#[derive(Debug, Clone)]
pub enum Pattern {
    /// Wildcard: `_`
    Wildcard,
    /// Identifier binding: `x`
    Ident(String),
    /// Literal: `42`, `"hello"`
    Literal(Box<Expr>),
    /// Tuple destructuring: `(a, b)`
    Tuple(Vec<Spanned<Pattern>>),
    /// Array destructuring: `[a, b, rest..]`
    Array(Vec<Spanned<Pattern>>),
    /// Constructor pattern: `Some(x)`
    Constructor {
        name: Spanned<String>,
        args: Vec<Spanned<Pattern>>,
    },
    /// Or-pattern: `1 | 2 | 3`
    Or(Vec<Spanned<Pattern>>),
}

// =============================================================================
// Type expressions
// =============================================================================

/// A type expression.
#[derive(Debug, Clone)]
pub enum TypeExpr {
    /// Named type: `int`, `Signal<float>`
    Named {
        name: Spanned<String>,
        args: Vec<Spanned<TypeExpr>>,
    },
    /// Function type: `fn(int, int) -> int`
    Function {
        params: Vec<Spanned<TypeExpr>>,
        ret: Box<Spanned<TypeExpr>>,
    },
    /// Tuple type: `(int, string)`
    Tuple(Vec<Spanned<TypeExpr>>),
    /// Array type: `[int]`
    Array(Box<Spanned<TypeExpr>>),
    /// Union type: `"clean" | "growl"`
    Union(Vec<Spanned<TypeExpr>>),
    /// Range constraint: `0.0..1.0`
    Range {
        start: Box<Spanned<Expr>>,
        end: Box<Spanned<Expr>>,
    },
    /// Literal type (for string unions)
    Literal(String),
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lexer::Location;

    fn test_span() -> Span {
        Span::new(Location::new(0, 1, 1), Location::new(1, 1, 2))
    }

    #[test]
    fn test_spanned() {
        let spanned = Spanned::new(42, test_span());
        assert_eq!(spanned.node, 42);
    }

    #[test]
    fn test_program() {
        let program = Program::new(vec![]);
        assert!(program.items.is_empty());
    }

    #[test]
    fn test_expr_variants() {
        let _int = Expr::Integer(42);
        let _float = Expr::Float(2.5);
        let _string = Expr::String("hello".to_string());
        let _bool = Expr::Bool(true);
        let _ident = Expr::Ident("foo".to_string());
    }
}

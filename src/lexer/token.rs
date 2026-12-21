/// Location in source text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Location {
    pub offset: usize,
    pub line: u32,
    pub column: u32,
}

impl Location {
    pub fn new(offset: usize, line: u32, column: u32) -> Self {
        Self { offset, line, column }
    }
}

impl Default for Location {
    fn default() -> Self {
        Self { offset: 0, line: 1, column: 1 }
    }
}

/// Span in source text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    pub start: Location,
    pub end: Location,
}

impl Span {
    pub fn new(start: Location, end: Location) -> Self {
        Self { start, end }
    }
}

/// A lexical token.
#[derive(Debug, Clone, PartialEq)]
pub struct Token {
    pub kind: TokenKind,
    pub span: Span,
    pub preceded_by_whitespace: bool,
    pub followed_by_whitespace: bool,
}

impl Token {
    pub fn new(kind: TokenKind, span: Span) -> Self {
        Self {
            kind,
            span,
            preceded_by_whitespace: false,
            followed_by_whitespace: false,
        }
    }
}

/// Note name (A through G).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoteName {
    A,
    B,
    C,
    D,
    E,
    F,
    G,
}

/// Accidental (sharp or flat).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Accidental {
    Sharp,
    Flat,
}

/// Frequency unit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrequencyUnit {
    Hz,
    Khz,
}

/// Duration unit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DurationUnit {
    Ms,
    S,
    Beats,
    Bars,
}

/// Lexer error.
#[derive(Debug, Clone, PartialEq)]
pub enum LexError {
    UnexpectedChar(char),
    UnterminatedString,
    UnterminatedIpa,
    UnterminatedBlockComment,
    InvalidNumber(String),
    InvalidEscape(char),
    InvalidPitch(String),
}

/// Token kind.
#[derive(Debug, Clone, PartialEq)]
pub enum TokenKind {
    // Literals
    Integer(i64),
    Float(f64),
    String(String),
    Ipa(String),
    True,
    False,
    None,
    Pitch {
        note: NoteName,
        accidental: Option<Accidental>,
        /// Scientific pitch notation octave. Signed because MIDI 0–11 lives in
        /// octave −1 (`C-1` … `B-1`) — the DAW's piano roll can reach it, so
        /// the lexer has to be able to read back what the emitter writes.
        octave: i8,
    },
    Frequency {
        value: f64,
        unit: FrequencyUnit,
    },
    Duration {
        value: f64,
        unit: DurationUnit,
    },
    Decibel(f64),
    /// Octaves: `2oct`, the amount of a modulator on a frequency.
    Octaves(f64),
    /// Percent: `40%`, the amount of a modulator as a share of a value's range.
    PercentOf(f64),
    Ratio {
        num: i64,
        denom: i64,
    },
    AdditiveRatio {
        parts: Vec<i64>,
        denom: i64,
    },
    Time {
        hours: Option<u32>,
        minutes: u32,
        seconds: u32,
    },

    // Identifiers & Keywords
    Ident(String),

    // Keywords
    Fn,
    Let,
    Var,
    Const,
    Ctx,
    Type,
    Match,
    If,
    Else,
    For,
    While,
    In,
    Return,
    Break,
    Continue,
    Import,
    Export,
    From,
    As,
    Synth,
    Instrument,
    Effect,
    Track,
    Pattern,
    Drums,
    Section,
    Song,
    Piece,
    Layer,
    Bus,
    Master,
    Node,
    Mod,
    Audio,
    Sample,
    Duck,
    With,
    At,
    Plays,
    Over,
    Out,

    // Operators
    AtSign,
    Tilde,
    Bang,
    Minus,
    Plus,
    Star,
    Slash,
    Caret,
    Percent,
    Arrow,
    Pipe,
    DoubleGt,
    EqEq,
    // Compound assignment
    PlusEq,
    MinusEq,
    StarEq,
    SlashEq,
    BangEq,
    Lt,
    LtEq,
    Gt,
    GtEq,
    AmpAmp,
    PipePipe,
    DotDot,
    DotDotDot,
    DotDotEq,
    QuestionQuestion,
    Eq,
    Colon,
    Dot,
    Comma,
    Semi,
    Question,
    Underscore,
    PipeGt,
    Amp,

    // Delimiters
    LBrace,
    RBrace,
    LBracket,
    RBracket,
    LParen,
    RParen,

    // Comments (preserved for doc generation)
    LineComment(String),
    BlockComment(String),
    DocComment(String),

    // Special
    Eof,
    Error(LexError),
}

impl std::fmt::Display for TokenKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let s = match self {
            // Literals — show type name so error reads "expected <integer>"
            TokenKind::Integer(n)      => return write!(f, "{}", n),
            TokenKind::Float(n)        => return write!(f, "{}", n),
            TokenKind::String(s)       => return write!(f, "\"{}\"", s),
            TokenKind::Ident(s)        => return write!(f, "{}", s),
            TokenKind::True            => "true",
            TokenKind::False           => "false",
            TokenKind::None            => "none",
            TokenKind::Pitch { .. }    => "<pitch>",
            TokenKind::Frequency { .. }=> "<frequency>",
            TokenKind::Duration { .. } => "<duration>",
            TokenKind::Ipa(_) => "<IPA pronunciation>",
            TokenKind::Decibel(_)      => "<decibel>",
            TokenKind::Octaves(_)      => "<octaves>",
            TokenKind::PercentOf(_)    => "<percent>",
            TokenKind::Ratio { .. }    => "<ratio>",
            TokenKind::AdditiveRatio { .. } => "<additive-ratio>",
            TokenKind::Time { .. }     => "<time>",
            // Keywords — show the keyword text
            TokenKind::Fn        => "fn",
            TokenKind::Let       => "let",
            TokenKind::Var       => "var",
            TokenKind::Const     => "const",
            TokenKind::Ctx       => "ctx",
            TokenKind::Type      => "type",
            TokenKind::Match     => "match",
            TokenKind::If        => "if",
            TokenKind::Else      => "else",
            TokenKind::For       => "for",
            TokenKind::While     => "while",
            TokenKind::In        => "in",
            TokenKind::Return    => "return",
            TokenKind::Break     => "break",
            TokenKind::Continue  => "continue",
            TokenKind::Import    => "import",
            TokenKind::Export    => "export",
            TokenKind::From      => "from",
            TokenKind::As        => "as",
            TokenKind::Synth     => "synth",
            TokenKind::Instrument=> "instrument",
            TokenKind::Effect    => "effect",
            TokenKind::Track     => "track",
            TokenKind::Pattern   => "pattern",
            TokenKind::Drums     => "drums",
            TokenKind::Section   => "section",
            TokenKind::Song      => "song",
            TokenKind::Piece     => "piece",
            TokenKind::Layer     => "layer",
            TokenKind::Bus       => "bus",
            TokenKind::Master    => "master",
            TokenKind::Node      => "node",
            TokenKind::Mod       => "mod",
            TokenKind::Audio     => "audio",
            TokenKind::Sample    => "sample",
            TokenKind::Duck      => "duck",
            TokenKind::With      => "with",
            TokenKind::At        => "at",
            TokenKind::Plays     => "plays",
            TokenKind::Over      => "over",
            TokenKind::Out       => "out",
            // Operators and punctuation
            TokenKind::AtSign     => "@",
            TokenKind::Tilde      => "~",
            TokenKind::Bang       => "!",
            TokenKind::Minus      => "-",
            TokenKind::Plus       => "+",
            TokenKind::Star       => "*",
            TokenKind::Slash      => "/",
            TokenKind::Caret      => "^",
            TokenKind::Percent    => "%",
            TokenKind::Arrow      => "->",
            TokenKind::Pipe       => "|",
            TokenKind::DoubleGt   => ">>",
            TokenKind::EqEq       => "==",
            TokenKind::PlusEq     => "+=",
            TokenKind::MinusEq    => "-=",
            TokenKind::StarEq     => "*=",
            TokenKind::SlashEq    => "/=",
            TokenKind::BangEq     => "!=",
            TokenKind::Lt         => "<",
            TokenKind::LtEq       => "<=",
            TokenKind::Gt         => ">",
            TokenKind::GtEq       => ">=",
            TokenKind::AmpAmp     => "&&",
            TokenKind::PipePipe   => "||",
            TokenKind::DotDot     => "..",
            TokenKind::DotDotDot  => "...",
            TokenKind::DotDotEq   => "..=",
            TokenKind::QuestionQuestion => "??",
            TokenKind::Eq         => "=",
            TokenKind::Colon      => ":",
            TokenKind::Dot        => ".",
            TokenKind::Comma      => ",",
            TokenKind::Semi       => ";",
            TokenKind::Question   => "?",
            TokenKind::Underscore => "_",
            TokenKind::PipeGt     => "|>",
            TokenKind::Amp        => "&",
            // Delimiters
            TokenKind::LBrace   => "{",
            TokenKind::RBrace   => "}",
            TokenKind::LBracket => "[",
            TokenKind::RBracket => "]",
            TokenKind::LParen   => "(",
            TokenKind::RParen   => ")",
            // Comments
            TokenKind::LineComment(_)  => "<line-comment>",
            TokenKind::BlockComment(_) => "<block-comment>",
            TokenKind::DocComment(_)   => "<doc-comment>",
            // Special
            TokenKind::Eof         => "<end of file>",
            TokenKind::Error(_)    => "<lex error>",
        };
        f.write_str(s)
    }
}

impl TokenKind {
    /// Returns true if this token is a keyword.
    pub fn is_keyword(&self) -> bool {
        matches!(
            self,
            TokenKind::Fn
                | TokenKind::Let
                | TokenKind::Var
                | TokenKind::Const
                | TokenKind::Ctx
                | TokenKind::Type
                | TokenKind::Match
                | TokenKind::If
                | TokenKind::Else
                | TokenKind::For
                | TokenKind::While
                | TokenKind::In
                | TokenKind::Import
                | TokenKind::Export
                | TokenKind::From
                | TokenKind::As
                | TokenKind::Synth
                | TokenKind::Instrument
                | TokenKind::Effect
                | TokenKind::Track
                | TokenKind::Pattern
                | TokenKind::Drums
                | TokenKind::Section
                | TokenKind::Song
                | TokenKind::Piece
                | TokenKind::Layer
                | TokenKind::Bus
                | TokenKind::Master
                | TokenKind::Node
                | TokenKind::Mod
                | TokenKind::Audio
                | TokenKind::Sample
                | TokenKind::Duck
                | TokenKind::With
                | TokenKind::At
                | TokenKind::Plays
                | TokenKind::Over
                | TokenKind::Out
                | TokenKind::Return
                | TokenKind::Break
                | TokenKind::Continue
                | TokenKind::True
                | TokenKind::False
                | TokenKind::None
        )
    }
}

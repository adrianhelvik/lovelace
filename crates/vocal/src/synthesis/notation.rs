//! Vocal directions retain their anchors until the singer has pronounced
//! the line. The same score can be performed at another tempo or recast.

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Notation {
    /// One description per segment of the score, including pauses.
    pub rows: Vec<Row>,
    pub movements: Vec<Movement>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Row {
    pub label: Option<String>,
    pub caption: Option<String>,
    /// Named note starts, as (name, zero-based position) pairs.
    pub labels: Vec<(String, usize)>,
    /// A short source location for errors discovered at performance time.
    pub source: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Movement {
    pub scope: Scope,
    pub start: Point,
    pub end: Point,
    /// Named gestures are applied before direct edits at the same scope.
    pub gesture: Option<String>,
    pub strength: f32,
    pub smooth: bool,
    pub shape: Shape,
    pub source: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    Phrase,
    Row(usize),
    Local(usize),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Point {
    /// A qualified row name. Unqualified points use the enclosing scope.
    pub row: Option<String>,
    pub anchor: Anchor,
    /// Signed seconds in performance time. Musical offsets already include rate.
    pub offset: f64,
}

impl From<Anchor> for Point {
    fn from(anchor: Anchor) -> Self {
        Self {
            row: None,
            anchor,
            offset: 0.0,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Anchor {
    Start,
    Beat,
    Vowel,
    Offglide,
    Coda,
    End,
    Note(usize),
    NamedNote(String),
    PhoneStart(Selector),
    PhoneEnd(Selector),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Selector {
    Index(usize),
    Sound(String),
}

/// Control knots use authored units. None represents the inherited value.
#[derive(Clone, Debug, PartialEq)]
pub enum Shape {
    Lanes(Vec<Lane>),
    Frames(Vec<Keyframe>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Lane {
    pub control: Control,
    pub relative: bool,
    pub values: Vec<Option<f32>>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Keyframe {
    pub position: Position,
    pub fields: Vec<Assignment>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Position {
    /// 0 through 1, inside this movement.
    Fraction(f64),
    At(Point),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Assignment {
    pub control: Control,
    pub relative: bool,
    pub value: Option<f32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Control {
    Sung,
    Bend,
    Gain,
    Vibrato,
    VibratoRate,
    Breath,
    Roughness,
    Tension,
    Density,
    Metal,
    Twang,
}

impl Control {
    pub fn name(self) -> &'static str {
        match self {
            Control::Sung => "sung",
            Control::Bend => "bend",
            Control::Gain => "gain",
            Control::Vibrato => "vibrato",
            Control::VibratoRate => "vibrato_rate",
            Control::Breath => "breath",
            Control::Roughness => "roughness",
            Control::Tension => "tension",
            Control::Density => "density",
            Control::Metal => "metal",
            Control::Twang => "twang",
        }
    }

    /// Bounds for absolute targets in the control's authored units.
    pub fn bounds(self) -> (f32, f32) {
        match self {
            Control::Bend => (-24.0, 24.0),
            Control::Gain => (-96.0, 24.0),
            Control::Vibrato => (0.0, 2.0),
            Control::VibratoRate => (0.5, 12.0),
            Control::Tension => (-1.0, 1.0),
            _ => (0.0, 1.0),
        }
    }
}

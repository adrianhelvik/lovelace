//! What a document says about solids, materials and worlds.

use serde::{Deserialize, Serialize};

use super::{Texture, Vec3};
use crate::types::{BlendMode, Color, Dimension};

/// A `solid`: a thing with depth that can be placed in a world.
#[derive(Debug, Clone, PartialEq)]
pub struct Solid {
    pub name: String,
    pub kind: SolidKind,
    pub size: Size,
    /// How far edges are rounded, in world units. Small by default.
    pub bevel: Option<f64>,
    pub material: MaterialSpec,
}

#[derive(Debug, Clone, PartialEq)]
pub enum SolidKind {
    Box,
    Sphere,
    Cylinder,
    Cone,
    Torus,
    Capsule,
    /// A shape given depth.
    Extrude {
        shape: String,
        depth: Option<f64>,
    },
    /// A shape turned around its left edge, as on a potter's wheel.
    Lathe {
        shape: String,
    },
    /// A glTF file.
    Model {
        src: String,
        play: Option<Play>,
    },
}

/// How a model moves by itself.
#[derive(Debug, Clone, PartialEq)]
pub struct Play {
    /// One of the animations in its file. The first one without a name.
    pub clip: Option<String>,
    /// Seconds into it. Otherwise it follows the clock, over and over.
    pub moment: Option<f64>,
}

/// Names that can be used as `solid=` without declaring anything.
pub const PRIMITIVES: &[&str] = &["box", "sphere", "cylinder", "cone", "torus", "capsule"];
pub const TEMPLATES: &[&str] = &[
    "box", "sphere", "cylinder", "cone", "torus", "capsule", "extrude", "lathe", "model",
];

impl SolidKind {
    pub fn primitive(name: &str) -> Option<Self> {
        Some(match name {
            "box" => Self::Box,
            "sphere" => Self::Sphere,
            "cylinder" => Self::Cylinder,
            "cone" => Self::Cone,
            "torus" => Self::Torus,
            "capsule" => Self::Capsule,
            _ => return None,
        })
    }

    pub fn template(&self) -> &'static str {
        match self {
            Self::Box => "box",
            Self::Sphere => "sphere",
            Self::Cylinder => "cylinder",
            Self::Cone => "cone",
            Self::Torus => "torus",
            Self::Capsule => "capsule",
            Self::Extrude { .. } => "extrude",
            Self::Lathe { .. } => "lathe",
            Self::Model { .. } => "model",
        }
    }

    /// The shape it is made from, if any.
    pub fn shape(&self) -> Option<&str> {
        match self {
            Self::Extrude { shape, .. } | Self::Lathe { shape } => Some(shape),
            _ => None,
        }
    }
}

/// Width, height and depth. A side left open follows from the others.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Size {
    pub width: Option<f64>,
    pub height: Option<f64>,
    pub depth: Option<f64>,
    /// The longest side, with the others in proportion.
    pub longest: Option<f64>,
}

impl Size {
    pub fn is_open(&self) -> bool {
        *self == Self::default()
    }

    pub fn sides(&self) -> [Option<f64>; 3] {
        [self.width, self.height, self.depth]
    }
}

/// A top-level `material`.
#[derive(Debug, Clone, PartialEq)]
pub struct MaterialDef {
    pub name: String,
    pub spec: MaterialSpec,
}

/// A material by name, with changes on top.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct MaterialSpec {
    pub base: Option<String>,
    pub fill: Option<Color>,
    /// The second color of a texture, such as the veins in marble.
    pub accent: Option<Color>,
    pub texture: Option<Texture>,
    pub values: Vec<(MaterialValue, f64)>,
}

impl MaterialSpec {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    pub fn colors_mut(&mut self) -> impl Iterator<Item = &mut Color> {
        self.fill.iter_mut().chain(&mut self.accent)
    }
}

/// The numbers that can be set on a material.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum MaterialValue {
    Metal,
    Roughness,
    Clear,
    Bend,
    Coat,
    Fuzz,
    Soft,
    Glow,
    Scale,
    Bump,
    Wear,
}

impl MaterialValue {
    pub const ALL: &'static [(Self, &'static str)] = &[
        (Self::Metal, "metal"),
        (Self::Roughness, "roughness"),
        (Self::Clear, "clear"),
        (Self::Bend, "bend"),
        (Self::Coat, "coat"),
        (Self::Fuzz, "fuzz"),
        (Self::Soft, "soft"),
        (Self::Glow, "glow"),
        (Self::Scale, "scale"),
        (Self::Bump, "bump"),
        (Self::Wear, "wear"),
    ];

    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.iter().find(|(_, n)| *n == name).map(|(v, _)| *v)
    }

    pub fn name(self) -> &'static str {
        Self::ALL
            .iter()
            .find(|(v, _)| *v == self)
            .map_or("", |(_, n)| n)
    }
}

impl Texture {
    pub const ALL: &'static [(Self, &'static str)] = &[
        (Self::Plain, "plain"),
        (Self::Wood, "wood"),
        (Self::Marble, "marble"),
        (Self::Concrete, "concrete"),
        (Self::Brushed, "brushed"),
        (Self::Weave, "weave"),
        (Self::Leather, "leather"),
        (Self::Ripples, "ripples"),
        (Self::Terrazzo, "terrazzo"),
        (Self::Plaster, "plaster"),
        (Self::Hammered, "hammered"),
        (Self::Planks, "planks"),
        (Self::Tiles, "tiles"),
    ];

    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.iter().find(|(_, n)| *n == name).map(|(v, _)| *v)
    }

    pub fn name(self) -> &'static str {
        Self::ALL
            .iter()
            .find(|(v, _)| *v == self)
            .map_or("", |(_, n)| n)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct World {
    pub name: String,
    /// The rectangle it fills in the document. The whole document by default.
    pub at: (f64, f64),
    pub size: Option<Dimension>,
    pub opacity: Option<f64>,
    pub blend: Option<BlendMode>,
    /// Rays per pixel.
    pub samples: Option<u32>,
    /// Stops brighter or darker than the automatic exposure.
    pub exposure: Option<f64>,
    pub light: Option<LightSpec>,
    pub floor: Option<FloorSpec>,
    pub backdrop: Option<BackdropSpec>,
    pub things: Vec<ThingSpec>,
    /// The same things at time zero, before any timeline. The lamps hang around
    /// them, and a camera without a target shows them, so that neither follows
    /// something that moves.
    pub rest: Vec<ThingSpec>,
    pub cameras: Vec<CameraSpec>,
    /// What a timeline has chosen for this moment. The first camera otherwise.
    pub view: Option<View>,
}

impl World {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            at: (0.0, 0.0),
            size: None,
            opacity: None,
            blend: None,
            samples: None,
            exposure: None,
            light: None,
            floor: None,
            backdrop: None,
            things: Vec::new(),
            rest: Vec::new(),
            cameras: Vec::new(),
            view: None,
        }
    }

    pub fn thing(&self, name: &str) -> Option<&ThingSpec> {
        self.things.iter().find(|t| t.name == name)
    }

    /// Every material that is written in this world.
    pub fn materials(&self) -> impl Iterator<Item = &MaterialSpec> {
        self.things
            .iter()
            .map(|t| &t.material)
            .chain(self.floor.iter().map(|f| &f.material))
    }

    pub fn materials_mut(&mut self) -> impl Iterator<Item = &mut MaterialSpec> {
        self.things
            .iter_mut()
            .map(|t| &mut t.material)
            .chain(self.floor.iter_mut().map(|f| &mut f.material))
    }
}

/// Somewhere on the way from one camera to another.
#[derive(Debug, Clone, PartialEq)]
pub struct View {
    pub from: String,
    pub to: String,
    pub progress: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LightSpec {
    pub source: LightSource,
    pub values: Vec<(LightValue, f64)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LightSource {
    Preset(LightPreset),
    /// A file with a picture of a place, all the way around.
    Photo(String),
}

impl LightSource {
    /// What can be said about this light. A lamp has no sun to move.
    pub fn values(&self) -> &'static [LightValue] {
        use LightPreset as P;
        use LightValue as V;
        match self {
            Self::Photo(_) => &[V::Heading, V::Eye, V::Strength],
            Self::Preset(P::Studio | P::Softbox | P::Window | P::Rim | P::Dark) => &[V::Strength],
            Self::Preset(_) => &[V::Sun, V::Heading, V::Haze, V::Clouds, V::Strength],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LightPreset {
    Studio,
    Softbox,
    Window,
    Rim,
    Noon,
    GoldenHour,
    BlueHour,
    Overcast,
    Night,
    Dark,
}

impl LightPreset {
    pub const ALL: &'static [(Self, &'static str, &'static str)] = &[
        (Self::Studio, "studio", "three soft studio lamps"),
        (Self::Softbox, "softbox", "one large lamp straight above"),
        (Self::Window, "window", "daylight from a window on the left"),
        (Self::Rim, "rim", "dark, with bright edges from behind"),
        (Self::Noon, "noon", "high sun and blue sky"),
        (
            Self::GoldenHour,
            "golden-hour",
            "low warm sun, long shadows",
        ),
        (Self::BlueHour, "blue-hour", "just after sunset"),
        (Self::Overcast, "overcast", "even gray daylight"),
        (
            Self::Night,
            "night",
            "a dark blue sky, for things that glow",
        ),
        (Self::Dark, "dark", "only things that glow"),
    ];

    pub fn parse(name: &str) -> Option<Self> {
        let found = Self::ALL.iter().find(|(_, n, _)| *n == name);
        found.map(|(p, _, _)| *p)
    }

    pub fn name(self) -> &'static str {
        Self::ALL
            .iter()
            .find(|(p, _, _)| *p == self)
            .map_or("", |(_, n, _)| n)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum LightValue {
    /// Degrees above the horizon.
    Sun,
    /// Degrees clockwise from straight ahead, seen from above.
    Heading,
    Haze,
    Clouds,
    /// How high above the floor a photo was taken.
    Eye,
    Strength,
}

impl LightValue {
    pub const ALL: &'static [(Self, &'static str)] = &[
        (Self::Sun, "sun"),
        (Self::Heading, "heading"),
        (Self::Haze, "haze"),
        (Self::Clouds, "clouds"),
        (Self::Eye, "eye"),
        (Self::Strength, "strength"),
    ];

    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.iter().find(|(_, n)| *n == name).map(|(v, _)| *v)
    }

    pub fn name(self) -> &'static str {
        Self::ALL
            .iter()
            .find(|(v, _)| *v == self)
            .map_or("", |(_, n)| n)
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct FloorSpec {
    pub material: MaterialSpec,
    pub height: f64,
    /// `floor shadow`: only the shadows that fall on it are drawn.
    pub shadow_only: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum BackdropSpec {
    None,
    Sky,
    Color(Color),
}

/// A `place` inside a world.
#[derive(Debug, Clone, PartialEq)]
pub struct ThingSpec {
    pub name: String,
    pub what: What,
    pub at: Vec3,
    pub stand: Stand,
    pub size: Size,
    /// Multiplies the size. Mostly for timelines.
    pub scale: f64,
    /// Degrees around `x`, `y` and `z`.
    pub rotation: Vec3,
    /// A hidden thing keeps its place, so others can stand on it and cameras
    /// can look at it.
    pub visible: bool,
    pub material: MaterialSpec,
}

#[derive(Debug, Clone, PartialEq)]
pub enum What {
    /// A declared solid, or one of [`PRIMITIVES`].
    Solid(String),
    /// A flat shape or component, standing up like a screen.
    Shape(String),
}

/// Which point of a thing its position refers to.
#[derive(Debug, Clone, PartialEq)]
pub enum Stand {
    /// The middle of its underside.
    Base,
    Center,
    /// Its underside, measured from the top of another thing.
    On(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct CameraSpec {
    pub name: String,
    pub from: Option<Vec3>,
    /// Degrees to the right and up, around what it looks at.
    pub orbit: Option<(f64, f64)>,
    pub distance: Option<f64>,
    pub look: Option<Target>,
    /// Focal length in millimeters on a 36 mm wide picture.
    pub lens: Option<f64>,
    /// The f-number. Low numbers blur what is out of focus.
    pub aperture: Option<f64>,
    pub focus: Option<Target>,
    /// A placed drawing that fills the frame exactly.
    pub fit: Option<String>,
    pub roll: Option<f64>,
    pub exposure: Option<f64>,
}

impl CameraSpec {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            from: None,
            orbit: None,
            distance: None,
            look: None,
            lens: None,
            aperture: None,
            focus: None,
            fit: None,
            roll: None,
            exposure: None,
        }
    }

    /// The names of things it refers to.
    pub fn targets(&self) -> impl Iterator<Item = &str> {
        [&self.look, &self.focus]
            .into_iter()
            .filter_map(|target| match target {
                Some(Target::Thing(name)) => Some(name.as_str()),
                _ => None,
            })
            .chain(self.fit.as_deref())
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Target {
    Thing(String),
    Point(Vec3),
}

/// What a timeline can move on a thing in a world, or on its light.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum WorldProp {
    At,
    Rotation,
    Scale,
    Glow,
    /// 1 or 0. It changes from one moment to the next, when the line ends.
    Visible,
    Light(LightValue),
    Exposure,
}

impl WorldProp {
    pub fn name(self) -> &'static str {
        match self {
            Self::At => "at",
            Self::Rotation => "rotation",
            Self::Scale => "scale",
            Self::Glow => "glow",
            Self::Visible => "visible",
            Self::Light(value) => value.name(),
            Self::Exposure => "exposure",
        }
    }

    /// Properties with three numbers. The others have one.
    pub fn is_vector(self) -> bool {
        matches!(self, Self::At | Self::Rotation)
    }

    /// The value `u` of the way from one end to the other.
    pub fn between(self, from: Vec3, to: Vec3, u: f64) -> Vec3 {
        match self {
            Self::Visible if u < 1.0 => from,
            Self::Visible => to,
            _ => std::array::from_fn(|i| from[i] + (to[i] - from[i]) * u),
        }
    }
}

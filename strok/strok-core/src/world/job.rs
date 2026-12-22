//! The evaluated world: every expression worked out, ready to be drawn.

use serde::{Deserialize, Serialize};

use super::model::MaterialValue;

pub type Vec3 = [f64; 3];

/// Prefix of the `<image href>` that carries an encoded [`WorldJob`].
pub const WORLD_HREF: &str = "strok-world:";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorldJob {
    /// Size of the picture in document units.
    pub width: f64,
    pub height: f64,
    /// The most rays per pixel. Pixels without noise get by with fewer.
    pub samples: u32,
    /// How many times light may bounce before it is ignored.
    pub bounces: u32,
    /// Picks a pattern of noise. The same job always gives the same picture.
    pub noise: u32,
    /// Shadows on the page fade out near the edges, when the picture is only a
    /// part of the page.
    pub fades: bool,
    pub lens: Lens,
    pub light: Light,
    pub backdrop: Backdrop,
    pub floor: Option<Floor>,
    pub things: Vec<Thing>,
    /// The middle of all things at rest, and how far they reach from there.
    /// The lamps of a studio hang around it.
    pub middle: Vec3,
    pub reach: f64,
    /// How far from the middle a camera can stand. The studio is larger.
    pub room: f64,
    /// Drawings used as surfaces. Materials refer to them by index.
    pub pictures: Vec<Picture>,
}

/// Where the picture is taken from.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Lens {
    pub eye: Vec3,
    /// Unit vectors: where the camera points, and which way is up in the frame.
    pub forward: Vec3,
    pub up: Vec3,
    /// Half the width of the view, one unit in front of the eye.
    pub half_width: f64,
    /// Radius of the opening in world units. Zero keeps everything sharp.
    pub opening: f64,
    /// Distance along `forward` that is in focus.
    pub focus: f64,
    /// Exposure in stops, added to the light's own.
    pub exposure: f64,
}

/// The light in the world, apart from things that glow.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Light {
    /// Only what glows by itself.
    Dark,
    /// Sun and sky. Angles are in degrees above the horizon, and clockwise from
    /// the direction behind the viewer.
    Sky {
        sun: f64,
        heading: f64,
        haze: f64,
        clouds: f64,
        strength: f64,
    },
    /// A sky without a sun, brightest straight up.
    Overcast { strength: f64 },
    /// A picture of a real place, all the way around. Its middle is straight
    /// ahead when `heading` is 0.
    Photo {
        path: String,
        /// Changes when the file does.
        version: u64,
        heading: f64,
        /// How high above the floor it was taken.
        eye: f64,
        strength: f64,
    },
    /// Large soft lamps around the scene.
    Studio { rig: Rig, strength: f64 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Rig {
    /// A big lamp above to the left, a weak one to the right, and a strip
    /// behind that draws the edges.
    Studio,
    /// One lamp straight above.
    Softbox,
    /// Daylight from the left, as through a tall window.
    Window,
    /// Little light in front and strong strips behind.
    Rim,
}

/// What the camera sees where there is nothing.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum Backdrop {
    /// Whatever the document has drawn below the world.
    Clear,
    Sky,
    Color(Vec3),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Floor {
    pub height: f64,
    pub material: Material,
    /// The floor itself is not drawn, only the shadows that fall on it.
    pub shadow_only: bool,
}

/// One object. Its form has its final size, so `turn` and `at` only move it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Thing {
    pub name: String,
    pub form: Form,
    pub material: Material,
    /// Columns of a rotation matrix.
    pub turn: [Vec3; 3],
    pub at: Vec3,
}

/// The shape of a [`Thing`]. Every form stands on `y = 0` and is centered
/// around the `y` axis.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Form {
    Box {
        size: Vec3,
        bevel: f64,
    },
    Sphere {
        size: Vec3,
    },
    Cylinder {
        size: Vec3,
        bevel: f64,
    },
    Cone {
        size: Vec3,
        bevel: f64,
    },
    Torus {
        size: Vec3,
    },
    Capsule {
        size: Vec3,
    },
    /// A drawing with no thickness, facing `z`.
    Card {
        width: f64,
        height: f64,
        corner: f64,
    },
    /// The filled areas of a drawing, given depth.
    Extrude {
        svg: String,
        size: Vec3,
        bevel: f64,
    },
    /// An outline turned around the `y` axis. The left edge of the drawing is
    /// the axis.
    Lathe {
        svg: String,
        size: Vec3,
    },
    /// A glTF file, see [`super::object`].
    Model {
        path: String,
        /// Changes when the file does.
        version: u64,
        size: Vec3,
        /// One of its animations, and how many seconds into it.
        clip: Option<(String, f64)>,
        /// Changes to the materials in the file. Without this, the whole model
        /// has the material of the [`Thing`].
        finish: Option<Vec<(MaterialValue, f64)>>,
    },
}

/// A drawing that covers a surface.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Picture {
    pub svg: String,
    /// Proportions of the drawing in document units.
    pub width: f64,
    pub height: f64,
    /// Nothing is there where the drawing is empty.
    pub cut_out: bool,
}

/// How a surface treats light. Colors are linear.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Material {
    pub color: Vec3,
    /// Index into [`WorldJob::pictures`]. Replaces `color`.
    pub picture: Option<usize>,
    /// 0 for paint, wood and plastic. 1 for bare metal.
    pub metal: f64,
    /// 0 for a mirror, 1 for chalk.
    pub roughness: f64,
    /// 1 lets light through, as glass does.
    pub clear: f64,
    /// How much light bends on its way in: 1.33 for water, 1.5 for glass.
    pub bend: f64,
    /// A layer of clear varnish on top.
    pub coat: f64,
    /// Short fibers that catch light along the edges, as on velvet.
    pub fuzz: f64,
    /// How far light travels inside, as in wax and skin.
    pub soft: f64,
    /// Light given off, where 1 is as bright as white paper in this light.
    pub glow: f64,
    pub texture: Texture,
    /// Size of the texture's features in world units.
    pub scale: f64,
    /// Depth of the texture, from 0 for flat.
    pub bump: f64,
    /// Smudges and wear: how much the roughness varies.
    pub wear: f64,
    /// The texture's second color.
    pub accent: Vec3,
    /// Shows its picture exactly as drawn, whatever the light is.
    pub screen: bool,
}

/// A structure that runs through the whole material, like the rings in wood.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[repr(u32)]
pub enum Texture {
    Plain = 0,
    Wood = 1,
    Marble = 2,
    Concrete = 3,
    Brushed = 4,
    Weave = 5,
    Leather = 6,
    Ripples = 7,
    Terrazzo = 8,
    Plaster = 9,
    Hammered = 10,
    Planks = 11,
    Tiles = 12,
}

impl Default for Material {
    fn default() -> Self {
        Self {
            color: [0.6; 3],
            picture: None,
            metal: 0.0,
            roughness: 0.5,
            clear: 0.0,
            bend: 1.5,
            coat: 0.0,
            fuzz: 0.0,
            soft: 0.0,
            glow: 0.0,
            texture: Texture::Plain,
            scale: 1.0,
            bump: 0.0,
            wear: 0.0,
            accent: [0.6; 3],
            screen: false,
        }
    }
}

impl Material {
    pub fn set(&mut self, value: MaterialValue, n: f64) {
        let share = n.clamp(0.0, 1.0);
        match value {
            MaterialValue::Metal => self.metal = share,
            MaterialValue::Roughness => self.roughness = share,
            MaterialValue::Clear => self.clear = share,
            MaterialValue::Bend => self.bend = n.clamp(1.0, 4.0),
            MaterialValue::Coat => self.coat = share,
            MaterialValue::Fuzz => self.fuzz = share,
            MaterialValue::Soft => self.soft = n.max(0.0),
            MaterialValue::Glow => self.glow = n.max(0.0),
            MaterialValue::Scale => self.scale = n.max(1e-5),
            MaterialValue::Bump => self.bump = n.max(0.0),
            MaterialValue::Wear => self.wear = share,
        }
    }
}

impl WorldJob {
    pub fn to_href(&self) -> String {
        format!("{WORLD_HREF}{}", crate::shader::encode(self))
    }

    pub fn from_href(href: &str) -> Option<Self> {
        crate::shader::decode(href.strip_prefix(WORLD_HREF)?)
    }
}

/// Small vector helpers shared by the resolver and the renderer.
pub mod vector {
    use super::Vec3;

    pub fn add(a: Vec3, b: Vec3) -> Vec3 {
        std::array::from_fn(|i| a[i] + b[i])
    }
    pub fn sub(a: Vec3, b: Vec3) -> Vec3 {
        std::array::from_fn(|i| a[i] - b[i])
    }
    pub fn scale(a: Vec3, s: f64) -> Vec3 {
        a.map(|v| v * s)
    }
    pub fn dot(a: Vec3, b: Vec3) -> f64 {
        a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
    }
    pub fn cross(a: Vec3, b: Vec3) -> Vec3 {
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    }
    pub fn length(a: Vec3) -> f64 {
        dot(a, a).sqrt()
    }
    pub fn unit(a: Vec3) -> Vec3 {
        let l = length(a);
        if l > 1e-12 {
            scale(a, 1.0 / l)
        } else {
            [0.0, 0.0, -1.0]
        }
    }
    pub fn mix(a: Vec3, b: Vec3, t: f64) -> Vec3 {
        std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
    }
    /// Multiply a matrix, given as columns, with a vector.
    pub fn turn(m: &[Vec3; 3], v: Vec3) -> Vec3 {
        std::array::from_fn(|i| m[0][i] * v[0] + m[1][i] * v[1] + m[2][i] * v[2])
    }
    /// Rotation by degrees around x, then y, then z.
    pub fn rotation(degrees: Vec3) -> [Vec3; 3] {
        let [x, y, z] = degrees.map(f64::to_radians);
        let (sx, cx) = x.sin_cos();
        let (sy, cy) = y.sin_cos();
        let (sz, cz) = z.sin_cos();
        [
            [cz * cy, sz * cy, -sy],
            [cz * sy * sx - sz * cx, sz * sy * sx + cz * cx, cy * sx],
            [cz * sy * cx + sz * sx, sz * sy * cx - cz * sx, cy * cx],
        ]
    }
}

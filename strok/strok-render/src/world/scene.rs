//! Lays a [`WorldJob`] out the way `trace.wgsl` reads it.

use std::sync::Arc;

use bytemuck::{Pod, Zeroable};
use strok_core::world::vector::{add, cross, dot, length, scale, sub, turn, unit};
use strok_core::world::{Backdrop, Floor, Form, Light, Material, Rig, Vec3, WorldJob};

use super::mesh::Mesh;
use super::sky::{self, Sky};

const PICTURE: u32 = 1;
const SCREEN: u32 = 2;
const CATCHER: u32 = 4;
const LAMP: u32 = 8;
const ONE_SIDED: u32 = 16;

pub const SEES_SOLID: u8 = 1;
pub const SEES_THIN: u8 = 2;
pub const SEES_LAMP: u8 = 4;

const NO_LAMP: u32 = u32::MAX;
/// A glowing mesh with more triangles than this is not aimed at. Paths still
/// find it by chance.
const MOST_LAMPS: usize = 20_000;

#[derive(Debug, Clone, Copy, Default, Pod, Zeroable)]
#[repr(C)]
pub struct Frame {
    pub eye: [f32; 4],
    pub right: [f32; 4],
    pub up: [f32; 4],
    pub forward: [f32; 4],
    pub sun: [f32; 4],
    pub sun_light: [f32; 4],
    pub backdrop: [f32; 4],
    pub sky: [f32; 4],
    pub size: [u32; 2],
    pub first_sample: u32,
    pub samples: u32,
    pub bounces: u32,
    pub seed: u32,
    pub lamps: u32,
    pub thin: u32,
}

#[derive(Debug, Clone, Copy, Default, Pod, Zeroable)]
#[repr(C)]
pub struct Surface {
    color: [f32; 3],
    metal: f32,
    accent: [f32; 3],
    roughness: f32,
    glow: [f32; 3],
    clear: f32,
    absorb: [f32; 3],
    bend: f32,
    coat: f32,
    fuzz: f32,
    soft: f32,
    wear: f32,
    texture: u32,
    scale: f32,
    bump: f32,
    flags: u32,
    pub picture: [u32; 4],
}

#[derive(Debug, Clone, Copy, Default, Pod, Zeroable)]
#[repr(C)]
pub struct Placed {
    /// Rows of the matrix from object to world.
    pub rows: [f32; 12],
    pub first_index: u32,
    pub first_vertex: u32,
    pub surface: u32,
    pub first_lamp: u32,
}

#[derive(Debug, Clone, Copy, Default, Pod, Zeroable)]
#[repr(C)]
pub struct Lamp {
    a: [f32; 3],
    share: f32,
    ab: [f32; 3],
    area: f32,
    ac: [f32; 3],
    chance: f32,
    glow: [f32; 3],
    thing: u32,
}

/// What a mesh is made from. Things with the same shape share one mesh.
#[derive(Debug, Clone, PartialEq)]
pub enum Shape {
    Form(Form),
    Floor(f64),
    Cove {
        radius: f64,
        height: f64,
    },
    /// A lamp: one unit square around the origin, facing `z`.
    Panel,
}

impl Shape {
    /// The same shape always has the same key, also in the next frame.
    pub fn key(&self) -> String {
        format!("{self:?}")
    }

    pub fn build(&self, fonts: &Arc<resvg::usvg::fontdb::Database>) -> Result<Mesh, String> {
        match self {
            Self::Form(form) => super::mesh::build(form, fonts),
            Self::Floor(radius) => Ok(super::mesh::floor(*radius)),
            Self::Cove { radius, height } => Ok(super::mesh::cove(*radius, radius * 0.45, *height)),
            Self::Panel => super::mesh::build(
                &Form::Card {
                    width: 1.0,
                    height: 1.0,
                    corner: 0.0,
                },
                fonts,
            ),
        }
    }
}

/// One thing before its mesh and picture have been laid out in memory.
#[derive(Debug, Clone)]
pub struct Item {
    pub shape: Shape,
    /// Columns of the matrix, and where its origin goes.
    pub turn: [Vec3; 3],
    pub at: Vec3,
    pub surface: Surface,
    /// Index into the pictures of the job, or the lamps' own picture.
    pub picture: Option<PictureRef>,
    pub mask: u8,
    /// The empty parts of its picture are holes, and it is solid otherwise.
    pub cut_out: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PictureRef {
    Job(usize),
    Softbox,
}

/// The parts of a scene that do not depend on the graphics card.
pub struct Layout {
    pub items: Vec<Item>,
    pub sky: SkyKey,
    /// Turns light into brightness on the page, before the tone curve.
    pub exposure: f64,
    pub center: Vec3,
    pub radius: f64,
    lamp_level: f64,
    pub strength: f64,
}

/// Skies are slow to compute and rarely change, so they are kept by this key.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SkyKey {
    None,
    Even(f64),
    Overcast,
    Clear {
        sun: f64,
        heading: f64,
        haze: f64,
        clouds: f64,
    },
}

impl SkyKey {
    pub fn build(self) -> Sky {
        match self {
            Self::None => sky::even(0.0),
            Self::Even(v) => sky::even(v),
            Self::Overcast => sky::overcast(),
            Self::Clear {
                sun,
                heading,
                haze,
                clouds,
            } => sky::clear(sun, heading, haze, clouds),
        }
    }
}

fn luminance(c: Vec3) -> f64 {
    0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]
}

fn f32s(v: Vec3) -> [f32; 3] {
    v.map(|c| c as f32)
}

fn with(v: Vec3, w: f64) -> [f32; 4] {
    [v[0] as f32, v[1] as f32, v[2] as f32, w as f32]
}

fn surface(m: &Material, paper_white: f64) -> Surface {
    let mut flags = 0;
    if m.picture.is_some() {
        flags |= PICTURE;
    }
    if m.screen {
        flags |= SCREEN;
    }
    // A screen lights its surroundings as brightly as it looks.
    let glow = if m.screen {
        [paper_white * m.glow.max(1.0); 3]
    } else if m.picture.is_some() {
        [paper_white * m.glow; 3]
    } else {
        scale(m.color, paper_white * m.glow)
    };
    // The color of glass is what is left of white light after ten centimeters.
    let absorb = if m.clear > 0.0 {
        m.color.map(|c| -c.clamp(0.002, 1.0).ln() / 0.1)
    } else {
        [0.0; 3]
    };
    Surface {
        color: f32s(m.color),
        metal: m.metal as f32,
        accent: f32s(m.accent),
        roughness: m.roughness as f32,
        glow: f32s(glow),
        clear: m.clear as f32,
        absorb: f32s(absorb),
        bend: m.bend as f32,
        coat: m.coat as f32,
        fuzz: m.fuzz as f32,
        soft: m.soft as f32,
        wear: m.wear as f32,
        texture: m.texture as u32,
        scale: m.scale.max(1e-6) as f32,
        bump: m.bump as f32,
        flags,
        picture: [0; 4],
    }
}

/// Half extents and center, in the thing's own axes.
fn extent(form: &Form) -> (Vec3, Vec3) {
    let size = match form {
        Form::Box { size, .. }
        | Form::Sphere { size }
        | Form::Cylinder { size, .. }
        | Form::Cone { size, .. }
        | Form::Torus { size }
        | Form::Capsule { size }
        | Form::Extrude { size, .. }
        | Form::Lathe { size, .. } => *size,
        Form::Card { width, height, .. } => [*width, *height, 0.0],
        Form::Model { size, .. } => size.unwrap_or([1.0; 3]),
    };
    (scale(size, 0.5), [0.0, size[1] / 2.0, 0.0])
}

/// The box around everything that was placed, as center and radius.
fn bounds(job: &WorldJob) -> (Vec3, f64) {
    let (mut low, mut high) = ([f64::MAX; 3], [f64::MIN; 3]);
    for thing in &job.things {
        let (half, center) = extent(&thing.form);
        let c = add(turn(&thing.turn, center), thing.at);
        for i in 0..3 {
            let r: f64 = (0..3).map(|k| (thing.turn[k][i] * half[k]).abs()).sum();
            low[i] = low[i].min(c[i] - r);
            high[i] = high[i].max(c[i] + r);
        }
    }
    if job.things.is_empty() {
        return ([0.0, 0.5, 0.0], 1.0);
    }
    let center = scale(add(low, high), 0.5);
    (center, (length(sub(high, low)) / 2.0).max(1e-3))
}

/// A lamp of a studio: where it hangs, its size, and the light it gives at the
/// center of the scene. Lengths are in scene radii.
struct Panel {
    from: Vec3,
    size: [f64; 2],
    level: f64,
    color: Vec3,
}

fn rig(kind: Rig) -> Vec<Panel> {
    const WARM: Vec3 = [1.0, 0.93, 0.84];
    const COOL: Vec3 = [0.88, 0.94, 1.0];
    const WHITE: Vec3 = [1.0, 0.98, 0.95];
    let panel = |from, size, level, color| Panel {
        from,
        size,
        level,
        color,
    };
    match kind {
        Rig::Studio => vec![
            panel([-2.6, 3.0, 2.2], [2.6, 2.6], 2.4, WARM),
            panel([3.4, 1.6, 2.4], [2.2, 3.0], 0.55, COOL),
            panel([1.4, 2.8, -3.0], [3.6, 0.9], 1.3, WHITE),
        ],
        Rig::Softbox => vec![panel([0.3, 3.4, 0.6], [3.4, 3.4], 2.8, WHITE)],
        Rig::Window => vec![
            panel([-3.4, 1.7, 0.7], [2.4, 3.4], 2.7, [0.90, 0.95, 1.0]),
            panel([3.6, 1.2, 1.0], [4.0, 3.0], 0.16, WARM),
        ],
        Rig::Rim => vec![
            panel([-3.0, 1.6, -2.4], [0.7, 4.0], 2.6, COOL),
            panel([3.0, 1.6, -2.4], [0.7, 4.0], 2.6, WARM),
            panel([0.0, 3.6, 1.5], [2.4, 1.2], 0.22, WHITE),
        ],
    }
}

fn aim(from: Vec3, to: Vec3) -> [Vec3; 3] {
    let z = unit(sub(to, from));
    let up = if z[1].abs() > 0.99 {
        [0.0, 0.0, -1.0]
    } else {
        [0.0, 1.0, 0.0]
    };
    let x = unit(cross(up, z));
    [x, cross(z, x), z]
}

pub fn lay_out(job: &WorldJob) -> Layout {
    let (center, radius) = bounds(job);
    let mut items = Vec::new();
    let mut lamp_level = 0.0;
    let (sky, strength) = match job.light {
        Light::Dark => (SkyKey::None, 1.0),
        Light::Overcast { strength } => (SkyKey::Overcast, strength),
        Light::Sky {
            sun,
            heading,
            haze,
            clouds,
            strength,
        } => (
            SkyKey::Clear {
                sun,
                heading,
                haze,
                clouds,
            },
            strength,
        ),
        Light::Studio {
            rig: kind,
            strength,
        } => {
            for panel in rig(kind) {
                let at = add(center, scale(panel.from, radius));
                let d2 = dot(panel.from, panel.from) * radius * radius;
                let area = panel.size[0] * panel.size[1] * radius * radius;
                lamp_level += panel.level;
                let mut axes = aim(at, center);
                axes[0] = scale(axes[0], panel.size[0] * radius);
                axes[1] = scale(axes[1], panel.size[1] * radius);
                // The unit square stands on its lower edge.
                let at = sub(at, scale(axes[1], 0.5));
                // The softbox picture lets through 0.65 of the light on average.
                let glow = scale(panel.color, panel.level * strength * d2 / area / 0.65);
                items.push(Item {
                    shape: Shape::Panel,
                    turn: axes,
                    at,
                    surface: Surface {
                        glow: f32s(glow),
                        flags: LAMP | PICTURE,
                        scale: 1.0,
                        ..Surface::default()
                    },
                    picture: Some(PictureRef::Softbox),
                    mask: SEES_LAMP,
                    cut_out: false,
                });
            }
            let fill = match kind {
                Rig::Studio => 0.10,
                Rig::Softbox => 0.08,
                Rig::Window => 0.05,
                Rig::Rim => 0.015,
            };
            if kind == Rig::Rim {
                // These lamps only graze what the camera sees.
                lamp_level *= 0.45;
            }
            (SkyKey::Even(fill), strength)
        }
    };

    Layout {
        items,
        sky,
        exposure: 1.0,
        center,
        radius,
        lamp_level,
        strength,
    }
}

impl Layout {
    /// Pick the exposure and add the things, once the sky is known.
    pub fn finish(&mut self, job: &WorldJob, sky: &Sky) {
        let sun = sky.sun.map_or(0.0, |(toward, light)| {
            luminance(light) * toward[1].clamp(0.3, 1.0)
        });
        // A little brighter than an exact exposure for the average, as most
        // photographers prefer.
        let level = (luminance(sky.level) + sun + self.lamp_level * 0.75) / 1.45;
        let pi = std::f64::consts::PI;
        let base = if level > 1e-9 { pi / level } else { 1.0 };
        self.exposure = base * job.lens.exposure.exp2();
        let paper_white = 1.0 / base;

        for thing in &job.things {
            let m = &thing.material;
            let cutout = m.picture.is_some() && matches!(thing.form, Form::Card { .. });
            self.items.push(Item {
                shape: Shape::Form(thing.form.clone()),
                turn: thing.turn,
                at: thing.at,
                surface: surface(m, paper_white),
                picture: m.picture.map(PictureRef::Job),
                cut_out: cutout && m.clear <= 0.0,
                mask: if m.clear > 0.0 || cutout {
                    SEES_THIN
                } else {
                    SEES_SOLID
                },
            });
        }
        if let Some(floor) = &job.floor {
            self.add_floor(job, floor, paper_white);
        }
    }

    fn add_floor(&mut self, job: &WorldJob, floor: &Floor, paper_white: f64) {
        let studio = matches!(job.light, Light::Studio { .. } | Light::Dark);
        let mut surface = surface(&floor.material, paper_white);
        let mut height = floor.height;
        let shape = if floor.shadow_only {
            surface.flags |= CATCHER;
            Shape::Floor(self.radius * 60.0)
        } else if studio && !matches!(job.backdrop, Backdrop::Clear) {
            let cove = Shape::Cove {
                radius: self.radius * 11.0,
                height: self.radius * 26.0,
            };
            let paper = match job.backdrop {
                Backdrop::Color(color) if color != floor.material.color => Some(color),
                _ => None,
            };
            if let Some(color) = paper {
                // The floor lies on a sweep of paper in the backdrop's color.
                let paper = Material {
                    color,
                    roughness: 0.9,
                    ..Material::default()
                };
                let mut below = self::surface(&paper, paper_white);
                below.flags |= ONE_SIDED;
                self.push_floor(cove, below, None, height, SEES_SOLID);
                height += self.radius * 2e-3;
                Shape::Floor(self.radius * 4.2)
            } else {
                surface.flags |= ONE_SIDED;
                cove
            }
        } else if studio {
            Shape::Floor(self.radius * 8.0)
        } else {
            Shape::Floor(self.radius * 600.0)
        };
        // The catcher must not darken things that stand on it.
        let mask = if floor.shadow_only {
            SEES_THIN
        } else {
            SEES_SOLID
        };
        let picture = floor.material.picture.map(PictureRef::Job);
        self.push_floor(shape, surface, picture, height, mask);
    }

    fn push_floor(
        &mut self,
        shape: Shape,
        surface: Surface,
        picture: Option<PictureRef>,
        height: f64,
        mask: u8,
    ) {
        self.items.push(Item {
            shape,
            turn: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            at: [self.center[0], height, self.center[2]],
            surface,
            picture,
            cut_out: false,
            mask,
        });
    }

    /// Glowing triangles with their share of the light, in world space.
    /// `placed` gets to know where its lamps start.
    pub fn lamps(
        &self,
        placed: &mut [Placed],
        meshes: &[Arc<Mesh>],
        brightness: &[f64],
    ) -> Vec<Lamp> {
        let mut lamps: Vec<Lamp> = Vec::new();
        let mut power = Vec::new();
        for (i, item) in self.items.iter().enumerate() {
            placed[i].first_lamp = NO_LAMP;
            let glow = item.surface.glow.map(f64::from);
            let mesh = &meshes[i];
            if luminance(glow) <= 0.0 || mesh.indices.len() / 3 > MOST_LAMPS {
                continue;
            }
            placed[i].first_lamp = lamps.len() as u32;
            let tint = if item.surface.flags & SCREEN != 0 && item.picture.is_none() {
                item.surface.color.map(f64::from)
            } else {
                [1.0; 3]
            };
            for t in mesh.indices.as_chunks::<3>().0 {
                let [a, b, c] = t.map(|k| {
                    let p = mesh.vertices[k as usize].position.map(f64::from);
                    add(turn(&item.turn, p), item.at)
                });
                let (ab, ac) = (sub(b, a), sub(c, a));
                let area = length(cross(ab, ac)) / 2.0;
                let light: Vec3 = std::array::from_fn(|k| glow[k] * tint[k]);
                lamps.push(Lamp {
                    a: f32s(a),
                    share: 0.0,
                    ab: f32s(ab),
                    area: area as f32,
                    ac: f32s(ac),
                    chance: 0.0,
                    glow: f32s(light),
                    thing: i as u32,
                });
                // Near lamps matter more than far ones.
                let middle = scale(add(add(a, b), c), 1.0 / 3.0);
                let away = length(sub(middle, self.center)).max(self.radius * 0.5);
                power.push(luminance(light) * area * brightness[i].max(0.02) / (away * away));
            }
        }
        let total: f64 = power.iter().sum();
        let mut sum = 0.0;
        for (lamp, p) in lamps.iter_mut().zip(&power) {
            sum += p / total;
            lamp.chance = (p / total) as f32;
            lamp.share = sum as f32;
        }
        lamps
    }

    pub fn frame(&self, job: &WorldJob, size: [u32; 2], sky: &Sky, lamps: &[Lamp]) -> Frame {
        let lens = &job.lens;
        let (forward, up) = (unit(lens.forward), unit(lens.up));
        let right = unit(cross(forward, up));
        let up = cross(right, forward);
        let half_height = lens.half_width * f64::from(size[1]) / f64::from(size[0]);
        let has_sky = !matches!(self.sky, SkyKey::None);
        // Split the aim between the sky and the lamps by what they give.
        let sky_share = match (has_sky, lamps.is_empty()) {
            (false, _) => 0.0,
            (true, true) => 1.0,
            (true, false) if matches!(job.light, Light::Studio { .. }) => 0.15,
            (true, false) => 0.6,
        };
        let (sun, sun_light) = match sky.sun {
            Some((toward, light)) => (
                with(toward, sky::SUN_RADIUS.cos()),
                with(scale(light, self.strength), 1.0),
            ),
            None => ([0.0, 1.0, 0.0, 1.0], [0.0; 4]),
        };
        let backdrop = match job.backdrop {
            Backdrop::Color(c) => with(c, 1.0),
            Backdrop::Clear | Backdrop::Sky => [0.0; 4],
        };
        Frame {
            eye: with(lens.eye, lens.opening),
            right: with(scale(right, lens.half_width), lens.focus.max(1e-4)),
            up: with(scale(up, half_height), self.exposure),
            forward: with(
                forward,
                f64::from(u8::from(matches!(job.backdrop, Backdrop::Clear))),
            ),
            sun,
            sun_light,
            backdrop,
            sky: [sky::WIDTH as f32, sky::HEIGHT as f32, sky_share, 0.0],
            size,
            first_sample: 0,
            samples: 0,
            bounces: job.bounces.max(1),
            seed: (job.frame ^ (job.frame >> 32)) as u32,
            lamps: lamps.len() as u32,
            thin: u32::from(self.items.iter().any(|i| i.mask & SEES_THIN != 0)),
        }
    }
}

/// The front of a softbox: bright in the middle, darker toward the edges.
pub fn softbox() -> (u32, u32, Vec<u32>) {
    let n = 32;
    let mut out = Vec::with_capacity(n * n);
    for y in 0..n {
        for x in 0..n {
            let at = |v: usize| (v as f64 + 0.5) / n as f64 * 2.0 - 1.0;
            let r2 = (at(x).powi(2) + at(y).powi(2)) / 2.0;
            let linear = 0.25 + 0.75 * (-r2 * 2.2).exp();
            let coded = 1.055 * linear.powf(1.0 / 2.4) - 0.055;
            let v = (coded * 255.0).round() as u32;
            out.push(v | v << 8 | v << 16 | 0xff << 24);
        }
    }
    (n as u32, n as u32, out)
}

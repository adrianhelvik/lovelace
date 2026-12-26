//! Lays a [`WorldJob`] out the way `trace.wgsl` reads it.

use std::sync::Arc;

use bytemuck::{Pod, Zeroable};
use strok_core::world::vector::{add, cross, dot, length, scale, sub, turn, unit};
use strok_core::world::{Backdrop, Floor, Form, Light, Material, Rig, Vec3, WorldJob};

use super::engine::Pictures;
use super::mesh::Mesh;
use super::object::Models;
use super::sky::{self, Sky};

pub const PICTURE: u32 = 1;
const SCREEN: u32 = 2;
const CATCHER: u32 = 4;
const LAMP: u32 = 8;
const ONE_SIDED: u32 = 16;
pub const MODEL: u32 = 32;
const GROUND: u32 = 64;

pub const SEES_SOLID: u8 = 1;
pub const SEES_THIN: u8 = 2;
pub const SEES_LAMP: u8 = 4;

const NO_LAMP: u32 = u32::MAX;
/// A glowing mesh with more triangles than this is not aimed at. Paths still
/// find it by chance.
const MOST_LAMPS: usize = 20_000;
/// How much of the way to the wall the floor of a studio is level.
const FLAT: f64 = 0.55;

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
    pub place: [f32; 4],
    pub ground: [f32; 4],
    /// World-space AABB of all `SEES_THIN` instances (for fast shadow-ray culling).
    pub thin_min: [f32; 4],
    pub thin_max: [f32; 4],
}

#[derive(Debug, Clone, Copy, Default, Pod, Zeroable)]
#[repr(C)]
pub struct Surface {
    color: [f32; 3],
    metal: f32,
    accent: [f32; 3],
    roughness: f32,
    pub glow: [f32; 3],
    clear: f32,
    pub absorb: [f32; 3],
    bend: f32,
    coat: f32,
    fuzz: f32,
    soft: f32,
    wear: f32,
    texture: u32,
    scale: f32,
    bump: f32,
    pub flags: u32,
    pub picture: [u32; 4],
    /// Roughness and metal, the relief of a normal map, and the glow.
    pub maps: [[u32; 4]; 3],
}

impl Surface {
    /// Bitmask of features and procedural texture indices used by `surfaces`
    /// and `frame`, for WGSL `override` specialization of `trace.wgsl`.
    pub fn specialization_key(frame: &Frame, surfaces: &[Self]) -> (u32, u32) {
        let mut features = 0u32;
        if frame.sun_light[3] > 0.0 {
            features |= 1 << 0; // HAS_SUN
        }
        if frame.thin != 0 || surfaces.iter().any(|s| s.clear > 0.0) {
            features |= 1 << 1; // HAS_THIN
        }
        if surfaces.iter().any(|s| s.soft > 0.0) {
            features |= 1 << 2; // HAS_SOFT
        }
        if surfaces.iter().any(|s| s.wear > 0.0) {
            features |= 1 << 3; // HAS_WEAR
        }
        if surfaces.iter().any(|s| s.coat > 0.0) {
            features |= 1 << 4; // HAS_COAT
        }
        if surfaces.iter().any(|s| s.fuzz > 0.0) {
            features |= 1 << 5; // HAS_FUZZ
        }
        if surfaces.iter().any(|s| s.maps[1][1] != 0) {
            features |= 1 << 6; // HAS_RELIEF
        }
        if surfaces.iter().any(|s| s.maps[0][1] != 0) {
            features |= 1 << 7; // HAS_ROUGH_MAP
        }
        if surfaces.iter().any(|s| (s.flags & CATCHER) != 0) {
            features |= 1 << 8; // HAS_CATCHER
        }
        if surfaces.iter().any(|s| (s.flags & GROUND) != 0) {
            features |= 1 << 9; // HAS_GROUND
        }
        if surfaces.iter().any(|s| (s.flags & MODEL) != 0) {
            features |= 1 << 10; // HAS_MODEL
        }
        if frame.sky[2] > 0.0 || frame.backdrop[3] < 0.5 || frame.sun_light[3] > 0.0 {
            features |= 1 << 11; // HAS_SKY
        }
        let tex_mask = surfaces.iter().fold(0u32, |mask, s| {
            if s.texture > 0 && s.texture < 32 {
                mask | (1u32 << s.texture)
            } else {
                mask
            }
        });
        (features, tex_mask)
    }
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
    Disc(f64),
    /// A studio: a level floor that bends up into a round wall.
    Cove {
        radius: f64,
        height: f64,
    },
    /// A lamp: one unit square around the origin, facing `z`.
    Panel,
    /// A part of a model, which has its triangles already.
    Part {
        key: String,
        mesh: Arc<Mesh>,
    },
}

impl Shape {
    /// The same shape always has the same key, also in the next frame.
    pub fn key(&self) -> String {
        match self {
            Self::Part { key, .. } => key.clone(),
            _ => format!("{self:?}"),
        }
    }

    pub fn build(&self, fonts: &Arc<resvg::usvg::fontdb::Database>) -> Result<Arc<Mesh>, String> {
        let mesh = match self {
            Self::Part { mesh, .. } => return Ok(Arc::clone(mesh)),
            Self::Form(form) => super::mesh::build(form, fonts),
            Self::Floor(radius) => Ok(super::mesh::floor(*radius)),
            Self::Disc(radius) => Ok(super::mesh::disc(*radius)),
            Self::Cove { radius, height } => {
                Ok(super::mesh::cove(*radius, radius * (1.0 - FLAT), *height))
            }
            Self::Panel => super::mesh::build(
                &Form::Card {
                    width: 1.0,
                    height: 1.0,
                    corner: 0.0,
                },
                fonts,
            ),
        };
        mesh.map(Arc::new)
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
    pub picture: Option<PictureRef>,
    /// The other pictures of a model, in the order of [`Surface::maps`].
    pub maps: [Option<usize>; 3],
    pub mask: u8,
    /// The empty parts of its picture are holes, and it is solid otherwise.
    pub cut_out: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PictureRef {
    /// Index into the drawings of this frame.
    Drawing(usize),
    /// The lamps' own picture.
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
#[derive(Debug, Clone, PartialEq)]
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
    Photo {
        path: String,
        version: u64,
        heading: f64,
    },
}

impl SkyKey {
    pub fn build(&self) -> Result<Sky, String> {
        Ok(match *self {
            Self::None => sky::even(0.0),
            Self::Even(v) => sky::even(v),
            Self::Photo {
                ref path, heading, ..
            } => sky::photo(path, heading)?,
            Self::Overcast => sky::overcast(),
            Self::Clear {
                sun,
                heading,
                haze,
                clouds,
            } => sky::clear(sun, heading, haze, clouds),
        })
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

pub fn surface(m: &Material, paper_white: f64) -> Surface {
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
        maps: [[0; 4]; 3],
    }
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
    let (center, radius) = (job.middle, job.reach);
    let mut items = Vec::new();
    let mut lamp_level = 0.0;
    let (sky, strength) = match job.light {
        Light::Dark => (SkyKey::None, 1.0),
        Light::Overcast { strength } => (SkyKey::Overcast, strength),
        Light::Photo {
            ref path,
            version,
            heading,
            strength,
            ..
        } => (
            SkyKey::Photo {
                path: path.clone(),
                version,
                heading,
            },
            strength,
        ),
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
                    maps: [None; 3],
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
    pub fn finish(
        &mut self,
        job: &WorldJob,
        sky: &Sky,
        width: u32,
        models: &mut Models,
        pictures: &mut Pictures,
    ) -> Result<(), String> {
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
            if matches!(thing.form, Form::Model { .. }) {
                let parts = models.items(job, thing, width, paper_white, pictures)?;
                self.items.extend(parts);
                continue;
            }
            let m = &thing.material;
            let cutout = m.picture.is_some() && matches!(thing.form, Form::Card { .. });
            self.items.push(Item {
                shape: Shape::Form(thing.form.clone()),
                turn: thing.turn,
                at: thing.at,
                surface: surface(m, paper_white),
                picture: m.picture.map(PictureRef::Drawing),
                maps: [None; 3],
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
        if self.items.is_empty() {
            // The card cannot bind empty buffers. Mask 0 is never hit by a ray.
            self.push_floor(Shape::Panel, Surface::default(), None, 0.0, 0);
        }
        Ok(())
    }

    fn add_floor(&mut self, job: &WorldJob, floor: &Floor, paper_white: f64) {
        let studio = matches!(job.light, Light::Studio { .. } | Light::Dark);
        let mut surface = surface(&floor.material, paper_white);
        let height = floor.height;
        // The camera stands inside, however far away it is.
        let studio_size = (self.radius * 11.0).max(job.room * 2.0);
        let shape = if floor.shadow_only && matches!(job.backdrop, Backdrop::Sky) {
            // The picture behind the world goes on below the things in it.
            let chalk = Material {
                roughness: 0.0,
                bend: 1.0,
                ..Material::default()
            };
            surface = self::surface(&chalk, paper_white);
            surface.flags |= GROUND;
            Shape::Floor(self.radius * 600.0)
        } else if floor.shadow_only {
            surface.flags |= CATCHER;
            Shape::Floor(self.radius * 60.0)
        } else if studio && !matches!(job.backdrop, Backdrop::Clear) {
            let cove = Shape::Cove {
                radius: studio_size,
                height: studio_size * 2.4,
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
                // Just below, so that things stand exactly on the floor.
                let lower = height - self.radius * 2e-3;
                self.push_floor(cove, below, None, lower, SEES_SOLID);
                Shape::Disc(studio_size * FLAT)
            } else {
                surface.flags |= ONE_SIDED;
                cove
            }
        } else if studio {
            Shape::Floor(studio_size * 0.75)
        } else {
            Shape::Floor(self.radius * 600.0)
        };
        // The catcher must not darken things that stand on it.
        let mask = if surface.flags & CATCHER != 0 {
            SEES_THIN
        } else {
            SEES_SOLID
        };
        let picture = floor.material.picture.map(PictureRef::Drawing);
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
            maps: [None; 3],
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
        // The light on an open floor.
        let sunny = sky
            .sun
            .map_or([0.0; 3], |(toward, light)| scale(light, toward[1].max(0.0)));
        let open = scale(add(sky.level, sunny), self.strength);
        let (height, floor) = (
            match job.light {
                Light::Photo { eye, .. } => eye,
                _ => self.radius * 2.0,
            },
            job.floor.as_ref().map_or(0.0, |f| f.height),
        );
        let place = [self.center[0], floor + height, self.center[2]];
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
            sky: [
                sky.width as f32,
                sky.height as f32,
                sky_share,
                f32::from(u8::from(job.fades)),
            ],
            size,
            first_sample: 0,
            samples: 0,
            bounces: job.bounces.max(1),
            seed: job.noise,
            lamps: lamps.len() as u32,
            thin: u32::from(self.items.iter().any(|i| i.mask & SEES_THIN != 0)),
            place: with(place, 0.0),
            ground: with(open.map(|e| std::f64::consts::PI / e.max(1e-9)), 0.0),
            thin_min: [f32::INFINITY; 4],
            thin_max: [f32::NEG_INFINITY; 4],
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

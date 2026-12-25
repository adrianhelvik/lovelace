//! Works out one moment of a world: where everything stands, what it is made
//! of, and where the camera is.

use std::collections::HashMap;

use super::materials;
use super::model::*;
use super::object;
use super::vector::{add, cross, dot, length, mix, rotation, scale, sub, turn, unit};
use super::{
    Backdrop, Floor, Form, Lens, Light, Material, Picture, Rig, Texture, Thing, Vec3, WorldJob,
};
use crate::resolve;
use crate::scene::{Instance, Place, PlacePosition, Scene, SceneNode};
use crate::shape::{Operation, Shape, Template};
use crate::types::{fmt_num, Color, Dimension};

/// `(min_x, min_y, max_x, max_y)` in the document.
pub type Bounds = (f64, f64, f64, f64);

pub struct Stage {
    pub job: WorldJob,
    /// Where each thing is seen in the document. Things behind the camera are
    /// left out.
    pub seen: Vec<(String, Bounds)>,
}

const SAMPLES: u32 = 256;
const BOUNCES: u32 = 6;
const LENS: f64 = 50.0;

/// The gray of a studio that nobody has given a color.
const STUDIO_GRAY: Vec3 = [0.52, 0.52, 0.53];

pub fn stage(scene: &Scene, world: &World) -> Stage {
    let area = world.size.unwrap_or(scene.document_size);
    let mut props = Props {
        scene,
        pictures: Vec::new(),
        drawings: HashMap::new(),
    };
    let (placed, rest) = props.arrange(world);

    let light = light(scene, world.light.as_ref());
    let studio = matches!(light, Light::Studio { .. } | Light::Dark);
    let solid_floor = world.floor.as_ref().is_some_and(|f| !f.shadow_only);
    let backdrop = match &world.backdrop {
        Some(BackdropSpec::None) => Backdrop::Clear,
        Some(BackdropSpec::Sky) => Backdrop::Sky,
        Some(BackdropSpec::Color(color)) => Backdrop::Color(linear(color).unwrap_or(STUDIO_GRAY)),
        None if world.floor.as_ref().is_some_and(|f| f.shadow_only) => Backdrop::Clear,
        None if !studio => Backdrop::Sky,
        None if solid_floor => Backdrop::Color(STUDIO_GRAY),
        None => Backdrop::Clear,
    };
    let mut floor = world.floor.as_ref().map(|floor| {
        let plain = floor.material.base.is_none() && floor.material.fill.is_none();
        let mut material = props.material(&[&floor.material], None, 1.0);
        if plain {
            // A floor without a material is the backdrop running on.
            material.roughness = 0.9;
            material.color = match backdrop {
                Backdrop::Color(color) => color,
                _ => STUDIO_GRAY,
            };
        }
        Floor {
            height: floor.height,
            material,
            shadow_only: floor.shadow_only,
        }
    });

    let set = Set {
        world,
        placed: &placed,
        rest: rest.as_deref().unwrap_or(&placed),
        aspect: area.w / area.h.max(1e-9),
    };
    let lens = set.shot().lens(world);
    let still: Vec<Vec3> = set
        .rest
        .iter()
        .filter(|p| p.visible)
        .flat_map(corners)
        .collect();
    let (middle, reach) = extent(&still);
    let room = Set {
        placed: set.rest,
        ..set
    }
    .farthest_camera(middle);
    let seen = placed
        .iter()
        .filter(|p| p.visible)
        .filter_map(|p| Some((p.thing.name.clone(), project(&lens, world.at, area, p)?)))
        .collect();
    let mut things: Vec<Thing> = placed
        .into_iter()
        .filter(|p| p.visible)
        .map(|p| p.thing)
        .collect();
    let materials = things.iter_mut().map(|t| &mut t.material);
    let materials = materials.chain(floor.as_mut().map(|f| &mut f.material));
    let pictures = in_use(props.pictures, materials);
    Stage {
        job: WorldJob {
            width: area.w,
            height: area.h,
            samples: world.samples.unwrap_or(SAMPLES),
            bounces: BOUNCES,
            // A pattern that stays the same in every frame cannot flicker.
            noise: scene.runtime.eval_moment,
            fades: world.size.is_some(),
            lens,
            light,
            backdrop,
            floor,
            things,
            middle,
            reach,
            room,
            pictures,
        },
        seen,
    }
}

/// A thing where it stands, whether it is seen or not.
pub(super) struct Standing<'a> {
    pub spec: &'a ThingSpec,
    pub form: Form,
    pub turn: [Vec3; 3],
    /// The point under its middle that it stands on.
    pub at: Vec3,
    pub center: Vec3,
    /// Width, height and depth along its own axes.
    pub size: Vec3,
}

/// The things of a world in their places, with where the camera is and the
/// point it looks at.
pub(super) fn arranged<'a>(scene: &Scene, world: &'a World) -> (Vec<Standing<'a>>, Vec3, Vec3) {
    let area = world.size.unwrap_or(scene.document_size);
    let mut props = Props {
        scene,
        pictures: Vec::new(),
        drawings: HashMap::new(),
    };
    let (placed, rest) = props.arrange(world);
    let shot = Set {
        world,
        placed: &placed,
        rest: rest.as_deref().unwrap_or(&placed),
        aspect: area.w / area.h.max(1e-9),
    }
    .shot();
    let (eye, look) = (shot.eye(), shot.look());
    let standing = placed.into_iter().filter_map(|p| {
        Some(Standing {
            spec: world.things.iter().find(|t| t.name == p.thing.name)?,
            form: p.thing.form,
            turn: p.thing.turn,
            at: sub(p.center, [0.0, p.reach, 0.0]),
            center: p.center,
            size: p.size,
        })
    });
    (standing.collect(), eye, look)
}

/// The pictures that a material refers to, which then does so by a new number.
fn in_use<'a>(
    pictures: Vec<Picture>,
    materials: impl Iterator<Item = &'a mut Material>,
) -> Vec<Picture> {
    let mut old = Vec::new();
    for picture in materials.filter_map(|m| m.picture.as_mut()) {
        *picture = old.iter().position(|i| i == picture).unwrap_or_else(|| {
            old.push(*picture);
            old.len() - 1
        });
    }
    let mut pictures: Vec<Option<Picture>> = pictures.into_iter().map(Some).collect();
    old.into_iter()
        .filter_map(|i| pictures.get_mut(i)?.take())
        .collect()
}

fn light(scene: &Scene, spec: Option<&LightSpec>) -> Light {
    let value = |which: LightValue, usual: f64| {
        spec.and_then(|s| s.values.iter().rev().find(|(v, _)| *v == which))
            .map_or(usual, |(_, n)| *n)
    };
    let strength = |usual| value(LightValue::Strength, usual).max(0.0);
    let sky = |sun, heading, haze, clouds, usual| Light::Sky {
        sun: value(LightValue::Sun, sun).clamp(-18.0, 90.0),
        heading: value(LightValue::Heading, heading),
        haze: value(LightValue::Haze, haze).clamp(0.0, 4.0),
        clouds: value(LightValue::Clouds, clouds).clamp(0.0, 1.0),
        strength: strength(usual),
    };
    let studio = |rig| Light::Studio {
        rig,
        strength: strength(1.0),
    };
    let preset = match spec.map(|s| &s.source) {
        None => LightPreset::Studio,
        Some(LightSource::Preset(preset)) => *preset,
        Some(LightSource::Photo(src)) => {
            let path = file(scene, src);
            return Light::Photo {
                version: object::version(&path),
                path,
                heading: value(LightValue::Heading, 0.0),
                eye: value(LightValue::Eye, 1.6).max(1e-3),
                strength: strength(1.0),
            };
        }
    };
    match preset {
        LightPreset::Studio => studio(Rig::Studio),
        LightPreset::Softbox => studio(Rig::Softbox),
        LightPreset::Window => studio(Rig::Window),
        LightPreset::Rim => studio(Rig::Rim),
        LightPreset::Noon => sky(52.0, 130.0, 0.15, 0.25, 1.0),
        LightPreset::GoldenHour => sky(8.0, -55.0, 0.35, 0.35, 1.0),
        LightPreset::BlueHour => sky(-3.5, -30.0, 0.3, 0.3, 0.6),
        LightPreset::Night => sky(-6.0, -30.0, 0.1, 0.1, 0.12),
        LightPreset::Overcast => Light::Overcast {
            strength: strength(1.0),
        },
        LightPreset::Dark => Light::Dark,
    }
}

/// A `#rrggbb` color in linear light.
fn linear(color: &Color) -> Option<Vec3> {
    let Color::Hex(hex) = color else {
        return None;
    };
    let channel = |i: usize| {
        let v = f64::from(u8::from_str_radix(hex.get(i..i + 2)?, 16).ok()?) / 255.0;
        Some(if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        })
    };
    Some([channel(1)?, channel(3)?, channel(5)?])
}

// ── Drawings ──────────────────────────────────────────────────────────

/// A flat shape on its way into the world.
#[derive(Clone)]
struct Drawing {
    svg: String,
    /// The part of the drawing that is stored, in document units.
    frame: Dimension,
    /// The size of the shape itself, without room for strokes and blur.
    content: Dimension,
}

/// Everything that is collected while things are placed.
struct Props<'a> {
    scene: &'a Scene,
    pictures: Vec<Picture>,
    drawings: HashMap<String, Option<Drawing>>,
}

fn plain_place(shape: &str) -> Place {
    Place {
        name: "drawing".into(),
        shape_ref: shape.into(),
        position: PlacePosition::At(0.0, 0.0),
        size: None,
        auto_size: None,
        rotation: None,
        flip: None,
        skew: None,
        clip: None,
        mask: None,
        anchor: None,
        overrides: Vec::new(),
        align: None,
        offset: None,
        text_path: None,
    }
}

/// A document with the same definitions, and only one thing drawn.
fn alone(scene: &Scene, node: SceneNode) -> Scene {
    let mut out = Scene::new(scene.document_size);
    out.design_tokens = scene.design_tokens.clone();
    out.palette = scene.palette.clone();
    out.defaults = scene.defaults.clone();
    out.shapes = scene.shapes.clone();
    out.shaders = scene.shaders.clone();
    out.components = scene.components.clone();
    out.solids = scene.solids.clone();
    out.materials = scene.materials.clone();
    out.runtime = scene.runtime.clone();
    out.nodes = vec![node];
    out
}

impl Props<'_> {
    /// Draw a shape, or a whole component, on its own.
    /// `tight` leaves no room around it, so its edges can be measured from.
    fn draw(&mut self, name: &str, fill: Option<&Color>, tight: bool) -> Option<Drawing> {
        let key = format!(
            "{name}|{}|{tight}",
            fill.map_or(String::new(), Color::to_string)
        );
        if let Some(known) = self.drawings.get(&key) {
            return known.clone();
        }
        let drawing = self.draw_new(name, fill, tight);
        self.drawings.insert(key, drawing.clone());
        drawing
    }

    fn draw_new(&self, name: &str, fill: Option<&Color>, tight: bool) -> Option<Drawing> {
        let (scene, bounds, room) = if let Some(shape) = self.scene.find_shape(name) {
            let mut place = plain_place(name);
            if let Some(fill) = fill {
                place.overrides.push(Operation::Fill(fill.clone()));
            }
            let scene = alone(self.scene, SceneNode::Place(place));
            let bounds = *resolve::element_bboxes(&scene).get("drawing")?;
            if shape.is_text() && bounds.0 >= bounds.2 {
                return None;
            }
            let room = if tight { 0.0 } else { room_around(shape) };
            (scene, bounds, room)
        } else {
            self.scene.find_component(name)?;
            let instance = Instance {
                name: "drawing".into(),
                component: name.into(),
                variant: None,
                props: Vec::new(),
                position: None,
                size: None,
            };
            let size = self.scene.document_size;
            let scene = alone(self.scene, SceneNode::Instance(instance));
            (scene, (0.0, 0.0, size.w, size.h), 0.0)
        };
        let content = Dimension {
            w: (bounds.2 - bounds.0).max(1e-6),
            h: (bounds.3 - bounds.1).max(1e-6),
        };
        let frame = Dimension {
            w: content.w + 2.0 * room,
            h: content.h + 2.0 * room,
        };
        let svg = resolve::resolve_scene(&scene);
        // Keep the drawing, and look at the part of the page it is on.
        let body = &svg[svg.find('\n')?..];
        let (w, h) = (fmt_num(frame.w), fmt_num(frame.h));
        Some(Drawing {
            svg: format!(
                "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{w}\" height=\"{h}\" \
                 viewBox=\"{} {} {w} {h}\">{body}",
                fmt_num(bounds.0 - room),
                fmt_num(bounds.1 - room),
            ),
            frame,
            content,
        })
    }

    fn picture(&mut self, drawing: &Drawing, cut_out: bool) -> usize {
        let same = |p: &Picture| p.cut_out == cut_out && p.svg == drawing.svg;
        if let Some(i) = self.pictures.iter().position(same) {
            return i;
        }
        self.pictures.push(Picture {
            cut_out,
            svg: drawing.svg.clone(),
            width: drawing.frame.w,
            height: drawing.frame.h,
        });
        self.pictures.len() - 1
    }

    /// A rectangle covered with a paint, for wrapping around a solid.
    fn swatch(&mut self, paint: &Color, aspect: f64) -> usize {
        let mut scene = alone(self.scene, SceneNode::Place(plain_place("swatch")));
        let mut shape = Shape::new("swatch", Template::Rectangle);
        shape.operations.push(Operation::Fill(paint.clone()));
        scene.shapes = vec![shape];
        scene.defaults.clear();
        let h = scene.document_size.h;
        let size = Dimension { w: h * aspect, h };
        scene.document_size = size;
        if let Some(SceneNode::Place(place)) = scene.nodes.first_mut() {
            place.size = Some(size);
        }
        let drawing = Drawing {
            svg: resolve::resolve_scene(&scene),
            frame: size,
            content: size,
        };
        self.picture(&drawing, false)
    }

    // ── Materials ─────────────────────────────────────────────────────

    /// The built-in material a name leads to, with every change on the way.
    fn named(&mut self, name: &str, aspect: f64, depth: usize) -> Option<Material> {
        let own = self.scene.materials.iter().find(|m| m.name == name);
        let Some(own) = own.filter(|m| depth < 16 && m.spec.base.as_deref() != Some(name)) else {
            return materials::named(name);
        };
        let spec = own.spec.clone();
        let base = match &spec.base {
            Some(base) => self.named(base, aspect, depth + 1)?,
            None => materials::named("paint")?,
        };
        Some(self.change(base, &spec, aspect))
    }

    fn change(&mut self, mut m: Material, spec: &MaterialSpec, aspect: f64) -> Material {
        match &spec.fill {
            Some(Color::Hex(hex)) => {
                let color = linear(&Color::Hex(hex.clone())).unwrap_or(m.color);
                // The second color keeps its distance to the first.
                m.accent = std::array::from_fn(|i| {
                    let ratio = m.accent[i] / m.color[i].max(0.02);
                    (color[i] * ratio).clamp(0.0, 1.0)
                });
                m.color = color;
                m.picture = None;
            }
            Some(Color::CurrentColor) => (m.color, m.picture) = ([0.0; 3], None),
            Some(Color::None) | None => {}
            Some(paint) => m.picture = Some(self.swatch(paint, aspect)),
        }
        if let Some(accent) = spec.accent.as_ref().and_then(linear) {
            m.accent = accent;
        }
        if let Some(texture) = spec.texture {
            m.texture = texture;
            if spec.accent.is_none() && m.accent == m.color {
                m.accent = scale(m.color, 0.55);
            }
        }
        for (value, n) in &spec.values {
            m.set(*value, *n);
        }
        m
    }

    /// Later specs go on top of earlier ones. One that has a material of its
    /// own starts afresh.
    fn material(
        &mut self,
        specs: &[&MaterialSpec],
        drawing: Option<&Paint>,
        aspect: f64,
    ) -> Material {
        let first = specs.iter().rposition(|s| s.base.is_some());
        let name = first.and_then(|i| specs[i].base.clone());
        let name = name.as_deref().unwrap_or("paint");
        let mut m = self.named(name, aspect, 0).unwrap_or_default();
        if let Some(paint) = drawing.filter(|_| takes_color(&m)) {
            match paint {
                Paint::Color(color) => m.color = *color,
                Paint::Picture(i) => m.picture = Some(*i),
            }
        }
        for spec in &specs[first.unwrap_or(0)..] {
            m = self.change(m, spec, aspect);
        }
        m
    }

    /// What an extruded shape is painted with in the drawing.
    fn paint(&mut self, name: &str, drawing: &Drawing) -> Paint {
        let shape = self.scene.find_shape(name);
        let ops = shape.map_or(&[][..], |s| &s.operations);
        let find = |ops: &[Operation], stroke: bool| {
            ops.iter().rev().find_map(|op| match op {
                Operation::Fill(c) if !stroke => Some(c.clone()),
                Operation::Stroke(c) if stroke => Some(c.clone()),
                _ => None,
            })
        };
        let color = |stroke| {
            find(ops, stroke)
                .or_else(|| find(&self.scene.defaults, stroke))
                .filter(|c| *c != Color::None)
        };
        let only = match (color(false), color(true)) {
            (Some(fill), None) => linear(&fill),
            (None, Some(stroke)) => linear(&stroke),
            (None, None) if shape.is_some() => Some([0.0; 3]),
            _ => None,
        };
        match only {
            Some(color) => Paint::Color(color),
            None => Paint::Picture(self.picture(drawing, false)),
        }
    }
}

/// The color of a drawing, as a single color where that is enough.
enum Paint {
    Color(Vec3),
    Picture(usize),
}

/// Paint, cloth and plastic come in any color. Gold and oak do not.
fn takes_color(m: &Material) -> bool {
    let dyed = matches!(
        m.texture,
        Texture::Plain | Texture::Weave | Texture::Leather | Texture::Plaster
    );
    dyed && m.metal == 0.0 && m.clear == 0.0
}

/// How far a stroke, a blur or an estimated letter can reach past a shape.
fn room_around(shape: &Shape) -> f64 {
    let mut room: f64 = 0.0;
    if shape.is_text() {
        let size = shape.font_size();
        room = size.unwrap_or(crate::text_metrics::DEFAULT_FONT_SIZE) * 0.4;
    }
    let mut stroke = None;
    for op in &shape.operations {
        match op {
            Operation::Stroke(c) if *c != Color::None => {
                stroke.get_or_insert(1.0);
            }
            Operation::StrokeWidth(w) => stroke = Some(w.0),
            Operation::Blur(b) => room += b * 3.0,
            _ => {}
        }
    }
    room + stroke.unwrap_or(0.0)
}

// ── Things ────────────────────────────────────────────────────────────

/// A thing in its place, with the box around it.
struct Placed {
    thing: Thing,
    center: Vec3,
    size: Vec3,
    /// Half its size, along its own axes.
    half: Vec3,
    /// How far it reaches up and down from its center.
    reach: f64,
    flat: bool,
    visible: bool,
}

/// Width, height and depth, where open sides follow the ones that are given.
fn measure(natural: Vec3, size: &Size, factor: f64) -> Vec3 {
    let factor = factor.max(1e-6);
    if let Some(longest) = size.longest {
        let most = natural.iter().copied().fold(1e-9, f64::max);
        return natural.map(|n| n * longest / most * factor);
    }
    let ratio = size
        .sides()
        .iter()
        .zip(natural)
        .filter_map(|(side, n)| (n > 0.0).then_some((*side)? / n))
        .fold(f64::INFINITY, f64::min);
    let ratio = if ratio.is_finite() { ratio } else { 1.0 };
    let sides = size.sides();
    std::array::from_fn(|i| sides[i].unwrap_or(natural[i] * ratio) * factor)
}

/// How far a form reaches up from its center after it has been turned.
fn reach(form: &Form, turn: &[Vec3; 3], half: Vec3) -> f64 {
    let up: Vec3 = std::array::from_fn(|k| turn[k][1].abs() * half[k]);
    match form {
        Form::Sphere { .. } => length(up),
        Form::Cylinder { .. } | Form::Cone { .. } | Form::Lathe { .. } | Form::Torus { .. } => {
            up[0].hypot(up[2]) + up[1]
        }
        _ => up[0] + up[1] + up[2],
    }
}

impl Props<'_> {
    /// The things of a world as they are now, and at rest when that is
    /// something else.
    fn arrange(&mut self, world: &World) -> (Vec<Placed>, Option<Vec<Placed>>) {
        let ground = world.floor.as_ref().map_or(0.0, |floor| floor.height);
        let placed = self.place_all(&world.things, ground);
        if world.rest == world.things {
            return (placed, None);
        }
        // Only their places matter, so their pictures are thrown away.
        let mut still = Props {
            scene: self.scene,
            pictures: Vec::new(),
            drawings: std::mem::take(&mut self.drawings),
        };
        (placed, Some(still.place_all(&world.rest, ground)))
    }

    /// Everything in its place. Things stand on the `ground` when nothing else
    /// is below them.
    fn place_all(&mut self, things: &[ThingSpec], ground: f64) -> Vec<Placed> {
        let mut built: Vec<Placed> = things.iter().filter_map(|spec| self.build(spec)).collect();
        // Things can stand on each other in any order.
        let index = |name: &str, built: &[Placed]| built.iter().position(|p| p.thing.name == name);
        let mut done: Vec<bool> = vec![false; built.len()];
        for _ in 0..things.len() {
            for spec in things {
                let Some(i) = index(&spec.name, &built).filter(|i| !done[*i]) else {
                    continue;
                };
                let lift = [0.0, built[i].reach, 0.0];
                let center = match &spec.stand {
                    Stand::Center => spec.at,
                    Stand::Base => add(add(spec.at, [0.0, ground, 0.0]), lift),
                    Stand::On(other) => match index(other, &built) {
                        Some(j) if done[j] => {
                            let below = &built[j];
                            let [x, y, z] = below.center;
                            add(add([x, y + below.reach, z], spec.at), lift)
                        }
                        _ => continue,
                    },
                };
                let placed = &mut built[i];
                let down = turn(&placed.thing.turn, [0.0, placed.half[1], 0.0]);
                placed.thing.at = sub(center, down);
                placed.center = center;
                done[i] = true;
            }
        }
        built
    }

    fn build(&mut self, spec: &ThingSpec) -> Option<Placed> {
        let unit_height = self.scene.document_size.h.max(1e-9);
        let (form, material, size, flat) = match &spec.what {
            What::Shape(name) => {
                let fill = spec.material.fill.as_ref();
                let drawing = self.draw(name, fill, false)?;
                let natural = [
                    drawing.content.w / unit_height,
                    drawing.content.h / unit_height,
                    0.0,
                ];
                let size = measure(natural, &spec.size, spec.scale);
                let mut material = match &spec.material.base {
                    // On paper or cloth the drawing is lit like everything else.
                    Some(base) => self.named(base, 1.0, 0).unwrap_or_default(),
                    None => Material {
                        screen: true,
                        ..Material::default()
                    },
                };
                let rest = MaterialSpec {
                    fill: None,
                    ..spec.material.clone()
                };
                material = self.change(material, &rest, 1.0);
                material.picture = Some(self.picture(&drawing, true));
                let form = Form::Card {
                    width: size[0] * drawing.frame.w / drawing.content.w,
                    height: size[1] * drawing.frame.h / drawing.content.h,
                    corner: 0.0,
                };
                (form, material, size, true)
            }
            What::Solid(name) => {
                let declared = self.scene.solids.iter().find(|s| s.name == *name).cloned();
                let solid = match declared {
                    Some(solid) => solid,
                    None => Solid {
                        name: name.clone(),
                        kind: SolidKind::primitive(name)?,
                        size: Size::default(),
                        bevel: None,
                        material: MaterialSpec::default(),
                    },
                };
                let (form, material, size) = self.build_solid(&solid, spec, unit_height)?;
                (form, material, size, false)
            }
        };
        let axes = rotation(spec.rotation);
        let half = scale(size, 0.5);
        let reach = reach(&form, &axes, half);
        // The room around a drawing hangs below the point it stands on.
        let half = match &form {
            Form::Card { height, .. } => [half[0], height / 2.0, 0.0],
            _ => half,
        };
        Some(Placed {
            thing: Thing {
                name: spec.name.clone(),
                form,
                material,
                turn: axes,
                at: [0.0; 3],
            },
            center: [0.0; 3],
            size,
            half,
            reach,
            flat,
            visible: spec.visible,
        })
    }

    /// Files are found from the folder of the document.
    fn path(&self, src: &str) -> String {
        file(self.scene, src)
    }

    /// Which animation of a model runs, and how far it has come.
    fn clip(&self, path: &str, play: &Play) -> Option<(String, f64)> {
        let clips = object::load(path).ok()?.clips();
        let mut clips = clips.into_iter();
        let (name, length) = match &play.clip {
            Some(wanted) => clips.find(|(name, _)| name == wanted)?,
            None => clips.next()?,
        };
        let seconds = match play.moment {
            Some(moment) => moment.clamp(0.0, length),
            None if length > 0.0 => self.scene.runtime.eval_time.rem_euclid(length),
            None => 0.0,
        };
        Some((name, seconds))
    }

    fn build_solid(
        &mut self,
        solid: &Solid,
        spec: &ThingSpec,
        unit_height: f64,
    ) -> Option<(Form, Material, Vec3)> {
        let drawing = match &solid.kind {
            SolidKind::Extrude { shape, .. } => Some((shape, self.draw(shape, None, false)?)),
            SolidKind::Lathe { shape } => Some((shape, self.draw(shape, None, true)?)),
            _ => None,
        };
        let flat = drawing.as_ref().map_or([1.0, 1.0], |(_, d)| {
            [d.content.w / unit_height, d.content.h / unit_height]
        });
        let natural = match &solid.kind {
            SolidKind::Box | SolidKind::Sphere | SolidKind::Cylinder | SolidKind::Cone => [1.0; 3],
            SolidKind::Torus => [1.0, 0.28, 1.0],
            SolidKind::Capsule => [0.5, 1.0, 0.5],
            SolidKind::Extrude { depth, .. } => {
                let usual = 0.2 * flat[0].min(flat[1]);
                [flat[0], flat[1], depth.unwrap_or(usual)]
            }
            SolidKind::Lathe { .. } => [flat[0] * 2.0, flat[1], flat[0] * 2.0],
            SolidKind::Model { src, .. } => object::load(&self.path(src)).ok()?.size(),
        };
        let own = measure(natural, &solid.size, 1.0);
        let size = measure(own, &spec.size, spec.scale);
        let shrink = size[1] / own[1].max(1e-9);
        let least = size.iter().copied().fold(f64::INFINITY, f64::min);
        let bevel = match solid.bevel {
            Some(bevel) => bevel * shrink,
            None if drawing.is_some() => (size[2] * 0.12).min(size[1] * 0.012),
            None => least * 0.015,
        };
        let material = {
            let specs = [&solid.material, &spec.material];
            // Paint goes once around a round thing.
            let around = match solid.kind {
                SolidKind::Box | SolidKind::Extrude { .. } => 1.0,
                _ => std::f64::consts::PI,
            };
            let aspect = (size[0] * around / size[1].max(1e-9)).clamp(0.05, 20.0);
            let paint = drawing.as_ref().map(|(shape, d)| self.paint(shape, d));
            let paint = paint.filter(|p| {
                // A drawing covers the front of what is cut out of it. It has
                // no meaning on something turned around an axis.
                matches!(
                    (&solid.kind, p),
                    (SolidKind::Extrude { .. }, _) | (_, Paint::Color(_))
                )
            });
            self.material(&specs, paint.as_ref(), aspect)
        };
        let form = match (&solid.kind, drawing) {
            (SolidKind::Box, _) => Form::Box { size, bevel },
            (SolidKind::Sphere, _) => Form::Sphere { size },
            (SolidKind::Cylinder, _) => Form::Cylinder { size, bevel },
            (SolidKind::Cone, _) => Form::Cone { size, bevel },
            (SolidKind::Torus, _) => Form::Torus { size },
            (SolidKind::Capsule, _) => Form::Capsule { size },
            (SolidKind::Extrude { .. }, Some((_, d))) => Form::Extrude {
                size: [
                    size[0] * d.frame.w / d.content.w,
                    size[1] * d.frame.h / d.content.h,
                    size[2],
                ],
                svg: d.svg,
                bevel,
            },
            (SolidKind::Lathe { .. }, Some((_, d))) => Form::Lathe { svg: d.svg, size },
            (SolidKind::Model { src, play }, _) => {
                let path = self.path(src);
                let specs = [&solid.material, &spec.material];
                let repainted = specs
                    .iter()
                    .any(|s| s.base.is_some() || s.fill.is_some() || s.texture.is_some());
                Form::Model {
                    version: object::version(&path),
                    size,
                    clip: play.as_ref().and_then(|play| self.clip(&path, play)),
                    finish: (!repainted).then(|| {
                        let values = specs.iter().flat_map(|s| s.values.iter().copied());
                        values.collect()
                    }),
                    path,
                }
            }
            _ => return None,
        };
        Some((form, material, size))
    }
}

// ── The camera ────────────────────────────────────────────────────────

/// A camera that looks at a point from a distance. Moving between two of
/// these goes in an arc and keeps looking at things on the way.
#[derive(Clone, Copy)]
struct Shot {
    pivot: Vec3,
    forward: Vec3,
    up: Vec3,
    distance: f64,
    /// How far away the point is that the camera looks at. It can focus on
    /// something else.
    gaze: f64,
    half_width: f64,
    opening: f64,
    exposure: f64,
}

impl Shot {
    fn lens(&self, world: &World) -> Lens {
        Lens {
            eye: self.eye(),
            forward: self.forward,
            up: self.up,
            half_width: self.half_width,
            opening: self.opening,
            focus: self.distance,
            exposure: self.exposure + world.exposure.unwrap_or(0.0),
        }
    }

    fn look(&self) -> Vec3 {
        add(self.eye(), scale(self.forward, self.gaze))
    }

    fn eye(&self) -> Vec3 {
        sub(self.pivot, scale(self.forward, self.distance))
    }

    fn toward(&self, to: &Self, t: f64) -> Self {
        let number = |a: f64, b: f64| a + (b - a) * t;
        // Distances and focal lengths change by the same share every moment.
        let share = |a: f64, b: f64| (a.ln() + (b.ln() - a.ln()) * t).exp();
        let forward = swing(self.forward, to.forward, t);
        let up = swing(self.up, to.up, t);
        // Keep the two at a right angle on the way.
        let up = unit(sub(up, scale(forward, dot(up, forward))));
        Self {
            pivot: mix(self.pivot, to.pivot, t),
            forward,
            up,
            distance: share(self.distance, to.distance),
            gaze: share(self.gaze, to.gaze),
            half_width: share(self.half_width, to.half_width),
            opening: number(self.opening, to.opening).max(0.0),
            exposure: number(self.exposure, to.exposure),
        }
    }
}

/// Turn one direction into another at an even pace.
fn swing(a: Vec3, b: Vec3, t: f64) -> Vec3 {
    let angle = dot(a, b).clamp(-1.0, 1.0).acos();
    if angle < 1e-6 {
        return b;
    }
    if angle > std::f64::consts::PI - 1e-4 {
        // Straight back: go around through any direction to the side.
        let aside = if a[1].abs() < 0.9 {
            [0.0, 1.0, 0.0]
        } else {
            [1.0, 0.0, 0.0]
        };
        let side = unit(cross(a, aside));
        let (s, c) = (t * std::f64::consts::PI).sin_cos();
        return unit(add(scale(a, c), scale(side, s)));
    }
    let s = angle.sin();
    unit(add(
        scale(a, ((1.0 - t) * angle).sin() / s),
        scale(b, (t * angle).sin() / s),
    ))
}

struct Set<'a> {
    world: &'a World,
    placed: &'a [Placed],
    /// The same things before anything moves.
    rest: &'a [Placed],
    aspect: f64,
}

fn corners(p: &Placed) -> impl Iterator<Item = Vec3> + '_ {
    (0..8).map(move |i| {
        let sign = |bit: usize| if i >> bit & 1 == 1 { 1.0 } else { -1.0 };
        let local = [
            p.half[0] * sign(0),
            p.half[1] * sign(1),
            p.half[2] * sign(2),
        ];
        add(p.center, turn(&p.thing.turn, local))
    })
}

impl Set<'_> {
    fn shot(&self) -> Shot {
        let camera = |name: &str| self.world.cameras.iter().find(|c| c.name == name);
        match &self.world.view {
            Some(view) => {
                let usual = CameraSpec::new("camera");
                let from = self.look(camera(&view.from).unwrap_or(&usual));
                let to = self.look(camera(&view.to).unwrap_or(&usual));
                // Easing curves can overshoot, and so can the camera.
                from.toward(&to, view.progress)
            }
            None => match self.world.cameras.first() {
                Some(camera) => self.look(camera),
                None => self.look(&CameraSpec::new("camera")),
            },
        }
    }

    /// How far from `middle` the cameras stand, at the most.
    fn farthest_camera(&self, middle: Vec3) -> f64 {
        let usual = [CameraSpec::new("camera")];
        let cameras = match self.world.cameras.as_slice() {
            [] => &usual,
            cameras => cameras,
        };
        let away = |camera| length(sub(self.look(camera).eye(), middle));
        cameras.iter().map(away).fold(0.0, f64::max)
    }

    fn find(&self, name: &str) -> Option<&Placed> {
        self.placed.iter().find(|p| p.thing.name == name)
    }

    fn look(&self, camera: &CameraSpec) -> Shot {
        let lens = camera.lens.unwrap_or(LENS).clamp(4.0, 2000.0);
        let half_width = 18.0 / lens;
        let exposure = camera.exposure.unwrap_or(0.0);
        if let Some(page) = camera.fit.as_ref().and_then(|name| self.find(name)) {
            let [w, h, d] = page.half;
            let distance = w.max(h * self.aspect) / half_width;
            let front = scale(page.thing.turn[2], d);
            return Shot {
                pivot: add(page.center, front),
                forward: scale(page.thing.turn[2], -1.0),
                up: page.thing.turn[1],
                distance,
                gaze: distance.max(1e-6),
                half_width,
                opening: camera.aperture.map_or(0.0, |f| opening(distance, lens, f)),
                exposure,
            };
        }

        // A camera follows the thing it looks at. How much it shows is decided
        // at rest, so that it does not zoom while something turns or grows.
        let target = match &camera.look {
            Some(Target::Thing(name)) => self.find(name),
            _ => None,
        };
        let aimed: Vec<&Placed> = match target {
            Some(found) => {
                let name = &found.thing.name;
                self.rest.iter().filter(|p| p.thing.name == *name).collect()
            }
            None => {
                let shown: Vec<&Placed> = self.rest.iter().filter(|p| p.visible).collect();
                match shown.is_empty() {
                    true => self.rest.iter().collect(),
                    false => shown,
                }
            }
        };
        let framed: Vec<Vec3> = aimed.iter().flat_map(|p| corners(p)).collect();
        let (still, _) = extent(&framed);
        let pivot = match (&camera.look, target) {
            (Some(Target::Point(point)), _) => *point,
            (_, Some(found)) => found.center,
            _ => still,
        };
        let still = match camera.look {
            Some(Target::Point(_)) => pivot,
            _ => still,
        };

        let forward = match camera.from {
            Some(from) => unit(sub(pivot, from)),
            None => {
                // Straight on for flat pages, and from the side for solids.
                let pointed = matches!(camera.look, Some(Target::Point(_)));
                let flat = !pointed && !aimed.is_empty() && aimed.iter().all(|p| p.flat);
                let usual = if flat { (0.0, 0.0) } else { (24.0, 14.0) };
                let (right, above) = camera.orbit.unwrap_or(usual);
                let (sr, cr) = right.to_radians().sin_cos();
                let (sa, ca) = above.to_radians().sin_cos();
                [-sr * ca, -sa, -cr * ca]
            }
        };
        let upright = if forward[1].abs() > 0.9999 {
            [0.0, 0.0, -forward[1].signum()]
        } else {
            [0.0, 1.0, 0.0]
        };
        let right = unit(cross(forward, upright));
        let up = cross(right, forward);
        let (s, c) = camera.roll.unwrap_or(0.0).to_radians().sin_cos();
        let up = add(scale(up, c), scale(right, s));

        let distance = match (camera.from, camera.distance) {
            (Some(from), _) => length(sub(pivot, from)).max(1e-6),
            (None, Some(distance)) => distance,
            // Just far enough to see all of it with some air around.
            (None, None) => framed
                .iter()
                .map(|p| {
                    let v = sub(*p, still);
                    let x = dot(v, right).abs() / (half_width * 0.84);
                    let y = dot(v, up).abs() / (half_width / self.aspect * 0.84);
                    x.max(y) - dot(v, forward)
                })
                .fold(1e-3, f64::max),
        };
        let eye = sub(pivot, scale(forward, distance));
        // Photographers focus on the side of a thing that they see, and not on
        // its middle.
        let front = |name: &str| {
            let still = self.rest.iter().find(|p| p.thing.name == name)?;
            let depth = (0..3).map(|i| dot(still.thing.turn[i], forward).abs() * still.half[i]);
            let middle = dot(sub(self.find(name)?.center, eye), forward);
            Some(middle - depth.sum::<f64>() * 0.6)
        };
        let focus = match (&camera.focus, &camera.look) {
            (Some(Target::Point(point)), _) => dot(sub(*point, eye), forward),
            (Some(Target::Thing(name)), _) | (None, Some(Target::Thing(name))) => {
                front(name).unwrap_or(distance)
            }
            _ => distance,
        }
        .max(distance * 1e-3);
        Shot {
            pivot: add(eye, scale(forward, focus)),
            forward,
            up,
            distance: focus,
            gaze: distance.max(1e-6),
            half_width,
            opening: opening(focus, lens, camera.aperture.unwrap_or(8.0)),
            exposure,
        }
    }
}

/// Radius of the opening. It grows with the scene, so that `aperture=2.8`
/// gives the same picture of a toy car and of a real one.
fn opening(focus: f64, lens: f64, aperture: f64) -> f64 {
    focus * 0.008 * (lens / 50.0) * (2.8 / aperture)
}

/// The middle of the box around some points, and half its diagonal.
fn extent(points: &[Vec3]) -> (Vec3, f64) {
    if points.is_empty() {
        return ([0.0, 0.5, 0.0], 1.0);
    }
    let edge = |pick: fn(f64, f64) -> f64, from: f64| -> Vec3 {
        std::array::from_fn(|i| points.iter().map(|p| p[i]).fold(from, pick))
    };
    let low = edge(f64::min, f64::INFINITY);
    let high = edge(f64::max, f64::NEG_INFINITY);
    let reach = length(sub(high, low)) / 2.0;
    (scale(add(low, high), 0.5), reach.max(1e-3))
}

/// The rectangle in the document that a thing is seen in.
fn project(lens: &Lens, at: (f64, f64), area: Dimension, placed: &Placed) -> Option<Bounds> {
    let right = unit(cross(lens.forward, lens.up));
    let aspect = area.w / area.h.max(1e-9);
    let mut out = (
        f64::INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    );
    for corner in corners(placed) {
        let v = sub(corner, lens.eye);
        let ahead = dot(v, lens.forward);
        if ahead <= 1e-6 {
            return None;
        }
        let x = dot(v, right) / ahead / lens.half_width;
        let y = dot(v, lens.up) / ahead / lens.half_width * aspect;
        let x = at.0 + (x + 1.0) / 2.0 * area.w;
        let y = at.1 + (1.0 - y) / 2.0 * area.h;
        out = (out.0.min(x), out.1.min(y), out.2.max(x), out.3.max(y));
    }
    Some(out)
}

// ── Names ─────────────────────────────────────────────────────────────

fn file(scene: &Scene, src: &str) -> String {
    let base = scene.runtime.base_dir.as_deref();
    let path = base.map_or_else(|| src.into(), |dir| dir.join(src));
    path.to_string_lossy().into_owned()
}

/// What is wrong with the file of a model, and the closest name to a clip that
/// it does not have.
pub fn missing_model(scene: &Scene, solid: &Solid) -> Option<(String, Option<String>)> {
    let SolidKind::Model { src, play } = &solid.kind else {
        return None;
    };
    let name = &solid.name;
    let object = match object::load(&file(scene, src)) {
        Ok(object) => object,
        Err(problem) => return Some((format!("solid '{name}': {problem}"), None)),
    };
    let play = play.as_ref()?;
    let clips = object.clips();
    let names: Vec<&str> = clips.iter().map(|(name, _)| name.as_str()).collect();
    if names.is_empty() {
        return Some((format!("solid '{name}': {src} has no animations"), None));
    }
    let wanted = play.clip.as_deref()?;
    if names.contains(&wanted) {
        return None;
    }
    let guess = crate::diagnostics::suggest(wanted, &names).map(str::to_string);
    let has = names.join(", ");
    Some((
        format!("solid '{name}': {src} has no clip '{wanted}'. It has {has}"),
        guess,
    ))
}

/// The first name in a world that leads nowhere, as an error message and the
/// closest name that exists.
pub fn missing_name(scene: &Scene, world: &World) -> Option<(String, Option<String>)> {
    let broken = |message: String, wanted: &str, names: Vec<&str>| {
        let guess = crate::diagnostics::suggest(wanted, &names).map(str::to_string);
        Some((message, guess))
    };
    let shape = |name: &str| scene.find_shape(name).is_some();
    let drawing = |name: &str| shape(name) || scene.find_component(name).is_some();
    let shapes = || scene.shapes.iter().map(|s| s.name.as_str());
    let things: Vec<&str> = world.things.iter().map(|t| t.name.as_str()).collect();
    for thing in &world.things {
        let (who, room) = (&thing.name, &world.name);
        match &thing.what {
            What::Shape(name) if !drawing(name) => {
                let components = scene.components.iter().map(|c| c.name.as_str());
                return broken(
                    format!("'{who}' in '{room}' uses shape '{name}', which does not exist"),
                    name,
                    shapes().chain(components).collect(),
                );
            }
            What::Solid(name) => {
                let declared = scene.solids.iter().any(|s| s.name == *name);
                if !declared && SolidKind::primitive(name).is_none() {
                    let solids = scene.solids.iter().map(|s| s.name.as_str());
                    return broken(
                        format!("'{who}' in '{room}' uses solid '{name}', which does not exist"),
                        name,
                        solids.chain(PRIMITIVES.iter().copied()).collect(),
                    );
                }
            }
            What::Shape(_) => {}
        }
        if let Stand::On(other) = &thing.stand {
            if !things.contains(&other.as_str()) || other == who {
                return broken(
                    format!("'{who}' in '{room}' stands on '{other}', which is not in this world"),
                    other,
                    things,
                );
            }
        }
    }
    if let Some(LightSource::Photo(src)) = world.light.as_ref().map(|l| &l.source) {
        let path = file(scene, src);
        if !std::path::Path::new(&path).is_file() {
            let message = format!("the light in '{}': there is no file at {path}", world.name);
            return Some((message, None));
        }
    }
    for camera in &world.cameras {
        for name in camera.targets() {
            if !things.contains(&name) {
                return broken(
                    format!(
                        "camera '{}' in '{}' looks for '{name}', which is not in this world",
                        camera.name, world.name
                    ),
                    name,
                    things,
                );
            }
        }
    }
    world
        .materials()
        .find_map(|spec| missing_material(scene, spec))
}

/// A material that leads nowhere, or back to itself.
pub fn missing_material(scene: &Scene, spec: &MaterialSpec) -> Option<(String, Option<String>)> {
    let mut wanted = spec.base.as_deref()?;
    for _ in 0..16 {
        let own = scene.materials.iter().find(|m| m.name == wanted);
        match own.and_then(|m| m.spec.base.as_deref()) {
            Some(next) if next != wanted => wanted = next,
            _ if own.is_some() || materials::named(wanted).is_some() => return None,
            _ => {
                let own = scene.materials.iter().map(|m| m.name.as_str());
                let names: Vec<&str> = own
                    .chain(materials::NAMES.iter().map(|(n, _)| *n))
                    .collect();
                let guess = crate::diagnostics::suggest(wanted, &names).map(str::to_string);
                return Some((format!("there is no material '{wanted}'"), guess));
            }
        }
    }
    Some((format!("material '{wanted}' is made from itself"), None))
}

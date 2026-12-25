//! Measures what stands in a world: where every thing is in the room, how far
//! it reaches, and where the camera sees it on the page.

use serde::Serialize;

use super::model::{ThingSpec, What, World};
use super::object;
use super::stage::{arranged, Bounds, Standing};
use super::vector::{add, scale, sub, turn};
use super::{Form, Vec3};
use crate::resolve::element_bboxes;
use crate::scene::{Scene, SceneNode};

/// All worlds of a document at one moment.
#[derive(Debug, Clone, Default)]
pub struct Survey {
    pub things: Vec<Measured>,
    pub cameras: Vec<Camera>,
}

#[derive(Debug, Clone)]
pub struct Measured {
    /// The name it has on the page, such as `room.mug`.
    pub name: String,
    /// The template of a solid, or `shape` or `component` for a flat drawing.
    pub kind: &'static str,
    pub visible: bool,
    /// Where it is seen on the page. A thing that is hidden or behind the camera
    /// has none.
    pub bbox: Option<Bounds>,
    pub world: Extent,
}

/// Where a thing is in the coordinates of its world.
#[derive(Debug, Clone, Serialize)]
pub struct Extent {
    /// The point under its middle that it stands on, as in `at=`.
    pub at: Vec3,
    /// Its middle, as in `center=`.
    pub center: Vec3,
    /// Width, height and depth before it is turned.
    pub size: Vec3,
    /// Degrees around x, then y, then z.
    pub rotation: Vec3,
    /// The corners of the box around it, along the axes of the world.
    pub min: Vec3,
    pub max: Vec3,
    pub extremes: Extremes,
}

/// The points that reach the furthest in each direction, such as the tip of a
/// spout. When a whole edge or face does, this is the middle of it.
#[derive(Debug, Clone, Serialize)]
pub struct Extremes {
    pub min_x: Vec3,
    pub max_x: Vec3,
    pub min_y: Vec3,
    pub max_y: Vec3,
    pub min_z: Vec3,
    pub max_z: Vec3,
}

#[derive(Debug, Clone, Serialize)]
pub struct Camera {
    /// The name of the world it films.
    pub world: String,
    pub eye: Vec3,
    /// The point it looks at.
    pub look: Vec3,
}

pub fn survey(scene: &Scene) -> Survey {
    let mut out = Survey::default();
    visit(scene, &scene.nodes, "", &mut out);
    if !out.things.is_empty() {
        // These have been carried out through groups, frames and components.
        let boxes = element_bboxes(scene);
        for thing in out.things.iter_mut().filter(|t| t.visible) {
            thing.bbox = boxes.get(&thing.name).copied();
        }
    }
    out
}

fn visit(scene: &Scene, nodes: &[SceneNode], prefix: &str, out: &mut Survey) {
    for node in nodes {
        match node {
            SceneNode::World(world) => measure(scene, world, prefix, out),
            SceneNode::Group(group) => visit(scene, &group.children, prefix, out),
            SceneNode::Frame(frame) => visit(scene, &frame.children, prefix, out),
            SceneNode::Instance(instance) => {
                if let Some(component) = scene.find_component(&instance.component) {
                    let prefix = format!("{prefix}{}.", instance.name);
                    visit(scene, &component.children, &prefix, out);
                }
            }
            SceneNode::Place(_) | SceneNode::Boolean(_) | SceneNode::Link(_) => {}
        }
    }
}

fn measure(scene: &Scene, world: &World, prefix: &str, out: &mut Survey) {
    let (things, eye, look) = arranged(scene, world);
    let name = format!("{prefix}{}", world.name);
    out.things.extend(things.iter().map(|thing| {
        let extremes = extremes(thing);
        Measured {
            name: format!("{name}.{}", thing.spec.name),
            kind: kind(scene, thing.spec),
            visible: thing.spec.visible,
            bbox: None,
            world: Extent {
                at: thing.at,
                center: thing.center,
                size: thing.size,
                rotation: thing.spec.rotation,
                min: [extremes.min_x[0], extremes.min_y[1], extremes.min_z[2]],
                max: [extremes.max_x[0], extremes.max_y[1], extremes.max_z[2]],
                extremes,
            },
        }
    }));
    out.cameras.push(Camera {
        world: name,
        eye,
        look,
    });
}

fn kind(scene: &Scene, spec: &ThingSpec) -> &'static str {
    match &spec.what {
        What::Solid(name) => {
            let own = scene.solids.iter().find(|s| s.name == *name);
            let own = own.map(|s| s.kind.template());
            // A name without a `solid` line is the name of a template.
            let mut templates = super::model::TEMPLATES.iter().copied();
            own.or_else(|| templates.find(|t| t == name))
                .unwrap_or("solid")
        }
        What::Shape(name) if scene.find_shape(name).is_some() => "shape",
        What::Shape(_) => "component",
    }
}

fn extremes(thing: &Standing<'_>) -> Extremes {
    let points = triangles(thing);
    let furthest = |axis: usize, sign: f64| match &points {
        Some(points) => middle_of_furthest(points, axis, sign),
        None => {
            // The direction as the thing itself sees it.
            let toward = std::array::from_fn(|k| thing.turn[k][axis] * sign);
            let point = furthest_point(&thing.form, thing.size, toward);
            add(thing.center, turn(&thing.turn, point))
        }
    };
    Extremes {
        min_x: furthest(0, -1.0),
        max_x: furthest(0, 1.0),
        min_y: furthest(1, -1.0),
        max_y: furthest(1, 1.0),
        min_z: furthest(2, -1.0),
        max_z: furthest(2, 1.0),
    }
}

/// The corners of the triangles of a model where they are in the world, just as
/// they are drawn.
fn triangles(thing: &Standing<'_>) -> Option<Vec<Vec3>> {
    let Form::Model {
        path, size, clip, ..
    } = &thing.form
    else {
        return None;
    };
    let object = object::load(path).ok()?;
    let (clip, seconds) = match clip {
        Some((name, seconds)) => (Some(name.as_str()), *seconds),
        None => (None, 0.0),
    };
    let (foot, by) = (object.foot(), object.stretch(*size));
    let to_world = |p: Vec3| {
        let standing: Vec3 = std::array::from_fn(|i| (p[i] - foot[i]) * by[i]);
        let from_center = sub(standing, [0.0, size[1] / 2.0, 0.0]);
        add(thing.center, turn(&thing.turn, from_center))
    };
    let mut points = Vec::new();
    for part in object.pose(clip, seconds) {
        // A file can hold points that no triangle uses.
        let mut used = vec![false; part.positions.len()];
        for i in &part.indices {
            if let Some(used) = used.get_mut(*i as usize) {
                *used = true;
            }
        }
        let used = part.positions.iter().zip(used).filter(|(_, used)| *used);
        points.extend(used.map(|(p, _)| to_world(*p)));
    }
    (!points.is_empty()).then_some(points)
}

/// The middle of the box around all points that reach as far as the furthest.
fn middle_of_furthest(points: &[Vec3], axis: usize, sign: f64) -> Vec3 {
    let reach = |p: &Vec3| p[axis] * sign;
    let most = points.iter().map(reach).fold(f64::NEG_INFINITY, f64::max);
    let least = points.iter().map(reach).fold(f64::INFINITY, f64::min);
    // Files hold single precision, so a level rim is not quite level.
    let level = most - (most - least) * 1e-6;
    let mut low = [f64::INFINITY; 3];
    let mut high = [f64::NEG_INFINITY; 3];
    for p in points.iter().filter(|p| reach(p) >= level) {
        low = std::array::from_fn(|i| low[i].min(p[i]));
        high = std::array::from_fn(|i| high[i].max(p[i]));
    }
    let mut middle = scale(add(low, high), 0.5);
    middle[axis] = most * sign;
    middle
}

/// Which side something is on, where the middle is a side of its own.
fn side(v: f64) -> f64 {
    if v.abs() < 1e-9 {
        0.0
    } else {
        v.signum()
    }
}

/// The point of an ellipsoid that is furthest `toward` somewhere.
fn on_ellipsoid(half: Vec3, toward: Vec3) -> Vec3 {
    let pull: Vec3 = std::array::from_fn(|i| half[i] * toward[i]);
    let length = super::vector::length(pull);
    if length < 1e-9 * super::vector::length(half) {
        return [0.0; 3];
    }
    std::array::from_fn(|i| half[i] * pull[i] / length)
}

/// The point of a form that is furthest `toward` somewhere, from its middle.
/// Edges count as sharp. What is cut or turned out of a drawing counts as the
/// block or the cylinder around it.
fn furthest_point(form: &Form, size: Vec3, toward: Vec3) -> Vec3 {
    let half = scale(size, 0.5);
    let [x, y, z] = toward;
    let ring = |half: Vec3| on_ellipsoid([half[0], 0.0, half[2]], [x, 0.0, z]);
    // Round things are made round, and then get their depth.
    let deep = size[2] / size[0].max(1e-12);
    let ball = |r: f64| on_ellipsoid([r, r, r * deep], toward);
    match form {
        Form::Sphere { .. } => on_ellipsoid(half, toward),
        Form::Cylinder { .. } | Form::Lathe { .. } => {
            add(ring(half), [0.0, side(y) * half[1], 0.0])
        }
        Form::Cone { .. } => {
            let tip = [0.0, half[1], 0.0];
            let base = add(ring(half), [0.0, -half[1], 0.0]);
            let ahead = super::vector::dot(sub(tip, base), toward);
            match side(ahead / super::vector::length(size).max(1e-12)) {
                s if s > 0.0 => tip,
                s if s < 0.0 => base,
                _ => scale(add(tip, base), 0.5),
            }
        }
        Form::Torus { .. } => {
            let r = half[1];
            let middle = half[0] - r;
            add(ring([middle, 0.0, middle * deep]), ball(r))
        }
        Form::Capsule { .. } => {
            let r = half[0].min(half[1]);
            add(ball(r), [0.0, side(y) * (half[1] - r), 0.0])
        }
        Form::Box { .. } | Form::Card { .. } | Form::Extrude { .. } | Form::Model { .. } => {
            std::array::from_fn(|i| side(toward[i]) * half[i])
        }
    }
}

//! Triangles for the forms of a world.
//!
//! Every mesh stands on `y = 0`, centered around the `y` axis, in its final
//! size. Edges get a small bevel, because no real edge is perfectly sharp and
//! the light it catches is what makes an object look solid.

use bytemuck::{Pod, Zeroable};
use i_overlay::core::fill_rule::FillRule;
use i_overlay::float::simplify::SimplifyShape;
use resvg::tiny_skia::PathSegment;
use resvg::usvg;
use strok_core::world::{Form, Vec3};

#[derive(Debug, Clone, Copy, PartialEq, Pod, Zeroable)]
#[repr(C)]
pub struct Vertex {
    pub position: [f32; 3],
    pub u: f32,
    pub normal: [f32; 3],
    pub v: f32,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Mesh {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
}

type Point = [f64; 2];
/// Closed outlines. The solid is on the left of every edge.
type Outlines = Vec<Vec<Point>>;

/// Neighbouring faces closer to each other than this are shaded as one curve.
const CREASE: f64 = 0.8;
const BEVEL_STEPS: usize = 4;
const TURNS: usize = 160;

pub fn build(form: &Form, fonts: &std::sync::Arc<usvg::fontdb::Database>) -> Result<Mesh, String> {
    Ok(match form {
        Form::Box { size, bevel } => rounded_box(*size, *bevel),
        Form::Sphere { size } => {
            let half_turn = arc([0.0, 0.5], 0.5, -90.0, 90.0, 96);
            lathe(&[half_turn], TURNS).stretched(*size)
        }
        Form::Capsule { size: [w, h, d] } => {
            let r = (w / 2.0).min(h / 2.0);
            let mut line = arc([0.0, r], r, -90.0, 0.0, 48);
            line.extend(arc([0.0, h - r], r, 0.0, 90.0, 48));
            lathe(&[line], TURNS).stretched_depth(d / w)
        }
        Form::Cylinder {
            size: [w, h, d],
            bevel,
        } => {
            let outline = [[0.0, 0.0], [w / 2.0, 0.0], [w / 2.0, *h], [0.0, *h]];
            let b = bevel.min(w * 0.49).min(h * 0.49);
            lathe(&[rounded(&outline, b)], TURNS).stretched_depth(d / w)
        }
        Form::Cone {
            size: [w, h, d],
            bevel,
        } => {
            let outline = [[0.0, 0.0], [w / 2.0, 0.0], [0.0, *h]];
            let b = bevel.min(w * 0.2).min(h * 0.2);
            lathe(&[rounded(&outline, b)], TURNS).stretched_depth(d / w)
        }
        Form::Torus { size: [w, h, d] } => {
            let r = h / 2.0;
            let ring = arc([w / 2.0 - r, r], r, 0.0, 360.0, 64);
            lathe(&[ring], TURNS).stretched_depth(d / w)
        }
        Form::Card {
            width,
            height,
            corner,
        } => card(*width, *height, *corner),
        Form::Extrude { svg, size, bevel } => {
            let mut outlines = outlines(svg, fonts, [size[0], size[1]])?;
            let origin = stand(&mut outlines, true);
            extrude(&outlines, *size, *bevel, origin)
        }
        Form::Lathe { svg, size } => {
            // The drawing's left edge is the axis, so a gap to it is a hole.
            let mut outlines = outlines(svg, fonts, [size[0] / 2.0, size[1]])?;
            for p in outlines.iter_mut().flatten() {
                p[0] = p[0].max(0.0);
            }
            stand(&mut outlines, false);
            lathe(&outlines, TURNS).stretched_depth(size[2] / size[0])
        }
        Form::Model { .. } => return Err("a model has several meshes".into()),
    })
}

impl Mesh {
    fn push(&mut self, position: Vec3, normal: Vec3, uv: Point) -> u32 {
        self.vertices.push(Vertex {
            position: position.map(|v| v as f32),
            u: uv[0] as f32,
            normal: strok_core::world::vector::unit(normal).map(|v| v as f32),
            v: uv[1] as f32,
        });
        self.vertices.len() as u32 - 1
    }

    fn quad(&mut self, [a, b, c, d]: [u32; 4]) {
        self.indices.extend([a, b, c, a, c, d]);
    }

    /// Scale, with normals that stay at right angles to the surface.
    pub fn stretched(mut self, by: Vec3) -> Self {
        for v in &mut self.vertices {
            let mut n = [0.0; 3];
            for i in 0..3 {
                v.position[i] *= by[i] as f32;
                n[i] = f64::from(v.normal[i]) / by[i].abs().max(1e-9);
            }
            v.normal = strok_core::world::vector::unit(n).map(|v| v as f32);
        }
        self
    }

    fn stretched_depth(self, ratio: f64) -> Self {
        if (ratio - 1.0).abs() < 1e-9 {
            self
        } else {
            self.stretched([1.0, 1.0, ratio])
        }
    }
}

fn arc(center: Point, r: f64, from: f64, to: f64, steps: usize) -> Vec<Point> {
    (0..=steps)
        .map(|i| {
            let a = (from + (to - from) * i as f64 / steps as f64).to_radians();
            [center[0] + r * a.cos(), center[1] + r * a.sin()]
        })
        .collect()
}

/// Round the corners of an outline, except those on the axis.
fn rounded(outline: &[Point], r: f64) -> Vec<Point> {
    let n = outline.len();
    let mut out = Vec::new();
    for i in 0..n {
        let (a, p, b) = (outline[(i + n - 1) % n], outline[i], outline[(i + 1) % n]);
        if p[0] <= 1e-9 || r <= 1e-9 {
            out.push(p);
            continue;
        }
        let to = |q: Point| {
            let l = (q[0] - p[0]).hypot(q[1] - p[1]);
            [(q[0] - p[0]) / l, (q[1] - p[1]) / l]
        };
        let (u, v) = (to(a), to(b));
        let start = [p[0] + u[0] * r, p[1] + u[1] * r];
        let end = [p[0] + v[0] * r, p[1] + v[1] * r];
        for k in 0..=BEVEL_STEPS * 2 {
            // A conic through the corner is a circle for right angles.
            let t = k as f64 / (BEVEL_STEPS * 2) as f64;
            let w = std::f64::consts::FRAC_1_SQRT_2;
            let (c0, c1, c2) = ((1.0 - t).powi(2), 2.0 * w * t * (1.0 - t), t * t);
            let sum = c0 + c1 + c2;
            out.push(std::array::from_fn(|i| {
                (c0 * start[i] + c1 * p[i] + c2 * end[i]) / sum
            }));
        }
    }
    out
}

/// Normals at both ends of every edge of a closed outline. Ends of edges that
/// meet at a flat angle share one.
fn edge_normals(outline: &[Point]) -> Vec<[Point; 2]> {
    let n = outline.len();
    let flat: Vec<Point> = (0..n)
        .map(|i| {
            let (p, q) = (outline[i], outline[(i + 1) % n]);
            let (dx, dy) = (q[0] - p[0], q[1] - p[1]);
            let l = dx.hypot(dy).max(1e-12);
            [dy / l, -dx / l]
        })
        .collect();
    let blend = |a: Point, b: Point| {
        if a[0] * b[0] + a[1] * b[1] > CREASE {
            let s = [a[0] + b[0], a[1] + b[1]];
            let l = s[0].hypot(s[1]).max(1e-12);
            Some([s[0] / l, s[1] / l])
        } else {
            None
        }
    };
    (0..n)
        .map(|i| {
            [
                blend(flat[(i + n - 1) % n], flat[i]).unwrap_or(flat[i]),
                blend(flat[i], flat[(i + 1) % n]).unwrap_or(flat[i]),
            ]
        })
        .collect()
}

/// Turn outlines in the `x, y` plane around the `y` axis.
fn lathe(outlines: &[Vec<Point>], turns: usize) -> Mesh {
    let mut mesh = Mesh::default();
    let (low, high) = outlines
        .iter()
        .flatten()
        .fold((f64::MAX, f64::MIN), |(l, h), p| (l.min(p[1]), h.max(p[1])));
    let tall = (high - low).max(1e-9);
    for outline in outlines {
        let normals = edge_normals(outline);
        for (i, [n0, n1]) in normals.iter().enumerate() {
            let (p, q) = (outline[i], outline[(i + 1) % outline.len()]);
            let degenerate = (p[0] - q[0]).hypot(p[1] - q[1]) < 1e-9;
            if degenerate || (p[0] < 1e-9 && q[0] < 1e-9) {
                continue;
            }
            // At the axis a smooth surface points straight along it.
            let at_axis = |p: Point, n: Point| {
                if p[0] < 1e-9 && n[1].abs() > 0.9 {
                    [0.0, n[1].signum()]
                } else {
                    n
                }
            };
            let (n0, n1) = (at_axis(p, *n0), at_axis(q, *n1));
            let first = mesh.vertices.len() as u32;
            for k in 0..=turns {
                let u = k as f64 / turns as f64;
                let (s, c) = (u * std::f64::consts::TAU).sin_cos();
                for (p, n) in [(p, n0), (q, n1)] {
                    mesh.push(
                        [p[0] * s, p[1], p[0] * c],
                        [n[0] * s, n[1], n[0] * c],
                        [u, (high - p[1]) / tall],
                    );
                }
            }
            for k in 0..turns as u32 {
                let a = first + k * 2;
                if p[0] < 1e-9 {
                    mesh.indices.extend([a, a + 3, a + 1]);
                } else if q[0] < 1e-9 {
                    mesh.indices.extend([a, a + 2, a + 1]);
                } else {
                    mesh.quad([a, a + 2, a + 3, a + 1]);
                }
            }
        }
    }
    mesh
}

/// The backdrop of a photo studio: a round floor that curves up into a wall,
/// seen from the inside.
pub fn cove(radius: f64, curve: f64, height: f64) -> Mesh {
    let mut line = vec![([0.0, 0.0], [0.0, 1.0])];
    for i in 0..=48 {
        let a = f64::from(i) / 48.0 * std::f64::consts::FRAC_PI_2;
        let (s, c) = a.sin_cos();
        line.push(([radius - curve + curve * s, curve - curve * c], [-s, c]));
    }
    line.push(([radius, height], [-1.0, 0.0]));
    let mut mesh = Mesh::default();
    let turns = TURNS as u32 * 2;
    for (p, n) in &line {
        for k in 0..=turns {
            let (s, c) = (f64::from(k) / f64::from(turns) * std::f64::consts::TAU).sin_cos();
            mesh.push(
                [p[0] * s, p[1], p[0] * c],
                [n[0] * s, n[1], n[0] * c],
                [0.5, 0.5],
            );
        }
    }
    for i in 0..line.len() as u32 - 1 {
        for k in 0..turns {
            let a = i * (turns + 1) + k;
            let b = a + turns + 1;
            if i == 0 {
                mesh.indices.extend([a, b, b + 1]);
            } else {
                mesh.quad([a, b, b + 1, a + 1]);
            }
        }
    }
    mesh
}

/// A round, level floor, facing up.
pub fn disc(radius: f64) -> Mesh {
    let mut mesh = Mesh::default();
    let up = [0.0, 1.0, 0.0];
    mesh.push([0.0; 3], up, [0.5, 0.5]);
    let turns = TURNS as u32 * 2;
    for k in 0..=turns {
        let (s, c) = (f64::from(k) / f64::from(turns) * std::f64::consts::TAU).sin_cos();
        let around = [s * 0.5 + 0.5, c * 0.5 + 0.5];
        mesh.push([radius * s, 0.0, radius * c], up, around);
    }
    for k in 1..=turns {
        mesh.indices.extend([0, k, k + 1]);
    }
    mesh
}

/// A level floor, facing up.
pub fn floor(radius: f64) -> Mesh {
    let mut mesh = Mesh::default();
    for (x, z) in [(-1.0, 1.0), (1.0, 1.0), (1.0, -1.0), (-1.0, -1.0)] {
        mesh.push(
            [x * radius, 0.0, z * radius],
            [0.0, 1.0, 0.0],
            [x * 0.5 + 0.5, z * 0.5 + 0.5],
        );
    }
    mesh.quad([0, 1, 2, 3]);
    mesh
}

fn rounded_box([w, h, d]: Vec3, bevel: f64) -> Mesh {
    let half = [w / 2.0, h / 2.0, d / 2.0];
    let r = bevel.clamp(0.0, half[0].min(half[1]).min(half[2]) * 0.999);
    let mut mesh = Mesh::default();
    // Positions along one side: closely spaced through the bevels, with
    // equal angles, and one long step between them.
    let steps = |half: f64| -> Vec<f64> {
        if r <= 1e-9 {
            return vec![-half, half];
        }
        let bend = |i: usize| {
            let angle = (45.0 * i as f64 / BEVEL_STEPS as f64).to_radians();
            r * angle.tan()
        };
        let mut out: Vec<f64> = (0..=BEVEL_STEPS)
            .rev()
            .map(|i| -(half - r) - bend(i))
            .collect();
        out.extend((0..=BEVEL_STEPS).map(|i| half - r + bend(i)));
        out
    };
    for axis in 0..3 {
        let (a, b) = ((axis + 1) % 3, (axis + 2) % 3);
        let (columns, rows) = (steps(half[a]), steps(half[b]));
        for side in [-1.0, 1.0] {
            let first = mesh.vertices.len() as u32;
            for y in &rows {
                for x in &columns {
                    let mut p = [0.0; 3];
                    p[axis] = side * half[axis];
                    p[a] = *x;
                    p[b] = *y;
                    let core: Vec3 = std::array::from_fn(|i| p[i].clamp(r - half[i], half[i] - r));
                    let out = strok_core::world::vector::sub(p, core);
                    let mut n = [0.0; 3];
                    n[axis] = side;
                    if r > 1e-9 {
                        n = strok_core::world::vector::unit(out);
                    }
                    let place: Vec3 = if r > 1e-9 {
                        std::array::from_fn(|i| core[i] + n[i] * r)
                    } else {
                        p
                    };
                    // Every side shows its picture upright, read from outside.
                    let uv = match (axis, side > 0.0) {
                        (0, true) => [0.5 - place[2] / d, 0.5 - place[1] / h],
                        (0, false) => [0.5 + place[2] / d, 0.5 - place[1] / h],
                        (1, true) => [0.5 + place[0] / w, 0.5 + place[2] / d],
                        (1, false) => [0.5 + place[0] / w, 0.5 - place[2] / d],
                        (_, true) => [0.5 + place[0] / w, 0.5 - place[1] / h],
                        (_, false) => [0.5 - place[0] / w, 0.5 - place[1] / h],
                    };
                    mesh.push([place[0], place[1] + half[1], place[2]], n, uv);
                }
            }
            let across = columns.len() as u32;
            for y in 0..rows.len() as u32 - 1 {
                for x in 0..across - 1 {
                    let i = first + y * across + x;
                    let quad = [i, i + 1, i + 1 + across, i + across];
                    if side > 0.0 {
                        mesh.quad(quad);
                    } else {
                        mesh.quad([quad[0], quad[3], quad[2], quad[1]]);
                    }
                }
            }
        }
    }
    mesh
}

fn card(w: f64, h: f64, corner: f64) -> Mesh {
    let r = corner.clamp(0.0, w.min(h) / 2.0);
    let mut outline = Vec::new();
    for (cx, cy, from) in [
        (w / 2.0 - r, r, -90.0),
        (w / 2.0 - r, h - r, 0.0),
        (r - w / 2.0, h - r, 90.0),
        (r - w / 2.0, r, 180.0),
    ] {
        let steps = if r > 0.0 { 16 } else { 0 };
        if steps == 0 {
            outline.push([cx, cy]);
        } else {
            outline.extend(arc([cx, cy], r, from, from + 90.0, steps));
        }
    }
    let mut mesh = Mesh::default();
    for p in &outline {
        mesh.push(
            [p[0], p[1], 0.0],
            [0.0, 0.0, 1.0],
            [0.5 + p[0] / w, 1.0 - p[1] / h],
        );
    }
    for i in 1..outline.len() as u32 - 1 {
        mesh.indices.extend([0, i, i + 1]);
    }
    mesh
}

/// Give outlines a depth. `origin` is where they were in the drawing, whose
/// size is `w` by `h`.
fn extrude(outlines: &Outlines, [w, h, depth]: Vec3, bevel: f64, origin: Point) -> Mesh {
    let mut mesh = Mesh::default();
    let half = depth / 2.0;
    let bevel = bevel.clamp(0.0, half * 0.95);
    // How far each step of the profile is moved inward, its place along z, and
    // how much its normal leans toward the front.
    let mut profile: Vec<(f64, f64, f64)> = Vec::new();
    let steps = if bevel > 1e-9 { BEVEL_STEPS } else { 0 };
    for i in 0..=steps {
        let a = if steps == 0 {
            0.0
        } else {
            i as f64 / steps as f64 * std::f64::consts::FRAC_PI_2
        };
        profile.push((
            bevel * (1.0 - a.cos()),
            half - bevel + bevel * a.sin(),
            a.sin(),
        ));
    }
    let uv = |p: Point| [(p[0] + origin[0]) / w, -(p[1] + origin[1]) / h];

    // Which outline is a hole in which: earcut needs them grouped.
    let area = |o: &[Point]| -> f64 {
        (0..o.len())
            .map(|i| {
                let (p, q) = (o[i], o[(i + 1) % o.len()]);
                p[0] * q[1] - q[0] * p[1]
            })
            .sum::<f64>()
            / 2.0
    };
    let mut groups: Vec<Vec<usize>> = Vec::new();
    for (i, outline) in outlines.iter().enumerate() {
        if area(outline) > 0.0 || groups.is_empty() {
            groups.push(vec![i]);
        } else if let Some(group) = groups.last_mut() {
            group.push(i);
        }
    }

    let moved: Vec<Vec<Point>> = outlines.iter().map(|o| inward(o, bevel)).collect();
    let at = |outline: usize, i: usize, inset: f64| -> Point {
        let (p, m) = (outlines[outline][i], moved[outline][i]);
        [p[0] + m[0] * inset, p[1] + m[1] * inset]
    };

    for (o, outline) in outlines.iter().enumerate() {
        let n = outline.len();
        for (i, [n0, n1]) in edge_normals(outline).into_iter().enumerate() {
            let j = (i + 1) % n;
            let mut rings: Vec<(f64, f64, f64)> =
                profile.iter().rev().map(|&(m, z, l)| (m, -z, -l)).collect();
            rings.extend(&profile);
            let first = mesh.vertices.len() as u32;
            for &(inset, z, lean) in &rings {
                let flat = (1.0 - lean * lean).max(0.0).sqrt();
                for (k, normal) in [(i, n0), (j, n1)] {
                    let p = at(o, k, inset);
                    mesh.push(
                        [p[0], p[1], z],
                        [normal[0] * flat, normal[1] * flat, lean],
                        uv(p),
                    );
                }
            }
            for k in 0..rings.len() as u32 - 1 {
                let a = first + k * 2;
                mesh.quad([a, a + 1, a + 3, a + 2]);
            }
        }
    }

    for group in groups {
        let mut points: Vec<Point> = Vec::new();
        let mut holes: Vec<u32> = Vec::new();
        for (k, &o) in group.iter().enumerate() {
            if k > 0 {
                holes.push(points.len() as u32);
            }
            points.extend((0..outlines[o].len()).map(|i| at(o, i, bevel)));
        }
        let mut triangles: Vec<u32> = Vec::new();
        earcut::Earcut::new().earcut(points.iter().copied(), &holes, &mut triangles);
        for side in [1.0, -1.0] {
            let first = mesh.vertices.len() as u32;
            for p in &points {
                mesh.push([p[0], p[1], side * half], [0.0, 0.0, side], uv(*p));
            }
            for t in triangles.as_chunks::<3>().0 {
                let [a, b, c] = [
                    points[t[0] as usize],
                    points[t[1] as usize],
                    points[t[2] as usize],
                ];
                let front = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]) > 0.0;
                let (p, q, r) = (first + t[0], first + t[1], first + t[2]);
                if front == (side > 0.0) {
                    mesh.indices.extend([p, q, r]);
                } else {
                    mesh.indices.extend([p, r, q]);
                }
            }
        }
    }
    mesh
}

/// For each corner, how it moves when the outline shrinks by one unit. Corners
/// that would run into each other before it has shrunk by `most` move less.
fn inward(outline: &[Point], most: f64) -> Vec<Point> {
    let n = outline.len();
    let edge = |i: usize| {
        let (p, q) = (outline[i % n], outline[(i + 1) % n]);
        let (dx, dy) = (q[0] - p[0], q[1] - p[1]);
        let l = dx.hypot(dy).max(1e-12);
        ([dx / l, dy / l], l)
    };
    let mut moves: Vec<Point> = (0..n)
        .map(|i| {
            let (a, b) = (edge(i + n - 1).0, edge(i).0);
            // Very sharp corners would move far, so they are cut short.
            let reach = (1.0 + a[0] * b[0] + a[1] * b[1]).max(0.35);
            [-(a[1] + b[1]) / reach, (a[0] + b[0]) / reach]
        })
        .collect();
    let mut share = vec![1.0_f64; n];
    for i in 0..n {
        let j = (i + 1) % n;
        let (along, l) = edge(i);
        let (p, q) = (moves[i], moves[j]);
        let closer = (p[0] - q[0]) * along[0] + (p[1] - q[1]) * along[1];
        if closer * most > l * 0.95 {
            let keep = l * 0.95 / (closer * most);
            share[i] = share[i].min(keep);
            share[j] = share[j].min(keep);
        }
    }
    for (m, share) in moves.iter_mut().zip(share) {
        *m = m.map(|v| v * share);
    }
    moves
}

/// The filled areas of a drawing as outlines, where the whole drawing gets the
/// size `w` by `h`. Its top left corner is at zero, and `y` points up.
fn outlines(
    svg: &str,
    fonts: &std::sync::Arc<usvg::fontdb::Database>,
    [w, h]: Point,
) -> Result<Outlines, String> {
    let options = usvg::Options {
        fontdb: fonts.clone(),
        ..Default::default()
    };
    let tree = usvg::Tree::from_str(svg, &options).map_err(|e| e.to_string())?;
    let mut areas: Outlines = Vec::new();
    let tolerance = f64::from(tree.size().width().max(tree.size().height())) / 4000.0;
    collect(tree.root(), tolerance, &mut areas);

    let mut out: Outlines = Vec::new();
    for shape in areas.simplify_shape(FillRule::NonZero) {
        for (i, mut contour) in shape.into_iter().enumerate() {
            contour.dedup_by(|a, b| (a[0] - b[0]).hypot(a[1] - b[1]) < tolerance * 0.2);
            if contour.len() < 3 {
                continue;
            }
            for p in &mut contour {
                *p = [
                    p[0] / f64::from(tree.size().width()) * w,
                    -p[1] / f64::from(tree.size().height()) * h,
                ];
            }
            let turn: f64 = (0..contour.len())
                .map(|k| {
                    let (p, q) = (contour[k], contour[(k + 1) % contour.len()]);
                    p[0] * q[1] - q[0] * p[1]
                })
                .sum();
            // The first outline of a shape is its outside, the rest are holes.
            if (turn > 0.0) != (i == 0) {
                contour.reverse();
            }
            out.push(contour);
        }
    }
    if out.is_empty() {
        return Err("the drawing has no filled area to give depth".into());
    }
    Ok(out)
}

fn collect(group: &usvg::Group, tolerance: f64, areas: &mut Outlines) {
    for node in group.children() {
        match node {
            usvg::Node::Group(g) => collect(g, tolerance, areas),
            usvg::Node::Text(text) => collect(text.flattened(), tolerance, areas),
            usvg::Node::Path(path) => {
                let transform = path.abs_transform();
                if path.is_visible() && path.fill().is_some() {
                    let rule = match path.fill().map(|f| f.rule()) {
                        Some(usvg::FillRule::EvenOdd) => FillRule::EvenOdd,
                        _ => FillRule::NonZero,
                    };
                    if let Some(data) = path.data().clone().transform(transform) {
                        flatten(&data, tolerance, rule, areas);
                    }
                }
                let stroke = path.stroke().filter(|_| path.is_visible());
                if let Some(wide) = stroke.and_then(|s| path.data().stroke(&s.to_tiny_skia(), 4.0))
                {
                    if let Some(data) = wide.transform(transform) {
                        flatten(&data, tolerance, FillRule::NonZero, areas);
                    }
                }
            }
            usvg::Node::Image(_) => {}
        }
    }
}

/// Add the areas that a path fills. Holes keep the opposite direction of their
/// outside, so areas from several paths can be joined afterwards.
fn flatten(path: &resvg::tiny_skia::Path, tolerance: f64, rule: FillRule, areas: &mut Outlines) {
    let mut lines: Outlines = Vec::new();
    let point = |p: resvg::tiny_skia::Point| [f64::from(p.x), f64::from(p.y)];
    let mut line: Vec<Point> = Vec::new();
    let mut finish = |line: &mut Vec<Point>| {
        if line.len() > 2 {
            lines.push(std::mem::take(line));
        }
        line.clear();
    };
    // Enough straight pieces that none is further than `tolerance` away.
    let pieces = |bend: f64| ((bend / tolerance).sqrt().ceil() as usize).clamp(2, 64);
    for segment in path.segments() {
        let last = line.last().copied().unwrap_or([0.0; 2]);
        match segment {
            PathSegment::MoveTo(p) => {
                finish(&mut line);
                line.push(point(p));
            }
            PathSegment::LineTo(p) => line.push(point(p)),
            PathSegment::QuadTo(a, p) => {
                let (a, p) = (point(a), point(p));
                let bend = (last[0] - 2.0 * a[0] + p[0]).hypot(last[1] - 2.0 * a[1] + p[1]);
                let n = pieces(bend / 4.0);
                line.extend((1..=n).map(|i| {
                    let t = i as f64 / n as f64;
                    let s = 1.0 - t;
                    std::array::from_fn(|k| s * s * last[k] + 2.0 * s * t * a[k] + t * t * p[k])
                }));
            }
            PathSegment::CubicTo(a, b, p) => {
                let (a, b, p) = (point(a), point(b), point(p));
                let bend = (last[0] - 2.0 * a[0] + b[0])
                    .hypot(last[1] - 2.0 * a[1] + b[1])
                    .max((a[0] - 2.0 * b[0] + p[0]).hypot(a[1] - 2.0 * b[1] + p[1]));
                let n = pieces(bend * 0.75);
                line.extend((1..=n).map(|i| {
                    let t = i as f64 / n as f64;
                    let s = 1.0 - t;
                    std::array::from_fn(|k| {
                        s * s * s * last[k]
                            + 3.0 * s * s * t * a[k]
                            + 3.0 * s * t * t * b[k]
                            + t * t * t * p[k]
                    })
                }));
            }
            PathSegment::Close => finish(&mut line),
        }
    }
    finish(&mut line);
    areas.extend(lines.simplify_shape(rule).into_iter().flatten());
}

/// Move outlines so that the lowest point is at `y = 0`, and with `centered`
/// also the middle at `x = 0`. Returns where that point was before.
fn stand(outlines: &mut Outlines, centered: bool) -> Point {
    let points = || outlines.iter().flatten();
    let left = points().fold(f64::MAX, |m, p| m.min(p[0]));
    let right = points().fold(f64::MIN, |m, p| m.max(p[0]));
    let low = points().fold(f64::MAX, |m, p| m.min(p[1]));
    let origin = [if centered { (left + right) / 2.0 } else { 0.0 }, low];
    for p in outlines.iter_mut().flatten() {
        *p = [p[0] - origin[0], p[1] - origin[1]];
    }
    origin
}

#[cfg(test)]
mod tests {
    use super::*;
    use strok_core::world::vector::{add, cross, dot, scale, sub};

    fn mesh(form: Form) -> Mesh {
        let mut fonts = usvg::fontdb::Database::new();
        fonts.load_system_fonts();
        build(&form, &std::sync::Arc::new(fonts)).unwrap()
    }

    fn corner(m: &Mesh, i: u32) -> (Vec3, Vec3) {
        let v = &m.vertices[i as usize];
        (v.position.map(f64::from), v.normal.map(f64::from))
    }

    /// Volume by the divergence theorem. It is only right when every triangle
    /// faces outward and the surface has no gaps.
    fn volume(m: &Mesh) -> f64 {
        m.indices
            .as_chunks::<3>()
            .0
            .iter()
            .map(|t| {
                let [a, b, c] = [t[0], t[1], t[2]].map(|i| corner(m, i).0);
                dot(a, cross(b, c)) / 6.0
            })
            .sum()
    }

    fn close(a: f64, b: f64, within: f64) {
        assert!((a - b).abs() <= within * b.abs(), "{a} is not close to {b}");
    }

    const RING: &str = "<svg xmlns='http://www.w3.org/2000/svg' width='100' height='100'>\
        <path fill-rule='evenodd' d='M0 0H100V100H0Z M25 25H75V75H25Z'/></svg>";

    #[test]
    fn solids_are_closed_and_have_the_volume_they_should() {
        let size = [2.0, 3.0, 4.0];
        let pi = std::f64::consts::PI;
        close(volume(&mesh(Form::Box { size, bevel: 0.0 })), 24.0, 1e-6);
        close(volume(&mesh(Form::Box { size, bevel: 0.01 })), 24.0, 0.002);
        close(volume(&mesh(Form::Sphere { size })), pi / 6.0 * 24.0, 0.002);
        close(
            volume(&mesh(Form::Cylinder { size, bevel: 0.0 })),
            pi / 4.0 * 24.0,
            0.002,
        );
        close(
            volume(&mesh(Form::Cone { size, bevel: 0.0 })),
            pi / 12.0 * 24.0,
            0.002,
        );
        close(
            volume(&mesh(Form::Torus {
                size: [2.0, 0.5, 2.0],
            })),
            2.0 * pi * pi * 0.75 * 0.25 * 0.25,
            0.005,
        );
        let ring = |bevel| Form::Extrude {
            svg: RING.into(),
            size: [2.0, 2.0, 0.5],
            bevel,
        };
        close(volume(&mesh(ring(0.0))), 1.5, 1e-4);
        close(volume(&mesh(ring(0.01))), 1.5, 0.01);
        // A square ring from the axis outward is a disc with a round cavity.
        close(
            volume(&mesh(Form::Lathe {
                svg: RING.into(),
                size: [2.0, 1.0, 2.0],
            })),
            pi * (1.0 - 0.5 * (0.75_f64.powi(2) - 0.25_f64.powi(2))),
            0.005,
        );
    }

    #[test]
    fn normals_point_out_of_the_surface_and_meshes_stand_on_the_floor() {
        for form in [
            Form::Box {
                size: [1.0, 2.0, 3.0],
                bevel: 0.1,
            },
            Form::Sphere { size: [1.0; 3] },
            Form::Capsule {
                size: [1.0, 3.0, 1.0],
            },
            Form::Cylinder {
                size: [1.0, 1.0, 1.0],
                bevel: 0.05,
            },
            Form::Torus {
                size: [2.0, 0.5, 2.0],
            },
            Form::Extrude {
                svg: "<svg xmlns='http://www.w3.org/2000/svg' width='300' height='100'>\
                    <text x='0' y='80' font-size='90' font-family='Helvetica'>Rg8</text></svg>"
                    .into(),
                size: [3.0, 1.0, 0.2],
                bevel: 0.01,
            },
        ] {
            let m = mesh(form.clone());
            for t in m.indices.as_chunks::<3>().0 {
                let [a, b, c] = [t[0], t[1], t[2]].map(|i| corner(&m, i));
                let face = cross(sub(b.0, a.0), sub(c.0, a.0));
                if dot(face, face).sqrt() < 1e-9 {
                    continue;
                }
                let shade = scale(add(add(a.1, b.1), c.1), 1.0 / 3.0);
                assert!(dot(face, shade) > 0.0, "{form:?}: a normal points inward");
            }
            let low = m
                .vertices
                .iter()
                .fold(f32::MAX, |l, v| l.min(v.position[1]));
            assert!(low.abs() < 1e-4, "{form:?} stands at {low}");
        }
    }

    #[test]
    fn a_drawing_without_area_is_an_error() {
        let form = Form::Extrude {
            svg: "<svg xmlns='http://www.w3.org/2000/svg' width='9' height='9'/>".into(),
            size: [1.0; 3],
            bevel: 0.0,
        };
        assert!(build(&form, &std::sync::Arc::new(usvg::fontdb::Database::new())).is_err());
    }
}

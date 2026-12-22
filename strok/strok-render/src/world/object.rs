//! Puts 3D models from files on the stage: their triangles in the size they
//! have in the world, and their pictures in the size they are seen in.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use strok_core::world::model::MaterialValue;
use strok_core::world::object::{self, Cover, Finish, Object, Part};
use strok_core::world::vector::{length, scale, sub};
use strok_core::world::{Form, Material, Thing, Vec3, WorldJob};

use super::engine::{Drawn, Pictures};
use super::mesh::{Mesh, Vertex};
use super::scene::{surface, Item, PictureRef, Shape, MODEL, PICTURE, SEES_SOLID, SEES_THIN};

/// Larger pictures than this are made smaller.
const MOST_PIXELS: u32 = 2048;

/// The meshes of the models in the last frame.
#[derive(Default)]
pub struct Models(HashMap<String, Meshes>);

/// The finish of every part, and its triangles.
type Meshes = Arc<Vec<(usize, Arc<Mesh>)>>;

/// How a picture in a model is read.
#[derive(Debug, Clone, Copy)]
enum Use {
    Color(Cover, f64),
    /// Numbers rather than colors.
    Data,
}

impl Models {
    /// Forget the meshes that `job` does not use.
    pub fn keep_only(&mut self, job: &WorldJob) {
        let used: HashSet<String> = job.things.iter().map(|t| key(&t.form)).collect();
        self.0.retain(|key, _| used.contains(key));
    }

    /// The parts of a model, as things of their own.
    pub fn items(
        &mut self,
        job: &WorldJob,
        thing: &Thing,
        width: u32,
        paper_white: f64,
        pictures: &mut Pictures,
    ) -> Result<Vec<Item>, String> {
        let Form::Model {
            path,
            version,
            size,
            clip,
            finish: changes,
        } = &thing.form
        else {
            return Ok(Vec::new());
        };
        let object = object::load(path)?;
        let key = key(&thing.form);
        let meshes = self.0.entry(key.clone()).or_insert_with(|| {
            let clip = clip.as_ref();
            let parts = object.pose(clip.map(|c| c.0.as_str()), clip.map_or(0.0, |c| c.1));
            let meshes = parts
                .iter()
                .map(|p| (p.finish, Arc::new(mesh(p, &object, *size))));
            Arc::new(meshes.collect())
        });
        let sharp = pixels(job, thing, *size, width);
        let grown = size[1] / object.size()[1].max(1e-9);

        let mut items = Vec::new();
        for (i, (finish, mesh)) in meshes.iter().enumerate() {
            let mut item = Item {
                shape: Shape::Part {
                    key: format!("{key} {i}"),
                    mesh: Arc::clone(mesh),
                },
                turn: thing.turn,
                at: thing.at,
                surface: surface(&thing.material, paper_white),
                picture: thing.material.picture.map(PictureRef::Drawing),
                maps: [None; 3],
                mask: match thing.material.clear > 0.0 {
                    true => SEES_THIN,
                    false => SEES_SOLID,
                },
                cut_out: false,
            };
            if let Some(changes) = changes {
                let finish = &object.finishes[*finish];
                let look = Look {
                    finish,
                    changes,
                    grown,
                    least: size.iter().copied().fold(f64::INFINITY, f64::min),
                    paper_white,
                };
                look.put_on(&mut item, mesh);
                let mut picture = |which: Option<usize>, how: Use| {
                    let Some(which) = which else {
                        return Ok(None);
                    };
                    let name = format!("model:{path}:{version}:{which}:{how:?}");
                    let read = || decode(&object, which, how, sharp);
                    pictures.get(&name, sharp, read).map(Some)
                };
                let steady = changes
                    .iter()
                    .any(|(v, _)| matches!(v, MaterialValue::Metal | MaterialValue::Roughness));
                item.maps = [
                    picture(finish.rough_map.filter(|_| !steady), Use::Data)?,
                    picture(finish.relief_map, Use::Data)?,
                    picture(finish.glow_map, Use::Color(Cover::Full, 1.0))?,
                ];
                item.surface.maps[1][3] = (finish.relief as f32).to_bits();
                let mut color =
                    picture(finish.color_map, Use::Color(finish.cover, finish.opacity))?;
                if color.is_none() && finish.cover == Cover::Sheer && finish.opacity < 1.0 {
                    // One pixel is enough to say how transparent all of it is.
                    let name = format!("model:sheer:{}", finish.opacity);
                    color = Some(pictures.get(&name, 1, || Ok(plain(finish.opacity)))?);
                }
                if color.is_some() {
                    item.surface.flags |= PICTURE;
                }
                item.picture = color.map(PictureRef::Drawing);
            }
            items.push(item);
        }
        Ok(items)
    }
}

/// The same triangles always have the same key.
fn key(form: &Form) -> String {
    match form {
        Form::Model {
            path,
            version,
            size,
            clip,
            ..
        } => format!("{path} {version} {size:?} {clip:?}"),
        _ => String::new(),
    }
}

/// Stand a part on `y = 0`, in the size it has in the world.
fn mesh(part: &Part, object: &Object, size: Vec3) -> Mesh {
    let (low, whole) = (object.low, object.size());
    // A flat thing has no depth to stretch.
    let by: Vec3 = std::array::from_fn(|i| match whole[i] > 1e-9 {
        true => size[i] / whole[i],
        false => 1.0,
    });
    let foot = [low[0] + whole[0] / 2.0, low[1], low[2] + whole[2] / 2.0];
    let corners = part.positions.iter().zip(&part.normals).zip(&part.uvs);
    let vertices = corners.map(|((p, n), uv)| Vertex {
        position: std::array::from_fn(|i| (p[i] - foot[i]) as f32),
        u: uv[0],
        normal: n.map(|v| v as f32),
        v: uv[1],
    });
    let mesh = Mesh {
        vertices: vertices.collect(),
        indices: part.indices.clone(),
    };
    mesh.stretched(by)
}

/// How many pixels a picture on a thing needs to look sharp.
fn pixels(job: &WorldJob, thing: &Thing, size: Vec3, width: u32) -> u32 {
    let longest = size.iter().copied().fold(1e-9, f64::max);
    let away = length(sub(thing.at, job.lens.eye)) - longest;
    let near = away.max(longest * 0.25);
    let across = f64::from(width) / (2.0 * job.lens.half_width * near) * longest;
    // A picture is cut up and folded around the thing, so a part of it covers
    // each side. Steps let a moving camera use the same picture for a while.
    let wanted = (across * 4.0).clamp(256.0, f64::from(MOST_PIXELS));
    (wanted as u32).next_power_of_two()
}

fn decode(object: &Object, which: usize, how: Use, most: u32) -> Result<Drawn, String> {
    let bytes = &object.pictures[which];
    let image = image::load_from_memory(bytes)
        .map_err(|e| format!("a picture in a model could not be read: {e}"))?;
    let image = match image.width().max(image.height()) > most {
        true => image.thumbnail(most, most),
        false => image,
    };
    let mut rgba = image.into_rgba8();
    for p in rgba.pixels_mut() {
        let covered = match how {
            Use::Data | Use::Color(Cover::Full, _) => 1.0,
            Use::Color(Cover::Holes(cut), by) => {
                f64::from(u8::from(f64::from(p[3]) / 255.0 * by >= cut))
            }
            Use::Color(Cover::Sheer, by) => f64::from(p[3]) / 255.0 * by,
        };
        for i in 0..3 {
            p[i] = (f64::from(p[i]) * covered).round() as u8;
        }
        p[3] = (covered * 255.0).round() as u8;
    }
    let texels = rgba.pixels().map(|p| u32::from_le_bytes(p.0)).collect();
    Ok(Drawn::new(rgba.width(), rgba.height(), texels))
}

fn plain(opacity: f64) -> Drawn {
    let v = (opacity.clamp(0.0, 1.0) * 255.0).round() as u8;
    Drawn::new(1, 1, vec![u32::from_le_bytes([v; 4])])
}

/// A finish on its way onto a part.
struct Look<'a> {
    finish: &'a Finish,
    changes: &'a [(MaterialValue, f64)],
    /// How much larger the model is than in its file.
    grown: f64,
    /// Its shortest side.
    least: f64,
    paper_white: f64,
}

impl Look<'_> {
    fn put_on(&self, item: &mut Item, mesh: &Mesh) {
        let finish = self.finish;
        let mut m = Material {
            color: finish.color,
            metal: finish.metal,
            roughness: finish.roughness,
            clear: finish.clear,
            bend: finish.bend,
            coat: finish.coat,
            fuzz: finish.fuzz,
            ..Material::default()
        };
        let mut brighter = None;
        for (value, n) in self.changes {
            match value {
                MaterialValue::Glow => brighter = Some(n.max(0.0)),
                _ => m.set(*value, *n),
            }
        }
        let window = m.clear > 0.0 && !closed(mesh);
        if window {
            // A sheet without a back has no inside where light could bend.
            m.bend = 1.0;
            m.coat = 1.0;
        }
        item.surface = surface(&m, self.paper_white);
        item.surface.flags |= MODEL;

        let glows = finish.glow.iter().any(|c| *c > 0.0);
        let glow = match (brighter, glows) {
            (by, true) => scale(finish.glow, by.unwrap_or(1.0)),
            (Some(by), false) => scale(finish.color, by),
            (None, false) => [0.0; 3],
        };
        item.surface.glow = scale(glow, self.paper_white).map(|v| v as f32);

        let lost = |left: Vec3, depth: f64| left.map(|c| -c.clamp(0.002, 1.0).ln() / depth);
        let absorb = if m.clear <= 0.0 || window {
            [0.0; 3]
        } else if finish.depth.is_finite() {
            lost(finish.tint, finish.depth * self.grown)
        } else {
            lost(finish.color, self.least * 0.5)
        };
        item.surface.absorb = absorb.map(|v| v as f32);

        let see_through = m.clear > 0.0 || finish.cover != Cover::Full;
        item.mask = if see_through { SEES_THIN } else { SEES_SOLID };
        item.cut_out = m.clear <= 0.0 && finish.cover != Cover::Full;
    }
}

/// Whether a mesh has an inside: every edge joins two triangles.
fn closed(mesh: &Mesh) -> bool {
    let place = |i: u32| mesh.vertices[i as usize].position.map(f32::to_bits);
    let mut edges: HashMap<_, i32> = HashMap::new();
    for t in mesh.indices.as_chunks::<3>().0 {
        for (a, b) in [(0, 1), (1, 2), (2, 0)] {
            let (a, b) = (place(t[a]), place(t[b]));
            if a != b {
                *edges.entry((a.min(b), a.max(b))).or_default() += if a < b { 1 } else { -1 };
            }
        }
    }
    edges.values().all(|sum| *sum == 0)
}

//! Reads 3D models from glTF files (`.glb` and `.gltf`).
//!
//! An [`Object`] is a file in memory. [`Object::pose`] gives its triangles at
//! one moment of one of its animations, in the file's own units.

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::UNIX_EPOCH;

use gltf::animation::util::ReadOutputs;
use gltf::animation::{Interpolation, Property};

use super::vector::{cross, sub, unit};
use super::Vec3;

/// Extensions a file can depend on and still be drawn right.
const KNOWN: &[&str] = &[
    "KHR_lights_punctual",
    "KHR_materials_clearcoat",
    "KHR_materials_emissive_strength",
    "KHR_materials_ior",
    "KHR_materials_sheen",
    "KHR_materials_specular",
    "KHR_materials_transmission",
    "KHR_materials_unlit",
    "KHR_materials_volume",
    "KHR_mesh_quantization",
    "KHR_texture_transform",
];

/// A glTF file, ready to be drawn.
pub struct Object {
    pub finishes: Vec<Finish>,
    /// PNG or JPEG files, just as they are stored.
    pub pictures: Vec<Vec<u8>>,
    /// The corners of the box around it at rest.
    pub low: Vec3,
    pub high: Vec3,
    document: gltf::Document,
    buffers: Vec<Vec<u8>>,
}

/// All triangles with the same finish.
#[derive(Debug, Clone, Default)]
pub struct Part {
    pub finish: usize,
    pub positions: Vec<Vec3>,
    pub normals: Vec<Vec3>,
    pub uvs: Vec<[f32; 2]>,
    pub indices: Vec<u32>,
}

/// How a part of a model looks. The numbers multiply the pictures.
#[derive(Debug, Clone, PartialEq)]
pub struct Finish {
    pub color: Vec3,
    pub opacity: f64,
    pub metal: f64,
    pub roughness: f64,
    pub glow: Vec3,
    pub clear: f64,
    pub bend: f64,
    /// What is left of white light after it has gone `depth` through the glass.
    pub tint: Vec3,
    pub depth: f64,
    pub coat: f64,
    pub fuzz: f64,
    pub cover: Cover,
    /// Indices into [`Object::pictures`].
    pub color_map: Option<usize>,
    /// Roughness in green and metal in blue.
    pub rough_map: Option<usize>,
    pub relief_map: Option<usize>,
    pub relief: f64,
    pub glow_map: Option<usize>,
}

/// What the transparency of a picture means.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Cover {
    /// Nothing. The surface is solid.
    Full,
    /// There is a hole wherever the picture is more transparent than this.
    Holes(f64),
    /// Light passes to the same degree.
    Sheer,
}

/// A name for the file and what it holds, which changes when it is saved.
pub fn version(path: &str) -> u64 {
    let changed = std::fs::metadata(path).and_then(|m| Ok((m.modified()?, m.len())));
    changed.map_or(0, |(time, length)| {
        let time = time.duration_since(UNIX_EPOCH).unwrap_or_default();
        (time.as_nanos() as u64) ^ length.rotate_left(40)
    })
}

/// Read a file, or find it in memory when it has not changed since last time.
pub fn load(path: &str) -> Result<Arc<Object>, String> {
    type Loaded = Result<Arc<Object>, String>;
    static LOADED: OnceLock<Mutex<HashMap<String, (u64, Loaded)>>> = OnceLock::new();
    let now = version(path);
    let mut loaded = LOADED
        .get_or_init(Mutex::default)
        .lock()
        .map_err(|e| e.to_string())?;
    if let Some((_, object)) = loaded
        .get(path)
        .filter(|(then, _)| *then == now && now != 0)
    {
        return object.clone();
    }
    // A long session can try many models. The ones in use come right back.
    if loaded.len() >= 32 {
        loaded.clear();
    }
    let object = Object::open(Path::new(path)).map(Arc::new);
    loaded.insert(path.to_string(), (now, object.clone()));
    object
}

impl Object {
    fn open(path: &Path) -> Result<Self, String> {
        let shown = path.display();
        let bytes = std::fs::read(path).map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => format!("there is no file at {shown}"),
            _ => format!("{shown} could not be read: {e}"),
        })?;
        Self::from_bytes(&bytes, path.parent()).map_err(|e| format!("{shown} {e}"))
    }

    /// `folder` is where the file's own pictures and data lie.
    fn from_bytes(bytes: &[u8], folder: Option<&Path>) -> Result<Self, String> {
        let broken = |e: gltf::Error| format!("is not a working glTF file: {e}");
        let rough = gltf::Gltf::from_slice_without_validation(bytes).map_err(broken)?;
        let needs = &rough.document.as_json().extensions_required;
        if let Some(unknown) = needs.iter().find(|e| !KNOWN.contains(&e.as_str())) {
            let advice = match unknown.as_str() {
                "KHR_draco_mesh_compression" | "EXT_meshopt_compression" => {
                    "Export it again without compression"
                }
                "KHR_texture_basisu" | "EXT_texture_webp" | "EXT_texture_avif" => {
                    "Export it again with PNG or JPEG pictures"
                }
                _ => "Export it again without that extension",
            };
            return Err(format!(
                "needs {unknown}, which Strøk cannot read. {advice}"
            ));
        }
        let gltf::Gltf { document, blob } = rough;
        // The reader trusts that every index leads somewhere.
        gltf_check(&document)?;

        let mut blob = blob;
        let buffers = document
            .buffers()
            .map(|buffer| {
                let data = match buffer.source() {
                    gltf::buffer::Source::Bin => blob.take().ok_or("has no binary part")?,
                    gltf::buffer::Source::Uri(uri) => fetch(uri, folder)?,
                };
                match data.len() < buffer.length() {
                    true => Err("ends too early".to_string()),
                    false => Ok(data),
                }
            })
            .collect::<Result<Vec<_>, String>>()?;
        let pictures = document
            .images()
            .map(|image| match image.source() {
                gltf::image::Source::Uri { uri, .. } => fetch(uri, folder),
                gltf::image::Source::View { view, .. } => buffers
                    .get(view.buffer().index())
                    .and_then(|b| b.get(view.offset()..view.offset() + view.length()))
                    .map(<[u8]>::to_vec)
                    .ok_or_else(|| "ends in the middle of a picture".to_string()),
            })
            .collect::<Result<Vec<_>, String>>()?;
        for accessor in document.accessors() {
            let Some(view) = accessor.view() else {
                continue;
            };
            let stride = view.stride().unwrap_or(accessor.size());
            let last = accessor.count().saturating_sub(1) * stride + accessor.size();
            if accessor.offset() + last > view.length() {
                return Err("has numbers outside its data".into());
            }
            let end = view.offset() + view.length();
            if buffers
                .get(view.buffer().index())
                .is_none_or(|b| b.len() < end)
            {
                return Err("ends too early".into());
            }
        }

        // Things without a material get a plain white one at the end.
        let mut finishes: Vec<Finish> = document.materials().map(|m| finish(&m)).collect();
        finishes.push(Finish::default());
        let mut object = Self {
            finishes,
            pictures,
            low: [0.0; 3],
            high: [0.0; 3],
            document,
            buffers,
        };
        let parts = object.pose(None, 0.0);
        let mut points = parts.iter().flat_map(|p| &p.positions);
        let first = *points.next().ok_or("has no triangles in it")?;
        (object.low, object.high) = points.fold((first, first), |(low, high), p| {
            (
                std::array::from_fn(|i| low[i].min(p[i])),
                std::array::from_fn(|i| high[i].max(p[i])),
            )
        });
        Ok(object)
    }

    pub fn size(&self) -> Vec3 {
        sub(self.high, self.low)
    }

    /// The middle of its lowest side at rest, which is what it stands on.
    pub fn foot(&self) -> Vec3 {
        let (low, whole) = (self.low, self.size());
        [low[0] + whole[0] / 2.0, low[1], low[2] + whole[2] / 2.0]
    }

    /// How much each side is stretched when it gets another `size`.
    pub fn stretch(&self, size: Vec3) -> Vec3 {
        let whole = self.size();
        // A flat thing has no depth to stretch.
        std::array::from_fn(|i| match whole[i] > 1e-9 {
            true => size[i] / whole[i],
            false => 1.0,
        })
    }

    /// Its animations and how many seconds they last.
    pub fn clips(&self) -> Vec<(String, f64)> {
        let clips = self.document.animations();
        clips
            .map(|clip| (clip_name(&clip), self.length(&clip)))
            .collect()
    }

    fn length(&self, clip: &gltf::Animation<'_>) -> f64 {
        let times = clip.channels().filter_map(|channel| {
            let reader = channel.reader(|b| self.buffers.get(b.index()).map(|b| &b[..]));
            reader.read_inputs()?.last()
        });
        f64::from(times.fold(0.0, f32::max))
    }

    /// Its triangles, `seconds` into an animation or at rest.
    pub fn pose(&self, clip: Option<&str>, seconds: f64) -> Vec<Part> {
        let mut nodes: Vec<Pose> = self.document.nodes().map(|n| Pose::rest(&n)).collect();
        let clip = clip.and_then(|name| {
            let mut clips = self.document.animations();
            clips.find(|c| clip_name(c) == name)
        });
        if let Some(clip) = clip {
            for channel in clip.channels() {
                self.play(&channel, seconds as f32, &mut nodes);
            }
        }

        let scene = self.document.default_scene();
        let Some(scene) = scene.or_else(|| self.document.scenes().next()) else {
            return Vec::new();
        };
        // Where every node is, seen from the whole.
        let mut places = vec![IDENTITY; nodes.len()];
        let mut order = Vec::new();
        let mut open: Vec<_> = scene.nodes().map(|n| (n, IDENTITY)).collect();
        while let Some((node, parent)) = open.pop() {
            // A node that is its own ancestor would never end.
            if order.len() > nodes.len() {
                break;
            }
            let place = times(&parent, &nodes[node.index()].matrix());
            places[node.index()] = place;
            open.extend(node.children().map(|child| (child, place)));
            order.push(node);
        }

        let mut parts: Vec<Part> = Vec::new();
        for node in order {
            let Some(mesh) = node.mesh() else {
                continue;
            };
            let bones = node.skin().map(|skin| {
                let reader = skin.reader(|b| self.buffers.get(b.index()).map(|b| &b[..]));
                let mut back = reader.read_inverse_bind_matrices();
                skin.joints()
                    .map(|joint| {
                        let back = back.as_mut().and_then(Iterator::next);
                        let back = back.map_or(IDENTITY, |m| m.map(|c| c.map(f64::from)));
                        times(&places[joint.index()], &back)
                    })
                    .collect::<Vec<_>>()
            });
            let weights = &nodes[node.index()].weights;
            for primitive in mesh.primitives() {
                let finish = primitive.material().index();
                let finish = finish.unwrap_or(self.finishes.len() - 1);
                let part = match parts.iter().position(|p| p.finish == finish) {
                    Some(i) => &mut parts[i],
                    None => {
                        parts.push(Part {
                            finish,
                            ..Part::default()
                        });
                        let last = parts.len() - 1;
                        &mut parts[last]
                    }
                };
                self.add(
                    part,
                    &primitive,
                    &places[node.index()],
                    bones.as_deref(),
                    weights,
                );
            }
        }
        parts.retain(|p| !p.indices.is_empty());
        parts
    }

    /// Move the nodes that one channel of an animation controls.
    fn play(&self, channel: &gltf::animation::Channel<'_>, seconds: f32, nodes: &mut [Pose]) {
        let reader = channel.reader(|b| self.buffers.get(b.index()).map(|b| &b[..]));
        let (Some(inputs), Some(outputs)) = (reader.read_inputs(), reader.read_outputs()) else {
            return;
        };
        let inputs: Vec<f32> = inputs.collect();
        if inputs.is_empty() {
            return;
        }
        let target = channel.target();
        let node = &mut nodes[target.node().index()];
        let way = channel.sampler().interpolation();
        let values: Vec<f32> = match outputs {
            ReadOutputs::Translations(v) => v.flatten().collect(),
            ReadOutputs::Rotations(v) => v.into_f32().flatten().collect(),
            ReadOutputs::Scales(v) => v.flatten().collect(),
            ReadOutputs::MorphTargetWeights(v) => v.into_f32().collect(),
        };
        let turns = target.property() == Property::Rotation;
        let Some(value) = between(&inputs, &values, seconds, way, turns) else {
            return;
        };
        match (target.property(), value.as_slice()) {
            (Property::Translation, &[x, y, z]) => node.at = [x, y, z],
            (Property::Scale, &[x, y, z]) => node.scale = [x, y, z],
            (Property::Rotation, &[x, y, z, w]) => node.turn = [x, y, z, w],
            (Property::MorphTargetWeights, weights) => node.weights = weights.to_vec(),
            _ => {}
        }
    }

    /// Add the triangles of a primitive to the part they belong to.
    fn add(
        &self,
        part: &mut Part,
        primitive: &gltf::Primitive<'_>,
        place: &Matrix,
        bones: Option<&[Matrix]>,
        weights: &[f32],
    ) {
        use gltf::mesh::Mode;
        let reader = primitive.reader(|b| self.buffers.get(b.index()).map(|b| &b[..]));
        let Some(positions) = reader.read_positions() else {
            return;
        };
        let mut positions: Vec<Vec3> = positions.map(|p| p.map(f64::from)).collect();
        let mut normals: Option<Vec<Vec3>> = reader
            .read_normals()
            .map(|n| n.map(|n| n.map(f64::from)).collect())
            .filter(|n: &Vec<_>| n.len() == positions.len());
        for ((moved, turned, _), weight) in reader.read_morph_targets().zip(weights) {
            let weight = f64::from(*weight);
            let shift = |all: &mut [Vec3], by: &mut dyn Iterator<Item = [f32; 3]>| {
                for (v, by) in all.iter_mut().zip(by) {
                    *v = std::array::from_fn(|i| v[i] + weight * f64::from(by[i]));
                }
            };
            if weight != 0.0 {
                if let Some(mut moved) = moved {
                    shift(&mut positions, &mut moved);
                }
                if let (Some(normals), Some(mut turned)) = (&mut normals, turned) {
                    shift(normals, &mut turned);
                }
            }
        }

        let set = texture_set(&primitive.material());
        let uvs: Option<Vec<[f32; 2]>> = reader
            .read_tex_coords(set)
            .map(|uv| uv.into_f32().collect());
        let shift = primitive.material().pbr_metallic_roughness();
        let shift = shift
            .base_color_texture()
            .and_then(|t| t.texture_transform());
        let uv_of = |i: usize| {
            let uv = uvs.as_ref().and_then(|uvs| uvs.get(i)).copied();
            let [u, v] = uv.unwrap_or([0.0; 2]);
            let Some(shift) = &shift else {
                return [u, v];
            };
            let ([x, y], [w, h]) = (shift.offset(), shift.scale());
            let (sin, cos) = shift.rotation().sin_cos();
            let (u, v) = (u * w, v * h);
            [x + u * cos + v * sin, y - u * sin + v * cos]
        };

        // Every corner follows its bones, or its node when it has none.
        let joints = reader.read_joints(0).map(|j| j.into_u16());
        let shares = reader.read_weights(0).map(|w| w.into_f32());
        let held: Option<Vec<Matrix>> = match (bones, joints, shares) {
            (Some(bones), Some(joints), Some(shares)) => {
                let mixed = joints.zip(shares).map(|(joints, shares)| {
                    let mut sum = [[0.0; 4]; 4];
                    let whole: f32 = shares.iter().sum();
                    for (joint, share) in joints.into_iter().zip(shares) {
                        let Some(bone) = bones.get(usize::from(joint)) else {
                            continue;
                        };
                        let share = f64::from(share / whole.max(1e-9));
                        for (sum, bone) in sum.iter_mut().flatten().zip(bone.iter().flatten()) {
                            *sum += bone * share;
                        }
                    }
                    sum
                });
                Some(mixed.collect())
            }
            _ => None,
        };
        let matrix = |i: usize| held.as_ref().and_then(|h| h.get(i)).unwrap_or(place);
        for (i, p) in positions.iter_mut().enumerate() {
            *p = point(matrix(i), *p);
        }
        for (i, n) in normals.iter_mut().flatten().enumerate() {
            *n = across(matrix(i), *n);
        }

        let count = positions.len() as u32;
        let order: Vec<u32> = match reader.read_indices() {
            Some(indices) => indices.into_u32().collect(),
            None => (0..count).collect(),
        };
        let mut triangles: Vec<[u32; 3]> = match primitive.mode() {
            Mode::Triangles => order.as_chunks::<3>().0.to_vec(),
            Mode::TriangleStrip => order
                .windows(3)
                .enumerate()
                .map(|(i, t)| match i % 2 {
                    0 => [t[0], t[1], t[2]],
                    _ => [t[1], t[0], t[2]],
                })
                .collect(),
            Mode::TriangleFan => order
                .windows(2)
                .skip(1)
                .map(|t| [order[0], t[0], t[1]])
                .collect(),
            // Points and lines have no surface.
            _ => return,
        };
        triangles.retain(|t| t.iter().all(|i| *i < count));
        // A mirrored thing has its triangles inside out.
        if held.is_none() && turned_over(place) {
            for t in &mut triangles {
                t.swap(1, 2);
            }
        }

        let base = part.positions.len() as u32;
        match normals {
            Some(normals) => {
                part.uvs.extend((0..positions.len()).map(uv_of));
                part.positions.extend(positions);
                part.normals.extend(normals);
                part.indices
                    .extend(triangles.iter().flatten().map(|i| base + i));
            }
            // Without normals every triangle is flat.
            None => {
                for t in &triangles {
                    let [a, b, c] = t.map(|i| positions[i as usize]);
                    let normal = unit(cross(sub(b, a), sub(c, a)));
                    part.indices
                        .extend([0, 1, 2].map(|k| part.positions.len() as u32 + k));
                    part.positions.extend([a, b, c]);
                    part.normals.extend([normal; 3]);
                    part.uvs.extend(t.map(|i| uv_of(i as usize)));
                }
            }
        }
    }
}

fn gltf_check(document: &gltf::Document) -> Result<(), String> {
    use gltf::json::validation::{Error, Validate};
    let json = document.as_json();
    let mut wrong = None;
    json.validate(json, gltf::json::Path::new, &mut |path, error| {
        // Extensions have been checked by name already.
        if !matches!(error, Error::Unsupported) && wrong.is_none() {
            wrong = Some(format!("is not a working glTF file: {} {error}", path()));
        }
    });
    wrong.map_or(Ok(()), Err)
}

fn clip_name(clip: &gltf::Animation<'_>) -> String {
    let nameless = || format!("clip{}", clip.index() + 1);
    clip.name().map_or_else(nameless, str::to_string)
}

/// The texture coordinates its pictures use. One set serves them all.
fn texture_set(material: &gltf::Material<'_>) -> u32 {
    let base = material.pbr_metallic_roughness();
    let color = base.base_color_texture().map(|t| {
        let moved = t.texture_transform().and_then(|m| m.tex_coord());
        moved.unwrap_or(t.tex_coord())
    });
    color
        .or_else(|| Some(base.metallic_roughness_texture()?.tex_coord()))
        .or_else(|| Some(material.normal_texture()?.tex_coord()))
        .or_else(|| Some(material.emissive_texture()?.tex_coord()))
        .unwrap_or(0)
}

/// Read data that lies next to the file or is written right into it.
fn fetch(uri: &str, folder: Option<&Path>) -> Result<Vec<u8>, String> {
    use base64::Engine;
    if let Some(data) = uri.strip_prefix("data:") {
        let (_, data) = data
            .split_once(";base64,")
            .ok_or("has data in an unknown form")?;
        return base64::engine::general_purpose::STANDARD
            .decode(data)
            .map_err(|_| "has data that is damaged".into());
    }
    if uri.contains("://") {
        return Err(format!("needs {uri}. Download it, and use the file"));
    }
    let name = decoded(uri);
    let path = folder.unwrap_or(Path::new(".")).join(&name);
    std::fs::read(&path).map_err(|_| format!("needs {name}, which is not beside it"))
}

/// Turn `%20` back into a space, and so on.
fn decoded(uri: &str) -> String {
    let bytes = uri.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let hex = (bytes[i] == b'%').then(|| uri.get(i + 1..i + 3)).flatten();
        match hex.and_then(|h| u8::from_str_radix(h, 16).ok()) {
            Some(byte) => {
                out.push(byte);
                i += 3;
            }
            None => {
                out.push(bytes[i]);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

// ── Looks ─────────────────────────────────────────────────────────────

impl Default for Finish {
    fn default() -> Self {
        Self {
            color: [1.0; 3],
            opacity: 1.0,
            metal: 0.0,
            roughness: 0.6,
            glow: [0.0; 3],
            clear: 0.0,
            bend: 1.5,
            tint: [1.0; 3],
            depth: 1.0,
            coat: 0.0,
            fuzz: 0.0,
            cover: Cover::Full,
            color_map: None,
            rough_map: None,
            relief_map: None,
            relief: 1.0,
            glow_map: None,
        }
    }
}

fn finish(material: &gltf::Material<'_>) -> Finish {
    let base = material.pbr_metallic_roughness();
    let [r, g, b, opacity] = base.base_color_factor().map(f64::from);
    let normal = material.normal_texture();
    let strength = f64::from(material.emissive_strength().unwrap_or(1.0));
    let volume = material.volume();
    let extra = |extension: &str, key: &str| {
        let found = material.extension_value(extension)?.get(key)?;
        // A color counts as its brightest channel.
        let list = found
            .as_array()
            .map(|a| a.iter().filter_map(|v| v.as_f64()));
        list.map_or(found.as_f64(), |list| Some(list.fold(0.0, f64::max)))
    };
    let picture = |texture: gltf::Texture<'_>| texture.source().index();
    let color = [r, g, b];
    Finish {
        color,
        opacity,
        metal: f64::from(base.metallic_factor()),
        roughness: f64::from(base.roughness_factor()),
        glow: material.emissive_factor().map(|c| f64::from(c) * strength),
        clear: material
            .transmission()
            .map_or(0.0, |t| f64::from(t.transmission_factor())),
        bend: f64::from(material.ior().unwrap_or(1.5)),
        tint: volume
            .as_ref()
            .map_or([1.0; 3], |v| v.attenuation_color().map(f64::from)),
        depth: volume.as_ref().map_or(f64::INFINITY, |v| {
            f64::from(v.attenuation_distance()).max(1e-6)
        }),
        coat: extra("KHR_materials_clearcoat", "clearcoatFactor").unwrap_or(0.0),
        fuzz: extra("KHR_materials_sheen", "sheenColorFactor").unwrap_or(0.0),
        cover: match material.alpha_mode() {
            gltf::material::AlphaMode::Opaque => Cover::Full,
            gltf::material::AlphaMode::Mask => {
                Cover::Holes(f64::from(material.alpha_cutoff().unwrap_or(0.5)))
            }
            gltf::material::AlphaMode::Blend => Cover::Sheer,
        },
        color_map: base.base_color_texture().map(|t| picture(t.texture())),
        rough_map: base
            .metallic_roughness_texture()
            .map(|t| picture(t.texture())),
        relief: normal.as_ref().map_or(1.0, |n| f64::from(n.scale())),
        relief_map: normal.map(|n| picture(n.texture())),
        glow_map: material.emissive_texture().map(|t| picture(t.texture())),
    }
}

// ── Motion ────────────────────────────────────────────────────────────

/// Columns, as in the file.
type Matrix = [[f64; 4]; 4];

const IDENTITY: Matrix = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0],
    [0.0, 0.0, 0.0, 1.0],
];

fn times(a: &Matrix, b: &Matrix) -> Matrix {
    b.map(|column| std::array::from_fn(|row| (0..4).map(|k| a[k][row] * column[k]).sum()))
}

fn point(m: &Matrix, p: Vec3) -> Vec3 {
    std::array::from_fn(|i| m[0][i] * p[0] + m[1][i] * p[1] + m[2][i] * p[2] + m[3][i])
}

fn sides(m: &Matrix) -> [Vec3; 3] {
    [0, 1, 2].map(|c| [m[c][0], m[c][1], m[c][2]])
}

fn turned_over(m: &Matrix) -> bool {
    let [x, y, z] = sides(m);
    super::vector::dot(cross(x, y), z) < 0.0
}

/// Turn a normal so that it stays at a right angle to its surface.
fn across(m: &Matrix, n: Vec3) -> Vec3 {
    let [x, y, z] = sides(m);
    let (a, b, c) = (cross(y, z), cross(z, x), cross(x, y));
    let turned = std::array::from_fn(|i| a[i] * n[0] + b[i] * n[1] + c[i] * n[2]);
    let sign = if turned_over(m) { -1.0 } else { 1.0 };
    unit(super::vector::scale(turned, sign))
}

/// Where a node is, compared with the one above it.
struct Pose {
    at: [f32; 3],
    turn: [f32; 4],
    scale: [f32; 3],
    weights: Vec<f32>,
}

impl Pose {
    fn rest(node: &gltf::Node<'_>) -> Self {
        let (at, turn, scale) = node.transform().decomposed();
        let shapes = node.weights().or_else(|| node.mesh()?.weights());
        Self {
            at,
            turn,
            scale,
            weights: shapes.unwrap_or_default().to_vec(),
        }
    }

    fn matrix(&self) -> Matrix {
        let [x, y, z, w] = self.turn.map(f64::from);
        let [sx, sy, sz] = self.scale.map(f64::from);
        let [tx, ty, tz] = self.at.map(f64::from);
        [
            [
                (1.0 - 2.0 * (y * y + z * z)) * sx,
                2.0 * (x * y + z * w) * sx,
                2.0 * (x * z - y * w) * sx,
                0.0,
            ],
            [
                2.0 * (x * y - z * w) * sy,
                (1.0 - 2.0 * (x * x + z * z)) * sy,
                2.0 * (y * z + x * w) * sy,
                0.0,
            ],
            [
                2.0 * (x * z + y * w) * sz,
                2.0 * (y * z - x * w) * sz,
                (1.0 - 2.0 * (x * x + y * y)) * sz,
                0.0,
            ],
            [tx, ty, tz, 1.0],
        ]
    }
}

/// The value of a channel between two of its keys.
fn between(
    times: &[f32],
    values: &[f32],
    now: f32,
    way: Interpolation,
    turns: bool,
) -> Option<Vec<f32>> {
    // A curve has three values for every key: how it arrives, where it is, and
    // how it leaves.
    let each = if way == Interpolation::CubicSpline {
        3
    } else {
        1
    };
    let width = values.len() / (times.len() * each);
    if width == 0 {
        return None;
    }
    let value = |key: usize, which: usize| {
        let start = (key * each + which) * width;
        &values[start..start + width]
    };
    let middle = each / 2;
    let next = times.partition_point(|t| *t <= now);
    if next == 0 {
        return Some(value(0, middle).to_vec());
    }
    if next == times.len() {
        return Some(value(next - 1, middle).to_vec());
    }
    let (a, b) = (value(next - 1, middle), value(next, middle));
    let gap = (times[next] - times[next - 1]).max(1e-9);
    let t = (now - times[next - 1]) / gap;
    let mut out: Vec<f32> = match way {
        Interpolation::Step => return Some(a.to_vec()),
        Interpolation::CubicSpline => {
            let (leave, arrive) = (value(next - 1, 2), value(next, 0));
            let (t2, t3) = (t * t, t * t * t);
            (0..width)
                .map(|i| {
                    (2.0 * t3 - 3.0 * t2 + 1.0) * a[i]
                        + (t3 - 2.0 * t2 + t) * gap * leave[i]
                        + (3.0 * t2 - 2.0 * t3) * b[i]
                        + (t3 - t2) * gap * arrive[i]
                })
                .collect()
        }
        Interpolation::Linear => {
            let along: f32 = a.iter().zip(b).map(|(a, b)| a * b).sum();
            // The same turn can be written in two ways. Take the short one.
            let side = if turns && along < 0.0 { -1.0 } else { 1.0 };
            let angle = along.abs().min(1.0).acos();
            let (from, to) = match turns && angle > 1e-3 {
                true => (
                    ((1.0 - t) * angle).sin() / angle.sin(),
                    (t * angle).sin() / angle.sin(),
                ),
                false => (1.0 - t, t),
            };
            let mixed = a.iter().zip(b).map(|(a, b)| a * from + b * to * side);
            mixed.collect()
        }
    };
    if turns {
        let length = out.iter().map(|v| v * v).sum::<f32>().sqrt().max(1e-9);
        out.iter_mut().for_each(|v| *v /= length);
    }
    Some(out)
}

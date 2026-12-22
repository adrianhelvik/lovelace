//! Runs a world on the graphics card.
//!
//! One world is drawn at a time. What stays the same from frame to frame (the
//! meshes, the sky, the drawings) stays on the card.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use bytemuck::Zeroable;
use resvg::usvg::fontdb;
use strok_core::world::WorldJob;
use wgpu::util::DeviceExt;

use super::mesh::{Mesh, Vertex};
use super::object::Models;
use super::scene::{self, Frame, Layout, PictureRef, Placed, Shape, SkyKey, MODEL, SEES_SOLID};
use super::sky::{self, Sky};
use crate::shader::{gpu, Gpu};
use crate::MediaResolver;

/// How long the card may work before it gets a chance to draw the screen.
const TURN: Duration = Duration::from_millis(120);
const BYTES_PER_PIXEL: u64 = 96;
/// The first look at where the picture is still noisy comes after this many
/// samples, and the next ones each time the number has doubled.
const FIRST_LOOK: u32 = 16;
/// Noise, as a share of the brightness, that nobody can see.
const UNSEEN: f32 = 0.04;

/// Draws an SVG at a size in pixels.
pub type Rasterize<'a> = dyn Fn(&str, u32, u32) -> Result<Vec<u8>, String> + 'a;

/// Draws the drawings of a world.
pub struct Painter<'a> {
    /// Draws an SVG at a size in pixels, as premultiplied RGBA8.
    pub rasterize: &'a Rasterize<'a>,
    /// Finds the photos and videos in them. Two resolvers can have different
    /// files behind the same name.
    pub media: Option<MediaResolver>,
}

/// Everything that decides what a finished picture looks like.
struct Finished {
    job: WorldJob,
    samples: u32,
    size: [u32; 2],
    rgba: Arc<Vec<u8>>,
}

/// Memory for finished pictures. It is enough for the moments of an open
/// shutter at full HD.
const FINISHED_BYTES: usize = 256 << 20;

struct Engine {
    gpu: &'static Gpu,
    trace: wgpu::ComputePipeline,
    layout: wgpu::BindGroupLayout,
    prepare: wgpu::ComputePipeline,
    plan: wgpu::ComputePipeline,
    smooth: wgpu::ComputePipeline,
    develop: wgpu::ComputePipeline,
    kept: Mutex<Kept>,
}

/// Work from earlier frames.
#[derive(Default)]
struct Kept {
    meshes: HashMap<String, Arc<Mesh>>,
    models: Models,
    geometry: Option<Geometry>,
    sky: Option<(SkyKey, f64, Arc<Sky>, wgpu::Buffer)>,
    /// Pictures that were used in the last frame.
    pictures: HashMap<PictureKey, Arc<Drawn>>,
    drawings: Option<Drawings>,
    canvas: Option<Canvas>,
    /// The latest at the end. A room where nothing moves is drawn once.
    finished: Vec<Finished>,
    media: Option<MediaResolver>,
}

struct Geometry {
    keys: Vec<String>,
    corners: wgpu::Buffer,
    indices: wgpu::Buffer,
    /// First index and first vertex of every mesh.
    starts: Vec<(u32, u32)>,
    trees: Vec<wgpu::Blas>,
}

/// The SVG behind a picture, its size, and whether its empty parts are holes.
type PictureKey = (String, u32, u32, bool);

/// A picture in memory.
pub struct Drawn {
    width: u32,
    height: u32,
    texels: Vec<u32>,
    brightness: f64,
    opaque: bool,
}

/// The pictures of one frame. Those from the last frame are used again.
pub struct Pictures {
    now: Vec<(PictureKey, Arc<Drawn>)>,
    before: HashMap<PictureKey, Arc<Drawn>>,
}

impl Pictures {
    /// The place of a picture that is not an SVG, which is made if need be.
    pub fn get(
        &mut self,
        name: &str,
        most: u32,
        make: impl FnOnce() -> Result<Drawn, String>,
    ) -> Result<usize, String> {
        let key = (name.to_string(), most, most, false);
        if let Some(i) = self.now.iter().position(|(k, _)| *k == key) {
            return Ok(i);
        }
        let drawn = match self.before.get(&key) {
            Some(drawn) => Arc::clone(drawn),
            None => Arc::new(make()?),
        };
        self.now.push((key, drawn));
        Ok(self.now.len() - 1)
    }
}

/// All pictures of a world on the card. The lamps' own picture comes first.
struct Drawings {
    keys: Vec<PictureKey>,
    places: Vec<[u32; 4]>,
    brightness: Vec<f64>,
    opaque: Vec<bool>,
    texels: wgpu::Buffer,
}

struct Canvas {
    size: [u32; 2],
    pixels: wgpu::Buffer,
    first: wgpu::Buffer,
    second: wgpu::Buffer,
    page: wgpu::Buffer,
    readback: wgpu::Buffer,
}

pub fn tracer() -> String {
    format!(
        "enable wgpu_ray_query;\n{}\n{}",
        include_str!("trace.wgsl"),
        include_str!("hardware.wgsl")
    )
}

fn engine() -> Result<&'static Engine, String> {
    static ENGINE: OnceLock<Result<Engine, String>> = OnceLock::new();
    ENGINE
        .get_or_init(Engine::new)
        .as_ref()
        .map_err(Clone::clone)
}

/// Whether this machine can draw worlds.
pub fn available() -> bool {
    engine().is_ok()
}

/// Draw a world as straight-alpha RGBA8.
pub fn run(
    job: &WorldJob,
    samples: u32,
    size: [u32; 2],
    fonts: &Arc<fontdb::Database>,
    painter: &Painter<'_>,
) -> Result<Arc<Vec<u8>>, String> {
    let engine = engine()?;
    let kept = || engine.kept.lock().map_err(|e| e.to_string());
    if let Some(rgba) = kept()?.finished(job, samples, size, painter) {
        return Ok(rgba);
    }
    // Drawings can hold worlds of their own, so draw them before this world
    // takes the card.
    let drawings = engine.draw_pictures(job, size, painter)?;
    let kept = &mut *kept()?;
    // Another thread may have drawn the same picture in the meantime.
    if let Some(rgba) = kept.finished(job, samples, size, painter) {
        return Ok(rgba);
    }
    let layout = scene::lay_out(job);
    let rgba = engine.run(kept, job, layout, samples, size, fonts, drawings)?;
    let rgba = Arc::new(rgba);
    if job.pictures.iter().all(|p| lasting(&p.svg)) {
        let room = (FINISHED_BYTES / rgba.len().max(1)).max(1);
        let extra = (kept.finished.len() + 1).saturating_sub(room);
        kept.finished.drain(..extra);
        kept.finished.push(Finished {
            job: job.clone(),
            samples,
            size,
            rgba: Arc::clone(&rgba),
        });
    }
    Ok(rgba)
}

impl Kept {
    /// The picture from an earlier frame, if it looks just the same.
    fn finished(
        &mut self,
        job: &WorldJob,
        samples: u32,
        size: [u32; 2],
        painter: &Painter<'_>,
    ) -> Option<Arc<Vec<u8>>> {
        let same = match (&self.media, &painter.media) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (a, b) => a.is_none() && b.is_none(),
        };
        if !same {
            self.finished.clear();
            self.pictures.clear();
            self.drawings = None;
            self.media.clone_from(&painter.media);
        }
        let known = |f: &&Finished| f.samples == samples && f.size == size && f.job == *job;
        let found = self.finished.iter().find(known)?;
        Some(Arc::clone(&found.rgba))
    }
}

/// Whether a drawing always looks the same. A plain file on disk can change
/// from one frame to the next, while media that a resolver finds is kept there.
fn lasting(svg: &str) -> bool {
    svg.split("href=\"")
        .skip(1)
        .all(|href| ["#", "data:", "strok-"].iter().any(|p| href.starts_with(p)))
}

impl Engine {
    fn new() -> Result<Self, String> {
        let gpu = gpu().map_err(|e| e.replace("shaders need", "a world needs"))?;
        if !gpu.traces {
            return Err("a world needs a graphics card with ray tracing".into());
        }
        let device = &gpu.device;
        let errors = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let module = |label, source: &str| {
            device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some(label),
                source: wgpu::ShaderSource::Wgsl(source.to_string().into()),
            })
        };
        let tracer = module("world light", &tracer());
        let darkroom = module("world picture", include_str!("develop.wgsl"));

        let entry = |binding, ty| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Buffer {
                ty,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let uniform = wgpu::BufferBindingType::Uniform;
        let read = wgpu::BufferBindingType::Storage { read_only: true };
        let write = wgpu::BufferBindingType::Storage { read_only: false };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("world picture"),
            entries: &[
                entry(0, uniform),
                entry(1, uniform),
                entry(2, read),
                entry(3, write),
                entry(4, write),
                entry(5, write),
            ],
        });
        let shared = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("world picture"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = |module, name, layout| {
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(name),
                layout,
                module,
                entry_point: Some(name),
                compilation_options: wgpu::PipelineCompilationOptions {
                    zero_initialize_workgroup_memory: false,
                    ..Default::default()
                },
                cache: None,
            })
        };
        let made = Self {
            gpu,
            trace: pipeline(&tracer, "trace", None),
            prepare: pipeline(&darkroom, "prepare", Some(&shared)),
            plan: pipeline(&darkroom, "plan", Some(&shared)),
            smooth: pipeline(&darkroom, "smooth_out", Some(&shared)),
            develop: pipeline(&darkroom, "develop", Some(&shared)),
            layout,
            kept: Mutex::default(),
        };
        match pollster::block_on(errors.pop()) {
            Some(error) => Err(format!("the world renderer did not compile: {error}")),
            None => Ok(made),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn run(
        &self,
        kept: &mut Kept,
        job: &WorldJob,
        mut layout: Layout,
        total: u32,
        size: [u32; 2],
        fonts: &Arc<fontdb::Database>,
        drawings: Vec<(PictureKey, Arc<Drawn>)>,
    ) -> Result<Vec<u8>, String> {
        let errors = self
            .gpu
            .device
            .push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let sky = self.sky(&mut kept.sky, &layout)?;
        let mut pictures = Pictures {
            now: drawings,
            before: std::mem::take(&mut kept.pictures),
        };
        kept.models.keep_only(job);
        layout.finish(job, &sky, size[0], &mut kept.models, &mut pictures)?;
        let drawings = pictures.now;

        let meshes = meshes(&mut kept.meshes, &layout, fonts)?;
        self.geometry(&mut kept.geometry, &layout, &meshes)?;
        self.canvas(&mut kept.canvas, size);
        self.upload(&mut kept.drawings, &drawings);
        kept.pictures = drawings.into_iter().collect();
        let (Some(geometry), Some(drawings), Some(canvas), Some((_, _, _, sky_buffer))) =
            (&kept.geometry, &kept.drawings, &kept.canvas, &kept.sky)
        else {
            return Err("the world could not be prepared".into());
        };

        // Where everything ended up in memory.
        let mut placed = Vec::new();
        let mut surfaces = Vec::new();
        let mut brightness = Vec::new();
        for (i, item) in layout.items.iter_mut().enumerate() {
            let (first_index, first_vertex) = geometry.starts[i];
            let mut rows = [0.0; 12];
            for row in 0..3 {
                for column in 0..3 {
                    rows[row * 4 + column] = item.turn[column][row] as f32;
                }
                rows[row * 4 + 3] = item.at[row] as f32;
            }
            placed.push(Placed {
                rows,
                first_index,
                first_vertex,
                surface: i as u32,
                first_lamp: 0,
            });
            let mut surface = item.surface;
            let picture = item.picture.map(|p| match p {
                PictureRef::Softbox => 0,
                PictureRef::Drawing(i) => i + 1,
            });
            // Light only passes through a card that has holes in it.
            if item.cut_out && picture.is_some_and(|i| drawings.opaque[i]) {
                item.mask = SEES_SOLID;
            }
            surface.picture = picture.map_or([0; 4], |i| drawings.places[i]);
            for (place, map) in surface.maps.iter_mut().zip(item.maps) {
                if let Some(i) = map {
                    place[..3].copy_from_slice(&drawings.places[i + 1][..3]);
                }
            }
            let glow = match surface.flags & MODEL {
                0 => picture,
                _ => item.maps[2].map(|i| i + 1),
            };
            brightness.push(glow.map_or(1.0, |i| drawings.brightness[i]));
            surfaces.push(surface);
        }
        let mut lamps = layout.lamps(&mut placed, &meshes, &brightness);
        let mut frame = layout.frame(job, size, &sky, &lamps);
        if lamps.is_empty() {
            lamps.push(scene::Lamp::zeroed());
        }

        let device = &self.gpu.device;
        let fixed = |label, bytes: &[u8]| {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some(label),
                contents: bytes,
                usage: wgpu::BufferUsages::STORAGE,
            })
        };
        let things = fixed("things", bytemuck::cast_slice(&placed));
        let surfaces = fixed("surfaces", bytemuck::cast_slice(&surfaces));
        let lamps = fixed("lamps", bytemuck::cast_slice(&lamps));
        let view = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("view"),
            size: size_of::<Frame>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let mut scene = device.create_tlas(&wgpu::CreateTlasDescriptor {
            label: Some("world"),
            max_instances: layout.items.len().max(1) as u32,
            flags: wgpu::AccelerationStructureFlags::PREFER_FAST_TRACE,
            update_mode: wgpu::AccelerationStructureUpdateMode::Build,
        });
        for (i, item) in layout.items.iter().enumerate() {
            scene[i] = Some(wgpu::TlasInstance::new(
                &geometry.trees[i],
                placed[i].rows,
                i as u32,
                item.mask,
                0,
                wgpu::AccelerationStructureInstanceFlags::empty(),
            ));
        }
        let mut encoder = device.create_command_encoder(&Default::default());
        encoder.build_acceleration_structures([], [&scene]);
        encoder.clear_buffer(&canvas.pixels, 0, None);
        encoder.clear_buffer(&canvas.page, 0, None);
        self.gpu.queue.submit([encoder.finish()]);

        let bindings = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("world light"),
            layout: &self.trace.get_bind_group_layout(0),
            entries: &[
                whole(0, &view),
                whole(1, &geometry.corners),
                whole(2, &geometry.indices),
                whole(3, &things),
                whole(4, &surfaces),
                whole(5, &lamps),
                whole(6, &drawings.texels),
                whole(7, sky_buffer),
                whole(8, &canvas.pixels),
                wgpu::BindGroupEntry {
                    binding: 9,
                    resource: scene.as_binding(),
                },
                whole(10, &canvas.page),
            ],
        });

        let groups = size.map(|s| s.div_ceil(8));
        let mut done = 0;
        let mut turn = 4;
        let mut look = FIRST_LOOK;
        while done < total {
            // Looks always come after the same number of samples, so that the
            // picture does not depend on how busy the card is.
            frame.first_sample = done;
            frame.samples = turn.min(total - done).min(look - done);
            self.gpu
                .queue
                .write_buffer(&view, 0, bytemuck::bytes_of(&frame));
            let started = Instant::now();
            self.submit(&self.trace, &bindings, groups)?;
            done += frame.samples;
            let each = started.elapsed().as_secs_f64() / f64::from(frame.samples);
            turn = ((TURN.as_secs_f64() / each.max(1e-6)) as u32).clamp(1, 256);
            if done == look && done < total {
                self.submit(&self.plan, &self.darkroom(&view, canvas, 0, false), groups)?;
                look *= 2;
            }
        }

        let rgba = self.develop(&view, canvas, groups)?;
        if let Some(error) = pollster::block_on(errors.pop()) {
            return Err(format!("the graphics card ran out of memory: {error}"));
        }
        Ok(rgba)
    }
}

fn whole(binding: u32, buffer: &wgpu::Buffer) -> wgpu::BindGroupEntry<'_> {
    wgpu::BindGroupEntry {
        binding,
        resource: buffer.as_entire_binding(),
    }
}

fn meshes(
    kept: &mut HashMap<String, Arc<Mesh>>,
    layout: &Layout,
    fonts: &Arc<fontdb::Database>,
) -> Result<Vec<Arc<Mesh>>, String> {
    // A shape that changes size leaves a mesh behind in every frame.
    if kept.len() > 256 {
        kept.clear();
    }
    let mesh = |shape: &Shape| {
        if let Shape::Part { mesh, .. } = shape {
            return Ok(Arc::clone(mesh));
        }
        let key = shape.key();
        if let Some(mesh) = kept.get(&key) {
            return Ok(Arc::clone(mesh));
        }
        let mesh = shape.build(fonts)?;
        kept.insert(key, Arc::clone(&mesh));
        Ok(mesh)
    };
    layout.items.iter().map(|i| &i.shape).map(mesh).collect()
}

impl Drawn {
    pub fn new(width: u32, height: u32, texels: Vec<u32>) -> Self {
        // A sparse sample is enough to compare lights with each other.
        let every = (texels.len() / 4096).max(1);
        let (mut sum, mut count) = (0.0, 0.0);
        for p in texels.iter().step_by(every) {
            let [r, g, b, _] = p.to_le_bytes().map(|c| (f64::from(c) / 255.0).powf(2.2));
            sum += 0.2126 * r + 0.7152 * g + 0.0722 * b;
            count += 1.0;
        }
        Self {
            width,
            height,
            opaque: texels.iter().all(|p| p >> 24 == 255),
            texels,
            brightness: sum / f64::max(count, 1.0),
        }
    }

    /// From premultiplied RGBA. Without `cut_out` the empty parts get the
    /// average color, since something has to be there on a solid.
    fn from_rgba(width: u32, height: u32, mut rgba: Vec<u8>, cut_out: bool) -> Self {
        let pixels = rgba.as_chunks_mut::<4>().0;
        if !cut_out {
            let mut sum = [0_u64; 4];
            for p in pixels.iter() {
                for (total, c) in sum.iter_mut().zip(p) {
                    *total += u64::from(*c);
                }
            }
            let average = [0, 1, 2].map(|i| (sum[i] * 255 / sum[3].max(1)) as u8);
            for p in pixels.iter_mut().filter(|p| p[3] < 255) {
                let alpha = u32::from(p[3]);
                *p = match alpha {
                    0..8 => [average[0], average[1], average[2], 255],
                    _ => {
                        let [r, g, b, _] = p.map(|c| (u32::from(c) * 255 / alpha).min(255) as u8);
                        [r, g, b, 255]
                    }
                };
            }
        }
        let texels = pixels.iter().map(|p| u32::from_le_bytes(*p)).collect();
        Self::new(width, height, texels)
    }
}

/// The number of pixels a drawing needs to look sharp from where the camera is.
fn picture_size(job: &WorldJob, picture: usize, size: [u32; 2]) -> (u32, u32) {
    use strok_core::world::vector::{add, length, scale, sub};
    use strok_core::world::Form;
    let drawing = &job.pictures[picture];
    let mut most: f64 = 0.0;
    for thing in &job.things {
        if thing.material.picture != Some(picture) {
            continue;
        }
        let (w, h) = match thing.form {
            Form::Card { width, height, .. } => (width, height),
            Form::Extrude { size, .. } => (size[0], size[1]),
            // The drawing is wrapped all the way around.
            Form::Lathe { size, .. }
            | Form::Sphere { size }
            | Form::Cylinder { size, .. }
            | Form::Capsule { size }
            | Form::Torus { size }
            | Form::Cone { size, .. } => (size[0] * 3.2, size[1]),
            Form::Box { size, .. } => (size[0].max(size[2]), size[1]),
            Form::Model { size, .. } => (size[0], size[1]),
        };
        let middle = add(thing.at, scale(thing.turn[1], h / 2.0));
        let away = length(sub(middle, job.lens.eye)) - w.hypot(h) / 2.0;
        let near = away.max(w.max(h) * 0.35);
        let pixels = f64::from(size[0]) / (2.0 * job.lens.half_width * near);
        most = most.max(pixels * w / drawing.width.max(1e-9));
        most = most.max(pixels * h / drawing.height.max(1e-9));
    }
    // Twice the size keeps edges sharp. Steps of a quarter let a moving camera
    // use the same picture for a while.
    let longest = drawing.width.max(drawing.height).max(1e-9);
    let wanted = (most * 2.0 * longest).clamp(64.0, 4096.0);
    let steps = (wanted.log2() * 4.0).ceil() / 4.0;
    let scale = steps.exp2().min(4096.0) / longest;
    let side = |v: f64| (v * scale).round().max(1.0) as u32;
    (side(drawing.width), side(drawing.height))
}

impl Engine {
    /// The pictures of a world. Those from the last frame are used again.
    fn draw_pictures(
        &self,
        job: &WorldJob,
        size: [u32; 2],
        painter: &Painter<'_>,
    ) -> Result<Vec<(PictureKey, Arc<Drawn>)>, String> {
        let mut out = Vec::new();
        for (i, picture) in job.pictures.iter().enumerate() {
            let (w, h) = picture_size(job, i, size);
            let key = (picture.svg.clone(), w, h, picture.cut_out);
            let known = {
                let kept = self.kept.lock().map_err(|e| e.to_string())?;
                kept.pictures.get(&key).filter(|_| lasting(&key.0)).cloned()
            };
            let drawn = match known {
                Some(drawn) => drawn,
                None => {
                    let rgba = (painter.rasterize)(&picture.svg, w, h)?;
                    Arc::new(Drawn::from_rgba(w, h, rgba, picture.cut_out))
                }
            };
            out.push((key, drawn));
        }
        Ok(out)
    }

    fn upload(&self, kept: &mut Option<Drawings>, pictures: &[(PictureKey, Arc<Drawn>)]) {
        let same = |old: &Drawings| old.keys.iter().eq(pictures.iter().map(|(key, _)| key));
        let steady = pictures.iter().all(|(key, _)| lasting(&key.0));
        if steady && kept.as_ref().is_some_and(same) {
            return;
        }
        let (width, height, texels) = scene::softbox();
        let softbox = Drawn::new(width, height, texels);
        let all = || std::iter::once(&softbox).chain(pictures.iter().map(|(_, p)| &**p));
        let mut texels: Vec<u32> = Vec::new();
        let mut places = Vec::new();
        for picture in all() {
            places.push([texels.len() as u32, picture.width, picture.height, 0]);
            texels.extend(&picture.texels);
        }
        let texels = self
            .gpu
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("drawings"),
                contents: bytemuck::cast_slice(&texels),
                usage: wgpu::BufferUsages::STORAGE,
            });
        *kept = Some(Drawings {
            keys: pictures.iter().map(|(key, _)| key.clone()).collect(),
            places,
            brightness: all().map(|p| p.brightness).collect(),
            opaque: all().map(|p| p.opaque).collect(),
            texels,
        });
    }

    fn sky(
        &self,
        kept: &mut Option<(SkyKey, f64, Arc<Sky>, wgpu::Buffer)>,
        layout: &Layout,
    ) -> Result<Arc<Sky>, String> {
        if let Some((key, strength, sky, _)) = kept {
            if *key == layout.sky && *strength == layout.strength {
                return Ok(Arc::clone(sky));
            }
        }
        let sky = match kept.take() {
            Some((key, _, sky, _)) if key == layout.sky => sky,
            _ => Arc::new(layout.sky.build()?),
        };
        let data = sky::upload(&sky, layout.strength);
        let buffer = self
            .gpu
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("sky"),
                contents: bytemuck::cast_slice(&data),
                usage: wgpu::BufferUsages::STORAGE,
            });
        *kept = Some((
            layout.sky.clone(),
            layout.strength,
            Arc::clone(&sky),
            buffer,
        ));
        Ok(sky)
    }

    fn geometry(
        &self,
        kept: &mut Option<Geometry>,
        layout: &Layout,
        meshes: &[Arc<Mesh>],
    ) -> Result<(), String> {
        let keys: Vec<String> = layout.items.iter().map(|i| i.shape.key()).collect();
        if kept.as_ref().is_some_and(|g| g.keys == keys) {
            return Ok(());
        }
        let mut corners: Vec<Vertex> = Vec::new();
        let mut indices: Vec<u32> = Vec::new();
        // Things with the same shape share a mesh.
        let mut first: HashMap<&str, usize> = HashMap::new();
        let mut unique: Vec<(u32, u32, usize)> = Vec::new();
        let mut which = Vec::new();
        for (i, key) in keys.iter().enumerate() {
            which.push(*first.entry(key).or_insert_with(|| {
                unique.push((indices.len() as u32, corners.len() as u32, i));
                corners.extend(&meshes[i].vertices);
                indices.extend(&meshes[i].indices);
                unique.len() - 1
            }));
        }
        let device = &self.gpu.device;
        let usage = wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::BLAS_INPUT;
        let buffer = |label, contents| {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some(label),
                contents,
                usage,
            })
        };
        let corners = buffer("corners", bytemuck::cast_slice(&corners));
        let indices = buffer("indices", bytemuck::cast_slice(&indices));

        let sizes: Vec<_> = unique
            .iter()
            .map(|&(_, _, i)| wgpu::BlasTriangleGeometrySizeDescriptor {
                vertex_format: wgpu::VertexFormat::Float32x3,
                vertex_count: meshes[i].vertices.len() as u32,
                index_format: Some(wgpu::IndexFormat::Uint32),
                index_count: Some(meshes[i].indices.len() as u32),
                flags: wgpu::AccelerationStructureGeometryFlags::OPAQUE,
            })
            .collect();
        let trees: Vec<_> = sizes
            .iter()
            .map(|size| {
                device.create_blas(
                    &wgpu::CreateBlasDescriptor {
                        label: Some("mesh"),
                        flags: wgpu::AccelerationStructureFlags::PREFER_FAST_TRACE,
                        update_mode: wgpu::AccelerationStructureUpdateMode::Build,
                    },
                    wgpu::BlasGeometrySizeDescriptors::Triangles {
                        descriptors: vec![size.clone()],
                    },
                )
            })
            .collect();
        let builds: Vec<_> = trees
            .iter()
            .zip(&sizes)
            .zip(&unique)
            .map(
                |((blas, size), &(first_index, first_vertex, _))| wgpu::BlasBuildEntry {
                    blas,
                    geometry: wgpu::BlasGeometries::TriangleGeometries(vec![
                        wgpu::BlasTriangleGeometry {
                            size,
                            vertex_buffer: &corners,
                            first_vertex,
                            vertex_stride: size_of::<Vertex>() as u64,
                            index_buffer: Some(&indices),
                            first_index: Some(first_index),
                            transform_buffer: None,
                            transform_buffer_offset: None,
                        },
                    ]),
                },
            )
            .collect();
        let mut encoder = device.create_command_encoder(&Default::default());
        encoder.build_acceleration_structures(&builds, []);
        self.gpu.queue.submit([encoder.finish()]);
        // Metal does not know that the tree over all things is made from these,
        // and would build it, and draw from it, before they are done.
        self.wait()?;

        *kept = Some(Geometry {
            starts: which.iter().map(|&u| (unique[u].0, unique[u].1)).collect(),
            trees: which.iter().map(|&u| trees[u].clone()).collect(),
            keys,
            corners,
            indices,
        });
        Ok(())
    }

    fn canvas(&self, kept: &mut Option<Canvas>, size: [u32; 2]) {
        if kept.as_ref().is_some_and(|c| c.size == size) {
            return;
        }
        // Give the old one back first. Two large ones may not fit.
        *kept = None;
        let area = u64::from(size[0]) * u64::from(size[1]);
        let buffer = |label, bytes, usage| {
            self.gpu.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: area * bytes,
                usage,
                mapped_at_creation: false,
            })
        };
        use wgpu::BufferUsages as Use;
        *kept = Some(Canvas {
            size,
            pixels: buffer("light", BYTES_PER_PIXEL, Use::STORAGE | Use::COPY_DST),
            first: buffer("smooth", 16, Use::STORAGE),
            second: buffer("smoother", 16, Use::STORAGE),
            page: buffer("page", 4, Use::STORAGE | Use::COPY_SRC | Use::COPY_DST),
            readback: buffer("page out", 4, Use::COPY_DST | Use::MAP_READ),
        });
    }

    fn wait(&self) -> Result<(), String> {
        self.gpu
            .device
            .poll(wgpu::PollType::wait_indefinitely())
            .map(|_| ())
            .map_err(|e| format!("the graphics card stopped responding: {e}"))
    }

    fn submit(
        &self,
        pipeline: &wgpu::ComputePipeline,
        bindings: &wgpu::BindGroup,
        groups: [u32; 2],
    ) -> Result<(), String> {
        let mut encoder = self.gpu.device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_compute_pass(&Default::default());
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, bindings, &[]);
            pass.dispatch_workgroups(groups[0], groups[1], 1);
        }
        self.gpu.queue.submit([encoder.finish()]);
        self.wait()
    }

    /// What the passes that work on the picture read and write.
    fn darkroom(
        &self,
        view: &wgpu::Buffer,
        canvas: &Canvas,
        width: i32,
        flip: bool,
    ) -> wgpu::BindGroup {
        let device = &self.gpu.device;
        let mut step = [0_u8; 16];
        step[..4].copy_from_slice(&width.to_le_bytes());
        step[4..8].copy_from_slice(&UNSEEN.to_le_bytes());
        let step = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("step"),
            contents: &step,
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let (before, after) = if flip {
            (&canvas.second, &canvas.first)
        } else {
            (&canvas.first, &canvas.second)
        };
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("world picture"),
            layout: &self.layout,
            entries: &[
                whole(0, view),
                whole(1, &step),
                whole(2, &canvas.pixels),
                whole(3, before),
                whole(4, after),
                whole(5, &canvas.page),
            ],
        })
    }

    fn develop(
        &self,
        view: &wgpu::Buffer,
        canvas: &Canvas,
        groups: [u32; 2],
    ) -> Result<Vec<u8>, String> {
        let device = &self.gpu.device;
        let mut encoder = device.create_command_encoder(&Default::default());
        let widths = [1_i32, 2, 4, 8, 16];
        let mut pass = |pipeline: &wgpu::ComputePipeline, width: i32, flip: bool| {
            let bindings = self.darkroom(view, canvas, width, flip);
            let mut pass = encoder.begin_compute_pass(&Default::default());
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, &bindings, &[]);
            pass.dispatch_workgroups(groups[0], groups[1], 1);
        };
        pass(&self.prepare, 0, false);
        let mut flip = false;
        for width in widths {
            pass(&self.smooth, width, flip);
            flip = !flip;
        }
        pass(&self.develop, 0, flip);
        encoder.copy_buffer_to_buffer(&canvas.page, 0, &canvas.readback, 0, None);
        self.gpu.queue.submit([encoder.finish()]);

        let (done, mapped) = std::sync::mpsc::channel();
        canvas
            .readback
            .map_async(wgpu::MapMode::Read, .., move |result| {
                let _ = done.send(result);
            });
        self.wait()?;
        let unreadable = |e: String| format!("the picture of the world could not be read: {e}");
        mapped
            .recv()
            .map_err(|e| unreadable(e.to_string()))?
            .map_err(|e| unreadable(e.to_string()))?;
        let rgba = canvas
            .readback
            .get_mapped_range(..)
            .map_err(|e| unreadable(e.to_string()))?
            .to_vec();
        canvas.readback.unmap();
        Ok(rgba)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use strok_core::world::vector::rotation;
    use strok_core::world::{Backdrop, Form, Lens, Light, Material, Thing};

    fn ball(material: Material) -> WorldJob {
        WorldJob {
            width: 64.0,
            height: 64.0,
            samples: 256,
            bounces: 64,
            noise: 0,
            fades: false,
            lens: Lens {
                eye: [0.0, 0.5, 4.0],
                forward: [0.0, 0.0, -1.0],
                up: [0.0, 1.0, 0.0],
                half_width: 0.2,
                opening: 0.0,
                focus: 4.0,
                exposure: -1.0,
            },
            light: Light::Overcast { strength: 1.0 },
            backdrop: Backdrop::Sky,
            floor: None,
            things: vec![Thing {
                name: "ball".into(),
                form: Form::Sphere { size: [1.0; 3] },
                material,
                turn: rotation([0.0; 3]),
                at: [0.0; 3],
            }],
            middle: [0.0, 0.5, 0.0],
            reach: 0.9,
            room: 4.0,
            pictures: Vec::new(),
        }
    }

    /// The brightness of the ball and of the empty corner, from 0 to 255.
    fn furnace(material: Material) -> (f64, f64) {
        let job = ball(material);
        let mut layout = scene::lay_out(&job);
        layout.sky = SkyKey::Even(1.0);
        let fonts = Arc::new(fontdb::Database::new());
        let engine = engine().unwrap();
        let mut kept = engine.kept.lock().unwrap();
        let samples = job.samples;
        let rgba = engine
            .run(&mut kept, &job, layout, samples, [64, 64], &fonts, vec![])
            .unwrap();
        let mean = |xs: std::ops::Range<usize>, ys: std::ops::Range<usize>| {
            let (mut sum, mut n) = (0.0, 0.0);
            for y in ys {
                for x in xs.clone() {
                    sum += f64::from(rgba[(y * 64 + x) * 4 + 1]);
                    n += 1.0;
                }
            }
            sum / n
        };
        (mean(24..40, 24..40), mean(0..4, 0..4))
    }

    #[test]
    fn white_things_disappear_in_even_light() {
        if engine().is_err() {
            return;
        }
        let white = Material {
            color: [1.0; 3],
            ..Material::default()
        };
        let cases = [
            (
                "chalk",
                Material {
                    roughness: 1.0,
                    bend: 1.0,
                    ..white
                },
                1.0,
            ),
            (
                "mirror",
                Material {
                    roughness: 0.0,
                    metal: 1.0,
                    ..white
                },
                1.0,
            ),
            (
                "rough metal",
                Material {
                    roughness: 0.7,
                    metal: 1.0,
                    ..white
                },
                1.0,
            ),
            (
                "plastic",
                Material {
                    roughness: 0.3,
                    ..white
                },
                1.0,
            ),
            (
                "varnish",
                Material {
                    roughness: 0.6,
                    coat: 1.0,
                    ..white
                },
                1.0,
            ),
            (
                "glass",
                Material {
                    roughness: 0.0,
                    clear: 1.0,
                    ..white
                },
                1.0,
            ),
        ];
        for (name, material, slack) in cases {
            let (ball, sky) = furnace(material);
            assert!(
                (ball - sky).abs() <= slack,
                "{name}: the ball is {ball:.1} against a sky of {sky:.1}"
            );
        }
    }
}

//! Runs a world on the graphics card.
//!
//! One world is drawn at a time. What stays the same from frame to frame (the
//! meshes, the sky, the drawings) stays on the card.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use bytemuck::Zeroable;
use resvg::usvg::fontdb;
use strok_core::world::WorldJob;
use wgpu::util::DeviceExt;

use super::denoise::{Denoiser, Room, PRINT_BYTES};
use super::mesh::{Mesh, Vertex};
use super::object::Models;
use super::record;
use super::scene::{self, Frame, Layout, PictureRef, Placed, Shape, SkyKey, MODEL, SEES_SOLID};
use super::sky::{self, Sky};
use crate::shader::{gpu, Gpu};
use crate::MediaResolver;

/// How long the card may work before it gets a chance to draw the screen.
const TURN: Duration = Duration::from_millis(250);
/// As in `trace.wgsl`. A card takes at most 65535 groups in a row.
const GROUPS_IN_ROW: u32 = 1024;
const BYTES_PER_PIXEL: u64 = 112;
/// The first look at where the picture is still noisy comes after this many
/// samples, and the next ones each time the number has doubled.
const FIRST_LOOK: u32 = 4;
/// How far apart the pixels are that each round of smoothing averages. The first
/// rounds smooth light, and the rest the finished color.
const SMOOTH: [i32; 8] = [1, 2, 4, 8, 16, 1, 2, 4];
const LIGHT_ROUNDS: usize = 5;
/// Noise, as a share of the brightness, that nobody can see.
const UNSEEN: f32 = 0.06;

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

pub(super) struct Engine {
    gpu: &'static Gpu,
    trace_module: wgpu::ShaderModule,
    trace_bind_layout: wgpu::BindGroupLayout,
    trace_pipeline_layout: wgpu::PipelineLayout,
    traces: Mutex<HashMap<(u32, u32), Arc<wgpu::ComputePipeline>>>,
    layout: wgpu::BindGroupLayout,
    prepare: wgpu::ComputePipeline,
    plan: wgpu::ComputePipeline,
    prep_indirect: wgpu::ComputePipeline,
    smooth: wgpu::ComputePipeline,
    color: wgpu::ComputePipeline,
    develop: wgpu::ComputePipeline,
    denoiser: Denoiser,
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
    things: Option<(wgpu::Buffer, u64)>,
    surfaces: Option<(wgpu::Buffer, u64)>,
    lamps: Option<(wgpu::Buffer, u64)>,
    tlas: Option<wgpu::Tlas>,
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
    view: wgpu::Buffer,
    wave_views: wgpu::Buffer,
    wave_cap: usize,
    pixels: wgpu::Buffer,
    _first: wgpu::Buffer,
    _second: wgpu::Buffer,
    page: wgpu::Buffer,
    /// Initial tile-ordered wanted list covering every pixel; blitted into
    /// `wanted` on the GPU at frame start without CPU uploads.
    all_wanted: wgpu::Buffer,
    /// The pixels that need more light.
    wanted: wgpu::Buffer,
    /// Indirect dispatch args `[gx, gy, gz]` written by `prep_indirect`.
    indirect: wgpu::Buffer,
    prints: wgpu::Buffer,
    readback: wgpu::Buffer,
    plan_bg: wgpu::BindGroup,
    develop_bgs: Vec<wgpu::BindGroup>,
    room: Room,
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

/// Take the work from earlier frames. A world that panicked can leave half of
/// its work behind, so the next one starts from nothing.
fn lock(kept: &Mutex<Kept>) -> MutexGuard<'_, Kept> {
    kept.lock().unwrap_or_else(|poisoned| {
        let mut half_done = poisoned.into_inner();
        *half_done = Kept::default();
        kept.clear_poison();
        half_done
    })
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
    if let Some(rgba) = lock(&engine.kept).finished(job, samples, size, painter) {
        return Ok(rgba);
    }
    // Drawings can hold worlds of their own, so draw them before this world
    // takes the card.
    let drawings = engine.draw_pictures(job, size, painter)?;
    let kept = &mut *lock(&engine.kept);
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
    /// Whether the pictures here come from the same files as those of `painter`.
    fn knows_the_media_of(&self, painter: &Painter<'_>) -> bool {
        match (&self.media, &painter.media) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (a, b) => a.is_none() && b.is_none(),
        }
    }

    /// The picture from an earlier frame, if it looks just the same.
    fn finished(
        &mut self,
        job: &WorldJob,
        samples: u32,
        size: [u32; 2],
        painter: &Painter<'_>,
    ) -> Option<Arc<Vec<u8>>> {
        if !self.knows_the_media_of(painter) {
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
        let module_checked = |label, source: &str| {
            device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some(label),
                source: wgpu::ShaderSource::Wgsl(source.to_string().into()),
            })
        };
        let module_unbounded = |label, source: &str| {
            let desc = wgpu::ShaderModuleDescriptor {
                label: Some(label),
                source: wgpu::ShaderSource::Wgsl(source.to_string().into()),
            };
            // Every loop in `develop.wgsl` is a fixed 5x5 stencil (-2..=2).
            let checks = wgpu::ShaderRuntimeChecks {
                force_loop_bounding: false,
                ..wgpu::ShaderRuntimeChecks::checked()
            };
            // SAFETY: every loop in `develop.wgsl` has constant bounds.
            #[allow(unsafe_code)]
            unsafe {
                device.create_shader_module_trusted(desc, checks)
            }
        };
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
                entry(6, read),
                entry(7, write),
                entry(8, write),
            ],
        });
        let shared = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("world picture"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = |module: &wgpu::ShaderModule, name, layout| {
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
        let trace_bind_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("world light"),
            entries: &[
                entry(0, uniform),
                entry(1, read),
                entry(2, read),
                entry(3, read),
                entry(4, read),
                entry(5, read),
                entry(6, read),
                entry(7, read),
                entry(8, write),
                wgpu::BindGroupLayoutEntry {
                    binding: 9,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::AccelerationStructure {
                        vertex_return: false,
                    },
                    count: None,
                },
                entry(10, read),
            ],
        });
        let trace_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("world light"),
                bind_group_layouts: &[Some(&trace_bind_layout)],
                immediate_size: 0,
            });
        // Start compiling the 17 denoiser pipelines in the background immediately
        // while the tracer module and darkroom pipelines compile in parallel.
        let denoiser = Denoiser::new(gpu);
        let (trace_module, dark) = std::thread::scope(|scope| {
            let trace_h = scope.spawn(|| module_checked("world light", &tracer()));
            let dark_h = scope.spawn(|| {
                let darkroom = module_unbounded("world picture", include_str!("develop.wgsl"));
                (
                    pipeline(&darkroom, "prepare", Some(&shared)),
                    pipeline(&darkroom, "plan", Some(&shared)),
                    pipeline(&darkroom, "prep_indirect", Some(&shared)),
                    pipeline(&darkroom, "smooth_out", Some(&shared)),
                    pipeline(&darkroom, "color_in", Some(&shared)),
                    pipeline(&darkroom, "develop", Some(&shared)),
                )
            });
            (trace_h.join(), dark_h.join())
        });
        let trace_module =
            trace_module.map_err(|_| "tracer module thread panicked".to_string())?;
        let (prepare, plan, prep_indirect, smooth, color, develop) =
            dark.map_err(|_| "darkroom pipeline thread panicked".to_string())?;
        let made = Self {
            gpu,
            trace_module,
            trace_bind_layout,
            trace_pipeline_layout,
            traces: Mutex::default(),
            prepare,
            plan,
            prep_indirect,
            smooth,
            color,
            develop,
            denoiser,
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
        layout: Layout,
        total: u32,
        size: [u32; 2],
        fonts: &Arc<fontdb::Database>,
        drawings: Vec<(PictureKey, Arc<Drawn>)>,
    ) -> Result<Vec<u8>, String> {
        let errors = self
            .gpu
            .device
            .push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let recording = record::wanted();
        let mut shot = self.set_up_inner(
            kept,
            job,
            layout,
            size,
            fonts,
            drawings,
            recording.is_some(),
        )?;
        let rgba = if let Some(file) = recording {
            let frame = shot.frame;
            let recorded = record::record(self, &mut shot)?;
            std::fs::write(&file, recorded)
                .map_err(|e| format!("{} could not be written: {e}", file.display()))?;
            self.start_over(&mut shot);
            shot.frame = frame;
            let mut done = 0;
            let mut look = FIRST_LOOK;
            while done < total {
                self.trace(&mut shot, done..look.min(total))?;
                done = look.min(total);
                look *= 2;
                if done < total {
                    self.plan(&mut shot)?;
                }
            }
            self.develop(&shot)?
        } else {
            self.run_single_submit(&mut shot, total)?
        };
        if let Some(error) = pollster::block_on(errors.pop()) {
            return Err(format!("the graphics card ran out of memory: {error}"));
        }
        Ok(rgba)
    }

    /// Execute TLAS build, adaptive GPU-compacted tracing waves, denoising, and
    /// final develop in one GPU pipeline without mid-frame CPU readbacks/stalls.
    fn run_single_submit(&self, shot: &mut Shot<'_>, total: u32) -> Result<Vec<u8>, String> {
        // Build the wave schedule: looks come at `FIRST_LOOK`, `2*FIRST_LOOK`, ...
        // and any single wave > 64 samples is split into <=64-sample chunks so
        // large stills keep the GPU command buffer responsive.
        let mut waves: Vec<(Range<u32>, bool)> = Vec::new();
        let mut done = 0;
        let mut look = FIRST_LOOK;
        while done < total {
            let wave_end = look.min(total);
            let mut cur = done;
            while cur < wave_end {
                let next = (cur + 64).min(wave_end);
                let plan_after = next == wave_end && wave_end < total;
                waves.push((cur..next, plan_after));
                cur = next;
            }
            done = wave_end;
            look *= 2;
        }
        let canvas = shot.canvas;
        let frame_bytes = size_of::<Frame>() as u64;
        // Fallback to multi-submit if an extraordinarily high sample count
        // exceeds the pre-allocated wave_views staging capacity.
        let wave_frames: Vec<Frame> = waves
            .iter()
            .map(|(range, _)| {
                let mut f = shot.frame;
                f.first_sample = range.start;
                f.samples = range.end - range.start;
                f
            })
            .collect();
        let staging_buf;
        let wave_src = if wave_frames.len() <= canvas.wave_cap {
            if !wave_frames.is_empty() {
                self.gpu.queue.write_buffer(
                    &canvas.wave_views,
                    0,
                    bytemuck::cast_slice(&wave_frames),
                );
            }
            &canvas.wave_views
        } else {
            staging_buf = self
                .gpu
                .device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("wave views"),
                    contents: bytemuck::cast_slice(&wave_frames),
                    usage: wgpu::BufferUsages::COPY_SRC,
                });
            &staging_buf
        };

        let device = &self.gpu.device;
        let groups = shot.groups();
        let init_pixels = canvas.size[0] * canvas.size[1];
        let init_groups = init_pixels.div_ceil(64);
        let init_gx = init_groups.min(GROUPS_IN_ROW);
        let init_gy = init_groups.div_ceil(GROUPS_IN_ROW);
        let flush_waves = total > 128 && u64::from(init_pixels) > 1_000_000;

        let mut encoder = device.create_command_encoder(&Default::default());
        encoder.build_acceleration_structures([], [shot.tlas]);
        encoder.clear_buffer(&canvas.pixels, 0, None);
        encoder.clear_buffer(&canvas.page, 0, None);
        encoder.copy_buffer_to_buffer(&canvas.all_wanted, 0, &canvas.wanted, 0, None);

        if waves.is_empty() {
            self.gpu
                .queue
                .write_buffer(&canvas.view, 0, bytemuck::bytes_of(&shot.frame));
            let mut pass = encoder.begin_compute_pass(&Default::default());
            pass.set_pipeline(&shot.trace_pipeline);
            pass.set_bind_group(0, &shot.bindings, &[]);
            pass.dispatch_workgroups(0, 0, 0);
        } else {
            for (idx, &(_, plan_after)) in waves.iter().enumerate() {
                encoder.copy_buffer_to_buffer(
                    wave_src,
                    (idx as u64) * frame_bytes,
                    &canvas.view,
                    0,
                    Some(frame_bytes),
                );
                {
                    let mut pass = encoder.begin_compute_pass(&Default::default());
                    pass.set_pipeline(&shot.trace_pipeline);
                    pass.set_bind_group(0, &shot.bindings, &[]);
                    if idx == 0 {
                        pass.dispatch_workgroups(init_gx, init_gy, 1);
                    } else {
                        pass.dispatch_workgroups_indirect(&canvas.indirect, 0);
                    }
                }
                if plan_after {
                    encoder.clear_buffer(&canvas.wanted, 0, Some(4));
                    {
                        let mut pass = encoder.begin_compute_pass(&Default::default());
                        pass.set_pipeline(&self.plan);
                        pass.set_bind_group(0, &canvas.plan_bg, &[]);
                        pass.dispatch_workgroups(groups[0], groups[1], 1);
                    }
                    {
                        let mut pass = encoder.begin_compute_pass(&Default::default());
                        pass.set_pipeline(&self.prep_indirect);
                        pass.set_bind_group(0, &canvas.plan_bg, &[]);
                        pass.dispatch_workgroups(1, 1, 1);
                    }
                }
                if flush_waves && idx + 1 < waves.len() {
                    self.gpu.queue.submit([encoder.finish()]);
                    encoder = device.create_command_encoder(&Default::default());
                }
            }
        }

        // On cold start, submit the tracing waves immediately so the GPU
        // traces while the background thread finishes compiling the 17
        // denoiser pipelines in parallel.
        if !self.denoiser.is_ready() {
            self.gpu.queue.submit([encoder.finish()]);
            encoder = device.create_command_encoder(&Default::default());
        }

        let seen = [&canvas.view, &canvas.pixels, &canvas.prints];
        self.denoiser
            .look(self.gpu, &mut encoder, &canvas.room, canvas.size, seen);
        self.encode_develop_passes(&mut encoder, canvas, groups);
        encoder.copy_buffer_to_buffer(&canvas.page, 0, &canvas.readback, 0, None);
        self.gpu.queue.submit([encoder.finish()]);
        self.read(&canvas.readback)
    }

    /// Move a world to the graphics card.
    #[cfg_attr(not(test), allow(dead_code))]
    fn set_up<'a>(
        &self,
        kept: &'a mut Kept,
        job: &WorldJob,
        layout: Layout,
        size: [u32; 2],
        fonts: &Arc<fontdb::Database>,
        drawings: Vec<(PictureKey, Arc<Drawn>)>,
    ) -> Result<Shot<'a>, String> {
        self.set_up_inner(kept, job, layout, size, fonts, drawings, true)
    }

    #[allow(clippy::too_many_arguments)]
    fn set_up_inner<'a>(
        &self,
        kept: &'a mut Kept,
        job: &WorldJob,
        mut layout: Layout,
        size: [u32; 2],
        fonts: &Arc<fontdb::Database>,
        drawings: Vec<(PictureKey, Arc<Drawn>)>,
        build_tlas_now: bool,
    ) -> Result<Shot<'a>, String> {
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
        let (Some(geometry), Some(drawings)) = (&kept.geometry, &kept.drawings) else {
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
        if frame.thin != 0 {
            let mut tmin = [f32::INFINITY; 3];
            let mut tmax = [f32::NEG_INFINITY; 3];
            for (i, item) in layout.items.iter().enumerate() {
                if item.mask & scene::SEES_THIN == 0 {
                    continue;
                }
                let r = placed[i].rows;
                for v in &meshes[i].vertices {
                    let p = v.position;
                    let wx = r[0] * p[0] + r[1] * p[1] + r[2] * p[2] + r[3];
                    let wy = r[4] * p[0] + r[5] * p[1] + r[6] * p[2] + r[7];
                    let wz = r[8] * p[0] + r[9] * p[1] + r[10] * p[2] + r[11];
                    tmin[0] = tmin[0].min(wx);
                    tmin[1] = tmin[1].min(wy);
                    tmin[2] = tmin[2].min(wz);
                    tmax[0] = tmax[0].max(wx);
                    tmax[1] = tmax[1].max(wy);
                    tmax[2] = tmax[2].max(wz);
                }
            }
            const PAD: f32 = 1e-3;
            frame.thin_min = [tmin[0] - PAD, tmin[1] - PAD, tmin[2] - PAD, 0.0];
            frame.thin_max = [tmax[0] + PAD, tmax[1] + PAD, tmax[2] + PAD, 0.0];
        }
        if lamps.is_empty() {
            lamps.push(scene::Lamp::zeroed());
        }

        let spec_key = scene::Surface::specialization_key(&frame, &surfaces);
        let trace_pipeline = self.trace_pipeline(spec_key);

        let device = &self.gpu.device;
        let upload_grow = |slot: &mut Option<(wgpu::Buffer, u64)>, label, bytes: &[u8]| {
            let need = (bytes.len() as u64).max(16);
            let realloc = slot.as_ref().is_none_or(|(_, cap)| *cap < need);
            if realloc {
                let cap = need.next_power_of_two();
                let buf = device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some(label),
                    size: cap,
                    usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
                *slot = Some((buf, cap));
            }
            if let Some((buf, _)) = slot.as_ref() {
                self.gpu.queue.write_buffer(buf, 0, bytes);
            }
        };
        upload_grow(&mut kept.things, "things", bytemuck::cast_slice(&placed));
        upload_grow(
            &mut kept.surfaces,
            "surfaces",
            bytemuck::cast_slice(&surfaces),
        );
        upload_grow(&mut kept.lamps, "lamps", bytemuck::cast_slice(&lamps));

        let needed_instances = layout.items.len().max(1) as u32;
        if kept
            .tlas
            .as_ref()
            .is_none_or(|t| t.get().len() < needed_instances as usize)
        {
            kept.tlas = Some(device.create_tlas(&wgpu::CreateTlasDescriptor {
                label: Some("world"),
                max_instances: needed_instances.next_power_of_two(),
                flags: wgpu::AccelerationStructureFlags::PREFER_FAST_TRACE,
                update_mode: wgpu::AccelerationStructureUpdateMode::Build,
            }));
        }
        let (
            Some(geometry),
            Some(drawings),
            Some(canvas),
            Some((_, _, _, sky_buffer)),
            Some((things, _)),
            Some((surfaces, _)),
            Some((lamps, _)),
            Some(scene),
        ) = (
            &kept.geometry,
            &kept.drawings,
            &kept.canvas,
            &kept.sky,
            &kept.things,
            &kept.surfaces,
            &kept.lamps,
            &mut kept.tlas,
        )
        else {
            return Err("the world could not be prepared".into());
        };
        let tlas_len = scene.get().len();
        for i in 0..tlas_len {
            if let Some(item) = layout.items.get(i) {
                scene[i] = Some(wgpu::TlasInstance::new(
                    &geometry.trees[i],
                    placed[i].rows,
                    i as u32,
                    item.mask,
                    0,
                    wgpu::AccelerationStructureInstanceFlags::empty(),
                ));
            } else {
                scene[i] = None;
            }
        }
        let scene: &wgpu::Tlas = scene;
        let bindings = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("world light"),
            layout: &self.trace_bind_layout,
            entries: &[
                whole(0, &canvas.view),
                whole(1, &geometry.corners),
                whole(2, &geometry.indices),
                whole(3, things),
                whole(4, surfaces),
                whole(5, lamps),
                whole(6, &drawings.texels),
                whole(7, sky_buffer),
                whole(8, &canvas.pixels),
                wgpu::BindGroupEntry {
                    binding: 9,
                    resource: scene.as_binding(),
                },
                whole(10, &canvas.wanted),
            ],
        });
        let mut shot = Shot {
            frame,
            wanted: Vec::new(),
            pace: TURN.as_secs_f64() / 4.0 / f64::from(size[0] * size[1]),
            tlas: scene,
            trace_pipeline,
            bindings,
            canvas,
        };
        if build_tlas_now {
            let mut encoder = device.create_command_encoder(&Default::default());
            encoder.build_acceleration_structures([], [shot.tlas]);
            // Building the tree over all things reads the trees of their meshes.
            // wgpu only keeps those in the card's memory for work that builds them
            // or binds the tree over them. Without this pass, macOS may have moved
            // them out since the last frame, and the things would be missing.
            {
                let mut pass = encoder.begin_compute_pass(&Default::default());
                pass.set_pipeline(&shot.trace_pipeline);
                pass.set_bind_group(0, &shot.bindings, &[]);
                pass.dispatch_workgroups(0, 0, 0);
            }
            self.gpu.queue.submit([encoder.finish()]);
            self.start_over(&mut shot);
        }
        Ok(shot)
    }

    fn trace_pipeline(&self, key: (u32, u32)) -> Arc<wgpu::ComputePipeline> {
        if let Ok(cache) = self.traces.lock() {
            if let Some(p) = cache.get(&key) {
                return Arc::clone(p);
            }
        }
        let (features, tex_mask) = key;
        let bit = |n: u32| f64::from(u8::from((features & (1 << n)) != 0));
        let constants = [
            ("HAS_SUN", bit(0)),
            ("HAS_THIN", bit(1)),
            ("HAS_SOFT", bit(2)),
            ("HAS_WEAR", bit(3)),
            ("HAS_COAT", bit(4)),
            ("HAS_FUZZ", bit(5)),
            ("HAS_RELIEF", bit(6)),
            ("HAS_ROUGH_MAP", bit(7)),
            ("HAS_CATCHER", bit(8)),
            ("HAS_GROUND", bit(9)),
            ("HAS_MODEL", bit(10)),
            ("HAS_SKY", bit(11)),
            ("TEX_MASK", f64::from(tex_mask)),
        ];
        let pipeline = Arc::new(
            self.gpu
                .device
                .create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                    label: Some("trace"),
                    layout: Some(&self.trace_pipeline_layout),
                    module: &self.trace_module,
                    entry_point: Some("trace"),
                    compilation_options: wgpu::PipelineCompilationOptions {
                        constants: &constants,
                        zero_initialize_workgroup_memory: false,
                    },
                    cache: None,
                }),
        );
        if let Ok(mut cache) = self.traces.lock() {
            cache.insert(key, Arc::clone(&pipeline));
        }
        pipeline
    }
}

/// A world that lies ready on the graphics card, seen from one place.
pub(super) struct Shot<'a> {
    pub(super) frame: Frame,
    /// The pixels that need more light, as x and y in 16 bits each.
    wanted: Vec<u32>,
    /// How many seconds the card needs for one sample of one pixel.
    pace: f64,
    tlas: &'a wgpu::Tlas,
    trace_pipeline: Arc<wgpu::ComputePipeline>,
    bindings: wgpu::BindGroup,
    canvas: &'a Canvas,
}

impl Shot<'_> {
    pub(super) fn size(&self) -> [u32; 2] {
        self.canvas.size
    }

    fn groups(&self) -> [u32; 2] {
        self.canvas.size.map(|s| s.div_ceil(8))
    }
}

impl Engine {
    /// Add these samples to every pixel that needs more light.
    pub(super) fn trace(&self, shot: &mut Shot<'_>, samples: Range<u32>) -> Result<(), String> {
        let pixels = shot.wanted.len() as u32;
        let groups = pixels.div_ceil(64);
        let groups = [groups.min(GROUPS_IN_ROW), groups.div_ceil(GROUPS_IN_ROW)];
        let mut next = samples.start;
        while next < samples.end && pixels > 0 {
            // As many as the card can take in one go without freezing the screen.
            let turn = TURN.as_secs_f64() / (shot.pace * f64::from(pixels));
            shot.frame.first_sample = next;
            shot.frame.samples = (turn as u32).clamp(1, 256).min(samples.end - next);
            next += shot.frame.samples;
            self.gpu
                .queue
                .write_buffer(&shot.canvas.view, 0, bytemuck::bytes_of(&shot.frame));
            let started = Instant::now();
            self.submit(&shot.trace_pipeline, &shot.bindings, groups)?;
            let paths = f64::from(shot.frame.samples) * f64::from(pixels);
            shot.pace = (started.elapsed().as_secs_f64() / paths).max(1e-12);
        }
        Ok(())
    }

    /// Find the pixels that still need more light.
    fn plan(&self, shot: &mut Shot<'_>) -> Result<(), String> {
        let canvas = shot.canvas;
        let groups = shot.groups();
        let mut encoder = self.gpu.device.create_command_encoder(&Default::default());
        encoder.clear_buffer(&canvas.wanted, 0, Some(4));
        {
            let mut pass = encoder.begin_compute_pass(&Default::default());
            pass.set_pipeline(&self.plan);
            pass.set_bind_group(0, &canvas.plan_bg, &[]);
            pass.dispatch_workgroups(groups[0], groups[1], 1);
        }
        encoder.copy_buffer_to_buffer(&canvas.page, 0, &canvas.readback, 0, None);
        self.gpu.queue.submit([encoder.finish()]);
        let page = self.read(&canvas.readback)?;
        let enough: Vec<u32> = bytemuck::pod_collect_to_vec(&page);
        let row = canvas.size[0] as usize;
        shot.wanted
            .retain(|at| enough[(at >> 16) as usize * row + (at & 0xffff) as usize] == 0);
        self.want(shot);
        Ok(())
    }

    /// Tell the card which pixels to work on.
    fn want(&self, shot: &Shot<'_>) {
        let (queue, buffer) = (&self.gpu.queue, &shot.canvas.wanted);
        queue.write_buffer(buffer, 0, &(shot.wanted.len() as u32).to_le_bytes());
        queue.write_buffer(buffer, 4, bytemuck::cast_slice(&shot.wanted));
    }

    /// Begin with an empty picture, where every pixel needs light.
    pub(super) fn start_over(&self, shot: &mut Shot<'_>) {
        let [width, height] = shot.canvas.size;
        shot.wanted.clear();
        for top in (0..height).step_by(8) {
            for left in (0..width).step_by(8) {
                for y in top..height.min(top + 8) {
                    shot.wanted
                        .extend((left..width.min(left + 8)).map(|x| y << 16 | x));
                }
            }
        }
        self.want(shot);
        let mut encoder = self.gpu.device.create_command_encoder(&Default::default());
        encoder.clear_buffer(&shot.canvas.pixels, 0, None);
        encoder.clear_buffer(&shot.canvas.page, 0, None);
        self.gpu.queue.submit([encoder.finish()]);
    }

    /// Everything that the samples so far have added up to, as `Pixel`s.
    pub(super) fn sums(&self, shot: &Shot<'_>) -> Result<Vec<f32>, String> {
        let pixels = &shot.canvas.pixels;
        let readback = self.gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("light out"),
            size: pixels.size(),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = self.gpu.device.create_command_encoder(&Default::default());
        encoder.copy_buffer_to_buffer(pixels, 0, &readback, 0, None);
        self.gpu.queue.submit([encoder.finish()]);
        Ok(bytemuck::pod_collect_to_vec(&self.read(&readback)?))
    }

    /// Wait for the card, and then read a buffer that it has filled.
    fn read(&self, readback: &wgpu::Buffer) -> Result<Vec<u8>, String> {
        let (done, mapped) = std::sync::mpsc::channel();
        readback.map_async(wgpu::MapMode::Read, .., move |result| {
            let _ = done.send(result);
        });
        self.wait()?;
        let unreadable = |e: String| format!("the picture of the world could not be read: {e}");
        mapped
            .recv()
            .map_err(|e| unreadable(e.to_string()))?
            .map_err(|e| unreadable(e.to_string()))?;
        let bytes = readback
            .get_mapped_range(..)
            .map_err(|e| unreadable(e.to_string()))?
            .to_vec();
        readback.unmap();
        Ok(bytes)
    }
}

pub(super) fn whole(binding: u32, buffer: &wgpu::Buffer) -> wgpu::BindGroupEntry<'_> {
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
                let kept = lock(&self.kept);
                // Another film may have used the card since this one began.
                let usable = lasting(&key.0) && kept.knows_the_media_of(painter);
                kept.pictures.get(&key).filter(|_| usable).cloned()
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
        let device = &self.gpu.device;
        let buffer = |label, bytes, usage| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: area * bytes,
                usage,
                mapped_at_creation: false,
            })
        };
        use wgpu::BufferUsages as Use;
        let view = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("view"),
            size: size_of::<Frame>() as u64,
            usage: Use::UNIFORM | Use::COPY_DST,
            mapped_at_creation: false,
        });
        let wave_cap = 16usize;
        let wave_views = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("wave views"),
            size: (wave_cap * size_of::<Frame>()) as u64,
            usage: Use::COPY_SRC | Use::COPY_DST,
            mapped_at_creation: false,
        });
        let pixels = buffer(
            "light",
            BYTES_PER_PIXEL,
            Use::STORAGE | Use::COPY_DST | Use::COPY_SRC,
        );
        let first = buffer("smooth", 16, Use::STORAGE);
        let second = buffer("smoother", 16, Use::STORAGE);
        let page = buffer("page", 4, Use::STORAGE | Use::COPY_SRC | Use::COPY_DST);
        let prints = buffer("prints", PRINT_BYTES, Use::STORAGE);
        let readback = buffer("page out", 4, Use::COPY_DST | Use::MAP_READ);

        // Pre-populate the initial tile-ordered wanted list on GPU once per size.
        let [w, h] = size;
        let mut init_wanted = Vec::with_capacity(area as usize + 1);
        init_wanted.push(area as u32);
        for top in (0..h).step_by(8) {
            for left in (0..w).step_by(8) {
                for y in top..h.min(top + 8) {
                    init_wanted.extend((left..w.min(left + 8)).map(|x| y << 16 | x));
                }
            }
        }
        let all_wanted = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("all wanted"),
            contents: bytemuck::cast_slice(&init_wanted),
            usage: Use::COPY_SRC,
        });
        let wanted = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("wanted"),
            size: (area + 1) * 4,
            usage: Use::STORAGE | Use::COPY_DST,
            mapped_at_creation: false,
        });
        let indirect = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("trace indirect"),
            size: 12,
            usage: Use::STORAGE | Use::INDIRECT,
            mapped_at_creation: false,
        });

        let make_darkroom_bg = |turn: u32, round: u32, width: i32| {
            let mut step = [0_u8; 16];
            step[..4].copy_from_slice(&width.to_le_bytes());
            step[4..8].copy_from_slice(&UNSEEN.to_le_bytes());
            step[8..12].copy_from_slice(&round.to_le_bytes());
            let step = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("step"),
                contents: &step,
                usage: Use::UNIFORM,
            });
            let (before, after) = match turn {
                0 => (&first, &second),
                _ => (&second, &first),
            };
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("world picture"),
                layout: &self.layout,
                entries: &[
                    whole(0, &view),
                    whole(1, &step),
                    whole(2, &pixels),
                    whole(3, before),
                    whole(4, after),
                    whole(5, &page),
                    whole(6, &prints),
                    whole(7, &wanted),
                    whole(8, &indirect),
                ],
            })
        };
        let plan_bg = make_darkroom_bg(0, 0, 0);
        let develop_bgs: Vec<wgpu::BindGroup> = self
            .develop_schedule()
            .enumerate()
            .map(|(turn, (_, width, round))| make_darkroom_bg((turn as u32) % 2, round, width))
            .collect();
        let room = self.denoiser.room(self.gpu, size, [&view, &pixels, &prints]);

        *kept = Some(Canvas {
            size,
            view,
            wave_views,
            wave_cap,
            pixels,
            _first: first,
            _second: second,
            page,
            all_wanted,
            wanted,
            indirect,
            prints,
            readback,
            plan_bg,
            develop_bgs,
            room,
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

    fn develop_schedule(&self) -> impl Iterator<Item = (&wgpu::ComputePipeline, i32, u32)> {
        let smooth = |widths: Range<usize>| {
            SMOOTH
                .iter()
                .enumerate()
                .skip(widths.start)
                .take(widths.len())
                .map(|(round, width)| (&self.smooth, *width, round as u32))
        };
        std::iter::once((&self.prepare, 0, 0))
            .chain(smooth(0..LIGHT_ROUNDS))
            .chain([(&self.color, 0, 0)])
            .chain(smooth(LIGHT_ROUNDS..SMOOTH.len()))
            .chain([(&self.develop, 0, 0)])
    }

    fn encode_develop_passes(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        canvas: &Canvas,
        groups: [u32; 2],
    ) {
        for ((pipeline, _, _), bindings) in self.develop_schedule().zip(&canvas.develop_bgs) {
            let mut pass = encoder.begin_compute_pass(&Default::default());
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, bindings, &[]);
            pass.dispatch_workgroups(groups[0], groups[1], 1);
        }
    }

    fn develop(&self, shot: &Shot<'_>) -> Result<Vec<u8>, String> {
        let canvas = shot.canvas;
        let groups = shot.groups();
        let device = &self.gpu.device;
        let mut encoder = device.create_command_encoder(&Default::default());
        let seen = [&canvas.view, &canvas.pixels, &canvas.prints];
        self.denoiser
            .look(self.gpu, &mut encoder, &canvas.room, canvas.size, seen);
        self.encode_develop_passes(&mut encoder, canvas, groups);
        encoder.copy_buffer_to_buffer(&canvas.page, 0, &canvas.readback, 0, None);
        self.gpu.queue.submit([encoder.finish()]);

        self.read(&canvas.readback)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use strok_core::world::materials::named;
    use strok_core::world::vector::rotation;
    use strok_core::world::{Backdrop, Form, Lens, Light, Material, Picture, Thing};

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
        let mut kept = lock(&engine.kept);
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
    fn a_world_that_could_not_be_drawn_does_not_stop_the_next_one() {
        let Ok(engine) = engine() else {
            return;
        };
        let broken = std::thread::spawn(|| {
            let _kept = engine.kept.lock();
            panic!("a world that cannot be drawn");
        });
        assert!(broken.join().is_err());

        let rasterize = |_: &str, _: u32, _: u32| Err("there are no drawings".to_string());
        let painter = Painter {
            rasterize: &rasterize,
            media: None,
        };
        let fonts = Arc::new(fontdb::Database::new());
        for _ in 0..2 {
            let drawn = run(&ball(Material::default()), 4, [64, 64], &fonts, &painter);
            assert_eq!(drawn.unwrap().len(), 64 * 64 * 4);
        }
    }

    #[test]
    fn what_was_kept_by_a_world_that_could_not_be_drawn_is_forgotten() {
        let kept = Mutex::new(Kept::default());
        let broken = std::thread::scope(|scope| {
            let half_done = scope.spawn(|| {
                let mut kept = kept.lock().unwrap();
                kept.finished.push(Finished {
                    job: ball(Material::default()),
                    samples: 1,
                    size: [1, 1],
                    rgba: Arc::default(),
                });
                panic!("a world that cannot be drawn");
            });
            half_done.join().is_err()
        });
        assert!(broken && lock(&kept).finished.is_empty());

        // Only once: the work of the next world is kept as usual.
        lock(&kept).finished.push(Finished {
            job: ball(Material::default()),
            samples: 1,
            size: [1, 1],
            rgba: Arc::default(),
        });
        assert_eq!(lock(&kept).finished.len(), 1);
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

    /// How many samples fit in one go depends on how busy the card is. The
    /// picture must not.
    #[test]
    fn a_sample_does_not_know_which_ones_came_before_it() {
        let mut job = ball(named("rubber").unwrap());
        job.lens.half_width = 0.3;
        // Smudges on the rubber and grain in the wood next to it both use noise.
        job.things.push(Thing {
            name: "neighbour".into(),
            material: named("oak").unwrap(),
            at: [0.8, 0.0, 0.6],
            ..job.things[0].clone()
        });
        let engine = engine().unwrap();
        let fonts = Arc::new(fontdb::Database::new());
        let mut kept = lock(&engine.kept);
        let mut shot = engine
            .set_up(
                &mut kept,
                &job,
                scene::lay_out(&job),
                [64, 64],
                &fonts,
                vec![],
            )
            .unwrap();
        // Fast enough to take all 16 in one go.
        shot.pace = 1e-9;
        engine.trace(&mut shot, 0..16).unwrap();
        let together = engine.sums(&shot).unwrap();
        engine.start_over(&mut shot);
        for i in 0..16 {
            engine.trace(&mut shot, i..i + 1).unwrap();
        }
        let alone = engine.sums(&shot).unwrap();
        let far_off = |(a, b): &(&f32, &f32)| (**a - **b).abs() > 1e-3 * a.abs().max(1e-3);
        let differ = together.iter().zip(&alone).filter(far_off).count();
        assert_eq!(differ, 0, "of {} sums", alone.len());
    }

    /// Large pictures are more than the card takes in one row, and their sizes
    /// do not always go up in blocks of 8.
    #[test]
    fn every_pixel_gets_light_until_it_has_enough() {
        let job = ball(named("rubber").unwrap());
        let engine = engine().unwrap();
        let fonts = Arc::new(fontdb::Database::new());
        let mut kept = lock(&engine.kept);
        let size = [330, 251];
        let layout = scene::lay_out(&job);
        let mut shot = engine
            .set_up(&mut kept, &job, layout, size, &fonts, vec![])
            .unwrap();
        engine.trace(&mut shot, 0..2).unwrap();
        shot.wanted.retain(|at| at & 0xffff >= 200);
        engine.want(&shot);
        engine.trace(&mut shot, 2..5).unwrap();
        for (i, sums) in engine.sums(&shot).unwrap().chunks(28).enumerate() {
            let x = i % size[0] as usize;
            let expected = if x < 200 { 2.0 } else { 5.0 };
            assert!(sums[20] == expected, "pixel {x} got {} samples", sums[20]);
        }
    }

    /// macOS moves what has not been used for about a second out of the
    /// card's memory. In a film, that long can pass between two pictures.
    #[test]
    fn things_are_still_there_after_a_pause() {
        if engine().is_err() {
            return;
        }
        let engine = engine().unwrap();
        let job = ball(named("rubber").unwrap());
        let fonts = Arc::new(fontdb::Database::new());
        let mut kept = lock(&engine.kept);
        let mut picture = || {
            let layout = scene::lay_out(&job);
            engine
                .run(&mut kept, &job, layout, 1, [64, 64], &fonts, vec![])
                .unwrap()
        };
        let before = picture();
        for pause in 1..=2 {
            std::thread::sleep(Duration::from_secs(2));
            assert!(picture() == before, "pause {pause} changed the picture");
        }
    }

    /// Two films can be drawn at the same time, and have different files
    /// behind the same name.
    #[test]
    fn a_film_never_gets_the_pictures_of_another() {
        if engine().is_err() {
            return;
        }
        let engine = engine().unwrap();
        let mut job = ball(Material {
            picture: Some(0),
            ..Material::default()
        });
        job.pictures.push(Picture {
            svg: "<svg><image href=\"strok-a-film-of-its-own\"/></svg>".into(),
            width: 1.0,
            height: 1.0,
            cut_out: false,
        });
        let media = || -> Option<MediaResolver> { Some(Arc::new(|_| None)) };
        let (white, black) = (media(), media());
        let draw = |shade: u8, media: &Option<MediaResolver>| {
            let painter = Painter {
                rasterize: &|_, w, h| Ok(vec![shade; (w * h * 4) as usize]),
                media: media.clone(),
            };
            engine.draw_pictures(&job, [64, 64], &painter).unwrap()
        };
        // The black film was the last one to use the card.
        let pictures = draw(0, &black).into_iter().collect();
        {
            let mut kept = lock(&engine.kept);
            kept.media.clone_from(&black);
            kept.pictures = pictures;
        }
        assert_eq!(draw(255, &white)[0].1.texels[0], u32::MAX);
    }
}

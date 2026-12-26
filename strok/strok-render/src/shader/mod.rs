//! Runs `shader` blocks on the GPU.
//!
//! A [`ShaderJob`] is a WGSL body plus evaluated arguments. This module turns
//! the body into a complete WGSL module, checks it, and renders it into
//! straight-alpha RGBA8 pixels. One GPU device is shared by the process, and a
//! compiled program is reused by every frame with the same source.

mod source;

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use strok_core::shader::{ShaderArg, ShaderJob, MAX_PARAMS};

use source::assemble;
pub use source::check;

/// A larger texture is not guaranteed to exist on every GPU. The renderer
/// scales the result up when a drawing asks for more.
const MAX_SIDE: u32 = 8192;

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

/// 48 bytes of built-ins followed by the parameters.
const UNIFORM_BYTES: usize = 48 + MAX_PARAMS * 16;

struct TargetSlot {
    uniform: wgpu::Buffer,
    target: wgpu::Texture,
    view: wgpu::TextureView,
    readback: wgpu::Buffer,
    stride: u32,
    /// Pre-built bind group for shaders without an input picture.
    blank_bindings: wgpu::BindGroup,
}

struct SourceSlot {
    texture: wgpu::Texture,
    view: wgpu::TextureView,
}

#[derive(Default)]
struct DrawPool {
    targets: HashMap<(u32, u32), Vec<TargetSlot>>,
    sources: HashMap<(u32, u32), Vec<SourceSlot>>,
}

pub(crate) struct Gpu {
    pub(crate) device: wgpu::Device,
    pub(crate) queue: wgpu::Queue,
    /// The device can follow rays in hardware.
    pub(crate) traces: bool,
    layout: wgpu::BindGroupLayout,
    pipeline_layout: wgpu::PipelineLayout,
    sampler: wgpu::Sampler,
    /// Bound when a shader has no picture to read.
    blank: wgpu::TextureView,
    programs: Mutex<HashMap<String, Result<Arc<wgpu::RenderPipeline>, String>>>,
    pool: Mutex<DrawPool>,
}

pub(crate) fn gpu() -> Result<&'static Gpu, String> {
    static GPU: OnceLock<Result<Gpu, String>> = OnceLock::new();
    GPU.get_or_init(Gpu::new).as_ref().map_err(Clone::clone)
}

/// Whether this machine has a graphics device that can run shaders.
pub fn available() -> bool {
    gpu().is_ok()
}

/// Pixels in, pixels out: straight-alpha RGBA8, row by row.
pub struct Picture<'a> {
    pub rgba: &'a [u8],
    pub width: u32,
    pub height: u32,
}

/// The largest size within the GPU's limit that keeps the proportions.
pub fn fit_size(width: f64, height: f64) -> (u32, u32) {
    let scale = (f64::from(MAX_SIDE) / width.max(height)).min(1.0);
    let side = |v: f64| (v * scale).round().clamp(1.0, f64::from(MAX_SIDE)) as u32;
    (side(width), side(height))
}

/// Run a shader over its whole area at `width` x `height` pixels. A finish
/// pass passes the current picture, which the body reads through `frame(uv)`.
pub fn run(
    job: &ShaderJob,
    width: u32,
    height: u32,
    picture: Option<Picture<'_>>,
) -> Result<Vec<u8>, String> {
    let program = assemble(job);
    let gpu = gpu()?;
    let pipeline = gpu.program(job, &program)?;
    gpu.draw(
        &pipeline,
        &uniforms(job, width, height),
        width,
        height,
        picture,
    )
}

fn uniforms(job: &ShaderJob, width: u32, height: u32) -> Vec<u8> {
    let mut values: Vec<f32> = Vec::with_capacity(UNIFORM_BYTES / 4);
    values.extend(job.area.map(|v| v as f32));
    values.extend(job.shape.map(|v| v as f32));
    values.extend([
        width as f32,
        height as f32,
        job.time as f32,
        job.samples.max(1) as f32,
    ]);
    for (_, arg) in job.args.iter().take(MAX_PARAMS) {
        values.extend(match arg {
            ShaderArg::Number(n) => [*n as f32, 0.0, 0.0, 0.0],
            ShaderArg::Color(hex) => color(hex),
        });
    }
    values.resize(UNIFORM_BYTES / 4, 0.0);
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

fn color(hex: &str) -> [f32; 4] {
    let channel = |i: usize| {
        hex.get(i..i + 2)
            .and_then(|pair| u8::from_str_radix(pair, 16).ok())
            .map(|v| f32::from(v) / 255.0)
    };
    [
        channel(1).unwrap_or(0.0),
        channel(3).unwrap_or(0.0),
        channel(5).unwrap_or(0.0),
        channel(7).unwrap_or(1.0),
    ]
}

impl Gpu {
    fn new() -> Result<Self, String> {
        let instance = wgpu::Instance::default();
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            ..Default::default()
        }))
        .map_err(|e| format!("shaders need a graphics device, and none was found: {e}"))?;
        // Worlds keep whole scenes in buffers, so ask for all the space there is.
        let limits = adapter.limits();
        let traces = adapter
            .features()
            .contains(wgpu::Features::EXPERIMENTAL_RAY_QUERY | wgpu::Features::SHADER_F16);
        let plain = wgpu::DeviceDescriptor {
            label: Some("strok"),
            required_limits: limits,
            ..Default::default()
        };
        let tracing = wgpu::DeviceDescriptor {
            required_features: wgpu::Features::EXPERIMENTAL_RAY_QUERY | wgpu::Features::SHADER_F16,
            // SAFETY: wgpu asks callers to accept that this interface may still
            // have bugs. The only code that uses it is the fixed shader in
            // `world`, never one that a document brings along.
            #[allow(unsafe_code)]
            experimental_features: unsafe { wgpu::ExperimentalFeatures::enabled() },
            ..plain.clone()
        };
        let open = |d: &wgpu::DeviceDescriptor<'_>| pollster::block_on(adapter.request_device(d));
        let opened = if traces { open(&tracing).ok() } else { None };
        let traces = opened.is_some();
        let (device, queue) = match opened {
            Some(opened) => opened,
            None => {
                open(&plain).map_err(|e| format!("the graphics device could not be opened: {e}"))?
            }
        };

        let entry = |binding, ty| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty,
            count: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("strok shader"),
            entries: &[
                entry(
                    0,
                    wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                ),
                entry(
                    1,
                    wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                ),
                entry(
                    2,
                    wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                ),
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("strok shader"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("strok picture"),
            address_mode_u: wgpu::AddressMode::MirrorRepeat,
            address_mode_v: wgpu::AddressMode::MirrorRepeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let blank = texture(&device, 1, 1, wgpu::TextureUsages::TEXTURE_BINDING)
            .create_view(&Default::default());
        Ok(Self {
            device,
            queue,
            traces,
            layout,
            pipeline_layout,
            sampler,
            blank,
            programs: Mutex::new(HashMap::new()),
            pool: Mutex::new(DrawPool::default()),
        })
    }

    /// Compile once per distinct source. The lock is held while compiling, so
    /// parallel frames wait for the first result instead of repeating it.
    fn program(
        &self,
        job: &ShaderJob,
        program: &source::Program,
    ) -> Result<Arc<wgpu::RenderPipeline>, String> {
        let mut programs = self.programs.lock().map_err(|e| e.to_string())?;
        if let Some(known) = programs.get(&program.wgsl) {
            return known.clone();
        }
        let result = source::validate(job, program).and_then(|()| self.compile(job, program));
        // An editor produces a new source per keystroke. Dropping the cache
        // now and then keeps a long session's memory flat.
        if programs.len() >= 256 {
            programs.clear();
        }
        programs.insert(program.wgsl.clone(), result.clone());
        result
    }

    fn compile(
        &self,
        job: &ShaderJob,
        program: &source::Program,
    ) -> Result<Arc<wgpu::RenderPipeline>, String> {
        let errors = self.device.push_error_scope(wgpu::ErrorFilter::Validation);
        let desc = wgpu::ShaderModuleDescriptor {
            label: Some(&job.name),
            source: wgpu::ShaderSource::Wgsl(program.wgsl.as_str().into()),
        };
        // Skip Naga's 64-bit loop-bounding counter on vetted built-in stdlib
        // shaders whose loops all have small fixed iteration bounds.
        let is_builtin = is_builtin_shader_body(&job.body);
        let module = if is_builtin {
            let checks = wgpu::ShaderRuntimeChecks {
                force_loop_bounding: false,
                ..wgpu::ShaderRuntimeChecks::checked()
            };
            // SAFETY: built-in stdlib shaders are validated by Naga above and
            // contain only finite-iteration loops.
            #[allow(unsafe_code)]
            unsafe {
                self.device.create_shader_module_trusted(desc, checks)
            }
        } else {
            self.device.create_shader_module(desc)
        };
        let pipeline = self
            .device
            .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(&job.name),
                layout: Some(&self.pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some("strok_vertex"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some("strok_fragment"),
                    compilation_options: Default::default(),
                    targets: &[Some(FORMAT.into())],
                }),
                multiview_mask: None,
                cache: None,
            });
        match pollster::block_on(errors.pop()) {
            Some(error) => Err(format!("shader '{}' failed to compile: {error}", job.name)),
            None => Ok(Arc::new(pipeline)),
        }
    }

    fn acquire_target(&self, width: u32, height: u32) -> Result<TargetSlot, String> {
        if let Ok(mut pool) = self.pool.lock() {
            if let Some(slot) = pool.targets.get_mut(&(width, height)).and_then(Vec::pop) {
                return Ok(slot);
            }
        }
        let errors = self.device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let uniform = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("strok input"),
            size: UNIFORM_BYTES as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let target = texture(
            &self.device,
            width,
            height,
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        );
        let view = target.create_view(&Default::default());
        let row = width * 4;
        let stride = row.next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let readback = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("strok pixels"),
            size: u64::from(stride) * u64::from(height),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let blank_bindings = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("strok shader"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&self.blank),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
            ],
        });
        if let Some(error) = pollster::block_on(errors.pop()) {
            return Err(format!("the graphics device ran out of memory: {error}"));
        }
        Ok(TargetSlot {
            uniform,
            target,
            view,
            readback,
            stride,
            blank_bindings,
        })
    }

    fn release_target(&self, width: u32, height: u32, slot: TargetSlot) {
        if let Ok(mut pool) = self.pool.lock() {
            let entry = pool.targets.entry((width, height)).or_default();
            if entry.len() < 16 {
                entry.push(slot);
            }
        }
    }

    fn acquire_source(&self, width: u32, height: u32) -> Result<SourceSlot, String> {
        if let Ok(mut pool) = self.pool.lock() {
            if let Some(slot) = pool.sources.get_mut(&(width, height)).and_then(Vec::pop) {
                return Ok(slot);
            }
        }
        let errors = self.device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let tex = texture(
            &self.device,
            width,
            height,
            wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        );
        let view = tex.create_view(&Default::default());
        if let Some(error) = pollster::block_on(errors.pop()) {
            return Err(format!("the graphics device ran out of memory: {error}"));
        }
        Ok(SourceSlot { texture: tex, view })
    }

    fn release_source(&self, width: u32, height: u32, slot: SourceSlot) {
        if let Ok(mut pool) = self.pool.lock() {
            let entry = pool.sources.entry((width, height)).or_default();
            if entry.len() < 8 {
                entry.push(slot);
            }
        }
    }

    fn draw(
        &self,
        pipeline: &wgpu::RenderPipeline,
        uniforms: &[u8],
        width: u32,
        height: u32,
        picture: Option<Picture<'_>>,
    ) -> Result<Vec<u8>, String> {
        let slot = self.acquire_target(width, height)?;
        self.queue.write_buffer(&slot.uniform, 0, uniforms);

        let mut source_slot = None;
        let custom_bindings = match picture {
            Some(p) => {
                let src = self.acquire_source(p.width, p.height)?;
                self.queue.write_texture(
                    src.texture.as_image_copy(),
                    p.rgba,
                    wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(p.width * 4),
                        rows_per_image: None,
                    },
                    src.texture.size(),
                );
                let bg = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("strok shader"),
                    layout: &self.layout,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: slot.uniform.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: wgpu::BindingResource::TextureView(&src.view),
                        },
                        wgpu::BindGroupEntry {
                            binding: 2,
                            resource: wgpu::BindingResource::Sampler(&self.sampler),
                        },
                    ],
                });
                source_slot = Some((p.width, p.height, src));
                Some(bg)
            }
            None => None,
        };
        let bindings = custom_bindings.as_ref().unwrap_or(&slot.blank_bindings);

        let row = width * 4;
        let stride = slot.stride;
        let mut encoder = self.device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("strok shader"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &slot.view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, bindings, &[]);
            pass.draw(0..3, 0..1);
        }
        encoder.copy_texture_to_buffer(
            slot.target.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &slot.readback,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(stride),
                    rows_per_image: None,
                },
            },
            slot.target.size(),
        );
        self.queue.submit([encoder.finish()]);

        let (done, mapped) = std::sync::mpsc::channel();
        slot.readback.map_async(wgpu::MapMode::Read, .., move |result| {
            let _ = done.send(result);
        });
        let poll_res = self
            .device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|e| format!("the graphics device stopped responding: {e}"));
        let rgba = poll_res.and_then(|_| {
            mapped
                .recv()
                .map_err(|e| e.to_string())?
                .map_err(|e| format!("the shader's pixels could not be read: {e}"))?;
            let bytes = slot
                .readback
                .get_mapped_range(..)
                .map_err(|e| format!("the shader's pixels could not be read: {e}"))?;
            let out = if stride == row {
                bytes[..row as usize * height as usize].to_vec()
            } else {
                let mut out = Vec::with_capacity(row as usize * height as usize);
                for line in bytes.chunks(stride as usize) {
                    out.extend_from_slice(&line[..row as usize]);
                }
                out
            };
            drop(bytes);
            slot.readback.unmap();
            Ok(out)
        });
        if let Some((sw, sh, src)) = source_slot {
            self.release_source(sw, sh, src);
        }
        if rgba.is_ok() {
            self.release_target(width, height, slot);
        }
        rgba
    }
}

fn is_builtin_shader_body(body: &str) -> bool {
    static BUILTINS: OnceLock<std::collections::HashSet<String>> = OnceLock::new();
    let set = BUILTINS.get_or_init(|| {
        let mut out = std::collections::HashSet::new();
        for name in strok_core::stdlib::available_names().split(", ") {
            if let Some(src) = strok_core::stdlib::get(name.trim()) {
                if let Ok(scene) = strok_core::dsl_parse::parse_file(src) {
                    for shader in scene.shaders {
                        out.insert(shader.body);
                    }
                }
            }
        }
        out
    });
    set.contains(body)
}

fn texture(
    device: &wgpu::Device,
    width: u32,
    height: u32,
    usage: wgpu::TextureUsages,
) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: FORMAT,
        usage,
        view_formats: &[],
        texture_binding_view_dimension: None,
    })
}

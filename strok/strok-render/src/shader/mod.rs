//! Runs `shader` blocks on the GPU.
//!
//! A [`ShaderJob`] is a WGSL body plus evaluated arguments. This module turns
//! the body into a complete WGSL module, checks it, and renders it into
//! straight-alpha RGBA8 pixels. One GPU device is shared by the process, and a
//! compiled program is reused by every frame with the same source.

mod source;

use std::collections::HashMap;
use std::sync::{Arc, Condvar, Mutex, OnceLock};

use bytemuck::{Pod, Zeroable};
use strok_core::shader::{FinishJob, FinishStep, ShaderArg, ShaderJob, MAX_PARAMS};

use source::assemble;
pub use source::check;

const FINISH_WGSL: &str = include_str!("finish.wgsl");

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

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct DownParams {
    src_w: u32,
    src_h: u32,
    dst_w: u32,
    dst_h: u32,
    step_sz: u32,
    threshold: f32,
    thresh_lin: f32,
    _pad: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct BlurParams {
    w: u32,
    h: u32,
    reach: u32,
    _pad: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct FinalParams {
    width: u32,
    height: u32,
    flags: u32,
    grain_seed: u32,
    b0_w: u32,
    b0_h: u32,
    b0_step: u32,
    b0_gain: f32,
    b1_w: u32,
    b1_h: u32,
    b1_step: u32,
    b1_gain: f32,
    b2_w: u32,
    b2_h: u32,
    b2_step: u32,
    b2_gain: f32,
    grade_gain: f32,
    grade_contrast: f32,
    grade_saturation: f32,
    vig_amount: f32,
    vig_cx: f32,
    vig_cy: f32,
    vig_inv_corner: f32,
    vig_inner_r2: f32,
    grain_gain: f32,
    grain_size: f32,
    _pad0: u32,
    _pad1: u32,
}

struct FinishPipelines {
    down_layout: wgpu::BindGroupLayout,
    blur_layout: wgpu::BindGroupLayout,
    final_layout: wgpu::BindGroupLayout,
    down_pipe: wgpu::ComputePipeline,
    blur_h_pipe: wgpu::ComputePipeline,
    blur_v_pipe: wgpu::ComputePipeline,
    final_pipe: wgpu::ComputePipeline,
}

struct StackBindGroups {
    down: [wgpu::BindGroup; 3],
    blur_ab: [wgpu::BindGroup; 3],
    blur_ba: [wgpu::BindGroup; 3],
    final_bg: wgpu::BindGroup,
}

struct StackSlot {
    _target: wgpu::Texture,
    view: wgpu::TextureView,
    layer_uniforms: Vec<(wgpu::Buffer, wgpu::BindGroup)>,
    down_u: [wgpu::Buffer; 3],
    blur_u: [wgpu::Buffer; 3],
    final_u: wgpu::Buffer,
    bloom_a: [wgpu::Buffer; 3],
    bloom_b: [wgpu::Buffer; 3],
    bloom_caps: [usize; 3],
    yuv_gpu: wgpu::Buffer,
    yuv_readback: wgpu::Buffer,
    yuv_bytes: u64,
    cached_bgs: Option<StackBindGroups>,
}

#[derive(Default)]
struct DrawPool {
    targets: HashMap<(u32, u32), Vec<TargetSlot>>,
    sources: HashMap<(u32, u32), Vec<SourceSlot>>,
    stacks: HashMap<(u32, u32), Vec<StackSlot>>,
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
    programs_premul: Mutex<HashMap<String, Result<Arc<wgpu::RenderPipeline>, String>>>,
    finish_pipes: OnceLock<FinishPipelines>,
    pool: Mutex<DrawPool>,
    stack_permits: (Mutex<usize>, Condvar),
}

struct StackPermit<'a>(&'a (Mutex<usize>, Condvar));

impl<'a> StackPermit<'a> {
    fn acquire(sem: &'a (Mutex<usize>, Condvar)) -> Self {
        if let Ok(mut guard) = sem.0.lock() {
            while *guard == 0 {
                match sem.1.wait(guard) {
                    Ok(next) => guard = next,
                    Err(e) => {
                        guard = e.into_inner();
                        break;
                    }
                }
            }
            if *guard > 0 {
                *guard -= 1;
            }
        }
        Self(sem)
    }
}

impl Drop for StackPermit<'_> {
    fn drop(&mut self) {
        if let Ok(mut guard) = self.0.0.lock() {
            *guard += 1;
            self.0.1.notify_one();
        }
    }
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

/// Run a stack of full-canvas shaders + optional camera finish (Bloom, Grade,
/// Vignette, Grain) completely on the GPU, reading back only BT.601 YUV420p.
/// Returns `Ok(None)` if the finish chain contains unsupported steps or order,
/// or dimensions are not `width % 8 == 0 && height % 2 == 0`.
pub fn run_stack_finish_yuv420p(
    jobs: &[ShaderJob],
    finish: Option<&FinishJob>,
    width: u32,
    height: u32,
    scale: f64,
) -> Result<Option<Vec<u8>>, String> {
    if jobs.is_empty() || !width.is_multiple_of(8) || !height.is_multiple_of(2) {
        return Ok(None);
    }
    let parsed = match finish {
        Some(f) => match parse_gpu_finish(f, width, height, scale) {
            Some(p) => Some(p),
            None => return Ok(None),
        },
        None => None,
    };
    let gpu = gpu()?;
    let mut pipelines = Vec::with_capacity(jobs.len());
    for job in jobs {
        let program = assemble(job);
        pipelines.push(gpu.program_premul(job, &program)?);
    }
    let yuv = gpu.draw_stack_finish_yuv420p(&pipelines, jobs, parsed.as_ref(), width, height)?;
    Ok(Some(yuv))
}

#[derive(Clone, Copy)]
struct BloomConfig {
    threshold: f32,
    steps_sz: [u32; 3],
    dims: [(u32, u32); 3],
    reaches: [u32; 3],
}

struct ParsedGpuFinish {
    bloom: Option<BloomConfig>,
    final_params: FinalParams,
}

fn srgb_to_linear_f32(v: f32) -> f32 {
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

fn parse_gpu_finish(
    job: &FinishJob,
    width: u32,
    height: u32,
    scale: f64,
) -> Option<ParsedGpuFinish> {
    // Support standard canonical order: optional Bloom -> optional Grade ->
    // optional Vignette -> optional Grain (all non-overlapping, no Shader step).
    let mut stage = 0u8;
    let mut flags = 0u32;
    let mut bloom_cfg = None;
    let mut fp = FinalParams {
        width,
        height,
        flags: 0,
        grain_seed: (job.frame + 1) as u32,
        b0_w: 1,
        b0_h: 1,
        b0_step: 1,
        b0_gain: 0.0,
        b1_w: 1,
        b1_h: 1,
        b1_step: 1,
        b1_gain: 0.0,
        b2_w: 1,
        b2_h: 1,
        b2_step: 1,
        b2_gain: 0.0,
        grade_gain: 1.0,
        grade_contrast: 1.0,
        grade_saturation: 1.0,
        vig_amount: 0.0,
        vig_cx: width as f32 * 0.5,
        vig_cy: height as f32 * 0.5,
        vig_inv_corner: 0.0,
        vig_inner_r2: 0.0,
        grain_gain: 0.0,
        grain_size: 1.0,
        _pad0: 0,
        _pad1: 0,
    };

    for step in &job.steps {
        match step {
            FinishStep::Bloom {
                amount,
                threshold,
                radius,
            } => {
                if stage >= 1 {
                    return None;
                }
                stage = 1;
                let amt = *amount as f32;
                let rad = (*radius * scale) as f32;
                if amt > 0.0 && rad >= 0.5 {
                    let scales = [(0.35_f32, 0.5_f32), (1.0, 0.3), (2.6, 0.2)];
                    let steps_sz = scales.map(|(w, _)| ((rad * w / 6.0) as u32).clamp(1, 64));
                    let dims = steps_sz.map(|s| (width.div_ceil(s), height.div_ceil(s)));
                    let reaches = [0, 1, 2].map(|i| {
                        ((rad * scales[i].0 / steps_sz[i] as f32) * 0.5)
                            .round()
                            .max(1.0) as u32
                    });
                    flags |= 1;
                    fp.b0_w = dims[0].0;
                    fp.b0_h = dims[0].1;
                    fp.b0_step = steps_sz[0];
                    fp.b0_gain = scales[0].1 * amt;
                    fp.b1_w = dims[1].0;
                    fp.b1_h = dims[1].1;
                    fp.b1_step = steps_sz[1];
                    fp.b1_gain = scales[1].1 * amt;
                    fp.b2_w = dims[2].0;
                    fp.b2_h = dims[2].1;
                    fp.b2_step = steps_sz[2];
                    fp.b2_gain = scales[2].1 * amt;
                    bloom_cfg = Some(BloomConfig {
                        threshold: *threshold as f32,
                        steps_sz,
                        dims,
                        reaches,
                    });
                }
            }
            FinishStep::Grade {
                exposure,
                contrast,
                saturation,
            } => {
                if stage >= 2 {
                    return None;
                }
                stage = 2;
                flags |= 2;
                fp.grade_gain = (*exposure as f32).exp2();
                fp.grade_contrast = *contrast as f32;
                fp.grade_saturation = *saturation as f32;
            }
            FinishStep::Vignette { amount } => {
                if stage >= 3 {
                    return None;
                }
                stage = 3;
                let amt = *amount as f32;
                if amt != 0.0 {
                    flags |= 4;
                    let cx = width as f32 * 0.5;
                    let cy = height as f32 * 0.5;
                    let corner = (cx * cx + cy * cy).sqrt();
                    fp.vig_amount = amt;
                    fp.vig_cx = cx;
                    fp.vig_cy = cy;
                    fp.vig_inv_corner = 1.0 / corner;
                    fp.vig_inner_r2 = (0.3 * corner) * (0.3 * corner);
                }
            }
            FinishStep::Grain { amount, size } => {
                if stage >= 4 {
                    return None;
                }
                stage = 4;
                let amt = *amount as f32;
                if amt > 0.0 {
                    flags |= 8;
                    let sz = ((*size * scale) as f32).max(1.0);
                    fp.grain_size = sz;
                    fp.grain_gain = amt * if sz > 1.0 { 3.0 } else { 2.2 };
                }
            }
            FinishStep::Shader(_) => return None,
        }
    }
    fp.flags = flags;
    Some(ParsedGpuFinish {
        bloom: bloom_cfg,
        final_params: fp,
    })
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
            programs_premul: Mutex::new(HashMap::new()),
            finish_pipes: OnceLock::new(),
            pool: Mutex::new(DrawPool::default()),
            stack_permits: (Mutex::new(2), Condvar::new()),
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

    fn program_premul(
        &self,
        job: &ShaderJob,
        program: &source::Program,
    ) -> Result<Arc<wgpu::RenderPipeline>, String> {
        let mut programs = self.programs_premul.lock().map_err(|e| e.to_string())?;
        if let Some(known) = programs.get(&program.wgsl) {
            return known.clone();
        }
        let result = source::validate(job, program).and_then(|()| {
            self.compile_with_blend(
                job,
                program,
                Some(wgpu::BlendState {
                    color: wgpu::BlendComponent {
                        src_factor: wgpu::BlendFactor::SrcAlpha,
                        dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                        operation: wgpu::BlendOperation::Add,
                    },
                    alpha: wgpu::BlendComponent {
                        src_factor: wgpu::BlendFactor::One,
                        dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                        operation: wgpu::BlendOperation::Add,
                    },
                }),
            )
        });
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
        self.compile_with_blend(job, program, None)
    }

    fn compile_with_blend(
        &self,
        job: &ShaderJob,
        program: &source::Program,
        blend: Option<wgpu::BlendState>,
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
                    targets: &[Some(wgpu::ColorTargetState {
                        format: FORMAT,
                        blend,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            });
        match pollster::block_on(errors.pop()) {
            Some(error) => Err(format!("shader '{}' failed to compile: {error}", job.name)),
            None => Ok(Arc::new(pipeline)),
        }
    }

    fn finish_pipelines(&self) -> &FinishPipelines {
        self.finish_pipes.get_or_init(|| {
            let d = &self.device;
            let checks = wgpu::ShaderRuntimeChecks {
                force_loop_bounding: false,
                ..wgpu::ShaderRuntimeChecks::checked()
            };
            let desc = wgpu::ShaderModuleDescriptor {
                label: Some("strok finish"),
                source: wgpu::ShaderSource::Wgsl(FINISH_WGSL.into()),
            };
            // SAFETY: built-in finish.wgsl loops all have finite bounds.
            #[allow(unsafe_code)]
            let module = unsafe { d.create_shader_module_trusted(desc, checks) };

            let buf_entry = |binding, ty| wgpu::BindGroupLayoutEntry {
                binding,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Buffer {
                    ty,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            };
            let tex_entry = |binding| wgpu::BindGroupLayoutEntry {
                binding,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: false },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            };
            let uniform = wgpu::BufferBindingType::Uniform;
            let read = wgpu::BufferBindingType::Storage { read_only: true };
            let write = wgpu::BufferBindingType::Storage { read_only: false };

            let down_layout = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("finish down"),
                entries: &[buf_entry(0, uniform), tex_entry(1), buf_entry(2, write)],
            });
            let blur_layout = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("finish blur"),
                entries: &[buf_entry(0, uniform), buf_entry(1, read), buf_entry(2, write)],
            });
            let final_layout = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("finish final"),
                entries: &[
                    buf_entry(0, uniform),
                    tex_entry(1),
                    buf_entry(2, read),
                    buf_entry(3, read),
                    buf_entry(4, read),
                    buf_entry(5, write),
                ],
            });

            let make_pipe = |label, bgl: &wgpu::BindGroupLayout, entry| {
                let pl = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                    label: Some(label),
                    bind_group_layouts: &[Some(bgl)],
                    immediate_size: 0,
                });
                d.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                    label: Some(label),
                    layout: Some(&pl),
                    module: &module,
                    entry_point: Some(entry),
                    compilation_options: wgpu::PipelineCompilationOptions {
                        zero_initialize_workgroup_memory: false,
                        ..Default::default()
                    },
                    cache: None,
                })
            };
            FinishPipelines {
                down_pipe: make_pipe("bloom_down", &down_layout, "bloom_down"),
                blur_h_pipe: make_pipe("bloom_blur_h", &blur_layout, "bloom_blur_h"),
                blur_v_pipe: make_pipe("bloom_blur_v", &blur_layout, "bloom_blur_v"),
                final_pipe: make_pipe("finish_to_yuv420p", &final_layout, "finish_to_yuv420p"),
                down_layout,
                blur_layout,
                final_layout,
            }
        })
    }

    fn acquire_stack_slot(
        &self,
        width: u32,
        height: u32,
        layers: usize,
        bloom_elems: [usize; 3],
    ) -> StackSlot {
        let mut slot = if let Ok(mut pool) = self.pool.lock() {
            pool.stacks.get_mut(&(width, height)).and_then(Vec::pop)
        } else {
            None
        }
        .unwrap_or_else(|| {
            let target = texture(
                &self.device,
                width,
                height,
                wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            );
            let view = target.create_view(&Default::default());
            let make_u = |size| {
                self.device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("finish u"),
                    size,
                    usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                })
            };
            let make_storage = |elems: usize| {
                self.device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("finish bloom"),
                    size: (elems.max(1) as u64) * 16,
                    usage: wgpu::BufferUsages::STORAGE,
                    mapped_at_creation: false,
                })
            };
            let yuv_bytes = u64::from(width) * u64::from(height) * 3 / 2;
            let yuv_gpu = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("finish yuv"),
                size: yuv_bytes,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
                mapped_at_creation: false,
            });
            let yuv_readback = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("finish yuv readback"),
                size: yuv_bytes,
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            });
            StackSlot {
                _target: target,
                view,
                layer_uniforms: Vec::new(),
                down_u: [
                    make_u(size_of::<DownParams>() as u64),
                    make_u(size_of::<DownParams>() as u64),
                    make_u(size_of::<DownParams>() as u64),
                ],
                blur_u: [
                    make_u(size_of::<BlurParams>() as u64),
                    make_u(size_of::<BlurParams>() as u64),
                    make_u(size_of::<BlurParams>() as u64),
                ],
                final_u: make_u(size_of::<FinalParams>() as u64),
                bloom_a: [
                    make_storage(bloom_elems[0]),
                    make_storage(bloom_elems[1]),
                    make_storage(bloom_elems[2]),
                ],
                bloom_b: [
                    make_storage(bloom_elems[0]),
                    make_storage(bloom_elems[1]),
                    make_storage(bloom_elems[2]),
                ],
                bloom_caps: bloom_elems,
                yuv_gpu,
                yuv_readback,
                yuv_bytes,
                cached_bgs: None,
            }
        });

        while slot.layer_uniforms.len() < layers {
            let uniform = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("strok layer input"),
                size: UNIFORM_BYTES as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            let bg = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("strok layer"),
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
            slot.layer_uniforms.push((uniform, bg));
        }

        let mut resized = false;
        for i in 0..3 {
            if slot.bloom_caps[i] < bloom_elems[i] {
                let make_storage = |elems: usize| {
                    self.device.create_buffer(&wgpu::BufferDescriptor {
                        label: Some("finish bloom"),
                        size: (elems.max(1) as u64) * 16,
                        usage: wgpu::BufferUsages::STORAGE,
                        mapped_at_creation: false,
                    })
                };
                slot.bloom_a[i] = make_storage(bloom_elems[i]);
                slot.bloom_b[i] = make_storage(bloom_elems[i]);
                slot.bloom_caps[i] = bloom_elems[i];
                resized = true;
            }
        }
        if resized {
            slot.cached_bgs = None;
        }
        slot
    }

    fn release_stack_slot(&self, width: u32, height: u32, slot: StackSlot) {
        if let Ok(mut pool) = self.pool.lock() {
            let entry = pool.stacks.entry((width, height)).or_default();
            if entry.len() < 12 {
                entry.push(slot);
            }
        }
    }

    fn draw_stack_finish_yuv420p(
        &self,
        pipelines: &[Arc<wgpu::RenderPipeline>],
        jobs: &[ShaderJob],
        parsed: Option<&ParsedGpuFinish>,
        width: u32,
        height: u32,
    ) -> Result<Vec<u8>, String> {
        let _permit = StackPermit::acquire(&self.stack_permits);
        let pipes = self.finish_pipelines();
        let bloom_elems = match parsed.and_then(|p| p.bloom) {
            Some(b) => [
                (b.dims[0].0 as usize) * (b.dims[0].1 as usize),
                (b.dims[1].0 as usize) * (b.dims[1].1 as usize),
                (b.dims[2].0 as usize) * (b.dims[2].1 as usize),
            ],
            None => [1, 1, 1],
        };
        let mut slot = self.acquire_stack_slot(width, height, jobs.len(), bloom_elems);
        let bgs = slot.cached_bgs.get_or_insert_with(|| {
            let down = std::array::from_fn(|i| {
                self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("bloom down bg"),
                    layout: &pipes.down_layout,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: slot.down_u[i].as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: wgpu::BindingResource::TextureView(&slot.view),
                        },
                        wgpu::BindGroupEntry {
                            binding: 2,
                            resource: slot.bloom_a[i].as_entire_binding(),
                        },
                    ],
                })
            });
            let blur_ab = std::array::from_fn(|i| {
                self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("bloom blur ab"),
                    layout: &pipes.blur_layout,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: slot.blur_u[i].as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: slot.bloom_a[i].as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 2,
                            resource: slot.bloom_b[i].as_entire_binding(),
                        },
                    ],
                })
            });
            let blur_ba = std::array::from_fn(|i| {
                self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("bloom blur ba"),
                    layout: &pipes.blur_layout,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: slot.blur_u[i].as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: slot.bloom_b[i].as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 2,
                            resource: slot.bloom_a[i].as_entire_binding(),
                        },
                    ],
                })
            });
            let final_bg = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("finish final bg"),
                layout: &pipes.final_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: slot.final_u.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(&slot.view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: slot.bloom_a[0].as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: slot.bloom_a[1].as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 4,
                        resource: slot.bloom_a[2].as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 5,
                        resource: slot.yuv_gpu.as_entire_binding(),
                    },
                ],
            });
            StackBindGroups {
                down,
                blur_ab,
                blur_ba,
                final_bg,
            }
        });

        for (i, job) in jobs.iter().enumerate() {
            let u = uniforms(job, width, height);
            self.queue.write_buffer(&slot.layer_uniforms[i].0, 0, &u);
        }

        let default_fp = FinalParams {
            width,
            height,
            flags: 0,
            grain_seed: 1,
            b0_w: 1,
            b0_h: 1,
            b0_step: 1,
            b0_gain: 0.0,
            b1_w: 1,
            b1_h: 1,
            b1_step: 1,
            b1_gain: 0.0,
            b2_w: 1,
            b2_h: 1,
            b2_step: 1,
            b2_gain: 0.0,
            grade_gain: 1.0,
            grade_contrast: 1.0,
            grade_saturation: 1.0,
            vig_amount: 0.0,
            vig_cx: 0.0,
            vig_cy: 0.0,
            vig_inv_corner: 0.0,
            vig_inner_r2: 0.0,
            grain_gain: 0.0,
            grain_size: 1.0,
            _pad0: 0,
            _pad1: 0,
        };
        let fp = parsed.map(|p| &p.final_params).unwrap_or(&default_fp);
        self.queue
            .write_buffer(&slot.final_u, 0, bytemuck::bytes_of(fp));

        if let Some(b) = parsed.and_then(|p| p.bloom) {
            let thresh_lin = srgb_to_linear_f32(b.threshold.clamp(0.0, 1.0));
            for i in 0..3 {
                let dp = DownParams {
                    src_w: width,
                    src_h: height,
                    dst_w: b.dims[i].0,
                    dst_h: b.dims[i].1,
                    step_sz: b.steps_sz[i],
                    threshold: b.threshold,
                    thresh_lin,
                    _pad: 0,
                };
                self.queue
                    .write_buffer(&slot.down_u[i], 0, bytemuck::bytes_of(&dp));
                let bp = BlurParams {
                    w: b.dims[i].0,
                    h: b.dims[i].1,
                    reach: b.reaches[i],
                    _pad: 0,
                };
                self.queue
                    .write_buffer(&slot.blur_u[i], 0, bytemuck::bytes_of(&bp));
            }
        }

        let mut encoder = self.device.create_command_encoder(&Default::default());
        // 1. Render all shader layers back-to-front in premultiplied SourceOver.
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("strok shader stack"),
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
            for (i, pipe) in pipelines.iter().enumerate() {
                pass.set_pipeline(pipe);
                pass.set_bind_group(0, &slot.layer_uniforms[i].1, &[]);
                pass.draw(0..3, 0..1);
            }
        }

        // 2. Bloom downsample + 3x separable box blur across all 3 scales,
        //    batched per barrier stage to maximize Metal GPU occupancy.
        if let Some(b) = parsed.and_then(|p| p.bloom) {
            {
                let mut pass = encoder.begin_compute_pass(&Default::default());
                pass.set_pipeline(&pipes.down_pipe);
                for (i, &(bw, bh)) in b.dims.iter().enumerate() {
                    pass.set_bind_group(0, &bgs.down[i], &[]);
                    pass.dispatch_workgroups(bw.div_ceil(8), bh.div_ceil(8), 1);
                }
            }
            for _ in 0..3 {
                {
                    let mut pass = encoder.begin_compute_pass(&Default::default());
                    pass.set_pipeline(&pipes.blur_h_pipe);
                    for (i, &(_, bh)) in b.dims.iter().enumerate() {
                        pass.set_bind_group(0, &bgs.blur_ab[i], &[]);
                        pass.dispatch_workgroups(bh.div_ceil(64), 1, 1);
                    }
                }
                {
                    let mut pass = encoder.begin_compute_pass(&Default::default());
                    pass.set_pipeline(&pipes.blur_v_pipe);
                    for (i, &(bw, _)) in b.dims.iter().enumerate() {
                        pass.set_bind_group(0, &bgs.blur_ba[i], &[]);
                        pass.dispatch_workgroups(bw.div_ceil(64), 1, 1);
                    }
                }
            }
        }

        // 3. Fused Bloom upsample + Grade + Vignette + Grain + sRGB + BT.601 YUV420p.
        {
            let mut pass = encoder.begin_compute_pass(&Default::default());
            pass.set_pipeline(&pipes.final_pipe);
            pass.set_bind_group(0, &bgs.final_bg, &[]);
            pass.dispatch_workgroups((width / 8).div_ceil(8), (height / 2).div_ceil(8), 1);
        }
        encoder.copy_buffer_to_buffer(&slot.yuv_gpu, 0, &slot.yuv_readback, 0, Some(slot.yuv_bytes));
        self.queue.submit([encoder.finish()]);

        let (done, mapped) = std::sync::mpsc::channel();
        slot.yuv_readback.map_async(wgpu::MapMode::Read, .., move |result| {
            let _ = done.send(result);
        });
        let poll_res = self
            .device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|e| format!("the graphics device stopped responding: {e}"));
        let yuv = poll_res.and_then(|_| {
            mapped
                .recv()
                .map_err(|e| e.to_string())?
                .map_err(|e| format!("the finished frame could not be read: {e}"))?;
            let bytes = slot
                .yuv_readback
                .get_mapped_range(..)
                .map_err(|e| format!("the finished frame could not be read: {e}"))?;
            let out = bytes[..slot.yuv_bytes as usize].to_vec();
            drop(bytes);
            slot.yuv_readback.unmap();
            Ok(out)
        });
        if yuv.is_ok() {
            self.release_stack_slot(width, height, slot);
        }
        yuv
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

#[cfg(test)]
mod finish_wgsl_tests {
    use super::*;

    #[test]
    fn finish_wgsl_validates() {
        let module = naga::front::wgsl::parse_str(FINISH_WGSL)
            .unwrap_or_else(|e| panic!("finish.wgsl parse error:\n{}", e.emit_to_string(FINISH_WGSL)));
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::default(),
        )
        .validate(&module)
        .unwrap_or_else(|e| panic!("finish.wgsl validation error:\n{}", e.emit_to_string(FINISH_WGSL)));
    }
}

//! Finds out which pixels of a noisy picture show the same light, with a small
//! neural network that runs on the graphics card.
//!
//! The weights in `denoise.bin` were trained on pictures of thousands of random
//! rooms that this renderer drew. See `strok/denoiser/README.md`.

use std::sync::{Mutex, OnceLock};

use wgpu::util::DeviceExt;

use super::engine::whole;
use crate::shader::Gpu;

const WEIGHTS: &[u8] = include_bytes!("denoise.bin");
const SHADER: &str = include_str!("denoise.wgsl");

/// Numbers per pixel that go in, and that come out. Always four at a time.
const SEEN: u32 = 5;
const SAID: u32 = 7;
/// The network halves the picture this many times after its first layer.
const HALVES: u32 = 3;
/// A picture is worked on in parts of at most this many pixels each way, so
/// that a large one does not need a large amount of memory.
const PART: u32 = 2048;
/// How far a pixel can see. Parts overlap by this much.
const SIGHT: u32 = 96;

/// Bytes per pixel in the buffer that [`Denoiser::look`] fills.
pub const PRINT_BYTES: u64 = 4 * SAID as u64;

/// What one layer does. Widths count groups of four numbers.
#[derive(Clone, Copy)]
enum Layer {
    /// Read the picture, four pixels at a time.
    Look,
    /// Mix every place with its eight neighbours.
    Mix { from: Place, to: Place },
    /// The same, from a coarser layer and from one of the same size next to it.
    Join {
        from: Place,
        beside: Place,
        to: Place,
    },
    /// Halve the size, and keep the largest numbers.
    Halve { from: Place, to: Place },
    /// Write what was found out about every pixel.
    Tell { from: Place },
}

/// A picture between two layers: how often it is halved, and its width.
#[derive(Clone, Copy, PartialEq)]
struct Place {
    slot: usize,
    halved: u32,
    width: u32,
}

const fn place(slot: usize, halved: u32, width: u32) -> Place {
    Place {
        slot,
        halved,
        width,
    }
}

const IN: Place = place(0, 0, 4 * SEEN);
const A0: Place = place(1, 0, 8);
const A1: Place = place(2, 0, 8);
const B0: Place = place(3, 1, 8);
const B1: Place = place(4, 1, 12);
const C0: Place = place(5, 2, 12);
const C1: Place = place(6, 2, 16);
const D0: Place = place(7, 3, 16);
const D1: Place = place(8, 3, 20);
const D2: Place = place(9, 3, 20);
const C2: Place = place(10, 2, 16);
const C3: Place = place(11, 2, 16);
const B2: Place = place(12, 1, 12);
const B3: Place = place(13, 1, 12);
// The largest ones reuse the memory of those that are done with.
const A2: Place = place(1, 0, 8);
const A3: Place = place(0, 0, 8);
const SLOTS: usize = 14;

/// The network. `Net` in `strok/denoiser/train.py` has the same layers.
const LAYERS: [Layer; 16] = [
    Layer::Look,
    Layer::Mix { from: IN, to: A0 },
    Layer::Mix { from: A0, to: A1 },
    Layer::Halve { from: A1, to: B0 },
    Layer::Mix { from: B0, to: B1 },
    Layer::Halve { from: B1, to: C0 },
    Layer::Mix { from: C0, to: C1 },
    Layer::Halve { from: C1, to: D0 },
    Layer::Mix { from: D0, to: D1 },
    Layer::Mix { from: D1, to: D2 },
    Layer::Join {
        from: D2,
        beside: C1,
        to: C2,
    },
    Layer::Mix { from: C2, to: C3 },
    Layer::Join {
        from: C3,
        beside: B1,
        to: B2,
    },
    Layer::Mix { from: B2, to: B3 },
    Layer::Join {
        from: B3,
        beside: A1,
        to: A2,
    },
    Layer::Mix { from: A2, to: A3 },
];
const LAST: Layer = Layer::Tell { from: A3 };

impl Layer {
    /// The place that is written, if it is one between two layers.
    fn to(self) -> Option<Place> {
        match self {
            Self::Look => Some(IN),
            Self::Mix { to, .. } | Self::Join { to, .. } | Self::Halve { to, .. } => Some(to),
            Self::Tell { .. } => None,
        }
    }

    fn from(self) -> Option<Place> {
        match self {
            Self::Look => None,
            Self::Mix { from, .. }
            | Self::Join { from, .. }
            | Self::Halve { from, .. }
            | Self::Tell { from } => Some(from),
        }
    }

    fn beside(self) -> Option<Place> {
        match self {
            Self::Join { beside, .. } => Some(beside),
            _ => None,
        }
    }

    /// Sixteen numbers each. One for the bias of every group that comes out.
    fn weights(self) -> u32 {
        let from = self.from().map_or(0, |p| p.width) + self.beside().map_or(0, |p| p.width);
        match self {
            Self::Mix { to, .. } | Self::Join { to, .. } => to.width * (9 * from + 1),
            Self::Tell { .. } => 4 * SAID * (from + 1),
            Self::Look | Self::Halve { .. } => 0,
        }
    }

    /// The shader of this layer. Its weights begin at `first`.
    fn shader(self, first: u32) -> String {
        let from = self.from().map_or(0, |p| p.width);
        let body = match self {
            Self::Look => LOOK.to_string(),
            Self::Halve { .. } => format!("const FROM = {from}u;\n{HALVE}"),
            Self::Tell { .. } => format!(
                "const FROM = {from}u;\nconst FIRST = {first}u;\nconst SAID = {SAID}u;\n{TELL}"
            ),
            Self::Mix { to, .. } | Self::Join { to, .. } => {
                let next = self.beside().map_or(0, |p| p.width);
                // The coarser layer has half the size.
                let coarser = u32::from(next > 0);
                format!(
                    "const FROM = {from}u;\nconst BESIDE = {next}u;\nconst TO = {}u;\n\
                     const FIRST = {first}u;\nconst COARSER = {coarser}u;\n{MIX}",
                    to.width
                )
            }
        };
        format!("enable f16;\nalias num = f16;\nconst SEEN = {SEEN}u;\n{SHADER}\n{body}")
    }
}

const LOOK: &str = "
@compute @workgroup_size(8, 8)
fn layer(@builtin(global_invocation_id) id: vec3u) {
  let at = vec2i(id.xy);
  if (any(at >= part.grid)) { return; }
  let corner = part.from_ + at * 2;
  let a = look(corner);
  let b = look(corner + vec2i(1, 0));
  let c = look(corner + vec2i(0, 1));
  let d = look(corner + vec2i(1, 1));
  let to = u32(at.y * part.grid.x + at.x) * 4u * SEEN;
  for (var i = 0u; i < SEEN; i++) {
    for (var k = 0u; k < 4u; k++) {
      found[to + i * 4u + k] = vec4<num>(vec4f(a[i][k], b[i][k], c[i][k], d[i][k]));
    }
  }
}
";

const HALVE: &str = "
@compute @workgroup_size(8, 8)
fn layer(@builtin(global_invocation_id) id: vec3u) {
  let at = vec2i(id.xy);
  if (any(at >= part.grid)) { return; }
  let wide = u32(part.grid.x) * 2u;
  let a = (id.y * 2u * wide + id.x * 2u) * FROM;
  let b = a + wide * FROM;
  let to = u32(at.y * part.grid.x + at.x) * FROM;
  for (var i = 0u; i < FROM; i++) {
    found[to + i] = max(max(below[a + i], below[a + FROM + i]), max(below[b + i], below[b + FROM + i]));
  }
}
";

const MIX: &str = "
@compute @workgroup_size(8, 8)
fn layer(@builtin(global_invocation_id) id: vec3u) {
  let at = vec2i(id.xy);
  if (any(at >= part.grid)) { return; }
  var sum: array<vec4<num>, TO>;
  var w = FIRST;
  for (var o = 0u; o < TO; o++) { sum[o] = weights[w + o][0]; }
  w += TO;
  for (var y = -1; y <= 1; y++) {
    for (var x = -1; x <= 1; x++) {
      let q = at + vec2i(x, y);
      if (any(q < vec2i(0)) || any(q >= part.grid)) { w += (FROM + BESIDE) * TO; continue; }
      let c = vec2u(q) >> vec2u(COARSER);
      let from_ = (c.y * (u32(part.grid.x) >> COARSER) + c.x) * FROM;
      for (var i = 0u; i < FROM; i++) {
        let v = below[from_ + i];
        for (var o = 0u; o < TO; o++) { sum[o] += weights[w + o] * v; }
        w += TO;
      }
      let next = u32(q.y * part.grid.x + q.x) * BESIDE;
      for (var i = 0u; i < BESIDE; i++) {
        let v = beside[next + i];
        for (var o = 0u; o < TO; o++) { sum[o] += weights[w + o] * v; }
        w += TO;
      }
    }
  }
  let to = u32(at.y * part.grid.x + at.x) * TO;
  for (var o = 0u; o < TO; o++) { found[to + o] = max(sum[o], vec4<num>()); }
}
";

const TELL: &str = "
@compute @workgroup_size(8, 8)
fn layer(@builtin(global_invocation_id) id: vec3u) {
  let at = vec2i(id.xy);
  if (any(at >= part.grid)) { return; }
  let from_ = u32(at.y * part.grid.x + at.x) * FROM;
  var sum: array<vec4f, 4u * SAID>;
  for (var o = 0u; o < 4u * SAID; o++) {
    var s = weights[FIRST + o][0];
    for (var i = 0u; i < FROM; i++) {
      s += weights[FIRST + 4u * SAID * (1u + i) + o] * below[from_ + i];
    }
    sum[o] = vec4f(s);
  }
  for (var k = 0; k < 4; k++) {
    let pixel = part.from_ + at * 2 + vec2i(k & 1, k >> 1u);
    if (any(pixel < part.keep_from) || any(pixel >= part.keep_to)) { continue; }
    let to = (u32(pixel.y) * view.size.x + u32(pixel.x)) * SAID;
    for (var i = 0u; i < SAID; i++) {
      let v = vec4f(sum[i * 4u][k], sum[i * 4u + 1u][k], sum[i * 4u + 2u][k], sum[i * 4u + 3u][k]);
      // Three groups of likeness, and four of strengths between -8 and 8.
      prints[to + i] = pack4x8snorm(select(v / 8.0, tanh(v), i < 3u));
    }
  }
}
";

pub struct Denoiser {
    layout: wgpu::BindGroupLayout,
    layers_meta: Vec<Layer>,
    pipelines: OnceLock<Vec<wgpu::ComputePipeline>>,
    builder: Mutex<Option<std::thread::JoinHandle<Vec<wgpu::ComputePipeline>>>>,
    weights: wgpu::Buffer,
}

/// Memory for the pictures between the layers, and one that no layer reads.
pub struct Room {
    grid: [u32; 2],
    slots: Vec<wgpu::Buffer>,
    spare: [wgpu::Buffer; 2],
    /// Pre-built per-layer bind groups & dispatch counts for single-part frames (`<= PART`).
    cached: Option<Vec<(wgpu::BindGroup, [u32; 2])>>,
}

/// `Part` in the shader.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Part {
    from: [i32; 2],
    grid: [i32; 2],
    keep_from: [i32; 2],
    keep_to: [i32; 2],
}

/// Where a picture of `length` pixels is cut: the first pixel that is looked at,
/// and the pixels that are kept.
fn cuts(length: u32) -> Vec<(u32, std::ops::Range<u32>)> {
    if length <= PART {
        return vec![(0, 0..length)];
    }
    let step = PART - 2 * SIGHT;
    let count = (length - 2 * SIGHT).div_ceil(step);
    (0..count)
        .map(|i| {
            let from = i * step;
            let first = if i == 0 { 0 } else { from + SIGHT };
            let last = if i + 1 == count {
                length
            } else {
                from + step + SIGHT
            };
            (from, first..last)
        })
        .collect()
}

/// Half the pixels of a part, in steps that the network can halve again.
fn grid_of(length: u32) -> u32 {
    let step = 2 << HALVES;
    length.min(PART).div_ceil(step) * step / 2
}

impl Denoiser {
    pub fn new(gpu: &'static Gpu) -> Self {
        let device = &gpu.device;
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
        let kinds = [uniform, uniform, read, read, read, read, write, write];
        let entries: Vec<_> = (0..).zip(kinds).map(|(i, ty)| entry(i, ty)).collect();
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("denoiser"),
            entries: &entries,
        });
        let shared = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("denoiser"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let mut first = 0;
        let mut layers_meta = Vec::new();
        let mut sources = Vec::new();
        for layer in LAYERS.into_iter().chain([LAST]) {
            layers_meta.push(layer);
            sources.push(layer.shader(first));
            first += layer.weights();
        }
        // Compile all 17 denoiser layer shaders/pipelines asynchronously across
        // CPU cores so cold-start ray tracing starts immediately while they compile.
        let handle = std::thread::spawn(move || {
            let device = &gpu.device;
            std::thread::scope(|scope| {
                let shared_ref = &shared;
                let handles: Vec<_> = sources
                    .iter()
                    .map(|source| {
                        scope.spawn(move || {
                            let source = wgpu::ShaderModuleDescriptor {
                                label: Some("denoiser"),
                                source: wgpu::ShaderSource::Wgsl(source.as_str().into()),
                            };
                            let checks = wgpu::ShaderRuntimeChecks {
                                force_loop_bounding: false,
                                ..wgpu::ShaderRuntimeChecks::checked()
                            };
                            // SAFETY: every loop in these shaders counts up to a constant.
                            #[allow(unsafe_code)]
                            let module =
                                unsafe { device.create_shader_module_trusted(source, checks) };
                            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                                label: Some("denoiser"),
                                layout: Some(shared_ref),
                                module: &module,
                                entry_point: Some("layer"),
                                compilation_options: wgpu::PipelineCompilationOptions {
                                    zero_initialize_workgroup_memory: false,
                                    ..Default::default()
                                },
                                cache: None,
                            })
                        })
                    })
                    .collect();
                handles.into_iter().filter_map(|h| h.join().ok()).collect()
            })
        });
        let weights = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("denoiser weights"),
            contents: WEIGHTS,
            usage: wgpu::BufferUsages::STORAGE,
        });
        Self {
            layout,
            layers_meta,
            pipelines: OnceLock::new(),
            builder: Mutex::new(Some(handle)),
            weights,
        }
    }

    /// True once all 17 denoiser pipelines have finished compiling.
    pub fn is_ready(&self) -> bool {
        if self.pipelines.get().is_some() {
            return true;
        }
        self.builder
            .lock()
            .ok()
            .and_then(|g| g.as_ref().map(std::thread::JoinHandle::is_finished))
            .unwrap_or(true)
    }

    fn pipelines(&self) -> &[wgpu::ComputePipeline] {
        self.pipelines.get_or_init(|| {
            let handle = self.builder.lock().ok().and_then(|mut g| g.take());
            handle.and_then(|h| h.join().ok()).unwrap_or_default()
        })
    }

    /// Memory for pictures of this size, with cached per-layer bind groups when
    /// the frame fits in a single part (`<= PART`).
    pub fn room(
        &self,
        gpu: &Gpu,
        size: [u32; 2],
        [view, pixels, prints]: [&wgpu::Buffer; 3],
    ) -> Room {
        let grid = size.map(grid_of);
        let buffer = |bytes: u64| {
            gpu.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("between layers"),
                size: bytes,
                usage: wgpu::BufferUsages::STORAGE,
                mapped_at_creation: false,
            })
        };
        let mut needed = [0_u64; SLOTS];
        for place in LAYERS.into_iter().filter_map(Layer::to) {
            let area = u64::from(grid[0] >> place.halved) * u64::from(grid[1] >> place.halved);
            let bytes = area * u64::from(place.width) * 8;
            needed[place.slot] = needed[place.slot].max(bytes);
        }
        let slots: Vec<wgpu::Buffer> = needed.map(buffer).into();
        let spare = [buffer(16), buffer(16)];
        let cached = if size[0] <= PART && size[1] <= PART {
            let part_uniforms: Vec<wgpu::Buffer> = (0..=HALVES)
                .map(|halved| {
                    let part = Part {
                        from: [0, 0],
                        grid: grid.map(|g| (g >> halved) as i32),
                        keep_from: [0, 0],
                        keep_to: [size[0] as i32, size[1] as i32],
                    };
                    gpu.device
                        .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                            label: Some("part"),
                            contents: bytemuck::bytes_of(&part),
                            usage: wgpu::BufferUsages::UNIFORM,
                        })
                })
                .collect();
            let slot = |place: Option<Place>, s: usize| match place {
                Some(place) => &slots[place.slot],
                None => &spare[s],
            };
            let list = self
                .layers_meta
                .iter()
                .map(|layer| {
                    let halved = layer.to().map_or(0, |p| p.halved);
                    let bindings = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
                        label: Some("denoiser"),
                        layout: &self.layout,
                        entries: &[
                            whole(0, view),
                            whole(1, &part_uniforms[halved as usize]),
                            whole(2, pixels),
                            whole(3, &self.weights),
                            whole(4, slot(layer.from(), 0)),
                            whole(5, slot(layer.beside(), 0)),
                            whole(6, slot(layer.to(), 1)),
                            whole(7, prints),
                        ],
                    });
                    let groups = grid.map(|g| (g >> halved).div_ceil(8));
                    (bindings, groups)
                })
                .collect();
            Some(list)
        } else {
            None
        };
        Room {
            grid,
            slots,
            spare,
            cached,
        }
    }

    /// Look at `pixels`, and write to `prints` what was found out about each.
    pub fn look(
        &self,
        gpu: &Gpu,
        encoder: &mut wgpu::CommandEncoder,
        room: &Room,
        size: [u32; 2],
        [view, pixels, prints]: [&wgpu::Buffer; 3],
    ) {
        let pipelines = self.pipelines();
        if let Some(cached) = &room.cached {
            for (pipeline, (bindings, [w, h])) in pipelines.iter().zip(cached) {
                let mut pass = encoder.begin_compute_pass(&Default::default());
                pass.set_pipeline(pipeline);
                pass.set_bind_group(0, bindings, &[]);
                pass.dispatch_workgroups(*w, *h, 1);
            }
            return;
        }
        for (y, rows) in cuts(size[1]) {
            for (x, columns) in cuts(size[0]) {
                let part = |halved: u32| Part {
                    from: [x as i32, y as i32],
                    grid: room.grid.map(|g| (g >> halved) as i32),
                    keep_from: [columns.start as i32, rows.start as i32],
                    keep_to: [columns.end as i32, rows.end as i32],
                };
                for (layer, pipeline) in self.layers_meta.iter().zip(pipelines) {
                    let halved = layer.to().map_or(0, |p| p.halved);
                    let part = part(halved);
                    let uniform = wgpu::util::BufferInitDescriptor {
                        label: Some("part"),
                        contents: bytemuck::bytes_of(&part),
                        usage: wgpu::BufferUsages::UNIFORM,
                    };
                    let uniform = gpu.device.create_buffer_init(&uniform);
                    let slot = |place: Option<Place>, spare: usize| match place {
                        Some(place) => &room.slots[place.slot],
                        None => &room.spare[spare],
                    };
                    let bindings = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
                        label: Some("denoiser"),
                        layout: &self.layout,
                        entries: &[
                            whole(0, view),
                            whole(1, &uniform),
                            whole(2, pixels),
                            whole(3, &self.weights),
                            whole(4, slot(layer.from(), 0)),
                            whole(5, slot(layer.beside(), 0)),
                            whole(6, slot(layer.to(), 1)),
                            whole(7, prints),
                        ],
                    });
                    let mut pass = encoder.begin_compute_pass(&Default::default());
                    pass.set_pipeline(pipeline);
                    pass.set_bind_group(0, &bindings, &[]);
                    let [w, h] = part.grid.map(|g| (g as u32).div_ceil(8));
                    pass.dispatch_workgroups(w, h, 1);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_file_holds_exactly_the_weights_of_all_layers() {
        let layers = LAYERS.into_iter().chain([LAST]);
        let count: u32 = layers.map(Layer::weights).sum();
        assert_eq!(WEIGHTS.len(), count as usize * 32);
    }

    #[test]
    fn no_layer_overwrites_what_it_or_a_later_one_reads() {
        let layers: Vec<Layer> = LAYERS.into_iter().chain([LAST]).collect();
        for (i, layer) in layers.iter().enumerate() {
            let Some(to) = layer.to() else { continue };
            // The place that a later layer reads must be the last one written.
            for (j, later) in layers.iter().enumerate().skip(i + 1) {
                for read in [later.from(), later.beside()].into_iter().flatten() {
                    let written = layers[..j].iter().rev().filter_map(|l| l.to());
                    let last = written.into_iter().find(|p| p.slot == read.slot);
                    assert!(last == Some(read), "layer {j} reads what is gone");
                }
            }
            for read in [layer.from(), layer.beside()].into_iter().flatten() {
                assert!(read.slot != to.slot, "layer {i} reads what it writes");
            }
        }
    }

    #[test]
    fn the_parts_of_a_picture_cover_it_once_and_can_see_around_them() {
        for length in [1, 720, PART, PART + 1, 3840, 5000, 8192] {
            let cuts = cuts(length);
            let mut next = 0;
            for (from, kept) in &cuts {
                assert_eq!(kept.start, next, "{length}");
                assert!(from % 2 == 0);
                assert!(kept.start == 0 || kept.start - from >= SIGHT);
                let end = from + PART;
                assert!(kept.end <= end && (kept.end == length || end - kept.end >= SIGHT));
                next = kept.end;
            }
            assert_eq!(next, length);
        }
    }

    #[test]
    fn every_layer_is_a_valid_shader() {
        for layer in LAYERS.into_iter().chain([LAST]) {
            super::super::tests::check(&layer.shader(0));
        }
    }
}

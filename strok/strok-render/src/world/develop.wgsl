// Turns the traced light into a finished picture: smooths what noise is left,
// sets the exposure, and gives bright colors the soft shoulder of film.

struct Frame {
  eye: vec4f, right: vec4f, up: vec4f, forward: vec4f,
  sun: vec4f, sun_light: vec4f, backdrop: vec4f, sky: vec4f,
  size: vec2u, first_sample: u32, samples: u32,
  bounces: u32, seed: u32, lamps: u32, thin: u32,
}

struct Pixel {
  light: vec4f, albedo: vec4f, normal: vec4f, drawing: vec4f, shadow: vec4f, tally: vec4f,
  source: vec4f,
}

struct Step { width: i32, noise: f32, round: u32 }

@group(0) @binding(0) var<uniform> view: Frame;
@group(0) @binding(1) var<uniform> step_: Step;
@group(0) @binding(2) var<storage, read> pixels: array<Pixel>;
@group(0) @binding(3) var<storage, read_write> before: array<vec4f>;
@group(0) @binding(4) var<storage, read_write> after: array<vec4f>;
@group(0) @binding(5) var<storage, read_write> page: array<u32>;
// What the network in `denoise.wgsl` found out about every pixel.
@group(0) @binding(6) var<storage, read> prints: array<u32>;
// Pixels that still need more samples (index 0 is count, followed by packed y<<16|x).
@group(0) @binding(7) var<storage, read_write> wanted_rw: array<atomic<u32>>;
// Indirect dispatch args [gx, gy, gz] for the next `trace` wave.
@group(0) @binding(8) var<storage, read_write> indirect: array<u32>;

fn luminance(c: vec3f) -> f32 { return dot(c, vec3f(0.2126, 0.7152, 0.0722)); }

fn index(at: vec2i) -> u32 { return u32(at.y) * view.size.x + u32(at.x); }

fn inside(at: vec2i) -> bool {
  return all(at >= vec2i(0)) && all(at < vec2i(view.size));
}

// The surface's own color is set aside while smoothing, so patterns stay sharp.
fn own_color(p: Pixel) -> vec3f {
  if (p.albedo.w <= 0.0) { return vec3f(1.0); }
  return max(p.albedo.rgb / p.albedo.w, vec3f(0.02));
}

fn is_shadow(p: Pixel) -> bool { return p.shadow.z > p.light.w; }

// How many of a pixel's samples hit a surface that light has to find. The
// others went straight to the sky, or through an empty page.
fn lit(p: Pixel) -> f32 { return min(p.albedo.w, p.light.w); }

// How much of the light on an invisible floor gets there.
fn open(p: Pixel) -> f32 { return clamp(p.shadow.x / max(p.shadow.y, 1e-12), 0.0, 1.0); }

// What there is to smooth, and its kind: 1 for the light on a surface without
// the surface's color, 2 for a shadow on an invisible floor. Only pixels of the
// same kind are averaged.
@compute @workgroup_size(8, 8)
fn prepare(@builtin(global_invocation_id) id: vec3u) {
  if (any(id.xy >= view.size)) { return; }
  let at = index(vec2i(id.xy));
  let p = pixels[at];
  var found = vec4f(0.0);
  if (is_shadow(p)) {
    found = vec4f(vec3f(open(p)), 2.0);
  } else if (lit(p) > 0.0) {
    found = vec4f(max(p.light.rgb - p.source.rgb, vec3f(0.0)) / lit(p) / own_color(p), 1.0);
  }
  after[at] = found;
}

// The brightness of a pixel so far, and how far off that is likely to be,
// squared. For a shadow, both are shares of the light without the shadow.
fn level(p: Pixel) -> vec2f {
  let shadow = is_shadow(p);
  let n = select(p.light.w, p.shadow.z, shadow);
  if (n <= 0.0) { return vec2f(0.0); }
  let mean = select(p.tally.y, p.shadow.x, shadow) / n;
  let spread = max(p.shadow.w / n - mean * mean, 0.0) / max(n - 1.0, 1.0);
  if (!shadow) { return vec2f(mean, spread); }
  let possible = max(p.shadow.y / n, 1e-12);
  return vec2f(mean / possible, spread / (possible * possible));
}

fn place(at: vec2i, far: f32) -> vec3f {
  let p = (vec2f(at) + 0.5) / vec2f(view.size) * 2.0 - 1.0;
  return view.eye.xyz + far * normalize(view.forward.xyz + view.right.xyz * p.x - view.up.xyz * p.y);
}

struct Guide { normal: vec3f, position: vec3f, far: f32, color: vec3f, kind: u32, direct: bool }

fn guide(at: vec2i) -> Guide {
  let p = pixels[index(at)];
  var g: Guide;
  g.kind = select(select(0u, 1u, p.light.w > 0.0), 2u, is_shadow(p));
  g.color = own_color(p);
  if (p.albedo.w <= 0.0) { g.kind = g.kind + 4u; return g; }
  g.normal = p.normal.xyz / max(length(p.normal.xyz), 1e-6);
  g.far = abs(p.normal.w) / p.albedo.w;
  g.direct = p.normal.w > 0.0;
  g.position = place(at, g.far);
  return g;
}

// How much two pixels look like the same surface, from 0 to 1.
fn alike(g: Guide, h: Guide, slack: f32) -> f32 {
  if (h.kind != g.kind || h.direct != g.direct) { return 0.0; }
  var w = pow(max(dot(g.normal, h.normal), 0.0), 96.0);
  // What is seen in glass is not where the pixel's own ray points.
  let gap = select((h.far - g.far) * 0.02, dot(g.normal, h.position - g.position), g.direct);
  w *= exp(-abs(gap) / slack);
  return w * exp(-4.0 * distance(g.color, h.color));
}

fn slack_at(far: f32) -> f32 {
  return far * length(view.right.xyz) * 3.0 / f32(view.size.x) + 1e-6;
}

var<workgroup> wg_count: atomic<u32>;
var<workgroup> wg_base: u32;

// Decide which pixels have had enough light, and compact the surviving pixels
// directly into `wanted_rw` in 8x8 spatial tile order on the GPU (zero CPU
// readback/upload stalls between adaptive tracing waves).
@compute @workgroup_size(8, 8)
fn plan(
  @builtin(global_invocation_id) id: vec3u,
  @builtin(local_invocation_index) lid: u32,
) {
  if (lid == 0u) {
    atomicStore(&wg_count, 0u);
  }
  workgroupBarrier();

  var needs = false;
  if (all(id.xy < view.size)) {
    let at = vec2i(id.xy);
    let i = index(at);
    if (page[i] == 0u) {
      let g = guide(at);
      let slack = slack_at(g.far);
      let hit = pixels[i].albedo.w > 0.0;
      let kind = g.kind % 4u;
      var noise = 0.0;
      var weights = 0.0;
      var friends = 0.0;
      var bright = 0.0;
      var drawn = 0.0;
      for (var y = -2; y <= 2; y++) {
        for (var x = -2; x <= 2; x++) {
          let q = at + vec2i(x, y);
          if (!inside(q)) { continue; }
          let p = pixels[index(q)];
          let found = level(p);
          // Few samples can agree by accident, so look at the neighbours' noise too.
          let near = exp(-0.5 * f32(x * x + y * y));
          bright += near * found.x;
          noise += near * found.y;
          weights += near;
          if (p.drawing.w > 0.0) {
            let n = p.tally.x;
            let mean = p.tally.z / n;
            drawn += near * max(p.tally.w / n - mean * mean, 0.0) / max(n - 1.0, 1.0);
          }
          if (hit) { friends += alike(g, guide(q), slack); }
        }
      }
      // Five rounds of smoothing reach far beyond these 25 pixels, as long as the
      // surface goes on. Smoothly ramp borrowed support instead of a 12x cliff.
      let borrowed = max(friends, 1.0) * mix(1.0, 12.0, smoothstep(4.0, 12.0, friends));
      let error = sqrt(noise / weights / borrowed);
      bright /= weights;
      // Drawings are bounded in [0, 1] and smoothed by the 3 final color passes.
      let sketch = 0.5 * sqrt(drawn / weights) / (pixels[i].tally.z / pixels[i].tally.x + 0.03);
      let relative = max(sketch, select(error / (bright + 0.03 / view.up.w), error, kind == 2u));
      let enough = u32(relative < step_.noise);
      page[i] = enough;
      needs = enough == 0u;
    }
  }

  var local_slot = 0u;
  if (needs) {
    local_slot = atomicAdd(&wg_count, 1u);
  }
  workgroupBarrier();
  if (lid == 0u) {
    let count = atomicLoad(&wg_count);
    if (count > 0u) {
      wg_base = atomicAdd(&wanted_rw[0], count);
    }
  }
  workgroupBarrier();
  if (needs) {
    atomicStore(&wanted_rw[1u + wg_base + local_slot], (id.y << 16u) | id.x);
  }
}

@compute @workgroup_size(1)
fn prep_indirect() {
  let left = atomicLoad(&wanted_rw[0]);
  let groups = (left + 63u) / 64u;
  indirect[0] = min(groups, 1024u);
  indirect[1] = (groups + 1023u) / 1024u;
  indirect[2] = select(0u, 1u, left > 0u);
}

// What the network says about a pixel: two groups of numbers that are alike
// where the light is, one that is alike where the finished color is, and then
// strengths from -8 to 8.
const PRINT = 7u;
const LIGHT_ROUNDS = 5u;

fn strength(at: u32, which: u32) -> f32 {
  return unpack4x8snorm(prints[at * PRINT + 3u + which / 4u])[which % 4u] * 8.0;
}

// Make a pixel the average of 25, by how alike the network finds them. The
// first rounds average light, over ever wider rings: after five, a pixel has
// heard from 62 pixels away. The last ones average the finished color, which
// has noise of its own where the camera blurs a pattern or an edge.
@compute @workgroup_size(8, 8)
fn smooth_out(@builtin(global_invocation_id) id: vec3u) {
  if (any(id.xy >= view.size)) { return; }
  let at = vec2i(id.xy);
  let i = index(at);
  let here = before[i];
  if (here.w == 0.0) { after[i] = here; return; }

  let round = step_.round;
  let light = round < LIGHT_ROUNDS;
  let narrow = 8.0 * exp(clamp(strength(i, select(6u + round, round, light)), -6.0, 6.0));
  var total = exp(clamp(strength(i, select(14u, 5u + round, light)), -6.0, 6.0));
  let a = unpack4x8snorm(prints[i * PRINT + select(2u, 0u, light)]);
  let b = unpack4x8snorm(prints[i * PRINT + 1u]);
  if (round == 0u) { total *= exp(min(strength(i, 10u), 4.0)); }
  var sum = here.rgb * total;
  let kernel = array(1.0, 0.6667, 0.1667);
  for (var y = -2; y <= 2; y++) {
    for (var x = -2; x <= 2; x++) {
      let q = at + vec2i(x, y) * step_.width;
      if ((x == 0 && y == 0) || !inside(q)) { continue; }
      let j = index(q);
      let there = before[j];
      if (there.w != here.w) { continue; }
      let c = unpack4x8snorm(prints[j * PRINT + select(2u, 0u, light)]) - a;
      var gap = dot(c, c);
      if (light) {
        let d = unpack4x8snorm(prints[j * PRINT + 1u]) - b;
        gap += dot(d, d);
      }
      var w = kernel[abs(x)] * kernel[abs(y)] * exp(-narrow * gap);
      // How far a pixel can be trusted. Lucky paths are far too bright.
      if (round == 0u) { w *= exp(min(strength(j, 10u), 4.0)); }
      sum += w * there.rgb;
      total += w;
    }
  }
  after[i] = vec4f(sum / max(total, 1e-12), here.w);
}

// The light gets the surface's color back, and what shines by itself is added.
// That becomes the color that the picture shows.
@compute @workgroup_size(8, 8)
fn color_in(@builtin(global_invocation_id) id: vec3u) {
  if (any(id.xy >= view.size)) { return; }
  let i = index(vec2i(id.xy));
  let p = pixels[i];
  var here = before[i];
  if (p.light.w > 0.0 && !is_shadow(p)) {
    let light = (here.rgb * own_color(p) * lit(p) + p.source.rgb) / p.light.w;
    here = vec4f(film(light * view.up.w), 1.0);
  }
  after[i] = here;
}

// AgX by Troy Sobotka, in the fitted form by Benjamin Wrensch: colors lose
// saturation as they get brighter, the way they do on film.
fn film(light: vec3f) -> vec3f {
  let into = mat3x3f(
    0.842479062253094, 0.0423282422610123, 0.0423756549057051,
    0.0784335999999992, 0.878468636469772, 0.0784336,
    0.0792237451477643, 0.0791661274605434, 0.879142973793104);
  let back = mat3x3f(
    1.19687900512017, -0.0528968517574562, -0.0529716355144438,
    -0.0980208811401368, 1.15190312990417, -0.0980434501171241,
    -0.0990297440797205, -0.0989611768448433, 1.15107367264116);
  let low = -12.47393;
  let high = 4.026069;
  var x = into * max(light, vec3f(0.0));
  x = clamp(log2(max(x, vec3f(1e-10))), vec3f(low), vec3f(high));
  x = (x - low) / (high - low);
  let x2 = x * x;
  let x4 = x2 * x2;
  let x6 = x4 * x2;
  x = -17.86 * x6 * x + 78.01 * x6 - 126.7 * x4 * x + 92.06 * x4 - 28.72 * x2 * x + 4.361 * x2 - 0.1718 * x + 0.002857;
  x = pow(max(x, vec3f(0.0)), vec3f(1.3));
  x = luminance(x) + (x - luminance(x)) * 1.32;
  x = back * x;
  // The curve's result is for a plain 2.2 screen.
  return to_srgb(pow(clamp(x, vec3f(0.0), vec3f(1.0)), vec3f(2.2)));
}

fn to_srgb(c: vec3f) -> vec3f {
  let v = clamp(c, vec3f(0.0), vec3f(1.0));
  return select(1.055 * pow(v, vec3f(1.0 / 2.4)) - 0.055, v * 12.92, v <= vec3f(0.0031308));
}

fn hash(id: vec2u, k: u32) -> f32 {
  var x = id.x * 0x8da6b343u ^ id.y * 0xd8163841u ^ view.seed * 0xcb1ab31fu ^ k * 0x9e3779b9u;
  x ^= x >> 16u; x *= 0x7feb352du;
  x ^= x >> 15u; x *= 0x846ca68bu;
  x ^= x >> 16u;
  return f32(x >> 8u) / 16777216.0;
}

// How much of a shadow on the page is left near the edges.
fn fade(at: vec2f) -> f32 {
  if (view.sky.w == 0.0) { return 1.0; }
  let size = vec2f(view.size);
  let near = min(at, size - at) / (0.18 * min(size.x, size.y));
  let left = smoothstep(vec2f(0.0), vec2f(1.0), near);
  return left.x * left.y;
}

@compute @workgroup_size(8, 8)
fn develop(@builtin(global_invocation_id) id: vec3u) {
  if (any(id.xy >= view.size)) { return; }
  let at = index(vec2i(id.xy));
  let p = pixels[at];
  let smooth_ = before[at];
  let total = max(p.tally.x, 1.0);

  var color = vec3f(0.0);
  var cover = 0.0;
  if (p.light.w > 0.0) {
    let share = p.light.w / total;
    let lit = select(smooth_.rgb, film(p.light.rgb / p.light.w * view.up.w), is_shadow(p));
    color += lit * share;
    cover += share;
  }
  if (p.drawing.w > 0.0) {
    color += to_srgb(p.drawing.rgb / p.drawing.w) * p.drawing.w / total;
    cover += p.drawing.w / total;
  }
  if (p.shadow.z > 0.0) {
    let share_lit = select(open(p), smooth_.x, is_shadow(p));
    let share = p.shadow.z / total;
    if (view.backdrop.w > 0.5) {
      color += to_srgb(view.backdrop.rgb * share_lit) * share;
      cover += share;
    } else {
      cover += (1.0 - share_lit) * share * fade(vec2f(id.xy) + 0.5);
    }
  }
  var out = vec4f(0.0);
  if (cover > 0.0) {
    // Less than one step of noise hides the steps in soft gradients. Exact
    // drawings are left alone.
    let lit = f32(p.light.w > 0.0);
    let noise = vec3f(hash(id.xy, 1u), hash(id.xy, 2u), hash(id.xy, 3u)) - 0.5;
    out = vec4f(clamp(color / cover + noise * lit / 255.0, vec3f(0.0), vec3f(1.0)), min(cover, 1.0));
  }
  page[at] = pack4x8unorm(out);
}

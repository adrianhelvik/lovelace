// Turns the traced light into a finished picture: smooths what noise is left,
// sets the exposure, and gives bright colors the soft shoulder of film.

struct Frame {
  eye: vec4f, right: vec4f, up: vec4f, forward: vec4f,
  sun: vec4f, sun_light: vec4f, backdrop: vec4f, sky: vec4f,
  size: vec2u, first_sample: u32, samples: u32,
  bounces: u32, seed: u32, lamps: u32, thin: u32,
}

struct Pixel { light: vec4f, albedo: vec4f, normal: vec4f, drawing: vec4f, shadow: vec4f, tally: vec4f }

struct Step { width: i32, noise: f32, spare: vec2f }

@group(0) @binding(0) var<uniform> view: Frame;
@group(0) @binding(1) var<uniform> step_: Step;
@group(0) @binding(2) var<storage, read> pixels: array<Pixel>;
@group(0) @binding(3) var<storage, read_write> before: array<vec4f>;
@group(0) @binding(4) var<storage, read_write> after: array<vec4f>;
@group(0) @binding(5) var<storage, read_write> page: array<u32>;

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

fn start(p: Pixel) -> vec4f {
  if (is_shadow(p)) {
    let n = p.shadow.z;
    let possible = max(p.shadow.y / n, 1e-12);
    let mean = p.shadow.x / n;
    let spread = max(p.shadow.w / n - mean * mean, 0.0) / max(n - 1.0, 1.0);
    return vec4f(vec3f(clamp(mean / possible, 0.0, 1.0)), spread / (possible * possible));
  }
  let n = p.light.w;
  if (n <= 0.0) { return vec4f(0.0); }
  let color = own_color(p);
  let light = p.light.rgb / n;
  let mean = p.tally.y / n;
  let spread = max(p.shadow.w / n - mean * mean, 0.0) / max(n - 1.0, 1.0);
  let own = luminance(color);
  return vec4f(light / color, spread / (own * own));
}

@compute @workgroup_size(8, 8)
fn prepare(@builtin(global_invocation_id) id: vec3u) {
  if (any(id.xy >= view.size)) { return; }
  let at = vec2i(id.xy);
  var here = start(pixels[index(at)]);
  // A pixel far brighter than all its neighbours is a lucky path, not a light.
  var most = 0.0;
  var second = 0.0;
  for (var y = -1; y <= 1; y++) {
    for (var x = -1; x <= 1; x++) {
      let q = at + vec2i(x, y);
      if ((x == 0 && y == 0) || !inside(q)) { continue; }
      let l = luminance(start(pixels[index(q)]).rgb);
      if (l > most) { second = most; most = l; } else { second = max(second, l); }
    }
  }
  let l = luminance(here.rgb);
  if (l > second * 1.5 && here.w > 0.04 * l * l) {
    let less = second * 1.5 / l;
    here = vec4f(here.rgb * less, here.w * less * less);
  }
  before[index(at)] = here;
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

// Decide which pixels have had enough light. A pixel on a wide, even surface
// borrows from its neighbours later, so it can stop long before one that
// stands alone on an outline.
@compute @workgroup_size(8, 8)
fn plan(@builtin(global_invocation_id) id: vec3u) {
  if (any(id.xy >= view.size)) { return; }
  let at = vec2i(id.xy);
  let i = index(at);
  if (page[i] != 0u) { return; }
  let g = guide(at);
  let slack = slack_at(g.far);
  let hit = pixels[i].albedo.w > 0.0;
  let kind = g.kind % 4u;
  var noise = 0.0;
  var weights = 0.0;
  var friends = 0.0;
  var level = 0.0;
  var drawn = 0.0;
  for (var y = -2; y <= 2; y++) {
    for (var x = -2; x <= 2; x++) {
      let q = at + vec2i(x, y);
      if (!inside(q)) { continue; }
      let p = pixels[index(q)];
      let s = start(p);
      // Few samples can agree by accident, so look at the neighbours' noise too.
      let near = exp(-0.5 * f32(x * x + y * y));
      let own = luminance(own_color(p));
      noise += near * s.w * own * own;
      level += near * luminance(s.rgb) * own;
      weights += near;
      if (p.drawing.w > 0.0) {
        let n = p.tally.x;
        let mean = p.tally.z / n;
        drawn += near * max(p.tally.w / n - mean * mean, 0.0) / max(n - 1.0, 1.0);
      }
      if (hit) { friends += alike(g, guide(q), slack); }
    }
  }
  // Five rounds of smoothing reach far beyond these 25 pixels.
  let borrowed = max(friends, 1.0) * select(1.0, 4.0, friends > 12.0);
  let error = sqrt(noise / weights / borrowed);
  let bright = level / weights;
  // Drawings are not smoothed, and not dimmed by the exposure either.
  let sketch = sqrt(drawn / weights) / (pixels[i].tally.z / pixels[i].tally.x + 0.03);
  let relative = max(sketch, select(error / (bright + 0.03 / view.up.w), error, kind == 2u));
  page[i] = u32(relative < step_.noise);
}

// Average over ever wider rings, but only across pixels that show the same
// surface in about the same light (Dammertz 2010, Schied 2017).
@compute @workgroup_size(8, 8)
fn smooth_out(@builtin(global_invocation_id) id: vec3u) {
  if (any(id.xy >= view.size)) { return; }
  let at = vec2i(id.xy);
  let here = before[index(at)];
  let g = guide(at);
  if (g.kind != 1u && g.kind != 2u) { after[index(at)] = here; return; }

  // One pixel's own estimate of its noise is noisy too.
  var noise = 0.0;
  var weights = 0.0;
  for (var y = -1; y <= 1; y++) {
    for (var x = -1; x <= 1; x++) {
      let q = at + vec2i(x, y);
      if (!inside(q)) { continue; }
      let w = exp(-0.7 * f32(x * x + y * y));
      noise += w * before[index(q)].w;
      weights += w;
    }
  }
  noise = sqrt(noise / weights);

  let light = luminance(here.rgb);
  let slack = slack_at(g.far);
  var sum = here.rgb;
  var spread = here.w;
  var total = 1.0;
  for (var y = -2; y <= 2; y++) {
    for (var x = -2; x <= 2; x++) {
      let q = at + vec2i(x, y) * step_.width;
      if ((x == 0 && y == 0) || !inside(q)) { continue; }
      let same = alike(g, guide(q), slack);
      if (same <= 0.0) { continue; }
      let there = before[index(q)];
      let kernel = array(1.0, 0.6667, 0.1667);
      var w = same * kernel[abs(x)] * kernel[abs(y)];
      w *= exp(-abs(luminance(there.rgb) - light) / (2.5 * noise + 1e-5));
      sum += w * there.rgb;
      spread += w * w * there.w;
      total += w;
    }
  }
  after[index(at)] = vec4f(sum / total, spread / (total * total));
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
    let light = select(smooth_.rgb * own_color(p), p.light.rgb / p.light.w, is_shadow(p));
    let share = p.light.w / total;
    color += film(light * view.up.w) * share;
    cover += share;
  }
  if (p.drawing.w > 0.0) {
    color += to_srgb(p.drawing.rgb / p.drawing.w) * p.drawing.w / total;
    cover += p.drawing.w / total;
  }
  if (p.shadow.z > 0.0) {
    let open = select(clamp(p.shadow.x / max(p.shadow.y, 1e-12), 0.0, 1.0), smooth_.x, is_shadow(p));
    let share = p.shadow.z / total;
    if (view.backdrop.w > 0.5) {
      color += to_srgb(view.backdrop.rgb * open) * share;
      cover += share;
    } else {
      cover += (1.0 - open) * share * fade(vec2f(id.xy) + 0.5);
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

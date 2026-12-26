// Everything a Strøk shader body can use without declaring it.

struct StrokInput {
  area: vec4f,        // painted rectangle in document units: x, y, w, h
  shape: vec4f,       // the shape's box: x, y, w, h
  pixels: vec2f,      // output size in pixels
  time: f32,
  samples: f32,
  params: array<vec4f, 32>,
}

@group(0) @binding(0) var<uniform> strok_input: StrokInput;
@group(0) @binding(1) var strok_picture: texture_2d<f32>;
@group(0) @binding(2) var strok_sampler: sampler;

var<private> uv: vec2f;    // 0..1 across the shape, y down
var<private> pos: vec2f;   // document units
var<private> size: vec2f;  // the shape's size in document units
var<private> time: f32;    // seconds

// The picture so far, inside a finish pass. Coordinates run from 0 to 1.
fn frame(at: vec2f) -> vec3f {
  return textureSampleLevel(strok_picture, strok_sampler, at, 0.0).rgb;
}

// Repeatable random numbers in 0..1 for a point.
fn hash(p: vec2f) -> f32 {
  var q = bitcast<vec2u>(p + vec2f(0.0));
  q = q * vec2u(1664525u, 1013904223u);
  q.x += q.y * 1664525u;
  q.y += q.x * 1664525u;
  q ^= q >> vec2u(16u);
  q.x += q.y * 1664525u;
  return f32((q.x ^ (q.x >> 16u)) >> 8u) / 16777215.0;
}

// Vectorized 4-corner hash: bit-exact with calling `hash` 4 times.
fn hash4(px: vec4f, py: vec4f) -> vec4f {
  var qx = bitcast<vec4u>(px + vec4f(0.0)) * 1664525u;
  var qy = bitcast<vec4u>(py + vec4f(0.0)) * 1013904223u;
  qx += qy * 1664525u;
  qy += qx * 1664525u;
  qx ^= qx >> vec4u(16u);
  qy ^= qy >> vec4u(16u);
  qx += qy * 1664525u;
  return vec4f((qx ^ (qx >> vec4u(16u))) >> vec4u(8u)) * (1.0 / 16777215.0);
}

fn hash3(p: vec3f) -> f32 {
  return hash(vec2f(hash(p.xy) * 4096.0 + p.z, p.z * 1.7 + 3.1));
}

// Smooth noise in -1..1.
fn noise(p: vec2f) -> f32 {
  let i = floor(p);
  let f = p - i;
  let u = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
  let h = hash4(
    vec4f(i.x, i.x + 1.0, i.x, i.x + 1.0),
    vec4f(i.y, i.y, i.y + 1.0, i.y + 1.0),
  );
  return mix(mix(h.x, h.y, u.x), mix(h.z, h.w, u.x), u.y) * 2.0 - 1.0;
}

fn noise3(p: vec3f) -> f32 {
  let i = floor(p);
  let f = p - i;
  let u = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
  let hxy = hash4(
    vec4f(i.x, i.x + 1.0, i.x, i.x + 1.0),
    vec4f(i.y, i.y, i.y + 1.0, i.y + 1.0),
  ) * 4096.0;
  let z0 = i.z;
  let z1 = i.z + 1.0;
  let near_h = hash4(hxy + vec4f(z0), vec4f(z0 * 1.7 + 3.1));
  let far_h = hash4(hxy + vec4f(z1), vec4f(z1 * 1.7 + 3.1));
  let near = mix(mix(near_h.x, near_h.y, u.x), mix(near_h.z, near_h.w, u.x), u.y);
  let far = mix(mix(far_h.x, far_h.y, u.x), mix(far_h.z, far_h.w, u.x), u.y);
  return mix(near, far, u.z) * 2.0 - 1.0;
}

// Noise at several scales: clouds, rock, water, smoke.
fn fbm(p: vec2f, octaves: i32) -> f32 {
  let turn = mat2x2f(1.6, 1.2, -1.2, 1.6);
  var q = p;
  var sum = 0.0;
  var gain = 0.5;
  for (var i = 0; i < octaves; i++) {
    sum += gain * noise(q);
    q = turn * q + vec2f(17.3, 9.1);
    gain *= 0.5;
  }
  return sum;
}

fn fbm3(p: vec3f, octaves: i32) -> f32 {
  var q = p;
  var sum = 0.0;
  var gain = 0.5;
  for (var i = 0; i < octaves; i++) {
    sum += gain * noise3(q);
    q = vec3f(1.6 * q.x + 1.2 * q.y, -1.2 * q.x + 1.6 * q.y, 2.0 * q.z) + vec3f(17.3, 9.1, 4.7);
    gain *= 0.5;
  }
  return sum;
}

// Distance to the nearest cell point (x) and a random number for that cell (y).
fn voronoi(p: vec2f) -> vec2f {
  let cell = floor(p);
  var best = vec2f(8.0, 0.0);
  for (var y = -1; y <= 1; y++) {
    for (var x = -1; x <= 1; x++) {
      let c = cell + vec2f(f32(x), f32(y));
      let point = c + vec2f(hash(c), hash(c + vec2f(31.7, 11.3)));
      let d = distance(p, point);
      if (d < best.x) { best = vec2f(d, hash(c + vec2f(5.1, 77.7))); }
    }
  }
  return best;
}

fn rotate(angle: f32) -> mat2x2f {
  let c = cos(angle);
  let s = sin(angle);
  return mat2x2f(c, s, -s, c);
}

// Smooth minimum: joins two distances with a soft fillet of width k.
fn smin(a: f32, b: f32, k: f32) -> f32 {
  let h = max(k - abs(a - b), 0.0) / k;
  return min(a, b) - h * h * k * 0.25;
}

// Colors arrive as they are written in the document (sRGB). Light adds up
// correctly in linear values, so convert before lighting and back afterwards.
fn linear(c: vec3f) -> vec3f {
  return select(pow((c + 0.055) / 1.055, vec3f(2.4)), c / 12.92, c <= vec3f(0.04045));
}

fn srgb(c: vec3f) -> vec3f {
  let v = max(c, vec3f(0.0));
  return select(1.055 * pow(v, vec3f(1.0 / 2.4)) - 0.055, v * 12.92, v <= vec3f(0.0031308));
}

fn luma(c: vec3f) -> f32 {
  return dot(c, vec3f(0.2126, 0.7152, 0.0722));
}

// Compress any amount of linear light into a displayable color.
fn tonemap(light: vec3f) -> vec3f {
  let x = max(light, vec3f(0.0));
  return srgb(clamp((x * (2.51 * x + 0.03)) / (x * (2.43 * x + 0.59) + 0.14), vec3f(0.0), vec3f(1.0)));
}

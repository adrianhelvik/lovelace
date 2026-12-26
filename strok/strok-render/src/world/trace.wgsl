// Follows light backwards from the camera, the way a path tracer does: every
// ray bounces around the world until it finds a light.
//
// `closest`, `blocked` and the acceleration structure come from a separate
// file, because machines with ray tracing hardware use another one.

// Specialization constants populated per scene feature mask by `engine.rs`.
// Unused materials, textures, Voronoi `cells()`, SSS `wander()`, and sun/thin
// paths are dead-code-eliminated by the GPU compiler, cutting register pressure.
override HAS_SUN: bool = true;
override HAS_THIN: bool = true;
override HAS_SOFT: bool = true;
override HAS_WEAR: bool = true;
override HAS_COAT: bool = true;
override HAS_FUZZ: bool = true;
override HAS_RELIEF: bool = true;
override HAS_ROUGH_MAP: bool = true;
override HAS_CATCHER: bool = true;
override HAS_GROUND: bool = true;
override HAS_MODEL: bool = true;
override HAS_SKY: bool = true;
override TEX_MASK: u32 = 0xffffu;

const PI = 3.14159265359;
const FAR = 1e30;
const NO_LAMP = 0xffffffffu;

const FLAG_PICTURE = 1u;
const FLAG_SCREEN = 2u;
const FLAG_CATCHER = 4u;
const FLAG_LAMP = 8u;
const FLAG_ONE_SIDED = 16u;   // not there when seen from behind
const FLAG_GROUND = 64u;      // looks like the picture behind the world
const FLAG_MODEL = 32u;       // its pictures repeat, and come with other maps

const SEES_SOLID = 1u;   // stops light
const SEES_THIN = 2u;    // glass, and drawings with transparent parts
const SEES_LAMP = 4u;    // lamps outside the picture

struct Frame {
  eye: vec4f,            // w: opening radius
  right: vec4f,          // scaled to the half width of the view; w: focus distance
  up: vec4f,             // scaled to the half height of the view; w: exposure factor
  forward: vec4f,        // w: 1 when the backdrop is transparent
  sun: vec4f,            // direction; w: cosine of the sun's radius
  sun_light: vec4f,      // light received at a right angle; w: 1 when there is a sun
  backdrop: vec4f,       // w: 0 sky, 1 color
  sky: vec4f,            // width, height, brightness of the sky as a chance of picking it;
                         // w: 1 when shadows fade out near the edges
  size: vec2u,
  first_sample: u32,
  samples: u32,
  bounces: u32,
  seed: u32,
  lamps: u32,            // number of glowing triangles
  thin: u32,             // 1 when anything is see-through
  place: vec4f,          // where the picture behind was taken, for a floor that continues it
  ground: vec4f,         // turns its light into the color of that floor
  thin_min: vec4f,       // world-space AABB min of all SEES_THIN instances
  thin_max: vec4f,       // world-space AABB max of all SEES_THIN instances
}

struct Surface {
  color: vec3f, metal: f32,
  accent: vec3f, roughness: f32,
  glow: vec3f, clear: f32,
  absorb: vec3f, bend: f32,
  coat: f32, fuzz: f32, soft: f32, wear: f32,
  texture: u32, scale: f32, bump: f32, flags: u32,
  // Where the picture starts in `texels`, its size, and one spare.
  picture: vec4u,
  // More pictures of the same kind, for models. A width of 0 means none.
  rough: vec4u,          // roughness in green, metal in blue
  relief: vec4u,         // a normal map; w: its strength, as the bits of a float
  light: vec4u,          // what glows
}

struct Thing {
  // Rows of the matrix from object to world.
  x: vec4f, y: vec4f, z: vec4f,
  first_index: u32, first_vertex: u32, surface: u32,
  first_lamp: u32,       // NO_LAMP for things that `aim` does not look for
}

struct Corner { position: vec3f, u: f32, normal: vec3f, v: f32 }

// A glowing triangle in world space. `share` runs from 0 to 1 over all lamps.
struct Lamp { a: vec3f, share: f32, ab: vec3f, area: f32, ac: vec3f, chance: f32, glow: vec3f, thing: u32 }

struct Pixel {
  light: vec4f,          // w: samples that count toward `light`
  albedo: vec4f,         // w: samples that hit something
  normal: vec4f,         // w: distance, negative when seen in a mirror or through glass
  drawing: vec4f,        // drawings shown exactly; w: samples
  shadow: vec4f,         // light on the invisible floor: received, possible, samples;
                         // w: the sum of squared brightness, to judge the noise
  tally: vec4f,          // x: all samples; y, z: the sum of the brightness of light and
                         // of drawings; w: the sum of the drawings' squared brightness
  source: vec4f,         // the part of `light` that shines right at the camera: the sky, or
                         // a glowing thing. It has no grain, so it is not smoothed.
}

@group(0) @binding(0) var<uniform> view: Frame;
@group(0) @binding(1) var<storage, read> corners: array<Corner>;
@group(0) @binding(2) var<storage, read> indices: array<u32>;
@group(0) @binding(3) var<storage, read> things: array<Thing>;
@group(0) @binding(4) var<storage, read> surfaces: array<Surface>;
@group(0) @binding(5) var<storage, read> lamps: array<Lamp>;
@group(0) @binding(6) var<storage, read> texels: array<u32>;
@group(0) @binding(7) var<storage, read> sky: array<vec4f>;
@group(0) @binding(8) var<storage, read_write> pixels: array<Pixel>;
const GROUPS_IN_ROW = 1024u;
// The pixels that need more light: how many, and then their places as x and y in
// 16 bits each. Neighbours come close together, since their paths often go the
// same way.
@group(0) @binding(10) var<storage, read> wanted: array<u32>;

struct Hit { t: f32, thing: u32, triangle: u32, bary: vec2f }

// ---------------------------------------------------------------- random

// Owen-scrambled Sobol points (Burley 2020). They cover the pixel, the lens
// and every bounce evenly, so noise falls faster than with plain chance.
var<private> sample_index: u32;
var<private> sample_seed: u32;
var<private> dimension: u32;

fn mix_bits(v: u32) -> u32 {
  var x = v;
  x ^= x >> 16u; x *= 0x7feb352du;
  x ^= x >> 15u; x *= 0x846ca68bu;
  x ^= x >> 16u;
  return x;
}

fn scramble(v: u32, seed: u32) -> u32 {
  var x = reverseBits(v) + seed;
  x ^= x * 0x6c50b47cu;
  x ^= x * 0xb82f1e52u;
  x ^= x * 0xc7afe638u;
  x ^= x * 0x8d22f6e6u;
  return reverseBits(x);
}

fn scramble_rev(r: u32, seed: u32) -> u32 {
  var x = r + seed;
  x ^= x * 0x6c50b47cu;
  x ^= x * 0xb82f1e52u;
  x ^= x * 0xc7afe638u;
  x ^= x * 0x8d22f6e6u;
  return reverseBits(x);
}

fn random2() -> vec2f {
  let seed = mix_bits(sample_seed ^ (dimension * 0x9e3779b9u));
  dimension += 1u;
  let i = scramble(sample_index, seed);
  // Bit-exact 5-step GF(2) Pascal/Sobol-2nd-dimension transform (Lucas' theorem),
  // avoiding the 32-iteration loop; the outer reverseBits cancels with scramble().
  var v = i;
  v ^= (v & 0xaaaaaaaau) >> 1u;
  v ^= (v & 0xccccccccu) >> 2u;
  v ^= (v & 0xf0f0f0f0u) >> 4u;
  v ^= (v & 0xff00ff00u) >> 8u;
  v ^= (v & 0xffff0000u) >> 16u;
  let p = vec2u(
    scramble_rev(i, mix_bits(seed ^ 0x1u)),
    scramble_rev(v, mix_bits(seed ^ 0x2u)),
  );
  return vec2f(p >> vec2u(8u)) / 16777216.0;
}

// ---------------------------------------------------------------- textures

fn mix_bits4(v: vec4u) -> vec4u {
  var x = v;
  x ^= x >> vec4u(16u); x *= 0x7feb352du;
  x ^= x >> vec4u(15u); x *= 0x846ca68bu;
  x ^= x >> vec4u(16u);
  return x;
}

fn hash1(p: vec3f) -> f32 {
  let q = vec3u(vec3i(p) + vec3i(32768));
  return f32(mix_bits(q.x * 73856093u ^ q.y * 19349663u ^ q.z * 83492791u) >> 8u) / 16777216.0;
}

fn value_noise(p: vec3f) -> f32 {
  let i = floor(p);
  let f = p - i;
  let u = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
  let q0 = vec3u(vec3i(i) + vec3i(32768));
  let q1 = q0 + vec3u(1u);
  let x0 = q0.x * 73856093u;
  let x1 = q1.x * 73856093u;
  let y0 = q0.y * 19349663u;
  let y1 = q1.y * 19349663u;
  let z0 = q0.z * 83492791u;
  let z1 = q1.z * 83492791u;
  let xy = vec4u(x0 ^ y0, x1 ^ y0, x0 ^ y1, x1 ^ y1);
  let ha = vec4f(mix_bits4(xy ^ vec4u(z0)) >> vec4u(8u)) * (1.0 / 16777216.0);
  let hb = vec4f(mix_bits4(xy ^ vec4u(z1)) >> vec4u(8u)) * (1.0 / 16777216.0);
  let a = mix(mix(ha.x, ha.y, u.x), mix(ha.z, ha.w, u.x), u.y);
  let b = mix(mix(hb.x, hb.y, u.x), mix(hb.z, hb.w, u.x), u.y);
  return mix(a, b, u.z) * 2.0 - 1.0;
}

// Value noise + exact 3D analytic gradient (val in .x, d/dx,d/dy,d/dz in .yzw).
fn value_noise_grad(p: vec3f) -> vec4f {
  let i = floor(p);
  let f = p - i;
  let u = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
  let du = 30.0 * f * f * (f * (f - 2.0) + 1.0);
  let q0 = vec3u(vec3i(i) + vec3i(32768));
  let q1 = q0 + vec3u(1u);
  let x0 = q0.x * 73856093u;
  let x1 = q1.x * 73856093u;
  let y0 = q0.y * 19349663u;
  let y1 = q1.y * 19349663u;
  let z0 = q0.z * 83492791u;
  let z1 = q1.z * 83492791u;
  let xy = vec4u(x0 ^ y0, x1 ^ y0, x0 ^ y1, x1 ^ y1);
  let ha = vec4f(mix_bits4(xy ^ vec4u(z0)) >> vec4u(8u)) * (1.0 / 16777216.0);
  let hb = vec4f(mix_bits4(xy ^ vec4u(z1)) >> vec4u(8u)) * (1.0 / 16777216.0);
  let a0 = mix(ha.x, ha.y, u.x);
  let a1 = mix(ha.z, ha.w, u.x);
  let b0 = mix(hb.x, hb.y, u.x);
  let b1 = mix(hb.z, hb.w, u.x);
  let a = mix(a0, a1, u.y);
  let b = mix(b0, b1, u.y);
  let dx = mix(mix(ha.y - ha.x, ha.w - ha.z, u.y), mix(hb.y - hb.x, hb.w - hb.z, u.y), u.z) * du.x;
  let dy = mix(a1 - a0, b1 - b0, u.z) * du.y;
  let dz = (b - a) * du.z;
  return vec4f(mix(a, b, u.z) * 2.0 - 1.0, dx * 2.0, dy * 2.0, dz * 2.0);
}

// Leaves out this many of the finest layers of noise.
var<private> fewer: i32;

fn layers(p: vec3f, octaves: i32) -> f32 {
  var q = p;
  var sum = 0.0;
  var gain = 0.5;
  for (var i = 0; i < max(octaves - fewer, 1); i++) {
    sum += gain * value_noise(q);
    q = vec3f(1.6 * q.x + 1.2 * q.y, -1.2 * q.x + 1.6 * q.y, 2.0 * q.z) + vec3f(17.3, 9.1, 4.7);
    gain *= 0.5;
  }
  return sum;
}

// Exact value + 3D analytic gradient of `layers(p, octaves)`.
fn layers_grad(p: vec3f, octaves: i32) -> vec4f {
  var q = p;
  var sum = 0.0;
  var grad = vec3f(0.0);
  var gain = 0.5;
  // Track transpose of the cumulative 2x2 xy transform; z scales by 2^i.
  var jx = vec2f(1.0, 0.0);
  var jy = vec2f(0.0, 1.0);
  var jz = 1.0;
  for (var i = 0; i < max(octaves - fewer, 1); i++) {
    let ng = value_noise_grad(q);
    sum += gain * ng.x;
    grad += gain * vec3f(dot(jx, ng.yz), dot(jy, ng.yz), jz * ng.w);
    q = vec3f(1.6 * q.x + 1.2 * q.y, -1.2 * q.x + 1.6 * q.y, 2.0 * q.z) + vec3f(17.3, 9.1, 4.7);
    let nx = vec2f(1.6 * jx.x + 1.2 * jx.y, -1.2 * jx.x + 1.6 * jx.y);
    let ny = vec2f(1.6 * jy.x + 1.2 * jy.y, -1.2 * jy.x + 1.6 * jy.y);
    jx = nx;
    jy = ny;
    jz *= 2.0;
    gain *= 0.5;
  }
  return vec4f(sum, grad);
}

fn d_smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
  let inv = 1.0 / (e1 - e0);
  let t = clamp((x - e0) * inv, 0.0, 1.0);
  return 6.0 * t * (1.0 - t) * inv;
}

// Distance to the nearest and second nearest cell point, and that cell's number.
fn cells(p: vec3f) -> vec3f {
  let home = floor(p);
  var near = vec3f(8.0, 8.0, 0.0);
  for (var z = -1; z <= 1; z++) {
    for (var y = -1; y <= 1; y++) {
      for (var x = -1; x <= 1; x++) {
        let c = home + vec3f(f32(x), f32(y), f32(z));
        let q = c + vec3f(hash1(c), hash1(c + 31.0), hash1(c + 77.0));
        let d = distance(p, q);
        if (d < near.x) { near = vec3f(d, near.x, hash1(c + 113.0)); }
        else if (d < near.y) { near.y = d; }
      }
    }
  }
  return near;
}

// What a texture says about one point: how much of the second color, how much
// rougher, and how high the surface is (in units of the texture's scale).
struct Grain { accent: f32, rough: f32, height: f32, shade: f32 }

// Single-pass wood evaluation with exact 3D height gradient (3x fewer noise calls).
struct GrainGrad { g: Grain, d_height: vec3f }

fn wood_grad(p: vec3f) -> GrainGrad {
  let b_in = p * vec3f(0.35, 1.0, 1.0);
  let bend = vec2f(layers(b_in, 3), layers(b_in + 40.0, 3));
  let v = p.yz + vec2f(1.7, 3.1) + bend * 0.35;
  let r_len = max(length(v), 1e-6);
  let r = r_len * 2.6;
  let dr = vec3f(0.0, v.x, v.y) * (2.6 / r_len);
  let ring = fract(r);
  let s1 = smoothstep(0.35, 0.92, ring);
  let s2 = 1.0 - smoothstep(0.94, 1.0, ring);
  let late = s1 * s2;
  let d_late = (d_smoothstep(0.35, 0.92, ring) * s2 - s1 * d_smoothstep(0.94, 1.0, ring)) * dr;
  let fib = layers_grad(vec3f(p.x * 3.0, p.y * 90.0, p.z * 90.0), 3);
  let d_fib = fib.yzw * vec3f(3.0, 90.0, 90.0);
  let por = value_noise_grad(vec3f(p.x * 9.0, p.y * 130.0, p.z * 130.0));
  let pores = smoothstep(0.32, 0.55, por.x);
  let d_pores = d_smoothstep(0.32, 0.55, por.x) * por.yzw * vec3f(9.0, 130.0, 130.0);
  let tone = layers(p * 0.6 + 11.0, 2);
  let g = Grain(
    clamp(late * 0.7 + fib.x * 0.35 + pores * 0.35 + 0.1, 0.0, 1.0),
    fib.x * 0.12 + pores * 0.2,
    -pores * 0.012 - late * 0.004 + fib.x * 0.003,
    1.0 + tone * 0.18,
  );
  let dh = -d_pores * 0.012 - d_late * 0.004 + d_fib * 0.003;
  return GrainGrad(g, dh);
}

fn plank_seam_height(p: vec3f) -> f32 {
  let row = floor(p.x);
  let along = p.z / 9.0 + hash1(vec3f(row, 1.0, 5.0)) * 7.0;
  let edge = min(min(fract(p.x), 1.0 - fract(p.x)), min(fract(along), 1.0 - fract(along)) * 9.0);
  let gap = 1.0 - smoothstep(0.006, 0.02, edge);
  let round = 1.0 - smoothstep(0.0, 0.05, edge);
  return -gap * 0.05 - round * round * 0.012;
}

fn wood(p: vec3f) -> Grain {
  // Rings around a trunk that lies along x, bent by noise.
  let bend = vec2f(layers(p * vec3f(0.35, 1.0, 1.0), 3), layers(p * vec3f(0.35, 1.0, 1.0) + 40.0, 3));
  let r = length(p.yz + vec2f(1.7, 3.1) + bend * 0.35) * 2.6;
  let ring = fract(r);
  let late = smoothstep(0.35, 0.92, ring) * (1.0 - smoothstep(0.94, 1.0, ring));
  let fibers = layers(vec3f(p.x * 3.0, p.y * 90.0, p.z * 90.0), 3);
  let pores = smoothstep(0.32, 0.55, value_noise(vec3f(p.x * 9.0, p.y * 130.0, p.z * 130.0)));
  let tone = layers(p * 0.6 + 11.0, 2);
  return Grain(clamp(late * 0.7 + fibers * 0.35 + pores * 0.35 + 0.1, 0.0, 1.0),
               fibers * 0.12 + pores * 0.2, -pores * 0.012 - late * 0.004 + fibers * 0.003, 1.0 + tone * 0.18);
}

fn wood_rough(p: vec3f) -> Grain {
  // Fast mean-preserving wood for secondary bounce illumination (`care == ROUGHLY`),
  // avoiding high-frequency pore/fiber octaves that average out in diffuse bounces.
  let r = length(p.yz + vec2f(1.7, 3.1)) * 2.6;
  let ring = fract(r);
  let late = smoothstep(0.35, 0.92, ring) * (1.0 - smoothstep(0.94, 1.0, ring));
  let tone = value_noise(p * 0.6 + 11.0) * 0.5;
  return Grain(clamp(late * 0.7 + 0.14, 0.0, 1.0), 0.06, 0.0, 1.0 + tone * 0.18);
}

fn grain_at(kind: u32, p: vec3f, n: vec3f) -> Grain {
  if ((TEX_MASK & (1u << kind)) == 0u) { return Grain(0.0, 0.0, 0.0, 1.0); }
  if (kind == 1u && (TEX_MASK & (1u << 1u)) != 0u) {
    if (fewer > 0) { return wood_rough(p); }
    return wood(p);
  }
  if (kind == 2u && (TEX_MASK & (1u << 2u)) != 0u) { // marble
    let warp = vec3f(layers(p * 1.3, 4), layers(p * 1.3 + 21.0, 4), layers(p * 1.3 + 47.0, 4));
    let a = 1.0 - abs(layers(p * 1.1 + warp * 1.7, 5) * 2.2);
    let b = 1.0 - abs(layers(p * 2.9 + warp * 1.1 + 9.0, 4) * 2.4);
    let vein = pow(clamp(a, 0.0, 1.0), 14.0) + 0.45 * pow(clamp(b, 0.0, 1.0), 20.0);
    let cloud = layers(p * 0.8 + 3.0, 4) * 0.25 + 0.06;
    return Grain(clamp(vein * 0.8 + cloud, 0.0, 1.0), vein * 0.05, 0.0, 1.0);
  }
  if (kind == 3u && (TEX_MASK & (1u << 3u)) != 0u) { // concrete
    let blotch = layers(p * 1.5, 5);
    let fine = layers(p * 38.0, 3);
    let c = cells(p * 11.0);
    let holes = (1.0 - smoothstep(0.05, 0.16, c.x)) * step(0.72, c.z);
    return Grain(clamp(0.45 + blotch * 0.9 + holes * 0.5, 0.0, 1.0), fine * 0.12, fine * 0.004 + blotch * 0.004 - holes * 0.02, 1.0 - holes * 0.35);
  }
  if (kind == 4u && (TEX_MASK & (1u << 4u)) != 0u) { // brushed
    let lines = layers(vec3f(p.x * 1.2, p.y * 160.0, p.z * 160.0), 3);
    return Grain(clamp(0.5 + lines, 0.0, 1.0), lines * 0.25, lines * 0.0016, 1.0);
  }
  if (kind == 5u && (TEX_MASK & (1u << 5u)) != 0u) { // weave
    let q = select(select(p.xz, p.xy, abs(n.z) > 0.6), p.zy, abs(n.x) > 0.6);
    let cell = floor(q);
    let f = fract(q) - 0.5;
    let over = (i32(cell.x) + i32(cell.y)) % 2 == 0;
    let along = select(f.yx, f, over);
    let thread = sqrt(max(0.0, 1.0 - 3.6 * along.y * along.y)) * (0.75 + 0.25 * cos(along.x * PI));
    let tint = hash1(vec3f(select(cell.x, cell.y, over), select(3.0, 7.0, over), 0.0));
    return Grain(clamp(1.0 - thread * 0.8 + tint * 0.35, 0.0, 1.0), 0.0, thread * 0.35, 0.72 + 0.28 * thread + tint * 0.08);
  }
  if (kind == 6u && (TEX_MASK & (1u << 6u)) != 0u) { // leather
    let c = cells(p + vec3f(layers(p * 0.5, 2)));
    let crack = 1.0 - smoothstep(0.02, 0.3, c.y - c.x);
    let fine = layers(p * 6.0, 2);
    return Grain(clamp(crack * 0.8 + fine * 0.3, 0.0, 1.0), crack * 0.2 - c.z * 0.05, -crack * 0.12 + fine * 0.02, 1.0 + layers(p * 0.05, 3) * 0.3);
  }
  if (kind == 7u && (TEX_MASK & (1u << 7u)) != 0u) { // ripples
    return Grain(0.0, 0.0, layers(p * vec3f(1.0, 0.0, 1.4), 4) * 0.10, 1.0);
  }
  if (kind == 8u && (TEX_MASK & (1u << 8u)) != 0u) { // terrazzo
    let c = cells(p + vec3f(layers(p * 1.5, 2) * 0.35));
    let chip = smoothstep(0.04, 0.09, c.y - c.x) * step(0.35, c.z);
    return Grain(chip * smoothstep(0.55, 1.0, c.z), 0.0, 0.0, mix(1.0, 0.45 + 0.9 * fract(c.z * 7.7), chip));
  }
  if (kind == 9u && (TEX_MASK & (1u << 9u)) != 0u) { // plaster
    let n1 = layers(p * 1.3, 4);
    let n2 = layers(p * 9.0, 3);
    return Grain(clamp(0.5 + n1, 0.0, 1.0), 0.0, n1 * 0.035 + n2 * 0.006, 1.0);
  }
  if (kind == 10u && (TEX_MASK & (1u << 10u)) != 0u) { // hammered
    let c = cells(p);
    return Grain(clamp(c.x * 0.6, 0.0, 1.0), 0.0, min(c.x * c.x, 0.5) * 0.30, 1.0);
  }
  if (kind == 11u && (TEX_MASK & (1u << 11u)) != 0u) { // planks, long along z
    let row = floor(p.x);
    let along = p.z / 9.0 + hash1(vec3f(row, 1.0, 5.0)) * 7.0;
    let board = vec3f(row, floor(along), 2.0);
    let id = hash1(board);
    let edge = min(min(fract(p.x), 1.0 - fract(p.x)), min(fract(along), 1.0 - fract(along)) * 9.0);
    let gap = 1.0 - smoothstep(0.006, 0.02, edge);
    let round = 1.0 - smoothstep(0.0, 0.05, edge);
    var g = wood_rough(vec3f(p.z * 0.9 + id * 31.0, p.y + id * 13.0, fract(p.x) + id * 57.0));
    if (fewer == 0) {
      g = wood(vec3f(p.z * 0.9 + id * 31.0, p.y + id * 13.0, fract(p.x) + id * 57.0));
    }
    g.shade *= (0.82 + 0.36 * hash1(board + 9.0)) * (1.0 - gap * 0.85);
    g.height = g.height * 0.7 - gap * 0.05 - round * round * 0.012;
    g.rough += gap * 0.4;
    return g;
  }
  if (kind == 12u && (TEX_MASK & (1u << 12u)) != 0u) { // tiles
    let q = select(select(p.xz, p.xy, abs(n.z) > 0.6), p.zy, abs(n.x) > 0.6);
    let cell = floor(q);
    let f = abs(fract(q) - 0.5);
    let edge = 0.5 - max(f.x, f.y);
    let grout = 1.0 - smoothstep(0.012, 0.022, edge);
    let pillow = smoothstep(0.02, 0.09, edge);
    let id = hash1(vec3f(cell, 3.0));
    let wave = layers(vec3f(q * 1.3, id * 20.0), 2);
    return Grain(grout, grout * 0.75, pillow * 0.03 - grout * 0.03 + wave * 0.012, 0.93 + id * 0.1);
  }
  return Grain(0.0, 0.0, 0.0, 1.0);
}

fn texel(picture: vec4u, x: i32, y: i32) -> vec4f {
  let at = vec2u(clamp(vec2i(x, y), vec2i(0), vec2i(picture.yz) - 1));
  return unpack4x8unorm(texels[picture.x + at.y * picture.y + at.x]);
}

// The numbers in a picture at `uv`, just as they are stored.
fn numbers_at(picture: vec4u, uv: vec2f) -> vec4f {
  let p = uv * vec2f(picture.yz) - 0.5;
  let i = vec2i(floor(p));
  let f = p - floor(p);
  let c = mix(mix(texel(picture, i.x, i.y), texel(picture, i.x + 1, i.y), f.x),
              mix(texel(picture, i.x, i.y + 1), texel(picture, i.x + 1, i.y + 1), f.x), f.y);
  return c;
}

// The picture at `uv` in linear light, with its opacity in w. Pictures are
// stored with premultiplied alpha.
fn picture_at(picture: vec4u, uv: vec2f) -> vec4f {
  let c = numbers_at(picture, uv);
  return vec4f(to_linear(c.rgb / max(c.a, 1e-4)), c.a);
}

fn to_linear(c: vec3f) -> vec3f {
  return select(pow((max(c, vec3f(0.0)) + 0.055) / 1.055, vec3f(2.4)), c / 12.92, c <= vec3f(0.04045));
}

// ---------------------------------------------------------------- surfaces

struct Point {
  position: vec3f,
  flat_normal: vec3f,    // of the triangle, on the side the ray came from
  normal: vec3f,         // for shading
  uv: vec2f,
  inside: bool,          // the ray hit the surface from within
  surface: u32,
  color: vec3f,
  opacity: f32,
  roughness: f32,
  metal: f32,
}

// Pictures of models start over outside 0 to 1.
fn repeated(uv: vec2f) -> vec2f {
  return select(uv - floor(uv), uv, clamp(uv, vec2f(0.0), vec2f(1.0)) == uv);
}

fn to_world(thing: Thing, v: vec4f) -> vec3f {
  return vec3f(dot(thing.x, v), dot(thing.y, v), dot(thing.z, v));
}

// How closely a surface is looked at. What only lights up something else needs
// no scratches, and a shadow or a walk below the surface needs no colors.
const CLOSELY = 0u;
const ROUGHLY = 1u;
const SHAPE = 2u;

fn point_at(hit: Hit, origin: vec3f, direction: vec3f, care: u32) -> Point {
  let thing = things[hit.thing];
  let base = thing.first_index + hit.triangle * 3u;
  let a = corners[thing.first_vertex + indices[base]];
  let b = corners[thing.first_vertex + indices[base + 1u]];
  let c = corners[thing.first_vertex + indices[base + 2u]];
  let w = vec3f(1.0 - hit.bary.x - hit.bary.y, hit.bary);
  let local = a.position * w.x + b.position * w.y + c.position * w.z;
  let flat = normalize(cross(b.position - a.position, c.position - a.position));
  var smooth_n = normalize(a.normal * w.x + b.normal * w.y + c.normal * w.z);

  var p: Point;
  p.surface = thing.surface;
  let s = surfaces[thing.surface];
  p.uv = vec2f(a.u, a.v) * w.x + vec2f(b.u, b.v) * w.y + vec2f(c.u, c.v) * w.z;
  if (HAS_MODEL && (s.flags & FLAG_MODEL) != 0u) { p.uv = repeated(p.uv); }
  p.position = to_world(thing, vec4f(local, 1.0));
  p.flat_normal = to_world(thing, vec4f(flat, 0.0));
  p.inside = dot(p.flat_normal, direction) > 0.0;

  var color = s.color;
  p.opacity = 1.0;
  if ((s.flags & FLAG_PICTURE) != 0u) {
    let drawn = picture_at(s.picture, p.uv);
    color = drawn.rgb * select(vec3f(1.0), s.color, HAS_MODEL && (s.flags & FLAG_MODEL) != 0u);
    p.opacity = drawn.a;
  }
  var brightest = 1.0;
  if (HAS_GROUND && (s.flags & FLAG_GROUND) != 0u && care != SHAPE) {
    // What the picture shows here, seen from where it was taken. The floor is
    // lit by the same picture, so without shadows it looks just like it.
    color = sky_light(normalize(p.position - view.place.xyz)) * view.ground.rgb;
    brightest = 3.0;
  }
  var roughness = s.roughness;
  p.metal = s.metal;
  if (HAS_ROUGH_MAP && s.rough.y != 0u && care != SHAPE) {
    let found = numbers_at(s.rough, p.uv);
    roughness *= found.g;
    p.metal *= found.b;
  }
  if (HAS_RELIEF && s.relief.y != 0u && care == CLOSELY) {
    let along = vec2f(b.u - a.u, b.v - a.v);
    let across = vec2f(c.u - a.u, c.v - a.v);
    let turned = along.x * across.y - across.x * along.y;
    if (abs(turned) > 1e-14) {
      // The directions where the picture's x and y grow.
      let ab = b.position - a.position;
      let ac = c.position - a.position;
      let right = (ab * across.y - ac * along.y) * sign(turned);
      let down = (ac * along.x - ab * across.x) * sign(turned);
      let t = normalize(right - smooth_n * dot(right, smooth_n));
      let up = cross(smooth_n, t);
      let hand = select(1.0, -1.0, dot(up, down) > 0.0);
      let slope = (numbers_at(s.relief, p.uv).xyz * 2.0 - 1.0) * vec3f(vec2f(bitcast<f32>(s.relief.w)), 1.0);
      smooth_n = normalize(t * slope.x + up * hand * slope.y + smooth_n * max(slope.z, 0.02));
    }
  }
  fewer = select(0, 2, care == ROUGHLY);
  if (TEX_MASK != 0u && s.texture != 0u && care != SHAPE) {
    let q = local / s.scale;
    let want_bump = s.bump > 0.0 && care == CLOSELY;
    const ANALYTIC_MASK: u32 = (1u << 1u) | (1u << 4u) | (1u << 7u) | (1u << 9u) | (1u << 11u);
    if (want_bump && (TEX_MASK & ANALYTIC_MASK) != 0u && (ANALYTIC_MASK & (1u << s.texture)) != 0u) {
      var grain: Grain;
      var dh = vec3f(0.0);
      if (s.texture == 1u && (TEX_MASK & (1u << 1u)) != 0u) {
        let wg = wood_grad(q);
        grain = wg.g;
        dh = wg.d_height;
      } else if (s.texture == 4u && (TEX_MASK & (1u << 4u)) != 0u) {
        let lg = layers_grad(vec3f(q.x * 1.2, q.y * 160.0, q.z * 160.0), 3);
        grain = Grain(clamp(0.5 + lg.x, 0.0, 1.0), lg.x * 0.25, lg.x * 0.0016, 1.0);
        dh = lg.yzw * vec3f(1.2, 160.0, 160.0) * 0.0016;
      } else if (s.texture == 7u && (TEX_MASK & (1u << 7u)) != 0u) {
        let lg = layers_grad(q * vec3f(1.0, 0.0, 1.4), 4);
        grain = Grain(0.0, 0.0, lg.x * 0.10, 1.0);
        dh = lg.yzw * vec3f(1.0, 0.0, 1.4) * 0.10;
      } else if (s.texture == 9u && (TEX_MASK & (1u << 9u)) != 0u) {
        let lg1 = layers_grad(q * 1.3, 4);
        let lg2 = layers_grad(q * 9.0, 3);
        grain = Grain(clamp(0.5 + lg1.x, 0.0, 1.0), 0.0, lg1.x * 0.035 + lg2.x * 0.006, 1.0);
        dh = lg1.yzw * (1.3 * 0.035) + lg2.yzw * (9.0 * 0.006);
      } else if (s.texture == 11u && (TEX_MASK & (1u << 11u)) != 0u) { // 11u: planks
        let row = floor(q.x);
        let along = q.z / 9.0 + hash1(vec3f(row, 1.0, 5.0)) * 7.0;
        let board = vec3f(row, floor(along), 2.0);
        let id = hash1(board);
        let edge = min(min(fract(q.x), 1.0 - fract(q.x)), min(fract(along), 1.0 - fract(along)) * 9.0);
        let gap = 1.0 - smoothstep(0.006, 0.02, edge);
        let round = 1.0 - smoothstep(0.0, 0.05, edge);
        let wp = vec3f(q.z * 0.9 + id * 31.0, q.y + id * 13.0, fract(q.x) + id * 57.0);
        let wg = wood_grad(wp);
        grain = wg.g;
        grain.shade *= (0.82 + 0.36 * hash1(board + 9.0)) * (1.0 - gap * 0.85);
        let seam0 = -gap * 0.05 - round * round * 0.012;
        grain.height = grain.height * 0.7 + seam0;
        grain.rough += gap * 0.4;
        // Wood gradient mapped back from (z*0.9, y, x) to (x, y, z):
        let dw_q = vec3f(wg.d_height.z, wg.d_height.y, wg.d_height.x * 0.9) * 0.7;
        let side = normalize(select(cross(smooth_n, vec3f(0.0, 1.0, 0.0)), vec3f(1.0, 0.0, 0.0), abs(smooth_n.y) > 0.9));
        let other = cross(smooth_n, side);
        var du = dot(dw_q, side);
        var dv = dot(dw_q, other);
        if (edge < 0.06) {
          let e = 0.004;
          du += (plank_seam_height(q + side * e) - seam0) / e;
          dv += (plank_seam_height(q + other * e) - seam0) / e;
        }
        color = mix(color, s.accent, grain.accent) * grain.shade;
        roughness += grain.rough;
        smooth_n = normalize(smooth_n - s.bump * (side * du + other * dv));
        dh = vec3f(0.0); // already applied
      }
      if (s.texture != 11u) {
        color = mix(color, s.accent, grain.accent) * grain.shade;
        roughness += grain.rough;
        let side = normalize(select(cross(smooth_n, vec3f(0.0, 1.0, 0.0)), vec3f(1.0, 0.0, 0.0), abs(smooth_n.y) > 0.9));
        let other = cross(smooth_n, side);
        let du = dot(dh, side);
        let dv = dot(dh, other);
        smooth_n = normalize(smooth_n - s.bump * (side * du + other * dv));
      }
    } else {
      let grain = grain_at(s.texture, q, smooth_n);
      color = mix(color, s.accent, grain.accent) * grain.shade;
      roughness += grain.rough;
      if (want_bump && (TEX_MASK & (~ANALYTIC_MASK)) != 0u) {
        // Tilt the normal by the slope of the texture.
        let e = 0.004 * select(1.0, 6.0, s.texture == 5u || s.texture == 6u || s.texture == 10u);
        let side = normalize(select(cross(smooth_n, vec3f(0.0, 1.0, 0.0)), vec3f(1.0, 0.0, 0.0), abs(smooth_n.y) > 0.9));
        let other = cross(smooth_n, side);
        let du = (grain_at(s.texture, q + side * e, smooth_n).height - grain.height) / e;
        let dv = (grain_at(s.texture, q + other * e, smooth_n).height - grain.height) / e;
        smooth_n = normalize(smooth_n - s.bump * (side * du + other * dv));
      }
    }
  }
  if (HAS_WEAR && s.wear > 0.0 && care == CLOSELY) {
    // Fingerprints and polish: soft blotches with a few finer smears.
    let q = p.position * 7.0;
    let smudge = layers(q, 3) * 0.7 + layers(q * vec3f(9.0, 3.0, 9.0) + 5.0, 2) * 0.3;
    roughness *= 1.0 + smudge * s.wear * 1.6;
    roughness += max(smudge, 0.0) * s.wear * 0.06;
  }
  p.color = clamp(color, vec3f(0.0), vec3f(brightest));
  p.roughness = clamp(roughness, 0.0, 1.0);

  p.normal = to_world(thing, vec4f(smooth_n, 0.0));
  if (p.inside) {
    p.flat_normal = -p.flat_normal;
    p.normal = -p.normal;
  }
  // Interpolated normals can point away from the viewer near an outline.
  let facing = dot(p.normal, direction);
  if (facing > -0.02) {
    p.normal = normalize(p.normal - direction * (facing + 0.02));
  }
  // The relief can tilt a mirror so far that it reflects what is below its own
  // surface. Tilt it back until it sees along the surface.
  let mirrored = reflect(direction, p.normal);
  let above = dot(mirrored, p.flat_normal);
  if (above < 0.01) {
    p.normal = normalize(normalize(mirrored + p.flat_normal * (0.01 - above)) - direction);
  }
  return p;
}

// Lightweight geometry-only surface query for shadow transmission (`open_way`)
// and subsurface exit (`wander`), avoiding inlining procedural textures/bump.
fn point_shape(hit: Hit, direction: vec3f) -> Point {
  let thing = things[hit.thing];
  let base = thing.first_index + hit.triangle * 3u;
  let a = corners[thing.first_vertex + indices[base]];
  let b = corners[thing.first_vertex + indices[base + 1u]];
  let c = corners[thing.first_vertex + indices[base + 2u]];
  let w = vec3f(1.0 - hit.bary.x - hit.bary.y, hit.bary);
  let local = a.position * w.x + b.position * w.y + c.position * w.z;
  let flat = normalize(cross(b.position - a.position, c.position - a.position));
  let smooth_n = normalize(a.normal * w.x + b.normal * w.y + c.normal * w.z);

  var p: Point;
  p.surface = thing.surface;
  let s = surfaces[thing.surface];
  p.uv = vec2f(a.u, a.v) * w.x + vec2f(b.u, b.v) * w.y + vec2f(c.u, c.v) * w.z;
  if ((s.flags & FLAG_MODEL) != 0u) { p.uv = repeated(p.uv); }
  p.position = to_world(thing, vec4f(local, 1.0));
  p.flat_normal = to_world(thing, vec4f(flat, 0.0));
  p.inside = dot(p.flat_normal, direction) > 0.0;
  p.opacity = 1.0;
  if ((s.flags & FLAG_PICTURE) != 0u) {
    p.opacity = numbers_at(s.picture, p.uv).a;
  }
  p.normal = to_world(thing, vec4f(smooth_n, 0.0));
  if (p.inside) {
    p.flat_normal = -p.flat_normal;
    p.normal = -p.normal;
  }
  let facing = dot(p.normal, direction);
  if (facing > -0.02) {
    p.normal = normalize(p.normal - direction * (facing + 0.02));
  }
  let mirrored = reflect(direction, p.normal);
  let above = dot(mirrored, p.flat_normal);
  if (above < 0.01) {
    p.normal = normalize(normalize(mirrored + p.flat_normal * (0.01 - above)) - direction);
  }
  return p;
}

// Steps off the surface far enough that the next ray does not hit it again.
fn leave(position: vec3f, normal: vec3f) -> vec3f {
  let size = max(max(abs(position.x), abs(position.y)), max(abs(position.z), 0.05));
  return position + normal * size * 3e-5;
}

// ---------------------------------------------------------------- reflection

fn frame_of(n: vec3f) -> mat3x3f {
  let s = select(-1.0, 1.0, n.z >= 0.0);
  let a = -1.0 / (s + n.z);
  let b = n.x * n.y * a;
  return mat3x3f(vec3f(1.0 + s * n.x * n.x * a, s * b, -s * n.x), vec3f(b, s + n.y * n.y * a, -n.y), n);
}

fn fresnel(cosine: f32, ratio: f32) -> f32 {
  // `ratio` is the index of refraction on the far side over the near side.
  let g2 = ratio * ratio - 1.0 + cosine * cosine;
  if (g2 <= 0.0) { return 1.0; }
  let g = sqrt(g2);
  let a = (g - cosine) / (g + cosine);
  let b = (cosine * (g + cosine) - 1.0) / (cosine * (g - cosine) + 1.0);
  return 0.5 * a * a * (1.0 + b * b);
}

fn ggx(nh: f32, alpha: f32) -> f32 {
  let a2 = alpha * alpha;
  let d = nh * nh * (a2 - 1.0) + 1.0;
  return a2 / (PI * d * d);
}

fn smith(nl: f32, nv: f32, alpha: f32) -> f32 {
  // The joint masking term, divided by 4 nl nv.
  let a2 = alpha * alpha;
  let v = nl * sqrt(nv * nv * (1.0 - a2) + a2);
  let l = nv * sqrt(nl * nl * (1.0 - a2) + a2);
  return 0.5 / max(v + l, 1e-7);
}

// Share of light that a rough mirror reflects: x for its color, y for white.
// A fit from MaterialX.
fn mirror_share(nv: f32, alpha: f32) -> vec2f {
  let x = nv; let y = alpha; let x2 = x * x; let y2 = y * y;
  let r = vec4f(0.1003, 0.9345, 1.0, 1.0) + vec4f(-0.6303, -2.323, -1.765, 0.2281) * x
    + vec4f(9.748, 2.229, 8.263, 15.94) * y + vec4f(-2.038, -3.748, 11.53, -55.83) * x * y
    + vec4f(29.34, 1.424, 28.96, 13.08) * x2 + vec4f(-8.245, -0.7684, -7.507, 41.26) * y2
    + vec4f(-26.44, 1.436, -36.11, 54.9) * x2 * y + vec4f(19.99, 0.2913, 15.86, 300.2) * x * y2
    + vec4f(-5.448, 0.6286, 33.37, -285.1) * x2 * y2;
  return clamp(r.xy / r.zw, vec2f(0.0), vec2f(1.0));
}

// Rough diffuse reflection that keeps its energy (EON, Portsmouth et al.).
fn chalk(color: vec3f, r: f32, wi: vec3f, wo: vec3f) -> vec3f {
  let c1 = 0.5 - 2.0 / (3.0 * PI);
  let c2 = 2.0 / 3.0 - 28.0 / (15.0 * PI);
  let s = dot(wi, wo) - wi.z * wo.z;
  let st = select(s, s / max(max(wi.z, wo.z), 1e-6), s > 0.0);
  let af = 1.0 / (1.0 + c1 * r);
  let single = color / PI * af * (1.0 + r * st);
  let m = vec2f(1.0 - wi.z, 1.0 - wo.z);
  let g = m * (0.0571085289 + m * (0.491881867 + m * (-0.332181442 + m * 0.0714429953)));
  let e = (1.0 + r * g) * af;
  let mean = af * (1.0 + c2 * r);
  let deep = color * color * mean / (vec3f(1.0) - color * (1.0 - mean));
  return single + deep / PI * max(1e-7, 1.0 - e.x) * max(1e-7, 1.0 - e.y) / max(1e-7, 1.0 - mean);
}

// Everything needed to evaluate a surface seen from one direction.
struct Look {
  axes: mat3x3f,
  wo: vec3f,             // toward the viewer, in the surface's own axes
  color: vec3f,          // of the diffuse part
  shine: vec3f,          // reflection straight on
  edge: f32,             // reflection at a grazing angle
  alpha: f32,
  boost: vec3f,          // light that bounces more than once between bumps
  body: f32,             // share of light that gets past the reflection
  coat: f32,
  coat_shine: f32,
  fuzz: f32,
  rough: f32,
  clear: f32,
  // Chances of following the coat, the reflection, and the diffuse part.
  chance: vec3f,
}

fn look_at(p: Point, s: Surface, direction: vec3f) -> Look {
  var l: Look;
  l.axes = frame_of(p.normal);
  l.wo = -direction * l.axes;
  l.wo.z = max(l.wo.z, 1e-4);
  l.rough = p.roughness;
  l.alpha = max(p.roughness * p.roughness, 0.0012);
  l.clear = s.clear * (1.0 - p.metal);
  let f0 = pow((s.bend - 1.0) / (s.bend + 1.0), 2.0);
  l.shine = mix(vec3f(f0), p.color, p.metal);
  // Without any bend there is no reflection at all.
  l.edge = select(0.0, 1.0, s.bend > 1.0 || p.metal > 0.0);
  l.color = p.color * (1.0 - p.metal);
  l.fuzz = s.fuzz;
  let share = mirror_share(l.wo.z, l.alpha);
  let total = max(share.x + share.y, 0.05);
  l.boost = 1.0 + l.shine * (1.0 - total) / total;
  let reflected = (l.shine * share.x + l.edge * share.y) * l.boost;
  l.body = 1.0 - clamp(max(reflected.r, max(reflected.g, reflected.b)), 0.0, 1.0) * (1.0 - p.metal) - p.metal;
  l.coat = s.coat;
  l.coat_shine = s.coat * fresnel(l.wo.z, 1.5);
  let under = 1.0 - l.coat_shine;
  let a = l.coat_shine;
  let b = under * luminance(reflected);
  let c = under * (max(l.body, 0.0) * luminance(l.color) + l.fuzz * 0.2);
  let sum = max(a + b + c, 1e-5);
  l.chance = vec3f(a, b, c) / sum;
  // Never leave out a part that can matter for some direction.
  l.chance = max(l.chance, vec3f(select(0.0, 0.05, s.coat > 0.0), 0.05, select(0.0, 0.05, c > 0.0)));
  l.chance /= l.chance.x + l.chance.y + l.chance.z;
  return l;
}

fn top_of(c: vec3f) -> f32 { return max(c.r, max(c.g, c.b)); }

fn luminance(c: vec3f) -> f32 { return dot(c, vec3f(0.2126, 0.7152, 0.0722)); }

const COAT_ALPHA = 0.002;

fn mirror_chance(wo: vec3f, h: vec3f, alpha: f32) -> f32 {
  // Of sampling the reflection about `h` from the visible normals.
  let t = sqrt(alpha * alpha * dot(wo.xy, wo.xy) + wo.z * wo.z);
  return ggx(h.z, alpha) / (2.0 * (wo.z + t));
}

// Reflected light times the cosine (xyz), and the chance of sampling `wi` (w).
fn reflect_at(l: Look, wi: vec3f) -> vec4f {
  if (wi.z <= 0.0) { return vec4f(0.0); }
  let h = normalize(l.wo + wi);
  let vh = max(dot(l.wo, h), 0.0);
  var value = vec3f(0.0);
  var chance = 0.0;

  let schlick = pow(1.0 - vh, 5.0);
  let f = l.shine + (vec3f(l.edge) - l.shine) * schlick;
  let mirror = ggx(h.z, l.alpha) * smith(wi.z, l.wo.z, l.alpha);
  value += f * mirror * l.boost;
  chance += l.chance.y * mirror_chance(l.wo, h, l.alpha);

  value += chalk(l.color * (1.0 - l.clear), l.rough, wi, l.wo) * max(l.body, 0.0);
  if (HAS_FUZZ && l.fuzz > 0.0) {
    // Fibers scatter most at grazing angles (Charlie).
    let sine = sqrt(max(0.0, 1.0 - h.z * h.z));
    let d = (2.0 + 1.0 / 0.35) * pow(sine, 1.0 / 0.35) / (2.0 * PI);
    value += l.fuzz * mix(vec3f(0.35), l.color * 3.0, 0.7) * d / (4.0 * (wi.z + l.wo.z - wi.z * l.wo.z));
  }
  chance += l.chance.z * wi.z / PI;

  if (HAS_COAT && l.coat > 0.0) {
    value *= 1.0 - l.coat_shine;
    value += vec3f(l.coat * fresnel(vh, 1.5) * ggx(h.z, COAT_ALPHA) * smith(wi.z, l.wo.z, COAT_ALPHA));
    chance += l.chance.x * mirror_chance(l.wo, h, COAT_ALPHA);
  }
  return vec4f(value * wi.z, chance);
}

fn visible_normal(wo: vec3f, alpha: f32, u: vec2f) -> vec3f {
  // Dupuy and Benyoub 2023.
  let v = normalize(vec3f(wo.xy * alpha, wo.z));
  let phi = 2.0 * PI * u.x;
  let z = (1.0 - u.y) * (1.0 + v.z) - v.z;
  let r = sqrt(clamp(1.0 - z * z, 0.0, 1.0));
  let h = vec3f(r * cos(phi), r * sin(phi), z) + v;
  return normalize(vec3f(h.xy * alpha, max(h.z, 1e-6)));
}

fn cosine_direction(u: vec2f) -> vec3f {
  let r = sqrt(u.x);
  let phi = 2.0 * PI * u.y;
  return vec3f(r * cos(phi), r * sin(phi), sqrt(max(0.0, 1.0 - u.x)));
}

fn pick_direction(l: Look) -> vec3f {
  let which = random2();
  let u = random2();
  if (which.x < l.chance.x) {
    return reflect(-l.wo, visible_normal(l.wo, COAT_ALPHA, u));
  }
  if (which.x < l.chance.x + l.chance.y) {
    return reflect(-l.wo, visible_normal(l.wo, l.alpha, u));
  }
  return cosine_direction(u);
}

// ---------------------------------------------------------------- lights

fn sky_uv(d: vec3f) -> vec2f {
  // Straight up has no compass direction, and any will do.
  let north = select(-d.z, 1.0, d.x == 0.0 && d.z == 0.0);
  return vec2f(atan2(d.x, north) / (2.0 * PI) + 0.5, acos(clamp(d.y, -1.0, 1.0)) / PI);
}

fn sky_light(d: vec3f) -> vec3f {
  let size = vec2i(view.sky.xy);
  let p = sky_uv(d) * view.sky.xy - 0.5;
  let i = vec2i(floor(p));
  let f = p - floor(p);
  let x0 = (i.x + size.x) % size.x;
  let x1 = (i.x + 1 + size.x) % size.x;
  let y0 = clamp(i.y, 0, size.y - 1) * size.x;
  let y1 = clamp(i.y + 1, 0, size.y - 1) * size.x;
  return mix(mix(sky[y0 + x0].rgb, sky[y0 + x1].rgb, f.x), mix(sky[y1 + x0].rgb, sky[y1 + x1].rgb, f.x), f.y);
}

// After the pixels come the running totals used for picking a direction: one
// row for the rows, in w of the first column, and one per row in w.
fn sky_chance(d: vec3f) -> f32 {
  let uv = sky_uv(d);
  let size = vec2u(view.sky.xy);
  let at = min(vec2u(uv * view.sky.xy), size - 1u);
  let cell = sky[size.x * size.y + at.y * size.x + at.x].x;
  let sine = max(sin(uv.y * PI), 1e-4);
  return cell * view.sky.x * view.sky.y / (2.0 * PI * PI * sine);
}

fn pick_sky(u: vec2f) -> vec3f {
  let size = vec2u(view.sky.xy);
  let base = size.x * size.y;
  // Rows: the running total sits in z of each row's first cell.
  var low = 0u;
  var high = size.y - 1u;
  while (low < high) {
    let middle = (low + high) / 2u;
    if (sky[base + middle * size.x].z < u.y) { low = middle + 1u; } else { high = middle; }
  }
  let row = low;
  let before = select(sky[base + (max(row, 1u) - 1u) * size.x].z, 0.0, row == 0u);
  let fy = clamp((u.y - before) / max(sky[base + row * size.x].z - before, 1e-9), 0.0, 1.0);
  low = 0u;
  high = size.x - 1u;
  while (low < high) {
    let middle = (low + high) / 2u;
    if (sky[base + row * size.x + middle].y < u.x) { low = middle + 1u; } else { high = middle; }
  }
  let left = select(sky[base + row * size.x + max(low, 1u) - 1u].y, 0.0, low == 0u);
  let fx = clamp((u.x - left) / max(sky[base + row * size.x + low].y - left, 1e-9), 0.0, 1.0);
  let phi = ((f32(low) + fx) / view.sky.x - 0.5) * 2.0 * PI;
  let theta = (f32(row) + fy) / view.sky.y * PI;
  return vec3f(sin(theta) * sin(phi), cos(theta), -sin(theta) * cos(phi));
}

fn balance(a: f32, b: f32) -> f32 {
  return a * a / max(a * a + b * b, 1e-20);
}

// One direction toward a light. `chance` is 0 when there is nothing to gain.
struct Aim { direction: vec3f, far: f32, light: vec3f, chance: f32 }

fn aim(from_: vec3f) -> Aim {
  let u = random2();
  let which = random2().x;
  var out: Aim;
  if (HAS_SKY && which < view.sky.z) {
    out.direction = pick_sky(u);
    out.far = FAR;
    out.light = sky_light(out.direction);
    out.chance = sky_chance(out.direction) * view.sky.z;
    return out;
  }
  if (view.lamps == 0u) { return out; }
  let pick = (which - view.sky.z) / max(1.0 - view.sky.z, 1e-6);
  var low = 0u;
  var high = view.lamps - 1u;
  while (low < high) {
    let middle = (low + high) / 2u;
    if (lamps[middle].share < pick) { low = middle + 1u; } else { high = middle; }
  }
  let lamp = lamps[low];
  let r = sqrt(u.x);
  let w = vec2f(1.0 - r, r * u.y);
  let at = lamp.a + lamp.ab * w.x + lamp.ac * w.y;
  let to = at - from_;
  let d2 = dot(to, to);
  let d = sqrt(d2);
  out.direction = to / d;
  let n = cross(lamp.ab, lamp.ac) / (2.0 * lamp.area);
  let cosine = -dot(n, out.direction);
  if (cosine <= 1e-4) { return out; }
  out.far = d * 0.9995;
  out.light = lamp.glow;
  let thing = things[lamp.thing];
  let s = surfaces[thing.surface];
  let model = (s.flags & FLAG_MODEL) != 0u;
  let picture = select(s.picture, s.light, model);
  if (picture.y != 0u) {
    let base = thing.first_index + (low - thing.first_lamp) * 3u;
    let a = corners[thing.first_vertex + indices[base]];
    let b = corners[thing.first_vertex + indices[base + 1u]];
    let c = corners[thing.first_vertex + indices[base + 2u]];
    var uv = vec2f(a.u, a.v) * (1.0 - w.x - w.y) + vec2f(b.u, b.v) * w.x + vec2f(c.u, c.v) * w.y;
    if (model) { uv = repeated(uv); }
    let drawn = picture_at(picture, uv);
    out.light *= drawn.rgb * drawn.a;
  }
  out.chance = (1.0 - view.sky.z) * lamp.chance * d2 / (lamp.area * cosine);
  return out;
}

fn sun_direction() -> vec3f {
  let u = random2();
  let c = mix(1.0, view.sun.w, u.x);
  let s = sqrt(max(0.0, 1.0 - c * c));
  let phi = 2.0 * PI * u.y;
  return frame_of(view.sun.xyz) * vec3f(s * cos(phi), s * sin(phi), c);
}

fn hits_thin_box(origin: vec3f, direction: vec3f, far: f32) -> bool {
  // Fast slab test against the union AABB of all SEES_THIN instances.
  let safe_d = select(direction, vec3f(1e-20), abs(direction) < vec3f(1e-20));
  let inv = 1.0 / safe_d;
  let t0 = (view.thin_min.xyz - origin) * inv;
  let t1 = (view.thin_max.xyz - origin) * inv;
  let tmin = min(t0, t1);
  let tmax = max(t0, t1);
  let enter = max(max(tmin.x, tmin.y), max(tmin.z, 0.0));
  let exit = min(min(tmax.x, tmax.y), min(tmax.z, far));
  return exit >= enter;
}

// How much light gets from `origin` to a light, through glass if need be.
fn open_way(origin: vec3f, direction: vec3f, far: f32) -> vec3f {
  if (blocked(origin, direction, far)) { return vec3f(0.0); }
  if (!HAS_THIN || view.thin == 0u) { return vec3f(1.0); }
  if (!hits_thin_box(origin, direction, far)) { return vec3f(1.0); }
  var pass_ = vec3f(1.0);
  var at = origin;
  var left = far;
  for (var i = 0; i < 6; i++) {
    let hit = closest(at, direction, left, SEES_THIN);
    if (hit.t < 0.0) { return pass_; }
    let p = point_shape(hit, direction);
    let s = surfaces[p.surface];
    let glass = s.clear * (1.0 - fresnel(abs(dot(p.normal, direction)), s.bend));
    if (p.inside) { pass_ *= exp(-s.absorb * hit.t); }
    pass_ *= mix(1.0, glass, p.opacity);
    if (max(pass_.r, max(pass_.g, pass_.b)) < 0.002) { return vec3f(0.0); }
    at = leave(p.position, -p.flat_normal);
    left -= hit.t;
  }
  return pass_;
}

// ---------------------------------------------------------------- paths

fn clamp_light(c: vec3f, bounce: u32) -> vec3f {
  // A rare path that finds a tiny bright spot would leave a white dot.
  if (bounce == 0u) { return c; }
  let limit = 12.0 / view.up.w;
  let top = max(c.r, max(c.g, c.b));
  return c * min(1.0, limit / max(top, 1e-9));
}

// Lightweight path accumulator kept in registers across bounces.
// Geometry guides (albedo/normal) and terminal-only fields (drawing/source/catcher)
// are written directly to `pixels[at]` (L1-hot) to cut register pressure by 18 regs.
struct Path {
  light: vec3f,
  counts: f32,
  origin: vec3f,
  // The chance with which the last bounce picked this direction. Zero means
  // that aiming at lights could not have found it: the camera, or glass.
  chance: f32,
  direction: vec3f,
  travelled: f32,
  carried: vec3f,
  bounce: u32,
  step_: u32,
  sees: u32,
  // The first thing that is not a mirror or glass is known.
  described: bool,
  seen: bool,
  // Seen by the camera, if only in a mirror or through glass.
  sharp: bool,
  // Nothing but glass between here and the camera.
  straight: bool,
}

var<private> path: Path;
var<private> cur_pixel: u32;
var<private> prov_normal: vec4f;

fn set_out(origin: vec3f, direction: vec3f) {
  path = Path();
  path.counts = 1.0;
  path.origin = origin;
  path.direction = direction;
  path.carried = vec3f(1.0);
  path.sees = SEES_SOLID | SEES_THIN;
  path.sharp = true;
  path.straight = true;
}

fn record_drawing(color: vec3f) {
  pixels[cur_pixel].drawing += vec4f(color, 1.0);
  let drawn = top_of(color);
  pixels[cur_pixel].tally += vec4f(0.0, 0.0, drawn, drawn * drawn);
}

// Follow the path to the next surface. True when it has ended.
fn advance() -> bool {
  let hit = closest(path.origin, path.direction, FAR, path.sees);
  if (hit.t < 0.0) {
    if (path.straight && view.forward.w > 0.5) {
      // Nothing here, or only glass: the document shows through.
      if (all(path.light == vec3f(0.0))) { path.counts = 0.0; }
      return true;
    }
    if (path.straight && view.backdrop.w > 0.5) {
      if (path.step_ == 0u) {
        path.counts = 0.0;
        record_drawing(view.backdrop.rgb);
      } else {
        path.light += path.carried * view.backdrop.rgb / view.up.w;
      }
      return true;
    }
    if (HAS_SKY) {
      var found = sky_light(path.direction);
      if (path.chance > 0.0) { found *= balance(path.chance, sky_chance(path.direction) * view.sky.z); }
      if (HAS_SUN && view.sun_light.w > 0.0 && dot(path.direction, view.sun.xyz) > view.sun.w) {
        // The disc of the sun, seen directly or in a reflection.
        let solid = 2.0 * PI * (1.0 - view.sun.w);
        let weight = select(1.0, balance(path.chance, 1.0 / solid), path.chance > 0.0);
        found += view.sun_light.rgb / solid * weight;
      }
      path.light += clamp_light(path.carried * found, path.bounce);
      if (path.step_ == 0u) {
        let src = select(vec3f(0.0), path.light, abs(path.light) < vec3f(1e20));
        pixels[cur_pixel].source += vec4f(src, 0.0);
      }
    }
    return true;
  }

  let p = point_at(hit, path.origin, path.direction, select(ROUGHLY, CLOSELY, path.sharp));
  let s = surfaces[p.surface];
  path.travelled += hit.t;

  // Light is lost on its way through colored glass.
  if (p.inside && s.clear > 0.0) { path.carried *= exp(-s.absorb * hit.t); }

  if (p.inside && (s.flags & FLAG_ONE_SIDED) != 0u) {
    path.origin = leave(p.position, -p.flat_normal);
    return false;
  }

  // Transparent parts of a drawing are not there.
  if (p.opacity < 0.999 && random2().x >= p.opacity) {
    path.origin = leave(p.position, -p.flat_normal);
    return false;
  }

  if ((s.flags & FLAG_SCREEN) != 0u) {
    if (!path.described && path.step_ < 12u && all(path.carried == vec3f(1.0))) {
      // Shown exactly as drawn, after everything that changes colors.
      path.counts = 0.0;
      record_drawing(p.color);
      return true;
    }
    var found = p.color * s.glow;
    if (path.chance > 0.0 && !p.inside) {
      let near = abs(dot(p.flat_normal, path.direction));
      found *= balance(path.chance, lamp_chance(hit, p) * hit.t * hit.t / max(near, 1e-4));
    }
    path.light += clamp_light(path.carried * found, path.bounce);
    return true;
  }

  if (any(s.glow > vec3f(0.0)) && !p.inside) {
    var found = s.glow;
    if (s.light.y != 0u) {
      found *= picture_at(s.light, p.uv).rgb;
    } else if ((s.flags & (FLAG_PICTURE | FLAG_MODEL)) == FLAG_PICTURE) {
      found *= p.color;
    }
    if (path.chance > 0.0) {
      let near = abs(dot(p.flat_normal, path.direction));
      found *= balance(path.chance, lamp_chance(hit, p) * hit.t * hit.t / max(near, 1e-4));
    }
    path.light += clamp_light(path.carried * found, path.bounce);
    if (path.step_ == 0u) {
      let src = select(vec3f(0.0), path.light, abs(path.light) < vec3f(1e20));
      pixels[cur_pixel].source += vec4f(src, 0.0);
    }
    if ((s.flags & FLAG_LAMP) != 0u) { return true; }
  }
  if ((s.flags & FLAG_LAMP) != 0u) {
    // Lamps shine one way. From behind they are not there.
    path.origin = leave(p.position, -p.flat_normal);
    return false;
  }

  let l = look_at(p, s, path.direction);

  if (!path.described) {
    let smooth_glass = l.clear > 0.5 && p.roughness < 0.2;
    let mirror = p.metal > 0.5 && p.roughness < 0.12;
    if (!(smooth_glass || mirror) || path.step_ > 5u) {
      path.described = true;
      let alb = path.carried * mix(p.color, vec3f(1.0), l.coat_shine);
      let dist = select(-path.travelled, path.travelled, path.step_ == 0u);
      pixels[cur_pixel].albedo += vec4f(alb, 1.0);
      pixels[cur_pixel].normal += vec4f(p.normal, dist);
    } else if (!path.seen) {
      // Remember first glass/mirror hit in case the ray exits to sky without
      // hitting a diffuse surface (flushed in `add_to`).
      path.seen = true;
      prov_normal = vec4f(p.normal, path.travelled);
    }
  }

  if (HAS_CATCHER && (s.flags & FLAG_CATCHER) != 0u && path.straight) {
    // The floor is invisible, also through glass. Remember how much of its
    // light is blocked.
    if (any(path.light != vec3f(0.0))) { return true; }
    path.counts = 0.0;
    let from_ = leave(p.position, p.flat_normal);
    var possible = 0.0;
    var received = 0.0;
    if (HAS_SUN && view.sun_light.w > 0.0) {
      let d = sun_direction();
      let e = luminance(view.sun_light.rgb) * max(dot(d, p.normal), 0.0);
      possible += e;
      received += e * luminance(open_way(from_, d, FAR));
    }
    let a = aim(from_);
    if (a.chance > 0.0) {
      let e = luminance(a.light) * max(dot(a.direction, p.normal), 0.0) / a.chance;
      possible += e;
      received += e * luminance(open_way(from_, a.direction, a.far));
    }
    pixels[cur_pixel].shadow += vec4f(received, possible, 1.0, received * received);
    return true;
  }

  // Light that goes through.
  if (HAS_THIN && l.clear > 0.0 && (p.inside || random2().x < l.clear)) {
    let ratio = select(s.bend, 1.0 / s.bend, p.inside);
    let h = visible_normal(l.wo, max(l.alpha, 0.0001), random2());
    let vh = max(dot(l.wo, h), 1e-5);
    let f = fresnel(vh, ratio);
    let outside = leave(p.position, p.flat_normal);
    if (random2().x < f) {
      let wi = reflect(-l.wo, h);
      if (wi.z <= 0.0) { return true; }
      if (!p.inside) { path.straight = false; }
      path.direction = l.axes * wi;
      path.origin = outside;
    } else {
      let wi = refract(-l.wo, h, 1.0 / ratio);
      if (dot(wi, wi) < 0.5 || wi.z >= 0.0) { return true; }
      path.direction = normalize(l.axes * wi);
      path.origin = leave(p.position, -p.flat_normal);
    }
    path.chance = 0.0;
    path.sees = SEES_SOLID | SEES_THIN | SEES_LAMP;
    if (path.step_ > 8u) {
      let keep = clamp(top_of(path.carried), 0.05, 0.95);
      if (random2().x > keep) { return true; }
      path.carried /= keep;
    }
    if (path.step_ > 20u) { return true; }
    return false;
  }

  var from_ = leave(p.position, p.flat_normal);
  var seen = l;
  var normal = p.normal;
  var flat_normal = p.flat_normal;

  // Light that wanders around inside, as in wax, and comes out elsewhere.
  // Where that is within the same pixel, or nobody looks, it is plain color.
  if (HAS_SOFT) {
    let blend = path.travelled * length(view.right.xyz) / f32(view.size.x);
    let soft = path.sharp && s.soft > 0.0 && random2().x < s.soft * 0.35 / blend - 1.0;
    if (soft && random2().x < l.chance.z) {
      let exit = wander(p, s, hit.thing, l);
      if (exit.t < 0.0) { return true; }
      path.carried *= exit.color * l.body * (1.0 - l.coat_shine) / l.chance.z;
      from_ = leave(exit.position, exit.normal);
      normal = exit.normal;
      flat_normal = exit.normal;
      seen.axes = frame_of(normal);
      seen.wo = vec3f(0.0, 0.0, 1.0);
      seen.color = vec3f(1.0);
      seen.shine = vec3f(0.0);
      seen.edge = 0.0;
      seen.boost = vec3f(1.0);
      seen.body = 1.0;
      seen.coat = 0.0;
      seen.coat_shine = 0.0;
      seen.fuzz = 0.0;
      seen.rough = 0.0;
      seen.clear = 0.0;
      seen.chance = vec3f(0.0, 0.0, 1.0);
    } else if (soft) {
      // Only the reflection is left on this branch.
      path.carried /= 1.0 - l.chance.z;
      seen.color = vec3f(0.0);
      seen.fuzz = 0.0;
      seen.chance = vec3f(l.chance.x, l.chance.y, 0.0) / (1.0 - l.chance.z);
    }
  }

  // Aim at the sun and at one other light. Light that already bounced picks
  // one of the two, and counts it double.
  let both = !HAS_SUN || path.bounce == 0u || view.sun_light.w == 0.0;
  let sunny = both || random2().x < 0.5;
  let count = select(2.0, 1.0, both);
  if (HAS_SUN && sunny && view.sun_light.w > 0.0) {
    let d = sun_direction();
    if (dot(d, flat_normal) > 0.0) {
      let r = reflect_at(seen, d * seen.axes);
      if (max(r.x, max(r.y, r.z)) > 0.0) {
        let solid = 2.0 * PI * (1.0 - view.sun.w);
        let light = count * path.carried * r.rgb * view.sun_light.rgb * balance(1.0 / solid, r.w);
        path.light += clamp_light(light * open_way(from_, d, FAR), path.bounce);
      }
    }
  }
  var a: Aim;
  if (both || !sunny) { a = aim(from_); }
  if (a.chance > 0.0 && dot(a.direction, flat_normal) > 0.0) {
    let r = reflect_at(seen, a.direction * seen.axes);
    if (max(r.x, max(r.y, r.z)) > 0.0) {
      let light = count * path.carried * r.rgb * a.light * balance(a.chance, r.w) / a.chance;
      path.light += clamp_light(light * open_way(from_, a.direction, a.far), path.bounce);
    }
  }

  // Go on in a new direction.
  path.straight = false;
  let wi = pick_direction(seen);
  let r = reflect_at(seen, wi);
  if (r.w <= 0.0) { return true; }
  path.direction = normalize(seen.axes * wi);
  if (dot(path.direction, flat_normal) <= 0.0) { return true; }
  path.carried *= r.rgb / r.w;
  path.chance = r.w;
  // A narrow reflection shows details, and a wide one blurs them away.
  path.sharp = path.sharp && r.w > 40.0;
  path.origin = from_;
  path.sees = SEES_SOLID | SEES_THIN | SEES_LAMP;
  path.bounce++;
  if (path.bounce > view.bounces) { return true; }
  if (path.bounce > 1u) {
    // Drop paths that carry little, and let the rest stand in for them.
    let keep = clamp(max(path.carried.r, max(path.carried.g, path.carried.b)) * 1.1, 0.05, 0.95);
    if (random2().x > keep) { return true; }
    path.carried /= keep;
  }
  return false;
}

// The chance, per area, that `aim` picks this point of a glowing triangle.
fn lamp_chance(hit: Hit, p: Point) -> f32 {
  let thing = things[hit.thing];
  if (thing.first_lamp == NO_LAMP) { return 0.0; }
  let lamp = lamps[thing.first_lamp + hit.triangle];
  return (1.0 - view.sky.z) * lamp.chance / max(lamp.area, 1e-12);
}

struct Exit { t: f32, position: vec3f, normal: vec3f, color: vec3f }

// A random walk below the surface (Chiang, Kutz and Burley 2016).
fn wander(p: Point, s: Surface, thing: u32, l: Look) -> Exit {
  var out: Exit;
  out.t = -1.0;
  let a = clamp(p.color, vec3f(0.01), vec3f(0.98));
  let bright = 1.0 - exp(-5.09406 * a + 2.61188 * a * a - 4.31805 * a * a * a);
  let stretch = 1.9 - a + 3.5 * (a - 0.8) * (a - 0.8);
  // Red light goes deeper than blue in almost everything soft.
  let depth = s.soft * vec3f(1.0, 0.55, 0.35) * 0.35;
  let density = 1.0 / max(depth * stretch, vec3f(1e-6));
  var direction = frame_of(-p.flat_normal) * cosine_direction(random2());
  var at = leave(p.position, -p.flat_normal);
  var weight = vec3f(1.0);
  for (var i = 0; i < 128; i++) {
    // Pick one color to decide the distance, and weigh by all three.
    let u = random2();
    let channel = min(u32(u.x * 3.0), 2u);
    let far = -log(max(1.0 - u.y, 1e-7)) / density[channel];
    let hit = closest(at, direction, far, SEES_SOLID | SEES_THIN);
    if (hit.t >= 0.0) {
      let through = exp(-density * hit.t);
      weight *= through / max((through.r + through.g + through.b) / 3.0, 1e-9);
      if (hit.thing != thing) { return out; }
      let e = point_shape(hit, direction);
      out.t = 1.0;
      out.position = e.position;
      out.normal = -e.flat_normal;
      out.color = weight;
      return out;
    }
    let through = density * exp(-density * far);
    weight *= bright * through / max((through.r + through.g + through.b) / 3.0, 1e-9);
    let top = max(weight.r, max(weight.g, weight.b));
    if (i > 6) {
      // Most of what is left comes out close by, or not at all.
      let keep = clamp(top, 0.02, 0.95);
      if (random2().x > keep) { return out; }
      weight /= keep;
    }
    at += direction * far;
    let v = random2();
    let z = 1.0 - 2.0 * v.x;
    let r = sqrt(max(0.0, 1.0 - z * z));
    direction = vec3f(r * cos(2.0 * PI * v.y), r * sin(2.0 * PI * v.y), z);
  }
  return out;
}

// Begin a sample of a pixel.
fn start(pixel: vec2u) {
  dimension = 0u;
  let jitter = random2();
  let p = (vec2f(pixel) + jitter) / vec2f(view.size) * 2.0 - 1.0;
  let ray = view.forward.xyz + view.right.xyz * p.x - view.up.xyz * p.y;
  var origin = view.eye.xyz;
  var direction = normalize(ray);
  if (view.eye.w > 0.0) {
    let u = random2();
    let r = sqrt(u.x) * view.eye.w;
    let phi = 2.0 * PI * u.y;
    origin += normalize(view.right.xyz) * r * cos(phi) + normalize(view.up.xyz) * r * sin(phi);
    direction = normalize(view.eye.xyz + ray * view.right.w - origin);
  }
  set_out(origin, direction);
}

// Add what the finished path has found directly into `pixels[at]` (keeps the
// 112-byte Pixel struct out of live registers during `advance()`).
fn add_to(at: u32) {
  if (path.seen && !path.described) {
    pixels[at].albedo += vec4f(1.0);
    pixels[at].normal += prov_normal;
  }
  let light = select(vec3f(0.0), path.light, abs(path.light) < vec3f(1e20));
  pixels[at].light += vec4f(light * path.counts, path.counts);
  let bright = top_of(light) * path.counts;
  pixels[at].tally += vec4f(1.0, bright, 0.0, 0.0);
  pixels[at].shadow.w += bright * bright;
}

@compute @workgroup_size(64)
fn trace(@builtin(workgroup_id) group: vec3u, @builtin(local_invocation_index) i: u32) {
  let turn = (group.y * GROUPS_IN_ROW + group.x) * 64u + i;
  if (turn >= wanted[0]) { return; }
  let id = vec2u(wanted[turn + 1u] & 0xffffu, wanted[turn + 1u] >> 16u);
  let at = id.y * view.size.x + id.x;
  cur_pixel = at;
  sample_seed = mix_bits(id.x ^ mix_bits(id.y ^ mix_bits(view.seed)));
  if (view.samples == 0u) { return; }
  // Flat path-regeneration loop: threads that finish a short path (e.g. sky or
  // screen) immediately start their next sample in lockstep with longer paths,
  // eliminating SIMD-group tail divergence across samples.
  var sample_done = 0u;
  sample_index = view.first_sample;
  start(id);
  loop {
    if (advance() || path.step_ >= 47u) {
      add_to(at);
      sample_done += 1u;
      if (sample_done >= view.samples) { break; }
      sample_index = view.first_sample + sample_done;
      start(id);
    } else {
      path.step_ += 1u;
    }
  }
}

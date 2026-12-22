// A small neural network that looks at a noisy picture and tells which pixels
// show the same light. `develop.wgsl` then averages over those.
//
// The network never makes up a color. It only decides who listens to whom, as
// proposed by Işık et al. 2021, "Interactive Monte Carlo Denoising using Affinity
// of Neural Features". Its shape is a U-Net on half the picture's size.
//
// Every layer is a shader of its own. The constants above the line `// ----` in
// each of them come from `denoise.rs`.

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

// The part of the picture that is worked on. `grid` is its size in the units of
// the layer that is written.
struct Part { from_: vec2i, grid: vec2i, keep_from: vec2i, keep_to: vec2i }

@group(0) @binding(0) var<uniform> view: Frame;
@group(0) @binding(1) var<uniform> part: Part;
@group(0) @binding(2) var<storage, read> pixels: array<Pixel>;
@group(0) @binding(3) var<storage, read> weights: array<mat4x4<num>>;
@group(0) @binding(4) var<storage, read> below: array<vec4<num>>;
@group(0) @binding(5) var<storage, read> beside: array<vec4<num>>;
@group(0) @binding(6) var<storage, read_write> found: array<vec4<num>>;
@group(0) @binding(7) var<storage, read_write> prints: array<u32>;

fn luminance(c: vec3f) -> f32 { return dot(c, vec3f(0.2126, 0.7152, 0.0722)); }

// What the network sees of one pixel. `prepare` in `develop.wgsl` finds the
// light in the same way.
fn look(at: vec2i) -> array<vec4f, SEEN> {
  let q = clamp(at, vec2i(0), vec2i(view.size) - 1);
  let p = pixels[u32(q.y) * view.size.x + u32(q.x)];
  let own = select(vec3f(1.0), max(p.albedo.rgb / max(p.albedo.w, 1e-9), vec3f(0.02)), p.albedo.w > 0.0);
  let lit = min(p.albedo.w, p.light.w);
  var light = vec3f(0.0);
  var source = vec3f(0.0);
  var share = 0.0;
  var spread = 0.0;
  var shadow = 0.0;
  if (p.shadow.z > p.light.w) {
    let n = p.shadow.z;
    let possible = max(p.shadow.y / n, 1e-12);
    let mean = p.shadow.x / n;
    light = vec3f(clamp(mean / possible, 0.0, 1.0));
    spread = sqrt(max(p.shadow.w / n - mean * mean, 0.0) / max(n - 1.0, 1.0)) / possible;
    shadow = 1.0;
  } else if (p.light.w > 0.0) {
    let n = p.light.w;
    let mean = p.tally.y / n;
    if (lit > 0.0) { light = max(p.light.rgb - p.source.rgb, vec3f(0.0)) / lit / own * view.up.w; }
    source = p.source.rgb / n * view.up.w;
    share = lit / n;
    spread = sqrt(max(p.shadow.w / n - mean * mean, 0.0) / max(n - 1.0, 1.0)) * view.up.w / luminance(own);
  }
  let n = p.normal.xyz / max(length(p.normal.xyz), 1e-6);
  let normal = vec3f(dot(n, normalize(view.right.xyz)), dot(n, normalize(view.up.xyz)), dot(n, normalize(view.forward.xyz)));
  let far = select(0.0, abs(p.normal.w) / max(p.albedo.w, 1e-9), p.albedo.w > 0.0);
  let tint = sqrt(clamp(own, vec3f(0.0), vec3f(4.0)));
  light = min(light, vec3f(6e4));
  spread = min(spread, 6e4);
  return array<vec4f, SEEN>(
    vec4f(log2(1.0 + light), tint.r),
    vec4f(tint.gb, normal.xy),
    vec4f(normal.z, 0.3 * log2(min(far, 6e4) + 0.01), f32(p.normal.w > 0.0), p.albedo.w / max(p.tally.x, 1.0)),
    vec4f(log2(1.0 + spread), min(spread / (luminance(light) + 0.05), 4.0), shadow, log2(max(p.tally.x, 1.0)) / 8.0),
    vec4f(log2(1.0 + min(source, vec3f(6e4))), share),
  );
}

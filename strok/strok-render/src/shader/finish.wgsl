// GPU-resident camera finish pipeline (Bloom + Grade + Vignette + Grain + sRGB + BT.601 YUV420p).
// Matches `finish.rs` and `premultiplied_rgba_to_yuv420p` in `render.rs`.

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

struct BlurParams {
  w: u32,
  h: u32,
  reach: u32,
  _pad: u32,
}

struct FinalParams {
  width: u32,
  height: u32,
  flags: u32, // bit0: bloom, bit1: grade, bit2: vignette, bit3: grain
  grain_seed: u32,
  // Bloom (3 scales)
  b0_w: u32, b0_h: u32, b0_step: u32, b0_gain: f32,
  b1_w: u32, b1_h: u32, b1_step: u32, b1_gain: f32,
  b2_w: u32, b2_h: u32, b2_step: u32, b2_gain: f32,
  // Grade
  grade_gain: f32,
  grade_contrast: f32,
  grade_saturation: f32,
  // Vignette
  vig_amount: f32,
  vig_cx: f32,
  vig_cy: f32,
  vig_inv_corner: f32,
  vig_inner_r2: f32,
  // Grain
  grain_gain: f32,
  grain_size: f32,
  _pad0: u32,
  _pad1: u32,
}

fn to_linear(v: f32) -> f32 {
  if (v <= 0.04045) {
    return v / 12.92;
  }
  return pow((v + 0.055) / 1.055, 2.4);
}

fn to_srgb(v: f32) -> f32 {
  let c = clamp(v, 0.0, 1.0);
  if (c <= 0.0031308) {
    return c * 12.92;
  }
  return 1.055 * pow(c, 1.0 / 2.4) - 0.055;
}

fn smoothstep_f(a: f32, b: f32, x: f32) -> f32 {
  let t = clamp((x - a) / max(b - a, 1e-6), 0.0, 1.0);
  return t * t * (3.0 - 2.0 * t);
}

// Exact 64-bit unsigned multiply (`a.x` = low 32 bits, `a.y` = high 32 bits)
// so SplitMix64 grain and dither match CPU `finish.rs::random` bit-for-bit.
fn mul64(a: vec2u, b: vec2u) -> vec2u {
  let a0 = a.x & 0xffffu;
  let a1 = a.x >> 16u;
  let b0 = b.x & 0xffffu;
  let b1 = b.x >> 16u;
  let p00 = a0 * b0;
  let p01 = a0 * b1;
  let p10 = a1 * b0;
  let p11 = a1 * b1;
  let mid = (p00 >> 16u) + (p01 & 0xffffu) + (p10 & 0xffffu);
  let lo = (p00 & 0xffffu) | (mid << 16u);
  let hi = p11 + (p01 >> 16u) + (p10 >> 16u) + (mid >> 16u) + a.x * b.y + a.y * b.x;
  return vec2u(lo, hi);
}

fn shr64(v: vec2u, s: u32) -> vec2u {
  return vec2u((v.x >> s) | (v.y << (32u - s)), v.y >> s);
}

fn random_exact(x: u32, y: u32, seed: u32) -> f32 {
  // v = x ^ (y << 24) ^ (seed * 0x9E3779B97F4A7C15)
  let s_prod = mul64(vec2u(seed, 0u), vec2u(0x7f4a7c15u, 0x9e3779b9u));
  let y_lo = y << 24u;
  let y_hi = y >> 8u;
  var v = vec2u(x ^ y_lo ^ s_prod.x, y_hi ^ s_prod.y);
  v = mul64(v ^ shr64(v, 30u), vec2u(0x1ce4e5b9u, 0xbf58476du));
  v = mul64(v ^ shr64(v, 27u), vec2u(0x133111ebu, 0x94d049bbu));
  v = v ^ shr64(v, 31u);
  return f32(v.y >> 8u) * (1.0 / 16777216.0);
}

// ── Pass 1: Threshold & box-downsample into one bloom scale ───────────

@group(0) @binding(0) var<uniform> down_p: DownParams;
@group(0) @binding(1) var src_tex: texture_2d<f32>;
@group(0) @binding(2) var<storage, read_write> down_out: array<vec4f>;

@compute @workgroup_size(8, 8)
fn bloom_down(@builtin(global_invocation_id) gid: vec3u) {
  if (gid.x >= down_p.dst_w || gid.y >= down_p.dst_h) {
    return;
  }
  let step = down_p.step_sz;
  let x0 = gid.x * step;
  let y0 = gid.y * step;
  let x1 = min(x0 + step, down_p.src_w);
  let y1 = min(y0 + step, down_p.src_h);
  var acc = vec3f(0.0);
  for (var y = y0; y < y1; y++) {
    for (var x = x0; x < x1; x++) {
      let px = textureLoad(src_tex, vec2i(i32(x), i32(y)), 0);
      if (px.a <= 0.0) {
        continue;
      }
      let inv_a = 1.0 / px.a;
      let srgb = clamp(px.rgb * inv_a, vec3f(0.0), vec3f(1.0));
      let lin = vec3f(to_linear(srgb.r), to_linear(srgb.g), to_linear(srgb.b));
      let l = 0.2126 * lin.r + 0.7152 * lin.g + 0.0722 * lin.b;
      if (l <= down_p.thresh_lin) {
        continue;
      }
      let keep = smoothstep_f(down_p.threshold, 1.0, to_srgb(min(l, 1.0)));
      acc += lin * keep;
    }
  }
  let share = 1.0 / f32(step * step);
  down_out[gid.y * down_p.dst_w + gid.x] = vec4f(acc * share, 0.0);
}

// ── Pass 2 & 3: Separable horizontal & vertical box blur ──────────────

@group(0) @binding(0) var<uniform> blur_p: BlurParams;
@group(0) @binding(1) var<storage, read> blur_in: array<vec4f>;
@group(0) @binding(2) var<storage, read_write> blur_out: array<vec4f>;

@compute @workgroup_size(64, 1)
fn bloom_blur_h(@builtin(global_invocation_id) gid: vec3u) {
  let y = gid.x;
  if (y >= blur_p.h) {
    return;
  }
  let w = i32(blur_p.w);
  let r = i32(blur_p.reach);
  let base = y * blur_p.w;
  let inv = 1.0 / f32(2 * r + 1);
  var sum = vec3f(0.0);
  for (var k = -r; k <= r; k++) {
    let sx = clamp(k, 0, w - 1);
    sum += blur_in[base + u32(sx)].rgb;
  }
  blur_out[base] = vec4f(sum * inv, 0.0);
  for (var x = 1; x < w; x++) {
    let add_x = clamp(x + r, 0, w - 1);
    let sub_x = clamp(x - r - 1, 0, w - 1);
    sum += blur_in[base + u32(add_x)].rgb - blur_in[base + u32(sub_x)].rgb;
    blur_out[base + u32(x)] = vec4f(sum * inv, 0.0);
  }
}

@compute @workgroup_size(64, 1)
fn bloom_blur_v(@builtin(global_invocation_id) gid: vec3u) {
  let x = gid.x;
  if (x >= blur_p.w) {
    return;
  }
  let w = blur_p.w;
  let h = i32(blur_p.h);
  let r = i32(blur_p.reach);
  let inv = 1.0 / f32(2 * r + 1);
  var sum = vec3f(0.0);
  for (var k = -r; k <= r; k++) {
    let sy = clamp(k, 0, h - 1);
    sum += blur_in[u32(sy) * w + x].rgb;
  }
  blur_out[x] = vec4f(sum * inv, 0.0);
  for (var y = 1; y < h; y++) {
    let add_y = clamp(y + r, 0, h - 1);
    let sub_y = clamp(y - r - 1, 0, h - 1);
    sum += blur_in[u32(add_y) * w + x].rgb - blur_in[u32(sub_y) * w + x].rgb;
    blur_out[u32(y) * w + x] = vec4f(sum * inv, 0.0);
  }
}

// ── Pass 4: Fused Bloom + Grade + Vignette + Grain + sRGB + BT.601 YUV420p ─

@group(0) @binding(0) var<uniform> fp: FinalParams;
@group(0) @binding(1) var final_src: texture_2d<f32>;
@group(0) @binding(2) var<storage, read> bloom0: array<vec4f>;
@group(0) @binding(3) var<storage, read> bloom1: array<vec4f>;
@group(0) @binding(4) var<storage, read> bloom2: array<vec4f>;
@group(0) @binding(5) var<storage, read_write> yuv_out: array<u32>;

fn sample_bloom0(x: u32, y: u32) -> vec3f {
  let px = clamp((f32(x) + 0.5) / f32(fp.b0_step) - 0.5, 0.0, f32(fp.b0_w - 1u));
  let py = clamp((f32(y) + 0.5) / f32(fp.b0_step) - 0.5, 0.0, f32(fp.b0_h - 1u));
  let x0 = min(u32(px), max(fp.b0_w, 2u) - 2u);
  let y0 = min(u32(py), max(fp.b0_h, 2u) - 2u);
  let x1 = min(x0 + 1u, fp.b0_w - 1u);
  let y1 = min(y0 + 1u, fp.b0_h - 1u);
  let fx = px - f32(x0);
  let fy = py - f32(y0);
  let a = bloom0[y0 * fp.b0_w + x0].rgb;
  let b = bloom0[y0 * fp.b0_w + x1].rgb;
  let c = bloom0[y1 * fp.b0_w + x0].rgb;
  let d = bloom0[y1 * fp.b0_w + x1].rgb;
  return mix(mix(a, b, fx), mix(c, d, fx), fy);
}

fn sample_bloom1(x: u32, y: u32) -> vec3f {
  let px = clamp((f32(x) + 0.5) / f32(fp.b1_step) - 0.5, 0.0, f32(fp.b1_w - 1u));
  let py = clamp((f32(y) + 0.5) / f32(fp.b1_step) - 0.5, 0.0, f32(fp.b1_h - 1u));
  let x0 = min(u32(px), max(fp.b1_w, 2u) - 2u);
  let y0 = min(u32(py), max(fp.b1_h, 2u) - 2u);
  let x1 = min(x0 + 1u, fp.b1_w - 1u);
  let y1 = min(y0 + 1u, fp.b1_h - 1u);
  let fx = px - f32(x0);
  let fy = py - f32(y0);
  let a = bloom1[y0 * fp.b1_w + x0].rgb;
  let b = bloom1[y0 * fp.b1_w + x1].rgb;
  let c = bloom1[y1 * fp.b1_w + x0].rgb;
  let d = bloom1[y1 * fp.b1_w + x1].rgb;
  return mix(mix(a, b, fx), mix(c, d, fx), fy);
}

fn sample_bloom2(x: u32, y: u32) -> vec3f {
  let px = clamp((f32(x) + 0.5) / f32(fp.b2_step) - 0.5, 0.0, f32(fp.b2_w - 1u));
  let py = clamp((f32(y) + 0.5) / f32(fp.b2_step) - 0.5, 0.0, f32(fp.b2_h - 1u));
  let x0 = min(u32(px), max(fp.b2_w, 2u) - 2u);
  let y0 = min(u32(py), max(fp.b2_h, 2u) - 2u);
  let x1 = min(x0 + 1u, fp.b2_w - 1u);
  let y1 = min(y0 + 1u, fp.b2_h - 1u);
  let fx = px - f32(x0);
  let fy = py - f32(y0);
  let a = bloom2[y0 * fp.b2_w + x0].rgb;
  let b = bloom2[y0 * fp.b2_w + x1].rgb;
  let c = bloom2[y1 * fp.b2_w + x0].rgb;
  let d = bloom2[y1 * fp.b2_w + x1].rgb;
  return mix(mix(a, b, fx), mix(c, d, fx), fy);
}

fn eval_pixel_rgb(x: u32, y: u32) -> vec3<i32> {
  let px = textureLoad(final_src, vec2i(i32(x), i32(y)), 0);
  if (fp.flags == 0u) {
    // No finish block: unpremultiply straight to 0..255.
    if (px.a <= 0.0) {
      return vec3<i32>(0);
    }
    let s = clamp(px.rgb / px.a, vec3f(0.0), vec3f(1.0));
    return vec3<i32>(round(s * 255.0));
  }
  var c = vec3f(0.0);
  if (px.a > 0.0) {
    let s = clamp(px.rgb / px.a, vec3f(0.0), vec3f(1.0));
    c = vec3f(to_linear(s.r), to_linear(s.g), to_linear(s.b));
  }
  if ((fp.flags & 1u) != 0u) {
    c += sample_bloom0(x, y) * fp.b0_gain
       + sample_bloom1(x, y) * fp.b1_gain
       + sample_bloom2(x, y) * fp.b2_gain;
  }
  if ((fp.flags & 2u) != 0u) {
    c *= fp.grade_gain;
    if (fp.grade_contrast != 1.0) {
      let grey = 0.18;
      c = grey * pow(max(c, vec3f(0.0)) / grey, vec3f(fp.grade_contrast));
    }
    let l = 0.2126 * c.r + 0.7152 * c.g + 0.0722 * c.b;
    c = max(vec3f(l) + (c - vec3f(l)) * fp.grade_saturation, vec3f(0.0));
  }
  if ((fp.flags & 4u) != 0u) {
    let dx = f32(x) + 0.5 - fp.vig_cx;
    let dy = f32(y) + 0.5 - fp.vig_cy;
    let d2 = dx * dx + dy * dy;
    if (d2 > fp.vig_inner_r2) {
      let edge = sqrt(d2) * fp.vig_inv_corner;
      c *= 1.0 - fp.vig_amount * smoothstep_f(0.3, 1.1, edge);
    }
  }
  if ((fp.flags & 8u) != 0u) {
    let seed1 = fp.grain_seed;
    let seed2 = fp.grain_seed ^ 0xA5A5A5A5u;
    var n: f32;
    if (fp.grain_size <= 1.0) {
      n = (random_exact(x, y, seed1) + random_exact(x, y, seed2) - 1.0) * fp.grain_gain;
    } else {
      let gx = f32(x) / fp.grain_size;
      let gy = f32(y) / fp.grain_size;
      let ix = u32(gx);
      let iy = u32(gy);
      let fx = gx - f32(ix);
      let fy = gy - f32(iy);
      let n00 = random_exact(ix, iy, seed1) + random_exact(ix, iy, seed2) - 1.0;
      let n10 = random_exact(ix + 1u, iy, seed1) + random_exact(ix + 1u, iy, seed2) - 1.0;
      let n01 = random_exact(ix, iy + 1u, seed1) + random_exact(ix, iy + 1u, seed2) - 1.0;
      let n11 = random_exact(ix + 1u, iy + 1u, seed1) + random_exact(ix + 1u, iy + 1u, seed2) - 1.0;
      n = mix(mix(n00, n10, fx), mix(n01, n11, fx), fy) * fp.grain_gain;
    }
    let factor = 1.0 + n + n * n * 0.5;
    let off = n * 0.001;
    c = max(c * factor + vec3f(off), vec3f(0.0));
  }
  let noise = random_exact(x, y, 0u);
  let r = clamp(i32(to_srgb(c.r) * 255.0 + noise), 0, 255);
  let g = clamp(i32(to_srgb(c.g) * 255.0 + noise), 0, 255);
  let b = clamp(i32(to_srgb(c.b) * 255.0 + noise), 0, 255);
  return vec3<i32>(r, g, b);
}

fn rgb_to_y(c: vec3<i32>) -> u32 {
  let y = (16829 * c.r + 33039 * c.g + 6416 * c.b + (16 * 65536 + 32768)) >> 16u;
  return u32(clamp(y, 0, 255));
}

// Each thread handles an 8x2 pixel block, writing 4 aligned u32 Y words + 1 u32 U + 1 u32 V.
@compute @workgroup_size(8, 8)
fn finish_to_yuv420p(@builtin(global_invocation_id) gid: vec3u) {
  let blocks_x = fp.width >> 3u;
  let blocks_y = fp.height >> 1u;
  if (gid.x >= blocks_x || gid.y >= blocks_y) {
    return;
  }
  let x0 = gid.x << 3u;
  let y0 = gid.y << 1u;
  let y_words_per_row = fp.width >> 2u;
  let y_total_words = y_words_per_row * fp.height;
  let uv_words_per_row = fp.width >> 3u;
  let uv_total_words = uv_words_per_row * blocks_y;

  var u_word = 0u;
  var v_word = 0u;
  var y_top0 = 0u;
  var y_top1 = 0u;
  var y_bot0 = 0u;
  var y_bot1 = 0u;

  for (var pair = 0u; pair < 4u; pair++) {
    let px = x0 + pair * 2u;
    let c00 = eval_pixel_rgb(px, y0);
    let c10 = eval_pixel_rgb(px + 1u, y0);
    let c01 = eval_pixel_rgb(px, y0 + 1u);
    let c11 = eval_pixel_rgb(px + 1u, y0 + 1u);

    let y00 = rgb_to_y(c00);
    let y10 = rgb_to_y(c10);
    let y01 = rgb_to_y(c01);
    let y11 = rgb_to_y(c11);

    if (pair < 2u) {
      let sh = pair * 16u;
      y_top0 |= (y00 | (y10 << 8u)) << sh;
      y_bot0 |= (y01 | (y11 << 8u)) << sh;
    } else {
      let sh = (pair - 2u) * 16u;
      y_top1 |= (y00 | (y10 << 8u)) << sh;
      y_bot1 |= (y01 | (y11 << 8u)) << sh;
    }

    let sr = c00.r + c10.r + c01.r + c11.r;
    let sg = c00.g + c10.g + c01.g + c11.g;
    let sb = c00.b + c10.b + c01.b + c11.b;
    let u = u32(clamp((-2428 * sr - 4768 * sg + 7196 * sb + (128 * 65536 + 32768)) >> 16u, 0, 255));
    let v = u32(clamp((7196 * sr - 6026 * sg - 1170 * sb + (128 * 65536 + 32768)) >> 16u, 0, 255));
    let csh = pair * 8u;
    u_word |= u << csh;
    v_word |= v << csh;
  }

  let row0_base = y0 * y_words_per_row + (gid.x << 1u);
  let row1_base = (y0 + 1u) * y_words_per_row + (gid.x << 1u);
  yuv_out[row0_base] = y_top0;
  yuv_out[row0_base + 1u] = y_top1;
  yuv_out[row1_base] = y_bot0;
  yuv_out[row1_base + 1u] = y_bot1;

  let uv_idx = gid.y * uv_words_per_row + gid.x;
  yuv_out[y_total_words + uv_idx] = u_word;
  yuv_out[y_total_words + uv_total_words + uv_idx] = v_word;
}

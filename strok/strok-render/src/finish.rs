//! The passes of a `finish` block, applied to a rendered frame.
//!
//! Glow, exposure and vignette are light, so the frame is converted to linear
//! values once and stays there until every pass has run. The passes here are
//! deterministic. Only `shader(...)` needs a graphics device.

use std::sync::OnceLock;

use resvg::tiny_skia::Pixmap;
use strok_core::shader::{FinishJob, FinishStep};

use crate::shader;

/// Red, green and blue. The fourth number is always zero. With it a color fills
/// a register, and the processor works on all of it at once.
type Rgb = [f32; 4];

/// `scale` is output pixels per document unit.
pub(crate) fn apply(pixmap: &mut Pixmap, job: &FinishJob, scale: f64) -> Result<(), String> {
    // Fast cache-hot path for the standard camera finish chain (optional single
    // leading Bloom followed by any combination of Grade, Vignette, Grain, with
    // no Shader pass): avoids allocating the 15 MB full-resolution linear frame
    // and 15 MB bright buffer, and fuses Bloom upsample + Grade + Vignette +
    // Grain + sRGB write into one single row-sequential pass over `pixmap`.
    if try_apply_fused(pixmap, job, scale) {
        return Ok(());
    }
    let mut light = Light::read(pixmap);
    for step in &job.steps {
        match step {
            FinishStep::Bloom {
                amount,
                threshold,
                radius,
            } => light.bloom(*amount as f32, *threshold as f32, (radius * scale) as f32),
            FinishStep::Grade {
                exposure,
                contrast,
                saturation,
            } => light.grade(*exposure as f32, *contrast as f32, *saturation as f32),
            FinishStep::Vignette { amount } => light.vignette(*amount as f32),
            FinishStep::Grain { amount, size } => {
                light.grain(*amount as f32, (size * scale) as f32, job.frame)
            }
            FinishStep::Shader(pass) => {
                let rgba = light.encode();
                let picture = shader::Picture {
                    rgba: &rgba,
                    width: light.width as u32,
                    height: light.height as u32,
                };
                let out = shader::run(pass, picture.width, picture.height, Some(picture))?;
                light.blend(&out);
            }
        }
    }
    light.write(pixmap);
    Ok(())
}

/// Fused single-pass finish when the chain has at most one leading Bloom and
/// only per-pixel steps (Grade, Vignette, Grain) after it.
fn try_apply_fused(pixmap: &mut Pixmap, job: &FinishJob, scale: f64) -> bool {
    let mut bloom_cfg: Option<(f32, f32, f32)> = None;
    let mut seen_pixel_op = false;
    for step in &job.steps {
        match step {
            FinishStep::Bloom {
                amount,
                threshold,
                radius,
            } => {
                if seen_pixel_op || bloom_cfg.is_some() {
                    return false;
                }
                let amt = *amount as f32;
                let rad = (*radius * scale) as f32;
                if amt > 0.0 && rad >= 0.5 {
                    bloom_cfg = Some((amt, *threshold as f32, rad));
                }
            }
            FinishStep::Grade { .. } | FinishStep::Vignette { .. } | FinishStep::Grain { .. } => {
                seen_pixel_op = true;
            }
            FinishStep::Shader(_) => return false,
        }
    }

    let width = pixmap.width() as usize;
    let height = pixmap.height() as usize;
    let table = srgb_to_linear_lut();

    // 1. If Bloom is present, threshold & downsample straight from `pixmap`
    //    into the 3 small glow pyramids without ever allocating a full-res
    //    linear `pixels` or `bright` buffer!
    let mut glows: Vec<(Glow, f32)> = Vec::new();
    if let Some((amount, threshold, radius)) = bloom_cfg {
        let keep = Curve::new(|v| smoothstep(threshold, 1.0, to_srgb(v.min(1.0))));
        let thresh_lin = to_linear(threshold.clamp(0.0, 1.0));
        let scales = [(0.35_f32, 0.5_f32), (1.0, 0.3), (2.6, 0.2)];
        let steps_sz: [usize; 3] = scales.map(|(w, _)| ((radius * w / 6.0) as usize).clamp(1, 64));
        let dims: [(usize, usize); 3] =
            steps_sz.map(|s| (width.div_ceil(s), height.div_ceil(s)));
        let mut accum = [
            vec![[0.0_f32; 4]; dims[0].0 * dims[0].1],
            vec![[0.0_f32; 4]; dims[1].0 * dims[1].1],
            vec![[0.0_f32; 4]; dims[2].0 * dims[2].1],
        ];
        let [a0, a1, a2] = &mut accum;
        let src_data = pixmap.data().as_chunks::<4>().0;
        for y in 0..height {
            let row = &src_data[y * width..(y + 1) * width];
            let (y0, y1, y2) = (y / steps_sz[0], y / steps_sz[1], y / steps_sz[2]);
            let r0 = &mut a0[y0 * dims[0].0..(y0 + 1) * dims[0].0];
            let r1 = &mut a1[y1 * dims[1].0..(y1 + 1) * dims[1].0];
            let r2 = &mut a2[y2 * dims[2].0..(y2 + 1) * dims[2].0];
            for (x, p) in row.iter().enumerate() {
                let a = p[3];
                if a == 0 {
                    continue;
                }
                let c = if a == 255 {
                    [
                        table[usize::from(p[0])],
                        table[usize::from(p[1])],
                        table[usize::from(p[2])],
                    ]
                } else {
                    let inv = 1.0 / f32::from(a);
                    [
                        to_linear((f32::from(p[0]) * inv).min(1.0)),
                        to_linear((f32::from(p[1]) * inv).min(1.0)),
                        to_linear((f32::from(p[2]) * inv).min(1.0)),
                    ]
                };
                let l = 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
                if l <= thresh_lin {
                    continue;
                }
                let k = keep.at(l);
                let (br, bg, bb) = (c[0] * k, c[1] * k, c[2] * k);
                let d0 = &mut r0[x / steps_sz[0]];
                d0[0] += br;
                d0[1] += bg;
                d0[2] += bb;
                let d1 = &mut r1[x / steps_sz[1]];
                d1[0] += br;
                d1[1] += bg;
                d1[2] += bb;
                let d2 = &mut r2[x / steps_sz[2]];
                d2[0] += br;
                d2[1] += bg;
                d2[2] += bb;
            }
        }
        for (idx, (mut pixels, (w_scale, weight))) in accum.into_iter().zip(scales).enumerate() {
            let step = steps_sz[idx];
            let (w, h) = dims[idx];
            if step > 1 {
                let share = 1.0 / (step * step) as f32;
                for p in &mut pixels {
                    p[0] *= share;
                    p[1] *= share;
                    p[2] *= share;
                }
            }
            let reach = ((radius * w_scale / step as f32) * 0.5).round().max(1.0) as usize;
            let mut scratch = vec![[0.0; 4]; w * h];
            let mut col_sum = vec![[0.0; 4]; w];
            for _ in 0..3 {
                box_blur_h(&pixels, &mut scratch, w, h, reach);
                box_blur_v(&scratch, &mut pixels, w, h, reach, &mut col_sum);
            }
            glows.push((
                Glow {
                    step,
                    width: w,
                    height: h,
                    pixels,
                },
                weight * amount,
            ));
        }
    }

    // 2. Precompute per-step auxiliary data (grade curves, grain lattices, bloom columns).
    type DynCurve = Curve<Box<dyn Fn(f32) -> f32>>;
    enum PreparedOp {
        Grade {
            gain: f32,
            contrast: f32,
            saturation: f32,
            curve: Option<DynCurve>,
        },
        Vignette {
            amount: f32,
            cx: f32,
            cy: f32,
            inv_corner: f32,
            inner_r2: f32,
        },
        Grain {
            size: f32,
            gain: f32,
            seed: u64,
            columns: usize,
            lattice: Vec<f32>,
            line: Vec<f32>,
        },
    }
    let mut ops = Vec::new();
    for step in &job.steps {
        match step {
            FinishStep::Grade {
                exposure,
                contrast,
                saturation,
            } => {
                let c = *contrast as f32;
                let curve = (c != 1.0).then(|| {
                    const GREY: f32 = 0.18;
                    Curve::new(Box::new(move |v: f32| GREY * (v / GREY).powf(c))
                        as Box<dyn Fn(f32) -> f32>)
                });
                ops.push(PreparedOp::Grade {
                    gain: (*exposure as f32).exp2(),
                    contrast: c,
                    saturation: *saturation as f32,
                    curve,
                });
            }
            FinishStep::Vignette { amount } => {
                let amt = *amount as f32;
                if amt != 0.0 {
                    let (cx, cy) = (width as f32 * 0.5, height as f32 * 0.5);
                    let corner = (cx * cx + cy * cy).sqrt();
                    ops.push(PreparedOp::Vignette {
                        amount: amt,
                        cx,
                        cy,
                        inv_corner: 1.0 / corner,
                        inner_r2: (0.3 * corner) * (0.3 * corner),
                    });
                }
            }
            FinishStep::Grain { amount, size } => {
                let amt = *amount as f32;
                if amt > 0.0 {
                    let sz = ((*size * scale) as f32).max(1.0);
                    let seed = job.frame + 1;
                    let gain = amt * if sz > 1.0 { 3.0 } else { 2.2 };
                    if sz == 1.0 {
                        // Exact bit-for-bit fast path: when grain size == 1px,
                        // lattice[y * cols + x] is sampled at integer (x, y)
                        // with zero interpolation — skip the 3.7 MB allocation!
                        ops.push(PreparedOp::Grain {
                            size: sz,
                            gain,
                            seed,
                            columns: 0,
                            lattice: Vec::new(),
                            line: Vec::new(),
                        });
                    } else {
                        let columns = (width as f32 / sz) as usize + 2;
                        let rows = (height as f32 / sz) as usize + 2;
                        let mut lattice = Vec::with_capacity(columns * rows);
                        for gy in 0..rows {
                            for gx in 0..columns {
                                lattice.push(
                                    random(gx, gy, seed)
                                        + random(gx, gy, seed ^ 0xA5A5_A5A5)
                                        - 1.0,
                                );
                            }
                        }
                        ops.push(PreparedOp::Grain {
                            size: sz,
                            gain,
                            seed,
                            columns,
                            lattice,
                            line: vec![0.0; columns],
                        });
                    }
                }
            }
            FinishStep::Bloom { .. } | FinishStep::Shader(_) => {}
        }
    }

    struct GlowRow {
        glow: Glow,
        gain: f32,
        columns: Vec<(usize, usize, f32)>,
        line: Vec<Rgb>,
    }
    let place = |v: usize, step: usize, len: usize| {
        let p = ((v as f32 + 0.5) / step as f32 - 0.5).clamp(0.0, (len - 1) as f32);
        let i = (p as usize).min(len.saturating_sub(2));
        (i, (i + 1).min(len - 1), p - i as f32)
    };
    let mut glow_rows: Vec<GlowRow> = glows
        .into_iter()
        .map(|(glow, gain)| {
            let columns = if glow.step == 1 {
                Vec::new()
            } else {
                (0..width)
                    .map(|x| place(x, glow.step, glow.width))
                    .collect()
            };
            let line = vec![[0.0; 4]; glow.width];
            GlowRow {
                glow,
                gain,
                columns,
                line,
            }
        })
        .collect();

    // 3. One single row-sequential pass over `pixmap` (stays L1-hot!):
    //    read -> add glows -> grade -> vignette -> grain -> dither & write.
    let level = linear_to_srgb_255_curve();
    let mut row_rgb = vec![[0.0_f32; 4]; width];
    for (y, dst_row) in pixmap.data_mut().chunks_mut(width * 4).enumerate() {
        let px_row = dst_row.as_chunks_mut::<4>().0;
        for (dst, p) in row_rgb.iter_mut().zip(px_row.iter()) {
            *dst = match p[3] {
                0 => [0.0; 4],
                255 => [
                    table[usize::from(p[0])],
                    table[usize::from(p[1])],
                    table[usize::from(p[2])],
                    0.0,
                ],
                a => {
                    let inv = 1.0 / f32::from(a);
                    [
                        to_linear((f32::from(p[0]) * inv).min(1.0)),
                        to_linear((f32::from(p[1]) * inv).min(1.0)),
                        to_linear((f32::from(p[2]) * inv).min(1.0)),
                        0.0,
                    ]
                }
            };
        }

        for gr in &mut glow_rows {
            if gr.glow.step == 1 {
                let src = &gr.glow.pixels[y * width..(y + 1) * width];
                let gain = gr.gain;
                for (dst, s) in row_rgb.iter_mut().zip(src) {
                    dst[0] += s[0] * gain;
                    dst[1] += s[1] * gain;
                    dst[2] += s[2] * gain;
                }
            } else {
                let (y0, y1, fy) = place(y, gr.glow.step, gr.glow.height);
                let gw = gr.glow.width;
                let above = &gr.glow.pixels[y0 * gw..(y0 + 1) * gw];
                let below = &gr.glow.pixels[y1 * gw..(y1 + 1) * gw];
                let gain = gr.gain;
                for ((out, a), b) in gr.line.iter_mut().zip(above).zip(below) {
                    out[0] = (a[0] + (b[0] - a[0]) * fy) * gain;
                    out[1] = (a[1] + (b[1] - a[1]) * fy) * gain;
                    out[2] = (a[2] + (b[2] - a[2]) * fy) * gain;
                }
                for (dst, &(x0, x1, fx)) in row_rgb.iter_mut().zip(&gr.columns) {
                    let a = gr.line[x0];
                    let b = gr.line[x1];
                    dst[0] += a[0] + (b[0] - a[0]) * fx;
                    dst[1] += a[1] + (b[1] - a[1]) * fx;
                    dst[2] += a[2] + (b[2] - a[2]) * fx;
                }
            }
        }

        for op in &mut ops {
            match op {
                PreparedOp::Grade {
                    gain,
                    contrast,
                    saturation,
                    curve,
                } => {
                    let (g, sat) = (*gain, *saturation);
                    if *contrast == 1.0 {
                        for c in &mut row_rgb {
                            let (r, grn, b) = (c[0] * g, c[1] * g, c[2] * g);
                            let grey = 0.2126 * r + 0.7152 * grn + 0.0722 * b;
                            c[0] = (grey + (r - grey) * sat).max(0.0);
                            c[1] = (grey + (grn - grey) * sat).max(0.0);
                            c[2] = (grey + (b - grey) * sat).max(0.0);
                        }
                    } else if let Some(curve) = curve.as_ref() {
                        for c in &mut row_rgb {
                            let r = curve.at(c[0] * g);
                            let grn = curve.at(c[1] * g);
                            let b = curve.at(c[2] * g);
                            let grey = 0.2126 * r + 0.7152 * grn + 0.0722 * b;
                            c[0] = (grey + (r - grey) * sat).max(0.0);
                            c[1] = (grey + (grn - grey) * sat).max(0.0);
                            c[2] = (grey + (b - grey) * sat).max(0.0);
                        }
                    }
                }
                PreparedOp::Vignette {
                    amount,
                    cx,
                    cy,
                    inv_corner,
                    inner_r2,
                } => {
                    let dy = y as f32 + 0.5 - *cy;
                    let dy2 = dy * dy;
                    let (cx, inv_corner, inner_r2, amount) = (*cx, *inv_corner, *inner_r2, *amount);
                    for (x, c) in row_rgb.iter_mut().enumerate() {
                        let dx = x as f32 + 0.5 - cx;
                        let d2 = dx * dx + dy2;
                        if d2 <= inner_r2 {
                            continue;
                        }
                        let edge = d2.sqrt() * inv_corner;
                        let keep = 1.0 - amount * smoothstep(0.3, 1.1, edge);
                        c[0] *= keep;
                        c[1] *= keep;
                        c[2] *= keep;
                    }
                }
                PreparedOp::Grain {
                    size,
                    gain,
                    seed,
                    columns,
                    lattice,
                    line,
                } => {
                    let gain = *gain;
                    if *size == 1.0 {
                        let seed = *seed;
                        let seed2 = seed ^ 0xA5A5_A5A5;
                        for (x, c) in row_rgb.iter_mut().enumerate() {
                            let n = (random(x, y, seed) + random(x, y, seed2) - 1.0) * gain;
                            let factor = 1.0 + n + n * n * 0.5;
                            let off = n * 0.001;
                            c[0] = (c[0] * factor + off).max(0.0);
                            c[1] = (c[1] * factor + off).max(0.0);
                            c[2] = (c[2] * factor + off).max(0.0);
                        }
                    } else {
                        let fy_pos = y as f32 / *size;
                        let (y0, fy) = (fy_pos as usize, fy_pos.fract());
                        let cols = *columns;
                        let above = &lattice[y0 * cols..(y0 + 1) * cols];
                        let below = &lattice[(y0 + 1) * cols..(y0 + 2) * cols];
                        for ((out, a), b) in line.iter_mut().zip(above).zip(below) {
                            *out = a + (b - a) * fy;
                        }
                        let inv_sz = 1.0 / *size;
                        for (x, c) in row_rgb.iter_mut().enumerate() {
                            let fx_pos = x as f32 * inv_sz;
                            let (x0, fx) = (fx_pos as usize, fx_pos.fract());
                            let n = (line[x0] + (line[x0 + 1] - line[x0]) * fx) * gain;
                            let factor = 1.0 + n + n * n * 0.5;
                            let off = n * 0.001;
                            c[0] = (c[0] * factor + off).max(0.0);
                            c[1] = (c[1] * factor + off).max(0.0);
                            c[2] = (c[2] * factor + off).max(0.0);
                        }
                    }
                }
            }
        }

        for ((x, c), out) in row_rgb.iter().enumerate().zip(px_row.iter_mut()) {
            let a = out[3];
            let noise = random(x, y, 0);
            let r = (level.at(c[0]) + noise) as u8;
            let g = (level.at(c[1]) + noise) as u8;
            let b = (level.at(c[2]) + noise) as u8;
            *out = if a == 255 {
                [r, g, b, 255]
            } else if a == 0 {
                [0, 0, 0, 0]
            } else {
                let au = u32::from(a);
                [
                    ((u32::from(r) * au + 127) / 255) as u8,
                    ((u32::from(g) * au + 127) / 255) as u8,
                    ((u32::from(b) * au + 127) / 255) as u8,
                    a,
                ]
            };
        }
    }
    true
}

/// A frame in linear light, without premultiplied alpha.
struct Light {
    width: usize,
    height: usize,
    pixels: Vec<Rgb>,
    alpha: Vec<u8>,
}

fn to_linear(value: f32) -> f32 {
    if value <= 0.04045 {
        value / 12.92
    } else {
        ((value + 0.055) / 1.055).powf(2.4)
    }
}

fn to_srgb(value: f32) -> f32 {
    if value <= 0.003_130_8 {
        value * 12.92
    } else {
        1.055 * value.powf(1.0 / 2.4) - 0.055
    }
}

/// A function of brightness, worked out once and looked up for every pixel.
/// Indexing by the square root spreads the table evenly over what the eye sees,
/// so 1024 steps up to white are exact to a tenth of a displayed level. Light more
/// than four times as bright as white is rare and gets the exact answer.
struct Curve<F> {
    table: Vec<f32>,
    exact: F,
}

impl<F: Fn(f32) -> f32> Curve<F> {
    const STEPS: usize = 1024;
    /// How many times brighter than white the table goes.
    const TOP: f32 = 4.0;

    fn new(exact: F) -> Self {
        let last = Self::STEPS as f32 * Self::TOP.sqrt();
        let table = (0..=last as usize + 1)
            .map(|i| {
                let root = i as f32 / Self::STEPS as f32;
                exact(root * root)
            })
            .collect();
        Self { table, exact }
    }

    fn at(&self, value: f32) -> f32 {
        if value > Self::TOP {
            return (self.exact)(value);
        }
        let at = value.max(0.0).sqrt() * Self::STEPS as f32;
        let i = at as usize;
        let (a, b) = (self.table[i], self.table[i + 1]);
        a + (b - a) * (at - i as f32)
    }
}

/// A repeatable random number in 0..1.
fn random(x: usize, y: usize, seed: u64) -> f32 {
    let mut v = (x as u64) ^ ((y as u64) << 24) ^ seed.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    v = (v ^ (v >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    v = (v ^ (v >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    ((v ^ (v >> 31)) >> 40) as f32 / (1u64 << 24) as f32
}

fn luma(c: Rgb) -> f32 {
    0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]
}

fn smoothstep(from: f32, to: f32, x: f32) -> f32 {
    let t = ((x - from) / (to - from).max(1e-6)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn srgb_to_linear_lut() -> &'static [f32; 256] {
    static LUT: OnceLock<[f32; 256]> = OnceLock::new();
    LUT.get_or_init(|| std::array::from_fn(|v| to_linear(v as f32 / 255.0)))
}

type FnCurve = Curve<fn(f32) -> f32>;

fn linear_to_srgb_255_curve() -> &'static FnCurve {
    static CURVE: OnceLock<FnCurve> = OnceLock::new();
    fn exact(v: f32) -> f32 {
        to_srgb(v.min(1.0)) * 255.0
    }
    CURVE.get_or_init(|| Curve::new(exact as fn(f32) -> f32))
}

impl Light {
    fn read(pixmap: &Pixmap) -> Self {
        let table = srgb_to_linear_lut();
        let source = pixmap.data().as_chunks::<4>().0;
        let mut pixels = Vec::with_capacity(source.len());
        let mut alpha = Vec::with_capacity(source.len());
        for p in source {
            let a = p[3];
            alpha.push(a);
            pixels.push(match a {
                0 => [0.0; 4],
                255 => [
                    table[usize::from(p[0])],
                    table[usize::from(p[1])],
                    table[usize::from(p[2])],
                    0.0,
                ],
                a => {
                    let inv = 1.0 / f32::from(a);
                    [
                        to_linear((f32::from(p[0]) * inv).min(1.0)),
                        to_linear((f32::from(p[1]) * inv).min(1.0)),
                        to_linear((f32::from(p[2]) * inv).min(1.0)),
                        0.0,
                    ]
                }
            });
        }
        Self {
            width: pixmap.width() as usize,
            height: pixmap.height() as usize,
            pixels,
            alpha,
        }
    }

    /// Straight-alpha RGBA8, rounded with one level of noise so that smooth
    /// gradients do not turn into bands.
    fn encode(&self) -> Vec<u8> {
        let level = linear_to_srgb_255_curve();
        let mut out = vec![0; self.pixels.len() * 4];
        let rows = self
            .pixels
            .chunks(self.width)
            .zip(self.alpha.chunks(self.width));
        for ((y, (pixels, alpha)), out) in rows.enumerate().zip(out.chunks_mut(self.width * 4)) {
            let out = out.as_chunks_mut::<4>().0.iter_mut();
            for ((x, (pixel, &a)), out) in pixels.iter().zip(alpha).enumerate().zip(out) {
                let noise = random(x, y, 0);
                *out = [
                    (level.at(pixel[0]) + noise) as u8,
                    (level.at(pixel[1]) + noise) as u8,
                    (level.at(pixel[2]) + noise) as u8,
                    a,
                ];
            }
        }
        out
    }

    fn write(&self, pixmap: &mut Pixmap) {
        let level = linear_to_srgb_255_curve();
        let rows = self
            .pixels
            .chunks(self.width)
            .zip(self.alpha.chunks(self.width));
        for ((y, (pixels, alpha)), dst_row) in rows
            .enumerate()
            .zip(pixmap.data_mut().chunks_mut(self.width * 4))
        {
            let dst_pixels = dst_row.as_chunks_mut::<4>().0;
            for ((x, (pixel, &a)), out) in pixels.iter().zip(alpha).enumerate().zip(dst_pixels) {
                let noise = random(x, y, 0);
                let r = (level.at(pixel[0]) + noise) as u8;
                let g = (level.at(pixel[1]) + noise) as u8;
                let b = (level.at(pixel[2]) + noise) as u8;
                *out = if a == 255 {
                    [r, g, b, 255]
                } else if a == 0 {
                    [0, 0, 0, 0]
                } else {
                    let au = u32::from(a);
                    [
                        ((u32::from(r) * au + 127) / 255) as u8,
                        ((u32::from(g) * au + 127) / 255) as u8,
                        ((u32::from(b) * au + 127) / 255) as u8,
                        a,
                    ]
                };
            }
        }
    }

    /// Lay a shader's straight-alpha output over the frame.
    fn blend(&mut self, rgba: &[u8]) {
        let table = srgb_to_linear_lut();
        for (pixel, p) in self.pixels.iter_mut().zip(rgba.as_chunks::<4>().0) {
            let a_u8 = p[3];
            if a_u8 == 0 {
                continue;
            }
            let r = table[usize::from(p[0])];
            let g = table[usize::from(p[1])];
            let b = table[usize::from(p[2])];
            if a_u8 == 255 {
                *pixel = [r, g, b, 0.0];
            } else {
                let a = f32::from(a_u8) * (1.0 / 255.0);
                pixel[0] += (r - pixel[0]) * a;
                pixel[1] += (g - pixel[1]) * a;
                pixel[2] += (b - pixel[2]) * a;
            }
        }
    }

    fn bloom(&mut self, amount: f32, threshold: f32, radius: f32) {
        if amount <= 0.0 || radius < 0.5 {
            return;
        }
        let keep = Curve::new(|v| smoothstep(threshold, 1.0, to_srgb(v.min(1.0))));
        let thresh_lin = to_linear(threshold.clamp(0.0, 1.0));
        let bright: Vec<Rgb> = self
            .pixels
            .iter()
            .map(|c| {
                let l = luma(*c);
                if l <= thresh_lin {
                    [0.0; 4]
                } else {
                    let k = keep.at(l);
                    [c[0] * k, c[1] * k, c[2] * k, 0.0]
                }
            })
            .collect();
        // A lens spreads light in a tight core and a wide, faint skirt. Three
        // widths together look like that, where one looks like a blur.
        for (width, weight) in [(0.35, 0.5), (1.0, 0.3), (2.6, 0.2)] {
            let glow = Glow::spread(&bright, self.width, self.height, radius * width);
            glow.add_to(&mut self.pixels, self.width, weight * amount);
        }
    }

    fn grade(&mut self, exposure: f32, contrast: f32, saturation: f32) {
        // Contrast pivots around the middle grey of a photograph.
        const GREY: f32 = 0.18;
        let gain = exposure.exp2();
        if contrast == 1.0 {
            for pixel in &mut self.pixels {
                let c = [pixel[0] * gain, pixel[1] * gain, pixel[2] * gain, 0.0];
                let grey = luma(c);
                *pixel = [
                    (grey + (c[0] - grey) * saturation).max(0.0),
                    (grey + (c[1] - grey) * saturation).max(0.0),
                    (grey + (c[2] - grey) * saturation).max(0.0),
                    0.0,
                ];
            }
            return;
        }
        let curve = Curve::new(|v| GREY * (v / GREY).powf(contrast));
        for pixel in &mut self.pixels {
            let c = [
                curve.at(pixel[0] * gain),
                curve.at(pixel[1] * gain),
                curve.at(pixel[2] * gain),
                0.0,
            ];
            let grey = luma(c);
            *pixel = [
                (grey + (c[0] - grey) * saturation).max(0.0),
                (grey + (c[1] - grey) * saturation).max(0.0),
                (grey + (c[2] - grey) * saturation).max(0.0),
                0.0,
            ];
        }
    }

    fn vignette(&mut self, amount: f32) {
        if amount == 0.0 {
            return;
        }
        let (cx, cy) = (self.width as f32 * 0.5, self.height as f32 * 0.5);
        let corner = (cx * cx + cy * cy).sqrt();
        let inv_corner = 1.0 / corner;
        let inner_r2 = (0.3 * corner) * (0.3 * corner);
        for (y, row) in self.pixels.chunks_mut(self.width).enumerate() {
            let dy = y as f32 + 0.5 - cy;
            let dy2 = dy * dy;
            for (x, pixel) in row.iter_mut().enumerate() {
                let dx = x as f32 + 0.5 - cx;
                let d2 = dx * dx + dy2;
                if d2 <= inner_r2 {
                    continue;
                }
                let edge = d2.sqrt() * inv_corner;
                let keep = 1.0 - amount * smoothstep(0.3, 1.1, edge);
                pixel[0] *= keep;
                pixel[1] *= keep;
                pixel[2] *= keep;
            }
        }
    }

    fn grain(&mut self, amount: f32, size: f32, frame: u64) {
        if amount <= 0.0 {
            return;
        }
        let size = size.max(1.0);
        let columns = (self.width as f32 / size) as usize + 2;
        let rows = (self.height as f32 / size) as usize + 2;
        let seed = frame + 1;
        // The sum of two even distributions is close to a bell curve.
        let lattice: Vec<f32> = (0..columns * rows)
            .map(|i| {
                let (x, y) = (i % columns, i / columns);
                random(x, y, seed) + random(x, y, seed ^ 0xA5A5_A5A5) - 1.0
            })
            .collect();
        // Interpolating between grains averages them, so make up for it.
        let gain = amount * if size > 1.0 { 3.0 } else { 2.2 };
        let mut line = vec![0.0; columns];
        for (y, row) in self.pixels.chunks_mut(self.width).enumerate() {
            let y = y as f32 / size;
            let (y0, fy) = (y as usize, y.fract());
            let above = &lattice[y0 * columns..][..columns];
            let below = &lattice[(y0 + 1) * columns..][..columns];
            for ((out, a), b) in line.iter_mut().zip(above).zip(below) {
                *out = a + (b - a) * fy;
            }
            for (x, pixel) in row.iter_mut().enumerate() {
                let x = x as f32 / size;
                let (x0, fx) = (x as usize, x.fract());
                let n = (line[x0] + (line[x0 + 1] - line[x0]) * fx) * gain;
                // Film responds to the logarithm of light, so grain scales it.
                // The small constant keeps deep shadows from being perfectly
                // clean.
                let factor = 1.0 + n + n * n * 0.5;
                *pixel = pixel.map(|c| (c * factor + n * 0.001).max(0.0));
                pixel[3] = 0.0;
            }
        }
    }
}

/// A blurred copy of the frame. A wide blur has no fine detail, so it is
/// computed at reduced size.
struct Glow {
    step: usize,
    width: usize,
    height: usize,
    pixels: Vec<Rgb>,
}

impl Glow {
    fn spread(source: &[Rgb], width: usize, height: usize, radius: f32) -> Self {
        let step = ((radius / 6.0) as usize).clamp(1, 64);
        let (w, h) = (width.div_ceil(step), height.div_ceil(step));
        let mut pixels = if step == 1 {
            source.to_vec()
        } else {
            let mut down = vec![[0.0; 4]; w * h];
            for (rows, out) in source.chunks(width * step).zip(down.chunks_mut(w)) {
                for row in rows.chunks(width) {
                    for (block, out) in row.chunks(step).zip(&mut *out) {
                        for c in block {
                            out[0] += c[0];
                            out[1] += c[1];
                            out[2] += c[2];
                        }
                    }
                }
            }
            let share = 1.0 / (step * step) as f32;
            for p in &mut down {
                p[0] *= share;
                p[1] *= share;
                p[2] *= share;
            }
            down
        };
        // Three box blurs in a row are very close to a Gaussian.
        // Separable horizontal + vertical passes stay row-sequential in cache
        // (no cache-thrashing transpose).
        let reach = ((radius / step as f32) * 0.5).round().max(1.0) as usize;
        let mut scratch = vec![[0.0; 4]; w * h];
        let mut col_sum = vec![[0.0; 4]; w];
        for _ in 0..3 {
            box_blur_h(&pixels, &mut scratch, w, h, reach);
            box_blur_v(&scratch, &mut pixels, w, h, reach, &mut col_sum);
        }
        Self {
            step,
            width: w,
            height: h,
            pixels,
        }
    }

    /// Add the glow to a full-size frame, smoothly enlarged.
    fn add_to(&self, pixels: &mut [Rgb], width: usize, gain: f32) {
        if self.step == 1 {
            for (dst, src) in pixels.iter_mut().zip(&self.pixels) {
                dst[0] += src[0] * gain;
                dst[1] += src[1] * gain;
                dst[2] += src[2] * gain;
            }
            return;
        }
        // The two nearest samples, and how far it is from the first to the
        // second.
        let place = |v: usize, len: usize| {
            let p = ((v as f32 + 0.5) / self.step as f32 - 0.5).clamp(0.0, (len - 1) as f32);
            let i = (p as usize).min(len.saturating_sub(2));
            (i, (i + 1).min(len - 1), p - i as f32)
        };
        let columns: Vec<_> = (0..width).map(|x| place(x, self.width)).collect();
        let mut line = vec![[0.0; 4]; self.width];
        for (y, row) in pixels.chunks_mut(width).enumerate() {
            let (y0, y1, fy) = place(y, self.height);
            let above = &self.pixels[y0 * self.width..][..self.width];
            let below = &self.pixels[y1 * self.width..][..self.width];
            for ((out, a), b) in line.iter_mut().zip(above).zip(below) {
                out[0] = (a[0] + (b[0] - a[0]) * fy) * gain;
                out[1] = (a[1] + (b[1] - a[1]) * fy) * gain;
                out[2] = (a[2] + (b[2] - a[2]) * fy) * gain;
            }
            for (pixel, &(x0, x1, fx)) in row.iter_mut().zip(&columns) {
                let a = line[x0];
                let b = line[x1];
                pixel[0] += a[0] + (b[0] - a[0]) * fx;
                pixel[1] += a[1] + (b[1] - a[1]) * fx;
                pixel[2] += a[2] + (b[2] - a[2]) * fx;
            }
        }
    }
}

/// Horizontal box blur, sequential row read and sequential row write.
fn box_blur_h(source: &[Rgb], out: &mut [Rgb], width: usize, height: usize, reach: usize) {
    let share = 1.0 / (2 * reach + 1) as f32;
    let init = reach.min(width);
    for (row, dst) in source.chunks_exact(width).zip(out.chunks_exact_mut(width)).take(height) {
        let mut s0 = 0.0_f32;
        let mut s1 = 0.0_f32;
        let mut s2 = 0.0_f32;
        for c in &row[..init] {
            s0 += c[0];
            s1 += c[1];
            s2 += c[2];
        }
        for x in 0..width {
            if let Some(c) = row.get(x + reach) {
                s0 += c[0];
                s1 += c[1];
                s2 += c[2];
            }
            dst[x] = [
                s0.max(0.0) * share,
                s1.max(0.0) * share,
                s2.max(0.0) * share,
                0.0,
            ];
            if x >= reach {
                let c = row[x - reach];
                s0 -= c[0];
                s1 -= c[1];
                s2 -= c[2];
            }
        }
    }
}

/// Vertical box blur using a row-wide running sum so all memory accesses are
/// contiguous across `x` (auto-vectorized, zero cache-thrashing transposes).
fn box_blur_v(
    source: &[Rgb],
    out: &mut [Rgb],
    width: usize,
    height: usize,
    reach: usize,
    col_sum: &mut [Rgb],
) {
    let share = 1.0 / (2 * reach + 1) as f32;
    col_sum.fill([0.0; 4]);
    let init = reach.min(height);
    for y in 0..init {
        let row = &source[y * width..(y + 1) * width];
        for (sum, c) in col_sum.iter_mut().zip(row) {
            sum[0] += c[0];
            sum[1] += c[1];
            sum[2] += c[2];
        }
    }
    for y in 0..height {
        if y + reach < height {
            let add_row = &source[(y + reach) * width..(y + reach + 1) * width];
            for (sum, c) in col_sum.iter_mut().zip(add_row) {
                sum[0] += c[0];
                sum[1] += c[1];
                sum[2] += c[2];
            }
        }
        let dst = &mut out[y * width..(y + 1) * width];
        for (d, sum) in dst.iter_mut().zip(col_sum.iter()) {
            d[0] = sum[0].max(0.0) * share;
            d[1] = sum[1].max(0.0) * share;
            d[2] = sum[2].max(0.0) * share;
            d[3] = 0.0;
        }
        if y >= reach {
            let sub_row = &source[(y - reach) * width..(y - reach + 1) * width];
            for (sum, c) in col_sum.iter_mut().zip(sub_row) {
                sum[0] -= c[0];
                sum[1] -= c[1];
                sum[2] -= c[2];
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use resvg::tiny_skia::Color;

    fn frame(width: u32, height: u32, color: [u8; 3]) -> Pixmap {
        let mut pixmap = Pixmap::new(width, height).unwrap();
        pixmap.fill(Color::from_rgba8(color[0], color[1], color[2], 255));
        pixmap
    }

    fn run(pixmap: &mut Pixmap, frame: u64, step: FinishStep) {
        let job = FinishJob {
            steps: vec![step],
            frame,
        };
        apply(pixmap, &job, 1.0).unwrap();
    }

    fn level(pixmap: &Pixmap, x: u32, y: u32) -> u8 {
        pixmap.pixel(x, y).unwrap().green()
    }

    #[test]
    fn a_curve_stays_within_a_tenth_of_a_displayed_level() {
        let curve = Curve::new(|v| to_srgb(v) * 255.0);
        for i in 0..=100_000 {
            let v = (i as f32 / 80_000.0).powi(2);
            let miss = (curve.at(v) - to_srgb(v) * 255.0).abs();
            assert!(miss < 0.1, "off by {miss} at {v}");
        }
    }

    #[test]
    fn a_neutral_grade_keeps_every_color() {
        for v in [0, 1, 7, 64, 128, 200, 254, 255] {
            let mut p = frame(8, 8, [v, v, v]);
            run(
                &mut p,
                0,
                FinishStep::Grade {
                    exposure: 0.0,
                    contrast: 1.0,
                    saturation: 1.0,
                },
            );
            for x in 0..8 {
                assert!(
                    level(&p, x, 3).abs_diff(v) <= 1,
                    "{v} became {}",
                    level(&p, x, 3)
                );
            }
        }
    }

    #[test]
    fn bloom_lights_the_dark_around_a_bright_spot_and_fades_with_distance() {
        let mut p = frame(120, 120, [0, 0, 0]);
        for y in 54..66 {
            for x in 54..66 {
                p.data_mut()[(y * 120 + x) * 4..][..4].copy_from_slice(&[255; 4]);
            }
        }
        run(
            &mut p,
            0,
            FinishStep::Bloom {
                amount: 1.0,
                threshold: 0.7,
                radius: 20.0,
            },
        );
        let (near, far) = (level(&p, 72, 60), level(&p, 95, 60));
        assert!(near > far && far > 0, "near {near}, far {far}");
        assert!(near.abs_diff(level(&p, 47, 60)) <= 2, "the glow is even");
        assert!(near.abs_diff(level(&p, 60, 72)) <= 2, "the glow is round");
    }

    #[test]
    fn bloom_ignores_colors_below_the_threshold() {
        let mut p = frame(40, 40, [100, 100, 100]);
        run(
            &mut p,
            0,
            FinishStep::Bloom {
                amount: 1.0,
                threshold: 0.7,
                radius: 10.0,
            },
        );
        assert!(level(&p, 20, 20).abs_diff(100) <= 1);
    }

    #[test]
    fn grain_changes_per_frame_repeats_per_seed_and_keeps_the_brightness() {
        let step = || FinishStep::Grain {
            amount: 0.06,
            size: 1.0,
        };
        let render = |index| {
            let mut p = frame(64, 64, [128, 128, 128]);
            run(&mut p, index, step());
            p.take()
        };
        assert_eq!(render(3), render(3));
        assert_ne!(render(3), render(4));
        let pixels = render(3);
        let mean = pixels.iter().step_by(4).map(|v| f64::from(*v)).sum::<f64>() / 4096.0;
        assert!((mean - 128.0).abs() < 4.0, "mean {mean}");
    }

    #[test]
    fn vignette_darkens_corners_and_leaves_the_center() {
        let mut p = frame(90, 60, [200, 200, 200]);
        run(&mut p, 0, FinishStep::Vignette { amount: 0.6 });
        assert!(level(&p, 45, 30).abs_diff(200) <= 1);
        assert!(level(&p, 0, 0) < 160);
    }
}

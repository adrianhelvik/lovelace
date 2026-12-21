//! The passes of a `finish` block, applied to a rendered frame.
//!
//! Glow, exposure and vignette are light, so the frame is converted to linear
//! values once and stays there until every pass has run. The passes here are
//! deterministic. Only `shader(...)` needs a graphics device.

use resvg::tiny_skia::Pixmap;
use strok_core::shader::{FinishJob, FinishStep};

use crate::shader;

type Rgb = [f32; 3];

/// `scale` is output pixels per document unit.
pub(crate) fn apply(pixmap: &mut Pixmap, job: &FinishJob, scale: f64) -> Result<(), String> {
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

/// `to_srgb` for a whole frame. Indexing by the square root spreads the table
/// evenly over what the eye sees, so 1024 steps are exact to a tenth of a
/// displayed level.
struct Encoder(Vec<f32>);

impl Encoder {
    const STEPS: usize = 1024;

    fn new() -> Self {
        Self(
            (0..=Self::STEPS + 1)
                .map(|i| {
                    let root = i as f32 / Self::STEPS as f32;
                    to_srgb(root * root) * 255.0
                })
                .collect(),
        )
    }

    /// The displayed level, 0 to 255, before rounding.
    fn level(&self, value: f32) -> f32 {
        let at = value.clamp(0.0, 1.0).sqrt() * Self::STEPS as f32;
        let i = at as usize;
        let (a, b) = (self.0[i], self.0[i + 1]);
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

impl Light {
    fn read(pixmap: &Pixmap) -> Self {
        let table: Vec<f32> = (0..256).map(|v| to_linear(v as f32 / 255.0)).collect();
        let source = pixmap.data().as_chunks::<4>().0;
        let pixels = source
            .iter()
            .map(|p| match p[3] {
                0 => [0.0; 3],
                255 => [
                    table[p[0] as usize],
                    table[p[1] as usize],
                    table[p[2] as usize],
                ],
                a => [p[0], p[1], p[2]].map(|c| to_linear((c as f32 / a as f32).min(1.0))),
            })
            .collect();
        Self {
            width: pixmap.width() as usize,
            height: pixmap.height() as usize,
            pixels,
            alpha: source.iter().map(|p| p[3]).collect(),
        }
    }

    /// Straight-alpha RGBA8, rounded with one level of noise so that smooth
    /// gradients do not turn into bands.
    fn encode(&self) -> Vec<u8> {
        let encoder = Encoder::new();
        let mut out = Vec::with_capacity(self.pixels.len() * 4);
        for (i, (pixel, alpha)) in self.pixels.iter().zip(&self.alpha).enumerate() {
            let noise = random(i % self.width, i / self.width, 0);
            out.extend(pixel.map(|c| (encoder.level(c) + noise) as u8));
            out.push(*alpha);
        }
        out
    }

    fn write(&self, pixmap: &mut Pixmap) {
        let rgba = self.encode();
        let pairs = rgba.as_chunks::<4>().0.iter();
        for (out, p) in pixmap
            .data_mut()
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(pairs)
        {
            let a = u32::from(p[3]);
            let premultiply = |c: u8| ((u32::from(c) * a + 127) / 255) as u8;
            *out = [
                premultiply(p[0]),
                premultiply(p[1]),
                premultiply(p[2]),
                p[3],
            ];
        }
    }

    /// Lay a shader's straight-alpha output over the frame.
    fn blend(&mut self, rgba: &[u8]) {
        for (pixel, p) in self.pixels.iter_mut().zip(rgba.as_chunks::<4>().0) {
            let a = f32::from(p[3]) / 255.0;
            for (c, v) in pixel.iter_mut().zip(p) {
                *c += (to_linear(f32::from(*v) / 255.0) - *c) * a;
            }
        }
    }

    fn bloom(&mut self, amount: f32, threshold: f32, radius: f32) {
        if amount <= 0.0 || radius < 0.5 {
            return;
        }
        let bright: Vec<Rgb> = self
            .pixels
            .iter()
            .map(|c| {
                let keep = smoothstep(threshold, 1.0, to_srgb(luma(*c).min(1.0)));
                c.map(|v| v * keep)
            })
            .collect();
        // A lens spreads light in a tight core and a wide, faint skirt. Three
        // widths together look like that, where one looks like a blur.
        for (width, weight) in [(0.35, 0.5), (1.0, 0.3), (2.6, 0.2)] {
            let glow = Glow::spread(&bright, self.width, self.height, radius * width);
            for y in 0..self.height {
                for x in 0..self.width {
                    let g = glow.at(x, y);
                    let pixel = &mut self.pixels[y * self.width + x];
                    for (c, v) in pixel.iter_mut().zip(g) {
                        *c += v * weight * amount;
                    }
                }
            }
        }
    }

    fn grade(&mut self, exposure: f32, contrast: f32, saturation: f32) {
        // Contrast pivots around the middle grey of a photograph.
        const GREY: f32 = 0.18;
        let gain = exposure.exp2();
        for pixel in &mut self.pixels {
            let mut c = pixel.map(|v| v * gain);
            if contrast != 1.0 {
                c = c.map(|v| GREY * (v / GREY).powf(contrast));
            }
            let grey = luma(c);
            *pixel = c.map(|v| (grey + (v - grey) * saturation).max(0.0));
        }
    }

    fn vignette(&mut self, amount: f32) {
        let (cx, cy) = (self.width as f32 / 2.0, self.height as f32 / 2.0);
        let corner = (cx * cx + cy * cy).sqrt();
        for (i, pixel) in self.pixels.iter_mut().enumerate() {
            let dx = (i % self.width) as f32 + 0.5 - cx;
            let dy = (i / self.width) as f32 + 0.5 - cy;
            let edge = (dx * dx + dy * dy).sqrt() / corner;
            let keep = 1.0 - amount * smoothstep(0.3, 1.1, edge);
            *pixel = pixel.map(|c| c * keep);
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
        for (i, pixel) in self.pixels.iter_mut().enumerate() {
            let x = (i % self.width) as f32 / size;
            let y = (i / self.width) as f32 / size;
            let (x0, y0) = (x as usize, y as usize);
            let (fx, fy) = (x - x0 as f32, y - y0 as f32);
            let at = y0 * columns + x0;
            let top = lattice[at] + (lattice[at + 1] - lattice[at]) * fx;
            let below = at + columns;
            let bottom = lattice[below] + (lattice[below + 1] - lattice[below]) * fx;
            let n = (top + (bottom - top) * fy) * gain;
            // Film responds to the logarithm of light, so grain scales it. The
            // small constant keeps deep shadows from being perfectly clean.
            let factor = 1.0 + n + n * n * 0.5;
            *pixel = pixel.map(|c| (c * factor + n * 0.001).max(0.0));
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
        let mut pixels = vec![[0.0; 3]; w * h];
        for (y, row) in source.chunks(width).enumerate() {
            for (x, c) in row.iter().enumerate() {
                let out = &mut pixels[(y / step) * w + x / step];
                for (o, v) in out.iter_mut().zip(c) {
                    *o += v;
                }
            }
        }
        let share = 1.0 / (step * step) as f32;
        for p in &mut pixels {
            *p = p.map(|v| v * share);
        }
        // Three box blurs in a row are very close to a Gaussian.
        let reach = ((radius / step as f32) * 0.5).round().max(1.0) as usize;
        let mut scratch = pixels.clone();
        for _ in 0..3 {
            box_blur(&pixels, &mut scratch, w, h, reach);
            box_blur(&scratch, &mut pixels, h, w, reach);
        }
        Self {
            step,
            width: w,
            height: h,
            pixels,
        }
    }

    fn at(&self, x: usize, y: usize) -> Rgb {
        let place = |v: usize, len: usize| {
            let p = ((v as f32 + 0.5) / self.step as f32 - 0.5).clamp(0.0, (len - 1) as f32);
            let i = (p as usize).min(len.saturating_sub(2));
            (i, (i + 1).min(len - 1), p - i as f32)
        };
        let (x0, x1, fx) = place(x, self.width);
        let (y0, y1, fy) = place(y, self.height);
        let p = |x: usize, y: usize| self.pixels[y * self.width + x];
        let (a, b, c, d) = (p(x0, y0), p(x1, y0), p(x0, y1), p(x1, y1));
        std::array::from_fn(|i| {
            let top = a[i] + (b[i] - a[i]) * fx;
            let bottom = c[i] + (d[i] - c[i]) * fx;
            top + (bottom - top) * fy
        })
    }
}

/// Blur along each row and write the result transposed, so two calls blur both
/// directions and restore the layout. Light outside the frame counts as dark.
fn box_blur(source: &[Rgb], out: &mut [Rgb], width: usize, height: usize, reach: usize) {
    let share = 1.0 / (2 * reach + 1) as f32;
    for (y, row) in source.chunks(width).enumerate() {
        let mut sum = [0.0_f32; 3];
        let add = |sum: &mut Rgb, i: usize, sign: f32| {
            if let Some(c) = row.get(i) {
                for (s, v) in sum.iter_mut().zip(c) {
                    *s += v * sign;
                }
            }
        };
        for i in 0..reach {
            add(&mut sum, i, 1.0);
        }
        for x in 0..width {
            add(&mut sum, x + reach, 1.0);
            out[x * height + y] = sum.map(|v| v.max(0.0) * share);
            if x >= reach {
                add(&mut sum, x - reach, -1.0);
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

//! Light from the sky, computed from how air scatters sunlight.
//!
//! The method and its constants are from Hillaire, "A Scalable and Production
//! Ready Sky and Atmosphere Rendering Technique" (2020). The result is a map
//! of the whole sky, plus tables for picking directions by brightness.

use strok_core::world::vector::{add, dot, scale, unit};
use strok_core::world::Vec3;

pub const WIDTH: usize = 512;
pub const HEIGHT: usize = 256;

const PI: f64 = std::f64::consts::PI;
const GROUND: f64 = 6360.0;
const TOP: f64 = 6460.0;
/// Radius of the sun as seen from the ground.
pub const SUN_RADIUS: f64 = 0.004675;

/// A sky in linear light, where the sun outside the atmosphere has strength 1.
#[derive(Clone)]
pub struct Sky {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<[f32; 3]>,
    /// Direction toward the sun and the light it gives, if it is up.
    pub sun: Option<(Vec3, Vec3)>,
    /// Light on a level surface, from the sky alone.
    pub level: Vec3,
}

struct Air {
    haze: f64,
    clear: Vec<Vec3>,
    many: Vec<Vec3>,
}

/// What a kilometer of air does at some height.
struct Bit {
    rayleigh: Vec3,
    mie: f64,
    lost: Vec3,
}

const CLEAR_W: usize = 128;
const CLEAR_H: usize = 32;
const MANY: usize = 24;

impl Air {
    fn new(haze: f64) -> Self {
        let mut air = Self {
            haze,
            clear: Vec::new(),
            many: Vec::new(),
        };
        for y in 0..CLEAR_H {
            for x in 0..CLEAR_W {
                let height = (y as f64 / (CLEAR_H - 1) as f64).powi(2) * (TOP - GROUND);
                let up = x as f64 / (CLEAR_W - 1) as f64 * 1.3 - 0.3;
                air.clear.push(air.passes(height, up));
            }
        }
        for y in 0..MANY {
            for x in 0..MANY {
                let height = (y as f64 / (MANY - 1) as f64).powi(2) * (TOP - GROUND);
                let sun = x as f64 / (MANY - 1) as f64 * 1.3 - 0.3;
                let value = air.scattered_again(height.max(0.01), sun);
                air.many.push(value);
            }
        }
        air
    }

    fn at(&self, height: f64) -> Bit {
        let thin = (-height / 8.0).exp();
        let low = (-height / 1.2).exp() * self.haze;
        let ozone = (if height < 25.0 {
            height / 15.0 - 2.0 / 3.0
        } else {
            -height / 15.0 + 8.0 / 3.0
        })
        .clamp(0.0, 1.0);
        let rayleigh = [0.005802 * thin, 0.013558 * thin, 0.033100 * thin];
        let eaten = [0.000650 * ozone, 0.001881 * ozone, 0.000085 * ozone];
        Bit {
            rayleigh,
            mie: 0.003996 * low,
            lost: std::array::from_fn(|i| rayleigh[i] + 0.004440 * low + eaten[i]),
        }
    }

    /// Share of light that gets from the edge of space to a height.
    fn passes(&self, height: f64, up: f64) -> Vec3 {
        let r = GROUND + height.max(0.001);
        if let Some(d) = hit(r, up, GROUND) {
            if d > 0.0 {
                return [0.0; 3];
            }
        }
        let far = hit(r, up, TOP).unwrap_or(0.0);
        let steps = 40;
        let dt = far / f64::from(steps);
        let mut depth = [0.0; 3];
        for i in 0..steps {
            let t = (f64::from(i) + 0.5) * dt;
            let h = (r * r + t * t + 2.0 * r * t * up).sqrt() - GROUND;
            depth = add(depth, scale(self.at(h.max(0.0)).lost, dt));
        }
        depth.map(|d| (-d).exp())
    }

    fn table(values: &[Vec3], w: usize, h: usize, height: f64, up: f64) -> Vec3 {
        let x = ((up + 0.3) / 1.3).clamp(0.0, 1.0) * (w - 1) as f64;
        let y = (height / (TOP - GROUND)).clamp(0.0, 1.0).sqrt() * (h - 1) as f64;
        let (x0, y0) = ((x as usize).min(w - 2), (y as usize).min(h - 2));
        let (fx, fy) = (x - x0 as f64, y - y0 as f64);
        std::array::from_fn(|i| {
            let v = |x: usize, y: usize| values[y * w + x][i];
            let a = v(x0, y0) + (v(x0 + 1, y0) - v(x0, y0)) * fx;
            let b = v(x0, y0 + 1) + (v(x0 + 1, y0 + 1) - v(x0, y0 + 1)) * fx;
            a + (b - a) * fy
        })
    }

    fn sunlight(&self, height: f64, up: f64) -> Vec3 {
        if up < -0.3 {
            return [0.0; 3];
        }
        Self::table(&self.clear, CLEAR_W, CLEAR_H, height, up)
    }

    /// Light that has bounced twice or more, the same from every direction.
    fn scattered_again(&self, height: f64, sun: f64) -> Vec3 {
        let toward = [(1.0 - sun * sun).max(0.0).sqrt(), sun, 0.0];
        let (mut light, mut share) = ([0.0; 3], [0.0; 3]);
        let n = 8;
        for i in 0..n {
            for j in 0..n {
                let up = 1.0 - 2.0 * (f64::from(i) + 0.5) / f64::from(n);
                let turn = 2.0 * PI * (f64::from(j) + 0.5) / f64::from(n);
                let side = (1.0 - up * up).sqrt();
                let d = [side * turn.cos(), up, side * turn.sin()];
                let r = GROUND + height;
                let ground = hit(r, up, GROUND).filter(|d| *d > 0.0);
                let far = ground.or_else(|| hit(r, up, TOP)).unwrap_or(0.0);
                let steps = 16;
                let dt = far / f64::from(steps);
                let mut left = [1.0; 3];
                for k in 0..steps {
                    let t = (f64::from(k) + 0.5) * dt;
                    let p = add([0.0, r, 0.0], scale(d, t));
                    let here = dot(p, p).sqrt();
                    let bit = self.at((here - GROUND).max(0.0));
                    let sun_up = dot(p, toward) / here;
                    let sunny = self.sunlight(here - GROUND, sun_up);
                    for c in 0..3 {
                        let spread = bit.rayleigh[c] + bit.mie;
                        let through = (-bit.lost[c] * dt).exp();
                        let gain = (1.0 - through) / bit.lost[c].max(1e-12);
                        light[c] += left[c] * spread * sunny[c] / (4.0 * PI) * gain;
                        share[c] += left[c] * spread * gain;
                        left[c] *= through;
                    }
                }
                if ground.is_some() {
                    let p = add([0.0, r, 0.0], scale(d, far));
                    let sun_up = (dot(p, toward) / dot(p, p).sqrt()).max(0.0);
                    let sunny = self.sunlight(0.0, sun_up);
                    for c in 0..3 {
                        light[c] += left[c] * sunny[c] * sun_up * 0.3 / PI;
                    }
                }
            }
        }
        let count = f64::from(n * n);
        std::array::from_fn(|c| light[c] / count / (1.0 - share[c] / count).max(0.05))
    }

    /// Light arriving along `d`, for someone standing near the ground.
    fn seen(&self, d: Vec3, sun: Vec3) -> Vec3 {
        let r = GROUND + 0.2;
        let ground = hit(r, d[1], GROUND).filter(|d| *d > 0.0);
        let far = ground.or_else(|| hit(r, d[1], TOP)).unwrap_or(0.0);
        let c = dot(d, sun);
        let rayleigh = 3.0 / (16.0 * PI) * (1.0 + c * c);
        let g: f64 = 0.8;
        let mie = (1.0 - g * g) / (4.0 * PI * (1.0 + g * g - 2.0 * g * c).powf(1.5));
        let steps = 28;
        let mut out = [0.0; 3];
        let mut left = [1.0; 3];
        let mut before = 0.0;
        for i in 1..=steps {
            // Short steps near the ground, where the air is dense.
            let end = far * (f64::from(i) / f64::from(steps)).powi(2);
            let dt = end - before;
            let t = before + dt * 0.5;
            before = end;
            let p = add([0.0, r, 0.0], scale(d, t));
            let here = dot(p, p).sqrt();
            let height = (here - GROUND).max(0.0);
            let bit = self.at(height);
            let sun_up = dot(p, sun) / here;
            let sunny = self.sunlight(height, sun_up);
            let again = Self::table(&self.many, MANY, MANY, height, sun_up.max(-0.3));
            for k in 0..3 {
                let spread = bit.rayleigh[k] + bit.mie;
                let source =
                    sunny[k] * (bit.rayleigh[k] * rayleigh + bit.mie * mie) + again[k] * spread;
                let through = (-bit.lost[k] * dt).exp();
                out[k] += left[k] * source * (1.0 - through) / bit.lost[k].max(1e-12);
                left[k] *= through;
            }
        }
        out
    }
}

/// Distance from radius `r` along a direction with slope `up` to a sphere.
fn hit(r: f64, up: f64, sphere: f64) -> Option<f64> {
    let b = r * up;
    let inside = b * b - r * r + sphere * sphere;
    if inside < 0.0 {
        return None;
    }
    let root = inside.sqrt();
    if r > sphere {
        (b < 0.0).then(|| -b - root)
    } else {
        Some(-b + root)
    }
}

fn direction(x: f64, y: f64) -> Vec3 {
    let phi = (x - 0.5) * 2.0 * PI;
    let theta = y * PI;
    [
        theta.sin() * phi.sin(),
        theta.cos(),
        -theta.sin() * phi.cos(),
    ]
}

/// `sun` is degrees above the horizon and `heading` degrees clockwise, seen
/// from above, from straight ahead of the default camera (toward `-z`).
pub fn clear(sun: f64, heading: f64, haze: f64, clouds: f64) -> Sky {
    let air = Air::new(1.0 + haze.max(0.0) * 6.0);
    let (up, turn) = (sun.to_radians(), heading.to_radians());
    let toward = unit([up.cos() * turn.sin(), up.sin(), -up.cos() * turn.cos()]);
    let sunlight = scale(air.sunlight(0.2, toward[1]), smooth(-0.9, 0.3, sun));

    // The bare sky looks the same on both sides of the sun, so a half map by
    // height and distance from the sun's heading is enough.
    const TURNS: usize = 96;
    const RISE: usize = 160;
    let rows: Vec<Vec<Vec3>> = std::thread::scope(|scope| {
        let threads = 4;
        let work: Vec<_> = (0..threads)
            .map(|k| {
                let air = &air;
                scope.spawn(move || {
                    (k..RISE)
                        .step_by(threads)
                        .map(|y| {
                            // More rows near the horizon, where colors change.
                            let v = y as f64 / (RISE - 1) as f64;
                            let height = (v * v * PI / 2.0).sin();
                            (0..TURNS)
                                .map(|x| {
                                    let a = (x as f64 / (TURNS - 1) as f64).powi(2) * PI;
                                    let side = (1.0 - height * height).sqrt();
                                    let d = [
                                        side * (turn + a).sin(),
                                        height.max(0.002),
                                        -side * (turn + a).cos(),
                                    ];
                                    air.seen(unit(d), toward)
                                })
                                .collect::<Vec<_>>()
                        })
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        let mut rows = vec![Vec::new(); RISE];
        for (k, thread) in work.into_iter().enumerate() {
            for (i, row) in thread.join().unwrap_or_default().into_iter().enumerate() {
                rows[k + i * threads] = row;
            }
        }
        rows
    });
    let bare = |d: Vec3| -> Vec3 {
        let v = (d[1].clamp(0.0, 1.0).asin() / (PI / 2.0)).sqrt() * (RISE - 1) as f64;
        let mut a = (d[0].atan2(-d[2]) - turn).rem_euclid(2.0 * PI);
        if a > PI {
            a = 2.0 * PI - a;
        }
        let u = (a / PI).sqrt() * (TURNS - 1) as f64;
        let (x, y) = ((u as usize).min(TURNS - 2), (v as usize).min(RISE - 2));
        let (fx, fy) = (u - x as f64, v - y as f64);
        std::array::from_fn(|i| {
            let p = |x: usize, y: usize| rows[y].get(x).map_or(0.0, |c| c[i]);
            let top = p(x, y) + (p(x + 1, y) - p(x, y)) * fx;
            let low = p(x, y + 1) + (p(x + 1, y + 1) - p(x, y + 1)) * fx;
            top + (low - top) * fy
        })
    };

    let zenith = bare([0.0, 1.0, 0.0]);
    let horizon = bare(unit([-toward[0], 0.05, -toward[2]]));
    let mut sky = Sky {
        width: WIDTH,
        height: HEIGHT,
        pixels: Vec::with_capacity(WIDTH * HEIGHT),
        sun: (sun > -0.9).then_some((toward, sunlight)),
        level: [0.0; 3],
    };
    let ground = scale(
        add(scale(sunlight, toward[1].max(0.0)), scale(zenith, PI)),
        0.2 / PI,
    );
    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            let d = direction(
                (x as f64 + 0.5) / WIDTH as f64,
                (y as f64 + 0.5) / HEIGHT as f64,
            );
            let mut c = bare(d);
            if clouds > 0.0 && d[1] > 0.0 {
                c = cloud(c, d, toward, sunlight, zenith, horizon, clouds);
            }
            if d[1] < 0.0 {
                // Below the horizon the ground fades in through the haze.
                let t = smooth(0.0, 0.12, -d[1]);
                c = std::array::from_fn(|i| c[i] + (ground[i] - c[i]) * t);
            }
            sky.pixels.push(c.map(|v| v as f32));
        }
    }
    sky.level = level(&sky.pixels, WIDTH);
    sky
}

/// Thin layers of cloud on a flat ceiling high above.
fn cloud(
    behind: Vec3,
    d: Vec3,
    sun: Vec3,
    sunlight: Vec3,
    zenith: Vec3,
    horizon: Vec3,
    amount: f64,
) -> Vec3 {
    let (x, z) = (d[0] / (d[1] + 0.06), d[2] / (d[1] + 0.06));
    let bend = layers(x * 0.5 + 5.0, z * 0.5, 3);
    let cover = layers(x * 0.7 + bend, z * 1.5 + bend * 0.6 + 9.0, 7) * 0.9 + 0.5;
    let thick = smooth(1.05 - amount, 1.6 - amount, cover);
    let near = dot(d, sun).max(0.0);
    // Clouds glow toward the sun and are gray and flat away from it.
    let lit = 0.10 + 0.55 * near.powi(12) + 0.20 * near.powi(3);
    let fade = smooth(0.0, 0.12, d[1]);
    std::array::from_fn(|i| {
        let own = sunlight[i] * lit + (zenith[i] + horizon[i]) * 0.55;
        let dark = 1.0 - 0.35 * thick * (1.0 - near.powi(4));
        behind[i] + (own * dark - behind[i]) * (thick * 0.92 * fade)
    })
}

pub fn overcast() -> Sky {
    let mut pixels = Vec::with_capacity(WIDTH * HEIGHT);
    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            let d = direction(
                (x as f64 + 0.5) / WIDTH as f64,
                (y as f64 + 0.5) / HEIGHT as f64,
            );
            // The standard overcast sky is three times brighter at the top.
            let up = d[1].max(0.0);
            let mut v = 0.3 * (1.0 + 2.0 * up) / 3.0;
            if d[1] > 0.0 {
                let (px, pz) = (d[0] / (d[1] + 0.15), d[2] / (d[1] + 0.15));
                v *= 1.0 + 0.35 * layers(px * 0.8, pz * 0.8, 5) * smooth(0.0, 0.3, d[1]);
            } else {
                v *= 1.0 - 0.6 * smooth(0.0, 0.12, -d[1]);
            }
            pixels.push([0.93 * v, 0.98 * v, 1.06 * v].map(|c| c as f32));
        }
    }
    let level = level(&pixels, WIDTH);
    Sky {
        width: WIDTH,
        height: HEIGHT,
        pixels,
        sun: None,
        level,
    }
}

/// The same faint light from everywhere, for studios.
pub fn even(brightness: f64) -> Sky {
    let pixels = vec![[brightness as f32; 3]; WIDTH * HEIGHT];
    let level = level(&pixels, WIDTH);
    Sky {
        width: WIDTH,
        height: HEIGHT,
        pixels,
        sun: None,
        level,
    }
}

fn level(pixels: &[[f32; 3]], width: usize) -> Vec3 {
    let height = pixels.len() / width;
    let mut sum = [0.0; 3];
    for y in 0..height / 2 {
        let theta = (y as f64 + 0.5) / height as f64 * PI;
        let weight = theta.sin() * theta.cos() * (PI / height as f64) * (2.0 * PI / width as f64);
        for p in &pixels[y * width..(y + 1) * width] {
            for i in 0..3 {
                sum[i] += f64::from(p[i]) * weight;
            }
        }
    }
    sum
}

/// The widest map of a place that is kept. Wider ones are made smaller.
const MOST: usize = 4096;

/// A picture of a real place, all the way around.
pub fn photo(path: &str, heading: f64) -> Result<Sky, String> {
    let broken = |e: String| format!("the light in {path} could not be read: {e}");
    let image = image::ImageReader::open(path)
        .map_err(|e| broken(e.to_string()))?
        .with_guessed_format()
        .map_err(|e| broken(e.to_string()))?
        .decode()
        .map_err(|e| broken(e.to_string()))?;
    let measured = matches!(image, image::DynamicImage::ImageRgb32F(_));
    let image = image.into_rgb32f();
    let (wide, high) = (image.width() as usize, image.height() as usize);
    if wide != high * 2 {
        return Err(broken(format!(
            "it is {wide} x {high}. A picture all the way around is twice as wide as it is high"
        )));
    }
    // Averages of whole blocks keep all of the light.
    let block = wide.div_ceil(MOST).max(1);
    let (width, height) = (wide / block, high / block);
    let turned = (heading / 360.0 * width as f64).rem_euclid(width as f64) as usize;
    let light = |v: f32| {
        // Ordinary photos are coded for the eye. Measured ones are not.
        let v = v.max(0.0);
        let v = match (measured, v <= 0.04045) {
            (true, _) => v,
            (false, true) => v / 12.92,
            (false, false) => ((v + 0.055) / 1.055).powf(2.4),
        };
        if v.is_finite() {
            v
        } else {
            0.0
        }
    };
    let source = image.as_raw();
    let mut pixels = vec![[0.0_f32; 3]; width * height];
    for y in 0..height * block {
        for x in 0..width * block {
            let from = (y * wide + x) * 3;
            let to = y / block * width + (x / block + turned) % width;
            for i in 0..3 {
                pixels[to][i] += light(source[from + i]) / (block * block) as f32;
            }
        }
    }
    Ok(Sky {
        width,
        height,
        level: level(&pixels, width),
        pixels,
        sun: None,
    })
}

/// Pixels followed by the tables that `trace.wgsl` uses to pick directions:
/// x is a cell's chance, y the running total along its row, and z of the first
/// cell in a row the running total over rows.
pub fn upload(sky: &Sky, strength: f64) -> Vec<[f32; 4]> {
    let (width, height) = (sky.width, sky.height);
    let s = strength as f32;
    let mut out: Vec<[f32; 4]> = sky
        .pixels
        .iter()
        .map(|p| [p[0] * s, p[1] * s, p[2] * s, 0.0])
        .collect();
    let mut rows = Vec::with_capacity(height);
    let mut tables = vec![[0.0_f32; 4]; width * height];
    let mut weights = vec![0.0_f64; width * height];
    for y in 0..height {
        let sine = ((y as f64 + 0.5) / height as f64 * PI).sin();
        let mut sum = 0.0;
        for x in 0..width {
            let p = sky.pixels[y * width + x];
            let bright = f64::from(p[0]) + f64::from(p[1]) * 2.0 + f64::from(p[2]) + 1e-9;
            weights[y * width + x] = bright * sine;
            sum += bright * sine;
        }
        rows.push(sum);
    }
    let total: f64 = rows.iter().sum();
    let mut down = 0.0;
    for (y, row) in rows.iter().enumerate() {
        down += row / total;
        let mut along = 0.0;
        for x in 0..width {
            let at = y * width + x;
            along += weights[at] / row;
            tables[at] = [(weights[at] / total) as f32, along as f32, down as f32, 0.0];
        }
    }
    out.extend(tables);
    out
}

fn smooth(from: f64, to: f64, x: f64) -> f64 {
    let t = ((x - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn layers(x: f64, y: f64, octaves: u32) -> f64 {
    let random = |x: f64, y: f64| {
        let mut v = (x as i64 as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
            ^ (y as i64 as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F);
        v = (v ^ (v >> 29)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        ((v ^ (v >> 32)) & 0xff_ffff) as f64 / f64::from(0xff_ffff) * 2.0 - 1.0
    };
    let (mut x, mut y, mut gain, mut sum) = (x, y, 0.5, 0.0);
    for _ in 0..octaves {
        let (i, j) = (x.floor(), y.floor());
        let (fx, fy) = (x - i, y - j);
        let (u, v) = (fx * fx * (3.0 - 2.0 * fx), fy * fy * (3.0 - 2.0 * fy));
        let a = random(i, j) + (random(i + 1.0, j) - random(i, j)) * u;
        let b = random(i, j + 1.0) + (random(i + 1.0, j + 1.0) - random(i, j + 1.0)) * u;
        sum += gain * (a + (b - a) * v);
        (x, y) = (1.6 * x + 1.2 * y + 17.3, -1.2 * x + 1.6 * y + 9.1);
        gain *= 0.5;
    }
    sum
}

#[cfg(test)]
mod tests {
    use super::*;

    fn look(sky: &Sky, d: Vec3) -> [f32; 3] {
        let x = d[0].atan2(-d[2]) / (2.0 * PI) + 0.5;
        let y = d[1].clamp(-1.0, 1.0).acos() / PI;
        let at = |v: f64, n: usize| ((v * n as f64) as usize).min(n - 1);
        sky.pixels[at(y, HEIGHT) * WIDTH + at(x, WIDTH)]
    }

    #[test]
    fn noon_is_blue_and_the_low_sun_is_red() {
        let noon = clear(55.0, 0.0, 0.2, 0.0);
        let up = look(&noon, [0.0, 1.0, 0.1]);
        assert!(up[2] > 1.8 * up[0], "the sky overhead is {up:?}");
        let (toward, light) = noon.sun.unwrap();
        assert!((toward[1] - 55.0_f64.to_radians().sin()).abs() < 1e-9);
        assert!(light[0] < 1.4 * light[2], "sunlight at noon is {light:?}");

        let evening = clear(3.0, 0.0, 0.2, 0.0);
        let (_, light) = evening.sun.unwrap();
        assert!(light[0] > 3.0 * light[2], "sunlight at dusk is {light:?}");
        let toward = look(&evening, unit([0.0, 0.05, -1.0]));
        let away = look(&evening, unit([0.0, 0.05, 1.0]));
        assert!(toward[0] > 2.0 * away[0], "{toward:?} against {away:?}");
    }

    #[test]
    fn tables_add_up_and_light_is_never_negative() {
        let sky = clear(20.0, 130.0, 0.5, 0.6);
        assert!(sky
            .pixels
            .iter()
            .flatten()
            .all(|v| v.is_finite() && *v >= 0.0));
        let data = upload(&sky, 1.0);
        let tables = &data[WIDTH * HEIGHT..];
        let sum: f64 = tables.iter().map(|t| f64::from(t[0])).sum();
        assert!((sum - 1.0).abs() < 1e-3, "chances add up to {sum}");
        assert!((tables[tables.len() - 1][2] - 1.0).abs() < 1e-3);
        assert!((tables[WIDTH - 1][1] - 1.0).abs() < 1e-3);
    }
}

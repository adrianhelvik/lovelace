//! Writes down what the renderer saw, to train the denoiser with.
//!
//! With `STROK_RECORD=<file>` set, a world that is drawn also goes to that file:
//! four noisy pictures of it with ever more samples, and a clean one. The format
//! is for `strok/denoiser/train.py`. See the README next to it.

use half::f16;

use super::engine::{Engine, Shot};

/// Samples per pixel of the noisy pictures. Each one contains the one before.
const NOISY: [u32; 5] = [4, 8, 16, 32, 96];
/// The clean picture has some noise too. That does no harm: on average it is
/// right, and the network can only learn what the pictures have in common.
const CLEAN: u32 = 192;
/// Numbers per pixel in `Pixel` in `trace.wgsl`.
const SUMS: usize = 28;

/// The file to write to, if this program was asked to.
pub fn wanted() -> Option<std::path::PathBuf> {
    std::env::var_os("STROK_RECORD").map(Into::into)
}

pub fn record(engine: &Engine, shot: &mut Shot<'_>) -> Result<Vec<u8>, String> {
    let [width, height] = shot.size();
    let mut out = Vec::new();
    let exposure = shot.frame.up[3];
    out.extend([width, height, NOISY.len() as u32].map(u32::to_le_bytes));
    out.push(exposure.to_le_bytes());
    let mut out = out.concat();
    let mut write = |values: &[f32]| {
        for v in values {
            out.extend(f16::from_f32(v.clamp(-6e4, 6e4)).to_le_bytes());
        }
    };

    let axes = [shot.frame.right, shot.frame.up, shot.frame.forward].map(unit);
    let mut from = 0;
    for to in NOISY {
        engine.trace(shot, from..to)?;
        from = to;
        for sums in engine.sums(shot)?.as_chunks::<SUMS>().0 {
            write(&seen(sums, axes, exposure));
        }
    }

    // Other random numbers, so that the clean picture is not like the noisy
    // ones by accident.
    engine.start_over(shot);
    shot.frame.seed ^= 0x5bd1_e995;
    engine.trace(shot, 0..CLEAN)?;
    for p in engine.sums(shot)?.as_chunks::<SUMS>().0 {
        let share = exposure / p[3].max(1.0);
        write(&[
            p[0] * share,
            p[1] * share,
            p[2] * share,
            p[16] / p[17].max(1e-12),
        ]);
    }
    Ok(out)
}

fn unit(v: [f32; 4]) -> [f32; 3] {
    let length = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt().max(1e-6);
    [v[0] / length, v[1] / length, v[2] / length]
}

/// What the network can know about a pixel: light without the surface's color,
/// that color, the direction of the surface as seen from the camera, how far it
/// is, whether it is seen directly, how much of the pixel it covers, the noise,
/// the kind, light that shines right at the camera, and the share of the light
/// that surfaces give. `look` in `denoise.wgsl` finds the same things.
fn seen(p: &[f32; SUMS], axes: [[f32; 3]; 3], exposure: f32) -> [f32; 18] {
    let (light, albedo, normal) = (&p[0..4], &p[4..8], &p[8..12]);
    let (shadow, tally, source) = (&p[16..20], &p[20..24], &p[24..28]);
    let lit = albedo[3].min(light[3]);
    let own = [0, 1, 2].map(|k| match albedo[3] {
        n if n > 0.0 => (albedo[k] / n).max(0.02),
        _ => 1.0,
    });
    // How far off a mean of `n` samples is, given the sum of their squares.
    let error = |mean: f32, n: f32| {
        let spread = (shadow[3] / n - mean * mean).max(0.0);
        (spread / (n - 1.0).max(1.0)).sqrt()
    };
    let (found, noise, kind) = if shadow[2] > light[3] {
        let n = shadow[2];
        let possible = (shadow[1] / n).max(1e-12);
        let mean = shadow[0] / n;
        let open = (mean / possible).clamp(0.0, 1.0);
        ([open; 3], error(mean, n) / possible, 2.0)
    } else if light[3] > 0.0 {
        let n = light[3];
        let bright = 0.2126 * own[0] + 0.7152 * own[1] + 0.0722 * own[2];
        (
            [0, 1, 2].map(|k| match lit {
                m if m > 0.0 => (light[k] - source[k]).max(0.0) / m / own[k] * exposure,
                _ => 0.0,
            }),
            error(tally[1] / n, n) * exposure / bright,
            1.0,
        )
    } else {
        ([0.0; 3], 0.0, 0.0)
    };
    let facing = unit([normal[0], normal[1], normal[2], 0.0]);
    let turned = axes.map(|a| a[0] * facing[0] + a[1] * facing[1] + a[2] * facing[2]);
    let far = match albedo[3] {
        n if n > 0.0 => normal[3].abs() / n,
        _ => 0.0,
    };
    let of_light = 1.0 / light[3].max(1.0);
    let shines = [0, 1, 2].map(|k| source[k] * of_light * exposure * f32::from(kind == 1.0));
    let share = lit * of_light * f32::from(kind == 1.0);
    let direct = f32::from(normal[3] > 0.0);
    let cover = albedo[3] / tally[0].max(1.0);
    [
        found[0], found[1], found[2], own[0], own[1], own[2], turned[0], turned[1], turned[2], far,
        direct, cover, noise, kind, shines[0], shines[1], shines[2], share,
    ]
}

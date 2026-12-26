//! Stacking one picture on another, with opacity and a blend mode.
//!
//! The arithmetic is that of the high precision pipeline in tiny-skia 0.12, in
//! the same order, so the pixels are the same. There, every 8 pixels go through
//! a chain of small functions, and are looked up one by one because the picture
//! could be turned or scaled. Here the pixels always lie on each other.

use resvg::tiny_skia::{self as sk, BlendMode, IntRect, Pixmap, Transform};

/// Sixteen pixels, which the compiler turns into a few vector instructions.
const BLOCK: usize = 64;
type Block = [u8; BLOCK];

const SCALE: f32 = 1.0 / 255.0;

/// Stack `layer`, which covers `rect`, on `target`. Only the part inside
/// `visible` is drawn, which has to be inside both.
pub(crate) fn stack(
    target: &mut Pixmap,
    layer: &Pixmap,
    rect: IntRect,
    visible: IntRect,
    opacity: f32,
    mode: BlendMode,
) {
    // `s` and `d` are a color above and below, times their alphas `sa` and `da`.
    macro_rules! separable {
        ($formula:expr) => {
            separable!($formula, |_, _, sa, da| da * (1.0 - sa) + sa)
        };
        ($formula:expr, $alpha:expr) => {
            each_block(target, layer, rect, visible, |out, src| {
                blend(out, src, opacity, $formula, $alpha)
            })
        };
    }
    let two = |v: f32| v + v;
    match mode {
        BlendMode::SourceOver => each_block(target, layer, rect, visible, |out, src| {
            cover(out, src, opacity)
        }),
        // These two treat the alpha as one more color, which rounds differently.
        BlendMode::Multiply => {
            let formula = |s, d, sa, da| s * (1.0 - da) + d * (1.0 - sa) + s * d;
            separable!(formula, formula)
        }
        BlendMode::Screen => {
            let formula = |s, d, _, _| s + d - s * d;
            separable!(formula, formula)
        }
        BlendMode::Darken => separable!(|s, d, sa, da| s + d - (s * da).max(d * sa)),
        BlendMode::Lighten => separable!(|s, d, sa, da| s + d - (s * da).min(d * sa)),
        BlendMode::Difference => {
            separable!(|s, d, sa, da| s + d - two((s * da).min(d * sa)))
        }
        BlendMode::Exclusion => separable!(|s, d, _, _| s + d - two(s * d)),
        BlendMode::HardLight => separable!(|s, d, sa, da| {
            let dark = two(s * d);
            let light = sa * da - two((da - d) * (sa - s));
            s * (1.0 - da) + d * (1.0 - sa) + if two(s) <= sa { dark } else { light }
        }),
        BlendMode::Overlay => separable!(|s, d, sa, da| {
            let dark = two(s * d);
            let light = sa * da - two((da - d) * (sa - s));
            s * (1.0 - da) + d * (1.0 - sa) + if two(d) <= da { dark } else { light }
        }),
        BlendMode::SoftLight => separable!(|s, d, sa, da| {
            let m = if da > 0.0 { d / da } else { 0.0 };
            let s2 = two(s);
            let m4 = two(two(m));
            let dark_above = d * (sa + (s2 - sa) * (1.0 - m));
            let dark_below = (m4 * m4 + m4) * (m - 1.0) + 7.0 * m;
            let light_below = m.sqrt() - m;
            let below = if two(two(d)) <= da {
                dark_below
            } else {
                light_below
            };
            let light_above = d * sa + da * (s2 - sa) * below;
            let mixed = if s2 <= sa { dark_above } else { light_above };
            s * (1.0 - da) + d * (1.0 - sa) + mixed
        }),
        // The rest are rare, and some use an estimate that only the processor
        // can repeat.
        _ => {
            let (x, y) = (visible.x() - rect.x(), visible.y() - rect.y());
            let part = IntRect::from_xywh(x, y, visible.width(), visible.height());
            let Some(part) = part.and_then(|part| layer.clone_rect(part)) else {
                return;
            };
            let paint = sk::PixmapPaint {
                opacity,
                blend_mode: mode,
                quality: sk::FilterQuality::Nearest,
            };
            let (x, y) = (visible.x(), visible.y());
            target.draw_pixmap(x, y, part.as_ref(), &paint, Transform::identity(), None);
        }
    }
}

#[inline(always)]
fn block_is_zero(block: &Block) -> bool {
    let words: [u64; BLOCK / 8] = bytemuck::cast(*block);
    (words[0] | words[1] | words[2] | words[3] | words[4] | words[5] | words[6] | words[7]) == 0
}

#[inline(always)]
fn each_block(
    target: &mut Pixmap,
    layer: &Pixmap,
    rect: IntRect,
    visible: IntRect,
    paint: impl Fn(&mut Block, &Block),
) {
    let stride = 4 * target.width() as usize;
    let src_stride = 4 * layer.width() as usize;
    let bytes = 4 * visible.width() as usize;
    let dst_start = visible.y() as usize * stride + 4 * visible.x() as usize;
    let src_start =
        (visible.y() - rect.y()) as usize * src_stride + 4 * (visible.x() - rect.x()) as usize;
    let dst = target.data_mut()[dst_start..].chunks_mut(stride);
    let src = layer.data()[src_start..].chunks(src_stride);
    for (dst, src) in dst.zip(src).take(visible.height() as usize) {
        let (blocks, rest) = dst[..bytes].as_chunks_mut::<BLOCK>();
        let (src_blocks, src_rest) = src[..bytes].as_chunks::<BLOCK>();
        for (out, block) in blocks.iter_mut().zip(src_blocks) {
            // In every mode, nothing on top changes nothing.
            if !block_is_zero(block) {
                paint(out, block);
            }
        }
        if !rest.is_empty() && src_rest.iter().any(|&b| b != 0) {
            let (mut out, mut block) = ([0; BLOCK], [0; BLOCK]);
            out[..rest.len()].copy_from_slice(rest);
            block[..rest.len()].copy_from_slice(src_rest);
            paint(&mut out, &block);
            rest.copy_from_slice(&out[..rest.len()]);
        }
    }
}

/// The alpha of every pixel, in the place of each of its four values.
#[inline(always)]
fn alphas(block: &Block) -> Block {
    let mut alpha = [0; BLOCK / 4];
    for (alpha, pixel) in alpha.iter_mut().zip(block.as_chunks::<4>().0) {
        *alpha = (u32::from_le_bytes(*pixel) >> 24) * 0x0101_0101;
    }
    bytemuck::cast(alpha)
}

/// From a number between 0 and 1 to a step between 0 and 255.
#[inline(always)]
fn level(v: f32) -> u8 {
    // A number this large has no room for a fraction. Adding it rounds to the
    // nearest whole number, ties to even, and leaves that in the lowest bits.
    const WHOLE: f32 = (1 << 23) as f32;
    (v * 255.0 + WHOLE).to_bits() as u8
}

/// The usual way: the layer covers what is below it.
#[inline(always)]
fn cover(out: &mut Block, src: &Block, opacity: f32) {
    let alpha = alphas(src);
    if opacity == 1.0 {
        if alpha == [255; BLOCK] {
            *out = *src;
            return;
        }
        for i in 0..BLOCK {
            let below = nearest(u16::from(out[i]) * u16::from(255 - alpha[i]));
            out[i] = (u16::from(src[i]) + below) as u8;
        }
        return;
    }
    for i in 0..BLOCK {
        let left = 1.0 - f32::from(alpha[i]) * SCALE * opacity;
        out[i] = level(f32::from(out[i]) * SCALE * left + f32::from(src[i]) * SCALE * opacity);
    }
}

/// `v / 255` to the nearest whole number, for the product of two bytes. There
/// are no ties, since 255 is odd.
#[inline(always)]
fn nearest(v: u16) -> u16 {
    let v = v + 128;
    (v + (v >> 8)) >> 8
}

/// Red, green, blue and alpha of a block, each by itself.
type Planes = [[f32; BLOCK / 4]; 4];

#[inline(always)]
fn planes(block: &Block, opacity: f32) -> Planes {
    let pixels: [u32; BLOCK / 4] = bytemuck::cast(*block);
    let mut planes = [[0.0; BLOCK / 4]; 4];
    for (k, plane) in planes.iter_mut().enumerate() {
        for (v, pixel) in plane.iter_mut().zip(pixels) {
            *v = ((u32::from_le(pixel) >> (8 * k)) & 255) as f32 * SCALE * opacity;
        }
    }
    planes
}

/// Mix every color with one formula, and the alpha with another.
#[inline(always)]
fn blend(
    out: &mut Block,
    src: &Block,
    opacity: f32,
    color: impl Fn(f32, f32, f32, f32) -> f32,
    alpha: impl Fn(f32, f32, f32, f32) -> f32,
) {
    // A number this large has no room for a fraction. Adding it rounds to the
    // nearest whole number, ties to even, and leaves that in the lowest bits.
    const WHOLE: f32 = (1 << 23) as f32;
    let (above, below) = (planes(src, opacity), planes(out, 1.0));
    let ([.., sa], [.., da]) = (&above, &below);
    let mut pixels = [0; BLOCK / 4];
    for (k, (s, d)) in above.iter().zip(&below).enumerate() {
        for i in 0..BLOCK / 4 {
            let mixed = if k == 3 {
                alpha(s[i], d[i], sa[i], da[i])
            } else {
                color(s[i], d[i], sa[i], da[i])
            };
            let level = (mixed.clamp(0.0, 1.0) * 255.0 + WHOLE).to_bits();
            pixels[i] |= (level & 255) << (8 * k);
        }
    }
    *out = bytemuck::cast(pixels.map(u32::to_le));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two pictures that hold every pair of alphas, in many colors.
    fn pictures(size: u32) -> [Pixmap; 2] {
        let mut above = Pixmap::new(size, size).unwrap();
        let mut below = above.clone();
        let pixels = above.pixels_mut().iter_mut().zip(below.pixels_mut());
        for (i, (above, below)) in pixels.enumerate() {
            let (x, y) = (i as u32 % size, i as u32 / size);
            let color = |k: u32| (x * k + y * (k + 3) + x / 256 * 85) as u8;
            let [xa, ya] = [x as u8, y as u8];
            *above = sk::ColorU8::from_rgba(color(5), color(11), ya, xa).premultiply();
            *below = sk::ColorU8::from_rgba(color(3), xa, color(17), ya).premultiply();
        }
        [above, below]
    }

    #[test]
    fn every_blend_mode_has_the_pixels_of_tiny_skia() {
        let [above, below] = pictures(777);
        let rect = IntRect::from_xywh(0, 0, 777, 777).unwrap();
        for mode in [
            BlendMode::SourceOver,
            BlendMode::Multiply,
            BlendMode::Screen,
            BlendMode::Overlay,
            BlendMode::Darken,
            BlendMode::Lighten,
            BlendMode::ColorDodge,
            BlendMode::ColorBurn,
            BlendMode::HardLight,
            BlendMode::SoftLight,
            BlendMode::Difference,
            BlendMode::Exclusion,
            BlendMode::Hue,
            BlendMode::Saturation,
            BlendMode::Color,
            BlendMode::Luminosity,
        ] {
            for opacity in [0.01, 0.375, 0.5, 0.99, 1.0] {
                let mut actual = below.clone();
                let mut reference = below.clone();
                stack(&mut actual, &above, rect, rect, opacity, mode);
                let paint = sk::PixmapPaint {
                    opacity,
                    blend_mode: mode,
                    ..Default::default()
                };
                reference.draw_pixmap(0, 0, above.as_ref(), &paint, Transform::identity(), None);
                let pairs = actual.pixels().iter().zip(reference.pixels());
                let wrong = pairs.enumerate().find(|(_, (a, b))| a != b);
                assert!(wrong.is_none(), "{mode:?} at {opacity}: {wrong:?}");
            }
        }
    }
}

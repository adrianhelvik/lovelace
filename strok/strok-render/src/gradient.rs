//! Fast gradients for vector scenes.
//!
//! tiny-skia sends every 16 pixels of a gradient through a chain of small
//! functions. Skies, glows and soft shadows cover most of the page, and many of
//! their pixels are see-through or have the same color as their neighbours.
//! Here one loop does all the steps, and does each only where it matters.
//!
//! The arithmetic is that of the low precision pipeline in tiny-skia 0.12, in the
//! same order, so the pixels are the same. A gradient that needs anything else
//! is left to tiny-skia.

use std::cell::RefCell;

use resvg::tiny_skia::{self as sk, IntRect, Mask, Pixmap, Transform};

thread_local! {
    static GRAD_MASK_POOL: RefCell<Vec<Vec<u8>>> = const { RefCell::new(Vec::new()) };
}

fn acquire_grad_mask(width: u32, height: u32) -> Option<Mask> {
    let size = sk::IntSize::from_wh(width, height)?;
    let needed = (width as usize).checked_mul(height as usize)?;
    let reused = GRAD_MASK_POOL.with(|pool| {
        let mut pool = pool.borrow_mut();
        let best = pool
            .iter()
            .enumerate()
            .filter(|(_, b)| b.capacity() >= needed)
            .min_by_key(|(_, b)| b.capacity())
            .map(|(idx, _)| idx);
        match best {
            Some(idx) => Some(pool.swap_remove(idx)),
            None => pool.pop(),
        }
    });
    if let Some(mut buf) = reused {
        buf.clear();
        buf.resize(needed, 0);
        if let Some(mask) = Mask::from_vec(buf, size) {
            return Some(mask);
        }
    }
    Mask::new(width, height)
}

fn release_grad_mask(mask: Mask) {
    let buf = mask.take();
    if buf.capacity() > 4 * 1024 * 1024 {
        return;
    }
    GRAD_MASK_POOL.with(|pool| {
        let mut pool = pool.borrow_mut();
        if pool.len() < 8 {
            pool.push(buf);
        }
    });
}

/// Pixels that are worked on together. The compiler turns the loops over them
/// into vector instructions.
const LANES: usize = 16;
type Block = [u8; 4 * LANES];
/// Where the middles of the pixels are.
const STEPS: [f32; LANES] = {
    let mut steps = [0.5; LANES];
    let mut i = 0;
    while i < LANES {
        steps[i] += i as f32;
        i += 1;
    }
    steps
};

/// tiny-skia splits larger pictures into tiles, which rounds differently.
const LARGEST: u32 = 8191;
/// Closer points than this are one point for tiny-skia.
const SAME_POINT: f32 = 1.0 / 32768.0;
const NEARLY: f32 = 1.0 / 4096.0;

#[derive(Clone, Copy)]
pub(crate) enum Shape {
    Linear {
        from: [f32; 2],
        to: [f32; 2],
    },
    /// The colors go from the centre to the rim.
    Radial {
        centre: [f32; 2],
        radius: f32,
    },
}

/// A gradient that stays at its last color where it ends.
pub(crate) struct Gradient {
    /// From a place on the canvas to one where the gradient goes from 0 to 1.
    unit: Transform,
    radial: bool,
    clamp: bool,
    opaque: bool,
    parts: Vec<Part>,
}

/// The stretch between two stops, where a color is `bias + factor * t`.
struct Part {
    from: f32,
    factor: [f32; 4],
    bias: [f32; 4],
    /// The finished color, when it is the same all the way.
    plain: Option<[u8; 4]>,
}

impl Part {
    fn new(from: f32, factor: [f32; 4], bias: [f32; 4]) -> Self {
        let mut part = Self {
            from,
            factor,
            bias,
            plain: None,
        };
        if factor == [0.0; 4] {
            part.plain = Some(part.color(0.0));
        }
        part
    }

    /// The color at `t`, multiplied by its alpha.
    #[inline(always)]
    fn color(&self, t: f32) -> [u8; 4] {
        let value = |k: usize| t * self.factor[k] + self.bias[k];
        // Alpha is never outside of 0 to 1 by more than a rounding error.
        let a = level(value(3));
        let color = |k| share(level(value(k).clamp(0.0, 1.0)), a) as u8;
        [color(0), color(1), color(2), a as u8]
    }
}

/// From a number between 0 and 1 to a step between 0 and 255.
#[inline(always)]
fn level(v: f32) -> u16 {
    (v * 255.0 + 0.5) as u16
}

/// `a * b / 255`, the way tiny-skia rounds it.
#[inline(always)]
fn share(a: u16, b: u16) -> u16 {
    (a * b + 255) >> 8
}

impl Gradient {
    /// `transform` goes from the gradient to the canvas. Returns nothing for
    /// gradients that have to be left to tiny-skia.
    pub(crate) fn new(
        shape: Shape,
        stops: &[(f32, sk::Color)],
        transform: Transform,
    ) -> Option<Self> {
        if stops.len() < 2 {
            return None;
        }
        let unit = match shape {
            Shape::Linear { from, to } => {
                let along = [to[0] - from[0], to[1] - from[1]];
                let length = sk::Point::from_xy(along[0], along[1]).length();
                if !length.is_finite() || length <= SAME_POINT {
                    return None;
                }
                let inverse = 1.0 / length;
                let [cos, sin] = [along[0] * inverse, -(along[1] * inverse)];
                let rest = 1.0 - cos;
                Transform::from_row(
                    cos,
                    sin,
                    -sin,
                    cos,
                    sin * from[1] + rest * from[0],
                    -sin * from[0] + rest * from[1],
                )
                .post_translate(-from[0], -from[1])
                .post_scale(inverse, inverse)
            }
            Shape::Radial { centre, radius } => {
                if !radius.is_finite() || radius <= SAME_POINT {
                    return None;
                }
                let inverse = 1.0 / radius;
                Transform::from_translate(-centre[0], -centre[1]).post_scale(inverse, inverse)
            }
        };
        let unit = transform.invert()?.post_concat(unit);
        if !unit.is_finite() {
            return None;
        }

        let colors_opaque = stops.iter().all(|(_, c)| c.is_opaque());
        let radial = matches!(shape, Shape::Radial { .. });
        let (parts, clamp) = parts(stops);
        Some(Self {
            unit,
            radial,
            clamp,
            // tiny-skia never takes a radial gradient for opaque.
            opaque: colors_opaque && !radial,
            parts,
        })
    }

    /// Fill a path. Only what shows inside `visible` has to be right. Returns
    /// false, and draws nothing, when tiny-skia has to do it.
    pub(crate) fn fill(
        &self,
        path: &sk::Path,
        rule: sk::FillRule,
        anti_alias: bool,
        transform: Transform,
        visible: IntRect,
        target: &mut Pixmap,
    ) -> bool {
        let (width, height) = (target.width(), target.height());
        if width > LARGEST || height > LARGEST {
            return false;
        }
        let Some(area) = area(path, transform, visible, width, height) else {
            return true;
        };
        // Fast path: axis-aligned integer rectangle needs no mask allocation or rasterization.
        if let Some(rect) = axis_aligned_int_rect(path, transform) {
            if let Some(fill_area) = rect.intersect(&visible).and_then(|r| {
                IntRect::from_xywh(0, 0, width, height).and_then(|p| r.intersect(&p))
            }) {
                if self.radial {
                    self.paint_full::<true>(fill_area, target);
                } else {
                    self.paint_full::<false>(fill_area, target);
                }
            }
            return true;
        }
        // Fast path: radial gradient fading to transparent at r=1 on an ellipse
        // whose boundary lies at r>=1 needs no coverage mask (every pixel with
        // alpha > 0 is strictly inside the ellipse, where cover == 255).
        if self.radial
            && self.is_transparent_rim_radial()
            && ellipse_inside_unit_disc(path, transform, self.unit)
        {
            self.paint_full::<true>(area, target);
            return true;
        }
        // For axis-aligned transforms (no rotation/skew), an integer translation
        // to `area` is subpixel-exact and shrinks the mask to `area.width x area.height`.
        let tight = transform.kx == 0.0 && transform.ky == 0.0;
        let (mask_w, mask_h, mask_t, ox, oy) = if tight {
            (
                area.width(),
                area.height(),
                transform.post_translate(-(area.x() as f32), -(area.y() as f32)),
                area.x() as usize,
                area.y() as usize,
            )
        } else {
            (width, height, transform, 0, 0)
        };
        let Some(mut mask) = acquire_grad_mask(mask_w, mask_h) else {
            return false;
        };
        mask.fill_path(path, rule, anti_alias, mask_t);
        if self.radial {
            self.paint::<true>(area, &mask, ox, oy, target);
        } else {
            self.paint::<false>(area, &mask, ox, oy, target);
        }
        release_grad_mask(mask);
        true
    }

    /// True when this clamped radial gradient is completely transparent for t >= 1.
    #[inline]
    fn is_transparent_rim_radial(&self) -> bool {
        self.radial
            && self.clamp
            && self.parts.last().is_some_and(|p| p.color(1.0)[3] == 0)
    }

    /// Exact active column range `[start, end)` on scanline `y` where a radial
    /// gradient (rotated or axis-aligned) has `r^2 < 1.0`, clamped to `columns`.
    #[inline]
    fn radial_active_columns(&self, y: usize, columns: std::ops::Range<usize>) -> Option<std::ops::Range<usize>> {
        let unit = &self.unit;
        let yf = y as f32 + 0.5;
        let across = yf * unit.kx + unit.tx;
        let down = yf * unit.sy + unit.ty;
        let a = unit.sx * unit.sx + unit.ky * unit.ky;
        if a <= 1e-18 {
            return (across * across + down * down < 1.0).then_some(columns);
        }
        let b = unit.sx * across + unit.ky * down;
        let c = across * across + down * down - 1.0;
        let disc = b * b - a * c;
        if disc <= 0.0 {
            return None;
        }
        let root = disc.sqrt();
        let inv_a = 1.0 / a;
        // Center of pixel x is `x + 0.5`; pad by 1px for floating-point safety.
        let x_lo = ((-b - root) * inv_a - 0.5).floor().max(columns.start as f32) as usize;
        let x_hi = (((-b + root) * inv_a - 0.5).ceil() as isize + 1)
            .clamp(columns.start as isize, columns.end as isize) as usize;
        if x_lo >= x_hi {
            None
        } else {
            Some(x_lo..x_hi)
        }
    }

    /// Paint a full-coverage rectangle directly without a coverage mask.
    fn paint_full<const RADIAL: bool>(&self, area: IntRect, target: &mut Pixmap) {
        // Ultra-fast fused path for single-part constant-RGB transparent-rim
        // radial gradients (glows, penumbras, light shafts): avoids building
        // an intermediate 64-byte Block and runs fused NEON u16 blending over
        // only the quadratic active scanline interval.
        if RADIAL
            && self.parts.len() == 1
            && self.is_transparent_rim_radial()
            && self.parts[0].factor[0] == 0.0
            && self.parts[0].factor[1] == 0.0
            && self.parts[0].factor[2] == 0.0
        {
            self.paint_radial_const_rgb_full(area, target);
            return;
        }
        let mut near = 0;
        let mut same = Vec::new();
        if !RADIAL && self.unit.kx == 0.0 {
            same = vec![[0; 4 * LANES]; area.width().div_ceil(LANES as u32) as usize];
            for (i, block) in same.iter_mut().enumerate() {
                let x = area.x() as usize + i * LANES;
                *block = self.block::<RADIAL>(x, area.y() as usize, &mut near);
            }
        }
        let width = target.width() as usize;
        let columns = area.x() as usize..area.right() as usize;
        let full_cover = [255u8; LANES];
        let transparent_rim = RADIAL && self.is_transparent_rim_radial();
        for y in area.y() as usize..area.bottom() as usize {
            let active = if transparent_rim {
                let Some(range) = self.radial_active_columns(y, columns.clone()) else {
                    continue;
                };
                range
            } else {
                columns.clone()
            };
            let out = &mut target.data_mut()[4 * y * width..][4 * active.start..4 * active.end];
            if !RADIAL && self.unit.sx == 0.0 {
                let block = self.block::<RADIAL>(active.start, y, &mut near);
                if block[3] == 0 {
                    continue;
                }
                let (blocks, rest) = out.as_chunks_mut::<{ 4 * LANES }>();
                if self.opaque {
                    for dst in blocks {
                        *dst = block;
                    }
                    if !rest.is_empty() {
                        rest.copy_from_slice(&block[..rest.len()]);
                    }
                } else {
                    for dst in blocks {
                        self.blend(dst, &block, &full_cover);
                    }
                    if !rest.is_empty() {
                        let mut tmp = [0; 4 * LANES];
                        tmp[..rest.len()].copy_from_slice(rest);
                        self.blend(&mut tmp, &block, &full_cover);
                        rest.copy_from_slice(&tmp[..rest.len()]);
                    }
                }
                continue;
            }
            let (blocks, rest) = out.as_chunks_mut::<{ 4 * LANES }>();
            for (i, dst) in blocks.iter_mut().enumerate() {
                let color = match if active.start == columns.start { same.get(i) } else { None } {
                    Some(block) => *block,
                    None => self.block::<RADIAL>(active.start + i * LANES, y, &mut near),
                };
                self.blend(dst, &color, &full_cover);
            }
            if !rest.is_empty() {
                let mut tmp = [0; 4 * LANES];
                tmp[..rest.len()].copy_from_slice(rest);
                let color = match if active.start == columns.start { same.get(blocks.len()) } else { None } {
                    Some(block) => *block,
                    None => self.block::<RADIAL>(active.start + blocks.len() * LANES, y, &mut near),
                };
                self.blend(&mut tmp, &color, &full_cover);
                rest.copy_from_slice(&tmp[..rest.len()]);
            }
        }
    }

    /// Fused single-part constant-RGB radial gradient directly onto `target`
    /// with full coverage (no intermediate `Block`, flat 64-byte NEON u16 blend).
    fn paint_radial_const_rgb_full(&self, area: IntRect, target: &mut Pixmap) {
        let part = &self.parts[0];
        let c0 = level(part.bias[0].clamp(0.0, 1.0));
        let c1 = level(part.bias[1].clamp(0.0, 1.0));
        let c2 = level(part.bias[2].clamp(0.0, 1.0));
        let src_px = [c0 as u8, c1 as u8, c2 as u8, 255u8];
        let mut src_rgb = [0u8; 4 * LANES];
        src_rgb.as_chunks_mut::<4>().0.fill(src_px);

        let (fa, ba) = (part.factor[3], part.bias[3]);
        let unit = &self.unit;
        let width = target.width() as usize;
        let columns = area.x() as usize..area.right() as usize;

        for y in area.y() as usize..area.bottom() as usize {
            let Some(active) = self.radial_active_columns(y, columns.clone()) else {
                continue;
            };
            let yf = y as f32 + 0.5;
            let across = yf * unit.kx + unit.tx;
            let down = yf * unit.sy + unit.ty;
            let out = &mut target.data_mut()[4 * y * width..][4 * active.start..4 * active.end];
            let (blocks, rest) = out.as_chunks_mut::<{ 4 * LANES }>();
            if unit.ky == 0.0 {
                let down2 = down * down;
                for (bi, dst_block) in blocks.iter_mut().enumerate() {
                    let x = (active.start + bi * LANES) as f32;
                    let mut a_rep = [0u32; LANES];
                    let mut inv_rep = [0u32; LANES];
                    let mut any = 0u32;
                    for i in 0..LANES {
                        let u = (x + STEPS[i]) * unit.sx + across;
                        let r2 = u * u + down2;
                        let t = if r2 >= 1.0 { 1.0 } else { r2.sqrt() };
                        let a = u32::from(level(t * fa + ba));
                        any |= a;
                        a_rep[i] = a * 0x0101_0101;
                        inv_rep[i] = (255 - a) * 0x0101_0101;
                    }
                    if any == 0 {
                        continue;
                    }
                    let a_bytes: Block = bytemuck::cast(a_rep);
                    let inv_bytes: Block = bytemuck::cast(inv_rep);
                    for i in 0..4 * LANES {
                        dst_block[i] = (share(u16::from(src_rgb[i]), u16::from(a_bytes[i]))
                            + share(u16::from(dst_block[i]), u16::from(inv_bytes[i])))
                            as u8;
                    }
                }
                let base_x = (active.start + blocks.len() * LANES) as f32;
                for (i, px) in rest.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                    let u = (base_x + i as f32 + 0.5) * unit.sx + across;
                    let r2 = u * u + down2;
                    if r2 >= 1.0 {
                        continue;
                    }
                    let a = level(r2.sqrt() * fa + ba);
                    if a == 0 {
                        continue;
                    }
                    let inv = 255 - a;
                    px[0] = (share(c0, a) + share(u16::from(px[0]), inv)) as u8;
                    px[1] = (share(c1, a) + share(u16::from(px[1]), inv)) as u8;
                    px[2] = (share(c2, a) + share(u16::from(px[2]), inv)) as u8;
                    px[3] = (a + share(u16::from(px[3]), inv)) as u8;
                }
            } else {
                for (bi, dst_block) in blocks.iter_mut().enumerate() {
                    let x = (active.start + bi * LANES) as f32;
                    let mut a_rep = [0u32; LANES];
                    let mut inv_rep = [0u32; LANES];
                    let mut any = 0u32;
                    for i in 0..LANES {
                        let xi = x + STEPS[i];
                        let u = xi * unit.sx + across;
                        let v = xi * unit.ky + down;
                        let r2 = u * u + v * v;
                        let t = if r2 >= 1.0 { 1.0 } else { r2.sqrt() };
                        let a = u32::from(level(t * fa + ba));
                        any |= a;
                        a_rep[i] = a * 0x0101_0101;
                        inv_rep[i] = (255 - a) * 0x0101_0101;
                    }
                    if any == 0 {
                        continue;
                    }
                    let a_bytes: Block = bytemuck::cast(a_rep);
                    let inv_bytes: Block = bytemuck::cast(inv_rep);
                    for i in 0..4 * LANES {
                        dst_block[i] = (share(u16::from(src_rgb[i]), u16::from(a_bytes[i]))
                            + share(u16::from(dst_block[i]), u16::from(inv_bytes[i])))
                            as u8;
                    }
                }
                let base_x = (active.start + blocks.len() * LANES) as f32;
                for (i, px) in rest.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                    let xi = base_x + i as f32 + 0.5;
                    let u = xi * unit.sx + across;
                    let v = xi * unit.ky + down;
                    let r2 = u * u + v * v;
                    if r2 >= 1.0 {
                        continue;
                    }
                    let a = level(r2.sqrt() * fa + ba);
                    if a == 0 {
                        continue;
                    }
                    let inv = 255 - a;
                    px[0] = (share(c0, a) + share(u16::from(px[0]), inv)) as u8;
                    px[1] = (share(c1, a) + share(u16::from(px[1]), inv)) as u8;
                    px[2] = (share(c2, a) + share(u16::from(px[2]), inv)) as u8;
                    px[3] = (a + share(u16::from(px[3]), inv)) as u8;
                }
            }
        }
    }

    fn paint<const RADIAL: bool>(
        &self,
        area: IntRect,
        mask: &Mask,
        mask_ox: usize,
        mask_oy: usize,
        target: &mut Pixmap,
    ) {
        let mut near = 0;
        // Where the colors only change from left to right, every row is the same.
        let mut same = Vec::new();
        if !RADIAL && self.unit.kx == 0.0 {
            same = vec![[0; 4 * LANES]; area.width().div_ceil(LANES as u32) as usize];
            for (i, block) in same.iter_mut().enumerate() {
                let x = area.x() as usize + i * LANES;
                *block = self.block::<RADIAL>(x, area.y() as usize, &mut near);
            }
        }
        let width = target.width() as usize;
        let mask_w = mask.width() as usize;
        let area_x = area.x() as usize;
        let area_y = area.y() as usize;
        let columns = area_x..area.right() as usize;
        let transparent_rim = RADIAL && self.is_transparent_rim_radial();
        for y in area_y..area.bottom() as usize {
            let active = if transparent_rim {
                let Some(range) = self.radial_active_columns(y, columns.clone()) else {
                    continue;
                };
                range
            } else {
                columns.clone()
            };
            let mask_cols = (active.start - mask_ox)..(active.end - mask_ox);
            let covers = &mask.data()[(y - mask_oy) * mask_w..][mask_cols];
            let out = &mut target.data_mut()[4 * y * width..][4 * active.start..4 * active.end];
            // And where they only change from top to bottom, a row has one color.
            let mut row = None;
            if !RADIAL && self.unit.sx == 0.0 {
                let block = self.block::<RADIAL>(active.start, y, &mut near);
                if block[3] == 0 {
                    continue;
                }
                row = Some(block);
            }
            let col_offset = active.start - area_x;
            let mut paint = |i: usize, out: &mut Block, cover: &[u8; LANES]| {
                if *cover == [0; LANES] {
                    return;
                }
                let color = match (&row, if col_offset == 0 { same.get(i) } else { None }) {
                    (Some(block), _) | (None, Some(block)) => *block,
                    _ => self.block::<RADIAL>(active.start + i * LANES, y, &mut near),
                };
                self.blend(out, &color, cover);
            };
            let (blocks, rest) = out.as_chunks_mut();
            let (covers, last) = covers.as_chunks();
            for (i, (out, cover)) in blocks.iter_mut().zip(covers).enumerate() {
                paint(i, out, cover);
            }
            if !rest.is_empty() {
                let (mut out, mut cover) = ([0; 4 * LANES], [0; LANES]);
                out[..rest.len()].copy_from_slice(rest);
                cover[..last.len()].copy_from_slice(last);
                paint(blocks.len(), &mut out, &cover);
                rest.copy_from_slice(&out[..rest.len()]);
            }
        }
    }

    /// The colors of the pixels from `x` on, multiplied by their alpha.
    /// `near` is the part where the last block was, which is most often where
    /// this one is too.
    #[inline(always)]
    fn block<const RADIAL: bool>(&self, x: usize, y: usize, near: &mut usize) -> Block {
        let unit = &self.unit;
        let y = y as f32 + 0.5;
        let across = y * unit.kx + unit.tx;
        let down = y * unit.sy + unit.ty;
        let x = x as f32;
        let mut t = STEPS;
        if RADIAL && unit.ky == 0.0 {
            let down2 = down * down;
            // Fast check for blocks entirely outside unit radius when clamped.
            if self.clamp {
                let u0 = (x + STEPS[0]) * unit.sx + across;
                let u1 = (x + STEPS[LANES - 1]) * unit.sx + across;
                if u0 * u0 + down2 >= 1.0 && u1 * u1 + down2 >= 1.0 && (u0 * u1 >= 0.0) {
                    let last = &self.parts[self.parts.len() - 1];
                    let color = last.plain.unwrap_or_else(|| last.color(1.0));
                    let mut out = [0; 4 * LANES];
                    if color != [0; 4] {
                        out.as_chunks_mut::<4>().0.fill(color);
                    }
                    return out;
                }
            }
            for t in &mut t {
                let u = (x + *t) * unit.sx + across;
                *t = (u * u + down2).sqrt();
                if self.clamp {
                    *t = t.min(1.0);
                }
            }
        } else {
            for t in &mut t {
                let x = x + *t;
                *t = x * unit.sx + across;
                if RADIAL {
                    let v = x * unit.ky + down;
                    *t = (*t * *t + v * v).sqrt();
                }
                if self.clamp {
                    *t = t.clamp(0.0, 1.0);
                }
            }
        }

        let mut out = [0; 4 * LANES];
        let single_part = self.parts.len() == 1;
        let part_idx = if single_part {
            0
        } else {
            let (mut t_min, mut t_max) = (t[0], t[0]);
            for &v in &t[1..] {
                t_min = t_min.min(v);
                t_max = t_max.max(v);
            }
            if !self.range_in(*near, t_min, t_max) {
                *near = self.part(t[0]);
            }
            if !self.range_in(*near, t_min, t_max) {
                for (out, t) in out.as_chunks_mut::<4>().0.iter_mut().zip(t) {
                    *out = self.parts[self.part(t)].color(t);
                }
                return out;
            }
            *near
        };
        let part = &self.parts[part_idx];
        if let Some(color) = part.plain {
            if color != [0; 4] {
                out.as_chunks_mut::<4>().0.fill(color);
            }
        } else if part.factor[3] == 0.0 && part.bias[3] >= 1.0 {
            // Fully opaque stop segment: alpha is 255 everywhere, so skip
            // per-channel premultiplication.
            let mut pixels = [0xff00_0000u32; LANES];
            for k in 0..3 {
                let (factor, bias) = (part.factor[k], part.bias[k]);
                for i in 0..LANES {
                    let color = level((t[i] * factor + bias).clamp(0.0, 1.0));
                    pixels[i] |= u32::from(color) << (8 * k);
                }
            }
            for (out, pixel) in out.as_chunks_mut::<4>().0.iter_mut().zip(pixels) {
                *out = pixel.to_le_bytes();
            }
        } else if part.factor[0] == 0.0 && part.factor[1] == 0.0 && part.factor[2] == 0.0 {
            // Constant RGB with varying alpha (glows, penumbras, light shafts).
            let c0 = level(part.bias[0].clamp(0.0, 1.0));
            let c1 = level(part.bias[1].clamp(0.0, 1.0));
            let c2 = level(part.bias[2].clamp(0.0, 1.0));
            let (fa, ba) = (part.factor[3], part.bias[3]);
            for (dst, &tv) in out.as_chunks_mut::<4>().0.iter_mut().zip(&t) {
                let a = level(tv * fa + ba);
                *dst = [
                    share(c0, a) as u8,
                    share(c1, a) as u8,
                    share(c2, a) as u8,
                    a as u8,
                ];
            }
        } else {
            let mut alpha = [0; LANES];
            for (alpha, t) in alpha.iter_mut().zip(t) {
                *alpha = level(t * part.factor[3] + part.bias[3]);
            }
            // Whole pixels at a time, because the processor waits when it reads
            // back at once what was written byte by byte.
            let mut pixels = [0; LANES];
            for (pixel, alpha) in pixels.iter_mut().zip(alpha) {
                *pixel = u32::from(alpha) << 24;
            }
            for k in 0..3 {
                let (factor, bias) = (part.factor[k], part.bias[k]);
                for i in 0..LANES {
                    let color = level((t[i] * factor + bias).clamp(0.0, 1.0));
                    pixels[i] |= u32::from(share(color, alpha[i])) << (8 * k);
                }
            }
            for (out, pixel) in out.as_chunks_mut::<4>().0.iter_mut().zip(pixels) {
                *out = pixel.to_le_bytes();
            }
        }
        out
    }

    #[inline(always)]
    fn range_in(&self, part: usize, t_min: f32, t_max: f32) -> bool {
        let start = if part == 0 {
            f32::NEG_INFINITY
        } else {
            self.parts[part].from
        };
        let end = self.parts.get(part + 1).map_or(f32::INFINITY, |p| p.from);
        t_min >= start && t_max < end
    }

    /// Which part `t` is in. What comes before the first one looks like it.
    fn part(&self, t: f32) -> usize {
        self.parts[1..].iter().filter(|p| t >= p.from).count()
    }

    #[inline(always)]
    fn blend(&self, out: &mut Block, color: &Block, cover: &[u8; LANES]) {
        if *cover != [255; LANES] {
            return self.blend_edge(out, color, cover);
        }
        if self.opaque {
            *out = *color;
            return;
        }
        if *color == [0; 4 * LANES] {
            return;
        }
        let mut left = [0; LANES];
        for (left, color) in left.iter_mut().zip(color.as_chunks::<4>().0) {
            *left = (255 - (u32::from_le_bytes(*color) >> 24)) * 0x0101_0101;
        }
        let left: Block = bytemuck::cast(left);
        for i in 0..4 * LANES {
            let below = share(u16::from(out[i]), u16::from(left[i]));
            out[i] = (u16::from(color[i]) + below) as u8;
        }
    }

    /// Blend where the path covers only a part of some pixels.
    fn blend_edge(&self, out: &mut Block, color: &Block, cover: &[u8; LANES]) {
        let pixels = out.as_chunks_mut::<4>().0.iter_mut();
        for ((out, color), cover) in pixels.zip(color.as_chunks::<4>().0).zip(cover) {
            let cover = u16::from(*cover);
            let color = color.map(u16::from);
            if self.opaque {
                for (out, color) in out.iter_mut().zip(color) {
                    let mixed = u16::from(*out) * (255 - cover) + color * cover;
                    *out = ((mixed + 255) >> 8) as u8;
                }
            } else {
                let color = color.map(|c| share(c, cover));
                for (out, c) in out.iter_mut().zip(color) {
                    *out = (c + share(u16::from(*out), 255 - color[3])) as u8;
                }
            }
        }
    }
}

/// True when `path` is a standard 4-cubic ellipse whose boundary maps under
/// `unit * transform` to the unit circle `r >= 1.0` (so a radial gradient that
/// fades to alpha=0 at r=1 has zero alpha outside and on the boundary, making
/// the coverage mask redundant).
fn ellipse_inside_unit_disc(path: &sk::Path, transform: Transform, unit: Transform) -> bool {
    let mut move_pt = None;
    let mut cubics = 0usize;
    let mut closed = false;
    let mut pts = [sk::Point::zero(); 4];
    for seg in path.segments() {
        match seg {
            sk::PathSegment::MoveTo(p) if move_pt.is_none() => move_pt = Some(p),
            sk::PathSegment::CubicTo(_, _, p) if cubics < 4 => {
                pts[cubics] = p;
                cubics += 1;
            }
            sk::PathSegment::Close if !closed => closed = true,
            _ => return false,
        }
    }
    if !closed || cubics != 4 {
        return false;
    }
    let Some(first) = move_pt else {
        return false;
    };
    if (pts[3].x - first.x).abs() > 1e-3 || (pts[3].y - first.y).abs() > 1e-3 {
        return false;
    }
    // Check that the 4 cardinal endpoints of the ellipse map to r^2 >= 0.998
    // in gradient unit space (and are opposite pairs around the origin).
    let to_unit = transform.post_concat(unit);
    let mut u_pts = pts;
    to_unit.map_points(&mut u_pts);
    for p in &u_pts {
        let r2 = p.x * p.x + p.y * p.y;
        if !(0.998..=1.005).contains(&r2) {
            return false;
        }
    }
    // Opposite cardinal points must be symmetric around (0, 0).
    let opp0 = (u_pts[0].x + u_pts[2].x).abs() + (u_pts[0].y + u_pts[2].y).abs();
    let opp1 = (u_pts[1].x + u_pts[3].x).abs() + (u_pts[1].y + u_pts[3].y).abs();
    if opp0 > 1e-2 || opp1 > 1e-2 {
        return false;
    }
    // Adjacent cardinal vectors must be orthogonal in unit space (an actual circle).
    let dot = (u_pts[0].x * u_pts[1].x + u_pts[0].y * u_pts[1].y).abs();
    dot < 1e-2
}

/// If `path` under `transform` is an exact axis-aligned integer rectangle,
/// return its `IntRect`.
fn axis_aligned_int_rect(path: &sk::Path, transform: Transform) -> Option<IntRect> {
    if transform.kx.abs() > 1e-5 || transform.ky.abs() > 1e-5 {
        return None;
    }
    let mut pts = [sk::Point::zero(); 5];
    let mut n = 0usize;
    let mut closed = false;
    for seg in path.segments() {
        match seg {
            sk::PathSegment::MoveTo(p) if n == 0 => {
                pts[0] = p;
                n = 1;
            }
            sk::PathSegment::LineTo(p) if (1..5).contains(&n) => {
                pts[n] = p;
                n += 1;
            }
            sk::PathSegment::Close if !closed => {
                closed = true;
            }
            _ => return None,
        }
    }
    if !closed {
        return None;
    }
    let mut t_pts: [sk::Point; 4] = match n {
        4 => [pts[0], pts[1], pts[2], pts[3]],
        5 if (pts[4].x - pts[0].x).abs() < 1e-4 && (pts[4].y - pts[0].y).abs() < 1e-4 => {
            [pts[0], pts[1], pts[2], pts[3]]
        }
        _ => return None,
    };
    transform.map_points(&mut t_pts);
    let min_x = t_pts.iter().map(|p| p.x).fold(f32::INFINITY, f32::min);
    let max_x = t_pts.iter().map(|p| p.x).fold(f32::NEG_INFINITY, f32::max);
    let min_y = t_pts.iter().map(|p| p.y).fold(f32::INFINITY, f32::min);
    let max_y = t_pts.iter().map(|p| p.y).fold(f32::NEG_INFINITY, f32::max);
    for p in &t_pts {
        let on_x = (p.x - min_x).abs() < 1e-3 || (p.x - max_x).abs() < 1e-3;
        let on_y = (p.y - min_y).abs() < 1e-3 || (p.y - max_y).abs() < 1e-3;
        if !on_x || !on_y {
            return None;
        }
    }
    let x0 = min_x.round();
    let y0 = min_y.round();
    let x1 = max_x.round();
    let y1 = max_y.round();
    if (min_x - x0).abs() > 0.005
        || (min_y - y0).abs() > 0.005
        || (max_x - x1).abs() > 0.005
        || (max_y - y1).abs() > 0.005
    {
        return None;
    }
    let w = (x1 - x0) as i32;
    let h = (y1 - y0) as i32;
    if w <= 0 || h <= 0 {
        return None;
    }
    IntRect::from_xywh(x0 as i32, y0 as i32, w as u32, h as u32)
}

/// The pixels that a path can reach, as far as they show.
fn area(
    path: &sk::Path,
    transform: Transform,
    visible: IntRect,
    width: u32,
    height: u32,
) -> Option<IntRect> {
    let bounds = path.bounds().transform(transform)?;
    let page = IntRect::from_xywh(0, 0, width, height)?;
    let (left, top) = (bounds.left().floor() as i32, bounds.top().floor() as i32);
    let (right, bottom) = (bounds.right().ceil() as i32, bounds.bottom().ceil() as i32);
    IntRect::from_ltrb(
        left.saturating_sub(1),
        top.saturating_sub(1),
        right.saturating_add(1),
        bottom.saturating_add(1),
    )?
    .intersect(&visible)?
    .intersect(&page)
}

fn parts(stops: &[(f32, sk::Color)]) -> (Vec<Part>, bool) {
    let mut stops: Vec<(f32, [f32; 4])> = stops
        .iter()
        .map(|(at, c)| (*at, [c.red(), c.green(), c.blue(), c.alpha()]))
        .collect();
    // There is always a stop at 0 and one at 1, and no stop comes before the
    // last one.
    let starts_late = stops[0].0 != 0.0;
    if starts_late {
        stops.insert(0, (0.0, stops[0].1));
    }
    let last = stops[stops.len() - 1];
    if last.0 != 1.0 {
        stops.push((1.0, last.1));
    }
    let first = usize::from(!starts_late);
    let count = stops.len();
    let step = stops[first].0;
    let (mut before, mut even) = (0.0, true);
    for (i, stop) in stops.iter_mut().enumerate().skip(first) {
        let at = if i + 1 == count {
            1.0
        } else {
            stop.0.max(before).min(1.0)
        };
        even &= (step - (at - before)).abs() <= NEARLY;
        stop.0 = at;
        before = at;
    }

    if let [(_, a), (_, b)] = stops[..] {
        let factor = [0, 1, 2, 3].map(|k| b[k] - a[k]);
        return (vec![Part::new(0.0, factor, a)], true);
    }
    let start = usize::from(stops[0].1 == stops[1].1);
    let end = count - 1 - usize::from(stops[count - 2].1 == stops[count - 1].1);
    let flat = |at, color| Part::new(at, [0.0; 4], color);
    let mut parts = vec![flat(0.0, stops[start].1)];
    for pair in stops[start..=end].windows(2) {
        let [(from, a), (to, b)] = [pair[0], pair[1]];
        if from < to {
            let factor = [0, 1, 2, 3].map(|k| (b[k] - a[k]) / (to - from));
            let bias = [0, 1, 2, 3].map(|k| a[k] - factor[k] * from);
            parts.push(Part::new(from, factor, bias));
        }
    }
    parts.push(flat(stops[end].0, stops[end].1));
    (parts, even)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: (u32, u32) = (211, 97);

    /// A page that already has all sorts of colors on it.
    fn page() -> Pixmap {
        let mut page = Pixmap::new(PAGE.0, PAGE.1).unwrap();
        for (i, pixel) in page.pixels_mut().iter_mut().enumerate() {
            let i = i as u32;
            let [r, g, b, a] = (i.wrapping_mul(0x9e37_79b9) ^ (i >> 3)).to_le_bytes();
            *pixel = sk::ColorU8::from_rgba(r, g, b, a).premultiply();
        }
        page
    }

    fn check(shape: Shape, stops: &[(f32, [u8; 4])], own: Transform, transform: Transform) {
        let stops: Vec<_> = stops
            .iter()
            .map(|(at, [r, g, b, a])| (*at, sk::Color::from_rgba8(*r, *g, *b, *a)))
            .collect();
        let theirs = stops.iter().map(|(at, c)| sk::GradientStop::new(*at, *c));
        let pad = sk::SpreadMode::Pad;
        let point = |p: [f32; 2]| sk::Point::from_xy(p[0], p[1]);
        let shader = match shape {
            Shape::Linear { from, to } => {
                sk::LinearGradient::new(point(from), point(to), theirs.collect(), pad, own)
            }
            Shape::Radial { centre, radius } => {
                let centre = point(centre);
                sk::RadialGradient::new(centre, 0.0, centre, radius, theirs.collect(), pad, own)
            }
        };
        let mut path = sk::PathBuilder::new();
        path.push_circle(60.0, 40.0, 47.3);
        path.push_rect(sk::Rect::from_ltrb(-20.0, 3.3, 170.0, 80.5).unwrap());
        path.move_to(100.0, -30.0);
        path.quad_to(260.0, 40.0, 130.0, 120.0);
        path.close();
        let path = path.finish().unwrap();
        for anti_alias in [true, false] {
            let paint = sk::Paint {
                shader: shader.clone().unwrap(),
                anti_alias,
                ..Default::default()
            };
            let mut expected = page();
            expected.fill_path(&path, &paint, sk::FillRule::EvenOdd, transform, None);
            let mut found = page();
            let gradient = Gradient::new(shape, &stops, transform.pre_concat(own)).unwrap();
            let all = IntRect::from_xywh(0, 0, PAGE.0, PAGE.1).unwrap();
            let rule = sk::FillRule::EvenOdd;
            assert!(gradient.fill(&path, rule, anti_alias, transform, all, &mut found));
            let differ = found.pixels().iter().zip(expected.pixels());
            let differ = differ.filter(|(a, b)| a != b).count();
            assert_eq!(differ, 0, "{stops:?} {own:?} {transform:?}");
        }
    }

    #[test]
    fn every_gradient_has_the_pixels_of_tiny_skia() {
        let red = [230, 40, 20, 255];
        let sand = [240, 220, 160, 255];
        let mist = [200, 210, 255, 90];
        let clear = [255, 255, 255, 0];
        let stops: [&[(f32, [u8; 4])]; 9] = [
            &[(0.0, red), (1.0, sand)],
            &[(0.0, mist), (1.0, clear)],
            &[(0.3, red), (0.6, sand)],
            &[(0.0, red), (0.5, mist), (1.0, clear)],
            &[(0.1, clear), (0.2, mist), (0.2, red), (0.9, sand)],
            &[(0.0, clear), (0.0, red), (1.0, mist), (1.0, sand)],
            &[(0.0, mist), (0.7, mist), (1.0, mist)],
            &[
                (0.0, sand),
                (0.25, red),
                (0.5, sand),
                (0.75, red),
                (1.0, sand),
            ],
            &[(0.8, mist), (0.4, red), (1.0, clear)],
        ];
        let shapes = [
            // Down, across, and askew.
            ([10.0, 5.0], [10.0, 90.0]),
            ([20.0, 30.0], [190.0, 30.0]),
            ([200.0, 80.0], [35.0, 12.5]),
        ]
        .map(|(from, to)| Shape::Linear { from, to });
        let round = Shape::Radial {
            centre: [80.0, 45.0],
            radius: 60.0,
        };
        for stops in stops {
            for shape in shapes.into_iter().chain([round]) {
                for own in [
                    Transform::identity(),
                    Transform::from_row(1.4, 0.0, 0.0, 0.6, -9.0, 4.0),
                ] {
                    check(shape, stops, own, Transform::identity());
                    check(shape, stops, own, Transform::from_scale(0.73, 0.81));
                    let turned = Transform::from_rotate_at(17.0, 90.0, 40.0);
                    check(shape, stops, own, turned);
                }
            }
        }
    }
}

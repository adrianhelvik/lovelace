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

use resvg::tiny_skia::{self as sk, IntRect, Mask, Pixmap, Transform};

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
        let Some(mut mask) = Mask::new(mask_w, mask_h) else {
            return false;
        };
        mask.fill_path(path, rule, anti_alias, mask_t);
        if self.radial {
            self.paint::<true>(area, &mask, ox, oy, target);
        } else {
            self.paint::<false>(area, &mask, ox, oy, target);
        }
        true
    }

    /// Paint a full-coverage rectangle directly without a coverage mask.
    fn paint_full<const RADIAL: bool>(&self, area: IntRect, target: &mut Pixmap) {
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
        let radial_transparent_outside = RADIAL
            && self.unit.ky == 0.0
            && self
                .parts
                .last()
                .is_some_and(|p| p.plain == Some([0; 4]) && p.from <= 1.0);
        for y in area.y() as usize..area.bottom() as usize {
            if radial_transparent_outside {
                let down = (y as f32 + 0.5) * self.unit.sy + self.unit.ty;
                if down * down >= 1.0 {
                    continue;
                }
            }
            let out = &mut target.data_mut()[4 * y * width..][4 * columns.start..4 * columns.end];
            if !RADIAL && self.unit.sx == 0.0 {
                let block = self.block::<RADIAL>(columns.start, y, &mut near);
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
                let color = match same.get(i) {
                    Some(block) => *block,
                    None => self.block::<RADIAL>(columns.start + i * LANES, y, &mut near),
                };
                self.blend(dst, &color, &full_cover);
            }
            if !rest.is_empty() {
                let mut tmp = [0; 4 * LANES];
                tmp[..rest.len()].copy_from_slice(rest);
                let color = match same.get(blocks.len()) {
                    Some(block) => *block,
                    None => self.block::<RADIAL>(columns.start + blocks.len() * LANES, y, &mut near),
                };
                self.blend(&mut tmp, &color, &full_cover);
                rest.copy_from_slice(&tmp[..rest.len()]);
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
        let mask_cols = (area_x - mask_ox)..(area.right() as usize - mask_ox);
        let radial_transparent_outside = RADIAL
            && self.unit.ky == 0.0
            && self
                .parts
                .last()
                .is_some_and(|p| p.plain == Some([0; 4]) && p.from <= 1.0);
        for y in area_y..area.bottom() as usize {
            if radial_transparent_outside {
                let down = (y as f32 + 0.5) * self.unit.sy + self.unit.ty;
                if down * down >= 1.0 {
                    continue;
                }
            }
            let covers = &mask.data()[(y - mask_oy) * mask_w..][mask_cols.clone()];
            let out = &mut target.data_mut()[4 * y * width..][4 * columns.start..4 * columns.end];
            // And where they only change from top to bottom, a row has one color.
            let mut row = None;
            if !RADIAL && self.unit.sx == 0.0 {
                let block = self.block::<RADIAL>(columns.start, y, &mut near);
                if block[3] == 0 {
                    continue;
                }
                row = Some(block);
            }
            let mut paint = |i: usize, out: &mut Block, cover: &[u8; LANES]| {
                if *cover == [0; LANES] {
                    return;
                }
                let color = match (&row, same.get(i)) {
                    (Some(block), _) | (None, Some(block)) => *block,
                    _ => self.block::<RADIAL>(columns.start + i * LANES, y, &mut near),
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

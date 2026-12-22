//! Gaussian blur for vector scenes.
//!
//! The arithmetic is that of resvg 0.47 (see LICENSE-resvg), in the same order,
//! so the pixels are the same. A wide blur is five averages down and five
//! across, each rounded to whole steps. A narrow one is a filter that feeds its
//! own output back. What differs is the way through the picture: eight columns
//! at a time, and only where there is something to blur that also shows.

use resvg::tiny_skia::{IntRect, Pixmap, Transform};
use std::sync::LazyLock;

type Pixel = [u8; 4];

/// Pixels next to each other that are worked on together.
const TILE: usize = 8;
const AVERAGES: usize = 5;
const FEEDBACKS: usize = 4;
/// After this many pixels, nothing is left of a narrow blur.
const NARROW_REACH: u32 = 64;

pub(crate) struct Blur {
    kind: Kind,
    linear: bool,
}

/// Everything is given across first and then down.
enum Kind {
    Wide([[usize; AVERAGES]; 2]),
    Narrow([f64; 2]),
}

impl Blur {
    /// `deviation` is in the units of the drawing. `linear` mixes the colors as
    /// light mixes. Returns nothing when there is nothing to blur.
    pub(crate) fn new(deviation: [f32; 2], linear: bool, transform: Transform) -> Option<Self> {
        let (sx, sy) = transform.get_scale();
        let sigma = [deviation[0] * sx, deviation[1] * sy];
        if sigma == [0.0; 2] {
            return None;
        }
        let sigma = sigma.map(|s| if s < 0.05 { 0.0 } else { s });
        let kind = if sigma[0] >= 2.0 || sigma[1] >= 2.0 {
            Kind::Wide(sigma.map(radii))
        } else {
            Kind::Narrow(sigma.map(f64::from))
        };
        Some(Self { kind, linear })
    }

    /// How far a pixel can spread, across and down.
    pub(crate) fn reach(&self) -> [u32; 2] {
        match &self.kind {
            Kind::Wide(radii) => radii.map(|r| r.iter().sum::<usize>() as u32),
            Kind::Narrow(sigma) => sigma.map(|s| if s > 0.0 { NARROW_REACH } else { 0 }),
        }
    }

    /// Blur a picture. Only what shows inside `visible` is made right.
    pub(crate) fn apply(&self, picture: &mut Pixmap, visible: IntRect) {
        let Some(result) = ink(picture)
            .and_then(|ink| grow(ink, self.reach()))
            .and_then(|ink| ink.intersect(&visible))
        else {
            return;
        };
        let page = IntRect::from_xywh(0, 0, picture.width(), picture.height());
        // What is nearer to the edge than the reach comes out wrong, unless the
        // picture ends there too.
        let Some(area) = grow(result, self.reach())
            .zip(page)
            .and_then(|(a, p)| a.intersect(&p))
        else {
            return;
        };
        let (width, height) = (area.width() as usize, area.height() as usize);
        let stride = width.next_multiple_of(TILE);
        let mut pixels = vec![[0; 4]; stride * height.next_multiple_of(TILE)];
        let tables = self.linear.then(|| &*TABLES);
        let across = picture.width() as usize;

        let from = picture.data().as_chunks::<4>().0;
        for (y, out) in pixels.chunks_exact_mut(stride).take(height).enumerate() {
            let start = (area.y() as usize + y) * across + area.x() as usize;
            let out = &mut out[..width];
            out.copy_from_slice(&from[start..][..width]);
            if let Some(tables) = tables {
                recolor(out, &tables.to_light);
            }
        }
        match &self.kind {
            Kind::Wide([across, down]) => {
                let mut turned = vec![[0; 4]; pixels.len()];
                for (across, down) in across.iter().zip(down) {
                    average(&pixels, &mut turned, [width, height], *down);
                    average(&turned, &mut pixels, [height, width], *across);
                }
            }
            Kind::Narrow(sigma) => feed_back(&mut pixels, stride, [width, height], *sigma),
        }

        let (left, top) = (result.x() - area.x(), result.y() - area.y());
        let count = result.width() as usize;
        for y in 0..result.height() as usize {
            let start = (result.y() as usize + y) * across + result.x() as usize;
            let from = &mut pixels[(top as usize + y) * stride + left as usize..][..count];
            if let Some(tables) = tables {
                recolor(from, &tables.to_screen);
            }
            let out = picture.data_mut().as_chunks_mut::<4>().0;
            out[start..][..count].copy_from_slice(from);
        }
    }
}

/// The smallest rectangle that holds everything that is not see-through.
fn ink(picture: &Pixmap) -> Option<IntRect> {
    let width = picture.width() as usize;
    let (mut left, mut right) = (width, 0);
    let (mut top, mut bottom) = (usize::MAX, 0);
    for (y, row) in picture.data().chunks_exact(4 * width).enumerate() {
        let row = row.as_chunks::<4>().0;
        let Some(first) = row.iter().position(|pixel| *pixel != [0; 4]) else {
            continue;
        };
        let last = row.iter().rposition(|pixel| *pixel != [0; 4]);
        left = left.min(first);
        right = right.max(last.unwrap_or(first) + 1);
        top = top.min(y);
        bottom = y + 1;
    }
    IntRect::from_ltrb(left as i32, top as i32, right as i32, bottom as i32)
        .filter(|_| top != usize::MAX)
}

pub(crate) fn grow(rect: IntRect, by: [u32; 2]) -> Option<IntRect> {
    let [x, y] = by.map(|by| by as i32);
    IntRect::from_ltrb(
        rect.left().saturating_sub(x),
        rect.top().saturating_sub(y),
        rect.right().saturating_add(x),
        rect.bottom().saturating_add(y),
    )
}

/// How far the five averages look to each side. Together they are close to a
/// Gaussian curve.
fn radii(sigma: f32) -> [usize; AVERAGES] {
    if sigma <= 0.0 {
        return [0; AVERAGES];
    }
    let n = AVERAGES as f32;
    let ideal = (12.0 * sigma * sigma / n).sqrt() + 1.0;
    let mut small = ideal.floor() as i32;
    if small % 2 == 0 {
        small -= 1;
    }
    let s = small as f32;
    let count = (12.0 * sigma * sigma - n * s * s - 4.0 * n * s - 3.0 * n) / (-4.0 * s - 4.0);
    let count = count.round() as usize;
    std::array::from_fn(|i| {
        let size = if i < count { small } else { small + 2 };
        ((size - 1) / 2) as usize
    })
}

/// Average every pixel with its neighbours above and below, and turn the
/// picture on its side. Two rounds average it both ways and turn it back.
///
/// Both sides of the picture are rounded up to whole tiles. What that adds is
/// empty, and stays so.
fn average(from: &[Pixel], to: &mut [Pixel], [width, height]: [usize; 2], radius: usize) {
    // A number this large has no room for a fraction. Adding it rounds to the
    // nearest whole number, and leaves that in the lowest bits.
    const WHOLE: f32 = 12_582_912.0;
    const BYTES: usize = 4 * TILE;
    let stride = width.next_multiple_of(TILE);
    let turned = height.next_multiple_of(TILE);
    let share = 1.0 / (2 * radius + 1) as f32;
    let (from, to) = (from.as_flattened(), to.as_chunks_mut::<TILE>().0);

    for x in (0..stride).step_by(TILE) {
        let row = |y: usize| {
            let row = (y < height).then(|| &from[4 * (y * stride + x)..]);
            row.and_then(|row| row.first_chunk()).unwrap_or(&[0; BYTES])
        };
        let mut sum = [0_u32; BYTES];
        for y in 0..radius {
            let next = row(y);
            for i in 0..BYTES {
                sum[i] += u32::from(next[i]);
            }
        }
        let mut tile = [[0_u32; TILE]; TILE];
        for y in 0..turned {
            // The one before the first row is a very large number, so it is empty.
            let (next, last) = (row(y + radius), row(y.wrapping_sub(radius + 1)));
            let mut out = [0; BYTES];
            for i in 0..BYTES {
                sum[i] = sum[i] + u32::from(next[i]) - u32::from(last[i]);
                out[i] = (sum[i] as f32 * share + WHOLE).to_bits() as u8;
            }
            tile[y % TILE] = if y < height {
                bytemuck::cast(out)
            } else {
                [0; TILE]
            };
            if y % TILE == TILE - 1 {
                for i in 0..TILE {
                    let mut row = [0; TILE];
                    for j in 0..TILE {
                        row[j] = tile[j][i];
                    }
                    to[((x + i) * turned + y) / TILE] = bytemuck::cast(row);
                }
            }
        }
    }
}

/// The narrow blur, from Alvarez and Mazorra: every pixel takes a share of the
/// one before it, forth and back, four times each way.
fn feed_back(pixels: &mut [Pixel], stride: usize, [width, height]: [usize; 2], sigma: [f64; 2]) {
    let coefficients = sigma.map(|sigma| {
        if sigma <= 0.0 {
            return (1.0, 1.0);
        }
        let lambda = (sigma * sigma) / (2.0 * FEEDBACKS as f64);
        let share = (1.0 + 2.0 * lambda - (1.0 + 4.0 * lambda).sqrt()) / (2.0 * lambda);
        (lambda, share)
    });
    let [(lambda_x, share_x), (lambda_y, share_y)] = coefficients;
    let mut field: Vec<[f64; 4]> = Vec::with_capacity(pixels.len());
    field.extend(pixels.iter().map(|p| p.map(|v| f64::from(v) / 255.0)));
    if sigma[0] > 0.0 {
        sweep(&mut field, [height, stride], [width, 1], share_x);
    }
    if sigma[1] > 0.0 {
        sweep(&mut field, [width, 1], [height, stride], share_y);
    }
    let scale = ((share_x * share_y).sqrt() / (lambda_x * lambda_y).sqrt()).powi(8);
    for (pixel, v) in pixels.iter_mut().zip(field) {
        *pixel = v.map(|v| (v * scale * 255.0) as u8);
    }
}

/// Go forth and back along every line. `lines` and `along` are each a count and
/// the distance from one to the next.
fn sweep(field: &mut [[f64; 4]], lines: [usize; 2], along: [usize; 2], share: f64) {
    /// Lines that are worked on together.
    const LINES: usize = 4;
    let mut strip = vec![[0.0; 4 * LINES]; along[0]];
    for first in (0..lines[0]).step_by(LINES) {
        let count = LINES.min(lines[0] - first);
        let start = first * lines[1];
        for (i, step) in strip.iter_mut().enumerate() {
            for (line, out) in step
                .as_chunks_mut::<4>()
                .0
                .iter_mut()
                .take(count)
                .enumerate()
            {
                *out = field[start + line * lines[1] + i * along[1]];
            }
        }
        for _ in 0..FEEDBACKS {
            let mut before = [0.0; 4 * LINES];
            for step in &mut strip {
                for (v, before) in step.iter_mut().zip(before) {
                    *v += share * before;
                }
                before = *step;
            }
            before = [0.0; 4 * LINES];
            for step in strip.iter_mut().rev() {
                for (v, before) in step.iter_mut().zip(before) {
                    *v += share * before;
                }
                before = *step;
            }
        }
        for (i, step) in strip.iter().enumerate() {
            for (line, v) in step.as_chunks::<4>().0.iter().take(count).enumerate() {
                field[start + line * lines[1] + i * along[1]] = *v;
            }
        }
    }
}

/// What a color becomes, for every alpha and every value multiplied by it.
type Table = [[u8; 256]; 256];

struct Tables {
    to_light: Box<Table>,
    to_screen: Box<Table>,
}

static TABLES: LazyLock<Tables> = LazyLock::new(|| Tables {
    to_light: table(|c| {
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    }),
    to_screen: table(|c| {
        if c <= 0.003_130_8 {
            c * 12.92
        } else {
            1.055 * c.powf(1.0 / 2.4) - 0.055
        }
    }),
});

fn table(curve: impl Fn(f64) -> f64) -> Box<Table> {
    let curve: [u8; 256] = std::array::from_fn(|v| (curve(v as f64 / 255.0) * 255.0).round() as u8);
    let mut table = Box::new([[0; 256]; 256]);
    for (alpha, row) in table.iter_mut().enumerate().skip(1) {
        let alpha = alpha as f32 / 255.0;
        for (v, out) in row.iter_mut().enumerate() {
            let plain = (v as f32 / alpha + 0.5) as u8;
            *out = (f32::from(curve[plain as usize]) * alpha + 0.5) as u8;
        }
    }
    table
}

fn recolor(pixels: &mut [Pixel], table: &Table) {
    // Neighbours are often the same.
    let (mut last, mut result) = ([0; 4], [0; 4]);
    for pixel in pixels {
        if *pixel != last {
            last = *pixel;
            let row = &table[last[3] as usize];
            let [r, g, b] = [last[0], last[1], last[2]].map(|v| row[v as usize]);
            result = [r, g, b, last[3]];
        }
        *pixel = result;
    }
}

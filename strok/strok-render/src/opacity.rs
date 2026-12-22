//! Fast source-over compositing for vector scenes. A thin diagonal stroke
//! can occupy a handful of pixels in a multi-megapixel opacity layer. A
//! general-purpose texture sampler blends every pixel in that rectangle.
//! Here the layers are pixel-aligned, so we can skip transparent pixels and avoid
//! both coordinate transforms and texture gathers during composition.
//!
//! Layer geometry and paint conversion follow resvg 0.47 (see LICENSE-resvg).
//! Use its reference renderer for the entire scene on unsupported SVG features.

use resvg::tiny_skia::{self as sk, IntRect, Pixmap, Transform};
use resvg::usvg::{self, Group, Node, Path};
use std::sync::Arc;

use crate::gradient::{Gradient, Shape};

/// Pictures that the graphics card made for a scene. The scene itself only
/// holds the header of a PNG for each, which tells its size, so that nothing
/// has to be packed into a file and unpacked again.
#[derive(Default)]
pub(crate) struct Painted {
    pictures: Vec<(Arc<Vec<u8>>, Pixmap)>,
}

impl Painted {
    /// Keep a picture (straight-alpha RGBA8) and return its stand-in.
    pub(crate) fn add(&mut self, rgba: &[u8], width: u32, height: u32) -> Option<Arc<Vec<u8>>> {
        let mut pixmap = Pixmap::new(width, height)?;
        let pixels = pixmap.data_mut().as_chunks_mut::<4>().0;
        for (out, pixel) in pixels.iter_mut().zip(rgba.as_chunks::<4>().0) {
            let alpha = u32::from(pixel[3]);
            *out = match alpha {
                255 => *pixel,
                0 => [0; 4],
                _ => {
                    let c = |v: u8| ((u32::from(v) * alpha + 127) / 255) as u8;
                    [c(pixel[0]), c(pixel[1]), c(pixel[2]), pixel[3]]
                }
            };
        }
        let mut header = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        header.extend(width.to_be_bytes());
        header.extend(height.to_be_bytes());
        header.extend([8, 6, 0, 0, 0]);
        let header = Arc::new(header);
        self.pictures.push((Arc::clone(&header), pixmap));
        Some(header)
    }

    fn get(&self, image: &usvg::Image) -> Option<&Pixmap> {
        let usvg::ImageKind::PNG(data) = image.kind() else {
            return None;
        };
        let found = self.pictures.iter().find(|(p, _)| Arc::ptr_eq(p, data));
        found.map(|(_, pixmap)| pixmap)
    }
}

/// Draw a scene. Returns false, and draws nothing, when the scene has pictures
/// that are not in the file next to something only the full renderer can do.
pub(crate) fn render(
    tree: &usvg::Tree,
    transform: Transform,
    painted: &Painted,
    target: &mut Pixmap,
) -> bool {
    let width = target.width();
    let height = target.height();
    // resvg limits layers to a two-canvas margin on every side. Keep this
    // global limit even inside a nested layer so clipping and AA stay exact.
    let limits = IntRect::from_xywh(-2 * width as i32, -2 * height as i32, 5 * width, 5 * height);
    let page = IntRect::from_xywh(0, 0, width, height);
    if let (Some(limits), Some(page), true) = (limits, page, supported(tree.root(), painted)) {
        let mut canvas = Canvas {
            visible: page,
            pixels: target,
        };
        draw_children(tree.root(), transform, limits, painted, &mut canvas);
    } else if painted.pictures.is_empty() {
        resvg::render(tree, transform, &mut target.as_mut());
    } else {
        return false;
    }
    true
}

/// Something to draw on, and the part of it that ends up on the page.
struct Canvas<'a> {
    visible: IntRect,
    pixels: &'a mut Pixmap,
}

fn supported(group: &Group, painted: &Painted) -> bool {
    group.blend_mode() == usvg::BlendMode::Normal
        && group.mask().is_none()
        && group.filters().is_empty()
        && group.clip_path().is_none_or(|clip| {
            clip.clip_path().is_none()
                && clip
                    .root()
                    .children()
                    .iter()
                    .all(|child| matches!(child, Node::Path(path) if supported_path(path)))
        })
        && group.children().iter().all(|child| match child {
            Node::Group(group) => supported(group, painted),
            Node::Text(text) => supported(text.flattened(), painted),
            Node::Path(path) => supported_path(path),
            Node::Image(image) => painted.get(image).is_some(),
        })
}

fn supported_path(path: &Path) -> bool {
    path.fill()
        .is_none_or(|f| !matches!(f.paint(), usvg::Paint::Pattern(_)))
        && path
            .stroke()
            .is_none_or(|s| !matches!(s.paint(), usvg::Paint::Pattern(_)))
}

fn draw_children(
    parent: &Group,
    transform: Transform,
    limits: IntRect,
    painted: &Painted,
    target: &mut Canvas<'_>,
) {
    for node in parent.children() {
        let group = match node {
            Node::Group(group) => group.as_ref(),
            Node::Text(text) => text.flattened(),
            Node::Path(path) => {
                if path.is_visible() {
                    draw_path(path, transform, target);
                }
                continue;
            }
            Node::Image(image) => {
                if let Some(picture) = painted.get(image).filter(|_| image.is_visible()) {
                    draw_picture(picture, transform, target.pixels);
                }
                continue;
            }
        };
        let local = transform.pre_concat(group.transform());
        if !group.should_isolate() {
            draw_children(group, local, limits, painted, target);
        } else if group.opacity().get() > 0.0 {
            draw_layer(group, local, limits, painted, target);
        }
    }
}

fn draw_layer(
    group: &Group,
    transform: Transform,
    limits: IntRect,
    painted: &Painted,
    target: &mut Canvas<'_>,
) -> Option<()> {
    // Match the reference renderer's 2px AA padding and layer origin. Cropping
    // the rasterization itself changes subpixel rounding near the viewport.
    let bounds = group.layer_bounding_box().transform(transform)?;
    let rect = IntRect::from_xywh(
        (bounds.x().floor() as i32).checked_sub(2)?,
        (bounds.y().floor() as i32).checked_sub(2)?,
        (bounds.width().ceil() as u32).checked_add(4)?,
        (bounds.height().ceil() as u32).checked_add(4)?,
    )?
    .intersect(&limits)?;
    let visible = target.visible.intersect(&rect)?;
    let dx = bounds.x() - (bounds.x() - rect.x() as f32);
    let dy = bounds.y() - (bounds.y() - rect.y() as f32);
    let local = Transform::from_translate(-dx, -dy).pre_concat(transform);

    let mut layer = Pixmap::new(rect.width(), rect.height())?;
    let mut canvas = Canvas {
        visible: IntRect::from_xywh(
            visible.x() - rect.x(),
            visible.y() - rect.y(),
            visible.width(),
            visible.height(),
        )?,
        pixels: &mut layer,
    };
    draw_children(group, local, limits, painted, &mut canvas);
    if let Some(clip) = group.clip_path() {
        let mut stencil = Pixmap::new(rect.width(), rect.height())?;
        stencil.fill(sk::Color::BLACK);
        let clip_transform = local.pre_concat(clip.transform());
        for node in clip.root().children() {
            if let Node::Path(path) = node {
                if path.is_visible() {
                    cut_path(path, clip_transform, &mut stencil);
                }
            }
        }
        let mut mask = sk::Mask::from_pixmap(stencil.as_ref(), sk::MaskType::Alpha);
        mask.invert();
        layer.apply_mask(&mask);
    }
    composite(target.pixels, &layer, rect, visible, group.opacity().get());
    Some(())
}

fn draw_picture(picture: &Pixmap, transform: Transform, target: &mut Pixmap) {
    let (x, y) = (transform.tx.round(), transform.ty.round());
    let (w, h) = (picture.width(), picture.height());
    // Painted at the size it is shown, so most of them fit pixel for pixel.
    let off = [
        (transform.sx - 1.0) * w as f32,
        (transform.sy - 1.0) * h as f32,
        transform.kx * h as f32,
        transform.ky * w as f32,
        transform.tx - x,
        transform.ty - y,
    ];
    if off.iter().all(|d| d.abs() < 0.02) {
        let rect = IntRect::from_xywh(x as i32, y as i32, w, h);
        let page = IntRect::from_xywh(0, 0, target.width(), target.height());
        if let (Some(rect), Some(page)) = (rect, page) {
            if let Some(visible) = page.intersect(&rect) {
                composite(target, picture, rect, visible, 1.0);
            }
            return;
        }
    }
    let paint = sk::PixmapPaint {
        quality: sk::FilterQuality::Bicubic,
        ..Default::default()
    };
    target.draw_pixmap(0, 0, picture.as_ref(), &paint, transform, None);
}

fn composite(target: &mut Pixmap, layer: &Pixmap, rect: IntRect, visible: IntRect, opacity: f32) {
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
            blend(out, block, opacity);
        }
        if !rest.is_empty() {
            let (mut out, mut block) = ([0; BLOCK], [0; BLOCK]);
            out[..rest.len()].copy_from_slice(rest);
            block[..rest.len()].copy_from_slice(src_rest);
            blend(&mut out, &block, opacity);
            rest.copy_from_slice(&out[..rest.len()]);
        }
    }
}

/// Sixteen pixels, which the compiler turns into a few vector instructions.
const BLOCK: usize = 64;

fn blend(out: &mut [u8; BLOCK], src: &[u8; BLOCK], opacity: f32) {
    if *src == [0; BLOCK] {
        return;
    }
    let mut alpha = [0; BLOCK / 4];
    for (alpha, pixel) in alpha.iter_mut().zip(src.as_chunks::<4>().0) {
        *alpha = u32::from_le_bytes(*pixel) >> 24;
    }
    if opacity == 1.0 {
        if alpha == [255; BLOCK / 4] {
            *out = *src;
            return;
        }
        let left = alpha.map(|alpha| (255 - alpha) * 0x0101_0101);
        let left: [u8; BLOCK] = bytemuck::cast(left);
        for i in 0..BLOCK {
            out[i] = (u16::from(src[i]) + nearest(u16::from(out[i]) * u16::from(left[i]))) as u8;
        }
        return;
    }
    // Match tiny-skia's high precision pipeline, including ties-to-even.
    const SCALE: f32 = 1.0 / 255.0;
    // A number this large has no room for a fraction. Adding it rounds to the
    // nearest whole number, ties to even, and leaves that in the lowest bits.
    const WHOLE: f32 = (1 << 23) as f32;
    let alpha: [u8; BLOCK] = bytemuck::cast(alpha.map(|alpha| alpha * 0x0101_0101));
    for i in 0..BLOCK {
        let left = 1.0 - f32::from(alpha[i]) * SCALE * opacity;
        let value = f32::from(out[i]) * SCALE * left + f32::from(src[i]) * SCALE * opacity;
        out[i] = (value * 255.0 + WHOLE).to_bits() as u8;
    }
}

/// `v / 255` to the nearest whole number, for the product of two bytes. There
/// are no ties, since 255 is odd.
#[inline(always)]
fn nearest(v: u16) -> u16 {
    let v = v + 128;
    (v + (v >> 8)) >> 8
}

fn draw_path(path: &Path, transform: Transform, target: &mut Canvas<'_>) {
    let fill_first = path.paint_order() == usvg::PaintOrder::FillAndStroke;
    if fill_first {
        fill_path(path, transform, target);
    }
    if let Some(stroke) = path.stroke() {
        if let Some(paint) = paint(path, stroke.paint(), stroke.opacity()) {
            let line = stroke.to_tiny_skia();
            let pixels = &mut target.pixels;
            pixels.stroke_path(path.data(), &paint, &line, transform, None);
        }
    }
    if !fill_first {
        fill_path(path, transform, target);
    }
}

fn fill_path(path: &Path, transform: Transform, target: &mut Canvas<'_>) {
    let Some((fill, rule)) = filling(path) else {
        return;
    };
    if let Some(gradient) = gradient(fill.paint(), fill.opacity(), transform) {
        let smooth = path.rendering_mode().use_shape_antialiasing();
        let (visible, pixels) = (target.visible, &mut *target.pixels);
        if gradient.fill(path.data(), rule, smooth, transform, visible, pixels) {
            return;
        }
    }
    if let Some(paint) = paint(path, fill.paint(), fill.opacity()) {
        let pixels = &mut target.pixels;
        pixels.fill_path(path.data(), &paint, rule, transform, None);
    }
}

/// Make the inside of a path see-through.
fn cut_path(path: &Path, transform: Transform, target: &mut Pixmap) {
    if let Some((fill, rule)) = filling(path) {
        if let Some(mut paint) = paint(path, fill.paint(), fill.opacity()) {
            paint.blend_mode = sk::BlendMode::Clear;
            target.fill_path(path.data(), &paint, rule, transform, None);
        }
    }
}

fn filling(path: &Path) -> Option<(&usvg::Fill, sk::FillRule)> {
    let bounds = path.data().bounds();
    if bounds.width() == 0.0 || bounds.height() == 0.0 {
        return None;
    }
    let fill = path.fill()?;
    let rule = match fill.rule() {
        usvg::FillRule::NonZero => sk::FillRule::Winding,
        usvg::FillRule::EvenOdd => sk::FillRule::EvenOdd,
    };
    Some((fill, rule))
}

fn color(c: usvg::Color, a: usvg::Opacity) -> sk::Color {
    sk::Color::from_rgba8(c.red, c.green, c.blue, a.to_u8())
}

/// The gradients that `gradient.rs` can draw, which is nearly all of them.
fn gradient(
    source: &usvg::Paint,
    opacity: usvg::Opacity,
    transform: Transform,
) -> Option<Gradient> {
    let (shape, base): (_, &usvg::BaseGradient) = match source {
        usvg::Paint::LinearGradient(g) => (
            Shape::Linear {
                from: [g.x1(), g.y1()],
                to: [g.x2(), g.y2()],
            },
            g,
        ),
        usvg::Paint::RadialGradient(g)
            if g.fr().get() == 0.0 && (g.fx(), g.fy()) == (g.cx(), g.cy()) =>
        {
            let shape = Shape::Radial {
                centre: [g.cx(), g.cy()],
                radius: g.r().get(),
            };
            (shape, g)
        }
        _ => return None,
    };
    if base.spread_method() != usvg::SpreadMethod::Pad {
        return None;
    }
    let stops: Vec<_> = base
        .stops()
        .iter()
        .map(|s| (s.offset().get(), color(s.color(), s.opacity() * opacity)))
        .collect();
    Gradient::new(shape, &stops, transform.pre_concat(base.transform()))
}

fn paint(path: &Path, source: &usvg::Paint, opacity: usvg::Opacity) -> Option<sk::Paint<'static>> {
    let stops = |g: &usvg::BaseGradient| {
        g.stops()
            .iter()
            .map(|s| {
                sk::GradientStop::new(s.offset().get(), color(s.color(), s.opacity() * opacity))
            })
            .collect()
    };
    let spread = |g: &usvg::BaseGradient| match g.spread_method() {
        usvg::SpreadMethod::Pad => sk::SpreadMode::Pad,
        usvg::SpreadMethod::Repeat => sk::SpreadMode::Repeat,
        usvg::SpreadMethod::Reflect => sk::SpreadMode::Reflect,
    };
    let shader = match source {
        usvg::Paint::Color(c) => sk::Shader::SolidColor(color(*c, opacity)),
        usvg::Paint::RadialGradient(g) => sk::RadialGradient::new(
            (g.fx(), g.fy()).into(),
            g.fr().get(),
            (g.cx(), g.cy()).into(),
            g.r().get(),
            stops(g),
            spread(g),
            g.transform(),
        )?,
        usvg::Paint::LinearGradient(g) => sk::LinearGradient::new(
            (g.x1(), g.y1()).into(),
            (g.x2(), g.y2()).into(),
            stops(g),
            spread(g),
            g.transform(),
        )?,
        usvg::Paint::Pattern(_) => return None,
    };
    Some(sk::Paint {
        shader,
        anti_alias: path.rendering_mode().use_shape_antialiasing(),
        ..Default::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_same_pixels(actual: &Pixmap, reference: &Pixmap) {
        if let Some(index) = actual
            .pixels()
            .iter()
            .zip(reference.pixels())
            .position(|(a, b)| a != b)
        {
            let width = actual.width() as usize;
            panic!(
                "pixel at ({}, {}) was {:?}, expected {:?}",
                index % width,
                index / width,
                actual.pixels()[index],
                reference.pixels()[index]
            );
        }
    }

    #[test]
    fn source_over_matches_tiny_skia_for_every_alpha_pair() {
        let mut layer = Pixmap::new(256, 256).unwrap();
        let mut backdrop = layer.clone();
        for (index, (src, dst)) in layer
            .pixels_mut()
            .iter_mut()
            .zip(backdrop.pixels_mut())
            .enumerate()
        {
            let x = index as u8;
            let y = (index >> 8) as u8;
            *src = sk::ColorU8::from_rgba(x, 255, y, x).premultiply();
            *dst = sk::ColorU8::from_rgba(39, x, 255, y).premultiply();
        }

        let rect = IntRect::from_xywh(0, 0, 256, 256).unwrap();
        for opacity in [0.01, 0.375, 0.5, 0.99, 1.0] {
            let mut actual = backdrop.clone();
            let mut reference = backdrop.clone();
            composite(&mut actual, &layer, rect, rect, opacity);
            let paint = sk::PixmapPaint {
                opacity,
                ..Default::default()
            };
            reference.draw_pixmap(0, 0, layer.as_ref(), &paint, Transform::identity(), None);
            assert_same_pixels(&actual, &reference);
        }
    }

    fn compare_scene(contents: &str, expect_fast_path: bool) {
        let svg = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="120" height="90">{contents}</svg>"#
        );
        let tree = usvg::Tree::from_str(&svg, &usvg::Options::default()).unwrap();
        let painted = Painted::default();
        assert_eq!(
            supported(tree.root(), &painted),
            expect_fast_path,
            "{contents}"
        );
        for transform in [
            Transform::identity(),
            Transform::from_scale(0.63, 0.72),
            Transform::from_row(1.73, 0.0, 0.0, 2.39, -32.75, -54.125),
        ] {
            let mut actual = Pixmap::new(113, 85).unwrap();
            let mut reference = actual.clone();
            assert!(render(&tree, transform, &painted, &mut actual));
            resvg::render(&tree, transform, &mut reference.as_mut());
            assert!(reference.pixels().iter().any(|p| p.alpha() > 0));
            assert_same_pixels(&actual, &reference);
        }
    }

    #[test]
    fn nested_clipped_layers_match_resvg_at_fractional_scales_and_crops() {
        compare_scene(
            r##"
            <defs>
              <linearGradient id="ink" spreadMethod="reflect" x2="65%">
                <stop stop-color="#204060"/><stop offset="1" stop-color="#e3b4fa" stop-opacity=".4"/>
              </linearGradient>
              <radialGradient id="sun">
                <stop stop-color="#fede45"/><stop offset="1" stop-color="#ea3400" stop-opacity=".2"/>
              </radialGradient>
              <clipPath id="window" transform="translate(4.5 2.5)">
                <circle cx="40" cy="46" r="35"/><rect x="76" width="14" height="50"/>
              </clipPath>
            </defs>
            <g opacity=".748" transform="rotate(-16.3 45 38)">
              <g clip-path="url(#window)" opacity=".87">
                <ellipse cx="43" cy="38" rx="60" ry="78" fill="url(#sun)"/>
                <path d="M-400 75 C12 -78 109 165 580 22" fill="none" stroke="url(#ink)"
                      stroke-width="3.7" stroke-dasharray="7 3" opacity=".4"/>
                <path d="M2 5 H75 V45 H2Z M18 16 H60 V32 H18Z" fill-rule="evenodd" fill="url(#ink)"
                      stroke="white" stroke-width="2.5" paint-order="stroke fill" opacity=".53"/>
              </g>
              <circle cx="850" cy="120" r="62" opacity=".5"/>
              <rect width="120" height="90" opacity="0"/>
            </g>"##,
            true,
        );
    }

    #[test]
    fn unsupported_effects_fall_back_for_the_whole_scene() {
        for contents in [
            r#"<mask id="m"><circle cx="40" cy="40" r="25" fill="white"/></mask>
               <rect width="90" height="80" mask="url(#m)"/>"#,
            r#"<filter id="f"><feGaussianBlur stdDeviation="2"/></filter>
               <rect width="90" height="80" filter="url(#f)"/>"#,
            r#"<pattern id="p" width="0.25" height="0.25"><circle cx="9" cy="9" r="6"/></pattern>
               <rect width="90" height="80" fill="url(#p)"/>"#,
            r#"<g style="mix-blend-mode:multiply"><rect width="90" height="80"/></g>"#,
        ] {
            compare_scene(contents, false);
        }
    }

    #[test]
    fn painted_pictures_match_resvg() {
        let (w, h) = (60_u32, 40_u32);
        let rgba: Vec<u8> = (0..w * h)
            .flat_map(|i| [(i * 7) as u8, (i / 3) as u8, 200, (i % 256) as u8])
            .collect();
        let mut png = Vec::new();
        image::ImageEncoder::write_image(
            image::codecs::png::PngEncoder::new(&mut png),
            &rgba,
            w,
            h,
            image::ExtendedColorType::Rgba8,
        )
        .unwrap();
        let png = Arc::new(png);
        let mut painted = Painted::default();
        let header = painted.add(&rgba, w, h).unwrap();
        let tree = |data: &Arc<Vec<u8>>| {
            let data = Arc::clone(data);
            let mut options = usvg::Options::default();
            options.image_href_resolver.resolve_string =
                Box::new(move |_, _| Some(usvg::ImageKind::PNG(Arc::clone(&data))));
            let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="120" height="90">
                <rect width="120" height="90" fill="#ddeeff"/>
                <image href="x" x="20" y="10" width="60" height="40"/>
                <g opacity="0.6"><image href="x" x="90" y="60" width="60" height="40"/></g></svg>"##;
            usvg::Tree::from_str(svg, &options).unwrap()
        };
        for scale in [1.0, 1.5, 0.7] {
            let transform = Transform::from_scale(scale, scale);
            let mut actual = Pixmap::new(120, 90).unwrap();
            let mut reference = actual.clone();
            assert!(render(&tree(&header), transform, &painted, &mut actual));
            resvg::render(&tree(&png), transform, &mut reference.as_mut());
            // Premultiplying rounds by hand here, and in tiny-skia there.
            for (a, b) in actual.data().iter().zip(reference.data()) {
                assert!(a.abs_diff(*b) <= 2, "{a} is not {b} at scale {scale}");
            }
        }
    }
}

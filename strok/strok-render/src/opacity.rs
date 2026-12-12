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

pub(crate) fn render(tree: &usvg::Tree, transform: Transform, target: &mut Pixmap) {
    let width = target.width();
    let height = target.height();
    // resvg limits layers to a two-canvas margin on every side. Keep this
    // global limit even inside a nested layer so clipping and AA stay exact.
    let limits = IntRect::from_xywh(-2 * width as i32, -2 * height as i32, 5 * width, 5 * height);
    if let Some(limits) = limits.filter(|_| supported(tree.root())) {
        draw_children(tree.root(), transform, limits, target);
    } else {
        resvg::render(tree, transform, &mut target.as_mut());
    }
}

fn supported(group: &Group) -> bool {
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
            Node::Group(group) => supported(group),
            Node::Text(text) => supported(text.flattened()),
            Node::Path(path) => supported_path(path),
            Node::Image(_) => false,
        })
}

fn supported_path(path: &Path) -> bool {
    path.fill()
        .is_none_or(|f| !matches!(f.paint(), usvg::Paint::Pattern(_)))
        && path
            .stroke()
            .is_none_or(|s| !matches!(s.paint(), usvg::Paint::Pattern(_)))
}

fn draw_children(parent: &Group, transform: Transform, limits: IntRect, target: &mut Pixmap) {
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
            Node::Image(_) => continue, // Handled by resvg.
        };
        let local = transform.pre_concat(group.transform());
        if !group.should_isolate() {
            draw_children(group, local, limits, target);
        } else if group.opacity().get() > 0.0 {
            draw_layer(group, local, limits, target);
        }
    }
}

fn draw_layer(
    group: &Group,
    transform: Transform,
    limits: IntRect,
    target: &mut Pixmap,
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
    let visible = IntRect::from_xywh(0, 0, target.width(), target.height())?.intersect(&rect)?;
    let dx = bounds.x() - (bounds.x() - rect.x() as f32);
    let dy = bounds.y() - (bounds.y() - rect.y() as f32);
    let local = Transform::from_translate(-dx, -dy).pre_concat(transform);

    let mut layer = Pixmap::new(rect.width(), rect.height())?;
    draw_children(group, local, limits, &mut layer);
    if let Some(clip) = group.clip_path() {
        let mut stencil = Pixmap::new(rect.width(), rect.height())?;
        stencil.fill(sk::Color::BLACK);
        let clip_transform = local.pre_concat(clip.transform());
        for node in clip.root().children() {
            if let Node::Path(path) = node {
                if path.is_visible() {
                    fill_path(path, clip_transform, sk::BlendMode::Clear, &mut stencil);
                }
            }
        }
        let mut mask = sk::Mask::from_pixmap(stencil.as_ref(), sk::MaskType::Alpha);
        mask.invert();
        layer.apply_mask(&mask);
    }
    composite(target, &layer, rect, visible, group.opacity().get());
    Some(())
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
        let pixels = dst[..bytes].as_chunks_mut::<4>().0;
        for (out, pixel) in pixels.iter_mut().zip(src[..bytes].as_chunks::<4>().0) {
            if *pixel == [0; 4] {
                continue;
            }
            // Match tiny-skia's high precision pipeline, including ties-to-even.
            const SCALE: f32 = 1.0 / 255.0;
            let inv_alpha = 1.0 - pixel[3] as f32 * SCALE * opacity;
            for i in 0..4 {
                let value = out[i] as f32 * SCALE * inv_alpha + pixel[i] as f32 * SCALE * opacity;
                out[i] = (value * 255.0).round_ties_even() as u8;
            }
        }
    }
}

fn draw_path(path: &Path, transform: Transform, target: &mut Pixmap) {
    let fill_first = path.paint_order() == usvg::PaintOrder::FillAndStroke;
    if fill_first {
        fill_path(path, transform, sk::BlendMode::SourceOver, target);
    }
    if let Some(stroke) = path.stroke() {
        if let Some(paint) = paint(path, stroke.paint(), stroke.opacity()) {
            target.stroke_path(path.data(), &paint, &stroke.to_tiny_skia(), transform, None);
        }
    }
    if !fill_first {
        fill_path(path, transform, sk::BlendMode::SourceOver, target);
    }
}

fn fill_path(path: &Path, transform: Transform, blend_mode: sk::BlendMode, target: &mut Pixmap) {
    let bounds = path.data().bounds();
    if bounds.width() == 0.0 || bounds.height() == 0.0 {
        return;
    }
    let Some(fill) = path.fill() else { return };
    let Some(mut paint) = paint(path, fill.paint(), fill.opacity()) else {
        return;
    };
    paint.blend_mode = blend_mode;
    let rule = match fill.rule() {
        usvg::FillRule::NonZero => sk::FillRule::Winding,
        usvg::FillRule::EvenOdd => sk::FillRule::EvenOdd,
    };
    target.fill_path(path.data(), &paint, rule, transform, None);
}

fn paint(path: &Path, source: &usvg::Paint, opacity: usvg::Opacity) -> Option<sk::Paint<'static>> {
    let color =
        |c: usvg::Color, a: usvg::Opacity| sk::Color::from_rgba8(c.red, c.green, c.blue, a.to_u8());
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
        assert_eq!(supported(tree.root()), expect_fast_path, "{contents}");
        for transform in [
            Transform::identity(),
            Transform::from_scale(0.63, 0.72),
            Transform::from_row(1.73, 0.0, 0.0, 2.39, -32.75, -54.125),
        ] {
            let mut actual = Pixmap::new(113, 85).unwrap();
            let mut reference = actual.clone();
            render(&tree, transform, &mut actual);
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
}

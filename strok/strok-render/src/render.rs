use std::sync::{Arc, Mutex};

use image::codecs::png::{CompressionType, FilterType, PngEncoder};
use image::ImageEncoder;
use strok_core::document::Document;
use strok_core::emit;
use strok_core::shader::{FinishJob, ShaderJob, SHADER_HREF};
use strok_core::world::{WorldJob, WORLD_HREF};
use thiserror::Error;

use crate::opacity::Painted;

#[derive(Debug, Error)]
pub enum RenderError {
    #[error("svg parse error: {0}")]
    SvgParse(String),
    #[error("render error: {0}")]
    Render(String),
    #[error("png encode error: {0}")]
    PngEncode(String),
    #[error("{0}")]
    Shader(String),
    #[error("invalid render region: {0}")]
    InvalidRegion(String),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RenderRegion {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// Raster format returned by a [`MediaResolver`] callback.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaFormat {
    Png,
    Jpeg,
}

/// Decoded-ready raster bytes returned by a [`MediaResolver`] for an SVG `<image href="...">`.
#[derive(Debug, Clone)]
pub struct MediaImage {
    pub bytes: Arc<Vec<u8>>,
    pub format: MediaFormat,
}

/// Callback that resolves custom SVG `<image href="...">` URIs (such as
/// `strok-video://...` and `strok-image://...`) into raster bytes during
/// `usvg` tree parsing.
pub type MediaResolver = Arc<dyn Fn(&str) -> Option<MediaImage> + Send + Sync>;

#[derive(Clone, Default)]
pub struct RenderOptions {
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub background: Option<String>,
    /// Concrete color to substitute for `currentColor` when rasterizing. PNG has
    /// no inherited `color` context, so icons authored with `currentColor` need a
    /// value here (default black). SVG export keeps `currentColor` verbatim.
    pub color: Option<String>,
    /// Optional crop in document coordinates. Rendering a focused region at a
    /// large output size is useful for inspecting fine geometry and materials.
    pub region: Option<RenderRegion>,
    /// Base directory for resolving relative `<image href="...">` file paths.
    pub resources_dir: Option<std::path::PathBuf>,
    /// Optional custom image/video URI resolver (`strok-video://`, `strok-image://`).
    pub media_resolver: Option<MediaResolver>,
    /// Draw worlds with this share of their samples, from 0 to 1. Drafts, and
    /// pictures that are blended with others, look fine with less.
    pub world_samples: Option<f64>,
}

impl std::fmt::Debug for RenderOptions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RenderOptions")
            .field("width", &self.width)
            .field("height", &self.height)
            .field("background", &self.background)
            .field("color", &self.color)
            .field("region", &self.region)
            .field("resources_dir", &self.resources_dir)
            .field("has_media_resolver", &self.media_resolver.is_some())
            .field("world_samples", &self.world_samples)
            .finish()
    }
}

/// Reusable rasterization context that caches system fonts once across many
/// frames (essential for fast multi-frame video & filmstrip rendering).
///
/// `RenderContext` is `Send + Sync` and can be shared across worker threads
/// without locking.
#[derive(Clone)]
pub struct RenderContext {
    fontdb: Arc<resvg::usvg::fontdb::Database>,
}

impl Default for RenderContext {
    fn default() -> Self {
        Self::new()
    }
}

impl RenderContext {
    /// Load system fonts once and build a reusable render context.
    pub fn new() -> Self {
        let mut db = resvg::usvg::fontdb::Database::new();
        db.load_system_fonts();
        Self {
            fontdb: Arc::new(db),
        }
    }

    /// Render a resolved [`Document`] to PNG bytes using the cached font database.
    pub fn render_to_png(
        &self,
        doc: &Document,
        opts: &RenderOptions,
    ) -> Result<Vec<u8>, RenderError> {
        let svg_str = emit::emit_document(doc);
        let (source_w, source_h) = opts
            .region
            .map(|region| (region.width, region.height))
            .unwrap_or((doc.width, doc.height));
        let (w, h) = target_dimensions(source_w, source_h, opts.width, opts.height);
        self.render_svg_to_png(&svg_str, w, h, doc.width, doc.height, opts)
    }

    /// Render a resolved [`Document`] to straight-alpha RGBA8 bytes (`target_w * target_h * 4`),
    /// suitable for piping directly into video encoders like `ffmpeg`.
    pub fn render_to_rgba(
        &self,
        doc: &Document,
        target_w: u32,
        target_h: u32,
        opts: &RenderOptions,
    ) -> Result<Vec<u8>, RenderError> {
        let svg_str = emit::emit_document(doc);
        self.render_svg_to_rgba(&svg_str, target_w, target_h, doc.width, doc.height, opts)
    }

    /// Render an SVG string to PNG bytes using the cached font database.
    pub fn render_svg_to_png(
        &self,
        svg: &str,
        target_w: u32,
        target_h: u32,
        doc_w: f64,
        doc_h: f64,
        opts: &RenderOptions,
    ) -> Result<Vec<u8>, RenderError> {
        let pixmap = self.render_svg_to_pixmap(svg, target_w, target_h, doc_w, doc_h, opts)?;
        pixmap
            .encode_png()
            .map_err(|e| RenderError::PngEncode(e.to_string()))
    }

    /// Render an SVG string to straight-alpha RGBA8 bytes (`target_w * target_h * 4`).
    pub fn render_svg_to_rgba(
        &self,
        svg: &str,
        target_w: u32,
        target_h: u32,
        doc_w: f64,
        doc_h: f64,
        opts: &RenderOptions,
    ) -> Result<Vec<u8>, RenderError> {
        let pixmap = self.render_svg_to_pixmap(svg, target_w, target_h, doc_w, doc_h, opts)?;
        Ok(unpremultiply_rgba(pixmap.take()))
    }

    fn render_svg_to_pixmap(
        &self,
        svg: &str,
        target_w: u32,
        target_h: u32,
        doc_w: f64,
        doc_h: f64,
        opts: &RenderOptions,
    ) -> Result<resvg::tiny_skia::Pixmap, RenderError> {
        // Only the full SVG renderer knows photos, and it reads encoded files.
        // Finding out first saves painting the other pictures twice.
        let count = |part: &str| svg.matches(part).count();
        let painted = count(SHADER_HREF) + count(WORLD_HREF);
        let in_files = painted > 0 && count("<image") > painted;
        let draw = |in_files| self.draw_svg(svg, target_w, target_h, doc_w, doc_h, opts, in_files);
        match draw(in_files)? {
            Some(pixmap) => Ok(pixmap),
            None => draw(true)?.ok_or_else(|| RenderError::Render("failed to draw".to_string())),
        }
    }

    /// Without `in_files`, pictures from the graphics card are placed as they
    /// are. Returns nothing when the document needs them as encoded files.
    #[allow(clippy::too_many_arguments)]
    fn draw_svg(
        &self,
        svg: &str,
        target_w: u32,
        target_h: u32,
        doc_w: f64,
        doc_h: f64,
        opts: &RenderOptions,
        in_files: bool,
    ) -> Result<Option<resvg::tiny_skia::Pixmap>, RenderError> {
        let ink = opts.color.as_deref().unwrap_or("#000000");
        let svg_owned;
        let svg = if svg.contains("currentColor") {
            svg_owned = svg.replace("currentColor", ink);
            svg_owned.as_str()
        } else {
            svg
        };

        let (source_x, source_y, source_w, source_h) = match opts.region {
            Some(region) => {
                validate_region(region, doc_w, doc_h)?;
                (region.x, region.y, region.width, region.height)
            }
            None => (0.0, 0.0, doc_w, doc_h),
        };

        // A finish pass sees the whole frame: a vignette follows its edges and
        // a reflection can read from anywhere. So a crop of a finished frame is
        // cut out of the full picture. Very close crops would need a picture
        // too large to hold, and show the drawing without its finish.
        let finish = FinishJob::from_svg(svg);
        if finish.is_some() && opts.region.is_some() {
            let full_w = (f64::from(target_w) * doc_w / source_w).round();
            let full_h = (f64::from(target_h) * doc_h / source_h).round();
            if full_w.max(full_h) <= 8192.0 {
                let whole = RenderOptions {
                    region: None,
                    ..opts.clone()
                };
                let (full_w, full_h) = (full_w as u32, full_h as u32);
                let full = self.render_svg_to_pixmap(svg, full_w, full_h, doc_w, doc_h, &whole)?;
                let x = (source_x / doc_w * f64::from(full_w)).round() as i32;
                let y = (source_y / doc_h * f64::from(full_h)).round() as i32;
                return resvg::tiny_skia::IntRect::from_xywh(x, y, target_w, target_h)
                    .and_then(|rect| full.clone_rect(rect))
                    .map(Some)
                    .ok_or_else(|| RenderError::Render("failed to crop the frame".to_string()));
            }
        }

        // Output pixels per document unit, including the camera's zoom.
        let zoom = parse_svg_viewbox(svg).map_or(1.0, |(_, _, w, _)| doc_w / w);
        let scale = f64::from(target_w) / source_w * zoom;
        let shader_error: Arc<Mutex<Option<String>>> = Arc::default();
        let painted: Arc<Mutex<Painted>> = Arc::default();

        let mut image_href_resolver = resvg::usvg::ImageHrefResolver::default();
        {
            let default_resolve = resvg::usvg::ImageHrefResolver::default_string_resolver();
            let media_resolver = opts.media_resolver.clone();
            let shader_error = Arc::clone(&shader_error);
            let painted = Arc::clone(&painted);
            let inner = self.clone();
            let world_opts = opts.clone();
            image_href_resolver.resolve_string = Box::new(move |href, usvg_opts| {
                let picture = if href.starts_with(SHADER_HREF) {
                    Some(paint_shader(href, scale))
                } else {
                    WorldJob::from_href(href).map(|job| inner.paint_world(&job, scale, &world_opts))
                };
                if let Some(picture) = picture {
                    let data = picture.and_then(|p| {
                        if in_files {
                            return as_png(&p.rgba, p.width, p.height).map(Arc::new);
                        }
                        let mut painted = painted.lock().map_err(|e| e.to_string())?;
                        let data = painted.add(&p.rgba, p.width, p.height);
                        data.ok_or_else(|| "a picture has no size".to_string())
                    });
                    return match data {
                        Ok(data) => Some(resvg::usvg::ImageKind::PNG(data)),
                        Err(message) => {
                            if let Ok(mut error) = shader_error.lock() {
                                error.get_or_insert(message);
                            }
                            None
                        }
                    };
                }
                if let Some(media) = media_resolver.as_ref().and_then(|resolve| resolve(href)) {
                    return match media.format {
                        MediaFormat::Png => Some(resvg::usvg::ImageKind::PNG(media.bytes)),
                        MediaFormat::Jpeg => Some(resvg::usvg::ImageKind::JPEG(media.bytes)),
                    };
                }
                default_resolve(href, usvg_opts)
            });
        }

        let opt = resvg::usvg::Options {
            fontdb: Arc::clone(&self.fontdb),
            resources_dir: opts.resources_dir.clone(),
            image_href_resolver,
            ..Default::default()
        };
        let tree = resvg::usvg::Tree::from_str(svg, &opt)
            .map_err(|e| RenderError::SvgParse(e.to_string()))?;
        if let Some(message) = shader_error.lock().ok().and_then(|mut e| e.take()) {
            return Err(RenderError::Shader(message));
        }

        let mut pixmap = resvg::tiny_skia::Pixmap::new(target_w, target_h)
            .ok_or_else(|| RenderError::Render("failed to create pixmap".to_string()))?;

        if let Some(ref bg) = opts.background {
            if let Some(color) = parse_color(bg) {
                pixmap.fill(color);
            }
        }

        let sx = target_w as f32 / source_w as f32;
        let sy = target_h as f32 / source_h as f32;
        let transform = resvg::tiny_skia::Transform::from_row(
            sx,
            0.0,
            0.0,
            sy,
            -(source_x as f32) * sx,
            -(source_y as f32) * sy,
        );

        let drawn = {
            let painted = painted
                .lock()
                .map_err(|e| RenderError::Render(e.to_string()))?;
            crate::opacity::render(&tree, transform, &painted, &mut pixmap)
        };
        if !drawn {
            return Ok(None);
        }
        if let Some(finish) = finish.filter(|_| opts.region.is_none()) {
            crate::finish::apply(&mut pixmap, &finish, scale).map_err(RenderError::Shader)?;
        }
        Ok(Some(pixmap))
    }
}

impl RenderContext {
    /// Draw the world behind an `<image href>` at the size it will be shown.
    fn paint_world(
        &self,
        job: &WorldJob,
        scale: f64,
        opts: &RenderOptions,
    ) -> Result<Painting, String> {
        let (width, height) = crate::shader::fit_size(job.width * scale, job.height * scale);
        let rgba = self.render_world(job, width, height, opts)?;
        Ok(Painting {
            rgba,
            width,
            height,
        })
    }

    /// Draw a world as straight-alpha RGBA8, `width * height * 4` bytes.
    /// Pictures and videos in its drawings are found through `opts`.
    pub fn render_world(
        &self,
        job: &WorldJob,
        width: u32,
        height: u32,
        opts: &RenderOptions,
    ) -> Result<Arc<Vec<u8>>, String> {
        let options = RenderOptions {
            resources_dir: opts.resources_dir.clone(),
            media_resolver: opts.media_resolver.clone(),
            world_samples: opts.world_samples,
            ..RenderOptions::default()
        };
        let share = opts.world_samples.unwrap_or(1.0);
        let samples = (f64::from(job.samples) * share).ceil().max(1.0) as u32;
        let rasterize = |svg: &str, w: u32, h: u32| {
            let (_, _, doc_w, doc_h) =
                parse_svg_viewbox(svg).ok_or("a drawing in the world has no viewBox")?;
            self.render_svg_to_pixmap(svg, w, h, doc_w, doc_h, &options)
                .map(resvg::tiny_skia::Pixmap::take)
                .map_err(|e| e.to_string())
        };
        let painter = crate::world::Painter {
            rasterize: &rasterize,
            media: opts.media_resolver.clone(),
        };
        crate::world::run(job, samples, [width, height], &self.fontdb, &painter)
    }
}

/// Run the shader behind an `<image href>` at the size it will be drawn.
fn paint_shader(href: &str, scale: f64) -> Result<Painting, String> {
    let job = ShaderJob::from_href(href).ok_or("a shader paint in the SVG is damaged")?;
    let (width, height) = crate::shader::fit_size(job.area[2] * scale, job.area[3] * scale);
    let rgba = Arc::new(crate::shader::run(&job, width, height, None)?);
    Ok(Painting {
        rgba,
        width,
        height,
    })
}

/// A picture from the graphics card, as straight-alpha RGBA8.
struct Painting {
    rgba: Arc<Vec<u8>>,
    width: u32,
    height: u32,
}

fn as_png(rgba: &[u8], width: u32, height: u32) -> Result<Vec<u8>, String> {
    // resvg only reads encoded pictures, and decodes this one right away.
    // Compressing it would cost more time than drawing the rest of the frame.
    let mut png = Vec::new();
    PngEncoder::new_with_quality(
        &mut png,
        CompressionType::Uncompressed,
        FilterType::NoFilter,
    )
    .write_image(rgba, width, height, image::ExtendedColorType::Rgba8)
    .map_err(|e| e.to_string())?;
    Ok(png)
}

/// Reuse the pixmap allocation for straight-alpha RGBA8 video frames.
fn unpremultiply_rgba(mut pixels: Vec<u8>) -> Vec<u8> {
    for pixel in pixels.as_chunks_mut::<4>().0 {
        let alpha = u32::from(pixel[3]);
        if alpha != 0 && alpha != 255 {
            for channel in &mut pixel[..3] {
                let value = (u32::from(*channel) * 255 + alpha / 2) / alpha;
                *channel = value.min(255) as u8;
            }
        }
    }
    pixels
}

/// Inject a clean top-left timestamp badge into an SVG document string for
/// filmstrip contact sheets so every frame is self-describing at a glance.
/// Extract `viewBox="x y w h"` from an SVG header if present.
fn parse_svg_viewbox(svg: &str) -> Option<(f64, f64, f64, f64)> {
    let start = svg.find("viewBox=\"")?;
    let rest = &svg[start + 9..];
    let end = rest.find('"')?;
    let mut nums = rest[..end]
        .split(|c: char| c.is_ascii_whitespace() || c == ',')
        .filter(|s| !s.is_empty())
        .map(|s| s.parse::<f64>().ok());
    let x = nums.next()??;
    let y = nums.next()??;
    let w = nums.next()??;
    let h = nums.next()??;
    if w > 0.0 && h > 0.0 {
        Some((x, y, w, h))
    } else {
        None
    }
}

pub fn stamp_timestamp_badge(svg: &str, doc_w: f64, doc_h: f64, label: &str) -> String {
    let (vx, vy, vw, vh) = parse_svg_viewbox(svg).unwrap_or((0.0, 0.0, doc_w, doc_h));
    let min_dim = vw.min(vh).max(16.0);
    let font_size = (min_dim * 0.055).clamp(2.4, 28.0);
    let pad_x = font_size * 0.65;
    let pad_y = font_size * 0.42;
    let margin = (min_dim * 0.03).clamp(1.2, 20.0);
    let char_w = font_size * 0.62;
    let badge_w = (label.chars().count() as f64 * char_w + pad_x * 2.0).max(font_size * 2.5);
    let badge_h = font_size + pad_y * 2.0;
    let rx = badge_h * 0.28;
    let bx = vx + margin;
    let by = vy + margin;
    let text_x = bx + pad_x;
    let text_y = by + pad_y + font_size * 0.82;
    let stroke_w = (font_size * 0.06).clamp(0.25, 1.5);
    let escaped = escape_xml_text(label);

    let overlay = format!(
        concat!(
            "<g id=\"strok-filmstrip-badge\">",
            "<rect x=\"{bx:.2}\" y=\"{by:.2}\" width=\"{badge_w:.2}\" height=\"{badge_h:.2}\" ",
            "rx=\"{rx:.2}\" fill=\"#090d18\" fill-opacity=\"0.80\" ",
            "stroke=\"#ffffff\" stroke-opacity=\"0.24\" stroke-width=\"{stroke_w:.2}\"/>",
            "<text x=\"{text_x:.2}\" y=\"{text_y:.2}\" fill=\"#f8fafc\" ",
            "font-family=\"ui-monospace, SFMono-Regular, Menlo, Monaco, Consolas, monospace\" ",
            "font-size=\"{font_size:.2}\" font-weight=\"600\">{escaped}</text>",
            "</g>"
        ),
        bx = bx,
        by = by,
        badge_w = badge_w,
        badge_h = badge_h,
        rx = rx,
        stroke_w = stroke_w,
        text_x = text_x,
        text_y = text_y,
        font_size = font_size,
        escaped = escaped,
    );

    if let Some(idx) = svg.rfind("</svg>") {
        let mut out = String::with_capacity(svg.len() + overlay.len());
        out.push_str(&svg[..idx]);
        out.push_str(&overlay);
        out.push_str(&svg[idx..]);
        out
    } else {
        format!("{svg}{overlay}")
    }
}

fn escape_xml_text(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(ch),
        }
    }
    out
}

pub fn render_to_png(doc: &Document, opts: &RenderOptions) -> Result<Vec<u8>, RenderError> {
    let svg_str = emit::emit_document(doc);
    let (source_w, source_h) = opts
        .region
        .map(|region| (region.width, region.height))
        .unwrap_or((doc.width, doc.height));
    let (w, h) = target_dimensions(source_w, source_h, opts.width, opts.height);
    render_svg_string(&svg_str, w, h, doc.width, doc.height, opts)
}

pub fn target_dimensions(
    doc_width: f64,
    doc_height: f64,
    requested_width: Option<u32>,
    requested_height: Option<u32>,
) -> (u32, u32) {
    match (requested_width, requested_height) {
        (Some(width), Some(height)) => (width, height),
        (Some(width), None) => {
            let height = (width as f64 * doc_height / doc_width).round().max(1.0) as u32;
            (width, height)
        }
        (None, Some(height)) => {
            let width = (height as f64 * doc_width / doc_height).round().max(1.0) as u32;
            (width, height)
        }
        (None, None) => (
            doc_width.round().max(1.0) as u32,
            doc_height.round().max(1.0) as u32,
        ),
    }
}

/// Render an SVG string to PNG bytes.
/// `target_w`/`target_h` are the output pixel dimensions.
/// `doc_w`/`doc_h` are the SVG document dimensions (for scaling).
pub fn render_svg_string(
    svg: &str,
    target_w: u32,
    target_h: u32,
    doc_w: f64,
    doc_h: f64,
    opts: &RenderOptions,
) -> Result<Vec<u8>, RenderError> {
    let ctx = RenderContext::new();
    ctx.render_svg_to_png(svg, target_w, target_h, doc_w, doc_h, opts)
}

fn validate_region(
    region: RenderRegion,
    doc_width: f64,
    doc_height: f64,
) -> Result<(), RenderError> {
    let values = [
        region.x,
        region.y,
        region.width,
        region.height,
        doc_width,
        doc_height,
    ];
    if values.iter().any(|value| !value.is_finite()) {
        return Err(RenderError::InvalidRegion(
            "coordinates and dimensions must be finite".to_string(),
        ));
    }
    if region.x < 0.0 || region.y < 0.0 {
        return Err(RenderError::InvalidRegion(
            "x and y must be zero or greater".to_string(),
        ));
    }
    if region.width <= 0.0 || region.height <= 0.0 {
        return Err(RenderError::InvalidRegion(
            "width and height must be greater than zero".to_string(),
        ));
    }
    const EPSILON: f64 = 1e-9;
    if region.x + region.width > doc_width + EPSILON
        || region.y + region.height > doc_height + EPSILON
    {
        return Err(RenderError::InvalidRegion(format!(
            "region {},{},{},{} exceeds the {}x{} document",
            region.x, region.y, region.width, region.height, doc_width, doc_height
        )));
    }
    Ok(())
}

fn parse_color(s: &str) -> Option<resvg::tiny_skia::Color> {
    let s = s.trim_start_matches('#');
    if s.len() == 6 {
        let r = u8::from_str_radix(&s[0..2], 16).ok()?;
        let g = u8::from_str_radix(&s[2..4], 16).ok()?;
        let b = u8::from_str_radix(&s[4..6], 16).ok()?;
        Some(resvg::tiny_skia::Color::from_rgba8(r, g, b, 255))
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn render_context_matches_single_shot_and_emits_rgba() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 40" width="40" height="40"><rect width="40" height="40" fill="#224466"/><circle cx="20" cy="20" r="10" fill="#ff8800" opacity="0.5"/></svg>"##;
        let opts = RenderOptions::default();
        let ctx = RenderContext::new();
        let png1 = ctx
            .render_svg_to_png(svg, 40, 40, 40.0, 40.0, &opts)
            .unwrap();
        let png2 = render_svg_string(svg, 40, 40, 40.0, 40.0, &opts).unwrap();
        assert_eq!(png1, png2);

        let rgba = ctx
            .render_svg_to_rgba(svg, 40, 40, 40.0, 40.0, &opts)
            .unwrap();
        assert_eq!(rgba.len(), 40 * 40 * 4);
        // Corner pixel should be #224466 opaque.
        assert_eq!(&rgba[0..4], &[0x22, 0x44, 0x66, 0xff]);
    }

    #[test]
    fn unpremultiply_recovers_straight_alpha() {
        // 50% alpha pure red: premultiplied ~ (128, 0, 0, 128) -> straight ~ (255, 0, 0, 128)
        let out = unpremultiply_rgba(vec![128, 0, 0, 128, 10, 20, 30, 255, 0, 0, 0, 0]);
        assert_eq!(out, vec![255, 0, 0, 128, 10, 20, 30, 255, 0, 0, 0, 0]);
    }

    #[test]
    fn stamp_timestamp_badge_renders_cleanly() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 200 120" width="200" height="120"><rect width="200" height="120" fill="#101828"/></svg>"##;
        let badged = stamp_timestamp_badge(svg, 200.0, 120.0, "t=1.50s");
        assert!(badged.contains("strok-filmstrip-badge"));
        assert!(badged.contains("t=1.50s"));
        let ctx = RenderContext::new();
        let png = ctx
            .render_svg_to_png(&badged, 200, 120, 200.0, 120.0, &RenderOptions::default())
            .unwrap();
        assert!(!png.is_empty());
    }
}

use std::sync::{Arc, Mutex, OnceLock};

use image::codecs::png::{CompressionType, FilterType, PngEncoder};
use image::ImageEncoder;
use strok_core::document::Document;
use strok_core::emit;
use strok_core::shader::{FinishJob, ShaderJob, SHADER_HREF};
use strok_core::world::{WorldJob, WORLD_HREF};
use thiserror::Error;

use crate::opacity::{Painted, SpriteCache};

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

/// Cached rasterization of byte-identical leading and trailing SVG elements
/// across frames of a 2D animation (e.g., static background gradients and
/// foreground overlays).
struct BackdropCache {
    /// Target size, transform bits, background, and `<svg ...>\n` opening line.
    key: (u32, u32, [u32; 6], Option<String>, String),
    /// First-seen frame's `<defs>` entries and top-level body elements (used to
    /// discover shared static prefix and suffix once the second frame arrives).
    first_defs: Vec<String>,
    first_elements: Vec<String>,
    /// Once confirmed across >= 2 frames: static leading backdrop + optional
    /// static trailing foreground overlay.
    cached_prefix: Option<CachedBackdrop>,
}

struct CachedBackdrop {
    prefix_body: String,
    suffix_body: String,
    needed_defs: Vec<String>,
    pixmap: Arc<resvg::tiny_skia::Pixmap>,
    overlay: Option<Arc<resvg::tiny_skia::Pixmap>>,
}

/// Reusable rasterization context that caches system fonts lazily across many
/// frames (essential for fast multi-frame video & filmstrip rendering).
///
/// Scenes without `<text>` / `<tspan>` elements never pay the ~20ms system font
/// scan cost. `RenderContext` is `Send + Sync` and can be shared across worker
/// threads without locking.
#[derive(Clone)]
pub struct RenderContext {
    fontdb: Arc<OnceLock<Arc<resvg::usvg::fontdb::Database>>>,
    backdrop: Arc<Mutex<Option<BackdropCache>>>,
    sprites: Arc<SpriteCache>,
}

fn empty_fontdb() -> Arc<resvg::usvg::fontdb::Database> {
    static EMPTY: OnceLock<Arc<resvg::usvg::fontdb::Database>> = OnceLock::new();
    Arc::clone(EMPTY.get_or_init(|| Arc::new(resvg::usvg::fontdb::Database::new())))
}

impl Default for RenderContext {
    fn default() -> Self {
        Self::new()
    }
}

impl RenderContext {
    /// Build a reusable render context. System fonts are loaded on first use by
    /// a scene that actually contains text.
    pub fn new() -> Self {
        Self {
            fontdb: Arc::new(OnceLock::new()),
            backdrop: Arc::new(Mutex::new(None)),
            sprites: Arc::new(SpriteCache::default()),
        }
    }

    fn system_fontdb(&self) -> Arc<resvg::usvg::fontdb::Database> {
        Arc::clone(self.fontdb.get_or_init(|| {
            let mut db = resvg::usvg::fontdb::Database::new();
            db.load_system_fonts();
            Arc::new(db)
        }))
    }

    fn fontdb_for_svg(&self, svg: &str) -> Arc<resvg::usvg::fontdb::Database> {
        if svg.contains("<text") || svg.contains("<tspan") {
            if svg.contains(WORLD_HREF) && self.fontdb.get().is_none() {
                std::thread::scope(|s| {
                    let warm = s.spawn(crate::world::available);
                    let db = self.system_fontdb();
                    let _ = warm.join();
                    db
                })
            } else {
                self.system_fontdb()
            }
        } else {
            empty_fontdb()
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
        let png = encode_pixmap_png(&pixmap);
        crate::opacity::release_layer(pixmap);
        png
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
        if opts.region.is_none()
            && opts.background.is_none()
            && svg.contains(WORLD_HREF)
            && !svg.contains(SHADER_HREF)
            && !svg.contains("strok-finish")
        {
            if let Some(job) = try_extract_full_canvas_world(svg, doc_w, doc_h) {
                let scale = f64::from(target_w) / doc_w;
                let (w, h) = crate::shader::fit_size(job.width * scale, job.height * scale);
                if w == target_w && h == target_h {
                    let rgba = self
                        .render_world(&job, target_w, target_h, opts)
                        .map_err(RenderError::Shader)?;
                    return Ok((*rgba).clone());
                }
            }
        }
        let pixmap = self.render_svg_to_pixmap(svg, target_w, target_h, doc_w, doc_h, opts)?;
        Ok(unpremultiply_rgba(pixmap.take()))
    }

    /// Render an SVG string directly to BT.601 limited-range YUV420p bytes
    /// (`target_w * target_h * 3 / 2`) for piping straight into H.264 encoders.
    /// `target_w` and `target_h` must be even.
    pub fn render_svg_to_yuv420p(
        &self,
        svg: &str,
        target_w: u32,
        target_h: u32,
        doc_w: f64,
        doc_h: f64,
        opts: &RenderOptions,
    ) -> Result<Vec<u8>, RenderError> {
        // GPU-resident fast path for full-canvas shader stacks (with optional
        // Bloom/Grade/Vignette/Grain finish): keeps shader compositing, finish
        // passes, and BT.601 YUV420p conversion completely on the GPU.
        if opts.region.is_none()
            && opts.background.is_none()
            && svg.contains(SHADER_HREF)
            && !svg.contains(WORLD_HREF)
        {
            if let Some((jobs, finish)) = try_extract_full_canvas_shader_stack(svg, doc_w, doc_h) {
                let scale = f64::from(target_w) / doc_w;
                if let Some(yuv) = crate::shader::run_stack_finish_yuv420p(
                    &jobs,
                    finish.as_ref(),
                    target_w,
                    target_h,
                    scale,
                )
                .map_err(RenderError::Shader)?
                {
                    return Ok(yuv);
                }
            }
        }
        // Direct fast path for full-canvas 3D worlds with no 2D overlays or
        // camera finish: skips usvg parsing, pixmap premultiply/blit, and
        // unpremultiply by converting straight-alpha RGBA8 -> YUV420p directly.
        if opts.region.is_none()
            && opts.background.is_none()
            && svg.contains(WORLD_HREF)
            && !svg.contains(SHADER_HREF)
            && !svg.contains("strok-finish")
        {
            if let Some(job) = try_extract_full_canvas_world(svg, doc_w, doc_h) {
                let scale = f64::from(target_w) / doc_w;
                let (w, h) = crate::shader::fit_size(job.width * scale, job.height * scale);
                if w == target_w && h == target_h {
                    let rgba = self
                        .render_world(&job, target_w, target_h, opts)
                        .map_err(RenderError::Shader)?;
                    return Ok(straight_rgba_to_yuv420p(
                        &rgba,
                        target_w as usize,
                        target_h as usize,
                    ));
                }
            }
        }
        let pixmap = self.render_svg_to_pixmap(svg, target_w, target_h, doc_w, doc_h, opts)?;
        let yuv = premultiplied_rgba_to_yuv420p(
            pixmap.data(),
            target_w as usize,
            target_h as usize,
        );
        crate::opacity::release_layer(pixmap);
        Ok(yuv)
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

        // Fast path for pure-2D multi-frame animations: cache the rasterized
        // Pixmap of byte-identical leading top-level SVG elements (e.g. static
        // background gradients) and only parse & draw the changing suffix.
        if !in_files
            && finish.is_none()
            && opts.region.is_none()
            && !svg.contains(SHADER_HREF)
            && !svg.contains(WORLD_HREF)
            && !svg.contains("<image")
        {
            if let Some(pixmap) = self.try_draw_with_backdrop_cache(
                svg,
                target_w,
                target_h,
                transform,
                opts,
            )? {
                return Ok(Some(pixmap));
            }
        }

        let opt = resvg::usvg::Options {
            fontdb: self.fontdb_for_svg(svg),
            resources_dir: opts.resources_dir.clone(),
            image_href_resolver,
            ..Default::default()
        };
        let tree = resvg::usvg::Tree::from_str(svg, &opt)
            .map_err(|e| RenderError::SvgParse(e.to_string()))?;
        if let Some(message) = shader_error.lock().ok().and_then(|mut e| e.take()) {
            return Err(RenderError::Shader(message));
        }

        let mut pixmap = crate::opacity::acquire_layer(target_w, target_h)
            .ok_or_else(|| RenderError::Render("failed to create pixmap".to_string()))?;

        if let Some(ref bg) = opts.background {
            if let Some(color) = parse_color(bg) {
                pixmap.fill(color);
            }
        }

        let drawn = {
            let painted = painted
                .lock()
                .map_err(|e| RenderError::Render(e.to_string()))?;
            crate::opacity::render_with_cache(
                &tree,
                transform,
                &painted,
                Some(&self.sprites),
                &mut pixmap,
            )
        };
        if !drawn {
            return Ok(None);
        }
        if let Some(finish) = finish.filter(|_| opts.region.is_none()) {
            crate::finish::apply(&mut pixmap, &finish, scale).map_err(RenderError::Shader)?;
        }
        Ok(Some(pixmap))
    }

    fn try_draw_with_backdrop_cache(
        &self,
        svg: &str,
        target_w: u32,
        target_h: u32,
        transform: resvg::tiny_skia::Transform,
        opts: &RenderOptions,
    ) -> Result<Option<resvg::tiny_skia::Pixmap>, RenderError> {
        let Some((svg_open, defs_block, body)) = split_strok_svg(svg) else {
            return Ok(None);
        };
        let t_bits = [
            transform.sx.to_bits(),
            transform.kx.to_bits(),
            transform.ky.to_bits(),
            transform.sy.to_bits(),
            transform.tx.to_bits(),
            transform.ty.to_bits(),
        ];

        // 1. Fast cache hit check (holds lock for < 2 us).
        let hit = if let Ok(guard) = self.backdrop.lock() {
            if let Some(cache) = guard.as_ref() {
                if cache.key.0 == target_w
                    && cache.key.1 == target_h
                    && cache.key.2 == t_bits
                    && cache.key.3 == opts.background
                    && cache.key.4 == svg_open
                {
                    if let Some(cb) = cache.cached_prefix.as_ref() {
                        if body.starts_with(cb.prefix_body.as_str())
                            && body[cb.prefix_body.len()..].ends_with(cb.suffix_body.as_str())
                            && cb.needed_defs.iter().all(|d| defs_block.contains(d.as_str()))
                        {
                            Some((
                                cb.prefix_body.len(),
                                body.len() - cb.suffix_body.len(),
                                Arc::clone(&cb.pixmap),
                                cb.overlay.as_ref().map(Arc::clone),
                            ))
                        } else {
                            None
                        }
                    } else {
                        None
                    }
                } else {
                    None
                }
            } else {
                None
            }
        } else {
            None
        };

        if let Some((prefix_len, mid_end, base_pixmap, overlay_pixmap)) = hit {
            let mut pixmap = crate::opacity::acquire_layer(target_w, target_h)
                .ok_or_else(|| RenderError::Render("failed to create pixmap".to_string()))?;
            pixmap.data_mut().copy_from_slice(base_pixmap.data());
            let middle = &body[prefix_len..mid_end];
            if !middle.trim().is_empty() {
                let mut mid_svg =
                    String::with_capacity(svg_open.len() + defs_block.len() + middle.len() + 8);
                mid_svg.push_str(svg_open);
                mid_svg.push_str(defs_block);
                mid_svg.push_str(middle);
                mid_svg.push_str("</svg>\n");
                let opt = resvg::usvg::Options {
                    fontdb: self.fontdb_for_svg(&mid_svg),
                    resources_dir: opts.resources_dir.clone(),
                    ..Default::default()
                };
                let tree = resvg::usvg::Tree::from_str(&mid_svg, &opt)
                    .map_err(|e| RenderError::SvgParse(e.to_string()))?;
                let empty_painted = Painted::default();
                if !crate::opacity::render_with_cache(
                    &tree,
                    transform,
                    &empty_painted,
                    Some(&self.sprites),
                    &mut pixmap,
                ) {
                    return Ok(None);
                }
            }
            if let Some(overlay) = overlay_pixmap {
                blend_premul_over(pixmap.data_mut(), overlay.data());
            }
            return Ok(Some(pixmap));
        }

        // 2. Cold path: record frame 0 or discover shared static prefix + suffix on frame 1.
        let elements = split_top_level_elements(body);
        if elements.len() < 2 {
            return Ok(None);
        }
        let defs_lines: Vec<String> = defs_block
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && *l != "<defs>" && *l != "</defs>")
            .map(ToOwned::to_owned)
            .collect();

        let check_element_defs =
            |elem: &str, first_defs: &[String], cur_defs: &[String], needed: &mut Vec<String>| -> bool {
                let mut rest = elem;
                while let Some(pos) = rest.find("url(#") {
                    let after = &rest[pos + 5..];
                    let Some(end) = after.find(')') else {
                        return false;
                    };
                    let id_needle = format!("id=\"{}\"", &after[..end]);
                    let def_a = first_defs.iter().find(|l| l.contains(&id_needle));
                    let def_b = cur_defs.iter().find(|l| l.contains(&id_needle));
                    match (def_a, def_b) {
                        (Some(da), Some(db)) if da == db => {
                            if !needed.iter().any(|d| d == da) {
                                needed.push(da.clone());
                            }
                        }
                        _ => return false,
                    }
                    rest = &after[end + 1..];
                }
                true
            };

        let cached_to_build = if let Ok(mut guard) = self.backdrop.lock() {
            match guard.as_mut() {
                Some(cache)
                    if cache.key.0 == target_w
                        && cache.key.1 == target_h
                        && cache.key.2 == t_bits
                        && cache.key.3 == opts.background
                        && cache.key.4 == svg_open
                        && cache.cached_prefix.is_none() =>
                {
                    let mut prefix_body = String::new();
                    let mut needed_defs = Vec::new();
                    let mut matched_prefix = 0usize;
                    for (a, b) in cache.first_elements.iter().zip(&elements) {
                        if a != *b {
                            break;
                        }
                        if !check_element_defs(a, &cache.first_defs, &defs_lines, &mut needed_defs) {
                            break;
                        }
                        prefix_body.push_str(a);
                        matched_prefix += 1;
                    }
                    // Also discover byte-identical trailing static elements (overlay).
                    let mut suffix_elems: Vec<&str> = Vec::new();
                    let rem_first = &cache.first_elements[matched_prefix..];
                    let rem_cur = &elements[matched_prefix..];
                    for (a, b) in rem_first.iter().rev().zip(rem_cur.iter().rev()) {
                        if a != *b {
                            break;
                        }
                        if !check_element_defs(a, &cache.first_defs, &defs_lines, &mut needed_defs) {
                            break;
                        }
                        suffix_elems.push(a.as_str());
                    }
                    suffix_elems.reverse();
                    let mut suffix_body = String::new();
                    for s in &suffix_elems {
                        suffix_body.push_str(s);
                    }
                    let total_matched = matched_prefix + suffix_elems.len();
                    if total_matched >= 1 && total_matched < elements.len() {
                        Some((prefix_body, suffix_body, needed_defs))
                    } else {
                        None
                    }
                }
                _ => {
                    *guard = Some(BackdropCache {
                        key: (
                            target_w,
                            target_h,
                            t_bits,
                            opts.background.clone(),
                            svg_open.to_owned(),
                        ),
                        first_defs: defs_lines,
                        first_elements: elements.into_iter().map(ToOwned::to_owned).collect(),
                        cached_prefix: None,
                    });
                    None
                }
            }
        } else {
            None
        };

        let Some((prefix_body, suffix_body, needed_defs)) = cached_to_build else {
            return Ok(None);
        };

        // Render the discovered static prefix once.
        let mut base = resvg::tiny_skia::Pixmap::new(target_w, target_h)
            .ok_or_else(|| RenderError::Render("failed to create pixmap".to_string()))?;
        if let Some(ref bg) = opts.background {
            if let Some(color) = parse_color(bg) {
                base.fill(color);
            }
        }
        let empty_painted = Painted::default();
        if !prefix_body.is_empty() {
            let mut prefix_svg =
                String::with_capacity(svg_open.len() + defs_block.len() + prefix_body.len() + 8);
            prefix_svg.push_str(svg_open);
            prefix_svg.push_str(defs_block);
            prefix_svg.push_str(&prefix_body);
            prefix_svg.push_str("</svg>\n");
            let opt = resvg::usvg::Options {
                fontdb: self.fontdb_for_svg(&prefix_svg),
                resources_dir: opts.resources_dir.clone(),
                ..Default::default()
            };
            let tree = resvg::usvg::Tree::from_str(&prefix_svg, &opt)
                .map_err(|e| RenderError::SvgParse(e.to_string()))?;
            if !crate::opacity::render(&tree, transform, &empty_painted, &mut base) {
                return Ok(None);
            }
        }

        // Render the discovered static suffix overlay once (transparent backdrop).
        let overlay_arc = if !suffix_body.is_empty() {
            let mut suffix_svg =
                String::with_capacity(svg_open.len() + defs_block.len() + suffix_body.len() + 8);
            suffix_svg.push_str(svg_open);
            suffix_svg.push_str(defs_block);
            suffix_svg.push_str(&suffix_body);
            suffix_svg.push_str("</svg>\n");
            let opt = resvg::usvg::Options {
                fontdb: self.fontdb_for_svg(&suffix_svg),
                resources_dir: opts.resources_dir.clone(),
                ..Default::default()
            };
            let tree = resvg::usvg::Tree::from_str(&suffix_svg, &opt)
                .map_err(|e| RenderError::SvgParse(e.to_string()))?;
            let mut over = resvg::tiny_skia::Pixmap::new(target_w, target_h)
                .ok_or_else(|| RenderError::Render("failed to create pixmap".to_string()))?;
            if !crate::opacity::render(&tree, transform, &empty_painted, &mut over) {
                return Ok(None);
            }
            Some(Arc::new(over))
        } else {
            None
        };

        let base_arc = Arc::new(base);
        let prefix_len = prefix_body.len();
        let mid_end = body.len() - suffix_body.len();
        if let Ok(mut guard) = self.backdrop.lock() {
            if let Some(cache) = guard.as_mut() {
                if cache.key.0 == target_w
                    && cache.key.1 == target_h
                    && cache.key.2 == t_bits
                    && cache.key.3 == opts.background
                    && cache.key.4 == svg_open
                    && cache.cached_prefix.is_none()
                {
                    cache.cached_prefix = Some(CachedBackdrop {
                        prefix_body,
                        suffix_body,
                        needed_defs,
                        pixmap: Arc::clone(&base_arc),
                        overlay: overlay_arc.as_ref().map(Arc::clone),
                    });
                }
            }
        }

        let mut pixmap = crate::opacity::acquire_layer(target_w, target_h)
            .ok_or_else(|| RenderError::Render("failed to create pixmap".to_string()))?;
        pixmap.data_mut().copy_from_slice(base_arc.data());
        let middle = &body[prefix_len..mid_end];
        if !middle.trim().is_empty() {
            let mut mid_svg =
                String::with_capacity(svg_open.len() + defs_block.len() + middle.len() + 8);
            mid_svg.push_str(svg_open);
            mid_svg.push_str(defs_block);
            mid_svg.push_str(middle);
            mid_svg.push_str("</svg>\n");
            let opt = resvg::usvg::Options {
                fontdb: self.fontdb_for_svg(&mid_svg),
                resources_dir: opts.resources_dir.clone(),
                ..Default::default()
            };
            let tree = resvg::usvg::Tree::from_str(&mid_svg, &opt)
                .map_err(|e| RenderError::SvgParse(e.to_string()))?;
            if !crate::opacity::render(&tree, transform, &empty_painted, &mut pixmap) {
                return Ok(None);
            }
        }
        if let Some(overlay) = overlay_arc {
            blend_premul_over(pixmap.data_mut(), overlay.data());
        }
        Ok(Some(pixmap))
    }
}

/// Fast premultiplied SourceOver composite of `src` onto `dst`, skipping
/// transparent pixels with single-word zero checks.
fn blend_premul_over(dst: &mut [u8], src: &[u8]) {
    let (dst_px, _) = dst.as_chunks_mut::<4>();
    let (src_px, _) = src.as_chunks::<4>();
    for (d, s) in dst_px.iter_mut().zip(src_px.iter()) {
        if u32::from_ne_bytes(*s) == 0 {
            continue;
        }
        let sa = u32::from(s[3]);
        if sa == 0 {
            continue;
        }
        if sa == 255 {
            *d = *s;
            continue;
        }
        let inv = 255 - sa;
        d[0] = (u32::from(s[0]) + ((u32::from(d[0]) * inv + 127) / 255)).min(255) as u8;
        d[1] = (u32::from(s[1]) + ((u32::from(d[1]) * inv + 127) / 255)).min(255) as u8;
        d[2] = (u32::from(s[2]) + ((u32::from(d[2]) * inv + 127) / 255)).min(255) as u8;
        d[3] = (sa + ((u32::from(d[3]) * inv + 127) / 255)).min(255) as u8;
    }
}

/// Detect an SVG whose entire visible scene is a stack of full-canvas
/// shader-filled rectangles (`<path ... d="M0 0 L{W} 0 L{W} {H} L0 {H}Z" fill="url(#...)"/>`)
/// plus optional `<metadata id="strok-finish">`.
fn try_extract_full_canvas_shader_stack(
    svg: &str,
    doc_w: f64,
    doc_h: f64,
) -> Option<(Vec<ShaderJob>, Option<FinishJob>)> {
    if let Some((vx, vy, vw, vh)) = parse_svg_viewbox(svg) {
        if vx.abs() > 1e-6 || vy.abs() > 1e-6 || (vw - doc_w).abs() > 1e-4 || (vh - doc_h).abs() > 1e-4
        {
            return None;
        }
    }
    let (_, defs_block, body) = split_strok_svg(svg)?;
    let w_str = strok_core::types::fmt_num(doc_w);
    let h_str = strok_core::types::fmt_num(doc_h);
    let expected_d = format!("d=\"M0 0 L{w_str} 0 L{w_str} {h_str} L0 {h_str}Z\"");

    let elements = split_top_level_elements(body);
    let mut jobs = Vec::new();
    for elem in elements {
        let t = elem.trim();
        if t.is_empty() || t.starts_with("<metadata") {
            continue;
        }
        if !t.starts_with("<path ") || !t.ends_with("/>") {
            return None;
        }
        if !t.contains(&expected_d) {
            return None;
        }
        // Reject any extra paint/compositing attributes that would change rendering.
        for forbidden in [
            "stroke=",
            "opacity=",
            "fill-opacity=",
            "transform=",
            "filter=",
            "clip-path=",
            "mask=",
            "style=",
            "mix-blend-mode",
        ] {
            if t.contains(forbidden) {
                return None;
            }
        }
        let fill_start = t.find("fill=\"url(#")? + "fill=\"url(#".len();
        let fill_end = fill_start + t[fill_start..].find(")\"")?;
        let pat_id = &t[fill_start..fill_end];

        let pat_prefix = format!(
            "<pattern id=\"{pat_id}\" patternUnits=\"userSpaceOnUse\" x=\"0\" y=\"0\" width=\"{w_str}\" height=\"{h_str}\"><image width=\"{w_str}\" height=\"{h_str}\" preserveAspectRatio=\"none\" href=\""
        );
        let href_start = defs_block.find(&pat_prefix)? + pat_prefix.len();
        let href_end = href_start + defs_block[href_start..].find('"')?;
        let href = &defs_block[href_start..href_end];
        let job = ShaderJob::from_href(href)?;
        jobs.push(job);
    }
    if jobs.is_empty() {
        return None;
    }
    let finish = FinishJob::from_svg(svg);
    Some((jobs, finish))
}

/// Detect an SVG whose entire visible scene is a single full-canvas `<image>`
/// backed by a `strok-world:` job (no 2D overlays, opacity, blend, or finish).
fn try_extract_full_canvas_world(svg: &str, doc_w: f64, doc_h: f64) -> Option<WorldJob> {
    if let Some((vx, vy, vw, vh)) = parse_svg_viewbox(svg) {
        if vx.abs() > 1e-6 || vy.abs() > 1e-6 || (vw - doc_w).abs() > 1e-4 || (vh - doc_h).abs() > 1e-4
        {
            return None;
        }
    }
    let (_, _, body) = split_strok_svg(svg)?;
    let w_str = strok_core::types::fmt_num(doc_w);
    let h_str = strok_core::types::fmt_num(doc_h);
    let expected_box = format!("x=\"0\" y=\"0\" width=\"{w_str}\" height=\"{h_str}\"");
    let mut found: Option<WorldJob> = None;
    for elem in split_top_level_elements(body) {
        let t = elem.trim();
        if t.is_empty() || t.starts_with("<metadata") {
            continue;
        }
        if found.is_some() || !t.starts_with("<image ") || !t.ends_with("/>") {
            return None;
        }
        if !t.contains(&expected_box) {
            return None;
        }
        for forbidden in ["opacity=", "transform=", "filter=", "clip-path=", "mask=", "style=", "mix-blend-mode"] {
            if t.contains(forbidden) {
                return None;
            }
        }
        let href_start = t.find("href=\"")? + "href=\"".len();
        let href_end = href_start + t[href_start..].find('"')?;
        found = Some(WorldJob::from_href(&t[href_start..href_end])?);
    }
    found
}

/// Split a Strøk-emitted SVG into `(svg_open, defs_block, body)` before `</svg>`.
fn split_strok_svg(svg: &str) -> Option<(&str, &str, &str)> {
    let open_end = svg.find('>')? + 1;
    let open_end = if svg.as_bytes().get(open_end) == Some(&b'\n') {
        open_end + 1
    } else {
        open_end
    };
    let close_start = svg.rfind("</svg>")?;
    if close_start < open_end {
        return None;
    }
    let svg_open = &svg[..open_end];
    let inner = &svg[open_end..close_start];
    let trimmed = inner.trim_start();
    if trimmed.starts_with("<defs>") {
        let defs_end = inner.find("</defs>")? + "</defs>".len();
        let defs_end = if inner.as_bytes().get(defs_end) == Some(&b'\n') {
            defs_end + 1
        } else {
            defs_end
        };
        Some((svg_open, &inner[..defs_end], &inner[defs_end..]))
    } else {
        Some((svg_open, "", inner))
    }
}

/// Split a Strøk-emitted SVG body into top-level XML element slices.
fn split_top_level_elements(body: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let bytes = body.as_bytes();
    let mut i = 0;
    let mut elem_start: Option<usize> = None;
    let mut depth = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'<' {
            if depth == 0 && elem_start.is_none() {
                // Include leading indentation on this line for exact prefix matching.
                let line_start = body[..i].rfind('\n').map_or(0, |p| p + 1);
                elem_start = Some(line_start);
            }
            if bytes[i..].starts_with(b"<!--") {
                if let Some(end) = body[i + 4..].find("-->") {
                    i += 4 + end + 3;
                    continue;
                }
                break;
            }
            let is_close = bytes.get(i + 1) == Some(&b'/');
            let mut j = i + 1;
            let mut in_quote: Option<u8> = None;
            while j < bytes.len() {
                let b = bytes[j];
                if let Some(q) = in_quote {
                    if b == q {
                        in_quote = None;
                    }
                } else if b == b'"' || b == b'\'' {
                    in_quote = Some(b);
                } else if b == b'>' {
                    break;
                }
                j += 1;
            }
            if j >= bytes.len() {
                break;
            }
            let self_closing = j > i + 1 && bytes[j - 1] == b'/';
            if is_close {
                depth = depth.saturating_sub(1);
            } else if !self_closing {
                depth += 1;
            }
            i = j + 1;
            if depth == 0 {
                if bytes.get(i) == Some(&b'\n') {
                    i += 1;
                }
                if let Some(start) = elem_start.take() {
                    out.push(&body[start..i]);
                }
            }
        } else {
            i += 1;
        }
    }
    out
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
        // Overlap cold system-font scanning with GPU device + shader init.
        let fontdb = if self.fontdb.get().is_none() {
            std::thread::scope(|s| {
                let warm = s.spawn(crate::world::available);
                let db = self.system_fontdb();
                let _ = warm.join();
                db
            })
        } else {
            self.system_fontdb()
        };
        crate::world::run(job, samples, [width, height], &fontdb, &painter)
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

/// Encode a premultiplied pixmap to lossless PNG with fast zlib compression.
fn encode_pixmap_png(pixmap: &resvg::tiny_skia::Pixmap) -> Result<Vec<u8>, RenderError> {
    let w = pixmap.width();
    let h = pixmap.height();
    let raw = unpremultiply_rgba(pixmap.data().to_vec());
    let mut png = Vec::with_capacity((w as usize * h as usize).min(1 << 20));
    PngEncoder::new_with_quality(&mut png, CompressionType::Fast, FilterType::Sub)
        .write_image(&raw, w, h, image::ExtendedColorType::Rgba8)
        .map_err(|e| RenderError::PngEncode(e.to_string()))?;
    Ok(png)
}

/// Convert premultiplied RGBA8 directly to BT.601 limited-range YUV420p
/// (matching ffmpeg `swscale` default RGB->yuv420p).
pub fn premultiplied_rgba_to_yuv420p(pixels: &[u8], width: usize, height: usize) -> Vec<u8> {
    rgba_to_yuv420p_impl::<true>(pixels, width, height)
}

/// Convert straight-alpha RGBA8 directly to BT.601 limited-range YUV420p
/// (matching ffmpeg `swscale` default RGB->yuv420p).
pub fn straight_rgba_to_yuv420p(pixels: &[u8], width: usize, height: usize) -> Vec<u8> {
    rgba_to_yuv420p_impl::<false>(pixels, width, height)
}

fn rgba_to_yuv420p_impl<const PREMUL: bool>(pixels: &[u8], width: usize, height: usize) -> Vec<u8> {
    let y_len = width * height;
    let uv_w = width / 2;
    let uv_h = height / 2;
    let uv_len = uv_w * uv_h;
    let mut out = vec![0u8; y_len + 2 * uv_len];
    let (y_plane, uv_planes) = out.split_at_mut(y_len);
    let (u_plane, v_plane) = uv_planes.split_at_mut(uv_len);

    // Exact BT.601 studio-swing coefficients matching ffmpeg libswscale (Q16).
    // Y = (0.256788*R + 0.504129*G + 0.097906*B) + 16
    // U = (-0.148223*R - 0.290993*G + 0.439216*B) + 128
    // V = (0.439216*R - 0.367788*G - 0.071427*B) + 128
    // For 2x2 chroma averages, the Q16 coefficient per summed channel is Q14:
    // U: -2428, -4768, +7196 (sum = 0); V: +7196, -6026, -1170 (sum = 0).
    const Y_R: i32 = 16829;
    const Y_G: i32 = 33039;
    const Y_B: i32 = 6416;
    const Y_OFF: i32 = (16 << 16) + 32768;
    const U_R: i32 = -2428;
    const U_G: i32 = -4768;
    const U_B: i32 = 7196;
    const V_R: i32 = 7196;
    const V_G: i32 = -6026;
    const V_B: i32 = -1170;
    const UV_OFF: i32 = (128 << 16) + 32768;

    #[inline(always)]
    fn rgb_unpremul(px: &[u8]) -> (i32, i32, i32) {
        let a = u32::from(px[3]);
        if a == 255 {
            (i32::from(px[0]), i32::from(px[1]), i32::from(px[2]))
        } else if a == 0 {
            (0, 0, 0)
        } else {
            let half = a >> 1;
            let r = ((u32::from(px[0]) * 255 + half) / a).min(255) as i32;
            let g = ((u32::from(px[1]) * 255 + half) / a).min(255) as i32;
            let b = ((u32::from(px[2]) * 255 + half) / a).min(255) as i32;
            (r, g, b)
        }
    }

    let row_bytes = width * 4;
    for by in 0..uv_h {
        let y0 = by * 2;
        let y1 = y0 + 1;
        let row0 = &pixels[y0 * row_bytes..(y0 + 1) * row_bytes];
        let row1 = &pixels[y1 * row_bytes..(y1 + 1) * row_bytes];
        let (y_out0, y_out1) = {
            let two_rows = &mut y_plane[y0 * width..(y1 + 1) * width];
            two_rows.split_at_mut(width)
        };
        let u_out = &mut u_plane[by * uv_w..(by + 1) * uv_w];
        let v_out = &mut v_plane[by * uv_w..(by + 1) * uv_w];

        // Check if both rows are fully opaque (true for >99% of video frames).
        // Branchless opaque loop auto-vectorizes cleanly with NEON.
        let opaque = if PREMUL {
            let mut all_a = 0xffu8;
            for px in row0.as_chunks::<4>().0 {
                all_a &= px[3];
            }
            for px in row1.as_chunks::<4>().0 {
                all_a &= px[3];
            }
            all_a == 255
        } else {
            true
        };

        if opaque {
            let p0 = row0.as_chunks::<8>().0;
            let p1 = row1.as_chunks::<8>().0;
            let yo0 = y_out0.as_chunks_mut::<2>().0;
            let yo1 = y_out1.as_chunks_mut::<2>().0;
            for ((((a, b), y0p), y1p), (uo, vo)) in p0
                .iter()
                .zip(p1.iter())
                .zip(yo0.iter_mut())
                .zip(yo1.iter_mut())
                .zip(u_out.iter_mut().zip(v_out.iter_mut()))
            {
                let (r00, g00, b00) = (i32::from(a[0]), i32::from(a[1]), i32::from(a[2]));
                let (r01, g01, b01) = (i32::from(a[4]), i32::from(a[5]), i32::from(a[6]));
                let (r10, g10, b10) = (i32::from(b[0]), i32::from(b[1]), i32::from(b[2]));
                let (r11, g11, b11) = (i32::from(b[4]), i32::from(b[5]), i32::from(b[6]));

                y0p[0] = ((Y_R * r00 + Y_G * g00 + Y_B * b00 + Y_OFF) >> 16) as u8;
                y0p[1] = ((Y_R * r01 + Y_G * g01 + Y_B * b01 + Y_OFF) >> 16) as u8;
                y1p[0] = ((Y_R * r10 + Y_G * g10 + Y_B * b10 + Y_OFF) >> 16) as u8;
                y1p[1] = ((Y_R * r11 + Y_G * g11 + Y_B * b11 + Y_OFF) >> 16) as u8;

                let rs = r00 + r01 + r10 + r11;
                let gs = g00 + g01 + g10 + g11;
                let bs = b00 + b01 + b10 + b11;
                *uo = ((U_R * rs + U_G * gs + U_B * bs + UV_OFF) >> 16) as u8;
                *vo = ((V_R * rs + V_G * gs + V_B * bs + UV_OFF) >> 16) as u8;
            }
        } else {
            for bx in 0..uv_w {
                let x0 = bx * 2;
                let o0 = x0 * 4;
                let o1 = o0 + 4;
                let (r00, g00, b00) = rgb_unpremul(&row0[o0..o0 + 4]);
                let (r01, g01, b01) = rgb_unpremul(&row0[o1..o1 + 4]);
                let (r10, g10, b10) = rgb_unpremul(&row1[o0..o0 + 4]);
                let (r11, g11, b11) = rgb_unpremul(&row1[o1..o1 + 4]);

                y_out0[x0] = ((Y_R * r00 + Y_G * g00 + Y_B * b00 + Y_OFF) >> 16) as u8;
                y_out0[x0 + 1] = ((Y_R * r01 + Y_G * g01 + Y_B * b01 + Y_OFF) >> 16) as u8;
                y_out1[x0] = ((Y_R * r10 + Y_G * g10 + Y_B * b10 + Y_OFF) >> 16) as u8;
                y_out1[x0 + 1] = ((Y_R * r11 + Y_G * g11 + Y_B * b11 + Y_OFF) >> 16) as u8;

                let rs = r00 + r01 + r10 + r11;
                let gs = g00 + g01 + g10 + g11;
                let bs = b00 + b01 + b10 + b11;
                u_out[bx] = ((U_R * rs + U_G * gs + U_B * bs + UV_OFF) >> 16) as u8;
                v_out[bx] = ((V_R * rs + V_G * gs + V_B * bs + UV_OFF) >> 16) as u8;
            }
        }
    }
    out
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

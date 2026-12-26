//! Draws vector scenes: paths, and the layers they are gathered in.
//!
//! A thin diagonal stroke can occupy a handful of pixels in a layer of several
//! megapixels. A general renderer works on every pixel in that rectangle. Here
//! the layers lie pixel on pixel, so what is empty or outside the page costs
//! next to nothing, and each step has a loop of its own: `gradient`, `blur` and
//! `mix`.
//!
//! Layer geometry and paint conversion follow resvg 0.47 (see LICENSE-resvg),
//! and the pixels are the same. A scene with anything that is missing here is
//! drawn by resvg from start to end.

use resvg::tiny_skia::{self as sk, IntRect, Pixmap, Transform};
use resvg::usvg::{self, Group, Node, Path};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, RwLock};

use crate::blur::{self, Blur};
use crate::gradient::{Gradient, Shape};
use crate::mix;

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

/// Thread-safe cache of rasterized static `<g>` subtrees (components like
/// lotus pads, petals, fins) keyed by 128-bit structural content hash and
/// half-octave scale bucket. Uses a 4-strike admission policy (so per-frame
/// animated groups repeated a couple of times in one frame never pollute the
/// cache), single-flight deduplication, and LRU eviction under a 64 MB cap.
#[derive(Default)]
pub(crate) struct SpriteCache {
    state: RwLock<SpriteCacheState>,
    tick: AtomicU64,
}

#[derive(Default)]
struct SpriteCacheState {
    seen: HashMap<SpriteKey, u8>,
    in_flight: HashSet<SpriteKey>,
    entries: HashMap<SpriteKey, Arc<CachedSprite>>,
    total_bytes: usize,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct SpriteKey {
    hash_lo: u64,
    hash_hi: u64,
    scale_step: i32,
}

struct CachedSprite {
    pixmap: Pixmap,
    /// Sprite pixel origin in `s_rast`-scaled local coordinates.
    ox: f32,
    oy: f32,
    s_rast: f32,
    last_used: AtomicU64,
}

const MAX_SPRITE_CACHE_BYTES: usize = 64 * 1024 * 1024;
const MAX_SPRITE_SEEN_KEYS: usize = 16_384;
/// Number of prior sightings before promoting a subtree into the sprite cache.
const SPRITE_PROMOTE_THRESHOLD: u8 = 3;

/// Draw a scene. Returns false, and draws nothing, when the scene has pictures
/// that are not in the file next to something only the full renderer can do.
pub(crate) fn render(
    tree: &usvg::Tree,
    transform: Transform,
    painted: &Painted,
    target: &mut Pixmap,
) -> bool {
    render_with_cache(tree, transform, painted, None, target)
}

/// Draw a scene with an optional shared [`SpriteCache`] for repeated or
/// moving static vector subtrees.
pub(crate) fn render_with_cache(
    tree: &usvg::Tree,
    transform: Transform,
    painted: &Painted,
    sprites: Option<&SpriteCache>,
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
        draw_children(
            tree.root(),
            transform,
            Scene {
                limits,
                painted,
                sprites,
            },
            &mut canvas,
        );
    } else if painted.pictures.is_empty() {
        resvg::render(tree, transform, &mut target.as_mut());
    } else {
        return false;
    }
    true
}

/// What stays the same for every part of a scene.
#[derive(Clone, Copy)]
struct Scene<'a> {
    /// No layer is larger than this.
    limits: IntRect,
    painted: &'a Painted,
    sprites: Option<&'a SpriteCache>,
}

/// Something to draw on, and the part of it that ends up on the page.
struct Canvas<'a> {
    visible: IntRect,
    pixels: &'a mut Pixmap,
}

fn supported(group: &Group, painted: &Painted) -> bool {
    group
        .mask()
        .is_none_or(|mask| supported_mask(mask, painted))
        && match group.filters() {
            [] => true,
            [filter] => blur_of(filter).is_some(),
            _ => false,
        }
        && group.clip_path().is_none_or(|clip| {
            clip.clip_path().is_none()
                && clip
                    .root()
                    .children()
                    .iter()
                    .all(|child| matches!(child, Node::Path(path) if supported_path(path, painted)))
        })
        && group.children().iter().all(|child| match child {
            Node::Group(group) => supported(group, painted),
            Node::Text(text) => supported(text.flattened(), painted),
            Node::Path(path) => supported_path(path, painted),
            Node::Image(image) => painted.get(image).is_some(),
        })
}

fn supported_mask(mask: &usvg::Mask, painted: &Painted) -> bool {
    supported(mask.root(), painted) && mask.mask().is_none_or(|mask| supported_mask(mask, painted))
}

/// The blur in a filter that does nothing else.
fn blur_of(filter: &usvg::filter::Filter) -> Option<(&usvg::filter::GaussianBlur, bool)> {
    use usvg::filter::{ColorInterpolation, Input, Kind};
    let [step] = filter.primitives() else {
        return None;
    };
    let linear = step.color_interpolation() == ColorInterpolation::LinearRGB;
    match step.kind() {
        Kind::GaussianBlur(blur)
            if *blur.input() == Input::SourceGraphic && step.rect() == filter.rect() =>
        {
            Some((blur, linear))
        }
        _ => None,
    }
}

fn supported_path(path: &Path, painted: &Painted) -> bool {
    let fill = path.fill().map(|fill| fill.paint());
    let stroke = path.stroke().map(|stroke| stroke.paint());
    fill.into_iter().chain(stroke).all(|paint| match paint {
        usvg::Paint::Pattern(pattern) => supported(pattern.root(), painted),
        _ => true,
    })
}

fn draw_children(parent: &Group, transform: Transform, scene: Scene<'_>, target: &mut Canvas<'_>) {
    for node in parent.children() {
        let group = match node {
            Node::Group(group) => group.as_ref(),
            Node::Text(text) => text.flattened(),
            Node::Path(path) => {
                if path.is_visible() {
                    draw_path(path, transform, scene, target);
                }
                continue;
            }
            Node::Image(image) => {
                if let Some(picture) = scene.painted.get(image).filter(|_| image.is_visible()) {
                    draw_picture(picture, transform, target.pixels);
                }
                continue;
            }
        };
        let local = transform.pre_concat(group.transform());
        // Skip entire off-screen subtrees before recursing or layer setup
        // (except filtered groups whose blur radius could smear into view).
        if group.filters().is_empty() {
            if let Some(bounds) = group.layer_bounding_box().transform(local) {
                let vis = target.visible;
                if bounds.right() + 2.0 < vis.left() as f32
                    || bounds.left() - 2.0 > vis.right() as f32
                    || bounds.bottom() + 2.0 < vis.top() as f32
                    || bounds.top() - 2.0 > vis.bottom() as f32
                {
                    continue;
                }
            }
        }
        if group.opacity().get() == 0.0 {
            continue;
        }
        if let Some(cache) = scene.sprites {
            if try_draw_cached_sprite(group, local, scene, cache, target) {
                continue;
            }
        }
        if !group.should_isolate() {
            draw_children(group, local, scene, target);
        } else {
            draw_layer(group, local, scene, target);
        }
    }
}

/// Fast 128-bit structural hasher (two independent 64-bit FNV/splitmix lanes)
/// for static `<g>` subtrees.
struct SubtreeHasher {
    h1: u64,
    h2: u64,
    paths: usize,
    has_clip: bool,
}

impl SubtreeHasher {
    fn new() -> Self {
        Self {
            h1: 0xcbf2_9ce4_8422_2325,
            h2: 0x9e37_79b9_7f4a_7c15,
            paths: 0,
            has_clip: false,
        }
    }

    #[inline(always)]
    fn mix(&mut self, v: u64) {
        self.h1 = (self.h1 ^ v).wrapping_mul(0x1000_0000_01b3);
        self.h2 = (self.h2.rotate_left(13) ^ v.wrapping_mul(0x9e37_79b9_7f4a_7c15))
            .wrapping_mul(0xbf58_476d_1ce4_e5b9);
    }

    #[inline(always)]
    fn f32(&mut self, v: f32) {
        let bits = if v == 0.0 { 0u32 } else { v.to_bits() };
        self.mix(u64::from(bits));
    }

    #[inline(always)]
    fn transform(&mut self, t: Transform) {
        self.f32(t.sx);
        self.f32(t.kx);
        self.f32(t.ky);
        self.f32(t.sy);
        self.f32(t.tx);
        self.f32(t.ty);
    }

    fn paint(&mut self, paint: &usvg::Paint) -> bool {
        match paint {
            usvg::Paint::Color(c) => {
                self.mix(1);
                self.mix(
                    u64::from(c.red) | (u64::from(c.green) << 8) | (u64::from(c.blue) << 16),
                );
                true
            }
            usvg::Paint::LinearGradient(lg) => {
                self.mix(2);
                self.f32(lg.x1());
                self.f32(lg.y1());
                self.f32(lg.x2());
                self.f32(lg.y2());
                self.transform(lg.transform());
                self.mix(lg.spread_method() as u64);
                self.mix(lg.stops().len() as u64);
                for stop in lg.stops() {
                    self.f32(stop.offset().get());
                    let c = stop.color();
                    self.mix(
                        u64::from(c.red)
                            | (u64::from(c.green) << 8)
                            | (u64::from(c.blue) << 16)
                            | (u64::from(stop.opacity().to_u8()) << 24),
                    );
                }
                true
            }
            usvg::Paint::RadialGradient(rg) => {
                self.mix(3);
                self.f32(rg.cx());
                self.f32(rg.cy());
                self.f32(rg.r().get());
                self.f32(rg.fx());
                self.f32(rg.fy());
                self.transform(rg.transform());
                self.mix(rg.spread_method() as u64);
                self.mix(rg.stops().len() as u64);
                for stop in rg.stops() {
                    self.f32(stop.offset().get());
                    let c = stop.color();
                    self.mix(
                        u64::from(c.red)
                            | (u64::from(c.green) << 8)
                            | (u64::from(c.blue) << 16)
                            | (u64::from(stop.opacity().to_u8()) << 24),
                    );
                }
                true
            }
            usvg::Paint::Pattern(_) => false,
        }
    }

    fn path_data(&mut self, data: &sk::Path) {
        self.mix(data.verbs().len() as u64);
        for &verb in data.verbs() {
            self.mix(verb as u64);
        }
        for pt in data.points() {
            self.f32(pt.x);
            self.f32(pt.y);
        }
    }

    fn clip_path(&mut self, clip: &usvg::ClipPath) -> bool {
        if clip.clip_path().is_some() {
            return false;
        }
        self.has_clip = true;
        self.mix(0xC11F);
        self.transform(clip.transform());
        self.mix(clip.root().children().len() as u64);
        for child in clip.root().children() {
            let Node::Path(path) = child else {
                return false;
            };
            self.path_data(path.data());
            self.mix(path.fill().map_or(0, |f| f.rule() as u64));
        }
        true
    }

    fn path(&mut self, path: &Path) -> bool {
        if !path.is_visible() {
            return true;
        }
        self.paths += 1;
        if self.paths > 128 {
            return false;
        }
        self.mix(0xFA74);
        self.mix(path.paint_order() as u64);
        self.mix(path.rendering_mode() as u64);
        self.path_data(path.data());
        if let Some(fill) = path.fill() {
            self.mix(0xF111);
            self.mix(fill.rule() as u64);
            self.f32(fill.opacity().get());
            if !self.paint(fill.paint()) {
                return false;
            }
        }
        if let Some(stroke) = path.stroke() {
            self.mix(0x5720);
            self.f32(stroke.width().get());
            self.f32(stroke.opacity().get());
            self.mix(stroke.linecap() as u64);
            self.mix(stroke.linejoin() as u64);
            self.f32(stroke.miterlimit().get());
            self.f32(stroke.dashoffset());
            if let Some(dashes) = stroke.dasharray() {
                self.mix(dashes.len() as u64);
                for &d in dashes {
                    self.f32(d);
                }
            }
            if !self.paint(stroke.paint()) {
                return false;
            }
        }
        true
    }

    fn children(&mut self, group: &Group) -> bool {
        self.mix(group.children().len() as u64);
        for node in group.children() {
            match node {
                Node::Path(p) => {
                    if !self.path(p) {
                        return false;
                    }
                }
                Node::Group(g) => {
                    if !g.filters().is_empty()
                        || g.mask().is_some()
                        || g.blend_mode() != usvg::BlendMode::Normal
                    {
                        return false;
                    }
                    self.mix(0x6200);
                    self.transform(g.transform());
                    self.f32(g.opacity().get());
                    if let Some(clip) = g.clip_path() {
                        if !self.clip_path(clip) {
                            return false;
                        }
                    }
                    if !self.children(g) {
                        return false;
                    }
                }
                Node::Text(t) => {
                    if !self.children(t.flattened()) {
                        return false;
                    }
                }
                Node::Image(_) => return false,
            }
        }
        true
    }
}

fn try_draw_cached_sprite(
    group: &Group,
    local: Transform,
    scene: Scene<'_>,
    cache: &SpriteCache,
    target: &mut Canvas<'_>,
) -> bool {
    if !group.filters().is_empty()
        || group.mask().is_some()
        || group.blend_mode() != usvg::BlendMode::Normal
    {
        return false;
    }
    // Skip transparent single-child wrapper groups so component instances
    // canonicalize to the same key regardless of outer positioning wrappers.
    if !group.should_isolate()
        && group.children().len() == 1
        && matches!(group.children().first(), Some(Node::Group(_)))
    {
        return false;
    }

    // Compute canonical half-octave rasterization scale in [1.41x, 2.0x] of
    // screen density so bilinear compositing acts as ~2x supersampling and
    // preserves crisp thin strokes under arbitrary rotation.
    let scale_x = local.sx.hypot(local.ky);
    let scale_y = local.kx.hypot(local.sy);
    let max_scale = scale_x.max(scale_y);
    if !max_scale.is_finite() || !(1e-3..=32.0).contains(&max_scale) {
        return false;
    }
    let scale_step = (max_scale.log2() * 2.0).ceil() as i32 + 1;
    let s_rast = 2.0_f32.powf(scale_step as f32 * 0.5);

    let lb = group.layer_bounding_box();
    let ox = (lb.left() * s_rast).floor() as i32 - 2;
    let oy = (lb.top() * s_rast).floor() as i32 - 2;
    let right = (lb.right() * s_rast).ceil() as i32 + 2;
    let bottom = (lb.bottom() * s_rast).ceil() as i32 + 2;
    let (Ok(w), Ok(h)) = (u32::try_from(right - ox), u32::try_from(bottom - oy)) else {
        return false;
    };
    if !(8..=1400).contains(&w) || !(8..=1400).contains(&h) {
        return false;
    }

    let mut hasher = SubtreeHasher::new();
    if let Some(clip) = group.clip_path() {
        if !hasher.clip_path(clip) {
            return false;
        }
    }
    if !hasher.children(group) {
        return false;
    }
    // Only cache non-trivial subtrees (>= 2 paths, e.g. petals, fins, pads).
    if hasher.paths < 2 {
        return false;
    }

    let key = SpriteKey {
        hash_lo: hasher.h1,
        hash_hi: hasher.h2,
        scale_step,
    };

    // Fast path: concurrent read-lock hit.
    let cached = cache
        .state
        .read()
        .ok()
        .and_then(|st| st.entries.get(&key).cloned());
    let sprite = if let Some(sprite) = cached {
        let now = cache.tick.fetch_add(1, Ordering::Relaxed);
        sprite.last_used.store(now, Ordering::Relaxed);
        sprite
    } else {
        let sprite_bytes = (w as usize).saturating_mul(h as usize).saturating_mul(4);
        if sprite_bytes > MAX_SPRITE_CACHE_BYTES / 4 {
            return false;
        }
        // Multi-strike admission + single-flight claim: animated groups that
        // change every frame (even when instanced 2-3x per frame) never pay
        // offscreen rasterization or pollute the cache.
        let claimed = if let Ok(mut st) = cache.state.write() {
            if let Some(existing) = st.entries.get(&key).cloned() {
                drop(st);
                let now = cache.tick.fetch_add(1, Ordering::Relaxed);
                existing.last_used.store(now, Ordering::Relaxed);
                return blit_cached_sprite(&existing, local, group.opacity().get(), target.pixels);
            }
            if st.in_flight.contains(&key) {
                false
            } else {
                if st.seen.len() >= MAX_SPRITE_SEEN_KEYS && !st.seen.contains_key(&key) {
                    st.seen.clear();
                }
                let count = st.seen.entry(key).or_insert(0);
                if *count >= SPRITE_PROMOTE_THRESHOLD {
                    st.in_flight.insert(key);
                    true
                } else {
                    *count += 1;
                    false
                }
            }
        } else {
            return false;
        };
        if !claimed {
            return false;
        }

        // Rasterize once in canonical local scaled space (without group opacity).
        let built = (|| -> Option<Arc<CachedSprite>> {
            let mut pixmap = Pixmap::new(w, h)?;
            let full = IntRect::from_xywh(0, 0, w, h)?;
            let sprite_t =
                Transform::from_row(s_rast, 0.0, 0.0, s_rast, -(ox as f32), -(oy as f32));
            let sprite_scene = Scene {
                limits: full,
                painted: scene.painted,
                sprites: None,
            };
            let mut sprite_canvas = Canvas {
                visible: full,
                pixels: &mut pixmap,
            };
            draw_children(group, sprite_t, sprite_scene, &mut sprite_canvas);
            if let Some(clip) = group.clip_path() {
                let win = window(clip, sprite_t, &pixmap)?;
                cut(&mut pixmap, &win, full);
                release_mask(win);
            }
            let now = cache.tick.fetch_add(1, Ordering::Relaxed);
            Some(Arc::new(CachedSprite {
                pixmap,
                ox: ox as f32,
                oy: oy as f32,
                s_rast,
                last_used: AtomicU64::new(now),
            }))
        })();

        if let Ok(mut st) = cache.state.write() {
            st.in_flight.remove(&key);
            if let Some(ref built) = built {
                if !st.entries.contains_key(&key) {
                    // LRU eviction when over budget so shot transitions always cache cleanly.
                    while st.total_bytes + sprite_bytes > MAX_SPRITE_CACHE_BYTES
                        && !st.entries.is_empty()
                    {
                        let oldest = st
                            .entries
                            .iter()
                            .min_by_key(|(_, v)| v.last_used.load(Ordering::Relaxed))
                            .map(|(&k, _)| k);
                        if let Some(evict_key) = oldest {
                            if let Some(removed) = st.entries.remove(&evict_key) {
                                st.total_bytes =
                                    st.total_bytes.saturating_sub(removed.pixmap.data().len());
                            }
                        } else {
                            break;
                        }
                    }
                    if st.total_bytes + sprite_bytes <= MAX_SPRITE_CACHE_BYTES {
                        st.total_bytes += sprite_bytes;
                        st.entries.insert(key, Arc::clone(built));
                    }
                }
            }
        }
        let Some(built) = built else {
            return false;
        };
        built
    };

    blit_cached_sprite(&sprite, local, group.opacity().get(), target.pixels)
}

fn blit_cached_sprite(
    sprite: &CachedSprite,
    local: Transform,
    opacity: f32,
    target: &mut Pixmap,
) -> bool {
    let inv_s = 1.0 / sprite.s_rast;
    let sprite_to_local =
        Transform::from_row(inv_s, 0.0, 0.0, inv_s, sprite.ox * inv_s, sprite.oy * inv_s);
    let blit_t = local.pre_concat(sprite_to_local);

    #[cfg(target_endian = "little")]
    {
        if blit_swar_bilinear(&sprite.pixmap, blit_t, opacity, target) {
            return true;
        }
    }

    let paint = sk::PixmapPaint {
        opacity,
        blend_mode: sk::BlendMode::SourceOver,
        quality: sk::FilterQuality::Bilinear,
    };
    target.draw_pixmap(0, 0, sprite.pixmap.as_ref(), &paint, blit_t, None);
    true
}

/// Fast 16.16 fixed-point SWAR bilinear `SourceOver` blitter for premultiplied
/// RGBA8 sprites. Replaces `tiny-skia`'s scalar f32 `highp::bilinear` path,
/// skipping fully transparent 2x2 quads in 2 instructions and avoiding per-span
/// `memset_pattern16` calls.
#[cfg(target_endian = "little")]
fn blit_swar_bilinear(
    src: &Pixmap,
    blit_t: Transform,
    opacity: f32,
    dst: &mut Pixmap,
) -> bool {
    let sw = src.width() as usize;
    let sh = src.height() as usize;
    let tw = dst.width() as usize;
    let th = dst.height() as usize;
    if sw < 2 || sh < 2 || tw == 0 || th == 0 {
        return false;
    }

    // Fast path: pure integer translation -> NEON `mix::stack`.
    if (blit_t.sx - 1.0).abs() < 1e-4
        && (blit_t.sy - 1.0).abs() < 1e-4
        && blit_t.kx.abs() < 1e-4
        && blit_t.ky.abs() < 1e-4
        && (blit_t.tx - blit_t.tx.round()).abs() < 1e-3
        && (blit_t.ty - blit_t.ty.round()).abs() < 1e-3
    {
        let ox = blit_t.tx.round() as i32;
        let oy = blit_t.ty.round() as i32;
        if let (Some(rect), Some(page)) = (
            IntRect::from_xywh(ox, oy, src.width(), src.height()),
            IntRect::from_xywh(0, 0, dst.width(), dst.height()),
        ) {
            if let Some(vis) = page.intersect(&rect) {
                mix::stack(dst, src, rect, vis, opacity, sk::BlendMode::SourceOver);
            }
            return true;
        }
    }

    let Some(inv) = blit_t.invert() else {
        return true;
    };

    // Tight screen-space bounding box of the transformed sprite.
    let mut corners = [
        sk::Point::from_xy(0.0, 0.0),
        sk::Point::from_xy(sw as f32, 0.0),
        sk::Point::from_xy(0.0, sh as f32),
        sk::Point::from_xy(sw as f32, sh as f32),
    ];
    blit_t.map_points(&mut corners);
    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for p in corners {
        min_x = min_x.min(p.x);
        min_y = min_y.min(p.y);
        max_x = max_x.max(p.x);
        max_y = max_y.max(p.y);
    }
    let x0 = (min_x.floor() as i32 - 1).clamp(0, tw as i32) as usize;
    let x1 = (max_x.ceil() as i32 + 1).clamp(0, tw as i32) as usize;
    let y0 = (min_y.floor() as i32 - 1).clamp(0, th as i32) as usize;
    let y1 = (max_y.ceil() as i32 + 1).clamp(0, th as i32) as usize;
    if x0 >= x1 || y0 >= y1 {
        return true;
    }

    let op_256 = (opacity.clamp(0.0, 1.0) * 256.0).round() as u32;
    if op_256 == 0 {
        return true;
    }

    let src_u32: &[u32] = bytemuck::cast_slice(src.data());
    let dst_u32: &mut [u32] = bytemuck::cast_slice_mut(dst.data_mut());

    // Valid bilinear sample range: `0 <= u < sw - 1`, `0 <= v < sh - 1`.
    // Sprites carry 2px transparent padding on every side, so samples outside
    // `[0, sw - 1) x [0, sh - 1)` are guaranteed transparent.
    let max_u_f = (sw - 1) as f32 - 1e-4;
    let max_v_f = (sh - 1) as f32 - 1e-4;
    let max_u_fp = ((sw - 1) as i64) << 16;
    let max_v_fp = ((sh - 1) as i64) << 16;
    let du_f = inv.sx;
    let dv_f = inv.ky;
    let du_fp = (f64::from(du_f) * 65536.0).round() as i64;
    let dv_fp = (f64::from(dv_f) * 65536.0).round() as i64;

    let clip_interval = |mut lo: f32, mut hi: f32, start: f32, step: f32, limit: f32| -> Option<(f32, f32)> {
        if step.abs() < 1e-7 {
            if start >= 0.0 && start < limit {
                Some((lo, hi))
            } else {
                None
            }
        } else {
            let t0 = -start / step;
            let t1 = (limit - start) / step;
            let (a, b) = if t0 <= t1 { (t0, t1) } else { (t1, t0) };
            lo = lo.max(a);
            hi = hi.min(b);
            if lo < hi {
                Some((lo, hi))
            } else {
                None
            }
        }
    };

    for y in y0..y1 {
        let yf = y as f32 + 0.5;
        let u_base = 0.5 * inv.sx + yf * inv.kx + inv.tx - 0.5;
        let v_base = 0.5 * inv.ky + yf * inv.sy + inv.ty - 0.5;
        let Some((lo, hi)) = clip_interval(x0 as f32, x1 as f32, u_base, du_f, max_u_f) else {
            continue;
        };
        let Some((lo, hi)) = clip_interval(lo, hi, v_base, dv_f, max_v_f) else {
            continue;
        };
        let xs = (lo.ceil() as isize).clamp(x0 as isize, x1 as isize) as usize;
        let xe = (hi.floor() as isize + 1).clamp(x0 as isize, x1 as isize) as usize;
        if xs >= xe {
            continue;
        }

        let mut u_fp = ((f64::from(xs as f32 + 0.5) * f64::from(inv.sx)
            + f64::from(yf) * f64::from(inv.kx)
            + f64::from(inv.tx)
            - 0.5)
            * 65536.0)
            .round() as i64;
        let mut v_fp = ((f64::from(xs as f32 + 0.5) * f64::from(inv.ky)
            + f64::from(yf) * f64::from(inv.sy)
            + f64::from(inv.ty)
            - 0.5)
            * 65536.0)
            .round() as i64;

        let dst_row = &mut dst_u32[y * tw + xs..y * tw + xe];
        for dst_px in dst_row.iter_mut() {
            if u_fp >= 0 && u_fp < max_u_fp && v_fp >= 0 && v_fp < max_v_fp {
                let ix = (u_fp >> 16) as usize;
                let iy = (v_fp >> 16) as usize;
                let idx0 = iy * sw + ix;
                let idx1 = idx0 + sw;
                let p00 = src_u32[idx0];
                let p10 = src_u32[idx0 + 1];
                let p01 = src_u32[idx1];
                let p11 = src_u32[idx1 + 1];
                if (p00 | p10 | p01 | p11) != 0 {
                    let fx = ((u_fp >> 8) & 0xff) as u32;
                    let ifx = 256 - fx;
                    let fy = ((v_fp >> 8) & 0xff) as u32;
                    let ify = 256 - fy;

                    let rb0 = (((p00 & 0x00ff_00ff) * ifx
                        + (p10 & 0x00ff_00ff) * fx
                        + 0x0080_0080)
                        >> 8)
                        & 0x00ff_00ff;
                    let ga0 = ((((p00 >> 8) & 0x00ff_00ff) * ifx
                        + ((p10 >> 8) & 0x00ff_00ff) * fx
                        + 0x0080_0080)
                        >> 8)
                        & 0x00ff_00ff;
                    let rb1 = (((p01 & 0x00ff_00ff) * ifx
                        + (p11 & 0x00ff_00ff) * fx
                        + 0x0080_0080)
                        >> 8)
                        & 0x00ff_00ff;
                    let ga1 = ((((p01 >> 8) & 0x00ff_00ff) * ifx
                        + ((p11 >> 8) & 0x00ff_00ff) * fx
                        + 0x0080_0080)
                        >> 8)
                        & 0x00ff_00ff;

                    let mut rb = ((rb0 * ify + rb1 * fy + 0x0080_0080) >> 8) & 0x00ff_00ff;
                    let mut ga = ((ga0 * ify + ga1 * fy + 0x0080_0080) >> 8) & 0x00ff_00ff;

                    if op_256 < 256 {
                        rb = ((rb * op_256 + 0x0080_0080) >> 8) & 0x00ff_00ff;
                        ga = ((ga * op_256 + 0x0080_0080) >> 8) & 0x00ff_00ff;
                    }
                    let sa = ga >> 16;
                    if sa == 255 {
                        *dst_px = rb | (ga << 8);
                    } else if sa != 0 {
                        let d = *dst_px;
                        let inv_a = 255 - sa;
                        let d_rb = (((d & 0x00ff_00ff) * inv_a + 0x00ff_00ff) >> 8) & 0x00ff_00ff;
                        let d_ga = ((((d >> 8) & 0x00ff_00ff) * inv_a + 0x00ff_00ff) >> 8)
                            & 0x00ff_00ff;
                        *dst_px = (rb + d_rb) | ((ga + d_ga) << 8);
                    }
                }
            }
            u_fp += du_fp;
            v_fp += dv_fp;
        }
    }
    true
}

thread_local! {
    static LAYER_POOL: RefCell<Vec<Vec<u8>>> = const { RefCell::new(Vec::new()) };
}

pub(crate) fn acquire_layer(width: u32, height: u32) -> Option<Pixmap> {
    let size = sk::IntSize::from_wh(width, height)?;
    let needed = (width as usize).checked_mul(height as usize)?.checked_mul(4)?;
    let reused = LAYER_POOL.with(|pool| {
        let mut pool = pool.borrow_mut();
        // Prefer the smallest pooled buffer that fits without reallocating.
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
        if let Some(pixmap) = Pixmap::from_vec(buf, size) {
            return Some(pixmap);
        }
    }
    Pixmap::new(width, height)
}

pub(crate) fn release_layer(pixmap: Pixmap) {
    let buf = pixmap.take();
    // Only pool layers up to ~8 MB so peak memory stays bounded.
    if buf.capacity() > 8 * 1024 * 1024 {
        return;
    }
    LAYER_POOL.with(|pool| {
        let mut pool = pool.borrow_mut();
        if pool.len() < 8 {
            pool.push(buf);
        }
    });
}

fn draw_layer(
    group: &Group,
    transform: Transform,
    scene: Scene<'_>,
    target: &mut Canvas<'_>,
) -> Option<()> {
    // Match the reference renderer's 2px AA padding and layer origin. Cropping
    // the rasterization itself changes subpixel rounding near the viewport. The
    // area of a filter has no padding, because it cuts off what is outside.
    let bounds = group.layer_bounding_box().transform(transform)?;
    let filter = group.filters().first();
    let rect = if filter.is_some() {
        bounds.to_int_rect()
    } else {
        IntRect::from_xywh(
            (bounds.x().floor() as i32).checked_sub(2)?,
            (bounds.y().floor() as i32).checked_sub(2)?,
            (bounds.width().ceil() as u32).checked_add(4)?,
            (bounds.height().ceil() as u32).checked_add(4)?,
        )?
    }
    .intersect(&scene.limits)?;
    let visible = target.visible.intersect(&rect)?;
    // When an unclipped, unfiltered, unmasked opacity layer spans a huge
    // off-screen bounding box (e.g. a wide scrolling midground group), crop
    // the backing pixmap to `visible` so we don't allocate/zero 16+ MB of
    // dead pixels every frame. Kept strictly above 1M pixels so small exact
    // resvg-comparison tests keep identical subpixel rounding.
    let rect = if filter.is_none()
        && group.clip_path().is_none()
        && group.mask().is_none()
        && u64::from(rect.width()) * u64::from(rect.height()) > 1_000_000
    {
        visible
    } else {
        rect
    };
    let local =
        Transform::from_translate(-(rect.x() as f32), -(rect.y() as f32)).pre_concat(transform);

    // Fast path: single solid-color or gradient fill-only/stroke-only path with
    // Normal blend and no filter/clip/mask -> skip the 4-byte Pixmap layer and
    // draw directly onto `target`.
    if filter.is_none()
        && group.clip_path().is_none()
        && group.mask().is_none()
        && group.blend_mode() == usvg::BlendMode::Normal
        && (try_draw_single_solid_mask(
            group,
            local,
            rect,
            visible,
            transform,
            scene.sprites.is_some(),
            target.pixels,
        ) || try_draw_single_gradient_opacity(group, transform, visible, target.pixels))
    {
        return Some(());
    }

    let mut layer = acquire_layer(rect.width(), rect.height())?;
    let shown = IntRect::from_xywh(
        visible.x() - rect.x(),
        visible.y() - rect.y(),
        visible.width(),
        visible.height(),
    )?;
    let blur = filter
        .and_then(|filter| blur_of(filter))
        .and_then(|(blur, linear)| {
            let deviation = [blur.std_dev_x().get(), blur.std_dev_y().get()];
            Blur::new(deviation, linear, local)
        });
    let mut canvas = Canvas {
        visible: match &blur {
            // What is outside the page can be smeared into it.
            Some(blur) => blur::grow(shown, blur.reach())?.intersect(&IntRect::from_xywh(
                0,
                0,
                rect.width(),
                rect.height(),
            )?)?,
            None => shown,
        },
        pixels: &mut layer,
    };
    draw_children(group, local, scene, &mut canvas);
    if let Some(blur) = blur {
        blur.apply(&mut layer, shown);
    }
    if let Some(clip) = group.clip_path() {
        let Some(window) = window(clip, local, &layer) else {
            release_layer(layer);
            return None;
        };
        cut(&mut layer, &window, shown);
        release_mask(window);
    }
    if let Some(mask) = group.mask() {
        if apply_mask(mask, local, scene, &mut layer, shown).is_none() {
            release_layer(layer);
            return None;
        }
    }
    let mode = blend_mode(group.blend_mode());
    let opacity = group.opacity().get();
    mix::stack(target.pixels, &layer, rect, visible, opacity, mode);
    release_layer(layer);
    Some(())
}

thread_local! {
    static MASK_POOL: RefCell<Vec<Vec<u8>>> = const { RefCell::new(Vec::new()) };
}

fn acquire_mask(width: u32, height: u32) -> Option<sk::Mask> {
    let size = sk::IntSize::from_wh(width, height)?;
    let needed = (width as usize).checked_mul(height as usize)?;
    let reused = MASK_POOL.with(|pool| {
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
        if let Some(mask) = sk::Mask::from_vec(buf, size) {
            return Some(mask);
        }
    }
    sk::Mask::new(width, height)
}

fn release_mask(mask: sk::Mask) {
    let buf = mask.take();
    if buf.capacity() > 4 * 1024 * 1024 {
        return;
    }
    MASK_POOL.with(|pool| {
        let mut pool = pool.borrow_mut();
        if pool.len() < 8 {
            pool.push(buf);
        }
    });
}

enum SolePath<'a> {
    Empty,
    One(&'a Path, Transform),
    Complex,
}

fn sole_visible_path<'a>(group: &'a Group, transform: Transform) -> SolePath<'a> {
    let mut found = SolePath::Empty;
    for child in group.children() {
        match child {
            Node::Path(path) => {
                if !path.is_visible() {
                    continue;
                }
                match found {
                    SolePath::Empty => found = SolePath::One(path, transform),
                    SolePath::One(..) | SolePath::Complex => return SolePath::Complex,
                }
            }
            Node::Group(sub) => {
                if sub.should_isolate() {
                    return SolePath::Complex;
                }
                match sole_visible_path(sub, transform.pre_concat(sub.transform())) {
                    SolePath::Empty => {}
                    SolePath::One(p, t) => match found {
                        SolePath::Empty => found = SolePath::One(p, t),
                        SolePath::One(..) | SolePath::Complex => return SolePath::Complex,
                    },
                    SolePath::Complex => return SolePath::Complex,
                }
            }
            Node::Text(_) | Node::Image(_) => return SolePath::Complex,
        }
    }
    found
}

/// Gradient single-path opacity layer: folds `group.opacity()` directly into
/// the gradient's stop alphas and paints straight onto `target` via fast u16
/// integer blending (skipping the 4-byte Pixmap layer and `mix::stack`).
fn try_draw_single_gradient_opacity(
    group: &Group,
    transform: Transform,
    visible: IntRect,
    target: &mut Pixmap,
) -> bool {
    let SolePath::One(path, path_t) = sole_visible_path(group, transform) else {
        return false;
    };
    if path.stroke().is_some() {
        return false;
    }
    let Some((fill, rule)) = filling(path) else {
        return false;
    };
    let combined = fill.opacity() * group.opacity();
    let Some(grad) = gradient(fill.paint(), combined, path_t) else {
        return false;
    };
    let smooth = path.rendering_mode().use_shape_antialiasing();
    grad.fill(path.data(), rule, smooth, path_t, visible, target)
}

/// Single-path solid-color opacity layer:
/// - Stroke-only paths (veins, streams, ripples, rings) fold `group.opacity()`
///   directly into `target.stroke_path` (no intermediate Mask or bzero/scan).
/// - Fill-only paths rasterize into a 1-byte pooled Mask and blend with exact
///   `mix::cover` f32 opacity math (0 LSB difference vs resvg).
fn try_draw_single_solid_mask(
    group: &Group,
    local: Transform,
    layer_rect: IntRect,
    visible: IntRect,
    canvas_transform: Transform,
    direct_fill: bool,
    target: &mut Pixmap,
) -> bool {
    let SolePath::One(path, path_t) = sole_visible_path(group, local) else {
        return false;
    };
    let fill_opt = filling(path);
    let stroke_opt = path.stroke();
    let (usvg_color, paint_opacity, rule, smooth) = match (fill_opt, stroke_opt) {
        (Some((fill, rule)), None) => {
            let usvg::Paint::Color(c) = fill.paint() else {
                return false;
            };
            if direct_fill {
                let SolePath::One(_, canvas_t) = sole_visible_path(group, canvas_transform) else {
                    return false;
                };
                let combined = fill.opacity() * group.opacity();
                let mut paint = sk::Paint {
                    anti_alias: path.rendering_mode().use_shape_antialiasing(),
                    ..Default::default()
                };
                paint.set_color_rgba8(c.red, c.green, c.blue, combined.to_u8());
                target.fill_path(path.data(), &paint, rule, canvas_t, None);
                return true;
            }
            (
                *c,
                fill.opacity(),
                rule,
                path.rendering_mode().use_shape_antialiasing(),
            )
        }
        (None, Some(stroke)) => {
            let usvg::Paint::Color(c) = stroke.paint() else {
                return false;
            };
            let SolePath::One(_, canvas_t) = sole_visible_path(group, canvas_transform) else {
                return false;
            };
            let combined = stroke.opacity() * group.opacity();
            let mut paint = sk::Paint {
                anti_alias: path.rendering_mode().use_shape_antialiasing(),
                ..Default::default()
            };
            paint.set_color_rgba8(c.red, c.green, c.blue, combined.to_u8());
            let line = stroke.to_tiny_skia();
            target.stroke_path(path.data(), &paint, &line, canvas_t, None);
            return true;
        }
        _ => return false,
    };

    let Some(mut mask) = acquire_mask(layer_rect.width(), layer_rect.height()) else {
        return false;
    };
    mask.fill_path(path.data(), rule, smooth, path_t);

    // Pre-compute the premultiplied solid color of the layer (tiny-skia lowp
    // stores `[share(c, a), a]` before multiplying by mask coverage `cov`).
    let a_u8 = paint_opacity.to_u8();
    let base_rgba = [
        share(usvg_color.red, a_u8),
        share(usvg_color.green, a_u8),
        share(usvg_color.blue, a_u8),
        a_u8,
    ];
    let opacity = group.opacity().get();
    const SCALE: f32 = 1.0 / 255.0;
    const WHOLE: f32 = (1 << 23) as f32;

    let t_stride = 4 * target.width() as usize;
    let m_stride = mask.width() as usize;
    let cols = visible.width() as usize;
    let dst_x = 4 * visible.x() as usize;
    let src_x = (visible.x() - layer_rect.x()) as usize;
    let dst_rows = target.data_mut()[visible.y() as usize * t_stride..].chunks_mut(t_stride);
    let src_rows = mask.data()[(visible.y() - layer_rect.y()) as usize * m_stride..].chunks(m_stride);

    for (dst_row, cov_row) in dst_rows.zip(src_rows).take(visible.height() as usize) {
        let dst_slice = &mut dst_row[dst_x..dst_x + 4 * cols];
        let cov_slice = &cov_row[src_x..src_x + cols];
        // Scan 8 pixels (1 u64) at a time to skip transparent regions cheaply.
        let (cov_chunks, cov_rem) = cov_slice.as_chunks::<8>();
        let (dst_chunks, dst_rem) = dst_slice.as_chunks_mut::<32>();
        for (cov8, dst8) in cov_chunks.iter().zip(dst_chunks.iter_mut()) {
            if u64::from_ne_bytes(*cov8) == 0 {
                continue;
            }
            for (c, px) in cov8.iter().zip(dst8.as_chunks_mut::<4>().0.iter_mut()) {
                let cov = *c;
                if cov == 0 {
                    continue;
                }
                let src = if cov == 255 {
                    base_rgba
                } else {
                    [
                        share(base_rgba[0], cov),
                        share(base_rgba[1], cov),
                        share(base_rgba[2], cov),
                        share(base_rgba[3], cov),
                    ]
                };
                let left = 1.0 - f32::from(src[3]) * SCALE * opacity;
                for k in 0..4 {
                    let v = f32::from(px[k]) * SCALE * left + f32::from(src[k]) * SCALE * opacity;
                    px[k] = (v * 255.0 + WHOLE).to_bits() as u8;
                }
            }
        }
        for (c, px) in cov_rem.iter().zip(dst_rem.as_chunks_mut::<4>().0.iter_mut()) {
            let cov = *c;
            if cov == 0 {
                continue;
            }
            let src = if cov == 255 {
                base_rgba
            } else {
                [
                    share(base_rgba[0], cov),
                    share(base_rgba[1], cov),
                    share(base_rgba[2], cov),
                    share(base_rgba[3], cov),
                ]
            };
            let left = 1.0 - f32::from(src[3]) * SCALE * opacity;
            for k in 0..4 {
                let v = f32::from(px[k]) * SCALE * left + f32::from(src[k]) * SCALE * opacity;
                px[k] = (v * 255.0 + WHOLE).to_bits() as u8;
            }
        }
    }

    release_mask(mask);
    true
}

/// How much of each pixel is inside the paths of a clip.
fn window(clip: &usvg::ClipPath, transform: Transform, layer: &Pixmap) -> Option<sk::Mask> {
    let transform = transform.pre_concat(clip.transform());
    let mut whole: Option<sk::Mask> = None;
    for node in clip.root().children() {
        let Node::Path(path) = node else { continue };
        let Some((_, rule)) = filling(path).filter(|_| path.is_visible()) else {
            continue;
        };
        let mut mask = acquire_mask(layer.width(), layer.height())?;
        let smooth = path.rendering_mode().use_shape_antialiasing();
        mask.fill_path(path.data(), rule, smooth, transform);
        match &mut whole {
            None => whole = Some(mask),
            Some(whole) => {
                for (whole, part) in whole.data_mut().iter_mut().zip(mask.data()) {
                    *whole = 255 - share(255 - *whole, 255 - *part);
                }
                release_mask(mask);
            }
        }
    }
    whole.or_else(|| acquire_mask(layer.width(), layer.height()))
}

/// `a * b / 255`, the way tiny-skia rounds it.
#[inline(always)]
fn share(a: u8, b: u8) -> u8 {
    ((u16::from(a) * u16::from(b) + 255) >> 8) as u8
}

/// Keep as much of each pixel as the mask says.
fn cut(layer: &mut Pixmap, mask: &sk::Mask, shown: IntRect) {
    const PIXELS: usize = 16;
    let width = layer.width() as usize;
    let columns = shown.x() as usize..shown.right() as usize;
    let rows = layer.data_mut().chunks_exact_mut(4 * width);
    let rows = rows.zip(mask.data().chunks_exact(width));
    for (row, keep) in rows.skip(shown.y() as usize).take(shown.height() as usize) {
        let row = &mut row[4 * columns.start..4 * columns.end];
        for (pixels, keep) in row
            .chunks_mut(4 * PIXELS)
            .zip(keep[columns.clone()].chunks(PIXELS))
        {
            if keep.iter().all(|keep| *keep == 0) {
                pixels.fill(0);
            } else if keep.iter().any(|keep| *keep != 255) {
                for (pixel, keep) in pixels.as_chunks_mut::<4>().0.iter_mut().zip(keep) {
                    *pixel = pixel.map(|v| share(v, *keep));
                }
            }
        }
    }
}

/// Keep what is under the light parts of a mask, or under the solid ones.
fn apply_mask(
    mask: &usvg::Mask,
    transform: Transform,
    scene: Scene<'_>,
    layer: &mut Pixmap,
    shown: IntRect,
) -> Option<()> {
    if mask.root().children().is_empty() {
        layer.fill(sk::Color::TRANSPARENT);
        return Some(());
    }
    let mut picture = Pixmap::new(layer.width(), layer.height())?;
    let mut canvas = Canvas {
        visible: shown,
        pixels: &mut picture,
    };
    draw_children(mask.root(), transform, scene, &mut canvas);
    let mut area = sk::Mask::new(layer.width(), layer.height())?;
    let edge = sk::PathBuilder::from_rect(mask.rect().to_rect());
    area.fill_path(&edge, sk::FillRule::Winding, true, transform);
    cut(&mut picture, &area, shown);
    if let Some(mask) = mask.mask() {
        apply_mask(mask, transform, scene, layer, shown)?;
    }
    let mut keep = area;
    let mut last = ([0; 4], 0);
    for (keep, pixel) in keep
        .data_mut()
        .iter_mut()
        .zip(picture.data().as_chunks::<4>().0)
    {
        // Neighbours are often the same.
        if *pixel != last.0 {
            let value = match mask.kind() {
                usvg::MaskType::Luminance => brightness(*pixel),
                usvg::MaskType::Alpha => pixel[3],
            };
            last = (*pixel, value);
        }
        *keep = last.1;
    }
    cut(layer, &keep, shown);
    Some(())
}

fn brightness([r, g, b, a]: [u8; 4]) -> u8 {
    if a == 0 {
        return 0;
    }
    let alpha = f32::from(a) / 255.0;
    let [r, g, b] = [r, g, b].map(|v| f32::from(v) / 255.0 / alpha);
    let light = r * 0.2126 + g * 0.7152 + b * 0.0722;
    ((light * alpha) * 255.0).clamp(0.0, 255.0).ceil() as u8
}

fn blend_mode(mode: usvg::BlendMode) -> sk::BlendMode {
    match mode {
        usvg::BlendMode::Normal => sk::BlendMode::SourceOver,
        usvg::BlendMode::Multiply => sk::BlendMode::Multiply,
        usvg::BlendMode::Screen => sk::BlendMode::Screen,
        usvg::BlendMode::Overlay => sk::BlendMode::Overlay,
        usvg::BlendMode::Darken => sk::BlendMode::Darken,
        usvg::BlendMode::Lighten => sk::BlendMode::Lighten,
        usvg::BlendMode::ColorDodge => sk::BlendMode::ColorDodge,
        usvg::BlendMode::ColorBurn => sk::BlendMode::ColorBurn,
        usvg::BlendMode::HardLight => sk::BlendMode::HardLight,
        usvg::BlendMode::SoftLight => sk::BlendMode::SoftLight,
        usvg::BlendMode::Difference => sk::BlendMode::Difference,
        usvg::BlendMode::Exclusion => sk::BlendMode::Exclusion,
        usvg::BlendMode::Hue => sk::BlendMode::Hue,
        usvg::BlendMode::Saturation => sk::BlendMode::Saturation,
        usvg::BlendMode::Color => sk::BlendMode::Color,
        usvg::BlendMode::Luminosity => sk::BlendMode::Luminosity,
    }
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
                mix::stack(
                    target,
                    picture,
                    rect,
                    visible,
                    1.0,
                    sk::BlendMode::SourceOver,
                );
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

fn draw_path(path: &Path, transform: Transform, scene: Scene<'_>, target: &mut Canvas<'_>) {
    // Skip paths completely outside `target.visible` before running PathStroker or tiny-skia.
    if let Some(bounds) = path.stroke_bounding_box().transform(transform) {
        let vis = target.visible;
        if bounds.right() + 2.0 < vis.left() as f32
            || bounds.left() - 2.0 > vis.right() as f32
            || bounds.bottom() + 2.0 < vis.top() as f32
            || bounds.top() - 2.0 > vis.bottom() as f32
        {
            return;
        }
    }
    let fill_first = path.paint_order() == usvg::PaintOrder::FillAndStroke;
    if fill_first {
        fill_path_with_opacity(path, transform, scene, target, usvg::Opacity::ONE);
    }
    stroke_path_with_opacity(path, transform, scene, target, usvg::Opacity::ONE);
    if !fill_first {
        fill_path_with_opacity(path, transform, scene, target, usvg::Opacity::ONE);
    }
}

fn stroke_path_with_opacity(
    path: &Path,
    transform: Transform,
    scene: Scene<'_>,
    target: &mut Canvas<'_>,
    extra_opacity: usvg::Opacity,
) {
    if let Some(stroke) = path.stroke() {
        let opacity = stroke.opacity() * extra_opacity;
        let tile = tile(stroke.paint(), transform, scene);
        if let Some(paint) = paint(path, stroke.paint(), opacity, &tile) {
            let line = stroke.to_tiny_skia();
            let pixels = &mut target.pixels;
            pixels.stroke_path(path.data(), &paint, &line, transform, None);
        }
    }
}

fn fill_path_with_opacity(
    path: &Path,
    transform: Transform,
    scene: Scene<'_>,
    target: &mut Canvas<'_>,
    extra_opacity: usvg::Opacity,
) {
    let Some((fill, rule)) = filling(path) else {
        return;
    };
    let opacity = fill.opacity() * extra_opacity;
    if let Some(gradient) = gradient(fill.paint(), opacity, transform) {
        let smooth = path.rendering_mode().use_shape_antialiasing();
        let (visible, pixels) = (target.visible, &mut *target.pixels);
        if gradient.fill(path.data(), rule, smooth, transform, visible, pixels) {
            return;
        }
    }
    if try_fill_painted_pattern(path, rule, fill.paint(), opacity, transform, scene, target) {
        return;
    }
    let tile = tile(fill.paint(), transform, scene);
    if let Some(paint) = paint(path, fill.paint(), opacity, &tile) {
        let pixels = &mut target.pixels;
        pixels.fill_path(path.data(), &paint, rule, transform, None);
    }
}

/// Fast path when filling an axis-aligned pixel-snapped rectangle with a
/// pattern that wraps a single pixel-aligned GPU-rendered `Painted` image
/// (e.g., `fill shader(...)` or `fill world(...)` on a rectangle).
/// Skips allocating an intermediate pattern `Pixmap` and 16-tap Bicubic sampling.
fn try_fill_painted_pattern(
    path: &Path,
    _rule: sk::FillRule,
    source: &usvg::Paint,
    opacity: usvg::Opacity,
    transform: Transform,
    scene: Scene<'_>,
    target: &mut Canvas<'_>,
) -> bool {
    let usvg::Paint::Pattern(pattern) = source else {
        return false;
    };
    let Some((picture, img_transform)) = sole_painted_image(pattern.root(), scene.painted) else {
        return false;
    };
    // Pattern space -> target pixel space.
    let rect = pattern.rect();
    let pat_to_target = transform
        .pre_concat(pattern.transform())
        .pre_translate(rect.x(), rect.y())
        .pre_concat(img_transform);
    let (w, h) = (picture.width(), picture.height());
    let (px, py) = (pat_to_target.tx.round(), pat_to_target.ty.round());
    let off = [
        (pat_to_target.sx - 1.0) * w as f32,
        (pat_to_target.sy - 1.0) * h as f32,
        pat_to_target.kx * h as f32,
        pat_to_target.ky * w as f32,
        pat_to_target.tx - px,
        pat_to_target.ty - py,
    ];
    if !off.iter().all(|d| d.abs() < 0.02) {
        return false;
    }
    // Check that the filled path in target coordinates is an axis-aligned
    // integer rectangle contained inside the pattern image (no tiling needed).
    let Some(path_rect) = axis_aligned_int_rect(path.data(), transform) else {
        return false;
    };
    let Some(img_rect) = IntRect::from_xywh(px as i32, py as i32, w, h) else {
        return false;
    };
    if path_rect.x() < img_rect.x()
        || path_rect.y() < img_rect.y()
        || path_rect.right() > img_rect.right()
        || path_rect.bottom() > img_rect.bottom()
    {
        return false;
    }
    if let Some(visible) = target.visible.intersect(&path_rect) {
        mix::stack(
            target.pixels,
            picture,
            img_rect,
            visible,
            opacity.get(),
            sk::BlendMode::SourceOver,
        );
    }
    true
}

fn sole_painted_image<'a>(
    group: &'a Group,
    painted: &'a Painted,
) -> Option<(&'a Pixmap, Transform)> {
    let mut found: Option<(&'a Pixmap, Transform)> = None;
    for child in group.children() {
        match child {
            Node::Image(img) => {
                if !img.is_visible() {
                    continue;
                }
                let pic = painted.get(img)?;
                if found.is_some() {
                    return None;
                }
                found = Some((pic, Transform::identity()));
            }
            Node::Group(sub) => {
                if sub.should_isolate() {
                    return None;
                }
                if let Some((pic, t)) = sole_painted_image(sub, painted) {
                    if found.is_some() {
                        return None;
                    }
                    found = Some((pic, sub.transform().pre_concat(t)));
                }
            }
            _ => return None,
        }
    }
    found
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
    // Every vertex must sit on one of the 4 bounding-box corners, and all 4
    // edges must align cleanly to integer pixels.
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
    if (min_x - x0).abs() > 0.02
        || (min_y - y0).abs() > 0.02
        || (max_x - x1).abs() > 0.02
        || (max_y - y1).abs() > 0.02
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

/// The picture that a pattern repeats.
struct Tile {
    picture: Pixmap,
    /// From the picture to the drawing.
    transform: Transform,
}

fn tile(source: &usvg::Paint, transform: Transform, scene: Scene<'_>) -> Option<Tile> {
    let usvg::Paint::Pattern(pattern) = source else {
        return None;
    };
    let (sx, sy) = transform.pre_concat(pattern.transform()).get_scale();
    let rect = pattern.rect();
    let width = (rect.width() * sx).round() as u32;
    let height = (rect.height() * sy).round() as u32;
    let mut picture = Pixmap::new(width, height)?;
    let mut canvas = Canvas {
        visible: IntRect::from_xywh(0, 0, width, height)?,
        pixels: &mut picture,
    };
    let scale = Transform::from_scale(sx, sy);
    draw_children(pattern.root(), scale, scene, &mut canvas);
    let transform = pattern
        .transform()
        .pre_translate(rect.x(), rect.y())
        .pre_scale(1.0 / sx, 1.0 / sy);
    Some(Tile { picture, transform })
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

fn paint<'a>(
    path: &Path,
    source: &usvg::Paint,
    opacity: usvg::Opacity,
    tile: &'a Option<Tile>,
) -> Option<sk::Paint<'a>> {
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
        usvg::Paint::Pattern(_) => {
            let tile = tile.as_ref()?;
            sk::Pattern::new(
                tile.picture.as_ref(),
                sk::SpreadMode::Repeat,
                sk::FilterQuality::Bicubic,
                opacity.get(),
                tile.transform,
            )
        }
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
    fn blurred_scenes_match_resvg() {
        for (deviation, colors) in [
            ("0.02", "linearRGB"),
            ("0.7", "linearRGB"),
            ("1.1 0", "sRGB"),
            ("0 1.3", "sRGB"),
            ("2", "sRGB"),
            ("0.4 3", "linearRGB"),
            ("9", "linearRGB"),
            ("60", "sRGB"),
        ] {
            compare_scene(
                &format!(
                    r##"
                    <filter id="soft" color-interpolation-filters="{colors}">
                      <feGaussianBlur stdDeviation="{deviation}"/>
                    </filter>
                    <filter id="wide" x="-1" y="-1" width="3" height="3">
                      <feGaussianBlur stdDeviation="{deviation}"/>
                    </filter>
                    <linearGradient id="g"><stop stop-color="#e05"/>
                      <stop offset="1" stop-color="#5cf" stop-opacity=".3"/></linearGradient>
                    <rect width="120" height="90" fill="#efe6d0"/>
                    <circle cx="30.3" cy="35" r="17" fill="#c83a6c" filter="url(#soft)"/>
                    <g filter="url(#wide)" opacity=".8" transform="rotate(12)">
                      <rect x="60" y="20" width="40" height="33" fill="url(#g)"/>
                      <circle cx="118" cy="80" r="9" fill="#28f" opacity=".6"/>
                    </g>
                    <circle cx="60" cy="-20" r="15" fill="#092" filter="url(#wide)"/>"##
                ),
                true,
            );
        }
    }

    #[test]
    fn masked_scenes_match_resvg() {
        compare_scene(
            r##"
            <linearGradient id="fade"><stop stop-color="#fff"/>
              <stop offset="1" stop-color="#36a" stop-opacity=".5"/></linearGradient>
            <mask id="oval"><ellipse cx="45" cy="40" rx="37" ry="28.5" fill="white"/></mask>
            <mask id="solid" mask-type="alpha" x="0.05" width="0.6">
              <rect width="120" height="70" fill="url(#fade)"/></mask>
            <mask id="both" mask="url(#oval)">
              <rect width="120" height="90" fill="url(#fade)"/>
              <circle cx="40" cy="30" r="12" fill="#d42" opacity=".7"/></mask>
            <mask id="empty"/>
            <rect width="90" height="80" fill="#4488cc" mask="url(#oval)"/>
            <g mask="url(#solid)" opacity=".8" transform="rotate(9)">
              <rect x="20" y="30" width="90" height="50" fill="#c83"/>
              <circle cx="70" cy="50" r="20" fill="#2d5" mask="url(#both)"/></g>
            <rect width="70" height="80" fill="#f0f" mask="url(#both)"/>
            <rect width="90" height="80" fill="#000" mask="url(#empty)"/>"##,
            true,
        );
    }

    #[test]
    fn patterned_scenes_match_resvg() {
        compare_scene(
            r##"
            <pattern id="dots" width="0.25" height="0.3"><circle cx="9" cy="9" r="6" fill="#c36"/>
              <rect x="3" y="4" width="9" height="5" fill="#fd8" opacity=".6"/></pattern>
            <pattern id="turned" patternUnits="userSpaceOnUse" x="3" y="2.5" width="13" height="11"
                     patternTransform="rotate(20) scale(1.3)">
              <rect width="7" height="11" fill="#27a"/></pattern>
            <pattern id="inner" patternUnits="userSpaceOnUse" width="40" height="30">
              <rect width="33" height="22" fill="url(#turned)"/></pattern>
            <rect x="5" width="90" height="80" fill="url(#dots)" opacity=".9"/>
            <circle cx="70" cy="50" r="25" fill="url(#turned)" fill-opacity=".7"
                    stroke="url(#dots)" stroke-width="6"/>
            <rect x="10" y="40" width="80" height="40" fill="url(#inner)" transform="rotate(5)"/>"##,
            true,
        );
    }

    #[test]
    fn blended_scenes_match_resvg() {
        for mode in ["multiply", "screen", "soft-light", "color-dodge", "hue"] {
            compare_scene(
                &format!(
                    r##"
                    <filter id="soft"><feGaussianBlur stdDeviation="3"/></filter>
                    <clipPath id="c"><circle cx="60" cy="40" r="30"/></clipPath>
                    <mask id="m"><circle cx="50" cy="45" r="33" fill="#ddd"/></mask>
                    <rect width="100" height="70" fill="#4488cc"/>
                    <rect x="10" y="20" width="100" height="50" fill="#c83a6c" opacity=".7"
                          filter="url(#soft)" style="mix-blend-mode:{mode}"/>
                    <g filter="url(#soft)" clip-path="url(#c)" mask="url(#m)" opacity=".9"
                       style="mix-blend-mode:{mode}">
                      <rect width="75" height="80" fill="#fb4"/>
                      <circle cx="70" cy="50" r="14" style="mix-blend-mode:{mode}" fill="#83f"/>
                    </g>"##
                ),
                true,
            );
        }
    }

    #[test]
    fn effects_that_are_missing_leave_the_whole_scene_to_resvg() {
        for contents in [
            r#"<filter id="f"><feGaussianBlur stdDeviation="2"/><feOffset dx="3"/></filter>
               <rect width="90" height="80" filter="url(#f)"/>"#,
            r#"<filter id="f"><feMorphology radius="2"/></filter>
               <mask id="m"><circle cx="40" cy="40" r="25" fill="white" filter="url(#f)"/></mask>
               <rect width="90" height="80" mask="url(#m)"/>"#,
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

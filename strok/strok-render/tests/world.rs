//! Worlds drawn on a real graphics card.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use image::RgbaImage;
use strok_core::animate::{evaluate_source_at, TimeContext};
use strok_core::dsl_parse::parse_file;
use strok_core::resolve::resolve_scene;
use strok_core::scene::Scene;
use strok_render::{render_svg_string, world, RenderOptions};

fn draw(source: &str, quality: f64) -> RgbaImage {
    paint(
        &parse_file(source).unwrap_or_else(|e| panic!("{e}")),
        quality,
    )
}

fn paint(scene: &Scene, quality: f64) -> RgbaImage {
    let (w, h) = (scene.document_size.w, scene.document_size.h);
    let options = RenderOptions {
        world_samples: Some(quality),
        ..RenderOptions::default()
    };
    let svg = resolve_scene(scene);
    let png = render_svg_string(&svg, w as u32, h as u32, w, h, &options).unwrap();
    image::load_from_memory(&png).unwrap().to_rgba8()
}

/// Some build machines cannot draw worlds. Say so, so a skipped test never
/// looks like a checked one.
fn available() -> bool {
    let found = world::available();
    if !found {
        eprintln!("SKIPPED: this machine cannot draw worlds");
    }
    found
}

fn near(a: [u8; 4], b: [u8; 4], slack: u8) -> bool {
    a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= slack)
}

const PAGE: &str = "documentsize 320x180
shape paper template=rectangle
  fill #f4ecd8
shape spot template=ellipse
  fill #3366cc
shape word template=text
  content \"Strok\"
  font-size 48
  font-family Helvetica
  fill #cc3322
component page
  place paper shape=paper at=0,0 size=320x180
  place spot shape=spot at=200,40 size=80x80
  place word shape=word at=30,60
";

#[test]
fn a_page_in_a_world_looks_just_like_the_flat_drawing() {
    if !available() {
        return;
    }
    let flat = draw(&format!("{PAGE}instance whole from=page at=0,0\n"), 1.0);
    let solid = draw(
        &format!(
            "{PAGE}world room
  light golden-hour
  floor oak
  place page shape=page at=2,0.4,-1 rotation=40
  place ball solid=sphere at=2,0,-2 size=0.4
  camera flat fit=page
"
        ),
        0.25,
    );
    // Edges fall between pixels in different ways, and nothing else differs.
    let off = flat
        .pixels()
        .zip(solid.pixels())
        .filter(|(a, b)| !near(a.0, b.0, 2))
        .count();
    let share = off as f64 / f64::from(320 * 180);
    assert!(share < 0.03, "{:.1}% of the pixels differ", share * 100.0);
    let far = flat
        .pixels()
        .zip(solid.pixels())
        .filter(|(a, b)| !near(a.0, b.0, 60))
        .count();
    assert!(far < 20, "{far} pixels are far off");
}

#[test]
fn the_same_world_always_gives_the_same_picture() {
    if !available() {
        return;
    }
    let source = |x: f64| {
        format!(
            "documentsize 160x90
world room
  floor oak
  repeat i 5
    place box solid=box at=$i*0.3-0.6,0,0 size=0.2
      material paint fill=#cc2222
  place far solid=sphere at={x},0,-1 size=0.5
  camera c from=0,0.6,2 look=0,0.1,0
"
        )
    };
    let first = draw(&source(0.0), 0.05);
    let red = |p: &RgbaImage| {
        p.pixels()
            .filter(|p| u16::from(p.0[0]) > u16::from(p.0[2]) * 2)
            .count()
    };
    assert!(red(&first) > 200, "the boxes are missing");
    // Draw something else in between, so that nothing is left from before.
    draw(&source(0.3), 0.05);
    assert!(first == draw(&source(0.0), 0.05), "the picture changed");
}

#[test]
fn a_solid_can_stand_on_a_flat_page_and_leave_only_its_shadow() {
    if !available() {
        return;
    }
    let picture = draw(
        "documentsize 160x90
world room
  light noon
  floor shadow
  place ball solid=sphere size=0.4
    material paint fill=#22aa44
  camera c from=0,0.8,3 look=0,0.2,0
",
        0.2,
    );
    assert_eq!(picture.get_pixel(2, 2).0[3], 0, "the corner is not empty");
    let ball = picture.get_pixel(80, 45).0;
    assert!(ball[3] == 255 && ball[1] > ball[0], "{ball:?}");
    let shaded = picture
        .pixels()
        .filter(|p| p.0[3] > 40 && p.0[3] < 250 && p.0[0] < 20)
        .count();
    assert!(shaded > 30, "there is no shadow");
}

#[test]
fn a_shadow_on_the_page_has_no_straight_edge() {
    if !available() {
        return;
    }
    let picture = draw(
        "documentsize 160x90
world room at=40,10 size=80x70
  floor shadow
  place ball solid=sphere size=0.8
",
        0.2,
    );
    let shade = |x, y| picture.get_pixel(x, y).0[3];
    let border = (41..119).flat_map(|x| [(x, 10), (x, 79)]);
    let border = border.chain((11..79).flat_map(|y| [(40, y), (119, y)]));
    let most = border.map(|(x, y)| shade(x, y)).max();
    assert!(most < Some(4), "the shadow is cut off at {most:?}");
    assert!((40..120).any(|x| (10..80).any(|y| (20..250).contains(&shade(x, y)))));
}

#[test]
fn the_page_shows_through_glass_that_stands_on_it() {
    if !available() {
        return;
    }
    let picture = draw(
        "documentsize 160x90
shape paper template=rectangle
  fill #ff0000
place paper shape=paper at=0,0 size=160x90
world room
  floor shadow
  place ball solid=sphere size=0.8
    material glass
",
        0.2,
    );
    let red = |y: u32| picture.get_pixel(80, y).0;
    for y in [35, 45, 55] {
        let [r, g, b, _] = red(y);
        assert!(r > 150 && g < 110 && b < 110, "{:?} at {y}", red(y));
    }
}

/// The crate in `strok-core/tests/models`, seen from straight ahead.
fn crate_with(attributes: &str) -> RgbaImage {
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/../strok-core/tests/models");
    draw(
        &format!(
            "documentsize 200x200
solid box template=model src=\"{folder}/crate.glb\"{attributes}
world room
  light overcast
  backdrop none
  place box solid=box at=0,0,0
  camera front orbit=0,0 look=box
"
        ),
        0.1,
    )
}

#[test]
fn a_model_brings_its_own_pictures() {
    if !available() {
        return;
    }
    let drawn = crate_with("");
    let [r, _, b, a] = drawn.get_pixel(60, 100).0;
    assert!(a == 255 && r > 2 * b, "the left half is red, not {r} {b}");
    let [r, _, b, a] = drawn.get_pixel(140, 100).0;
    assert!(a == 255 && b > 2 * r, "the right half is blue, not {r} {b}");
    assert_eq!(drawn.get_pixel(100, 10).0[3], 0);

    let painted = crate_with(" fill=#20a020");
    for x in [60, 140] {
        let [r, g, b, _] = painted.get_pixel(x, 100).0;
        assert!(g > r && g > b, "all of it is green, not {r} {g} {b}");
    }
}

#[test]
fn a_clip_moves_what_is_drawn() {
    if !available() {
        return;
    }
    let tipped = crate_with(" clip=Tip moment=1");
    // Standing on its short side it is narrow, and red is below blue.
    assert_eq!(tipped.get_pixel(40, 100).0[3], 0);
    let [r, _, b, _] = tipped.get_pixel(100, 130).0;
    assert!(r > 2 * b, "red is at the bottom, not {r} {b}");
}

/// A place that is red to the left and blue to the right, with a gray floor.
fn photo() -> std::path::PathBuf {
    use std::sync::OnceLock;
    static PHOTO: OnceLock<std::path::PathBuf> = OnceLock::new();
    let path = PHOTO.get_or_init(|| {
        let path = std::env::temp_dir().join(format!("strok-{}.hdr", std::process::id()));
        let place = image::Rgb32FImage::from_fn(64, 32, |x, y| {
            image::Rgb(match (y < 16, x < 32) {
                (true, true) => [2.0, 0.4, 0.4],
                (true, false) => [0.4, 0.4, 2.0],
                (false, _) => [0.5, 0.5, 0.5],
            })
        });
        place.save(&path).unwrap();
        path
    });
    path.clone()
}

fn in_the_photo(light: &str, things: &str) -> RgbaImage {
    let path = photo();
    draw(
        &format!(
            "documentsize 200x100
world room
  light \"{}\"{light}
  floor shadow
  backdrop sky
{things}
  camera front from=0,0.5,3 look=0,0.5,0 lens=24
",
            path.display()
        ),
        0.3,
    )
}

#[test]
fn a_photo_is_the_light_and_the_backdrop() {
    if !available() {
        return;
    }
    let side = |drawn: &RgbaImage, x: u32| {
        let [r, _, b, _] = drawn.get_pixel(x, 20).0;
        i32::from(r) - i32::from(b)
    };
    let ahead = in_the_photo("", "");
    assert!(side(&ahead, 20) > 40, "red is on the left");
    assert!(side(&ahead, 180) < -40, "blue is on the right");
    let behind = in_the_photo(" heading=180", "");
    assert!(side(&behind, 20) < -40, "it has been turned around");
}

#[test]
fn the_photo_goes_on_as_the_floor_and_takes_shadows() {
    if !available() {
        return;
    }
    let empty = in_the_photo("", "");
    // The floor of the photo is even, and what is drawn is too.
    let floor = empty.get_pixel(100, 60).0;
    for (x, y) in [(100, 95), (10, 95), (190, 70)] {
        let here = empty.get_pixel(x, y).0;
        assert!(near(floor, here, 6), "{floor:?} against {here:?}");
    }
    let table = "  place table solid=box at=0,0.3,0.5 size=1.5x0.05x1.5 fill=#000000";
    let shaded = in_the_photo("", table);
    let under = shaded.get_pixel(100, 83).0;
    let far = shaded.get_pixel(8, 95).0;
    assert!(far[0] > 150 && under[0] < 140, "{under:?} against {far:?}");
}

#[test]
fn a_shadow_floor_keeps_the_exact_color_of_the_backdrop() {
    if !available() {
        return;
    }
    let drawn = draw(
        "documentsize 200x100
world room
  light softbox
  floor shadow
  backdrop #f2c14e
  place ball solid=sphere at=0,0,0 size=0.5
  camera front from=0,0.6,3 look=0,0.2,0
",
        0.3,
    );
    assert!(near(drawn.get_pixel(3, 3).0, [0xf2, 0xc1, 0x4e, 255], 1));
    assert!(near(drawn.get_pixel(3, 96).0, [0xf2, 0xc1, 0x4e, 255], 6));
    let shadow = (60..100)
        .map(|y| drawn.get_pixel(100, y).0[1])
        .min()
        .unwrap();
    assert!(shadow < 0xc1 - 30, "the ball has no shadow: {shadow}");
}

#[test]
fn a_page_that_stands_on_the_floor_is_seen_to_its_lower_edge() {
    if !available() {
        return;
    }
    let room = draw(
        &format!(
            "{PAGE}world room
  light window
  floor oak
  place page shape=page at=0,0,0
  place ball solid=sphere at=6,0,-6 size=0.4
  camera flat fit=page
"
        ),
        0.1,
    );
    for y in 176..180 {
        let found = room.get_pixel(160, y).0;
        assert!(
            near(found, [0xf4, 0xec, 0xd8, 255], 2),
            "row {y}: {found:?}"
        );
    }
}

#[test]
fn a_floor_goes_on_past_the_edges_of_the_picture() {
    if !available() {
        return;
    }
    // The camera stands high up and far away, and sees nothing but the floor.
    let look = |floor: &str| {
        let room = format!(
            "documentsize 320x180
world room
  light studio
  floor {floor}
  backdrop #ffffff
  place ball solid=sphere size=0.2
  camera main from=0,14,3 look=0,0,0 lens=24
"
        );
        draw(&room, 0.1)
    };
    let red = look("fill=#aa0000 roughness=1");
    for (x, y) in [(2, 2), (317, 2), (2, 177), (317, 177)] {
        let [r, g, _, _] = red.get_pixel(x, y).0;
        assert!(r > 15 && g < r / 3, "at {x},{y}: {:?}", red.get_pixel(x, y));
    }
}

/// How far apart two pictures are: the average over all pixels, and over small
/// blocks, where only blotches are left. In levels from 0 to 255.
fn apart(a: &RgbaImage, b: &RgbaImage) -> (f64, f64) {
    const BLOCK: u32 = 8;
    let columns = a.width() / BLOCK;
    let mut blocks = vec![[0.0; 3]; (columns * (a.height() / BLOCK)) as usize];
    let mut pixels = 0.0;
    for (x, y, p) in a.enumerate_pixels() {
        let q = b.get_pixel(x, y);
        for c in 0..3 {
            let off = f64::from(p[c]) - f64::from(q[c]);
            pixels += off.abs();
            if let Some(block) = blocks.get_mut((y / BLOCK * columns + x / BLOCK) as usize) {
                block[c] += off / f64::from(BLOCK * BLOCK);
            }
        }
    }
    let blotches: f64 = blocks.iter().flatten().map(|b| b.abs()).sum();
    let numbers = f64::from(a.width() * a.height() * 3);
    (pixels / numbers, blotches / (3 * blocks.len()) as f64)
}

/// Soft light, a shadow, a pattern, metal, glass, and a blurred background.
const STILL_LIFE: &str = "documentsize 320x192
world room
  light softbox
  floor oak
  place vase solid=cylinder at=-0.5,0,0 size=0.4
    material marble
  place ball solid=sphere at=0.05,0,0.2 size=0.4
    material gold
  place block solid=box at=0.55,0,0 size=0.35 rotation=25
    material glass
  camera main distance=2.6 orbit=15,14 aperture=2
";

#[test]
fn a_quick_draft_looks_almost_like_the_finished_picture() {
    if !available() {
        return;
    }
    // Eight samples for every pixel, where the finished picture has up to 256.
    let (pixels, blotches) = apart(&draw(STILL_LIFE, 1.0 / 32.0), &draw(STILL_LIFE, 1.0));
    assert!(pixels < 1.9, "pixels are off by {pixels:.2}");
    assert!(blotches < 0.77, "blotches are off by {blotches:.2}");
}

#[test]
fn a_glowing_sign_is_as_sharp_in_a_quick_draft_as_in_the_finished_picture() {
    if !available() {
        return;
    }
    let bars: String = (0..20)
        .map(|i| {
            format!(
                "  place bar-{i} shape=bar at={},20 size=5x140\n",
                i * 16 + 4
            )
        })
        .collect();
    let source = format!(
        "documentsize 320x180
shape sign template=rectangle
  fill #101418
shape bar template=rectangle
  fill #7fe3ff
component screen
  place back shape=sign at=0,0 size=320x180
{bars}world room
  light softbox strength=0.3
  floor concrete
  place sign shape=screen at=0,0,0 size=1.6
    material paint glow=2
  camera main distance=2.6 orbit=0,4
"
    );
    let (pixels, _) = apart(&draw(&source, 1.0 / 32.0), &draw(&source, 1.0));
    assert!(pixels < 1.0, "pixels are off by {pixels:.2}");
}

#[test]
fn a_hidden_thing_is_gone_with_its_shadow_and_its_picture() {
    if !available() {
        return;
    }
    let room = |things: &str| {
        draw(
            &format!(
                "documentsize 160x90
shape sign template=rectangle
  fill linear(top, bottom, #ff0000, #00ff00)
world room
  light noon
  floor plaster
{things}  camera c from=0,0.8,3 look=0,0.2,0
"
            ),
            0.1,
        )
    };
    let ball = "  place ball solid=sphere at=0.6,0,0 size=0.4 material=oak\n";
    let without = room(ball);
    let sign = "  place sign shape=sign at=-0.4,0,0.5 size=0.5";
    assert!(room(&format!("{sign}\n{ball}")) != without);
    assert!(room(&format!("{sign} visible=false\n{ball}")) == without);
    // With nothing left there is still a floor and a sky.
    let empty = room("  place sign shape=sign visible=false\n");
    assert!(empty.pixels().all(|p| p.0[3] == 255));
    let floor = empty.get_pixel(80, 80).0;
    assert!(floor[0] > 60, "{floor:?}");
}

#[test]
fn a_world_where_everything_is_hidden_is_an_empty_picture() {
    if !available() {
        return;
    }
    let empty = |light: &str, backdrop: &str| {
        let source = format!(
            "documentsize 80x45\nworld room\n  light {light}\n{backdrop}  \
             place ball solid=sphere size=0.4 visible=false\n"
        );
        draw(&source, 0.1)
    };
    for light in ["noon", "golden-hour", "overcast", "night", "dark", "studio"] {
        let clear = empty(light, "  backdrop none\n");
        assert!(clear.pixels().all(|p| p.0[3] == 0), "{light}");
        // Without a backdrop of its own, a room outdoors shows its sky.
        let usual = empty(light, "");
        let outdoors = !["dark", "studio"].contains(&light);
        let alpha = if outdoors { 255 } else { 0 };
        assert!(usual.pixels().all(|p| p.0[3] == alpha), "{light}");
    }
}

#[test]
fn a_thing_that_is_about_to_enter_an_empty_world_leaves_the_sky() {
    if !available() {
        return;
    }
    let source = "documentsize 80x45
world room
  light noon
  place ball solid=sphere size=0.4
timeline duration=2s
  0s..1s room.ball enter pop
";
    let at = |t: f64| {
        let time = TimeContext::at_seconds(t, 2.0, 30.0);
        let scene = evaluate_source_at(source, None, time, None).unwrap();
        paint(&scene, 0.1)
    };
    let (before, after) = (at(0.0), at(1.5));
    assert!(before.pixels().all(|p| p.0[3] == 255), "there is no sky");
    let sky = before.get_pixel(40, 22).0;
    let above = [before.get_pixel(2, 2).0, after.get_pixel(2, 2).0];
    assert!(near(above[0], above[1], 12), "{above:?} is not one sky");
    // The ball is in the middle, and nothing of it is there at first.
    assert!(near(sky, before.get_pixel(2, 22).0, 12), "{sky:?}");
    assert!(!near(sky, after.get_pixel(40, 22).0, 12), "{sky:?}");
}

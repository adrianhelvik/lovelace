//! Worlds drawn on a real graphics card.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use image::RgbaImage;
use strok_core::dsl_parse::parse_file;
use strok_core::resolve::resolve_scene;
use strok_render::{render_svg_string, world, RenderOptions};

fn draw(source: &str, quality: f64) -> RgbaImage {
    let scene = parse_file(source).unwrap_or_else(|e| panic!("{e}"));
    let (w, h) = (scene.document_size.w, scene.document_size.h);
    let options = RenderOptions {
        world_samples: Some(quality),
        ..RenderOptions::default()
    };
    let svg = resolve_scene(&scene);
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

//! Shaders painted on a real graphics device, and the standard library's
//! shaders checked without one.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use strok_core::dsl_parse::parse_file;
use strok_core::resolve::resolve_scene;
use strok_core::shader::ShaderPaint;
use strok_core::stdlib;
use strok_render::{render_svg_string, shader, RenderOptions};

/// Draw a 40x40 document and return its pixels.
fn draw(source: &str) -> image::RgbaImage {
    let svg = resolve_scene(&parse_file(source).unwrap());
    let png = render_svg_string(&svg, 40, 40, 40.0, 40.0, &RenderOptions::default()).unwrap();
    image::load_from_memory(&png).unwrap().to_rgba8()
}

/// Some build machines have no graphics device. Say so, so a skipped test
/// never looks like a checked one.
fn device() -> bool {
    let found = shader::available();
    if !found {
        eprintln!("SKIPPED: this machine has no graphics device");
    }
    found
}

fn near(got: image::Rgba<u8>, want: [u8; 4]) -> bool {
    got.0.iter().zip(want).all(|(a, b)| a.abs_diff(b) <= 3)
}

#[test]
fn every_standard_shader_is_valid() {
    let mut count = 0;
    for module in stdlib::modules() {
        for shader in &parse_file(module.source).unwrap().shaders {
            let paint = ShaderPaint {
                name: shader.name.clone(),
                args: Vec::new(),
            };
            let area = [0.0, 0.0, 64.0, 36.0];
            shader::check(&shader.job(&paint, 1.0, area, area))
                .unwrap_or_else(|e| panic!("std/{}: {e}", module.name));
            count += 1;
        }
    }
    assert!(count >= 12, "found only {count} shaders");
}

#[test]
fn a_shader_fills_its_shape_and_nothing_else() {
    if !device() {
        return;
    }
    let picture = draw(
        "documentsize 40x40
shader halves left=#ff0000
  if (uv.x < 0.5) { return vec4f(left, 1.0); }
  return vec4f(0.0, 0.0, 1.0, 1.0);
shape box template=rectangle
  fill shader(halves)
place box shape=box at=10,10 size=20x20
",
    );
    assert!(near(*picture.get_pixel(14, 20), [255, 0, 0, 255]));
    assert!(near(*picture.get_pixel(26, 20), [0, 0, 255, 255]));
    assert_eq!(picture.get_pixel(4, 20).0[3], 0);
}

#[test]
fn a_finish_shader_reads_the_picture_below_it() {
    if !device() {
        return;
    }
    let picture = draw(
        "documentsize 40x40
shader mirror
  return vec4f(frame(vec2f(1.0 - uv.x, uv.y)), 1.0);
shape back template=rectangle
  fill #000000
shape box template=rectangle
  fill #00ff00
place back shape=back at=0,0 size=40x40
place box shape=box at=0,0 size=10x40
finish
  shader(mirror)
",
    );
    assert!(near(*picture.get_pixel(35, 20), [0, 255, 0, 255]));
    assert!(near(*picture.get_pixel(5, 20), [0, 0, 0, 255]));
}

#[test]
fn screen_blending_adds_light() {
    let picture = draw(
        "documentsize 40x40
shape back template=rectangle
  fill #ff0000
shape light template=rectangle
  fill #00ff00
  blend screen
place back shape=back at=0,0 size=40x40
place light shape=light at=0,0 size=40x40
",
    );
    assert!(near(*picture.get_pixel(20, 20), [255, 255, 0, 255]));
}

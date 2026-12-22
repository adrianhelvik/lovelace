//! Motion blur, as a film frame shows it.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use lovelace::audition::Position;
use strok_motion::{render_film_frame_at, AnimateOptions};
use strok_render::decode_png;

/// A white bar that crosses the picture at 100 units per second.
fn film(finish: &str) -> String {
    format!(
        "documentsize 100x20
timeline duration=1s fps=10
shape back template=rectangle
  fill #000000
shape bar template=rectangle
  fill #ffffff
place back shape=back at=0,0 size=100x20
place bar shape=bar at=$t*100,0 size=4x20
{finish}"
    )
}

/// How many columns of the frame at half a second hold any light.
fn lit_columns(finish: &str) -> usize {
    let png = render_film_frame_at(
        &film(finish),
        None,
        Position::Seconds(0.5),
        &AnimateOptions::default(),
    )
    .unwrap();
    let picture = decode_png(&png).unwrap();
    let row = picture.height() / 2;
    let scale = picture.width() as usize / 100;
    let lit = (0..picture.width()).filter(|x| picture.get_pixel(*x, row).0[0] > 8);
    lit.count() / scale
}

#[test]
fn an_open_shutter_smears_a_moving_shape_over_the_distance_it_travels() {
    let sharp = lit_columns("");
    assert!((4..=5).contains(&sharp), "{sharp}");
    // Half a frame at 10 frames a second is 0.05 s, which is 5 units of travel.
    let smeared = lit_columns("finish\n  shutter 180 samples=16\n");
    assert!((8..=10).contains(&smeared), "{smeared}");
}

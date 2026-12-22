//! Draws a table with one of everything, to look at the world renderer.
//!
//! `cargo run --release -p strok-render --example world -- <light> <out.png>`

use strok_core::world::materials::named;
use strok_core::world::vector::{rotation, sub, unit};
use strok_core::world::*;
use strok_render::RenderContext;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let light = args.first().map_or("studio", String::as_str);
    let out = args.get(1).map_or("world.png", String::as_str);
    let samples = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(128);
    let (width, height) = (1280, 720);
    let sky = |sun, heading, haze, clouds| Light::Sky {
        sun,
        heading,
        haze,
        clouds,
        strength: 1.0,
    };
    let studio = |rig| Light::Studio { rig, strength: 1.0 };
    let (light, floor, backdrop) = match light {
        "golden" => (sky(7.0, -50.0, 0.4, 0.4), "planks", Backdrop::Sky),
        "noon" => (sky(52.0, 130.0, 0.2, 0.3), "concrete", Backdrop::Sky),
        "overcast" => (Light::Overcast { strength: 1.0 }, "concrete", Backdrop::Sky),
        "softbox" => (studio(Rig::Softbox), "marble", Backdrop::Color([0.3; 3])),
        "window" => (studio(Rig::Window), "oak", Backdrop::Color([0.3; 3])),
        "rim" => (studio(Rig::Rim), "lacquer", Backdrop::Color([0.02; 3])),
        _ => (studio(Rig::Studio), "plaster", Backdrop::Color([0.6; 3])),
    };
    let mut things = Vec::new();
    let mut put = |form: Form, material: &str, x: f64, z: f64, turn: f64| {
        things.push(Thing {
            name: material.into(),
            form,
            material: named(material).unwrap(),
            turn: rotation([0.0, turn, 0.0]),
            at: [x, 0.0, z],
        });
    };
    let ball = |s| Form::Sphere { size: [s; 3] };
    put(ball(0.5), "gold", -0.95, 0.0, 0.0);
    put(ball(0.5), "glass", -0.32, 0.25, 0.0);
    put(ball(0.5), "ceramic", 0.32, 0.0, 0.0);
    put(ball(0.5), "wax", 0.95, 0.1, 0.0);
    put(
        Form::Box {
            size: [0.4, 0.75, 0.4],
            bevel: 0.01,
        },
        "marble",
        -0.5,
        -0.65,
        25.0,
    );
    put(
        Form::Cylinder {
            size: [0.4, 0.6, 0.4],
            bevel: 0.01,
        },
        "walnut",
        0.45,
        -0.75,
        0.0,
    );
    put(
        Form::Torus {
            size: [0.5, 0.14, 0.5],
        },
        "copper",
        1.3,
        -0.6,
        0.0,
    );
    put(ball(0.22), "velvet", 0.05, 0.75, 0.0);
    put(ball(0.22), "chrome", 0.62, 0.62, 0.0);
    put(ball(0.22), "leather", -0.75, 0.68, 0.0);

    let eye = [0.35, 1.05, 3.6];
    let to = [0.05, 0.3, 0.0];
    let job = WorldJob {
        width: f64::from(width),
        height: f64::from(height),
        samples,
        bounces: 6,
        noise: 0,
        fades: false,
        lens: Lens {
            eye,
            forward: unit(sub(to, eye)),
            up: [0.0, 1.0, 0.0],
            half_width: 0.36,
            opening: 0.012,
            focus: 3.5,
            exposure: 0.0,
        },
        light,
        backdrop,
        floor: Some(Floor {
            height: 0.0,
            material: named(floor).unwrap(),
            shadow_only: false,
        }),
        things,
        middle: [0.0, 0.4, 0.0],
        reach: 1.2,
        room: 4.0,
        pictures: Vec::new(),
    };
    let context = RenderContext::new();
    for _ in 0..2 {
        let started = std::time::Instant::now();
        let rgba = context
            .render_world(&job, width, height, &Default::default())
            .unwrap();
        println!("{:.2} s", started.elapsed().as_secs_f64());
        image::save_buffer(out, &rgba, width, height, image::ColorType::Rgba8).unwrap();
    }
}

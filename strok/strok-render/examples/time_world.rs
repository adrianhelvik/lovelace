//! Times the worlds in .strok files: `time_world <seconds> <file>...`.
//!
//! Prints the fastest of the runs that fit in the given time, since other
//! programs use the graphics card too.

use std::time::{Duration, Instant};

use strok_core::{dsl_parse::parse_file, resolve::resolve_scene};
use strok_render::{RenderContext, RenderOptions};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let limit = Duration::from_secs_f64(args[1].parse().unwrap());
    let context = RenderContext::new();
    for file in &args[2..] {
        let mut scene = parse_file(&std::fs::read_to_string(file).unwrap()).unwrap();
        let (w, h) = (scene.document_size.w, scene.document_size.h);
        let mut fastest = |quality: f64, new: bool| {
            let options = RenderOptions {
                world_samples: Some(quality),
                ..RenderOptions::default()
            };
            let started = Instant::now();
            let mut best = f64::MAX;
            while best == f64::MAX || started.elapsed() < limit / 3 {
                // Another pattern of noise makes it another picture.
                scene.runtime.eval_moment += u32::from(new);
                let svg = resolve_scene(&scene);
                let started = Instant::now();
                context
                    .render_svg_to_rgba(&svg, 1280, 720, w, h, &options)
                    .unwrap();
                best = best.min(started.elapsed().as_secs_f64() * 1000.0);
            }
            best
        };
        let name = file.rsplit('/').next().unwrap_or(file);
        println!(
            "{name:<16} full {:5.0} ms, draft {:5.0} ms, unchanged {:4.0} ms",
            fastest(1.0, true),
            fastest(0.1, true),
            fastest(0.1, false),
        );
    }
}

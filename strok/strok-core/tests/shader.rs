//! The `shader`, `finish` and `blend` parts of the language: what they parse
//! to, what they are written back as, and what reaches the renderer.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::Path;

use strok_core::animate::TimeContext;
use strok_core::dsl_emit::emit_scene;
use strok_core::dsl_parse::{parse_file, parse_file_at, parse_file_with_path};
use strok_core::resolve::{apply_scheme, resolve_scene};
use strok_core::scene::Scene;
use strok_core::shader::{FinishJob, FinishStep, ShaderArg, ShaderJob, SHADER_HREF};

const SCENE: &str = r##"documentsize 100x50

shader sea calm=0.5 tint=#103050 samples=2
  fn wave(x: f32) -> f32 {
    return sin(x * 9.0 + time);
  }
  let h = wave(uv.x) * calm;
  return vec4f(tint + h, 1.0);

shape water template=rectangle
  fill shader(sea, calm=0.2)
  blend screen

place water shape=water at=10,20 size=80x30

finish
  shutter 180 samples=8
  bloom 0.5 threshold=0.8 radius=30
  grade exposure=0.2 contrast=1.1 saturation=0.9
  vignette 0.3
  grain 0.04 size=1.5
"##;

fn at(source: &str, t: f64) -> Scene {
    let time = TimeContext {
        t,
        ..TimeContext::default()
    };
    parse_file_at(source, time).unwrap()
}

/// Every shader paint in the finished SVG, in document order.
fn jobs(svg: &str) -> Vec<ShaderJob> {
    svg.split(SHADER_HREF)
        .skip(1)
        .map(|rest| {
            let hex = rest.split('"').next().unwrap();
            ShaderJob::from_href(&format!("{SHADER_HREF}{hex}")).unwrap()
        })
        .collect()
}

fn error(source: &str) -> String {
    parse_file(source)
        .and_then(|scene| apply_scheme(&scene, None))
        .unwrap_err()
        .to_string()
}

#[test]
fn a_document_survives_being_written_and_read_again() {
    let first = parse_file(SCENE).unwrap();
    let text = emit_scene(&first);
    let second = parse_file(&text).unwrap_or_else(|e| panic!("{e}\n{text}"));
    assert_eq!(first, second, "{text}");
    assert_eq!(text, emit_scene(&second));
}

#[test]
fn a_shader_receives_its_arguments_its_defaults_the_time_and_its_box() {
    let svg = resolve_scene(&at(SCENE, 1.5));
    let jobs = jobs(&svg);
    let [job] = &jobs[..] else {
        panic!("expected one shader in {svg}")
    };
    assert_eq!(job.name, "sea");
    assert_eq!(job.samples, 2);
    assert_eq!(job.time, 1.5);
    assert_eq!(job.shape, [10.0, 20.0, 80.0, 30.0]);
    assert_eq!(
        job.args,
        [
            ("calm".to_string(), ShaderArg::Number(0.2)),
            ("tint".to_string(), ShaderArg::Color("#103050".to_string())),
        ]
    );
}

#[test]
fn an_argument_can_move_with_time() {
    let source = SCENE.replace("calm=0.2", "calm=$t*2");
    let calm = |t: f64| jobs(&resolve_scene(&at(&source, t)))[0].args[0].clone();
    assert_eq!(calm(0.0).1, ShaderArg::Number(0.0));
    assert_eq!(calm(3.0).1, ShaderArg::Number(6.0));
}

#[test]
fn an_imported_shader_is_reached_through_its_module() {
    let source = r##"documentsize 100x50
use "std/nature" as nature
shape sky template=rectangle
  fill shader(nature.sky, clouds=0.9)
place sky shape=sky at=0,0 size=100x50
"##;
    let scene = parse_file_with_path(source, Path::new("film.strok")).unwrap();
    let jobs = jobs(&resolve_scene(&scene));
    assert_eq!(jobs[0].name, "nature.sky");
    assert!(jobs[0]
        .args
        .contains(&("clouds".to_string(), ShaderArg::Number(0.9))));

    // The module stays a `use` line when the document is written back.
    let text = emit_scene(&scene);
    assert!(text.contains("use \"std/nature\" as nature"), "{text}");
    assert!(!text.contains("shader nature.sky"), "{text}");
}

#[test]
fn the_finish_block_reaches_the_renderer_in_order() {
    let svg = resolve_scene(&parse_file(SCENE).unwrap());
    let job = FinishJob::from_svg(&svg).expect("the SVG carries the finish block");
    let order: Vec<&str> = job
        .steps
        .iter()
        .map(|step| match step {
            FinishStep::Bloom { .. } => "bloom",
            FinishStep::Grade { .. } => "grade",
            FinishStep::Vignette { .. } => "vignette",
            FinishStep::Grain { .. } => "grain",
            FinishStep::Shader(_) => "shader",
        })
        .collect();
    assert_eq!(order, ["bloom", "grade", "vignette", "grain"]);
}

#[test]
fn a_blend_mode_becomes_css() {
    let svg = resolve_scene(&parse_file(SCENE).unwrap());
    assert!(svg.contains("mix-blend-mode:screen"), "{svg}");
}

#[test]
fn mistakes_come_with_the_likely_fix() {
    let shader = error(&SCENE.replace("shader(sea", "shader(see"));
    assert!(shader.contains("did you mean `sea`"), "{shader}");
    let param = error(&SCENE.replace("calm=0.2", "clam=0.2"));
    assert!(param.contains("did you mean `calm`"), "{param}");
    let keyword = error(&SCENE.replace("sea calm=0.5", "sea from=0.5"));
    assert!(keyword.contains("'from'"), "{keyword}");
}

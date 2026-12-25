//! 3D models from files. `models/make.py` writes the file they use, and says
//! what is in it.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::{Path, PathBuf};

use strok_core::animate::{evaluate_source_at, TimeContext};
use strok_core::dsl_emit::emit_scene;
use strok_core::dsl_parse::parse_file_with_path;
use strok_core::resolve::validate_references;
use strok_core::scene::{Scene, SceneNode};
use strok_core::world::model::World;
use strok_core::world::object::load;
use strok_core::world::stage::stage;
use strok_core::world::{Form, Light, Thing, Vec3};

fn folder() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/models")
}

fn scene(solid: &str, place: &str, t: f64) -> Scene {
    let source = format!(
        "documentsize 400x200\nsolid box template=model src=\"crate.glb\"{solid}\n\
         world room\n  place box solid=box at=0,0,0{place}\n"
    );
    let time = TimeContext {
        t,
        ..TimeContext::default()
    };
    let path = folder().join("test.strok");
    evaluate_source_at(&source, Some(&path), time, None).unwrap()
}

fn world(scene: &Scene) -> &World {
    let found = scene.nodes.iter().find_map(|n| match n {
        SceneNode::World(world) => Some(world),
        _ => None,
    });
    found.expect("a world")
}

fn thing(solid: &str, place: &str, t: f64) -> Thing {
    let scene = scene(solid, place, t);
    let mut things = stage(&scene, world(&scene)).job.things;
    things.remove(0)
}

fn close(a: Vec3, b: Vec3) -> bool {
    a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-5)
}

#[test]
fn a_model_is_as_large_as_its_file_says() {
    let Form::Model { size, clip, .. } = thing("", "", 0.0).form else {
        panic!("a model");
    };
    assert!(close(size, [2.0, 1.0, 0.5]), "{size:?}");
    assert_eq!(clip, None);
}

#[test]
fn a_size_keeps_the_proportions_of_a_model() {
    let Form::Model { size, .. } = thing(" height=0.5", "", 0.0).form else {
        panic!("a model");
    };
    assert!(close(size, [1.0, 0.5, 0.25]), "{size:?}");
}

#[test]
fn a_model_keeps_its_own_materials_until_it_gets_another() {
    let finish = |solid: &str, place: &str| match thing(solid, place, 0.0).form {
        Form::Model { finish, .. } => finish,
        _ => panic!("a model"),
    };
    assert_eq!(finish("", ""), Some(vec![]));
    assert_eq!(finish(" roughness=0.1", "").unwrap().len(), 1);
    assert_eq!(finish(" material=gold", ""), None);
    assert_eq!(finish("", " material=gold"), None);
    assert_eq!(finish("", " fill=#ff0000"), None);
}

#[test]
fn a_clip_follows_the_clock_and_starts_over() {
    let clip = |solid: &str, t: f64| match thing(solid, "", t).form {
        Form::Model { clip, .. } => clip.unwrap(),
        _ => panic!("a model"),
    };
    assert_eq!(clip(" clip=Rise", 0.5), ("Rise".into(), 0.5));
    assert_eq!(clip(" clip=Rise", 4.5), ("Rise".into(), 0.5));
    assert_eq!(clip(" clip=\"Tip\" moment=$t/2", 0.5), ("Tip".into(), 0.25));
    // A moment stops at the end.
    assert_eq!(clip(" clip=Rise moment=$t", 9.0), ("Rise".into(), 2.0));
    assert_eq!(clip(" moment=1", 0.0), ("Rise".into(), 1.0));
}

#[test]
fn an_animation_moves_the_triangles() {
    let object = load(folder().join("crate.glb").to_str().unwrap()).unwrap();
    assert!(close(object.low, [4.0, 2.5, -1.25]), "{:?}", object.low);
    assert!(close(object.high, [6.0, 3.5, -0.75]), "{:?}", object.high);
    let top = |clip, seconds| {
        let parts = object.pose(Some(clip), seconds);
        let heights = parts[0].positions.iter().map(|p| p[1]);
        heights.fold(f64::NEG_INFINITY, f64::max)
    };
    assert!((top("Rise", 1.0) - 4.0).abs() < 1e-5);
    assert!((top("Rise", 9.0) - 4.5).abs() < 1e-5);
    // Half of a quarter turn, at a steady speed.
    let tipped = 3.0 + (1.0 + 0.5) / 2_f64.sqrt();
    assert!((top("Tip", 0.5) - tipped).abs() < 1e-5);
}

#[test]
fn missing_files_and_clips_are_told_about() {
    let error = |attributes: &str| {
        let source = format!(
            "documentsize 400x200\nsolid box template=model {attributes}\n\
             world room\n  place box solid=box at=0,0,0\n"
        );
        let scene = parse_file_with_path(&source, &folder().join("test.strok")).unwrap();
        validate_references(&scene).unwrap_err().to_string()
    };
    let missing = error("src=\"chair.glb\"");
    assert!(
        missing.contains("solid 'box': there is no file at"),
        "{missing}"
    );
    assert!(missing.contains("chair.glb"), "{missing}");
    let clip = error("src=\"crate.glb\" clip=Ries");
    assert!(
        clip.contains("has no clip 'Ries'. It has Rise, Tip"),
        "{clip}"
    );
    let broken = error("src=\"make.py\"");
    assert!(broken.contains("is not a working glTF file"), "{broken}");
}

#[test]
fn an_imported_model_is_found_from_the_file_that_mentions_it() {
    let root = std::env::temp_dir().join(format!("strok-models-{}", std::process::id()));
    let props = root.join("props");
    std::fs::create_dir_all(&props).unwrap();
    std::fs::copy(folder().join("crate.glb"), props.join("crate.glb")).unwrap();
    let module = "solid box template=model src=\"crate.glb\"\n";
    std::fs::write(props.join("props.strok"), module).unwrap();
    let film = "documentsize 400x200\nuse \"props/props.strok\" as props\n\
                world room\n  place box solid=props.box at=0,0,0\n";
    let scene = parse_file_with_path(film, &root.join("film.strok")).unwrap();
    let checked = validate_references(&scene);
    std::fs::remove_dir_all(&root).unwrap();
    checked.unwrap();
}

#[test]
fn a_model_survives_being_written_out() {
    let text = emit_scene(&scene(" clip=Rise moment=1 roughness=0.2", "", 0.0));
    let line = "solid box template=model src=\"crate.glb\" clip=\"Rise\" moment=1 roughness=0.2";
    assert!(text.contains(line), "{text}");
}

#[test]
fn a_photo_can_be_the_light() {
    let film = |light: &str| {
        let source = format!("documentsize 400x200\nworld room\n  light {light}\n");
        parse_file_with_path(&source, &folder().join("test.strok"))
    };
    let scene = film("\"crate.glb\" heading=90 eye=2").unwrap();
    validate_references(&scene).unwrap();
    match stage(&scene, world(&scene)).job.light {
        Light::Photo {
            path, heading, eye, ..
        } => {
            assert!(path.ends_with("tests/models/crate.glb"), "{path}");
            assert_eq!((heading, eye), (90.0, 2.0));
        }
        other => panic!("{other:?}"),
    }
    assert!(emit_scene(&scene).contains("light \"crate.glb\" heading=90 eye=2"));

    let missing = validate_references(&film("\"room.hdr\"").unwrap());
    let missing = missing.unwrap_err().to_string();
    assert!(
        missing.contains("the light in 'room': there is no file at"),
        "{missing}"
    );
    // A photo has the sun it was taken with.
    assert!(film("\"room.hdr\" sun=40").is_err());
    assert!(film("noon eye=2").is_err());
}

#[test]
fn the_extremes_of_a_model_come_from_its_triangles() {
    use strok_core::world::survey::{survey, Extent};
    let place = |solid: &str, place: &str, t| -> Extent {
        survey(&scene(solid, place, t)).things.remove(0).world
    };
    let rest = place("", "", 0.0);
    assert!(close(rest.min, [-1.0, 0.0, -0.25]), "{:?}", rest.min);
    assert!(close(rest.max, [1.0, 1.0, 0.25]), "{:?}", rest.max);
    assert!(close(rest.extremes.max_y, [0.0, 1.0, 0.0]));

    // An animation carries it out of the box that it stands in at rest.
    let risen = place(" clip=Rise", " scale=2", 1.0);
    assert!(close(risen.center, [0.0, 1.0, 0.0]), "{:?}", risen.center);
    assert!(close(risen.min, [-2.0, 1.0, -0.5]), "{:?}", risen.min);
    assert!(close(risen.max, [2.0, 3.0, 0.5]), "{:?}", risen.max);

    // Half of a quarter turn puts a corner on top.
    let tipped = place(" clip=Tip moment=0.5", "", 0.0);
    let reach = (1.0 + 0.5) / 2_f64.sqrt();
    assert!(
        close(tipped.max, [reach, 0.5 + reach, 0.25]),
        "{:?}",
        tipped.max
    );
    let top = tipped.extremes.max_y;
    assert!((top[0].abs() - 0.5 / 2_f64.sqrt()).abs() < 1e-5, "{top:?}");

    // The same turn from the document gives the same corners.
    let turned = place("", " rotation=0,0,45", 0.0);
    assert!(close(turned.min, [-reach, 0.0, -0.25]), "{:?}", turned.min);
    assert!(
        close(turned.max, [reach, 2.0 * reach, 0.25]),
        "{:?}",
        turned.max
    );
}

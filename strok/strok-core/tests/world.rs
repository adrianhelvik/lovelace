//! `solid`, `material` and `world`: what they mean, and what they say when
//! something is wrong.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use strok_core::animate::{evaluate_source_at, TimeContext};
use strok_core::dsl_emit::emit_scene;
use strok_core::dsl_parse::{parse_file, parse_file_with_path};
use strok_core::resolve::{element_bboxes, validate_references};
use strok_core::scene::{Scene, SceneNode};
use strok_core::world::model::World;
use strok_core::world::stage::{stage, Stage};
use strok_core::world::{Backdrop, Form, Light, Rig, Texture};

const CARDS: &str = "documentsize 400x200
shape red template=rectangle
  fill #ff0000
shape profile template=path
  addpoint a at=0,100
  addpoint b at=50,100
  addpoint c at=50,0
  addpoint d at=0,0
  close
  fill #00ff00
component page
  place back shape=red at=0,0 size=400x200
";

fn scene(body: &str) -> Scene {
    let source = format!("{CARDS}{body}");
    parse_file(&source).unwrap_or_else(|e| panic!("{e}\n{source}"))
}

fn world(scene: &Scene) -> &World {
    let found = scene.nodes.iter().find_map(|n| match n {
        SceneNode::World(world) => Some(world),
        _ => None,
    });
    found.expect("a world")
}

fn staged(body: &str) -> Stage {
    let scene = scene(body);
    validate_references(&scene).unwrap();
    stage(&scene, world(&scene))
}

fn at(body: &str, t: f64) -> Stage {
    let source = format!("{CARDS}{body}");
    let time = TimeContext {
        t,
        ..TimeContext::default()
    };
    let scene = evaluate_source_at(&source, None, time, None).unwrap();
    stage(&scene, world(&scene))
}

#[track_caller]
fn error(body: &str) -> String {
    let source = format!("{CARDS}{body}");
    let result = evaluate_source_at(&source, None, TimeContext::default(), None)
        .and_then(|s| validate_references(&s));
    result.expect_err("this is wrong").to_string()
}

fn near(a: &[f64], b: &[f64]) {
    let same = a.len() == b.len() && a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-6);
    assert!(same, "{a:?} is not {b:?}");
}

#[track_caller]
fn mentions(message: &str, parts: &[&str]) {
    for part in parts {
        assert!(message.contains(part), "no '{part}' in: {message}");
    }
}

#[test]
fn everything_survives_being_written_out_and_read_again() {
    let source = format!(
        "{CARDS}
solid letters template=extrude shape=red depth=0.1 bevel=0.01
  material gold roughness=0.3
solid vase template=lathe shape=profile size=autox0.5
  material marble
solid toy template=model src=\"toy.glb\" size=0.4
solid crate template=box size=0.2x0.3x0.4 material=oak
material rust from=iron fill=#a04020 roughness=0.8 texture=concrete bump=0.4
material stripes from=paint
  fill linear(top, bottom, #ff0000, #0000ff)
world room at=10,20 size=300x150 opacity=0.5 blend=screen samples=64 exposure=0.5
  light golden-hour sun=12 heading=-40 haze=0.4 clouds=0.2 strength=1.5
  backdrop #334455
  floor oak roughness=0.6 height=-0.1
  place mug solid=vase at=0,0,0 rotation=30
  place ball solid=sphere at=0,0,0 on=mug size=0.1
    material rust
  place float solid=crate center=1,2,3 rotation=10,20,30 scale=2
  place page shape=page at=0,0.6,-1 size=1.6x0.9
  camera flat fit=page
  camera wide from=2,1.4,3 look=mug lens=35 aperture=2.8 focus=ball roll=3 exposure=-0.5
  camera round orbit=30,15 distance=3 look=0,0.5,0
timeline duration=4s
  0s..4s room.camera flat -> wide ease=in-out
  0s..2s room.mug at 0,0,0 -> 0,1,0
  0s..2s room.mug rotation 0 -> 360
  1s..2s room.ball glow 0 -> 3
  0s..4s room.light sun 7 -> 40
"
    );
    let first = parse_file(&source).unwrap_or_else(|e| panic!("{e}"));
    let text = emit_scene(&first);
    let second = parse_file(&text).unwrap_or_else(|e| panic!("{e}\n{text}"));
    assert_eq!(first.solids, second.solids, "{text}");
    assert_eq!(first.materials, second.materials, "{text}");
    assert_eq!(first.nodes, second.nodes, "{text}");
    assert_eq!(first.timeline, second.timeline, "{text}");
    assert_eq!(text, emit_scene(&second));
}

#[test]
fn one_unit_is_the_height_of_the_document_and_things_stand_on_the_floor() {
    let s = staged(
        "solid letters template=extrude shape=red depth=0.1
world room
  place page shape=page
  place letters solid=letters
  place ball solid=sphere at=1,0,0 size=0.2
  place flying solid=box center=0,2,0 size=0.2
  place tilted solid=box size=1 rotation=0,0,45
",
    );
    let things = &s.job.things;
    // The document is 400 by 200, so the page is 2 by 1.
    assert!(matches!(things[0].form, Form::Card { width, height, .. }
        if (width - 2.0).abs() < 1e-9 && (height - 1.0).abs() < 1e-9));
    for thing in &things[..3] {
        assert!(thing.at[1].abs() < 1e-9, "{} floats", thing.name);
    }
    near(&things[3].at, &[0.0, 1.9, 0.0]);
    // On its edge, the middle of a cube is half a diagonal above the floor.
    let half = 0.5_f64.sqrt();
    let up = [things[4].at, things[4].turn[1].map(|v| v * 0.5)];
    near(&[up[0][1] + up[1][1]], &[half]);
}

#[test]
fn a_thing_can_stand_on_another_that_comes_later() {
    let s = staged(
        "world room
  place ball solid=sphere on=table at=0.1,0,0 size=0.2
  place table solid=box at=1,0,2 size=1x0.7x1
",
    );
    near(&s.job.things[0].at, &[1.1, 0.7, 2.0]);
}

#[test]
fn one_given_side_decides_the_others() {
    let s = staged(
        "solid block template=box size=1x2x4
world room
  place tall solid=block size=autox1
  place long solid=block size=2
  place free solid=block size=1x1x1
  place round solid=cylinder radius=0.25 height=1
",
    );
    let sizes: Vec<_> = s
        .job
        .things
        .iter()
        .map(|t| match t.form {
            Form::Box { size, .. } | Form::Cylinder { size, .. } => size,
            _ => panic!("{:?}", t.form),
        })
        .collect();
    near(&sizes[0], &[0.5, 1.0, 2.0]);
    near(&sizes[1], &[0.5, 1.0, 2.0]);
    near(&sizes[2], &[1.0, 1.0, 1.0]);
    near(&sizes[3], &[0.5, 1.0, 0.5]);
}

#[test]
fn a_camera_that_fits_a_page_shows_it_as_the_flat_drawing_would() {
    let s = staged(
        "world room
  place page shape=page at=3,1,-2 size=autox1.5 rotation=35
  camera flat fit=page
",
    );
    let (_, seen) = &s.seen[0];
    near(&[seen.0, seen.1, seen.2, seen.3], &[0.0, 0.0, 400.0, 200.0]);
    // Everything on it is sharp.
    assert!(s.job.lens.opening.abs() < 1e-12);
}

const MOVE: &str = "world room
  light noon
  place page shape=page at=0,0,-1
  place ball solid=sphere at=0.5,0,0 size=0.2
  camera flat fit=page
  camera wide from=2,1.4,3 look=ball lens=35 aperture=2
timeline duration=4s
  1s..3s room.camera flat -> wide
  0s..4s room.ball at 0,0,0 -> 0,2,0
  0s..4s room.ball scale 1 -> 3
  0s..4s room.light sun 0 -> 40
  0s..4s room.exposure 0 -> 2
";

#[test]
fn a_camera_moves_from_one_view_to_another_without_a_jump() {
    let lens = |t| at(MOVE, t).job.lens;
    near(&lens(0.0).eye, &lens(1.0).eye);
    near(&lens(3.0).eye, &[2.0, 1.4, 3.0]);
    let mut before = lens(1.0);
    for i in 1..=100 {
        let now = lens(1.0 + f64::from(i) * 0.02);
        let step: f64 = (0..3).map(|k| (now.eye[k] - before.eye[k]).powi(2)).sum();
        assert!(step.sqrt() < 0.15, "a jump of {} at step {i}", step.sqrt());
        let up: f64 = (0..3).map(|k| now.up[k] * now.forward[k]).sum();
        assert!(up.abs() < 1e-9, "the camera is skewed at step {i}");
        before = now;
    }
}

#[test]
fn a_timeline_moves_things_light_and_exposure() {
    let s = at(MOVE, 2.0);
    let ball = &s.job.things[1];
    near(&ball.at, &[0.0, 1.0, 0.0]);
    assert!(matches!(ball.form, Form::Sphere { size } if (size[0] - 0.4).abs() < 1e-9));
    // Exposure goes on top of what the camera has.
    near(&[s.job.lens.exposure], &[1.0]);
    let Light::Sky { sun, .. } = s.job.light else {
        panic!("no sky");
    };
    near(&[sun], &[20.0]);
}

#[test]
fn labels_follow_the_things_they_point_at() {
    let body = "world room
  place mug solid=cylinder size=0.2
  camera wide from=0,1,3 look=0,0.5,0
place label shape=red at=room.mug.top size=10x10
";
    let scene = scene(body);
    let boxes = element_bboxes(&scene);
    let (mug, label) = (boxes["room.mug"], boxes["label"]);
    // The mug stands in the middle, so its label starts at the center line.
    near(&[(mug.0 + mug.2) / 2.0], &[200.0]);
    near(&[label.0, label.1], &[200.0, mug.1]);
}

#[test]
fn a_repeat_makes_things_that_can_stand_on_each_other() {
    let s = staged(
        "world room
  repeat i 3
    place foot solid=box at=$i,0,0 size=0.5
    place top solid=sphere on=foot size=0.1
",
    );
    let names: Vec<_> = s.job.things.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(
        names,
        ["foot-0", "top-0", "foot-1", "top-1", "foot-2", "top-2"]
    );
    near(&s.job.things[5].at, &[2.0, 0.5, 0.0]);
}

#[test]
fn materials_build_on_each_other() {
    let s = staged(
        "material old from=gold roughness=0.7
material older from=old wear=0.9
world room
  place a solid=sphere material=older
  place b solid=sphere fill=#ffffff
  place c solid=box
    material oak
",
    );
    let [a, b, c] = [0, 1, 2].map(|i| s.job.things[i].material);
    near(&[a.metal, a.roughness, a.wear], &[1.0, 0.7, 0.9]);
    near(&b.color, &[1.0, 1.0, 1.0]);
    assert_eq!(c.texture, Texture::Wood);
}

#[test]
fn what_is_cut_out_of_a_drawing_keeps_its_color_unless_the_material_has_one() {
    let s = staged(
        "solid plain template=extrude shape=red
solid gold template=extrude shape=red material=gold
world room
  place a solid=plain
  place b solid=gold
",
    );
    near(&s.job.things[0].material.color, &[1.0, 0.0, 0.0]);
    assert!(s.job.things[1].material.color[1] > 0.3);
    assert!(s.job.pictures.is_empty(), "one color needs no picture");
}

#[test]
fn light_and_backdrop_have_sensible_defaults() {
    let look = |lines: &str| {
        let s = staged(&format!("world room\n  place a solid=sphere\n{lines}"));
        (s.job.light, s.job.backdrop)
    };
    let studio = Light::Studio {
        rig: Rig::Studio,
        strength: 1.0,
    };
    // Without a floor a thing can be laid over a flat drawing.
    assert_eq!(look(""), (studio, Backdrop::Clear));
    assert_eq!(look("  floor shadow\n").1, Backdrop::Clear);
    assert!(matches!(look("  floor oak\n").1, Backdrop::Color(_)));
    assert_eq!(look("  light noon\n").1, Backdrop::Sky);
    assert_eq!(look("  light noon\n  backdrop none\n").1, Backdrop::Clear);
}

#[test]
fn mistakes_are_explained_with_what_was_probably_meant() {
    let thing = |line: &str| error(&format!("world room\n  place a {line}\n"));
    mentions(&thing("solid=spere"), &["spere", "sphere"]);
    mentions(&thing("shape=rde"), &["rde", "red"]);
    mentions(&thing("solid=box material=gol"), &["gol", "gold"]);
    mentions(&thing("solid=box roughnes=1"), &["roughnes", "roughness"]);
    mentions(&thing("solid=box at=1,2"), &["x,y,z"]);
    mentions(&thing("solid=box on=b"), &["'b'", "not in this world"]);
    mentions(&error("world room\n  light non\n"), &["non", "noon"]);
    mentions(&error("world room\n  lihgt noon\n"), &["lihgt", "light"]);
    mentions(
        &error("world room\n  place a solid=box\n  camera c look=b\n"),
        &["camera 'c'", "'b'"],
    );
    mentions(&error("solid a template=extrude\n"), &["shape=NAME"]);
    mentions(
        &error("solid a template=extrude shape=x\n"),
        &["'x'", "does not exist"],
    );
    mentions(
        &error("material a from=b\nmaterial b from=a\n"),
        &["itself"],
    );
    mentions(&error("material gold roughness=1\n"), &["built-in"]);
    let track = |line: &str| {
        error(&format!(
            "world room\n  place a solid=box\n  camera c orbit=1,2\ntimeline duration=1s\n  0s..1s {line}\n"
        ))
    };
    mentions(&track("room.b at 0,0,0 -> 1,1,1"), &["room.b"]);
    mentions(&track("room.camera c -> d"), &["'d'"]);
    mentions(&track("room.a rotatoin 0 -> 1"), &["rotatoin", "rotation"]);
}

#[test]
fn solids_and_materials_can_be_imported() {
    let dir = std::env::temp_dir().join(format!("strok-world-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("props.strok"),
        "documentsize 100x100
shape outline template=rectangle
  fill #ff0000
material rust from=iron roughness=0.9
solid sign template=extrude shape=outline material=rust
",
    )
    .unwrap();
    for (import, solid) in [("", "sign"), (" as props", "props.sign")] {
        let source = format!(
            "documentsize 100x100\nuse \"./props.strok\"{import}\nworld room\n  place a solid={solid}\n"
        );
        let scene = parse_file_with_path(&source, &dir.join("main.strok")).unwrap();
        validate_references(&scene).unwrap();
        let s = stage(&scene, world(&scene));
        near(&[s.job.things[0].material.roughness], &[0.9]);
        // What comes from another file is not written into this one.
        assert!(!emit_scene(&scene).contains("solid sign"));
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_room_where_nothing_moves_is_the_same_picture_in_every_frame() {
    let still = "world room
  place ball solid=sphere size=0.2
place dot shape=red at=$t*10,0 size=5x5
timeline duration=4s fps=30
";
    let first = at(still, 0.0).job;
    for frame in [1.0, 2.0, 7.0, 59.0, 119.0] {
        assert!(
            first == at(still, frame / 30.0).job,
            "frame {frame} differs"
        );
    }
    // The moments of an open shutter are averaged, so each has its own noise.
    let half = at(still, 1.5 / 30.0).job;
    assert_ne!(half.noise, first.noise);
    assert_eq!(half, at(still, 8.5 / 30.0).job);
}

#[test]
fn a_world_can_stand_anywhere_a_shape_can() {
    let source = format!(
        "{CARDS}component phone
  place back shape=red at=0,0 size=100x200
  world inside at=10,10 size=80x180
    place ball solid=sphere at=0,0,0 size=1
group row at=200,0
  world left size=100x100
    place cube solid=box at=0,0,0 size=0.5
frame card at=0,100 size=100x100
  world deep size=100x100
    place cube solid=box at=0,0,0 size=0.5
instance one from=phone
"
    );
    let scene = parse_file(&source).unwrap();
    assert!(scene.has_world());
    validate_references(&scene).unwrap();
    let svg = strok_core::resolve::resolve_scene(&scene);
    assert_eq!(svg.matches("strok-world:").count(), 3);
    let boxes = element_bboxes(&scene);
    near(
        &[boxes["left"].0, boxes["left"].1, boxes["left"].2],
        &[200.0, 0.0, 300.0],
    );
    let again = parse_file(&emit_scene(&scene)).unwrap();
    assert_eq!(strok_core::resolve::resolve_scene(&again), svg);
}

#[test]
fn a_timeline_reaches_a_world_in_a_group() {
    let source = format!(
        "{CARDS}group row at=100,0
  world room size=100x100
    place ball solid=sphere at=0,0,0 size=0.5
timeline duration=2s
  0s..2s room.ball at 0,0,0 -> 0,1,0
"
    );
    let height = |t: f64| {
        let scene =
            evaluate_source_at(&source, None, TimeContext::at_seconds(t, 2.0, 30.0), None).unwrap();
        element_bboxes(&scene)["room.ball"].1
    };
    assert!(height(1.9) < height(0.1) - 5.0);
}

#[test]
fn mistakes_in_a_world_inside_a_component_are_found_too() {
    let source = format!(
        "{CARDS}component phone
  world inside
    place ball solid=sfere at=0,0,0 size=1
instance one from=phone
"
    );
    let message = validate_references(&parse_file(&source).unwrap()).unwrap_err();
    mentions(&message.to_string(), &["sfere", "sphere"]);
}

#[test]
fn a_component_that_contains_itself_is_an_error() {
    for body in [
        "component a\n  instance b from=a\ninstance x from=a\n",
        "component a\n  instance b from=c\ncomponent c\n  instance d from=a\ninstance x from=a\n",
        "component a\n  world room\n    place screen shape=a at=0,0,0 size=1\ninstance x from=a\n",
    ] {
        let scene = parse_file(&format!("{CARDS}{body}")).unwrap();
        let message = validate_references(&scene).unwrap_err().to_string();
        mentions(&message, &["component 'a' contains itself"]);
    }
}

#[test]
fn the_camera_and_the_lamps_stay_where_they_are_while_things_move() {
    let still = "world room\n  place floor-box solid=box at=0,0,0 size=0.4\n";
    let moving = [
        // A timeline, an expression, and a variable.
        "  place ball solid=sphere at=1,0,0 size=0.3\ntimeline duration=2s\n  0s..2s room.ball at 1,0,0 -> 1,1,0\n",
        "  place ball solid=sphere at=1,$t/2,0 size=0.3\ntimeline duration=2s\n",
    ];
    let mut films: Vec<String> = moving.iter().map(|m| format!("{still}{m}")).collect();
    films.push(format!(
        "let up = $t/2\n{still}{}",
        moving[1].replace("$t/2", "$up")
    ));
    for film in films {
        let [first, later] = [0.0, 1.5].map(|t| at(&film, t).job);
        assert!(
            later.things[1].at[1] > first.things[1].at[1] + 0.3,
            "{film}"
        );
        assert_eq!(later.lens, first.lens, "{film}");
        assert_eq!(
            (later.middle, later.reach),
            (first.middle, first.reach),
            "{film}"
        );
    }
}

#[test]
fn a_camera_follows_what_it_looks_at_and_does_not_zoom_while_it_turns() {
    let film = "world room
  place card solid=box at=0,0,0 size=1x0.2x0.2
  camera main look=card
timeline duration=2s
  0s..2s room.card at 0,0,0 -> 2,0,0
  0s..2s room.card rotation 0 -> 90
";
    let [first, later] = [0.0, 1.0].map(|t| at(film, t).job);
    let far = |job: &strok_core::world::WorldJob| job.lens.focus;
    near(&[far(&later)], &[far(&first)]);
    assert!((later.lens.eye[0] - first.lens.eye[0] - 1.0).abs() < 0.05);
}

#[test]
fn a_variable_can_be_written_with_or_without_an_equals_sign() {
    for line in ["let up 3*2", "let up = 3*2", "let up=3*2", "let up = 3 * 2"] {
        let scene = scene(&format!("{line}\n"));
        assert_eq!(scene.lets, [("up".into(), "3*2".into(), 6.0)], "{line}");
    }
}

#[test]
fn a_misspelled_attribute_is_not_ignored() {
    let group = error("group tilted rotate=8\n  place a shape=red at=0,0\n");
    mentions(&group, &["a group has no attribute 'rotate'", "rotation"]);
    let timeline = error("timeline duration=2s pfs=30\n");
    mentions(&timeline, &["a timeline has no attribute 'pfs'", "fps"]);
}

#[test]
fn things_stand_on_a_floor_at_any_height() {
    let s = staged(
        "world room
  floor oak height=-0.5
  place low solid=box size=0.2
  place high solid=box size=0.2 on=low
  place flying solid=box center=0,2,0 size=0.2
",
    );
    near(&s.job.things[0].at, &[0.0, -0.5, 0.0]);
    near(&s.job.things[1].at, &[0.0, -0.3, 0.0]);
    near(&s.job.things[2].at, &[0.0, 1.9, 0.0]);
}

#[test]
fn a_camera_stands_somewhere_or_goes_around() {
    let source = "world room\n  place a solid=box\n  camera main from=1,1,4 distance=9 look=a\n";
    let error = parse_file(source).unwrap_err().to_string();
    assert!(error.contains("a camera stands at from="), "{error}");
}

#[test]
fn a_label_is_only_drawn_while_its_thing_is_seen() {
    let drawn = |eye: &str| {
        let source = format!(
            "documentsize 400x200
shape dot template=ellipse
shape words template=text
  content \"Ball\"
world room
  place ball solid=sphere size=0.2
  camera main from={eye} look=0,0.1,0
place label shape=words at=room.ball.top
place mark shape=dot at=room.ball.top size=4x4
"
        );
        let svg = strok_core::resolve::resolve_scene(&parse_file(&source).unwrap());
        (svg.contains("Ball"), svg.contains("id=\"mark\""))
    };
    assert_eq!(drawn("0,0.1,3"), (true, true));
    assert_eq!(drawn("0,0.1,0.02"), (false, false));
}

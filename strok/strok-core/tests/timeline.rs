//! What a line in a `timeline` does to the picture.

use std::sync::Arc;

use strok_core::animate::{apply_timeline_and_scheme, TempoPoint, TimeContext, TimelineClock};
use strok_core::dsl_emit::emit_scene;
use strok_core::dsl_parse::parse_file_at;
use strok_core::scene::{Scene, SceneNode};
use strok_core::shape::Operation;

const PAGE: &str = "\
documentsize 200x100
shape dot template=ellipse
  fill #ff0000
shape words template=text
  content \"Hello\"
  font-size 20
component badge
  place disc shape=dot at=0,0 size=10x10
place title shape=words at=20,50
group dots
  place dot-1 shape=dot at=0,0 size=10x10
  place dot-2 shape=dot at=20,0 size=10x10
  place dot-3 shape=dot at=40,0 size=10x10
instance mark from=badge at=60,60
solid ball template=sphere size=1
world room at=0,0 size=50x50
  place ball solid=ball at=0,1,0
";

fn clock(t: f64) -> TimeContext {
    TimeContext::at_seconds(t, 10.0, 30.0).with_timeline_clock(Arc::new(TimelineClock {
        beats_per_bar: 4.0,
        points: vec![TempoPoint {
            beat: 0.0,
            seconds: 0.0,
            bpm: 120.0,
        }],
        sections: vec![
            ("verse".into(), 0.0),
            ("chorus".into(), 4.0),
            ("chorus".into(), 8.0),
        ],
    }))
}

fn at(lines: &str, t: f64) -> Result<Scene, String> {
    let source = format!("{PAGE}timeline duration=10s\n{lines}\n");
    let scene = parse_file_at(&source, clock(t)).map_err(|e| e.to_string())?;
    apply_timeline_and_scheme(&scene, t, None).map_err(|e| e.to_string())
}

fn boxed(lines: &str, t: f64, name: &str) -> (f64, f64, f64, f64) {
    let scene = at(lines, t).unwrap();
    let boxes = strok_core::resolve::element_bboxes(&scene);
    boxes[name]
}

/// How solid a thing is, with everything around it counted in.
fn opacity(scene: &Scene, name: &str) -> f64 {
    fn look(nodes: &[SceneNode], name: &str, so_far: f64) -> Option<f64> {
        nodes.iter().find_map(|node| match node {
            SceneNode::Group(g) => {
                let here = so_far * g.opacity.unwrap_or(1.0);
                look(&g.children, name, here).or((g.name == name).then_some(here))
            }
            other => (other.name() == Some(name)).then_some(so_far),
        })
    }
    look(&scene.nodes, name, 1.0).unwrap()
}

fn left(lines: &str, t: f64, name: &str) -> f64 {
    boxed(lines, t, name).0
}

fn close(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-6, "{a} is not {b}");
}

#[test]
fn a_movement_without_a_start_goes_on_from_where_the_thing_is() {
    let rest = left("", 0.0, "dot-2");
    let lines = "  1s..2s dot-2 at -> 40,0\n  3s..4s dot-2 at -> 100,0";
    close(left(lines, 0.0, "dot-2"), rest);
    close(left(lines, 1.5, "dot-2"), rest + 10.0);
    close(left(lines, 3.5, "dot-2"), rest + 50.0);
    // The second one starts before the first has come all the way.
    let lines = "  0s..2s dot-2 at 0,0 -> 100,0\n  1s..2s dot-2 at -> 0,0";
    close(left(lines, 1.0, "dot-2"), rest - 20.0 + 50.0);
    close(left(lines, 1.5, "dot-2"), rest - 20.0 + 25.0);
}

#[test]
fn a_movement_can_pass_several_values() {
    let lines = "  0s..4s dot-1 at 0,0 -> 10,0 -> 50,0";
    let rest = left("", 0.0, "dot-1");
    close(left(lines, 1.0, "dot-1"), rest + 5.0);
    close(left(lines, 2.0, "dot-1"), rest + 10.0);
    close(left(lines, 3.0, "dot-1"), rest + 30.0);
    close(left(lines, 9.0, "dot-1"), rest + 50.0);
}

#[test]
fn things_can_go_one_after_another() {
    for target in ["dot-*", "dots"] {
        let lines = format!("  0s..1s {target} offset 0,0 -> 10,0 stagger=0.5s");
        let moved = |t, name| left(&lines, t, name) - left("", 0.0, name);
        close(moved(1.0, "dot-1"), 10.0);
        close(moved(1.0, "dot-2"), 5.0);
        close(moved(1.0, "dot-3"), 0.0);
        let lines = format!("  0s..1s {target} offset 0,0 -> 10,0 stagger=-0.5s");
        let moved = |t, name| left(&lines, t, name) - left("", 0.0, name);
        close(moved(1.0, "dot-1"), 0.0);
        close(moved(1.0, "dot-3"), 10.0);
    }
}

#[test]
fn a_moment_can_have_a_name() {
    let rest = left("", 0.0, "dot-1");
    let lines = "  cue drop 1bar\n  drop-1beat..drop+1beat dot-1 at 0,0 -> 10,0";
    close(left(lines, 1.5, "dot-1"), rest);
    close(left(lines, 2.0, "dot-1"), rest + 5.0);
    close(left(lines, 2.5, "dot-1"), rest + 10.0);
    // The parts of the song are moments too.
    let lines = "  chorus..chorus+1bar dot-1 at 0,0 -> 10,0";
    close(left(lines, 5.0, "dot-1"), rest + 5.0);
    let lines = "  chorus.2..9s dot-1 at 0,0 -> 10,0";
    close(left(lines, 8.5, "dot-1"), rest + 5.0);
}

#[test]
fn a_moment_nobody_has_named_is_an_error_that_helps() {
    let error = at("  chrous..9s dot-1 at 0,0 -> 10,0", 0.0).unwrap_err();
    assert!(error.contains("did you mean 'chorus'"), "{error}");
    let error = at("  cue 2s 4s", 0.0).unwrap_err();
    assert!(error.contains("already means"), "{error}");
}

#[test]
fn things_come_into_view_and_leave() {
    let lines =
        "  1s..2s NAME enter rise by=20 ease=linear\n  5s..6s NAME leave left by=20 ease=linear";
    for name in ["title", "dots", "mark", "dot-2"] {
        let lines = lines.replace("NAME", name);
        close(opacity(&at(&lines, 0.0).unwrap(), name), 0.0);
        close(opacity(&at(&lines, 1.25).unwrap(), name), 0.4);
        close(opacity(&at(&lines, 3.0).unwrap(), name), 1.0);
        close(opacity(&at(&lines, 7.0).unwrap(), name), 0.0);
        let place = |t| boxed(&lines, t, name);
        close(place(1.5).1, place(3.0).1 + 10.0);
        close(place(5.5).0, place(3.0).0 - 10.0);
    }
}

#[test]
fn a_thing_that_pops_keeps_its_middle() {
    let middle = |(x0, _, x1, _): (f64, f64, f64, f64)| (x0 + x1) / 2.0;
    let lines = "  0s..1s dot-3 enter pop ease=linear";
    let (half, whole) = (boxed(lines, 0.5, "dot-3"), boxed(lines, 1.0, "dot-3"));
    close(middle(half), middle(whole));
    close(half.2 - half.0, (whole.2 - whole.0) * 0.8);
}

#[test]
fn text_can_be_typed() {
    let lines = "  0s..1s title enter type";
    let width = |t| {
        let b = boxed(lines, t, "title");
        b.2 - b.0
    };
    assert!(width(0.5) < width(1.0) * 0.6);
    close(width(1.0), {
        let b = boxed("", 0.0, "title");
        b.2 - b.0
    });
    let error = at("  0s..1s dot-1 enter type", 0.5).unwrap_err();
    assert!(error.contains("not a text"), "{error}");
}

#[test]
fn things_in_a_world_can_enter_too() {
    let ball = |lines: &str, t| {
        let scene = at(lines, t).unwrap();
        let world = scene.nodes.iter().find_map(|n| match n {
            SceneNode::World(w) => Some(w.clone()),
            _ => None,
        });
        world.unwrap().things[0].clone()
    };
    close(
        ball("  0s..1s room.ball enter pop ease=linear", 0.5).scale,
        0.5,
    );
    close(
        ball("  0s..1s room.ball enter fall by=2 ease=linear", 0.5).at[1],
        2.0,
    );
    close(ball("  1s..2s room.ball at -> 0,3,0", 1.5).at[1], 2.0);
    let error = at("  0s..1s room.ball enter fade", 0.5).unwrap_err();
    assert!(error.contains("is solid"), "{error}");
}

#[test]
fn an_instance_can_fade_turn_and_grow() {
    let lines = "  0s..1s mark opacity 0 -> 1\n  0s..1s mark scale 1 -> 3";
    close(opacity(&at(lines, 0.5).unwrap(), "mark"), 0.5);
    let wide = |t| {
        let b = boxed(lines, t, "mark");
        b.2 - b.0
    };
    close(wide(0.5), wide(0.0) * 2.0);
}

#[test]
fn a_property_that_a_thing_does_not_have_is_an_error() {
    let error = at("  0s..1s dots fill #ff0000 -> #00ff00", 0.5).unwrap_err();
    assert!(error.contains("fill of 'dots', which has none"), "{error}");
    let error = at("  0s..1s dot-9* at 0,0 -> 1,1", 0.5).unwrap_err();
    assert!(error.contains("nothing has a name like that"), "{error}");
}

#[test]
fn a_lamp_has_no_sun_to_move() {
    let world = |light: &str, line: &str| {
        let source = format!(
            "world room\n  light {light}\n  place a solid=box\ntimeline duration=2s\n  0s..1s {line}\n"
        );
        let scene = parse_file_at(&source, clock(0.5)).map_err(|e| e.to_string())?;
        apply_timeline_and_scheme(&scene, 0.5, None).map_err(|e| e.to_string())
    };
    world("noon sun=20", "room.light sun -> 60").unwrap();
    world("window", "room.light strength 0 -> 1").unwrap();
    let error = world("window sun=20", "room.exposure 0 -> 1").unwrap_err();
    assert!(error.contains("the light 'window' has no"), "{error}");
    let error = world("window", "room.light sun 20 -> 60").unwrap_err();
    assert!(error.contains("has no sun"), "{error}");
}

#[test]
fn every_kind_of_line_is_written_back_the_same() {
    let lines = "  0s..1s title enter rise by=20\n  0s..1s dots leave fade stagger=0.1s\n  \
                 1s..2s dot-1 at -> 40,0\n  1s..2s room.ball at -> 0,3,0\n  2s..3s dot-* opacity 1 -> 0 stagger=-0.2s";
    let source = format!("{PAGE}timeline duration=10s\n{lines}\n");
    let once = parse_file_at(&source, clock(0.0)).unwrap();
    let text = emit_scene(&once);
    for line in lines.lines() {
        assert!(text.contains(line), "{line}\n is missing in\n{text}");
    }
    let twice = parse_file_at(&text, clock(0.0)).unwrap();
    assert_eq!(once.timeline, twice.timeline);
}

#[test]
fn a_thing_that_holds_others_has_a_box() {
    // The disc stands in the corner of the badge, and the badge at 60,60.
    let mark = boxed("", 0.0, "mark");
    assert_eq!(mark, boxed("", 0.0, "mark.disc"));
    close(
        (mark.0 + mark.2) / 2.0,
        60.0 + (left("", 0.0, "dot-1") + 5.0),
    );
    let dots = boxed("", 0.0, "dots");
    close(dots.2 - dots.0, 50.0);
    let page = "\
documentsize 200x100
shape s template=rectangle
component badge
  place disc shape=s at=0,0 size=10x10
frame card at=50,20 size=40x30
  place a shape=s at=card.br align=br size=10x10
instance one from=badge at=100,50
place next shape=s at=one.disc.right size=5x5
";
    let scene = parse_file_at(page, clock(0.0)).unwrap();
    let boxes = strok_core::resolve::element_bboxes(&scene);
    strok_core::resolve::validate_references(&scene).unwrap();
    assert_eq!(boxes["card"], (50.0, 20.0, 90.0, 50.0));
    assert_eq!(boxes["a"], (80.0, 40.0, 90.0, 50.0));
    assert_eq!(boxes["next"].0, boxes["one"].2);
}

#[test]
fn a_timeline_reaches_into_components() {
    let inside = |lines: &str, t: f64, instance: &str| {
        let source = "\
documentsize 200x100
shape s template=rectangle
timeline duration=4s
LINES
component card
  place disc shape=s at=0,0 size=10x10
  group row
    place a shape=s at=0,20 size=10x10
    place b shape=s at=20,20 size=10x10
  world room size=20x20
    place mug solid=box at=0,0,0 size=1
instance one from=card at=0,0
instance two from=card at=100,0
";
        let scene = parse_file_at(&source.replace("LINES", lines), clock(t)).unwrap();
        let scene = apply_timeline_and_scheme(&scene, t, None).unwrap();
        let found = scene.find_node(instance).cloned();
        let Some(SceneNode::Instance(i)) = found else {
            panic!("no {instance}");
        };
        let mut part = scene.clone();
        part.nodes = scene.find_component(&i.component).unwrap().children.clone();
        part
    };
    let left = |scene: &Scene, name: &str| strok_core::resolve::element_bboxes(scene)[name].0;
    // The component's own name is about every copy of it.
    let lines = "  0s..1s card.disc at -> 10,0";
    close(left(&inside(lines, 0.5, "one"), "disc"), 5.0);
    close(left(&inside(lines, 0.5, "two"), "disc"), 5.0);
    // The name of one copy is about that one.
    let lines = "  0s..1s two.disc at -> 10,0\n  0s..1s two.row offset -> 8,0 stagger=1s";
    close(left(&inside(lines, 1.0, "one"), "disc"), 0.0);
    close(left(&inside(lines, 1.0, "two"), "disc"), 10.0);
    close(left(&inside(lines, 1.0, "two"), "a"), 8.0);
    close(left(&inside(lines, 1.0, "two"), "b"), 20.0);
    let lines = "  0s..1s card.disc enter fade ease=linear";
    close(opacity(&inside(lines, 0.25, "one"), "disc"), 0.25);
    // A world inside a component is one step further in.
    let lines = "  0s..1s card.room.mug at -> 0,2,0\n  0s..1s card.room.mug enter";
    let scene = inside(lines, 0.5, "one");
    let Some(SceneNode::World(room)) = scene.find_node("room") else {
        panic!("no room");
    };
    close(room.things[0].at[1], 1.0);
    assert!(room.things[0].scale > 0.5);
}

#[test]
fn moments_are_written_back_as_they_were_said() {
    let lines = "  cue hit chorus.2-1beat\n  verse..hit dot-1 at -> 40,0 -> 80,0\n  \
                 hit..hit+2beats title enter fade\n  0s..1s dots leave fade stagger=1beat";
    let source = format!("{PAGE}timeline duration=5bars audio=\"song.lace\"\n{lines}\n");
    // Also when nobody has read the score.
    for time in [clock(0.0), TimeContext::at_seconds(0.0, 10.0, 30.0)] {
        let once = parse_file_at(&source, time.clone()).unwrap();
        let text = emit_scene(&once);
        for line in lines.lines() {
            assert!(text.contains(line), "{line}\n is missing in\n{text}");
        }
        assert!(text.contains("duration=5bars"), "{text}");
        let twice = parse_file_at(&text, time).unwrap();
        assert_eq!(once.timeline, twice.timeline);
    }
}

#[test]
fn a_movement_waits_until_its_moment_is_known() {
    let source =
        format!("{PAGE}timeline duration=10s audio=\"song.lace\"\n  verse..chorus dots leave\n");
    let scene = parse_file_at(&source, TimeContext::at_seconds(9.0, 10.0, 30.0)).unwrap();
    let scene = apply_timeline_and_scheme(&scene, 9.0, None).unwrap();
    close(opacity(&scene, "dots"), 1.0);
}

#[test]
fn moments_before_a_shot_begins_are_still_moments() {
    // A shot that begins one second into the verse.
    let time = |t| {
        TimeContext::at_seconds(t, 10.0, 30.0).with_timeline_clock(Arc::new(TimelineClock {
            beats_per_bar: 4.0,
            points: vec![TempoPoint {
                beat: -2.0,
                seconds: -1.0,
                bpm: 120.0,
            }],
            sections: vec![("verse".into(), -1.0)],
        }))
    };
    let source = format!("{PAGE}timeline duration=10s\n  verse..verse+4beats dot-1 at -> 40,0\n");
    let scene = parse_file_at(&source, time(0.0)).unwrap();
    let scene = apply_timeline_and_scheme(&scene, 0.0, None).unwrap();
    let boxes = strok_core::resolve::element_bboxes(&scene);
    close(boxes["dot-1"].0, left("", 0.0, "dot-1") + 20.0);
}

#[test]
fn a_shot_keeps_a_section_with_a_space_in_its_name() {
    let source = "documentsize 20x20\nsequence fps=10\n  shot \"a.strok\" section=\"Big Drop\"\n  \
                  shot \"a.strok\" section=intro\n";
    let once = parse_file_at(source, clock(0.0)).unwrap();
    let text = emit_scene(&once);
    let twice = parse_file_at(&text, clock(0.0)).unwrap();
    let sections = |scene: &Scene| -> Vec<_> {
        let shots = &scene.sequence.as_ref().unwrap().shots;
        shots
            .iter()
            .map(|shot| shot.section.clone().unwrap())
            .collect()
    };
    assert_eq!(sections(&once), ["Big Drop", "intro"]);
    assert_eq!(sections(&twice), ["Big Drop", "intro"], "{text}");
}

/// When `span` begins and ends in a song with these sections.
fn span_in(sections: &[(&str, f64)], span: &str) -> Result<(f64, f64), String> {
    let sections = sections.iter().map(|(name, at)| (name.to_string(), *at));
    let time =
        TimeContext::at_seconds(0.0, 10.0, 30.0).with_timeline_clock(Arc::new(TimelineClock {
            beats_per_bar: 4.0,
            points: vec![TempoPoint {
                beat: 0.0,
                seconds: 0.0,
                bpm: 120.0,
            }],
            sections: sections.collect(),
        }));
    let source = format!("{PAGE}timeline duration=10s\n  {span} title opacity 1 -> 0\n");
    let scene = parse_file_at(&source, time).map_err(|e| e.to_string())?;
    let track = &scene.timeline.unwrap().tracks[0];
    Ok((track.start, track.end))
}

#[test]
fn a_section_with_a_space_in_its_name_is_a_moment() {
    let song = [("Intro", 0.0), ("Big Drop", 4.0), ("Big Drop", 8.0)];
    assert_eq!(span_in(&song, "big_drop..8s"), Ok((4.0, 8.0)));
    assert_eq!(span_in(&song, "big_drop+1beat..big_drop.2"), Ok((4.5, 8.0)));
    assert_eq!(span_in(&song, "Intro..intro+2s"), Ok((0.0, 2.0)));

    // The name as it is written goes first.
    let both = [("Drop", 2.0), ("drop", 5.0)];
    assert_eq!(span_in(&both, "Drop..drop"), Ok((2.0, 5.0)));

    // An error only has names that can be written in a timeline.
    let error = span_in(&song, "big_dorp..8s").unwrap_err();
    assert!(error.contains("There is Intro, big_drop"), "{error}");
    assert!(error.contains("did you mean 'big_drop'?"), "{error}");
    assert!(!error.contains("Big Drop"), "{error}");
}

#[test]
fn a_section_whose_name_reads_as_a_time_gets_a_name_of_its_own() {
    let song = [("2", 3.0), ("Verse 1", 4.0), ("Drop-2", 6.0)];
    assert_eq!(span_in(&song, "section_2..verse_1"), Ok((3.0, 4.0)));
    assert_eq!(span_in(&song, "drop_2..8s"), Ok((6.0, 8.0)));
    let error = span_in(&song, "chorus..8s").unwrap_err();
    assert!(error.contains("section_2, verse_1, "), "{error}");
}

#[test]
fn a_component_from_another_file_moves_too() {
    let dir = std::env::temp_dir().join(format!("strok-use-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let parts =
        "shape s template=rectangle\ncomponent badge\n  place disc shape=s at=0,0 size=10x10\n";
    std::fs::write(dir.join("parts.strok"), parts).unwrap();
    let page = "documentsize 200x100\nuse \"parts.strok\"\ninstance one from=badge at=100,0\n\
                timeline duration=2s\n  0s..1s one.disc at -> 10,0\n";
    let path = dir.join("page.strok");
    std::fs::write(&path, page).unwrap();
    let scene = strok_core::dsl_parse::parse_file_with_path_at(page, &path, clock(1.0)).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    let scene = apply_timeline_and_scheme(&scene, 1.0, None).unwrap();
    let boxes = strok_core::resolve::element_bboxes(&scene);
    close(boxes["one.disc"].0, 110.0);
}

const CARDS: &str = "\
documentsize 200x100
shape s template=rectangle
component inner
  place dot shape=s at=0,0 size=10x10
component card
  place disc shape=s at=0,0 size=10x10
  place bar shape=s at=0,20 size=10x10
  instance deep from=inner at=0,40
instance one from=card at=0,0
instance two from=card at=100,0
frame box at=50,50 size=40x40
  place a shape=s at=0,0 size=10x10
  place b shape=s at=box.br align=br size=10x10
timeline duration=4s
";

fn cards(lines: &str, t: f64) -> std::collections::HashMap<String, (f64, f64, f64, f64)> {
    let scene = parse_file_at(&format!("{CARDS}{lines}\n"), clock(t)).unwrap();
    let scene = apply_timeline_and_scheme(&scene, t, None).unwrap();
    strok_core::resolve::element_bboxes(&scene)
}

#[test]
fn one_copy_can_move_on_top_of_what_every_copy_does() {
    let lines = "  0s..1s card.disc at -> 10,0\n  0s..1s two.bar at -> 30,20\n  \
                 0s..1s inner.dot at -> 4,0\n  0s..1s two.deep.dot opacity 1 -> 0";
    let boxes = cards(lines, 1.0);
    close(boxes["one.disc"].0, 10.0);
    close(boxes["two.disc"].0, 110.0);
    close(boxes["one.bar"].0, 0.0);
    close(boxes["two.bar"].0, 130.0);
    close(boxes["one.deep.dot"].0, 4.0);
    close(boxes["two.deep.dot"].0, 104.0);
}

#[test]
fn the_things_in_a_frame_or_a_copy_go_one_after_another() {
    let lines =
        "  0s..1s box offset 0,0 -> 0,10 stagger=1s\n  0s..1s two offset 0,0 -> 0,10 stagger=1s";
    let (rest, moved) = (cards("", 1.0), cards(lines, 1.0));
    let down = |name: &str| moved[name].1 - rest[name].1;
    close(down("a"), 10.0);
    close(down("b"), 0.0);
    close(down("two.disc"), 10.0);
    close(down("two.bar"), 0.0);
    close(down("one.disc"), 0.0);
}

#[test]
fn a_thing_in_a_frame_pops_around_its_middle() {
    let lines = "  0s..1s b enter pop ease=linear";
    let middle = |b: (f64, f64, f64, f64)| ((b.0 + b.2) / 2.0, (b.1 + b.3) / 2.0);
    let (half, whole) = (middle(cards(lines, 0.5)["b"]), middle(cards("", 0.0)["b"]));
    close(half.0, whole.0);
    close(half.1, whole.1);
}

#[test]
fn a_component_inside_itself_is_an_error_and_not_a_long_wait() {
    let page = "documentsize 100x100\nshape s template=rectangle\ncomponent loop\n  \
                place a shape=s at=0,0 size=5x5\n  instance again from=loop at=1,1\n\
                instance one from=loop at=0,0\ntimeline duration=1s\n  0s..1s loop.again.a at -> 5,5\n";
    let Ok(scene) = parse_file_at(page, clock(0.5)) else {
        return;
    };
    let _ = apply_timeline_and_scheme(&scene, 0.5, None);
}

#[test]
fn a_part_of_a_boolean_enters_with_the_rest_of_it() {
    let page = "documentsize 100x100\nshape s template=rectangle\nboolean both op=union\n  \
                place a shape=s at=0,0 size=20x20\n  place b shape=s at=10,10 size=20x20\n\
                timeline duration=1s\n  0s..1s a enter\n";
    let scene = parse_file_at(page, clock(0.5)).unwrap();
    let error = apply_timeline_and_scheme(&scene, 0.5, None).unwrap_err();
    assert!(error.to_string().contains("a part of 'both'"), "{error}");
}

#[test]
fn a_cursor_waits_where_the_text_will_begin() {
    let lines = "  1s..2s title enter type\nplace cursor shape=dot at=title.right size=2x20";
    let begins = boxed("", 0.0, "title").0;
    close(boxed(lines, 0.5, "cursor").0, begins);
    assert!(boxed(lines, 1.5, "cursor").0 > begins);
}

#[test]
fn a_camera_does_not_turn_around_halfway() {
    let world = |second: &str| {
        let source = format!(
            "world room\n  place a solid=box\n  camera near distance=2\n  camera far distance=5\n  \
             camera low distance=3\ntimeline duration=4s\n  0s..2s room.camera near -> far\n  {second}\n"
        );
        let scene = parse_file_at(&source, clock(1.5)).unwrap();
        apply_timeline_and_scheme(&scene, 1.5, None).map_err(|e| e.to_string())
    };
    world("2s..3s room.camera -> low").unwrap();
    let error = world("1s..3s room.camera -> low").unwrap_err();
    assert!(error.contains("still on its way to 'far'"), "{error}");
}

#[test]
fn a_glow_fades_from_what_the_material_gives() {
    let glow = |thing: &str| {
        let source = format!(
            "material neon from=paint glow=6\nsolid tube template=cylinder material=neon\n\
             world room\n  place a {thing}\ntimeline duration=2s\n  0s..2s room.a glow -> 0\n"
        );
        let scene = parse_file_at(&source, clock(1.0)).unwrap();
        let scene = apply_timeline_and_scheme(&scene, 1.0, None).unwrap();
        let Some(SceneNode::World(room)) = scene.find_node("room") else {
            panic!("no room");
        };
        room.things[0].material.values.last().unwrap().1
    };
    close(glow("solid=box material=neon"), 3.0);
    close(glow("solid=tube"), 3.0);
    close(glow("solid=tube glow=2"), 1.0);
    close(glow("solid=tube material=oak"), 0.0);
}

#[test]
fn a_movement_goes_on_from_a_style_on_the_place_line() {
    let opacity_at = |place: &str, t: f64| {
        let source = format!(
            "documentsize 200x100
shape dot template=ellipse
{place}
timeline duration=2s
  0s..1s spot opacity -> 1
"
        );
        let scene = parse_file_at(&source, clock(t)).unwrap();
        let scene = apply_timeline_and_scheme(&scene, t, None).unwrap();
        let Some(SceneNode::Place(spot)) = scene.find_node("spot") else {
            panic!("no spot");
        };
        // Only one of them, or the drawing would be fainter than it says.
        match spot.overrides.as_slice() {
            [Operation::Opacity(amount)] => amount.0,
            other => panic!("{other:?}"),
        }
    };
    for t in [0.0, 0.5, 1.0, 1.5] {
        let inline = opacity_at("place spot shape=dot opacity=0.5", t);
        let below = opacity_at("place spot shape=dot\n  opacity 0.5", t);
        assert!((inline - below).abs() < 1e-12);
        assert!(
            (inline - (0.5 + 0.5 * t).min(1.0)).abs() < 1e-9,
            "{inline} at {t}"
        );
    }
}

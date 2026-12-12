use strok_core::animate::TimeContext;
use strok_core::dsl_emit::emit_scene;
use strok_core::dsl_parse::{parse_file, parse_file_at};
use strok_core::resolve::{placed_document_d, resolve_scene};

#[test]
fn wave_keeps_its_root_and_rest_fit_through_time() {
    let source = "
documentsize 240x100
let length 100
shape blade template=path
  addpoint root at=10,20
  addpoint middle at=35,20
  addpoint tip at=110,20
  applyeffect wave (10 * 2) span=$length phase=($p * 360) direction=(30 - 30) origin=(10, 20)
place blade shape=blade at=10,30 size=200x20
timeline duration=4s fps=30
";
    let first = parse_file(source).unwrap();
    let later = parse_file_at(source, TimeContext::at_seconds(1.0, 4.0, 30.0)).unwrap();
    let looped = parse_file_at(source, TimeContext::at_seconds(4.0, 4.0, 30.0)).unwrap();

    let first_path = placed_document_d(&first, "blade").unwrap();
    let later_path = placed_document_d(&later, "blade").unwrap();
    assert_eq!(first_path, "M10 30 L60 33.125 L210 30");
    assert_eq!(later_path, "M10 30 L60 30 L210 10");
    assert_eq!(placed_document_d(&looped, "blade").unwrap(), first_path);
    assert!(resolve_scene(&later).contains(&format!("d=\"{later_path}\"")));
    let static_copy = parse_file(&emit_scene(&later)).unwrap();
    assert_eq!(
        placed_document_d(&static_copy, "blade").unwrap(),
        later_path
    );
}

#[test]
fn link_waves_warp_explicit_handles_in_the_same_field_as_anchors() {
    let source = "
documentsize 200x200
shape ribbon template=path
  addpoint root at=0,0
  addpoint middle at=50,0 mode=controls c1=0,10 c2=25,0
  addpoint tip at=100,0 mode=controls-relative c1=0,10 c2=-25,0
createlink flowing from=ribbon
  applyeffect wave 20 span=100 phase=0 falloff=linear
place current shape=flowing at=0,0
";
    let scene = parse_file(source).unwrap();
    let path = "M0 0 C0 10, 25 5, 50 0 C50 10, 75 -15, 100 0";
    assert_eq!(placed_document_d(&scene, "current").unwrap(), path);
    assert!(resolve_scene(&scene).contains(&format!("d=\"{path}\"")));
}

#[test]
fn invalid_wave_options_report_the_effect_line() {
    for (options, expected) in [
        ("", "requires span"),
        ("span=0", "must be positive"),
        ("span=inf", "must be finite"),
        ("span=50 span=100", "duplicate wave option 'span'"),
        (
            "span=50 falloff=wide",
            "falloff must be smooth, linear, or none",
        ),
        ("span=50 direction=NaN", "direction must be finite"),
        ("span=50 origin=0,inf", "origin coordinates must be finite"),
        ("span=50 phases=90", "unknown wave option 'phases'"),
    ] {
        let source = format!("documentsize 100x100\nshape ribbon\n  applyeffect wave 5 {options}");
        let error = parse_file(&source).unwrap_err().to_string();
        assert!(error.contains(expected), "{error}");
        assert!(error.contains("line 3"), "{error}");
    }
}

#[test]
fn kelp_example_renders_distinct_frames() {
    let source = include_str!("../../examples/animation/kelp.strok");
    let first = parse_file(source).unwrap();
    let later = parse_file_at(source, TimeContext::at_seconds(1.0, 4.0, 30.0)).unwrap();
    let first_blade = placed_document_d(&first, "green").unwrap();
    let later_blade = placed_document_d(&later, "green").unwrap();
    assert_ne!(first_blade, later_blade);
    assert!(!resolve_scene(&later).contains("NaN"));
}

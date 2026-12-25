use strok_core::document::Document;
use strok_render::{render_svg_string, render_to_png, RenderOptions, RenderRegion};

fn png_dimensions(bytes: &[u8]) -> (u32, u32) {
    let image = image::load_from_memory(bytes).unwrap();
    (image.width(), image.height())
}

#[test]
fn current_color_substituted_at_raster_time() {
    // An icon SVG using currentColor must rasterize (resvg has no inherited
    // color), and the --color option must actually change the output pixels.
    let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24"><path d="M4 12 L20 12" fill="none" stroke="currentColor" stroke-width="4"/></svg>"##;

    let black = render_svg_string(
        svg,
        24,
        24,
        24.0,
        24.0,
        &RenderOptions {
            color: Some("#000000".into()),
            ..Default::default()
        },
    )
    .unwrap();
    let white = render_svg_string(
        svg,
        24,
        24,
        24.0,
        24.0,
        &RenderOptions {
            color: Some("#ffffff".into()),
            ..Default::default()
        },
    )
    .unwrap();

    assert_eq!(&black[0..4], &[0x89, 0x50, 0x4e, 0x47]);
    assert_eq!(&white[0..4], &[0x89, 0x50, 0x4e, 0x47]);
    // Different ink → different pixels.
    assert_ne!(
        black, white,
        "expected --color to change the rendered output"
    );
}

#[test]
fn render_produces_valid_png() {
    let mut doc = Document::new(200.0, 200.0);
    doc.append_svg(
        "root",
        r##"<rect id="bg" width="200" height="200" fill="#333"/>"##,
    )
    .unwrap();

    let png = render_to_png(&doc, &RenderOptions::default()).unwrap();

    // PNG magic bytes
    assert!(png.len() > 8);
    assert_eq!(&png[0..4], &[0x89, 0x50, 0x4e, 0x47]);
}

#[test]
fn render_with_custom_size() {
    let mut doc = Document::new(200.0, 200.0);
    doc.append_svg(
        "root",
        r#"<rect id="bg" width="200" height="200" fill="red"/>"#,
    )
    .unwrap();

    let opts = RenderOptions {
        width: Some(100),
        height: Some(100),
        background: None,
        color: None,
        region: None,
        ..Default::default()
    };
    let png = render_to_png(&doc, &opts).unwrap();
    assert_eq!(png_dimensions(&png), (100, 100));
}

#[test]
fn width_only_preserves_document_aspect_ratio() {
    let doc = Document::new(200.0, 100.0);
    let opts = RenderOptions {
        width: Some(120),
        ..Default::default()
    };

    let png = render_to_png(&doc, &opts).unwrap();

    assert_eq!(png_dimensions(&png), (120, 60));
}

#[test]
fn height_only_preserves_document_aspect_ratio() {
    let doc = Document::new(100.0, 200.0);
    let opts = RenderOptions {
        height: Some(90),
        ..Default::default()
    };

    let png = render_to_png(&doc, &opts).unwrap();

    assert_eq!(png_dimensions(&png), (45, 90));
}

#[test]
fn explicit_dimensions_allow_intentional_stretching() {
    let doc = Document::new(200.0, 100.0);
    let opts = RenderOptions {
        width: Some(120),
        height: Some(120),
        ..Default::default()
    };

    let png = render_to_png(&doc, &opts).unwrap();

    assert_eq!(png_dimensions(&png), (120, 120));
}

#[test]
fn render_empty_document() {
    let doc = Document::new(100.0, 100.0);
    let png = render_to_png(&doc, &RenderOptions::default()).unwrap();
    assert!(png.len() > 8);
    assert_eq!(&png[0..4], &[0x89, 0x50, 0x4e, 0x47]);
}

#[test]
fn region_render_crops_in_document_coordinates_and_preserves_aspect_ratio() {
    let mut doc = Document::new(200.0, 100.0);
    doc.append_svg(
        "root",
        r##"<rect id="left" width="100" height="100" fill="#ff0000"/>"##,
    )
    .unwrap();
    doc.append_svg(
        "root",
        r##"<rect id="right" x="100" width="100" height="100" fill="#0000ff"/>"##,
    )
    .unwrap();
    let opts = RenderOptions {
        width: Some(80),
        region: Some(RenderRegion {
            x: 100.0,
            y: 0.0,
            width: 100.0,
            height: 100.0,
        }),
        ..Default::default()
    };

    let png = render_to_png(&doc, &opts).unwrap();
    let image = image::load_from_memory(&png).unwrap().to_rgba8();

    assert_eq!(image.dimensions(), (80, 80));
    assert_eq!(image.get_pixel(40, 40).0, [0, 0, 255, 255]);
}

#[test]
fn region_render_rejects_a_crop_outside_the_document() {
    let doc = Document::new(200.0, 100.0);
    let opts = RenderOptions {
        region: Some(RenderRegion {
            x: 150.0,
            y: 0.0,
            width: 100.0,
            height: 100.0,
        }),
        ..Default::default()
    };

    let error = render_to_png(&doc, &opts).unwrap_err().to_string();

    assert!(error.contains("exceeds the 200x100 document"), "{error}");
}

/// The largest step in alpha from one pixel to the next, across and down.
fn steepest_edge(lines: &str) -> u8 {
    let scene = strok_core::dsl_parse::parse_file(&format!("documentsize 300x300\n{lines}"));
    let svg = strok_core::resolve::resolve_scene(&scene.unwrap());
    let options = RenderOptions::default();
    let png = render_svg_string(&svg, 300, 300, 300.0, 300.0, &options).unwrap();
    let image = image::load_from_memory(&png).unwrap().to_rgba8();
    let alpha = |x, y| image.get_pixel(x, y)[3];
    assert!((0..300 * 300).any(|i| alpha(i % 300, i / 300) > 20));
    let steps = (0..299 * 299).map(|i| (i % 299, i / 299)).map(|(x, y)| {
        let here = alpha(x, y);
        here.abs_diff(alpha(x + 1, y))
            .max(here.abs_diff(alpha(x, y + 1)))
    });
    steps.max().unwrap()
}

#[test]
fn a_blur_fades_out_and_is_not_cut_off() {
    for lines in [
        "shape lamp template=ellipse\n  fill #ffdd99\n  blur 12\n\
         place lamp shape=lamp at=120,120 size=60x60",
        "shape bar template=rectangle\n  fill #ffdd99\n  stroke #ff0000\n  stroke-width 20\n  blur 12\n\
         place bar shape=bar at=100,140 size=100x20 rotation=30deg",
        "shape word template=text\n  content \"III\"\n  font-size 40\n  fill #ffdd99\n  blur 12\n\
         place word shape=word at=120,160",
    ] {
        // The middle of a blurred edge rises by 255 / (12 * sqrt(2 * pi)) = 8.5.
        let step = steepest_edge(lines);
        assert!(step <= 10, "a step of {step} in\n{lines}");
    }
}

#[test]
fn a_mask_does_not_cut_off_what_it_lets_through() {
    // As a mask, a rectangle covers the page.
    let step = steepest_edge(
        "shape square template=rectangle\n  fill #ffdd99\n  blur 12\n\
         shape all template=rectangle\n\
         group seen mask=all\n  place square shape=square at=130,130 size=40x40",
    );
    assert!(step <= 10, "a step of {step}");
}

#[test]
fn styles_on_a_place_line_give_the_same_pixels_as_lines_below_it() {
    let draw = |place: &str| {
        let source = format!(
            "documentsize 60x40
shape paper template=rectangle
  fill #3366cc
shape spot template=ellipse
  fill #ffcc00
place paper shape=paper at=0,0 size=60x40
{place}
"
        );
        let scene = strok_core::dsl_parse::parse_file(&source).unwrap();
        let svg = strok_core::resolve::resolve_scene(&scene);
        render_svg_string(&svg, 60, 40, 60.0, 40.0, &RenderOptions::default()).unwrap()
    };
    let plain = draw("place spot shape=spot at=15,5 size=30x30");
    let inline = draw("place spot shape=spot at=15,5 size=30x30 opacity=0.6 blend=multiply blur=2");
    let below =
        draw("place spot shape=spot at=15,5 size=30x30\n  opacity 0.6\n  blend multiply\n  blur 2");
    assert_eq!(inline, below);
    assert_ne!(inline, plain);
}

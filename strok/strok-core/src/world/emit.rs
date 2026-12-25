//! Solids, materials and worlds as text. Parsing the text gives them back.

use super::model::*;
use super::Vec3;
use crate::types::{fmt_num, Color};

fn vector(v: Vec3) -> String {
    v.map(fmt_num).join(",")
}

fn triple(v: Vec3) -> String {
    if v[0] == 0.0 && v[2] == 0.0 {
        fmt_num(v[1])
    } else {
        vector(v)
    }
}

fn size(size: &Size) -> String {
    let side = |v: Option<f64>| v.map_or("auto".into(), fmt_num);
    match size.sides() {
        [None, None, None] => match size.longest {
            Some(longest) => format!(" size={}", fmt_num(longest)),
            None => String::new(),
        },
        [w, h, None] => format!(" size={}x{}", side(w), side(h)),
        [w, h, d] => format!(" size={}x{}x{}", side(w), side(h), side(d)),
    }
}

/// Whether a color can stand after `=` on a line with other attributes.
fn fits_inline(color: &Color) -> bool {
    matches!(color, Color::Hex(_) | Color::Token(_))
}

fn material(spec: &MaterialSpec, key: &str) -> String {
    let mut out = String::new();
    if let Some(base) = &spec.base {
        out += &format!(" {key}={base}");
    }
    for (name, color) in [("fill", &spec.fill), ("accent", &spec.accent)] {
        if let Some(color) = color.as_ref().filter(|c| fits_inline(c)) {
            out += &format!(" {name}={color}");
        }
    }
    if let Some(texture) = spec.texture {
        out += &format!(" texture={}", texture.name());
    }
    for (value, n) in &spec.values {
        // `scale` on a place is the size of the thing.
        let name = match value {
            MaterialValue::Scale => "grain",
            other => other.name(),
        };
        out += &format!(" {name}={}", fmt_num(*n));
    }
    out
}

/// Colors that need a line of their own, such as gradients.
fn material_body(spec: &MaterialSpec, indent: &str) -> String {
    let mut out = String::new();
    for (name, color) in [("fill", &spec.fill), ("accent", &spec.accent)] {
        if let Some(color) = color.as_ref().filter(|c| !fits_inline(c)) {
            out += &format!("{indent}{name} {color}\n");
        }
    }
    out
}

pub fn emit_material(def: &MaterialDef) -> String {
    format!(
        "material {}{}\n{}",
        def.name,
        material(&def.spec, "from"),
        material_body(&def.spec, "  ")
    )
}

pub fn emit_solid(solid: &Solid) -> String {
    let mut out = format!("solid {} template={}", solid.name, solid.kind.template());
    match &solid.kind {
        SolidKind::Extrude { shape, depth } => {
            out += &format!(" shape={shape}");
            if let Some(depth) = depth {
                out += &format!(" depth={}", fmt_num(*depth));
            }
        }
        SolidKind::Lathe { shape } => out += &format!(" shape={shape}"),
        SolidKind::Model { src, play } => {
            out += &format!(" src=\"{src}\"");
            if let Some(play) = play {
                if let Some(clip) = &play.clip {
                    out += &format!(" clip=\"{clip}\"");
                }
                if let Some(moment) = play.moment {
                    out += &format!(" moment={}", fmt_num(moment));
                }
            }
        }
        _ => {}
    }
    out += &size(&solid.size);
    if let Some(bevel) = solid.bevel {
        out += &format!(" bevel={}", fmt_num(bevel));
    }
    out += &material(&solid.material, "material");
    out.push('\n');
    out + &material_body(&solid.material, "  ")
}

fn target(target: &Target) -> String {
    match target {
        Target::Thing(name) => name.clone(),
        Target::Point(point) => vector(*point),
    }
}

pub fn emit_world(world: &World) -> String {
    let mut out = format!("world {}", world.name);
    if world.at != (0.0, 0.0) {
        out += &format!(" at={},{}", fmt_num(world.at.0), fmt_num(world.at.1));
    }
    if let Some(size) = world.size {
        out += &format!(" size={size}");
    }
    if let Some(opacity) = world.opacity {
        out += &format!(" opacity={}", fmt_num(opacity));
    }
    if let Some(blend) = world.blend {
        out += &format!(" blend={blend}");
    }
    if let Some(samples) = world.samples {
        out += &format!(" samples={samples}");
    }
    if let Some(exposure) = world.exposure {
        out += &format!(" exposure={}", fmt_num(exposure));
    }
    out.push('\n');

    if let Some(light) = &world.light {
        out += &match &light.source {
            LightSource::Preset(preset) => format!("  light {}", preset.name()),
            LightSource::Photo(src) => format!("  light \"{src}\""),
        };
        for (value, n) in &light.values {
            out += &format!(" {}={}", value.name(), fmt_num(*n));
        }
        out.push('\n');
    }
    match &world.backdrop {
        Some(BackdropSpec::None) => out += "  backdrop none\n",
        Some(BackdropSpec::Sky) => out += "  backdrop sky\n",
        Some(BackdropSpec::Color(color)) => out += &format!("  backdrop {color}\n"),
        None => {}
    }
    if let Some(floor) = &world.floor {
        out += "  floor";
        if floor.shadow_only {
            out += " shadow";
        }
        if floor.height != 0.0 {
            out += &format!(" height={}", fmt_num(floor.height));
        }
        out += &material(&floor.material, "material");
        out.push('\n');
        out += &material_body(&floor.material, "    ");
    }
    for thing in &world.things {
        out += &match &thing.what {
            What::Solid(name) => format!("  place {} solid={name}", thing.name),
            What::Shape(name) => format!("  place {} shape={name}", thing.name),
        };
        match &thing.stand {
            Stand::Base => out += &format!(" at={}", vector(thing.at)),
            Stand::Center => out += &format!(" center={}", vector(thing.at)),
            Stand::On(other) => out += &format!(" on={other} at={}", vector(thing.at)),
        }
        out += &size(&thing.size);
        if thing.scale != 1.0 {
            out += &format!(" scale={}", fmt_num(thing.scale));
        }
        if thing.rotation != [0.0; 3] {
            out += &format!(" rotation={}", triple(thing.rotation));
        }
        if !thing.visible {
            out += " visible=false";
        }
        out += &material(&thing.material, "material");
        out.push('\n');
        out += &material_body(&thing.material, "    ");
    }
    for camera in &world.cameras {
        out += &format!("  camera {}", camera.name);
        if let Some(fit) = &camera.fit {
            out += &format!(" fit={fit}");
        }
        if let Some(from) = camera.from {
            out += &format!(" from={}", vector(from));
        }
        if let Some((right, up)) = camera.orbit {
            out += &format!(" orbit={},{}", fmt_num(right), fmt_num(up));
        }
        for (name, value) in [("look", &camera.look), ("focus", &camera.focus)] {
            if let Some(value) = value {
                out += &format!(" {name}={}", target(value));
            }
        }
        for (name, value) in [
            ("distance", camera.distance),
            ("lens", camera.lens),
            ("aperture", camera.aperture),
            ("roll", camera.roll),
            ("exposure", camera.exposure),
        ] {
            if let Some(value) = value {
                out += &format!(" {name}={}", fmt_num(value));
            }
        }
        out.push('\n');
    }
    out
}

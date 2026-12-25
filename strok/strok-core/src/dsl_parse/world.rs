//! Parsing for `solid`, `material` and `world`.

use std::collections::HashMap;

use super::{
    collect_defined_names, eval_coord, eval_dimension, eval_scalar_l, next_block, parse_err,
    parse_fill, parse_kv_attrs, parse_repeat_header, rewrite_ref, split_top_level,
    split_top_level_dims, strip_enclosing_parens, unquote_string_value, validate_shape_ref, Line,
};
use crate::diagnostics::suggest;
use crate::error::{Result, StrokError};
use crate::expr::Env;
use crate::shape::Operation;
use crate::types::{validate_ident, BlendMode, Color};
use crate::world::model::*;
use crate::world::{materials, Texture, Vec3};

type Attrs = HashMap<String, String>;

const WORLD_KEYS: &[&str] = &["at", "size", "opacity", "blend", "samples", "exposure"];
const WORLD_LINES: &[&str] = &["light", "floor", "backdrop", "place", "camera", "repeat"];
const SOLID_KEYS: &[&str] = &[
    "template", "shape", "src", "clip", "moment", "size", "width", "height", "depth", "radius",
    "bevel",
];
const THING_KEYS: &[&str] = &[
    "solid", "shape", "at", "center", "on", "size", "width", "height", "depth", "radius",
    "rotation", "scale", "visible",
];
const FLOOR_KEYS: &[&str] = &["shadow", "height"];
const CAMERA_KEYS: &[&str] = &[
    "from", "orbit", "distance", "look", "lens", "aperture", "focus", "fit", "roll", "exposure",
];
const MATERIAL_KEYS: &[&str] = &[
    "material",
    "fill",
    "accent",
    "texture",
    "metal",
    "roughness",
    "clear",
    "bend",
    "coat",
    "fuzz",
    "soft",
    "glow",
    "grain",
    "bump",
    "wear",
];

fn wrong(line: &Line, token: usize, message: String, guess: Option<&str>) -> StrokError {
    let mut diagnostic = line.diag(token, message);
    if let Some(guess) = guess {
        diagnostic = diagnostic.with_suggestion(guess);
    }
    StrokError::ParseDiagnostics(vec![diagnostic])
}

/// Where on the line an attribute is, for the caret below an error.
fn token_of(line: &Line, key: &str) -> usize {
    line.tokens
        .iter()
        .position(|t| t == key || t.strip_prefix(key).is_some_and(|r| r.starts_with('=')))
        .unwrap_or(0)
}

/// An attribute that nobody reads is a mistake that would go unnoticed.
pub(super) fn known(line: &Line, attrs: &Attrs, what: &str, keys: &[&[&str]]) -> Result<()> {
    let all: Vec<&str> = keys.concat();
    let mut names: Vec<&String> = attrs.keys().collect();
    names.sort();
    for key in names {
        if !all.contains(&key.as_str()) {
            return Err(wrong(
                line,
                token_of(line, key),
                format!("{what} has no attribute '{key}'"),
                suggest(key, &all),
            ));
        }
    }
    Ok(())
}

fn number(line: &Line, attrs: &Attrs, key: &str, env: &Env) -> Result<Option<f64>> {
    let Some(raw) = attrs.get(key) else {
        return Ok(None);
    };
    let value = eval_scalar_l(line, raw, env)?;
    if !value.is_finite() {
        return Err(parse_err(line, &format!("{key}= is not a number")));
    }
    Ok(Some(value))
}

fn positive(line: &Line, attrs: &Attrs, key: &str, env: &Env) -> Result<Option<f64>> {
    let value = number(line, attrs, key, env)?;
    if value.is_some_and(|v| v <= 0.0) {
        return Err(parse_err(line, &format!("{key}= must be greater than 0")));
    }
    Ok(value)
}

fn vector(line: &Line, key: &str, raw: &str, env: &Env) -> Result<Vec3> {
    let parts = split_top_level(strip_enclosing_parens(raw), ',');
    let [x, y, z] = parts.as_slice() else {
        return Err(parse_err(
            line,
            &format!("{key}= in a world has three numbers, x,y,z, but this is '{raw}'"),
        ));
    };
    let value = [
        eval_scalar_l(line, x, env)?,
        eval_scalar_l(line, y, env)?,
        eval_scalar_l(line, z, env)?,
    ];
    if value.iter().all(|v| v.is_finite()) {
        Ok(value)
    } else {
        Err(parse_err(line, &format!("{key}= is not a position")))
    }
}

/// `true` or `false`, or a number, where 0 is false.
fn visible(line: &Line, raw: &str, env: &Env) -> Result<bool> {
    match raw {
        "true" => Ok(true),
        "false" => Ok(false),
        _ if raw.contains(|c: char| c == '$' || c.is_ascii_digit()) => {
            Ok(eval_scalar_l(line, raw, env)? != 0.0)
        }
        _ => Err(parse_err(
            line,
            &format!(
                "visible= is true or false, or a number that is 0 when it is hidden, not '{raw}'"
            ),
        )),
    }
}

/// One number turns around the upright axis. Three turn around x, y and z.
pub(super) fn turn(line: &Line, raw: &str, env: &Env) -> Result<Vec3> {
    let raw = raw.trim();
    let raw = raw.strip_suffix("deg").unwrap_or(raw);
    if split_top_level(strip_enclosing_parens(raw), ',').len() > 1 {
        vector(line, "rotation", raw, env)
    } else {
        Ok([0.0, eval_scalar_l(line, raw, env)?, 0.0])
    }
}

/// `size=`, or `width=`, `height=`, `depth=` and `radius=`.
fn size(line: &Line, attrs: &Attrs, env: &Env) -> Result<Size> {
    let mut size = Size::default();
    if let Some(raw) = attrs.get("size") {
        let side = |raw: &str| -> Result<Option<f64>> {
            let raw = raw.trim();
            if raw == "auto" {
                return Ok(None);
            }
            let v = eval_scalar_l(line, raw, env)?;
            if v > 0.0 && v.is_finite() {
                Ok(Some(v))
            } else {
                Err(parse_err(line, "size= must be greater than 0"))
            }
        };
        match split_top_level_dims(strip_enclosing_parens(raw)).as_slice() {
            [one] => size.longest = side(one)?,
            [w, h] => {
                size.width = side(w)?;
                size.height = side(h)?;
            }
            [w, h, d] => {
                size.width = side(w)?;
                size.height = side(h)?;
                size.depth = side(d)?;
            }
            _ => return Err(parse_err(line, "size= is one number, WxH or WxHxD")),
        }
    }
    if let Some(r) = positive(line, attrs, "radius", env)? {
        size.width = Some(r * 2.0);
    }
    for (key, side) in [
        ("width", &mut size.width),
        ("height", &mut size.height),
        ("depth", &mut size.depth),
    ] {
        if let Some(v) = positive(line, attrs, key, env)? {
            *side = Some(v);
        }
    }
    if size.sides().iter().any(Option::is_some) {
        size.longest = None;
    }
    Ok(size)
}

/// Material attributes on a line, and `fill` and `accent` lines below it.
/// `base` is the attribute that holds the name of the material.
fn material(
    line: &Line,
    attrs: &Attrs,
    body: &[Line],
    base: &str,
    env: &Env,
) -> Result<MaterialSpec> {
    let mut spec = MaterialSpec::default();
    let mut read = |line: &Line, attrs: &Attrs, base: &str| -> Result<()> {
        if let Some(name) = attrs.get(base) {
            spec.base = Some(name.clone());
        }
        for (key, slot) in [("fill", &mut spec.fill), ("accent", &mut spec.accent)] {
            if let Some(raw) = attrs.get(key) {
                let color = Color::parse(raw).map_err(|e| parse_err(line, &e.to_string()))?;
                *slot = Some(color);
            }
        }
        if let Some(name) = attrs.get("texture") {
            spec.texture = Some(Texture::parse(name).ok_or_else(|| {
                let names: Vec<&str> = Texture::ALL.iter().map(|(_, n)| *n).collect();
                wrong(
                    line,
                    token_of(line, "texture"),
                    format!(
                        "there is no texture '{name}'. Use one of: {}",
                        names.join(", ")
                    ),
                    suggest(name, &names),
                )
            })?);
        }
        for (value, name) in MaterialValue::ALL {
            // On a placed thing, `scale` is the size of the thing itself.
            let name = if *value == MaterialValue::Scale {
                "grain"
            } else {
                name
            };
            if let Some(n) = number(line, attrs, name, env)? {
                spec.values.retain(|(v, _)| v != value);
                spec.values.push((*value, n));
            }
        }
        Ok(())
    };
    read(line, attrs, base)?;

    let mut colors = Vec::new();
    for below in body {
        match below.tokens[0].as_str() {
            "material" => {
                let name = below.tokens.get(1).filter(|t| !t.contains('='));
                let rest = &below.tokens[1 + usize::from(name.is_some())..];
                let mut attrs = parse_kv_attrs(rest);
                known(below, &attrs, "a material", &[MATERIAL_KEYS])?;
                if let Some(name) = name {
                    attrs.insert("material".into(), name.clone());
                }
                read(below, &attrs, "material")?;
            }
            key @ ("fill" | "accent") => {
                if let Operation::Fill(color) = parse_fill(below, env)? {
                    colors.push((key == "fill", color));
                }
            }
            other => {
                return Err(wrong(
                    below,
                    0,
                    format!("'{other}' does not belong here. Use material, fill or accent"),
                    suggest(other, &["material", "fill", "accent"]),
                ))
            }
        }
    }
    for (is_fill, color) in colors {
        if is_fill {
            spec.fill = Some(color);
        } else {
            spec.accent = Some(color);
        }
    }
    Ok(spec)
}

fn name(line: &Line, what: &str) -> Result<String> {
    let name = line
        .tokens
        .get(1)
        .ok_or_else(|| parse_err(line, &format!("a {what} needs a name")))?;
    validate_ident(name).map_err(|e| parse_err(line, &format!("invalid {what} name: {e}")))?;
    Ok(name.clone())
}

/// `material <name> [from=<material>] [fill=…] [roughness=…] …`
pub(super) fn parse_material(line: &Line, body: &[Line], env: &Env) -> Result<MaterialDef> {
    let name = name(line, "material")?;
    let attrs = parse_kv_attrs(&line.tokens[2..]);
    known(
        line,
        &attrs,
        "a material",
        &[&["from"], &MATERIAL_KEYS[1..]],
    )?;
    let spec = material(line, &attrs, body, "from", env)?;
    if materials::named(&name).is_some() && spec.base.as_deref() != Some(&name) {
        return Err(parse_err(
            line,
            &format!("'{name}' is a built-in material. Pick another name for your own"),
        ));
    }
    Ok(MaterialDef { name, spec })
}

/// `solid <name> template=<kind> …`
pub(super) fn parse_solid(line: &Line, body: &[Line], env: &Env) -> Result<Solid> {
    let name = name(line, "solid")?;
    let attrs = parse_kv_attrs(&line.tokens[2..]);
    known(line, &attrs, "a solid", &[SOLID_KEYS, MATERIAL_KEYS])?;
    let shape = attrs.get("shape").cloned();
    if let Some(shape) = &shape {
        validate_shape_ref(line, shape)?;
    }
    let template = match (attrs.get("template"), &shape) {
        (Some(t), _) => t.as_str(),
        (None, Some(_)) => "extrude",
        (None, None) => {
            return Err(parse_err(
                line,
                &format!("a solid needs template=, one of: {}", TEMPLATES.join(", ")),
            ))
        }
    };
    let needs_shape = || {
        shape.clone().ok_or_else(|| {
            parse_err(
                line,
                &format!("template={template} is made from a drawing. Add shape=NAME"),
            )
        })
    };
    let mut dimensions = size(line, &attrs, env)?;
    let kind = match template {
        "extrude" => {
            let depth = match attrs.contains_key("size") {
                true => None,
                false => dimensions.depth.take(),
            };
            SolidKind::Extrude {
                shape: needs_shape()?,
                depth,
            }
        }
        "lathe" => SolidKind::Lathe {
            shape: needs_shape()?,
        },
        "model" => SolidKind::Model {
            src: match attrs.get("src") {
                Some(raw) => unquote_string_value(line, raw)?,
                None => return Err(parse_err(line, "template=model needs src=\"file.glb\"")),
            },
            play: {
                let clip = attrs.get("clip").map(|raw| unquote_string_value(line, raw));
                let clip = clip.transpose()?;
                let moment = number(line, &attrs, "moment", env)?;
                (clip.is_some() || moment.is_some()).then_some(Play { clip, moment })
            },
        },
        other => SolidKind::primitive(other).ok_or_else(|| {
            wrong(
                line,
                token_of(line, "template"),
                format!(
                    "there is no solid template '{other}'. Use one of: {}",
                    TEMPLATES.join(", ")
                ),
                suggest(other, TEMPLATES),
            )
        })?,
    };
    Ok(Solid {
        name,
        kind,
        size: dimensions,
        bevel: number(line, &attrs, "bevel", env)?.map(|b| b.max(0.0)),
        material: material(line, &attrs, body, "material", env)?,
    })
}

/// `world <name> …` and the lines below it.
pub(super) fn parse_world(line: &Line, body: &[Line], env: &Env) -> Result<World> {
    let mut world = World::new(name(line, "world")?);
    let attrs = parse_kv_attrs(&line.tokens[2..]);
    known(line, &attrs, "a world", &[WORLD_KEYS])?;
    if let Some(raw) = attrs.get("at") {
        world.at = eval_coord(line, raw, env)?;
    }
    if let Some(raw) = attrs.get("size") {
        world.size = Some(eval_dimension(line, raw, env)?);
    }
    world.opacity = number(line, &attrs, "opacity", env)?.map(|v| v.clamp(0.0, 1.0));
    if let Some(raw) = attrs.get("blend") {
        world.blend = Some(BlendMode::parse(raw).map_err(|e| parse_err(line, &e.to_string()))?);
    }
    world.samples =
        positive(line, &attrs, "samples", env)?.map(|n| n.round().clamp(1.0, 65536.0) as u32);
    world.exposure = number(line, &attrs, "exposure", env)?;
    add_lines(&mut world, body, env, None)?;
    let mut still = World::new(world.name.clone());
    add_lines(&mut still, body, &env.at_rest(), None)?;
    world.rest = still.things;
    Ok(world)
}

/// Names get the suffix of the turn of a `repeat` that they are in.
struct Turn<'a> {
    suffix: String,
    names: &'a std::collections::HashSet<String>,
}

fn add_lines(world: &mut World, body: &[Line], env: &Env, turn: Option<&Turn<'_>>) -> Result<()> {
    let mut i = 0;
    while i < body.len() {
        let (line, below, next) = next_block(body, i);
        i = next;
        let single = |what: &str, taken: bool| {
            if taken || turn.is_some() {
                Err(parse_err(line, &format!("a world has one {what}")))
            } else {
                Ok(())
            }
        };
        match line.tokens[0].as_str() {
            "light" => {
                single("light", world.light.is_some())?;
                world.light = Some(parse_light(line, env)?);
            }
            "floor" => {
                single("floor", world.floor.is_some())?;
                world.floor = Some(parse_floor(line, below, env)?);
            }
            "backdrop" => {
                single("backdrop", world.backdrop.is_some())?;
                world.backdrop = Some(parse_backdrop(line)?);
            }
            "camera" => {
                let camera = parse_camera(line, env)?;
                if world.cameras.iter().any(|c| c.name == camera.name) {
                    return Err(parse_err(
                        line,
                        &format!("there are two cameras called '{}'", camera.name),
                    ));
                }
                world.cameras.push(camera);
            }
            "place" => {
                let mut thing = parse_thing(line, below, env)?;
                if let Some(turn) = turn {
                    thing.name.push_str(&turn.suffix);
                    if let Stand::On(other) = &mut thing.stand {
                        rewrite_ref(other, turn.names, &turn.suffix);
                    }
                }
                if world.thing(&thing.name).is_some() {
                    return Err(parse_err(
                        line,
                        &format!("there are two things called '{}' in this world", thing.name),
                    ));
                }
                world.things.push(thing);
            }
            "repeat" => {
                let (variable, count) = parse_repeat_header(line, env)?;
                let names = collect_defined_names(below);
                for k in 0..count {
                    let env = env.child(variable.clone(), k as f64);
                    let before = turn.map_or("", |t| t.suffix.as_str());
                    let turn = Turn {
                        suffix: format!("{before}-{k}"),
                        names: &names,
                    };
                    add_lines(world, below, &env, Some(&turn))?;
                }
            }
            other => {
                return Err(wrong(
                    line,
                    0,
                    format!(
                        "a world has no line '{other}'. Use one of: {}",
                        WORLD_LINES.join(", ")
                    ),
                    suggest(other, WORLD_LINES),
                ))
            }
        }
    }
    Ok(())
}

fn parse_light(line: &Line, env: &Env) -> Result<LightSpec> {
    let names: Vec<&str> = LightPreset::ALL.iter().map(|(_, n, _)| *n).collect();
    let name = line.tokens.get(1).map_or("", String::as_str);
    let photo = name.starts_with('"');
    let source = match (photo, LightPreset::parse(name)) {
        (true, _) => LightSource::Photo(unquote_string_value(line, name)?),
        (false, Some(preset)) => LightSource::Preset(preset),
        (false, None) => {
            return Err(wrong(
                line,
                1,
                format!(
                    "there is no light '{name}'. Use one of: {}, or a file such as \"room.hdr\"",
                    names.join(", ")
                ),
                suggest(name, &names),
            ))
        }
    };
    let attrs = parse_kv_attrs(&line.tokens[2..]);
    let own = source.values();
    let keys = LightValue::ALL.iter().filter(|(v, _)| own.contains(v));
    let keys: Vec<&str> = keys.map(|(_, n)| *n).collect();
    let what = match photo {
        true => "a light from a photo".to_string(),
        false => format!("the light '{name}'"),
    };
    known(line, &attrs, &what, &[&keys])?;
    let mut values = Vec::new();
    for (value, key) in LightValue::ALL {
        if let Some(n) = number(line, &attrs, key, env)? {
            values.push((*value, n));
        }
    }
    Ok(LightSpec { source, values })
}

fn parse_floor(line: &Line, body: &[Line], env: &Env) -> Result<FloorSpec> {
    let mut attrs = parse_kv_attrs(&line.tokens[1..]);
    // `floor oak` is short for `floor material=oak`.
    if let Some(name) = line.tokens.get(1) {
        if !name.contains('=') && name != "shadow" {
            attrs.remove(name);
            attrs.insert("material".into(), name.clone());
        }
    }
    known(line, &attrs, "a floor", &[FLOOR_KEYS, MATERIAL_KEYS])?;
    Ok(FloorSpec {
        material: material(line, &attrs, body, "material", env)?,
        height: number(line, &attrs, "height", env)?.unwrap_or(0.0),
        shadow_only: attrs.contains_key("shadow"),
    })
}

fn parse_backdrop(line: &Line) -> Result<BackdropSpec> {
    match line.tokens.get(1).map(String::as_str) {
        Some("none") => Ok(BackdropSpec::None),
        Some("sky") => Ok(BackdropSpec::Sky),
        Some(raw) => match Color::parse(raw) {
            Ok(color @ (Color::Hex(_) | Color::Token(_))) => Ok(BackdropSpec::Color(color)),
            _ => Err(wrong(
                line,
                1,
                format!("a backdrop is none, sky or a color, not '{raw}'"),
                None,
            )),
        },
        None => Err(parse_err(line, "a backdrop is none, sky or a color")),
    }
}

fn parse_thing(line: &Line, body: &[Line], env: &Env) -> Result<ThingSpec> {
    let name = name(line, "place")?;
    let attrs = parse_kv_attrs(&line.tokens[2..]);
    known(
        line,
        &attrs,
        "a place in a world",
        &[THING_KEYS, MATERIAL_KEYS],
    )?;
    let what = match (attrs.get("solid"), attrs.get("shape")) {
        (Some(solid), None) => What::Solid(solid.clone()),
        (None, Some(shape)) => What::Shape(shape.clone()),
        (Some(_), Some(_)) => {
            return Err(parse_err(line, "use solid= or shape= on a place, not both"))
        }
        (None, None) => {
            return Err(parse_err(
                line,
                "a place in a world needs solid= (such as solid=sphere) or shape=",
            ))
        }
    };
    let (What::Solid(reference) | What::Shape(reference)) = &what;
    validate_shape_ref(line, reference)?;
    let at = |key: &str| -> Result<Option<Vec3>> {
        attrs
            .get(key)
            .map(|raw| vector(line, key, raw, env))
            .transpose()
    };
    let (stand, position) = match (attrs.get("on"), at("center")?, at("at")?) {
        (Some(other), None, at) => (Stand::On(other.clone()), at),
        (None, Some(center), None) => (Stand::Center, Some(center)),
        (None, None, at) => (Stand::Base, at),
        _ => {
            return Err(parse_err(
                line,
                "center= cannot be combined with at= or on=",
            ))
        }
    };
    Ok(ThingSpec {
        name,
        what,
        at: position.unwrap_or([0.0; 3]),
        stand,
        size: size(line, &attrs, env)?,
        scale: number(line, &attrs, "scale", env)?.unwrap_or(1.0),
        rotation: match attrs.get("rotation") {
            Some(raw) => turn(line, raw, env)?,
            None => [0.0; 3],
        },
        visible: match attrs.get("visible") {
            Some(raw) => visible(line, raw, env)?,
            None => true,
        },
        material: material(line, &attrs, body, "material", env)?,
    })
}

fn parse_camera(line: &Line, env: &Env) -> Result<CameraSpec> {
    let mut camera = CameraSpec::new(name(line, "camera")?);
    let attrs = parse_kv_attrs(&line.tokens[2..]);
    known(line, &attrs, "a camera", &[CAMERA_KEYS])?;
    let target = |key: &str| -> Result<Option<Target>> {
        let Some(raw) = attrs.get(key) else {
            return Ok(None);
        };
        Ok(Some(if raw.contains(',') {
            Target::Point(vector(line, key, raw, env)?)
        } else {
            Target::Thing(raw.clone())
        }))
    };
    camera.look = target("look")?;
    camera.focus = target("focus")?;
    camera.fit = attrs.get("fit").cloned();
    if let Some(raw) = attrs.get("from") {
        camera.from = Some(vector(line, "from", raw, env)?);
    }
    if let Some(raw) = attrs.get("orbit") {
        camera.orbit = Some(eval_coord(line, raw, env)?);
    }
    camera.distance = positive(line, &attrs, "distance", env)?;
    if camera.from.is_some() && (camera.orbit.is_some() || camera.distance.is_some()) {
        return Err(parse_err(
            line,
            "a camera stands at from=, or goes around with orbit= and distance=",
        ));
    }
    camera.lens = positive(line, &attrs, "lens", env)?;
    camera.aperture = positive(line, &attrs, "aperture", env)?;
    camera.roll = number(line, &attrs, "roll", env)?;
    camera.exposure = number(line, &attrs, "exposure", env)?;
    Ok(camera)
}

/// The value at one end of a timeline track in a world.
pub(super) fn parse_world_value(
    line: &Line,
    prop: WorldProp,
    raw: &str,
    env: &Env,
) -> Result<Vec3> {
    match prop {
        WorldProp::At => vector(line, "at", raw, env),
        WorldProp::Rotation => turn(line, raw, env),
        WorldProp::Visible => Ok([f64::from(u8::from(visible(line, raw, env)?)), 0.0, 0.0]),
        _ => Ok([eval_scalar_l(line, raw, env)?, 0.0, 0.0]),
    }
}

/// The property a timeline track moves: `room.mug at`, `room.light sun`.
pub(super) fn parse_world_prop(line: &Line, thing: &str, raw: &str) -> Result<WorldProp> {
    let (found, names): (Option<WorldProp>, Vec<&str>) = if thing == "light" {
        (
            LightValue::parse(raw).map(WorldProp::Light),
            LightValue::ALL.iter().map(|(_, n)| *n).collect(),
        )
    } else {
        let props = [
            WorldProp::At,
            WorldProp::Rotation,
            WorldProp::Scale,
            WorldProp::Glow,
            WorldProp::Visible,
        ];
        (
            props.into_iter().find(|p| p.name() == raw),
            props.iter().map(|p| p.name()).collect(),
        )
    };
    found.ok_or_else(|| {
        wrong(
            line,
            token_of(line, raw),
            format!(
                "a timeline cannot change '{raw}' here. Use one of: {}",
                names.join(", ")
            ),
            suggest(raw, &names),
        )
    })
}

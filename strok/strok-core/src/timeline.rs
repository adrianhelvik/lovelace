//! Turns what a `timeline` says into plain movements between two values.
//!
//! A line can leave things out: where a movement starts (`moon at -> 40,20`),
//! which things it is about (`dot-*`), and what coming into view means
//! (`title enter rise`). [`settle`] fills in the first two, and [`show`] draws
//! the third.

use std::collections::{BTreeMap, HashSet};

use crate::animate::{
    select_track, AnimProp, AnimValue, CameraProp, CameraValue, Easing, TimeValue, TimelineClock,
    Track, TrackKind,
};
use crate::diagnostics::suggest;
use crate::error::{Result, StrokError};
use crate::scene::{Group, PlacePosition, Scene, SceneNode};
use crate::shape::Operation;
use crate::types::{Color, Dimension};
use crate::world::model::{MaterialValue, World, WorldProp};

/// How something comes into view, or leaves it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Look {
    Fade,
    /// Upward, both in and out.
    Rise,
    /// Downward, both in and out.
    Fall,
    /// From the left side, or out to it.
    Left,
    Right,
    /// Grows from a smaller size.
    Pop,
    /// One letter at a time.
    Type,
}

impl Look {
    pub const ALL: &'static [(Self, &'static str)] = &[
        (Self::Fade, "fade"),
        (Self::Rise, "rise"),
        (Self::Fall, "fall"),
        (Self::Left, "left"),
        (Self::Right, "right"),
        (Self::Pop, "pop"),
        (Self::Type, "type"),
    ];

    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.iter().find(|(_, n)| *n == name).map(|(l, _)| *l)
    }

    pub fn name(self) -> &'static str {
        let found = Self::ALL.iter().find(|(look, _)| *look == self);
        found.map_or("", |(_, name)| name)
    }

    /// The curve it follows when the line has no `ease=`.
    pub fn usual_easing(self, leaves: bool) -> Easing {
        match (self, leaves) {
            (Self::Type, _) => Easing::Linear,
            (Self::Pop, false) => Easing::OutBack,
            (_, false) => Easing::OutCubic,
            (_, true) => Easing::InCubic,
        }
    }

    /// Which way it is from its place while it is out of view, `y` down.
    fn away(self, leaves: bool) -> (f64, f64) {
        match (self, leaves) {
            (Self::Rise, false) | (Self::Fall, true) => (0.0, 1.0),
            (Self::Rise, true) | (Self::Fall, false) => (0.0, -1.0),
            (Self::Left, _) => (-1.0, 0.0),
            (Self::Right, _) => (1.0, 0.0),
            _ => (0.0, 0.0),
        }
    }
}

// ── Moments ───────────────────────────────────────────────────────────

/// Named moments of a timeline, in seconds.
pub type Cues = BTreeMap<String, f64>;

/// Read a time such as `2s`, `4bars`, `drop` or `drop+1beat`.
pub fn moment(
    raw: &str,
    cues: &Cues,
    clock: Option<&TimelineClock>,
    seconds: &dyn Fn(TimeValue) -> f64,
) -> Result<f64> {
    if let Ok(time) = TimeValue::parse(raw) {
        return Ok(seconds(time));
    }
    // A name can have a dash in it, so the whole of it is tried first.
    let named = |name: &str| {
        cues.get(name).copied().or_else(|| {
            let sections = &clock?.sections;
            let (name, nth) = match name.rsplit_once('.') {
                Some((name, nth)) => (name, nth.parse::<usize>().ok()?.checked_sub(1)?),
                None => (name, 0),
            };
            let mut found = sections.iter().filter(|(n, _)| n == name);
            found.nth(nth).map(|(_, start)| *start)
        })
    };
    if let Some(at) = named(raw) {
        return Ok(at);
    }
    if let Some(split) = raw.rfind(['+', '-']).filter(|i| *i > 0) {
        let (start, amount) = (&raw[..split], &raw[split + 1..]);
        if let Ok(amount) = TimeValue::parse(amount) {
            let start = moment(start, cues, clock, seconds)?;
            let sign = if raw[split..].starts_with('-') {
                -1.0
            } else {
                1.0
            };
            return Ok(shift(start, amount, sign, clock, seconds).max(0.0));
        }
    }
    let sections = clock.map_or(&[][..], |c| &c.sections);
    let mut names: Vec<&str> = cues.keys().map(String::as_str).collect();
    names.extend(sections.iter().map(|(name, _)| name.as_str()));
    let mut message = format!("'{raw}' is not a time such as 2s, 3beats or 4bars");
    if names.is_empty() {
        message += &format!(". To give a moment a name, write `cue {raw} 4bars` above");
    } else {
        names.dedup();
        message += &format!(
            ", and no moment has that name. There is {}",
            names.join(", ")
        );
    }
    if let Some(guess) = suggest(raw, &names) {
        message += &format!(" (did you mean '{guess}'?)");
    }
    Err(StrokError::ParseError(message))
}

/// Go forward or backward by a number of beats, whatever the tempo is there.
fn shift(
    start: f64,
    amount: TimeValue,
    sign: f64,
    clock: Option<&TimelineClock>,
    seconds: &dyn Fn(TimeValue) -> f64,
) -> f64 {
    let beats = match (amount, clock) {
        (TimeValue::Beats(beats), Some(_)) => beats,
        (TimeValue::Bars(bars), Some(clock)) => bars * clock.beats_per_bar,
        _ => return start + sign * seconds(amount),
    };
    match clock {
        Some(clock) => {
            let beat = clock.beat_at(start) + sign * beats;
            clock.seconds(TimeValue::Beats(beat.max(0.0)))
        }
        None => start,
    }
}

// ── Movements ─────────────────────────────────────────────────────────

/// Whether `target` is a thing that stands in a world, as `room.mug` is, and
/// not one that is drawn, as `card.title` is.
pub(crate) fn stands_in_world(scene: &Scene, nodes: &[SceneNode], target: &str) -> bool {
    let Some((outer, inner)) = target.split_once('.') else {
        return false;
    };
    match component_of(scene, nodes, outer).and_then(|name| scene.find_component(&name)) {
        Some(component) => stands_in_world(scene, &component.children, inner),
        None => true,
    }
}

/// The component that `card.title` is in, where `card` is the component or one
/// that has been placed.
fn component_of(scene: &Scene, nodes: &[SceneNode], name: &str) -> Option<String> {
    if scene.find_component(name).is_some() {
        return Some(name.to_string());
    }
    match crate::scene::find_node_in(nodes, name) {
        Some(SceneNode::Instance(instance)) => Some(instance.component.clone()),
        _ => None,
    }
}

/// Move the things inside components, and return the movements that are left.
/// `badge.disc` moves the disc in every badge. When `mark` is one badge that
/// has been placed, `mark.disc` moves the disc in that one only.
pub(crate) fn move_insides(scene: &mut Scene, tracks: &[Track], t: f64) -> Result<Vec<Track>> {
    let mut left = Vec::new();
    let mut inside: BTreeMap<String, Vec<Track>> = BTreeMap::new();
    for track in tracks {
        let path = track.kind.path();
        let split = path.as_deref().and_then(|p| p.split_once('.'));
        let found = split.and_then(|(outer, inner)| {
            Some((outer, inner, component_of(scene, &scene.nodes, outer)?))
        });
        let Some((outer, inner, component)) = found else {
            left.push(track.clone());
            continue;
        };
        if component != outer {
            let copy = scene.find_component(&component).cloned();
            if let Some(mut copy) = copy {
                copy.name = outer.to_string();
                scene.components.push(copy);
            }
            let node = holder(&mut scene.nodes, outer);
            let node = node.and_then(|n| n.iter_mut().find(|n| n.name() == Some(outer)));
            if let Some(SceneNode::Instance(instance)) = node {
                instance.component = outer.to_string();
            }
        }
        let mut track = track.clone();
        track.kind = track.kind.with_path(inner);
        inside.entry(outer.to_string()).or_default().push(track);
    }
    for (name, tracks) in inside {
        let Some(i) = scene.components.iter().position(|c| c.name == name) else {
            continue;
        };
        // For a moment the inside of the component is the page.
        let children = std::mem::take(&mut scene.components[i].children);
        let page = std::mem::replace(&mut scene.nodes, children);
        let moved = crate::animate::move_things(scene, &tracks, t);
        scene.components[i].children = std::mem::replace(&mut scene.nodes, page);
        moved.map_err(|e| match e {
            StrokError::ParseError(message) => {
                StrokError::ParseError(format!("inside '{name}', {message}"))
            }
            other => other,
        })?;
    }
    Ok(left)
}

/// Give every movement one target and a value to start from.
pub(crate) fn settle(scene: &Scene, tracks: &[Track]) -> Result<Vec<Track>> {
    let mut all = Vec::with_capacity(tracks.len());
    for track in tracks {
        spread(scene, track, &mut all)?;
    }
    all.sort_by(|a, b| a.start.total_cmp(&b.start));
    for i in 0..all.len() {
        let (before, rest) = all.split_at_mut(i);
        let track = &mut rest[0];
        if track.kind.has_start() {
            continue;
        }
        let earlier: Vec<&Track> = before
            .iter()
            .filter(|t| t.kind.same_channel(&track.kind))
            .collect();
        // It goes on from wherever the one before has come.
        let value = match select_track(&earlier, track.start) {
            Some((from, u)) => from.kind.at(u),
            None => None,
        };
        track.kind = match value {
            Some(value) => track.kind.starting_from(&value),
            None => at_rest(scene, &track.kind)?,
        };
    }
    Ok(all)
}

/// `dot-*` is every dot, and `stagger` lets them go one after another. With a
/// group it is the things inside that do.
fn spread(scene: &Scene, track: &Track, out: &mut Vec<Track>) -> Result<()> {
    let Some(target) = track.kind.target() else {
        out.push(track.clone());
        return Ok(());
    };
    let names: Vec<String> = if let Some((world, thing)) = target.split_once('.') {
        let things = find_world(&scene.nodes, world).map(|w| &w.things);
        let things = things.into_iter().flatten().map(|t| t.name.as_str());
        match thing.contains('*') {
            true => things
                .filter(|t| fits(thing, t))
                .map(|t| format!("{world}.{t}"))
                .collect(),
            false => vec![target.clone()],
        }
    } else if target.contains('*') {
        let mut names = Vec::new();
        crate::scene::visit_nodes(&scene.nodes, &mut |node| {
            if let Some(name) = node.name().filter(|n| fits(&target, n)) {
                names.push(name.to_string());
            }
        });
        names
    } else {
        match scene.find_node(&target) {
            Some(SceneNode::Group(group)) if track.stagger != 0.0 => {
                let children = group.children.iter().filter_map(SceneNode::name);
                children.map(str::to_string).collect()
            }
            _ => vec![target.clone()],
        }
    };
    if names.is_empty() {
        return Err(StrokError::ParseError(format!(
            "the timeline is about '{target}', but nothing has a name like that"
        )));
    }
    // A negative stagger starts with the last one.
    let last = names.len().saturating_sub(1);
    for (i, name) in names.into_iter().enumerate() {
        let turn = if track.stagger < 0.0 { last - i } else { i };
        let wait = track.stagger.abs() * turn as f64;
        out.push(Track {
            start: track.start + wait,
            end: track.end + wait,
            kind: track.kind.aimed_at(&name),
            easing: track.easing,
            stagger: 0.0,
        });
    }
    Ok(())
}

/// Whether a name looks like `pattern`, where `*` can be anything.
fn fits(pattern: &str, name: &str) -> bool {
    match pattern.split_once('*') {
        None => pattern == name,
        Some((start, rest)) => name.strip_prefix(start).is_some_and(|left| {
            (0..=left.len())
                .filter(|i| left.is_char_boundary(*i))
                .any(|i| fits(rest, &left[i..]))
        }),
    }
}

fn find_world<'a>(nodes: &'a [SceneNode], name: &str) -> Option<&'a World> {
    nodes.iter().find_map(|node| match node {
        SceneNode::World(world) if world.name == name => Some(&**world),
        SceneNode::Group(group) => find_world(&group.children, name),
        SceneNode::Frame(frame) => find_world(&frame.children, name),
        _ => None,
    })
}

impl TrackKind {
    /// Everything that says where the thing is, as in `card.room.mug`.
    fn path(&self) -> Option<String> {
        match self {
            Self::NodeProp { target, .. } | Self::Show { target, .. } => Some(target.clone()),
            // The last part is not a component, so it cannot be split off.
            Self::WorldCamera { world, .. } => Some(world.clone()),
            Self::WorldProp { world, .. } => Some(world.clone()),
            _ => None,
        }
    }

    fn with_path(&self, path: &str) -> Self {
        let mut moved = self.clone();
        match &mut moved {
            Self::NodeProp { target, .. } | Self::Show { target, .. } => *target = path.into(),
            Self::WorldCamera { world, .. } | Self::WorldProp { world, .. } => *world = path.into(),
            _ => {}
        }
        moved
    }

    /// What it is about, when that can be one of many.
    fn target(&self) -> Option<String> {
        match self {
            Self::NodeProp { target, .. } | Self::Show { target, .. } => Some(target.clone()),
            Self::WorldProp { world, thing, .. } if !thing.is_empty() => {
                Some(format!("{world}.{thing}"))
            }
            _ => None,
        }
    }

    fn aimed_at(&self, name: &str) -> Self {
        let mut aimed = self.clone();
        match &mut aimed {
            Self::NodeProp { target, .. } | Self::Show { target, .. } => *target = name.into(),
            Self::WorldProp { thing, .. } => {
                *thing = name.split_once('.').map_or(name, |(_, thing)| thing).into();
            }
            _ => {}
        }
        aimed
    }

    fn has_start(&self) -> bool {
        match self {
            Self::Scheme { from, .. }
            | Self::TokenColor { from, .. }
            | Self::WorldCamera { from, .. } => from.is_some(),
            Self::NodeProp { from, .. } => from.is_some(),
            Self::Camera { from, .. } => from.is_some(),
            Self::WorldProp { from, .. } => from.is_some(),
            Self::Show { .. } => true,
        }
    }

    /// Whether two movements change the same thing.
    fn same_channel(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Scheme { .. }, Self::Scheme { .. }) => true,
            (Self::TokenColor { token: a, .. }, Self::TokenColor { token: b, .. }) => a == b,
            (
                Self::NodeProp {
                    target: a, prop: p, ..
                },
                Self::NodeProp {
                    target: b, prop: q, ..
                },
            ) => a == b && p == q,
            (Self::Camera { prop: p, .. }, Self::Camera { prop: q, .. }) => p == q,
            (Self::WorldCamera { world: a, .. }, Self::WorldCamera { world: b, .. }) => a == b,
            (
                Self::WorldProp {
                    world: a,
                    thing: x,
                    prop: p,
                    ..
                },
                Self::WorldProp {
                    world: b,
                    thing: y,
                    prop: q,
                    ..
                },
            ) => a == b && x == y && p == q,
            _ => false,
        }
    }

    /// The same movement, standing still at the value it has reached at `u`.
    fn at(&self, u: f64) -> Option<Self> {
        let mut still = self.clone();
        match &mut still {
            // Between two names there is nothing to start from but the last.
            Self::Scheme { .. } | Self::WorldCamera { .. } => {}
            Self::TokenColor { from, to, .. } => {
                *to = crate::animate::lerp_hex_oklab(from.as_ref()?, to, u);
            }
            Self::NodeProp { from, to, .. } => *to = from.as_ref()?.lerp(to, u),
            Self::Camera { from, to, .. } => *to = from.as_ref()?.lerp(to, u),
            Self::WorldProp { from, to, .. } => {
                let from = (*from)?;
                *to = std::array::from_fn(|i| from[i] + (to[i] - from[i]) * u);
            }
            Self::Show { .. } => return None,
        }
        Some(still)
    }

    /// This movement, starting where `before` ends.
    fn starting_from(&self, before: &Self) -> Self {
        let mut begun = self.clone();
        match (&mut begun, before) {
            (Self::Scheme { from, .. }, Self::Scheme { to, .. })
            | (Self::TokenColor { from, .. }, Self::TokenColor { to, .. })
            | (Self::WorldCamera { from, .. }, Self::WorldCamera { to, .. }) => {
                *from = Some(to.clone());
            }
            (Self::NodeProp { from, .. }, Self::NodeProp { to, .. }) => *from = Some(to.clone()),
            (Self::Camera { from, .. }, Self::Camera { to, .. }) => *from = Some(to.clone()),
            (Self::WorldProp { from, .. }, Self::WorldProp { to, .. }) => *from = Some(*to),
            _ => {}
        }
        begun
    }
}

/// A movement that starts from what the document says without a timeline.
fn at_rest(scene: &Scene, kind: &TrackKind) -> Result<TrackKind> {
    let unknown = |what: String| {
        StrokError::ParseError(format!(
            "the document does not say where {what} starts. Write it before the arrow, as in `1 -> 2`"
        ))
    };
    let mut begun = kind.clone();
    match &mut begun {
        TrackKind::Scheme { from, .. } => *from = Some("base".into()),
        TrackKind::TokenColor { token, from, .. } => {
            let color = scene.palette.resolve(token, None);
            let color = color.filter(|c| c.starts_with('#')).map(str::to_string);
            *from = Some(color.ok_or_else(|| unknown(format!("${token}")))?);
        }
        TrackKind::Camera { prop, from, .. } => {
            let page = scene.document_size;
            *from = Some(match prop {
                CameraProp::View => CameraValue::Rect(0.0, 0.0, page.w, page.h),
                CameraProp::Zoom => CameraValue::Scalar(1.0),
                CameraProp::Pan => CameraValue::Pair(0.0, 0.0),
            });
        }
        TrackKind::NodeProp {
            target, prop, from, ..
        } => {
            let found = scene.find_node(target);
            // The one that applies the movement says what a wrong name could be.
            let Some(node) = found else {
                *from = Some(AnimValue::Scalar(0.0));
                return Ok(begun);
            };
            let value = value_of(scene, node, *prop);
            *from = Some(value.ok_or_else(|| unknown(format!("the {prop} of '{target}'")))?);
        }
        TrackKind::WorldCamera { world, from, to } => {
            let first = find_world(&scene.nodes, world).and_then(|w| w.cameras.first());
            *from = Some(first.map_or_else(|| to.clone(), |c| c.name.clone()));
        }
        TrackKind::WorldProp {
            world,
            thing,
            prop,
            from,
            ..
        } => {
            let found = find_world(&scene.nodes, world);
            let value = match (found, *prop) {
                (None, _) => Some([0.0; 3]),
                (Some(w), WorldProp::Exposure) => Some([w.exposure.unwrap_or(0.0), 0.0, 0.0]),
                (Some(w), WorldProp::Light(which)) => w.light.as_ref().and_then(|light| {
                    let mut values = light.values.iter().rev();
                    values
                        .find(|(v, _)| *v == which)
                        .map(|(_, n)| [*n, 0.0, 0.0])
                }),
                (Some(w), prop) => {
                    let thing = w.things.iter().find(|t| t.name == *thing);
                    thing.map_or(Some([0.0; 3]), |thing| match prop {
                        WorldProp::At => Some(thing.at),
                        WorldProp::Rotation => Some(thing.rotation),
                        WorldProp::Scale => Some([thing.scale, 0.0, 0.0]),
                        _ => {
                            let mut values = thing.material.values.iter().rev();
                            let glow = values.find(|(v, _)| *v == MaterialValue::Glow);
                            Some([glow.map_or(0.0, |(_, n)| *n), 0.0, 0.0])
                        }
                    })
                }
            };
            let name = if thing.is_empty() {
                world.clone()
            } else {
                format!("{world}.{thing}")
            };
            *from = Some(value.ok_or_else(|| unknown(format!("{} of {name}", prop.name())))?);
        }
        TrackKind::Show { .. } => {}
    }
    Ok(begun)
}

fn value_of(scene: &Scene, node: &SceneNode, prop: AnimProp) -> Option<AnimValue> {
    let pair = |(x, y): (f64, f64)| AnimValue::Pair(x, y);
    let sides = |d: Dimension| AnimValue::Pair(d.w, d.h);
    if prop == AnimProp::Offset {
        return Some(AnimValue::Pair(0.0, 0.0));
    }
    let shape = match node {
        SceneNode::Place(p) => scene.find_shape(&p.shape_ref).map(|s| &s.operations[..]),
        _ => None,
    };
    let own = match node {
        SceneNode::Place(p) => &p.overrides[..],
        SceneNode::Boolean(b) => &b.operations[..],
        _ => &[],
    };
    let mut said = own
        .iter()
        .rev()
        .chain(shape.unwrap_or_default().iter().rev());
    let color = |color: Option<&Color>| match color? {
        Color::Hex(hex) => Some(AnimValue::Color(hex.clone())),
        Color::Token(name) => {
            let hex = scene.palette.resolve(name, None)?;
            hex.starts_with('#')
                .then(|| AnimValue::Color(hex.to_string()))
        }
        _ => None,
    };
    match (prop, node) {
        (AnimProp::Opacity, SceneNode::Group(g)) => {
            Some(AnimValue::Scalar(g.opacity.unwrap_or(1.0)))
        }
        (AnimProp::Opacity, SceneNode::Frame(f)) => {
            Some(AnimValue::Scalar(f.opacity.unwrap_or(1.0)))
        }
        (AnimProp::Opacity, SceneNode::World(w)) => {
            Some(AnimValue::Scalar(w.opacity.unwrap_or(1.0)))
        }
        (AnimProp::Opacity, _) => {
            let found = said.find_map(|op| match op {
                Operation::Opacity(a) => Some(a.0),
                _ => None,
            });
            Some(AnimValue::Scalar(found.unwrap_or(1.0)))
        }
        (AnimProp::Blur, _) => {
            let found = said.find_map(|op| match op {
                Operation::Blur(r) => Some(*r),
                _ => None,
            });
            Some(AnimValue::Scalar(found.unwrap_or(0.0)))
        }
        (AnimProp::Fill, SceneNode::Frame(f)) => color(f.fill.as_ref()),
        (AnimProp::Fill, _) => color(said.find_map(|op| match op {
            Operation::Fill(c) => Some(c),
            _ => None,
        })),
        (AnimProp::Stroke, _) => color(said.find_map(|op| match op {
            Operation::Stroke(c) => Some(c),
            _ => None,
        })),
        (AnimProp::At, SceneNode::Place(p)) => match p.position {
            PlacePosition::At(x, y) => Some(AnimValue::Pair(x, y)),
            _ => None,
        },
        (AnimProp::At, SceneNode::Group(g)) => Some(pair(g.position.unwrap_or_default())),
        (AnimProp::At, SceneNode::Frame(f)) => Some(pair(f.position.unwrap_or_default())),
        (AnimProp::At, SceneNode::Instance(i)) => Some(pair(i.position.unwrap_or_default())),
        (AnimProp::At, SceneNode::World(w)) => Some(pair(w.at)),
        (AnimProp::Size, SceneNode::Place(p)) => p.size.map(sides),
        (AnimProp::Size, SceneNode::Frame(f)) => f.size.map(sides),
        (AnimProp::Size, SceneNode::World(w)) => Some(sides(w.size.unwrap_or(scene.document_size))),
        (AnimProp::Scale, SceneNode::Group(g)) => Some(pair(g.scale.unwrap_or((1.0, 1.0)))),
        (AnimProp::Scale, _) => Some(AnimValue::Scalar(1.0)),
        (AnimProp::Rotation, SceneNode::Place(p)) => {
            Some(AnimValue::Scalar(p.rotation.map_or(0.0, |r| r.0)))
        }
        (AnimProp::Rotation, SceneNode::Group(g)) => {
            Some(AnimValue::Scalar(g.rotation.map_or(0.0, |r| r.0)))
        }
        (AnimProp::Rotation, SceneNode::Instance(_)) => Some(AnimValue::Scalar(0.0)),
        _ => None,
    }
}

// ── Coming into view ──────────────────────────────────────────────────

/// Draw everything that is on its way into or out of view at `t`.
pub(crate) fn show(scene: &mut Scene, tracks: &[Track], t: f64) -> Result<()> {
    let mut done = HashSet::new();
    for track in tracks {
        let TrackKind::Show { target, .. } = &track.kind else {
            continue;
        };
        if !done.insert(target.clone()) {
            continue;
        }
        let same: Vec<&Track> = tracks
            .iter()
            .filter(|t| matches!(&t.kind, TrackKind::Show { target: other, .. } if other == target))
            .collect();
        let Some((now, u)) = select_track(&same, t) else {
            continue;
        };
        let TrackKind::Show {
            look, by, leaves, ..
        } = now.kind
        else {
            continue;
        };
        let scene_ = Showing {
            look,
            by,
            leaves,
            seen: if leaves { 1.0 - u } else { u },
        };
        match target.split_once('.') {
            Some((world, thing)) => scene_.thing(scene, world, thing)?,
            None => scene_.node(scene, target)?,
        }
    }
    Ok(())
}

/// Something that is partly in view: `seen` is 0 when it is gone and 1 when it
/// has arrived. It can go a little past 1 when it bounces.
struct Showing {
    look: Look,
    by: Option<f64>,
    leaves: bool,
    seen: f64,
}

impl Showing {
    fn node(&self, scene: &mut Scene, target: &str) -> Result<()> {
        let page = scene.clone();
        let Some(siblings) = holder(&mut scene.nodes, target) else {
            let mut names = Vec::new();
            crate::scene::visit_nodes(&page.nodes, &mut |n| {
                names.extend(n.name().map(str::to_string))
            });
            let names: Vec<&str> = names.iter().map(String::as_str).collect();
            let mut message = format!("the timeline shows '{target}', which does not exist");
            if let Some(guess) = suggest(target, &names) {
                message += &format!(" (did you mean '{guess}'?)");
            }
            return Err(StrokError::ParseError(message));
        };
        let Some(i) = siblings.iter().position(|n| n.name() == Some(target)) else {
            return Ok(());
        };
        if self.look == Look::Type {
            return self.letters(&page, &mut siblings[i], target);
        }
        if (self.seen - 1.0).abs() < 1e-9 {
            return Ok(());
        }
        let (x, y) = self.look.away(self.leaves);
        let far = self.by.unwrap_or(page.document_size.h * 0.06) * (1.0 - self.seen);
        let mut position = (x * far, y * far);
        let mut scale = None;
        if self.look == Look::Pop {
            // Around its own middle, as seen among the things beside it.
            let beside = Scene {
                nodes: siblings.clone(),
                ..page
            };
            let boxes = crate::resolve::element_bboxes(&beside);
            let size = 0.6 + 0.4 * self.seen;
            if let Some((x0, y0, x1, y1)) = boxes.get(target) {
                position = (
                    (x0 + x1) / 2.0 * (1.0 - size),
                    (y0 + y1) / 2.0 * (1.0 - size),
                );
            }
            scale = Some((size, size));
        }
        // It is solid well before it stops moving.
        let quick = if self.look == Look::Fade { 1.0 } else { 1.6 };
        let node = siblings.remove(i);
        siblings.insert(
            i,
            SceneNode::Group(Group {
                name: format!("{target}-view"),
                children: vec![node],
                position: Some(position),
                scale,
                rotation: None,
                flip: None,
                skew: None,
                clip: None,
                mask: None,
                opacity: Some((self.seen * quick).clamp(0.0, 1.0)),
                blend: None,
            }),
        );
        Ok(())
    }

    fn letters(&self, page: &Scene, node: &mut SceneNode, target: &str) -> Result<()> {
        let text = match node {
            SceneNode::Place(place) => {
                let own = place.overrides.iter().rev().find_map(|op| match op {
                    Operation::Content(text) => Some(text.clone()),
                    _ => None,
                });
                let shape = page.find_shape(&place.shape_ref);
                let text = own.or_else(|| Some(shape?.content()?.to_string()));
                text.map(|text| (place, text))
            }
            _ => None,
        };
        let Some((place, text)) = text else {
            return Err(StrokError::ParseError(format!(
                "'{target}' cannot enter with `type`, because it is not a text"
            )));
        };
        let count = text.chars().count() as f64;
        let shown = (count * self.seen.clamp(0.0, 1.0) + 1e-6).floor() as usize;
        let text = text.chars().take(shown).collect();
        place
            .overrides
            .retain(|op| !matches!(op, Operation::Content(_)));
        place.overrides.push(Operation::Content(text));
        Ok(())
    }

    fn thing(&self, scene: &mut Scene, world: &str, thing: &str) -> Result<()> {
        if matches!(self.look, Look::Fade | Look::Type) {
            return Err(StrokError::ParseError(format!(
                "'{world}.{thing}' is solid, so it cannot {}. Use pop, rise, fall, left or right",
                self.look.name()
            )));
        }
        let missing = || {
            StrokError::ParseError(format!(
                "the timeline shows '{world}.{thing}', which does not exist"
            ))
        };
        let world = crate::animate::world_mut(&mut scene.nodes, world).ok_or_else(missing)?;
        let found = world.things.iter_mut().find(|t| t.name == thing);
        let found = found.ok_or_else(missing)?;
        if self.seen <= 1e-6 {
            // As good as nothing, and other things can still stand on it.
            found.scale *= 1e-6;
        } else if self.look == Look::Pop {
            found.scale *= self.seen;
        } else {
            let (x, y) = self.look.away(self.leaves);
            let far = self.by.unwrap_or(1.0) * (1.0 - self.seen);
            found.at[0] += x * far;
            found.at[1] -= y * far;
        }
        Ok(())
    }
}

/// The list that a node is in.
fn holder<'a>(nodes: &'a mut Vec<SceneNode>, name: &str) -> Option<&'a mut Vec<SceneNode>> {
    if nodes.iter().any(|n| n.name() == Some(name)) {
        return Some(nodes);
    }
    nodes.iter_mut().find_map(|node| match node {
        SceneNode::Group(group) => holder(&mut group.children, name),
        SceneNode::Frame(frame) => holder(&mut frame.children, name),
        _ => None,
    })
}

//! Turns what a `timeline` says into plain movements between two values.
//!
//! A line can leave things out: where a movement starts (`moon at -> 40,20`),
//! which things it is about (`dot-*`), and what coming into view means
//! (`title enter rise`). [`settle`] fills in the first two, and [`show`] draws
//! the third.

use std::borrow::Cow;
use std::collections::{BTreeMap, HashSet};

use crate::animate::{
    select_track, AnimProp, AnimValue, CameraProp, CameraValue, Easing, TimeValue, TimelineClock,
    Track, TrackKind,
};
use crate::diagnostics::suggest;
use crate::error::{Result, StrokError};
use crate::scene::{Component, Frame, Group, Instance, PlacePosition, Scene, SceneNode};
use crate::shape::Operation;
use crate::types::{Color, Dimension};
use crate::world::model::{MaterialValue, ThingSpec, What, World, WorldProp};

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

/// The identifier of a section, which is the one that the text of a song has:
/// `"Big Drop"` is `big_drop`, and `"2"` is `section_2`.
fn section_ident(name: &str) -> String {
    let mut ident = String::new();
    for c in name.chars().flat_map(char::to_lowercase) {
        if c.is_alphanumeric() {
            ident.push(c);
        } else if !ident.ends_with('_') && !ident.is_empty() {
            ident.push('_');
        }
    }
    let ident = ident.trim_end_matches('_');
    match ident.chars().next() {
        None => "untitled_section".into(),
        Some(c) if c.is_ascii_digit() => format!("section_{ident}"),
        Some(_) => ident.into(),
    }
}

/// What to write in a timeline for a section: its name, or else its identifier.
fn section_moment(name: &str) -> Cow<'_, str> {
    let plain = |c: char| c.is_alphanumeric() || c == '_' || c == '-';
    if !name.is_empty() && name.chars().all(plain) && TimeValue::parse(name).is_err() {
        Cow::Borrowed(name)
    } else {
        Cow::Owned(section_ident(name))
    }
}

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
            let as_written = sections.iter().any(|(n, _)| n == name);
            let mut found = sections.iter().filter(|(n, _)| match as_written {
                true => n == name,
                false => section_ident(n) == name,
            });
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
            return Ok(shift(start, amount, sign, clock, seconds));
        }
    }
    let sections = clock.map_or(&[][..], |c| &c.sections);
    let sections: Vec<_> = sections
        .iter()
        .map(|(name, _)| section_moment(name))
        .collect();
    let mut names: Vec<&str> = cues.keys().map(String::as_str).collect();
    names.extend(sections.iter().map(|name| name.as_ref()));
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
            clock.seconds(TimeValue::Beats(beat))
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
    let component = match find_instance(nodes, outer) {
        Some(instance) => scene.find_component(&instance.component),
        None => scene.find_component(outer),
    };
    match component {
        Some(component) => stands_in_world(scene, &component.children, inner),
        // A name that nothing has is most likely a misspelled world.
        None => find_world(nodes, outer).is_some() || !scene.worlds().is_empty(),
    }
}

fn find_instance<'a>(nodes: &'a [SceneNode], name: &str) -> Option<&'a Instance> {
    match crate::scene::find_node_in(nodes, name) {
        Some(SceneNode::Instance(instance)) => Some(instance),
        _ => None,
    }
}

/// The components before anything has moved, and what the timeline says about
/// each of them by its own name.
pub(crate) struct Whole {
    components: Vec<Component>,
    shared: BTreeMap<String, Vec<Track>>,
}

impl Whole {
    pub(crate) fn of(scene: &Scene, tracks: &[Track]) -> Self {
        let mut shared: BTreeMap<String, Vec<Track>> = BTreeMap::new();
        for track in tracks {
            if let Some((outer, inner)) = track.kind.steps() {
                if scene.find_component(&outer).is_some() {
                    let track = track.inside(&inner);
                    shared.entry(outer).or_default().push(track);
                }
            }
        }
        Self {
            components: scene.components.clone(),
            shared,
        }
    }
}

/// Move the things inside components, and return the movements that are left.
/// `badge.disc` moves the disc in every badge. When `mark` is one badge that
/// has been placed, `mark.disc` moves the disc in that one only.
pub(crate) fn move_insides(
    scene: &mut Scene,
    tracks: &[Track],
    t: f64,
    whole: &Whole,
    inside: &str,
) -> Result<Vec<Track>> {
    let on_page = inside.is_empty();
    let mut left = Vec::new();
    let mut copies: BTreeMap<String, Vec<Track>> = BTreeMap::new();
    for track in tracks {
        if let Some(children) = each_in_instance(scene, track) {
            for (name, track) in children {
                copies.entry(name).or_default().push(track);
            }
            continue;
        }
        match track.kind.steps() {
            Some((outer, _)) if on_page && whole.shared.contains_key(&outer) => {}
            Some((outer, inner)) if find_instance(&scene.nodes, &outer).is_some() => {
                copies.entry(outer).or_default().push(track.inside(&inner));
            }
            _ => left.push(track.clone()),
        }
    }
    if on_page {
        for (name, tracks) in &whole.shared {
            move_component(scene, name, tracks, t, whole, name)?;
        }
    }
    for (name, own) in copies {
        let node = holder(&mut scene.nodes, &name);
        let node = node.and_then(|n| n.iter_mut().find(|n| n.name() == Some(&name)));
        let Some(SceneNode::Instance(instance)) = node else {
            continue;
        };
        let kind = instance.component.clone();
        // A component that is inside itself has no end, and drawing it says so.
        let mut around = inside.split('/').filter_map(|step| step.rsplit(':').next());
        if around.any(|step| step == kind) {
            continue;
        }
        let copy = format!("{inside}/{name}:{kind}");
        instance.component.clone_from(&copy);
        // What is said about every copy is said about this one as well.
        let shared = whole.shared.get(&kind).into_iter().flatten();
        let tracks: Vec<Track> = shared.cloned().chain(own).collect();
        let original = whole.components.iter().find(|c| c.name == kind);
        scene.components.extend(original.map(|original| Component {
            name: copy.clone(),
            ..original.clone()
        }));
        move_component(scene, &copy, &tracks, t, whole, &name)?;
    }
    Ok(left)
}

fn move_component(
    scene: &mut Scene,
    component: &str,
    tracks: &[Track],
    t: f64,
    whole: &Whole,
    known_as: &str,
) -> Result<()> {
    let Some(i) = scene.components.iter().position(|c| c.name == component) else {
        return Ok(());
    };
    // For a moment the inside of the component is the page.
    let children = std::mem::take(&mut scene.components[i].children);
    let page = std::mem::replace(&mut scene.nodes, children);
    let moved = crate::animate::move_things(scene, tracks, t, whole, component);
    scene.components[i].children = std::mem::replace(&mut scene.nodes, page);
    match moved {
        Ok(_) => Ok(()),
        Err(StrokError::ParseError(message)) => Err(StrokError::ParseError(format!(
            "inside '{known_as}', {message}"
        ))),
        Err(other) => Err(other),
    }
}

/// With `stagger`, a line about a placed component is about the things in it.
fn each_in_instance(scene: &Scene, track: &Track) -> Option<Vec<(String, Track)>> {
    let target = track.kind.target().filter(|_| track.stagger != 0.0)?;
    let instance = find_instance(&scene.nodes, &target)?;
    let component = scene.find_component(&instance.component)?;
    let children = component.children.iter().filter_map(SceneNode::name);
    let names: Vec<String> = children.map(str::to_string).collect();
    let tracks = in_line(track, &names).into_iter();
    Some(tracks.map(|track| (target.clone(), track)).collect())
}

/// The same movement for each of `names`, one after another. A negative
/// stagger starts with the last one.
fn in_line(track: &Track, names: &[String]) -> Vec<Track> {
    let last = names.len().saturating_sub(1);
    let turns = names.iter().enumerate().map(|(i, name)| {
        let turn = if track.stagger < 0.0 { last - i } else { i };
        let wait = track.stagger.abs() * turn as f64;
        Track {
            start: track.start + wait,
            end: track.end + wait,
            kind: track.kind.aimed_at(name),
            stagger: 0.0,
            ..track.clone()
        }
    });
    turns.collect()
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
            Some((from, u)) if from.end > track.start + 1e-9 => {
                if let TrackKind::Scheme { to, .. } | TrackKind::WorldCamera { to, .. } = &from.kind
                {
                    return Err(StrokError::ParseError(format!(
                        "the timeline is still on its way to '{to}' when `-> {}` starts at {}. \
                         Start it when that has ended",
                        track.kind.last_name(),
                        crate::animate::format_time_secs(track.start)
                    )));
                }
                from.kind.at(u)
            }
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
            Some(
                SceneNode::Group(Group { children, .. }) | SceneNode::Frame(Frame { children, .. }),
            ) if track.stagger != 0.0 => {
                let children = children.iter().filter_map(SceneNode::name);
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
    out.extend(in_line(track, &names));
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

impl Track {
    /// The same movement, for someone who already stands one step further in.
    fn inside(&self, path: &str) -> Self {
        let mut moved = self.clone();
        match &mut moved.kind {
            TrackKind::NodeProp { target, .. } | TrackKind::Show { target, .. } => {
                *target = path.into();
            }
            TrackKind::WorldCamera { world, .. } | TrackKind::WorldProp { world, .. } => {
                *world = path.into();
            }
            _ => {}
        }
        moved
    }
}

impl TrackKind {
    /// Where the thing is, one step at a time: `card` and `room.mug`. None when
    /// there is no step in from here, as for `room.mug` itself.
    fn steps(&self) -> Option<(String, String)> {
        let path = match self {
            Self::NodeProp { target, .. } | Self::Show { target, .. } => target,
            Self::WorldCamera { world, .. } | Self::WorldProp { world, .. } => world,
            _ => return None,
        };
        let (outer, inner) = path.split_once('.')?;
        Some((outer.to_string(), inner.to_string()))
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

    fn last_name(&self) -> &str {
        match self {
            Self::Scheme { to, .. } | Self::WorldCamera { to, .. } => to,
            _ => "",
        }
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
            Self::WorldProp { prop, from, to, .. } => *to = prop.between((*from)?, *to, u),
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
                        WorldProp::Visible => Some([f64::from(u8::from(thing.visible)), 0.0, 0.0]),
                        _ => Some([glow_of(scene, thing), 0.0, 0.0]),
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

/// How much light a thing gives off, from the nearest place that says so: the
/// thing itself, its solid, or the materials they are made of.
fn glow_of(scene: &Scene, thing: &ThingSpec) -> f64 {
    let solid = match &thing.what {
        What::Solid(name) => scene.solids.iter().find(|s| s.name == *name),
        What::Shape(_) => None,
    };
    let mut spec = Some(&thing.material);
    let mut below = solid.map(|s| &s.material);
    for _ in 0..16 {
        let Some(now) = spec else { break };
        let mut values = now.values.iter().rev();
        if let Some((_, glow)) = values.find(|(v, _)| *v == MaterialValue::Glow) {
            return *glow;
        }
        spec = match &now.base {
            Some(name) => {
                below = None;
                scene
                    .materials
                    .iter()
                    .find(|m| m.name == *name)
                    .map(|m| &m.spec)
            }
            None => below.take(),
        };
    }
    0.0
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
            if let Some(whole) = page.nodes.iter().find_map(|n| boolean_with(n, target)) {
                return Err(StrokError::ParseError(format!(
                    "'{target}' is a part of '{whole}', which enters and leaves as a whole"
                )));
            }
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
            // Around its own middle, as measured from what it is in.
            let mut page = page;
            stand_still(&mut page.nodes, target);
            let boxes = crate::resolve::element_bboxes(&page);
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
            // As low as nothing, for the things that stand on it.
            found.scale *= 1e-6;
            found.visible = false;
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

/// Take away what moves and turns the things around `name`, so that its box is
/// told in the coordinates it was written in. True when it is in `nodes`.
fn stand_still(nodes: &mut [SceneNode], name: &str) -> bool {
    nodes.iter_mut().any(|node| {
        if node.name() == Some(name) {
            return true;
        }
        match node {
            SceneNode::Group(group) => {
                let around = stand_still(&mut group.children, name);
                if around {
                    (group.position, group.scale) = (None, None);
                    (group.rotation, group.flip, group.skew) = (None, None, None);
                }
                around
            }
            SceneNode::Frame(frame) => {
                let around = stand_still(&mut frame.children, name);
                if around {
                    frame.position = None;
                }
                around
            }
            _ => false,
        }
    })
}

/// The boolean that `name` is a part of.
fn boolean_with(node: &SceneNode, name: &str) -> Option<String> {
    let inside = |nodes: &[SceneNode]| nodes.iter().find_map(|n| boolean_with(n, name));
    match node {
        SceneNode::Boolean(b) => crate::scene::find_node_in(&b.children, name)
            .is_some()
            .then(|| b.name.clone()),
        SceneNode::Group(group) => inside(&group.children),
        SceneNode::Frame(frame) => inside(&frame.children),
        _ => None,
    }
}

//! Resolve directions after pronunciation has settled, then overlay the
//! resulting curves on the singer's performance targets.

use std::{cmp::Ordering, collections::BTreeMap};

use super::landmarks::Landmarks;
use super::notation::{
    Anchor, Control, Keyframe, Lane, Movement, Notation, Point, Position, Scope, Shape,
};
use super::{phone_index, SAMPLE_RATE};

/// Targets in written units, before phonation, pitch and loudness rendering.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Targets {
    pub sung: f32,
    pub bend: f32,
    pub gain: f32,
    pub vibrato: f32,
    pub vibrato_rate: f32,
    pub breath: f32,
    pub roughness: f32,
    pub tension: f32,
    pub metal: f32,
    pub density: f32,
    pub twang: f32,
}

impl Targets {
    fn value(&mut self, control: Control) -> &mut f32 {
        match control {
            Control::Sung => &mut self.sung,
            Control::Bend => &mut self.bend,
            Control::Gain => &mut self.gain,
            Control::Vibrato => &mut self.vibrato,
            Control::VibratoRate => &mut self.vibrato_rate,
            Control::Breath => &mut self.breath,
            Control::Roughness => &mut self.roughness,
            Control::Tension => &mut self.tension,
            Control::Metal => &mut self.metal,
            Control::Density => &mut self.density,
            Control::Twang => &mut self.twang,
        }
    }
}

/// The resolved span and control knots on the 24 kHz sample clock.
#[derive(Clone, Debug, PartialEq)]
pub struct ResolvedMovement {
    pub source: String,
    pub scope: Scope,
    pub gesture: Option<String>,
    pub strength: f32,
    pub smooth: bool,
    pub start: usize,
    /// The first sample outside the span.
    pub end: usize,
    pub controls: Vec<ResolvedControl>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ResolvedControl {
    pub control: Control,
    /// Whether the score used the relative assignment operator.
    pub relative: bool,
    pub knots: Vec<usize>,
}

pub(super) fn apply(
    notation: &Notation,
    timing: &Landmarks,
    frames: &mut [Targets],
    step: usize,
    notices: &mut Vec<String>,
) -> Result<Vec<ResolvedMovement>, String> {
    let mut movements = Vec::with_capacity(notation.movements.len());
    for movement in &notation.movements {
        let direction = Direction::resolve(movement, notation, timing)
            .map_err(|error| format!("{}: {error}", movement.source))?;
        movements.push(direction);
    }

    let mut controls = BTreeMap::<Control, [Vec<&Direction<'_>>; 6]>::new();
    for direction in &movements {
        if direction.movement.strength > 0.0 {
            for &control in direction.curves.keys() {
                controls.entry(control).or_default()[direction.layer()].push(direction);
            }
        }
    }
    for (&control, layers) in &mut controls {
        for layer in layers {
            layer.sort_unstable_by(|a, b| order(control, a, b));
            check_overlap(control, layer)?;
        }
    }
    for (control, layers) in controls {
        apply_control(control, &layers, timing, frames, step, notices);
    }
    Ok(movements.iter().map(Direction::inspection).collect())
}

/// Scope and operator are independent: each scope gives reusable gestures a
/// shared view of the underlying curve, then gives the direct edits that view.
struct Direction<'a> {
    movement: &'a Movement,
    start: usize,
    end: usize,
    curves: BTreeMap<Control, Curve>,
}

impl<'a> Direction<'a> {
    fn resolve(
        movement: &'a Movement,
        notation: &Notation,
        timing: &Landmarks,
    ) -> Result<Self, String> {
        if !(0.0..=1.0).contains(&movement.strength) {
            return Err("gesture strength must be between 0 and 1".into());
        }
        let scope = match movement.scope {
            Scope::Phrase => Clock::Phrase,
            Scope::Row(row) | Scope::Local(row) => Clock::Row(row),
        };
        let start = scope.resolve(&movement.start, notation, timing)?;
        let end = scope.resolve(&movement.end, notation, timing)?;
        if start >= end {
            return Err(
                if movement.start.anchor == Anchor::Coda
                    && movement.end.anchor == Anchor::End
                    && movement.start.row == movement.end.row
                    && movement.start.offset == 0.0
                    && movement.end.offset == 0.0
                    && start == end
                {
                    "the closing-consonant span is empty; use an offset from end to edit an open syllable"
                    .into()
                } else {
                    "movement span must have positive duration".into()
                },
            );
        }
        if let Clock::Row(row) = scope {
            let row = &timing.rows[row];
            if start < row.start || end > row.end {
                return Err("movement span must fit within its row's actual start and end".into());
            }
        }
        let clock = if movement.gesture.is_some() {
            Clock::Gesture { start, end }
        } else {
            scope
        };
        let curves = match &movement.shape {
            Shape::Lanes(lanes) => resolve_lanes(lanes, start, end)?,
            Shape::Frames(frames) => {
                resolve_keyframes(frames, start, end, clock, notation, timing)?
            }
        };
        if curves.is_empty() {
            return Err("movement needs a control assignment".into());
        }
        Ok(Self {
            movement,
            start,
            end,
            curves,
        })
    }

    fn layer(&self) -> usize {
        let scope = match self.movement.scope {
            Scope::Phrase => 0,
            Scope::Row(_) => 1,
            Scope::Local(_) => 2,
        };
        2 * scope + usize::from(self.movement.gesture.is_none())
    }

    fn inspection(&self) -> ResolvedMovement {
        ResolvedMovement {
            source: self.movement.source.clone(),
            scope: self.movement.scope,
            gesture: self.movement.gesture.clone(),
            strength: self.movement.strength,
            smooth: self.movement.smooth,
            start: self.start,
            end: self.end,
            controls: self
                .curves
                .iter()
                .map(|(&control, curve)| ResolvedControl {
                    control,
                    relative: curve.relative,
                    knots: curve.knots.iter().map(|knot| knot.sample).collect(),
                })
                .collect(),
        }
    }
}

#[derive(Clone, Copy)]
enum Clock {
    Phrase,
    Row(usize),
    Gesture { start: usize, end: usize },
}

impl Clock {
    fn resolve(
        self,
        point: &Point,
        notation: &Notation,
        timing: &Landmarks,
    ) -> Result<usize, String> {
        use Anchor::{
            Beat, Coda, End, NamedNote, Note, Offglide, PhoneEnd, PhoneStart, Start, Vowel,
        };

        let (row, start, end) = match (self, &point.row) {
            (Self::Phrase, None) => (None, 0, timing.samples),
            (Self::Phrase, Some(label)) => {
                let row = notation
                    .rows
                    .iter()
                    .position(|row| row.label.as_ref() == Some(label))
                    .ok_or_else(|| format!("the phrase has no row named @{label}"))?;
                (Some(row), 0, timing.samples)
            }
            (Self::Row(row), None) => (Some(row), 0, timing.samples),
            (Self::Gesture { start, end }, None) => (None, start, end),
            (Self::Row(_), Some(_)) => {
                return Err("qualified row anchors belong in phrase spans".into())
            }
            (Self::Gesture { .. }, Some(_)) => {
                return Err("a gesture may only anchor to start and end".into())
            }
        };
        let base = if let Some(index) = row {
            let row = timing
                .rows
                .get(index)
                .ok_or_else(|| format!("no timing for row {index}"))?;
            if row.ipa.is_empty() && !matches!(point.anchor, Start | End) {
                return Err("a rest or inhale exposes only start and end".into());
            }
            match &point.anchor {
                Start => row.start,
                End => row.end,
                Beat => row.beat,
                Vowel => row
                    .vowel
                    .ok_or("vowel needs a single vowel nucleus in this row")?,
                Offglide => row.offglide.ok_or(
                    "offglide needs a single diphthong nucleus with an explicit offglide duration",
                )?,
                Coda => row
                    .coda
                    .ok_or("coda needs a single vowel nucleus in this row")?,
                Note(index) => *row
                    .notes
                    .get(*index)
                    .ok_or_else(|| format!("the row has no note({index})"))?,
                NamedNote(label) => {
                    let index = notation
                        .rows
                        .get(index)
                        .and_then(|row| row.labels.iter().find(|(name, _)| name == label))
                        .map(|(_, index)| *index)
                        .ok_or_else(|| format!("the row has no note named @{label}"))?;
                    *row.notes
                        .get(index)
                        .ok_or_else(|| format!("no timing for note @{label}"))?
                }
                PhoneStart(selector) | PhoneEnd(selector) => {
                    let index = phone_index(&row.ipa, selector)?;
                    let phone = row
                        .phones
                        .get(index)
                        .ok_or_else(|| format!("no timing for phone({index})"))?;
                    if matches!(point.anchor, PhoneStart(_)) {
                        phone.start
                    } else {
                        phone.end
                    }
                }
            }
        } else {
            match point.anchor {
                Start => start,
                End => end,
                _ if matches!(self, Self::Gesture { .. }) => {
                    return Err("a gesture may only anchor to start and end".into());
                }
                _ => return Err("phrase anchors need a row label, start or end".into()),
            }
        };
        let sample = (base as f64 + point.offset * f64::from(SAMPLE_RATE)).round();
        if !(0.0..=timing.samples as f64).contains(&sample) {
            return Err("anchor offset falls outside the performed phrase".into());
        }
        Ok(sample as usize)
    }
}

fn fraction(start: usize, end: usize, amount: f64) -> usize {
    start + ((end - start) as f64 * amount).round() as usize
}

struct Curve {
    relative: bool,
    knots: Vec<Knot>,
}

struct Knot {
    sample: usize,
    value: Option<f32>,
}

fn resolve_lanes(
    lanes: &[Lane],
    start: usize,
    end: usize,
) -> Result<BTreeMap<Control, Curve>, String> {
    let mut curves = BTreeMap::new();
    for lane in lanes {
        validate_operator(lane.control, lane.relative)?;
        if lane.values.is_empty() {
            return Err(format!("{} lane needs a value", lane.control.name()));
        }
        let mut knots: Vec<Knot> = Vec::with_capacity(lane.values.len());
        let intervals = lane.values.len().saturating_sub(1).max(1) as f64;
        for (index, &value) in lane.values.iter().enumerate() {
            validate_value(lane.control, lane.relative, value)?;
            let sample = fraction(start, end, index as f64 / intervals);
            if knots.last().is_some_and(|last| last.sample == sample) {
                return Err(
                    "movement lane has more knots than its span can fit on the sample clock".into(),
                );
            }
            knots.push(Knot { sample, value });
        }
        if curves
            .insert(
                lane.control,
                Curve {
                    relative: lane.relative,
                    knots,
                },
            )
            .is_some()
        {
            return Err(format!("duplicate {} lane", lane.control.name()));
        }
    }
    Ok(curves)
}

fn resolve_keyframes(
    frames: &[Keyframe],
    start: usize,
    end: usize,
    clock: Clock,
    notation: &Notation,
    timing: &Landmarks,
) -> Result<BTreeMap<Control, Curve>, String> {
    let mut curves = BTreeMap::new();
    let mut previous = None;
    for frame in frames {
        let sample = match &frame.position {
            Position::Fraction(value) if (0.0..=1.0).contains(value) => {
                fraction(start, end, *value)
            }
            Position::Fraction(_) => {
                return Err("keyframe percentage must be between 0% and 100%".into())
            }
            Position::At(point) => clock.resolve(point, notation, timing)?,
        };
        if sample < start || sample > end {
            return Err("keyframe falls outside its movement span".into());
        }
        if previous.is_some_and(|last| sample <= last) {
            return Err(
                "keyframes must increase strictly in written order after timing is resolved".into(),
            );
        }
        previous = Some(sample);
        if frame.fields.is_empty() {
            return Err("keyframe needs a control assignment".into());
        }
        for field in &frame.fields {
            validate_operator(field.control, field.relative)?;
            validate_value(field.control, field.relative, field.value)?;
            let curve = curves.entry(field.control).or_insert_with(|| Curve {
                relative: field.relative,
                knots: Vec::new(),
            });
            if curve.knots.last().is_some_and(|last| last.sample == sample) {
                return Err(format!(
                    "duplicate {} assignment at one keyframe",
                    field.control.name()
                ));
            }
            if curve.relative != field.relative {
                return Err(format!(
                    "{} must use one operator in a movement",
                    field.control.name()
                ));
            }
            curve.knots.push(Knot {
                sample,
                value: field.value,
            });
        }
    }
    for curve in curves.values_mut() {
        if curve.knots[0].sample != start {
            curve.knots.insert(
                0,
                Knot {
                    sample: start,
                    value: None,
                },
            );
        }
        if curve.knots.last().unwrap().sample != end {
            curve.knots.push(Knot {
                sample: end,
                value: None,
            });
        }
    }
    Ok(curves)
}

fn offset_control(control: Control) -> bool {
    matches!(control, Control::Gain | Control::Bend)
}

fn validate_operator(control: Control, relative: bool) -> Result<(), String> {
    if relative && offset_control(control) {
        return Err(format!("{} already adds an offset; use :", control.name()));
    }
    Ok(())
}

fn validate_value(control: Control, relative: bool, value: Option<f32>) -> Result<(), String> {
    let (mut low, mut high) = control.bounds();
    if relative {
        high -= low;
        low = -high;
    }
    if value.is_some_and(|value| !(low..=high).contains(&value)) {
        return Err(format!(
            "{} values must be between {low} and {high}",
            control.name()
        ));
    }
    Ok(())
}

fn order(control: Control, a: &Direction<'_>, b: &Direction<'_>) -> Ordering {
    let left = &a.curves[&control];
    let right = &b.curves[&control];
    let key = |knot: &Knot| (knot.sample, knot.value.map(f32::to_bits));
    (a.start, a.end, left.relative, a.movement.smooth)
        .cmp(&(b.start, b.end, right.relative, b.movement.smooth))
        .then_with(|| a.movement.strength.total_cmp(&b.movement.strength))
        .then_with(|| left.knots.iter().map(key).cmp(right.knots.iter().map(key)))
        .then_with(|| a.movement.source.cmp(&b.movement.source))
}

fn check_overlap(control: Control, layer: &[&Direction<'_>]) -> Result<(), String> {
    if offset_control(control) {
        return Ok(());
    }
    let mut previous: Option<&Direction<'_>> = None;
    for &direction in layer {
        if direction.curves[&control].relative {
            continue;
        }
        if let Some(other) = previous.filter(|other| other.end > direction.start) {
            return Err(format!(
                "both {} and {} set {} over the same time at the same scope",
                other.movement.source,
                direction.movement.source,
                control.name(),
            ));
        }
        previous = Some(direction);
    }
    Ok(())
}

/// A knot at the right edge inherits the lower layer from the left. An
/// abutting movement can begin with a different value at the same sample.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Moment {
    sample: usize,
    at: bool,
}

impl Moment {
    fn at(sample: usize) -> Self {
        Self { sample, at: true }
    }

    fn before(sample: usize) -> Self {
        Self { sample, at: false }
    }
}

impl Knot {
    fn moment(&self, end: usize) -> Moment {
        if self.sample == end {
            Moment::before(self.sample)
        } else {
            Moment::at(self.sample)
        }
    }
}

#[derive(Clone, Copy, Default)]
struct Change {
    absolute: Option<f64>,
    offset: f64,
}

fn apply_control(
    control: Control,
    layers: &[Vec<&Direction<'_>>; 6],
    timing: &Landmarks,
    frames: &mut [Targets],
    step: usize,
    notices: &mut Vec<String>,
) {
    // Carry the extra knot samples through every lower layer. Otherwise the
    // interpolation between nearby engine frames could blur an inherited step.
    let directions = layers.iter().flatten();
    let start = directions
        .clone()
        .map(|direction| direction.start)
        .min()
        .unwrap();
    let end = directions
        .clone()
        .map(|direction| direction.end)
        .max()
        .unwrap();
    let first_frame = start.div_ceil(step);
    let last_frame = end.div_ceil(step).min(frames.len());
    let mut moments: Vec<_> = (first_frame..last_frame)
        .map(|index| Moment::at(index * step))
        .collect();
    for direction in directions {
        moments.extend(
            direction.curves[&control]
                .knots
                .iter()
                .map(|knot| knot.moment(direction.end)),
        );
    }
    moments.sort_unstable();
    moments.dedup();
    let mut values: Vec<_> = moments
        .iter()
        .map(|&moment| initial_value(control, moment, timing, frames, step))
        .collect();
    let mut changes = vec![Change::default(); moments.len()];
    let additive = offset_control(control);
    let (low, high) = control.bounds();
    for (layer_index, layer) in layers
        .iter()
        .enumerate()
        .filter(|(_, layer)| !layer.is_empty())
    {
        for direction in layer {
            let curve = &direction.curves[&control];
            if curve.knots.len() == 1 && curve.knots[0].value.is_none() {
                continue;
            }
            let offset = additive || curve.relative;
            let knots: Vec<_> = curve
                .knots
                .iter()
                .map(|knot| {
                    let value = knot.value.unwrap_or_else(|| {
                        if offset {
                            return 0.0;
                        }
                        let moment = knot.moment(direction.end);
                        values[moments.binary_search(&moment).unwrap()]
                    });
                    (knot.sample, f64::from(value))
                })
                .collect();
            let first = moments.partition_point(|&point| point < Moment::at(direction.start));
            let end = moments.partition_point(|&point| point < Moment::at(direction.end));
            let strength = f64::from(direction.movement.strength);
            for index in first..end {
                let target = interpolate(&knots, moments[index].sample, direction.movement.smooth);
                let change = &mut changes[index];
                if offset {
                    change.offset += target * strength;
                } else {
                    let inherited = f64::from(values[index]);
                    change.absolute = Some(inherited + strength * (target - inherited));
                }
            }
        }
        let mut warned = false;
        for (index, (value, change)) in values.iter_mut().zip(&mut changes).enumerate() {
            let change = std::mem::take(change);
            if change.absolute.is_none() && change.offset == 0.0 {
                continue;
            }
            let next = (change.absolute.unwrap_or(f64::from(*value)) + change.offset) as f32;
            if additive {
                *value = next;
                continue;
            }
            *value = next.clamp(low, high);
            if !warned && *value != next {
                warned = true;
                let layers = [
                    "phrase gestures",
                    "phrase edits",
                    "row gestures",
                    "row edits",
                    "local gestures",
                    "local edits",
                ];
                notices.push(format!(
                    "{} reached its limit of {} at sample {} in {}",
                    control.name(),
                    *value,
                    moments[index].sample,
                    layers[layer_index],
                ));
            }
        }
    }
    for (moment, value) in moments.into_iter().zip(values) {
        if moment.at && moment.sample % step == 0 {
            if let Some(frame) = frames.get_mut(moment.sample / step) {
                *frame.value(control) = value;
            }
        }
    }
}

fn initial_value(
    control: Control,
    moment: Moment,
    timing: &Landmarks,
    frames: &mut [Targets],
    step: usize,
) -> f32 {
    let sample = moment.sample;
    let lower = sample / step;
    if moment.at && sample.is_multiple_of(step) && lower < frames.len() {
        return *frames[lower].value(control);
    }
    let upper = sample.div_ceil(step);
    let row = timing
        .rows
        .partition_point(|row| row.start < sample || (moment.at && row.start == sample));
    let last = frames.len() - 1;
    let (first, last) = timing
        .rows
        .get(row.saturating_sub(1))
        .and_then(|row| {
            let start = row.start.div_ceil(step);
            let end = row.end.div_ceil(step).min(frames.len());
            (start < end).then(|| (start, end - 1))
        })
        .unwrap_or((0, last));
    let a = *frames[lower.clamp(first, last)].value(control);
    let b = *frames[upper.clamp(first, last)].value(control);
    a + (sample % step) as f32 / step as f32 * (b - a)
}

fn interpolate(knots: &[(usize, f64)], sample: usize, smooth: bool) -> f64 {
    let upper = knots.partition_point(|&(position, _)| position <= sample);
    let (left, from) = knots[upper - 1];
    let Some(&(right, to)) = knots.get(upper) else {
        return from;
    };
    let mut amount = (sample - left) as f64 / (right - left) as f64;
    if smooth {
        amount = amount * amount * (3.0 - 2.0 * amount);
    }
    from + amount * (to - from)
}

#[cfg(test)]
mod tests;

//! Lay the chosen movements on the clock of a performance. Speech keeps
//! its natural pace. A long note keeps the natural pace of the movements
//! into and out of the vowel, and stays near its center in between.

use super::bank::{Bank, Shape, AIR, BANDS, HOP_SECONDS};
use super::choose::Choice;
use super::context::{self, Class};
use crate::SAMPLE_RATE;

pub const HOP: usize = (SAMPLE_RATE as f32 * HOP_SECONDS) as usize;
/// Beyond this stretch a sound gets a hold in its middle instead.
const ELASTIC: f32 = 1.25;

/// The interval of one sound in samples.
#[derive(Clone, Copy, Debug)]
pub struct Slot {
    pub start: usize,
    pub end: usize,
    /// The start of a diphthong's written turn.
    pub turn: Option<usize>,
}

struct Half {
    take: usize,
    first: usize,
    end: usize,
    /// Frames on the performance clock.
    from: usize,
    to: usize,
    /// A hold waits this many frames at `rest`, then goes on to the end.
    held: usize,
    rest: usize,
    lead: bool,
}

/// Shapes at [`HOP`] intervals. Pitch holds the natural speech contour.
pub fn trace(bank: &Bank, choice: &Choice, slots: &[Slot], samples: usize) -> Vec<Shape> {
    let total = samples.div_ceil(HOP) + 1;
    let mut shapes = vec![Shape::default(); total];
    let mut joins = Vec::new();
    for (i, slot) in slots.iter().enumerate() {
        let from = slot.start.div_ceil(HOP).min(total);
        let to = slot.end.div_ceil(HOP).min(total);
        if to <= from {
            continue;
        }
        let halves = halves(bank, choice, i, slot, from, to);
        for half in &halves {
            fill(bank, choice.settings[i].class, half, &mut shapes);
        }
        if let [a, b] = &halves[..] {
            if a.take != b.take && b.from > from && b.from < to {
                joins.push((b.from, from, to));
            }
        }
    }
    for (at, from, to) in joins {
        blend(&mut shapes, at, from, to);
    }
    shapes
}

fn halves(
    bank: &Bank,
    choice: &Choice,
    i: usize,
    slot: &Slot,
    from: usize,
    to: usize,
) -> Vec<Half> {
    let mut halves = Vec::with_capacity(2);
    if i > 0 {
        let index = choice.takes[i - 1] + 1;
        let take = &bank.takes[index];
        halves.push(Half {
            take: index,
            first: take.start,
            end: take.anchor.max(take.start + 1),
            from,
            to,
            held: 0,
            rest: take.anchor.max(take.start + 1),
            lead: true,
        });
    }
    if let Some(&index) = choice.takes.get(i) {
        let take = &bank.takes[index];
        halves.push(Half {
            take: index,
            first: take.anchor,
            end: take.start + take.frames,
            from,
            to,
            held: 0,
            rest: take.start + take.frames,
            lead: false,
        });
    }
    if halves.len() < 2 {
        return halves;
    }
    let length = (to - from) as f32;
    let sizes = [
        (halves[0].end - halves[0].first) as f32,
        (halves[1].end - halves[1].first) as f32,
    ];
    let natural = sizes[0] + sizes[1];
    let setting = &choice.settings[i];
    let turn = slot.turn.map(|t| t.div_ceil(HOP).clamp(from, to));
    let stretch = length / natural;
    let (split, held) = if setting.class == Class::Pause {
        // Let the last sound die away, and prepare the next one just in time.
        let tail = sizes[1].min(0.5 * length);
        let head = sizes[0].min(length - tail);
        (from + head as usize, (length - head - tail) as usize)
    } else if stretch <= ELASTIC && turn.is_none() {
        (from + (sizes[0] * stretch).round() as usize, 0)
    } else {
        // Vowels lengthen a little even at their edges.
        let ease = if setting.class.vowel() { 1.12 } else { 1.0 };
        let tail = turn
            .map_or(sizes[1] * ease, |turn| (to - turn) as f32)
            .min(0.7 * length);
        let head = (sizes[0] * ease).min(length - tail);
        (from + head as usize, (length - head - tail) as usize)
    };
    let split = split.clamp(from, to);
    // Hold in whichever half owns the steadier moment. The first half
    // reaches the target, so a diphthong waits there before turning.
    halves[0].to = split + held;
    halves[0].held = held;
    if context::glides(&bank.names[usize::from(bank.takes[halves[0].take].symbol)]) {
        let take = &bank.takes[halves[0].take];
        let open = take.start + (0.32 * take.frames as f32) as usize;
        halves[0].rest = open.clamp(halves[0].first + 1, halves[0].end);
    }
    halves[1].from = split + held;
    halves
}

/// Two takes of a held vowel are never still. Move slowly back and forth
/// through the real frames around the anchor.
fn sway(frame: usize, seed: usize) -> f32 {
    let t = frame as f32 * HOP_SECONDS;
    let phase = seed as f32 * 2.399;
    0.5 * (4.1 * t + phase).sin() + 0.3 * (7.7 * t + 1.7 * phase).sin()
        + 0.2 * (13.1 * t + 0.6 * phase).sin()
}

fn fill(bank: &Bank, class: Class, half: &Half, shapes: &mut [Shape]) {
    let moving = half.to - half.from - half.held;
    let size = (half.end - half.first) as f32;
    // Frames before the hold, on the performance clock.
    let entry = if half.held > 0 {
        ((half.rest - half.first) as f32 / size * moving as f32).round() as usize
    } else {
        moving
    };
    let take = &bank.takes[half.take];
    let (low, high) = (take.start, take.start + take.frames);
    for (offset, shape) in shapes[half.from..half.to].iter_mut().enumerate() {
        let frame = half.from + offset;
        let holding = offset >= entry && offset < entry + half.held;
        let position = if holding {
            // A steady stretch of roughly 60 ms of the original vowel.
            let since = (offset - entry) as f32;
            let until = (half.held - (offset - entry)) as f32;
            let ease = (since / 24.0).min(until / 12.0).min(1.0);
            let reach = if class.vowel() { 6.0 } else { 3.0 };
            half.rest as f32 - 1.0 + ease * reach * sway(frame, half.take)
        } else {
            let done = if offset < entry { offset } else { offset - half.held };
            half.first as f32 + (done as f32 + 0.5) * size / moving.max(1) as f32 - 0.5
        };
        *shape = bank.at(position, low, high);
        // A creak or a tired voice may let go in the middle of a vowel. A
        // hold repeats that moment, so keep the folds together there.
        if holding && class.sonorant() {
            // The breath behind a held note is steadier than the mouth.
            let drift = 0.75 * (loudness(shape) - loudness(&bank.at(half.rest as f32 - 1.0, low, high)));
            for level in &mut shape.spectrum {
                *level -= drift;
            }
            shape.voiced = true;
            for air in &mut shape.air {
                *air = air.min(-7.0);
            }
        }
        if class == Class::Pause {
            // Room tone belongs to the recording, so fade it out.
            let away = if half.lead {
                offset as f32
            } else {
                (half.to - frame) as f32
            };
            let fade = -1.6 * (away - 6.0).max(0.0);
            for level in &mut shape.spectrum {
                *level += fade;
            }
        }
    }
}

/// Average level of the bands that carry a vowel.
fn loudness(shape: &Shape) -> f32 {
    shape.spectrum[4..32].iter().sum::<f32>() / 28.0
}

/// Share the jump at a join between both sides, over up to 50 ms.
fn blend(shapes: &mut [Shape], at: usize, from: usize, to: usize) {
    let before = (at - from + 4).min(10).min(at);
    let after = (to - at + 4).min(10).min(shapes.len() - at);
    let (a, b) = (shapes[at - 1], shapes[at]);
    let share = |shape: &mut Shape, amount: f32| {
        for i in 0..BANDS {
            shape.spectrum[i] += amount * (b.spectrum[i] - a.spectrum[i]);
        }
        for i in 0..AIR {
            shape.air[i] += amount * (b.air[i] - a.air[i]);
        }
    };
    for k in 0..before {
        share(
            &mut shapes[at - 1 - k],
            0.5 * (1.0 - k as f32 / before as f32),
        );
    }
    for k in 0..after {
        share(&mut shapes[at + k], -0.5 * (1.0 - k as f32 / after as f32));
    }
}

/// The natural pitch of the phrase in octaves. The takes give it detail
/// and the trees keep the whole phrase on one line.
pub fn intonation(choice: &Choice, slots: &[Slot], shapes: &[Shape]) -> Vec<f32> {
    const MODEL: f32 = 0.3;
    let mut knots = Vec::new();
    for (i, slot) in slots.iter().enumerate() {
        if choice.settings[i].class.sonorant() {
            for (third, &pitch) in choice.pitch[i].iter().enumerate() {
                let at = slot.start as f32
                    + (slot.end - slot.start) as f32 * (third as f32 + 0.5) / 3.0;
                knots.push((at / HOP as f32, pitch));
            }
        }
    }
    let line: Vec<f32> = (0..shapes.len())
        .map(|i| crate::interpolate(i as f32, &knots))
        .collect();
    let line = smooth(&line, |_| 1.0, 8);
    let raw: Vec<f32> = shapes.iter().map(|s| s.pitch).collect();
    let weight = |i: usize| if shapes[i].voiced { 1.0 } else { 0.001 };
    let slow = smooth(&raw, weight, 20);
    let fast = smooth(&raw, weight, 4);
    (0..shapes.len())
        .map(|i| {
            MODEL * line[i]
                + (1.0 - MODEL) * slow[i]
                + 0.8 * (fast[i] - slow[i]).clamp(-0.15, 0.15)
        })
        .collect()
}

fn smooth(values: &[f32], weight: impl Fn(usize) -> f32, reach: usize) -> Vec<f32> {
    let window: Vec<f32> = (0..=2 * reach)
        .map(|i| {
            0.5 - 0.5 * (std::f32::consts::TAU * (i + 1) as f32 / (2 * reach + 2) as f32).cos()
        })
        .collect();
    (0..values.len())
        .map(|i| {
            let (mut sum, mut norm) = (0.0, 0.0);
            for (k, w) in window.iter().enumerate() {
                let j = (i + k).saturating_sub(reach).min(values.len() - 1);
                let w = w * weight(j);
                sum += w * values[j];
                norm += w;
            }
            sum / norm.max(1e-9)
        })
        .collect()
}

/// The shape between two frames, `sample` samples into a trace.
pub fn between(shapes: &[Shape], sample: usize) -> Shape {
    let last = shapes.len() - 1;
    let i = (sample / HOP).min(last);
    let amount = (sample % HOP) as f32 / HOP as f32;
    shapes[i].toward(&shapes[(i + 1).min(last)], amount)
}

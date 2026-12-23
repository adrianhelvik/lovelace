//! Lay the chosen movements on the clock of a performance. Speech keeps
//! its natural pace. A long note keeps the natural pace of the movements
//! into and out of the vowel, and stays near its center in between.

use super::bank::{band_hz, Bank, Shape, Usual, AIR, BANDS, HOP_SECONDS};
use super::choose::Choice;
use super::context::{self, Class};
use super::ending::Ending;
use crate::life;
use crate::SAMPLE_RATE;

pub const HOP: usize = (SAMPLE_RATE as f32 * HOP_SECONDS) as usize;
/// Beyond this stretch a sound gets a hold in its middle instead.
const ELASTIC: f32 = 1.25;
/// Leaving a Y, W, R or L is a sound in itself, and takes longer in a long
/// note. After any other consonant the mouth just opens.
const ENTRY: f32 = 2.0;
/// The same goes for the way out, and it's longest before an R.
const EXIT: f32 = 2.6;
const EXIT_TO_R: f32 = 12.0;
/// Averaging takes and trees flattens the melody. This restores the range
/// of the people who were recorded.
const RANGE: f32 = 1.4;

/// Frames until a mouth that opens has reached the vowel of a long note, and
/// for closing again. In 217 notes by ten singers the bands up to 4.5 kHz
/// were within 3 dB of the vowel after 40 ms and within 1 dB after 80. In
/// speech it takes 30.
const OPEN: f32 = 16.0;
/// After a glide the singer heads for the vowel this many frames into the
/// note, and gets there after another `SETTLE`.
const PROMPT: usize = 8;
const SETTLE: f32 = 22.0;

/// The interval of one sound in samples.
#[derive(Clone, Copy, Debug)]
pub struct Slot {
    pub start: usize,
    pub end: usize,
    /// The start of a diphthong's written turn.
    pub turn: Option<usize>,
}

#[derive(Clone, Copy)]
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
    /// It starts by leaving a Y, W, R or L, which has its own pace.
    glide: bool,
}

impl Half {
    /// Frames before the hold, on the performance clock.
    fn entry(&self) -> usize {
        let moving = self.to - self.from - self.held;
        if self.held == 0 {
            return moving;
        }
        let share = (self.rest - self.first) as f32 / (self.end - self.first) as f32;
        (share * moving as f32).round() as usize
    }
}

/// Shapes at [`HOP`] intervals. Pitch holds the natural speech contour.
pub fn trace(bank: &Bank, choice: &Choice, slots: &[Slot], samples: usize) -> Vec<Shape> {
    let total = samples.div_ceil(HOP) + 1;
    let mut shapes = vec![Shape::default(); total];
    let mut joins = Vec::new();
    let mut long = Vec::new();
    let mut hisses = Vec::new();
    let mut sighs = Vec::new();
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
        if matches!(choice.settings[i].class, Class::Fricative | Class::VoicedFricative) {
            hisses.push(from..to);
        }
        if let [a, b] = &halves[..] {
            if a.take != b.take && b.from > from && b.from < to {
                joins.push((b.from, from, to));
            }
        }
        let symbol = halves.first().map(|half| bank.takes[half.take].symbol);
        if symbol.is_some_and(|symbol| context::sigh(bank, symbol, &choice.settings[i])) {
            sighs.push(from..to);
        }
        let setting = &choice.settings[i];
        let [first, second] = &halves[..] else {
            continue;
        };
        let natural = first.end - first.first + second.end - second.first;
        let stretched = (to - from) as f32 > ELASTIC * natural as f32;
        if (first.held > 0 || stretched) && setting.class.sonorant() {
            // The R in “hear” colours the vowel. The one in “the rain” waits.
            let next = Some(setting.next).filter(|_| !setting.word_end);
            if let Some(usual) = bank.usually(bank.takes[first.take].symbol, next) {
                let arrive = first.from + first.entry();
                let name = |symbol: u8| bank.names[usize::from(symbol)].as_str();
                let glides = context::glides(name(bank.takes[first.take].symbol))
                    || next.is_some_and(|next| matches!(name(next), "y" | "w" | "r" | "l"));
                // A vowel that goes nowhere stays open until the mouth closes.
                let leave = if glides || !setting.class.vowel() {
                    arrive + first.held
                } else {
                    to
                };
                long.push((usual, *first, arrive, leave, to));
            }
        }
    }
    for frames in sighs {
        sigh(&mut shapes, frames);
    }
    for (at, from, to) in joins {
        blend(&mut shapes, at, from, to);
    }
    for (usual, first, arrive, leave, to) in long {
        settle(bank, usual, &first, arrive, leave, to, &mut shapes);
    }
    for frames in hisses {
        hiss(&mut shapes[frames]);
    }
    shapes
}

/// Share of noise in a voiced V, TH, Z or H, in dB at [`AIR_HZ`](super::AIR_HZ). The larynx
/// keeps a beat in the lowest bands and all the rest is hiss. Medians of
/// 1,100 recorded sounds between voiced neighbours. The estimate in the
/// voice files misses it: there a V has no more air than an L.
const HISS: [f32; AIR] = [-20.0, -11.0, -5.0, -2.0, -1.0, 0.0, 0.0, 0.0, 0.0, 0.0];

/// Under an H the larynx hums below this many Hz. Above it there is breath.
const HUM: f32 = 1000.0;
/// A voice that starts from silence needs this many frames to reach its
/// strength.
const WAKE: usize = 5;

/// In “I hear” the voice goes on under the H. Every recorded “hear” follows a
/// silence or a voiceless sound, so the hum has to come from the frames
/// around it. The breath is as strong as in the half that was recorded
/// between two vowels.
fn sigh(shapes: &mut [Shape], frames: std::ops::Range<usize>) {
    let Some(start) = frames.clone().find(|&i| !shapes[i].voiced) else {
        return;
    };
    let end = (start..shapes.len()).find(|&i| shapes[i].voiced);
    let (Some(end), Some(before)) = (end.map(|end| end + WAKE), start.checked_sub(1)) else {
        return;
    };
    if end >= shapes.len() || !shapes[before].voiced || !shapes[end].voiced {
        return;
    }
    let (from, to) = (shapes[before], shapes[end]);
    let breath = |shape: &Shape| {
        let sum: f32 = (shape.spectrum.iter().zip(band_hz()))
            .filter(|(_, hz)| (2.0 * HUM..6.0 * HUM).contains(hz))
            .map(|(level, _)| 10.0_f32.powf(level / 10.0))
            .sum();
        10.0 * sum.max(1e-9).log10()
    };
    let lift = (breath(&from) - breath(&shapes[start])).clamp(0.0, 12.0);
    for i in start..end {
        let hum = from.toward(&to, (i - before) as f32 / (end - before) as f32);
        // The vowel after it needs no help with its breath.
        let lift = lift * ((frames.end.saturating_sub(i)) as f32 / WAKE as f32).min(1.0);
        let shape = &mut shapes[i];
        for ((level, hz), hum) in shape.spectrum.iter_mut().zip(band_hz()).zip(hum.spectrum) {
            let low = life::smooth(2.0 - 2.0 * hz / HUM);
            *level += low * (hum - *level).max(0.0) + (1.0 - low) * lift;
        }
        if !shape.voiced {
            shape.voiced = true;
            shape.pitch = hum.pitch;
            shape.air = HISS;
        }
    }
}

fn hiss(shapes: &mut [Shape]) {
    let last = shapes.len();
    for (i, shape) in shapes.iter_mut().enumerate() {
        let inside = (i + 1).min(last - i) as f32 / 3.0;
        for (air, hiss) in shape.air.iter_mut().zip(HISS) {
            *air += inside.min(1.0) * (hiss - *air).max(0.0);
        }
    }
}

/// Bring a long sound to the way this speaker usually makes it. A single take
/// has its accidents, and a long note would hold them up to the ear.
fn settle(
    bank: &Bank,
    usual: &Usual,
    first: &Half,
    arrive: usize,
    leave: usize,
    to: usize,
    shapes: &mut [Shape],
) {
    let take = &bank.takes[first.take];
    // The breath behind a held note is steadier than the mouth.
    let still = bank.at(first.rest as f32 - 1.0, take.start, take.start + take.frames);
    let (prompt, rise) = if first.glide { (PROMPT, SETTLE) } else { (0, OPEN) };
    let start = arrive.min(first.from + prompt);
    // An R or an L colours the way there too, and the usual take has it.
    let end = if usual.moves() { to } else { leave };
    let fall = if leave == to { OPEN } else { SETTLE };
    for frame in start..end {
        let own = shapes[frame];
        let loud = if (arrive..leave).contains(&frame) {
            &still
        } else {
            &own
        };
        let done = frame.saturating_sub(leave) as f32 / (to - leave).max(1) as f32;
        let mut goal = usual.at(done).like(loud);
        goal.pitch = own.pitch;
        let near = (frame - start) as f32 / rise;
        // A jaw lets go at once and then settles. Easing in would drag every
        // “the” through a Y.
        let near = if first.glide { life::smooth(near) } else { 1.0 - (1.0 - near.min(1.0)).powi(3) };
        let near = near.min(life::smooth((end - frame) as f32 / fall));
        shapes[frame] = own.toward(&goal, near);
    }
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
            glide: false,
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
            glide: false,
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
    let name = |symbol: u8| bank.names[usize::from(symbol)].as_str();
    let before_r = setting.class.vowel() && name(setting.next) == "r" && !setting.word_end;
    let gliding = matches!(name(setting.previous), "y" | "w" | "r" | "l");
    // The colour of an R spreads over the whole vowel, unless the mouth is
    // still busy leaving a glide.
    let spread = before_r && !gliding;
    let (split, held) = if setting.class == Class::Pause {
        // Let the last sound die away, and prepare the next one just in time.
        let tail = sizes[1].min(0.5 * length);
        let head = sizes[0].min(length - tail);
        (from + head as usize, (length - head - tail) as usize)
    } else if stretch <= ELASTIC && turn.is_none() {
        (from + (sizes[0] * stretch).round() as usize, 0)
    } else {
        let (entry, exit) = if setting.class.vowel() {
            // Before a silence the vowel fades. Slowed down, a note would
            // start to die long before its end.
            let slowest = match name(setting.next) {
                "r" if before_r => EXIT_TO_R,
                "pau" => 1.12,
                "y" | "w" | "l" | "r" if !setting.word_end => EXIT,
                _ if context::glides(name(bank.takes[halves[0].take].symbol)) => 1.5,
                _ => 1.12,
            };
            let arrival = if gliding { ENTRY } else { 1.12 };
            (stretch.clamp(1.12, arrival), stretch.clamp(1.12, slowest))
        } else if setting.class.sonorant() {
            (stretch.clamp(1.0, EXIT), stretch.clamp(1.0, EXIT))
        } else {
            (1.0, 1.0)
        };
        let tail = turn
            .map_or(sizes[1] * exit, |turn| (to - turn) as f32)
            .min(0.7 * length);
        let head = (sizes[0] * entry).min(length - tail);
        (from + head as usize, (length - head - tail) as usize)
    };
    let split = split.clamp(from, to);
    // Hold in whichever half owns the steadier moment. The first half
    // reaches the target, so a diphthong waits there before turning.
    halves[0].to = split + held;
    halves[0].held = held;
    if spread || context::glides(name(bank.takes[halves[0].take].symbol)) {
        let take = &bank.takes[halves[0].take];
        let open = take.start + (0.32 * take.frames as f32) as usize;
        halves[0].rest = open.clamp(halves[0].first + 1, halves[0].end);
    }
    halves[1].from = split + held;
    halves[0].glide = gliding;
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
    let entry = half.entry();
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
            // A short take has less room before its neighbours are heard.
            let reach = if class.vowel() { 6.0_f32 } else { 3.0 };
            let reach = reach.min(0.1 * take.frames as f32);
            half.rest as f32 - 1.0 + ease * reach * sway(frame, half.take)
        } else {
            let done = if offset < entry { offset } else { offset - half.held };
            half.first as f32 + (done as f32 + 0.5) * size / moving.max(1) as f32 - 0.5
        };
        *shape = bank.at(position, low, high);
        // A creak or a tired voice may let go in the middle of a vowel. A
        // hold repeats that moment, so keep the folds together there.
        if holding && class.sonorant() {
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
    let mixed: Vec<f32> = line
        .iter()
        .zip(&slow)
        .map(|(line, slow)| MODEL * line + (1.0 - MODEL) * slow)
        .collect();
    let voiced = || (0..shapes.len()).filter(|&i| shapes[i].voiced);
    let middle = voiced().map(|i| mixed[i]).sum::<f32>() / voiced().count().max(1) as f32;
    let mut course: Vec<f32> = mixed
        .iter()
        .map(|pitch| middle + RANGE * (pitch - middle))
        .collect();
    for ending in &choice.endings {
        finish(ending, slots, shapes, &mut course);
    }
    (0..shapes.len())
        .map(|i| course[i] + (fast[i] - slow[i]).clamp(-0.15, 0.15))
        .collect()
}

/// End a phrase as people do. See [`super::ending`].
fn finish(ending: &Ending, slots: &[Slot], shapes: &[Shape], course: &mut [f32]) {
    let frame = |sample: usize| (sample / HOP).min(shapes.len() - 1);
    let from = frame(slots[ending.phrase.start].start);
    let end = frame(slots[ending.phrase.end - 1].end);
    let accent = frame(slots[ending.accent].start).max(from);
    let mut voiced: Vec<f32> = (from..end)
        .filter(|&i| shapes[i].voiced)
        .map(|i| course[i])
        .collect();
    let Some(last) = (from..end).rfind(|&i| shapes[i].voiced) else {
        return;
    };
    voiced.sort_by(f32::total_cmp);
    let middle = voiced[voiced.len() / 2];
    let seconds = |frames: usize| frames as f32 * HOP_SECONDS;
    let length = seconds(last.saturating_sub(accent));
    // Reach the accent from wherever the phrase has been.
    let near = accent.saturating_sub(12).max(from);
    // The breath after it keeps the pitch where it ended, until the next
    // phrase.
    let next = slots.get(ending.phrase.end + 1);
    let after = next.map_or(course.len(), |slot| frame(slot.start)).max(last + 1);
    for (i, pitch) in course.iter_mut().enumerate().take(after).skip(near) {
        let goal = middle + ending.pitch(seconds(last.saturating_sub(i)), length);
        let share = ending.weight * life::smooth((i - near) as f32 / 18.0);
        *pitch += share * (goal - *pitch);
    }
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

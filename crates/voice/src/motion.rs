//! Lay the chosen movements on the clock of a performance. Speech keeps
//! its natural pace. A long note keeps the natural pace of the movements
//! into and out of the vowel, and is one slow movement in between.

use super::bank::{band_hz, Bank, Shape, Usual, AIR, BANDS, HOP_SECONDS, MOMENTS, MOVES};
use super::choose::Choice;
use super::context::{self, Class};
use super::ending::Ending;
use crate::life;
use crate::SAMPLE_RATE;

pub const HOP: usize = (SAMPLE_RATE as f32 * HOP_SECONDS) as usize;
/// Beyond this stretch a consonant waits in its middle instead of slowing
/// down, and a vowel needs its folds kept together.
const ELASTIC: f32 = 1.25;
/// The recordings were measured every 5 ms, and the numbers tremble. In a note
/// that lasts ten times longer the trembling would become a wobble. Average it
/// away over this many frames either way, faster than any mouth moves.
const TREMBLE: f32 = 3.0;
/// Frames that a mouth needs to close behind a long vowel.
const CLOSE: f32 = 8.0;
/// A voice this far below its strongest is dying away, in dB.
const DYING: f32 = 6.0;
/// The loudness of a long note is the singer's. Its take may move it by up to
/// this many dB from how loud the speaker makes an accented vowel like it.
const TAKES: f32 = 3.0;
/// The level of a note comes from more than this many frames inside its edges.
const EASE: usize = 8;
/// Frames until a mouth that opens has reached the vowel of a long note. In
/// 217 notes by ten singers the bands up to 4.5 kHz were within 3 dB of it
/// after 40 ms and within 1 dB after 80. In speech it takes 30.
const OPEN: f32 = 16.0;
/// A recorded vowel of the first length never got to its shape, and one of the
/// second did, in frames. The middle one in long notes has 19.
const HURRIED: (f32, f32) = (8.0, 18.0);
/// How much of the way a hurried one makes up for in a long note.
const REACH: f32 = 0.8;
/// Trees guess the middle of what a reader might do, so their melody moves
/// less than any reader's. This gives the rest back.
const RANGE: f32 = 1.15;
/// What a speaker adds to a word they lean on: octaves and dB. An accent of
/// the top tenth of 60 readers is this far above an ordinary one.
const LEAN: f32 = 3.0 / 12.0;
const LEAN_PUSH: f32 = 6.0;
/// After it the speaker lets go until the phrase ends. The melody is lower
/// and flatter, and the voice softer (Xu and Xu, 2005). This is the share of
/// the melody that goes, then octaves and dB.
const LET_GO: (f32, f32, f32) = (0.35, 1.2 / 12.0, 2.0);
/// Muscles in the larynx move a pitch within a syllable. The pressure from the
/// lungs takes this many frames either way, so it spreads over the words
/// around the one it is meant for.
const LUNGS: usize = 26;
/// A syllable is never this far from the rest of its phrase, in dB.
const CONTRAST: f32 = 6.0;
/// The breath after a spoken word is this much louder than after a sung one, in
/// dB. A singer's vowel has less air in it than a speaker's by as much.
const SPILL: f32 = 14.0;
/// How far a take moves toward the colour its new sentence asks for.
const SETTLE: f32 = 0.5;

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
    /// Frames to wait at the end.
    held: usize,
    /// The outer edge of the sound, if it has a pace of its own.
    edge: Option<Edge>,
    lead: bool,
}

/// Where a mouth is busy with a consonant and won't slow down for a note.
#[derive(Clone, Copy)]
struct Edge {
    /// One is natural.
    speed: f32,
    /// How many frames of the take pass before it slows down.
    frames: f32,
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
            let natural = (a.end - a.first + b.end - b.first) as f32;
            let stretch = (to - from) as f32 / natural;
            if stretch > ELASTIC && choice.settings[i].class.sonorant() {
                mend(&mut shapes[from..to]);
                if choice.settings[i].class.vowel() {
                    long.push((i, a.take, from, to, natural));
                }
            }
            if a.take != b.take && b.from > from && b.from < to {
                joins.push((b.from, from, to, stretch));
            }
        }
        let symbol = halves.first().map(|half| bank.takes[half.take].symbol);
        if symbol.is_some_and(|symbol| context::sigh(bank, symbol, &choice.settings[i])) {
            sighs.push(from..to);
        }
    }
    for (at, from, to, stretch) in joins {
        blend(&mut shapes, at, from, to, stretch);
    }
    let held: Vec<usize> = long.iter().map(|sound| sound.0).collect();
    settle(bank, choice, slots, &held, &mut shapes);
    for &(i, take, from, to, natural) in &long {
        // The R in “hear” colours the vowel. The one in “the rain” waits.
        let next = Some(choice.settings[i].next).filter(|_| !choice.settings[i].word_end);
        let symbol = bank.takes[take].symbol;
        let name = bank.names[usize::from(symbol)].as_str();
        // A weak vowel has no shape of its own, however long it was.
        let natural = if name == "ax" { 0.0 } else { natural };
        let Some(usual) = bank.usually(symbol, next) else {
            continue;
        };
        reach(usual, context::glides(name), natural, &mut shapes[from..to]);
    }
    support(bank, choice, slots, &mut shapes);
    for frames in sighs {
        sigh(&mut shapes, frames);
    }
    for i in 1..slots.len().saturating_sub(1) {
        let class = |i: usize| choice.settings[i].class;
        if class(i) == Class::VoicedStop && class(i - 1).sonorant() && class(i + 1).sonorant() {
            let frame = |sample: usize| sample.div_ceil(HOP).min(total);
            murmur(&mut shapes, frame(slots[i].start)..frame(slots[i].end));
        }
    }
    for frames in hisses {
        hiss(&mut shapes[frames]);
    }
    for ending in choice.endings.iter().filter(|ending| ending.climbs) {
        wake(ending, choice, slots, &mut shapes);
    }
    for i in 1..slots.len() {
        let [before, now] = [i - 1, i].map(|i| choice.settings[i].class);
        if now == Class::Pause && before.sonorant() && choice.sung[i - 1] {
            let frames = slots[i - 1].start.div_ceil(HOP)..slots[i].end.div_ceil(HOP).min(total);
            let middle = (slots[i].start + slots[i].end).div_ceil(2 * HOP);
            release(&mut shapes, frames, middle);
        }
    }
    shapes
}

/// A sung note ends clean. Its last breath came with a spoken take, and stands
/// out as a scrape behind the note.
fn release(shapes: &mut [Shape], frames: std::ops::Range<usize>, middle: usize) {
    let end = middle.min(frames.end);
    let Some(last) = (frames.start..end).rev().find(|&i| shapes[i].voiced) else {
        return;
    };
    for shape in &mut shapes[last + 1..end] {
        for level in &mut shape.spectrum {
            *level -= SPILL;
        }
    }
}

/// A take brings along the colour of the sentence it was cut from. Move every
/// vowel and hum part of the way to what this sentence asks for, slowly, and
/// leave its own quick movements alone. Then the two sides of a cut belong
/// together.
fn settle(bank: &Bank, choice: &Choice, slots: &[Slot], held: &[usize], shapes: &mut [Shape]) {
    let mut knots: Vec<(f32, [f32; MOVES])> = Vec::new();
    for (i, slot) in slots.iter().enumerate() {
        let from = slot.start.div_ceil(HOP).min(shapes.len());
        let to = slot.end.div_ceil(HOP).min(shapes.len());
        if to <= from {
            continue;
        }
        let size = (to - from) as f32;
        // The silence of a stop has no colour, and a long note has its own.
        let free = choice.settings[i].class.sonorant() && !held.contains(&i);
        let Some(want) = choice.courses[i].as_ref().filter(|_| free) else {
            knots.push((from as f32 + 0.5 * size, [0.0; MOVES]));
            continue;
        };
        for (moment, want) in MOMENTS.iter().zip(want) {
            let middle = from + (moment * size) as usize;
            let reach = ((to - from) / 8).max(1);
            let near = &shapes[middle.saturating_sub(reach).max(from)..(middle + reach).min(to)];
            let mean = |band: usize| {
                near.iter().map(|s| s.spectrum[band].max(-45.0)).sum::<f32>() / near.len() as f32
            };
            let have = bank.coarticulation.along(mean);
            knots.push((middle as f32, std::array::from_fn(|m| SETTLE * (want[m] - have[m]))));
        }
    }
    let mut next = 0;
    for (frame, shape) in shapes.iter_mut().enumerate() {
        let at = frame as f32;
        while next < knots.len() && knots[next].0 <= at {
            next += 1;
        }
        let (Some(b), Some(a)) = (knots.get(next).or(knots.last()), knots.get(next.max(1) - 1))
        else {
            return;
        };
        let amount = if b.0 > a.0 { ((at - a.0) / (b.0 - a.0)).clamp(0.0, 1.0) } else { 0.0 };
        let by = std::array::from_fn(|m| a.1[m] + amount * (b.1[m] - a.1[m]));
        bank.coarticulation.shift(shape, &by);
    }
}

/// Every take from the end of a sentence falls, and may creak or let go on the
/// way down. Folds that climb are tight and keep going.
fn wake(ending: &Ending, choice: &Choice, slots: &[Slot], shapes: &mut [Shape]) {
    for i in ending.accent..ending.phrase.end {
        if !choice.settings[i].class.sonorant() {
            continue;
        }
        let end = slots[i].end.div_ceil(HOP).min(shapes.len());
        let sound = slots[i].start.div_ceil(HOP).min(end)..end;
        let voiced = |&i: &usize| shapes[i].voiced;
        let (Some(first), Some(last)) = (sound.clone().find(voiced), sound.rev().find(voiced))
        else {
            continue;
        };
        for shape in &mut shapes[first..last] {
            if !shape.voiced {
                shape.voiced = true;
                for air in &mut shape.air {
                    *air = air.min(-7.0);
                }
            }
        }
    }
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

/// The hum of a B, D or G through closed lips or tongue, against the quieter of
/// its neighbours, in dB. Medians of 2,000 recorded ones.
const MURMUR: [(f32, f32); 3] = [(230.0, -4.0), (310.0, -9.0), (420.0, -16.0)];
/// A vowel this many frames away from the closure is at its own level.
const CLEAR_OF: usize = 6;

/// Between two voiced sounds the folds keep going behind a B, D or G. A take
/// that was cut from other surroundings may stop there, and the voice breaks.
fn murmur(shapes: &mut [Shape], frames: std::ops::Range<usize>) {
    let silent = |i: &usize| !shapes[*i].voiced;
    let (Some(first), Some(last)) = (frames.clone().find(silent), frames.clone().rfind(silent))
    else {
        return;
    };
    // The vowel may need a moment to start as well.
    let last = (last + 1..shapes.len()).find(|&i| shapes[i].voiced).unwrap_or(last + 1);
    let (Some(from), to) = (frames.start.checked_sub(CLEAR_OF), frames.end + CLEAR_OF) else {
        return;
    };
    if to >= shapes.len() || !shapes[from].voiced || !shapes[to].voiced {
        return;
    }
    let (from, to) = (shapes[from], shapes[to]);
    for shape in &mut shapes[first..last] {
        for (band, hz) in band_hz().enumerate().take_while(|&(_, hz)| hz < 500.0) {
            let hum = from.spectrum[band].min(to.spectrum[band]) + crate::interpolate(hz, &MURMUR);
            shape.spectrum[band] = shape.spectrum[band].max(hum);
        }
        if !shape.voiced {
            shape.voiced = true;
            shape.air = HISS;
            shape.pitch = 0.5 * (from.pitch + to.pitch);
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

/// The folds may let go for a moment at the end of a take, or creak. Slowed
/// down, that moment is a hole in the note.
fn mend(shapes: &mut [Shape]) {
    let edge = (shapes.len() / 4).min(10);
    let inside = edge..shapes.len() - edge;
    for shape in &mut shapes[inside] {
        shape.voiced = true;
        for air in &mut shape.air {
            *air = air.min(-7.0);
        }
    }
}

/// A quick vowel is over before the mouth gets there. With more time it comes
/// closer to the vowel this speaker means.
fn reach(usual: &Usual, turns: bool, natural: f32, shapes: &mut [Shape]) {
    let hurry = life::smooth((HURRIED.1 - natural) / (HURRIED.1 - HURRIED.0));
    if hurry == 0.0 {
        return;
    }
    // A diphthong passes the vowel in its first half and goes on.
    let end = if turns { shapes.len() * 6 / 10 } else { shapes.len() };
    let fall = if turns { 0.4 * end as f32 } else { OPEN };
    for (frame, shape) in shapes.iter_mut().enumerate().take(end) {
        let goal = usual.at(frame as f32 / end as f32).like(shape);
        let near = 1.0 - (1.0 - ((frame + 1) as f32 / OPEN).min(1.0)).powi(3);
        let near = near.min(life::smooth((end - frame) as f32 / fall));
        let own = *shape;
        *shape = own.toward(&goal, REACH * hurry * near);
        shape.pitch = own.pitch;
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
            edge: None,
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
            edge: None,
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
    let class = choice.settings[i].class;
    let name = |symbol: u8| bank.names[usize::from(symbol)].as_str();
    let turn = slot.turn.map(|t| t.div_ceil(HOP).clamp(from, to));
    let stretch = length / natural;
    let (split, held) = if class == Class::Pause {
        // Let the last sound die away, and prepare the next one just in time.
        let tail = sizes[1].min(0.5 * length);
        let head = sizes[0].min(length - tail);
        (from + head as usize, (length - head - tail) as usize)
    } else if class.sonorant() || stretch <= ELASTIC {
        // A slow vowel is a slow movement. Singers change the sound of a long
        // one by 6 dB from start to end, and wait nowhere on the way.
        (turn.unwrap_or(from + (sizes[0] * stretch).round() as usize), 0)
    } else {
        let head = sizes[0].min(length - sizes[1]);
        (from + head as usize, (length - natural) as usize)
    };
    let split = split.clamp(from, to);
    halves[0].to = split + held;
    halves[0].held = held;
    halves[1].from = split + held;
    if class.vowel() {
        // The mouth leaves a consonant and reaches the next one at its own
        // pace, however long the note. It takes twice the time to leave a Y,
        // W, R or L, and is on its way to an R or L all along.
        let glide = |symbol: u8| matches!(name(symbol), "y" | "w" | "r" | "l");
        let vowel = |symbol: u8| context::class(name(symbol)).vowel();
        let (previous, next) = (choice.settings[i].previous, choice.settings[i].next);
        halves[0].edge = (!vowel(previous)).then(|| Edge {
            speed: if glide(previous) { 0.5 } else { 1.0 },
            frames: busy(bank, &halves[0]),
        });
        halves[1].edge = (!vowel(next) && !glide(next)).then_some(Edge {
            speed: 1.0,
            frames: dying(bank, &halves[1]),
        });
    }
    halves
}

/// Frames until a mouth is halfway from the start of a sound to its middle.
fn busy(bank: &Bank, half: &Half) -> f32 {
    let take = &bank.takes[half.take];
    let mouth = |frame: usize| {
        let shape = bank.at(frame as f32, take.start, take.start + take.frames);
        let power = shape.power();
        shape.spectrum.map(|level| level.max(power - 40.0) - power)
    };
    let goal = mouth(half.end);
    let away = |frame: usize| -> f32 {
        let square = |(a, b): (&f32, &f32)| (a - b) * (a - b);
        mouth(frame)[4..44].iter().zip(&goal[4..44]).map(square).sum::<f32>().sqrt()
    };
    let start = away(half.first);
    let arrived = (half.first..half.end).rposition(|frame| away(frame) > 0.5 * start);
    arrived.map_or(CLOSE, |frame| (frame + 1) as f32).max(CLOSE)
}

/// Frames at the end of a sound where the voice closes or dies away. A vowel
/// from the end of a sentence does that for a tenth of a second or more, and
/// slowed down it is no longer a vowel.
fn dying(bank: &Bank, half: &Half) -> f32 {
    let take = &bank.takes[half.take];
    let power = |frame: usize| bank.at(frame as f32, take.start, take.start + take.frames).power();
    let powers: Vec<f32> = (half.first..half.end).map(power).collect();
    let top = powers.iter().copied().fold(f32::MIN, f32::max);
    let alive = powers.iter().rposition(|power| *power > top - DYING).unwrap_or(0);
    ((powers.len() - alive - 1) as f32).max(CLOSE)
}

/// A singer carries one voice through the whole note, from its first hum to its
/// last. The takes come from all over the recordings, and one from the end of
/// a sentence is 10 or 20 dB fainter. Bring each vowel and hum near to how
/// loud the speaker usually makes it.
fn support(bank: &Bank, choice: &Choice, slots: &[Slot], shapes: &mut [Shape]) {
    let mut knots: Vec<(f32, f32)> = Vec::new();
    for (i, slot) in slots.iter().enumerate() {
        let from = slot.start.div_ceil(HOP).min(shapes.len());
        let to = slot.end.div_ceil(HOP).min(shapes.len());
        let symbol = choice.takes.get(i).map(|&take| bank.takes[take].symbol);
        let (Some(symbol), true) = (symbol, to > from) else {
            continue;
        };
        let class = choice.settings[i].class;
        let long = to - from > 4 * EASE;
        match bank.names[usize::from(symbol)].as_str() {
            // The hum under an H belongs to the vowels around it, and a weak
            // vowel leans on its neighbours.
            "hh" => {}
            "ax" if !long => {}
            _ if choice.sung[i] && class.sonorant() => {
                let Some(usual) = bank.usually(symbol, Some(choice.settings[i].next)) else {
                    continue;
                };
                let change = |power: f32| {
                    let away = power - usual.power;
                    TAKES * (away / TAKES).tanh() - away
                };
                if long {
                    let inside = from + EASE..to - EASE;
                    knots.extend(inside.map(|k| (k as f32, change(shapes[k].power()))));
                } else {
                    // Its two halves may come from two takes.
                    let takes = [choice.takes[i.max(1) - 1] + 1, choice.takes[i]];
                    let power = takes.map(|take| bank.power(take)).iter().sum::<f32>() / 2.0;
                    knots.push((0.5 * (from + to) as f32, change(power)));
                }
            }
            _ => knots.extend([(from as f32, 0.0), (to as f32 - 1.0, 0.0)]),
        }
    }
    let mut next = 0;
    for (frame, shape) in shapes.iter_mut().enumerate() {
        let at = frame as f32;
        while next < knots.len() && knots[next].0 <= at {
            next += 1;
        }
        let (Some(b), Some(a)) = (knots.get(next).or(knots.last()), knots.get(next.max(1) - 1))
        else {
            return;
        };
        let amount = if b.0 > a.0 { ((at - a.0) / (b.0 - a.0)).clamp(0.0, 1.0) } else { 0.0 };
        for level in &mut shape.spectrum {
            *level += a.1 + amount * (b.1 - a.1);
        }
    }
}

/// Frames of the take that have passed after `time` frames of `total`, when
/// `size` of them have to pass.
fn passed(time: f32, total: f32, size: f32, edge: Option<Edge>) -> f32 {
    let Some(Edge { speed, frames }) = edge.filter(|edge| size < edge.speed * total) else {
        return time * size / total;
    };
    // Half of these frames pass at full speed, and half while it slows down.
    let fade = 0.5 * frames.min(0.6 * size) / speed;
    let extra = |time: f32| {
        let late = (time - fade).max(0.0);
        time.min(fade) + fade * (1.0 - (-late / fade).exp())
    };
    let slow = (size - speed * extra(total)) / (total - extra(total));
    slow * time + (speed - slow) * extra(time)
}

/// The mouth at a place in a take, averaged over `reach` frames either way.
fn calm(bank: &Bank, position: f32, reach: f32, low: usize, high: usize) -> Shape {
    let own = bank.at(position, low, high);
    if reach < 0.5 {
        return own;
    }
    let mut out = own;
    let mut sum = 1.0;
    for step in 1..=reach.ceil() as usize {
        let weight = 1.0 - step as f32 / (reach + 1.0);
        for side in [-1.0, 1.0] {
            let there = position + side * step as f32;
            // The next sound begins behind the edge of this one.
            if weight <= 0.0 || there < low as f32 || there > (high - 1) as f32 {
                continue;
            }
            sum += weight;
            out = out.toward(&bank.at(there, low, high), weight / sum);
        }
    }
    out.voiced = own.voiced;
    out
}

/// A held consonant is never still. Move slowly back and forth through the
/// real frames around the anchor.
fn sway(frame: usize, seed: usize) -> f32 {
    let t = frame as f32 * HOP_SECONDS;
    let phase = seed as f32 * 2.399;
    0.5 * (4.1 * t + phase).sin() + 0.3 * (7.7 * t + 1.7 * phase).sin()
        + 0.2 * (13.1 * t + 0.6 * phase).sin()
}

fn fill(bank: &Bank, class: Class, half: &Half, shapes: &mut [Shape]) {
    let moving = half.to - half.from - half.held;
    let size = (half.end - half.first) as f32;
    let take = &bank.takes[half.take];
    let (low, high) = (take.start, take.start + take.frames);
    let along = |time: f32| {
        let total = moving as f32;
        if half.lead {
            half.first as f32 + passed(time, total, size, half.edge) - 0.5
        } else {
            half.end as f32 - passed(total - time, total, size, half.edge) - 0.5
        }
    };
    for (offset, shape) in shapes[half.from..half.to].iter_mut().enumerate() {
        let frame = half.from + offset;
        let position = if offset >= moving {
            let since = (offset - moving) as f32;
            let until = (half.to - frame) as f32;
            let ease = (since / 24.0).min(until / 12.0).min(1.0);
            // A short take has less room before its neighbours are heard.
            let reach = 3.0_f32.min(0.1 * take.frames as f32);
            half.end as f32 - 1.0 + ease * reach * sway(frame, half.take)
        } else {
            along(offset as f32 + 0.5)
        };
        let speed = if offset < moving {
            along(offset as f32 + 1.0) - along(offset as f32)
        } else {
            1.0
        };
        *shape = calm(bank, position, TREMBLE * (1.0 - speed), low, high);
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

/// Share the jump at a join between both sides, over up to 50 ms of each take.
/// Two takes of a long vowel become one movement.
fn blend(shapes: &mut [Shape], at: usize, from: usize, to: usize, stretch: f32) {
    let reach = (10.0 * stretch.max(1.0)) as usize;
    let before = (at - from + 4).min(reach).min(at);
    let after = (to - at + 4).min(reach).min(shapes.len() - at);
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

/// The natural pitch of the phrase in octaves, and the push behind it in dB.
/// The trees draw the melody. The takes were cut from other melodies, and give
/// it only the small movements within a syllable.
pub fn intonation(choice: &Choice, slots: &[Slot], shapes: &[Shape]) -> Vec<(f32, f32)> {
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
    let melody = smooth(&line, |_| 1.0, 8);
    let raw: Vec<f32> = shapes.iter().map(|s| s.pitch).collect();
    let weight = |i: usize| if shapes[i].voiced { 1.0 } else { 0.001 };
    let slow = smooth(&raw, weight, 20);
    let fast = smooth(&raw, weight, 4);
    let voiced = || (0..shapes.len()).filter(|&i| shapes[i].voiced);
    let middle = voiced().map(|i| melody[i]).sum::<f32>() / voiced().count().max(1) as f32;
    let accent = |what: fn(&super::choose::Accent) -> f32, reach| {
        track(slots, shapes.len(), choice.accents.iter().map(what), reach)
    };
    let mood = |what| linger(choice, slots, shapes.len(), what);
    let lean = accent(|accent| accent.lean, 8);
    let press = accent(|accent| accent.lean, LUNGS);
    let after = accent(|accent| accent.after, 12);
    let (reach, height) = (mood(|mood| mood.reach), mood(|mood| mood.height / 12.0));
    let force = mood(|mood| mood.force);
    let fall = falls(choice, slots, shapes, &melody);
    let build = track(slots, shapes.len(), builds(choice, slots).into_iter(), LUNGS);
    let mut course: Vec<f32> = (0..shapes.len())
        .map(|i| {
            let reach = reach[i] * (1.0 - LET_GO.0 * after[i]);
            let moves = RANGE * (melody[i] - middle - fall[i]);
            middle + RANGE * fall[i] + reach * moves - LET_GO.1 * after[i] + build[i]
        })
        .collect();
    let mut detail: Vec<f32> = fast
        .iter()
        .zip(&slow)
        .map(|(fast, slow)| (fast - slow).clamp(-0.15, 0.15))
        .collect();
    // The accent of a question waits low before the climb, so it can't go up.
    let mut free = vec![1.0; shapes.len()];
    for ending in &choice.endings {
        finish(ending, slots, shapes, &mut course, &mut detail);
        if ending.climbs {
            let start = slots[ending.accent].start / HOP;
            free[start.min(shapes.len())..].fill(0.0);
        }
    }
    let free = smooth(&free, |_| 1.0, 8);
    let contrast = contrast(slots, choice, shapes);
    (0..shapes.len())
        .map(|i| {
            let push = LEAN_PUSH * press[i] - LET_GO.2 * after[i] + choice.widen * contrast[i];
            let lean = LEAN * lean[i] * free[i] * reach[i];
            let steady = 1.0 - 0.3 * (force[i] / 13.0).clamp(0.0, 1.0);
            (course[i] + steady * detail[i] + lean + height[i], push)
        })
        .collect()
}

/// One value for each sound, over time.
fn track(
    slots: &[Slot],
    frames: usize,
    values: impl Iterator<Item = f32>,
    reach: usize,
) -> Vec<f32> {
    let mut out = vec![0.0; frames];
    for (value, slot) in values.zip(slots) {
        // The last frame lies just after the last sound.
        out[slot.start.div_ceil(HOP).min(frames)..].fill(value);
    }
    smooth(&out, |_| 1.0, reach)
}

/// A speaker doesn't change their mind between two sentences and be done with
/// it. This share of the last mood is still there, and fades in this many
/// frames.
const LEFT_OVER: f32 = 0.45;
const FADE: f32 = 160.0;

/// One side of the speaker's mood, over time.
fn linger(
    choice: &Choice,
    slots: &[Slot],
    frames: usize,
    what: fn(&crate::Mood) -> f32,
) -> Vec<f32> {
    let mut out = track(slots, frames, choice.moods.iter().map(what), LUNGS);
    let mut late = out.first().copied().unwrap_or(0.0);
    for now in &mut out {
        late += (*now - late) / FADE;
        *now += LEFT_OVER * (late - *now);
    }
    out
}

/// The straight line through the melody of each sentence, around its middle. A
/// lively melody moves further around that line and doesn't fall any faster.
fn falls(choice: &Choice, slots: &[Slot], shapes: &[Shape], melody: &[f32]) -> Vec<f32> {
    let mut out = vec![0.0; shapes.len()];
    let frame = |sample: usize| (sample / HOP).min(shapes.len());
    for sentence in &choice.sentences {
        let frames = frame(slots[sentence.start].start)..frame(slots[sentence.end - 1].end);
        let voiced = || frames.clone().filter(|&i| shapes[i].voiced);
        let count = voiced().count().max(1) as f32;
        let center = voiced().map(|i| i as f32).sum::<f32>() / count;
        let mean = voiced().map(|i| melody[i]).sum::<f32>() / count;
        let spread: f32 = voiced().map(|i| (i as f32 - center).powi(2)).sum();
        let tilt: f32 = voiced().map(|i| (i as f32 - center) * (melody[i] - mean)).sum();
        for i in frames.clone() {
            out[i] = tilt / spread.max(1.0) * (i as f32 - center);
        }
    }
    out
}

/// What each sound gets of the climb over its sentence, in octaves.
fn builds(choice: &Choice, slots: &[Slot]) -> Vec<f32> {
    let mut out = vec![0.0; slots.len()];
    for sentence in &choice.sentences {
        let mut words = sentence.clone().filter(|&i| choice.settings[i].class != Class::Pause);
        let (Some(first), Some(last)) = (words.next(), words.next_back()) else {
            continue;
        };
        let (start, end) = (slots[first].start, slots[last].end);
        for i in first..=last {
            let middle = (slots[i].start + slots[i].end) / 2;
            let place = (middle - start) as f32 / (end - start).max(1) as f32;
            out[i] = choice.moods[i].build / 12.0 * (place - 0.5);
        }
    }
    out
}

/// Lay the push and the breath of the speaker's mood over the phrase.
pub fn feel(choice: &Choice, slots: &[Slot], shapes: &mut [Shape]) {
    let force = linger(choice, slots, shapes.len(), |mood| mood.force);
    // A whisper is a choice, and starts at once.
    let breath = track(slots, shapes.len(), choice.moods.iter().map(|mood| mood.breath), LUNGS);
    for (shape, (force, breath)) in shapes.iter_mut().zip(force.into_iter().zip(breath)) {
        shape.force = force;
        shape.breath = breath;
    }
}

/// How much louder each syllable is than the rest of its phrase, in dB.
fn contrast(slots: &[Slot], choice: &Choice, shapes: &[Shape]) -> Vec<f32> {
    let mut out = vec![0.0; shapes.len()];
    let pause = |i: usize| choice.settings[i].class == Class::Pause;
    let level: Vec<f32> = shapes.iter().map(Shape::power).collect();
    let weight = |i: usize| if shapes[i].voiced { 1.0 } else { 0.001 };
    let slow = smooth(&level, weight, 14);
    let mut start = 0;
    while start < slots.len() {
        let end = (start..slots.len()).find(|&i| pause(i)).unwrap_or(slots.len());
        if end > start {
            let frame = |sample: usize| (sample / HOP).min(shapes.len());
            let phrase = frame(slots[start].start)..frame(slots[end - 1].end);
            let voiced = || phrase.clone().filter(|&i| shapes[i].voiced);
            let middle = voiced().map(|i| slow[i]).sum::<f32>() / voiced().count().max(1) as f32;
            for i in phrase.clone() {
                out[i] = (slow[i] - middle).clamp(-CONTRAST, CONTRAST);
            }
        }
        start = end + 1;
    }
    smooth(&out, |_| 1.0, 6)
}

/// End a phrase as people do. See [`super::ending`].
fn finish(
    ending: &Ending,
    slots: &[Slot],
    shapes: &[Shape],
    course: &mut [f32],
    detail: &mut [f32],
) {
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
        // The take under it may come from the end of another melody.
        detail[i] *= 1.0 - 0.8 * share;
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

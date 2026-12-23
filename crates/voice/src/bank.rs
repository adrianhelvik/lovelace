//! A person's articulation, measured. Each voice file holds short runs of
//! 5 ms frames from read sentences. A frame describes the spectrum that
//! the vocal tract gives a cycle, how much of each band is turbulence, the
//! pitch and whether the folds were in contact. No waveform is stored.

use std::collections::HashMap;

use super::context;
use super::forest::Forest;

/// Spectral levels on a warped frequency axis, from 0 to 12 kHz.
pub const BANDS: usize = 64;
/// Levels of turbulence relative to the whole band.
pub const AIR: usize = 10;
pub const HOP_SECONDS: f32 = 0.005;

const CLIP: i32 = 31;
const SYMBOLS: usize = 2 * CLIP as usize + 2;
const LONGEST: usize = 15;

#[derive(Clone, Copy, Debug)]
pub struct Take {
    pub symbol: u8,
    pub previous: u8,
    pub next: u8,
    pub word_start: bool,
    pub word_end: bool,
    pub function: bool,
    /// The recording goes on with the next take in the list.
    pub continues: bool,
    /// The folds are in contact at the anchor.
    pub voiced: bool,
    pub stress: u8,
    pub left: u8,
    pub start: usize,
    pub frames: usize,
    /// A steady or closed moment inside the sound, where takes can meet.
    pub anchor: usize,
    /// Pitch at the anchor in octaves around the speaker's register.
    pub pitch: f32,
}

/// Bands that show the shape of a mouth, up to about 5 kHz.
pub const MOUTH: std::ops::Range<usize> = 2..46;
/// Directions in which a mouth mostly moves. Three moments of each sound
/// are described by this many numbers.
pub const MOVES: usize = 8;
pub const MOMENTS: [f32; 3] = [0.2, 0.5, 0.8];

/// The slow spectrum early, midway and late in a sound.
pub type Course = [[f32; MOVES]; 3];

/// What a sound becomes among its neighbours. A vowel after “bl” is much
/// darker than the same vowel after “t”.
pub struct Coarticulation {
    mean: [f32; MOUTH.end - MOUTH.start],
    moves: [[f32; MOUTH.end - MOUTH.start]; MOVES],
    trees: Vec<Forest>,
}

impl Coarticulation {
    fn read(r: &mut Reader) -> Option<Self> {
        if r.u32()? as usize != MOVES {
            return None;
        }
        let mut row = || {
            let mut row = [0.0; MOUTH.end - MOUTH.start];
            for value in &mut row {
                *value = r.f32()?;
            }
            Some(row)
        };
        let mean = row()?;
        let mut moves = [mean; MOVES];
        for slot in &mut moves {
            *slot = row()?;
        }
        let trees = (0..3 * MOVES)
            .map(|_| Forest::read(&mut || r.u8()))
            .collect::<Option<_>>()?;
        Some(Self { mean, moves, trees })
    }

    /// Where a slow spectrum lies along each move.
    pub fn along(&self, level: impl Fn(usize) -> f32) -> [f32; MOVES] {
        self.moves.map(|direction| {
            let bands = direction.iter().zip(&self.mean).zip(MOUTH);
            bands.map(|((a, mean), band)| a * (level(band).max(-45.0) - mean)).sum()
        })
    }

    /// Move a mouth this far along each of the moves.
    pub fn shift(&self, shape: &mut Shape, by: &[f32; MOVES]) {
        for (direction, by) in self.moves.iter().zip(by) {
            for (i, (band, a)) in MOUTH.zip(direction).enumerate() {
                // The highest bands fade into the ones without a model.
                let edge = ((direction.len() - i) as f32 / 8.0).min(1.0);
                shape.spectrum[band] += edge * by * a;
            }
        }
    }

    pub fn expect(&self, features: &[f32]) -> Course {
        let mut course = Course::default();
        for (i, tree) in self.trees.iter().enumerate() {
            course[i / MOVES][i % MOVES] = tree.predict(features);
        }
        course
    }
}

pub struct Bank {
    /// log2 of the speaker's middle register in Hz.
    pub register: f32,
    pub names: Vec<String>,
    pub takes: Vec<Take>,
    pub durations: Forest,
    pub melody: Forest,
    pub coarticulation: Coarticulation,
    /// The course that each take really followed.
    pub courses: Vec<Course>,
    pub pairs: HashMap<(u8, u8), Vec<u32>>,
    /// The usual course of each sound that can be held.
    usual: HashMap<(u8, Beside), Usual>,
    /// Weighted spectrum at each anchor, for judging joins.
    pub joins: Vec<[f32; BANDS]>,
    step: f32,
    spectrum: Vec<i8>,
    air: Vec<i8>,
    pitch: Vec<i16>,
    voiced: Vec<bool>,
    /// How much accented vowels differ in level, in dB. An even reader has a
    /// low number.
    pub evenness: f32,
}

/// What follows a sound and colours all of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Beside {
    R,
    L,
    Other,
}

/// How a speaker usually makes a sound, from its steady moment to its end.
/// Every take has its accidents. They cancel out over many takes of one
/// person, whose mouth reaches nearly the same shape each time.
#[derive(Clone, Debug)]
pub struct Usual {
    path: Vec<Shape>,
    /// How loud an accented one is, in dB.
    pub power: f32,
}

impl Usual {
    /// `done` runs from 0 at the steady moment to 1 at the end.
    pub fn at(&self, done: f32) -> Shape {
        let last = self.path.len() - 1;
        let place = done.clamp(0.0, 1.0) * last as f32;
        let i = (place as usize).min(last);
        self.path[i].toward(&self.path[(i + 1).min(last)], place - i as f32)
    }
}

/// Points on the way to a sound that colours a whole vowel.
const STEPS: usize = 8;
/// Average over this many of the most typical takes.
const USUAL: usize = 24;

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, length: usize) -> Option<&'a [u8]> {
        let (head, tail) = self.0.split_at_checked(length)?;
        self.0 = tail;
        Some(head)
    }

    fn u8(&mut self) -> Option<u8> {
        Some(self.take(1)?[0])
    }

    fn u16(&mut self) -> Option<u16> {
        Some(u16::from_le_bytes(self.take(2)?.try_into().ok()?))
    }

    fn u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }

    fn f32(&mut self) -> Option<f32> {
        Some(f32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }
}

/// Canonical prefix codes with one direct lookup table per group of bands.
struct Codes {
    table: Vec<(u8, u8)>,
}

impl Codes {
    fn new(lengths: &[u8]) -> Option<Self> {
        let mut table = vec![(0, 0); lengths.len() / SYMBOLS << LONGEST];
        for (group, lengths) in lengths.chunks_exact(SYMBOLS).enumerate() {
            let mut order: Vec<usize> = (0..SYMBOLS).collect();
            order.sort_by_key(|&s| (lengths[s], s));
            let mut next = group << LONGEST;
            for symbol in order {
                let length = lengths[symbol];
                if length == 0 || usize::from(length) > LONGEST {
                    return None;
                }
                let end = next + (1 << (LONGEST - usize::from(length)));
                table
                    .get_mut(next..end)?
                    .fill((u8::try_from(symbol).ok()?, length));
                next = end;
            }
        }
        Some(Self { table })
    }
}

struct Bits<'a> {
    bytes: &'a [u8],
    at: usize,
    held: u64,
    count: u32,
}

impl Bits<'_> {
    fn fill(&mut self) {
        while self.count <= 48 {
            let byte = self.bytes.get(self.at).copied().unwrap_or(0);
            self.at += 1;
            self.held = self.held << 8 | u64::from(byte);
            self.count += 8;
        }
    }

    fn peek(&self, bits: u32) -> usize {
        (self.held >> (self.count - bits)) as usize & ((1 << bits) - 1)
    }

    fn symbol(&mut self, codes: &Codes, group: usize) -> i32 {
        self.fill();
        let (symbol, length) = codes.table[group << LONGEST | self.peek(LONGEST as u32)];
        self.count -= u32::from(length);
        if usize::from(symbol) == SYMBOLS - 1 {
            let raw = self.peek(9) as i32 - 256;
            self.count -= 9;
            raw
        } else {
            i32::from(symbol) - CLIP
        }
    }
}

impl Bank {
    pub fn read(bytes: &[u8]) -> Result<Self, String> {
        Self::decode(bytes).ok_or_else(|| "the voice file is damaged".into())
    }

    fn decode(bytes: &[u8]) -> Option<Self> {
        let mut r = Reader(bytes);
        if r.take(8)? != b"LVOICE3\0" {
            return None;
        }
        let register = r.f32()?;
        let step = r.f32()?;
        let count = r.u32()? as usize;
        let frames = r.u32()? as usize;
        if usize::from(r.u16()?) != BANDS || usize::from(r.u16()?) != AIR {
            return None;
        }
        let alphabet = usize::from(r.u16()?);
        let groups = usize::from(r.u16()?);
        let length = r.u32()? as usize;
        let names: Vec<String> = r
            .take(length)?
            .split(|&b| b == 0)
            .filter(|name| !name.is_empty())
            .map(|name| String::from_utf8_lossy(name).into_owned())
            .collect();
        if names.len() != alphabet || groups != BANDS / 4 + 2 {
            return None;
        }
        let mut takes = Vec::with_capacity(count);
        let mut start = 0;
        for _ in 0..count {
            let (symbol, previous, next) = (r.u8()?, r.u8()?, r.u8()?);
            let flags = r.u8()?;
            let (stress, left) = (r.u8()?, r.u8()?);
            let (length, anchor) = (usize::from(r.u16()?), usize::from(r.u16()?));
            let pitch = f32::from(r.u16()? as i16) / 1200.0;
            if length == 0 || anchor >= length || usize::from(symbol) >= alphabet {
                return None;
            }
            takes.push(Take {
                symbol,
                previous,
                next,
                word_start: flags & 1 != 0,
                word_end: flags & 2 != 0,
                function: flags & 4 != 0,
                continues: flags & 16 == 0,
                voiced: flags & 32 != 0,
                stress,
                left,
                start,
                frames: length,
                anchor: start + anchor,
                pitch,
            });
            start += length;
        }
        if start != frames {
            return None;
        }
        let packed = r.take(frames.div_ceil(8))?;
        let voiced = (0..frames)
            .map(|i| packed[i / 8] >> (7 - i % 8) & 1 != 0)
            .collect();
        let codes = Codes::new(r.take(groups * SYMBOLS)?)?;
        let length = r.u32()? as usize;
        let mut trees = Reader(r.take(length)?);
        let durations = Forest::read(&mut || trees.u8())?;
        let melody = Forest::read(&mut || trees.u8())?;
        let coarticulation = Coarticulation::read(&mut trees)?;
        let length = r.u32()? as usize;
        let payload = r.take(length)?;
        let mut bank = Self {
            register,
            names,
            durations,
            melody,
            coarticulation,
            courses: Vec::with_capacity(count),
            pairs: HashMap::new(),
            usual: HashMap::new(),
            joins: Vec::with_capacity(count),
            step,
            spectrum: Vec::with_capacity(frames * BANDS),
            air: Vec::with_capacity(frames * AIR),
            pitch: Vec::with_capacity(frames),
            voiced,
            evenness: 1.0,
            takes,
        };
        bank.frames(&codes, payload)?;
        bank.index();
        bank.usual = bank.learn_usual();
        bank.evenness = bank.vary();
        Some(bank)
    }

    fn vary(&self) -> f32 {
        let accented = |t: &&Take| t.stress == 1 && t.voiced && !t.function;
        let levels: Vec<f32> = self
            .takes
            .iter()
            .filter(accented)
            .step_by(4)
            .map(|t| self.at(t.anchor as f32, t.start, t.start + t.frames).power())
            .collect();
        let count = levels.len().max(1) as f32;
        let middle = levels.iter().sum::<f32>() / count;
        let spread = levels.iter().map(|x| (x - middle).powi(2)).sum::<f32>() / count;
        spread.sqrt().max(1.0)
    }

    fn learn_usual(&self) -> HashMap<(u8, Beside), Usual> {
        let mut candidates: HashMap<_, Vec<usize>> = HashMap::new();
        for (index, take) in self.takes.iter().enumerate() {
            let class = context::class(&self.names[usize::from(take.symbol)]);
            if class.sonorant() && take.voiced && take.frames >= 12 {
                let key = (take.symbol, self.beside(take.next));
                candidates.entry(key).or_default().push(index);
            }
        }
        candidates
            .into_iter()
            .map(|(key, mut all)| {
                // An accent brings the mouth all the way.
                let accented = |&take: &usize| self.takes[take].stress == 1;
                if all.iter().filter(|t| accented(t)).count() >= 12 {
                    all.retain(accented);
                }
                let every = all.len().div_ceil(128);
                let some: Vec<_> = all
                    .into_iter()
                    .step_by(every)
                    .map(|take| (take, self.mouth(self.steady(take))))
                    .collect();
                let steps = if key.1 == Beside::Other { 1 } else { STEPS };
                (key, self.usual_of(&some, steps))
            })
            .collect()
    }

    /// Average the takes around the one that is least far from all others.
    fn usual_of(&self, some: &[(usize, Vec<f32>)], steps: usize) -> Usual {
        let far = |a: &[f32], b: &[f32]| {
            let sum: f32 = a.iter().zip(b).map(|(a, b)| (a - b).powi(2)).sum();
            sum.sqrt()
        };
        let apart = |mouth: &[f32]| some.iter().map(|(_, m)| far(mouth, m)).sum::<f32>();
        let middle = some
            .iter()
            .map(|(_, mouth)| (apart(mouth), mouth))
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map_or(&[][..], |(_, mouth)| mouth);
        let mut near: Vec<_> = some.iter().map(|(t, m)| (far(m, middle), *t)).collect();
        near.sort_by(|a, b| a.0.total_cmp(&b.0));
        near.truncate(USUAL.min(some.len().div_ceil(2)));
        let share = 1.0 / near.len() as f32;
        let path = (0..steps)
            .map(|step| {
                let mut sum = Shape {
                    spectrum: [0.0; BANDS],
                    voiced: true,
                    ..Shape::default()
                };
                for &(_, index) in &near {
                    let take = &self.takes[index];
                    let from = self.steady(index) as f32;
                    let left = (take.start + take.frames - 1) as f32 - from;
                    let at = from + left * step as f32 / (steps - 1).max(1) as f32;
                    let one = self.at(at, take.start, take.start + take.frames);
                    let power = one.power();
                    for (sum, level) in sum.spectrum.iter_mut().zip(one.spectrum) {
                        *sum += share * (level - power);
                    }
                    for (sum, level) in sum.air.iter_mut().zip(one.air) {
                        *sum += share * level.min(-7.0);
                    }
                }
                sum
            })
            .collect();
        let mut powers: Vec<f32> = some.iter().map(|(take, _)| self.power(*take)).collect();
        powers.sort_by(f32::total_cmp);
        Usual {
            path,
            power: powers[powers.len() / 2],
        }
    }

    /// How loud a take is where it can wait.
    pub fn power(&self, index: usize) -> f32 {
        let take = &self.takes[index];
        self.at(self.steady(index) as f32, take.start, take.start + take.frames).power()
    }

    fn beside(&self, next: u8) -> Beside {
        match self.names[usize::from(next)].as_str() {
            "r" => Beside::R,
            "l" => Beside::L,
            _ => Beside::Other,
        }
    }

    /// How this speaker usually holds a sound, before another sound of the same
    /// word or with nothing to colour it. A weak vowel
    /// has no shape of its own to hold: it's one thing in “roses” and another
    /// in “the”. Singers open it to the vowel of “cup”.
    pub fn usually(&self, symbol: u8, next: Option<u8>) -> Option<&Usual> {
        let symbol = match self.names[usize::from(symbol)].as_str() {
            "ax" => self.symbol("ah")?,
            _ => symbol,
        };
        let of = |beside| self.usual.get(&(symbol, beside));
        next.and_then(|next| of(self.beside(next)))
            .or_else(|| of(Beside::Other))
    }

    /// Where a take can wait. A gliding vowel opens first and turns late.
    fn steady(&self, index: usize) -> usize {
        let take = &self.takes[index];
        if context::glides(&self.names[usize::from(take.symbol)]) {
            take.start + (0.32 * take.frames as f32) as usize
        } else {
            take.anchor
        }
    }

    /// The bands that tell mouths apart, without the loudness.
    fn mouth(&self, frame: usize) -> Vec<f32> {
        let row = &self.spectrum[frame * BANDS..][MOUTH];
        let mean = row.iter().map(|&x| f32::from(x)).sum::<f32>() / row.len() as f32;
        row.iter().map(|&x| (f32::from(x) - mean) * self.step).collect()
    }

    /// Levels change little from one frame or band to the next. The file
    /// stores the difference from a prediction and starts afresh each run.
    fn frames(&mut self, codes: &Codes, payload: &[u8]) -> Option<()> {
        let mut bits = Bits {
            bytes: payload,
            at: 0,
            held: 0,
            count: 0,
        };
        let mut fresh = true;
        for take in &self.takes {
            for _ in 0..take.frames {
                let row = self.spectrum.len();
                let mut up = [-13_i32; BANDS];
                let mut air = [0_i32; AIR];
                let mut pitch = 0;
                if !fresh {
                    for (value, &old) in up.iter_mut().zip(&self.spectrum[row - BANDS..]) {
                        *value = i32::from(old);
                    }
                    let last = self.air.len() - AIR;
                    for (value, &old) in air.iter_mut().zip(&self.air[last..]) {
                        *value = i32::from(old);
                    }
                    pitch = i32::from(*self.pitch.last()?);
                }
                fresh = false;
                let (mut left, mut corner) = (up[0], up[0]);
                for (band, &above) in up.iter().enumerate() {
                    let guess = (29 * above + 26 * left - 23 * corner + 16) >> 5;
                    let value = guess + bits.symbol(codes, band / 4);
                    self.spectrum.push(i8::try_from(value).ok()?);
                    left = value;
                    corner = above;
                }
                for old in air {
                    let value = old + bits.symbol(codes, BANDS / 4);
                    self.air.push(i8::try_from(value).ok()?);
                }
                pitch += bits.symbol(codes, BANDS / 4 + 1);
                self.pitch.push(i16::try_from(pitch).ok()?);
            }
            fresh = !take.continues;
        }
        // The reader may look a few bytes ahead, but never run on empty.
        (bits.at <= payload.len() + 8).then_some(())
    }

    fn index(&mut self) {
        for (i, pair) in self.takes.windows(2).enumerate() {
            if pair[0].continues {
                self.pairs
                    .entry((pair[0].symbol, pair[1].symbol))
                    .or_default()
                    .push(i as u32);
            }
        }
        let mut weights = [0.0_f32; BANDS];
        for (weight, hz) in weights.iter_mut().zip(band_hz()) {
            *weight = crate::interpolate(
                hz,
                &[
                    (0.0, 0.4),
                    (200.0, 0.8),
                    (400.0, 1.0),
                    (3500.0, 1.0),
                    (6000.0, 0.6),
                    (12_000.0, 0.3),
                ],
            );
        }
        let norm = weights.iter().map(|w| w * w).sum::<f32>().sqrt();
        for take in &self.takes {
            let mut join = [0.0; BANDS];
            for (i, value) in join.iter_mut().enumerate() {
                let level = f32::from(self.spectrum[take.anchor * BANDS + i]) * self.step;
                *value = level.max(-45.0) * weights[i] / norm;
            }
            self.joins.push(join);
        }
        for take in &self.takes {
            self.courses.push(self.course(take));
        }
    }

    fn course(&self, take: &Take) -> Course {
        MOMENTS.map(|moment| {
            let middle = take.start + (moment * take.frames as f32) as usize;
            let reach = (take.frames / 8).max(1);
            let end = take.start + take.frames;
            let first = middle.saturating_sub(reach).clamp(take.start, end - 1);
            let last = (middle + reach).min(end).max(first + 1);
            let mut slow = self.coarticulation.mean.map(|x| -x);
            for frame in first..last {
                let row = &self.spectrum[frame * BANDS..][MOUTH];
                for (sum, &level) in slow.iter_mut().zip(row) {
                    *sum += (f32::from(level) * self.step).max(-45.0) / (last - first) as f32;
                }
            }
            self.coarticulation
                .moves
                .map(|direction| direction.iter().zip(&slow).map(|(a, b)| a * b).sum())
        })
    }

    pub fn symbol(&self, name: &str) -> Option<u8> {
        self.names.iter().position(|n| n == name).map(|i| i as u8)
    }

    /// Read between two frames of one take.
    pub fn at(&self, position: f32, first: usize, end: usize) -> Shape {
        let position = position.clamp(first as f32, (end - 1) as f32);
        let low = position as usize;
        let high = (low + 1).min(end - 1);
        let amount = position - low as f32;
        let mut shape = Shape::default();
        for (i, value) in shape.spectrum.iter_mut().enumerate() {
            let a = f32::from(self.spectrum[low * BANDS + i]);
            let b = f32::from(self.spectrum[high * BANDS + i]);
            *value = (a + amount * (b - a)) * self.step;
        }
        for (i, value) in shape.air.iter_mut().enumerate() {
            let a = f32::from(self.air[low * AIR + i]);
            let b = f32::from(self.air[high * AIR + i]);
            *value = (a + amount * (b - a)) * 3.0;
        }
        let (a, b) = (f32::from(self.pitch[low]), f32::from(self.pitch[high]));
        shape.pitch = (a + amount * (b - a)) * 8.0 / 1200.0;
        shape.voiced = self.voiced[if amount < 0.5 { low } else { high }];
        shape
    }
}

/// The state of a mouth and larynx at one instant.
#[derive(Clone, Copy, Debug)]
pub struct Shape {
    /// dB, relative to the speaker's strong vowels.
    pub spectrum: [f32; BANDS],
    /// dB, relative to the band. Zero is all noise.
    pub air: [f32; AIR],
    /// Octaves above the speaker's register.
    pub pitch: f32,
    pub voiced: bool,
    /// How exactly the folds repeat, from 0 for a talker to 1 for a singer.
    pub poise: f32,
    /// Extra push from the lungs behind a high accent in speech, in dB. See
    /// [`Colour::force`](crate::Colour::force).
    pub push: f32,
    /// What the speaker's [`Mood`](crate::Mood) adds to the controls of the
    /// same names, in song as well.
    pub force: f32,
    pub breath: f32,
}

impl Shape {
    /// The same mouth and larynx, as loud and as high as `other`.
    pub fn like(mut self, other: &Self) -> Self {
        let gap = other.power() - self.power();
        for level in &mut self.spectrum {
            *level += gap;
        }
        self.pitch = other.pitch;
        self
    }

    /// Total level of the bands that carry a vowel, in dB.
    pub fn power(&self) -> f32 {
        let sum: f32 = self.spectrum[4..32]
            .iter()
            .map(|level| 10.0_f32.powf(level / 10.0))
            .sum();
        10.0 * sum.max(1e-12).log10()
    }

    /// Part of the way from this shape to another. Contact doesn't blend.
    pub fn toward(&self, other: &Self, amount: f32) -> Self {
        let mut out = *self;
        for (x, y) in out.spectrum.iter_mut().zip(&other.spectrum) {
            *x += amount * (y - *x);
        }
        for (x, y) in out.air.iter_mut().zip(&other.air) {
            *x += amount * (y - *x);
        }
        out.pitch += amount * (other.pitch - out.pitch);
        out.poise += amount * (other.poise - out.poise);
        out.push += amount * (other.push - out.push);
        out.force += amount * (other.force - out.force);
        out.breath += amount * (other.breath - out.breath);
        if amount >= 0.5 {
            out.voiced = other.voiced;
        }
        out
    }
}

impl Default for Shape {
    fn default() -> Self {
        Self {
            spectrum: [-90.0; BANDS],
            air: [0.0; AIR],
            pitch: 0.0,
            voiced: false,
            poise: 0.0,
            push: 0.0,
            force: 0.0,
            breath: 0.0,
        }
    }
}

/// Center frequencies, dense where an ear separates neighbouring harmonics.
pub fn band_hz() -> impl Iterator<Item = f32> {
    let top = (12_000.0_f32 / 700.0).ln_1p();
    (0..BANDS).map(move |i| 700.0 * (top * i as f32 / (BANDS - 1) as f32).exp_m1())
}

pub const AIR_HZ: [f32; AIR] = [
    0.0, 500.0, 1000.0, 1700.0, 2500.0, 3500.0, 4800.0, 6500.0, 9000.0, 12_000.0,
];

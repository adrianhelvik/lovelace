//! Hear how someone moves their voice, while they do it. Every 5 ms the ear
//! finds the pitch, the shape of the mouth and the air in the sound. It is
//! plain signal analysis, close to how the voice files were measured: pitch
//! after YIN (de Cheveigné and Kawahara, 2002), the spectrum after
//! CheapTrick (Morise, 2015) and air from the gaps between harmonics.

use std::sync::Arc;

use rustfft::{num_complex::Complex32, Fft, FftPlanner};

use crate::bank::{band_hz, Shape, AIR, AIR_HZ};
use crate::motion::HOP;
use crate::SAMPLE_RATE;

const RATE: f32 = SAMPLE_RATE as f32;
const SIZE: usize = 2048;
const HALF: usize = SIZE / 2;
/// The ear looks at the middle of what it has heard in the last 50 ms.
pub const LAG: usize = 600;
const LONGEST: usize = (RATE / 65.0) as usize;
const SHORTEST: usize = (RATE / 1000.0) as usize;
/// Samples compared for each candidate period.
const SPAN: usize = 480;
const KEPT: usize = 4096;
/// Folds never repeat themselves exactly, and that also fills the gaps
/// between harmonics. These lines turn what the ear reads there into the air
/// of the voice files. Fitted to 17,000 frames from two speakers.
const TRUST: [(f32, f32); AIR] = [
    (-60.0, 0.0),
    (-50.7, 0.04),
    (-41.8, 0.09),
    (-29.2, 0.21),
    (-14.7, 0.49),
    (-5.3, 0.71),
    (-4.6, 0.51),
    (-3.7, 0.38),
    (-3.8, 0.63),
    (0.0, 0.0),
];
/// Pitch assumed for sound without one, as in CheapTrick.
const UNVOICED: f32 = 500.0;

/// Histories of the pitch kept in mind.
const PATHS: usize = 12;

/// dB before the ear has heard anyone. Fainter voices stay faint.
const FAINT: f32 = -50.0;
/// People go this many dB above their own strong vowels in one frame of a
/// hundred (28 actors, 30 seconds each).
const SHOUT: f32 = 8.0;
/// Voiced frames before the ear lets someone go that far.
const ACQUAINTED: f32 = 200.0;

#[derive(Clone, Copy)]
struct Path {
    lag: usize,
    cost: f32,
}

pub struct Ear {
    forward: Arc<dyn Fft<f32>>,
    inverse: Arc<dyn Fft<f32>>,
    scratch: Vec<Complex32>,
    work: Vec<Complex32>,
    power: Vec<f32>,
    smooth: Vec<f32>,
    sum: Vec<f64>,
    heard: Vec<f32>,
    still: Vec<f32>,
    count: usize,
    difference: Vec<f32>,
    paths: Vec<Path>,
    before: Vec<Path>,
    period: f32,
    doubt: usize,
    climb: f32,
    /// dB of a strong vowel from this speaker, learned as they go.
    level: f32,
    /// Voiced frames heard from this speaker.
    known: usize,
    bands: Vec<f32>,
    register: f32,
    poise: f32,
    /// Slow input rumble is removed first.
    rumble: (f32, f32),
}

impl Ear {
    /// `register` is the middle of the voice that will answer, in Hz.
    pub fn new(register: f32) -> Self {
        let mut planner = FftPlanner::new();
        let forward = planner.plan_fft_forward(SIZE);
        let inverse = planner.plan_fft_inverse(SIZE);
        let scratch = forward
            .get_inplace_scratch_len()
            .max(inverse.get_inplace_scratch_len());
        Self {
            forward,
            inverse,
            scratch: vec![Complex32::default(); scratch],
            work: vec![Complex32::default(); SIZE],
            power: vec![0.0; HALF + 1],
            smooth: vec![0.0; HALF + 1],
            sum: vec![0.0; HALF + 2],
            heard: vec![0.0; KEPT],
            still: vec![0.0; 2 * LAG],
            count: 0,
            difference: vec![1.0; LONGEST + 2],
            paths: Vec::with_capacity(PATHS),
            before: Vec::with_capacity(PATHS),
            period: 0.0,
            doubt: 0,
            climb: 0.0,
            level: FAINT,
            known: 0,
            bands: band_hz().collect(),
            register: register.log2(),
            poise: 0.0,
            rumble: (0.0, 0.0),
        }
    }

    /// Expect someone new, who may be louder or softer.
    pub fn meet(&mut self) {
        self.level = FAINT;
        self.known = 0;
    }

    /// Listen to some samples at 24 kHz. `found` gets a shape for every
    /// [`HOP`] of them, describing the sound [`LAG`] samples ago.
    pub fn hear(&mut self, input: &[f32], mut found: impl FnMut(Shape)) {
        for &sample in input {
            let sample = if sample.is_finite() { sample } else { 0.0 };
            let clean = sample - self.rumble.0 + 0.985 * self.rumble.1;
            self.rumble = (sample, clean);
            self.heard[self.count % KEPT] = clean;
            self.count += 1;
            if self.count % HOP == 0 {
                let shape = self.look();
                found(shape);
            }
        }
    }

    /// A sample counted from the moment under study.
    fn near(&self, offset: isize) -> f32 {
        let at = self.count as isize - LAG as isize + offset;
        if at < 0 || at >= self.count as isize {
            0.0
        } else {
            self.heard[at as usize % KEPT]
        }
    }

    fn look(&mut self) -> Shape {
        let hz = self.pitch();
        let voiced = hz > 0.0;
        let mut shape = Shape {
            voiced,
            pitch: if voiced {
                hz.log2() - self.register
            } else {
                0.0
            },
            ..Shape::default()
        };
        self.envelope(if voiced { hz } else { UNVOICED });
        let step = RATE / SIZE as f32;
        for (level, &hz) in shape.spectrum.iter_mut().zip(&self.bands) {
            let at = (hz / step).min((HALF - 1) as f32);
            let i = at as usize;
            let mix = self.smooth[i] + (at - i as f32) * (self.smooth[i + 1] - self.smooth[i]);
            *level = 10.0 / std::f32::consts::LN_10 * mix;
        }
        let strength = shape.spectrum[3..20].iter().sum::<f32>() / 17.0;
        if voiced {
            // Follow a louder voice in half a second and forget it in ten.
            // From a stranger, the loudest vowel so far is the best guess at
            // a strong one. The better the ear knows them, the more they can
            // raise their voice before it changes its mind.
            let pull = if strength > self.level { 0.01 } else { 0.0005 };
            self.level += (strength - self.level).max(-30.0) * pull;
            self.known += 1;
            let room = SHOUT * (self.known as f32 / ACQUAINTED).clamp(0.4, 1.0);
            self.level = self.level.max(strength - room);
            self.air(hz, &mut shape.air);
            shape.poise = self.poise;
        } else {
            // A sentence can start with an S. The strongest band of a hiss
            // stays below the same line.
            let peak = shape.spectrum.iter().copied().fold(FAINT, f32::max);
            self.level = self.level.max(peak - SHOUT);
        }
        for level in &mut shape.spectrum {
            *level = (*level - self.level).max(-90.0);
        }
        shape
    }

    /// The shortest period after which the wave repeats itself.
    fn pitch(&mut self) -> f32 {
        let start = -((SPAN / 2 + LONGEST / 2) as isize);
        let mut energy = 0.0;
        let mut wave = [0.0_f32; SPAN + LONGEST + 1];
        for (i, x) in wave.iter_mut().enumerate() {
            *x = self.near(start + i as isize);
            energy += *x * *x;
        }
        // In vibrato the high harmonics fall out of step first, so the pitch
        // is found in the low ones.
        let open = wave;
        let mut low = 0.0;
        for pass in 0..2 {
            let mut slow = 0.0;
            for i in 0..wave.len() {
                let i = if pass == 0 { i } else { wave.len() - 1 - i };
                slow += 0.3 * (wave[i] - slow);
                wave[i] = slow;
            }
        }
        for x in &wave {
            low += x * x;
        }
        // Creak repeats itself badly, but like all voice it is strong in the
        // lowest bands. A hiss is not.
        let deep = low / (energy + 1e-12);
        let quiet = 10.0 * (energy / wave.len() as f32 + 1e-12).log10() < self.level - 42.0;
        let mut total = 0.0;
        for lag in 1..=LONGEST {
            let sum: f32 = wave[..SPAN]
                .iter()
                .zip(&wave[lag..])
                .map(|(a, b)| (a - b) * (a - b))
                .sum();
            total += sum;
            self.difference[lag] = sum * lag as f32 / total.max(1e-9);
        }
        self.follow();
        let d = &self.difference;
        let best = self.paths.first().map(|path| path.lag);
        let mut sure = if self.period > 0.0 { 0.42 } else { 0.24 };
        if deep > 0.45 {
            sure += 0.3;
        }
        // A mouth full of breath also rings in its low bands, but there the
        // whole wave never comes back. 0 is a perfect copy, 1 is no relation.
        let strange = |lag: usize| {
            let (mut apart, mut both) = (0.0, 1e-12);
            for (a, b) in open[..SPAN].iter().zip(&open[lag..]) {
                apart += (a - b) * (a - b);
                both += a * a + b * b;
            }
            apart / both
        };
        let Some(lag) = best.filter(|&l| !quiet && d[l] < sure && strange(l) < 0.7) else {
            // One bad frame in a vowel is a slip, not a consonant.
            self.doubt += 1;
            if self.doubt > 1 || quiet {
                self.period = 0.0;
                self.paths.clear();
            }
            return if self.period > 0.0 {
                RATE / self.period
            } else {
                0.0
            };
        };
        self.doubt = 0;
        let before = self.period;
        let (l, c, r) = (d[lag - 1], d[lag], d[lag + 1]);
        let bend = l - 2.0 * c + r;
        let shift = if bend > 1e-9 {
            0.5 * (l - r) / bend
        } else {
            0.0
        };
        self.period = lag as f32 + shift.clamp(-0.5, 0.5);
        // How fast the pitch climbs, in e-folds per sample.
        let climb = if before > 0.0 {
            ((before / self.period).ln() / HOP as f32).clamp(-2e-4, 2e-4)
        } else {
            0.0
        };
        self.climb += 0.4 * (climb - self.climb);
        RATE / self.period
    }

    /// Extend the likeliest histories of the pitch by one frame. In a fast
    /// glide a harmonic may repeat better than the voice itself for a moment,
    /// but no larynx jumps there and back. The best path comes first.
    fn follow(&mut self) {
        std::mem::swap(&mut self.paths, &mut self.before);
        self.paths.clear();
        let d = &self.difference;
        for lag in SHORTEST..LONGEST {
            if d[lag] >= d[lag - 1] || d[lag] > d[lag + 1] || d[lag] > 0.9 {
                continue;
            }
            // Twice the period repeats as well as the period itself.
            let cost = d[lag] + 0.03 * (lag as f32 / SHORTEST as f32).log2();
            let past = self
                .before
                .iter()
                .map(|path| {
                    let leap = (lag as f32 / path.lag as f32).log2().abs();
                    0.9 * path.cost + 0.5 * (leap - 0.04).max(0.0)
                })
                .reduce(f32::min)
                .unwrap_or(0.0);
            let path = Path {
                lag,
                cost: cost + past,
            };
            let at = self.paths.partition_point(|p| p.cost <= path.cost);
            if at < PATHS {
                self.paths.truncate(PATHS - 1);
                self.paths.insert(at, path);
            }
        }
    }

    /// Spectrum of a window that spans `periods` of `hz`. Its shape is Hann
    /// and its power is one.
    fn window(&mut self, hz: f32, periods: f32) -> f32 {
        let half = ((0.5 * periods * RATE / hz) as usize).min(LAG - 1).max(8);
        let shape = |i: isize| 0.5 + 0.5 * (std::f32::consts::PI * i as f32 / half as f32).cos();
        let reach = half as isize;
        // Stretch time so that a moving pitch stands still.
        let climb = if hz == UNVOICED { 0.0 } else { self.climb };
        for i in -reach..=reach {
            let t = i as f32;
            let at = t - 0.5 * climb * t * t;
            let low = at.floor();
            let [a, b, c, d] = [-1, 0, 1, 2].map(|k| self.near(low as isize + k));
            let x = at - low;
            self.still[(i + reach) as usize] = b + 0.5
                * x
                * (c - a + x * (2.0 * a - 5.0 * b + 4.0 * c - d + x * (3.0 * (b - c) + d - a)));
        }
        let (mut sum, mut square, mut mean) = (0.0, 0.0, 0.0);
        for i in -reach..=reach {
            let w = shape(i);
            sum += w;
            square += w * w;
            mean += w * self.still[(i + reach) as usize];
        }
        mean /= sum;
        self.work.fill(Complex32::default());
        for i in -reach..=reach {
            let value = shape(i) * (self.still[(i + reach) as usize] - mean) / square.sqrt();
            self.work[i.rem_euclid(SIZE as isize) as usize].re = value;
        }
        self.forward
            .process_with_scratch(&mut self.work, &mut self.scratch);
        for (power, z) in self.power.iter_mut().zip(&self.work) {
            *power = z.norm_sqr();
        }
        sum / square.sqrt()
    }

    /// Natural log power of the mouth and folds, without the harmonics.
    fn envelope(&mut self, hz: f32) {
        self.window(hz, 3.0);
        let step = RATE / SIZE as f32;
        // The window hides what is below the first harmonic.
        let first = ((hz / step) as usize).min(HALF);
        for i in 0..first / 2 + 1 {
            let mirror = self.power[first - i];
            self.power[i] = self.power[i].max(mirror);
        }
        // Average over two thirds of the distance between harmonics.
        for i in 0..=HALF {
            self.sum[i + 1] = self.sum[i] + f64::from(self.power[i]);
        }
        let reach = hz / 3.0 / step;
        let area = |at: f32, sum: &[f64]| {
            // Reflect at both ends.
            let read = |at: f32| {
                let i = (at as usize).min(HALF);
                sum[i] + f64::from(at - i as f32) * (sum[i + 1] - sum[i])
            };
            let end = (HALF + 1) as f32;
            if at < 0.0 {
                -read(-at)
            } else if at > end {
                2.0 * read(end) - read(2.0 * end - at)
            } else {
                read(at)
            }
        };
        for i in 0..=HALF {
            let middle = i as f32 + 0.5;
            let power = (area(middle + reach, &self.sum) - area(middle - reach, &self.sum)) as f32
                / (2.0 * reach);
            let level = (power.max(0.0) + 1e-12).ln();
            self.work[i] = Complex32::new(level, 0.0);
            if i > 0 {
                self.work[SIZE - i] = Complex32::new(level, 0.0);
            }
        }
        // Remove what is left of the harmonics, and undo the blur.
        self.inverse
            .process_with_scratch(&mut self.work, &mut self.scratch);
        for i in 0..SIZE {
            let time = i.min(SIZE - i) as f32 / RATE;
            let x = std::f32::consts::PI * hz * time;
            let still = if x < 1e-4 { 1.0 } else { x.sin() / x };
            let sharp = 1.3 - 0.3 * (2.0 * x).cos();
            self.work[i] *= still * sharp / SIZE as f32;
        }
        self.forward
            .process_with_scratch(&mut self.work, &mut self.scratch);
        for (level, z) in self.smooth.iter_mut().zip(&self.work) {
            *level = z.re;
        }
    }

    /// Over four periods the harmonics vanish halfway between each other.
    /// What remains there is air.
    fn air(&mut self, hz: f32, air: &mut [f32; AIR]) {
        let periods = 4.0_f32.min(1.99 * LAG as f32 / RATE * hz);
        let gain = self.window(hz, periods);
        let step = RATE / SIZE as f32;
        let at = |hz: f32, power: &[f32]| {
            let bin = (hz / step).min((HALF - 1) as f32);
            let i = bin as usize;
            power[i] + (bin - i as f32) * (power[i + 1] - power[i])
        };
        let mut gaps = 0.0;
        for ((slot, &center), (rest, trust)) in air.iter_mut().zip(&AIR_HZ).zip(TRUST) {
            let width = (0.3 * center).max(1.6 * hz);
            let from = ((center - width) / hz).ceil().max(1.0) as usize;
            let to = (((center + width).min(0.5 * RATE - 2.0 * hz)) / hz) as usize;
            let from = from.min(to.saturating_sub(2)).max(1);
            let (mut tone, mut noise) = (0.0, 0.0);
            for k in from..=to.max(from) {
                let k = k as f32;
                tone += at(k * hz, &self.power);
                noise += 0.5 * (at((k - 0.5) * hz, &self.power) + at((k + 0.5) * hz, &self.power));
            }
            // A line of power p reads as p times the gain squared. Spread
            // out until the next harmonic it is as strong as noise of p
            // times the period.
            let tone = (tone - noise).max(0.0) / (gain * gain) * RATE / hz;
            let read = 10.0 * ((noise + 1e-12) / (noise + tone + 1e-12)).log10();
            let read = read.clamp(-60.0, 0.0);
            // Whatever else fills the gaps, there is no more air than that.
            *slot = (rest + trust * read).min(read);
            if (3000.0..7000.0).contains(&center) {
                gaps += read / 3.0;
            }
        }
        // Folds that repeat exactly leave the gaps between high harmonics
        // empty. Talkers read near -2 dB there, and trained singers -13.
        let poise = ((-4.0 - gaps) / 7.0).clamp(0.0, 1.0);
        self.poise += 0.1 * (poise - self.poise);
    }
}

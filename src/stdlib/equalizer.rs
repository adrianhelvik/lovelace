//! The equalizer: seven bands on one curve, in one effect.
//!
//! The bands, from low to high: a low cut, a low shelf, three bells, a high
//! shelf and a high cut. Each band is one or more [`Coeffs`] sections in a
//! row, and the bands run one after the other, so the response of the whole
//! effect is the product of the bands' responses.
//!
//! Each band matches the single-purpose effect it stands for:
//!
//! - the low cut is `hpf` and the high cut is `lpf`, with the same
//!   resonance and the same 12, 24 or 48 dB per octave slopes,
//! - a bell is `eq_peak`,
//! - the shelves are the shelves of `eq`, whose steepness is 0.707.
//!
//! Every value moves smoothly. A new frequency, gain, Q or resonance glides
//! there over about 20 ms, and the coefficients follow every 16 frames. A band
//! that turns on or off fades: a bell or a shelf by its gain, a cut by a
//! blend with the dry signal. A cut with a new slope blends from the old
//! filter to the new one. So a value that jumps, as a curve's value does at
//! the start of every block, makes no click.
//!
//! The values of a band are also four plain numbers (see
//! [`Band::values`]), so a host can store the whole effect as 28 numbers.

use crate::audio::graph::{downcastable, state_source, Processor, ProcessContext, MAX_CHANNELS};
use crate::stdlib::biquad::{Coeffs, Section};
use crate::stdlib::filter::resonance_to_q;

/// What a band does to the sound.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BandKind {
    /// A high-pass: removes what is below the frequency.
    LowCut,
    LowShelf,
    Bell,
    HighShelf,
    /// A low-pass: removes what is above the frequency.
    HighCut,
}

impl BandKind {
    pub fn is_cut(self) -> bool {
        matches!(self, BandKind::LowCut | BandKind::HighCut)
    }
}

/// The values of one band. A cut uses `res` and `slope`. A bell or a shelf
/// uses `gain` and `q`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Band {
    pub freq: f64,
    /// dB.
    pub gain: f64,
    /// A bell's width: the frequency over the width of the band. A shelf's
    /// steepness, from 0.1 to 1.
    pub q: f64,
    /// A cut's resonance, from 0 (none) to 1, as for `lpf` and `hpf`.
    pub res: f64,
    /// A cut's slope in dB per octave: 12, 24 or 48.
    pub slope: u32,
    pub on: bool,
}

/// How many numbers one band is stored as.
pub const VALUES_PER_BAND: usize = 4;

/// One band of the equalizer: its name in `.lace`, what it does, and the
/// values a new equalizer starts with.
#[derive(Debug, Clone, Copy)]
pub struct BandSlot {
    /// The band's named argument in `.lace` (`low_cut: { … }`), and the start
    /// of its value names (`low_cut_freq`).
    pub name: &'static str,
    pub kind: BandKind,
    pub default: Band,
}

const fn cut(freq: f64) -> Band {
    Band { freq, gain: 0.0, q: 0.707, res: 0.0, slope: 24, on: false }
}

const fn flat(freq: f64, q: f64) -> Band {
    Band { freq, gain: 0.0, q, res: 0.0, slope: 24, on: true }
}

/// The steepness of a shelf of `eq`.
pub const SHELF_STEEPNESS: f64 = 0.707;

/// The seven bands, from low to high. A new equalizer is flat: every band
/// sits at a common frequency, the gains are 0 dB and the cuts are off.
pub const BANDS: [BandSlot; 7] = [
    BandSlot { name: "low_cut", kind: BandKind::LowCut, default: cut(40.0) },
    BandSlot { name: "low_shelf", kind: BandKind::LowShelf, default: flat(100.0, SHELF_STEEPNESS) },
    BandSlot { name: "bell1", kind: BandKind::Bell, default: flat(250.0, 1.0) },
    BandSlot { name: "bell2", kind: BandKind::Bell, default: flat(1000.0, 1.0) },
    BandSlot { name: "bell3", kind: BandKind::Bell, default: flat(4000.0, 1.0) },
    BandSlot { name: "high_shelf", kind: BandKind::HighShelf, default: flat(8000.0, SHELF_STEEPNESS) },
    BandSlot { name: "high_cut", kind: BandKind::HighCut, default: cut(18000.0) },
];

/// How many numbers the whole equalizer is stored as.
pub const VALUE_COUNT: usize = BANDS.len() * VALUES_PER_BAND;

/// The names of a band's four stored numbers, in order, for a cut and for a
/// bell or a shelf. A value's full name is the band's name, `_` and this.
pub fn value_names(kind: BandKind) -> [&'static str; VALUES_PER_BAND] {
    if kind.is_cut() { ["freq", "res", "slope", "on"] } else { ["freq", "gain", "q", "on"] }
}

impl Band {
    /// The band as four numbers: the frequency, then the gain or the
    /// resonance, then the Q or the slope, then 1 for on and 0 for off.
    pub fn values(&self, kind: BandKind) -> [f64; VALUES_PER_BAND] {
        let on = if self.on { 1.0 } else { 0.0 };
        if kind.is_cut() { [self.freq, self.res, self.slope as f64, on] } else { [self.freq, self.gain, self.q, on] }
    }

    /// The band `values` describe, with each value held in its range.
    /// Values past the end keep `self`'s.
    pub fn with_values(mut self, kind: BandKind, values: &[f64]) -> Band {
        for (i, &value) in values.iter().enumerate().take(VALUES_PER_BAND) {
            self = self.with_value(kind, i, value);
        }
        self
    }

    /// The band with stored number `index` (see [`Band::values`]) at `value`.
    pub fn with_value(mut self, kind: BandKind, index: usize, value: f64) -> Band {
        if !value.is_finite() {
            return self;
        }
        match (index, kind.is_cut()) {
            (0, _) => self.freq = value.clamp(20.0, 20000.0),
            (1, true) => self.res = value.clamp(0.0, 1.0),
            (1, false) => self.gain = value.clamp(-30.0, 30.0),
            (2, true) => self.slope = slope_of(value),
            (2, false) => self.q = if kind == BandKind::Bell { value.clamp(0.1, 18.0) } else { value.clamp(0.1, 1.0) },
            (3, _) => self.on = value >= 0.5,
            _ => {}
        }
        self
    }
}

/// The nearest slope a cut offers to `value` dB per octave.
pub fn slope_of(value: f64) -> u32 {
    if value >= 36.0 { 48 } else if value >= 18.0 { 24 } else { 12 }
}

/// Most sections one band runs: a 48 dB per octave cut.
const MAX_SECTIONS: usize = 4;

/// Frames between two updates of the coefficients while a value moves.
const STEP: usize = 16;

/// The time a moving value takes to cover 63 % of the way to its target.
const GLIDE_SECONDS: f64 = 0.02;

/// The sections of one band at its current values.
#[derive(Debug, Clone, Copy)]
struct Filter {
    coeffs: [Coeffs; MAX_SECTIONS],
    count: usize,
    memory: [[Section; MAX_SECTIONS]; MAX_CHANNELS],
}

impl Filter {
    fn new() -> Self {
        Filter { coeffs: [Coeffs::IDENTITY; MAX_SECTIONS], count: 0, memory: [[Section::default(); MAX_SECTIONS]; MAX_CHANNELS] }
    }

    #[inline(always)]
    fn run(&mut self, ch: usize, mut x: f64) -> f64 {
        for (section, coeffs) in self.memory[ch].iter_mut().zip(&self.coeffs).take(self.count) {
            x = section.run(x, coeffs);
        }
        x
    }

    fn clear(&mut self) {
        self.memory = Filter::new().memory;
    }
}

/// The coefficients of a cut at `freq` with `res` and `slope`, as `lpf` and
/// `hpf` make them, into `coeffs`. Returns the number of sections.
pub fn cut_sections(kind: BandKind, freq: f64, res: f64, slope: u32, sample_rate: f64, coeffs: &mut [Coeffs; MAX_SECTIONS]) -> usize {
    let make = |q: f64| if kind == BandKind::LowCut { Coeffs::high_pass(freq, q, sample_rate) } else { Coeffs::low_pass(freq, q, sample_rate) };
    let res = res.clamp(0.0, 1.0);
    if slope <= 12 {
        coeffs[0] = make(resonance_to_q(res));
        return 1;
    }
    let count = if slope >= 48 { 4 } else { 2 };
    let order = 2 * count;
    let boost = resonance_to_q(res) / resonance_to_q(0.0);
    for (k, slot) in coeffs.iter_mut().enumerate().take(count) {
        let angle = std::f64::consts::PI * (2 * k + 1) as f64 / (2 * order) as f64;
        let mut q = 1.0 / (2.0 * angle.cos());
        // The last pole pair has the highest Q.
        if k + 1 == count {
            q *= boost;
        }
        *slot = make(q);
    }
    count
}

/// The coefficients of a bell or a shelf.
pub fn tone_section(kind: BandKind, freq: f64, gain: f64, q: f64, sample_rate: f64) -> Coeffs {
    match kind {
        BandKind::LowShelf => Coeffs::low_shelf(freq, gain, q, sample_rate),
        BandKind::HighShelf => Coeffs::high_shelf(freq, gain, q, sample_rate),
        _ => Coeffs::peak(freq, gain, q, sample_rate),
    }
}

/// One band while it plays: its target values, the values it has glided to,
/// and its filters.
#[derive(Debug, Clone, Copy)]
struct Lane {
    kind: BandKind,
    target: Band,
    /// The values the coefficients are made from. The frequency and the Q
    /// glide by ratio, so they are kept as logarithms.
    log_freq: f64,
    gain: f64,
    log_q: f64,
    res: f64,
    /// How much of a cut is heard, from 0 (off) to 1 (on). A bell or a shelf
    /// fades by its gain instead, so it always has 1.
    blend: f64,
    /// `blend` and `fade` at the start of the current step. Within a step
    /// both move from these to their new values sample by sample.
    blend_from: f64,
    fade_from: f64,
    filter: Filter,
    /// A cut whose slope changed: the old filter, still heard while the new
    /// one fades in. Its share is `1 - fade`.
    old: Option<Filter>,
    fade: f64,
    /// True when every value has reached its target and the coefficients are
    /// up to date.
    settled: bool,
}

impl Lane {
    fn new(kind: BandKind, band: Band) -> Self {
        Lane {
            kind,
            target: band,
            log_freq: band.freq.ln(),
            gain: if band.on { band.gain } else { 0.0 },
            log_q: band.q.ln(),
            res: band.res,
            blend: if band.on { 1.0 } else { 0.0 },
            blend_from: if band.on { 1.0 } else { 0.0 },
            fade_from: 1.0,
            filter: Filter::new(),
            old: None,
            fade: 1.0,
            settled: false,
        }
    }

    fn set(&mut self, band: Band) {
        if band == self.target {
            return;
        }
        if self.kind.is_cut() && band.slope != self.target.slope && self.blend > 0.0 {
            // The old filter keeps playing while the new one fades in. The new
            // one starts empty, so it is not heard until it has a few samples.
            self.old = Some(self.filter);
            self.filter.clear();
            self.fade = 0.0;
        }
        self.target = band;
        self.settled = false;
    }

    /// Whether the band changes the sound at all right now.
    fn audible(&self) -> bool {
        if self.kind.is_cut() { self.blend > 0.0 || self.blend_from > 0.0 } else { self.gain != 0.0 }
    }

    /// Move every value one step of `STEP` frames toward its target, and make
    /// the coefficients for where they are.
    fn glide(&mut self, sample_rate: f64, keep: f64) {
        self.blend_from = self.blend;
        self.fade_from = self.fade;
        if self.settled {
            return;
        }
        let t = self.target;
        let toward = |now: f64, to: f64, close: f64| {
            let next = to + (now - to) * keep;
            if (next - to).abs() < close { to } else { next }
        };
        self.log_freq = toward(self.log_freq, t.freq.ln(), 1e-5);
        self.log_q = toward(self.log_q, t.q.ln(), 1e-5);
        self.res = toward(self.res, t.res, 1e-5);
        let gain_to = if t.on || self.kind.is_cut() { t.gain } else { 0.0 };
        self.gain = toward(self.gain, gain_to, 1e-4);
        self.blend = toward(self.blend, if t.on { 1.0 } else { 0.0 }, 1e-4);
        if self.old.is_some() {
            self.fade = toward(self.fade, 1.0, 1e-4);
            if self.fade_from >= 1.0 {
                self.old = None;
            }
        }
        let freq = self.log_freq.exp();
        if self.kind.is_cut() {
            self.filter.count = cut_sections(self.kind, freq, self.res, t.slope, sample_rate, &mut self.filter.coeffs);
            if self.blend == 0.0 && self.blend_from == 0.0 {
                // A cut that is off forgets the sound, so it starts clean.
                self.filter.clear();
                self.old = None;
            }
        } else {
            self.filter.count = 1;
            self.filter.coeffs[0] = tone_section(self.kind, freq, self.gain, self.log_q.exp(), sample_rate);
            if self.gain == 0.0 {
                self.filter.clear();
            }
        }
        self.settled = self.log_freq == t.freq.ln()
            && self.log_q == t.q.ln()
            && self.res == t.res
            && self.gain == gain_to
            && (self.blend == 0.0 || self.blend == 1.0)
            && self.blend_from == self.blend
            && self.old.is_none();
    }

    /// One sample of channel `ch`, `along` the way through the current
    /// step: from just above 0 at its first frame to 1 at its last.
    #[inline(always)]
    fn run(&mut self, ch: usize, x: f64, along: f64) -> f64 {
        if !self.kind.is_cut() {
            return self.filter.run(ch, x);
        }
        let blend = self.blend_from + (self.blend - self.blend_from) * along;
        let fade = self.fade_from + (self.fade - self.fade_from) * along;
        let new = self.filter.run(ch, x);
        let wet = match self.old.as_mut() {
            Some(old) => {
                let before = old.run(ch, x);
                before + (new - before) * fade
            }
            None => new,
        };
        x + (wet - x) * blend
    }
}

/// The equalizer effect. See the module documentation.
pub struct Equalizer {
    lanes: [Lane; 7],
    sample_rate: f64,
    /// The share of the way left to a target after one step of `STEP` frames.
    keep: f64,
}

impl Equalizer {
    /// An equalizer with `bands`, from low to high as in [`BANDS`].
    pub fn new(bands: [Band; 7]) -> Self {
        let lanes = std::array::from_fn(|i| Lane::new(BANDS[i].kind, bands[i]));
        let mut eq = Equalizer { lanes, sample_rate: 0.0, keep: 0.0 };
        eq.set_sample_rate(48000.0);
        eq
    }

    /// A flat equalizer: every band at its default.
    pub fn flat() -> Self {
        Self::new(BANDS.map(|slot| slot.default))
    }

    /// An equalizer from its stored numbers: four per band, in band order
    /// (see [`Band::values`]). Missing numbers keep the defaults.
    pub fn from_values(values: &[f64]) -> Self {
        Self::new(bands_from_values(values))
    }

    /// The current target values of every band.
    pub fn bands(&self) -> [Band; 7] {
        self.lanes.map(|lane| lane.target)
    }

    /// Set the values of band `index`. The sound glides to them.
    pub fn set_band(&mut self, index: usize, band: Band) {
        if let Some(lane) = self.lanes.get_mut(index) {
            lane.set(band);
        }
    }

    fn set_sample_rate(&mut self, sample_rate: f64) {
        if sample_rate == self.sample_rate || sample_rate <= 0.0 {
            return;
        }
        let first = self.sample_rate == 0.0;
        self.sample_rate = sample_rate;
        self.keep = (-(STEP as f64) / (GLIDE_SECONDS * sample_rate)).exp();
        for lane in &mut self.lanes {
            lane.settled = false;
            if first {
                // A new equalizer starts at its values, with nothing to glide.
                lane.glide(sample_rate, 0.0);
            }
        }
    }
}

/// The bands `values` describe: four numbers per band, in band order. Missing
/// numbers keep the defaults.
pub fn bands_from_values(values: &[f64]) -> [Band; 7] {
    std::array::from_fn(|i| {
        let start = (i * VALUES_PER_BAND).min(values.len());
        let end = ((i + 1) * VALUES_PER_BAND).min(values.len());
        BANDS[i].default.with_values(BANDS[i].kind, &values[start..end])
    })
}

/// The band and the stored number a value name such as `bell2_gain` stands
/// for. A cut also takes `q` for its resonance and `gain` is not one of its
/// values, so `low_cut_gain` stands for nothing.
pub fn value_of_name(name: &str) -> Option<(usize, usize)> {
    BANDS.iter().enumerate().find_map(|(band, slot)| {
        let field = name.strip_prefix(slot.name)?.strip_prefix('_')?;
        let index = value_names(slot.kind).iter().position(|n| *n == field)?;
        Some((band, index))
    })
}

impl Default for Equalizer {
    fn default() -> Self {
        Self::flat()
    }
}

impl Processor for Equalizer {
    downcastable!();

    fn copy_state_from(&mut self, other: &dyn Processor) -> bool {
        let Some(other) = state_source::<Self>(other) else { return false };
        for (a, b) in self.lanes.iter_mut().zip(&other.lanes) {
            a.filter.memory = b.filter.memory;
        }
        true
    }

    fn process(&mut self, ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
        self.set_sample_rate(ctx.sample_rate);
        let channels = ctx.channels.max(1);
        let frames = output.len() / channels;
        let input = inputs.first().copied().unwrap_or(&[]);
        let mut start = 0;
        while start < frames {
            let n = STEP.min(frames - start);
            for lane in &mut self.lanes {
                lane.glide(self.sample_rate, self.keep);
            }
            let own = channels.min(MAX_CHANNELS);
            for frame in start..start + n {
                let base = frame * channels;
                let along = (frame + 1 - start) as f64 / n as f64;
                for ch in 0..own {
                    let mut x = input.get(base + ch).copied().unwrap_or(0.0) as f64;
                    for lane in self.lanes.iter_mut() {
                        if lane.audible() {
                            x = lane.run(ch, x, along);
                        }
                    }
                    output[base + ch] = x as f32;
                }
                if channels > MAX_CHANNELS {
                    let mean = 0.5 * (output[base] + output[base + 1]);
                    output[base + MAX_CHANNELS..base + channels].fill(mean);
                }
            }
            start += n;
        }
    }

    fn set_param(&mut self, name: &str, value: f32) {
        if let Some((band, index)) = value_of_name(name) {
            let lane = &self.lanes[band];
            let next = lane.target.with_value(lane.kind, index, value as f64);
            self.lanes[band].set(next);
        }
    }

    fn reset(&mut self) {
        for lane in &mut self.lanes {
            lane.filter.clear();
            lane.old = None;
        }
    }

    fn debug_name(&self) -> &'static str {
        "Equalizer"
    }

    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        Some(Box::new(Equalizer::new(self.bands())))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::BufferPool;
    use crate::stdlib::{Eq, Hpf, Lpf, SteepFilter, SteepKind};

    const SR: f64 = 48000.0;
    const BLOCK: usize = 256;

    /// `signal` through `processor` in stereo blocks, as an effect chain runs
    /// it. Between blocks, `between(processor, block)` may change values.
    fn run_with(processor: &mut dyn Processor, signal: &[f32], mut between: impl FnMut(&mut dyn Processor, usize)) -> Vec<f32> {
        processor.prepare(SR, BLOCK);
        let mut pool = BufferPool::new(BLOCK, 4);
        let mut out = Vec::with_capacity(signal.len());
        let mut input = vec![0.0f32; BLOCK * 2];
        let mut output = vec![0.0f32; BLOCK * 2];
        for (block, chunk) in signal.chunks(BLOCK).enumerate() {
            between(processor, block);
            for (i, &x) in chunk.iter().enumerate() {
                input[2 * i] = x;
                input[2 * i + 1] = x;
            }
            let ctx = ProcessContext {
                sample_rate: SR,
                block_size: chunk.len(),
                channels: 2,
                buffers: &mut pool,
                time_samples: (block * BLOCK) as u64,
                tempo: 120.0,
                time_sig: (4, 4),
                tempo_map: &[],
                mod_sources: None,
            };
            processor.process(&ctx, &[&input[..2 * chunk.len()]], &mut output[..2 * chunk.len()]);
            out.extend(output[..2 * chunk.len()].iter().step_by(2));
        }
        out
    }

    fn run(processor: &mut dyn Processor, signal: &[f32]) -> Vec<f32> {
        run_with(processor, signal, |_, _| {})
    }

    /// A repeatable noise, for comparing two processors sample by sample.
    fn noise(len: usize) -> Vec<f32> {
        let mut seed = 0x1234_5678u32;
        (0..len)
            .map(|_| {
                seed ^= seed << 13;
                seed ^= seed >> 17;
                seed ^= seed << 5;
                (seed as f32 / u32::MAX as f32) * 2.0 - 1.0
            })
            .collect()
    }

    fn sine(freq: f64, len: usize, amp: f32) -> Vec<f32> {
        (0..len).map(|n| amp * (2.0 * std::f64::consts::PI * freq * n as f64 / SR).sin() as f32).collect()
    }

    fn largest_difference(a: &[f32], b: &[f32]) -> f32 {
        a.iter().zip(b).map(|(x, y)| (x - y).abs()).fold(0.0, f32::max)
    }

    /// An equalizer with only band `index` changed from flat.
    fn only(index: usize, band: Band) -> Equalizer {
        let mut bands = BANDS.map(|slot| slot.default);
        bands[index] = band;
        Equalizer::new(bands)
    }

    #[test]
    fn each_band_alone_sounds_like_its_single_purpose_effect() {
        let signal = noise(8192);
        let base = |i: usize| BANDS[i].default;
        let cases: Vec<(&str, Equalizer, Box<dyn Processor>)> = vec![
            ("low cut 12 dB", only(0, Band { freq: 90.0, res: 0.3, slope: 12, on: true, ..base(0) }), Box::new(Hpf::new(90.0, 0.3))),
            ("low cut 24 dB", only(0, Band { freq: 40.0, res: 0.0, slope: 24, on: true, ..base(0) }), Box::new(SteepFilter::new(SteepKind::HighPass, 40.0, 0.0, 24))),
            ("low cut 48 dB", only(0, Band { freq: 150.0, res: 0.5, slope: 48, on: true, ..base(0) }), Box::new(SteepFilter::new(SteepKind::HighPass, 150.0, 0.5, 48))),
            ("high cut 12 dB", only(6, Band { freq: 6000.0, res: 0.6, slope: 12, on: true, ..base(6) }), Box::new(Lpf::new(6000.0, 0.6))),
            ("high cut 48 dB", only(6, Band { freq: 2500.0, res: 0.0, slope: 48, on: true, ..base(6) }), Box::new(SteepFilter::new(SteepKind::LowPass, 2500.0, 0.0, 48))),
            ("bell", only(3, Band { freq: 350.0, gain: -3.0, q: 0.8, ..base(3) }), Box::new(Eq::new().add_band(350.0, -3.0, 0.8))),
            ("low shelf", only(1, Band { freq: 120.0, gain: 6.0, ..base(1) }), Box::new(Eq::new().low_shelf(120.0, 6.0))),
            ("high shelf", only(5, Band { freq: 9000.0, gain: -4.5, ..base(5) }), Box::new(Eq::new().high_shelf(9000.0, -4.5))),
        ];
        for (name, mut eq, mut single) in cases {
            let ours = run(&mut eq, &signal);
            let theirs = run(single.as_mut(), &signal);
            let diff = largest_difference(&ours, &theirs);
            assert!(diff < 1e-5, "{name}: the equalizer differs from its single-purpose effect by {diff}");
        }
    }

    /// The gain in dB of `impulse` at `freq`, by a direct Fourier sum.
    fn gain_db(impulse: &[f32], freq: f64) -> f64 {
        let w = 2.0 * std::f64::consts::PI * freq / SR;
        let (re, im) = impulse.iter().enumerate().fold((0.0, 0.0), |(re, im), (n, &h)| {
            (re + h as f64 * (w * n as f64).cos(), im - h as f64 * (w * n as f64).sin())
        });
        20.0 * (re * re + im * im).sqrt().max(1e-12).log10()
    }

    #[test]
    fn the_response_of_all_bands_is_the_product_of_each_bands_response() {
        let bands = [
            Band { freq: 40.0, slope: 24, on: true, ..BANDS[0].default },
            Band { gain: 3.0, ..BANDS[1].default },
            Band { freq: 350.0, gain: -3.0, q: 0.8, ..BANDS[2].default },
            Band { freq: 1200.0, gain: 4.0, q: 2.0, ..BANDS[3].default },
            Band { freq: 3500.0, gain: -6.0, q: 4.0, ..BANDS[4].default },
            Band { gain: 2.0, ..BANDS[5].default },
            Band { freq: 15000.0, slope: 12, res: 0.2, on: true, ..BANDS[6].default },
        ];
        let mut impulse = vec![0.0f32; 16384];
        impulse[0] = 1.0;
        let whole = run(&mut Equalizer::new(bands), &impulse);
        let alone: Vec<Vec<f32>> = (0..7).map(|i| run(&mut only(i, bands[i]), &impulse)).collect();
        for freq in [25.0, 40.0, 80.0, 200.0, 350.0, 700.0, 1200.0, 2500.0, 3500.0, 6000.0, 10000.0, 15000.0, 19000.0] {
            let sum: f64 = alone.iter().map(|h| gain_db(h, freq)).sum();
            let measured = gain_db(&whole, freq);
            assert!((measured - sum).abs() < 0.01, "at {freq} Hz: all bands give {measured:.3} dB, the bands add up to {sum:.3} dB");
        }
    }

    #[test]
    fn a_flat_equalizer_leaves_the_sound_unchanged() {
        let signal = noise(4096);
        let out = run(&mut Equalizer::flat(), &signal);
        assert!(largest_difference(&out, &signal) < 1e-7);
    }

    /// The largest sample-to-sample jump of `signal` from frame `from` on.
    fn largest_jump(signal: &[f32], from: usize) -> f32 {
        signal[from..].windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max)
    }

    /// The largest jump a steady sine of `freq` with the output's level
    /// before and after the change can make, with a little room.
    fn steady_jump(out: &[f32], freq: f64, change_at: usize) -> f32 {
        let peak = |part: &[f32]| part.iter().fold(0.0f32, |m, x| m.max(x.abs()));
        let before = peak(&out[change_at - 2000..change_at]);
        let after = peak(&out[out.len() - 2000..]);
        2.0 * before.max(after) * (std::f64::consts::PI * freq / SR).sin() as f32 * 1.05
    }

    /// A steady sine through an equalizer whose values change at one block,
    /// with `change` run before that block. The output's largest jump stays
    /// within what a steady sine at the louder level makes.
    fn assert_no_click(name: &str, bands: [Band; 7], freq: f64, change: impl Fn(&mut dyn Processor)) {
        let signal = sine(freq, 48000, 0.25);
        let change_block = 40;
        let out = run_with(&mut Equalizer::new(bands), &signal, |p, block| {
            if block == change_block {
                change(p);
            }
        });
        let at = change_block * BLOCK;
        let jump = largest_jump(&out, 4000);
        let limit = steady_jump(&out, freq, at);
        assert!(jump <= limit, "{name}: the output jumps by {jump:.4}, a steady sine jumps by at most {limit:.4}");
    }

    #[test]
    fn a_moving_value_makes_no_click() {
        let flat = BANDS.map(|slot| slot.default);
        let mut boosted = flat;
        boosted[3] = Band { gain: 12.0, ..flat[3] };
        assert_no_click("a bell's gain jumps by 12 dB", flat, 1000.0, |p| p.set_param("bell2_gain", 12.0));
        assert_no_click("a boosted bell jumps from 1 kHz to 200 Hz", boosted, 1000.0, |p| p.set_param("bell2_freq", 200.0));
        assert_no_click("a boosted bell's Q jumps from 1 to 10", boosted, 1100.0, |p| p.set_param("bell2_q", 10.0));
        assert_no_click("a boosted bell turns off", boosted, 1000.0, |p| p.set_param("bell2_on", 0.0));
        assert_no_click("a low cut turns on", flat, 60.0, |p| {
            p.set_param("low_cut_freq", 200.0);
            p.set_param("low_cut_on", 1.0);
        });
        let mut cutting = flat;
        cutting[0] = Band { freq: 200.0, on: true, slope: 12, ..flat[0] };
        assert_no_click("a low cut goes from 12 to 48 dB per octave", cutting, 150.0, |p| p.set_param("low_cut_slope", 48.0));
        assert_no_click("a low cut's resonance jumps to 1", cutting, 210.0, |p| p.set_param("low_cut_res", 1.0));
        assert_no_click("a shelf's gain jumps by 15 dB", flat, 60.0, |p| p.set_param("low_shelf_gain", -15.0));
    }

    #[test]
    fn a_value_swept_every_block_makes_no_click() {
        // As a curve does: the value steps at the start of every block.
        let signal = sine(1000.0, 48000, 0.25);
        let mut bands = BANDS.map(|slot| slot.default);
        bands[3].gain = 12.0;
        let out = run_with(&mut Equalizer::new(bands), &signal, |p, block| {
            let freq = 200.0 * 2f64.powf(block as f64 / 40.0);
            p.set_param("bell2_freq", freq.min(8000.0) as f32);
        });
        let jump = largest_jump(&out, 0);
        let limit = 2.0 * 0.25 * 10f32.powf(12.0 / 20.0) * (std::f64::consts::PI * 1000.0 / SR).sin() as f32 * 1.05;
        assert!(jump <= limit, "the output jumps by {jump:.4}, a steady sine at the boost jumps by at most {limit:.4}");
    }

    #[test]
    fn value_names_reach_their_band() {
        assert_eq!(value_of_name("low_cut_freq"), Some((0, 0)));
        assert_eq!(value_of_name("low_cut_slope"), Some((0, 2)));
        assert_eq!(value_of_name("bell2_gain"), Some((3, 1)));
        assert_eq!(value_of_name("high_shelf_q"), Some((5, 2)));
        assert_eq!(value_of_name("high_cut_on"), Some((6, 3)));
        assert_eq!(value_of_name("low_cut_gain"), None);
        let mut eq = Equalizer::flat();
        eq.set_param("bell3_gain", -4.0);
        eq.set_param("high_cut_slope", 48.0);
        assert_eq!(eq.bands()[4].gain, -4.0);
        assert_eq!(eq.bands()[6].slope, 48);
    }

    #[test]
    fn stored_numbers_hold_every_band() {
        let mut bands = BANDS.map(|slot| slot.default);
        bands[0] = Band { freq: 35.0, res: 0.2, slope: 48, on: true, ..bands[0] };
        bands[4] = Band { freq: 5000.0, gain: 2.5, q: 3.0, on: false, ..bands[4] };
        let values: Vec<f64> = bands.iter().zip(&BANDS).flat_map(|(b, slot)| b.values(slot.kind)).collect();
        assert_eq!(values.len(), VALUE_COUNT);
        assert_eq!(bands_from_values(&values), bands);
    }
}

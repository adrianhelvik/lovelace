//! Mastering dynamics: a multiband compressor and an oversampled soft
//! clipper.

use crate::stdlib::glide::Glide;
use crate::audio::graph::{downcastable, process_stereo_frames, state_source, ProcessContext, Processor, MAX_CHANNELS};
use crate::audio::meter::{BlockReduction, GainReductionMeter};
use crate::stdlib::biquad::{Crossover, CrossoverCoeffs, Section};
use crate::stdlib::fx::{knee_reduction_db, PeakDetector};
use crate::stdlib::oversample::{Decimator, Interpolator};

/// `10^(db / 20)`.
#[inline(always)]
fn db_to_gain(db: f64) -> f64 {
    (db * (std::f64::consts::LN_10 / 20.0)).exp()
}

/// Most bands a [`MultibandCompressor`] splits into.
pub const MAX_BANDS: usize = 4;

/// The settings of one band of a [`MultibandCompressor`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BandSettings {
    /// Level in dB where the band starts to compress.
    pub threshold: f64,
    pub ratio: f64,
    /// Seconds.
    pub attack: f64,
    /// Seconds.
    pub release: f64,
    /// Gain in dB added to the band after compression.
    pub makeup: f64,
}

/// What one band remembers between frames.
struct BandState {
    detector: PeakDetector,
    reduction: f64,
}

/// A compressor that splits the signal into two to four bands and
/// compresses each on its own.
///
/// The bands come from fourth-order Linkwitz-Riley crossovers in a row: the
/// first crossover splits off the lowest band, the next splits the rest, and
/// so on. Each band then passes through the all-pass of every crossover above
/// it, so all bands share one phase and add up to the input passed through
/// those all-passes. With no band compressing, the output therefore has the
/// input's magnitude at every frequency.
///
/// Each band has the detector, the static curve and the gain smoothing of
/// [`crate::stdlib::Compressor`] in peak mode: an envelope of the louder
/// channel of that band, a soft knee, and attack and release in decibels.
/// One gain per band applies to both channels.
///
/// The default voicing is a gentle start for mastering: crossovers at 120 Hz,
/// 1 kHz and 6 kHz; thresholds of -20, -20, -22 and -26 dB; ratios of 2,
/// 1.5, 1.5 and 2; slower attack and release in the low bands than in the
/// high ones; a 6 dB knee.
pub struct MultibandCompressor {
    crossovers: [f64; MAX_BANDS - 1],
    bands: [BandSettings; MAX_BANDS],
    count: usize,
    knee: f64,
    sample_rate: f64,
    coeffs: [CrossoverCoeffs; MAX_BANDS - 1],
    /// Crossover memory per channel and crossover.
    splits: [[Crossover; MAX_BANDS - 1]; MAX_CHANNELS],
    /// All-pass memory per channel, band and crossover.
    all_passes: [[[Section; MAX_BANDS - 1]; MAX_BANDS]; MAX_CHANNELS],
    state: [BandState; MAX_BANDS],
    /// The whole processor's meter first, then one per band.
    meters: Vec<GainReductionMeter>,
    blocks: [BlockReduction; MAX_BANDS + 1],
}

impl MultibandCompressor {
    pub const DEFAULT_CROSSOVERS: [f64; 3] = [120.0, 1000.0, 6000.0];
    pub const DEFAULT_BANDS: [BandSettings; 4] = [
        BandSettings { threshold: -20.0, ratio: 2.0, attack: 0.03, release: 0.25, makeup: 0.0 },
        BandSettings { threshold: -20.0, ratio: 1.5, attack: 0.02, release: 0.2, makeup: 0.0 },
        BandSettings { threshold: -22.0, ratio: 1.5, attack: 0.01, release: 0.15, makeup: 0.0 },
        BandSettings { threshold: -26.0, ratio: 2.0, attack: 0.005, release: 0.1, makeup: 0.0 },
    ];
    pub const DEFAULT_KNEE_DB: f64 = 6.0;

    /// A compressor with `crossovers.len() + 1` bands. `crossovers` must hold
    /// one to three frequencies. They are sorted, and each is kept between
    /// 20 Hz and 20 kHz. `bands` gives the settings of each band from the
    /// lowest. Missing bands take the last given band's settings.
    pub fn new(crossovers: &[f64], bands: &[BandSettings], knee: f64) -> Self {
        let mut sorted = [0.0; MAX_BANDS - 1];
        let count = crossovers.len().clamp(1, MAX_BANDS - 1);
        for (slot, &freq) in sorted.iter_mut().zip(crossovers.iter().take(count)) {
            *slot = freq.clamp(20.0, 20000.0);
        }
        if crossovers.is_empty() {
            sorted[0] = Self::DEFAULT_CROSSOVERS[1];
        }
        sorted[..count].sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let fallback = bands.last().copied().unwrap_or(Self::DEFAULT_BANDS[0]);
        let mut settings = [fallback; MAX_BANDS];
        for (slot, band) in settings.iter_mut().zip(bands) {
            *slot = *band;
        }
        for band in &mut settings {
            band.ratio = band.ratio.max(1.0);
            band.attack = band.attack.max(0.0001);
            band.release = band.release.max(0.001);
        }
        let sample_rate = 44100.0;
        let mut compressor = Self {
            crossovers: sorted,
            bands: settings,
            count: count + 1,
            knee: knee.max(0.0),
            sample_rate,
            coeffs: [CrossoverCoeffs::new(1000.0, sample_rate); MAX_BANDS - 1],
            splits: Default::default(),
            all_passes: Default::default(),
            state: std::array::from_fn(|_| BandState { detector: PeakDetector::new(sample_rate), reduction: 0.0 }),
            meters: (0..=count + 1).map(|_| GainReductionMeter::new()).collect(),
            blocks: Default::default(),
        };
        compressor.update_coeffs();
        compressor
    }

    /// The default voicing (see the type's documentation).
    pub fn default_voicing() -> Self {
        Self::new(&Self::DEFAULT_CROSSOVERS, &Self::DEFAULT_BANDS, Self::DEFAULT_KNEE_DB)
    }

    /// How many bands the compressor splits into.
    pub fn band_count(&self) -> usize {
        self.count
    }

    fn update_coeffs(&mut self) {
        for (c, &freq) in self.coeffs.iter_mut().zip(&self.crossovers).take(self.count - 1) {
            *c = CrossoverCoeffs::new(freq, self.sample_rate);
        }
    }

    fn set_sample_rate(&mut self, sample_rate: f64) {
        self.sample_rate = sample_rate;
        self.update_coeffs();
        for band in &mut self.state {
            band.detector = PeakDetector::new(sample_rate);
            band.reduction = 0.0;
        }
    }

    /// Split one channel's sample into the bands, all in one phase.
    #[inline]
    fn split(&mut self, channel: usize, x: f64) -> [f64; MAX_BANDS] {
        let n = self.count;
        let mut bands = [0.0; MAX_BANDS];
        let mut rest = x;
        for i in 0..n - 1 {
            let (low, high) = self.splits[channel][i].split(rest, &self.coeffs[i]);
            bands[i] = low;
            rest = high;
        }
        bands[n - 1] = rest;
        for (i, band) in bands.iter_mut().enumerate().take(n.saturating_sub(2)) {
            for j in i + 1..n - 1 {
                *band = self.all_passes[channel][i][j].run(*band, &self.coeffs[j].all_pass);
            }
        }
        bands
    }
}

impl Processor for MultibandCompressor {
    downcastable!();

    fn copy_state_from(&mut self, other: &dyn Processor) -> bool {
        let Some(other) = state_source::<Self>(other) else { return false };
        if !self.state.iter().zip(&other.state).all(|(a, b)| a.detector.fits(&b.detector)) {
            return false;
        }
        self.splits = other.splits;
        self.all_passes = other.all_passes;
        for (a, b) in self.state.iter_mut().zip(&other.state) {
            a.detector.copy_from(&b.detector);
            a.reduction = b.reduction;
        }
        self.blocks = other.blocks;
        true
    }

    fn process(&mut self, ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
        if self.sample_rate != ctx.sample_rate {
            self.set_sample_rate(ctx.sample_rate);
        }
        let n = self.count;
        let mut coefs = [(0.0, 0.0); MAX_BANDS];
        let mut makeup = [1.0; MAX_BANDS];
        for i in 0..n {
            let band = &self.bands[i];
            coefs[i] = (
                (-1.0 / (band.attack * self.sample_rate)).exp(),
                (-1.0 / (band.release * self.sample_rate)).exp(),
            );
            makeup[i] = band.makeup;
        }
        let stereo = ctx.channels >= 2;

        process_stereo_frames(ctx, inputs, output, |left, right| {
            let lows = self.split(0, left as f64);
            let highs = if stereo { self.split(1, right as f64) } else { lows };
            let (mut out_l, mut out_r) = (0.0, 0.0);
            let mut largest = 0.0f64;
            for i in 0..n {
                let band = &self.bands[i];
                let state = &mut self.state[i];
                let (attack, release) = coefs[i];
                let level = state.detector.push(lows[i].abs().max(highs[i].abs()), attack, release);
                let level_db = 20.0 * level.max(1e-10).log10();
                let target = knee_reduction_db(level_db, band.threshold, band.ratio, self.knee);
                let coef = if target > state.reduction { attack } else { release };
                state.reduction = target + (state.reduction - target) * coef;
                self.blocks[i + 1].add(state.reduction);
                largest = largest.max(state.reduction);
                let gain = db_to_gain(makeup[i] - state.reduction);
                out_l += lows[i] * gain;
                out_r += highs[i] * gain;
            }
            self.blocks[0].add(largest);
            (out_l as f32, out_r as f32)
        });

        for (block, meter) in self.blocks.iter_mut().zip(&self.meters) {
            block.publish(meter);
        }
    }

    fn prepare(&mut self, sample_rate: f64, _max_frames: usize) {
        if self.sample_rate != sample_rate {
            self.set_sample_rate(sample_rate);
        }
    }

    fn set_param(&mut self, name: &str, value: f32) {
        let value = value as f64;
        match name {
            "knee" => self.knee = value.max(0.0),
            "threshold" | "thresh" => self.bands.iter_mut().for_each(|b| b.threshold = value),
            "ratio" => self.bands.iter_mut().for_each(|b| b.ratio = value.max(1.0)),
            "makeup" | "gain" => self.bands.iter_mut().for_each(|b| b.makeup = value),
            "attack" => self.bands.iter_mut().for_each(|b| b.attack = value.max(1e-4)),
            "release" => self.bands.iter_mut().for_each(|b| b.release = value.max(1e-3)),
            // One band's threshold, from the lowest band: `threshold_0` to `threshold_3`.
            "threshold_0" | "threshold_1" | "threshold_2" | "threshold_3" => {
                let band = (name.as_bytes()[10] - b'0') as usize;
                if let Some(b) = self.bands.get_mut(band) {
                    b.threshold = value;
                }
            }
            // One crossover, from the lowest: `crossover_0` to `crossover_2`.
            // The crossovers stay in order, each at least a third of an
            // octave above the one below.
            "crossover_0" | "crossover_1" | "crossover_2" => {
                let at = (name.as_bytes()[10] - b'0') as usize;
                if at + 1 < self.count {
                    let low = if at == 0 { 20.0 } else { self.crossovers[at - 1] * 1.26 };
                    let high = if at + 2 < self.count { self.crossovers[at + 1] / 1.26 } else { 20000.0 };
                    self.crossovers[at] = value.clamp(low, high.max(low));
                    self.coeffs[at] = CrossoverCoeffs::new(self.crossovers[at], self.sample_rate);
                }
            }
            _ => {}
        }
    }

    fn reset(&mut self) {
        self.splits = Default::default();
        self.all_passes = Default::default();
        for band in &mut self.state {
            band.detector.clear();
            band.reduction = 0.0;
        }
    }

    fn debug_name(&self) -> &'static str {
        "MultibandCompressor"
    }

    fn gain_reduction_meters(&self) -> Vec<GainReductionMeter> {
        self.meters.clone()
    }

    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        let mut cloned = Self::new(&self.crossovers[..self.count - 1], &self.bands[..self.count], self.knee);
        cloned.set_sample_rate(self.sample_rate);
        Some(Box::new(cloned))
    }
}

/// A soft clipper that shaves the highest peaks without aliasing.
///
/// Each channel is interpolated to four times the sample rate (see
/// [`crate::stdlib::oversample`]). Each point passes unchanged up to the
/// knee, `ceiling · (1 - softness)`. Above it the point bends toward the
/// ceiling on a `tanh` curve that leaves the knee with a slope of 1, so a
/// softness of 0 is a hard clip and 1 starts bending at silence. The clipper
/// keeps only what the curve removed, filters that back to the sample rate
/// and adds it to the input, delayed to match. A signal below the knee
/// therefore passes bit for bit, only delayed, and the removed part is
/// band-limited, so its harmonics above the base Nyquist frequency are
/// filtered out before they can fold back.
///
/// The ceiling holds for the four-times signal. The filter back to the
/// sample rate can leave a peak a little above it, so a true-peak limiter
/// after the clipper sets the final ceiling. The clipper delays the signal by
/// [`SoftClipper::LATENCY`] frames.
pub struct SoftClipper {
    ceiling_db: f64,
    softness: f64,
    up: [Interpolator; MAX_CHANNELS],
    down: [Decimator; MAX_CHANNELS],
    /// The input delayed by the latency, per channel.
    delay: [[f32; 64]; MAX_CHANNELS],
    delay_pos: usize,
    /// Frames since the curve last changed a point. After [`Self::QUIET_FRAMES`]
    /// the decimator's filter reads only zeros and can be skipped.
    quiet: [usize; MAX_CHANNELS],
    meter: GainReductionMeter,
    block: BlockReduction,
    /// The ceiling in dB and the softness, while a hand moves them.
    glide: [Glide; 2],
    sample_rate: f64,
}

impl SoftClipper {
    /// Frames the clipper delays the signal.
    pub const LATENCY: usize = Interpolator::DELAY + Decimator::DELAY;
    /// Frames the decimator's filter spans, with room to spare.
    const QUIET_FRAMES: usize = 2 * Decimator::DELAY + 4;

    pub fn new(ceiling_db: f64, softness: f64) -> Self {
        crate::stdlib::oversample::warm_up();
        Self {
            ceiling_db: ceiling_db.min(0.0),
            softness: softness.clamp(0.0, 1.0),
            up: Default::default(),
            down: Default::default(),
            delay: [[0.0; 64]; MAX_CHANNELS],
            delay_pos: 0,
            quiet: [usize::MAX; MAX_CHANNELS],
            meter: GainReductionMeter::new(),
            block: BlockReduction::default(),
            glide: [Glide::new(0.0); 2],
            sample_rate: 44100.0,
        }
    }

    /// The curve: unchanged up to `knee`, then a `tanh` bend toward
    /// `ceiling`.
    #[inline(always)]
    fn shape(x: f64, knee: f64, ceiling: f64) -> f64 {
        let size = x.abs();
        if size <= knee {
            return x;
        }
        let room = ceiling - knee;
        let bent = if room <= 0.0 { ceiling } else { knee + room * ((size - knee) / room).tanh() };
        bent.copysign(x)
    }

    /// Clip one channel's sample. Returns the output and the input it
    /// replaces, which is the input from [`Self::LATENCY`] frames ago.
    #[inline]
    fn clip(&mut self, channel: usize, x: f32, knee: f64, ceiling: f64) -> (f32, f32) {
        let points = self.up[channel].push(x as f64);
        let mut removed = [0.0; 4];
        let mut changed = false;
        for (out, &p) in removed.iter_mut().zip(&points) {
            if p.abs() > knee {
                *out = Self::shape(p, knee, ceiling) - p;
                changed = true;
            }
        }
        if changed {
            self.quiet[channel] = 0;
        } else if self.quiet[channel] < usize::MAX {
            self.quiet[channel] += 1;
        }
        let correction = if self.quiet[channel] <= Self::QUIET_FRAMES { self.down[channel].push(removed) } else { 0.0 };
        let delayed = self.delay[channel][(self.delay_pos + 64 - Self::LATENCY) & 63];
        ((delayed as f64 + correction) as f32, delayed)
    }

    /// How far the output sample `out` lies under the input sample `dry` it
    /// replaces, in dB. Only an input above the knee counts: below it the
    /// curve changes nothing, and what the filter adds there is not a cut.
    #[inline(always)]
    fn reduction_db(dry: f32, out: f32, knee: f64) -> f64 {
        let dry = (dry as f64).abs();
        if dry <= knee {
            return 0.0;
        }
        (20.0 * (dry / (out as f64).abs().max(1e-12)).log10()).max(0.0)
    }
}

impl Processor for SoftClipper {
    downcastable!();

    fn copy_state_from(&mut self, other: &dyn Processor) -> bool {
        let Some(other) = state_source::<Self>(other) else { return false };
        for (a, b) in self.up.iter_mut().zip(&other.up) {
            a.copy_from(b);
        }
        for (a, b) in self.down.iter_mut().zip(&other.down) {
            a.copy_from(b);
        }
        self.delay = other.delay;
        self.delay_pos = other.delay_pos;
        self.quiet = other.quiet;
        self.block = other.block;
        true
    }

    fn process(&mut self, ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
        self.sample_rate = ctx.sample_rate;
        let moving = self.glide.iter().any(|g| g.is_moving());
        let mut ceiling = db_to_gain(self.ceiling_db);
        let mut knee = ceiling * (1.0 - self.softness);
        process_stereo_frames(ctx, inputs, output, |left, right| {
            if moving {
                if self.glide[0].is_moving() {
                    self.ceiling_db = self.glide[0].advance(1);
                }
                if self.glide[1].is_moving() {
                    self.softness = self.glide[1].advance(1);
                }
                ceiling = db_to_gain(self.ceiling_db);
                knee = ceiling * (1.0 - self.softness);
            }
            self.delay[0][self.delay_pos] = left;
            self.delay[1][self.delay_pos] = right;
            let (out_l, dry_l) = self.clip(0, left, knee, ceiling);
            let (out_r, dry_r) = self.clip(1, right, knee, ceiling);
            self.delay_pos = (self.delay_pos + 1) & 63;
            self.block.add(Self::reduction_db(dry_l, out_l, knee).max(Self::reduction_db(dry_r, out_r, knee)));
            (out_l, out_r)
        });
        self.block.publish(&self.meter);
    }

    fn set_param(&mut self, name: &str, value: f32) {
        match name {
            "ceiling" | "threshold" => {
                self.glide[0].set(0.0);
                self.ceiling_db = (value as f64).min(0.0);
            }
            "softness" | "knee" => {
                self.glide[1].set(0.0);
                self.softness = (value as f64).clamp(0.0, 1.0);
            }
            _ => {}
        }
    }

    fn glide_param(&mut self, name: &str, value: f32) {
        match name {
            "ceiling" | "threshold" => self.glide[0].begin(self.ceiling_db, (value as f64).min(0.0), self.sample_rate),
            "softness" | "knee" => self.glide[1].begin(self.softness, (value as f64).clamp(0.0, 1.0), self.sample_rate),
            _ => self.set_param(name, value),
        }
    }

    fn reset(&mut self) {
        for channel in 0..MAX_CHANNELS {
            self.up[channel].clear();
            self.down[channel].clear();
        }
        self.delay = [[0.0; 64]; MAX_CHANNELS];
        self.delay_pos = 0;
        self.quiet = [usize::MAX; MAX_CHANNELS];
    }

    fn debug_name(&self) -> &'static str {
        "SoftClipper"
    }

    fn latency(&self, _sample_rate: f64) -> usize {
        Self::LATENCY
    }

    fn gain_reduction_meters(&self) -> Vec<GainReductionMeter> {
        vec![self.meter.clone()]
    }

    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        Some(Box::new(Self::new(self.ceiling_db, self.softness)))
    }
}

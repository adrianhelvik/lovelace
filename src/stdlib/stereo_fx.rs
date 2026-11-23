//! Stereo tools for mixing and mastering: width, a bass mono-maker, and
//! effects on the mid or the side signal only.
//!
//! All three work on the mid `M = (L + R) / 2` and the side
//! `S = (L - R) / 2` of each frame, and rebuild `L = M + S` and
//! `R = M - S`. A centred sound has no side, so it passes through the side
//! processing untouched.

use crate::audio::graph::{downcastable, process_stereo_frames, state_source, ProcessContext, Processor};
use crate::audio::BufferPool;
use crate::stdlib::biquad::{Crossover, CrossoverCoeffs, Section};

/// Stereo width: scales the side signal by `amount` and leaves the mid as it
/// is. 0 folds the sound to mono, 1 leaves it unchanged, and above 1 widens
/// it. The mid is untouched, so a centred sound and the mono sum `L + R` keep
/// their level at every setting.
pub struct Width {
    amount: f64,
    /// The amount, while a hand moves it.
    glide: crate::stdlib::glide::Glide,
    sample_rate: f64,
}

impl Width {
    /// The widest setting.
    pub const MAX: f64 = 4.0;

    pub fn new(amount: f64) -> Self {
        Self { amount: amount.clamp(0.0, Self::MAX), glide: crate::stdlib::glide::Glide::new(0.0), sample_rate: 44100.0 }
    }
}

impl Processor for Width {
    fn process(&mut self, ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
        self.sample_rate = ctx.sample_rate;
        let mut amount = self.amount;
        let glide = &mut self.glide;
        let moving = glide.is_moving();
        process_stereo_frames(ctx, inputs, output, |left, right| {
            if moving {
                amount = glide.advance(1);
            }
            let (l, r) = (left as f64, right as f64);
            let mid = 0.5 * (l + r);
            let side = 0.5 * (l - r) * amount;
            ((mid + side) as f32, (mid - side) as f32)
        });
        self.amount = amount;
    }

    fn set_param(&mut self, name: &str, value: f32) {
        if matches!(name, "amount" | "width") {
            self.glide.set(0.0);
            self.amount = (value as f64).clamp(0.0, Self::MAX);
        }
    }

    fn glide_param(&mut self, name: &str, value: f32) {
        if matches!(name, "amount" | "width") {
            self.glide.begin(self.amount, (value as f64).clamp(0.0, Self::MAX), self.sample_rate);
        }
    }

    fn reset(&mut self) {}

    fn debug_name(&self) -> &'static str {
        "Width"
    }

    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        Some(Box::new(Width::new(self.amount)))
    }
}

/// Bass mono-maker: removes the side signal below a crossover, so the low
/// end plays in the centre, and leaves the stereo image above it.
///
/// The side passes through the high-pass half of a fourth-order
/// Linkwitz-Riley crossover, and the mid through that crossover's all-pass,
/// so mid and side keep one phase. The mid's magnitude is unchanged at every
/// frequency, so the mono sum keeps its level, and a sound panned to one
/// side moves smoothly from its own side above the crossover to the centre
/// below it, with no dip or bump at the crossover.
pub struct MonoBelow {
    freq: f64,
    sample_rate: f64,
    coeffs: CrossoverCoeffs,
    mid: Section,
    side: Crossover,
}

impl MonoBelow {
    pub fn new(freq: f64) -> Self {
        let freq = freq.clamp(20.0, 20000.0);
        Self {
            freq,
            sample_rate: 44100.0,
            coeffs: CrossoverCoeffs::new(freq, 44100.0),
            mid: Section::default(),
            side: Crossover::default(),
        }
    }
}

impl Processor for MonoBelow {
    downcastable!();

    fn copy_state_from(&mut self, other: &dyn Processor) -> bool {
        let Some(other) = state_source::<Self>(other) else { return false };
        self.mid = other.mid;
        self.side = other.side;
        true
    }

    fn process(&mut self, ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
        if self.sample_rate != ctx.sample_rate {
            self.sample_rate = ctx.sample_rate;
            self.coeffs = CrossoverCoeffs::new(self.freq, self.sample_rate);
        }
        process_stereo_frames(ctx, inputs, output, |left, right| {
            let (l, r) = (left as f64, right as f64);
            let mid = self.mid.run(0.5 * (l + r), &self.coeffs.all_pass);
            let side = self.side.high(0.5 * (l - r), &self.coeffs);
            ((mid + side) as f32, (mid - side) as f32)
        });
    }

    fn set_param(&mut self, name: &str, value: f32) {
        if matches!(name, "freq" | "frequency" | "cutoff") {
            self.freq = (value as f64).clamp(20.0, 20000.0);
            self.coeffs = CrossoverCoeffs::new(self.freq, self.sample_rate);
        }
    }

    fn reset(&mut self) {
        self.mid.clear();
        self.side.clear();
    }

    fn debug_name(&self) -> &'static str {
        "MonoBelow"
    }

    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        Some(Box::new(MonoBelow::new(self.freq)))
    }
}

/// Which part of a stereo signal a [`MidSide`] processes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MidSidePart {
    Mid,
    Side,
}

/// Runs an effect chain on the mid or on the side signal only.
///
/// Per block, the processor splits each frame into mid and side, runs the
/// chain on the chosen part as a one-channel signal, delays the other part
/// by the chain's latency so the two stay aligned, and rebuilds left and
/// right. `side(hpf(120))` therefore removes the low end of the side and
/// leaves the mid exactly as it was.
pub struct MidSide {
    part: MidSidePart,
    chain: Vec<Box<dyn Processor>>,
    /// The chosen part, and scratch for the chain to process into.
    work: Vec<f32>,
    scratch: Vec<f32>,
    /// The other part of the block.
    other: Vec<f32>,
    /// The other part delayed by the chain's latency.
    delay: Vec<f32>,
    delay_pos: usize,
    latency: usize,
    /// Backs the context the chain receives. Effects do not draw from it.
    pool: BufferPool,
}

impl MidSide {
    pub fn new(part: MidSidePart, chain: Vec<Box<dyn Processor>>) -> Self {
        let block = 256;
        let mut processor = Self {
            part,
            chain,
            work: vec![0.0; block],
            scratch: vec![0.0; block],
            other: vec![0.0; block],
            delay: vec![0.0; 1],
            delay_pos: 0,
            latency: 0,
            pool: BufferPool::new(block, 0),
        };
        processor.size_delay(44100.0);
        processor
    }

    /// The processors of the chain, first to last.
    pub fn chain(&self) -> &[Box<dyn Processor>] {
        &self.chain
    }

    fn size_delay(&mut self, sample_rate: f64) {
        self.latency = self.chain.iter().map(|p| p.latency(sample_rate)).sum();
        if self.delay.len() != self.latency + 1 {
            self.delay = vec![0.0; self.latency + 1];
            self.delay_pos = 0;
        }
    }

    /// Run the chain over `self.work[..frames]` in place, one channel.
    fn run_chain(&mut self, ctx: &ProcessContext, frames: usize) {
        let sub = ProcessContext {
            sample_rate: ctx.sample_rate,
            block_size: frames,
            channels: 1,
            buffers: &mut self.pool,
            time_samples: ctx.time_samples,
            tempo: ctx.tempo,
            time_sig: ctx.time_sig,
            tempo_map: ctx.tempo_map,
            mod_sources: ctx.mod_sources,
        };
        let mut in_work = true;
        for processor in self.chain.iter_mut() {
            if in_work {
                processor.process(&sub, &[&self.work[..frames]], &mut self.scratch[..frames]);
            } else {
                processor.process(&sub, &[&self.scratch[..frames]], &mut self.work[..frames]);
            }
            in_work = !in_work;
        }
        if !in_work {
            self.work[..frames].copy_from_slice(&self.scratch[..frames]);
        }
    }
}

impl Processor for MidSide {
    downcastable!();

    /// The effects of the part take over the state of the effects at the
    /// same places, and the other part's delay line carries on.
    fn copy_state_from(&mut self, other: &dyn Processor) -> bool {
        let Some(other) = state_source::<Self>(other) else { return false };
        if self.part != other.part || self.delay.len() != other.delay.len() {
            return false;
        }
        for (to, from) in self.chain.iter_mut().zip(&other.chain) {
            to.copy_state_from(from.as_ref());
        }
        self.delay.copy_from_slice(&other.delay);
        self.delay_pos = other.delay_pos;
        true
    }

    fn process(&mut self, ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
        let channels = ctx.channels.max(1);
        let frames = output.len() / channels;
        if self.work.len() < frames {
            // Only a caller that skipped `prepare` gets here.
            self.work.resize(frames, 0.0);
            self.scratch.resize(frames, 0.0);
            self.other.resize(frames, 0.0);
        }
        let input = inputs.first().copied().unwrap_or(&[]);
        for i in 0..frames {
            let l = input.get(i * channels).copied().unwrap_or(0.0);
            let r = if channels >= 2 { input.get(i * channels + 1).copied().unwrap_or(0.0) } else { l };
            let (mid, side) = (0.5 * (l + r), 0.5 * (l - r));
            let (chosen, other) = match self.part {
                MidSidePart::Mid => (mid, side),
                MidSidePart::Side => (side, mid),
            };
            self.work[i] = chosen;
            self.other[i] = other;
        }
        self.run_chain(ctx, frames);

        let len = self.delay.len();
        for i in 0..frames {
            self.delay[self.delay_pos] = self.other[i];
            self.delay_pos = (self.delay_pos + 1) % len;
            let other = self.delay[self.delay_pos];
            let (mid, side) = match self.part {
                MidSidePart::Mid => (self.work[i], other),
                MidSidePart::Side => (other, self.work[i]),
            };
            let base = i * channels;
            output[base] = mid + side;
            if channels >= 2 {
                output[base + 1] = mid - side;
                for ch in 2..channels {
                    output[base + ch] = mid;
                }
            }
        }
    }

    fn prepare(&mut self, sample_rate: f64, max_frames: usize) {
        for buffer in [&mut self.work, &mut self.scratch, &mut self.other] {
            if buffer.len() < max_frames {
                buffer.resize(max_frames, 0.0);
            }
        }
        for processor in &mut self.chain {
            processor.prepare(sample_rate, max_frames);
        }
        self.size_delay(sample_rate);
    }

    fn set_param(&mut self, name: &str, value: f32) {
        for processor in &mut self.chain {
            processor.set_param(name, value);
        }
    }

    fn reset(&mut self) {
        for processor in &mut self.chain {
            processor.reset();
        }
        self.delay.fill(0.0);
        self.delay_pos = 0;
    }

    fn debug_name(&self) -> &'static str {
        match self.part {
            MidSidePart::Mid => "Mid",
            MidSidePart::Side => "Side",
        }
    }

    fn latency(&self, sample_rate: f64) -> usize {
        self.chain.iter().map(|p| p.latency(sample_rate)).sum()
    }

    fn holds_sound(&self) -> bool {
        self.chain.iter().any(|p| p.holds_sound())
    }

    fn gain_reduction_meters(&self) -> Vec<crate::audio::meter::GainReductionMeter> {
        self.chain.iter().flat_map(|p| p.gain_reduction_meters().into_iter().take(1)).collect()
    }

    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        let chain = self.chain.iter().map(|p| p.clone_processor()).collect::<Option<Vec<_>>>()?;
        let mut cloned = Self::new(self.part, chain);
        let frames = self.work.len();
        cloned.prepare_buffers(frames);
        Some(Box::new(cloned))
    }
}

impl MidSide {
    fn prepare_buffers(&mut self, frames: usize) {
        for buffer in [&mut self.work, &mut self.scratch, &mut self.other] {
            if buffer.len() < frames {
                buffer.resize(frames, 0.0);
            }
        }
    }
}

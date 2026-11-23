//! Gain-reduction meters for the dynamics processors.
//!
//! A compressor, a multiband compressor, a limiter, a clipper and a noise gate
//! each own a [`GainReductionMeter`]. At the end of every block the processor writes
//! how far it turned the level down: the reduction at the last frame, the
//! mean and the largest reduction of the block, and a held peak that only a
//! reader clears. Every value is one atomic, so the processor never locks or
//! allocates, and a reader on any thread reads without touching the audio.
//!
//! A reader finds the meters through the engine, by the effect's position in
//! a track, a bus or the master chain (see
//! [`super::AudioEngine::gain_reduction_meters`]). It takes the handles once,
//! after the program is built and before the engine moves to the audio
//! thread, and reads them for as long as it likes.
//!
//! An offline render reads every meter after each block with a
//! [`GainReductionRecorder`], which keeps one reading per block, so a whole
//! song gives a series over time and a mean and largest reduction.

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::Arc;

/// One reading of a [`GainReductionMeter`]. Every value is in decibels and is
/// zero or more: 3.0 means the processor turned the level down by 3 dB.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct GainReduction {
    /// The reduction at the last frame of the latest block.
    pub current_db: f32,
    /// The mean reduction over the latest block.
    pub block_mean_db: f32,
    /// The largest reduction in the latest block.
    pub block_peak_db: f32,
    /// The largest reduction since a reader last cleared the hold.
    pub held_peak_db: f32,
    /// How many blocks the processor has written.
    pub blocks: u64,
}

#[derive(Default)]
struct Cells {
    current: AtomicU32,
    mean: AtomicU32,
    peak: AtomicU32,
    held: AtomicU32,
    blocks: AtomicU64,
}

/// A lock-free gain-reduction reading that a processor writes and any thread
/// reads. Cloning it gives another handle to the same values.
#[derive(Clone, Default)]
pub struct GainReductionMeter {
    cells: Arc<Cells>,
}

impl std::fmt::Debug for GainReductionMeter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("GainReductionMeter").field(&self.read()).finish()
    }
}

/// A reduction as stored: finite and at least zero. A non-negative `f32`
/// orders like its bits, so the held peak can rise with one `fetch_max`.
#[inline]
fn stored(db: f64) -> u32 {
    let db = if db.is_finite() { db.max(0.0) } else { 0.0 };
    (db as f32).to_bits()
}

impl GainReductionMeter {
    pub fn new() -> Self {
        Self::default()
    }

    /// Write the readings of one block. The processor calls this at the end
    /// of each block. It neither locks nor allocates.
    #[inline]
    pub fn publish(&self, current_db: f64, block_mean_db: f64, block_peak_db: f64) {
        let cells = &*self.cells;
        cells.current.store(stored(current_db), Ordering::Relaxed);
        cells.mean.store(stored(block_mean_db), Ordering::Relaxed);
        let peak = stored(block_peak_db);
        cells.peak.store(peak, Ordering::Relaxed);
        cells.held.fetch_max(peak, Ordering::Relaxed);
        cells.blocks.fetch_add(1, Ordering::Release);
    }

    /// The latest readings.
    pub fn read(&self) -> GainReduction {
        let cells = &*self.cells;
        let blocks = cells.blocks.load(Ordering::Acquire);
        GainReduction {
            current_db: f32::from_bits(cells.current.load(Ordering::Relaxed)),
            block_mean_db: f32::from_bits(cells.mean.load(Ordering::Relaxed)),
            block_peak_db: f32::from_bits(cells.peak.load(Ordering::Relaxed)),
            held_peak_db: f32::from_bits(cells.held.load(Ordering::Relaxed)),
            blocks,
        }
    }

    /// The held peak, cleared in the same step. A meter display calls this
    /// once per frame it draws, so each frame shows the largest reduction
    /// since the frame before.
    pub fn take_held_peak(&self) -> f32 {
        f32::from_bits(self.cells.held.swap(0, Ordering::Relaxed))
    }

    /// Whether `other` is a handle to the same meter.
    pub fn same_as(&self, other: &GainReductionMeter) -> bool {
        Arc::ptr_eq(&self.cells, &other.cells)
    }
}

/// The running numbers of one block, which a processor folds into its meter
/// at the end of the block.
#[derive(Debug, Clone, Copy, Default)]
pub struct BlockReduction {
    sum: f64,
    peak: f64,
    count: u32,
    last: f64,
}

impl BlockReduction {
    /// Count one frame's reduction in dB.
    #[inline(always)]
    pub fn add(&mut self, db: f64) {
        self.sum += db;
        self.peak = self.peak.max(db);
        self.count += 1;
        self.last = db;
    }

    /// Write the block to `meter` and start a new block. A block with no
    /// frames writes nothing.
    #[inline]
    pub fn publish(&mut self, meter: &GainReductionMeter) {
        if self.count > 0 {
            meter.publish(self.last, self.sum / self.count as f64, self.peak);
        }
        let last = self.last;
        *self = BlockReduction { last, ..BlockReduction::default() };
    }
}

/// Where a chain sits in the mix.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ChainPlace {
    /// The master chain.
    Master,
    /// The effects of the track with this name. A track played in several
    /// sections has one chain per section, so its meters appear once per
    /// section.
    Track(String),
    /// The effects of the bus with this name.
    Bus(String),
}

/// A modulated value's meter and where its effect sits.
#[derive(Debug, Clone)]
pub struct PlacedValue {
    pub place: ChainPlace,
    /// The effect's position in its chain, as for [`PlacedMeter`].
    pub position: usize,
    /// The effect's name for the value, see `Processor::set_param`.
    pub param: String,
    pub meter: super::effect_mod::ValueMeter,
}

/// A gain-reduction meter with where its effect sits.
#[derive(Debug, Clone)]
pub struct PlacedMeter {
    pub place: ChainPlace,
    /// The processor's position in its chain, from 0, in the order the
    /// stages are written.
    pub position: usize,
    /// For a multiband compressor, the band from 0 (the lowest). `None` for
    /// the whole processor.
    pub band: Option<usize>,
    /// The processor's debug name, such as `Limiter`.
    pub effect: &'static str,
    pub meter: GainReductionMeter,
}

/// The gain reduction of one meter over a whole render: one reading per
/// engine block.
#[derive(Debug, Clone)]
pub struct GainReductionSeries {
    pub place: ChainPlace,
    pub position: usize,
    pub band: Option<usize>,
    pub effect: &'static str,
    /// Length of one block in seconds. Reading `i` covers the block that
    /// starts at `i * block_seconds` on the engine's clock.
    pub block_seconds: f64,
    /// The mean reduction of each block, in dB.
    pub mean_db: Vec<f32>,
    /// The largest reduction of each block, in dB.
    pub peak_db: Vec<f32>,
}

impl GainReductionSeries {
    /// The mean reduction over the whole render, in dB.
    pub fn mean_db(&self) -> f64 {
        if self.mean_db.is_empty() {
            return 0.0;
        }
        self.mean_db.iter().map(|&v| v as f64).sum::<f64>() / self.mean_db.len() as f64
    }

    /// The largest reduction over the whole render, in dB.
    pub fn max_db(&self) -> f64 {
        self.peak_db.iter().fold(0.0f32, |m, &v| m.max(v)) as f64
    }

    /// The share of blocks, from 0 to 1, in which the reduction exceeded
    /// `db` at some frame.
    pub fn share_above(&self, db: f64) -> f64 {
        if self.peak_db.is_empty() {
            return 0.0;
        }
        self.peak_db.iter().filter(|&&v| v as f64 > db).count() as f64 / self.peak_db.len() as f64
    }
}

/// Reads a set of meters after every block of an offline render and keeps
/// one reading per block.
pub struct GainReductionRecorder {
    meters: Vec<PlacedMeter>,
    series: Vec<GainReductionSeries>,
    seen: Vec<u64>,
}

impl GainReductionRecorder {
    pub fn new(meters: Vec<PlacedMeter>, block_seconds: f64) -> Self {
        let series = meters
            .iter()
            .map(|m| GainReductionSeries {
                place: m.place.clone(),
                position: m.position,
                band: m.band,
                effect: m.effect,
                block_seconds,
                mean_db: Vec::new(),
                peak_db: Vec::new(),
            })
            .collect();
        let seen = meters.iter().map(|m| m.meter.read().blocks).collect();
        Self { meters, series, seen }
    }

    /// Take one reading of every meter. Call it after each block the engine
    /// renders. A meter whose processor did not run in the block, such as
    /// the chain of a track that is silent, records no reduction.
    pub fn record(&mut self) {
        for ((meter, series), seen) in self.meters.iter().zip(&mut self.series).zip(&mut self.seen) {
            let reading = meter.meter.read();
            let ran = reading.blocks != *seen;
            *seen = reading.blocks;
            let (mean, peak) = if ran { (reading.block_mean_db, reading.block_peak_db) } else { (0.0, 0.0) };
            series.mean_db.push(mean);
            series.peak_db.push(peak);
        }
    }

    pub fn finish(self) -> Vec<GainReductionSeries> {
        self.series
    }
}

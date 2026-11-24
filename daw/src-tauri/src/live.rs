//! Live song playback: stems rendered ahead on background threads, mixed in
//! the audio callback by the same [`Mixer`] the bounce uses.
//!
//! A [`Stem`] is filled once by its render thread and read without locks by the
//! callback. [`LivePlayer`] lives inside the callback: it reads every strip's
//! stem at the playhead, hands the blocks to the mixer, and keeps a small FIFO
//! because the mixer works in fixed blocks and the device asks for any size.
//!
//! ## Gain reduction
//!
//! A track's own effects run while its stem renders, ahead of the playhead.
//! So the render records every meter of the stem engine once per block, in
//! the stem, and [`GainReader`] looks the readings up at the playhead. The
//! master and bus effects run in the mixer at the playhead, so the reader
//! takes their meters' held peaks. Neither path touches the audio callback.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};

use lovelace::audio::meter::{ChainPlace, GainReductionMeter, PlacedMeter};
use lovelace::audio::mixer::{MasterParams, Mixer, MixerHandOver, MixerLayout, StripParams};
use serde::Serialize;

use crate::mixdown::{ChainOwner, EffectMap, EffectRacks, GainSource, ParamChange};

/// Frames per stored chunk. A chunk is published whole, so this is also how
/// far the render must get before the callback can read the next part.
pub const CHUNK_FRAMES: usize = 4096;
/// Frames per BFP16 scale: one engine block.
const SCALE_FRAMES: usize = 256;
const SCALES_PER_CHUNK: usize = CHUNK_FRAMES / SCALE_FRAMES;
/// Length of the crossfade when a re-rendered stem replaces a playing one.
pub const SWAP_FADE_FRAMES: u32 = 220;
/// Length of the crossfade when a new mixer replaces a playing one: 10 ms.
pub const MIXER_FADE_FRAMES: u32 = 441;
/// The most frames a mixer that a new one replaced plays while it fades
/// out: a fade, a block to start it, and room for further fades that new
/// mixers bring before it ends.
const FADING_PLAYS_AT_MOST: usize = 8_192;
/// Stems for a whole song are stored as f32 while they fit this budget.
pub const F32_BUDGET_BYTES: u64 = 400 * 1024 * 1024;

/// How a stem's samples are kept in memory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StemFormat {
    /// Exact. 8 bytes per stereo frame.
    F32,
    /// 16-bit samples with one f32 scale per channel per 256 frames: the peak
    /// of that block maps to full scale. 4 bytes per stereo frame, no clipping
    /// at any level, quantisation ~96 dB below each block's peak.
    Bfp16,
}

impl StemFormat {
    /// f32 when every stem of the song fits [`F32_BUDGET_BYTES`], else BFP16.
    pub fn for_song(stems: usize, frames: u64) -> Self {
        if stems as u64 * frames * 8 <= F32_BUDGET_BYTES { StemFormat::F32 } else { StemFormat::Bfp16 }
    }
}

enum Chunk {
    F32(Box<[f32]>),
    Bfp16 { samples: Box<[i16]>, scales: Box<[f32]> },
}

impl Chunk {
    fn encode(format: StemFormat, interleaved: &[f32]) -> Self {
        match format {
            StemFormat::F32 => Chunk::F32(interleaved.into()),
            StemFormat::Bfp16 => {
                let mut samples = vec![0i16; interleaved.len()].into_boxed_slice();
                let mut scales = vec![0.0f32; SCALES_PER_CHUNK * 2].into_boxed_slice();
                for (block, frames) in interleaved.chunks(SCALE_FRAMES * 2).enumerate() {
                    for ch in 0..2 {
                        let peak = frames.iter().skip(ch).step_by(2).fold(0.0f32, |m, s| m.max(s.abs()));
                        let scale = if peak > 0.0 { peak / i16::MAX as f32 } else { 0.0 };
                        scales[block * 2 + ch] = scale;
                        if scale == 0.0 {
                            continue;
                        }
                        for (i, s) in frames.iter().enumerate().skip(ch).step_by(2) {
                            samples[block * SCALE_FRAMES * 2 + i] = (s / scale).round() as i16;
                        }
                    }
                }
                Chunk::Bfp16 { samples, scales }
            }
        }
    }

    /// Copy frames `from..from + out.len() / 2` of this chunk into `out`.
    fn decode(&self, from: usize, out: &mut [f32]) {
        match self {
            Chunk::F32(data) => out.copy_from_slice(&data[from * 2..from * 2 + out.len()]),
            Chunk::Bfp16 { samples, scales } => {
                for (i, o) in out.iter_mut().enumerate() {
                    let idx = from * 2 + i;
                    let scale = scales[(idx / (SCALE_FRAMES * 2)) * 2 + idx % 2];
                    *o = samples[idx] as f32 * scale;
                }
            }
        }
    }
}

struct StemData {
    format: StemFormat,
    frames: u64,
    chunks: Box<[OnceLock<Chunk>]>,
    /// Frames published so far; every chunk below it is set.
    frontier: AtomicU64,
}

/// One meter of a stem engine: the largest reduction of every block, in dB
/// as `f32` bits.
struct StemMeter {
    place: ChainPlace,
    position: usize,
    band: Option<usize>,
    effect: &'static str,
    peaks: Box<[AtomicU32]>,
}

/// Every meter of a stem engine, block by block.
struct StemGain {
    block_frames: u64,
    meters: Box<[StemMeter]>,
    /// Blocks recorded so far; every peak below it is set.
    recorded: AtomicU64,
}

/// One track's pre-fader audio for the whole song, filled ahead of playback.
#[derive(Default)]
pub struct Stem {
    data: OnceLock<StemData>,
    gain: OnceLock<StemGain>,
    failed: OnceLock<String>,
    cancelled: AtomicBool,
}

/// What a read found.
#[derive(Debug, PartialEq, Eq)]
pub enum Read {
    /// `out` holds the audio (silence past the stem's end or after a failure).
    Ready,
    /// The render has not reached these frames yet.
    Pending,
}

impl Stem {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    /// A stem with no frames, complete at once: silence for a strip whose
    /// render has not reached the playhead yet.
    pub fn silent() -> Arc<Self> {
        let stem = Self::new();
        let _ = stem.data.set(StemData { format: StemFormat::F32, frames: 0, chunks: Box::new([]), frontier: AtomicU64::new(0) });
        stem
    }

    /// Stop the render thread at its next block.
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Acquire)
    }

    pub fn fail(&self, error: String) {
        let _ = self.failed.set(error);
    }

    /// Total frames, once the render thread has compiled the stem.
    pub fn frames(&self) -> Option<u64> {
        self.data.get().map(|d| d.frames)
    }

    pub fn is_complete(&self) -> bool {
        self.failed.get().is_some()
            || self.data.get().is_some_and(|d| d.frontier.load(Ordering::Acquire) >= d.frames)
    }

    /// Bytes held by the stored samples.
    #[cfg(test)]
    pub fn memory_bytes(&self) -> u64 {
        self.data.get().map_or(0, |d| {
            let per_frame = match d.format {
                StemFormat::F32 => 8,
                StemFormat::Bfp16 => 4,
            };
            let written = d.chunks.iter().filter(|c| c.get().is_some()).count() as u64;
            written * CHUNK_FRAMES as u64 * per_frame
        })
    }

    /// The largest reduction of meter `index` in the frames `from..to`, or in
    /// the block at `from` when the range is empty. `None` while the render
    /// has not reached those frames.
    fn gain_peak(&self, index: usize, from: u64, to: u64) -> Option<f32> {
        let gain = self.gain.get()?;
        let meter = gain.meters.get(index)?;
        let first = from / gain.block_frames;
        let last = (to.max(from + 1) - 1) / gain.block_frames;
        let recorded = gain.recorded.load(Ordering::Acquire);
        if last >= recorded {
            return None;
        }
        Some((first..=last).map(|b| f32::from_bits(meter.peaks[b as usize].load(Ordering::Relaxed))).fold(0.0, f32::max))
    }

    /// Read `out.len() / 2` stereo frames starting at `frame`.
    pub fn read(&self, frame: u64, out: &mut [f32]) -> Read {
        if self.failed.get().is_some() {
            out.fill(0.0);
            return Read::Ready;
        }
        let Some(data) = self.data.get() else { return Read::Pending };
        let wanted = out.len() as u64 / 2;
        let audible_end = (frame + wanted).min(data.frames);
        if audible_end > data.frontier.load(Ordering::Acquire) {
            return Read::Pending;
        }
        let mut at = frame;
        let mut written = 0usize;
        while at < audible_end {
            let chunk = (at / CHUNK_FRAMES as u64) as usize;
            let offset = (at % CHUNK_FRAMES as u64) as usize;
            let n = ((CHUNK_FRAMES - offset) as u64).min(audible_end - at) as usize;
            match data.chunks[chunk].get() {
                Some(c) => c.decode(offset, &mut out[written * 2..(written + n) * 2]),
                None => return Read::Pending,
            }
            at += n as u64;
            written += n;
        }
        out[written * 2..].fill(0.0);
        Read::Ready
    }
}

/// Fills a [`Stem`] block by block from its render thread.
pub struct StemWriter {
    stem: Arc<Stem>,
    pending: Vec<f32>,
    next_chunk: usize,
}

impl StemWriter {
    /// Size the stem once its length is known.
    pub fn start(stem: Arc<Stem>, format: StemFormat, frames: u64) -> Self {
        let chunks = (frames as usize).div_ceil(CHUNK_FRAMES);
        let _ = stem.data.set(StemData {
            format,
            frames,
            chunks: (0..chunks).map(|_| OnceLock::new()).collect(),
            frontier: AtomicU64::new(0),
        });
        Self { stem, pending: Vec::with_capacity(CHUNK_FRAMES * 2), next_chunk: 0 }
    }

    /// Append interleaved stereo frames.
    pub fn push(&mut self, mut block: &[f32]) {
        while !block.is_empty() {
            let room = CHUNK_FRAMES * 2 - self.pending.len();
            let n = room.min(block.len());
            self.pending.extend_from_slice(&block[..n]);
            block = &block[n..];
            if self.pending.len() == CHUNK_FRAMES * 2 {
                self.publish();
            }
        }
    }

    /// Publish what is left. The stem is complete afterwards.
    pub fn finish(mut self) {
        if !self.pending.is_empty() {
            self.pending.resize(CHUNK_FRAMES * 2, 0.0);
            self.publish();
        }
        if let Some(data) = self.stem.data.get() {
            data.frontier.store(data.frames, Ordering::Release);
        }
    }

    fn publish(&mut self) {
        let Some(data) = self.stem.data.get() else { return };
        if let Some(slot) = data.chunks.get(self.next_chunk) {
            let _ = slot.set(Chunk::encode(data.format, &self.pending));
            self.next_chunk += 1;
            let frontier = (self.next_chunk as u64 * CHUNK_FRAMES as u64).min(data.frames);
            data.frontier.store(frontier, Ordering::Release);
        }
        self.pending.clear();
    }
}

/// Render a compiled stem engine into `stem` until done or cancelled. Every
/// gain-reduction meter of the engine is recorded once per block.
pub fn render_stem(stem: Arc<Stem>, mut engine: crate::mixdown::StemEngine, format: StemFormat) {
    let block_frames = engine.engine.config.block_size;
    let blocks = (engine.frames as usize).div_ceil(block_frames);
    let meters = engine.engine.gain_reduction_meters();
    let _ = stem.gain.set(StemGain {
        block_frames: block_frames as u64,
        meters: meters
            .iter()
            .map(|m| StemMeter {
                place: m.place.clone(),
                position: m.position,
                band: m.band,
                effect: m.effect,
                peaks: (0..blocks).map(|_| AtomicU32::new(0)).collect(),
            })
            .collect(),
        recorded: AtomicU64::new(0),
    });
    let gain = stem.gain.get().expect("set above");
    for m in &meters {
        m.meter.take_held_peak();
    }
    let mut writer = StemWriter::start(stem.clone(), format, engine.frames);
    let mut block = vec![0.0f32; block_frames * 2];
    let mut at = 0u64;
    let mut index = 0usize;
    while at < engine.frames {
        if stem.is_cancelled() {
            return;
        }
        engine.engine.process(&mut block);
        for (m, series) in meters.iter().zip(gain.meters.iter()) {
            series.peaks[index].store(m.meter.take_held_peak().to_bits(), Ordering::Relaxed);
        }
        index += 1;
        gain.recorded.store(index as u64, Ordering::Release);
        let n = ((engine.frames - at) as usize).min(block_frames);
        writer.push(&block[..n * 2]);
        at += n as u64;
    }
    writer.finish();
}

/// One strip's stem, and a replacement fading in once it reaches the playhead.
pub struct StripSlot {
    /// The id of the track the strip plays.
    id: u32,
    stem: Arc<Stem>,
    next: Option<(Arc<Stem>, u32)>,
}

/// A new song (or a changed part of one) for the player.
pub struct Load {
    /// `None` keeps the current mixer and its FX state.
    pub mixer: Option<Box<Mixer>>,
    /// Number of the mixer this load plays, see [`SongCache::mixer_number`].
    pub mixer_number: u64,
    pub stems: Vec<Arc<Stem>>,
    /// The id of the track of each stem.
    pub ids: Vec<u32>,
    pub metronome: Option<Arc<Stem>>,
    pub strips: Vec<StripParams>,
    pub master: MasterParams,
    /// Effect values for the mixer the player keeps to glide to.
    pub effects: Vec<ParamChange>,
    /// Which state of the mixer it replaces the new mixer takes over, so
    /// tails, echoes, ducks and envelopes play on.
    pub hand_over: MixerHandOver,
    /// The new mixer has the strips of the one it replaces, track for track,
    /// so the player can fade from one to the other.
    pub same_strips: bool,
    /// Fade changed stems in once they reach the playhead, instead of
    /// replacing them at once and waiting for them. A new mixer fades in
    /// over the old one.
    pub crossfade: bool,
    /// Room for the strips of the load, made before the load reaches the
    /// audio callback, so the callback never grows a list.
    strip_room: Vec<StripSlot>,
    block_room: Vec<Vec<f32>>,
    peak_room: Vec<[f32; 2]>,
    /// One silent stem per strip, to play until a strip's new render
    /// reaches the playhead.
    silent: Vec<Arc<Stem>>,
}

/// Something the player lets go of. The audio callback must not free it, so
/// it is sent to another thread and dropped there. Sending it moves it and
/// allocates nothing. Nothing reads the fields: they are only held until
/// they are dropped.
#[allow(dead_code)]
pub enum Retired {
    Stem(Arc<Stem>),
    Mixer(Box<Mixer>),
    /// A layout's strips and a block for each.
    Strips(Vec<StripSlot>, Vec<Vec<f32>>),
    /// Strips that left the song, with the list that held them.
    Slots(std::vec::IntoIter<StripSlot>),
    Load(Box<Load>),
    /// Mixer settings the player replaced.
    Mix(Box<MixSettings>),
    Glides(Vec<ParamChange>),
}

/// The fader, pan, mute and solo of every strip, and the master's.
#[derive(Default)]
pub struct MixSettings {
    pub strips: Vec<StripParams>,
    pub master: MasterParams,
}

/// What happened in one call to [`LivePlayer::render`].
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Rendered {
    /// A stem had not reached the playhead; the rest of the output is silence.
    pub underrun: bool,
    /// Every stem is complete and the playhead passed the song's end.
    pub ended: bool,
}

/// The playback loop region in frames.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LoopRegion {
    pub start: u64,
    pub end: u64,
}

/// A mixer that a newer one replaced, fading out.
struct Fading {
    mixer: Box<Mixer>,
    /// Its share of the fading mix.
    weight: f32,
    /// The strips it plays, as an index into [`LivePlayer::fade_strips`].
    /// `None` when it has the strips of the playing mixer.
    strips: Option<usize>,
}

/// Most mixers that fade out at once. A new mixer that comes while this
/// many fade drops the one with the smallest share.
const MAX_FADING: usize = 4;

pub struct LivePlayer {
    mixer: Option<Box<Mixer>>,
    /// The mixers newer ones replaced. Together they play the fading mix,
    /// which fades out while the playing mixer fades in. A new mixer that
    /// comes during a fade joins them with the share it had, so the sum
    /// never jumps.
    fading: Vec<Fading>,
    /// Frames of the fade so far.
    faded: u32,
    /// Strips of older layouts that fading mixers play, and a block for
    /// each strip, such as after a track was added.
    fade_strips: Vec<(Vec<StripSlot>, Vec<Vec<f32>>)>,
    faded_mix: Vec<f32>,
    fade_one: Vec<f32>,
    strips: Vec<StripSlot>,
    metronome: Option<Arc<Stem>>,
    /// Next frame the mixer will produce.
    cursor: u64,
    fifo: Vec<f32>,
    fifo_read: usize,
    stem_blocks: Vec<Vec<f32>>,
    fade_block: Vec<f32>,
    metro_block: Vec<f32>,
    mixed: Vec<f32>,
    peaks: Vec<[f32; 2]>,
    mixer_number: u64,
}

impl Default for LivePlayer {
    fn default() -> Self {
        Self::new()
    }
}

impl LivePlayer {
    pub fn new() -> Self {
        Self {
            mixer: None,
            fading: Vec::with_capacity(MAX_FADING),
            faded: 0,
            fade_strips: Vec::with_capacity(MAX_FADING),
            faded_mix: Vec::new(),
            fade_one: Vec::new(),
            strips: Vec::new(),
            metronome: None,
            cursor: 0,
            fifo: Vec::with_capacity(8192),
            fifo_read: 0,
            stem_blocks: Vec::new(),
            fade_block: Vec::new(),
            metro_block: Vec::new(),
            mixed: Vec::new(),
            peaks: Vec::new(),
            mixer_number: 0,
        }
    }

    pub fn has_song(&self) -> bool {
        self.mixer.is_some()
    }

    /// The frame the listener hears next: the cursor minus what waits in the FIFO.
    pub fn position(&self) -> u64 {
        let queued = ((self.fifo.len() - self.fifo_read) / 2) as u64;
        self.cursor.saturating_sub(queued)
    }

    /// Start playing at `frame`. A start where the last play stopped carries
    /// on, so a pause and a resume sound like one play. A start anywhere
    /// else brings the mixer's effects to rest first and ends a fade from
    /// an older mixer, so the song sounds as it does from a fresh render, as
    /// an export renders it. The older mixer goes to `retire`.
    pub fn start_at(&mut self, frame: u64, retire: &mut impl FnMut(Retired)) {
        if frame != self.position() {
            if let Some(m) = self.mixer.as_mut() {
                m.reset_effects();
            }
            self.end_fade(retire);
        }
        self.seek(frame);
    }

    /// Stop the fade from an older mixer, and hand that mixer and its
    /// strips to `retire`.
    fn end_fade(&mut self, retire: &mut impl FnMut(Retired)) {
        for old in self.fading.drain(..) {
            retire(Retired::Mixer(old.mixer));
        }
        for (strips, blocks) in self.fade_strips.drain(..) {
            Self::cancel_unplayed(&strips, &self.strips);
            retire(Retired::Strips(strips, blocks));
        }
        self.faded = 0;
    }

    /// Stop the render of every stem in `gone` that no strip of `playing`
    /// plays or fades to.
    fn cancel_unplayed(gone: &[StripSlot], playing: &[StripSlot]) {
        let plays = |stem: &Arc<Stem>| {
            playing.iter().any(|p| Arc::ptr_eq(&p.stem, stem) || p.next.as_ref().is_some_and(|(next, _)| Arc::ptr_eq(next, stem)))
        };
        for slot in gone {
            for stem in std::iter::once(&slot.stem).chain(slot.next.as_ref().map(|(next, _)| next)) {
                if !plays(stem) {
                    stem.cancel();
                }
            }
        }
    }

    /// Let `old`, the mixer a new one replaces, fade out. The mixers that
    /// already fade keep the share of the output they have now, and `old`
    /// takes the rest, so the output goes on without a step.
    fn fade_out(&mut self, old: Box<Mixer>, retire: &mut impl FnMut(Retired)) {
        let t = (self.faded as f32 / MIXER_FADE_FRAMES as f32).min(1.0);
        let weight = if self.fading.is_empty() { 1.0 } else { t };
        for f in &mut self.fading {
            f.weight *= 1.0 - t;
        }
        if self.fading.len() == MAX_FADING {
            let smallest = (0..self.fading.len()).min_by(|&a, &b| self.fading[a].weight.total_cmp(&self.fading[b].weight)).expect("full");
            retire(Retired::Mixer(self.fading.swap_remove(smallest).mixer));
        }
        self.fading.push(Fading { mixer: old, weight, strips: None });
        self.faded = 0;
    }

    /// Jump to `frame`. Queued audio is dropped; the mixer's FX state is kept.
    pub fn seek(&mut self, frame: u64) {
        self.cursor = frame;
        self.fifo.clear();
        self.fifo_read = 0;
        if let Some(m) = self.mixer.as_mut() {
            m.seek(frame);
        }
        for old in &mut self.fading {
            old.mixer.seek(frame);
        }
    }

    /// Post-fader peaks of each strip's last block, and the number of the
    /// mixer the strips belong to.
    pub fn strip_peaks(&self) -> (u64, &[[f32; 2]]) {
        (self.mixer_number, &self.peaks)
    }

    /// Peak of each bus over the last block, in the order of the mixer's
    /// [`Mixer::bus_names`], and the number of that mixer.
    pub fn bus_peaks(&self) -> (u64, &[[f32; 2]]) {
        (self.mixer_number, self.mixer.as_ref().map_or(&[], |m| m.bus_peaks()))
    }

    /// The song's length, once every stem has compiled.
    pub fn song_frames(&self) -> Option<u64> {
        let mut longest = 0;
        for slot in &self.strips {
            longest = longest.max(slot.stem.frames()?);
        }
        Some(longest)
    }

    pub fn is_complete(&self) -> bool {
        self.strips.iter().all(|s| s.stem.is_complete() && s.next.as_ref().is_none_or(|(n, _)| n.is_complete()))
    }

    /// Take `load` into the playing song. A load made for an older mixer
    /// than the one playing, such as a build that finished late, is ignored.
    pub fn load(&mut self, load: impl Into<Box<Load>>, retire: &mut impl FnMut(Retired)) {
        let mut load = load.into();
        if load.mixer_number < self.mixer_number {
            retire(Retired::Load(load));
            return;
        }
        self.mixer_number = load.mixer_number;
        let mut new_layout = false;
        // The strips of the layout a new layout replaces, when no fading
        // mixer plays them.
        let mut gone = None;
        if let Some(mut mixer) = load.mixer.take() {
            if let Some(old) = self.mixer.as_mut() {
                mixer.adopt_state(old, &load.hand_over, FADING_PLAYS_AT_MOST);
            }
            mixer.seek(self.cursor);
            // The new mixer fades in over the old one, which keeps playing
            // the stems it had meanwhile.
            let fade = load.crossfade && self.mixer.is_some();
            if !fade {
                self.end_fade(retire);
            }
            if let Some(old) = self.mixer.replace(mixer) {
                if fade {
                    self.fade_out(old, retire);
                } else {
                    retire(Retired::Mixer(old));
                }
            }
            if !load.same_strips {
                new_layout = true;
                let strips = std::mem::replace(&mut self.strips, std::mem::take(&mut load.strip_room));
                let blocks = std::mem::replace(&mut self.stem_blocks, std::mem::take(&mut load.block_room));
                if fade && self.fade_strips.len() < MAX_FADING {
                    let index = self.fade_strips.len();
                    self.fade_strips.push((strips, blocks));
                    for old in self.fading.iter_mut().filter(|f| f.strips.is_none()) {
                        old.strips = Some(index);
                    }
                } else {
                    // With no room left for another layout, the older mixers
                    // stop at once rather than play strips that are not theirs.
                    self.end_fade(retire);
                    gone = Some((strips, blocks));
                }
            }
        }
        // A stem that leaves a slot here plays no more, and its render stops.
        let mut drop_stem = |stem: Arc<Stem>| {
            stem.cancel();
            retire(Retired::Stem(stem));
        };
        if new_layout {
            // A track that had a strip keeps playing its stem until a new
            // render of it reaches the playhead. A new track is silent until
            // then.
            let before = self.fade_strips.last().filter(|_| !self.fading.is_empty()).map(|(strips, _)| strips);
            for (&id, stem) in load.ids.iter().zip(load.stems.drain(..)) {
                let playing = before.and_then(|strips| strips.iter().find(|slot| slot.id == id)).map(|slot| &slot.stem);
                let slot = match playing {
                    Some(old) if Arc::ptr_eq(old, &stem) => StripSlot { id, stem, next: None },
                    Some(old) if load.crossfade => StripSlot { id, stem: old.clone(), next: Some((stem, 0)) },
                    _ if load.crossfade => match load.silent.pop() {
                        Some(silent) => StripSlot { id, stem: silent, next: Some((stem, 0)) },
                        None => StripSlot { id, stem, next: None },
                    },
                    _ => StripSlot { id, stem, next: None },
                };
                self.strips.push(slot);
            }
        } else {
            let mut old = std::mem::replace(&mut self.strips, std::mem::take(&mut load.strip_room)).into_iter();
            for (&id, stem) in load.ids.iter().zip(load.stems.drain(..)) {
                match old.next() {
                    Some(mut slot) if Arc::ptr_eq(&slot.stem, &stem) => {
                        if let Some((next, _)) = slot.next.take() {
                            drop_stem(next);
                        }
                        self.strips.push(slot);
                    }
                    // The same replacement again keeps fading in where it is.
                    Some(slot) if slot.next.as_ref().is_some_and(|(next, _)| Arc::ptr_eq(next, &stem)) => self.strips.push(slot),
                    Some(mut slot) if load.crossfade => {
                        if let Some((next, _)) = slot.next.replace((stem, 0)) {
                            drop_stem(next);
                        }
                        self.strips.push(slot);
                    }
                    Some(slot) => {
                        drop_stem(slot.stem);
                        if let Some((next, _)) = slot.next {
                            drop_stem(next);
                        }
                        self.strips.push(StripSlot { id, stem, next: None });
                    }
                    None => self.strips.push(StripSlot { id, stem, next: None }),
                }
            }
            for slot in old.by_ref() {
                drop_stem(slot.stem);
                if let Some((next, _)) = slot.next {
                    drop_stem(next);
                }
            }
            retire(Retired::Slots(old));
        }
        if let Some((strips, blocks)) = gone {
            Self::cancel_unplayed(&strips, &self.strips);
            retire(Retired::Strips(strips, blocks));
        }
        if let Some(old) = std::mem::replace(&mut self.metronome, load.metronome.take()) {
            retire(Retired::Stem(old));
        }
        self.swap_mix(&mut load.strips, &mut load.master);
        self.glide_effects(load.mixer_number, &load.effects);
        let frames = self.mixer.as_ref().map_or(0, |m| m.block_frames());
        if self.stem_blocks.len() != self.strips.len() || self.stem_blocks.first().is_some_and(|b| b.len() != frames * 2) {
            std::mem::swap(&mut self.stem_blocks, &mut load.block_room);
        }
        self.stem_blocks.resize_with(self.strips.len(), Vec::new);
        for b in &mut self.stem_blocks {
            b.resize(frames * 2, 0.0);
        }
        self.fade_block.resize(frames * 2, 0.0);
        self.metro_block.resize(frames * 2, 0.0);
        self.mixed.resize(frames * self.mixer.as_ref().map_or(2, |m| m.channels()), 0.0);
        self.faded_mix.resize(self.mixed.len(), 0.0);
        self.fade_one.resize(self.mixed.len(), 0.0);
        if self.peaks.len() != self.strips.len() {
            std::mem::swap(&mut self.peaks, &mut load.peak_room);
        }
        self.peaks.resize(self.strips.len(), [0.0; 2]);
        retire(Retired::Load(load));
    }

    /// Move effect values of the playing mix. They are for mixer number
    /// `mixer_number`, and a newer mixer ignores them.
    pub fn glide_effects(&mut self, mixer_number: u64, changes: &[ParamChange]) {
        if mixer_number != self.mixer_number {
            return;
        }
        if let Some(mixer) = self.mixer.as_mut() {
            for c in changes {
                mixer.glide_effect(&c.place, c.position, &c.name, c.value);
            }
        }
    }

    /// Give the playing mixer the settings in `mix`, and leave its old
    /// settings there, so the audio callback frees nothing.
    pub fn set_mix(&mut self, mix: &mut MixSettings) {
        self.swap_mix(&mut mix.strips, &mut mix.master);
    }

    fn swap_mix(&mut self, strips: &mut [StripParams], master: &mut MasterParams) {
        if let Some(mixer) = self.mixer.as_mut() {
            for (i, p) in strips.iter_mut().enumerate() {
                mixer.swap_strip(i, p);
            }
            mixer.swap_master(master);
        }
    }

    /// Read `n` frames from `stem` starting at `from`, wrapping at the loop end.
    fn read_wrapped(stem: &Stem, from: u64, region: Option<LoopRegion>, out: &mut [f32]) -> Read {
        let n = out.len() / 2;
        let mut done = 0;
        let mut at = from;
        while done < n {
            let mut span = n - done;
            if let Some(r) = region {
                if at >= r.end {
                    at = r.start;
                }
                span = span.min((r.end - at) as usize);
            }
            if stem.read(at, &mut out[done * 2..(done + span) * 2]) == Read::Pending {
                return Read::Pending;
            }
            done += span;
            at += span as u64;
        }
        Read::Ready
    }

    fn advance(at: u64, frames: u64, region: Option<LoopRegion>) -> (u64, bool) {
        let Some(r) = region else { return (at + frames, false) };
        let mut at = if at >= r.end { r.start } else { at };
        let mut left = frames;
        let mut wrapped = false;
        while left > 0 {
            let span = left.min(r.end - at);
            at += span;
            left -= span;
            if at >= r.end {
                at = r.start;
                wrapped = true;
            }
        }
        (at, wrapped)
    }

    /// Mix the next block into the FIFO. False when a stem was not ready.
    fn mix_block(&mut self, region: Option<LoopRegion>, retire: &mut impl FnMut(Retired)) -> bool {
        let Some(mixer) = self.mixer.as_mut() else { return false };
        let frames = mixer.block_frames();
        let start = match region {
            Some(r) if self.cursor >= r.end => r.start,
            _ => self.cursor,
        };
        if start != self.cursor {
            mixer.seek(start);
            for old in &mut self.fading {
                old.mixer.seek(start);
            }
        }
        for (slot, block) in self.strips.iter_mut().zip(self.stem_blocks.iter_mut()) {
            if Self::read_wrapped(&slot.stem, start, region, block) == Read::Pending {
                return false;
            }
            if let Some((next, faded)) = slot.next.as_mut() {
                if Self::read_wrapped(next, start, region, &mut self.fade_block) == Read::Ready {
                    for i in 0..frames {
                        let t = (*faded as f32 / SWAP_FADE_FRAMES as f32).min(1.0);
                        let (g_old, g_new) = ((t * std::f32::consts::FRAC_PI_2).cos(), (t * std::f32::consts::FRAC_PI_2).sin());
                        for c in 0..2 {
                            block[2 * i + c] = block[2 * i + c] * g_old + self.fade_block[2 * i + c] * g_new;
                        }
                        *faded = (*faded + 1).min(SWAP_FADE_FRAMES);
                    }
                    if *faded >= SWAP_FADE_FRAMES {
                        let (next, _) = slot.next.take().expect("fading stem");
                        let replaced = std::mem::replace(&mut slot.stem, next);
                        replaced.cancel();
                        retire(Retired::Stem(replaced));
                    }
                }
            }
        }
        let metro_ready = match &self.metronome {
            Some(m) => Self::read_wrapped(m, start, region, &mut self.metro_block) == Read::Ready,
            None => true,
        };
        if !metro_ready {
            return false;
        }
        mixer.process(&self.stem_blocks, &mut self.mixed);
        for (peak, p) in self.peaks.iter_mut().zip(mixer.strip_peaks()) {
            *peak = p;
        }
        let channels = mixer.channels();
        if !self.fading.is_empty() {
            for (strips, blocks) in &mut self.fade_strips {
                for (slot, block) in strips.iter().zip(blocks.iter_mut()) {
                    if Self::read_wrapped(&slot.stem, start, region, block) == Read::Pending {
                        block.fill(0.0);
                    }
                }
            }
            self.faded_mix.fill(0.0);
            for old in &mut self.fading {
                let blocks = match old.strips {
                    Some(index) => &self.fade_strips[index].1,
                    None => &self.stem_blocks,
                };
                old.mixer.process(blocks, &mut self.fade_one);
                for (sum, x) in self.faded_mix.iter_mut().zip(&self.fade_one) {
                    *sum += old.weight * x;
                }
            }
            for i in 0..frames {
                // The new mixer took over the state of the old ones, so they
                // play nearly the same sound, and a linear fade keeps its level.
                let t = (self.faded as f32 / MIXER_FADE_FRAMES as f32).min(1.0);
                let (g_old, g_new) = (1.0 - t, t);
                for c in 0..channels {
                    let at = i * channels + c;
                    self.mixed[at] = self.mixed[at] * g_new + self.faded_mix[at] * g_old;
                }
                self.faded = (self.faded + 1).min(MIXER_FADE_FRAMES);
            }
            if self.faded >= MIXER_FADE_FRAMES {
                self.end_fade(retire);
            }
        }
        self.fifo.drain(..self.fifo_read);
        self.fifo_read = 0;
        for i in 0..frames {
            let metro = if self.metronome.is_some() { [self.metro_block[2 * i], self.metro_block[2 * i + 1]] } else { [0.0; 2] };
            self.fifo.push(self.mixed[i * channels] + metro[0]);
            self.fifo.push(self.mixed[i * channels + channels.min(2) - 1] + metro[1]);
        }
        self.cursor = Self::advance(start, frames as u64, region).0;
        true
    }

    /// Fill `out` (interleaved stereo) with the next frames of the song.
    pub fn render(&mut self, out: &mut [f32], region: Option<LoopRegion>, retire: &mut impl FnMut(Retired)) -> Rendered {
        let mut written = 0;
        while written < out.len() {
            if self.fifo_read < self.fifo.len() {
                let n = (self.fifo.len() - self.fifo_read).min(out.len() - written);
                out[written..written + n].copy_from_slice(&self.fifo[self.fifo_read..self.fifo_read + n]);
                self.fifo_read += n;
                written += n;
                continue;
            }
            if region.is_none() && self.is_complete() && self.song_frames().is_some_and(|end| self.cursor >= end) {
                out[written..].fill(0.0);
                return Rendered { underrun: false, ended: true };
            }
            if !self.mix_block(region, retire) {
                out[written..].fill(0.0);
                return Rendered { underrun: true, ended: false };
            }
        }
        Rendered::default()
    }
}


/// The stems and mix program the player holds, keyed by their `.lace` text,
/// so a new play request only renders what changed.
#[derive(Default)]
pub struct SongCache {
    stems: std::collections::HashMap<u32, (String, Arc<Stem>)>,
    metronome: Option<(String, Arc<Stem>)>,
    /// The mix program of the mixer the player holds, with the values its
    /// processors can take flattened, see [`crate::mixdown::mix_shape`].
    mix_shape: Option<String>,
    /// The effect values that mixer plays.
    racks: EffectRacks,
    /// What of that mixer carries state, for the mixer that replaces it.
    layout: MixerLayout,
    strip_ids: Vec<u32>,
    /// The strips of [`SongCache::strip_ids`] that play one kit pad for a duck.
    strip_cues: Vec<crate::pad_duck::PadCue>,
    /// Counts the mixers built, so a bus reading can be matched to its ids.
    mixer_number: u64,
    /// The session's bus id of each bus of the current mixer, in the order of
    /// its [`Mixer::bus_names`]. `None` for a bus the session does not have.
    bus_ids: Vec<Option<u32>>,
    /// The meters of the mixer the player holds.
    mix_meters: Vec<PlacedMeter>,
    /// The meters of the values modulators move in the mixer.
    mix_values: Vec<lovelace::audio::meter::PlacedValue>,
    gain: Arc<LiveGain>,
    /// The song last prepared and whether it had the metronome, for an
    /// effect edit that needs a new mixer.
    song: Option<(crate::session::Session, bool)>,
    /// Frames per block of the mixers built.
    block_frames: usize,
}

/// What a new mixer setting brings to the player, see [`SongCache::set_mix`].
pub struct MixUpdate {
    pub strips: Vec<StripParams>,
    pub master: MasterParams,
    /// The number of the mixer the glides are for.
    pub mixer_number: u64,
    pub glides: Vec<ParamChange>,
    /// A new mixer for an effect edit its processors cannot glide to.
    pub load: Option<Load>,
}

/// Runs a stem render somewhere off the caller's thread.
pub type Spawn<'a> = &'a mut dyn FnMut(Box<dyn FnOnce() + Send>);
/// Reports a stem that failed to compile.
pub type Report = Arc<dyn Fn(String) + Send + Sync>;

impl SongCache {
    /// Build what the player needs for `session`. Unchanged stems and an
    /// unchanged mix program are reused; changed stems start rendering through
    /// `spawn`. With `crossfade`, stems being replaced keep rendering so they
    /// can play until their replacement reaches the playhead.
    pub fn prepare(
        &mut self,
        session: &crate::session::Session,
        metronome: bool,
        base: &std::path::Path,
        crossfade: bool,
        spawn: Spawn,
        report: Report,
    ) -> Result<Load, String> {
        use crate::mixdown::{compile_stem, MixPlan};
        let plan = MixPlan::of(session)?;
        let shape = crate::mixdown::mix_shape(session)?;
        let racks = EffectRacks::of(session);
        let glides = (self.mix_shape.as_deref() == Some(shape.as_str())).then(|| self.racks.changes_to(&racks)).flatten();
        let mut hand_over = MixerHandOver::default();
        let mixer = if glides.is_some() {
            None
        } else {
            let mixer = plan.compile_mixer(base)?;
            let layout = mixer.layout();
            hand_over = MixerHandOver::between(&self.layout, &layout);
            self.layout = layout;
            self.block_frames = mixer.block_frames();
            self.mix_meters = mixer.gain_reduction_meters();
            self.mix_values = mixer.value_meters();
            self.mixer_number += 1;
            self.bus_ids = mixer
                .bus_names()
                .iter()
                .map(|name| session.buses.iter().find(|b| &b.name == name).map(|b| b.id))
                .collect();
            Some(Box::new(mixer))
        };
        self.song = Some((session.clone(), metronome));
        let format = StemFormat::for_song(plan.stems.len() + usize::from(metronome), plan.song_frames);
        let mut start = |lace: String, label: String| -> Arc<Stem> {
            let stem = Stem::new();
            let (job_stem, base, report, song_frames) = (stem.clone(), base.to_path_buf(), report.clone(), plan.song_frames);
            spawn(Box::new(move || match compile_stem(&lace, &base, song_frames) {
                Ok(engine) => render_stem(job_stem, engine, format),
                Err(e) => {
                    let message = format!("{label}: {e}");
                    job_stem.fail(message.clone());
                    report(message);
                }
            }));
            stem
        };

        let mut kept = std::collections::HashMap::new();
        let mut stems = Vec::with_capacity(plan.stems.len());
        for (id, lace) in &plan.stems {
            let key = format!("{}\n{lace}", plan.song_frames);
            let stem = match self.stems.remove(id) {
                Some((old_key, stem)) if old_key == key => stem,
                old => {
                    if let Some((_, old)) = old.filter(|_| !crossfade) {
                        old.cancel();
                    }
                    let name = session.tracks.iter().find(|t| t.id == *id).map_or_else(|| format!("track {id}"), |t| t.name.clone());
                    start(lace.clone(), name)
                }
            };
            kept.insert(*id, (key, stem.clone()));
            stems.push(stem);
        }
        for (_, (_, gone)) in self.stems.drain() {
            gone.cancel();
        }
        self.stems = kept;

        let metronome = if metronome {
            let lace = metronome_session(session).to_lace_with_metronome().map_err(|e| e.to_string())?;
            let key = format!("{}\n{lace}", plan.song_frames);
            match self.metronome.take() {
                Some((old_key, stem)) if old_key == key => {
                    self.metronome = Some((key, stem.clone()));
                    Some(stem)
                }
                _ => {
                    let stem = start(lace, "metronome".into());
                    self.metronome = Some((key, stem.clone()));
                    Some(stem)
                }
            }
        } else {
            None
        };

        self.mix_shape = Some(shape);
        self.racks = racks;
        let strip_ids: Vec<u32> = plan.inputs.iter().map(|(id, _)| *id).collect();
        let same_strips = strip_ids == self.strip_ids;
        self.strip_ids = strip_ids;
        self.strip_cues = plan.cues.clone();
        self.gain = Arc::new(
            LiveGain::new(
                EffectMap::of(session),
                &self.mix_meters,
                plan.stems.iter().map(|(id, _)| *id).zip(stems.iter().cloned()).collect(),
            )
            .with_values(session, &self.mix_values),
        );
        Ok(Load {
            mixer,
            mixer_number: self.mixer_number,
            stems,
            metronome,
            strips: plan.strip_params(&plan.view),
            master: plan.view.master(),
            effects: glides.unwrap_or_default(),
            hand_over,
            same_strips,
            crossfade,
            ids: plan.stems.iter().map(|(id, _)| *id).collect(),
            silent: if same_strips { Vec::new() } else { plan.stems.iter().map(|_| Stem::silent()).collect() },
            strip_room: Vec::with_capacity(plan.stems.len()),
            block_room: vec![vec![0.0; self.block_frames * 2]; plan.stems.len()],
            peak_room: vec![[0.0; 2]; plan.stems.len()],
        })
    }

    /// Apply the mixer settings of `view` to the song last prepared. A fader,
    /// pan, mute or solo is in the strips. An effect value the running
    /// processor can take glides. Any other effect edit (a value that
    /// needs a new processor, an effect switched on or off, added or
    /// removed) brings a new mixer, which takes over the state of the
    /// playing one and fades in over it.
    pub fn set_mix(&mut self, view: &crate::mixdown::MixView, base: &std::path::Path, spawn: Spawn, report: Report) -> Result<MixUpdate, String> {
        let (strips, master) = self.mix_params(view);
        let mut update = MixUpdate { strips, master, mixer_number: self.mixer_number, glides: Vec::new(), load: None };
        let Some(edited) = self.with_effects_of(view) else { return Ok(update) };
        let racks = EffectRacks::of(&edited);
        let shape = crate::mixdown::mix_shape(&edited)?;
        if self.mix_shape.as_deref() == Some(shape.as_str()) {
            if let Some(glides) = self.racks.changes_to(&racks) {
                self.racks = racks;
                update.glides = glides;
                return Ok(update);
            }
        }
        let metronome = self.song.as_ref().is_some_and(|(_, m)| *m);
        let mut load = self.prepare(&edited, metronome, base, true, spawn, report)?;
        // The song last prepared has the faders of its own time. The new
        // mixer plays the faders of `view`.
        (load.strips, load.master) = self.mix_params(view);
        update.mixer_number = load.mixer_number;
        update.load = Some(load);
        Ok(update)
    }

    /// The song last prepared with the effect chains of `view`. `None`
    /// when there is no such song, or `view` carries no effects or the
    /// effects the mixer plays.
    fn with_effects_of(&self, view: &crate::mixdown::MixView) -> Option<crate::session::Session> {
        let racks = view.effects.as_ref()?;
        let (song, _) = self.song.as_ref()?;
        let same_bus = |rack: &crate::mixdown::BusRack| self.racks.buses.iter().find(|b| b.name == rack.name).is_none_or(|b| b == rack);
        // A group track has no rack in the mixer. Its effects are in the stems
        // of its tracks, so it compares with the song.
        let same_track = |rack: &crate::mixdown::TrackRack| match self.racks.tracks.iter().find(|t| t.id == rack.id) {
            Some(playing) => playing == rack,
            None => song.tracks.iter().find(|t| t.id == rack.id).is_none_or(|t| song.track_effects(t) == rack.effects.as_slice() && t.fx_bypass == rack.bypass),
        };
        let same = self.racks.master == racks.master
            && self.racks.master_bypass == racks.master_bypass
            && racks.buses.iter().all(same_bus)
            && racks.tracks.iter().all(same_track);
        if same {
            return None;
        }
        let mut edited = song.clone();
        if edited.master_effects != racks.master || edited.master_fx_bypass != racks.master_bypass {
            edited.master_effects = racks.master.clone();
            edited.master_fx_bypass = racks.master_bypass;
        }
        for rack in &racks.buses {
            if let Some(bus) = edited.buses.iter_mut().find(|b| b.name == rack.name) {
                if bus.effects != rack.effects {
                    bus.effects = rack.effects.clone();
                    bus.modified = true;
                }
            }
        }
        for rack in &racks.tracks {
            let Some(index) = edited.tracks.iter().position(|t| t.id == rack.id) else { continue };
            if edited.track_effects(&edited.tracks[index]) != rack.effects.as_slice() {
                edited.tracks[index].effects = rack.effects.clone();
                edited.tracks[index].effect_chain_id = None;
            }
            edited.tracks[index].fx_bypass = rack.bypass;
        }
        Some(edited)
    }

    /// Strip and master settings for the loaded song, in strip order.
    pub fn mix_params(&self, view: &crate::mixdown::MixView) -> (Vec<StripParams>, MasterParams) {
        (crate::mixdown::strip_params(&self.strip_ids, &self.strip_cues, view), view.master())
    }

    /// Track id of each strip, in strip order.
    pub fn strip_ids(&self) -> &[u32] {
        &self.strip_ids
    }

    /// The number of the mixer last prepared, and the session's bus id of
    /// each of its buses, in the order of [`LivePlayer::bus_peaks`].
    pub fn bus_ids(&self) -> (u64, &[Option<u32>]) {
        (self.mixer_number, &self.bus_ids)
    }

    /// Where the gain-reduction readings of the song last prepared come from.
    pub fn gain(&self) -> Arc<LiveGain> {
        self.gain.clone()
    }

    /// Memory held by every cached stem.
    #[cfg(test)]
    pub fn memory_bytes(&self) -> u64 {
        self.stems.values().map(|(_, s)| s.memory_bytes()).sum::<u64>()
            + self.metronome.as_ref().map_or(0, |(_, s)| s.memory_bytes())
    }
}

/// Where an effect's meter sits on the page: its owner's kind and id, the
/// index in that owner's `effects`, and the band of a multiband compressor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum GainPlace {
    Master,
    Bus,
    Track,
}

/// One meter's reading in a `transport://gain-reduction` event.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct GainReductionEntry {
    pub place: GainPlace,
    /// The track id for a track, the bus id for a bus, `None` for the master.
    pub id: Option<u32>,
    /// The index in the owner's `effects`, switched-off effects included.
    pub effect: usize,
    /// The band of a multiband compressor, from 0 (the lowest).
    pub band: Option<usize>,
    /// The largest reduction since the previous reading, in dB.
    pub db: f32,
}

type GainKey = (GainPlace, Option<u32>, usize, Option<usize>);

/// The page's key for a meter, or `None` for one the page has no row for.
/// A multiband compressor has one entry per band, so its whole meter is left
/// out.
fn gain_key(map: &EffectMap, source: GainSource, place: &ChainPlace, position: usize, band: Option<usize>, effect: &str) -> Option<GainKey> {
    if effect == "MultibandCompressor" && band.is_none() {
        return None;
    }
    let owner = map.owner(source, place)?;
    let index = map.effect_index(&owner, position)?;
    Some(match owner {
        ChainOwner::Master => (GainPlace::Master, None, index, band),
        ChainOwner::Bus { id, .. } => (GainPlace::Bus, Some(id?), index, band),
        ChainOwner::Track(id) => (GainPlace::Track, Some(id), index, band),
    })
}

/// Where the gain-reduction readings of one prepared song come from: the
/// mixer's meters, read live, and each strip's stem, which records its
/// meters as it renders.
#[derive(Default)]
pub struct LiveGain {
    map: EffectMap,
    mixer: Vec<(GainKey, GainReductionMeter)>,
    /// The values modulators move, by the page's key and the value's index.
    values: Vec<((GainPlace, Option<u32>, usize), usize, lovelace::audio::effect_mod::ValueMeter)>,
    /// `(track id, stem)` per strip.
    stems: Vec<(u32, Arc<Stem>)>,
}

impl LiveGain {
    pub fn new(map: EffectMap, mix_meters: &[PlacedMeter], stems: Vec<(u32, Arc<Stem>)>) -> Self {
        let mixer = mix_meters
            .iter()
            .filter_map(|m| Some((gain_key(&map, GainSource::Mix, &m.place, m.position, m.band, m.effect)?, m.meter.clone())))
            .collect();
        Self { map, mixer, stems, values: Vec::new() }
    }

    /// Add the meters of the values modulators move in the mixer. Each finds
    /// its effect in `session` and its stored number by the engine's name
    /// for it.
    pub fn with_values(mut self, session: &crate::session::Session, values: &[lovelace::audio::meter::PlacedValue]) -> Self {
        for value in values {
            let Some(owner) = self.map.owner(GainSource::Mix, &value.place) else { continue };
            let Some(index) = self.map.effect_index(&owner, value.position) else { continue };
            let (place, id, effects) = match &owner {
                ChainOwner::Master => (GainPlace::Master, None, &session.master_effects[..]),
                ChainOwner::Bus { id: Some(id), .. } => {
                    let Some(bus) = session.buses.iter().find(|b| b.id == *id) else { continue };
                    (GainPlace::Bus, Some(*id), &bus.effects[..])
                }
                ChainOwner::Bus { id: None, .. } => continue,
                ChainOwner::Track(id) => {
                    let Some(track) = session.tracks.iter().find(|t| t.id == *id) else { continue };
                    (GainPlace::Track, Some(*id), session.track_effects(track))
                }
            };
            let Some(effect) = effects.get(index) else { continue };
            let Some(param) = crate::modulators::param_index(&effect.kind, &value.param) else { continue };
            self.values.push(((place, id, index), param, value.meter.clone()));
        }
        self
    }

    /// The value each modulated value plays at now. An effect that plays in
    /// several chains (one per section) reads from the first.
    pub fn values(&self) -> Vec<ModulationEntry> {
        let mut seen = std::collections::BTreeMap::new();
        for ((place, id, effect), param, meter) in &self.values {
            seen.entry((*place, *id, *effect, *param)).or_insert_with(|| meter.get());
        }
        seen.into_iter().map(|((place, id, effect, param), value)| ModulationEntry { place, id, effect, param, value }).collect()
    }
}

/// One value in a `transport://modulation` event: what a modulated value of
/// an effect plays at now, in the value's own unit.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct ModulationEntry {
    pub place: GainPlace,
    /// The track id for a track, the bus id for a bus, `None` for the master.
    pub id: Option<u32>,
    /// The index in the owner's `effects`, switched-off effects included.
    pub effect: usize,
    /// The index in the effect's `params`.
    pub param: usize,
    pub value: f32,
}

/// Reads a [`LiveGain`] once per event, on the thread that sends the events.
#[derive(Default)]
pub struct GainReader {
    /// The song read last, and the playhead then.
    last: Option<(Arc<LiveGain>, u64)>,
}

impl GainReader {
    /// The playhead moves at most this far between two readings while it
    /// plays on. A larger step, or a step back, is a seek or a loop.
    const MAX_STEP_FRAMES: u64 = crate::audio::SAMPLE_RATE as u64;

    /// Every meter's largest reduction since the previous reading, with the
    /// listener at `frame`. After a seek, a loop or a new song, the stems are
    /// read over the `lookback` frames before `frame`. Entries come sorted by
    /// place, id, effect and band, and the meters of one effect that plays in
    /// several chains (one per section) merge into one entry.
    pub fn read(&mut self, gain: &Arc<LiveGain>, frame: u64, lookback: u64) -> Vec<GainReductionEntry> {
        let from = match &self.last {
            Some((last, at)) if Arc::ptr_eq(last, gain) && *at <= frame && frame - at <= Self::MAX_STEP_FRAMES => *at,
            _ => frame.saturating_sub(lookback),
        };
        self.last = Some((gain.clone(), frame));
        let mut found: std::collections::BTreeMap<GainKey, f32> = std::collections::BTreeMap::new();
        for (key, meter) in &gain.mixer {
            let db = meter.take_held_peak();
            let slot = found.entry(*key).or_default();
            *slot = slot.max(db);
        }
        for (track, stem) in &gain.stems {
            let Some(recorded) = stem.gain.get() else { continue };
            for (index, m) in recorded.meters.iter().enumerate() {
                let Some(key) = gain_key(&gain.map, GainSource::Track(*track), &m.place, m.position, m.band, m.effect) else { continue };
                let db = stem.gain_peak(index, from, frame).unwrap_or(0.0);
                let slot = found.entry(key).or_default();
                *slot = slot.max(db);
            }
        }
        found
            .into_iter()
            .map(|((place, id, effect, band), db)| GainReductionEntry { place, id, effect, band, db })
            .collect()
    }
}

/// A session that plays only the metronome, as long as the song.
fn metronome_session(session: &crate::session::Session) -> crate::session::Session {
    let bars = session
        .tracks
        .iter()
        .flat_map(|t| t.clips.iter())
        .map(|c| (c.start_bars + c.length_bars).ceil())
        .fold(1.0f64, f64::max);
    let mut metro = crate::project::blank_session();
    metro.bpm = session.bpm;
    metro.time_signature = session.time_signature;
    metro.tempo_changes = session.tempo_changes.clone();
    metro.metronome_volume = session.metronome_volume;
    let mut placeholder: crate::session::Track = serde_json::from_value(serde_json::json!({
        "id": 0, "name": "length", "instrument": "sine(@pitch)", "muted": true,
        "clips": [{ "id": 0, "start_bars": 0.0, "length_bars": bars, "notes": [], "loop_clip": false }],
    }))
    .expect("metronome placeholder track");
    placeholder.muted = true;
    metro.tracks = vec![placeholder];
    metro
}

#[cfg(test)]
pub(crate) mod drag_bench;

#[cfg(test)]
mod swap_bench;

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    use crate::mixdown::tests::{session, track};
    use crate::session::Session;

    /// [`loaded`], for the drag bench.
    pub(crate) fn loaded_song(session: &Session) -> (LivePlayer, SongCache) {
        loaded(session)
    }

    /// [`play`], for the drag bench.
    pub(crate) fn play_frames(player: &mut LivePlayer, frames: usize, total: usize) -> Vec<f32> {
        play(player, frames, total)
    }

    /// Prepare `session` with every stem rendered before playback starts.
    fn loaded(session: &Session) -> (LivePlayer, SongCache) {
        let mut cache = SongCache::default();
        let mut player = LivePlayer::new();
        let load = cache
            .prepare(session, false, &std::env::temp_dir(), false, &mut |job| job(), Arc::new(|e| panic!("{e}")))
            .expect("prepare");
        player.load(load, &mut drop);
        (player, cache)
    }

    /// Play like the audio callback: `frames`-frame device buffers.
    fn play(player: &mut LivePlayer, frames: usize, total: usize) -> Vec<f32> {
        let mut out = Vec::new();
        let mut buf = vec![0.0; frames * 2];
        while out.len() < total * 2 {
            let r = player.render(&mut buf, None, &mut drop);
            assert!(!r.underrun, "fully rendered stems never underrun");
            out.extend_from_slice(&buf);
            if r.ended {
                break;
            }
        }
        out.truncate(total * 2);
        out
    }

    fn held_note() -> serde_json::Value {
        serde_json::json!([{ "pitch": 57, "start_beats": 0.0, "length_beats": 4.0, "velocity": 0.8 }])
    }

    fn effects(json: serde_json::Value) -> Vec<crate::session::EffectSpec> {
        serde_json::from_value(json).expect("test effects")
    }

    /// A loud saw that a compressor works on, behind a switched-off filter,
    /// and that feeds a bus with a compressor. A quiet sine whose compressor
    /// never reaches its threshold. A limiter on the master.
    fn dynamics_song() -> Session {
        let mut s = session(vec![
            track(1, "saw(@pitch)", held_note()),
            track(2, "sine(@pitch)", serde_json::json!([{ "pitch": 69, "start_beats": 0.0, "length_beats": 4.0, "velocity": 0.05 }])),
        ]);
        s.tracks[0].effects = effects(serde_json::json!([
            { "kind": "lpf", "params": [800.0, 0.2], "enabled": false },
            { "kind": "compress", "params": [-30.0, 4.0, 0.005, 0.1] }
        ]));
        s.tracks[1].effects = effects(serde_json::json!([{ "kind": "compress", "params": [-6.0, 4.0, 0.005, 0.1] }]));
        s.buses = serde_json::from_value(serde_json::json!([
            { "id": 7, "name": "glue", "inputs": [1], "effects": [{ "kind": "compress", "params": [-30.0, 2.0, 0.005, 0.1] }] }
        ]))
        .unwrap();
        s.master_effects = effects(serde_json::json!([{ "kind": "limit", "params": [-20.0, 0.05] }]));
        s.imports = crate::plugins::resolve_imports(&s, &crate::plugins::plugins_dir());
        s
    }

    /// [`loaded`] with the app's plugins, and where the song's readings come from.
    fn loaded_with_gain(session: &Session) -> (LivePlayer, Arc<LiveGain>) {
        let mut cache = SongCache::default();
        let mut player = LivePlayer::new();
        let load = cache
            .prepare(session, false, &crate::plugins::plugins_dir(), false, &mut |job| job(), Arc::new(|e| panic!("{e}")))
            .expect("prepare");
        player.load(load, &mut drop);
        (player, cache.gain())
    }

    fn entry(entries: &[GainReductionEntry], place: GainPlace, id: Option<u32>, effect: usize) -> GainReductionEntry {
        *entries
            .iter()
            .find(|e| e.place == place && e.id == id && e.effect == effect && e.band.is_none())
            .unwrap_or_else(|| panic!("no reading for {place:?} {id:?} effect {effect}: {entries:?}"))
    }

    #[test]
    fn playback_reads_every_dynamics_effect_where_the_page_shows_it() {
        let s = dynamics_song();
        let (mut player, gain) = loaded_with_gain(&s);
        let mut reader = GainReader::default();
        play(&mut player, 512, 22_050);
        let entries = reader.read(&gain, player.position(), 4_410);

        assert!(entry(&entries, GainPlace::Master, None, 0).db > 3.0, "the master limiter works: {entries:?}");
        assert!(entry(&entries, GainPlace::Bus, Some(7), 0).db > 1.0, "the bus compressor works: {entries:?}");
        assert!(entry(&entries, GainPlace::Track, Some(1), 1).db > 3.0, "the saw's compressor works, after the switched-off filter: {entries:?}");
        assert_eq!(entry(&entries, GainPlace::Track, Some(2), 0).db, 0.0, "the quiet sine stays under its compressor's threshold");
        assert_eq!(entries.len(), 4, "one entry per dynamics effect: {entries:?}");

        let next = reader.read(&gain, player.position(), 4_410);
        assert_eq!(next.len(), 4, "a reading with no new audio still has every meter: {next:?}");
        assert_eq!(entry(&next, GainPlace::Master, None, 0).db, 0.0, "nothing ran since the last reading");
    }

    #[test]
    fn the_live_reading_of_a_clipper_reaches_the_largest_cut_of_a_sample() {
        let hits: Vec<serde_json::Value> = (0..8)
            .map(|b| serde_json::json!({ "pitch": 36, "start_beats": b as f64, "length_beats": 0.5, "velocity": 0.95 }))
            .collect();
        let mut s = session(vec![track(1, "kick(0.5)", serde_json::Value::Array(hits))]);
        s.tracks[0].name = "Kick".into();
        s.tracks[0].clips[0].length_bars = 2.0;
        s.tracks[0].effects = effects(serde_json::json!([{ "kind": "clip", "params": [-16.0, 0.3] }]));
        s.imports = crate::plugins::resolve_imports(&s, &crate::plugins::plugins_dir());
        let report = crate::analysis::analyze(&s, &crate::plugins::plugins_dir(), &Default::default()).unwrap();
        let largest = report.gain_reduction.iter().find(|g| g.name == "Kick: clipper").expect("the clipper is read").max_db;
        assert!(largest > 2.0, "the clipper cuts the hits: {largest:.2} dB");

        let (mut player, gain) = loaded_with_gain(&s);
        let mut reader = GainReader::default();
        let mut live = 0.0f32;
        let tick = 1_470;
        for _ in 0..(crate::mixdown::song_frames(&s) as usize / tick) {
            play(&mut player, tick, tick);
            live = live.max(entry(&reader.read(&gain, player.position(), tick as u64), GainPlace::Track, Some(1), 0).db);
        }
        assert!((live as f64 - largest).abs() < 0.05, "live {live:.2} dB, the report {largest:.2} dB");
    }

    #[test]
    fn after_a_seek_the_readings_are_those_of_the_new_position() {
        // The saw plays in the first bar only.
        let mut s = dynamics_song();
        s.tracks[0].clips[0].length_bars = 2.0;
        let (mut player, gain) = loaded_with_gain(&s);
        let mut reader = GainReader::default();
        let bar = (crate::audio::SAMPLE_RATE as f64 * 4.0 * 60.0 / s.bpm) as u64;
        player.seek(bar + bar / 2);
        play(&mut player, 512, 4_410);
        let silent = reader.read(&gain, player.position(), 4_410);
        // The compressor's release decays toward 0 and is still a little above it.
        assert!(entry(&silent, GainPlace::Track, Some(1), 1).db < 0.05, "the second bar is silent: {silent:?}");

        player.seek(bar / 2);
        play(&mut player, 512, 4_410);
        let loud = reader.read(&gain, player.position(), 4_410);
        assert!(entry(&loud, GainPlace::Track, Some(1), 1).db > 3.0, "the first bar plays the saw: {loud:?}");
    }

    #[test]
    fn a_fader_move_while_playing_is_heard_within_one_block_and_one_ramp() {
        let s = session(vec![track(1, "sine(@pitch)", held_note())]);
        let (mut player, cache) = loaded(&s);
        let before = play(&mut player, 300, 10_000);
        assert!(before.iter().any(|x| x.abs() > 0.05), "the note plays");

        let mut quiet = s.clone();
        quiet.tracks[0].volume = 0.0;
        let (strips, master) = cache.mix_params(&crate::mixdown::MixView::of(&quiet));
        player.set_mix(&mut MixSettings { strips, master });
        let after = play(&mut player, 300, 20_000);

        // Audio already mixed into the FIFO (under one block) still has the
        // old gain, then the ramp runs.
        let settle = 256 + lovelace::audio::mixer::RAMP_FRAMES;
        let tail = &after[settle * 2..];
        let peak = tail.iter().fold(0.0f32, |m, x| m.max(x.abs()));
        assert_eq!(peak, 0.0, "the fader at 0 silences the track {settle} frames after the move");
        let max_step = after.chunks_exact(2).map(|f| f[0]).collect::<Vec<_>>().windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0f32, f32::max);
        assert!(max_step < 0.1, "the change must not click, largest step {max_step}");
    }

    #[test]
    fn a_mixer_only_edit_reuses_every_stem_and_the_mixer() {
        let s = session(vec![track(1, "sine(@pitch)", held_note()), track(2, "saw(@pitch)", held_note())]);
        let mut cache = SongCache::default();
        let spawned = std::cell::Cell::new(0);
        let mut count = |job: Box<dyn FnOnce() + Send>| {
            spawned.set(spawned.get() + 1);
            job();
        };
        let first = cache.prepare(&s, false, &std::env::temp_dir(), false, &mut count, Arc::new(|_| {})).unwrap();
        assert!(first.mixer.is_some());
        let mut edited = s.clone();
        edited.tracks[0].volume = 0.3;
        edited.tracks[1].pan = -0.5;
        edited.tracks[1].muted = true;
        edited.master_volume = 0.7;
        let second = cache.prepare(&edited, false, &std::env::temp_dir(), false, &mut count, Arc::new(|_| {})).unwrap();
        assert!(second.mixer.is_none(), "an unchanged mix program keeps the running mixer");
        assert!(first.stems.iter().zip(&second.stems).all(|(a, b)| Arc::ptr_eq(a, b)), "no stem re-renders");
        assert_eq!(spawned.get(), 2, "only the first prepare renders");

        edited.tracks[1].instrument = "square(@pitch)".into();
        let third = cache.prepare(&edited, false, &std::env::temp_dir(), false, &mut count, Arc::new(|_| {})).unwrap();
        assert!(Arc::ptr_eq(&second.stems[0], &third.stems[0]), "the untouched track keeps its stem");
        assert!(!Arc::ptr_eq(&second.stems[1], &third.stems[1]), "the edited track re-renders");
        assert_eq!(spawned.get(), 3);
    }

    /// Track 1 plays one note in the first half of bar 1 and sends to the
    /// bus `aux` (id 5). Track 2 holds a note for two bars and feeds no bus.
    fn send_song() -> Session {
        let mut sender = track(1, "sine(@pitch) -> adsr(0.005, 0.05, 1.0, 0.02)", crate::mixdown::tests::one_note(0.8));
        sender.clips[0].length_bars = 2.0;
        sender.sends = serde_json::from_value(serde_json::json!([{ "bus": "aux" }])).unwrap();
        let mut other = track(2, "saw(@pitch)", serde_json::json!([{ "pitch": 45, "start_beats": 0.0, "length_beats": 8.0, "velocity": 0.5 }]));
        other.clips[0].length_bars = 2.0;
        let mut s = session(vec![sender, other]);
        s.buses = serde_json::from_value(serde_json::json!([{ "id": 5, "name": "aux", "inputs": [] }])).unwrap();
        s
    }

    /// The loudest reading of bus `bus_id` while `frames` frames play.
    fn loudest_bus(player: &mut LivePlayer, cache: &SongCache, bus_id: u32, frames: usize) -> f32 {
        let (number, ids) = cache.bus_ids();
        let index = ids.iter().position(|id| *id == Some(bus_id)).expect("the bus has a reading");
        let mut loudest = 0.0f32;
        for _ in 0..frames / 256 {
            play(player, 256, 256);
            let (playing, peaks) = player.bus_peaks();
            assert_eq!(playing, number, "the player plays the mixer the cache prepared");
            loudest = loudest.max(peaks[index][0]).max(peaks[index][1]);
        }
        loudest
    }

    #[test]
    fn a_bus_reads_the_track_that_sends_to_it_only_while_that_track_plays() {
        let s = send_song();
        let (mut player, cache) = loaded(&s);
        let bar = (crate::audio::SAMPLE_RATE as f64 * 4.0 * 60.0 / s.bpm) as usize;
        let playing = loudest_bus(&mut player, &cache, 5, bar / 4);
        assert!(playing > 0.1, "the note sent to the bus reads on it: {playing}");

        player.seek(bar as u64 + bar as u64 / 2);
        let silent = loudest_bus(&mut player, &cache, 5, bar / 4);
        assert_eq!(silent, 0.0, "the bus reads 0 while track 2 plays and track 1 does not");
    }

    #[test]
    fn a_bus_fader_move_changes_its_reading() {
        let s = send_song();
        let (mut player, mut cache) = loaded(&s);
        let bar = (crate::audio::SAMPLE_RATE as f64 * 4.0 * 60.0 / s.bpm) as usize;
        let unity = loudest_bus(&mut player, &cache, 5, bar / 4);

        let mut quieter = s.clone();
        quieter.master_mix = vec![crate::session::MasterMixEntry { bus: "aux".into(), gain_db: -12.0 }];
        let load = cache
            .prepare(&quieter, false, &std::env::temp_dir(), false, &mut |job| job(), Arc::new(|e| panic!("{e}")))
            .expect("prepare");
        player.load(load, &mut drop);
        player.seek(0);
        let lowered = loudest_bus(&mut player, &cache, 5, bar / 4);
        let ratio = lowered / unity;
        assert!((ratio - 0.251).abs() < 0.01, "-12 dB on the bus fader is a quarter of the reading: {lowered} / {unity}");
    }

    /// Buses, a send, a duck and master FX: everything after the faders.
    fn routed_fixture() -> Session {
        let kick = serde_json::json!([
            { "pitch": 36, "start_beats": 0.0, "length_beats": 0.25, "velocity": 0.9 },
            { "pitch": 36, "start_beats": 1.0, "length_beats": 0.25, "velocity": 0.9 },
            { "pitch": 36, "start_beats": 2.0, "length_beats": 0.25, "velocity": 0.9 },
            { "pitch": 36, "start_beats": 3.0, "length_beats": 0.25, "velocity": 0.9 }
        ]);
        let mut s = session(vec![
            track(1, "sine(@pitch) -> adsr(0.001, 0.1, 0.0, 0.05)", kick),
            track(2, "saw(@pitch) -> lpf(900, 0.3)", held_note()),
            track(3, "triangle(@pitch)", serde_json::json!([{ "pitch": 69, "start_beats": 0.5, "length_beats": 2.0, "velocity": 0.6 }])),
        ]);
        s.tracks[0].volume = 1.4;
        s.tracks[1].volume = 0.6;
        s.tracks[1].pan = 0.4;
        s.tracks[2].pan = -0.7;
        s.tracks[2].effects = serde_json::from_value(serde_json::json!([{ "kind": "lpf", "params": [2000.0, 0.2] }])).unwrap();
        s.buses = serde_json::from_value(serde_json::json!([
            { "id": 1, "name": "kick_bus", "inputs": [1] },
            { "id": 2, "name": "bass_bus", "inputs": [2], "effects": [{ "kind": "lpf", "params": [1500.0, 0.1] }] },
            { "id": 3, "name": "verb", "inputs": [], "effects": [{ "kind": "reverb", "params": [0.6, 0.5, 0.5] }] }
        ]))
        .unwrap();
        s.tracks[2].sends = serde_json::from_value(serde_json::json!([{ "bus": "verb" }])).unwrap();
        s.ducks = serde_json::from_value(serde_json::json!([
            { "trigger": "kick_bus", "target": "bass_bus", "amount_db": -12.0, "attack_ms": 5.0, "release_ms": 120.0 }
        ]))
        .unwrap();
        s.master_effects = serde_json::from_value(serde_json::json!([{ "kind": "compressor", "params": [-12.0, 3.0] }])).unwrap();
        s.master_volume = 0.9;
        s
    }

    #[test]
    fn playback_matches_the_bounce_with_buses_sends_a_duck_and_master_fx() {
        let s = routed_fixture();
        let bounce = crate::mixdown::render_mix(&s, &std::env::temp_dir(), None).expect("bounce");
        assert!(bounce.iter().any(|x| x.abs() > 0.05), "the fixture is audible");
        let (mut player, _) = loaded(&s);
        // Playback ends with the song. The bounce goes on while its tail fades.
        let song_frames = crate::mixdown::song_frames(&s) as usize;
        assert!(bounce.len() >= song_frames * 2, "the bounce covers the whole song");
        // An odd device buffer, so blocks and callbacks never line up.
        let live = play(&mut player, 333, song_frames);
        assert_eq!(live.len(), song_frames * 2);
        let max_err = live.iter().zip(&bounce).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
        assert_eq!(max_err, 0.0, "playback must equal the bounce sample for sample");
    }

    #[test]
    fn playback_matches_the_bounce_with_a_duck_on_one_pad_of_a_kit() {
        let s = crate::pad_duck::tests::kit_duck_song(Some(36));
        let bounce = crate::mixdown::render_mix(&s, &std::env::temp_dir(), None).expect("bounce");
        let (mut player, _) = loaded(&s);
        let song_frames = crate::mixdown::song_frames(&s) as usize;
        let live = play(&mut player, 333, song_frames);
        let max_err = live.iter().zip(&bounce).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
        assert_eq!(max_err, 0.0, "playback must equal the bounce sample for sample");
        // A muted kit track mutes its pad's cue in playback too.
        let mut muted = s.clone();
        muted.tracks[0].muted = true;
        let (mut player, cache) = loaded(&muted);
        let view = crate::mixdown::MixView::of(&muted);
        let (strips, _) = cache.mix_params(&view);
        assert_eq!(strips.len(), 3, "the kit, the tone and the cue have a strip each");
        assert!(strips[0].mute && strips[2].mute, "the cue follows the kit track's mute");
        let bounce = crate::mixdown::render_mix(&muted, &std::env::temp_dir(), None).expect("bounce");
        let live = play(&mut player, 333, song_frames);
        let max_err = live.iter().zip(&bounce).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
        assert_eq!(max_err, 0.0, "muted, playback must equal the bounce sample for sample");
    }

    #[test]
    fn a_kit_with_an_effect_and_a_duck_on_one_pad_plays_like_the_bounce() {
        let mut s = crate::pad_duck::tests::kit_duck_song(Some(36));
        s.tracks[0].effects = vec![crate::session::EffectSpec { kind: "lpf".into(), params: vec![1800.0, 0.3], ..Default::default() }];
        s.tracks[1].effects = vec![crate::session::EffectSpec { kind: "drive".into(), params: vec![0.5, 1.0], ..Default::default() }];
        let in_mix = crate::mixdown::effects_in_mix(&s);
        assert!(in_mix.contains(&s.tracks[0].id), "the kit track's effect runs in the mixer");
        assert!(in_mix.contains(&s.tracks[1].id), "the effect of the track the duck lowers runs in the mixer");
        let bounce = crate::mixdown::render_mix(&s, &std::env::temp_dir(), None).expect("bounce");
        let (mut player, _) = loaded(&s);
        let song_frames = crate::mixdown::song_frames(&s) as usize;
        let live = play(&mut player, 333, song_frames);
        let max_err = live.iter().zip(&bounce).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
        assert_eq!(max_err, 0.0, "playback must equal the bounce sample for sample");
    }

    /// Play `s` through the live path and compare it with its bounce, sample
    /// for sample, over the whole song.
    fn assert_playback_equals_the_bounce(s: &Session) {
        let bounce = crate::mixdown::render_mix(s, &std::env::temp_dir(), None).expect("bounce");
        assert!(bounce.iter().any(|x| x.abs() > 0.05), "the song is audible");
        let (mut player, _) = loaded(s);
        let song_frames = crate::mixdown::song_frames(s) as usize;
        let live = play(&mut player, 333, song_frames);
        let max_err = live.iter().zip(&bounce).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
        assert_eq!(max_err, 0.0, "playback must equal the bounce sample for sample");
    }

    fn nonlinear_effects() -> Vec<crate::session::EffectSpec> {
        effects(serde_json::json!([
            { "kind": "compress", "params": [-24.0, 4.0, 0.005, 0.1] },
            { "kind": "drive", "params": [0.5, 1.0] },
            { "kind": "reverb", "params": [0.5, 0.4, 0.3] }
        ]))
    }

    #[test]
    fn playback_matches_the_bounce_with_effects_on_both_ends_of_a_duck() {
        let mut s = crate::live::drag_bench::ducked_song();
        s.tracks[0].clips[0].length_bars = 2.0;
        s.tracks[1].clips[0].length_bars = 2.0;
        s.tracks[1].clips[0].notes[0].length_beats = 8.0;
        s.tracks[0].effects.extend(nonlinear_effects());
        s.tracks[1].effects.extend(nonlinear_effects());
        s.tracks[1].volume = 0.6;
        let in_mix = crate::mixdown::effects_in_mix(&s);
        assert!(in_mix.contains(&1) && in_mix.contains(&2), "both ends of the duck run their effects in the mixer: {in_mix:?}");
        assert_playback_equals_the_bounce(&s);
    }

    #[test]
    fn playback_matches_the_bounce_with_effects_on_a_chord_track() {
        let mut s = crate::live::drag_bench::chord_song();
        s.tracks[0].clips[0].length_bars = 2.0;
        for n in &mut s.tracks[0].clips[0].notes {
            n.length_beats = 8.0;
        }
        s.tracks[0].effects.extend(nonlinear_effects());
        assert!(crate::mixdown::effects_in_mix(&s).contains(&1), "the chord track runs its effects in the mixer");
        assert_playback_equals_the_bounce(&s);
    }

    /// A chord track plays three voices at once. Its exported stem runs the
    /// track's compressor and drive once, on the sum of the voices, as the
    /// bounce and playback do.
    #[test]
    fn the_stem_of_a_chord_track_runs_its_effects_on_the_sum_as_the_bounce_does() {
        let mut s = crate::live::drag_bench::chord_song();
        s.tracks[0].clips[0].length_bars = 2.0;
        s.tracks[0].effects = nonlinear_effects()[..2].to_vec();
        let rendered = crate::analysis::render(&s, &crate::plugins::plugins_dir(), true).expect("render");
        let stem = &rendered.stems[0].audio;
        let peak = rendered.mix.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        let largest = stem.iter().zip(&rendered.mix).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
        assert!(peak > 0.05, "the chord is audible");
        assert!(largest < peak * 1e-4, "the stem departs from the bounce by {largest}, which peaks at {peak}");
    }

    #[test]
    fn playback_matches_the_bounce_with_a_loop_that_follows_the_tempo() {
        let (dir, file) = crate::song_text::round_trip::loop_file("live_follow");
        let mut s = crate::song_text::round_trip::following_loop_song(&file);
        s.tracks[0].effects = effects(serde_json::json!([{ "kind": "lpf", "params": [2000.0, 0.3] }]));
        assert_playback_equals_the_bounce(&s);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn playback_matches_the_bounce_with_effects_in_a_song_with_a_tempo_change() {
        let mut s = crate::live::drag_bench::tempo_song();
        s.tracks[0].clips[0].length_bars = 3.0;
        s.tracks[0].clips[0].notes[0].length_beats = 12.0;
        s.tracks[0].effects.extend(nonlinear_effects());
        s.tracks[0].effects.push(effects(serde_json::json!([{ "kind": "delay", "params": [0.25, 0.3, 0.3, 0.5] }])).remove(0));
        s.tracks[0].effects[0].param_automation.insert(0, vec![
            crate::session::AutoPoint { beat: 2.0, value: 500.0, curve: Default::default() },
            crate::session::AutoPoint { beat: 8.0, value: 4000.0, curve: Default::default() },
        ]);
        assert!(crate::mixdown::effects_in_mix(&s).contains(&1), "the track runs its effects in the mixer");
        assert_playback_equals_the_bounce(&s);
    }

    /// An effect is switched off while the song plays, and Stop comes while
    /// the new mixer still fades in. The next Play from the start sounds
    /// like the bounce of the edited song, with nothing of the old mixer.
    #[test]
    fn play_after_a_stop_during_a_mixer_fade_equals_the_bounce() {
        let song = crate::live::drag_bench::plucked_saw(effects(serde_json::json!([
            { "kind": "lpf", "params": [2000.0, 0.2] },
            { "kind": "drive", "params": [0.6, 1.0] }
        ])));
        let mut edited = song.clone();
        edited.tracks[0].effects[1].enabled = false;
        let (mut player, mut cache) = loaded(&song);
        play(&mut player, 512, 44_100);
        let load = cache
            .prepare(&edited, false, &std::env::temp_dir(), true, &mut |job| job(), Arc::new(|e| panic!("{e}")))
            .expect("prepare");
        assert!(load.mixer.is_some(), "the edit brings a new mixer");
        player.load(load, &mut drop);
        play(&mut player, 64, 128);
        player.start_at(0, &mut drop);
        let frames = 22_050;
        let live = play(&mut player, 333, frames);
        let bounce = crate::mixdown::render_mix(&edited, &std::env::temp_dir(), None).expect("bounce");
        let first_off = live.iter().zip(&bounce).position(|(a, b)| a != b).map(|i| i / 2);
        assert_eq!(first_off, None, "playback departs from the bounce at this frame");
    }

    /// An effect is switched off while the song plays, and before the new
    /// mixer has faded in, a second edit brings a third mixer. The output
    /// turns no corner sharper than one fade from the first mixer to the
    /// second turns.
    #[test]
    fn a_second_new_mixer_during_a_fade_comes_in_without_a_click() {
        use crate::live::drag_bench::largest_corner;
        // A held sine turns smoothly, so a step in the output stands out.
        let mut sine = track(1, "sine(@pitch)", serde_json::json!([{ "pitch": 57, "start_beats": 0.0, "length_beats": 16.0, "velocity": 0.8 }]));
        sine.clips[0].length_bars = 4.0;
        sine.effects = effects(serde_json::json!([
            { "kind": "drive", "params": [3.0, 1.0] },
            { "kind": "lpf", "params": [6000.0, 0.2] }
        ]));
        let first = session(vec![sine]);
        let mut second = first.clone();
        second.tracks[0].effects[0].enabled = false;
        let mut third = second.clone();
        third.tracks[0].effects.remove(1);
        // At the end of a whole device buffer.
        let edit_at = 64 * 767;
        let played = |edits: &[&Session]| {
            let (mut player, mut cache) = loaded(&first);
            let mut out = play(&mut player, 64, edit_at);
            for edit in edits {
                let load = cache
                    .prepare(edit, false, &std::env::temp_dir(), true, &mut |job| job(), Arc::new(|e| panic!("{e}")))
                    .expect("prepare");
                assert!(load.mixer.is_some(), "the edit brings a new mixer");
                player.load(load, &mut drop);
                out.extend(play(&mut player, 64, 128));
            }
            out.extend(play(&mut player, 64, 8_192));
            largest_corner(&out, edit_at - 512, edit_at + 4_096)
        };
        let (one_fade, two_fades) = (played(&[&second]), played(&[&second, &third]));
        assert!(two_fades <= one_fade * 1.25, "a corner of {two_fades}, one fade turns at most {one_fade}");
    }

    /// Two edits build two mixers, and the second build reaches the player
    /// first. The older one that comes after it is ignored, so the song
    /// plays the newest edit.
    #[test]
    fn a_mixer_older_than_the_playing_one_is_ignored() {
        let song = crate::live::drag_bench::plucked_saw(effects(serde_json::json!([
            { "kind": "drive", "params": [0.6, 1.0] },
            { "kind": "lpf", "params": [2000.0, 0.2] }
        ])));
        let mut older = song.clone();
        older.tracks[0].effects[0].enabled = false;
        let mut newer = older.clone();
        newer.tracks[0].effects.remove(1);
        let (mut player, mut cache) = loaded(&song);
        let mut prepare = |s: &Session| {
            cache.prepare(s, false, &std::env::temp_dir(), false, &mut |job| job(), Arc::new(|e| panic!("{e}"))).expect("prepare")
        };
        let (first, second) = (prepare(&older), prepare(&newer));
        player.load(second, &mut drop);
        player.load(first, &mut drop);
        player.start_at(0, &mut drop);
        let live = play(&mut player, 333, 22_050);
        let bounce = crate::mixdown::render_mix(&newer, &std::env::temp_dir(), None).expect("bounce");
        let first_off = live.iter().zip(&bounce).position(|(a, b)| a != b).map(|i| i / 2);
        assert_eq!(first_off, None, "playback departs from the bounce of the newest edit at this frame");
    }

    /// While the song plays, track 1's sound changes, and its new stem starts
    /// to render. Before it is done, a second edit changes track 1 again and
    /// adds a track. The first new stem then plays nowhere, and its render
    /// stops.
    #[test]
    fn a_stem_no_strip_plays_after_a_new_layout_stops_rendering() {
        let song = session(vec![track(1, "sine(@pitch)", held_note())]);
        let mut changed = song.clone();
        changed.tracks[0].instrument = "square(@pitch)".into();
        let mut grown = changed.clone();
        grown.tracks[0].instrument = "saw(@pitch)".into();
        grown.tracks.push(track(2, "triangle(@pitch)", held_note()));
        let (mut player, mut cache) = loaded(&song);
        play(&mut player, 512, 4_410);
        // The renders never run, so every new stem stays unfinished.
        let mut held = Vec::new();
        let mut prepare = |s: &Session| {
            cache.prepare(s, false, &std::env::temp_dir(), true, &mut |job| held.push(job), Arc::new(|e| panic!("{e}"))).expect("prepare")
        };
        let first = prepare(&changed);
        let superseded = first.stems[0].clone();
        player.load(first, &mut drop);
        let second = prepare(&grown);
        assert!(!second.same_strips, "a track is added");
        player.load(second, &mut drop);
        play(&mut player, 512, 4_410);
        assert!(superseded.is_cancelled(), "the stem of the first edit stops rendering");
    }

    /// A held saw through a delay of half a beat, with the tempo falling to
    /// 90 BPM at bar 1. The song is played, then its tempo change moves to
    /// 60 BPM, and Play starts it again from the start.
    #[test]
    fn after_a_tempo_edit_playback_equals_the_bounce_of_the_edited_song() {
        let mut s = crate::live::drag_bench::tempo_song();
        s.tracks[0].clips[0].length_bars = 3.0;
        s.tracks[0].clips[0].notes[0].length_beats = 12.0;
        s.tracks[0].effects.push(effects(serde_json::json!([{ "kind": "delay", "params": [0.25, 0.3, 0.5, 0.5] }])).remove(0));
        let mut edited = s.clone();
        edited.tempo_changes[0].bpm = 60.0;
        let (mut player, mut cache) = loaded(&s);
        play(&mut player, 512, 44_100);
        let load = cache
            .prepare(&edited, false, &std::env::temp_dir(), false, &mut |job| job(), Arc::new(|e| panic!("{e}")))
            .expect("prepare");
        player.load(load, &mut drop);
        player.start_at(0, &mut drop);
        let song_frames = crate::mixdown::song_frames(&edited) as usize;
        let live = play(&mut player, 333, song_frames);
        let bounce = crate::mixdown::render_mix(&edited, &std::env::temp_dir(), None).expect("bounce");
        let first_off = live.iter().zip(&bounce).position(|(a, b)| a != b).map(|i| i / 2);
        assert_eq!(first_off, None, "playback departs from the bounce of the edited song at this frame");
    }

    /// An imported song whose chord pad plays into a bus that a duck lowers.
    #[test]
    fn the_imported_copper_sunrise_plays_like_its_bounce() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/fixtures/copper_sunrise.lace");
        let s = crate::lace_import::import_lace_file(&path).expect("the fixture imports");
        assert_playback_equals_the_bounce(&s);
    }

    #[test]
    fn the_demo_song_played_a_second_time_sounds_like_the_first() {
        let s = crate::project::default_session();
        let (mut player, _) = loaded(&s);
        let song_frames = crate::mixdown::song_frames(&s) as usize;
        let first = play(&mut player, 512, song_frames);
        // Stop puts the cursor back at the start, and Play starts from there.
        player.start_at(0, &mut drop);
        let second = play(&mut player, 512, song_frames);
        assert_eq!(second.len(), first.len());
        let peak = |x: &[f32]| x.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        let rms = |x: &[f32]| (x.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / x.len() as f64).sqrt();
        assert!(second.iter().all(|v| v.is_finite()), "the second pass has only finite samples");
        assert!(peak(&second) <= peak(&first) * 1.05, "second peak {} against first {}", peak(&second), peak(&first));
        // After the first two seconds, where the first pass's tail still rings,
        // the two passes are the same sound.
        let from = 2 * 44_100 * 2;
        let diff: Vec<f32> = first[from..].iter().zip(&second[from..]).map(|(a, b)| a - b).collect();
        let ratio = rms(&diff) / rms(&first[from..]);
        assert!(ratio < 0.02, "the second pass differs from the first by {ratio:.4} of its level");
    }

    fn ramp_audio(frames: usize) -> Vec<f32> {
        (0..frames).flat_map(|i| [i as f32 * 1e-4, -(i as f32) * 2e-4]).collect()
    }

    fn filled(format: StemFormat, audio: &[f32]) -> Arc<Stem> {
        let stem = Stem::new();
        let mut w = StemWriter::start(stem.clone(), format, (audio.len() / 2) as u64);
        w.push(audio);
        w.finish();
        stem
    }

    #[test]
    fn an_f32_stem_reads_back_exactly_across_chunks_and_past_its_end() {
        let audio = ramp_audio(CHUNK_FRAMES * 2 + 100);
        let stem = filled(StemFormat::F32, &audio);
        let mut out = vec![9.0; 600];
        assert_eq!(stem.read(CHUNK_FRAMES as u64 - 150, &mut out), Read::Ready);
        let from = (CHUNK_FRAMES - 150) * 2;
        assert_eq!(&out[..], &audio[from..from + 600]);
        assert_eq!(stem.read(CHUNK_FRAMES as u64 * 2 + 50, &mut out), Read::Ready);
        assert_eq!(&out[..100], &audio[(CHUNK_FRAMES * 2 + 50) * 2..]);
        assert!(out[100..].iter().all(|&s| s == 0.0), "past the end a stem is silent");
    }

    #[test]
    fn a_bfp16_stem_stays_within_16_bit_error_of_each_blocks_peak() {
        let audio: Vec<f32> = (0..CHUNK_FRAMES * 2)
            .flat_map(|i| {
                let s = (i as f32 * 0.03).sin();
                [s * 3.0, s * 0.001]
            })
            .collect();
        let stem = filled(StemFormat::Bfp16, &audio);
        let mut out = vec![0.0; audio.len()];
        assert_eq!(stem.read(0, &mut out), Read::Ready);
        for (block, (got, want)) in out.chunks(512).zip(audio.chunks(512)).enumerate() {
            for ch in 0..2 {
                let peak = want.iter().skip(ch).step_by(2).fold(0.0f32, |m, s| m.max(s.abs()));
                let err = got.iter().zip(want).skip(ch).step_by(2).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
                assert!(err <= peak / 32767.0, "block {block} channel {ch}: error {err} above 16-bit of peak {peak}");
            }
        }
    }

    #[test]
    fn a_read_past_the_render_frontier_is_pending() {
        let stem = Stem::new();
        let mut out = vec![0.0; 512];
        assert_eq!(stem.read(0, &mut out), Read::Pending, "an uncompiled stem is pending");
        let mut w = StemWriter::start(stem.clone(), StemFormat::F32, CHUNK_FRAMES as u64 * 4);
        w.push(&ramp_audio(CHUNK_FRAMES));
        assert_eq!(stem.read(0, &mut out), Read::Ready);
        assert_eq!(stem.read(CHUNK_FRAMES as u64, &mut out), Read::Pending);
        stem.fail("bad".into());
        assert_eq!(stem.read(CHUNK_FRAMES as u64, &mut out), Read::Ready, "a failed stem plays silence");
    }

    #[test]
    fn f32_is_chosen_while_the_song_fits_the_budget() {
        let three_minutes = 3 * 60 * 44100;
        assert_eq!(StemFormat::for_song(4, three_minutes), StemFormat::F32);
        assert_eq!(StemFormat::for_song(12, three_minutes), StemFormat::Bfp16);
    }

    /// Twelve busy tracks, three minutes long, with track FX, a bus and master FX.
    fn twelve_tracks_three_minutes() -> Session {
        let instruments = [
            "saw(@pitch) -> lpf(1200, 0.3) -> adsr(0.01, 0.1, 0.6, 0.2)",
            "sine(@pitch) -> adsr(0.005, 0.2, 0.4, 0.3)",
            "triangle(@pitch) -> adsr(0.02, 0.1, 0.7, 0.2)",
            "square(@pitch) -> lpf(2400, 0.2) -> adsr(0.01, 0.1, 0.5, 0.1)",
        ];
        let bars = 90.0;
        let tracks = (0..12u32)
            .map(|i| {
                let notes: Vec<serde_json::Value> = (0..(bars as usize * 8))
                    .map(|n| serde_json::json!({ "pitch": 45 + (i * 3 + n as u32 % 7) % 30, "start_beats": n as f64 * 0.5, "length_beats": 0.4, "velocity": 0.6 }))
                    .collect();
                let mut t: crate::session::Track = serde_json::from_value(serde_json::json!({
                    "id": i + 1, "name": format!("T{i}"), "instrument": instruments[i as usize % 4],
                    "clips": [{ "id": i + 1, "start_bars": 0.0, "length_bars": bars, "notes": notes, "loop_clip": false }],
                }))
                .unwrap();
                t.volume = 0.3;
                if i % 3 == 0 {
                    t.effects = serde_json::from_value(serde_json::json!([{ "kind": "reverb", "params": [0.5, 0.5, 0.3] }])).unwrap();
                }
                t
            })
            .collect();
        let mut s = session(tracks);
        s.buses = serde_json::from_value(serde_json::json!([{ "id": 1, "name": "keys", "inputs": [2, 3, 4], "effects": [{ "kind": "lpf", "params": [3000.0, 0.1] }] }])).unwrap();
        s.master_effects = serde_json::from_value(serde_json::json!([{ "kind": "compressor", "params": [-12.0, 3.0] }])).unwrap();
        s
    }

    /// `cargo test -p lovelace-daw --release --lib measure_ -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn measure_twelve_tracks_three_minutes() {
        use std::time::Instant;
        let s = twelve_tracks_three_minutes();
        let mut cache = SongCache::default();
        let begin = Instant::now();
        let handles = std::sync::Mutex::new(Vec::new());
        let load = cache
            .prepare(&s, false, &std::env::temp_dir(), false, &mut |job| handles.lock().unwrap().push(std::thread::spawn(job)), Arc::new(|e| panic!("{e}")))
            .unwrap();
        let prepared = begin.elapsed();
        let stems = load.stems.clone();
        let mut player = LivePlayer::new();
        player.load(load, &mut drop);
        let mut buf = vec![0.0f32; 512 * 2];
        while player.render(&mut buf, None, &mut drop).underrun {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        let first_sound = begin.elapsed();
        for h in handles.into_inner().unwrap() {
            h.join().unwrap();
        }
        let rendered = begin.elapsed();
        let frames = stems.iter().map(|s| s.frames().unwrap()).max().unwrap();
        let song_secs = frames as f64 / 44100.0;

        let mut player_cpu = std::time::Duration::ZERO;
        let mut played = 0u64;
        loop {
            let t = Instant::now();
            let r = player.render(&mut buf, None, &mut drop);
            player_cpu += t.elapsed();
            played += 512;
            if r.ended || played > frames + 44100 {
                break;
            }
        }
        eprintln!("song length            {song_secs:.1} s, {} stems", stems.len());
        eprintln!("prepare (emit + mixer) {:.0} ms", prepared.as_secs_f64() * 1000.0);
        eprintln!("time to first sound    {:.0} ms", first_sound.as_secs_f64() * 1000.0);
        eprintln!("all stems rendered     {:.1} s", rendered.as_secs_f64());
        eprintln!("stem memory            {:.0} MB ({:?})", cache.memory_bytes() as f64 / 1048576.0, StemFormat::for_song(stems.len(), frames));
        eprintln!("callback CPU           {:.2} % of real time", player_cpu.as_secs_f64() / song_secs * 100.0);
    }

    #[test]
    fn playback_matches_the_bounce_for_every_modulator_on_a_track_a_bus_and_the_master() {
        use crate::modulators::agreement::{songs, sources};
        for (_, source) in sources() {
            for (_, song) in songs(&source) {
                assert_playback_equals_the_bounce(&song);
            }
        }
    }

    /// A held sine through a low-pass at 400 Hz, which an edit while the
    /// song plays gives a modulator, then a deeper one, then none.
    fn sine_through_lpf(modulators: serde_json::Value) -> Session {
        let mut sine = track(1, "sine(@pitch)", serde_json::json!([{ "pitch": 57, "start_beats": 0.0, "length_beats": 16.0, "velocity": 0.8 }]));
        sine.clips[0].length_bars = 4.0;
        sine.effects = effects(serde_json::json!([{ "kind": "lpf", "params": [400.0, 0.0], "modulators": modulators }]));
        session(vec![sine])
    }

    fn rms(x: &[f32]) -> f32 {
        (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt()
    }

    #[test]
    fn a_modulator_added_changed_or_removed_while_the_song_plays_is_heard_at_once_without_a_click() {
        use crate::live::drag_bench::largest_corner;
        let lfo = |amount: f64| serde_json::json!([{
            "source": { "kind": "lfo", "rate": { "beats": 1.0 }, "shape": "triangle" },
            "targets": [{ "param": 0, "amount": amount }]
        }]);
        // A triangle a beat long peaks a quarter of a beat in. At 120 BPM
        // the third beat's peak is 1.125 s into the song.
        let edit_at = 64 * 775;
        for (from, to) in [
            (sine_through_lpf(serde_json::json!([])), sine_through_lpf(lfo(1.5))),
            (sine_through_lpf(lfo(1.5)), sine_through_lpf(lfo(-1.0))),
            (sine_through_lpf(lfo(1.5)), sine_through_lpf(serde_json::json!([]))),
        ] {
            let (mut player, mut cache) = loaded(&from);
            let mut out = play(&mut player, 64, edit_at);
            let load = cache
                .prepare(&to, false, &std::env::temp_dir(), true, &mut |job| job(), Arc::new(|e| panic!("{e}")))
                .expect("prepare");
            assert!(load.mixer.is_some(), "a change of modulator brings a new mixer");
            player.load(load, &mut drop);
            out.extend(play(&mut player, 64, 8_192));
            // Heard at once: 30 to 60 ms after the edit the sound is the
            // edited song's.
            let bounce = crate::mixdown::render_mix(&to, &std::env::temp_dir(), None).expect("bounce");
            let window = |x: &[f32]| x[2 * (edit_at + 1_323)..2 * (edit_at + 2_646)].to_vec();
            let (live, want, before) = (window(&out), window(&bounce), window(&crate::mixdown::render_mix(&from, &std::env::temp_dir(), None).unwrap()));
            let off: Vec<f32> = live.iter().zip(&want).map(|(a, b)| a - b).collect();
            let change: Vec<f32> = want.iter().zip(&before).map(|(a, b)| a - b).collect();
            assert!(rms(&change) > 0.1 * rms(&want), "the edit changes the sound");
            assert!(rms(&off) < 0.05 * rms(&change), "30 ms after the edit playback sounds like the edited song: off by {}, the edit changes {}", rms(&off), rms(&change));
            // Without a click: no corner sharper than the sine turns at
            // the louder of its two levels.
            let steady = largest_corner(&bounce, edit_at + 4_096, edit_at + 8_000).max(largest_corner(&out, edit_at - 4_000, edit_at - 64));
            let at_edit = largest_corner(&out, edit_at - 64, edit_at + 4_096);
            assert!(at_edit <= steady * 1.25, "a corner of {at_edit} at the edit, the sine turns at most {steady}");
        }
    }

    /// An LFO that runs free keeps its place in its cycle when another
    /// effect of the song changes while it plays.
    #[test]
    fn a_free_lfo_keeps_its_phase_when_another_effect_is_edited() {
        let mut saw = track(1, "saw(@pitch)", serde_json::json!([{ "pitch": 45, "start_beats": 0.0, "length_beats": 16.0, "velocity": 0.8 }]));
        saw.clips[0].length_bars = 4.0;
        saw.effects = effects(serde_json::json!([
            { "kind": "lpf", "params": [600.0, 0.2], "modulators": [{
                "source": { "kind": "lfo", "rate": { "hz": 1.7 }, "free": true },
                "targets": [{ "param": 0, "amount": 2.0 }]
            }] },
            { "kind": "drive", "params": [0.3, 1.0] }
        ]));
        let song = session(vec![saw]);
        let mut edited = song.clone();
        edited.tracks[0].effects[1].params[0] = 0.8;
        edited.tracks[0].effects[1].enabled = false;
        let (mut player, mut cache) = loaded(&song);
        let edit_at = 64 * 700;
        let mut out = play(&mut player, 64, edit_at);
        let load = cache
            .prepare(&edited, false, &std::env::temp_dir(), true, &mut |job| job(), Arc::new(|e| panic!("{e}")))
            .expect("prepare");
        assert!(load.mixer.is_some(), "switching the drive off brings a new mixer");
        player.load(load, &mut drop);
        out.extend(play(&mut player, 64, 22_050));
        // The edited song from the start has its LFO where the playing one
        // has it, a quarter second after the edit and later.
        let bounce = crate::mixdown::render_mix(&edited, &std::env::temp_dir(), None).expect("bounce");
        let range = 2 * (edit_at + 11_025)..2 * (edit_at + 22_050);
        let off: Vec<f32> = out[range.clone()].iter().zip(&bounce[range.clone()]).map(|(a, b)| a - b).collect();
        assert!(rms(&off) < 0.01 * rms(&bounce[range]), "the LFO lost its place: off by {}", rms(&off));
    }

    /// While a song plays, the value a modulator moves is read live, at the
    /// place, the effect and the value the page knows it by.
    #[test]
    fn the_value_an_lfo_moves_is_read_live_at_its_place_on_the_page() {
        let song = sine_through_lpf(serde_json::json!([{
            "source": { "kind": "lfo", "rate": { "hz": 1.0 }, "shape": "square" },
            "targets": [{ "param": 0, "amount": 1.0 }]
        }]));
        let (mut player, cache) = loaded(&song);
        // A square wave is high for the first half second: 800 Hz.
        play(&mut player, 512, 11_025);
        let first = cache.gain().values();
        assert_eq!(first.len(), 1, "{first:?}");
        assert_eq!((first[0].place, first[0].id, first[0].effect, first[0].param), (GainPlace::Track, Some(1), 0, 0));
        assert!((first[0].value - 800.0).abs() < 1.0, "{first:?}");
        // Then low for the second half: 200 Hz.
        play(&mut player, 512, 22_050);
        let second = cache.gain().values();
        assert!((second[0].value - 200.0).abs() < 1.0, "{second:?}");
    }
}


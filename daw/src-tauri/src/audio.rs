use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicU8, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use crossbeam_channel::{
    Receiver as PreviewReceiver, Sender as PreviewChannelSender,
    TryRecvError as PreviewTryRecvError, TrySendError as PreviewTrySendError,
};
use serde::Serialize;
use tauri::{AppHandle, Emitter};

use crate::monitor::{MonitorBus, MonitorReader};

const STATE_STOPPED: u8 = 0;
const STATE_PAUSED: u8 = 1;
const STATE_PLAYING: u8 = 2;

const POSITION_HZ: u64 = 30;
const POSITION_INTERVAL_MS: u64 = 1000 / POSITION_HZ;

pub const SAMPLE_RATE: u32 = 44_100;
pub const CHANNELS: u16 = 2;
const PREVIEW_BLOCK_FRAMES: usize = 256;
const PREVIEW_BLOCK_SAMPLES: usize = PREVIEW_BLOCK_FRAMES * CHANNELS as usize;
const PREVIEW_RETIRED_CAPACITY: usize = 8;
const PREVIEW_CLIENT_CAPACITY: usize = 8;

/// One currently sounding piano-roll note. The frontend sends a complete set;
/// the callback computes the note-on/note-off/update diff at a block boundary.
#[derive(Clone, Copy, Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PreviewNote {
    pub pitch: u8,
    pub velocity: f64,
    pub pan: f32,
}

#[derive(Clone, Copy)]
struct PreviewNoteSet([Option<PreviewNote>; 128]);

impl PreviewNoteSet {
    fn from_notes(notes: Vec<PreviewNote>) -> Result<Self, String> {
        let mut set = [None; 128];
        for note in notes {
            if note.pitch > 127 || !note.velocity.is_finite() || !note.pan.is_finite() {
                return Err(
                    "preview notes require MIDI pitches 0..127 and finite velocity/pan".into(),
                );
            }
            set[note.pitch as usize] = Some(PreviewNote {
                velocity: note.velocity.clamp(0.0, 1.0),
                pan: note.pan.clamp(-1.0, 1.0),
                ..note
            });
        }
        Ok(Self(set))
    }
}

/// Fully compiled preview graph produced away from the audio callback.
pub struct PreparedPreview {
    engine: lovelace::AudioEngine,
    templates: [Option<lovelace::audio::NoteTemplate>; 128],
    fallback: Option<lovelace::audio::NoteTemplate>,
    auto_play: bool,
    max_output_samples: Option<usize>,
    initial_block: Option<([f32; PREVIEW_BLOCK_SAMPLES], usize)>,
}

impl PreparedPreview {
    /// Capture one generic template or a pitch-addressed kit from deterministic
    /// seed notes before clearing the timeline. Every template must still own
    /// one runtime track; multiple tracks would make live routing ambiguous.
    pub fn from_engine(mut engine: lovelace::AudioEngine) -> Result<Self, String> {
        let captured = engine.capture_note_templates();
        if captured.is_empty() {
            return Err("preview preparation found no note template".into());
        }
        let track_id = captured[0].track_id;
        if captured.iter().any(|template| template.track_id != track_id) {
            return Err("preview preparation found templates from multiple tracks".into());
        }
        let fallback = (captured.len() == 1).then_some(captured[0]);
        let mut templates = [None; 128];
        for template in captured {
            templates[template.source_pitch as usize] = Some(template);
        }
        engine.clear_timeline();
        Ok(Self {
            engine,
            templates,
            fallback,
            auto_play: false,
            max_output_samples: None,
            initial_block: None,
        })
    }

    /// Keep a prepared audio region intact so it starts when the graph is
    /// atomically published. There is no synthetic trigger: the source clip
    /// and its exact candidate channel strip are the auditioned material.
    pub fn from_audio_engine(
        engine: lovelace::AudioEngine,
        max_output_samples: usize,
    ) -> Result<Self, String> {
        if engine.prepared_oneshot_count() == 0 {
            return Err("audio preview preparation found no playable region".into());
        }
        Ok(Self {
            engine,
            templates: [None; 128],
            fallback: None,
            auto_play: true,
            max_output_samples: Some(max_output_samples.max(1)),
            initial_block: None,
        })
    }
    /// Advance on the preparation worker, retaining DSP state and the unconsumed
    /// part of the final block. The audio callback never renders the seek prefix.
    pub fn start_at_output_sample(mut self, offset: usize) -> Self {
        if !self.auto_play { return self; }
        let offset = offset.min(self.max_output_samples.unwrap_or(0));
        let mut remaining = offset;
        let mut block = [0.0; PREVIEW_BLOCK_SAMPLES];
        while remaining >= block.len() {
            self.engine.process(&mut block);
            remaining -= block.len();
        }
        if remaining > 0 {
            self.engine.process(&mut block);
            self.initial_block = Some((block, remaining));
        }
        self.max_output_samples = self.max_output_samples.map(|length| length - offset);
        self
    }

    /// Keep the phrase timeline intact, whether it schedules notes or samples.
    pub fn from_phrase_engine(
        engine: lovelace::AudioEngine,
        max_output_samples: usize,
    ) -> Result<Self, String> {
        if engine.prepared_oneshot_count() == 0 && engine.capture_note_templates().is_empty() {
            return Err("phrase preview preparation found no playable notes or audio".into());
        }
        Ok(Self {
            engine,
            templates: [None; 128],
            fallback: None,
            auto_play: true,
            max_output_samples: Some(max_output_samples.max(1)),
            initial_block: None,
        })
    }

}

enum PreviewCmd {
    PrepareRequested {
        client_id: u64,
        generation: u64,
    },
    Swap {
        client_id: u64,
        generation: u64,
        prepared: PreparedPreview,
    },
    SetSounding {
        client_id: u64,
        generation: u64,
        notes: PreviewNoteSet,
    },
    PitchBend {
        client_id: u64,
        generation: u64,
        semitones: f32,
    },
    StopAll {
        client_id: u64,
        generation: u64,
    },
    Dispose {
        client_id: u64,
        generation: u64,
    },
}

#[derive(Clone)]
pub struct PreviewSender(PreviewChannelSender<PreviewCmd>);

impl PreviewSender {
    fn send(&self, cmd: PreviewCmd) -> Result<(), String> {
        self.0
            .try_send(cmd)
            .map_err(|e| format!("preview command queue: {e}"))
    }

    pub fn prepare_requested(&self, client_id: u64, generation: u64) -> Result<(), String> {
        self.send(PreviewCmd::PrepareRequested {
            client_id,
            generation,
        })
    }

    pub fn swap(
        &self,
        client_id: u64,
        generation: u64,
        prepared: PreparedPreview,
    ) -> Result<(), String> {
        self.send(PreviewCmd::Swap {
            client_id,
            generation,
            prepared,
        })
    }

    pub fn set_sounding(
        &self,
        client_id: u64,
        generation: u64,
        notes: Vec<PreviewNote>,
    ) -> Result<(), String> {
        let notes = PreviewNoteSet::from_notes(notes)?;
        self.send(PreviewCmd::SetSounding {
            client_id,
            generation,
            notes,
        })
    }

    pub fn pitch_bend(
        &self,
        client_id: u64,
        generation: u64,
        semitones: f32,
    ) -> Result<(), String> {
        if !semitones.is_finite() {
            return Err("preview pitch bend must be finite".into());
        }
        self.send(PreviewCmd::PitchBend {
            client_id,
            generation,
            semitones,
        })
    }

    pub fn stop_all(&self, client_id: u64, generation: u64) -> Result<(), String> {
        self.send(PreviewCmd::StopAll {
            client_id,
            generation,
        })
    }

    pub fn dispose(&self, client_id: u64, generation: u64) -> Result<(), String> {
        self.send(PreviewCmd::Dispose {
            client_id,
            generation,
        })
    }
}

#[derive(Clone, Copy)]
struct ActivePreviewNote {
    handle: lovelace::audio::LiveNoteHandle,
    velocity: f64,
    pan: f32,
}

struct PreviewGraph {
    client_id: u64,
    generation: u64,
    engine: lovelace::AudioEngine,
    templates: [Option<lovelace::audio::NoteTemplate>; 128],
    fallback: Option<lovelace::audio::NoteTemplate>,
    auto_play: bool,
    stopped: bool,
    remaining_output_samples: Option<usize>,
    active: [Option<ActivePreviewNote>; 128],
    block: [f32; PREVIEW_BLOCK_SAMPLES],
    block_cursor: usize,
}

impl PreviewGraph {
    fn new(client_id: u64, generation: u64, prepared: PreparedPreview) -> Self {
        Self {
            client_id,
            generation,
            engine: prepared.engine,
            templates: prepared.templates,
            fallback: prepared.fallback,
            auto_play: prepared.auto_play,
            stopped: false,
            remaining_output_samples: prepared.max_output_samples,
            active: [None; 128],
            block: prepared.initial_block.map(|(block, _)| block).unwrap_or([0.0; PREVIEW_BLOCK_SAMPLES]),
            block_cursor: prepared.initial_block.map(|(_, cursor)| cursor).unwrap_or(PREVIEW_BLOCK_SAMPLES),
        }
    }

    fn matches(&self, client_id: u64, generation: u64) -> bool {
        self.client_id == client_id && self.generation == generation
    }

    fn set_sounding(&mut self, notes: PreviewNoteSet) {
        if self.auto_play || self.stopped {
            return;
        }
        for pitch in 0..self.active.len() {
            let next = notes.0[pitch];
            let changed = match (self.active[pitch], next) {
                (Some(active), Some(note)) => {
                    active.velocity != note.velocity || active.pan != note.pan
                }
                (Some(_), None) => true,
                _ => false,
            };
            if changed {
                if let Some(active) = self.active[pitch].take() {
                    self.engine.note_off_now(active.handle);
                }
            }
            if self.active[pitch].is_none() {
                if let Some(note) = next {
                    let Some(template) = self.templates[note.pitch as usize].or(self.fallback) else {
                        continue;
                    };
                    let velocity = note.velocity;
                    let pan = note.pan;
                    let handle = self
                        .engine
                        .note_on_now(note.pitch, velocity, pan, template);
                    self.active[pitch] = Some(ActivePreviewNote {
                        handle,
                        velocity,
                        pan,
                    });
                }
            }
        }
    }

    fn stop_all(&mut self) {
        self.engine.stop_all_now();
        self.active.fill(None);
        if self.auto_play {
            self.engine.clear_timeline();
            self.block.fill(0.0);
            self.block_cursor = self.block.len();
            self.remaining_output_samples = Some(0);
            self.stopped = true;
        }
    }

    fn mix_into(&mut self, output: &mut [f32]) {
        if self.stopped {
            return;
        }
        let mut written = 0;
        while written < output.len() {
            let remaining = self.remaining_output_samples.unwrap_or(usize::MAX);
            if remaining == 0 {
                self.stop_all();
                break;
            }
            if self.block_cursor == self.block.len() {
                self.engine.process(&mut self.block);
                self.block_cursor = 0;
            }
            let available = self.block.len() - self.block_cursor;
            let count = available.min(output.len() - written).min(remaining);
            for i in 0..count {
                output[written + i] += self.block[self.block_cursor + i];
            }
            self.block_cursor += count;
            written += count;
            if let Some(remaining) = &mut self.remaining_output_samples {
                *remaining -= count;
            }
        }
    }
}

/// Callback-owned preview command processor and fixed-block sample adapter.
/// No audio hardware is involved, so generation, diff, and mixing behavior can
/// be exercised directly in unit tests.
struct PreviewMixer {
    rx: PreviewReceiver<PreviewCmd>,
    desired: Vec<(u64, u64)>,
    graphs: Vec<PreviewGraph>,
    pending: Option<PreviewCmd>,
    retire_tx: PreviewChannelSender<lovelace::AudioEngine>,
}

impl PreviewMixer {
    fn new(
        rx: PreviewReceiver<PreviewCmd>,
        retire_tx: PreviewChannelSender<lovelace::AudioEngine>,
    ) -> Self {
        Self {
            rx,
            desired: Vec::with_capacity(PREVIEW_CLIENT_CAPACITY),
            graphs: Vec::with_capacity(PREVIEW_CLIENT_CAPACITY),
            pending: None,
            retire_tx,
        }
    }

    fn desired_generation(&self, client_id: u64) -> Option<u64> {
        self.desired
            .iter()
            .find_map(|(id, generation)| (*id == client_id).then_some(*generation))
    }

    fn retire(&self, engine: lovelace::AudioEngine) -> Result<(), lovelace::AudioEngine> {
        match self.retire_tx.try_send(engine) {
            Ok(()) => Ok(()),
            Err(
                PreviewTrySendError::Full(engine)
                | PreviewTrySendError::Disconnected(engine),
            ) => Err(engine),
        }
    }

    /// Returns the command unchanged when bounded retirement backpressure means
    /// it must be retried next callback instead of dropping a graph on this one.
    fn apply(&mut self, cmd: PreviewCmd) -> Option<PreviewCmd> {
        match cmd {
            PreviewCmd::PrepareRequested {
                client_id,
                generation,
            } => match self.desired.iter_mut().find(|(id, _)| *id == client_id) {
                Some((_, current)) if generation >= *current => {
                    *current = generation;
                    if let Some(graph) = self
                        .graphs
                        .iter_mut()
                        .find(|graph| graph.client_id == client_id)
                    {
                        if !graph.matches(client_id, generation) {
                            graph.stop_all();
                        }
                    }
                }
                Some(_) => {}
                None => {
                    self.desired.push((client_id, generation));
                }
            },
            PreviewCmd::Swap {
                client_id,
                generation,
                prepared,
            } => {
                if self.desired_generation(client_id) != Some(generation) {
                    if let Err(engine) = self.retire(prepared.engine) {
                        return Some(PreviewCmd::Swap {
                            client_id,
                            generation,
                            prepared: PreparedPreview {
                                engine,
                                templates: prepared.templates,
                                fallback: prepared.fallback,
                                auto_play: prepared.auto_play,
                                max_output_samples: prepared.max_output_samples,
                                initial_block: prepared.initial_block,
                            },
                        });
                    }
                    return None;
                }

                if let Some(index) = self
                    .graphs
                    .iter()
                    .position(|graph| graph.client_id == client_id)
                {
                    let mut old = self.graphs.remove(index);
                    old.stop_all();
                    if let Err(engine) = self.retire(old.engine) {
                        old.engine = engine;
                        self.graphs.insert(index, old);
                        return Some(PreviewCmd::Swap {
                            client_id,
                            generation,
                            prepared,
                        });
                    }
                }
                self.graphs
                    .push(PreviewGraph::new(client_id, generation, prepared));
            }
            PreviewCmd::SetSounding {
                client_id,
                generation,
                notes,
            } => {
                if let Some(graph) = self
                    .graphs
                    .iter_mut()
                    .find(|graph| graph.matches(client_id, generation))
                {
                    graph.set_sounding(notes);
                }
            }
            PreviewCmd::PitchBend {
                client_id,
                generation,
                semitones,
            } => {
                if let Some(graph) = self
                    .graphs
                    .iter_mut()
                    .find(|graph| graph.matches(client_id, generation))
                {
                    graph.engine.pitch_bend_now(semitones);
                }
            }
            PreviewCmd::StopAll {
                client_id,
                generation,
            } => {
                if let Some(graph) = self
                    .graphs
                    .iter_mut()
                    .find(|graph| graph.matches(client_id, generation))
                {
                    graph.stop_all();
                }
            }
            PreviewCmd::Dispose {
                client_id,
                generation,
            } => {
                if self.desired_generation(client_id) == Some(generation) {
                    if let Some(index) = self
                        .graphs
                        .iter()
                        .position(|graph| graph.client_id == client_id)
                    {
                        let mut graph = self.graphs.remove(index);
                        graph.stop_all();
                        if let Err(engine) = self.retire(graph.engine) {
                            graph.engine = engine;
                            self.graphs.insert(index, graph);
                            return Some(PreviewCmd::Dispose {
                                client_id,
                                generation,
                            });
                        }
                    }
                    if let Some(index) = self.desired.iter().position(|(id, _)| *id == client_id) {
                        self.desired.swap_remove(index);
                    }
                }
            }
        }
        None
    }

    fn drain_commands(&mut self) {
        if let Some(cmd) = self.pending.take() {
            if let Some(cmd) = self.apply(cmd) {
                self.pending = Some(cmd);
                return;
            }
        }
        loop {
            match self.rx.try_recv() {
                Ok(cmd) => {
                    if let Some(cmd) = self.apply(cmd) {
                        self.pending = Some(cmd);
                        break;
                    }
                }
                Err(PreviewTryRecvError::Empty | PreviewTryRecvError::Disconnected) => break,
            }
        }
    }

    fn mix_into(&mut self, output: &mut [f32]) {
        self.drain_commands();
        for graph in &mut self.graphs {
            graph.mix_into(output);
        }
    }
}

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum PlayState {
    Stopped,
    Paused,
    Playing,
}

impl From<u8> for PlayState {
    fn from(v: u8) -> Self {
        match v {
            STATE_PAUSED => PlayState::Paused,
            STATE_PLAYING => PlayState::Playing,
            _ => PlayState::Stopped,
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct StateEvent {
    pub state: PlayState,
    pub position_samples: usize,
    pub total_samples: usize,
    pub sample_rate: u32,
    pub channels: u32,
    /// True while a streaming render is still appending to the buffer — lets the
    /// UI show a subtle "rendering ahead" hint (sprint 582).
    pub rendering: bool,
}

/// Output level (peak, linear 0..1) for the L/R channels, with VU-style decay.
#[derive(Clone, Copy, Debug, Serialize)]
pub struct LevelEvent {
    pub l: f32,
    pub r: f32,
}

/// Per-callback decay applied to the held peak so the meter falls back smoothly.
const LEVEL_DECAY: f32 = 0.82;

/// Length of the equal-power crossfade applied when hot-swapping the playing
/// buffer, in frames. ~5 ms at 44.1 kHz — long enough to mask a discontinuity at
/// the swap point, short enough to be musically inaudible.
const XFADE_FRAMES: usize = 220;

/// A buffer waiting to be hot-swapped into playback. Produced by the control
/// thread (`Cmd::SwapBuffer`) and consumed by the audio callback, which
/// crossfades from the currently-playing buffer into this one over `XFADE_FRAMES`
/// then commits it as the live buffer. `cursor`/`faded` are advanced in place by
/// the callback across however many callbacks the fade spans.
struct PendingSwap {
    buffer: Arc<Vec<f32>>,
    /// Read position (interleaved) into `buffer`; kept in the same absolute
    /// sample coordinates as the old buffer so the musical position is preserved.
    cursor: usize,
    /// Interleaved samples of the crossfade completed so far.
    faded: usize,
    sample_rate: u32,
    channels: u32,
}

struct Shared {
    buffer: Mutex<Option<Arc<Vec<f32>>>>,
    /// A buffer queued for a seamless crossfaded hot-swap during playback.
    pending: Mutex<Option<PendingSwap>>,
    cursor: AtomicUsize,
    state: AtomicU8,
    sample_rate: AtomicU32,
    channels: AtomicU32,
    /// True while a streaming render is still appending to `buffer` (sprint 582).
    /// When set, the audio callback that reaches the end of the (still-growing)
    /// buffer outputs silence and *waits* for more samples instead of stopping —
    /// so a playhead that momentarily outruns the render frontier underruns
    /// gracefully rather than ending playback. Cleared when the fill completes.
    filling: AtomicBool,
    /// When set, playback wraps from `loop_end` back to `loop_start` instead of
    /// stopping. Offsets are interleaved-sample indices into `buffer`.
    loop_enabled: AtomicBool,
    loop_start: AtomicUsize,
    loop_end: AtomicUsize,
    /// Held output peak per channel (f32 bits), updated by the audio callback.
    level_l: AtomicU32,
    level_r: AtomicU32,
}

impl Default for Shared {
    fn default() -> Self {
        Self {
            buffer: Mutex::new(None),
            pending: Mutex::new(None),
            cursor: AtomicUsize::new(0),
            state: AtomicU8::new(STATE_STOPPED),
            sample_rate: AtomicU32::new(SAMPLE_RATE),
            channels: AtomicU32::new(CHANNELS as u32),
            filling: AtomicBool::new(false),
            loop_enabled: AtomicBool::new(false),
            loop_start: AtomicUsize::new(0),
            loop_end: AtomicUsize::new(0),
            level_l: AtomicU32::new(0),
            level_r: AtomicU32::new(0),
        }
    }
}

enum Cmd {
    LoadAndPlay {
        buffer: Arc<Vec<f32>>,
        sample_rate: u32,
        channels: u16,
        /// When true, mark playback as still-filling: the callback waits at the
        /// end of the buffer for more samples rather than stopping. Used to start
        /// a streaming render (sprint 582); a plain load passes false.
        filling: bool,
    },
    /// Append more samples to the currently-playing streaming buffer. The new
    /// buffer shares an identical prefix with the live one (both come from the
    /// same continuous render), so replacing it wholesale is seamless — the
    /// cursor and loop region stay valid and no crossfade is needed.
    ExtendBuffer {
        buffer: Arc<Vec<f32>>,
        sample_rate: u32,
        channels: u16,
    },
    /// The streaming render finished — clear the filling flag so the callback
    /// stops (rather than waiting) once it reaches the end of the buffer.
    EndFill,
    /// Replace the playing buffer without interrupting playback: the audio
    /// callback crossfades from the old buffer into `buffer` at the current
    /// playhead, preserving position and loop region. Falls back to a plain load
    /// when nothing is currently playing.
    SwapBuffer {
        buffer: Arc<Vec<f32>>,
        sample_rate: u32,
        channels: u16,
    },
    Resume,
    Pause,
    Stop,
    Seek(usize),
    SetLoop {
        enabled: bool,
        start: usize,
        end: usize,
    },
}

pub struct AudioEngine {
    cmd: Mutex<Sender<Cmd>>,
    preview: PreviewSender,
    /// Monotonic counter identifying the current playback "epoch". Bumped
    /// whenever a new play/stop/swap supersedes an in-flight streaming render so
    /// the background render thread can notice it is stale and cancel promptly
    /// (sprint 582). A [`StreamHandle`] captures the epoch it was born into and
    /// reports `is_current() == false` once this moves past it.
    render_generation: Arc<AtomicU64>,
}

/// Sink for a streaming render's output chunks. Implemented by [`StreamHandle`]
/// for the real engine; a mock in tests drives the chunking logic without audio.
pub trait ChunkSink {
    /// Whether this stream is still the current one (false ⇒ superseded, stop).
    fn is_current(&self) -> bool;
    /// Deliver the first chunk and begin playback.
    fn start(&self, samples: Vec<f32>) -> Result<(), String>;
    /// Append a subsequent chunk to the playing buffer.
    fn extend(&self, samples: Vec<f32>) -> Result<(), String>;
    /// Signal that no more chunks are coming.
    fn end(&self) -> Result<(), String>;
}

/// A handle a background render thread uses to push chunks into the engine as
/// they are produced. Cheap to move across threads (a channel sender + an atomic
/// epoch). See [`AudioEngine::begin_stream`].
#[derive(Clone)]
pub struct StreamHandle {
    tx: Sender<Cmd>,
    generation: Arc<AtomicU64>,
    my_gen: u64,
}

impl ChunkSink for StreamHandle {
    fn is_current(&self) -> bool {
        self.generation.load(Ordering::Acquire) == self.my_gen
    }
    fn start(&self, samples: Vec<f32>) -> Result<(), String> {
        self.tx
            .send(Cmd::LoadAndPlay {
                buffer: Arc::new(samples),
                sample_rate: SAMPLE_RATE,
                channels: CHANNELS,
                filling: true,
            })
            .map_err(|e| format!("stream start: {e}"))
    }
    fn extend(&self, samples: Vec<f32>) -> Result<(), String> {
        self.tx
            .send(Cmd::ExtendBuffer {
                buffer: Arc::new(samples),
                sample_rate: SAMPLE_RATE,
                channels: CHANNELS,
            })
            .map_err(|e| format!("stream extend: {e}"))
    }
    fn end(&self) -> Result<(), String> {
        self.tx
            .send(Cmd::EndFill)
            .map_err(|e| format!("stream end: {e}"))
    }
}

/// Accumulates streamed render blocks and pushes playback-sized snapshots into a
/// [`ChunkSink`]: the first full chunk starts playback (low latency), each later
/// chunk extends the growing buffer. Split out from the render loop so the
/// chunking + cancellation logic is unit-testable with a mock sink.
///
/// **The snapshots are cumulative, not deltas.** `Cmd::ExtendBuffer` (and the
/// underrun-park logic in the audio callback) require each successive buffer to
/// *contain the previous one as a prefix* — the engine replaces the live buffer
/// wholesale and keeps the cursor where it is, relying on the identical prefix to
/// stay seamless. So `start`/`extend` are handed the entire render-so-far, not
/// just the newly-produced tail. (The original sprint-582 accumulator emitted
/// deltas via `mem::take`, which the replacing `ExtendBuffer` then dropped every
/// prior chunk of — the sprint-582.1 regression: garbled audio + early stop.)
pub struct ChunkAccumulator {
    /// The full render produced so far (interleaved). Never truncated — it is the
    /// prefix every later snapshot must extend.
    acc: Vec<f32>,
    /// Number of samples already delivered to the sink (length of the last
    /// snapshot sent). New samples are ready to emit once `acc.len() - sent`
    /// reaches `chunk_samples`.
    sent: usize,
    chunk_samples: usize,
    first: bool,
}

impl ChunkAccumulator {
    pub fn new(chunk_samples: usize) -> Self {
        Self {
            acc: Vec::new(),
            sent: 0,
            chunk_samples: chunk_samples.max(1),
            first: true,
        }
    }

    /// Send the whole render-so-far as one cumulative snapshot (start on the first
    /// emission, extend thereafter). Returns the sink result.
    fn emit<S: ChunkSink>(&mut self, sink: &S) -> Result<(), String> {
        let snapshot = self.acc.clone();
        self.sent = self.acc.len();
        if self.first {
            self.first = false;
            sink.start(snapshot)
        } else {
            sink.extend(snapshot)
        }
    }

    /// Feed one render block. Returns `true` to keep rendering, `false` to stop
    /// (the sink was superseded, or a send failed — the render should cancel).
    pub fn push<S: ChunkSink>(&mut self, block: &[f32], sink: &S) -> bool {
        if !sink.is_current() {
            return false;
        }
        self.acc.extend_from_slice(block);
        if self.acc.len() - self.sent >= self.chunk_samples {
            if self.emit(sink).is_err() {
                return false;
            }
        }
        true
    }

    /// Flush any un-emitted remainder and signal completion. Only emits when the
    /// sink is still current — a superseded stream leaves the new one's state
    /// untouched. Returns whether it finished normally (vs. cancelled).
    pub fn finish<S: ChunkSink>(&mut self, sink: &S) -> bool {
        if !sink.is_current() {
            return false;
        }
        // Emit if there are undelivered samples, or if we never started at all
        // (whole render fit in one sub-chunk — a short song must still play).
        if self.first || self.acc.len() > self.sent {
            if self.emit(sink).is_err() {
                return false;
            }
        }
        sink.end().is_ok()
    }
}

impl AudioEngine {
    pub fn new(app: AppHandle, monitor: Arc<MonitorBus>) -> Result<Self, String> {
        let shared = Arc::new(Shared::default());
        let (tx, rx) = mpsc::channel::<Cmd>();
        // Preview control is intentionally bounded: pointer scrubbing can emit
        // faster than an overloaded device callback drains, and an unbounded
        // queue would turn input latency into steadily-growing memory usage.
        let (preview_tx, preview_rx) = crossbeam_channel::bounded::<PreviewCmd>(256);

        let ctrl_shared = shared.clone();
        let ctrl_app = app.clone();
        std::thread::spawn(move || {
            if let Err(e) = audio_control_loop(rx, preview_rx, ctrl_shared, ctrl_app.clone(), monitor) {
                let _ = ctrl_app.emit("transport://error", e);
            }
        });

        let pos_app = app.clone();
        std::thread::spawn(move || {
            position_loop(shared, pos_app);
        });

        Ok(Self {
            cmd: Mutex::new(tx),
            preview: PreviewSender(preview_tx),
            render_generation: Arc::new(AtomicU64::new(0)),
        })
    }

    pub fn preview_sender(&self) -> PreviewSender {
        self.preview.clone()
    }

    fn send(&self, cmd: Cmd) -> Result<(), String> {
        self.cmd
            .lock()
            .map_err(|e| format!("cmd lock: {e}"))?
            .send(cmd)
            .map_err(|e| format!("cmd send: {e}"))
    }

    /// Bump the render epoch, invalidating any in-flight streaming render. Called
    /// by every entry point that supersedes a fill (play, stop, swap, audition).
    fn cancel_streams(&self) {
        self.render_generation.fetch_add(1, Ordering::AcqRel);
    }

    /// Begin a new streaming-playback epoch and return a [`StreamHandle`] a
    /// background render thread uses to push chunks in as they are produced. This
    /// bumps the render generation, so any previous in-flight stream cancels.
    pub fn begin_stream(&self) -> Result<StreamHandle, String> {
        let my_gen = self.render_generation.fetch_add(1, Ordering::AcqRel) + 1;
        let tx = self
            .cmd
            .lock()
            .map_err(|e| format!("cmd lock: {e}"))?
            .clone();
        // Publish an empty streaming prefix before returning. A subsequent
        // seek must not clamp to (or briefly play) the previous song buffer.
        tx.send(Cmd::LoadAndPlay {
            buffer: Arc::new(Vec::new()),
            sample_rate: SAMPLE_RATE,
            channels: CHANNELS,
            filling: true,
        }).map_err(|e| format!("stream begin: {e}"))?;
        Ok(StreamHandle {
            tx,
            generation: self.render_generation.clone(),
            my_gen,
        })
    }

    pub fn load_and_play(
        &self,
        samples: Vec<f32>,
        sample_rate: u32,
        channels: u16,
    ) -> Result<(), String> {
        // A plain (non-streaming) load supersedes any streaming fill.
        self.cancel_streams();
        self.send(Cmd::LoadAndPlay {
            buffer: Arc::new(samples),
            sample_rate,
            channels,
            filling: false,
        })
    }

    /// Seamlessly swap the playing buffer (see [`Cmd::SwapBuffer`]). The new
    /// buffer must share absolute sample coordinates with the old one (same
    /// tempo, both rendered from t=0) so the playhead maps by identity.
    pub fn swap_buffer(
        &self,
        samples: Vec<f32>,
        sample_rate: u32,
        channels: u16,
    ) -> Result<(), String> {
        // A swap replaces the whole buffer with a loop-window render; cancel any
        // streaming fill so it can't keep extending the buffer we just replaced.
        self.cancel_streams();
        self.send(Cmd::SwapBuffer {
            buffer: Arc::new(samples),
            sample_rate,
            channels,
        })
    }

    pub fn resume(&self) -> Result<(), String> {
        self.send(Cmd::Resume)
    }

    pub fn pause(&self) -> Result<(), String> {
        self.send(Cmd::Pause)
    }

    pub fn stop(&self) -> Result<(), String> {
        // Cancel any in-flight streaming render so it stops promptly.
        self.cancel_streams();
        self.send(Cmd::Stop)
    }

    pub fn seek(&self, samples: usize) -> Result<(), String> {
        self.send(Cmd::Seek(samples))
    }

    /// Set (or clear) the playback loop region. `start`/`end` are interleaved
    /// sample offsets; an empty or inverted region is treated as disabled.
    pub fn set_loop(&self, enabled: bool, start: usize, end: usize) -> Result<(), String> {
        self.send(Cmd::SetLoop {
            enabled,
            start,
            end,
        })
    }
}

fn audio_control_loop(
    rx: mpsc::Receiver<Cmd>,
    preview_rx: PreviewReceiver<PreviewCmd>,
    shared: Arc<Shared>,
    app: AppHandle,
    monitor: Arc<MonitorBus>,
) -> Result<(), String> {
    let host = cpal::default_host();
    let device = host
        .default_output_device()
        .ok_or_else(|| "no audio output device".to_string())?;

    let config = cpal::StreamConfig {
        channels: CHANNELS,
        sample_rate: cpal::SampleRate(SAMPLE_RATE),
        buffer_size: cpal::BufferSize::Default,
    };

    let cb_shared = shared.clone();
    // Graph destruction and plugin unloads are not callback-safe. A bounded
    // handoff lets the callback relinquish obsolete graphs without blocking;
    // backpressure simply defers the swap/dispose command to the next block.
    let (retire_tx, retire_rx) = crossbeam_channel::bounded(PREVIEW_RETIRED_CAPACITY);
    std::thread::spawn(move || while retire_rx.recv().is_ok() {});
    let mut preview_mixer = PreviewMixer::new(preview_rx, retire_tx);
    // The monitor reader (resampler state) is owned by this one output callback.
    // It mixes the live input into `data` on top of whatever playback wrote —
    // so monitoring is audible even with the transport stopped (sprint 575).
    let mut monitor_reader = MonitorReader::new(monitor, SAMPLE_RATE);
    let stream = device
        .build_output_stream(
            &config,
            move |data: &mut [f32], _: &cpal::OutputCallbackInfo| {
                audio_callback(&cb_shared, data);
                preview_mixer.mix_into(data);
                monitor_reader.mix_into(data, CHANNELS as usize);
                finalize_output(&cb_shared, data);
            },
            |err| eprintln!("cpal stream error: {err}"),
            None,
        )
        .map_err(|e| format!("cpal stream build: {e}"))?;

    stream
        .play()
        .map_err(|e| format!("cpal stream play: {e}"))?;

    emit_state(&app, &shared);

    while let Ok(cmd) = rx.recv() {
        match cmd {
            Cmd::LoadAndPlay {
                buffer,
                sample_rate,
                channels,
                filling,
            } => {
                let new_len = buffer.len();
                *shared.buffer.lock().unwrap() = Some(buffer);
                // Any previously-queued crossfade is stale now that the buffer
                // was replaced wholesale.
                *shared.pending.lock().unwrap() = None;
                shared.filling.store(filling, Ordering::Release);
                // Keep the requested cursor while streaming; clamp only completed
                // buffers — so re-rendering after an edit, or after a
                // seek-while-stopped, resumes at the same musical position
                // rather than jumping back to the top.
                let cur = bounded_transport_cursor(shared.cursor.load(Ordering::Acquire), Some(new_len), filling);
                shared.cursor.store(cur, Ordering::Release);
                shared.sample_rate.store(sample_rate, Ordering::Release);
                shared.channels.store(channels as u32, Ordering::Release);
                shared.state.store(STATE_PLAYING, Ordering::Release);
                emit_state(&app, &shared);
            }
            Cmd::ExtendBuffer {
                buffer,
                sample_rate,
                channels,
            } => {
                // Append streamed samples by replacing the live buffer with the
                // longer one (identical prefix ⇒ seamless; cursor untouched). If
                // playback already stopped/superseded, ignore — a stale extend
                // must not resurrect or grow a buffer that is no longer ours.
                if shared.state.load(Ordering::Acquire) != STATE_STOPPED {
                    *shared.buffer.lock().unwrap() = Some(buffer);
                    shared.sample_rate.store(sample_rate, Ordering::Release);
                    shared.channels.store(channels as u32, Ordering::Release);
                    emit_state(&app, &shared);
                }
            }
            Cmd::EndFill => {
                // Streaming render finished: stop waiting at the buffer end.
                shared.filling.store(false, Ordering::Release);
                emit_state(&app, &shared);
            }
            Cmd::SwapBuffer {
                buffer,
                sample_rate,
                channels,
            } => {
                let new_len = buffer.len();
                let playing = shared.state.load(Ordering::Acquire) == STATE_PLAYING;
                let has_old = shared.buffer.lock().unwrap().is_some();
                if playing && has_old {
                    // Queue a crossfaded hot-swap. The new buffer shares absolute
                    // sample coordinates with the old one (both rendered from t=0
                    // at the same tempo), so the playhead maps by identity —
                    // clamped in case the new buffer is a shorter loop-window
                    // render. Frame-align so L/R stay paired.
                    let ch = (channels as usize).max(1);
                    let cur = shared.cursor.load(Ordering::Acquire).min(new_len);
                    let cur = (cur / ch) * ch;
                    *shared.pending.lock().unwrap() = Some(PendingSwap {
                        buffer,
                        cursor: cur,
                        faded: 0,
                        sample_rate,
                        channels: channels as u32,
                    });
                } else {
                    // Not playing (or nothing loaded yet) — no fade needed; behave
                    // like LoadAndPlay but without forcing the state to Playing.
                    *shared.buffer.lock().unwrap() = Some(buffer);
                    let cur = shared.cursor.load(Ordering::Acquire).min(new_len);
                    shared.cursor.store(cur, Ordering::Release);
                    shared.sample_rate.store(sample_rate, Ordering::Release);
                    shared.channels.store(channels as u32, Ordering::Release);
                    *shared.pending.lock().unwrap() = None;
                }
            }
            Cmd::Resume => {
                let has_buf = shared.buffer.lock().unwrap().is_some();
                if has_buf && shared.state.load(Ordering::Acquire) != STATE_PLAYING {
                    shared.state.store(STATE_PLAYING, Ordering::Release);
                    emit_state(&app, &shared);
                }
            }
            Cmd::Pause => {
                if shared.state.load(Ordering::Acquire) == STATE_PLAYING {
                    shared.state.store(STATE_PAUSED, Ordering::Release);
                    emit_state(&app, &shared);
                }
            }
            Cmd::Stop => {
                shared.state.store(STATE_STOPPED, Ordering::Release);
                shared.filling.store(false, Ordering::Release);
                shared.cursor.store(0, Ordering::Release);
                emit_state(&app, &shared);
            }
            Cmd::Seek(pos) => {
                // A streamed prefix is not the song end. Keep future seeks
                // parked until the render reaches them; completed buffers clamp.
                let length = shared.buffer.lock().ok()
                    .and_then(|buffer| buffer.as_ref().map(|buffer| buffer.len()));
                let clamped = bounded_transport_cursor(pos, length, shared.filling.load(Ordering::Acquire));
                shared.cursor.store(clamped, Ordering::Release);
                emit_state(&app, &shared);
            }
            Cmd::SetLoop {
                enabled,
                start,
                end,
            } => {
                shared.loop_start.store(start, Ordering::Release);
                shared.loop_end.store(end, Ordering::Release);
                shared.loop_enabled.store(enabled, Ordering::Release);
            }
        }
    }
    drop(stream);
    Ok(())
}

/// Read the held peak, multiply by `LEVEL_DECAY`, raise it to `block_peak`, and
/// store it back. Done once per callback per channel so the meter falls smoothly.
#[inline]
fn update_level(slot: &AtomicU32, block_peak: f32) {
    let prev = f32::from_bits(slot.load(Ordering::Relaxed));
    let next = (prev * LEVEL_DECAY).max(block_peak).min(2.0);
    slot.store(next.to_bits(), Ordering::Relaxed);
}

fn bounded_transport_cursor(position: usize, length: Option<usize>, filling: bool) -> usize {
    if filling { position } else { length.map_or(position, |length| position.min(length)) }
}

fn audio_callback(shared: &Shared, data: &mut [f32]) {
    if shared.state.load(Ordering::Acquire) != STATE_PLAYING {
        data.fill(0.0);
        return;
    }

    let buffer = {
        let guard = match shared.buffer.try_lock() {
            Ok(g) => g,
            Err(_) => {
                data.fill(0.0);
                return;
            }
        };
        match &*guard {
            Some(b) => b.clone(),
            None => {
                drop(guard);
                data.fill(0.0);
                return;
            }
        }
    };

    let mut cur = shared.cursor.load(Ordering::Acquire);
    let total = buffer.len();

    // Loop region (interleaved-sample offsets). Raw values; each buffer clamps
    // to its own length when read (the swap-in buffer may be a shorter
    // loop-window render). An empty or inverted region disables looping.
    let loop_start_raw = shared.loop_start.load(Ordering::Acquire);
    let loop_end_raw = shared.loop_end.load(Ordering::Acquire);
    let loop_enabled = shared.loop_enabled.load(Ordering::Acquire);

    let loop_start = loop_start_raw.min(total);
    let loop_end = loop_end_raw.min(total);
    let looping = loop_enabled && loop_end > loop_start
        && (!shared.filling.load(Ordering::Acquire) || total >= loop_end_raw);

    // Fast path: no pending swap. Play the current buffer, honouring the loop.
    let mut pending_guard = shared.pending.try_lock().ok();
    let pending_active = pending_guard
        .as_ref()
        .map(|g| g.is_some())
        .unwrap_or(false);

    if !pending_active {
        drop(pending_guard);
        // While a streaming render is still appending, reaching the end of the
        // (growing) buffer is an underrun, not the end of the song: emit silence
        // and keep the cursor/state so playback resumes when more samples land.
        let filling = shared.filling.load(Ordering::Acquire);
        let mut idx = 0;
        let mut hit_end = false;
        while idx < data.len() {
            if looping && cur >= loop_end {
                cur = loop_start;
            }
            if cur < total {
                data[idx] = buffer[cur];
                cur += 1;
                idx += 1;
            } else if filling {
                // Playhead outran the render frontier — wait for more samples.
                data[idx..].fill(0.0);
                hit_end = true;
                break;
            } else {
                data[idx..].fill(0.0);
                shared.state.store(STATE_STOPPED, Ordering::Release);
                shared.cursor.store(0, Ordering::Release);
                hit_end = true;
                break;
            }
        }
        // On a genuine end-of-song we already reset the cursor to 0 above; on an
        // underrun (filling) we keep `cur` so the next block continues in place.
        if !hit_end || filling {
            shared.cursor.store(cur, Ordering::Release);
        }
    } else {
        // Crossfade path: equal-power fade from `buffer` (old) into the pending
        // buffer (new), both advancing through the same loop region, until
        // `XFADE_FRAMES` frames have blended; then commit the new buffer.
        let pend = pending_guard.as_mut().unwrap().as_mut().unwrap();
        let new_buf = pend.buffer.clone();
        let new_total = new_buf.len();
        let new_loop_start = loop_start_raw.min(new_total);
        let new_loop_end = loop_end_raw.min(new_total);
        let new_looping = loop_enabled && new_loop_end > new_loop_start;
        let xfade_len = XFADE_FRAMES * (shared.channels.load(Ordering::Acquire).max(1) as usize);

        let mut idx = 0;
        while idx < data.len() {
            // Old sample (silence once past its end — a shorter old buffer just
            // fades out from silence, still click-free).
            if looping && cur >= loop_end {
                cur = loop_start;
            }
            let old_s = if cur < total {
                let v = buffer[cur];
                cur += 1;
                v
            } else {
                0.0
            };
            // New sample.
            if new_looping && pend.cursor >= new_loop_end {
                pend.cursor = new_loop_start;
            }
            let new_s = if pend.cursor < new_total {
                let v = new_buf[pend.cursor];
                pend.cursor += 1;
                v
            } else {
                0.0
            };

            if pend.faded < xfade_len {
                let t = pend.faded as f32 / xfade_len as f32;
                // Equal-power (constant-energy) crossfade.
                let (g_old, g_new) = (
                    (t * std::f32::consts::FRAC_PI_2).cos(),
                    (t * std::f32::consts::FRAC_PI_2).sin(),
                );
                data[idx] = old_s * g_old + new_s * g_new;
                pend.faded += 1;
            } else {
                data[idx] = new_s;
            }
            idx += 1;
        }

        // Commit once the fade is complete: the new buffer becomes the live one
        // and the cursor follows the new-buffer read position. If the buffer lock
        // is momentarily contended, keep the pending state and retry next
        // callback (the fade is done, so we're already playing the new buffer at
        // full gain — no audible glitch from the retry).
        if pend.faded >= xfade_len {
            if let Ok(mut b) = shared.buffer.try_lock() {
                *b = Some(new_buf);
                shared.cursor.store(pend.cursor, Ordering::Release);
                shared.sample_rate.store(pend.sample_rate, Ordering::Release);
                shared.channels.store(pend.channels, Ordering::Release);
                **pending_guard.as_mut().unwrap() = None;
            } else {
                shared.cursor.store(pend.cursor, Ordering::Release);
            }
        } else {
            // Mid-fade: remember where the new-buffer read head is for next block.
            shared.cursor.store(cur, Ordering::Release);
        }
    }
}

/// Apply the final safety clamp and meter after transport, preview, and monitor
/// have all been summed. Keeping this last makes the three sources symmetric.
fn finalize_output(shared: &Shared, data: &mut [f32]) {
    for sample in data.iter_mut() {
        *sample = sample.clamp(-1.0, 1.0);
    }
    let mut peak_l = 0.0_f32;
    let mut peak_r = 0.0_f32;
    for frame in data.chunks_exact(2) {
        peak_l = peak_l.max(frame[0].abs());
        peak_r = peak_r.max(frame[1].abs());
    }
    update_level(&shared.level_l, peak_l);
    update_level(&shared.level_r, peak_r);
}

fn position_loop(shared: Arc<Shared>, app: AppHandle) {
    let interval = Duration::from_millis(POSITION_INTERVAL_MS);
    let mut last_state = shared.state.load(Ordering::Relaxed);
    loop {
        std::thread::sleep(interval);
        let state = shared.state.load(Ordering::Relaxed);
        if state != last_state {
            emit_state(&app, &shared);
            last_state = state;
        }
        if state == STATE_PLAYING {
            let pos = shared.cursor.load(Ordering::Relaxed);
            let _ = app.emit("transport://position", pos);
            let _ = app.emit(
                "transport://level",
                LevelEvent {
                    l: f32::from_bits(shared.level_l.load(Ordering::Relaxed)),
                    r: f32::from_bits(shared.level_r.load(Ordering::Relaxed)),
                },
            );
        }
    }
}

fn emit_state(app: &AppHandle, shared: &Shared) {
    let pos = shared.cursor.load(Ordering::Relaxed);
    let total = shared
        .buffer
        .lock()
        .ok()
        .and_then(|g| g.as_ref().map(|b| b.len()))
        .unwrap_or(0);
    let payload = StateEvent {
        state: shared.state.load(Ordering::Relaxed).into(),
        position_samples: pos,
        total_samples: total,
        sample_rate: shared.sample_rate.load(Ordering::Relaxed),
        channels: shared.channels.load(Ordering::Relaxed),
        rendering: shared.filling.load(Ordering::Relaxed),
    };
    let _ = app.emit("transport://state", payload);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_prepared_preview() -> PreparedPreview {
        let engine = lovelace::AudioEngine::new(lovelace::audio::AudioConfig {
            sample_rate: SAMPLE_RATE as f64,
            block_size: PREVIEW_BLOCK_FRAMES,
            channels: CHANNELS as usize,
            max_voices: 16,
        });
        let template = lovelace::audio::NoteTemplate::default();
        let mut templates = [None; 128];
        templates[template.source_pitch as usize] = Some(template);
        PreparedPreview {
            engine,
            templates,
            fallback: Some(template),
            auto_play: false,
            max_output_samples: None,
            initial_block: None,
        }
    }

    fn test_prepared_audio_preview(max_output_samples: usize) -> PreparedPreview {
        let mut engine = lovelace::AudioEngine::new(lovelace::audio::AudioConfig {
            sample_rate: SAMPLE_RATE as f64,
            block_size: PREVIEW_BLOCK_FRAMES,
            channels: CHANNELS as usize,
            max_voices: 16,
        });
        engine.schedule_oneshot(
            std::sync::Arc::new(lovelace::audio::SampleData {
                buffer: vec![0.5; PREVIEW_BLOCK_FRAMES * 4],
                channels: 1,
                sample_rate: SAMPLE_RATE,
                length_samples: PREVIEW_BLOCK_FRAMES * 4,
            }),
            0.0,
        );
        engine.prepare_scheduled_oneshots(120.0);
        PreparedPreview::from_audio_engine(engine, max_output_samples)
            .expect("prepare audio-region preview")
    }

    fn test_preview_mixer() -> (
        PreviewChannelSender<PreviewCmd>,
        PreviewMixer,
        PreviewReceiver<lovelace::AudioEngine>,
    ) {
        let (tx, rx) = crossbeam_channel::bounded(32);
        let (retire_tx, retire_rx) = crossbeam_channel::bounded(PREVIEW_RETIRED_CAPACITY);
        (tx, PreviewMixer::new(rx, retire_tx), retire_rx)
    }

    #[test]
    fn phrase_preview_offset_matches_uninterrupted_sustained_expression() {
        let mut session = crate::default_session();
        session.tracks.truncate(1);
        session.tracks[0].instrument = "sine(@pitch)".into();
        session.tracks[0].source_synth = None;
        session.tracks[0].clips = vec![crate::session::Clip {
            id: 1, length_bars: 1.0,
            notes: vec![crate::session::Note { pitch: 60, start_beats: 0.0,
                length_beats: 4.0, velocity: 0.8,
                attributes: [("vibrato_depth".into(), 0.4)].into_iter().collect(),
                ..Default::default() }], ..Default::default()
        }];
        let id = session.tracks[0].id;
        let start_beat = 0.137;
        let offset = (start_beat * 60.0 / session.bpm * SAMPLE_RATE as f64).round() as usize * CHANNELS as usize;
        let full = crate::prepare_preview_session(session.clone(), id, Some("phrase"), 0.0).unwrap();
        let seek = crate::prepare_preview_session(session, id, Some("phrase"), start_beat).unwrap();
        let mut continuous = PreviewGraph::new(1, 1, full);
        let mut output = vec![0.0; offset + 2048];
        continuous.mix_into(&mut output);
        let mut sought = PreviewGraph::new(1, 2, seek);
        let mut actual = vec![0.0; 2048];
        sought.mix_into(&mut actual);
        assert!(actual.iter().any(|sample| sample.abs() > 0.001));
        assert_eq!(actual, output[offset..]);
    }

    #[test]
    fn audio_preview_offset_preserves_samples_and_original_end() {
        let total = PREVIEW_BLOCK_SAMPLES * 2;
        let offset = PREVIEW_BLOCK_SAMPLES + 18;
        let mut continuous = PreviewGraph::new(1, 1, test_prepared_audio_preview(total));
        let mut expected = vec![0.0; total + 100];
        continuous.mix_into(&mut expected);
        let prepared = test_prepared_audio_preview(total).start_at_output_sample(offset);
        let mut sought = PreviewGraph::new(1, 2, prepared);
        let mut actual = vec![0.0; total + 100 - offset];
        sought.mix_into(&mut actual);
        assert_eq!(actual, expected[offset..]);
        assert!(sought.stopped);
        let prepared = test_prepared_audio_preview(total).start_at_output_sample(usize::MAX);
        let mut ended = PreviewGraph::new(1, 3, prepared);
        let mut silent = [0.0; 16];
        ended.mix_into(&mut silent);
        assert_eq!(silent, [0.0; 16]);
    }

    #[test]
    fn prepared_preview_keeps_pitch_addressed_kit_templates() {
        let mut engine = lovelace::AudioEngine::new(lovelace::audio::AudioConfig {
            sample_rate: SAMPLE_RATE as f64,
            block_size: PREVIEW_BLOCK_FRAMES,
            channels: CHANNELS as usize,
            max_voices: 16,
        });
        let _ = engine.schedule_note_full(
            36,
            0.8,
            0,
            256,
            lovelace::audio::Waveform::Triangle,
            Some((0.001, 0.05, 0.0, 0.08)),
            Some(7),
            Some((180.0, 45.0, 0.05)),
            None,
        );
        let _ = engine.schedule_note_full(
            38,
            0.8,
            0,
            256,
            lovelace::audio::Waveform::Saw,
            Some((0.001, 0.04, 0.0, 0.12)),
            Some(7),
            Some((500.0, 180.0, 0.02)),
            None,
        );

        let prepared = PreparedPreview::from_engine(engine).expect("prepare kit templates");
        assert!(prepared.fallback.is_none());
        assert_eq!(
            prepared.templates[36].unwrap().waveform,
            lovelace::audio::Waveform::Triangle
        );
        assert_eq!(
            prepared.templates[38].unwrap().waveform,
            lovelace::audio::Waveform::Saw
        );
        assert!(prepared.templates[42].is_none());
    }

    #[test]
    fn preview_mixer_renders_immediate_native_notes() {
        let (tx, mut mixer, _retire_rx) = test_preview_mixer();
        tx.send(PreviewCmd::PrepareRequested {
            client_id: 1,
            generation: 1,
        })
        .unwrap();
        tx.send(PreviewCmd::Swap {
            client_id: 1,
            generation: 1,
            prepared: test_prepared_preview(),
        })
        .unwrap();
        tx.send(PreviewCmd::SetSounding {
            client_id: 1,
            generation: 1,
            notes: PreviewNoteSet::from_notes(vec![PreviewNote {
                pitch: 69,
                velocity: 0.8,
                pan: 0.0,
            }])
            .unwrap(),
        })
        .unwrap();

        let mut output = [0.0; PREVIEW_BLOCK_SAMPLES];
        mixer.mix_into(&mut output);
        assert!(output.iter().any(|sample| sample.abs() > 1e-6));
    }

    #[test]
    fn preview_mixer_autoplays_bounds_and_cancels_audio_regions() {
        let (tx, mut mixer, _retire_rx) = test_preview_mixer();
        tx.send(PreviewCmd::PrepareRequested {
            client_id: 2,
            generation: 1,
        })
        .unwrap();
        tx.send(PreviewCmd::Swap {
            client_id: 2,
            generation: 1,
            prepared: test_prepared_audio_preview(PREVIEW_BLOCK_SAMPLES * 3),
        })
        .unwrap();

        let mut first = [0.0; PREVIEW_BLOCK_SAMPLES];
        mixer.mix_into(&mut first);
        assert!(
            first.iter().any(|sample| sample.abs() > 1e-6),
            "publishing an audio-region graph must start the real source"
        );

        tx.send(PreviewCmd::StopAll {
            client_id: 2,
            generation: 1,
        })
        .unwrap();
        let mut after_cancel = [0.0; PREVIEW_BLOCK_SAMPLES];
        mixer.mix_into(&mut after_cancel);
        assert!(
            after_cancel.iter().all(|sample| sample.abs() <= 1e-9),
            "Cancel must silence an autoplaying region at the next callback"
        );

        let mut bounded = PreviewGraph::new(
            3,
            1,
            test_prepared_audio_preview(PREVIEW_BLOCK_SAMPLES / 2),
        );
        let mut capped = [0.0; PREVIEW_BLOCK_SAMPLES];
        bounded.mix_into(&mut capped);
        assert!(capped[..PREVIEW_BLOCK_SAMPLES / 2]
            .iter()
            .any(|sample| sample.abs() > 1e-6));
        assert!(capped[PREVIEW_BLOCK_SAMPLES / 2..]
            .iter()
            .all(|sample| sample.abs() <= 1e-9));
    }

    #[test]
    fn preview_mixer_rejects_stale_graphs_and_keeps_clients_independent() {
        let (tx, mut mixer, _retire_rx) = test_preview_mixer();
        for client_id in [11, 22] {
            tx.send(PreviewCmd::PrepareRequested {
                client_id,
                generation: 2,
            })
            .unwrap();
            tx.send(PreviewCmd::Swap {
                client_id,
                generation: 1,
                prepared: test_prepared_preview(),
            })
            .unwrap();
            tx.send(PreviewCmd::Swap {
                client_id,
                generation: 2,
                prepared: test_prepared_preview(),
            })
            .unwrap();
        }
        let mut output = [0.0; PREVIEW_BLOCK_SAMPLES];
        mixer.mix_into(&mut output);
        assert_eq!(mixer.graphs.len(), 2);
        assert!(mixer.graphs.iter().all(|graph| graph.generation == 2));

        tx.send(PreviewCmd::Dispose {
            client_id: 11,
            generation: 2,
        })
        .unwrap();
        mixer.mix_into(&mut output);
        assert_eq!(mixer.graphs.len(), 1);
        assert_eq!(mixer.graphs[0].client_id, 22);
    }

    fn playing_shared(buffer: Vec<f32>) -> Shared {
        let s = Shared::default();
        *s.buffer.lock().unwrap() = Some(Arc::new(buffer));
        s.state.store(STATE_PLAYING, Ordering::Release);
        s
    }

    #[test]
    fn callback_without_loop_plays_through_then_stops() {
        let s = playing_shared(vec![1.0, 2.0, 3.0, 4.0]);
        let mut out = [9.0f32; 6];
        audio_callback(&s, &mut out);
        assert_eq!(out, [1.0, 2.0, 3.0, 4.0, 0.0, 0.0]);
        assert_eq!(s.state.load(Ordering::Acquire), STATE_STOPPED);
        assert_eq!(s.cursor.load(Ordering::Acquire), 0);
    }

    #[test]
    fn callback_loops_within_region() {
        // Loop region covers samples 2..6; ask for 10 samples starting at 0.
        let s = playing_shared(vec![0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0]);
        s.loop_start.store(2, Ordering::Release);
        s.loop_end.store(6, Ordering::Release);
        s.loop_enabled.store(true, Ordering::Release);
        let mut out = [0.0f32; 10];
        audio_callback(&s, &mut out);
        assert_eq!(out, [0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 2.0, 3.0, 4.0, 5.0]);
        assert_eq!(s.state.load(Ordering::Acquire), STATE_PLAYING);
        assert_eq!(s.cursor.load(Ordering::Acquire), 6);
        // Next block keeps looping.
        let mut out2 = [0.0f32; 4];
        audio_callback(&s, &mut out2);
        assert_eq!(out2, [2.0, 3.0, 4.0, 5.0]);
    }

    #[test]
    fn callback_ignores_empty_loop_region() {
        let s = playing_shared(vec![0.0, 1.0, 2.0, 3.0]);
        s.loop_start.store(2, Ordering::Release);
        s.loop_end.store(2, Ordering::Release); // empty
        s.loop_enabled.store(true, Ordering::Release);
        let mut out = [0.0f32; 6];
        audio_callback(&s, &mut out);
        assert_eq!(out, [0.0, 1.0, 2.0, 3.0, 0.0, 0.0]);
        assert_eq!(s.state.load(Ordering::Acquire), STATE_STOPPED);
    }

    #[test]
    fn callback_clamps_loop_end_to_buffer() {
        let s = playing_shared(vec![0.0, 1.0, 2.0, 3.0]);
        s.loop_start.store(1, Ordering::Release);
        s.loop_end.store(999, Ordering::Release); // past the buffer
        s.loop_enabled.store(true, Ordering::Release);
        let mut out = [0.0f32; 8];
        audio_callback(&s, &mut out);
        assert_eq!(out, [0.0, 1.0, 2.0, 3.0, 1.0, 2.0, 3.0, 1.0]);
        assert_eq!(s.state.load(Ordering::Acquire), STATE_PLAYING);
    }

    fn queue_swap(s: &Shared, buffer: Vec<f32>) {
        let cur = s.cursor.load(Ordering::Acquire);
        *s.pending.lock().unwrap() = Some(PendingSwap {
            buffer: Arc::new(buffer),
            cursor: cur,
            faded: 0,
            sample_rate: SAMPLE_RATE,
            channels: 1, // mono test buffers: one sample == one "frame"
        });
    }

    #[test]
    fn swap_preserves_position_and_commits_after_crossfade() {
        // Old buffer: all 1.0. New buffer: all -1.0. Both long enough that the
        // whole crossfade happens within one callback (XFADE_FRAMES frames).
        let n = XFADE_FRAMES + 100;
        let s = playing_shared(vec![1.0; n]);
        s.channels.store(1, Ordering::Release); // mono test buffers
        // Advance a bit so we can assert the position is preserved across swap.
        s.cursor.store(10, Ordering::Release);
        queue_swap(&s, vec![-1.0; n]);

        let mut out = vec![0.0f32; XFADE_FRAMES + 20];
        audio_callback(&s, &mut out);

        // First sample is essentially all old (g_new≈0), last samples all new.
        assert!((out[0] - 1.0).abs() < 1e-3, "fade should start on the old buffer");
        assert!(
            (out[XFADE_FRAMES + 10] - (-1.0)).abs() < 1e-6,
            "past the fade we should be fully on the new buffer"
        );

        // Equal-power invariant: at every step g_old^2 + g_new^2 == 1, and since
        // old==+1 and new==-1 the magnitude never exceeds 1 — i.e. no sample
        // jumps outside the crossfade envelope (no click/pop).
        for (i, &v) in out.iter().enumerate() {
            assert!(v.abs() <= 1.0 + 1e-6, "sample {i} = {v} exceeded envelope");
        }

        // The pending swap committed: the live buffer is now the new one and the
        // cursor advanced by exactly the block length from the preserved start.
        assert!(s.pending.lock().unwrap().is_none(), "swap should have committed");
        assert_eq!(s.cursor.load(Ordering::Acquire), 10 + out.len());
        assert_eq!(s.buffer.lock().unwrap().as_ref().unwrap()[0], -1.0);
        assert_eq!(s.state.load(Ordering::Acquire), STATE_PLAYING);
    }

    #[test]
    fn swap_is_continuous_no_discontinuity() {
        // Identical old and new buffers (a param-only re-render). The crossfade
        // of two identical signals must reproduce the signal exactly (equal-power
        // gains of a constant sum to that constant only approximately, so use a
        // constant signal where cos+sin scaling is checked against magnitude).
        let n = XFADE_FRAMES + 50;
        // Use a ramp so any positional jump would show as a step > 1 between
        // consecutive output samples.
        let ramp: Vec<f32> = (0..n).map(|i| (i as f32) / n as f32).collect();
        let s = playing_shared(ramp.clone());
        queue_swap(&s, ramp.clone());

        let mut out = vec![0.0f32; n];
        audio_callback(&s, &mut out);

        // Consecutive-sample delta stays tiny (the ramp step is 1/n) — no jump.
        let step = 1.0 / n as f32;
        for w in out.windows(2) {
            assert!(
                (w[1] - w[0]).abs() < step * 3.0,
                "unexpected discontinuity between {} and {}",
                w[0],
                w[1]
            );
        }
    }

    #[test]
    fn swap_preserves_loop_region_across_fade() {
        // Loop region 2..6. Queue a swap; after commit the loop must still wrap
        // at the same offsets (they are absolute, shared between buffers).
        let s = playing_shared(vec![0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0]);
        s.loop_start.store(2, Ordering::Release);
        s.loop_end.store(6, Ordering::Release);
        s.loop_enabled.store(true, Ordering::Release);
        s.channels.store(1, Ordering::Release);
        // New buffer identical values so we can read positions directly.
        queue_swap(&s, vec![0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0]);

        // Pull enough to force at least one wrap through the loop end.
        let mut out = vec![0.0f32; 12];
        audio_callback(&s, &mut out);

        // The loop offsets are unchanged.
        assert_eq!(s.loop_start.load(Ordering::Acquire), 2);
        assert_eq!(s.loop_end.load(Ordering::Acquire), 6);
        // Still playing (looping never falls off the end).
        assert_eq!(s.state.load(Ordering::Acquire), STATE_PLAYING);
        // Cursor stays within the loop region after wrapping.
        let cur = s.cursor.load(Ordering::Acquire);
        assert!((2..6).contains(&cur), "cursor {cur} left the loop region");
    }

    #[test]
    fn swap_falls_back_to_load_when_stopped() {
        // Not playing: a swap should not leave a pending crossfade dangling for
        // the next play; the control-thread path handles that, but assert the
        // callback ignores a pending entry cleanly if one somehow exists while
        // stopped (defensive — state gate returns before touching pending).
        let s = Shared::default();
        *s.buffer.lock().unwrap() = Some(Arc::new(vec![1.0, 2.0]));
        s.state.store(STATE_STOPPED, Ordering::Release);
        queue_swap(&s, vec![9.0, 9.0]);
        let mut out = [7.0f32; 4];
        audio_callback(&s, &mut out);
        assert_eq!(out, [0.0; 4], "stopped output is silence");
        // Pending is untouched (still queued); commit only happens while playing.
        assert!(s.pending.lock().unwrap().is_some());
    }

    #[test]
    fn begin_stream_publishes_empty_prefix_before_immediate_seek() {
        let (tx, rx) = std::sync::mpsc::channel();
        let (preview_tx, _preview_rx) = crossbeam_channel::bounded(4);
        let engine = AudioEngine {
            cmd: Mutex::new(tx), preview: PreviewSender(preview_tx),
            render_generation: Arc::new(AtomicU64::new(0)),
        };
        let handle = engine.begin_stream().unwrap();
        engine.seek(8000).unwrap();
        match rx.try_recv().unwrap() {
            Cmd::LoadAndPlay { buffer, filling, .. } => {
                assert!(buffer.is_empty(), "old audio must be replaced before seeking");
                assert!(filling, "future seek must see an unfinished stream");
            }
            _ => panic!("stream initialization must precede seek"),
        }
        assert!(matches!(rx.try_recv().unwrap(), Cmd::Seek(8000)));
        handle.start(vec![0.1; 100]).unwrap();
        assert!(matches!(rx.try_recv().unwrap(), Cmd::LoadAndPlay { filling: true, .. }));
        assert_eq!(bounded_transport_cursor(8000, Some(100), true), 8000);
    }

    #[test]
    fn streaming_seek_waits_for_requested_position_and_stops_past_completed_end() {
        let s = playing_shared(vec![1.0, 2.0, 3.0, 4.0]);
        s.filling.store(true, Ordering::Release);
        s.cursor.store(bounded_transport_cursor(8, Some(4), true), Ordering::Release);
        let mut output = [9.0; 2];
        audio_callback(&s, &mut output);
        assert_eq!(output, [0.0; 2]);
        assert_eq!(s.cursor.load(Ordering::Acquire), 8);
        assert_eq!(s.state.load(Ordering::Acquire), STATE_PLAYING);
        *s.buffer.lock().unwrap() = Some(Arc::new((1..=12).map(|value| value as f32).collect()));
        audio_callback(&s, &mut output);
        assert_eq!(output, [9.0, 10.0]);
        s.cursor.store(bounded_transport_cursor(100, Some(12), true), Ordering::Release);
        s.filling.store(false, Ordering::Release);
        audio_callback(&s, &mut output);
        assert_eq!(output, [0.0; 2]);
        assert_eq!(s.state.load(Ordering::Acquire), STATE_STOPPED);
        assert_eq!(bounded_transport_cursor(100, Some(12), false), 12);
    }

    #[test]
    fn filling_underrun_waits_instead_of_stopping() {
        // Streaming: buffer has only 4 samples but the fill is still in progress.
        // Asking for 6 must play the 4, emit silence for the rest, and stay
        // PLAYING with the cursor parked at the frontier (not reset to 0).
        let s = playing_shared(vec![1.0, 2.0, 3.0, 4.0]);
        s.filling.store(true, Ordering::Release);
        let mut out = [9.0f32; 6];
        audio_callback(&s, &mut out);
        assert_eq!(out, [1.0, 2.0, 3.0, 4.0, 0.0, 0.0]);
        assert_eq!(s.state.load(Ordering::Acquire), STATE_PLAYING, "must not stop mid-fill");
        assert_eq!(s.cursor.load(Ordering::Acquire), 4, "cursor parked at frontier");

        // The buffer grows (identical prefix, more appended) and the fill ends.
        *s.buffer.lock().unwrap() = Some(Arc::new(vec![1.0, 2.0, 3.0, 4.0, 5.0, 6.0]));
        s.filling.store(false, Ordering::Release);
        let mut out2 = [0.0f32; 4];
        audio_callback(&s, &mut out2);
        // Resumes seamlessly at sample 4, plays 5,6, then genuinely ends.
        assert_eq!(out2, [5.0, 6.0, 0.0, 0.0]);
        assert_eq!(s.state.load(Ordering::Acquire), STATE_STOPPED, "ends once fill is done");
    }

    // ---- ChunkAccumulator (streaming-chunk driver) ----------------------------

    #[derive(Default)]
    struct MockSink {
        current: std::cell::Cell<bool>,
        started: std::cell::RefCell<Vec<Vec<f32>>>,
        extended: std::cell::RefCell<Vec<Vec<f32>>>,
        ended: std::cell::Cell<bool>,
    }
    impl MockSink {
        fn new() -> Self {
            let s = Self::default();
            s.current.set(true);
            s
        }
    }
    impl ChunkSink for MockSink {
        fn is_current(&self) -> bool {
            self.current.get()
        }
        fn start(&self, samples: Vec<f32>) -> Result<(), String> {
            self.started.borrow_mut().push(samples);
            Ok(())
        }
        fn extend(&self, samples: Vec<f32>) -> Result<(), String> {
            self.extended.borrow_mut().push(samples);
            Ok(())
        }
        fn end(&self) -> Result<(), String> {
            self.ended.set(true);
            Ok(())
        }
    }

    #[test]
    fn chunk_accumulator_starts_then_extends_and_ends() {
        // chunk = 4 samples. Feed blocks of 3; the first full chunk starts, later
        // chunks extend. Snapshots are *cumulative* (each contains all prior
        // samples as a prefix) because `Cmd::ExtendBuffer` replaces the live
        // buffer wholesale — so every start/extend buffer must be a prefix of the
        // next, and the final one must be the complete render.
        let sink = MockSink::new();
        let mut acc = ChunkAccumulator::new(4);
        let blocks: Vec<Vec<f32>> = vec![
            vec![1.0, 2.0, 3.0],
            vec![4.0, 5.0, 6.0],
            vec![7.0, 8.0, 9.0],
        ];
        for b in &blocks {
            assert!(acc.push(b, &sink));
        }
        assert!(acc.finish(&sink));

        let started = sink.started.borrow().clone();
        let extended = sink.extended.borrow().clone();
        assert_eq!(started.len(), 1, "exactly one start");
        // Every delivered buffer is a prefix of the one after it (prefix-seamless).
        let delivered: Vec<Vec<f32>> = started.iter().chain(extended.iter()).cloned().collect();
        for pair in delivered.windows(2) {
            assert!(
                pair[1].starts_with(&pair[0]),
                "each snapshot must extend the previous as a prefix: {:?} !⊑ {:?}",
                pair[0],
                pair[1]
            );
        }
        // The last delivered buffer is the full render.
        assert_eq!(
            delivered.last().unwrap(),
            &vec![1., 2., 3., 4., 5., 6., 7., 8., 9.],
            "final snapshot is the complete stream"
        );
        assert!(sink.ended.get(), "fill signalled complete");
    }

    #[test]
    fn chunk_accumulator_short_render_still_starts() {
        // A render smaller than one chunk must still start playback on finish.
        let sink = MockSink::new();
        let mut acc = ChunkAccumulator::new(1024);
        assert!(acc.push(&[1.0, 2.0], &sink));
        assert!(acc.finish(&sink));
        assert_eq!(sink.started.borrow().len(), 1);
        assert_eq!(sink.started.borrow()[0], vec![1.0, 2.0]);
        assert!(sink.ended.get());
    }

    #[test]
    fn chunk_accumulator_cancels_when_superseded() {
        // Once the sink reports stale, push returns false (render should stop)
        // and finish must NOT emit start/extend/end — the new stream owns state.
        let sink = MockSink::new();
        let mut acc = ChunkAccumulator::new(4);
        assert!(acc.push(&[1.0, 2.0], &sink));
        sink.current.set(false); // superseded by a newer play/stop/swap
        assert!(!acc.push(&[3.0, 4.0, 5.0], &sink), "push should request cancel");
        assert!(!acc.finish(&sink), "finish should be a no-op when superseded");
        assert!(sink.started.borrow().is_empty());
        assert!(sink.extended.borrow().is_empty());
        assert!(!sink.ended.get(), "must not clear the newer stream's fill flag");
    }

    /// A sink that mirrors the *real engine command handling* (`Cmd::LoadAndPlay`
    /// / `Cmd::ExtendBuffer` / `Cmd::EndFill`) against a `Shared`, so a test can
    /// drive the accumulator exactly like `stream_render` does and then drain the
    /// audio callback. This is the coupling the original sprint-582 tests skipped:
    /// they asserted the accumulator's *emitted chunks concatenate*, but never fed
    /// them through `ExtendBuffer`, which replaces (not appends) the live buffer.
    struct ReplaceSink {
        shared: Arc<Shared>,
    }
    impl ChunkSink for ReplaceSink {
        fn is_current(&self) -> bool {
            true
        }
        fn start(&self, samples: Vec<f32>) -> Result<(), String> {
            // Mirror Cmd::LoadAndPlay { filling: true }.
            let new_len = samples.len();
            *self.shared.buffer.lock().unwrap() = Some(Arc::new(samples));
            self.shared.filling.store(true, Ordering::Release);
            let cur = bounded_transport_cursor(self.shared.cursor.load(Ordering::Acquire), Some(new_len), true);
            self.shared.cursor.store(cur, Ordering::Release);
            self.shared.state.store(STATE_PLAYING, Ordering::Release);
            Ok(())
        }
        fn extend(&self, samples: Vec<f32>) -> Result<(), String> {
            // Mirror Cmd::ExtendBuffer (ignored once stopped).
            if self.shared.state.load(Ordering::Acquire) != STATE_STOPPED {
                *self.shared.buffer.lock().unwrap() = Some(Arc::new(samples));
            }
            Ok(())
        }
        fn end(&self) -> Result<(), String> {
            self.shared.filling.store(false, Ordering::Release);
            Ok(())
        }
    }

    /// Drive the accumulator through the *engine's* buffer semantics and drain the
    /// callback: the samples that actually reach the output must reconstruct the
    /// full input stream. Reproduces the sprint-582 regression — with delta
    /// chunks + a replacing `ExtendBuffer`, the callback plays the first chunk,
    /// then garbage (each later chunk overwrites the buffer at index 0 while the
    /// cursor keeps advancing), then stops early.
    #[test]
    fn accumulator_over_engine_semantics_reconstructs_full_stream() {
        // 40 interleaved samples (20 frames), chunk = 8 samples, blocks of 4.
        let full: Vec<f32> = (1..=40).map(|i| i as f32).collect();
        let shared = Arc::new(Shared::default());
        let sink = ReplaceSink {
            shared: shared.clone(),
        };
        let mut acc = ChunkAccumulator::new(8);
        for block in full.chunks(4) {
            assert!(acc.push(block, &sink));
        }
        assert!(acc.finish(&sink));

        // Drain the callback in small blocks until playback stops, collecting the
        // non-underrun output. Because the fill has ended, the callback stops at
        // the true end; everything it emitted before stopping is the "played"
        // stream and must equal `full`.
        let mut played = Vec::new();
        for _ in 0..200 {
            if shared.state.load(Ordering::Acquire) != STATE_PLAYING {
                break;
            }
            let before = shared.cursor.load(Ordering::Acquire);
            let mut out = [0.0f32; 4];
            audio_callback(&shared, &mut out);
            let after = shared.cursor.load(Ordering::Acquire);
            // Only keep samples actually advanced past (ignore trailing silence /
            // reset-to-0 on stop).
            let advanced = after.saturating_sub(before);
            for &v in out.iter().take(advanced) {
                played.push(v);
            }
            if after < before {
                // cursor reset to 0 ⇒ genuine stop this block; stop draining.
                break;
            }
        }
        assert_eq!(played, full, "played stream must reconstruct the full render");
    }

    /// End-to-end: drive the *real runtime render* through the accumulator and the
    /// engine's replace semantics exactly as `stream_render` does, then assert the
    /// reconstructed live buffer is bit-identical to the one-shot full render. This
    /// is the guarantee the sprint doc claimed ("no seam") but never actually
    /// exercised through `ExtendBuffer`.
    #[test]
    fn streamed_render_reconstructs_oneshot_render_bit_identical() {
        let src = "synth S = sine(440hz)\n\
                   pattern p { A4:1 C5:1 E5:1 }\n\
                   track t { S plays p }\n\
                   section m { t }\n\
                   song s { section m { t } }\n\
                   play(s)\n";
        let base = std::env::temp_dir();
        let cfg = lovelace::RenderConfig {
            sample_rate: SAMPLE_RATE as f64,
            duration_seconds: 4.0,
            channels: CHANNELS as usize,
            rng_seed: Some(1),
        };

        // One-shot reference.
        let oneshot =
            lovelace::render_to_samples_with_base(src, base.clone(), &cfg).expect("oneshot render");

        // Streamed path: same chunk size as `stream_render`.
        let chunk_samples =
            (crate::STREAM_CHUNK_SECS * SAMPLE_RATE as f64) as usize * CHANNELS as usize;
        let shared = Arc::new(Shared::default());
        let sink = ReplaceSink {
            shared: shared.clone(),
        };
        let mut acc = ChunkAccumulator::new(chunk_samples);
        lovelace::render_to_blocks_with_base(src, base, &cfg, true, |block| acc.push(block, &sink))
            .expect("streamed render");
        acc.finish(&sink);

        let live = shared.buffer.lock().unwrap().as_ref().unwrap().clone();
        assert!(!shared.filling.load(Ordering::Acquire), "fill flag cleared");
        assert_eq!(live.len(), oneshot.len(), "streamed length matches one-shot");
        assert_eq!(&live[..], &oneshot[..], "streamed buffer bit-identical to one-shot");
    }

    #[test]
    fn callback_loop_disabled_falls_through() {
        let s = playing_shared(vec![0.0, 1.0, 2.0, 3.0]);
        s.loop_start.store(1, Ordering::Release);
        s.loop_end.store(3, Ordering::Release);
        s.loop_enabled.store(false, Ordering::Release); // region set but off
        let mut out = [0.0f32; 6];
        audio_callback(&s, &mut out);
        assert_eq!(out, [0.0, 1.0, 2.0, 3.0, 0.0, 0.0]);
        assert_eq!(s.state.load(Ordering::Acquire), STATE_STOPPED);
    }
}

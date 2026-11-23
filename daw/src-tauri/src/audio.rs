use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicU8, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use crossbeam_channel::{
    Receiver as PreviewReceiver, Sender as PreviewChannelSender,
    TryRecvError as PreviewTryRecvError, TrySendError as PreviewTrySendError,
};
use serde::Serialize;
use tauri::{AppHandle, Emitter};

use crate::audio_device::{AudioSettings, AudioStatus, OutputDevice, ResolvedOutput};
use crate::cpu_meter::{CpuMeter, CpuWindow};
use crate::live::{GainReader, LiveGain, Load, LivePlayer, LoopRegion, Retired, SongCache};
use crate::mixdown::MixView;
use crate::loudness::{finite, LoudnessMeter};
use crate::monitor::{MonitorBus, MonitorReader, SpscRing};
use crate::resample::OutputStage;

const STATE_STOPPED: u8 = 0;
const STATE_PAUSED: u8 = 1;
const STATE_PLAYING: u8 = 2;

/// What the transport plays: a plain buffer (an auditioned `.lace` file) or
/// the song, mixed live from stems.
const SOURCE_BUFFER: u8 = 0;
const SOURCE_SONG: u8 = 1;

const POSITION_HZ: u64 = 30;
const POSITION_INTERVAL_MS: u64 = 1000 / POSITION_HZ;
/// Loudness events go out on every third position tick, ten times a second.
const LOUDNESS_EVERY_TICKS: u64 = 3;
/// Room for the output the reporting thread has not measured yet: about
/// 0.7 s of stereo at 44.1 kHz. A block that does not fit is left out of the
/// measurement, and playback never waits for room.
const LOUDNESS_TAP_CAPACITY: usize = 1 << 16;

/// The rate Lovelace mixes at. The output converts it to the device's rate.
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
    /// Semitones added to every live note, matching the track's transpose.
    transpose: i32,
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
            transpose: 0,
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
            transpose: 0,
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

    /// Live notes sound `semitones` away from the pitch they are sent with.
    pub fn with_transpose(mut self, semitones: i32) -> Self {
        self.transpose = semitones;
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
            transpose: 0,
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
    transpose: i32,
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
            transpose: prepared.transpose,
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
                    let sounding = (i32::from(note.pitch) + self.transpose).clamp(0, 127) as u8;
                    let Some(template) = self.templates[sounding as usize].or(self.fallback) else {
                        continue;
                    };
                    let velocity = note.velocity;
                    let pan = note.pan;
                    let handle = self
                        .engine
                        .note_on_now(sounding, velocity, pan, template);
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
                                transpose: prepared.transpose,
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
    /// The newest command number the control thread has run. Each transport
    /// command takes a number from the engine when it is received, and its
    /// reply carries that number, so the frontend can tell which of its
    /// commands this state already reflects.
    pub serial: u64,
    /// True when the song stopped at its end by itself, until the next Stop or
    /// start runs.
    pub ended: bool,
}

/// Output level (peak, linear 0..1) for the L/R channels, with VU-style decay.
#[derive(Clone, Copy, Debug, Serialize)]
pub struct LevelEvent {
    pub l: f32,
    pub r: f32,
}

/// Loudness of the master output after BS.1770-4, in LUFS. `null` is silence.
#[derive(Clone, Copy, Debug, Serialize, PartialEq)]
pub struct LoudnessEvent {
    /// The last 400 ms.
    pub momentary_lufs: Option<f64>,
    /// The last 3 s.
    pub short_term_lufs: Option<f64>,
}

/// Per-callback decay applied to the held peak so the meter falls back smoothly.
const LEVEL_DECAY: f32 = 0.82;

struct Shared {
    buffer: Mutex<Option<Arc<Vec<f32>>>>,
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
    /// Every block of the final output, for the loudness meter. The audio
    /// callback pushes whole blocks, the position thread measures them.
    loudness_tap: SpscRing,
    /// `SOURCE_BUFFER` or `SOURCE_SONG`.
    source: AtomicU8,
    /// Bumped by every seek and stop, so the song player knows to jump to
    /// `cursor` instead of continuing from its own position.
    seek_gen: AtomicU64,
    /// The song's length in interleaved samples, once every stem compiled.
    song_total: AtomicUsize,
    /// A song has been handed to the player and can be resumed.
    song_loaded: AtomicBool,
    /// Held post-fader peak of each strip of the playing mixer, in strip
    /// order. Written by the callback when the lock is free, read by the
    /// position thread.
    strip_levels: Mutex<HeldLevels>,
    /// The number of the mixer last prepared and the track id of each of its
    /// strips. Set by the control thread when a song loads.
    strip_ids: Mutex<(u64, Vec<u32>)>,
    /// Held peak of each bus of the playing mixer. Written by the callback
    /// when the lock is free, read by the position thread.
    bus_levels: Mutex<HeldLevels>,
    /// The number of the mixer last prepared and the bus id of each of its
    /// buses. Set by the control thread when a song loads.
    bus_ids: Mutex<(u64, Vec<Option<u32>>)>,
    /// Where the gain-reduction readings of the loaded song come from. Set
    /// when a song loads, read by the position thread. The audio callback
    /// never touches it.
    gain: Mutex<Option<Arc<LiveGain>>>,
    /// The newest command number run so far. See `StateEvent::serial`.
    last_serial: AtomicU64,
    /// The newest number of a Stop or a Pause run so far. A start numbered
    /// below it was overtaken.
    last_silence: AtomicU64,
    /// The song stopped at its end by itself. See `StateEvent::ended`.
    ended: AtomicBool,
    /// The rate the output device runs at.
    output_rate: AtomicU32,
    /// How long the audio callback takes, for the CPU meter.
    cpu: CpuMeter,
    /// Set by the stream's error callback when the output stopped working.
    output_lost: AtomicBool,
    /// The output that plays and what the Audio dialog shows about it.
    status: Mutex<AudioStatus>,
}

impl Default for Shared {
    fn default() -> Self {
        Self {
            buffer: Mutex::new(None),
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
            loudness_tap: SpscRing::with_capacity(LOUDNESS_TAP_CAPACITY),
            source: AtomicU8::new(SOURCE_BUFFER),
            seek_gen: AtomicU64::new(0),
            song_total: AtomicUsize::new(0),
            song_loaded: AtomicBool::new(false),
            strip_levels: Mutex::new(HeldLevels::default()),
            strip_ids: Mutex::new((0, Vec::new())),
            bus_levels: Mutex::new(HeldLevels::default()),
            bus_ids: Mutex::new((0, Vec::new())),
            gain: Mutex::new(None),
            last_serial: AtomicU64::new(0),
            last_silence: AtomicU64::new(0),
            ended: AtomicBool::new(false),
            output_rate: AtomicU32::new(SAMPLE_RATE),
            cpu: CpuMeter::default(),
            output_lost: AtomicBool::new(false),
            status: Mutex::new(AudioStatus::default()),
        }
    }
}

enum Cmd {
    LoadAndPlay {
        buffer: Arc<Vec<f32>>,
        sample_rate: u32,
        channels: u16,
        serial: u64,
    },
    Resume { serial: u64 },
    Pause { serial: u64 },
    Stop { serial: u64 },
    Seek { pos: usize, serial: u64 },
    SetLoop {
        enabled: bool,
        start: usize,
        end: usize,
    },
    /// The song player received a song; play it from the current cursor.
    /// `only_if_playing` is set for a re-render of the playing song, which must
    /// not start a song that has stopped meanwhile.
    PlaySong { serial: u64, only_if_playing: bool },
    /// Open the output these settings choose, keeping the song and the playhead.
    Output(AudioSettings),
}

/// Messages for the song player inside the audio callback.
enum SongMsg {
    Load(Box<Load>),
    SetMix(Box<crate::live::MixSettings>),
    /// Effect values for the mixer with this number to glide to.
    Effects(u64, Vec<crate::mixdown::ParamChange>),
}

/// The messages that bring a new mixer setting to the song player.
fn mix_messages(update: crate::live::MixUpdate) -> Vec<SongMsg> {
    let mut messages = vec![SongMsg::SetMix(Box::new(crate::live::MixSettings { strips: update.strips, master: update.master }))];
    if !update.glides.is_empty() {
        messages.push(SongMsg::Effects(update.mixer_number, update.glides));
    }
    if let Some(load) = update.load {
        messages.push(SongMsg::Load(Box::new(load)));
    }
    messages
}

/// One stereo level per track, emitted with the master level while playing.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct TrackLevel {
    pub track_id: u32,
    pub l: f32,
    pub r: f32,
}

/// One stereo level per bus, after its effects and its level in the master
/// mix, emitted with the track levels while playing.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct BusLevel {
    pub bus_id: u32,
    pub l: f32,
    pub r: f32,
}

/// The held peak of each bus of one mixer, in the order of its bus names.
#[derive(Debug, Default)]
struct HeldLevels {
    mixer_number: u64,
    levels: Vec<[f32; 2]>,
}

impl HeldLevels {
    /// Fall by `LEVEL_DECAY` and rise to the peaks of the newest block. The
    /// readings of another mixer are dropped, because its strips and buses
    /// differ. It allocates only when there are more than the control thread
    /// reserved room for.
    fn hold(&mut self, mixer_number: u64, peaks: &[[f32; 2]]) {
        if mixer_number != self.mixer_number {
            self.mixer_number = mixer_number;
            self.levels.clear();
        }
        self.levels.resize(peaks.len(), [0.0; 2]);
        for (h, p) in self.levels.iter_mut().zip(peaks) {
            h[0] = (h[0] * LEVEL_DECAY).max(p[0]).min(2.0);
            h[1] = (h[1] * LEVEL_DECAY).max(p[1]).min(2.0);
        }
    }

    /// The levels by bus id. Empty while the callback still plays a mixer
    /// older than `ids`.
    fn by_id(&self, (mixer_number, ids): (u64, &[Option<u32>])) -> Vec<BusLevel> {
        if mixer_number != self.mixer_number {
            return Vec::new();
        }
        ids.iter()
            .zip(&self.levels)
            .filter_map(|(id, l)| id.map(|bus_id| BusLevel { bus_id, l: l[0], r: l[1] }))
            .collect()
    }

    /// The levels by track id. Empty while the callback still plays a mixer
    /// older than `ids`.
    fn by_track(&self, (mixer_number, ids): (u64, &[u32])) -> Vec<TrackLevel> {
        if mixer_number != self.mixer_number {
            return Vec::new();
        }
        ids.iter().zip(&self.levels).map(|(&track_id, l)| TrackLevel { track_id, l: l[0], r: l[1] }).collect()
    }
}

/// The control thread's queue, and the numbers of the transport commands.
/// One counter hands out the numbers, so a command received later always has
/// a higher number, whichever frontend sent it. A command that is numbered
/// and sent under the same lock reaches the queue in the order of its number.
struct CommandQueue {
    tx: Sender<Cmd>,
    issued: u64,
}

impl CommandQueue {
    fn new(tx: Sender<Cmd>) -> Self {
        Self { tx, issued: 0 }
    }

    /// The number of a command that is sent later, after its song renders.
    fn number(&mut self) -> u64 {
        self.issued += 1;
        self.issued
    }

    /// Queues `cmd`, which carries `serial` from `number`. A number this
    /// queue never handed out is refused, so it cannot hide later events.
    fn send_reserved(&self, serial: u64, cmd: Cmd) -> Result<(), String> {
        if serial == 0 || serial > self.issued {
            return Err(format!("command number {serial} was not reserved"));
        }
        self.send(cmd)
    }

    fn send(&self, cmd: Cmd) -> Result<(), String> {
        self.tx.send(cmd).map_err(|e| format!("cmd send: {e}"))
    }

    fn send_numbered(&mut self, cmd: impl FnOnce(u64) -> Cmd) -> Result<u64, String> {
        let serial = self.number();
        self.send(cmd(serial))?;
        Ok(serial)
    }
}

pub struct AudioEngine {
    cmd: Mutex<CommandQueue>,
    preview: PreviewSender,
    /// Song messages for the callback's player. Unbounded: a load carries a
    /// compiled mixer, which must never be dropped for want of room.
    song: crossbeam_channel::Sender<SongMsg>,
    /// Stems and mix program of the song last handed to the player.
    cache: Mutex<SongCache>,
    shared: Arc<Shared>,
    /// Where the Audio settings are kept.
    settings_dir: Option<std::path::PathBuf>,
}

impl AudioEngine {
    /// Starts the engine on the output `settings_dir` keeps, or on the system
    /// output when it keeps none.
    pub fn new(app: AppHandle, monitor: Arc<MonitorBus>, settings_dir: Option<std::path::PathBuf>) -> Result<Self, String> {
        let shared = Arc::new(Shared::default());
        let settings = settings_dir.as_deref().map(AudioSettings::load).unwrap_or_default();
        if let Ok(mut status) = shared.status.lock() {
            status.settings = settings.clone();
            status.mix_rate = SAMPLE_RATE;
        }
        let (tx, rx) = mpsc::channel::<Cmd>();
        // Preview control is intentionally bounded: pointer scrubbing can emit
        // faster than an overloaded device callback drains, and an unbounded
        // queue would turn input latency into steadily-growing memory usage.
        let (preview_tx, preview_rx) = crossbeam_channel::bounded::<PreviewCmd>(256);
        let (song_tx, song_rx) = crossbeam_channel::unbounded::<SongMsg>();

        let ctrl_shared = shared.clone();
        let ctrl_app = app.clone();
        std::thread::spawn(move || {
            if let Err(e) = audio_control_loop(rx, preview_rx, song_rx, ctrl_shared, ctrl_app.clone(), monitor, settings) {
                let _ = ctrl_app.emit("transport://error", e);
            }
        });

        let pos_app = app.clone();
        let pos_shared = shared.clone();
        std::thread::spawn(move || {
            position_loop(pos_shared, pos_app);
        });

        Ok(Self {
            cmd: Mutex::new(CommandQueue::new(tx)),
            preview: PreviewSender(preview_tx),
            song: song_tx,
            cache: Mutex::new(SongCache::default()),
            shared,
            settings_dir,
        })
    }

    /// The output that plays, and the settings it was opened with.
    pub fn audio_status(&self) -> AudioStatus {
        self.shared.status.lock().map(|s| s.clone()).unwrap_or_default()
    }

    /// Keeps `settings` and opens the output they choose. The song and the
    /// playhead stay as they are.
    pub fn set_audio_settings(&self, settings: AudioSettings) -> Result<(), String> {
        if let Some(dir) = &self.settings_dir {
            settings.save(dir)?;
        }
        self.send(Cmd::Output(settings))
    }

    /// Hand `session` to the song player. Stems and the mix program that did
    /// not change are reused; changed stems render on background threads.
    ///
    /// With `live_update`, playback carries on: a changed stem keeps playing
    /// until its re-render reaches the playhead, then crossfades. Without it
    /// the song waits for a start from the control thread.
    fn load_song(
        &self,
        session: &crate::session::Session,
        metronome: bool,
        live_update: bool,
        on_error: crate::live::Report,
    ) -> Result<(), String> {
        let mut cache = self.cache.lock().map_err(|e| format!("song cache: {e}"))?;
        let load = cache.prepare(
            session,
            metronome,
            &crate::plugins::plugins_dir(),
            live_update,
            &mut |job| {
                std::thread::spawn(job);
            },
            on_error,
        )?;
        self.publish_ids(&cache);
        self.song
            .send(SongMsg::Load(Box::new(load)))
            .map_err(|e| format!("song send: {e}"))
    }

    /// Tell the level meters and the gain readings which strips, buses and
    /// meters the song `cache` last prepared has.
    fn publish_ids(&self, cache: &crate::live::SongCache) {
        let strip_ids = cache.strip_ids().to_vec();
        let (mixer_number, bus_ids) = cache.bus_ids();
        // Room for every strip and bus, so the callback never grows a list.
        if let Ok(mut held) = self.shared.strip_levels.lock() {
            let more = strip_ids.len().saturating_sub(held.levels.len());
            held.levels.reserve(more);
        }
        if let Ok(mut held) = self.shared.bus_levels.lock() {
            let more = bus_ids.len().saturating_sub(held.levels.len());
            held.levels.reserve(more);
        }
        if let Ok(mut ids) = self.shared.strip_ids.lock() {
            *ids = (mixer_number, strip_ids);
        }
        if let Ok(mut ids) = self.shared.bus_ids.lock() {
            *ids = (mixer_number, bus_ids.to_vec());
        }
        if let Ok(mut gain) = self.shared.gain.lock() {
            *gain = Some(cache.gain());
        }
    }

    /// Reserves the number of a start that is sent later, after a render.
    /// `transport_reserve` calls this. It is not `async`, so Tauri runs it when
    /// its message arrives, in order with the other commands that are not
    /// `async`: a Stop sent after the reserve has a higher number, and the
    /// render's start is overtaken by it.
    pub fn number(&self) -> Result<u64, String> {
        Ok(self.cmd.lock().map_err(|e| format!("cmd lock: {e}"))?.number())
    }

    /// Hand `session` to the song player and start it from the cursor, waiting
    /// for any stem that has not reached it yet. `serial` is the number the
    /// page reserved for this Play. `only_if_playing` marks a re-render of
    /// the playing song, which does not start a song that stopped meanwhile.
    pub fn play_song(
        &self,
        session: &crate::session::Session,
        metronome: bool,
        on_error: crate::live::Report,
        serial: u64,
        only_if_playing: bool,
    ) -> Result<(), String> {
        self.load_song(session, metronome, false, on_error)?;
        self.cmd
            .lock()
            .map_err(|e| format!("cmd lock: {e}"))?
            .send_reserved(serial, Cmd::PlaySong { serial, only_if_playing })
    }

    /// Bring an edit into the song while it keeps playing. It starts nothing,
    /// so it needs no number.
    pub fn swap_song(
        &self,
        session: &crate::session::Session,
        metronome: bool,
        on_error: crate::live::Report,
    ) -> Result<(), String> {
        self.load_song(session, metronome, true, on_error)
    }

    /// Apply new fader, pan, mute, solo and master settings to the song that
    /// is loaded, and the effect chains of `view`. A fader or a value the
    /// effect can glide to is heard within one block plus the ramp or the
    /// glide. Any other effect edit brings a new mixer, which fades in over
    /// the playing one and keeps its tails.
    pub fn set_mix(&self, view: &MixView, on_error: crate::live::Report) -> Result<(), String> {
        let mut cache = self.cache.lock().map_err(|e| format!("song cache: {e}"))?;
        let update = cache.set_mix(
            view,
            &crate::plugins::plugins_dir(),
            &mut |job| {
                std::thread::spawn(job);
            },
            on_error,
        )?;
        if update.load.is_some() {
            self.publish_ids(&cache);
        }
        // The cache stays locked until the messages are sent, so two edits
        // reach the player in the order their mixers were numbered.
        for msg in mix_messages(update) {
            self.song.send(msg).map_err(|e| format!("mix send: {e}"))?;
        }
        drop(cache);
        Ok(())
    }

    pub fn preview_sender(&self) -> PreviewSender {
        self.preview.clone()
    }

    fn send(&self, cmd: Cmd) -> Result<(), String> {
        self.cmd.lock().map_err(|e| format!("cmd lock: {e}"))?.send(cmd)
    }

    /// Numbers `cmd` and queues it. Returns its number.
    fn send_numbered(&self, cmd: impl FnOnce(u64) -> Cmd) -> Result<u64, String> {
        self.cmd.lock().map_err(|e| format!("cmd lock: {e}"))?.send_numbered(cmd)
    }

    /// Plays `samples`, numbered `serial` from `number`.
    pub fn load_and_play(
        &self,
        samples: Vec<f32>,
        sample_rate: u32,
        channels: u16,
        serial: u64,
    ) -> Result<(), String> {
        let cmd = Cmd::LoadAndPlay {
            buffer: Arc::new(samples),
            sample_rate,
            channels,
            serial,
        };
        self.cmd.lock().map_err(|e| format!("cmd lock: {e}"))?.send_reserved(serial, cmd)
    }

    pub fn resume(&self) -> Result<u64, String> {
        self.send_numbered(|serial| Cmd::Resume { serial })
    }

    pub fn pause(&self) -> Result<u64, String> {
        self.send_numbered(|serial| Cmd::Pause { serial })
    }

    pub fn stop(&self) -> Result<u64, String> {
        self.send_numbered(|serial| Cmd::Stop { serial })
    }

    pub fn seek(&self, samples: usize) -> Result<u64, String> {
        self.send_numbered(|serial| Cmd::Seek { pos: samples, serial })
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
    song_rx: crossbeam_channel::Receiver<SongMsg>,
    shared: Arc<Shared>,
    app: AppHandle,
    monitor: Arc<MonitorBus>,
    settings: AudioSettings,
) -> Result<(), String> {
    // Graph destruction and plugin unloads are not callback-safe. A bounded
    // handoff lets the callback relinquish obsolete graphs without blocking;
    // backpressure simply defers the swap/dispose command to the next block.
    let (retire_tx, retire_rx) = crossbeam_channel::bounded(PREVIEW_RETIRED_CAPACITY);
    std::thread::spawn(move || while retire_rx.recv().is_ok() {});
    // Old mixers and stems are dropped on this thread, never in the callback.
    let (song_retire_tx, song_retire_rx) = song_retire_channel();
    std::thread::spawn(move || while song_retire_rx.recv().is_ok() {});
    let state = CallbackState {
        song: SongPlayback::new(song_rx, song_retire_tx),
        preview: PreviewMixer::new(preview_rx, retire_tx),
        // It mixes the live input into the output on top of whatever
        // playback wrote, so monitoring is audible with the transport stopped.
        monitor: MonitorReader::new(monitor.clone(), SAMPLE_RATE),
        stage: OutputStage::new(SAMPLE_RATE, SAMPLE_RATE),
    };
    let mut output = Output::new(Arc::new(Mutex::new(Some(state))), monitor, settings);
    output.open(&shared, &app);

    emit_state(&app, &shared);

    loop {
        match rx.recv_timeout(DEVICE_WATCH_INTERVAL) {
            Ok(Cmd::Output(settings)) => {
                output.settings = settings;
                output.open(&shared, &app);
            }
            Ok(cmd) => {
                if run_command(&shared, cmd) {
                    emit_state(&app, &shared);
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                if output.needs_reopen(&shared) {
                    output.open(&shared, &app);
                }
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    Ok(())
}

/// How often the control thread looks for an output that came back, a new
/// system output, or a stream that stopped.
const DEVICE_WATCH_INTERVAL: Duration = Duration::from_secs(1);

/// What the audio callback owns: the song player, the previews, the monitor
/// and the conversion to the device's rate. It moves from one stream to the
/// next when the output changes, so the song and the playhead stay.
struct CallbackState {
    song: SongPlayback,
    preview: PreviewMixer,
    monitor: MonitorReader,
    stage: OutputStage,
}

impl CallbackState {
    /// Fills `data` (interleaved stereo at the device's rate) with the next
    /// buffer. It neither allocates, frees, locks nor blocks, at any size.
    fn render(&mut self, shared: &Shared, data: &mut [f32]) {
        self.song.drain();
        let song = &mut self.song;
        let preview = &mut self.preview;
        self.stage.process(data, &mut |chunk: &mut [f32]| {
            if shared.source.load(Ordering::Acquire) == SOURCE_SONG {
                song.render(shared, chunk);
            } else {
                audio_callback(shared, chunk);
            }
            preview.mix_into(chunk);
        });
        self.monitor.mix_into(data, CHANNELS as usize);
        finalize_output(shared, data);
    }

    /// Converts to `device_rate` from here on.
    fn set_device_rate(&mut self, monitor: &Arc<MonitorBus>, device_rate: u32) {
        if self.stage.device_rate() != device_rate {
            self.stage = OutputStage::new(SAMPLE_RATE, device_rate);
            self.monitor = MonitorReader::new(monitor.clone(), device_rate);
        }
    }
}

/// A stream and the flag that cuts it off from the song once it is replaced.
/// A replaced stream must never render: two streams on one [`CallbackState`]
/// take turns, so each device hears every other buffer.
struct OpenStream {
    stream: cpal::Stream,
    retired: Arc<AtomicBool>,
}

/// The open output stream and what it was opened for.
struct Output {
    slot: Arc<Mutex<Option<CallbackState>>>,
    monitor: Arc<MonitorBus>,
    settings: AudioSettings,
    stream: Option<OpenStream>,
    opened: Option<ResolvedOutput>,
    /// The system output's name when the stream opened on it.
    system_output: Option<String>,
}

impl Output {
    fn new(slot: Arc<Mutex<Option<CallbackState>>>, monitor: Arc<MonitorBus>, settings: AudioSettings) -> Self {
        Self { slot, monitor, settings, stream: None, opened: None, system_output: None }
    }

    /// True when the stream stopped, the chosen output came back, or the
    /// system output changed while the stream follows it.
    fn needs_reopen(&self, shared: &Shared) -> bool {
        if shared.output_lost.load(Ordering::Acquire) || self.stream.is_none() {
            return true;
        }
        let Some(opened) = &self.opened else { return true };
        let host = cpal::default_host();
        if let Some(missing) = &opened.missing {
            let names: Vec<String> = host.output_devices().map(|it| it.filter_map(|d| d.name().ok()).collect()).unwrap_or_default();
            return names.contains(missing);
        }
        if self.settings.output_device.is_none() {
            let system = host.default_output_device().and_then(|d| d.name().ok());
            return system != self.system_output;
        }
        false
    }

    /// Opens the output the settings choose, and moves the callback's state
    /// to it. Tells the page what plays, and when the chosen output is gone
    /// or back.
    fn open(&mut self, shared: &Arc<Shared>, app: &AppHandle) {
        let was_missing = self.opened.as_ref().and_then(|o| o.missing.clone());
        // The old stream stops before its state moves, so no callback runs
        // while the control thread holds it.
        if let Some(old) = self.stream.take() {
            old.retired.store(true, Ordering::Release);
            crate::audio_device::close_stream(old.stream);
        }
        shared.output_lost.store(false, Ordering::Release);
        let host = cpal::default_host();
        let devices = list_output_devices_of(&host);
        self.system_output = host.default_output_device().and_then(|d| d.name().ok());
        let mut status = AudioStatus { settings: self.settings.clone(), mix_rate: SAMPLE_RATE, ..AudioStatus::default() };
        let resolved = crate::audio_device::resolve_output(&self.settings, &devices);
        match resolved.as_ref().map(|r| self.start(&host, r, &devices, shared)) {
            Some(Ok((rate, buffer))) => {
                let resolved = resolved.clone().unwrap();
                let reported = crate::audio_device::reported_latency_frames(&resolved.device, false);
                status.device = Some(resolved.device.clone());
                status.missing = resolved.missing.clone();
                status.sample_rate = rate;
                status.buffer_frames = buffer;
                // Where the system reports nothing, the buffer is the latency.
                status.output_latency_ms =
                    reported.or(buffer).map(|frames| crate::audio_device::frames_to_ms(frames, rate));
            }
            Some(Err(e)) => status.error = Some(e),
            None => status.error = Some("No output is connected. Connect one, and Lovelace plays through it.".into()),
        }
        let missing = resolved.as_ref().and_then(|r| r.missing.clone());
        if let Some(name) = &missing {
            if was_missing.as_deref() != Some(name.as_str()) {
                let _ = app.emit("audio://notice", crate::audio_device::missing_notice(name));
            }
        } else if let Some(name) = &was_missing {
            if status.device.as_deref() == Some(name.as_str()) {
                let _ = app.emit("audio://notice", crate::audio_device::returned_notice(name));
            }
        }
        self.opened = resolved.filter(|_| status.error.is_none());
        if let Ok(mut held) = shared.status.lock() {
            *held = status.clone();
        }
        let _ = app.emit("audio://status", status);
    }

    /// Builds and starts the stream for `resolved`. Returns its rate and its
    /// buffer size, when known.
    fn start(
        &mut self,
        host: &cpal::Host,
        resolved: &ResolvedOutput,
        devices: &[OutputDevice],
        shared: &Arc<Shared>,
    ) -> Result<(u32, Option<u32>), String> {
        let device = host
            .output_devices()
            .ok()
            .and_then(|mut it| it.find(|d| d.name().is_ok_and(|n| n == resolved.device)))
            .ok_or_else(|| format!("The output {} is gone.", resolved.device))?;
        let current = devices.iter().find(|d| d.name == resolved.device).map(|d| d.current_rate);
        // On a stand-in output the person did not choose, the rate stays as
        // the system has it.
        if resolved.missing.is_none() && self.settings.sample_rate.is_some() && current != Some(resolved.sample_rate) {
            if let Err(e) = crate::audio_device::set_device_rate(&resolved.device, resolved.sample_rate) {
                eprintln!("{e}");
            }
        }
        let rate = resolved.sample_rate;
        if let Ok(mut slot) = self.slot.lock() {
            if let Some(state) = slot.as_mut() {
                state.set_device_rate(&self.monitor, rate);
            }
        }
        shared.output_rate.store(rate, Ordering::Release);
        let sizes = match resolved.buffer_frames {
            Some(frames) => vec![Some(frames), None],
            None => vec![None],
        };
        let mut last_error = String::new();
        for buffer in sizes {
            match build_output(&device, rate, buffer, self.slot.clone(), shared.clone()) {
                Ok(stream) => {
                    stream.stream.play().map_err(|e| format!("The output {} does not start: {e}", resolved.device))?;
                    self.stream = Some(stream);
                    return Ok((rate, buffer));
                }
                Err(e) => last_error = e,
            }
        }
        Err(format!("The output {} does not open: {last_error}", resolved.device))
    }
}

/// The outputs the system has, with the rates and buffer sizes each allows.
pub fn list_output_devices() -> Vec<OutputDevice> {
    list_output_devices_of(&cpal::default_host())
}

fn list_output_devices_of(host: &cpal::Host) -> Vec<OutputDevice> {
    let default = host.default_output_device().and_then(|d| d.name().ok());
    let Ok(devices) = host.output_devices() else { return Vec::new() };
    devices
        .filter_map(|device| {
            let name = device.name().ok()?;
            let current = device.default_output_config().ok()?;
            let ranges: Vec<(u32, u32)> = device
                .supported_output_configs()
                .map(|it| it.map(|c| (c.min_sample_rate().0, c.max_sample_rate().0)).collect())
                .unwrap_or_default();
            let buffer = match current.buffer_size() {
                cpal::SupportedBufferSize::Range { min, max } => Some((*min, *max)),
                cpal::SupportedBufferSize::Unknown => None,
            };
            let is_default = default.as_deref() == Some(name.as_str());
            Some(OutputDevice::from_ranges(name, is_default, current.sample_rate().0, &ranges, buffer))
        })
        .collect()
}

/// The output stream. Its callback runs the [`CallbackState`] in `slot` and
/// times itself for the CPU meter.
fn build_output(
    device: &cpal::Device,
    rate: u32,
    buffer: Option<u32>,
    slot: Arc<Mutex<Option<CallbackState>>>,
    shared: Arc<Shared>,
) -> Result<OpenStream, String> {
    let retired = Arc::new(AtomicBool::new(false));
    let data_retired = retired.clone();
    let err_retired = retired.clone();
    let config = cpal::StreamConfig {
        channels: CHANNELS,
        sample_rate: cpal::SampleRate(rate),
        buffer_size: buffer.map_or(cpal::BufferSize::Default, cpal::BufferSize::Fixed),
    };
    let err_shared = shared.clone();
    let mut previous: Option<cpal::StreamInstant> = None;
    device
        .build_output_stream(
            &config,
            move |data: &mut [f32], info: &cpal::OutputCallbackInfo| {
                if data_retired.load(Ordering::Acquire) {
                    data.fill(0.0);
                    return;
                }
                let started = Instant::now();
                // The control thread holds the state only while no stream runs.
                match slot.try_lock() {
                    Ok(mut held) => match held.as_mut() {
                        Some(state) => state.render(&shared, data),
                        None => data.fill(0.0),
                    },
                    Err(_) => data.fill(0.0),
                }
                let now = info.timestamp().callback;
                let gap = previous.and_then(|p| now.duration_since(&p));
                previous = Some(now);
                let frames = data.len() / CHANNELS as usize;
                let span = Duration::from_secs_f64(frames as f64 / rate as f64);
                shared.cpu.record(started.elapsed(), span, gap);
            },
            move |err| {
                if err_retired.load(Ordering::Acquire) {
                    return;
                }
                eprintln!("cpal stream error: {err}");
                if matches!(err, cpal::StreamError::DeviceNotAvailable) {
                    err_shared.output_lost.store(true, Ordering::Release);
                }
            },
            None,
        )
        .map(|stream| OpenStream { stream, retired })
        .map_err(|e| e.to_string())
}

/// Records the command number `serial` as run.
fn record_serial(shared: &Shared, serial: u64) {
    shared.last_serial.fetch_max(serial, Ordering::AcqRel);
}

/// Records the number of a Stop or a Pause, which overtakes every older start.
fn record_silence(shared: &Shared, serial: u64) {
    record_serial(shared, serial);
    shared.last_silence.fetch_max(serial, Ordering::AcqRel);
}

/// True when a start numbered `serial` is older than a Stop or a Pause that
/// already ran. Such a start was overtaken, for example by a Stop received
/// while its song rendered, so it must not play.
fn overtaken(shared: &Shared, serial: u64) -> bool {
    serial < shared.last_silence.load(Ordering::Acquire)
}

/// Runs one transport command on the control thread. Returns true when a
/// state event must follow: after every numbered command, and after a change
/// of state.
///
/// A command's number is recorded after its effect. A state event reads the
/// number first, so its state is never older than its number says.
fn run_command(shared: &Shared, cmd: Cmd) -> bool {
    let serial = cmd.serial();
    let silences = matches!(cmd, Cmd::Stop { .. } | Cmd::Pause { .. });
    let changed = apply_command(shared, cmd);
    match serial {
        Some(serial) if silences => record_silence(shared, serial),
        Some(serial) => record_serial(shared, serial),
        None => return changed,
    }
    true
}

impl Cmd {
    fn serial(&self) -> Option<u64> {
        match *self {
            Cmd::LoadAndPlay { serial, .. }
            | Cmd::Resume { serial }
            | Cmd::Pause { serial }
            | Cmd::Stop { serial }
            | Cmd::Seek { serial, .. }
            | Cmd::PlaySong { serial, .. } => Some(serial),
            Cmd::SetLoop { .. } | Cmd::Output(_) => None,
        }
    }
}

/// The effect of one command. Returns true when it changed the state.
fn apply_command(shared: &Shared, cmd: Cmd) -> bool {
    match cmd {
        Cmd::LoadAndPlay {
            buffer,
            sample_rate,
            channels,
            serial,
        } => {
            if overtaken(shared, serial) {
                return false;
            }
            let new_len = buffer.len();
            *shared.buffer.lock().unwrap() = Some(buffer);
            shared.source.store(SOURCE_BUFFER, Ordering::Release);
            shared.filling.store(false, Ordering::Release);
            // Start where the cursor is, clamped to the buffer, so a load
            // after a seek-while-stopped begins at that position.
            let cur = bounded_transport_cursor(shared.cursor.load(Ordering::Acquire), Some(new_len), false);
            shared.cursor.store(cur, Ordering::Release);
            shared.sample_rate.store(sample_rate, Ordering::Release);
            shared.channels.store(channels as u32, Ordering::Release);
            shared.ended.store(false, Ordering::Release);
            shared.state.store(STATE_PLAYING, Ordering::Release);
            true
        }
        Cmd::Resume { serial } => {
            let has_buf = if shared.source.load(Ordering::Acquire) == SOURCE_SONG {
                shared.song_loaded.load(Ordering::Acquire)
            } else {
                shared.buffer.lock().unwrap().is_some()
            };
            let start = !overtaken(shared, serial) && has_buf && shared.state.load(Ordering::Acquire) != STATE_PLAYING;
            if start {
                shared.ended.store(false, Ordering::Release);
                shared.state.store(STATE_PLAYING, Ordering::Release);
            }
            start
        }
        Cmd::Pause { .. } => {
            // A song that ended by itself is not playing, so it stays as it
            // is, and so does the mark of its end.
            let pause = shared.state.load(Ordering::Acquire) == STATE_PLAYING;
            if pause {
                shared.state.store(STATE_PAUSED, Ordering::Release);
            }
            pause
        }
        Cmd::Stop { .. } => {
            shared.ended.store(false, Ordering::Release);
            shared.state.store(STATE_STOPPED, Ordering::Release);
            shared.filling.store(false, Ordering::Release);
            shared.cursor.store(0, Ordering::Release);
            shared.seek_gen.fetch_add(1, Ordering::AcqRel);
            true
        }
        Cmd::PlaySong { serial, only_if_playing } => {
            let stopped = shared.state.load(Ordering::Acquire) != STATE_PLAYING;
            if overtaken(shared, serial) || (only_if_playing && stopped) {
                return false;
            }
            shared.source.store(SOURCE_SONG, Ordering::Release);
            shared.song_loaded.store(true, Ordering::Release);
            shared.filling.store(true, Ordering::Release);
            shared.ended.store(false, Ordering::Release);
            shared.state.store(STATE_PLAYING, Ordering::Release);
            true
        }
        Cmd::Seek { pos, .. } => {
            // A streamed prefix is not the song end. Keep future seeks
            // parked until the render reaches them; completed buffers clamp.
            let length = if shared.source.load(Ordering::Acquire) == SOURCE_SONG {
                Some(shared.song_total.load(Ordering::Acquire)).filter(|&t| t > 0)
            } else {
                shared.buffer.lock().ok()
                    .and_then(|buffer| buffer.as_ref().map(|buffer| buffer.len()))
            };
            let clamped = bounded_transport_cursor(pos, length, shared.filling.load(Ordering::Acquire));
            shared.cursor.store(clamped, Ordering::Release);
            shared.seek_gen.fetch_add(1, Ordering::AcqRel);
            true
        }
        Cmd::SetLoop {
            enabled,
            start,
            end,
        } => {
            shared.loop_start.store(start, Ordering::Release);
            shared.loop_end.store(end, Ordering::Release);
            shared.loop_enabled.store(enabled, Ordering::Release);
            false
        }
        // The control loop opens the output itself.
        Cmd::Output(_) => false,
    }
}

/// The channel that takes what the song player lets go of to a thread that
/// frees it.
fn song_retire_channel() -> (crossbeam_channel::Sender<Retired>, crossbeam_channel::Receiver<Retired>) {
    crossbeam_channel::bounded::<Retired>(SONG_RETIRED_CAPACITY)
}

/// Room in [`song_retire_channel`]. Its slots exist from the start, so the
/// callback sends without allocating. An edit retires a few dozen items, and
/// the freeing thread empties the channel at once.
const SONG_RETIRED_CAPACITY: usize = 4096;

/// Send `item` to the thread that frees it. When the channel is full, which
/// takes thousands of items in one callback, the item is freed here.
fn retire_to(sender: &crossbeam_channel::Sender<Retired>, item: Retired) {
    let _ = sender.try_send(item);
}

/// The song player as the audio callback runs it: messages in, the live
/// player, and the transport atomics it shares with the control thread.
struct SongPlayback {
    rx: crossbeam_channel::Receiver<SongMsg>,
    retire: crossbeam_channel::Sender<Retired>,
    player: LivePlayer,
    seek_gen: u64,
    was_playing: bool,
}

impl SongPlayback {
    fn new(rx: crossbeam_channel::Receiver<SongMsg>, retire: crossbeam_channel::Sender<Retired>) -> Self {
        Self { rx, retire, player: LivePlayer::new(), seek_gen: 0, was_playing: false }
    }

    fn drain(&mut self) {
        while let Ok(msg) = self.rx.try_recv() {
            let retire = &self.retire;
            match msg {
                SongMsg::Load(load) => self.player.load(load, &mut |r| retire_to(retire, r)),
                SongMsg::SetMix(mut mix) => {
                    self.player.set_mix(&mut mix);
                    retire_to(retire, Retired::Mix(mix));
                }
                SongMsg::Effects(mixer_number, changes) => {
                    self.player.glide_effects(mixer_number, &changes);
                    retire_to(retire, Retired::Glides(changes));
                }
            }
        }
    }

    fn render(&mut self, shared: &Shared, data: &mut [f32]) {
        if shared.state.load(Ordering::Acquire) != STATE_PLAYING || !self.player.has_song() {
            self.was_playing = false;
            data.fill(0.0);
            return;
        }
        let gen = shared.seek_gen.load(Ordering::Acquire);
        let at = (shared.cursor.load(Ordering::Acquire) / CHANNELS as usize) as u64;
        if !self.was_playing {
            self.seek_gen = gen;
            let retire = &self.retire;
            self.player.start_at(at, &mut |r| retire_to(retire, r));
        } else if gen != self.seek_gen {
            self.seek_gen = gen;
            self.player.seek(at);
        }
        self.was_playing = true;

        let ch = CHANNELS as usize;
        let (start, end) = (shared.loop_start.load(Ordering::Acquire) / ch, shared.loop_end.load(Ordering::Acquire) / ch);
        let region = (shared.loop_enabled.load(Ordering::Acquire) && end > start)
            .then_some(LoopRegion { start: start as u64, end: end as u64 });
        let retire = &self.retire;
        let rendered = self.player.render(data, region, &mut |r| retire_to(retire, r));
        if let Some(total) = self.player.song_frames() {
            shared.song_total.store(total as usize * ch, Ordering::Release);
        }
        shared.filling.store(!self.player.is_complete(), Ordering::Release);
        if rendered.ended {
            // The mark comes first, so whoever sees the stop sees why.
            shared.ended.store(true, Ordering::Release);
            shared.state.store(STATE_STOPPED, Ordering::Release);
            shared.cursor.store(0, Ordering::Release);
            self.was_playing = false;
        } else {
            shared.cursor.store(self.player.position() as usize * ch, Ordering::Release);
        }
        let (mixer_number, peaks) = self.player.strip_peaks();
        if let Ok(mut held) = shared.strip_levels.try_lock() {
            held.hold(mixer_number, peaks);
        }
        let (mixer_number, peaks) = self.player.bus_peaks();
        if let Ok(mut held) = shared.bus_levels.try_lock() {
            held.hold(mixer_number, peaks);
        }
    }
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

    // Loop region (interleaved-sample offsets), clamped to the buffer. An
    // empty or inverted region disables looping.
    let loop_start = shared.loop_start.load(Ordering::Acquire).min(total);
    let loop_end = shared.loop_end.load(Ordering::Acquire).min(total);
    let looping = shared.loop_enabled.load(Ordering::Acquire) && loop_end > loop_start;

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
        } else {
            data[idx..].fill(0.0);
            shared.ended.store(true, Ordering::Release);
            shared.state.store(STATE_STOPPED, Ordering::Release);
            shared.cursor.store(0, Ordering::Release);
            hit_end = true;
            break;
        }
    }
    if !hit_end {
        shared.cursor.store(cur, Ordering::Release);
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
    shared.loudness_tap.push_all_or_none(data);
}

/// The loudness of the master output. It runs on the position thread and
/// reads what the audio callback left in `Shared::loudness_tap`, so the
/// filtering never runs inside the callback.
struct LiveLoudness {
    meter: LoudnessMeter,
    /// Samples taken from the tap and not measured yet. Sized once for a full
    /// tap.
    pending: Vec<f32>,
}

impl LiveLoudness {
    /// A meter for output at `rate`.
    fn new(rate: u32) -> Self {
        Self {
            meter: LoudnessMeter::new(CHANNELS as usize, rate, false),
            pending: Vec::with_capacity(LOUDNESS_TAP_CAPACITY),
        }
    }

    /// Measures everything the tap holds, in whole frames.
    fn drain(&mut self, tap: &SpscRing) {
        while let Some(sample) = tap.pop() {
            self.pending.push(sample);
        }
        let channels = self.meter.channels();
        let whole = self.pending.len() - self.pending.len() % channels;
        self.meter.push(&self.pending[..whole]);
        self.pending.drain(..whole);
    }

    fn event(&self) -> LoudnessEvent {
        LoudnessEvent {
            momentary_lufs: finite(self.meter.momentary()),
            short_term_lufs: finite(self.meter.short_term()),
        }
    }
}

/// The CPU meter covers the last second: ten readings, one every third
/// position tick.
const CPU_WINDOW_SLICES: usize = 10;

fn position_loop(shared: Arc<Shared>, app: AppHandle) {
    let interval = Duration::from_millis(POSITION_INTERVAL_MS);
    let mut last_state = shared.state.load(Ordering::Relaxed);
    let mut rate = shared.output_rate.load(Ordering::Relaxed);
    let mut loudness = LiveLoudness::new(rate);
    let mut gain_reader = GainReader::default();
    let mut cpu = CpuWindow::new(CPU_WINDOW_SLICES);
    let mut tick: u64 = 0;
    loop {
        std::thread::sleep(interval);
        tick += 1;
        let now = shared.output_rate.load(Ordering::Relaxed);
        if now != rate {
            rate = now;
            loudness = LiveLoudness::new(rate);
        }
        if tick % LOUDNESS_EVERY_TICKS == 0 {
            cpu.push(shared.cpu.take());
            let _ = app.emit("transport://cpu", cpu.event());
        }
        // Drained while stopped too, so the tap never fills with old audio.
        loudness.drain(&shared.loudness_tap);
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
            if tick % LOUDNESS_EVERY_TICKS == 0 {
                let _ = app.emit("transport://loudness", loudness.event());
            }
            if shared.source.load(Ordering::Relaxed) == SOURCE_SONG {
                let _ = app.emit("transport://track-levels", track_levels(&shared));
                let buses = {
                    let ids = shared.bus_ids.lock().map(|ids| ids.clone()).unwrap_or_default();
                    shared.bus_levels.lock().map(|held| held.by_id((ids.0, &ids.1))).unwrap_or_default()
                };
                let _ = app.emit("transport://bus-levels", buses);
                let gain = shared.gain.lock().ok().and_then(|g| g.clone());
                if let Some(gain) = gain {
                    let frame = (pos / CHANNELS as usize) as u64;
                    let tick_frames = SAMPLE_RATE as u64 * POSITION_INTERVAL_MS / 1000;
                    let _ = app.emit("transport://gain-reduction", gain_reader.read(&gain, frame, tick_frames));
                    let values = gain.values();
                    if !values.is_empty() {
                        let _ = app.emit("transport://modulation", values);
                    }
                }
            }
        }
    }
}

/// The held level of each mixer strip, with the track id of the strip.
fn track_levels(shared: &Shared) -> Vec<TrackLevel> {
    let ids = shared.strip_ids.lock().map(|ids| ids.clone()).unwrap_or_default();
    shared.strip_levels.lock().map(|held| held.by_track((ids.0, &ids.1))).unwrap_or_default()
}

fn emit_state(app: &AppHandle, shared: &Shared) {
    // The number first: a command's number is recorded after its effect, so
    // the state read next is at least as new as the number.
    let serial = shared.last_serial.load(Ordering::Acquire);
    let state = shared.state.load(Ordering::Acquire);
    let ended = shared.ended.load(Ordering::Acquire);
    let pos = shared.cursor.load(Ordering::Relaxed);
    let total = if shared.source.load(Ordering::Relaxed) == SOURCE_SONG {
        shared.song_total.load(Ordering::Relaxed)
    } else {
        shared
            .buffer
            .lock()
            .ok()
            .and_then(|g| g.as_ref().map(|b| b.len()))
            .unwrap_or(0)
    };
    let payload = StateEvent {
        state: state.into(),
        position_samples: pos,
        total_samples: total,
        sample_rate: shared.sample_rate.load(Ordering::Relaxed),
        channels: shared.channels.load(Ordering::Relaxed),
        rendering: shared.filling.load(Ordering::Relaxed),
        serial,
        ended,
    };
    let _ = app.emit("transport://state", payload);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Edits of every kind reach the song player while it plays: faders
    /// with an effect switched off, a glide, a track added, a sound changed,
    /// and a Play from the start after a track was removed. Once the first
    /// song plays, the callback's song path neither allocates nor frees.
    #[test]
    fn the_song_callback_neither_allocates_nor_frees_while_edits_arrive() {
        use crate::live::drag_bench::plucked_saw;
        use crate::mixdown::MixView;
        let base = std::env::temp_dir();
        let fx = |json: serde_json::Value| -> crate::session::EffectSpec { serde_json::from_value(json).unwrap() };
        let song = plucked_saw(vec![
            fx(serde_json::json!({ "kind": "drive", "params": [0.6, 1.0] })),
            fx(serde_json::json!({ "kind": "lpf", "params": [2000.0, 0.2], "modulators": [
                { "source": { "kind": "lfo", "rate": { "hz": 1.3 }, "free": true }, "targets": [{ "param": 0, "amount": 1.0 }] },
                { "source": { "kind": "steps", "rate": { "beats": 0.5 }, "values": [1, 0, -1] }, "targets": [{ "param": 1, "amount": 20.0 }] }
            ] })),
        ]);
        let mut cache = crate::live::SongCache::default();
        let (song_tx, song_rx) = crossbeam_channel::unbounded::<SongMsg>();
        let (retire_tx, retire_rx) = song_retire_channel();
        let mut playback = SongPlayback::new(song_rx, retire_tx);
        let shared = Shared::default();
        shared.source.store(SOURCE_SONG, Ordering::Release);
        shared.strip_levels.lock().unwrap().levels.reserve(16);
        shared.bus_levels.lock().unwrap().levels.reserve(16);
        let report: crate::live::Report = Arc::new(|e| panic!("{e}"));
        let prepare = |cache: &mut crate::live::SongCache, s: &crate::session::Session, crossfade: bool| {
            cache.prepare(s, false, &base, crossfade, &mut |job| job(), report.clone()).expect("prepare")
        };
        song_tx.send(SongMsg::Load(Box::new(prepare(&mut cache, &song, false)))).unwrap();
        shared.state.store(STATE_PLAYING, Ordering::Release);
        let mut buf = vec![0.0f32; 128 * 2];
        let callback = |playback: &mut SongPlayback, buf: &mut [f32]| {
            playback.drain();
            playback.render(&shared, buf);
        };
        // The first callbacks size the player's buffers for the song.
        for _ in 0..50 {
            callback(&mut playback, &mut buf);
        }
        let counted = |name: &str, playback: &mut SongPlayback, buf: &mut [f32]| {
            let (_, allocations, frees) = alloc_count_callbacks(|| {
                for _ in 0..40 {
                    callback(playback, buf);
                }
            });
            assert_eq!((allocations, frees), (0, 0), "{name}: the callback allocates and frees this often");
        };

        let mut faded = song.clone();
        faded.tracks[0].volume = 0.4;
        faded.tracks[0].effects[0].enabled = false;
        for msg in mix_messages(cache.set_mix(&MixView::of(&faded), &base, &mut |job| job(), report.clone()).unwrap()) {
            song_tx.send(msg).unwrap();
        }
        counted("a fader moved and an effect switched off", &mut playback, &mut buf);

        let mut glided = faded.clone();
        glided.tracks[0].effects[1].params[0] = 4000.0;
        for msg in mix_messages(cache.set_mix(&MixView::of(&glided), &base, &mut |job| job(), report.clone()).unwrap()) {
            song_tx.send(msg).unwrap();
        }
        counted("a glide", &mut playback, &mut buf);

        let mut grown = glided.clone();
        let mut other = crate::mixdown::tests::track(2, "triangle(@pitch)", serde_json::json!([{ "pitch": 64, "start_beats": 0.0, "length_beats": 32.0, "velocity": 0.6 }]));
        other.clips[0].length_bars = 8.0;
        grown.tracks.push(other);
        song_tx.send(SongMsg::Load(Box::new(prepare(&mut cache, &grown, true)))).unwrap();
        counted("a track added", &mut playback, &mut buf);

        let mut followed = grown.clone();
        followed.tracks[0].effects[1].modulators.push(serde_json::from_value(serde_json::json!({
            "source": { "kind": "follow", "track": 2, "attack_ms": 5.0 }, "targets": [{ "param": 0, "amount": 1.0 }]
        })).unwrap());
        for msg in mix_messages(cache.set_mix(&MixView::of(&followed), &base, &mut |job| job(), report.clone()).unwrap()) {
            song_tx.send(msg).unwrap();
        }
        counted("a follower added", &mut playback, &mut buf);

        let mut unmoved = followed.clone();
        unmoved.tracks[0].effects[1].modulators.clear();
        for msg in mix_messages(cache.set_mix(&MixView::of(&unmoved), &base, &mut |job| job(), report.clone()).unwrap()) {
            song_tx.send(msg).unwrap();
        }
        counted("the modulators removed", &mut playback, &mut buf);
        for msg in mix_messages(cache.set_mix(&MixView::of(&grown), &base, &mut |job| job(), report.clone()).unwrap()) {
            song_tx.send(msg).unwrap();
        }

        let mut changed = grown.clone();
        changed.tracks[1].instrument = "square(@pitch)".into();
        song_tx.send(SongMsg::Load(Box::new(prepare(&mut cache, &changed, true)))).unwrap();
        counted("a sound changed", &mut playback, &mut buf);

        shared.state.store(STATE_STOPPED, Ordering::Release);
        callback(&mut playback, &mut buf);
        song_tx.send(SongMsg::Load(Box::new(prepare(&mut cache, &glided, false)))).unwrap();
        shared.cursor.store(0, Ordering::Release);
        shared.state.store(STATE_PLAYING, Ordering::Release);
        counted("a track removed, then Play from the start", &mut playback, &mut buf);
        drop(retire_rx);
    }

    /// A callback state that plays `song` from the start through an output
    /// at `device_rate`.
    fn playing_state(song: &crate::session::Session, device_rate: u32) -> (CallbackState, Shared, crossbeam_channel::Receiver<Retired>) {
        let base = std::env::temp_dir();
        let mut cache = crate::live::SongCache::default();
        let (song_tx, song_rx) = crossbeam_channel::unbounded::<SongMsg>();
        let (retire_tx, retire_rx) = song_retire_channel();
        let report: crate::live::Report = Arc::new(|e| panic!("{e}"));
        let load = cache.prepare(song, false, &base, false, &mut |job| job(), report).expect("prepare");
        song_tx.send(SongMsg::Load(Box::new(load))).unwrap();
        let (_preview_tx, preview_rx) = crossbeam_channel::bounded(8);
        let (preview_retire, _) = crossbeam_channel::bounded(PREVIEW_RETIRED_CAPACITY);
        let state = CallbackState {
            song: SongPlayback::new(song_rx, retire_tx),
            preview: PreviewMixer::new(preview_rx, preview_retire),
            monitor: MonitorReader::new(Arc::new(MonitorBus::new()), device_rate),
            stage: OutputStage::new(SAMPLE_RATE, device_rate),
        };
        let shared = Shared::default();
        shared.source.store(SOURCE_SONG, Ordering::Release);
        shared.strip_levels.lock().unwrap().levels.reserve(16);
        shared.bus_levels.lock().unwrap().levels.reserve(16);
        apply_command(&shared, Cmd::PlaySong { serial: 1, only_if_playing: false });
        (state, shared, retire_rx)
    }

    /// Everything the output plays of `song` at `device_rate`, in buffers of
    /// `buffer_frames`, until the song ends.
    fn song_through_the_output(song: &crate::session::Session, device_rate: u32, buffer_frames: usize) -> Vec<f32> {
        let (mut state, shared, _retired) = playing_state(song, device_rate);
        let mut out = Vec::new();
        let mut buffer = vec![0.0f32; buffer_frames * CHANNELS as usize];
        for _ in 0..100_000 {
            state.render(&shared, &mut buffer);
            if shared.ended.load(Ordering::Acquire) {
                break;
            }
            out.extend_from_slice(&buffer);
        }
        assert!(shared.ended.load(Ordering::Acquire), "the song ends");
        out
    }

    fn a4_and_e5_song() -> crate::session::Session {
        let notes = serde_json::json!([
            { "pitch": 69, "start_beats": 0.0, "length_beats": 2.0, "velocity": 0.7 },
            { "pitch": 76, "start_beats": 2.0, "length_beats": 2.0, "velocity": 0.7 },
        ]);
        crate::mixdown::tests::session(vec![crate::mixdown::tests::track(1, "saw(@pitch) -> lpf(4000)", notes)])
    }

    /// Many interfaces run at 48 kHz. Lovelace mixes at 44.1 kHz, and the
    /// output converts. A song through a 48 kHz output is as long and has the
    /// same spectrum as through a 44.1 kHz one.
    #[test]
    fn a_song_sounds_the_same_through_a_44_1_and_a_48_khz_output() {
        use lovelace::analysis::{spectrum, Audio};
        let song = a4_and_e5_song();
        let at_44 = song_through_the_output(&song, 44_100, 512);
        let at_48 = song_through_the_output(&song, 48_000, 512);
        let seconds = |samples: &[f32], rate: u32| samples.len() as f64 / 2.0 / rate as f64;
        let (len_44, len_48) = (seconds(&at_44, 44_100), seconds(&at_48, 48_000));
        assert!((len_44 - len_48).abs() < 0.02, "44.1 kHz plays {len_44} s, 48 kHz plays {len_48} s");

        let rms_db = |v: &[f32]| 10.0 * (v.iter().map(|s| (*s as f64).powi(2)).sum::<f64>() / v.len() as f64).log10();
        let (rms_44, rms_48) = (rms_db(&at_44), rms_db(&at_48));
        assert!((rms_44 - rms_48).abs() < 0.05, "the song reads {rms_44} dB at 44.1 kHz and {rms_48} dB at 48 kHz");
        let spectrum_44 = spectrum::Spectrum::of(&Audio::new(&at_44, 2, 44_100));
        let spectrum_48 = spectrum::Spectrum::of(&Audio::new(&at_48, 2, 48_000));
        let peaks = |s: &spectrum::Spectrum| spectrum::peaks_between(s, 100.0, 1000.0, 2);
        let (p44, p48) = (peaks(&spectrum_44), peaks(&spectrum_48));
        assert_eq!(p44.len(), 2, "{p44:?}");
        for ((f44, _), (f48, _)) in p44.iter().zip(&p48) {
            assert!((f44 - f48).abs() < 2.0, "a peak at {f44} Hz moved to {f48} Hz");
        }
        let levels_44 = spectrum::third_octaves(&spectrum_44);
        let levels_48 = spectrum::third_octaves(&spectrum_48);
        // The bands that carry the song: within 20 dB of the loudest. A
        // band between two harmonics holds only the analysis's leakage. The
        // analysis frames fall differently at the two rates, so a band may
        // move by a few tenths of a dB.
        let loudest = levels_44.iter().filter_map(|b| b.level_dbfs).fold(f64::MIN, f64::max);
        for (a, b) in levels_44.iter().zip(&levels_48) {
            let (Some(la), Some(lb)) = (a.level_dbfs, b.level_dbfs) else { continue };
            if a.center_hz > 100.0 && a.center_hz < 16_000.0 && la > loudest - 20.0 {
                assert!((la - lb).abs() < 1.0, "the band at {} Hz reads {la} dB at 44.1 kHz and {lb} dB at 48 kHz", a.center_hz);
            }
        }
    }

    /// The output callback works at every buffer size the dialog offers, at
    /// the mix rate and at a rate it converts to, and never allocates or frees.
    #[test]
    fn the_output_callback_neither_allocates_nor_frees_at_any_buffer_size() {
        let song = crate::live::drag_bench::plucked_saw(Vec::new());
        for rate in [44_100, 48_000, 96_000] {
            let (mut state, shared, _retired) = playing_state(&song, rate);
            let mut buffers: Vec<Vec<f32>> = [64usize, 2048, 333, 128].iter().map(|f| vec![0.0f32; f * 2]).collect();
            for buffer in buffers.iter_mut() {
                for _ in 0..20 {
                    state.render(&shared, buffer);
                }
            }
            let (_, allocations, frees) = alloc_count_callbacks(|| {
                for buffer in buffers.iter_mut() {
                    for _ in 0..10 {
                        state.render(&shared, buffer);
                    }
                }
            });
            assert_eq!((allocations, frees), (0, 0), "at {rate} Hz the callback allocates and frees this often");
        }
    }

    /// Allocations and frees while `body` runs on this thread.
    fn alloc_count_callbacks(body: impl FnOnce()) -> ((), usize, usize) {
        crate::alloc_count::count(body)
    }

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
            transpose: 0,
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

    /// Frequency of the first channel, from positive-going zero crossings.
    fn measured_hz(interleaved: &[f32]) -> f64 {
        let left: Vec<f32> = interleaved.iter().step_by(CHANNELS as usize).copied().collect();
        let crossings: Vec<usize> = (1..left.len()).filter(|&i| left[i - 1] <= 0.0 && left[i] > 0.0).collect();
        let (first, last) = (crossings[0], *crossings.last().unwrap());
        (crossings.len() - 1) as f64 * SAMPLE_RATE as f64 / (last - first) as f64
    }

    #[test]
    fn note_preview_includes_the_track_transpose() {
        let mut session = crate::default_session();
        session.tracks.truncate(1);
        let track = &mut session.tracks[0];
        track.instrument = "sine(@pitch)".into();
        track.source_synth = None;
        track.transpose = 4;
        let track_id = track.id;
        let prepared = crate::prepare_preview_session(session, track_id, Some("notes"), 0.0)
            .expect("note preview prepares");

        let (tx, mut mixer, _retire_rx) = test_preview_mixer();
        tx.send(PreviewCmd::PrepareRequested { client_id: 1, generation: 1 }).unwrap();
        tx.send(PreviewCmd::Swap { client_id: 1, generation: 1, prepared }).unwrap();
        tx.send(PreviewCmd::SetSounding {
            client_id: 1,
            generation: 1,
            notes: PreviewNoteSet::from_notes(vec![PreviewNote { pitch: 60, velocity: 0.8, pan: 0.0 }]).unwrap(),
        })
        .unwrap();

        let mut output = Vec::new();
        for _ in 0..40 {
            let mut block = [0.0; PREVIEW_BLOCK_SAMPLES];
            mixer.mix_into(&mut block);
            output.extend_from_slice(&block);
        }
        let hz = measured_hz(&output[output.len() / 2..]);
        // C4 transposed up 4 semitones is E4.
        assert!((hz - 329.63).abs() < 3.0, "previewed C4 on a +4 st track at {hz:.1} Hz");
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

    #[test]
    fn bus_levels_fall_slowly_and_carry_the_bus_ids_of_their_mixer() {
        let mut held = HeldLevels::default();
        held.hold(1, &[[0.5, 0.4], [0.0, 0.0]]);
        held.hold(1, &[[0.0, 0.0], [0.2, 0.3]]);
        let ids = [Some(10), Some(11)];
        assert_eq!(
            held.by_id((1, &ids)),
            vec![
                BusLevel { bus_id: 10, l: 0.5 * LEVEL_DECAY, r: 0.4 * LEVEL_DECAY },
                BusLevel { bus_id: 11, l: 0.2, r: 0.3 },
            ]
        );
        assert_eq!(held.by_id((2, &ids)), vec![], "the ids of a newer mixer do not label the old readings");

        held.hold(2, &[[0.1, 0.1]]);
        assert_eq!(held.by_id((2, &[None])), vec![], "a bus the session does not have is left out");
        assert_eq!(held.by_id((2, &[Some(12)])), vec![BusLevel { bus_id: 12, l: 0.1, r: 0.1 }], "a new mixer starts from its own readings");
    }

    /// An engine with no sound device and no app. Its transport commands and
    /// its song messages go to the receivers it returns.
    fn engine_without_a_device() -> (AudioEngine, mpsc::Receiver<Cmd>, crossbeam_channel::Receiver<SongMsg>) {
        let (tx, cmd_rx) = mpsc::channel::<Cmd>();
        let (preview_tx, _preview_rx) = crossbeam_channel::bounded::<PreviewCmd>(1);
        let (song_tx, song_rx) = crossbeam_channel::unbounded::<SongMsg>();
        let engine = AudioEngine {
            cmd: Mutex::new(CommandQueue::new(tx)),
            preview: PreviewSender(preview_tx),
            song: song_tx,
            cache: Mutex::new(SongCache::default()),
            shared: Arc::new(Shared::default()),
            settings_dir: None,
        };
        (engine, cmd_rx, song_rx)
    }

    /// The number of the mixer that the song message `msg` loads.
    fn mixer_number_of(msg: SongMsg) -> u64 {
        match msg {
            SongMsg::Load(load) => load.mixer_number,
            SongMsg::SetMix(..) | SongMsg::Effects(..) => panic!("expected a song load"),
        }
    }

    /// What the audio callback writes after a block of the mixer numbered
    /// `mixer_number`, with these strip peaks.
    fn callback_plays(shared: &Shared, mixer_number: u64, peaks: &[[f32; 2]]) {
        shared.strip_levels.lock().unwrap().hold(mixer_number, peaks);
    }

    #[test]
    fn track_levels_stay_with_their_track_when_a_live_edit_changes_the_strips() {
        use crate::mixdown::tests::{one_note, session, track};
        let (engine, cmd_rx, song_rx) = engine_without_a_device();
        let report: crate::live::Report = Arc::new(|_| {});
        let first = session(vec![track(1, "sine(@pitch)", one_note(0.8)), track(2, "saw(@pitch)", one_note(0.8))]);
        let serial = engine.number().expect("a number");
        engine.play_song(&first, false, report.clone(), serial, false).expect("play");
        run_command(&engine.shared, cmd_rx.try_recv().expect("the start"));
        let first_mixer = mixer_number_of(song_rx.try_recv().expect("a load"));
        callback_plays(&engine.shared, first_mixer, &[[0.5, 0.5], [0.25, 0.25]]);
        let first_levels = vec![TrackLevel { track_id: 1, l: 0.5, r: 0.5 }, TrackLevel { track_id: 2, l: 0.25, r: 0.25 }];
        assert_eq!(track_levels(&engine.shared), first_levels);

        // An edit while the song plays puts track 2 first and adds track 3.
        let mut edited = first.clone();
        edited.tracks.reverse();
        edited.tracks.push(track(3, "sine(@pitch)", one_note(0.8)));
        engine.swap_song(&edited, false, report).expect("swap");
        let edited_mixer = mixer_number_of(song_rx.try_recv().expect("a load"));
        // The callback still plays the old strips.
        let shown = track_levels(&engine.shared);
        assert!(shown.iter().all(|l| first_levels.contains(l)), "a level of the old strips is under the wrong track: {shown:?}");

        callback_plays(&engine.shared, edited_mixer, &[[0.3, 0.3], [0.1, 0.1], [0.2, 0.2]]);
        assert_eq!(
            track_levels(&engine.shared),
            vec![
                TrackLevel { track_id: 2, l: 0.3, r: 0.3 },
                TrackLevel { track_id: 1, l: 0.1, r: 0.1 },
                TrackLevel { track_id: 3, l: 0.2, r: 0.2 },
            ]
        );
    }

    fn play(serial: u64, only_if_playing: bool) -> Cmd {
        Cmd::PlaySong { serial, only_if_playing }
    }

    #[test]
    fn a_start_that_a_newer_command_overtook_does_not_play() {
        // A Stop sent while the song rendered runs before the render's start.
        let s = Shared::default();
        assert!(run_command(&s, Cmd::Stop { serial: 2 }));
        assert!(run_command(&s, play(1, false)));
        assert_eq!(s.state.load(Ordering::Acquire), STATE_STOPPED);
        assert_eq!(s.last_serial.load(Ordering::Acquire), 2);
    }

    #[test]
    fn a_seek_does_not_overtake_a_start() {
        // A marker click while the song renders moves the cursor, and the
        // song still starts.
        let s = Shared::default();
        run_command(&s, Cmd::Seek { pos: 0, serial: 2 });
        run_command(&s, play(1, false));
        assert_eq!(s.state.load(Ordering::Acquire), STATE_PLAYING);
    }

    #[test]
    fn a_rerender_does_not_start_a_song_that_stopped() {
        let s = Shared::default();
        assert!(run_command(&s, play(1, true)));
        assert_eq!(s.state.load(Ordering::Acquire), STATE_STOPPED);
        assert!(run_command(&s, play(2, false)));
        assert!(run_command(&s, play(3, true)));
        assert_eq!(s.state.load(Ordering::Acquire), STATE_PLAYING);
    }

    #[test]
    fn every_numbered_command_asks_for_a_state_event() {
        let s = Shared::default();
        assert!(run_command(&s, Cmd::Pause { serial: 1 }));
        assert!(run_command(&s, Cmd::Resume { serial: 2 }));
        assert_eq!(s.state.load(Ordering::Acquire), STATE_STOPPED);
        assert_eq!(s.last_serial.load(Ordering::Acquire), 2);
        // A loop setting has no number, and changes no state.
        assert!(!run_command(&s, Cmd::SetLoop { enabled: true, start: 0, end: 8 }));
    }

    #[test]
    fn the_end_of_a_song_stays_marked_until_the_next_stop_or_start() {
        let s = playing_shared(vec![1.0, 2.0]);
        let mut out = [0.0f32; 4];
        audio_callback(&s, &mut out);
        assert!(s.ended.load(Ordering::Acquire));
        run_command(&s, Cmd::Seek { pos: 0, serial: 4 });
        assert!(s.ended.load(Ordering::Acquire));
        run_command(&s, Cmd::Resume { serial: 5 });
        assert!(!s.ended.load(Ordering::Acquire));
        assert_eq!(s.state.load(Ordering::Acquire), STATE_PLAYING);
    }
    /// The control thread's side of a queue: runs everything queued so far.
    fn run_queued(s: &Shared, rx: &mpsc::Receiver<Cmd>) {
        while let Ok(cmd) = rx.try_recv() {
            run_command(s, cmd);
        }
    }

    #[test]
    fn a_stop_received_after_a_play_has_the_higher_number_and_overtakes_its_start() {
        let (tx, rx) = mpsc::channel();
        let mut queue = CommandQueue::new(tx);
        let s = Shared::default();
        // The Play takes its number when it is received, and renders.
        let rendering = queue.number();
        let stop = queue.send_numbered(|serial| Cmd::Stop { serial }).unwrap();
        assert!(stop > rendering);
        run_queued(&s, &rx);
        // The render finishes and sends its start after the Stop ran.
        queue.send(play(rendering, false)).unwrap();
        run_queued(&s, &rx);
        assert_eq!(s.state.load(Ordering::Acquire), STATE_STOPPED);
        assert_eq!(s.last_serial.load(Ordering::Acquire), stop);
    }

    #[test]
    fn a_stop_sent_after_a_reserve_overtakes_the_start_that_uses_it() {
        let (tx, rx) = mpsc::channel();
        let mut queue = CommandQueue::new(tx);
        let s = Shared::default();
        // The reserve runs when its message arrives. The Play's body starts
        // later, after a Stop that was sent behind the reserve.
        let reserved = queue.number();
        let stop = queue.send_numbered(|serial| Cmd::Stop { serial }).unwrap();
        run_queued(&s, &rx);
        queue.send_reserved(reserved, play(reserved, false)).unwrap();
        run_queued(&s, &rx);
        assert!(stop > reserved);
        assert_eq!(s.state.load(Ordering::Acquire), STATE_STOPPED);
    }

    #[test]
    fn a_stop_sent_before_a_reserve_does_not_overtake_its_start() {
        let (tx, rx) = mpsc::channel();
        let mut queue = CommandQueue::new(tx);
        let s = Shared::default();
        queue.send_numbered(|serial| Cmd::Stop { serial }).unwrap();
        let reserved = queue.number();
        run_queued(&s, &rx);
        queue.send_reserved(reserved, play(reserved, false)).unwrap();
        run_queued(&s, &rx);
        assert_eq!(s.state.load(Ordering::Acquire), STATE_PLAYING);
    }

    #[test]
    fn a_number_that_was_not_reserved_is_refused() {
        let (tx, rx) = mpsc::channel();
        let mut queue = CommandQueue::new(tx);
        assert!(queue.send_reserved(1, play(1, false)).is_err());
        assert!(queue.send_reserved(0, play(0, false)).is_err());
        let reserved = queue.number();
        assert!(queue.send_reserved(reserved, play(reserved, false)).is_ok());
        assert_eq!(rx.try_iter().count(), 1);
    }

    #[test]
    fn a_reserved_number_left_unused_holds_nothing_back() {
        let (tx, rx) = mpsc::channel();
        let mut queue = CommandQueue::new(tx);
        let s = Shared::default();
        let unused = queue.number();
        let stop = queue.send_numbered(|serial| Cmd::Stop { serial }).unwrap();
        run_queued(&s, &rx);
        // The next event carries a number above the unused one.
        assert!(s.last_serial.load(Ordering::Acquire) >= unused);
        assert_eq!(s.last_serial.load(Ordering::Acquire), stop);
    }

    #[test]
    fn an_audition_that_a_stop_overtook_does_not_play() {
        let s = Shared::default();
        run_command(&s, Cmd::Stop { serial: 2 });
        run_command(&s, Cmd::LoadAndPlay { buffer: Arc::new(vec![0.0; 4]), sample_rate: 44100, channels: 2, serial: 1 });
        assert_eq!(s.state.load(Ordering::Acquire), STATE_STOPPED);
    }

    #[test]
    fn a_reloaded_frontends_stop_overtakes_a_render_the_old_one_left() {
        let (tx, rx) = mpsc::channel();
        let mut queue = CommandQueue::new(tx);
        let s = Shared::default();
        for _ in 0..9 {
            queue.send_numbered(|serial| Cmd::Seek { pos: 0, serial }).unwrap();
        }
        run_queued(&s, &rx);
        let rendering = queue.number();
        assert_eq!(rendering, 10);
        // The new frontend knows no numbers. Its Stop still comes after the render's.
        let stop = queue.send_numbered(|serial| Cmd::Stop { serial }).unwrap();
        assert_eq!(stop, 11);
        run_queued(&s, &rx);
        queue.send(play(rendering, false)).unwrap();
        run_queued(&s, &rx);
        assert_eq!(s.state.load(Ordering::Acquire), STATE_STOPPED);
    }

    #[test]
    fn a_pause_after_the_song_ended_keeps_the_end_marked() {
        let s = playing_shared(vec![1.0, 2.0]);
        let mut out = [0.0f32; 4];
        audio_callback(&s, &mut out);
        assert!(run_command(&s, Cmd::Pause { serial: 1 }));
        assert_eq!(s.state.load(Ordering::Acquire), STATE_STOPPED);
        assert!(s.ended.load(Ordering::Acquire));
    }

    #[test]
    fn the_live_meter_reads_the_loudness_of_the_output_blocks() {
        let shared = Shared::default();
        let mut live = LiveLoudness::new(SAMPLE_RATE);
        let sine = lovelace::analysis::signals::stereo_sine(997.0, -23.0, 4.0, SAMPLE_RATE);
        // 512-frame callbacks, measured every 16 callbacks as a 30 Hz
        // position thread would.
        for (i, block) in sine.chunks(1024).enumerate() {
            let mut data = block.to_vec();
            finalize_output(&shared, &mut data);
            if i % 16 == 0 {
                live.drain(&shared.loudness_tap);
            }
        }
        live.drain(&shared.loudness_tap);
        let event = live.event();
        let momentary = event.momentary_lufs.unwrap();
        let short_term = event.short_term_lufs.unwrap();
        assert!((momentary + 23.0).abs() <= 0.1, "{event:?}");
        assert!((short_term + 23.0).abs() <= 0.1, "{event:?}");
    }

    #[test]
    fn the_live_meter_reads_silence_as_null() {
        let shared = Shared::default();
        let mut live = LiveLoudness::new(SAMPLE_RATE);
        let mut data = vec![0.0f32; 1024];
        for _ in 0..200 {
            finalize_output(&shared, &mut data);
            live.drain(&shared.loudness_tap);
        }
        assert_eq!(live.event(), LoudnessEvent { momentary_lufs: None, short_term_lufs: None });
    }

    #[test]
    fn a_full_loudness_tap_drops_whole_blocks_and_keeps_left_and_right_apart() {
        let shared = Shared::default();
        // Three samples per block, so a split frame would shift every later
        // frame by one channel.
        let block = [0.5f32, -0.25, 0.5, -0.25, 0.5, -0.25];
        let mut pushed = 0;
        for _ in 0..LOUDNESS_TAP_CAPACITY {
            if shared.loudness_tap.push_all_or_none(&block) {
                pushed += 1;
            }
        }
        assert!(pushed < LOUDNESS_TAP_CAPACITY, "the tap never filled");
        let mut popped = Vec::new();
        while let Some(sample) = shared.loudness_tap.pop() {
            popped.push(sample);
        }
        assert_eq!(popped.len(), pushed * block.len());
        assert!(popped.chunks_exact(2).all(|frame| frame == [0.5, -0.25]));
    }
}

//! Audio engine for Lovelace.
//!
//! Provides signal graph processing, scheduling, and voice management.
use std::collections::HashMap;

pub mod beat_map;
pub mod beats;
pub mod buffer;
pub mod cache;
pub mod drum;
pub mod ducker;
pub mod edit;
pub mod effect_mod;
pub mod follow;
pub mod graph;
pub mod hand_over;
pub mod kit;
pub mod lossless;
pub mod meter;
pub mod mixer;
pub mod modulation;
pub mod mp3;
pub mod retire;
pub mod sample;
pub mod scheduler;
pub mod sound_lfo;
pub mod speech;
pub mod stereo;
pub mod synth_voice;
pub mod vocal;
pub mod voice;
pub mod voicing;

pub mod warp;

pub use buffer::BufferPool;
pub use drum::{CymbalKind, DrumModel, DrumState};
pub use ducker::Ducker;
pub use graph::{NodeId, ProcessContext, Processor,SignalGraph, SignalNode, VelGain};
pub use modulation::{Lfo, LfoShape, ModParam, ModulatedProcessor, ModulationRegistry};
pub use sample::{SampleData, SampleError, SharedSampleData};
pub use scheduler::{MusicalEvent, NoteExpression, NoteExpressionCurve, NoteExpressionPoint, NoteExpressionRange,
    NoteExpressionRate, NoteSound, NoteTemplate, PeriodicNoteExpression, ScheduledEvent, Scheduler};
pub use synth_voice::{SynthVoicePool, VoicePoolNode};
pub use voice::{ Voice, VoiceId,VoiceManager, Waveform};

/// Audio engine configuration.
#[derive(Debug, Clone)]
pub struct AudioConfig {
    /// Sample rate in Hz.
    pub sample_rate: f64,
    /// Block size (samples per processing block).
    pub block_size: usize,
    /// Number of output channels.
    pub channels: usize,
    /// Maximum polyphony (simultaneous voices).
    pub max_voices: usize,
}

impl Default for AudioConfig {
    fn default() -> Self {
        Self {
            sample_rate: 44100.0,
            block_size: 256,
            channels: 2,
            max_voices: 64,
        }
    }
}

/// Per-track rendering state.
pub struct TrackState {
    /// Unique track identifier.
    pub track_id: u32,
    /// The `.lace` identifier of the track this state was registered for, when
    /// it had one. A track played in several sections has one state per section,
    /// each carrying the same name.
    pub name: Option<String>,
    /// The `.lace` `group` identifier this track belongs to, if any.
    pub group: Option<String>,
    /// A fader curve from `|> fader(line { … })` and the level it multiplies
    /// (the master mix level of this track). The engine sets `volume` from it
    /// at the start of every block.
    pub fader: Option<(f32, crate::stdlib::mix::Fader)>,
    /// Legacy owned effect processors (source → sink). Used by the legacy
    /// alternating-buffer effect loop for tracks that aren't fully in the
    /// graph yet (VoiceManager-rendered tracks, or tracks whose effects
    /// don't support `clone_processor`). Empty once effects have been
    /// migrated to graph nodes — see `effect_nodes` and `track_output_node`.
    pub effects: Vec<Box<dyn graph::Processor>>,
    /// Per-track effect chain as graph nodes. Populated by
    /// `migrate_effects_to_graph` once a graph-based voice source exists: one
    /// two-lane `StereoFxNode` that runs the whole chain in stereo, fed by the
    /// track's source. When this is non-empty, `effects` is empty and the
    /// engine reads track audio from `track_output_node` instead of running
    /// the legacy effect loop. This is what lets per-track FX participate in
    /// bus/master routing.
    pub effect_nodes: Vec<graph::NodeId>,
    /// Track volume (linear, 0.0-1.0).
    pub volume: f32,
    /// Track pan position (-1.0 = left, 0.0 = center, 1.0 = right).
    pub pan: f32,
    /// Graph node holding this track's polyphonic voice pool (`VoicePoolNode`).
    /// When set, the engine reads the track's voice mix from the graph instead
    /// of calling a pool directly — this is what lets per-track polyphonic audio
    /// flow through buses and master FX (the missing piece behind PL-000009).
    pub voice_node: Option<graph::NodeId>,
    /// Signal graph output node for monophonic synth chains.
    pub synth_output_node: Option<graph::NodeId>,
    /// The track's final audio output node in the graph (effect chain tail, or
    /// the voice/synth node when the chain is empty or unmigrated). It has one
    /// lane (a mono source) or two (a voice pool, a stereo effect chain).
    /// `None` means the track is on the legacy non-graph rendering path
    /// (VoiceManager voices + alternating-buffer effects).
    pub track_output_node: Option<graph::NodeId>,
    /// True when this track is an input of a bus (`wire_track_to_bus`). Its
    /// audio reaches the master only through the bus output, so the per-track
    /// direct mix skips it. A send (`send_track_to_bus`) leaves this false.
    pub routed_to_bus: bool,
    /// The left-side `TrackSend` node between this track's output and each
    /// bus's left sum, one per bus input or send. `set_track_volume` and
    /// `set_track_pan` update every one of them.
    pub bus_send_gain_nodes: Vec<graph::NodeId>,
    /// The right-side `TrackSend` nodes, paired with `bus_send_gain_nodes`.
    pub bus_send_gain_nodes_r: Vec<graph::NodeId>,
    /// Whether a voice of the track's voice pool rendered in the latest block.
    pub source_was_active: bool,
    /// NodeId of the `InjectableNode` used by DrumSynth tracks that are
    /// bus-routed.  Before each `graph.process()` call the engine renders the
    /// track's VoiceManager drums and writes them here so the graph can route
    /// the audio through bus effects.  `None` for all other track types.
    pub injectable_node: Option<graph::NodeId>,
    /// Post-FX RMS level of this track in the latest processed audio block.
    pub last_block_rms: f32,
}

/// Audio engine state.
pub struct AudioEngine {
    pub config: AudioConfig,
    pub graph: SignalGraph,
    /// Scheduling goes through the engine's methods, such as
    /// [`AudioEngine::schedule_event`], so the engine can give the voice
    /// pools room for every event before the audio callback runs.
    pub(crate) scheduler: Scheduler,
    pub voices: VoiceManager,
    pub buffers: BufferPool,
    /// Current playback time in samples.
    pub time_samples: u64,
    /// Current tempo in BPM. While a program runs, it is the tempo of the
    /// part being played. While the engine processes, it is the tempo at the
    /// playhead, read from `tempo_map`.
    pub tempo: f64,
    /// Where each tempo of the song starts, as `(start sample, BPM)` in time
    /// order. Empty for a program without sections, whose tempo is constant.
    tempo_map: Vec<(u64, f64)>,
    /// Resolved named sections recorded by `play_song`.
    pub named_sections: Vec<NamedSection>,
    /// Where each beat of a song with `tempo … at bar(n)` lines sounds. Notes
    /// are placed through it. `None` for a song without such lines, whose
    /// sections each keep one tempo.
    beat_map: Option<beat_map::BeatMap>,
    /// Current time signature.
    pub time_sig: (u8, u8),
    /// Active effect node IDs (applied to voice output in order) — legacy global path.
    active_effects: Vec<graph::NodeId>,
    /// Per-track rendering state.
    pub tracks: Vec<TrackState>,
    /// Post-FX stereo RMS level per named mixing bus in the latest audio block.
    pub last_bus_rms: std::collections::BTreeMap<String, f32>,
    /// Temporary buffer for effect processing.
    effect_buffer: Vec<f32>,
    /// Reusable graph-output buffer for block rendering.
    graph_output_buffer: Vec<f32>,
    /// Reusable mono track-mix buffer for mono output mode.
    track_mix_buffer: Vec<f32>,
    /// Reusable stereo left track-mix buffer for stereo output mode.
    track_mix_left_buffer: Vec<f32>,
    /// Reusable stereo right track-mix buffer for stereo output mode.
    track_mix_right_buffer: Vec<f32>,
    /// Reusable per-track processing buffer. Holds a mono track, or the left
    /// side of a stereo track.
    track_buffer: Vec<f32>,
    /// The right side of a stereo track.
    track_buffer_right: Vec<f32>,
    /// Interleaved stereo frames and scratch for effect chains the engine
    /// runs itself (master, clip inserts, unmigrated track effects).
    stereo_frames: Vec<f32>,
    stereo_scratch: Vec<f32>,
    /// Reusable untracked-voice buffer.
    untracked_buffer: Vec<f32>,
    /// Reusable sorted list of active voice track IDs for this block.
    active_track_ids: Vec<u32>,
    /// Reusable per-track activity flags for O(1) active-track checks.
    active_track_flags: Vec<bool>,
    /// How many queued note events each voice pool has room for. It follows
    /// the scheduler's most events per block, so no event lands in a full
    /// queue.
    pool_events_reserved: usize,
    /// The `VoiceManager` voice playing each started note, keyed by the
    /// note's id from its `NoteOn` event. Its `NoteOff` releases that voice.
    note_voices: HashMap<VoiceId, VoiceId>,
    /// Audio clips placed on the timeline and not yet prepared for playback.
    ///
    /// This deliberately stores the send-safe audio payload rather than a VM
    /// `Value`. Runtime values use the VM's single-threaded GC; retaining one in
    /// the render engine prevented an otherwise callback-safe engine from being
    /// transferred to an audio thread after compilation.
    pub scheduled_oneshots: Vec<ScheduledOneshot>,
    /// Next track ID to assign.
    next_track_id: u32,
    /// Track ID -> index mapping for fast event routing.
    track_indices: HashMap<u32, usize>,
    /// Modulation source registry (LFOs, step sequencers, etc.).
    pub mod_registry: ModulationRegistry,
    /// Explicit master output node (set by play()).
    pub master_output: Option<graph::NodeId>,
    /// Owned master FX chain, applied to the stereo mix after the tracks are
    /// summed. The processors are clones of the graph nodes the `master { … }`
    /// block built. The chain runs on interleaved stereo with `channels = 2`,
    /// so each effect keeps its own state per channel and linked dynamics see
    /// both sides. With mono output it runs with `channels = 1`.
    pub master_effects: Vec<Box<dyn graph::Processor>>,
    /// The sounds the master chain's effects hear, such as a track an
    /// envelope follower follows: `(effect, sound, nodes)`. See
    /// [`AudioEngine::wire_followers`].
    master_heard: Vec<(usize, usize, Vec<graph::NodeId>)>,
    /// Reusable mono buffer the one-channel effect chains process into and
    /// out of.
    master_effect_buffer: Vec<f32>,
    /// Song duration in samples (computed from scheduled events): the last
    /// event plus a short release allowance.
    pub song_duration_samples: Option<u64>,
    /// The sample of the song's last scheduled event (its last note-off or
    /// the end of its last clip). A full render keeps going past it while the
    /// output still sounds.
    pub song_last_event_samples: Option<u64>,
    /// Linear one-shot sample voices scheduled via `sample x = …; x at beat(n)`.
    /// Unlike the per-note sampler path, each plays its buffer once, start to
    /// end, at its recorded pitch, beginning at `start_sample`. This is what
    /// makes a recorded take a true timeline audio clip rather than a
    /// note-triggered instrument. Prepared from `scheduled_oneshots` by
    /// `prepare_scheduled_oneshots()` once playback timing is known.
    oneshots: Vec<ScheduledSample>,
    /// Scratch buffer for rendering one-shots (sized to the block). Holds the
    /// left channel (or the mono signal) of a one-shot clip.
    oneshot_buffer: Vec<f32>,
    /// Scratch buffer for the right channel of a stereo one-shot clip, so an
    /// imported stereo take keeps its L/R image through to the stereo bus
    /// instead of being summed to mono and re-centred.
    oneshot_buffer_right: Vec<f32>,
    /// Persistent stereo injection nodes used by scheduled samples routed to
    /// buses, with the buffers each block's clips are summed into.
    bus_sample_inject: HashMap<String, BusInject>,
    /// Master output gain for the left and right channel, applied after the
    /// master FX and before the soft clip. Ramped so a master fader move or a
    /// master mute does not click. Unity by default.
    master_out: [mixer::Ramp; 2],
    /// When false, the final output stage skips the soft clip and only
    /// replaces non-finite samples with silence. A stem rendered for the mixer
    /// keeps its full level, because the clip belongs after the mix.
    pub soft_clip: bool,
    /// Frames since the output last reached [`QUIET_LEVEL`].
    quiet_frames: usize,
}

pub use graph::QUIET_LEVEL;

/// The fewest queued note events a voice pool has room for, so live notes
/// played between two blocks fit without allocating.
const MIN_POOL_EVENTS: usize = 64;

/// How long the output must stay under [`QUIET_LEVEL`] before
/// [`AudioEngine::is_silent`] can report silence, in seconds.
pub const QUIET_SECONDS: f64 = 0.1;

/// Identity needed to release a note triggered by [`AudioEngine::note_on_now`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LiveNoteHandle {
    pub voice: VoiceId,
    pub pitch: u8,
    pub track_id: Option<u32>,
}

/// A linear one-shot sample voice with a sample-accurate start time.
struct ScheduledSample {
    sampler: crate::stdlib::Sampler,
    /// Engine time (in samples) at which playback begins.
    start_sample: u64,
    /// Whether `trigger()` has fired yet (set the block its start is reached).
    started: bool,
    /// Owning-track channel strip. `None` → legacy direct-to-master path.
    strip: Option<ClipStrip>,
    bus_name: Option<String>,
}

/// An audio clip placed on the timeline at a beat, before playback timing is
/// known. [`AudioEngine::prepare_scheduled_oneshots_mapped`] turns it into a
/// [`ScheduledSample`] that starts at a sample.
pub struct ScheduledOneshot {
    pub sample: std::sync::Arc<sample::SampleData>,
    /// The song beat the clip starts on.
    pub beat: f64,
    /// The owning track's inserts, volume and pan. `None` plays the clip
    /// straight to the master.
    pub strip: Option<OneshotStrip>,
    /// The bus the clip plays into, if any.
    pub bus: Option<String>,
    /// The clip's own tempo, when it is stretched to follow the song's beats.
    pub follow: Option<std::sync::Arc<follow::FollowTempo>>,
}

impl ScheduledOneshot {
    fn new(sample: std::sync::Arc<sample::SampleData>, beat: f64) -> Self {
        Self { sample, beat, strip: None, bus: None, follow: None }
    }
}

/// Authoring-time channel-strip spec for a scheduled one-shot, passed to
/// [`AudioEngine::schedule_oneshot_with_strip`]. Carries the owning track's
/// volume + pan and an already-owned copy of its insert processors (cloned out
/// of the graph by the caller). Sprint 565.
pub struct OneshotStrip {
    /// Linear track volume (1.0 = unity). Muting a track emits nothing, so a
    /// muted track's clips never reach here; a value of 0.0 still silences.
    pub volume: f32,
    /// Constant-power pan position (-1 = hard left … 1 = hard right).
    pub pan: f32,
    /// Track insert effects, in signal order (source → sink).
    pub inserts: Vec<Box<dyn graph::Processor>>,
}

/// One section's timing on the song timeline, used to map a scheduled one-shot's
/// song-absolute beat to a sample offset through the tempo map (DAW sprint 568).
/// `start_beat` is the section's first beat (musical, at the song's constant
/// meter), `start_sample` its tempo-agnostic accumulated start position, and
/// `tempo` the BPM in force within it. Built by `play_song` as it walks the
/// sections; a beat lands in the last section whose `start_beat <= beat`.
pub struct SectionTiming {
    pub start_beat: f64,
    pub start_sample: u64,
    pub tempo: f64,
}

/// Named song section with its resolved sample & beat span on the song timeline.
#[derive(Debug, Clone)]
pub struct NamedSection {
    pub name: String,
    pub start_beat: f64,
    pub end_beat: f64,
    pub start_sample: u64,
    pub end_sample: u64,
    pub tempo: f64,
}

/// A track or bus that an effect follows, such as the kick a ducking
/// compressor listens to.
struct Followed {
    /// The effect's position in its chain.
    effect: usize,
    /// Which of the effect's followed sounds this is.
    index: usize,
    /// The name of the track or bus.
    name: String,
}

impl Followed {
    /// Every sound the effects of `chain` follow, in chain order.
    fn in_chain(chain: &[Box<dyn graph::Processor>]) -> Vec<Followed> {
        let mut followed = Vec::new();
        for (effect, processor) in chain.iter().enumerate() {
            for (index, name) in processor.heard().into_iter().enumerate() {
                followed.push(Followed { effect, index, name });
            }
        }
        followed
    }
}

/// The two injection nodes that carry routed clips into a bus, and the left
/// and right buffers the clips of one block are summed into.
struct BusInject {
    left: graph::NodeId,
    right: graph::NodeId,
    mix_left: Vec<f32>,
    mix_right: Vec<f32>,
}

/// An audio clip taken off the timeline, waiting in the hand-back ring to be
/// freed off the audio thread.
pub struct RetiredClip(#[allow(dead_code)] ClipParts);

// The parts are only held, so that dropping them frees their memory.
#[allow(dead_code)]
enum ClipParts {
    /// A clip scheduled but not prepared yet.
    Scheduled(ScheduledOneshot),
    /// A prepared clip with its sampler and its strip's effects.
    Prepared(ScheduledSample),
}

/// A per-clip channel strip resolved for rendering: the track's insert chain,
/// run in stereo, plus the track's volume and pan. Sprint 565.
struct ClipStrip {
    volume: f32,
    pan: f32,
    inserts: Vec<Box<dyn graph::Processor>>,
}

impl AudioEngine {
    pub fn new(config: AudioConfig) -> Self {
        let buffers = BufferPool::new(config.block_size, 32);
        let block_size = config.block_size;
        let max_voices = config.max_voices;

        let mut engine = Self {
            // α.3.3: the graph constructor now takes channels, but production
            // stays mono until α.3.4 widens the engine's internal buffers
            // (graph_output_buffer, track_buffer, effect_buffer, …) and the
            // engine's ProcessContext literals together. Passing
            // `config.channels` here today would silently desynchronise node
            // buffer widths (channels*block_size) from those engine buffers
            // (still block_size), corrupting time advancement.
            graph: {
                // The engine reads only pinned nodes, buses and the output.
                let mut graph = SignalGraph::new(config.sample_rate, config.block_size, 1);
                graph.run_only_read_nodes();
                graph
            },
            scheduler: {
                let mut scheduler = Scheduler::new(config.sample_rate);
                scheduler.set_block_size(config.block_size);
                scheduler
            },
            voices: VoiceManager::with_config(config.max_voices, config.block_size, config.sample_rate),
            buffers,
            time_samples: 0,
            tempo: 120.0,
            tempo_map: Vec::new(),
            named_sections: Vec::new(),
            beat_map: None,
            time_sig: (4, 4),
            config,
            active_effects: Vec::new(),
            tracks: Vec::new(),
            last_bus_rms: std::collections::BTreeMap::new(),
            effect_buffer: vec![0.0; block_size],
            graph_output_buffer: vec![0.0; block_size],
            track_mix_buffer: vec![0.0; block_size],
            track_mix_left_buffer: vec![0.0; block_size],
            track_mix_right_buffer: vec![0.0; block_size],
            track_buffer: vec![0.0; block_size],
            track_buffer_right: vec![0.0; block_size],
            stereo_frames: vec![0.0; 2 * block_size],
            stereo_scratch: vec![0.0; 2 * block_size],
            untracked_buffer: vec![0.0; block_size],
            active_track_ids: Vec::with_capacity(max_voices),
            active_track_flags: Vec::new(),
            pool_events_reserved: 0,
            note_voices: HashMap::with_capacity(4 * max_voices.max(16)),
            scheduled_oneshots: Vec::new(),
            next_track_id: 0,
            track_indices: HashMap::new(),
            mod_registry: ModulationRegistry::new(),
            master_output: None,
            master_effects: Vec::new(),
            master_heard: Vec::new(),
            master_effect_buffer: vec![0.0; block_size],
            song_duration_samples: None,
            song_last_event_samples: None,
            oneshots: Vec::new(),
            oneshot_buffer: vec![0.0; block_size],
            oneshot_buffer_right: vec![0.0; block_size],
            bus_sample_inject: HashMap::new(),
            master_out: [mixer::Ramp::new(1.0), mixer::Ramp::new(1.0)],
            soft_clip: true,
            quiet_frames: 0,
        };
        let most_tracks = engine.voices.most_active_tracks();
        engine.active_track_ids.reserve(most_tracks);
        engine
    }

    /// Whether the engine is silent and stays silent until it receives new
    /// notes. That is the case when all of these hold:
    ///
    /// - its output has been under [`QUIET_LEVEL`] for [`QUIET_SECONDS`],
    /// - no scheduled event is still to come,
    /// - no voice and no clip is playing,
    /// - no processor holds sound that it will still play, such as an echo
    ///   in a delay line or input waiting in a reverb's predelay (see
    ///   [`Processor::holds_sound`]).
    ///
    /// A caller that renders block by block asks this after each block to
    /// know when a song's tail has ended.
    ///
    /// [`Processor::holds_sound`]: graph::Processor::holds_sound
    pub fn is_silent(&self) -> bool {
        let holds = |chain: &[Box<dyn graph::Processor>]| chain.iter().any(|p| p.holds_sound());
        self.quiet_frames as f64 >= QUIET_SECONDS * self.config.sample_rate
            && !self.scheduler.has_events()
            && !self.voices.any_active()
            && self.oneshots.iter().all(|clip| clip.started && !clip.sampler.is_playing())
            && !self.graph.holds_sound()
            && !holds(&self.master_effects)
            && !self.tracks.iter().any(|track| holds(&track.effects))
            && !self
                .oneshots
                .iter()
                .any(|clip| clip.strip.as_ref().is_some_and(|strip| holds(&strip.inserts)))
    }

    /// Prepare `processors` for the engine's sample rate and block size.
    fn prepare_all(&self, processors: &mut [Box<dyn graph::Processor>]) {
        for processor in processors {
            processor.prepare(self.config.sample_rate, self.config.block_size);
        }
    }

    /// Ramp the master output gain toward `left` / `right` over
    /// [`mixer::RAMP_FRAMES`]. Applied after the master FX, before the soft clip.
    pub fn set_master_output_gain(&mut self, left: f32, right: f32) {
        self.master_out[0].set_target(left.max(0.0), mixer::RAMP_FRAMES as u32);
        self.master_out[1].set_target(right.max(0.0), mixer::RAMP_FRAMES as u32);
    }

    /// Drive a track's level from a fader curve, scaled by `base`.
    pub fn set_track_fader(&mut self, track_id: u32, base: f32, fader: crate::stdlib::mix::Fader) {
        let level = base * fader.level_at(self.time_samples as f64 / self.config.sample_rate);
        if let Some(&idx) = self.track_indices.get(&track_id) {
            self.tracks[idx].fader = Some((base, fader));
        }
        self.set_track_volume(track_id, level);
    }

    /// Record the `.lace` name of a registered track.
    pub fn name_track(&mut self, track_id: u32, name: &str) {
        if let Some(&idx) = self.track_indices.get(&track_id) {
            self.tracks[idx].name = Some(name.to_string());
        }
    }

    /// Record the `.lace` group identifier of a registered track.
    pub fn set_track_group(&mut self, track_id: u32, group: &str) {
        if let Some(&idx) = self.track_indices.get(&track_id) {
            self.tracks[idx].group = Some(group.to_string());
        }
    }

    /// Final per-sample output stage: master gain, then the soft clip (or only
    /// the non-finite guard when the soft clip is off).
    #[inline]
    fn finish_sample(&self, x: f32, gain: f32) -> f32 {
        let x = x * gain;
        if self.soft_clip {
            Self::master_soft_clip(x)
        } else if x.is_finite() {
            x
        } else {
            0.0
        }
    }

    /// Turn the `(sample, beat)` pairs collected by the `Schedule` opcode into
    /// delayed-start one-shot voices, using `tempo` (BPM) to place each beat on
    /// the sample grid exactly as the note scheduler does
    /// (`samples_per_beat = sample_rate * 60 / tempo`). Non-sample scheduled
    /// values (e.g. signals) are ignored here. Returns the latest end sample,
    /// so the caller can extend the song duration to cover a trailing clip.
    pub fn prepare_scheduled_oneshots(&mut self, tempo: f64) -> u64 {
        self.prepare_scheduled_oneshots_mapped(&[], tempo)
    }

    /// Like [`prepare_scheduled_oneshots`], but maps each one-shot's song-
    /// absolute beat to a sample offset through a per-section **tempo map**
    /// rather than a single tempo, so a clip placed after a mid-song tempo
    /// change lands at the correct wall-clock time (DAW sprint 568). Each
    /// [`SectionTiming`] gives a section's start beat, its start sample (the
    /// tempo-agnostic accumulated position), and the tempo in force within it;
    /// a beat is placed in the last section whose `start_beat <= beat`,
    /// converting the in-section beats at that section's tempo. An empty
    /// `timeline` reproduces the single-tempo behaviour exactly (used by the
    /// flat / no-tempo-map path and by hand-authored code with no sections),
    /// so `prepare_scheduled_oneshots(tempo)` is `mapped(&[], tempo)`.
    pub fn prepare_scheduled_oneshots_mapped(
        &mut self,
        timeline: &[SectionTiming],
        fallback_tempo: f64,
    ) -> u64 {
        let sample_rate = self.config.sample_rate;
        let beat_to_sample = |beat: f64| -> u64 {
            let beat = beat.max(0.0);
            if let Some(seg) = timeline
                .iter()
                .rev()
                .find(|s| beat + 1e-9 >= s.start_beat)
            {
                let spb = sample_rate * 60.0 / seg.tempo.max(1e-9);
                (seg.start_sample as f64 + (beat - seg.start_beat) * spb).round() as u64
            } else {
                let spb = sample_rate * 60.0 / fallback_tempo.max(1e-9);
                (beat * spb).round() as u64
            }
        };
        // The same map with the fraction of a sample kept, for stretching.
        let beat_to_position = |beat: f64| -> f64 {
            let beat = beat.max(0.0);
            if let Some(seg) = timeline.iter().rev().find(|s| beat + 1e-9 >= s.start_beat) {
                seg.start_sample as f64 + (beat - seg.start_beat) * sample_rate * 60.0 / seg.tempo.max(1e-9)
            } else {
                beat * sample_rate * 60.0 / fallback_tempo.max(1e-9)
            }
        };
        let scheduled = std::mem::take(&mut self.scheduled_oneshots);
        let mut end = 0u64;
        for ScheduledOneshot { sample, beat, strip: strip_spec, bus: bus_name, follow } in scheduled {
            let start_sample = beat_to_sample(beat);
            // A clip that follows the tempo is stretched so each of its beats
            // lands on the song's beat after its start, at the output rate.
            let sample = match follow {
                Some(follow) => {
                    let ratio = sample_rate / sample.sample_rate.max(1) as f64;
                    let start = beat_to_position(beat);
                    let stretched = follow.render(&sample, &|clip_beat| (beat_to_position(beat + clip_beat) - start) / ratio);
                    std::sync::Arc::new(stretched)
                }
                None => sample,
            };
            // The sampler advances at the source rate. Count the frames it
            // will play on the output clock, including a partial last frame.
            let frames = sample.length_samples as f64 * sample_rate / sample.sample_rate.max(1) as f64;
            end = end.max(start_sample.saturating_add(frames.ceil() as u64));
            // The strip's inserts run as one stereo chain, so each effect keeps
            // its own state per channel.
            let strip_spec = strip_spec.map(|mut spec| {
                self.prepare_all(&mut spec.inserts);
                spec
            });
            let strip = strip_spec.map(|spec| ClipStrip {
                volume: spec.volume,
                pan: spec.pan,
                inserts: spec.inserts,
            });
            self.oneshots.push(ScheduledSample {
                sampler: crate::stdlib::Sampler::new(sample),
                start_sample,
                started: false,
                strip,
                bus_name,
            });
        }
        end
    }

    /// Replace the master FX chain with `processors`. Called from
    /// `OpCode::RegisterMasterFX` after the codegen for a `master { … -> fx }`
    /// block. The processors are owned (already cloned from graph nodes) so
    /// the engine can call them outside the graph's topological process pass.
    pub fn set_master_effects(&mut self, mut processors: Vec<Box<dyn graph::Processor>>) {
        self.prepare_all(&mut processors);
        self.master_effects = processors;
        self.master_heard.clear();
    }

    /// The nodes whose sound is the track or bus called `name`: every
    /// output of the tracks with that name, or the left and right outputs of
    /// the bus.
    fn sound_of(&self, name: &str) -> Result<Vec<graph::NodeId>, String> {
        if let Some(bus) = self.graph.get_bus(name) {
            let mut nodes = vec![
                bus.effect_chain.unwrap_or(bus.summing_node),
                bus.effect_chain_r.unwrap_or(bus.summing_node_r),
            ];
            nodes.dedup();
            return Ok(nodes);
        }
        let mut nodes: Vec<graph::NodeId> = self
            .tracks
            .iter()
            .filter(|t| t.name.as_deref() == Some(name))
            .filter_map(|t| t.track_output_node.or(t.voice_node))
            .collect();
        nodes.dedup();
        if nodes.is_empty() {
            return Err(format!("follow({name}) needs a track or a bus called `{name}` that plays in the song."));
        }
        Ok(nodes)
    }

    /// Connect every track and bus an effect follows to the effect, so it
    /// hears them (see [`graph::Processor::heard`]). An effect of a track or
    /// a bus hears them through the node that runs its chain, as side inputs
    /// after the node's audio. An effect of the master chain hears them
    /// before the chain runs. Runs once the song's tracks and buses are in
    /// the graph. It allocates.
    ///
    /// A name that `silent` says is a track or a bus that plays nothing,
    /// such as a muted track, gives the follower silence. Any other name
    /// that no track or bus here has is an error.
    pub fn wire_followers(&mut self, silent: &dyn Fn(&str) -> bool) -> Result<(), String> {
        let mut chains: Vec<(graph::NodeId, Vec<Followed>)> = Vec::new();
        for id in self.graph.node_ids().collect::<Vec<_>>() {
            let Some(fx) = self.graph.get_node(id).and_then(|n| n.processor.as_any()).and_then(|p| p.downcast_ref::<stereo::StereoFxNode>()) else {
                continue;
            };
            if fx.side_inputs() > 0 {
                continue;
            }
            let followed = Followed::in_chain(fx.chain().processors());
            if !followed.is_empty() {
                chains.push((id, followed));
            }
        }
        for (fx, followed) in chains {
            let audio = self.graph.node_inputs(fx).map_or(0, |inputs| inputs.len());
            let mut side: Vec<graph::NodeId> = Vec::new();
            let mut heard = Vec::new();
            for Followed { effect, index, name } in followed {
                let nodes = match self.sound_of(&name) {
                    Err(_) if silent(&name) => continue,
                    found => found?,
                };
                let mut positions = Vec::with_capacity(nodes.len());
                for node in nodes {
                    if self.graph.feeds(fx, node) {
                        return Err(format!("follow({name}) cannot follow `{name}` from an effect that `{name}` plays through."));
                    }
                    let at = match side.iter().position(|&n| n == node) {
                        Some(at) => at,
                        None => {
                            self.graph.connect(node, fx);
                            if self.graph.node_inputs(fx).map_or(0, |inputs| inputs.len()) != audio + side.len() + 1 {
                                return Err(format!("follow({name}) cannot follow the sound that the effect itself processes."));
                            }
                            self.graph.pin(node);
                            side.push(node);
                            side.len() - 1
                        }
                    };
                    positions.push(at);
                }
                heard.push(stereo::HeardInput { effect, index, inputs: positions });
            }
            let fx_node = self
                .graph
                .get_node_mut(fx)
                .and_then(|n| n.processor.as_any_mut())
                .and_then(|p| p.downcast_mut::<stereo::StereoFxNode>())
                .ok_or("an effect chain left the graph while its followers were wired")?;
            for h in heard {
                fx_node.hear(h, side.len());
            }
        }
        self.master_heard.clear();
        for Followed { effect, index, name } in Followed::in_chain(&self.master_effects) {
            let nodes = match self.sound_of(&name) {
                Err(_) if silent(&name) => continue,
                found => found?,
            };
            for &node in &nodes {
                self.graph.pin(node);
            }
            self.master_heard.push((effect, index, nodes));
        }
        Ok(())
    }

    /// Hand the master chain's effects the sounds they hear, from the
    /// outputs the graph wrote this block. It does not allocate.
    fn feed_master_followers(&mut self, frames: usize) {
        for (effect, index, nodes) in &self.master_heard {
            let mut lanes: [&[f32]; 8] = [&[]; 8];
            let outputs = nodes.iter().filter_map(|&id| self.graph.get_node(id)).map(|node| node.output());
            let count = stereo::split_lanes(outputs, frames, &mut lanes);
            if let Some(processor) = self.master_effects.get_mut(*effect) {
                processor.hear(*index, &lanes[..count]);
            }
        }
    }

    /// How many frames the master effect chain delays the mix (a lookahead
    /// limiter delays it by its lookahead). An offline render skips this many
    /// frames at the start, so the output lines up with the timeline.
    pub fn master_latency_samples(&self) -> usize {
        self.master_effects
            .iter()
            .map(|p| p.latency(self.config.sample_rate))
            .sum()
    }

    /// Every gain-reduction meter in the master chain, the track chains and
    /// the bus chains, with where its processor sits. Each meter is a handle
    /// to lock-free values the processor writes every block, so a caller
    /// takes the list once, before the engine moves to the audio thread, and
    /// reads the meters from any thread while it plays. See [`meter`].
    ///
    /// A chain counts from 0 in the order its stages are written. A chain
    /// with a stage that reads more than one input, such as `mix`, runs as
    /// one copied graph and reports no meters.
    pub fn gain_reduction_meters(&self) -> Vec<meter::PlacedMeter> {
        let mut found = Vec::new();
        Self::place_meters(meter::ChainPlace::Master, &self.master_effects, &mut found);
        for track in &self.tracks {
            let Some(name) = track.name.clone() else { continue };
            let place = meter::ChainPlace::Track(name);
            if !track.effects.is_empty() {
                Self::place_meters(place, &track.effects, &mut found);
            } else if let Some(chain) = track.effect_nodes.first().and_then(|&id| self.stereo_chain_of(id)) {
                Self::place_meters(place, chain.processors(), &mut found);
            }
        }
        for (name, id) in self.graph.bus_effect_nodes() {
            if let Some(chain) = self.stereo_chain_of(id) {
                Self::place_meters(meter::ChainPlace::Bus(name.to_string()), chain.processors(), &mut found);
            }
        }
        found
    }

    /// Every value a modulator moves on an effect of a track, a bus or the
    /// master, with where the effect sits and the meter of its value.
    pub fn value_meters(&self) -> Vec<meter::PlacedValue> {
        let mut found = Vec::new();
        let mut place_values = |place: meter::ChainPlace, chain: &[Box<dyn graph::Processor>]| {
            for (position, processor) in chain.iter().enumerate() {
                for (param, meter) in processor.value_meters() {
                    found.push(meter::PlacedValue { place: place.clone(), position, param, meter });
                }
            }
        };
        place_values(meter::ChainPlace::Master, &self.master_effects);
        for track in &self.tracks {
            let Some(name) = track.name.clone() else { continue };
            let place = meter::ChainPlace::Track(name);
            if !track.effects.is_empty() {
                place_values(place, &track.effects);
            } else if let Some(chain) = track.effect_nodes.first().and_then(|&id| self.stereo_chain_of(id)) {
                place_values(place, chain.processors());
            }
        }
        for (name, id) in self.graph.bus_effect_nodes() {
            if let Some(chain) = self.stereo_chain_of(id) {
                place_values(meter::ChainPlace::Bus(name.to_string()), chain.processors());
            }
        }
        found
    }

    /// The meters of one processor in one chain: [`AudioEngine::gain_reduction_meters`]
    /// narrowed to `place` and `position`. A multiband compressor gives its
    /// whole meter first, then one per band.
    pub fn gain_reduction_meter(&self, place: &meter::ChainPlace, position: usize) -> Vec<meter::PlacedMeter> {
        self.gain_reduction_meters()
            .into_iter()
            .filter(|m| &m.place == place && m.position == position)
            .collect()
    }

    /// Bring every effect and node back to rest: reverb and echo tails end,
    /// compressors let go, and modulation starts from its first phase.
    pub fn reset_effects(&mut self) {
        self.graph.reset_processors();
        for processor in self.master_effects.iter_mut().chain(self.tracks.iter_mut().flat_map(|t| t.effects.iter_mut())) {
            processor.reset();
        }
    }

    /// The processor at `position` in the chain at `place`, to change it
    /// while the engine plays. See [`AudioEngine::gain_reduction_meters`]
    /// for how a chain counts. A track played in several sections gives its
    /// first chain.
    pub fn effect_mut(&mut self, place: &meter::ChainPlace, position: usize) -> Option<&mut Box<dyn graph::Processor>> {
        let node = match place {
            meter::ChainPlace::Master => return self.master_effects.get_mut(position),
            meter::ChainPlace::Bus(name) => self.graph.bus_effect_nodes().find(|(bus, _)| bus == name)?.1,
            meter::ChainPlace::Track(name) => {
                let track = self.tracks.iter_mut().find(|t| t.name.as_deref() == Some(name.as_str()))?;
                if !track.effects.is_empty() {
                    return track.effects.get_mut(position);
                }
                *track.effect_nodes.first()?
            }
        };
        let fx = self.graph.get_node_mut(node)?.processor.as_any_mut()?.downcast_mut::<stereo::StereoFxNode>()?;
        fx.chain_mut().processors_mut().get_mut(position)
    }

    /// The processor at `position` in the chain at `place`, as
    /// [`AudioEngine::effect_mut`] finds it.
    pub fn effect(&self, place: &meter::ChainPlace, position: usize) -> Option<&dyn graph::Processor> {
        let node = match place {
            meter::ChainPlace::Master => return self.master_effects.get(position).map(|p| p.as_ref()),
            meter::ChainPlace::Bus(name) => self.graph.bus_effect_nodes().find(|(bus, _)| bus == name)?.1,
            meter::ChainPlace::Track(name) => {
                let track = self.tracks.iter().find(|t| t.name.as_deref() == Some(name.as_str()))?;
                if !track.effects.is_empty() {
                    return track.effects.get(position).map(|p| p.as_ref());
                }
                *track.effect_nodes.first()?
            }
        };
        self.stereo_chain_of(node)?.processors().get(position).map(|p| p.as_ref())
    }

    fn stereo_chain_of(&self, id: graph::NodeId) -> Option<&stereo::StereoChain> {
        let node = self.graph.get_node(id)?;
        node.processor.as_any()?.downcast_ref::<stereo::StereoFxNode>().map(|fx| fx.chain())
    }

    fn place_meters(place: meter::ChainPlace, chain: &[Box<dyn graph::Processor>], found: &mut Vec<meter::PlacedMeter>) {
        for (position, processor) in chain.iter().enumerate() {
            let effect = processor.debug_name();
            let banded = effect == "MultibandCompressor";
            for (index, meter) in processor.gain_reduction_meters().into_iter().enumerate() {
                found.push(meter::PlacedMeter {
                    place: place.clone(),
                    position,
                    band: if banded && index > 0 { Some(index - 1) } else { None },
                    effect,
                    meter,
                });
            }
        }
    }

    /// Run an effect chain on a left and a right buffer in place, as
    /// interleaved stereo with `channels = 2`.
    #[allow(clippy::too_many_arguments)]
    fn apply_stereo_effects(
        processors: &mut [Box<dyn graph::Processor>],
        frames_buf: &mut Vec<f32>,
        scratch: &mut Vec<f32>,
        left: &mut [f32],
        right: &mut [f32],
        clock: stereo::BlockClock,
        buffers: &mut BufferPool,
    ) {
        if processors.is_empty() {
            return;
        }
        let frames = left.len().min(right.len());
        if frames_buf.len() < 2 * frames {
            frames_buf.resize(2 * frames, 0.0);
        }
        let buf = &mut frames_buf[..2 * frames];
        for i in 0..frames {
            buf[2 * i] = left[i];
            buf[2 * i + 1] = right[i];
        }
        stereo::run_chain_interleaved(processors, clock, buffers, buf, scratch);
        for i in 0..frames {
            left[i] = buf[2 * i];
            right[i] = buf[2 * i + 1];
        }
    }

    /// Apply the master FX chain to a single mono channel buffer in place.
    /// No-op when the chain is empty. Each processor sees `channels: 1`.
    fn apply_master_effects(
        master_effects: &mut [Box<dyn graph::Processor>],
        master_effect_buffer: &mut Vec<f32>,
        buffer: &mut [f32],
        clock: stereo::BlockClock,
        buffers: &mut BufferPool,
    ) {
        if master_effects.is_empty() {
            return;
        }
        let block_size = buffer.len();
        master_effect_buffer.resize(block_size, 0.0);
        let ctx = clock.context(buffers, block_size, 1);
        let mut src_is_buffer = true;
        for proc in master_effects.iter_mut() {
            if src_is_buffer {
                let inputs: &[&[f32]] = &[buffer];
                proc.process(&ctx, inputs, master_effect_buffer);
            } else {
                let inputs: &[&[f32]] = &[master_effect_buffer];
                proc.process(&ctx, inputs, buffer);
            }
            src_is_buffer = !src_is_buffer;
        }
        // If the final output ended up in master_effect_buffer, copy once back.
        if !src_is_buffer {
            buffer.copy_from_slice(master_effect_buffer);
        }
    }

    /// Process one block of audio.
    pub fn process(&mut self, output: &mut [f32]) {
        if let Some(tempo) = self.tempo_at(self.time_samples) {
            self.tempo = tempo;
        }
        let block_size = self.config.block_size;
        let sample_rate = self.config.sample_rate;
        let channels = self.config.channels;
        let stereo_output = channels >= 2;

        // Each event takes effect at its own frame of the block: a voice pool
        // starts or releases the note there, and a drum hit starts there.
        self.voices.clear_carries();
        let mut events = self
            .scheduler
            .take_events_in_range(self.time_samples, self.time_samples + block_size as u64);
        for event in events.drain(..) {
            let offset = (event.time_samples.saturating_sub(self.time_samples) as usize).min(block_size - 1);
            self.handle_event(event, Some(offset));
        }
        self.scheduler.return_events(events);
        self.scheduler.hand_back(self.graph.retirer_mut());
        self.voices.hand_back(self.graph.retirer_mut());

        // Fader curves set each track's level for this block.
        let seconds = self.time_samples as f64 / sample_rate;
        for idx in 0..self.tracks.len() {
            if let Some((base, fader)) = &self.tracks[idx].fader {
                let (id, level) = (self.tracks[idx].track_id, base * fader.level_at(seconds));
                self.set_track_volume(id, level);
            }
        }

        // Process modulation sources first (LFOs, step sequencers)
        // so their buffers are available for modulated processors
        self.mod_registry.process(
            stereo::BlockClock {
                sample_rate,
                time_samples: self.time_samples,
                tempo: self.tempo,
                time_sig: self.time_sig,
                tempo_map: &self.tempo_map,
                mod_sources: None,
            },
            block_size,
            &mut self.buffers,
        );
        // Snapshot modulation sources once for this block to avoid repeated
        // map lookups in per-track processing paths.
        let mod_sources = self.mod_registry.sources();
        let mod_sources_opt = if mod_sources.is_empty() {
            None
        } else {
            Some(mod_sources)
        };

        // Collect active voice tracks early — before graph.process() — so the
        // drum injection pass below knows which DrumSynth tracks have live voices.
        // This is safe to do here: collect_active_tracks only reads voice state
        // (events have already been dispatched above) and doesn't advance audio.
        self.track_buffer.resize(block_size, 0.0);
        let has_untracked = self.voices.collect_active_tracks(&mut self.active_track_ids);
        self.active_track_flags.resize(self.tracks.len(), false);
        self.active_track_flags.fill(false);
        for &active_track_id in &self.active_track_ids {
            if let Some(&track_idx) = self.track_indices.get(&active_track_id) {
                self.active_track_flags[track_idx] = true;
            }
        }

        // Pre-graph drum injection: render VoiceManager drums into InjectableNodes
        // so graph.process() can route drum audio through bus effects chains.
        for track_idx in 0..self.tracks.len() {
            let injectable_id = match self.tracks[track_idx].injectable_node {
                Some(id) => id,
                None => continue,
            };
            let track_id = self.tracks[track_idx].track_id;
            if self.active_track_flags.get(track_idx).copied().unwrap_or(false) {
                self.voices.process_track(
                    track_id,
                    block_size,
                    sample_rate,
                    &mut self.track_buffer,
                );
            } else {
                self.track_buffer[..block_size].fill(0.0);
            }
            self.graph.inject_audio(injectable_id, &self.track_buffer[..block_size]);
        }

        // Routed one-shots must enter their lane bus before graph processing so
        // they share its aggregate insert chain with MIDI voices.
        if self.oneshots.iter().any(|one| one.bus_name.is_some()) {
            let block_start = self.time_samples;
            let block_end = block_start + block_size as u64;
            for inject in self.bus_sample_inject.values_mut() {
                inject.mix_left.fill(0.0);
                inject.mix_right.fill(0.0);
            }
            let mut oneshots = std::mem::take(&mut self.oneshots);
            for os in &mut oneshots {
                let Some(bus_name) = os.bus_name.as_ref() else {
                    continue;
                };
                if os.start_sample >= block_end {
                    continue;
                }
                let local = os.start_sample.saturating_sub(block_start) as usize;
                if local >= block_size {
                    continue;
                }
                if !os.started {
                    os.sampler.trigger();
                    os.started = true;
                }
                self.oneshot_buffer.fill(0.0);
                self.oneshot_buffer_right.fill(0.0);
                let sub_len = block_size - local;
                os.sampler.render_stereo(
                    sample_rate,
                    &mut self.oneshot_buffer[local..local + sub_len],
                    &mut self.oneshot_buffer_right[local..local + sub_len],
                );
                if let Some(strip) = os.strip.as_mut() {
                    Self::apply_stereo_effects(
                        &mut strip.inserts,
                        &mut self.stereo_frames,
                        &mut self.stereo_scratch,
                        &mut self.oneshot_buffer[..block_size],
                        &mut self.oneshot_buffer_right[..block_size],
                        stereo::BlockClock {
                            sample_rate,
                            time_samples: self.time_samples,
                            tempo: self.tempo,
                            time_sig: self.time_sig,
                            tempo_map: &self.tempo_map,
                            mod_sources: None,
                        },
                        &mut self.buffers,
                    );
                    let (pan_l, pan_r) = Self::stereo_balance_gains(strip.pan);
                    for value in &mut self.oneshot_buffer {
                        *value *= strip.volume * pan_l;
                    }
                    for value in &mut self.oneshot_buffer_right {
                        *value *= strip.volume * pan_r;
                    }
                }
                if let Some(inject) = self.bus_sample_inject.get_mut(bus_name.as_str()) {
                    for (mixed, sample) in inject.mix_left.iter_mut().zip(&self.oneshot_buffer) {
                        *mixed += *sample;
                    }
                    for (mixed, sample) in inject.mix_right.iter_mut().zip(&self.oneshot_buffer_right) {
                        *mixed += *sample;
                    }
                }
            }
            for inject in self.bus_sample_inject.values() {
                self.graph.inject_audio(inject.left, &inject.mix_left);
                self.graph.inject_audio(inject.right, &inject.mix_right);
            }
            self.oneshots = oneshots;
        }

        // Process signal graph (inline expressions like `saw(440hz) -> lpf(1000)`).
        // Injectable drum nodes are now populated so their audio flows through bus FX.
        let mut graph_has_signal = false;
        self.graph_output_buffer.resize(block_size, 0.0);
        {
            let mut ctx = ProcessContext {
                sample_rate,
                block_size,
                channels: 1,
                buffers: &mut self.buffers,
                time_samples: self.time_samples,
                tempo: self.tempo,
                time_sig: self.time_sig,
                tempo_map: &self.tempo_map,
                mod_sources: mod_sources_opt,
            };
            if let Some(graph_out) = self.graph.process(&mut ctx) {
                graph_has_signal = true;
                if graph_out.len() >= 2 * block_size {
                    // A two-lane output node: play the mid of its two lanes.
                    let (l, r) = graph_out.split_at(block_size);
                    for i in 0..block_size {
                        self.graph_output_buffer[i] = (l[i] + r[i]) * 0.5;
                    }
                } else {
                    let len = graph_out.len().min(self.graph_output_buffer.len());
                    self.graph_output_buffer[..len].copy_from_slice(&graph_out[..len]);
                    if len < self.graph_output_buffer.len() {
                        self.graph_output_buffer[len..].fill(0.0);
                    }
                }
            }
        }

        // Per-track voice rendering: process each registered track independently.
        if stereo_output {
            self.track_mix_left_buffer.resize(block_size, 0.0);
            self.track_mix_left_buffer.fill(0.0);
            self.track_mix_right_buffer.resize(block_size, 0.0);
            self.track_mix_right_buffer.fill(0.0);
        } else {
            self.track_mix_buffer.resize(block_size, 0.0);
            self.track_mix_buffer.fill(0.0);
        }
        // track_buffer is already resized above (pre-injection pass).
        // active_track_flags already computed above.
        let has_global_effects = !self.active_effects.is_empty();

        if !self.tracks.is_empty() {
            self.track_buffer_right.resize(block_size, 0.0);
        }
        let clock = stereo::BlockClock {
            sample_rate,
            time_samples: self.time_samples,
            tempo: self.tempo,
            time_sig: self.time_sig,
            tempo_map: &self.tempo_map,
            mod_sources: mod_sources_opt,
        };

        for track_idx in 0..self.tracks.len() {
            self.tracks[track_idx].last_block_rms = 0.0;
            let track_id = self.tracks[track_idx].track_id;
            let voice_node = self.tracks[track_idx].voice_node;
            let has_track_effects = !self.tracks[track_idx].effects.is_empty();

            if self.tracks[track_idx].routed_to_bus {
                // This track is an input of a bus. graph.process() above has
                // already carried its audio through the bus, and the post-track
                // loop below reads the bus output, so the track is not added
                // to the mix here. Still capture its post-FX RMS for stems/video.
                let bus_src = self.tracks[track_idx]
                    .track_output_node
                    .or(voice_node)
                    .or(self.tracks[track_idx].synth_output_node);
                if let Some(nid) = bus_src {
                    if let Some(out) = self.graph.get_node_output(nid) {
                        let vol = self.tracks[track_idx].volume;
                        let n = out.len().min(2 * block_size);
                        if n > 0 {
                            let sum_sq: f32 = out[..n].iter().map(|&x| (x * vol) * (x * vol)).sum();
                            self.tracks[track_idx].last_block_rms = (sum_sq / n as f32).sqrt();
                        }
                    }
                }
                continue;
            }

            // The track's graph output: its effect chain, its voice pool or its
            // mono synth. A two-lane output fills both track buffers.
            let source = self.tracks[track_idx]
                .track_output_node
                .or(voice_node)
                .or(self.tracks[track_idx].synth_output_node);
            let mut is_stereo = false;
            if let Some(node_id) = source {
                // A voice pool with nothing after it is silent in a block
                // where no voice rendered. A note that started and ended in
                // this block still rendered, so its block is read. Effects
                // keep running so their tails ring out.
                if Some(node_id) == voice_node && !has_track_effects {
                    let sounded = self
                        .graph
                        .get_node(node_id)
                        .is_some_and(|n| n.processor.sounded_last_block());
                    self.tracks[track_idx].source_was_active = sounded;
                    if !sounded {
                        continue;
                    }
                }
                match self.graph.get_node_output(node_id) {
                    Some(out) if out.len() >= 2 * block_size => {
                        self.track_buffer[..block_size].copy_from_slice(&out[..block_size]);
                        self.track_buffer_right[..block_size]
                            .copy_from_slice(&out[block_size..2 * block_size]);
                        is_stereo = true;
                    }
                    Some(out) => {
                        let len = block_size.min(out.len());
                        self.track_buffer[..len].copy_from_slice(&out[..len]);
                        self.track_buffer[len..].fill(0.0);
                    }
                    None => self.track_buffer.fill(0.0),
                }
            } else if self.active_track_flags[track_idx] {
                // Voice-based path: process voices tagged with this track_id.
                self.voices.process_track(track_id, block_size, sample_rate, &mut self.track_buffer);
            } else if !has_track_effects {
                continue;
            } else {
                // No active voices, but keep processing effects for tails.
                self.track_buffer.fill(0.0);
            }

            // Effects that stayed outside the graph run here, in stereo. A mono
            // source enters them on both sides.
            if has_track_effects {
                if !is_stereo {
                    self.track_buffer_right[..block_size].copy_from_slice(&self.track_buffer[..block_size]);
                    is_stereo = true;
                }
                Self::apply_stereo_effects(
                    &mut self.tracks[track_idx].effects,
                    &mut self.stereo_frames,
                    &mut self.stereo_scratch,
                    &mut self.track_buffer[..block_size],
                    &mut self.track_buffer_right[..block_size],
                    clock,
                    &mut self.buffers,
                );
            }

            // Accumulate into the track mix with volume and pan. A stereo track
            // keeps its own width around the pan position.
            let vol = self.tracks[track_idx].volume;
            if block_size > 0 {
                let sum_sq: f32 = if is_stereo {
                    self.track_buffer[..block_size]
                        .iter()
                        .zip(self.track_buffer_right[..block_size].iter())
                        .map(|(&l, &r)| {
                            let lv = l * vol;
                            let rv = r * vol;
                            0.5 * (lv * lv + rv * rv)
                        })
                        .sum()
                } else {
                    self.track_buffer[..block_size]
                        .iter()
                        .map(|&x| {
                            let v = x * vol;
                            v * v
                        })
                        .sum()
                };
                self.tracks[track_idx].last_block_rms = (sum_sq / block_size as f32).sqrt();
            }
            let (pan_left, pan_right) = Self::constant_power_pan_gains(self.tracks[track_idx].pan);
            if is_stereo {
                if stereo_output {
                    for i in 0..block_size {
                        let (l, r) = stereo::place_stereo(
                            self.track_buffer[i],
                            self.track_buffer_right[i],
                            pan_left,
                            pan_right,
                        );
                        self.track_mix_left_buffer[i] += l * vol;
                        self.track_mix_right_buffer[i] += r * vol;
                    }
                } else {
                    for i in 0..block_size {
                        self.track_mix_buffer[i] +=
                            (self.track_buffer[i] + self.track_buffer_right[i]) * 0.5 * vol;
                    }
                }
            } else if stereo_output {
                for ((out_l, out_r), &src) in self
                    .track_mix_left_buffer
                    .iter_mut()
                    .zip(self.track_mix_right_buffer.iter_mut())
                    .zip(self.track_buffer.iter())
                {
                    let scaled = src * vol;
                    *out_l += scaled * pan_left;
                    *out_r += scaled * pan_right;
                }
            } else {
                for (out, &src) in self.track_mix_buffer.iter_mut().zip(self.track_buffer.iter()) {
                    *out += src * vol;
                }
            }
        }

        // Collect bus outputs from the signal graph and add them to the track
        // mix. Tracks routed to buses via wire_track_to_bus were skipped above;
        // their audio flowed through the bus summing nodes inside graph.process().
        // Each bus has a left and a right output node, see `BusNode::outputs`.
        {
            // The bus names are allocated with the graph, outside the audio callback.
            self.last_bus_rms.values_mut().for_each(|level| *level = 0.0);
            let levels = self.graph.master_levels();
            for (name, bus_node) in self.graph.bus_entries() {
                if bus_node.inputs.is_empty() {
                    continue;
                }
                let (l_output_id, r_output_id) = bus_node.outputs();
                let is_exclusive = self.graph.bus_is_exclusive_input(name);
                let level_db = levels.get(name).copied().unwrap_or(0.0);
                let master_gain = if is_exclusive { 1.0 } else { Self::db_to_linear(level_db) as f32 };

                // Meter every active bus for video/stem reactivity (even buses
                // routed exclusively into a downstream submix bus).
                let l_out = self.graph.get_node_output(l_output_id);
                let r_out = self.graph.get_node_output(r_output_id);
                let meter_len = match (l_out, r_out) {
                    (Some(l), Some(r)) => l.len().min(r.len()).min(block_size),
                    (Some(l), None) => l.len().min(block_size),
                    (None, Some(r)) => r.len().min(block_size),
                    (None, None) => 0,
                };
                if meter_len > 0 {
                    let sum_sq: f32 = match (l_out, r_out) {
                        (Some(l), Some(r)) => l[..meter_len]
                            .iter()
                            .zip(r[..meter_len].iter())
                            .map(|(&lv, &rv)| {
                                let ls = lv * master_gain;
                                let rs = rv * master_gain;
                                0.5 * (ls * ls + rs * rs)
                            })
                            .sum(),
                        (Some(s), None) | (None, Some(s)) => s[..meter_len]
                            .iter()
                            .map(|&v| {
                                let vs = v * master_gain;
                                vs * vs
                            })
                            .sum(),
                        (None, None) => 0.0,
                    };
                    if let Some(level) = self.last_bus_rms.get_mut(name) {
                        *level = (sum_sq / meter_len as f32).sqrt();
                    }
                }

                // A bus that feeds another bus exclusively adds nothing dry here.
                if is_exclusive {
                    continue;
                }
                for (node_id, right) in [(l_output_id, false), (r_output_id, true)] {
                    let Some(out) = self.graph.get_node_output(node_id) else { continue };
                    let len = out.len().min(block_size);
                    if stereo_output {
                        let mix = if right { &mut self.track_mix_right_buffer } else { &mut self.track_mix_left_buffer };
                        for i in 0..len {
                            mix[i] += out[i] * master_gain;
                        }
                    } else {
                        // Mono: each side contributes half.
                        for i in 0..len {
                            self.track_mix_buffer[i] += out[i] * master_gain * 0.5;
                        }
                    }
                }
            }
        }

        // Linear one-shot samples (`sample x = …; x at beat(n)`): play each
        // buffer once, start to end, at its recorded pitch, beginning at its
        // scheduled sample. Summed into the track mix here so it shares the
        // master FX + final-output path with everything else. A clip carries its
        // own stereo content, so we render L/R separately and preserve the image
        // through to the stereo bus; a mono clip yields L == R and behaves
        // exactly as it did before (identical to the old mono-mix + centre).
        if !self.oneshots.is_empty() {
            let block_start = self.time_samples;
            let block_end = block_start + block_size as u64;
            self.oneshot_buffer.resize(block_size, 0.0);
            self.oneshot_buffer_right.resize(block_size, 0.0);
            let mut oneshots = std::mem::take(&mut self.oneshots);
            for os in &mut oneshots {
                if os.bus_name.is_some() {
                    continue;
                }
                // Not yet reached this block, or already played out.
                if os.start_sample >= block_end {
                    continue;
                }
                // Sample within the block where this voice first sounds.
                let local = os.start_sample.saturating_sub(block_start) as usize;
                if local >= block_size {
                    continue;
                }
                if !os.started {
                    os.sampler.trigger();
                    os.started = true;
                }
                let sub_len = block_size - local;
                os.sampler.render_stereo(
                    sample_rate,
                    &mut self.oneshot_buffer[..sub_len],
                    &mut self.oneshot_buffer_right[..sub_len],
                );

                // Track-strip routing (sprint 565): a clip that belongs to a
                // track gets that track's inserts, volume, and pan before it is
                // summed. The inserts run in stereo, so the image survives, and
                // pan is a balance of the two sides. A clip with no strip goes
                // straight to the master.
                let (vol_l, vol_r) = if let Some(strip) = os.strip.as_mut() {
                    Self::apply_stereo_effects(
                        &mut strip.inserts,
                        &mut self.stereo_frames,
                        &mut self.stereo_scratch,
                        &mut self.oneshot_buffer[..sub_len],
                        &mut self.oneshot_buffer_right[..sub_len],
                        stereo::BlockClock {
                            sample_rate,
                            time_samples: self.time_samples,
                            tempo: self.tempo,
                            time_sig: self.time_sig,
                            tempo_map: &self.tempo_map,
                            mod_sources: None,
                        },
                        &mut self.buffers,
                    );
                    let (pan_l, pan_r) = Self::stereo_balance_gains(strip.pan);
                    (strip.volume * pan_l, strip.volume * pan_r)
                } else {
                    (1.0, 1.0)
                };

                if stereo_output {
                    for i in 0..sub_len {
                        self.track_mix_left_buffer[local + i] += self.oneshot_buffer[i] * vol_l;
                        self.track_mix_right_buffer[local + i] +=
                            self.oneshot_buffer_right[i] * vol_r;
                    }
                } else {
                    // Mono output: sum the two channels down. For a mono clip
                    // with no strip L == R, so this is the pre-existing
                    // single-channel value. With a strip the pan gains still
                    // apply per channel before the downmix.
                    for i in 0..sub_len {
                        let mono = 0.5
                            * (self.oneshot_buffer[i] * vol_l
                                + self.oneshot_buffer_right[i] * vol_r);
                        self.track_mix_buffer[local + i] += mono;
                    }
                }
            }
            self.oneshots = oneshots;
        }

        // Process untracked voices (legacy path: voices without track_id).
        let mut untracked_has_signal = false;
        if has_untracked || has_global_effects {
            let mut untracked_buffer = std::mem::take(&mut self.untracked_buffer);
            untracked_buffer.resize(block_size, 0.0);
            if has_untracked {
                let untracked = self.voices.process_untracked(block_size, sample_rate);
                let len = untracked_buffer.len().min(untracked.len());
                untracked_buffer[..len].copy_from_slice(&untracked[..len]);
                if len < untracked_buffer.len() {
                    untracked_buffer[len..].fill(0.0);
                }
            } else {
                untracked_buffer.fill(0.0);
            }
            // Apply legacy global effects to untracked voices.
            // Keep this path active if effects exist so stateful tails can decay.
            self.apply_effects(&mut untracked_buffer);
            self.untracked_buffer = untracked_buffer;
            untracked_has_signal = true;
        }

        // Master FX chain — applied to the pre-output mix, post per-track
        // panning and untracked-voice summing. Runs on interleaved stereo, so
        // linked dynamics see both sides.
        let mut master_interleaved = false;
        if !self.master_effects.is_empty() {
            self.feed_master_followers(block_size);
            // Pre-sum the untracked voices into the same mix the listener
            // will hear, so master FX sees the full pre-output signal.
            if stereo_output {
                let n = block_size.min(self.track_mix_left_buffer.len()).min(self.track_mix_right_buffer.len());
                if self.stereo_frames.len() < 2 * n {
                    self.stereo_frames.resize(2 * n, 0.0);
                }
                let buf = &mut self.stereo_frames[..2 * n];
                match (graph_has_signal, untracked_has_signal) {
                    (false, false) => {
                        for i in 0..n {
                            buf[2 * i] = self.track_mix_left_buffer[i];
                            buf[2 * i + 1] = self.track_mix_right_buffer[i];
                        }
                    }
                    (true, false) => {
                        for i in 0..n {
                            let g = self.graph_output_buffer[i];
                            buf[2 * i] = self.track_mix_left_buffer[i] + g;
                            buf[2 * i + 1] = self.track_mix_right_buffer[i] + g;
                        }
                    }
                    (false, true) => {
                        for i in 0..n {
                            let u = self.untracked_buffer[i];
                            buf[2 * i] = self.track_mix_left_buffer[i] + u;
                            buf[2 * i + 1] = self.track_mix_right_buffer[i] + u;
                        }
                    }
                    (true, true) => {
                        for i in 0..n {
                            let gu = self.graph_output_buffer[i] + self.untracked_buffer[i];
                            buf[2 * i] = self.track_mix_left_buffer[i] + gu;
                            buf[2 * i + 1] = self.track_mix_right_buffer[i] + gu;
                        }
                    }
                }
                stereo::run_chain_interleaved(
                    &mut self.master_effects,
                    stereo::BlockClock {
                        sample_rate,
                        time_samples: self.time_samples,
                        tempo: self.tempo,
                        time_sig: self.time_sig,
                        tempo_map: &self.tempo_map,
                        mod_sources: None,
                    },
                    &mut self.buffers,
                    buf,
                    &mut self.stereo_scratch,
                );
                // Keep the post-FX interleaved stereo frames in `self.stereo_frames`
                // so the output loop reads them directly without de-interleaving.
                master_interleaved = true;
                graph_has_signal = false;
                untracked_has_signal = false;
            } else {
                let mut mono = std::mem::take(&mut self.track_mix_buffer);
                if graph_has_signal {
                    for i in 0..block_size.min(mono.len()) {
                        mono[i] += self.graph_output_buffer[i];
                    }
                }
                if untracked_has_signal {
                    for i in 0..block_size.min(mono.len()) {
                        mono[i] += self.untracked_buffer[i];
                    }
                }
                Self::apply_master_effects(
                    &mut self.master_effects,
                    &mut self.master_effect_buffer,
                    &mut mono,
                    stereo::BlockClock {
                        sample_rate,
                        time_samples: self.time_samples,
                        tempo: self.tempo,
                        time_sig: self.time_sig,
                        tempo_map: &self.tempo_map,
                        mod_sources: None,
                    },
                    &mut self.buffers,
                );
                self.track_mix_buffer = mono;
                graph_has_signal = false;
                untracked_has_signal = false;
            }
        }

        // Copy to output (interleaved channels)
        if channels == 0 {
            output.fill(0.0);
            self.time_samples += block_size as u64;
            return;
        }
        let frame_capacity = output.len() / channels;
        let frames = block_size.min(frame_capacity);

        if channels == 1 {
            for i in 0..frames {
                let mut mixed = self.track_mix_buffer[i];
                if graph_has_signal {
                    mixed += self.graph_output_buffer[i];
                }
                if untracked_has_signal {
                    mixed += self.untracked_buffer[i];
                }
                let gain = self.master_out[0].advance();
                self.master_out[1].advance();
                let s = self.finish_sample(mixed, gain);
                output[i] = s;
                if s.abs() >= QUIET_LEVEL {
                    self.quiet_frames = 0;
                } else {
                    self.quiet_frames += 1;
                }
            }
        } else if master_interleaved && channels == 2 {
            let mut quiet = self.quiet_frames;
            for (frame, pair) in output[..frames * 2]
                .chunks_exact_mut(2)
                .zip(self.stereo_frames[..frames * 2].chunks_exact(2))
            {
                let gain_l = self.master_out[0].advance();
                let gain_r = self.master_out[1].advance();
                let left = self.finish_sample(pair[0], gain_l);
                let right = self.finish_sample(pair[1], gain_r);
                frame[0] = left;
                frame[1] = right;
                if left.abs() >= QUIET_LEVEL || right.abs() >= QUIET_LEVEL {
                    quiet = 0;
                } else {
                    quiet += 1;
                }
            }
            self.quiet_frames = quiet;
        } else {
            let mut quiet = self.quiet_frames;
            for (i, frame) in output.chunks_exact_mut(channels).take(frames).enumerate() {
                let (raw_l, raw_r) = if master_interleaved {
                    (self.stereo_frames[2 * i], self.stereo_frames[2 * i + 1])
                } else {
                    let mut extra = 0.0;
                    if graph_has_signal {
                        extra += self.graph_output_buffer[i];
                    }
                    if untracked_has_signal {
                        extra += self.untracked_buffer[i];
                    }
                    (
                        self.track_mix_left_buffer[i] + extra,
                        self.track_mix_right_buffer[i] + extra,
                    )
                };
                let gain_l = self.master_out[0].advance();
                let gain_r = self.master_out[1].advance();
                let left = self.finish_sample(raw_l, gain_l);
                let right = self.finish_sample(raw_r, gain_r);
                frame[0] = left;
                frame[1] = right;
                if channels > 2 {
                    // Downstream surround channels get the already-clipped L/R average;
                    // their average is guaranteed ≤ 1.0.
                    let mono = (left + right) * 0.5;
                    for sample in frame.iter_mut().skip(2) {
                        *sample = mono;
                    }
                }
                if frame.iter().any(|v| v.abs() >= QUIET_LEVEL) {
                    quiet = 0;
                } else {
                    quiet += 1;
                }
            }
            self.quiet_frames = quiet;
        }

        // Zero any tail samples if caller provided a non-block-sized buffer.
        let written = frames * channels;
        if written < output.len() {
            output[written..].fill(0.0);
        }

        self.time_samples += block_size as u64;
    }

    #[inline]
    fn constant_power_pan_gains(pan: f32) -> (f32, f32) {
        stereo::constant_power_pan_gains(pan)
    }

    /// Stereo *balance* gains for an already-stereo source (sprint 565 clip
    /// strips). Unlike the constant-power pan law used to place a mono voice in
    /// the field, a balance leaves the centre at UNITY on both channels — so a
    /// centred clip passes through exactly as the sprint-564 direct-to-master
    /// path did, preserving the recorded L/R image — and only attenuates the
    /// far channel as the control moves off centre. `pan = -1` → (1, 0),
    /// `pan = 0` → (1, 1), `pan = +1` → (0, 1).
    #[inline]
    fn stereo_balance_gains(pan: f32) -> (f32, f32) {
        let p = pan.clamp(-1.0, 1.0);
        if p <= 0.0 {
            (1.0, 1.0 + p)
        } else {
            (1.0 - p, 1.0)
        }
    }

    /// Soft-clip a master-bus sample to the range `[-1.0, 1.0]`.
    ///
    /// Below ±0.99 (≈ −0.09 dBFS) the function is a pure unity-gain bypass —
    /// well-mixed content passes through completely unaltered.  Above that
    /// threshold a `tanh`-based knee smoothly compresses the excess to keep
    /// the output strictly within `[-1.0, 1.0]`, preventing hard digital
    /// clipping in downstream consumers (audio drivers, encoders, etc.) when
    /// multiple polyphonic voices or tracks sum above 0 dBFS.
    ///
    /// This is the last stage before samples are written to the output buffer;
    /// it is **not** a creative effect and should remain inaudible during
    /// normal operation.
    #[inline]
    /// Convert a dB value to a linear amplitude multiplier.
    fn db_to_linear(db: f64) -> f64 {
        10.0_f64.powf(db / 20.0)
    }

    fn master_soft_clip(x: f32) -> f32 {
        // Sanitize non-finite values (NaN or Inf) before they reach the output
        // buffer.  A buggy effect chain can produce NaN; left unchecked it
        // corrupts the entire WAV and crashes audio hosts.  Silencing the
        // sample is the least-bad recovery — it's audible as a dropout but
        // doesn't destroy downstream audio.
        if !x.is_finite() {
            return 0.0;
        }
        const THRESHOLD: f32 = 0.99;
        const KNEE: f32 = 1.0 - THRESHOLD; // 0.01
        let abs = x.abs();
        if abs <= THRESHOLD {
            x
        } else {
            x.signum() * (THRESHOLD + KNEE * ((abs - THRESHOLD) / KNEE).tanh())
        }
    }

    /// Apply one event. `offset` is the frame of the next block at which it
    /// takes effect. `None` applies it at once, before the next block.
    fn handle_event(&mut self, event: ScheduledEvent, offset: Option<usize>) {
        match event.event {
            MusicalEvent::NoteOn { pitch, velocity, voice, waveform, adsr, track_id, pitch_env, drum, pan, expression, } => {
                let track_idx = track_id.and_then(|tid| self.track_indices.get(&tid).copied());
                let voice_node = track_idx
                    .and_then(|idx| self.tracks.get(idx))
                    .and_then(|t| t.voice_node);
                // Per-note pan routing. A voice-pool track carries pan per
                // voice in its two lanes, so simultaneous notes at different
                // pans keep their own places, through track effects and buses
                // alike. A VoiceManager (drum) track has no voice pool, so a
                // note's pan moves the whole track instead.
                let per_voice_pan = voice_node.is_some();
                if let (Some(p), Some(tid)) = (pan, track_id) {
                    if !per_voice_pan {
                        // PL-000021 fix (sprint 369): use set_track_pan (not a bare
                        // field write) so bus-routed tracks' GainNodes update too.
                        self.set_track_pan(tid, p);
                    }
                }

                if let Some(node_id) = voice_node {
                    // Route to the VoicePoolNode in the graph. Dispatch through the
                    // Processor trait so the graph (not the engine) owns the pool.
                    let note_pan = if per_voice_pan { pan.unwrap_or(0.0) } else { 0.0 };
                    if let Some(node) = self.graph.get_node_mut(node_id) {
                        match offset {
                            Some(at) => node.processor.note_on_at(at, voice, pitch, velocity, note_pan, adsr, expression),
                            None => node.processor.start_note(voice, pitch, velocity, note_pan, adsr, expression),
                        }
                    }
                } else {
                    // Route to the VoiceManager. The voice is picked now, when
                    // the note starts, because only now is it known which
                    // voices are still sounding.
                    let note = voice;
                    let at = offset.unwrap_or(0);
                    // A drum in a choke group cuts off the other drums of its
                    // group on this track at the frame where it starts, as a
                    // closed hat stops an open one.
                    if let (Some(group), Some(tid)) = (drum.and_then(|d| d.choke_group()), track_id) {
                        self.voices.choke_at(tid, group, at);
                    }
                    let voice = self.voices.allocate_at(at);
                    self.note_voices.retain(|_, playing| *playing != voice);
                    self.note_voices.insert(note, voice);
                    if let Some(v) = self.voices.get_mut(voice) {
                        v.waveform = waveform;
                        v.track_id = track_id;
                        v.drum = drum;
                        v.start_offset = at;
                        if let Some((attack, decay, sustain, release)) = adsr {
                            let sr = self.config.sample_rate;
                            v.attack = (attack * sr) as u64;
                            v.decay = (decay * sr) as u64;
                            v.sustain = sustain;
                            v.release = (release * sr) as u64;
                        }
                        // Set pitch envelope for drum synthesis
                        if let Some((start_hz, end_hz, decay_sec)) = pitch_env {
                            let sr = self.config.sample_rate;
                            v.pitch_env = Some((start_hz, end_hz, (decay_sec * sr) as u64));
                        }
                    }
                    self.voices
                        .note_on_expressive(voice, pitch, velocity, expression);
                }
            }
            MusicalEvent::NoteOff { voice, pitch, track_id, } => {
                let track_idx = track_id.and_then(|tid| self.track_indices.get(&tid).copied());
                let voice_node = track_idx
                    .and_then(|idx| self.tracks.get(idx))
                    .and_then(|t| t.voice_node);

                if let Some(node_id) = voice_node {
                    if let Some(node) = self.graph.get_node_mut(node_id) {
                        match offset {
                            Some(at) => node.processor.note_off_at(at, voice, pitch),
                            None => node.processor.release_note(voice, pitch),
                        }
                    }
                } else if let Some(playing) = self.note_voices.remove(&voice) {
                    self.voices.note_off_at(playing, offset.unwrap_or(0));
                }
            }
            MusicalEvent::ParamChange { node_id, param, value, } => {
                let nid = graph::NodeId(node_id);
                if let Some(node) = self.graph.get_node_mut(nid) {
                    node.processor.set_param(param, value);
                }
            }
            MusicalEvent::ContextChange { name: _, value: _ } => {
                // Update context
            }
            MusicalEvent::SectionStart { id: _ } => {
                // Handle section start
            }
        }
    }

    /// Capture live-note templates from the pending scheduled `NoteOn` events.
    pub fn capture_note_templates(&self) -> Vec<NoteTemplate> {
        self.scheduler.capture_note_templates()
    }

    /// Number of audio regions already materialized for sample-accurate
    /// playback. Native Browser preview uses this to distinguish a truthful
    /// audio-region graph from an empty or failed note-preview graph.
    pub fn prepared_oneshot_count(&self) -> usize {
        self.oneshots.len()
    }

    /// Query the first pending live-note template for a runtime track.
    pub fn note_template_for_track(&self, track_id: Option<u32>) -> Option<NoteTemplate> {
        self.scheduler.note_template_for_track(track_id)
    }

    /// Remove prepared timeline events while retaining the configured graph,
    /// tracks, processors, and their state for immediate live rendering.
    pub fn clear_timeline(&mut self) {
        // What the timeline lets go of goes to the hand-back ring, because a
        // host may clear the timeline from its audio callback. The vectors
        // keep their room.
        self.scheduler.clear();
        let retirer = self.graph.retirer_mut();
        self.scheduler.hand_back(retirer);
        for clip in self.scheduled_oneshots.drain(..) {
            retirer.retire(retire::Retired::Clip(RetiredClip(ClipParts::Scheduled(clip))));
        }
        for clip in self.oneshots.drain(..) {
            retirer.retire(retire::Retired::Clip(RetiredClip(ClipParts::Prepared(clip))));
        }
        self.song_duration_samples = None;
        self.song_last_event_samples = None;
    }

    /// Trigger a note immediately through the same event path used by scheduled
    /// playback.
    #[must_use = "the live-note handle is needed to release the note"]
    pub fn note_on_now(
        &mut self,
        pitch: u8,
        velocity: f64,
        pan: f32,
        template: NoteTemplate,
    ) -> LiveNoteHandle {
        let voice = VoiceId::new();
        let handle = LiveNoteHandle {
            voice,
            pitch,
            track_id: template.track_id,
        };
        self.handle_event(ScheduledEvent {
            time_samples: self.time_samples,
            event: MusicalEvent::NoteOn {
                pitch,
                velocity,
                voice,
                waveform: template.waveform,
                adsr: template.adsr,
                track_id: template.track_id,
                pitch_env: template.pitch_env,
                drum: template.drum,
                pan: Some(pan),
                expression: NoteExpression::default(),
            },
        }, None);
        handle
    }

    /// Release an immediately triggered note through the scheduled event path.
    pub fn note_off_now(&mut self, handle: LiveNoteHandle) {
        self.handle_event(ScheduledEvent {
            time_samples: self.time_samples,
            event: MusicalEvent::NoteOff {
                voice: handle.voice,
                pitch: handle.pitch,
                track_id: handle.track_id,
            },
        }, None);
    }

    /// Apply a signed semitone pitch bend to every configured voice source.
    /// Active notes update immediately and later notes inherit the bend.
    pub fn pitch_bend_now(&mut self, semitones: f32) {
        self.voices.pitch_bend(semitones);
        for track in &self.tracks {
            if let Some(node_id) = track.voice_node {
                if let Some(node) = self.graph.get_node_mut(node_id) {
                    node.processor.pitch_bend(semitones);
                }
            }
        }
    }

    /// Release all currently held notes through their production voice
    /// implementations, and drop every note that has not started yet, so no
    /// note sounds on after the stop. Envelope and downstream effect tails
    /// remain active. A later note-off for a dropped note does nothing.
    pub fn stop_all_now(&mut self) {
        self.voices.stop_all();
        self.note_voices.clear();
        for track in &self.tracks {
            if let Some(node_id) = track.voice_node {
                if let Some(node) = self.graph.get_node_mut(node_id) {
                    node.processor.stop_all();
                }
            }
        }
    }

    /// Schedule a note with default waveform.
    #[must_use = "the VoiceId is needed to trigger an early note_off; discarding it prevents manual release"]
    pub fn schedule_note(
        &mut self,
        pitch: u8,
        velocity: f64,
        start_time: u64,
        duration_samples: u64,
    ) -> VoiceId {
        self.schedule_note_with(pitch, velocity, start_time, duration_samples, NoteSound::default())
    }

    /// Schedule a note at `start_time` for `duration_samples` that sounds as
    /// `sound` says. The duration and the tempo are copied into the
    /// expression, so its normalized ranges follow the note's length.
    #[must_use = "the VoiceId is needed to trigger an early note_off; discarding it prevents manual release"]
    pub fn schedule_note_with(
        &mut self,
        pitch: u8,
        velocity: f64,
        start_time: u64,
        duration_samples: u64,
        sound: NoteSound,
    ) -> VoiceId {
        let NoteSound { waveform, adsr, track_id, pitch_env, drum, pan, mut expression } = sound;
        let voice = VoiceId::new();
        expression.duration_samples = duration_samples;
        expression.tempo_bpm = self.tempo;
        self.schedule_reserved(ScheduledEvent {
            time_samples: start_time,
            event: MusicalEvent::NoteOn {
                pitch,
                velocity,
                voice,
                waveform,
                adsr,
                track_id,
                pitch_env,
                drum,
                pan,
                expression,
            },
        });
        self.schedule_reserved(ScheduledEvent {
            time_samples: start_time + duration_samples,
            event: MusicalEvent::NoteOff { voice, pitch, track_id },
        });
        self.reserve_pool_events();
        voice
    }

    /// Schedule a note with all parameters including pitch envelope.
    ///
    /// Takes the settings one by one. [`AudioEngine::schedule_note_with`]
    /// takes them as one [`NoteSound`].
    #[must_use = "the VoiceId is needed to trigger an early note_off; discarding it prevents manual release"]
    #[allow(clippy::too_many_arguments)] // positional form of `schedule_note_with`
    pub fn schedule_note_full(
        &mut self,
        pitch: u8,
        velocity: f64,
        start_time: u64,
        duration_samples: u64,
        waveform: Waveform,
        adsr: Option<(f64, f64, f32, f64)>,
        track_id: Option<u32>,
        pitch_env: Option<(f64, f64, f64)>,
        pan: Option<f32>,
    ) -> VoiceId {
        let sound = NoteSound { waveform, adsr, track_id, pitch_env, pan, ..NoteSound::default() };
        self.schedule_note_with(pitch, velocity, start_time, duration_samples, sound)
    }

    /// Schedule a note with a per-voice expression gesture.
    ///
    /// Takes the settings one by one. [`AudioEngine::schedule_note_with`]
    /// takes them as one [`NoteSound`].
    #[allow(clippy::too_many_arguments)] // positional form of `schedule_note_with`
    pub fn schedule_note_expressive(
        &mut self,
        pitch: u8,
        velocity: f64,
        start_time: u64,
        duration_samples: u64,
        waveform: Waveform,
        adsr: Option<(f64, f64, f32, f64)>,
        track_id: Option<u32>,
        pitch_env: Option<(f64, f64, f64)>,
        pan: Option<f32>,
        expression: NoteExpression,
    ) -> VoiceId {
        let sound = NoteSound { waveform, adsr, track_id, pitch_env, drum: None, pan, expression };
        self.schedule_note_with(pitch, velocity, start_time, duration_samples, sound)
    }

    /// Schedule `event` and give the voice pools room for it.
    pub fn schedule_event(&mut self, event: ScheduledEvent) {
        self.schedule_reserved(event);
        self.reserve_pool_events();
    }

    /// The engine's scheduler, to read what is scheduled.
    pub fn scheduler(&self) -> &Scheduler {
        &self.scheduler
    }

    /// Free everything the audio thread handed back: processors replaced in
    /// the graph and note expressions voices stopped using. Returns how many
    /// items it freed.
    ///
    /// The audio thread never frees memory. It hands what it stops using to
    /// a ring of fixed size, and this call empties the ring on the calling
    /// thread. A host that runs [`AudioEngine::process`] in an audio callback
    /// calls this from another thread, through a clone of
    /// [`AudioEngine::retire_collector`], for example every 100 ms. The ring
    /// grows when notes are scheduled, so it never fills, and whatever is
    /// still in it is freed when the engine is dropped. An offline render calls it between blocks.
    pub fn collect_retired(&self) -> usize {
        self.graph.collect_retired()
    }

    /// A reader of the hand-back ring, to free its items from another thread
    /// with [`retire::RetireCollector::collect`].
    pub fn retire_collector(&self) -> retire::RetireCollector {
        self.graph.retire_collector()
    }

    /// Schedule `event`, and reserve room in the hand-back ring for its
    /// expression, which comes back once the note is over.
    fn schedule_reserved(&mut self, event: ScheduledEvent) {
        if matches!(&event.event, MusicalEvent::NoteOn { expression, .. } if expression.holds_memory()) {
            self.graph.retirer_mut().reserve(1);
        }
        self.scheduler.schedule(event);
    }

    /// Give every voice pool's event queue room for the most events one
    /// block can hold, from what is pending. The engine's scheduling methods
    /// call it, so the audio callback never grows a queue.
    pub fn reserve_pool_events(&mut self) {
        let needed = self.scheduler.most_events_per_block().max(MIN_POOL_EVENTS);
        if needed <= self.pool_events_reserved {
            return;
        }
        for track in &self.tracks {
            if let Some(node) = track.voice_node.and_then(|id| self.graph.get_node_mut(id)) {
                node.processor.reserve_events(needed);
            }
        }
        self.voices.reserve_outbox(needed);
        self.pool_events_reserved = needed;
    }

    /// Schedule one hit of a drum. The hit plays to its natural end, so the
    /// note's duration only places its note-off and scales the expression's
    /// ranges.
    #[allow(clippy::too_many_arguments)] // positional form of `schedule_note_with`
    pub fn schedule_drum_note(
        &mut self,
        pitch: u8,
        velocity: f64,
        start_time: u64,
        duration_samples: u64,
        drum: DrumModel,
        track_id: Option<u32>,
        pan: Option<f32>,
        expression: NoteExpression,
    ) -> VoiceId {
        let sound = NoteSound { waveform: drum.waveform(), track_id, drum: Some(drum), pan, expression, ..NoteSound::default() };
        self.schedule_note_with(pitch, velocity, start_time, duration_samples, sound)
    }

    /// Register a track with its owned effect processors.
    ///
    /// Effects start in the legacy alternating-buffer path. If a graph-based
    /// voice source is later attached via `set_track_synth_voices` or
    /// `set_track_synth_output`, the engine attempts to migrate the effect
    /// chain into the signal graph so it can participate in bus/master
    /// routing. The migration is best-effort: if any effect doesn't implement
    /// `clone_processor`, the track stays on the legacy path.
    #[must_use = "the track ID is the only handle for set_track_volume, set_track_pan, set_track_synth_voices, etc."]
    pub fn register_track(&mut self, mut effects: Vec<Box<dyn graph::Processor>>) -> u32 {
        self.prepare_all(&mut effects);
        let track_id = self.next_track_id;
        self.next_track_id += 1;
        let idx = self.tracks.len();
        self.tracks.push(TrackState {
            track_id,
            name: None,
            group: None,
            fader: None,
            effects,
            effect_nodes: Vec::new(),
            volume: 1.0,
            pan: 0.0,
            voice_node: None,
            synth_output_node: None,
            track_output_node: None,
            routed_to_bus: false,
            bus_send_gain_nodes: Vec::new(),
            bus_send_gain_nodes_r: Vec::new(),
            injectable_node: None,
            source_was_active: false,
            last_block_rms: 0.0,
        });
        self.track_indices.insert(track_id, idx);
        self.active_track_flags.resize(self.tracks.len(), false);
        track_id
    }

    /// Put `effects` in front of the track's own effects. A synth's stages
    /// after its `adsr` use this so they process the sum of the track's notes.
    /// Call it before `set_track_synth_voices`, which moves the effects into
    /// the signal graph.
    pub fn prepend_track_effects(&mut self, track_id: u32, mut effects: Vec<Box<dyn graph::Processor>>) {
        self.prepare_all(&mut effects);
        if let Some(&idx) = self.track_indices.get(&track_id) {
            self.tracks[idx].effects.splice(0..0, effects);
        }
    }

    /// Migrate this track's owned effect chain into the signal graph as one
    /// two-lane `StereoFxNode` fed by `head_node` (the track's voice/synth
    /// output). On success the legacy `effects` vector is cleared and
    /// `track_output_node` is set to the new node (or `head_node` if the chain
    /// is empty). On failure (any effect can't be cloned into the graph) the
    /// track stays on the legacy alternating-buffer path.
    fn migrate_effects_to_graph(&mut self, idx: usize, head_node: graph::NodeId) {
        // The engine reads the track's source and output, so the graph keeps
        // them, and everything that feeds them, running.
        self.graph.pin(head_node);
        if self.tracks[idx].effects.is_empty() {
            self.tracks[idx].track_output_node = Some(head_node);
            return;
        }

        let Some(cloned) = self.tracks[idx]
            .effects
            .iter()
            .map(|proc| proc.clone_processor())
            .collect::<Option<Vec<_>>>()
        else {
            return; // stay on legacy path
        };

        let fx = self.graph.add_node(Box::new(stereo::StereoFxNode::lanes(cloned, self.config.block_size)));
        self.graph.connect(head_node, fx);
        self.graph.pin(fx);

        self.tracks[idx].effects.clear();
        self.tracks[idx].effect_nodes = vec![fx];
        self.tracks[idx].track_output_node = Some(fx);
    }

    /// Set a synth voice pool for a track (for polyphonic graph synths).
    ///
    /// The pool is wrapped in a `VoicePoolNode` and added to the signal graph
    /// so its audio output is a real graph node that can be wired into bus FX
    /// chains, sends, and master routing. The previous design kept pools
    /// outside the graph entirely, which is why bus FX was bypassed for the
    /// DAW's track-based playback (see `planning/master-fx-investigation.md`).
    pub fn set_track_synth_voices(&mut self, track_id: u32, mut pool: SynthVoicePool) {
        if let Some(&idx) = self.track_indices.get(&track_id) {
            pool.reserve_events(self.pool_events_reserved.max(MIN_POOL_EVENTS));
            let node_id = self.graph.add_node(Box::new(VoicePoolNode::new(pool)));
            self.tracks[idx].voice_node = Some(node_id);
            self.migrate_effects_to_graph(idx, node_id);
        }
    }

    /// Play a track's notes through a kit. Like a voice pool, the kit is a
    /// graph node, so the track's effects, buses and sends follow it.
    /// Returns the kit's node, or `None` when no track has `track_id`.
    pub fn set_track_kit(&mut self, track_id: u32, mut kit: kit::KitNode) -> Option<graph::NodeId> {
        let &idx = self.track_indices.get(&track_id)?;
        kit.reserve_events(self.pool_events_reserved.max(MIN_POOL_EVENTS));
        kit.prepare(self.config.sample_rate, self.config.block_size);
        let node_id = self.graph.add_node(Box::new(kit));
        self.tracks[idx].voice_node = Some(node_id);
        self.migrate_effects_to_graph(idx, node_id);
        Some(node_id)
    }

    /// Set the monophonic synth output node for a track.
    pub fn set_track_synth_output(&mut self, track_id: u32, node_id: graph::NodeId) {
        if let Some(&idx) = self.track_indices.get(&track_id) {
            self.tracks[idx].synth_output_node = Some(node_id);
            self.migrate_effects_to_graph(idx, node_id);
        }
    }

    /// Register an `InjectableNode` as the audio source for a DrumSynth track.
    ///
    /// DrumSynth tracks (kick, snare, hats) render through the VoiceManager
    /// rather than through a graph-based synth closure, so they normally can't
    /// be wired into bus effects chains (which require `track_output_node`).
    /// This method bridges that gap: the InjectableNode becomes the track's
    /// graph source, receives the VoiceManager output each block via
    /// `SignalGraph::inject_audio`, and is then processed by the normal graph
    /// topology — enabling bus FX (compressor, transient shaper) on drums.
    ///
    /// Must be called before `wire_track_to_bus` so the track's
    /// `track_output_node` is set when the bus wiring runs.
    pub fn set_track_injectable_node(&mut self, track_id: u32, node_id: graph::NodeId) {
        if let Some(&idx) = self.track_indices.get(&track_id) {
            self.tracks[idx].injectable_node = Some(node_id);
            // Migrate any owned effect processors into the graph starting from
            // the InjectableNode so that track-level FX (reverb on snare, etc.)
            // also run in the graph and participate in bus routing.
            self.migrate_effects_to_graph(idx, node_id);
        }
    }

    /// Set track volume in linear gain. A bus-routed track also updates the
    /// `TrackSend` nodes that feed its buses.
    pub fn set_track_volume(&mut self, track_id: u32, volume: f32) {
        if let Some(&idx) = self.track_indices.get(&track_id) {
            let v = volume.max(0.0);
            self.tracks[idx].volume = v;
            self.update_track_sends(idx, "volume", v);
        }
    }

    /// Set track pan position (-1.0 left to 1.0 right). A bus-routed track
    /// also updates the `TrackSend` nodes that feed its buses.
    pub fn set_track_pan(&mut self, track_id: u32, pan: f32) {
        if let Some(&idx) = self.track_indices.get(&track_id) {
            let pan = pan.clamp(-1.0, 1.0);
            self.tracks[idx].pan = pan;
            self.update_track_sends(idx, "pan", pan);
        }
    }

    fn update_track_sends(&mut self, idx: usize, param: &str, value: f32) {
        let track = &self.tracks[idx];
        for &id in track.bus_send_gain_nodes.iter().chain(&track.bus_send_gain_nodes_r) {
            if let Some(node) = self.graph.get_node_mut(id) {
                node.processor.set_param(param, value);
            }
        }
    }

    /// Create a mixing bus and reserve its meter before playback begins.
    pub fn create_bus(&mut self, name: &str) -> NodeId {
        self.last_bus_rms.insert(name.to_owned(), 0.0);
        self.graph.create_bus(name)
    }

    /// Make a track an input of the named bus. An input is exclusive: the
    /// track reaches the master only through this bus (and any other bus it is
    /// an input of), so the engine stops adding it to the master directly.
    ///
    /// `send_level` is a linear gain on top of the track's volume and pan.
    /// The bus must exist and the track must have a graph output node (set by
    /// `set_track_synth_voices`, `set_track_synth_output` or
    /// `set_track_injectable_node`). Returns `false` and changes nothing
    /// otherwise.
    pub fn wire_track_to_bus(&mut self, track_id: u32, bus_name: &str, send_level: f32) -> bool {
        let Some(&idx) = self.track_indices.get(&track_id) else { return false };
        if !self.connect_track_to_bus(idx, bus_name, send_level) {
            return false;
        }
        self.tracks[idx].routed_to_bus = true;
        true
    }

    /// Send a copy of a track into the named bus at `send_level`, the way a
    /// mixer's aux send does. The track keeps its own path: to the master, or
    /// to the bus it is an input of. The copy is taken after the track's
    /// volume and pan.
    ///
    /// Returns `false` and changes nothing when the bus or the track's graph
    /// output node does not exist.
    pub fn send_track_to_bus(&mut self, track_id: u32, bus_name: &str, send_level: f32) -> bool {
        let Some(&idx) = self.track_indices.get(&track_id) else { return false };
        self.connect_track_to_bus(idx, bus_name, send_level)
    }

    /// Connect a track's output node into a bus's left and right sums through
    /// two `TrackSend` nodes that carry its volume, pan and `send_level`.
    fn connect_track_to_bus(&mut self, idx: usize, bus_name: &str, send_level: f32) -> bool {
        let Some(output_node) = self.tracks[idx].track_output_node else { return false };
        let volume = self.tracks[idx].volume;
        let pan = self.tracks[idx].pan;

        // A one-lane track is placed with the constant-power pan law. A
        // two-lane track (a voice pool, a stereo effect chain) keeps its own
        // width around the pan position.
        let mono = self.config.channels < 2;
        let send_l = self
            .graph
            .add_node(Box::new(stereo::TrackSend::new(false, volume, pan, send_level).for_mono_render(mono)));
        let send_r = self
            .graph
            .add_node(Box::new(stereo::TrackSend::new(true, volume, pan, send_level).for_mono_render(mono)));
        self.graph.connect(output_node, send_l);
        self.graph.connect(output_node, send_r);

        if self.graph.send_stereo_to_bus(send_l, send_r, bus_name) {
            self.tracks[idx].bus_send_gain_nodes.push(send_l);
            self.tracks[idx].bus_send_gain_nodes_r.push(send_r);
            return true;
        }

        // The bus does not exist. Remove the send nodes again.
        self.graph.remove_node(send_l);
        self.graph.remove_node(send_r);
        false
    }

    /// Register a named modulation source (LFO, step sequencer, etc.).
    pub fn register_mod_source(&mut self, name: &str, processor: Box<dyn graph::Processor>) {
        self.mod_registry.register(name, processor);
        self.mod_registry.prepare(self.config.sample_rate, self.config.block_size);
    }

    /// Give the clip scheduled last its own tempo, so it is stretched to the
    /// song's beats when the song is prepared.
    pub fn follow_last_scheduled(&mut self, follow: std::sync::Arc<follow::FollowTempo>) {
        if let Some(last) = self.scheduled_oneshots.last_mut() {
            last.follow = Some(follow);
        }
    }

    /// Schedule a one-shot event (sample trigger, etc.) at a specific beat.
    pub fn schedule_oneshot(&mut self, sample: std::sync::Arc<sample::SampleData>, beat: f64) {
        self.graph.retirer_mut().reserve(1);
        self.scheduled_oneshots.push(ScheduledOneshot::new(sample, beat));
    }

    /// Schedule a stereo one-shot into a named bus. The bus owns all lane FX.
    pub fn schedule_oneshot_to_bus(
        &mut self,
        sample: std::sync::Arc<sample::SampleData>,
        beat: f64,
        bus_name: String,
    ) {
        if !self.bus_sample_inject.contains_key(&bus_name) {
            let left = self
                .graph
                .add_node(Box::new(graph::InjectableNode::new(self.config.block_size)));
            let right = self
                .graph
                .add_node(Box::new(graph::InjectableNode::new(self.config.block_size)));
            if !self.graph.send_stereo_to_bus(left, right, &bus_name) {
                return;
            }
            let block_size = self.config.block_size;
            self.bus_sample_inject.insert(
                bus_name.clone(),
                BusInject { left, right, mix_left: vec![0.0; block_size], mix_right: vec![0.0; block_size] },
            );
        }
        self.graph.retirer_mut().reserve(1);
        self.scheduled_oneshots.push(ScheduledOneshot { bus: Some(bus_name), ..ScheduledOneshot::new(sample, beat) });
    }

    /// Schedule a stripped stereo one-shot into a named aggregate lane bus.
    pub fn schedule_oneshot_with_strip_to_bus(
        &mut self,
        sample: std::sync::Arc<sample::SampleData>,
        beat: f64,
        volume: f32,
        pan: f32,
        inserts: Vec<Box<dyn graph::Processor>>,
        bus_name: String,
    ) {
        if !self.bus_sample_inject.contains_key(&bus_name) {
            let left = self
                .graph
                .add_node(Box::new(graph::InjectableNode::new(self.config.block_size)));
            let right = self
                .graph
                .add_node(Box::new(graph::InjectableNode::new(self.config.block_size)));
            if !self.graph.send_stereo_to_bus(left, right, &bus_name) {
                return;
            }
            let block_size = self.config.block_size;
            self.bus_sample_inject.insert(
                bus_name.clone(),
                BusInject { left, right, mix_left: vec![0.0; block_size], mix_right: vec![0.0; block_size] },
            );
        }
        self.graph.retirer_mut().reserve(1);
        self.scheduled_oneshots.push(ScheduledOneshot {
            strip: Some(OneshotStrip { volume, pan, inserts }),
            bus: Some(bus_name),
            ..ScheduledOneshot::new(sample, beat)
        });
    }

    /// Schedule a one-shot clip routed through its owning track's channel strip:
    /// the given `inserts` (already cloned out of the graph), `volume`, and
    /// `pan`. The clip's stereo image is preserved — inserts run per channel and
    /// pan is applied as a constant-power balance, never a mono collapse. See
    /// DAW sprint 565.
    pub fn schedule_oneshot_with_strip(
        &mut self,
        sample: std::sync::Arc<sample::SampleData>,
        beat: f64,
        volume: f32,
        pan: f32,
        inserts: Vec<Box<dyn graph::Processor>>,
    ) {
        self.graph.retirer_mut().reserve(1);
        self.scheduled_oneshots.push(ScheduledOneshot {
            strip: Some(OneshotStrip { volume, pan, inserts }),
            ..ScheduledOneshot::new(sample, beat)
        });
    }

    /// Add an effect to the active effect chain.
    pub fn add_effect(&mut self, node_id: graph::NodeId) {
        if !self.active_effects.contains(&node_id) {
            self.active_effects.push(node_id);
        }
    }

    /// Clear all active effects.
    pub fn clear_effects(&mut self) {
        self.active_effects.clear();
    }

    /// Apply active global effects to a buffer in-place.
    fn apply_effects(&mut self, buffer: &mut [f32]) {
        if self.active_effects.is_empty() {
            return;
        }
        let effects = std::mem::take(&mut self.active_effects);
        self.apply_effects_to(&effects, buffer);
        self.active_effects = effects;
    }

    /// Apply a specific effect chain to a buffer in-place.
    fn apply_effects_to(&mut self, effects: &[graph::NodeId], buffer: &mut [f32]) {
        if effects.is_empty() {
            return;
        }

        let block_size = buffer.len();
        self.effect_buffer.resize(block_size, 0.0);

        // Create a process context with modulation sources
        let mod_sources = self.mod_registry.sources();
        let has_mod = !mod_sources.is_empty();
        let ctx = ProcessContext {
            sample_rate: self.config.sample_rate,
            block_size,
            channels: 1,
            buffers: &mut self.buffers,
            time_samples: self.time_samples,
            tempo: self.tempo,
            time_sig: self.time_sig,
            tempo_map: &self.tempo_map,
            mod_sources: if has_mod { Some(mod_sources) } else { None },
        };

        // Apply each effect in order
        let mut src_is_main = true;
        for &node_id in effects {
            if let Some(node) = self.graph.get_node_mut(node_id) {
                if src_is_main {
                    let inputs: &[&[f32]] = &[buffer];
                    node.processor.process(&ctx, inputs, &mut self.effect_buffer);
                } else {
                    let inputs: &[&[f32]] = &[&self.effect_buffer];
                    node.processor.process(&ctx, inputs, buffer);
                }
                src_is_main = !src_is_main;
            }
        }

        // If the final output ended up in effect_buffer, copy once back.
        if !src_is_main {
            buffer.copy_from_slice(&self.effect_buffer);
        }
    }

    /// Set where each tempo of the song starts. While the engine processes,
    /// every effect, LFO and voice reads the tempo at the playhead from it.
    /// Read the recorded `(start_sample, bpm)` tempo segments.
    pub fn tempo_map(&self) -> &[(u64, f64)] {
        &self.tempo_map
    }

    pub fn set_tempo_map(&mut self, timeline: &[SectionTiming]) {
        self.tempo_map = timeline.iter().map(|s| (s.start_sample, s.tempo)).collect();
    }

    /// Play at `bpm` from each `(frame, bpm)` of `points`, sorted by frame.
    /// A host that runs a program at one tempo uses this to follow a song's
    /// tempo changes.
    pub fn set_tempo_points(&mut self, points: Vec<(u64, f64)>) {
        self.tempo_map = points;
    }

    /// Place notes through `map`, and read the tempo at the playhead from it.
    pub fn set_beat_map(&mut self, map: beat_map::BeatMap) {
        self.tempo_map = map.starts().map(|(_, frame, bpm)| (frame, bpm)).collect();
        self.beat_map = Some(map);
    }

    /// The song's beat map, when it has `tempo … at bar(n)` lines.
    pub fn beat_map(&self) -> Option<&beat_map::BeatMap> {
        self.beat_map.as_ref()
    }

    /// The sample `beats` after `sample`. Through the beat map when the song
    /// has one, else at the current tempo.
    pub fn sample_after(&self, sample: u64, beats: f64) -> u64 {
        match &self.beat_map {
            Some(map) => map.frame_after(sample, beats),
            None => sample + self.beats_to_samples(beats),
        }
    }

    /// The tempo in force at `sample`, or `None` when the song has no tempo map.
    fn tempo_at(&self, sample: u64) -> Option<f64> {
        let first = self.tempo_map.first()?;
        let (_, tempo) = self.tempo_map.iter().rev().find(|(start, _)| *start <= sample).unwrap_or(first);
        Some(*tempo)
    }

    /// Set tempo.
    pub fn set_tempo(&mut self, bpm: f64) {
        self.tempo = bpm;
        self.scheduler.set_tempo(bpm);
    }

    /// Set time signature.
    pub fn set_time_signature(&mut self, numerator: u8, denominator: u8) {
        self.time_sig = (numerator, denominator);
        self.scheduler.set_time_signature(numerator, denominator);
    }

    /// Convert beats to samples.
    pub fn beats_to_samples(&self, beats: f64) -> u64 {
        let seconds = beats * 60.0 / self.tempo;
        (seconds * self.config.sample_rate) as u64
    }

    /// Convert bars to samples.
    pub fn bars_to_samples(&self, bars: f64) -> u64 {
        let beats_per_bar = self.time_sig.0 as f64 * (4.0 / self.time_sig.1 as f64);
        self.beats_to_samples(bars * beats_per_bar)
    }
}

impl Default for AudioEngine {
    fn default() -> Self {
        Self::new(AudioConfig::default())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_audio_config_default() {
        let config = AudioConfig::default();
        assert_eq!(config.sample_rate, 44100.0);
        assert_eq!(config.block_size, 256);
    }

    #[test]
    fn test_audio_engine_new() {
        let engine = AudioEngine::new(AudioConfig::default());
        assert_eq!(engine.tempo, 120.0);
    }

    #[test]
    fn live_note_template_capture_and_timeline_clear() {
        let mut engine = AudioEngine::new(AudioConfig::default());
        let _ = engine.schedule_note_full(
            36,
            0.9,
            128,
            256,
            Waveform::Sine,
            Some((0.01, 0.02, 0.8, 0.1)),
            Some(17),
            Some((150.0, 40.0, 0.08)),
            None,
        );

        let expected = NoteTemplate {
            source_pitch: 36,
            waveform: Waveform::Sine,
            adsr: Some((0.01, 0.02, 0.8, 0.1)),
            track_id: Some(17),
            pitch_env: Some((150.0, 40.0, 0.08)),
            drum: None,
        };
        assert_eq!(engine.capture_note_templates(), vec![expected]);
        assert_eq!(engine.note_template_for_track(Some(17)), Some(expected));

        engine.clear_timeline();
        assert!(!engine.scheduler.has_events());
        assert!(engine.capture_note_templates().is_empty());
    }

    #[test]
    fn live_note_on_now_produces_audio_immediately() {
        let mut engine = AudioEngine::new(AudioConfig {
            sample_rate: 1000.0,
            block_size: 32,
            channels: 1,
            max_voices: 4,
        });
        let template = NoteTemplate {
            waveform: Waveform::Sine,
            adsr: Some((0.0, 0.0, 1.0, 0.02)),
            ..NoteTemplate::default()
        };

        let _handle = engine.note_on_now(69, 1.0, 0.0, template);
        let mut output = vec![0.0; 32];
        engine.process(&mut output);

        assert!(output.iter().any(|sample| sample.abs() > 1e-4));
    }

    #[test]
    fn live_note_off_now_enters_and_completes_release() {
        let mut engine = AudioEngine::new(AudioConfig {
            sample_rate: 1000.0,
            block_size: 8,
            channels: 1,
            max_voices: 4,
        });
        let template = NoteTemplate {
            waveform: Waveform::Sine,
            adsr: Some((0.0, 0.0, 1.0, 0.012)),
            ..NoteTemplate::default()
        };
        let handle = engine.note_on_now(69, 1.0, 0.0, template);
        let mut output = vec![0.0; 8];
        engine.process(&mut output);

        engine.note_off_now(handle);
        engine.process(&mut output);
        assert!(output.iter().any(|sample| sample.abs() > 1e-4));
        assert_eq!(
            engine.voices.active_count(),
            1,
            "release tail should remain active"
        );

        engine.process(&mut output);
        engine.process(&mut output);
        assert_eq!(engine.voices.active_count(),0);
    }

    #[test]
    fn test_beats_to_samples() {
        let engine = AudioEngine::new(AudioConfig::default());
        // At 120 BPM, 1 beat = 0.5 seconds = 22050 samples at 44100 Hz
        assert_eq!(engine.beats_to_samples(1.0), 22050);
    }

    #[test]
    fn test_register_track_populates_index_map() {
        let mut engine = AudioEngine::new(AudioConfig::default());
        let id_a = engine.register_track(Vec::new());
        let id_b = engine.register_track(Vec::new());
        assert_eq!(engine.track_indices.get(&id_a), Some(&0));
        assert_eq!(engine.track_indices.get(&id_b), Some(&1));
    }

    #[test]
    fn set_track_synth_voices_migrates_effects_into_graph_chain() {
        // α.2 invariant: when a track has effects AND a graph-based voice
        // source, the effects move into the signal graph wired in series from
        // the voice node. The owned `effects` field is cleared; `effect_nodes`
        // and `track_output_node` are populated.
        use crate::stdlib::fx::Delay;
        use crate::stdlib::osc::Saw;

        let mut engine = AudioEngine::new(AudioConfig::default());
        let fx: Vec<Box<dyn graph::Processor>> = vec![Box::new(Delay::new(0.05, 0.4, 0.5))];
        let track_id = engine.register_track(fx);

        // Before voice attachment, effects are still owned (legacy path).
        let idx = engine.track_indices[&track_id];
        assert_eq!(engine.tracks[idx].effects.len(), 1);
        assert!(engine.tracks[idx].effect_nodes.is_empty());
        assert!(engine.tracks[idx].track_output_node.is_none());

        let template: Vec<Box<dyn graph::Processor>> = vec![Box::new(Saw::new(440.0))];
        let pool = SynthVoicePool::new(&template, 4, 256, 44100.0).unwrap();
        engine.set_track_synth_voices(track_id, pool);

        // After voice attachment, the chain has migrated into the graph.
        let t = &engine.tracks[idx];
        assert!(t.effects.is_empty(), "owned effects should be cleared after migration");
        assert_eq!(t.effect_nodes.len(), 1, "effect should be in the graph");
        let voice_node = t.voice_node.expect("voice node should be set");
        let chain_tail = t.effect_nodes.last().copied().unwrap();
        assert_eq!(t.track_output_node, Some(chain_tail));
        assert_ne!(voice_node, chain_tail);
    }

    #[test]
    fn migrated_track_audio_can_flow_through_a_bus_effect_chain() {
        // The point of the whole Voyage so far: a DAW-style track (synth pool
        // + per-track FX) can now be wired into a bus whose effect chain
        // measurably shapes the track's audio. This is the architectural
        // proof that PL-000009 is unblocked at the engine level.
        use crate::stdlib::filter::Lpf;
        use crate::stdlib::fx::Delay;
        use crate::stdlib::osc::Saw;

        fn render(use_bus_lpf: bool) -> f32 {
            let mut engine = AudioEngine::new(AudioConfig {
                sample_rate: 44100.0,
                block_size: 256,
                channels: 1,
                max_voices: 8,
            });

            let fx: Vec<Box<dyn graph::Processor>> = vec![Box::new(Delay::new(0.05, 0.3, 0.4))];
            let track_id = engine.register_track(fx);

            let template: Vec<Box<dyn graph::Processor>> = vec![Box::new(Saw::new(440.0))];
            let pool = SynthVoicePool::new(&template, 4, 256, 44100.0).unwrap();
            engine.set_track_synth_voices(track_id, pool);

            // Wire the track's migrated output into a bus, with or without LPF.
            let track_output = engine.tracks[engine.track_indices[&track_id]]
                .track_output_node.unwrap();
            let _ = engine.graph.create_bus("master"); // NodeId accessed by name via get_bus_output
            assert!(engine.graph.send_to_bus(track_output, "master"));
            let bus_out = if use_bus_lpf {
                let lpf = engine.graph.add_node(Box::new(Lpf::new(200.0, 0.0)));
                assert!(engine.graph.set_bus_effects("master", lpf));
                lpf
            } else {
                engine.graph.get_bus_output("master").unwrap()
            };
            engine.graph.set_output(bus_out);

            // VoiceId discarded intentionally — NoteOff is auto-scheduled via duration.
            let sound = NoteSound { track_id: Some(track_id), ..NoteSound::default() };
            let _ = engine.schedule_note_with(69, 0.8, 0, 8192, sound);

            // Drive several blocks and measure the bus output directly.
            let mut peak = 0.0f32;
            for _ in 0..16 {
                let mut block_out = vec![0.0f32; 256];
                engine.process(&mut block_out);
                let mod_sources = engine.mod_registry.sources();
                let has_mod = !mod_sources.is_empty();
                let mut ctx = ProcessContext {
                    sample_rate: 44100.0,
                    block_size: 256,
                    channels: 1,
                    buffers: &mut engine.buffers,
                    time_samples: engine.time_samples,
                    tempo: engine.tempo,
                    time_sig: engine.time_sig,
                    tempo_map: &engine.tempo_map,
                    mod_sources: if has_mod { Some(mod_sources) } else { None },
                };
                if let Some(out) = engine.graph.process(&mut ctx) {
                    for &s in out {
                        peak = peak.max(s.abs());
                    }
                }
            }
            peak
        }

        let dry = render(false);
        let filtered = render(true);
        assert!(dry > 0.01, "dry bus should be audible, got peak={}", dry);
        assert!(filtered > 0.0001, "filtered bus should not be silent, got peak={}", filtered);
        assert!(
            filtered < dry * 0.8,
            "bus LPF should reduce track peak: dry={}, filtered={}",
            dry, filtered
        );
    }

    #[test]
    fn test_process_handles_zero_output_channels() {
        let mut engine = AudioEngine::new(AudioConfig {
            sample_rate: 44100.0,
            block_size: 16,
            channels: 0,
            max_voices: 8,
        });
        let mut out = vec![1.0f32; 32];
        engine.process(&mut out);
        assert!(out.iter().all(|&s| s == 0.0));
    }

    #[test]
    fn test_process_zeroes_output_tail_for_oversized_buffer() {
        let mut engine = AudioEngine::new(AudioConfig {
            sample_rate: 44100.0,
            block_size: 8,
            channels: 2,
            max_voices: 8,
        });
        let mut out = vec![1.0f32; 20]; // 10 frames; only 8 frames are rendered
        engine.process(&mut out);
        assert!(out.iter().all(|&s| s == 0.0));
    }

    #[test]
    fn stereo_oneshot_clip_keeps_lr_separation_through_output() {
        // End-to-end: a hard-panned stereo clip (L=+0.6, R=0) scheduled as a
        // linear one-shot must reach the interleaved stereo output with its
        // channel image intact — left audible, right silent.
        use crate::audio::sample::SampleData;
        use std::sync::Arc;

        let block = 256usize;
        let mut engine = AudioEngine::new(AudioConfig {
            sample_rate: 44100.0,
            block_size: block,
            channels: 2,
            max_voices: 8,
        });

        let frames = 512usize;
        let mut buffer = Vec::with_capacity(frames * 2);
        for _ in 0..frames {
            buffer.push(0.6); // left
            buffer.push(0.0); // right
        }
        let sample = Arc::new(SampleData {
            buffer,
            channels: 2,
            sample_rate: 44100,
            length_samples: frames,
        });
        engine.oneshots.push(ScheduledSample {
            bus_name: None,
            sampler: crate::stdlib::Sampler::new(sample),
            start_sample: 0,
            started: false,
            strip: None,
        });

        let mut out = vec![0.0f32; block * 2];
        engine.process(&mut out);

        let mut left_peak = 0.0f32;
        let mut right_peak = 0.0f32;
        for &[l, r] in out.as_chunks::<2>().0 {
            left_peak = left_peak.max(l.abs());
            right_peak = right_peak.max(r.abs());
        }
        assert!(left_peak > 0.5, "left channel should carry the clip, got {left_peak}");
        assert!(right_peak < 1e-4, "right channel should stay silent, got {right_peak}");
    }

    #[test]
    fn mono_oneshot_clip_centers_equally_through_output() {
        // A mono clip must land equally on L and R (unchanged behaviour): the
        // stereo path duplicates the single channel to both sides.
        use crate::audio::sample::SampleData;
        use std::sync::Arc;

        let block = 256usize;
        let mut engine = AudioEngine::new(AudioConfig {
            sample_rate: 44100.0,
            block_size: block,
            channels: 2,
            max_voices: 8,
        });

        let sample = Arc::new(SampleData {
            buffer: vec![0.5; 512],
            channels: 1,
            sample_rate: 44100,
            length_samples: 512,
        });
        engine.oneshots.push(ScheduledSample {
            bus_name: None,
            sampler: crate::stdlib::Sampler::new(sample),
            start_sample: 0,
            started: false,
            strip: None,
        });

        let mut out = vec![0.0f32; block * 2];
        engine.process(&mut out);

        for &[l, r] in out.as_chunks::<2>().0 {
            assert!((l - 0.5).abs() < 1e-4, "left should be centred mono");
            assert_eq!(l, r, "mono clip must be centred (L == R)");
        }
    }

    // ── Sprint 565: audio clips routed through the owning track's channel strip.

    /// Build a `channels`-channel one-shot clip whose L and R samples are given
    /// by `l`/`r`, `frames` long, and push it onto the engine with `strip`.
    #[cfg(test)]
    fn push_clip(engine: &mut AudioEngine, l: f32, r: f32, frames: usize, strip: Option<ClipStrip>,) {
        use crate::audio::sample::SampleData;
        use std::sync::Arc;
        let mut buffer = Vec::with_capacity(frames * 2);
        for _ in 0..frames {
            buffer.push(l);
            buffer.push(r);
        }
        let sample = Arc::new(SampleData {
            buffer,
            channels: 2,
            sample_rate: 44100,
            length_samples: frames,
        });
        engine.oneshots.push(ScheduledSample {
            bus_name: None,
            sampler: crate::stdlib::Sampler::new(sample),
            start_sample: 0,
            started: false,
            strip,
        });
    }

    #[cfg(test)]
    fn stereo_peaks(out: &[f32]) -> (f32, f32) {
        let mut l = 0.0f32;
        let mut r = 0.0f32;
        for &[left, right] in out.as_chunks::<2>().0 {
            l = l.max(left.abs());
            r = r.max(right.abs());
        }
        (l, r)
    }

    #[test]
    fn clip_on_muted_track_is_silent() {
        // A clip routed through a track whose volume is 0 (mute) produces no
        // audible output — the strip's volume scales the clip to nothing.
        let block = 256usize;
        let mut engine = AudioEngine::new(AudioConfig {
            sample_rate: 44100.0,
            block_size: block,
            channels: 2,
            max_voices: 8,
        });
        push_clip(
            &mut engine,
            0.7,
            0.7,
            512,
            Some(ClipStrip { volume: 0.0, pan: 0.0, inserts: Vec::new() }),
        );
        let mut out = vec![0.0f32; block * 2];
        engine.process(&mut out);
        let (l, r) = stereo_peaks(&out);
        assert!(l < 1e-6 && r < 1e-6, "muted track's clip must be silent, got L={l} R={r}");
    }

    #[test]
    fn track_volume_scales_clip_output() {
        // Volume 0.5 on the strip halves the clip's peak vs. an unrouted clip.
        let block = 256usize;
        let cfg = AudioConfig { sample_rate: 44100.0, block_size: block, channels: 2, max_voices: 8, };

        let mut bare = AudioEngine::new(cfg.clone());
        push_clip(&mut bare, 0.8, 0.8, 512, None);
        let mut out_bare = vec![0.0f32; block * 2];
        bare.process(&mut out_bare);
        let (bare_l, _) = stereo_peaks(&out_bare);

        let mut scaled = AudioEngine::new(cfg);
        push_clip(
            &mut scaled,
            0.8,
            0.8,
            512,
            Some(ClipStrip { volume: 0.5, pan: 0.0, inserts: Vec::new() }),
        );
        let mut out_scaled = vec![0.0f32; block * 2];
        scaled.process(&mut out_scaled);
        let (scaled_l, _) = stereo_peaks(&out_scaled);

        assert!(bare_l > 0.5, "sanity: bare clip audible, got {bare_l}");
        assert!(
            (scaled_l - bare_l * 0.5).abs() < 1e-3,
            "volume(0.5) should halve the peak: bare={bare_l} scaled={scaled_l}"
        );
    }

    #[test]
    fn track_insert_lpf_attenuates_clip_high_frequencies() {
        // A low-pass insert in the strip must change the clip's spectrum: a
        // Nyquist-rate square (alternating ±1) is high-frequency energy, so a
        // 400 Hz LPF should crush its RMS well below the unfiltered clip.
        let block = 256usize;
        let sample_rate = 44100.0;
        let cfg = AudioConfig { sample_rate, block_size: block, channels: 2, max_voices: 8, };

        // Alternating ±0.8 clip (highest representable frequency).
        let make_alternating = |frames: usize| {
            use crate::audio::sample::SampleData;
            use std::sync::Arc;
            let mut buffer = Vec::with_capacity(frames * 2);
            for i in 0..frames {
                let v = if i % 2 == 0 { 0.8 } else { -0.8 };
                buffer.push(v);
                buffer.push(v);
            }
            Arc::new(SampleData { buffer, channels: 2, sample_rate: 44100, length_samples: frames, })
        };

        let rms = |out: &[f32]| -> f32 {
            let l: Vec<f32> = out.as_chunks::<2>().0.iter().map(|&[l, _]| l).collect();
            (l.iter().map(|s| s * s).sum::<f32>() / l.len() as f32).sqrt()
        };

        // Unfiltered strip (volume 1, no insert).
        let mut dry = AudioEngine::new(cfg.clone());
        dry.oneshots.push(ScheduledSample {
            bus_name: None,
            sampler: crate::stdlib::Sampler::new(make_alternating(512)),
            start_sample: 0,
            started: false,
            strip: Some(ClipStrip { volume: 1.0, pan: 0.0, inserts: Vec::new() }),
        });
        let mut out_dry = vec![0.0f32; block * 2];
        dry.process(&mut out_dry);
        let dry_rms = rms(&out_dry);

        // LPF insert at 400 Hz, run on both channels.
        let lpf: Box<dyn graph::Processor> = Box::new(crate::stdlib::filter::Lpf::new(400.0, 0.7));
        let mut wet = AudioEngine::new(cfg);
        wet.oneshots.push(ScheduledSample {
            bus_name: None,
            sampler: crate::stdlib::Sampler::new(make_alternating(512)),
            start_sample: 0,
            started: false,
            strip: Some(ClipStrip { volume: 1.0, pan: 0.0, inserts: vec![lpf] }),
        });
        let mut out_wet = vec![0.0f32; block * 2];
        wet.process(&mut out_wet);
        let wet_rms = rms(&out_wet);

        assert!(dry_rms > 0.3, "sanity: dry high-freq clip has energy, got {dry_rms}");
        assert!(
            wet_rms < dry_rms * 0.5,
            "LPF insert should attenuate high-freq clip: dry={dry_rms} wet={wet_rms}"
        );
    }

    #[test]
    fn strip_preserves_stereo_separation() {
        // A hard-panned stereo clip (L audible, R silent) routed through a
        // centred strip (volume 1, pan 0, no insert) keeps its L/R image — the
        // strip must not collapse stereo to mono.
        let block = 256usize;
        let mut engine = AudioEngine::new(AudioConfig {
            sample_rate: 44100.0,
            block_size: block,
            channels: 2,
            max_voices: 8,
        });
        push_clip(
            &mut engine,
            0.6,
            0.0,
            512,
            Some(ClipStrip { volume: 1.0, pan: 0.0, inserts: Vec::new() }),
        );
        let mut out = vec![0.0f32; block * 2];
        engine.process(&mut out);
        let (l, r) = stereo_peaks(&out);
        // Centre pan is constant-power: −3 dB per side (×0.707).
        assert!(l > 0.3, "left channel should carry the clip, got {l}");
        assert!(r < 1e-4, "right channel should stay silent, got {r}");
    }

    #[test]
    fn legacy_clip_without_strip_matches_direct_sum() {
        // A clip with no strip (None) must be byte-identical to the pre-565
        // direct-to-master path: a centred mono-content stereo clip lands at
        // full amplitude on both channels.
        let block = 256usize;
        let mut engine = AudioEngine::new(AudioConfig {
            sample_rate: 44100.0,
            block_size: block,
            channels: 2,
            max_voices: 8,
        });
        push_clip(&mut engine, 0.5, 0.5, 512, None);
        let mut out = vec![0.0f32; block * 2];
        engine.process(&mut out);
        for &[l, r] in out.as_chunks::<2>().0 {
            assert!((l - 0.5).abs() < 1e-4, "legacy clip unchanged (L)");
            assert!((r - 0.5).abs() < 1e-4, "legacy clip unchanged (R)");
        }
    }

    #[test]
    fn bus_routed_pool_with_a_track_effect_keeps_divergent_per_note_pans() {
        // Two simultaneous notes at opposite hard pans on a bus-routed voice
        // pool track that has an effect after the pool. The effect runs in
        // stereo, so both notes reach the bus output on their own sides.
        use crate::stdlib::filter::Lpf;
        use crate::stdlib::osc::Saw;

        let block = 512usize;
        let mut engine = AudioEngine::new(AudioConfig {
            sample_rate: 44100.0,
            block_size: block,
            channels: 2,
            max_voices: 8,
        });
        let fx: Vec<Box<dyn graph::Processor>> = vec![Box::new(Lpf::new(8000.0, 0.1))];
        let track_id = engine.register_track(fx);
        let template: Vec<Box<dyn graph::Processor>> = vec![Box::new(Saw::new(440.0))];
        let pool = SynthVoicePool::new(&template, 4, block, 44100.0).unwrap();
        engine.set_track_synth_voices(track_id, pool);
        let _ = engine.graph.create_bus("b");
        assert!(engine.wire_track_to_bus(track_id, "b", 1.0));

        let idx = engine.track_indices[&track_id];
        let vn = engine.tracks[idx].voice_node.unwrap();
        {
            let node = engine.graph.get_node_mut(vn).unwrap();
            node.processor.note_on_panned(48, 0.9, -1.0, None); // hard left
            node.processor.note_on_panned(72, 0.9, 1.0, None); // hard right
        }

        let mut out = vec![0.0f32; block * 2];
        engine.process(&mut out);

        let (mut ll, mut rr, mut dot) = (0.0f64, 0.0f64, 0.0f64);
        for &[l, r] in out.as_chunks::<2>().0 {
            ll += (l * l) as f64;
            rr += (r * r) as f64;
            dot += (l * r) as f64;
        }
        assert!(ll > 1e-6 && rr > 1e-6, "both sides must sound: L={ll} R={rr}");
        let corr = dot / (ll.sqrt() * rr.sqrt()).max(1e-9);
        assert!(
            corr.abs() < 0.5,
            "divergent per-note pans must stay apart through a track effect and a bus, corr={corr}"
        );
    }

    #[test]
    fn bus_routed_divergent_per_note_pans_stay_decorrelated() {
        // Two simultaneous notes at opposite hard pans on a single bus-routed
        // pure-pool track must reach the bus output on their own sides
        // (decorrelated), not collapse to one track pan. Per-voice pan rides
        // the pool's two lanes through the track's bus sends.
        use crate::stdlib::osc::Saw;

        let block = 512usize;
        let mut engine = AudioEngine::new(AudioConfig {
            sample_rate: 44100.0,
            block_size: block,
            channels: 2,
            max_voices: 8,
        });
        let track_id = engine.register_track(Vec::new());
        let template: Vec<Box<dyn graph::Processor>> = vec![Box::new(Saw::new(440.0))];
        let pool = SynthVoicePool::new(&template, 4, block, 44100.0).unwrap();
        engine.set_track_synth_voices(track_id, pool);
        let _ = engine.graph.create_bus("b");
        assert!(engine.wire_track_to_bus(track_id, "b", 1.0));

        // Drive two divergent-pan notes straight onto the pool node (the same
        // Processor dispatch the scheduler uses for a per-voice-pan track).
        let idx = engine.track_indices[&track_id];
        let vn = engine.tracks[idx].voice_node.unwrap();
        {
            let node = engine.graph.get_node_mut(vn).unwrap();
            node.processor.note_on_panned(48, 0.9, -1.0, None); // hard left
            node.processor.note_on_panned(72, 0.9, 1.0, None); // hard right
        }

        let mut out = vec![0.0f32; block * 2];
        engine.process(&mut out);

        let mut ll = 0.0f64;
        let mut rr = 0.0f64;
        let mut dot = 0.0f64;
        for &[l, r] in out.as_chunks::<2>().0 {
            ll += (l * l) as f64;
            rr += (r * r) as f64;
            dot += (l * r) as f64;
        }
        let (lrms, rrms) = ((ll / (block as f64)).sqrt(), (rr / (block as f64)).sqrt());
        assert!(lrms > 0.001 && rrms > 0.001, "both sides audible: L={lrms} R={rrms}");
        let corr = dot / (ll.sqrt() * rr.sqrt()).max(1e-9);
        assert!(
            corr.abs() < 0.5,
            "divergent per-note pans must stay decorrelated through the bus, corr={corr}"
        );
    }

    #[test]
    fn set_track_synth_voices_places_voice_pool_into_the_graph() {
        // α.1 invariant: after registering a synth pool on a track, the track
        // owns a NodeId pointing at a VoicePoolNode in the graph, and that node
        // has the expected zero active voices before any note-on.
        use crate::stdlib::osc::Saw;

        let mut engine = AudioEngine::new(AudioConfig::default());
        let track_id = engine.register_track(Vec::new());
        let template: Vec<Box<dyn graph::Processor>> = vec![Box::new(Saw::new(440.0))];
        let pool = SynthVoicePool::new(&template, 4, 256, 44100.0).unwrap();
        engine.set_track_synth_voices(track_id, pool);

        let idx = engine.track_indices[&track_id];
        let voice_node = engine.tracks[idx].voice_node.expect("voice_node should be set");

        let node = engine.graph.get_node(voice_node).expect("graph holds the node");
        assert_eq!(node.processor.debug_name(), "VoicePool");
        assert_eq!(node.processor.active_count(), 0);
    }

    #[test]
    fn note_on_event_drives_voice_pool_through_graph() {
        // α.1 invariant: a scheduled note-on for a synth-pool track reaches the
        // VoicePoolNode via the Processor trait dispatch, the graph processes
        // the node, the engine reads its output, and the rendered audio is
        // non-silent. This proves the engine's playback path no longer touches
        // the pool directly — it goes through the graph end-to-end.
        use crate::stdlib::osc::Saw;

        let mut engine = AudioEngine::new(AudioConfig {
            sample_rate: 44100.0,
            block_size: 256,
            channels: 1,
            max_voices: 8,
        });
        let track_id = engine.register_track(Vec::new());
        let template: Vec<Box<dyn graph::Processor>> = vec![Box::new(Saw::new(440.0))];
        let pool = SynthVoicePool::new(&template, 4, 256, 44100.0).unwrap();
        engine.set_track_synth_voices(track_id, pool);

        // Schedule a note that starts immediately and lasts the whole block.
        // VoiceId discarded intentionally — NoteOff is auto-scheduled via duration.
        let sound = NoteSound { track_id: Some(track_id), ..NoteSound::default() };
        // ~1 second, so it stays gated across the block.
        let _ = engine.schedule_note_with(69, 0.8, 0, 44100, sound);

        let mut out = vec![0.0f32; 256];
        engine.process(&mut out);

        let rms = (out.iter().map(|s| s * s).sum::<f32>() / out.len() as f32).sqrt();
        assert!(rms > 0.001, "track audio routed through the graph should be non-silent, got rms={}", rms);

        // After the note-on dispatch, the voice pool node should report an
        // active voice — proof the trait dispatch reached the pool.
        let idx = engine.track_indices[&track_id];
        let voice_node = engine.tracks[idx].voice_node.unwrap();
        let active = engine.graph.get_node(voice_node).unwrap().processor.active_count();
        assert_eq!(active, 1, "the scheduled note should have triggered exactly one voice");
    }

    #[test]
    fn scheduling_reserves_room_for_the_events_of_the_most_crowded_block() {
        let mut engine = AudioEngine::new(AudioConfig {
            sample_rate: 44100.0,
            block_size: 16,
            channels: 2,
            max_voices: 8,
        });
        for id in 0..40 {
            engine.scheduler.schedule(ScheduledEvent {
                time_samples: 20,
                event: MusicalEvent::SectionStart { id },
            });
        }
        assert!(engine.scheduler.most_events_per_block() >= 40);
        let events = engine.scheduler.take_events_in_range(16, 32);
        assert_eq!(events.len(), 40);
        assert!(events.capacity() >= 40, "the drained buffer must already hold room for 40 events");
        engine.scheduler.return_events(events);
    }

    /// `master_soft_clip` must be transparent in the normal operating range and
    /// must never return a value outside `[-1.0, 1.0]`, regardless of input.
    #[test]
    fn test_master_soft_clip_contract() {
        // Below the threshold the function is unity-gain (exact equality).
        for x in [-0.99f32, -0.5, 0.0, 0.5, 0.99] {
            assert_eq!(
                AudioEngine::master_soft_clip(x), x,
                "expected unity-gain passthrough at {x}"
            );
        }

        // Output must never exceed ±1.0 for any finite input.
        for x in [-100.0f32, -2.0, -1.5, -1.0, 1.0, 1.5, 2.0, 100.0] {
            let y = AudioEngine::master_soft_clip(x);
            assert!(
                y.abs() <= 1.0,
                "expected |output| ≤ 1.0 for input {x}, got {y}"
            );
        }

        // Output must be monotonically non-decreasing with positive inputs.
        let samples: Vec<f32> = (0..200).map(|i| i as f32 * 0.02 - 1.0).collect();
        for w in samples.windows(2) {
            let y0 = AudioEngine::master_soft_clip(w[0]);
            let y1 = AudioEngine::master_soft_clip(w[1]);
            assert!(
                y1 >= y0,
                "expected monotone increase: f({}) = {} > f({}) = {}",
                w[1], y1, w[0], y0
            );
        }

        // The function must be continuous at the threshold: f(0.99) == 0.99.
        let at_threshold = AudioEngine::master_soft_clip(0.99);
        assert!(
            (at_threshold - 0.99).abs() < 1e-6,
            "expected f(0.99) ≈ 0.99, got {at_threshold}"
        );
    }
}

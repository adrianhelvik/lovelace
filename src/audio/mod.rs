//! Audio engine for Lovelace.
//!
//! Provides signal graph processing, scheduling, and voice management.
use std::collections::HashMap;

pub mod buffer;
pub mod cache;
pub mod ducker;
pub mod edit;
pub mod graph;
pub mod mixer;
pub mod modulation;
pub mod mp3;
pub mod sample;
pub mod scheduler;
pub mod synth_voice;
pub mod vocal;
pub mod voice;

pub mod warp;

pub use buffer::BufferPool;
pub use ducker::Ducker;
pub use graph::{NodeId, ProcessContext, Processor,SignalGraph, SignalNode, VelGain};
pub use modulation::{Lfo, LfoShape, ModParam, ModulatedProcessor, ModulationRegistry};
pub use sample::{SampleData, SampleError, SharedSampleData};
pub use scheduler::{MusicalEvent, NoteExpression, NoteExpressionCurve, NoteExpressionPoint, NoteExpressionRange,
    NoteExpressionRate, NoteTemplate, PeriodicNoteExpression, ScheduledEvent, Scheduler};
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
    /// Per-track effect chain as graph node IDs (source → sink). Populated by
    /// `migrate_effects_to_graph` once a graph-based voice source exists; the
    /// chain is wired voice_node → effect_nodes[0] → effect_nodes[1] → … .
    /// When this is non-empty, `effects` is empty and the engine reads track
    /// audio from `track_output_node` instead of running the legacy effect
    /// loop. This is what lets per-track FX participate in bus/master routing.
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
    /// the voice/synth node when the chain is empty or unmigrated). `None`
    /// means the track is on the legacy non-graph rendering path
    /// (VoiceManager voices + alternating-buffer effects).
    pub track_output_node: Option<graph::NodeId>,
    /// True when this track has been wired to a named bus via `wire_track_to_bus`.
    /// The track's audio flows through the bus effect chain and is contributed to
    /// the final mix by the bus output read in the post-track loop, so its output
    /// is skipped during the per-track direct-accumulation step to avoid doubling.
    pub routed_to_bus: bool,
    /// All LEFT-channel `GainNode`s (gain = vol × pan_l) inserted between this
    /// track's output and each bus's L summing node.  One entry per bus the
    /// track is wired to (via `wire_track_to_bus`).  Using a `Vec` rather than a
    /// single `Option` lets a track route to multiple buses simultaneously without
    /// the second bus overwriting the first bus's gain-node reference — which
    /// previously broke `set_track_volume` / `set_track_pan` for multi-bus tracks.
    pub bus_send_gain_nodes: Vec<graph::NodeId>,
    /// All RIGHT-channel `GainNode`s (gain = vol × pan_r) paired with the
    /// corresponding entries in `bus_send_gain_nodes`.
    pub bus_send_gain_nodes_r: Vec<graph::NodeId>,
    /// NodeId of the `InjectableNode` used by DrumSynth tracks that are
    /// bus-routed.  Before each `graph.process()` call the engine renders the
    /// track's VoiceManager drums and writes them here so the graph can route
    /// the audio through bus effects.  `None` for all other track types.
    pub injectable_node: Option<graph::NodeId>,
    /// Dual-inject stereo bus feed (sprint 593). For a *pure* voice-pool track
    /// (graph output IS the pool node — no post-pool FX) routed to one or more
    /// buses, each entry is `(inject_l, inject_r, send_level)`: the two
    /// `InjectableNode`s that carry the pool's mid/side-panned L/R into that
    /// bus's separate L/R summing nodes. The engine drives the pool pre-graph
    /// and injects here so per-voice pan and native-stereo (super-saw) width
    /// survive the mono-per-node graph. Empty ⇒ the legacy mono bus split.
    pub stereo_bus_inject: Vec<(graph::NodeId, graph::NodeId, f32)>,
}

/// Audio engine state.
pub struct AudioEngine {
    pub config: AudioConfig,
    pub graph: SignalGraph,
    pub scheduler: Scheduler,
    pub voices: VoiceManager,
    pub buffers: BufferPool,
    /// Current playback time in samples.
    pub time_samples: u64,
    /// Current tempo in BPM.
    pub tempo: f64,
    /// Current time signature.
    pub time_sig: (u8, u8),
    /// Active effect node IDs (applied to voice output in order) — legacy global path.
    active_effects: Vec<graph::NodeId>,
    /// Per-track rendering state.
    pub tracks: Vec<TrackState>,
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
    /// Reusable per-track processing buffer.
    track_buffer: Vec<f32>,
    /// Reusable pre-graph stereo-synth injection buffers (sprint 593): the
    /// mid/side-panned L/R a bus-routed pure voice-pool track injects into its
    /// bus's separate L/R summing nodes. `_scaled` holds a per-bus send-scaled
    /// copy when a send level ≠ 1.0.
    synth_inject_l: Vec<f32>,
    synth_inject_r: Vec<f32>,
    synth_inject_scaled: Vec<f32>,
    /// Reusable untracked-voice buffer.
    untracked_buffer: Vec<f32>,
    /// Reusable sorted list of active voice track IDs for this block.
    active_track_ids: Vec<u32>,
    /// Reusable per-track activity flags for O(1) active-track checks.
    active_track_flags: Vec<bool>,
    /// Reusable scheduled-event buffer to avoid per-block allocations.
    event_buffer: Vec<ScheduledEvent>,
    /// The `VoiceManager` voice playing each started note, keyed by the
    /// note's id from its `NoteOn` event. Its `NoteOff` releases that voice.
    note_voices: HashMap<VoiceId, VoiceId>,
    /// Scheduled one-shot events (sample data, start_beat, optional channel strip).
    /// A `Some` strip routes the clip through its owning track's inserts +
    /// volume + pan (DAW sprint 565); `None` keeps the legacy direct-to-master
    /// one-shot behaviour.
    ///
    /// This deliberately stores the send-safe audio payload rather than a VM
    /// `Value`. Runtime values use the VM's single-threaded GC; retaining one in
    /// the render engine prevented an otherwise callback-safe engine from being
    /// transferred to an audio thread after compilation.
    pub scheduled_oneshots: Vec<(
        std::sync::Arc<sample::SampleData>, f64, Option<OneshotStrip>,
        Option<String>,)>,
    /// Next track ID to assign.
    next_track_id: u32,
    /// Track ID -> index mapping for fast event routing.
    track_indices: HashMap<u32, usize>,
    /// Modulation source registry (LFOs, step sequencers, etc.).
    pub mod_registry: ModulationRegistry,
    /// Explicit master output node (set by play()).
    pub master_output: Option<graph::NodeId>,
    /// Owned master FX chain applied to the LEFT channel post-mix. Lives
    /// outside the graph (the graph nodes that originated this chain are
    /// cloned, identical to how `track.effects` owns per-track FX). Empty
    /// when the user defined no `master { … -> fx }` block. Each Processor
    /// sees `channels: 1`. Stereo-aware FX (mid/side, wideners) get a
    /// per-channel approximation, matching how per-track FX work today.
    pub master_effects: Vec<Box<dyn graph::Processor>>,
    /// Parallel chain for the RIGHT channel, cloned from `master_effects`
    /// at `set_master_effects()` so stateful processors (delay, reverb,
    /// compressors) don't share internal state across channels — running
    /// one chain twice (once per channel) leaks L's delay-line / envelope
    /// state into R. Empty when cloning failed for any FX in the chain;
    /// in that case the engine falls back to sharing `master_effects`
    /// across both channels (matches pre-fix behaviour).
    master_effects_right: Vec<Box<dyn graph::Processor>>,
    /// Reusable mono buffer the per-channel master FX chain processes
    /// into / out of.
    master_effect_buffer: Vec<f32>,
    /// Per-bus owned R-channel effect processors. Cloned from the bus's L-chain
    /// by `SetBusEffects` so bus dynamics (compressor, EQ) run on L and R with
    /// independent stateful processors but identical parameters — matching the
    /// `master_effects_right` pattern for the master bus.
    pub bus_fx_right: HashMap<String, Vec<Box<dyn graph::Processor>>>,
    /// Reusable scratch buffer for per-bus R-channel effect processing.
    /// Sized to `block_size`; resized lazily if the block size changes.
    bus_fx_buffer: Vec<f32>,
    /// Song duration in samples (computed from scheduled events).
    pub song_duration_samples: Option<u64>,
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
    /// Persistent stereo injection nodes used by scheduled samples routed to buses.
    bus_sample_inject: HashMap<String, (graph::NodeId, graph::NodeId)>,
    /// Master output gain for the left and right channel, applied after the
    /// master FX and before the soft clip. Ramped so a master fader move or a
    /// master mute does not click. Unity by default.
    master_out: [mixer::Ramp; 2],
    /// When false, the final output stage skips the soft clip and only
    /// replaces non-finite samples with silence. A stem rendered for the mixer
    /// keeps its full level, because the clip belongs after the mix.
    pub soft_clip: bool,
}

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

/// A per-clip channel strip resolved for rendering: an independent insert
/// chain per stereo channel (so stateful FX don't leak L state into R),
/// plus the track's volume and pan. Sprint 565.
struct ClipStrip {
    volume: f32,
    pan: f32,
    insert_l: Vec<Box<dyn graph::Processor>>,
    insert_r: Vec<Box<dyn graph::Processor>>,
}

impl AudioEngine {
    pub fn new(config: AudioConfig) -> Self {
        let buffers = BufferPool::new(config.block_size, 32);
        let block_size = config.block_size;

        Self {
            // α.3.3: the graph constructor now takes channels, but production
            // stays mono until α.3.4 widens the engine's internal buffers
            // (graph_output_buffer, track_buffer, effect_buffer, …) and the
            // engine's ProcessContext literals together. Passing
            // `config.channels` here today would silently desynchronise node
            // buffer widths (channels*block_size) from those engine buffers
            // (still block_size), corrupting time advancement.
            graph: SignalGraph::new(config.sample_rate, config.block_size, 1),
            scheduler: Scheduler::new(config.sample_rate),
            voices: VoiceManager::new(config.max_voices),
            buffers,
            time_samples: 0,
            tempo: 120.0,
            time_sig: (4, 4),
            config,
            active_effects: Vec::new(),
            tracks: Vec::new(),
            effect_buffer: vec![0.0; block_size],
            graph_output_buffer: vec![0.0; block_size],
            track_mix_buffer: vec![0.0; block_size],
            track_mix_left_buffer: vec![0.0; block_size],
            track_mix_right_buffer: vec![0.0; block_size],
            track_buffer: vec![0.0; block_size],
            synth_inject_l: vec![0.0; block_size],
            synth_inject_r: vec![0.0; block_size],
            synth_inject_scaled: vec![0.0; block_size],
            untracked_buffer: vec![0.0; block_size],
            active_track_ids: Vec::new(),
            active_track_flags: Vec::new(),
            event_buffer: Vec::new(),
            note_voices: HashMap::new(),
            scheduled_oneshots: Vec::new(),
            next_track_id: 0,
            track_indices: HashMap::new(),
            mod_registry: ModulationRegistry::new(),
            master_output: None,
            master_effects: Vec::new(),
            master_effects_right: Vec::new(),
            master_effect_buffer: vec![0.0; block_size],
            bus_fx_right: HashMap::new(),
            bus_fx_buffer: vec![0.0; block_size],
            song_duration_samples: None,
            oneshots: Vec::new(),
            oneshot_buffer: vec![0.0; block_size],
            oneshot_buffer_right: vec![0.0; block_size],
            bus_sample_inject: HashMap::new(),
            master_out: [mixer::Ramp::new(1.0), mixer::Ramp::new(1.0)],
            soft_clip: true,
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
        let scheduled = std::mem::take(&mut self.scheduled_oneshots);
        let mut end = 0u64;
        for (sample, beat, strip_spec, bus_name) in scheduled {
            let start_sample = beat_to_sample(beat);
            let len_samples = sample.length_samples as u64;
            end = end.max(start_sample + len_samples);
            // Resolve the channel strip: give each stereo channel its own
            // insert chain so stateful FX keep independent L/R state (mirrors
            // master_effects / master_effects_right). If any processor can't be
            // cloned we drop the inserts on BOTH channels rather than run an
            // asymmetric chain — volume + pan still apply.
            let strip = strip_spec.map(|spec| {
                let insert_l: Vec<_> =
                    spec.inserts.iter().filter_map(|p| p.clone_processor()).collect();
                let insert_r: Vec<_> =
                    spec.inserts.iter().filter_map(|p| p.clone_processor()).collect();
                let (insert_l, insert_r) = if insert_l.len() == spec.inserts.len()
                    && insert_r.len() == spec.inserts.len()
                {
                    (insert_l, insert_r)
                } else {
                    (Vec::new(), Vec::new())
                };
                ClipStrip { volume: spec.volume, pan: spec.pan, insert_l, insert_r, }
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
    ///
    /// Also clones a parallel chain for the right channel so stateful FX
    /// (delay, reverb, compressor) maintain independent state per channel —
    /// without this, running one chain twice (L then R) leaks state across.
    /// If any Processor in the chain doesn't support `clone_processor` the
    /// right chain is left empty and the engine falls back to sharing the
    /// single chain across both channels.
    pub fn set_master_effects(&mut self, processors: Vec<Box<dyn graph::Processor>>) {
        self.master_effects_right = processors
            .iter()
            .map(|p| p.clone_processor())
            .collect::<Option<Vec<_>>>()
            .unwrap_or_default();
        self.master_effects = processors;
    }

    /// Register the R-channel effect processors for a named bus.
    ///
    /// Called from `SetBusEffects` dispatch after the L-chain is wired in the
    /// graph. The R processors are cloned from the L chain (same parameters,
    /// fresh state) so bus dynamics (compressor, EQ) maintain independent
    /// stateful state per channel — preventing L state from leaking into R.
    ///
    /// Replaces any existing R chain for the bus.
    pub fn set_bus_fx_right(
        &mut self,
        bus_name: &str,
        procs: Vec<Box<dyn graph::Processor>>
    ) {
        self.bus_fx_right.insert(bus_name.to_string(), procs);
    }

    /// Apply the master FX chain to a single mono channel buffer in place.
    /// No-op when the chain is empty. Each processor sees `channels: 1`.
    fn apply_master_effects(
        master_effects: &mut [Box<dyn graph::Processor>],
        master_effect_buffer: &mut Vec<f32>,
        buffer: &mut [f32],
        sample_rate: f64,
        time_samples: u64,
        tempo: f64,
        time_sig: (u8, u8),
        buffers: &mut BufferPool,
        mod_sources: Option<&HashMap<String, Vec<f32>>>,
    ) {
        if master_effects.is_empty() {
            return;
        }
        let block_size = buffer.len();
        master_effect_buffer.resize(block_size, 0.0);
        let ctx = graph::ProcessContext {
            sample_rate,
            block_size,
            channels: 1,
            buffers,
            time_samples,
            tempo,
            time_sig,
            mod_sources,
        };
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
        let block_size = self.config.block_size;
        let sample_rate = self.config.sample_rate;
        let channels = self.config.channels;
        let stereo_output = channels >= 2;

        // Process scheduled events for this block
        self.scheduler.drain_events_in_range(
            self.time_samples,
            self.time_samples + block_size as u64,
            &mut self.event_buffer,
        );
        let mut events = std::mem::take(&mut self.event_buffer);
        for event in events.drain(..) {
            self.handle_event(event);
        }
        self.event_buffer = events;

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
            sample_rate,
            block_size,
            &mut self.buffers,
            self.time_samples,
            self.tempo,
            self.time_sig,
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

        // Pre-graph stereo synth injection (sprint 593): a *pure* voice-pool
        // track routed to a bus renders its pool HERE, pre-graph, and dual-
        // injects the pool's genuine L/R — mid/side-panned exactly like the
        // direct-to-master fast path — into the bus's separate L/R summing
        // nodes. This carries per-voice pan and native-stereo (super-saw) width
        // through the mono-per-node graph, and because both sides land in the
        // in-graph bus the duck scales them coherently (no image shift).
        //   mid  D = (L + R)·√½   — exactly the old mono downmix
        //   side S = (L − R)·½    — 0 when every voice is centred
        //   out_l = (D·cpₗ + S)·vol ,  out_r = (D·cpᵣ − S)·vol   (× send)
        // For a centred voice S = 0 ⇒ out = D·cp·vol, byte-compatible with the
        // pre-593 mono bus split; only genuinely-wide sources gain side energy.
        // Runs for mono output too: the mono bus read sums (L+R)·½, in which the
        // side term cancels and the mid term reproduces the pre-593 mono level.
        {
            const FRAC_1_SQRT_2: f32 = std::f32::consts::FRAC_1_SQRT_2;
            for track_idx in 0..self.tracks.len() {
                if self.tracks[track_idx].stereo_bus_inject.is_empty() {
                    continue;
                }
                let voice_node = match self.tracks[track_idx].voice_node {
                    Some(v) => v,
                    None => continue,
                };
                let vol = self.tracks[track_idx].volume;
                let (cp_l, cp_r) = Self::constant_power_pan_gains(self.tracks[track_idx].pan);
                self.synth_inject_l.resize(block_size, 0.0);
                self.synth_inject_r.resize(block_size, 0.0);
                {
                    let ctx = ProcessContext {
                        sample_rate,
                        block_size,
                        channels: 1,
                        buffers: &mut self.buffers,
                        time_samples: self.time_samples,
                        tempo: self.tempo,
                        time_sig: self.time_sig,
                        mod_sources: mod_sources_opt,
                    };
                    let rendered = self
                        .graph
                        .get_node_mut(voice_node)
                        .and_then(|node| node.processor.render_external_stereo(&ctx));
                    if let Some((pl, pr)) = rendered {
                        let len = block_size.min(pl.len()).min(pr.len());
                        for i in 0..len {
                            let mid = (pl[i] + pr[i]) * FRAC_1_SQRT_2;
                            let side = (pl[i] - pr[i]) * 0.5;
                            self.synth_inject_l[i] = (mid * cp_l + side) * vol;
                            self.synth_inject_r[i] = (mid * cp_r - side) * vol;
                        }
                        for i in len..block_size {
                            self.synth_inject_l[i] = 0.0;
                            self.synth_inject_r[i] = 0.0;
                        }
                    } else {
                        self.synth_inject_l[..block_size].fill(0.0);
                        self.synth_inject_r[..block_size].fill(0.0);
                    }
                }
                let dests = self.tracks[track_idx].stereo_bus_inject.clone();
                for (inj_l, inj_r, send) in dests {
                    if (send - 1.0).abs() < 1e-6 {
                        self.graph.inject_audio(inj_l, &self.synth_inject_l[..block_size]);
                        self.graph.inject_audio(inj_r, &self.synth_inject_r[..block_size]);
                    } else {
                        self.synth_inject_scaled.resize(block_size, 0.0);
                        for i in 0..block_size {
                            self.synth_inject_scaled[i] = self.synth_inject_l[i] * send;
                        }
                        self.graph.inject_audio(inj_l, &self.synth_inject_scaled[..block_size]);
                        for i in 0..block_size {
                            self.synth_inject_scaled[i] = self.synth_inject_r[i] * send;
                        }
                        self.graph.inject_audio(inj_r, &self.synth_inject_scaled[..block_size]);
                    }
                }
            }
        }

        // Routed one-shots must enter their lane bus before graph processing so
        // they share its aggregate insert chain with MIDI voices.
        if self.oneshots.iter().any(|one| one.bus_name.is_some()) {
            let block_start = self.time_samples;
            let block_end = block_start + block_size as u64;
            let mut oneshots = std::mem::take(&mut self.oneshots);
            let mut bus_sample_mix: HashMap<String, (Vec<f32>, Vec<f32>)> = self
                .bus_sample_inject
                .keys()
                .map(|name| {
                    (
                        name.clone(),
                        (vec![0.0; block_size], vec![0.0; block_size]),
                    )
                })
                .collect();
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
                self.oneshot_buffer.resize(block_size, 0.0);
                self.oneshot_buffer_right.resize(block_size, 0.0);
                self.oneshot_buffer.fill(0.0);
                self.oneshot_buffer_right.fill(0.0);
                let sub_len = block_size - local;
                os.sampler.render_stereo(
                    sample_rate,
                    &mut self.oneshot_buffer[local..local + sub_len],
                    &mut self.oneshot_buffer_right[local..local + sub_len],
                );
                if let Some(strip) = os.strip.as_mut() {
                    if !strip.insert_l.is_empty() {
                        Self::apply_master_effects(
                            &mut strip.insert_l,
                            &mut self.master_effect_buffer,
                            &mut self.oneshot_buffer[..block_size],
                            sample_rate,
                            self.time_samples,
                            self.tempo,
                            self.time_sig,
                            &mut self.buffers,
                            None,
                        );
                    }
                    if !strip.insert_r.is_empty() {
                        Self::apply_master_effects(
                            &mut strip.insert_r,
                            &mut self.master_effect_buffer,
                            &mut self.oneshot_buffer_right[..block_size],
                            sample_rate,
                            self.time_samples,
                            self.tempo,
                            self.time_sig,
                            &mut self.buffers,
                            None,
                        );
                    }
                    let (pan_l, pan_r) = Self::stereo_balance_gains(strip.pan);
                    for value in &mut self.oneshot_buffer {
                        *value *= strip.volume * pan_l;
                    }
                    for value in &mut self.oneshot_buffer_right {
                        *value *= strip.volume * pan_r;
                    }
                }
                if let Some((left, right)) = bus_sample_mix.get_mut(bus_name) {
                    for (mixed, sample) in left.iter_mut().zip(&self.oneshot_buffer) {
                        *mixed += *sample;
                    }
                    for (mixed, sample) in right.iter_mut().zip(&self.oneshot_buffer_right) {
                        *mixed += *sample;
                    }
                }
            }
            for (bus_name, (left_buffer, right_buffer)) in bus_sample_mix {
                if let Some(&(left, right)) = self.bus_sample_inject.get(&bus_name) {
                    self.graph.inject_audio(left, &left_buffer);
                    self.graph.inject_audio(right, &right_buffer);
                }
            }
            self.oneshots = oneshots;
        }

        // Process signal graph (inline expressions like `saw(440hz) -> lpf(1000)`).
        // Injectable drum nodes are now populated so their audio flows through bus FX.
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
                mod_sources: mod_sources_opt,
            };
            if let Some(graph_out) = self.graph.process(&mut ctx) {
                let len = graph_out.len().min(self.graph_output_buffer.len());
                self.graph_output_buffer[..len].copy_from_slice(&graph_out[..len]);
                if len < self.graph_output_buffer.len() {
                    self.graph_output_buffer[len..].fill(0.0);
                }
            } else {
                self.graph_output_buffer.fill(0.0);
            }
        }

        // Per-track voice rendering: process each registered track independently.
        self.track_mix_buffer.resize(block_size, 0.0);
        self.track_mix_buffer.fill(0.0);
        self.track_mix_left_buffer.resize(block_size, 0.0);
        self.track_mix_left_buffer.fill(0.0);
        self.track_mix_right_buffer.resize(block_size, 0.0);
        self.track_mix_right_buffer.fill(0.0);
        // track_buffer is already resized above (pre-injection pass).
        // active_track_flags already computed above.
        let has_global_effects = !self.active_effects.is_empty();

        for track_idx in 0..self.tracks.len() {
            let track_id = self.tracks[track_idx].track_id;
            let voice_node = self.tracks[track_idx].voice_node;
            let synth_output = self.tracks[track_idx].synth_output_node;
            let has_track_effects = !self.tracks[track_idx].effects.is_empty();
            let migrated_output = self.tracks[track_idx].track_output_node;
            let routed_to_bus = self.tracks[track_idx].routed_to_bus;

            if routed_to_bus {
                // This track's audio is wired into a bus summing node via the
                // graph (set up by wire_track_to_bus). graph.process() above has
                // already pushed the track's audio through the bus effects chain.
                // We read the bus output in the post-track loop below, so there is
                // nothing to accumulate here. Skipping avoids double-counting.
                continue;
            }

            // Stereo voice-sum fast-path (sprint 592). A direct-to-master synth
            // track whose graph output IS its voice pool (no post-pool effects —
            // `track_output_node == voice_node`, no owned mono effect chain) reads
            // the pool's genuine L/R sum, which carries per-voice pan and
            // native-stereo (super-saw) width the mono graph-node buffer folds
            // away.
            //
            // Track pan must remain a *constant-power placement of the whole
            // track* (unchanged from pre-592) while the source's intrinsic width
            // survives. A mid/side split achieves both and is byte-compatible for
            // centred voices:
            //   mid  D = (L + R)·√½   — exactly the old mono track sample
            //   side S = (L − R)·½    — 0 when every voice is centred
            //   out_l = D·cpₗ + S ,  out_r = D·cpᵣ − S   (× volume)
            // For a centred track S = 0 so `out = D·cp`, i.e. the pre-592 render
            // sample-for-sample; a hard-panned voice (L=m,R=0, track centred)
            // yields out_l=m, out_r=0 — a true hard placement. Anything with
            // post-pool FX, a bus route, or a mono master falls through to the
            // mono paths below (also byte-compatible).
            if stereo_output
                && !has_track_effects
                && voice_node.is_some()
                && migrated_output == voice_node
            {
                let voice_node_id = voice_node.unwrap();
                let active = self
                    .graph
                    .get_node(voice_node_id)
                    .map(|n| n.processor.active_count())
                    .unwrap_or(0);
                if active == 0 {
                    continue;
                }
                let vol = self.tracks[track_idx].volume;
                let (cp_l, cp_r) = Self::constant_power_pan_gains(self.tracks[track_idx].pan);
                const FRAC_1_SQRT_2: f32 = std::f32::consts::FRAC_1_SQRT_2;
                if let Some(node) = self.graph.get_node(voice_node_id) {
                    if let Some((pl, pr)) = node.processor.stereo_out() {
                        let len = self
                            .track_mix_left_buffer
                            .len()
                            .min(pl.len())
                            .min(pr.len());
                        for i in 0..len {
                            let mid = (pl[i] + pr[i]) * FRAC_1_SQRT_2;
                            let side = (pl[i] - pr[i]) * 0.5;
                            self.track_mix_left_buffer[i] += (mid * cp_l + side) * vol;
                            self.track_mix_right_buffer[i] += (mid * cp_r - side) * vol;
                        }
                    }
                }
                continue;
            }

            if let Some(output_id) = migrated_output {
                // Fast path: voice + effect chain live in the graph already
                // (migrated by migrate_effects_to_graph). graph.process() above
                // has produced the tail's output. Read it; skip the legacy
                // alternating-buffer effect loop entirely. Always read — even
                // for silent voices — so stateful FX tails (reverb, delay)
                // continue to evolve.
                if let Some(node_output) = self.graph.get_node_output(output_id) {
                    let len = self.track_buffer.len().min(node_output.len());
                    self.track_buffer[..len].copy_from_slice(&node_output[..len]);
                    if len < self.track_buffer.len() {
                        self.track_buffer[len..].fill(0.0);
                    }
                } else {
                    self.track_buffer.fill(0.0);
                }
            } else if let Some(voice_node_id) = voice_node {
                // Polyphonic synth path: the VoicePoolNode is a graph node and
                // has already been processed by graph.process() above. Read its
                // mixed output directly. Skip silent tracks unless they have
                // effects whose tails still need to ring out.
                let active = self
                    .graph
                    .get_node(voice_node_id)
                    .map(|n| n.processor.active_count())
                    .unwrap_or(0);

                if active > 0 {
                    if let Some(node_output) = self.graph.get_node_output(voice_node_id) {
                        let len = self.track_buffer.len().min(node_output.len());
                        self.track_buffer[..len].copy_from_slice(&node_output[..len]);
                        if len < self.track_buffer.len() {
                            self.track_buffer[len..].fill(0.0);
                        }
                    } else {
                        self.track_buffer.fill(0.0);
                    }
                } else if !has_track_effects {
                    continue;
                } else {
                    self.track_buffer.fill(0.0);
                }
            } else if let Some(output_node) = synth_output {
                // Monophonic synth path: read this track's output directly
                // from the signal graph (already processed above).
                if let Some(node_output) = self.graph.get_node_output(output_node) {
                    let len = self.track_buffer.len().min(node_output.len());
                    self.track_buffer[..len].copy_from_slice(&node_output[..len]);
                    if len < self.track_buffer.len() {
                        self.track_buffer[len..].fill(0.0);
                    }
                } else {
                    self.track_buffer.fill(0.0);
                }
            } else {
                // Voice-based path: process voices tagged with this track_id
                if self.active_track_flags[track_idx] {
                    self.voices.process_track(track_id, block_size, sample_rate, &mut self.track_buffer,);
                } else if !has_track_effects {
                    continue;
                } else {
                    // No active voices, but keep processing effects for tails.
                    self.track_buffer.fill(0.0);
                }
            }

            // Apply this track's effect chain (owned processors)
            if has_track_effects {
                let block_size = self.track_buffer.len();
                self.effect_buffer.resize(block_size, 0.0);

                let ctx = ProcessContext {
                    sample_rate,
                    block_size,
                    channels: 1,
                    buffers: &mut self.buffers,
                    time_samples: self.time_samples,
                    tempo: self.tempo,
                    time_sig: self.time_sig,
                    mod_sources: mod_sources_opt,
                };

                let mut src_is_track = true;
                for proc in &mut self.tracks[track_idx].effects {
                    if src_is_track {
                        let inputs: &[&[f32]] = &[&self.track_buffer];
                        proc.process(&ctx, inputs, &mut self.effect_buffer);
                    } else {
                        let inputs: &[&[f32]] = &[&self.effect_buffer];
                        proc.process(&ctx, inputs, &mut self.track_buffer);
                    }
                    src_is_track = !src_is_track;
                }

                // If the final output ended up in effect_buffer, copy once back.
                if !src_is_track {
                    self.track_buffer.copy_from_slice(&self.effect_buffer);
                }
            }

            // Accumulate into track mix with volume and optional stereo pan.
            let vol = self.tracks[track_idx].volume;
            if stereo_output {
                let (pan_left, pan_right) =
                    Self::constant_power_pan_gains(self.tracks[track_idx].pan);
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
        //
        // Dual-summing stereo bus (sprint 399):
        //   L channel → bus.effect_chain tail (or summing_node if no FX)
        //   R channel → summing_node_r, then bus_fx_right[name] applied
        //
        // This gives each track its own stereo position even when multiple tracks
        // share the same bus and its effects chain.
        {
            // Phase 1: collect (l_output_id, r_summing_id, master_gain, bus_name)
            // while holding an immutable borrow of self.graph.
            let bus_info: Vec<(graph::NodeId, graph::NodeId, f32, String)> = {
                let levels = self.graph.master_levels();
                self.graph
                    .bus_entries()
                    .filter_map(|(name, bus_node)| {
                        if self.graph.bus_is_exclusive_input(name) {
                            return None;
                        }
                        // Only include buses that have at least one input wired
                        // (empty buses produce silence; skip them for efficiency).
                        if bus_node.inputs.is_empty() {
                            return None;
                        }
                        let l_output_id = bus_node.effect_chain.unwrap_or(bus_node.summing_node);
                        let r_summing_id = bus_node.effect_chain_r.unwrap_or(bus_node.summing_node_r);
                        let level_db = levels.get(name).copied().unwrap_or(0.0);
                        let master_gain = Self::db_to_linear(level_db) as f32;
                        Some((l_output_id, r_summing_id, master_gain, name.to_string()))
                    })
                    .collect()
            };

            // Phase 2: read L and R outputs and accumulate into the mix buffers.
            // L is already processed by the graph (effects chain ran during
            // graph.process()).  R is read raw from summing_node_r, then any
            // owned R-effects (bus_fx_right) are applied in-place before mixing.
            for (l_output_id, r_summing_id, master_gain, bus_name) in bus_info {
                // --- L channel ---
                if let Some(l_out) = self.graph.get_node_output(l_output_id) {
                    let len = l_out.len().min(block_size);
                    if stereo_output {
                        for i in 0..len {
                            self.track_mix_left_buffer[i] += l_out[i] * master_gain;
                        }
                    } else {
                        // Mono: L contributes half the bus power (R adds the other half).
                        for i in 0..len {
                            self.track_mix_buffer[i] += l_out[i] * master_gain * 0.5;
                        }
                    }
                }

                // --- R channel ---
                if stereo_output {
                    // Copy R output from the graph into our scratch buffer so we
                    // can apply R-effects in place without holding a graph borrow.
                    let r_len = self
                        .graph
                        .get_node_output(r_summing_id)
                        .map(|s| s.len().min(block_size))
                        .unwrap_or(0);
                    self.bus_fx_buffer.resize(r_len.max(1), 0.0);
                    if r_len > 0 {
                        let r_raw = self.graph.get_node_output(r_summing_id).unwrap();
                        self.bus_fx_buffer[..r_len].copy_from_slice(&r_raw[..r_len]);
                    } else {
                        self.bus_fx_buffer.fill(0.0);
                    }
                    // Apply owned R effects chain if registered by SetBusEffects.
                    if self
                        .graph
                        .get_bus(&bus_name)
                        .and_then(|bus| bus.effect_chain_r)
                        .is_none()
                    {
                        if let Some(r_procs) = self.bus_fx_right.get_mut(&bus_name) {
                            if !r_procs.is_empty() {
                                Self::apply_master_effects(
                                    r_procs,
                                    &mut self.master_effect_buffer,
                                    &mut self.bus_fx_buffer,
                                    sample_rate,
                                    self.time_samples,
                                    self.tempo,
                                    self.time_sig,
                                    &mut self.buffers,
                                    None,
                                );
                            }
                        }
                    }
                    for i in 0..r_len {
                        self.track_mix_right_buffer[i] += self.bus_fx_buffer[i] * master_gain;
                    }
                } else {
                    // Mono: R contributes half (matches L above).
                    if let Some(r_out) = self.graph.get_node_output(r_summing_id) {
                        let len = r_out.len().min(block_size);
                        for i in 0..len {
                            self.track_mix_buffer[i] += r_out[i] * master_gain * 0.5;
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
                self.oneshot_buffer[..sub_len].fill(0.0);
                self.oneshot_buffer_right[..sub_len].fill(0.0);
                os.sampler.render_stereo(
                    sample_rate,
                    &mut self.oneshot_buffer[..sub_len],
                    &mut self.oneshot_buffer_right[..sub_len],
                );

                // Track-strip routing (sprint 565): a clip that belongs to a
                // track gets that track's inserts (per channel), volume, and
                // pan before it is summed. Inserts run independently on L/R so
                // the stereo image survives; pan is a constant-power balance,
                // not a mono collapse. A clip with no strip keeps the legacy
                // straight-to-master behaviour (identical output).
                let (vol_l, vol_r) = if let Some(strip) = os.strip.as_mut() {
                    if !strip.insert_l.is_empty() {
                        Self::apply_master_effects(
                            &mut strip.insert_l,
                            &mut self.master_effect_buffer,
                            &mut self.oneshot_buffer[..sub_len],
                            sample_rate,
                            self.time_samples,
                            self.tempo,
                            self.time_sig,
                            &mut self.buffers,
                            None,
                        );
                    }
                    if !strip.insert_r.is_empty() {
                        Self::apply_master_effects(
                            &mut strip.insert_r,
                            &mut self.master_effect_buffer,
                            &mut self.oneshot_buffer_right[..sub_len],
                            sample_rate,
                            self.time_samples,
                            self.tempo,
                            self.time_sig,
                            &mut self.buffers,
                            None,
                        );
                    }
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
        let mut untracked_buffer = std::mem::take(&mut self.untracked_buffer);
        untracked_buffer.resize(block_size, 0.0);
        untracked_buffer.fill(0.0);

        if has_untracked {
            let untracked = self.voices.process_untracked(block_size, sample_rate);
            let len = untracked_buffer.len().min(untracked.len());
            untracked_buffer[..len].copy_from_slice(&untracked[..len]);
        }

        // Apply legacy global effects to untracked voices.
        // Keep this path active if effects exist so stateful tails can decay.
        if has_untracked || has_global_effects {
            self.apply_effects(&mut untracked_buffer);
        }
        self.untracked_buffer = untracked_buffer;

        // Master FX chain — applied to the pre-output mix, post per-track
        // panning and untracked-voice summing. Runs on each channel buffer
        // independently with `channels: 1`, matching how per-track FX work.
        if !self.master_effects.is_empty() {
            // Pre-sum the untracked voices into the same mix the listener
            // will hear, so master FX sees the full pre-output signal.
            if stereo_output {
                let mut left = std::mem::take(&mut self.track_mix_left_buffer);
                let mut right = std::mem::take(&mut self.track_mix_right_buffer);
                // Bake graph + untracked into L/R *before* the master FX so
                // the chain processes the same signal that would have hit
                // the speakers. (Per-track buffers already have vol/pan.)
                for i in 0..block_size.min(left.len()).min(right.len()) {
                    let g = self.graph_output_buffer[i];
                    let u = self.untracked_buffer[i];
                    left[i] += g + u;
                    right[i] += g + u;
                }
                Self::apply_master_effects(
                    &mut self.master_effects,
                    &mut self.master_effect_buffer,
                    &mut left,
                    sample_rate,
                    self.time_samples,
                    self.tempo,
                    self.time_sig,
                    &mut self.buffers,
                    None,
                );
                // Use the cloned right-channel chain when available so
                // stateful FX keep independent state per channel. Falls
                // back to the L chain (the pre-fix behaviour) when a
                // processor in the chain couldn't be cloned.
                let right_chain = if self.master_effects_right.is_empty() {
                    &mut self.master_effects
                } else {
                    &mut self.master_effects_right
                };
                Self::apply_master_effects(
                    right_chain,
                    &mut self.master_effect_buffer,
                    &mut right,
                    sample_rate,
                    self.time_samples,
                    self.tempo,
                    self.time_sig,
                    &mut self.buffers,
                    None,
                );
                // After master FX, the L/R buffers ARE the final mix —
                // zero the other contributors so the output-assembly loop
                // below doesn't double-sum.
                self.track_mix_left_buffer = left;
                self.track_mix_right_buffer = right;
                self.graph_output_buffer.fill(0.0);
                self.untracked_buffer.fill(0.0);
            } else {
                let mut mono = std::mem::take(&mut self.track_mix_buffer);
                for i in 0..block_size.min(mono.len()) {
                    mono[i] += self.graph_output_buffer[i] + self.untracked_buffer[i];
                }
                Self::apply_master_effects(
                    &mut self.master_effects,
                    &mut self.master_effect_buffer,
                    &mut mono,
                    sample_rate,
                    self.time_samples,
                    self.tempo,
                    self.time_sig,
                    &mut self.buffers,
                    None,
                );
                self.track_mix_buffer = mono;
                self.graph_output_buffer.fill(0.0);
                self.untracked_buffer.fill(0.0);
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
                let mixed = self.graph_output_buffer[i]
                    + self.track_mix_buffer[i]
                    + self.untracked_buffer[i];
                let gain = self.master_out[0].next();
                self.master_out[1].next();
                output[i] = self.finish_sample(mixed, gain);
            }
        } else {
            for (i, frame) in output.chunks_exact_mut(channels).take(frames).enumerate() {
                let graph = self.graph_output_buffer[i];
                let untracked = self.untracked_buffer[i];
                let gain_l = self.master_out[0].next();
                let gain_r = self.master_out[1].next();
                let left = self.finish_sample(
                    graph + self.track_mix_left_buffer[i] + untracked,
                    gain_l,
                );
                let right = self.finish_sample(
                    graph + self.track_mix_right_buffer[i] + untracked,
                    gain_r,
                );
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
            }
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
        let clamped = pan.clamp(-1.0, 1.0) as f64;
        let angle = (clamped + 1.0) * std::f64::consts::FRAC_PI_4;
        (angle.cos() as f32, angle.sin() as f32)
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

    fn handle_event(&mut self, event: ScheduledEvent) {
        match event.event {
            MusicalEvent::NoteOn { pitch, velocity, voice, waveform, adsr, track_id, pitch_env, pan, expression, } => {
                let track_idx = track_id.and_then(|tid| self.track_indices.get(&tid).copied());
                let voice_node = track_idx
                    .and_then(|idx| self.tracks.get(idx))
                    .and_then(|t| t.voice_node);
                let routed_to_bus = track_idx
                    .and_then(|idx| self.tracks.get(idx))
                    .map(|t| t.routed_to_bus)
                    .unwrap_or(false);

                // Per-note pan routing (sprint 592/593). A voice-pool track
                // carries pan *per voice* at the stereo voice sum, so
                // simultaneous notes at divergent pans no longer collapse to the
                // last note's pan. This holds for direct-to-master tracks AND —
                // since sprint 593 — bus-routed *pure* voice-pool tracks, whose
                // stereo now reaches the bus via dual-inject (`stereo_bus_inject`)
                // and whose per-voice pan rides the pool's L/R through the
                // mid/side sum. The sprint-591 `set_track_pan`-at-note-on shim is
                // retired for both. It survives only where width genuinely can't:
                // (a) bus-routed pool tracks with post-pool FX (mono bus split),
                // and (b) VoiceManager (drum) tracks with no voice pool — for
                // both, track-pan-at-note-on remains the honest 80/20.
                let uses_stereo_inject = track_idx
                    .and_then(|idx| self.tracks.get(idx))
                    .map(|t| !t.stereo_bus_inject.is_empty())
                    .unwrap_or(false);
                let per_voice_pan =
                    voice_node.is_some() && (!routed_to_bus || uses_stereo_inject);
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
                        node.processor.note_on_expressive(pitch, velocity, note_pan, adsr, expression);
                    }
                } else {
                    // Route to the VoiceManager. The voice is picked now, when
                    // the note starts, because only now is it known which
                    // voices are still sounding.
                    let note = voice;
                    let voice = self.voices.allocate();
                    self.note_voices.retain(|_, playing| *playing != voice);
                    self.note_voices.insert(note, voice);
                    if let Some(v) = self.voices.get_mut(voice) {
                        v.waveform = waveform;
                        v.track_id = track_id;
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
                        node.processor.note_off(pitch);
                    }
                } else if let Some(playing) = self.note_voices.remove(&voice) {
                    self.voices.note_off(playing);
                }
            }
            MusicalEvent::ParamChange { node_id, param, value, } => {
                let nid = graph::NodeId(node_id);
                if let Some(node) = self.graph.get_node_mut(nid) {
                    node.processor.set_param(&param, value);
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
        self.scheduler.clear();
        self.event_buffer.clear();
        self.scheduled_oneshots.clear();
        self.oneshots.clear();
        self.song_duration_samples = None;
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
                pan: Some(pan),
                expression: NoteExpression::default(),
            },
        });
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
        });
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
    /// implementations. Envelope and downstream effect tails remain active.
    pub fn stop_all_now(&mut self) {
        self.voices.stop_all();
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
        self.schedule_note_with_waveform(
            pitch,
            velocity,
            start_time,
            duration_samples,
            Waveform::default(),
            None,
            None,
        )
    }

    /// Schedule a note with specific waveform and optional track assignment.
    #[must_use = "the VoiceId is needed to trigger an early note_off; discarding it prevents manual release"]
    pub fn schedule_note_with_waveform(
        &mut self,
        pitch: u8,
        velocity: f64,
        start_time: u64,
        duration_samples: u64,
        waveform: Waveform,
        adsr: Option<(f64, f64, f32, f64)>,
        track_id: Option<u32>,
    ) -> VoiceId {
        self.schedule_note_full(pitch, velocity, start_time, duration_samples, waveform, adsr, track_id, None, None,)
    }

    /// Schedule a note with all parameters including pitch envelope.
    #[must_use = "the VoiceId is needed to trigger an early note_off; discarding it prevents manual release"]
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
        self.schedule_note_expressive(
            pitch,
            velocity,
            start_time,
            duration_samples,
            waveform,
            adsr,
            track_id,
            pitch_env,
            pan,
            NoteExpression::default(),
        )
    }

    /// Schedule a note with a per-voice expression gesture. The duration is
    /// copied into the expression so normalized ranges follow note resizing.
    #[allow(clippy::too_many_arguments)]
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
        mut expression: NoteExpression,
    ) -> VoiceId {
        let voice_id = VoiceId::new();
        expression.duration_samples = duration_samples;
        expression.tempo_bpm = self.tempo;

        self.scheduler.schedule(ScheduledEvent {
            time_samples: start_time,
            event: MusicalEvent::NoteOn {
                pitch,
                velocity,
                voice: voice_id,
                waveform,
                adsr,
                track_id,
                pitch_env,
                pan,
                expression,
            },
        });

        self.scheduler.schedule(ScheduledEvent {
            time_samples: start_time + duration_samples,
            event: MusicalEvent::NoteOff { voice: voice_id, pitch, track_id, },
        });

        voice_id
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
    pub fn register_track(&mut self, effects: Vec<Box<dyn graph::Processor>>) -> u32 {
        let track_id = self.next_track_id;
        self.next_track_id += 1;
        let idx = self.tracks.len();
        self.tracks.push(TrackState {
            track_id,
            name: None,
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
            stereo_bus_inject: Vec::new(),
        });
        self.track_indices.insert(track_id, idx);
        track_id
    }

    /// Put `effects` in front of the track's own effects. A synth's stages
    /// after its `adsr` use this so they process the sum of the track's notes.
    /// Call it before `set_track_synth_voices`, which moves the effects into
    /// the signal graph.
    pub fn prepend_track_effects(&mut self, track_id: u32, effects: Vec<Box<dyn graph::Processor>>) {
        if let Some(&idx) = self.track_indices.get(&track_id) {
            self.tracks[idx].effects.splice(0..0, effects);
        }
    }

    /// Migrate this track's owned effect chain into the signal graph, wired
    /// from `head_node` (the track's voice/synth output) through each effect
    /// in series. On success the legacy `effects` vector is cleared and
    /// `track_output_node` is set to the chain's tail (or `head_node` if the
    /// chain is empty). On failure (any effect can't be cloned into the
    /// graph) the track stays on the legacy alternating-buffer path.
    fn migrate_effects_to_graph(&mut self, idx: usize, head_node: graph::NodeId) {
        if self.tracks[idx].effects.is_empty() {
            self.tracks[idx].track_output_node = Some(head_node);
            return;
        }

        let mut cloned: Vec<Box<dyn graph::Processor>> =
            Vec::with_capacity(self.tracks[idx].effects.len());
        for proc in &self.tracks[idx].effects {
            match proc.clone_processor() {
                Some(c) => cloned.push(c),
                None => return, // stay on legacy path
            }
        }

        let mut node_ids: Vec<graph::NodeId> = Vec::with_capacity(cloned.len());
        let mut prev = head_node;
        for proc in cloned {
            let id = self.graph.add_node(proc);
            self.graph.connect(prev, id);
            node_ids.push(id);
            prev = id;
        }

        self.tracks[idx].effects.clear();
        self.tracks[idx].effect_nodes = node_ids;
        self.tracks[idx].track_output_node = Some(prev);
    }

    /// Set a synth voice pool for a track (for polyphonic graph synths).
    ///
    /// The pool is wrapped in a `VoicePoolNode` and added to the signal graph
    /// so its audio output is a real graph node that can be wired into bus FX
    /// chains, sends, and master routing. The previous design kept pools
    /// outside the graph entirely, which is why bus FX was bypassed for the
    /// DAW's track-based playback (see `planning/master-fx-investigation.md`).
    pub fn set_track_synth_voices(&mut self, track_id: u32, pool: SynthVoicePool) {
        if let Some(&idx) = self.track_indices.get(&track_id) {
            let node_id = self.graph.add_node(Box::new(VoicePoolNode::new(pool)));
            self.tracks[idx].voice_node = Some(node_id);
            self.migrate_effects_to_graph(idx, node_id);
        }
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

    /// Set track volume in linear gain.
    pub fn set_track_volume(&mut self, track_id: u32, volume: f32) {
        if let Some(&idx) = self.track_indices.get(&track_id) {
            let v = volume.max(0.0);
            self.tracks[idx].volume = v;
            // For bus-routed tracks, volume is baked into the L and R GainNodes
            // as `vol × pan_l` and `vol × pan_r` respectively.  Update ALL bus
            // send GainNodes so every bus this track contributes to sees the
            // correct volume (a track can be wired to multiple buses simultaneously).
            let pan = self.tracks[idx].pan;
            let (pan_l, pan_r) = Self::constant_power_pan_gains(pan);
            let gain_l_ids: Vec<_> = self.tracks[idx].bus_send_gain_nodes.clone();
            let gain_r_ids: Vec<_> = self.tracks[idx].bus_send_gain_nodes_r.clone();
            for id in gain_l_ids {
                if let Some(node) = self.graph.get_node_mut(id) {
                    node.processor.set_param("gain", v * pan_l);
                }
            }
            for id in gain_r_ids {
                if let Some(node) = self.graph.get_node_mut(id) {
                    node.processor.set_param("gain", v * pan_r);
                }
            }
        }
    }

    /// Set track pan position (-1.0 left to 1.0 right).
    ///
    /// For bus-routed tracks, pan is applied by updating the gains of all L and
    /// R GainNodes in the signal graph (one pair per bus, inserted by
    /// `wire_track_to_bus`).  Updating ALL pairs ensures that tracks wired to
    /// multiple buses see the correct pan regardless of which pair was created
    /// last.
    pub fn set_track_pan(&mut self, track_id: u32, pan: f32) {
        if let Some(&idx) = self.track_indices.get(&track_id) {
            self.tracks[idx].pan = pan.clamp(-1.0, 1.0);
            let vol = self.tracks[idx].volume;
            let (pan_l, pan_r) = Self::constant_power_pan_gains(self.tracks[idx].pan);
            let gain_l_ids: Vec<_> = self.tracks[idx].bus_send_gain_nodes.clone();
            let gain_r_ids: Vec<_> = self.tracks[idx].bus_send_gain_nodes_r.clone();
            for id in gain_l_ids {
                if let Some(node) = self.graph.get_node_mut(id) {
                    node.processor.set_param("gain", vol * pan_l);
                }
            }
            for id in gain_r_ids {
                if let Some(node) = self.graph.get_node_mut(id) {
                    node.processor.set_param("gain", vol * pan_r);
                }
            }
        }
    }

    /// Wire a track's final output node into the named bus's summing node so
    /// the bus effects chain processes this track's audio. Must be called after
    /// `set_track_synth_voices` / `set_track_synth_output` (which set
    /// `track_output_node`). Returns `true` if both the track and the bus exist
    /// and the connection was made; returns `false` and is a no-op otherwise
    /// (e.g., legacy path tracks without a graph output node, or bus not found).
    ///
    /// When this succeeds the engine skips the direct per-track accumulation
    /// for this track and instead reads the bus output after all tracks have
    /// been processed, avoiding double-counting while preserving bus effects.
    /// Wire `track_id` into the named bus, scaling its contribution by `send_level`.
    ///
    /// `send_level` is a linear multiplier applied *on top of* the track's own
    /// volume and pan.  1.0 = full-level send (the classic behaviour), 0.5 = −6 dB
    /// pre-fader send, etc.  This is the signal-flow equivalent of an Ableton
    /// send-return with the send knob at the chosen position.
    pub fn wire_track_to_bus(&mut self, track_id: u32, bus_name: &str, send_level: f32) -> bool {
        if let Some(&idx) = self.track_indices.get(&track_id) {
            // Sprint 593 dual-inject: a *pure* voice-pool track (its graph
            // output IS the pool node — no post-pool FX) routes its genuine
            // stereo into the bus's separate L/R summing nodes, so per-voice pan
            // and native-stereo (super-saw) width survive the mono-per-node
            // graph. A track with post-pool FX (track_output_node != voice_node)
            // falls through to the legacy mono split below — that chain is mono
            // anyway, so there is no width to preserve.
            if let Some(voice_node) = self.tracks[idx].voice_node {
                if self.tracks[idx].track_output_node == Some(voice_node) {
                    return self.wire_voice_pool_to_bus_stereo(idx, voice_node, bus_name, send_level);
                }
            }
            if let Some(output_node) = self.tracks[idx].track_output_node {
                let volume = self.tracks[idx].volume;
                let pan = self.tracks[idx].pan;
                let (pan_l, pan_r) = Self::constant_power_pan_gains(pan);

                // Two separate GainNodes encode this track's volume, pan, AND the
                // per-bus send level so each bus receives a properly-scaled signal:
                //
                //   gain_l = vol × pan_l × send_level  →  L summing node
                //   gain_r = vol × pan_r × send_level  →  R summing node
                //
                // This gives true per-track stereo within the bus: a track hard-left
                // (pan=-1) contributes 1.0 to L and ~0 to R regardless of the other
                // tracks in the same bus.
                //
                // Bus effects (compressor, EQ, …) run on L in the graph and are
                // replicated to an owned R-chain (`bus_fx_right`) so dynamics are
                // processed independently per channel with consistent parameters.
                let gain_l = self.graph.add_node(Box::new(graph::GainNode::new(volume * pan_l * send_level)));
                let gain_r = self.graph.add_node(Box::new(graph::GainNode::new(volume * pan_r * send_level)));
                self.graph.connect(output_node, gain_l);
                self.graph.connect(output_node, gain_r);

                if self.graph.send_stereo_to_bus(gain_l, gain_r, bus_name) {
                    self.tracks[idx].routed_to_bus = true;
                    // Push (not overwrite) so tracks wired to multiple buses
                    // retain gain-node references for all of them.  Both
                    // set_track_volume and set_track_pan iterate the full Vec.
                    self.tracks[idx].bus_send_gain_nodes.push(gain_l);
                    self.tracks[idx].bus_send_gain_nodes_r.push(gain_r);
                    return true;
                }

                // Bus not found — remove the dangling gain nodes.
                self.graph.remove_node(gain_l);
                self.graph.remove_node(gain_r);
            }
        }
        false
    }

    /// Wire a pure voice-pool track's stereo into a bus via dual-inject
    /// (sprint 593). Two `InjectableNode`s (L, R) are created and connected to
    /// the bus's separate L/R summing nodes; the pool is flagged for external
    /// (pre-graph) rendering so `process()` drives it once and injects its
    /// mid/side-panned L/R here (see the pre-graph pass in `process`). Returns
    /// `true` on success, `false` (and cleans up) if the bus does not exist.
    fn wire_voice_pool_to_bus_stereo(
        &mut self,
        idx: usize,
        voice_node: graph::NodeId,
        bus_name: &str,
        send_level: f32,
    ) -> bool {
        let block_size = self.config.block_size;
        let inj_l = self.graph.add_node(Box::new(graph::InjectableNode::new(block_size)));
        let inj_r = self.graph.add_node(Box::new(graph::InjectableNode::new(block_size)));
        if self.graph.send_stereo_to_bus(inj_l, inj_r, bus_name) {
            if let Some(node) = self.graph.get_node_mut(voice_node) {
                node.processor.set_external_render(true);
            }
            self.tracks[idx].routed_to_bus = true;
            self.tracks[idx].stereo_bus_inject.push((inj_l, inj_r, send_level));
            return true;
        }
        // Bus not found — remove the dangling injectable nodes.
        self.graph.remove_node(inj_l);
        self.graph.remove_node(inj_r);
        false
    }

    /// Register a named modulation source (LFO, step sequencer, etc.).
    pub fn register_mod_source(&mut self, name: &str, processor: Box<dyn graph::Processor>) {
        self.mod_registry.register(name, processor);
    }

    /// Schedule a one-shot event (sample trigger, etc.) at a specific beat.
    pub fn schedule_oneshot(&mut self, sample: std::sync::Arc<sample::SampleData>, beat: f64) {
        self.scheduled_oneshots.push((sample, beat, None, None));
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
            self.bus_sample_inject
                .insert(bus_name.clone(), (left, right));
        }
        self.scheduled_oneshots
            .push((sample, beat, None, Some(bus_name)));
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
            self.bus_sample_inject
                .insert(bus_name.clone(), (left, right));
        }
        self.scheduled_oneshots.push((
            sample,
            beat,
            Some(OneshotStrip {
                volume,
                pan,
                inserts,
            }),
            Some(bus_name),));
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
        self.scheduled_oneshots
            .push((
            sample, beat, Some(OneshotStrip { volume, pan, inserts, }),
            None,));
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
            let _ = engine.schedule_note_with_waveform(
                69, 0.8, 0, 8192,
                Waveform::default(), None, Some(track_id),
            );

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
        for frame in out.chunks_exact(2) {
            left_peak = left_peak.max(frame[0].abs());
            right_peak = right_peak.max(frame[1].abs());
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

        for frame in out.chunks_exact(2) {
            assert!((frame[0] - 0.5).abs() < 1e-4, "left should be centred mono");
            assert_eq!(frame[0], frame[1], "mono clip must be centred (L == R)");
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
        for frame in out.chunks_exact(2) {
            l = l.max(frame[0].abs());
            r = r.max(frame[1].abs());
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
            Some(ClipStrip { volume: 0.0, pan: 0.0, insert_l: Vec::new(), insert_r: Vec::new(), }),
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
            Some(ClipStrip { volume: 0.5, pan: 0.0, insert_l: Vec::new(), insert_r: Vec::new(), }),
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
            let l: Vec<f32> = out.chunks_exact(2).map(|f| f[0]).collect();
            (l.iter().map(|s| s * s).sum::<f32>() / l.len() as f32).sqrt()
        };

        // Unfiltered strip (volume 1, no insert).
        let mut dry = AudioEngine::new(cfg.clone());
        dry.oneshots.push(ScheduledSample {
            bus_name: None,
            sampler: crate::stdlib::Sampler::new(make_alternating(512)),
            start_sample: 0,
            started: false,
            strip: Some(ClipStrip { volume: 1.0, pan: 0.0, insert_l: Vec::new(), insert_r: Vec::new(), }),
        });
        let mut out_dry = vec![0.0f32; block * 2];
        dry.process(&mut out_dry);
        let dry_rms = rms(&out_dry);

        // LPF insert at 400 Hz on each channel.
        let lpf_l: Box<dyn graph::Processor> = Box::new(crate::stdlib::filter::Lpf::new(400.0, 0.7));
        let lpf_r: Box<dyn graph::Processor> = Box::new(crate::stdlib::filter::Lpf::new(400.0, 0.7));
        let mut wet = AudioEngine::new(cfg);
        wet.oneshots.push(ScheduledSample {
            bus_name: None,
            sampler: crate::stdlib::Sampler::new(make_alternating(512)),
            start_sample: 0,
            started: false,
            strip: Some(ClipStrip { volume: 1.0, pan: 0.0, insert_l: vec![lpf_l], insert_r: vec![lpf_r], }),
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
            Some(ClipStrip { volume: 1.0, pan: 0.0, insert_l: Vec::new(), insert_r: Vec::new(), }),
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
        for frame in out.chunks_exact(2) {
            assert!((frame[0] - 0.5).abs() < 1e-4, "legacy clip unchanged (L)");
            assert!((frame[1] - 0.5).abs() < 1e-4, "legacy clip unchanged (R)");
        }
    }

    #[test]
    fn bus_routed_pure_pool_takes_the_dual_inject_path() {
        // Sprint 593: wiring a *pure* voice-pool track (no post-pool FX) into a
        // bus must take the dual-inject path — two InjectableNodes recorded on
        // the track and the pool flagged for external render — not the legacy
        // mono split (which would record bus_send_gain_nodes instead).
        use crate::stdlib::osc::Saw;

        let mut engine = AudioEngine::new(AudioConfig {
            sample_rate: 44100.0,
            block_size: 256,
            channels: 2,
            max_voices: 8,
        });
        let track_id = engine.register_track(Vec::new());
        let template: Vec<Box<dyn graph::Processor>> = vec![Box::new(Saw::new(440.0))];
        let pool = SynthVoicePool::new(&template, 4, 256, 44100.0).unwrap();
        engine.set_track_synth_voices(track_id, pool);
        let _ = engine.graph.create_bus("b");
        assert!(engine.wire_track_to_bus(track_id, "b", 1.0));

        let idx = engine.track_indices[&track_id];
        assert_eq!(
            engine.tracks[idx].stereo_bus_inject.len(),
            1,
            "pure pool must dual-inject into the bus"
        );
        assert!(
            engine.tracks[idx].bus_send_gain_nodes.is_empty(),
            "pure pool must NOT take the legacy mono split"
        );
    }

    #[test]
    fn bus_routed_divergent_per_note_pans_stay_decorrelated() {
        // Sprint 593 task 4: two simultaneous notes at opposite hard pans on a
        // single bus-routed pure-pool track must reach the bus output on their
        // own sides (decorrelated), not collapse to one track pan — the exact
        // case the retired sprint-591 shim collapsed. Per-voice pan now rides the
        // pool's L/R through the dual-inject mid/side sum.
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
        for f in out.chunks_exact(2) {
            ll += (f[0] * f[0]) as f64;
            rr += (f[1] * f[1]) as f64;
            dot += (f[0] * f[1]) as f64;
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
        let _ = engine.schedule_note_with_waveform(
            69,
            0.8,
            0,
            44100, // ~1 second so it stays gated across the block
            Waveform::default(),
            None,
            Some(track_id),
        );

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
    fn test_process_reuses_event_buffer_capacity() {
        let mut engine = AudioEngine::new(AudioConfig {
            sample_rate: 44100.0,
            block_size: 16,
            channels: 2,
            max_voices: 8,
        });
        engine.event_buffer = Vec::with_capacity(8);
        let initial_capacity = engine.event_buffer.capacity();

        engine.scheduler.schedule(ScheduledEvent {
            time_samples: 0,
            event: MusicalEvent::SectionStart { id: 1 },
        });
        engine.scheduler.schedule(ScheduledEvent {
            time_samples: 8,
            event: MusicalEvent::SectionStart { id: 2 },
        });

        let mut out = vec![0.0f32; 32];
        engine.process(&mut out);
        assert!(
            engine.event_buffer.capacity() >= initial_capacity,
            "event buffer capacity should be retained for reuse"
        );

        // Re-run with no events to ensure the same reusable buffer path remains stable.
        let capacity_after_first = engine.event_buffer.capacity();
        engine.process(&mut out);
        assert_eq!(engine.event_buffer.capacity(), capacity_after_first);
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

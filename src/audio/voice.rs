//! Voice management for polyphonic audio.
//!
//! Handles voice allocation, stealing, and lifecycle management.

use std::collections::HashMap;

use crate::audio::drum::{DrumModel, DrumState};
use crate::audio::graph::{Processor, ProcessContext};
use crate::audio::scheduler::NoteExpression;
use crate::audio::BufferPool;

/// Waveform type for oscillator synthesis.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Waveform {
    /// Sawtooth wave (harmonically rich, buzzy).
    #[default]
    Saw,
    /// Sine wave (pure tone, no harmonics).
    Sine,
    /// Square wave (hollow sound, odd harmonics).
    Square,
    /// Triangle wave (softer than square, odd harmonics with faster rolloff).
    Triangle,
}

impl Waveform {
    /// Create a polyBLEP oscillator processor for this waveform type.
    pub fn create_oscillator(self, freq: f64) -> Box<dyn Processor> {
        match self {
            Waveform::Saw => Box::new(crate::stdlib::Saw::new(freq)),
            Waveform::Sine => Box::new(crate::stdlib::Sine::new(freq)),
            Waveform::Square => Box::new(crate::stdlib::Square::new(freq)),
            Waveform::Triangle => Box::new(crate::stdlib::Triangle::new(freq)),
        }
    }
}

/// Unique identifier for a voice.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct VoiceId(pub u32);

static VOICE_ID_COUNTER: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

impl VoiceId {
    pub fn new() -> Self {
        Self(VOICE_ID_COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed))
    }
}

impl Default for VoiceId {
    fn default() -> Self {
        Self::new()
    }
}

/// Voice state in its lifecycle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VoiceState {
    /// Voice is available for allocation.
    Free,
    /// Voice is actively playing.
    Playing,
    /// Voice is in release phase (note off received).
    Releasing,
    /// Voice has finished and is ready to be freed.
    Finished,
}

/// A single voice instance.
pub struct Voice {
    pub id: VoiceId,
    pub state: VoiceState,
    /// MIDI pitch (0-127).
    pub pitch: u8,
    /// Velocity (0.0-1.0).
    pub velocity: f64,
    /// Gate signal (1.0 while held, 0.0 after release).
    pub gate: f64,
    /// Time since note on (in samples).
    pub age: u64,
    /// Time since release (in samples).
    pub release_time: u64,
    /// Output buffer for this voice.
    output: Vec<f32>,
    /// Oscillator buffer (filled by processor, before envelope).
    osc_buffer: Vec<f32>,
    /// Waveform type for this voice.
    pub waveform: Waveform,
    /// PolyBLEP oscillator processor (replaces naive generate_sample).
    oscillator: Option<Box<dyn Processor>>,
    /// Track this voice belongs to (for per-track routing).
    pub track_id: Option<u32>,
    /// ADSR attack time in samples.
    pub attack: u64,
    /// ADSR decay time in samples.
    pub decay: u64,
    /// ADSR sustain level (0.0-1.0).
    pub sustain: f32,
    /// ADSR release time in samples.
    pub release: u64,
    /// Optional pitch envelope (start_hz, end_hz, decay_samples). When set,
    /// the oscillator frequency sweeps exponentially from start to end, once
    /// per block.
    pub pitch_env: Option<(f64, f64, u64)>,
    /// The drum this voice plays. A drum voice renders its hit through
    /// `drum_state` and ignores the oscillator, the ADSR and the gate.
    pub drum: Option<DrumModel>,
    drum_state: DrumState,
    /// Whether the next block starts a new drum hit.
    drum_pending: bool,
    /// Where in the next block the drum hit starts, in samples.
    pub drum_offset: usize,
    /// Current signed pitch-bend offset in semitones.
    pitch_bend_semitones: f32,
    /// Envelope level captured at note_off time.
    release_start_level: f32,
    /// Pitch/amplitude gesture local to the currently playing note.
    note_expression: NoteExpression,
}

impl Voice {
    #[cfg(test)]
    fn new(block_size: usize, sample_rate: f64) -> Self {
        Self::with_noise_seed(block_size, sample_rate, 0x2545_f491)
    }

    /// A voice whose drum noise starts from `seed`. Seeding by the voice's
    /// place in its manager keeps renders reproducible.
    fn with_noise_seed(block_size: usize, sample_rate: f64, seed: u32) -> Self {
        Self {
            id: VoiceId::new(),
            state: VoiceState::Free,
            pitch: 60,
            velocity: 0.0,
            gate: 0.0,
            age: 0,
            release_time: 0,
            output: vec![0.0; block_size],
            osc_buffer: vec![0.0; block_size],
            waveform: Waveform::default(),
            oscillator: None,
            track_id: None,
            // Default ADSR: 10ms attack, 50ms decay, 0.7 sustain, 100ms release
            attack: (sample_rate * 0.01) as u64,
            decay: (sample_rate * 0.05) as u64,
            sustain: 0.7,
            release: (sample_rate * 0.1) as u64,
            pitch_env: None,
            drum: None,
            drum_state: DrumState::with_seed(seed),
            drum_pending: false,
            drum_offset: 0,
            pitch_bend_semitones: 0.0,
            release_start_level: 0.0,
            note_expression: NoteExpression::default(),
        }
    }

    /// Trigger the voice with a note.
    pub fn note_on(&mut self, pitch: u8, velocity: f64) {
        self.note_on_expressive(pitch, velocity, NoteExpression::default());
    }

    /// Trigger the voice with a note-local expression gesture.
    pub fn note_on_expressive(
        &mut self,
        pitch: u8,
        velocity: f64,
        expression: NoteExpression,
    ) {
        self.pitch = pitch;
        self.velocity = velocity;
        self.gate = 1.0;
        self.age = 0;
        self.release_time = 0;
        self.state = VoiceState::Playing;
        self.note_expression = expression;

        if self.drum.is_some() {
            // The hit starts in the next block, which knows the sample rate.
            self.drum_pending = true;
            self.oscillator = None;
            return;
        }

        // Create a fresh polyBLEP oscillator at the note's frequency
        let freq = 440.0
            * 2.0_f64.powf(
                (pitch as f64 - 69.0 + self.expression_pitch_offset(0, 44100.0) as f64)
                    / 12.0,
            );
        let mut osc = self.waveform.create_oscillator(freq);
        osc.reset();
        self.oscillator = Some(osc);
    }

    /// Release the voice.
    pub fn note_off(&mut self) {
        self.release_start_level = self.calculate_envelope(0);
        self.gate = 0.0;
        self.release_time = 0;
        self.state = VoiceState::Releasing;
    }

    /// Apply a signed semitone pitch bend to this voice immediately.
    pub fn pitch_bend(&mut self, semitones: f32) {
        self.pitch_bend_semitones = if semitones.is_finite() {
            semitones
        } else {
            0.0
        };
        if self.pitch_env.is_none() {
            let freq = self.frequency() * 2.0_f64.powf(self.pitch_bend_semitones as f64 / 12.0);
            if let Some(osc) = &mut self.oscillator {
                osc.set_param("freq", freq as f32);
            }
        }
    }

    /// Mark voice as finished.
    pub fn finish(&mut self) {
        self.state = VoiceState::Finished;
    }

    /// Free the voice for reuse.
    pub fn free(&mut self) {
        self.state = VoiceState::Free;
        self.pitch = 60;
        self.velocity = 0.0;
        self.gate = 0.0;
        self.age = 0;
        self.release_time = 0;
        self.output.fill(0.0);
        self.osc_buffer.fill(0.0);
        self.waveform = Waveform::default();
        self.oscillator = None;
        self.track_id = None;
        self.pitch_env = None;
        self.drum = None;
        self.drum_pending = false;
        self.pitch_bend_semitones = 0.0;
        self.release_start_level = 0.0;
        self.note_expression = NoteExpression::default();
        // Keep ADSR values (they're set per-voice at note_on)
    }

    /// Get the frequency in Hz for the current pitch.
    pub fn frequency(&self) -> f64 {
        440.0 * 2.0_f64.powf((self.pitch as f64 - 69.0) / 12.0)
    }

    /// Calculate ADSR envelope value for a given sample offset.
    fn calculate_envelope(&self, sample_offset: u64) -> f32 {
        let age = self.age + sample_offset;

        if self.gate > 0.5 {
            // ADS stages (gate is held)
            if age < self.attack {
                // Attack: 0 -> 1
                age as f32 / self.attack.max(1) as f32
            } else if age < self.attack + self.decay {
                // Decay: 1 -> sustain
                let decay_pos = (age - self.attack) as f32 / self.decay.max(1) as f32;
                1.0 - (1.0 - self.sustain) * decay_pos
            } else {
                // Sustain
                self.sustain
            }
        } else {
            // Release stage (gate is released)
            let release_pos = self.release_time + sample_offset;
            if release_pos < self.release {
                // Release from captured level (click-free mid-attack/decay release)
                self.release_start_level * (1.0 - release_pos as f32 / self.release.max(1) as f32)
            } else {
                0.0
            }
        }
    }

    #[inline]
    fn expression_progress(&self, sample_offset: u64) -> f32 {
        if self.note_expression.duration_samples == 0 {
            0.0
        } else {
            ((self.age + sample_offset) as f64 / self.note_expression.duration_samples as f64)
                .clamp(0.0, 1.0) as f32
        }
    }

    fn expression_pitch_offset(&self, sample_offset: u64, sample_rate: f64) -> f32 {
        let progress = self.expression_progress(sample_offset);
        let bend = self.note_expression.bend.as_ref().map(|v| v.at(progress)).unwrap_or(0.0);
        let vibrato = self.note_expression.vibrato.as_ref().map(|v| {
            let tempo = self.note_expression.tempo_bpm.max(1.0);
            let cycles = (self.age + sample_offset) as f32 * v.rate.hz(tempo)
                / sample_rate.max(1.0) as f32;
            v.depth.at(progress) * 0.01 * (cycles * std::f32::consts::TAU).sin()
        }).unwrap_or(0.0);
        self.pitch_bend_semitones + bend + vibrato
    }

    fn tremolo_gain(&self, sample_offset: u64, sample_rate: f64) -> f32 {
        let Some(tremolo) = self.note_expression.tremolo.as_ref() else {
            return 1.0;
        };
        let progress = self.expression_progress(sample_offset);
        let depth = tremolo.depth.at(progress).clamp(0.0, 1.0);
        let tempo = self.note_expression.tempo_bpm.max(1.0);
        let cycles = (self.age + sample_offset) as f32 * tremolo.rate.hz(tempo)
            / sample_rate.max(1.0) as f32;
        let lfo = 0.5 * (1.0 + (cycles * std::f32::consts::TAU).sin());
        (1.0 - depth) + depth * lfo
    }

    /// Process this voice and fill output buffer with audio samples.
    ///
    /// Uses polyBLEP oscillators from stdlib for alias-free waveform generation,
    /// then applies ADSR envelope, velocity, and headroom scaling.
    /// This standalone variant allocates a temporary buffer pool and is mainly
    /// intended for direct unit tests and one-off processing.
    pub fn process(&mut self, block_size: usize, sample_rate: f64) {
        let mut scratch_buffers = BufferPool::new(block_size, 2);
        self.process_with_buffers(block_size, sample_rate, &mut scratch_buffers);
    }

    /// Process this voice using a caller-provided scratch buffer pool.
    ///
    /// VoiceManager uses this path to avoid per-voice buffer-pool allocations.
    pub fn process_with_buffers(
        &mut self,
        block_size: usize,
        sample_rate: f64,
        buffers: &mut BufferPool,
    ) {
        self.output.resize(block_size, 0.0);
        self.osc_buffer.resize(block_size, 0.0);

        if self.state == VoiceState::Free || self.state == VoiceState::Finished {
            self.output.fill(0.0);
            return;
        }

        if let Some(model) = self.drum {
            let mut start = 0;
            if self.drum_pending {
                self.drum_pending = false;
                start = self.drum_offset.min(block_size);
                self.output[..start].fill(0.0);
                self.drum_state.trigger(model, self.velocity, sample_rate);
            }
            let expressive = self.pitch_bend_semitones != 0.0
                || self.note_expression.bend.is_some()
                || self.note_expression.vibrato.is_some()
                || self.note_expression.tremolo.is_some();
            if expressive {
                // Bend and vibrato move the drum's pitch every 16 samples, and
                // tremolo scales every sample. The note's age counts from the
                // start of the hit.
                const STEP: usize = 16;
                let mut i = start;
                while i < block_size {
                    let end = (i + STEP).min(block_size);
                    let offset = (i - start) as u64;
                    let semitones = self.expression_pitch_offset(offset, sample_rate);
                    self.drum_state.set_pitch_ratio(2.0_f64.powf(semitones as f64 / 12.0));
                    self.drum_state.render(&mut self.output[i..end]);
                    for j in i..end {
                        self.output[j] *= self.tremolo_gain((j - start) as u64, sample_rate);
                    }
                    i = end;
                }
            } else {
                self.drum_state.render(&mut self.output[start..block_size]);
            }
            self.age += (block_size - start) as u64;
            if !self.drum_state.is_active() {
                self.state = VoiceState::Finished;
            }
            return;
        }

        // Combine the drum pitch envelope, global pitch bend, and note-local
        // bend/vibrato at the audio block boundary.
        let expression_offset = self.expression_pitch_offset(0, sample_rate);
        let base_frequency = if let Some((start_hz, end_hz, decay_samples)) = self.pitch_env {
            // Exponential pitch sweep from start_hz to end_hz over decay_samples.
            // Clamp start_hz away from zero: start_hz == 0 produces NaN via
            // (end_hz / 0.0).powf(t), which poisons the oscillator frequency.
            let start = start_hz.max(0.001);
            let t = (self.age as f64 / decay_samples.max(1) as f64).min(1.0);
            start * (end_hz / start).powf(t)
        } else {
            self.frequency()
        };
        let freq = base_frequency * 2.0_f64.powf(expression_offset as f64 / 12.0);
        if let Some(osc) = &mut self.oscillator {
            osc.set_param("freq", freq as f32);
        }

        // Generate oscillator output using polyBLEP processor
        if let Some(osc) = &mut self.oscillator {
            // Use shared scratch buffers to avoid per-voice allocations.
            let ctx = ProcessContext {
                sample_rate,
                block_size,
                channels: 1,
                buffers,
                time_samples: 0,
                tempo: 120.0,
                time_sig: (4, 4),
                mod_sources: None,
            };
            osc.process(&ctx, &[], &mut self.osc_buffer);
        } else {
            self.osc_buffer.fill(0.0);
        }

        // Apply ADSR envelope, velocity, and headroom
        for i in 0..block_size {
            let env = self.calculate_envelope(i as u64)
                * self.tremolo_gain(i as u64, sample_rate);
            self.output[i] = self.osc_buffer[i] * env * self.velocity as f32 * 0.3;
        }

        // Update timing
        self.age += block_size as u64;
        if self.gate < 0.5 {
            self.release_time += block_size as u64;
            if self.release_time > self.release {
                self.state = VoiceState::Finished;
            }
        }
    }

    /// Fade out this voice's drum hit if it is in choke group `group`.
    fn choke_drum(&mut self, group: u8) {
        if self.drum.and_then(|d| d.choke_group()) == Some(group) {
            if self.drum_pending {
                self.drum_pending = false;
                self.state = VoiceState::Finished;
            } else {
                self.drum_state.choke();
            }
        }
    }

    /// Get the output buffer.
    pub fn output(&self) -> &[f32] {
        &self.output
    }

    /// Get mutable output buffer.
    pub fn output_mut(&mut self) -> &mut [f32] {
        &mut self.output
    }
}

/// Voice stealing strategy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StealStrategy {
    /// Steal the oldest voice.
    Oldest,
    /// Steal the quietest voice.
    Quietest,
    /// Steal the lowest priority voice.
    LowestPriority,
    /// Don't steal (drop new notes when full).
    None,
}

/// Manages a pool of voices for polyphonic playback.
pub struct VoiceManager {
    voices: Vec<Voice>,
    /// O(1) lookup from VoiceId to Vec index.
    ///
    /// Built once at construction time and never mutated — voices never move
    /// inside the Vec and their IDs never change, even when freed/stolen.
    voice_index: HashMap<VoiceId, usize>,
    _max_voices: usize,
    steal_strategy: StealStrategy,
    _block_size: usize,
    _sample_rate: f64,
    /// Temporary mix buffer.
    mix_buffer: Vec<f32>,
    /// Scratch buffers reused during voice oscillator processing.
    scratch_buffers: BufferPool,
    scratch_block_size: usize,
    /// Bend inherited by active voices and notes triggered after the bend.
    pitch_bend_semitones: f32,
}

impl VoiceManager {
    /// Create a new voice manager with default sample rate (44100 Hz).
    pub fn new(max_voices: usize) -> Self {
        Self::with_config(max_voices, 256, 44100.0)
    }

    /// Create a new voice manager with specific block size.
    pub fn with_block_size(max_voices: usize, block_size: usize) -> Self {
        Self::with_config(max_voices, block_size, 44100.0)
    }

    /// Create a new voice manager with full configuration.
    pub fn with_config(max_voices: usize, block_size: usize, sample_rate: f64) -> Self {
        let voices: Vec<Voice> = (0..max_voices)
            .map(|i| {
                let seed = (i as u32).wrapping_mul(0x9e37_79b9) ^ 0x2545_f491;
                Voice::with_noise_seed(block_size, sample_rate, seed)
            })
            .collect();

        // Build the static ID→index map once.  Voices never move or change ID,
        // so this map stays valid for the lifetime of the manager.
        let voice_index: HashMap<VoiceId, usize> = voices
            .iter()
            .enumerate()
            .map(|(i, v)| (v.id, i))
            .collect();

        Self {
            voices,
            voice_index,
            _max_voices: max_voices,
            steal_strategy: StealStrategy::Oldest,
            _block_size: block_size,
            _sample_rate: sample_rate,
            mix_buffer: vec![0.0; block_size],
            scratch_buffers: BufferPool::new(block_size, 8),
            scratch_block_size: block_size,
            pitch_bend_semitones: 0.0,
        }
    }

    fn ensure_scratch_buffers(&mut self, block_size: usize) {
        if self.scratch_block_size != block_size {
            self.scratch_buffers = BufferPool::new(block_size, 8);
            self.scratch_block_size = block_size;
        }
    }

    /// Allocate a voice, stealing if necessary.
    #[must_use = "the VoiceId must be passed to note_on(); discarding it wastes an allocated voice"]
    pub fn allocate(&mut self) -> VoiceId {
        // First, try to find a free voice
        if let Some(voice) = self.voices.iter_mut().find(|v| v.state == VoiceState::Free) {
            return voice.id;
        }

        // Try to find a finished voice
        if let Some(voice) = self.voices.iter_mut().find(|v| v.state == VoiceState::Finished) {
            voice.free();
            return voice.id;
        }

        // Need to steal a voice
        match self.steal_strategy {
            StealStrategy::None => {
                // Return first voice ID (will be ignored)
                self.voices[0].id
            }
            StealStrategy::Oldest => {
                // Find oldest voice (highest age)
                let idx = self
                    .voices
                    .iter()
                    .enumerate()
                    .max_by_key(|(_, v)| v.age)
                    .map(|(i, _)| i)
                    .unwrap_or(0);
                self.voices[idx].free();
                self.voices[idx].id
            }
            StealStrategy::Quietest => {
                // Find quietest voice (lowest velocity, prefer releasing).
                // Use total_cmp rather than partial_cmp().unwrap() so that
                // NaN velocities (should not occur, but defensive) don't panic.
                let idx = self
                    .voices
                    .iter()
                    .enumerate()
                    .min_by(|(_, a), (_, b)| {
                        let a_score = if a.state == VoiceState::Releasing {
                            a.velocity * 0.5
                        } else {
                            a.velocity
                        };
                        let b_score = if b.state == VoiceState::Releasing {
                            b.velocity * 0.5
                        } else {
                            b.velocity
                        };
                        a_score.total_cmp(&b_score)
                    })
                    .map(|(i, _)| i)
                    .unwrap_or(0);
                self.voices[idx].free();
                self.voices[idx].id
            }
            StealStrategy::LowestPriority => {
                // For now, same as oldest
                let idx = self
                    .voices
                    .iter()
                    .enumerate()
                    .max_by_key(|(_, v)| v.age)
                    .map(|(i, _)| i)
                    .unwrap_or(0);
                self.voices[idx].free();
                self.voices[idx].id
            }
        }
    }

    /// Trigger a note on a voice.
    pub fn note_on(&mut self, voice_id: VoiceId, pitch: u8, velocity: f64) {
        self.note_on_expressive(voice_id, pitch, velocity, NoteExpression::default());
    }

    /// Trigger a managed voice with a note-local expression gesture.
    pub fn note_on_expressive(
        &mut self,
        voice_id: VoiceId,
        pitch: u8,
        velocity: f64,
        expression: NoteExpression,
    ) {
        if let Some(&idx) = self.voice_index.get(&voice_id) {
            self.voices[idx].pitch_bend(self.pitch_bend_semitones);
            self.voices[idx].note_on_expressive(pitch, velocity, expression);
        }
    }

    /// Release a voice.
    pub fn note_off(&mut self, voice_id: VoiceId) {
        if let Some(&idx) = self.voice_index.get(&voice_id) {
            self.voices[idx].note_off();
        }
    }

    /// Apply a signed semitone bend to active voices and retain it for notes
    /// triggered afterwards.
    pub fn pitch_bend(&mut self, semitones: f32) {
        self.pitch_bend_semitones = if semitones.is_finite() {
            semitones
        } else {
            0.0
        };
        for voice in &mut self.voices {
            if voice.state == VoiceState::Playing || voice.state == VoiceState::Releasing {
                voice.pitch_bend(self.pitch_bend_semitones);
            }
        }
    }

    /// Fade out the sounding drum hits of `track_id` in choke group `group`.
    pub fn choke(&mut self, track_id: u32, group: u8) {
        for voice in &mut self.voices {
            let sounding = voice.state == VoiceState::Playing || voice.state == VoiceState::Releasing;
            if sounding && voice.track_id == Some(track_id) {
                voice.choke_drum(group);
            }
        }
    }

    /// Release all held voices, leaving existing release tails intact.
    pub fn stop_all(&mut self) {
        for voice in &mut self.voices {
            if voice.state == VoiceState::Playing {
                voice.note_off();
            }
        }
    }

    /// Get a voice by ID.
    pub fn get(&self, voice_id: VoiceId) -> Option<&Voice> {
        self.voice_index.get(&voice_id).map(|&i| &self.voices[i])
    }

    /// Get a mutable voice by ID.
    pub fn get_mut(&mut self, voice_id: VoiceId) -> Option<&mut Voice> {
        if let Some(&idx) = self.voice_index.get(&voice_id) {
            Some(&mut self.voices[idx])
        } else {
            None
        }
    }

    /// Process all active voices and mix to output.
    pub fn process(&mut self, block_size: usize, sample_rate: f64) -> &[f32] {
        self.ensure_scratch_buffers(block_size);

        // Ensure mix buffer is correct size
        self.mix_buffer.resize(block_size, 0.0);
        self.mix_buffer.fill(0.0);
        let scratch_buffers = &mut self.scratch_buffers;

        // Process each active voice
        for voice in &mut self.voices {
            match voice.state {
                VoiceState::Free | VoiceState::Finished => continue,
                VoiceState::Playing | VoiceState::Releasing => {
                    // Generate audio samples for this voice
                    voice.process_with_buffers(block_size, sample_rate, scratch_buffers);

                    // Mix voice output into buffer
                    for (sample, &voice_sample) in self.mix_buffer
                        .iter_mut()
                        .take(block_size)
                        .zip(voice.output.iter())
                    {
                        *sample += voice_sample;
                    }
                }
            }
        }

        &self.mix_buffer
    }

    /// Process voices for a specific track and mix into the provided buffer.
    pub fn process_track(&mut self, track_id: u32, block_size: usize, sample_rate: f64, out: &mut [f32]) {
        self.ensure_scratch_buffers(block_size);
        out.iter_mut().take(block_size).for_each(|s| *s = 0.0);
        let scratch_buffers = &mut self.scratch_buffers;

        for voice in &mut self.voices {
            match voice.state {
                VoiceState::Free | VoiceState::Finished => continue,
                VoiceState::Playing | VoiceState::Releasing => {
                    if voice.track_id != Some(track_id) {
                        continue;
                    }
                    voice.process_with_buffers(block_size, sample_rate, scratch_buffers);
                    for (sample, &voice_sample) in out
                        .iter_mut()
                        .take(block_size)
                        .zip(voice.output.iter())
                    {
                        *sample += voice_sample;
                    }
                }
            }
        }
    }

    /// Process voices that don't belong to any track (legacy path).
    pub fn process_untracked(&mut self, block_size: usize, sample_rate: f64) -> &[f32] {
        self.ensure_scratch_buffers(block_size);
        self.mix_buffer.resize(block_size, 0.0);
        self.mix_buffer.fill(0.0);
        let scratch_buffers = &mut self.scratch_buffers;

        for voice in &mut self.voices {
            match voice.state {
                VoiceState::Free | VoiceState::Finished => continue,
                VoiceState::Playing | VoiceState::Releasing => {
                    if voice.track_id.is_some() {
                        continue; // Skip tracked voices
                    }
                    voice.process_with_buffers(block_size, sample_rate, scratch_buffers);
                    for (sample, &voice_sample) in self.mix_buffer
                        .iter_mut()
                        .take(block_size)
                        .zip(voice.output.iter())
                    {
                        *sample += voice_sample;
                    }
                }
            }
        }

        &self.mix_buffer
    }

    /// Collect active tracked voice IDs for this block and report untracked activity.
    ///
    /// `active_tracks` is cleared and filled with unique, sorted track IDs that
    /// currently have Playing/Releasing voices.
    /// Returns `true` if any active voice has no assigned track.
    pub fn collect_active_tracks(&self, active_tracks: &mut Vec<u32>) -> bool {
        active_tracks.clear();
        let mut has_untracked = false;

        for voice in &self.voices {
            match voice.state {
                VoiceState::Playing | VoiceState::Releasing => {
                    if let Some(track_id) = voice.track_id {
                        active_tracks.push(track_id);
                    } else {
                        has_untracked = true;
                    }
                }
                VoiceState::Free | VoiceState::Finished => {}
            }
        }

        active_tracks.sort_unstable();
        active_tracks.dedup();
        has_untracked
    }

    /// Whether a track has any currently active voices.
    pub fn has_active_track(&self, track_id: u32) -> bool {
        self.voices.iter().any(|voice| {
            (voice.state == VoiceState::Playing || voice.state == VoiceState::Releasing)
                && voice.track_id == Some(track_id)
        })
    }

    /// Whether there are currently active voices not assigned to any track.
    pub fn has_active_untracked(&self) -> bool {
        self.voices.iter().any(|voice| {
            (voice.state == VoiceState::Playing || voice.state == VoiceState::Releasing)
                && voice.track_id.is_none()
        })
    }

    /// Get count of active voices.
    pub fn active_count(&self) -> usize {
        self.voices
            .iter()
            .filter(|v| v.state == VoiceState::Playing || v.state == VoiceState::Releasing)
            .count()
    }

    /// Get count of free voices.
    pub fn free_count(&self) -> usize {
        self.voices
            .iter()
            .filter(|v| v.state == VoiceState::Free || v.state == VoiceState::Finished)
            .count()
    }

    /// Set the voice stealing strategy.
    pub fn set_steal_strategy(&mut self, strategy: StealStrategy) {
        self.steal_strategy = strategy;
    }

    /// Iterator over active voices.
    pub fn active_voices(&self) -> impl Iterator<Item = &Voice> {
        self.voices
            .iter()
            .filter(|v| v.state == VoiceState::Playing || v.state == VoiceState::Releasing)
    }

    /// Mutable iterator over active voices.
    pub fn active_voices_mut(&mut self) -> impl Iterator<Item = &mut Voice> {
        self.voices
            .iter_mut()
            .filter(|v| v.state == VoiceState::Playing || v.state == VoiceState::Releasing)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_voice_id() {
        let id1 = VoiceId::new();
        let id2 = VoiceId::new();
        assert_ne!(id1, id2);
    }

    #[test]
    fn test_voice_frequency() {
        let mut voice = Voice::new(256, 44100.0);
        voice.pitch = 69; // A4
        assert!((voice.frequency() - 440.0).abs() < 0.001);

        voice.pitch = 60; // Middle C
        assert!((voice.frequency() - 261.626).abs() < 0.01);
    }

    #[test]
    fn test_voice_manager_allocate() {
        let mut manager = VoiceManager::new(4);
        assert_eq!(manager.free_count(), 4);

        let id1 = manager.allocate();
        manager.note_on(id1, 60, 0.8);
        assert_eq!(manager.active_count(), 1);
        assert_eq!(manager.free_count(), 3);
    }

    #[test]
    fn test_voice_manager_note_off() {
        let mut manager = VoiceManager::new(4);
        let id = manager.allocate();
        manager.note_on(id, 60, 0.8);

        manager.note_off(id);

        let voice = manager.get(id).unwrap();
        assert_eq!(voice.state, VoiceState::Releasing);
    }

    #[test]
    fn test_voice_stealing() {
        let mut manager = VoiceManager::with_block_size(2, 256);

        // Allocate all voices
        let id1 = manager.allocate();
        manager.note_on(id1, 60, 0.8);

        let id2 = manager.allocate();
        manager.note_on(id2, 64, 0.8);

        // Age the first voice
        manager.get_mut(id1).unwrap().age = 1000;

        // Next allocation should steal the oldest
        let id3 = manager.allocate();
        assert_eq!(id3, id1); // Stole the oldest voice
    }

    #[test]
    fn test_waveform_default_is_saw() {
        let voice = Voice::new(256, 44100.0);
        assert_eq!(voice.waveform, Waveform::Saw);
    }

    #[test]
    fn test_waveform_sine_produces_output() {
        let mut voice = Voice::new(256, 44100.0);
        voice.waveform = Waveform::Sine;
        voice.note_on(69, 0.8); // A4 = 440 Hz
        voice.process(256, 44100.0);

        // Check that output contains non-zero samples
        let has_nonzero = voice.output().iter().any(|&s| s != 0.0);
        assert!(has_nonzero, "Sine wave should produce non-zero output");

        // Sine wave should have samples in range [-1, 1] (before envelope/velocity scaling)
        let max_abs = voice.output().iter().map(|&s| s.abs()).fold(0.0f32, f32::max);
        assert!(max_abs <= 1.0, "Sine wave output should be normalized");
    }

    #[test]
    fn test_waveform_square_produces_output() {
        let mut voice = Voice::new(256, 44100.0);
        voice.waveform = Waveform::Square;
        voice.note_on(60, 0.8); // C4
        voice.process(256, 44100.0);

        let has_nonzero = voice.output().iter().any(|&s| s != 0.0);
        assert!(has_nonzero, "Square wave should produce non-zero output");
    }

    #[test]
    fn test_waveform_triangle_produces_output() {
        let mut voice = Voice::new(256, 44100.0);
        voice.waveform = Waveform::Triangle;
        voice.note_on(60, 0.8); // C4
        voice.process(256, 44100.0);

        let has_nonzero = voice.output().iter().any(|&s| s != 0.0);
        assert!(has_nonzero, "Triangle wave should produce non-zero output");
    }

    #[test]
    fn test_adsr_attack_phase() {
        let mut voice = Voice::new(256, 44100.0);
        // Set long attack (1 second = 44100 samples)
        voice.attack = 44100;
        voice.decay = 0;
        voice.sustain = 1.0;
        voice.release = 4410;

        voice.note_on(60, 1.0);
        voice.process(256, 44100.0);

        // During attack, samples should be quiet at the start and get louder
        let first_sample = voice.output()[0].abs();
        let last_sample = voice.output()[255].abs();

        // With long attack, later samples should be louder than earlier ones
        assert!(
            last_sample >= first_sample,
            "Attack phase should increase amplitude over time"
        );
    }

    #[test]
    fn test_adsr_sustain_level() {
        let mut voice = Voice::new(1024, 44100.0);
        // Short attack/decay, low sustain
        voice.attack = 10;
        voice.decay = 10;
        voice.sustain = 0.3;
        voice.release = 4410;

        voice.note_on(60, 1.0);
        // Process enough samples to pass attack+decay phase
        voice.process(1024, 44100.0);

        // After attack and decay, samples should be at sustain level (modulated by waveform)
        // Check that samples in the sustain phase are relatively consistent
        let mid_samples: Vec<f32> = voice.output()[500..600].to_vec();
        let avg = mid_samples.iter().map(|&s| s.abs()).sum::<f32>() / mid_samples.len() as f32;

        // Sustain level is 0.3, with velocity 1.0 and headroom 0.3, max would be ~0.09
        assert!(avg > 0.0, "Sustain phase should produce output");
        assert!(avg < 0.15, "Sustain phase should respect sustain level");
    }

    #[test]
    fn test_adsr_release_phase() {
        let mut voice = Voice::new(256, 44100.0);
        // Short ADSR
        voice.attack = 10;
        voice.decay = 10;
        voice.sustain = 0.8;
        voice.release = 200; // Short release

        voice.note_on(60, 1.0);
        voice.process(256, 44100.0); // Get into sustain

        // Now release the note
        voice.note_off();
        voice.process(256, 44100.0);

        // Check that later samples in release are quieter
        let early_release = voice.output()[10..20].iter().map(|&s| s.abs()).sum::<f32>() / 10.0;
        let late_release = voice.output()[200..210].iter().map(|&s| s.abs()).sum::<f32>() / 10.0;

        assert!(
            late_release < early_release,
            "Release phase should decrease amplitude: early={} late={}",
            early_release,
            late_release
        );
    }

    #[test]
    fn test_voice_finished_after_release() {
        let mut voice = Voice::new(256, 44100.0);
        voice.attack = 10;
        voice.decay = 10;
        voice.sustain = 0.8;
        voice.release = 100; // Very short release

        voice.note_on(60, 1.0);
        voice.process(256, 44100.0);

        voice.note_off();
        // Process enough blocks to complete release
        voice.process(256, 44100.0);

        assert_eq!(
            voice.state,
            VoiceState::Finished,
            "Voice should be finished after release completes"
        );
    }

    #[test]
    fn test_track_activity_queries() {
        let mut manager = VoiceManager::new(4);
        let id = manager.allocate();

        if let Some(voice) = manager.get_mut(id) {
            voice.track_id = Some(77);
        }
        manager.note_on(id, 60, 0.8);

        assert!(manager.has_active_track(77));
        assert!(!manager.has_active_untracked());
        assert!(!manager.has_active_track(1234));
    }

    #[test]
    fn test_collect_active_tracks_reports_unique_sorted_ids() {
        let mut manager = VoiceManager::new(6);

        let a = manager.allocate();
        manager.note_on(a, 60, 0.8);
        manager.get_mut(a).unwrap().track_id = Some(42);

        let b = manager.allocate();
        manager.note_on(b, 64, 0.8);
        manager.get_mut(b).unwrap().track_id = Some(7);

        let c = manager.allocate();
        manager.note_on(c, 67, 0.8);
        manager.get_mut(c).unwrap().track_id = Some(42); // duplicate track

        let d = manager.allocate();
        manager.note_on(d, 69, 0.8);
        manager.get_mut(d).unwrap().track_id = None; // untracked

        let mut tracks = Vec::new();
        let has_untracked = manager.collect_active_tracks(&mut tracks);
        assert!(has_untracked);
        assert_eq!(tracks, vec![7, 42]);
    }
}

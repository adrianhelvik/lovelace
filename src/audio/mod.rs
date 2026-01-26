//! Audio engine for Lovelace.
//!
//! Provides signal graph processing, scheduling, and voice management.

pub mod buffer;
pub mod ducker;
pub mod graph;
pub mod modulation;
pub mod sample;
pub mod scheduler;
pub mod voice;

pub use buffer::BufferPool;
pub use ducker::Ducker;
pub use graph::{SignalGraph, SignalNode, NodeId, Processor, ProcessContext};
pub use modulation::{Lfo, LfoShape, ModulatedProcessor, ModParam, ModulationRegistry};
pub use sample::{SampleData, SampleError, SharedSampleData};
pub use scheduler::{Scheduler, MusicalEvent, ScheduledEvent};
pub use voice::{VoiceManager, Voice, VoiceId, Waveform};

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
    /// Active effect node IDs (applied to voice output in order).
    active_effects: Vec<graph::NodeId>,
    /// Temporary buffer for effect processing.
    effect_buffer: Vec<f32>,
    /// Scheduled one-shot events (value, start_beat).
    pub scheduled_oneshots: Vec<(crate::vm::Value, f64)>,
}

impl AudioEngine {
    pub fn new(config: AudioConfig) -> Self {
        let buffers = BufferPool::new(config.block_size, 32);
        let block_size = config.block_size;

        Self {
            graph: SignalGraph::new(config.sample_rate, config.block_size),
            scheduler: Scheduler::new(config.sample_rate),
            voices: VoiceManager::new(config.max_voices),
            buffers,
            time_samples: 0,
            tempo: 120.0,
            time_sig: (4, 4),
            config,
            active_effects: Vec::new(),
            effect_buffer: vec![0.0; block_size],
            scheduled_oneshots: Vec::new(),
        }
    }

    /// Process one block of audio.
    pub fn process(&mut self, output: &mut [f32]) {
        let block_size = self.config.block_size;

        // Process scheduled events for this block
        let events = self.scheduler.events_in_range(
            self.time_samples,
            self.time_samples + block_size as u64,
        );

        for event in events {
            self.handle_event(event);
        }

        // Process signal graph
        let graph_output: Vec<f32> = {
            let mut ctx = ProcessContext {
                sample_rate: self.config.sample_rate,
                block_size,
                buffers: &mut self.buffers,
                time_samples: self.time_samples,
                tempo: self.tempo,
                time_sig: self.time_sig,
                mod_sources: None,
            };
            self.graph.process(&mut ctx)
                .map(|s| s.to_vec())
                .unwrap_or_default()
        };

        // Mix voices
        let voice_output = self.voices.process(block_size, self.config.sample_rate);

        // Copy voice output to a mutable buffer for effect processing
        let mut processed_voices: Vec<f32> = voice_output.to_vec();

        // Apply active effects to voice output
        self.apply_effects(&mut processed_voices);

        // Copy to output (interleaved stereo)
        let channels = self.config.channels;
        for i in 0..block_size {
            for ch in 0..channels {
                let idx = i * channels + ch;
                if idx < output.len() {
                    // Mix graph output and processed voice output
                    let graph_sample = graph_output.get(i).copied().unwrap_or(0.0);
                    let voice_sample = processed_voices.get(i).copied().unwrap_or(0.0);
                    output[idx] = graph_sample + voice_sample;
                }
            }
        }

        self.time_samples += block_size as u64;
    }

    fn handle_event(&mut self, event: ScheduledEvent) {
        match event.event {
            MusicalEvent::NoteOn { pitch, velocity, voice, waveform, adsr } => {
                // Set voice waveform and ADSR before triggering note
                if let Some(v) = self.voices.get_mut(voice) {
                    v.waveform = waveform;
                    // Apply custom ADSR if provided
                    if let Some((attack, decay, sustain, release)) = adsr {
                        let sr = self.config.sample_rate;
                        v.attack = (attack * sr) as u64;
                        v.decay = (decay * sr) as u64;
                        v.sustain = sustain;
                        v.release = (release * sr) as u64;
                    }
                }
                self.voices.note_on(voice, pitch, velocity);
            }
            MusicalEvent::NoteOff { voice } => {
                self.voices.note_off(voice);
            }
            MusicalEvent::ContextChange { name: _, value: _ } => {
                // Update context
            }
            MusicalEvent::SectionStart { id: _ } => {
                // Handle section start
            }
        }
    }

    /// Schedule a note with default waveform.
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
        )
    }

    /// Schedule a note with specific waveform.
    pub fn schedule_note_with_waveform(
        &mut self,
        pitch: u8,
        velocity: f64,
        start_time: u64,
        duration_samples: u64,
        waveform: Waveform,
        adsr: Option<(f64, f64, f32, f64)>,
    ) -> VoiceId {
        let voice_id = self.voices.allocate();

        self.scheduler.schedule(ScheduledEvent {
            time_samples: start_time,
            event: MusicalEvent::NoteOn {
                pitch,
                velocity,
                voice: voice_id,
                waveform,
                adsr,
            },
        });

        self.scheduler.schedule(ScheduledEvent {
            time_samples: start_time + duration_samples,
            event: MusicalEvent::NoteOff { voice: voice_id },
        });

        voice_id
    }

    /// Schedule a one-shot event (sample trigger, etc.) at a specific beat.
    pub fn schedule_oneshot(&mut self, value: crate::vm::Value, beat: f64) {
        self.scheduled_oneshots.push((value, beat));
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

    /// Apply active effects to a buffer in-place.
    fn apply_effects(&mut self, buffer: &mut [f32]) {
        if self.active_effects.is_empty() {
            return;
        }

        let block_size = buffer.len();
        self.effect_buffer.resize(block_size, 0.0);

        // Create a process context
        let ctx = ProcessContext {
            sample_rate: self.config.sample_rate,
            block_size,
            buffers: &mut self.buffers,
            time_samples: self.time_samples,
            tempo: self.tempo,
            time_sig: self.time_sig,
            mod_sources: None,
        };

        // Apply each effect in order
        for &node_id in &self.active_effects.clone() {
            if let Some(node) = self.graph.get_node_mut(node_id) {
                // Copy buffer to effect input
                self.effect_buffer.copy_from_slice(buffer);

                // Process through effect
                let inputs: &[&[f32]] = &[&self.effect_buffer];
                node.processor.process(&ctx, inputs, buffer);
            }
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
    fn test_beats_to_samples() {
        let engine = AudioEngine::new(AudioConfig::default());
        // At 120 BPM, 1 beat = 0.5 seconds = 22050 samples at 44100 Hz
        assert_eq!(engine.beats_to_samples(1.0), 22050);
    }
}

//! Audio engine for Lovelace.
//!
//! Provides signal graph processing, scheduling, and voice management.

pub mod buffer;
pub mod graph;
pub mod scheduler;
pub mod voice;

pub use buffer::BufferPool;
pub use graph::{SignalGraph, SignalNode, NodeId, Processor, ProcessContext};
pub use scheduler::{Scheduler, MusicalEvent, ScheduledEvent};
pub use voice::{VoiceManager, Voice, VoiceId};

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
}

impl AudioEngine {
    pub fn new(config: AudioConfig) -> Self {
        let buffers = BufferPool::new(config.block_size, 32);

        Self {
            graph: SignalGraph::new(config.sample_rate, config.block_size),
            scheduler: Scheduler::new(config.sample_rate),
            voices: VoiceManager::new(config.max_voices),
            buffers,
            time_samples: 0,
            tempo: 120.0,
            time_sig: (4, 4),
            config,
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
            };
            self.graph.process(&mut ctx)
                .map(|s| s.to_vec())
                .unwrap_or_default()
        };

        // Mix voices
        let voice_output = self.voices.process(block_size, self.config.sample_rate);

        // Copy to output (interleaved stereo)
        let channels = self.config.channels;
        for i in 0..block_size {
            for ch in 0..channels {
                let idx = i * channels + ch;
                if idx < output.len() {
                    // Mix graph output and voice output
                    let graph_sample = graph_output.get(i).copied().unwrap_or(0.0);
                    let voice_sample = voice_output.get(i).copied().unwrap_or(0.0);
                    output[idx] = graph_sample + voice_sample;
                }
            }
        }

        self.time_samples += block_size as u64;
    }

    fn handle_event(&mut self, event: ScheduledEvent) {
        match event.event {
            MusicalEvent::NoteOn { pitch, velocity, voice } => {
                self.voices.note_on(voice, pitch, velocity);
            }
            MusicalEvent::NoteOff { voice } => {
                self.voices.note_off(voice);
            }
            MusicalEvent::ContextChange { name, value } => {
                // Update context
            }
            MusicalEvent::SectionStart { id } => {
                // Handle section start
            }
        }
    }

    /// Schedule a note.
    pub fn schedule_note(
        &mut self,
        pitch: u8,
        velocity: f64,
        start_time: u64,
        duration_samples: u64,
    ) -> VoiceId {
        let voice_id = self.voices.allocate();

        self.scheduler.schedule(ScheduledEvent {
            time_samples: start_time,
            event: MusicalEvent::NoteOn {
                pitch,
                velocity,
                voice: voice_id,
            },
        });

        self.scheduler.schedule(ScheduledEvent {
            time_samples: start_time + duration_samples,
            event: MusicalEvent::NoteOff { voice: voice_id },
        });

        voice_id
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

//! Voice management for polyphonic audio.
//!
//! Handles voice allocation, stealing, and lifecycle management.

/// Unique identifier for a voice.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct VoiceId(pub u32);

static VOICE_ID_COUNTER: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

impl VoiceId {
    pub fn new() -> Self {
        Self(VOICE_ID_COUNTER.fetch_add(1, std::sync::atomic::Ordering::SeqCst))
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
    /// Oscillator phase (0.0-1.0).
    phase: f64,
    /// Output buffer for this voice.
    output: Vec<f32>,
}

impl Voice {
    fn new(block_size: usize) -> Self {
        Self {
            id: VoiceId::new(),
            state: VoiceState::Free,
            pitch: 60,
            velocity: 0.0,
            gate: 0.0,
            age: 0,
            release_time: 0,
            phase: 0.0,
            output: vec![0.0; block_size],
        }
    }

    /// Trigger the voice with a note.
    pub fn note_on(&mut self, pitch: u8, velocity: f64) {
        self.pitch = pitch;
        self.velocity = velocity;
        self.gate = 1.0;
        self.age = 0;
        self.release_time = 0;
        self.state = VoiceState::Playing;
    }

    /// Release the voice.
    pub fn note_off(&mut self) {
        self.gate = 0.0;
        self.release_time = 0;
        self.state = VoiceState::Releasing;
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
        self.phase = 0.0;
        self.output.fill(0.0);
    }

    /// Get the frequency in Hz for the current pitch.
    pub fn frequency(&self) -> f64 {
        440.0 * 2.0_f64.powf((self.pitch as f64 - 69.0) / 12.0)
    }

    /// Process this voice and fill output buffer with audio samples.
    pub fn process(&mut self, block_size: usize, sample_rate: f64) {
        self.output.resize(block_size, 0.0);

        if self.state == VoiceState::Free || self.state == VoiceState::Finished {
            self.output.fill(0.0);
            return;
        }

        let freq = self.frequency();
        let phase_inc = freq / sample_rate;

        // Attack time in samples (10ms)
        let attack_samples = (sample_rate * 0.01) as u64;
        // Release time in samples (100ms)
        let release_samples = (sample_rate * 0.1) as u64;

        for i in 0..block_size {
            // Simple saw wave: phase goes 0->1, output goes -1->1
            let sample = (self.phase * 2.0 - 1.0) as f32;

            // Calculate envelope
            let env = if self.gate > 0.5 {
                // Attack phase
                let age_at_sample = self.age + i as u64;
                if age_at_sample < attack_samples {
                    age_at_sample as f32 / attack_samples as f32
                } else {
                    1.0
                }
            } else {
                // Release phase
                let release_at_sample = self.release_time + i as u64;
                if release_at_sample < release_samples {
                    1.0 - (release_at_sample as f32 / release_samples as f32)
                } else {
                    0.0
                }
            };

            self.output[i] = sample * env * self.velocity as f32 * 0.3; // 0.3 for headroom

            self.phase += phase_inc;
            if self.phase >= 1.0 {
                self.phase -= 1.0;
            }
        }

        // Update timing
        self.age += block_size as u64;
        if self.gate < 0.5 {
            self.release_time += block_size as u64;
            if self.release_time > release_samples {
                self.state = VoiceState::Finished;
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
    max_voices: usize,
    steal_strategy: StealStrategy,
    block_size: usize,
    /// Temporary mix buffer.
    mix_buffer: Vec<f32>,
}

impl VoiceManager {
    /// Create a new voice manager.
    pub fn new(max_voices: usize) -> Self {
        Self::with_block_size(max_voices, 256)
    }

    /// Create a new voice manager with specific block size.
    pub fn with_block_size(max_voices: usize, block_size: usize) -> Self {
        let voices = (0..max_voices).map(|_| Voice::new(block_size)).collect();

        Self {
            voices,
            max_voices,
            steal_strategy: StealStrategy::Oldest,
            block_size,
            mix_buffer: vec![0.0; block_size],
        }
    }

    /// Allocate a voice, stealing if necessary.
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
                // Find quietest voice (lowest velocity, prefer releasing)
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
                        a_score.partial_cmp(&b_score).unwrap()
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
        if let Some(voice) = self.voices.iter_mut().find(|v| v.id == voice_id) {
            voice.note_on(pitch, velocity);
        }
    }

    /// Release a voice.
    pub fn note_off(&mut self, voice_id: VoiceId) {
        if let Some(voice) = self.voices.iter_mut().find(|v| v.id == voice_id) {
            voice.note_off();
        }
    }

    /// Get a voice by ID.
    pub fn get(&self, voice_id: VoiceId) -> Option<&Voice> {
        self.voices.iter().find(|v| v.id == voice_id)
    }

    /// Get a mutable voice by ID.
    pub fn get_mut(&mut self, voice_id: VoiceId) -> Option<&mut Voice> {
        self.voices.iter_mut().find(|v| v.id == voice_id)
    }

    /// Process all active voices and mix to output.
    pub fn process(&mut self, block_size: usize, sample_rate: f64) -> &[f32] {
        // Ensure mix buffer is correct size
        self.mix_buffer.resize(block_size, 0.0);
        self.mix_buffer.fill(0.0);

        // Process each active voice
        for voice in &mut self.voices {
            match voice.state {
                VoiceState::Free | VoiceState::Finished => continue,
                VoiceState::Playing | VoiceState::Releasing => {
                    // Generate audio samples for this voice
                    voice.process(block_size, sample_rate);

                    // Mix voice output into buffer
                    for (i, sample) in self.mix_buffer.iter_mut().enumerate().take(block_size) {
                        if i < voice.output.len() {
                            *sample += voice.output[i];
                        }
                    }
                }
            }
        }

        &self.mix_buffer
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

    /// Mark voices that have finished releasing.
    pub fn collect_finished(&mut self, release_samples: u64) {
        for voice in &mut self.voices {
            if voice.state == VoiceState::Releasing && voice.release_time > release_samples {
                voice.finish();
            }
        }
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
        let mut voice = Voice::new(256);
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
}

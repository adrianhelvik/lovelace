//! Sample playback processor.
//!
//! Plays back audio samples loaded from files.

use crate::audio::graph::{Processor, ProcessContext, ProcessingRate};
use crate::audio::sample::SharedSampleData;

/// Sample playback processor.
pub struct Sampler {
    /// The sample data to play.
    sample: SharedSampleData,
    /// Current playback position in samples.
    play_head: f64,
    /// Whether the sample is currently playing.
    is_playing: bool,
    /// Playback gain (0.0 to 1.0+).
    gain: f64,
    /// Playback rate (1.0 = normal speed).
    rate: f64,
    /// Whether to loop the sample.
    looping: bool,
    /// Sample rate for resampling.
    target_sample_rate: f64,
    /// Frequency (Hz) at which the sample plays back unaltered (rate 1.0).
    /// When a voice sets `"freq"` per note, the playback rate becomes
    /// `freq / root_freq`, so the sample is re-pitched relative to this root —
    /// letting an imported clip be played melodically across the keyboard.
    /// Defaults to C4 (MIDI 60), the note the DAW pre-fills as a sample's
    /// trigger, so a clip triggered at C4 sounds at its recorded pitch.
    root_freq: f64,
}

/// C4 (MIDI 60) in Hz: `440 * 2^((60 - 69) / 12)`.
const ROOT_C4_HZ: f64 = 261.625_565_300_598_6;

impl Sampler {
    /// Create a new sampler with the given sample data.
    pub fn new(sample: SharedSampleData) -> Self {
        Self {
            sample,
            play_head: 0.0,
            is_playing: false,
            gain: 1.0,
            rate: 1.0,
            looping: false,
            target_sample_rate: 44100.0,
            root_freq: ROOT_C4_HZ,
        }
    }

    /// Create a sampler that starts playing immediately.
    pub fn new_triggered(sample: SharedSampleData) -> Self {
        let mut sampler = Self::new(sample);
        sampler.trigger();
        sampler
    }

    /// Trigger sample playback from the beginning.
    pub fn trigger(&mut self) {
        self.play_head = 0.0;
        self.is_playing = true;
    }

    /// Stop sample playback.
    pub fn stop(&mut self) {
        self.is_playing = false;
    }

    /// Set the playback gain.
    pub fn set_gain(&mut self, gain: f64) {
        self.gain = gain;
    }

    /// Set the playback rate.
    pub fn set_rate(&mut self, rate: f64) {
        self.rate = rate;
    }

    /// Enable or disable looping.
    pub fn set_looping(&mut self, looping: bool) {
        self.looping = looping;
    }
}

impl Processor for Sampler {
    fn process(&mut self, ctx: &ProcessContext, _inputs: &[&[f32]], output: &mut [f32]) {
        self.target_sample_rate = ctx.sample_rate;

        if !self.is_playing || self.sample.buffer.is_empty() {
            output.fill(0.0);
            return;
        }

        // Calculate playback increment based on sample rate ratio and playback rate
        let rate_ratio = self.sample.sample_rate as f64 / ctx.sample_rate;
        let increment = rate_ratio * self.rate;
        let channels = ctx.channels.max(1);
        let frames = output.len() / channels;

        for frame_idx in 0..frames {
            let base = frame_idx * channels;
            if self.play_head >= self.sample.length_samples as f64 {
                if self.looping {
                    self.play_head = 0.0;
                } else {
                    self.is_playing = false;
                }
            }
            let wet = if !self.is_playing {
                0.0_f32
            } else {
                let value = self.sample.get_sample_mono(self.play_head);
                let w = (value as f64 * self.gain) as f32;
                self.play_head += increment;
                w
            };
            for ch in 0..channels {
                output[base + ch] = wet;
            }
        }
    }

    fn set_param(&mut self, name: &str, value: f32) {
        match name {
            "trigger" => {
                if value > 0.5 {
                    self.trigger();
                }
            }
            "gain" | "volume" => self.gain = value as f64,
            "rate" | "speed" => self.rate = value as f64,
            // Per-note pitch: a voice sets the note frequency; re-pitch the
            // sample relative to its root so it plays melodically.
            "freq" => {
                if value > 0.0 {
                    self.rate = value as f64 / self.root_freq;
                }
            }
            "loop" | "looping" => self.looping = value > 0.5,
            "stop" => {
                if value > 0.5 {
                    self.stop();
                }
            }
            _ => {}
        }
    }

    fn reset(&mut self) {
        self.play_head = 0.0;
        self.is_playing = false;
    }

    fn rate(&self) -> ProcessingRate {
        ProcessingRate::Audio
    }

    fn debug_name(&self) -> &'static str {
        "Sampler"
    }

    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        Some(Box::new(Sampler::new(self.sample.clone())))
    }
}

/// One-shot sample trigger processor.
/// Unlike Sampler, this automatically starts playing when created
/// and stops when the sample ends.
pub struct OneShotSampler {
    sampler: Sampler,
}

impl OneShotSampler {
    pub fn new(sample: SharedSampleData) -> Self {
        Self {
            sampler: Sampler::new_triggered(sample),
        }
    }
}

impl Processor for OneShotSampler {
    fn process(&mut self, ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
        self.sampler.process(ctx, inputs, output);
    }

    fn set_param(&mut self, name: &str, value: f32) {
        self.sampler.set_param(name, value);
    }

    fn reset(&mut self) {
        self.sampler.reset();
        self.sampler.trigger(); // Re-trigger on reset
    }

    fn rate(&self) -> ProcessingRate {
        ProcessingRate::Audio
    }

    fn debug_name(&self) -> &'static str {
        "OneShotSampler"
    }

    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        Some(Box::new(OneShotSampler::new(self.sampler.sample.clone())))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::sample::SampleData;
    use crate::audio::BufferPool;
    use std::sync::Arc;

    fn make_ctx(sample_rate: f64, block_size: usize) -> (ProcessContext<'static>, BufferPool) {
        let buffers = Box::leak(Box::new(BufferPool::new(block_size, 4)));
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
        (ctx, BufferPool::new(block_size, 4))
    }

    #[test]
    fn test_sampler_silent_when_not_triggered() {
        let sample = Arc::new(SampleData {
            buffer: vec![1.0; 100],
            channels: 1,
            sample_rate: 44100,
            length_samples: 100,
        });

        let (ctx, _) = make_ctx(44100.0, 64);
        let mut sampler = Sampler::new(sample);
        let mut output = vec![0.0f32; 64];

        sampler.process(&ctx, &[], &mut output);

        // Should be silent because not triggered
        for sample in &output {
            assert_eq!(*sample, 0.0);
        }
    }

    #[test]
    fn test_sampler_plays_when_triggered() {
        let sample = Arc::new(SampleData {
            buffer: vec![0.5; 100],
            channels: 1,
            sample_rate: 44100,
            length_samples: 100,
        });

        let (ctx, _) = make_ctx(44100.0, 64);
        let mut sampler = Sampler::new(sample);
        sampler.trigger();

        let mut output = vec![0.0f32; 64];
        sampler.process(&ctx, &[], &mut output);

        // Should have output
        assert!(output[0] != 0.0);
    }

    #[test]
    fn test_sampler_gain() {
        let sample = Arc::new(SampleData {
            buffer: vec![1.0; 100],
            channels: 1,
            sample_rate: 44100,
            length_samples: 100,
        });

        let (ctx, _) = make_ctx(44100.0, 64);
        let mut sampler = Sampler::new(sample);
        sampler.trigger();
        sampler.set_gain(0.5);

        let mut output = vec![0.0f32; 64];
        sampler.process(&ctx, &[], &mut output);

        // Should be half amplitude
        assert!((output[0] - 0.5).abs() < 0.01);
    }

    #[test]
    fn test_one_shot_sampler() {
        let sample = Arc::new(SampleData {
            buffer: vec![0.8; 100],
            channels: 1,
            sample_rate: 44100,
            length_samples: 100,
        });

        let (ctx, _) = make_ctx(44100.0, 64);
        let mut sampler = OneShotSampler::new(sample);
        let mut output = vec![0.0f32; 64];

        sampler.process(&ctx, &[], &mut output);

        // Should be playing immediately
        assert!(output[0] != 0.0);
    }
}

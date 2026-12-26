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

    /// Whether the sample is playing.
    pub fn is_playing(&self) -> bool {
        self.is_playing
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

    /// Render a block into separate left/right buffers, preserving the sample's
    /// own stereo image. For a mono sample both channels receive identical
    /// values (bit-for-bit what the old mono path produced), because
    /// `SampleData::get_sample` clamps an out-of-range channel index back to
    /// channel 0. The play head advances exactly once per frame regardless of
    /// channel count, so L and R stay phase-locked.
    ///
    /// This is the linear one-shot *clip* path: an imported take carries its own
    /// L/R content and should reach the stereo bus intact, rather than being
    /// summed to mono and re-centred. No pan law is applied here — we pass the
    /// recorded channels straight through; any panning is the (equal-power) job
    /// of the track/bus stages, matching how the rest of the engine treats
    /// already-stereo material.
    pub fn render_stereo(&mut self, sample_rate: f64, left: &mut [f32], right: &mut [f32]) {
        self.target_sample_rate = sample_rate;
        let n = left.len().min(right.len());

        if !self.is_playing || self.sample.buffer.is_empty() {
            left[..n].fill(0.0);
            right[..n].fill(0.0);
            return;
        }

        let rate_ratio = self.sample.sample_rate as f64 / sample_rate;
        let increment = rate_ratio * self.rate;
        let len_f = self.sample.length_samples as f64;
        let gain = self.gain as f32;

        if self.sample.channels == 1 && !self.looping {
            let buf = &self.sample.buffer;
            let max_idx = self.sample.length_samples.saturating_sub(1);
            let mut head = self.play_head;
            for i in 0..n {
                if head >= len_f {
                    self.is_playing = false;
                    left[i..n].fill(0.0);
                    right[i..n].fill(0.0);
                    self.play_head = head;
                    return;
                }
                let idx = head as usize;
                let frac = (head - idx as f64) as f32;
                let s = if idx < max_idx {
                    let s0 = buf[idx];
                    s0 + (buf[idx + 1] - s0) * frac
                } else {
                    buf[max_idx]
                };
                let val = s * gain;
                left[i] = val;
                right[i] = val;
                head += increment;
            }
            self.play_head = head;
            return;
        }

        for i in 0..n {
            if self.play_head >= len_f {
                if self.looping {
                    self.play_head = 0.0;
                } else {
                    self.is_playing = false;
                }
            }
            if !self.is_playing {
                left[i] = 0.0;
                right[i] = 0.0;
            } else {
                let l = self.sample.get_sample(self.play_head, 0);
                let r = self.sample.get_sample(self.play_head, 1);
                left[i] = (l as f64 * self.gain) as f32;
                right[i] = (r as f64 * self.gain) as f32;
                self.play_head += increment;
            }
        }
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
            if !self.is_playing {
                output[base..base + channels].fill(0.0);
                continue;
            }
            if channels >= 2 && self.sample.channels >= 2 {
                // A stereo context gets the file's own left and right.
                let left = self.sample.get_sample(self.play_head, 0);
                let right = self.sample.get_sample(self.play_head, 1);
                output[base] = (left as f64 * self.gain) as f32;
                output[base + 1] = (right as f64 * self.gain) as f32;
                let mid = 0.5 * (output[base] + output[base + 1]);
                output[base + 2..base + channels].fill(mid);
            } else {
                let value = self.sample.get_sample_mono(self.play_head);
                output[base..base + channels].fill((value as f64 * self.gain) as f32);
            }
            self.play_head += increment;
        }
    }

    fn takes_input(&self) -> bool {
        false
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
            "stop" if value > 0.5 => self.stop(),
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

    fn takes_input(&self) -> bool {
        false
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

    /// A stereo file plays in stereo: a synth voice built on it keeps the
    /// file's own left and right.
    fn is_stereo_source(&self) -> bool {
        self.sampler.sample.channels >= 2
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
            tempo_map: &[],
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
    fn render_stereo_keeps_hard_panned_channels_separate() {
        // Hard-panned stereo: left = +0.7 constant, right = 0 (interleaved).
        let frames = 128;
        let mut buffer = Vec::with_capacity(frames * 2);
        for _ in 0..frames {
            buffer.push(0.7);
            buffer.push(0.0);
        }
        let sample = Arc::new(SampleData {
            buffer,
            channels: 2,
            sample_rate: 44100,
            length_samples: frames,
        });

        let mut sampler = Sampler::new(sample);
        sampler.trigger();
        let mut left = vec![0.0f32; 64];
        let mut right = vec![0.0f32; 64];
        sampler.render_stereo(44100.0, &mut left, &mut right);

        // The L/R separation of the source must survive playback.
        assert!(left.iter().all(|&v| (v - 0.7).abs() < 1e-6), "left should carry +0.7");
        assert!(right.iter().all(|&v| v.abs() < 1e-6), "right should be silent");
    }

    #[test]
    fn render_stereo_duplicates_mono_to_both_channels() {
        // A mono clip must land identically on L and R (unchanged behaviour).
        let sample = Arc::new(SampleData {
            buffer: vec![0.4; 100],
            channels: 1,
            sample_rate: 44100,
            length_samples: 100,
        });
        let mut sampler = Sampler::new(sample);
        sampler.trigger();
        let mut left = vec![0.0f32; 64];
        let mut right = vec![0.0f32; 64];
        sampler.render_stereo(44100.0, &mut left, &mut right);

        for i in 0..64 {
            assert!((left[i] - 0.4).abs() < 1e-6);
            assert_eq!(left[i], right[i], "mono must duplicate to both channels");
        }
    }

    #[test]
    fn render_stereo_matches_mono_process_for_mono_source() {
        // render_stereo's left channel must equal the old mono `process` output
        // for a mono source, proving mono playback is bit-for-bit unchanged.
        let sample = Arc::new(SampleData {
            buffer: (0..200).map(|i| (i as f32 / 200.0) - 0.5).collect(),
            channels: 1,
            sample_rate: 32000, // exercise resampling (sr != ctx sr)
            length_samples: 200,
        });

        let (ctx, _) = make_ctx(44100.0, 64);
        let mut mono_sampler = Sampler::new(sample.clone());
        mono_sampler.trigger();
        let mut mono_out = vec![0.0f32; 64];
        mono_sampler.process(&ctx, &[], &mut mono_out);

        let mut stereo_sampler = Sampler::new(sample);
        stereo_sampler.trigger();
        let mut left = vec![0.0f32; 64];
        let mut right = vec![0.0f32; 64];
        stereo_sampler.render_stereo(44100.0, &mut left, &mut right);

        for i in 0..64 {
            assert_eq!(left[i], mono_out[i], "left must match legacy mono at {i}");
            assert_eq!(right[i], mono_out[i], "right must match legacy mono at {i}");
        }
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

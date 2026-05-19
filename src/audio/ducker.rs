//! Sidechain ducking processor for Lovelace.
//!
//! Implements gain ducking triggered by a sidechain input,
//! commonly used for "pumping" bass effects in electronic music.

use super::graph::{Processor, ProcessContext, ProcessingRate};

/// Sidechain ducker processor.
///
/// Reduces the gain of the target signal when the trigger signal exceeds a threshold.
/// Used for pumping bass effects where the bass ducks on each kick.
pub struct Ducker {
    /// Amount of gain reduction (linear, 0.0 = full duck, 1.0 = no duck).
    amount: f64,
    /// Attack time in seconds (how fast to duck).
    attack_time: f64,
    /// Release time in seconds (how fast to recover).
    release_time: f64,
    /// Trigger threshold (level above which ducking occurs).
    threshold: f64,
    /// Current envelope value (0.0 = no duck, 1.0 = full duck).
    envelope: f64,
}

impl Ducker {
    /// Create a new ducker with default settings.
    pub fn new(amount_db: f64) -> Self {
        // Convert dB to linear gain reduction
        // -6dB means reduce to 0.5 of original
        let amount = (10.0_f64).powf(amount_db / 20.0);

        Self {
            amount,
            attack_time: 0.001,   // 1ms attack (fast)
            release_time: 0.2,    // 200ms release
            threshold: 0.1,       // Trigger threshold
            envelope: 0.0,
        }
    }

    /// Set attack time in seconds.
    pub fn with_attack(mut self, attack: f64) -> Self {
        self.attack_time = attack.max(0.0001);
        self
    }

    /// Set release time in seconds.
    pub fn with_release(mut self, release: f64) -> Self {
        self.release_time = release.max(0.001);
        self
    }

    /// Set trigger threshold.
    pub fn with_threshold(mut self, threshold: f64) -> Self {
        self.threshold = threshold.clamp(0.0, 1.0);
        self
    }
}

impl Processor for Ducker {
    fn process(&mut self, ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
        // inputs[0] = trigger signal (e.g., kick drum bus)
        // inputs[1] = target signal (e.g., bass bus) - if provided
        // If only one input, we assume output should be written directly

        let trigger = inputs.get(0).map(|s| s.as_ref());
        let target = inputs.get(1).map(|s| s.as_ref());

        let attack_coeff = (-1.0 / (self.attack_time * ctx.sample_rate)).exp();
        let release_coeff = (-1.0 / (self.release_time * ctx.sample_rate)).exp();
        let channels = ctx.channels.max(1);
        let frames = output.len() / channels;

        for frame_idx in 0..frames {
            let base = frame_idx * channels;

            // Trigger level: max abs across the frame's channels (any channel
            // peaking triggers the duck).
            let mut trigger_level = 0.0f64;
            if let Some(t) = trigger {
                for ch in 0..channels {
                    let v = t.get(base + ch).copied().unwrap_or(0.0).abs() as f64;
                    if v > trigger_level { trigger_level = v; }
                }
            }

            // Envelope follower: single shared state, advances once per frame.
            if trigger_level > self.threshold {
                self.envelope = self.envelope * attack_coeff + (1.0 - attack_coeff);
            } else {
                self.envelope = self.envelope * release_coeff;
            }

            let gain = (1.0 - self.envelope * (1.0 - self.amount)) as f32;

            // Apply the same gain to every channel of the target frame
            // (true stereo would maintain L/R independence; this is mono-in-stereo).
            for ch in 0..channels {
                let target_sample = target
                    .and_then(|t| t.get(base + ch))
                    .copied()
                    .unwrap_or(0.0);
                output[base + ch] = target_sample * gain;
            }
        }
    }

    fn set_param(&mut self, name: &str, value: f32) {
        match name {
            "amount" => {
                // Interpret as dB
                self.amount = (10.0_f64).powf(value as f64 / 20.0);
            }
            "attack" => self.attack_time = (value as f64).max(0.0001),
            "release" => self.release_time = (value as f64).max(0.001),
            "threshold" => self.threshold = (value as f64).clamp(0.0, 1.0),
            _ => {}
        }
    }

    fn reset(&mut self) {
        self.envelope = 0.0;
    }

    fn rate(&self) -> ProcessingRate {
        ProcessingRate::Audio
    }

    fn debug_name(&self) -> &'static str {
        "Ducker"
    }

    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        let amount_db = 20.0 * self.amount.log10();
        Some(Box::new(
            Ducker::new(amount_db)
                .with_attack(self.attack_time)
                .with_release(self.release_time)
                .with_threshold(self.threshold)
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::BufferPool;

    struct TestCtx {
        buffers: BufferPool,
        sample_rate: f64,
        block_size: usize,
    }

    impl TestCtx {
        fn new(sample_rate: f64, block_size: usize) -> Self {
            Self { buffers: BufferPool::new(block_size, 4), sample_rate, block_size }
        }

        fn ctx(&mut self) -> ProcessContext<'_> {
            ProcessContext {
                sample_rate: self.sample_rate,
                block_size: self.block_size,
                channels: 1,
                buffers: &mut self.buffers,
                time_samples: 0,
                tempo: 120.0,
                time_sig: (4, 4),
                mod_sources: None,
            }
        }
    }

    // Legacy helper kept for call-site compatibility; prefer TestCtx for new tests.
    fn make_ctx(sample_rate: f64, block_size: usize) -> ProcessContext<'static> {
        let buffers = Box::leak(Box::new(BufferPool::new(block_size, 4)));
        ProcessContext {
            sample_rate,
            block_size,
            channels: 1,
            buffers,
            time_samples: 0,
            tempo: 120.0,
            time_sig: (4, 4),
            mod_sources: None,
        }
    }

    #[test]
    fn test_ducker_no_trigger() {
        let ctx = make_ctx(44100.0, 256);
        let mut ducker = Ducker::new(-6.0);

        // No trigger, just target signal
        let trigger = vec![0.0f32; 256];
        let target = vec![1.0f32; 256];
        let mut output = vec![0.0f32; 256];

        ducker.process(&ctx, &[&trigger, &target], &mut output);

        // With no trigger, output should be close to input (no ducking)
        for sample in output {
            assert!(sample > 0.9, "Expected ~1.0, got {}", sample);
        }
    }

    #[test]
    fn test_ducker_with_trigger() {
        let ctx = make_ctx(44100.0, 256);
        let mut ducker = Ducker::new(-6.0)
            .with_attack(0.0001)  // Very fast attack
            .with_threshold(0.1);

        // Strong trigger signal
        let trigger = vec![1.0f32; 256];
        let target = vec![1.0f32; 256];
        let mut output = vec![0.0f32; 256];

        ducker.process(&ctx, &[&trigger, &target], &mut output);

        // With trigger, output should be reduced
        // After fast attack, should approach 0.5 (-6dB)
        let last_sample = output[255];
        assert!(last_sample < 0.6, "Expected ducked output < 0.6, got {}", last_sample);
    }

    #[test]
    fn test_ducker_release() {
        let ctx = make_ctx(44100.0, 1024);
        let mut ducker = Ducker::new(-12.0)
            .with_attack(0.0001)
            .with_release(0.01)  // 10ms release
            .with_threshold(0.1);

        // First: trigger to duck
        let trigger1 = vec![1.0f32; 256];
        let target1 = vec![1.0f32; 256];
        let mut output1 = vec![0.0f32; 256];
        ducker.process(&ctx, &[&trigger1, &target1], &mut output1);

        // Then: no trigger to release
        let trigger2 = vec![0.0f32; 1024];
        let target2 = vec![1.0f32; 1024];
        let mut output2 = vec![0.0f32; 1024];
        ducker.process(&ctx, &[&trigger2, &target2], &mut output2);

        // Output should gradually rise back toward 1.0
        assert!(output2[0] < output2[1023], "Expected rising output during release");
    }
}

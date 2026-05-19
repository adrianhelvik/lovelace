//! Sidechain ducking processor for Lovelace.
//!
//! Implements gain ducking triggered by a sidechain input,
//! commonly used for "pumping" bass effects in electronic music.

use std::sync::{Arc, Mutex};

use super::graph::{Processor, ProcessContext, ProcessingRate};

/// Per-block gain envelope shared between the L-channel [`Ducker`] (which
/// computes it) and the R-channel [`DuckerSlave`] (which applies it).
///
/// Holds one `f32` gain value per audio frame in the current block.  The
/// `Ducker` overwrites the entire `Vec` every block; the `DuckerSlave` reads
/// it in the same audio thread immediately after `graph.process()` returns, so
/// no synchronisation hazard exists — the `Mutex` is used only to satisfy the
/// `Processor: 'static` (and implicitly `Send`) requirement.
pub type SharedDuckerEnvelope = Arc<Mutex<Vec<f32>>>;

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
    /// When `Some`, the per-frame linear gain applied to the L channel is
    /// written here at the end of each block so a [`DuckerSlave`] can mirror
    /// it on the R channel without running a second envelope follower.
    gain_output: Option<SharedDuckerEnvelope>,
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
            gain_output: None,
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

    /// Wire up a shared envelope buffer so the R-channel [`DuckerSlave`] can
    /// read the per-frame gains computed by this (L-channel) ducker.
    pub fn with_gain_output(mut self, shared: SharedDuckerEnvelope) -> Self {
        self.gain_output = Some(shared);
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

        // Pre-allocate gain buffer if we need to share with the R-channel slave.
        let mut gains: Vec<f32> = if self.gain_output.is_some() {
            Vec::with_capacity(frames)
        } else {
            Vec::new()
        };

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

            // Collect per-frame gain for the R-channel slave (if wired).
            if self.gain_output.is_some() {
                gains.push(gain);
            }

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

        // Publish per-frame gains to the shared envelope so the R-channel
        // DuckerSlave (running after graph.process()) can apply matching gain.
        if let Some(shared) = &self.gain_output {
            if let Ok(mut guard) = shared.lock() {
                *guard = gains;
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
        let mut d = Ducker::new(amount_db)
            .with_attack(self.attack_time)
            .with_release(self.release_time)
            .with_threshold(self.threshold);
        if let Some(shared) = &self.gain_output {
            d = d.with_gain_output(Arc::clone(shared));
        }
        Some(Box::new(d))
    }
}

/// Applies the per-frame gain envelope computed by the L-channel [`Ducker`] to
/// the R channel of a bus.
///
/// Lives in `AudioEngine::bus_fx_right` and is invoked immediately after
/// `graph.process()`, so the shared `envelope` buffer is guaranteed to contain
/// the current block's L-channel gains when `process` runs here.
///
/// This gives true stereo ducking without a second trigger connection: the
/// R channel gain mirrors the L channel's envelope follower exactly.  For
/// perfectly centred triggers (pan = 0) this is ideal; for panned triggers the
/// L/R envelopes would differ slightly, but in practice kick drums are always
/// centred in the mix.
pub struct DuckerSlave {
    /// Shared per-frame gain buffer written by the L-channel [`Ducker`].
    pub envelope: SharedDuckerEnvelope,
}

impl Processor for DuckerSlave {
    fn process(&mut self, _ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
        // apply_master_effects runs with channels = 1 so every index is a frame.
        let gains = match self.envelope.lock() {
            Ok(g) => g.clone(),
            Err(_) => {
                // Lock poisoned; pass audio through unchanged rather than silence.
                if let Some(src) = inputs.first() {
                    let len = src.len().min(output.len());
                    output[..len].copy_from_slice(&src[..len]);
                }
                return;
            }
        };

        let len = output.len();
        for i in 0..len {
            let src = inputs.first().and_then(|s| s.get(i)).copied().unwrap_or(0.0);
            let gain = gains.get(i).copied().unwrap_or(1.0);
            output[i] = src * gain;
        }
    }

    fn set_param(&mut self, _name: &str, _value: f32) {}

    fn reset(&mut self) {}

    fn rate(&self) -> ProcessingRate {
        ProcessingRate::Audio
    }

    fn debug_name(&self) -> &'static str {
        "DuckerSlave"
    }

    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        Some(Box::new(DuckerSlave {
            envelope: Arc::clone(&self.envelope),
        }))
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

    #[test]
    fn test_ducker_no_trigger() {
        let mut tc = TestCtx::new(44100.0, 256);
        let mut ducker = Ducker::new(-6.0);

        let trigger = vec![0.0f32; 256];
        let target = vec![1.0f32; 256];
        let mut output = vec![0.0f32; 256];

        ducker.process(&tc.ctx(), &[&trigger, &target], &mut output);

        // With no trigger, output should be close to input (no ducking)
        for sample in output {
            assert!(sample > 0.9, "Expected ~1.0, got {}", sample);
        }
    }

    #[test]
    fn test_ducker_with_trigger() {
        let mut tc = TestCtx::new(44100.0, 256);
        let mut ducker = Ducker::new(-6.0)
            .with_attack(0.0001) // Very fast attack
            .with_threshold(0.1);

        let trigger = vec![1.0f32; 256];
        let target = vec![1.0f32; 256];
        let mut output = vec![0.0f32; 256];

        ducker.process(&tc.ctx(), &[&trigger, &target], &mut output);

        // With trigger, output should be reduced.
        // After fast attack, should approach 0.5 (−6 dB).
        let last_sample = output[255];
        assert!(last_sample < 0.6, "Expected ducked output < 0.6, got {}", last_sample);
    }

    #[test]
    fn test_ducker_release() {
        // Two successive process() calls — get a fresh ctx borrow each time
        // (borrow checker requires this; the underlying BufferPool is the same).
        let mut tc = TestCtx::new(44100.0, 1024);
        let mut ducker = Ducker::new(-12.0)
            .with_attack(0.0001)
            .with_release(0.01) // 10 ms release
            .with_threshold(0.1);

        // Phase 1: apply trigger to duck the signal.
        let trigger1 = vec![1.0f32; 256];
        let target1 = vec![1.0f32; 256];
        let mut output1 = vec![0.0f32; 256];
        ducker.process(&tc.ctx(), &[&trigger1, &target1], &mut output1);

        // Phase 2: remove trigger and let the envelope release.
        let trigger2 = vec![0.0f32; 1024];
        let target2 = vec![1.0f32; 1024];
        let mut output2 = vec![0.0f32; 1024];
        ducker.process(&tc.ctx(), &[&trigger2, &target2], &mut output2);

        // Output should gradually rise back toward 1.0.
        assert!(output2[0] < output2[1023], "Expected rising output during release");
    }
}

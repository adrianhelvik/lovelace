//! Sidechain ducking processor for Lovelace.
//!
//! Implements gain ducking triggered by a sidechain input,
//! commonly used for "pumping" bass effects in electronic music.

use super::graph::{Processor, ProcessContext, ProcessingRate};

/// Sidechain ducker processor.
///
/// Reduces the gain of the target signal while the trigger is loud. Used for
/// pumping bass effects where the bass ducks on each kick.
///
/// "Loud" is relative to the trigger itself: the ducker ducks while the
/// trigger is within [`DEFAULT_THRESHOLD`] of its recent peak, which falls
/// away over [`PEAK_DECAY_SECONDS`]. A kick mixed 24 dB quieter therefore
/// ducks as deep and as long as one at full level, since the trigger's shape,
/// not its level, opens and closes the duck. A trigger quieter than
/// [`SILENCE`] never ducks, so a muted or empty trigger leaves the target be.
///
/// The node's first inputs are the trigger, the inputs after them the target.
/// A trigger bus gives two inputs, its left and right outputs, and the
/// detector follows the louder of the two, so a trigger on either side ducks.
/// A target bus gives two inputs as well. The node then writes two lanes, the
/// ducked left followed by the ducked right, with one gain for both sides.
pub struct Ducker {
    /// Amount of gain reduction (linear, 0.0 = full duck, 1.0 = no duck).
    amount: f64,
    /// Attack time in seconds (how fast to duck).
    attack_time: f64,
    /// Release time in seconds (how fast to recover).
    release_time: f64,
    /// The share of the trigger's recent peak above which it ducks.
    threshold: f64,
    /// The trigger's recent peak: it follows each louder frame at once and
    /// falls away over [`PEAK_DECAY_SECONDS`].
    peak: f64,
    /// Current envelope value (0.0 = no duck, 1.0 = full duck).
    envelope: f64,
    /// How many of the node's first inputs are the trigger.
    trigger_inputs: usize,
    /// How many lanes the node writes: one target, or a left and a right.
    lanes: usize,
}

/// The ducker ducks while the trigger is within 12 dB of its recent peak.
pub const DEFAULT_THRESHOLD: f64 = 0.25;

/// How fast the recent peak forgets a loud trigger: the time constant of its
/// fall, about 8.7 dB a second. Slow enough that one hit's own decay is
/// measured against that hit's peak, fast enough that a trigger turned down
/// ducks fully again within a bar or two.
pub const PEAK_DECAY_SECONDS: f64 = 1.0;

/// A trigger below this level (−60 dBFS) is silence and never ducks: a kit
/// pad turned all the way down, a muted track, a fading tail. A kick
/// mixed 30 dB down still peaks well above it.
pub const SILENCE: f64 = 1e-3;

impl Ducker {
    /// Create a new ducker with default settings: one trigger input and one
    /// target input.
    pub fn new(amount_db: f64) -> Self {
        // Convert dB to linear gain reduction
        // -6dB means reduce to 0.5 of original
        let amount = (10.0_f64).powf(amount_db / 20.0);

        Self {
            amount,
            attack_time: 0.001,   // 1ms attack (fast)
            release_time: 0.2,    // 200ms release
            threshold: DEFAULT_THRESHOLD,
            peak: 0.0,
            envelope: 0.0,
            trigger_inputs: 1,
            lanes: 1,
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

    /// Set the share of the trigger's recent peak above which it ducks.
    pub fn with_threshold(mut self, threshold: f64) -> Self {
        self.threshold = threshold.clamp(0.0, 1.0);
        self
    }

    /// Read `trigger_inputs` trigger inputs (1 or 2) and write `lanes` lanes
    /// (1, or 2 for a left and a right target).
    pub fn with_inputs(mut self, trigger_inputs: usize, lanes: usize) -> Self {
        self.trigger_inputs = trigger_inputs.clamp(1, 2);
        self.lanes = lanes.clamp(1, 2);
        self
    }

    /// Advance the envelope by one frame with trigger level `level` and
    /// return the gain for that frame.
    #[inline]
    fn step(&mut self, level: f64, attack_coeff: f64, release_coeff: f64, peak_coeff: f64) -> f32 {
        self.peak = (self.peak * peak_coeff).max(level);
        if level > (self.peak * self.threshold).max(SILENCE) {
            self.envelope = self.envelope * attack_coeff + (1.0 - attack_coeff);
        } else {
            self.envelope *= release_coeff;
        }
        (1.0 - self.envelope * (1.0 - self.amount)) as f32
    }
}

impl Processor for Ducker {
    super::graph::downcastable!();

    fn copy_state_from(&mut self, other: &dyn Processor) -> bool {
        let Some(other) = super::graph::state_source::<Self>(other) else { return false };
        self.envelope = other.envelope;
        self.peak = other.peak;
        true
    }

    /// The first inputs are the trigger, which only sets the gain. The rest
    /// are the audio the ducker turns down.
    fn input_kind(&self, index: usize, _count: usize) -> crate::audio::graph::InputKind {
        if index < self.trigger_inputs {
            crate::audio::graph::InputKind::Control
        } else {
            crate::audio::graph::InputKind::Audio
        }
    }

    fn process(&mut self, ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
        let attack_coeff = (-1.0 / (self.attack_time * ctx.sample_rate)).exp();
        let release_coeff = (-1.0 / (self.release_time * ctx.sample_rate)).exp();
        let peak_coeff = (-1.0 / (PEAK_DECAY_SECONDS * ctx.sample_rate)).exp();
        let channels = ctx.channels.max(1);
        let triggers = &inputs[..self.trigger_inputs.min(inputs.len())];
        let targets = &inputs[triggers.len()..];
        let frames = output.len() / (channels * self.lanes);

        // The trigger level of a frame is the largest magnitude among the
        // trigger's sides and channels. A two-lane trigger input counts both
        // of its lanes.
        let level = |frame: usize| -> f64 {
            let mut level = 0.0f32;
            for trigger in triggers {
                let lane_len = frames * channels;
                let lanes = if trigger.len() >= 2 * lane_len { 2 } else { 1 };
                for lane in 0..lanes {
                    for ch in 0..channels {
                        let v = trigger.get(lane * lane_len + frame * channels + ch).copied().unwrap_or(0.0);
                        level = level.max(v.abs());
                    }
                }
            }
            level as f64
        };

        if self.lanes == 2 {
            let left = targets.first().copied().unwrap_or(&[]);
            let right = targets.get(1).copied().unwrap_or(left);
            let (out_l, out_r) = output.split_at_mut(frames * channels);
            for frame in 0..frames {
                let gain = self.step(level(frame), attack_coeff, release_coeff, peak_coeff);
                for ch in 0..channels {
                    let i = frame * channels + ch;
                    out_l[i] = left.get(i).copied().unwrap_or(0.0) * gain;
                    out_r[i] = right.get(i).copied().unwrap_or(0.0) * gain;
                }
            }
        } else {
            let target = targets.first().copied().unwrap_or(&[]);
            for frame in 0..frames {
                let gain = self.step(level(frame), attack_coeff, release_coeff, peak_coeff);
                for ch in 0..channels {
                    let i = frame * channels + ch;
                    output[i] = target.get(i).copied().unwrap_or(0.0) * gain;
                }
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
        self.peak = 0.0;
    }

    fn rate(&self) -> ProcessingRate {
        ProcessingRate::Audio
    }

    fn debug_name(&self) -> &'static str {
        "Ducker"
    }

    fn lanes(&self) -> usize {
        self.lanes
    }

    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        let amount_db = 20.0 * self.amount.log10();
        Some(Box::new(
            Ducker::new(amount_db)
                .with_attack(self.attack_time)
                .with_release(self.release_time)
                .with_threshold(self.threshold)
                .with_inputs(self.trigger_inputs, self.lanes),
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
                tempo_map: &[],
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

    /// A kick-like trigger: a 60 Hz tone that decays by 30 dB a tenth of a
    /// second, hit every half second, scaled by `gain_db`.
    fn kick_train(gain_db: f64, frames: usize, sample_rate: f64) -> Vec<f32> {
        let gain = 10f64.powf(gain_db / 20.0);
        (0..frames)
            .map(|i| {
                let t = (i as f64 / sample_rate) % 0.5;
                (gain * (-t * 30.0 / 0.1 * std::f64::consts::LN_10 / 20.0).exp() * (std::f64::consts::TAU * 60.0 * t).sin()) as f32
            })
            .collect()
    }

    /// How far a −12 dB duck dips a steady target, in dB, at its deepest
    /// after the second hit of `trigger`.
    fn deepest_dip(trigger: &[f32], sample_rate: f64) -> f64 {
        let block = 256;
        let mut tc = TestCtx::new(sample_rate, block);
        let mut ducker = Ducker::new(-12.0).with_attack(0.001).with_release(0.04);
        let target = vec![1.0f32; block];
        let mut out = vec![0.0f32; block];
        let mut gains = Vec::new();
        for chunk in trigger.chunks_exact(block) {
            ducker.process(&tc.ctx(), &[chunk, &target], &mut out);
            gains.extend_from_slice(&out);
        }
        let second = (0.5 * sample_rate) as usize;
        let least = gains[second..second + (0.1 * sample_rate) as usize].iter().copied().fold(1.0f32, f32::min);
        -20.0 * (least as f64).log10()
    }

    #[test]
    fn the_dip_does_not_depend_on_the_trigger_level() {
        let sr = 44100.0;
        let frames = 256 * 400;
        let reference = deepest_dip(&kick_train(0.0, frames, sr), sr);
        assert!(reference > 10.0, "a full-level kick dips the target by {reference:.1} dB, want about 12 dB");
        for db in [6.0, -6.0, -12.0, -24.0, -30.0, -40.0] {
            let dip = deepest_dip(&kick_train(db, frames, sr), sr);
            assert!((dip - reference).abs() < 0.5, "a kick at {db} dB dips the target by {dip:.2} dB, one at 0 dB by {reference:.2} dB");
        }
        let silent = deepest_dip(&vec![0.0; frames], sr);
        assert!(silent < 0.01, "a silent trigger dips the target by {silent:.3} dB");
        let hiss = deepest_dip(&kick_train(-90.0, frames, sr), sr);
        assert!(hiss < 0.01, "a trigger at -90 dB dips the target by {hiss:.3} dB");
    }
}

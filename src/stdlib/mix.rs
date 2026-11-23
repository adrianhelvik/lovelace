//! Mixer processor for combining multiple signals.

use crate::audio::graph::{Processor, ProcessContext};

/// A mixer that sums multiple input signals.
pub struct Mixer {
    gain: f64,
}

impl Mixer {
    pub fn new() -> Self {
        Self { gain: 1.0 }
    }

    pub fn with_gain(gain: f64) -> Self {
        Self { gain }
    }
}

impl Default for Mixer {
    fn default() -> Self {
        Self::new()
    }
}

impl Processor for Mixer {
    fn input_kind(&self, _index: usize, _count: usize) -> crate::audio::graph::InputKind {
        crate::audio::graph::InputKind::Audio
    }

    fn process(&mut self, _ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
        output.fill(0.0);
        for input in inputs {
            for (i, &sample) in input.iter().enumerate() {
                if i < output.len() {
                    output[i] += sample * self.gain as f32;
                }
            }
        }
    }

    fn set_param(&mut self, name: &str, value: f32) {
        if name == "gain" {
            self.gain = value as f64;
        }
    }

    fn reset(&mut self) {
        // Mixer is stateless
    }

    fn debug_name(&self) -> &'static str {
        "Mixer"
    }

    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        Some(Box::new(Mixer::with_gain(self.gain)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::BufferPool;

    fn make_ctx(block_size: usize) -> ProcessContext<'static> {
        let buffers = Box::leak(Box::new(BufferPool::new(block_size, 4)));
        ProcessContext {
            sample_rate: 44100.0,
            block_size,
            channels: 1,
            buffers,
            time_samples: 0,
            tempo: 120.0,
            time_sig: (4, 4),
            tempo_map: &[],
            mod_sources: None,
        }
    }

    #[test]
    fn test_mixer_sums_inputs() {
        let ctx = make_ctx(4);
        let mut mixer = Mixer::new();

        let input1 = [0.5f32, 0.5, 0.5, 0.5];
        let input2 = [0.3f32, 0.3, 0.3, 0.3];
        let mut output = [0.0f32; 4];

        mixer.process(&ctx, &[&input1, &input2], &mut output);

        for sample in &output {
            assert!((sample - 0.8).abs() < 0.001);
        }
    }

    #[test]
    fn test_mixer_empty_input() {
        let ctx = make_ctx(4);
        let mut mixer = Mixer::new();
        let mut output = [1.0f32; 4];

        mixer.process(&ctx, &[], &mut output);

        for sample in &output {
            assert_eq!(*sample, 0.0);
        }
    }
}

/// A gain stage: `fader(level)`. On a track (`t |> fader(0.7)`) it sets the
/// track's level after its effects; in a signal chain (`-> fader(0.5)`) it
/// scales the signal at that point, so it ends a `master { … }` chain as the
/// master fader. The level is linear (1.0 is unity), or follows a curve over
/// song time.
#[derive(Clone)]
pub struct Fader {
    level: f32,
    curve: Option<crate::stdlib::env::CurveEnvelope>,
}

impl std::fmt::Debug for Fader {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Fader").field("level", &self.level).field("curve", &self.curve.is_some()).finish()
    }
}

impl Fader {
    pub fn new(level: f32) -> Self {
        Self { level: level.max(0.0), curve: None }
    }

    /// A level that follows `curve` (values linear, times in seconds).
    pub fn with_curve(curve: crate::stdlib::env::CurveEnvelope) -> Self {
        Self { level: 1.0, curve: Some(curve) }
    }

    pub fn has_curve(&self) -> bool {
        self.curve.is_some()
    }

    /// The level at `seconds` of song time.
    pub fn level_at(&self, seconds: f64) -> f32 {
        match &self.curve {
            Some(curve) => (curve.value_at(seconds) as f32).max(0.0),
            None => self.level,
        }
    }
}

impl Processor for Fader {
    fn input_kind(&self, _index: usize, _count: usize) -> crate::audio::graph::InputKind {
        crate::audio::graph::InputKind::Audio
    }

    fn process(&mut self, ctx: &ProcessContext, inputs: &[&[f32]], output: &mut [f32]) {
        let channels = ctx.channels.max(1);
        let frames = output.len() / channels;
        // Evaluate the curve at both block edges and interpolate, so the level
        // moves smoothly without a breakpoint search per sample.
        let start = ctx.time_samples as f64 / ctx.sample_rate;
        let (from, to) = (self.level_at(start), self.level_at(start + frames as f64 / ctx.sample_rate));
        let step = if frames > 0 { (to - from) / frames as f32 } else { 0.0 };
        for (i, out) in output.iter_mut().enumerate() {
            let input: f32 = inputs.iter().map(|x| x.get(i).copied().unwrap_or(0.0)).sum();
            *out = input * (from + step * (i / channels) as f32);
        }
    }

    fn set_param(&mut self, name: &str, value: f32) {
        if name == "level" {
            self.level = value.max(0.0);
        }
    }

    fn reset(&mut self) {}

    fn debug_name(&self) -> &'static str {
        "Fader"
    }

    fn clone_processor(&self) -> Option<Box<dyn Processor>> {
        Some(Box::new(self.clone()))
    }

    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }
}

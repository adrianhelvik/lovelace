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

//! A value that a hand moves while the sound plays.
//!
//! When a control is dragged, each new value reaches the processor as a jump.
//! A processor that takes the jump at once clicks. One that keeps a [`Glide`]
//! moves to the value in a straight line over [`GLIDE_SECONDS`], and lands
//! on it exactly, so a processor that settles sounds the same as one built
//! with that value.

/// How long a glide takes. Long enough to hide the step of a jump, short
/// enough that the sound follows the hand.
pub const GLIDE_SECONDS: f64 = 0.02;

#[derive(Clone, Copy, Debug)]
pub struct Glide {
    value: f64,
    target: f64,
    step: f64,
    left: u32,
}

impl Glide {
    pub const fn new(value: f64) -> Self {
        Self { value, target: value, step: 0.0, left: 0 }
    }

    /// Jump to `value`.
    pub fn set(&mut self, value: f64) {
        *self = Self::new(value);
    }

    /// Head for `target` from the value now, arriving after
    /// [`GLIDE_SECONDS`] at `sample_rate`.
    pub fn glide_to(&mut self, target: f64, sample_rate: f64) {
        let frames = (GLIDE_SECONDS * sample_rate).round().max(1.0) as u32;
        self.target = target;
        self.step = (target - self.value) / frames as f64;
        self.left = frames;
    }

    /// [`Glide::glide_to`] from `now`, the value the processor plays, unless
    /// a glide is already under way.
    pub fn begin(&mut self, now: f64, target: f64, sample_rate: f64) {
        if !self.is_moving() {
            self.set(now);
        }
        self.glide_to(target, sample_rate);
    }

    pub fn is_moving(&self) -> bool {
        self.left > 0
    }

    pub fn value(&self) -> f64 {
        self.value
    }

    /// Move on by `frames` frames and return the value then.
    #[inline]
    pub fn advance(&mut self, frames: u32) -> f64 {
        if self.left == 0 {
            return self.value;
        }
        if frames >= self.left {
            self.value = self.target;
            self.left = 0;
        } else {
            self.value += self.step * frames as f64;
            self.left -= frames;
        }
        self.value
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_glide_lands_on_its_target_after_twenty_milliseconds() {
        let mut g = Glide::new(100.0);
        g.glide_to(200.0, 1000.0);
        assert!((g.advance(10) - 150.0).abs() < 1e-9);
        assert_eq!(g.advance(9), 195.0);
        assert!(g.is_moving());
        assert_eq!(g.advance(1), 200.0);
        assert!(!g.is_moving());
        assert_eq!(g.advance(5), 200.0);
    }

    use crate::audio::graph::{ProcessContext, Processor};
    use crate::audio::BufferPool;
    use crate::stdlib::{Chorus, Compressor, Delay, Drive, Hpf, Lpf};

    const SR: f64 = 44100.0;
    const BLOCK: usize = 256;

    /// A 220 Hz sine through `processor` in stereo blocks. At block 20,
    /// `change` moves a value. Returns the left side.
    fn run(processor: &mut dyn Processor, change: impl Fn(&mut dyn Processor)) -> Vec<f32> {
        processor.prepare(SR, BLOCK);
        let mut pool = BufferPool::new(BLOCK, 4);
        let mut out = Vec::new();
        let (mut input, mut output) = (vec![0.0f32; BLOCK * 2], vec![0.0f32; BLOCK * 2]);
        for block in 0..60 {
            if block == 20 {
                change(processor);
            }
            for i in 0..BLOCK {
                let t = (block * BLOCK + i) as f64 / SR;
                let x = (0.5 * (2.0 * std::f64::consts::PI * 220.0 * t).sin()) as f32;
                input[2 * i] = x;
                input[2 * i + 1] = x;
            }
            let ctx = ProcessContext {
                sample_rate: SR,
                block_size: BLOCK,
                channels: 2,
                buffers: &mut pool,
                time_samples: (block * BLOCK) as u64,
                tempo: 120.0,
                time_sig: (4, 4),
                tempo_map: &[],
                mod_sources: None,
            };
            processor.process(&ctx, &[&input], &mut output);
            out.extend(output.iter().step_by(2));
        }
        out
    }

    /// The largest change of slope from frame `from` on. A click is a corner.
    fn corner(x: &[f32], from: usize) -> f32 {
        (from.max(2)..x.len()).map(|i| (x[i] - 2.0 * x[i - 1] + x[i - 2]).abs()).fold(0.0, f32::max)
    }

    /// A glide to a far value turns no corner much sharper than the steady
    /// sound at either end does. While a filter moves, the sound passes
    /// through values between the two, so its corners may be up to twice
    /// as sharp. A jump to the value, through `set_param`, is far sharper.
    fn assert_glides(name: &str, make: impl Fn() -> Box<dyn Processor>, param: &str, to: f32) {
        let steady_corner = |value: Option<f32>| {
            let mut p = make();
            if let Some(v) = value {
                p.set_param(param, v);
            }
            corner(&run(p.as_mut(), |_| {})[30 * BLOCK..], 0)
        };
        let steady = steady_corner(None).max(steady_corner(Some(to)));
        let glided = corner(&run(make().as_mut(), |p| p.glide_param(param, to)), 10 * BLOCK);
        let jumped = corner(&run(make().as_mut(), |p| p.set_param(param, to)), 10 * BLOCK);
        assert!(glided <= steady * 2.0, "{name} {param}: a glide turns a corner of {glided}, the steady sound {steady}");
        assert!(jumped > glided * 5.0, "{name} {param}: a jump ({jumped}) is no sharper than a glide ({glided}), so this test sees nothing");
    }

    #[test]
    fn every_value_a_hand_moves_glides_without_a_click() {
        assert_glides("lpf", || Box::new(Lpf::new(300.0, 0.3)), "freq", 8000.0);
        assert_glides("hpf", || Box::new(Hpf::new(50.0, 0.3)), "freq", 2000.0);
        assert_glides("compressor", || Box::new(Compressor::new(-60.0, 4.0, 0.005, 0.1)), "makeup", 12.0);
        assert_glides("compressor", || Box::new(Compressor::new(-60.0, 4.0, 0.005, 0.1).with_mix(0.0)), "mix", 1.0);
        assert_glides("delay", || Box::new(Delay::new(0.01, 0.0, 0.0)), "mix", 1.0);
        assert_glides("drive", || Box::new(Drive::new(8.0).with_mix(0.0)), "mix", 1.0);
        assert_glides("chorus", || Box::new(Chorus::new(1.0, 5.0, 0.0)), "mix", 1.0);
    }

    /// One block of a steady stereo input `(l, r)` through `processor`,
    /// right after `change`. Returns the left side.
    fn block_after(processor: &mut dyn Processor, (l, r): (f32, f32), change: impl Fn(&mut dyn Processor)) -> Vec<f32> {
        processor.prepare(SR, BLOCK);
        let mut pool = BufferPool::new(BLOCK, 4);
        let input: Vec<f32> = (0..BLOCK).flat_map(|_| [l, r]).collect();
        let mut output = vec![0.0f32; BLOCK * 2];
        let mut run = |p: &mut dyn Processor, output: &mut Vec<f32>| {
            let ctx = ProcessContext {
                sample_rate: SR,
                block_size: BLOCK,
                channels: 2,
                buffers: &mut pool,
                time_samples: 0,
                tempo: 120.0,
                time_sig: (4, 4),
                tempo_map: &[],
                mod_sources: None,
            };
            p.process(&ctx, &[&input], output);
        };
        for _ in 0..4 {
            run(processor, &mut output);
        }
        change(processor);
        run(processor, &mut output);
        output.iter().step_by(2).copied().collect()
    }

    /// A value that a block takes whole jumps at the block's first frame. A
    /// glide moves in steps far smaller than the whole move.
    fn assert_moves_within_the_block(name: &str, out: &[f32], whole_move: f32) {
        let largest = out.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0f32, f32::max);
        assert!(largest < whole_move.abs() / 50.0, "{name}: a step of {largest} in one frame, the whole move is {whole_move}");
        assert!((out[0] - out[out.len() - 1]).abs() > whole_move.abs() / 20.0, "{name}: the value does not move within the block");
    }

    #[test]
    fn stereo_width_and_the_soft_clipper_glide_within_a_block() {
        use crate::stdlib::{SoftClipper, Width};
        // Left only: the side is half the input, so width 1 -> 3 moves the
        // left side from 1.0 to 2.0.
        let width = block_after(&mut Width::new(1.0), (1.0, 0.0), |p| p.glide_param("amount", 3.0));
        assert!((width[0] - 1.0).abs() < 0.05, "width starts from where it was: {}", width[0]);
        assert_moves_within_the_block("width", &width, 1.0);
        // A steady 0.9 under a 0 dB ceiling passes. Under -12 dB it is cut.
        let clip = block_after(&mut SoftClipper::new(0.0, 0.2), (0.9, 0.9), |p| p.glide_param("ceiling", -12.0));
        assert_moves_within_the_block("clipper ceiling", &clip[SoftClipper::LATENCY..], 0.65);
        let soft = block_after(&mut SoftClipper::new(-6.0, 0.0), (0.45, 0.45), |p| p.glide_param("softness", 1.0));
        assert_moves_within_the_block("clipper softness", &soft[SoftClipper::LATENCY..], 0.05);
    }

    #[test]
    fn a_new_target_starts_from_where_the_glide_is() {
        let mut g = Glide::new(0.0);
        g.glide_to(1.0, 1000.0);
        g.advance(10);
        g.glide_to(0.0, 1000.0);
        assert!((g.advance(10) - 0.25).abs() < 1e-9);
    }
}

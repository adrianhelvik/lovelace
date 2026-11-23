//! The output stage between the song and the audio device.
//!
//! Lovelace mixes at [`crate::audio::SAMPLE_RATE`]. Every frame count in the
//! app is at that rate: the playhead, the loop, the stems, the tempo map and
//! where a recorded take lands. An output device can run at another rate,
//! such as 48 kHz. [`OutputStage`] converts the mix to the device's rate with
//! a windowed-sinc filter, so a song keeps its pitch and its length on any
//! device.
//!
//! The stage asks its source for at most [`CHUNK_FRAMES`] frames at a time,
//! whatever the device's buffer size. The source therefore sees the same
//! block sizes at a buffer of 64 frames and at one of 2048.
//!
//! After [`OutputStage::new`], nothing here allocates, frees, locks or blocks.

/// The most frames the stage asks its source for at once.
pub const CHUNK_FRAMES: usize = 128;
const CHANNELS: usize = 2;
/// Filter taps on each side of the output frame.
const HALF_TAPS: usize = 32;
const TAPS: usize = 2 * HALF_TAPS;
/// Fractional positions the filter table holds. The stage interpolates
/// between two neighbours.
const PHASES: usize = 256;
/// The passband edge as a share of the lower rate's Nyquist frequency.
const PASSBAND: f64 = 0.91;
const KAISER_BETA: f64 = 8.0;

/// Converts a stereo source at `source_rate` to `device_rate`, pulling the
/// source in chunks of at most [`CHUNK_FRAMES`].
pub struct OutputStage {
    device_rate: u32,
    /// Source frames per device frame.
    step: f64,
    /// `(PHASES + 1) * TAPS` filter values. Empty when the rates are equal.
    table: Vec<f32>,
    /// Source frames held for the filter, interleaved stereo.
    held: Vec<f32>,
    held_frames: usize,
    /// The source position of the next device frame, in frames of `held`.
    position: f64,
    chunk: Vec<f32>,
}

impl OutputStage {
    pub fn new(source_rate: u32, device_rate: u32) -> Self {
        let source_rate = source_rate.max(1);
        let device_rate = device_rate.max(1);
        let converts = source_rate != device_rate;
        let step = source_rate as f64 / device_rate as f64;
        let table = if converts { filter_table(source_rate, device_rate) } else { Vec::new() };
        let mut stage = Self {
            device_rate,
            step,
            table,
            held: vec![0.0; (TAPS + CHUNK_FRAMES + 1) * CHANNELS],
            held_frames: 0,
            position: 0.0,
            chunk: vec![0.0; CHUNK_FRAMES * CHANNELS],
        };
        stage.reset();
        stage
    }

    pub fn device_rate(&self) -> u32 {
        self.device_rate
    }

    pub fn converts(&self) -> bool {
        !self.table.is_empty()
    }

    /// Forget the held source frames, as at a new start.
    pub fn reset(&mut self) {
        // The frames before the first source frame are silence, so the first
        // device frame lines up with the first source frame.
        self.held.fill(0.0);
        self.held_frames = HALF_TAPS - 1;
        self.position = (HALF_TAPS - 1) as f64;
    }

    /// Fill `out` (interleaved stereo at the device rate). `pull` receives a
    /// zeroed slice of at most [`CHUNK_FRAMES`] stereo frames and fills it
    /// with the next frames of the source.
    pub fn process(&mut self, out: &mut [f32], pull: &mut impl FnMut(&mut [f32])) {
        if !self.converts() {
            for part in out.chunks_mut(CHUNK_FRAMES * CHANNELS) {
                part.fill(0.0);
                pull(part);
            }
            return;
        }
        for frame in out.chunks_exact_mut(CHANNELS) {
            while self.position as usize + HALF_TAPS >= self.held_frames {
                self.pull_chunk(pull);
            }
            let base = self.position as usize;
            let frac = self.position - base as f64;
            let scaled = frac * PHASES as f64;
            let phase = (scaled as usize).min(PHASES - 1);
            let mix = (scaled - phase as f64) as f32;
            let lower = &self.table[phase * TAPS..(phase + 1) * TAPS];
            let upper = &self.table[(phase + 1) * TAPS..(phase + 2) * TAPS];
            let first = base + 1 - HALF_TAPS;
            let input = &self.held[first * CHANNELS..(first + TAPS) * CHANNELS];
            let (mut left, mut right) = (0.0f32, 0.0f32);
            for j in 0..TAPS {
                let k = lower[j] + (upper[j] - lower[j]) * mix;
                left += k * input[j * CHANNELS];
                right += k * input[j * CHANNELS + 1];
            }
            frame[0] = left;
            frame[1] = right;
            self.position += self.step;
        }
    }

    /// Drop the frames the filter no longer reaches and append one chunk.
    fn pull_chunk(&mut self, pull: &mut impl FnMut(&mut [f32])) {
        let keep_from = (self.position as usize + 1).saturating_sub(HALF_TAPS).min(self.held_frames);
        if keep_from > 0 {
            self.held.copy_within(keep_from * CHANNELS..self.held_frames * CHANNELS, 0);
            self.held_frames -= keep_from;
            self.position -= keep_from as f64;
        }
        self.chunk.fill(0.0);
        pull(&mut self.chunk);
        let at = self.held_frames * CHANNELS;
        self.held[at..at + self.chunk.len()].copy_from_slice(&self.chunk);
        self.held_frames += CHUNK_FRAMES;
    }
}

/// The filter for each fractional position, `TAPS` values per phase. Tap `j`
/// of phase `p` weighs the source frame `j - HALF_TAPS + 1` frames from the
/// one before the output position, which lies `p / PHASES` of a frame later.
fn filter_table(source_rate: u32, device_rate: u32) -> Vec<f32> {
    // The cutoff in cycles per source frame, below the lower Nyquist.
    let cutoff = 0.5 * PASSBAND * (device_rate as f64 / source_rate as f64).min(1.0);
    let mut table = vec![0.0f32; (PHASES + 1) * TAPS];
    for p in 0..=PHASES {
        let frac = p as f64 / PHASES as f64;
        let row = &mut table[p * TAPS..(p + 1) * TAPS];
        let mut sum = 0.0;
        for (j, value) in row.iter_mut().enumerate() {
            let distance = j as f64 - (HALF_TAPS as f64 - 1.0) - frac;
            let k = 2.0 * cutoff * sinc(2.0 * cutoff * distance) * kaiser(distance / HALF_TAPS as f64);
            sum += k;
            *value = k as f32;
        }
        // Each phase passes a constant at exactly unity gain.
        for value in row.iter_mut() {
            *value = (*value as f64 / sum) as f32;
        }
    }
    table
}

fn sinc(x: f64) -> f64 {
    if x.abs() < 1e-12 {
        1.0
    } else {
        let px = std::f64::consts::PI * x;
        px.sin() / px
    }
}

/// The Kaiser window at `x` in -1..=1.
fn kaiser(x: f64) -> f64 {
    if x.abs() > 1.0 {
        return 0.0;
    }
    bessel_i0(KAISER_BETA * (1.0 - x * x).sqrt()) / bessel_i0(KAISER_BETA)
}

fn bessel_i0(x: f64) -> f64 {
    let mut sum = 1.0;
    let mut term = 1.0;
    let half = x / 2.0;
    for k in 1..40 {
        term *= half / k as f64;
        sum += term * term;
    }
    sum
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(stage: &mut OutputStage, source: &[f32], device_frames: usize, buffer_frames: usize) -> Vec<f32> {
        let mut read = 0;
        let mut out = vec![0.0f32; device_frames * CHANNELS];
        for part in out.chunks_mut(buffer_frames * CHANNELS) {
            stage.process(part, &mut |chunk: &mut [f32]| {
                let n = chunk.len().min(source.len().saturating_sub(read));
                chunk[..n].copy_from_slice(&source[read..read + n]);
                read += n;
            });
        }
        out
    }

    fn sine(hz: f64, rate: u32, frames: usize) -> Vec<f32> {
        (0..frames)
            .flat_map(|i| {
                let s = (0.5 * (std::f64::consts::TAU * hz * i as f64 / rate as f64).sin()) as f32;
                [s, s]
            })
            .collect()
    }

    #[test]
    fn equal_rates_pass_the_source_through_unchanged() {
        let source = sine(440.0, 44_100, 1000);
        let mut stage = OutputStage::new(44_100, 44_100);
        assert_eq!(run(&mut stage, &source, 1000, 333), source);
    }

    #[test]
    fn the_source_is_pulled_in_chunks_whatever_the_buffer_size() {
        for (rate, buffer) in [(44_100, 2048), (48_000, 2048), (48_000, 64), (96_000, 1000)] {
            let mut stage = OutputStage::new(44_100, rate);
            let mut biggest = 0;
            let mut out = vec![0.0f32; buffer * CHANNELS];
            for _ in 0..8 {
                stage.process(&mut out, &mut |chunk: &mut [f32]| biggest = biggest.max(chunk.len() / CHANNELS));
            }
            assert!(biggest <= CHUNK_FRAMES, "at {rate} Hz and {buffer} frames the source got {biggest} frames at once");
        }
    }

    #[test]
    fn a_tone_keeps_its_pitch_and_level_at_48_khz() {
        let source = sine(1000.0, 44_100, 44_100);
        let mut stage = OutputStage::new(44_100, 48_000);
        let out = run(&mut stage, &source, 48_000, 512);
        let expected = sine(1000.0, 48_000, 48_000);
        // Past the filter's start, the output is the tone at the device rate.
        let worst = out[2000..90_000].iter().zip(&expected[2000..90_000]).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
        assert!(worst < 2e-3, "the converted tone is off by {worst}");
    }

    #[test]
    fn the_output_does_not_depend_on_the_buffer_size() {
        let source = sine(3000.0, 44_100, 20_000);
        let small = run(&mut OutputStage::new(44_100, 48_000), &source, 20_000, 64);
        let large = run(&mut OutputStage::new(44_100, 48_000), &source, 20_000, 2048);
        assert_eq!(small, large);
    }
}

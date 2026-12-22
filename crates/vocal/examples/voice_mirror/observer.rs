//! A causal acoustic patch. No portion of the input reaches the renderer.

use std::sync::Arc;

use rustfft::{num_complex::Complex32 as C, Fft, FftPlanner};

const RATE: usize = lovelace_vocal::synthesis::SAMPLE_RATE as usize;
pub const HOP: usize = RATE / 200;
pub const LOOKBACK: usize = 5; // Output target trails accepted input by 25 ms.
const FFT: usize = 512;
const WINDOW: usize = 4 * HOP;
const BANDS: usize = 32;
const LOCAL: usize = BANDS + 5;
const HISTORY: usize = 13;
const OFFSETS: [usize; 7] = [12, 9, 6, 3, 2, 1, 0];
pub const FEATURES: usize = LOCAL * OFFSETS.len();

const DECIM: usize = 4;
const LOW_RATE: f32 = RATE as f32 / DECIM as f32;
const PITCH_WINDOW: usize = 120;
const MAX_LAG: usize = 138;
const PITCH_HISTORY: usize = PITCH_WINDOW + MAX_LAG;

#[derive(Clone, Copy, Default)]
pub struct Context {
    pub hz: f32,
    pub periodicity: f32,
    pub rms: f32,
    pub noise: f32,
}

pub struct Observer {
    window: [f32; WINDOW],
    spectrum: [C; FFT],
    fft: Arc<dyn Fft<f32>>,
    scratch: Vec<C>,
    filter: [[f32; FFT / 2 + 1]; BANDS],
    raw: [f32; WINDOW],
    downsampled: [f32; PITCH_HISTORY],
    lowpass: [f32; 2],
    history: [[f32; LOCAL]; HISTORY],
    state: [Context; HISTORY],
}

impl Observer {
    /// Analysis-only formant scale for adapting a known reference voice.
    pub fn new(warp: f32) -> Self {
        let window = std::array::from_fn(|i| {
            (std::f32::consts::PI * (i as f32 + 0.5) / WINDOW as f32)
                .sin()
                .powi(2)
        });
        let filter = std::array::from_fn(|band| {
            let center = 100.0 * 76.0_f32.powf(band as f32 / (BANDS - 1) as f32) * warp;
            let width = (center * 0.116).max(54.0);
            let weights: [f32; FFT / 2 + 1] = std::array::from_fn(|i| {
                let hz = i as f32 * RATE as f32 / FFT as f32;
                (-0.5 * ((hz - center) / width).powi(2)).exp()
            });
            let sum = weights.iter().sum::<f32>();
            weights.map(|w| w / sum)
        });
        let fft = FftPlanner::new().plan_fft_forward(FFT);
        let scratch = vec![C::default(); fft.get_inplace_scratch_len()];
        let initial = std::array::from_fn(|i| if i == BANDS { -13.8 } else { 0.0 });
        Self {
            window,
            spectrum: [C::default(); FFT],
            fft,
            scratch,
            filter,
            raw: [0.0; WINDOW],
            downsampled: [0.0; PITCH_HISTORY],
            lowpass: [0.0; 2],
            history: [initial; HISTORY],
            state: [Context::default(); HISTORY],
        }
    }

    pub fn push(&mut self, input: &[f32; HOP]) -> ([f32; FEATURES], Context) {
        self.raw.copy_within(HOP.., 0);
        self.raw[WINDOW - HOP..].copy_from_slice(input);
        let recent = &mut self.downsampled;
        recent.copy_within(HOP / DECIM.., 0);
        for (out, group) in recent[PITCH_HISTORY - HOP / DECIM..]
            .iter_mut()
            .zip(input.as_chunks::<DECIM>().0)
        {
            for &sample in group {
                self.lowpass[0] += 0.48 * (sample - self.lowpass[0]);
                self.lowpass[1] += 0.54 * (self.lowpass[0] - self.lowpass[1]);
            }
            *out = self.lowpass[1];
        }
        let (hz, periodicity) = period(recent);
        for ((sample, weight), target) in self.raw.iter().zip(&self.window).zip(&mut self.spectrum)
        {
            *target = C::from(sample * weight);
        }
        self.spectrum[WINDOW..].fill(C::default());
        self.fft
            .process_with_scratch(&mut self.spectrum, &mut self.scratch);
        let power: [f32; FFT / 2 + 1] = std::array::from_fn(|i| self.spectrum[i].norm_sqr());
        let bands = self.filter.map(|row| {
            row.iter()
                .zip(power)
                .map(|(weight, energy)| weight * energy)
                .sum::<f32>()
                .max(1e-7)
                .ln()
        });
        let average = bands.iter().sum::<f32>() / BANDS as f32;
        let rms = (self
            .raw
            .iter()
            .zip(self.window)
            .map(|(value, weight)| value * value * weight)
            .sum::<f32>()
            * 2.0
            / WINDOW as f32)
            .sqrt();
        let noise = input
            .windows(2)
            .map(|pair| (pair[1] - pair[0]).powi(2))
            .sum::<f32>()
            / HOP as f32;
        let noise = noise.sqrt();
        let log_rms = rms.max(1e-6).ln();
        let block_rms = (input.iter().map(|x| x * x).sum::<f32>() / HOP as f32)
            .sqrt()
            .max(1e-6)
            .ln();
        let mut features = [0.0; LOCAL];
        for (level, band) in features.iter_mut().zip(bands) {
            *level = (band - average) * 0.4;
        }
        features[BANDS..].copy_from_slice(&[
            log_rms,
            (block_rms - log_rms).clamp(-7.0, 4.0),
            periodicity,
            if hz > 0.0 { (hz / 190.0).log2() } else { 0.0 },
            (noise.max(1e-6).ln() - log_rms).clamp(-7.0, 4.0),
        ]);
        self.history.copy_within(1.., 0);
        self.history[HISTORY - 1] = features;
        self.state.copy_within(1.., 0);
        self.state[HISTORY - 1] = Context {
            hz,
            periodicity,
            rms,
            noise,
        };
        let mut patch = [0.0; FEATURES];
        for (target, lag) in patch.as_chunks_mut::<LOCAL>().0.iter_mut().zip(OFFSETS) {
            *target = self.history[HISTORY - 1 - lag];
        }
        let aligned_pitch = self.state[HISTORY - 3];
        let aligned_rms = self.state[HISTORY - 4];
        (
            patch,
            Context {
                rms: aligned_rms.rms,
                noise: aligned_rms.noise,
                ..aligned_pitch
            },
        )
    }
}

/// Difference-normalized periodicity with parabolic refinement.
fn period(samples: &[f32; PITCH_HISTORY]) -> (f32, f32) {
    let recent = &samples[MAX_LAG..];
    let power = recent.iter().map(|x| x * x).sum::<f32>() / PITCH_WINDOW as f32;
    if power < 1.4e-6 {
        return (0.0, 0.0);
    }
    let mut scores = [1.0; MAX_LAG + 1];
    let mut total = 0.0;
    for lag in 1..=MAX_LAG {
        let delayed = &samples[MAX_LAG - lag..PITCH_HISTORY - lag];
        let difference = recent
            .iter()
            .zip(delayed)
            .map(|(a, b)| (a - b).powi(2))
            .sum::<f32>();
        total += difference;
        scores[lag] = lag as f32 * difference / total.max(1e-12);
    }
    let local = |i: usize| scores[i] <= scores[i - 1] && scores[i] < scores[i + 1];
    let best = (6..MAX_LAG)
        .find(|&i| scores[i] < 0.18 && local(i))
        .or_else(|| {
            (6..MAX_LAG)
                .filter(|&i| local(i))
                .min_by(|&a, &b| scores[a].total_cmp(&scores[b]))
        });
    let Some(index) = best else { return (0.0, 0.0) };
    let [a, b, c] = scores[index - 1..=index + 1].try_into().unwrap();
    let offset: f32 = 0.5 * (a - c) / (a - 2.0 * b + c).max(1e-10);
    (
        LOW_RATE / (index as f32 + offset.clamp(-0.5, 0.5)),
        (1.0 - b).clamp(0.0, 1.0),
    )
}

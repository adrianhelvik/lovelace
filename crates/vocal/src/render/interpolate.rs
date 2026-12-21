//! Reading a signal between its samples.
//!
//! The kernel is a sinc with a Kaiser window, read from a table, as in the
//! band-limited interpolation of Smith and Gossett (1984). With 16 zero
//! crossings on each side and a Kaiser shape of 8.6, the passband is flat to
//! about 0.42 of the sample rate and the stopband sits below -80 dB. Reading at
//! a whole sample returns that sample exactly.

/// Zero crossings of the sinc on each side of the centre.
const ZERO_CROSSINGS: usize = 16;
/// Table entries per zero crossing. Between entries the table is read along
/// a straight line.
const STEPS_PER_CROSSING: usize = 512;
/// Shape of the Kaiser window. Higher is a deeper stopband and a wider
/// transition.
const KAISER_SHAPE: f64 = 8.6;

/// A table of one side of the windowed sinc.
pub(super) struct Kernel {
    table: Vec<f32>,
}

impl Kernel {
    pub fn new() -> Self {
        let size = ZERO_CROSSINGS * STEPS_PER_CROSSING;
        let norm = bessel_i0(KAISER_SHAPE);
        let mut table: Vec<f32> = (0..=size)
            .map(|k| {
                let x = k as f64 / STEPS_PER_CROSSING as f64;
                let edge = x / ZERO_CROSSINGS as f64;
                let window = bessel_i0(KAISER_SHAPE * (1.0 - edge * edge).max(0.0).sqrt()) / norm;
                (sinc(x) * window) as f32
            })
            .collect();
        // One zero past the end lets a reading at the last entry interpolate.
        table.push(0.0);
        Self { table }
    }

    /// Fill `weights` with the weights for reading at `position`. The weights
    /// sum to one. Returns the index of the sample the first weight belongs to.
    pub fn weights(&self, position: f64, weights: &mut Vec<f32>) -> isize {
        self.weights_at_rate(position, 1.0, weights)
    }

    /// When a grain is read faster, lower the cutoff before downsampling.
    pub fn weights_at_rate(&self, position: f64, rate: f64, weights: &mut Vec<f32>) -> isize {
        weights.clear();
        let stretch = rate.max(1.0);
        let reach = ZERO_CROSSINGS as f64 * stretch;
        let first = (position - reach).ceil() as isize;
        let last = (position + reach).floor() as isize;
        let scale = STEPS_PER_CROSSING as f64 / stretch;
        let mut sum = 0.0f32;
        for i in first..=last {
            let at = (position - i as f64).abs() * scale;
            let index = at as usize;
            let fraction = (at - index as f64) as f32;
            let weight = match (self.table.get(index), self.table.get(index + 1)) {
                (Some(&a), Some(&b)) => a + (b - a) * fraction,
                _ => 0.0,
            };
            weights.push(weight);
            sum += weight;
        }
        if sum != 0.0 {
            for w in weights.iter_mut() {
                *w /= sum;
            }
        }
        first
    }
}

/// The sum of `weights` times the samples of `signal` from `first` on.
/// Samples outside the signal count as silence.
pub(super) fn weighted_sum(signal: &[f32], first: isize, weights: &[f32]) -> f32 {
    let skip = (-first).max(0) as usize;
    let start = first.max(0) as usize;
    if start >= signal.len() || skip >= weights.len() {
        return 0.0;
    }
    let count = (weights.len() - skip).min(signal.len() - start);
    weights[skip..skip + count].iter().zip(&signal[start..start + count]).map(|(w, x)| w * x).sum()
}

fn sinc(x: f64) -> f64 {
    if x == 0.0 {
        1.0
    } else {
        let a = std::f64::consts::PI * x;
        a.sin() / a
    }
}

/// The modified Bessel function of the first kind, order zero, by its power
/// series.
fn bessel_i0(x: f64) -> f64 {
    let half = x * 0.5;
    let mut term = 1.0;
    let mut sum = 1.0;
    for k in 1..50 {
        term *= (half / k as f64).powi(2);
        sum += term;
        if term < sum * 1e-16 {
            break;
        }
    }
    sum
}

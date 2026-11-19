//! A lower-rate copy of the signal for the candidate search.
//!
//! The input rate is divided by the largest whole number that keeps the new
//! rate at [`LOWEST_RATE`] or above: 44.1 kHz becomes 8.82 kHz, and 16, 48 and
//! 96 kHz become 8 kHz. The highest fundamental is 1200 Hz, so the copy still
//! holds the fundamental and the first harmonics of every voice. Breath noise
//! spreads over the whole band, so the copy also has less of it.
//!
//! Before every kept sample, a low-pass filter removes what would fold back
//! below the new Nyquist frequency. The filter is a Blackman-windowed sinc,
//! symmetric, so it adds no delay: sample `k` of the copy sits at sample
//! `k * factor` of the input.

/// Lowest rate the copy is reduced to, in Hz.
const LOWEST_RATE: u32 = 8_000;
/// Fraction of the new Nyquist frequency the filter passes.
const PASSBAND: f64 = 0.9;
/// Filter taps on each side of the centre, per unit of the decimation factor.
const TAPS_PER_FACTOR: usize = 16;

pub struct Decimated {
    pub samples: Vec<f32>,
    /// Sample rate of `samples`, in Hz.
    pub rate: f64,
}

pub fn decimate(signal: &[f32], sample_rate: u32) -> Decimated {
    let factor = (sample_rate / LOWEST_RATE).max(1) as usize;
    let rate = sample_rate as f64 / factor as f64;
    if factor == 1 {
        return Decimated { samples: signal.to_vec(), rate };
    }
    let filter = low_pass(factor);
    let half = filter.len() / 2;
    // The input with `half` zeros on each side, so that every output sample
    // reads one whole stretch.
    let mut padded = vec![0.0f32; signal.len() + 2 * half];
    padded[half..half + signal.len()].copy_from_slice(signal);
    let samples = (0..signal.len().div_ceil(factor))
        .map(|k| {
            let stretch = &padded[k * factor..k * factor + filter.len()];
            stretch.iter().zip(&filter).map(|(s, w)| s * w).sum()
        })
        .collect();
    Decimated { samples, rate }
}

/// Taps of a low-pass filter for decimation by `factor`, summing to 1.
fn low_pass(factor: usize) -> Vec<f32> {
    let half = TAPS_PER_FACTOR * factor;
    let cutoff = PASSBAND * 0.5 / factor as f64;
    let length = 2 * half + 1;
    let taps: Vec<f64> = (0..length)
        .map(|n| {
            let offset = n as f64 - half as f64;
            let sinc = if offset == 0.0 {
                2.0 * cutoff
            } else {
                (std::f64::consts::TAU * cutoff * offset).sin() / (std::f64::consts::PI * offset)
            };
            let phase = std::f64::consts::TAU * n as f64 / (length - 1) as f64;
            let blackman = 0.42 - 0.5 * phase.cos() + 0.08 * (2.0 * phase).cos();
            sinc * blackman
        })
        .collect();
    let sum: f64 = taps.iter().sum();
    taps.iter().map(|t| (t / sum) as f32).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(hz: f64, rate: u32, seconds: f64) -> Vec<f32> {
        let count = (seconds * rate as f64) as usize;
        (0..count).map(|i| (std::f64::consts::TAU * hz * i as f64 / rate as f64).sin() as f32).collect()
    }

    fn rms(samples: &[f32]) -> f32 {
        (samples.iter().map(|s| s * s).sum::<f32>() / samples.len() as f32).sqrt()
    }

    #[test]
    fn rates_reduce_to_between_8_and_16_khz() {
        assert_eq!(decimate(&[0.0; 10], 44_100).rate, 8_820.0);
        assert_eq!(decimate(&[0.0; 10], 48_000).rate, 8_000.0);
        assert_eq!(decimate(&[0.0; 10], 96_000).rate, 8_000.0);
        assert_eq!(decimate(&[0.0; 10], 16_000).rate, 8_000.0);
        assert_eq!(decimate(&[0.0; 10], 12_000).rate, 12_000.0);
    }

    #[test]
    fn a_tone_in_the_passband_keeps_its_level() {
        let decimated = decimate(&sine(1000.0, 48_000, 0.5), 48_000);
        let middle = &decimated.samples[500..3500];
        assert!((rms(middle) - std::f32::consts::FRAC_1_SQRT_2).abs() < 0.01, "{}", rms(middle));
    }

    #[test]
    fn a_tone_above_the_new_nyquist_frequency_is_removed() {
        let decimated = decimate(&sine(7_000.0, 48_000, 0.5), 48_000);
        let middle = &decimated.samples[500..3500];
        assert!(rms(middle) < 0.01, "{}", rms(middle));
    }

    #[test]
    fn the_copy_lines_up_with_the_input() {
        let input = sine(300.0, 44_100, 0.2);
        let decimated = decimate(&input, 44_100);
        for k in [100, 500, 1000] {
            assert!((decimated.samples[k] - input[k * 5]).abs() < 0.01);
        }
    }
}

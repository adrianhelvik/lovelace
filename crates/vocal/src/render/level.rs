//! Keeping the loudness of the sound after its pitch or colour moves.
//!
//! Overlap-add changes the power of a voice in ways that depend on the pitch
//! ratio and on how the windows overlap. Moving the formants or tilting the
//! spectrum changes it too, depending on where the voice has its energy.
//! Instead of a formula for every case, the render measures it: the power of
//! the reference and of the output are smoothed over a few periods, and the
//! output is scaled by the square root of their ratio, times a weight per
//! sample. After the pitch and formant stages the weight is the voiced weight,
//! so unvoiced sound keeps its own level there. After the tension stage it is
//! one everywhere.

/// Seconds of each of the two box filters that smooth the power. Two passes
/// give a triangle 40 ms wide, which holds two periods of the lowest pitch.
const SMOOTHING_SECONDS: f64 = 0.02;

/// Limits of the gain, 12 dB each way.
const MIN_GAIN: f64 = 0.25;
const MAX_GAIN: f64 = 4.0;

/// Power below which the signal counts as silence.
const SILENT_POWER: f64 = 1e-10;

/// Scale `output` so its smoothed power matches `reference` wherever `weight`
/// is above zero, by `weight`. `reference` and the average of `output` are
/// compared, so every channel gets the same gain.
pub(super) fn match_level(output: &mut [Vec<f32>], reference: &[f32], weight: &[f32], sample_rate: u32) {
    let length = reference.len();
    if output.is_empty() || length == 0 {
        return;
    }
    let width = ((SMOOTHING_SECONDS * sample_rate as f64).round() as usize).max(1);
    let scale = 1.0 / output.len() as f64;
    let output_mono: Vec<f64> = (0..length).map(|n| output.iter().map(|c| c[n] as f64).sum::<f64>() * scale).collect();
    let reference_power = smoothed_power(reference.iter().map(|&x| x as f64), width);
    let output_power = smoothed_power(output_mono.iter().copied(), width);

    for n in 0..length {
        if weight[n] <= 0.0 {
            continue;
        }
        let gain = ((reference_power[n] + SILENT_POWER) / (output_power[n] + SILENT_POWER)).sqrt().clamp(MIN_GAIN, MAX_GAIN);
        let gain = (1.0 + weight[n] as f64 * (gain - 1.0)) as f32;
        for channel in output.iter_mut() {
            channel[n] *= gain;
        }
    }
}

/// The square of the signal, averaged by two centred box filters of `width`
/// samples.
fn smoothed_power(signal: impl Iterator<Item = f64>, width: usize) -> Vec<f64> {
    let squares: Vec<f64> = signal.map(|x| x * x).collect();
    let once = box_average(&squares, width);
    box_average(&once, width)
}

/// The average of `values` over a centred window of `width` samples. Near the
/// ends, the window holds only the samples that exist.
fn box_average(values: &[f64], width: usize) -> Vec<f64> {
    let mut prefix = Vec::with_capacity(values.len() + 1);
    prefix.push(0.0);
    for &v in values {
        prefix.push(prefix.last().copied().unwrap_or(0.0) + v);
    }
    let half = width / 2;
    (0..values.len())
        .map(|n| {
            let low = n.saturating_sub(half);
            let high = (n + width - half).min(values.len());
            (prefix[high] - prefix[low]) / (high - low) as f64
        })
        .collect()
}

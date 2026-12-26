//! Formants: move the spectral envelope by a factor while the harmonics stay
//! where they are.
//!
//! For every frame with a formant scale other than one, the render reads the
//! spectral envelope `E` of the sound and multiplies the frame's spectrum by
//! `E(f / scale) / E(f)`. Each harmonic then has the level the envelope
//! stretched by `scale` gives at its frequency, and its phase is left alone.
//! This is envelope warping in the short-time spectrum, as in Röbel and Rodet
//! (2005).
//!
//! Resampling every pitch-period grain, the classic PSOLA formant control,
//! leaves a gap after each grain when the formants go up, because a grain
//! read faster is shorter than the period. The gap makes every cycle peakier,
//! and the resampled grain only carries the envelope as the source harmonics
//! sample it. Warping the envelope keeps the waveform continuous.
//!
//! Every frame is warped twice, once for each kind of sound:
//!
//! - **Voiced.** The envelope is read at the harmonics of the target pitch.
//!   The level match after this stage restores the loudness.
//! - **Unvoiced** (consonants, breaths, creak the tracker missed). The
//!   envelope is the smoothed spectrum. The warp keeps the frame's power, since
//!   the level match only looks at voiced sound.
//!
//! Only the change is added back. The voiced change is weighted by the voiced
//! weight and the unvoiced change by one minus it, so at the edge of a voiced
//! stretch the two cross-fade over the same few milliseconds as the other
//! stages. A frame whose scale is one adds nothing.

use rustfft::num_complex::Complex;

use super::controls::Controls;
use super::spectral::{envelope_at, harmonic_envelope, scale_bins, smoothed_envelope, Frames};

/// Limits of the gain on one bin, 24 dB each way.
const MIN_GAIN: f32 = 1.0 / 16.0;
const MAX_GAIN: f32 = 16.0;

/// Move the formants of every channel by the formant scale of each frame.
pub(super) fn shift_formants(channels: &mut [Vec<f32>], controls: &Controls, voiced: &[f32], sample_rate: u32) {
    if !controls.has_formant_shift() {
        return;
    }
    let length = voiced.len();
    let frames = Frames::cached(sample_rate);
    let mut input = vec![Complex::new(0.0f32, 0.0); frames.size];
    let mut spectrum = vec![Complex::new(0.0f32, 0.0); frames.size];
    let mut scratch = frames.make_scratch();
    let mut gains = vec![0.0f32; frames.size / 2 + 1];

    for channel in channels.iter_mut() {
        let mut voiced_change = vec![0.0f32; length];
        let mut unvoiced_change = vec![0.0f32; length];
        for start in frames.starts(length) {
            let covered = frames.covered(start, length);
            let scale = controls.formant(start as f64 + 0.5 * frames.size as f64);
            if scale == 1.0 || covered.is_empty() {
                continue;
            }
            let has_voiced = voiced[covered.clone()].iter().any(|&v| v > 0.0);
            let has_unvoiced = voiced[covered].iter().any(|&v| v < 1.0);
            frames.read(channel, start, &mut input);
            frames.forward_with_scratch(&mut input, &mut scratch);

            let f0 = if has_voiced { frames.target_f0(controls, start) } else { 0.0 };
            if f0 > 0.0 {
                let envelope = harmonic_envelope(&input, f0, sample_rate);
                warp_gains(&envelope, scale, &mut gains);
                for gain in gains.iter_mut() {
                    *gain -= 1.0;
                }
                spectrum.copy_from_slice(&input);
                scale_bins(&mut spectrum, &gains);
                frames.add_back_with_scratch(&mut spectrum, &mut scratch, start, &mut voiced_change, 1.0);
            }

            if has_unvoiced {
                let envelope = smoothed_envelope(&input, sample_rate);
                warp_gains(&envelope, scale, &mut gains);
                let half = &input[..gains.len()];
                let before: f32 = half.iter().map(|c| c.norm_sqr()).sum();
                let after: f32 = half.iter().zip(&gains).map(|(c, g)| c.norm_sqr() * g * g).sum();
                if before <= 0.0 || after <= 0.0 {
                    continue;
                }
                let keep_power = (before / after).sqrt();
                for gain in gains.iter_mut() {
                    *gain = *gain * keep_power - 1.0;
                }
                spectrum.copy_from_slice(&input);
                scale_bins(&mut spectrum, &gains);
                frames.add_back_with_scratch(&mut spectrum, &mut scratch, start, &mut unvoiced_change, 1.0);
            }
        }
        for (n, sample) in channel.iter_mut().enumerate() {
            let weight = voiced[n];
            *sample += weight * voiced_change[n] + (1.0 - weight) * unvoiced_change[n];
        }
    }
}

/// For every bin, the gain `E(f / scale) / E(f)` that moves `envelope` up by
/// `scale`, within the gain limits. A bin where the envelope is zero keeps its
/// level.
fn warp_gains(envelope: &[f32], scale: f32, gains: &mut [f32]) {
    for (k, gain) in gains.iter_mut().enumerate() {
        let here = envelope[k];
        *gain = if here > 0.0 {
            (envelope_at(envelope, k as f64 / scale as f64) / here).clamp(MIN_GAIN, MAX_GAIN)
        } else {
            1.0
        };
    }
}

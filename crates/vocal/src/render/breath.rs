//! Breath: noise with the formants of the voice, mixed in place of the voice.
//!
//! A whisper is the same vocal tract driven by turbulent noise instead of the
//! vibrating folds, and a breathy voice mixes the two (Klatt and Klatt 1990).
//! The render builds that noise from the voice itself, frame by frame:
//!
//! 1. The spectral envelope of the voice in the frame is read at its
//!    harmonics. The voice here has already been moved, so the envelope
//!    carries the shifted formants.
//! 2. A frame of white noise is filtered by that envelope and scaled to the
//!    power of the voice in the same frame, so the noise follows the voice's
//!    level.
//! 3. The frames are joined by weighted overlap-add, which is smooth across
//!    frames.
//!
//! The voice and the noise are then mixed with `cos(pi/2 * breath)` and
//! `sin(pi/2 * breath)`. The two are uncorrelated and have the same power, so
//! the loudness stays the same while the harmonics-to-noise ratio falls. At
//! breath 1 only the noise is left, which is a whisper.
//!
//! The noise comes from a fixed seed, and every channel gets the same noise, so
//! the same input always gives the same output and a stereo image holds. The
//! loudest channel is the reference. In a frame where another channel is in
//! opposite phase to the reference, that channel gets the noise in opposite
//! phase too. A channel changes its sign only when it is clearly on the other
//! side, so the sign does not flicker from frame to frame, and the overlap of
//! the frames makes a change smooth.

use rustfft::num_complex::Complex;

use super::controls::Controls;
use super::spectral::{harmonic_envelope, Frames};

/// Seed of the noise.
const NOISE_SEED: u64 = 0x0B12_EA7D_5EED_0001;

/// Mix breath into every channel, by the breath of each sample scaled by
/// `voiced`.
pub(super) fn add_breath(channels: &mut [Vec<f32>], controls: &Controls, voiced: &[f32], sample_rate: u32) {
    if !controls.has_breath() {
        return;
    }
    let length = voiced.len();
    let amount: Vec<f32> = (0..length).map(|n| controls.breath(n as f64) * voiced[n]).collect();
    if amount.iter().all(|&a| a <= 0.0) {
        return;
    }

    let frames = Frames::cached(sample_rate);
    let mut generator = Noise::new(NOISE_SEED);
    let noise: Vec<f32> = (0..length).map(|_| generator.sample()).collect();
    let mut voice = vec![Complex::new(0.0f32, 0.0); frames.size];
    let mut shaped = vec![Complex::new(0.0f32, 0.0); frames.size];
    let mut scratch = frames.make_scratch();

    let multi = channels.len() > 1;
    let reference = if multi { loudest(channels).clone() } else { Vec::new() };
    let mut reference_frame = if multi {
        vec![Complex::new(0.0f32, 0.0); frames.size]
    } else {
        Vec::new()
    };
    let inv_size = 1.0 / frames.size as f32;
    for channel in channels.iter_mut() {
        let mut breath = vec![0.0f32; length];
        let mut polarity = 1.0f32;
        for start in frames.starts(length) {
            let covered = frames.covered(start, length);
            if covered.is_empty() || amount[covered].iter().all(|&a| a <= 0.0) {
                continue;
            }
            let f0 = frames.target_f0(controls, start);
            if f0 <= 0.0 {
                continue;
            }
            frames.read(channel, start, &mut voice);
            let voice_power: f32 = voice.iter().map(|c| c.re * c.re).sum();
            if voice_power <= 0.0 {
                continue;
            }
            if multi {
                // How this channel moves with the reference in this frame, from
                // -1 (opposite) to 1 (together). The sign of the noise follows it,
                // and it only changes once the channel is clearly on the other side.
                frames.read(&reference, start, &mut reference_frame);
                let together: f32 = voice.iter().zip(&reference_frame).map(|(own, other)| own.re * other.re).sum();
                let reference_power: f32 = reference_frame.iter().map(|c| c.re * c.re).sum();
                let correlation = together / (voice_power * reference_power).sqrt().max(f32::MIN_POSITIVE);
                if correlation < -POLARITY_SWITCH {
                    polarity = -1.0;
                } else if correlation > POLARITY_SWITCH {
                    polarity = 1.0;
                }
            }
            frames.forward_with_scratch(&mut voice, &mut scratch);
            let envelope = harmonic_envelope(&voice, f0, sample_rate);

            frames.read(&noise, start, &mut shaped);
            frames.forward_with_scratch(&mut shaped, &mut scratch);
            let half = frames.size / 2;
            shaped[0] *= envelope[0];
            for k in 1..half {
                let g = envelope[k];
                shaped[k] *= g;
                shaped[frames.size - k] *= g;
            }
            shaped[half] *= envelope[half];
            // Since the noise frame was windowed before filtering, the power of
            // its spectrum compares with the power of the windowed voice frame.
            let noise_power: f32 = shaped.iter().map(|c| c.norm_sqr()).sum::<f32>() * inv_size;
            if noise_power <= 0.0 {
                continue;
            }
            frames.add_back_with_scratch(
                &mut shaped,
                &mut scratch,
                start,
                &mut breath,
                polarity * (voice_power / noise_power).sqrt(),
            );
        }

        for ((sample, &noise), &a) in channel.iter_mut().zip(&breath).zip(&amount) {
            if a > 0.0 {
                let (s, c) = (std::f32::consts::FRAC_PI_2 * a).sin_cos();
                *sample = *sample * c + noise * s;
            }
        }
    }
}

/// How far from zero the correlation of a channel with the reference must be
/// before the channel's noise takes that sign.
const POLARITY_SWITCH: f32 = 0.5;

/// The channel with the most energy.
fn loudest(channels: &[Vec<f32>]) -> &Vec<f32> {
    let energy = |channel: &Vec<f32>| channel.iter().map(|&sample| f64::from(sample) * f64::from(sample)).sum::<f64>();
    channels
        .iter()
        .max_by(|a, b| energy(a).total_cmp(&energy(b)))
        .expect("breath is added to at least one channel")
}

/// White noise in `-1.0..1.0` from a fixed seed (xorshift64*).
struct Noise(u64);

impl Noise {
    fn new(seed: u64) -> Self {
        Self(seed.max(1))
    }

    /// The next sample of the noise.
    fn sample(&mut self) -> f32 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        let bits = self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 40;
        bits as f32 / (1u64 << 23) as f32 - 1.0
    }
}

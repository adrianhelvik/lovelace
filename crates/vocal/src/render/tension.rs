//! Tension: a spectral tilt.
//!
//! A pressed voice closes the glottis faster and puts more energy in the high
//! harmonics. A soft voice does the opposite. The glottal model behind this is
//! the `Rd` parameter of the LF model (Fant 1995, Degottex 2010), and the cheap
//! stand-in is a tilt of the spectrum.
//!
//! The tilt is `tension * TILT_DB_PER_OCTAVE` dB per octave between
//! [`LOWEST_HZ`] and [`HIGHEST_HZ`], turning at [`PIVOT_HZ`], and flat outside
//! that range. At tension 1 that is +6 dB at 4 kHz and above, and -6 dB at
//! 250 Hz and below. Tension -1 is the mirror image.
//!
//! The tilt is a gain on every bin of the short-time spectrum, with the frames
//! of [`super::spectral`], so its shape is exactly the one above. Each frame
//! takes the tension at its middle, and overlap-add blends neighbouring
//! frames, so a tension that moves, or jumps from frame to frame, does not
//! click. Only the change is added back, and a frame at tension 0 adds
//! nothing.
//!
//! The tilt applies to voiced and unvoiced sound alike, since a consonant
//! between two pressed vowels belongs to the same voice. After the tilt, the
//! render matches the level again, so tension changes the colour and not the
//! loudness.

use rustfft::num_complex::Complex;

use super::controls::Controls;
use super::spectral::{scale_bins, Frames};

/// Tilt at tension 1, in dB per octave.
const TILT_DB_PER_OCTAVE: f64 = 3.0;

/// The tilt rises from here to [`HIGHEST_HZ`] and is flat outside.
const LOWEST_HZ: f64 = 250.0;
const HIGHEST_HZ: f64 = 4000.0;

/// The frequency whose level the tilt leaves alone.
const PIVOT_HZ: f64 = 1000.0;

/// Tilt every channel by the tension at the middle of each frame.
pub(super) fn apply_tilt(channels: &mut [Vec<f32>], controls: &Controls, sample_rate: u32) {
    if !controls.has_tension() {
        return;
    }
    let length = channels.first().map_or(0, Vec::len);
    let frames = Frames::cached(sample_rate);
    let bins = frames.size / 2 + 1;
    let bin_hz = sample_rate as f64 / frames.size as f64;
    let tilt_ln: Vec<f64> = (0..bins)
        .map(|k| tilt_db_at_tension_one(k as f64 * bin_hz) * (std::f64::consts::LN_10 / 20.0))
        .collect();
    let low_end = ((LOWEST_HZ / bin_hz).floor() as usize + 1).min(bins);
    let high_start = ((HIGHEST_HZ / bin_hz).ceil() as usize).min(bins);
    let low_ln = tilt_db_at_tension_one(LOWEST_HZ) * (std::f64::consts::LN_10 / 20.0);
    let high_ln = tilt_db_at_tension_one(HIGHEST_HZ) * (std::f64::consts::LN_10 / 20.0);
    let mut spectrum = vec![Complex::new(0.0f32, 0.0); frames.size];
    let mut scratch = frames.make_scratch();
    let mut gains = vec![0.0f32; bins];

    for channel in channels.iter_mut() {
        let mut change = vec![0.0f32; length];
        for start in frames.starts(length) {
            let tension = controls.tension(start as f64 + 0.5 * frames.size as f64) as f64;
            if tension == 0.0 || frames.covered(start, length).is_empty() {
                continue;
            }
            let low_gain = ((tension * low_ln).exp() - 1.0) as f32;
            gains[..low_end].fill(low_gain);
            for k in low_end..high_start {
                gains[k] = ((tension * tilt_ln[k]).exp() - 1.0) as f32;
            }
            if high_start < bins {
                let high_gain = ((tension * high_ln).exp() - 1.0) as f32;
                gains[high_start..].fill(high_gain);
            }
            frames.read(channel, start, &mut spectrum);
            frames.forward_with_scratch(&mut spectrum, &mut scratch);
            scale_bins(&mut spectrum, &gains);
            frames.add_back_with_scratch(&mut spectrum, &mut scratch, start, &mut change, 1.0);
        }
        for (sample, delta) in channel.iter_mut().zip(&change) {
            *sample += delta;
        }
    }
}

/// The tilt at tension 1 at `hz`, in dB.
fn tilt_db_at_tension_one(hz: f64) -> f64 {
    TILT_DB_PER_OCTAVE * (hz.clamp(LOWEST_HZ, HIGHEST_HZ) / PIVOT_HZ).log2()
}

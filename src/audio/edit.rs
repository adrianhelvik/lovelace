//! Non-destructive clip editing for sample data: the operations that turn a
//! raw recorded take into a usable musical clip.
//!
//! Where [`crate::audio::warp`] changes a sample's *time and pitch*, this module
//! changes its *extent and level*. Together they cover the full "raw take →
//! clip" pipeline a producer runs on a vocal bounced out of GarageBand:
//!
//! ```text
//! normalize(fade(trim(file("take1.wav"), 2.5, 6.0), 0.02, 0.1))
//! //        └ level  └ edges      └ the good phrase, cut from a long take
//! ```
//!
//! Every function here is pure: it takes a [`SampleData`] and returns a new one,
//! so the operations compose freely and chain with `stretch`/`pitch`.
//!
//! ## Algorithms
//!
//! - **Fade** uses an *equal-power* (constant-power) curve — gain `sin(½π·t)` on
//!   the way in, `cos(½π·t)` on the way out. Squared, the two halves of a
//!   crossfade sum to unity power, so a fade sounds like an even change in
//!   loudness rather than the dip a linear-amplitude ramp gives at its midpoint.
//!   This is the standard fade/crossfade shape in Reiss & McPherson, *Audio
//!   Effects: Theory, Implementation and Application* (CRC Press, 2014), §2, and
//!   the constant-power panning/crossfade derivation in J. O. Smith,
//!   <https://ccrma.stanford.edu/~jos/>.
//!
//! - **Normalize** is peak normalization: scale so the largest-magnitude sample
//!   reaches full scale (1.0 = 0 dBFS). It changes level, never shape, so it is
//!   click-free and reversible up to the scale factor.
//!
//! - **Gain** applies a fixed factor `10^(dB/20)` (the amplitude-ratio
//!   definition of the decibel). Unlike a bare multiply in the language — which
//!   does not scale amplitude — this is unambiguous level control.

use crate::audio::sample::SampleData;

/// Decibel gain is clamped to this range so an absurd request can't produce a
/// non-finite factor or a silently-denormal buffer. ±0 dB is unity; the lower
/// bound is effectively silence, the upper a generous +40 dB (×100) of boost.
const MIN_GAIN_DB: f64 = -120.0;
const MAX_GAIN_DB: f64 = 40.0;

/// Return the region `[start_sec, end_sec)` of `sample` as a new clip.
///
/// This is the foundation of an audio clip: selecting the part of a take you
/// actually want. Bounds are clamped to the sample — a negative start becomes
/// 0, an end past the buffer becomes the buffer end — and an empty or inverted
/// range yields an empty clip rather than an error, so it stays safe to drive
/// from a UI drag.
pub fn trim(sample: &SampleData, start_sec: f64, end_sec: f64) -> SampleData {
    let channels = sample.channels.max(1) as usize;
    let sr = sample.sample_rate as f64;
    let total = sample.length_samples;

    // Seconds → frame indices, clamped to [0, total] with start <= end.
    let start = ((start_sec.max(0.0) * sr).round() as usize).min(total);
    let end = ((end_sec.max(0.0) * sr).round() as usize).clamp(start, total);
    let frames = end - start;

    let mut buffer = Vec::with_capacity(frames * channels);
    buffer.extend_from_slice(&sample.buffer[start * channels..end * channels]);

    SampleData {
        buffer,
        channels: sample.channels,
        sample_rate: sample.sample_rate,
        length_samples: frames,
    }
}

/// Apply an equal-power fade-in over the first `fade_in_sec` and a fade-out over
/// the last `fade_out_sec`. Edge fades remove the click you otherwise get when a
/// clip starts or ends mid-waveform — essential for comped vocal phrases.
///
/// Each fade is clamped to the clip length. If the two regions overlap (the
/// clip is shorter than `fade_in_sec + fade_out_sec`) their gains simply
/// multiply, producing a smooth bell rather than a discontinuity.
pub fn fade(sample: &SampleData, fade_in_sec: f64, fade_out_sec: f64) -> SampleData {
    let channels = sample.channels.max(1) as usize;
    let sr = sample.sample_rate as f64;
    let total = sample.length_samples;
    if total == 0 {
        return sample.clone();
    }

    let in_frames = ((fade_in_sec.max(0.0) * sr).round() as usize).min(total);
    let out_frames = ((fade_out_sec.max(0.0) * sr).round() as usize).min(total);

    let mut buffer = sample.buffer.clone();
    let half_pi = std::f64::consts::FRAC_PI_2;

    for frame in 0..total {
        // Equal-power gain: sin ramp in, cos ramp out, multiplied where they meet.
        let mut g = 1.0f64;
        if in_frames > 0 && frame < in_frames {
            let t = (frame as f64 + 0.5) / in_frames as f64;
            g *= (t * half_pi).sin();
        }
        if out_frames > 0 && frame >= total - out_frames {
            let pos = frame - (total - out_frames);
            let t = (pos as f64 + 0.5) / out_frames as f64;
            g *= ((1.0 - t) * half_pi).sin();
        }
        if g < 1.0 {
            let base = frame * channels;
            for ch in 0..channels {
                buffer[base + ch] = (buffer[base + ch] as f64 * g) as f32;
            }
        }
    }

    SampleData {
        buffer,
        channels: sample.channels,
        sample_rate: sample.sample_rate,
        length_samples: total,
    }
}

/// Peak-normalize so the loudest sample reaches full scale (0 dBFS). A silent
/// clip is returned unchanged (there is no peak to scale to).
pub fn normalize(sample: &SampleData) -> SampleData {
    let peak = sample
        .buffer
        .iter()
        .fold(0.0f32, |m, &s| m.max(s.abs()));

    if peak <= 0.0 || (peak - 1.0).abs() < 1e-9 {
        return sample.clone();
    }

    let scale = 1.0 / peak;
    let buffer = sample.buffer.iter().map(|&s| s * scale).collect();

    SampleData {
        buffer,
        channels: sample.channels,
        sample_rate: sample.sample_rate,
        length_samples: sample.length_samples,
    }
}

/// Apply a fixed gain in decibels (`+6` ≈ ×2, `-6` ≈ ×0.5). The result is not
/// clamped to [-1, 1]: boosting past full scale is the caller's call, exactly as
/// turning up a fader is. The dB value itself is clamped to a sane finite range.
pub fn gain(sample: &SampleData, db: f64) -> SampleData {
    let db = db.clamp(MIN_GAIN_DB, MAX_GAIN_DB);
    if db.abs() < 1e-9 {
        return sample.clone();
    }
    let factor = 10f64.powf(db / 20.0);
    let buffer = sample
        .buffer
        .iter()
        .map(|&s| (s as f64 * factor) as f32)
        .collect();

    SampleData {
        buffer,
        channels: sample.channels,
        sample_rate: sample.sample_rate,
        length_samples: sample.length_samples,
    }
}

/// Reverse the clip in time, preserving channel interleaving — reverse swells,
/// reverse cymbals, the backwards-vocal lead-in. Frames play last-to-first; the
/// left/right ordering within each frame is untouched.
pub fn reverse(sample: &SampleData) -> SampleData {
    let channels = sample.channels.max(1) as usize;
    let total = sample.length_samples;
    let used = total * channels;
    let mut buffer = vec![0.0f32; sample.buffer.len()];

    let backwards = sample.buffer[..used].chunks_exact(channels).rev();
    for (to, from) in buffer[..used].chunks_exact_mut(channels).zip(backwards) {
        to.copy_from_slice(from);
    }

    SampleData {
        buffer,
        channels: sample.channels,
        sample_rate: sample.sample_rate,
        length_samples: total,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A ramp 0,1,2,…,n-1 (mono) makes positional bugs obvious.
    fn ramp(n: usize, sr: u32) -> SampleData {
        SampleData {
            buffer: (0..n).map(|i| i as f32).collect(),
            channels: 1,
            sample_rate: sr,
            length_samples: n,
        }
    }

    #[test]
    fn trim_extracts_the_requested_window() {
        // 10 frames at 10 Hz → 1 frame = 0.1 s. Want frames [3, 7).
        let s = ramp(10, 10);
        let out = trim(&s, 0.3, 0.7);
        assert_eq!(out.length_samples, 4);
        assert_eq!(out.buffer, vec![3.0, 4.0, 5.0, 6.0]);
        assert_eq!(out.sample_rate, 10);
    }

    #[test]
    fn trim_clamps_out_of_range_and_inverted() {
        let s = ramp(10, 10);
        // End past the buffer is clamped to the end.
        let tail = trim(&s, 0.8, 99.0);
        assert_eq!(tail.buffer, vec![8.0, 9.0]);
        // Inverted range yields an empty clip, not a panic.
        let empty = trim(&s, 0.7, 0.3);
        assert_eq!(empty.length_samples, 0);
        assert!(empty.buffer.is_empty());
    }

    #[test]
    fn trim_preserves_stereo_frame_alignment() {
        // Interleaved L,R = (0,100),(1,101),(2,102),(3,103).
        let s = SampleData {
            buffer: vec![0.0, 100.0, 1.0, 101.0, 2.0, 102.0, 3.0, 103.0],
            channels: 2,
            sample_rate: 4,
            length_samples: 4,
        };
        let out = trim(&s, 0.25, 0.75); // frames [1, 3)
        assert_eq!(out.channels, 2);
        assert_eq!(out.buffer, vec![1.0, 101.0, 2.0, 102.0]);
    }

    #[test]
    fn fade_silences_edges_and_keeps_the_middle() {
        // 100 frames of constant 1.0 at 100 Hz → 0.1 s fades = 10 frames each.
        let s = SampleData {
            buffer: vec![1.0; 100],
            channels: 1,
            sample_rate: 100,
            length_samples: 100,
        };
        let out = fade(&s, 0.1, 0.1);
        // First and last frames are heavily attenuated...
        assert!(out.buffer[0] < 0.1, "fade-in start should be quiet: {}", out.buffer[0]);
        assert!(out.buffer[99] < 0.1, "fade-out end should be quiet: {}", out.buffer[99]);
        // ...the middle is untouched...
        assert!((out.buffer[50] - 1.0).abs() < 1e-6);
        // ...and the ramp is monotonic into the body.
        assert!(out.buffer[0] < out.buffer[5] && out.buffer[5] < out.buffer[9]);
    }

    #[test]
    fn fade_is_equal_power_at_the_midpoint() {
        // A long fade-in: at its half-way frame the gain should be ~sin(π/4)=0.707,
        // the equal-power point — not 0.5 as a linear ramp would give.
        let s = SampleData {
            buffer: vec![1.0; 1000],
            channels: 1,
            sample_rate: 1000,
            length_samples: 1000,
        };
        let out = fade(&s, 1.0, 0.0); // whole-buffer fade-in
        let mid = out.buffer[500];
        assert!((mid - 0.707).abs() < 0.02, "expected ~0.707 at midpoint, got {mid}");
    }

    #[test]
    fn normalize_scales_peak_to_full_scale() {
        let s = SampleData {
            buffer: vec![0.0, 0.25, -0.5, 0.1],
            channels: 1,
            sample_rate: 44100,
            length_samples: 4,
        };
        let out = normalize(&s);
        // Peak was 0.5 → scale ×2.
        assert!((out.buffer[2] - -1.0).abs() < 1e-6);
        assert!((out.buffer[1] - 0.5).abs() < 1e-6);
    }

    #[test]
    fn normalize_leaves_silence_alone() {
        let s = SampleData {
            buffer: vec![0.0; 8],
            channels: 1,
            sample_rate: 44100,
            length_samples: 8,
        };
        let out = normalize(&s);
        assert_eq!(out.buffer, s.buffer);
    }

    #[test]
    fn gain_db_matches_the_amplitude_ratio() {
        let s = SampleData {
            buffer: vec![0.5; 4],
            channels: 1,
            sample_rate: 44100,
            length_samples: 4,
        };
        // +6.0206 dB is exactly ×2.
        let up = gain(&s, 20.0 * (2.0f64).log10());
        assert!((up.buffer[0] - 1.0).abs() < 1e-4, "got {}", up.buffer[0]);
        // -6.0206 dB is ×0.5.
        let down = gain(&s, -20.0 * (2.0f64).log10());
        assert!((down.buffer[0] - 0.25).abs() < 1e-4, "got {}", down.buffer[0]);
        // 0 dB is a no-op.
        assert_eq!(gain(&s, 0.0).buffer, s.buffer);
    }

    #[test]
    fn reverse_flips_frames_and_preserves_channels() {
        // Stereo L,R = (0,100),(1,101),(2,102) → reversed (2,102),(1,101),(0,100).
        let s = SampleData {
            buffer: vec![0.0, 100.0, 1.0, 101.0, 2.0, 102.0],
            channels: 2,
            sample_rate: 4,
            length_samples: 3,
        };
        let out = reverse(&s);
        assert_eq!(out.buffer, vec![2.0, 102.0, 1.0, 101.0, 0.0, 100.0]);
        assert_eq!(out.channels, 2);
        // Reversing twice is the identity.
        assert_eq!(reverse(&out).buffer, s.buffer);
    }

    #[test]
    fn edits_compose_into_a_clip_pipeline() {
        // The canonical "raw take → clip" chain shouldn't panic and should land
        // at the expected length: trim 0.2 s out of a 1 s take.
        let s = ramp(1000, 1000); // 1 s at 1 kHz
        let clip = normalize(&fade(&trim(&s, 0.4, 0.6), 0.01, 0.01));
        assert_eq!(clip.length_samples, 200);
        // Normalized: peak at full scale.
        let peak = clip.buffer.iter().fold(0.0f32, |m, &x| m.max(x.abs()));
        assert!((peak - 1.0).abs() < 1e-6, "expected normalized peak, got {peak}");
        // Faded: the first sample is quieter than the body.
        assert!(clip.buffer[0].abs() < clip.buffer[100].abs());
    }
}

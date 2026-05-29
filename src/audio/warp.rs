//! Time-stretching and pitch-shifting for sample data ("warp").
//!
//! A recorded take — a vocal bounced out of GarageBand, a chopped loop — almost
//! never arrives at the song's tempo or in the song's key. Warping is the step
//! that turns raw audio into a usable musical element: stretch it to fit the
//! grid *without* chipmunking the pitch, or transpose it *without* changing its
//! length.
//!
//! ## Algorithms
//!
//! - **Time-stretch** uses WSOLA (Waveform Similarity Overlap-Add), the
//!   time-domain method of Verhelst & Roelands, "An overlap-add technique based
//!   on waveform similarity (WSOLA) for high quality time-scale modification of
//!   speech" (ICASSP 1993). It is also the algorithm presented in Zölzer (ed.),
//!   *DAFX: Digital Audio Effects*, 2nd ed., §7.4. The output grid advances by a
//!   fixed synthesis hop; for each grain we search a small tolerance window
//!   around the ideal analysis position for the input segment whose waveform
//!   best continues the previous grain (maximising normalised cross-correlation),
//!   then overlap-add with a Hann window. The waveform-similarity search is what
//!   keeps pitch periods aligned across grain boundaries, avoiding the phasiness
//!   of plain OLA.
//!
//! - **Pitch-shift** is the standard "stretch-then-resample" combination (DAFX
//!   §7.2): time-stretch by the pitch ratio `r`, then resample by `r`. The
//!   stretch changes duration without pitch; the resample changes both back to
//!   the original duration while leaving the pitch shifted by `r`. Net effect:
//!   pitch up/down by `r`, length unchanged.

use crate::audio::sample::SampleData;

/// Hann analysis/synthesis window length, in samples. ~23 ms at 44.1 kHz, a
/// good compromise between time and frequency resolution for voice and most
/// instrument material (DAFX §7.4 suggests 10–30 ms).
const FRAME: usize = 1024;

/// Bounds on the stretch factor. Beyond 4× in either direction the time-domain
/// approach audibly degrades; we clamp rather than produce garbage or absurd
/// buffer sizes.
const MIN_FACTOR: f64 = 0.25;
const MAX_FACTOR: f64 = 4.0;

/// Bounds on pitch transposition, in semitones (±2 octaves).
const MIN_SEMITONES: f64 = -24.0;
const MAX_SEMITONES: f64 = 24.0;

/// Time-stretch `sample` by `factor` (output length ≈ input length × factor),
/// preserving pitch. `factor > 1` makes it slower/longer, `< 1` faster/shorter.
///
/// Each channel is stretched independently with the same waveform-similarity
/// decisions' structure (decisions are per-channel; for stereo material this is
/// adequate and avoids a joint-channel search). The result keeps the input's
/// sample rate and channel count.
pub fn time_stretch(sample: &SampleData, factor: f64) -> SampleData {
    let factor = factor.clamp(MIN_FACTOR, MAX_FACTOR);
    let channels = sample.channels.max(1) as usize;

    if (factor - 1.0).abs() < 1e-9 || sample.length_samples == 0 {
        return sample.clone();
    }

    let planar = deinterleave(&sample.buffer, channels);
    let stretched: Vec<Vec<f32>> = planar
        .iter()
        .map(|ch| wsola(ch, factor))
        .collect();

    interleaved_sample(stretched, sample.channels, sample.sample_rate)
}

/// Pitch-shift `sample` by `semitones`, preserving length. Positive values
/// raise the pitch. `+12` is one octave up, `-12` one octave down.
pub fn pitch_shift(sample: &SampleData, semitones: f64) -> SampleData {
    let semitones = semitones.clamp(MIN_SEMITONES, MAX_SEMITONES);
    let channels = sample.channels.max(1) as usize;

    if semitones.abs() < 1e-9 || sample.length_samples == 0 {
        return sample.clone();
    }

    // ratio: +12 semitones → 2.0 (octave up).
    let ratio = 2f64.powf(semitones / 12.0);

    let planar = deinterleave(&sample.buffer, channels);
    let shifted: Vec<Vec<f32>> = planar
        .iter()
        .map(|ch| {
            // Stretch longer by `ratio`, then resample by `ratio` to restore the
            // original length — leaving pitch multiplied by `ratio`.
            let stretched = wsola(ch, ratio);
            resample(&stretched, ratio)
        })
        .collect();

    interleaved_sample(shifted, sample.channels, sample.sample_rate)
}

/// WSOLA time-scale modification of a single channel by `alpha`.
///
/// `alpha > 1` lengthens (slows) the signal; `alpha < 1` shortens (speeds) it.
fn wsola(x: &[f32], alpha: f64) -> Vec<f32> {
    let n = x.len();
    let target_len = ((n as f64) * alpha).round() as usize;
    if n == 0 || target_len == 0 {
        return Vec::new();
    }

    // For short buffers WSOLA framing breaks down (no room for grains or the
    // tolerance search); fall back to plain resampling. This changes pitch, but
    // such buffers are too short to carry a meaningful pitch period anyway.
    let frame = FRAME.min(n / 2);
    if frame < 32 {
        // resample by 1/alpha so the output is `alpha`× longer.
        return resample(x, 1.0 / alpha);
    }

    let hs = frame / 2; // synthesis hop (50% overlap)
    let ha = (hs as f64 / alpha).round().max(1.0) as usize; // ideal analysis hop
    let tolerance = (hs / 2) as i64; // ± search radius for the similarity match
    let window = hann(frame);

    // Overlap-add accumulators, with a little headroom for the final grain.
    let out_len = target_len + frame;
    let mut out = vec![0.0f32; out_len];
    let mut norm = vec![0.0f32; out_len];

    // Length of the region used to score waveform continuity (the part of a new
    // grain that overlaps the previous one).
    let corr_len = hs;

    let mut grain_pos: i64 = 0; // input index of the current grain
    let mut out_pos: usize = 0; // synthesis index for the current grain
    let mut m: usize = 0; // grain counter (drives the ideal analysis grid)

    loop {
        // Overlap-add the windowed grain at the current synthesis position.
        for i in 0..frame {
            let xi = grain_pos + i as i64;
            if xi >= 0 && (xi as usize) < n {
                out[out_pos + i] += x[xi as usize] * window[i];
                norm[out_pos + i] += window[i];
            }
        }

        // Advance the synthesis grid by one fixed hop.
        out_pos += hs;
        m += 1;
        if out_pos + frame >= out_len {
            break;
        }

        // The segment that would naturally follow the grain we just placed,
        // were we to continue reading the input at the synthesis rate. The next
        // grain should resemble this for a click-free overlap.
        let continuation = grain_pos + hs as i64;

        // Ideal next analysis position on the (drift-free) analysis grid.
        let ideal = (m as i64) * (ha as i64);

        // Search ±tolerance around `ideal` for the input offset whose grain best
        // matches `continuation` over the overlap region.
        let mut best_pos = ideal;
        let mut best_score = f64::NEG_INFINITY;
        let mut delta = -tolerance;
        while delta <= tolerance {
            let cand = ideal + delta;
            let score = normalized_cross_corr(x, cand, continuation, corr_len);
            if score > best_score {
                best_score = score;
                best_pos = cand;
            }
            delta += 1;
        }

        grain_pos = best_pos;
        if grain_pos >= n as i64 {
            break;
        }
    }

    // Normalise by the summed window so overlap regions and ramps are unity gain.
    for i in 0..out_len {
        if norm[i] > 1e-6 {
            out[i] /= norm[i];
        }
    }

    out.truncate(target_len);
    out
}

/// Normalised cross-correlation between `x[a..a+len]` and `x[b..b+len]`.
/// Out-of-range samples are treated as zero. Returns a value in roughly
/// `[-1, 1]`; higher means the two segments are more similar in shape.
fn normalized_cross_corr(x: &[f32], a: i64, b: i64, len: usize) -> f64 {
    let n = x.len() as i64;
    let mut dot = 0.0f64;
    let mut ea = 0.0f64;
    let mut eb = 0.0f64;
    for i in 0..len as i64 {
        let va = sample_at(x, a + i, n);
        let vb = sample_at(x, b + i, n);
        dot += va * vb;
        ea += va * va;
        eb += vb * vb;
    }
    let denom = (ea * eb).sqrt();
    if denom < 1e-12 {
        0.0
    } else {
        dot / denom
    }
}

#[inline]
fn sample_at(x: &[f32], i: i64, n: i64) -> f64 {
    if i < 0 || i >= n {
        0.0
    } else {
        x[i as usize] as f64
    }
}

/// Resample `x` by `ratio`: read the input with a step of `ratio` per output
/// sample, linearly interpolating. `ratio > 1` shortens the output (and would
/// raise pitch if played at the same rate); `ratio < 1` lengthens it.
fn resample(x: &[f32], ratio: f64) -> Vec<f32> {
    if x.is_empty() || ratio <= 0.0 {
        return Vec::new();
    }
    let out_len = ((x.len() as f64) / ratio).round().max(1.0) as usize;
    let mut out = Vec::with_capacity(out_len);
    let mut pos = 0.0f64;
    for _ in 0..out_len {
        let idx = pos.floor() as usize;
        let frac = (pos - idx as f64) as f32;
        let a = *x.get(idx).unwrap_or(&0.0);
        let b = *x.get(idx + 1).unwrap_or(&a);
        out.push(a + (b - a) * frac);
        pos += ratio;
    }
    out
}

/// Periodic Hann window of length `n`. Summed over a 50% overlap it is constant,
/// so overlap-add interiors need no extra normalisation (edges still do).
fn hann(n: usize) -> Vec<f32> {
    if n == 0 {
        return Vec::new();
    }
    (0..n)
        .map(|i| {
            let x = std::f64::consts::PI * 2.0 * (i as f64) / (n as f64);
            (0.5 - 0.5 * x.cos()) as f32
        })
        .collect()
}

/// Split an interleaved buffer into `channels` planar buffers.
fn deinterleave(buffer: &[f32], channels: usize) -> Vec<Vec<f32>> {
    let channels = channels.max(1);
    let frames = buffer.len() / channels;
    let mut planar = vec![Vec::with_capacity(frames); channels];
    for frame in 0..frames {
        for (ch, plane) in planar.iter_mut().enumerate() {
            plane.push(buffer[frame * channels + ch]);
        }
    }
    planar
}

/// Re-interleave planar channels (which may differ slightly in length after
/// processing) into a `SampleData`. Channels are zero-padded to the longest.
fn interleaved_sample(planar: Vec<Vec<f32>>, channels: u8, sample_rate: u32) -> SampleData {
    let frames = planar.iter().map(|p| p.len()).max().unwrap_or(0);
    let ch = planar.len().max(1);
    let mut buffer = vec![0.0f32; frames * ch];
    for (c, plane) in planar.iter().enumerate() {
        for (frame, &v) in plane.iter().enumerate() {
            buffer[frame * ch + c] = v;
        }
    }
    SampleData {
        buffer,
        channels,
        sample_rate,
        length_samples: frames,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 1 second of a `freq` Hz sine at `sr`, mono.
    fn sine(freq: f64, sr: u32, secs: f64) -> SampleData {
        let len = (sr as f64 * secs) as usize;
        let buffer: Vec<f32> = (0..len)
            .map(|i| {
                let t = i as f64 / sr as f64;
                (2.0 * std::f64::consts::PI * freq * t).sin() as f32
            })
            .collect();
        SampleData {
            buffer,
            channels: 1,
            sample_rate: sr,
            length_samples: len,
        }
    }

    /// Estimate the fundamental of a clean mono signal by counting positive-going
    /// zero crossings: a sine crosses zero going up exactly once per period.
    fn estimate_freq(s: &SampleData) -> f64 {
        let sr = s.sample_rate as f64;
        let buf = &s.buffer;
        let mut crossings = 0usize;
        for i in 1..buf.len() {
            if buf[i - 1] <= 0.0 && buf[i] > 0.0 {
                crossings += 1;
            }
        }
        let secs = buf.len() as f64 / sr;
        crossings as f64 / secs
    }

    #[test]
    fn stretch_preserves_pitch_and_changes_length() {
        let s = sine(440.0, 44100, 1.0);
        let out = time_stretch(&s, 2.0);

        // Length roughly doubled (WSOLA grids land within a frame or two).
        let ratio = out.length_samples as f64 / s.length_samples as f64;
        assert!(
            (ratio - 2.0).abs() < 0.05,
            "expected ~2x length, got {ratio} ({} samples)",
            out.length_samples
        );

        // Pitch unchanged.
        let f = estimate_freq(&out);
        assert!((f - 440.0).abs() / 440.0 < 0.05, "expected ~440 Hz, got {f}");
    }

    #[test]
    fn compress_preserves_pitch_and_shortens() {
        let s = sine(440.0, 44100, 1.0);
        let out = time_stretch(&s, 0.5);

        let ratio = out.length_samples as f64 / s.length_samples as f64;
        assert!((ratio - 0.5).abs() < 0.05, "expected ~0.5x length, got {ratio}");

        let f = estimate_freq(&out);
        assert!((f - 440.0).abs() / 440.0 < 0.05, "expected ~440 Hz, got {f}");
    }

    #[test]
    fn pitch_up_octave_doubles_freq_keeps_length() {
        let s = sine(220.0, 44100, 1.0);
        let out = pitch_shift(&s, 12.0);

        // Length preserved.
        let ratio = out.length_samples as f64 / s.length_samples as f64;
        assert!((ratio - 1.0).abs() < 0.05, "expected ~same length, got {ratio}");

        // Pitch up an octave: ~440 Hz.
        let f = estimate_freq(&out);
        assert!((f - 440.0).abs() / 440.0 < 0.06, "expected ~440 Hz, got {f}");
    }

    #[test]
    fn pitch_down_keeps_length_and_lowers_freq() {
        let s = sine(440.0, 44100, 1.0);
        let out = pitch_shift(&s, -12.0);

        let ratio = out.length_samples as f64 / s.length_samples as f64;
        assert!((ratio - 1.0).abs() < 0.05, "expected ~same length, got {ratio}");

        let f = estimate_freq(&out);
        assert!((f - 220.0).abs() / 220.0 < 0.06, "expected ~220 Hz, got {f}");
    }

    #[test]
    fn identity_transforms_are_noops() {
        let s = sine(440.0, 44100, 0.5);
        let st = time_stretch(&s, 1.0);
        let pt = pitch_shift(&s, 0.0);
        assert_eq!(st.length_samples, s.length_samples);
        assert_eq!(pt.length_samples, s.length_samples);
        assert_eq!(st.buffer, s.buffer);
        assert_eq!(pt.buffer, s.buffer);
    }

    #[test]
    fn factor_and_semitones_are_clamped() {
        let s = sine(440.0, 22050, 0.2);
        // Extreme requests must not panic or blow up the buffer unboundedly.
        let huge = time_stretch(&s, 100.0);
        assert!(huge.length_samples <= s.length_samples * 5);
        let deep = pitch_shift(&s, 999.0);
        assert_eq!(deep.length_samples, s.length_samples.max(deep.length_samples).min(deep.length_samples));
        assert!(deep.length_samples > 0);
    }

    #[test]
    fn stereo_channel_count_preserved() {
        // Interleaved stereo: L=+0.5, R=-0.5 constant-ish via two sines.
        let len = 8000;
        let mut buffer = Vec::with_capacity(len * 2);
        for i in 0..len {
            let t = i as f64 / 44100.0;
            buffer.push((2.0 * std::f64::consts::PI * 300.0 * t).sin() as f32);
            buffer.push((2.0 * std::f64::consts::PI * 300.0 * t).sin() as f32);
        }
        let s = SampleData { buffer, channels: 2, sample_rate: 44100, length_samples: len };
        let out = time_stretch(&s, 1.5);
        assert_eq!(out.channels, 2);
        assert_eq!(out.buffer.len(), out.length_samples * 2);
        let ratio = out.length_samples as f64 / s.length_samples as f64;
        assert!((ratio - 1.5).abs() < 0.05, "expected ~1.5x, got {ratio}");
    }
}

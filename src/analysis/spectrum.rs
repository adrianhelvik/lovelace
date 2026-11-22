//! Long-term spectrum and what is read from it.
//!
//! [`Spectrum::of`] averages the spectrum over the whole buffer (Welch's
//! method): frames of about 0.74 s (32768 samples at 44.1 or 48 kHz) with a
//! Hann window, each overlapping the next by half. For each frequency bin it
//! keeps three values: the power of the left channel, the power of the right
//! channel, and the real part of their cross-spectrum. Every other measure in
//! this module comes from those three:
//!
//! - the tone of the mix uses the mean of the two channel powers, so sound
//!   that cancels between the channels still counts,
//! - mid and side power follow from `mid = (L + R) / 2` and `side = (L - R) / 2`,
//! - correlation in a band is the cross power over the root of the product
//!   of the two channel powers.
//!
//! Each bin holds a share of the mean square of the signal, so the bins sum
//! to the mean square of the whole buffer (Parseval). A bin covers the band
//! `[(k - 1/2)·df, (k + 1/2)·df]`, and a band edge that falls inside a bin
//! takes the matching fraction of that bin.

use rustfft::{num_complex::Complex, FftPlanner};
use serde::Serialize;

use super::{power_db, Audio, NamedRange, RANGES};

/// A long-term spectrum of one buffer. See the module docs.
#[derive(Clone, Debug)]
pub struct Spectrum {
    /// Width of one bin in hertz.
    pub df: f64,
    pub sample_rate: f64,
    /// Power of the left channel per bin, as a share of its mean square.
    pub ll: Vec<f64>,
    /// Power of the right channel per bin. Equal to `ll` for mono.
    pub rr: Vec<f64>,
    /// Real part of the cross-spectrum per bin.
    pub lr: Vec<f64>,
}

/// The powers of one frequency band, each a mean square.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BandPower {
    pub left: f64,
    pub right: f64,
    pub cross: f64,
}

impl BandPower {
    /// The mean of the two channel powers.
    pub fn channel_mean(&self) -> f64 {
        (self.left + self.right) / 2.0
    }

    /// Power of `mid = (L + R) / 2`.
    pub fn mid(&self) -> f64 {
        ((self.left + self.right + 2.0 * self.cross) / 4.0).max(0.0)
    }

    /// Power of `side = (L - R) / 2`.
    pub fn side(&self) -> f64 {
        ((self.left + self.right - 2.0 * self.cross) / 4.0).max(0.0)
    }

    /// Side power over mid power, in dB. `None` when the band is silent.
    /// Identical channels read minus infinity, which is `None` too, so a
    /// caller that needs a number uses [`BandPower::side_to_mid_db_floor`].
    pub fn side_to_mid_db(&self) -> Option<f64> {
        let (mid, side) = (self.mid(), self.side());
        if mid <= 0.0 && side <= 0.0 {
            return None;
        }
        Some(power_db(side) - power_db(mid)).filter(|v| v.is_finite())
    }

    /// Like [`BandPower::side_to_mid_db`], but identical channels read -120 dB
    /// and pure side reads +120 dB. `None` only for a silent band.
    pub fn side_to_mid_db_floor(&self) -> Option<f64> {
        let (mid, side) = (self.mid(), self.side());
        if mid <= 0.0 && side <= 0.0 {
            return None;
        }
        Some((power_db(side) - power_db(mid)).clamp(-120.0, 120.0))
    }

    /// Correlation of the channels in this band, from -1 to +1. `None` when
    /// either channel is silent.
    pub fn correlation(&self) -> Option<f64> {
        let denominator = (self.left * self.right).sqrt();
        (denominator > 0.0).then(|| (self.cross / denominator).clamp(-1.0, 1.0))
    }
}

/// Frame length of the long-term spectrum: the power of two nearest to 0.74 s.
fn frame_length(sample_rate: f64) -> usize {
    let wanted = sample_rate * 0.743;
    let mut n = 1024usize;
    while (n * 2) as f64 <= wanted * 1.5 {
        n *= 2;
    }
    n
}

fn hann(n: usize) -> Vec<f64> {
    (0..n)
        .map(|i| 0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / n as f64).cos())
        .collect()
}

/// Frame starts for a buffer of `frames` with frame length `n`: every half
/// frame, and one more frame that ends at the end of the buffer, so no
/// sample is left out.
fn frame_starts(frames: usize, n: usize) -> Vec<usize> {
    if frames <= n {
        return vec![0];
    }
    let hop = n / 2;
    let mut starts: Vec<usize> = (0..=(frames - n) / hop).map(|i| i * hop).collect();
    let last = frames - n;
    if *starts.last().unwrap() != last {
        starts.push(last);
    }
    starts
}

/// Per-frame spectra of `audio`: for every frame, the left, right and cross
/// powers per bin. `n` is the frame length. Used by [`Spectrum::of`] and by
/// [`frame_range_powers`].
struct Stft {
    n: usize,
    window: Vec<f64>,
    window_power: f64,
    fft: std::sync::Arc<dyn rustfft::Fft<f64>>,
    buffer: Vec<Complex<f64>>,
}

impl Stft {
    fn new(n: usize) -> Self {
        let window = hann(n);
        let window_power = window.iter().map(|w| w * w).sum::<f64>();
        Self { n, fft: FftPlanner::new().plan_fft_forward(n), window, window_power, buffer: vec![Complex::default(); n] }
    }

    /// Transforms the frame of `audio` that starts at `start`, padded with
    /// silence past the end, and calls `bin(k, left, right, cross)` for each
    /// bin from 0 to n/2. Left and right go through one complex FFT: left as
    /// the real part, right as the imaginary part.
    ///
    /// `coverage` corrects the scale of a frame that is longer than the
    /// buffer: it is the share of the window's power that lies on samples.
    fn frame(&mut self, audio: &Audio, start: usize, mut bin: impl FnMut(usize, f64, f64, f64)) {
        let n = self.n;
        let frames = audio.frames();
        let mut covered = 0.0;
        for i in 0..n {
            let at = start + i;
            let (l, r) = if at < frames { audio.frame(at) } else { (0.0, 0.0) };
            if at < frames {
                covered += self.window[i] * self.window[i];
            }
            self.buffer[i] = Complex::new(l as f64 * self.window[i], r as f64 * self.window[i]);
        }
        self.fft.process(&mut self.buffer);
        let scale = 1.0 / (n as f64 * covered.max(self.window_power * 1e-9));
        for k in 0..=n / 2 {
            let z = self.buffer[k];
            let zc = self.buffer[(n - k) % n].conj();
            // X_L = (Z[k] + conj Z[N-k]) / 2, X_R = (Z[k] - conj Z[N-k]) / 2i
            let xl = (z + zc) * 0.5;
            let xr = (z - zc) * Complex::new(0.0, -0.5);
            let one_sided = if k == 0 || k == n / 2 { 1.0 } else { 2.0 };
            let s = scale * one_sided;
            bin(k, xl.norm_sqr() * s, xr.norm_sqr() * s, (xl * xr.conj()).re * s);
        }
    }
}

impl Spectrum {
    /// The long-term spectrum of `audio`. See the module docs.
    pub fn of(audio: &Audio) -> Self {
        let n = frame_length(audio.sample_rate as f64);
        let mut stft = Stft::new(n);
        let bins = n / 2 + 1;
        let (mut ll, mut rr, mut lr) = (vec![0.0; bins], vec![0.0; bins], vec![0.0; bins]);
        let starts = frame_starts(audio.frames(), n);
        for &start in &starts {
            stft.frame(audio, start, |k, l, r, c| {
                ll[k] += l;
                rr[k] += r;
                lr[k] += c;
            });
        }
        let count = starts.len().max(1) as f64;
        for v in ll.iter_mut().chain(rr.iter_mut()).chain(lr.iter_mut()) {
            *v /= count;
        }
        Self { df: audio.sample_rate as f64 / n as f64, sample_rate: audio.sample_rate as f64, ll, rr, lr }
    }

    pub fn nyquist(&self) -> f64 {
        self.sample_rate / 2.0
    }

    /// The powers in `[low_hz, high_hz]`, with partial bins at the edges.
    pub fn band(&self, low_hz: f64, high_hz: f64) -> BandPower {
        let mut out = BandPower::default();
        let high_hz = high_hz.min(self.nyquist());
        if high_hz <= low_hz {
            return out;
        }
        let first = ((low_hz / self.df) - 0.5).floor().max(0.0) as usize;
        let last = (((high_hz / self.df) + 0.5).ceil() as usize).min(self.ll.len() - 1);
        for k in first..=last {
            let bin_low = (k as f64 - 0.5) * self.df;
            let bin_high = (k as f64 + 0.5) * self.df;
            let overlap = (bin_high.min(high_hz) - bin_low.max(low_hz)).max(0.0) / self.df;
            if overlap > 0.0 {
                out.left += self.ll[k] * overlap;
                out.right += self.rr[k] * overlap;
                out.cross += self.lr[k] * overlap;
            }
        }
        out
    }

    /// Power-weighted mean frequency of the channel-mean spectrum between
    /// 20 Hz and 20 kHz (or the Nyquist frequency).
    pub fn centroid_hz(&self) -> Option<f64> {
        let (mut num, mut den) = (0.0, 0.0);
        for k in 0..self.ll.len() {
            let f = k as f64 * self.df;
            if !(20.0..=20_000.0).contains(&f) {
                continue;
            }
            let p = (self.ll[k] + self.rr[k]) / 2.0;
            num += f * p;
            den += p;
        }
        (den > 0.0).then(|| num / den)
    }

    /// The bin with the most channel-mean power in `[low_hz, high_hz]`, and
    /// its frequency refined by fitting a parabola through the log power of
    /// it and its two neighbours.
    fn peak_in(&self, low_hz: f64, high_hz: f64) -> Option<(f64, f64)> {
        let power = |k: usize| (self.ll[k] + self.rr[k]) / 2.0;
        let first = (low_hz / self.df).ceil().max(1.0) as usize;
        let last = ((high_hz / self.df).floor() as usize).min(self.ll.len() - 2);
        let k = (first..=last).max_by(|&a, &b| power(a).total_cmp(&power(b)))?;
        let (a, b, c) = (power(k - 1).max(1e-30).ln(), power(k).max(1e-30).ln(), power(k + 1).max(1e-30).ln());
        let denominator = a - 2.0 * b + c;
        let shift = if denominator.abs() > 1e-12 { (0.5 * (a - c) / denominator).clamp(-0.5, 0.5) } else { 0.0 };
        Some(((k as f64 + shift) * self.df, power(k)))
    }
}

/// One band of a spectrum, with its level.
#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct BandLevel {
    /// Nominal centre frequency.
    pub center_hz: f64,
    pub low_hz: f64,
    pub high_hz: f64,
    /// 10·log10 of the band's mean square (mean of the two channels). A
    /// full-scale sine inside the band reads -3.01 dBFS.
    pub level_dbfs: Option<f64>,
    /// The band's power over the power of the whole spectrum from 20 Hz to
    /// 20 kHz, in dB.
    pub relative_db: Option<f64>,
}

/// One of the seven named ranges, with its level.
#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct RangeLevel {
    pub name: &'static str,
    pub low_hz: f64,
    pub high_hz: f64,
    /// As in [`BandLevel::level_dbfs`].
    pub level_dbfs: Option<f64>,
    /// As in [`BandLevel::relative_db`].
    pub relative_db: Option<f64>,
}

/// The third-octave bands of IEC 61260 from 20 Hz to 20 kHz: centre
/// frequencies `1000 · 10^(n/10)` for n from -17 to 13, edges a twentieth of
/// a decade either side. A band that reaches past the Nyquist frequency is
/// left out. Nominal centres (20, 25, 31.5, ...) are reported.
pub fn third_octave_bands(nyquist: f64) -> Vec<(f64, f64, f64)> {
    const NOMINAL: [f64; 31] = [
        20.0, 25.0, 31.5, 40.0, 50.0, 63.0, 80.0, 100.0, 125.0, 160.0, 200.0, 250.0, 315.0, 400.0, 500.0,
        630.0, 800.0, 1000.0, 1250.0, 1600.0, 2000.0, 2500.0, 3150.0, 4000.0, 5000.0, 6300.0, 8000.0,
        10000.0, 12500.0, 16000.0, 20000.0,
    ];
    let edge = 10f64.powf(1.0 / 20.0);
    (-17i32..=13)
        .zip(NOMINAL)
        .map(|(n, nominal)| {
            let exact = 1000.0 * 10f64.powf(n as f64 / 10.0);
            (nominal, exact / edge, exact * edge)
        })
        .filter(|&(_, _, high)| high <= nyquist)
        .collect()
}

/// Total channel-mean power from 20 Hz to 20 kHz (or Nyquist).
pub fn total_power(spectrum: &Spectrum) -> f64 {
    spectrum.band(20.0, 20_000.0).channel_mean()
}

/// Third-octave levels of `spectrum`. See [`BandLevel`].
pub fn third_octaves(spectrum: &Spectrum) -> Vec<BandLevel> {
    let total = total_power(spectrum);
    third_octave_bands(spectrum.nyquist())
        .into_iter()
        .map(|(center, low, high)| {
            let p = spectrum.band(low, high).channel_mean();
            BandLevel {
                center_hz: center,
                low_hz: round2(low),
                high_hz: round2(high),
                level_dbfs: finite(power_db(p)),
                relative_db: finite(power_db(p) - power_db(total)),
            }
        })
        .collect()
}

/// Levels of the seven named ranges. See [`RANGES`].
pub fn range_levels(spectrum: &Spectrum) -> Vec<RangeLevel> {
    let total = total_power(spectrum);
    RANGES
        .iter()
        .map(|r: &NamedRange| {
            let p = spectrum.band(r.low_hz, r.high_hz).channel_mean();
            RangeLevel {
                name: r.name,
                low_hz: r.low_hz,
                high_hz: r.high_hz,
                level_dbfs: finite(power_db(p)),
                relative_db: finite(power_db(p) - power_db(total)),
            }
        })
        .collect()
}

/// The lowest and highest band centre that the tilt fit uses.
pub const TILT_FIT_LOW_HZ: f64 = 31.5;
pub const TILT_FIT_HIGH_HZ: f64 = 16_000.0;

/// The overall tilt: the slope of a straight line fitted by least squares to
/// the third-octave levels (dB) against the octave number `log2(f)`, over
/// the bands from 31.5 Hz to 16 kHz. Third-octave bands widen with
/// frequency, so pink noise reads 0 dB per octave and white noise +3.01 dB
/// per octave in this convention. Silent bands are left out. `None` with
/// fewer than three bands.
pub fn tilt_db_per_octave(bands: &[BandLevel]) -> Option<f64> {
    let points: Vec<(f64, f64)> = bands
        .iter()
        .filter(|b| (TILT_FIT_LOW_HZ..=TILT_FIT_HIGH_HZ).contains(&b.center_hz))
        .filter_map(|b| b.level_dbfs.map(|level| (b.center_hz.log2(), level)))
        .collect();
    fit_line(&points).map(|(slope, _)| slope)
}

/// Least-squares line through `points`: `(slope, intercept)`.
pub fn fit_line(points: &[(f64, f64)]) -> Option<(f64, f64)> {
    if points.len() < 3 {
        return None;
    }
    let n = points.len() as f64;
    let mx = points.iter().map(|p| p.0).sum::<f64>() / n;
    let my = points.iter().map(|p| p.1).sum::<f64>() / n;
    let sxx: f64 = points.iter().map(|p| (p.0 - mx).powi(2)).sum();
    let sxy: f64 = points.iter().map(|p| (p.0 - mx) * (p.1 - my)).sum();
    (sxx > 0.0).then(|| {
        let slope = sxy / sxx;
        (slope, my - slope * mx)
    })
}

/// A narrow peak in the long-term spectrum.
#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Resonance {
    /// The frequency of the strongest bin in the peak, refined between bins.
    pub frequency_hz: f64,
    /// How far the peak's 1/24-octave band stands above the median of the
    /// 1/24-octave bands in the octave around it, in dB.
    pub height_db: f64,
    /// The nearest note in equal temperament with A4 = 440 Hz.
    pub note: String,
    /// How far the peak is from that note, in cents (-50 to +50).
    pub cents: f64,
}

/// The frequency range searched for resonances.
pub const RESONANCE_LOW_HZ: f64 = 40.0;
pub const RESONANCE_HIGH_HZ: f64 = 16_000.0;

/// Narrow peaks: the spectrum is cut into 1/24-octave bands from 40 Hz to
/// 16 kHz. A band is a peak when its level is at least as high as both
/// neighbours and stands at least `threshold_db` above the median level of
/// the 25 bands centred on it (one octave). The median ignores the peak
/// itself, so one strong peak does not raise its own reference. Returns at
/// most `limit` peaks, the highest first.
///
/// In music, the notes that are held longest show up as peaks too. The
/// nearest note is reported so those can be told apart from a resonance.
pub fn resonances(spectrum: &Spectrum, threshold_db: f64, limit: usize) -> Vec<Resonance> {
    let high = RESONANCE_HIGH_HZ.min(spectrum.nyquist() * 0.9);
    let step = 2f64.powf(1.0 / 24.0);
    let half = 2f64.powf(1.0 / 48.0);
    let mut centers = Vec::new();
    let mut f = RESONANCE_LOW_HZ;
    while f <= high {
        centers.push(f);
        f *= step;
    }
    let levels: Vec<f64> = centers
        .iter()
        .map(|&c| power_db(spectrum.band(c / half, c * half).channel_mean()).max(-200.0))
        .collect();
    let mut found = Vec::new();
    for i in 1..levels.len().saturating_sub(1) {
        if levels[i] < levels[i - 1] || levels[i] < levels[i + 1] || levels[i] <= -200.0 {
            continue;
        }
        let lo = i.saturating_sub(12);
        let hi = (i + 12).min(levels.len() - 1);
        let mut around: Vec<f64> = levels[lo..=hi].to_vec();
        around.sort_by(f64::total_cmp);
        let median = around[around.len() / 2];
        let height = levels[i] - median;
        if height < threshold_db {
            continue;
        }
        let (frequency, _) = match spectrum.peak_in(centers[i] / half, centers[i] * half) {
            Some(peak) => peak,
            None => continue,
        };
        let (note, cents) = nearest_note(frequency);
        found.push(Resonance { frequency_hz: round2(frequency), height_db: round2(height), note, cents: round2(cents) });
    }
    found.sort_by(|a, b| b.height_db.total_cmp(&a.height_db));
    found.truncate(limit);
    found
}

/// Up to `limit` spectral peaks between `low_hz` and `high_hz`, strongest
/// first, at least a sixth of an octave apart. Each is
/// `(frequency_hz, level_dbfs)`.
pub fn peaks_between(spectrum: &Spectrum, low_hz: f64, high_hz: f64, limit: usize) -> Vec<(f64, f64)> {
    let power = |k: usize| (spectrum.ll[k] + spectrum.rr[k]) / 2.0;
    let first = (low_hz / spectrum.df).ceil().max(1.0) as usize;
    let last = ((high_hz / spectrum.df).floor() as usize).min(spectrum.ll.len() - 2);
    let mut candidates: Vec<usize> = (first..=last)
        .filter(|&k| power(k) > 0.0 && power(k) >= power(k - 1) && power(k) >= power(k + 1))
        .collect();
    candidates.sort_by(|&a, &b| power(b).total_cmp(&power(a)));
    let mut chosen: Vec<(f64, f64)> = Vec::new();
    for k in candidates {
        let Some((f, p)) = spectrum.peak_in((k as f64 - 1.0) * spectrum.df, (k as f64 + 1.0) * spectrum.df) else {
            continue;
        };
        if chosen.iter().any(|&(g, _)| (f / g).log2().abs() < 1.0 / 6.0) {
            continue;
        }
        chosen.push((round2(f), round2(power_db(p))));
        if chosen.len() == limit {
            break;
        }
    }
    chosen
}

/// The nearest note to `hz` in equal temperament with A4 = 440 Hz, written
/// with sharps (C4 is middle C), and the distance to it in cents.
pub fn nearest_note(hz: f64) -> (String, f64) {
    const NAMES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
    if hz <= 0.0 || !hz.is_finite() {
        return (String::new(), 0.0);
    }
    let midi = 69.0 + 12.0 * (hz / 440.0).log2();
    let nearest = midi.round();
    let cents = (midi - nearest) * 100.0;
    let n = nearest as i64;
    let name = NAMES[n.rem_euclid(12) as usize];
    let octave = n.div_euclid(12) - 1;
    (format!("{name}{octave}"), cents)
}

/// Per-frame power in each of the seven ranges (channel mean), from frames
/// of 4096 samples at 44.1 or 48 kHz (about 90 ms) with a Hann window, every
/// half frame. Returns `(hop_seconds, frames)`.
pub fn frame_range_powers(audio: &Audio) -> (f64, Vec<[f64; 7]>) {
    let n = (frame_length(audio.sample_rate as f64) / 8).max(1024);
    let mut stft = Stft::new(n);
    let df = audio.sample_rate as f64 / n as f64;
    // Fraction of each bin inside each range.
    let bins = n / 2 + 1;
    let weights: Vec<[f64; 7]> = (0..bins)
        .map(|k| {
            let (lo, hi) = ((k as f64 - 0.5) * df, (k as f64 + 0.5) * df);
            let mut w = [0.0; 7];
            for (i, r) in RANGES.iter().enumerate() {
                w[i] = (hi.min(r.high_hz) - lo.max(r.low_hz)).max(0.0) / df;
            }
            w
        })
        .collect();
    // Whole frames only: a frame cut off by the end of the buffer spreads
    // its energy over every range.
    let starts = frame_starts(audio.frames(), n);
    let mut out = Vec::with_capacity(starts.len());
    for start in starts {
        let mut powers = [0.0; 7];
        stft.frame(audio, start, |k, l, r, _| {
            let p = (l + r) / 2.0;
            for (slot, w) in powers.iter_mut().zip(weights[k]) {
                *slot += p * w;
            }
        });
        out.push(powers);
    }
    ((n / 2) as f64 / audio.sample_rate as f64, out)
}

/// Per-frame power (channel mean) in each of `bands` (`(low_hz, high_hz)`),
/// from the same frames as [`frame_range_powers`]. Returns
/// `(hop_seconds, frames)`, each frame one value per band.
pub fn frame_band_powers(audio: &Audio, bands: &[(f64, f64)]) -> (f64, Vec<Vec<f64>>) {
    let n = (frame_length(audio.sample_rate as f64) / 8).max(1024);
    let mut stft = Stft::new(n);
    let df = audio.sample_rate as f64 / n as f64;
    let weights: Vec<Vec<f64>> = (0..n / 2 + 1)
        .map(|k| {
            let (lo, hi) = ((k as f64 - 0.5) * df, (k as f64 + 0.5) * df);
            bands.iter().map(|&(low, high)| (hi.min(high) - lo.max(low)).max(0.0) / df).collect()
        })
        .collect();
    let starts = frame_starts(audio.frames(), n);
    let mut out = Vec::with_capacity(starts.len());
    for start in starts {
        let mut powers = vec![0.0; bands.len()];
        stft.frame(audio, start, |k, l, r, _| {
            let p = (l + r) / 2.0;
            for (slot, w) in powers.iter_mut().zip(&weights[k]) {
                *slot += p * w;
            }
        });
        out.push(powers);
    }
    ((n / 2) as f64 / audio.sample_rate as f64, out)
}

fn finite(v: f64) -> Option<f64> {
    v.is_finite().then_some(round2(v))
}

/// Rounds to two decimals, so the JSON report stays readable.
pub(crate) fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analysis::signals::{interleave, pink_noise, sine, white_noise};

    const RATE: u32 = 44_100;

    fn mono(samples: &[f32]) -> Audio<'_> {
        Audio::new(samples, 1, RATE)
    }

    #[test]
    fn the_bins_of_white_noise_add_up_to_its_mean_square() {
        let noise = white_noise(RATE as usize * 4, 0.1, 1);
        let spectrum = Spectrum::of(&mono(&noise));
        let total: f64 = spectrum.ll.iter().sum();
        let mean_square = noise.iter().map(|&x| (x as f64).powi(2)).sum::<f64>() / noise.len() as f64;
        assert!((power_db(total) - power_db(mean_square)).abs() < 0.2, "{total} vs {mean_square}");
    }

    #[test]
    fn a_sine_lands_in_its_third_octave_band_at_its_level() {
        // A 1 kHz sine at 0.5 has a mean square of 0.125: -9.03 dBFS.
        let tone = sine(1000.0, 0.5, 0.0, RATE as usize * 3, RATE);
        let bands = third_octaves(&Spectrum::of(&mono(&tone)));
        let band = bands.iter().find(|b| b.center_hz == 1000.0).unwrap();
        assert!((band.level_dbfs.unwrap() + 9.03).abs() < 0.1, "{band:?}");
        assert!(band.relative_db.unwrap() > -0.1, "{band:?}");
        let low = bands.iter().find(|b| b.center_hz == 100.0).unwrap();
        assert!(low.relative_db.map_or(true, |r| r < -80.0), "{low:?}");
    }

    #[test]
    fn pink_noise_is_flat_in_third_octaves_and_white_noise_rises_3_db_per_octave() {
        let frames = 1 << 20;
        let pink = pink_noise(frames, RATE, 0.1, 7);
        let pink_bands = third_octaves(&Spectrum::of(&mono(&pink)));
        let pink_tilt = tilt_db_per_octave(&pink_bands).unwrap();
        assert!(pink_tilt.abs() < 0.15, "pink noise tilt {pink_tilt:.2} dB per octave");
        // Every band from 31.5 Hz to 16 kHz holds the same power, within 0.5 dB.
        let fitted: Vec<f64> = pink_bands
            .iter()
            .filter(|b| (31.5..=16_000.0).contains(&b.center_hz))
            .map(|b| b.level_dbfs.unwrap())
            .collect();
        let mean = fitted.iter().sum::<f64>() / fitted.len() as f64;
        assert!(fitted.iter().all(|l| (l - mean).abs() < 0.5), "{fitted:.2?}");

        let white = white_noise(frames, 0.1, 3);
        let white_tilt = tilt_db_per_octave(&third_octaves(&Spectrum::of(&mono(&white)))).unwrap();
        assert!((white_tilt - 3.01).abs() < 0.15, "white noise tilt {white_tilt:.2} dB per octave");
    }

    #[test]
    fn a_tone_standing_out_of_pink_noise_is_a_resonance_at_its_frequency() {
        let frames = RATE as usize * 10;
        let pink = pink_noise(frames, RATE, 0.05, 11);
        let tone = sine(1000.0, 0.05, 0.3, frames, RATE);
        let mix: Vec<f32> = pink.iter().zip(&tone).map(|(a, b)| a + b).collect();
        let spectrum = Spectrum::of(&mono(&mix));
        let found = resonances(&spectrum, 6.0, 5);
        let top = found.first().expect("the tone is found");
        assert!((top.frequency_hz - 1000.0).abs() < 1.0, "{top:?}");
        assert_eq!(top.note, "B5");
        assert!((top.cents - 21.5).abs() < 2.0, "{top:?}");
        // Pink noise at RMS 0.05 spreads over 30 third-octaves, 90 bands of
        // 1/24 octave from 10 Hz to 22 kHz at equal power. The tone's power
        // is 0.00125 against 0.0025 / 11.1 octaves / 24 in its band.
        let band_noise = 0.0025 / (22_050f64 / 10.0).log2() / 24.0;
        let expected = power_db(0.00125 + band_noise) - power_db(band_noise);
        assert!((top.height_db - expected).abs() < 1.5, "height {} expected {expected:.1}", top.height_db);
        // Plain pink noise has no peak this high.
        assert!(resonances(&Spectrum::of(&mono(&pink)), 6.0, 5).is_empty());
    }

    #[test]
    fn identical_channels_have_no_side_and_inverted_channels_no_mid() {
        let tone = sine(440.0, 0.5, 0.0, RATE as usize * 2, RATE);
        let inverted: Vec<f32> = tone.iter().map(|x| -x).collect();
        let same = interleave(&tone, &tone);
        let opposite = interleave(&tone, &inverted);
        let a = Spectrum::of(&Audio::new(&same, 2, RATE)).band(20.0, 20_000.0);
        let b = Spectrum::of(&Audio::new(&opposite, 2, RATE)).band(20.0, 20_000.0);
        assert_eq!(a.side_to_mid_db(), None);
        assert!((a.correlation().unwrap() - 1.0).abs() < 1e-9);
        assert!((b.correlation().unwrap() + 1.0).abs() < 1e-9);
        assert_eq!(b.side_to_mid_db_floor(), Some(120.0));
    }

    #[test]
    fn notes_are_named_from_a4_at_440_hz() {
        assert_eq!(nearest_note(440.0).0, "A4");
        assert_eq!(nearest_note(261.63).0, "C4");
        assert_eq!(nearest_note(41.2).0, "E1");
        let (name, cents) = nearest_note(449.0);
        assert_eq!(name, "A4");
        assert!((cents - 35.05).abs() < 0.1, "{cents}");
    }
}

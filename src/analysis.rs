//! Mix-truth song analysis: turn a rendered buffer into the measurements needed
//! to judge whether a mix is *bad* (not to certify it good — see sprint 585).
//!
//! Everything here is pure DSP over sample buffers so it can be unit-tested on
//! synthetic signals. Rendering `.lace` → samples lives in the CLI, not here.
//!
//! The reference band curve is grounded in the long-term-average-spectrum (LTAS)
//! literature for commercial masters: Pestana, Reiss & Barbosa, "Spectral
//! Characteristics of Popular Commercial Recordings 1950–2010" (AES Conv. 135,
//! 2013) report an LTAS that is roughly pink (−3 to −4 dB/oct) with a broad
//! low/low-mid emphasis and a gentle high-frequency roll-off. Electronic masters
//! sit at the bass-heavy end of that distribution. The 8-band target below
//! encodes that shape as band-energy-relative-to-total, with a per-band tolerance.

use crate::debug::{compute_spectrum, hanning_window, to_db};

/// One analysis band: an inclusive `[low, high]` Hz range.
pub struct BandDef {
    pub name: &'static str,
    pub low: f64,
    pub high: f64,
    /// Reference target: band energy relative to total, in dB (electronic LTAS).
    pub ref_db: f64,
    /// Per-band tolerance in dB before a deviation is considered meaningful.
    pub tol_db: f64,
}

/// Eight bands, sub → air. Edges are standard mix-engineering band splits.
///
/// `ref_db` values are the electronic-LTAS target (see module docs): a bass-heavy
/// pink-ish shape. They are relative to *total* energy, so wider bands (himid,
/// 500–2k spans two octaves) naturally read hotter than narrow ones.
pub const BANDS: [BandDef; 8] = [
    BandDef { name: "sub",        low: 20.0,    high: 60.0,    ref_db: -14.0, tol_db: 3.0 },
    BandDef { name: "bass60-120", low: 60.0,    high: 120.0,   ref_db: -9.0,  tol_db: 3.0 },
    BandDef { name: "lowmid",     low: 120.0,   high: 250.0,   ref_db: -7.0,  tol_db: 3.0 },
    BandDef { name: "mid250-500", low: 250.0,   high: 500.0,   ref_db: -6.0,  tol_db: 3.0 },
    BandDef { name: "himid500-2k",low: 500.0,   high: 2000.0,  ref_db: -4.0,  tol_db: 3.0 },
    BandDef { name: "presence",   low: 2000.0,  high: 4000.0,  ref_db: -9.0,  tol_db: 3.0 },
    BandDef { name: "brilliance", low: 4000.0,  high: 8000.0,  ref_db: -14.0, tol_db: 3.0 },
    BandDef { name: "air",        low: 8000.0,  high: 20000.0, ref_db: -18.0, tol_db: 3.0 },
];

/// Per-band result.
pub struct BandResult {
    pub name: &'static str,
    pub low: f64,
    pub high: f64,
    /// Band energy relative to total, in dB.
    pub rel_db: f64,
    /// Reference target, in dB.
    pub ref_db: f64,
    /// `rel_db - ref_db`: negative = quieter than the reference in this band.
    pub dev_db: f64,
    /// Side/mid ratio within this band, in dB. `None` when the render is mono.
    pub width_db: Option<f64>,
}

/// One time step (bar resolution) of the arrangement.
pub struct BarMetric {
    pub bar: usize,
    pub rms_dbfs: f64,
    pub centroid_hz: f64,
    pub width_db: Option<f64>,
}

/// A flagged problem. Severity is left to the reader; a flag means "look here".
#[derive(Clone)]
pub struct Flag {
    pub code: String,
    pub message: String,
}

pub struct Analysis {
    pub bands: Vec<BandResult>,
    pub rms_dbfs: f64,
    pub peak_dbfs: f64,
    pub crest_db: f64,
    /// Overall side/mid ratio in dB. `None` when the render is mono.
    pub side_mid_db: Option<f64>,
    pub centroid_mean_hz: f64,
    pub timeseries: Vec<BarMetric>,
    pub flags: Vec<Flag>,
    /// True when the input had >=2 channels, so width analysis is meaningful.
    pub stereo: bool,
}

/// Downmix interleaved `channels`-channel audio to mono (average of channels).
pub fn to_mono(interleaved: &[f32], channels: usize) -> Vec<f32> {
    if channels <= 1 {
        return interleaved.to_vec();
    }
    interleaved
        .chunks(channels)
        .map(|frame| frame.iter().copied().sum::<f32>() / channels as f32)
        .collect()
}

/// Split interleaved stereo into (mid, side) channels. `mid = (L+R)/2`,
/// `side = (L-R)/2` — the standard M/S decomposition.
pub fn mid_side(interleaved: &[f32], channels: usize) -> (Vec<f32>, Vec<f32>) {
    let mut mid = Vec::with_capacity(interleaved.len() / channels.max(1));
    let mut side = Vec::with_capacity(mid.capacity());
    for frame in interleaved.chunks(channels) {
        let l = frame.first().copied().unwrap_or(0.0);
        let r = frame.get(1).copied().unwrap_or(l);
        mid.push((l + r) * 0.5);
        side.push((l - r) * 0.5);
    }
    (mid, side)
}

fn rms(samples: &[f32]) -> f64 {
    if samples.is_empty() {
        return 0.0;
    }
    let sum: f64 = samples.iter().map(|&s| (s as f64) * (s as f64)).sum();
    (sum / samples.len() as f64).sqrt()
}

fn peak(samples: &[f32]) -> f64 {
    samples.iter().map(|&s| s.abs() as f64).fold(0.0, f64::max)
}

/// Averaged power spectrum (Welch-style): frame the signal, Hanning-window each
/// frame, accumulate `|FFT|^2`, and average across frames. Returns `(freq, power)`
/// pairs. Averaging over frames gives a stable long-term spectrum for a whole
/// song rather than the snapshot a single FFT would give.
pub fn avg_power_spectrum(mono: &[f32], sample_rate: f64) -> Vec<(f64, f64)> {
    let frame = 8192usize;
    let hop = frame / 2;
    if mono.len() < frame {
        // Too short to frame: one padded FFT.
        let mut buf = mono.to_vec();
        buf.resize(frame, 0.0);
        let win = hanning_window(&buf);
        return compute_spectrum(&win, sample_rate)
            .into_iter()
            .map(|(f, m)| (f, m * m))
            .collect();
    }

    let mut acc: Vec<f64> = Vec::new();
    let mut freqs: Vec<f64> = Vec::new();
    let mut n_frames = 0usize;
    let mut start = 0usize;
    while start + frame <= mono.len() {
        let win = hanning_window(&mono[start..start + frame]);
        let spec = compute_spectrum(&win, sample_rate);
        if acc.is_empty() {
            acc = vec![0.0; spec.len()];
            freqs = spec.iter().map(|(f, _)| *f).collect();
        }
        for (a, (_, m)) in acc.iter_mut().zip(spec.iter()) {
            *a += m * m;
        }
        n_frames += 1;
        start += hop;
    }
    let inv = 1.0 / n_frames.max(1) as f64;
    freqs.into_iter().zip(acc).map(|(f, p)| (f, p * inv)).collect()
}

/// Band energy (sqrt of summed power) over an inclusive `[low, high]` range.
fn band_power_energy(power_spectrum: &[(f64, f64)], low: f64, high: f64) -> f64 {
    power_spectrum
        .iter()
        .filter(|(f, _)| *f >= low && *f <= high)
        .map(|(_, p)| *p)
        .sum::<f64>()
        .sqrt()
}

/// Energy-weighted spectral centroid of a power spectrum.
fn centroid_of(power_spectrum: &[(f64, f64)]) -> f64 {
    // Use amplitude (sqrt power) weighting to match conventional centroid defs.
    let mut num = 0.0;
    let mut den = 0.0;
    for (f, p) in power_spectrum {
        let a = p.sqrt();
        num += f * a;
        den += a;
    }
    if den <= 0.0 { 0.0 } else { num / den }
}

/// Analyze a rendered buffer. `channels == 1` disables all width metrics
/// (reported as `None` / `stereo=false`). `bpm` and `sample_rate` drive the
/// bar-resolution time series.
pub fn analyze(interleaved: &[f32], channels: usize, sample_rate: f64, bpm: f64) -> Analysis {
    let stereo = channels >= 2;
    let mono = to_mono(interleaved, channels);

    // Loudness (over the full mono downmix).
    let r = rms(&mono);
    let pk = peak(&mono);
    let rms_dbfs = to_db(r);
    let peak_dbfs = to_db(pk);
    let crest_db = peak_dbfs - rms_dbfs;

    // Long-term spectrum + band energies.
    let power = avg_power_spectrum(&mono, sample_rate);
    let total_energy = band_power_energy(&power, 0.0, sample_rate / 2.0);

    // Per-band width via mid/side long-term spectra.
    let (side_power, mid_power) = if stereo {
        let (mid, side) = mid_side(interleaved, channels);
        (
            Some(avg_power_spectrum(&side, sample_rate)),
            Some(avg_power_spectrum(&mid, sample_rate)),
        )
    } else {
        (None, None)
    };

    let mut bands = Vec::with_capacity(BANDS.len());
    for b in BANDS.iter() {
        let e = band_power_energy(&power, b.low, b.high);
        let rel_db = if total_energy > 0.0 { to_db(e / total_energy) } else { -120.0 };
        let width_db = match (&side_power, &mid_power) {
            (Some(sp), Some(mp)) => {
                let se = band_power_energy(sp, b.low, b.high);
                let me = band_power_energy(mp, b.low, b.high);
                if me > 0.0 { Some(to_db(se / me)) } else { None }
            }
            _ => None,
        };
        bands.push(BandResult {
            name: b.name,
            low: b.low,
            high: b.high,
            rel_db,
            ref_db: b.ref_db,
            dev_db: rel_db - b.ref_db,
            width_db,
        });
    }

    // Overall side/mid.
    let side_mid_db = if stereo {
        let (mid, side) = mid_side(interleaved, channels);
        let mr = rms(&mid);
        let sr = rms(&side);
        if mr > 0.0 { Some(to_db(sr / mr)) } else { None }
    } else {
        None
    };

    // Time series at bar resolution (4 beats/bar assumed).
    let beats_per_bar = 4.0;
    let sec_per_bar = beats_per_bar * 60.0 / bpm.max(1.0);
    let samples_per_bar = (sec_per_bar * sample_rate) as usize;
    let mut timeseries = Vec::new();
    let mut centroid_sum = 0.0;
    let mut centroid_n = 0usize;
    if samples_per_bar > 0 {
        let n_bars = mono.len() / samples_per_bar;
        for bar in 0..n_bars {
            let s = bar * samples_per_bar;
            let e = (s + samples_per_bar).min(mono.len());
            let slice = &mono[s..e];
            let br = to_db(rms(slice));
            let bpow = avg_power_spectrum(slice, sample_rate);
            let cen = centroid_of(&bpow);
            if cen > 0.0 {
                centroid_sum += cen;
                centroid_n += 1;
            }
            let width_db = if stereo {
                let (mid, side) = mid_side(&interleaved[s * channels..e * channels], channels);
                let mr = rms(&mid);
                let sr = rms(&side);
                if mr > 0.0 { Some(to_db(sr / mr)) } else { None }
            } else {
                None
            };
            timeseries.push(BarMetric { bar, rms_dbfs: br, centroid_hz: cen, width_db });
        }
    }
    // Report the centroid of the whole-song energy-weighted spectrum (loud,
    // bright sections contribute in proportion to their energy). The per-bar
    // centroids live in the time series; averaging them equally would over-weight
    // quiet, reverb-tail bars that are HF-heavy but barely audible.
    let _ = (centroid_sum, centroid_n);
    let centroid_mean_hz = centroid_of(&power);

    let flags = derive_flags(&bands, rms_dbfs, side_mid_db, stereo, &timeseries);

    Analysis {
        bands,
        rms_dbfs,
        peak_dbfs,
        crest_db,
        side_mid_db,
        centroid_mean_hz,
        timeseries,
        flags,
        stereo,
    }
}

/// Loudness threshold: masters typically sit hotter than −16 dBFS RMS. Below
/// −18 dBFS is unglued/quiet for a finished electronic track.
const LOW_LOUDNESS_DBFS: f64 = -18.0;
/// Below this side/mid ratio the track is essentially mono.
const MONO_SIDE_MID_DB: f64 = -20.0;
/// Combined low-band (sub+bass) deviation below this vs reference = bass-light.
const BASS_LIGHT_DEV_DB: f64 = -4.0;

fn derive_flags(
    bands: &[BandResult],
    rms_dbfs: f64,
    side_mid_db: Option<f64>,
    stereo: bool,
    timeseries: &[BarMetric],
) -> Vec<Flag> {
    let mut flags = Vec::new();

    // Bass-light: combine sub + bass60-120 energy and compare to their combined
    // reference. Uses the two lowest bands.
    let low_bands: Vec<&BandResult> = bands
        .iter()
        .filter(|b| b.name == "sub" || b.name == "bass60-120")
        .collect();
    if !low_bands.is_empty() {
        let meas: f64 = low_bands.iter().map(|b| b.dev_db).sum::<f64>() / low_bands.len() as f64;
        if meas < BASS_LIGHT_DEV_DB {
            flags.push(Flag {
                code: "bass-light".into(),
                message: format!("BASS-LIGHT {:+.1} dB vs ref (sub+bass)", meas),
            });
        }
    }

    // Mono (only meaningful with a stereo render).
    if stereo {
        if let Some(sm) = side_mid_db {
            if sm < MONO_SIDE_MID_DB {
                flags.push(Flag {
                    code: "mono".into(),
                    message: format!("MONO side/mid {:.1} dB (no stereo width)", sm),
                });
            }
        }
    }

    // Low loudness.
    if rms_dbfs < LOW_LOUDNESS_DBFS {
        flags.push(Flag {
            code: "low-loudness".into(),
            message: format!("LOW-LOUDNESS RMS {:.1} dBFS (quiet/unglued)", rms_dbfs),
        });
    }

    // Flat arrangement: short-term RMS barely moves across the song.
    if timeseries.len() >= 4 {
        let vals: Vec<f64> = timeseries
            .iter()
            .map(|t| t.rms_dbfs)
            .filter(|v| v.is_finite() && *v > -120.0)
            .collect();
        if vals.len() >= 4 {
            let mean = vals.iter().sum::<f64>() / vals.len() as f64;
            let var = vals.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / vals.len() as f64;
            let std = var.sqrt();
            if std < 1.5 {
                flags.push(Flag {
                    code: "flat-arrangement".into(),
                    message: format!("FLAT ARRANGEMENT (bar RMS std {:.1} dB)", std),
                });
            }
        }
    }

    flags
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::PI;

    fn sine(freq: f64, secs: f64, sr: f64, amp: f32) -> Vec<f32> {
        let n = (secs * sr) as usize;
        (0..n)
            .map(|i| amp * (2.0 * PI * freq as f32 * i as f32 / sr as f32).sin())
            .collect()
    }

    fn interleave(l: &[f32], r: &[f32]) -> Vec<f32> {
        l.iter().zip(r).flat_map(|(&a, &b)| [a, b]).collect()
    }

    #[test]
    fn band_energy_lands_in_the_right_band() {
        // A 1 kHz sine must put nearly all energy in himid500-2k.
        let s = sine(1000.0, 1.0, 44100.0, 0.5);
        let a = analyze(&s, 1, 44100.0, 120.0);
        let himid = a.bands.iter().find(|b| b.name == "himid500-2k").unwrap();
        let sub = a.bands.iter().find(|b| b.name == "sub").unwrap();
        assert!(himid.rel_db > -1.0, "1kHz should dominate himid, got {}", himid.rel_db);
        assert!(sub.rel_db < -30.0, "sub should be near-empty, got {}", sub.rel_db);
    }

    #[test]
    fn crest_of_sine_is_about_3db() {
        // A full sine: peak = amp, rms = amp/sqrt(2) → crest ≈ 3.01 dB.
        let s = sine(440.0, 1.0, 44100.0, 0.9);
        let a = analyze(&s, 1, 44100.0, 120.0);
        assert!((a.crest_db - 3.01).abs() < 0.2, "crest {}", a.crest_db);
        // peak of 0.9 → −0.9 dBFS.
        assert!((a.peak_dbfs - to_db(0.9)).abs() < 0.1, "peak {}", a.peak_dbfs);
    }

    #[test]
    fn mono_render_reports_no_width() {
        let s = sine(440.0, 0.5, 44100.0, 0.5);
        let a = analyze(&s, 1, 44100.0, 120.0);
        assert!(!a.stereo);
        assert!(a.side_mid_db.is_none());
        // Mono flag must NOT fire on a mono render (we can't know width).
        assert!(!a.flags.iter().any(|f| f.code == "mono"));
    }

    #[test]
    fn identical_channels_are_mono_flagged() {
        let s = sine(440.0, 0.5, 44100.0, 0.5);
        let inter = interleave(&s, &s); // L == R → side is silent.
        let a = analyze(&inter, 2, 44100.0, 120.0);
        assert!(a.stereo);
        let sm = a.side_mid_db.unwrap();
        assert!(sm < -60.0, "identical channels → side near silent, got {}", sm);
        assert!(a.flags.iter().any(|f| f.code == "mono"));
    }

    #[test]
    fn wide_stereo_is_not_mono_flagged() {
        // Anti-correlated channels → large side energy → not mono.
        let l = sine(440.0, 0.5, 44100.0, 0.5);
        let r: Vec<f32> = l.iter().map(|&x| -x).collect();
        let inter = interleave(&l, &r);
        let a = analyze(&inter, 2, 44100.0, 120.0);
        assert!(!a.flags.iter().any(|f| f.code == "mono"));
    }

    #[test]
    fn a_mix_with_no_low_end_is_bass_light_flagged() {
        // Mids only: nothing below 120 Hz.
        let s = sine(1000.0, 1.0, 44100.0, 0.5);
        let a = analyze(&s, 1, 44100.0, 120.0);
        assert!(a.flags.iter().any(|f| f.code == "bass-light"));
    }

    #[test]
    fn a_mix_with_a_strong_low_end_is_not_bass_light_flagged() {
        // Energy in both low bands (sub and 60–120 Hz) next to the mids.
        let sub = sine(45.0, 1.0, 44100.0, 0.3);
        let bass = sine(90.0, 1.0, 44100.0, 0.3);
        let mid = sine(1000.0, 1.0, 44100.0, 0.3);
        let s: Vec<f32> = (0..sub.len()).map(|i| sub[i] + bass[i] + mid[i]).collect();
        let a = analyze(&s, 1, 44100.0, 120.0);
        assert!(!a.flags.iter().any(|f| f.code == "bass-light"));
    }

    #[test]
    fn quiet_signal_is_low_loudness_flagged() {
        let s = sine(440.0, 1.0, 44100.0, 0.05); // ~−26 dBFS RMS
        let a = analyze(&s, 1, 44100.0, 120.0);
        assert!(a.rms_dbfs < LOW_LOUDNESS_DBFS);
        assert!(a.flags.iter().any(|f| f.code == "low-loudness"));
    }
}

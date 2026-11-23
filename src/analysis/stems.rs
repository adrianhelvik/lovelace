//! Stems: each part of the mix measured on its own, and the parts against
//! each other.
//!
//! - Per stem: loudness, level against the mix, the seven ranges, centroid,
//!   crest factor, width, correlation, mono loss.
//! - A table of energy per range and stem.
//! - Masking candidates: pairs of stems that are both strong in the same
//!   range at the same time.
//! - The low end: the stems that carry energy under 200 Hz, their strongest
//!   frequencies, and how they share the third octaves from 20 to 200 Hz.
//! - Ducking: how deep a stem dips after each hit of its trigger, and how
//!   fast it comes back.
//! - Which stem leads, in the 1 to 4 kHz range and by loudness.

use serde::Serialize;

use super::level::LevelReport;
use super::loudness::LoudnessMeter;
use super::spectrum::{frame_band_powers, frame_range_powers, nearest_note, peaks_between, range_levels, round2, third_octave_bands, RangeLevel, Spectrum};
use super::stereo::mono_fold;
use super::{amplitude_db, finite2, power_db, Audio, DuckInput, Stem, RANGES};

/// One stem on its own.
#[derive(Clone, Debug, Serialize)]
pub struct StemSummary {
    pub name: String,
    /// The id the caller gave the stem, such as the DAW track id.
    pub track_id: Option<u64>,
    pub integrated_lufs: Option<f64>,
    /// Stem loudness minus mix loudness, in LU.
    pub relative_to_mix_lu: Option<f64>,
    pub ranges: Vec<RangeLevel>,
    pub spectral_centroid_hz: Option<f64>,
    pub crest_factor_db: Option<f64>,
    /// True peak of the stem, as in [`super::level::LevelReport::true_peak_dbtp`].
    pub true_peak_dbtp: Option<f64>,
    pub sample_peak_dbfs: Option<f64>,
    pub side_to_mid_db: Option<f64>,
    pub correlation: Option<f64>,
    pub mono_loss_db: Option<f64>,
    /// Level from 1 to 4 kHz, where the ear is most sensitive, as in
    /// [`super::spectrum::BandLevel::level_dbfs`].
    pub level_1k_4k_dbfs: Option<f64>,
}

/// One stem's part of one range.
#[derive(Clone, Debug, Serialize)]
pub struct BandCell {
    pub stem: String,
    pub level_dbfs: Option<f64>,
    /// The stem's power in the range as a share of all stems' power there.
    pub share_pct: f64,
}

/// One range of the band-by-stem table.
#[derive(Clone, Debug, Serialize)]
pub struct BandRow {
    pub range: &'static str,
    pub low_hz: f64,
    pub high_hz: f64,
    pub stems: Vec<BandCell>,
}

/// Two stems that are both strong in one range at the same time.
#[derive(Clone, Debug, Serialize)]
pub struct MaskingCandidate {
    pub range: &'static str,
    pub low_hz: f64,
    pub high_hz: f64,
    pub stem_a: String,
    pub stem_b: String,
    /// The share of the time the range is active in which both stems are
    /// strong there.
    pub overlap_pct: f64,
    /// Median of stem A's level minus stem B's level in the range, over
    /// those moments, in dB.
    pub median_level_difference_db: f64,
}

/// A spectral peak of a bass stem.
#[derive(Clone, Debug, Serialize)]
pub struct LowPeak {
    pub frequency_hz: f64,
    pub note: String,
    pub cents: f64,
    pub level_dbfs: f64,
}

/// A stem that carries low end.
#[derive(Clone, Debug, Serialize)]
pub struct BassStem {
    pub name: String,
    /// The stem's power from 20 to 200 Hz as a share of all stems' power there.
    pub share_below_200_hz_pct: f64,
    /// Up to three spectral peaks from 25 to 200 Hz, strongest first. For a
    /// part that plays notes, these are its most-played fundamentals.
    pub peaks: Vec<LowPeak>,
}

/// One stem's share of a low third-octave band.
#[derive(Clone, Debug, Serialize)]
pub struct StemShare {
    pub stem: String,
    pub share_pct: f64,
}

/// A third-octave band from 20 to 200 Hz, split between the bass stems.
#[derive(Clone, Debug, Serialize)]
pub struct LowBand {
    pub center_hz: f64,
    pub low_hz: f64,
    pub high_hz: f64,
    pub shares: Vec<StemShare>,
    /// The stem with 60 % or more of the band, if any.
    pub owner: Option<String>,
}

/// Two bass stems that share a low band, and how much of the time they sound
/// in it together.
#[derive(Clone, Debug, Serialize)]
pub struct LowOverlap {
    pub center_hz: f64,
    pub stem_a: String,
    pub stem_b: String,
    /// Of the moments either stem sounds in the band, the share in which
    /// both do. See [`LOW_OVERLAP_RULE`].
    pub together_pct: f64,
}

#[derive(Clone, Debug, Serialize)]
pub struct LowEndReport {
    /// How the bass stems were picked.
    pub rule: &'static str,
    pub bass_stems: Vec<BassStem>,
    pub bands: Vec<LowBand>,
    /// How `overlaps` is measured.
    pub overlap_rule: &'static str,
    /// Every pair of bass stems that each hold 30 % or more of a band.
    pub overlaps: Vec<LowOverlap>,
}

/// A stem sounds in a band in a frame when its power there is within this
/// many dB of its typical level in the band (its 90th percentile over the song).
pub const LOW_ACTIVE_DB: f64 = 10.0;

pub const LOW_OVERLAP_RULE: &str = "In frames of about 90 ms, a stem sounds in the band when its power there is within 10 dB of its own typical level in that band (its 90th percentile over the song). Together is the share of the frames where either sounds in which both do.";

/// The third-octave bands from 20 to 200 Hz: `(centre, low, high)`.
fn low_bands(nyquist: f64) -> Vec<(f64, f64, f64)> {
    third_octave_bands(nyquist).into_iter().filter(|&(center, _, _)| center <= 200.0).collect()
}

/// Of the frames where `a` or `b` sounds in band `band`, the share where both do.
fn together(a: &Measured, b: &Measured, band: usize) -> f64 {
    let active = |m: &Measured| -> Vec<bool> {
        let mut levels: Vec<f64> = m.low_frames.iter().map(|f| f[band]).collect();
        levels.sort_by(f64::total_cmp);
        let typical = levels.get(((levels.len().max(1) - 1) as f64 * 0.9).round() as usize).copied().unwrap_or(0.0);
        let floor = typical * 10f64.powf(-LOW_ACTIVE_DB / 10.0);
        m.low_frames.iter().map(|f| typical > 0.0 && f[band] >= floor).collect()
    };
    let (x, y) = (active(a), active(b));
    let either = x.iter().zip(&y).filter(|(p, q)| **p || **q).count();
    let both = x.iter().zip(&y).filter(|(p, q)| **p && **q).count();
    if either == 0 { 0.0 } else { both as f64 / either as f64 }
}

/// The depth and recovery of one duck.
#[derive(Clone, Debug, Serialize)]
pub struct DuckReport {
    pub target: String,
    pub trigger: String,
    /// The id of the track the trigger belongs to, when the trigger is not a
    /// stem, such as one pad of a kit.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trigger_track_id: Option<u64>,
    /// `against_unducked`: the gain is the ducked stem over the same stem
    /// rendered without the duck, which is exact. `own_level`: the gain is
    /// the stem's level against its level just before each hit, which also
    /// moves with the music.
    pub method: &'static str,
    /// Hits found in the trigger.
    pub onsets: usize,
    /// Hits where the target was sounding, and so could be measured.
    pub measured: usize,
    pub depth_db_median: Option<f64>,
    pub depth_db_p25: Option<f64>,
    pub depth_db_p75: Option<f64>,
    /// Time from the hit to the deepest point.
    pub time_to_deepest_ms_median: Option<f64>,
    /// Time from the hit until the gain is back within 10 % of the depth.
    pub recovery_ms_median: Option<f64>,
    pub recovery_ms_p25: Option<f64>,
    pub recovery_ms_p75: Option<f64>,
    /// Hits after which the stem did not recover before the next hit (or
    /// within 1 s).
    pub not_recovered: usize,
    /// Time resolution of the measurement.
    pub hop_ms: f64,
}

/// Which stem leads.
#[derive(Clone, Debug, Serialize)]
pub struct Leaders {
    /// The stem with the most energy from 1 to 4 kHz.
    pub loudest_1k_4k: Option<String>,
    /// The stem with the highest integrated loudness.
    pub loudest_overall: Option<String>,
    /// Every stem, by its level from 1 to 4 kHz, highest first.
    pub by_1k_4k: Vec<String>,
    /// Every stem, by integrated loudness, highest first.
    pub by_loudness: Vec<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct StemReport {
    pub stems: Vec<StemSummary>,
    pub band_table: Vec<BandRow>,
    /// How masking candidates are picked.
    pub masking_rule: &'static str,
    pub masking: Vec<MaskingCandidate>,
    pub low_end: LowEndReport,
    pub ducking: Vec<DuckReport>,
    pub leaders: Leaders,
}

/// A stem holds this share of the power of all stems in a range, or more,
/// to count as strong there at a moment.
pub const STRONG_SHARE: f64 = 0.10;
/// A range counts as active at a moment when the stems' summed power there
/// is within this many dB of its mean over the song.
pub const ACTIVE_RANGE_DB: f64 = 20.0;
/// Pairs with at least this overlap are listed.
pub const MASKING_MIN_OVERLAP: f64 = 0.30;
/// And only when the moments they overlap add up to at least this long, so
/// a few frames around a click do not count.
pub const MASKING_MIN_SECONDS: f64 = 1.0;

const MASKING_RULE: &str = "Both stems hold at least 10 % of the stems' summed power in the range at the same moment (frames of about 90 ms), while the range is within 20 dB of its mean level. Ranges more than 60 dB under the loudest range are skipped. Overlap is the share of those active moments. Pairs at 30 % or more, overlapping for at least 1 s in total, are listed. This is a heuristic: masking is heard, and no book gives a threshold.";
const LOW_END_RULE: &str = "A bass stem holds at least 10 % of the stems' summed power from 20 to 200 Hz. Stems are picked by measured energy, not by name.";

/// What is measured once per stem.
struct Measured {
    spectrum: Spectrum,
    frames: Vec<[f64; 7]>,
    /// Time between two of `frames`.
    hop_s: f64,
    /// Per frame, the power in each third octave up to 200 Hz.
    low_frames: Vec<Vec<f64>>,
    summary: StemSummary,
    integrated: f64,
}

fn measure_stem(name: &str, track_id: Option<u64>, audio: &Audio, mix_lufs: Option<f64>) -> Measured {
    let spectrum = Spectrum::of(audio);
    let (hop_s, frames) = frame_range_powers(audio);
    let low: Vec<(f64, f64)> = low_bands(audio.sample_rate as f64 / 2.0).iter().map(|&(_, lo, hi)| (lo, hi)).collect();
    let (_, low_frames) = frame_band_powers(audio, &low);
    let samples = if audio.channels > 2 { audio.to_stereo() } else { audio.samples.to_vec() };
    let channels = audio.channels.min(2);
    let mut meter = LoudnessMeter::new(channels, audio.sample_rate, true);
    meter.push(&samples);
    let integrated = meter.integrated();
    let true_peak = super::loudness::true_peak_scan(&samples, channels).peak;
    let (mut peak, mut power, mut ll, mut rr, mut lr) = (0.0f64, 0.0f64, 0.0f64, 0.0f64, 0.0f64);
    for i in 0..audio.frames() {
        let (l, r) = audio.frame(i);
        let (l, r) = (l as f64, r as f64);
        peak = peak.max(l.abs()).max(r.abs());
        power += (l * l + r * r) / 2.0;
        ll += l * l;
        rr += r * r;
        lr += l * r;
    }
    let rms = power_db(power / audio.frames().max(1) as f64);
    let whole = spectrum.band(20.0, 20_000.0);
    let stereo = audio.is_stereo();
    let correlation = if !stereo || (ll <= 0.0 && rr <= 0.0) {
        None
    } else if ll * rr > 0.0 {
        finite2((lr / (ll * rr).sqrt()).clamp(-1.0, 1.0))
    } else {
        Some(0.0)
    };
    let summary = StemSummary {
        name: name.to_string(),
        track_id,
        integrated_lufs: finite2(integrated),
        relative_to_mix_lu: mix_lufs.and_then(|m| finite2(integrated - m)),
        ranges: range_levels(&spectrum),
        spectral_centroid_hz: spectrum.centroid_hz().and_then(finite2),
        crest_factor_db: finite2(amplitude_db(peak) - rms),
        true_peak_dbtp: finite2(amplitude_db(true_peak)),
        sample_peak_dbfs: finite2(amplitude_db(peak)),
        side_to_mid_db: if stereo { whole.side_to_mid_db_floor().and_then(finite2) } else { None },
        correlation,
        mono_loss_db: if stereo { mono_fold(audio).mono_loss_db } else { None },
        level_1k_4k_dbfs: finite2(power_db(spectrum.band(1000.0, 4000.0).channel_mean())),
    };
    Measured { spectrum, frames, hop_s, low_frames, summary, integrated }
}

/// The value at `fraction` (0 to 1) of sorted `values`, read between
/// neighbours.
fn quantile(sorted: &[f64], fraction: f64) -> Option<f64> {
    if sorted.is_empty() {
        return None;
    }
    let at = fraction * (sorted.len() - 1) as f64;
    let (lo, hi) = (at.floor() as usize, at.ceil() as usize);
    Some(sorted[lo] + (sorted[hi] - sorted[lo]) * (at - lo as f64))
}

fn band_table(stems: &[(String, &Measured)]) -> Vec<BandRow> {
    RANGES
        .iter()
        .map(|r| {
            let powers: Vec<f64> = stems.iter().map(|(_, m)| m.spectrum.band(r.low_hz, r.high_hz).channel_mean()).collect();
            let total: f64 = powers.iter().sum();
            BandRow {
                range: r.name,
                low_hz: r.low_hz,
                high_hz: r.high_hz,
                stems: stems
                    .iter()
                    .zip(&powers)
                    .map(|((name, _), &p)| BandCell {
                        stem: name.clone(),
                        level_dbfs: finite2(power_db(p)),
                        share_pct: if total > 0.0 { round2(100.0 * p / total) } else { 0.0 },
                    })
                    .collect(),
            }
        })
        .collect()
}

/// Masking candidates. See [`MASKING_RULE`].
fn masking(stems: &[(String, &Measured)]) -> Vec<MaskingCandidate> {
    let frames = stems.iter().map(|(_, m)| m.frames.len()).min().unwrap_or(0);
    let hop_s = stems.first().map_or(0.05, |(_, m)| m.hop_s);
    let sums: Vec<Vec<f64>> = (0..RANGES.len())
        .map(|ri| (0..frames).map(|f| stems.iter().map(|(_, m)| m.frames[f][ri]).sum()).collect())
        .collect();
    let means: Vec<f64> = sums.iter().map(|s| s.iter().sum::<f64>() / frames.max(1) as f64).collect();
    let loudest = means.iter().copied().fold(0.0, f64::max);
    let mut out = Vec::new();
    for (ri, r) in RANGES.iter().enumerate() {
        let (sum, mean) = (&sums[ri], means[ri]);
        // A range 60 dB under the loudest one holds only filter leakage.
        if mean <= 0.0 || mean < loudest * 1e-6 {
            continue;
        }
        let floor = (mean * 10f64.powf(-ACTIVE_RANGE_DB / 10.0)).max(loudest * 1e-6);
        let active: Vec<usize> = (0..frames).filter(|&f| sum[f] > 0.0 && sum[f] >= floor).collect();
        if active.is_empty() {
            continue;
        }
        for a in 0..stems.len() {
            for b in a + 1..stems.len() {
                let mut differences = Vec::new();
                for &f in &active {
                    let (pa, pb) = (stems[a].1.frames[f][ri], stems[b].1.frames[f][ri]);
                    if pa >= STRONG_SHARE * sum[f] && pb >= STRONG_SHARE * sum[f] {
                        differences.push(power_db(pa) - power_db(pb));
                    }
                }
                let overlap = differences.len() as f64 / active.len() as f64;
                if overlap < MASKING_MIN_OVERLAP || (differences.len() as f64) * hop_s < MASKING_MIN_SECONDS {
                    continue;
                }
                differences.sort_by(f64::total_cmp);
                out.push(MaskingCandidate {
                    range: r.name,
                    low_hz: r.low_hz,
                    high_hz: r.high_hz,
                    stem_a: stems[a].0.clone(),
                    stem_b: stems[b].0.clone(),
                    overlap_pct: round2(overlap * 100.0),
                    median_level_difference_db: round2(quantile(&differences, 0.5).unwrap_or(0.0)),
                });
            }
        }
    }
    out.sort_by(|x, y| {
        y.overlap_pct
            .total_cmp(&x.overlap_pct)
            .then(x.median_level_difference_db.abs().total_cmp(&y.median_level_difference_db.abs()))
    });
    out
}

fn low_end(stems: &[(String, &Measured)]) -> LowEndReport {
    let below: Vec<f64> = stems.iter().map(|(_, m)| m.spectrum.band(20.0, 200.0).channel_mean()).collect();
    let total: f64 = below.iter().sum();
    let bass: Vec<usize> = (0..stems.len()).filter(|&i| total > 0.0 && below[i] / total >= 0.10).collect();
    let nyquist = stems.first().map_or(22_050.0, |(_, m)| m.spectrum.nyquist());
    let bands: Vec<LowBand> = low_bands(nyquist)
        .into_iter()
        .map(|(center, low, high)| {
            let powers: Vec<f64> = bass.iter().map(|&i| stems[i].1.spectrum.band(low, high).channel_mean()).collect();
            let sum: f64 = powers.iter().sum();
            let shares: Vec<StemShare> = bass
                .iter()
                .zip(&powers)
                .map(|(&i, &p)| StemShare { stem: stems[i].0.clone(), share_pct: if sum > 0.0 { round2(100.0 * p / sum) } else { 0.0 } })
                .collect();
            let owner = shares.iter().find(|s| s.share_pct >= 60.0).map(|s| s.stem.clone());
            LowBand { center_hz: center, low_hz: round2(low), high_hz: round2(high), shares, owner }
        })
        .collect();
    let mut overlaps = Vec::new();
    for (index, band) in bands.iter().enumerate() {
        for (i, a) in band.shares.iter().enumerate() {
            for b in &band.shares[i + 1..] {
                if a.share_pct < 30.0 || b.share_pct < 30.0 {
                    continue;
                }
                let find = |name: &str| stems.iter().find(|(n, _)| n == name).map(|(_, m)| *m);
                if let (Some(ma), Some(mb)) = (find(&a.stem), find(&b.stem)) {
                    overlaps.push(LowOverlap {
                        center_hz: band.center_hz,
                        stem_a: a.stem.clone(),
                        stem_b: b.stem.clone(),
                        together_pct: round2(100.0 * together(ma, mb, index)),
                    });
                }
            }
        }
    }
    LowEndReport {
        overlap_rule: LOW_OVERLAP_RULE,
        overlaps,
        rule: LOW_END_RULE,
        bass_stems: bass
            .iter()
            .map(|&i| BassStem {
                name: stems[i].0.clone(),
                share_below_200_hz_pct: round2(100.0 * below[i] / total),
                peaks: peaks_between(&stems[i].1.spectrum, 25.0, 200.0, 3)
                    .into_iter()
                    .map(|(f, level)| {
                        let (note, cents) = nearest_note(f);
                        LowPeak { frequency_hz: f, note, cents: round2(cents), level_dbfs: level }
                    })
                    .collect(),
            })
            .collect(),
        bands,
    }
}

/// Time resolution of the duck measurement.
pub const DUCK_HOP_MS: f64 = 5.0;

/// Mean power per hop of `audio`, over both channels.
fn hop_powers(audio: &Audio, hop: usize) -> Vec<f64> {
    (0..audio.frames() / hop)
        .map(|h| {
            let mut sum = 0.0;
            for i in h * hop..(h + 1) * hop {
                let (l, r) = audio.frame(i);
                sum += ((l as f64).powi(2) + (r as f64).powi(2)) / 2.0;
            }
            sum / hop as f64
        })
        .collect()
}

/// Hits in the trigger: a 5 ms frame at most 30 dB under the trigger's
/// loudest frame that is at least 9 dB above the quietest of the 40 ms
/// before it. After a hit, the next 80 ms are skipped.
fn onsets(levels: &[f64]) -> Vec<usize> {
    let peak = levels.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    if !peak.is_finite() {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut i = 1;
    while i < levels.len() {
        let before = levels[i.saturating_sub(8)..i].iter().copied().fold(f64::INFINITY, f64::min);
        if levels[i] >= peak - 30.0 && levels[i] - before.max(-200.0) >= 9.0 {
            out.push(i);
            i += 16;
        } else {
            i += 1;
        }
    }
    out
}

/// Measures how deep `target` dips after each hit of `trigger`, and how fast
/// it recovers. With `unducked` (the target rendered without the duck), the
/// gain is the ratio of the two. Without it, the gain is the target's level
/// against its mean level over the 20 ms before the hit. The depth is the
/// lowest gain between a hit and the next (or 1 s), under that reference.
pub fn measure_duck(target_name: &str, trigger_name: &str, target: &Audio, trigger: &Audio, unducked: Option<&Audio>) -> DuckReport {
    let hop = ((DUCK_HOP_MS / 1000.0) * target.sample_rate as f64).round().max(1.0) as usize;
    let trigger_levels: Vec<f64> = hop_powers(trigger, hop).into_iter().map(power_db).collect();
    let target_power = hop_powers(target, hop);
    let gain: Vec<f64> = match unducked {
        Some(u) => {
            let reference = hop_powers(u, hop);
            let loudest = reference.iter().copied().fold(0.0, f64::max);
            target_power
                .iter()
                .zip(&reference)
                .map(|(&t, &u)| if u > loudest * 1e-6 && u > 0.0 { power_db(t) - power_db(u) } else { f64::NAN })
                .collect()
        }
        None => {
            let loudest = target_power.iter().copied().fold(0.0, f64::max);
            target_power.iter().map(|&t| if t > loudest * 1e-6 && t > 0.0 { power_db(t) } else { f64::NAN }).collect()
        }
    };
    let n = gain.len().min(trigger_levels.len());
    let hits = onsets(&trigger_levels[..n]);
    let (mut depths, mut recoveries, mut deepest_times, mut not_recovered) = (Vec::new(), Vec::new(), Vec::new(), 0usize);
    for (k, &o) in hits.iter().enumerate() {
        let end = hits.get(k + 1).copied().unwrap_or(n).min(o + (1000.0 / DUCK_HOP_MS) as usize).min(n);
        let baseline = if unducked.is_some() {
            0.0
        } else {
            let before: Vec<f64> = gain[o.saturating_sub(4)..o].iter().copied().filter(|g| g.is_finite()).collect();
            if before.is_empty() {
                continue;
            }
            before.iter().sum::<f64>() / before.len() as f64
        };
        let Some((deepest, low)) = (o..end).filter(|&j| gain[j].is_finite()).map(|j| (j, gain[j])).min_by(|a, b| a.1.total_cmp(&b.1)) else {
            continue;
        };
        let depth = (baseline - low).max(0.0);
        depths.push(depth);
        deepest_times.push((deepest - o) as f64 * DUCK_HOP_MS);
        match (deepest..end).find(|&j| gain[j].is_finite() && gain[j] >= baseline - 0.1 * depth) {
            Some(j) => recoveries.push((j - o) as f64 * DUCK_HOP_MS),
            None => not_recovered += 1,
        }
    }
    for list in [&mut depths, &mut recoveries, &mut deepest_times] {
        list.sort_by(f64::total_cmp);
    }
    let q = |list: &[f64], f: f64| quantile(list, f).map(round2);
    DuckReport {
        trigger_track_id: None,
        target: target_name.to_string(),
        trigger: trigger_name.to_string(),
        method: if unducked.is_some() { "against_unducked" } else { "own_level" },
        onsets: hits.len(),
        measured: depths.len(),
        depth_db_median: q(&depths, 0.5),
        depth_db_p25: q(&depths, 0.25),
        depth_db_p75: q(&depths, 0.75),
        time_to_deepest_ms_median: q(&deepest_times, 0.5),
        recovery_ms_median: q(&recoveries, 0.5),
        recovery_ms_p25: q(&recoveries, 0.25),
        recovery_ms_p75: q(&recoveries, 0.75),
        not_recovered,
        hop_ms: DUCK_HOP_MS,
    }
}

/// The stem report. `mix_level` gives the mix loudness the stems are
/// compared with.
pub fn stem_report(_mix: &Audio, mix_level: &LevelReport, stems: &[Stem], ducks: &[DuckInput]) -> StemReport {
    let measured: Vec<Measured> = std::thread::scope(|scope| {
        let handles: Vec<_> = stems
            .iter()
            .map(|s| scope.spawn(move || measure_stem(s.name, s.track_id, &s.audio, mix_level.integrated_lufs)))
            .collect();
        handles.into_iter().map(|h| h.join().expect("stem")).collect()
    });
    let named: Vec<(String, &Measured)> = stems.iter().map(|s| s.name.to_string()).zip(measured.iter()).collect();

    let ducking = ducks
        .iter()
        .filter_map(|d| {
            let target = stems.iter().find(|s| s.name == d.target)?;
            let trigger = match d.trigger_audio {
                Some(audio) => audio,
                None => stems.iter().find(|s| s.name == d.trigger)?.audio,
            };
            let report = measure_duck(d.target, d.trigger, &target.audio, &trigger, d.unducked.as_ref());
            Some(DuckReport { trigger_track_id: d.trigger_track_id, ..report })
        })
        .collect();

    let mut by_1k_4k: Vec<(String, f64)> = named
        .iter()
        .map(|(n, m)| (n.clone(), m.summary.level_1k_4k_dbfs.unwrap_or(f64::NEG_INFINITY)))
        .collect();
    by_1k_4k.sort_by(|a, b| b.1.total_cmp(&a.1));
    let mut by_loudness: Vec<(String, f64)> = named.iter().map(|(n, m)| (n.clone(), m.integrated)).collect();
    by_loudness.sort_by(|a, b| b.1.total_cmp(&a.1));
    let first = |list: &[(String, f64)]| list.first().filter(|(_, v)| v.is_finite()).map(|(n, _)| n.clone());

    StemReport {
        band_table: band_table(&named),
        masking_rule: MASKING_RULE,
        masking: masking(&named),
        low_end: low_end(&named),
        ducking,
        leaders: Leaders {
            loudest_1k_4k: first(&by_1k_4k),
            loudest_overall: first(&by_loudness),
            by_1k_4k: by_1k_4k.into_iter().map(|(n, _)| n).collect(),
            by_loudness: by_loudness.into_iter().map(|(n, _)| n).collect(),
        },
        stems: measured.into_iter().map(|m| m.summary).collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analysis::level::level_report;
    use crate::analysis::signals::{interleave, sine, white_noise};

    const RATE: u32 = 48_000;

    fn stereo(mono: &[f32]) -> Vec<f32> {
        interleave(mono, mono)
    }

    /// A 400 Hz tone ducked after each hit of a trigger every 0.5 s: down
    /// `depth_db` at once, held 20 ms, then back with a time constant of
    /// 50 ms. Returns (target, trigger, unducked).
    fn ducked_pair(depth_db: f64) -> (Vec<f32>, Vec<f32>, Vec<f32>) {
        let frames = RATE as usize * 10;
        let tone = sine(400.0, 0.4, 0.0, frames, RATE);
        let hit_every = RATE as usize / 2;
        let first = RATE as usize / 4;
        let mut trigger = vec![0.0f32; frames];
        let mut ducked = tone.clone();
        for i in 0..frames {
            if i < first {
                continue;
            }
            let since = (i - first) % hit_every;
            let t = since as f64 / RATE as f64;
            // The trigger: a 60 Hz burst that decays over 50 ms.
            if t < 0.08 {
                trigger[i] = (0.8 * (-t / 0.02).exp() * (2.0 * std::f64::consts::PI * 60.0 * t).sin()) as f32;
            }
            let gain_db = if t < 0.02 { -depth_db } else { -depth_db * (-(t - 0.02) / 0.05).exp() };
            ducked[i] = (tone[i] as f64 * 10f64.powf(gain_db / 20.0)) as f32;
        }
        (stereo(&ducked), stereo(&trigger), stereo(&tone))
    }

    #[test]
    fn a_synthetic_duck_reads_its_depth_and_recovery_against_the_unducked_stem() {
        let (target, trigger, unducked) = ducked_pair(6.0);
        let (t, g, u) = (Audio::new(&target, 2, RATE), Audio::new(&trigger, 2, RATE), Audio::new(&unducked, 2, RATE));
        let report = measure_duck("pad", "kick", &t, &g, Some(&u));
        assert_eq!(report.onsets, 20, "{report:?}");
        assert!((report.depth_db_median.unwrap() - 6.0).abs() < 0.1, "{report:?}");
        assert!((report.depth_db_p75.unwrap() - report.depth_db_p25.unwrap()).abs() < 0.1, "{report:?}");
        // Back within 0.6 dB at 20 ms + 50 ms · ln 10 = 135 ms.
        assert!((report.recovery_ms_median.unwrap() - 135.0).abs() <= 10.0, "{report:?}");
        assert_eq!(report.not_recovered, 0);
        assert_eq!(report.method, "against_unducked");
    }

    #[test]
    fn a_synthetic_duck_on_a_steady_tone_reads_the_same_from_its_own_level() {
        let (target, trigger, _) = ducked_pair(3.0);
        let (t, g) = (Audio::new(&target, 2, RATE), Audio::new(&trigger, 2, RATE));
        let report = measure_duck("bass", "kick", &t, &g, None);
        assert!((report.depth_db_median.unwrap() - 3.0).abs() < 0.15, "{report:?}");
        assert!((report.recovery_ms_median.unwrap() - 135.0).abs() <= 10.0, "{report:?}");
        assert_eq!(report.method, "own_level");
    }

    #[test]
    fn two_stems_in_the_same_range_at_the_same_time_are_a_masking_candidate() {
        let frames = RATE as usize * 4;
        // Two tones in the mids, both playing all the time at levels 2 dB
        // apart, and a third stem in the air that overlaps neither.
        let a = stereo(&sine(800.0, 0.3, 0.0, frames, RATE));
        let b = stereo(&sine(1200.0, 0.3 * 10f64.powf(-2.0 / 20.0), 0.0, frames, RATE));
        let c = stereo(&sine(9000.0, 0.3, 0.0, frames, RATE));
        let mix: Vec<f32> = (0..a.len()).map(|i| a[i] + b[i] + c[i]).collect();
        let stems = [
            Stem { name: "keys", track_id: None, audio: Audio::new(&a, 2, RATE) },
            Stem { name: "guitar", track_id: None, audio: Audio::new(&b, 2, RATE) },
            Stem { name: "shaker", track_id: None, audio: Audio::new(&c, 2, RATE) },
        ];
        let mix_audio = Audio::new(&mix, 2, RATE);
        let report = stem_report(&mix_audio, &level_report(&mix_audio), &stems, &[]);
        assert_eq!(report.masking.len(), 1, "{:?}", report.masking);
        let m = &report.masking[0];
        assert_eq!((m.range, m.stem_a.as_str(), m.stem_b.as_str()), ("mids", "keys", "guitar"));
        assert!(m.overlap_pct > 95.0, "{m:?}");
        assert!((m.median_level_difference_db - 2.0).abs() < 0.3, "{m:?}");
        let mids = report.band_table.iter().find(|r| r.range == "mids").unwrap();
        let keys = mids.stems.iter().find(|s| s.stem == "keys").unwrap();
        // 10^0.2 / (1 + 10^-0.2 ... ): keys hold 1 / (1 + 10^(-0.2)) of the mids.
        assert!((keys.share_pct - 100.0 / (1.0 + 10f64.powf(-0.2))).abs() < 1.0, "{keys:?}");
        assert_eq!(report.leaders.loudest_1k_4k.as_deref(), Some("guitar"));
    }

    #[test]
    fn stems_that_take_turns_are_not_masking_candidates() {
        let frames = RATE as usize * 4;
        let mut a = sine(800.0, 0.3, 0.0, frames, RATE);
        let mut b = sine(1200.0, 0.3, 0.0, frames, RATE);
        // A plays the first half, B the second.
        a[frames / 2..].fill(0.0);
        b[..frames / 2].fill(0.0);
        let (a, b) = (stereo(&a), stereo(&b));
        let mix: Vec<f32> = a.iter().zip(&b).map(|(x, y)| x + y).collect();
        let stems = [Stem { name: "a", track_id: None, audio: Audio::new(&a, 2, RATE) }, Stem { name: "b", track_id: None, audio: Audio::new(&b, 2, RATE) }];
        let mix_audio = Audio::new(&mix, 2, RATE);
        let report = stem_report(&mix_audio, &level_report(&mix_audio), &stems, &[]);
        assert!(report.masking.is_empty(), "{:?}", report.masking);
    }

    #[test]
    fn bass_stems_are_picked_by_energy_and_their_fundamentals_found() {
        let frames = RATE as usize * 4;
        let kick = stereo(&sine(55.0, 0.5, 0.0, frames, RATE));
        let bass = stereo(&sine(98.0, 0.5, 0.0, frames, RATE));
        let hats = stereo(&white_noise(frames, 0.05, 9).iter().map(|x| x * 0.5).collect::<Vec<f32>>());
        let mix: Vec<f32> = (0..kick.len()).map(|i| kick[i] + bass[i] + hats[i]).collect();
        let stems = [
            Stem { name: "sub thing", track_id: None, audio: Audio::new(&kick, 2, RATE) },
            Stem { name: "low", track_id: None, audio: Audio::new(&bass, 2, RATE) },
            Stem { name: "bass", track_id: None, audio: Audio::new(&hats, 2, RATE) },
        ];
        let mix_audio = Audio::new(&mix, 2, RATE);
        let report = stem_report(&mix_audio, &level_report(&mix_audio), &stems, &[]);
        let names: Vec<&str> = report.low_end.bass_stems.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["sub thing", "low"], "a stem called bass with no low end is not a bass stem");
        let low = &report.low_end.bass_stems[1];
        assert!((low.peaks[0].frequency_hz - 98.0).abs() < 0.5, "{low:?}");
        assert_eq!(low.peaks[0].note, "G2");
        let band_50 = report.low_end.bands.iter().find(|b| b.center_hz == 50.0).unwrap();
        assert_eq!(band_50.owner.as_deref(), Some("sub thing"));
        let band_100 = report.low_end.bands.iter().find(|b| b.center_hz == 100.0).unwrap();
        assert_eq!(band_100.owner.as_deref(), Some("low"));
    }

    #[test]
    fn a_stem_reads_its_level_against_the_mix() {
        let frames = RATE as usize * 4;
        let a = stereo(&white_noise(frames, 0.1, 1));
        let b = stereo(&white_noise(frames, 0.1, 2));
        let mix: Vec<f32> = a.iter().zip(&b).map(|(x, y)| x + y).collect();
        let stems = [Stem { name: "a", track_id: None, audio: Audio::new(&a, 2, RATE) }, Stem { name: "b", track_id: None, audio: Audio::new(&b, 2, RATE) }];
        let mix_audio = Audio::new(&mix, 2, RATE);
        let report = stem_report(&mix_audio, &level_report(&mix_audio), &stems, &[]);
        // Two unrelated stems of equal level: each is 3 dB under the mix.
        for s in &report.stems {
            assert!((s.relative_to_mix_lu.unwrap() + 3.01).abs() < 0.15, "{s:?}");
            assert!(s.true_peak_dbtp.unwrap() >= s.sample_peak_dbfs.unwrap());
            assert!((s.correlation.unwrap() - 1.0).abs() < 1e-6);
            assert!(s.mono_loss_db.unwrap().abs() < 0.01);
        }
    }
}

#[cfg(test)]
mod peak_tests {
    use super::*;
    use crate::analysis::level::level_report;
    use crate::analysis::signals::stereo_sine;

    #[test]
    fn each_stem_reads_its_own_peaks() {
        let loud = stereo_sine(997.0, -3.0, 2.0, 48_000);
        let quiet = stereo_sine(997.0, -20.0, 2.0, 48_000);
        let mix: Vec<f32> = loud.iter().zip(&quiet).map(|(a, b)| a + b).collect();
        let stems = [
            Stem { name: "loud", track_id: Some(1), audio: Audio::new(&loud, 2, 48_000) },
            Stem { name: "quiet", track_id: Some(2), audio: Audio::new(&quiet, 2, 48_000) },
        ];
        let mix_audio = Audio::new(&mix, 2, 48_000);
        let report = stem_report(&mix_audio, &level_report(&mix_audio), &stems, &[]);
        assert!((report.stems[0].sample_peak_dbfs.unwrap() + 3.0).abs() < 0.01);
        assert!((report.stems[1].true_peak_dbtp.unwrap() + 20.0).abs() < 0.2);
        assert_eq!(report.stems[1].track_id, Some(2));
    }
}

#[cfg(test)]
mod low_overlap_tests {
    use super::*;
    use crate::analysis::level::level_report;
    use crate::analysis::signals::{interleave, sine};

    const RATE: u32 = 44_100;

    /// Two 80 Hz parts that play in turns (each 250 ms on, 250 ms off, the
    /// second offset by 250 ms), or both all the time.
    fn pair(alternate: bool) -> (Vec<f32>, Vec<f32>) {
        let frames = RATE as usize * 8;
        let mut a = sine(80.0, 0.4, 0.0, frames, RATE);
        let mut b = sine(82.0, 0.35, 0.0, frames, RATE);
        if alternate {
            let half = RATE as usize / 4;
            for i in 0..frames {
                let on_a = (i / half).is_multiple_of(2);
                // A 5 ms fade at each edge keeps the switch from clicking.
                let edge = (i % half).min(half - 1 - i % half) as f32 / (RATE as f32 * 0.005);
                let g = edge.min(1.0);
                if on_a { a[i] *= g; b[i] = 0.0 } else { b[i] *= g; a[i] = 0.0 }
            }
        }
        (interleave(&a, &a), interleave(&b, &b))
    }

    fn overlap(alternate: bool) -> LowOverlap {
        let (a, b) = pair(alternate);
        let mix: Vec<f32> = a.iter().zip(&b).map(|(x, y)| x + y).collect();
        let stems = [
            Stem { name: "Kick", track_id: Some(1), audio: Audio::new(&a, 2, RATE) },
            Stem { name: "Bass", track_id: Some(2), audio: Audio::new(&b, 2, RATE) },
        ];
        let m = Audio::new(&mix, 2, RATE);
        let report = stem_report(&m, &level_report(&m), &stems, &[]);
        report.low_end.overlaps.iter().find(|o| o.center_hz == 80.0).cloned().expect("the two share 80 Hz")
    }

    #[test]
    fn parts_that_take_turns_rarely_sound_together() {
        let o = overlap(true);
        assert!(o.together_pct < 30.0, "{o:?}");
    }

    #[test]
    fn parts_that_play_at_once_sound_together_all_the_time() {
        let o = overlap(false);
        assert!(o.together_pct > 95.0, "{o:?}");
    }
}

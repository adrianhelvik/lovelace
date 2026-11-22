//! Delivery profiles: the loudness, peak, crest and tone targets the checks
//! compare against. The profiles are data, read from `profiles.json` next to
//! this file, so a target changes without a code change. Each target carries
//! its advice and sources, which the findings quote.

use serde::{Deserialize, Serialize};

use super::spectrum::{round2, BandLevel};
use super::RANGES;

const PROFILES_JSON: &str = include_str!("profiles.json");

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Profile {
    pub id: String,
    pub name: String,
    pub description: String,
    pub loudness: LoudnessTarget,
    pub true_peak: PeakTarget,
    /// Where the sample peak of a mix should sit, for a mix that leaves
    /// headroom. `null` when the profile does not ask for it.
    pub sample_peak: Option<SamplePeakTarget>,
    pub crest_factor: CrestTarget,
    pub tonal_target: TonalTarget,
}

/// Integrated loudness. A profile has a target, or a lower or upper bound,
/// or none of them.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct LoudnessTarget {
    pub target_lufs: Option<f64>,
    pub min_lufs: Option<f64>,
    pub max_lufs: Option<f64>,
    pub advice: String,
    pub sources: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct PeakTarget {
    pub ceiling_dbtp: f64,
    pub advice: String,
    pub sources: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct SamplePeakTarget {
    pub highest_dbfs: f64,
    pub lowest_dbfs: f64,
    pub advice: String,
    pub sources: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct CrestTarget {
    pub min_db: Option<f64>,
    pub max_db: Option<f64>,
    pub advice: String,
    pub sources: Vec<String>,
}

/// A straight line over the third-octave levels, with a tolerance.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct TonalTarget {
    /// In the convention of [`super::spectrum::tilt_db_per_octave`]: 0 is pink noise.
    pub tilt_db_per_octave: f64,
    pub tilt_tolerance_db_per_octave: f64,
    /// How far a named range may sit from the line, in dB.
    pub range_tolerance_db: f64,
    /// The band centres the line is fitted over and the ranges are judged
    /// in. Outside them the deviation is reported without a verdict.
    #[serde(default = "default_span_low")]
    pub span_low_hz: f64,
    #[serde(default = "default_span_high")]
    pub span_high_hz: f64,
    pub note: String,
    #[serde(default)]
    pub sources: Vec<String>,
}

fn default_span_low() -> f64 {
    super::spectrum::TILT_FIT_LOW_HZ
}

fn default_span_high() -> f64 {
    super::spectrum::TILT_FIT_HIGH_HZ
}

/// Every profile in `profiles.json`.
pub fn all() -> Vec<Profile> {
    serde_json::from_str(PROFILES_JSON).expect("profiles.json is valid")
}

/// The profile with `id`, such as `streaming`, `club` or `mix`.
pub fn by_id(id: &str) -> Option<Profile> {
    all().into_iter().find(|p| p.id == id)
}

/// How far one named range sits from the tonal target.
#[derive(Clone, Debug, Serialize)]
pub struct RangeDeviation {
    pub name: &'static str,
    /// Mean of the third-octave deviations of the bands whose centre falls
    /// in the range, in dB. Positive means more energy than the line.
    pub deviation_db: Option<f64>,
    /// True when the range has bands inside the target's span, so it is
    /// judged. Only those bands count for the verdict.
    pub judged: bool,
    /// True when the judged bands sit, on average, further from the line
    /// than the tolerance. Always false for a range that is not judged.
    pub outside_tolerance: bool,
}

/// The mix against the tonal target.
#[derive(Clone, Debug, Serialize)]
pub struct TargetDeviation {
    pub tilt_target_db_per_octave: f64,
    pub tilt_tolerance_db_per_octave: f64,
    pub range_tolerance_db: f64,
    pub span_low_hz: f64,
    pub span_high_hz: f64,
    /// The tilt fitted over the target's span only.
    pub tilt_in_span_db_per_octave: Option<f64>,
    /// That tilt minus the target tilt.
    pub tilt_deviation_db_per_octave: Option<f64>,
    pub ranges: Vec<RangeDeviation>,
    pub note: String,
    pub sources: Vec<String>,
}

/// Places the target line at the mean level of the bands inside the target's
/// span, then reads how far each band and each range sits from it.
pub fn target_deviation(target: &TonalTarget, bands: &[BandLevel]) -> TargetDeviation {
    let slope = target.tilt_db_per_octave;
    let in_span = |b: &BandLevel| (target.span_low_hz..=target.span_high_hz).contains(&b.center_hz);
    let fit: Vec<(f64, f64)> = bands.iter().filter(|b| in_span(b)).filter_map(|b| b.level_dbfs.map(|l| (b.center_hz.log2(), l))).collect();
    let offset = (!fit.is_empty()).then(|| fit.iter().map(|(x, y)| y - slope * x).sum::<f64>() / fit.len() as f64);
    let tilt = super::spectrum::fit_line(&fit).map(|(s, _)| s);
    let mean = |list: &[f64]| (!list.is_empty()).then(|| list.iter().sum::<f64>() / list.len() as f64);
    let ranges = RANGES
        .iter()
        .map(|r| {
            let deviation = |only_span: bool| -> Vec<f64> {
                let Some(c) = offset else { return Vec::new() };
                bands
                    .iter()
                    .filter(|b| b.center_hz >= r.low_hz && b.center_hz < r.high_hz && (!only_span || in_span(b)))
                    .filter_map(|b| b.level_dbfs.map(|l| l - (c + slope * b.center_hz.log2())))
                    .collect()
            };
            let all = mean(&deviation(false));
            let judged = mean(&deviation(true));
            RangeDeviation {
                name: r.name,
                deviation_db: all.map(round2),
                judged: judged.is_some(),
                outside_tolerance: judged.is_some_and(|d| d.abs() > target.range_tolerance_db),
            }
        })
        .collect();
    TargetDeviation {
        tilt_target_db_per_octave: slope,
        tilt_tolerance_db_per_octave: target.tilt_tolerance_db_per_octave,
        range_tolerance_db: target.range_tolerance_db,
        span_low_hz: target.span_low_hz,
        span_high_hz: target.span_high_hz,
        tilt_in_span_db_per_octave: tilt.map(round2),
        tilt_deviation_db_per_octave: tilt.map(|t| round2(t - slope)),
        ranges,
        note: target.note.clone(),
        sources: target.sources.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analysis::signals::pink_noise;
    use crate::analysis::spectrum::{third_octaves, Spectrum};
    use crate::analysis::Audio;

    #[test]
    fn the_three_profiles_load_from_the_data_file() {
        let ids: Vec<String> = all().into_iter().map(|p| p.id).collect();
        assert_eq!(ids, ["streaming", "club", "mix"]);
        let streaming = by_id("streaming").unwrap();
        assert_eq!(streaming.loudness.target_lufs, Some(-14.0));
        assert_eq!(streaming.true_peak.ceiling_dbtp, -1.0);
        assert!(streaming.loudness.advice.contains("Apple Music at -16 LUFS"));
    }

    #[test]
    fn noise_shaped_like_released_music_sits_on_the_streaming_target() {
        // Power per hertz falling 5 dB per octave: -2 dB per octave in third
        // octaves, the slope Pestana and colleagues measured from 100 Hz to 4 kHz.
        let noise = crate::analysis::signals::shaped_noise(1 << 20, 44_100, 0.1, 3, |f| {
            if f < 10.0 { 0.0 } else { f.powf(-5.0 / 3.0103) }
        });
        let bands = third_octaves(&Spectrum::of(&Audio::new(&noise, 1, 44_100)));
        let deviation = target_deviation(&by_id("streaming").unwrap().tonal_target, &bands);
        assert_eq!((deviation.span_low_hz, deviation.span_high_hz), (100.0, 4000.0));
        assert!(deviation.tilt_deviation_db_per_octave.unwrap().abs() < 0.15, "{deviation:?}");
        for range in deviation.ranges.iter().filter(|r| r.judged) {
            assert!(range.deviation_db.unwrap().abs() < 1.0, "{range:?}");
            assert!(!range.outside_tolerance);
        }
        // The sub and the air lie outside 100 Hz to 4 kHz, so they get no verdict.
        let sub = deviation.ranges.iter().find(|r| r.name == "sub").unwrap();
        assert!(!sub.judged && !sub.outside_tolerance);
    }

    #[test]
    fn pink_noise_reads_brighter_than_released_music() {
        let noise = pink_noise(1 << 20, 44_100, 0.1, 3);
        let bands = third_octaves(&Spectrum::of(&Audio::new(&noise, 1, 44_100)));
        let deviation = target_deviation(&by_id("streaming").unwrap().tonal_target, &bands);
        assert!((deviation.tilt_deviation_db_per_octave.unwrap() - 2.0).abs() < 0.2, "{deviation:?}");
    }
}

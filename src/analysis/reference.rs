//! The mix against a reference track: the books' main tool for tonal
//! balance.
//!
//! The reference is brought to the mix's integrated loudness first (one
//! gain for the whole track), so a louder reference does not read as
//! brighter or fuller. Then the third-octave spectrum, the seven ranges, the
//! tilt, the loudness range, the crest factor, the width per range and the
//! split of the low end are compared. Every difference is mix minus
//! reference: positive means the mix has more.

use serde::Serialize;

use super::level::{level_report, DynamicsReport, LevelReport};
use super::spectrum::{range_levels, round2, third_octave_bands, third_octaves, tilt_db_per_octave, Spectrum};
use super::stereo::{stereo_report, StereoReport};
use super::{finite2, Audio, Options, RANGES};

#[derive(Clone, Debug, Serialize)]
pub struct BandDifference {
    pub center_hz: f64,
    /// Level of the mix in the band.
    pub mix_dbfs: Option<f64>,
    /// Level of the reference after the loudness match.
    pub reference_dbfs: Option<f64>,
    pub difference_db: Option<f64>,
}

#[derive(Clone, Debug, Serialize)]
pub struct RangeDifference {
    pub name: &'static str,
    pub low_hz: f64,
    pub high_hz: f64,
    pub difference_db: Option<f64>,
    /// Side over mid in the mix minus the same in the reference.
    pub side_to_mid_difference_db: Option<f64>,
}

#[derive(Clone, Debug, Serialize)]
pub struct LowSplit {
    pub center_hz: f64,
    /// The band's share of the power from 20 to 200 Hz, in the mix.
    pub mix_pct: f64,
    pub reference_pct: f64,
}

#[derive(Clone, Debug, Serialize)]
pub struct ReferenceComparison {
    pub reference_sample_rate_hz: u32,
    pub reference_duration_s: f64,
    pub reference_integrated_lufs: Option<f64>,
    /// The gain applied to the reference to match the mix's loudness.
    pub match_gain_db: Option<f64>,
    pub third_octaves: Vec<BandDifference>,
    pub ranges: Vec<RangeDifference>,
    pub tilt_difference_db_per_octave: Option<f64>,
    pub loudness_range_difference_lu: Option<f64>,
    pub crest_factor_difference_db: Option<f64>,
    pub peak_to_loudness_ratio_difference_db: Option<f64>,
    pub low_end_split: Vec<LowSplit>,
    pub reference_level: LevelReport,
}

fn low_split(spectrum: &Spectrum) -> Vec<(f64, f64)> {
    let bands: Vec<(f64, f64)> = third_octave_bands(spectrum.nyquist())
        .into_iter()
        .filter(|&(c, _, _)| c <= 200.0)
        .map(|(c, lo, hi)| (c, spectrum.band(lo, hi).channel_mean()))
        .collect();
    let total: f64 = bands.iter().map(|b| b.1).sum();
    bands.into_iter().map(|(c, p)| (c, if total > 0.0 { 100.0 * p / total } else { 0.0 })).collect()
}

pub fn compare(
    mix: &Audio,
    mix_spectrum: &Spectrum,
    mix_level: &LevelReport,
    mix_stereo: Option<&StereoReport>,
    _mix_dynamics: &DynamicsReport,
    reference: &Audio,
    options: &Options,
) -> ReferenceComparison {
    let ref_spectrum = Spectrum::of(reference);
    let ref_level = level_report(reference);
    let gain = match (mix_level.integrated_lufs, ref_level.integrated_lufs) {
        (Some(m), Some(r)) => Some(m - r),
        _ => None,
    };
    let shift = gain.unwrap_or(0.0);
    let mix_bands = third_octaves(mix_spectrum);
    let ref_bands = third_octaves(&ref_spectrum);
    let third = mix_bands
        .iter()
        .map(|m| {
            let r = ref_bands.iter().find(|b| b.center_hz == m.center_hz);
            let reference = r.and_then(|r| r.level_dbfs).map(|l| round2(l + shift));
            BandDifference {
                center_hz: m.center_hz,
                mix_dbfs: m.level_dbfs,
                reference_dbfs: reference,
                difference_db: match (m.level_dbfs, reference) {
                    (Some(a), Some(b)) => Some(round2(a - b)),
                    _ => None,
                },
            }
        })
        .collect();
    let ref_stereo = (mix.is_stereo() && reference.is_stereo())
        .then(|| stereo_report(reference, &ref_spectrum, options.low_end_crossover_hz));
    let mix_ranges = range_levels(mix_spectrum);
    let ref_ranges = range_levels(&ref_spectrum);
    let ranges = RANGES
        .iter()
        .enumerate()
        .map(|(i, r)| RangeDifference {
            name: r.name,
            low_hz: r.low_hz,
            high_hz: r.high_hz,
            difference_db: match (mix_ranges[i].level_dbfs, ref_ranges[i].level_dbfs) {
                (Some(a), Some(b)) => finite2(a - (b + shift)),
                _ => None,
            },
            side_to_mid_difference_db: match (mix_stereo, ref_stereo.as_ref()) {
                (Some(m), Some(r)) => match (m.ranges[i].side_to_mid_db, r.ranges[i].side_to_mid_db) {
                    (Some(a), Some(b)) => finite2(a - b),
                    _ => None,
                },
                _ => None,
            },
        })
        .collect();
    let difference = |a: Option<f64>, b: Option<f64>| match (a, b) {
        (Some(a), Some(b)) => finite2(a - b),
        _ => None,
    };
    let mix_split = low_split(mix_spectrum);
    let ref_split = low_split(&ref_spectrum);
    ReferenceComparison {
        reference_sample_rate_hz: reference.sample_rate,
        reference_duration_s: round2(reference.duration_s()),
        reference_integrated_lufs: ref_level.integrated_lufs,
        match_gain_db: gain.and_then(finite2),
        third_octaves: third,
        ranges,
        tilt_difference_db_per_octave: difference(tilt_db_per_octave(&mix_bands), tilt_db_per_octave(&ref_bands)),
        loudness_range_difference_lu: finite2(mix_level.loudness_range_lu - ref_level.loudness_range_lu),
        crest_factor_difference_db: difference(mix_level.crest_factor_db, ref_level.crest_factor_db),
        peak_to_loudness_ratio_difference_db: difference(mix_level.peak_to_loudness_ratio_db, ref_level.peak_to_loudness_ratio_db),
        low_end_split: mix_split
            .iter()
            .filter_map(|&(c, m)| ref_split.iter().find(|r| r.0 == c).map(|r| LowSplit { center_hz: c, mix_pct: round2(m), reference_pct: round2(r.1) }))
            .collect(),
        reference_level: ref_level,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analysis::level::{dynamics_report, level_report};
    use crate::analysis::signals::{interleave, pink_noise};

    const RATE: u32 = 44_100;

    #[test]
    fn a_quieter_copy_of_the_mix_matches_it_after_the_loudness_match() {
        let frames = RATE as usize * 8;
        let l = pink_noise(frames, RATE, 0.1, 1);
        let r = pink_noise(frames, RATE, 0.1, 2);
        let mix = interleave(&l, &r);
        let quiet: Vec<f32> = mix.iter().map(|x| x * 0.25).collect();
        let (m, q) = (Audio::new(&mix, 2, RATE), Audio::new(&quiet, 2, RATE));
        let spectrum = Spectrum::of(&m);
        let level = level_report(&m);
        let stereo = stereo_report(&m, &spectrum, 120.0);
        let c = compare(&m, &spectrum, &level, Some(&stereo), &dynamics_report(&m), &q, &Options::default());
        assert!((c.match_gain_db.unwrap() - 12.04).abs() < 0.05, "{:?}", c.match_gain_db);
        for band in &c.third_octaves {
            assert!(band.difference_db.unwrap().abs() < 0.05, "{band:?}");
        }
        for range in &c.ranges {
            assert!(range.difference_db.unwrap().abs() < 0.05, "{range:?}");
            assert!(range.side_to_mid_difference_db.unwrap().abs() < 0.05, "{range:?}");
        }
        assert!(c.crest_factor_difference_db.unwrap().abs() < 0.01);
    }

    #[test]
    fn a_brighter_mix_reads_brighter_than_its_reference() {
        let frames = RATE as usize * 8;
        let l = pink_noise(frames, RATE, 0.1, 1);
        let r = pink_noise(frames, RATE, 0.1, 2);
        let reference = interleave(&l, &r);
        // The mix adds a 10 kHz-and-up shelf: white noise high-passed by a
        // steep filter is close enough for this test.
        let mut chain = crate::analysis::level::Chain::band(8000.0, 30_000.0, RATE as f64);
        let hiss: Vec<f32> = crate::analysis::signals::white_noise(frames, 0.15, 3)
            .into_iter()
            .map(|x| chain.run(x as f64) as f32)
            .collect();
        let mix: Vec<f32> = reference.iter().enumerate().map(|(i, x)| x + hiss[i / 2]).collect();
        let (m, rf) = (Audio::new(&mix, 2, RATE), Audio::new(&reference, 2, RATE));
        let spectrum = Spectrum::of(&m);
        let level = level_report(&m);
        let c = compare(&m, &spectrum, &level, None, &dynamics_report(&m), &rf, &Options::default());
        let air = c.ranges.iter().find(|r| r.name == "air").unwrap();
        let mids = c.ranges.iter().find(|r| r.name == "mids").unwrap();
        assert!(air.difference_db.unwrap() > 3.0, "{air:?}");
        assert!(mids.difference_db.unwrap() < 0.0, "{mids:?}");
        assert!(c.tilt_difference_db_per_octave.unwrap() > 0.0);
    }
}

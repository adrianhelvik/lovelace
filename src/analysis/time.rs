//! The mix over time: one set of values per bar (when the tempo is known)
//! or per fixed window, and a summary per section.

use serde::Serialize;

use super::loudness::{k_weighted_frame_power, power_to_lufs, LoudnessMeter};
use super::spectrum::{range_levels, RangeLevel, Spectrum};
use super::{amplitude_db, finite2, power_db, Audio, SectionSpan, TimeGrid};

/// Values for one stretch of time.
#[derive(Clone, Debug, Serialize)]
pub struct WindowStat {
    /// Bar or window number, from 0.
    pub index: usize,
    pub start_s: f64,
    pub end_s: f64,
    /// The mean K-weighted power of the stretch, as LUFS, without gating.
    /// Over a 3 s window this is the EBU short-term loudness.
    pub loudness_lufs: Option<f64>,
    pub peak_dbfs: Option<f64>,
    pub rms_dbfs: Option<f64>,
    /// Peak minus RMS within the stretch.
    pub crest_factor_db: Option<f64>,
    /// Side over mid within the stretch. `null` for mono or silence.
    pub side_to_mid_db: Option<f64>,
    pub correlation: Option<f64>,
}

/// A summary of one section.
#[derive(Clone, Debug, Serialize)]
pub struct SectionStat {
    pub name: String,
    pub start_s: f64,
    pub end_s: f64,
    /// Integrated loudness of the section alone, gated as BS.1770-4 says.
    pub integrated_lufs: Option<f64>,
    pub max_short_term_lufs: Option<f64>,
    pub peak_dbfs: Option<f64>,
    pub crest_factor_db: Option<f64>,
    pub side_to_mid_db: Option<f64>,
    pub correlation: Option<f64>,
    /// The tone of the section: the seven ranges.
    pub ranges: Vec<RangeLevel>,
}

#[derive(Clone, Debug, Serialize)]
pub struct OverTimeReport {
    /// `bars` or `windows`.
    pub grid: &'static str,
    /// The window length, for `windows`.
    pub window_s: Option<f64>,
    pub windows: Vec<WindowStat>,
    pub sections: Vec<SectionStat>,
}

/// Start and end frame of every stretch of `grid`.
fn stretches(grid: &TimeGrid, frames: usize, rate: f64) -> Vec<(usize, usize)> {
    let at = |s: f64| ((s * rate).round().max(0.0) as usize).min(frames);
    match grid {
        TimeGrid::Bars { bar_starts_s } => {
            let mut out = Vec::new();
            for (i, &start) in bar_starts_s.iter().enumerate() {
                let end = bar_starts_s.get(i + 1).map_or(frames, |&next| at(next));
                let start = at(start);
                if start < frames && end > start {
                    out.push((start, end));
                }
            }
            out
        }
        TimeGrid::Windows { seconds } => {
            let step = ((seconds.max(0.01)) * rate).round().max(1.0) as usize;
            (0..frames).step_by(step).map(|s| (s, (s + step).min(frames))).collect()
        }
    }
}

/// Peak, power, mid and side power and the cross sum of frames `start..end`.
struct Sums {
    peak: f64,
    power: f64,
    mid: f64,
    side: f64,
    ll: f64,
    rr: f64,
    lr: f64,
    count: usize,
}

fn sums(audio: &Audio, start: usize, end: usize) -> Sums {
    let mut s = Sums { peak: 0.0, power: 0.0, mid: 0.0, side: 0.0, ll: 0.0, rr: 0.0, lr: 0.0, count: 0 };
    let channels = audio.channels.min(2);
    for i in start..end {
        let (l, r) = audio.frame(i);
        let (l, r) = (l as f64, r as f64);
        s.peak = s.peak.max(l.abs()).max(if channels == 2 { r.abs() } else { 0.0 });
        s.power += if channels == 2 { l * l + r * r } else { l * l };
        s.mid += ((l + r) / 2.0).powi(2);
        s.side += ((l - r) / 2.0).powi(2);
        s.ll += l * l;
        s.rr += r * r;
        s.lr += l * r;
    }
    s.count = (end - start) * channels;
    s
}

impl Sums {
    fn rms_db(&self) -> f64 {
        power_db(self.power / self.count.max(1) as f64)
    }

    fn side_to_mid_db(&self, stereo: bool) -> Option<f64> {
        if !stereo || (self.mid <= 0.0 && self.side <= 0.0) {
            return None;
        }
        finite2((power_db(self.side) - power_db(self.mid)).clamp(-120.0, 120.0))
    }

    fn correlation(&self, stereo: bool) -> Option<f64> {
        if !stereo || (self.ll <= 0.0 && self.rr <= 0.0) {
            return None;
        }
        let d = (self.ll * self.rr).sqrt();
        finite2(if d > 0.0 { (self.lr / d).clamp(-1.0, 1.0) } else { 0.0 })
    }
}

pub fn over_time(audio: &Audio, grid: &TimeGrid, sections: &[SectionSpan]) -> OverTimeReport {
    let rate = audio.sample_rate as f64;
    let stereo = audio.is_stereo();
    let two = if audio.channels > 2 { audio.to_stereo() } else { audio.samples.to_vec() };
    let channels = audio.channels.min(2);
    let weighted = k_weighted_frame_power(&two, channels, audio.sample_rate);
    let windows = stretches(grid, audio.frames(), rate)
        .into_iter()
        .enumerate()
        .map(|(index, (start, end))| {
            let s = sums(audio, start, end);
            let k = weighted[start..end].iter().map(|&p| p as f64).sum::<f64>() / (end - start) as f64;
            let (peak, rms) = (amplitude_db(s.peak), s.rms_db());
            WindowStat {
                index,
                start_s: super::spectrum::round2(start as f64 / rate),
                end_s: super::spectrum::round2(end as f64 / rate),
                loudness_lufs: finite2(power_to_lufs(k)),
                peak_dbfs: finite2(peak),
                rms_dbfs: finite2(rms),
                crest_factor_db: finite2(peak - rms),
                side_to_mid_db: s.side_to_mid_db(stereo),
                correlation: s.correlation(stereo),
            }
        })
        .collect();

    let sections = sections
        .iter()
        .filter_map(|section| {
            let start = ((section.start_s * rate).round().max(0.0) as usize).min(audio.frames());
            let end = ((section.end_s * rate).round().max(0.0) as usize).min(audio.frames());
            if end <= start {
                return None;
            }
            let slice = audio.slice(start, end);
            let samples = if slice.channels > 2 { slice.to_stereo() } else { slice.samples.to_vec() };
            let mut meter = LoudnessMeter::new(channels, audio.sample_rate, true);
            meter.push(&samples);
            let s = sums(audio, start, end);
            let (peak, rms) = (amplitude_db(s.peak), s.rms_db());
            Some(SectionStat {
                name: section.name.clone(),
                start_s: section.start_s,
                end_s: section.end_s,
                integrated_lufs: finite2(meter.integrated()),
                max_short_term_lufs: finite2(meter.max_short_term()),
                peak_dbfs: finite2(peak),
                crest_factor_db: finite2(peak - rms),
                side_to_mid_db: s.side_to_mid_db(stereo),
                correlation: s.correlation(stereo),
                ranges: range_levels(&Spectrum::of(&slice)),
            })
        })
        .collect();

    OverTimeReport {
        grid: match grid {
            TimeGrid::Bars { .. } => "bars",
            TimeGrid::Windows { .. } => "windows",
        },
        window_s: match grid {
            TimeGrid::Windows { seconds } => Some(*seconds),
            TimeGrid::Bars { .. } => None,
        },
        windows,
        sections,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analysis::signals::stereo_sine;

    const RATE: u32 = 48_000;

    #[test]
    fn each_bar_reads_its_own_loudness() {
        // Two bars of 2 s at 120 BPM in 4/4: the first at -20 dBFS, the second at -30.
        let mut samples = stereo_sine(997.0, -20.0, 2.0, RATE);
        samples.extend(stereo_sine(997.0, -30.0, 2.0, RATE));
        let audio = Audio::new(&samples, 2, RATE);
        let grid = TimeGrid::constant_tempo(120.0, 4.0, audio.duration_s());
        let report = over_time(&audio, &grid, &[]);
        assert_eq!(report.windows.len(), 2);
        let first = report.windows[0].loudness_lufs.unwrap();
        let second = report.windows[1].loudness_lufs.unwrap();
        assert!((first + 20.0).abs() < 0.3, "{first}");
        assert!((second + 30.0).abs() < 0.3, "{second}");
        assert!((report.windows[0].crest_factor_db.unwrap() - 3.01).abs() < 0.05);
        assert_eq!(report.windows[0].correlation, Some(1.0));
    }

    #[test]
    fn a_section_summary_reads_the_sections_loudness() {
        let mut samples = stereo_sine(997.0, -20.0, 5.0, RATE);
        samples.extend(stereo_sine(997.0, -26.0, 5.0, RATE));
        let audio = Audio::new(&samples, 2, RATE);
        let sections = vec![
            SectionSpan { name: "verse".into(), start_s: 0.0, end_s: 5.0 },
            SectionSpan { name: "chorus".into(), start_s: 5.0, end_s: 10.0 },
        ];
        let report = over_time(&audio, &TimeGrid::default(), &sections);
        assert!((report.sections[0].integrated_lufs.unwrap() + 20.0).abs() < 0.2);
        assert!((report.sections[1].integrated_lufs.unwrap() + 26.0).abs() < 0.2);
        assert_eq!(report.windows.len(), 4);
    }
}

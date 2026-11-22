//! Stereo: phase correlation, side and mid, the mono fold-down, left/right
//! balance and the width of the low end.
//!
//! Mid is `(L + R) / 2` and side is `(L - R) / 2`. Correlation is
//! `Σ L·R / √(Σ L² · Σ R²)`, the value a phase correlation meter shows:
//! +1 for identical channels, 0 for unrelated ones (or one silent channel),
//! -1 for one channel inverted.

use serde::Serialize;

use super::loudness::LoudnessMeter;
use super::spectrum::{BandPower, Spectrum};
use super::{finite2, power_db, Audio, RANGES};

/// The integration time of the correlation over time. Phase correlation
/// meters integrate over about 600 ms (Hugh Robjohns, Sound on Sound).
pub const CORRELATION_WINDOW_MS: f64 = 600.0;
/// The step between two correlation windows.
pub const CORRELATION_HOP_MS: f64 = 100.0;
/// A correlation window where both channels stay under this RMS level is
/// left out, because the correlation of near silence says nothing.
pub const CORRELATION_QUIET_DBFS: f64 = -60.0;

/// Correlation and width of one named range.
#[derive(Clone, Debug, Serialize)]
pub struct RangeStereo {
    pub name: &'static str,
    pub low_hz: f64,
    pub high_hz: f64,
    /// Correlation within the range, from the cross-spectrum.
    pub correlation: Option<f64>,
    /// Side power over mid power within the range. -120 dB for identical
    /// channels, +120 dB for inverted ones.
    pub side_to_mid_db: Option<f64>,
}

/// What a mono fold-down does to the loudness.
#[derive(Clone, Debug, Serialize)]
pub struct MonoFold {
    pub stereo_integrated_lufs: Option<f64>,
    /// Integrated loudness of `(L + R) / 2` played on both channels.
    /// `null` when the two channels cancel completely.
    pub mono_integrated_lufs: Option<f64>,
    /// Stereo loudness minus mono loudness, in dB. Identical channels lose
    /// 0 dB, unrelated channels of equal level about 3 dB. `null` when the
    /// mono fold-down is silent.
    pub mono_loss_db: Option<f64>,
}

/// The width of the low end, below a crossover.
#[derive(Clone, Debug, Serialize)]
pub struct LowEndWidth {
    pub crossover_hz: f64,
    /// Side over mid below the crossover (from 20 Hz).
    pub side_to_mid_db: Option<f64>,
    pub correlation: Option<f64>,
    /// Where the crossover comes from.
    pub note: &'static str,
}

#[derive(Clone, Debug, Serialize)]
pub struct StereoReport {
    /// Correlation over the whole buffer.
    pub correlation: Option<f64>,
    /// The lowest correlation of any 600 ms window, stepped every 100 ms,
    /// leaving out windows quieter than -60 dBFS in both channels.
    pub correlation_min: Option<f64>,
    pub correlation_window_ms: f64,
    pub correlation_hop_ms: f64,
    /// How long, added up, the windowed correlation stays below zero.
    pub time_below_zero_ms: f64,
    /// The longest stretch in one piece with the windowed correlation below zero.
    pub longest_below_zero_ms: f64,
    /// Side over mid over the whole spectrum (20 Hz to 20 kHz).
    pub side_to_mid_db: Option<f64>,
    pub ranges: Vec<RangeStereo>,
    pub mono: MonoFold,
    /// Left power over right power (unweighted RMS), in dB. Positive means
    /// the left channel is louder.
    pub balance_db: Option<f64>,
    pub low_end: LowEndWidth,
}

/// Correlation over the whole buffer and over 600 ms windows.
pub struct CorrelationOverTime {
    pub overall: Option<f64>,
    pub min: Option<f64>,
    pub time_below_zero_ms: f64,
    pub longest_below_zero_ms: f64,
}

/// Sums of `L·L`, `R·R`, `L·R` per step.
fn step_sums(audio: &Audio, step: usize) -> Vec<[f64; 3]> {
    (0..audio.frames().div_ceil(step))
        .map(|s| {
            let mut sums = [0.0; 3];
            for i in s * step..((s + 1) * step).min(audio.frames()) {
                let (l, r) = audio.frame(i);
                let (l, r) = (l as f64, r as f64);
                sums[0] += l * l;
                sums[1] += r * r;
                sums[2] += l * r;
            }
            sums
        })
        .collect()
}

fn correlation_of(sums: [f64; 3]) -> Option<f64> {
    let (ll, rr, lr) = (sums[0], sums[1], sums[2]);
    if ll <= 0.0 && rr <= 0.0 {
        return None;
    }
    let denominator = (ll * rr).sqrt();
    Some(if denominator > 0.0 { (lr / denominator).clamp(-1.0, 1.0) } else { 0.0 })
}

pub fn correlation_over_time(audio: &Audio) -> CorrelationOverTime {
    let rate = audio.sample_rate as f64;
    let step = ((CORRELATION_HOP_MS / 1000.0) * rate).round().max(1.0) as usize;
    let per_window = (CORRELATION_WINDOW_MS / CORRELATION_HOP_MS).round() as usize;
    let steps = step_sums(audio, step);
    let total = steps.iter().fold([0.0; 3], |a, s| [a[0] + s[0], a[1] + s[1], a[2] + s[2]]);
    let quiet = 10f64.powf(CORRELATION_QUIET_DBFS / 10.0);

    let (mut min, mut below, mut run, mut longest) = (None::<f64>, 0usize, 0usize, 0usize);
    if steps.len() >= per_window {
        for start in 0..=steps.len() - per_window {
            let sums = steps[start..start + per_window]
                .iter()
                .fold([0.0; 3], |a, s| [a[0] + s[0], a[1] + s[1], a[2] + s[2]]);
            let frames = (per_window * step) as f64;
            if sums[0] / frames < quiet && sums[1] / frames < quiet {
                run = 0;
                continue;
            }
            let Some(c) = correlation_of(sums) else { continue };
            min = Some(min.map_or(c, |m: f64| m.min(c)));
            if c < 0.0 {
                below += 1;
                run += 1;
                longest = longest.max(run);
            } else {
                run = 0;
            }
        }
    }
    let to_ms = |windows: usize| if windows == 0 { 0.0 } else { (windows - 1) as f64 * CORRELATION_HOP_MS + CORRELATION_WINDOW_MS };
    CorrelationOverTime {
        overall: correlation_of(total).and_then(finite2),
        min: min.and_then(finite2),
        time_below_zero_ms: below as f64 * CORRELATION_HOP_MS,
        longest_below_zero_ms: to_ms(longest),
    }
}

/// The loudness lost when `audio` is folded to mono: see [`MonoFold`].
pub fn mono_fold(audio: &Audio) -> MonoFold {
    let mut stereo = LoudnessMeter::new(2, audio.sample_rate, true);
    let mut mono = LoudnessMeter::new(2, audio.sample_rate, true);
    let chunk = 4096;
    let mut s_buf = Vec::with_capacity(chunk * 2);
    let mut m_buf = Vec::with_capacity(chunk * 2);
    let mut i = 0;
    while i < audio.frames() {
        s_buf.clear();
        m_buf.clear();
        for f in i..(i + chunk).min(audio.frames()) {
            let (l, r) = audio.frame(f);
            let m = (l + r) * 0.5;
            s_buf.extend_from_slice(&[l, r]);
            m_buf.extend_from_slice(&[m, m]);
        }
        stereo.push(&s_buf);
        mono.push(&m_buf);
        i += chunk;
    }
    let (s, m) = (stereo.integrated(), mono.integrated());
    MonoFold {
        stereo_integrated_lufs: finite2(s),
        mono_integrated_lufs: finite2(m),
        mono_loss_db: if s.is_finite() && m.is_finite() { finite2(s - m) } else { None },
    }
}

/// The note shown with the low-end crossover.
pub const LOW_END_NOTE: &str = "No book gives a frequency below which the low end should be mono. Secondary sources give 80, 100, 120, 125, 150 and 175 Hz.";

fn range_stereo(name: &'static str, low: f64, high: f64, band: BandPower) -> RangeStereo {
    RangeStereo {
        name,
        low_hz: low,
        high_hz: high,
        correlation: band.correlation().and_then(finite2),
        side_to_mid_db: band.side_to_mid_db_floor().and_then(finite2),
    }
}

pub fn stereo_report(audio: &Audio, spectrum: &Spectrum, crossover_hz: f64) -> StereoReport {
    let over_time = correlation_over_time(audio);
    let whole = spectrum.band(20.0, 20_000.0);
    let low = spectrum.band(20.0, crossover_hz.max(21.0));
    let (mut ll, mut rr) = (0.0f64, 0.0f64);
    for i in 0..audio.frames() {
        let (l, r) = audio.frame(i);
        ll += (l as f64).powi(2);
        rr += (r as f64).powi(2);
    }
    StereoReport {
        correlation: over_time.overall,
        correlation_min: over_time.min,
        correlation_window_ms: CORRELATION_WINDOW_MS,
        correlation_hop_ms: CORRELATION_HOP_MS,
        time_below_zero_ms: over_time.time_below_zero_ms,
        longest_below_zero_ms: over_time.longest_below_zero_ms,
        side_to_mid_db: whole.side_to_mid_db_floor().and_then(finite2),
        ranges: RANGES.iter().map(|r| range_stereo(r.name, r.low_hz, r.high_hz, spectrum.band(r.low_hz, r.high_hz))).collect(),
        mono: mono_fold(audio),
        balance_db: (ll > 0.0 && rr > 0.0).then(|| power_db(ll) - power_db(rr)).and_then(finite2),
        low_end: LowEndWidth {
            crossover_hz,
            side_to_mid_db: low.side_to_mid_db_floor().and_then(finite2),
            correlation: low.correlation().and_then(finite2),
            note: LOW_END_NOTE,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analysis::signals::{interleave, sine, white_noise};

    const RATE: u32 = 48_000;

    fn report(left: &[f32], right: &[f32]) -> StereoReport {
        let samples = interleave(left, right);
        let audio = Audio::new(&samples, 2, RATE);
        stereo_report(&audio, &Spectrum::of(&audio), 120.0)
    }

    #[test]
    fn sine_pairs_correlate_at_plus_one_zero_and_minus_one() {
        let frames = RATE as usize * 3;
        let a = sine(500.0, 0.5, 0.0, frames, RATE);
        let quarter = sine(500.0, 0.5, std::f64::consts::FRAC_PI_2, frames, RATE);
        let inverted: Vec<f32> = a.iter().map(|x| -x).collect();
        let same = report(&a, &a);
        let ninety = report(&a, &quarter);
        let opposite = report(&a, &inverted);
        assert!((same.correlation.unwrap() - 1.0).abs() < 1e-3, "{:?}", same.correlation);
        assert!(ninety.correlation.unwrap().abs() < 1e-3, "{:?}", ninety.correlation);
        assert!((opposite.correlation.unwrap() + 1.0).abs() < 1e-3, "{:?}", opposite.correlation);
        // The same holds in the range that carries the tone and in every window.
        let mids = |r: &StereoReport| r.ranges.iter().find(|x| x.name == "mids").unwrap().correlation.unwrap();
        assert!((mids(&same) - 1.0).abs() < 1e-3 && mids(&ninety).abs() < 1e-2 && (mids(&opposite) + 1.0).abs() < 1e-3);
        assert!((opposite.correlation_min.unwrap() + 1.0).abs() < 1e-3);
        assert!((opposite.longest_below_zero_ms - 3000.0).abs() <= 100.0, "{}", opposite.longest_below_zero_ms);
        assert_eq!(same.time_below_zero_ms, 0.0);
    }

    #[test]
    fn a_known_side_to_mid_ratio_is_read_back() {
        // L = m + s, R = m - s with independent noise of RMS 0.2 and 0.05:
        // side over mid is 20·log10(0.05 / 0.2) = -12.04 dB.
        let frames = RATE as usize * 5;
        let mid = white_noise(frames, 0.2, 5);
        let side = white_noise(frames, 0.05, 6);
        let left: Vec<f32> = mid.iter().zip(&side).map(|(m, s)| m + s).collect();
        let right: Vec<f32> = mid.iter().zip(&side).map(|(m, s)| m - s).collect();
        let r = report(&left, &right);
        assert!((r.side_to_mid_db.unwrap() + 12.04).abs() < 0.3, "{:?}", r.side_to_mid_db);
        for range in &r.ranges {
            assert!((range.side_to_mid_db.unwrap() + 12.04).abs() < 0.6, "{range:?}");
        }
        assert!((r.low_end.side_to_mid_db.unwrap() + 12.04).abs() < 1.5, "{:?}", r.low_end);
        assert!(r.balance_db.unwrap().abs() < 0.1);
    }

    #[test]
    fn an_out_of_phase_pair_vanishes_in_mono_and_unrelated_channels_lose_3_db() {
        let frames = RATE as usize * 5;
        let a = white_noise(frames, 0.1, 1);
        let inverted: Vec<f32> = a.iter().map(|x| -x).collect();
        let opposite = report(&a, &inverted);
        assert_eq!(opposite.mono.mono_integrated_lufs, None);
        assert_eq!(opposite.mono.mono_loss_db, None);

        let b = white_noise(frames, 0.1, 2);
        let unrelated = report(&a, &b);
        assert!((unrelated.mono.mono_loss_db.unwrap() - 3.01).abs() < 0.15, "{:?}", unrelated.mono);
        let same = report(&a, &a);
        assert!(same.mono.mono_loss_db.unwrap().abs() < 0.01, "{:?}", same.mono);
    }

    #[test]
    fn a_wide_low_end_reads_wide_below_the_crossover() {
        let frames = RATE as usize * 4;
        // A 60 Hz tone in opposite phase, under a centred 1 kHz tone.
        let low = sine(60.0, 0.3, 0.0, frames, RATE);
        let high = sine(1000.0, 0.3, 0.0, frames, RATE);
        let left: Vec<f32> = low.iter().zip(&high).map(|(a, b)| a + b).collect();
        let right: Vec<f32> = low.iter().zip(&high).map(|(a, b)| -a + b).collect();
        let r = report(&left, &right);
        assert!(r.low_end.side_to_mid_db.unwrap() > 60.0, "{:?}", r.low_end);
        assert!((r.low_end.correlation.unwrap() + 1.0).abs() < 0.01, "{:?}", r.low_end);
        let mids = r.ranges.iter().find(|x| x.name == "mids").unwrap();
        assert!(mids.side_to_mid_db.unwrap() < -60.0, "{mids:?}");
    }

    #[test]
    fn balance_reads_the_louder_side() {
        let frames = RATE as usize * 2;
        let a = sine(300.0, 0.5, 0.0, frames, RATE);
        let half: Vec<f32> = a.iter().map(|x| x * 0.5).collect();
        let r = report(&a, &half);
        assert!((r.balance_db.unwrap() - 6.02).abs() < 0.05, "{:?}", r.balance_db);
    }
}

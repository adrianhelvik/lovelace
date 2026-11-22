//! Level: loudness, peaks, crest factor, DC offset, clipping, silence and
//! noise floor. Dynamics: the crest factor of each named range.

use serde::Serialize;

use super::loudness::{self, LoudnessMeter};
use super::{amplitude_db, finite2, power_db, Audio, RANGES};

/// A sample at or below this level counts as silence, in dBFS. The sources
/// give no value. -60 dBFS is under the noise of most recordings and above
/// the tails a render leaves.
pub const SILENCE_THRESHOLD_DBFS: f64 = -60.0;
/// Length of the windows the noise floor is read from.
pub const NOISE_FLOOR_WINDOW_MS: f64 = 100.0;
/// A run of this many samples in a row at full scale counts as one clip,
/// after the Sony PCM-1630 rule that Katz describes.
pub const CLIP_RUN_SAMPLES: usize = 3;

/// The level of a buffer.
#[derive(Clone, Debug, Serialize)]
pub struct LevelReport {
    /// Integrated loudness after ITU-R BS.1770-4: K-weighted, 400 ms blocks
    /// overlapping by 75 %, gated at -70 LUFS and then at 10 LU under the
    /// gated mean.
    pub integrated_lufs: Option<f64>,
    /// The loudest 3 s window (short-term loudness, EBU Tech 3341), stepped
    /// every 100 ms.
    pub max_short_term_lufs: Option<f64>,
    /// The loudest 400 ms window (momentary loudness), stepped every 100 ms.
    pub max_momentary_lufs: Option<f64>,
    /// Loudness range after EBU Tech 3342: the spread between the 10th and
    /// 95th percentile of the short-term values, gated at -70 LUFS and at
    /// 20 LU under their mean.
    pub loudness_range_lu: f64,
    /// True peak after BS.1770-4 Annex 2: the peak after upsampling four
    /// times, over both channels.
    pub true_peak_dbtp: Option<f64>,
    /// The largest absolute sample value.
    pub sample_peak_dbfs: Option<f64>,
    /// True peak minus integrated loudness (PLR), in dB.
    pub peak_to_loudness_ratio_db: Option<f64>,
    /// `20 · log10(RMS)` over every sample of both channels. A full-scale
    /// sine reads -3.01 dBFS.
    pub rms_dbfs: Option<f64>,
    /// Sample peak minus RMS level, over the whole buffer, in dB. A sine
    /// reads 3.01 dB.
    pub crest_factor_db: Option<f64>,
    /// Mean sample value of each channel (left, right), as a linear value.
    pub dc_offset_linear: Vec<f64>,
    /// The same in dBFS. `null` for exactly zero.
    pub dc_offset_dbfs: Vec<Option<f64>>,
    /// Samples at or above full scale (absolute value 1.0 or more), over
    /// both channels.
    pub clipped_samples: u64,
    /// Runs of three or more samples in a row at or above full scale, per
    /// channel, added up.
    pub clip_runs: u64,
    /// Points between samples above full scale. See
    /// [`loudness::TruePeakScan::inter_sample_overs`].
    pub inter_sample_overs: u64,
    /// Distance from the true peak to 0 dBTP, in dB. Negative when the true
    /// peak is over 0 dBTP.
    pub headroom_db: Option<f64>,
    /// Time before the first sample above [`SILENCE_THRESHOLD_DBFS`].
    pub leading_silence_ms: f64,
    /// Time after the last sample above [`SILENCE_THRESHOLD_DBFS`].
    pub trailing_silence_ms: f64,
    pub silence_threshold_dbfs: f64,
    /// The 5th percentile of the RMS level of 100 ms windows between the
    /// leading and trailing silence, leaving out windows of digital silence.
    /// In a rendered song this is the quietest passage more than a hiss.
    pub noise_floor_dbfs: Option<f64>,
    pub noise_floor_window_ms: f64,
}

/// Interleaved stereo or mono, with at most two channels.
fn at_most_two(audio: &Audio) -> (Vec<f32>, usize) {
    if audio.channels <= 2 {
        (audio.samples.to_vec(), audio.channels)
    } else {
        (audio.to_stereo(), 2)
    }
}

pub fn level_report(audio: &Audio) -> LevelReport {
    let (samples, channels) = at_most_two(audio);
    let rate = audio.sample_rate;
    let mut meter = LoudnessMeter::new(channels, rate, true);
    meter.push(&samples);
    let integrated = meter.integrated();
    let scan = loudness::true_peak_scan(&samples, channels);
    let true_peak = amplitude_db(scan.peak);
    let sample_peak = amplitude_db(loudness::sample_peak(&samples));

    let mean_square = samples.iter().map(|&x| (x as f64) * (x as f64)).sum::<f64>() / samples.len().max(1) as f64;
    let rms = power_db(mean_square) ;

    let frames = samples.len() / channels;
    let mut dc = vec![0.0f64; channels];
    let mut clipped = 0u64;
    let mut runs = 0u64;
    for c in 0..channels {
        let mut run = 0usize;
        for i in 0..frames {
            let x = samples[i * channels + c] as f64;
            dc[c] += x;
            if x.abs() >= 1.0 {
                clipped += 1;
                run += 1;
                if run == CLIP_RUN_SAMPLES {
                    runs += 1;
                }
            } else {
                run = 0;
            }
        }
        dc[c] /= frames.max(1) as f64;
    }

    let threshold = 10f64.powf(SILENCE_THRESHOLD_DBFS / 20.0) as f32;
    let loud = |i: usize| samples[i * channels..(i + 1) * channels].iter().any(|x| x.abs() > threshold);
    let first = (0..frames).find(|&i| loud(i));
    let last = (0..frames).rev().find(|&i| loud(i));
    let (lead, trail) = match (first, last) {
        (Some(a), Some(b)) => (a, frames - 1 - b),
        _ => (frames, 0),
    };
    let ms = |n: usize| spectrum_round(n as f64 * 1000.0 / rate as f64);

    let noise_floor = {
        let window = ((NOISE_FLOOR_WINDOW_MS / 1000.0) * rate as f64).round().max(1.0) as usize;
        let end = frames - trail;
        let mut levels: Vec<f64> = (lead..end)
            .step_by(window)
            .filter(|&s| s + window <= end)
            .filter_map(|s| {
                let chunk = &samples[s * channels..(s + window) * channels];
                let ms = chunk.iter().map(|&x| (x as f64).powi(2)).sum::<f64>() / chunk.len() as f64;
                (ms > 0.0).then(|| power_db(ms))
            })
            .collect();
        levels.sort_by(f64::total_cmp);
        levels.get(levels.len() / 20).copied()
    };

    LevelReport {
        integrated_lufs: finite2(integrated),
        max_short_term_lufs: finite2(meter.max_short_term()),
        max_momentary_lufs: finite2(meter.max_momentary()),
        loudness_range_lu: spectrum_round(meter.loudness_range()),
        true_peak_dbtp: finite2(true_peak),
        sample_peak_dbfs: finite2(sample_peak),
        peak_to_loudness_ratio_db: finite2(true_peak - integrated),
        rms_dbfs: finite2(rms),
        crest_factor_db: finite2(sample_peak - rms),
        dc_offset_linear: dc.iter().map(|&d| (d * 1e6).round() / 1e6).collect(),
        dc_offset_dbfs: dc.iter().map(|&d| finite2(amplitude_db(d.abs()))).collect(),
        clipped_samples: clipped,
        clip_runs: runs,
        inter_sample_overs: scan.inter_sample_overs,
        headroom_db: finite2(-true_peak),
        leading_silence_ms: ms(lead),
        trailing_silence_ms: ms(trail),
        silence_threshold_dbfs: SILENCE_THRESHOLD_DBFS,
        noise_floor_dbfs: noise_floor.and_then(finite2),
        noise_floor_window_ms: NOISE_FLOOR_WINDOW_MS,
    }
}

fn spectrum_round(v: f64) -> f64 {
    super::spectrum::round2(v)
}

/// A second-order filter section, run in direct form I on f64.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Biquad {
    b0: f64,
    b1: f64,
    b2: f64,
    a1: f64,
    a2: f64,
}

impl Biquad {
    /// High pass or low pass after the RBJ audio EQ cookbook (bilinear
    /// transform with the cutoff prewarped).
    pub(crate) fn pass(high: bool, cutoff_hz: f64, q: f64, rate: f64) -> Self {
        let w0 = 2.0 * std::f64::consts::PI * cutoff_hz / rate;
        let (sin, cos) = w0.sin_cos();
        let alpha = sin / (2.0 * q);
        let a0 = 1.0 + alpha;
        let (b0, b1, b2) = if high {
            ((1.0 + cos) / 2.0, -(1.0 + cos), (1.0 + cos) / 2.0)
        } else {
            ((1.0 - cos) / 2.0, 1.0 - cos, (1.0 - cos) / 2.0)
        };
        Self { b0: b0 / a0, b1: b1 / a0, b2: b2 / a0, a1: -2.0 * cos / a0, a2: (1.0 - alpha) / a0 }
    }
}

/// A chain of biquads with its own state, for one channel.
#[derive(Clone, Debug)]
pub(crate) struct Chain {
    stages: Vec<(Biquad, [f64; 4])>,
}

impl Chain {
    /// A band pass from two fourth-order Butterworth filters (24 dB per
    /// octave each side): a high pass at `low_hz` and a low pass at
    /// `high_hz`. A low pass at or above 45 % of the sample rate is left out,
    /// because the band already ends at the Nyquist frequency.
    pub(crate) fn band(low_hz: f64, high_hz: f64, rate: f64) -> Self {
        // The two Q values of a fourth-order Butterworth filter.
        const QS: [f64; 2] = [0.541_196_100_146_197, 1.306_562_964_876_377];
        let mut stages = Vec::new();
        for q in QS {
            stages.push((Biquad::pass(true, low_hz, q, rate), [0.0; 4]));
        }
        if high_hz < rate * 0.45 {
            for q in QS {
                stages.push((Biquad::pass(false, high_hz, q, rate), [0.0; 4]));
            }
        }
        Self { stages }
    }

    #[inline]
    pub(crate) fn run(&mut self, x: f64) -> f64 {
        let mut x = x;
        for (b, s) in &mut self.stages {
            // s = [x1, x2, y1, y2]
            let y = b.b0 * x + b.b1 * s[0] + b.b2 * s[1] - b.a1 * s[2] - b.a2 * s[3];
            s[1] = s[0];
            s[0] = x;
            s[3] = s[2];
            s[2] = y;
            x = y;
        }
        x
    }
}

/// The crest factor of one named range.
#[derive(Clone, Debug, Serialize)]
pub struct RangeCrest {
    pub name: &'static str,
    pub low_hz: f64,
    pub high_hz: f64,
    /// Peak minus RMS of the range, cut out with the band pass of
    /// [`Chain::band`], over both channels.
    pub crest_factor_db: Option<f64>,
    pub peak_dbfs: Option<f64>,
    pub rms_dbfs: Option<f64>,
}

/// Dynamics per range.
#[derive(Clone, Debug, Serialize)]
pub struct DynamicsReport {
    /// A note on how to read the low ranges, after iZotope: a low end
    /// carried by a short kick reads high, a sustained bass reads low.
    pub filter: &'static str,
    pub ranges: Vec<RangeCrest>,
}

/// Crest factor in each of the seven ranges.
pub fn dynamics_report(audio: &Audio) -> DynamicsReport {
    let rate = audio.sample_rate as f64;
    let ranges = std::thread::scope(|scope| {
        let handles: Vec<_> = RANGES
            .iter()
            .filter(|r| r.low_hz < rate * 0.45)
            .map(|r| {
                scope.spawn(move || {
                    let mut chains = [Chain::band(r.low_hz, r.high_hz, rate), Chain::band(r.low_hz, r.high_hz, rate)];
                    let channels = audio.channels.min(2);
                    let (mut peak, mut sum) = (0.0f64, 0.0f64);
                    for i in 0..audio.frames() {
                        let (l, rr) = audio.frame(i);
                        for (c, x) in [l, rr].into_iter().enumerate().take(channels) {
                            let y = chains[c].run(x as f64);
                            peak = peak.max(y.abs());
                            sum += y * y;
                        }
                    }
                    let mean_square = sum / (audio.frames() * channels).max(1) as f64;
                    let (peak_db, rms_db) = (amplitude_db(peak), power_db(mean_square));
                    RangeCrest {
                        name: r.name,
                        low_hz: r.low_hz,
                        high_hz: r.high_hz,
                        crest_factor_db: finite2(peak_db - rms_db),
                        peak_dbfs: finite2(peak_db),
                        rms_dbfs: finite2(rms_db),
                    }
                })
            })
            .collect();
        handles.into_iter().map(|h| h.join().expect("range crest")).collect()
    });
    DynamicsReport {
        filter: "fourth-order Butterworth high pass and low pass at the range edges (24 dB per octave)",
        ranges,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analysis::signals::{interleave, sine, stereo_sine};

    const RATE: u32 = 48_000;

    #[test]
    fn a_sine_has_a_crest_factor_of_3_db_and_no_clipping() {
        let samples = stereo_sine(997.0, -6.0, 5.0, RATE);
        let report = level_report(&Audio::new(&samples, 2, RATE));
        assert!((report.crest_factor_db.unwrap() - 3.01).abs() < 0.05, "{report:?}");
        assert!((report.sample_peak_dbfs.unwrap() + 6.0).abs() < 0.01);
        assert!((report.rms_dbfs.unwrap() + 9.01).abs() < 0.05);
        assert_eq!(report.clipped_samples, 0);
        assert_eq!(report.inter_sample_overs, 0);
        assert!((report.headroom_db.unwrap() - 6.0).abs() < 0.1);
        // A 997 Hz sine at -6 dBFS peak reads -6 + 3.01 - 3.01 = about -6 LUFS
        // in stereo (-3.01 dB RMS per channel, +3.01 for two channels, and the
        // K-filter is near 0 dB at 1 kHz).
        let lufs = report.integrated_lufs.unwrap();
        assert!((lufs + 6.0).abs() < 0.2, "{lufs}");
        assert!((report.peak_to_loudness_ratio_db.unwrap() - 0.0).abs() < 0.3);
    }

    #[test]
    fn a_known_dc_offset_is_read_per_channel() {
        let tone = sine(440.0, 0.3, 0.0, RATE as usize * 2, RATE);
        let left: Vec<f32> = tone.iter().map(|x| x + 0.01).collect();
        let right: Vec<f32> = tone.iter().map(|x| x - 0.001).collect();
        let samples = interleave(&left, &right);
        let report = level_report(&Audio::new(&samples, 2, RATE));
        assert!((report.dc_offset_linear[0] - 0.01).abs() < 1e-4, "{:?}", report.dc_offset_linear);
        assert!((report.dc_offset_linear[1] + 0.001).abs() < 1e-4, "{:?}", report.dc_offset_linear);
        assert!((report.dc_offset_dbfs[0].unwrap() + 40.0).abs() < 0.1);
        assert!((report.dc_offset_dbfs[1].unwrap() + 60.0).abs() < 0.2);
    }

    #[test]
    fn clipped_samples_and_runs_of_three_are_counted() {
        let mut samples = vec![0.1f32; 1000];
        samples[100] = 1.0; // one sample: clipped, no run
        samples[200] = -1.2;
        samples[201] = 1.0;
        samples[202] = 1.0; // three in a row: one run
        let report = level_report(&Audio::new(&samples, 1, RATE));
        assert_eq!(report.clipped_samples, 4);
        assert_eq!(report.clip_runs, 1);
    }

    #[test]
    fn leading_and_trailing_silence_are_measured() {
        let mut samples = vec![0.0f32; RATE as usize / 2];
        samples.extend(sine(440.0, 0.5, 0.5, RATE as usize, RATE));
        samples.extend(vec![0.0f32; RATE as usize / 4]);
        let report = level_report(&Audio::new(&samples, 1, RATE));
        assert!((report.leading_silence_ms - 500.0).abs() < 1.0, "{}", report.leading_silence_ms);
        assert!((report.trailing_silence_ms - 250.0).abs() < 1.0, "{}", report.trailing_silence_ms);
    }

    #[test]
    fn a_sine_in_one_range_has_a_crest_of_3_db_there_and_nothing_elsewhere() {
        // The tone fades in and out over 20 ms: a sine that starts at once
        // has a real click, which rings in the filters and raises the peak.
        let mut tone = sine(1000.0, 0.5, 0.0, RATE as usize * 3, RATE);
        let fade = RATE as usize / 50;
        let len = tone.len();
        for i in 0..fade {
            let g = (0.5 - 0.5 * (std::f64::consts::PI * i as f64 / fade as f64).cos()) as f32;
            tone[i] *= g;
            tone[len - 1 - i] *= g;
        }
        let report = dynamics_report(&Audio::new(&tone, 1, RATE));
        let mids = report.ranges.iter().find(|r| r.name == "mids").unwrap();
        assert!((mids.crest_factor_db.unwrap() - 3.01).abs() < 0.3, "{mids:?}");
        assert!((mids.rms_dbfs.unwrap() + 9.03).abs() < 0.3, "{mids:?}");
        let sub = report.ranges.iter().find(|r| r.name == "sub").unwrap();
        assert!(sub.rms_dbfs.unwrap() < -60.0, "{sub:?}");
    }

    #[test]
    fn the_noise_floor_is_the_quiet_passage() {
        // Ten seconds of a loud tone, then two seconds at -50 dBFS RMS.
        let mut samples = sine(440.0, 0.5, 0.0, RATE as usize * 10, RATE);
        let quiet_amplitude = 10f64.powf(-50.0 / 20.0) * 2f64.sqrt();
        samples.extend(sine(440.0, quiet_amplitude, 0.0, RATE as usize * 2, RATE));
        let report = level_report(&Audio::new(&samples, 1, RATE));
        assert!((report.noise_floor_dbfs.unwrap() + 50.0).abs() < 0.5, "{:?}", report.noise_floor_dbfs);
    }
}

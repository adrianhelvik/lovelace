//! Loudness and true peak after ITU-R BS.1770-4, and loudness range after
//! EBU Tech 3342.
//!
//! - K-weighting: the two filters of BS.1770-4 (a high shelf near 1.7 kHz and
//!   a high pass near 38 Hz), with coefficients derived for any sample rate.
//!   At 48 kHz they equal the coefficients printed in the standard.
//! - Momentary loudness: the last 400 ms. Short-term loudness: the last 3 s.
//! - Integrated loudness: 400 ms blocks that overlap by 75 %, gated twice. The
//!   absolute gating drops blocks at or below -70 LUFS. The relative gating
//!   then drops blocks at or below 10 LU under the loudness of what is left.
//! - Loudness range: the spread between the 10th and the 95th percentile of
//!   the short-term values, after an absolute gating at -70 LUFS and a
//!   relative gating at 20 LU under their mean.
//! - True peak: the peak of the signal upsampled four times with a windowed
//!   sinc filter. The filter passes every original sample through unchanged,
//!   so the true peak is never below the sample peak.
//!
//! Every channel has the weight 1.0, which is what the standard gives the
//! left, right and centre channels. Surround weights are not applied.
//!
//! [`LoudnessMeter`] measures a stream fed in blocks. The pure functions
//! ([`measure`], [`integrated_loudness`], [`true_peak`]) run it over a whole
//! buffer. [`k_weighted_frame_power`] gives the weighted power of every frame,
//! so a caller can measure the loudness of any stretch of time, such as a bar.

use serde::Serialize;

/// The absolute gating threshold of BS.1770-4.
pub const ABSOLUTE_GATE_LUFS: f64 = -70.0;
/// The relative gating threshold of BS.1770-4, under the absolutely gated
/// loudness.
const RELATIVE_GATE_LU: f64 = -10.0;
/// The relative gating threshold of EBU Tech 3342 for the loudness range.
const RANGE_RELATIVE_GATE_LU: f64 = -20.0;
/// Every block and window starts on a 100 ms step.
const STEPS_PER_SECOND: u32 = 10;
/// 400 ms: the momentary window and the block of integrated loudness.
const MOMENTARY_STEPS: usize = 4;
/// 3 s: the short-term window.
const SHORT_TERM_STEPS: usize = 30;

/// Converts a mean weighted power to LUFS. Silence is minus infinity.
pub fn power_to_lufs(power: f64) -> f64 {
    if power > 0.0 {
        -0.691 + 10.0 * power.log10()
    } else {
        f64::NEG_INFINITY
    }
}

fn lufs_to_power(lufs: f64) -> f64 {
    10f64.powf((lufs + 0.691) / 10.0)
}

/// Converts a linear amplitude to decibels. Zero is minus infinity.
pub fn amplitude_to_db(amplitude: f64) -> f64 {
    if amplitude > 0.0 {
        20.0 * amplitude.log10()
    } else {
        f64::NEG_INFINITY
    }
}

/// `Some(value)` for a finite value, `None` for minus infinity. JSON has no
/// infinity, so the frontend receives `null` for silence.
pub fn finite(value: f64) -> Option<f64> {
    value.is_finite().then_some(value)
}

#[derive(Clone, Copy, Debug)]
struct Biquad {
    b0: f64,
    b1: f64,
    b2: f64,
    a1: f64,
    a2: f64,
}

#[derive(Clone, Copy, Debug, Default)]
struct BiquadState {
    z1: f64,
    z2: f64,
}

impl Biquad {
    #[inline]
    fn run(&self, state: &mut BiquadState, x: f64) -> f64 {
        let y = self.b0 * x + state.z1;
        state.z1 = self.b1 * x - self.a1 * y + state.z2;
        state.z2 = self.b2 * x - self.a2 * y;
        y
    }
}

/// The two K-weighting filters for `sample_rate`. The analog prototypes are
/// the ones that give the 48 kHz coefficients of BS.1770-4 through the
/// bilinear transform.
fn k_weighting(sample_rate: f64) -> [Biquad; 2] {
    use std::f64::consts::PI;
    let shelf = {
        let f0 = 1681.974450955533;
        let gain_db = 3.999843853973347;
        let q = 0.7071752369554196;
        let k = (PI * f0 / sample_rate).tan();
        let vh = 10f64.powf(gain_db / 20.0);
        let vb = vh.powf(0.4996667741545416);
        let a0 = 1.0 + k / q + k * k;
        Biquad {
            b0: (vh + vb * k / q + k * k) / a0,
            b1: 2.0 * (k * k - vh) / a0,
            b2: (vh - vb * k / q + k * k) / a0,
            a1: 2.0 * (k * k - 1.0) / a0,
            a2: (1.0 - k / q + k * k) / a0,
        }
    };
    let high_pass = {
        let f0 = 38.13547087602444;
        let q = 0.5003270373238773;
        let k = (PI * f0 / sample_rate).tan();
        let a0 = 1.0 + k / q + k * k;
        Biquad {
            b0: 1.0,
            b1: -2.0,
            b2: 1.0,
            a1: 2.0 * (k * k - 1.0) / a0,
            a2: (1.0 - k / q + k * k) / a0,
        }
    };
    [shelf, high_pass]
}

/// The K-weighted power of every frame of interleaved samples: the squares of
/// the weighted channels, summed. The mean of a stretch of these values,
/// passed to [`power_to_lufs`], is the ungated loudness of that stretch.
pub fn k_weighted_frame_power(samples: &[f32], channels: usize, sample_rate: u32) -> Vec<f32> {
    let channels = channels.max(1);
    let [shelf, high_pass] = k_weighting(sample_rate as f64);
    let mut states = vec![[BiquadState::default(); 2]; channels];
    samples
        .chunks_exact(channels)
        .map(|frame| {
            let mut sum = 0.0;
            for ([shelf_state, high_pass_state], &x) in states.iter_mut().zip(frame) {
                let y = high_pass.run(high_pass_state, shelf.run(shelf_state, x as f64));
                sum += y * y;
            }
            sum as f32
        })
        .collect()
}

/// A loudness meter for one interleaved stream.
///
/// Feed it with [`LoudnessMeter::push`]. It keeps the last 3 s for the
/// momentary and short-term values. With `history` it also keeps every
/// block, for the integrated loudness and the loudness range. The live meter
/// runs without history, so its memory stays fixed however long it runs.
pub struct LoudnessMeter {
    channels: usize,
    filters: [Biquad; 2],
    states: Vec<[BiquadState; 2]>,
    /// Frames in one 100 ms step.
    step_frames: usize,
    /// Frames in the step being filled.
    filled: usize,
    /// Sum of the squared, weighted samples of the step being filled.
    energy: f64,
    /// Mean power of the last 30 steps, oldest overwritten first.
    steps: [f64; SHORT_TERM_STEPS],
    /// Next slot of `steps` to write.
    head: usize,
    /// Steps completed so far.
    completed: usize,
    history: bool,
    /// Mean power of each complete 400 ms block.
    blocks: Vec<f64>,
    /// Mean power of each complete 3 s window.
    short_terms: Vec<f64>,
}

impl LoudnessMeter {
    pub fn new(channels: usize, sample_rate: u32, history: bool) -> Self {
        let channels = channels.max(1);
        Self {
            channels,
            filters: k_weighting(sample_rate as f64),
            states: vec![[BiquadState::default(); 2]; channels],
            step_frames: (sample_rate / STEPS_PER_SECOND).max(1) as usize,
            filled: 0,
            energy: 0.0,
            steps: [0.0; SHORT_TERM_STEPS],
            head: 0,
            completed: 0,
            history,
            blocks: Vec::new(),
            short_terms: Vec::new(),
        }
    }

    pub fn channels(&self) -> usize {
        self.channels
    }

    /// Measures interleaved samples. A trailing partial frame is ignored, so
    /// callers pass whole frames.
    pub fn push(&mut self, samples: &[f32]) {
        let [shelf, high_pass] = self.filters;
        for frame in samples.chunks_exact(self.channels) {
            let mut sum = 0.0;
            for ([shelf_state, high_pass_state], &x) in self.states.iter_mut().zip(frame) {
                let y = high_pass.run(high_pass_state, shelf.run(shelf_state, x as f64));
                sum += y * y;
            }
            self.energy += sum;
            self.filled += 1;
            if self.filled == self.step_frames {
                self.finish_step();
            }
        }
    }

    fn finish_step(&mut self) {
        self.steps[self.head] = self.energy / self.step_frames as f64;
        self.head = (self.head + 1) % SHORT_TERM_STEPS;
        self.completed += 1;
        self.energy = 0.0;
        self.filled = 0;
        if self.history {
            if self.completed >= MOMENTARY_STEPS {
                self.blocks.push(self.mean_of_last(MOMENTARY_STEPS));
            }
            if self.completed >= SHORT_TERM_STEPS {
                self.short_terms.push(self.mean_of_last(SHORT_TERM_STEPS));
            }
        }
    }

    /// Mean power of the last `n` steps. Steps before the start count as
    /// silence.
    fn mean_of_last(&self, n: usize) -> f64 {
        let sum: f64 = (1..=n)
            .map(|back| self.steps[(self.head + SHORT_TERM_STEPS - back) % SHORT_TERM_STEPS])
            .sum();
        sum / n as f64
    }

    /// Loudness of the last 400 ms, in LUFS.
    pub fn momentary(&self) -> f64 {
        power_to_lufs(self.mean_of_last(MOMENTARY_STEPS))
    }

    /// Loudness of the last 3 s, in LUFS.
    pub fn short_term(&self) -> f64 {
        power_to_lufs(self.mean_of_last(SHORT_TERM_STEPS))
    }

    /// Integrated loudness of everything measured, in LUFS. Needs `history`.
    pub fn integrated(&self) -> f64 {
        let absolute = gated_mean(&self.blocks, ABSOLUTE_GATE_LUFS);
        if absolute <= 0.0 {
            return f64::NEG_INFINITY;
        }
        let relative = power_to_lufs(absolute) + RELATIVE_GATE_LU;
        power_to_lufs(gated_mean(&self.blocks, relative.max(ABSOLUTE_GATE_LUFS)))
    }

    /// Loudness range after EBU Tech 3342, in LU. Needs `history`. Zero when
    /// fewer than two short-term values pass the gating.
    pub fn loudness_range(&self) -> f64 {
        let absolute = gated_mean(&self.short_terms, ABSOLUTE_GATE_LUFS);
        if absolute <= 0.0 {
            return 0.0;
        }
        let threshold = lufs_to_power(power_to_lufs(absolute) + RANGE_RELATIVE_GATE_LU)
            .max(lufs_to_power(ABSOLUTE_GATE_LUFS));
        let mut kept: Vec<f64> = self
            .short_terms
            .iter()
            .filter(|&&p| p > threshold)
            .map(|&p| power_to_lufs(p))
            .collect();
        if kept.len() < 2 {
            return 0.0;
        }
        kept.sort_by(f64::total_cmp);
        let at = |fraction: f64| kept[((kept.len() - 1) as f64 * fraction).round() as usize];
        at(0.95) - at(0.10)
    }

    /// The loudest momentary value seen, in LUFS. Needs `history`.
    pub fn max_momentary(&self) -> f64 {
        power_to_lufs(self.blocks.iter().copied().fold(0.0, f64::max))
    }

    /// The loudest short-term value seen, in LUFS. Needs `history`.
    pub fn max_short_term(&self) -> f64 {
        power_to_lufs(self.short_terms.iter().copied().fold(0.0, f64::max))
    }
}

/// Mean power of the blocks louder than `threshold_lufs`. Zero when none is.
fn gated_mean(blocks: &[f64], threshold_lufs: f64) -> f64 {
    let threshold = lufs_to_power(threshold_lufs);
    let (sum, count) = blocks
        .iter()
        .filter(|&&p| p > threshold)
        .fold((0.0, 0usize), |(sum, count), &p| (sum + p, count + 1));
    if count == 0 {
        0.0
    } else {
        sum / count as f64
    }
}

/// Taps on each side of an upsampled point. Sixteen taps per phase.
const TRUE_PEAK_HALF_TAPS: usize = 8;
const TRUE_PEAK_TAPS: usize = 2 * TRUE_PEAK_HALF_TAPS;
const OVERSAMPLING: usize = 4;
const KAISER_BETA: f64 = 7.0;

/// Modified Bessel function of the first kind, order zero.
fn bessel_i0(x: f64) -> f64 {
    let mut sum = 1.0;
    let mut term = 1.0;
    let half = x / 2.0;
    for k in 1..50 {
        term *= half / k as f64;
        sum += term * term;
        if term * term < 1e-12 * sum {
            break;
        }
    }
    sum
}

/// The filter of each phase between two samples. Phase `p` (1 to 3) is the
/// point `p/4` of a sample after sample `n`. It reads samples `n - 7` to
/// `n + 8`.
fn true_peak_phases() -> [[f64; TRUE_PEAK_TAPS]; OVERSAMPLING - 1] {
    let half = TRUE_PEAK_HALF_TAPS as f64;
    let mut phases = [[0.0; TRUE_PEAK_TAPS]; OVERSAMPLING - 1];
    for (p, phase) in phases.iter_mut().enumerate() {
        let fraction = (p + 1) as f64 / OVERSAMPLING as f64;
        for (tap, h) in phase.iter_mut().enumerate() {
            let offset = tap as f64 - (half - 1.0);
            let t = fraction - offset;
            let sinc = if t == 0.0 {
                1.0
            } else {
                (std::f64::consts::PI * t).sin() / (std::f64::consts::PI * t)
            };
            let r = t / half;
            let window = if r.abs() < 1.0 {
                bessel_i0(KAISER_BETA * (1.0 - r * r).sqrt()) / bessel_i0(KAISER_BETA)
            } else {
                0.0
            };
            *h = sinc * window;
        }
    }
    phases
}

/// What [`true_peak_scan`] finds.
#[derive(Clone, Debug, PartialEq)]
pub struct TruePeakScan {
    /// The largest absolute value over every channel after upsampling four
    /// times, as a linear amplitude.
    pub peak: f64,
    /// The same per channel.
    pub per_channel: Vec<f64>,
    /// Inter-sample overs: how many of the points between samples that the
    /// upsampling adds (three per sample, per channel) lie above full scale.
    /// The samples themselves are not counted here.
    pub inter_sample_overs: u64,
}

/// Upsamples every channel four times, as BS.1770-4 Annex 2 describes, and
/// returns the true peak and the inter-sample overs.
pub fn true_peak_scan(samples: &[f32], channels: usize) -> TruePeakScan {
    let channels = channels.max(1);
    let frames = samples.len() / channels;
    let phases = true_peak_phases();
    let pad = TRUE_PEAK_HALF_TAPS;
    let mut padded = vec![0.0f64; frames + 2 * pad];
    let mut per_channel = vec![0.0f64; channels];
    let mut overs = 0u64;
    for (c, channel_peak) in per_channel.iter_mut().enumerate() {
        for (n, slot) in padded[pad..pad + frames].iter_mut().enumerate() {
            *slot = samples[n * channels + c] as f64;
        }
        let mut peak = 0.0f64;
        for n in 0..frames {
            let x = padded[pad + n];
            peak = peak.max(x.abs());
            // Samples n - 7 ..= n + 8 in the padded buffer.
            let window = &padded[n + 1..n + 1 + TRUE_PEAK_TAPS];
            for phase in &phases {
                let y: f64 = window.iter().zip(phase).map(|(a, b)| a * b).sum::<f64>().abs();
                if y > 1.0 {
                    overs += 1;
                }
                peak = peak.max(y);
            }
        }
        *channel_peak = peak;
    }
    TruePeakScan { peak: per_channel.iter().copied().fold(0.0, f64::max), per_channel, inter_sample_overs: overs }
}

/// The true peak of interleaved samples, as a linear amplitude: the largest
/// absolute value over every channel after upsampling four times.
pub fn true_peak(samples: &[f32], channels: usize) -> f64 {
    true_peak_scan(samples, channels).peak
}

/// The largest absolute sample value, as a linear amplitude.
pub fn sample_peak(samples: &[f32]) -> f64 {
    samples.iter().fold(0.0f64, |m, &s| m.max((s as f64).abs()))
}

/// Integrated loudness of interleaved samples, in LUFS.
pub fn integrated_loudness(samples: &[f32], channels: usize, sample_rate: u32) -> f64 {
    let mut meter = LoudnessMeter::new(channels, sample_rate, true);
    meter.push(samples);
    meter.integrated()
}

/// Everything measured over a whole buffer. Minus infinity is `null` in JSON.
#[derive(Clone, Copy, Debug, Serialize, PartialEq)]
pub struct LoudnessReport {
    pub integrated_lufs: Option<f64>,
    pub loudness_range_lu: f64,
    pub true_peak_dbtp: Option<f64>,
    pub sample_peak_dbfs: Option<f64>,
    pub max_momentary_lufs: Option<f64>,
    pub max_short_term_lufs: Option<f64>,
    pub duration_seconds: f64,
}

/// Measures interleaved samples.
pub fn measure(samples: &[f32], channels: usize, sample_rate: u32) -> LoudnessReport {
    let channels = channels.max(1);
    let mut meter = LoudnessMeter::new(channels, sample_rate, true);
    meter.push(samples);
    LoudnessReport {
        integrated_lufs: finite(meter.integrated()),
        loudness_range_lu: meter.loudness_range(),
        true_peak_dbtp: finite(amplitude_to_db(true_peak(samples, channels))),
        sample_peak_dbfs: finite(amplitude_to_db(sample_peak(samples))),
        max_momentary_lufs: finite(meter.max_momentary()),
        max_short_term_lufs: finite(meter.max_short_term()),
        duration_seconds: (samples.len() / channels) as f64 / sample_rate.max(1) as f64,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analysis::signals::stereo_sine;

    #[test]
    fn k_weighting_at_48k_matches_the_coefficients_printed_in_the_standard() {
        let [shelf, high_pass] = k_weighting(48_000.0);
        let close = |a: f64, b: f64| (a - b).abs() < 1e-9;
        assert!(close(shelf.b0, 1.53512485958697), "{shelf:?}");
        assert!(close(shelf.b1, -2.69169618940638), "{shelf:?}");
        assert!(close(shelf.b2, 1.19839281085285), "{shelf:?}");
        assert!(close(shelf.a1, -1.69065929318241), "{shelf:?}");
        assert!(close(shelf.a2, 0.73248077421585), "{shelf:?}");
        assert!(close(high_pass.a1, -1.99004745483398), "{high_pass:?}");
        assert!(close(high_pass.a2, 0.99007225036621), "{high_pass:?}");
    }

    #[test]
    fn a_997_hz_sine_at_minus_23_dbfs_in_stereo_reads_minus_23_lufs() {
        for rate in [44_100, 48_000] {
            let samples = stereo_sine(997.0, -23.0, 20.0, rate);
            let report = measure(&samples, 2, rate);
            let integrated = report.integrated_lufs.unwrap();
            assert!((integrated + 23.0).abs() <= 0.1, "{rate} Hz: {integrated}");
            let momentary = report.max_momentary_lufs.unwrap();
            let short_term = report.max_short_term_lufs.unwrap();
            assert!((momentary + 23.0).abs() <= 0.1, "{rate} Hz momentary: {momentary}");
            assert!((short_term + 23.0).abs() <= 0.1, "{rate} Hz short-term: {short_term}");
        }
    }

    #[test]
    fn silence_reads_minus_infinity() {
        let silence = vec![0.0f32; 48_000 * 2 * 5];
        let report = measure(&silence, 2, 48_000);
        assert_eq!(integrated_loudness(&silence, 2, 48_000), f64::NEG_INFINITY);
        assert_eq!(report.integrated_lufs, None);
        assert_eq!(report.true_peak_dbtp, None);
        assert_eq!(report.max_momentary_lufs, None);
        assert_eq!(report.loudness_range_lu, 0.0);
        let mut meter = LoudnessMeter::new(2, 48_000, false);
        meter.push(&silence);
        assert_eq!(meter.momentary(), f64::NEG_INFINITY);
        assert_eq!(meter.short_term(), f64::NEG_INFINITY);
    }

    #[test]
    fn long_digital_silence_does_not_lower_the_integrated_loudness() {
        let rate = 48_000;
        let mut samples = stereo_sine(997.0, -23.0, 10.0, rate);
        samples.extend(vec![0.0f32; rate as usize * 2 * 60]);
        samples.extend(stereo_sine(997.0, -23.0, 10.0, rate));
        let integrated = integrated_loudness(&samples, 2, rate);
        assert!((integrated + 23.0).abs() <= 0.1, "{integrated}");
    }

    /// EBU Tech 3341, test 4: quiet passages above the absolute threshold
    /// but under the relative one do not count.
    #[test]
    fn quiet_passages_below_the_relative_threshold_do_not_count() {
        let rate = 48_000;
        let mut samples = Vec::new();
        for (dbfs, seconds) in [(-72.0, 10.0), (-36.0, 10.0), (-23.0, 60.0), (-36.0, 10.0), (-72.0, 10.0)] {
            samples.extend(stereo_sine(1000.0, dbfs, seconds, rate));
        }
        let integrated = integrated_loudness(&samples, 2, rate);
        assert!((integrated + 23.0).abs() <= 0.1, "{integrated}");

        // Without the relative gating, the -36 dBFS passages pull the mean down.
        let mut meter = LoudnessMeter::new(2, rate, true);
        meter.push(&samples);
        let only_absolute = power_to_lufs(gated_mean(&meter.blocks, ABSOLUTE_GATE_LUFS));
        assert!(only_absolute < -23.5, "{only_absolute}");
    }

    /// EBU Tech 3342, test 1: 20 s at -20 LUFS, then 20 s at -30 LUFS.
    #[test]
    fn loudness_range_of_two_levels_ten_lu_apart_is_ten_lu() {
        let rate = 48_000;
        let mut samples = stereo_sine(1000.0, -20.0, 20.0, rate);
        samples.extend(stereo_sine(1000.0, -30.0, 20.0, rate));
        let range = measure(&samples, 2, rate).loudness_range_lu;
        assert!((range - 10.0).abs() <= 1.0, "{range}");
    }

    #[test]
    fn true_peak_finds_the_peak_between_samples() {
        // A sine at a quarter of the sample rate, shifted by 45 degrees: every
        // sample sits at 0.707, and the waveform reaches 1.0 between them.
        let samples: Vec<f32> = (0..4800)
            .flat_map(|n| {
                let x = (std::f64::consts::FRAC_PI_2 * n as f64 + std::f64::consts::FRAC_PI_4).sin() as f32;
                [x, x]
            })
            .collect();
        let sample_db = amplitude_to_db(sample_peak(&samples));
        let true_db = amplitude_to_db(true_peak(&samples, 2));
        assert!((sample_db + 3.01).abs() < 0.01, "sample peak {sample_db}");
        assert!(true_db > sample_db + 2.5, "true peak {true_db}, sample peak {sample_db}");
        assert!(true_db.abs() < 0.2, "true peak {true_db}");
    }

    #[test]
    fn samples_at_full_scale_hide_a_true_peak_of_plus_3_dbtp() {
        // The classic case: a sine at a quarter of the sample rate, shifted by
        // 45 degrees, with every sample at full scale. The waveform between
        // the samples reaches the square root of two, +3.01 dBTP.
        let samples: Vec<f32> = (0..4800).flat_map(|n| {
            let x = if n % 4 < 2 { 1.0f32 } else { -1.0 };
            [x, x]
        }).collect();
        let scan = true_peak_scan(&samples, 2);
        let true_db = amplitude_to_db(scan.peak);
        assert!((true_db - 3.01).abs() < 0.2, "true peak {true_db}");
        assert_eq!(amplitude_to_db(sample_peak(&samples)), 0.0);
        // Every gap between two samples holds points above full scale, except
        // near the ends where the filter sees the silence around the signal.
        assert!(scan.inter_sample_overs > 2 * 4700, "{} overs", scan.inter_sample_overs);
    }

    #[test]
    fn a_sine_under_full_scale_has_no_inter_sample_overs() {
        let samples = stereo_sine(997.0, -1.0, 2.0, 48_000);
        assert_eq!(true_peak_scan(&samples, 2).inter_sample_overs, 0);
    }

    #[test]
    fn the_k_weighted_frame_power_of_a_calibration_tone_reads_its_loudness() {
        let samples = stereo_sine(997.0, -23.0, 5.0, 48_000);
        let power = k_weighted_frame_power(&samples, 2, 48_000);
        // Skip the first second, where the filters settle.
        let tail = &power[48_000..];
        let mean = tail.iter().map(|&p| p as f64).sum::<f64>() / tail.len() as f64;
        let lufs = power_to_lufs(mean);
        assert!((lufs + 23.0).abs() < 0.1, "{lufs}");
    }

    #[test]
    fn true_peak_of_sines_matches_their_amplitude() {
        // A sine that starts or stops abruptly has real overshoot between
        // samples at its edges, so each one fades in and out over 20 ms.
        let rate = 48_000;
        let frames = 9600;
        let fade = 960.0;
        for (hz, phase) in [(997.0, 0.3), (5_000.0, 1.1), (15_000.0, 0.7)] {
            let samples: Vec<f32> = (0..frames)
                .flat_map(|n| {
                    let edge = (n.min(frames - 1 - n) as f64 / fade).min(1.0);
                    let gain = 0.5 - 0.5 * (std::f64::consts::PI * edge).cos();
                    let x = (0.5 * gain * (2.0 * std::f64::consts::PI * hz * n as f64 / rate as f64 + phase).sin()) as f32;
                    [x, x]
                })
                .collect();
            let true_db = amplitude_to_db(true_peak(&samples, 2));
            assert!((true_db + 6.02).abs() < 0.2, "{hz} Hz: {true_db}");
        }
    }
}

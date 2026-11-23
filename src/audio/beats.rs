//! Hits and tempo of a recording.
//!
//! A producer drops a loop into a song and expects it to fit the bars. To
//! stretch it to the song's tempo, the engine needs the loop's own tempo and
//! the place of its first downbeat. To cut it on its hits, it needs the hits.
//!
//! ## Hits
//!
//! A hit shows as a sudden rise of energy across the spectrum. The detector
//! measures that rise with *spectral flux* on a log-compressed magnitude
//! spectrum (Dixon, "Onset Detection Revisited", DAFx 2006; the log
//! compression is from Klapuri 1999). Flux reacts to a hat on top of a ringing
//! bass, which an energy envelope misses, and it costs one FFT per frame. A
//! frame lasts 23 ms and frames are 5.8 ms apart, so a hit is first known to
//! within a frame. Each hit is then placed again on the waveform itself: the
//! place where the level starts to rise towards the peak of the hit. That
//! brings the place to within a millisecond on clean material.
//!
//! A hit also gets its strength and the time it takes to rise. A pad that
//! swells over 200 ms is not a hit, however loud it gets.
//!
//! ## Tempo
//!
//! For each tempo from 60 to 200 BPM, in steps of 0.1 BPM, the detector lays
//! a beat grid over the hits and measures how much of their weight sits on
//! the grid lines. A hit weighs by how much its bass rises, so the grid locks
//! to kicks and snares and not to the hats between them.
//!
//! - **Half and double tempo.** A grid twice as fine holds every hit of the
//!   coarser one, so the beat is the slowest tempo that holds nearly as much
//!   as the best. The 8th notes of a drum and bass loop at 174 make 174 win
//!   over 87. The swung 8th notes of a breakbeat at 90 miss the grid of 180.
//! - **Downbeat.** A loop starts on its downbeat, so the grid goes through
//!   the first strong hit, after any silence.
//!
//! The beat period is then fitted by least squares to the hits that sit on
//! beats. That brings the tempo of a two-bar loop to within 0.05 BPM.
//!
//! Without at least four clear hits on the grid, there is no tempo. A guess
//! would stretch a pad or a one-shot, and that must never happen.

use rustfft::{num_complex::Complex, FftPlanner};
use serde::{Deserialize, Serialize};

use crate::audio::sample::SampleData;

/// One hit in a recording.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Hit {
    /// Where the hit starts, in seconds from the start of the recording.
    pub seconds: f64,
    /// How strong the hit is, from 0 to 1. The strongest hit is 1.
    pub strength: f32,
    /// How long the level takes to rise from 10 % to 90 % of the hit's peak,
    /// in seconds.
    pub rise_seconds: f64,
    /// How much the bass rises at the hit, from 0 to 1. A kick or a snare is
    /// high, a hat is near 0. Beats carry the kick and the snare, so the
    /// tempo leans on this.
    pub bass: f32,
}

/// The tempo of a recording and where its bars start.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Tempo {
    pub bpm: f64,
    /// How sure the detector is, from 0 to 1.
    pub confidence: f64,
    /// The length of a bar of four beats, in seconds.
    pub bar_seconds: f64,
    /// Where the first downbeat is, in seconds from the start of the recording.
    pub first_downbeat_seconds: f64,
}

/// What the detector found in a recording.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BeatAnalysis {
    pub duration_seconds: f64,
    /// Every hit, in time order. A clear hit rises within [`CLEAR_RISE`].
    pub hits: Vec<Hit>,
    /// `None` when the recording has no steady beat.
    pub tempo: Option<Tempo>,
}

/// A hit that rises slower than this is a swell, not a hit.
pub const CLEAR_RISE: f64 = 0.025;

/// Hits closer than this are one hit.
const MIN_GAP: f64 = 0.03;

const MIN_BPM: f64 = 60.0;
const MAX_BPM: f64 = 200.0;

/// The hits and the tempo of `sample`.
pub fn analyze(sample: &SampleData) -> BeatAnalysis {
    let mono = mono(sample);
    let rate = sample.sample_rate.max(1) as f64;
    let hits = detect_hits(&mono, rate);
    let duration_seconds = mono.len() as f64 / rate;
    let tempo = estimate_tempo(&hits, duration_seconds);
    BeatAnalysis { duration_seconds, hits, tempo }
}

/// The channels of `sample` summed to one.
pub fn mono(sample: &SampleData) -> Vec<f32> {
    let channels = sample.channels.max(1) as usize;
    if channels == 1 {
        return sample.buffer.clone();
    }
    sample
        .buffer
        .chunks_exact(channels)
        .map(|frame| frame.iter().sum::<f32>() / channels as f32)
        .collect()
}

// ── Hits ─────────────────────────────────────────────────────────────────────

/// Every hit in `x`, sampled at `rate` Hz, in time order.
pub fn detect_hits(x: &[f32], rate: f64) -> Vec<Hit> {
    if x.is_empty() || rate <= 0.0 {
        return Vec::new();
    }
    // Flux needs no more than 11 kHz of spectrum, so a fast rate is halved
    // first. That halves the cost of the FFTs.
    let (signal, flux_rate) = if rate > 32_000.0 {
        (x.chunks(2).map(|pair| pair.iter().sum::<f32>() / pair.len() as f32).collect::<Vec<f32>>(), rate / 2.0)
    } else {
        (x.to_vec(), rate)
    };
    let frame = if flux_rate > 16_000.0 { 512 } else { 256 };
    let hop = frame / 4;
    let low_bins = ((250.0 * frame as f64 / flux_rate).ceil() as usize).max(2);
    let (novelty, bass) = spectral_flux(&signal, frame, hop, low_bins);
    let bass_max = bass.iter().copied().fold(0.0f32, f32::max).max(1e-9);
    let hop_seconds = hop as f64 / flux_rate;
    // A frame's flux belongs to the frame's end: the new sound entered there.
    let frame_seconds = frame as f64 / flux_rate;
    let peaks = pick_peaks(&novelty, hop_seconds);
    let max = peaks.iter().map(|&(_, v)| v).fold(0.0f32, f32::max);
    if max <= 0.0 {
        return Vec::new();
    }
    let envelope = TrailingMax::new(x, rate);
    let mut hits: Vec<Hit> = Vec::new();
    for (index, value) in peaks {
        let rough = index as f64 * hop_seconds + frame_seconds;
        let Some((seconds, rise_seconds)) = envelope.place(rough, frame_seconds) else { continue };
        let strength = value / max;
        // The bass of a kick keeps rising for a frame or two after the
        // broadband click.
        let bass_here = bass[index.saturating_sub(1)..(index + 3).min(bass.len())].iter().copied().fold(0.0f32, f32::max) / bass_max;
        match hits.last_mut() {
            Some(last) if seconds - last.seconds < MIN_GAP => {
                if strength > last.strength {
                    *last = Hit { seconds: last.seconds.min(seconds), strength, rise_seconds, bass: bass_here.max(last.bass) };
                }
            }
            _ => hits.push(Hit { seconds, strength, rise_seconds, bass: bass_here }),
        }
    }
    hits
}

/// The rise of log-compressed magnitude across all bins from each frame to
/// the next, and the same over the lowest `low_bins` bins alone. The signal
/// is silent before its start, so a sound at the very start is a rise too.
fn spectral_flux(x: &[f32], frame: usize, hop: usize, low_bins: usize) -> (Vec<f32>, Vec<f32>) {
    let mut planner = FftPlanner::<f32>::new();
    let fft = planner.plan_fft_forward(frame);
    let window: Vec<f32> = (0..frame)
        .map(|i| 0.5 - 0.5 * (2.0 * std::f32::consts::PI * i as f32 / frame as f32).cos())
        .collect();
    let bins = frame / 2;
    let mut previous = vec![0.0f32; bins];
    let mut current = vec![0.0f32; bins];
    let mut buffer = vec![Complex::new(0.0f32, 0.0); frame];
    let mut scratch = vec![Complex::new(0.0f32, 0.0); fft.get_inplace_scratch_len()];
    // Frames start before the signal so the first sound counts as a rise.
    let first = -(frame as i64) + hop as i64;
    let count = ((x.len() as i64 - first) / hop as i64).max(0) as usize;
    let mut novelty = Vec::with_capacity(count);
    let mut low = Vec::with_capacity(count);
    for k in 0..count {
        let start = first + (k * hop) as i64;
        for (i, slot) in buffer.iter_mut().enumerate() {
            let at = start + i as i64;
            let v = if at >= 0 && (at as usize) < x.len() { x[at as usize] } else { 0.0 };
            *slot = Complex::new(v * window[i], 0.0);
        }
        fft.process_with_scratch(&mut buffer, &mut scratch);
        let mut flux = 0.0f32;
        let mut low_flux = 0.0f32;
        for b in 0..bins {
            current[b] = (1.0 + 100.0 * buffer[b].norm()).ln();
            let rise = (current[b] - previous[b]).max(0.0);
            flux += rise;
            if b < low_bins {
                low_flux += rise;
            }
        }
        std::mem::swap(&mut previous, &mut current);
        novelty.push(flux);
        low.push(low_flux);
    }
    // Index `k` of the result is the frame that starts at `first + k·hop`,
    // whose end is `(k + 1)·hop`. Callers count from the frame end.
    (novelty, low)
}

/// The frames where the flux peaks above its surroundings, with the flux.
fn pick_peaks(novelty: &[f32], hop_seconds: f64) -> Vec<(usize, f32)> {
    if novelty.is_empty() {
        return Vec::new();
    }
    let max = novelty.iter().copied().fold(0.0f32, f32::max);
    if max <= 0.0 {
        return Vec::new();
    }
    let around = ((0.1 / hop_seconds).round() as usize).max(1);
    let near = ((0.02 / hop_seconds).round() as usize).max(1);
    // A running sum makes the local mean O(1) per frame.
    let mut prefix = vec![0.0f64; novelty.len() + 1];
    for (i, v) in novelty.iter().enumerate() {
        prefix[i + 1] = prefix[i] + *v as f64;
    }
    let floor = 0.04 * max;
    let mut peaks = Vec::new();
    for k in 0..novelty.len() {
        let v = novelty[k];
        if v < floor {
            continue;
        }
        let lo = k.saturating_sub(near);
        let hi = (k + near + 1).min(novelty.len());
        if novelty[lo..hi].iter().any(|&w| w > v) || novelty[lo..k].iter().any(|&w| w >= v) {
            continue;
        }
        let a = k.saturating_sub(around);
        let b = (k + around + 1).min(novelty.len());
        let mean = (prefix[b] - prefix[a]) / (b - a) as f64;
        if (v as f64) < 1.5 * mean + 0.02 * max as f64 {
            continue;
        }
        peaks.push((k, v));
    }
    peaks
}

/// The level of a signal as the largest magnitude over the last 10 ms, in
/// bins of a quarter of a millisecond. A low kick crosses zero, and the 10 ms
/// keep its level from dipping at each crossing. A rise shows at once.
struct TrailingMax {
    bins: Vec<f32>,
    bin_seconds: f64,
}

impl TrailingMax {
    fn new(x: &[f32], rate: f64) -> Self {
        let bin = ((rate * 0.00025).round() as usize).max(1);
        let peaks: Vec<f32> = x.chunks(bin).map(|c| c.iter().fold(0.0f32, |m, v| m.max(v.abs()))).collect();
        let span = 40; // 10 ms
        let mut bins = Vec::with_capacity(peaks.len());
        let mut window: std::collections::VecDeque<(usize, f32)> = std::collections::VecDeque::new();
        for (i, &p) in peaks.iter().enumerate() {
            while window.back().is_some_and(|&(_, v)| v <= p) {
                window.pop_back();
            }
            window.push_back((i, p));
            while window.front().is_some_and(|&(j, _)| j + span <= i) {
                window.pop_front();
            }
            bins.push(window.front().map_or(0.0, |&(_, v)| v));
        }
        Self { bins, bin_seconds: bin as f64 / rate }
    }

    /// The start and the rise time of the hit that the flux found in the
    /// frame of `frame` seconds that ends at `rough` seconds. `None` when the
    /// level does not rise there.
    fn place(&self, rough: f64, frame: f64) -> Option<(f64, f64)> {
        let index = |s: f64| ((s / self.bin_seconds).round().max(0.0) as usize).min(self.bins.len());
        // The hit started somewhere in the frame. Look back over the whole
        // frame and a little more, for the level before it.
        let back = frame + 0.008;
        let lo = index(rough - back);
        let hi = index(rough + 0.012);
        if hi <= lo + 1 {
            return None;
        }
        let (peak_at, peak) = (lo..hi).map(|i| (i, self.bins[i])).fold((lo, 0.0f32), |best, c| if c.1 > best.1 { c } else { best });
        if peak <= 0.0 {
            return None;
        }
        // The level before the rise: the quietest point between the start
        // of the window and the peak.
        // Before the start of the recording there is silence.
        let floor = if rough - back < 0.0 { 0.0 } else { self.bins[lo..=peak_at].iter().copied().fold(f32::INFINITY, f32::min) };
        if peak < floor * 1.25 + 1e-4 {
            return None;
        }
        let at = |fraction: f32| {
            let level = floor + fraction * (peak - floor);
            let mut i = peak_at;
            while i > lo && self.bins[i - 1] > level {
                i -= 1;
            }
            // A hit that starts with the recording starts at its first bin.
            if i == lo && lo == 0 && self.bins[0] > level {
                return 0;
            }
            i
        };
        let start = at(0.1);
        let top = (start..=peak_at).find(|&i| self.bins[i] >= floor + 0.9 * (peak - floor)).unwrap_or(peak_at);
        Some((start as f64 * self.bin_seconds, (top - start) as f64 * self.bin_seconds))
    }
}

// ── Tempo ────────────────────────────────────────────────────────────────────

/// The tempo of the hits of a recording that lasts `duration` seconds, or
/// `None` when they do not keep a steady beat.
pub fn estimate_tempo(hits: &[Hit], duration: f64) -> Option<Tempo> {
    // A hit weighs by its bass, and a little by its strength, so a beat grid
    // locks to the kicks and snares rather than to the hats between them.
    let clear: Vec<(f64, f64)> = hits
        .iter()
        .filter(|h| h.rise_seconds <= CLEAR_RISE && h.strength >= 0.1)
        .map(|h| (h.seconds, h.bass as f64 + 0.2 * h.strength as f64))
        .collect();
    if clear.len() < 4 {
        return None;
    }
    // The scan reads the first 30 seconds. That holds dozens of beats, and
    // the fit below uses every hit.
    let start = clear[0].0;
    let window: Vec<(f64, f64)> = clear.iter().copied().filter(|&(t, _)| t - start <= 30.0).collect();
    let mut anchors = window.clone();
    anchors.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap());
    anchors.truncate(16);
    let total: f64 = window.iter().map(|&(_, w)| w).sum();
    // Every tempo in range, in steps of 0.1 BPM: the share of the weight
    // that sits on its beats, for the best place of the grid.
    let scan: Vec<(f64, f64)> = (0..=((MAX_BPM - MIN_BPM) * 10.0).round() as usize)
        .map(|i| MIN_BPM + i as f64 * 0.1)
        .map(|bpm| (bpm, on_beat_share(&window, &anchors, 60.0 / bpm, total)))
        .collect();
    let top = scan.iter().map(|&(_, s)| s).fold(0.0, f64::max);
    if top <= 0.0 {
        return None;
    }
    // A grid half as fine holds every hit of the coarser one, and more. So
    // the beat is the slowest peak that holds nearly as much as the best.
    let (bpm, share) = (0..scan.len())
        .filter(|&i| {
            let s = scan[i].1;
            (i == 0 || s >= scan[i - 1].1) && (i + 1 == scan.len() || s > scan[i + 1].1)
        })
        .map(|i| scan[i])
        .find(|&(_, s)| s >= 0.9 * top)?;
    // Fit the period to the hits that sit on beats.
    let BeatFit { period, first_beat, hit_beats } = fit_beats(&clear, &anchors, 60.0 / bpm)?;
    let bpm = 60.0 / period;
    if !(MIN_BPM * 0.97..=MAX_BPM * 1.03).contains(&bpm) {
        return None;
    }
    // The beat must be heard across the recording: hits on at least four
    // beats, which cover at least two beats.
    let first_k = hit_beats.iter().copied().min()?;
    let last_k = hit_beats.iter().copied().max()?;
    if hit_beats.len() < 4 || last_k - first_k < 2 {
        return None;
    }
    let confidence = share.clamp(0.0, 1.0);
    if confidence < 0.3 {
        return None;
    }
    let _ = duration;
    Some(Tempo { bpm, confidence, bar_seconds: 4.0 * period, first_downbeat_seconds: first_beat })
}

/// How near a hit `beats` from a grid line is to it: 1 on the line, 0 from
/// a tenth of a beat away.
fn closeness(beats: f64) -> f64 {
    let off = (beats - beats.round()).abs() / 0.1;
    (1.0 - off * off).max(0.0)
}

/// The share of the weight of the hits that sits on a grid with beats
/// `period` apart, for the best place of the grid. The grid is tried
/// through each of the `anchors`.
fn on_beat_share(clear: &[(f64, f64)], anchors: &[(f64, f64)], period: f64, total: f64) -> f64 {
    anchors
        .iter()
        .map(|&(anchor, _)| clear.iter().map(|&(t, w)| w * closeness((t - anchor) / period)).sum::<f64>() / total)
        .fold(0.0, f64::max)
}

/// A grid of beats fitted to the hits of a recording.
struct BeatFit {
    /// Seconds from one beat to the next.
    period: f64,
    /// The time of the first beat that has a hit, in seconds.
    first_beat: f64,
    /// The beat number of each hit on the grid, counted from `first_beat`.
    hit_beats: Vec<i64>,
}

/// The grid of beats fitted by least squares to the hits within an eighth of
/// a beat of the grid with period `period`.
fn fit_beats(clear: &[(f64, f64)], anchors: &[(f64, f64)], period: f64) -> Option<BeatFit> {
    // A loop starts on its downbeat. So the grid goes through the first
    // strong hit, unless another place holds far more of the hits.
    let total: f64 = clear.iter().map(|&(_, w)| w).sum();
    let share = |anchor: f64| on_beat_share(clear, &[(anchor, 0.0)], period, total);
    let best = anchors.iter().map(|&(a, _)| (a, share(a))).fold((0.0, -1.0), |best, c| if c.1 > best.1 + 1e-9 { c } else { best });
    let strongest = clear.iter().map(|&(_, w)| w).fold(0.0, f64::max);
    let first = clear.iter().find(|&&(_, w)| w >= 0.5 * strongest).map_or(best.0, |&(t, _)| t);
    let mut origin = if share(first) >= 0.6 * best.1 { first } else { best.0 };
    let mut period = period;
    let mut hit_beats = Vec::new();
    // Two rounds: the second uses the fitted grid to pick the hits again.
    for _ in 0..2 {
        hit_beats.clear();
        let mut points: Vec<(f64, f64, f64)> = Vec::new();
        for &(t, w) in clear {
            let k = ((t - origin) / period).round();
            if (t - origin - k * period).abs() <= period / 8.0 {
                points.push((k, t, w));
                hit_beats.push(k as i64);
            }
        }
        if points.len() < 2 {
            return None;
        }
        // Weighted least squares of t = origin + k · period.
        let sw: f64 = points.iter().map(|p| p.2).sum();
        let mk = points.iter().map(|p| p.2 * p.0).sum::<f64>() / sw;
        let mt = points.iter().map(|p| p.2 * p.1).sum::<f64>() / sw;
        let skk: f64 = points.iter().map(|p| p.2 * (p.0 - mk) * (p.0 - mk)).sum();
        let skt: f64 = points.iter().map(|p| p.2 * (p.0 - mk) * (p.1 - mt)).sum();
        if skk <= 0.0 {
            return None;
        }
        period = skt / skk;
        origin = mt - period * mk;
    }
    // The first beat that has a hit is the first downbeat. A loop starts on
    // its downbeat, after any silence before it.
    let first_k = hit_beats.iter().copied().min()?;
    let first = origin + first_k as f64 * period;
    let hit_beats = hit_beats.into_iter().map(|k| k - first_k).collect();
    Some(BeatFit { period, first_beat: first.max(0.0), hit_beats })
}

/// Synthetic drum loops for tests, with the exact place of every hit.
#[cfg(test)]
pub(crate) mod loops {
    pub const RATE: u32 = 44_100;

    #[derive(Clone, Copy)]
    pub enum Drum {
        Kick,
        Snare,
        Hat,
    }

    /// A tiny noise source, so the loops are the same on every run.
    pub struct Noise(u32);
    impl Noise {
        pub fn new(seed: u32) -> Self {
            Self(seed)
        }
        pub fn next(&mut self) -> f32 {
            self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (self.0 >> 8) as f32 / (1u32 << 24) as f32 * 2.0 - 1.0
        }
    }

    /// Add `drum` to `out`, starting exactly at sample `at`.
    pub fn add(out: &mut [f32], at: usize, drum: Drum, noise: &mut Noise) {
        let rate = RATE as f32;
        let mut phase = 0.0f32;
        let mut last = 0.0f32;
        let length = match drum {
            Drum::Kick => (0.35 * rate) as usize,
            Drum::Snare => (0.25 * rate) as usize,
            Drum::Hat => (0.06 * rate) as usize,
        };
        for i in 0..length {
            let Some(slot) = out.get_mut(at + i) else { break };
            let t = i as f32 / rate;
            let v = match drum {
                Drum::Kick => {
                    let freq = 50.0 + 100.0 * (-t / 0.03).exp();
                    phase += std::f32::consts::TAU * freq / rate;
                    0.9 * phase.sin() * (-t / 0.15).exp()
                }
                Drum::Snare => {
                    phase += std::f32::consts::TAU * 190.0 / rate;
                    let n = noise.next();
                    (0.3 * phase.sin() + 0.5 * n) * (-t / 0.07).exp()
                }
                Drum::Hat => {
                    let n = noise.next();
                    let high = n - last;
                    last = n;
                    0.35 * high * (-t / 0.015).exp()
                }
            };
            *slot += v;
        }
    }

    /// A loop of `beats` beats at `bpm`, with each hit at its beat (a
    /// fraction is allowed), after `lead` seconds of silence. Returns the
    /// audio and the exact second of every hit.
    pub fn render(bpm: f64, beats: f64, lead: f64, hits: &[(f64, Drum)]) -> (Vec<f32>, Vec<f64>) {
        let rate = RATE as f64;
        let length = ((lead + beats * 60.0 / bpm) * rate).round() as usize;
        let mut out = vec![0.0f32; length];
        let mut noise = Noise::new(7);
        let mut times = Vec::new();
        for &(beat, drum) in hits {
            let seconds = lead + beat * 60.0 / bpm;
            let at = (seconds * rate).round() as usize;
            add(&mut out, at, drum, &mut noise);
            times.push(at as f64 / rate);
        }
        times.sort_by(|a, b| a.partial_cmp(b).unwrap());
        times.dedup_by(|a, b| (*a - *b).abs() < 1e-9);
        (out, times)
    }

    /// Four kicks a bar and a hat on every off-beat, for `bars` bars.
    pub fn four_on_the_floor(bars: usize) -> Vec<(f64, Drum)> {
        let mut hits = Vec::new();
        for beat in 0..bars * 4 {
            hits.push((beat as f64, Drum::Kick));
            hits.push((beat as f64 + 0.5, Drum::Hat));
        }
        hits
    }

    /// A breakbeat with swung 8th notes: the off-beat 8th sits at `swing` of
    /// the beat (0.5 is straight).
    pub fn breakbeat(bars: usize, swing: f64) -> Vec<(f64, Drum)> {
        let mut hits = Vec::new();
        for bar in 0..bars {
            let b = bar as f64 * 4.0;
            hits.push((b, Drum::Kick));
            hits.push((b + swing, Drum::Kick));
            hits.push((b + 1.0, Drum::Snare));
            hits.push((b + 2.0 + swing, Drum::Kick));
            hits.push((b + 3.0, Drum::Snare));
            for beat in 0..4 {
                hits.push((b + beat as f64 + swing, Drum::Hat));
            }
        }
        hits
    }

    /// A drum and bass two-step: kick on 1 and the "and" of 3, snare on 2
    /// and 4, hats on every 8th note.
    pub fn two_step(bars: usize) -> Vec<(f64, Drum)> {
        let mut hits = Vec::new();
        for bar in 0..bars {
            let b = bar as f64 * 4.0;
            hits.push((b, Drum::Kick));
            hits.push((b + 1.0, Drum::Snare));
            hits.push((b + 2.5, Drum::Kick));
            hits.push((b + 3.0, Drum::Snare));
            for eighth in 0..8 {
                let at = b + eighth as f64 * 0.5;
                if eighth % 2 == 1 && eighth != 5 {
                    hits.push((at, Drum::Hat));
                }
            }
        }
        hits
    }

    /// A pad: a chord of slow-rising sines that changes to the next chord
    /// with a long crossfade. No hits.
    pub fn pad(seconds: f64) -> Vec<f32> {
        let rate = RATE as f64;
        let length = (seconds * rate) as usize;
        let chords = [[220.0, 277.18, 329.63], [196.0, 246.94, 293.66], [174.61, 220.0, 261.63]];
        let chord_seconds = 2.3;
        (0..length)
            .map(|i| {
                let t = i as f64 / rate;
                let swell = (t / 0.6).min(1.0);
                let position = t / chord_seconds;
                let index = position.floor() as usize;
                let blend = ((position.fract() - 0.6) / 0.4).clamp(0.0, 1.0);
                let tone = |c: usize| chords[c % chords.len()].iter().map(|f| (std::f64::consts::TAU * f * t).sin()).sum::<f64>() / 3.0;
                (0.4 * swell * ((1.0 - blend) * tone(index) + blend * tone(index + 1))) as f32
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::loops::*;
    use super::*;

    /// The largest distance from each expected hit to the nearest hit found,
    /// and how many found hits match no expected hit.
    fn hit_errors(expected: &[f64], found: &[Hit]) -> (f64, usize) {
        let worst = expected
            .iter()
            .map(|e| found.iter().map(|h| (h.seconds - e).abs()).fold(f64::INFINITY, f64::min))
            .fold(0.0, f64::max);
        let extra = found
            .iter()
            .filter(|h| expected.iter().all(|e| (h.seconds - e).abs() > 0.01))
            .count();
        (worst, extra)
    }

    fn analyze_mono(x: Vec<f32>) -> BeatAnalysis {
        analyze(&SampleData { length_samples: x.len(), buffer: x, channels: 1, sample_rate: RATE })
    }

    fn check(bpm: f64, hits: &[(f64, Drum)], beats: f64, lead: f64) -> (BeatAnalysis, f64) {
        let (x, times) = render(bpm, beats, lead, hits);
        let found = analyze_mono(x);
        let (onset_error, extra) = hit_errors(&times, &found.hits);
        let tempo = found.tempo.unwrap_or_else(|| panic!("a loop at {bpm} BPM has a tempo"));
        eprintln!(
            "{bpm} BPM: found {:.3} BPM (confidence {:.2}), worst hit {:.2} ms, {} extra hits, downbeat at {:.4} s",
            tempo.bpm,
            tempo.confidence,
            onset_error * 1000.0,
            extra,
            tempo.first_downbeat_seconds
        );
        assert!((tempo.bpm - bpm).abs() <= 0.5, "tempo {} for a loop at {bpm}", tempo.bpm);
        assert!(onset_error <= 0.005, "a hit is {:.2} ms off", onset_error * 1000.0);
        assert_eq!(extra, 0, "every hit found is a hit of the loop");
        assert!((tempo.bar_seconds - 240.0 / bpm).abs() < 0.01);
        (found, onset_error)
    }

    #[test]
    fn a_four_on_the_floor_loop_at_128_has_its_tempo_and_hits() {
        let (found, _) = check(128.0, &four_on_the_floor(2), 8.0, 0.0);
        assert!(found.tempo.unwrap().first_downbeat_seconds.abs() < 0.005);
    }

    #[test]
    fn a_swung_breakbeat_at_90_is_90_not_180() {
        let (found, _) = check(90.0, &breakbeat(2, 0.62), 8.0, 0.0);
        assert!(found.tempo.unwrap().first_downbeat_seconds.abs() < 0.005);
    }

    #[test]
    fn a_drum_and_bass_loop_at_174_is_174_not_87() {
        let (found, _) = check(174.0, &two_step(4), 16.0, 0.0);
        assert!(found.tempo.unwrap().first_downbeat_seconds.abs() < 0.005);
    }

    #[test]
    fn a_loop_after_80_ms_of_silence_has_its_first_downbeat_there() {
        let (found, _) = check(128.0, &four_on_the_floor(2), 8.0, 0.08);
        let downbeat = found.tempo.unwrap().first_downbeat_seconds;
        assert!((downbeat - 0.08).abs() <= 0.005, "first downbeat at {downbeat}");
    }

    #[test]
    fn every_kick_is_found_at_8_khz() {
        let rate = 8000.0;
        let beat = 60.0 / 128.0;
        let x: Vec<f32> = (0..(8.0 * beat * rate) as usize)
            .map(|i| {
                let t = i as f64 / rate;
                let since = t - (t / beat).floor() * beat;
                (0.8 * (std::f64::consts::TAU * 60.0 * since).sin() * (-since / 0.08).exp()) as f32
            })
            .collect();
        let found: Vec<f64> = detect_hits(&x, rate).iter().map(|h| h.seconds).collect();
        assert_eq!(found.len(), 8, "{found:?}");
        for (k, s) in found.iter().enumerate() {
            assert!((s - k as f64 * beat).abs() <= 0.003, "kick {k} at {s}");
        }
    }

    #[test]
    fn a_sustained_pad_has_no_tempo() {
        let found = analyze_mono(pad(8.0));
        assert_eq!(found.tempo, None, "hits found: {:?}", found.hits);
        assert!(found.hits.iter().all(|h| h.rise_seconds > CLEAR_RISE || h.strength < 0.1), "{:?}", found.hits);
    }

    #[test]
    fn a_single_hit_has_no_tempo() {
        let (x, _) = render(120.0, 4.0, 0.0, &[(0.0, Drum::Kick)]);
        assert_eq!(analyze_mono(x).tempo, None);
    }

    #[test]
    fn three_minutes_take_well_under_a_second() {
        let (bar, _) = render(128.0, 4.0, 0.0, &four_on_the_floor(1));
        let mut x = Vec::new();
        while x.len() < 180 * RATE as usize * 2 {
            x.extend_from_slice(&bar);
        }
        // A stereo file of three minutes.
        let stereo: Vec<f32> = x.iter().take(180 * RATE as usize).flat_map(|v| [*v, *v]).collect();
        let sample = SampleData { length_samples: stereo.len() / 2, buffer: stereo, channels: 2, sample_rate: RATE };
        let started = std::time::Instant::now();
        let found = analyze(&sample);
        let took = started.elapsed();
        eprintln!("three minutes analysed in {took:?}");
        assert!(took.as_secs_f64() < 0.5, "took {took:?}");
        assert!((found.tempo.unwrap().bpm - 128.0).abs() < 0.05);
    }
}

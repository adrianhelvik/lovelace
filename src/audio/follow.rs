//! Audio that follows the song's tempo.
//!
//! `warp(file("loop.wav"), tempo: 128)` says that the loop was played at
//! 128 BPM. When the clip is placed in a song, every beat of the loop lands
//! on a beat of the song, at the song's tempo, through tempo changes too.
//! Warp markers pin a place in the file to a beat of the clip, so a late hit
//! can be pulled onto the beat.
//!
//! The clip is stretched when the song is prepared, never while it plays.
//!
//! ## The time map
//!
//! A clip maps each second of its audio to a beat of the clip: with no
//! markers, `beat = seconds · tempo / 60`. Markers make the map piecewise
//! linear. Before the first marker and after the last, the map runs at the
//! clip's tempo. The song then maps each beat of the clip to a sample of the
//! output through its tempo map. Audio before beat 0 of the clip is not
//! played.
//!
//! ## The stretcher
//!
//! The stretcher is WSOLA (Verhelst & Roelands 1993), driven by the time map
//! instead of one factor, so the rate can change from grain to grain. One
//! search on the sum of the channels places the grains of every channel, so
//! a stereo image stays where it was.
//!
//! WSOLA repeats or skips whole grains. A grain that holds a drum hit is
//! heard twice, or the hit is cut, which smears it. In **hits** mode the map
//! runs at the original speed for a frame before and after each hit, and the
//! search is off there. Every grain over the hit then reads the input at the
//! same offset, and their windows add up to the input itself, so the attack
//! is copied sample for sample. The audio between two hits takes up the
//! whole change of length. This is the default for material with clear hits.
//! **Smooth** mode stretches everywhere and suits a pad or a voice.

use serde::{Deserialize, Serialize};

use crate::audio::beats;
use crate::audio::sample::SampleData;

/// A place in the audio pinned to a beat of the clip.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct WarpMarker {
    /// Seconds from the start of the audio given to `warp`.
    pub seconds: f64,
    /// The beat of the clip, counted from 0 at its start.
    pub beat: f64,
}

/// How the stretcher treats the audio.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StretchMode {
    /// Keep each hit's attack as recorded and stretch the audio between hits.
    Hits,
    /// Stretch everywhere alike.
    Smooth,
}

impl StretchMode {
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "hits" => Some(Self::Hits),
            "smooth" => Some(Self::Smooth),
            _ => None,
        }
    }
}

/// The tempo of a clip that follows the song's tempo, and its warp markers.
#[derive(Debug, Clone, PartialEq)]
pub struct FollowTempo {
    /// The tempo the audio was played at.
    pub bpm: f64,
    /// In time order. Both the seconds and the beats rise.
    pub markers: Vec<WarpMarker>,
    /// `None` chooses from the audio: hits mode when it has clear hits.
    pub mode: Option<StretchMode>,
}

const MIN_BPM: f64 = 20.0;
const MAX_BPM: f64 = 999.0;

impl FollowTempo {
    /// A checked time map. The markers are sorted by their seconds.
    pub fn new(bpm: f64, mut markers: Vec<WarpMarker>, mode: Option<StretchMode>) -> Result<Self, String> {
        if !bpm.is_finite() || !(MIN_BPM..=MAX_BPM).contains(&bpm) {
            return Err(format!("The tempo of a clip is from {MIN_BPM} to {MAX_BPM} BPM, such as tempo: 128."));
        }
        if markers.iter().any(|m| !m.seconds.is_finite() || !m.beat.is_finite() || m.seconds < 0.0) {
            return Err("A warp marker has a place in seconds from 0 up and a beat, such as { at: 0.48, beat: 1 }.".into());
        }
        markers.sort_by(|a, b| a.seconds.partial_cmp(&b.seconds).unwrap());
        for pair in markers.windows(2) {
            if pair[1].seconds - pair[0].seconds < 1e-4 || pair[1].beat - pair[0].beat < 1e-4 {
                return Err(format!(
                    "Warp markers must rise in both seconds and beats. The marker at {} s on beat {} comes after the one at {} s on beat {}.",
                    pair[1].seconds, pair[1].beat, pair[0].seconds, pair[0].beat
                ));
            }
        }
        Ok(Self { bpm, markers, mode })
    }

    fn beats_per_second(&self) -> f64 {
        self.bpm / 60.0
    }

    /// The beat of the clip at `seconds` into the audio.
    pub fn beat_at(&self, seconds: f64) -> f64 {
        let rate = self.beats_per_second();
        let (Some(first), Some(last)) = (self.markers.first(), self.markers.last()) else {
            return seconds * rate;
        };
        if seconds <= first.seconds {
            return first.beat + (seconds - first.seconds) * rate;
        }
        if seconds >= last.seconds {
            return last.beat + (seconds - last.seconds) * rate;
        }
        let i = self.markers.partition_point(|m| m.seconds <= seconds);
        let (a, b) = (self.markers[i - 1], self.markers[i]);
        a.beat + (seconds - a.seconds) / (b.seconds - a.seconds) * (b.beat - a.beat)
    }

    /// The second of the audio that plays on `beat` of the clip.
    pub fn seconds_at(&self, beat: f64) -> f64 {
        let rate = self.beats_per_second();
        let (Some(first), Some(last)) = (self.markers.first(), self.markers.last()) else {
            return beat / rate;
        };
        if beat <= first.beat {
            return first.seconds + (beat - first.beat) / rate;
        }
        if beat >= last.beat {
            return last.seconds + (beat - last.beat) / rate;
        }
        let i = self.markers.partition_point(|m| m.beat <= beat);
        let (a, b) = (self.markers[i - 1], self.markers[i]);
        a.seconds + (beat - a.beat) / (b.beat - a.beat) * (b.seconds - a.seconds)
    }

    /// The audio stretched so that each beat of the clip plays at the
    /// output sample `place(beat)`. `place(0)` is 0, the clip's start.
    pub fn render(&self, sample: &SampleData, place: &dyn Fn(f64) -> f64) -> SampleData {
        let rate = sample.sample_rate.max(1) as f64;
        let frames = sample.length_samples;
        if frames == 0 {
            return sample.clone();
        }
        // The map from input frames to output frames, every 256 frames and at
        // every marker.
        let mut points: Vec<f64> = (0..=frames / 256).map(|k| (k * 256) as f64).collect();
        points.push(frames as f64);
        points.extend(self.markers.iter().map(|m| m.seconds * rate).filter(|&p| p > 0.0 && p < frames as f64));
        points.sort_by(|a, b| a.partial_cmp(b).unwrap());
        points.dedup_by(|a, b| (*a - *b).abs() < 0.5);
        let map: Vec<(f64, f64)> = points.into_iter().map(|p| (p, place(self.beat_at(p / rate)))).collect();
        let mode = self.mode.unwrap_or_else(|| choose_mode(sample));
        let hits = match mode {
            StretchMode::Hits => clear_hits(sample),
            StretchMode::Smooth => Vec::new(),
        };
        stretch_to_map(sample, &map, &hits, mode)
    }
}

/// Hits mode for audio with clear hits, smooth mode for the rest.
pub fn choose_mode(sample: &SampleData) -> StretchMode {
    if clear_hits(sample).len() >= 4 {
        StretchMode::Hits
    } else {
        StretchMode::Smooth
    }
}

/// The input frames where clear hits start.
fn clear_hits(sample: &SampleData) -> Vec<f64> {
    let rate = sample.sample_rate.max(1) as f64;
    beats::detect_hits(&beats::mono(sample), rate)
        .into_iter()
        .filter(|h| h.rise_seconds <= beats::CLEAR_RISE && h.strength >= 0.1)
        .map(|h| h.seconds * rate)
        .collect()
}

/// A piecewise-linear map, as points `(x, y)` with rising `x` and `y`.
struct Piecewise(Vec<(f64, f64)>);

impl Piecewise {
    fn at(&self, x: f64) -> f64 {
        let p = &self.0;
        match p.len() {
            0 => x,
            1 => p[0].1 + (x - p[0].0),
            _ => {
                let i = p.partition_point(|q| q.0 <= x).clamp(1, p.len() - 1);
                let (a, b) = (p[i - 1], p[i]);
                let dx = b.0 - a.0;
                if dx.abs() < 1e-12 {
                    a.1
                } else {
                    a.1 + (x - a.0) / dx * (b.1 - a.1)
                }
            }
        }
    }

    fn inverse(&self) -> Piecewise {
        Piecewise(self.0.iter().map(|&(x, y)| (y, x)).collect())
    }
}

/// `sample` stretched along `map`, points of (input frame, output frame).
/// In hits mode, the frames in `hits` keep their attack.
pub fn stretch_to_map(sample: &SampleData, map: &[(f64, f64)], hits: &[f64], mode: StretchMode) -> SampleData {
    let channels = sample.channels.max(1) as usize;
    let frames = sample.length_samples;
    let frame = match mode {
        StretchMode::Hits => 512,
        StretchMode::Smooth => 1024,
    };
    let mut map: Vec<(f64, f64)> = map.iter().copied().filter(|p| p.0.is_finite() && p.1.is_finite()).collect();
    map.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
    if map.len() < 2 || frames < frame * 2 {
        return sample.clone();
    }
    let forward = Piecewise(map);
    let (map, zones) = if hits.is_empty() { (forward, Vec::new()) } else { protect_hits(&forward, hits, frame as f64, frames as f64) };
    let out_len = map.at(frames as f64).max(0.0).round() as usize;
    if out_len == 0 {
        return SampleData { buffer: Vec::new(), channels: sample.channels, sample_rate: sample.sample_rate, length_samples: 0 };
    }
    let inverse = map.inverse();

    let planar: Vec<Vec<f32>> = (0..channels).map(|c| sample.buffer.iter().skip(c).step_by(channels).copied().collect()).collect();
    let guide: Vec<f32> = (0..frames).map(|i| planar.iter().map(|p| p[i]).sum::<f32>()).collect();

    let hs = frame / 2;
    let tolerance = (frame / 4) as i64;
    let window: Vec<f32> = (0..frame).map(|i| (0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / frame as f64).cos()) as f32).collect();
    let mut out = vec![vec![0.0f32; out_len + frame]; channels];
    let mut norm = vec![0.0f32; out_len + frame];
    let in_zone = |start: f64| zones.iter().any(|&(a, b)| start + frame as f64 > a && start < b);

    // The first grain is centred on output frame 0, so the clip starts at
    // full level.
    let mut out_pos: i64 = -(hs as i64);
    let mut previous: Option<i64> = None;
    while out_pos < out_len as i64 {
        let ideal = (inverse.at(out_pos as f64 + hs as f64) - hs as f64).round() as i64;
        let grain = match previous {
            Some(prev) if !in_zone(ideal as f64) => best_match(&guide, ideal, prev + hs as i64, tolerance, hs),
            _ => ideal,
        };
        for (c, plane) in planar.iter().enumerate() {
            for (i, &w) in window.iter().enumerate() {
                let (o, x) = (out_pos + i as i64, grain + i as i64);
                if o >= 0 && x >= 0 && (x as usize) < frames {
                    out[c][o as usize] += plane[x as usize] * w;
                }
            }
        }
        for (i, &w) in window.iter().enumerate() {
            let o = out_pos + i as i64;
            if o >= 0 {
                norm[o as usize] += w;
            }
        }
        previous = Some(grain);
        out_pos += hs as i64;
    }

    let mut buffer = vec![0.0f32; out_len * channels];
    for (c, plane) in out.iter().enumerate() {
        for i in 0..out_len {
            let n = norm[i];
            buffer[i * channels + c] = if n > 1e-3 { plane[i] / n } else { plane[i] };
        }
    }
    SampleData { buffer, channels: sample.channels, sample_rate: sample.sample_rate, length_samples: out_len }
}

/// The map changed so that it runs at the original speed for `frame` input
/// frames before and after each hit, with each hit where the map put it.
/// Returns the map and the input spans where the search is off.
fn protect_hits(map: &Piecewise, hits: &[f64], frame: f64, frames: f64) -> (Piecewise, Vec<(f64, f64)>) {
    let mut hits: Vec<f64> = hits.iter().copied().filter(|&h| h >= 0.0 && h < frames).collect();
    hits.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let outs: Vec<f64> = hits.iter().map(|&h| map.at(h)).collect();
    // How far each zone reaches, shrunk where hits are close, so that zones
    // never meet and the audio between them can take up the change.
    let reach: Vec<(f64, f64)> = (0..hits.len())
        .map(|i| {
            let gap = |j: usize| (hits[j + 1] - hits[j]).min(outs[j + 1] - outs[j]).max(0.0);
            let before = if i == 0 { frame.min(hits[0]).min(outs[0].max(0.0)) } else { frame.min(0.4 * gap(i - 1)) };
            let after = if i + 1 == hits.len() { frame.min(frames - hits[i]) } else { frame.min(0.4 * gap(i)) };
            (before.max(0.0), after.max(0.0))
        })
        .collect();
    let mut points: Vec<(f64, f64)> = Vec::new();
    let mut zones = Vec::new();
    let mut next_map_point = 0;
    for (i, (&h, &o)) in hits.iter().zip(&outs).enumerate() {
        let (before, after) = reach[i];
        // The points of the map between the previous zone and this one.
        while next_map_point < map.0.len() && map.0[next_map_point].0 < h - before {
            let p = map.0[next_map_point];
            let after_previous = points.last().is_none_or(|q: &(f64, f64)| p.0 > q.0 && p.1 > q.1);
            if after_previous && p.1 < o - before {
                points.push(p);
            }
            next_map_point += 1;
        }
        points.push((h - before, o - before));
        points.push((h + after, o + after));
        zones.push((h - before, h + after));
        while next_map_point < map.0.len() && map.0[next_map_point].0 <= h + after {
            next_map_point += 1;
        }
    }
    for &p in &map.0[next_map_point..] {
        if points.last().is_none_or(|q| p.0 > q.0 && p.1 > q.1) {
            points.push(p);
        }
    }
    (Piecewise(points), zones)
}

/// The input frame within `± tolerance` of `ideal` whose grain best
/// continues `continuation`: the largest normalised correlation over the
/// first `len` frames, read every second frame. Every candidate is tried. A
/// coarser search skips the peak of a tone's correlation often enough to be
/// heard as roughness.
fn best_match(x: &[f32], ideal: i64, continuation: i64, tolerance: i64, len: usize) -> i64 {
    let n = x.len() as i64;
    let lo = ideal - tolerance;
    let hi = ideal + tolerance;
    // Every frame the search reads, with silence outside `x`, copied once.
    let span_start = lo.min(continuation);
    let span_end = (hi + len as i64).max(continuation + len as i64);
    let span: Vec<f32> = (span_start..span_end).map(|i| if i < 0 || i >= n { 0.0 } else { x[i as usize] }).collect();
    let target = &span[(continuation - span_start) as usize..][..len];
    let target_energy: f32 = target.iter().step_by(2).map(|v| v * v).sum();
    let mut best = (ideal, f32::NEG_INFINITY);
    for cand in lo..=hi {
        let grain = &span[(cand - span_start) as usize..][..len];
        let (mut dot, mut energy) = (0.0f32, 0.0f32);
        for i in (0..len).step_by(2) {
            dot += grain[i] * target[i];
            energy += grain[i] * grain[i];
        }
        let d = (energy * target_energy).sqrt();
        let score = if d < 1e-12 { 0.0 } else { dot / d };
        if score > best.1 {
            best = (cand, score);
        }
    }
    best.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::beats::loops::*;

    fn mono(x: Vec<f32>) -> SampleData {
        SampleData { length_samples: x.len(), buffer: x, channels: 1, sample_rate: RATE }
    }

    /// Stretch by one factor in `mode`.
    fn stretch(sample: &SampleData, factor: f64, mode: StretchMode) -> SampleData {
        let follow = FollowTempo::new(120.0, Vec::new(), Some(mode)).unwrap();
        let samples_per_beat = RATE as f64 * 0.5 * factor;
        follow.render(sample, &|beat| beat * samples_per_beat)
    }

    /// The steepest rise of the level within 5 ms of `at` seconds, per
    /// millisecond. The level is the RMS over the last millisecond.
    fn attack_slope(x: &[f32], at: f64) -> f32 {
        let ms = RATE as usize / 1000;
        let start = ((at * RATE as f64) as usize).saturating_sub(ms);
        let level = |i: usize| {
            let a = i.saturating_sub(ms).min(x.len());
            let b = i.min(x.len());
            if b <= a { 0.0 } else { (x[a..b].iter().map(|v| v * v).sum::<f32>() / (b - a) as f32).sqrt() }
        };
        (0..6 * ms).map(|i| level(start + i + ms) - level(start + i)).fold(0.0, f32::max)
    }

    struct Quality {
        worst_onset_ms: f64,
        missing: usize,
        extra: usize,
        worst_slope_ratio: f32,
    }

    fn measure(original: &[f32], hits: &[f64], factor: f64, stretched: &SampleData) -> Quality {
        let found = beats::detect_hits(&stretched.buffer, RATE as f64);
        let expected: Vec<f64> = hits.iter().map(|h| h * factor).filter(|&t| t < stretched.length_samples as f64 / RATE as f64 - 0.01).collect();
        let nearest = |e: f64| found.iter().map(|h| (h.seconds - e).abs()).fold(f64::INFINITY, f64::min);
        let worst_onset_ms = expected.iter().map(|&e| nearest(e)).fold(0.0, f64::max) * 1000.0;
        let missing = expected.iter().filter(|&&e| nearest(e) > 0.005).count();
        let extra = found.iter().filter(|h| expected.iter().all(|e| (h.seconds - e).abs() > 0.01)).count();
        let worst_slope_ratio = hits
            .iter()
            .zip(&expected)
            .map(|(&h, &e)| attack_slope(&stretched.buffer, e) / attack_slope(original, h))
            .fold(f32::INFINITY, f32::min);
        Quality { worst_onset_ms, missing, extra, worst_slope_ratio }
    }

    #[test]
    fn a_drum_loop_keeps_sharp_hits_at_0_8_0_94_and_1_25() {
        let (loop_audio, hits) = render(128.0, 8.0, 0.0, &breakbeat(2, 0.58));
        let sample = mono(loop_audio.clone());
        assert_eq!(choose_mode(&sample), StretchMode::Hits);
        for factor in [0.8, 0.94, 1.25] {
            for mode in [StretchMode::Smooth, StretchMode::Hits] {
                let q = measure(&loop_audio, &hits, factor, &stretch(&sample, factor, mode));
                eprintln!(
                    "{mode:?} ×{factor}: worst hit {:.2} ms off, {} missing, {} extra, weakest attack {:.0} % of the original",
                    q.worst_onset_ms, q.missing, q.extra, q.worst_slope_ratio * 100.0
                );
                if mode == StretchMode::Hits {
                    assert!(q.worst_onset_ms <= 1.0, "×{factor}: a hit is {:.2} ms off", q.worst_onset_ms);
                    assert_eq!((q.missing, q.extra), (0, 0), "×{factor}: hits lost or doubled");
                    assert!(q.worst_slope_ratio >= 0.9, "×{factor}: an attack is {:.0} % as steep", q.worst_slope_ratio * 100.0);
                }
            }
        }
    }

    /// The share of the energy of `x` that lies more than 6 Hz away from
    /// every harmonic of `f0`, in dB.
    fn energy_off_harmonics_db(x: &[f32], f0: f64) -> f64 {
        use rustfft::{num_complex::Complex, FftPlanner};
        let n = 1 << 15;
        let start = (x.len() - n) / 2;
        let mut buf: Vec<Complex<f32>> = (0..n)
            .map(|i| {
                let w = 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / n as f32).cos();
                Complex::new(x[start + i] * w, 0.0)
            })
            .collect();
        FftPlanner::new().plan_fft_forward(n).process(&mut buf);
        let bin_hz = RATE as f64 / n as f64;
        let (mut on, mut off) = (0.0f64, 0.0f64);
        for (k, c) in buf.iter().take(n / 2).enumerate().skip(1) {
            let hz = k as f64 * bin_hz;
            let harmonic = (hz / f0).round().max(1.0) * f0;
            let e = c.norm_sqr() as f64;
            if (hz - harmonic).abs() <= 6.0 {
                on += e;
            } else {
                off += e;
            }
        }
        10.0 * (off / (on + off)).log10()
    }

    #[test]
    fn a_sustained_tone_stays_clean_at_0_8_0_94_and_1_25() {
        let f0 = 220.0;
        let tone: Vec<f32> = (0..RATE as usize * 3)
            .map(|i| {
                let t = i as f64 / RATE as f64;
                (0.5 * (std::f64::consts::TAU * f0 * t).sin() + 0.25 * (std::f64::consts::TAU * 2.0 * f0 * t).sin() + 0.12 * (std::f64::consts::TAU * 3.0 * f0 * t).sin()) as f32
            })
            .collect();
        let sample = mono(tone.clone());
        assert_eq!(choose_mode(&sample), StretchMode::Smooth);
        let before = energy_off_harmonics_db(&tone, f0);
        for factor in [0.8, 0.94, 1.25] {
            let out = stretch(&sample, factor, StretchMode::Smooth);
            let after = energy_off_harmonics_db(&out.buffer, f0);
            let plain = energy_off_harmonics_db(&crate::audio::warp::time_stretch(&sample, factor).buffer, f0);
            eprintln!("tone ×{factor}: energy off the harmonics {after:.1} dB (original {before:.1} dB, the stretch() of the language {plain:.1} dB)");
            assert!(after <= -40.0, "×{factor}: {after:.1} dB of the energy is off the harmonics");
            let expected = (tone.len() as f64 * factor).round() as usize;
            assert!(out.length_samples.abs_diff(expected) <= 1, "length {} for {expected}", out.length_samples);
        }
    }

    #[test]
    fn markers_pull_a_late_hit_onto_the_beat() {
        // A kick on every beat at 120 BPM, with the third 30 ms late.
        let mut hits: Vec<(f64, Drum)> = (0..8).map(|b| (b as f64, Drum::Kick)).collect();
        hits[2].0 += 0.06;
        let (audio, times) = render(120.0, 8.0, 0.0, &hits);
        let sample = mono(audio);
        let markers = vec![
            WarpMarker { seconds: times[1], beat: 1.0 },
            WarpMarker { seconds: times[2], beat: 2.0 },
            WarpMarker { seconds: times[3], beat: 3.0 },
        ];
        let follow = FollowTempo::new(120.0, markers, None).unwrap();
        let out = follow.render(&sample, &|beat| beat * RATE as f64 * 0.5);
        let found = beats::detect_hits(&out.buffer, RATE as f64);
        for beat in 0..8 {
            let expected = beat as f64 * 0.5;
            let nearest = found.iter().map(|h| (h.seconds - expected).abs()).fold(f64::INFINITY, f64::min);
            assert!(nearest <= 0.001, "the kick of beat {beat} is {:.2} ms from it", nearest * 1000.0);
        }
    }

    #[test]
    fn markers_must_rise() {
        let markers = vec![WarpMarker { seconds: 1.0, beat: 2.0 }, WarpMarker { seconds: 1.5, beat: 1.0 }];
        assert!(FollowTempo::new(120.0, markers, None).is_err());
    }

    #[test]
    fn a_map_runs_at_the_clip_tempo_outside_the_markers() {
        let follow = FollowTempo::new(120.0, vec![WarpMarker { seconds: 0.08, beat: 0.0 }], None).unwrap();
        assert!((follow.beat_at(0.08) - 0.0).abs() < 1e-12);
        assert!((follow.beat_at(1.08) - 2.0).abs() < 1e-12);
        assert!((follow.seconds_at(2.0) - 1.08).abs() < 1e-12);
    }
}

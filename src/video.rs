//! Audiovisual bridge for driving vector/video renderers (like Strøk) directly
//! from Lovelace `.lace` scores or `.wav` tracks.
//!
//! Renders a `.lace` song once in-process and returns:
//! - Stereo interleaved `f32` PCM ready to mux into ffmpeg
//! - Exact musical structure (tempo map, time signature, named sections)
//! - Per-video-frame audio-reactive signals (`bpm`, `beat`, `bar`, `beat_phase`,
//!   `rms`, `peak`, `bass`, `mid`, `high`, `onset`, and isolated per-track `stems`)

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use rustfft::{num_complex::Complex, FftPlanner};
use serde::{Deserialize, Serialize};

use crate::audio::beat_map::BeatMap;
use crate::{
    audition::{self, Audition},
    audio::AudioEngine,
    render_chunk_observed, source_to_chunk, RenderConfig, RenderError, DEFAULT_RNG_SEED,
};

pub use crate::audition::ScoreSection as VideoSection;

/// Musical & audio-reactive signals evaluated for one video frame.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VideoFrameSignals {
    pub time_s: f64,
    pub bpm: f64,
    pub beat: f64,
    pub bar: f64,
    /// Sawtooth phase `0.0..1.0` inside the current beat.
    pub beat_phase: f64,
    /// Normalized overall loudness `0.0..1.0`.
    pub rms: f64,
    /// Normalized peak amplitude `0.0..1.0`.
    pub peak: f64,
    /// Low-frequency band energy (20–250 Hz), normalized `0.0..1.0`.
    pub bass: f64,
    /// Mid-frequency band energy (250–2500 Hz), normalized `0.0..1.0`.
    pub mid: f64,
    /// High-frequency band energy (2500–14000 Hz), normalized `0.0..1.0`.
    pub high: f64,
    /// Positive spectral-flux onset punch, normalized `0.0..1.0`.
    pub onset: f64,
    /// Per-named-track post-FX envelopes, each normalized `0.0..1.0`.
    pub stems: BTreeMap<String, f64>,
}

/// Complete rendered audio + symbolic timeline + per-frame reactive signals.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VideoAudioBundle {
    pub sample_rate: u32,
    pub channels: usize,
    /// Stereo interleaved `f32` samples (`L, R, L, R, ...`).
    #[serde(skip)]
    pub samples: Vec<f32>,
    pub duration_s: f64,
    pub base_bpm: f64,
    pub beats_per_bar: f64,
    /// (beat, BPM) pairs, including the opening tempo. Older bundles only
    /// contain the base BPM.
    #[serde(default)]
    pub tempo_changes: Vec<(f64, f64)>,
    pub sections: Vec<VideoSection>,
    pub fps: f64,
    pub frames: Vec<VideoFrameSignals>,
}

impl VideoAudioBundle {
    /// Rebuild the score clock independently of the video frame rate.
    pub fn beat_map(&self) -> BeatMap {
        BeatMap::new(self.sample_rate as f64, self.base_bpm, &self.tempo_changes)
    }

    /// Sample signals at an arbitrary timestamp `t` (linearly interpolated
    /// between adjacent video frames so `--at 2.345s` stays silky smooth).
    pub fn sample_at(&self, t: f64) -> Option<VideoFrameSignals> {
        if self.frames.is_empty() {
            return None;
        }
        let pos = (t.max(0.0) * self.fps).clamp(0.0, (self.frames.len() - 1) as f64);
        let idx = (pos.floor() as usize).min(self.frames.len() - 1);
        let next = (idx + 1).min(self.frames.len() - 1);
        let frac = pos - idx as f64;
        if idx == next || frac <= 1e-9 {
            return Some(self.frames[idx].clone());
        }
        let a = &self.frames[idx];
        let b = &self.frames[next];
        let lerp = |x: f64, y: f64| x + (y - x) * frac;
        // A tempo step can fall between frames. Interpolate envelopes there,
        // but take the musical position from the score to keep the cut exact.
        let (bpm, beat) = if a.bpm == b.bpm {
            (a.bpm, lerp(a.beat, b.beat))
        } else {
            self.beat_map().at_seconds(t)
        };
        let mut stems = BTreeMap::new();
        for (k, &va) in &a.stems {
            let vb = b.stems.get(k).copied().unwrap_or(va);
            stems.insert(k.clone(), lerp(va, vb));
        }
        Some(VideoFrameSignals {
            time_s: t.max(0.0),
            bpm,
            beat,
            bar: beat / self.beats_per_bar,
            beat_phase: beat.rem_euclid(1.0),
            rms: lerp(a.rms, b.rms),
            peak: lerp(a.peak, b.peak),
            bass: lerp(a.bass, b.bass),
            mid: lerp(a.mid, b.mid),
            high: lerp(a.high, b.high),
            onset: lerp(a.onset, b.onset),
            stems,
        })
    }
}

/// Compile and render a `.lace` file on disk for video synchronization.
pub fn render_file_for_video(
    path: &Path,
    fps: f64,
    duration_override: Option<f64>,
) -> Result<VideoAudioBundle, RenderError> {
    let source = std::fs::read_to_string(path)?;
    let base_path = path.parent().map(Path::to_path_buf);
    render_source_for_video(&source, base_path, fps, duration_override)
}

/// Compile and render Lovelace source for video synchronization.
pub fn render_source_for_video(
    source: &str,
    base_path: Option<PathBuf>,
    fps: f64,
    duration_override: Option<f64>,
) -> Result<VideoAudioBundle, RenderError> {
    let fps = if fps.is_finite() && fps > 0.0 { fps } else { 30.0 };
    let sample_rate = 44_100.0_f64;
    let channels = 2usize;
    let config = RenderConfig {
        sample_rate,
        duration_seconds: duration_override.unwrap_or(0.1).max(0.1),
        channels,
        rng_seed: Some(DEFAULT_RNG_SEED),
    };
    let chunk = source_to_chunk(source, base_path.clone())?;

    let mut samples: Vec<f32> = Vec::new();
    let mut base_bpm = 120.0_f64;
    let mut beats_per_bar = 4.0_f64;
    let mut map = BeatMap::new(sample_rate, base_bpm, &[]);
    let mut sections: Vec<VideoSection> = Vec::new();
    let mut captured_meta = false;

    // Per-block (256 frames = 5.8ms) stem RMS history keyed by track/group/bus name.
    // Indexed into dense Vecs to avoid per-block BTreeMap + String::clone allocations.
    let mut block_times_s: Vec<f64> = Vec::new();
    let mut stem_names: Vec<String> = Vec::new();
    let mut stem_index: HashMap<String, usize> = HashMap::new();
    let mut stem_series: Vec<Vec<f32>> = Vec::new();
    let mut scratch_val: Vec<f32> = Vec::new();
    let mut scratch_seen: Vec<u32> = Vec::new();
    let mut scratch_grp_pow: Vec<f32> = Vec::new();
    let mut scratch_grp_seen: Vec<u32> = Vec::new();
    let mut block_idx = 0usize;

    let include_tail = duration_override.is_none();
    let mut on_block = |block: &[f32]| -> bool {
        samples.extend_from_slice(block);
        true
    };
    let mut observe = |engine: &AudioEngine| {
        if !captured_meta {
            captured_meta = true;
            map = audition::score_map(engine);
            base_bpm = map.at_seconds(0.0).0;
            beats_per_bar = audition::beats_per_bar(engine);
            sections = audition::score_sections(engine, &map);
        }
        let block_t = engine.time_samples as f64 / sample_rate;
        block_times_s.push(block_t);
        let gen = (block_idx + 1) as u32;

        let get_id = |name: &str,
                          stem_names: &mut Vec<String>,
                          stem_index: &mut HashMap<String, usize>,
                          stem_series: &mut Vec<Vec<f32>>,
                          scratch_val: &mut Vec<f32>,
                          scratch_seen: &mut Vec<u32>,
                          scratch_grp_pow: &mut Vec<f32>,
                          scratch_grp_seen: &mut Vec<u32>|
         -> usize {
            if let Some(&id) = stem_index.get(name) {
                return id;
            }
            let id = stem_names.len();
            let owned = name.to_owned();
            stem_names.push(owned.clone());
            stem_index.insert(owned, id);
            stem_series.push(vec![0.0; block_idx]);
            scratch_val.push(0.0);
            scratch_seen.push(0);
            scratch_grp_pow.push(0.0);
            scratch_grp_seen.push(0);
            id
        };

        for track in &engine.tracks {
            let rms = track.last_block_rms;
            if let Some(ref name) = track.name {
                let id = get_id(
                    name,
                    &mut stem_names,
                    &mut stem_index,
                    &mut stem_series,
                    &mut scratch_val,
                    &mut scratch_seen,
                    &mut scratch_grp_pow,
                    &mut scratch_grp_seen,
                );
                if scratch_seen[id] != gen {
                    scratch_seen[id] = gen;
                    scratch_val[id] = rms;
                } else {
                    let prev = scratch_val[id];
                    scratch_val[id] = (prev * prev + rms * rms).sqrt();
                }
            }
            if let Some(ref group) = track.group {
                let id = get_id(
                    group,
                    &mut stem_names,
                    &mut stem_index,
                    &mut stem_series,
                    &mut scratch_val,
                    &mut scratch_seen,
                    &mut scratch_grp_pow,
                    &mut scratch_grp_seen,
                );
                if scratch_grp_seen[id] != gen {
                    scratch_grp_seen[id] = gen;
                    scratch_grp_pow[id] = rms * rms;
                } else {
                    scratch_grp_pow[id] += rms * rms;
                }
            }
        }
        for id in 0..stem_names.len() {
            if scratch_grp_seen[id] == gen {
                let rms = scratch_grp_pow[id].sqrt();
                if scratch_seen[id] == gen {
                    scratch_val[id] = scratch_val[id].max(rms);
                } else {
                    scratch_seen[id] = gen;
                    scratch_val[id] = rms;
                }
            }
        }
        for (bus_name, &rms) in &engine.last_bus_rms {
            let id = get_id(
                bus_name,
                &mut stem_names,
                &mut stem_index,
                &mut stem_series,
                &mut scratch_val,
                &mut scratch_seen,
                &mut scratch_grp_pow,
                &mut scratch_grp_seen,
            );
            scratch_seen[id] = gen;
            scratch_val[id] = rms;
        }
        for (id, series) in stem_series.iter_mut().enumerate() {
            let val = if scratch_seen[id] == gen {
                scratch_val[id]
            } else {
                0.0
            };
            series.push(val);
        }
        block_idx += 1;
    };

    render_chunk_observed(
        &chunk,
        &config,
        base_path,
        include_tail,
        &Audition::default(),
        &mut on_block,
        &mut observe,
    )?;

    let stem_blocks: BTreeMap<String, Vec<f32>> = stem_names
        .into_iter()
        .zip(stem_series)
        .collect();

    // Gently normalize output if peaks exceed 0.98 so exported video never clips.
    let max_abs = samples.iter().fold(0.0_f32, |acc, &x| acc.max(x.abs()));
    if max_abs > 0.98 {
        let gain = 0.95 / max_abs;
        for s in &mut samples {
            *s *= gain;
        }
    }

    let total_audio_frames = samples.len() / channels;
    let duration_s = total_audio_frames as f64 / sample_rate;
    let frames = analyze_frames(
        &samples,
        channels,
        sample_rate as u32,
        duration_s,
        fps,
        &map,
        beats_per_bar,
        &block_times_s,
        &stem_blocks,
    );

    Ok(VideoAudioBundle {
        sample_rate: sample_rate as u32,
        channels,
        samples,
        duration_s,
        base_bpm,
        beats_per_bar,
        tempo_changes: map.starts().map(|(beat, _, bpm)| (beat, bpm)).collect(),
        sections,
        fps,
        frames,
    })
}

/// Analyze an existing `.wav` file on disk into per-frame audio-reactive signals.
pub fn analyze_wav_for_video(
    path: &Path,
    fps: f64,
    bpm_hint: Option<f64>,
) -> Result<VideoAudioBundle, RenderError> {
    let fps = if fps.is_finite() && fps > 0.0 { fps } else { 30.0 };
    let data = crate::audio::sample::SampleData::load_wav(path)
        .map_err(|e| RenderError::Io(std::io::Error::other(e)))?;
    let channels = (data.channels.max(1)) as usize;
    let sample_rate = data.sample_rate.max(1);
    let total_frames = data.buffer.len() / channels;
    let duration_s = total_frames as f64 / sample_rate as f64;
    let base_bpm = bpm_hint.filter(|b| *b > 0.0 && b.is_finite()).unwrap_or(120.0);
    let frames = analyze_frames(
        &data.buffer,
        channels,
        sample_rate,
        duration_s,
        fps,
        &BeatMap::new(sample_rate as f64, base_bpm, &[]),
        4.0,
        &[],
        &BTreeMap::new(),
    );

    Ok(VideoAudioBundle {
        sample_rate,
        channels,
        samples: data.buffer,
        duration_s,
        base_bpm,
        beats_per_bar: 4.0,
        tempo_changes: Vec::new(),
        sections: Vec::new(),
        fps,
        frames,
    })
}

/// Frames of sound between two readings of a level.
const LEVEL_FRAMES: usize = 256;

/// How loud interleaved sound is, block by block. This is what a stem looks
/// like to [`analyze_mix`].
pub fn levels(samples: &[f32], channels: usize) -> Vec<f32> {
    samples
        .chunks(LEVEL_FRAMES * channels.max(1))
        .map(|block| (block.iter().map(|x| x * x).sum::<f32>() / block.len() as f32).sqrt())
        .collect()
}

/// A song that another mixer has rendered.
pub struct Mix<'a> {
    /// Interleaved samples.
    pub samples: &'a [f32],
    pub channels: usize,
    pub sample_rate: u32,
    pub map: &'a BeatMap,
    pub beats_per_bar: f64,
    pub sections: Vec<VideoSection>,
    /// The [`levels`] of every stem, by name.
    pub stems: BTreeMap<String, Vec<f32>>,
}

/// Read the same signals from a finished mix as [`render_source_for_video`]
/// reads from a score. The bundle does not keep the samples.
pub fn analyze_mix(mix: Mix<'_>, fps: f64) -> VideoAudioBundle {
    let fps = if fps.is_finite() && fps > 0.0 { fps } else { 30.0 };
    let rate = f64::from(mix.sample_rate.max(1));
    let channels = mix.channels.max(1);
    let duration_s = (mix.samples.len() / channels) as f64 / rate;
    let blocks = mix.stems.values().map(Vec::len).max().unwrap_or(0);
    // A level is known when its block has ended.
    let times: Vec<f64> = (1..=blocks).map(|i| (i * LEVEL_FRAMES) as f64 / rate).collect();
    let frames = analyze_frames(
        mix.samples,
        channels,
        mix.sample_rate.max(1),
        duration_s,
        fps,
        mix.map,
        mix.beats_per_bar,
        &times,
        &mix.stems,
    );
    VideoAudioBundle {
        sample_rate: mix.sample_rate,
        channels,
        samples: Vec::new(),
        duration_s,
        base_bpm: mix.map.at_seconds(0.0).0,
        beats_per_bar: mix.beats_per_bar,
        tempo_changes: mix.map.starts().map(|(beat, _, bpm)| (beat, bpm)).collect(),
        sections: mix.sections,
        fps,
        frames,
    }
}

/// Compute per-video-frame spectral bands, onset flux, beat/bar clock, and
/// per-stem normalized envelopes.
#[allow(clippy::too_many_arguments)]
fn analyze_frames(
    samples: &[f32],
    channels: usize,
    sample_rate: u32,
    duration_s: f64,
    fps: f64,
    map: &BeatMap,
    beats_per_bar: f64,
    block_times_s: &[f64],
    stem_blocks: &BTreeMap<String, Vec<f32>>,
) -> Vec<VideoFrameSignals> {
    let total_audio_frames = samples.len() / channels.max(1);
    let n_video_frames = ((duration_s * fps).ceil() as usize).max(1);
    let sr = sample_rate as f64;

    // Mono downmix for FFT analysis (fast stereo path).
    let mut mono = Vec::with_capacity(total_audio_frames);
    if channels == 2 {
        for pair in samples.chunks_exact(2) {
            mono.push((pair[0] + pair[1]) * 0.5);
        }
    } else if channels <= 1 {
        mono.extend_from_slice(&samples[..total_audio_frames]);
    } else {
        let inv_c = 1.0 / channels as f32;
        for frame in samples.chunks_exact(channels) {
            mono.push(frame.iter().sum::<f32>() * inv_c);
        }
    }

    const FFT_N: usize = 1024;
    let mut planner = FftPlanner::<f32>::new();
    let fft = planner.plan_fft_forward(FFT_N);
    let hann: Vec<f32> = (0..FFT_N)
        .map(|i| 0.5 * (1.0 - (2.0 * std::f32::consts::PI * i as f32 / FFT_N as f32).cos()))
        .collect();

    let bin_hz = sr / FFT_N as f64;
    let bass_lo = (20.0 / bin_hz).floor() as usize;
    let bass_hi = ((250.0 / bin_hz).ceil() as usize).min(FFT_N / 2);
    let mid_hi = ((2500.0 / bin_hz).ceil() as usize).min(FFT_N / 2);
    let high_hi = ((14000.0 / bin_hz).ceil() as usize).min(FFT_N / 2);
    let inv_bass_n = 1.0 / (bass_hi.saturating_sub(bass_lo).max(1) as f64);
    let inv_mid_n = 1.0 / (mid_hi.saturating_sub(bass_hi).max(1) as f64);
    let inv_high_n = 1.0 / (high_hi.saturating_sub(mid_hi).max(1) as f64);

    let mut raw_rms = vec![0.0_f64; n_video_frames];
    let mut raw_peak = vec![0.0_f64; n_video_frames];
    let mut raw_bass = vec![0.0_f64; n_video_frames];
    let mut raw_mid = vec![0.0_f64; n_video_frames];
    let mut raw_high = vec![0.0_f64; n_video_frames];
    let mut raw_onset = vec![0.0_f64; n_video_frames];

    // Parallelize per-frame FFTs across CPU cores with a 1-frame warm-up per
    // chunk so spectral-flux `prev_mags` is 100% bit-exact with serial order.
    let n_threads = if n_video_frames >= 256 {
        std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(4)
            .min(n_video_frames / 64)
            .max(1)
    } else {
        1
    };
    let chunk_len = n_video_frames.div_ceil(n_threads);
    let mono_ref = &mono;
    let hann_ref = &hann;
    let fft_ref = &fft;

    std::thread::scope(|scope| {
        let mut rms_rest = raw_rms.as_mut_slice();
        let mut peak_rest = raw_peak.as_mut_slice();
        let mut bass_rest = raw_bass.as_mut_slice();
        let mut mid_rest = raw_mid.as_mut_slice();
        let mut high_rest = raw_high.as_mut_slice();
        let mut onset_rest = raw_onset.as_mut_slice();

        let mut start_frame = 0usize;
        while start_frame < n_video_frames {
            let take = chunk_len.min(n_video_frames - start_frame);
            let (rms_c, r) = rms_rest.split_at_mut(take);
            rms_rest = r;
            let (peak_c, r) = peak_rest.split_at_mut(take);
            peak_rest = r;
            let (bass_c, r) = bass_rest.split_at_mut(take);
            bass_rest = r;
            let (mid_c, r) = mid_rest.split_at_mut(take);
            mid_rest = r;
            let (high_c, r) = high_rest.split_at_mut(take);
            high_rest = r;
            let (onset_c, r) = onset_rest.split_at_mut(take);
            onset_rest = r;

            let f0 = start_frame;
            start_frame += take;

            scope.spawn(move || {
                let mut prev_mags = vec![0.0_f32; FFT_N / 2];
                let mut fft_buf = vec![Complex::new(0.0_f32, 0.0_f32); FFT_N];
                let mut scratch = vec![Complex::new(0.0_f32, 0.0_f32); fft_ref.get_inplace_scratch_len()];

                // Prime `prev_mags` from frame `f0 - 1` so flux at `f0` is exact.
                if f0 > 0 {
                    let t = (f0 - 1) as f64 / fps;
                    let center = (t * sr).round() as isize;
                    let start = center - (FFT_N as isize / 2);
                    for (i, slot) in fft_buf.iter_mut().enumerate() {
                        let idx = start + i as isize;
                        let sample = if idx >= 0 && (idx as usize) < mono_ref.len() {
                            mono_ref[idx as usize]
                        } else {
                            0.0
                        };
                        *slot = Complex::new(sample * hann_ref[i], 0.0);
                    }
                    fft_ref.process_with_scratch(&mut fft_buf, &mut scratch);
                    for b in 1..(FFT_N / 2) {
                        prev_mags[b] = fft_buf[b].norm();
                    }
                }

                for local in 0..take {
                    let frame_idx = f0 + local;
                    let t = frame_idx as f64 / fps;
                    let center = (t * sr).round() as isize;
                    let start = center - (FFT_N as isize / 2);

                    let mut sum_sq = 0.0_f64;
                    let mut peak = 0.0_f64;
                    if start >= 0 && (start as usize + FFT_N) <= mono_ref.len() {
                        let slice = &mono_ref[start as usize..start as usize + FFT_N];
                        for ((&sample, &win), slot) in
                            slice.iter().zip(hann_ref.iter()).zip(fft_buf.iter_mut())
                        {
                            let s64 = sample as f64;
                            sum_sq += s64 * s64;
                            peak = peak.max(s64.abs());
                            *slot = Complex::new(sample * win, 0.0);
                        }
                    } else {
                        for (i, slot) in fft_buf.iter_mut().enumerate() {
                            let idx = start + i as isize;
                            let sample = if idx >= 0 && (idx as usize) < mono_ref.len() {
                                mono_ref[idx as usize]
                            } else {
                                0.0
                            };
                            let s64 = sample as f64;
                            sum_sq += s64 * s64;
                            peak = peak.max(s64.abs());
                            *slot = Complex::new(sample * hann_ref[i], 0.0);
                        }
                    }
                    fft_ref.process_with_scratch(&mut fft_buf, &mut scratch);

                    let mut bass_e = 0.0_f64;
                    let mut mid_e = 0.0_f64;
                    let mut high_e = 0.0_f64;
                    let mut flux = 0.0_f64;
                    for b in 1..(FFT_N / 2) {
                        let mag = fft_buf[b].norm();
                        let diff = (mag - prev_mags[b]).max(0.0);
                        flux += diff as f64;
                        prev_mags[b] = mag;

                        let p = (mag as f64) * (mag as f64);
                        if b >= bass_lo && b < bass_hi {
                            bass_e += p;
                        } else if b >= bass_hi && b < mid_hi {
                            mid_e += p;
                        } else if b >= mid_hi && b < high_hi {
                            high_e += p;
                        }
                    }

                    rms_c[local] = (sum_sq / FFT_N as f64).sqrt();
                    peak_c[local] = peak;
                    bass_c[local] = (bass_e * inv_bass_n).sqrt();
                    mid_c[local] = (mid_e * inv_mid_n).sqrt();
                    high_c[local] = (high_e * inv_high_n).sqrt();
                    onset_c[local] = flux;
                }
            });
        }
    });

    // Normalize each series cleanly by its 96th percentile so visuals span 0..1 naturally.
    let norm_rms = normalize_envelope(&raw_rms, 0.96, 0.35);
    let norm_peak = normalize_envelope(&raw_peak, 0.98, 0.25);
    let norm_bass = normalize_envelope(&raw_bass, 0.96, 0.40);
    let norm_mid = normalize_envelope(&raw_mid, 0.96, 0.40);
    let norm_high = normalize_envelope(&raw_high, 0.96, 0.35);
    let norm_onset = normalize_envelope(&raw_onset, 0.97, 0.20);

    // Resample & normalize each named stem track onto the video frame grid.
    let mut norm_stems: BTreeMap<String, Vec<f64>> = BTreeMap::new();
    let half_frame = 0.5 / fps;
    for (name, series) in stem_blocks {
        let mut per_frame = Vec::with_capacity(n_video_frames);
        let mut cursor = 0usize;
        for frame_idx in 0..n_video_frames {
            let t = frame_idx as f64 / fps;
            let lo = (t - half_frame).max(0.0);
            let hi = t + half_frame;
            while cursor < block_times_s.len() && block_times_s[cursor] < lo {
                cursor += 1;
            }
            let mut sum = 0.0_f64;
            let mut count = 0usize;
            let mut j = cursor;
            while j < block_times_s.len() && block_times_s[j] <= hi {
                if let Some(&v) = series.get(j) {
                    sum += v as f64;
                    count += 1;
                }
                j += 1;
            }
            let val = if count > 0 {
                sum / count as f64
            } else if cursor < series.len() {
                series[cursor] as f64
            } else {
                0.0
            };
            per_frame.push(val);
        }
        norm_stems.insert(name.clone(), normalize_envelope(&per_frame, 0.95, 0.35));
    }

    let mut out = Vec::with_capacity(n_video_frames);
    for frame_idx in 0..n_video_frames {
        let t = frame_idx as f64 / fps;
        let (bpm, beat) = map.at_seconds(t);
        let bar = beat / beats_per_bar;
        let mut stems = BTreeMap::new();
        for (name, vals) in &norm_stems {
            stems.insert(name.clone(), vals[frame_idx]);
        }
        out.push(VideoFrameSignals {
            time_s: t,
            bpm,
            beat,
            bar,
            beat_phase: beat.rem_euclid(1.0),
            rms: norm_rms[frame_idx],
            peak: norm_peak[frame_idx],
            bass: norm_bass[frame_idx],
            mid: norm_mid[frame_idx],
            high: norm_high[frame_idx],
            onset: norm_onset[frame_idx],
            stems,
        });
    }
    out
}

fn normalize_envelope(raw: &[f64], percentile: f64, smooth_alpha: f64) -> Vec<f64> {
    if raw.is_empty() {
        return Vec::new();
    }
    let mut non_zero: Vec<f64> = raw.iter().copied().filter(|&v| v > 1e-9).collect();
    if non_zero.is_empty() {
        return vec![0.0; raw.len()];
    }
    non_zero.sort_by(|a, b| a.total_cmp(b));
    let p_idx = ((non_zero.len() as f64 * percentile).floor() as usize).min(non_zero.len() - 1);
    let scale = non_zero[p_idx].max(1e-6);

    let mut out = Vec::with_capacity(raw.len());
    let mut prev = (raw[0] / scale).clamp(0.0, 1.0);
    for &v in raw {
        let target = (v / scale).clamp(0.0, 1.0);
        // Fast attack, smooth release so audio hits feel snappy without jitter.
        let alpha = if target >= prev {
            (smooth_alpha * 1.8).min(0.95)
        } else {
            smooth_alpha
        };
        prev = prev + (target - prev) * alpha;
        out.push(prev.clamp(0.0, 1.0));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_finished_mix_gives_the_signals_of_the_score_it_came_from() {
        let src = r#"
ctx tempo = 90
synth tone = sine(@pitch) -> adsr(0.01, 0.1, 0.6, 0.1)
pattern notes = { A3:4 >> r:4 >> E5:4 >> r:4 }
track lead { tone plays notes }
section one { lead:1bars }
song tune { one }
play(tune)
"#;
        let score = render_source_for_video(src, None, 30.0, None).unwrap();
        let map = score.beat_map();
        let mix = Mix {
            samples: &score.samples,
            channels: score.channels,
            sample_rate: score.sample_rate,
            map: &map,
            beats_per_bar: score.beats_per_bar,
            sections: score.sections.clone(),
            stems: [("lead".to_string(), levels(&score.samples, score.channels))].into(),
        };
        let heard = analyze_mix(mix, 30.0);
        assert!(heard.samples.is_empty());
        assert_eq!((heard.duration_s, heard.base_bpm), (score.duration_s, score.base_bpm));
        assert_eq!(heard.frames.len(), score.frames.len());
        for (a, b) in heard.frames.iter().zip(&score.frames) {
            assert_eq!((a.rms, a.peak, a.bass, a.onset, a.beat), (b.rms, b.peak, b.bass, b.onset, b.beat));
            assert!((a.stems["lead"] - b.stems["lead"]).abs() < 1e-3, "{a:?}\n{b:?}");
        }
    }

    #[test]
    fn renders_lace_sections_and_isolated_stem_envelopes() {
        let src = r#"
pattern pad_notes = {
  D3:2 >> A3:2
}

pattern chime_notes = {
  D5:1/2 >> A5:1/2 >> F#5:1/2 >> D6:1/2
}

synth WarmPad = sine(220hz) -> lpf(1200hz, 0.2)
synth BrightChime = triangle(440hz) -> hpf(400hz, 0.1)

track pad {
  WarmPad plays pad_notes
}

track chime {
  BrightChime plays chime_notes
}

section intro {
  pad
}

section sparkle {
  pad
  chime
}

song main {
  ctx tempo = 120
  ctx time = 4/4
  intro
  sparkle
}

play(main)
"#;
        let bundle = render_source_for_video(src, None, 30.0, None).expect("render for video");
        assert!(bundle.duration_s >= 3.5, "duration_s={}", bundle.duration_s);
        assert!((bundle.base_bpm - 120.0).abs() < 1e-6);
        assert_eq!(bundle.sections.len(), 2);
        assert_eq!(bundle.sections[0].name, "intro");
        assert_eq!(bundle.sections[1].name, "sparkle");
        assert!(bundle.sections[0].end_s > 1.5);
        assert!(bundle.sections[1].start_s >= bundle.sections[0].end_s - 1e-6);

        let mid_intro = bundle.sample_at(0.8).expect("intro frame");
        let mid_sparkle = bundle.sample_at(3.2).expect("sparkle frame");
        assert!(mid_intro.stems.contains_key("pad"), "stems={:?}", mid_intro.stems);
        assert!(
            mid_intro.stems.get("chime").copied().unwrap_or(0.0) < 0.02,
            "expected chime stem silent during intro: {:?}",
            mid_intro.stems
        );
        assert!(
            mid_sparkle.stems.get("chime").copied().unwrap_or(0.0) > 0.05,
            "expected chime stem active in sparkle section: {:?}",
            mid_sparkle.stems
        );
    }

    #[test]
    fn group_and_bus_stems_aggregate_across_sections() {
        let src = r#"
pattern notes_a = {
  C4:1/4 >> E4:1/4 >> G4:1/4 >> C5:1/4
}

pattern notes_b = {
  D4:1/4 >> F#4:1/4 >> A4:1/4 >> D5:1/4
}

pattern pad_a_pat = { [C3 E3 G3]:1 }
pattern pad_b_pat = { [D3 F#3 A3]:1 }

synth Lead = sine(@pitch)
synth Pad = triangle(@pitch)

group pulse {
  volume: 1.0
}

track pulse_a { Lead plays notes_a  group: pulse }
track pulse_b { Lead plays notes_b  group: pulse }

track pad_a { Pad plays pad_a_pat }
track pad_b { Pad plays pad_b_pat }

bus harmony {
  inputs: [pad_a, pad_b]
}

section part_one {
  pulse_a
  pad_a
}

section part_two {
  pulse_b
  pad_b
}

song main {
  ctx tempo = 120
  ctx time = 4/4
  part_one
  part_two
}

play(main)
"#;
        let bundle = render_source_for_video(src, None, 30.0, None).expect("render group+bus stems");
        assert_eq!(bundle.sections.len(), 2);

        let s1 = bundle.sample_at(0.6).expect("part_one sample");
        let s2 = bundle.sample_at(2.6).expect("part_two sample");

        // Group stem `pulse` is active across BOTH sections even though
        // `pulse_a` only plays in part_one and `pulse_b` only in part_two.
        assert!(
            s1.stems.get("pulse").copied().unwrap_or(0.0) > 0.05,
            "expected group stem `pulse` active in part_one: {:?}",
            s1.stems
        );
        assert!(
            s2.stems.get("pulse").copied().unwrap_or(0.0) > 0.05,
            "expected group stem `pulse` active in part_two: {:?}",
            s2.stems
        );
        // Bus stem `harmony` is active across BOTH sections too.
        assert!(
            s1.stems.get("harmony").copied().unwrap_or(0.0) > 0.05,
            "expected bus stem `harmony` active in part_one: {:?}",
            s1.stems
        );
        assert!(
            s2.stems.get("harmony").copied().unwrap_or(0.0) > 0.05,
            "expected bus stem `harmony` active in part_two: {:?}",
            s2.stems
        );
    }
}

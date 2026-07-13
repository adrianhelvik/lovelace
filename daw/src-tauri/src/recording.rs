//! Microphone recording (sprint 567).
//!
//! Captures audio from the system default input device via cpal and writes it
//! to a WAV file, matching the 16-bit PCM format `lovelace::write_wav` produces
//! (so a freshly-recorded take round-trips through the very same
//! `read_wav_peaks` / `SampleData::load_wav` path an *imported* WAV does).
//!
//! ## Threading
//!
//! A cpal input `Stream` is `!Send`, so it can't be stashed in the shared
//! `Recorder` state and moved between the start/stop Tauri commands. Instead
//! `start` spawns a dedicated capture thread that *builds* the stream, plays
//! it, and parks on a stop flag; the audio callback appends captured frames
//! into a shared `Vec<f32>`. `stop` flips the flag, joins the thread, and
//! writes whatever was captured to disk. The build result (or its error) is
//! handed back over a one-shot channel so `start` can report a failure
//! (no device, unsupported format) synchronously.
//!
//! ## Latency (documented hook, not implemented)
//!
//! We timestamp the recording's *musical* start (the transport beat at the
//! moment `start` is called, passed through from the frontend) and place the
//! resulting clip there. We do **not** compensate for round-trip I/O latency —
//! the delay between a sound reaching the mic and the samples arriving in the
//! callback. A proper fix would measure (or let the user calibrate) the
//! input+output latency and shift the clip earlier by that amount. See
//! `RecordResult::latency_hint_ms` and the sprint doc's "Latency" section.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use serde::Serialize;

/// A capture in progress. Held inside the shared `Recorder` between the
/// `start_recording` and `stop_recording` commands.
struct Active {
    stop: Arc<AtomicBool>,
    samples: Arc<Mutex<Vec<f32>>>,
    join: JoinHandle<()>,
    sample_rate: u32,
    channels: u16,
    /// Musical beat where recording started (from the transport clock).
    start_beat: f64,
    /// Count-in duration in seconds (sprint 569). The input stream opens at the
    /// *start* of the count-in so capture is running before the boundary; on
    /// stop we drop exactly this many seconds from the front of the buffer so
    /// the take begins sample-accurately at `start_beat`. 0.0 = no count-in.
    count_in_secs: f64,
}

/// Number of leading interleaved samples to drop so a capture that opened at the
/// start of the count-in begins exactly at the count-in boundary (sprint 569).
/// Sample-accurate at the device rate: `count_in_secs * sample_rate` frames,
/// times the channel count. Pure so the trim math is unit-tested without a mic.
pub fn count_in_trim_samples(count_in_secs: f64, sample_rate: u32, channels: u16) -> usize {
    if count_in_secs <= 0.0 || sample_rate == 0 || channels == 0 {
        return 0;
    }
    let frames = (count_in_secs * sample_rate as f64).round() as usize;
    frames * channels as usize
}

/// Shared recorder state managed by Tauri. At most one capture runs at a time.
#[derive(Default)]
pub struct Recorder {
    active: Mutex<Option<Active>>,
}

/// Reported to the frontend when a capture *starts*, so it can show the input
/// format it actually got (device defaults vary: 48 kHz stereo is common).
#[derive(Clone, Debug, Serialize)]
pub struct RecordInfo {
    pub sample_rate: u32,
    pub channels: u16,
}

/// Reported when a capture *stops*: the written WAV plus the metadata the
/// frontend needs to place a clip (start beat) and size it (duration).
#[derive(Clone, Debug, Serialize)]
pub struct RecordResult {
    pub path: String,
    pub sample_rate: u32,
    pub channels: u16,
    pub duration_secs: f64,
    pub start_beat: f64,
    /// Currently always 0.0 — see the module-level "Latency" note. Kept in the
    /// payload so a future calibration pass can populate it without a shape
    /// change to the command's return type.
    pub latency_hint_ms: f64,
}

impl Recorder {
    pub fn is_recording(&self) -> bool {
        self.active.lock().map(|g| g.is_some()).unwrap_or(false)
    }

    /// Begin capturing from the default input device. `start_beat` is the
    /// transport position (in beats) at the boundary where the take should land
    /// on stop. `count_in_secs` is how long the count-in (metronome-only)
    /// preamble lasts: the stream opens *now* (at the start of the count-in) so
    /// it is already running when the boundary arrives, and `stop` trims exactly
    /// that many seconds off the front. Pass 0.0 when there is no count-in.
    pub fn start(&self, start_beat: f64, count_in_secs: f64) -> Result<RecordInfo, String> {
        let mut guard = self.active.lock().map_err(|e| format!("recorder lock: {e}"))?;
        if guard.is_some() {
            return Err("already recording".to_string());
        }

        let host = cpal::default_host();
        let device = host
            .default_input_device()
            .ok_or_else(|| "no audio input device".to_string())?;
        let supported = device
            .default_input_config()
            .map_err(|e| format!("default input config: {e}"))?;
        let sample_rate = supported.sample_rate().0;
        let channels = supported.channels();
        let sample_format = supported.sample_format();
        let config: cpal::StreamConfig = supported.into();

        let samples = Arc::new(Mutex::new(Vec::<f32>::new()));
        let stop = Arc::new(AtomicBool::new(false));

        // The stream is built on the capture thread (it is `!Send`). We wait on
        // `ready_rx` so any build/play error surfaces from `start` itself.
        let (ready_tx, ready_rx) = mpsc::channel::<Result<(), String>>();
        let cb_samples = samples.clone();
        let thread_stop = stop.clone();

        let join = std::thread::spawn(move || {
            let stream = match build_input_stream(&device, &config, sample_format, cb_samples) {
                Ok(s) => s,
                Err(e) => {
                    let _ = ready_tx.send(Err(e));
                    return;
                }
            };
            if let Err(e) = stream.play() {
                let _ = ready_tx.send(Err(format!("input stream play: {e}")));
                return;
            }
            let _ = ready_tx.send(Ok(()));
            // Park until asked to stop; the callback fills the buffer meanwhile.
            while !thread_stop.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_millis(20));
            }
            drop(stream);
        });

        // Propagate a synchronous build failure.
        match ready_rx.recv() {
            Ok(Ok(())) => {}
            Ok(Err(e)) => {
                let _ = join.join();
                return Err(e);
            }
            Err(_) => {
                let _ = join.join();
                return Err("capture thread exited before signalling readiness".to_string());
            }
        }

        *guard = Some(Active {
            stop,
            samples,
            join,
            sample_rate,
            channels,
            start_beat,
            count_in_secs,
        });
        Ok(RecordInfo {
            sample_rate,
            channels,
        })
    }

    /// Stop the in-progress capture, write the WAV into `dir`, and return where
    /// it landed plus the metadata needed to place a clip. Errors if nothing is
    /// recording.
    pub fn stop(&self, dir: &std::path::Path) -> Result<RecordResult, String> {
        let active = {
            let mut guard = self.active.lock().map_err(|e| format!("recorder lock: {e}"))?;
            guard.take().ok_or_else(|| "not recording".to_string())?
        };
        active.stop.store(true, Ordering::Relaxed);
        let _ = active.join.join();

        let samples = {
            let buf = active
                .samples
                .lock()
                .map_err(|e| format!("sample buffer lock: {e}"))?;
            // Drop the count-in preamble (sprint 569) so the written take begins
            // exactly at the count-in boundary. Clamped to the buffer length in
            // case capture was stopped before the boundary was even reached.
            let trim = count_in_trim_samples(active.count_in_secs, active.sample_rate, active.channels)
                .min(buf.len());
            buf[trim..].to_vec()
        };

        std::fs::create_dir_all(dir).map_err(|e| format!("create recordings dir: {e}"))?;
        let path = dir.join(recording_filename());
        lovelace::write_wav(&path, &samples, active.sample_rate, active.channels)
            .map_err(|e| format!("write recording: {e}"))?;

        let frames = if active.channels > 0 {
            samples.len() / active.channels as usize
        } else {
            0
        };
        let duration_secs = if active.sample_rate > 0 {
            frames as f64 / active.sample_rate as f64
        } else {
            0.0
        };

        Ok(RecordResult {
            path: path.to_string_lossy().into_owned(),
            sample_rate: active.sample_rate,
            channels: active.channels,
            duration_secs,
            start_beat: active.start_beat,
            latency_hint_ms: 0.0,
        })
    }
}

/// Build an input stream in whichever sample format the device defaults to,
/// converting every incoming frame to `f32` in `[-1, 1]` and appending it to
/// the shared buffer.
fn build_input_stream(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    format: cpal::SampleFormat,
    samples: Arc<Mutex<Vec<f32>>>,
) -> Result<cpal::Stream, String> {
    let err_fn = |e| eprintln!("cpal input stream error: {e}");
    let build = match format {
        cpal::SampleFormat::F32 => {
            let s = samples;
            device.build_input_stream(
                config,
                move |data: &[f32], _: &cpal::InputCallbackInfo| {
                    if let Ok(mut buf) = s.lock() {
                        buf.extend_from_slice(data);
                    }
                },
                err_fn,
                None,
            )
        }
        cpal::SampleFormat::I16 => {
            let s = samples;
            device.build_input_stream(
                config,
                move |data: &[i16], _: &cpal::InputCallbackInfo| {
                    if let Ok(mut buf) = s.lock() {
                        buf.extend(data.iter().map(|&v| v as f32 / 32768.0));
                    }
                },
                err_fn,
                None,
            )
        }
        cpal::SampleFormat::U16 => {
            let s = samples;
            device.build_input_stream(
                config,
                move |data: &[u16], _: &cpal::InputCallbackInfo| {
                    if let Ok(mut buf) = s.lock() {
                        buf.extend(data.iter().map(|&v| (v as f32 / 32768.0) - 1.0));
                    }
                },
                err_fn,
                None,
            )
        }
        other => return Err(format!("unsupported input sample format: {other:?}")),
    };
    build.map_err(|e| format!("build input stream: {e}"))
}

/// A collision-resistant, sortable file name for a fresh recording.
fn recording_filename() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    format!("recording-{secs}.wav")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The recorded WAV must round-trip through the *same* reader an imported
    /// WAV uses: write a synthetic mono capture, then load it back and confirm
    /// the header (rate, channels, length) and the peak envelope survive. This
    /// exercises the write path without a live mic.
    #[test]
    fn recorded_wav_round_trips_through_the_sample_loader() {
        let sr = 48_000u32;
        let ch = 1u16;
        // 0.5s: loud first quarter-second, silent second quarter-second.
        let n = (sr / 2) as usize;
        let mut samples = Vec::with_capacity(n);
        for i in 0..n {
            let v = if i < n / 2 {
                let t = i as f64 / sr as f64;
                (0.8 * (2.0 * std::f64::consts::PI * 330.0 * t).sin()) as f32
            } else {
                0.0
            };
            samples.push(v);
        }

        let dir = std::env::temp_dir().join(format!("lovelace_rec_test_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(recording_filename());
        lovelace::write_wav(&path, &samples, sr, ch).unwrap();

        let loaded = lovelace::audio::sample::SampleData::load_wav(&path).expect("load recorded wav");
        assert_eq!(loaded.sample_rate, sr, "sample rate must survive");
        assert_eq!(loaded.channels as u16, ch, "channel count must survive");
        // 16-bit PCM: length in frames matches what we wrote.
        assert_eq!(loaded.length_samples, n, "frame count must survive");

        // The loud first half is audible; the silent second half is ~0.
        let first = loaded.buffer[n / 8].abs();
        let last = loaded.buffer[n - n / 8].abs();
        assert!(first > 0.3, "loud region should be audible, got {first}");
        assert!(last < 0.02, "silent region should be near zero, got {last}");

        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Count-in trim is sample-accurate: N seconds at the device rate becomes
    /// `round(N * rate)` frames, times the channel count (sprint 569).
    #[test]
    fn count_in_trim_is_sample_accurate() {
        // 2 seconds of a 1-bar count-in at 120 BPM 4/4 = 2.0s; stereo @ 48k.
        assert_eq!(count_in_trim_samples(2.0, 48_000, 2), 2 * 48_000 * 2);
        // Mono, 44.1k, half a second → 22050 frames × 1 channel.
        assert_eq!(count_in_trim_samples(0.5, 44_100, 1), 22_050);
        // Rounds to the nearest frame rather than truncating.
        assert_eq!(count_in_trim_samples(0.5000104, 48_000, 1), 24_000);
    }

    /// No count-in, or a degenerate format, trims nothing (never panics).
    #[test]
    fn count_in_trim_zero_cases() {
        assert_eq!(count_in_trim_samples(0.0, 48_000, 2), 0);
        assert_eq!(count_in_trim_samples(-1.0, 48_000, 2), 0);
        assert_eq!(count_in_trim_samples(1.0, 0, 2), 0);
        assert_eq!(count_in_trim_samples(1.0, 48_000, 0), 0);
    }

    /// Stopping when nothing is recording is a clean error, not a panic.
    #[test]
    fn stop_without_start_errors() {
        let rec = Recorder::default();
        assert!(!rec.is_recording());
        let err = rec.stop(std::path::Path::new("/tmp")).unwrap_err();
        assert!(err.contains("not recording"), "unexpected error: {err}");
    }

    /// Generated file names are unique-ish and end in `.wav` so the frontend's
    /// `file("…")` clip and the peak reader accept them.
    #[test]
    fn recording_filename_is_a_wav() {
        let name = recording_filename();
        assert!(name.starts_with("recording-"));
        assert!(name.ends_with(".wav"));
    }
}

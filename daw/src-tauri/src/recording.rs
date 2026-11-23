//! Microphone recording (sprint 567).
//!
//! Captures audio from the system default input device via cpal and writes it
//! to a WAV file, matching the 16-bit PCM format `lovelace::write_wav` produces
//! (so a freshly-recorded take round-trips through the very same
//! `read_audio_peaks` / `SampleData::load_wav` path an *imported* WAV does).
//!
//! ## Threading
//!
//! A cpal input `Stream` is `!Send`, so it can't be stashed in the shared
//! `Recorder` state and moved between the start/stop Tauri commands. Instead
//! `start` spawns a dedicated capture thread that *builds* the stream, plays
//! it, and parks on a stop flag; the audio callback appends captured frames
//! into a small shared buffer. Periodic commands swap that buffer out in O(1)
//! and publish independently valid WAV segments off the callback. `stop` flips
//! the flag, joins the thread, and stitches those segments plus the final tail.
//! The build result (or its error) is
//! handed back over a one-shot channel so `start` can report a failure
//! (no device, unsupported format) synchronously.
//!
//! ## Latency
//!
//! We timestamp the recording's *musical* start (the transport beat at the
//! moment `start` is called, passed through from the frontend) and place the
//! resulting clip there. A sound the player makes on a beat reaches the take
//! later than the beat: the beat leaves the output after the output latency,
//! and the sound reaches the callback after the input latency. `stop` trims
//! that time off the front of the take, as it trims the count-in, so the
//! sound lands on the beat. The latencies are the ones the system reports
//! ([`RecordLatency`]), plus the Record offset from the Audio dialog.

use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use serde::Serialize;

use crate::monitor::MonitorBus;

/// A capture in progress. Held inside the shared `Recorder` between the
/// `start_recording` and `stop_recording` commands.
struct Active {
    stop: Arc<AtomicBool>,
    samples: Arc<Mutex<Vec<f32>>>,
    join: Option<JoinHandle<()>>,
    sample_rate: u32,
    channels: u16,
    /// Musical beat where recording started (from the transport clock).
    start_beat: f64,
    /// Leading interleaved samples of silence still to add, when the Record
    /// offset moves the take later than the latency moves it earlier.
    pad_remaining: usize,
    /// What the take is moved earlier by, in ms. See [`RecordLatency`].
    latency_ms: f64,
    /// Leading interleaved samples still to discard for the count-in. Keeping
    /// this as a decreasing counter lets each checkpoint drain the live buffer
    /// without retaining or repeatedly copying the already-trimmed preamble.
    trim_remaining: usize,
    /// Stable identity shared by the final take and its short checkpoint
    /// segments. A segment is a complete WAV, so every published recovery
    /// point is independently readable after a hard process stop.
    take_stem: String,
    checkpoint_sequence: u64,
    checkpointed_samples: usize,
    checkpoint_paths: Vec<PathBuf>,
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

/// What moves a take earlier: the output's latency, the input's latency, and
/// the Record offset from the Audio dialog. A latency the system does not
/// report counts as 0.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RecordLatency {
    pub output_ms: Option<f64>,
    pub input_ms: Option<f64>,
    pub offset_ms: f64,
}

impl RecordLatency {
    /// The latency of an input that reports it, with the output's latency and
    /// the Record offset.
    pub fn of(input: &impl ReportsLatency, output_ms: Option<f64>, offset_ms: f64) -> Self {
        Self { output_ms, input_ms: input.input_latency_ms(), offset_ms }
    }

    pub fn total_ms(&self) -> f64 {
        self.output_ms.unwrap_or(0.0) + self.input_ms.unwrap_or(0.0) + self.offset_ms
    }
}

/// An input that can say how long its sound takes to reach the callback.
pub trait ReportsLatency {
    fn input_latency_ms(&self) -> Option<f64>;
}

/// A cpal input device, by the latency Core Audio reports for it.
struct SystemInput {
    name: Option<String>,
    rate: u32,
}

impl ReportsLatency for SystemInput {
    fn input_latency_ms(&self) -> Option<f64> {
        let frames = crate::audio_device::reported_latency_frames(self.name.as_deref()?, true)?;
        Some(crate::audio_device::frames_to_ms(frames, self.rate))
    }
}

/// The input latency the system reports for the input `requested` resolves
/// to, in ms.
pub fn input_latency_ms(requested: Option<&str>) -> Option<f64> {
    let host = cpal::default_host();
    let device = open_input_device(&host, requested).ok()?;
    let rate = device.default_input_config().ok()?.sample_rate().0;
    SystemInput { name: device.name().ok(), rate }.input_latency_ms()
}

/// The leading samples to drop (count-in and latency) and the silence to add
/// (a Record offset that moves the take later), both interleaved.
pub fn lead_samples(count_in_secs: f64, latency_ms: f64, sample_rate: u32, channels: u16) -> (usize, usize) {
    let trim = count_in_trim_samples(count_in_secs.max(0.0) + latency_ms / 1000.0, sample_rate, channels);
    let pad = count_in_trim_samples(-(count_in_secs.max(0.0) + latency_ms / 1000.0), sample_rate, channels);
    (trim, pad)
}

/// A shared, lock-free input-peak value (block peak, linear 0..1+). Written by
/// whichever input stream is live — the metering stream when a track is merely
/// *armed* (sprint 572), or the *recording* stream during a take (so the input
/// device is never opened twice, which some drivers treat as exclusive) — and
/// polled by the frontend meter via `get_input_level`.
pub struct InputLevel {
    /// Latest callback block's peak, stored as `f32` bits.
    bits: AtomicU32,
}

impl Default for InputLevel {
    fn default() -> Self {
        Self {
            bits: AtomicU32::new(0),
        }
    }
}

impl InputLevel {
    /// Record the peak (max |sample|) of one callback block. The frontend polls
    /// this and applies its own decay for a smooth meter, so we just overwrite
    /// with the freshest block peak rather than holding a decaying value here.
    pub fn observe_block(&self, block: &[f32]) {
        let mut peak = 0.0f32;
        for &s in block {
            let a = s.abs();
            if a > peak {
                peak = a;
            }
        }
        self.bits.store(peak.to_bits(), Ordering::Relaxed);
    }

    /// Current input peak (linear).
    pub fn load(&self) -> f32 {
        f32::from_bits(self.bits.load(Ordering::Relaxed))
    }

    /// Force the level back to silence — called when metering/recording stops so
    /// a stale peak doesn't linger on the frontend meter.
    pub fn reset(&self) {
        self.bits.store(0, Ordering::Relaxed);
    }
}

/// One selectable input device, for the Rec-button device picker (sprint 572).
#[derive(Clone, Debug, Serialize)]
pub struct InputDeviceInfo {
    pub name: String,
    /// Whether this is the host's current default input device.
    pub is_default: bool,
}

/// Choose which input device name to actually open, given the user's request,
/// the devices that currently exist, and the host default. Pure so the fallback
/// order is unit-tested without any hardware:
///   1. the requested device, if it still exists;
///   2. otherwise the host default, if present in the list;
///   3. otherwise the first available device;
///   4. otherwise `None` (no inputs at all).
pub fn resolve_device_name(
    requested: Option<&str>,
    available: &[String],
    default: Option<&str>,
) -> Option<String> {
    if let Some(req) = requested {
        if available.iter().any(|n| n == req) {
            return Some(req.to_string());
        }
    }
    if let Some(def) = default {
        if available.iter().any(|n| n == def) {
            return Some(def.to_string());
        }
    }
    available.first().cloned()
}

/// Enumerate the host's input devices (name + default flag) for the picker.
pub fn list_input_devices() -> Result<Vec<InputDeviceInfo>, String> {
    let host = cpal::default_host();
    let default_name = host.default_input_device().and_then(|d| d.name().ok());
    let devices = host
        .input_devices()
        .map_err(|e| format!("enumerate input devices: {e}"))?;
    let mut out = Vec::new();
    for d in devices {
        if let Ok(name) = d.name() {
            let is_default = default_name.as_deref() == Some(name.as_str());
            out.push(InputDeviceInfo { name, is_default });
        }
    }
    Ok(out)
}

/// Open the input device the user asked for, falling back to the default (and
/// then the first available) via `resolve_device_name`. The named device might
/// vanish between resolving its name and finding it (unplugged); we fall back to
/// the default in that race rather than erroring.
fn open_input_device(host: &cpal::Host, requested: Option<&str>) -> Result<cpal::Device, String> {
    let default_name = host.default_input_device().and_then(|d| d.name().ok());
    let available: Vec<String> = host
        .input_devices()
        .map(|it| it.filter_map(|d| d.name().ok()).collect())
        .unwrap_or_default();
    let chosen = resolve_device_name(requested, &available, default_name.as_deref());
    if let Some(name) = chosen {
        if let Ok(mut devs) = host.input_devices() {
            if let Some(d) = devs.find(|d| d.name().map(|n| n == name).unwrap_or(false)) {
                return Ok(d);
            }
        }
    }
    host.default_input_device()
        .ok_or_else(|| "no audio input device".to_string())
}

/// Resolve a device's default input config into the pieces stream-building needs.
fn device_config(
    device: &cpal::Device,
) -> Result<(cpal::StreamConfig, cpal::SampleFormat, u32, u16), String> {
    let supported = device
        .default_input_config()
        .map_err(|e| format!("default input config: {e}"))?;
    let sample_rate = supported.sample_rate().0;
    let channels = supported.channels();
    let format = supported.sample_format();
    Ok((supported.into(), format, sample_rate, channels))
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
    /// How much earlier the take was moved, in ms: the reported latencies
    /// and the Record offset. See the module's "Latency" note.
    pub latency_hint_ms: f64,
}

/// A durable in-flight recovery point. `segment_paths` is cumulative: each
/// short WAV contains only the samples captured since the previous checkpoint.
/// The frontend stores this list in the same alternating recovery slots as the
/// Session, so a corrupt newest slot still points to a complete prior prefix.
#[derive(Clone, Debug, Serialize)]
pub struct RecordCheckpoint {
    pub segment_paths: Vec<String>,
    pub sample_rate: u32,
    pub channels: u16,
    pub duration_secs: f64,
    pub start_beat: f64,
    pub latency_hint_ms: f64,
}

impl Recorder {
    /// Whether a take is currently being captured.
    ///
    /// Only the tests consult this today — the UI tracks arm/record state on the
    /// frontend — so it is `cfg(test)` rather than dead-code-allowed: if a real
    /// caller appears, deleting the attribute is the deliberate step that admits
    /// it into the production surface.
    #[cfg(test)]
    pub fn is_recording(&self) -> bool {
        self.active.lock().map(|g| g.is_some()).unwrap_or(false)
    }

    /// Begin capturing from the default input device. `start_beat` is the
    /// transport position (in beats) at the boundary where the take should land
    /// on stop. `count_in_secs` is how long the count-in (metronome-only)
    /// preamble lasts: the stream opens *now* (at the start of the count-in) so
    /// it is already running when the boundary arrives, and `stop` trims exactly
    /// that many seconds off the front. Pass 0.0 when there is no count-in.
    pub fn start(
        &self,
        start_beat: f64,
        count_in_secs: f64,
        device_name: Option<String>,
        level: Arc<InputLevel>,
        monitor: Arc<MonitorBus>,
        output_latency_ms: Option<f64>,
        record_offset_ms: f64,
    ) -> Result<RecordInfo, String> {
        let mut guard = self
            .active
            .lock()
            .map_err(|e| format!("recorder lock: {e}"))?;
        if guard.is_some() {
            return Err("already recording".to_string());
        }

        let host = cpal::default_host();
        let device = open_input_device(&host, device_name.as_deref())?;
        let (config, sample_format, sample_rate, channels) = device_config(&device)?;
        let input = SystemInput { name: device.name().ok(), rate: sample_rate };
        let latency = RecordLatency::of(&input, output_latency_ms, record_offset_ms);

        // Tell the monitor consumer this stream's rate so its resampler matches
        // the output rate (sprint 575). Feeding the ring is gated by the user's
        // monitor toggle inside `write_input`.
        monitor.set_input_rate(sample_rate);

        let samples = Arc::new(Mutex::new(Vec::<f32>::new()));
        let stop = Arc::new(AtomicBool::new(false));

        // The stream is built on the capture thread (it is `!Send`). We wait on
        // `ready_rx` so any build/play error surfaces from `start` itself.
        let (ready_tx, ready_rx) = mpsc::channel::<Result<(), String>>();
        let cb_samples = samples.clone();
        let thread_stop = stop.clone();
        let cb_level = level.clone();
        let cb_monitor = monitor.clone();

        let join = std::thread::spawn(move || {
            // The capture stream buffers the take, feeds the input meter (so an
            // armed track's level keeps updating during a take without opening
            // the device twice — sprint 572), AND feeds the monitor ring so the
            // singer keeps hearing themselves while recording (sprint 575).
            let on_block = move |block: &[f32]| {
                cb_level.observe_block(block);
                cb_monitor.write_input(block, channels);
                if let Ok(mut buf) = cb_samples.lock() {
                    buf.extend_from_slice(block);
                }
            };
            let stream = match build_input_stream_with(&device, &config, sample_format, on_block) {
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
            crate::audio_device::close_stream(stream);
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

        *guard = Some(Active::new(start_beat, count_in_secs, latency, sample_rate, channels, samples, stop, Some(join)));
        Ok(RecordInfo {
            sample_rate,
            channels,
        })
    }

    /// Drain the samples captured since the previous checkpoint into one small,
    /// valid WAV segment. Disk I/O happens while holding the recorder's control
    /// lock, but never the audio callback's sample lock: the callback sees only
    /// an O(1) `mem::take` and can immediately continue filling a fresh buffer.
    pub fn checkpoint(&self, dir: &Path) -> Result<Option<RecordCheckpoint>, String> {
        let mut guard = self
            .active
            .lock()
            .map_err(|e| format!("recorder lock: {e}"))?;
        let active = guard.as_mut().ok_or_else(|| "not recording".to_string())?;
        let samples = take_pending_samples(active)?;
        if samples.is_empty() {
            return Ok(None);
        }

        std::fs::create_dir_all(dir)
            .map_err(|e| format!("create recording checkpoint dir: {e}"))?;
        active.checkpoint_sequence = active.checkpoint_sequence.saturating_add(1);
        let path = dir.join(format!(
            "{}-segment-{:06}.wav",
            active.take_stem, active.checkpoint_sequence
        ));
        if let Err(error) = write_synced_wav(&path, &samples, active.sample_rate, active.channels) {
            // The samples have already left the callback buffer. Put them back
            // ahead of anything captured during the write so Stop can still
            // preserve the complete take after a transient disk failure.
            requeue_samples(active, samples);
            let _ = std::fs::remove_file(&path);
            return Err(format!("write recording checkpoint: {error}"));
        }
        active.checkpointed_samples = active.checkpointed_samples.saturating_add(samples.len());
        active.checkpoint_paths.push(path);

        Ok(Some(RecordCheckpoint {
            segment_paths: active
                .checkpoint_paths
                .iter()
                .map(|path| path.to_string_lossy().into_owned())
                .collect(),
            sample_rate: active.sample_rate,
            channels: active.channels,
            duration_secs: duration_secs(
                active.checkpointed_samples,
                active.sample_rate,
                active.channels,
            ),
            start_beat: active.start_beat,
            latency_hint_ms: active.latency_ms,
        }))
    }

    /// Stop the in-progress capture, write the WAV into `dir`, and return where
    /// it landed plus the metadata needed to place a clip. Errors if nothing is
    /// recording.
    pub fn stop(&self, dir: &Path) -> Result<RecordResult, String> {
        let mut active = {
            let mut guard = self
                .active
                .lock()
                .map_err(|e| format!("recorder lock: {e}"))?;
            guard.take().ok_or_else(|| "not recording".to_string())?
        };
        active.stop.store(true, Ordering::Relaxed);
        if let Some(join) = active.join.take() {
            let _ = join.join();
        }

        let samples = take_pending_samples(&mut active)?;

        std::fs::create_dir_all(dir).map_err(|e| format!("create recordings dir: {e}"))?;
        let path = dir.join(format!("{}.wav", active.take_stem));
        let total_samples = active.checkpointed_samples.saturating_add(samples.len());
        if let Err(error) = stitch_segments(
            &path,
            &active.checkpoint_paths,
            &samples,
            active.sample_rate,
            active.channels,
        ) {
            let _ = std::fs::remove_file(&path);
            return Err(format!("write recording: {error}"));
        }

        Ok(RecordResult {
            path: path.to_string_lossy().into_owned(),
            sample_rate: active.sample_rate,
            channels: active.channels,
            duration_secs: duration_secs(total_samples, active.sample_rate, active.channels),
            start_beat: active.start_beat,
            latency_hint_ms: active.latency_ms,
        })
    }

    /// Stop capture without creating a final take. Used only when the composer
    /// explicitly aborts during count-in; already-published checkpoint segments
    /// are returned so the command layer can remove them deliberately.
    pub fn cancel(&self) -> Result<Vec<PathBuf>, String> {
        let mut active = {
            let mut guard = self
                .active
                .lock()
                .map_err(|e| format!("recorder lock: {e}"))?;
            guard.take().ok_or_else(|| "not recording".to_string())?
        };
        active.stop.store(true, Ordering::Relaxed);
        if let Some(join) = active.join.take() {
            let _ = join.join();
        }
        Ok(active.checkpoint_paths)
    }
}

impl Active {
    #[allow(clippy::too_many_arguments)]
    fn new(
        start_beat: f64,
        count_in_secs: f64,
        latency: RecordLatency,
        sample_rate: u32,
        channels: u16,
        samples: Arc<Mutex<Vec<f32>>>,
        stop: Arc<AtomicBool>,
        join: Option<JoinHandle<()>>,
    ) -> Self {
        let latency_ms = latency.total_ms();
        let (trim_remaining, pad_remaining) = lead_samples(count_in_secs, latency_ms, sample_rate, channels);
        Self {
            stop,
            samples,
            join,
            sample_rate,
            channels,
            start_beat,
            pad_remaining,
            latency_ms,
            trim_remaining,
            take_stem: recording_stem(),
            checkpoint_sequence: 0,
            checkpointed_samples: 0,
            checkpoint_paths: Vec::new(),
        }
    }
}

/// Remove the count-in prefix and atomically detach all complete frames from
/// the callback buffer. The callback lock is never held during disk I/O.
fn take_pending_samples(active: &mut Active) -> Result<Vec<f32>, String> {
    let mut buffer = active
        .samples
        .lock()
        .map_err(|e| format!("sample buffer lock: {e}"))?;
    let mut captured = std::mem::take(&mut *buffer);
    let trim = active.trim_remaining.min(captured.len());
    active.trim_remaining -= trim;
    if trim > 0 {
        captured = captured.split_off(trim);
    }
    if active.pad_remaining > 0 && !captured.is_empty() {
        let mut padded = vec![0.0; active.pad_remaining];
        padded.append(&mut captured);
        captured = padded;
        active.pad_remaining = 0;
    }
    let channels = active.channels.max(1) as usize;
    let complete = captured.len() / channels * channels;
    let remainder = captured.split_off(complete);
    *buffer = remainder;
    Ok(captured)
}

fn requeue_samples(active: &Active, mut samples: Vec<f32>) {
    if let Ok(mut buffer) = active.samples.lock() {
        samples.append(&mut *buffer);
        *buffer = samples;
    }
}

fn duration_secs(samples: usize, sample_rate: u32, channels: u16) -> f64 {
    if sample_rate == 0 || channels == 0 {
        return 0.0;
    }
    samples as f64 / channels as f64 / sample_rate as f64
}

fn write_synced_wav(
    path: &Path,
    samples: &[f32],
    sample_rate: u32,
    channels: u16,
) -> std::io::Result<()> {
    lovelace::write_wav(path, samples, sample_rate, channels)?;
    std::fs::File::open(path)?.sync_all()?;
    sync_parent(path)
}

fn sync_parent(path: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    if let Some(parent) = path.parent() {
        std::fs::File::open(parent)?.sync_all()?;
    }
    Ok(())
}

/// Stitch valid checkpoint WAVs plus the uncheckpointed tail into one final
/// take without retaining the full recording in memory. Each segment is loaded,
/// validated, converted to the same 16-bit representation, and released before
/// the next segment is read.
pub fn stitch_segments(
    output: &Path,
    segment_paths: &[PathBuf],
    tail: &[f32],
    sample_rate: u32,
    channels: u16,
) -> Result<(), String> {
    let mut total_samples = tail.len();
    let mut segment_lengths = Vec::with_capacity(segment_paths.len());
    for path in segment_paths {
        let sample = lovelace::audio::sample::SampleData::load_wav(path)
            .map_err(|e| format!("read checkpoint {}: {e}", path.display()))?;
        if sample.sample_rate != sample_rate || sample.channels as u16 != channels {
            return Err(format!(
                "checkpoint format changed at {} ({} Hz, {} ch; expected {} Hz, {} ch)",
                path.display(),
                sample.sample_rate,
                sample.channels,
                sample_rate,
                channels
            ));
        }
        total_samples = total_samples
            .checked_add(sample.buffer.len())
            .ok_or_else(|| "recording is too large".to_string())?;
        segment_lengths.push(sample.buffer.len());
    }
    let data_bytes = total_samples
        .checked_mul(2)
        .and_then(|bytes| u32::try_from(bytes).ok())
        .ok_or_else(|| "recording exceeds the WAV 4 GiB size limit".to_string())?;

    let file =
        std::fs::File::create(output).map_err(|e| format!("create {}: {e}", output.display()))?;
    let mut writer = BufWriter::new(file);
    write_wav_header(&mut writer, data_bytes, sample_rate, channels)
        .map_err(|e| format!("write WAV header: {e}"))?;
    for (path, expected_len) in segment_paths.iter().zip(segment_lengths) {
        let sample = lovelace::audio::sample::SampleData::load_wav(path)
            .map_err(|e| format!("read checkpoint {}: {e}", path.display()))?;
        if sample.buffer.len() != expected_len {
            return Err(format!(
                "checkpoint changed while stitching: {}",
                path.display()
            ));
        }
        write_pcm16(&mut writer, &sample.buffer)
            .map_err(|e| format!("write checkpoint {}: {e}", path.display()))?;
    }
    write_pcm16(&mut writer, tail).map_err(|e| format!("write recording tail: {e}"))?;
    writer
        .flush()
        .map_err(|e| format!("flush recording: {e}"))?;
    let file = writer
        .into_inner()
        .map_err(|e| format!("finish recording buffer: {}", e.error()))?;
    file.sync_all()
        .map_err(|e| format!("sync recording: {e}"))?;
    sync_parent(output).map_err(|e| format!("sync recordings directory: {e}"))
}

/// Turn a crash-recovery segment prefix into a normal durable take. The output
/// is written outside recovery storage; callers delete the source segments only
/// after the Session that references this returned path occupies both rotating
/// recovery slots.
pub fn recover_segments(
    segment_paths: &[PathBuf],
    output_dir: &Path,
    start_beat: f64,
) -> Result<RecordResult, String> {
    let first_path = segment_paths
        .first()
        .ok_or_else(|| "recording recovery has no audio segments".to_string())?;
    let first = lovelace::audio::sample::SampleData::load_wav(first_path)
        .map_err(|e| format!("read checkpoint {}: {e}", first_path.display()))?;
    let sample_rate = first.sample_rate;
    let channels = first.channels as u16;
    let mut total_samples = 0usize;
    for path in segment_paths {
        let sample = lovelace::audio::sample::SampleData::load_wav(path)
            .map_err(|e| format!("read checkpoint {}: {e}", path.display()))?;
        if sample.sample_rate != sample_rate || sample.channels as u16 != channels {
            return Err(format!(
                "recording checkpoint format changed at {}",
                path.display()
            ));
        }
        total_samples = total_samples
            .checked_add(sample.buffer.len())
            .ok_or_else(|| "recording is too large".to_string())?;
    }
    std::fs::create_dir_all(output_dir)
        .map_err(|e| format!("create recordings dir {}: {e}", output_dir.display()))?;
    let output = output_dir.join(recording_filename());
    if let Err(error) = stitch_segments(&output, segment_paths, &[], sample_rate, channels) {
        let _ = std::fs::remove_file(&output);
        return Err(error);
    }
    Ok(RecordResult {
        path: output.to_string_lossy().into_owned(),
        sample_rate,
        channels,
        duration_secs: duration_secs(total_samples, sample_rate, channels),
        start_beat,
        latency_hint_ms: 0.0,
    })
}

fn write_wav_header<W: Write>(
    writer: &mut W,
    data_size: u32,
    sample_rate: u32,
    channels: u16,
) -> std::io::Result<()> {
    writer.write_all(b"RIFF")?;
    writer.write_all(&(36u32.saturating_add(data_size)).to_le_bytes())?;
    writer.write_all(b"WAVEfmt ")?;
    writer.write_all(&16u32.to_le_bytes())?;
    writer.write_all(&1u16.to_le_bytes())?;
    writer.write_all(&channels.to_le_bytes())?;
    writer.write_all(&sample_rate.to_le_bytes())?;
    writer.write_all(&(sample_rate * channels as u32 * 2).to_le_bytes())?;
    writer.write_all(&(channels * 2).to_le_bytes())?;
    writer.write_all(&16u16.to_le_bytes())?;
    writer.write_all(b"data")?;
    writer.write_all(&data_size.to_le_bytes())
}

fn write_pcm16<W: Write>(writer: &mut W, samples: &[f32]) -> std::io::Result<()> {
    const CHUNK_SAMPLES: usize = 8_192;
    let mut bytes = Vec::with_capacity(CHUNK_SAMPLES * 2);
    for chunk in samples.chunks(CHUNK_SAMPLES) {
        bytes.clear();
        for &sample in chunk {
            let value = (sample.clamp(-1.0, 1.0) * 32767.0) as i16;
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        writer.write_all(&bytes)?;
    }
    Ok(())
}

/// Build an input stream in whichever sample format the device defaults to,
/// converting every incoming frame to `f32` in `[-1, 1]` and handing each
/// callback block to `on_block`. Recording appends the block to its buffer (and
/// updates the meter); the standalone meter just observes the peak.
fn build_input_stream_with<F>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    format: cpal::SampleFormat,
    mut on_block: F,
) -> Result<cpal::Stream, String>
where
    F: FnMut(&[f32]) + Send + 'static,
{
    let err_fn = |e| eprintln!("cpal input stream error: {e}");
    let build = match format {
        cpal::SampleFormat::F32 => device.build_input_stream(
            config,
            move |data: &[f32], _: &cpal::InputCallbackInfo| on_block(data),
            err_fn,
            None,
        ),
        cpal::SampleFormat::I16 => device.build_input_stream(
            config,
            move |data: &[i16], _: &cpal::InputCallbackInfo| {
                let block: Vec<f32> = data.iter().map(|&v| v as f32 / 32768.0).collect();
                on_block(&block);
            },
            err_fn,
            None,
        ),
        cpal::SampleFormat::U16 => device.build_input_stream(
            config,
            move |data: &[u16], _: &cpal::InputCallbackInfo| {
                let block: Vec<f32> = data.iter().map(|&v| (v as f32 / 32768.0) - 1.0).collect();
                on_block(&block);
            },
            err_fn,
            None,
        ),
        other => return Err(format!("unsupported input sample format: {other:?}")),
    };
    build.map_err(|e| format!("build input stream: {e}"))
}

/// A live input-monitoring stream that keeps `InputLevel` updated without
/// recording (sprint 572), so an armed singer can check their mic before a take.
/// At most one runs at a time; `start_recording` stops it first (and the capture
/// stream then feeds the same `InputLevel`) so the device is never double-opened.
pub struct InputMeter {
    level: Arc<InputLevel>,
    active: Mutex<Option<MeterHandle>>,
}

struct MeterHandle {
    stop: Arc<AtomicBool>,
    join: JoinHandle<()>,
    device_name: Option<String>,
    sample_rate: u32,
    channels: u16,
}

impl Default for InputMeter {
    fn default() -> Self {
        Self {
            level: Arc::new(InputLevel::default()),
            active: Mutex::new(None),
        }
    }
}

impl InputMeter {
    /// The shared level, cloned into the recording stream so a take keeps the
    /// meter alive without opening the device twice.
    pub fn shared_level(&self) -> Arc<InputLevel> {
        self.level.clone()
    }

    /// Current input peak (linear), polled by the frontend meter.
    pub fn level(&self) -> f32 {
        self.level.load()
    }

    /// Stop the monitoring stream (if any) and reset the level to silence.
    pub fn stop(&self) {
        if let Ok(mut guard) = self.active.lock() {
            if let Some(h) = guard.take() {
                h.stop.store(true, Ordering::Relaxed);
                let _ = h.join.join();
            }
        }
        self.level.reset();
    }

    /// Open a monitoring stream on `device_name` (or the default). Re-opening the
    /// same device that's already monitoring is a no-op that returns its format.
    pub fn start(
        &self,
        device_name: Option<String>,
        monitor: Arc<MonitorBus>,
    ) -> Result<RecordInfo, String> {
        let mut guard = self.active.lock().map_err(|e| format!("meter lock: {e}"))?;
        if let Some(h) = guard.as_ref() {
            if h.device_name == device_name {
                // Same device already monitoring — still refresh the rate in
                // case the monitor bus was recreated; feeding is gated by the
                // toggle anyway.
                monitor.set_input_rate(h.sample_rate);
                return Ok(RecordInfo {
                    sample_rate: h.sample_rate,
                    channels: h.channels,
                });
            }
            // Switching devices: tear the old stream down first.
            let h = guard.take().unwrap();
            h.stop.store(true, Ordering::Relaxed);
            let _ = h.join.join();
        }
        self.level.reset();

        let host = cpal::default_host();
        let device = open_input_device(&host, device_name.as_deref())?;
        let (config, format, sample_rate, channels) = device_config(&device)?;

        // Match the monitor consumer's resampler to this stream's rate; the ring
        // feed is gated by the user's monitor toggle inside `write_input`.
        monitor.set_input_rate(sample_rate);

        let stop = Arc::new(AtomicBool::new(false));
        let (ready_tx, ready_rx) = mpsc::channel::<Result<(), String>>();
        let thread_stop = stop.clone();
        let level = self.level.clone();
        let cb_monitor = monitor.clone();

        let join = std::thread::spawn(move || {
            let on_block = move |block: &[f32]| {
                level.observe_block(block);
                cb_monitor.write_input(block, channels);
            };
            let stream = match build_input_stream_with(&device, &config, format, on_block) {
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
            while !thread_stop.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_millis(20));
            }
            crate::audio_device::close_stream(stream);
        });

        match ready_rx.recv() {
            Ok(Ok(())) => {}
            Ok(Err(e)) => {
                let _ = join.join();
                return Err(e);
            }
            Err(_) => {
                let _ = join.join();
                return Err("meter thread exited before signalling readiness".to_string());
            }
        }

        *guard = Some(MeterHandle {
            stop,
            join,
            device_name,
            sample_rate,
            channels,
        });
        Ok(RecordInfo {
            sample_rate,
            channels,
        })
    }
}

static RECORDING_ID: AtomicU64 = AtomicU64::new(0);

/// A collision-resistant, sortable identity for a fresh recording. Millisecond
/// wall time keeps Finder listings useful; the process-local counter prevents
/// two takes started in the same tick from selecting the same file.
fn recording_stem() -> String {
    let millis = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let id = RECORDING_ID.fetch_add(1, Ordering::Relaxed);
    format!("recording-{millis}-{id}")
}

fn recording_filename() -> String {
    format!("{}.wav", recording_stem())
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

        let loaded =
            lovelace::audio::sample::SampleData::load_wav(&path).expect("load recorded wav");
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

    /// Checkpoints remain independently readable and stitch in chronological
    /// order with the final uncheckpointed tail. This is the hardware-free
    /// evidence for both normal Stop and crash promotion.
    #[test]
    fn valid_checkpoint_segments_stitch_into_one_take() {
        let sr = 48_000;
        let ch = 2;
        let dir = std::env::temp_dir().join(format!(
            "lovelace_rec_segments_{}_{}",
            std::process::id(),
            RECORDING_ID.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let first = dir.join("first.wav");
        let second = dir.join("second.wav");
        let output = dir.join("joined.wav");
        let first_samples = vec![0.1, -0.1, 0.2, -0.2];
        let second_samples = vec![0.3, -0.3, 0.4, -0.4];
        let tail = vec![0.5, -0.5];
        write_synced_wav(&first, &first_samples, sr, ch).unwrap();
        write_synced_wav(&second, &second_samples, sr, ch).unwrap();

        stitch_segments(&output, &[first.clone(), second.clone()], &tail, sr, ch).unwrap();

        // Every checkpoint is useful alone; the promoted take is their exact
        // ordered prefix plus the live tail (within 16-bit PCM quantization).
        let segment = lovelace::audio::sample::SampleData::load_wav(&first).unwrap();
        assert_eq!(segment.length_samples, 2);
        let joined = lovelace::audio::sample::SampleData::load_wav(&output).unwrap();
        assert_eq!(joined.channels, 2);
        assert_eq!(joined.sample_rate, sr);
        assert_eq!(joined.length_samples, 5);
        let expected = [first_samples, second_samples, tail].concat();
        for (actual, expected) in joined.buffer.iter().zip(expected) {
            assert!((actual - expected).abs() < 0.0001);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn draining_a_checkpoint_trims_count_in_and_leaves_no_growing_buffer() {
        let samples = Arc::new(Mutex::new(vec![9.0, 9.0, 0.1, 0.2, 0.3, 0.4]));
        let mut active = Active {
            stop: Arc::new(AtomicBool::new(false)),
            samples: samples.clone(),
            join: None,
            sample_rate: 48_000,
            channels: 2,
            start_beat: 4.0,
            pad_remaining: 0,
            latency_ms: 0.0,
            trim_remaining: 2,
            take_stem: "test".into(),
            checkpoint_sequence: 0,
            checkpointed_samples: 0,
            checkpoint_paths: Vec::new(),
        };

        assert_eq!(
            take_pending_samples(&mut active).unwrap(),
            vec![0.1, 0.2, 0.3, 0.4]
        );
        assert!(samples.lock().unwrap().is_empty());
        assert_eq!(active.trim_remaining, 0);
    }

    struct FakeInput {
        latency_ms: f64,
    }

    impl ReportsLatency for FakeInput {
        fn input_latency_ms(&self) -> Option<f64> {
            Some(self.latency_ms)
        }
    }

    /// Records a mono take at 48 kHz after a count-in of `count_in` seconds.
    /// The player claps on the beat they hear, and the clap reaches the take
    /// `heard_after_ms` after the end of the count-in. Returns the take and
    /// what the recorder reported.
    fn take_with_a_clap(count_in: f64, latency: RecordLatency, heard_after_ms: f64, tag: &str) -> (Vec<f32>, RecordResult) {
        let rate = 48_000;
        let samples = Arc::new(Mutex::new(Vec::new()));
        let recorder = Recorder::default();
        *recorder.active.lock().unwrap() =
            Some(Active::new(4.0, count_in, latency, rate, 1, samples.clone(), Arc::new(AtomicBool::new(false)), None));
        let clap = ((count_in + heard_after_ms / 1000.0) * rate as f64).round() as usize;
        let mut captured = vec![0.0f32; rate as usize * 2];
        captured[clap] = 0.9;
        *samples.lock().unwrap() = captured;
        let dir = std::env::temp_dir().join(format!("lovelace-latency-{tag}-{}", std::process::id()));
        let result = recorder.stop(&dir).unwrap();
        let take = lovelace::audio::sample::SampleData::load_wav(std::path::Path::new(&result.path)).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        (take.buffer.to_vec(), result)
    }

    fn first_sound(take: &[f32]) -> usize {
        take.iter().position(|s| s.abs() > 0.5).expect("the clap is in the take")
    }

    #[test]
    fn a_take_lands_on_the_beat_after_the_reported_latency_and_the_record_offset() {
        let latency = RecordLatency::of(&FakeInput { latency_ms: 6.0 }, Some(10.0), 2.0);
        let (take, result) = take_with_a_clap(0.5, latency, 18.0, "known");
        assert_eq!(first_sound(&take), 0);
        assert_eq!(result.latency_hint_ms, 18.0);
        assert_eq!(result.start_beat, 4.0);
    }

    #[test]
    fn a_negative_record_offset_moves_the_take_later() {
        let latency = RecordLatency { output_ms: None, input_ms: None, offset_ms: -100.0 };
        // Without a count-in, the clap comes as the take starts.
        let (take, _) = take_with_a_clap(0.0, latency, 0.0, "negative");
        assert_eq!(first_sound(&take), 4_800, "the clap sits 100 ms into the take");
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

    /// Device-name fallback order (sprint 572): requested-if-present, else the
    /// host default, else the first available, else nothing.
    #[test]
    fn resolve_device_name_fallback_order() {
        let avail = vec![
            "Built-in Microphone".to_string(),
            "USB Audio".to_string(),
            "Aggregate".to_string(),
        ];
        let default = Some("Built-in Microphone");

        // Requested device exists → use it (even when it isn't the default).
        assert_eq!(
            resolve_device_name(Some("USB Audio"), &avail, default).as_deref(),
            Some("USB Audio")
        );
        // Requested device gone (unplugged) → fall back to the default.
        assert_eq!(
            resolve_device_name(Some("Ghost Mic"), &avail, default).as_deref(),
            Some("Built-in Microphone")
        );
        // No request → default.
        assert_eq!(
            resolve_device_name(None, &avail, default).as_deref(),
            Some("Built-in Microphone")
        );
        // Default itself missing from the list → first available.
        assert_eq!(
            resolve_device_name(Some("Ghost Mic"), &avail, Some("Also Gone")).as_deref(),
            Some("Built-in Microphone")
        );
        // No devices at all → None.
        assert_eq!(resolve_device_name(Some("Anything"), &[], None), None);
    }

    /// `InputLevel` reports the block peak (max |sample|) and resets to silence.
    #[test]
    fn input_level_tracks_block_peak() {
        let lvl = InputLevel::default();
        assert_eq!(lvl.load(), 0.0);
        lvl.observe_block(&[0.1, -0.7, 0.3, 0.2]);
        assert!(
            (lvl.load() - 0.7).abs() < 1e-6,
            "peak should be 0.7, got {}",
            lvl.load()
        );
        // A quieter block overwrites (frontend owns the decay, not the backend).
        lvl.observe_block(&[0.05, -0.05]);
        assert!((lvl.load() - 0.05).abs() < 1e-6, "got {}", lvl.load());
        lvl.reset();
        assert_eq!(lvl.load(), 0.0);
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

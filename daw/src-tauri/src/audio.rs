use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU8, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use serde::Serialize;
use tauri::{AppHandle, Emitter};

use crate::monitor::{MonitorBus, MonitorReader};

const STATE_STOPPED: u8 = 0;
const STATE_PAUSED: u8 = 1;
const STATE_PLAYING: u8 = 2;

const POSITION_HZ: u64 = 30;
const POSITION_INTERVAL_MS: u64 = 1000 / POSITION_HZ;

pub const SAMPLE_RATE: u32 = 44_100;
pub const CHANNELS: u16 = 2;

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum PlayState {
    Stopped,
    Paused,
    Playing,
}

impl From<u8> for PlayState {
    fn from(v: u8) -> Self {
        match v {
            STATE_PAUSED => PlayState::Paused,
            STATE_PLAYING => PlayState::Playing,
            _ => PlayState::Stopped,
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct StateEvent {
    pub state: PlayState,
    pub position_samples: usize,
    pub total_samples: usize,
    pub sample_rate: u32,
    pub channels: u32,
}

/// Output level (peak, linear 0..1) for the L/R channels, with VU-style decay.
#[derive(Clone, Copy, Debug, Serialize)]
pub struct LevelEvent {
    pub l: f32,
    pub r: f32,
}

/// Per-callback decay applied to the held peak so the meter falls back smoothly.
const LEVEL_DECAY: f32 = 0.82;

struct Shared {
    buffer: Mutex<Option<Arc<Vec<f32>>>>,
    cursor: AtomicUsize,
    state: AtomicU8,
    sample_rate: AtomicU32,
    channels: AtomicU32,
    /// When set, playback wraps from `loop_end` back to `loop_start` instead of
    /// stopping. Offsets are interleaved-sample indices into `buffer`.
    loop_enabled: AtomicBool,
    loop_start: AtomicUsize,
    loop_end: AtomicUsize,
    /// Held output peak per channel (f32 bits), updated by the audio callback.
    level_l: AtomicU32,
    level_r: AtomicU32,
}

impl Default for Shared {
    fn default() -> Self {
        Self {
            buffer: Mutex::new(None),
            cursor: AtomicUsize::new(0),
            state: AtomicU8::new(STATE_STOPPED),
            sample_rate: AtomicU32::new(SAMPLE_RATE),
            channels: AtomicU32::new(CHANNELS as u32),
            loop_enabled: AtomicBool::new(false),
            loop_start: AtomicUsize::new(0),
            loop_end: AtomicUsize::new(0),
            level_l: AtomicU32::new(0),
            level_r: AtomicU32::new(0),
        }
    }
}

enum Cmd {
    LoadAndPlay {
        buffer: Arc<Vec<f32>>,
        sample_rate: u32,
        channels: u16,
    },
    Resume,
    Pause,
    Stop,
    Seek(usize),
    SetLoop {
        enabled: bool,
        start: usize,
        end: usize,
    },
}

pub struct AudioEngine {
    cmd: Mutex<Sender<Cmd>>,
}

impl AudioEngine {
    pub fn new(app: AppHandle, monitor: Arc<MonitorBus>) -> Result<Self, String> {
        let shared = Arc::new(Shared::default());
        let (tx, rx) = mpsc::channel::<Cmd>();

        let ctrl_shared = shared.clone();
        let ctrl_app = app.clone();
        std::thread::spawn(move || {
            if let Err(e) = audio_control_loop(rx, ctrl_shared, ctrl_app.clone(), monitor) {
                let _ = ctrl_app.emit("transport://error", e);
            }
        });

        let pos_app = app.clone();
        std::thread::spawn(move || {
            position_loop(shared, pos_app);
        });

        Ok(Self {
            cmd: Mutex::new(tx),
        })
    }

    fn send(&self, cmd: Cmd) -> Result<(), String> {
        self.cmd
            .lock()
            .map_err(|e| format!("cmd lock: {e}"))?
            .send(cmd)
            .map_err(|e| format!("cmd send: {e}"))
    }

    pub fn load_and_play(
        &self,
        samples: Vec<f32>,
        sample_rate: u32,
        channels: u16,
    ) -> Result<(), String> {
        self.send(Cmd::LoadAndPlay {
            buffer: Arc::new(samples),
            sample_rate,
            channels,
        })
    }

    pub fn resume(&self) -> Result<(), String> {
        self.send(Cmd::Resume)
    }

    pub fn pause(&self) -> Result<(), String> {
        self.send(Cmd::Pause)
    }

    pub fn stop(&self) -> Result<(), String> {
        self.send(Cmd::Stop)
    }

    pub fn seek(&self, samples: usize) -> Result<(), String> {
        self.send(Cmd::Seek(samples))
    }

    /// Set (or clear) the playback loop region. `start`/`end` are interleaved
    /// sample offsets; an empty or inverted region is treated as disabled.
    pub fn set_loop(&self, enabled: bool, start: usize, end: usize) -> Result<(), String> {
        self.send(Cmd::SetLoop {
            enabled,
            start,
            end,
        })
    }
}

fn audio_control_loop(
    rx: mpsc::Receiver<Cmd>,
    shared: Arc<Shared>,
    app: AppHandle,
    monitor: Arc<MonitorBus>,
) -> Result<(), String> {
    let host = cpal::default_host();
    let device = host
        .default_output_device()
        .ok_or_else(|| "no audio output device".to_string())?;

    let config = cpal::StreamConfig {
        channels: CHANNELS,
        sample_rate: cpal::SampleRate(SAMPLE_RATE),
        buffer_size: cpal::BufferSize::Default,
    };

    let cb_shared = shared.clone();
    // The monitor reader (resampler state) is owned by this one output callback.
    // It mixes the live input into `data` on top of whatever playback wrote —
    // so monitoring is audible even with the transport stopped (sprint 575).
    let mut monitor_reader = MonitorReader::new(monitor, SAMPLE_RATE);
    let stream = device
        .build_output_stream(
            &config,
            move |data: &mut [f32], _: &cpal::OutputCallbackInfo| {
                audio_callback(&cb_shared, data);
                monitor_reader.mix_into(data, CHANNELS as usize);
            },
            |err| eprintln!("cpal stream error: {err}"),
            None,
        )
        .map_err(|e| format!("cpal stream build: {e}"))?;

    stream
        .play()
        .map_err(|e| format!("cpal stream play: {e}"))?;

    emit_state(&app, &shared);

    while let Ok(cmd) = rx.recv() {
        match cmd {
            Cmd::LoadAndPlay {
                buffer,
                sample_rate,
                channels,
            } => {
                let new_len = buffer.len();
                *shared.buffer.lock().unwrap() = Some(buffer);
                // Keep playing from wherever the cursor was, clamped to the new
                // buffer — so re-rendering after an edit, or after a
                // seek-while-stopped, resumes at the same musical position
                // rather than jumping back to the top.
                let cur = shared.cursor.load(Ordering::Acquire).min(new_len);
                shared.cursor.store(cur, Ordering::Release);
                shared.sample_rate.store(sample_rate, Ordering::Release);
                shared.channels.store(channels as u32, Ordering::Release);
                shared.state.store(STATE_PLAYING, Ordering::Release);
                emit_state(&app, &shared);
            }
            Cmd::Resume => {
                let has_buf = shared.buffer.lock().unwrap().is_some();
                if has_buf && shared.state.load(Ordering::Acquire) != STATE_PLAYING {
                    shared.state.store(STATE_PLAYING, Ordering::Release);
                    emit_state(&app, &shared);
                }
            }
            Cmd::Pause => {
                if shared.state.load(Ordering::Acquire) == STATE_PLAYING {
                    shared.state.store(STATE_PAUSED, Ordering::Release);
                    emit_state(&app, &shared);
                }
            }
            Cmd::Stop => {
                shared.state.store(STATE_STOPPED, Ordering::Release);
                shared.cursor.store(0, Ordering::Release);
                emit_state(&app, &shared);
            }
            Cmd::Seek(pos) => {
                // If a buffer is loaded, clamp into it; if not (seeking before
                // the first play), remember the raw position — LoadAndPlay will
                // clamp it once a buffer exists.
                let clamped = match shared
                    .buffer
                    .lock()
                    .ok()
                    .and_then(|g| g.as_ref().map(|b| b.len()))
                {
                    Some(len) => pos.min(len),
                    None => pos,
                };
                shared.cursor.store(clamped, Ordering::Release);
                emit_state(&app, &shared);
            }
            Cmd::SetLoop {
                enabled,
                start,
                end,
            } => {
                shared.loop_start.store(start, Ordering::Release);
                shared.loop_end.store(end, Ordering::Release);
                shared.loop_enabled.store(enabled, Ordering::Release);
            }
        }
    }
    drop(stream);
    Ok(())
}

/// Read the held peak, multiply by `LEVEL_DECAY`, raise it to `block_peak`, and
/// store it back. Done once per callback per channel so the meter falls smoothly.
#[inline]
fn update_level(slot: &AtomicU32, block_peak: f32) {
    let prev = f32::from_bits(slot.load(Ordering::Relaxed));
    let next = (prev * LEVEL_DECAY).max(block_peak).min(2.0);
    slot.store(next.to_bits(), Ordering::Relaxed);
}

fn audio_callback(shared: &Shared, data: &mut [f32]) {
    if shared.state.load(Ordering::Acquire) != STATE_PLAYING {
        data.fill(0.0);
        // Keep the meter decaying toward zero while stopped/paused.
        update_level(&shared.level_l, 0.0);
        update_level(&shared.level_r, 0.0);
        return;
    }

    let buffer = {
        let guard = match shared.buffer.try_lock() {
            Ok(g) => g,
            Err(_) => {
                data.fill(0.0);
                return;
            }
        };
        match &*guard {
            Some(b) => b.clone(),
            None => {
                drop(guard);
                data.fill(0.0);
                return;
            }
        }
    };

    let mut cur = shared.cursor.load(Ordering::Acquire);
    let total = buffer.len();

    // Loop region (interleaved-sample offsets), clamped to the rendered buffer.
    // An empty or inverted region disables looping.
    let loop_start = shared.loop_start.load(Ordering::Acquire).min(total);
    let loop_end = shared.loop_end.load(Ordering::Acquire).min(total);
    let looping = shared.loop_enabled.load(Ordering::Acquire) && loop_end > loop_start;

    let mut idx = 0;
    let mut hit_end = false;
    while idx < data.len() {
        if looping && cur >= loop_end {
            cur = loop_start;
        }
        if cur < total {
            data[idx] = buffer[cur];
            cur += 1;
            idx += 1;
        } else {
            data[idx..].fill(0.0);
            shared.state.store(STATE_STOPPED, Ordering::Release);
            shared.cursor.store(0, Ordering::Release);
            hit_end = true;
            break;
        }
    }
    if !hit_end {
        shared.cursor.store(cur, Ordering::Release);
    }

    // Meter: block peak per channel (data is interleaved, CHANNELS == 2).
    let mut peak_l = 0.0_f32;
    let mut peak_r = 0.0_f32;
    for frame in data.chunks_exact(2) {
        peak_l = peak_l.max(frame[0].abs());
        peak_r = peak_r.max(frame[1].abs());
    }
    update_level(&shared.level_l, peak_l);
    update_level(&shared.level_r, peak_r);
}

fn position_loop(shared: Arc<Shared>, app: AppHandle) {
    let interval = Duration::from_millis(POSITION_INTERVAL_MS);
    let mut last_state = shared.state.load(Ordering::Relaxed);
    loop {
        std::thread::sleep(interval);
        let state = shared.state.load(Ordering::Relaxed);
        if state != last_state {
            emit_state(&app, &shared);
            last_state = state;
        }
        if state == STATE_PLAYING {
            let pos = shared.cursor.load(Ordering::Relaxed);
            let _ = app.emit("transport://position", pos);
            let _ = app.emit(
                "transport://level",
                LevelEvent {
                    l: f32::from_bits(shared.level_l.load(Ordering::Relaxed)),
                    r: f32::from_bits(shared.level_r.load(Ordering::Relaxed)),
                },
            );
        }
    }
}

fn emit_state(app: &AppHandle, shared: &Shared) {
    let pos = shared.cursor.load(Ordering::Relaxed);
    let total = shared
        .buffer
        .lock()
        .ok()
        .and_then(|g| g.as_ref().map(|b| b.len()))
        .unwrap_or(0);
    let payload = StateEvent {
        state: shared.state.load(Ordering::Relaxed).into(),
        position_samples: pos,
        total_samples: total,
        sample_rate: shared.sample_rate.load(Ordering::Relaxed),
        channels: shared.channels.load(Ordering::Relaxed),
    };
    let _ = app.emit("transport://state", payload);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn playing_shared(buffer: Vec<f32>) -> Shared {
        let s = Shared::default();
        *s.buffer.lock().unwrap() = Some(Arc::new(buffer));
        s.state.store(STATE_PLAYING, Ordering::Release);
        s
    }

    #[test]
    fn callback_without_loop_plays_through_then_stops() {
        let s = playing_shared(vec![1.0, 2.0, 3.0, 4.0]);
        let mut out = [9.0f32; 6];
        audio_callback(&s, &mut out);
        assert_eq!(out, [1.0, 2.0, 3.0, 4.0, 0.0, 0.0]);
        assert_eq!(s.state.load(Ordering::Acquire), STATE_STOPPED);
        assert_eq!(s.cursor.load(Ordering::Acquire), 0);
    }

    #[test]
    fn callback_loops_within_region() {
        // Loop region covers samples 2..6; ask for 10 samples starting at 0.
        let s = playing_shared(vec![0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0]);
        s.loop_start.store(2, Ordering::Release);
        s.loop_end.store(6, Ordering::Release);
        s.loop_enabled.store(true, Ordering::Release);
        let mut out = [0.0f32; 10];
        audio_callback(&s, &mut out);
        assert_eq!(out, [0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 2.0, 3.0, 4.0, 5.0]);
        assert_eq!(s.state.load(Ordering::Acquire), STATE_PLAYING);
        assert_eq!(s.cursor.load(Ordering::Acquire), 6);
        // Next block keeps looping.
        let mut out2 = [0.0f32; 4];
        audio_callback(&s, &mut out2);
        assert_eq!(out2, [2.0, 3.0, 4.0, 5.0]);
    }

    #[test]
    fn callback_ignores_empty_loop_region() {
        let s = playing_shared(vec![0.0, 1.0, 2.0, 3.0]);
        s.loop_start.store(2, Ordering::Release);
        s.loop_end.store(2, Ordering::Release); // empty
        s.loop_enabled.store(true, Ordering::Release);
        let mut out = [0.0f32; 6];
        audio_callback(&s, &mut out);
        assert_eq!(out, [0.0, 1.0, 2.0, 3.0, 0.0, 0.0]);
        assert_eq!(s.state.load(Ordering::Acquire), STATE_STOPPED);
    }

    #[test]
    fn callback_clamps_loop_end_to_buffer() {
        let s = playing_shared(vec![0.0, 1.0, 2.0, 3.0]);
        s.loop_start.store(1, Ordering::Release);
        s.loop_end.store(999, Ordering::Release); // past the buffer
        s.loop_enabled.store(true, Ordering::Release);
        let mut out = [0.0f32; 8];
        audio_callback(&s, &mut out);
        assert_eq!(out, [0.0, 1.0, 2.0, 3.0, 1.0, 2.0, 3.0, 1.0]);
        assert_eq!(s.state.load(Ordering::Acquire), STATE_PLAYING);
    }

    #[test]
    fn callback_loop_disabled_falls_through() {
        let s = playing_shared(vec![0.0, 1.0, 2.0, 3.0]);
        s.loop_start.store(1, Ordering::Release);
        s.loop_end.store(3, Ordering::Release);
        s.loop_enabled.store(false, Ordering::Release); // region set but off
        let mut out = [0.0f32; 6];
        audio_callback(&s, &mut out);
        assert_eq!(out, [0.0, 1.0, 2.0, 3.0, 0.0, 0.0]);
        assert_eq!(s.state.load(Ordering::Acquire), STATE_STOPPED);
    }
}

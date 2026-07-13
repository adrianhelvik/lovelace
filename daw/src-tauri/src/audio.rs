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

/// Length of the equal-power crossfade applied when hot-swapping the playing
/// buffer, in frames. ~5 ms at 44.1 kHz — long enough to mask a discontinuity at
/// the swap point, short enough to be musically inaudible.
const XFADE_FRAMES: usize = 220;

/// A buffer waiting to be hot-swapped into playback. Produced by the control
/// thread (`Cmd::SwapBuffer`) and consumed by the audio callback, which
/// crossfades from the currently-playing buffer into this one over `XFADE_FRAMES`
/// then commits it as the live buffer. `cursor`/`faded` are advanced in place by
/// the callback across however many callbacks the fade spans.
struct PendingSwap {
    buffer: Arc<Vec<f32>>,
    /// Read position (interleaved) into `buffer`; kept in the same absolute
    /// sample coordinates as the old buffer so the musical position is preserved.
    cursor: usize,
    /// Interleaved samples of the crossfade completed so far.
    faded: usize,
    sample_rate: u32,
    channels: u32,
}

struct Shared {
    buffer: Mutex<Option<Arc<Vec<f32>>>>,
    /// A buffer queued for a seamless crossfaded hot-swap during playback.
    pending: Mutex<Option<PendingSwap>>,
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
            pending: Mutex::new(None),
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
    /// Replace the playing buffer without interrupting playback: the audio
    /// callback crossfades from the old buffer into `buffer` at the current
    /// playhead, preserving position and loop region. Falls back to a plain load
    /// when nothing is currently playing.
    SwapBuffer {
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

    /// Seamlessly swap the playing buffer (see [`Cmd::SwapBuffer`]). The new
    /// buffer must share absolute sample coordinates with the old one (same
    /// tempo, both rendered from t=0) so the playhead maps by identity.
    pub fn swap_buffer(
        &self,
        samples: Vec<f32>,
        sample_rate: u32,
        channels: u16,
    ) -> Result<(), String> {
        self.send(Cmd::SwapBuffer {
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
            Cmd::SwapBuffer {
                buffer,
                sample_rate,
                channels,
            } => {
                let new_len = buffer.len();
                let playing = shared.state.load(Ordering::Acquire) == STATE_PLAYING;
                let has_old = shared.buffer.lock().unwrap().is_some();
                if playing && has_old {
                    // Queue a crossfaded hot-swap. The new buffer shares absolute
                    // sample coordinates with the old one (both rendered from t=0
                    // at the same tempo), so the playhead maps by identity —
                    // clamped in case the new buffer is a shorter loop-window
                    // render. Frame-align so L/R stay paired.
                    let ch = (channels as usize).max(1);
                    let cur = shared.cursor.load(Ordering::Acquire).min(new_len);
                    let cur = (cur / ch) * ch;
                    *shared.pending.lock().unwrap() = Some(PendingSwap {
                        buffer,
                        cursor: cur,
                        faded: 0,
                        sample_rate,
                        channels: channels as u32,
                    });
                } else {
                    // Not playing (or nothing loaded yet) — no fade needed; behave
                    // like LoadAndPlay but without forcing the state to Playing.
                    *shared.buffer.lock().unwrap() = Some(buffer);
                    let cur = shared.cursor.load(Ordering::Acquire).min(new_len);
                    shared.cursor.store(cur, Ordering::Release);
                    shared.sample_rate.store(sample_rate, Ordering::Release);
                    shared.channels.store(channels as u32, Ordering::Release);
                    *shared.pending.lock().unwrap() = None;
                }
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

    // Loop region (interleaved-sample offsets). Raw values; each buffer clamps
    // to its own length when read (the swap-in buffer may be a shorter
    // loop-window render). An empty or inverted region disables looping.
    let loop_start_raw = shared.loop_start.load(Ordering::Acquire);
    let loop_end_raw = shared.loop_end.load(Ordering::Acquire);
    let loop_enabled = shared.loop_enabled.load(Ordering::Acquire);

    let loop_start = loop_start_raw.min(total);
    let loop_end = loop_end_raw.min(total);
    let looping = loop_enabled && loop_end > loop_start;

    // Fast path: no pending swap. Play the current buffer, honouring the loop.
    let mut pending_guard = shared.pending.try_lock().ok();
    let pending_active = pending_guard
        .as_ref()
        .map(|g| g.is_some())
        .unwrap_or(false);

    if !pending_active {
        drop(pending_guard);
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
    } else {
        // Crossfade path: equal-power fade from `buffer` (old) into the pending
        // buffer (new), both advancing through the same loop region, until
        // `XFADE_FRAMES` frames have blended; then commit the new buffer.
        let pend = pending_guard.as_mut().unwrap().as_mut().unwrap();
        let new_buf = pend.buffer.clone();
        let new_total = new_buf.len();
        let new_loop_start = loop_start_raw.min(new_total);
        let new_loop_end = loop_end_raw.min(new_total);
        let new_looping = loop_enabled && new_loop_end > new_loop_start;
        let xfade_len = XFADE_FRAMES * (shared.channels.load(Ordering::Acquire).max(1) as usize);

        let mut idx = 0;
        while idx < data.len() {
            // Old sample (silence once past its end — a shorter old buffer just
            // fades out from silence, still click-free).
            if looping && cur >= loop_end {
                cur = loop_start;
            }
            let old_s = if cur < total {
                let v = buffer[cur];
                cur += 1;
                v
            } else {
                0.0
            };
            // New sample.
            if new_looping && pend.cursor >= new_loop_end {
                pend.cursor = new_loop_start;
            }
            let new_s = if pend.cursor < new_total {
                let v = new_buf[pend.cursor];
                pend.cursor += 1;
                v
            } else {
                0.0
            };

            if pend.faded < xfade_len {
                let t = pend.faded as f32 / xfade_len as f32;
                // Equal-power (constant-energy) crossfade.
                let (g_old, g_new) = (
                    (t * std::f32::consts::FRAC_PI_2).cos(),
                    (t * std::f32::consts::FRAC_PI_2).sin(),
                );
                data[idx] = old_s * g_old + new_s * g_new;
                pend.faded += 1;
            } else {
                data[idx] = new_s;
            }
            idx += 1;
        }

        // Commit once the fade is complete: the new buffer becomes the live one
        // and the cursor follows the new-buffer read position. If the buffer lock
        // is momentarily contended, keep the pending state and retry next
        // callback (the fade is done, so we're already playing the new buffer at
        // full gain — no audible glitch from the retry).
        if pend.faded >= xfade_len {
            if let Ok(mut b) = shared.buffer.try_lock() {
                *b = Some(new_buf);
                shared.cursor.store(pend.cursor, Ordering::Release);
                shared.sample_rate.store(pend.sample_rate, Ordering::Release);
                shared.channels.store(pend.channels, Ordering::Release);
                **pending_guard.as_mut().unwrap() = None;
            } else {
                shared.cursor.store(pend.cursor, Ordering::Release);
            }
        } else {
            // Mid-fade: remember where the new-buffer read head is for next block.
            shared.cursor.store(cur, Ordering::Release);
        }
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

    fn queue_swap(s: &Shared, buffer: Vec<f32>) {
        let cur = s.cursor.load(Ordering::Acquire);
        *s.pending.lock().unwrap() = Some(PendingSwap {
            buffer: Arc::new(buffer),
            cursor: cur,
            faded: 0,
            sample_rate: SAMPLE_RATE,
            channels: 1, // mono test buffers: one sample == one "frame"
        });
    }

    #[test]
    fn swap_preserves_position_and_commits_after_crossfade() {
        // Old buffer: all 1.0. New buffer: all -1.0. Both long enough that the
        // whole crossfade happens within one callback (XFADE_FRAMES frames).
        let n = XFADE_FRAMES + 100;
        let s = playing_shared(vec![1.0; n]);
        s.channels.store(1, Ordering::Release); // mono test buffers
        // Advance a bit so we can assert the position is preserved across swap.
        s.cursor.store(10, Ordering::Release);
        queue_swap(&s, vec![-1.0; n]);

        let mut out = vec![0.0f32; XFADE_FRAMES + 20];
        audio_callback(&s, &mut out);

        // First sample is essentially all old (g_new≈0), last samples all new.
        assert!((out[0] - 1.0).abs() < 1e-3, "fade should start on the old buffer");
        assert!(
            (out[XFADE_FRAMES + 10] - (-1.0)).abs() < 1e-6,
            "past the fade we should be fully on the new buffer"
        );

        // Equal-power invariant: at every step g_old^2 + g_new^2 == 1, and since
        // old==+1 and new==-1 the magnitude never exceeds 1 — i.e. no sample
        // jumps outside the crossfade envelope (no click/pop).
        for (i, &v) in out.iter().enumerate() {
            assert!(v.abs() <= 1.0 + 1e-6, "sample {i} = {v} exceeded envelope");
        }

        // The pending swap committed: the live buffer is now the new one and the
        // cursor advanced by exactly the block length from the preserved start.
        assert!(s.pending.lock().unwrap().is_none(), "swap should have committed");
        assert_eq!(s.cursor.load(Ordering::Acquire), 10 + out.len());
        assert_eq!(s.buffer.lock().unwrap().as_ref().unwrap()[0], -1.0);
        assert_eq!(s.state.load(Ordering::Acquire), STATE_PLAYING);
    }

    #[test]
    fn swap_is_continuous_no_discontinuity() {
        // Identical old and new buffers (a param-only re-render). The crossfade
        // of two identical signals must reproduce the signal exactly (equal-power
        // gains of a constant sum to that constant only approximately, so use a
        // constant signal where cos+sin scaling is checked against magnitude).
        let n = XFADE_FRAMES + 50;
        // Use a ramp so any positional jump would show as a step > 1 between
        // consecutive output samples.
        let ramp: Vec<f32> = (0..n).map(|i| (i as f32) / n as f32).collect();
        let s = playing_shared(ramp.clone());
        queue_swap(&s, ramp.clone());

        let mut out = vec![0.0f32; n];
        audio_callback(&s, &mut out);

        // Consecutive-sample delta stays tiny (the ramp step is 1/n) — no jump.
        let step = 1.0 / n as f32;
        for w in out.windows(2) {
            assert!(
                (w[1] - w[0]).abs() < step * 3.0,
                "unexpected discontinuity between {} and {}",
                w[0],
                w[1]
            );
        }
    }

    #[test]
    fn swap_preserves_loop_region_across_fade() {
        // Loop region 2..6. Queue a swap; after commit the loop must still wrap
        // at the same offsets (they are absolute, shared between buffers).
        let s = playing_shared(vec![0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0]);
        s.loop_start.store(2, Ordering::Release);
        s.loop_end.store(6, Ordering::Release);
        s.loop_enabled.store(true, Ordering::Release);
        s.channels.store(1, Ordering::Release);
        // New buffer identical values so we can read positions directly.
        queue_swap(&s, vec![0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0]);

        // Pull enough to force at least one wrap through the loop end.
        let mut out = vec![0.0f32; 12];
        audio_callback(&s, &mut out);

        // The loop offsets are unchanged.
        assert_eq!(s.loop_start.load(Ordering::Acquire), 2);
        assert_eq!(s.loop_end.load(Ordering::Acquire), 6);
        // Still playing (looping never falls off the end).
        assert_eq!(s.state.load(Ordering::Acquire), STATE_PLAYING);
        // Cursor stays within the loop region after wrapping.
        let cur = s.cursor.load(Ordering::Acquire);
        assert!((2..6).contains(&cur), "cursor {cur} left the loop region");
    }

    #[test]
    fn swap_falls_back_to_load_when_stopped() {
        // Not playing: a swap should not leave a pending crossfade dangling for
        // the next play; the control-thread path handles that, but assert the
        // callback ignores a pending entry cleanly if one somehow exists while
        // stopped (defensive — state gate returns before touching pending).
        let s = Shared::default();
        *s.buffer.lock().unwrap() = Some(Arc::new(vec![1.0, 2.0]));
        s.state.store(STATE_STOPPED, Ordering::Release);
        queue_swap(&s, vec![9.0, 9.0]);
        let mut out = [7.0f32; 4];
        audio_callback(&s, &mut out);
        assert_eq!(out, [0.0; 4], "stopped output is silence");
        // Pending is untouched (still queued); commit only happens while playing.
        assert!(s.pending.lock().unwrap().is_some());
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

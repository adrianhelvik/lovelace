use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};

const PLAYBACK_HEADROOM: f32 = 0.98;

mod audition;
pub use audition::play_loop;

#[derive(Debug)]
pub enum PlaybackError {
    NoDevice,
    NoConfig,
    Stream(String),
    Build(String),
    Render(String),
}

impl std::fmt::Display for PlaybackError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PlaybackError::NoDevice => write!(f, "no audio output device found"),
            PlaybackError::NoConfig => write!(f, "no supported output config"),
            PlaybackError::Stream(e) => write!(f, "stream error: {e}"),
            PlaybackError::Build(e) => write!(f, "failed to build stream: {e}"),
            PlaybackError::Render(e) => write!(f, "failed to render loop: {e}"),
        }
    }
}

impl std::error::Error for PlaybackError {}

fn playback_gain(samples: &[f32]) -> f32 {
    let peak = samples
        .iter()
        .fold(0.0f32, |max, sample| max.max(sample.abs()));
    if peak > 1.0 {
        PLAYBACK_HEADROOM / peak
    } else {
        1.0
    }
}

fn prepare_playback_samples(samples: &[f32]) -> Arc<[f32]> {
    let gain = playback_gain(samples);
    if (gain - 1.0).abs() < f32::EPSILON {
        Arc::from(samples)
    } else {
        let scaled: Vec<f32> = samples.iter().map(|s| *s * gain).collect();
        Arc::from(scaled)
    }
}

fn scale_stream_sample(sample: f32) -> f32 {
    (sample * PLAYBACK_HEADROOM).clamp(-1.0, 1.0)
}

/// Play interleaved f32 samples to the default audio output device.
/// Blocks until all samples have been written.
pub fn play_samples(samples: &[f32], sample_rate: u32, channels: u16) -> Result<(), PlaybackError> {
    let host = cpal::default_host();
    let device = host.default_output_device().ok_or(PlaybackError::NoDevice)?;

    let config = cpal::StreamConfig {
        channels,
        sample_rate: cpal::SampleRate(sample_rate),
        buffer_size: cpal::BufferSize::Default,
    };

    let samples = prepare_playback_samples(samples);
    let pos = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let done = Arc::new(std::sync::atomic::AtomicBool::new(false));

    let samples_c = Arc::clone(&samples);
    let pos_c = Arc::clone(&pos);
    let done_c = Arc::clone(&done);

    let stream = device
        .build_output_stream(
            &config,
            move |data: &mut [f32], _: &cpal::OutputCallbackInfo| {
                let current = pos_c.load(std::sync::atomic::Ordering::Relaxed);
                let remaining = samples_c.len() - current;
                let to_write = data.len().min(remaining);

                data[..to_write].copy_from_slice(&samples_c[current..current + to_write]);
                // silence any leftover buffer space
                for s in &mut data[to_write..] {
                    *s = 0.0;
                }

                pos_c.store(current + to_write, std::sync::atomic::Ordering::Relaxed);
                if current + to_write >= samples_c.len() {
                    done_c.store(true, std::sync::atomic::Ordering::Relaxed);
                }
            },
            move |err| {
                eprintln!("audio stream error: {err}");
            },
            None,
        )
        .map_err(|e| PlaybackError::Build(e.to_string()))?;

    stream.play().map_err(|e| PlaybackError::Stream(e.to_string()))?;

    // Spin until all samples are consumed
    while !done.load(std::sync::atomic::Ordering::Relaxed) {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }

    // Small tail to let the OS buffer flush
    std::thread::sleep(std::time::Duration::from_millis(50));

    Ok(())
}

/// Play streamed interleaved blocks from `rx`.
///
/// The stream ends when the sender side is dropped and any buffered block data
/// has been consumed.
pub fn play_streamed_samples(
    rx: Receiver<Vec<f32>>,
    sample_rate: u32,
    channels: u16,
) -> Result<(), PlaybackError> {
    let host = cpal::default_host();
    let device = host.default_output_device().ok_or(PlaybackError::NoDevice)?;

    let config = cpal::StreamConfig {
        channels,
        sample_rate: cpal::SampleRate(sample_rate),
        buffer_size: cpal::BufferSize::Default,
    };

    struct StreamState {
        rx: Receiver<Vec<f32>>,
        current: Vec<f32>,
        pos: usize,
        disconnected: bool,
    }

    let state = Arc::new(std::sync::Mutex::new(StreamState {
        rx,
        current: Vec::new(),
        pos: 0,
        disconnected: false,
    }));
    let done = Arc::new(std::sync::atomic::AtomicBool::new(false));

    let state_c = Arc::clone(&state);
    let done_c = Arc::clone(&done);

    let stream = device
        .build_output_stream(
            &config,
            move |data: &mut [f32], _: &cpal::OutputCallbackInfo| {
                let mut state = match state_c.lock() {
                    Ok(state) => state,
                    Err(_) => {
                        data.fill(0.0);
                        done_c.store(true, std::sync::atomic::Ordering::Relaxed);
                        return;
                    }
                };

                for sample in data.iter_mut() {
                    if state.pos >= state.current.len() {
                        state.current.clear();
                        state.pos = 0;
                        if !state.disconnected {
                            match state.rx.try_recv() {
                                Ok(block) => state.current = block,
                                Err(TryRecvError::Empty) => {}
                                Err(TryRecvError::Disconnected) => state.disconnected = true,
                            }
                        }
                    }

                    if state.pos < state.current.len() {
                        *sample = scale_stream_sample(state.current[state.pos]);
                        state.pos += 1;
                    } else {
                        *sample = 0.0;
                    }
                }

                if state.disconnected && state.pos >= state.current.len() {
                    done_c.store(true, std::sync::atomic::Ordering::Relaxed);
                }
            },
            move |err| {
                eprintln!("audio stream error: {err}");
            },
            None,
        )
        .map_err(|e| PlaybackError::Build(e.to_string()))?;

    stream.play().map_err(|e| PlaybackError::Stream(e.to_string()))?;

    while !done.load(std::sync::atomic::Ordering::Relaxed) {
        std::thread::sleep(std::time::Duration::from_millis(5));
    }

    std::thread::sleep(std::time::Duration::from_millis(30));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_playback_gain_is_unity_when_within_range() {
        let samples = [0.2f32, -0.8, 0.99, -0.3];
        assert_eq!(playback_gain(&samples), 1.0);
    }

    #[test]
    fn test_playback_gain_applies_headroom_when_clipping() {
        let samples = [0.2f32, -2.0, 1.3];
        let gain = playback_gain(&samples);
        assert!((gain - 0.49).abs() < 1e-6, "expected gain 0.49, got {}", gain);
    }

    #[test]
    fn test_prepare_playback_samples_scales_to_headroom() {
        let samples = [0.5f32, -2.0, 1.3];
        let prepared = prepare_playback_samples(&samples);
        let peak = prepared
            .iter()
            .fold(0.0f32, |max, sample| max.max(sample.abs()));
        assert!(
            (peak - PLAYBACK_HEADROOM).abs() < 1e-6,
            "expected peak at headroom, got {}",
            peak
        );
    }

    #[test]
    fn test_scale_stream_sample_applies_headroom_and_clamp() {
        let clipped = scale_stream_sample(2.0);
        assert!((clipped - 1.0).abs() < 1e-6);

        let neg_clipped = scale_stream_sample(-2.0);
        assert!((neg_clipped + 1.0).abs() < 1e-6);

        let linear = scale_stream_sample(0.5);
        assert!((linear - 0.5 * PLAYBACK_HEADROOM).abs() < 1e-6);
    }
}

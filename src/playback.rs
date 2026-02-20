use std::sync::Arc;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};

const PLAYBACK_HEADROOM: f32 = 0.98;

#[derive(Debug)]
pub enum PlaybackError {
    NoDevice,
    NoConfig,
    Stream(String),
    Build(String),
}

impl std::fmt::Display for PlaybackError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PlaybackError::NoDevice => write!(f, "no audio output device found"),
            PlaybackError::NoConfig => write!(f, "no supported output config"),
            PlaybackError::Stream(e) => write!(f, "stream error: {e}"),
            PlaybackError::Build(e) => write!(f, "failed to build stream: {e}"),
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
}

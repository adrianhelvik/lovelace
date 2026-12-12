//! Short audio replies for listening to a mix or an already prepared soundtrack.

use std::ops::Range;

use crate::audio::{CHANNELS, SAMPLE_RATE};
use crate::session::Session;
use crate::{export, mixdown, plugins};

// Ten seconds of 48 kHz stereo. Bound the payload even for a multichannel WAV.
const MAX_SAMPLES: usize = 10 * 48_000 * 2;

#[derive(Debug)]
pub(super) struct Clip {
    pub wav: Vec<u8>,
    pub start_s: f64,
    pub duration_s: f64,
    pub sample_rate: u32,
    pub channels: usize,
}

pub(super) fn song(session: &Session, start_s: f64, duration_s: f64) -> Result<Clip, String> {
    let frames = frame_range(start_s, duration_s, SAMPLE_RATE)?;
    let start = frames.start;
    let session = super::song::playable(session);
    let samples = mixdown::render_mix_range(&session, &plugins::plugins_dir(), frames)?;
    encode(&samples, SAMPLE_RATE, CHANNELS as usize, start)
}

pub(super) fn excerpt(
    samples: &[f32],
    sample_rate: u32,
    channels: usize,
    start_s: f64,
    duration_s: f64,
) -> Result<Clip, String> {
    if channels == 0
        || channels > (u16::MAX / 2) as usize
        || sample_rate == 0
        || sample_rate.checked_mul(channels as u32 * 2).is_none()
        || samples.len() % channels != 0
    {
        return Err("The soundtrack has an invalid sample rate or channel layout.".into());
    }
    let frames = frame_range(start_s, duration_s, sample_rate)?;
    let total = (samples.len() / channels) as u64;
    let first = frames.start.min(total) as usize * channels;
    let end = frames.end.min(total) as usize * channels;
    encode(&samples[first..end], sample_rate, channels, frames.start)
}

fn frame_range(start_s: f64, duration_s: f64, rate: u32) -> Result<Range<u64>, String> {
    if !start_s.is_finite() || start_s < 0.0 {
        return Err("`start_s` must be a finite number of seconds, zero or greater.".into());
    }
    if !duration_s.is_finite() || duration_s <= 0.0 || duration_s > 10.0 {
        return Err("`duration_s` must be greater than zero and at most 10 seconds.".into());
    }
    let first = (start_s * rate as f64).round() as u64;
    let count = (duration_s * rate as f64).round().max(1.0) as u64;
    let end = first
        .checked_add(count)
        .ok_or("Choose an earlier `start_s`.")?;
    Ok(first..end)
}

fn encode(samples: &[f32], sample_rate: u32, channels: usize, start: u64) -> Result<Clip, String> {
    if samples.is_empty() {
        return Err("Choose a start time before the end of the audio.".into());
    }
    if samples.len() > MAX_SAMPLES {
        let limit = (MAX_SAMPLES / channels) as f64 / sample_rate as f64;
        return Err(format!(
            "For {channels} channels at {sample_rate} Hz, request {limit} seconds of audio or less."
        ));
    }
    Ok(Clip {
        wav: export::wav_pcm_bytes(samples, 16, sample_rate, channels as u16)?,
        start_s: start as f64 / sample_rate as f64,
        duration_s: (samples.len() / channels) as f64 / sample_rate as f64,
        sample_rate,
        channels,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mixdown::tests::{one_note, session, track};

    #[test]
    fn inline_audio_keeps_the_mix_and_its_echoes_at_non_block_boundaries() {
        let mut lead = track(
            1,
            "sine(@pitch) -> adsr(0.01, 0.1, 0.8, 0.1)",
            one_note(0.8),
        );
        lead.effects = vec![serde_json::from_value(serde_json::json!({
            "kind": "delay", "params": [1.5, 0.5, 0.8]
        }))
        .unwrap()];
        let session = session(vec![lead]);
        let full = mixdown::render_mix(&session, &plugins::plugins_dir(), None).unwrap();
        for (start, duration) in [(0.123, 0.111), (3.101, 0.2), (3.101, 10.0)] {
            let clip = song(&session, start, duration).unwrap();
            let expected = excerpt(&full, SAMPLE_RATE, CHANNELS as usize, start, duration).unwrap();
            assert_eq!(clip.start_s, expected.start_s);
            assert_eq!(clip.duration_s, expected.duration_s);
            assert!(clip.wav == expected.wav, "mix differs at {start} s");
            assert!(clip.wav[44..]
                .chunks_exact(2)
                .any(|s| { i16::from_le_bytes([s[0], s[1]]).unsigned_abs() > 100 }));
        }
    }

    #[test]
    fn a_mono_excerpt_ends_at_the_last_sample_and_reports_the_actual_times() {
        let clip = excerpt(&[0.0, 0.25, -0.5, 1.0], 8_000, 1, 2.1 / 8_000.0, 1.0).unwrap();
        assert_eq!((clip.channels, clip.sample_rate), (1, 8_000));
        assert_eq!(clip.start_s, 2.0 / 8_000.0);
        assert_eq!(clip.duration_s, 2.0 / 8_000.0);
        assert_eq!(
            clip.wav,
            export::wav_pcm_bytes(&[-0.5, 1.0], 16, 8_000, 1).unwrap()
        );
    }

    #[test]
    fn invalid_times_and_oversized_replies_are_actionable() {
        for start in [-1.0, f64::NAN, f64::INFINITY, f64::MAX] {
            assert!(excerpt(&[0.0], 1, 1, start, 1.0)
                .unwrap_err()
                .contains("start_s"));
        }
        assert!(excerpt(&[0.0], 1, 1, 1.0, 1.0)
            .unwrap_err()
            .contains("before the end"));
        for duration in [0.0, -1.0, f64::NAN, f64::INFINITY, 10.001] {
            assert!(excerpt(&[0.0], 1, 1, 0.0, duration)
                .unwrap_err()
                .contains("duration_s"));
        }
        let samples = vec![0.0; MAX_SAMPLES + 2];
        let error = excerpt(&samples, 96_000, 2, 0.0, 10.0).unwrap_err();
        assert!(error.contains("5 seconds"));
        assert!(excerpt(&samples, 96_000, 2, 0.0, 5.0).is_ok());
        assert!(excerpt(&[], 44_100, 0, 0.0, 1.0).is_err());
        assert!(excerpt(&[0.0], 44_100, 2, 0.0, 1.0).is_err());
    }
}

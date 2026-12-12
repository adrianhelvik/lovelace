use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use rtrb::{Consumer, Producer, PushError, RingBuffer};

use super::{playback_gain, PlaybackError};

const SOURCE_POLL_INTERVAL: Duration = Duration::from_millis(200);

struct Take {
    samples: Vec<f32>,
}

impl Take {
    fn new(mut samples: Vec<f32>, channels: u16) -> Result<Self, String> {
        if channels == 0 || samples.is_empty() || samples.len() % usize::from(channels) != 0 {
            return Err("a loop requires at least one complete audio frame".into());
        }
        if samples.iter().any(|sample| !sample.is_finite()) {
            return Err("loop contains non-finite samples".into());
        }

        let gain = playback_gain(&samples);
        if gain != 1.0 {
            for sample in &mut samples {
                *sample *= gain;
            }
        }
        Ok(Self { samples })
    }
}

struct LoopCursor {
    current: Take,
    position: usize,
    pending: Consumer<Take>,
    retired: Producer<Take>,
}

impl LoopCursor {
    fn new(current: Take, pending: Consumer<Take>, retired: Producer<Take>) -> Self {
        Self {
            current,
            position: 0,
            pending,
            retired,
        }
    }

    fn update_at_boundary(&mut self) {
        if !self.retired.is_full() {
            if let Ok(next) = self.pending.pop() {
                let previous = std::mem::replace(&mut self.current, next);
                // The callback is the sole producer, so the space checked
                // above remains available until this push.
                assert!(self.retired.push(previous).is_ok());
            }
        }
    }

    fn fill(&mut self, mut output: &mut [f32]) {
        while !output.is_empty() {
            if self.position == self.current.samples.len() {
                self.update_at_boundary();
                self.position = 0;
            }
            let count = output.len().min(self.current.samples.len() - self.position);
            let end = self.position + count;
            output[..count].copy_from_slice(&self.current.samples[self.position..end]);
            self.position = end;
            output = &mut output[count..];
        }
    }
}

fn read_source(path: &Path) -> Result<Vec<u8>, String> {
    std::fs::read(path).map_err(|error| format!("could not read {}: {error}", path.display()))
}

/// Play interleaved f32 samples in a loop until interrupted. Source edits
/// trigger a render on the calling thread. Successful takes enter playback
/// at a loop boundary.
pub fn play_loop(
    path: &Path,
    sample_rate: u32,
    channels: u16,
    mut render: impl FnMut() -> Result<Vec<f32>, String>,
) -> Result<(), PlaybackError> {
    let mut source = read_source(path);
    if let Err(error) = &source {
        return Err(PlaybackError::Render(error.clone()));
    }
    let initial = render()
        .and_then(|samples| Take::new(samples, channels))
        .map_err(PlaybackError::Render)?;

    let device = cpal::default_host()
        .default_output_device()
        .ok_or(PlaybackError::NoDevice)?;
    let config = cpal::StreamConfig {
        channels,
        sample_rate: cpal::SampleRate(sample_rate),
        buffer_size: cpal::BufferSize::Default,
    };
    let (mut pending, audio_pending) = RingBuffer::new(1);
    let (audio_retired, mut retired) = RingBuffer::new(1);
    let failed = Arc::new(AtomicBool::new(false));
    let audio_failed = Arc::clone(&failed);
    let mut cursor = LoopCursor::new(initial, audio_pending, audio_retired);
    let stream = device
        .build_output_stream(
            &config,
            move |output: &mut [f32], _| cursor.fill(output),
            move |_| audio_failed.store(true, Ordering::Release),
            None,
        )
        .map_err(|error| PlaybackError::Build(error.to_string()))?;

    stream
        .play()
        .map_err(|error| PlaybackError::Stream(error.to_string()))?;
    let mut staged = None;
    while !failed.load(Ordering::Acquire) {
        drop(retired.pop());
        let edited = read_source(path);
        if edited != source {
            source = edited;
            let next = match &source {
                Ok(_) => render().and_then(|samples| Take::new(samples, channels)),
                Err(error) => Err(error.clone()),
            };
            match next {
                Ok(take) => staged = Some(take),
                Err(error) => eprintln!("Could not update loop, continuing playback: {error}"),
            }
        }
        if let Some(take) = staged.take() {
            if let Err(PushError::Full(take)) = pending.push(take) {
                staged = Some(take);
            }
        }
        std::thread::sleep(SOURCE_POLL_INTERVAL);
    }

    Err(PlaybackError::Stream("loop audio output stopped".into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wraps_multiple_times_in_one_callback() {
        let (_pending, audio_pending) = RingBuffer::new(1);
        let (audio_retired, _retired) = RingBuffer::new(1);
        let initial = Take::new(vec![0.25, 0.5], 2).unwrap();
        let mut cursor = LoopCursor::new(initial, audio_pending, audio_retired);
        let mut output = [0.0; 8];
        cursor.fill(&mut output);
        assert_eq!(output, [0.25, 0.5, 0.25, 0.5, 0.25, 0.5, 0.25, 0.5]);
    }

    #[test]
    fn swaps_takes_at_boundary_without_a_gap() {
        let (mut pending, audio_pending) = RingBuffer::new(1);
        let (audio_retired, mut retired) = RingBuffer::new(1);
        let initial = Take::new(vec![0.25, 0.5, 0.75, 1.0], 2).unwrap();
        let mut cursor = LoopCursor::new(initial, audio_pending, audio_retired);
        let mut output = [0.0; 2];
        cursor.fill(&mut output);
        assert_eq!(output, [0.25, 0.5]);

        assert!(pending
            .push(Take::new(vec![-0.5, -0.25], 2).unwrap())
            .is_ok());
        let mut output = [0.0; 6];
        cursor.fill(&mut output);
        assert_eq!(output, [0.75, 1.0, -0.5, -0.25, -0.5, -0.25]);

        assert!(pending.push(Take::new(vec![0.0, 0.25], 2).unwrap()).is_ok());
        let mut output = [0.0; 2];
        cursor.fill(&mut output);
        assert_eq!(output, [-0.5, -0.25]);
        assert_eq!(retired.pop().unwrap().samples, [0.25, 0.5, 0.75, 1.0]);

        cursor.fill(&mut output);
        assert_eq!(output, [0.0, 0.25]);
        assert_eq!(retired.pop().unwrap().samples, [-0.5, -0.25]);
    }

    #[test]
    fn rejects_invalid_takes_before_playback() {
        assert!(Take::new(vec![], 2).is_err());
        assert!(Take::new(vec![0.0], 2).is_err());
        assert!(Take::new(vec![0.0], 0).is_err());
        assert!(Take::new(vec![0.0, f32::NAN], 2).is_err());
        assert!(Take::new(vec![0.0, f32::INFINITY], 2).is_err());
    }
}

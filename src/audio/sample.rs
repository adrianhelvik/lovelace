//! Sample loading and storage for Lovelace.
//!
//! Provides WAV file loading and sample data management for the sampler.

use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::Arc;

/// Error type for sample loading operations.
#[derive(Debug)]
pub enum SampleError {
    IoError(std::io::Error),
    InvalidFormat(String),
    UnsupportedFormat(String),
}

impl std::fmt::Display for SampleError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SampleError::IoError(e) => write!(f, "I/O error: {}", e),
            SampleError::InvalidFormat(msg) => write!(f, "invalid format: {}", msg),
            SampleError::UnsupportedFormat(msg) => write!(f, "unsupported format: {}", msg),
        }
    }
}

impl std::error::Error for SampleError {}

impl From<std::io::Error> for SampleError {
    fn from(e: std::io::Error) -> Self {
        SampleError::IoError(e)
    }
}

/// Audio sample data loaded from a file.
#[derive(Debug, Clone)]
pub struct SampleData {
    /// Audio buffer (interleaved if stereo).
    pub buffer: Vec<f32>,
    /// Number of channels (1 = mono, 2 = stereo).
    pub channels: u8,
    /// Sample rate in Hz.
    pub sample_rate: u32,
    /// Length in samples (per channel).
    pub length_samples: usize,
}

impl SampleData {
    /// Create empty sample data.
    pub fn empty() -> Self {
        Self {
            buffer: Vec::new(),
            channels: 1,
            sample_rate: 44100,
            length_samples: 0,
        }
    }

    /// Load a WAV file from disk.
    pub fn load_wav(path: &Path) -> Result<Self, SampleError> {
        let file = File::open(path)?;
        let mut reader = BufReader::new(file);

        // Read RIFF header
        let mut riff_header = [0u8; 12];
        reader.read_exact(&mut riff_header)?;

        if &riff_header[0..4] != b"RIFF" {
            return Err(SampleError::InvalidFormat("not a RIFF file".into()));
        }

        if &riff_header[8..12] != b"WAVE" {
            return Err(SampleError::InvalidFormat("not a WAVE file".into()));
        }

        let mut channels: u16 = 0;
        let mut sample_rate: u32 = 0;
        let mut bits_per_sample: u16 = 0;
        let mut audio_format: u16 = 0;
        let mut data_buffer: Vec<u8> = Vec::new();

        // Parse chunks
        loop {
            let mut chunk_header = [0u8; 8];
            if reader.read_exact(&mut chunk_header).is_err() {
                break;
            }

            let chunk_id = &chunk_header[0..4];
            let chunk_size = u32::from_le_bytes([
                chunk_header[4],
                chunk_header[5],
                chunk_header[6],
                chunk_header[7],
            ]);

            match chunk_id {
                b"fmt " => {
                    let mut fmt_data = vec![0u8; chunk_size as usize];
                    reader.read_exact(&mut fmt_data)?;

                    if fmt_data.len() < 16 {
                        return Err(SampleError::InvalidFormat("fmt chunk too small".into()));
                    }

                    audio_format = u16::from_le_bytes([fmt_data[0], fmt_data[1]]);
                    channels = u16::from_le_bytes([fmt_data[2], fmt_data[3]]);
                    sample_rate = u32::from_le_bytes([
                        fmt_data[4],
                        fmt_data[5],
                        fmt_data[6],
                        fmt_data[7],
                    ]);
                    bits_per_sample = u16::from_le_bytes([fmt_data[14], fmt_data[15]]);
                }
                b"data" => {
                    data_buffer = vec![0u8; chunk_size as usize];
                    reader.read_exact(&mut data_buffer)?;
                }
                _ => {
                    // Skip unknown chunks
                    reader.seek(SeekFrom::Current(chunk_size as i64))?;
                }
            }
        }

        if data_buffer.is_empty() {
            return Err(SampleError::InvalidFormat("no data chunk found".into()));
        }

        // Convert raw bytes to f32 samples
        let buffer: Vec<f32> = match (audio_format, bits_per_sample) {
            (1, 8) => {
                // 8-bit unsigned PCM
                data_buffer
                    .iter()
                    .map(|&b| (b as f32 - 128.0) / 128.0)
                    .collect()
            }
            (1, 16) => {
                // 16-bit signed PCM
                data_buffer
                    .chunks_exact(2)
                    .map(|chunk| {
                        let sample = i16::from_le_bytes([chunk[0], chunk[1]]);
                        sample as f32 / 32768.0
                    })
                    .collect()
            }
            (1, 24) => {
                // 24-bit signed PCM
                data_buffer
                    .chunks_exact(3)
                    .map(|chunk| {
                        let sample = i32::from_le_bytes([0, chunk[0], chunk[1], chunk[2]]) >> 8;
                        sample as f32 / 8388608.0
                    })
                    .collect()
            }
            (1, 32) => {
                // 32-bit signed PCM
                data_buffer
                    .chunks_exact(4)
                    .map(|chunk| {
                        let sample = i32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
                        sample as f32 / 2147483648.0
                    })
                    .collect()
            }
            (3, 32) => {
                // 32-bit float
                data_buffer
                    .chunks_exact(4)
                    .map(|chunk| {
                        f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]])
                    })
                    .collect()
            }
            _ => {
                return Err(SampleError::UnsupportedFormat(format!(
                    "audio format {} with {} bits not supported",
                    audio_format, bits_per_sample
                )));
            }
        };

        let length_samples = buffer.len() / channels as usize;

        Ok(Self {
            buffer,
            channels: channels as u8,
            sample_rate,
            length_samples,
        })
    }

    /// Get duration in seconds.
    pub fn duration_seconds(&self) -> f64 {
        self.length_samples as f64 / self.sample_rate as f64
    }

    /// Get a sample at the given index (with linear interpolation).
    /// Index is in samples, channel selects left (0) or right (1).
    pub fn get_sample(&self, index: f64, channel: usize) -> f32 {
        if self.buffer.is_empty() || index < 0.0 {
            return 0.0;
        }

        let idx = index as usize;
        let frac = index - idx as f64;
        let channels = self.channels as usize;

        let pos = idx * channels + channel.min(channels - 1);
        let next_pos = (idx + 1) * channels + channel.min(channels - 1);

        if pos >= self.buffer.len() {
            return 0.0;
        }

        let sample = self.buffer[pos];
        if next_pos >= self.buffer.len() {
            sample
        } else {
            let next_sample = self.buffer[next_pos];
            sample + (next_sample - sample) * frac as f32
        }
    }

    /// Get a mono sample at the given index (averages channels if stereo).
    pub fn get_sample_mono(&self, index: f64) -> f32 {
        if self.channels == 1 {
            self.get_sample(index, 0)
        } else {
            (self.get_sample(index, 0) + self.get_sample(index, 1)) * 0.5
        }
    }
}

/// Shared sample data that can be used across multiple samplers.
pub type SharedSampleData = Arc<SampleData>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_sample_data_empty() {
        let sample = SampleData::empty();
        assert_eq!(sample.length_samples, 0);
        assert_eq!(sample.channels, 1);
        assert_eq!(sample.sample_rate, 44100);
    }

    #[test]
    fn test_sample_data_get_sample_empty() {
        let sample = SampleData::empty();
        assert_eq!(sample.get_sample(0.0, 0), 0.0);
        assert_eq!(sample.get_sample_mono(0.0), 0.0);
    }

    #[test]
    fn test_sample_data_get_sample() {
        let sample = SampleData {
            buffer: vec![0.0, 0.5, 1.0, 0.5, 0.0],
            channels: 1,
            sample_rate: 44100,
            length_samples: 5,
        };

        assert_eq!(sample.get_sample(0.0, 0), 0.0);
        assert_eq!(sample.get_sample(1.0, 0), 0.5);
        assert_eq!(sample.get_sample(2.0, 0), 1.0);

        // Test interpolation
        let interp = sample.get_sample(0.5, 0);
        assert!((interp - 0.25).abs() < 0.001);
    }

    #[test]
    fn test_sample_data_stereo() {
        // Stereo: L, R, L, R pattern
        let sample = SampleData {
            buffer: vec![0.0, 1.0, 0.5, 0.5],
            channels: 2,
            sample_rate: 44100,
            length_samples: 2,
        };

        assert_eq!(sample.get_sample(0.0, 0), 0.0); // Left channel
        assert_eq!(sample.get_sample(0.0, 1), 1.0); // Right channel
        assert_eq!(sample.get_sample_mono(0.0), 0.5); // Average
    }
}

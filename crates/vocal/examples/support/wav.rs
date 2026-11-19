//! Minimal WAV reading and writing for the example tools. It handles what a
//! voice recording normally is: PCM at 16 or 24 bits, or 32-bit float.

use std::fs;
use std::io;
use std::path::Path;

/// Audio from a WAV file, one buffer per channel.
pub struct Wav {
    pub sample_rate: u32,
    pub channels: Vec<Vec<f32>>,
}

pub fn read(path: &Path) -> io::Result<Wav> {
    let bytes = fs::read(path)?;
    let invalid = |message: &str| io::Error::new(io::ErrorKind::InvalidData, message.to_string());
    if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err(invalid("The file is not a WAV file."));
    }
    let u16_at = |at: usize| u16::from_le_bytes([bytes[at], bytes[at + 1]]);
    let u32_at = |at: usize| u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]);

    let (mut format, mut channel_count, mut sample_rate, mut bits) = (0u16, 0usize, 0u32, 0u16);
    let mut data: Option<&[u8]> = None;
    let mut at = 12;
    while at + 8 <= bytes.len() {
        let id = &bytes[at..at + 4];
        let size = u32_at(at + 4) as usize;
        let body = at + 8;
        let end = (body + size).min(bytes.len());
        if id == b"fmt " && size >= 16 {
            format = u16_at(body);
            channel_count = u16_at(body + 2) as usize;
            sample_rate = u32_at(body + 4);
            bits = u16_at(body + 14);
            // WAVE_FORMAT_EXTENSIBLE keeps the real format in a sub-field.
            if format == 0xFFFE && size >= 26 {
                format = u16_at(body + 24);
            }
        } else if id == b"data" {
            data = Some(&bytes[body..end]);
        }
        at = body + size + (size & 1);
    }
    let data = data.ok_or_else(|| invalid("The WAV file has no audio data."))?;
    if channel_count == 0 || sample_rate == 0 {
        return Err(invalid("The WAV file has no format description."));
    }

    let width = (bits / 8) as usize;
    let decode: fn(&[u8]) -> f32 = match (format, bits) {
        (1, 16) => |b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32_768.0,
        (1, 24) => |b| (i32::from_le_bytes([0, b[0], b[1], b[2]]) >> 8) as f32 / 8_388_608.0,
        (3, 32) => |b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]),
        _ => return Err(invalid("The WAV file must be 16-bit PCM, 24-bit PCM or 32-bit float.")),
    };
    let frames = data.len() / (width * channel_count);
    let mut channels = vec![Vec::with_capacity(frames); channel_count];
    for frame in data.chunks_exact(width * channel_count) {
        for (channel, sample) in channels.iter_mut().zip(frame.chunks_exact(width)) {
            channel.push(decode(sample));
        }
    }
    Ok(Wav { sample_rate, channels })
}

/// Write 16-bit PCM.
pub fn write(path: &Path, wav: &Wav) -> io::Result<()> {
    let channel_count = wav.channels.len() as u16;
    let frames = wav.channels.first().map_or(0, Vec::len);
    let data_size = (frames * channel_count as usize * 2) as u32;
    let mut bytes = Vec::with_capacity(44 + data_size as usize);
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&(36 + data_size).to_le_bytes());
    bytes.extend_from_slice(b"WAVEfmt ");
    bytes.extend_from_slice(&16u32.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&channel_count.to_le_bytes());
    bytes.extend_from_slice(&wav.sample_rate.to_le_bytes());
    bytes.extend_from_slice(&(wav.sample_rate * channel_count as u32 * 2).to_le_bytes());
    bytes.extend_from_slice(&(channel_count * 2).to_le_bytes());
    bytes.extend_from_slice(&16u16.to_le_bytes());
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&data_size.to_le_bytes());
    for frame in 0..frames {
        for channel in &wav.channels {
            let sample = (channel[frame].clamp(-1.0, 1.0) * 32_767.0).round() as i16;
            bytes.extend_from_slice(&sample.to_le_bytes());
        }
    }
    fs::write(path, bytes)
}

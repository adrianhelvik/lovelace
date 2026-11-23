//! FLAC and AIFF files, decoded in memory to the same [`SampleData`] a WAV
//! file gives.

use std::path::Path;

use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{DecoderOptions, CODEC_TYPE_NULL};
use symphonia::core::errors::Error as DecodeError;
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;

use super::sample::{SampleData, SampleError};

/// The kind of lossless file that `start`, the first twelve bytes of a file,
/// begins: "FLAC" or "AIFF". `None` for any other file.
pub fn kind(start: &[u8]) -> Option<&'static str> {
    if start.starts_with(b"fLaC") {
        return Some("FLAC");
    }
    if start.starts_with(b"FORM") && matches!(start.get(8..12), Some(b"AIFF" | b"AIFC")) {
        return Some("AIFF");
    }
    None
}

/// Decode the FLAC or AIFF file at `path`. `kind` is what [`kind`] said.
pub fn decode(path: &Path, kind: &str) -> Result<SampleData, SampleError> {
    let file = std::fs::File::open(path)?;
    let source = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    hint.with_extension(if kind == "FLAC" { "flac" } else { "aiff" });
    let invalid = |what: String| SampleError::InvalidFormat(format!("the {kind} file {what}"));
    let probed = symphonia::default::get_probe()
        .format(&hint, source, &FormatOptions::default(), &MetadataOptions::default())
        .map_err(|error| invalid(format!("cannot be read: {error}")))?;
    let mut format = probed.format;
    let track = format
        .tracks()
        .iter()
        .find(|track| track.codec_params.codec != CODEC_TYPE_NULL)
        .ok_or_else(|| invalid("has no audio".into()))?;
    let track_id = track.id;
    let mut decoder = symphonia::default::get_codecs()
        .make(&track.codec_params, &DecoderOptions::default())
        .map_err(|error| SampleError::UnsupportedFormat(format!("{kind} audio that cannot be decoded: {error}")))?;

    let mut buffer: Vec<f32> = Vec::new();
    let (mut channels, mut sample_rate) = (0usize, 0u32);
    loop {
        let packet = match format.next_packet() {
            Ok(packet) => packet,
            Err(DecodeError::IoError(error)) if error.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(DecodeError::ResetRequired) => break,
            Err(error) => return Err(invalid(format!("is damaged: {error}"))),
        };
        if packet.track_id() != track_id {
            continue;
        }
        let decoded = decoder.decode(&packet).map_err(|error| invalid(format!("is damaged: {error}")))?;
        let spec = *decoded.spec();
        if channels == 0 {
            channels = spec.channels.count();
            sample_rate = spec.rate;
        }
        let mut samples = SampleBuffer::<f32>::new(decoded.capacity() as u64, spec);
        samples.copy_interleaved_ref(decoded);
        buffer.extend_from_slice(samples.samples());
    }
    if channels == 0 || sample_rate == 0 {
        return Err(invalid("has no audio".into()));
    }
    if channels > 2 {
        return Err(SampleError::UnsupportedFormat(format!("a {kind} file with {channels} channels")));
    }
    let length_samples = buffer.len() / channels;
    buffer.truncate(length_samples * channels);
    Ok(SampleData { buffer, channels: channels as u8, sample_rate, length_samples })
}

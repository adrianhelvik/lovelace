//! MP3 files, decoded in memory to the same [`SampleData`] a WAV file gives.
//!
//! A damaged file must never load with its audio at the wrong time, because a
//! take that is 26 ms early is worse than a take that does not load. So a file
//! is checked before it is decoded:
//!
//! - An MP3 file is a chain of frames, and the header of each frame says how
//!   many bytes the frame has. [`frame_chain`] walks that chain. When a
//!   frame does not start where the frame before it ends, and more frames
//!   follow further on, audio is missing in between. The file is refused.
//! - The audio must start right after the tags at the start of the file.
//!   Bytes in between that are not padding are a first frame that was damaged,
//!   and with it the note of how much silence the encoder added.
//! - The first frame can state how many frames the file has and how much
//!   silence the encoder added. The decoder cuts that silence off by these
//!   numbers. When they do not fit the chain (a file cut by another program
//!   often has a stale count), the file is decoded whole instead, with the
//!   silence left in, as a file with no such frame is.
//! - With the chain whole, every frame is where it belongs. A frame whose
//!   content still cannot be decoded becomes silence of its own length, and
//!   everything after it stays at its time.
//!
//! Free-format files, whose frames do not state their bitrate, are not
//! supported.
//!
//! One kind of damage is not caught: bytes changed inside the first frame's
//! note of the encoder's silence, in a file not written by LAME (LAME's own
//! checksum catches it). The audio is then cut up to 4095 samples wrong at
//! each end.

use std::io::Cursor;
use std::path::Path;

use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{DecoderOptions, CODEC_TYPE_NULL};
use symphonia::core::errors::Error as DecodeError;
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;

use super::sample::{SampleData, SampleError};

/// True when `start`, the first bytes of a file, begin an MP3 file: an ID3 tag
/// or the sync bits of an MPEG audio frame.
pub fn looks_like_mp3(start: &[u8]) -> bool {
    start.starts_with(b"ID3") || matches!(start, [0xFF, second, ..] if second & 0xE0 == 0xE0)
}

/// Decode the MP3 file at `path`.
///
/// The silence that an MP3 encoder puts before and after the audio is cut off,
/// so the result is as long as the audio that was encoded.
///
/// A file with a broken chain of frames fails to load, see the module text. So
/// does a file with more than a little damage inside its frames: more than
/// [`MOST_DAMAGED_FRAMES`] frames that cannot be decoded and that are also
/// more than one frame in twenty. A file whose channel count changes part way
/// fails that way, because the decoder cannot decode any frame after the change.
pub fn decode(path: &Path) -> Result<SampleData, SampleError> {
    let mut bytes = std::fs::read(path)?;
    let mut cut_encoder_silence = true;
    match frame_chain(&bytes) {
        FrameChain::Broken { frames_before } => {
            return Err(invalid(format!(
                "the MP3 file is damaged: audio is missing after its first {frames_before} frames"
            )));
        }
        // What follows the last frame is not audio. The decoder must not see
        // it, because it would take every stray frame header in it for a frame.
        FrameChain::DamagedStart => {
            return Err(invalid("the MP3 file is damaged: its first frames cannot be read".into()));
        }
        FrameChain::ChangesKind => {
            return Err(SampleError::UnsupportedFormat(
                "an MP3 file that changes its sample rate or its kind of frame part way".into(),
            ));
        }
        FrameChain::Whole { end, header_fits } => {
            bytes.truncate(end);
            cut_encoder_silence = header_fits;
        }
        FrameChain::NotFound => {}
    }

    let source = MediaSourceStream::new(Box::new(Cursor::new(bytes)), Default::default());
    let mut hint = Hint::new();
    hint.with_extension("mp3");
    let format_options = FormatOptions { enable_gapless: cut_encoder_silence, ..Default::default() };
    let probed = symphonia::default::get_probe()
        .format(&hint, source, &format_options, &MetadataOptions::default())
        .map_err(|error| invalid(format!("not an MP3 file that can be read: {error}")))?;
    let mut format = probed.format;

    let track = format
        .tracks()
        .iter()
        .find(|track| track.codec_params.codec != CODEC_TYPE_NULL)
        .ok_or_else(|| invalid("the MP3 file has no audio".into()))?;
    let track_id = track.id;
    let mut decoder = symphonia::default::get_codecs()
        .make(&track.codec_params, &DecoderOptions::default())
        .map_err(|error| SampleError::UnsupportedFormat(format!("MP3 audio that cannot be decoded: {error}")))?;

    let mut buffer: Vec<f32> = Vec::new();
    let mut channels = 0usize;
    let mut sample_rate = 0u32;
    let (mut frames, mut damaged_frames) = (0usize, 0usize);
    // Samples of silence owed for damaged frames that came before the first
    // frame that decoded, when the channel count was not known yet.
    let mut silence_owed = 0usize;
    loop {
        let packet = match format.next_packet() {
            Ok(packet) => packet,
            // The decoder reports the end of the file as this error.
            Err(DecodeError::IoError(error)) if error.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(DecodeError::ResetRequired) => break,
            Err(error) => return Err(invalid(format!("the MP3 file is damaged: {error}"))),
        };
        if packet.track_id() != track_id {
            continue;
        }
        frames += 1;
        let decoded = match decoder.decode(&packet) {
            Ok(decoded) => decoded,
            Err(DecodeError::DecodeError(_)) => {
                // The chain of frames is whole, so this packet is one real
                // frame and its length can be trusted. No frame is longer
                // than `LONGEST_FRAME` samples.
                damaged_frames += 1;
                let silent = (packet.dur() as usize).min(LONGEST_FRAME);
                if channels == 0 {
                    silence_owed += silent;
                } else {
                    buffer.resize(buffer.len() + silent * channels, 0.0);
                }
                continue;
            }
            Err(DecodeError::IoError(error)) if error.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(error) => return Err(invalid(format!("the MP3 file is damaged: {error}"))),
        };
        let spec = *decoded.spec();
        if channels == 0 {
            channels = spec.channels.count();
            sample_rate = spec.rate;
            buffer.resize(silence_owed * channels, 0.0);
        } else if spec.channels.count() != channels || spec.rate != sample_rate {
            return Err(SampleError::UnsupportedFormat(
                "an MP3 file that changes its sample rate or channel count part way".into(),
            ));
        }
        let mut samples = SampleBuffer::<f32>::new(decoded.capacity() as u64, spec);
        samples.copy_interleaved_ref(decoded);
        buffer.extend_from_slice(samples.samples());
    }

    if channels == 0 || sample_rate == 0 {
        return Err(invalid("the MP3 file has no audio".into()));
    }
    if damaged_frames > MOST_DAMAGED_FRAMES && damaged_frames * 20 > frames {
        return Err(invalid(format!(
            "the MP3 file is damaged: {damaged_frames} of its {frames} frames cannot be decoded"
        )));
    }
    if channels > 2 {
        return Err(SampleError::UnsupportedFormat(format!("an MP3 file with {channels} channels")));
    }
    let length_samples = buffer.len() / channels;
    buffer.truncate(length_samples * channels);
    Ok(SampleData { buffer, channels: channels as u8, sample_rate, length_samples })
}

/// The number of damaged frames that every file may have, however short it is.
const MOST_DAMAGED_FRAMES: usize = 2;

/// Samples per channel in the longest MP3 frame.
const LONGEST_FRAME: usize = 1152;

/// Samples of delay that every MP3 decoder adds at the start.
const DECODER_DELAY: usize = 529;

fn invalid(message: String) -> SampleError {
    SampleError::InvalidFormat(message)
}

/// What the four header bytes of a Layer III frame say.
#[derive(Debug, Clone, Copy, PartialEq)]
struct FrameHeader {
    /// MPEG version, layer and sample rate. They are the same in every frame
    /// of one file.
    kind: (u8, u8, u8),
    /// Length of the whole frame, in bytes.
    bytes: usize,
    /// Samples per channel that the frame decodes to.
    samples: usize,
}

/// The header of the Layer III frame that starts at `at`. `None` when the
/// bytes there are not such a header, or the header does not say how long
/// the frame is.
fn frame_header(file: &[u8], at: usize) -> Option<FrameHeader> {
    let header = file.get(at..at + 4)?;
    if header[0] != 0xFF || header[1] & 0xE0 != 0xE0 {
        return None;
    }
    let version = (header[1] >> 3) & 0b11;
    let layer = (header[1] >> 1) & 0b11;
    let bitrate = (header[2] >> 4) as usize;
    let rate = ((header[2] >> 2) & 0b11) as usize;
    let padding = ((header[2] >> 1) & 1) as usize;
    const MPEG_1: u8 = 0b11;
    const MPEG_2: u8 = 0b10;
    const MPEG_2_5: u8 = 0b00;
    const LAYER_3: u8 = 0b01;
    if layer != LAYER_3 || bitrate == 0 || bitrate == 15 || rate == 3 {
        return None;
    }
    let (kilobits, hz, bytes_per_bit): (usize, usize, usize) = match version {
        MPEG_1 => (
            [32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320][bitrate - 1],
            [44_100, 48_000, 32_000][rate],
            144,
        ),
        MPEG_2 | MPEG_2_5 => (
            [8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160][bitrate - 1],
            if version == MPEG_2 { [22_050, 24_000, 16_000][rate] } else { [11_025, 12_000, 8_000][rate] },
            72,
        ),
        _ => return None,
    };
    Some(FrameHeader {
        kind: (version, layer, rate as u8),
        bytes: bytes_per_bit * kilobits * 1000 / hz + padding,
        samples: if version == MPEG_1 { 1152 } else { 576 },
    })
}

/// How many frames in a row a stretch of bytes needs to count as audio. Tags
/// and pictures at the end of a file can hold bytes that look like one frame
/// header by chance. Three that fit each other do not happen by chance.
const FRAMES_THAT_PROVE_AUDIO: usize = 3;

/// True when `count` frames of the same kind follow one another from `at`.
/// With `to_the_end`, a shorter run also counts when the file ends inside it,
/// which is how a file with only one or two frames is still found.
fn frames_follow(file: &[u8], at: usize, kind: Option<(u8, u8, u8)>, count: usize, to_the_end: bool) -> bool {
    let mut position = at;
    let mut kind = kind;
    for found in 0..count {
        let Some(header) = frame_header(file, position) else {
            return to_the_end && found > 0 && position + 4 > file.len();
        };
        if kind.is_some_and(|kind| kind != header.kind) {
            return false;
        }
        kind = Some(header.kind);
        position += header.bytes;
    }
    true
}

/// Where the ID3 tags at the start of `file` end.
fn end_of_leading_tags(file: &[u8]) -> usize {
    let mut position = 0;
    while let Some(tag) = file.get(position..position + 10) {
        if &tag[..3] != b"ID3" {
            break;
        }
        // The size of a tag is four bytes of seven bits each. A tag with a
        // footer is ten bytes longer.
        let size = tag[6..10].iter().fold(0usize, |size, &byte| (size << 7) | (byte & 0x7F) as usize);
        let footer = if tag[5] & 0x10 != 0 { 10 } else { 0 };
        position += 10 + size + footer;
    }
    position.min(file.len())
}

/// What the header frame that encoders write as the first frame says.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
struct HeaderFrame {
    /// The number of frames in the file, not counting this one.
    frames: Option<usize>,
    /// Samples the decoder cuts off at the start and at the end, worked out
    /// from the header's two numbers the way the decoder does.
    cut: usize,
}

/// Read the header frame at `first_frame`. `None` when the first frame is an
/// ordinary frame of audio (its content does not start with `Xing` or `Info`).
fn header_frame(file: &[u8], first_frame: usize) -> Option<HeaderFrame> {
    let header = file.get(first_frame..first_frame + 4)?;
    let mpeg_1 = (header[1] >> 3) & 0b11 == 0b11;
    let mono = (header[3] >> 6) & 0b11 == 0b11;
    let side_information = match (mpeg_1, mono) {
        (true, false) => 32,
        (true, true) | (false, false) => 17,
        (false, true) => 9,
    };
    let at = first_frame + 4 + side_information;
    let tag = file.get(at..at + 8)?;
    if &tag[..4] != b"Xing" && &tag[..4] != b"Info" {
        return None;
    }
    // Four fields may follow, each present when its flag is set: the number
    // of frames, the number of bytes, a table of 100 bytes, a quality.
    let flags = tag[7];
    let mut position = at + 8;
    let mut frames = None;
    if flags & 1 != 0 {
        let field = file.get(position..position + 4)?;
        frames = Some(u32::from_be_bytes([field[0], field[1], field[2], field[3]]) as usize);
        position += 4;
    }
    position += [(2u8, 4usize), (4, 100), (8, 4)].iter().filter(|(flag, _)| flags & flag != 0).map(|(_, size)| size).sum::<usize>();
    // The encoder's own part follows: 21 bytes, then three bytes that hold
    // the silence at the start and at the end, twelve bits each. A decoder
    // adds 529 samples of its own at the start, which come off the end.
    let cut = file.get(position + 21..position + 24).map_or(0, |trim| {
        let at_start = (trim[0] as usize) << 4 | (trim[1] as usize) >> 4;
        let at_end = ((trim[1] as usize) & 0x0F) << 8 | trim[2] as usize;
        DECODER_DELAY + at_start + at_end.saturating_sub(DECODER_DELAY)
    });
    Some(HeaderFrame { frames, cut })
}

/// What the walk along the frames of an MP3 file found.
#[derive(Debug, Clone, Copy, PartialEq)]
enum FrameChain {
    /// The file has no chain of frames this walk can follow. The decoder
    /// decides what the file is.
    NotFound,
    /// Every frame starts where the one before it ends. The last one ends at
    /// byte `end`. Bytes after that are not audio (a tag, a picture, padding).
    /// `header_fits` is false when the first frame states a number of frames
    /// that the chain does not have, or more silence than the file has audio.
    Whole { end: usize, header_fits: bool },
    /// The chain breaks after `frames_before` frames and more audio follows
    /// further on, so audio is missing in between.
    Broken { frames_before: usize },
    /// After the chain comes audio of another kind: another sample rate or
    /// another MPEG version. One sample holds one kind.
    ChangesKind,
    /// Between the tags at the start and the first frame of the chain lie
    /// bytes that are not padding: frames that can no longer be read.
    DamagedStart,
}

/// Walk along the frames of an MP3 file, from the first to the last.
fn frame_chain(file: &[u8]) -> FrameChain {
    let after_tags = end_of_leading_tags(file);
    let Some(start) = (after_tags..file.len()).find(|&at| frames_follow(file, at, None, FRAMES_THAT_PROVE_AUDIO, true))
    else {
        return FrameChain::NotFound;
    };
    let Some(first) = frame_header(file, start) else {
        return FrameChain::NotFound;
    };
    if file[after_tags..start].iter().any(|&byte| byte != 0) {
        return FrameChain::DamagedStart;
    }

    let mut position = start;
    let mut frames = 0;
    let end = loop {
        match frame_header(file, position) {
            Some(header) if header.kind == first.kind => {
                position += header.bytes;
                frames += 1;
            }
            _ => {
                // One or two frames at the very end do not prove more audio.
                // A file that loses only those keeps all the rest in place.
                let audio_follows = |kind: Option<(u8, u8, u8)>, from: usize| {
                    (from..file.len()).any(|at| frames_follow(file, at, kind, FRAMES_THAT_PROVE_AUDIO, false))
                };
                if audio_follows(Some(first.kind), position + 1) {
                    return FrameChain::Broken { frames_before: frames };
                }
                if audio_follows(None, position) {
                    return FrameChain::ChangesKind;
                }
                break position;
            }
        }
        if position >= file.len() {
            break file.len();
        }
    };

    let header_fits = header_frame(file, start).is_none_or(|header| {
        // Most encoders leave the header frame out of the count. Some count it.
        let count_fits = header.frames.is_none_or(|stated| stated + 1 == frames || stated == frames);
        // The decoder takes the cut from the stated number of samples, so the
        // cut must not be larger. A file with no stated count is not cut by it.
        let cut_fits = header.frames.is_none_or(|stated| header.cut <= stated * first.samples);
        count_fits && cut_fits
    });
    FrameChain::Whole { end, header_fits }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn fixture(name: &str) -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name)
    }

    /// The frequency of a steady tone, from the number of times it crosses
    /// zero going up.
    fn tone_hz(samples: &[f32], sample_rate: u32) -> f64 {
        let crossings = samples.windows(2).filter(|pair| pair[0] < 0.0 && pair[1] >= 0.0).count();
        crossings as f64 * sample_rate as f64 / samples.len() as f64
    }

    fn channel(sample: &SampleData, index: usize) -> Vec<f32> {
        sample.buffer.iter().skip(index).step_by(sample.channels as usize).copied().collect()
    }

    #[test]
    fn a_mono_mp3_decodes_to_its_tone_at_its_length() {
        // Half a second of 440 Hz at 44.1 kHz.
        let sample = decode(&fixture("sine_440_mono.mp3")).expect("decode the fixture");
        assert_eq!(sample.channels, 1);
        assert_eq!(sample.sample_rate, 44_100);
        assert_eq!(sample.buffer.len(), sample.length_samples);
        let seconds = sample.length_samples as f64 / 44_100.0;
        assert!((seconds - 0.5).abs() < 0.03, "the file holds 0.5 s, and {seconds:.3} s were decoded");
        let hz = tone_hz(&sample.buffer, sample.sample_rate);
        assert!((hz - 440.0).abs() < 5.0, "the tone is 440 Hz, and {hz:.1} Hz was decoded");
    }

    #[test]
    fn a_stereo_mp3_keeps_its_two_channels_apart() {
        // 440 Hz on the left and 660 Hz on the right, at 48 kHz.
        let sample = decode(&fixture("sine_440_660_stereo.mp3")).expect("decode the fixture");
        assert_eq!(sample.channels, 2);
        assert_eq!(sample.sample_rate, 48_000);
        assert_eq!(sample.buffer.len(), sample.length_samples * 2);
        let left = tone_hz(&channel(&sample, 0), sample.sample_rate);
        let right = tone_hz(&channel(&sample, 1), sample.sample_rate);
        assert!((left - 440.0).abs() < 5.0, "the left tone is 440 Hz, and {left:.1} Hz was decoded");
        assert!((right - 660.0).abs() < 5.0, "the right tone is 660 Hz, and {right:.1} Hz was decoded");
    }

    /// A fresh folder for files a test writes.
    fn scratch(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("lovelace_mp3_{tag}_{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    /// The mono fixture with `count` bytes from `at` set to `value`, as a file.
    fn damaged_copy(tag: &str, at: usize, count: usize, value: u8) -> PathBuf {
        let mut bytes = std::fs::read(fixture("sine_440_mono.mp3")).expect("read the fixture");
        for byte in &mut bytes[at..at + count] {
            *byte = value;
        }
        let path = scratch(tag).join(format!("damaged_at_{at}_{value}.mp3"));
        std::fs::write(&path, bytes).expect("write the damaged file");
        path
    }

    #[test]
    fn a_damaged_file_never_loads_with_its_audio_at_the_wrong_time() {
        let whole = decode(&fixture("sine_440_mono.mp3")).expect("decode the fixture");
        let file_length = std::fs::read(fixture("sine_440_mono.mp3")).expect("read the fixture").len();
        // The last 1500 samples are the reference: they come long after any
        // damage in the first half of the file.
        let tail = whole.length_samples - 1500;
        let (mut refused, mut loaded) = (0, 0);
        for value in [0xFF, 0x00, 0x5A] {
            // The sweep starts after the header frame, which ends at byte 253.
            for at in (253..file_length / 2).step_by(41) {
                let path = damaged_copy("sweep", at, 12, value);
                let Ok(damaged) = decode(&path) else {
                    refused += 1;
                    continue;
                };
                loaded += 1;
                assert_eq!(
                    damaged.length_samples, whole.length_samples,
                    "12 bytes of {value:#04x} at {at} changed the length of the audio"
                );
                let largest_difference = whole.buffer[tail..]
                    .iter()
                    .zip(&damaged.buffer[tail..])
                    .map(|(a, b)| (a - b).abs())
                    .fold(0.0f32, f32::max);
                assert!(
                    largest_difference < 0.05,
                    "12 bytes of {value:#04x} at {at} moved or changed the end of the audio by {largest_difference}"
                );
            }
        }
        // Both outcomes must occur, or the sweep is not testing what it says.
        assert!(refused > 0, "no damaged file was refused");
        assert!(loaded > 0, "no damaged file loaded");
    }

    #[test]
    fn damage_in_the_header_frame_never_gives_more_audio_than_the_file_has() {
        let whole = decode(&fixture("sine_440_mono.mp3")).expect("decode the fixture");
        for value in [0xFF, 0x00, 0x5A] {
            for at in (44..253).step_by(5) {
                let Ok(damaged) = decode(&damaged_copy("header", at, 12, value)) else {
                    continue;
                };
                assert!(
                    damaged.length_samples <= 23 * 1152,
                    "12 bytes of {value:#04x} at {at} gave {} samples from 22 frames",
                    damaged.length_samples
                );
                // At most the silence the header can state is cut wrong.
                assert!(
                    damaged.length_samples + 2 * 4095 >= whole.length_samples,
                    "12 bytes of {value:#04x} at {at} left {} samples of {}",
                    damaged.length_samples,
                    whole.length_samples
                );
            }
        }
    }

    #[test]
    fn a_file_with_a_broken_chain_of_frames_says_that_it_is_damaged() {
        // Twelve bytes of 0xFF across the start of a frame.
        let error = decode(&damaged_copy("chain", 1296, 12, 0xFF)).expect_err("the chain of frames is broken");
        assert!(error.to_string().contains("the MP3 file is damaged"), "the error says: {error}");
    }

    #[test]
    fn a_file_with_a_damaged_first_frame_is_refused() {
        // Twelve bytes over the start of the second frame, and twelve bytes of
        // zero over the start of the first. Each loses the header frame or
        // the frame after it, and with it the place where the audio begins.
        for (at, value) in [(252, 0xFF), (44, 0x00)] {
            let Err(error) = decode(&damaged_copy("start", at, 12, value)) else {
                panic!("a file with 12 bytes of {value:#04x} at {at} loaded");
            };
            assert!(error.to_string().contains("the MP3 file is damaged"), "the error says: {error}");
        }
    }

    #[test]
    fn a_file_that_states_a_wrong_number_of_frames_loads_all_of_its_audio() {
        let whole = decode(&fixture("sine_440_mono.mp3")).expect("decode the fixture");
        for stated in [0u32, 1, 2, 1000, u32::MAX] {
            let mut bytes = std::fs::read(fixture("sine_440_mono.mp3")).expect("read the fixture");
            bytes[73..77].copy_from_slice(&stated.to_be_bytes());
            let path = scratch("count").join(format!("states_{stated}_frames.mp3"));
            std::fs::write(&path, bytes).expect("write the file");

            let loaded = decode(&path).unwrap_or_else(|error| panic!("a file that states {stated} frames: {error}"));
            // All of the audio is there, after the silence the encoder put
            // in front of it. Nothing longer than the file's frames is made.
            assert!(loaded.length_samples >= whole.length_samples, "states {stated}: {} samples", loaded.length_samples);
            assert!(loaded.length_samples <= 23 * 1152, "states {stated}: {} samples", loaded.length_samples);
            let found_at = (0..=loaded.length_samples - whole.length_samples).find(|&shift| {
                whole.buffer.iter().zip(&loaded.buffer[shift..]).all(|(a, b)| (a - b).abs() < 1e-3)
            });
            assert!(found_at.is_some(), "states {stated}: the audio of the whole file is not in the result");
        }
    }

    #[test]
    fn a_very_short_file_is_as_long_as_the_audio_that_was_encoded() {
        // 20 ms and 50 ms of a tone, written by LAME. Each is only two or
        // three frames, most of which is the encoder's silence.
        for (name, samples) in [("short_20ms_lame.mp3", 882), ("short_50ms_lame.mp3", 2205)] {
            let sample = decode(&fixture(name)).expect("decode the short fixture");
            assert_eq!(sample.length_samples, samples, "{name}");
            // The tone starts at once: the first 5 ms are not silence.
            let start = &sample.buffer[..220];
            let level = (start.iter().map(|x| x * x).sum::<f32>() / start.len() as f32).sqrt();
            assert!(level > 0.1, "{name} starts with silence, level {level}");
        }
    }

    #[test]
    fn padding_between_a_tag_and_the_audio_is_fine() {
        let whole = decode(&fixture("sine_440_mono.mp3")).expect("decode the fixture");
        let bytes = std::fs::read(fixture("sine_440_mono.mp3")).expect("read the fixture");
        let tag_end = end_of_leading_tags(&bytes);
        let mut padded = bytes[..tag_end].to_vec();
        padded.extend(std::iter::repeat(0u8).take(300));
        padded.extend_from_slice(&bytes[tag_end..]);
        let path = scratch("padding").join("zeros_after_the_tag.mp3");
        std::fs::write(&path, padded).expect("write the file");
        assert_eq!(decode(&path).expect("a file with padding loads").buffer, whole.buffer);
    }

    #[test]
    fn the_length_a_file_states_never_sizes_the_result() {
        // The header says the file has 1000 frames, and one frame is damaged.
        let mut bytes = std::fs::read(fixture("sine_440_mono.mp3")).expect("read the fixture");
        bytes[73..77].copy_from_slice(&1000u32.to_be_bytes());
        for at in [260, 1296] {
            let mut damaged = bytes.clone();
            for byte in &mut damaged[at..at + 12] {
                *byte = 0xFF;
            }
            let path = scratch("stated").join(format!("thousand_frames_{at}.mp3"));
            std::fs::write(&path, damaged).expect("write the file");
            if let Ok(sample) = decode(&path) {
                assert!(
                    sample.length_samples < 30_000,
                    "a file with half a second of audio loaded as {} samples",
                    sample.length_samples
                );
            }
        }
    }

    #[test]
    fn bytes_after_the_last_frame_that_are_not_audio_are_ignored() {
        let whole = decode(&fixture("sine_440_mono.mp3")).expect("decode the fixture");
        let mut bytes = std::fs::read(fixture("sine_440_mono.mp3")).expect("read the fixture");
        bytes.extend_from_slice(b"TAG");
        // A tag with bytes that look like the start of a frame here and there.
        let mut state = 0x2545_F491_4F6C_DD1Du64;
        bytes.extend((0..8000).map(|i| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            if i % 97 == 0 { 0xFF } else if i % 97 == 1 { 0xFB } else { (state >> 24) as u8 }
        }));
        let path = scratch("trailer").join("with_a_tag.mp3");
        std::fs::write(&path, bytes).expect("write the file");

        let tagged = decode(&path).expect("a file with a tag after its audio loads");
        assert_eq!(tagged.length_samples, whole.length_samples);
        assert_eq!(tagged.buffer, whole.buffer);
    }

    #[test]
    fn the_frames_of_both_fixtures_follow_one_another() {
        for name in ["sine_440_mono.mp3", "sine_440_660_stereo.mp3"] {
            let bytes = std::fs::read(fixture(name)).expect("read the fixture");
            assert_eq!(
                frame_chain(&bytes),
                FrameChain::Whole { end: bytes.len(), header_fits: true },
                "{name} is a whole file"
            );
        }
    }

    #[test]
    fn a_file_that_changes_its_sample_rate_part_way_fails_to_load() {
        let mut bytes = std::fs::read(fixture("sine_440_mono.mp3")).expect("read the mono fixture");
        bytes.extend(std::fs::read(fixture("sine_440_660_stereo.mp3")).expect("read the stereo fixture"));
        let path = scratch("changing").join("mono_then_stereo.mp3");
        std::fs::write(&path, bytes).expect("write the joined file");

        let Err(error) = decode(&path) else {
            panic!("a file that is mono at 44.1 kHz and then stereo at 48 kHz must not load as one sample");
        };
        assert!(error.to_string().contains("changes its sample rate"), "the error says: {error}");
    }

    #[test]
    fn the_shared_loader_reads_an_mp3_and_a_wav_by_their_content() {
        let mp3 = SampleData::load(&fixture("sine_440_mono.mp3")).expect("load the MP3");
        assert_eq!(mp3.sample_rate, 44_100);

        // A WAV file with an `.mp3` name is still read as a WAV file.
        let dir = std::env::temp_dir().join(format!("lovelace_mp3_loader_{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        let misnamed = dir.join("really_a_wav.mp3");
        crate::write_wav(&misnamed, &[0.0, 0.5, -0.5, 0.25], 22_050, 1).expect("write the WAV");
        let wav = SampleData::load(&misnamed).expect("load the misnamed WAV");
        assert_eq!(wav.sample_rate, 22_050);
        assert_eq!(wav.length_samples, 4);
    }

    #[test]
    fn the_shared_loader_reads_flac_and_aiff_files() {
        for name in ["sine_440_660_stereo.flac", "sine_440_660_stereo.aiff"] {
            let sample = SampleData::load(&fixture(name)).unwrap_or_else(|error| panic!("load {name}: {error}"));
            assert_eq!((sample.sample_rate, sample.channels, sample.length_samples), (44_100, 2, 4_410), "{name}");
            let left: Vec<f32> = sample.buffer.iter().step_by(2).copied().collect();
            let right: Vec<f32> = sample.buffer.iter().skip(1).step_by(2).copied().collect();
            assert!((tone_hz(&left, 44_100) - 440.0).abs() < 15.0, "{name}: the left channel is 440 Hz");
            assert!((tone_hz(&right, 44_100) - 660.0).abs() < 15.0, "{name}: the right channel is 660 Hz");
            let peak = left.iter().fold(0f32, |max, s| max.max(s.abs()));
            assert!((peak - 16_000.0 / 32_768.0).abs() < 0.01, "{name}: the left channel keeps its level, peak {peak}");
        }
    }

    #[test]
    fn a_file_that_is_neither_wav_nor_mp3_is_refused_with_a_reason() {
        let dir = std::env::temp_dir().join(format!("lovelace_mp3_refuse_{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        let text = dir.join("notes.txt");
        std::fs::write(&text, "not audio at all").expect("write the text file");
        let error = SampleData::load(&text).expect_err("a text file is not audio");
        assert_eq!(error.to_string(), "unsupported format: the file is not a WAV, MP3, FLAC or AIFF file");

        let fake = dir.join("fake.mp3");
        std::fs::write(&fake, "not audio at all").expect("write the fake MP3");
        assert!(SampleData::load(&fake).is_err(), "a text file named .mp3 must not load");
    }

    #[test]
    fn mp3_is_told_from_other_files_by_its_first_bytes() {
        assert!(looks_like_mp3(b"ID3\x04"));
        assert!(looks_like_mp3(&[0xFF, 0xFB, 0x90, 0x00]));
        assert!(!looks_like_mp3(b"RIFF"));
        assert!(!looks_like_mp3(b"fLaC"));
        assert!(!looks_like_mp3(&[]));
    }
}

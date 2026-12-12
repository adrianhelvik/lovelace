//! Writes rendered audio to WAV, FLAC or MP3, with TPDF dither for integer
//! formats and an optional loudness normalisation.
//!
//! MP3 is for demos. The encoder is `rusty_mp3`, pure Rust under the Apache
//! 2.0 licence, so the app ships it without the relinking duty LAME's LGPL
//! brings. MP3's patents expired in 2017.
//!
//! The normalisation applies one constant gain to the whole file. The gain
//! reaches the loudness target unless that would push the true peak over the
//! ceiling. In that case the ceiling wins, and the report carries the
//! loudness the file actually reached.

use crate::loudness;
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::Path;

/// The file format of an export.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ExportFormat {
    #[default]
    #[serde(rename = "wav16")]
    Wav16,
    #[serde(rename = "wav24")]
    Wav24,
    #[serde(rename = "wav32f")]
    Wav32Float,
    #[serde(rename = "flac16")]
    Flac16,
    #[serde(rename = "flac24")]
    Flac24,
    #[serde(rename = "mp3-320")]
    Mp3_320,
    #[serde(rename = "mp3-256")]
    Mp3_256,
    #[serde(rename = "mp3-192")]
    Mp3_192,
}

impl ExportFormat {
    /// Bits per sample of an integer format. `None` for float.
    fn integer_bits(self) -> Option<u32> {
        match self {
            ExportFormat::Wav16 | ExportFormat::Flac16 => Some(16),
            ExportFormat::Wav24 | ExportFormat::Flac24 => Some(24),
            ExportFormat::Wav32Float | ExportFormat::Mp3_320 | ExportFormat::Mp3_256 | ExportFormat::Mp3_192 => None,
        }
    }

    /// The bitrate of an MP3 format, in kbit/s.
    fn mp3_kbps(self) -> Option<u32> {
        match self {
            ExportFormat::Mp3_320 => Some(320),
            ExportFormat::Mp3_256 => Some(256),
            ExportFormat::Mp3_192 => Some(192),
            _ => None,
        }
    }

    /// The highest sample rate the format holds.
    pub fn max_sample_rate(self) -> u32 {
        if self.mp3_kbps().is_some() { 48_000 } else { 192_000 }
    }

    /// The usual file extension, without the dot.
    pub fn extension(self) -> &'static str {
        match self {
            ExportFormat::Flac16 | ExportFormat::Flac24 => "flac",
            ExportFormat::Mp3_320 | ExportFormat::Mp3_256 | ExportFormat::Mp3_192 => "mp3",
            _ => "wav",
        }
    }
}

/// The default true-peak ceiling of a normalisation, in dBTP.
pub const DEFAULT_CEILING_DBTP: f64 = -1.0;

fn default_ceiling() -> f64 {
    DEFAULT_CEILING_DBTP
}

/// A loudness target for the whole file.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
pub struct Normalize {
    pub target_lufs: f64,
    #[serde(default = "default_ceiling")]
    pub ceiling_dbtp: f64,
}

/// How to write an export. Every field is optional in JSON. Without options
/// an export is a dithered 16-bit WAV at the level of the mix.
#[derive(Clone, Copy, Debug, Default, PartialEq, Deserialize)]
pub struct ExportOptions {
    #[serde(default)]
    pub format: ExportFormat,
    #[serde(default)]
    pub normalize: Option<Normalize>,
    /// The rate the engine renders the export at. `None` is 44.1 kHz.
    #[serde(default)]
    pub sample_rate: Option<u32>,
}

/// The rates an export can be rendered at.
pub const EXPORT_RATES: [u32; 3] = [44_100, 48_000, 96_000];

impl ExportOptions {
    /// The rate to render at: the chosen one when the format holds it, or
    /// else the highest rate the format holds below it.
    pub fn render_rate(&self) -> u32 {
        let chosen = self.sample_rate.filter(|r| EXPORT_RATES.contains(r)).unwrap_or(crate::audio::SAMPLE_RATE);
        let max = self.format.max_sample_rate();
        if chosen <= max { chosen } else { EXPORT_RATES.iter().copied().filter(|r| *r <= max).max().unwrap_or(crate::audio::SAMPLE_RATE) }
    }
}

/// What an export wrote. Loudness and peak describe the file after the gain.
/// Minus infinity (silence) is `null`.
#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct ExportReport {
    pub path: String,
    pub format: ExportFormat,
    pub sample_rate: u32,
    pub channels: u16,
    pub duration_seconds: f64,
    pub integrated_lufs: Option<f64>,
    pub loudness_range_lu: f64,
    pub true_peak_dbtp: Option<f64>,
    /// The gain applied to the whole file, in dB. Zero without normalisation.
    pub gain_db: f64,
    /// True when the true-peak ceiling kept the file under its target.
    pub ceiling_limited: bool,
}

/// The gain that brings audio at `integrated` LUFS with `true_peak` dBTP to
/// the target, held under the ceiling. Returns the gain in dB and whether
/// the ceiling lowered it. Silence gets no gain.
pub fn normalization_gain(integrated: f64, true_peak: f64, normalize: &Normalize) -> (f64, bool) {
    if !integrated.is_finite() {
        return (0.0, false);
    }
    let wanted = normalize.target_lufs - integrated;
    if true_peak.is_finite() && true_peak + wanted > normalize.ceiling_dbtp {
        (normalize.ceiling_dbtp - true_peak, true)
    } else {
        (wanted, false)
    }
}

fn apply_gain(samples: &mut [f32], gain_db: f64) {
    if gain_db == 0.0 {
        return;
    }
    let gain = 10f64.powf(gain_db / 20.0);
    for s in samples {
        *s = (*s as f64 * gain) as f32;
    }
}

/// Applies the normalisation of `options` to `samples` and returns the gain
/// in dB and whether the ceiling lowered it.
///
/// Gain moves blocks across the absolute gating threshold of -70 LUFS, so
/// the loudness after the gain can differ from the target by a little. Up to
/// three corrections close that gap, each one kept under the ceiling.
fn normalize_in_place(
    samples: &mut [f32],
    channels: usize,
    sample_rate: u32,
    normalize: &Normalize,
) -> (f64, bool) {
    let integrated = loudness::integrated_loudness(samples, channels, sample_rate);
    let peak = loudness::amplitude_to_db(loudness::true_peak(samples, channels));
    let (mut total, mut limited) = normalization_gain(integrated, peak, normalize);
    apply_gain(samples, total);
    if limited {
        return (total, true);
    }
    for _ in 0..3 {
        let reached = loudness::integrated_loudness(samples, channels, sample_rate);
        if !reached.is_finite() || (reached - normalize.target_lufs).abs() < 0.02 {
            break;
        }
        let peak = loudness::amplitude_to_db(loudness::true_peak(samples, channels));
        let (step, step_limited) = normalization_gain(reached, peak, normalize);
        apply_gain(samples, step);
        total += step;
        if step_limited {
            limited = true;
            break;
        }
    }
    (total, limited)
}

/// The gain in dB that normalising `samples` would apply, and whether the
/// ceiling lowered it. Stems use the gain of their mix, so they still add up
/// to the normalised mix.
pub fn normalization_of(samples: &[f32], channels: u16, sample_rate: u32, normalize: &Normalize) -> (f64, bool) {
    let mut buffer = samples.to_vec();
    normalize_in_place(&mut buffer, channels.max(1) as usize, sample_rate, normalize)
}

/// Writes interleaved `samples` to `path` in the format of `options`, after
/// any normalisation, and returns what it wrote.
pub fn write_audio(
    path: &Path,
    samples: &[f32],
    sample_rate: u32,
    channels: u16,
    options: &ExportOptions,
) -> Result<ExportReport, String> {
    let ch = channels.max(1) as usize;
    let mut buffer = samples.to_vec();
    let (gain_db, ceiling_limited) = match &options.normalize {
        Some(normalize) => normalize_in_place(&mut buffer, ch, sample_rate, normalize),
        None => (0.0, false),
    };
    finish_export(path, &buffer, sample_rate, channels, options.format, gain_db, ceiling_limited)
}

/// Writes `samples` after a gain chosen elsewhere, and returns what it wrote.
pub fn write_audio_at_gain(
    path: &Path,
    samples: &[f32],
    sample_rate: u32,
    channels: u16,
    format: ExportFormat,
    gain_db: f64,
    ceiling_limited: bool,
) -> Result<ExportReport, String> {
    let mut buffer = samples.to_vec();
    apply_gain(&mut buffer, gain_db);
    finish_export(path, &buffer, sample_rate, channels, format, gain_db, ceiling_limited)
}

fn finish_export(
    path: &Path,
    buffer: &[f32],
    sample_rate: u32,
    channels: u16,
    format: ExportFormat,
    gain_db: f64,
    ceiling_limited: bool,
) -> Result<ExportReport, String> {
    write_samples(path, buffer, sample_rate, channels, format)?;
    let measured = loudness::measure(buffer, channels.max(1) as usize, sample_rate);
    Ok(ExportReport {
        path: path.to_string_lossy().into_owned(),
        format,
        sample_rate,
        channels,
        duration_seconds: measured.duration_seconds,
        integrated_lufs: measured.integrated_lufs,
        loudness_range_lu: measured.loudness_range_lu,
        true_peak_dbtp: measured.true_peak_dbtp,
        gain_db,
        ceiling_limited,
    })
}

/// Writes the samples as they are, in `format`.
pub fn write_samples(
    path: &Path,
    samples: &[f32],
    sample_rate: u32,
    channels: u16,
    format: ExportFormat,
) -> Result<(), String> {
    let bytes = match format {
        ExportFormat::Wav16 | ExportFormat::Wav24 => {
            let bits = format.integer_bits().unwrap_or(16);
            wav_pcm_bytes(samples, bits, sample_rate, channels)?
        }
        ExportFormat::Wav32Float => wav_float_bytes(samples, sample_rate, channels)?,
        ExportFormat::Flac16 | ExportFormat::Flac24 => {
            let bits = format.integer_bits().unwrap_or(16);
            let pcm: Vec<_> = quantize(samples, bits).collect();
            flac_bytes(&pcm, bits, sample_rate, channels)?
        }
        ExportFormat::Mp3_320 | ExportFormat::Mp3_256 | ExportFormat::Mp3_192 => {
            mp3_bytes(samples, sample_rate, channels, format.mp3_kbps().unwrap_or(320))?
        }
    };
    let mut file = std::fs::File::create(path)
        .map_err(|e| format!("Lovelace could not create {}. {e}.", path.display()))?;
    file.write_all(&bytes)
        .map_err(|e| format!("Lovelace could not write {}. {e}.", path.display()))
}

/// The seed of the dither noise. Every export starts from it, so the same
/// audio gives the same file.
const DITHER_SEED: u64 = 0x4C6F_7665_6C61_6365;

/// A small, fast generator for the dither noise (SplitMix64).
struct DitherNoise(u64);

impl DitherNoise {
    fn next_unit(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^= z >> 31;
        (z >> 11) as f64 / (1u64 << 53) as f64
    }

    /// Triangular noise between -1 and 1, in steps of the output.
    fn triangular(&mut self) -> f64 {
        self.next_unit() - self.next_unit()
    }
}

/// Converts float samples to integers of `bits` bits with TPDF dither of
/// one step peak, rounding to the nearest step. Full scale 1.0 maps to
/// 2^(bits-1), and the result is held inside the integer range.
fn quantize(samples: &[f32], bits: u32) -> impl Iterator<Item = i32> + '_ {
    let scale = (1i64 << (bits - 1)) as f64;
    let max = scale - 1.0;
    let mut noise = DitherNoise(DITHER_SEED);
    samples
        .iter()
        .map(move |&s| (s as f64 * scale + noise.triangular()).round().clamp(-scale, max) as i32)
}

/// Constant-bitrate MP3 with a gapless Info tag, so a player trims the
/// encoder's delay and the file is as long as the song.
fn mp3_bytes(samples: &[f32], sample_rate: u32, channels: u16, kbps: u32) -> Result<Vec<u8>, String> {
    let mut encoder = rusty_mp3::Mp3Encoder::new(rusty_mp3::Mp3EncoderConfig { bitrate_kbps: kbps, vbr_quality: None });
    encoder
        .push_pcm_f32(samples, channels, sample_rate)
        .map_err(|_| format!("MP3 holds 32, 44.1 or 48 kHz, not {} kHz. Export at 44.1 or 48 kHz.", sample_rate as f64 / 1000.0))?;
    encoder.finish();
    let mut out = Vec::new();
    while let Ok(packet) = encoder.next_packet() {
        out.extend_from_slice(&packet);
    }
    Ok(out)
}

fn riff_size(data_bytes: usize, header_bytes: usize) -> Result<u32, String> {
    u32::try_from(header_bytes + data_bytes + data_bytes % 2)
        .map_err(|_| "The export is too long for a WAV file, which holds at most 4 GB.".to_string())
}

/// Integer PCM with the same deterministic dither for file and inline exports.
pub(crate) fn wav_pcm_bytes(samples: &[f32], bits: u32, sample_rate: u32, channels: u16) -> Result<Vec<u8>, String> {
    let bytes_per_sample = (bits / 8) as usize;
    let data_bytes = samples.len() * bytes_per_sample;
    // "WAVE" + fmt chunk (8 + 16) + data chunk header (8).
    let riff = riff_size(data_bytes, 4 + 24 + 8)?;
    let mut out = Vec::with_capacity(data_bytes + 44);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&riff.to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    push_format_fields(&mut out, sample_rate, channels, bits);
    out.extend_from_slice(b"data");
    out.extend_from_slice(&(data_bytes as u32).to_le_bytes());
    for s in quantize(samples, bits) {
        out.extend_from_slice(&s.to_le_bytes()[..bytes_per_sample]);
    }
    if data_bytes % 2 == 1 {
        out.push(0);
    }
    Ok(out)
}

pub(crate) fn wav_float_bytes(samples: &[f32], sample_rate: u32, channels: u16) -> Result<Vec<u8>, String> {
    let data_bytes = samples.len() * 4;
    // "WAVE" + fmt chunk (8 + 18) + fact chunk (8 + 4) + data chunk header (8).
    let riff = riff_size(data_bytes, 4 + 26 + 12 + 8)?;
    let frames = (samples.len() / channels.max(1) as usize) as u32;
    let mut out = Vec::with_capacity(data_bytes + 58);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&riff.to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&18u32.to_le_bytes());
    out.extend_from_slice(&3u16.to_le_bytes());
    push_format_fields(&mut out, sample_rate, channels, 32);
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(b"fact");
    out.extend_from_slice(&4u32.to_le_bytes());
    out.extend_from_slice(&frames.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&(data_bytes as u32).to_le_bytes());
    for &s in samples {
        out.extend_from_slice(&s.to_le_bytes());
    }
    Ok(out)
}

/// Channels, sample rate, byte rate, block align and bits per sample.
fn push_format_fields(out: &mut Vec<u8>, sample_rate: u32, channels: u16, bits: u32) {
    let block_align = channels as u32 * bits / 8;
    out.extend_from_slice(&channels.to_le_bytes());
    out.extend_from_slice(&sample_rate.to_le_bytes());
    out.extend_from_slice(&(sample_rate * block_align).to_le_bytes());
    out.extend_from_slice(&(block_align as u16).to_le_bytes());
    out.extend_from_slice(&(bits as u16).to_le_bytes());
}

fn flac_bytes(samples: &[i32], bits: u32, sample_rate: u32, channels: u16) -> Result<Vec<u8>, String> {
    use flacenc::component::BitRepr;
    use flacenc::error::Verify;
    let config = flacenc::config::Encoder::default()
        .into_verified()
        .map_err(|(_, e)| format!("The FLAC encoder settings are not valid. {e:?}"))?;
    let source = flacenc::source::MemSource::from_samples(
        samples,
        channels as usize,
        bits as usize,
        sample_rate as usize,
    );
    let mut stream = flacenc::encode_with_fixed_block_size(&config, source, config.block_size)
        .map_err(|e| format!("The FLAC encoder failed. {e:?}"))?;
    // The FLAC format leaves the last block out of the minimum block size.
    // flacenc counts it, so a stream whose last block is short reads as one
    // with variable block sizes, and strict decoders such as symphonia then
    // refuse its frames. Every block but the last has the configured size.
    if stream.frame_count() > 1 {
        stream
            .stream_info_mut()
            .set_block_sizes(config.block_size, config.block_size)
            .map_err(|e| format!("The FLAC block size is not valid. {e:?}"))?;
    }
    let mut sink = flacenc::bitsink::ByteSink::new();
    stream
        .write(&mut sink)
        .map_err(|e| format!("The FLAC encoder could not write its output. {e:?}"))?;
    Ok(sink.as_slice().to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;
    use lovelace::analysis::signals::stereo_sine;

    const RATE: u32 = 44_100;

    /// Decodes a file with symphonia into interleaved f32 samples, and
    /// returns them with the sample rate, channel count and bits per sample.
    fn decode(path: &Path) -> (Vec<f32>, u32, usize, Option<u32>) {
        use symphonia::core::audio::SampleBuffer;
        use symphonia::core::codecs::DecoderOptions;
        use symphonia::core::formats::FormatOptions;
        use symphonia::core::io::MediaSourceStream;
        use symphonia::core::meta::MetadataOptions;
        use symphonia::core::probe::Hint;

        let file = std::fs::File::open(path).unwrap();
        let stream = MediaSourceStream::new(Box::new(file), Default::default());
        let mut hint = Hint::new();
        if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
            hint.with_extension(ext);
        }
        let probed = symphonia::default::get_probe()
            .format(&hint, stream, &FormatOptions { enable_gapless: true, ..Default::default() }, &MetadataOptions::default())
            .unwrap_or_else(|e| panic!("probe {}: {e}", path.display()));
        let mut format = probed.format;
        let track = format.default_track().unwrap().clone();
        let params = &track.codec_params;
        let rate = params.sample_rate.unwrap();
        let channels = params.channels.unwrap().count();
        let bits = params.bits_per_sample;
        let mut decoder = symphonia::default::get_codecs()
            .make(params, &DecoderOptions::default())
            .unwrap();
        let mut out = Vec::new();
        while let Ok(packet) = format.next_packet() {
            let decoded = decoder.decode(&packet).unwrap();
            let mut buf = SampleBuffer::<f32>::new(decoded.capacity() as u64, *decoded.spec());
            buf.copy_interleaved_ref(decoded);
            out.extend_from_slice(buf.samples());
        }
        (out, rate, channels, bits)
    }

    fn temp_dir(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("lovelace_export_{tag}_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// A stereo test signal with different content in each channel.
    fn music(seconds: f64) -> Vec<f32> {
        let left = stereo_sine(440.0, -6.0, seconds, RATE);
        let right = stereo_sine(661.0, -12.0, seconds, RATE);
        left.chunks_exact(2)
            .zip(right.chunks_exact(2))
            .flat_map(|(l, r)| [l[0], r[0]])
            .collect()
    }

    #[test]
    fn every_format_decodes_back_to_the_samples_within_its_bit_depth() {
        let dir = temp_dir("round_trip");
        let samples = music(0.5);
        for (format, bits, tolerance) in [
            (ExportFormat::Wav16, Some(16), 1.5 / 32768.0),
            (ExportFormat::Wav24, Some(24), 1.5 / 8_388_608.0),
            (ExportFormat::Wav32Float, None, 0.0),
            (ExportFormat::Flac16, Some(16), 1.5 / 32768.0),
            (ExportFormat::Flac24, Some(24), 1.5 / 8_388_608.0),
        ] {
            let path = dir.join(format!("{format:?}.{}", format.extension()));
            let options = ExportOptions { format, normalize: None, sample_rate: None };
            let report = write_audio(&path, &samples, RATE, 2, &options).unwrap();
            let (decoded, rate, channels, decoded_bits) = decode(&path);
            assert_eq!((rate, channels), (RATE, 2), "{format:?}");
            assert_eq!(decoded_bits, bits, "{format:?}");
            assert_eq!(decoded.len(), samples.len(), "{format:?}");
            let worst = samples
                .iter()
                .zip(&decoded)
                .fold(0f32, |m, (a, b)| m.max((a - b).abs()));
            assert!(worst <= tolerance, "{format:?}: worst error {worst}, allowed {tolerance}");
            assert_eq!(report.format, format);
            assert!((report.duration_seconds - 0.5).abs() < 1e-3, "{report:?}");
        }
    }

    /// A demo as MP3: the file decodes, is as long as the song within one
    /// MP3 frame, and is within 0.5 LU of the WAV.
    #[test]
    fn an_mp3_decodes_to_the_songs_length_and_loudness() {
        let dir = temp_dir("mp3");
        let samples = music(4.0);
        let wav = write_audio(&dir.join("song.wav"), &samples, RATE, 2, &ExportOptions::default()).unwrap();
        for format in [ExportFormat::Mp3_320, ExportFormat::Mp3_256, ExportFormat::Mp3_192] {
            let path = dir.join(format!("{format:?}.{}", format.extension()));
            assert_eq!(format.extension(), "mp3");
            let report = write_audio(&path, &samples, RATE, 2, &ExportOptions { format, normalize: None, sample_rate: None }).unwrap();
            let (decoded, rate, channels, _) = decode(&path);
            assert_eq!((rate, channels), (RATE, 2), "{format:?}");
            let frames = (decoded.len() / 2) as i64 - (samples.len() / 2) as i64;
            assert!(frames.abs() <= 1152, "{format:?}: the decoded file is {frames} frames off the song's length");
            let decoded_loudness = loudness::measure(&decoded, 2, rate).integrated_lufs.unwrap();
            let wav_loudness = wav.integrated_lufs.unwrap();
            assert!((decoded_loudness - wav_loudness).abs() < 0.5, "{format:?}: {decoded_loudness} LUFS against the WAV's {wav_loudness}");
            assert_eq!(report.format, format);
        }
        let size = |f: ExportFormat| std::fs::metadata(dir.join(format!("{f:?}.mp3"))).unwrap().len();
        assert!(size(ExportFormat::Mp3_320) > size(ExportFormat::Mp3_192), "320 kbit/s is the larger file");
    }

    #[test]
    fn integer_exports_are_dithered() {
        // A DC level of a quarter step. Rounding without dither writes only
        // zeros. With TPDF dither the mean of the output follows the input.
        let quarter_step = 0.25 / 32768.0;
        let samples = vec![quarter_step as f32; 200_000];
        let quantized: Vec<_> = quantize(&samples, 16).collect();
        assert!(quantized.iter().any(|&q| q != 0), "no dither in the output");
        assert!(quantized.iter().all(|&q| (-1..=2).contains(&q)), "dither larger than one step");
        let mean = quantized.iter().map(|&q| q as f64).sum::<f64>() / quantized.len() as f64;
        assert!((mean - 0.25).abs() < 0.01, "mean {mean}");
    }

    #[test]
    fn an_export_is_the_same_file_every_time() {
        let dir = temp_dir("reproducible");
        let samples = music(0.3);
        for format in [ExportFormat::Wav16, ExportFormat::Wav24, ExportFormat::Flac16, ExportFormat::Flac24] {
            let options = ExportOptions { format, normalize: None, sample_rate: None };
            let a = dir.join(format!("a.{}", format.extension()));
            let b = dir.join(format!("b.{}", format.extension()));
            write_audio(&a, &samples, RATE, 2, &options).unwrap();
            write_audio(&b, &samples, RATE, 2, &options).unwrap();
            assert_eq!(std::fs::read(&a).unwrap(), std::fs::read(&b).unwrap(), "{format:?}");
        }
    }

    #[test]
    fn normalisation_reaches_the_target_loudness() {
        let dir = temp_dir("normalize_target");
        // -30 dBFS sines are far under -14 LUFS and far from the ceiling.
        let samples = stereo_sine(997.0, -30.0, 8.0, RATE);
        let path = dir.join("target.wav");
        let normalize = Normalize { target_lufs: -14.0, ceiling_dbtp: -1.0 };
        let options = ExportOptions { format: ExportFormat::Wav24, normalize: Some(normalize), sample_rate: None };
        let report = write_audio(&path, &samples, RATE, 2, &options).unwrap();
        assert!(!report.ceiling_limited);
        let (decoded, ..) = decode(&path);
        let reached = loudness::integrated_loudness(&decoded, 2, RATE);
        assert!((reached + 14.0).abs() <= 0.1, "file reads {reached} LUFS");
        assert!((report.integrated_lufs.unwrap() + 14.0).abs() <= 0.1, "{report:?}");
        assert!((report.gain_db - 16.0).abs() < 0.2, "{report:?}");
    }

    #[test]
    fn normalisation_stops_at_the_true_peak_ceiling() {
        let dir = temp_dir("normalize_ceiling");
        // A sine in both channels reads its peak level in LUFS. A target of
        // 0 LUFS needs a true peak of 0 dBTP, over the -1 dBTP ceiling.
        let samples = stereo_sine(997.0, -20.0, 8.0, RATE);
        let path = dir.join("ceiling.wav");
        let normalize = Normalize { target_lufs: 0.0, ceiling_dbtp: -1.0 };
        let options = ExportOptions { format: ExportFormat::Wav32Float, normalize: Some(normalize), sample_rate: None };
        let report = write_audio(&path, &samples, RATE, 2, &options).unwrap();
        assert!(report.ceiling_limited, "{report:?}");
        let (decoded, ..) = decode(&path);
        let peak = loudness::amplitude_to_db(loudness::true_peak(&decoded, 2));
        assert!((peak + 1.0).abs() <= 0.05, "file peaks at {peak} dBTP");
        let reached = loudness::integrated_loudness(&decoded, 2, RATE);
        assert!((reached + 1.0).abs() < 0.1, "{reached}");
        assert!((report.integrated_lufs.unwrap() - reached).abs() < 0.01, "{report:?} vs {reached}");
        assert!((report.true_peak_dbtp.unwrap() + 1.0).abs() <= 0.05, "{report:?}");
    }

    #[test]
    fn normalisation_leaves_silence_alone() {
        let normalize = Normalize { target_lufs: -14.0, ceiling_dbtp: -1.0 };
        assert_eq!(normalization_gain(f64::NEG_INFINITY, f64::NEG_INFINITY, &normalize), (0.0, false));
    }

    #[test]
    fn options_read_from_json_with_every_field_optional() {
        let empty: ExportOptions = serde_json::from_str("{}").unwrap();
        assert_eq!(empty, ExportOptions::default());
        assert_eq!(empty.format, ExportFormat::Wav16);
        let full: ExportOptions =
            serde_json::from_str(r#"{"format":"flac24","normalize":{"target_lufs":-14}}"#).unwrap();
        assert_eq!(full.format, ExportFormat::Flac24);
        assert_eq!(full.normalize, Some(Normalize { target_lufs: -14.0, ceiling_dbtp: -1.0 }));
    }
}

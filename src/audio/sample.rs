//! Sample loading and storage for Lovelace.
//!
//! Provides loading of WAV and MP3 files and sample data management for the
//! sampler.

use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::Arc;

use super::cache::ComputeCache;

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

    /// Load an audio file from disk: a WAV file, or an MP3, FLAC or AIFF
    /// file, which is decoded in memory. The first bytes of the file decide
    /// which it is, so a file with the wrong extension still loads.
    pub fn load(path: &Path) -> Result<Self, SampleError> {
        let mut start = [0u8; 12];
        let mut read = 0;
        let mut file = File::open(path)?;
        while read < start.len() {
            match file.read(&mut start[read..])? {
                0 => break,
                n => read += n,
            }
        }
        if start[..read].starts_with(b"RIFF") {
            return Self::load_wav(path);
        }
        if let Some(kind) = super::lossless::kind(&start[..read]) {
            return super::lossless::decode(path, kind);
        }
        let named_mp3 = path.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("mp3"));
        if named_mp3 || super::mp3::looks_like_mp3(&start[..read]) {
            return super::mp3::decode(path);
        }
        Err(SampleError::UnsupportedFormat("the file is not a WAV, MP3, FLAC or AIFF file".into()))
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
        let mut saw_fmt = false;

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
            let chunk_len = usize::try_from(chunk_size)
                .map_err(|_| SampleError::InvalidFormat("chunk too large".into()))?;
            let pad = (chunk_len & 1) as i64;

            match chunk_id {
                b"fmt " => {
                    if chunk_len < 16 {
                        return Err(SampleError::InvalidFormat(format!(
                            "fmt chunk too small: {} bytes",
                            chunk_len
                        )));
                    }
                    let mut fmt_data = vec![0u8; chunk_len];
                    reader.read_exact(&mut fmt_data)?;
                    if pad == 1 {
                        reader.seek(SeekFrom::Current(1))?;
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
                    saw_fmt = true;
                }
                b"data" => {
                    data_buffer = vec![0u8; chunk_len];
                    reader.read_exact(&mut data_buffer)?;
                    if pad == 1 {
                        reader.seek(SeekFrom::Current(1))?;
                    }
                }
                _ => {
                    // Skip unknown chunks
                    let skip = i64::try_from(chunk_len)
                        .map_err(|_| SampleError::InvalidFormat("chunk size overflow".into()))?;
                    reader.seek(SeekFrom::Current(skip + pad))?;
                }
            }
        }

        if !saw_fmt {
            return Err(SampleError::InvalidFormat("no fmt chunk found".into()));
        }

        if channels == 0 {
            return Err(SampleError::InvalidFormat("WAV channel count must be >= 1".into()));
        }

        if sample_rate == 0 {
            return Err(SampleError::InvalidFormat("WAV sample rate must be > 0".into()));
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
                let mut chunks = data_buffer.chunks_exact(2);
                let out: Vec<f32> = chunks
                    .by_ref()
                    .map(|chunk| {
                        let sample = i16::from_le_bytes([chunk[0], chunk[1]]);
                        sample as f32 / 32768.0
                    })
                    .collect();
                if !chunks.remainder().is_empty() {
                    return Err(SampleError::InvalidFormat(
                        "16-bit PCM data chunk has odd byte count".into(),
                    ));
                }
                out
            }
            (1, 24) => {
                // 24-bit signed PCM
                let mut chunks = data_buffer.chunks_exact(3);
                let out: Vec<f32> = chunks
                    .by_ref()
                    .map(|chunk| {
                        let sign = if chunk[2] & 0x80 != 0 { 0xFF } else { 0x00 };
                        let sample = i32::from_le_bytes([chunk[0], chunk[1], chunk[2], sign]);
                        sample as f32 / 8388608.0
                    })
                    .collect();
                if !chunks.remainder().is_empty() {
                    return Err(SampleError::InvalidFormat(
                        "24-bit PCM data chunk length is not divisible by 3".into(),
                    ));
                }
                out
            }
            (1, 32) => {
                // 32-bit signed PCM
                let mut chunks = data_buffer.chunks_exact(4);
                let out: Vec<f32> = chunks
                    .by_ref()
                    .map(|chunk| {
                        let sample = i32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
                        sample as f32 / 2147483648.0
                    })
                    .collect();
                if !chunks.remainder().is_empty() {
                    return Err(SampleError::InvalidFormat(
                        "32-bit PCM data chunk length is not divisible by 4".into(),
                    ));
                }
                out
            }
            (3, 32) => {
                // 32-bit float
                let mut chunks = data_buffer.chunks_exact(4);
                let out: Vec<f32> = chunks
                    .by_ref()
                    .map(|chunk| f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]))
                    .collect();
                if !chunks.remainder().is_empty() {
                    return Err(SampleError::InvalidFormat(
                        "32-bit float data chunk length is not divisible by 4".into(),
                    ));
                }
                out
            }
            _ => {
                return Err(SampleError::UnsupportedFormat(format!(
                    "audio format {} with {} bits not supported",
                    audio_format, bits_per_sample
                )));
            }
        };

        // A file cut off in the middle of a frame ends with samples for only
        // some of its channels. They are dropped, so every channel has the
        // same length.
        let length_samples = buffer.len() / channels as usize;
        let mut buffer = buffer;
        buffer.truncate(length_samples * channels as usize);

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

/// Samples per single-cycle frame in a Serum-style wavetable WAV. 2048 is the
/// de-facto standard frame length exported by Serum, Vital, Bitwig, etc.: a WAV
/// is read as N consecutive single-cycle frames, each `WAVETABLE_FRAME_SIZE`
/// long, and the morph position sweeps through them. Matches the engine's
/// `MORPH_TABLE_SIZE` so custom frames drop straight into `WavetableMorph`.
pub const WAVETABLE_FRAME_SIZE: usize = 2048;

/// Split a mono waveform into consecutive single-cycle wavetable frames of
/// `WAVETABLE_FRAME_SIZE` samples each.
///
/// A Serum-style wavetable WAV is exactly `N * WAVETABLE_FRAME_SIZE` samples —
/// N single-cycle frames laid end to end. Files whose length is *not* an exact
/// multiple are handled gracefully: the trailing partial frame (fewer than
/// `WAVETABLE_FRAME_SIZE` samples) is **truncated** and dropped, matching how a
/// wavetable importer treats a stray tail. A file with fewer than one full frame
/// is rejected.
///
/// The frames are time-domain single cycles — exactly what `WavetableMorph::
/// from_frames` consumes (it resamples + peak-normalises each). No DFT is needed
/// here: whatever band-limiting the WAV was authored with is preserved, the same
/// pragmatic stand-in for per-octave mip-maps the built-in additive bank uses.
pub fn split_wavetable_frames(mono: &[f32]) -> Result<Vec<Vec<f32>>, SampleError> {
    if mono.len() < WAVETABLE_FRAME_SIZE {
        return Err(SampleError::InvalidFormat(format!(
            "wavetable WAV needs at least {} samples (one single-cycle frame), got {}",
            WAVETABLE_FRAME_SIZE,
            mono.len()
        )));
    }
    let frame_count = mono.len() / WAVETABLE_FRAME_SIZE; // trailing partial frame dropped
    let frames = (0..frame_count)
        .map(|i| mono[i * WAVETABLE_FRAME_SIZE..(i + 1) * WAVETABLE_FRAME_SIZE].to_vec())
        .collect();
    Ok(frames)
}

/// Load a WAV file and split it into single-cycle wavetable frames (mono-summed
/// if stereo). See [`split_wavetable_frames`] for the framing rules.
pub fn load_wavetable_frames(path: &Path) -> Result<Vec<Vec<f32>>, SampleError> {
    let data = SampleData::load_wav(path)?;
    let mono: Vec<f32> = (0..data.length_samples)
        .map(|i| data.get_sample_mono(i as f64))
        .collect();
    split_wavetable_frames(&mono)
}

/// Process-global cache of extracted wavetable frames, keyed by resolved path.
/// Building many synth voices clones the `WavetableMorph` processor (frames and
/// all) rather than re-running the native, so the WAV is normally read + split
/// once per synth definition; the cache additionally coalesces the *same* file
/// used across multiple synths or a graph rebuild, so we never reload/re-split a
/// wavetable we've already seen. Mirrors the intent of sample reuse via `Arc`.
static WAVETABLE_CACHE: std::sync::OnceLock<
    std::sync::Mutex<std::collections::HashMap<String, Arc<Vec<Vec<f32>>>>>,
> = std::sync::OnceLock::new();

/// Load-and-split a wavetable WAV, caching the frames by resolved path so a
/// repeated load is a cheap `Arc` clone rather than a re-read.
pub fn load_wavetable_frames_cached(path: &Path) -> Result<Arc<Vec<Vec<f32>>>, SampleError> {
    let key = path.to_string_lossy().into_owned();
    let cache = WAVETABLE_CACHE.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()));
    if let Ok(map) = cache.lock() {
        if let Some(frames) = map.get(&key) {
            return Ok(Arc::clone(frames));
        }
    }
    let frames = Arc::new(load_wavetable_frames(path)?);
    if let Ok(mut map) = cache.lock() {
        map.insert(key, Arc::clone(&frames));
    }
    Ok(frames)
}

/// Bytes of decoded audio that [`load_audio_cached`] keeps in memory.
const DECODED_FILE_BUDGET_BYTES: usize = 512 * 1024 * 1024;

/// Identifies one version of a file: the same path with another modification
/// time, change time or size is another version.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct FileVersion {
    canonical_path: std::path::PathBuf,
    modified: Option<std::time::SystemTime>,
    /// When the file's content or metadata last changed, as seconds and
    /// nanoseconds. A copy or restore that keeps the modification time still
    /// changes this, and no program can set it back. `None` where the system
    /// does not have it.
    changed: Option<(i64, i64)>,
    size: u64,
}

#[cfg(unix)]
fn change_time(metadata: &std::fs::Metadata) -> Option<(i64, i64)> {
    use std::os::unix::fs::MetadataExt;
    Some((metadata.ctime(), metadata.ctime_nsec()))
}

#[cfg(not(unix))]
fn change_time(_metadata: &std::fs::Metadata) -> Option<(i64, i64)> {
    None
}

static DECODED_FILES: std::sync::OnceLock<ComputeCache<FileVersion, Arc<SampleData>>> =
    std::sync::OnceLock::new();

/// Load a WAV or MP3 file, reading and decoding it only when this version of
/// it has not been loaded before. A repeated load of an unchanged file returns the
/// same `Arc`. A file that was rewritten has another modification time or size
/// and is decoded again.
///
/// `file()` runs on every render of a song, and decoding a long take takes far
/// longer than the stat call this one needs.
pub fn load_audio_cached(path: &Path) -> Result<Arc<SampleData>, SampleError> {
    let canonical_path = std::fs::canonicalize(path)?;
    let metadata = std::fs::metadata(&canonical_path)?;
    let version = FileVersion {
        canonical_path,
        modified: metadata.modified().ok(),
        changed: change_time(&metadata),
        size: metadata.len(),
    };
    let cache = DECODED_FILES.get_or_init(|| ComputeCache::new(DECODED_FILE_BUDGET_BYTES));
    cache.get_or_try_compute(
        &version,
        |sample| sample.buffer.len() * std::mem::size_of::<f32>(),
        || SampleData::load(&version.canonical_path).map(Arc::new),
    )
}

static ANALYSED_FILES: std::sync::OnceLock<ComputeCache<FileVersion, Arc<crate::audio::beats::BeatAnalysis>>> =
    std::sync::OnceLock::new();

/// The hits and the tempo of an audio file, found once per version of the
/// file, like [`load_audio_cached`]. A file that was rewritten is analysed
/// again.
pub fn analyze_beats_cached(path: &Path) -> Result<Arc<crate::audio::beats::BeatAnalysis>, SampleError> {
    let canonical_path = std::fs::canonicalize(path)?;
    let metadata = std::fs::metadata(&canonical_path)?;
    let version = FileVersion {
        canonical_path,
        modified: metadata.modified().ok(),
        changed: change_time(&metadata),
        size: metadata.len(),
    };
    let cache = ANALYSED_FILES.get_or_init(|| ComputeCache::new(16 * 1024 * 1024));
    cache.get_or_try_compute(
        &version,
        |analysis| analysis.hits.len() * std::mem::size_of::<crate::audio::beats::Hit>() + 64,
        || load_audio_cached(path).map(|sample| Arc::new(crate::audio::beats::analyze(&sample))),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::sync::atomic::{AtomicU64, Ordering};

    static TEST_WAV_COUNTER: AtomicU64 = AtomicU64::new(0);

    fn append_chunk(out: &mut Vec<u8>, id: &[u8; 4], payload: &[u8]) {
        out.extend_from_slice(id);
        out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        out.extend_from_slice(payload);
        if payload.len() & 1 == 1 {
            out.push(0); // RIFF chunk padding to even byte length
        }
    }

    fn make_wav(fmt_payload: Vec<u8>, extra_chunks: Vec<([u8; 4], Vec<u8>)>, data_payload: Vec<u8>) -> Vec<u8> {
        let mut body = Vec::new();
        append_chunk(&mut body, b"fmt ", &fmt_payload);
        for (id, payload) in extra_chunks {
            append_chunk(&mut body, &id, &payload);
        }
        append_chunk(&mut body, b"data", &data_payload);

        let mut wav = Vec::new();
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&((body.len() + 4) as u32).to_le_bytes());
        wav.extend_from_slice(b"WAVE");
        wav.extend_from_slice(&body);
        wav
    }

    fn pcm_fmt(audio_format: u16, channels: u16, sample_rate: u32, bits_per_sample: u16) -> Vec<u8> {
        let byte_rate = sample_rate
            .saturating_mul(channels as u32)
            .saturating_mul(bits_per_sample as u32)
            / 8;
        let block_align = channels.saturating_mul(bits_per_sample) / 8;

        let mut fmt = Vec::with_capacity(16);
        fmt.extend_from_slice(&audio_format.to_le_bytes());
        fmt.extend_from_slice(&channels.to_le_bytes());
        fmt.extend_from_slice(&sample_rate.to_le_bytes());
        fmt.extend_from_slice(&byte_rate.to_le_bytes());
        fmt.extend_from_slice(&block_align.to_le_bytes());
        fmt.extend_from_slice(&bits_per_sample.to_le_bytes());
        fmt
    }

    fn with_temp_wav(bytes: &[u8], f: impl FnOnce(&Path)) {
        let id = TEST_WAV_COUNTER.fetch_add(1, Ordering::SeqCst);
        let pid = std::process::id();
        let path = std::env::temp_dir().join(format!("lovelace_sample_test_{}_{}.wav", pid, id));
        fs::write(&path, bytes).expect("should write temp wav");
        f(&path);
        let _ = fs::remove_file(path);
    }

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

    #[test]
    fn test_load_wav_rejects_zero_channels() {
        let wav = make_wav(
            pcm_fmt(1, 0, 44100, 16),
            Vec::new(),
            vec![0, 0, 0, 0],
        );
        with_temp_wav(&wav, |path| {
            let err = SampleData::load_wav(path).expect_err("zero channels must fail");
            assert!(
                err.to_string().contains("channel count"),
                "unexpected error: {}",
                err
            );
        });
    }

    #[test]
    fn test_load_wav_rejects_small_fmt_chunk() {
        // Deliberately malformed fmt chunk (< 16 bytes).
        let wav = make_wav(
            vec![1, 0, 1, 0, 0, 0, 0, 0],
            Vec::new(),
            vec![0, 0, 0, 0],
        );
        with_temp_wav(&wav, |path| {
            let err = SampleData::load_wav(path).expect_err("small fmt chunk must fail");
            assert!(
                err.to_string().contains("fmt chunk too small"),
                "unexpected error: {}",
                err
            );
        });
    }

    #[test]
    fn test_load_wav_skips_odd_sized_chunks() {
        let wav = make_wav(
            pcm_fmt(1, 1, 44100, 16),
            vec![( *b"JUNK", vec![42])],
            vec![0x00, 0x00, 0xFF, 0x7F], // 0, +32767
        );
        with_temp_wav(&wav, |path| {
            let sample = SampleData::load_wav(path).expect("odd-sized chunk should be skipped");
            assert_eq!(sample.channels, 1);
            assert_eq!(sample.length_samples, 2);
            assert!(sample.buffer[1] > 0.99);
        });
    }

    #[test]
    fn test_load_wav_drops_a_frame_that_lacks_a_channel() {
        // A stereo file cut off after the left sample of its second frame.
        let wav = make_wav(
            pcm_fmt(1, 2, 44100, 16),
            Vec::new(),
            vec![0x00, 0x10, 0x00, 0x20, 0x00, 0x30],
        );
        with_temp_wav(&wav, |path| {
            let sample = SampleData::load_wav(path).expect("the whole frames must load");
            assert_eq!(sample.channels, 2);
            assert_eq!(sample.length_samples, 1);
            assert_eq!(sample.buffer.len(), 2);
        });
    }

    #[test]
    fn test_load_wav_rejects_partial_16bit_frame() {
        let wav = make_wav(
            pcm_fmt(1, 1, 44100, 16),
            Vec::new(),
            vec![0x00, 0x00, 0x01], // not divisible by 2
        );
        with_temp_wav(&wav, |path| {
            let err = SampleData::load_wav(path).expect_err("partial frame must fail");
            assert!(
                err.to_string().contains("odd byte count"),
                "unexpected error: {}",
                err
            );
        });
    }

    /// Build a 32-bit-float mono WAV whose data is `samples`.
    fn float_wav(samples: &[f32]) -> Vec<u8> {
        let mut data = Vec::with_capacity(samples.len() * 4);
        for &s in samples {
            data.extend_from_slice(&s.to_le_bytes());
        }
        make_wav(pcm_fmt(3, 1, 44100, 32), Vec::new(), data)
    }

    #[test]
    fn test_split_wavetable_frames_exact_multiple() {
        // Two full frames → exactly two frames, byte-for-byte.
        let mut mono = vec![0.0f32; WAVETABLE_FRAME_SIZE * 2];
        mono[0] = 0.5;
        mono[WAVETABLE_FRAME_SIZE] = -0.5;
        let frames = split_wavetable_frames(&mono).expect("two frames should split");
        assert_eq!(frames.len(), 2);
        assert_eq!(frames[0].len(), WAVETABLE_FRAME_SIZE);
        assert_eq!(frames[0][0], 0.5);
        assert_eq!(frames[1][0], -0.5);
    }

    #[test]
    fn test_split_wavetable_frames_truncates_partial_tail() {
        // Two full frames plus a stray partial frame → the tail is dropped.
        let mono = vec![0.0f32; WAVETABLE_FRAME_SIZE * 2 + 500];
        let frames = split_wavetable_frames(&mono).expect("should truncate the tail");
        assert_eq!(frames.len(), 2, "partial trailing frame must be dropped");
    }

    #[test]
    fn test_split_wavetable_frames_rejects_too_short() {
        let mono = vec![0.0f32; WAVETABLE_FRAME_SIZE - 1];
        let err = split_wavetable_frames(&mono).expect_err("sub-frame file must fail");
        assert!(err.to_string().contains("one single-cycle frame"), "unexpected: {err}");
    }

    #[test]
    fn test_wavetable_frame_dft_of_sine_is_single_harmonic() {
        // A single-cycle sine frame must have all its energy in the 1st harmonic
        // (a single DFT bin), confirming the frame is a clean single cycle.
        let mut mono = vec![0.0f32; WAVETABLE_FRAME_SIZE];
        for (i, s) in mono.iter_mut().enumerate() {
            *s = (i as f64 / WAVETABLE_FRAME_SIZE as f64 * 2.0 * std::f64::consts::PI).sin() as f32;
        }
        let frames = split_wavetable_frames(&mono).expect("sine frame should split");
        let frame = &frames[0];

        // Single-bin DFT magnitude at harmonic `h` over one cycle.
        let mag = |h: usize| -> f64 {
            let (mut re, mut im) = (0.0f64, 0.0f64);
            for (n, &s) in frame.iter().enumerate() {
                let ph = 2.0 * std::f64::consts::PI * h as f64 * n as f64 / frame.len() as f64;
                re += s as f64 * ph.cos();
                im -= s as f64 * ph.sin();
            }
            (re * re + im * im).sqrt() / frame.len() as f64
        };
        let h1 = mag(1);
        let h2 = mag(2);
        let h3 = mag(3);
        assert!(h1 > 0.4, "fundamental should be strong, got {h1}");
        assert!(h2 < h1 * 0.01, "2nd harmonic should be near zero, got {h2}");
        assert!(h3 < h1 * 0.01, "3rd harmonic should be near zero, got {h3}");
    }

    #[test]
    fn test_load_wavetable_frames_from_wav() {
        let mut samples = vec![0.0f32; WAVETABLE_FRAME_SIZE * 2];
        samples[0] = 0.75;
        let wav = float_wav(&samples);
        with_temp_wav(&wav, |path| {
            let frames = load_wavetable_frames(path).expect("wavetable WAV should load");
            assert_eq!(frames.len(), 2);
            assert!((frames[0][0] - 0.75).abs() < 1e-6);
        });
    }

    #[test]
    fn test_load_wavetable_frames_missing_file_errors() {
        let path = Path::new("/nonexistent/lovelace/does-not-exist.wav");
        let err = load_wavetable_frames(path).expect_err("missing file must error");
        assert!(matches!(err, SampleError::IoError(_)), "expected IO error, got {err}");
    }

    #[test]
    fn test_load_wavetable_frames_cached_reuses() {
        let samples = vec![0.0f32; WAVETABLE_FRAME_SIZE];
        let wav = float_wav(&samples);
        with_temp_wav(&wav, |path| {
            let a = load_wavetable_frames_cached(path).expect("first load");
            let b = load_wavetable_frames_cached(path).expect("cached load");
            assert!(Arc::ptr_eq(&a, &b), "second load should return the cached Arc");
        });
    }

    #[test]
    fn test_load_audio_cached_reuses_an_unchanged_file() {
        let wav = make_wav(pcm_fmt(1, 1, 44100, 16), Vec::new(), vec![0x00, 0x10, 0x00, 0x20]);
        with_temp_wav(&wav, |path| {
            let first = load_audio_cached(path).expect("first load");
            let second = load_audio_cached(path).expect("cached load");
            assert!(Arc::ptr_eq(&first, &second), "an unchanged file must decode once");
            assert_eq!(first.length_samples, 2);
        });
    }

    #[test]
    fn test_load_audio_cached_decodes_a_rewritten_file_again() {
        let short = make_wav(pcm_fmt(1, 1, 44100, 16), Vec::new(), vec![0x00, 0x10, 0x00, 0x20]);
        let long = make_wav(
            pcm_fmt(1, 1, 44100, 16),
            Vec::new(),
            vec![0x00, 0x40, 0x00, 0x20, 0x00, 0x10, 0x00, 0x08],
        );
        with_temp_wav(&short, |path| {
            let before = load_audio_cached(path).expect("first load");
            assert_eq!(before.length_samples, 2);

            fs::write(path, &long).expect("rewrite wav");
            let after = load_audio_cached(path).expect("load after the rewrite");
            assert_eq!(after.length_samples, 4);
            assert_eq!(after.buffer[0], 0x4000 as f32 / 32768.0);
            assert!(!Arc::ptr_eq(&before, &after));
        });
    }

    #[cfg(unix)]
    #[test]
    fn test_load_audio_cached_decodes_a_file_rewritten_with_the_same_size_and_time() {
        let first = make_wav(pcm_fmt(1, 1, 44100, 16), Vec::new(), vec![0x00, 0x10, 0x00, 0x20]);
        let second = make_wav(pcm_fmt(1, 1, 44100, 16), Vec::new(), vec![0x00, 0x40, 0x00, 0x20]);
        with_temp_wav(&first, |path| {
            let modified = fs::metadata(path).expect("metadata").modified().expect("modification time");
            let before = load_audio_cached(path).expect("first load");
            assert_eq!(before.buffer[0], 0x1000 as f32 / 32768.0);

            // A restore from a backup does this: new content, the old size and
            // the old modification time.
            std::thread::sleep(std::time::Duration::from_millis(20));
            fs::write(path, &second).expect("rewrite wav");
            fs::File::options()
                .write(true)
                .open(path)
                .expect("open wav")
                .set_modified(modified)
                .expect("put the modification time back");

            let after = load_audio_cached(path).expect("load after the rewrite");
            assert_eq!(after.buffer[0], 0x4000 as f32 / 32768.0);
        });
    }

    #[test]
    fn test_load_audio_cached_reports_a_missing_file() {
        let path = Path::new("/nonexistent/lovelace/take.wav");
        assert!(matches!(load_audio_cached(path), Err(SampleError::IoError(_))));
    }

    #[test]
    fn test_load_wav_24bit_sign_extension() {
        // One 24-bit sample at minimum value: -8388608 (bytes 00 00 80).
        let wav = make_wav(
            pcm_fmt(1, 1, 44100, 24),
            Vec::new(),
            vec![0x00, 0x00, 0x80],
        );
        with_temp_wav(&wav, |path| {
            let sample = SampleData::load_wav(path).expect("24-bit sample should parse");
            assert_eq!(sample.length_samples, 1);
            assert!(
                sample.buffer[0] <= -0.99,
                "expected near -1.0, got {}",
                sample.buffer[0]
            );
        });
    }
}

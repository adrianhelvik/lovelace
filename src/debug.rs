//! Debug utilities for audio analysis.
//!
//! Provides FFT-based spectrum analysis, harmonic detection, and waveform analysis
//! for debugging the audio pipeline.

use rustfft::{num_complex::Complex, FftPlanner};
use std::f64::consts::PI;

/// Apply Hanning window to samples.
pub fn hanning_window(samples: &[f32]) -> Vec<f32> {
    let n = samples.len();
    if n <= 1 {
        return samples.to_vec();
    }
    samples
        .iter()
        .enumerate()
        .map(|(i, &s)| {
            let w = 0.5 * (1.0 - (2.0 * PI * i as f64 / (n - 1) as f64).cos());
            s * w as f32
        })
        .collect()
}

/// Perform FFT and return magnitude spectrum as (frequency, magnitude) pairs.
pub fn compute_spectrum(samples: &[f32], sample_rate: f64) -> Vec<(f64, f64)> {
    let n = samples.len();
    if n == 0 {
        return vec![];
    }

    let mut planner = FftPlanner::new();
    let fft = planner.plan_fft_forward(n);

    let mut buffer: Vec<Complex<f32>> = samples
        .iter()
        .map(|&s| Complex::new(s, 0.0))
        .collect();

    fft.process(&mut buffer);

    // Convert to magnitude and frequency pairs
    let freq_resolution = sample_rate / n as f64;
    buffer
        .iter()
        .take(n / 2)
        .enumerate()
        .map(|(i, c)| {
            let freq = i as f64 * freq_resolution;
            let magnitude = c.norm() / (n as f32 / 2.0);
            (freq, magnitude as f64)
        })
        .collect()
}

/// Find the dominant frequency near an expected frequency.
pub fn find_dominant_near(spectrum: &[(f64, f64)], expected: f64, tolerance_hz: f64) -> Option<(f64, f64)> {
    spectrum
        .iter()
        .filter(|(f, _)| (*f - expected).abs() <= tolerance_hz)
        .max_by(|a, b| a.1.partial_cmp(&b.1).unwrap())
        .copied()
}

/// Find peaks in spectrum above threshold.
pub fn find_peaks(spectrum: &[(f64, f64)], threshold: f64, min_freq: f64, max_freq: f64) -> Vec<(f64, f64)> {
    let mut peaks = Vec::new();

    for i in 1..spectrum.len().saturating_sub(1) {
        let (freq, mag) = spectrum[i];
        if freq < min_freq || freq > max_freq {
            continue;
        }

        let prev_mag = spectrum[i - 1].1;
        let next_mag = spectrum[i + 1].1;

        // Simple peak detection: higher than neighbors and above threshold
        if mag > prev_mag && mag > next_mag && mag > threshold {
            peaks.push((freq, mag));
        }
    }

    // Sort by magnitude descending
    peaks.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap());
    peaks
}

/// MIDI note to frequency.
pub fn midi_to_freq(midi: u8) -> f64 {
    440.0 * 2.0_f64.powf((midi as f64 - 69.0) / 12.0)
}

/// Frequency to nearest MIDI note name.
pub fn freq_to_note_name(freq: f64) -> String {
    if freq <= 0.0 {
        return "N/A".to_string();
    }
    let midi = 69.0 + 12.0 * (freq / 440.0).log2();
    let midi_rounded = midi.round() as i32;
    let note_names = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
    let note_idx = ((midi_rounded % 12) + 12) % 12;
    let octave = (midi_rounded / 12) - 1;
    format!("{}{}", note_names[note_idx as usize], octave)
}

/// Convert linear amplitude to decibels.
pub fn to_db(linear: f64) -> f64 {
    if linear <= 0.0 {
        return -120.0;
    }
    20.0 * linear.log10()
}

/// Convert decibels to linear amplitude.
pub fn from_db(db: f64) -> f64 {
    10.0_f64.powf(db / 20.0)
}

/// Compute RMS (root mean square) amplitude.
pub fn compute_rms(samples: &[f32]) -> f64 {
    if samples.is_empty() {
        return 0.0;
    }
    let sum_sq: f64 = samples.iter().map(|&s| (s as f64).powi(2)).sum();
    (sum_sq / samples.len() as f64).sqrt()
}

/// Compute peak amplitude.
pub fn compute_peak(samples: &[f32]) -> f64 {
    samples
        .iter()
        .map(|&s| s.abs() as f64)
        .fold(0.0, f64::max)
}

/// Compute spectral centroid (brightness measure).
pub fn spectral_centroid(spectrum: &[(f64, f64)]) -> f64 {
    let total_energy: f64 = spectrum.iter().map(|(_, mag)| mag).sum();
    if total_energy <= 0.0 {
        return 0.0;
    }
    let weighted_sum: f64 = spectrum.iter().map(|(freq, mag)| freq * mag).sum();
    weighted_sum / total_energy
}

/// Compute energy in a frequency band.
pub fn band_energy(spectrum: &[(f64, f64)], low_hz: f64, high_hz: f64) -> f64 {
    spectrum
        .iter()
        .filter(|(freq, _)| *freq >= low_hz && *freq <= high_hz)
        .map(|(_, mag)| mag.powi(2))
        .sum::<f64>()
        .sqrt()
}

/// Count harmonics above a threshold relative to fundamental.
pub fn count_harmonics(spectrum: &[(f64, f64)], fundamental: f64, threshold_db: f64) -> usize {
    // Find fundamental magnitude
    let fund_mag = find_dominant_near(spectrum, fundamental, fundamental * 0.05)
        .map(|(_, m)| m)
        .unwrap_or(0.0);

    if fund_mag <= 0.0 {
        return 0;
    }

    let threshold_linear = fund_mag * 10.0_f64.powf(threshold_db / 20.0);
    let mut count = 0;

    // Check harmonics 2, 3, 4, ... up to Nyquist
    let nyquist = spectrum.last().map(|(f, _)| *f).unwrap_or(22050.0);
    let mut harmonic = 2;

    while fundamental * harmonic as f64 <= nyquist {
        let harm_freq = fundamental * harmonic as f64;
        if let Some((_, mag)) = find_dominant_near(spectrum, harm_freq, harm_freq * 0.05) {
            if mag >= threshold_linear {
                count += 1;
            }
        }
        harmonic += 1;
    }

    count
}

/// Find harmonic peaks in spectrum.
pub fn find_harmonics(
    spectrum: &[(f64, f64)],
    fundamental: f64,
    max_harmonics: usize,
    threshold_db: f64,
) -> Vec<(usize, f64, f64)> {
    let fund_mag = find_dominant_near(spectrum, fundamental, fundamental * 0.05)
        .map(|(_, m)| m)
        .unwrap_or(0.0);

    if fund_mag <= 0.0 {
        return vec![];
    }

    let threshold_linear = fund_mag * 10.0_f64.powf(threshold_db / 20.0);
    let nyquist = spectrum.last().map(|(f, _)| *f).unwrap_or(22050.0);
    let mut harmonics = Vec::new();

    for n in 1..=max_harmonics {
        let harm_freq = fundamental * n as f64;
        if harm_freq > nyquist {
            break;
        }
        if let Some((freq, mag)) = find_dominant_near(spectrum, harm_freq, harm_freq * 0.05) {
            if mag >= threshold_linear || n == 1 {
                harmonics.push((n, freq, mag));
            }
        }
    }

    harmonics
}

/// Render source code to samples.
pub fn render_to_samples(source: &str, duration_secs: f64) -> Result<Vec<f32>, crate::RenderError> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);

    let config = crate::RenderConfig {
        sample_rate: 44100.0,
        channels: 1, // Mono for easier analysis
        duration_seconds: duration_secs,
    };

    // Use unique filename for each call to avoid parallel conflicts
    let id = COUNTER.fetch_add(1, Ordering::SeqCst);
    let temp_file = std::env::temp_dir().join(format!("lovelace_debug_{}.wav", id));
    crate::render(source, &temp_file, config)?;

    // Read back the WAV file
    let data = std::fs::read(&temp_file).map_err(crate::RenderError::Io)?;
    std::fs::remove_file(&temp_file).ok();

    // Skip WAV header (44 bytes) and convert i16 samples to f32
    let samples: Vec<f32> = data[44..]
        .chunks_exact(2)
        .map(|chunk| {
            let sample = i16::from_le_bytes([chunk[0], chunk[1]]);
            sample as f32 / 32768.0
        })
        .collect();

    Ok(samples)
}

/// Wrap a simple synth expression in full song boilerplate.
/// e.g., "sine(440hz)" -> full lovelace program
pub fn wrap_synth(synth_expr: &str) -> String {
    format!(
        r#"synth S = {synth_expr}
pattern p {{ A4:1 }}
track t {{ S plays p }}
section m {{ t }}
song s {{ section m {{ t }} }}
play(s)"#,
        synth_expr = synth_expr
    )
}

/// Detect waveform type from harmonic content.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum DetectedWaveform {
    Sine,
    Saw,
    Square,
    Triangle,
    Unknown,
}

impl std::fmt::Display for DetectedWaveform {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DetectedWaveform::Sine => write!(f, "Sine"),
            DetectedWaveform::Saw => write!(f, "Saw"),
            DetectedWaveform::Square => write!(f, "Square"),
            DetectedWaveform::Triangle => write!(f, "Triangle"),
            DetectedWaveform::Unknown => write!(f, "Unknown"),
        }
    }
}

/// Analyze harmonic content to detect waveform type.
pub fn detect_waveform(spectrum: &[(f64, f64)], fundamental: f64) -> DetectedWaveform {
    let harmonics = find_harmonics(spectrum, fundamental, 20, -40.0);

    if harmonics.is_empty() {
        return DetectedWaveform::Unknown;
    }

    let fund_mag = harmonics.iter()
        .find(|(n, _, _)| *n == 1)
        .map(|(_, _, m)| *m)
        .unwrap_or(0.0);

    if fund_mag <= 0.0 {
        return DetectedWaveform::Unknown;
    }

    // Count harmonics above -40dB
    let harmonic_count = harmonics.len();

    // Check for even harmonics
    let has_even = harmonics.iter().any(|(n, _, _)| n % 2 == 0);

    // Sine: should have only fundamental (1 harmonic)
    if harmonic_count <= 2 {
        return DetectedWaveform::Sine;
    }

    // Square: odd harmonics with 1/n decay
    // Triangle: odd harmonics with 1/n^2 decay
    // Saw: all harmonics with 1/n decay

    if has_even {
        // Has even harmonics -> likely saw
        DetectedWaveform::Saw
    } else {
        // Only odd harmonics
        // Check decay rate to distinguish square (1/n) from triangle (1/n^2)
        if let (Some((_, _, h3_mag)), Some((_, _, h5_mag))) = (
            harmonics.iter().find(|(n, _, _)| *n == 3),
            harmonics.iter().find(|(n, _, _)| *n == 5),
        ) {
            let h3_db = to_db(*h3_mag / fund_mag);
            let h5_db = to_db(*h5_mag / fund_mag);

            // Square: h3 ~ -9.5dB, h5 ~ -14dB (1/n decay)
            // Triangle: h3 ~ -19dB, h5 ~ -28dB (1/n^2 decay)
            if h3_db < -15.0 && h5_db < -25.0 {
                DetectedWaveform::Triangle
            } else {
                DetectedWaveform::Square
            }
        } else {
            DetectedWaveform::Unknown
        }
    }
}

/// Expected harmonic amplitude for a given waveform type.
pub fn expected_harmonic_db(waveform: &str, harmonic_n: usize) -> Option<f64> {
    if harmonic_n == 0 {
        return None;
    }
    if harmonic_n == 1 {
        return Some(0.0); // Fundamental is reference
    }

    match waveform {
        "sine" => Some(f64::NEG_INFINITY), // No harmonics
        "saw" => {
            // 1/n decay: each harmonic is 20*log10(1/n) dB below fundamental
            Some(to_db(1.0 / harmonic_n as f64))
        }
        "square" => {
            // Only odd harmonics with 1/n decay
            if harmonic_n % 2 == 0 {
                Some(f64::NEG_INFINITY)
            } else {
                Some(to_db(1.0 / harmonic_n as f64))
            }
        }
        "triangle" => {
            // Only odd harmonics with 1/n^2 decay
            if harmonic_n % 2 == 0 {
                Some(f64::NEG_INFINITY)
            } else {
                Some(to_db(1.0 / (harmonic_n * harmonic_n) as f64))
            }
        }
        _ => None,
    }
}

/// Count zero crossings in a waveform.
pub fn count_zero_crossings(samples: &[f32]) -> usize {
    if samples.len() < 2 {
        return 0;
    }
    samples
        .windows(2)
        .filter(|w| (w[0] >= 0.0) != (w[1] >= 0.0))
        .count()
}

/// ASCII bar for visualization.
pub fn ascii_bar(value: f64, max_value: f64, width: usize) -> String {
    let ratio = (value / max_value).clamp(0.0, 1.0);
    let filled = (ratio * width as f64) as usize;
    format!("{}{}", "█".repeat(filled), " ".repeat(width - filled))
}

/// Print a horizontal divider.
pub fn print_divider(width: usize) {
    println!("{}", "═".repeat(width));
}

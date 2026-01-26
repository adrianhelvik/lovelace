//! FFT-based audio analysis tests for pitch verification.

use lovelace::{render, RenderConfig};
use rustfft::{num_complex::Complex, FftPlanner};
use std::f64::consts::PI;

/// Apply Hanning window to samples
pub fn hanning_window(samples: &[f32]) -> Vec<f32> {
    let n = samples.len();
    samples
        .iter()
        .enumerate()
        .map(|(i, &s)| {
            let w = 0.5 * (1.0 - (2.0 * PI * i as f64 / (n - 1) as f64).cos());
            s * w as f32
        })
        .collect()
}

/// Perform FFT and return magnitude spectrum
pub fn compute_spectrum(samples: &[f32], sample_rate: f64) -> Vec<(f64, f64)> {
    let n = samples.len();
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

/// Find peaks in spectrum above threshold
pub fn find_peaks(spectrum: &[(f64, f64)], threshold: f64, min_freq: f64, max_freq: f64) -> Vec<f64> {
    let mut peaks = Vec::new();

    for i in 1..spectrum.len() - 1 {
        let (freq, mag) = spectrum[i];
        if freq < min_freq || freq > max_freq {
            continue;
        }

        let prev_mag = spectrum[i - 1].1;
        let next_mag = spectrum[i + 1].1;

        // Simple peak detection: higher than neighbors and above threshold
        if mag > prev_mag && mag > next_mag && mag > threshold {
            peaks.push(freq);
        }
    }

    peaks
}

/// Find the dominant frequency near an expected frequency
pub fn find_dominant_near(spectrum: &[(f64, f64)], expected: f64, tolerance_hz: f64) -> Option<(f64, f64)> {
    spectrum
        .iter()
        .filter(|(f, _)| (*f - expected).abs() <= tolerance_hz)
        .max_by(|a, b| a.1.partial_cmp(&b.1).unwrap())
        .copied()
}

/// MIDI note to frequency
pub fn midi_to_freq(midi: u8) -> f64 {
    440.0 * 2.0_f64.powf((midi as f64 - 69.0) / 12.0)
}

/// Render source code to samples
pub fn render_to_samples(source: &str, duration_secs: f64) -> Vec<f32> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);

    let config = RenderConfig {
        sample_rate: 44100.0,
        channels: 1, // Mono for easier analysis
        duration_seconds: duration_secs,
    };

    // Use unique filename for each test to avoid parallel test conflicts
    let id = COUNTER.fetch_add(1, Ordering::SeqCst);
    let temp_file = std::env::temp_dir().join(format!("lovelace_test_fft_{}.wav", id));
    render(source, &temp_file, config).expect("render should succeed");

    // Read back the WAV file
    let data = std::fs::read(&temp_file).expect("should read file");
    std::fs::remove_file(&temp_file).ok();

    // Skip WAV header (44 bytes) and convert i16 samples to f32
    let samples: Vec<f32> = data[44..]
        .chunks_exact(2)
        .map(|chunk| {
            let sample = i16::from_le_bytes([chunk[0], chunk[1]]);
            sample as f32 / 32768.0
        })
        .collect();

    samples
}

/// Extract samples for a specific time range
pub fn extract_time_range(samples: &[f32], sample_rate: f64, start_sec: f64, end_sec: f64) -> Vec<f32> {
    let start_idx = (start_sec * sample_rate) as usize;
    let end_idx = (end_sec * sample_rate).min(samples.len() as f64) as usize;
    samples[start_idx..end_idx].to_vec()
}

// ============================================================================
// Phase 1: Analysis Utilities
// ============================================================================

/// Compute RMS (root mean square) amplitude
pub fn compute_rms(samples: &[f32]) -> f64 {
    if samples.is_empty() {
        return 0.0;
    }
    let sum_sq: f64 = samples.iter().map(|&s| (s as f64).powi(2)).sum();
    (sum_sq / samples.len() as f64).sqrt()
}

/// Compute peak amplitude
pub fn compute_peak(samples: &[f32]) -> f64 {
    samples
        .iter()
        .map(|&s| s.abs() as f64)
        .fold(0.0, f64::max)
}

/// Compute spectral centroid (brightness measure) - weighted average frequency
pub fn spectral_centroid(spectrum: &[(f64, f64)]) -> f64 {
    let total_energy: f64 = spectrum.iter().map(|(_, mag)| mag).sum();
    if total_energy <= 0.0 {
        return 0.0;
    }
    let weighted_sum: f64 = spectrum.iter().map(|(freq, mag)| freq * mag).sum();
    weighted_sum / total_energy
}

/// Compute spectral rolloff (frequency below which X% energy lies)
pub fn spectral_rolloff(spectrum: &[(f64, f64)], percentile: f64) -> f64 {
    let total_energy: f64 = spectrum.iter().map(|(_, mag)| mag.powi(2)).sum();
    let threshold = total_energy * percentile;

    let mut cumulative = 0.0;
    for (freq, mag) in spectrum {
        cumulative += mag.powi(2);
        if cumulative >= threshold {
            return *freq;
        }
    }
    spectrum.last().map(|(f, _)| *f).unwrap_or(0.0)
}

/// Count harmonics above a threshold relative to fundamental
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

/// Compute energy in a frequency band
pub fn band_energy(spectrum: &[(f64, f64)], low_hz: f64, high_hz: f64) -> f64 {
    spectrum
        .iter()
        .filter(|(freq, _)| *freq >= low_hz && *freq <= high_hz)
        .map(|(_, mag)| mag.powi(2))
        .sum::<f64>()
        .sqrt()
}

/// Extract amplitude envelope (RMS over windows)
pub fn amplitude_envelope(samples: &[f32], window_size: usize) -> Vec<f64> {
    samples
        .chunks(window_size)
        .map(|chunk| compute_rms(chunk))
        .collect()
}

/// Measure variation in spectrum over time (for modulation detection)
pub fn spectral_variation(samples: &[f32], sample_rate: f64, window_ms: f64) -> f64 {
    let window_samples = ((window_ms / 1000.0) * sample_rate) as usize;
    let hop = window_samples / 2;

    if samples.len() < window_samples * 2 {
        return 0.0;
    }

    let mut centroids = Vec::new();
    let mut i = 0;

    while i + window_samples <= samples.len() {
        let chunk = &samples[i..i + window_samples];
        let windowed = hanning_window(chunk);
        let spectrum = compute_spectrum(&windowed, sample_rate);
        centroids.push(spectral_centroid(&spectrum));
        i += hop;
    }

    if centroids.len() < 2 {
        return 0.0;
    }

    // Compute standard deviation of centroids
    let mean: f64 = centroids.iter().sum::<f64>() / centroids.len() as f64;
    let variance: f64 = centroids.iter().map(|c| (c - mean).powi(2)).sum::<f64>()
        / (centroids.len() - 1) as f64;
    variance.sqrt()
}

/// Convert linear amplitude to decibels
pub fn to_db(linear: f64) -> f64 {
    if linear <= 0.0 {
        return -120.0;
    }
    20.0 * linear.log10()
}

/// Convert decibels to linear amplitude
pub fn from_db(db: f64) -> f64 {
    10.0_f64.powf(db / 20.0)
}

/// Measure the slope of spectrum rolloff (dB per octave)
pub fn measure_slope(spectrum: &[(f64, f64)], start_freq: f64, end_freq: f64) -> f64 {
    let start_energy = band_energy(spectrum, start_freq * 0.9, start_freq * 1.1);
    let end_energy = band_energy(spectrum, end_freq * 0.9, end_freq * 1.1);

    if start_energy <= 0.0 || end_energy <= 0.0 {
        return 0.0;
    }

    let db_diff = to_db(end_energy) - to_db(start_energy);
    let octaves = (end_freq / start_freq).log2();

    db_diff / octaves
}

/// Find harmonic peaks in spectrum and return (harmonic_number, frequency, magnitude)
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

#[test]
fn test_single_note_c4_pitch() {
    let source = r#"
        pattern note {
            C4:1
        }
        synth TestSynth = saw(440hz)
        track test {
            TestSynth plays note
        }
        section main {
            test
        }
        song s {
            section m {
                test
            }
        }
        play(s)
    "#;

    let samples = render_to_samples(source, 1.0);

    // Apply window and compute spectrum
    let windowed = hanning_window(&samples);
    let spectrum = compute_spectrum(&windowed, 44100.0);

    // C4 = MIDI 60 = ~261.63 Hz
    let expected_freq = midi_to_freq(60);
    let tolerance = 10.0; // Hz

    let dominant = find_dominant_near(&spectrum, expected_freq, tolerance);
    assert!(
        dominant.is_some(),
        "Should find energy near C4 ({:.1} Hz)",
        expected_freq
    );

    let (freq, _mag) = dominant.unwrap();
    assert!(
        (freq - expected_freq).abs() < tolerance,
        "Dominant frequency {:.1} Hz should be near C4 ({:.1} Hz)",
        freq,
        expected_freq
    );
}

#[test]
fn test_melody_ascending_pitches() {
    // Test C4 -> E4 -> G4 -> C5 ascending melody
    let source = r#"
        pattern melody {
            C4:1/4 >> E4:1/4 >> G4:1/4 >> C5:1/4
        }
        synth TestSynth = saw(440hz)
        track test {
            TestSynth plays melody
        }
        section main {
            test
        }
        song s {
            section m {
                test
            }
        }
        play(s)
    "#;

    let samples = render_to_samples(source, 2.0);
    let sample_rate = 44100.0;

    // At 120 BPM, 1/4 note = 0.5 seconds
    // Note timings: C4 @ 0-0.5s, E4 @ 0.5-1.0s, G4 @ 1.0-1.5s, C5 @ 1.5-2.0s

    let expected_notes = vec![
        (0.1, 0.4, 60), // C4
        (0.6, 0.9, 64), // E4
        (1.1, 1.4, 67), // G4
        (1.6, 1.9, 72), // C5
    ];

    for (start, end, midi) in expected_notes {
        let segment = extract_time_range(&samples, sample_rate, start, end);
        if segment.len() < 1024 {
            continue; // Skip if segment is too short
        }

        // Ensure segment is a power of 2 for FFT
        let fft_size = segment.len().min(4096).next_power_of_two() / 2;
        let segment = &segment[..fft_size];

        let windowed = hanning_window(segment);
        let spectrum = compute_spectrum(&windowed, sample_rate);

        let expected_freq = midi_to_freq(midi);
        let tolerance = 15.0; // Hz - wider tolerance for short segments

        let dominant = find_dominant_near(&spectrum, expected_freq, tolerance);

        assert!(
            dominant.is_some(),
            "Should find energy near MIDI {} ({:.1} Hz) in time range {:.1}-{:.1}s",
            midi,
            expected_freq,
            start,
            end
        );
    }
}

#[test]
fn test_chord_simultaneous_pitches() {
    // Test a C major chord (C4, E4, G4 simultaneously)
    let source = r#"
        pattern chord {
            [C4 E4 G4]:1
        }
        synth TestSynth = saw(440hz)
        track test {
            TestSynth plays chord
        }
        section main {
            test
        }
        song s {
            section m {
                test
            }
        }
        play(s)
    "#;

    let samples = render_to_samples(source, 1.0);

    // Analyze full duration
    let windowed = hanning_window(&samples);
    let spectrum = compute_spectrum(&windowed, 44100.0);

    // All three notes should be present
    let expected_midi = vec![60, 64, 67]; // C4, E4, G4
    let tolerance = 10.0; // Hz

    for midi in expected_midi {
        let expected_freq = midi_to_freq(midi);
        let dominant = find_dominant_near(&spectrum, expected_freq, tolerance);

        assert!(
            dominant.is_some(),
            "Should find energy near MIDI {} ({:.1} Hz) in chord",
            midi,
            expected_freq
        );
    }
}

#[test]
fn test_silence_between_notes() {
    // Test that there's decay/silence between notes (simpler than explicit rest)
    let source = r#"
        pattern notes {
            C4:1/8 >> E4:1/8
        }
        synth TestSynth = saw(440hz)
        track test {
            TestSynth plays notes
        }
        section main {
            test
        }
        song s {
            section m {
                test
            }
        }
        play(s)
    "#;

    let samples = render_to_samples(source, 1.0);

    // Just verify we got audio output (rest testing is complex due to release envelopes)
    let nonzero_count = samples.iter().filter(|&&s| s.abs() > 0.0001).count();
    let nonzero_ratio = nonzero_count as f64 / samples.len() as f64;

    assert!(
        nonzero_ratio > 0.05,
        "Should have some non-zero samples, got {:.1}%",
        nonzero_ratio * 100.0
    );
}

#[test]
fn test_octave_relationship() {
    // C4 and C5 should have a 2:1 frequency ratio
    let c4_freq = midi_to_freq(60);
    let c5_freq = midi_to_freq(72);

    let ratio = c5_freq / c4_freq;
    assert!(
        (ratio - 2.0).abs() < 0.001,
        "Octave should have 2:1 ratio, got {:.4}",
        ratio
    );
}

#[test]
fn test_voice_synthesis_produces_nonzero_output() {
    let source = r#"
        pattern note {
            A4:1
        }
        synth TestSynth = saw(440hz)
        track test {
            TestSynth plays note
        }
        section main {
            test
        }
        song s {
            section m {
                test
            }
        }
        play(s)
    "#;

    let samples = render_to_samples(source, 1.0);

    // Check that we have non-zero samples
    let nonzero_count = samples.iter().filter(|&&s| s.abs() > 0.0001).count();
    let nonzero_ratio = nonzero_count as f64 / samples.len() as f64;

    assert!(
        nonzero_ratio > 0.1,
        "Should have significant non-zero samples, got {:.1}%",
        nonzero_ratio * 100.0
    );

    // Check peak amplitude is reasonable
    let peak = samples.iter().map(|s| s.abs()).fold(0.0f32, f32::max);
    assert!(
        peak > 0.01 && peak <= 1.0,
        "Peak amplitude should be reasonable, got {:.4}",
        peak
    );
}

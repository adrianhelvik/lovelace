//! Spectrum analyzer for debugging audio output.
//!
//! Usage: cargo run --bin debug_spectrum -- "<lovelace code>" [--fundamental 440]

use lovelace::debug::{
    ascii_bar, compute_spectrum, count_harmonics, find_dominant_near, find_peaks,
    freq_to_note_name, hanning_window, print_divider, render_to_samples, to_db, wrap_synth,
};

fn main() {
    let args: Vec<String> = std::env::args().collect();

    if args.len() < 2 {
        eprintln!("Usage: {} \"<lovelace code>\" [--fundamental <hz>]", args[0]);
        eprintln!();
        eprintln!("Examples:");
        eprintln!("  {} 'sine(440hz)'", args[0]);
        eprintln!("  {} 'saw(440hz) -> lpf(1000hz)' --fundamental 440", args[0]);
        std::process::exit(1);
    }

    let code_arg = &args[1];
    let mut fundamental: Option<f64> = None;

    // Parse optional arguments
    let mut i = 2;
    while i < args.len() {
        if args[i] == "--fundamental" && i + 1 < args.len() {
            fundamental = args[i + 1].parse().ok();
            i += 2;
        } else {
            i += 1;
        }
    }

    // Determine if input is a simple synth expression or full code
    let source = if code_arg.contains("play(") || code_arg.contains("song ") {
        code_arg.clone()
    } else {
        wrap_synth(code_arg)
    };

    println!();
    print_divider(70);
    println!("SPECTRUM ANALYSIS: {}", code_arg);
    print_divider(70);

    // Render to samples
    let samples = match render_to_samples(&source, 1.0) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("Error rendering: {}", e);
            std::process::exit(1);
        }
    };

    // Skip initial silence and find steady state
    let skip_samples = 4410; // Skip first 0.1 seconds
    let analysis_samples: Vec<f32> = samples
        .iter()
        .skip(skip_samples)
        .take(16384)
        .copied()
        .collect();

    if analysis_samples.len() < 1024 {
        eprintln!("Not enough samples for analysis");
        std::process::exit(1);
    }

    // Apply window and compute spectrum
    let windowed = hanning_window(&analysis_samples);
    let spectrum = compute_spectrum(&windowed, 44100.0);

    // Find peaks above -40dB
    let max_mag = spectrum.iter().map(|(_, m)| *m).fold(0.0, f64::max);
    let threshold = max_mag * 0.01; // -40dB
    let peaks = find_peaks(&spectrum, threshold, 20.0, 20000.0);

    // Auto-detect fundamental if not specified
    let fund_freq = fundamental.unwrap_or_else(|| {
        peaks.first().map(|(f, _)| *f).unwrap_or(440.0)
    });

    println!();
    println!("Peak Frequencies (>-40dB from max):");
    println!();

    let fund_mag = find_dominant_near(&spectrum, fund_freq, fund_freq * 0.05)
        .map(|(_, m)| m)
        .unwrap_or(max_mag);

    for (freq, mag) in peaks.iter().take(15) {
        let db = to_db(*mag / fund_mag);
        let bar = ascii_bar(*mag, fund_mag, 40);
        let note = freq_to_note_name(*freq);

        // Check if it's a harmonic
        let harmonic_n = (*freq / fund_freq).round() as usize;
        let is_harmonic = harmonic_n > 0
            && (*freq - fund_freq * harmonic_n as f64).abs() < fund_freq * 0.05;

        let label = if is_harmonic && harmonic_n == 1 {
            " (fundamental)".to_string()
        } else if is_harmonic {
            format!(" (harmonic {})", harmonic_n)
        } else {
            String::new()
        };

        // Check if unexpected
        let unexpected = if harmonic_n == 1 || !is_harmonic {
            ""
        } else {
            ""
        };

        println!(
            "  {:>6.0} Hz ({:>3}): {} {:>6.1} dB{}{}",
            freq, note, bar, db, label, unexpected
        );
    }

    // Harmonic analysis
    println!();
    println!("Harmonic Analysis (fundamental = {:.0} Hz):", fund_freq);
    println!();

    let nyquist = 22050.0;
    let mut harmonic = 1;

    while fund_freq * harmonic as f64 <= nyquist && harmonic <= 20 {
        let harm_freq = fund_freq * harmonic as f64;
        if let Some((_, mag)) = find_dominant_near(&spectrum, harm_freq, harm_freq * 0.05) {
            let db = to_db(mag / fund_mag);

            if db > -40.0 || harmonic == 1 {
                let status = if harmonic == 1 {
                    "fundamental".to_string()
                } else if db > -3.0 {
                    "VERY LOUD".to_string()
                } else {
                    "".to_string()
                };

                println!(
                    "  n={:<2} ({:>5.0}Hz): {:>6.1} dB  {}",
                    harmonic, harm_freq, db, status
                );
            }
        }
        harmonic += 1;
    }

    // Summary
    println!();
    print_divider(70);
    let total_harmonics = count_harmonics(&spectrum, fund_freq, -40.0);
    println!(
        "Summary: {} harmonics above -40dB",
        total_harmonics + 1 // +1 for fundamental
    );

    // Warn if too many harmonics for a sine wave
    if code_arg.contains("sine") && total_harmonics > 2 {
        println!();
        println!("WARNING: {} unexpected harmonics for sine wave!", total_harmonics);
        println!("A pure sine should have NO harmonics above the fundamental.");
        println!("Possible causes:");
        println!("  - Waveform selection may be broken (producing saw instead of sine)");
        println!("  - Clipping/distortion in signal chain");
    }

    print_divider(70);
    println!();
}

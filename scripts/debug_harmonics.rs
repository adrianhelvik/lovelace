//! Detailed harmonic analysis comparing actual vs expected.
//!
//! Usage: cargo run --bin debug_harmonics -- "<lovelace code>" --waveform <saw|sine|square|triangle>

use lovelace::debug::{
    compute_spectrum, expected_harmonic_db, find_dominant_near, find_harmonics,
    hanning_window, print_divider, render_to_samples, to_db, wrap_synth,
};

fn main() {
    let args: Vec<String> = std::env::args().collect();

    if args.len() < 2 {
        eprintln!(
            "Usage: {} \"<lovelace code>\" --waveform <saw|sine|square|triangle> [--fundamental <hz>]",
            args[0]
        );
        eprintln!();
        eprintln!("Examples:");
        eprintln!("  {} 'triangle(440hz)' --waveform triangle", args[0]);
        eprintln!("  {} 'saw(440hz)' --waveform saw", args[0]);
        std::process::exit(1);
    }

    let code_arg = &args[1];
    let mut waveform: Option<String> = None;
    let mut fundamental: Option<f64> = None;

    // Parse optional arguments
    let mut i = 2;
    while i < args.len() {
        if args[i] == "--waveform" && i + 1 < args.len() {
            waveform = Some(args[i + 1].clone());
            i += 2;
        } else if args[i] == "--fundamental" && i + 1 < args.len() {
            fundamental = args[i + 1].parse().ok();
            i += 2;
        } else {
            i += 1;
        }
    }

    // Auto-detect waveform from code if not specified
    let waveform = waveform.unwrap_or_else(|| {
        if code_arg.contains("sine") {
            "sine".to_string()
        } else if code_arg.contains("saw") {
            "saw".to_string()
        } else if code_arg.contains("square") {
            "square".to_string()
        } else if code_arg.contains("triangle") {
            "triangle".to_string()
        } else {
            "saw".to_string() // Default
        }
    });

    // Expected description based on waveform
    let expected_desc = match waveform.as_str() {
        "sine" => "No harmonics (pure tone)",
        "saw" => "All harmonics with 1/n decay",
        "square" => "Odd harmonics with 1/n decay",
        "triangle" => "Odd harmonics with 1/n^2 decay",
        _ => "Unknown",
    };

    // Determine if input is a simple synth expression or full code
    let source = if code_arg.contains("play(") || code_arg.contains("song ") {
        code_arg.clone()
    } else {
        wrap_synth(code_arg)
    };

    println!();
    print_divider(70);
    println!("HARMONIC ANALYSIS: {}", code_arg);
    println!("Expected: {}", expected_desc);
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

    // Find fundamental (should be around 440 Hz for A4)
    let fund_freq = fundamental.unwrap_or(440.0);
    let harmonics = find_harmonics(&spectrum, fund_freq, 20, -60.0);

    let fund_mag = harmonics
        .iter()
        .find(|(n, _, _)| *n == 1)
        .map(|(_, _, m)| *m)
        .unwrap_or(1.0);

    // Print header
    println!();
    println!(
        " {:^3} | {:^9} | {:^11} | {:^13} | {:^6} | {:^8}",
        "n", "Freq (Hz)", "Actual (dB)", "Expected (dB)", "Diff", "Status"
    );
    println!("{}", "-".repeat(70));

    let mut issues = Vec::new();
    let mut harmonics_above_threshold = 0;

    for n in 1..=15 {
        let harm_freq = fund_freq * n as f64;
        if harm_freq > 22050.0 {
            break;
        }

        let actual = find_dominant_near(&spectrum, harm_freq, harm_freq * 0.05);
        let expected = expected_harmonic_db(&waveform, n);

        let (actual_db, status, diff_str) = match (actual, expected) {
            (Some((_, mag)), Some(exp_db)) => {
                let act_db = to_db(mag / fund_mag);

                if act_db > -40.0 {
                    harmonics_above_threshold += 1;
                }

                let status = if exp_db == f64::NEG_INFINITY {
                    // Should not exist
                    if act_db > -40.0 {
                        let issue = if n % 2 == 0 {
                            format!("n={} even harmonic present (should be absent)", n)
                        } else {
                            format!("n={} unexpected harmonic", n)
                        };
                        issues.push(issue);
                        "UNEXPECTED"
                    } else {
                        "ok"
                    }
                } else {
                    // Should exist with expected level
                    let diff = act_db - exp_db;
                    if diff.abs() > 6.0 {
                        let issue = if diff > 0.0 {
                            format!("n={} is {:.1}dB too loud", n, diff)
                        } else {
                            format!("n={} is {:.1}dB too quiet", n, diff.abs())
                        };
                        issues.push(issue);
                        if diff > 0.0 {
                            "TOO LOUD"
                        } else {
                            "TOO QUIET"
                        }
                    } else if diff.abs() > 3.0 {
                        "~"
                    } else {
                        "ok"
                    }
                };

                let diff_str = if exp_db == f64::NEG_INFINITY {
                    if act_db > -40.0 {
                        format!("{:+.1}", act_db + 120.0)
                    } else {
                        " - ".to_string()
                    }
                } else {
                    format!("{:+.1}", act_db - exp_db)
                };

                (act_db, status, diff_str)
            }
            (None, _) => (-120.0, "missing", " - ".to_string()),
            _ => continue,
        };

        let expected_str = match expected {
            Some(db) if db == f64::NEG_INFINITY => " -inf ".to_string(),
            Some(db) => format!("{:>6.1}", db),
            None => " - ".to_string(),
        };

        println!(
            " {:>3} | {:>9.0} | {:>11.1} | {:>13} | {:>6} | {:^8}",
            n, harm_freq, actual_db, expected_str, diff_str, status
        );
    }

    // Summary
    println!();
    print_divider(70);
    println!(
        "Summary: {} harmonics above -40dB",
        harmonics_above_threshold
    );

    // Expected harmonic count for waveform
    let expected_count = match waveform.as_str() {
        "sine" => 1,
        "saw" => 15, // Many harmonics
        "square" => 8,  // Odd only
        "triangle" => 4, // Odd, decays fast
        _ => 10,
    };

    if harmonics_above_threshold > expected_count + 2 {
        println!();
        println!(
            "WARNING: More harmonics than expected for {} wave",
            waveform
        );
        println!(
            "Expected ~{}, found {}",
            expected_count, harmonics_above_threshold
        );
    }

    if !issues.is_empty() {
        println!();
        println!("Issues found:");
        for issue in &issues {
            println!("  - {}", issue);
        }

        println!();
        println!("Root cause: Waveform generation doesn't match {} spec", waveform);
    }

    print_divider(70);
    println!();
}

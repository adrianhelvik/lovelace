//! A/B spectral comparison tool.
//!
//! Usage: cargo run --bin debug_compare -- "<dry code>" "<processed code>"

use lovelace::debug::{
    band_energy, compute_spectrum, hanning_window, print_divider,
    render_to_samples, spectral_centroid, to_db, wrap_synth,
};

fn main() {
    let args: Vec<String> = std::env::args().collect();

    if args.len() < 3 {
        eprintln!("Usage: {} \"<dry code>\" \"<processed code>\"", args[0]);
        eprintln!();
        eprintln!("Examples:");
        eprintln!("  {} 'saw(440hz)' 'saw(440hz) -> lpf(1000hz)'", args[0]);
        eprintln!("  {} 'synth A = saw(440hz); ...' 'synth B = saw(440hz) -> lpf(1000hz); ...'", args[0]);
        std::process::exit(1);
    }

    let dry_arg = &args[1];
    let wet_arg = &args[2];

    // Wrap if simple synth expressions
    let dry_source = if dry_arg.contains("play(") || dry_arg.contains("song ") {
        dry_arg.clone()
    } else {
        wrap_synth(dry_arg)
    };

    let wet_source = if wet_arg.contains("play(") || wet_arg.contains("song ") {
        wet_arg.clone()
    } else {
        wrap_synth(wet_arg)
    };

    println!();
    print_divider(70);
    println!("A/B COMPARISON");
    println!("  DRY: {}", dry_arg);
    println!("  WET: {}", wet_arg);
    print_divider(70);

    // Render both
    let dry_samples = match render_to_samples(&dry_source, 1.0) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("Error rendering dry: {}", e);
            std::process::exit(1);
        }
    };

    let wet_samples = match render_to_samples(&wet_source, 1.0) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("Error rendering wet: {}", e);
            std::process::exit(1);
        }
    };

    // Skip initial silence and find steady state
    let skip_samples = 4410; // Skip first 0.1 seconds
    let dry_analysis: Vec<f32> = dry_samples
        .iter()
        .skip(skip_samples)
        .take(16384)
        .copied()
        .collect();

    let wet_analysis: Vec<f32> = wet_samples
        .iter()
        .skip(skip_samples)
        .take(16384)
        .copied()
        .collect();

    if dry_analysis.len() < 1024 || wet_analysis.len() < 1024 {
        eprintln!("Not enough samples for analysis");
        std::process::exit(1);
    }

    // Compute spectra
    let dry_windowed = hanning_window(&dry_analysis);
    let wet_windowed = hanning_window(&wet_analysis);
    let dry_spectrum = compute_spectrum(&dry_windowed, 44100.0);
    let wet_spectrum = compute_spectrum(&wet_windowed, 44100.0);

    // Band analysis
    let bands = [
        ("Sub bass", 20.0, 100.0),
        ("Bass", 100.0, 500.0),
        ("Low-mids", 500.0, 2000.0),
        ("High-mids", 2000.0, 8000.0),
        ("Highs", 8000.0, 20000.0),
    ];

    println!();
    println!(
        "{:16} {:>12} {:>12} {:>10}",
        "Band", "DRY", "FILTERED", "DIFF"
    );
    println!("{}", "-".repeat(54));

    let mut total_diff = 0.0;
    let mut identical_bands = 0;

    for (name, low, high) in bands {
        let dry_energy = band_energy(&dry_spectrum, low, high);
        let wet_energy = band_energy(&wet_spectrum, low, high);

        let dry_db = to_db(dry_energy);
        let wet_db = to_db(wet_energy);
        let diff = wet_db - dry_db;

        let diff_str = if diff.abs() < 0.1 {
            identical_bands += 1;
            format!("{:>+6.1} dB", diff)
        } else if diff < 0.0 {
            format!("{:>+6.1} dB (reduced)", diff)
        } else {
            format!("{:>+6.1} dB (boosted)", diff)
        };

        total_diff += diff.abs();

        println!(
            "{:16} {:>9.2} dB {:>9.2} dB    {}",
            name, dry_db, wet_db, diff_str
        );
    }

    // Spectral centroid comparison
    let dry_centroid = spectral_centroid(&dry_spectrum);
    let wet_centroid = spectral_centroid(&wet_spectrum);

    println!();
    println!(
        "{:16} {:>9.0} Hz {:>9.0} Hz    {:>+.0} Hz",
        "Spectral centroid",
        dry_centroid,
        wet_centroid,
        wet_centroid - dry_centroid
    );

    // Overall similarity
    let samples_identical = dry_analysis
        .iter()
        .zip(wet_analysis.iter())
        .filter(|&(a, b)| (*a - *b).abs() < 0.001)
        .count();
    let identity_ratio = samples_identical as f64 / dry_analysis.len() as f64;

    // Summary
    println!();
    print_divider(70);

    if identity_ratio > 0.99 {
        println!("SIGNALS ARE IDENTICAL ({:.1}% match)", identity_ratio * 100.0);
        println!();
        println!("The filter/effect has NO effect on the signal!");
        println!("Possible causes:");
        println!("  - Filter is not connected to the signal chain");
        println!("  - Arrow (->) syntax may not be working correctly");
        println!("  - Effect bypass is enabled");
    } else if identity_ratio > 0.95 {
        println!(
            "SIGNALS ARE NEARLY IDENTICAL ({:.1}% match)",
            identity_ratio * 100.0
        );
        println!("Effect has minimal impact.");
    } else if identical_bands >= 4 {
        println!("WARNING: Most frequency bands are unchanged");
        println!("Effect may not be working as expected.");
    } else {
        println!("Summary: Signals differ by {:.1} dB total across bands", total_diff);

        if wet_centroid < dry_centroid * 0.8 {
            println!("Processing made signal DARKER (lowpass-like effect)");
        } else if wet_centroid > dry_centroid * 1.2 {
            println!("Processing made signal BRIGHTER (highpass-like effect)");
        }
    }

    print_divider(70);
    println!();
}

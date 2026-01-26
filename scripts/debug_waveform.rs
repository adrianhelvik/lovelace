//! Time-domain waveform visualizer.
//!
//! Usage: cargo run --bin debug_waveform -- "<lovelace code>" [--samples 200] [--offset 0]

use lovelace::debug::{
    compute_peak, compute_rms, count_zero_crossings, detect_waveform,
    compute_spectrum, hanning_window, print_divider, render_to_samples, wrap_synth,
};

fn main() {
    let args: Vec<String> = std::env::args().collect();

    if args.len() < 2 {
        eprintln!("Usage: {} \"<lovelace code>\" [--samples <n>] [--offset <n>]", args[0]);
        eprintln!();
        eprintln!("Options:");
        eprintln!("  --samples <n>  Number of samples to display (default: 200)");
        eprintln!("  --offset <n>   Sample offset from start (default: 4410 = 0.1s)");
        eprintln!();
        eprintln!("Examples:");
        eprintln!("  {} 'sine(440hz)'", args[0]);
        eprintln!("  {} 'saw(440hz)' --samples 100", args[0]);
        std::process::exit(1);
    }

    let code_arg = &args[1];
    let mut num_samples = 200;
    let mut offset = 4410; // Skip first 0.1 seconds

    // Parse optional arguments
    let mut i = 2;
    while i < args.len() {
        if args[i] == "--samples" && i + 1 < args.len() {
            num_samples = args[i + 1].parse().unwrap_or(200);
            i += 2;
        } else if args[i] == "--offset" && i + 1 < args.len() {
            offset = args[i + 1].parse().unwrap_or(4410);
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
    println!("WAVEFORM: {} - samples {}-{} @ 44100 Hz", code_arg, offset, offset + num_samples);
    print_divider(70);

    // Render to samples
    let samples = match render_to_samples(&source, 1.0) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("Error rendering: {}", e);
            std::process::exit(1);
        }
    };

    if samples.len() < offset + num_samples {
        eprintln!(
            "Not enough samples. Have {}, need at least {}",
            samples.len(),
            offset + num_samples
        );
        std::process::exit(1);
    }

    let waveform_samples: Vec<f32> = samples[offset..offset + num_samples].to_vec();

    // ASCII waveform plot
    let plot_height = 15;
    let plot_width = num_samples.min(70);
    let step = num_samples / plot_width;

    // Downsample for display
    let display_samples: Vec<f32> = (0..plot_width)
        .map(|i| {
            let start = i * step;
            let end = (start + step).min(waveform_samples.len());
            waveform_samples[start..end]
                .iter()
                .copied()
                .fold(0.0, |a, b| a + b)
                / (end - start) as f32
        })
        .collect();

    // Find min/max for scaling
    let max_val = display_samples.iter().fold(0.0f32, |a, &b| a.max(b.abs()));
    let scale = if max_val > 0.0 { 1.0 / max_val } else { 1.0 };

    println!();

    // Print the waveform
    for row in (0..plot_height).rev() {
        // Row label
        let label = if row == plot_height - 1 {
            " 1.0 "
        } else if row == plot_height / 2 {
            " 0.0 "
        } else if row == 0 {
            "-1.0 "
        } else {
            "     "
        };

        print!("{}", label);

        // Row separator
        if row == plot_height / 2 {
            print!("+");
        } else {
            print!("|");
        }

        // Plot characters
        for &sample in &display_samples {
            let normalized = sample * scale;
            let sample_row = ((normalized + 1.0) / 2.0 * (plot_height - 1) as f32).round() as usize;

            if sample_row == row {
                if row == plot_height / 2 {
                    print!("-");
                } else {
                    print!("*");
                }
            } else if row == plot_height / 2 {
                print!("-");
            } else {
                print!(" ");
            }
        }

        println!();
    }

    // X-axis
    print!("     +");
    for _ in 0..plot_width {
        print!("-");
    }
    println!();

    // X-axis labels
    print!("     0");
    let mid_label = format!("{}", num_samples / 2);
    let end_label = format!("{}", num_samples);
    let spaces_to_mid = plot_width / 2 - 1;
    let spaces_to_end = plot_width - spaces_to_mid - mid_label.len() - end_label.len();
    print!("{:>width$}", mid_label, width = spaces_to_mid);
    print!("{:>width$}", end_label, width = spaces_to_end + end_label.len());
    println!("  (samples)");

    // Analysis
    println!();
    print_divider(70);

    // Waveform metrics
    let peak = compute_peak(&waveform_samples);
    let rms = compute_rms(&waveform_samples);
    let zero_crossings = count_zero_crossings(&waveform_samples);

    // Expected zero crossings at 440 Hz in num_samples samples at 44100 Hz
    let expected_zc_per_cycle = 2;
    let samples_per_cycle = 44100.0 / 440.0;
    let expected_cycles = num_samples as f64 / samples_per_cycle;
    let expected_zc = (expected_cycles * expected_zc_per_cycle as f64).round() as usize;

    println!("Analysis:");
    println!("  Peak amplitude:    {:.3}", peak);
    println!("  RMS amplitude:     {:.3}", rms);
    println!("  Zero crossings:    {} (expected ~{} for 440Hz)", zero_crossings, expected_zc);

    // Detect waveform shape
    let analysis_samples: Vec<f32> = samples[offset..offset + 8192.min(samples.len() - offset)]
        .to_vec();
    let windowed = hanning_window(&analysis_samples);
    let spectrum = compute_spectrum(&windowed, 44100.0);
    let detected = detect_waveform(&spectrum, 440.0);

    // Check expected vs actual
    let expected_wave = if code_arg.contains("sine") {
        "Sine"
    } else if code_arg.contains("saw") {
        "Saw"
    } else if code_arg.contains("triangle") {
        "Triangle"
    } else if code_arg.contains("square") {
        "Square"
    } else {
        "Unknown"
    };

    let shape_match = format!("{}", detected) == expected_wave;

    println!();
    println!("  Detected shape:    {}", detected);
    if expected_wave != "Unknown" {
        if shape_match {
            println!("  Expected shape:    {} (MATCH)", expected_wave);
        } else {
            println!("  Expected shape:    {} (MISMATCH!)", expected_wave);
            println!();
            println!("WARNING: Waveform appears to be {} but {} was expected!", detected, expected_wave);
        }
    }

    print_divider(70);
    println!();
}

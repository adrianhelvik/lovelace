//! Debug tool: analyze amplitude envelope of the retrigger test case.

use lovelace::{render_to_samples, RenderConfig};

fn main() {
    let source = r#"
        pattern notes = { A4:1/4 >> A4:1/4 >> A4:1/4 >> A4:1/4 }
        synth TestSynth = saw(440hz) {
            amp_env = adsr(0.01, 0.05, 0.7, 0.1)
        }
        track test { TestSynth plays notes }
        section main { test }
        song s { section m { test } }
        play(s)
    "#;

    let config = RenderConfig {
        sample_rate: 44100.0,
        channels: 1,
        duration_seconds: 2.0,
        rng_seed: None,
    };
    let samples = render_to_samples(source, &config).unwrap();
    let samples: Vec<f32> = samples.into_iter().map(|s| s.clamp(-1.0, 1.0)).collect();

    let window_size = 512;
    let envelope: Vec<f64> = samples.chunks(window_size).map(|chunk| {
        let sum_sq: f64 = chunk.iter().map(|&s| (s as f64).powi(2)).sum();
        (sum_sq / chunk.len() as f64).sqrt()
    }).collect();

    let max = envelope.iter().cloned().fold(0.0f64, f64::max);
    let threshold = max * 0.5;
    let reset_threshold = max * 0.25;

    println!("Samples: {}, windows: {}", samples.len(), envelope.len());
    println!("Max RMS: {:.5}, threshold: {:.5}, reset: {:.5}", max, threshold, reset_threshold);

    let mut peaks = 0;
    let mut was_above = false;
    let ms_per_window = window_size as f64 / 44100.0 * 1000.0;
    for (i, &val) in envelope.iter().enumerate() {
        let t_ms = i as f64 * ms_per_window;
        if val > threshold && !was_above {
            peaks += 1;
            was_above = true;
            println!("  PEAK {} at t={:.0}ms (window {}): rms={:.5}", peaks, t_ms, i, val);
        } else if val < reset_threshold {
            if was_above { println!("  reset at t={:.0}ms: rms={:.5}", t_ms, val); }
            was_above = false;
        }
    }
    println!("\nPeaks found: {} (need >= 2)", peaks);

    // Print all windows so we can see the envelope shape
    println!("\n=== Envelope ({:.1}ms per window) ===", ms_per_window);
    for (i, &val) in envelope.iter().enumerate() {
        let t_ms = i as f64 * ms_per_window;
        let marker = if val > threshold { " *** ABOVE THRESHOLD" }
                     else if val < reset_threshold { " ... below reset" }
                     else { "" };
        println!("{:6.0}ms: {:.5}{}", t_ms, val, marker);
    }
}

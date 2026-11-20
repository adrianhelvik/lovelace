//! Measured sound of the built-in drum voices: `kick()`, `snare()`, `hat()`
//! and every row of `drum_kit()`.
//!
//! Each test renders one hit at full velocity and measures what a listener
//! hears: whether a hat or a snare is noise or a beep (spectral flatness),
//! whether a kick is a clean sine body (energy above 2 kHz), whether a voice
//! decays exponentially, ends without a click and carries no DC, and whether
//! the voices sit at comparable levels.

use lovelace::RenderConfig;
use rustfft::{num_complex::Complex, FftPlanner};

const SR: f64 = 44100.0;

/// One drum voice, as a program fragment, with the note that plays it.
struct Hit {
    label: &'static str,
    instrument: &'static str,
    note: &'static str,
}

const fn hit(label: &'static str, instrument: &'static str, note: &'static str) -> Hit {
    Hit { label, instrument, note }
}

/// Every drum voice the language offers: the three constructors at their
/// defaults and at the values the DAW demo uses, and every kit row.
const HITS: &[Hit] = &[
    hit("kick()", "kick()", "C2"),
    hit("kick(0.9)", "kick(0.9)", "C2"),
    hit("snare()", "snare()", "C2"),
    hit("snare(0.82)", "snare(0.82)", "C2"),
    hit("hat()", "hat()", "C2"),
    hit("hat(0.3)", "hat(0.3)", "C2"),
    hit("kit 36 kick", "drum_kit()", "C2"),
    hit("kit 38 snare", "drum_kit()", "D2"),
    hit("kit 39 clap", "drum_kit()", "D#2"),
    hit("kit 42 closed hat", "drum_kit()", "F#2"),
    hit("kit 44 pedal hat", "drum_kit()", "G#2"),
    hit("kit 45 low tom", "drum_kit()", "A2"),
    hit("kit 46 open hat", "drum_kit()", "A#2"),
    hit("kit 47 mid tom", "drum_kit()", "B2"),
    hit("kit 49 crash", "drum_kit()", "C#3"),
    hit("kit 50 high tom", "drum_kit()", "D3"),
    hit("kit 51 ride", "drum_kit()", "D#3"),
];

/// Render one hit of `instrument` at full velocity, in mono, for `seconds`.
fn render_hit(instrument: &str, note: &str, seconds: f64) -> Vec<f32> {
    let source = format!(
        "pattern p {{ {note}:1(velocity: 1.0) }}\n\
         track t {{ {instrument} plays p }}\n\
         section m {{ t }}\n\
         song s {{ ctx tempo = 120\n m }}\n\
         play(s)"
    );
    let config = RenderConfig {
        sample_rate: SR,
        duration_seconds: seconds,
        channels: 1,
        rng_seed: Some(7),
    };
    lovelace::render_to_samples_capped(&source, &config).expect("render")
}

fn find(label: &str) -> &'static Hit {
    HITS.iter().find(|h| h.label == label).expect("known hit")
}

fn render(label: &str) -> Vec<f32> {
    let h = find(label);
    render_hit(h.instrument, h.note, 3.0)
}

// ── Measurements ────────────────────────────────────────────────────────────

fn peak(x: &[f32]) -> f64 {
    x.iter().fold(0.0f64, |m, &s| m.max(s.abs() as f64))
}

fn rms(x: &[f32]) -> f64 {
    if x.is_empty() {
        return 0.0;
    }
    (x.iter().map(|&s| s as f64 * s as f64).sum::<f64>() / x.len() as f64).sqrt()
}

fn db(x: f64) -> f64 {
    20.0 * x.max(1e-12).log10()
}

fn ms(t: f64) -> usize {
    (t * 0.001 * SR) as usize
}

/// Power spectrum of `x` with a Hann window, zero-padded to `n` points.
fn power_spectrum(x: &[f32], n: usize) -> Vec<f64> {
    let len = x.len().min(n);
    let mut buf: Vec<Complex<f64>> = (0..n)
        .map(|i| {
            if i < len {
                let w = 0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / len as f64).cos();
                Complex::new(x[i] as f64 * w, 0.0)
            } else {
                Complex::new(0.0, 0.0)
            }
        })
        .collect();
    FftPlanner::new().plan_fft_forward(n).process(&mut buf);
    buf[..n / 2].iter().map(|c| c.norm_sqr()).collect()
}

fn band_bins(n: usize, lo: f64, hi: f64) -> std::ops::Range<usize> {
    let bin = SR / n as f64;
    ((lo / bin).ceil() as usize)..((hi / bin).floor() as usize)
}

/// Spectral flatness (geometric mean over arithmetic mean of the power
/// spectrum) between `lo` and `hi` Hz. White noise is near 0.56, a few tones
/// are near 0.
fn flatness(x: &[f32], lo: f64, hi: f64) -> f64 {
    let n = 4096;
    let spectrum = power_spectrum(x, n);
    let bins = &spectrum[band_bins(n, lo, hi)];
    let mean = bins.iter().sum::<f64>() / bins.len() as f64;
    let log_mean = bins.iter().map(|p| (p + 1e-30).ln()).sum::<f64>() / bins.len() as f64;
    log_mean.exp() / mean
}

/// Share of the energy of `x` that lies above `hz`, in dB.
fn energy_above_db(x: &[f32], hz: f64) -> f64 {
    let n = x.len().next_power_of_two();
    let spectrum = power_spectrum(x, n);
    let total: f64 = spectrum.iter().sum();
    let above: f64 = spectrum[band_bins(n, hz, SR / 2.0)].iter().sum();
    10.0 * (above / total).log10()
}

/// Index one past the last sample whose magnitude is above zero.
fn sounding_end(x: &[f32]) -> usize {
    x.iter().rposition(|&s| s != 0.0).map_or(0, |i| i + 1)
}

// ── Levels ──────────────────────────────────────────────────────────────────

/// Every voice at full velocity peaks within 3 dB of the others, so the
/// DAW's drum mixing can treat them alike. Prints the level table.
#[test]
fn every_drum_voice_peaks_within_3_db_of_the_others() {
    let mut peaks = Vec::new();
    eprintln!("{:<20} {:>9} {:>14} {:>11}", "voice", "peak dB", "rms 100ms dB", "length ms");
    for h in HITS {
        let x = render_hit(h.instrument, h.note, 3.0);
        let p = peak(&x);
        let r = rms(&x[..ms(100.0)]);
        let end = sounding_end(&x) as f64 / SR * 1000.0;
        eprintln!("{:<20} {:>9.1} {:>14.1} {:>11.0}", h.label, db(p), db(r), end);
        peaks.push((h.label, db(p)));
    }
    let loudest = peaks.iter().map(|p| p.1).fold(f64::MIN, f64::max);
    let quietest = peaks.iter().map(|p| p.1).fold(f64::MAX, f64::min);
    assert!(
        loudest - quietest <= 3.0,
        "the drum voices must peak within 3 dB of each other: {peaks:?}"
    );
}

// ── Noise voices ────────────────────────────────────────────────────────────

/// A hat is noise-like in its band, never a few tones.
#[test]
fn hats_are_noise_like_above_6_khz() {
    for label in ["hat()", "hat(0.3)", "kit 42 closed hat", "kit 44 pedal hat", "kit 46 open hat"] {
        let x = render(label);
        let f = flatness(&x[..ms(30.0)], 6000.0, 16000.0);
        assert!(f > 0.1, "{label} must be noise-like between 6 and 16 kHz: flatness {f:.4}");
    }
}

/// The cymbals are noise-like too, over a longer window.
#[test]
fn cymbals_are_noise_like_above_4_khz() {
    for label in ["kit 49 crash", "kit 51 ride"] {
        let x = render(label);
        let f = flatness(&x[ms(20.0)..ms(200.0)], 4000.0, 16000.0);
        assert!(f > 0.1, "{label} must be noise-like between 4 and 16 kHz: flatness {f:.4}");
    }
}

/// A snare has a noise layer with its own, longer decay. Between 40 and 80
/// ms, after the body has faded, the 2-9 kHz band is still within 30 dB of
/// the hit's peak, and it is noise, not tones.
#[test]
fn snares_have_a_noise_layer_that_outlasts_the_body() {
    for label in ["snare()", "snare(0.82)", "kit 38 snare"] {
        let x = render(label);
        let window = &x[ms(40.0)..ms(80.0)];
        let level = db(rms(window) / peak(&x));
        assert!(level > -30.0, "{label} must still sound at 40-80 ms: {level:.1} dB below peak");
        let f = flatness(window, 2000.0, 9000.0);
        assert!(f > 0.1, "{label} must have a noise layer between 2 and 9 kHz: flatness {f:.4}");
    }
}

/// A snare also has a tuned body: its strongest component lies between 120
/// and 400 Hz.
#[test]
fn snares_have_a_tuned_body() {
    for label in ["snare()", "snare(0.82)", "kit 38 snare"] {
        let x = render(label);
        let n = 8192;
        let spectrum = power_spectrum(&x[..ms(80.0)], n);
        let low: f64 = spectrum[band_bins(n, 120.0, 400.0)].iter().cloned().fold(0.0, f64::max);
        let rest: f64 = spectrum[band_bins(n, 400.0, 20000.0)].iter().cloned().fold(0.0, f64::max);
        assert!(
            low > rest,
            "{label} must have its strongest partial in the 120-400 Hz body: body {:.1} dB, above {:.1} dB",
            10.0 * low.log10(),
            10.0 * rest.log10()
        );
    }
}

/// A clap is several noise bursts a few milliseconds apart, then a tail.
/// Its 2 ms level envelope has at least three peaks at least 6 ms apart in
/// the first 45 ms, and it still sounds at 60-100 ms.
#[test]
fn a_clap_is_several_bursts_and_a_tail() {
    let x = render("kit 39 clap");
    let p = peak(&x);
    let levels: Vec<f64> = x[..ms(45.0)].chunks(ms(2.0)).map(rms).collect();
    let mut peaks: Vec<usize> = Vec::new();
    for i in 1..levels.len() - 1 {
        let is_peak = levels[i] >= levels[i - 1] && levels[i] > levels[i + 1];
        let far_enough = peaks.last().map_or(true, |&last| i - last >= 3);
        if is_peak && levels[i] > p * 0.1 && far_enough {
            peaks.push(i);
        }
    }
    assert!(peaks.len() >= 3, "a clap must have at least 3 bursts: peaks at {:?} (2 ms windows), levels {levels:.3?}", peaks);
    let tail = db(rms(&x[ms(60.0)..ms(100.0)]) / p);
    assert!(tail > -40.0, "a clap must have a tail at 60-100 ms: {tail:.1} dB below peak");
    let f = flatness(&x[..ms(40.0)], 600.0, 3000.0);
    assert!(f > 0.1, "a clap is noise in its band: flatness {f:.4}");
}

// ── Pitched voices ──────────────────────────────────────────────────────────

/// After its first 10 ms, a kick is a sine body: less than -30 dB of its
/// energy lies above 2 kHz.
#[test]
fn kicks_are_clean_below_2_khz_after_the_click() {
    for label in ["kick()", "kick(0.9)", "kit 36 kick"] {
        let x = render(label);
        let e = energy_above_db(&x[ms(10.0)..ms(400.0)], 2000.0);
        assert!(e < -30.0, "{label} must keep its energy below 2 kHz after 10 ms: {e:.1} dB above");
    }
}

/// A kick has a click: its first 5 ms carry energy above 2 kHz.
#[test]
fn kicks_start_with_a_click() {
    for label in ["kick()", "kick(0.9)"] {
        let x = render(label);
        let e = energy_above_db(&x[..ms(5.0)], 2000.0);
        assert!(e > -30.0, "{label} must start with a click above 2 kHz: {e:.1} dB above");
    }
}

/// Zero-crossing frequency estimate of `x` between two times in ms.
fn frequency_between(x: &[f32], from_ms: f64, to_ms: f64) -> f64 {
    let seg = &x[ms(from_ms)..ms(to_ms)];
    let crossings = seg.windows(2).filter(|w| (w[0] < 0.0) != (w[1] < 0.0)).count();
    crossings as f64 / 2.0 / ((to_ms - from_ms) / 1000.0)
}

/// A kick drops from a high start to its body pitch, and a higher drive
/// starts higher. A tom drops too. The measurement starts after the click.
#[test]
fn kicks_and_toms_drop_in_pitch() {
    for label in ["kick()", "kick(0.9)", "kit 45 low tom", "kit 47 mid tom", "kit 50 high tom"] {
        let x = render(label);
        let early = frequency_between(&x, 2.0, 14.0);
        let late = frequency_between(&x, 150.0, 300.0);
        assert!(
            early > late * 1.5,
            "{label} must drop in pitch: {early:.0} Hz at the start, {late:.0} Hz later"
        );
    }
    let soft = render("kick()");
    let hard = render("kick(0.9)");
    let (hard_hz, soft_hz) = (frequency_between(&hard, 2.0, 14.0), frequency_between(&soft, 2.0, 14.0));
    assert!(
        hard_hz > soft_hz,
        "a higher drive must start the kick higher: kick(0.9) {hard_hz:.0} Hz, kick() {soft_hz:.0} Hz"
    );
}

/// A drum hit starts at its own sample, not at the start of the engine's
/// block, and a hit's sound does not depend on the block size.
#[test]
fn a_drum_hit_starts_at_its_sample_at_any_block_size() {
    let render_engine = |block_size: usize| {
        let mut engine = lovelace::AudioEngine::new(lovelace::audio::AudioConfig {
            sample_rate: SR,
            block_size,
            channels: 1,
            max_voices: 8,
        });
        let _ = engine.schedule_drum_note(
            36,
            1.0,
            1000,
            4410,
            lovelace::audio::DrumModel::kick(0.9),
            None,
            None,
            lovelace::audio::NoteExpression::default(),
        );
        let mut out = Vec::new();
        let mut block = vec![0.0f32; block_size];
        while out.len() < 22050 {
            engine.process(&mut block);
            out.extend_from_slice(&block);
        }
        out.truncate(22050);
        out
    };
    let a = render_engine(256);
    let b = render_engine(64);
    let first = a.iter().position(|&s| s != 0.0).expect("the hit must sound");
    assert_eq!(first, 1000, "the hit must start at sample 1000, not at a block boundary");
    let diff = a.iter().zip(&b).map(|(x, y)| (x - y).abs()).fold(0.0f32, f32::max);
    assert!(diff < 1e-6, "the hit must not depend on the block size: max difference {diff}");
}

// ── Envelopes ───────────────────────────────────────────────────────────────

/// Level in dB of consecutive 10 ms windows.
fn level_curve_db(x: &[f32], from_ms: f64, to_ms: f64) -> Vec<f64> {
    let mut t = from_ms;
    let mut out = Vec::new();
    while t + 10.0 <= to_ms {
        out.push(db(rms(&x[ms(t)..ms(t + 10.0)])));
        t += 10.0;
    }
    out
}

/// The decays are exponential: the level falls by the same number of dB in
/// each stretch of time. A linear decay falls faster and faster in dB.
#[test]
fn decays_are_exponential() {
    for (label, from, to) in [
        ("kick()", 60.0, 300.0),
        ("hat(0.3)", 20.0, 200.0),
        ("kit 49 crash", 100.0, 900.0),
    ] {
        let x = render(label);
        let curve = level_curve_db(&x, from, to);
        let thirds = curve.len() / 3;
        let slope = |a: &[f64]| (a[a.len() - 1] - a[0]) / (a.len() - 1) as f64;
        let first = slope(&curve[..thirds]);
        let last = slope(&curve[curve.len() - thirds..]);
        assert!(first < -0.2, "{label} must decay: {first:.2} dB per 10 ms");
        assert!(
            (last / first) < 1.6 && (last / first) > 0.6,
            "{label} must decay at a steady rate in dB: {first:.2} then {last:.2} dB per 10 ms"
        );
    }
}

/// Every voice ends without a click: the last sample before silence is at
/// least 60 dB below the voice's peak, and the voice carries no DC.
#[test]
fn voices_end_without_a_click_and_carry_no_dc() {
    for h in HITS {
        let x = render_hit(h.instrument, h.note, 3.0);
        let p = peak(&x);
        let end = sounding_end(&x);
        assert!(end < x.len(), "{} must end within 3 s", h.label);
        let tail = peak(&x[end.saturating_sub(ms(2.0))..end]);
        assert!(
            tail < p * 1e-3,
            "{} must fade out before it stops: last 2 ms at {:.1} dB below peak",
            h.label,
            db(tail / p)
        );
        let mean = x[..end].iter().map(|&s| s as f64).sum::<f64>() / end as f64;
        let mean_db = db(mean.abs() / p);
        assert!(mean_db < -50.0, "{} must carry no DC: mean at {mean_db:.1} dB below peak", h.label);
    }
}


/// Prints every measurement for every voice. Run with `--ignored --nocapture`.
#[test]
#[ignore]
fn print_drum_measurements() {
    eprintln!(
        "{:<20} {:>7} {:>8} {:>8} {:>9} {:>9} {:>9} {:>8} {:>7}",
        "voice", "peak", "rms100", "flat6-16", "flat2-9", "hf>2k@10", "tail2ms", "dc", "len ms"
    );
    for h in HITS {
        let x = render_hit(h.instrument, h.note, 3.0);
        let p = peak(&x);
        let end = sounding_end(&x);
        let tail = peak(&x[end.saturating_sub(ms(2.0))..end]);
        let mean = x[..end].iter().map(|&s| s as f64).sum::<f64>() / end.max(1) as f64;
        eprintln!(
            "{:<20} {:>7.1} {:>8.1} {:>8.4} {:>9.4} {:>9.1} {:>9.1} {:>8.1} {:>7.0}",
            h.label,
            db(p),
            db(rms(&x[..ms(100.0)])),
            flatness(&x[..ms(30.0)], 6000.0, 16000.0),
            flatness(&x[ms(5.0)..ms(30.0)], 2000.0, 9000.0),
            energy_above_db(&x[ms(10.0)..ms(400.0)], 2000.0),
            db(tail / p),
            db(mean.abs() / p),
            end as f64 / SR * 1000.0,
        );
    }
}

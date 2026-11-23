//! Kits made of sounds: `kit { C2: pad("Kick", kick()), … }`.
//!
//! Each test renders a song and listens to it: energy where a hit is,
//! silence where none is, the low end of a kick against the high end of a
//! hat, and the pitch a pad's sound plays at.

use lovelace::RenderConfig;
use rustfft::{num_complex::Complex, FftPlanner};

const SR: f64 = 44_100.0;

/// Render `source` in stereo for `seconds` and return the left and right
/// channels.
fn render(source: &str, seconds: f64) -> (Vec<f32>, Vec<f32>) {
    let config = RenderConfig { sample_rate: SR, duration_seconds: seconds, channels: 2, rng_seed: Some(1) };
    let samples = lovelace::render_to_samples_capped(source, &config).expect("the song renders");
    let left = samples.iter().step_by(2).copied().collect();
    let right = samples.iter().skip(1).step_by(2).copied().collect();
    (left, right)
}

/// A song at 60 BPM, so a beat lasts one second, with one track that plays
/// `pattern` through `synth`.
fn song(synths: &str, pattern: &str) -> String {
    format!(
        "{synths}\n\
         pattern p {{ {pattern} }}\n\
         track t {{ Drums plays p }}\n\
         section m {{ t }}\n\
         song s {{ ctx tempo = 60\n m }}\n\
         play(s)"
    )
}

fn mono(left: &[f32], right: &[f32]) -> Vec<f32> {
    left.iter().zip(right).map(|(l, r)| 0.5 * (l + r)).collect()
}

fn window(samples: &[f32], from_s: f64, to_s: f64) -> &[f32] {
    let from = ((from_s * SR) as usize).min(samples.len());
    let to = ((to_s * SR) as usize).min(samples.len());
    &samples[from..to]
}

fn rms(samples: &[f32]) -> f64 {
    if samples.is_empty() {
        return 0.0;
    }
    (samples.iter().map(|s| (*s as f64).powi(2)).sum::<f64>() / samples.len() as f64).sqrt()
}

fn peak(samples: &[f32]) -> f32 {
    samples.iter().fold(0.0, |max, s| max.max(s.abs()))
}

/// The energy of `samples` below `split_hz` and above it.
fn low_and_high(samples: &[f32], split_hz: f64) -> (f64, f64) {
    let n = samples.len().next_power_of_two();
    let mut buffer: Vec<Complex<f64>> =
        samples.iter().map(|s| Complex::new(*s as f64, 0.0)).chain(std::iter::repeat(Complex::new(0.0, 0.0))).take(n).collect();
    FftPlanner::new().plan_fft_forward(n).process(&mut buffer);
    let split = (split_hz * n as f64 / SR) as usize;
    let energy = |bins: std::ops::Range<usize>| bins.map(|i| buffer[i].norm_sqr()).sum::<f64>();
    (energy(1..split), energy(split..n / 2))
}

/// The frequency of the strongest bin of `samples`.
fn strongest_hz(samples: &[f32]) -> f64 {
    let n = samples.len().next_power_of_two();
    let mut buffer: Vec<Complex<f64>> =
        samples.iter().map(|s| Complex::new(*s as f64, 0.0)).chain(std::iter::repeat(Complex::new(0.0, 0.0))).take(n).collect();
    FftPlanner::new().plan_fft_forward(n).process(&mut buffer);
    let bin = (1..n / 2).max_by(|a, b| buffer[*a].norm_sqr().total_cmp(&buffer[*b].norm_sqr())).unwrap();
    bin as f64 * SR / n as f64
}

const KIT: &str = r#"synth Drums = kit {
  C2: pad("Kick", kick(0.72)),
  F#2: pad("Closed hat", hat(0.035)),
}"#;

#[test]
fn each_pad_plays_its_own_sound_at_its_hit() {
    // A kick on beat 1 and a hat on beat 3.
    let (left, right) = render(&song(KIT, "C2:4 >> r:4 >> F#2:4 >> r:4"), 4.0);
    let audio = mono(&left, &right);

    let kick = window(&audio, 0.0, 0.3);
    let gap = window(&audio, 1.2, 1.95);
    let hat = window(&audio, 2.0, 2.1);
    let after = window(&audio, 2.5, 4.0);
    assert!(rms(kick) > 0.02, "the kick sounds on beat 1 (rms {})", rms(kick));
    assert!(rms(hat) > 0.01, "the hat sounds on beat 3 (rms {})", rms(hat));
    assert!(peak(gap) < 1e-3, "nothing sounds between the hits (peak {})", peak(gap));
    assert!(peak(after) < 1e-3, "nothing sounds after the hat (peak {})", peak(after));

    let (kick_low, kick_high) = low_and_high(kick, 200.0);
    let (hat_low, hat_high) = low_and_high(hat, 5_000.0);
    assert!(kick_low > 3.0 * kick_high, "the kick is low: {kick_low:.3} below 200 Hz, {kick_high:.3} above");
    assert!(hat_high > 10.0 * hat_low, "the hat is high: {hat_high:.3} above 5 kHz, {hat_low:.3} below");
}

#[test]
fn a_note_without_a_pad_is_silent() {
    let (left, right) = render(&song(KIT, "D2:4 >> E3:4"), 3.0);
    assert_eq!(peak(&left).max(peak(&right)), 0.0);
}

#[test]
fn a_pad_sound_plays_at_the_pads_pitch_unless_the_pad_gives_a_note() {
    let synths = r#"synth Drums = kit {
  A3: pad("Low", sine(@pitch) -> adsr(0.001, 0.5, 0.0, 0.1)),
  B3: pad("Tuned", sine(@pitch) -> adsr(0.001, 0.5, 0.0, 0.1), note: A5),
}"#;
    let (left, right) = render(&song(synths, "A3:4 >> B3:4"), 2.0);
    let audio = mono(&left, &right);
    let low = strongest_hz(window(&audio, 0.0, 0.4));
    let tuned = strongest_hz(window(&audio, 1.0, 1.4));
    assert!((low - 220.0).abs() < 5.0, "A3 plays at 220 Hz, got {low}");
    assert!((tuned - 880.0).abs() < 5.0, "the pad's note A5 plays at 880 Hz, got {tuned}");
}

#[test]
fn every_hit_uses_the_envelope_of_its_own_sound() {
    // Both pads are a sine at 220 Hz. The short one decays in 50 ms, the long
    // one holds for the whole note.
    let synths = r#"synth Drums = kit {
  C2: pad("Short", sine(@pitch) -> adsr(0.001, 0.05, 0.0, 0.01), note: A3),
  D2: pad("Long", sine(@pitch) -> adsr(0.001, 0.05, 1.0, 0.01), note: A3),
}"#;
    let (left, right) = render(&song(synths, "C2:4 >> D2:4"), 2.0);
    let audio = mono(&left, &right);
    assert!(rms(window(&audio, 0.3, 0.9)) < 1e-3, "the short pad has decayed");
    assert!(rms(window(&audio, 1.3, 1.9)) > 0.05, "the long pad still sounds");
}

#[test]
fn level_and_pan_of_a_pad_shape_its_hits() {
    let synths = r#"synth Drums = kit {
  C2: pad("Kick", kick(0.72)),
  D2: pad("Quiet kick", kick(0.72), level: -12db),
  E2: pad("Left kick", kick(0.72), pan: -1),
}"#;
    let (left, right) = render(&song(synths, "C2:4 >> D2:4 >> E2:4"), 3.0);
    let full = rms(window(&left, 0.0, 0.9));
    let quiet = rms(window(&left, 1.0, 1.9));
    let ratio_db = 20.0 * (quiet as f64 / full as f64).log10();
    assert!((ratio_db + 12.0).abs() < 0.5, "-12db is 12 dB quieter, got {ratio_db:.2} dB");
    assert!(peak(window(&left, 2.0, 2.9)) > 0.1, "the left kick is on the left");
    assert!(peak(window(&right, 2.0, 2.9)) < 1e-4, "and not on the right");
}

#[test]
fn a_pad_can_hold_a_named_synth_or_a_sample_chain() {
    let synths = r#"synth Tone = sine(@pitch) -> adsr(0.001, 0.2, 0.0, 0.05)
synth Drums = kit {
  C2: Tone,
  D2: pad("Noise", noise() -> hpf(6000, 0.4) -> adsr(0.001, 0.1, 0.0, 0.03)),
}"#;
    let (left, right) = render(&song(synths, "C2:4 >> D2:4"), 2.0);
    let audio = mono(&left, &right);
    assert!(rms(window(&audio, 0.0, 0.2)) > 0.01, "the named synth plays");
    let (low, high) = low_and_high(window(&audio, 1.0, 1.1), 5_000.0);
    assert!(high > low, "the noise pad is high");
}

#[test]
fn effects_after_a_kit_run_on_the_sum_of_its_pads() {
    let dry = song(KIT, "C2:4 >> r:4");
    let wet = song(&KIT.replace("\n}", "\n} -> reverb(0.9, 0.6, 0.5)"), "C2:4 >> r:4");
    let (dry_l, _) = render(&dry, 2.0);
    let (wet_l, _) = render(&wet, 2.0);
    assert!(peak(window(&dry_l, 1.2, 2.0)) < 1e-3);
    assert!(rms(window(&wet_l, 1.0, 1.5)) > 1e-3, "the reverb rings after the kick");
}

#[test]
fn a_kit_written_in_place_plays() {
    let source = "pattern p { C2:4 }\n\
                  track t { kit { C2: kick(0.72) } plays p }\n\
                  section m { t }\n\
                  song s { ctx tempo = 60\n m }\n\
                  play(s)";
    let (left, _) = render(source, 1.0);
    assert!(rms(window(&left, 0.0, 0.3)) > 0.02);
}

#[test]
fn two_pads_on_one_pitch_are_an_error() {
    let source = song("synth Drums = kit { C2: kick(), C2: snare() }", "C2:4");
    let config = RenderConfig { sample_rate: SR, duration_seconds: 1.0, channels: 2, rng_seed: Some(1) };
    let error = lovelace::render_to_samples_capped(&source, &config).expect_err("two pads on C2");
    assert!(error.to_string().contains("two pads on C2"), "{error}");
}

/// One track, one phrase: a kick on every beat, a hat between the beats, a
/// snare on 2 and 4. The kit is made of the sound library's drums, at the
/// rows the DAW's drum view uses.
#[test]
fn one_kit_plays_a_whole_beat_from_one_phrase() {
    let synths = r#"synth Drums = kit {
  C2: pad("Kick", kick(0.72)),
  D2: pad("Snare", snare(0.58)),
  F#2: pad("Closed hat", hat(0.035)),
}"#;
    let source = format!(
        "{synths}\n\
         drums beat [8] {{\n\
           kick:  x . x . x . x .\n\
           snare: . . x . . . x .\n\
           hat:   . x . x . x . x\n\
         }}\n\
         track t {{ Drums plays beat }}\n\
         section m {{ t }}\n\
         song s {{ ctx tempo = 60\n m }}\n\
         play(s)"
    );
    let (left, right) = render(&source, 4.0);
    let audio = mono(&left, &right);
    // The energy above 1 kHz on each beat: the snare's noise, and a little of
    // the kick's click.
    let mut bright = Vec::new();
    for beat in 0..4 {
        let at = beat as f64;
        let on_beat = window(&audio, at, at + 0.15);
        let between = window(&audio, at + 0.5, at + 0.6);
        let (low, _) = low_and_high(on_beat, 150.0);
        let (between_low, between_high) = low_and_high(between, 5_000.0);
        assert!(low > 1.0, "beat {}: the kick's low end sounds ({low:.3})", beat + 1);
        assert!(between_high > 5.0 * between_low, "between beat {} and {}: a hat, not a kick", beat + 1, beat + 2);
        bright.push(low_and_high(on_beat, 1_000.0).1);
    }
    let kick_only = bright[0].max(bright[2]);
    for snare_beat in [1, 3] {
        assert!(
            bright[snare_beat] > 5.0 * kick_only,
            "beat {}: the snare sounds ({:.1} above 1 kHz, against {kick_only:.1} on beats 1 and 3)",
            snare_beat + 1,
            bright[snare_beat]
        );
    }
}

/// A WAV file of a 1500 Hz tone, `seconds` long at half scale, in a folder
/// of its own.
fn tone_file(name: &str, seconds: f64) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("lovelace_kit_sample_{}_{name}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the folder");
    let path = dir.join(format!("{name}.wav"));
    let frames = (seconds * SR) as usize;
    let tone: Vec<f32> =
        (0..frames).map(|i| 0.5 * (2.0 * std::f64::consts::PI * 1500.0 * i as f64 / SR).sin() as f32).collect();
    lovelace::write_wav(&path, &tone, SR as u32, 1).expect("write the WAV");
    path
}

#[test]
fn a_pad_plays_an_audio_file_from_its_first_sample_at_one_level() {
    // A drum sample's attack is in its first few milliseconds, so the pad
    // adds no fade-in and no decay of its own.
    let path = tone_file("steady", 0.4);
    let synths = format!("synth Drums = kit {{\n  C2: pad(\"Tone\", file(\"{}\"), note: C4),\n}}", path.display());
    let (left, right) = render(&song(&synths, "C2:16 >> r:16 >> r:8 >> r:4 >> r:2"), 2.0);
    let audio = mono(&left, &right);
    let (start, early, late) = (rms(window(&audio, 0.0, 0.005)), rms(window(&audio, 0.02, 0.05)), rms(window(&audio, 0.2, 0.3)));
    assert!(late > 1e-3, "the file plays, rms {late}");
    let start_db = 20.0 * (start / late).log10();
    let early_db = 20.0 * (early / late).log10();
    assert!(start_db.abs() < 0.5, "the first 5 ms are as loud as the rest of the file, got {start_db:.2} dB");
    assert!(early_db.abs() < 0.5, "the level holds from 20 ms to 300 ms, got {early_db:.2} dB");
}

#[test]
fn a_pad_plays_an_audio_file_at_the_files_own_level_at_full_velocity() {
    // The tone in the file peaks at 0.5. A hit at full velocity on a pad at
    // 0 dB in the centre plays it at that level on both sides, as an audio
    // clip of the file does.
    let path = tone_file("unity", 0.4);
    let synths = format!("synth Drums = kit {{\n  C2: pad(\"Tone\", file(\"{}\"), note: C4),\n}}", path.display());
    let (left, right) = render(&song(&synths, "C2:16(velocity: 1.0) >> r:16 >> r:8 >> r:4 >> r:2"), 2.0);
    for (side, audio) in [("left", &left), ("right", &right)] {
        let level = peak(window(audio, 0.05, 0.3));
        assert!((level - 0.5).abs() < 0.01, "the {side} side peaks at the file's 0.5, got {level:.3}");
    }
}

#[test]
fn a_pad_plays_an_audio_file_once_at_its_own_pitch_on_each_hit() {
    // A pad whose note is C4 plays the file at the pitch it was recorded at.
    // The notes are a quarter of a beat long and the file lasts 0.4 s, so the
    // file plays past the end of each note, as a drum hit does.
    let path = tone_file("tone", 0.4);
    let file = format!("file(\"{}\")", path.display());
    let hits = "C2:16 >> r:16 >> r:8 >> C2:16 >> r:16 >> r:8 >> r:2";
    let unity = format!("synth Drums = kit {{\n  C2: pad(\"Tone\", {file}, note: C4),\n}}");
    let (left, right) = render(&song(&unity, hits), 4.0);
    let alone = rms(window(&mono(&left, &right), 0.01, 0.35));

    let synths = format!("synth Drums = kit {{\n  C2: pad(\"Tone\", {file}, level: -6db, note: C4),\n}}");
    let (left, right) = render(&song(&synths, hits), 4.0);
    let audio = mono(&left, &right);
    for start in [0.0, 1.0] {
        let hit = window(&audio, start + 0.01, start + 0.35);
        let hz = strongest_hz(hit);
        assert!((hz - 1500.0).abs() < 10.0, "the hit at {start} s plays the file at 1500 Hz, got {hz}");
        let below_db = 20.0 * (rms(hit) / alone).log10();
        assert!((below_db + 6.0).abs() < 0.5, "the hit at {start} s is 6 dB below the same pad at its own level, got {below_db:.2} dB");
        let tail = rms(window(&audio, start + 0.3, start + 0.38));
        assert!(tail > 0.4 * alone, "the file still plays after the note at {start} s has ended, rms {tail}");
        assert!(peak(window(&audio, start + 0.45, start + 0.95)) < 1e-3, "the file has ended after the hit at {start} s");
    }
    assert!(peak(window(&audio, 1.5, 4.0)) < 1e-3, "nothing sounds after the second hit");
}

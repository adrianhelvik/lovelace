//! End-to-end tests for imported-sample playback and warping.
//!
//! These cover the producer workflow that motivated the feature: bounce a take
//! to WAV (e.g. out of GarageBand), import it as a track instrument, and warp
//! it to fit the song — transpose it without changing length (`pitch`) or fit
//! it to tempo without chipmunking (`stretch`).
//!
//! The regression these guard against is subtle: before sample voices were
//! wired, `synth V = file("x.wav")` rendered as a *default saw oscillator* —
//! the imported audio was loaded but silently discarded. So we assert not just
//! "audible" but "audible AT THE SAMPLE'S OWN PITCH", which a saw at the note
//! pitch would fail.

mod audio_fft;

use audio_fft::{compute_rms, compute_spectrum, find_dominant_near};
use lovelace::{render_to_samples_with_base, RenderConfig};

const SR: f64 = 44100.0;

/// Write a mono 16-bit PCM sine WAV of `freq` Hz, `secs` long, into `dir`.
fn write_sine_wav(dir: &std::path::Path, name: &str, freq: f64, secs: f64) -> std::path::PathBuf {
    let n = (SR * secs) as usize;
    let mut data = Vec::with_capacity(n * 2);
    for i in 0..n {
        let t = i as f64 / SR;
        let v = (0.5 * (2.0 * std::f64::consts::PI * freq * t).sin() * 32767.0) as i16;
        data.extend_from_slice(&v.to_le_bytes());
    }
    let mut bytes = Vec::new();
    let data_len = data.len() as u32;
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&(36 + data_len).to_le_bytes());
    bytes.extend_from_slice(b"WAVE");
    bytes.extend_from_slice(b"fmt ");
    bytes.extend_from_slice(&16u32.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes()); // PCM
    bytes.extend_from_slice(&1u16.to_le_bytes()); // mono
    bytes.extend_from_slice(&(SR as u32).to_le_bytes());
    bytes.extend_from_slice(&(SR as u32 * 2).to_le_bytes()); // byte rate
    bytes.extend_from_slice(&2u16.to_le_bytes()); // block align
    bytes.extend_from_slice(&16u16.to_le_bytes()); // bits
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&data_len.to_le_bytes());
    bytes.extend_from_slice(&data);

    let path = dir.join(name);
    std::fs::write(&path, bytes).expect("write wav");
    path
}

/// Unique temp dir for this process so parallel test runs don't collide.
fn temp_dir(tag: &str) -> std::path::PathBuf {
    let pid = std::process::id();
    let dir = std::env::temp_dir().join(format!("lovelace_warp_{tag}_{pid}"));
    std::fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

fn program(instrument: &str) -> String {
    format!(
        "synth Vox = {instrument} -> adsr(0.0, 0.0, 1.0, 0.0)\n\
         pattern p = {{ C4:1 }}\n\
         track t {{ Vox plays p }}\n\
         song s {{ section m {{ t }} }}\n\
         play(s)\n"
    )
}

/// Render a mono-equivalent sample vector from a 2-channel render by taking the
/// left channel, for spectral analysis.
fn left_channel(interleaved: &[f32]) -> Vec<f32> {
    interleaved.iter().step_by(2).copied().collect()
}

#[test]
fn sample_instrument_plays_imported_audio_at_its_own_pitch() {
    let dir = temp_dir("plays");
    write_sine_wav(&dir, "tone.wav", 220.0, 1.0);

    let cfg = RenderConfig { sample_rate: SR, duration_seconds: 1.5, channels: 2, rng_seed: None };
    let samples = render_to_samples_with_base(&program("file(\"tone.wav\")"), &dir, &cfg)
        .expect("render should succeed");

    let rms = compute_rms(&samples);
    assert!(rms > 0.001, "imported sample must be audible, got rms={rms:.6}");

    // The decisive check: the audio is at 220 Hz (the sample), NOT ~262 Hz
    // (a default saw at C4). If the saw-fallback regressed, no 220 Hz peak.
    let mono = left_channel(&samples);
    let spectrum = compute_spectrum(&mono, SR);
    let dom = find_dominant_near(&spectrum, 220.0, 25.0);
    assert!(
        dom.is_some(),
        "expected a dominant ~220 Hz component from the sample, found none \
         (likely fell back to the default saw at the note pitch)"
    );
}

#[test]
fn sample_repitches_per_note_relative_to_c4() {
    // A 220 Hz clip triggered at C4 plays at its recorded pitch; an octave up
    // (C5) doubles it to ~440 Hz. This is what makes a sample playable like an
    // instrument from the piano roll (and underpins chop-and-flip).
    let dir = temp_dir("repitch");
    write_sine_wav(&dir, "tone.wav", 220.0, 1.0);

    let cfg = RenderConfig { sample_rate: SR, duration_seconds: 1.0, channels: 2, rng_seed: None };
    let prog = "synth Vox = file(\"tone.wav\") -> adsr(0.0, 0.0, 1.0, 0.0)\n\
                pattern p = { C5:1 }\n\
                track t { Vox plays p }\n\
                song s { section m { t } }\n\
                play(s)\n";
    let samples = render_to_samples_with_base(prog, &dir, &cfg).expect("render");
    let mono = left_channel(&samples);
    let spectrum = compute_spectrum(&mono, SR);
    assert!(
        find_dominant_near(&spectrum, 440.0, 30.0).is_some(),
        "a 220 Hz clip played an octave above its C4 root should sound ~440 Hz"
    );
}

#[test]
fn pitch_shift_transposes_without_changing_length() {
    let dir = temp_dir("pitch");
    write_sine_wav(&dir, "tone.wav", 220.0, 1.0);

    let cfg = RenderConfig { sample_rate: SR, duration_seconds: 1.5, channels: 2, rng_seed: None };
    let samples = render_to_samples_with_base(&program("pitch(file(\"tone.wav\"), 12)"), &dir, &cfg)
        .expect("render should succeed");

    let mono = left_channel(&samples);
    let spectrum = compute_spectrum(&mono, SR);
    // +12 semitones doubles 220 → ~440 Hz, which should now be the stronger
    // component. We compare magnitudes rather than asserting 220 is entirely
    // absent: a strong 440 peak leaks a little energy into nearby FFT bins, so
    // "no 220 at all" is too brittle. What matters is that the transposed pitch
    // dominates the original.
    let shifted = find_dominant_near(&spectrum, 440.0, 30.0);
    assert!(
        shifted.is_some(),
        "pitch(+12) should transpose 220 Hz up an octave to ~440 Hz"
    );
    let mag_440 = shifted.unwrap().1;
    let mag_220 = find_dominant_near(&spectrum, 220.0, 10.0)
        .map(|(_, m)| m)
        .unwrap_or(0.0);
    assert!(
        mag_440 > mag_220 * 2.0,
        "after +12 the 440 Hz peak ({mag_440:.4}) should dominate the residual \
         220 Hz ({mag_220:.4})"
    );
}

#[test]
fn time_stretch_lengthens_without_changing_pitch() {
    let dir = temp_dir("stretch");
    write_sine_wav(&dir, "tone.wav", 220.0, 1.0);

    // Long enough to capture the full 2x-stretched tail.
    let cfg = RenderConfig { sample_rate: SR, duration_seconds: 2.5, channels: 2, rng_seed: None };
    let samples =
        render_to_samples_with_base(&program("stretch(file(\"tone.wav\"), 2.0)"), &dir, &cfg)
            .expect("render should succeed");

    let mono = left_channel(&samples);

    // Pitch preserved: still ~220 Hz.
    let spectrum = compute_spectrum(&mono, SR);
    assert!(
        find_dominant_near(&spectrum, 220.0, 25.0).is_some(),
        "stretch must preserve pitch at ~220 Hz"
    );

    // Length doubled: the region from 1.2s–1.9s should be audible. A 1s sample
    // played un-stretched would already be silent there.
    let from = (1.2 * SR) as usize;
    let to = (1.9 * SR) as usize;
    let tail: Vec<f32> = mono.get(from..to.min(mono.len())).unwrap_or(&[]).to_vec();
    assert!(
        compute_rms(&tail) > 0.001,
        "2x stretch should still be sounding past 1.2s; tail was silent"
    );
}

// ── Clip-editing toolkit (trim / fade / normalize / gain / reverse) ─────────
// The "raw take → usable clip" pipeline a producer runs on a vocal bounced out
// of GarageBand. These exercise the natives through the real compile→VM→audio
// path, not just the pure DSP unit tests.

#[test]
fn gain_attenuates_the_clip() {
    let dir = temp_dir("gain");
    write_sine_wav(&dir, "tone.wav", 220.0, 1.0);
    let cfg = RenderConfig { sample_rate: SR, duration_seconds: 1.0, channels: 2, rng_seed: None };

    let dry = render_to_samples_with_base(&program("file(\"tone.wav\")"), &dir, &cfg).expect("render dry");
    let cut = render_to_samples_with_base(&program("gain(file(\"tone.wav\"), -20)"), &dir, &cfg).expect("render gain");

    let (rms_dry, rms_cut) = (compute_rms(&dry), compute_rms(&cut));
    // -20 dB is ×0.1; allow generous slack but it must be clearly quieter.
    assert!(
        rms_cut < rms_dry * 0.3,
        "gain(-20) should drop level well below dry: dry={rms_dry:.5} cut={rms_cut:.5}"
    );
    assert!(rms_cut > 0.0, "attenuated clip should not be fully silent");
}

#[test]
fn normalize_boosts_a_quiet_clip() {
    // write_sine_wav records at 0.5 amplitude, so peak-normalize lifts it ~×2.
    let dir = temp_dir("normalize");
    write_sine_wav(&dir, "tone.wav", 220.0, 1.0);
    let cfg = RenderConfig { sample_rate: SR, duration_seconds: 1.0, channels: 2, rng_seed: None };

    let dry = render_to_samples_with_base(&program("file(\"tone.wav\")"), &dir, &cfg).expect("render dry");
    let norm = render_to_samples_with_base(&program("normalize(file(\"tone.wav\"))"), &dir, &cfg).expect("render normalize");

    assert!(
        compute_rms(&norm) > compute_rms(&dry) * 1.5,
        "normalize should noticeably raise a 0.5-amplitude take: dry={:.5} norm={:.5}",
        compute_rms(&dry),
        compute_rms(&norm)
    );
}

#[test]
fn trim_to_an_empty_region_is_silent() {
    // An inverted range yields an empty clip — and thus silence — rather than an
    // error, so a UI drag that crosses itself stays safe.
    let dir = temp_dir("trimempty");
    write_sine_wav(&dir, "tone.wav", 220.0, 1.0);
    let cfg = RenderConfig { sample_rate: SR, duration_seconds: 1.0, channels: 2, rng_seed: None };

    let samples = render_to_samples_with_base(&program("trim(file(\"tone.wav\"), 0.7, 0.3)"), &dir, &cfg)
        .expect("render should succeed even with an empty clip");
    assert!(
        compute_rms(&samples) < 1e-4,
        "an empty trimmed region should be silent, got rms={:.6}",
        compute_rms(&samples)
    );
}

#[test]
fn clip_edit_pipeline_renders_audibly_at_pitch() {
    // The canonical chain: cut the phrase, fade the edges, bring it up to level.
    let dir = temp_dir("pipeline");
    write_sine_wav(&dir, "tone.wav", 220.0, 1.0);
    let cfg = RenderConfig { sample_rate: SR, duration_seconds: 1.0, channels: 2, rng_seed: None };

    let instrument = "normalize(fade(trim(file(\"tone.wav\"), 0.1, 0.8), 0.02, 0.05))";
    let samples = render_to_samples_with_base(&program(instrument), &dir, &cfg).expect("render pipeline");

    assert!(compute_rms(&samples) > 0.001, "edited clip must be audible");
    let spectrum = compute_spectrum(&left_channel(&samples), SR);
    assert!(
        find_dominant_near(&spectrum, 220.0, 25.0).is_some(),
        "editing must not alter pitch — expected ~220 Hz to survive trim/fade/normalize"
    );
}

#[test]
fn reverse_preserves_pitch() {
    // A reversed sine is still a sine of the same frequency: the decisive proof
    // that reverse(sample) ran the audio path (not the pattern-transform path).
    let dir = temp_dir("reverse");
    write_sine_wav(&dir, "tone.wav", 220.0, 1.0);
    let cfg = RenderConfig { sample_rate: SR, duration_seconds: 1.0, channels: 2, rng_seed: None };

    let samples = render_to_samples_with_base(&program("reverse(file(\"tone.wav\"))"), &dir, &cfg)
        .expect("render reverse");

    assert!(compute_rms(&samples) > 0.001, "reversed clip must be audible");
    let spectrum = compute_spectrum(&left_channel(&samples), SR);
    assert!(
        find_dominant_near(&spectrum, 220.0, 25.0).is_some(),
        "a reversed 220 Hz sine should still read ~220 Hz"
    );
}

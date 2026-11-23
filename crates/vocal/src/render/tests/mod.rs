//! Acceptance tests for the render, against the synthetic singer's known
//! answers.

mod measure;

use std::ops::Range;

use super::render;
use crate::testing::{sing, Noise, Performance, SungNote, Voice};
use crate::{frame_count, midi_to_hz, Analysis, Plan, HOP_SECONDS};
use measure::*;

const RATES: [u32; 2] = [44_100, 48_000];
const PITCHES: [f32; 3] = [45.0, 57.0, 69.0];

/// The largest output step may be this many times the largest input step.
const STEP_LIMIT: f32 = 1.5;

/// A plan that jumps between two values may step this many times as far as
/// the larger of the two steady renders.
const JUMP_STEP_LIMIT: f32 = 1.1;

fn voices() -> [(&'static str, Voice); 2] {
    [("ah", Voice::ah()), ("ee", Voice::ee())]
}

fn analysis_of(sung: &Performance) -> Analysis {
    Analysis { sample_rate: sung.sample_rate, f0: sung.f0.clone(), energy: Vec::new(), notes: Vec::new() }
}

/// A plan that changes nothing.
fn unchanged(analysis: &Analysis) -> Plan {
    let frames = analysis.f0.len();
    Plan {
        f0: analysis.f0.clone(),
        formant: vec![1.0; frames],
        breath: vec![0.0; frames],
        tension: vec![0.0; frames],
        notes: Vec::new(),
    }
}

/// A plan that moves the pitch of every voiced frame by `semitones`.
fn shifted(analysis: &Analysis, semitones: f32) -> Plan {
    let ratio = 2f32.powf(semitones / 12.0);
    Plan { f0: analysis.f0.iter().map(|&f| f * ratio).collect(), ..unchanged(analysis) }
}

/// One steady note from 0.1 s to 0.9 s in a take of 1 s.
fn steady(voice: &Voice, midi: f32, rate: u32) -> Performance {
    sing(voice, &[SungNote::steady(0.1, 0.8, midi)], 1.0, rate)
}

/// The stretch of a steady note the measurements look at, away from its edges.
fn middle(rate: u32) -> Range<usize> {
    (0.3 * rate as f64) as usize..(0.7 * rate as f64) as usize
}

fn render_mono(audio: &[f32], rate: u32, analysis: &Analysis, plan: &Plan) -> Vec<f32> {
    let out = render(&[audio.to_vec()], rate, analysis, plan);
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].len(), audio.len());
    assert!(out[0].iter().all(|x| x.is_finite()), "the output has a sample that is not finite");
    out[0].clone()
}

/// Checks that collect every failure, so one run shows all of them.
#[derive(Default)]
struct Failures(Vec<String>);

impl Failures {
    fn check(&mut self, ok: bool, message: impl FnOnce() -> String) {
        if !ok {
            self.0.push(message());
        }
    }

    fn assert_none(self) {
        assert!(self.0.is_empty(), "{} failures:\n{}", self.0.len(), self.0.join("\n"));
    }

    /// The output may not step further between two samples than
    /// [`STEP_LIMIT`] times the input.
    fn check_steps(&mut self, case: &str, input: &[f32], output: &[f32]) {
        let ratio = largest_step(output) / largest_step(input);
        self.check(ratio <= STEP_LIMIT, || format!("{case}: largest step is {ratio:.2} times the input's"));
    }

    /// A render whose plan jumps between two values may not step further
    /// between two samples than [`JUMP_STEP_LIMIT`] times the larger of the
    /// renders that hold either value.
    fn check_steps_against(&mut self, case: &str, steady: &[Vec<f32>], jumping: &[f32]) {
        let reference = steady.iter().map(|s| largest_step(s)).fold(0.0, f32::max);
        let ratio = largest_step(jumping) / reference;
        self.check(ratio <= JUMP_STEP_LIMIT, || format!("{case}: largest step is {ratio:.3} times that of the steady renders"));
    }

    /// The RMS of the voiced output stays within 2 dB of the input.
    fn check_level(&mut self, case: &str, input: &[f32], output: &[f32]) {
        let change = db(rms(output), rms(input));
        self.check(change.abs() <= 2.0, || format!("{case}: level moved by {change:.2} dB"));
    }
}

// --- Unchanged plan ---------------------------------------------------------

fn legato_melody(rate: u32) -> Performance {
    let notes = [
        SungNote::steady(0.1, 0.3, 57.0).with_vibrato(30.0, 5.5),
        SungNote::steady(0.4, 0.3, 60.0).with_drift(30.0),
        SungNote::steady(0.7, 0.3, 64.0).with_vibrato(40.0, 6.0),
        SungNote::steady(1.0, 0.4, 62.0),
    ];
    sing(&Voice::ah(), &notes, 1.6, rate)
}

#[test]
fn an_unchanged_plan_reproduces_the_input() {
    let mut failures = Failures::default();
    let mut takes: Vec<(String, Performance)> = Vec::new();
    for rate in RATES {
        for (name, voice) in voices() {
            for midi in PITCHES {
                takes.push((format!("{name} {midi} at {rate}"), steady(&voice, midi, rate)));
            }
        }
        let vibrato = [SungNote::steady(0.1, 0.8, 57.0).with_vibrato(50.0, 5.5)];
        takes.push((format!("vibrato at {rate}"), sing(&Voice::ee(), &vibrato, 1.0, rate)));
        takes.push((format!("legato melody at {rate}"), legato_melody(rate)));
        let apart = [SungNote::steady(0.05, 0.3, 50.0), SungNote::steady(0.5, 0.3, 66.0)];
        takes.push((format!("two notes apart at {rate}"), sing(&Voice::ee(), &apart, 0.9, rate)));
    }
    for (case, sung) in &takes {
        let analysis = analysis_of(sung);
        let out = render_mono(&sung.audio, sung.sample_rate, &analysis, &unchanged(&analysis));
        let ratio = signal_to_error_db(&sung.audio, &out);
        failures.check(ratio >= 120.0, || format!("{case}: signal to error {ratio:.1} dB"));
        failures.check_steps(case, &sung.audio, &out);
    }
    failures.assert_none();
}

// --- Pitch ------------------------------------------------------------------

#[test]
fn a_shifted_note_lands_within_5_cents_of_its_target() {
    let mut failures = Failures::default();
    for rate in RATES {
        for (name, voice) in voices() {
            for midi in PITCHES {
                let sung = steady(&voice, midi, rate);
                let analysis = analysis_of(&sung);
                for semitones in [-5.0, -3.0, 3.0, 5.0, 7.0] {
                    let case = format!("{name} {midi} {semitones:+} st at {rate}");
                    let out = render_mono(&sung.audio, rate, &analysis, &shifted(&analysis, semitones));
                    let target = midi_to_hz(midi + semitones) as f64;
                    let measured = pitch_hz(&out[middle(rate)], rate);
                    let error = cents(target, measured);
                    failures.check(error.abs() <= 5.0, || format!("{case}: pitch is {error:+.1} cents off"));
                    failures.check_level(&case, &sung.audio[middle(rate)], &out[middle(rate)]);
                    failures.check_steps(&case, &sung.audio, &out);
                }
            }
        }
    }
    failures.assert_none();
}

/// The pitch of `out` in a 60 ms window around each of `times`, against the
/// target the plan gives there.
fn check_follows(failures: &mut Failures, case: &str, out: &[f32], rate: u32, plan: &Plan, times: &[f64]) {
    for &time in times {
        let centre = (time * rate as f64) as usize;
        let half = (0.03 * rate as f64) as usize;
        let measured = pitch_hz(&out[centre - half..centre + half], rate);
        let target = plan.f0[(time / HOP_SECONDS).round() as usize] as f64;
        let error = cents(target, measured);
        failures.check(error.abs() <= 5.0, || format!("{case} at {time} s: pitch is {error:+.1} cents off"));
    }
}

#[test]
fn the_output_follows_a_moving_target() {
    let mut failures = Failures::default();
    for rate in RATES {
        // The singer has 50 cents of vibrato. The plan holds the centre pitch.
        let note = SungNote::steady(0.1, 0.8, 57.0).with_vibrato(50.0, 5.5);
        let sung = sing(&Voice::ah(), &[note], 1.0, rate);
        let analysis = analysis_of(&sung);
        let held = midi_to_hz(57.0);
        let plan = Plan { f0: analysis.f0.iter().map(|&f| if f > 0.0 { held } else { 0.0 }).collect(), ..unchanged(&analysis) };
        let out = render_mono(&sung.audio, rate, &analysis, &plan);
        let times = [0.25, 0.3, 0.35, 0.4, 0.45, 0.5, 0.55, 0.6, 0.65, 0.7];
        check_follows(&mut failures, &format!("vibrato removed at {rate}"), &out, rate, &plan, &times);
        failures.check_steps("vibrato removed", &sung.audio, &out);

        // A steady note glides up by 4 semitones from 0.3 s to 0.6 s.
        let sung = steady(&Voice::ee(), 57.0, rate);
        let analysis = analysis_of(&sung);
        let f0 = analysis
            .f0
            .iter()
            .enumerate()
            .map(|(i, &f)| {
                let position = ((i as f64 * HOP_SECONDS - 0.3) / 0.3).clamp(0.0, 1.0) as f32;
                f * 2f32.powf(4.0 * position / 12.0)
            })
            .collect();
        let plan = Plan { f0, ..unchanged(&analysis) };
        let out = render_mono(&sung.audio, rate, &analysis, &plan);
        let times = [0.2, 0.35, 0.45, 0.55, 0.75];
        check_follows(&mut failures, &format!("glide at {rate}"), &out, rate, &plan, &times);
        failures.check_steps("glide", &sung.audio, &out);
    }
    failures.assert_none();
}


// --- Formants ---------------------------------------------------------------

/// Formant peaks below 4 kHz, from the harmonic levels of the steady middle of
/// `out` at `f0`.
fn measured_formants(out: &[f32], rate: u32, f0: f64) -> Option<(f64, f64)> {
    formant_peaks(&harmonic_levels(&out[middle(rate)], rate, f0, 4000.0), f0)
}

/// Formant peaks found the same way from the voice's true envelope, stretched
/// in frequency by `scale` and read at the harmonics of `f0`.
fn expected_formants(voice: &Voice, f0: f64, scale: f64) -> Option<(f64, f64)> {
    let levels: Vec<f64> = (1..)
        .map(|h| h as f64 * f0)
        .take_while(|&hz| hz <= 4000.0)
        .map(|hz| voice.envelope((hz / scale) as f32) as f64)
        .collect();
    formant_peaks(&levels, f0)
}

/// Both formant peaks are within 8 percent of the expected ones.
fn check_formants(failures: &mut Failures, case: &str, measured: Option<(f64, f64)>, expected: Option<(f64, f64)>) {
    let (Some((m1, m2)), Some((e1, e2))) = (measured, expected) else {
        failures.check(false, || format!("{case}: no two formant peaks, measured {measured:?}, expected {expected:?}"));
        return;
    };
    for (name, m, e) in [("F1", m1, e1), ("F2", m2, e2)] {
        let off = m / e - 1.0;
        failures.check(off.abs() <= 0.08, || format!("{case}: {name} at {m:.0} Hz, expected {e:.0} Hz ({:+.1} %)", off * 100.0));
    }
}

/// The 8 percent check tells `scale` apart from no change: the stretched
/// envelope's peaks fall outside it.
fn check_tells_apart(failures: &mut Failures, case: &str, voice: &Voice, f0: f64, scale: f64) {
    if let (Some((a1, a2)), Some((b1, b2))) = (expected_formants(voice, f0, 1.0), expected_formants(voice, f0, scale)) {
        let apart = (b1 / a1 - 1.0).abs().min((b2 / a2 - 1.0).abs());
        failures.check(apart > 0.16, || format!("{case}: the check cannot tell scale {scale:.2} apart ({apart:.2})"));
    }
}

/// Formants are only measurable on low notes. For "ee" at MIDI 47 (123 Hz),
/// the harmonics around the first formant are too far apart to tell a move
/// of four semitones from none.
const FORMANT_PITCHES: [f32; 2] = [43.0, 45.0];

#[test]
fn formants_stay_when_the_pitch_moves() {
    let mut failures = Failures::default();
    for rate in RATES {
        for (name, voice) in voices() {
            for midi in FORMANT_PITCHES {
                let sung = steady(&voice, midi, rate);
                let analysis = analysis_of(&sung);
                for semitones in [-5.0f32, 5.0] {
                    let case = format!("{name} {midi} {semitones:+} st at {rate}");
                    let out = render_mono(&sung.audio, rate, &analysis, &shifted(&analysis, semitones));
                    let f0 = midi_to_hz(midi + semitones) as f64;
                    // A plain resample would stretch the envelope by the pitch ratio.
                    check_tells_apart(&mut failures, &case, &voice, f0, 2f64.powf(semitones as f64 / 12.0));
                    check_formants(&mut failures, &case, measured_formants(&out, rate, f0), expected_formants(&voice, f0, 1.0));
                    failures.check_level(&case, &sung.audio[middle(rate)], &out[middle(rate)]);
                    failures.check_steps(&case, &sung.audio, &out);
                }
            }
        }
    }
    failures.assert_none();
}

#[test]
fn formants_move_by_the_formant_scale() {
    let mut failures = Failures::default();
    for rate in RATES {
        for (name, voice) in voices() {
            for midi in FORMANT_PITCHES {
                let sung = steady(&voice, midi, rate);
                let analysis = analysis_of(&sung);
                for semitones in [-4.0f32, 4.0] {
                    let case = format!("{name} {midi} formants {semitones:+} st at {rate}");
                    let scale = 2f32.powf(semitones / 12.0);
                    let plan = Plan { formant: vec![scale; analysis.f0.len()], ..unchanged(&analysis) };
                    let out = render_mono(&sung.audio, rate, &analysis, &plan);
                    let f0 = midi_to_hz(midi) as f64;
                    let error = cents(f0, pitch_hz(&out[middle(rate)], rate));
                    failures.check(error.abs() <= 5.0, || format!("{case}: pitch is {error:+.1} cents off"));
                    check_tells_apart(&mut failures, &case, &voice, f0, scale as f64);
                    // The peaks of the input, measured the same way, moved by the scale.
                    let scale = scale as f64;
                    let expected = measured_formants(&sung.audio, rate, f0).map(|(a, b)| (a * scale, b * scale));
                    check_formants(&mut failures, &case, measured_formants(&out, rate, f0), expected);
                    failures.check_level(&case, &sung.audio[middle(rate)], &out[middle(rate)]);
                    failures.check_steps(&case, &sung.audio, &out);
                }
            }
        }
    }
    failures.assert_none();
}

// --- Tension ----------------------------------------------------------------

/// Energy of the harmonics above 2 kHz over energy of those below 1 kHz, in dB.
fn high_to_low_db(signal: &[f32], rate: u32, f0: f64) -> f64 {
    let levels = harmonic_levels(signal, rate, f0, 0.45 * rate as f64);
    let energy = |keep: &dyn Fn(f64) -> bool| -> f64 {
        levels.iter().enumerate().filter(|(i, _)| keep((i + 1) as f64 * f0)).map(|(_, a)| a * a).sum()
    };
    10.0 * (energy(&|hz| hz > 2000.0) / energy(&|hz| hz < 1000.0)).log10()
}

/// The largest step between samples is not checked here. At the same
/// loudness a brighter voice steps further, and brightness is what tension 1
/// asks for. Clicks from tension are checked against steady renders in
/// `a_plan_that_jumps_between_frames_does_not_click`.
#[test]
fn tension_tilts_the_spectrum_in_order() {
    let mut failures = Failures::default();
    for rate in RATES {
        for (name, voice) in voices() {
            for midi in PITCHES {
                let sung = steady(&voice, midi, rate);
                let analysis = analysis_of(&sung);
                let f0 = midi_to_hz(midi) as f64;
                let mut previous = f64::MIN;
                for tension in [-1.0f32, -0.5, 0.0, 0.5, 1.0] {
                    let case = format!("{name} {midi} tension {tension:+} at {rate}");
                    let plan = Plan { tension: vec![tension; analysis.f0.len()], ..unchanged(&analysis) };
                    let out = render_mono(&sung.audio, rate, &analysis, &plan);
                    let ratio = high_to_low_db(&out[middle(rate)], rate, f0);
                    failures.check(ratio > previous, || format!("{case}: high to low {ratio:.2} dB is not above {previous:.2} dB"));
                    previous = ratio;
                    if tension == 0.0 {
                        let error = signal_to_error_db(&sung.audio, &out);
                        failures.check(error >= 35.0, || format!("{case}: signal to error {error:.1} dB"));
                    }
                    failures.check_level(&case, &sung.audio[middle(rate)], &out[middle(rate)]);
                }
            }
        }
    }
    failures.assert_none();
}

/// The level change tension makes at every bin of `input`'s averaged
/// spectrum, in dB, for the bins between `low_hz` and `high_hz`. Returns the
/// frequencies and the changes.
fn level_change_db(input: &[f32], output: &[f32], rate: u32, low_hz: f64, high_hz: f64) -> (Vec<f64>, Vec<f64>) {
    let (before, bin_hz) = average_power(input, rate);
    let (after, _) = average_power(output, rate);
    let bins = (low_hz / bin_hz).ceil() as usize..=(high_hz / bin_hz).floor() as usize;
    let hz = bins.clone().map(|k| k as f64 * bin_hz).collect();
    let change = bins.map(|k| 10.0 * (after[k] / before[k]).log10()).collect();
    (hz, change)
}

/// The tilt tension ±1 makes, measured on white noise the tracker calls
/// unvoiced and on a voice at A2. Both have energy at every frequency the
/// check reads.
#[test]
fn tension_one_tilts_by_3_db_per_octave_between_250_hz_and_4_khz() {
    let mut failures = Failures::default();
    for rate in RATES {
        let mut noise = Noise::new(0x7E57 + rate as u64);
        let hiss: Vec<f32> = (0..rate as usize).map(|_| 0.2 * noise.sample()).collect();
        let hiss_analysis = Analysis { sample_rate: rate, f0: vec![0.0; frame_count(hiss.len(), rate)], energy: Vec::new(), notes: Vec::new() };
        let sung = sing(&Voice { breath: 1.0, ..Voice::ah() }, &[SungNote::steady(0.0, 1.0, 45.0)], 1.0, rate);
        for (what, audio, analysis) in [("noise", &hiss, hiss_analysis), ("voice", &sung.audio, analysis_of(&sung))] {
            let stretch = middle(rate);
            for tension in [-1.0f32, 1.0] {
                let case = format!("{what} tension {tension:+} at {rate}");
                let plan = Plan { tension: vec![tension; analysis.f0.len()], ..unchanged(&analysis) };
                let out = render_mono(audio, rate, &analysis, &plan);
                let (input, output) = (&audio[stretch.clone()], &out[stretch.clone()]);
                let (hz, change) = level_change_db(input, output, rate, 250.0, 4000.0);
                let slope = slope_db_per_octave(&hz, &change);
                println!("{case}: {slope:+.2} dB per octave between 250 Hz and 4 kHz");
                failures.check((slope - 3.0 * tension as f64).abs() <= 0.3, || {
                    format!("{case}: tilt is {slope:+.2} dB per octave between 250 Hz and 4 kHz")
                });
                // Outside the band the change is flat: within 1 dB from
                // 100 Hz to 200 Hz and from 5 kHz to 10 kHz.
                for (low, high) in [(100.0, 200.0), (5000.0, 10_000.0)] {
                    let (_, change) = level_change_db(input, output, rate, low, high);
                    let spread = change.iter().copied().fold(f64::MIN, f64::max) - change.iter().copied().fold(f64::MAX, f64::min);
                    let (first, last) = (change[0], change[change.len() - 1]);
                    failures.check((last - first).abs() <= 1.0, || {
                        format!("{case}: level changes by {:.2} dB from {low} Hz to {high} Hz (spread {spread:.2} dB)", last - first)
                    });
                }
                failures.check_level(&case, input, output);
            }
        }
    }
    failures.assert_none();
}

// --- Breath -----------------------------------------------------------------

fn with_breath(analysis: &Analysis, breath: f32) -> Plan {
    Plan { breath: vec![breath; analysis.f0.len()], ..unchanged(analysis) }
}

#[test]
fn breath_lowers_the_harmonics_to_noise_ratio_in_order() {
    let mut failures = Failures::default();
    for rate in RATES {
        for (name, voice) in voices() {
            for midi in PITCHES {
                let sung = steady(&voice, midi, rate);
                let analysis = analysis_of(&sung);
                let f0 = midi_to_hz(midi) as f64;
                let mut previous = f64::MAX;
                for breath in [0.0f32, 0.25, 0.5, 0.75, 1.0] {
                    let case = format!("{name} {midi} breath {breath} at {rate}");
                    let out = render_mono(&sung.audio, rate, &analysis, &with_breath(&analysis, breath));
                    let hnr = harmonics_to_noise_db(&out[middle(rate)], rate, f0);
                    failures.check(hnr < previous, || format!("{case}: harmonics to noise {hnr:.1} dB is not below {previous:.1} dB"));
                    previous = hnr;
                    failures.check_level(&case, &sung.audio[middle(rate)], &out[middle(rate)]);
                }
            }
        }
    }
    failures.assert_none();
}

/// The level of every harmonic band of `f0` in the averaged power spectrum of
/// `signal`: the root of the mean power from half a harmonic below to half a
/// harmonic above.
fn band_levels(signal: &[f32], rate: u32, f0: f64, highest_hz: f64) -> Vec<f64> {
    use rustfft::{num_complex::Complex, FftPlanner};
    let size = 4096;
    let fft = FftPlanner::new().plan_fft_forward(size);
    let mut power = vec![0.0f64; size / 2 + 1];
    let mut start = 0;
    while start + size <= signal.len() {
        let mut frame: Vec<Complex<f64>> = (0..size)
            .map(|i| {
                let w = 0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / size as f64).cos();
                Complex::new(signal[start + i] as f64 * w, 0.0)
            })
            .collect();
        fft.process(&mut frame);
        for (p, c) in power.iter_mut().zip(&frame) {
            *p += c.norm_sqr();
        }
        start += size / 4;
    }
    let bin_hz = rate as f64 / size as f64;
    (1..)
        .map(|h| h as f64 * f0)
        .take_while(|&hz| hz <= highest_hz)
        .map(|hz| {
            let low = ((hz - 0.5 * f0) / bin_hz).ceil() as usize;
            let high = ((hz + 0.5 * f0) / bin_hz).floor() as usize;
            (power[low..=high].iter().sum::<f64>() / (high + 1 - low) as f64).sqrt()
        })
        .collect()
}

/// For a whisper, the tallest local maximum of the autocorrelation in the lag
/// range of tracked pitches must stay under this. Boersma (1993) uses 0.45 as
/// the voicing threshold of the autocorrelation pitch tracker in Praat, and a
/// sung vowel reaches 0.9 or more.
const WHISPER_PITCH_STRENGTH: f64 = 0.45;

#[test]
fn full_breath_is_a_whisper_with_the_voices_formants() {
    let mut failures = Failures::default();
    for rate in RATES {
        for (name, voice) in voices() {
            for midi in FORMANT_PITCHES {
                let case = format!("{name} {midi} whisper at {rate}");
                let sung = steady(&voice, midi, rate);
                let analysis = analysis_of(&sung);
                let out = render_mono(&sung.audio, rate, &analysis, &with_breath(&analysis, 1.0));
                let stretch = &out[middle(rate)];
                let (strength, lag) = pitch_strength(stretch, rate);
                failures.check(strength < WHISPER_PITCH_STRENGTH, || {
                    format!("{case}: autocorrelation peak {strength:.2} at {:.0} Hz", rate as f64 / lag as f64)
                });
                let change = db(rms(stretch), rms(&sung.audio[middle(rate)]));
                failures.check(change.abs() <= 12.0, || format!("{case}: level moved by {change:.1} dB"));
                let f0 = midi_to_hz(midi) as f64;
                let measured = formant_peaks(&band_levels(stretch, rate, f0, 4000.0), f0);
                let expected = expected_formants(&voice, f0, 1.0);
                if let (Some((m1, _)), Some((e1, _))) = (measured, expected) {
                    let off = m1 / e1 - 1.0;
                    failures.check(off.abs() <= 0.08, || format!("{case}: F1 at {m1:.0} Hz, expected {e1:.0} Hz"));
                } else {
                    failures.check(false, || format!("{case}: no formant peaks, measured {measured:?}"));
                }
            }
        }
    }
    failures.assert_none();
}

// --- Clicks -----------------------------------------------------------------

#[test]
fn a_plan_that_jumps_between_frames_does_not_click() {
    let mut failures = Failures::default();
    for rate in RATES {
        for (name, voice) in voices() {
            for midi in PITCHES {
                let sung = steady(&voice, midi, rate);
                let analysis = analysis_of(&sung);
                let frames = analysis.f0.len();
                let pitch: Vec<f32> = (0..frames)
                    .map(|i| analysis.f0[i] * if (i / 3) % 2 == 0 { 1.0 } else { 2f32.powf(3.0 / 12.0) })
                    .collect();
                let formant: Vec<f32> = (0..frames).map(|i| if (i / 4) % 2 == 0 { 1.0 } else { 1.12 }).collect();
                let tension: Vec<f32> = (0..frames).map(|i| if (i / 2) % 2 == 0 { -1.0 } else { 1.0 }).collect();
                let case = |what: &str| format!("{name} {midi} jumping {what} at {rate}");

                // Pitch and formant jumps are measured against the input.
                let pitch_and_formant = Plan { f0: pitch.clone(), formant: formant.clone(), ..unchanged(&analysis) };
                for (what, plan) in [
                    ("pitch", Plan { f0: pitch, ..unchanged(&analysis) }),
                    ("formant", Plan { formant, ..unchanged(&analysis) }),
                    ("pitch and formant", pitch_and_formant.clone()),
                ] {
                    let out = render_mono(&sung.audio, rate, &analysis, &plan);
                    failures.check_steps(&case(what), &sung.audio, &out);
                }

                // Tension 1 is brighter and steps further by design, so a
                // tension jump is measured against renders that hold -1 and 1.
                for (what, base) in [("tension", unchanged(&analysis)), ("pitch, formant and tension", pitch_and_formant)] {
                    let held = [-1.0f32, 1.0].map(|t| {
                        render_mono(&sung.audio, rate, &analysis, &Plan { tension: vec![t; frames], ..base.clone() })
                    });
                    let out = render_mono(&sung.audio, rate, &analysis, &Plan { tension: tension.clone(), ..base });
                    failures.check_steps_against(&case(what), &held, &out);
                }
            }
        }
    }
    failures.assert_none();
}

#[test]
fn breath_that_jumps_between_frames_does_not_click() {
    let mut failures = Failures::default();
    for rate in RATES {
        for (name, voice) in voices() {
            for midi in PITCHES {
                let sung = steady(&voice, midi, rate);
                let analysis = analysis_of(&sung);
                let breath = (0..analysis.f0.len()).map(|i| if (i / 5) % 2 == 0 { 0.0 } else { 0.5 }).collect();
                let out = render_mono(&sung.audio, rate, &analysis, &Plan { breath, ..unchanged(&analysis) });
                let steady_renders = [0.0f32, 0.5].map(|b| render_mono(&sung.audio, rate, &analysis, &with_breath(&analysis, b)));
                failures.check_steps_against(&format!("{name} {midi} jumping breath at {rate}"), &steady_renders, &out);
            }
        }
    }
    failures.assert_none();
}

// --- Unvoiced sound ---------------------------------------------------------

/// A consonant-like noise: no source tilt and three broad resonances, built
/// the same way as the synthetic singer's envelope.
fn fricative() -> Voice {
    Voice { formants: vec![(900.0, 160.0, 1.0), (2000.0, 200.0, 0.7), (3300.0, 260.0, 0.5)], source_tilt_db: 0.0, breath: 0.0 }
}

/// `seconds` of white noise filtered by `voice`'s envelope, with an RMS of
/// 0.1. The filter is a gain on every bin of one transform of the whole
/// buffer, so the noise has exactly that envelope.
fn noise_through(voice: &Voice, seconds: f64, rate: u32, seed: u64) -> Vec<f32> {
    use rustfft::{num_complex::Complex, FftPlanner};
    let length = (seconds * rate as f64).round() as usize;
    let mut noise = Noise::new(seed);
    let mut spectrum: Vec<Complex<f64>> = (0..length).map(|_| Complex::new(noise.sample() as f64, 0.0)).collect();
    let mut planner = FftPlanner::new();
    planner.plan_fft_forward(length).process(&mut spectrum);
    for (k, value) in spectrum.iter_mut().enumerate() {
        let bin = k.min(length - k);
        *value *= voice.envelope((bin as f64 * rate as f64 / length as f64) as f32) as f64;
    }
    planner.plan_fft_inverse(length).process(&mut spectrum);
    let audio: Vec<f32> = spectrum.iter().map(|c| c.re as f32).collect();
    let scale = 0.1 / rms(&audio) as f32;
    audio.iter().map(|x| x * scale).collect()
}

fn unvoiced_analysis(length: usize, rate: u32) -> Analysis {
    Analysis { sample_rate: rate, f0: vec![0.0; frame_count(length, rate)], energy: Vec::new(), notes: Vec::new() }
}

/// The peaks of `voice`'s envelope stretched by `scale`, found the same way
/// as in a measured spectrum with bins `bin_hz` apart.
fn expected_noise_peaks(voice: &Voice, scale: f64, bin_hz: f64, highest_hz: f64) -> Vec<f64> {
    let bins = (highest_hz / bin_hz) as usize + 2;
    let power: Vec<f64> = (0..bins).map(|k| (voice.envelope((k as f64 * bin_hz / scale) as f32) as f64).powi(2)).collect();
    spectral_peaks(&power, bin_hz, highest_hz, 3)
}

/// Every peak of the moved noise lies within 8 percent of the true envelope's
/// peak stretched by the scale, the same tolerance as for voiced formants.
#[test]
fn formants_of_unvoiced_noise_move_by_the_formant_scale() {
    let mut failures = Failures::default();
    for rate in RATES {
        let hiss = noise_through(&fricative(), 1.0, rate, 0xF41C + rate as u64);
        let analysis = unvoiced_analysis(hiss.len(), rate);
        let stretch = (0.1 * rate as f64) as usize..(0.9 * rate as f64) as usize;
        // -4 and +4 semitones, and the scale of gender 0.9.
        for scale in [0.794f32, 1.199, 1.26] {
            let case = format!("noise with formants times {scale} at {rate}");
            let highest = 4500.0 * scale as f64;
            let plan = Plan { formant: vec![scale; analysis.f0.len()], ..unchanged(&analysis) };
            let out = render_mono(&hiss, rate, &analysis, &plan);
            let (power, bin_hz) = average_power(&out[stretch.clone()], rate);
            let measured = spectral_peaks(&power, bin_hz, highest, 3);
            let expected = expected_noise_peaks(&fricative(), scale as f64, bin_hz, highest);
            let unmoved = expected_noise_peaks(&fricative(), 1.0, bin_hz, highest);
            println!("{case}: peaks {measured:.0?} Hz, expected {expected:.0?} Hz, unmoved {unmoved:.0?} Hz");
            failures.check(measured.len() == 3 && expected.len() == 3, || {
                format!("{case}: peaks {measured:.0?} Hz, expected {expected:.0?} Hz")
            });
            for (m, e) in measured.iter().zip(&expected) {
                let off = m / e - 1.0;
                failures.check(off.abs() <= 0.08, || format!("{case}: peak at {m:.0} Hz, expected {e:.0} Hz ({:+.1} %)", off * 100.0));
            }
            let change = db(rms(&out[stretch.clone()]), rms(&hiss[stretch.clone()]));
            failures.check(change.abs() <= 1.0, || format!("{case}: level moved by {change:.2} dB"));
        }
    }
    failures.assert_none();
}

/// A vowel the tracker calls unvoiced, as at a creaky phrase end, gets the
/// smoothed-spectrum warp. Its harmonics must stay clean: a static gain on a
/// steady vowel adds no noise. Real voices have a harmonics-to-noise ratio of
/// 15 to 25 dB, so noise 40 dB down is far below the voice's own.
#[test]
fn a_vowel_the_tracker_missed_keeps_clean_harmonics_when_formants_move() {
    let mut failures = Failures::default();
    for rate in RATES {
        for (name, voice) in voices() {
            for midi in [38.0f32, 45.0, 57.0] {
                let case = format!("{name} {midi} called unvoiced at {rate}");
                let sung = steady(&voice, midi, rate);
                let analysis = unvoiced_analysis(sung.audio.len(), rate);
                let plan = Plan { formant: vec![1.2; analysis.f0.len()], ..unchanged(&analysis) };
                let out = render_mono(&sung.audio, rate, &analysis, &plan);
                let hnr = harmonics_to_noise_db(&out[middle(rate)], rate, midi_to_hz(midi) as f64);
                failures.check(hnr >= 40.0, || format!("{case}: harmonics to noise {hnr:.1} dB"));
                failures.check_level(&case, &sung.audio[middle(rate)], &out[middle(rate)]);
            }
        }
    }
    failures.assert_none();
}

/// A note at A2 from 0.3 s to 0.7 s, over a consonant-like noise that runs
/// through the whole second. The analysis knows the note's exact pitch.
fn note_over_noise(rate: u32) -> (Vec<f32>, Analysis) {
    let sung = sing(&Voice::ah(), &[SungNote::steady(0.3, 0.4, 45.0)], 1.0, rate);
    let hiss = noise_through(&fricative(), 1.0, rate, 0xC0A5 + rate as u64);
    let audio = sung.audio.iter().zip(&hiss).map(|(v, n)| v + 0.5 * n).collect();
    (audio, analysis_of(&sung))
}

fn seconds(range: Range<f64>, rate: u32) -> Range<usize> {
    (range.start * rate as f64) as usize..(range.end * rate as f64) as usize
}

#[test]
fn the_edge_between_voice_and_noise_does_not_click() {
    let mut failures = Failures::default();
    for rate in RATES {
        let (audio, analysis) = note_over_noise(rate);
        let frames = analysis.f0.len();
        let plans = [
            ("formants up", Plan { formant: vec![1.2; frames], ..unchanged(&analysis) }),
            ("formants down", Plan { formant: vec![0.8; frames], ..unchanged(&analysis) }),
            ("tension", Plan { tension: vec![0.8; frames], ..unchanged(&analysis) }),
            (
                "male to female",
                Plan {
                    f0: analysis.f0.iter().map(|f| f * 2.0).collect(),
                    formant: vec![1.2; frames],
                    breath: vec![0.25; frames],
                    tension: vec![-0.27; frames],
                    notes: Vec::new(),
                },
            ),
        ];
        for (what, plan) in plans {
            let case = format!("{what} at {rate}");
            let out = render_mono(&audio, rate, &analysis, &plan);
            let steady = [0.05..0.25, 0.4..0.6, 0.75..0.95]
                .map(|r| largest_step(&out[seconds(r, rate)]))
                .into_iter()
                .fold(0.0, f32::max);
            for edge in [0.3, 0.7] {
                let ratio = largest_step(&out[seconds(edge - 0.03..edge + 0.03, rate)]) / steady;
                failures.check(ratio <= JUMP_STEP_LIMIT, || {
                    format!("{case}: around {edge} s the largest step is {ratio:.3} times that of the steady stretches")
                });
            }
        }
    }
    failures.assert_none();
}

#[test]
fn frames_with_a_neutral_plan_stay_unchanged_next_to_moved_ones() {
    let mut failures = Failures::default();
    for rate in RATES {
        let (audio, analysis) = note_over_noise(rate);
        // Formants and tension change up to 0.45 s, voice and noise alike.
        let changed = |i: usize| i as f64 * HOP_SECONDS < 0.45;
        let plan = Plan {
            formant: (0..analysis.f0.len()).map(|i| if changed(i) { 1.2 } else { 1.0 }).collect(),
            tension: (0..analysis.f0.len()).map(|i| if changed(i) { 0.8 } else { 0.0 }).collect(),
            ..unchanged(&analysis)
        };
        let out = render_mono(&audio, rate, &analysis, &plan);
        // A frame reaches 20 ms to each side and the level match 20 ms more.
        let calm = seconds(0.55..1.0, rate);
        let error = signal_to_error_db(&audio[calm.clone()], &out[calm]);
        failures.check(error >= 35.0, || format!("at {rate}: after the change, signal to error {error:.1} dB"));
        let moved = seconds(0.1..0.25, rate);
        let error = signal_to_error_db(&audio[moved.clone()], &out[moved]);
        failures.check(error < 10.0, || format!("at {rate}: the moved noise is unchanged, signal to error {error:.1} dB"));
    }
    failures.assert_none();
}

// --- An imperfect analysis --------------------------------------------------

/// `analysis` with every voiced run's edges moved by one or two frames, 10
/// cents of random error on every voiced frame, and a few isolated frames
/// inside the notes marked unvoiced.
fn damaged(analysis: &Analysis, seed: u64) -> Analysis {
    let mut f0 = analysis.f0.clone();
    let mut runs = Vec::new();
    let mut i = 0;
    while i < f0.len() {
        if f0[i] > 0.0 {
            let start = i;
            while i < f0.len() && f0[i] > 0.0 {
                i += 1;
            }
            runs.push((start, i));
        } else {
            i += 1;
        }
    }
    for (k, &(start, end)) in runs.iter().enumerate() {
        // Moves of the start and of the end, in frames. Positive is later.
        let (start_move, end_move): (isize, isize) = [(2, -1), (-1, 2), (1, -2), (-2, 1)][k % 4];
        let first = f0[start];
        let last = f0[end - 1];
        if start_move > 0 {
            f0[start..start + start_move as usize].fill(0.0);
        } else {
            f0[start.saturating_sub((-start_move) as usize)..start].fill(first);
        }
        if end_move < 0 {
            f0[end - (-end_move) as usize..end].fill(0.0);
        } else {
            let stop = (end + end_move as usize).min(f0.len());
            f0[end..stop].fill(last);
        }
    }
    let mut noise = Noise::new(seed);
    for (i, value) in f0.iter_mut().enumerate() {
        if *value > 0.0 {
            *value *= 2f32.powf(noise.sample() * 10.0 / 1200.0);
            if i % 37 == 0 {
                *value = 0.0;
            }
        }
    }
    Analysis { f0, ..analysis.clone() }
}

#[test]
fn an_imperfect_analysis_still_renders_cleanly() {
    let mut failures = Failures::default();
    for rate in RATES {
        let apart = [SungNote::steady(0.05, 0.3, 50.0), SungNote::steady(0.45, 0.3, 66.0)];
        let takes = [
            ("legato melody", legato_melody(rate)),
            ("two notes apart", sing(&Voice::ee(), &apart, 0.9, rate)),
            ("low ah", steady(&Voice::ah(), 45.0, rate)),
        ];
        for (name, sung) in &takes {
            let analysis = damaged(&analysis_of(sung), 0xDA3A_6ED0 + rate as u64);
            let case = format!("{name} with a damaged analysis at {rate}");
            let out = render_mono(&sung.audio, rate, &analysis, &unchanged(&analysis));
            let error = signal_to_error_db(&sung.audio, &out);
            failures.check(error >= 25.0, || format!("{case}: signal to error {error:.1} dB"));
            failures.check_steps(&case, &sung.audio, &out);
            for (what, plan) in [
                ("+3 st", shifted(&analysis, 3.0)),
                ("-5 st", shifted(&analysis, -5.0)),
                ("formants up", Plan { formant: vec![1.15; analysis.f0.len()], ..unchanged(&analysis) }),
            ] {
                let out = render_mono(&sung.audio, rate, &analysis, &plan);
                failures.check_steps(&format!("{case}, {what}"), &sung.audio, &out);
            }
        }
    }
    failures.assert_none();
}

// --- Shape and safety -------------------------------------------------------

/// A plan that uses every control at once.
fn busy(analysis: &Analysis) -> Plan {
    let frames = analysis.f0.len();
    Plan {
        f0: analysis.f0.iter().map(|&f| f * 1.12).collect(),
        formant: vec![1.1; frames],
        breath: vec![0.3; frames],
        tension: vec![0.5; frames],
        notes: Vec::new(),
    }
}

#[test]
fn stereo_channels_are_processed_alike() {
    let rate = 44_100;
    let sung = steady(&Voice::ah(), 57.0, rate);
    let analysis = analysis_of(&sung);
    let plan = busy(&analysis);
    let alone = render_mono(&sung.audio, rate, &analysis, &plan);

    let silent = vec![0.0f32; sung.audio.len()];
    let out = render(&[sung.audio.clone(), silent], rate, &analysis, &plan);
    assert_eq!(out.len(), 2);
    assert!(out[1].iter().all(|&x| x == 0.0), "a signal on the left leaked to the right");
    let error = signal_to_error_db(&alone, &out[0]);
    assert!(error >= 60.0, "the left channel differs from a mono render by {error:.1} dB");

    let half: Vec<f32> = sung.audio.iter().map(|x| 0.5 * x).collect();
    let out = render(&[sung.audio.clone(), half], rate, &analysis, &plan);
    let expected: Vec<f32> = out[0].iter().map(|x| 0.5 * x).collect();
    let error = signal_to_error_db(&expected, &out[1]);
    assert!(error >= 60.0, "a half-level copy on the right differs by {error:.1} dB");
}

/// How much two signals move together, from -1 to 1.
fn correlation(a: &[f32], b: &[f32]) -> f64 {
    let product: f64 = a.iter().zip(b).map(|(&x, &y)| f64::from(x) * f64::from(y)).sum();
    product / (rms(a) * rms(b) * a.len() as f64)
}

/// A plan that turns the whole take into a whisper and changes nothing else.
fn whisper(analysis: &Analysis) -> Plan {
    let frames = analysis.f0.len();
    Plan {
        f0: analysis.f0.clone(),
        formant: vec![1.0; frames],
        breath: vec![1.0; frames],
        tension: vec![0.0; frames],
        notes: Vec::new(),
    }
}

#[test]
fn channels_in_opposite_phase_stay_in_opposite_phase_as_a_whisper() {
    let rate = 44_100;
    let sung = steady(&Voice::ah(), 57.0, rate);
    let analysis = analysis_of(&sung);
    let against: Vec<f32> = sung.audio.iter().map(|x| -0.5 * x).collect();
    let out = render(&[sung.audio.clone(), against], rate, &analysis, &whisper(&analysis));

    let together = correlation(&out[0], &out[1]);
    assert!(together < -0.95, "the channels went in at a correlation of -1 and came out at {together:.2}");
}

#[test]
fn a_channel_that_changes_phase_half_way_keeps_each_half_as_a_whisper() {
    let rate = 44_100;
    let sung = steady(&Voice::ah(), 57.0, rate);
    let analysis = analysis_of(&sung);
    // The right channel is against the left in the first half and with it in
    // the second.
    let half = sung.audio.len() / 2;
    let right: Vec<f32> =
        sung.audio.iter().enumerate().map(|(i, x)| if i < half { -0.5 * x } else { 0.5 * x }).collect();
    let out = render(&[sung.audio.clone(), right], rate, &analysis, &whisper(&analysis));

    // Each half is measured away from the moment of the change and from the
    // ends of the take.
    let margin = rate as usize / 5;
    let first = correlation(&out[0][margin..half - margin], &out[1][margin..half - margin]);
    let second = correlation(&out[0][half + margin..out[0].len() - margin], &out[1][half + margin..out[1].len() - margin]);
    assert!(first < -0.95, "the first half went in at -1 and came out at {first:.2}");
    assert!(second > 0.95, "the second half went in at +1 and came out at {second:.2}");
}

#[test]
fn a_channel_whose_level_wobbles_against_the_other_keeps_a_steady_whisper() {
    // The right channel is the left one upside down, and its level moves
    // between 0.8 and 1.2 twice a second. The two stay in opposite phase the
    // whole time. Only which one is louder changes.
    let rate = 44_100;
    let sung = sing(&Voice::ah(), &[SungNote::steady(0.1, 1.8, 57.0)], 2.0, rate);
    let analysis = analysis_of(&sung);
    let right: Vec<f32> = sung
        .audio
        .iter()
        .enumerate()
        .map(|(i, x)| -(1.0 + 0.2 * (std::f32::consts::TAU * 2.0 * i as f32 / rate as f32).sin()) * x)
        .collect();
    let wobbling = render(&[sung.audio.clone(), right], rate, &analysis, &whisper(&analysis));
    let steady_right: Vec<f32> = sung.audio.iter().map(|x| -x).collect();
    let steady = render(&[sung.audio.clone(), steady_right], rate, &analysis, &whisper(&analysis));

    // The left channel went in the same both times, so its whisper must have
    // the same level in every 50 ms of the note.
    let piece = rate as usize / 20;
    let from = (0.3 * rate as f64) as usize;
    let to = (1.7 * rate as f64) as usize;
    let mut deepest_dip = 0.0f64;
    for start in (from..to - piece).step_by(piece) {
        let dip = db(rms(&steady[0][start..start + piece]), rms(&wobbling[0][start..start + piece]));
        deepest_dip = deepest_dip.max(dip);
    }
    assert!(deepest_dip < 1.0, "the left whisper dips by {deepest_dip:.1} dB when only the right level moves");
    assert!(correlation(&wobbling[0][from..to], &wobbling[1][from..to]) < -0.9);
}

#[test]
fn the_same_input_always_gives_the_same_output() {
    let rate = 44_100;
    let sung = steady(&Voice::ee(), 57.0, rate);
    let analysis = analysis_of(&sung);
    let plan = busy(&analysis);
    let first = render(std::slice::from_ref(&sung.audio), rate, &analysis, &plan);
    let second = render(std::slice::from_ref(&sung.audio), rate, &analysis, &plan);
    assert_eq!(first, second);
}

#[test]
fn odd_inputs_do_not_panic() {
    let rate = 44_100;
    let finite = |out: &[Vec<f32>]| out.iter().all(|c| c.iter().all(|x| x.is_finite()));
    let empty_analysis = Analysis { sample_rate: rate, f0: Vec::new(), energy: Vec::new(), notes: Vec::new() };
    let empty_plan = unchanged(&empty_analysis);

    assert!(render(&[], rate, &empty_analysis, &empty_plan).is_empty());
    let out = render(&[Vec::new(), Vec::new()], rate, &empty_analysis, &empty_plan);
    assert_eq!(out, vec![Vec::<f32>::new(), Vec::new()]);

    // Shorter than one period of the note it claims to hold.
    let short: Vec<f32> = (0..50).map(|i| (i as f32 * 0.03).sin()).collect();
    let analysis = Analysis { f0: vec![220.0; 3], ..empty_analysis.clone() };
    let out = render(std::slice::from_ref(&short), rate, &analysis, &busy(&analysis));
    assert_eq!(out[0].len(), 50);
    assert!(finite(&out));

    // All unvoiced: breath acts on voiced sound only, so the audio passes
    // through. Every control at once still gives finite samples.
    let mut noise = Noise::new(3);
    let hiss: Vec<f32> = (0..rate as usize / 2).map(|_| 0.3 * noise.sample()).collect();
    let frames = frame_count(hiss.len(), rate);
    let analysis = Analysis { f0: vec![0.0; frames], ..empty_analysis.clone() };
    let out = render(std::slice::from_ref(&hiss), rate, &analysis, &with_breath(&analysis, 1.0));
    let error = signal_to_error_db(&hiss, &out[0]);
    assert!(error >= 100.0, "unvoiced audio changed with breath alone: signal to error {error:.1} dB");
    let plan = Plan { breath: vec![1.0; frames], tension: vec![1.0; frames], formant: vec![2.0; frames], ..unchanged(&analysis) };
    assert!(finite(&render(std::slice::from_ref(&hiss), rate, &analysis, &plan)));

    // Arrays shorter and longer than the frame count, and values that are not
    // finite.
    let sung = steady(&Voice::ee(), 57.0, rate);
    let full = analysis_of(&sung);
    let half = full.f0.len() / 2;
    let analysis = Analysis { f0: full.f0[..half].to_vec(), ..full.clone() };
    let mut long_f0 = full.f0.clone();
    long_f0.extend(std::iter::repeat_n(300.0, 500));
    let plans = [
        Plan { f0: long_f0, formant: vec![1.2; 3], breath: Vec::new(), tension: vec![0.5; 5000], notes: Vec::new() },
        Plan { f0: vec![f32::NAN; half], formant: vec![f32::INFINITY; half], breath: vec![f32::NAN; half], tension: vec![-f32::INFINITY; half], notes: Vec::new() },
        Plan { f0: Vec::new(), formant: Vec::new(), breath: Vec::new(), tension: Vec::new(), notes: Vec::new() },
    ];
    for plan in &plans {
        let out = render(std::slice::from_ref(&sung.audio), rate, &analysis, plan);
        assert_eq!(out[0].len(), sung.audio.len());
        assert!(finite(&out));
    }
    let broken = Analysis { f0: full.f0.iter().map(|&f| if f > 0.0 { f32::NAN } else { -5.0 }).collect(), ..full.clone() };
    let out = render(std::slice::from_ref(&sung.audio), rate, &broken, &busy(&full));
    assert!(finite(&out));
    let out = render(std::slice::from_ref(&sung.audio), 0, &full, &busy(&full));
    assert_eq!(out[0], sung.audio);

    // Channels of different lengths and samples that are not finite.
    let mut damaged_audio = sung.audio.clone();
    damaged_audio[1000] = f32::NAN;
    damaged_audio[2000] = f32::INFINITY;
    let out = render(&[damaged_audio, sung.audio[..1000].to_vec()], rate, &full, &busy(&full));
    assert_eq!((out[0].len(), out[1].len()), (sung.audio.len(), 1000));
    assert!(finite(&out));
}

// --- A voice with causal ringing --------------------------------------------

/// An impulse train at a whole number of samples per period, through three
/// two-pole resonators, from 0.1 s to 0.7 s of a 0.8 s take. The resonators
/// ring after every impulse, as a vocal tract does. Returns the audio and its
/// true pitch per frame.
fn ringing_voice(rate: u32) -> (Vec<f32>, Vec<f32>) {
    let period = (rate as f64 / 220.0).round() as usize;
    let length = (0.8 * rate as f64) as usize;
    let (start, end) = ((0.1 * rate as f64) as usize, (0.7 * rate as f64) as usize);
    let fade = (0.015 * rate as f64) as usize;
    let mut audio = vec![0.0f64; length];
    let mut n = start;
    while n < end {
        let edge = (n - start).min(end - n) as f64 / fade as f64;
        audio[n] = 0.5 - 0.5 * (std::f64::consts::PI * edge.min(1.0)).cos();
        n += period;
    }
    for (hz, bandwidth) in [(600.0, 80.0), (1200.0, 100.0), (2600.0, 150.0)] {
        let radius = (-std::f64::consts::PI * bandwidth / rate as f64).exp();
        let angle = std::f64::consts::TAU * hz / rate as f64;
        let (a1, a2) = (2.0 * radius * angle.cos(), -radius * radius);
        let (mut y1, mut y2) = (0.0, 0.0);
        for x in audio.iter_mut() {
            let y = *x + a1 * y1 + a2 * y2;
            (y2, y1) = (y1, y);
            *x = y;
        }
    }
    let peak = audio.iter().fold(0.0f64, |m, x| m.max(x.abs()));
    let audio: Vec<f32> = audio.iter().map(|x| (0.5 * x / peak) as f32).collect();
    let f0 = (0..frame_count(length, rate))
        .map(|i| {
            let time = i as f64 * HOP_SECONDS;
            if (0.1..0.7).contains(&time) { (rate as f64 / period as f64) as f32 } else { 0.0 }
        })
        .collect();
    (audio, f0)
}

#[test]
fn a_voice_that_rings_after_each_pulse_renders_too() {
    let mut failures = Failures::default();
    for rate in RATES {
        let (audio, f0) = ringing_voice(rate);
        let analysis = Analysis { sample_rate: rate, f0, energy: Vec::new(), notes: Vec::new() };
        let out = render_mono(&audio, rate, &analysis, &unchanged(&analysis));
        let error = signal_to_error_db(&audio, &out);
        failures.check(error >= 35.0, || format!("ringing at {rate}: signal to error {error:.1} dB"));

        let case = format!("ringing +4 st at {rate}");
        let out = render_mono(&audio, rate, &analysis, &shifted(&analysis, 4.0));
        let target = analysis.f0[(0.4 / HOP_SECONDS) as usize] as f64 * 2f64.powf(4.0 / 12.0);
        let error = cents(target, pitch_hz(&out[middle(rate)], rate));
        failures.check(error.abs() <= 5.0, || format!("{case}: pitch is {error:+.1} cents off"));
        failures.check_level(&case, &audio[middle(rate)], &out[middle(rate)]);
        failures.check_steps(&case, &audio, &out);
    }
    failures.assert_none();
}

// --- Pitch marks ------------------------------------------------------------

#[test]
fn pitch_marks_sit_on_the_glottal_pulses() {
    use super::{controls::Controls, marks};
    let mut failures = Failures::default();
    for rate in RATES {
        let mut takes: Vec<(String, Performance)> = Vec::new();
        for (name, voice) in voices() {
            for midi in PITCHES {
                takes.push((format!("{name} {midi}"), steady(&voice, midi, rate)));
            }
        }
        takes.push(("legato melody".into(), legato_melody(rate)));
        for (name, sung) in &takes {
            let analysis = analysis_of(sung);
            let controls = Controls::new(&analysis, &unchanged(&analysis), sung.audio.len(), rate);
            let marks = marks::place(&sung.audio, &controls, rate);
            let voiced: Vec<f64> = marks.runs.iter().flat_map(|r| marks.positions[r.clone()].iter().copied()).collect();
            // Away from the fades at the edges of a voiced stretch, every pulse
            // has a mark within a hundredth of a millisecond.
            let away_from_edges = |seconds: f64| {
                let first = ((seconds - 0.02) / HOP_SECONDS).floor().max(0.0) as usize;
                let last = ((seconds + 0.02) / HOP_SECONDS).ceil() as usize;
                (first..=last).all(|i| sung.f0.get(i).is_some_and(|&f| f > 0.0))
            };
            for &pulse in sung.pulses.iter().filter(|&&p| away_from_edges(p)) {
                let at = pulse * rate as f64;
                let nearest = voiced.iter().map(|m| (m - at).abs()).fold(f64::MAX, f64::min);
                failures.check(nearest * 1000.0 / rate as f64 <= 0.01, || {
                    format!("{name} at {rate}: the pulse at {pulse:.4} s is {nearest:.2} samples from a mark")
                });
            }
        }
    }
    failures.0.truncate(20);
    failures.assert_none();
}

// --- Speed ------------------------------------------------------------------

#[test]
#[ignore = "measures the machine as well as the code, run it by name"]
fn rendering_runs_30_times_faster_than_real_time() {
    let rate = 44_100;
    let notes: Vec<SungNote> = (0..20)
        .map(|i| SungNote::steady(0.5 * i as f64, 0.45, 50.0 + (i * 5 % 17) as f32).with_vibrato(30.0, 5.5))
        .collect();
    let sung = sing(&Voice::ah(), &notes, 10.0, rate);
    let analysis = analysis_of(&sung);
    let plan = busy(&analysis);
    // The other tests run at the same time and take CPU from this one. The
    // fastest of repeated runs, over up to 30 seconds while they finish, is
    // the speed of the render itself.
    let began = std::time::Instant::now();
    let mut fastest = f64::MAX;
    while 10.0 / fastest < 30.0 && began.elapsed().as_secs() < 30 {
        let started = std::time::Instant::now();
        let out = render(std::slice::from_ref(&sung.audio), rate, &analysis, &plan);
        fastest = fastest.min(started.elapsed().as_secs_f64());
        assert_eq!(out[0].len(), sung.audio.len());
    }
    let speed = 10.0 / fastest;
    println!("render speed: {speed:.0} times real time ({:.1} ms for 10 s)", fastest * 1000.0);
    assert!(speed >= 30.0, "rendering ran only {speed:.1} times faster than real time");
}

// --- Large shifts -----------------------------------------------------------

/// Shifts of an octave and of a fifth lie outside the acceptance list. This
/// prints what happens to them, for a person to read:
/// `cargo test --lib large_shifts -- --ignored --nocapture`.
#[test]
#[ignore = "prints measurements, run it by name"]
fn large_shifts_are_measured() {
    // Every shift starts from a note whose target stays inside the tracked
    // range and, where it can, low enough to show two formant peaks.
    let cases = [(57.0f32, -12.0f32), (69.0, -12.0), (50.0, -7.0), (57.0, -7.0), (43.0, 7.0), (57.0, 7.0), (43.0, 12.0), (57.0, 12.0)];
    for rate in RATES {
        for (name, voice) in voices() {
            for (midi, semitones) in cases {
                let sung = steady(&voice, midi, rate);
                let analysis = analysis_of(&sung);
                let out = render_mono(&sung.audio, rate, &analysis, &shifted(&analysis, semitones));
                let stretch = middle(rate);
                let f0 = midi_to_hz(midi + semitones) as f64;
                let formants = match (measured_formants(&out, rate, f0), expected_formants(&voice, f0, 1.0)) {
                    (Some((a, b)), Some((c, d))) => format!("F1 {:+.1} %, F2 {:+.1} %", (a / c - 1.0) * 100.0, (b / d - 1.0) * 100.0),
                    _ => "no two formant peaks".to_string(),
                };
                println!(
                    "{name} {midi} {semitones:+} st at {rate}: pitch {:+.2} cents, level {:+.2} dB, largest step {:.2} times, harmonics to noise {:.1} dB, {formants}",
                    cents(f0, pitch_hz(&out[stretch.clone()], rate)),
                    db(rms(&out[stretch.clone()]), rms(&sung.audio[stretch.clone()])),
                    largest_step(&out) / largest_step(&sung.audio),
                    harmonics_to_noise_db(&out[stretch.clone()], rate, f0),
                );
            }
        }
    }
}


//! Shape the voice on the performed clock. The generator's pitch is known,
//! so even a melisma outside its register needs no pitch analysis.

use std::f32::consts::TAU;

use super::{Controls, Pitch, Plan, HOP, SAMPLE_RATE};
use crate::render::{equalize, shape_synthesized};
use crate::synthesis::ipa::VOWELS;
use crate::synthesis::performance::smooth;
use crate::synthesis::timing::Span;
use crate::synthesis::tract::vowel_formants;
use crate::synthesis::Voice;
use crate::{frame_count, HOP_SECONDS};

pub(super) fn shape(
    source: &[f32],
    pcm: &mut [f32],
    spans: &[Span],
    plan: &Plan,
    voice: &Voice,
    pitch: &Pitch,
    first: usize,
) {
    let offset = spans[0].start;
    pcm.copy_from_slice(source);
    for span in spans
        .iter()
        .filter(|p| p.syllabic || VOWELS.contains(p.symbol))
    {
        let range = span.start - offset..span.end - offset;
        sustain(
            &source[range.clone()],
            &mut pcm[range.clone()],
            span.start,
            plan,
            &pitch.native,
            first + range.start,
        );
    }

    let mut native = Vec::new();
    let mut colour = crate::Plan {
        f0: Vec::new(),
        formant: Vec::new(),
        breath: Vec::new(),
        tension: Vec::new(),
        notes: Vec::new(),
    };
    let step = (f64::from(SAMPLE_RATE) * HOP_SECONDS).round() as usize;
    let mut focus = false;
    for i in 0..frame_count(pcm.len(), SAMPLE_RATE) {
        let sample = (i * step).min(pcm.len() - 1);
        let c = plan.controls(offset + sample);
        let frame = (first + sample) / HOP;
        let hz = pitch.native[frame];
        focus |= c.metal > 0.0 || c.twang > 0.0 || c.support > f32::EPSILON;
        native.push(if hz >= 55.0 { hz } else { 0.0 });
        colour.f0.push(if hz >= 55.0 {
            pitch.performed[frame]
        } else {
            0.0
        });
        colour
            .formant
            .push(((voice.formant + c.twang * 0.7) / 12.0).exp2());
        colour.breath.push(c.breath);
        colour
            .tension
            .push(c.tension + 0.48 * c.metal + 0.64 * (c.density - 0.5));
    }
    shape_synthesized(pcm, SAMPLE_RATE, &native, &colour);

    if focus {
        equalize(pcm, SAMPLE_RATE, |sample, bin_hz, gains| {
            let hz = pitch.performed[(first + sample) / HOP];
            let time = offset + sample;
            let c = plan.controls(time);
            let shaped = resonance(c, hz, bin_hz, gains);
            if c.support <= f32::EPSILON || hz < 65.0 {
                return shaped;
            }
            let span = spans[spans.partition_point(|p| p.end <= time)];
            let Some(formants) = vowel_formants(span.symbol) else {
                return shaped;
            };
            if !shaped {
                gains.fill(1.0);
            }
            shape_vowel(c, voice.formant, formants, hz, bin_hz, gains);
            true
        });
    }

    for span in spans.iter().filter(|p| matches!(p.symbol, 'p' | 't' | 'k')) {
        soften_release(pcm, span.start - offset..span.end - offset);
    }

    let mut phase = 0.0_f32;
    let mut sibilance = 1.0;
    let length = pcm.len();
    // A hum at either edge starts or ends in a voiced closure. Shape its
    // breath attack and release without fading transitions inside the line.
    if spans[0].syllabic {
        let rise = (spans[0].end - offset).min(3_000) / 3;
        for (i, sample) in pcm[..rise].iter_mut().enumerate() {
            *sample *= smooth(i as f32 / rise as f32);
        }
    }
    let last = spans[spans.len() - 1];
    if last.syllabic {
        let fall = (last.end - last.start).min(6_000) / 3;
        for (i, sample) in pcm[length - fall..].iter_mut().rev().enumerate() {
            *sample *= smooth(i as f32 / fall as f32);
        }
    }
    for span in spans {
        let level = if "fvθðszʃʒʧʤ".contains(span.symbol) {
            voice.sibilance
        } else {
            1.0
        };
        let samples = &mut pcm[span.start - offset..span.end - offset];
        for (time, sample) in (span.start..span.end).zip(samples) {
            let i = time - offset;
            let c = plan.controls(time);
            let frame = (first + i) / HOP;
            let hz = pitch.performed[frame].max(0.0);
            sibilance += 0.015 * (level - sibilance);
            phase = (phase + 0.5 * TAU * hz / SAMPLE_RATE as f32) % TAU;
            let flutter = if pitch.native[frame] >= 55.0 {
                0.47 * c.roughness * phase.sin()
            } else {
                0.0
            };
            let edge = i.min(length - 1 - i) as f32 / 84.0;
            *sample *= c.gain * (1.0 + flutter) * sibilance * edge.min(1.0);
        }
    }
}

/// The generator can put more energy into the release of a voiceless
/// stop than into the whole following note. It can even predict an F0
/// through the burst. Scale the complete stop before applying written
/// dynamics, leaving 6 dB for accents. Ease back over 4 ms on either side.
fn soften_release(pcm: &mut [f32], stop: std::ops::Range<usize>) {
    const CEILING: f32 = 0.5;
    const RAMP: usize = SAMPLE_RATE as usize / 250;
    let peak = pcm[stop.clone()]
        .iter()
        .fold(0.0_f32, |p, x| p.max(x.abs()));
    if peak <= CEILING {
        return;
    }
    let gain = CEILING / peak;
    let first = stop.start.saturating_sub(RAMP);
    let end = (stop.end + RAMP).min(pcm.len());
    for (i, x) in (first..end).zip(&mut pcm[first..end]) {
        let distance = stop
            .start
            .saturating_sub(i)
            .max((i + 1).saturating_sub(stop.end));
        *x *= gain + (1.0 - gain) * smooth(distance as f32 / RAMP as f32);
    }
}

/// Metal favours the second partial over the first. Twang concentrates a
/// higher band of partials. Follow pitch for the former, but keep the latter
/// in the 2–4 kHz region as the singer moves between notes. These are gentle
/// biases on the vowel's own spectrum, not absolute harmonic targets.
fn resonance(c: Controls, hz: f32, bin_hz: f32, gains: &mut [f32]) -> bool {
    if hz < 55.0 || (c.metal == 0.0 && c.twang == 0.0) {
        return false;
    }
    const DB_TO_LN: f32 = std::f32::consts::LN_10 / 20.0;
    let metal = c.metal * c.metal;
    let presence = c.twang * (6.0 + 12.0 * c.twang);
    let bell = |x: f32| {
        let v = (1.0 - x * x).max(0.0);
        v * v
    };
    let inv_width = 1.0 / (0.62 * hz).max(60.0);
    let two_hz = 2.0 * hz;
    const INV_FOCUS_W: f32 = 1.0 / 1700.0;
    for (i, gain) in gains.iter_mut().enumerate() {
        let bin = i as f32 * bin_hz;
        let first = bell((bin - hz) * inv_width);
        let second = bell((bin - two_hz) * inv_width);
        let focus = bell((bin - 2900.0) * INV_FOCUS_W);
        let db = metal * (5.0 * second - 7.5 * first) + presence * focus;
        *gain = if db == 0.0 { 1.0 } else { (db * DB_TO_LN).exp() };
    }
    true
}

/// A moving harmonic crosses a relatively stationary vocal-tract resonance.
/// Its level changes even at constant breath pressure. Use broad peaks so
/// the generator's own vowel and the singer's identity remain audible.
fn shape_vowel(
    c: Controls,
    shift: f32,
    [first, second, third]: [f32; 3],
    hz: f32,
    bin_hz: f32,
    gains: &mut [f32],
) {
    const DB_TO_LN: f32 = std::f32::consts::LN_10 / 20.0;
    const TEN_OVER_LN10: f32 = 10.0 * std::f32::consts::LOG10_E;
    let openness = smooth((first - 380.0) / 310.0);
    let back = 1.0 - smooth((second - 1230.0) / 940.0);
    let close_front = (1.0 - back) * (1.0 - smooth((first - 310.0) / 155.0));
    let scale = (1.0 + 0.115 * smooth((c.reference - 120.0) / 89.0))
        * ((shift + 0.7 * c.twang) / 12.0).exp2();
    let effort = c.tension.clamp(-0.5, 0.5);
    // Leave space for the fundamental on high notes. For /i/, narrow the
    // first peak and bring out the higher pair that distinguish it from /e/.
    let f1 = ((first + 34.0 - 76.0 * close_front) * scale).max(1.075 * hz);
    let f2 = second * scale;
    let f3 = third * scale;
    let weight_ln = c.support * (1.0 - 0.40 * c.metal) * DB_TO_LN;
    let to_centre = (-c.vibrato_offset.clamp(-0.56, 0.56) / 12.0).exp2();
    let bell = |x: f32| {
        let v = (1.0 - x * x).max(0.0);
        v * v
    };
    const INV_420: f32 = 1.0 / 420.0;
    const INV_550: f32 = 1.0 / 550.0;
    const INV_430: f32 = 1.0 / 430.0;
    const INV_1200: f32 = 1.0 / 1200.0;
    let inv_w1 = 1.0 / (280.0 + 40.0 * openness - 120.0 * close_front);
    let inv_w2 = 1.0 / (245.0 + 100.0 * back + 360.0 * close_front);
    let inv_w3 = 1.0 / (435.0 + 180.0 * close_front);
    let c_low = 5.8 + 3.6 * openness + 3.0 * effort + 5.0 * close_front;
    let c_mid = 4.7 + 1.9 * back + 3.9 * effort + 11.0 * close_front;
    let c_up = 1.8 - back + 1.5 * effort + 10.4 * close_front;
    let f1_live = f1 * (1.0 + 0.125 * effort);
    let f2_live = f2 * (1.0 + 0.052 * effort);
    let f3_live = f3 * (1.0 - 0.024 * effort);
    const INV_C1: f32 = 1.0 / 82.0;
    const INV_C2: f32 = 1.0 / 105.0;
    const INV_C3: f32 = 1.0 / 150.0;
    for (i, gain) in gains.iter_mut().enumerate() {
        let f = i as f32 * bin_hz;
        let low = bell((f - f1) * inv_w1);
        let middle = bell((f - f2) * inv_w2);
        let upper = bell((f - f3) * inv_w3);
        let db = c_low * low
            + c_mid * middle
            + c_up * upper
            - 4.8 * openness * smooth((f1 - f) * INV_430)
            - 5.0 * back * (smooth((f - f2) * INV_420) * smooth((f3 - f) * INV_550))
            - 6.0 * close_front * (smooth((f - f1) * INV_420) * smooth((f2 - f) * INV_550))
            - 2.5 * smooth((f - 3450.0) * INV_1200);
        let fc = f * to_centre;
        let r1 = (fc - f1) * INV_C1;
        let l1 = (f - f1_live) * INV_C1;
        let r2 = (fc - f2) * INV_C2;
        let l2 = (f - f2_live) * INV_C2;
        let r3 = (fc - f3) * INV_C3;
        let l3 = (f - f3_live) * INV_C3;
        let change = ((1.0 + r1 * r1) * (1.0 + r2 * r2) * (1.0 + r3 * r3))
            / ((1.0 + l1 * l1) * (1.0 + l2 * l2) * (1.0 + l3 * l3));
        let db = db + (TEN_OVER_LN10 * change.ln()).clamp(-7.0, 7.0);
        *gain *= (db * weight_ln).exp();
    }
}

/// A held acoustic frame can imprint a faint buzz at the decoder hop rate.
/// Average a little of the adjacent vocal cycles into the current cycle. The
/// phase stays put and actual harmonics add in phase. Leave speech, transients
/// and the first and last few cycles alone. Breath and roughness come later.
fn sustain(source: &[f32], pcm: &mut [f32], start: usize, plan: &Plan, f0: &[f32], first: usize) {
    let read = |position: f32| {
        let i = position as usize;
        source[i] + (position - i as f32) * (source[i + 1] - source[i])
    };
    let mut amount = 0.0;
    for (i, x) in pcm.iter_mut().enumerate() {
        let frame = (first + i) as f32 / HOP as f32 - 0.5;
        let j = frame.max(0.0) as usize;
        let a = f0[j];
        let b = f0.get(j + 1).copied().unwrap_or(a);
        let hz = a + (b - a) * frame.max(0.0).fract();
        let stable = smooth(1.0 - (a - b).abs() / (0.12 * hz.max(1.0)));
        let weight = if a.min(b) > 65.0 {
            stable * plan.controls(start + i).song
        } else {
            0.0
        };
        amount += 0.012 * (weight - amount);
        if amount < 0.001 || hz < 65.0 {
            continue;
        }
        let period = SAMPLE_RATE as f32 / hz;
        let edge = i.min(source.len() - 1 - i) as f32;
        let ramp = smooth((edge - period - 2.0) / (0.032 * SAMPLE_RATE as f32));
        if ramp > 0.0 {
            let sum = read(i as f32 - period) + read(i as f32 + period);
            *x += 0.23 * amount * ramp * (sum - 2.0 * *x);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::synthesis::{ipa, performance::mode, Length, Score, Syllable};

    fn sine(frequency: f32, sample: usize) -> f32 {
        (TAU * frequency * sample as f32 / SAMPLE_RATE as f32).sin()
    }

    #[test]
    fn vibrato_brightens_partials_approaching_a_resonance_and_softens_those_leaving() {
        let formants = vowel_formants('i').unwrap();
        let envelope = |vibrato_offset| {
            let c = Controls {
                reference: 110.0,
                support: 0.8,
                vibrato_offset,
                ..Controls::default()
            };
            let mut gains = [1.0; 401];
            shape_vowel(c, 0.0, formants, 190.0, 10.0, &mut gains);
            gains
        };
        let low = envelope(-0.4);
        let high = envelope(0.4);
        // Opposite sides of the second resonance at 2250 Hz.
        assert!(high[215] > low[215]);
        assert!(high[235] < low[235]);
    }

    #[test]
    fn an_excessive_release_keeps_its_shape_and_leaves_the_vowel_alone() {
        let mut pcm = vec![0.25; 900];
        soften_release(&mut pcm, 0..72);
        assert_eq!(pcm, vec![0.25; 900]);
        pcm[345..349].copy_from_slice(&[-2.0, 0.625, 0.25, -0.75]);
        let original = pcm.clone();
        soften_release(&mut pcm, 300..600);
        assert_eq!(pcm[..200], original[..200]);
        assert_eq!(pcm[700..], original[700..]);
        for i in 300..600 {
            assert_eq!(pcm[i], original[i] * 0.25);
        }
        assert!(pcm[200..300].windows(2).all(|w| w[0] >= w[1]));
        assert!(pcm[600..700].windows(2).all(|w| w[0] <= w[1]));
    }

    fn level(audio: &[f32], hz: f32) -> f32 {
        // The middle 200 ms has a whole number of cycles at each test pitch.
        let start = SAMPLE_RATE as usize / 10;
        let window = &audio[start..3 * start];
        let mut real = 0.0;
        let mut imaginary = 0.0;
        for (i, x) in window.iter().enumerate() {
            let (s, c) = (TAU * hz * i as f32 / SAMPLE_RATE as f32).sin_cos();
            real += x * c;
            imaginary += x * s;
        }
        2.0 * real.hypot(imaginary) / window.len() as f32
    }

    #[test]
    fn a_high_note_keeps_its_fundamental_instead_of_falling_an_octave() {
        let mut vowel: Vec<_> = (0..SAMPLE_RATE as usize * 2 / 5)
            .map(|i| 0.3 * sine(300.0, i) + 0.2 * sine(600.0, i))
            .collect();
        let frames = frame_count(vowel.len(), SAMPLE_RATE);
        let plan = crate::Plan {
            f0: vec![1800.0; frames],
            formant: Vec::new(),
            tension: Vec::new(),
            breath: Vec::new(),
            notes: Vec::new(),
        };
        shape_synthesized(&mut vowel, SAMPLE_RATE, &vec![300.0; frames], &plan);
        assert!(level(&vowel, 1800.0) > 0.15);
        assert!(level(&vowel, 900.0) < 0.01);
        assert!(level(&vowel, 300.0) < 0.01);
    }

    #[test]
    fn sustaining_a_vowel_reduces_hop_sidebands_and_leaves_speech_untouched() {
        let mut score = Score {
            segments: vec![Syllable {
                ipa: "ɑ".into(),
                length: Some(Length::Total(0.4)),
                ..Syllable::default()
            }
            .into()],
            ..Score::default()
        };
        let count = SAMPLE_RATE as usize * 2 / 5;
        let input: Vec<_> = (0..count)
            .map(|i| sine(240.0, i) + 0.1 * sine(320.0, i))
            .collect();
        let mut output = input.clone();
        let pitch = vec![240.0; count / HOP];
        let plan = Plan::new(&score, &ipa::parse(&score).unwrap(), None).unwrap();
        sustain(&input, &mut output, 0, &plan, &pitch, 0);
        assert_eq!(input, output);

        score.sung = Some(crate::Curve::constant(1.0));
        let plan = Plan::new(&score, &ipa::parse(&score).unwrap(), None).unwrap();
        sustain(&input, &mut output, 0, &plan, &pitch, 0);
        assert!((level(&output, 240.0) - 1.0).abs() < 0.002);
        assert!(level(&output, 320.0).abs() < 0.04);
        assert_eq!(input[..100], output[..100]);
    }

    #[test]
    fn harmonic_balance_and_upper_band_focus_can_change_at_fixed_power() {
        let clip = |name| {
            let [metal, density, twang] = mode(name).unwrap();
            let c = Controls {
                metal,
                density,
                twang,
                ..Controls::default()
            };
            let mut audio: Vec<_> = (0..SAMPLE_RATE as usize * 2 / 5)
                .map(|i| sine(240.0, i) + sine(480.0, i) + 0.15 * sine(2880.0, i))
                .collect();
            equalize(&mut audio, SAMPLE_RATE, |_, bins, gains| {
                resonance(c, 240.0, bins, gains)
            });
            audio
        };
        let broad = clip("overdrive");
        let focused = clip("edge");
        assert!(level(&broad, 480.0) > 2.0 * level(&broad, 240.0));
        assert!(level(&focused, 2880.0) > 2.0 * level(&broad, 2880.0));
        let power = |audio: &[f32]| audio.iter().map(|x| x * x).sum::<f32>();
        assert!((power(&broad) / power(&focused) - 1.0).abs() < 0.02);
    }
}

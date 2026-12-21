//! An inhalation occupies a pause in the performance. Both engines leave
//! that interval open, so it can use the same noise source and timing.

use super::ipa::Phone;
use super::performance::smooth;
use super::tract::{resonance, Resonator};
use super::{Plan, Score, Segment, SAMPLE_RATE};

pub(super) fn render(score: &Score, phones: &[Phone], plan: &Plan, output: &mut [f32]) {
    let formant = (score.voice.formant / 12.0).exp2();
    for (phone, span) in phones.iter().zip(&plan.spans) {
        let Segment::Inhale { gain, .. } = score.segments[phone.block] else {
            continue;
        };

        // Sung breaths concentrate noise in a broad band around 1.6–1.7 kHz
        // (Nakano et al., https://staff.aist.go.jp/t.nakano/Breath/).
        let focus = resonance(1420.0 * formant, 1200.0 * formant);
        let mut lower = Resonator::default();
        let mut middle = Resonator::default();
        let mut upper = Resonator::default();
        let mut throat = Resonator::default();
        let mut noise = 0x73b8_914du32 ^ span.start as u32;
        let mut air = 0.0;
        let mut surge = 0.0;
        let mut flow = 0.0;
        let duration = span.end - span.start;
        let fade_in = (duration as f32 * 0.36).min(0.12 * SAMPLE_RATE as f32);
        let fade_out = (duration as f32 * 0.76).min(0.25 * SAMPLE_RATE as f32);
        for (offset, sample) in output[span.start..span.end].iter_mut().enumerate() {
            noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let white = noise as i32 as f32 / i32::MAX as f32;
            air += 0.41 * (white - air);
            surge += 0.003 * (white - surge);
            flow += 0.002 * (surge - flow);

            // Open toward a vowel as the air enters. A stationary spray
            // of high-frequency noise here reads as an extra fricative.
            let opening = smooth(offset as f32 / (0.65 * duration as f32));
            let band = |hz, movement, width| {
                resonance((hz + movement * opening) * formant, width * formant)
            };
            let sound = 1.15 * lower.band(air, band(480.0, 340.0, 230.0))
                + 1.6 * middle.band(air, band(1470.0, 260.0, 490.0))
                + 0.42 * upper.band(air, band(2850.0, 130.0, 780.0));
            let colour = 0.75 * sound + 0.8 * throat.band(sound, focus);

            let onset = smooth(offset as f32 / fade_in);
            let release = smooth((duration - 1 - offset) as f32 / fade_out);
            let position = span.start + offset;
            let level = if score.notation.is_some() {
                0.10 * plan.controls(position).gain
            } else {
                let time = position as f64 / f64::from(SAMPLE_RATE);
                let db = (score.gain.at(time) + gain).clamp(-110.0, 30.0);
                0.10 * 10.0_f32.powf(db / 20.0)
            };
            *sample += colour * onset * release * (1.0 + 8.0 * flow) * (1.0 + 1.3 * surge) * level;
        }
    }
}

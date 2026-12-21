//! Singing: move the audio to the planned pitch and timbre.
//!
//! The render keeps the recorded waveform and moves it one pitch period at a
//! time, with pitch-synchronous overlap-add (TD-PSOLA, Moulines and Charpentier
//! 1990). With a plan that changes nothing, the output equals the input.
//!
//! ```text
//! channels ─┬─ average ── pitch marks ──┐
//!           │                           ▼
//!           └─────────────────▶ overlap-add (pitch)
//!                                       │
//!                                   formants
//!                                       │
//!                                  level match
//!                                       │
//!                                    breath
//!                                       │
//!                           tension, level match ──▶ channels
//! ```
//!
//! 1. `marks` places one mark per pitch period on the average of the
//!    channels, at the same point of every cycle. Unvoiced stretches get marks
//!    at a fixed spacing.
//! 2. `psola` re-spaces the grains around the marks to the target pitch.
//!    Unvoiced grains pass through unchanged.
//! 3. `formant` stretches the spectral envelope by the formant scale and
//!    leaves the harmonics where they are. Voiced sound uses the envelope at
//!    its harmonics, unvoiced sound (consonants, breaths, creak the tracker
//!    missed) a smoothed spectrum, so the whole voice moves together.
//! 4. `level` scales the voiced sound back to the power of the input, since
//!    re-spacing grains and moving the envelope change it.
//! 5. `breath` mixes noise with the voice's own formants into voiced sound.
//! 6. `tension` tilts the spectrum of all the sound, and the level match runs
//!    again so that tension changes the colour and not the loudness.
//!
//! Every channel gets the same marks, grains, gains and noise, so a stereo take
//! keeps its image. Breath fades in and out, and the formant stage cross-fades
//! from its voiced to its unvoiced warp, over a few milliseconds at the edges
//! of a voiced stretch. Every control is read between frames along a straight
//! line, so neither a voiced edge nor a jump in the plan clicks.
//!
//! # Limits
//!
//! - Grains are two source periods long. One octave down, neighbouring grains
//!   only touch, and the output dips to zero halfway between two pitch marks.
//!   Further down they leave silent gaps. The pitch and the level stay right,
//!   but every cycle is peakier: an octave down, the largest step between two
//!   samples is about 1.5 to 1.65 times the input's.
//! - The spectral envelope is known only at the harmonics of the sung pitch.
//!   A shift down from a high note cannot show formants that the sung
//!   harmonics did not sample.
//! - The smoothed spectrum of an unvoiced frame resolves a resonance only to
//!   about 100 Hz. A first formant moved up lands up to 5 percent above where
//!   the stretched envelope puts it. On a vowel the tracker missed, the
//!   formants move only roughly, but the harmonics stay clean.
//! - When the pitch rises above the first formant, as for "ee" an octave up
//!   from A3, most of the voice's power is gone. The level match makes up at
//!   most 12 dB.

mod breath;
mod controls;
mod formant;
mod interpolate;
mod level;
mod marks;
mod psola;
mod spectral;
mod tension;

#[cfg(test)]
mod tests;

use crate::{Analysis, Plan};

use controls::Controls;
pub(crate) use spectral::equalize;

/// Render `channels` so that it follows `plan`. The result has the same number
/// of channels and the same length.
///
/// The pitch marks are found on the average of the channels, and every channel
/// is processed the same way. Samples that are not finite count as silence.
pub fn render(channels: &[Vec<f32>], sample_rate: u32, analysis: &Analysis, plan: &Plan) -> Vec<Vec<f32>> {
    let length = channels.iter().map(Vec::len).max().unwrap_or(0);
    if length == 0 || sample_rate == 0 {
        return channels.to_vec();
    }
    let inputs: Vec<Vec<f32>> = channels.iter().map(|c| finite_padded(c, length)).collect();
    let mono = average(&inputs);

    let controls = Controls::new(analysis, plan, length, sample_rate);
    let marks = marks::place(&mono, &controls, sample_rate);
    let grains = psola::output_grains(&marks, &controls);
    let mut output = psola::overlap_add(&inputs, &marks, &grains);

    shape(&mut output, &mono, &controls, sample_rate);

    for (out, original) in output.iter_mut().zip(channels) {
        out.truncate(original.len());
    }
    output
}

/// A synthesized voice supplies its own pitch track. Only re-space vocal
/// cycles for notes beyond the generator's register. Use the same formant,
/// breath and tension processors as a recorded vocal.
pub(crate) fn shape_synthesized(audio: &mut [f32], sample_rate: u32, native: &[f32], plan: &Plan) {
    // Allow up to three octaves either way to reach C1 and C7 from a
    // comfortable speaking register. Recorded edits use two octaves.
    let controls = Controls::from_pitch(native, plan, audio.len(), sample_rate, 8.0);
    let mut output = if native != plan.f0 {
        let marks = marks::place(audio, &controls, sample_rate);
        let mut grains = psola::output_grains(&marks, &controls);
        psola::follow_register(&mut grains, &controls);
        psola::overlap_add(&[audio.to_vec()], &marks, &grains)
    } else if controls.has_formant_shift() || controls.has_breath() || controls.has_tension() {
        vec![audio.to_vec()]
    } else {
        return;
    };
    shape(&mut output, audio, &controls, sample_rate);
    audio.copy_from_slice(&output[0]);
}

fn shape(output: &mut [Vec<f32>], reference: &[f32], controls: &Controls, sample_rate: u32) {
    let voiced = controls.voiced_weight(reference.len());
    formant::shift_formants(output, controls, &voiced, sample_rate);
    level::match_level(output, reference, &voiced, sample_rate);
    breath::add_breath(output, controls, &voiced, sample_rate);
    if controls.has_tension() {
        let before = average(output);
        tension::apply_tilt(output, controls, sample_rate);
        level::match_level(output, &before, &vec![1.0; reference.len()], sample_rate);
    }
}

/// A copy of `channel` at `length` samples, with silence after its end and in
/// place of every sample that is not finite.
fn finite_padded(channel: &[f32], length: usize) -> Vec<f32> {
    let mut copy: Vec<f32> = channel.iter().map(|&x| if x.is_finite() { x } else { 0.0 }).collect();
    copy.resize(length, 0.0);
    copy
}

/// The average of the channels, sample by sample.
fn average(channels: &[Vec<f32>]) -> Vec<f32> {
    let length = channels.first().map_or(0, Vec::len);
    let scale = 1.0 / channels.len() as f32;
    (0..length).map(|n| channels.iter().map(|c| c[n]).sum::<f32>() * scale).collect()
}

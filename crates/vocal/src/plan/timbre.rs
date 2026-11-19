//! Step 6: formant, breath and tension of every frame.

use super::{curve_value, frame_time};
use crate::VocalEdit;

/// Semitones of formant shift that a gender of `1.0` adds.
const GENDER_FORMANT_SEMITONES: f64 = 3.5;
/// Breath that a gender above zero adds, per unit of gender.
const GENDER_BREATH: f64 = 0.15;
/// Tension that a gender above zero removes, and a gender below zero adds, per
/// unit of gender.
const GENDER_TENSION: f64 = 0.3;
/// The formant shift is held to this many semitones either way.
const MAX_FORMANT_SEMITONES: f64 = 12.0;

/// The voice shaping of every frame, one entry per frame in each array.
pub struct Timbre {
    pub formant: Vec<f32>,
    pub breath: Vec<f32>,
    pub tension: Vec<f32>,
}

/// Evaluate the curves at the time of every frame. Pitch and voicing play no
/// part, so unvoiced frames get values too.
pub fn frame_timbre(frame_count: usize, edit: &VocalEdit) -> Timbre {
    let mut timbre = Timbre {
        formant: Vec::with_capacity(frame_count),
        breath: Vec::with_capacity(frame_count),
        tension: Vec::with_capacity(frame_count),
    };
    for frame in 0..frame_count {
        let seconds = frame_time(frame);
        let gender = curve_value(&edit.gender, seconds);
        let formant_semitones = (curve_value(&edit.formant, seconds) + GENDER_FORMANT_SEMITONES * gender)
            .clamp(-MAX_FORMANT_SEMITONES, MAX_FORMANT_SEMITONES);
        let breath = curve_value(&edit.breath, seconds) + GENDER_BREATH * gender.max(0.0);
        let tension = curve_value(&edit.tension, seconds) - GENDER_TENSION * gender;
        timbre.formant.push((formant_semitones / 12.0).exp2() as f32);
        timbre.breath.push(breath.clamp(0.0, 1.0) as f32);
        timbre.tension.push(tension.clamp(-1.0, 1.0) as f32);
    }
    timbre
}

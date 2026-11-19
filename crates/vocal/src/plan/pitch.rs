//! Step 5: the target fundamental of every frame.

use super::{curve_value, frame_time, is_voiced};
use crate::Curve;

/// The largest shift of a frame from its sung pitch, in semitones.
const MAX_SHIFT_SEMITONES: f64 = 24.0;

/// The result stays between these frequencies, in Hz.
const MIN_TARGET_HZ: f64 = 40.0;
const MAX_TARGET_HZ: f64 = 2000.0;

/// The pitch that sounds when a frame or a note sung at `sung` is asked to
/// sound at `wanted`, both as MIDI numbers. The move is held to 24 semitones
/// either way and the result to 40 Hz to 2000 Hz. A `wanted` that is not a
/// number leaves the pitch where it was sung.
pub fn reachable_pitch(sung: f64, wanted: f64) -> f64 {
    if !wanted.is_finite() {
        return sung;
    }
    let lowest = f64::from(crate::hz_to_midi(MIN_TARGET_HZ as f32));
    let highest = f64::from(crate::hz_to_midi(MAX_TARGET_HZ as f32));
    (sung + (wanted - sung).clamp(-MAX_SHIFT_SEMITONES, MAX_SHIFT_SEMITONES)).clamp(lowest, highest)
}

/// The target fundamental of every frame, in Hz. A frame is the sung pitch
/// moved by its offset, its movement, the transpose curve and the bend curve.
/// The total shift is held to 24 semitones either way and the result to 40 Hz
/// to 2000 Hz. An unvoiced frame stays `0.0`.
///
/// The shift multiplies the sung frequency, so a shift of zero returns the sung
/// frequency exactly.
pub fn target_f0(f0: &[f32], offsets: &[f64], movement: &[f64], transpose: &Curve, bend: &Curve) -> Vec<f32> {
    f0.iter()
        .enumerate()
        .map(|(frame, &hz)| {
            if !is_voiced(hz) {
                return 0.0;
            }
            let time = frame_time(frame);
            let by_hand = curve_value(transpose, time) + curve_value(bend, time);
            let shift = (offsets[frame] + movement[frame] + by_hand).clamp(-MAX_SHIFT_SEMITONES, MAX_SHIFT_SEMITONES);
            (f64::from(hz) * (shift / 12.0).exp2()).clamp(MIN_TARGET_HZ, MAX_TARGET_HZ) as f32
        })
        .collect()
}

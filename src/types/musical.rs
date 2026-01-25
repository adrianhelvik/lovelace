//! Musical type operations for Lovelace.
//!
//! Defines the algebra of musical types: pitch arithmetic, duration math, etc.

use super::Type;
use crate::parser::ast::BinaryOp;

/// Determine the result type of an arithmetic operation on musical types.
pub fn arithmetic_result(left: &Type, right: &Type, op: BinaryOp) -> Type {
    match (left, right, op) {
        // Pitch + Int = Pitch (transposition by semitones)
        (Type::Pitch, Type::Int, BinaryOp::Add) => Type::Pitch,
        (Type::Int, Type::Pitch, BinaryOp::Add) => Type::Pitch,
        (Type::Pitch, Type::Int, BinaryOp::Sub) => Type::Pitch,

        // Pitch - Pitch = Int (interval in semitones)
        (Type::Pitch, Type::Pitch, BinaryOp::Sub) => Type::Int,

        // Duration + Duration = Duration
        (Type::Duration, Type::Duration, BinaryOp::Add) => Type::Duration,
        (Type::Duration, Type::Duration, BinaryOp::Sub) => Type::Duration,

        // Duration * Number = Duration (scaling)
        (Type::Duration, Type::Int, BinaryOp::Mul) => Type::Duration,
        (Type::Duration, Type::Float, BinaryOp::Mul) => Type::Duration,
        (Type::Int, Type::Duration, BinaryOp::Mul) => Type::Duration,
        (Type::Float, Type::Duration, BinaryOp::Mul) => Type::Duration,

        // Duration / Number = Duration (scaling)
        (Type::Duration, Type::Int, BinaryOp::Div) => Type::Duration,
        (Type::Duration, Type::Float, BinaryOp::Div) => Type::Duration,

        // Duration / Duration = Float (ratio)
        (Type::Duration, Type::Duration, BinaryOp::Div) => Type::Float,

        // Frequency + Frequency = Frequency
        (Type::Frequency, Type::Frequency, BinaryOp::Add) => Type::Frequency,
        (Type::Frequency, Type::Frequency, BinaryOp::Sub) => Type::Frequency,

        // Frequency * Number = Frequency
        (Type::Frequency, Type::Int, BinaryOp::Mul) => Type::Frequency,
        (Type::Frequency, Type::Float, BinaryOp::Mul) => Type::Frequency,
        (Type::Int, Type::Frequency, BinaryOp::Mul) => Type::Frequency,
        (Type::Float, Type::Frequency, BinaryOp::Mul) => Type::Frequency,

        // Frequency / Number = Frequency
        (Type::Frequency, Type::Int, BinaryOp::Div) => Type::Frequency,
        (Type::Frequency, Type::Float, BinaryOp::Div) => Type::Frequency,

        // Frequency / Frequency = Float (ratio)
        (Type::Frequency, Type::Frequency, BinaryOp::Div) => Type::Float,

        // Decibel + Decibel = Decibel
        (Type::Decibel, Type::Decibel, BinaryOp::Add) => Type::Decibel,
        (Type::Decibel, Type::Decibel, BinaryOp::Sub) => Type::Decibel,

        // Ratio + Ratio = Ratio
        (Type::Ratio, Type::Ratio, BinaryOp::Add) => Type::Ratio,
        (Type::Ratio, Type::Ratio, BinaryOp::Sub) => Type::Ratio,

        // Ratio * Ratio = Ratio
        (Type::Ratio, Type::Ratio, BinaryOp::Mul) => Type::Ratio,
        (Type::Ratio, Type::Ratio, BinaryOp::Div) => Type::Ratio,

        // Time + Duration = Time
        (Type::Time, Type::Duration, BinaryOp::Add) => Type::Time,
        (Type::Duration, Type::Time, BinaryOp::Add) => Type::Time,
        (Type::Time, Type::Duration, BinaryOp::Sub) => Type::Time,

        // Time - Time = Duration
        (Type::Time, Type::Time, BinaryOp::Sub) => Type::Duration,

        // No match - return Error to signal fallback needed
        _ => Type::Error,
    }
}

/// Convert MIDI note number to frequency in Hz.
pub fn midi_to_freq(midi: u8) -> f64 {
    440.0 * 2.0_f64.powf((midi as f64 - 69.0) / 12.0)
}

/// Convert frequency to closest MIDI note number.
pub fn freq_to_midi(freq: f64) -> u8 {
    let midi = 69.0 + 12.0 * (freq / 440.0).log2();
    midi.round().max(0.0).min(127.0) as u8
}

/// Convert note name and octave to MIDI note number.
pub fn note_to_midi(note: &str, octave: u8) -> Option<u8> {
    let semitone = match note.to_uppercase().as_str() {
        "C" => 0,
        "C#" | "DB" => 1,
        "D" => 2,
        "D#" | "EB" => 3,
        "E" => 4,
        "F" => 5,
        "F#" | "GB" => 6,
        "G" => 7,
        "G#" | "AB" => 8,
        "A" => 9,
        "A#" | "BB" => 10,
        "B" => 11,
        _ => return None,
    };
    Some((octave + 1) * 12 + semitone)
}

/// Scale degrees for common modes.
pub const MAJOR_SCALE: [u8; 7] = [0, 2, 4, 5, 7, 9, 11];
pub const MINOR_SCALE: [u8; 7] = [0, 2, 3, 5, 7, 8, 10];
pub const DORIAN_SCALE: [u8; 7] = [0, 2, 3, 5, 7, 9, 10];
pub const PHRYGIAN_SCALE: [u8; 7] = [0, 1, 3, 5, 7, 8, 10];
pub const LYDIAN_SCALE: [u8; 7] = [0, 2, 4, 6, 7, 9, 11];
pub const MIXOLYDIAN_SCALE: [u8; 7] = [0, 2, 4, 5, 7, 9, 10];
pub const LOCRIAN_SCALE: [u8; 7] = [0, 1, 3, 5, 6, 8, 10];

/// Get scale intervals for a mode name.
pub fn scale_for_mode(mode: &str) -> Option<&'static [u8; 7]> {
    match mode.to_lowercase().as_str() {
        "major" | "ionian" => Some(&MAJOR_SCALE),
        "minor" | "aeolian" => Some(&MINOR_SCALE),
        "dorian" => Some(&DORIAN_SCALE),
        "phrygian" => Some(&PHRYGIAN_SCALE),
        "lydian" => Some(&LYDIAN_SCALE),
        "mixolydian" => Some(&MIXOLYDIAN_SCALE),
        "locrian" => Some(&LOCRIAN_SCALE),
        _ => None,
    }
}

/// Duration representation that can handle various time bases.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum DurationValue {
    /// Beat-relative duration (1/4 note = 1 beat at quarter note base)
    Beats(f64),
    /// Absolute duration in seconds
    Seconds(f64),
    /// Duration in milliseconds
    Milliseconds(f64),
    /// Duration in bars
    Bars(f64),
    /// Duration in samples
    Samples(u64),
}

impl DurationValue {
    /// Convert to seconds given tempo (BPM) and time signature.
    pub fn to_seconds(self, bpm: f64, time_sig: (u8, u8), sample_rate: f64) -> f64 {
        let beat_duration = 60.0 / bpm;
        let bar_duration = beat_duration * (4.0 / time_sig.1 as f64) * time_sig.0 as f64;

        match self {
            DurationValue::Beats(b) => b * beat_duration,
            DurationValue::Seconds(s) => s,
            DurationValue::Milliseconds(ms) => ms / 1000.0,
            DurationValue::Bars(bars) => bars * bar_duration,
            DurationValue::Samples(samples) => samples as f64 / sample_rate,
        }
    }

    /// Convert to samples given tempo, time signature, and sample rate.
    pub fn to_samples(self, bpm: f64, time_sig: (u8, u8), sample_rate: f64) -> u64 {
        (self.to_seconds(bpm, time_sig, sample_rate) * sample_rate) as u64
    }
}

/// Ratio value for time signatures and note durations.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RatioValue {
    pub num: i64,
    pub denom: i64,
}

impl RatioValue {
    pub fn new(num: i64, denom: i64) -> Self {
        Self { num, denom }
    }

    /// Convert to float.
    pub fn to_float(self) -> f64 {
        self.num as f64 / self.denom as f64
    }

    /// Convert to duration in beats (assuming quarter note = 1 beat).
    pub fn to_beats(self) -> f64 {
        // 1/4 = 1 beat, 1/8 = 0.5 beats, 1/2 = 2 beats
        4.0 * self.to_float()
    }

    /// Simplify the ratio.
    pub fn simplify(self) -> Self {
        let g = gcd(self.num.unsigned_abs(), self.denom.unsigned_abs());
        Self {
            num: self.num / g as i64,
            denom: self.denom / g as i64,
        }
    }
}

fn gcd(a: u64, b: u64) -> u64 {
    if b == 0 {
        a
    } else {
        gcd(b, a % b)
    }
}

impl std::ops::Add for RatioValue {
    type Output = Self;

    fn add(self, rhs: Self) -> Self {
        let num = self.num * rhs.denom + rhs.num * self.denom;
        let denom = self.denom * rhs.denom;
        Self::new(num, denom).simplify()
    }
}

impl std::ops::Sub for RatioValue {
    type Output = Self;

    fn sub(self, rhs: Self) -> Self {
        let num = self.num * rhs.denom - rhs.num * self.denom;
        let denom = self.denom * rhs.denom;
        Self::new(num, denom).simplify()
    }
}

impl std::ops::Mul for RatioValue {
    type Output = Self;

    fn mul(self, rhs: Self) -> Self {
        Self::new(self.num * rhs.num, self.denom * rhs.denom).simplify()
    }
}

impl std::ops::Div for RatioValue {
    type Output = Self;

    fn div(self, rhs: Self) -> Self {
        Self::new(self.num * rhs.denom, self.denom * rhs.num).simplify()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_midi_freq_conversion() {
        assert!((midi_to_freq(69) - 440.0).abs() < 0.001);
        assert!((midi_to_freq(60) - 261.63).abs() < 0.01);
        assert_eq!(freq_to_midi(440.0), 69);
    }

    #[test]
    fn test_note_to_midi() {
        assert_eq!(note_to_midi("C", 4), Some(60));
        assert_eq!(note_to_midi("A", 4), Some(69));
        assert_eq!(note_to_midi("C#", 4), Some(61));
    }

    #[test]
    fn test_duration_conversion() {
        let dur = DurationValue::Beats(1.0);
        let seconds = dur.to_seconds(120.0, (4, 4), 44100.0);
        assert!((seconds - 0.5).abs() < 0.001);
    }

    #[test]
    fn test_ratio_arithmetic() {
        let a = RatioValue::new(1, 4);
        let b = RatioValue::new(1, 4);
        assert_eq!(a + b, RatioValue::new(1, 2));
    }

    #[test]
    fn test_arithmetic_result() {
        assert_eq!(
            arithmetic_result(&Type::Pitch, &Type::Int, BinaryOp::Add),
            Type::Pitch
        );
        assert_eq!(
            arithmetic_result(&Type::Duration, &Type::Duration, BinaryOp::Add),
            Type::Duration
        );
    }
}

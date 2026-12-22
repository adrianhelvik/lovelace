//! Reusable instrument settings inferred from controlled vowels.
//!
//! The calibration stores physical control offsets, never samples or filter
//! coefficients. A profile describes a family of possible articulations.
//! Several shapes can produce the same recording.

use std::str::FromStr;

use super::{Larynx, PhysicalFrame, Voice};

/// Calibration for the pressure-driven voice. Each name identifies the
/// reference used during fitting. Rendering requires no voice pack.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PhysicalProfile {
    Heart,
    Bella,
    Michael,
    Nicole,
}

impl FromStr for PhysicalProfile {
    type Err = String;

    fn from_str(name: &str) -> Result<Self, String> {
        match name {
            "af_heart" => Ok(Self::Heart),
            "af_bella" => Ok(Self::Bella),
            "am_michael" => Ok(Self::Michael),
            "af_nicole" => Ok(Self::Nicole),
            _ => Err(format!(
                "unknown physical profile {name:?}, expected af_heart, af_bella, am_michael or af_nicole"
            )),
        }
    }
}

// Same order as voice_lab and scripts/calibrate_voice.py. Capital letters
// are the IPA reader's internal symbols for eɪ, aɪ, oʊ, aʊ and ɔɪ.
const VOWELS: &str = "iɪeɛæaɑɒɔoʊuʌəɜɚAIOWY";
const CONTROLS: usize = 19;
type Table = [[i16; CONTROLS]; 23];
static HEART: Table = include!("profile/af_heart.rs");
static BELLA: Table = include!("profile/af_bella.rs");
static MICHAEL: Table = include!("profile/am_michael.rs");
static NICOLE: Table = include!("profile/af_nicole.rs");

struct Settings {
    table: &'static Table,
    formant: f32,
    length_mm: f32,
    speech_midi: f32,
    intonation: f32,
    duration: f64,
}

impl PhysicalProfile {
    fn settings(self) -> Settings {
        // Speech timing and range are estimated from a separate set of
        // sentences. They never move a written pitch or a fixed boundary.
        match self {
            Self::Heart => Settings {
                table: &HEART,
                formant: 0.10,
                length_mm: 13.7,
                speech_midi: 54.1,
                intonation: 1.43,
                duration: 0.976,
            },
            Self::Bella => Settings {
                table: &BELLA,
                formant: 0.04,
                length_mm: 13.9,
                speech_midi: 54.1,
                intonation: 1.16,
                duration: 0.967,
            },
            Self::Michael => Settings {
                table: &MICHAEL,
                formant: -1.46,
                length_mm: 16.4,
                speech_midi: 44.6,
                intonation: 1.37,
                duration: 1.074,
            },
            Self::Nicole => Settings {
                table: &NICOLE,
                formant: -0.40,
                length_mm: 13.9,
                speech_midi: 50.1,
                intonation: 1.20,
                duration: 1.412,
            },
        }
    }

    /// Starting point for overriding some of the calibrated fold settings.
    pub fn larynx(self) -> Larynx {
        Larynx {
            length: self.settings().length_mm,
            ..Larynx::default()
        }
    }

    pub(super) fn duration(self) -> f64 {
        self.settings().duration
    }

    pub(super) fn intonation(self) -> f32 {
        self.settings().intonation
    }

    pub(super) fn vowel(self, symbol: char) -> Option<Posture> {
        let index = VOWELS.chars().position(|v| v == symbol)?;
        let table = self.settings().table;
        let shared = table[0].map(f32::from);
        let vowel = table[index + 2].map(f32::from);
        Some(Posture {
            center: std::array::from_fn(|i| shared[i] + vowel[i]),
            slope: table[1].map(f32::from),
        })
    }
}

impl Voice {
    pub(super) fn physical_larynx(&self) -> Larynx {
        self.larynx
            .or_else(|| self.profile.map(PhysicalProfile::larynx))
            .unwrap_or_default()
    }

    /// Frequency multiplier for the physical tract, including the profile
    /// and formant shift. Pass this to [`super::physical_tract_impulse`]
    /// when measuring the same geometry outside the running instrument.
    pub fn tract_scale(&self) -> f32 {
        let shift = self.profile.map_or(0.0, |p| p.settings().formant);
        ((self.formant + shift).clamp(-12.0, 12.0) / 12.0).exp2()
    }

    pub(super) fn speaking_pitch(&self, natural: f32) -> f32 {
        self.pitch
            .or_else(|| self.profile.map(|p| p.settings().speech_midi))
            .unwrap_or(natural)
    }
}

pub(super) struct Posture {
    center: [f32; CONTROLS],
    slope: [f32; CONTROLS],
}

impl Posture {
    /// Combine the vowel with explicit gestures. Pitch and gain are always
    /// owned by the performance. Keep extreme combinations inside the same
    /// bounds as a hand-authored physical frame.
    pub(super) fn apply(&self, frame: &mut PhysicalFrame, amount: f32, velum: f32) {
        let height = (frame.pitch_hz / 220.0).log2().clamp(-1.0, 1.0);
        let offset = |i: usize, low, high| {
            let scale = match i {
                4 => 5_000.0,
                5 | 18 => 100_000.0,
                _ => 10_000.0,
            };
            let value = (self.center[i] + height * self.slope[i]) / scale;
            amount * value.clamp(low, high)
        };
        frame.pressure_ratio =
            (frame.pressure_ratio * offset(0, -0.279, 0.31).exp()).clamp(0.3, 2.0);
        frame.adduction = (frame.adduction + offset(1, -0.21, 0.102)).clamp(-1.0, 1.0);
        frame.tension = (frame.tension + offset(2, -0.51, 0.52)).clamp(-2.0, 2.0);
        frame.weight = (frame.weight + offset(3, -0.80, 0.85)).clamp(-2.0, 2.0);
        frame.leakage_ratio = (frame.leakage_ratio * offset(4, -1.3, 3.49).exp()).min(72.0);
        frame.aspiration = (frame.aspiration + offset(5, 0.0, 0.034)).min(1.0);
        // The fit operates on log width and velum area in cm².
        for (i, area) in frame.area_ratios.iter_mut().enumerate() {
            *area = (*area * (2.0 * offset(6 + i, -0.62, 0.62)).exp()).clamp(0.08, 8.0);
        }
        frame.velum_delta_mm2 =
            (frame.velum_delta_mm2 + 100.0 * velum * offset(18, 0.0, 0.098)).min(200.0);
    }
}

//! A phonetic score for spoken and sung phrases. The same voice can perform
//! either. Time is in seconds, pitch in fractional MIDI notes, gain in dB.

use crate::Curve;

/// The clock of a synthesized sample, independent of the project sample rate.
pub const SAMPLE_RATE: u32 = 24_000;

/// A reusable voice. Expression on a syllable can override its defaults.
#[derive(Clone, Debug, PartialEq)]
pub struct Voice {
    /// "ada" and "byron" perform measured movements. "tract" and "physical"
    /// synthesize from rules. Other names select a voice from the local pack.
    pub model: String,
    /// Optional calibration of the pressure-driven instrument.
    pub profile: Option<PhysicalProfile>,
    /// Speaking register. Sung notes always have their written pitch.
    pub pitch: Option<f32>,
    /// Shift of the vocal tract resonances, in semitones.
    pub formant: f32,
    /// Custom resonances for canonical vowel sounds in the tract model.
    pub vowels: Vec<Vowel>,
    /// Resting mechanical settings of the pressure-driven instrument.
    pub larynx: Option<Larynx>,
    /// Finite breath supply. Omit to maintain the requested pressure indefinitely.
    pub lungs: Option<Lungs>,
    /// Static tract shape of the physical voice.
    pub anatomy: Option<Anatomy>,
    pub breath: Curve,
    pub tension: Curve,
    pub mode: Option<String>,
    pub metal: Option<Curve>,
    pub density: Option<Curve>,
    pub twang: Option<Curve>,
    pub roughness: f32,
    /// Strength of sustain support on sung vowels and hums, from 0 to 1.
    pub support: f32,
    /// Duration multiplier for consonants, independent of the vowel sustain.
    pub articulation: f32,
    /// Fraction of the onset to sing before the beat between two timed notes.
    pub consonant_lead: f32,
    /// Level multiplier for fricatives.
    pub sibilance: f32,
    /// Peak excursion in semitones, rate in Hz, delay and glide in seconds.
    pub vibrato: f32,
    pub vibrato_rate: f32,
    pub vibrato_delay: f64,
    pub glide: f64,
    pub drift: f32,
    /// Maximum fine pitch motion above 10 Hz on sung notes, in semitones.
    pub fluctuation: f32,
    pub overshoot: f32,
    pub preparation: f32,
}

impl Default for Voice {
    fn default() -> Self {
        Self {
            model: "tract".into(),
            profile: None,
            pitch: None,
            formant: 0.0,
            vowels: Vec::new(),
            larynx: None,
            lungs: None,
            anatomy: None,
            breath: Curve::default(),
            tension: Curve::default(),
            mode: None,
            metal: None,
            density: None,
            twang: None,
            roughness: 0.0,
            support: 0.7,
            articulation: 1.0,
            consonant_lead: 0.0,
            sibilance: 1.0,
            vibrato: 0.23,
            vibrato_rate: 5.4,
            vibrato_delay: 0.19,
            glide: 0.065,
            drift: 1.0,
            fluctuation: 0.0,
            overshoot: 1.0,
            preparation: 1.0,
        }
    }
}

impl Voice {
    fn self_contained(&self) -> bool {
        matches!(self.model.as_str(), "tract" | "physical")
    }
}

/// Operating point of the physical voice. The score can change effort,
/// breathiness and tension around it without changing the singer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Larynx {
    /// Requested driving pressure in pascals, before airway losses.
    pub pressure: f32,
    /// How closely the folds are brought together, from open to pressed.
    pub adduction: f32,
    /// Fraction of the reflected acoustic pressure felt by the folds.
    pub coupling: f32,
    /// Resting length of the vibrating folds in millimetres.
    pub length: f32,
    /// Relative amount of deeper tissue in vibration, from -1 to 1.
    pub weight: f32,
    /// Longitudinal opening, from parallel edges (0) to a triangular gap
    /// (1). At full spread each posterior edge opens by an additional
    /// 0.30 mm at the reference tissue scale.
    pub spread: f32,
    /// Strength of a brief opening of the folds during lexical /h/.
    /// Zero leaves the ordinary pressure and adduction gestures intact.
    pub h_opening: f32,
}

impl Default for Larynx {
    fn default() -> Self {
        Self {
            pressure: 950.0,
            adduction: 0.91,
            coupling: 0.13,
            length: 14.0,
            weight: 0.0,
            spread: 0.0,
            h_opening: 0.0,
        }
    }
}

impl Larynx {
    /// Jet speed scales with the square root of the pressure drop.
    fn relative_flow(self) -> f32 {
        (self.pressure / Self::default().pressure).sqrt()
    }
}

/// Optional finite breath groups for the physical voice. Airflow lowers
/// lung volume. A pause makes time to breathe in again.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lungs {
    /// Vital capacity, in litres above residual volume.
    pub capacity: f32,
    /// Fraction of capacity available at the start of a breath.
    pub fill: f32,
    /// Fraction of the loss in passive recoil the muscles try to replace.
    pub compensation: f32,
}

impl Default for Lungs {
    fn default() -> Self {
        Self {
            capacity: 5.0,
            fill: 0.6,
            compensation: 0.94,
        }
    }
}

/// Resting tract geometry and sung vowel modification of the physical voice.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Anatomy {
    /// Pharyngeal cross-sectional area multiplier around the neutral vowel.
    pub pharynx: f32,
    /// Oral cross-sectional area multiplier around the neutral vowel.
    pub mouth: f32,
    /// Lip opening area multiplier around the neutral vowel.
    pub lips: f32,
    /// Velar opening area multiplier. Zero closes the port.
    pub velum: f32,
    /// Amount of sung vowel modification.
    pub modification: f32,
}

impl Default for Anatomy {
    fn default() -> Self {
        Self {
            pharynx: 1.0,
            mouth: 1.0,
            lips: 1.0,
            velum: 1.0,
            modification: 0.85,
        }
    }
}

/// Resonances for one canonical IPA vowel in the tract model.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Vowel {
    pub symbol: char,
    /// The center frequencies of the first three formants, in Hz.
    pub formants: [f32; 3],
    /// Bandwidths in Hz. Omission keeps the model's defaults.
    pub bandwidths: Option<[f32; 3]>,
}

/// One sound in a syllable. Diphthongs, affricates and aspirated stops
/// each take one index. Diacritics and punctuation take none.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PhoneEdit {
    pub index: usize,
    pub length: Option<f64>,
    /// Duration in seconds of a diphthong's final glide, before score rate.
    pub offglide: Option<f64>,
    pub gain: f32,
    pub bend: f32,
    pub breath: Option<f32>,
    pub roughness: Option<f32>,
}

/// A total duration leaves the note changes evenly spaced inside the vowel.
/// Individual note lengths put changes on the score clock, including any
/// onset in the first note and the closing consonants in the last.
#[derive(Clone, Debug, PartialEq)]
pub enum Length {
    Total(f64),
    Notes(Vec<f64>),
}

impl Length {
    fn seconds(&self) -> f64 {
        match self {
            Self::Total(seconds) => *seconds,
            Self::Notes(notes) => notes.iter().sum(),
        }
    }
}

/// A block of IPA. For free speech it can also hold a complete sentence.
/// Curves start at the beginning of the block.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Syllable {
    pub ipa: String,
    pub length: Option<Length>,
    /// More than one pitch sings successive notes through the same vowel.
    pub pitch: Vec<f32>,
    /// How closely the voice follows those notes. Local time, 0 to 1.
    pub sung: Option<Curve>,
    pub emphasis: f32,
    pub bend: Curve,
    pub gain: Curve,
    pub breath: Option<Curve>,
    pub roughness: Option<Curve>,
    pub tension: Option<Curve>,
    pub mode: Option<String>,
    pub metal: Option<Curve>,
    pub density: Option<Curve>,
    pub twang: Option<Curve>,
    pub vibrato: Option<Curve>,
    /// Local rate in Hz. Changing the rate leaves vibrato phase continuous.
    pub vibrato_rate: Option<Curve>,
    pub glide: Option<f64>,
    pub consonant_lead: Option<f32>,
    pub phones: Vec<PhoneEdit>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Segment {
    Syllable(Box<Syllable>),
    Rest(f64),
    /// An audible inhalation with a written duration and gain offset in dB.
    Inhale {
        seconds: f64,
        gain: f32,
    },
}

impl From<Syllable> for Segment {
    fn from(syllable: Syllable) -> Self {
        Self::Syllable(Box::new(syllable))
    }
}

/// Phrase-level curves run through rests as well as syllables.
#[derive(Clone, Debug, PartialEq)]
pub struct Score {
    pub singing: bool,
    pub segments: Vec<Segment>,
    pub voice: Voice,
    pub rate: f32,
    /// From speech inflection to sustained notes without retriggering.
    pub sung: Option<Curve>,
    pub bend: Curve,
    pub gain: Curve,
    /// Movements that must follow the chosen singer's actual pronunciation.
    pub notation: Option<Notation>,
}

impl Default for Score {
    fn default() -> Self {
        Self {
            singing: false,
            segments: Vec::new(),
            voice: Voice::default(),
            rate: 1.0,
            sung: None,
            bend: Curve::default(),
            gain: Curve::default(),
            notation: None,
        }
    }
}

impl Score {
    fn location(&self, block: usize) -> String {
        match self.notation.as_ref().and_then(|n| n.rows.get(block)) {
            Some(row) if !row.source.is_empty() => format!("row at {}", row.source),
            _ => format!("segment {}", block + 1),
        }
    }

    /// Only an explicit whole-row direction can switch off a note before
    /// pronunciation. A partial gesture needs the pronunciation to exist.
    fn row_sung(&self, block: usize) -> Option<&[Option<f32>]> {
        use notation::{Control, Scope, Shape};
        self.notation.as_ref()?.movements.iter().find_map(|m| {
            if m.scope != Scope::Row(block) || m.gesture.is_some() {
                return None;
            }
            let Shape::Lanes(lanes) = &m.shape else {
                return None;
            };
            lanes
                .iter()
                .find(|lane| lane.control == Control::Sung && !lane.relative)
                .map(|lane| lane.values.as_slice())
        })
    }

    /// Only adjacent written notes may share time. The speech model sets
    /// its own pacing elsewhere, including when a melody is switched off.
    fn timed_note(&self, block: usize) -> Option<&Syllable> {
        let Segment::Syllable(s) = &self.segments[block] else {
            return None;
        };
        let default = s
            .sung
            .as_ref()
            .or(self.sung.as_ref())
            .is_none_or(|curve| curve.0.iter().any(|&(_, value)| value > 0.0));
        let enabled = self.row_sung(block).map_or(default, |values| {
            values
                .iter()
                .any(|v| v.map_or(default, |value| value > 0.0))
        });
        (s.length.is_some() && !s.pitch.is_empty() && enabled).then_some(s)
    }
}

mod inhale;
mod ipa;
mod landmarks;
pub mod measured;
mod motion;
mod movements;
mod neural;
pub mod notation;
use notation::Notation;
mod performance;
mod profile;
pub mod revoice;
mod selectors;
mod timing;
mod tract;
mod validate;

#[cfg(test)]
mod tests;

/// Ordinary English in the phonetic alphabet, ready for [`Syllable::ipa`].
pub use lovelace_voice::transcribe;
use lovelace_voice::Mood;
pub use landmarks::{Landmarks, Performance, RowTimes};
pub use motion::{
    articulation_guide, articulation_samples, physical_score_guide,
    render_guided_motion_with_options, render_motion, render_motion_with_options,
    render_motion_with_seed, ArticulationGuide, MotionRenderOptions, PhysicalFrame,
    PhysicalScoreFrame, PhysicalScoreGuide, PhysicalScorePhone, PHYSICAL_STEP,
};
pub use movements::{ResolvedControl, ResolvedMovement};
pub use neural::voice_pack_dir;
use performance::Plan;
pub use profile::PhysicalProfile;
pub use selectors::{inline_pins, phone_index};
pub use tract::{
    physical_tract_impulse, PhysicalControlError, PhysicalControls, PhysicalJet, PhysicalJetTarget,
    PhysicalProbe, PhysicalTractRadiation, PhysicalTractResponse, PhysicalTractSensitivity,
    PhysicalVoice, PhysicalWaveguideControls, PressurePreparation, PHYSICAL_TRACT_SAMPLE_RATE,
    PHYSICAL_WAVEGUIDE_SECTIONS,
};

/// Resolve the singer's pronunciation, written beats and directions without
/// synthesizing a waveform. All positions are samples at [`SAMPLE_RATE`].
pub fn inspect(score: &Score) -> Result<Performance, String> {
    Ok(plan(score)?.performance)
}

/// The sounds of a score, for a voice that can perform them.
fn read(score: &Score) -> Result<Vec<ipa::Phone<'_>>, String> {
    validate::score(score)?;
    let phones = ipa::parse(score)?;
    let directed = phones.iter().any(|phone| phone.mood != Mood::default());
    if directed && !measured::supports(&score.voice.model) {
        return Err("has a direction like [softly]. It needs model: \"ada\" or \"byron\".".into());
    }
    Ok(phones)
}

fn plan(score: &Score) -> Result<Plan, String> {
    let phones = read(score)?;
    if score.voice.self_contained() {
        Plan::new(score, &phones, None)
    } else if measured::supports(&score.voice.model) {
        measured::plan(score, &phones)
    } else {
        neural::plan(score, &phones)
    }
}

/// Synthesize one mono phrase at [`SAMPLE_RATE`]. A score is self contained
/// unless its voice explicitly names a model from the local voice pack.
pub fn render(score: &Score) -> Result<Vec<f32>, String> {
    let phones = read(score)?;
    let output = if score.voice.self_contained() {
        let plan = Plan::new(score, &phones, None)?;
        let mut audio = tract::render(&plan, &score.voice);
        inhale::render(score, &phones, &plan, &mut audio);
        audio
    } else if measured::supports(&score.voice.model) {
        measured::render(score, &phones)?
    } else {
        neural::render(score, &phones)?
    };
    finish(output)
}

fn finish(mut output: Vec<f32>) -> Result<Vec<f32>, String> {
    if !output.iter().all(|x| x.is_finite()) {
        return Err("voice synthesis produced invalid audio".into());
    }
    // Keep deliberate soft dynamics. Limit only peaks about to clip.
    for x in &mut output {
        if x.abs() > 0.85 {
            *x = x.signum() * (0.85 + 0.14 * ((x.abs() - 0.85) / 0.14).tanh());
        }
    }
    Ok(output)
}

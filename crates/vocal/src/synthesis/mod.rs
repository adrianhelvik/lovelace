//! A phonetic score for spoken and sung phrases. The same voice can perform
//! either. Time is in seconds, pitch in fractional MIDI notes, gain in dB.

use crate::Curve;

/// The clock of a synthesized sample, independent of the project sample rate.
pub const SAMPLE_RATE: u32 = 24_000;

/// A reusable voice. Expression on a syllable can override its defaults.
#[derive(Clone, Debug, PartialEq)]
pub struct Voice {
    pub model: String,
    /// Speaking register. Sung notes always have their written pitch.
    pub pitch: Option<f32>,
    /// Shift of the vocal tract resonances, in semitones.
    pub formant: f32,
    pub breath: Curve,
    pub tension: Curve,
    pub mode: Option<String>,
    pub metal: Option<Curve>,
    pub density: Option<Curve>,
    pub twang: Option<Curve>,
    pub roughness: f32,
    /// Strength of sustain support on neural sung vowels and hums, from 0 to 1.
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
            pitch: None,
            formant: 0.0,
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
mod movements;
mod neural;
pub mod notation;
use notation::Notation;
mod performance;
mod selectors;
mod timing;
mod tract;
mod validate;

#[cfg(test)]
mod tests;

pub use landmarks::{Landmarks, Performance, RowTimes};
pub use movements::{ResolvedControl, ResolvedMovement};
pub use neural::voice_pack_dir;
use performance::Plan;
pub use selectors::{inline_pins, phone_index};

/// Resolve the singer's pronunciation, written beats and directions without
/// synthesizing a waveform. All positions are samples at [`SAMPLE_RATE`].
pub fn inspect(score: &Score) -> Result<Performance, String> {
    validate::score(score)?;
    let phones = ipa::parse(score)?;
    let plan = if score.voice.model == "tract" {
        Plan::new(score, &phones, None)?
    } else {
        neural::plan(score, &phones)?
    };
    Ok(plan.performance)
}

/// Synthesize one mono phrase at [`SAMPLE_RATE`]. A score is self contained
/// unless its voice explicitly names a model from the local voice pack.
pub fn render(score: &Score) -> Result<Vec<f32>, String> {
    validate::score(score)?;
    let phones = ipa::parse(score)?;
    let mut output = if score.voice.model == "tract" {
        let plan = Plan::new(score, &phones, None)?;
        let mut audio = tract::render(&plan, &score.voice);
        inhale::render(score, &phones, &plan, &mut audio);
        audio
    } else {
        neural::render(score, &phones)?
    };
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

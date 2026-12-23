//! What a singer can do to a sound without changing the word. Each control
//! moves one part of the body, and its effect on the spectrum follows from
//! that. Tighter folds close faster. A narrow throat rings near 3 kHz.

use super::bank::{band_hz, Shape, AIR, AIR_HZ, BANDS};
use super::glottis::{Glottis, BREATHY, PRESSED};
use super::throat::Posture;

/// The shape of the folds in ordinary speech, in Rd.
const MODAL: f32 = 1.0;

/// Sung vowels against spoken ones, in dB. Medians over 20 singers from
/// VocalSet, with the rise at the top left out as room and microphone.
const SUNG: [(f32, f32); 8] = [
    (180.0, -4.0),
    (360.0, -2.0),
    (520.0, 0.0),
    (750.0, 4.0),
    (1200.0, 3.0),
    (2000.0, 1.0),
    (3000.0, 0.0),
    (4300.0, -6.0),
];
/// Turbulence in the same comparison.
const CALM: [(f32, f32); 5] = [
    (500.0, -2.0),
    (1700.0, -5.0),
    (2500.0, -7.0),
    (4800.0, -7.0),
    (9000.0, -5.0),
];

/// The live controls of the instrument. The default leaves a voice as it is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Colour {
    /// Scale of the resonances. Above one is a shorter throat.
    pub size: f32,
    /// Jaw from closed (-1) to open (1). Mostly moves the first resonance.
    pub jaw: f32,
    /// Tongue from back (-1) to front (1). Mostly moves the second.
    pub tongue: f32,
    /// Lips from spread (-1) to rounded (1). Lowers them all.
    pub lips: f32,
    /// Folds from slack (-1) to pressed (1).
    pub tension: f32,
    /// Air through the folds, from 0 to a whisper at 1.
    pub breath: f32,
    /// Hard, ringing closure, from 0 to 1.
    pub metal: f32,
    /// Weight of the folds. Light is 0, ordinary 0.5, heavy 1.
    pub density: f32,
    /// Narrowing above the folds, from 0 to 1.
    pub twang: f32,
    pub roughness: f32,
    /// Speech at 0, projected singing at 1.
    pub song: f32,
}

impl Default for Colour {
    fn default() -> Self {
        Self {
            size: 1.0,
            jaw: 0.0,
            tongue: 0.0,
            lips: 0.0,
            tension: 0.0,
            breath: 0.0,
            metal: 0.0,
            density: 0.5,
            twang: 0.0,
            roughness: 0.0,
            song: 0.0,
        }
    }
}

impl Colour {
    /// Starting points for the four modes of Complete Vocal Technique, by
    /// ear and measurement, not definitions. Move on from them freely.
    pub fn mode(name: &str) -> Option<Self> {
        let [metal, density, twang] = match name {
            "neutral" => [0.0, 0.50, 0.0],
            "curbing" => [0.42, 0.40, 0.16],
            "overdrive" => [0.92, 0.92, 0.32],
            "edge" => [0.95, 0.60, 0.92],
            _ => return None,
        };
        Some(Self {
            metal,
            density,
            twang,
            ..Self::default()
        })
    }
}

pub struct Palette {
    hz: [f32; BANDS],
    glottis: Glottis,
}

impl Default for Palette {
    fn default() -> Self {
        let mut hz = [0.0; BANDS];
        for (slot, value) in hz.iter_mut().zip(band_hz()) {
            *slot = value;
        }
        Self {
            hz,
            glottis: Glottis::new(),
        }
    }
}

fn bump(hz: f32, center: f32, octaves: f32) -> f32 {
    let x = (hz.max(1.0) / center).log2() / octaves;
    (-0.5 * x * x).exp()
}

impl Palette {
    /// `level` is in dB. `hz` is zero where the folds are apart.
    pub fn mix(&self, shape: &Shape, colour: &Colour, hz: f32, level: f32) -> Posture {
        let c = colour;
        let voiced = shape.voiced && hz > 0.0;
        let breath = c.breath.clamp(0.0, 1.0);
        let whisper = ((breath - 0.75) * 4.0).clamp(0.0, 1.0);
        let mut posture = Posture {
            hz: if voiced && whisper < 1.0 { hz } else { 0.0 },
            roughness: c.roughness,
            poise: c.song,
            ..Posture::default()
        };
        let rd = (MODAL
            * (-0.85 * c.tension - 0.55 * c.metal - 0.5 * (c.density - 0.5) - 0.12 * c.song
                + 0.9 * breath)
                .exp())
        .clamp(PRESSED, BREATHY);
        posture.rd = rd;
        let first = if voiced { self.first_resonance(shape) } else { 0.0 };
        // A high note above the first resonance would lose its power.
        // Singers open the mouth and let the resonance follow the note.
        let follow = if voiced && c.song > 0.0 {
            1.0 + c.song * (1.04 * hz / first - 1.0).max(0.0)
        } else {
            1.0
        };
        for (band, out) in posture.spectrum.iter_mut().enumerate() {
            let f = self.hz[band];
            let mut source = f / c.size.max(0.25);
            // Pull the spectrum from where this resonance used to be.
            let low = bump(f, 550.0, 0.75);
            let middle = bump(f, 1650.0, 0.55);
            let shift = 0.45 * c.jaw * low + (0.38 * c.tongue - 0.10 * c.jaw) * middle
                - c.lips * (0.16 * low + 0.24 * middle + 0.08 * bump(f, 2900.0, 0.5));
            source *= (-shift).exp2();
            if follow > 1.0 {
                let reach = (1.0 - (f / (first * follow) - 1.0).max(0.0) / 1.6).clamp(0.0, 1.0);
                source /= 1.0 + (follow - 1.0) * reach;
            }
            let mut value = read(&shape.spectrum, source);
            if voiced {
                value += self.glottis.change(MODAL, rd, f / hz);
                value -= whisper * 14.0 * bump(f, 180.0, 1.2);
            }
            if voiced {
                value += c.song * crate::interpolate(f, &SUNG);
            }
            let ring = 11.0 * c.twang + 5.0 * c.metal;
            value += ring * bump(f, 3050.0 * c.size.sqrt(), 0.32);
            value += 3.0 * c.metal * bump(f, 1300.0, 0.6) - 2.0 * c.metal * bump(f, 200.0, 0.8);
            value += 6.0 * (c.density - 0.5) * bump(f, 330.0, 1.0);
            *out = value + level;
        }
        for i in 0..AIR {
            let calm = if voiced {
                c.song * crate::interpolate(AIR_HZ[i], &CALM)
            } else {
                0.0
            };
            let own = 10.0_f32.powf((shape.air[i] + calm) / 20.0);
            let sigh = breath.powf(0.8)
                * crate::interpolate(AIR_HZ[i], &[(0.0, 0.06), (1500.0, 0.6), (3000.0, 1.0)]);
            // Firm closure leaves less room for air.
            let seal = 1.0 - 0.35 * c.tension.max(0.0) - 0.3 * c.metal;
            let total = (own * seal.max(0.2)).hypot(sigh).max(whisper).min(1.0);
            posture.air[i] = 20.0 * total.max(1e-4).log10();
        }
        posture
    }

    /// The strongest low band, refined between its neighbours.
    fn first_resonance(&self, shape: &Shape) -> f32 {
        let range = self.hz.iter().position(|&f| f > 260.0).unwrap_or(0)
            ..self.hz.iter().position(|&f| f > 1050.0).unwrap_or(BANDS);
        let (mut sum, mut norm) = (0.0, 0.0);
        let top = shape.spectrum[range.clone()]
            .iter()
            .copied()
            .fold(f32::MIN, f32::max);
        for band in range {
            let weight = 10.0_f32.powf((shape.spectrum[band] - top) / 6.0);
            sum += weight * self.hz[band];
            norm += weight;
        }
        (sum / norm).max(200.0)
    }
}

/// Level at any frequency, between the bands.
pub fn read(levels: &[f32; BANDS], hz: f32) -> f32 {
    let top = (12_000.0_f32 / 700.0).ln_1p();
    let at = (hz.max(0.0) / 700.0).ln_1p() / top * (BANDS - 1) as f32;
    let i = (at as usize).min(BANDS - 2);
    let amount = (at - i as f32).min(1.0);
    levels[i] + amount * (levels[i + 1] - levels[i])
}

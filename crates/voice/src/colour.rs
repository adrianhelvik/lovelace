//! What a singer can do to a sound without changing the word. Each control
//! moves one part of the body, and its effect on the spectrum follows from
//! that. Tighter folds close faster. A narrow throat rings near 3 kHz.

use super::bank::{band_hz, Shape, AIR, AIR_HZ, BANDS};
use super::glottis::{Glottis, BREATHY, PRESSED};
use super::life::smooth;
use super::throat::Posture;

/// The shape of the folds in ordinary speech, in Rd.
const MODAL: f32 = 1.0;

/// Turbulence in sung vowels against spoken ones, in dB. Medians over 20
/// singers from VocalSet.
const CALM: [(f32, f32); 5] = [
    (500.0, -2.0),
    (1700.0, -8.0),
    (3000.0, -11.0),
    (4800.0, -8.0),
    (9000.0, -5.0),
];

/// A harder push from the lungs doesn't turn a voice up, it opens it. The
/// folds snap shut faster, so the high harmonics grow about twice as much as
/// the whole and the first one hardly grows at all. This is the gain in dB of
/// one harmonic for each dB of the whole, fitted to 98 swells from soft to
/// loud and back by 20 singers (*messa di voce*, VocalSet).
fn opening(harmonic: f32, hz: f32) -> f32 {
    const HIGH: [(f32, f32); 5] = [
        (700.0, 1.51),
        (1500.0, 1.63),
        (2600.0, 1.95),
        (4500.0, 1.66),
        (9000.0, 1.52),
    ];
    let first = 0.61 * (-(harmonic.max(1.0) - 1.0) / 1.2).exp() + 4.37 * (-hz / 108.0).exp();
    (crate::interpolate(hz, &HIGH) - first).max(0.2)
}

/// In speech the pitch goes up as well, and the spectrum opens by this share
/// of what it does on a held note. The same 28 actors behind
/// [`Mood`](crate::Mood) spoke 12 dB louder in anger, and their harmonics
/// above 1 kHz were 5 dB louder than that.
const SPOKEN: f32 = 0.6;

/// People push harder when they read aloud than when they sing a slow song. A
/// sung note is made with this much less push than a spoken sound, in dB, and
/// is as loud. That brought held vowels closer to those of 20 singers in 8 of
/// 10 cases, and won all four songs in a blind test. With twice as much the
/// voices were muffled. With a harder push they buzzed.
const GENTLE: f32 = 4.0;

/// A person steps back from the microphone before a shout. This share of the
/// extra level goes, and the sound of the effort stays.
const STEP_BACK: f32 = 0.5;

/// The jaw opens with the push. The first resonance goes up by 3.5 Hz for each
/// dB (Liénard and Di Benedetto, 1999).
const JAW: f32 = 0.022;

/// The noise between the harmonics grows less than they do, by this much.
const CLEARER: f32 = 0.55;

/// A whisper is this much softer than the voice it replaces, in dB.
const HUSH: f32 = 8.0;

/// The live controls of the instrument. The default leaves a voice as it is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Colour {
    /// Scale of the resonances. Above one is a shorter throat.
    pub size: f32,
    /// How hard the lungs push, in dB. Zero is easy speech. Louder is also
    /// brighter and clearer, and softer is darker with more air.
    pub force: f32,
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
    /// Speech at 0, singing at 1. It steadies the folds and closes them more
    /// fully.
    pub song: f32,
}

impl Default for Colour {
    fn default() -> Self {
        Self {
            size: 1.0,
            force: 0.0,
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

/// The power of a vowel with this spectrum. Of a note only the harmonics sound,
/// and a whisper fills everything between them.
fn whole(spectrum: &[f32; BANDS], hz: f32, whisper: f32) -> f32 {
    const STEP: f32 = 50.0;
    let sum = |from: f32, step: f32| -> f32 {
        let power = |f: f32| 10.0_f32.powf(read(spectrum, f) / 10.0);
        let count = ((hz.max(5000.0) - from) / step) as usize;
        (0..=count).map(|k| power(from + k as f32 * step)).sum::<f32>() * step
    };
    let sung = if whisper < 1.0 { (1.0 - whisper) * sum(hz, hz) } else { 0.0 };
    let blown = if whisper > 0.0 { whisper * sum(100.0, STEP) } else { 0.0 };
    sung + blown
}

impl Palette {
    /// `level` is in dB. `hz` is zero where the folds are apart.
    pub fn mix(&self, shape: &Shape, colour: &Colour, hz: f32, level: f32) -> Posture {
        let c = colour;
        let voiced = shape.voiced && hz > 0.0;
        let breath = (c.breath + shape.breath).clamp(0.0, 1.0);
        // A sung line replaces the melody of speech, and its accents with it.
        let song = c.song.clamp(0.0, 1.0);
        let push = c.force + shape.force + shape.push * (1.0 - song);
        let force = push - GENTLE * song;
        let openness = SPOKEN + (1.0 - SPOKEN) * song;
        let whisper = ((breath - 0.75) * 4.0).clamp(0.0, 1.0);
        let mut posture = Posture {
            hz: if voiced && whisper < 1.0 { hz } else { 0.0 },
            roughness: c.roughness,
            poise: c.song.max(shape.poise),
            ..Posture::default()
        };
        let rd = (MODAL
            * (-0.85 * c.tension - 0.55 * c.metal - 0.5 * (c.density - 0.5) + 0.9 * breath).exp())
        .clamp(PRESSED, BREATHY);
        // A hard push also sharpens the corner in the pulse.
        posture.rd = (rd * (-0.04 * force).exp()).clamp(PRESSED, BREATHY);
        for (band, out) in posture.spectrum.iter_mut().enumerate() {
            let f = self.hz[band];
            // Pull the spectrum from where this resonance used to be.
            let low = bump(f, 550.0, 0.75);
            let middle = bump(f, 1650.0, 0.55);
            let mouth = |jaw: f32| {
                let shift = 0.45 * jaw * low + (0.38 * c.tongue - 0.10 * jaw) * middle
                    - c.lips * (0.16 * low + 0.24 * middle + 0.08 * bump(f, 2900.0, 0.5));
                read(&shape.spectrum, f / c.size.max(0.25) * (-shift).exp2())
            };
            let mut value = 0.0;
            if voiced {
                value += self.glottis.change(MODAL, rd, f / hz);
                value -= whisper * 14.0 * bump(f, 180.0, 1.2);
            }
            let ring = 11.0 * c.twang + 5.0 * c.metal;
            value += ring * bump(f, 3050.0 * c.size.sqrt(), 0.32);
            value += 3.0 * c.metal * bump(f, 1300.0, 0.6) - 2.0 * c.metal * bump(f, 200.0, 0.8);
            value += 6.0 * (c.density - 0.5) * bump(f, 330.0, 1.0);
            value += mouth(c.jaw + JAW * force);
            if voiced {
                let harmonic = f / hz;
                // The hiss of the breath doesn't follow a shout all the way up.
                let top = 1.0 - (1.0 - openness) * 1.5 * smooth((f - 4000.0) / 3000.0);
                value += force * (1.0 + openness * top * (opening(harmonic, f) - 1.0));
            }
            *out = value;
        }
        // An actor's anger keeps more of its noise than a singer's crescendo.
        let tidy = 0.3 + 0.7 * song;
        // `push` is the change of the whole, whatever the vowel, the note and the
        // colour. A round, breathy pulse has a strong first harmonic, and the jaw
        // moves the resonances on and off the others, so count what sounds.
        let rest = if voiced {
            let (own, now) = (&shape.spectrum, &posture.spectrum);
            10.0 * (whole(own, hz, 0.0) / whole(now, hz, whisper)).log10() - HUSH * whisper
        } else {
            0.0
        };
        for out in &mut posture.spectrum {
            *out += level + push + rest - STEP_BACK * shape.force.max(0.0);
        }
        for i in 0..AIR {
            let calm = if voiced {
                // Where noise carries the sound, as in a V or a voiced H,
                // a singer needs it.
                let vowel = 1.0 - smooth((shape.air[i] + 9.0) / 6.0);
                vowel * (c.song * crate::interpolate(AIR_HZ[i], &CALM) - CLEARER * tidy * push)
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
}

/// Level at any frequency, between the bands.
pub fn read(levels: &[f32; BANDS], hz: f32) -> f32 {
    let top = (12_000.0_f32 / 700.0).ln_1p();
    let at = (hz.max(0.0) / 700.0).ln_1p() / top * (BANDS - 1) as f32;
    let i = (at as usize).min(BANDS - 2);
    let amount = (at - i as f32).min(1.0);
    levels[i] + amount * (levels[i + 1] - levels[i])
}

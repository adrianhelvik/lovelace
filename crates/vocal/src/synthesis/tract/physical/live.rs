//! Continuous control of the same vocal instrument used by a phonetic score.

use std::{error::Error, fmt};

use crate::midi_to_hz;
use crate::synthesis::{
    ipa, validate, Larynx, PhysicalFrame, PhysicalProfile, Score, Voice, SAMPLE_RATE,
};

mod impulse;
mod jet;

pub use impulse::{physical_tract_impulse, PhysicalTractRadiation, PHYSICAL_TRACT_SAMPLE_RATE};
pub use jet::{PhysicalJet, PhysicalJetTarget};

use super::areas::{target, Shape, POINTS};
use super::folds::MedialSurface;
use super::waveguide::LENGTH;
use super::{mix, Airway, BreathNoise, Dimensions, Geometry, Noise, Radiation};

const UNDRIVEN_TAIL: u32 = 3 * SAMPLE_RATE / 10;
const TAIL_FADE: u32 = SAMPLE_RATE / 20;
const RESUME_FADE: u32 = SAMPLE_RATE / 250;

/// Number of directly controllable sections in the oral waveguide.
pub const PHYSICAL_WAVEGUIDE_SECTIONS: usize = LENGTH;

/// Controls with an area target at each oral waveguide section.
///
/// Supply the actual oral areas, including any narrowing around an open
/// velum. Use [PhysicalVoice::set_waveguide_target] to apply these targets.
pub type PhysicalWaveguideControls = PhysicalControls<PHYSICAL_WAVEGUIDE_SECTIONS>;

/// A set of targets for the pressure-driven vocal instrument.
///
/// Values describe the instrument directly. Call [`PhysicalVoice::vowel`] to
/// start with the configured anatomy and the canonical shape of a vowel.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PhysicalControls<const SECTIONS: usize = POINTS> {
    /// Cross-sectional areas from glottis to lips, in mm². Each accepts
    /// 0 to 2500. A closure retains 0.05 mm² of leakage to keep the
    /// acoustic junction well conditioned. The default is twelve points.
    pub oral_areas_mm2: [f32; SECTIONS],
    /// Opening into the nose, in mm², from 0 to 400.
    pub velum_area_mm2: f32,
    /// Lung driving pressure, in Pa, from 0 to 2000.
    pub pressure_pa: f32,
    /// How firmly the folds meet, from 0 (apart) to 1 (firm contact).
    pub adduction: f32,
    /// Requested fundamental from 32 to 2100 Hz. The folds can also
    /// settle into a nonoscillating state under these controls.
    pub pitch_hz: f32,
    /// Relative fold tension from -1 to 1, or -1.5 to 1.5 for direct waveguide targets.
    pub tension: f32,
    /// Relative fold weight, from thin (-1) to thick (1).
    /// Direct waveguide targets accept -1.5 to 1.5.
    pub weight: f32,
    /// Strength of the soft noise from air crossing the folds, from 0 to 1.
    pub aspiration: f32,
    /// Strength of turbulent leakage through a narrow glottis, from 0 to 1.
    pub leakage: f32,
    /// Posterior fold opening, from parallel edges (0) to full spread (1).
    pub spread: f32,
}

/// A control target was outside the instrument's operating bounds.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PhysicalControlError {
    field: &'static str,
    section: Option<usize>,
    value: f32,
    min: f32,
    max: f32,
}

impl fmt::Display for PhysicalControlError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.field)?;
        if let Some(section) = self.section {
            write!(f, "[{section}]")?;
        }
        write!(
            f,
            " must be between {} and {}, got {}",
            self.min, self.max, self.value
        )
    }
}

impl Error for PhysicalControlError {}

impl PhysicalControlError {
    pub(in crate::synthesis) fn check(
        field: &'static str,
        section: Option<usize>,
        value: f32,
        min: f32,
        max: f32,
    ) -> Result<(), Self> {
        if (min..=max).contains(&value) {
            Ok(())
        } else {
            Err(Self {
                field,
                section,
                value,
                min,
                max,
            })
        }
    }
}

pub(super) fn validate_tract(
    oral_areas_mm2: &[f32],
    velum_area_mm2: f32,
) -> Result<(), PhysicalControlError> {
    for (section, &area) in oral_areas_mm2.iter().enumerate() {
        PhysicalControlError::check("oral_areas_mm2", Some(section), area, 0.0, 2500.0)?;
    }
    PhysicalControlError::check("velum_area_mm2", None, velum_area_mm2, 0.0, 400.0)
}

pub(super) const MIN_ORAL_AREA: f32 = 0.05;

fn oral_width(area_mm2: f32) -> f32 {
    area_mm2.max(MIN_ORAL_AREA).sqrt() * 0.1
}

impl<const SECTIONS: usize> PhysicalControls<SECTIONS> {
    fn validate(&self, fold_limit: f32) -> Result<(), PhysicalControlError> {
        validate_tract(&self.oral_areas_mm2, self.velum_area_mm2)?;
        for (field, value, min, max) in [
            ("pressure_pa", self.pressure_pa, 0.0, 2000.0),
            ("adduction", self.adduction, 0.0, 1.0),
            ("pitch_hz", self.pitch_hz, 32.0, 2100.0),
            ("tension", self.tension, -fold_limit, fold_limit),
            ("weight", self.weight, -fold_limit, fold_limit),
            ("aspiration", self.aspiration, 0.0, 1.0),
            ("leakage", self.leakage, 0.0, 1.0),
            ("spread", self.spread, 0.0, 1.0),
        ] {
            PhysicalControlError::check(field, None, value, min, max)?;
        }
        Ok(())
    }
}

/// Simulated measurements at the end of the most recent audio sample.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct PhysicalProbe {
    /// Signed volume flow through the folds in m³/s. Positive flows outwards.
    pub glottal_flow_m3_s: f32,
    /// Alveolar pressure available after respiratory effort and recoil.
    pub driving_pressure_pa: f32,
    /// Instantaneous pressure below the folds, including returning waves.
    pub subglottal_pressure_pa: f32,
    /// Litres above residual volume with a finite breath supply.
    pub remaining_litres: Option<f32>,
    /// Effective area of the glottal constriction including posterior leakage.
    pub glottal_area_mm2: f32,
    /// Mean pressure in the mouth cavity above atmospheric pressure in Pa.
    pub oral_pressure_pa: f32,
    /// Filtered jet speed through the narrowest oral opening in m/s.
    pub oral_jet_m_s: f32,
    /// Lower and upper fold layer displacement from rest in metres.
    /// Positive displacement opens the glottis.
    pub fold_displacement_m: [f32; 2],
}

#[derive(Clone, Copy)]
struct Point {
    geometry: Geometry,
    pressure: f32,
    adduction: f32,
    hz: f32,
    tension: f32,
    weight: f32,
    aspiration: f32,
    leakage: f32,
    spread: f32,
}

impl From<PhysicalControls> for Point {
    fn from(controls: PhysicalControls) -> Self {
        let width = controls.oral_areas_mm2.map(oral_width);
        Self::new(
            Geometry::new(width, controls.velum_area_mm2 * 0.01),
            controls,
        )
    }
}

impl Point {
    fn new<const SECTIONS: usize>(
        geometry: Geometry,
        controls: PhysicalControls<SECTIONS>,
    ) -> Self {
        Self {
            geometry,
            pressure: controls.pressure_pa,
            adduction: controls.adduction,
            hz: controls.pitch_hz,
            tension: controls.tension,
            weight: controls.weight,
            aspiration: controls.aspiration,
            leakage: controls.leakage,
            spread: controls.spread,
        }
    }

    fn between(self, next: Self, amount: f32) -> Self {
        Self {
            geometry: Geometry {
                width: std::array::from_fn(|i| {
                    mix(self.geometry.width[i], next.geometry.width[i], amount)
                }),
                velum: mix(self.geometry.velum, next.geometry.velum, amount),
            },
            pressure: mix(self.pressure, next.pressure, amount),
            adduction: mix(self.adduction, next.adduction, amount),
            hz: mix(self.hz, next.hz, amount),
            tension: mix(self.tension, next.tension, amount),
            weight: mix(self.weight, next.weight, amount),
            aspiration: mix(self.aspiration, next.aspiration, amount),
            leakage: mix(self.leakage, next.leakage, amount),
            spread: mix(self.spread, next.spread, amount),
        }
    }
}

struct Ramp {
    start: Point,
    target: Point,
    length: u32,
    elapsed: u32,
}

struct SurfaceRamp {
    start: MedialSurface,
    target: MedialSurface,
    length: u32,
    elapsed: u32,
}

/// A causal 24 kHz voice with persistent fold, airflow and waveguide state.
///
/// Hold or ramp between control points with [`Self::set_target`] and render
/// into a caller-provided buffer. Rendering and changing targets perform no
/// heap allocations, locking, or I/O. A ramp follows the sample clock across
/// calls, so changing the buffer size gives exactly the same signal.
///
/// ```rust
/// use lovelace_vocal::synthesis::{PhysicalVoice, Voice, SAMPLE_RATE};
///
/// let mut voice = PhysicalVoice::new(&Voice {
///     model: "physical".into(),
///     ..Voice::default()
/// })?;
/// let mut vowel = voice.vowel('ɑ').unwrap();
/// vowel.pitch_hz = 220.0;
/// voice.set_target(vowel, SAMPLE_RATE / 20)?;
/// let mut sound = [0.0; 2400];
/// voice.render(&mut sound);
/// let flow = voice.probe().glottal_flow_m3_s;
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub struct PhysicalVoice {
    larynx: Larynx,
    scale: f32,
    airway: Airway,
    jet: jet::Jet,
    radiation: Radiation,
    noise: Noise,
    breath_noise: BreathNoise,
    dimensions: Dimensions,
    defaults: PhysicalControls,
    profile: Option<PhysicalProfile>,
    current: Point,
    ramp: Option<Ramp>,
    surface_ramp: Option<SurfaceRamp>,
    undriven: u32,
    tail_gain: f32,
}

impl PhysicalVoice {
    /// Begin at rest in a neutral oral shape with zero driving pressure.
    ///
    /// The voice supplies the tract length and acoustic coupling. Its resting
    /// anatomy, pitch, pressure, adduction and initial tension set the canonical
    /// vowel targets. Articulation and other performance settings belong to a
    /// score. Raw targets set exact control values and already include anatomy.
    pub fn new(voice: &Voice) -> Result<Self, String> {
        if voice.model != "physical" {
            return Err("a continuous voice requires the \"physical\" model".into());
        }
        validate::score(&Score {
            voice: voice.clone(),
            ..Score::default()
        })?;

        let larynx = voice.physical_larynx();
        let dimensions = Dimensions::new(voice.anatomy.unwrap_or_default());
        let defaults = PhysicalControls {
            oral_areas_mm2: oral_areas(&dimensions, target('ə', false).unwrap()),
            velum_area_mm2: 0.0,
            pressure_pa: larynx.pressure,
            adduction: larynx.adduction,
            pitch_hz: midi_to_hz(voice.speaking_pitch(50.0)),
            tension: voice.tension.at(0.0),
            weight: larynx.weight,
            aspiration: 0.0,
            leakage: 0.0,
            spread: larynx.spread,
        };
        let current = Point::from(PhysicalControls {
            pressure_pa: 0.0,
            ..defaults
        });
        let scale = voice.tract_scale();
        let mut airway = Airway::new(larynx, scale, voice.lungs);
        airway.shape(&current.geometry.width, current.geometry.velum, true);
        Ok(Self {
            larynx,
            scale,
            airway,
            jet: jet::Jet::new(scale),
            dimensions,
            defaults,
            profile: voice.profile,
            current,
            ramp: None,
            surface_ramp: None,
            undriven: 0,
            tail_gain: 1.0,
            radiation: Radiation::default(),
            noise: Noise::default(),
            breath_noise: BreathNoise::default(),
        })
    }

    /// Target for a canonical IPA monophthong, such as /i/, /ɑ/ or /u/.
    pub fn vowel(&self, ipa: char) -> Option<PhysicalControls> {
        self.vowel_at(ipa, self.defaults.pitch_hz)
    }

    /// Apply the optional profile at the requested pitch. Returns `None` for
    /// an unknown vowel or a pitch outside the control range of 32–2100 Hz.
    pub fn vowel_at(&self, ipa: char, pitch_hz: f32) -> Option<PhysicalControls> {
        if ipa.is_ascii_uppercase()
            || !ipa::VOWELS.contains(ipa)
            || !(32.0..=2100.0).contains(&pitch_hz)
        {
            return None;
        }
        Some(self.with_shape(ipa, target(ipa, false)?, pitch_hz))
    }

    /// Starting and ending targets for an IPA diphthong, such as "eɪ" or "oʊ".
    /// The caller controls when and how long the glide takes.
    pub fn diphthong(&self, ipa: &str) -> Option<[PhysicalControls; 2]> {
        self.diphthong_at(ipa, self.defaults.pitch_hz)
    }

    /// Apply the pitch-dependent profile to the nucleus, then release the
    /// correction into the same offglide as the scored instrument.
    pub fn diphthong_at(&self, ipa: &str, pitch_hz: f32) -> Option<[PhysicalControls; 2]> {
        let mut symbols = ipa.strip_suffix('\u{032f}').unwrap_or(ipa).chars();
        let sound = ipa::pair(symbols.next()?, symbols.next())?;
        if symbols.next().is_some()
            || !ipa::VOWELS.contains(sound)
            || !(32.0..=2100.0).contains(&pitch_hz)
        {
            return None;
        }
        Some([
            self.with_shape(sound, target(sound, false)?, pitch_hz),
            PhysicalControls {
                oral_areas_mm2: oral_areas(&self.dimensions, target(sound, true)?),
                pitch_hz,
                ..self.defaults
            },
        ])
    }

    fn with_shape(&self, sound: char, shape: Shape, pitch_hz: f32) -> PhysicalControls {
        let mut target = PhysicalControls {
            oral_areas_mm2: oral_areas(&self.dimensions, shape),
            pitch_hz,
            ..self.defaults
        };
        if let Some(posture) = self.profile.and_then(|p| p.vowel(sound)) {
            let mut frame = PhysicalFrame {
                pitch_hz,
                ..PhysicalFrame::default()
            };
            posture.apply(&mut frame, 1.0, self.dimensions.velum);
            target.pressure_pa = (target.pressure_pa * frame.pressure_ratio).min(2000.0);
            target.adduction = (target.adduction + frame.adduction).clamp(0.0, 1.0);
            target.tension = (target.tension + frame.tension).clamp(-1.0, 1.0);
            target.weight = (target.weight + frame.weight).clamp(-1.0, 1.0);
            target.aspiration = frame.aspiration;
            target.leakage = 0.00042 * frame.leakage_ratio;
            target.velum_area_mm2 = frame.velum_delta_mm2;
            for (area, ratio) in target.oral_areas_mm2.iter_mut().zip(frame.area_ratios) {
                *area = (*area * ratio).min(2500.0);
            }
        }
        target
    }

    /// Replace the target from the current control position. A ramp of
    /// `samples` reaches the target on its final sample and then holds it.
    /// Cross sections interpolate in square-root area. The underlying
    /// airway also smooths wall motion on its own time scale.
    ///
    /// Use zero samples to change the target immediately. A rejected target
    /// leaves the current position and any in-progress ramp intact.
    pub fn set_target(
        &mut self,
        controls: PhysicalControls,
        samples: u32,
    ) -> Result<(), PhysicalControlError> {
        controls.validate(1.0)?;
        self.ramp_to(Point::from(controls), samples);
        Ok(())
    }

    /// Set the oral waveguide, folds, breathing and driven jet together.
    ///
    /// The geometry and fold controls follow the same ramp as
    /// [Self::set_target]. The obstacle update takes effect immediately.
    /// Supply `None` to stop driving the jet and let its radiation decay.
    /// Out-of-range or nonfinite values leave both the jet and ramp intact.
    pub fn set_waveguide_target(
        &mut self,
        controls: PhysicalWaveguideControls,
        jet: Option<PhysicalJetTarget>,
        samples: u32,
    ) -> Result<(), PhysicalControlError> {
        controls.validate(1.5)?;
        if let Some(target) = jet {
            target.validate()?;
        }
        let geometry = Geometry {
            width: controls.oral_areas_mm2.map(oral_width),
            velum: (controls.velum_area_mm2 * 0.01).sqrt(),
        };
        self.ramp_to(Point::new(geometry, controls), samples);
        self.jet.drive(jet);
        Ok(())
    }

    /// Change two experimental dimensions of the vocal folds' medial surface.
    ///
    /// The depth scale (0.75–1.25) multiplies the model's effective vertical
    /// medial depth. The rounding scale (0.70–1.15) multiplies the aerodynamic
    /// aperture rounding at the edge. Both ranges are inclusive and 1.0 is
    /// neutral. These are model factors, not anatomical measurements.
    ///
    /// A positive duration in output samples follows a smooth curve from the
    /// current surface and holds the target after its final sample. A new
    /// command starts at the current surface, including during another ramp.
    /// Use zero samples for an immediate change. This command preserves the
    /// mechanical and acoustic state and runs independently of articulator
    /// targets. It can change actual pitch and voicing even at a fixed pitch
    /// target. An invalid command leaves the surface and ramp untouched.
    ///
    /// ```rust
    /// use lovelace_vocal::synthesis::{PhysicalVoice, Voice, SAMPLE_RATE};
    ///
    /// let mut voice = PhysicalVoice::new(&Voice {
    ///     model: "physical".into(),
    ///     ..Voice::default()
    /// })?;
    /// voice.set_target(voice.vowel('i').unwrap(), SAMPLE_RATE / 20)?;
    /// let mut sound = [0.0; 2400];
    /// voice.render(&mut sound);
    /// voice.set_medial_surface(1.10, 0.85, SAMPLE_RATE / 100)?;
    /// voice.render(&mut sound);
    /// voice.set_medial_surface(1.0, 1.0, SAMPLE_RATE / 100)?;
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn set_medial_surface(
        &mut self,
        depth_scale: f32,
        rounding_scale: f32,
        samples: u32,
    ) -> Result<(), PhysicalControlError> {
        PhysicalControlError::check("medial_depth_scale", None, depth_scale, 0.75, 1.25)?;
        PhysicalControlError::check("medial_rounding_scale", None, rounding_scale, 0.70, 1.15)?;
        let target = MedialSurface {
            depth: depth_scale,
            rounding: rounding_scale,
        };
        let start = self.airway.folds().medial_surface();
        self.surface_ramp = if samples == 0 || start == target {
            self.airway.folds_mut().set_medial_surface(target);
            None
        } else {
            Some(SurfaceRamp {
                start,
                target,
                length: samples,
                elapsed: 0,
            })
        };
        Ok(())
    }

    fn ramp_to(&mut self, target: Point, samples: u32) {
        self.ramp = if samples == 0 {
            self.current = target;
            None
        } else {
            Some(Ramp {
                start: self.current,
                target,
                length: samples,
                elapsed: 0,
            })
        };
    }

    /// Advance through a silent pause in output samples. The caller supplies
    /// the silence. A pause cancels both ramps, stops the pressure and clears
    /// ringing while retaining the current articulator positions. With a
    /// finite air supply the singer inhales for the duration of the pause.
    /// Set the next target to resume. A pause of zero samples does nothing.
    pub fn rest(&mut self, samples: u32) {
        if samples == 0 {
            return;
        }
        self.ramp = None;
        self.surface_ramp = None;
        self.current.pressure = 0.0;
        self.undriven = UNDRIVEN_TAIL;
        self.tail_gain = 1.0;
        self.breath_noise = BreathNoise::default();
        self.radiation = Radiation::default();
        self.jet = jet::Jet::new(self.scale);
        let mut airway = Airway::new(self.larynx, self.scale, None);
        airway.breathe(&self.airway, samples as f32 / SAMPLE_RATE as f32);
        airway
            .folds_mut()
            .set_medial_surface(self.airway.folds().medial_surface());
        let geometry = &self.current.geometry;
        airway.shape(&geometry.width, geometry.velum, true);
        self.airway = airway;
    }

    /// Choose an oral obstacle while leaving pressure and geometry under
    /// the caller's control. Clearing the obstacle lets existing radiation
    /// decay without creating new turbulence. A new voice starts with no jet.
    pub fn set_oral_jet(&mut self, jet: Option<PhysicalJet>) {
        self.jet.select(jet);
    }

    /// Write mono samples at 24 kHz. Output is scaled radiation from both
    /// paths through the tract, before score dynamics or limiting.
    pub fn render(&mut self, output: &mut [f32]) {
        for sample in output {
            let [folds, jet] = self.render_sample();
            *sample = if jet == 0.0 { folds } else { folds + jet };
        }
    }

    /// Render the same instrument as [Self::render], with radiation driven
    /// by the folds and by the oral jet in two separate channels, respectively.
    /// Both channels share the same pressure, flow and articulator state.
    pub fn render_sources(&mut self, output: &mut [[f32; 2]]) {
        for sample in output {
            *sample = self.render_sample();
        }
    }

    fn render_sample(&mut self) -> [f32; 2] {
        self.advance_target();
        self.advance_surface();
        let point = self.current;
        if point.pressure == 0.0 {
            if self.undriven == UNDRIVEN_TAIL {
                return [0.0; 2];
            }
            self.undriven += 1;
            let remaining = UNDRIVEN_TAIL - self.undriven;
            if remaining < TAIL_FADE {
                self.tail_gain = self.tail_gain.min(remaining as f32 / TAIL_FADE as f32);
            }
            if remaining == 0 {
                self.quiesce();
                return [0.0; 2];
            }
        } else {
            if self.undriven == UNDRIVEN_TAIL {
                // Roll the anatomy forward even if the ramp ran silently.
                self.airway
                    .shape(&point.geometry.width, point.geometry.velum, true);
            }
            self.undriven = 0;
            if self.tail_gain < 1.0 {
                self.tail_gain = (self.tail_gain + 1.0 / RESUME_FADE as f32).min(1.0);
            }
        }
        self.airway.spread = point.spread;
        self.airway
            .shape(&point.geometry.width, point.geometry.velum, false);
        let speed = (point.pressure / Larynx::default().pressure).sqrt();
        let aspiration = point.aspiration * speed;
        let leakage = point.leakage * speed;
        let active = self.jet.active();
        if active {
            self.jet.shape(&self.airway);
        }
        let mut pressures = [0.0; 2];
        for sample in &mut pressures {
            let white = self.noise.sample();
            let noise = self.breath_noise.filter(white, leakage, aspiration);
            *sample = self.airway.step(
                point.hz,
                point.pressure,
                point.adduction,
                point.tension,
                point.weight,
                noise,
            );
            if active {
                self.jet.step(&self.airway);
            }
        }
        self.radiation.push_pair(pressures);
        let jet = if active { self.jet.sample() } else { 0.0 };
        [
            self.radiation.sample() * self.tail_gain,
            jet * self.tail_gain,
        ]
    }

    fn quiesce(&mut self) {
        // A zero-pressure target is not an inhalation. Preserve the exact
        // chest state and keep advancing the control clock while silent.
        let mut airway = Airway::new(self.larynx, self.scale, None);
        airway.preserve_air(&self.airway);
        airway
            .folds_mut()
            .set_medial_surface(self.airway.folds().medial_surface());
        let geometry = &self.current.geometry;
        airway.shape(&geometry.width, geometry.velum, true);
        self.airway = airway;
        self.radiation = Radiation::default();
        self.breath_noise = BreathNoise::default();
        self.jet.quiesce(self.scale);
    }

    /// Read measurements without advancing the simulation.
    pub fn probe(&self) -> PhysicalProbe {
        let folds = self.airway.folds();
        let mouth = self.airway.mouth_pressure();
        PhysicalProbe {
            glottal_flow_m3_s: folds.flow(),
            driving_pressure_pa: self.airway.driving(),
            subglottal_pressure_pa: self.airway.subglottal(),
            remaining_litres: self.airway.reserve(),
            glottal_area_mm2: folds.area_mm2(),
            oral_pressure_pa: mouth.pressure(),
            oral_jet_m_s: mouth.speed(),
            fold_displacement_m: folds.displacement(),
        }
    }

    fn advance_surface(&mut self) {
        let Some(ramp) = &mut self.surface_ramp else {
            return;
        };
        ramp.elapsed += 1;
        let surface = if ramp.elapsed == ramp.length {
            let target = ramp.target;
            self.surface_ramp = None;
            target
        } else {
            let t = ramp.elapsed as f32 / ramp.length as f32;
            let progress = (t * t * (3.0 - 2.0 * t)).min(1.0);
            MedialSurface {
                depth: mix(ramp.start.depth, ramp.target.depth, progress),
                rounding: mix(ramp.start.rounding, ramp.target.rounding, progress),
            }
        };
        self.airway.folds_mut().set_medial_surface(surface);
    }

    fn advance_target(&mut self) {
        let Some(ramp) = &mut self.ramp else { return };
        ramp.elapsed += 1;
        if ramp.elapsed == ramp.length {
            self.current = ramp.target;
            self.ramp = None;
        } else {
            let progress = ramp.elapsed as f32 / ramp.length as f32;
            self.current = ramp.start.between(ramp.target, progress);
        }
    }
}

fn oral_areas(dimensions: &Dimensions, shape: Shape) -> [f32; POINTS] {
    dimensions
        .oral_widths(shape)
        .map(|width| 100.0 * width * width)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::synthesis::Lungs;

    fn instrument() -> PhysicalVoice {
        PhysicalVoice::new(&Voice {
            model: "physical".into(),
            ..Voice::default()
        })
        .unwrap()
    }

    fn driven_controls() -> (PhysicalWaveguideControls, PhysicalJetTarget) {
        let mut areas = [115.0; PHYSICAL_WAVEGUIDE_SECTIONS];
        areas[19] = 2.89;
        let controls = PhysicalWaveguideControls {
            oral_areas_mm2: areas,
            velum_area_mm2: 0.0,
            pressure_pa: 1100.0,
            adduction: 0.16,
            pitch_hz: 160.0,
            tension: 0.0,
            weight: 0.0,
            aspiration: 0.0,
            leakage: 0.0,
            spread: 0.0,
        };
        let jet = PhysicalJetTarget {
            position: 20.2,
            constriction_section: 19,
            strength: 0.32,
            eddy: 0.27,
            edge: 0.86,
            release: false,
        };
        (controls, jet)
    }

    #[test]
    fn medial_surface_uses_the_sample_clock_and_eases_both_ends() {
        let mut voice = instrument();
        voice.set_medial_surface(1.25, 0.70, 120).unwrap();
        let mut sample = [0.0];
        let mut previous = voice.airway.folds().medial_surface();
        assert_eq!(previous.depth, 1.0);
        assert_eq!(previous.rounding, 1.0);
        for elapsed in 1..=120 {
            voice.render(&mut sample);
            let current = voice.airway.folds().medial_surface();
            assert!((previous.depth..=1.25).contains(&current.depth));
            assert!((0.70..=previous.rounding).contains(&current.rounding));
            if elapsed == 1 || elapsed == 120 {
                assert!(current.depth - previous.depth < 0.0001);
                assert!(previous.rounding - current.rounding < 0.0001);
            }
            if elapsed == 60 {
                assert_eq!(current.depth, 1.125);
                assert_eq!(current.rounding, 0.85);
            }
            previous = current;
        }
        assert_eq!(previous.depth, 1.25);
        assert_eq!(previous.rounding, 0.70);
        assert!(voice.surface_ramp.is_none());
        assert_eq!(sample, [0.0]);
        let probe = voice.probe();
        assert_eq!(probe.fold_displacement_m, [0.0; 2]);
        assert_eq!(probe.glottal_flow_m3_s, 0.0);
    }

    #[test]
    fn medial_surface_rejections_preserve_active_motion_and_chunking() {
        let prepare = || {
            let mut voice = instrument();
            let mut target = voice.vowel_at('i', 261.28).unwrap();
            target.pressure_pa = 800.0;
            target.adduction = 0.86;
            voice.set_target(target, 960).unwrap();
            voice.render(&mut [0.0; 1920]);
            voice.set_medial_surface(1.25, 0.70, 311).unwrap();
            voice.render(&mut [0.0; 73]);
            voice
        };
        let mut whole = prepare();
        let mut split = prepare();
        let surface = split.airway.folds().medial_surface();
        let before = split.probe();
        for (depth, rounding, field) in [
            (0.749, 1.0, "medial_depth_scale"),
            (1.251, 1.0, "medial_depth_scale"),
            (f32::NAN, 1.0, "medial_depth_scale"),
            (f32::INFINITY, 1.0, "medial_depth_scale"),
            (0.75, 0.699, "medial_rounding_scale"),
            (0.75, 1.151, "medial_rounding_scale"),
            (0.75, f32::NAN, "medial_rounding_scale"),
            (0.75, f32::NEG_INFINITY, "medial_rounding_scale"),
        ] {
            let err = split.set_medial_surface(depth, rounding, 0).unwrap_err();
            assert_eq!(err.field, field);
        }
        assert!(split.airway.folds().medial_surface() == surface);
        assert_eq!(split.probe(), before);
        let mut unbroken = [[0.0; 2]; 2048];
        let mut chunks = [[0.0; 2]; 2048];
        whole.render_sources(&mut unbroken[..177]);
        for block in chunks[..177].chunks_mut(19) {
            split.render_sources(block);
        }
        // Interrupt the ramp before its end. Retargeting does not advance the
        // surface, reset the folds, or advance either oscillator.
        let surface = split.airway.folds().medial_surface();
        let before = split.probe();
        for voice in [&mut whole, &mut split] {
            voice.set_medial_surface(0.75, 1.15, 120).unwrap();
        }
        assert!(split.airway.folds().medial_surface() == surface);
        assert_eq!(split.probe(), before);
        whole.render_sources(&mut unbroken[177..]);
        for block in chunks[177..].chunks_mut(79) {
            split.render_sources(block);
        }
        assert_eq!(unbroken, chunks);
        assert_eq!(whole.probe(), split.probe());
        assert!(unbroken.iter().flatten().all(|sample| sample.is_finite()));
        assert!(unbroken.iter().any(|sample| sample[0].abs() > 1e-5));
    }

    #[test]
    fn medial_surface_persists_through_a_pause_and_advances_in_silence() {
        let mut voice = instrument();
        let target = voice.vowel('ɑ').unwrap();
        voice.set_target(target, 120).unwrap();
        voice.render(&mut [0.0; 1200]);
        voice.set_medial_surface(1.20, 0.80, 120).unwrap();
        voice.render(&mut [0.0; 60]);
        let halfway = voice.airway.folds().medial_surface();
        voice.rest(0);
        assert!(voice.surface_ramp.is_some());
        voice.rest(120);
        assert!(voice.airway.folds().medial_surface() == halfway);
        assert!(voice.surface_ramp.is_none());
        let mut output = [1.0; 120];
        voice.render(&mut output);
        assert_eq!(output, [0.0; 120]);

        voice.set_target(target, 0).unwrap();
        voice.render(&mut [0.0; 1200]);
        voice
            .set_target(
                PhysicalControls {
                    pressure_pa: 0.0,
                    ..target
                },
                0,
            )
            .unwrap();
        voice
            .set_medial_surface(0.75, 1.15, UNDRIVEN_TAIL + 120)
            .unwrap();
        let mut tail = [0.0; UNDRIVEN_TAIL as usize];
        voice.render(&mut tail);
        let at_quiescence = voice.airway.folds().medial_surface();
        assert!((0.75..halfway.depth).contains(&at_quiescence.depth));
        assert!((halfway.rounding..1.15).contains(&at_quiescence.rounding));
        voice.render(&mut output);
        assert_eq!(output, [0.0; 120]);
        assert_eq!(voice.airway.folds().medial_surface().depth, 0.75);
        assert_eq!(voice.airway.folds().medial_surface().rounding, 1.15);
    }

    #[test]
    fn medial_surface_extremes_keep_audio_and_flow_finite() {
        let mut voice = instrument();
        let (mut controls, jet) = driven_controls();
        controls.pressure_pa = 2000.0;
        controls.adduction = 1.0;
        controls.spread = 1.0;
        controls.velum_area_mm2 = 400.0;
        controls.oral_areas_mm2 = std::array::from_fn(|i| if i % 2 == 0 { 0.0 } else { 2500.0 });
        for pitch in [32.0, 261.28, 2100.0] {
            controls.pitch_hz = pitch;
            voice
                .set_waveguide_target(controls, Some(jet), 120)
                .unwrap();
            for (depth, rounding) in [(0.75, 1.15), (1.25, 0.70), (1.25, 1.15), (0.75, 0.70)] {
                voice.set_medial_surface(depth, rounding, 120).unwrap();
                let mut samples = [[0.0; 2]; 480];
                voice.render_sources(&mut samples);
                let p = voice.probe();
                assert!(samples.iter().flatten().all(|sample| sample.is_finite()));
                assert!(p.glottal_flow_m3_s.is_finite());
                assert!(p.glottal_area_mm2.is_finite());
                assert!(p.fold_displacement_m.iter().all(|x| x.is_finite()));
            }
        }
    }

    #[test]
    fn waveguide_rejects_a_bad_jet_or_area_without_changing_the_active_ramp() {
        let (target, jet) = driven_controls();
        let prepare = || {
            let mut voice = instrument();
            voice.set_waveguide_target(target, Some(jet), 311).unwrap();
            voice.render(&mut [0.0; 73]);
            voice
        };
        let mut control = prepare();
        let mut voice = prepare();
        let mut invalid = target;
        invalid.oral_areas_mm2[21] = f32::INFINITY;
        assert!(voice.set_waveguide_target(invalid, None, 0).is_err());
        let bad_jet = PhysicalJetTarget {
            constriction_section: usize::MAX,
            ..jet
        };
        let valid = PhysicalWaveguideControls {
            pitch_hz: 900.0,
            ..target
        };
        assert!(voice.set_waveguide_target(valid, Some(bad_jet), 0).is_err());
        let mut whole = [[0.0; 2]; 3600];
        let mut fragmented = [[0.0; 2]; 3600];
        control.render_sources(&mut whole);
        for chunk in fragmented.chunks_mut(79) {
            voice.render_sources(chunk);
        }
        assert_eq!(whole, fragmented);
        assert!(whole.iter().any(|sample| sample[1].abs() > 1e-5));
        assert_eq!(voice.current.geometry.width[21], 115.0_f32.sqrt() * 0.1);
    }

    #[test]
    fn clearing_a_driven_jet_through_either_setter_stops_turbulence() {
        for preset in [false, true] {
            let (target, jet) = driven_controls();
            let mut voice = instrument();
            voice.set_waveguide_target(target, Some(jet), 0).unwrap();
            let mut output = [[0.0; 2]; 2400];
            voice.render_sources(&mut output);
            assert!(output.iter().any(|sample| sample[1].abs() > 1e-5));
            if preset {
                voice.set_oral_jet(None);
            } else {
                voice.set_waveguide_target(target, None, 0).unwrap();
            }
            voice.render_sources(&mut output);
            assert!(output[1200..].iter().all(|sample| sample[1] == 0.0));
            assert!(output.iter().flatten().all(|sample| sample.is_finite()));
            voice.rest(120);
            voice.render_sources(&mut output);
            assert!(output.iter().all(|sample| *sample == [0.0; 2]));
        }
    }

    #[test]
    fn extreme_waveguide_targets_are_finite() {
        let mut voice = instrument();
        let (_, mut jet) = driven_controls();
        jet.position = (PHYSICAL_WAVEGUIDE_SECTIONS - 1) as f32;
        jet.strength = 2.5;
        jet.eddy = 0.8;
        jet.edge = 1.0;
        jet.release = true;
        let mut output = [[0.0; 2]; 3000];
        for sign in [1.0, -1.0] {
            let controls = PhysicalWaveguideControls {
                oral_areas_mm2: std::array::from_fn(|i| if i % 2 == 0 { 0.0 } else { 2500.0 }),
                velum_area_mm2: 400.0,
                pressure_pa: 2000.0,
                adduction: 1.0,
                pitch_hz: if sign > 0.0 { 32.0 } else { 2100.0 },
                tension: 1.5 * sign,
                weight: 1.5 * sign,
                aspiration: 1.0,
                leakage: 1.0,
                spread: 1.0,
            };
            voice
                .set_waveguide_target(controls, Some(jet), 120)
                .unwrap();
            voice.render_sources(&mut output);
            assert!(output.iter().flatten().all(|sample| sample.is_finite()));
        }
    }

    #[test]
    fn no_air_from_rest_means_silence() {
        let aperture = |spread| {
            let mut voice = instrument();
            let mut vowel = voice.vowel('ɑ').unwrap();
            vowel.pressure_pa = 0.0;
            vowel.aspiration = 1.0;
            vowel.spread = spread;
            voice.set_target(vowel, 100).unwrap();
            let mut output = [1.0; 1200];
            voice.render(&mut output[..50]);
            let halfway = voice.probe().glottal_area_mm2;
            voice.render(&mut output[50..]);
            assert!(output.iter().all(|&sample| sample == 0.0));
            let probe = voice.probe();
            assert_eq!(probe.glottal_flow_m3_s, 0.0);
            assert_eq!(probe.oral_pressure_pa, 0.0);
            assert_eq!(probe.fold_displacement_m, [0.0; 2]);
            (halfway, probe.glottal_area_mm2)
        };
        let (_, parallel) = aperture(0.0);
        let (halfway, open) = aperture(1.0);
        assert!(parallel < halfway && halfway < open);
    }

    #[test]
    fn a_pause_replenishes_spent_air_and_stops_the_current_gesture() {
        let mut voice = PhysicalVoice::new(&Voice {
            model: "physical".into(),
            lungs: Some(Lungs::default()),
            ..Voice::default()
        })
        .unwrap();
        let air = |v: &PhysicalVoice| v.probe().remaining_litres.unwrap();
        let full = air(&voice);
        let target = voice.vowel('i').unwrap();
        voice.set_target(target, 240).unwrap();
        voice.render(&mut [0.0; 14_400]);
        voice.set_target(voice.vowel('ɑ').unwrap(), 720).unwrap();
        voice.render(&mut [0.0; 320]);
        let spent = air(&voice);
        let widths = voice.current.geometry.width;
        voice.rest(0);
        assert_eq!(air(&voice), spent);
        assert!(voice.ramp.is_some());

        voice.rest(SAMPLE_RATE / 200);
        assert!(spent < air(&voice) && air(&voice) < full);
        assert!(voice.ramp.is_none());
        assert_eq!(voice.current.geometry.width, widths);
        let mut samples = [1.0; 2400];
        voice.render(&mut samples);
        assert!(samples.iter().all(|&sample| sample == 0.0));

        voice.rest(SAMPLE_RATE);
        assert_eq!(air(&voice), full);
        voice.set_target(target, 240).unwrap();
        voice.render(&mut samples);
        assert!(samples.iter().any(|sample| sample.abs() > 0.001));
    }

    #[test]
    fn sustained_zero_pressure_clears_both_paths_without_taking_a_breath() {
        let run = |block_size: usize| {
            let mut voice = PhysicalVoice::new(&Voice {
                model: "physical".into(),
                lungs: Some(Lungs::default()),
                ..Voice::default()
            })
            .unwrap();
            let air = |voice: &PhysicalVoice| voice.probe().remaining_litres.unwrap();
            let full = air(&voice);
            let mut entrance = voice.vowel('ɑ').unwrap();
            entrance.pressure_pa = 1100.0;
            entrance.adduction = 0.16;
            entrance.aspiration = 0.4;
            entrance.oral_areas_mm2[10] = 2.89;
            voice.set_oral_jet(Some(PhysicalJet::Alveolar));
            voice.set_target(entrance, 120).unwrap();

            let render = |voice: &mut PhysicalVoice, output: &mut [[f32; 2]]| {
                for block in output.chunks_mut(block_size) {
                    voice.render_sources(block);
                }
            };
            let mut start = vec![[0.0; 2]; 4800];
            render(&mut voice, &mut start);
            let audible = |samples: &[[f32; 2]], channel| {
                samples
                    .iter()
                    .any(|sample| f32::abs(sample[channel]) > 0.0001)
            };
            assert!(audible(&start, 0) && audible(&start, 1));
            assert!(air(&voice) < full);

            entrance.pressure_pa = 0.0;
            voice.set_target(entrance, 0).unwrap();
            let mut exit = voice.vowel('u').unwrap();
            exit.pressure_pa = 0.0;
            exit.adduction = 0.19;
            exit.aspiration = 0.4;
            exit.spread = 0.9;
            exit.velum_area_mm2 = 26.0;
            exit.oral_areas_mm2[10] = 2.89;
            voice.set_target(exit, UNDRIVEN_TAIL + 480).unwrap();
            let mut tail = vec![[0.0; 2]; UNDRIVEN_TAIL as usize - 1];
            render(&mut voice, &mut tail);
            let before_reset = air(&voice);
            let mut silent = [[1.0; 2]; 1500];
            render(&mut voice, &mut silent);
            assert!(silent.iter().all(|&sample| sample == [0.0; 2]));
            assert_eq!(air(&voice).to_bits(), before_reset.to_bits());
            assert!(before_reset < full);
            assert_eq!(voice.probe().oral_jet_m_s, 0.0);
            assert_eq!(voice.probe().fold_displacement_m, [0.0; 2]);
            assert!(voice.ramp.is_none());
            let target = Point::from(exit);
            assert_eq!(voice.current.geometry.width, target.geometry.width);
            assert_eq!(voice.current.geometry.velum, target.geometry.velum);
            assert_eq!(voice.current.spread, exit.spread);

            // Restore pressure alone. The previously chosen oral obstacle
            // and the completed articulation both carry into the restart.
            exit.pressure_pa = 1100.0;
            voice.set_target(exit, 120).unwrap();
            let mut restart = vec![[0.0; 2]; 4800];
            render(&mut voice, &mut restart);
            assert!(audible(&restart, 0) && audible(&restart, 1));
            [start, tail, restart].concat()
        };

        assert_eq!(run(19_200), run(73));
    }

    #[test]
    fn closure_and_vibration_are_visible_in_the_probes() {
        let mut voice = instrument();
        let mut vowel = voice.vowel('ɑ').unwrap();
        vowel.pitch_hz = 196.0;
        voice.set_target(vowel, 400).unwrap();
        voice.render(&mut [0.0; 2400]);

        let mut min = f32::INFINITY;
        let mut max: f32 = 0.0;
        let mut observed = 0;
        let mut previous = 0.0;
        for _ in 0..4800 {
            voice.render(&mut [0.0]);
            let probe = voice.probe();
            let area = probe.glottal_area_mm2;
            min = min.min(area);
            max = max.max(area);
            assert!(probe.fold_displacement_m.iter().all(|x| x.is_finite()));
            if previous < 0.0001 && probe.glottal_flow_m3_s >= 0.0001 {
                observed += 1;
            }
            previous = probe.glottal_flow_m3_s;
        }
        assert!(max > 1.0 && min < max * 0.1, "area {min} to {max} mm²");
        assert!((38..=41).contains(&observed), "{observed} cycles");
    }

    #[test]
    fn the_velum_vents_a_lip_closure() {
        let closure = |velum| {
            let mut voice = instrument();
            let mut vowel = voice.vowel('ɑ').unwrap();
            vowel.oral_areas_mm2[POINTS - 1] = 0.0;
            vowel.velum_area_mm2 = velum;
            voice.set_target(vowel, 480).unwrap();
            voice.render(&mut [0.0; 4800]);
            voice
        };
        let mut stop = closure(0.0);
        let oral = stop.probe().oral_pressure_pa;
        let nasal = closure(50.0).probe().oral_pressure_pa;
        assert!(oral > 100.0 && nasal < 0.1 * oral, "{oral} and {nasal} Pa");

        stop.set_target(stop.vowel('ɑ').unwrap(), 24).unwrap();
        stop.render(&mut [0.0; 900]);
        let released = stop.probe().oral_pressure_pa;
        assert!(released < 0.1 * oral, "{released} Pa");
    }

    #[test]
    fn a_diphthong_ramp_is_identical_across_buffer_boundaries() {
        let render = |chunk_size| {
            let mut voice = instrument();
            let [open, mut closed] = voice.diphthong("eɪ").unwrap();
            assert_eq!(voice.diphthong("eɪ\u{032f}"), Some([open, closed]));
            assert!(voice.diphthong("tʃ").is_none());
            assert_ne!(open.oral_areas_mm2, closed.oral_areas_mm2);
            closed.spread = 1.0;
            voice.set_target(open, 480).unwrap();
            voice.render(&mut [0.0; 2400]);
            voice.set_target(closed, 717).unwrap();
            let mut output = [0.0; 2000];
            voice.render(&mut []);
            for chunk in output.chunks_mut(chunk_size) {
                voice.render(chunk);
            }
            assert!(voice.ramp.is_none());
            (output, voice.probe())
        };
        let (whole, last) = render(2000);
        assert_eq!(render(113), (whole, last));
        assert_eq!(render(1), (whole, last));
        assert!(whole.iter().any(|sample| sample.abs() > 0.001));
    }

    #[test]
    fn an_invalid_target_leaves_the_ramp_intact() {
        let mut voice = instrument();
        let target = voice.vowel('i').unwrap();
        voice.set_target(target, 12).unwrap();
        voice.render(&mut [0.0; 11]);
        let mut invalid = target;
        invalid.oral_areas_mm2[5] = f32::NAN;
        assert_eq!(voice.set_target(invalid, 0).unwrap_err().section, Some(5));
        for spread in [-0.1, 1.1, f32::NAN] {
            let invalid = PhysicalControls { spread, ..target };
            assert_eq!(voice.set_target(invalid, 0).unwrap_err().field, "spread");
        }
        assert_eq!(voice.ramp.as_ref().unwrap().elapsed, 11);
        voice.render(&mut [0.0]);
        assert!(voice.ramp.is_none());
        assert_eq!(
            voice.current.geometry.width,
            Point::from(target).geometry.width
        );
        assert_eq!(voice.current.pressure, target.pressure_pa);
    }

    #[test]
    fn permitted_extremes_produce_finite_output() {
        let mut voice = instrument();
        let mut controls = voice.vowel('ɑ').unwrap();
        controls.pressure_pa = 2000.0;
        controls.aspiration = 1.0;
        for (pitch, area, adduction, velum, spread) in [
            (32.0, 0.0, 1.0, 0.0, 1.0),
            (2100.0, 2500.0, 0.0, 400.0, 0.0),
            (32.0, 0.0, 0.0, 0.0, 1.0),
            (2100.0, 2500.0, 1.0, 400.0, 0.0),
        ] {
            controls.pitch_hz = pitch;
            controls.oral_areas_mm2 = [area; POINTS];
            controls.adduction = adduction;
            controls.velum_area_mm2 = velum;
            controls.spread = spread;
            voice.set_target(controls, 120).unwrap();
            let mut output = [0.0; 2400];
            voice.render(&mut output);
            assert!(output.iter().all(|sample| sample.is_finite()));
            let probe = voice.probe();
            assert!(probe.glottal_flow_m3_s.is_finite());
            assert!(probe.glottal_area_mm2.is_finite());
            assert!(probe.fold_displacement_m.iter().all(|d| d.is_finite()));
        }
    }

    #[test]
    #[ignore = "reports throughput when run with --release and --nocapture"]
    fn measures_streaming_throughput() {
        let mut voice = instrument();
        let [start, end] = voice.diphthong("aɪ").unwrap();
        voice.set_target(start, 0).unwrap();
        let time = std::time::Instant::now();
        for (index, target) in [start, end].into_iter().cycle().take(100).enumerate() {
            let mut output = [0.0; 2400];
            voice.set_target(target, 2400).unwrap();
            voice.render(&mut output);
            std::hint::black_box((index, output));
        }
        let duration = 240_000.0 / SAMPLE_RATE as f64;
        eprintln!("{:.2}× real time", duration / time.elapsed().as_secs_f64());
    }
}

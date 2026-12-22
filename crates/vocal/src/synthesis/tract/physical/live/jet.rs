//! Continuous control of the score renderer's oral obstacle source.

use super::super::oral_jet::{Obstacle, OralJet};
use super::super::{mix, Airway, Noise, Time, RATE};
use super::{PhysicalControlError, PHYSICAL_WAVEGUIDE_SECTIONS};

/// Choose the obstacle struck by the simulated oral air jet.
///
/// Use [PhysicalControls](super::PhysicalControls) to set the oral areas,
/// fold opening, and pressure. The obstacle radiates as air passes the
/// constriction. Use aspiration for noise generated at the folds.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PhysicalJet {
    /// A jet near the alveolar ridge, as in /s/.
    Alveolar,
    /// A jet behind the alveolar ridge, as in /ʃ/.
    Postalveolar,
    /// Flow directed past the teeth, as in /θ/.
    Dental,
    /// Flow between the lower lip and upper teeth, as in /f/.
    Labiodental,
}

/// A continuously driven oral airflow obstacle.
///
/// The caller supplies the strength envelope. The simulated constriction
/// and airflow determine how much turbulence radiates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PhysicalJetTarget {
    /// Position of the obstacle in section coordinates, from 1 to 21.
    /// Fractional positions interpolate between neighboring junctions.
    pub position: f32,
    /// Oral section through which air flows, from 0 to 21.
    pub constriction_section: usize,
    /// Relative strength of the turbulent source, from 0 to 2.5.
    pub strength: f32,
    /// Dimensionless factor for the eddy rate, from 0 to 0.8.
    /// Zero uses the fixed-rate source for a diffuse jet.
    pub eddy: f32,
    /// Amount of low-frequency eddy motion removed, from 0 to 1.
    pub edge: f32,
    /// Include a pressure-driven transient as a sealed passage opens.
    pub release: bool,
}

impl PhysicalJetTarget {
    pub(super) fn validate(self) -> Result<(), PhysicalControlError> {
        let last = (PHYSICAL_WAVEGUIDE_SECTIONS - 1) as f32;
        for (field, value, min, max) in [
            ("jet.position", self.position, 1.0, last),
            (
                "jet.constriction_section",
                self.constriction_section as f32,
                0.0,
                last,
            ),
            ("jet.strength", self.strength, 0.0, 2.5),
            ("jet.eddy", self.eddy, 0.0, 0.8),
            ("jet.edge", self.edge, 0.0, 1.0),
        ] {
            PhysicalControlError::check(field, None, value, min, max)?;
        }
        Ok(())
    }

    fn obstacle(self) -> Obstacle {
        Obstacle::driven(
            self.position,
            self.constriction_section,
            self.strength,
            self.eddy,
            self.edge,
            self.release,
        )
    }
}

impl PhysicalJet {
    fn obstacle(self) -> Obstacle {
        let (symbol, place) = match self {
            Self::Alveolar => ('s', 0.89),
            Self::Postalveolar => ('ʃ', 0.815),
            Self::Dental => ('θ', 0.95),
            Self::Labiodental => ('f', 0.985),
        };
        let obstacle = Obstacle::new(symbol, 0.12, 0.0, place);
        if self == Self::Postalveolar {
            obstacle.retracted(0.55)
        } else {
            obstacle
        }
    }
}

pub(super) struct Jet {
    tract: OralJet,
    noise: Noise,
    selected: Option<PhysicalJet>,
    driven: bool,
    obstacle: Obstacle,
    elapsed: f32,
    speed: f32,
}

impl Jet {
    pub(super) fn new(scale: f32) -> Self {
        Self {
            tract: OralJet::new(scale),
            noise: Noise(0x9e37_79b9),
            selected: None,
            driven: false,
            obstacle: Obstacle::new(' ', 0.12, 0.0, 1.0),
            elapsed: 0.0,
            speed: 0.0,
        }
    }

    pub(super) fn select(&mut self, jet: Option<PhysicalJet>) {
        if self.driven || self.selected != jet {
            self.driven = false;
            self.selected = jet;
            self.obstacle =
                jet.map_or_else(|| Obstacle::new(' ', 0.12, 0.0, 1.0), PhysicalJet::obstacle);
            self.elapsed = 0.0;
        }
    }

    pub(super) fn drive(&mut self, jet: Option<PhysicalJetTarget>) {
        if let Some(target) = jet {
            self.selected = None;
            self.driven = true;
            self.obstacle = target.obstacle();
            self.elapsed = self.elapsed.max(2.0 / RATE);
        } else {
            self.select(None);
        }
    }

    /// Clear ringing and air speed. The chosen obstacle is still in place.
    pub(super) fn quiesce(&mut self, scale: f32) {
        self.tract = OralJet::new(scale);
        self.elapsed = if self.driven { 2.0 / RATE } else { 0.0 };
        self.speed = 0.0;
    }

    pub(super) fn active(&self) -> bool {
        self.tract.active(self.obstacle)
    }

    pub(super) fn shape(&mut self, airway: &Airway) {
        self.tract.shape(airway.oral_jet().0);
    }

    pub(super) fn step(&mut self, airway: &Airway) {
        let (_, speed, width) = airway.oral_jet();
        self.speed = mix(self.speed, speed, 0.037);
        let time = Time {
            elapsed: self.elapsed,
            remaining: 0.2,
        };
        self.tract.step(
            self.obstacle,
            time,
            self.speed,
            width,
            self.noise.sample(),
            1.0,
        );
        self.elapsed += 1.0 / RATE;
    }

    pub(super) fn sample(&mut self) -> f32 {
        self.tract.output()
    }
}

#[cfg(test)]
mod tests {
    use super::PhysicalJet;
    use crate::synthesis::{PhysicalVoice, Voice};

    fn instrument(pressure_pa: f32, jet: Option<PhysicalJet>) -> PhysicalVoice {
        let mut voice = PhysicalVoice::new(&Voice {
            model: "physical".into(),
            ..Voice::default()
        })
        .unwrap();
        let mut point = voice.vowel('ɑ').unwrap();
        point.pressure_pa = pressure_pa;
        point.adduction = 0.16;
        point.oral_areas_mm2[10] = 2.89;
        voice.set_target(point, 120).unwrap();
        voice.set_oral_jet(jet);
        voice
    }

    #[test]
    fn jet_is_silent_without_pressure_or_an_obstacle() {
        let samples = &mut [[0.0; 2]; 2400];
        instrument(0.0, Some(PhysicalJet::Alveolar)).render_sources(samples);
        assert!(samples.iter().all(|&sample| sample == [0.0; 2]));
        instrument(950.0, None).render_sources(samples);
        assert!(samples.iter().all(|sample| sample[1] == 0.0));
    }

    #[test]
    fn jet_renders_from_one_solver_and_decays_when_removed() {
        let mut split = instrument(1100.0, Some(PhysicalJet::Alveolar));
        let sources = &mut [[0.0; 2]; 2400];
        for block in sources.chunks_mut(73) {
            split.render_sources(block);
        }
        let mixed = &mut [0.0; 2400];
        instrument(1100.0, Some(PhysicalJet::Alveolar)).render(mixed);
        assert!(sources.iter().any(|sample| sample[1].abs() > 0.0001));
        assert!(sources
            .iter()
            .zip(mixed)
            .all(|(source, sample)| source[0] + source[1] == *sample));

        split.set_oral_jet(None);
        split.render_sources(sources);
        assert!(sources[1200..].iter().all(|sample| sample[1] == 0.0));
        split.set_oral_jet(Some(PhysicalJet::Alveolar));
        split.rest(120);
        split.render_sources(sources);
        assert!(sources.iter().all(|sample| sample[1] == 0.0));
    }
}

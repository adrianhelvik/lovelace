//! Continuous control of the score renderer's oral obstacle source.

use super::super::oral_jet::{Obstacle, OralJet};
use super::super::{mix, Airway, Noise, Time, RATE};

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
            obstacle: Obstacle::new(' ', 0.12, 0.0, 1.0),
            elapsed: 0.0,
            speed: 0.0,
        }
    }

    pub(super) fn select(&mut self, jet: Option<PhysicalJet>) {
        if self.selected != jet {
            self.selected = jet;
            self.obstacle =
                jet.map_or_else(|| Obstacle::new(' ', 0.12, 0.0, 1.0), PhysicalJet::obstacle);
            self.elapsed = 0.0;
        }
    }

    /// Clear ringing and air speed. The chosen obstacle is still in place.
    pub(super) fn quiesce(&mut self, scale: f32) {
        self.tract = OralJet::new(scale);
        self.elapsed = 0.0;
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

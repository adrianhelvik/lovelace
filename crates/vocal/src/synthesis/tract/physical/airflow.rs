//! Mean pressure in the pharynx and mouth, separate from the travelling
//! acoustic waves. A closed stop stores air in compliant tissue. Releasing
//! it produces a short jet, even while the folds are coming back together.

use super::{mix, RATE};

#[cfg(test)]
const AIR_DENSITY: f32 = 1.2;
#[cfg(test)]
const DISCHARGE: f32 = 0.82;
const DISCHARGE_SPEED: f32 = 1.058_615_4; // 0.82 * (2.0 / 1.2).sqrt()
const COMPLIANCE: f32 = 3.2e-9; // m³/Pa, about 3 ml of expansion at 1 kPa
const STEP: f32 = 1.0 / (RATE * COMPLIANCE);

#[derive(Default)]
pub(super) struct MouthPressure {
    pressure: f32,
    width: f32,
    width_norm: f32,
    leak: f32,
    speed: f32,
    jet: f32,
}

impl MouthPressure {
    pub(super) fn pressure(&self) -> f32 {
        self.pressure
    }

    pub(super) fn speed(&self) -> f32 {
        self.speed
    }

    /// Use the same moving cross sections as the acoustic tube. A lowered
    /// velum vents the cavity through the resistance of the nasal passage.
    pub(super) fn shape(&mut self, oral: &[f32], velum_area: f32) {
        self.width = oral.iter().copied().fold(f32::INFINITY, f32::min);
        self.width_norm = self.width * (1.0 / 0.204);
        let outlet = 1.0e-4 * (self.width * self.width + 0.56 * velum_area);
        self.leak = STEP * DISCHARGE_SPEED * outlet;
    }

    pub(super) fn constriction_width(&self) -> f32 {
        self.width.max(0.005)
    }

    pub(super) fn load(&self) -> f32 {
        // The waveguide already accounts for part of the pressure drop.
        0.76 * self.pressure
    }

    pub(super) fn step(&mut self, inflow: f32) {
        // C dP/dt = inflow - area * discharge * sqrt(2P / rho).
        // Solve implicitly for sqrt(P) so opening the lips in one step
        // cannot drain more air than the cavity contains.
        let available = (self.pressure + STEP * inflow).max(0.0);
        let leak = self.leak;
        let root = 2.0 * available / ((leak * leak + 4.0 * available).sqrt() + leak).max(1e-7);
        self.pressure = (root * root).min(2200.0);

        // Birkholz (ISSP 2014), after Stevens. The obstacle source scales
        // with the cube of low-pass jet speed times the square root of area.
        // Normalize to a narrow dental jet at 25 m/s.
        self.speed = mix(self.speed, DISCHARGE_SPEED * root, 0.064);
        let sp = self.speed * (1.0 / 25.0);
        let strength = (sp * sp * sp) * self.width_norm;
        self.jet = mix(self.jet, strength, 0.065);
    }

    pub(super) fn gain(&self) -> f32 {
        // Blend the jet with diffuse turbulence. Limit the burst smoothly
        // as the aperture widens and the compressed air escapes.
        let jet = 1.5 * self.jet;
        mix(1.0, jet / (1.0 + (jet / 1.86).powi(2)).sqrt(), 0.55)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn closure(velum: f32) -> MouthPressure {
        let mut cavity = MouthPressure::default();
        cavity.shape(&[1.4, 0.04, 1.5], velum);
        for _ in 0..1440 {
            cavity.step(0.00015);
        }
        cavity
    }

    #[test]
    fn a_nasal_vents_a_closure_and_a_stop_stores_a_burst() {
        let mut stop = closure(0.0);
        let nasal = closure(1.0);
        assert!(stop.load() > 400.0 && nasal.load() < 10.0);
        let closed = stop.gain();
        stop.shape(&[1.4, 0.30, 1.5], 0.0);
        let mut peak = closed;
        for _ in 0..480 {
            stop.step(0.0);
            peak = peak.max(stop.gain());
        }
        assert!(peak > 1.4 * closed);
        stop.shape(&[1.4, 1.5], 0.0);
        for _ in 0..960 {
            stop.step(0.0);
        }
        assert!(stop.load() < 0.01 && stop.gain() < closed);
    }

    #[test]
    fn a_sustained_jet_equilibrates_at_the_imposed_flow() {
        let mut cavity = MouthPressure::default();
        cavity.shape(&[1.5, 0.24, 0.85], 0.0);
        let flow = 0.00012;
        let speed = flow / ((1.0e-4 * cavity.width * cavity.width) * DISCHARGE);
        let equilibrium = 0.5 * AIR_DENSITY * speed * speed;
        // Linearizing the leak near equilibrium gives this time constant.
        let tau = 2.0 * COMPLIANCE * equilibrium / flow;
        let steps = (RATE * tau).ceil() as usize;
        for _ in 0..steps {
            cavity.step(flow);
        }
        assert!(cavity.pressure > 0.5 * equilibrium && cavity.pressure < equilibrium);
        for _ in steps..10 * steps {
            cavity.step(flow);
        }
        let outflow = (1.0e-4 * cavity.width * cavity.width)
            * DISCHARGE
            * (2.0 * cavity.pressure / AIR_DENSITY).sqrt();
        assert!((outflow / flow - 1.0).abs() < 0.001);
    }
}

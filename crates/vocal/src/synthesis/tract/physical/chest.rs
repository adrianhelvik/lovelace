//! Respiratory pressure and the air budget of a breath group.
//!
//! Zhang (2016, doi:10.1016/j.jvoice.2015.09.015), equations 1–6.
//! Lung and rib-cage recoil share one pressure–volume curve. The score
//! requests a pressure. The muscles compensate for some of the recoil
//! lost to exhalation, up to a limit. The airway determines actual flow.

use super::{mix, RATE};
use crate::synthesis::Lungs;

const ATMOSPHERE: f64 = 101_325.0;
const RESIDUAL: f64 = 0.4; // Fraction of vital capacity retained at full expiration.
const MAX_EFFORT: f32 = 2_500.0; // Pa, a performance limit in this instrument.

#[derive(Clone, Copy)]
pub(super) struct Chest {
    settings: Lungs,
    gas: f64,
    initial_recoil: f32,
    recoil: f32,
    target: f32,
    clock: u8,
}

impl Chest {
    pub(super) fn new(settings: Lungs) -> Self {
        let gas = (RESIDUAL + f64::from(settings.fill)) * f64::from(settings.capacity);
        let initial_recoil = recoil(settings.fill);
        Self {
            settings,
            gas,
            initial_recoil,
            recoil: initial_recoil,
            target: initial_recoil,
            clock: 0,
        }
    }

    /// Remaining litres above residual volume, at the given pressure.
    pub(super) fn available(&self, pressure: f32) -> f32 {
        let volume = self.gas / (1.0 + f64::from(pressure) / ATMOSPHERE);
        (volume - RESIDUAL * f64::from(self.settings.capacity)).max(0.0) as f32
    }

    pub(super) fn pressure(&self, requested: f32) -> f32 {
        let loss = (self.initial_recoil - self.recoil).max(0.0);
        let muscles = requested - self.initial_recoil + self.settings.compensation * loss;
        (self.recoil + muscles.min(MAX_EFFORT)).clamp(0.0, requested)
    }

    pub(super) fn step(&mut self, pressure: f32, flow: f32) {
        // Count gas at atmospheric pressure rather than treating a
        // pressure-induced change in volume as air that left the lungs.
        let litres = 1000.0 * f64::from(flow) / f64::from(RATE);
        self.gas -= litres * (1.0 + f64::from(pressure) / ATMOSPHERE);
        if self.clock == 0 {
            self.target = recoil(self.available(pressure) / self.settings.capacity);
            self.clock = 48;
        }
        self.clock -= 1;
        self.recoil = mix(self.recoil, self.target, 0.002);
    }

    /// Pauses permit partial replenishment. A very short break cannot
    /// replace all of a long expiration.
    pub(super) fn inhale(&mut self, seconds: f32) {
        let capacity = f64::from(self.settings.capacity);
        let full = capacity * (RESIDUAL + f64::from(self.settings.fill));
        self.gas = (self.gas + 0.8 * capacity * f64::from(seconds)).min(full);
        self.target = recoil(self.available(0.0) / self.settings.capacity);
        self.recoil = self.target;
        self.clock = 0;
    }
}

/// Recoil vanishes at 30% vital capacity. For the 5 L reference chest
/// the local compliance there is 0.001 L/Pa. Guard the two asymptotes.
fn recoil(fraction: f32) -> f32 {
    let u = fraction.clamp(0.001, 0.999);
    1050.0 * ((7.0 * u) / (3.0 * (1.0 - u))).ln()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn at_rest_the_pressure_volume_curve_has_the_expected_slope() {
        assert!(recoil(0.3).abs() < 0.001);
        let compliance = 0.01 / (recoil(0.301) - recoil(0.299));
        assert!((compliance - 0.001).abs() < 0.00001);
    }

    #[test]
    fn a_breath_conserves_gas_through_pressure_changes() {
        let mut chest = Chest::new(Lungs::default());
        assert!((chest.available(0.0) - 3.0).abs() < 0.00001);
        assert!(chest.available(1000.0) < 2.96);
        for _ in 0..48_000 {
            chest.step(1000.0, 0.0002);
        }
        let exhaled = 0.2 * (1.0 + 1000.0 / ATMOSPHERE as f32);
        assert!((chest.available(0.0) + exhaled - 3.0).abs() < 0.00001);
        chest.inhale(0.01);
        assert!((chest.available(0.0) + exhaled - 3.04).abs() < 0.00001);
        chest.inhale(1.0);
        assert!((chest.available(0.0) - 3.0).abs() < 0.00001);
    }

    #[test]
    fn compensating_for_recoil_sustains_pressure_until_the_effort_limit() {
        let mut free = Chest::new(Lungs {
            compensation: 0.0,
            ..Lungs::default()
        });
        let mut held = Chest::new(Lungs {
            compensation: 1.0,
            ..Lungs::default()
        });
        for i in 0..720_000 {
            for chest in [&mut free, &mut held] {
                chest.step(chest.pressure(1000.0), 0.0002);
            }
            if i == 192_000 {
                assert!(free.pressure(1000.0) < 400.0);
                assert!(held.pressure(1000.0) > 999.0);
            }
        }
        assert_eq!(held.pressure(1000.0), 0.0);
        assert_eq!(free.pressure(1000.0), 0.0);
    }
}

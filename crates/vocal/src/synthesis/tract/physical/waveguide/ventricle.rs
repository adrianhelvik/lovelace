//! The laryngeal ventricle and the short passage between the false folds.
//!
//! Glottal flow can compress air in the cavity or leave through the passage.
//! The pressure that resists compression also acts on the true folds. Solve
//! that reaction and the outgoing wave at the same instant. Delaying only
//! the outgoing flow can make a motionless constriction supply energy.

use super::{IMPEDANCE, RATE, SOUND_SPEED};

// Effective dimensions of the reduced circuit, in SI units. These describe
// a single fixed posture. R includes friction and losses at the expansion.
const DENSITY: f32 = 1.2;
const VOLUME: f32 = 0.45e-6;
const LENGTH: f32 = 0.004;
const AREA: f32 = 64.0e-6;
pub(super) const RESISTANCE: f32 = 250_000.0;

// Backward Euler admittance of the enclosed air and impedance of the slug
// moving through the outlet. Pressure is in Pa and volume flow in m³/s.
pub(super) const STORAGE: f32 = RATE * VOLUME / (DENSITY * SOUND_SPEED * SOUND_SPEED);
pub(super) const INERTANCE: f32 = RATE * DENSITY * LENGTH / AREA;

pub(super) struct Ventricle {
    pressure: f32,
    flow: f32,
    width: f32,
    inv_width: f32,
    imp_inv_width: f32,
    fraction: f32,
    impedance: f32,
}

impl Ventricle {
    pub(super) fn new(width: f32) -> Self {
        let mut chamber = Self {
            pressure: 0.0,
            flow: 0.0,
            width,
            inv_width: 1.0,
            imp_inv_width: IMPEDANCE,
            fraction: 0.0,
            impedance: 0.0,
        };
        chamber.shape(width);
        chamber
    }

    #[inline(always)]
    pub(super) fn imp_inv_width(&self) -> f32 {
        self.imp_inv_width
    }

    pub(super) fn shape(&mut self, width: f32) {
        self.width = width;
        self.inv_width = 1.0 / width;
        self.imp_inv_width = IMPEDANCE * self.inv_width;
        // Eliminate the outlet flow u from
        //   p = 2 b + Z u + R u + M (u - u_prev) / dt
        //   q = u + C (p - p_prev) / dt.
        let load = self.imp_inv_width * self.inv_width + RESISTANCE + INERTANCE;
        self.fraction = 1.0 / (1.0 + STORAGE * load);
        self.impedance = self.fraction * load;
    }

    /// The driver sees a load line p = offset + impedance * q and returns
    /// the glottal flow q. The second result is the outward pressure wave
    /// normalized by the square root of the entrance area.
    #[inline(always)]
    pub(super) fn exchange(
        &mut self,
        returning: f32,
        drive: impl FnOnce(f32, f32) -> f32,
    ) -> (f32, f32) {
        let Self {
            inv_width,
            imp_inv_width,
            fraction,
            impedance,
            ..
        } = *self;
        let source = 2.0 * returning * inv_width - INERTANCE * self.flow;
        let offset = fraction * source + (1.0 - fraction) * self.pressure;
        let glottal = drive(offset, impedance);

        self.flow = fraction * (glottal + STORAGE * (self.pressure - source));
        self.pressure = offset + impedance * glottal;
        let outward = returning + imp_inv_width * self.flow;
        (glottal, outward)
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::folds::{flow_with_geometry, JET_LENGTH, VISCOUS_LENGTH};
    use super::*;
    use std::f32::consts::TAU;

    #[test]
    fn a_frozen_constriction_cannot_amplify_an_incident_wave() {
        // Disable lung pressure and tissue motion. Use a matched resistive
        // load below the glottis so all stored energy starts at zero.
        for frequency in [130.0, 500.0, 1200.0, 1800.0, 2500.0, 3500.0, 6000.0, 9500.0] {
            for feedback in [0.0, 0.13, 1.0] {
                for gap in [0.0, 0.00012, 0.00055] {
                    let mut chamber = Ventricle::new(1.0);
                    let mass = DENSITY * JET_LENGTH * RATE / (2.0_f32 * 0.014 * gap).max(3e-7);
                    let mut previous = 0.0;
                    let mut input = 0.0;
                    let mut output = 0.0;
                    for i in 0..4800 {
                        let b = 4.0 * (TAU * frequency * i as f32 / RATE).sin();
                        let (flow, a) = chamber.exchange(b, |offset, slope| {
                            flow_with_geometry(
                                gap,
                                mass * previous - feedback * offset,
                                super::super::LOAD + mass + feedback * slope,
                                0.014,
                                VISCOUS_LENGTH,
                            )
                        });
                        previous = flow;
                        input += f64::from(b).powi(2);
                        output += f64::from(a).powi(2);
                    }
                    assert!(
                        output <= input * 1.00001,
                        "{frequency} Hz, feedback {feedback}, gap {gap} m, gain {}",
                        output / input
                    );
                }
            }
        }
    }

    #[test]
    fn glottal_inflow_accounts_for_outflow_and_air_stored_in_the_cavity() {
        for width in [0.18, 0.55, 1.0, 2.2] {
            let mut chamber = Ventricle::new(width);
            for i in 0..4800 {
                let old = chamber.pressure;
                let b = (i as f32 * 0.17).sin() * 12.0;
                let (flow, a) = chamber.exchange(b, |p, z| (790.0 - p) / (z + 2.3e6));
                let tube_flow = (a - b) * width / IMPEDANCE;
                let stored = STORAGE * (chamber.pressure - old);
                assert!((flow - tube_flow - stored).abs() < 3e-10);
            }
        }
    }
}

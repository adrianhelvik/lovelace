//! The airway below the folds. Two sections of a 19 cm equivalent pipe
//! meet at a mobile wall. At its far end the expanding bronchial tree
//! returns an inverted pulse. For slowly varying flow the load tends to
//! the resistance of the lower airways.
//!
//! Hanna, Smith & Wolfe (2018), doi:10.1121/1.5033330
//! Lulich & Arsikere (2015), doi:10.1121/1.4921281
use super::{mix, SideBranch, IMPEDANCE, RATE};

// Lengths in samples at 48 kHz. Each sample represents 7.3 mm.
// The deeper segment is a round trip from wall to bronchi and back.
const NECK: usize = 6;
const DISTAL: usize = 40;
const AREA: f32 = 2.50; // cm²
const RESISTANCE: f32 = 105_000.0; // Pa s/m³

pub(super) const LOAD: f32 = IMPEDANCE / AREA;

pub(super) struct Trachea {
    downward: [f32; NECK],
    upward: [f32; NECK],
    distal: [f32; DISTAL],
    neck_index: usize,
    distal_index: usize,
    wall: SideBranch,
    fast: f32,
    slow: f32,
    mean_flow: f32,
}

impl Trachea {
    pub(super) fn new() -> Self {
        // One effective patch accounts for wall motion averaged over
        // the full duct. Mass per unit area, stiffness and resistance
        // are acoustic fits, in kg/m², Pa/m and Pa s/m.
        let mut wall = SideBranch::new(6.6 * RATE, 2_200_000.0 / RATE, 4900.0);
        let perimeter = 0.02 * (std::f32::consts::PI * AREA).sqrt();
        let length = (NECK + DISTAL / 2) as f32 * 350.0 / RATE;
        wall.set_coupling((LOAD * perimeter * length).sqrt(), 1.0, 1.0);
        Self {
            downward: [0.0; NECK],
            upward: [0.0; NECK],
            distal: [0.0; DISTAL],
            neck_index: 0,
            distal_index: 0,
            wall,
            fast: 0.0,
            slow: 0.0,
            mean_flow: 0.0,
        }
    }

    pub(super) fn returning(&self, coupling: f32) -> f32 {
        // Preserve the steady pressure drop when reducing the acoustic
        // coupling. The other limit is a matched, resistive termination
        // at voice frequencies with the same resistance at DC.
        let steady = (LOAD - RESISTANCE) * self.mean_flow;
        mix(steady, 2.0 * self.upward[self.neck_index], coupling)
    }

    pub(super) fn step(&mut self, flow: f32) {
        let i = self.neck_index;
        let j = self.distal_index;
        let incoming = self.upward[i];
        let (toward_folds, toward_lungs) =
            self.wall
                .scatter(1.0, 1.0, self.downward[i], self.distal[j]);
        self.downward[i] = incoming - LOAD * flow;
        self.upward[i] = toward_folds;
        self.neck_index = if i + 1 == NECK { 0 } else { i + 1 };

        // Approximate the losses in the bronchi with two relaxation
        // times. At zero frequency the reflection is (R - Z) / (R + Z).
        const REFLECTION: f32 = (RESISTANCE - LOAD) / (RESISTANCE + LOAD);
        self.fast = mix(self.fast, toward_lungs, 0.46);
        self.slow = mix(self.slow, toward_lungs, 0.00977);
        self.distal[j] = -0.33 * self.fast + (REFLECTION + 0.33) * self.slow;
        self.distal_index = if j + 1 == DISTAL { 0 } else { j + 1 };
        self.mean_flow = mix(self.mean_flow, flow, 0.0021);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn acoustic_coupling_preserves_the_steady_resistance() {
        let mut pipe = Trachea::new();
        let flow = 0.00016;
        for _ in 0..24_000 {
            pipe.step(flow);
        }
        for coupling in [0.0, 0.13, 1.0] {
            let pressure = LOAD * flow - pipe.returning(coupling);
            assert!((pressure - RESISTANCE * flow).abs() < 0.08, "{pressure} Pa");
        }
    }

    #[test]
    fn the_input_load_is_passive_with_three_low_resonances() {
        use rustfft::{num_complex::Complex32, FftPlanner};

        let mut pipe = Trachea::new();
        let mut response = Vec::with_capacity(12000);
        for i in 0..12_000 {
            let flow = if i == 0 { 1.0e-6 } else { 0.0 };
            response.push(Complex32::from(LOAD * flow - pipe.returning(1.0)));
            pipe.step(flow);
        }
        FftPlanner::new()
            .plan_fft_forward(response.len())
            .process(&mut response);
        assert!(response.iter().all(|impedance| impedance.re >= 0.0));
        // Frequencies at 4 Hz per bin and impedances in MPa s/m³.
        for (low, high) in [(550, 670), (1250, 1490), (2050, 2350)] {
            let peak = (low / 4 - 25..high / 4 + 25)
                .max_by(|&i, &j| response[i].norm_sqr().total_cmp(&response[j].norm_sqr()))
                .unwrap();
            assert!((low..=high).contains(&(4 * peak)), "{} Hz", 4 * peak);
            assert!((2.5..5.0).contains(&response[peak].norm()));
        }
    }
}

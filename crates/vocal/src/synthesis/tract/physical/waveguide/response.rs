//! Radiation and its derivatives at a single frequency.
//!
//! Eliminate each uniform section from outlet to inlet. Only two complex
//! numbers have to cross a junction, even with parallel sound paths.
//! A sweep in the opposite direction differentiates the resulting circuit.

use super::super::live::{validate_tract, PhysicalControlError, MIN_ORAL_AREA};
use super::{
    ventricle, CHEEKS_PORT, END_CORRECTION, IMPEDANCE, LENGTH, NASAL_AREAS, NASAL_LOSS, NOSE,
    ORAL_LOSS, OUTLET_REFLECTION, PHARYNX_PORT, RADIATION_GAIN, RATE, SINUS_LOAD, SINUS_PORT,
    SOUND_SPEED, VELUM, VELUM_EXPANSION, WALL_LOAD,
};
use rustfft::num_complex::Complex64 as C;
use std::f64::consts::{PI, TAU};

const Z0: f64 = IMPEDANCE as f64;
const ZERO: C = C::new(0.0, 0.0);
const ONE: C = C::new(1.0, 0.0);

#[derive(Debug, Clone, Copy, Default)]
struct Port {
    /// Input volume velocity per pressure, multiplied by Z0.
    input: C,
    /// Radiated volume velocity under the same pressure and scaling.
    sound: C,
}

impl Port {
    fn add(&mut self, other: Self) {
        self.input += other.input;
        self.sound += other.sound;
    }

    fn dot(self, other: Self) -> C {
        self.input * other.input + self.sound * other.sound
    }
}

/// Two-way propagation along a single section.
/// D is the two-way propagation factor. Then P = 1+D and Q = 1-D.
#[derive(Debug, Clone, Copy)]
struct Travel {
    p: C,
    q: C,
    forward: C,
    backward: C,
}

#[derive(Debug, Clone, Copy, Default)]
struct Step {
    /// Downstream admittance, its derivatives into the two new ports,
    /// and the acoustic pressure transmission factor.
    load: C,
    through: Port,
    sensitivity: Port,
    gain: C,
}

impl Travel {
    fn new(advance: C, delay: C, loss: f32, inlet: bool) -> Self {
        let loss = f64::from(loss);
        let forward = if inlet { advance } else { advance * loss };
        let backward = delay * loss;
        Self {
            p: ONE + forward * backward,
            q: ONE - forward * backward,
            forward,
            backward,
        }
    }

    fn section(self, area: f64, end: Port) -> Step {
        let inv = ONE / (self.p * area + self.q * end.input);
        let gain = (2.0 * area) * self.forward * inv;
        let through = Port {
            input: (self.q * area + self.p * end.input) * (area * inv),
            sound: end.sound * gain,
        };
        let sensitivity = Port {
            input: gain * (2.0 * area) * self.backward * inv,
            sound: -self.q * inv * through.sound,
        };
        Step {
            load: end.input,
            through,
            sensitivity,
            gain,
        }
    }
}

impl Step {
    fn pullback(self, adjoint: &mut Port) -> C {
        let next = adjoint.dot(self.sensitivity);
        // The input is homogeneous of degree one in area and load.
        // The transmission factor is homogeneous of degree zero.
        let d_log_area = adjoint.input * self.through.input - next * self.load;
        adjoint.input = next;
        adjoint.sound *= self.gain;
        d_log_area
    }
}

#[derive(Debug, Clone, Copy)]
struct Outlet {
    port: Port,
    d_log_width: Port,
}

fn outlet(width: f64, forward: C, delay: C) -> Outlet {
    let area = width * width;
    let u = f64::from(END_CORRECTION) * width * (ONE - delay);
    let reflection = f64::from(OUTLET_REFLECTION) / (ONE + u);
    let slope = -reflection * u / (ONE + u);
    let round_trip = forward * delay;
    let inv = ONE / (ONE + round_trip * reflection);
    let port = Port {
        input: area * (2.0 * inv - ONE),
        sound: area * forward * (ONE - reflection) * inv,
    };
    let common = area * slope * inv * inv;
    let d_log_width = Port {
        input: 2.0 * (port.input - common * round_trip),
        sound: 2.0 * port.sound - common * forward * (ONE + round_trip),
    };
    Outlet { port, d_log_width }
}

/// A frequency at which to measure the fixed vocal tract.
///
/// Construct once per frequency and length scale. Each
/// [evaluation](Self::evaluate) uses stack storage and two sweeps along
/// the tube. All geometries share the fixed part of the nasal passage.
#[derive(Debug, Clone, Copy)]
pub struct PhysicalTractResponse {
    inner: Travel,
    inlet: Travel,
    nose_inner: Travel,
    nose_inlet: Travel,
    fixed_nose: Port,
    wall: C,
    store: C,
    series: C,
    delay: C,
}

/// Complex radiation per unit glottal flow and local changes in that ratio.
///
/// The sign convention is the forward DFT, with no normalization. The
/// result includes the lips, nostrils and moving walls, before mixing
/// and sample rate conversion. The glottal flow is prescribed. Changing
/// the tract in a playing voice can also change the vibration of the folds.
#[derive(Debug, Clone, Copy)]
pub struct PhysicalTractSensitivity {
    /// Sum of the three pressure paths in [`physical_tract_impulse`](crate::synthesis::physical_tract_impulse).
    pub value: C,
    /// Derivative of `value` with respect to the natural logarithm of
    /// each effective oral width, from the ventricle to the lips. Width
    /// is the square root of area after the 0.05 mm² leakage floor.
    /// Above the floor, divide by twice the area for the derivative per
    /// mm². Below the floor a change in requested area has no effect.
    pub d_log_width: [C; LENGTH],
    /// Derivative of `value` with respect to the square root of the
    /// velum area in cm². This is zero at a fully closed port.
    pub d_velum_width: C,
}

// Backward Euler for the moving wall or the neck of the sinus.
// Multiply through by change so the DC limit remains well defined.
fn compliance(change: C, load: [f32; 3]) -> C {
    let [mass, spring, resistance] = load.map(f64::from);
    change / ((mass * change + resistance) * change + spring)
}

impl PhysicalTractResponse {
    /// Prepare a frequency from DC through 24 kHz, at the formant frequency
    /// ratio `scale` (0.5–2.0) used by [`physical_tract_impulse`](crate::synthesis::physical_tract_impulse).
    pub fn new(frequency_hz: f32, scale: f32) -> Result<Self, PhysicalControlError> {
        PhysicalControlError::check("frequency_hz", None, frequency_hz, 0.0, RATE / 2.0)?;
        PhysicalControlError::check("scale", None, scale, 0.5, 2.0)?;
        let delay = C::from_polar(1.0, -TAU * f64::from(frequency_hz) / f64::from(RATE));
        let warp = f64::from(scale) - 1.0;
        let advance = if warp == 1.0 {
            // The outward all-pass is a wire, including at Nyquist.
            ONE
        } else {
            (delay + warp) / (ONE + warp * delay)
        };
        let delta = ONE - delay;
        let inner = Travel::new(advance, delay, ORAL_LOSS, false);
        let inlet = Travel::new(advance, delay, ORAL_LOSS, true);
        let nose_inner = Travel::new(advance, delay, NASAL_LOSS, false);
        let nose_inlet = Travel::new(advance, delay, NASAL_LOSS, true);
        let areas = NASAL_AREAS.map(f64::from);
        let mut nose = outlet(areas[NOSE - 1].sqrt(), nose_inner.forward, delay).port;
        for i in (VELUM_EXPANSION.len()..NOSE - 1).rev() {
            nose = nose_inner.section(areas[i], nose).through;
            if i == SINUS_PORT {
                nose.input += compliance(delta, SINUS_LOAD);
            }
        }
        let area_per_width = 2.0 * PI.sqrt() * 0.01 * f64::from(SOUND_SPEED) / f64::from(RATE);
        let wall = Z0 * area_per_width * compliance(delta, WALL_LOAD);
        let store = f64::from(ventricle::STORAGE) * delta;
        let load = f64::from(ventricle::RESISTANCE) + f64::from(ventricle::INERTANCE) * delta;
        Ok(Self {
            inner,
            inlet,
            nose_inner,
            nose_inlet,
            fixed_nose: nose,
            wall,
            store,
            series: ONE + store * load,
            delay,
        })
    }

    /// Evaluate a stationary geometry with the same units and bounds as
    /// [`physical_tract_impulse`](crate::synthesis::physical_tract_impulse).
    ///
    /// ```
    /// use lovelace_vocal::synthesis::PhysicalTractResponse;
    /// let probe = PhysicalTractResponse::new(440.0, 1.0)?;
    /// let tract = probe.evaluate(&[110.0; 22], 12.0)?;
    /// // Linear prediction for a 1% increase in the width at the lips.
    /// let prediction = tract.value + 1.01_f64.ln() * tract.d_log_width[21];
    /// # assert!(prediction.norm() > 0.0);
    /// # Ok::<(), lovelace_vocal::synthesis::PhysicalControlError>(())
    /// ```
    pub fn evaluate(
        &self,
        oral_areas_mm2: &[f32; LENGTH],
        velum_area_mm2: f32,
    ) -> Result<PhysicalTractSensitivity, PhysicalControlError> {
        validate_tract(oral_areas_mm2, velum_area_mm2)?;
        let widths = oral_areas_mm2.map(|area| f64::from(area.max(MIN_ORAL_AREA)).sqrt() * 0.1);
        let velum = f64::from(velum_area_mm2).sqrt() * 0.1;
        Ok(self.evaluate_widths(&widths, velum))
    }

    fn evaluate_widths(&self, width: &[f64; LENGTH], velum: f64) -> PhysicalTractSensitivity {
        // Only the entrance into the nose moves with the soft palate.
        let expansion = VELUM_EXPANSION.map(f64::from);
        let nasal_area: [_; VELUM_EXPANSION.len()] =
            std::array::from_fn(|j| f64::from(NASAL_AREAS[j]) + expansion[j] * velum * velum);
        let mut branch = self.fixed_nose;
        let mut nasal_steps = [Step::default(); VELUM_EXPANSION.len()];
        for j in (0..nasal_steps.len()).rev() {
            let travel = if j == 0 {
                self.nose_inlet
            } else {
                self.nose_inner
            };
            let step = travel.section(nasal_area[j], branch);
            nasal_steps[j] = step;
            branch = step.through;
        }
        let last = outlet(width[LENGTH - 1], self.inner.forward, self.delay);
        let mut port = last.port;
        let mut steps = [Step::default(); LENGTH - 1];
        let width_sums = [
            width[..VELUM].iter().sum::<f64>(),
            width[VELUM..].iter().sum::<f64>(),
        ];
        for j in (0..LENGTH - 1).rev() {
            let travel = if j == 0 { self.inlet } else { self.inner };
            let step = travel.section(width[j] * width[j], port);
            steps[j] = step;
            port = step.through;
            if j == VELUM {
                port.add(branch);
            }
            if j == PHARYNX_PORT || j == CHEEKS_PORT {
                let load = self.wall * width_sums[usize::from(j >= VELUM)];
                port.add(Port {
                    input: load,
                    sound: load,
                });
            }
        }
        // Ventricle storage and inertance couple the imposed flow to the
        // oral entrance. Differentiating radiation directly keeps the
        // gradient defined at a spectral zero.
        let pressure = ONE / (self.series * port.input + Z0 * self.store);
        let radiation = f64::from(RADIATION_GAIN * RATE) * (ONE - self.delay) * pressure;
        let value = radiation * port.sound;
        let mut adjoint = Port {
            input: -self.series * pressure * value,
            sound: radiation,
        };
        let mut wall_grad = [ZERO; 2];
        let mut side = Port::default();
        let mut widths = [ZERO; LENGTH];
        for (j, step) in steps.into_iter().enumerate() {
            if j == VELUM {
                side = adjoint;
            }
            if j == PHARYNX_PORT || j == CHEEKS_PORT {
                wall_grad[usize::from(j >= VELUM)] = (adjoint.input + adjoint.sound) * self.wall;
            }
            widths[j] = 2.0 * step.pullback(&mut adjoint);
        }
        widths[LENGTH - 1] = adjoint.dot(last.d_log_width);
        for (j, grad) in widths.iter_mut().enumerate() {
            *grad += width[j] * wall_grad[usize::from(j >= VELUM)];
        }
        // The port closes quadratically in width. At closure, its first
        // derivative with respect to width is exactly zero.
        let mut velum_width = ZERO;
        if velum > 0.0 {
            for (j, slope) in expansion.into_iter().enumerate() {
                velum_width +=
                    nasal_steps[j].pullback(&mut side) * (2.0 * velum * slope / nasal_area[j]);
            }
        }
        PhysicalTractSensitivity {
            value,
            d_log_width: widths,
            d_velum_width: velum_width,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::synthesis::{physical_tract_impulse, PhysicalTractRadiation};
    use rustfft::FftPlanner;

    #[test]
    fn fixed_response_matches_the_time_domain_including_phase() {
        const N: usize = 8192;
        let fft = FftPlanner::new().plan_fft_forward(N);
        let mut impulse = vec![PhysicalTractRadiation::default(); N];
        let mut spectrum = vec![ZERO; N];
        for (scale, aperture, contact) in [
            (0.5, 0.0, None),
            (1.0, 46.0, None),
            (1.1, 0.0, Some(8)),
            (1.37, 130.0, Some(21)),
            (2.0, 400.0, Some(15)),
        ] {
            let mut areas = std::array::from_fn(|i| 14.0 + ((17 * i * i + 191) % 431) as f32);
            if let Some(i) = contact {
                areas[i] = 0.0;
            }
            physical_tract_impulse(&areas, aperture, scale, &mut impulse).unwrap();
            for (bin, sample) in spectrum.iter_mut().zip(&impulse) {
                *bin = C::from(f64::from(sample.lips + sample.nose + sample.walls));
            }
            fft.process(&mut spectrum);
            let mut error = 0.0;
            let mut total = 0.0;
            for (i, &bin) in spectrum[..=N / 2].iter().enumerate().step_by(8) {
                let hz = i as f32 * RATE / N as f32;
                let probe = PhysicalTractResponse::new(hz, scale).unwrap();
                let measured = probe.evaluate(&areas, aperture).unwrap();
                error += (measured.value - bin).norm_sqr();
                total += bin.norm_sqr();
            }
            let relative = (error / total).sqrt();
            assert!(
                relative < 1.0e-4,
                "scale {scale}, velum {aperture}, relative RMS {relative}"
            );
        }
    }

    fn check_slope(analytic: C, difference: C) {
        let error = (analytic - difference).norm() / (1.0 + analytic.norm());
        assert!(
            error < 3.0e-6,
            "{analytic} vs {difference}, relative error {error}"
        );
    }

    #[test]
    fn complex_slopes_track_changes_in_every_section_and_the_velum() {
        let widths = std::array::from_fn(|i| 0.2 + ((i * 37) % 63) as f64 / 33.0);
        let step: f64 = 1.0e-6;
        for (hz, scale) in [(72.0, 0.5), (640.7, 1.0), (3241.0, 1.17), (9150.0, 2.0)] {
            let probe = PhysicalTractResponse::new(hz, scale).unwrap();
            for velum in [0.0, 0.01, 0.8, 1.95] {
                let sample = probe.evaluate_widths(&widths, velum);
                for (j, &slope) in sample.d_log_width.iter().enumerate() {
                    let at = |change: f64| {
                        let mut x = widths;
                        x[j] *= change.exp();
                        probe.evaluate_widths(&x, velum).value
                    };
                    check_slope(slope, (at(step) - at(-step)) / (2.0 * step));
                }
                if velum == 0.0 {
                    assert_eq!(sample.d_velum_width, ZERO);
                } else {
                    let at = |v| probe.evaluate_widths(&widths, v).value;
                    check_slope(
                        sample.d_velum_width,
                        (at(velum + step) - at(velum - step)) / (2.0 * step),
                    );
                }
            }
        }
    }

    #[test]
    fn a_predicted_tract_movement_matches_two_independent_impulses() {
        // Unlike a difference of two analytic spectra this also checks the
        // input units and the actual time stepping at the branch points.
        const N: usize = 8192;
        let fft = FftPlanner::new().plan_fft_forward(N);
        let areas = std::array::from_fn(|i| 45.0 + ((401 * i) % 323) as f32);
        let velum: f64 = 0.63;
        let direction = std::array::from_fn::<_, LENGTH, _>(|i| (i as f64 * 0.54).cos());
        let measure = |step: f64| {
            let tract =
                std::array::from_fn(|i| areas[i] * (2.0 * step * direction[i]).exp() as f32);
            let opening = (100.0 * (velum - step).powi(2)) as f32;
            let mut response = vec![PhysicalTractRadiation::default(); N];
            physical_tract_impulse(&tract, opening, 1.18, &mut response).unwrap();
            let mut data: Vec<_> = response
                .into_iter()
                .map(|s| C::from(f64::from(s.lips + s.nose + s.walls)))
                .collect();
            fft.process(&mut data);
            data
        };
        let step = 0.001;
        let left = measure(-step);
        let right = measure(step);
        let mut error = 0.0;
        let mut total = 0.0;
        for i in (4..N / 4).step_by(4) {
            let probe = PhysicalTractResponse::new(i as f32 * RATE / N as f32, 1.18).unwrap();
            let sample = probe
                .evaluate(&areas, (velum * velum * 100.0) as f32)
                .unwrap();
            let slope: C = sample
                .d_log_width
                .iter()
                .zip(direction)
                .map(|(g, d)| g * d)
                .sum();
            let observed = (right[i] - left[i]) / (2.0 * step);
            error += (slope - sample.d_velum_width - observed).norm_sqr();
            total += observed.norm_sqr();
        }
        let relative = (error / total).sqrt();
        assert!(relative < 0.003, "relative RMS slope error {relative}");
    }

    #[test]
    fn dc_closures_and_nyquist_have_finite_derivatives() {
        for hz in [0.0, 600.0, RATE / 2.0] {
            let probe = PhysicalTractResponse::new(hz, 2.0).unwrap();
            for aperture in [0.0, f32::MIN_POSITIVE, 400.0] {
                let closed = probe.evaluate(&[0.0; LENGTH], aperture).unwrap();
                let leaking = probe.evaluate(&[MIN_ORAL_AREA; LENGTH], aperture).unwrap();
                assert_eq!(closed.value, leaking.value);
                assert!(closed.d_velum_width.is_finite());
                assert!(closed.d_log_width.iter().all(|x| x.is_finite()));
                if hz == 0.0 {
                    assert_eq!(closed.value, ZERO);
                    assert_eq!(closed.d_log_width, [ZERO; LENGTH]);
                }
            }
        }
    }

    #[test]
    fn invalid_frequency_or_geometry_cannot_pollute_a_probe() {
        for hz in [-1.0, RATE, f32::NAN, f32::INFINITY] {
            assert!(PhysicalTractResponse::new(hz, 1.0).is_err());
        }
        assert!(PhysicalTractResponse::new(500.0, 2.1).is_err());
        let probe = PhysicalTractResponse::new(500.0, 1.0).unwrap();
        let mut areas = [100.0; LENGTH];
        assert!(probe.evaluate(&areas, -1.0).is_err());
        areas[13] = f32::NAN;
        assert!(probe.evaluate(&areas, 0.0).is_err());
        areas[13] = 2500.0;
        assert!(probe.evaluate(&areas, 0.0).unwrap().value.is_finite());
    }
}

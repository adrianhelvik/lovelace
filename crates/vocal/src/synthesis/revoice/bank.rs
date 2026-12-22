//! Generate synthetic reference postures with the same physical instrument
//! that will render the tracked commands. Store only measured spectra and levels.

use std::{array, f64::consts::TAU, sync::Arc};

use crate::synthesis::{PhysicalProfile, PHYSICAL_WAVEGUIDE_SECTIONS};
use rustfft::{num_complex::Complex64, Fft, FftPlanner};

use super::{
    controls::{decode, Row, PITCH},
    AudioHop, Renderer, HOP, RATE, RESPONSE,
};

pub(super) const ORAL: usize = PHYSICAL_WAVEGUIDE_SECTIONS;
pub(super) const VELUM: usize = ORAL;
pub(super) const PRESSURE: usize = ORAL + 1;
pub(super) const ADDUCTION: usize = ORAL + 2;
pub(super) const JET_POSITION: usize = 33;
pub(super) const JET_STRENGTH: usize = 34;
pub(super) const JET_SECTION: usize = 37;
pub(super) const JET_RELEASE: usize = 38;

const TONGUE_POSITIONS: [f64; 5] = [0.24, 0.43, 0.61, 0.79, 0.91];
const JAW_SCALES: [f64; 2] = [0.76, 1.17];
const TONGUE_DEPTHS: [f64; 3] = [0.62, 1.17, 1.88];
const LIP_ROUNDINGS: [f64; 2] = [0.0, 1.02];
const NASAL_CLOSURES: [f64; 3] = [0.56, 0.81, 1.0];
const NASAL_AREAS: [f32; 3] = [40.0, 105.0, 205.0];
const NASAL_SCALES: [f64; 2] = [0.84, 1.14];
const JET_SECTIONS: [usize; 7] = [11, 14, 16, 18, 19, 20, 21];
const JET_DEPTHS: [f64; 3] = [2.25, 3.7, 5.1];

pub(super) const VOWELS: usize = 1
    + TONGUE_POSITIONS.len() * JAW_SCALES.len() * TONGUE_DEPTHS.len() * LIP_ROUNDINGS.len()
    + NASAL_CLOSURES.len() * NASAL_AREAS.len() * NASAL_SCALES.len();
pub(super) const NOISE: usize = JET_SECTIONS.len() * JET_DEPTHS.len() + 1;
pub(super) const FRAME: usize = 28 * RATE / 1000;
const BANDS: usize = 31;
const FIRST_PITCH_HZ: f64 = 72.0;
const LAST_PITCH_HZ: f64 = 680.0;
const PITCHES: usize = 15;
const FFT: usize = 1024;
const PROBE: usize = 26 * HOP;
const MS: usize = RATE / 1000;

pub(super) type Energy = [f64; BANDS];
type Shape = [f64; ORAL];

/// Spectral shape in dB relative to total band power.
pub(super) fn shape(power: Energy) -> Energy {
    let total = power.iter().sum::<f64>();
    power.map(|p| 10. * (p / total + 1e-6).log10())
}

fn position(i: usize) -> f64 {
    i as f64 / (ORAL - 1) as f64
}

fn hump(x: f64, center: f64, width: f64) -> f64 {
    (-0.5 * ((x - center) / width).powi(2)).exp()
}

/// Neutral cross-sectional areas in mm², from glottis to lips.
fn neutral() -> Shape {
    let knots = [
        (0., 48.),
        (0.12, 110.),
        (0.35, 205.),
        (0.57, 250.),
        (0.77, 240.),
        (0.91, 210.),
        (1., 165.),
    ];
    array::from_fn(|i| {
        let x = position(i);
        let k = knots.partition_point(|(t, _)| *t < x).max(1);
        let (left, a) = knots[k - 1];
        let (right, b) = knots[k];
        a + (b - a) * (x - left) / (right - left)
    })
}

fn voiced(area: Shape, velum: f32) -> Row {
    let mut row = [0.; 39];
    row[..ORAL].copy_from_slice(&area.map(|a| a as f32));
    row[ORAL..].copy_from_slice(&[
        velum, 965., 0.935, 180., // Velum mm², driving Pa, adduction and target Hz.
        0.03, 0.06, 0.015, 0.028, 0.22, // Tension, weight, aspiration, leakage and spread.
        0.8, 0.12, // Fold and jet gains.
        19., 0., 0.32, 0.4, 20.,
        0., // Obstacle, strength, eddy, edge, constriction and release.
    ]);
    row
}

fn vowels() -> [Row; VOWELS] {
    let rest = neutral();
    let mut rows = [voiced(rest, 0.); VOWELS];
    let mut next = 1;
    // Work in log area. A tongue constriction redistributes space toward
    // the throat while jaw and lip shape vary independently.
    for place in TONGUE_POSITIONS {
        for jaw in JAW_SCALES {
            for depth in TONGUE_DEPTHS {
                for rounding in LIP_ROUNDINGS {
                    let area = array::from_fn(|i| {
                        let x = position(i);
                        let delta = jaw.ln() * hump(x, 0.69, 0.45) - depth * hump(x, place, 0.145)
                            + 0.47 * depth * hump(x, place - 0.26, 0.17)
                            - rounding * hump(x, 1.04, 0.115);
                        rest[i] * delta.exp()
                    });
                    rows[next] = voiced(area, 0.);
                    next += 1;
                }
            }
        }
    }
    // Open the nasal port while narrowing the oral path at three places.
    for place in NASAL_CLOSURES {
        for port in NASAL_AREAS {
            for size in NASAL_SCALES {
                let area = array::from_fn(|i| {
                    rest[i] * size * (-6.25 * hump(position(i), place, 0.085)).exp()
                });
                rows[next] = voiced(area, port);
                next += 1;
            }
        }
    }
    rows
}

fn jets() -> [Row; NOISE] {
    let rest = neutral();
    let mut air = voiced(rest, 0.);
    air[PRESSURE..PITCH].copy_from_slice(&[790., 0.13]);
    air[28..33].copy_from_slice(&[0.92, 0.64, 0.42, 1.8, 0.14]);
    let mut rows = [air; NOISE];
    let mut next = 0;
    // A narrow constriction followed by a jet obstacle samples noise
    // color along the tongue, teeth and lips. Leave a diffuse breath last.
    for section in JET_SECTIONS {
        for depth in JET_DEPTHS {
            let area = array::from_fn(|i| {
                rest[i] * (-depth * hump(position(i), position(section), 0.052)).exp()
            });
            let mut row = voiced(area, 0.);
            row[PRESSURE..PITCH].copy_from_slice(&[820., 0.09]);
            let section = section as f32;
            row[28..].copy_from_slice(&[
                0.18,
                0.16,
                0.22,
                0.23,
                1.8,
                (section + 0.55).min(21.),
                0.85,
                0.5,
                0.58,
                section,
                0.,
            ]);
            rows[next] = row;
            next += 1;
        }
    }
    rows
}

pub(super) struct Analysis {
    fft: Arc<dyn Fft<f64>>,
    values: Box<[Complex64]>,
    scratch: Box<[Complex64]>,
    window: [f64; FRAME],
    filters: [Box<[f64]>; BANDS],
    pub(super) centers: Energy,
}

impl Analysis {
    pub(super) fn new() -> Self {
        let fft = FftPlanner::new().plan_fft_forward(FFT);
        let centers =
            array::from_fn(|i| 150. * (10_000. / 150_f64).powf(i as f64 / (BANDS - 1) as f64));
        let filters = centers.map(|center| {
            let width = 80_f64.hypot(0.11 * center);
            let mut weights: Vec<_> = (0..=FFT / 2)
                .map(|k| hump(k as f64 * RATE as f64 / FFT as f64, center, width))
                .collect();
            let total: f64 = weights.iter().sum();
            weights.iter_mut().for_each(|x| *x /= total);
            weights.into_boxed_slice()
        });
        Self {
            values: vec![Complex64::default(); FFT].into_boxed_slice(),
            scratch: vec![Complex64::default(); fft.get_inplace_scratch_len()].into_boxed_slice(),
            window: array::from_fn(|i| 0.5 - 0.5 * (TAU * i as f64 / (FRAME - 1) as f64).cos()),
            filters,
            centers,
            fft,
        }
    }

    // Log-spaced band powers on a 28 ms Hann window. Keeping the powers
    // linear here allows interpolation at a measured pitch.
    pub(super) fn measure(&mut self, frame: &[f32; FRAME]) -> Energy {
        for (bin, (sample, weight)) in self.values.iter_mut().zip(frame.iter().zip(self.window)) {
            *bin = Complex64::new(f64::from(*sample) * weight, 0.);
        }
        self.values[FRAME..].fill(Complex64::default());
        self.fft
            .process_with_scratch(&mut self.values, &mut self.scratch);
        let power: [f64; FFT / 2 + 1] = array::from_fn(|i| self.values[i].norm_sqr());
        array::from_fn(|i| {
            self.filters[i]
                .iter()
                .zip(&power)
                .map(|(a, b)| a * b)
                .sum::<f64>()
                .max(1e-10)
        })
    }
}

/// A two-pole 55 Hz Butterworth high pass for measuring activity.
pub(super) struct Rumble {
    state: [f64; 2],
    gain: f64,
    feedback: [f64; 2],
}

impl Default for Rumble {
    fn default() -> Self {
        let t = (std::f64::consts::PI * 55. / RATE as f64).tan();
        let d = std::f64::consts::SQRT_2 * t;
        let gain = (1. + d + t * t).recip();
        Self {
            state: [0.0; 2],
            gain,
            feedback: [2. * (t * t - 1.) * gain, (1. - d + t * t) * gain],
        }
    }
}

impl Rumble {
    pub(super) fn power(&mut self, input: f32) -> f64 {
        let x = self.gain * f64::from(input);
        let y = self.state[0] + x;
        self.state[0] = self.state[1] - 2. * x - self.feedback[0] * y;
        self.state[1] = x - self.feedback[1] * y;
        y * y
    }
}

/// Integrate level on a 1 ms clock. Reflect whole energy frames at the
/// beginning and pad a partial last frame with zero samples.
pub(super) fn level(center: usize, length: usize, sigma: f64, power: impl Fn(usize) -> f64) -> f64 {
    let blocks = length.div_ceil(MS) as isize;
    let radius = (4. * sigma).round() as isize;
    let mut sum = 0.;
    let mut total = 0.;
    for offset in -radius..=radius {
        let raw = (center / MS) as isize + offset;
        let j = if raw < 0 {
            -1 - raw
        } else if raw >= blocks {
            2 * blocks - 1 - raw
        } else {
            raw
        };
        let left = j as usize * MS;
        let range = left.saturating_sub(MS / 2)..length.min(left + MS / 2);
        let weight = hump(offset as f64, 0., sigma);
        sum += weight * range.map(&power).sum::<f64>();
        total += weight;
    }
    10. * (sum / (total * MS as f64) + 1e-9).log10()
}

#[derive(Clone, Copy)]
pub(super) struct Measurement {
    pub(super) energy: Energy,
    pub(super) db: f64,
}

pub(super) struct AspiratedMeasurement {
    pub(super) spectrum: Energy,
    pub(super) db: f64,
}

pub(super) type Aspiration = [AspiratedMeasurement; VOWELS];

fn probe(
    row: &Row,
    profile: Option<PhysicalProfile>,
    analyzer: &mut Analysis,
) -> Result<Measurement, String> {
    let mut renderer = Renderer::primed(profile)?;
    let mut raw: [AudioHop; PROBE / HOP + 1] = [[0.; HOP]; PROBE / HOP + 1];
    for hop in &mut raw {
        renderer
            .set_target(decode(row))
            .map_err(|e| e.to_string())?;
        renderer.render(hop);
    }
    let wave = &raw.as_flattened()[RESPONSE..RESPONSE + PROBE];
    let mut filter = Rumble::default();
    let power: Vec<f64> = wave.iter().map(|x| filter.power(*x)).collect();
    let mut levels = Vec::new();
    let mut energy = [0.; BANDS];
    // Sample several different phases after the probe has settled.
    for i in (PROBE / 2..PROBE - FRAME / 2).step_by(65) {
        let grain = wave[i - FRAME / 2..i + FRAME / 2].try_into().unwrap();
        let spectrum = analyzer.measure(grain);
        for (sum, value) in energy.iter_mut().zip(spectrum) {
            *sum += value;
        }
        levels.push(level(i, PROBE, 5., |index| power[index]));
    }
    levels.sort_unstable_by(f64::total_cmp);
    let db = (levels[(levels.len() - 1) / 2] + levels[levels.len() / 2]) * 0.5;
    Ok(Measurement {
        energy: energy.map(|x| x / levels.len() as f64),
        db,
    })
}

/// Keep a small table of band energies. Discard sound from the probes.
pub(super) struct Bank {
    pub(super) vowels: [Row; VOWELS],
    pub(super) noise: [Row; NOISE],
    pitched: Vec<Measurement>,
    pub(super) turbulence: Vec<Measurement>,
}

impl Bank {
    pub(super) fn new(profile: Option<PhysicalProfile>) -> Result<Self, String> {
        let vowels = vowels();
        let noise = jets();
        let mut analyzer = Analysis::new();
        let mut pitched = Vec::with_capacity(PITCHES * VOWELS);
        for k in 0..PITCHES {
            let hz = FIRST_PITCH_HZ
                * (LAST_PITCH_HZ / FIRST_PITCH_HZ).powf(k as f64 / (PITCHES - 1) as f64);
            for mut row in vowels {
                row[PITCH] = hz as f32;
                pitched.push(probe(&row, profile, &mut analyzer)?);
            }
        }
        let turbulence = noise
            .iter()
            .map(|r| probe(r, profile, &mut analyzer))
            .collect::<Result<_, _>>()?;
        Ok(Self {
            vowels,
            noise,
            pitched,
            turbulence,
        })
    }

    pub(super) fn aspirated_row(&self, vowel: usize) -> Row {
        // Use the existing diffuse source at the glottis, with the oral
        // and nasal shape of this vowel. There is no local oral jet.
        let mut row = self.noise[NOISE - 1];
        row[..=VELUM].copy_from_slice(&self.vowels[vowel][..=VELUM]);
        row
    }

    pub(super) fn measure_aspiration(
        &self,
        profile: Option<PhysicalProfile>,
    ) -> Result<Aspiration, String> {
        let mut analysis = Analysis::new();
        let measurements = (0..VOWELS)
            .map(|i| {
                let measurement = probe(&self.aspirated_row(i), profile, &mut analysis)?;
                Ok(AspiratedMeasurement {
                    spectrum: shape(measurement.energy),
                    db: measurement.db,
                })
            })
            .collect::<Result<Vec<_>, String>>()?;
        Ok(measurements
            .try_into()
            .unwrap_or_else(|_| unreachable!("one measurement per posture")))
    }

    #[cfg(test)]
    pub(super) fn test_postures() -> Self {
        let measurement = Measurement {
            energy: [1.0; BANDS],
            db: -24.0,
        };
        Self {
            vowels: vowels(),
            noise: jets(),
            pitched: vec![measurement; PITCHES * VOWELS],
            turbulence: vec![measurement; NOISE],
        }
    }

    pub(super) fn interpolate(&self, hz: f64) -> impl Fn(usize) -> Measurement + '_ {
        let hz = hz.clamp(FIRST_PITCH_HZ, LAST_PITCH_HZ);
        let pointer = (hz / FIRST_PITCH_HZ).ln() / (LAST_PITCH_HZ / FIRST_PITCH_HZ).ln()
            * (PITCHES - 1) as f64;
        let lo = (pointer as usize).min(PITCHES - 2);
        let t = pointer - lo as f64;
        move |i| {
            let a = self.pitched[lo * VOWELS + i];
            let b = self.pitched[(lo + 1) * VOWELS + i];
            Measurement {
                energy: array::from_fn(|j| a.energy[j] + t * (b.energy[j] - a.energy[j])),
                db: a.db + t * (b.db - a.db),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aspiration_keeps_posture_and_uses_the_diffuse_source() {
        let bank = Bank::test_postures();
        for (i, vowel) in bank.vowels.iter().enumerate() {
            let aspirated = bank.aspirated_row(i);
            assert_eq!(aspirated[..=VELUM], vowel[..=VELUM]);
            assert_eq!(aspirated[PRESSURE..], bank.noise[NOISE - 1][PRESSURE..]);
            assert_eq!(aspirated[JET_STRENGTH], 0.0);
            assert!(aspirated[ADDUCTION] < vowel[ADDUCTION]);
        }
    }

    #[test]
    fn generated_rows_cover_the_probe_families_with_valid_geometry() {
        let vowels = vowels();
        let jets = jets();
        assert_eq!(vowels.len(), 79);
        assert_eq!(jets.len(), 22);
        assert_eq!(vowels.iter().filter(|row| row[VELUM] > 0.0).count(), 18);
        for (group, section) in jets[..NOISE - 1]
            .as_chunks::<{ JET_DEPTHS.len() }>()
            .0
            .iter()
            .zip(JET_SECTIONS)
        {
            assert!(group.iter().all(|row| row[JET_SECTION] == section as f32));
            assert!(group
                .windows(2)
                .all(|pair| pair[1][section] < pair[0][section]));
        }
        assert_eq!(jets[NOISE - 1][JET_STRENGTH], 0.0);
        for row in vowels.iter().chain(&jets) {
            assert!(row.iter().all(|x| x.is_finite()));
            assert!(row[..ORAL]
                .iter()
                .all(|area| *area > 0.0 && *area <= 2500.0));
            assert!((0.0..=400.0).contains(&row[VELUM]));
        }
    }
}

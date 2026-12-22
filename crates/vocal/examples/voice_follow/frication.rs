//! Convert short unvoiced acoustic observations into physical gestures.

use std::sync::Arc;

use lovelace_vocal::synthesis::PhysicalJet;
use rustfft::{num_complex::Complex32, Fft, FftPlanner};

use super::{PhysicalControls, PhysicalVoice, HOP};

const SIZE: usize = 512;
const ANALYSIS: usize = 2 * HOP;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Gesture {
    Alveolar,
    Postalveolar,
    Dental,
    Labiodental,
    Glottal,
}

impl Gesture {
    fn obstruction(self) -> Option<(PhysicalJet, f32, f32, f32)> {
        match self {
            Self::Alveolar => Some((PhysicalJet::Alveolar, 0.89, 2.89, 0.064)),
            Self::Postalveolar => Some((PhysicalJet::Postalveolar, 0.815, 5.11, 0.075)),
            Self::Dental => Some((PhysicalJet::Dental, 0.95, 5.52, 0.054)),
            Self::Labiodental => Some((PhysicalJet::Labiodental, 0.985, 4.84, 0.060)),
            Self::Glottal => None,
        }
    }

    fn efficiency(self) -> f32 {
        // These relative gains fit noise levels against voiced material.
        match self {
            Self::Alveolar => 7.1,
            Self::Postalveolar => 0.96,
            Self::Dental => 2.1,
            Self::Labiodental => 1.4,
            Self::Glottal => 0.75,
        }
    }
}

pub(super) struct Frication {
    spectrum: Arc<dyn Fft<f32>>,
    scratch: Box<[Complex32]>,
    level: f32,
    pulse: f32,
    state: Option<Gesture>,
    memory: [f32; ANALYSIS],
    window: [f32; ANALYSIS],
    envelope: f32,
    radiation_gain: f32,
}

impl Frication {
    pub(super) fn new() -> Self {
        let spectrum = FftPlanner::new().plan_fft_forward(SIZE);
        let scratch =
            vec![Complex32::default(); spectrum.get_inplace_scratch_len()].into_boxed_slice();
        Self {
            spectrum,
            scratch,
            level: 0.0,
            pulse: 0.0,
            state: None,
            memory: [0.0; ANALYSIS],
            window: std::array::from_fn(|i| {
                (std::f32::consts::PI * i as f32 / ANALYSIS as f32)
                    .sin()
                    .powi(2)
            }),
            envelope: 0.0,
            radiation_gain: 1.0,
        }
    }

    pub(super) fn analyze(&mut self, samples: &[f32; HOP], voiced: bool) {
        self.memory.copy_within(HOP.., 0);
        self.memory[HOP..].copy_from_slice(samples);
        let mean = self.memory.iter().sum::<f32>() / ANALYSIS as f32;
        let rms =
            (self.memory.iter().map(|x| (x - mean).powi(2)).sum::<f32>() / ANALYSIS as f32).sqrt();
        let previous = self.level;
        self.level += 0.44 * (rms - self.level);
        if voiced || rms < 0.0028 {
            if voiced && self.state.is_some() {
                self.envelope = 0.0;
            }
            self.state = None;
            return;
        }

        let mut frame = [Complex32::default(); SIZE];
        for (to, (&sample, &weight)) in frame.iter_mut().zip(self.memory.iter().zip(&self.window)) {
            to.re = (sample - mean) * weight;
        }
        self.spectrum
            .process_with_scratch(&mut frame, &mut self.scratch);
        let mut powers = [0.0; 5];
        let mut center = 0.0;
        let mut peak = 0.0;
        for (i, energy) in frame[5..SIZE / 2].iter().copied().enumerate() {
            let frequency = (i + 5) as f32 * 24_000.0 / SIZE as f32;
            let power = energy.norm_sqr();
            let band = if frequency < 1300.0 {
                0
            } else if frequency < 2600.0 {
                1
            } else if frequency < 4700.0 {
                2
            } else if frequency < 7200.0 {
                3
            } else {
                4
            };
            powers[band] += power;
            center += power * frequency;
            peak = f32::max(peak, power);
        }
        let total = powers.iter().sum::<f32>().max(1e-12);
        let center = center / total;
        let high = (powers[3] + powers[4]) / total;
        let sibilance = (powers[2] + powers[3] + powers[4]) / total;
        let concentrated = peak / total;
        let tilt = powers[0] / total;
        if concentrated > 0.28 || (tilt > 0.82 && sibilance < 0.08) {
            // A vowel onset can precede the periodicity estimate.
            self.state = None;
            return;
        }

        let selected = if high > 0.64 && center > 5250.0 {
            Gesture::Alveolar
        } else if sibilance > 0.71 && center > 3150.0 && rms > 0.010 {
            Gesture::Postalveolar
        } else if center < 2900.0 && high < 0.23 {
            Gesture::Glottal
        } else if tilt > 0.30 || center > 4300.0 && rms < 0.015 {
            Gesture::Labiodental
        } else {
            Gesture::Dental
        };
        self.state = Some(selected);
        self.pulse = ((rms - previous) * 9.0).clamp(0.0, 1.0);
    }

    pub(super) fn target(&self, previous: PhysicalControls) -> Option<PhysicalControls> {
        let state = self.state?;
        let amplitude = (self.level / 0.095).sqrt().clamp(0.0, 1.3);
        let mut drive = PhysicalControls {
            pressure_pa: 340.0 + 690.0 * amplitude + 110.0 * self.pulse,
            adduction: 0.16,
            weight: -0.30,
            velum_area_mm2: 0.0,
            aspiration: 0.0,
            ..previous
        };
        if let Some((_, place, aperture, spread)) = state.obstruction() {
            for (i, area) in drive.oral_areas_mm2.iter_mut().enumerate() {
                let x = i as f32 / 11.0;
                let w = (-0.5 * ((x - place) / spread).powi(2)).exp();
                *area = ((*area).ln() * (1.0 - w) + aperture.ln() * w).exp();
            }
            // Make the closest control point reach the contact aperture.
            let closest = (place * 11.0).round() as usize;
            drive.oral_areas_mm2[closest] = aperture;
            if state == Gesture::Postalveolar {
                drive.oral_areas_mm2[11] *= 0.58;
            }
        } else {
            drive.aspiration = (0.075 + 0.34 * amplitude).min(0.68);
        }
        Some(drive)
    }

    pub(super) fn obstacle(&self) -> Option<PhysicalJet> {
        self.state
            .and_then(Gesture::obstruction)
            .map(|(jet, _, _, _)| jet)
    }

    pub(super) fn render(&mut self, voice: &mut PhysicalVoice, output: &mut [f32]) {
        let mut sources = [[0.0; 2]; HOP];
        voice.render_sources(&mut sources[..output.len()]);
        let goal = self
            .state
            .map_or(0.0, |_| (self.level / 0.052).powf(0.68).clamp(0.12, 1.65));
        let efficiency = self.state.map_or(self.radiation_gain, Gesture::efficiency);
        for (sample, [larynx, jet]) in output.iter_mut().zip(sources) {
            self.envelope += 0.013 * (goal - self.envelope);
            self.radiation_gain += 0.031 * (efficiency - self.radiation_gain);
            let breath = if self.state == Some(Gesture::Glottal) {
                larynx * 0.7
            } else {
                0.0
            };
            *sample = (0.95 * self.radiation_gain * (jet + breath) * self.envelope).tanh();
        }
    }

    pub(super) fn active(&self) -> bool {
        self.state.is_some() || self.envelope > 0.015
    }
}

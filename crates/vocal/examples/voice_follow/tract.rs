//! The acoustic observations choose mixtures of canonical tract postures.
//! Template spectra come entirely from the pressure-driven instrument.

use super::{duct::Duct, pitch, project, PhysicalControls, PhysicalVoice, Voice, HISTORY};

const VOWELS: [char; 16] = [
    'i', 'ɪ', 'e', 'ɛ', 'æ', 'a', 'ɑ', 'ɒ', 'ɔ', 'o', 'ʊ', 'u', 'ʌ', 'ə', 'ɜ', 'ɚ',
];
const WINDOW: usize = 320;
const HARMONICS: usize = 48;
const PITCHES: usize = 46;
const VARIANTS: usize = 3;
const BASE_NOTE: f32 = 34.0;
const RATE: f32 = 8000.0;
const UPDATE_HOPS: usize = 2;
type Spectrum = [f32; HARMONICS];
type PitchTemplates = [[Spectrum; VARIANTS]; VOWELS.len()];

fn spectrum(samples: &[f32], weights: &[f32], hz: f32) -> Spectrum {
    std::array::from_fn(|i| {
        let frequency = (i + 1) as f32 * hz;
        if frequency > 3800.0 {
            return -100.0;
        }
        let coefficient = 2.0 * (std::f32::consts::TAU * frequency / RATE).cos();
        let mut last = 0.0;
        let mut previous = 0.0;
        for (&sample, &weight) in samples.iter().zip(weights) {
            let next = sample * weight + coefficient * last - previous;
            previous = last;
            last = next;
        }
        let power = last * last + previous * previous - coefficient * last * previous;
        10.0 * power.max(1e-10).log10()
    })
}

fn distance(input: &Spectrum, model: &Spectrum, hz: f32, tilt_penalty: f32) -> f32 {
    // Eliminate overall level and allow a bounded shift in the source tilt.
    // A different singing effort can redistribute energy between harmonics
    // even when the tongue and lips stay in the same place.
    let mut total = 0.0;
    let mut bias = 0.0;
    let mut tilt = 0.0;
    let mut xx = 0.0;
    let mut x = 0.0;
    let mut variance = 0.0;
    let peak = input.iter().copied().fold(-100.0, f32::max);
    for (h, (&actual, &predicted)) in input.iter().zip(model).enumerate() {
        let frequency = (h + 1) as f32 * hz;
        if frequency > 3300.0 {
            break;
        }
        let salience = ((actual - peak + 48.0) / 37.0).clamp(0.1, 1.0);
        let weight = salience * if h == 0 { 0.67 } else { 1.0 };
        let register = (frequency / 950.0).log2();
        let diff = (actual - predicted).clamp(-60.0, 60.0);
        total += weight;
        bias += weight * diff;
        tilt += weight * diff * register;
        x += weight * register;
        xx += weight * register * register;
        variance += weight * diff * diff;
    }
    let mean = bias / total;
    let covariance = tilt - x * mean;
    let register_variance = (xx - x * x / total).max(0.0);
    let slope = (covariance / (register_variance + total * tilt_penalty)).clamp(-8.0, 8.0);
    ((variance - bias * mean - 2.0 * slope * covariance
        + slope * slope * (register_variance + total * tilt_penalty))
        / total)
        .max(0.0)
}

pub(super) struct Estimate {
    pub areas: [f32; 12],
    pub velum_mm2: f32,
    pub effort: f32,
}

#[cfg_attr(test, derive(Clone))]
pub(super) struct Tract {
    templates: Box<[PitchTemplates]>,
    areas: [[f32; 12]; VOWELS.len()],
    window: [f32; WINDOW],
    samples: [f32; WINDOW],
    update: usize,
    #[cfg(test)]
    best: usize,
}

impl Tract {
    pub(super) fn new(config: &Voice, voice: &PhysicalVoice) -> Self {
        let window = std::array::from_fn(|i| {
            (std::f32::consts::PI * i as f32 / WINDOW as f32)
                .sin()
                .powi(2)
        });
        let mut templates = Vec::with_capacity(PITCHES);
        let controls = VOWELS.map(|ipa| voice.vowel(ipa).unwrap());
        for index in 0..PITCHES {
            let hz = 440.0 * ((BASE_NOTE + index as f32 - 69.0) / 12.0).exp2();
            templates.push(controls.map(|control| {
                std::array::from_fn(|variant| {
                    let mut voice = PhysicalVoice::new(config).expect("validated physical voice");
                    let effort = variant as f32 * 0.5;
                    let target = PhysicalControls {
                        pitch_hz: hz,
                        pressure_pa: 640.0 + 600.0 * effort,
                        adduction: 0.85 + 0.09 * effort,
                        weight: -0.27 + 0.45 * effort,
                        ..control
                    };
                    voice.set_target(target, 120).unwrap();
                    // Let the folds settle before measuring the last 40 ms.
                    let mut buffer = [0.0; 2880];
                    voice.render(&mut buffer);
                    let mut samples = [0.0; WINDOW];
                    let mut low_pass = 0.0;
                    for (out, group) in samples.iter_mut().zip(buffer[1920..].as_chunks::<3>().0) {
                        for &value in group {
                            low_pass += 0.54 * (value - low_pass);
                        }
                        *out = low_pass;
                    }
                    let recent = samples[WINDOW - HISTORY..].try_into().unwrap();
                    let measured = pitch(recent).map_or(hz, |p| p.frequency);
                    let frequency = if (0.92..1.08).contains(&(measured / hz)) {
                        measured
                    } else {
                        hz
                    };
                    spectrum(&samples, &window, frequency)
                })
            }));
        }
        Self {
            templates: templates.into_boxed_slice(),
            areas: controls.map(|control| control.oral_areas_mm2),
            window,
            samples: [0.0; WINDOW],
            update: 0,
            #[cfg(test)]
            best: VOWELS.iter().position(|v| *v == 'ɑ').unwrap(),
        }
    }

    pub(super) fn push(&mut self, samples: &[f32]) {
        self.samples.copy_within(samples.len().., 0);
        self.samples[WINDOW - samples.len()..].copy_from_slice(samples);
        self.update = (self.update + 1).min(UPDATE_HOPS);
    }

    pub(super) fn infer(&mut self, hz: f32, quiet: bool, refine: bool) -> Option<Estimate> {
        if self.update < UPDATE_HOPS {
            return None;
        }
        self.update = 0;
        let note = 69.0 + 12.0 * (hz / 440.0).log2();
        let key = (note - BASE_NOTE).clamp(0.0, (PITCHES - 1) as f32);
        let low = key.floor() as usize;
        let high = (low + 1).min(PITCHES - 1);
        let fraction = key.fract();
        let input = if refine && hz > 128.0 {
            const SHORT: usize = 224;
            let window: [f32; SHORT] = std::array::from_fn(|i| {
                (std::f32::consts::PI * i as f32 / SHORT as f32)
                    .sin()
                    .powi(2)
            });
            spectrum(&self.samples[WINDOW - SHORT..], &window, hz)
        } else {
            spectrum(&self.samples, &self.window, hz)
        };
        let candidate = |vowel: usize, variant: usize| {
            let lo = &self.templates[low][vowel][variant];
            let hi = &self.templates[high][vowel][variant];
            std::array::from_fn(|i| lo[i] + (hi[i] - lo[i]) * fraction)
        };
        let selected: [(f32, usize); VOWELS.len()] = std::array::from_fn(|vowel| {
            (0..VARIANTS)
                .map(|variant| {
                    (
                        distance(&input, &candidate(vowel, variant), hz, 0.32),
                        variant,
                    )
                })
                .min_by(|a, b| a.0.total_cmp(&b.0))
                .unwrap()
        });
        let errors = selected.map(|entry| entry.0);
        let minimum = errors
            .iter()
            .enumerate()
            .min_by(|(_, a), (_, b)| a.total_cmp(b))
            .unwrap();
        let error = *minimum.1;
        // Blend nearby areas in log space so ambiguous vowels do not cause
        // jumps between two very different articulator positions.
        let weights = errors.map(|cost| (-(cost - error) / 7.0).exp());
        let total = weights.iter().sum::<f32>();
        #[cfg(test)]
        {
            self.best = minimum.0;
        }
        if quiet && error > 115.0 {
            return None;
        }
        let areas = std::array::from_fn(|section| {
            (weights
                .iter()
                .zip(&self.areas)
                .map(|(weight, areas)| weight * areas[section].ln())
                .sum::<f32>()
                / total)
                .exp()
        });
        if !refine {
            return Some(Estimate {
                areas,
                velum_mm2: 0.0,
                effort: 0.5,
            });
        }

        // Preserve the source measured in the nearest template and predict
        // what its spectrum would do with the blended tract.
        let vowel = minimum.0;
        let source = Duct::new(&self.areas[vowel]);
        let blended = Duct::new(&areas);
        let mut expected = candidate(vowel, selected[vowel].1);
        let frequency = |index| (index + 1) as f32 * hz;
        let closed: Spectrum = std::array::from_fn(|i| {
            let f = frequency(i);
            if f <= 3400.0 {
                blended.value(f)
            } else {
                0.0
            }
        });
        for (i, level) in expected.iter_mut().enumerate() {
            let f = frequency(i);
            if f < 3400.0 {
                *level += (closed[i] - source.value(f)).clamp(-12.0, 12.0);
            }
        }

        let mut best = (distance(&input, &expected, hz, 0.32), 0.0, expected);
        for opening in [0.035, 0.095, 0.21, 0.39] {
            let nasal = Duct::new(&areas).with_port(opening);
            let predicted = std::array::from_fn(|i| {
                let f = frequency(i);
                expected[i]
                    + if f <= 3300.0 {
                        nasal.value(f) - closed[i]
                    } else {
                        0.0
                    }
            });
            let score = distance(&input, &predicted, hz, 0.32) + 2.5 * opening + 0.8;
            if score < best.0 {
                best = (score, opening, predicted);
            }
        }

        let effort = selected
            .iter()
            .zip(weights)
            .map(|(entry, weight)| 0.5 * entry.1 as f32 * weight)
            .sum::<f32>()
            / total;
        let opening = best.1 * 100.0;
        Some(Estimate {
            areas: project::refine(&input, &best.2, areas, hz, 27.0, 0.58, opening * 0.01),
            velum_mm2: opening,
            effort,
        })
    }

    #[cfg(test)]
    pub(super) fn best(&self) -> char {
        VOWELS[self.best]
    }
}

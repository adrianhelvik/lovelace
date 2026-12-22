//! Turbulence radiated at the constriction during frication or stop release.

use super::{mix, resonance, smooth, Articulation, Resonator, Time, RATE};

impl Articulation {
    /// Balance the radiated jet with the vowel. A short release can be
    /// quite loud at the constriction but weak in the far field.
    pub(super) fn radiation(&self, singing: f32) -> f32 {
        match self.symbol {
            'p' | 'k' if self.opens_into_next() => 0.45,
            'p' | 'k' => 0.51,
            't' if self.next == 'h' => 0.72,
            't' => 0.85,
            'd' | 'ɡ' | 'b' => 0.63,
            's' | 'z' => 1.02,
            'f' | 'θ' | 'ð' => 1.53,
            'ʃ' | 'ʒ' => mix(1.18, 1.46, singing),
            _ => mix(1.18, 1.0, singing),
        }
    }

    /// Seconds from the oral release to the end of the phone, or zero for a
    /// phone without an occlusion. The glottal source uses the same release.
    pub(super) fn release(&self) -> f32 {
        let (length, fraction) = match self.symbol {
            'p' => (0.028_f32, 0.56),
            't' => (0.049, 0.73),
            'k' => (0.045, 0.70),
            'b' => (0.012, 0.42),
            'd' => (0.015, 0.45),
            'ɡ' => (0.018, 0.48),
            'ʧ' => (0.057, 0.69),
            'ʤ' => (0.046, 0.65),
            _ => return 0.0,
        };
        let length = if self.next == 'h' && matches!(self.symbol, 't' | 'k' | 'p') {
            length.min(0.022)
        } else if self.previous == 's' && matches!(self.symbol, 'p' | 't' | 'k') {
            length * 0.43
        } else if matches!(self.symbol, 'ʧ' | 'ʤ') || self.opens_into_next() {
            length
        } else if self.next == ' ' {
            length.min(0.021)
        } else {
            length.min(0.030)
        };
        length.min(fraction * self.duration)
    }

    pub(super) fn opens_into_next(&self) -> bool {
        matches!(self.next, 'ɹ' | 'l' | 'w' | 'j') || super::vowel_formants(self.next).is_some()
    }
}

pub(super) struct Turbulence {
    bands: [Band; 2],
    contour: Contour,
    release: f32,
    strength: f32,
    cavity_motion: f32,
    rounded_entry: bool,
    rounded_exit: bool,
    pressure: f32,
    previous_noise: f32,
}

impl Turbulence {
    pub(super) fn new(phone: &Articulation, scale: f32, sibilance: f32) -> Option<Self> {
        let scale = scale.sqrt();
        let (body, edge, contour, strength, cavity_motion) = match phone.symbol {
            'f' | 'v' => (
                (3330.0, 2930.0, 0.029),
                (7650.0, 5180.0, 0.052),
                Contour::Fricative(0.28),
                if phone.symbol == 'v' { 0.94 } else { 1.0 },
                0.16,
            ),
            'θ' | 'ð' => (
                (2440.0, 2500.0, 0.024),
                (6580.0, 4110.0, 0.043),
                Contour::Fricative(0.36),
                if phone.symbol == 'ð' { 0.83 } else { 1.0 },
                0.24,
            ),
            's' | 'z' => (
                (5500.0, 1760.0, 0.028),
                (7990.0, 2860.0, 0.316),
                Contour::Fricative(0.74),
                if phone.symbol == 'z' { 0.69 } else { 1.0 },
                0.81,
            ),
            'ʃ' | 'ʒ' | 'ʧ' | 'ʤ' => (
                (3630.0, 1690.0, 0.215),
                (6270.0, 2690.0, 0.117),
                if matches!(phone.symbol, 'ʧ' | 'ʤ') {
                    Contour::Affricate
                } else {
                    Contour::Fricative(0.32)
                },
                if matches!(phone.symbol, 'ʒ' | 'ʤ') {
                    0.72
                } else {
                    1.0
                },
                0.43,
            ),
            'p' | 'b' => (
                (970.0, 2310.0, 0.49),
                (3880.0, 6520.0, 0.145),
                Contour::Burst {
                    attack: 0.0034,
                    tail: 0.026,
                },
                1.0,
                0.31,
            ),
            't' | 'd' => {
                let palatal = matches!(phone.next, 'ɹ' | 'j');
                let (body, edge) = if palatal {
                    ((3760.0, 2640.0, 0.252), (6560.0, 3470.0, 0.321))
                } else {
                    ((5380.0, 1840.0, 0.173), (7280.0, 3110.0, 0.594))
                };
                (
                    body,
                    edge,
                    Contour::Burst {
                        attack: 0.0051,
                        tail: 0.036,
                    },
                    if phone.symbol == 'd' { 0.76 } else { 1.0 },
                    0.67,
                )
            }
            'k' | 'ɡ' => (
                (
                    1050.0 + 0.79 * phone.release_tract.frequencies[1].clamp(650.0, 2450.0),
                    960.0,
                    0.631,
                ),
                (4390.0, 2260.0, 0.202),
                Contour::Burst {
                    attack: 0.004,
                    tail: 0.035,
                },
                if phone.symbol == 'ɡ' { 0.78 } else { 1.0 },
                0.44,
            ),
            _ => return None,
        };
        let sibilant = matches!(phone.symbol, 's' | 'z' | 'ʃ' | 'ʒ' | 'ʧ' | 'ʤ');
        let rounded = |symbol| matches!(symbol, 'w' | 'u' | 'ʊ' | 'o' | 'ɔ' | 'ɒ' | 'O');
        let level = match contour {
            Contour::Burst { .. } => match (phone.symbol, phone.next, phone.opens_into_next()) {
                ('b' | 'd' | 'ɡ', _, true) => 0.60,
                ('b' | 'd' | 'ɡ', _, false) => 0.29,
                ('t', 'h', _) => 1.24,
                (_, 'h', _) => 0.50,
                ('t', _, true) => 0.62,
                ('k', _, true) => 0.68,
                (_, _, true) => 0.61,
                _ => 0.26,
            },
            _ if sibilant => 0.88 * sibilance,
            _ if phone.symbol == 'ð' => 0.21 * sibilance,
            _ => 0.47 * sibilance,
        };
        Some(Self {
            bands: [Band::new(body, scale), Band::new(edge, scale)],
            contour,
            release: phone.release(),
            strength: strength * level,
            cavity_motion,
            rounded_entry: sibilant && rounded(phone.previous),
            rounded_exit: sibilant && rounded(phone.next),
            pressure: 0.0,
            previous_noise: 0.0,
        })
    }

    pub(super) fn sample(&mut self, time: Time, white: f32) -> f32 {
        let gesture = self.contour.gesture(time, self.release);
        if gesture.flow == 0.0 {
            return 0.0;
        }

        // Larger eddies outlast a sample. A focused jet retains more
        // fine-scale turbulence and strengthens radiation at an obstacle.
        let input = mix(white, self.previous_noise, mix(0.21, 0.09, gesture.focus));
        self.previous_noise = white;
        self.pressure += (155.0 / RATE) * (white - self.pressure);
        let jet = 1.0 + (2.9 * self.pressure).clamp(-0.23, 0.23);

        let rounding = (f32::from(self.rounded_entry) * (1.0 - smooth(time.elapsed / 0.035)))
            .max(f32::from(self.rounded_exit) * (1.0 - smooth(time.remaining / 0.048)));
        let lengthening = ((1.0 - gesture.focus) * self.cavity_motion + 0.52 * rounding).min(1.0);
        let [body, edge] = &mut self.bands;
        let noise = body.sample(input, lengthening)
            + mix(0.57, 1.05, gesture.focus) * edge.sample(input, lengthening);
        gesture.flow * self.strength * jet * noise
    }
}

struct Band {
    filter: Resonator,
    shape: (f32, f32),
    lengthened: (f32, f32),
    gain: f32,
}

impl Band {
    fn new((frequency, bandwidth, gain): (f32, f32, f32), scale: f32) -> Self {
        Self {
            filter: Resonator::default(),
            shape: resonance(frequency * scale, bandwidth * scale),
            lengthened: resonance(0.79 * frequency * scale, 1.09 * bandwidth * scale),
            gain,
        }
    }

    fn sample(&mut self, input: f32, lengthening: f32) -> f32 {
        let (slope, damping) = self.shape;
        let shape = (
            mix(slope, self.lengthened.0, lengthening),
            mix(damping, self.lengthened.1, lengthening),
        );
        self.gain * self.filter.band(input, shape)
    }
}

#[derive(Default)]
struct Gesture {
    flow: f32,
    focus: f32,
}

enum Contour {
    Fricative(f32),
    Burst { attack: f32, tail: f32 },
    Affricate,
}

impl Contour {
    fn gesture(&self, time: Time, release: f32) -> Gesture {
        let since_release = release - time.remaining;
        match *self {
            Self::Fricative(settling) => {
                let duration = (time.elapsed + time.remaining).max(1.0 / RATE);
                let attack = (0.19 * duration).min(0.011);
                let fade = (0.32 * duration).min(0.020);
                let rise = smooth(time.elapsed / attack);
                let leave = smooth(time.remaining / fade);
                // The jaw continues to rise through /s/. The larger
                // front cavity of /sh/ changes less (Reidy, 2016).
                let settle = smooth(time.elapsed / (settling * duration).min(0.095));
                let constriction = smooth(time.remaining / (0.32 * duration).min(0.030));
                Gesture {
                    flow: rise * leave * mix(0.86, 1.04, settle),
                    focus: mix(0.33, 1.0, settle * constriction),
                }
            }
            Self::Burst { attack, tail } => {
                if since_release <= 0.0 {
                    return Gesture::default();
                }
                // Trapped air drives the initial jet. As the oral
                // aperture widens, pressure and high-frequency focus fall.
                let attack = attack.min(0.24 * release);
                let rise = smooth(since_release / attack);
                let pressure = (1.0 - since_release / tail.min(release)).max(0.0);
                let vented = smooth((since_release - attack) / (0.42 * release));
                Gesture {
                    flow: rise
                        * pressure.sqrt()
                        * mix(0.83, 1.0, pressure)
                        * smooth(time.remaining / 0.003),
                    focus: mix(1.0, 0.26, vented),
                }
            }
            Self::Affricate => {
                let attack = (0.18 * release).clamp(1.0 / RATE, 0.0035);
                let edge = (0.24 * release).clamp(1.0 / RATE, 0.011);
                let pressure = mix(1.18, 0.89, smooth(since_release / 0.015));
                Gesture {
                    flow: smooth(since_release / attack) * pressure * smooth(time.remaining / edge),
                    focus: smooth(time.remaining / (2.0 * edge)),
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::synthesis::tests::band_energy;

    const DURATION: f32 = 0.075;

    fn phone(symbol: char) -> Articulation {
        super::super::tests::phone('a', symbol, 'i', DURATION)
    }

    fn render(phone: &Articulation) -> Vec<f32> {
        let mut jet = Turbulence::new(phone, 1.0, 1.0).unwrap();
        let mut source = super::super::Noise::default();
        let count = (phone.duration * RATE) as usize;
        (0..count)
            .map(|sample| {
                let time = Time {
                    elapsed: sample as f32 / RATE,
                    remaining: (count - 1 - sample) as f32 / RATE,
                };
                jet.sample(time, source.sample())
            })
            .collect()
    }

    fn rms(samples: &[f32]) -> f32 {
        (samples.iter().map(|sample| sample * sample).sum::<f32>() / samples.len() as f32).sqrt()
    }

    #[test]
    fn stops_have_silent_closures_and_audible_releases() {
        for symbol in ['p', 't', 'k'] {
            let phone = phone(symbol);
            let samples = render(&phone);
            let release = ((phone.duration - 1.0 / RATE - phone.release()) * RATE) as usize;
            let burst = &samples[release..release + (0.008 * RATE) as usize];
            assert!(samples[..release].iter().all(|sample| *sample == 0.0));
            assert!(
                (0.053..0.115).contains(&rms(burst)),
                "{symbol} burst RMS {}",
                rms(burst)
            );
            assert_eq!(samples.last(), Some(&0.0));

            let cluster = super::super::tests::phone('s', symbol, 'i', DURATION);
            assert!(cluster.release() < 0.5 * phone.release());
        }
    }

    #[test]
    fn sibilants_carry_distinct_spectra_and_voiced_pairs_are_softer() {
        let alveolar = render(&phone('s'));
        let palatal = render(&phone('ʃ'));
        let ratio =
            |samples| band_energy(samples, 7100.0, 1700.0) / band_energy(samples, 3200.0, 1100.0);
        assert!(ratio(&alveolar) > 3.0);
        assert!(ratio(&palatal) < 0.45);
        assert!(rms(&render(&phone('z'))) < 0.75 * rms(&alveolar));
        assert!(rms(&render(&phone('ʒ'))) < 0.78 * rms(&palatal));
    }

    #[test]
    fn alveolar_jet_focuses_then_disperses() {
        let samples = render(&phone('s'));
        let ratio = |start, end| {
            let window = &samples[(start * RATE) as usize..(end * RATE) as usize];
            band_energy(window, 7400.0, 1700.0) / band_energy(window, 4400.0, 1400.0)
        };
        let target = ratio(0.044, 0.059);
        assert!(target > 1.3 * ratio(0.011, 0.026));
        assert!(target > 1.3 * ratio(0.059, 0.074));
    }

    #[test]
    fn rounded_vowel_lowers_the_end_of_a_sibilant() {
        let spread = render(&phone('s'));
        let rounded = render(&super::super::tests::phone('a', 's', 'u', DURATION));
        let ratio = |samples: &[f32]| {
            let tail = &samples[(0.049 * RATE) as usize..];
            band_energy(tail, 7400.0, 1700.0) / band_energy(tail, 4400.0, 1400.0)
        };
        assert!(ratio(&rounded) < 0.84 * ratio(&spread));
    }

    #[test]
    fn front_vowel_raises_the_velar_release_resonance() {
        let front = render(&phone('k'));
        let back = render(&super::super::tests::phone('a', 'k', 'u', DURATION));
        let ratio =
            |samples| band_energy(samples, 2820.0, 630.0) / band_energy(samples, 1720.0, 630.0);
        assert!(ratio(&front) > 2.0 * ratio(&back));
    }

    #[test]
    fn affricate_sustains_frication_after_its_release() {
        for symbol in ['ʧ', 'ʤ'] {
            let phone = phone(symbol);
            let samples = render(&phone);
            let release = ((phone.duration - 1.0 / RATE - phone.release()) * RATE) as usize;
            let late_frication = release + (0.025 * RATE) as usize;
            assert!(samples[..release].iter().all(|sample| *sample == 0.0));
            assert!(rms(&samples[late_frication..late_frication + 120]) > 0.021);
            assert_eq!(samples.last(), Some(&0.0));
        }
    }

    #[test]
    fn reducing_sibilance_leaves_stop_releases_alone() {
        let at = |symbol, level| {
            let mut jet = Turbulence::new(&phone(symbol), 1.0, level).unwrap();
            jet.sample(
                Time {
                    elapsed: 0.049,
                    remaining: 0.026,
                },
                0.7,
            )
        };
        assert_eq!(at('s', 0.0), 0.0);
        assert_ne!(at('s', 1.0), 0.0);
        assert_ne!(at('t', 0.0), 0.0);
        assert_eq!(at('t', 0.0), at('t', 1.0));
    }
}

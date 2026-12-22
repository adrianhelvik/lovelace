use super::{mix, smooth, Sound, Tone, FORMANTS, RATE};

#[derive(Default)]
pub(in crate::synthesis) struct Resonator {
    first: f32,
    second: f32,
}

impl Resonator {
    pub(in crate::synthesis) fn band(&mut self, input: f32, shape: (f32, f32)) -> f32 {
        self.process(input, shape).0
    }

    fn process(&mut self, input: f32, (slope, damping): (f32, f32)) -> (f32, f32) {
        // Trapezoidal state variable filter. The damping term also normalizes the
        // band output, so moving the center or bandwidth needn't change its peak.
        let band = (self.first + slope * (input - self.second)) / (1.0 + slope * (slope + damping));
        let low = self.second + slope * band;
        self.first = 2.0 * band - self.first;
        self.second = 2.0 * low - self.second;
        (damping * band, low)
    }
}

pub(in crate::synthesis) fn resonance(frequency: f32, width: f32) -> (f32, f32) {
    let frequency = frequency.clamp(70.0, 0.43 * RATE);
    (
        (std::f32::consts::PI * frequency / RATE).tan(),
        (width / frequency).clamp(0.027, 3.5),
    )
}

#[derive(Default)]
pub(super) struct Cavities {
    oral: [Resonator; FORMANTS],
    brilliance: Resonator,
    air: Resonator,
    body: Resonator,
    nasal_pole: Resonator,
    sinus: Resonator,
    nasal_zero: Resonator,
}

/// The same effort favours different harmonics on /o/ and /i/. Estimate
/// the mouth position from the singer's own resonances so a custom vowel
/// and an intermediate point on a diphthong get the same treatment.
struct Projection {
    opening: f32,
    middle: f32,
    upper: f32,
    brilliance: f32,
}

impl Projection {
    fn new(sound: &Sound, amount: f32) -> Self {
        let [first, second, ..] = sound.tract.frequencies;
        let strength = amount * (1.0 - sound.tract.nasal);
        let open = smooth((first - 320.0) / 170.0);
        let front = smooth((second - 1530.0) / 665.0);
        let back = smooth((1290.0 - second) / 420.0);
        Self {
            opening: strength * open * (1.0 - 0.38 * front),
            middle: strength * (0.07 * back + 0.21 * front * (1.0 - open)),
            upper: strength * (0.09 + 0.48 * back + 0.11 * front),
            brilliance: 0.048 * strength * (1.0 - 0.51 * back),
        }
    }
}

impl Cavities {
    pub(super) fn radiate(&mut self, source: f32, sound: &Sound, tone: &Tone) -> f32 {
        let tract = sound.tract;
        let control = tone.controls;
        let first = (tract.frequencies[0] * tone.scale).max(70.0);
        let projection = Projection::new(sound, tone.projection);
        let opening = projection.opening;
        let closed = smooth((525.0 - first) / 210.0);

        // At high pitch a singer raises the first resonance to follow the
        // fundamental. See Joliveau et al. (2004, 10.1121/1.1791717).
        let lift = if sound.vowel {
            (0.92 + 0.08 * control.song) * (tone.hz + 42.0 - first).max(0.0)
        } else {
            0.0
        };
        // Reinforce the second harmonic only when it's already near F1.
        let metal = control.metal;
        let separation = 2.0 * tone.hz - first - lift;
        let reach = 1.0 - smooth(separation.abs() / 345.0);
        let tune = if sound.vowel {
            (0.86 * control.song * metal + 0.46 * opening) * reach * separation
        } else {
            0.0
        };
        let offsets = [
            lift + tune + 31.0 * opening + 45.0 * (metal * (1.0 - reach) + control.twang),
            0.19 * lift + 145.0 * control.twang + 55.0 * metal,
            -140.0 * control.twang,
            -300.0 * control.twang,
            -245.0 * control.twang,
        ];
        let tilt = 0.09 * tone.tension + 0.13 * tone.density;
        let pitch_gain = (195.0 / tone.hz).sqrt().clamp(0.68, 1.42);
        let mut mouth = 0.0;
        for (i, pole) in self.oral.iter_mut().enumerate() {
            let frequency = (tract.frequencies[i] * tone.scale + offsets[i]).max(70.0);
            let breath = if i < 2 { 65.0 * control.breath } else { 0.0 };
            let width = tract.bandwidths[i] + (0.095 * tone.hz).min(145.0) + breath;
            let shape = resonance(frequency, width);
            let (band, low) = pole.process(source, shape);
            // The first formant carries the low harmonics. Alternating the
            // upper branches keeps their skirts from adding at every vowel.
            let high = source - band - low;
            let output = match i {
                0 => {
                    // At F1 the low and band outputs are in quadrature.
                    // Preserve the peak as the singer brings out the band.
                    let focus = 0.80 * metal + 0.63 * opening;
                    low * (1.0 - focus * focus).sqrt() + focus * (band / shape.1)
                }
                1 | 3 => high,
                _ => -high,
            };
            let ring = if matches!(i, 2 | 3) {
                0.58 * control.twang + 1.28 * control.twang.powi(2)
            } else {
                0.0
            };
            let boost = match i {
                0 => 0.0,
                1 => projection.middle,
                _ => projection.upper,
            };
            // A close vowel already concentrates energy near the first
            // resonance. Compensate its upper bands as support increases.
            let shade = match i {
                0 => 1.0,
                1 => 1.0 - tone.projection * (0.08 + 0.20 * closed) - 0.067 * (1.0 - metal),
                _ => 1.0 - tone.projection * (0.20 + 0.53 * closed) - 0.067 * (1.0 - metal),
            };
            let color = (1.0 + i as f32 * tilt + ring) * (1.0 + boost) * shade;
            let compensation = (frequency / 520.0).sqrt().clamp(0.62, 2.9);
            mouth += output * shape.1 * tract.levels[i] * compensation * color;
        }

        // Retain the fundamental when another partial crosses a strong
        // resonance. This path carries the same air and pulses as the mouth.
        let body = self
            .body
            .process(source, resonance(1.05 * tone.hz, 1.13 * tone.hz))
            .1;
        let oral = mouth * pitch_gain * (first / 535.0).powf(0.38).clamp(0.73, 1.25)
            + body * (0.144 - 0.041 * tone.tension - 0.051 * metal - 0.088 * opening);

        // Matching the modes by ear takes less gain on open vowels,
        // especially when the second harmonic meets F1. A higher
        // register loses some of that reinforcement.
        let open = smooth((tract.frequencies[0] - 295.0) / 320.0);
        let high = smooth((tone.hz / tone.scale - 330.0) / 170.0);
        let balance = metal * (0.18 - 0.42 * open + 0.29 * high) - 0.24 * tone.density;
        let brilliance = self
            .brilliance
            .band(source, resonance(5100.0 * tone.scale, 1670.0 * tone.scale));
        let oral = oral * (1.0 + balance) + projection.brilliance * brilliance;
        let air = self
            .air
            .band(source, resonance(8010.0 * tone.scale, 2950.0 * tone.scale));
        let oral = oral
            + (0.05 + tract.brilliance)
                * (1.9 - 1.06 * control.song)
                * (1.0 - 0.53 * control.support)
                * air;

        let pole = resonance(265.0 * tone.scale, 105.0);
        let hum = self.nasal_pole.process(source, pole).1 * pole.1;
        let dip = self
            .nasal_zero
            .band(oral, resonance(780.0 * tone.scale, 205.0));
        // Partial nasal coupling introduces a second dip. It is strongest
        // during the transition, before the mouth has closed completely.
        let secondary = self
            .sinus
            .band(source, resonance(870.0 * tone.scale, 296.0));
        let velum = tract.nasal;
        let transition = 4.0 * velum * (1.0 - velum) * smooth((first - 320.0) / 190.0);
        let nasal = 0.293 * hum + 0.60 * (oral - 0.52 * dip);
        mix(oral, nasal, velum) - 0.26 * transition * secondary
    }
}

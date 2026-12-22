//! A complete flow pulse per glottal cycle, following Liljencrants and Fant.
//! The lips radiate its derivative. Differencing the integral at the sample
//! boundaries averages even a very fast closure over the whole sample.

use std::f32::consts::PI;

use super::{mix, resonance, smooth, Noise, Resonator, Sound, Tone, RATE};

struct Pulse {
    closure: f32,
    omega: f32,
    growth: f32,
    scale: f32,
    offset: f32,
    decay: f32,
    tail: f32,
}

impl Pulse {
    fn new(rd: f32) -> Self {
        // Fant's Rd regressions tie together the skew, open quotient and
        // return time. Larger Rd gives a more gradual, airier closure.
        let rd = rd.clamp(0.45, 2.3);
        let decay = 0.048 * rd - 0.01;
        let skew = 0.224 + 0.118 * rd;
        let shape = 0.5 + 1.2 * skew;
        let peak = 2.0 * (0.11 * rd - decay * shape) / (skew * shape);
        let closure = peak * (1.0 + skew);
        let omega = PI / peak;

        // The derivative reaches -1 at closure. Choose the growth of the
        // opening sinusoid so its integral equals the remaining return flow.
        // This keeps both the flow and its slope continuous at the join.
        let tail = ((closure - 1.0) / decay).exp();
        let area = decay - (1.0 - closure) * tail / (1.0 - tail);
        let (sin, cos) = (omega * closure).sin_cos();
        let mut low = 0.0;
        let mut high = 8.0;
        for _ in 0..18 {
            let a = 0.5 * (low + high);
            let integral =
                (omega * (cos - (-a * closure).exp()) / sin - a) / (a * a + omega * omega);
            if integral > area {
                low = a;
            } else {
                high = a;
            }
        }
        let growth = 0.5 * (low + high);
        let scale = -1.0 / (sin * (growth * growth + omega * omega));
        let offset = omega * (-growth * closure).exp();
        Self {
            closure,
            omega,
            growth,
            scale,
            offset,
            decay,
            tail,
        }
    }

    fn flow(&self, phase: f32) -> f32 {
        let time = phase - self.closure;
        if time < 0.0 {
            let (sin, cos) = (self.omega * phase).sin_cos();
            let slope = self.growth * sin - self.omega * cos;
            self.scale * (slope * (self.growth * time).exp() + self.offset)
        } else {
            (self.decay * ((-time / self.decay).exp() - self.tail) - (1.0 - phase) * self.tail)
                / (1.0 - self.tail)
        }
    }
}

/// The clock marks closures. Changes in the return time can then overlap
/// the next opening without moving the audible beat.
struct Cycle {
    pulse: Pulse,
    level: f32,
}

impl Cycle {
    fn flow(&self, since_closure: f32) -> f32 {
        let phase = since_closure + self.pulse.closure;
        if (0.0..1.0).contains(&phase) {
            self.level * self.pulse.flow(phase)
        } else {
            0.0
        }
    }
}

impl Default for Cycle {
    fn default() -> Self {
        Self {
            pulse: Pulse::new(1.0),
            level: 1.0,
        }
    }
}

pub(super) struct Glottis {
    current: Cycle,
    next: Cycle,
    phase: f32,
    last_flow: f32,
    cycle_rate: f32,
    shape: f32,
    pink: f32,
}

impl Default for Glottis {
    fn default() -> Self {
        let current = Cycle::default();
        Self {
            phase: 1.0 - current.pulse.closure,
            current,
            next: Cycle::default(),
            last_flow: 0.0,
            cycle_rate: 1.0,
            shape: 1.0,
            pink: 0.0,
        }
    }
}

impl Glottis {
    pub(super) fn excite(
        &mut self,
        sound: &Sound,
        tone: &Tone,
        stress: f32,
        noise: &mut Noise,
    ) -> f32 {
        let control = tone.controls;
        let breath = control.breath.clamp(0.0, 1.0);
        let strength = 1.0 + 0.16 * control.metal + 0.16 * tone.density - 0.26 * tone.register;
        let pulse = self.flow(
            tone.hz,
            breath,
            tone.tension - 0.74 * sound.softness,
            control.roughness,
            tone.projection,
            noise,
        );
        let voice = pulse * sound.voicing * strength * (1.0 - breath).powf(1.42);

        // Noise at the folds follows the opening in each cycle. During /h/
        // and after a release the jet can continue between pulses.
        let white = noise.sample();
        self.pink += 0.21 * (white - self.pink);
        let open = (self.last_flow * 11.0).clamp(0.0, 1.0);
        let flutter = mix(0.38 + 0.62 * open, 1.0, breath);
        let air = 0.013
            + 0.39 * sound.air
            + 0.009 * tone.register
            + (0.075 + 0.026 * (1.0 - stress) + 0.71 * breath) * breath;
        let leak = air * (1.0 - 0.75 * tone.projection * (1.0 - breath));
        let whisper = 2.65 * leak * sound.voicing * flutter * mix(self.pink, white, 0.082);
        voice + whisper + 0.49 * sound.aspiration * mix(self.pink, white, 0.56)
    }

    fn flow(
        &mut self,
        hz: f32,
        breath: f32,
        tension: f32,
        roughness: f32,
        projection: f32,
        noise: &mut Noise,
    ) -> f32 {
        let step = hz / RATE;
        self.phase += step * self.cycle_rate;
        if self.phase >= 1.0 {
            self.phase -= 1.0;
            let desired = 1.055 + 0.96 * breath - 0.559 * tension - 0.09 * projection;
            self.shape += 0.32 * (desired - self.shape);
            let instability = 1.0 - 0.66 * projection;
            self.cycle_rate = 1.0 + (0.0029 * instability + 0.039 * roughness) * noise.sample();

            // LF normalizes the peak derivative. Compensate the loss of
            // energy at firm closure before applying the written gain curve.
            let shimmer = (0.041 * instability + 0.24 * roughness) * noise.sample();
            let variation = (0.0033 + 0.139 * roughness) * noise.sample();
            let upcoming = Cycle {
                level: (1.0 + shimmer) / self.shape.clamp(0.53, 1.9).powf(0.72),
                pulse: Pulse::new(self.shape + variation),
            };
            self.current = std::mem::replace(&mut self.next, upcoming);
        }
        let flow = self.current.flow(self.phase) + self.next.flow(self.phase - 1.0);
        let radiated = (flow - self.last_flow) / step;
        self.last_flow = flow;
        1.85 * radiated
    }
}

/// Turbulence created above the folds. An open /h/ follows the second
/// and third oral resonances, with little energy at the first resonance.
#[derive(Default)]
pub(super) struct Aspiration {
    body: Resonator,
    mouth: Resonator,
    high: Resonator,
}

impl Aspiration {
    pub(super) fn radiate(&mut self, sound: &Sound, tone: &Tone, white: f32) -> f32 {
        let [_, second, third, ..] = sound.tract.frequencies;
        let front = smooth((second - 1230.0) / 990.0);
        let band =
            |frequency: f32, width: f32| resonance(frequency * tone.scale, width * tone.scale);
        let body = self.body.band(white, band(1.03 * second, 630.0));
        let mouth = self.mouth.band(white, band(0.96 * third, 1030.0));
        let high = self.high.band(white, band(4100.0 + 2040.0 * front, 1970.0));
        let air = 0.87 * body + (0.42 + 0.12 * front) * mouth + (0.17 + 0.57 * front) * high;
        let breath = tone.controls.breath;
        let leak =
            sound.voicing * (0.019 + 0.101 * sound.air + 0.39 * breath + 0.24 * breath.powi(2));
        let gain = mix(0.050, 0.031, tone.controls.song);
        (0.033 * sound.aspiration + gain * leak) * air
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn energy(samples: impl Iterator<Item = f32>) -> f32 {
        samples.map(|value| value * value).sum()
    }

    #[test]
    fn periodic_source_tracks_pitch_and_stays_centered() {
        let mut source = Glottis::default();
        let mut noise = Noise::default();
        let samples: Vec<_> = (0..2400)
            .map(|_| source.flow(200.0, 0.05, 0.0, 0.0, 0.0, &mut noise))
            .collect();
        assert!(
            samples[0].abs() < 0.05,
            "a silent start cannot inject an impulse"
        );
        let cycle = 120;
        let compared = &samples[cycle..];
        let difference = energy(
            compared
                .iter()
                .zip(samples.iter())
                .map(|(current, previous)| current - previous),
        );
        assert!(difference / energy(compared.iter().copied()) < 0.035);
        let mean = samples.iter().sum::<f32>() / samples.len() as f32;
        assert!(mean.abs() < 0.01);
    }

    #[test]
    fn closure_is_continuous_and_returns_to_zero_at_every_tension() {
        for index in 0..=40 {
            let pulse = Pulse::new(0.4 + 0.05 * index as f32);
            let delta = 0.0001;
            assert!(pulse.flow(0.0).abs() < 1e-6);
            assert!(pulse.flow(1.0).abs() < 1e-6);
            assert!(pulse.closure > 0.4 && pulse.closure < 0.81);
            for step in [-delta, delta] {
                let slope = (pulse.flow(pulse.closure + step) - pulse.flow(pulse.closure)) / step;
                assert!((slope + 1.0).abs() < 0.02, "{index} {slope}");
            }
            assert!((0..=512).all(|i| pulse.flow(i as f32 / 512.0) >= -1e-6));
        }
    }
}

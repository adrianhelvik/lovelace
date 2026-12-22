//! An obstacle dipole radiated through the moving oral air column.
//! Birkholz (ISSP 2014) places a pressure discontinuity where a jet
//! strikes the teeth, lip or tract wall. Its magnitude scales with
//! the cube of the constriction speed times the square root of area.

use super::waveguide::{Tube, LENGTH};
use super::{mix, smooth, Radiation, Time, RATE};

#[derive(Clone, Copy)]
pub(super) struct Obstacle {
    position: f32,
    strength: f32,
    eddy: f32,
    edge: f32,
    onset: f32,
    release: f32,
    constriction: usize,
    gains: (f32, f32),
}

impl Obstacle {
    /// The supplied strength already includes the onset and release envelope.
    pub(super) fn driven(
        position: f32,
        constriction: usize,
        strength: f32,
        eddy: f32,
        edge: f32,
        release: bool,
    ) -> Self {
        Self {
            position,
            strength,
            eddy,
            edge,
            onset: 1.0 / RATE,
            release: if release { 1.0 } else { 0.0 },
            constriction,
            gains: (1.0, 0.0),
        }
    }

    pub(super) fn new(symbol: char, duration: f32, release: f32, place: f32) -> Self {
        // An obstacle's position is independent of the narrowest point
        // of the channel. The eddy factor sets the speed-to-diameter ratio
        // for a pressure source where the jet strikes that obstacle.
        let (position, strength, eddy, edge) = match symbol {
            's' => (20.07, 0.32, 0.27, 0.86),
            'z' => (20.37, 0.54, 0.11, 0.00),
            'ʃ' => (20.55, 0.089, 0.54, 0.88),
            'ʒ' => (20.55, 0.109, 0.52, 0.86),
            'ʧ' => (20.43, 0.104, 0.54, 0.88),
            'ʤ' => (20.43, 0.133, 0.51, 0.86),
            'θ' => (20.15, 0.086, 0.22, 0.42),
            'ð' => (20.45, 1.68, 0.063, 0.00),
            'f' => (20.65, 0.16, 0.0, 0.69),
            'v' => (20.50, 0.51, 0.0, 0.42),
            't' => (19.10, 0.94, 0.10, 0.88),
            'd' => (19.55, 0.77, 0.078, 0.0),
            'k' => (13.15, 0.58, 0.058, 0.0),
            'ɡ' => (13.30, 1.02, 0.044, 0.0),
            'p' => (21.0, 0.43, 0.050, 0.0),
            'b' => (21.0, 1.51, 0.050, 0.0),
            _ => (20.0, 0.0, 0.15, 0.0),
        };
        let onset = (0.16 * duration).clamp(1.0 / RATE, 0.009);
        let constriction = (place * (LENGTH - 1) as f32).round() as usize;
        // Square-root crossfade of mostly independent noise sources.
        // Keep empirical radiation where it still improves the acoustic fit.
        let gains = match symbol {
            's' | 'z' => (0.837, 0.548),
            'θ' | 'ð' => (1.0, 0.0),
            _ if strength > 0.0 => (0.949, 0.316),
            _ => (0.0, 1.0),
        };
        Self {
            position,
            strength,
            eddy,
            edge,
            onset,
            release,
            constriction,
            gains,
        }
    }

    pub(super) fn retracted(mut self, distance: f32) -> Self {
        self.position -= distance;
        self
    }

    pub(super) fn physical_gain(self) -> f32 {
        self.gains.0
    }

    pub(super) fn empirical_gain(self) -> f32 {
        self.gains.1
    }

    pub(super) fn is_release(self) -> bool {
        self.release > 0.0
    }

    fn open(self, elapsed: f32, remaining: f32) -> f32 {
        // Bounds describe how long this obstacle remains in the jet.
        // Pressure and area determine the actual burst and decay.
        let entry = if self.is_release() {
            smooth((self.release - remaining) / (0.12 * self.release).clamp(0.001, 0.004))
        } else {
            smooth(elapsed / self.onset)
        };
        entry * smooth(remaining / (1.35 * self.onset).min(0.011))
    }

    fn eddy_rate(self, speed: f32, diameter_m: f32) -> f32 {
        if self.eddy > 0.0 {
            (self.eddy * speed / diameter_m).clamp(400.0, 8500.0)
        } else {
            6000.0
        }
    }
}

pub(super) struct OralJet {
    tube: Tube<LENGTH>,
    eddy: f32,
    edge: f32,
    volume: f32,
    radiation: Radiation,
    tail: u16,
}

impl OralJet {
    pub(super) fn new(scale: f32) -> Self {
        Self {
            tube: Tube::new(0.982, scale),
            eddy: 0.0,
            edge: 0.0,
            volume: 0.0,
            radiation: Radiation::default(),
            tail: 0,
        }
    }

    pub(super) fn active(&self, obstacle: Obstacle) -> bool {
        obstacle.strength > 0.0 || self.tail > 0
    }

    pub(super) fn shape(&mut self, oral: &Tube<LENGTH>) {
        self.tube.tune_like(oral);
    }

    pub(super) fn step(
        &mut self,
        obstacle: Obstacle,
        time: Time,
        speed: f32,
        width_cm: f32,
        noise: f32,
        sibilance: f32,
    ) {
        if obstacle.strength > 0.0 {
            self.tail = 1152;
        } else {
            self.tail = self.tail.saturating_sub(1);
        }
        // The pressure equation uses the narrowest section after the
        // velum. Convert that flow to speed at this specific constriction.
        let index = obstacle.constriction.min(LENGTH - 1);
        let local = self.tube.width_at(index).max(width_cm);
        let speed = speed * (width_cm / local).powi(2);
        let diameter_m = (0.02 / std::f32::consts::PI.sqrt()) * local;
        let reynolds = speed * diameter_m / 1.5e-5;
        let turbulent = smooth((reynolds - 380.0) / 1150.0);
        let color = if obstacle.is_release() {
            1.0
        } else {
            sibilance
        };
        let active = obstacle.open(time.elapsed, time.remaining)
            * obstacle.strength
            * obstacle.physical_gain()
            * color;
        let pressure = 1800.0 * turbulent * (speed / 25.0).powi(3) * (local / 0.204);
        let pressure = pressure / (1.0 + pressure / 7200.0);
        let pole = (2.0 * std::f32::consts::PI * obstacle.eddy_rate(speed, diameter_m) / RATE)
            .clamp(0.0, 1.0);
        self.eddy = mix(self.eddy, noise, pole / (1.0 + 0.64 * pole));
        self.edge = mix(self.edge, self.eddy, 0.40);
        let jet = self.eddy - obstacle.edge * self.edge;
        let source = active * pressure * jet;

        // The throat absorbs the part of this source that propagates
        // upstream. The fold audio uses the full coupled airway.
        let flow = self.tube.radiate_obstacle(obstacle.position, source);
        // A rapid release also produces a transient from the change
        // in mean oral volume velocity, especially for a bilabial stop.
        let volume = 1.0e-4 * width_cm.powi(2) * speed;
        let burst = if obstacle.is_release() {
            0.46 * active * (volume - self.volume)
        } else {
            0.0
        };
        self.volume = volume;
        self.radiation.push((flow + burst) * RATE * 0.19);
        if self.tail == 0 {
            self.tube.reset();
            self.radiation = Radiation::default();
            self.eddy = 0.0;
            self.edge = 0.0;
        }
    }

    pub(super) fn output(&mut self) -> f32 {
        self.radiation.sample()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::synthesis::tract::Noise;

    #[test]
    fn turbulence_is_silent_without_flow_and_grows_with_jet_speed() {
        let noisy = |speed| {
            let mut mouth = OralJet::new(1.0);
            let obstacle = Obstacle::new('s', 0.2, 0.0, 0.89);
            let mut widths = [0.8; LENGTH];
            widths[19] = 0.17;
            mouth.tube.tune(&widths, 1.0);
            let mut noise = Noise::default();
            let mut power = 0.0;
            for sample in 0..4800 {
                let elapsed = sample as f32 / 24_000.0;
                let time = Time {
                    elapsed,
                    remaining: 0.2 - elapsed,
                };
                for _ in 0..2 {
                    mouth.step(obstacle, time, speed, 0.17, noise.sample(), 1.0);
                }
                let y = mouth.output();
                assert!(y.is_finite());
                power += y * y;
            }
            power
        };
        assert_eq!(noisy(0.0), 0.0);
        assert!(noisy(31.0) > 4.0 * noisy(19.0));
        assert!(noisy(19.0) > 0.0);
    }
}

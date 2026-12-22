//! A reduced model of the feedback hypothesis for vibrato. A disturbance
//! of laryngeal posture recruits two opposing muscles after a short delay.
//! See [Titze, Story, Smith & Long (2002)](https://doi.org/10.1121/1.1434945).
//! The activation and contraction times follow the CT and TA model in
//! [Brajot & Neiman](https://arxiv.org/abs/1909.03335). The joint, relative
//! forces, motor noise and mapping to pitch are engineering choices here.

use super::{Noise, PhysicalControlError};
use rustfft::num_complex::Complex64;
use std::{f64::consts::PI, num::NonZeroU32};

const STEP: f64 = 0.001;
const MEMORY: usize = 128;
const CT_SHARE: f64 = 0.62;
const VELOCITY_LEAD: f64 = 0.014;

/// Vibrato driven by delayed feedback between two muscle responses.
///
/// Call [`advance`](Self::advance) once per 5 ms of performance. Multiply
/// the returned excursion by the desired depth and an expressive envelope.
/// A short initial impulse starts the motion, which builds over several
/// cycles. For an established vibrato, run the controller ahead of the note.
/// A stream of notes can share the same controller without resetting phase.
///
/// `rate_hz` is the nominal rate at the onset of oscillation. `variation`
/// sets the strength of low-frequency motor disturbances. Even with zero
/// variation the muscle response continues after the initial impulse.
/// This control contains no audio and requires no analysis or lookahead.
///
/// ```
/// use lovelace_vocal::synthesis::revoice::ReflexVibrato;
/// use std::num::NonZeroU32;
///
/// let mut vibrato = ReflexVibrato::new(5.4, 0.18, NonZeroU32::new(722).unwrap())?;
/// // Aiming for a 60 cent peak on a sustained A4.
/// for _ in 0..400 {
///     let cents = 60.0 * vibrato.advance();
///     let pitch_hz = 440.0 * (cents / 1200.0).exp2();
///     assert!(pitch_hz.is_finite());
/// }
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub struct ReflexVibrato {
    activation: Lag,
    cricothyroid: Lag,
    thyroarytenoid: Lag,
    joint: Lag,
    history: [f64; MEMORY],
    write: usize,
    delay: usize,
    fraction: f64,
    gain: f64,
    sensitivity: f64,
    nudge: u8,
    disturbance: Disturbance,
}

impl ReflexVibrato {
    /// Start at rest. Accepts 3.5–8.25 Hz and variation from 0 to 0.35.
    /// Reusing a seed reproduces the motion. A typical variation is 0.18.
    pub fn new(
        rate_hz: f32,
        variation: f32,
        seed: NonZeroU32,
    ) -> Result<Self, PhysicalControlError> {
        PhysicalControlError::check("rate_hz", None, rate_hz, 3.5, 8.25)?;
        PhysicalControlError::check("variation", None, variation, 0.0, 0.35)?;
        let activation = Lag::new(0.010);
        let cricothyroid = Lag::new(0.090);
        let thyroarytenoid = Lag::new(0.044);
        let joint = Lag::new(0.010);

        // Evaluate the open loop once. At the desired rate the delay
        // supplies the rest of the half turn to make negative feedback
        // reinforcing. Unity loop gain is the threshold for oscillation.
        let rate = f64::from(rate_hz);
        let omega = 2.0 * PI * rate * STEP;
        let previous = Complex64::from_polar(1.0, -omega);
        let force = CT_SHARE * cricothyroid.response(previous)
            + (1.0 - CT_SHARE) * thyroarytenoid.response(previous);
        let sensor = 1.0 + VELOCITY_LEAD / STEP * (1.0 - previous);
        let response = activation.response(previous) * force * joint.response(previous) * sensor;
        let delay = (PI + response.arg()) / omega;
        let threshold = response.norm().recip();
        debug_assert!((1.0..(MEMORY - 1) as f64).contains(&delay));

        Ok(Self {
            activation,
            cricothyroid,
            thyroarytenoid,
            joint,
            history: [0.0; MEMORY],
            write: 0,
            delay: delay as usize,
            fraction: delay.fract(),
            gain: 1.45 * threshold,
            // Approximate the inverse of the steady excursion measured
            // across the supported rates with a single 25 ms impulse.
            sensitivity: threshold / (0.876 - 0.031 * (rate - 5.5)),
            nudge: 25,
            disturbance: Disturbance::new(variation, seed),
        })
    }

    /// Return the current pitch excursion and advance five milliseconds.
    /// One unit corresponds roughly to a settled peak. Individual peaks
    /// can exceed one unit. Observe the pitch limits of the instrument.
    pub fn advance(&mut self) -> f32 {
        let excursion = self.tick();
        for _ in 1..5 {
            self.tick();
        }
        (self.sensitivity * excursion) as f32
    }

    fn tick(&mut self) -> f64 {
        let read = (self.write + MEMORY - self.delay) % MEMORY;
        let recent = self.history[read];
        let older = self.history[(read + MEMORY - 1) % MEMORY];
        let sensed = recent + self.fraction * (older - recent);
        let mut drive = self.disturbance.next() - self.gain * sensed;
        if self.nudge > 0 {
            self.nudge -= 1;
            drive += 0.38;
        }

        let nerve = self.activation.follow(drive.tanh());
        let ct = self.cricothyroid.follow(nerve);
        let ta = self.thyroarytenoid.follow(-nerve);
        let last = self.joint.position;
        let angle = self.joint.follow(CT_SHARE * ct - (1.0 - CT_SHARE) * ta);
        self.history[self.write] = angle + VELOCITY_LEAD * (angle - last) / STEP;
        self.write = (self.write + 1) % MEMORY;
        angle
    }
}

struct Lag {
    position: f64,
    fraction: f64,
}

impl Lag {
    fn new(seconds: f64) -> Self {
        Self {
            position: 0.0,
            fraction: 1.0 - (-STEP / seconds).exp(),
        }
    }

    fn response(&self, previous: Complex64) -> Complex64 {
        self.fraction / (1.0 - (1.0 - self.fraction) * previous)
    }

    fn follow(&mut self, target: f64) -> f64 {
        self.position += self.fraction * (target - self.position);
        self.position
    }
}

/// A 15 Hz third-order Butterworth low pass. The first pole precedes
/// a second-order section with Q = 1. Its seed belongs only to the motor.
struct Disturbance {
    noise: Noise,
    scale: f64,
    pole: f64,
    gain: f64,
    feedback: [f64; 2],
    state: [f64; 3],
}

impl Disturbance {
    fn new(variation: f32, seed: NonZeroU32) -> Self {
        let k = (PI * 15.0 * STEP).tan();
        let norm = (1.0 + k + k * k).recip();
        let mut filter = Self {
            noise: Noise(seed.get()),
            // White uniform input has variance 1/3. The filter passes
            // about 3.14% of its power at the 1 kHz motor sample rate.
            scale: f64::from(variation) * (3.0_f64 / 0.03142).sqrt(),
            pole: k / (1.0 + k),
            gain: k * k * norm,
            feedback: [2.0 * (k * k - 1.0) * norm, (1.0 - k + k * k) * norm],
            state: [0.0; 3],
        };
        // Let the noise reach its usual level before the first command.
        for _ in 0..400 {
            filter.next();
        }
        filter
    }

    fn next(&mut self) -> f64 {
        let x = self.scale * f64::from(self.noise.sample());
        let first = self.pole * x + self.state[0];
        self.state[0] = self.pole * x + (1.0 - 2.0 * self.pole) * first;
        let input = self.gain * first;
        let output = input + self.state[1];
        self.state[1] = self.state[2] + 2.0 * input - self.feedback[0] * output;
        self.state[2] = input - self.feedback[1] * output;
        output
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn motor(hz: f32, variation: f32, seed: u32) -> ReflexVibrato {
        ReflexVibrato::new(hz, variation, NonZeroU32::new(seed).unwrap()).unwrap()
    }

    #[test]
    fn compare_with_an_independent_one_millisecond_simulation() {
        // Fractional feedback delay, one pulse, no random drive. Values
        // from the direct array implementation in the experiment log.
        let mut reflex = motor(5.4, 0.0, 1);
        let times = [0, 1, 5, 20, 44, 84, 140, 200];
        let expected = [
            0.000143598,
            0.006185889,
            0.14061208,
            -0.05861038,
            0.4659801,
            0.7958678,
            -0.8905844,
            0.27068242,
        ];
        let track: Vec<_> = (0..=200).map(|_| reflex.advance()).collect();
        for (index, reference) in times.into_iter().zip(expected) {
            assert!((track[index] - reference).abs() < 0.00001);
        }
    }

    #[test]
    fn delayed_feedback_sustains_a_brief_disturbance_only_above_threshold() {
        for hz in [3.5, 4.7, 5.4, 6.8, 8.25] {
            let mut sustained = motor(hz, 0.0, 1);
            let mut damped = motor(hz, 0.0, 1);
            let mut still = motor(hz, 0.0, 1);
            damped.gain *= 0.86 / 1.45;
            still.nudge = 0;
            let mut crossings = Vec::new();
            let mut previous = 0.0;
            let mut peak = 0.0_f32;
            for step in 0..2000 {
                assert_eq!(still.advance(), 0.0);
                let decaying = damped.advance();
                let current = sustained.advance();
                if step >= 1200 {
                    assert!(decaying.abs() < 0.001);
                    peak = peak.max(current.abs());
                    if previous < 0.0 && current >= 0.0 {
                        crossings.push(step as f32 - current / (current - previous));
                    }
                }
                previous = current;
            }
            assert!((0.85..1.15).contains(&peak), "{hz} Hz, peak {peak}");
            let span = crossings.last().unwrap() - crossings.first().unwrap();
            let rate = (crossings.len() - 1) as f32 * 200.0 / span;
            assert!((rate - hz).abs() < 0.03, "{hz} Hz, observed {rate}");
        }
    }

    #[test]
    fn motor_noise_has_a_repeatable_level_and_a_separate_seed() {
        let mut a = motor(5.6, 0.18, 722);
        let mut b = motor(5.6, 0.18, 722);
        let mut c = motor(5.6, 0.18, 723);
        let mut difference = 0.0;
        for _ in 0..2000 {
            let sample = a.advance();
            assert_eq!(sample, b.advance());
            difference += (sample - c.advance()).abs();
        }
        assert!(difference > 100.0);
        let mut signal = Disturbance::new(0.18, NonZeroU32::new(722).unwrap());
        let power = (0..100_000).map(|_| signal.next().powi(2)).sum::<f64>() / 100_000.0;
        assert!((power.sqrt() - 0.18).abs() < 0.01);
    }

    #[test]
    fn validates_the_operating_range() {
        let seed = NonZeroU32::new(1).unwrap();
        for rate in [3.49, 8.251, f32::NAN, f32::INFINITY] {
            assert!(ReflexVibrato::new(rate, 0.0, seed).is_err());
        }
        for amount in [-0.01, 0.351, f32::NAN] {
            assert!(ReflexVibrato::new(5.5, amount, seed).is_err());
        }
        for i in 0..=475 {
            let mut v = motor(3.5 + i as f32 * 0.01, 0.35, 1);
            assert!(v.advance().is_finite());
        }
    }
}

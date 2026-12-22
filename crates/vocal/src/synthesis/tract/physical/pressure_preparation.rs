use std::time::Duration;

use super::PhysicalControlError;

const MAX_PRESSURE_PA: f32 = 2_000.0;
const MAX_BOOST_PA: f32 = 400.0;
const RISE_END: Duration = Duration::from_millis(50);
const HOLD_END: Duration = Duration::from_millis(70);

/// A pressure envelope for a new sung attack from silence.
///
/// It rises for 50 ms, holds for 20 ms, and eases back to the requested
/// pressure over 70 ms. Start the elapsed clock on an explicit attack from
/// silence, then resume the usual pressure controls after the envelope.
/// The caller sets pitch, posture, and release through the usual controls.
///
/// ```
/// use std::time::Duration;
/// use lovelace_vocal::synthesis::{PhysicalVoice, PressurePreparation, Voice, SAMPLE_RATE};
///
/// let mut voice = PhysicalVoice::new(&Voice {
///     model: "physical".into(),
///     ..Voice::default()
/// })?;
/// let mut target = voice.vowel_at('i', 780.0).unwrap();
/// let attack = PressurePreparation::new(650.0, 400.0)?;
/// let mut block = [0.0; (SAMPLE_RATE / 200) as usize];
///
/// for milliseconds in (0..=140).step_by(5) {
///     target.pressure_pa = attack.pressure_at(Duration::from_millis(milliseconds));
///     voice.set_target(target, block.len() as u32)?;
///     voice.render(&mut block);
/// }
/// assert_eq!(target.pressure_pa, 650.0);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PressurePreparation {
    target_pa: f32,
    peak_pa: f32,
}

impl PressurePreparation {
    /// Elapsed time at which the requested pressure is restored.
    pub const DURATION: Duration = Duration::from_millis(140);

    /// Set a steady target from 0 to 2,000 Pa and a boost from 0 to 400 Pa.
    /// Both values must be finite. The peak uses the available headroom below
    /// 2,000 Pa. A zero target gives zero pressure. A zero boost gives a plain
    /// rise to the target over 50 ms.
    pub fn new(target_pa: f32, boost_pa: f32) -> Result<Self, PhysicalControlError> {
        PhysicalControlError::check("target_pa", None, target_pa, 0.0, MAX_PRESSURE_PA)?;
        PhysicalControlError::check("boost_pa", None, boost_pa, 0.0, MAX_BOOST_PA)?;
        let peak_pa = if target_pa == 0.0 {
            target_pa
        } else {
            (target_pa + boost_pa).min(MAX_PRESSURE_PA)
        };
        Ok(Self { target_pa, peak_pa })
    }

    /// The driving pressure in Pa at `elapsed` since the start of this attack.
    /// At and after [`Self::DURATION`], returns the exact steady target.
    pub fn pressure_at(self, elapsed: Duration) -> f32 {
        if elapsed >= Self::DURATION {
            self.target_pa
        } else if elapsed < RISE_END {
            self.peak_pa * ease(elapsed, RISE_END)
        } else if elapsed <= HOLD_END {
            self.peak_pa
        } else {
            let recovery = ease(elapsed - HOLD_END, Self::DURATION - HOLD_END);
            (self.target_pa + (self.peak_pa - self.target_pa) * (1.0 - recovery)).min(self.peak_pa)
        }
    }
}

fn ease(elapsed: Duration, span: Duration) -> f32 {
    let x = elapsed.as_secs_f32() / span.as_secs_f32();
    (x * x * (3.0 - 2.0 * x)).min(1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn follows_the_measured_pressure_preparation() {
        let attack = PressurePreparation::new(650.0, 400.0).unwrap();
        for (milliseconds, expected) in [
            (0, 0.0),
            (25, 525.0),
            (50, 1050.0),
            (70, 1050.0),
            (105, 850.0),
            (140, 650.0),
        ] {
            assert!(
                (attack.pressure_at(Duration::from_millis(milliseconds)) - expected).abs() < 0.0002
            );
        }
        assert_eq!(attack.pressure_at(Duration::MAX), 650.0);
    }

    #[test]
    fn rejects_invalid_pressure_and_boost() {
        for invalid in [-0.01, f32::INFINITY, f32::NEG_INFINITY, f32::NAN] {
            assert!(PressurePreparation::new(invalid, 400.0).is_err());
            assert!(PressurePreparation::new(650.0, invalid).is_err());
        }
        assert!(PressurePreparation::new(2000.01, 400.0).is_err());
        assert!(PressurePreparation::new(650.0, 400.01).is_err());
    }

    #[test]
    fn stays_bounded_and_preserves_silence_and_the_steady_target() {
        let quiet = PressurePreparation::new(0.0, 400.0).unwrap();
        let plain = PressurePreparation::new(650.0, 0.0).unwrap();
        let capped = PressurePreparation::new(1850.25, 400.0).unwrap();
        for milliseconds in 0..=200 {
            let time = Duration::from_millis(milliseconds);
            assert_eq!(quiet.pressure_at(time), 0.0);
            let pressure = capped.pressure_at(time);
            assert!((0.0..=2000.0).contains(&pressure));
            if milliseconds >= 50 {
                assert_eq!(plain.pressure_at(time), 650.0);
            }
            if milliseconds >= 140 {
                assert_eq!(pressure.to_bits(), 1850.25_f32.to_bits());
            }
        }
        assert_eq!(capped.pressure_at(RISE_END), 2000.0);
        assert_eq!(
            PressurePreparation::new(2000.0, 400.0)
                .unwrap()
                .pressure_at(RISE_END),
            2000.0
        );
    }

    #[test]
    fn rises_and_returns_smoothly() {
        let attack = PressurePreparation::new(650.0, 400.0).unwrap();
        for end in [RISE_END, HOLD_END, PressurePreparation::DURATION] {
            let step = Duration::from_micros(100);
            let value = attack.pressure_at(end);
            assert!((attack.pressure_at(end - step) - value).abs() < 0.02);
            assert!((attack.pressure_at(end + step) - value).abs() < 0.02);
        }
        let mut previous = 0.0;
        for milliseconds in 0..=140 {
            let value = attack.pressure_at(Duration::from_millis(milliseconds));
            if milliseconds <= 70 {
                assert!(value >= previous);
            } else {
                assert!(value <= previous);
            }
            previous = value;
        }
    }
}

//! One breath through a long vowel or hum, including any changes of note.
//! A written curve or gesture owns its dimension for the held vowel.
//! A separately timed offglide can have its own directions.

use super::{seconds, smooth, Phone, RowTimes, Score, Span, Syllable, Targets};
use crate::synthesis::{notation::Control, ResolvedMovement};

// The measured gesture reaches its full strength at normal hold support.
const REFERENCE_SUPPORT: f32 = 0.7;

pub(super) struct Hold {
    start: usize,
    seconds: f32,
    amount: f32,
    seed: u64,
    drift: f32,
    arrival: f32,
    departure: f32,
    level: bool,
    release: bool,
    air: bool,
    colour: bool,
    depth: bool,
    rate: bool,
    steady_vibrato: f32,
}

impl Hold {
    pub(super) fn new(
        score: &Score,
        phone: &Phone,
        span: Span,
        syllable: &Syllable,
        row: &RowTimes,
        movements: &[ResolvedMovement],
        release: bool,
    ) -> Option<Self> {
        let voice = &score.voice;
        // A spoken vowel can settle on the speaker's register without a
        // written pitch. The sung curve decides when the hold is audible.
        if voice.support == 0.0 || !phone.nucleus() {
            return None;
        }
        let hold_end = span.end - span.offglide_samples.unwrap_or_default();
        let duration = seconds(hold_end - span.start) as f32;
        let length = smooth((duration - 0.55) / 0.85);
        let amount = voice.support * length;
        if amount == 0.0 {
            return None;
        }
        let written_before = |lane, end| {
            movements.iter().any(|m| {
                m.strength > 0.0
                    && m.start < end
                    && m.end > span.start
                    && m.controls.iter().any(|c| c.control == lane)
            })
        };
        let written = |lane| written_before(lane, hold_end);
        let free_pitch =
            syllable.bend.0.len() <= 1 && score.bend.0.len() <= 1 && !written(Control::Bend);
        // A long vowel can begin or end on a very short note. Keep the
        // approach and release clear of the neighbouring pitch changes.
        let changes = row.notes.get(1..).unwrap_or_default();
        let first = changes.first().copied().unwrap_or(hold_end);
        let last = changes.last().copied().unwrap_or(span.start);
        let glide = syllable.glide.unwrap_or(voice.glide) as f32;
        let arrival = (1.3 * glide)
            .min(0.22)
            .min(0.55 * seconds(first.saturating_sub(span.start)) as f32);
        let departure = if release && span.offglide_samples.is_none() {
            (0.55 * seconds(span.end.saturating_sub(last)) as f32).min(0.15)
        } else {
            0.0
        };
        let free_vibrato = syllable.vibrato.is_none() && !written(Control::Vibrato);
        let free_rate =
            free_vibrato && syllable.vibrato_rate.is_none() && !written(Control::VibratoRate);
        let free_level =
            syllable.gain.0.len() <= 1 && score.gain.0.len() <= 1 && !written(Control::Gain);
        // The level gesture belongs to a hold that can ring for at least one
        // cycle after the written delay and the standard vibrato onset ramp.
        let vowel = row.vowel.unwrap_or(row.start);
        let vibrato_time = seconds(hold_end.saturating_sub(vowel)) - voice.vibrato_delay;
        let steady = voice.model == "physical"
            && voice.profile.is_some()
            && syllable.pitch.len() == 1
            && phone.vowel()
            && !phone.diphthong()
            && phone.edit.is_none()
            && free_rate
            && free_level
            && free_pitch
            && vibrato_time
                >= f64::from(super::VIBRATO_ONSET) + 1.0 / f64::from(voice.vibrato_rate);
        let singer = voice
            .model
            .bytes()
            .fold(0, |key, b| mix(key ^ u64::from(b)));
        Some(Self {
            start: span.start,
            seconds: duration,
            arrival,
            departure,
            amount,
            seed: mix(singer ^ mix(phone.block as u64) ^ u64::from(phone.symbol as u32)),
            drift: if free_pitch {
                voice.drift.min(1.0)
            } else {
                0.0
            },
            level: free_level,
            // The final fade continues through the turn. Let a written
            // ending replace that fade without cancelling the earlier swell.
            release: release && !written_before(Control::Gain, span.end),
            air: voice.breath.0.is_empty()
                && syllable.breath.is_none()
                && !written(Control::Breath),
            colour: syllable.tension.is_none()
                && voice.tension.0.len() <= 1
                && !written(Control::Tension),
            depth: free_vibrato,
            rate: free_rate,
            steady_vibrato: if steady {
                length * smooth(voice.support / REFERENCE_SUPPORT)
            } else {
                0.0
            },
        })
    }

    /// Shape a single instant of the hold and return its resonance strength.
    pub(super) fn shape(&self, sample: usize, target: &mut Targets, phase: &mut f32) -> f32 {
        let age = seconds(sample - self.start) as f32;
        let left = self.seconds - age;
        let amount = self.amount * smooth((target.sung - 0.25) / 0.75);
        let steady = self.steady_vibrato > 0.0 && target.vibrato > 0.0;
        // Carry a little of the pitch approach into the ringing vowel.
        let attack = 1.0 - smooth(age / self.arrival.max(0.0001));
        let pitch = amount * self.drift;
        target.bend -= pitch * (self.arrival * 9.5).clamp(0.0, 1.25) * attack;
        // The coda and a separately timed glide own their endings.
        if self.departure > 0.0 {
            let tail = smooth(1.0 - left / self.departure);
            target.bend -= pitch * (8.0 * self.departure) * tail;
        }
        if self.level && self.release {
            // Only a phrase-final sound can fall away without masking a coda.
            let fall = if steady {
                // Release over about one cycle at the requested rate.
                (0.88 / target.vibrato_rate).clamp(0.12, 0.22)
            } else {
                self.seconds.min(1.6) * 0.31
            };
            target.gain -= 6.0 * amount * smooth(1.0 - left / fall);
        }
        let weight = amount * smooth((age - 0.04) / 0.27) * smooth((left - 0.04) / 0.12);
        if weight == 0.0 {
            return 0.0;
        }
        let u = age / self.seconds;
        let push = noise(self.seed, age * 1.65);
        let flow = noise(self.seed.rotate_left(21), age * 2.1);
        let swell = smooth(u / 0.5) * smooth((1.0 - u) / 0.54);
        let effort = 0.73 * push + 0.47 * flow;
        let ripple = noise(self.seed.rotate_left(11), age * 22.5);
        if self.level {
            // Match the centre level of an ordinary hold through the release.
            let shape = if steady { 0.68 } else { swell };
            target.gain += weight * (6.1 * (shape - 0.35) + 2.3 * effort + 0.95 * ripple);
        }
        if self.colour {
            target.tension += weight * (0.54 * (swell - 0.52) + 0.25 * effort + 0.10 * ripple);
        }
        if self.air {
            target.breath += weight * (0.032 + 0.071 * (1.0 - swell));
        }
        let drift = 0.3 * push + 0.7 * noise(!self.seed, age * 3.4);
        target.bend += weight
            * self.drift
            * (0.25 * drift + 0.14 * noise(self.seed.rotate_left(17), age * 8.4));

        // Let the vibration grow into the note. A zero depth stays zero,
        // and even the widest cycle stays within the singer's chosen depth.
        if self.depth {
            let opening = if steady {
                // A longer note sustains the vibrato without slowing its growth.
                1.0 - smooth((age - 0.08) / 0.44)
            } else {
                1.0 - smooth((u - 0.08) / 0.58)
            };
            let narrow = 0.68 * opening + 0.13 * (1.0 - effort);
            target.vibrato *= 1.0 - weight * narrow;
        }
        if self.rate && target.vibrato > 0.0 {
            // The displacement returns to zero before the release. The
            // next note starts at its original phase even after a long hold.
            let rate = target.vibrato_rate;
            let room = smooth((rate - 0.5).min(12.0 - rate) / 2.0);
            let pulse = noise(self.seed.rotate_left(37), age * 4.1);
            *phase += weight * room * (0.85 * flow + 0.49 * push + 0.34 * pulse);
        }
        weight
    }

    /// Brightness and intensity need not peak at the top of a pitch cycle.
    /// A steady physical hold already acquires amplitude modulation as its
    /// harmonics move through the tract. Retain the colour cue in that case.
    pub(super) fn vibrato(&self, target: &mut Targets, depth: f32, phase: f32) -> f32 {
        let gain = 1.0 - self.steady_vibrato * smooth((target.sung - 0.25) / 0.75);
        if self.level {
            target.gain += 3.4 * depth * (phase + 1.68).sin() * gain;
        }
        if self.colour {
            target.tension += 0.51 * depth * (phase + 0.81).sin();
        }
        if self.level {
            gain
        } else {
            1.0
        }
    }
}

// Smooth, seekable values. A singer repeats the same take after an edit to
// a later row, without storing a random stream or repeating a short LFO.
fn noise(seed: u64, time: f32) -> f32 {
    let knot = time as u64;
    let value = |i| (mix(seed.wrapping_add(i)) >> 40) as f32 / 8_388_608.0 - 1.0;
    let first = value(knot);
    first + smooth(time.fract()) * (value(knot + 1) - first)
}

// SplitMix64 finalizer.
fn mix(mut x: u64) -> u64 {
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^ (x >> 31)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::synthesis::{PhysicalProfile, SAMPLE_RATE};
    use crate::Curve;

    fn held(row: &Syllable, symbol: char, delay: f64) -> Hold {
        with_support(row, symbol, delay, REFERENCE_SUPPORT).unwrap()
    }

    fn with_support(row: &Syllable, symbol: char, delay: f64, support: f32) -> Option<Hold> {
        let mut score = Score::default();
        score.voice.model = "physical".into();
        score.voice.profile = Some(PhysicalProfile::Heart);
        score.voice.vibrato_delay = delay;
        score.voice.support = support;
        let phone = Phone {
            symbol,
            ..Phone::default()
        };
        let span = Span {
            start: 0,
            end: 3 * SAMPLE_RATE as usize,
            offglide_samples: None,
            symbol,
            stress: 0.0,
            syllabic: false,
            aspiration: false,
        };
        Hold::new(&score, &phone, span, row, &RowTimes::default(), &[], true)
    }

    #[test]
    fn steady_hold_develops_vibrato_earlier_without_adding_a_second_level_cycle() {
        let row = Syllable {
            pitch: vec![57.0],
            ..Syllable::default()
        };
        let trial = held(&row, 'ɑ', 0.19);
        let mut stock = held(&row, 'ɑ', 0.19);
        stock.steady_vibrato = 0.0;
        let target = Targets {
            sung: 1.0,
            vibrato: 0.6,
            vibrato_rate: 5.4,
            ..Targets::default()
        };
        let (mut old, mut new) = (target, target);
        let mut phase = 0.4;
        let mut other_phase = phase;
        let sample = (SAMPLE_RATE as usize) / 2;
        stock.shape(sample, &mut old, &mut phase);
        trial.shape(sample, &mut new, &mut other_phase);
        assert!(new.vibrato > old.vibrato);
        assert!(new.vibrato <= target.vibrato);
        assert_eq!(phase, other_phase);

        let (mut old, mut new) = (target, target);
        assert_eq!(stock.vibrato(&mut old, 0.4, phase), 1.0);
        assert_eq!(trial.vibrato(&mut new, 0.4, phase), 0.0);
        assert_ne!(old.gain, target.gain);
        assert_eq!(new.gain, target.gain);
        assert_eq!(new.tension, old.tension);
    }

    #[test]
    fn written_dynamics_vibrato_turns_and_diphthongs_keep_the_previous_gesture() {
        let ordinary = Syllable {
            pitch: vec![57.0],
            ..Syllable::default()
        };
        for row in [
            Syllable {
                gain: Curve(vec![(0.0, -6.0), (1.0, 0.0)]),
                ..ordinary.clone()
            },
            Syllable {
                vibrato: Some(Curve::constant(0.6)),
                ..ordinary.clone()
            },
            Syllable {
                vibrato_rate: Some(Curve(vec![(0.0, 4.0), (1.0, 6.0)])),
                ..ordinary.clone()
            },
            Syllable {
                pitch: vec![57.0, 59.0],
                ..ordinary.clone()
            },
        ] {
            assert_eq!(held(&row, 'ɑ', 0.19).steady_vibrato, 0.0);
        }
        assert_eq!(held(&ordinary, 'A', 0.19).steady_vibrato, 0.0);
    }

    #[test]
    fn a_long_delay_keeps_the_previous_level_gesture() {
        let row = Syllable {
            pitch: vec![57.0],
            ..Syllable::default()
        };
        assert!(held(&row, 'ɑ', 2.60).steady_vibrato > 0.0);
        assert_eq!(held(&row, 'ɑ', 2.77).steady_vibrato, 0.0);
    }

    #[test]
    fn automatic_level_modulation_follows_hold_support_continuously() {
        let row = Syllable {
            pitch: vec![57.0],
            ..Syllable::default()
        };
        let gain = |support| {
            let mut target = Targets {
                sung: 1.0,
                ..Targets::default()
            };
            with_support(&row, 'ɑ', 0.19, support)
                .map_or(1.0, |hold| hold.vibrato(&mut target, 0.4, 0.5))
        };
        assert_eq!(gain(0.0), 1.0);
        assert!((gain(0.00001) - 1.0).abs() < 0.0001);
        assert!((gain(REFERENCE_SUPPORT / 2.0) - 0.5).abs() < f32::EPSILON);
        assert_eq!(gain(REFERENCE_SUPPORT), 0.0);
    }
}

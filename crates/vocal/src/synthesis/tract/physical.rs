//! A self-excited voice. The performance requests a pitch and an effort.
//! A pressure difference drives two layers of tissue, the resulting flow
//! drives the tract and the returning waves load the folds on the next step.

mod airflow;
mod areas;
mod chest;
mod folds;
mod geometry;
mod live;
mod oral_jet;
mod pressure_preparation;
mod waveguide;

use super::{
    articulation::nasal, mix, smooth, Articulation, Motion, Noise, Plan, Sound, Span, Time, Tone,
    Voice,
};
use crate::synthesis::Larynx;
use geometry::{Dimensions, Geometry, Gesture};
pub use live::{
    physical_tract_impulse, PhysicalControlError, PhysicalControls, PhysicalJet, PhysicalJetTarget,
    PhysicalProbe, PhysicalTractRadiation, PhysicalVoice, PhysicalWaveguideControls,
    PHYSICAL_TRACT_SAMPLE_RATE, PHYSICAL_WAVEGUIDE_SECTIONS,
};
use oral_jet::OralJet;
pub use pressure_preparation::PressurePreparation;
pub use waveguide::response::{PhysicalTractResponse, PhysicalTractSensitivity};
use waveguide::Airway;

const RATE: f32 = 2.0 * super::RATE;

/// Fast inline `log2(x)` for positive finite `f32`, accurate to ~3e-7 (>125 dB SNR).
#[inline(always)]
fn fast_log2_f32(x: f32) -> f32 {
    let bits = x.to_bits();
    let exp = ((bits >> 23) as i32) - 127;
    let mut m_bits = (bits & 0x007f_ffff) | 0x3f80_0000;
    let mut e = exp as f32;
    if m_bits > 0x3fb5_04f3 {
        // m > sqrt(2): halve m and increment exponent
        m_bits -= 0x0080_0000;
        e += 1.0;
    }
    let m = f32::from_bits(m_bits);
    let u = (m - 1.0) / (m + 1.0);
    let u2 = u * u;
    let poly = 1.0 + u2 * (1.0 / 3.0 + u2 * (1.0 / 5.0 + u2 * (1.0 / 7.0)));
    e + (2.0 * std::f32::consts::LOG2_E) * u * poly
}

/// Fast inline `2^x` for `f32` in `[-100, 100]`, accurate to ~3e-7 (>125 dB SNR).
#[inline(always)]
fn fast_exp2_f32(x: f32) -> f32 {
    let xi = x.floor();
    let f = x - xi;
    let k = xi as i32;
    let p = 1.0
        + f * (0.693_147_2
            + f * (0.240_226_5
                + f * (0.055_504_11
                    + f * (0.009_618_129 + f * 0.001_333_355_8))));
    let scale = f32::from_bits(((k + 127) as u32) << 23);
    scale * p
}

#[derive(Default)]
struct Radiation {
    history: [f32; 7],
    mean: f32,
}

impl Radiation {
    fn push(&mut self, output: f32) {
        self.history.rotate_left(1);
        self.history[6] = output;
    }

    fn push_pair(&mut self, [earlier, later]: [f32; 2]) {
        let [_, _, c, d, e, f, g] = self.history;
        self.history = [c, d, e, f, g, earlier, later];
    }

    fn sample(&mut self) -> f32 {
        // Seven-tap half-band filter. The two zero coefficients are omitted.
        let [a, _, c, middle, e, _, g] = self.history;
        let pressure = 0.52 * middle + 0.28 * (c + e) - 0.04 * (a + g);
        self.mean = mix(self.mean, pressure, 0.015);
        pressure - self.mean
    }
}

#[derive(Default)]
struct BreathNoise {
    turbulence: f32,
    aspiration: f32,
}

impl BreathNoise {
    fn filter(&mut self, white: f32, leakage: f32, aspiration: f32) -> f32 {
        self.turbulence = mix(self.turbulence, white, 0.21);
        self.aspiration = mix(self.aspiration, self.turbulence, 0.116);
        leakage * mix(self.turbulence, white, 0.15) + aspiration * self.aspiration
    }
}

/// Muscle movements have inertia. Use the same fluctuations as the
/// formant voice and smooth them again before moving a tube wall.
#[derive(Default)]
struct Muscles {
    jaw: f32,
    tongue: f32,
    pulse: f32,
    slow: f32,
}

impl Muscles {
    fn follow(&mut self, motion: Motion) {
        let follow = |last, drive, speed| mix(last, drive, speed).clamp(-2.0, 2.0);
        self.jaw = follow(self.jaw, motion.jaw * 73.0, 0.0018);
        self.tongue = follow(self.tongue, motion.tongue * 78.0, 0.0014);
        self.pulse = follow(self.pulse, motion.fast * 45.0, 0.004);
        self.slow = follow(self.slow, motion.slow * 98.0, 0.0016);
    }
}

pub(super) struct Physical {
    larynx: Larynx,
    airway: Airway,
    oral_jet: OralJet,
    sibilance: f32,
    dimensions: Dimensions,
    target: Geometry,
    current: Geometry,
    muscles: Muscles,
    clock: u32,
    pressure: f32,
    level: f32,
    adduction: f32,
    flutter: f32,
    breath_noise: BreathNoise,
    radiation: Radiation,
    last_hz_bits: u32,
    last_balance: f32,
    last_voicing_bits: u32,
    last_voicing_pow: f32,
}

impl super::Instrument for Physical {
    type Gesture = Gesture;
    const PARALLEL_NOISE_DRAWS: Option<usize> = Some(2);
    const NEEDS_TRACT: bool = false;

    fn new(voice: &Voice) -> Self {
        let larynx = voice.physical_larynx();
        let scale = voice.tract_scale();
        Self {
            larynx,
            airway: Airway::new(larynx, scale, voice.lungs),
            oral_jet: OralJet::new(scale),
            sibilance: voice.sibilance,
            dimensions: Dimensions::new(voice.anatomy.unwrap_or_default()),
            target: Geometry::default(),
            current: Geometry::default(),
            muscles: Muscles::default(),
            clock: 0,
            pressure: 0.0,
            level: 1.0,
            adduction: larynx.adduction,
            flutter: 0.0,
            breath_noise: BreathNoise::default(),
            radiation: Radiation::default(),
            last_hz_bits: u32::MAX,
            last_balance: 1.0,
            last_voicing_bits: 0.0_f32.to_bits(),
            last_voicing_pow: 0.0,
        }
    }

    fn rest(&mut self, voice: &Voice, seconds: f32) {
        let mut next = Self::new(voice);
        next.airway.breathe(&self.airway, seconds);
        *self = next;
    }

    fn gesture(plan: &Plan, index: usize, phone: &Articulation) -> Gesture {
        Gesture::new(plan, index, phone)
    }

    fn jet_gain(&self, gesture: &Gesture) -> f32 {
        self.airway.jet_gain() * gesture.obstacle() * gesture.oral_jet.empirical_gain()
    }

    fn radiate(
        &mut self,
        gesture: &Gesture,
        time: Time,
        sound: &Sound,
        tone: &Tone,
        noise: &mut Noise,
    ) -> f32 {
        self.muscles.follow(tone.motion);
        self.articulate(gesture, time, sound, tone);
        let controls = tone.controls;
        let breath = controls.breath;
        let voicing = sound.voicing.clamp(0.0, 1.18);
        let strength = voicing.min(1.0);

        self.drive(gesture, time, sound, tone, strength);

        let jet = gesture.aspiration() * sound.aspiration * (1.0 + 1.1 * (1.0 - strength).powi(2));
        let flow = self.larynx.relative_flow();
        // Air passing the separated folds has a softer spectrum than
        // leakage at contact. Both sources travel through the same tract.
        let mut leakage = flow * (0.00042 + 0.008 * breath + 0.01 * sound.air);
        let opening = smooth((0.56 - self.adduction) / 0.56);
        let whisper = smooth((breath - 0.25) / 0.75);
        let mut aspiration = flow * (0.78 * jet + 0.32 * whisper + 0.061 * opening);
        // Ease contact and drive together before the vowel takes over.
        let h = gesture.h_opening(time) * self.larynx.h_opening;
        let mut pressure = self.pressure * (1.0 - 0.16 * h);
        let mut adduction = (self.adduction - 0.28 * h).max(0.0);
        let mut tension = tone.tension * 0.57;
        let mut weight = self.larynx.weight + 0.76 * tone.density - 0.36 * breath;
        if let Some(frame) = &tone.direction {
            pressure = (pressure * frame.pressure_ratio).min(2000.0);
            adduction = (adduction + frame.adduction).clamp(0.0, 1.0);
            tension += frame.tension;
            weight += frame.weight;
            leakage *= frame.leakage_ratio;
            aspiration += flow * frame.aspiration;
        }
        let spread = tone.direction.map_or(0.0, |frame| frame.spread);
        self.airway.spread = (self.larynx.spread + spread).clamp(0.0, 1.0);
        let obstacle = gesture.oral_jet;
        let jet_active = self.oral_jet.active(obstacle);
        if jet_active {
            self.oral_jet.shape(self.airway.oral_tube());
        }
        let mut pressures = [0.0; 2];
        for sample in &mut pressures {
            let white = noise.sample();
            let turbulence = self.breath_noise.filter(white, leakage, aspiration);
            self.flutter = mix(self.flutter, white, 0.006);
            let flutter = (0.019 + 0.45 * controls.roughness) * self.flutter;
            *sample = self.airway.step(
                tone.hz * (1.0 + flutter),
                pressure * (1.0 + 0.52 * self.flutter),
                adduction,
                tension,
                weight,
                turbulence,
            );
            if jet_active {
                let (speed, width) = self.airway.oral_jet();
                self.oral_jet
                    .step(obstacle, time, speed, width, white, self.sibilance);
            }
        }

        self.radiation.push_pair(pressures);
        let mouth = self.radiation.sample();
        // Radiation differentiates the flow. Balance its rise with pitch
        // before applying the written level, preserving the actual dynamics.
        let hz_bits = tone.hz.to_bits();
        let balance = if hz_bits == self.last_hz_bits {
            self.last_balance
        } else {
            let b = fast_exp2_f32(1.22 * fast_log2_f32(210.0 / tone.hz)).clamp(0.23, 3.15);
            self.last_hz_bits = hz_bits;
            self.last_balance = b;
            b
        };
        let voicing_bits = voicing.to_bits();
        let voicing_pow = if voicing_bits == self.last_voicing_bits {
            self.last_voicing_pow
        } else {
            let vp = if voicing == 0.0 {
                0.0
            } else if voicing == 1.0 {
                1.0
            } else {
                fast_exp2_f32(0.86 * fast_log2_f32(voicing))
            };
            self.last_voicing_bits = voicing_bits;
            self.last_voicing_pow = vp;
            vp
        };
        let level = voicing_pow * (1.0 - 0.74 * breath) + 0.49 * sound.aspiration;
        self.level = mix(self.level, gesture.level(time), 0.017);
        let voiced = mouth * level * balance * self.level;
        let turbulent = self.oral_jet.output();
        if let Some(frame) = &tone.direction {
            voiced * super::amplitude(frame.voice_db) + turbulent * super::amplitude(frame.jet_db)
        } else {
            voiced + turbulent
        }
    }
}

impl Physical {
    fn drive(&mut self, gesture: &Gesture, time: Time, sound: &Sound, tone: &Tone, strength: f32) {
        let controls = tone.controls;
        let vibrato = controls.vibrato_offset.clamp(-0.55, 0.55);
        let sustain = gesture.sustain(time, sound, tone);
        let pulse = self.muscles.pulse;
        let slow = self.muscles.slow;

        // Maintain some pressure behind a closure. Let pressure and
        // contact change together without locking either to pitch.
        let effort = 1.0
            + 0.114 * tone.tension
            + 0.088 * tone.projection
            + 0.068 * (controls.gain - 1.0)
            + sustain * (0.008 * pulse + 0.018 * slow + 0.012 * vibrato);
        let aspirated = smooth(sound.aspiration / 0.6);
        let abduction = gesture.unvoiced() * (1.0 - strength);
        let pressure = self.larynx.pressure
            * effort.clamp(0.53, 1.4)
            * (mix(0.79, 1.0, strength) + 0.11 * abduction)
            * (1.0 - 0.14 * aspirated);
        let contact =
            0.026 * pulse + 0.015 * slow + 0.02 * vibrato + 0.07 * tone.tension.clamp(-0.67, 0.67)
                - 0.061 * controls.support;
        let adduction = self.larynx.adduction + 0.082 * tone.tension + 0.05 * tone.density
            - 0.12 * controls.breath
            - 0.84 * smooth((controls.breath - 0.31) / 0.69)
            - 0.36 * abduction
            - gesture.oral_abduction(time)
            - 0.45 * aspirated
            - 0.044 * sound.softness
            + sustain * contact;
        self.pressure = mix(self.pressure, pressure, 0.016);
        self.adduction = mix(self.adduction, adduction.clamp(0.0, 1.0), 0.016);
    }

    fn articulate(&mut self, gesture: &Gesture, time: Time, sound: &Sound, tone: &Tone) {
        // The tongue and lips have slower targets, but a held tube
        // coefficient would modulate the radiated flow at the control
        // rate. Move the walls at the full output rate, even in a stop.
        if time.elapsed == 0.0 || self.clock.is_multiple_of(12) {
            self.target = gesture.at(time, sound, tone, &self.muscles, &self.dimensions);
        }
        if self.clock == 0 {
            self.current = self.target;
        } else {
            self.current.approach_rate(&self.target, 0.094);
        }
        self.airway
            .shape(&self.current.width, self.current.velum, self.clock == 0);
        self.clock += 1;
    }
}

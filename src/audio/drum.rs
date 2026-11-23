//! Synthesized drum voices in the classic analog style.
//!
//! A [`DrumModel`] is a copyable recipe: which drum and its one parameter.
//! A [`DrumState`] renders one hit of it, one sample at a time, so every
//! pitch drop and decay moves at audio rate and the output does not depend on
//! the block size. Rendering never allocates.
//!
//! The recipes follow the Roland TR-808 and TR-909 circuits as commonly
//! analysed (Gordon Reid, "Synth Secrets" parts 34-41, Sound On Sound
//! 2002; Kurt Werner, "The TR-808 Cymbal: a Physically-Informed,
//! Circuit-Bendable, Digital Model", ICMC 2014):
//!
//! - kick: a sine whose pitch falls exponentially from a high start to its body
//!   pitch, a short noise click, and an exponential decay. `drive` raises the
//!   start pitch, shortens the decay and saturates the body.
//! - snare: two sine partials with a short pitch drop, plus band-passed noise
//!   with its own, longer decay.
//! - clap: band-passed noise in four bursts about 10 ms apart, then a tail.
//! - hat: six square oscillators at inharmonic ratios mixed with noise,
//!   through a high-pass filter, with a short exponential decay.
//! - tom: a sine with a pitch drop and a soft click.
//! - cymbal: the hat's metallic cluster with more noise and a long decay.
//!
//! Every voice ends through a DC blocker and stops once its envelope is 80 dB
//! below its start, so it ends without a click and carries no DC.

use std::f64::consts::PI;

/// The cymbal variants of [`DrumModel::Cymbal`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CymbalKind {
    Crash,
    Ride,
}

/// One drum voice: which drum, and the parameter its constructor receives.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum DrumModel {
    /// `kick(drive)`, `drive` from 0 to 1.
    Kick { drive: f32 },
    /// `snare(tone)`, `tone` from 0 to 1.
    Snare { tone: f32 },
    /// The kit's hand clap.
    Clap,
    /// `hat(decay)`, `decay` in seconds: the time the hat takes to fall by
    /// 40 dB. A short decay is a closed hat, a long one an open hat.
    Hat { decay: f32 },
    /// A tom whose pitch falls from `start_hz` towards `end_hz`.
    Tom { start_hz: f32, end_hz: f32 },
    /// A crash or ride cymbal.
    Cymbal { kind: CymbalKind },
}

impl DrumModel {
    /// The kick of `kick(drive)`.
    pub fn kick(drive: f64) -> Self {
        DrumModel::Kick { drive: drive.clamp(0.0, 1.0) as f32 }
    }

    /// The snare of `snare(tone)`.
    pub fn snare(tone: f64) -> Self {
        DrumModel::Snare { tone: tone.clamp(0.0, 1.0) as f32 }
    }

    /// The hat of `hat(decay)`.
    pub fn hat(decay: f64) -> Self {
        DrumModel::Hat { decay: decay.clamp(0.005, 1.0) as f32 }
    }

    /// A tom that falls from `start_hz` towards `end_hz`.
    pub fn tom(start_hz: f64, end_hz: f64) -> Self {
        DrumModel::Tom {
            start_hz: start_hz.clamp(20.0, 2000.0) as f32,
            end_hz: end_hz.clamp(20.0, 2000.0) as f32,
        }
    }

    /// The oscillator shape closest to this drum's sound. A track reports it
    /// as its waveform.
    pub fn waveform(self) -> crate::audio::Waveform {
        use crate::audio::Waveform;
        match self {
            DrumModel::Kick { .. } | DrumModel::Tom { .. } => Waveform::Sine,
            DrumModel::Snare { .. } => Waveform::Triangle,
            DrumModel::Clap | DrumModel::Hat { .. } | DrumModel::Cymbal { .. } => Waveform::Square,
        }
    }

    /// Voices in the same choke group on one track cut each other off, the
    /// way a closed hat stops an open hat.
    pub fn choke_group(self) -> Option<u8> {
        match self {
            DrumModel::Hat { .. } => Some(1),
            _ => None,
        }
    }
}

/// Peak output of every voice at full velocity, before the track's gain.
/// It matches the level of the engine's other VoiceManager voices.
const VOICE_PEAK: f32 = 0.3;

/// The envelope level, relative to its start, at which a voice stops.
const END_LEVEL: f32 = 1e-4;

/// Frequencies of the six square oscillators of the TR-808 cymbal and hat
/// (Werner 2014, table 1). Their ratios are inharmonic, so the cluster
/// sounds metallic and has no clear pitch.
const METAL_HZ: [f64; 6] = [205.3, 304.4, 369.6, 522.7, 540.0, 800.0];

/// Per-sample multiplier of an exponential decay that falls by 60 dB in
/// `t60` seconds.
fn decay_per_sample(t60: f64, sample_rate: f64) -> f32 {
    (-6.907_755 / (t60.max(1e-4) * sample_rate)).exp() as f32
}

/// Per-sample multiplier of an exponential decay with time constant `tau`.
fn tau_per_sample(tau: f64, sample_rate: f64) -> f64 {
    (-1.0 / (tau.max(1e-6) * sample_rate)).exp()
}

/// A biquad filter (RBJ cookbook), direct form I.
#[derive(Debug, Clone, Copy, Default)]
struct Biquad {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    x1: f32,
    x2: f32,
    y1: f32,
    y2: f32,
}

impl Biquad {
    fn from_coefficients(b0: f64, b1: f64, b2: f64, a0: f64, a1: f64, a2: f64) -> Self {
        Self {
            b0: (b0 / a0) as f32,
            b1: (b1 / a0) as f32,
            b2: (b2 / a0) as f32,
            a1: (a1 / a0) as f32,
            a2: (a2 / a0) as f32,
            ..Self::default()
        }
    }

    fn highpass(hz: f64, q: f64, sample_rate: f64) -> Self {
        let w = 2.0 * PI * (hz / sample_rate).min(0.49);
        let (sin, cos) = w.sin_cos();
        let alpha = sin / (2.0 * q);
        Self::from_coefficients(
            (1.0 + cos) / 2.0,
            -(1.0 + cos),
            (1.0 + cos) / 2.0,
            1.0 + alpha,
            -2.0 * cos,
            1.0 - alpha,
        )
    }

    /// A band-pass filter with 0 dB gain at its centre.
    fn bandpass(hz: f64, q: f64, sample_rate: f64) -> Self {
        let w = 2.0 * PI * (hz / sample_rate).min(0.49);
        let (sin, cos) = w.sin_cos();
        let alpha = sin / (2.0 * q);
        Self::from_coefficients(alpha, 0.0, -alpha, 1.0 + alpha, -2.0 * cos, 1.0 - alpha)
    }

    /// A filter that passes its input unchanged.
    fn pass() -> Self {
        Self { b0: 1.0, ..Self::default() }
    }

    #[inline]
    fn process(&mut self, x: f32) -> f32 {
        let y = self.b0 * x + self.b1 * self.x1 + self.b2 * self.x2 - self.a1 * self.y1 - self.a2 * self.y2;
        self.x2 = self.x1;
        self.x1 = x;
        self.y2 = self.y1;
        self.y1 = y;
        y
    }
}

/// PolyBLEP correction for a step at phase 0 (Välimäki and Huovilainen,
/// "Antialiasing Oscillators in Subtractive Synthesis", IEEE SPM 2007).
#[inline]
fn poly_blep(t: f64, dt: f64) -> f64 {
    if t < dt {
        let t = t / dt;
        2.0 * t - t * t - 1.0
    } else if t > 1.0 - dt {
        let t = (t - 1.0) / dt;
        t * t + 2.0 * t + 1.0
    } else {
        0.0
    }
}

/// A band-limited square wave at `phase` (0..1).
#[inline]
fn square(phase: f64, dt: f64) -> f64 {
    let naive = if phase < 0.5 { 1.0 } else { -1.0 };
    let half = if phase < 0.5 { phase + 0.5 } else { phase - 0.5 };
    naive + poly_blep(phase, dt) - poly_blep(half, dt)
}

/// One hit of a [`DrumModel`], rendered sample by sample.
#[derive(Debug, Clone, Copy)]
pub struct DrumState {
    active: bool,
    /// Samples rendered since the hit started.
    age: u32,
    /// Overall gain: level of the model times velocity.
    gain: f32,
    /// Multiplies every oscillator frequency. A pitch bend sets it.
    pitch_ratio: f64,

    // Body: up to two sine partials with a shared exponential pitch drop.
    body_phase: [f64; 2],
    body_end_hz: [f64; 2],
    body_sweep_hz: [f64; 2],
    pitch_env: f64,
    pitch_mul: f64,
    body_env: [f32; 2],
    body_mul: [f32; 2],
    /// Saturation of the body: `tanh(drive · x) / tanh(drive)`. 0 is clean.
    drive: f32,
    drive_norm: f32,
    sample_rate: f64,

    // Click: a short burst of high-passed noise.
    click_env: f32,
    click_mul: f32,
    click_hp: Biquad,

    // Noise layer and its envelope.
    noise_state: u32,
    noise_env: f32,
    noise_mul: f32,
    noise_filter: Biquad,
    noise_filter2: Biquad,

    // Metallic cluster of six squares, mixed with `metal_noise` of noise.
    metal_phase: [f64; 6],
    metal_inc: [f64; 6],
    metal_mix: f32,
    metal_noise: f32,
    metal_env: f32,
    metal_mul: f32,
    metal_hp: Biquad,
    metal_hp2: Biquad,

    // Clap: bursts of the noise envelope, then a tail.
    burst_spacing: u32,
    bursts_left: u32,
    burst_mul: f32,
    tail_env: f32,
    tail_level: f32,
    tail_mul: f32,

    /// Fades the whole voice out when a voice in its choke group starts.
    choke_env: f32,
    choke_mul: f32,

    // DC blocker: a one-pole high-pass at 10 Hz.
    dc_x1: f32,
    dc_y1: f32,
    dc_r: f32,
}

impl Default for DrumState {
    fn default() -> Self {
        Self {
            active: false,
            age: 0,
            gain: 0.0,
            pitch_ratio: 1.0,
            body_phase: [0.0; 2],
            body_end_hz: [0.0; 2],
            body_sweep_hz: [0.0; 2],
            pitch_env: 0.0,
            pitch_mul: 0.0,
            body_env: [0.0; 2],
            body_mul: [0.0; 2],
            drive: 0.0,
            drive_norm: 1.0,
            sample_rate: 44100.0,
            click_env: 0.0,
            click_mul: 0.0,
            click_hp: Biquad::pass(),
            noise_state: 0x1234_5678,
            noise_env: 0.0,
            noise_mul: 0.0,
            noise_filter: Biquad::pass(),
            noise_filter2: Biquad::pass(),
            metal_phase: [0.0; 6],
            metal_inc: [0.0; 6],
            metal_mix: 0.0,
            metal_noise: 0.0,
            metal_env: 0.0,
            metal_mul: 0.0,
            metal_hp: Biquad::pass(),
            metal_hp2: Biquad::pass(),
            burst_spacing: 0,
            bursts_left: 0,
            burst_mul: 0.0,
            tail_env: 0.0,
            tail_level: 0.0,
            tail_mul: 0.0,
            choke_env: 1.0,
            choke_mul: 1.0,
            dc_x1: 0.0,
            dc_y1: 0.0,
            dc_r: 0.0,
        }
    }
}

impl DrumState {
    /// A silent state whose noise generator starts from `seed`.
    pub fn with_seed(seed: u32) -> Self {
        Self { noise_state: seed | 1, ..Self::default() }
    }

    /// Whether the hit is still sounding.
    pub fn is_active(&self) -> bool {
        self.active
    }

    /// Start a hit of `model` at `velocity` (0 to 1). The noise generator
    /// keeps running from the previous hit, so repeated hits differ slightly,
    /// as on an analog machine.
    pub fn trigger(&mut self, model: DrumModel, velocity: f64, sample_rate: f64) {
        let noise_state = self.noise_state;
        *self = Self { noise_state, ..Self::default() };
        let sr = sample_rate.max(1.0);
        self.sample_rate = sr;
        self.active = true;
        self.dc_r = (1.0 - 2.0 * PI * 10.0 / sr) as f32;
        let velocity = velocity.clamp(0.0, 1.0) as f32;

        let level = match model {
            DrumModel::Kick { drive } => {
                let d = drive as f64;
                let end = 45.0 + 15.0 * d;
                let start = end * (4.0 + 4.0 * d);
                self.set_body(0, end, start - end, 1.0, 0.60 - 0.30 * d, sr);
                self.set_pitch_drop(0.016 - 0.006 * d, sr);
                self.drive = (1.0 + 2.5 * d) as f32;
                self.drive_norm = 1.0 / self.drive.tanh();
                self.set_click(0.0007, 1.0, 1500.0, sr);
                0.75
            }
            DrumModel::Snare { tone } => {
                let t = tone as f64;
                let f1 = 170.0 + 70.0 * t;
                let f2 = f1 * 1.65;
                self.set_body(0, f1, f1 * 0.5, 1.0, 0.11 + 0.06 * t, sr);
                self.set_body(1, f2, f2 * 0.5, 0.55, 0.07 + 0.04 * t, sr);
                self.set_pitch_drop(0.006, sr);
                self.set_noise(0.20 + 0.12 * t, 1.0, sr);
                self.noise_filter = Biquad::bandpass(2500.0 + 2500.0 * t, 0.55, sr);
                self.noise_filter2 = Biquad::highpass(900.0, 0.707, sr);
                0.43
            }
            DrumModel::Clap => {
                self.set_noise(0.0, 1.0, sr);
                self.noise_env = 1.0;
                self.noise_mul = tau_per_sample(0.0022, sr) as f32;
                self.burst_mul = self.noise_mul;
                self.burst_spacing = (0.0095 * sr) as u32;
                self.bursts_left = 3;
                self.tail_level = 0.45;
                self.tail_mul = decay_per_sample(0.32, sr);
                self.noise_filter = Biquad::bandpass(1150.0, 1.1, sr);
                self.noise_filter2 = Biquad::highpass(500.0, 0.707, sr);
                1.33
            }
            DrumModel::Hat { decay } => {
                // `decay` is the time to fall by 40 dB, so 60 dB takes 1.5 times as long.
                self.set_metal(1.5 * decay as f64, 0.55, 7000.0, sr);
                0.87
            }
            DrumModel::Tom { start_hz, end_hz } => {
                let end = end_hz as f64;
                let start = start_hz as f64;
                self.set_body(0, end, (start - end) * 1.15, 1.0, (40.0 / end).clamp(0.28, 0.6), sr);
                self.set_pitch_drop(0.03, sr);
                self.set_click(0.0005, 0.18, 1200.0, sr);
                1.0
            }
            DrumModel::Cymbal { kind } => {
                match kind {
                    CymbalKind::Crash => {
                        self.set_metal(1.8, 0.75, 4000.0, sr);
                        0.47
                    }
                    CymbalKind::Ride => {
                        self.set_metal(1.2, 0.6, 5000.0, sr);
                        0.6
                    }
                }
            }
        };
        self.gain = VOICE_PEAK * level * velocity;
    }

    fn set_body(&mut self, i: usize, end_hz: f64, sweep_hz: f64, level: f32, t60: f64, sr: f64) {
        self.body_end_hz[i] = end_hz;
        self.body_sweep_hz[i] = sweep_hz.max(0.0);
        self.body_env[i] = level;
        self.body_mul[i] = decay_per_sample(t60, sr);
        self.body_phase[i] = 0.0;
    }

    fn set_pitch_drop(&mut self, tau: f64, sr: f64) {
        self.pitch_env = 1.0;
        self.pitch_mul = tau_per_sample(tau, sr);
    }

    fn set_click(&mut self, tau: f64, level: f32, hp_hz: f64, sr: f64) {
        self.click_env = level;
        self.click_mul = tau_per_sample(tau, sr) as f32;
        self.click_hp = Biquad::highpass(hp_hz, 0.707, sr);
    }

    fn set_noise(&mut self, t60: f64, level: f32, sr: f64) {
        self.noise_env = level;
        self.noise_mul = decay_per_sample(t60, sr);
    }

    fn set_metal(&mut self, t60: f64, noise: f32, hp_hz: f64, sr: f64) {
        for (i, hz) in METAL_HZ.iter().enumerate() {
            self.metal_inc[i] = hz / sr;
            // Spread the start phases so the squares do not all switch at once.
            self.metal_phase[i] = (i as f64 * 0.618_034).fract();
        }
        self.metal_mix = 1.0;
        self.metal_noise = noise;
        self.metal_env = 1.0;
        self.metal_mul = decay_per_sample(t60, sr);
        self.metal_hp = Biquad::highpass(hp_hz, 0.707, sr);
        self.metal_hp2 = Biquad::highpass(hp_hz, 0.707, sr);
    }

    /// Multiply every oscillator frequency by `ratio` from the next sample on.
    pub fn set_pitch_ratio(&mut self, ratio: f64) {
        self.pitch_ratio = if ratio.is_finite() && ratio > 0.0 { ratio } else { 1.0 };
    }

    /// Fade the hit out over about 5 ms. A voice in the same choke group calls
    /// this when it starts.
    pub fn choke(&mut self) {
        if self.active {
            self.choke_mul = tau_per_sample(0.001, self.sample_rate) as f32;
        }
    }

    #[inline]
    fn next_noise(&mut self) -> f32 {
        // xorshift32
        let mut x = self.noise_state;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.noise_state = x;
        (x as f32 / u32::MAX as f32) * 2.0 - 1.0
    }

    /// The loudest envelope that is still running, relative to its start.
    fn envelope_level(&self) -> f32 {
        let body = self.body_env[0].max(self.body_env[1]);
        let noise = self.noise_env.max(self.tail_env);
        body.max(noise).max(self.metal_env).max(self.click_env) * self.choke_env
    }

    /// Render the next `out.len()` samples of the hit, overwriting `out`.
    /// Writes silence once the hit has ended.
    pub fn render(&mut self, out: &mut [f32]) {
        for sample in out.iter_mut() {
            if !self.active {
                *sample = 0.0;
                continue;
            }
            *sample = self.next_sample();
        }
    }

    #[inline]
    fn next_sample(&mut self) -> f32 {
        let sr = self.sample_rate;
        let mut x = 0.0f32;

        // Body partials with the shared pitch drop.
        if self.body_env[0] > 0.0 || self.body_env[1] > 0.0 {
            let mut body = 0.0f32;
            for i in 0..2 {
                if self.body_env[i] <= 0.0 {
                    continue;
                }
                let hz = (self.body_end_hz[i] + self.body_sweep_hz[i] * self.pitch_env) * self.pitch_ratio;
                body += (2.0 * PI * self.body_phase[i]).sin() as f32 * self.body_env[i];
                self.body_phase[i] += hz / sr;
                if self.body_phase[i] >= 1.0 {
                    self.body_phase[i] -= 1.0;
                }
                self.body_env[i] *= self.body_mul[i];
            }
            self.pitch_env *= self.pitch_mul;
            if self.drive > 0.0 {
                body = (body * self.drive).tanh() * self.drive_norm;
            }
            x += body;
        }

        if self.click_env > END_LEVEL {
            let n = self.next_noise();
            x += self.click_hp.process(n) * self.click_env;
            self.click_env *= self.click_mul;
        } else {
            self.click_env = 0.0;
        }

        if self.noise_env > 0.0 || self.tail_env > 0.0 {
            let n = self.next_noise();
            let shaped = self.noise_filter2.process(self.noise_filter.process(n));
            x += shaped * (self.noise_env + self.tail_env) * 2.0;
            self.noise_env *= self.noise_mul;
            self.tail_env *= self.tail_mul;
            if self.burst_spacing > 0 && self.bursts_left > 0 && (self.age + 1).is_multiple_of(self.burst_spacing) {
                self.bursts_left -= 1;
                self.noise_env = 1.0;
                if self.bursts_left == 0 {
                    self.tail_env = self.tail_level;
                }
            }
        }

        if self.metal_env > 0.0 {
            let mut cluster = 0.0f64;
            for i in 0..6 {
                let inc = self.metal_inc[i] * self.pitch_ratio;
                cluster += square(self.metal_phase[i], inc);
                self.metal_phase[i] += inc;
                if self.metal_phase[i] >= 1.0 {
                    self.metal_phase[i] -= 1.0;
                }
            }
            let n = self.next_noise();
            let source = (cluster / 6.0) as f32 * self.metal_mix + n * self.metal_noise;
            let shaped = self.metal_hp2.process(self.metal_hp.process(source));
            x += shaped * self.metal_env * 2.0;
            self.metal_env *= self.metal_mul;
        }

        x *= self.choke_env;
        self.choke_env *= self.choke_mul;

        // DC blocker.
        let y = x - self.dc_x1 + self.dc_r * self.dc_y1;
        self.dc_x1 = x;
        self.dc_y1 = y;

        self.age = self.age.saturating_add(1);
        let still_bursting = self.bursts_left > 0;
        if !still_bursting && self.envelope_level() < END_LEVEL {
            self.active = false;
        }
        y * self.gain
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn render(model: DrumModel, block: usize, seconds: f64) -> Vec<f32> {
        let mut state = DrumState::with_seed(99);
        state.trigger(model, 1.0, 44100.0);
        let mut out = vec![0.0; (seconds * 44100.0) as usize];
        for chunk in out.chunks_mut(block) {
            state.render(chunk);
        }
        out
    }

    #[test]
    fn a_hit_renders_the_same_at_any_block_size() {
        for model in [
            DrumModel::kick(0.9),
            DrumModel::snare(0.5),
            DrumModel::Clap,
            DrumModel::hat(0.3),
            DrumModel::tom(170.0, 80.0),
            DrumModel::Cymbal { kind: CymbalKind::Crash },
        ] {
            let a = render(model, 1, 1.0);
            let b = render(model, 64, 1.0);
            let c = render(model, 256, 1.0);
            assert_eq!(a, b, "{model:?} must not depend on the block size");
            assert_eq!(a, c, "{model:?} must not depend on the block size");
        }
    }

    #[test]
    fn a_hit_ends_and_then_stays_silent() {
        let mut state = DrumState::with_seed(3);
        state.trigger(DrumModel::hat(0.05), 1.0, 44100.0);
        let mut out = vec![0.0; 44100];
        state.render(&mut out);
        assert!(!state.is_active(), "a closed hat must end within a second");
        assert!(out[out.len() - 100..].iter().all(|&s| s == 0.0));
    }

    #[test]
    fn a_choked_hit_fades_out_within_10_ms() {
        let mut state = DrumState::with_seed(3);
        state.trigger(DrumModel::hat(0.5), 1.0, 44100.0);
        let mut out = vec![0.0; 441];
        state.render(&mut out);
        state.choke();
        let mut out = vec![0.0; 441];
        state.render(&mut out);
        assert!(!state.is_active(), "a choked hat must end within 10 ms");
        assert!(out[0].abs() > 0.0, "a choke must fade, not cut");
    }
}

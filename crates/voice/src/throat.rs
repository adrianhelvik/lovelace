//! The instrument. Each cycle of the folds sends one pulse through the
//! mouth as it is at that moment, with a puff of turbulence that swells as
//! the folds part. Nothing is looked up from a recording, so any control
//! can move between one cycle and the next.

use std::sync::Arc;

use rustfft::{num_complex::Complex32, Fft, FftPlanner};

use super::bank::{band_hz, AIR, AIR_HZ, BANDS};
use super::glottis::Glottis;
use crate::{life, SAMPLE_RATE};

const SIZE: usize = 1024;
const HALF: usize = SIZE / 2;
/// A pulse begins to open before it closes. This is the only delay.
pub const LATENCY: usize = SIZE / 4;
const RATE: f32 = SAMPLE_RATE as f32;
/// Unvoiced sound is renewed at this interval.
const PUFF: f32 = 0.004;
const RING: usize = 4 * SIZE;
/// Every cycle fades in and out over this many samples. A phase shift spreads
/// a cycle past both ends of its window. Cut off there, it leaves a click
/// that turns to noise as soon as the pitch moves.
const FADE: usize = 96;

/// What the throat needs to know at one instant.
#[derive(Clone, Copy, Debug)]
pub struct Posture {
    /// dB per band, including the overall level.
    pub spectrum: [f32; BANDS],
    /// dB of turbulence relative to each band.
    pub air: [f32; AIR],
    /// Zero for sound without the folds.
    pub hz: f32,
    /// Glottal shape, from pressed (0.3) to breathy (2.7).
    pub rd: f32,
    /// Irregular cycles, from 0 to 1.
    pub roughness: f32,
    /// How exactly cycles repeat, from 0 for a talker to 1 for a singer.
    pub poise: f32,
}

impl Default for Posture {
    fn default() -> Self {
        Self {
            spectrum: [-120.0; BANDS],
            air: [0.0; AIR],
            hz: 0.0,
            rd: 1.0,
            roughness: 0.0,
            poise: 0.0,
        }
    }
}

struct Noise(u32);

impl Noise {
    fn uniform(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0 as i32 as f32 / 2_147_483_648.0
    }

    /// Near enough to a normal distribution for turbulence.
    fn normal(&mut self) -> f32 {
        (self.uniform() + self.uniform() + self.uniform() + self.uniform()) * 0.866
    }
}

pub struct Throat {
    forward: Arc<dyn Fft<f32>>,
    inverse: Arc<dyn Fft<f32>>,
    scratch: Vec<Complex32>,
    tract: Vec<Complex32>,
    puff: Vec<Complex32>,
    bins: Vec<(u8, f32)>,
    air_bins: Vec<(u8, f32)>,
    glottis: Glottis,
    ring: Vec<f32>,
    /// Absolute sample of the next output, and of the next cycle.
    clock: u64,
    next: f64,
    noise: Noise,
    wander: f32,
    beat: bool,
    air: [f32; HALF + 1],
}

fn grid(points: impl Iterator<Item = f32>) -> Vec<(u8, f32)> {
    let points: Vec<f32> = points.collect();
    (0..=HALF)
        .map(|bin| {
            let hz = bin as f32 * RATE / SIZE as f32;
            let i = points
                .partition_point(|&p| p <= hz)
                .clamp(1, points.len() - 1)
                - 1;
            let amount = (hz - points[i]) / (points[i + 1] - points[i]);
            (i as u8, amount.clamp(0.0, 1.0))
        })
        .collect()
}

fn read(levels: &[f32], (i, amount): (u8, f32)) -> f32 {
    let i = usize::from(i);
    levels[i] + amount * (levels[i + 1] - levels[i])
}

/// How freely the phase of a band drifts from cycle to cycle. Measured
/// against the larynx signal, the low harmonics repeat almost exactly.
fn looseness(hz: f32) -> f32 {
    crate::interpolate(
        hz,
        &[
            (0.0, 0.0),
            (700.0, 0.02),
            (2000.0, 0.1),
            (3000.0, 0.18),
            (4000.0, 0.3),
            (6000.0, 0.4),
        ],
    )
}

impl Default for Throat {
    fn default() -> Self {
        Self::new()
    }
}

impl Throat {
    pub fn new() -> Self {
        let mut planner = FftPlanner::new();
        let forward = planner.plan_fft_forward(SIZE);
        let inverse = planner.plan_fft_inverse(SIZE);
        let scratch = forward
            .get_inplace_scratch_len()
            .max(inverse.get_inplace_scratch_len());
        Self {
            forward,
            inverse,
            scratch: vec![Complex32::default(); scratch],
            tract: vec![Complex32::default(); SIZE],
            puff: vec![Complex32::default(); SIZE],
            bins: grid(band_hz()),
            air_bins: grid(AIR_HZ.into_iter()),
            glottis: Glottis::new(),
            ring: vec![0.0; RING],
            clock: 0,
            next: 0.0,
            noise: Noise(0x9e37_79b9),
            wander: 0.0,
            beat: false,
            air: [0.0; HALF + 1],
        }
    }

    /// Fill `output`. `posture` gives the state at an offset into it. Sound
    /// comes out [`LATENCY`] samples after the posture that made it.
    pub fn render(&mut self, output: &mut [f32], mut posture: impl FnMut(usize) -> Posture) {
        for chunk_start in (0..output.len()).step_by(SIZE) {
            let end = (chunk_start + SIZE).min(output.len());
            let horizon = self.clock + (end - chunk_start) as u64;
            while self.next < horizon as f64 {
                let offset = (self.next.max(self.clock as f64) - self.clock as f64) as usize;
                self.cycle(&posture(chunk_start + offset));
            }
            for sample in &mut output[chunk_start..end] {
                let slot = self.clock as usize % RING;
                *sample = std::mem::take(&mut self.ring[slot]);
                self.clock += 1;
            }
        }
    }

    fn cycle(&mut self, posture: &Posture) {
        let voiced = posture.hz > 0.0;
        let mut period = if voiced {
            RATE / posture.hz.clamp(30.0, 2000.0)
        } else {
            PUFF * RATE
        };
        let mut strength = 1.0;
        if voiced {
            // Healthy folds vary by a few tenths of a percent, and a trained
            // singer's by less. The errors add up over many cycles and blur
            // the high harmonics. Rough folds also alternate between a
            // strong and a weak cycle.
            let rough = posture.roughness.clamp(0.0, 1.0);
            let slip = 0.0025 - 0.0020 * posture.poise.clamp(0.0, 1.0);
            self.wander = 0.3 * self.wander + self.noise.normal() * (slip + 0.045 * rough);
            self.beat = !self.beat;
            let turn = if self.beat { 1.0 } else { -1.0 };
            period *= 1.0 + self.wander.clamp(-0.2, 0.2) + 0.09 * rough * turn;
            strength += 0.5 * rough * turn + 1.5 * self.wander;
        }
        self.shape(&posture.spectrum);
        let length = (period.round() as usize).clamp(8, SIZE / 2);
        // Turbulence follows the opening of the folds within each cycle.
        let mut energy = 0.0;
        for i in 0..length {
            let swell = if voiced {
                0.725 + 0.275 * (std::f32::consts::TAU * i as f32 / length as f32).cos()
            } else {
                1.0
            };
            energy += swell * swell;
            self.puff[i] = Complex32::new(self.noise.normal() * swell, 0.0);
        }
        self.puff[length..].fill(Complex32::default());
        let level = (length as f32 / energy).sqrt();
        self.forward
            .process_with_scratch(&mut self.puff, &mut self.scratch);
        for (bin, air) in self.air.iter_mut().enumerate() {
            *air = if voiced {
                10.0_f32
                    .powf(read(&posture.air, self.air_bins[bin]).min(0.0) / 20.0)
                    .min(1.0)
            } else {
                1.0
            };
        }
        let at = self.next.floor();
        let fraction = (self.next - at) as f32;
        let pulse = strength * period.sqrt();
        let slack = 1.0 - 0.95 * posture.poise.clamp(0.0, 1.0);
        let mut drift = 0.0;
        let mut target = 0.0;
        let turn = -std::f32::consts::TAU * (LATENCY as f32 + fraction) / SIZE as f32;
        for bin in 0..=HALF {
            let hz = bin as f32 * RATE / SIZE as f32;
            let air = self.air[bin];
            let mut source = self.puff[bin] * (air * level);
            if voiced {
                // A smooth random phase spreads the high end of a pulse.
                const KNOT: usize = 12;
                if bin % KNOT == 0 {
                    drift = target;
                    target = std::f32::consts::PI * self.noise.uniform();
                }
                let loose = drift + (target - drift) * (bin % KNOT) as f32 / KNOT as f32;
                let phase = self.glottis.phase(posture.rd, hz * period / RATE)
                    + loose * slack * looseness(hz);
                source += Complex32::from_polar(pulse * (1.0 - air * air).max(0.0).sqrt(), phase);
            }
            // Each cycle would leave a step of pressure behind. It can't be
            // heard, but it moves the whole wave when the level changes.
            source *= (hz / 60.0).min(1.0).powi(2);
            // Noise and pulse start together, after the same delay.
            self.puff[bin] =
                source * self.tract[bin] * Complex32::from_polar(1.0, turn * bin as f32);
        }
        self.puff[0].im = 0.0;
        self.puff[HALF].im = 0.0;
        for bin in 1..HALF {
            self.puff[SIZE - bin] = self.puff[bin].conj();
        }
        self.inverse
            .process_with_scratch(&mut self.puff, &mut self.scratch);
        let start = at.max(0.0) as usize;
        for (i, value) in self.puff.iter().enumerate() {
            let edge = (i.min(SIZE - 1 - i) as f32 + 0.5) / FADE as f32;
            let fade = life::smooth(edge) / SIZE as f32;
            self.ring[(start + i) % RING] += value.re * fade;
        }
        self.next += f64::from(period);
    }

    /// A minimum phase response with the given level in every band.
    fn shape(&mut self, spectrum: &[f32; BANDS]) {
        const NEPER: f32 = std::f32::consts::LN_10 / 20.0;
        for bin in 0..=HALF {
            let level = read(spectrum, self.bins[bin]) * NEPER;
            self.tract[bin] = Complex32::new(level, 0.0);
            self.tract[(SIZE - bin) % SIZE] = Complex32::new(level, 0.0);
        }
        self.inverse
            .process_with_scratch(&mut self.tract, &mut self.scratch);
        for (i, z) in self.tract.iter_mut().enumerate() {
            *z *= match i {
                0 | HALF => 1.0,
                _ if i < HALF => 2.0,
                _ => 0.0,
            } / SIZE as f32;
        }
        self.forward
            .process_with_scratch(&mut self.tract, &mut self.scratch);
        for z in &mut self.tract[..=HALF] {
            *z = Complex32::from_polar(z.re.exp(), z.im);
        }
    }
}

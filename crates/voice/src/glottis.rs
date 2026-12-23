//! The shape of one glottal cycle, after Fant, Liljencrants and Lin (1985).
//! One number, Rd, runs from pressed (0.3) to breathy (2.7). A cycle opens
//! slowly and closes suddenly, so its phase is not minimum phase. Leaving
//! that out is one of the reasons a vocoder buzzes.

use rustfft::{num_complex::Complex32, FftPlanner};

/// Harmonic numbers are resolved in quarters, up to the 64th.
const RESOLUTION: usize = 4;
const HARMONICS: usize = 64;
const POINTS: usize = HARMONICS * RESOLUTION + 1;
const SHAPES: usize = 13;
pub const PRESSED: f32 = 0.3;
pub const BREATHY: f32 = 2.7;

pub struct Glottis {
    /// Phase beyond minimum phase, with the closure at time zero.
    phase: Vec<[f32; POINTS]>,
    /// Level in dB, equal for all shapes around the fifth harmonic.
    level: Vec<[f32; POINTS]>,
}

impl Glottis {
    pub fn new() -> Self {
        let mut phase = Vec::with_capacity(SHAPES);
        let mut level = Vec::with_capacity(SHAPES);
        for i in 0..SHAPES {
            let rd = PRESSED + (BREATHY - PRESSED) * i as f32 / (SHAPES - 1) as f32;
            let (p, l) = analyse(&cycle(f64::from(rd)));
            phase.push(p);
            level.push(l);
        }
        Self { phase, level }
    }

    fn blend(table: &[[f32; POINTS]], rd: f32, harmonic: f32) -> f32 {
        let row = (rd.clamp(PRESSED, BREATHY) - PRESSED) / (BREATHY - PRESSED)
            * (SHAPES - 1) as f32;
        let i = (row as usize).min(SHAPES - 2);
        let column = (harmonic * RESOLUTION as f32).min((POINTS - 1) as f32);
        let j = (column as usize).min(POINTS - 2);
        let (u, v) = (row - i as f32, column - j as f32);
        let mix = |r: &[f32; POINTS]| r[j] + v * (r[j + 1] - r[j]);
        mix(&table[i]) * (1.0 - u) + mix(&table[i + 1]) * u
    }

    pub fn phase(&self, rd: f32, harmonic: f32) -> f32 {
        Self::blend(&self.phase, rd, harmonic)
    }

    /// Change in level when the folds move from one posture to another.
    pub fn change(&self, from: f32, to: f32, harmonic: f32) -> f32 {
        Self::blend(&self.level, to, harmonic) - Self::blend(&self.level, from, harmonic)
    }
}

const CYCLE: usize = 4096;

/// One period of flow derivative, rotated so the closure sits at zero.
fn cycle(rd: f64) -> Vec<f64> {
    let ra = ((-1.0 + 4.8 * rd) / 100.0).max(0.003);
    let rk = (22.4 + 11.8 * rd) / 100.0;
    let rg = rk / (4.0 * (0.11 * rd / (0.5 + 1.2 * rk) - ra));
    let peak = 1.0 / (2.0 * rg);
    let close = (peak * (1.0 + rk)).min(0.97);
    let mut decay = 1.0 / ra;
    for _ in 0..80 {
        decay = (1.0 - (-decay * (1.0 - close)).exp()) / ra;
    }
    let omega = std::f64::consts::PI / peak;
    let time = |i: usize| i as f64 / CYCLE as f64;
    let back = |t: f64| {
        -((-decay * (t - close)).exp() - (-decay * (1.0 - close)).exp()) / (decay * ra)
    };
    let returning: f64 = (0..CYCLE)
        .map(time)
        .filter(|&t| t > close)
        .map(back)
        .sum();
    let open = |growth: f64, t: f64| {
        -(growth * (t - close)).exp() * (omega * t).sin() / (omega * close).sin()
    };
    // The net flow over a cycle is zero. Find the growth that balances it.
    let (mut low, mut high) = (-60.0, 200.0);
    for _ in 0..70 {
        let middle = 0.5 * (low + high);
        let area: f64 = (0..CYCLE)
            .map(time)
            .take_while(|&t| t <= close)
            .map(|t| open(middle, t))
            .sum();
        if area + returning > 0.0 {
            low = middle;
        } else {
            high = middle;
        }
    }
    let growth = 0.5 * (low + high);
    let shift = (close * CYCLE as f64) as usize;
    let mut out = vec![0.0; CYCLE];
    for i in 0..CYCLE {
        let t = time(i);
        out[(i + CYCLE - shift) % CYCLE] = if t <= close { open(growth, t) } else { back(t) };
    }
    out
}

/// The high harmonics of a sharp closure all meet one turn after the start.
/// When the folds barely touch, the model hands them over to the moment of
/// opening and their phase winds up without end. A voice keeps one closure.
fn settle(phase: f32, index: usize) -> f32 {
    let turn = std::f32::consts::TAU;
    let high = crate::life::smooth((index as f32 / RESOLUTION as f32 - 3.0) / 5.0);
    let away = phase - turn;
    turn + away + high * (away.clamp(-0.5, 0.5) - away)
}

fn analyse(cycle: &[f64]) -> ([f32; POINTS], [f32; POINTS]) {
    let size = CYCLE * RESOLUTION;
    let mut planner = FftPlanner::new();
    let forward = planner.plan_fft_forward(size);
    let mut spectrum = vec![Complex32::default(); size];
    // Keep the closure at zero. The opening phase wraps to negative time.
    for (i, &value) in cycle.iter().enumerate() {
        let at = if i < CYCLE / 4 { i } else { size - CYCLE + i };
        spectrum[at] = Complex32::new(value as f32, 0.0);
    }
    forward.process(&mut spectrum);
    spectrum[0] = Complex32::new(spectrum[1].norm(), 0.0);
    let mut cepstrum: Vec<Complex32> = spectrum
        .iter()
        .map(|z| Complex32::new(z.norm().max(1e-9).ln(), 0.0))
        .collect();
    planner.plan_fft_inverse(size).process(&mut cepstrum);
    for (i, z) in cepstrum.iter_mut().enumerate() {
        *z *= match i {
            0 => 1.0,
            _ if i < size / 2 => 2.0,
            _ if i == size / 2 => 1.0,
            _ => 0.0,
        } / size as f32;
    }
    forward.process(&mut cepstrum);
    let mut phase = [0.0; POINTS];
    let mut level = [0.0; POINTS];
    let mut previous = 0.0;
    for i in 0..POINTS {
        let excess = spectrum[i].arg() - cepstrum[i].im;
        // Unwrap along frequency, starting from a real pulse at zero.
        let turn = std::f32::consts::TAU;
        let mut value = excess;
        value -= turn * ((value - previous) / turn).round();
        previous = value;
        phase[i] = if i == 0 { 0.0 } else { settle(value, i) };
        level[i] = 20.0 * spectrum[i].norm().max(1e-9).log10();
    }
    let middle = level[5 * RESOLUTION];
    for value in &mut level {
        *value -= middle;
    }
    (phase, level)
}

//! Short-window source evidence and a comparison of nearby oral obstacles.

use super::{
    controls::{physical, Coordinates},
    spectrum::{BINS, FFT_SIZE},
    RATE,
};

pub(super) const OFFSET: f64 = 1.4;

pub(super) fn ease(value: f64, low: f64, high: f64) -> f64 {
    let t = ((value - low) / (high - low)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn db(power: f64) -> f64 {
    10.0 * (power + 1e-12).log10()
}

#[derive(Clone, Copy)]
pub(super) struct Rapid {
    pub(super) full: f64,
    pub(super) upper: f64,
}

impl Rapid {
    pub(super) fn measure(samples: &[f32]) -> Self {
        debug_assert!(samples.len() > 2);
        let full = samples.iter().map(|&x| f64::from(x).powi(2)).sum::<f64>();
        // The centered second difference gives the high band a local clock
        // without another FFT or the ringing of a steep high-pass filter.
        let upper = samples
            .windows(3)
            .map(|w| f64::from(0.25 * (w[0] + w[2] - 2.0 * w[1])).powi(2))
            .sum::<f64>();
        let n = samples.len() as f64;
        Self {
            full: db(full / n),
            upper: db(upper / (n - 2.0)),
        }
    }

    pub(super) fn sharp(self) -> f64 {
        self.upper - self.full
    }
}

pub(super) fn probe_amount(pose: &Coordinates, reference: Rapid) -> f64 {
    let row = physical(pose);
    ease(f64::from(row[34]), 0.13, 0.5)
        * (1.0 - ease(f64::from(row[24]), 0.26, 0.57))
        * ease(f64::from(row[37]), 14.0, 17.0)
        * ease(reference.upper, -51.0, -39.0)
        * ease(reference.sharp(), -18.0, -11.0)
}

#[derive(Clone, Copy)]
pub(super) struct Color {
    levels: [f64; 4],
    up: f64,
}

impl Color {
    pub(super) fn measure(power: &[f64; BINS]) -> Self {
        const LIMITS: [usize; 5] = [1500, 3500, 5500, 8000, 11_000];
        let energy: [f64; 4] = std::array::from_fn(|i| {
            let a = (LIMITS[i] * FFT_SIZE).div_ceil(RATE);
            let b = (LIMITS[i + 1] * FFT_SIZE).div_ceil(RATE);
            power[a..b].iter().sum()
        });
        let up = db(energy[1..].iter().sum());
        Self {
            levels: energy.map(db),
            up,
        }
    }

    pub(super) fn distance(self, wanted: Self) -> f64 {
        // Remove the level offset of the upper bands. The soft absolute
        // loss stops a single deep source notch from dominating.
        self.levels
            .into_iter()
            .zip(wanted.levels)
            .map(|(value, target)| {
                let error = value - self.up - target + wanted.up;
                (error * error + 9.0).sqrt() - 3.0
            })
            .sum::<f64>()
            / self.levels.len() as f64
    }

    pub(super) fn high_contrast(self) -> f64 {
        self.up - self.levels[0]
    }
}

#[derive(Clone, Copy)]
pub(super) struct Aim {
    pub(super) shift: f64,
    pub(super) level: f64,
    pub(super) blend: f64,
}

impl Aim {
    pub(super) const ZERO: Self = Self {
        shift: 0.0,
        level: 0.0,
        blend: 0.0,
    };

    pub(super) fn measure(
        target: Color,
        base: Color,
        variants: [(f64, Color); 2],
        amount: f64,
    ) -> Self {
        let mut best = base.distance(target);
        let mut shift = 0.0;
        let mut preview = base;
        for (movement, color) in variants {
            // Keep the obstacle unless the spectral improvement pays for
            // its movement and the gain correction it would require.
            let adjustment = (target.up - color.up).abs();
            let cost = color.distance(target) + 0.65 + 0.13 * adjustment;
            if cost < best {
                best = cost;
                shift = movement;
                preview = color;
            }
        }
        if shift == 0.0 {
            return Self::ZERO;
        }
        let blend = amount * ease(target.high_contrast(), 2.0, 12.0);
        Self {
            shift: shift * blend,
            level: (target.up - preview.up).clamp(-14.0, 10.0),
            blend,
        }
    }
}

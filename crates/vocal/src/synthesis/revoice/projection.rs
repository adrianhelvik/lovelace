//! Estimate the spectral change from a mouth movement without replaying
//! every perturbation. The current physical output weights each FFT bin.

use super::{
    controls::{Directions, MOVES, SHAPES, WIDTH_STEP},
    spectrum::{center, Spectrum, BANDS, BINS, FFT_SIZE},
    RATE,
};
use crate::synthesis::{PhysicalControlError, PhysicalTractResponse, PhysicalWaveguideControls};

const PER_LOG_WIDTH: f64 = 20.0 * WIDTH_STEP / std::f64::consts::LN_10;
type Slopes = [f64; SHAPES];

pub(super) struct Projection {
    grid: Vec<(usize, PhysicalTractResponse)>,
    points: Box<[Slopes]>,
    frame: Box<[Slopes]>,
}

impl Projection {
    pub(super) fn new(scale: f32) -> Result<Self, PhysicalControlError> {
        let mut grid = Vec::new();
        let step = RATE as f64 / FFT_SIZE as f64;
        for i in 0..BANDS {
            let bin = (center(i) / step).round() as usize;
            if grid.last().is_some_and(|&(previous, _)| previous == bin) {
                continue;
            }
            grid.push((
                bin,
                PhysicalTractResponse::new((bin as f64 * step) as f32, scale)?,
            ));
        }
        Ok(Self {
            points: vec![[0.0; SHAPES]; grid.len()].into_boxed_slice(),
            grid,
            frame: vec![[0.0; SHAPES]; BINS].into_boxed_slice(),
        })
    }

    pub(super) fn project(
        &mut self,
        current: &PhysicalWaveguideControls,
        basis: &Directions,
        spectrum: &Spectrum,
        jacobian: &mut [[f64; MOVES]; BANDS],
        blend: f64,
    ) -> Result<(), PhysicalControlError> {
        let power = &spectrum.power;
        let total = power.iter().sum::<f64>() + 1e-10;
        if blend < 1e-5 || total < 1.1e-10 {
            for row in jacobian {
                row[..SHAPES].fill(0.0);
            }
            return Ok(());
        }
        // The signed sum of the three radiation paths is complex.
        // d ln|H| = Re(dH * conj(H)) / |H|². Suppress singular slopes
        // in notches where very little sound reaches the listener.
        for (gradient, (_, probe)) in self.points.iter_mut().zip(&self.grid) {
            let sample = probe.evaluate(&current.oral_areas_mm2, current.velum_area_mm2)?;
            let inverse =
                sample.value.conj() * (PER_LOG_WIDTH / sample.value.norm_sqr().max(1e-20));
            let movement = sample
                .d_log_width
                .map(|d| (d * inverse).re.clamp(-30.0, 30.0));
            for (value, direction) in gradient.iter_mut().zip(basis) {
                *value = movement
                    .iter()
                    .zip(direction)
                    .map(|(x, d)| x * d)
                    .sum::<f64>();
            }
        }
        // Interpolate log sensitivity, then differentiate the normalized
        // band power. A common gain disappears from the shape comparison.
        let mut left = 0;
        let mut sum = [0.0; SHAPES];
        for (i, slopes) in self.frame.iter_mut().enumerate() {
            if left + 2 < self.grid.len() && i >= self.grid[left + 1].0 {
                left += 1;
            }
            let (a, b) = (self.grid[left].0, self.grid[left + 1].0);
            let alpha = (i.saturating_sub(a) as f64 / (b - a) as f64).min(1.0);
            for (k, slope) in slopes.iter_mut().enumerate() {
                let base = self.points[left][k];
                let value = base + alpha * (self.points[left + 1][k] - base);
                *slope = power[i] * value;
                sum[k] += *slope;
            }
        }
        for (row, filter) in jacobian.iter_mut().zip(&spectrum.filters) {
            let mut band = 0.0;
            let mut slope = [0.0; SHAPES];
            for (i, &w) in filter.weights.iter().enumerate() {
                let bin = filter.first + i;
                band += power[bin] * w;
                for (x, value) in slope.iter_mut().zip(self.frame[bin]) {
                    *x += w * value;
                }
            }
            let k = blend / (band + total * 1e-6);
            for j in 0..SHAPES {
                row[j] = k * (slope[j] - band * sum[j] / total);
            }
        }
        Ok(())
    }
}

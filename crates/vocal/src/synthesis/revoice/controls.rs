//! The same coordinates as the recording fitter in scripts/voice_inversion.py.
//! Rows stay internal. Playback and editing use the named fields on Target.

use super::Target;
use crate::synthesis::{PhysicalJetTarget, PhysicalWaveguideControls, PHYSICAL_WAVEGUIDE_SECTIONS};

pub(super) const CONTROLS: usize = 39;
pub(super) const PITCH: usize = 25;
pub(super) const FOLD_GAIN: usize = 31;
pub(super) const JET_GAIN: usize = 32;
pub(super) const JET_POSITION: usize = 33;
pub(super) const SHAPES: usize = 10;
pub(super) const MOVES: usize = SHAPES + 4;
pub(super) const WIDTH_STEP: f64 = 0.23;
const ORAL: usize = PHYSICAL_WAVEGUIDE_SECTIONS;

// One unit in the regularized solve has roughly comparable acoustic effect
// across controls. Pressure uses Pa, gains use natural log amplitude.
fn scale(i: usize) -> f64 {
    match i {
        0..=22 => WIDTH_STEP,
        23 => 190.0,
        24 => 0.133,
        26 => 0.33,
        27 => 0.43,
        28 => 0.049,
        29 => 0.027,
        30 => 0.31,
        FOLD_GAIN => 0.773,
        JET_GAIN => 0.976,
        JET_POSITION => 2.8,
        34 => 0.33,
        35 => 0.18,
        36 => 0.34,
        _ => 1.0,
    }
}

pub(super) type Row = [f32; CONTROLS];
pub(super) type Coordinates = [f64; CONTROLS];
pub(super) type Directions = [Coordinates; MOVES];

fn bounds(i: usize) -> (f32, f32) {
    match i {
        0..=21 => (0.0, 2500.0),
        22 => (0.0, 400.0),
        23 => (0.0, 2000.0),
        PITCH => (32.0, 2100.0),
        26 | 27 => (-1.5, 1.5),
        FOLD_GAIN | JET_GAIN => (0.0, 128.0),
        JET_POSITION => (1.0, 21.0),
        34 => (0.0, 2.5),
        35 => (0.0, 0.8),
        37 => (0.0, 21.0),
        _ => (0.0, 1.0),
    }
}

pub(super) fn decode(row: &Row) -> Target {
    let oral_areas_mm2 = std::array::from_fn(|i| row[i]);
    Target {
        voice: PhysicalWaveguideControls {
            oral_areas_mm2,
            velum_area_mm2: row[22],
            pressure_pa: row[23],
            adduction: row[24],
            pitch_hz: row[PITCH],
            tension: row[26],
            weight: row[27],
            aspiration: row[28],
            leakage: row[29],
            spread: row[30],
        },
        jet: PhysicalJetTarget {
            position: row[JET_POSITION],
            strength: row[34],
            eddy: row[35],
            edge: row[36],
            constriction_section: row[37] as usize,
            release: row[38] == 1.0,
        },
        gains: [row[FOLD_GAIN], row[JET_GAIN]],
    }
}

// Log oral widths turn dilations into additions. Linear nasal width
// allows the soft palate to start closed and open in a finite step.
fn normalize(i: usize, value: f64) -> f64 {
    let value = match i {
        0..=21 => 0.5 * (value.max(0.05) / 100.0).ln(),
        22 => value.sqrt() * 0.1,
        FOLD_GAIN | JET_GAIN => (value + 0.01).ln(),
        _ => value,
    };
    value / scale(i)
}

pub(super) fn coordinates(row: &Row) -> Coordinates {
    std::array::from_fn(|i| normalize(i, f64::from(row[i])))
}

pub(super) fn physical(x: &Coordinates) -> Row {
    std::array::from_fn(|i| {
        let value = x[i] * scale(i);
        let value = match i {
            0..=21 => 100.0 * (2.0 * value).exp(),
            22 => 100.0 * value.max(0.0).powi(2),
            FOLD_GAIN | JET_GAIN => value.exp() - 0.01,
            _ => value,
        };
        let (low, high) = bounds(i);
        value.clamp(f64::from(low), f64::from(high)) as f32
    })
}

/// Stay inside the renderer's mechanical limits and leave headroom
/// for gain correction when the folds have very little flow.
pub(super) struct Limits {
    lower: Coordinates,
    upper: Coordinates,
}

impl Limits {
    pub(super) fn new() -> Self {
        let lower = std::array::from_fn(|i| normalize(i, f64::from(bounds(i).0)));
        let upper = std::array::from_fn(|i| {
            let max = match i {
                0..=21 => 2450.0,
                23 => 1950.0,
                FOLD_GAIN | JET_GAIN => 24.0,
                _ => f64::from(bounds(i).1),
            };
            normalize(i, max)
        });
        Self { lower, upper }
    }

    pub(super) fn clip(&self, value: f64, i: usize) -> f64 {
        value.clamp(self.lower[i], self.upper[i])
    }
}

pub(super) fn add_jet_level(value: &mut Coordinates, db: f64) {
    value[JET_GAIN] += db * std::f64::consts::LN_10 / 20.0 / scale(JET_GAIN);
}

pub(super) fn shift_obstacle(value: &mut Coordinates, sections: f64) {
    value[JET_POSITION] += sections / scale(JET_POSITION);
}

pub(super) fn add_level(value: &mut Coordinates, db: f64) {
    for i in [FOLD_GAIN, JET_GAIN] {
        value[i] += db * std::f64::consts::LN_10 / 20.0 / scale(i);
    }
}

/// A cosine basis moves contiguous portions of the oral tract. Exclude
/// the uniform term, which can be confounded with a pure gain change.
/// Also try opening the velum, increasing effort and contact together,
/// increasing posterior airflow, and strengthening the oral jet.
pub(super) fn directions() -> Directions {
    let mut result = [[0.0; CONTROLS]; MOVES];
    for (k, row) in result[..SHAPES].iter_mut().enumerate() {
        for (i, value) in row[..ORAL].iter_mut().enumerate() {
            let center = (i as f64 + 0.5) * (k + 1) as f64;
            *value =
                (2.0 / ORAL as f64).sqrt() * (std::f64::consts::PI * center / ORAL as f64).cos();
        }
    }
    for (row, nonzero) in result[SHAPES..].iter_mut().zip([
        &[(22, 1.0)][..],
        &[(23, 0.64), (24, 0.44)],
        &[(29, 0.80), (28, 0.50)],
        &[(32, 0.87), (34, 0.58)],
    ]) {
        for &(i, value) in nonzero {
            row[i] = value;
        }
    }
    result
}

//! Estimate the shortest supported repeat in overlapping pairs of low and broad
//! bands. A 15 ms right context and one 5 ms decision step fix the delay.

use super::HOP;
use crate::synthesis::SAMPLE_RATE;
use std::{
    array,
    f64::consts::{PI, TAU},
};

const STRIDE: usize = 4;
const LOW_RATE: f64 = SAMPLE_RATE as f64 / STRIDE as f64;
const TAPS: usize = 49;
const PAIRS: usize = 112;
const MAX_LAG: usize = 112;
const FIRST: usize = 6;
const WIDTH: usize = MAX_LAG + PAIRS;
const STATES: usize = 2 + (MAX_LAG - FIRST) / 2;
const REDUCED: usize = HOP / STRIDE;
const RIGHT: usize = 3 * REDUCED - (TAPS / 2) / STRIDE;

pub(super) struct Tracker {
    low_pass: [f64; TAPS],
    broad_pass: [f64; TAPS],
    weights: [f64; PAIRS],
    samples: [f32; HOP + TAPS - 1],
    low: [f32; WIDTH],
    broad: [f32; WIDTH],
    previous: Option<Path>,
    remaining: usize,
    pitch: f32,
}

fn normalize<const N: usize>(mut x: [f64; N]) -> [f64; N] {
    let sum: f64 = x.iter().sum();
    x.iter_mut().for_each(|v| *v /= sum);
    x
}

fn filter(h: &[f64; TAPS], x: &[f32]) -> f32 {
    h.iter()
        .zip(x)
        .map(|(&h, &x)| h * f64::from(x))
        .sum::<f64>() as f32
}

impl Tracker {
    pub(super) fn new(pitch: f32) -> Self {
        // Symmetric kernels align the two frequency bands. The Gaussian
        // reduces the effect of higher formants, while the broader windowed
        // sinc keeps enough upper harmonics to distinguish a repeat at half
        // the period. Both are sampled at 6 kHz.
        let half = (TAPS / 2) as f64;
        let low_pass = normalize(array::from_fn(|i| {
            (-0.5 * ((i as f64 - half) / 8.0).powi(2)).exp()
        }));
        let broad_pass = normalize(array::from_fn(|i| {
            let x = i as f64 - half;
            let angle = TAU * 2470.0 * x / SAMPLE_RATE as f64;
            let sinc = if x == 0.0 { 1.0 } else { angle.sin() / angle };
            sinc * (0.54 + 0.46 * (x * PI / half).cos())
        }));
        let weights = normalize(array::from_fn(|i| {
            0.65 - 0.35 * (TAU * i as f64 / (PAIRS - 1) as f64).cos()
        }));
        Self {
            low_pass,
            broad_pass,
            weights,
            samples: [0.0; HOP + TAPS - 1],
            low: [0.0; WIDTH],
            broad: [0.0; WIDTH],
            previous: None,
            remaining: 2,
            pitch,
        }
    }

    pub(super) fn push(&mut self, block: &[f32; HOP]) -> Option<f32> {
        self.samples.copy_within(HOP.., 0);
        self.samples[TAPS - 1..].copy_from_slice(block);
        self.low.copy_within(REDUCED.., 0);
        self.broad.copy_within(REDUCED.., 0);
        for i in 0..REDUCED {
            let x = &self.samples[i * STRIDE..i * STRIDE + TAPS];
            let j = WIDTH - REDUCED + i;
            self.low[j] = filter(&self.low_pass, x);
            self.broad[j] = filter(&self.broad_pass, x);
        }
        if self.remaining > 0 {
            self.remaining -= 1;
            return None;
        }
        let mut quality = [0.0; MAX_LAG + 1];
        for (lag, score) in quality.iter_mut().enumerate().skip(FIRST - 1) {
            // Center the pair on the requested sample. At long periods
            // slide both windows into the past to keep a constant delay.
            let end = WIDTH - RIGHT + ((PAIRS + lag) / 2).min(RIGHT);
            let start = end - PAIRS;
            let measure = |band: &[f32; WIDTH]| {
                correlation(
                    &band[start - lag..end - lag],
                    &band[start..end],
                    &self.weights,
                )
            };
            *score = 0.72 * measure(&self.low) + 0.28 * measure(&self.broad);
        }
        let mut path = Path::candidates(&quality);
        let result = if let Some(last) = &self.previous {
            if let Some(next) = path.update(last) {
                self.pitch = next;
            }
            Some(self.pitch)
        } else {
            None
        };
        self.previous = Some(path);
        result
    }
}

fn correlation(a: &[f32], b: &[f32], w: &[f64; PAIRS]) -> f64 {
    let mut top = [0.0; 4];
    let mut bottom = [0.0; 4];
    for (i, ((&x, &y), &weight)) in a.iter().zip(b).zip(w).enumerate() {
        top[i % 4] += f64::from(x * y) * weight;
        bottom[i % 4] += f64::from(x * x + y * y) * weight;
    }
    2.0 * top.iter().sum::<f64>() / (bottom.iter().sum::<f64>() + 1.0e-9)
}

#[derive(Default, Clone, Copy)]
struct Note {
    octave: f64,
    score: f64,
}

struct Path {
    choices: [Note; STATES],
    count: usize,
}

impl Path {
    fn candidates(quality: &[f64; MAX_LAG + 1]) -> Self {
        // The first state means no confident period. It holds the previous
        // pitch command while pressure and the jet can change independently.
        let mut path = Self {
            choices: [Note::default(); STATES],
            count: 1,
        };
        for lag in FIRST..MAX_LAG {
            let (a, c, b) = (quality[lag - 1], quality[lag], quality[lag + 1]);
            if c <= a || c < b || c <= 0.24 {
                continue;
            }
            // Fit a parabola to refine the measured lag and its merit.
            let shift = 0.5 * (b - a) / (2.0 * c - a - b).max(1.0e-12);
            let hz = LOW_RATE / (lag as f64 + shift);
            let confidence = (c + 0.25 * shift * (b - a)).clamp(0.0, 1.0);
            let octave = (hz / 185.0).log2();
            // A small preference for shorter lags discourages octave
            // errors. Above the ordinary speech range it tapers away.
            let score = confidence + 0.052 * octave - 0.085 * (octave - 1.2).max(0.0) - 0.55;
            path.choices[path.count] = Note { octave, score };
            path.count += 1;
        }
        path
    }

    // Extend the paths by one step. Commit the preceding period along
    // the winning path, then retain every current candidate for the next
    // decision. Subtract the common cost to support indefinitely long takes.
    fn update(&mut self, last: &Self) -> Option<f32> {
        let mut best = f64::NEG_INFINITY;
        let mut decision = 0;
        for (index, here) in self.choices[..self.count].iter_mut().enumerate() {
            let mut peak = f64::NEG_INFINITY;
            let mut from = 0;
            for (i, before) in last.choices[..last.count].iter().enumerate() {
                let penalty = match (index, i) {
                    (0, 0) => 0.0,
                    (0, _) | (_, 0) => 0.16,
                    _ => (1.95 * (here.octave - before.octave).abs()).min(0.36),
                };
                if before.score - penalty > peak {
                    peak = before.score - penalty;
                    from = i;
                }
            }
            here.score += peak;
            if here.score > best {
                best = here.score;
                decision = from;
            }
        }
        for note in &mut self.choices[..self.count] {
            note.score -= best;
        }
        (decision != 0).then(|| (185.0 * last.choices[decision].octave.exp2()) as f32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn specimen(phase: &mut f64, hz: f64) -> [f32; HOP] {
        array::from_fn(|_| {
            *phase += TAU * hz / SAMPLE_RATE as f64;
            (0.12 * phase.sin() + 0.18 * (2.0 * *phase).sin() + 0.06 * (3.0 * *phase).sin()) as f32
        })
    }

    #[test]
    fn stronger_second_harmonic_keeps_the_fundamental() {
        for hz in [68.0, 117.5, 212.0, 370.0, 523.25, 680.0] {
            let mut tracker = Tracker::new(166.0);
            let mut phase = 0.0;
            for hop in 0..36 {
                let note = tracker.push(&specimen(&mut phase, hz));
                assert_eq!(note.is_some(), hop >= 3);
                if hop >= 12 {
                    let cents = 1200.0 * (f64::from(note.unwrap()) / hz).log2();
                    assert!(cents.abs() < 12.0, "{hz} Hz at hop {hop}: {cents} cents");
                }
            }
        }
    }

    #[test]
    fn silence_holds_the_most_recent_pitch_until_a_new_attack() {
        let mut tracker = Tracker::new(125.0);
        for _ in 0..12 {
            assert_eq!(tracker.push(&[0.; HOP]).unwrap_or(125.0), 125.0);
        }
        let mut phase = 0.0;
        for hz in [220.0, 147.0] {
            for _ in 0..30 {
                tracker.push(&specimen(&mut phase, hz));
            }
            for _ in 0..20 {
                tracker.push(&[0.; HOP]);
            }
            let held = tracker.push(&[0.; HOP]);
            assert!((f64::from(held.unwrap()) - hz).abs() < 4.0);
            for _ in 0..20 {
                assert_eq!(tracker.push(&[0.; HOP]), held);
            }
        }
    }
}

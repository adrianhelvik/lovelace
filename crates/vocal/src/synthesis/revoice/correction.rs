//! Refine a gesture while listening to the voice it actually produces.
//!
//! Mouth movements use the analytic tract response. For each of four
//! changes affecting the source, keep a separate, continuously running
//! instrument. Starting probes from rest each hop would measure attacks
//! even in the middle of a held vowel.

use super::{
    controls::{
        add_jet_level, add_level, coordinates, decode, directions, physical, shift_obstacle,
        Coordinates, Directions, Limits, Row, CONTROLS, FOLD_GAIN, JET_GAIN, MOVES, SHAPES,
    },
    frication::{self, Aim, Color, Rapid, OFFSET},
    projection::Projection,
    spectrum::{self, Features, Spectrum, BANDS, MAX_FRAME},
    AudioHop, Renderer, Target, Timing, HOP, RESPONSE,
};
use crate::synthesis::{PhysicalControlError, PhysicalProfile, Voice};

// Retain the widest observation and its aligned renderer samples.
const HISTORY: usize = 2 * spectral_lookahead(Timing::Standard) + 2;
const RADIUS: f64 = 0.25;

const fn spectral_lookahead(timing: Timing) -> usize {
    (timing.correction_window() / 2 + RESPONSE - 1) / HOP
}

pub(super) const fn delay(timing: Timing) -> usize {
    // Both timings reserve one hop for centered gesture smoothing.
    spectral_lookahead(timing) + timing.derivative_lookahead() + 1
}

type Jacobian = [[f64; MOVES]; BANDS];

#[derive(Clone, Copy)]
struct Packet {
    anchor: Coordinates,
    pose: Coordinates,
    reference: AudioHop,
    semitones: f32,
}

impl Packet {
    const ZERO: Self = Self {
        anchor: [0.0; CONTROLS],
        pose: [0.0; CONTROLS],
        reference: [0.0; HOP],
        semitones: 0.0,
    };
}

#[derive(Clone, Copy)]
struct Frame {
    target: Features,
    heard: Features,
    jacobian: Jacobian,
    aim: Aim,
}

impl Frame {
    const ZERO: Self = Self {
        target: Features::ZERO,
        heard: Features::ZERO,
        jacobian: [[0.0; MOVES]; BANDS],
        aim: Aim::ZERO,
    };
}

struct Trial {
    voice: Renderer,
    history: [AudioHop; HISTORY],
}

impl Trial {
    fn new(profile: Option<PhysicalProfile>) -> Result<Self, String> {
        Ok(Self {
            voice: Renderer::primed(profile)?,
            history: [[0.0; HOP]; HISTORY],
        })
    }

    fn play(&mut self, index: usize, pose: &Coordinates) -> Result<(), PhysicalControlError> {
        self.voice.set_target(decode(&physical(pose)))?;
        self.voice.render(&mut self.history[index % HISTORY]);
        Ok(())
    }

    fn observe(&self, at: &[usize], spectrum: &mut Spectrum) -> Features {
        let mut grain = [0.0; MAX_FRAME];
        for (value, &time) in grain.iter_mut().zip(at) {
            let sample = time + RESPONSE;
            *value = self.history[(sample / HOP) % HISTORY][sample % HOP];
        }
        spectrum.observe(&grain[..at.len()])
    }
}

// All stages can share the frequency grid, the transform workspace and
// the movement basis. Their simulated bodies and past spectra are private.
struct Analysis {
    spectrum: Spectrum,
    projection: Projection,
    directions: Directions,
    limits: Limits,
    timing: Timing,
}

pub(super) struct Correction {
    stages: Vec<Stage>,
    analysis: Analysis,
}

impl Correction {
    pub(super) fn new(
        profile: Option<PhysicalProfile>,
        count: usize,
        timing: Timing,
        refine_frication: bool,
    ) -> Result<Self, String> {
        let voice = Voice {
            profile,
            ..Voice::default()
        };
        Ok(Self {
            stages: (0..count)
                .map(|i| Stage::new(profile, i, refine_frication && i + 1 == count))
                .collect::<Result<_, _>>()?,
            analysis: Analysis {
                spectrum: Spectrum::new(timing),
                projection: Projection::new(voice.tract_scale()).map_err(|e| e.to_string())?,
                directions: directions(),
                limits: Limits::new(),
                timing,
            },
        })
    }

    pub(super) fn push(
        &mut self,
        row: Row,
        reference: AudioHop,
        semitones: f32,
    ) -> Result<Option<(Target, f32, AudioHop)>, PhysicalControlError> {
        if self.stages.is_empty() {
            return Ok(Some((decode(&row), semitones, reference)));
        }
        let pose = coordinates(&row);
        let mut packet = Packet {
            anchor: pose,
            pose,
            reference,
            semitones,
        };
        for stage in &mut self.stages {
            let Some(next) = stage.push(packet, &mut self.analysis)? else {
                return Ok(None);
            };
            packet = next;
        }
        Ok(Some((
            decode(&physical(&packet.pose)),
            packet.semitones,
            packet.reference,
        )))
    }
}

struct Stage {
    base: Trial,
    probes: Vec<Trial>,
    packets: [Packet; HISTORY],
    frames: [Frame; 3],
    moves: [Coordinates; 3],
    index: usize,
    damping: f64,
    strength: f64,
    level_step: f64,
    measure_frication: bool,
    jet_probes: [f64; HISTORY],
}

impl Stage {
    fn new(
        profile: Option<PhysicalProfile>,
        stage: usize,
        measure_frication: bool,
    ) -> Result<Self, String> {
        Ok(Self {
            base: Trial::new(profile)?,
            probes: (SHAPES..MOVES)
                .map(|_| Trial::new(profile))
                .collect::<Result<_, _>>()?,
            packets: [Packet::ZERO; HISTORY],
            frames: [Frame::ZERO; 3],
            moves: [[0.0; CONTROLS]; 3],
            index: 0,
            measure_frication,
            jet_probes: [0.0; HISTORY],
            // Later passes take smaller steps and can resolve finer details.
            damping: [10.0, 6.0, 4.0][stage],
            strength: [1.07, 1.0, 0.92][stage],
            level_step: [0.86, 0.65, 0.52][stage],
        })
    }

    fn push(
        &mut self,
        packet: Packet,
        analysis: &mut Analysis,
    ) -> Result<Option<Packet>, PhysicalControlError> {
        let n = self.index;
        self.packets[n % HISTORY] = packet;
        self.base.play(n, &packet.pose)?;
        let limits = &analysis.limits;
        let amount = if !self.measure_frication {
            0.0
        } else {
            frication::probe_amount(&packet.pose, Rapid::measure(&packet.reference))
        };
        self.jet_probes[n % HISTORY] = amount;
        for (index, (probe, movement)) in self
            .probes
            .iter_mut()
            .zip(&analysis.directions[SHAPES..])
            .enumerate()
        {
            let pose = if index >= 2 && amount > 0.025 {
                let mut pose = packet.pose;
                let side = if index == 2 { -1.0 } else { 1.0 };
                shift_obstacle(&mut pose, side * OFFSET * amount);
                pose
            } else {
                std::array::from_fn(|i| limits.clip(packet.pose[i] + RADIUS * movement[i], i))
            };
            probe.play(n, &pose)?;
        }
        self.index += 1;
        let Some(f) = n.checked_sub(spectral_lookahead(analysis.timing)) else {
            return Ok(None);
        };
        self.frames[f % 3] = self.observe(f, analysis)?;
        let Some(m) = f.checked_sub(analysis.timing.derivative_lookahead()) else {
            return Ok(None);
        };
        self.moves[m % 3] = self.direction(m, &analysis.directions, analysis.timing);
        let Some(done) = m.checked_sub(1) else {
            return Ok(None);
        };

        let frame = &self.frames[done % 3];
        let active = ease(frame.target.level, -61.0, -36.0);
        let mut result = self.packets[done % HISTORY];
        let recent = &self.moves[done % 3];
        let previous = &self.moves[done.saturating_sub(1) % 3];
        let next = &self.moves[(done + 1) % 3];
        let limits = &analysis.limits;
        for (i, value) in result.pose.iter_mut().enumerate() {
            let offset = 0.25 * previous[i] + 0.50 * recent[i] + 0.25 * next[i];
            *value = limits.clip(*value + active * offset, i);
        }
        let level = (frame.target.level - frame.heard.level).clamp(-12.0, 12.0) * self.level_step;
        add_level(&mut result.pose, level);
        if frame.aim.blend > 0.0 {
            // The oral branch uses only the observed upper-band level when
            // the microphone shows a strong front jet. Keep the fold gain on
            // the original controller's level law.
            let requested = 0.72 * frame.aim.level;
            add_jet_level(&mut result.pose, frame.aim.blend * (requested - level));
        }
        for i in [FOLD_GAIN, JET_GAIN] {
            result.pose[i] = limits.clip(result.pose[i], i);
        }
        Ok(Some(result))
    }

    fn observe(
        &self,
        center: usize,
        analysis: &mut Analysis,
    ) -> Result<Frame, PhysicalControlError> {
        let width = analysis.timing.correction_window();
        let origin = super::local_sample(center, HISTORY);
        let mut at = [0; MAX_FRAME];
        let at = &mut at[..width];
        let mut reference = [0.0; MAX_FRAME];
        for (i, (sample, value)) in at.iter_mut().zip(&mut reference).enumerate() {
            *sample = (origin + i).saturating_sub(width / 2);
            *value = self.packets[(*sample / HOP) % HISTORY].reference[*sample % HOP];
        }
        let spectrum = &mut analysis.spectrum;
        let target = spectrum.observe(&reference[..width]);
        let amount = self.jet_probes[center % HISTORY];
        let inspect = amount > 0.05;
        let target_color = inspect.then(|| Color::measure(&spectrum.power));
        let heard = self.base.observe(at, spectrum);
        let heard_color = inspect.then(|| Color::measure(&spectrum.power));
        let mut jacobian = [[0.0; MOVES]; BANDS];
        let current = decode(&physical(&self.packets[center % HISTORY].pose));
        // In unvoiced consonants a jet inside the mouth can dominate the
        // output. A transfer from the glottis poorly predicts that source.
        let blend = ease(f64::from(current.voice.adduction), 0.26, 0.89);
        analysis.projection.project(
            &current.voice,
            &analysis.directions,
            spectrum,
            &mut jacobian,
            blend,
        )?;
        // Probe directions change with the packet. Within a straddling
        // window, do not interpret a shifted obstacle as a glottal change.
        let first = center.saturating_sub(2);
        let last = center + spectral_lookahead(analysis.timing);
        let used_placement =
            self.measure_frication && (first..=last).any(|i| self.jet_probes[i % HISTORY] > 0.025);
        let mut variants = heard_color.map(|color| [(0.0, color); 2]);
        for (j, probe) in self.probes.iter().enumerate() {
            if j >= 2 && used_placement {
                if let Some(variants) = &mut variants {
                    let side = if j == 2 { -1.0 } else { 1.0 };
                    probe.observe(at, spectrum);
                    variants[j - 2] = (side * OFFSET * amount, Color::measure(&spectrum.power));
                }
                continue;
            }
            let variation = probe.observe(at, spectrum);
            for (b, row) in jacobian.iter_mut().enumerate() {
                row[SHAPES + j] = (variation.shape[b] - heard.shape[b]) / RADIUS;
            }
        }
        let aim = match (target_color, heard_color, variants) {
            (Some(wanted), Some(base), Some(variants)) => {
                Aim::measure(wanted, base, variants, amount)
            }
            _ => Aim::ZERO,
        };
        Ok(Frame {
            target,
            heard,
            jacobian,
            aim,
        })
    }

    // Solve a damped least-squares problem in gesture coordinates.
    // Limit the influence of very quiet bands, large errors and sharp
    // changes in a resonance. Stay near the original measurement.
    fn direction(&self, index: usize, basis: &Directions, timing: Timing) -> Coordinates {
        let before = &self.frames[index.saturating_sub(1) % 3];
        let middle = &self.frames[index % 3];
        let after = (timing == Timing::Standard).then(|| &self.frames[(index + 1) % 3]);
        let packet = &self.packets[index % HISTORY];
        let mut normal = [[0.0; MOVES]; MOVES];
        let mut rhs = [0.0; MOVES];

        for b in 0..BANDS {
            let j: [f64; MOVES] = std::array::from_fn(|i| {
                let value = if let Some(after) = after {
                    0.25 * before.jacobian[b][i]
                        + 0.50 * middle.jacobian[b][i]
                        + 0.25 * after.jacobian[b][i]
                } else {
                    // Condition on the previous derivative so this solve
                    // is ready for the existing centered gesture smoother.
                    0.25 * before.jacobian[b][i] + 0.75 * middle.jacobian[b][i]
                };
                value.clamp(-66.0, 66.0)
            });
            let diff = middle.target.shape[b] - middle.heard.shape[b];
            let target = diff.clamp(-19.0, 19.0);
            let hz = spectrum::center(b);
            let emphasized = if hz > 450.0 && hz < 4200.0 { 1.47 } else { 1.0 };
            let top = if hz > 4400.0 { 0.68 } else { 1.0 };
            let weight =
                ((middle.target.shape[b] + 63.0) / 23.0).clamp(0.1, 1.0) * emphasized * top
                    / (1.0 + (diff / 5.0).powi(2)).sqrt();
            for i in 0..MOVES {
                let factor = j[i] * weight;
                rhs[i] += factor * target;
                for (cell, &slope) in normal[i][..=i].iter_mut().zip(&j[..=i]) {
                    *cell += factor * slope;
                }
            }
        }
        for i in 0..MOVES {
            normal[i][i] += self.damping + 0.077 * normal[i][i];
            let offset = packet
                .pose
                .iter()
                .zip(packet.anchor)
                .zip(basis[i])
                .map(|((&current, original), d)| (current - original) * d)
                .sum::<f64>();
            rhs[i] -= 0.78 * offset;
        }
        let solution = cholesky(normal, rhs);
        let mut offset = std::array::from_fn(|i| {
            let movement: f64 = solution.iter().zip(basis).map(|(x, d)| x * d[i]).sum();
            (self.strength * movement).clamp(-2.0, 2.0)
        });
        if middle.aim.shift != 0.0 {
            shift_obstacle(&mut offset, middle.aim.shift);
        }
        offset
    }
}

fn ease(value: f64, low: f64, high: f64) -> f64 {
    let t = ((value - low) / (high - low)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn cholesky(mut lower: [[f64; MOVES]; MOVES], mut x: [f64; MOVES]) -> [f64; MOVES] {
    // The positive diagonal penalty makes this weighted Gram matrix SPD.
    for i in 0..MOVES {
        for j in 0..=i {
            let inner = lower[i][..j]
                .iter()
                .zip(&lower[j][..j])
                .map(|(a, b)| a * b)
                .sum::<f64>();
            lower[i][j] = if i == j {
                (lower[i][j] - inner).sqrt()
            } else {
                (lower[i][j] - inner) / lower[j][j]
            };
        }
        let sum = x[..i]
            .iter()
            .zip(&lower[i][..i])
            .map(|(v, a)| v * a)
            .sum::<f64>();
        x[i] = (x[i] - sum) / lower[i][i];
    }
    for i in (0..MOVES).rev() {
        let sum = ((i + 1)..MOVES).map(|j| lower[j][i] * x[j]).sum::<f64>();
        x[i] = (x[i] - sum) / lower[i][i];
    }
    x
}

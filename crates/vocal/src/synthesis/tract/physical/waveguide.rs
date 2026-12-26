//! A scattering tube after Kelly and Lochbaum. One sample of travel per
//! section at 48 kHz gives about 7.3 mm per section in warm air.
//!
//! Each travelling wave is pressure times the square root of area. With
//! this normalization a junction preserves energy even as the tongue moves.

use super::airflow::MouthPressure;
use super::chest::Chest;
use super::folds::{Folds, Tissue};
use trachea::{Trachea, LOAD};

pub(super) mod response;
mod trachea;
mod ventricle;
use super::{mix, RATE};
use crate::synthesis::{Larynx, Lungs};
use std::ops::Range;
use ventricle::Ventricle;

pub(super) const LENGTH: usize = 22;
pub(super) const VELUM: usize = 12;
const NOSE: usize = 16;
const PHARYNX_PORT: usize = VELUM / 2;
const CHEEKS_PORT: usize = VELUM + (LENGTH - VELUM) / 2;
const SINUS_PORT: usize = 7;
const NASAL_AREAS: [f32; NOSE] = [
    0.0, 0.75, 1.59, 2.36, 2.82, 3.09, 3.30, 3.40, 3.04, 2.43, 2.03, 1.81, 1.58, 1.33, 0.61, 0.48,
];

// Characteristic impedance of air for a 1 cm² tube, in Pa s/m³. Areas
// throughout the waveguide are in cm², volume velocities in m³/s.
const IMPEDANCE: f32 = 4_180_000.0;
const SOUND_SPEED: f32 = 350.0;
const ORAL_LOSS: f32 = 0.997;
const NASAL_LOSS: f32 = 0.991;
const END_CORRECTION: f32 = 0.95;
const OUTLET_REFLECTION: f32 = -0.985;
const RADIATION_GAIN: f32 = 0.19;

// Area changes in the first three nasal sections per cm² of velum opening.
const VELUM_EXPANSION: [f32; 3] = [1.0, 0.68, 0.32];

#[derive(Clone, Copy)]
struct Junction {
    reflection: f32,
    transmission: f32,
    // Pre-scaled by `loss` and `loss * warp` to shorten the critical path of
    // Kelly-Lochbaum scattering to a single FMA per section.
    rl: f32,
    tl: f32,
    rw: f32,
    tw: f32,
}

impl Junction {
    fn new(left: f32, right: f32) -> Self {
        Self::with_scale(left, right, 1.0, 0.0)
    }

    #[inline(always)]
    fn with_scale(left: f32, right: f32, loss: f32, warp: f32) -> Self {
        let l2 = left * left;
        let r2 = right * right;
        let inv = 1.0 / (l2 + r2);
        let reflection = (l2 - r2) * inv;
        let transmission = (2.0 * left * right) * inv;
        let rl = reflection * loss;
        let tl = transmission * loss;
        Self {
            reflection,
            transmission,
            rl,
            tl,
            rw: rl * warp,
            tw: tl * warp,
        }
    }

    #[inline(always)]
    fn scatter(self, incoming: f32, returning: f32) -> (f32, f32) {
        let left = self.reflection * incoming + self.transmission * returning;
        let right = self.transmission * incoming - self.reflection * returning;
        (left, right)
    }
}

pub(super) struct Tube<const N: usize> {
    forward: [f32; N],
    backward: [f32; N],
    width: [f32; N],
    joints: [Junction; N],
    loss: f32,
    warp: f32,
    reflection: f32,
    previous_flow: f32,
    radiation: f32,
    outlet_scale: f32,
}

impl<const N: usize> Tube<N> {
    pub(super) fn new(loss: f32, scale: f32) -> Self {
        Self {
            forward: [0.0; N],
            backward: [0.0; N],
            width: [1.0; N],
            joints: [Junction::new(1.0, 1.0); N],
            loss,
            warp: scale - 1.0,
            reflection: 0.0,
            previous_flow: 0.0,
            radiation: 0.0,
            outlet_scale: 1.0 / IMPEDANCE,
        }
    }

    pub(super) fn tune(&mut self, target: &[f32; N], amount: f32) -> bool {
        let mut moved = self.radiation == 0.0;
        for (width, &value) in self.width.iter_mut().zip(target) {
            let next = mix(*width, value, amount);
            moved |= next != *width;
            *width = next;
        }
        if moved {
            self.tune_junctions();
        }
        moved
    }

    pub(super) fn tune_like(&mut self, source: &Self) {
        if self.radiation != 0.0 && self.width == source.width {
            return;
        }
        for (width, &value) in self.width.iter_mut().zip(&source.width) {
            *width = mix(*width, value, 1.0);
        }
        // The full update can round differently during a large movement.
        // Reuse the coefficients only for precisely the same oral shape.
        if self.width == source.width {
            self.joints = source.joints;
            self.radiation = source.radiation;
            self.outlet_scale = source.outlet_scale;
        } else {
            self.tune_junctions();
        }
    }

    fn tune_junctions(&mut self) {
        let loss = self.loss;
        let warp = self.warp;
        let sq = self.width.map(|w| w * w);
        // Compute reciprocals in a flat loop so LLVM emits 4-wide NEON `fdiv.4s`.
        let mut inv = [0.0f32; N];
        for i in 1..N {
            inv[i] = 1.0 / (sq[i - 1] + sq[i]);
        }
        for i in 1..N {
            let l2 = sq[i - 1];
            let r2 = sq[i];
            let inv_i = inv[i];
            let reflection = (l2 - r2) * inv_i;
            let transmission = (2.0 * self.width[i - 1] * self.width[i]) * inv_i;
            let rl = reflection * loss;
            let tl = transmission * loss;
            self.joints[i] = Junction {
                reflection,
                transmission,
                rl,
                tl,
                rw: rl * warp,
                tw: tl * warp,
            };
        }
        // An open tube behaves as if it extends past the opening by
        // about 0.61 radii. The one-pole reflection supplies this delay.
        let delay = END_CORRECTION * self.width[N - 1];
        self.radiation = 1.0 / (1.0 + delay);
        self.outlet_scale = self.width[N - 1] * (1.0 / IMPEDANCE);
    }

    /// A first-order all-pass on the outward path and one sample on
    /// the return give a round-trip delay of 2 / scale at low frequencies.
    /// Fractional lengths keep small formant shifts audible without moving
    /// a tongue contact by a whole section. At scale 1 this is a unit delay.
    #[inline(always)]
    fn advance(&mut self, index: usize, input: f32) -> f32 {
        let output = self.forward[index] + self.warp * input;
        self.forward[index] = input - self.warp * output;
        output
    }

    #[inline(always)]
    fn propagate_range(&mut self, start: usize, end: usize, mut wave: f32) -> f32 {
        assert!(start >= 1 && end <= N);
        let loss = self.loss;
        let warp = self.warp;
        let mut i = start;
        while i < end {
            let next = self.backward[i];
            let (left, right) = self.joints[i].scatter(wave, next);
            self.backward[i - 1] = left * loss;
            let outgoing = right * loss;
            let delayed = self.forward[i];
            wave = delayed + warp * outgoing;
            self.forward[i] = outgoing - warp * wave;
            i += 1;
        }
        wave
    }

    fn propagate(&mut self, range: Range<usize>, wave: f32) -> f32 {
        self.propagate_range(range.start, range.end, wave)
    }

    #[inline(always)]
    fn propagate_step(&mut self, i: usize, wave: f32) -> f32 {
        let next = self.backward[i];
        let j = self.joints[i];
        let delayed = self.forward[i];
        let base = delayed - j.rw * next;
        let next_wave = base + j.tw * wave;
        self.backward[i - 1] = j.rl * wave + j.tl * next;
        let outgoing = j.tl * wave - j.rl * next;
        self.forward[i] = outgoing - self.warp * next_wave;
        next_wave
    }

    #[inline(always)]
    fn propagate_const<const START: usize, const END: usize>(&mut self, mut wave: f32) -> f32 {
        let mut i = START;
        while i < END {
            wave = self.propagate_step(i, wave);
            i += 1;
        }
        wave
    }

    #[inline(always)]
    fn loaded<const START: usize, const PORT: usize, const AFTER: usize, const END: usize>(
        &mut self,
        wave: f32,
        load: &mut SideBranch,
    ) -> f32 {
        let incident = self.propagate_const::<START, PORT>(wave);
        let (back, forward) = load.scatter(
            self.width[PORT - 1],
            self.width[PORT],
            incident,
            self.backward[PORT],
        );
        self.backward[PORT - 1] = back * self.loss;
        let wave = self.advance(PORT, forward * self.loss);
        self.propagate_const::<AFTER, END>(wave)
    }

    #[inline(always)]
    fn radiate(&mut self, incident: f32) -> f32 {
        self.reflection = mix(
            self.reflection,
            OUTLET_REFLECTION * incident,
            self.radiation,
        );
        self.backward[N - 1] = self.reflection;
        let flow = (incident - self.reflection) * self.outlet_scale;
        let change = flow - self.previous_flow;
        self.previous_flow = flow;
        change
    }
}

impl<const N: usize> Tube<N> {
    /// Across a series pressure source the volume velocity remains
    /// continuous. The pressures on its faces differ by `source` Pa.
    fn driven_junction(&mut self, i: usize, pressure: f32, incident: f32) -> f32 {
        let (left, right) = (self.width[i - 1], self.width[i]);
        let (returned, forwarded) = self.joints[i].scatter(incident, self.backward[i]);
        let factor = pressure * left * right / (left * left + right * right);
        self.backward[i - 1] = (returned - factor * right) * self.loss;
        self.advance(i, (forwarded + factor * left) * self.loss)
    }

    fn obstacle(&mut self, wave: f32, position: f32, pressure: f32) -> f32 {
        let left = (position as usize).min(N - 2);
        let fraction = position - left as f32;
        let wave = self.propagate(1..left, wave);
        let wave = self.driven_junction(left, (1.0 - fraction) * pressure, wave);
        let wave = self.driven_junction(left + 1, fraction * pressure, wave);
        self.propagate(left + 2..N, wave)
    }

    pub(super) fn reset(&mut self) {
        self.forward.fill(0.0);
        self.backward.fill(0.0);
        self.reflection = 0.0;
        self.previous_flow = 0.0;
    }

    fn is_quiet(&self) -> bool {
        const FLOOR: f32 = 1e-10;
        self.reflection.abs() < FLOOR
            && self.previous_flow.abs() < FLOOR
            && self.forward.iter().all(|v| v.abs() < FLOOR)
            && self.backward.iter().all(|v| v.abs() < FLOOR)
    }

    pub(super) fn width_at(&self, i: usize) -> f32 {
        self.width[i.saturating_sub(1)..=(i + 1).min(N - 1)]
            .iter()
            .copied()
            .fold(f32::INFINITY, f32::min)
    }

    pub(super) fn radiate_obstacle(&mut self, position: f32, pressure: f32) -> f32 {
        let wave = self.advance(0, 0.18 * self.backward[0]);
        let incident = self.obstacle(wave, position, pressure);
        self.radiate(incident)
    }
}

/// At the velum the incident waves see one common pressure and the three
/// outgoing volume flows sum to zero. A closed velum decouples the nose.
#[cfg(test)]
fn branch(width: [f32; 3], waves: [f32; 3]) -> [f32; 3] {
    let [a, b, c] = width;
    branch_precomputed(width, waves, 2.0 / (a * a + b * b + c * c))
}

#[inline(always)]
fn branch_precomputed(width: [f32; 3], waves: [f32; 3], two_inv_sum_sq: f32) -> [f32; 3] {
    let [a, b, c] = width;
    let [x, y, z] = waves;
    let pressure = (a * x + b * y + c * z) * two_inv_sum_sq;
    [pressure * a - x, pressure * b - y, pressure * c - z]
}

// Mass, stiffness and resistance of each side branch in discrete time.
// Sinus after Maeda (1982), with centimetre units and flow normalized
// by the impedance of a 1 cm² tube. Wall parameters are in the range
// studied by Birkholz (Interspeech 2025).
const SINUS_LOAD: [f32; 3] = {
    const STEP: f32 = 100.0 * SOUND_SPEED / RATE;
    [0.57 / (0.128 * STEP), STEP / 16.3, 0.13]
};
const WALL_LOAD: [f32; 3] = [18.0 * RATE, 900_000.0 / RATE, 14_000.0];

/// A damped mass on a spring attached to the side of a duct. The same
/// equations describe tissue moving under pressure and air moving through
/// the neck of a cavity. Integrate the load and the junction together so
/// no extra sample of delay is introduced at a side branch.
struct SideBranch {
    coupling: f32,
    conductance: f32,
    inv_denom: f32,
    mass: f32,
    spring: f32,
    admittance: f32,
    velocity: f32,
    restoring: f32,
}

impl SideBranch {
    fn new(mass: f32, spring: f32, resistance: f32) -> Self {
        let admittance = 1.0 / (mass + spring + resistance);
        Self {
            coupling: 1.0,
            conductance: admittance,
            inv_denom: 1.0 / (2.0 + admittance),
            mass,
            spring,
            admittance,
            velocity: 0.0,
            restoring: 0.0,
        }
    }

    fn sinus() -> Self {
        let [mass, spring, resistance] = SINUS_LOAD;
        Self::new(mass, spring, resistance)
    }

    fn wall() -> Self {
        let [mass, spring, resistance] = WALL_LOAD;
        Self::new(mass, spring, resistance)
    }

    fn set_coupling(&mut self, coupling: f32, left: f32, right: f32) {
        self.coupling = coupling;
        self.conductance = coupling * self.admittance;
        self.inv_denom = 1.0 / (left * left + right * right + self.conductance * coupling);
    }

    fn prepare_scatter(&mut self, left: f32, right: f32) {
        self.conductance = self.coupling * self.admittance;
        self.inv_denom = 1.0 / (left * left + right * right + self.conductance * self.coupling);
    }

    fn cover(&mut self, widths: &[f32], left: f32, right: f32) {
        // One effective patch on each side of the velum. Sum the areas
        // of the cylindrical walls and attach the mass midway along it.
        // 2 * sqrt(pi) * 0.01 * (SOUND_SPEED / RATE) * IMPEDANCE
        const COVER_SCALE: f32 = 1080.503_8;
        let sum: f32 = widths.iter().sum();
        let coupling = (COVER_SCALE * sum).sqrt();
        self.set_coupling(coupling, left, right);
    }

    fn flow(&self) -> f32 {
        self.velocity * self.coupling * (1.0 / IMPEDANCE)
    }

    fn is_quiet(&self) -> bool {
        const FLOOR: f32 = 1e-10;
        self.velocity.abs() < FLOOR && self.restoring.abs() < FLOOR
    }

    fn reset(&mut self) {
        self.velocity = 0.0;
        self.restoring = 0.0;
    }

    #[inline(always)]
    fn scatter(&mut self, left: f32, right: f32, x: f32, y: f32) -> (f32, f32) {
        let history = self.mass * self.velocity - self.restoring;
        let pressure = (2.0 * (left * x + right * y) - self.conductance * history) * self.inv_denom;
        self.velocity = self.admittance * (self.coupling * pressure + history);
        self.restoring += self.spring * self.velocity;
        (left * pressure - x, right * pressure - y)
    }
}

pub(super) struct Airway {
    mouth: Tube<LENGTH>,
    nose: Tube<NOSE>,
    nose_opened: bool,
    nose_closed_samples: u32,
    velum_two_inv_sum_sq: f32,
    sinus: SideBranch,
    pharynx: SideBranch,
    cheeks: SideBranch,
    wall_flow: f32,
    trachea: Trachea,
    chest: Option<Chest>,
    length: f32,
    pub(super) spread: f32,
    driving: f32,
    pressure_ratio: f32,
    subglottal: f32,
    folds: Folds,
    pressure: MouthPressure,
    ventricle: Ventricle,
    feedback: f32,
}

impl Airway {
    pub(super) fn folds_mut(&mut self) -> &mut Folds {
        &mut self.folds
    }

    pub(super) fn folds(&self) -> &Folds {
        &self.folds
    }

    pub(super) fn mouth_pressure(&self) -> &MouthPressure {
        &self.pressure
    }

    pub(super) fn subglottal(&self) -> f32 {
        self.subglottal
    }

    pub(super) fn driving(&self) -> f32 {
        self.driving
    }

    pub(super) fn reserve(&self) -> Option<f32> {
        self.chest
            .as_ref()
            .map(|chest| chest.available(self.driving))
    }

    /// Reset acoustic state at a rest while preserving the air budget.
    pub(super) fn breathe(&mut self, before: &Self, seconds: f32) {
        self.chest = before.chest;
        if let Some(chest) = &mut self.chest {
            chest.inhale(seconds);
        }
    }

    /// Transfer the air supply without replenishing it or resetting recoil.
    pub(super) fn preserve_air(&mut self, before: &Self) {
        self.chest = before.chest;
    }

    pub(super) fn new(larynx: Larynx, scale: f32, lungs: Option<Lungs>) -> Self {
        let mut nose = Tube::new(NASAL_LOSS, scale);
        nose.tune(&NASAL_AREAS.map(f32::sqrt), 1.0);
        let mut sinus = SideBranch::sinus();
        sinus.prepare_scatter(nose.width[SINUS_PORT - 1], nose.width[SINUS_PORT]);
        let mouth = Tube::new(ORAL_LOSS, scale);
        let mut pharynx = SideBranch::wall();
        pharynx.prepare_scatter(mouth.width[PHARYNX_PORT - 1], mouth.width[PHARYNX_PORT]);
        let mut cheeks = SideBranch::wall();
        cheeks.prepare_scatter(mouth.width[CHEEKS_PORT - 1], mouth.width[CHEEKS_PORT]);
        let (va, vb, vc) = (mouth.width[VELUM - 1], mouth.width[VELUM], nose.width[0]);
        let velum_two_inv_sum_sq = 2.0 / (va * va + vb * vb + vc * vc);
        Self {
            mouth,
            nose,
            nose_opened: false,
            nose_closed_samples: 0,
            velum_two_inv_sum_sq,
            sinus,
            pharynx,
            cheeks,
            wall_flow: 0.0,
            trachea: Trachea::new(),
            chest: lungs.map(Chest::new),
            length: larynx.length * 0.001,
            spread: larynx.spread,
            driving: 0.0,
            pressure_ratio: 0.0,
            subglottal: 0.0,
            folds: Folds::default(),
            pressure: MouthPressure::default(),
            ventricle: Ventricle::new(1.0),
            feedback: larynx.coupling,
        }
    }

    pub(super) fn shape(&mut self, target: &[f32; LENGTH], velum: f32, initial: bool) {
        self.shape_with_rates(
            target,
            velum,
            if initial { 1.0 } else { 0.0107 },
            if initial { 1.0 } else { 0.0092 },
            initial,
        );
    }

    pub(super) fn shape_with_rates(
        &mut self,
        target: &[f32; LENGTH],
        velum: f32,
        oral_rate: f32,
        nasal_rate: f32,
        initial: bool,
    ) {
        let oral_moved = self.mouth.tune(target, oral_rate);
        let (throat, mouth) = self.mouth.width.split_at(VELUM);
        if oral_moved {
            self.pharynx.cover(
                throat,
                self.mouth.width[PHARYNX_PORT - 1],
                self.mouth.width[PHARYNX_PORT],
            );
            self.cheeks.cover(
                mouth,
                self.mouth.width[CHEEKS_PORT - 1],
                self.mouth.width[CHEEKS_PORT],
            );
            self.ventricle.shape(throat[0]);
        }
        let nose = &mut self.nose;
        let aperture = mix(nose.width[0], velum, nasal_rate);
        // Lowering the soft palate opens a short passage into the nose.
        let area = aperture.powi(2);
        let nasal_moved = initial || aperture != nose.width[0];
        if oral_moved || nasal_moved {
            self.pressure.shape(mouth, area);
        }
        if nasal_moved {
            nose.width[0] = aperture;
            nose.width[1] = (NASAL_AREAS[1] + VELUM_EXPANSION[1] * area).sqrt();
            nose.width[2] = (NASAL_AREAS[2] + VELUM_EXPANSION[2] * area).sqrt();
            for i in 1..=3 {
                nose.joints[i] =
                    Junction::with_scale(nose.width[i - 1], nose.width[i], nose.loss, nose.warp);
            }
        }
        if oral_moved || nasal_moved {
            let (va, vb, vc) = (
                self.mouth.width[VELUM - 1],
                self.mouth.width[VELUM],
                nose.width[0],
            );
            self.velum_two_inv_sum_sq = 2.0 / (va * va + vb * vb + vc * vc);
        }
        if aperture > 1e-6 {
            self.nose_opened = true;
            self.nose_closed_samples = 0;
        } else if self.nose_opened {
            self.nose_closed_samples = self.nose_closed_samples.saturating_add(1);
            if self.nose_closed_samples >= 512
                && self.nose_closed_samples.is_multiple_of(256)
                && self.nose.is_quiet()
                && self.sinus.is_quiet()
            {
                self.nose.reset();
                self.sinus.reset();
                self.nose_opened = false;
            }
        }
    }

    pub(super) fn oral_tube(&self) -> &Tube<LENGTH> {
        &self.mouth
    }

    pub(super) fn oral_jet(&self) -> (f32, f32) {
        (self.pressure.speed(), self.pressure.constriction_width())
    }

    pub(super) fn jet_gain(&self) -> f32 {
        self.pressure.gain() * self.pressure_ratio
    }

    pub(super) fn step(
        &mut self,
        hz: f32,
        pressure: f32,
        adduction: f32,
        tension: f32,
        weight: f32,
        turbulence: f32,
    ) -> f32 {
        let returning = self.mouth.backward[0];
        // Combine the two acoustic loads across the moving folds. Flow
        // changes the pressure below the folds and drives the tube above.
        self.driving = self
            .chest
            .as_ref()
            .map_or(pressure, |c| c.pressure(pressure));
        self.pressure_ratio = if self.chest.is_none() && pressure >= 0.001 && pressure.is_finite() {
            1.0
        } else {
            (self.driving / pressure.max(0.001)).sqrt()
        };
        let supply = self.driving + self.trachea.returning(self.feedback);
        let driver = supply - self.pressure.load();
        let tissue = Tissue {
            length: self.length,
            spread: self.spread,
            weight,
        };
        let (flow, wave) = self.ventricle.exchange(returning, |offset, impedance| {
            self.folds.step_with_tissue(
                hz,
                driver - self.feedback * offset,
                LOAD + self.feedback * impedance,
                adduction,
                tension,
                tissue,
            )
        });
        self.subglottal = supply - LOAD * flow;
        self.trachea.step(flow);
        self.pressure.step(flow);
        if let Some(chest) = &mut self.chest {
            chest.step(self.driving, flow);
        }

        // Turbulence is a separate source at the outlet. The passive load
        // above uses the same glottal flow as the trachea and the chest.
        let air = self.pressure_ratio * turbulence * (0.34 * flow.abs() + 0.00012);
        self.propagate(wave + air * self.ventricle.imp_inv_width())
    }

    /// Propagate a prescribed true-glottal flow through the passive ventricle and tract.
    pub(super) fn prescribe_flow(&mut self, flow: f32) -> [f32; 3] {
        let returning = self.mouth.backward[0];
        let (_, outward) = self.ventricle.exchange(returning, |_, _| flow);
        self.propagate_ports(outward)
    }

    fn propagate(&mut self, input: f32) -> f32 {
        let [lips, nose, walls] = self.propagate_ports(input);
        radiation(lips + nose + walls)
    }

    fn propagate_ports(&mut self, input: f32) -> [f32; 3] {
        let (mouth, nose, i) = (&mut self.mouth, &mut self.nose, VELUM);
        let initial = mouth.advance(0, input);
        let incoming =
            mouth.loaded::<1, PHARYNX_PORT, { PHARYNX_PORT + 1 }, VELUM>(initial, &mut self.pharynx);
        let [back, oral, nasal] = branch_precomputed(
            [mouth.width[i - 1], mouth.width[i], nose.width[0]],
            [incoming, mouth.backward[i], nose.backward[0]],
            self.velum_two_inv_sum_sq,
        );
        mouth.backward[i - 1] = back * mouth.loss;
        let oral = mouth.advance(i, oral * mouth.loss);
        let nasal = nose.advance(0, nasal);
        let (lips, nostrils) = if self.nose_opened {
            // Interleave the independent oral (13..22) and nasal (1..16) FMA
            // chains so out-of-order FP units execute both dependency paths
            // in parallel (bit-exact).
            let mut o_wave = oral;
            let mut n_wave = nasal;
            // Oral 13..CHEEKS_PORT (4 steps) alongside Nasal 1..5 (4 steps)
            for k in 0..(CHEEKS_PORT - (VELUM + 1)) {
                o_wave = mouth.propagate_step(VELUM + 1 + k, o_wave);
                n_wave = nose.propagate_step(1 + k, n_wave);
            }
            let (ob, of) = self.cheeks.scatter(
                mouth.width[CHEEKS_PORT - 1],
                mouth.width[CHEEKS_PORT],
                o_wave,
                mouth.backward[CHEEKS_PORT],
            );
            mouth.backward[CHEEKS_PORT - 1] = ob * mouth.loss;
            o_wave = mouth.advance(CHEEKS_PORT, of * mouth.loss);
            // Nasal 5..SINUS_PORT (2 steps) alongside Oral 18..20 (2 steps)
            let mut o_idx = CHEEKS_PORT + 1;
            let mut n_idx = 1 + (CHEEKS_PORT - (VELUM + 1));
            while n_idx < SINUS_PORT {
                if o_idx < LENGTH {
                    o_wave = mouth.propagate_step(o_idx, o_wave);
                    o_idx += 1;
                }
                n_wave = nose.propagate_step(n_idx, n_wave);
                n_idx += 1;
            }
            let (nb, nf) = self.sinus.scatter(
                nose.width[SINUS_PORT - 1],
                nose.width[SINUS_PORT],
                n_wave,
                nose.backward[SINUS_PORT],
            );
            nose.backward[SINUS_PORT - 1] = nb * nose.loss;
            n_wave = nose.advance(SINUS_PORT, nf * nose.loss);
            n_idx = SINUS_PORT + 1;
            while o_idx < LENGTH && n_idx < NOSE {
                o_wave = mouth.propagate_step(o_idx, o_wave);
                n_wave = nose.propagate_step(n_idx, n_wave);
                o_idx += 1;
                n_idx += 1;
            }
            while o_idx < LENGTH {
                o_wave = mouth.propagate_step(o_idx, o_wave);
                o_idx += 1;
            }
            while n_idx < NOSE {
                n_wave = nose.propagate_step(n_idx, n_wave);
                n_idx += 1;
            }
            (o_wave, nose.radiate(n_wave))
        } else {
            // Preserve the entrance delay above. Its closed first junction
            // reflects with coefficient -1 and transmits exactly zero.
            // The tube and sinus beyond it stay at rest until first opened.
            let lips = mouth
                .loaded::<{ VELUM + 1 }, CHEEKS_PORT, { CHEEKS_PORT + 1 }, LENGTH>(
                    oral,
                    &mut self.cheeks,
                );
            (lips, 0.0)
        };

        // During a voiced closure the lips may radiate almost nothing,
        // but sound is still conducted through the cheeks and throat.
        let flow = self.pharynx.flow() + self.cheeks.flow();
        let wall = flow - self.wall_flow;
        self.wall_flow = flow;
        [mouth.radiate(lips), nostrils, wall]
    }
}

/// Convert the change in radiated flow into the solver's output units.
pub(super) fn radiation(difference: f32) -> f32 {
    difference * RATE * RADIATION_GAIN
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closed_nose_keeps_its_entrance_delay_and_rings_after_opening() {
        for scale in [0.5, 1.0, 1.13, 2.0] {
            let mut fast = Airway::new(Larynx::default(), scale, None);
            let mut full = Airway::new(Larynx::default(), scale, None);
            full.nose_opened = true;
            let mut tail: f32 = 0.0;
            for sample in 0..1024 {
                let oral =
                    std::array::from_fn(|i| 0.1 + 1.4 * ((sample + i * 41) as f32).sin().abs());
                let opening = if (256..384).contains(&sample) {
                    0.68
                } else {
                    0.0
                };
                let initial = sample == 0 || sample == 384;
                fast.shape(&oral, opening, initial);
                full.shape(&oral, opening, initial);
                let flow = match sample % 4 {
                    0 => 8e-5,
                    1 => -8e-5,
                    2 => -0.0,
                    _ => 0.0,
                };
                let fast_response = fast.prescribe_flow(flow);
                let full_response = full.prescribe_flow(flow);
                assert_eq!(
                    fast_response.map(f32::to_bits),
                    full_response.map(f32::to_bits)
                );
                if sample < 256 {
                    assert_eq!(fast_response[1].to_bits(), 0.0_f32.to_bits());
                }
                if sample >= 384 {
                    tail = tail.max(fast_response[1].abs());
                }
            }
            assert!(
                tail > 1e-8,
                "the newly closed port still has a ringing nose"
            );
        }
    }

    #[test]
    fn copying_jet_coefficients_respects_full_update_rounding() {
        let mut source = Tube::<4>::new(0.997, 1.13);
        let mut jet = Tube::<4>::new(0.982, 1.13);
        let mut full = Tube::<4>::new(0.982, 1.13);
        for (step, target) in [
            [4.8, 0.2, 2.2, 0.5],
            [0.01, 1.4, 0.05, 2.4],
            [1.3; 4],
            [1.3; 4],
        ]
        .iter()
        .enumerate()
        {
            if step == 1 {
                // The jet was inactive during this intermediate mouth movement.
                source.tune(&[0.013, 1.1, 0.06, 2.0], 1.0);
            }
            source.tune(target, 1.0);
            full.tune(&source.width, 1.0);
            jet.tune_like(&source);
            if step == 1 {
                assert_ne!(full.width, source.width);
            }
            assert_eq!(jet.width.map(f32::to_bits), full.width.map(f32::to_bits));
            for (actual, expected) in jet.joints.iter().zip(full.joints) {
                assert_eq!(actual.reflection.to_bits(), expected.reflection.to_bits());
                assert_eq!(
                    actual.transmission.to_bits(),
                    expected.transmission.to_bits()
                );
            }
            assert_eq!(jet.radiation.to_bits(), full.radiation.to_bits());
            let noise = 30.0 * (step as f32 * 0.61).cos();
            let actual = jet.radiate_obstacle(2.27, noise);
            let expected = full.radiate_obstacle(2.27, noise);
            assert_eq!(actual.to_bits(), expected.to_bits());
        }
    }

    #[test]
    fn prescribed_flow_superposes_and_the_radiation_decays() {
        fn response(input: impl Fn(usize) -> f32) -> Vec<[f32; 3]> {
            let mut tract = Airway::new(Larynx::default(), 1.13, None);
            let widths = std::array::from_fn(|i| 0.6 + 0.7 * i as f32 / LENGTH as f32);
            tract.shape(&widths, 0.38, true);
            (0..4096).map(|i| tract.prescribe_flow(input(i))).collect()
        }

        let zero = response(|_| 0.0);
        assert!(zero.iter().flatten().all(|&sample| sample == 0.0));
        let first = response(|i| if i == 0 { 1.0 } else { 0.0 });
        let second = response(|i| if i == 19 { -0.38 } else { 0.0 });
        let both = response(|i| match i {
            0 => 1.0,
            19 => -0.38,
            _ => 0.0,
        });
        let energy = |data: &[[f32; 3]], component| {
            data.iter()
                .map(|row| f64::from(row[component]).powi(2))
                .sum::<f64>()
        };
        for component in 0..3 {
            let total = energy(&first, component);
            let tail = energy(&first[2048..], component);
            let quieter = energy(&second, component);
            assert!(
                total > 0.0 && tail < total * 1e-8,
                "component {component}: tail {tail}, total {total}"
            );
            assert!((quieter / total - 0.38_f64.powi(2)).abs() < 2e-6);
        }
        let peak = first
            .iter()
            .flatten()
            .map(|value| value.abs())
            .fold(0.0_f32, f32::max);
        for ((a, b), both) in first.iter().zip(&second).zip(&both) {
            for j in 0..3 {
                assert!((a[j] + b[j] - both[j]).abs() < 1e-5 * peak);
            }
        }
    }

    #[test]
    fn an_obstacle_raises_pressure_without_adding_volume_flow() {
        let mut tube = Tube::<3>::new(1.0, 1.0);
        let left: f32 = 0.31;
        let right: f32 = 1.19;
        tube.tune(&[left, right, 0.82], 1.0);
        let incoming_left = 7.2;
        let incoming_right = -8.0;
        let pressure = 120.0;
        tube.backward[1] = incoming_right;
        tube.driven_junction(1, pressure, incoming_left);
        let outgoing_left = tube.backward[0];
        let outgoing_right = tube.forward[1];
        let pressure_left = (incoming_left + outgoing_left) / left;
        let pressure_right = (outgoing_right + incoming_right) / right;
        let flow_left = left * (incoming_left - outgoing_left);
        let flow_right = right * (outgoing_right - incoming_right);
        assert!((pressure_right - pressure_left - pressure).abs() < 0.0001);
        assert!((flow_right - flow_left).abs() < 0.0001);
    }

    fn energy(waves: &[f32]) -> f32 {
        waves.iter().map(|x| x * x).sum()
    }

    #[test]
    fn the_velum_changes_the_path_of_energy_and_preserves_its_sum() {
        let incoming = [0.27, -0.35, 0.59];
        for opening in [0.0, 0.05, 0.6, 1.5] {
            let widths = [0.62, 1.71, opening];
            let outgoing = branch(widths, incoming);
            assert!((energy(&incoming) - energy(&outgoing)).abs() < 1e-6);

            // Volume flow is proportional to sqrt(area) times the
            // difference of the two power-normalized waves.
            let net: f32 = (0..3)
                .map(|i| widths[i] * (incoming[i] - outgoing[i]))
                .sum();
            assert!(net.abs() < 1e-6);
        }

        let [x, y, z] = incoming;
        let [left, right, nasal] = branch([0.62, 1.71, 0.0], incoming);
        let (a, b) = Junction::new(0.62, 1.71).scatter(x, y);
        assert!((left - a).abs() < 1e-6 && (right - b).abs() < 1e-6);
        assert_eq!(nasal, -z);
    }

    #[test]
    fn a_fractional_length_changes_travel_time_without_changing_energy() {
        for scale in [0.5, 0.98, 1.0, 1.02, 1.6, 2.0] {
            let mut tube = Tube::<1>::new(1.0, scale);
            let mut response = [0.0; 64];
            for (i, value) in response.iter_mut().enumerate() {
                *value = tube.advance(0, if i == 0 { 1.0 } else { 0.0 });
            }
            assert!((energy(&response) - 1.0).abs() < 1e-6);
            // The first moment of a unit-gain impulse response gives
            // its delay at DC. Add one sample for the return path.
            let delay: f32 = response.iter().enumerate().map(|(i, x)| i as f32 * x).sum();
            assert!((1.0 + delay - 2.0 / scale).abs() < 1e-5);
        }
    }

    #[test]
    fn a_closed_glottis_resolves_the_first_three_schwa_resonances() {
        use super::super::{areas::target, geometry::Geometry};
        use rustfft::{num_complex::Complex32, FftPlanner};

        let shape = Geometry::new(target('ə', false).unwrap(), 0.0);
        let mut airway = Airway::new(Larynx::default(), 1.0, None);
        airway.shape(&shape.width, 0.0, true);

        // Inject one volume impulse, then impose zero glottal flow. The
        // ventricle, yielding walls and lip radiation remain in circuit.
        let mut response = Vec::with_capacity(12_000);
        for i in 0..12_000 {
            let b = airway.mouth.backward[0];
            let (_, wave) = airway
                .ventricle
                .exchange(b, |_, _| if i == 0 { 1.0e-6 } else { 0.0 });
            response.push(Complex32::from(airway.propagate(wave)));
        }
        FftPlanner::new()
            .plan_fft_forward(response.len())
            .process(&mut response);

        // Four Hz per bin. These bounds constrain this particular shape
        // and solver. A broad spectral envelope can miss excess damping.
        let power = |i: usize| response[i].norm_sqr();
        for (center, bandwidth) in [
            (480..=570, 44..=92),
            (1770..=1950, 66..=140),
            (2530..=2830, 100..=200),
        ] {
            let peak = (center.start() / 4 - 25..=center.end() / 4 + 25)
                .max_by(|&i, &j| power(i).total_cmp(&power(j)))
                .unwrap();
            let half = power(peak) * 0.5;
            let left = (0..peak).rev().find(|&i| power(i) < half).unwrap();
            let right = (peak..response.len() / 2)
                .find(|&i| power(i) < half)
                .unwrap();
            let width = 4 * (right - left - 1);
            assert!(
                center.contains(&(peak * 4)) && bandwidth.contains(&width),
                "peak {} Hz, half-power width {width} Hz",
                peak * 4
            );
        }
    }

    #[test]
    fn a_loaded_tract_rings_down_after_a_pressure_impulse() {
        for scale in [0.5, 1.0, 2.0] {
            let mut airway = Airway::new(Larynx::default(), scale, None);
            let mut widths = [1.15; LENGTH];
            widths[VELUM + 2] = 0.04;
            airway.shape(&widths, 1.18, true);
            let mut peak = 0.0_f32;
            let mut tail = 0.0_f32;
            for i in 0..4800 {
                // A closed glottis reflects the incident pressure.
                let impulse = if i == 0 { 800.0 } else { 0.0 };
                let sample = airway.propagate(impulse + airway.mouth.backward[0]);
                assert!(sample.is_finite());
                peak = peak.max(sample.abs());
                if i >= 4000 {
                    tail = tail.max(sample.abs());
                }
            }
            assert!(
                peak > 0.01 && tail < peak * 1e-4,
                "peak {peak}, tail {tail}"
            );
        }
    }
}

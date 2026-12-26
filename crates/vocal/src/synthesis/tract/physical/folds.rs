//! A symmetrical two-mass glottis with pitch controlled through tissue loading.
//!
//! The lower and upper masses resolve inferior-to-superior motion of the cover.
//! Their effective mass and thickness describe the part of each fold that
//! moves. Longitudinal strain and cover participation change with the
//! requested register. The laws here describe a reduced model inspired by
//! Titze and Story (2002), doi:10.1121/1.1496080, and Zhang (2023),
//! doi:10.1016/j.jvoice.2023.02.021.

const RATE: f32 = 48_000.0;
// Modal values in SI units for the lower and upper cover masses.
const INVERSE_MASS: [f32; 2] = [8_000.0, 40_000.0];
const STIFFNESS: [f32; 2] = [80.0, 8.0];
const DAMPING: [f32; 2] = [0.016, 0.009];
const COUPLING: f32 = 25.0;
const AIR_DENSITY: f32 = 1.2;
const AIR_VISCOSITY: f32 = 1.8e-5;
// The effective vibrating medial surface and the parts of the jet path
// that contribute to viscous loss and inertance, in metres.
const MEDIAL_THICKNESS: f32 = 0.0025;
pub(super) const VISCOUS_LENGTH: f32 = 0.000625;
pub(super) const JET_LENGTH: f32 = 0.00336;
const TAPER: f32 = 0.000_170_4;
const LIP_RADIUS: f32 = 0.000_102_4;

// Three-point Gauss quadrature along the length of each vocal fold. A
// varying gap allows the front to close while the back still passes air.
// Inspired by Birkholz et al. (2011), doi:10.21437/Interspeech.2011-685.
const LONGITUDINAL_STATIONS: [(f32, f32); 3] = [
    (-0.387_298_35, 5.0 / 18.0),
    (0.0, 4.0 / 9.0),
    (0.387_298_35, 5.0 / 18.0),
];

#[derive(Clone, Copy)]
pub(super) struct Tissue {
    /// Resting vocal fold length in metres.
    pub length: f32,
    /// Participation of deep tissue, from a thin edge (-1) to thick folds (1).
    pub weight: f32,
    /// Additional posterior abduction, from zero to a triangular glottis (1).
    pub spread: f32,
}

impl Default for Tissue {
    fn default() -> Self {
        Self {
            length: 0.014,
            weight: 0.0,
            spread: 0.0,
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(super) struct MedialSurface {
    pub depth: f32,
    pub rounding: f32,
}

impl Default for MedialSurface {
    fn default() -> Self {
        Self {
            depth: 1.0,
            rounding: 1.0,
        }
    }
}

#[derive(Default)]
pub(super) struct Folds {
    surface: MedialSurface,
    lower: f32,
    upper: f32,
    lower_velocity: f32,
    upper_velocity: f32,
    flow: f32,
    glottal_area: f32,
    target_cycles: f32,
    trough: f32,
    last_peak: f32,
    has_peak: bool,
    stiffness_trim: f32,
    prepared: Option<PreparedStep>,
}

#[derive(Clone, Copy)]
struct Posture {
    length: f32,
    thickness: f32,
    width_scale: f32,
    edge_scale: f32,
    rounding: f32,
    longitudinal_spread: f32,
    rest: f32,
    convergence: f32,
    leak: f32,
    coupling: f32,
    stiffness: f32,
    inverse_mass: f32,
    damping: f32,
    speed: f32,
}

impl Posture {
    #[cfg(test)]
    fn new(hz: f32, adduction: f32, tension: f32, tissue: Tissue, stiffness_trim: f32) -> Self {
        Self::with_surface(
            hz,
            adduction,
            tension,
            tissue,
            stiffness_trim,
            MedialSurface::default(),
        )
    }

    fn with_surface(
        hz: f32,
        adduction: f32,
        tension: f32,
        tissue: Tissue,
        stiffness_trim: f32,
        surface: MedialSurface,
    ) -> Self {
        let weight = tissue.weight.clamp(-1.0, 1.0);
        let neutral_length = tissue.length.clamp(0.009, 0.022);
        let relative_pitch = hz * (neutral_length / 0.014);
        let high = smooth((relative_pitch - 145.0) / 460.0);
        let abduction = (1.0 - adduction).powi(2);
        let elongation = 1.0 + 0.24 * high;
        let medial_depth = 1.0 - 0.32 * high;
        let length = neutral_length * (elongation - 0.062 * weight);
        let spread = tissue.spread.clamp(0.0, 1.0);
        let thickness =
            (medial_depth + 0.21 * weight + 0.10 * tension) * (1.0 - 0.10 * spread) * surface.depth;

        // Increasing longitudinal strain stiffens the folds. At higher
        // registers less of the deep tissue moves with the cover. The two
        // effects together determine the natural frequency sqrt(k/m).
        let modal_ratio = hz / (136.0 + 29.0 * (adduction - 0.6));
        let strain = modal_ratio.clamp(0.25, 12.0);
        let base_stiffness = strain.sqrt() * (1.0 + 0.15 * weight);
        let modal_ratio_sq = modal_ratio * modal_ratio;
        let inv_base = 1.0 / base_stiffness;
        let stiffness = base_stiffness * stiffness_trim;
        // `stiffness / effective_mass == modal_ratio^2 * stiffness_trim`.
        let speed = if stiffness_trim == 1.0 {
            modal_ratio
        } else {
            modal_ratio * stiffness_trim.sqrt()
        };
        let inverse_mass = modal_ratio_sq * inv_base;
        let inv_stiffness = if stiffness_trim == 1.0 {
            inv_base
        } else {
            inv_base / stiffness_trim
        };
        // A wider cover offers a larger surface for aerodynamic loading.
        // Allow a larger displacement and prephonatory opening in that range.
        let width_scale = ((length * (1.0 / 0.014)) * thickness * inv_stiffness)
            .sqrt()
            .clamp(0.38, 1.9);
        // Rotate the medial edges apart around the anterior attachment.
        let longitudinal_spread = 0.00030 * spread * width_scale;
        let rest = (0.00044 - 0.00045 * adduction - 0.00002 * tension + 0.00012 * abduction)
            * width_scale
            - 0.000035 * weight
            - 0.000036 * high
            + 0.5 * longitudinal_spread;
        let convergence = 0.00012 * thickness * width_scale;
        let leak = 0.000070 * abduction + 0.000017 * (high - weight).max(0.0);
        Self {
            length,
            thickness,
            width_scale,
            // Model less rounding along the contact edge as the cover
            // stretches and thins. Extra body participation changes the
            // collision force independently of this register adjustment.
            edge_scale: medial_depth / elongation * surface.rounding,
            rounding: surface.rounding,
            longitudinal_spread,
            rest,
            convergence,
            leak,
            coupling: COUPLING * stiffness * (1.0 + 0.22 * tension) / thickness,
            stiffness,
            inverse_mass,
            damping: (1.0 + 1.4 * abduction - 0.055 * high) * (base_stiffness / modal_ratio_sq) * speed,
            speed,
        }
    }
}

#[derive(Clone, Copy)]
struct PreparedStep {
    controls: [u32; 7],
    pose: Posture,
    steps: usize,
    dt: f32,
    cycles: f32,
}

impl Folds {
    pub(super) fn medial_surface(&self) -> MedialSurface {
        self.surface
    }

    pub(super) fn set_medial_surface(&mut self, surface: MedialSurface) {
        if self.surface != surface {
            self.surface = surface;
            // The aperture changed, but displacement, velocity, flow and the
            // stiffness tracker remain in their existing physical units.
            self.prepared = None;
        }
    }

    #[inline(always)]
    fn prepare(
        &mut self,
        hz: f32,
        adduction: f32,
        tension: f32,
        tissue: Tissue,
        stiffness_trim: f32,
    ) -> Option<PreparedStep> {
        let values = [
            hz,
            adduction,
            tension,
            tissue.length,
            tissue.weight,
            tissue.spread,
            stiffness_trim,
        ];
        let controls = values.map(f32::to_bits);
        if let Some(prepared) = self.prepared {
            if prepared.controls == controls {
                return Some(prepared);
            }
        }
        if !values.iter().all(|value| value.is_finite()) {
            return None;
        }
        let hz = hz.clamp(32.0, 2_100.0);
        let adduction = adduction.clamp(0.0, 1.0);
        let tension = tension.clamp(-1.0, 1.0);
        let pose =
            Posture::with_surface(hz, adduction, tension, tissue, stiffness_trim, self.surface);

        let steps = (pose.speed / (0.000_073 * RATE)).ceil() as usize;
        let dt = 1.0 / (RATE * steps as f32);
        let prepared = PreparedStep {
            controls,
            pose,
            steps,
            dt,
            cycles: hz * dt,
        };
        self.prepared = Some(prepared);
        Some(prepared)
    }

    #[cfg(test)]
    /// Advance one acoustic sample at 48 kHz. All mechanical state remains in
    /// metres, metres per second and seconds through a change in pitch.
    pub(super) fn step(
        &mut self,
        hz: f32,
        pressure: f32,
        impedance: f32,
        adduction: f32,
        tension: f32,
    ) -> f32 {
        self.step_with_tissue(
            hz,
            pressure,
            impedance,
            adduction,
            tension,
            Tissue::default(),
        )
    }

    /// Returns the signed glottal volume flow in m³/s. The incident pressure
    /// and impedance satisfy the acoustic load line P = pressure - Z * flow.
    pub(super) fn step_with_tissue(
        &mut self,
        hz: f32,
        pressure: f32,
        impedance: f32,
        adduction: f32,
        tension: f32,
        tissue: Tissue,
    ) -> f32 {
        if !pressure.is_finite() || !impedance.is_finite() {
            return 0.0;
        }
        let pressure = pressure.clamp(-4_000.0, 4_000.0);
        let impedance = impedance.clamp(0.0, 50_000_000.0);
        let stiffness_trim = if self.stiffness_trim == 0.0 {
            1.0
        } else {
            self.stiffness_trim
        };
        let Some(PreparedStep {
            pose,
            steps,
            dt,
            cycles,
            ..
        }) = self.prepare(hz, adduction, tension, tissue, stiffness_trim)
        else {
            return 0.0;
        };
        let mut flow = 0.0;
        let no_spread = pose.longitudinal_spread == 0.0;
        let taper = TAPER * pose.width_scale * pose.edge_scale;
        let lip_r2 = (LIP_RADIUS * pose.width_scale * pose.rounding).powi(2);
        let viscous_depth = VISCOUS_LENGTH * pose.thickness;
        let jet_num = AIR_DENSITY * JET_LENGTH * pose.thickness;
        let area_factor = 2.0 * pose.length;
        let force_scale = pose.length * MEDIAL_THICKNESS * pose.thickness;
        for _ in 0..steps {
            let lower_gap = pose.rest + self.lower + pose.convergence;
            let upper_gap = pose.rest + self.upper;
            let gap = if no_spread {
                let separation = ((lower_gap - upper_gap).powi(2) + lip_r2).sqrt();
                rounded_gap(0.5 * (lower_gap + upper_gap - separation), taper) + pose.leak
            } else {
                opening(lower_gap, upper_gap, pose) + pose.leak
            };

            // Solve the inertance of the air in the constriction implicitly.
            // The acoustic load is evaluated along the same volume-flow axis.
            self.glottal_area = area_factor * gap;
            let area = self.glottal_area.max(3e-7);
            let load = jet_num / (dt * area);
            self.flow = flow_with_geometry(
                gap,
                pressure + load * self.flow,
                impedance + load,
                pose.length,
                viscous_depth,
            );
            flow += self.flow;

            let transglottal = pressure - impedance * self.flow;
            let pressure_force = force_scale * transglottal.max(0.0);
            let drive = if no_spread {
                let (loss, exposed) = exposure_with_taper(lower_gap, upper_gap, taper);
                pressure_force * loss * exposed
            } else {
                let mut fraction = 0.0;
                for (position, weight) in LONGITUDINAL_STATIONS {
                    let offset = position * pose.longitudinal_spread;
                    let (loss, exposed) = exposure_with_taper(lower_gap + offset, upper_gap + offset, taper);
                    fraction += weight * (loss * exposed);
                }
                pressure_force * fraction
            };
            let coupling = pose.coupling * (self.lower - self.upper);
            let previous_velocity = self.lower_velocity;
            self.lower_velocity += dt
                * INVERSE_MASS[0]
                * pose.inverse_mass
                * (drive - coupling
                    + tissue_force(0, self.lower, self.lower_velocity, lower_gap, pose));
            self.upper_velocity += dt
                * INVERSE_MASS[1]
                * pose.inverse_mass
                * (coupling + tissue_force(1, self.upper, self.upper_velocity, upper_gap, pose));
            self.lower += dt * self.lower_velocity;
            self.upper += dt * self.upper_velocity;
            self.track_pitch(previous_velocity, cycles, pose.width_scale, stiffness_trim);
        }
        if steps == 1 { flow } else { flow / steps as f32 }
    }

    #[inline(always)]
    fn track_pitch(
        &mut self,
        previous_velocity: f32,
        cycles: f32,
        width_scale: f32,
        stiffness_trim: f32,
    ) {
        self.trough = self.trough.min(self.lower);
        let excursion = self.lower - self.trough;
        if previous_velocity > 0.0
            && self.lower_velocity <= 0.0
            && excursion > 0.000_045 * width_scale
            && self.target_cycles > 0.48
        {
            let crossing = previous_velocity / (previous_velocity - self.lower_velocity);
            let elapsed = self.target_cycles + cycles * crossing;
            let previous_excursion = self.last_peak - self.trough;
            if self.has_peak
                && (0.55..1.7).contains(&elapsed)
                && (0.48..2.1).contains(&(excursion / previous_excursion))
            {
                // Adjust longitudinal stiffness from the observed fold
                // excursion period. Relaxing the glottis can halt phonation
                // altogether, in which case there is no pitch observation.
                // For fixed mass, pitch varies as the square root of
                // stiffness. Apply 80% of the linearized correction and
                // limit the change after a single irregular cycle.
                let correction = (1.6 * (elapsed - 1.0)).clamp(-0.33, 0.45);
                self.stiffness_trim = (stiffness_trim * (1.0 + correction)).clamp(0.50, 1.9);
            }
            self.has_peak = true;
            self.last_peak = self.lower;
            self.trough = self.lower;
            self.target_cycles = cycles * (1.0 - crossing);
        } else {
            self.target_cycles = (self.target_cycles + cycles).min(4.0);
        }
    }

    /// Signed flow through the glottis after the latest integration step.
    pub(super) fn flow(&self) -> f32 {
        self.flow
    }

    /// The latest effective glottal area, including the posterior leak.
    pub(super) fn area_mm2(&self) -> f32 {
        self.glottal_area * 1e6
    }

    /// Inferior and superior tissue positions relative to their resting positions.
    pub(super) fn displacement(&self) -> [f32; 2] {
        [self.lower, self.upper]
    }
}

fn smooth(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// Average the positive opening around the rounded medial edges.
#[inline(always)]
fn opening(lower: f32, upper: f32, pose: Posture) -> f32 {
    let taper = TAPER * pose.width_scale * pose.edge_scale;
    let separation =
        ((lower - upper).powi(2) + (LIP_RADIUS * pose.width_scale * pose.rounding).powi(2)).sqrt();
    let gap = 0.5 * (lower + upper - separation);
    if pose.longitudinal_spread > 0.0 {
        // The local opening f obeys f(g) = g + f(-g). Integrate only
        // around -|g|, then add back the positive part of the mean gap.
        // This avoids subtracting nearly equal endpoint areas when the
        // posterior separation approaches zero.
        let half = 0.5 * pose.longitudinal_spread;
        let distance = taper - gap.abs();
        let rounded = if distance <= -half {
            0.0
        } else if distance >= half {
            (distance.powi(2) + half.powi(2) / 3.0) / (4.0 * taper)
        } else if half - gap.abs() <= taper {
            (distance + half).powi(3) / (24.0 * taper * half)
        } else {
            // The interval spans the entire rounded edge and reaches
            // the linear, fully open part on the far side.
            ((half - gap.abs()).powi(2) + taper.powi(2) / 3.0) / (4.0 * half)
        };
        return gap.max(0.0) + rounded;
    }
    rounded_gap(gap, taper)
}

/// Mean positive half-gap along a uniformly tapered edge.
#[inline(always)]
fn rounded_gap(gap: f32, taper: f32) -> f32 {
    if gap >= taper {
        gap
    } else {
        (gap + taper).max(0.0).powi(2) / (4.0 * taper)
    }
}

/// Fraction of driving pressure at a station and fraction of the inferior
/// edge exposed to that pressure. Use the same rounding as the aperture.
/// The exposed fraction is the derivative of the mean positive gap.
#[inline(always)]
fn exposure_with_taper(lower: f32, upper: f32, taper: f32) -> (f32, f32) {
    let inlet = rounded_gap(lower, taper);
    if inlet == 0.0 {
        return (0.0, 0.0);
    }
    let throat = rounded_gap(upper, taper).min(inlet);
    let exposed = (0.5 + 0.5 * lower / taper).clamp(0.0, 1.0);
    (1.0 - (throat / inlet).powi(2), exposed)
}

#[cfg(test)]
#[inline(always)]
fn exposure(lower: f32, upper: f32, pose: Posture) -> (f32, f32) {
    let taper = TAPER * pose.width_scale * pose.edge_scale;
    exposure_with_taper(lower, upper, taper)
}

#[inline(always)]
fn tissue_force(layer: usize, displacement: f32, velocity: f32, gap: f32, pose: Posture) -> f32 {
    let stretch = (displacement / (0.0012 * pose.width_scale))
        .powi(2)
        .min(4.0);
    let elastic = -STIFFNESS[layer] * pose.stiffness * displacement * (1.0 + stretch);
    // Once the most tightly closed station has opened, all three contact
    // compressions and their extra damping are zero.
    let furthest_station = LONGITUDINAL_STATIONS[2].0 * pose.longitudinal_spread;
    if gap > furthest_station {
        return (elastic + 0.0) - DAMPING[layer] * pose.damping * velocity;
    }
    if pose.longitudinal_spread > 0.0 {
        let mut contact = 0.0;
        let mut damping = 0.0;
        for (position, weight) in LONGITUDINAL_STATIONS {
            let overlap = (-gap - position * pose.longitudinal_spread).max(0.0);
            let compression = (overlap / (0.00018 * pose.width_scale)).min(2.0);
            contact += weight * overlap * (2.0 + compression);
            damping += weight * compression.min(1.0);
        }
        return elastic + contact * STIFFNESS[layer] * pose.stiffness
            - (DAMPING[layer] + 0.023 * damping) * pose.damping * velocity;
    }
    let overlap = (-gap).max(0.0);
    let compression = (overlap / (0.00018 * pose.width_scale)).min(2.0);
    let contact = overlap * STIFFNESS[layer] * pose.stiffness * (2.0 + compression);
    let viscous = (DAMPING[layer] + 0.023 * compression.min(1.0)) * pose.damping * velocity;
    elastic + contact - viscous
}

#[inline(always)]
pub(super) fn flow_with_geometry(
    half_width: f32,
    pressure: f32,
    impedance: f32,
    length: f32,
    depth: f32,
) -> f32 {
    // Solve the Bernoulli and slit-viscosity losses at once with the acoustic
    // load. Use velocity as the unknown so the solution is regular at closure.
    let width = 2.0 * half_width;
    let area = length * width;
    let viscous = 12.0 * AIR_VISCOSITY * depth / width.powi(2).max(1e-14);
    let linear = impedance * area + viscous;
    let discriminant = linear.powi(2) + 2.0 * AIR_DENSITY * pressure.abs();
    area * (2.0 * pressure) / (linear + discriminant.sqrt())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn min_max(flow: &[f32]) -> (f32, f32) {
        flow.iter().copied().fold(
            (f32::INFINITY, f32::NEG_INFINITY),
            |(minimum, maximum), sample| (minimum.min(sample), maximum.max(sample)),
        )
    }

    fn fundamental(flow: &[f32]) -> f32 {
        let (low, high) = min_max(flow);
        let threshold = 0.5 * (low + high);
        let crossings = flow
            .windows(2)
            .enumerate()
            .filter(|(_, x)| x[0] < threshold && x[1] >= threshold)
            .map(|(i, x)| i as f32 + (threshold - x[0]) / (x[1] - x[0]))
            .collect::<Vec<_>>();
        assert!(crossings.len() >= 5, "need at least four cycles");
        RATE * (crossings.len() - 1) as f32 / (crossings[crossings.len() - 1] - crossings[0])
    }

    #[test]
    fn reused_mechanical_step_matches_fresh_preparation_through_pitch_feedback() {
        let mut cached = Folds::default();
        let mut uncached = Folds::default();
        let mut previous_trim = 0.0;
        let mut corrections = 0;
        for sample in 0..4800 {
            let (hz, spread) = match sample {
                0..1200 => (220.0, 0.0),
                1200..2400 => (220.0, 0.55),
                2400..3600 => (505.0, 0.55),
                _ => (1100.0, 0.23),
            };
            let pressure = 1050.0 + 340.0 * (sample as f32 * 0.014).sin();
            let tissue = Tissue {
                spread,
                ..Tissue::default()
            };
            uncached.prepared = None;
            let actual = cached.step_with_tissue(hz, pressure, 3e6, 0.70, 0.09, tissue);
            let expected = uncached.step_with_tissue(hz, pressure, 3e6, 0.70, 0.09, tissue);
            assert_eq!(actual.to_bits(), expected.to_bits());
            assert_eq!(cached.area_mm2().to_bits(), uncached.area_mm2().to_bits());
            assert_eq!(
                cached.displacement().map(f32::to_bits),
                uncached.displacement().map(f32::to_bits)
            );
            if cached.stiffness_trim != previous_trim {
                corrections += 1;
                previous_trim = cached.stiffness_trim;
            }
        }
        assert!(
            corrections > 5,
            "exercise invalidation after real fold periods"
        );
    }

    #[test]
    fn rounded_longitudinal_opening_agrees_with_midpoint_quadrature() {
        const STATIONS: usize = 2048;
        let default = Posture::new(220.0, 0.9, 0.0, Tissue::default(), 1.0);
        for width_scale in [0.38, 1.0, 1.9] {
            let taper = TAPER * width_scale * default.edge_scale;
            let radius = LIP_RADIUS * width_scale;
            for spread in [0.0, 1e-10, 1e-8, 1.01e-8, 0.000_06, 0.000_30] {
                let pose = Posture {
                    width_scale,
                    longitudinal_spread: spread * width_scale,
                    ..default
                };
                for center in [
                    -3.0, -1.5, -1.000_01, -1.0, -0.5, 0.0, 0.5, 1.0, 1.000_01, 1.5, 3.0,
                ] {
                    for difference in [0.0_f32, 0.000_08 * width_scale] {
                        let middle = center * taper + 0.5 * difference.hypot(radius);
                        let lower = middle + 0.5 * difference;
                        let upper = middle - 0.5 * difference;
                        let measured = opening(lower, upper, pose);

                        // Sample the local rounded aperture directly in f64.
                        let taper = f64::from(taper);
                        let radius = f64::from(radius);
                        let expected = (0..STATIONS)
                            .map(|station| {
                                let position = (station as f64 + 0.5) / STATIONS as f64 - 0.5;
                                let offset = position * f64::from(pose.longitudinal_spread);
                                let lower = f64::from(lower) + offset;
                                let upper = f64::from(upper) + offset;
                                let gap = (lower + upper - (lower - upper).hypot(radius)) * 0.5;
                                let rounded = (gap + taper).clamp(0.0, 2.0 * taper);
                                rounded.powi(2) / (4.0 * taper) + (gap - taper).max(0.0)
                            })
                            .sum::<f64>()
                            / STATIONS as f64;

                        let tolerance = 8e-4 * expected + 2e-10 * f64::from(width_scale);
                        assert!(measured.is_finite() && measured >= 0.0);
                        assert!(
                            (f64::from(measured) - expected).abs() < tolerance,
                            "scale {width_scale}, spread {spread}, midpoint {center}, \
                             offset {difference}, expected {expected}, measured {measured}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn pressure_follows_the_exposed_part_of_the_edge() {
        for hz in [96.0, 220.0, 650.0] {
            let pose = Posture::new(hz, 0.84, 0.0, Tissue::default(), 1.0);
            let taper = TAPER * pose.width_scale * pose.edge_scale;
            let step = taper * 0.001;
            assert_eq!(exposure(-taper, -taper, pose), (0.0, 0.0));
            assert_eq!(exposure(2.0 * taper, taper, pose), (0.75, 1.0));
            assert_eq!(exposure(0.0, -taper, pose), (1.0, 0.5));
            for i in -20..=20 {
                let lower = taper * i as f32 / 16.0;
                let slope = (rounded_gap(lower + step, taper) - rounded_gap(lower - step, taper))
                    / (2.0 * step);
                let (loss, exposed) = exposure(lower, lower, pose);
                assert_eq!(loss, 0.0);
                assert!((slope - exposed).abs() < 0.001);
                let (loss, _) = exposure(lower, lower - step, pose);
                // Even as both sides close, a small differential displacement
                // must not release the full pressure onto the inferior mass.
                assert!((0.0..0.003).contains(&(loss * exposed)));
            }
        }
    }

    #[test]
    fn a_swell_keeps_individual_cycles_on_pitch() {
        // Rapid swells repeatedly move the two edges past one another near
        // contact. A mean period alone can hide alternating long and short cycles.
        const FLOW: f32 = 60e-6;
        for hz in [220.0, 440.0, 650.0] {
            let mut folds = Folds::default();
            let mut previous = 0.0;
            let mut crossings = Vec::new();
            for i in 0..RATE as usize {
                let t = i as f32 / RATE;
                let pressure = 1150.0 + 515.0 * (std::f32::consts::TAU * 3.7 * t).sin();
                let flow = folds.step(hz, pressure * (t / 0.04).min(1.0), 3e6, 0.68, 0.0);
                if t > 0.25 && previous < FLOW && flow >= FLOW {
                    crossings.push(i as f32 + (FLOW - previous) / (flow - previous));
                }
                previous = flow;
            }
            assert!((crossings.len() as f32 - hz * 0.75).abs() <= 1.0);
            let mut errors: Vec<_> = crossings
                .windows(2)
                .map(|pair| 1200.0 * ((pair[1] - pair[0]) * hz / RATE).log2().abs())
                .collect();
            errors.sort_by(f32::total_cmp);
            let p95 = errors[errors.len() * 95 / 100];
            assert!(p95 < 30.0, "{hz} Hz, 95th percentile {p95} cents");
        }
    }

    #[test]
    fn fold_cycles_track_notes_across_registers() {
        let mut folds = Folds::default();
        for hz in [110.0, 220.0, 440.0, 650.0, 85.0] {
            let flow = (0..7_200)
                .map(|_| folds.step(hz, 800.0, 3_000_000.0, 0.6, 0.0))
                .skip(3_600)
                .collect::<Vec<_>>();
            let measured = fundamental(&flow);
            assert!(
                (measured - hz).abs() < 0.015 * hz,
                "expected {hz} Hz, measured {measured} Hz"
            );
            let (minimum, maximum) = min_max(&flow);
            assert!(maximum > 0.00018);
            assert!(
                minimum < 0.23 * maximum,
                "{hz} Hz, flow {minimum} to {maximum} m³/s"
            );
            if hz <= 220.0 {
                assert!(minimum < 0.000003);
            }
        }
    }

    #[test]
    fn moving_spread_widens_flow_pulses_and_retains_pitch() {
        for hz in [110.0, 220.0, 440.0, 650.0] {
            let mut folds = Folds::default();
            let mut previous_spread = 0.0;
            let measurements = [0.0, 0.5, 1.0, 0.0].map(|spread| {
                const RAMP_SAMPLES: usize = 4800;
                let flow = (0..14_400)
                    .map(|sample| {
                        let progress = (sample as f32 / RAMP_SAMPLES as f32).min(1.0);
                        let tissue = Tissue {
                            spread: previous_spread + (spread - previous_spread) * progress,
                            ..Tissue::default()
                        };
                        let flow = folds.step_with_tissue(hz, 978.0, 3_000_000.0, 0.9, 0.0, tissue);
                        assert!(flow.is_finite(), "{hz} Hz, spread {}", tissue.spread);
                        flow
                    })
                    .collect::<Vec<_>>();
                if previous_spread != spread {
                    let moving = fundamental(&flow[..RAMP_SAMPLES]);
                    assert!(
                        (moving - hz).abs() < 0.025 * hz,
                        "{hz} Hz, spread ramp {previous_spread} to {spread}: measured {moving} Hz"
                    );
                }
                previous_spread = spread;
                let flow = &flow[9600..];
                let (low, high) = min_max(flow);
                assert!(high - low > 0.000_05, "{hz} Hz, spread {spread}");
                let observed = fundamental(flow);
                assert!(
                    (observed - hz).abs() < 0.01 * hz,
                    "{hz} Hz, spread {spread}: measured {observed} Hz"
                );
                let mean = flow.iter().sum::<f32>() / flow.len() as f32;
                let midpoint = (low + high) * 0.5;
                let pulse_width = flow.iter().filter(|&&sample| sample > midpoint).count() as f32
                    / flow.len() as f32;
                (mean, pulse_width)
            });

            let [(neutral_flow, neutral_width), _, (spread_flow, spread_width), (return_flow, _)] =
                measurements;
            assert!(
                spread_flow > 1.10 * neutral_flow,
                "{hz} Hz: {measurements:?}"
            );
            assert!(
                spread_width > neutral_width + 0.03,
                "{hz} Hz: {measurements:?}"
            );
            assert!(
                (return_flow - neutral_flow).abs() < 0.05 * neutral_flow,
                "{hz} Hz: {measurements:?}"
            );
        }
    }

    #[test]
    fn thickness_changes_closure_and_mean_flow_at_fixed_pitch() {
        let measure = |weight| {
            let mut folds = Folds::default();
            let tissue = Tissue {
                weight,
                ..Tissue::default()
            };
            let flow = (0..14_400)
                .map(|_| folds.step_with_tissue(220.0, 1_250.0, 3_000_000.0, 0.9, 0.0, tissue))
                .skip(9_600)
                .collect::<Vec<_>>();
            let (low, high) = min_max(&flow);
            let close = low + (high - low) * 0.05;
            let near_closed =
                flow.iter().filter(|&&value| value < close).count() as f32 / flow.len() as f32;
            let mean = flow.iter().sum::<f32>() / flow.len() as f32;
            (fundamental(&flow), near_closed, mean)
        };
        let (thin_pitch, thin_closed, thin_flow) = measure(-0.7);
        let (thick_pitch, thick_closed, thick_flow) = measure(0.7);
        for hz in [thin_pitch, thick_pitch] {
            assert!((hz - 220.0).abs() < 0.5, "measured {hz} Hz");
        }
        assert!(thick_closed > thin_closed + 0.06);
        assert!(thick_flow < 0.93 * thin_flow);
    }

    #[test]
    fn adduction_controls_self_oscillation_under_a_heavy_load() {
        let mut folds = Folds::default();
        let flow_range = |folds: &mut Folds, adduction: f32| {
            let flow = (0..12_000)
                .map(|_| folds.step(165.0, 500.0, 6_000_000.0, adduction, 0.0))
                .skip(6_000)
                .collect::<Vec<_>>();
            let (minimum, maximum) = min_max(&flow);
            maximum - minimum
        };
        assert!(flow_range(&mut folds, 0.0) < 0.000_001);
        assert!(flow_range(&mut folds, 0.75) > 0.000_06);
        assert!(flow_range(&mut folds, 0.0) < 0.000_001);
    }

    #[test]
    fn lung_pressure_opens_firmly_closed_folds_from_rest() {
        let mut folds = Folds::default();
        for _ in 0..12_000 {
            assert_eq!(folds.step(165.0, 0.0, 3_000_000.0, 1.0, 1.0), 0.0);
        }
        let mut peak: f32 = 0.0;
        for _ in 0..4_800 {
            peak = peak.max(folds.step(165.0, 800.0, 3_000_000.0, 1.0, 1.0));
        }
        assert!(peak > 0.000_15);
    }

    #[test]
    fn glottal_flow_satisfies_the_signed_acoustic_load() {
        let half_width = 0.000_14;
        let impedance = 3_500_000.0;
        let length = Tissue::default().length;
        for pressure in [-1_400.0, 1_400.0] {
            let flow = flow_with_geometry(half_width, pressure, impedance, length, VISCOUS_LENGTH);
            let width = 2.0 * half_width;
            let velocity = flow / (length * width);
            let bernoulli = 0.5 * AIR_DENSITY * velocity * velocity.abs();
            let viscous = 12.0 * AIR_VISCOSITY * VISCOUS_LENGTH * velocity / width.powi(2);
            assert!((pressure - impedance * flow - bernoulli - viscous).abs() < 0.001);
            assert_eq!(
                flow_with_geometry(0.0, pressure, impedance, length, VISCOUS_LENGTH),
                0.0
            );
        }
    }
}

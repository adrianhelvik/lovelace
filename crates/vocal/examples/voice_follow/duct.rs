//! Local response of the continuous voice's 22-section oral waveguide.
//! Widths are square roots of cross-sectional areas in cm².

use rustfft::num_complex::Complex32 as C;

// This is the frequency-domain response of the scattering junctions and
// compliant side branches in the physical engine, used only for analysis.
// The audio path runs the stateful waveguide in the engine itself.

pub const MOVEMENTS: usize = 6;
const SITES: usize = 12;
const SECTIONS: usize = 22;
const LOSS: f32 = 0.9905;
const LOG_POWER_DB: f32 = 20.0 / std::f32::consts::LN_10;

#[derive(Clone, Copy)]
struct Wave<const N: usize> {
    value: C,
    slope: [C; N],
}

impl<const N: usize> Default for Wave<N> {
    fn default() -> Self {
        Self::constant(C::default())
    }
}

impl<const N: usize> Wave<N> {
    fn constant(value: C) -> Self {
        Self {
            value,
            slope: [C::default(); N],
        }
    }

    fn scale(self, factor: C) -> Self {
        Self {
            value: self.value * factor,
            slope: self.slope.map(|d| d * factor),
        }
    }

    fn add(self, other: Self) -> Self {
        Self {
            value: self.value + other.value,
            slope: std::array::from_fn(|i| self.slope[i] + other.slope[i]),
        }
    }

    fn multiply(self, other: Self) -> Self {
        Self {
            value: self.value * other.value,
            slope: std::array::from_fn(|i| {
                self.slope[i] * other.value + self.value * other.slope[i]
            }),
        }
    }

    fn reciprocal(self) -> Self {
        let inverse = C::new(1.0, 0.0) / self.value;
        Self {
            value: inverse,
            slope: self.slope.map(|d| -d * inverse * inverse),
        }
    }
}

fn real(value: f32) -> C {
    C::new(value, 0.0)
}

/// Movements are B-spline-like changes in log width with two anchors at
/// the laryngeal end and several overlapping tongue, jaw and lip regions.
pub fn blend(position: f32) -> [f32; MOVEMENTS] {
    let weights = std::array::from_fn(|i| {
        let distance = (position * (MOVEMENTS - 1) as f32 - i as f32).abs();
        if distance < 1.0 {
            (4.0 - 6.0 * distance.powi(2) + 3.0 * distance.powi(3)) / 6.0
        } else {
            (2.0 - distance).max(0.0).powi(3) / 6.0
        }
    });
    let sum = weights.iter().sum::<f32>();
    weights.map(|weight| weight / sum)
}

pub fn apply(areas: [f32; SITES], movement: [f32; MOVEMENTS]) -> [f32; SITES] {
    std::array::from_fn(|i| {
        let log_width = blend(i as f32 / (SITES - 1) as f32)
            .iter()
            .zip(movement)
            .map(|(w, d)| w * d)
            .sum::<f32>();
        (areas[i] * (2.0 * log_width).exp()).clamp(2.0, 2300.0)
    })
}

pub struct Duct {
    widths: [Wave<MOVEMENTS>; SECTIONS],
    port_cm2: f32,
}

fn nasal_response(z: C, opening: f32) -> (C, C) {
    const AREAS: [f32; 16] = [
        0.0, 0.75, 1.59, 2.36, 2.82, 3.09, 3.30, 3.40, 3.04, 2.43, 2.03, 1.81, 1.58, 1.33, 0.61,
        0.48,
    ];
    let mut areas = AREAS;
    areas[0] = opening;
    areas[1] += 0.68 * opening;
    areas[2] += 0.32 * opening;
    let widths = areas.map(f32::sqrt);
    let loss = 0.991;
    let one = real(1.0);
    let mut forwards = one;
    let mut backwards = -0.985 / (one + 0.95 * widths[15] * (one - z));
    let radiated = widths[15] * (one - backwards);
    let distance = 35000.0 / 48000.0;
    let sinus =
        one / ((0.57 / (0.128 * distance)) * (one - z) + 0.13 + (distance / 16.3) / (one - z));
    for i in (1..16).rev() {
        let right = forwards / (z * loss);
        let left = backwards * z;
        let pressure = (right + left) / widths[i];
        let mut flow = (right - left) * widths[i];
        if i == 7 {
            flow += pressure * sinus;
        }
        forwards = 0.5 * (pressure * widths[i - 1] + flow / widths[i - 1]);
        backwards = 0.5 * loss * (pressure * widths[i - 1] - flow / widths[i - 1]);
    }
    let entrance = (forwards / z + z * backwards) / widths[0];
    (
        widths[0] * (forwards / z - z * backwards) / entrance,
        radiated / entrance,
    )
}

impl Duct {
    pub fn new(areas: &[f32; SITES]) -> Self {
        let points = std::array::from_fn::<_, SITES, _>(|i| {
            let width = 0.1 * areas[i].sqrt();
            Wave {
                value: real(width),
                slope: blend(i as f32 / (SITES - 1) as f32).map(|w| real(w * width)),
            }
        });
        Self {
            port_cm2: 0.0,
            widths: std::array::from_fn(|i| {
                let position = i as f32 * (SITES - 1) as f32 / (SECTIONS - 1) as f32;
                let low = position.floor() as usize;
                let mix = position.fract();
                points[low]
                    .scale(real(1.0 - mix))
                    .add(points[(low + 1).min(SITES - 1)].scale(real(mix)))
            }),
        }
    }

    pub fn with_port(mut self, area_cm2: f32) -> Self {
        self.port_cm2 = area_cm2;
        self
    }

    pub fn response(&self, frequency: f32) -> (f32, [f32; MOVEMENTS]) {
        response(&self.widths, self.port_cm2, frequency)
    }

    pub fn value(&self, frequency: f32) -> f32 {
        let widths = self.widths.map(|width| Wave::<0>::constant(width.value));
        response(&widths, self.port_cm2, frequency).0
    }
}

fn response<const N: usize>(
    widths: &[Wave<N>; SECTIONS],
    port_cm2: f32,
    frequency: f32,
) -> (f32, [f32; N]) {
    let z = C::from_polar(1.0, -std::f32::consts::TAU * frequency / 48_000.0);
    let one = real(1.0);
    let delay = (one - z) * 0.95;
    let wall = real(4.18e6 * 2.0 * std::f32::consts::PI.sqrt() * 0.01 * (350.0 / 48_000.0))
        / (18.0 * 48_000.0 * (one - z) + 14_000.0 + (900_000.0 / 48_000.0) / (one - z));
    let lip = widths[SECTIONS - 1];
    let mut forward = Wave::constant(one);
    let mut backward = Wave::constant(one)
        .add(lip.scale(delay))
        .reciprocal()
        .scale(real(-0.985));
    let mut output = lip.multiply(Wave::constant(one).add(backward.scale(real(-1.0))));
    for i in (1..SECTIONS).rev() {
        let right = forward.scale(one / z / LOSS);
        let left = backward.scale(z);
        let width = widths[i];
        let pressure = right.add(left).multiply(width.reciprocal());
        let mut flow = right.add(left.scale(real(-1.0))).multiply(width);
        if i == 6 || i == 17 {
            let range = if i == 6 { 0..12 } else { 12..SECTIONS };
            let branch = widths[range]
                .iter()
                .copied()
                .fold(Wave::default(), Wave::add)
                .multiply(pressure)
                .scale(wall);
            flow = flow.add(branch);
            output = output.add(branch);
        }
        if i == 12 && port_cm2 > 0.0 {
            let (admittance, radiation) = nasal_response(z, port_cm2);
            flow = flow.add(pressure.scale(admittance));
            output = output.add(pressure.scale(radiation));
        }
        let upstream = widths[i - 1];
        let p = pressure.multiply(upstream);
        let q = flow.multiply(upstream.reciprocal());
        forward = p.add(q).scale(real(0.5));
        backward = p.add(q.scale(real(-1.0))).scale(real(0.5 * LOSS));
    }
    let inlet = forward
        .scale(one / z)
        .add(backward.scale(-z))
        .multiply(widths[0]);
    let transfer = output.multiply(inlet.reciprocal());
    (
        LOG_POWER_DB * transfer.value.norm().ln(),
        transfer
            .slope
            .map(|d| LOG_POWER_DB * (d / transfer.value).re),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn analytic_gradient_matches_centered_differences() {
        let areas = [
            90., 130., 200., 190., 232., 210., 170., 180., 190., 232., 476., 572.,
        ];

        for port in [0.0, 0.095, 0.39] {
            let duct = Duct::new(&areas).with_port(port);
            for hz in [160., 375., 700., 1020., 1590., 2110., 3100.] {
                let (level, analytic) = duct.response(hz);
                assert!((level - duct.value(hz)).abs() < 0.0001);
                for i in 0..MOVEMENTS {
                    let mut motion = [0.; MOVEMENTS];
                    motion[i] = 0.002;
                    let high = Duct::new(&apply(areas, motion)).with_port(port).value(hz);
                    motion[i] = -0.002;
                    let low = Duct::new(&apply(areas, motion)).with_port(port).value(hz);
                    let numerical = (high - low) / 0.004;
                    assert!(
                        (analytic[i] - numerical).abs() < 0.036,
                        "port {port}: {hz} {i}: {} / {numerical}",
                        analytic[i]
                    );
                }
            }
        }
    }

    fn magnitude(audio: &[f32], hz: f32) -> f32 {
        let count = audio.len() as f32;
        let measure: C = audio
            .iter()
            .enumerate()
            .map(|(i, &sample)| {
                let age = i as f32 / count;
                let weight = (std::f32::consts::PI * age).sin().powi(2);
                C::from_polar(
                    sample * weight,
                    std::f32::consts::TAU * i as f32 * hz / 24000.0,
                )
            })
            .sum();
        measure.norm()
    }

    fn observe(port: f32, symbol: char) -> (f32, [f32; 12], [f32; 10]) {
        let mut voice = crate::PhysicalVoice::new(&crate::voice_config()).unwrap();
        let mut target = voice.vowel(symbol).unwrap();
        target.pitch_hz = 216.0;
        target.velum_area_mm2 = port * 100.0;
        voice.set_target(target, 240).unwrap();
        voice.render(&mut [0.0; 6000]);
        let mut audio = [0.0; 7200];
        let mut flow = [0.0; 7200];
        for (sample, source) in audio.iter_mut().zip(&mut flow) {
            voice.render(std::slice::from_mut(sample));
            *source = voice.probe().glottal_flow_m3_s;
        }
        let pitch = (0..41)
            .map(|step| 212.0 + step as f32 * 0.2)
            .max_by(|a, b| magnitude(&flow, *a).total_cmp(&magnitude(&flow, *b)))
            .unwrap();
        let spectrum = std::array::from_fn(|i| {
            let hz = pitch * (i + 1) as f32;
            20.0 * (magnitude(&audio, hz) / magnitude(&flow, hz)).log10()
        });
        (pitch, target.oral_areas_mm2, spectrum)
    }

    #[test]
    fn nasal_transfer_contrast_agrees_with_the_running_instrument() {
        let mut errors = Vec::new();
        for symbol in ['ɑ', 'i', 'u'] {
            let (closed_hz, shape, closed) = observe(0.0, symbol);
            let baseline = Duct::new(&shape);
            let aperture = 0.27;
            let (open_hz, _, open) = observe(aperture, symbol);
            let nasal = Duct::new(&shape).with_port(aperture);
            // Compare the transfer changes in the normalized engine and analytic
            // radiators. They have different overall level units.
            for i in 0..10 {
                let n = (i + 1) as f32;
                let actual = open[i] - closed[i];
                let expected = nasal.value(open_hz * n) - baseline.value(closed_hz * n);
                errors.push((actual - expected).abs());
            }
        }
        errors.sort_by(f32::total_cmp);
        let median = errors[errors.len() / 2];
        println!(
            "Measured nasal contrast errors, median {median:.3} dB, p90 {:.3} dB",
            errors[27]
        );
        assert!(median < 1.10, "{errors:?}");
    }
}

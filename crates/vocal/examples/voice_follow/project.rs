//! Damped least-squares projection onto oral width changes.

use super::duct::{self, Duct, MOVEMENTS};

const PARAMETERS: usize = MOVEMENTS + 2;

fn solve(
    mut lhs: [[f32; PARAMETERS]; PARAMETERS],
    mut rhs: [f32; PARAMETERS],
) -> [f32; PARAMETERS] {
    for pivot in 0..PARAMETERS {
        let diagonal = lhs[pivot][pivot];
        for row in pivot + 1..PARAMETERS {
            let scale = lhs[row][pivot] / diagonal;
            for col in pivot + 1..PARAMETERS {
                lhs[row][col] -= lhs[pivot][col] * scale;
            }
            rhs[row] -= rhs[pivot] * scale;
        }
    }
    for row in (0..PARAMETERS).rev() {
        for col in row + 1..PARAMETERS {
            rhs[row] -= lhs[row][col] * rhs[col];
        }
        rhs[row] /= lhs[row][row];
    }
    rhs
}

fn movement_with_port(
    input: &[f32],
    template: &[f32],
    shape: [f32; 12],
    hz: f32,
    damping: f32,
    ceiling: f32,
    port: f32,
) -> [f32; MOVEMENTS] {
    let instrument = Duct::new(&shape).with_port(port);
    let peak = input.iter().copied().fold(-100.0, f32::max);
    let level = input[0] - template[0];
    let mut matrix = [[0.0; PARAMETERS]; PARAMETERS];
    let mut rhs = [0.0; PARAMETERS];
    for (i, (&observed, &expected)) in input.iter().zip(template).enumerate() {
        let frequency = (i + 1) as f32 * hz;
        if frequency > 3150.0 {
            break;
        }
        let (_, slopes) = instrument.response(frequency);
        let change = (observed - expected - level).clamp(-22.0, 22.0);
        let salient = ((observed - peak + 41.0) / 34.0).clamp(0.13, 1.0);
        let weight = salient / (1.0 + (change / 14.0).powi(2)).sqrt();
        let mut row = [0.0; PARAMETERS];
        row[..MOVEMENTS].copy_from_slice(&slopes.map(|s| s.clamp(-80.0, 80.0)));
        row[MOVEMENTS] = 1.0;
        row[MOVEMENTS + 1] = (frequency / 950.0).log2();
        for (j, &x) in row.iter().enumerate() {
            for (k, &y) in row.iter().enumerate() {
                matrix[j][k] += weight * x * y;
            }
            rhs[j] += weight * x * change;
        }
    }
    for (i, row) in matrix.iter_mut().enumerate() {
        let ridge = match i {
            0 | 1 => damping * 1.45,
            MOVEMENTS => 0.4,
            j if j == MOVEMENTS + 1 => 3.2,
            _ => damping,
        };
        row[i] += ridge;
    }
    for i in 1..MOVEMENTS {
        let coupling = 0.55 * damping;
        matrix[i][i] += coupling;
        matrix[i - 1][i - 1] += coupling;
        matrix[i][i - 1] -= coupling;
        matrix[i - 1][i] -= coupling;
    }
    let delta = solve(matrix, rhs);
    std::array::from_fn(|i| delta[i].clamp(-ceiling, ceiling))
}

/// Estimate a tract change using several local steps, evaluating each accepted
/// candidate through the nonlinear waveguide and holding source shape fixed.
pub fn refine(
    input: &[f32],
    template: &[f32],
    base: [f32; 12],
    hz: f32,
    damping: f32,
    ceiling: f32,
    port: f32,
) -> [f32; 12] {
    const MAX_HARMONICS: usize = 48;
    let count = input.len().min((3150.0 / hz).floor() as usize);
    let original = Duct::new(&base).with_port(port);
    let baseline: [f32; MAX_HARMONICS] = std::array::from_fn(|i| {
        if i < count {
            original.value(hz * (i + 1) as f32)
        } else {
            0.0
        }
    });
    let peak = input.iter().copied().fold(-100.0, f32::max);
    let weight: [f32; MAX_HARMONICS] = std::array::from_fn(|i| {
        if i < count {
            ((input[i] - peak + 42.0) / 32.0).clamp(0.15, 1.0)
        } else {
            0.0
        }
    });
    let balance: [f32; MAX_HARMONICS] =
        std::array::from_fn(|i| ((i + 1) as f32 * hz / 950.0).log2());
    let score = |candidate: [f32; MOVEMENTS]| {
        let area = duct::apply(base, candidate);
        let tube = Duct::new(&area).with_port(port);
        let predicted: [f32; MAX_HARMONICS] = std::array::from_fn(|i| {
            template[i]
                + if i < count {
                    tube.value(hz * (i + 1) as f32) - baseline[i]
                } else {
                    0.0
                }
        });
        let total = weight[..count].iter().sum::<f32>();
        let bias = (0..count)
            .map(|i| weight[i] * (input[i] - predicted[i]))
            .sum::<f32>()
            / total;
        let center = (0..count).map(|i| weight[i] * balance[i]).sum::<f32>() / total;
        let covariance = (0..count)
            .map(|i| weight[i] * (input[i] - predicted[i] - bias) * (balance[i] - center))
            .sum::<f32>();
        let variance = (0..count)
            .map(|i| weight[i] * (balance[i] - center).powi(2))
            .sum::<f32>();
        let tilt = (covariance / (variance + 0.36 * total)).clamp(-7.5, 7.5);
        let error = (0..count)
            .map(|i| {
                let d = input[i] - predicted[i] - bias - (balance[i] - center) * tilt;
                weight[i] * (2.0 * 6.0 * d.hypot(6.0) - 72.0)
            })
            .sum::<f32>()
            + total * 0.36 * tilt.powi(2)
            + damping * candidate.iter().map(|d| d.powi(2)).sum::<f32>();
        (error, predicted, area)
    };
    let mut current = [0.0; MOVEMENTS];
    let (mut error, mut predicted, mut area) = score(current);
    for iteration in 0..4 {
        let step = movement_with_port(
            input,
            &predicted,
            area,
            hz,
            damping * (1.0 + iteration as f32 * 0.3),
            0.36,
            port,
        );
        let mut accepted = false;
        for scale in [1.0, 0.5] {
            let next =
                std::array::from_fn(|i| (current[i] + step[i] * scale).clamp(-ceiling, ceiling));
            let candidate = score(next);
            if candidate.0 < error {
                (error, predicted, area) = candidate;
                current = next;
                accepted = true;
                break;
            }
        }
        if !accepted {
            break;
        }
    }
    area
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn responds_in_the_right_direction() {
        let shape = [
            90., 130., 200., 190., 232., 210., 170., 180., 190., 232., 476., 572.,
        ];
        let target = duct::apply(shape, [0.0, 0.0, -0.13, -0.08, 0.04, 0.13]);
        let measure = |widths: [f32; 12]| {
            let duct = Duct::new(&widths);
            (1..16)
                .map(|i| duct.value(i as f32 * 190.0))
                .collect::<Vec<_>>()
        };
        let source = measure(shape);
        let goal = measure(target);
        let mut input = [0.0; 48];
        let mut template = [0.0; 48];
        input[..goal.len()].copy_from_slice(&goal);
        template[..source.len()].copy_from_slice(&source);
        let result = measure(refine(&input, &template, shape, 190.0, 35.0, 0.22, 0.0));
        let error = |values: &[f32]| {
            values
                .iter()
                .zip(&goal)
                .map(|(a, b)| (a - b).powi(2))
                .sum::<f32>()
        };
        assert!(error(&result) < 0.35 * error(&source));
    }
}

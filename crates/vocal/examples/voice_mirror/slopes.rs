//! Conditional fixed-tract magnitude slopes with glottal flow prescribed.
//! Each row sends 22 oral areas and the velum area in mm², then a list of
//! frequencies in Hz. Each frequency returns the 22 derivatives in dB per
//! natural logarithm of effective oral width (after the 0.05 mm² leakage
//! floor), then the derivative in dB per square root of velum area in cm².
//! With `--with-gain` the transfer magnitude in dB follows each group.
//! Rows and output values are little-endian float32 in input frequency order.

use std::{
    f64::consts::LN_10,
    fmt::Display,
    io::{self, Read, Write},
};

use lovelace_vocal::synthesis::{
    PhysicalProfile, PhysicalTractResponse, Voice, PHYSICAL_WAVEGUIDE_SECTIONS as ORAL,
};

use super::read_bytes;

pub(super) const MAX_FREQUENCIES: usize = 64;
const GEOMETRY: usize = ORAL + 1;
const DECIBELS_PER_NEPER: f64 = 20.0 / LN_10;
const POWER_FLOOR: f64 = 1.0e-18;

fn invalid_row(row: usize, error: impl Display) -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        format!("tract row {row}: {error}"),
    )
}

pub(super) fn run(
    mut input: impl Read,
    mut output: impl Write,
    count: usize,
    profile: Option<PhysicalProfile>,
    with_gain: bool,
) -> io::Result<()> {
    let scale = Voice {
        profile,
        ..Voice::default()
    }
    .tract_scale();
    let mut row = [0; 4 * (GEOMETRY + MAX_FREQUENCIES)];
    let bytes_per_bin = 4 * (GEOMETRY + usize::from(with_gain));
    let mut reply = [0; 4 * (GEOMETRY + 1) * MAX_FREQUENCIES];
    let row = &mut row[..4 * (GEOMETRY + count)];
    let reply = &mut reply[..bytes_per_bin * count];
    for index in 1.. {
        match read_bytes(&mut input, row)? {
            0 => break,
            n if n == row.len() => {}
            _ => return Err(invalid_row(index, "incomplete f32le row")),
        }
        let fields = row.as_chunks::<4>().0;
        let oral = std::array::from_fn(|i| f32::from_le_bytes(fields[i]));
        let velum = f32::from_le_bytes(fields[ORAL]);

        for (bin, target) in fields[GEOMETRY..]
            .iter()
            .zip(reply.chunks_exact_mut(bytes_per_bin))
        {
            let hz = f32::from_le_bytes(*bin);
            let result = PhysicalTractResponse::new(hz, scale)
                .and_then(|probe| probe.evaluate(&oral, velum))
                .map_err(|error| invalid_row(index, error))?;
            // A fixed denominator floor keeps the relative slope bounded
            // near cancellation. DC has zero transfer and zero slope.
            let gain = result.value;
            let power = gain.norm_sqr().max(POWER_FLOOR);
            let inverse = gain.conj() * (DECIBELS_PER_NEPER / power);
            if with_gain {
                let level = (10.0 * power.log10()) as f32;
                target[4 * GEOMETRY..].copy_from_slice(&level.to_le_bytes());
            }
            let derivatives = result.d_log_width.into_iter().chain([result.d_velum_width]);
            for (bytes, derivative) in target.as_chunks_mut::<4>().0.iter_mut().zip(derivatives) {
                let slope = (derivative * inverse).re as f32;
                if !slope.is_finite() {
                    return Err(invalid_row(index, "nonfinite tract slope"));
                }
                *bytes = slope.to_le_bytes();
            }
        }
        output.write_all(reply)?;
        output.flush()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(oral: &[f32; ORAL], velum: f32, hz: &[f32]) -> Vec<u8> {
        oral.iter()
            .copied()
            .chain([velum])
            .chain(hz.iter().copied())
            .flat_map(f32::to_le_bytes)
            .collect()
    }

    fn values(wire: &[u8]) -> Vec<[f32; GEOMETRY]> {
        wire.chunks_exact(4 * GEOMETRY)
            .map(|line| std::array::from_fn(|i| f32::from_le_bytes(line.as_chunks::<4>().0[i])))
            .collect()
    }

    #[test]
    fn varying_row_frequencies_and_profile_match_central_differences() {
        let hz = [
            [0.0, 281.13, 5100.2, 1701.64],
            [801.31, 2900.12, 281.13, 24000.0],
        ];
        let geometries = [
            (std::array::from_fn(|i| 41.0 + (i % 5) as f32 * 18.0), 49.0),
            (std::array::from_fn(|i| 17.0 + (i % 8) as f32 * 27.0), 8.0),
        ];
        let profile = Some(PhysicalProfile::Michael);
        let scale = Voice {
            profile,
            ..Voice::default()
        }
        .tract_scale();
        let source: Vec<_> = hz
            .iter()
            .zip(geometries)
            .flat_map(|(frequencies, (a, v))| row(&a, v, frequencies))
            .collect();
        let mut out = Vec::new();
        run(source.as_slice(), &mut out, hz[0].len(), profile, false).unwrap();
        assert_eq!(out.len(), hz.len() * hz[0].len() * GEOMETRY * 4);
        for ((frequencies, (a, v)), actual) in hz.iter().zip(geometries).zip(values(&out).chunks(4))
        {
            for (&f, slopes) in frequencies.iter().zip(actual) {
                if f == 0.0 {
                    assert_eq!(*slopes, [0.0; GEOMETRY]);
                    continue;
                }
                let probe = PhysicalTractResponse::new(f, scale).unwrap();
                for (axis, &slope) in slopes.iter().enumerate() {
                    let db = |epsilon: f64| {
                        let mut oral = a;
                        let mut velum = v;
                        if axis < ORAL {
                            oral[axis] = (f64::from(a[axis]) * (2.0 * epsilon).exp()) as f32;
                        } else {
                            let width = f64::from(v).sqrt() * 0.1;
                            velum = (10.0 * (width + epsilon)).powi(2) as f32;
                        }
                        20.0 * probe.evaluate(&oral, velum).unwrap().value.norm().log10()
                    };
                    let step = 0.0003;
                    let central = (db(step) - db(-step)) / (2.0 * step);
                    let tolerance = 0.015 + 0.001 * central.abs();
                    assert!(
                        (f64::from(slope) - central).abs() < tolerance,
                        "{f} Hz, axis {axis}: slope {slope}, central difference {central}"
                    );
                }
            }
        }
    }

    #[test]
    fn optional_gain_follows_each_set_of_slopes_without_changing_it() {
        let hz = [0.0, 137.5, 2450.0, 2113.0];
        let oral = [114.0; ORAL];
        let input = [row(&oral, 0., &hz), row(&oral, 50., &hz)].concat();
        let mut plain = Vec::new();
        let mut extended = Vec::new();
        let profile = Some(PhysicalProfile::Heart);
        let scale = Voice {
            profile,
            ..Voice::default()
        }
        .tract_scale();
        run(input.as_slice(), &mut plain, hz.len(), profile, false).unwrap();
        run(input.as_slice(), &mut extended, hz.len(), profile, true).unwrap();

        let stride = 4 * GEOMETRY;
        assert_eq!(extended.len(), 2 * hz.len() * (stride + 4));
        for (i, bin) in extended.chunks_exact(stride + 4).enumerate() {
            assert_eq!(bin[..stride], plain[i * stride..(i + 1) * stride]);
            let measured = f32::from_le_bytes(bin[stride..].try_into().unwrap());
            let f = hz[i % hz.len()];
            let port = if i < hz.len() { 0. } else { 50. };
            let probe = PhysicalTractResponse::new(f, scale).unwrap();
            let amplitude = probe.evaluate(&oral, port).unwrap().value.norm();
            let expected = 20.0 * amplitude.max(1.0e-9).log10();
            assert!((f64::from(measured) - expected).abs() < 1.0e-5);
        }
    }

    #[test]
    fn malformed_rows_leave_only_complete_output() {
        let areas = [110.0; ORAL];
        let good = row(&areas, 0.0, &[440.0, 1200.0]);
        let mut bad_oral = areas;
        bad_oral[7] = f32::NAN;
        for bad in [
            good[..good.len() - 1].to_vec(),
            good[..good.len() - 4].to_vec(),
            row(&bad_oral, 0.0, &[0.0, 0.0]),
            row(&areas, 401.0, &[440.0, 441.0]),
            row(&areas, f32::INFINITY, &[440.0, 441.0]),
            row(&areas, 0.0, &[440.0, 24_001.0]),
            row(&areas, 0.0, &[440.0, f32::NEG_INFINITY]),
            row(&areas, 0.0, &[440.0, -1.0]),
        ] {
            let mut out = Vec::new();
            let source = [good.clone(), bad].concat();
            let error = run(source.as_slice(), &mut out, 2, None, false).unwrap_err();
            assert!(error.to_string().starts_with("tract row 2:"));
            assert_eq!(out.len(), 2 * GEOMETRY * 4);
        }
    }

    #[test]
    fn closed_ports_follow_the_effective_width_floor() {
        let mut closed = [110.0; ORAL];
        closed[10] = 0.0;
        let mut floored = closed;
        floored[10] = 0.05;
        let hz = [3200.0, 1.0e-9, 24000.0];
        let input = [row(&closed, 0.0, &hz), row(&floored, 0.0, &hz)].concat();
        let mut output = Vec::new();
        run(input.as_slice(), &mut output, hz.len(), None, false).unwrap();
        let values = values(&output);
        assert_eq!(values[..3], values[3..]);
        assert!(values
            .iter()
            .all(|x| x[ORAL] == 0.0 && x.iter().all(|v| v.is_finite())));
    }
}

//! Small fixed-width regression on physical quantities. Parameter memory is
//! prepared once. The processing path has no allocation.

use std::{fs::File, io::Read, path::Path};

use crate::observer::FEATURES;

pub const TARGETS: usize = 42;
const HIDDEN: usize = 96;
const BOTTLENECK: usize = 64;
const MAGIC: &[u8; 8] = b"PHYS49A\0";
const MODEL_BYTES: usize = MAGIC.len()
    + 4 * (2 * (FEATURES + TARGETS)
        + HIDDEN * (FEATURES + 1)
        + BOTTLENECK * (HIDDEN + 1)
        + TARGETS * (BOTTLENECK + 1));

pub struct Model {
    first: Box<[[f32; FEATURES]]>,
    second: Box<[[f32; HIDDEN]]>,
    output: Box<[[f32; BOTTLENECK]]>,
    offset_first: [f32; HIDDEN],
    offset_second: [f32; BOTTLENECK],
    offset_output: [f32; TARGETS],
    center: [f32; FEATURES],
    scale: [f32; FEATURES],
    target_center: [f32; TARGETS],
    target_scale: [f32; TARGETS],
}

fn array<const N: usize>(values: &mut impl Iterator<Item = f32>) -> Result<[f32; N], String> {
    let mut data = [0.0; N];
    for element in &mut data {
        *element = values.next().ok_or("incomplete model parameters")?;
    }
    Ok(data)
}

impl Model {
    pub fn new(path: &Path) -> Result<Self, String> {
        let file = File::open(path).map_err(|error| format!("{}: {error}", path.display()))?;
        Self::read(file).map_err(|error| format!("{}: {error}", path.display()))
    }

    pub(super) fn read(reader: impl Read) -> Result<Self, String> {
        let mut data = Vec::with_capacity(MODEL_BYTES + 1);
        reader
            .take((MODEL_BYTES + 1) as u64)
            .read_to_end(&mut data)
            .map_err(|error| error.to_string())?;
        if data.len() != MODEL_BYTES || !data.starts_with(MAGIC) {
            return Err("expected a PHYS49A control model of the documented size".into());
        }
        let values = data[MAGIC.len()..].as_chunks::<4>().0;
        let mut values = values.iter().copied().map(f32::from_le_bytes);
        // Bound even the product of the largest permitted coefficients
        // across all layers well below the limit of f32.
        if values.clone().any(|value| !(-1e4..=1e4).contains(&value)) {
            return Err("invalid physical control parameter".into());
        }
        let center = array(&mut values)?;
        let scale = array::<FEATURES>(&mut values)?;
        let target_center = array(&mut values)?;
        let target_scale = array::<TARGETS>(&mut values)?;
        if scale.iter().chain(&target_scale).any(|&value| value <= 0.0) {
            return Err("model normalization scales must be positive".into());
        }
        Ok(Self {
            center,
            scale,
            target_center,
            target_scale,
            first: (0..HIDDEN)
                .map(|_| array(&mut values))
                .collect::<Result<_, _>>()?,
            offset_first: array(&mut values)?,
            second: (0..BOTTLENECK)
                .map(|_| array(&mut values))
                .collect::<Result<_, _>>()?,
            offset_second: array(&mut values)?,
            output: (0..TARGETS)
                .map(|_| array(&mut values))
                .collect::<Result<_, _>>()?,
            offset_output: array(&mut values)?,
        })
    }

    pub fn predict(&self, mut input: [f32; FEATURES]) -> [f32; TARGETS] {
        for (i, x) in input.iter_mut().enumerate() {
            *x = ((*x - self.center[i]) * self.scale[i]).clamp(-7.0, 7.0);
        }
        let first =
            std::array::from_fn(|i| (dot(&self.first[i], &input) + self.offset_first[i]).max(0.0));
        let second = std::array::from_fn(|i| {
            (dot(&self.second[i], &first) + self.offset_second[i]).max(0.0)
        });
        std::array::from_fn(|i| {
            (dot(&self.output[i], &second) + self.offset_output[i]) * self.target_scale[i]
                + self.target_center[i]
        })
    }
}

fn dot<const N: usize>(a: &[f32; N], b: &[f32; N]) -> f32 {
    a.iter().zip(b).map(|(l, r)| l * r).sum()
}

#[cfg(test)]
pub(super) fn fixture_bytes() -> Vec<u8> {
    let mut data = vec![0; MODEL_BYTES];
    data[..MAGIC.len()].copy_from_slice(MAGIC);
    let fields = data[MAGIC.len()..].as_chunks_mut::<4>().0;
    let centers = &mut fields[2 * FEATURES..2 * FEATURES + TARGETS];
    for (index, value) in [
        (23, 0.95_f32),
        (24, 0.9),
        (25, 0.95),
        (31, std::f32::consts::LN_2),
        (39, 1.0),
    ] {
        centers[index] = value.to_le_bytes();
    }
    for word in &mut fields[FEATURES..2 * FEATURES] {
        *word = 1.0_f32.to_le_bytes();
    }
    for word in &mut fields[2 * FEATURES + TARGETS..2 * (FEATURES + TARGETS)] {
        *word = 1.0_f32.to_le_bytes();
    }
    data
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn model_rejects_bad_header_size_and_parameters() {
        let mut data = fixture_bytes();
        assert!(Model::read(data.as_slice()).is_ok());
        assert!(Model::read(&data[..data.len() - 1]).is_err());
        data.push(0);
        assert!(Model::read(data.as_slice()).is_err());
        data.pop();
        let start = data.len() - 4;
        data[start..].copy_from_slice(&f32::NAN.to_le_bytes());
        assert!(Model::read(data.as_slice()).is_err());
        data[start..].copy_from_slice(&0.0_f32.to_le_bytes());
        data[0] = b'?';
        assert!(Model::read(data.as_slice()).is_err());
    }
}

//! Fixed-ring inference for the listener's two-frame temporal controller.

use std::{error::Error as StdError, fmt, sync::Arc};

const MAGIC: &[u8; 8] = b"VOCMAP1\0";
const INPUTS: usize = 100;
const OUTPUTS: usize = 39;
const LATENCY: usize = 2;
const MAX_WIDTH: usize = 192;
const MAX_LAYERS: usize = 8;
const MAX_TAP: usize = 32;

pub(super) const MAX_MODEL_BYTES: usize =
    16 + 4 * MAX_LAYERS + 4 * float_count(MAX_WIDTH, MAX_LAYERS);

const fn float_count(width: usize, depth: usize) -> usize {
    (INPUTS + 1) * width + depth * (4 * width + 2) * width + (width + 3) * OUTPUTS
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Error {
    InvalidModel(&'static str),
    NonFiniteInput,
    NonFiniteState,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidModel(reason) => write!(f, "invalid listener temporal model: {reason}"),
            Self::NonFiniteInput => f.write_str("listener observation is nonfinite"),
            Self::NonFiniteState => f.write_str("listener inference state is nonfinite"),
        }
    }
}

impl StdError for Error {}

#[derive(Clone, Copy)]
struct Affine {
    start: usize,
    inputs: usize,
    outputs: usize,
}

impl Affine {
    fn new(start: &mut usize, inputs: usize, outputs: usize) -> Self {
        let affine = Self {
            start: *start,
            inputs,
            outputs,
        };
        *start += (inputs + 1) * outputs;
        affine
    }

    fn apply(self, weights: &[f32], input: &[f32], output: &mut [f32]) {
        let (matrix, tail) = weights[self.start..].split_at(self.inputs * self.outputs);
        let bias = &tail[..self.outputs];
        for ((value, row), &b) in output
            .iter_mut()
            .zip(matrix.chunks_exact(self.inputs))
            .zip(bias)
        {
            *value = dot(row, input) + b;
        }
    }
}

struct Layer {
    /// Ages in the incoming ring, where zero is the newest frame.
    taps: [usize; 3],
    delay: usize,
    join: Affine,
    expand: Affine,
}

pub(super) struct Model {
    width: usize,
    projection: Affine,
    layers: Box<[Layer]>,
    read: Affine,
    normalization: usize,
    weights: Box<[f32]>,
}

impl Model {
    /// Decode VOCMAP1 weights. Bounds and exact size precede any allocation.
    pub(super) fn decode(bytes: &[u8]) -> Result<Self, Error> {
        if !(16..=MAX_MODEL_BYTES).contains(&bytes.len()) || !bytes.starts_with(MAGIC) {
            return Err(Error::InvalidModel("header"));
        }
        let dimensions = bytes[8..16].as_chunks::<2>().0;
        let [inputs, width, depth, outputs] =
            std::array::from_fn(|i| usize::from(u16::from_le_bytes(dimensions[i])));
        if inputs != INPUTS
            || outputs != OUTPUTS
            || !(1..=MAX_WIDTH).contains(&width)
            || !(1..=MAX_LAYERS).contains(&depth)
        {
            return Err(Error::InvalidModel("dimensions"));
        }
        let header = 16 + 4 * depth;
        let count = float_count(width, depth);
        if bytes.len() != header + 4 * count {
            return Err(Error::InvalidModel("length"));
        }

        let mut taps = [(0, 0); MAX_LAYERS];
        let mut latency = 0;
        for (tap, raw) in taps.iter_mut().zip(bytes[16..header].as_chunks::<4>().0) {
            let past = usize::from(u16::from_le_bytes([raw[0], raw[1]]));
            let future = usize::from(u16::from_le_bytes([raw[2], raw[3]]));
            latency += future;
            if past > MAX_TAP || latency > LATENCY {
                return Err(Error::InvalidModel("tap range"));
            }
            *tap = (past, future);
        }
        if latency != LATENCY {
            return Err(Error::InvalidModel("expected two frames of lookahead"));
        }
        let floats = bytes[header..]
            .as_chunks::<4>()
            .0
            .iter()
            .copied()
            .map(f32::from_le_bytes);
        if !floats.clone().all(f32::is_finite)
            || floats.clone().skip(count - OUTPUTS).any(|x| x <= 0.)
        {
            return Err(Error::InvalidModel("weights or output standard deviations"));
        }
        let mut start = 0;
        let projection = Affine::new(&mut start, INPUTS, width);
        let layers = taps[..depth]
            .iter()
            .map(|&(past, future)| Layer {
                taps: if future > 0 {
                    [past + future, future, 0]
                } else {
                    [2 * past, past, 0]
                },
                delay: future,
                join: Affine::new(&mut start, 3 * width, width),
                expand: Affine::new(&mut start, width, width),
            })
            .collect();
        let read = Affine::new(&mut start, width, OUTPUTS);
        debug_assert_eq!(start + 2 * OUTPUTS, count);
        Ok(Self {
            width,
            projection,
            layers,
            read,
            normalization: start,
            weights: floats.collect(),
        })
    }

    /// All working memory is allocated here, off the audio callback.
    pub(super) fn stream(self: &Arc<Self>) -> Stream {
        Stream {
            model: Arc::clone(self),
            stages: self
                .layers
                .iter()
                .map(|layer| Ring::new(layer.taps[0] + 1, self.width))
                .collect(),
            failed: false,
        }
    }
}

struct Ring {
    states: Box<[f32]>,
    normalized: Box<[f32]>,
    capacity: usize,
    cursor: usize,
    filled: usize,
}

impl Ring {
    fn new(capacity: usize, width: usize) -> Self {
        Self {
            states: vec![0.; width * capacity].into_boxed_slice(),
            normalized: vec![0.; width * capacity].into_boxed_slice(),
            capacity,
            cursor: 0,
            filled: 0,
        }
    }

    fn slot(&self, age: usize, width: usize) -> std::ops::Range<usize> {
        let start = (self.cursor + self.capacity - age) % self.capacity * width;
        start..start + width
    }

    fn advance(
        &mut self,
        layer: &Layer,
        model: &Model,
        input: &[f32],
        output: &mut [f32],
    ) -> Result<bool, Error> {
        let width = model.width;
        let slot = self.slot(0, width);
        self.states[slot.clone()].copy_from_slice(input);
        normalize(input, &mut self.normalized[slot])?;
        self.filled = (self.filled + 1).min(self.capacity);

        let ready = self.filled > layer.delay;
        if ready {
            let mut joined = [0.; 3 * MAX_WIDTH];
            for (&age, target) in layer
                .taps
                .iter()
                .zip(joined[..3 * width].chunks_exact_mut(width))
            {
                if age < self.filled {
                    target.copy_from_slice(&self.normalized[self.slot(age, width)]);
                }
            }
            let mut hidden = [0.; MAX_WIDTH];
            layer
                .join
                .apply(&model.weights, &joined[..3 * width], &mut hidden[..width]);
            for value in &mut hidden[..width] {
                let exp = (-value.abs()).exp();
                let sigmoid = if *value < 0. {
                    exp / (1. + exp)
                } else {
                    (1. + exp).recip()
                };
                *value *= sigmoid;
            }
            layer.expand.apply(&model.weights, &hidden[..width], output);
            for (value, &center) in output
                .iter_mut()
                .zip(&self.states[self.slot(layer.delay, width)])
            {
                *value = center + 0.62 * *value;
            }
            if !output.iter().all(|value| value.is_finite()) {
                return Err(Error::NonFiniteState);
            }
        }
        self.cursor = (self.cursor + 1) % self.capacity;
        Ok(ready)
    }
}

pub(super) struct Stream {
    model: Arc<Model>,
    stages: Box<[Ring]>,
    failed: bool,
}

impl Stream {
    /// After two warm-up frames, return one delayed coordinate row per input.
    pub(super) fn push(&mut self, input: &[f32; INPUTS]) -> Result<Option<[f32; OUTPUTS]>, Error> {
        if self.failed {
            return Err(Error::NonFiniteState);
        }
        if !input.iter().all(|value| value.is_finite()) {
            return Err(Error::NonFiniteInput);
        }
        let result = self.advance(input);
        self.failed = result.is_err();
        result
    }

    fn advance(&mut self, observation: &[f32; INPUTS]) -> Result<Option<[f32; OUTPUTS]>, Error> {
        let model = &self.model;
        let width = model.width;
        let mut state = [0.; MAX_WIDTH];
        let mut scratch = [0.; MAX_WIDTH];
        let mut input = &mut state;
        let mut output = &mut scratch;
        model
            .projection
            .apply(&model.weights, observation, &mut input[..width]);
        for (stage, layer) in self.stages.iter_mut().zip(&model.layers) {
            if !stage.advance(layer, model, &input[..width], &mut output[..width])? {
                return Ok(None);
            }
            std::mem::swap(&mut input, &mut output);
        }
        normalize(&input[..width], &mut output[..width])?;
        let mut result = [0.; OUTPUTS];
        model
            .read
            .apply(&model.weights, &output[..width], &mut result);
        let (mean, scale) = model.weights[model.normalization..].split_at(OUTPUTS);
        for ((value, mean), scale) in result.iter_mut().zip(mean).zip(scale) {
            *value = *value * scale + mean;
        }
        if !result.iter().all(|value| value.is_finite()) {
            return Err(Error::NonFiniteState);
        }
        Ok(Some(result))
    }
}

fn normalize(input: &[f32], output: &mut [f32]) -> Result<(), Error> {
    let inverse = (input.len() as f32).recip();
    let mean = input.iter().sum::<f32>() * inverse;
    let mut energy = 0.;
    for (output, &value) in output.iter_mut().zip(input) {
        let centered = value - mean;
        *output = centered;
        energy += centered * centered;
    }
    if !energy.is_finite() {
        return Err(Error::NonFiniteState);
    }
    let factor = (energy * inverse + 1.0e-4).sqrt().recip();
    for value in output {
        *value *= factor;
    }
    Ok(())
}

fn dot(weights: &[f32], input: &[f32]) -> f32 {
    let (weights, weight_tail) = weights.as_chunks::<8>();
    let (input, input_tail) = input.as_chunks::<8>();
    let mut sums = [0.; 8];
    for (w, x) in weights.iter().zip(input) {
        for i in 0..8 {
            sums[i] += w[i] * x[i];
        }
    }
    let mut total = sums.into_iter().sum::<f32>();
    for (&w, &x) in weight_tail.iter().zip(input_tail) {
        total += w * x;
    }
    total
}

#[cfg(test)]
#[path = "temporal_tests.rs"]
mod tests;

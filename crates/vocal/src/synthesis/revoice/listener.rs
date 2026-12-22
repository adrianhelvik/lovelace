//! Map a short history of microphone observations to physical movements.

mod observer;
mod period;
mod temporal;

use super::{AudioHop, Driver, Feedback, Revoicer, StreamError, Target, HOP};
use crate::synthesis::{PhysicalJetTarget, PhysicalProfile, PhysicalWaveguideControls};
use std::sync::Arc;

/// A learned controller for a single unaccompanied voice.
///
/// Load the parameters once off the audio thread. The model observes two
/// short spectra and predicts the physical commands of a new performance.
/// An independent period tracker supplies pitch. The output wave comes
/// entirely from the pressure-driven instrument.
#[derive(Clone)]
pub struct MovementModel {
    parameters: Arc<temporal::Model>,
}

impl MovementModel {
    /// Largest supported encoded model, in bytes.
    pub const MAX_BYTES: usize = temporal::MAX_MODEL_BYTES;

    /// Read a VOCMAP1 checkpoint with 100 inputs, 39 physical outputs and
    /// two frames of lookahead. Each stream shares the decoded coefficients.
    pub fn decode(bytes: &[u8]) -> Result<Self, String> {
        let model = temporal::Model::decode(bytes).map_err(|e| e.to_string())?;
        Ok(Self {
            parameters: Arc::new(model),
        })
    }

    /// Start from rest. The two supported profiles have separate airway
    /// dimensions and a distinct identity cue in the movement model.
    ///
    /// Four 5 ms calls precede the first aligned audio block. Use
    /// [`Revoicer::finish`] to drain every remaining block.
    pub fn stream(&self, profile: PhysicalProfile) -> Result<Revoicer, String> {
        let (identity, initial_pitch) = match profile {
            PhysicalProfile::Heart => (0.85, 166.0),
            PhysicalProfile::Michael => (-0.85, 128.0),
            _ => return Err("movement model expects af_heart or am_michael".into()),
        };
        let listener = Listener {
            identity,
            observer: observer::Observer::new(),
            period: period::Tracker::new(initial_pitch),
            controller: self.parameters.stream(),
            history: [([0.0; HOP], 0.0); CONTEXT],
        };
        Revoicer::new(
            Driver::Learned(Box::new(listener)),
            Some(profile),
            CONTEXT,
            Feedback::Level(Default::default()),
        )
    }
}

// Two input blocks for the observation plus two for the temporal layers.
// Output alignment consumes the beginning of the following simulated block.
const CONTEXT: usize = 4;

pub(super) struct Listener {
    identity: f32,
    observer: observer::Observer,
    period: period::Tracker,
    controller: temporal::Stream,
    history: [(AudioHop, f32); CONTEXT],
}

impl Listener {
    pub(super) fn push(
        &mut self,
        input: AudioHop,
        semitones: f32,
    ) -> Result<Option<(Target, f32, AudioHop)>, StreamError> {
        self.history.rotate_left(1);
        self.history[CONTEXT - 1] = (input, semitones);
        let pitch = self.period.push(&input);
        let Some(spectrum) = self.observer.push(&input) else {
            return Ok(None);
        };
        let mut features = [self.identity; 100];
        features[..spectrum.len()].copy_from_slice(&spectrum);
        let commands = self
            .controller
            .push(&features)
            .map_err(|_| StreamError::Controller)?;
        match (commands, pitch) {
            (Some(commands), Some(hz)) => {
                let (microphone, shift) = self.history[0];
                Ok(Some((decode(commands, hz), shift, microphone)))
            }
            (None, None) => Ok(None),
            _ => Err(StreamError::Controller),
        }
    }
}

/// Geometry and flow-like commands were learned as log(1 + value / scale).
/// Keep the speaker's pitch and the two discrete jet commands separate.
fn decode(row: [f32; 39], hz: f32) -> Target {
    fn expand(value: f32, scale: f32, limit: f32) -> f32 {
        (scale * value.clamp(0.0, 10.0).exp_m1()).min(limit)
    }
    let [areas @ .., velum, pressure, adduction, _activity, tension, weight, aspiration, leakage, spread, fold_gain, jet_gain, position, strength, eddy, edge, section, release] =
        row;
    Target {
        voice: PhysicalWaveguideControls {
            oral_areas_mm2: areas.map(|area| expand(area, 1.5, 2500.0)),
            velum_area_mm2: expand(velum, 2.0, 400.0),
            pressure_pa: pressure.clamp(0.0, 2000.0),
            adduction: adduction.clamp(0.0, 1.0),
            pitch_hz: hz,
            tension: tension.clamp(-1.5, 1.5),
            weight: weight.clamp(-1.5, 1.5),
            aspiration: expand(aspiration, 0.025, 1.0),
            leakage: expand(leakage, 0.015, 1.0),
            spread: spread.clamp(0.0, 1.0),
        },
        gains: [
            expand(fold_gain, 0.025, 128.0),
            expand(jet_gain, 0.025, 128.0),
        ],
        jet: PhysicalJetTarget {
            position: position.clamp(1.0, 21.0),
            strength: expand(strength, 0.04, 2.5),
            eddy: eddy.clamp(0.0, 0.8),
            edge: edge.clamp(0.0, 1.0),
            constriction_section: section.round_ties_even().clamp(0.0, 21.0) as usize,
            release: release > 0.45,
        },
    }
}

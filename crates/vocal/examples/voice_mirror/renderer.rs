use lovelace_vocal::synthesis::{
    PhysicalControlError, PhysicalJetTarget, PhysicalProfile, PhysicalVoice,
    PhysicalWaveguideControls, Voice,
};

use crate::observer::HOP;

pub(super) struct Target {
    pub(super) voice: PhysicalWaveguideControls,
    pub(super) jet: PhysicalJetTarget,
    pub(super) gains: [f32; 2],
}

pub(super) struct Renderer {
    voice: PhysicalVoice,
    gains: [f32; 2],
    target_gains: [f32; 2],
    dc: f32,
}

impl Renderer {
    pub(super) fn new(profile: Option<PhysicalProfile>) -> Result<Self, String> {
        let voice = PhysicalVoice::new(&Voice {
            model: "physical".into(),
            profile,
            ..Voice::default()
        })?;
        Ok(Self {
            voice,
            gains: [0.0; 2],
            target_gains: [0.0; 2],
            dc: 0.0,
        })
    }

    pub(super) fn set_target(&mut self, target: Target) -> Result<(), PhysicalControlError> {
        self.voice
            .set_waveguide_target(target.voice, Some(target.jet), HOP as u32)?;
        self.target_gains = target.gains;
        Ok(())
    }

    pub(super) fn render(&mut self, output: &mut [f32]) {
        let mut sources = [[0.0; 2]; HOP];
        self.voice.render_sources(&mut sources[..output.len()]);
        for (sample, [folds, jet]) in output.iter_mut().zip(sources) {
            for (gain, target) in self.gains.iter_mut().zip(self.target_gains) {
                *gain += 0.038 * (target - *gain);
            }
            let signal = self.gains[0] * folds + self.gains[1] * jet;
            self.dc += 0.007 * (signal - self.dc);
            *sample = (signal - self.dc).tanh();
        }
    }
}

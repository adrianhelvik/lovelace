//! One physical voice and the output gains for its two sources.

use crate::synthesis::{
    PhysicalControlError, PhysicalJetTarget, PhysicalProfile, PhysicalVoice,
    PhysicalWaveguideControls, Voice,
};

use super::{frication::Rapid, mixer::Mixer, AudioHop, HOP};

/// Commands for one 5 ms interval of the physical instrument.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Target {
    /// The complete airway and larynx at the end of the interval.
    pub voice: PhysicalWaveguideControls,
    /// The oral constriction that drives turbulent sound.
    pub jet: PhysicalJetTarget,
    /// Linear output gains for folds and oral jet respectively, each in 0–128.
    pub gains: [f32; 2],
}

/// A stateful performer of [`Target`]s. The renderer has no microphone
/// input. Both sound sources use the same moving anatomy.
pub struct Renderer {
    voice: PhysicalVoice,
    mixer: Mixer,
    target_gains: [f32; 2],
}

impl Renderer {
    /// Start from rest, using the generic anatomy for `None`.
    pub fn new(profile: Option<PhysicalProfile>) -> Result<Self, String> {
        let voice = PhysicalVoice::new(&Voice {
            model: "physical".into(),
            profile,
            ..Voice::default()
        })?;
        Ok(Self {
            voice,
            mixer: Mixer::default(),
            target_gains: [0.0; 2],
        })
    }

    /// Start on the same sample clock as a captured performance.
    ///
    /// Before replaying the first command, the instrument runs for 25 ms
    /// at rest. This advances the air noise generator and preserves the
    /// timing of existing physical movement files.
    pub fn primed(profile: Option<PhysicalProfile>) -> Result<Self, String> {
        let mut renderer = Self::new(profile)?;
        let mut silence: AudioHop = [0.0; HOP];
        for _ in 0..5 {
            renderer.render(&mut silence);
        }
        Ok(renderer)
    }

    /// Ramp to a new target over [`HOP`] samples. An invalid target
    /// leaves the previous controls, gains and interpolation intact.
    pub fn set_target(&mut self, target: Target) -> Result<(), PhysicalControlError> {
        for (index, &gain) in target.gains.iter().enumerate() {
            PhysicalControlError::check("gains", Some(index), gain, 0.0, 128.0)?;
        }
        self.voice
            .set_waveguide_target(target.voice, Some(target.jet), HOP as u32)?;
        self.target_gains = target.gains;
        Ok(())
    }

    /// Ramp the medial fold depth and rounding ratios over one hop.
    ///
    /// Neutral ratios are 1.0. Depth accepts 0.75–1.25 and rounding 0.70–1.15.
    pub fn set_medial_surface(
        &mut self,
        depth_ratio: f32,
        rounding_ratio: f32,
    ) -> Result<(), PhysicalControlError> {
        self.voice
            .set_medial_surface(depth_ratio, rounding_ratio, HOP as u32)
    }

    /// Fill a mono buffer at [`crate::synthesis::SAMPLE_RATE`]. A buffer
    /// can straddle a ramp endpoint. The last target continues to sound.
    pub fn render(&mut self, output: &mut [f32]) {
        for block in output.chunks_mut(HOP) {
            self.render_block(block);
        }
    }

    fn render_block(&mut self, output: &mut [f32]) {
        let mut sources = [[0.0; 2]; HOP];
        let block = &mut sources[..output.len()];
        self.voice.render_sources(block);
        self.mixer.mix(output, block, self.target_gains);
    }

    /// Preview the two source gains before committing the state of the mixer.
    /// The returned gains are part of the movement, so replay needs no input.
    pub(super) fn render_at_level(
        &mut self,
        output: &mut AudioHop,
        microphone: &AudioHop,
        level: &mut super::mixer::Level,
    ) -> [f32; 2] {
        let mut sources = [[0.0; 2]; HOP];
        self.voice.render_sources(&mut sources);
        self.target_gains = level.choose(microphone, self.mixer, &sources, self.target_gains);
        self.mixer.mix(output, &sources, self.target_gains);
        self.target_gains
    }

    pub(super) fn render_with_frication(
        &mut self,
        output: &mut AudioHop,
        level: Rapid,
        presence: f64,
    ) -> f32 {
        let mut sources = [[0.0; 2]; HOP];
        self.voice.render_sources(&mut sources);
        self.target_gains[1] = self
            .mixer
            .jet_gain(&sources, self.target_gains, level, presence);
        self.mixer.mix(output, &sources, self.target_gains);
        self.target_gains[1]
    }
}

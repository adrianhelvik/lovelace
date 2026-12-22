use lovelace_vocal::synthesis::{
    Larynx, PhysicalControlError, PhysicalJetTarget, PhysicalProfile, PhysicalVoice,
    PhysicalWaveguideControls, Voice, PHYSICAL_WAVEGUIDE_SECTIONS,
};

use crate::{
    model::{Model, TARGETS},
    observer::{Context, Observer, HOP, LOOKBACK},
};

struct Target {
    voice: PhysicalWaveguideControls,
    jet: PhysicalJetTarget,
    gains: [f32; 2],
}

pub(super) struct Follower {
    observer: Observer,
    model: Model,
    voice: PhysicalVoice,
    ratio: f32,
    remaining: usize,
    cursor: usize,
    input: [f32; HOP],
    pitch_hz: f32,
    gains: [f32; 2],
    target_gains: [f32; 2],
    dc: f32,
}

impl Follower {
    pub(super) fn new(
        model: Model,
        semitones: f32,
        profile: Option<PhysicalProfile>,
        analysis_scale: f32,
    ) -> Result<Self, String> {
        let voice = PhysicalVoice::new(&Voice {
            model: "physical".into(),
            profile,
            ..Voice::default()
        })?;
        Ok(Self {
            observer: Observer::new(analysis_scale),
            model,
            voice,
            ratio: (semitones / 12.0).exp2(),
            remaining: LOOKBACK,
            cursor: 0,
            input: [0.0; HOP],
            pitch_hz: 150.0,
            gains: [0.0; 2],
            target_gains: [0.0; 2],
            dc: 0.0,
        })
    }

    fn target(&mut self, p: [f32; TARGETS], context: Context) -> Target {
        let oral_areas_mm2 = std::array::from_fn(|i| {
            let width = p[i].clamp(-3.8, 1.55).exp().clamp(0.0224, 5.0);
            width.powi(2) * 100.0
        });
        let energy = smooth_window(context.rms, 0.0015, 0.006);
        let gate = smooth_window(p[39], 0.17, 0.65) * energy;
        let periodic = smooth_window(context.periodicity, 0.45, 0.75);
        let voicing = smooth_window(p[25], 0.28, 0.75);
        let plausible_pitch = context.hz > 42.0
            && (periodic > 0.47
                || (periodic > 0.1
                    && voicing > 0.76
                    && (context.hz / self.pitch_hz).ln().abs() < 0.14));
        if plausible_pitch {
            self.pitch_hz = context.hz;
        }

        let jet_strength = level(p[34]) / 12.0;
        let jet_visibility =
            smooth_window(p[40], 0.11, 0.73) * smooth_window(jet_strength, 0.012, 0.067);
        let jet_noise = smooth_window(context.noise / context.rms.max(1e-5), 0.09, 0.22);
        let vocal_evidence = 0.66 * periodic + 0.34 * voicing;
        // Brief voiced bursts are unlikely under strongly aperiodic flow.
        // Open the folds in these moments while preserving the noise paths.
        let opening = (1.0 - smooth_window(vocal_evidence, 0.16, 0.64)) * jet_noise;
        let adduction = p[24] * (1.0 - 0.72 * opening);
        let pressure_pa = (p[23] * 1000.0 * gate).clamp(0.0, 2000.0);
        let speed = (pressure_pa / Larynx::default().pressure)
            .max(0.0001)
            .sqrt();
        let velum = (level(p[22]) / 3.0).clamp(0.0, 2.0);
        let last_section = (PHYSICAL_WAVEGUIDE_SECTIONS - 1) as f32;
        let fold_gain = level(p[31]) * (1.0 - 0.72 * (1.0 - voicing) * (1.0 - periodic));
        Target {
            voice: PhysicalWaveguideControls {
                oral_areas_mm2,
                velum_area_mm2: velum.powi(2) * 100.0,
                pressure_pa,
                adduction: adduction.clamp(0.0, 1.0),
                pitch_hz: (self.pitch_hz * self.ratio).clamp(32.0, 2100.0),
                tension: p[26].clamp(-1.5, 1.5),
                weight: p[27].clamp(-1.5, 1.5),
                aspiration: (level(p[28]) / 10.0 / speed).clamp(0.0, 1.0),
                leakage: (level(p[29]) / 50.0 / speed).clamp(0.0, 1.0),
                spread: p[30].clamp(0.0, 1.0),
            },
            jet: PhysicalJetTarget {
                position: (18.0 + 4.0 * p[33].clamp(-1.5, 1.0)).clamp(1.0, last_section),
                constriction_section: (last_section * p[37]).round().clamp(0.0, last_section)
                    as usize,
                strength: (jet_strength * jet_visibility * gate * (0.2 + 0.8 * jet_noise))
                    .clamp(0.0, 2.5),
                eddy: p[35].clamp(0.0, 0.8),
                edge: p[36].clamp(0.0, 1.0),
                release: p[38] > 0.55,
            },
            gains: [
                fold_gain * self.ratio.powf(-1.09) * gate,
                level(p[32]) * gate,
            ],
        }
    }

    fn render(&mut self, output: &mut [f32]) {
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

    /// Input and output are paired by the private CLI caller, which validates
    /// input samples and supplies a same-sized destination.
    pub(super) fn process(
        &mut self,
        input: &[f32],
        output: &mut [f32],
    ) -> Result<(), PhysicalControlError> {
        let mut offset = 0;
        while offset < input.len() {
            let count = (HOP - self.cursor).min(input.len() - offset);
            let next = offset + count;
            self.input[self.cursor..self.cursor + count].copy_from_slice(&input[offset..next]);
            self.render(&mut output[offset..next]);
            self.cursor += count;
            if self.cursor == HOP {
                self.remaining = self.remaining.saturating_sub(1);
                self.cursor = 0;
                let (patch, context) = self.observer.push(&self.input);
                if self.remaining == 0 {
                    let guess = self.model.predict(patch);
                    let target = self.target(guess, context);
                    self.voice
                        .set_waveguide_target(target.voice, Some(target.jet), HOP as u32)?;
                    self.target_gains = target.gains;
                }
            }
            offset = next;
        }
        Ok(())
    }
}

fn level(value: f32) -> f32 {
    value.clamp(0.0, 3.1).exp_m1()
}

fn smooth_window(x: f32, low: f32, high: f32) -> f32 {
    let x = ((x - low) / (high - low)).clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

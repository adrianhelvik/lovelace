//! Combine the vocal folds and the oral jet, including gain ramps, DC
//! removal and saturation. Copy the mixer to predict the effect of a
//! gain change without advancing the instrument a second time.

use super::{
    frication::{ease, Rapid},
    HOP,
};

#[derive(Clone, Copy, Default)]
pub(super) struct Mixer {
    gains: [f32; 2],
    dc: f32,
}

impl Mixer {
    pub(super) fn mix(&mut self, output: &mut [f32], sources: &[[f32; 2]], target: [f32; 2]) {
        debug_assert_eq!(output.len(), sources.len());
        for (sample, &[folds, jet]) in output.iter_mut().zip(sources) {
            for (gain, end) in self.gains.iter_mut().zip(target) {
                *gain += 0.038 * (end - *gain);
            }
            let signal = self.gains[0] * folds + self.gains[1] * jet;
            self.dc += 0.007 * (signal - self.dc);
            *sample = (signal - self.dc).tanh();
        }
    }

    /// Match the upper band of a strongly fricated block. Decline to
    /// change the jet if a probe shows little influence on its level.
    pub(super) fn jet_gain(
        self,
        sources: &[[f32; 2]; HOP],
        target: [f32; 2],
        evidence: Rapid,
        presence: f64,
    ) -> f32 {
        let [folds, jet] = target;
        let amount =
            presence * ease(evidence.upper, -53.0, -36.0) * ease(evidence.sharp(), -18.0, -10.5);
        let probe = (jet * 1.58 + 0.02).min(128.0);
        if amount < 0.015 || probe <= jet + 1e-4 {
            return jet;
        }
        let upper = |gain| {
            let mut preview = [0.0; HOP];
            let mut mixer = self;
            mixer.mix(&mut preview, sources, [folds, gain]);
            Rapid::measure(&preview).upper
        };
        let actual = upper(jet);
        let slope = upper(probe) - actual;
        if slope < 0.8 || actual < -63.0 {
            return jet;
        }
        let start = f64::from(jet) + 0.01;
        let ratio = ((f64::from(probe) + 0.01) / start).ln();
        let offset = (amount * (evidence.upper - actual) * ratio / slope).clamp(-1.08, 0.72);
        (start * offset.exp() - 0.01).clamp(0.0, 24.0) as f32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_local_oral_mismatch_changes_jet_gain_and_silence_abstains() {
        let source = std::array::from_fn(|i| [0.0, [0.1, -0.1][i % 2]]);
        let gains = [0.0, 1.0];
        let mixer = Mixer { gains, dc: 0.0 };
        let fit = |amplitude: f32| {
            let reference = std::array::from_fn::<_, HOP, _>(|i| [amplitude, -amplitude][i % 2]);
            mixer.jet_gain(&source, gains, Rapid::measure(&reference), 1.0)
        };
        assert_eq!(fit(0.0), 1.0);
        assert!(fit(0.18) > 1.3);
        assert!(fit(0.045) < 0.9);
    }
}

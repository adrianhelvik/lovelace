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
            *sample = self.advance(folds, jet, target).tanh();
        }
    }

    fn advance(&mut self, folds: f32, jet: f32, target: [f32; 2]) -> f32 {
        for (gain, end) in self.gains.iter_mut().zip(target) {
            *gain += 0.038 * (end - *gain);
        }
        let signal = self.gains[0] * folds + self.gains[1] * jet;
        self.dc += 0.007 * (signal - self.dc);
        signal - self.dc
    }

    fn preview(mut self, sources: &[[f32; 2]; HOP], target: [f32; 2]) -> (f32, f32) {
        let mut power = 0.0;
        let mut peak: f32 = 0.0;
        for &[folds, jet] in sources {
            let x = self.advance(folds, jet, target);
            power += x * x;
            peak = peak.max(x.abs());
        }
        (power / HOP as f32, peak)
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

/// Balance the two source gains together so the inferred ratio of tone to
/// turbulent sound survives a change of pitch or vocal tract. Comparing a
/// forecast at the nominal gains keeps the correction out of its own input.
pub(super) struct Level {
    reference: f32,
    predicted: f32,
    trim_db: f32,
    headroom: f32,
}

impl Default for Level {
    fn default() -> Self {
        Self {
            reference: 0.0,
            predicted: 0.0,
            trim_db: 0.0,
            headroom: 1.0,
        }
    }
}

impl Level {
    pub(super) fn choose(
        &mut self,
        microphone: &[f32; HOP],
        mixer: Mixer,
        sources: &[[f32; 2]; HOP],
        gains: [f32; 2],
    ) -> [f32; 2] {
        let reference = microphone.iter().map(|x| x * x).sum::<f32>() / HOP as f32;
        let (predicted, _) = mixer.preview(sources, gains);
        self.reference += 0.52 * (reference - self.reference);
        self.predicted += 0.52 * (predicted - self.predicted);

        // Limit the correction on a failing note. Raising the gain on a
        // stalled instrument brings up air without recovering voicing.
        let ratio = (self.reference + 1.0e-8) / (self.predicted + 1.0e-8);
        let change = (8.8 * ratio.log10()).clamp(-11.0, 6.0) - self.trim_db;
        self.trim_db += change * if change < 0.0 { 0.52 } else { 0.34 };
        let scale = 10.0_f32.powf(self.trim_db / 20.0);
        let requested = gains.map(|gain| (gain * scale).min(128.0));

        // Use the pre-saturation peak, including the gain ramp and DC
        // state. Reduce immediately and release over the next few hops.
        let (_, peak) = mixer.preview(sources, requested);
        let limit = 1.40;
        self.headroom = (limit / peak.max(limit)).min(0.35 + 0.65 * self.headroom);
        requested.map(|gain| gain * self.headroom)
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

    #[test]
    fn level_moves_both_sources_together_and_leaves_a_stalled_voice_bounded() {
        let source = std::array::from_fn(|i| [if i % 2 == 0 { 0.04 } else { -0.04 }, 0.0]);
        let gains = [1.0, 0.5];
        let mixer = Mixer { gains, dc: 0.0 };
        let mut level = Level::default();
        let quiet = level.choose(&[0.; HOP], mixer, &source, gains);
        assert!(quiet[0] < gains[0]);
        assert_eq!(quiet[1], quiet[0] * 0.5);

        let mut request = quiet;
        for _ in 0..100 {
            request = level.choose(&[0.2; HOP], mixer, &[[0.; 2]; HOP], gains);
        }
        assert!((1.9..2.0).contains(&request[0]));
        assert_eq!(request[1], request[0] * 0.5);
    }

    #[test]
    fn peak_forecast_accounts_for_an_isolated_burst() {
        let mut source = [[0.; 2]; HOP];
        source[HOP - 1] = [0., 5.];
        let microphone = [0.5; HOP];
        let mut level = Level::default();
        let mixer = Mixer::default();
        let gains = level.choose(&microphone, mixer, &source, [0.5, 1.0]);
        assert!(gains[1] < 0.35);
        assert_eq!(gains[0], gains[1] * 0.5);
        let (_, peak) = mixer.preview(&source, gains);
        assert!((peak - 1.40).abs() < 1e-5);
    }
}

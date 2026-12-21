//! Two views of the same take. On the short clock the neural generator
//! still sees the changing spectrum of a voiced syllable. On the long clock
//! the performer controls every cycle, including vibrato and pitch bends.
//! A consonant or a change of note always advances both clocks together.

use std::ops::Range;

use super::alignment::{Position, Warp};
use super::cycles::{self, Extension};
use super::{runtime, Plan, CHANNELS, HOP, SAMPLE_RATE};
use crate::synthesis::performance::smooth;

const FRAME_SECONDS: f32 = HOP as f32 / SAMPLE_RATE as f32;
// Keep 112.5 ms of changing vowel and at least 62.5 ms either side of a turn.
const GUIDE_FRAMES: usize = 9;
const TURN_FRAMES: usize = 5;

#[derive(Default)]
pub(super) struct Guide {
    extensions: Vec<Extension>,
}

impl Guide {
    pub fn new(warp: &Warp, plan: &Plan, offset: usize, pitch: &[f32], support: f32) -> Self {
        let mut guide = Self::default();
        if support == 0.0 || warp.holds.is_empty() {
            return guide;
        }

        let first = (warp.head() * HOP as f64).round() as usize;
        let mut strength = vec![0.0; pitch.len()];
        for range in &warp.holds {
            for i in range.clone() {
                if pitch[i] >= 65.0 {
                    let sample = offset + (i * HOP + HOP / 2).saturating_sub(first);
                    let song = plan.controls(sample).song;
                    // A move between registers can occupy the middle of a
                    // single held vowel. Keep the full neural trajectory
                    // while the speech/song blend is changing appreciably.
                    let before = plan.controls(sample.saturating_sub(4 * HOP)).song;
                    let after = plan.controls(sample + 4 * HOP).song;
                    let motion = (song - before).abs() + (after - song).abs();
                    let stable = 1.0 - smooth(motion / 0.05);
                    strength[i] = support * smooth((song - 0.25) / 0.75) * stable;
                }
            }
        }
        // A melisma can have a very short passing note and a long landing.
        // Leave the turn intact even when both belong to one phoneme.
        for row in &plan.performance.timing.rows {
            for &note in row.notes.iter().skip(1) {
                let Some(relative) = note.checked_sub(offset) else {
                    continue;
                };
                let frame = (first + relative) / HOP;
                let start = frame.saturating_sub(TURN_FRAMES);
                let end = (frame + TURN_FRAMES).min(strength.len());
                if start < end {
                    strength[start..end].fill(0.0);
                }
            }
        }
        for range in &warp.holds {
            guide.add_vowel(range.clone(), &strength);
        }
        guide
    }

    fn add_vowel(&mut self, range: Range<usize>, strength: &[f32]) {
        let mut start = range.start;
        while start < range.end {
            if strength[start] == 0.0 {
                start += 1;
                continue;
            }
            let mut end = start;
            let mut sum = 0.0;
            while end < range.end && strength[end] > 0.0 {
                sum += strength[end];
                end += 1;
            }
            // The phase at both endpoints must belong to this voiced run.
            let output = start..end - 1;
            let seconds = output.len() as f32 * FRAME_SECONDS;
            let amount = smooth((seconds - 0.30) / 0.45) * sum / (end - start) as f32;
            if amount > 0.0 {
                // Ease towards a short guide. A fraction of a second is
                // enough to colour even a very long note at high support.
                let spare = output.len() - GUIDE_FRAMES;
                let saved = (spare as f32 * (1.0 - (1.0 - amount).powi(4))).round() as usize;
                if saved > 0 {
                    let skipped = self
                        .extensions
                        .last()
                        .map_or(0, |e| e.output.end - e.guide.end);
                    let guide = output.start - skipped..output.end - skipped - saved;
                    self.extensions.push(Extension { output, guide });
                }
            }
            start = end;
        }
    }

    fn shorten(&self, positions: &mut Vec<Position>, pitch: &mut Vec<f32>) {
        let mut read = 0;
        let mut write = 0;
        for extension in &self.extensions {
            let section = &extension.output;
            positions.copy_within(read..section.start, write);
            pitch.copy_within(read..section.start, write);
            let step = section.len() as f64 / extension.guide.len() as f64;
            for (i, dest) in extension.guide.clone().enumerate() {
                let relative = i as f64 * step;
                let src = section.start + relative as usize;
                let weight = relative.fract() as f32;
                positions[dest] = positions[src].toward(positions[src + 1], weight);
                pitch[dest] = pitch[src] + (pitch[src + 1] - pitch[src]) * weight;
            }
            read = section.end;
            write = extension.guide.end;
        }
        let length = write + positions.len() - read;
        positions.copy_within(read.., write);
        pitch.copy_within(read.., write);
        positions.truncate(length);
        pitch.truncate(length);
    }

    pub fn synthesize(
        &self,
        acoustic: &[f32],
        mut positions: Vec<Position>,
        pitch: &[f32],
        style: &[f32],
    ) -> Result<Vec<f32>, String> {
        let mut native = pitch.to_vec();
        if !self.extensions.is_empty() {
            self.shorten(&mut positions, &mut native);
        }
        let mut frames = Vec::with_capacity(positions.len() * CHANNELS);
        for channel in acoustic.chunks_exact(acoustic.len() / CHANNELS) {
            frames.extend(positions.iter().map(|pos| pos.read(channel)));
        }
        let generated = runtime::synthesize(&frames, &native, style)?;
        if self.extensions.is_empty() {
            Ok(generated)
        } else {
            cycles::extend(&generated, &native, pitch, &self.extensions)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_voiced_runs_and_pauses_advance_both_clocks_together() {
        let mut strength = [1.0; 184];
        strength[70..75].fill(0.0);
        strength[99..104].fill(0.0);
        let mut plan = Guide::default();
        plan.add_vowel(0..strength.len(), &strength);
        let [first, last] = plan.extensions.as_slice() else {
            panic!("only the two long runs should be extended")
        };
        assert_eq!(first.output, 0..69);
        assert_eq!(last.output, 104..183);
        assert_eq!(first.guide, 0..GUIDE_FRAMES);
        assert_eq!(last.guide.len(), GUIDE_FRAMES);
        assert_eq!(last.guide.start - first.guide.end, 104 - 69);
    }
}

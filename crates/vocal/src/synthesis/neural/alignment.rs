//! Two clocks in acoustic frames. The encoder decides how a speaker would
//! pronounce the phrase. The score decides where those sounds land.

use std::ops::Range;

use crate::hz_to_midi;

use super::{Encoding, HOP, SAMPLE_RATE};
use crate::synthesis::ipa::{Phone, VOWELS};
use crate::synthesis::performance::smooth;
use crate::synthesis::timing::{Span, Timing};

// The acoustic onset in this export leads its token by two encoder frames.
// Each duration tick covers two 12.5 ms pitch and energy frames.
const ACOUSTIC_LEAD: usize = 4;
const SILENCE: f32 = -3.5;

/// The speech predictor sometimes spends most of a short note on a pause
/// before the next word. Where two written notes touch, return that time to
/// the vowel. Speech, punctuation, breaths and written rests never join here.
pub(super) fn connect_notes(encoding: &mut Encoding, joins: &[usize]) {
    if joins.is_empty() {
        return;
    }
    let quiet = |i: usize| encoding.energy[i] < 2.8 && encoding.f0[i] < 55.0;
    let mut remove = vec![false; encoding.f0.len() / 2];
    let mut edge = 0_usize;
    for (token, &ticks) in encoding.durations.iter().enumerate() {
        let middle = (edge + ticks).saturating_sub(ACOUSTIC_LEAD);
        edge += 2 * ticks;
        if joins.binary_search(&token).is_err() || !quiet(middle) {
            continue;
        }
        let mut left = middle;
        let mut right = middle + 1;
        while left > 0 && quiet(left - 1) {
            left -= 1;
        }
        while right < encoding.f0.len() && quiet(right) {
            right += 1;
        }
        // A stop closure can be quiet too. Require at least 125 ms of
        // unvoiced sound reaching the model's silence floor, away from padding.
        if left == 0
            || right == encoding.f0.len()
            || right - left < 10
            || !encoding.energy[left..right].iter().any(|&e| e < SILENCE)
        {
            continue;
        }
        // Retain the release and attack. Only remove complete duration ticks.
        remove[(left + 2).div_ceil(2)..(right - 1) / 2].fill(true);
    }
    if !remove.contains(&true) {
        return;
    }

    // Pauses can straddle several tokens. Preserve at least one tick of each
    // so that phoneme indices and explicit edits still refer to the same sounds.
    let mut start = 0;
    for duration in &mut encoding.durations {
        let ticks = &mut remove[start..start + *duration];
        start += *duration;
        if ticks.iter().all(|&cut| cut) {
            ticks[*duration - 1] = false;
        }
        *duration -= ticks.iter().filter(|&&cut| cut).count();
    }
    for stream in [&mut encoding.f0, &mut encoding.energy] {
        let mut frame = 0;
        stream.retain(|_| {
            let keep = !remove[frame / 2];
            frame += 1;
            keep
        });
    }
}

/// Estimated acoustic boundaries, including the beginning and end of voicing.
pub(super) struct Alignment(Vec<f64>);

impl Alignment {
    pub fn new(encoding: &Encoding, indices: &[usize], phones: &[Phone]) -> Result<Self, String> {
        let mut edges = vec![0];
        for &duration in &encoding.durations {
            edges.push(edges.last().unwrap() + 2 * duration);
        }
        let energy = &encoding.energy;
        let active = |e: &f32| *e > SILENCE;
        let first = energy
            .iter()
            .position(active)
            .ok_or("the voice predicted silence")?;
        let last = energy.iter().rposition(active).unwrap_or(first);
        let onset = |index: usize| edges[index].saturating_sub(ACOUSTIC_LEAD) as f64;
        let start = if phones[0].syllabic {
            // Begin where the murmur is already voiced. Faint initial air
            // in some singers can otherwise take up most of a held note.
            let edge = onset(indices[0]);
            let voiced = encoding.f0[edge as usize..]
                .iter()
                .position(|&hz| hz > 90.0);
            edge + voiced.unwrap_or(0).min(1) as f64
        } else {
            first.saturating_sub(2) as f64
        };
        let end = if phones[phones.len() - 1].syllabic {
            let token = indices[indices.len() - 1];
            let width = onset(token + 1) - onset(token);
            onset(token) + (0.55 * width).min(2.5)
        } else {
            (last + 3).min(energy.len()) as f64
        };
        if end <= start {
            return Err("the singer could not sustain this nasal. Try a separate /m̩/ row.".into());
        }
        // The first and last tokens include padding. Find their edges from energy.
        let min_width = ((end - start) / indices.len() as f64).min(1.0);
        let mut boundaries = vec![start];
        for (i, &index) in indices.iter().enumerate().skip(1) {
            let low = boundaries[i - 1] + min_width;
            let high = end - min_width * (indices.len() - i) as f64;
            boundaries.push(onset(index).max(low).min(high));
        }
        boundaries.push(end);
        Ok(Self(boundaries))
    }

    /// Count voiced acoustic frames in the first phone, excluding padding
    /// and the quiet pitch estimates that can precede the attack.
    pub fn opening_voicing(&self, encoding: &Encoding) -> usize {
        let start = self.0[0].ceil() as usize;
        let end = self.0[1].ceil() as usize;
        (start..end)
            .filter(|&i| encoding.f0[i] > 65.0 && encoding.energy[i] > 3.0)
            .count()
    }

    pub fn measure(&self, encoding: &Encoding, time: &mut [Timing]) {
        let mut voiced: Vec<f32> = encoding
            .f0
            .iter()
            .copied()
            .filter(|&hz| hz > 65.0)
            .collect();
        let mid = voiced.len() / 2;
        let register = if voiced.is_empty() {
            55.0
        } else {
            hz_to_midi(*voiced.select_nth_unstable_by(mid, f32::total_cmp).1)
        };
        for (observed, pair) in time.iter_mut().zip(self.0.windows(2)) {
            observed.seconds = (pair[1] - pair[0]) * HOP as f64 / f64::from(SAMPLE_RATE);
            observed.register = register;
        }
    }

    pub fn warp(
        &self,
        spans: &[Span],
        encoding: &Encoding,
        support: impl Fn(&Span) -> f32,
    ) -> Warp {
        let head = self.0[0];
        let origin = spans[0].start;
        let target = |sample: usize| head + (sample - origin) as f64 / HOP as f64;
        let mut knots = vec![(head, head)];
        let mut holds = Vec::new();
        // A hold contains only frame centres inside the dilated vowel core.
        // Keep the attack, the turn of a diphthong and the coda on the
        // original neural clock even when a note lasts several seconds.
        let mut hold = |from: f64, to: f64| {
            let frame = |x: f64| (x - 0.5).ceil() as usize;
            holds.push(frame(from)..frame(to));
        };
        for (span, edge) in spans.iter().zip(self.0.windows(2)) {
            let [a, b] = [edge[0], edge[1]];
            let [left, right] = [target(span.start), target(span.end)];
            let extra = (right - left) - (b - a);
            if let Some(samples) = span.offglide_samples {
                // Keep the diphthong in one acoustic trajectory. Give its
                // latter part the exact time reserved by the singer.
                let change = right - samples as f64 / HOP as f64;
                let (onset, turn, release) = diphthong_frames(a, b, encoding);
                let attack = (onset - a).min(0.5 * (change - left));
                knots.push((onset, left + attack));
                knots.push((turn, change));
                if change - left - attack > turn - onset {
                    hold(left + attack, change);
                }
                if release < b {
                    let tail = (b - release).min(0.35 * (right - change));
                    knots.push((release, right - tail));
                }
            } else if extra > 0.0 && b - a < 3.0 && (span.syllabic || VOWELS.contains(span.symbol))
            {
                // Some hummed notes get only two frames from the encoder.
                // There is no separate attack and release to find here.
                // Let the guide use the voiced run, excluding note changes.
                hold(left, right);
            } else if extra > 0.0 && span.syllabic {
                // Keep a following mouth opening at its original speed.
                // Dilation belongs to the early, closed part of the nasal.
                let entry = a + 0.15 * (b - a);
                let exit = a + 0.48 * (b - a);
                knots.push((entry, left + entry - a));
                knots.push((exit, right - (b - exit)));
            } else if extra > 0.0 && VOWELS.contains(span.symbol) {
                // Keep both transitions moving at their original speed.
                // Only the steady, voiced middle of the vowel is dilated.
                // An airy voice can spend almost half a second on the
                // unvoiced decay of a final vowel. Keep that air as a short
                // release rather than stretching it into the held pitch.
                let (_, release) = voiced_bounds(a, b, encoding);
                let decay = b - release;
                let weight = smooth((decay as f32 - 12.0) / 12.0)
                    * smooth((extra as f32 - 16.0) / 32.0)
                    * smooth(support(span) / 0.65);
                let trim = if release - a >= 6.0 {
                    f64::from(weight) * (decay - 10.0).max(0.0)
                } else {
                    0.0
                };
                let center = vowel_center(a, b - trim, span.symbol, encoding);
                let width = 1.95_f64.min((b - trim - a) * 0.23);
                let entry = (center - width).max(a + 0.2);
                let exit = (center + width).min(b - trim - 0.2);
                let held_until = right - (b - exit) + trim;
                knots.push((entry, left + entry - a));
                knots.push((exit, held_until));
                hold(left + entry - a, held_until);
                if trim > 0.0 && exit < release {
                    knots.push((release, right - decay + trim));
                }
            }
            knots.push((b, right));
        }
        Warp { knots, holds }
    }
}

fn voiced_bounds(start: f64, end: f64, source: &Encoding) -> (f64, f64) {
    let mut active = (start.ceil() as usize..end.floor() as usize)
        .filter(|&i| source.f0[i] > 65.0 && source.energy[i] > 2.0);
    if let Some(first) = active.next() {
        (
            first as f64,
            (active.next_back().unwrap_or(first) + 1) as f64,
        )
    } else {
        (start, end)
    }
}

/// Kokoro supplies one token for the whole diphthong. Estimate the turn
/// halfway through its voiced frames. Exclude a sentence's breathy decay
/// and keep the first few frames of the attack at close to natural speed.
fn diphthong_frames(start: f64, end: f64, source: &Encoding) -> (f64, f64, f64) {
    let (first, release) = voiced_bounds(start, end, source);
    let turn = (first + release) * 0.5;
    let onset = start + (0.5 * (turn - start)).min(4.0);
    (onset, turn, release)
}

fn vowel_center(start: f64, end: f64, symbol: char, source: &Encoding) -> f64 {
    // A glide leaves its main target late. The last vowel of a sentence
    // frequently includes breathy release frames which should stay short.
    let portion = if "AIOWY".contains(symbol) { 0.38 } else { 0.47 };
    let preferred = start + (end - start) * portion;
    let mut center = preferred;
    let mut best = f64::NEG_INFINITY;
    for i in start.ceil() as usize..end.floor() as usize {
        let position = i as f64 + 0.5;
        if source.f0[i] < 65.0 || position < start + 1.0 || position > end - 1.0 {
            continue;
        }
        let score = f64::from(source.energy[i]).min(8.0) - 0.28 * (position - preferred).abs();
        if score > best {
            best = score;
            center = position;
        }
    }
    center
}

/// Piecewise linear, strictly increasing (original, performed) pairs.
/// The model's padding before and after the phrase passes through unchanged.
pub(super) struct Warp {
    knots: Vec<(f64, f64)>,
    pub holds: Vec<Range<usize>>,
}

impl Warp {
    pub fn head(&self) -> f64 {
        self.knots[0].0
    }

    pub fn destination(&self, original: f64) -> f64 {
        self.map(original, |(a, b)| (a, b))
    }

    pub fn positions(&self, length: usize) -> Vec<Position> {
        let count = self.destination(length as f64).ceil() as usize;
        (0..count)
            .map(|i| {
                let original = self.map(i as f64 + 0.5, |(a, b)| (b, a)) - 0.5;
                let x = original.clamp(0.0, (length - 1) as f64);
                let index = (x as usize).min(length - 2);
                Position {
                    index,
                    mix: (x - index as f64) as f32,
                }
            })
            .collect()
    }

    fn map(&self, x: f64, axes: impl Fn((f64, f64)) -> (f64, f64)) -> f64 {
        let index = self.knots.partition_point(|&pair| axes(pair).0 <= x);
        if index == 0 {
            return x;
        }
        let (a, b) = axes(self.knots[index - 1]);
        match self.knots.get(index) {
            None => b + (x - a),
            Some(&pair) => {
                let (c, d) = axes(pair);
                b + (x - a) * (d - b) / (c - a)
            }
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Position {
    index: usize,
    mix: f32,
}

impl Position {
    pub fn toward(self, other: Self, weight: f32) -> Self {
        // Work relative to the left frame so short holds retain sub-frame
        // precision near the end of a long phrase.
        let right = (other.index - self.index) as f32 + other.mix;
        let offset = self.mix + weight * (right - self.mix);
        let step = (offset as usize).min(other.index - self.index);
        Self {
            index: self.index + step,
            mix: offset - step as f32,
        }
    }

    pub fn read(&self, samples: &[f32]) -> f32 {
        let left = samples[self.index];
        left + self.mix * (samples[self.index + 1] - left)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with_gaps(gaps: &[std::ops::Range<usize>]) -> Encoding {
        let mut f0 = vec![220.0; 80];
        let mut energy = vec![7.0; 80];
        for gap in gaps {
            f0[gap.clone()].fill(0.0);
            energy[gap.clone()].fill(-8.0);
        }
        Encoding {
            durations: vec![5; 8],
            tokens: Vec::new(),
            style: Vec::new(),
            f0,
            energy,
        }
    }

    #[test]
    fn closing_two_gaps_keeps_token_indices_and_acoustic_frames_in_sync() {
        let mut source = with_gaps(&[12..36, 44..68]);
        connect_notes(&mut source, &[2, 5]);
        assert_eq!(source.durations.len(), 8);
        assert_eq!(source.durations[2], 1);
        assert_eq!(source.durations[5], 1);
        assert_eq!(source.f0.len(), 2 * source.durations.iter().sum::<usize>());
        assert_eq!(source.energy.len(), source.f0.len());
        assert!(source.f0.len() < 50);
        for (&hz, &energy) in source.f0.iter().zip(&source.energy) {
            assert_eq!(hz > 0.0, energy > SILENCE);
        }
    }

    #[test]
    fn padding_speech_stop_closures_and_quiet_fricatives_are_untouched() {
        let mut source = with_gaps(&[0..12, 18..24, 36..50, 52..67, 69..80]);
        source.energy[52..67].fill(2.0);
        let original = source.f0.clone();
        connect_notes(&mut source, &[1, 2, 6, 7]);
        assert_eq!(source.f0, original);
        assert_eq!(source.durations, [5; 8]);
    }

    #[test]
    fn a_two_frame_nucleus_can_sustain_without_extending_an_ordinary_consonant() {
        let source = with_gaps(&[]);
        let alignment = Alignment(vec![4.0, 6.0]);
        let mut span = Span {
            start: 0,
            end: 160 * HOP,
            offglide_samples: None,
            symbol: 'm',
            stress: 0.0,
            syllabic: false,
            aspiration: false,
        };
        assert!(alignment.warp(&[span], &source, |_| 1.0).holds.is_empty());
        span.syllabic = true;
        let warp = alignment.warp(&[span], &source, |_| 1.0);
        assert_eq!(warp.holds.len(), 1);
        assert_eq!(warp.holds[0], 4..164);
        assert_eq!(warp.destination(6.0), 164.0);
    }

    #[test]
    fn a_long_airy_release_cannot_become_the_sustain() {
        let mut source = with_gaps(&[0..8, 31..80]);
        // The breath remains audible after voicing has stopped.
        source.energy[31..55].fill(4.0);
        let span = Span {
            start: 0,
            end: 200 * HOP,
            offglide_samples: None,
            symbol: 'O',
            stress: 1.0,
            syllabic: false,
            aspiration: false,
        };
        let alignment = Alignment(vec![8.0, 64.0]);
        let spoken = alignment.warp(&[span], &source, |_| 0.0);
        let sung = alignment.warp(&[span], &source, |_| 0.7);
        assert!(spoken.destination(31.0) < 175.0);
        assert_eq!(sung.destination(31.0), 198.0);
        assert_eq!(sung.destination(64.0), spoken.destination(64.0));
        let positions = sung.positions(source.f0.len());
        for pos in &positions[sung.holds[0].clone()] {
            assert_eq!(pos.read(&source.f0), 220.0);
        }
    }

    #[test]
    fn a_written_offglide_moves_only_the_vowel_turn_and_keeps_the_release_short() {
        let source = with_gaps(&[0..4, 20..24]);
        let alignment = Alignment(vec![4.0, 24.0]);
        for frames in [4, 24, 77] {
            let span = Span {
                start: 480,
                end: 480 + 80 * HOP,
                offglide_samples: Some(frames * HOP),
                symbol: 'W',
                stress: 1.0,
                syllabic: false,
                aspiration: false,
            };
            let warp = alignment.warp(&[span], &source, |_| 0.7);
            assert_eq!(warp.destination(4.0), 4.0);
            assert_eq!(warp.destination(12.0), 84.0 - frames as f64);
            assert!(warp.destination(20.0) >= 80.0);
            assert_eq!(warp.destination(24.0), 84.0);
            assert!(warp.holds.iter().all(|range| range.end <= 84 - frames));
            assert_eq!(warp.holds.is_empty(), frames == 77);
            assert!(warp
                .knots
                .windows(2)
                .all(|ab| ab[0].0 < ab[1].0 && ab[0].1 < ab[1].1));
        }
    }
}

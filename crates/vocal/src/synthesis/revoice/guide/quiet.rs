//! Acquisition and continuation of quiet periodic notes.

use super::{dot, refine_peak, Evidence, Front, Pitch, LOW_RATE, MAX_PITCH_HZ, PAIR, WINDOW};

const QUIET_HISTORY_HOPS: usize = 14;
const QUIET_AGREEMENT_HOPS: usize = 10;
const QUIET_MIN_HZ: f32 = 78.0;
const QUIET_BASS_MAX_HZ: f32 = 145.0;
const QUIET_CONTINUATION_MAX_HZ: f32 = 760.0;
const QUIET_ANCHOR_GAP_HOPS: u8 = 8;
const QUIET_ONSET_QUALITY: f32 = 0.89;
const QUIET_CONTINUATION_QUALITY: f32 = 0.84;
const QUIET_ONSET_HARMONICS: f32 = 0.0015;
const QUIET_CONTINUATION_HARMONICS: f32 = 0.0011;

fn has_upper_band_energy(low: &[f32], bright: &[f32], center: usize) -> bool {
    // Measure each side of the center separately, from 2 to about 12 ms.
    const GAP: usize = 12;
    const RADIUS: usize = 74;
    let band =
        |range: std::ops::Range<usize>| range.map(|i| (bright[i] - low[i]).powi(2)).sum::<f32>();
    let early = band(center - RADIUS..center - GAP);
    let late = band(center + GAP..center + RADIUS);
    let window = &bright[center - RADIUS..center + RADIUS];
    let total = dot(window, window);
    early.min(late) > 0.09 * early.max(late) && early + late > 0.06 * total
}

#[derive(Clone, Copy, Default)]
struct QuietEvidence {
    hz: f32,
    quality: f32,
    harmonics: f32,
    audible: bool,
}

fn interpolate_half_lag(score: &impl Fn(usize) -> f32, lower: usize) -> f32 {
    (3.0 * (score(lower - 2) + score(lower + 3)) - 25.0 * (score(lower - 1) + score(lower + 2))
        + 150.0 * (score(lower) + score(lower + 1)))
        / 256.0
}

fn resolve_short_period(score: &impl Fn(usize) -> f32, index: usize) -> (f32, f32) {
    // With few samples per cycle, a true peak between samples can lose
    // to its double at an integer lag. Resolve the adjacent half lags
    // with a symmetric six-point stencil before refining the maximum.
    let middle = score(index);
    let before = interpolate_half_lag(score, index - 1);
    let after = interpolate_half_lag(score, index);
    let (shift, samples) = if before > middle && before >= after {
        (-0.5, [score(index - 1), before, middle])
    } else if after > middle {
        (0.5, [middle, after, score(index + 1)])
    } else {
        (0.0, [before, middle, after])
    };
    let [left, center, right] = samples;
    let (delta, strength) = refine_peak(left, center, right);
    (shift + 0.5 * delta, strength)
}

fn quiet_candidate(evidence: &Evidence, anchor: f32) -> QuietEvidence {
    let score = |i: usize| 0.16 * evidence.low[i] + 0.84 * evidence.bright[i];
    let mut best = (0.0, QuietEvidence::default());
    let mut nearby = best;
    // Search beyond both onset limits. The first candidate also leaves
    // room for the half-lag stencil, whose earliest sample is lag 4.
    const FIRST_LAG: usize = 7;
    const LAST_LAG: usize = 82;
    const SHORT_LAG_LIMIT: usize = 16;
    for i in FIRST_LAG..=LAST_LAG {
        let [left, center, right] = [score(i - 1), score(i), score(i + 1)];
        if !(center >= 0.55 && center >= left && center > right) {
            continue;
        }
        let (offset, quality) = if i < SHORT_LAG_LIMIT {
            resolve_short_period(&score, i)
        } else {
            refine_peak(left, center, right)
        };
        let lag = i as f32 + offset;
        let hz = LOW_RATE / lag;
        let close = anchor > 0.0 && (hz / anchor - 1.0).abs() <= 0.08;
        if quality < QUIET_CONTINUATION_QUALITY || (!close && quality < QUIET_ONSET_QUALITY) {
            continue;
        }
        let merit = quality - 0.036 * (lag / 20.0).log2();
        let sample = QuietEvidence {
            hz,
            quality,
            ..QuietEvidence::default()
        };
        if quality >= QUIET_ONSET_QUALITY && merit > best.0 {
            best = (merit, sample);
        }
        if close && merit > nearby.0 {
            nearby = (merit, sample);
        }
    }
    if nearby.1.hz > 0.0 {
        nearby.1
    } else {
        best.1
    }
}

fn coherent_harmonics(samples: &[f32], window: &[f32; PAIR], hz: f32) -> f32 {
    // Use the first three harmonics as the level reference. Remove the
    // window's constant pedestal to limit leakage from a narrow tone.
    let energy = |harmonic: f32| {
        let coefficient = 2.0 * (std::f32::consts::TAU * hz * harmonic / LOW_RATE).cos();
        let (mut previous, mut before) = (0.0, 0.0);
        for (&value, &weight) in samples.iter().zip(window) {
            let next = value * (weight - 0.16) + coefficient * previous - before;
            before = previous;
            previous = next;
        }
        (previous * previous + before * before - coefficient * previous * before).max(0.0)
    };
    let first = energy(1.0);
    let second = energy(2.0);
    let third = energy(3.0);
    let total = first + second + third;
    // Also admit a missing fundamental when both upper partials are
    // unambiguous. One isolated partial cannot establish a quiet note.
    if first < 0.08 * total && second.min(third) < 0.08 * total {
        return 0.0;
    }
    let mut overtones = second + third;
    // A strong fundamental can hide its companions in the first three
    // bins. Probe H4 and H5 only when the fundamental dominates and
    // each partial is still within the useful decimated band.
    if hz >= 235.0 && first > 0.85 * total {
        const MAX_PARTIAL_HZ: f32 = 2640.0;
        for harmonic in [4.0, 5.0] {
            if harmonic * hz <= MAX_PARTIAL_HZ {
                overtones += energy(harmonic);
            }
        }
    }
    // At these pitches the half-harmonic bins are outside the window's
    // main lobe. Veto energy that is better explained by a detuned tone.
    if hz >= 235.0 && energy(1.5) + energy(2.5) > 1.65 * overtones {
        return 0.0;
    }
    // Two weak harmonics corroborate each other. A single prominent
    // overtone needs proportionally more energy to establish a source.
    (0.4 * overtones + 1.2 * second.min(third)) / (total + 1.0e-10)
}

#[derive(Default)]
pub(super) struct QuietNotes {
    evidence: [QuietEvidence; QUIET_HISTORY_HOPS],
    hz: f32,
    strength: f32,
    misses: u8,
}

impl QuietNotes {
    /// Store a quiet-note witness on the same clock as the main pitch path.
    pub(super) fn observe(
        &mut self,
        index: usize,
        front: &Front,
        evidence: &Evidence,
        local_peak: f32,
    ) {
        // Screen for a sustained candidate before measuring its harmonics.
        // The absolute floor is about -66 dBFS on the filtered input.
        let audible = local_peak > 0.00048;
        let mut sample = QuietEvidence {
            audible,
            ..QuietEvidence::default()
        };
        if audible && evidence.activity < 0.095 {
            let low = &front.low.samples()[..WINDOW];
            let bright = &front.bright.samples()[..WINDOW];
            let center = WINDOW / 2;
            if has_upper_band_energy(low, bright, center) {
                sample = quiet_candidate(evidence, self.hz);
                if sample.hz > 0.0 {
                    let start = center - PAIR / 2;
                    sample.harmonics = coherent_harmonics(
                        &bright[start..start + PAIR],
                        &front.pair_window,
                        sample.hz,
                    );
                }
                sample.audible = true;
            }
        }
        self.record(index, sample);
    }

    fn record(&mut self, index: usize, sample: QuietEvidence) {
        self.evidence[index % QUIET_HISTORY_HOPS] = sample;
    }

    pub(super) fn commit(&mut self, center: usize, seen: usize, frame: &mut Pitch) {
        let sample = self.evidence[center % QUIET_HISTORY_HOPS];
        let hz = sample.hz;
        let same_note = self.hz > 0.0 && (hz / self.hz - 1.0).abs() <= 0.08;
        let continues = same_note
            && hz <= QUIET_CONTINUATION_MAX_HZ
            && sample.quality >= QUIET_CONTINUATION_QUALITY
            && sample.harmonics >= QUIET_CONTINUATION_HARMONICS;
        // A compatible bass estimate can keep the main path's pitch
        // and confidence while the quiet path supplies source support.
        // Check the pitch range before comparing the ratio.
        let starts = !continues
            && (QUIET_MIN_HZ..=MAX_PITCH_HZ).contains(&hz)
            && (frame.hz == 0.0 || (hz < QUIET_BASS_MAX_HZ && (frame.hz / hz - 1.0).abs() <= 0.04))
            && sample.quality >= QUIET_ONSET_QUALITY
            && sample.harmonics >= QUIET_ONSET_HARMONICS
            && (seen.saturating_sub(QUIET_HISTORY_HOPS)..seen)
                .map(|i| self.evidence[i % QUIET_HISTORY_HOPS])
                .filter(|candidate| {
                    candidate.quality >= QUIET_ONSET_QUALITY
                        && candidate.harmonics >= QUIET_ONSET_HARMONICS
                        && (candidate.hz / hz - 1.0).abs() <= 0.08
                })
                .count()
                >= QUIET_AGREEMENT_HOPS;
        let compatible = frame.hz == 0.0 || (hz > 0.0 && (frame.hz / hz - 1.0).abs() <= 0.08);

        if starts || (continues && compatible) {
            self.hz = hz;
            self.misses = 0;
            self.strength = (self.strength + 0.5).min(1.0);
            if frame.hz == 0.0 {
                frame.hz = hz;
                frame.confidence = 0.81;
            }
        } else {
            self.misses = self.misses.saturating_add(1);
            // A silent gap ends source support immediately. The pitch
            // anchor can last up to 40 ms so renewed harmonic evidence
            // can resume the note without a fresh onset vote.
            self.strength = if sample.audible && compatible {
                (self.strength - 0.5).max(0.0)
            } else {
                0.0
            };
            if self.misses >= QUIET_ANCHOR_GAP_HOPS {
                self.hz = 0.0;
            }
        }
        frame.quiet_support = self.strength;
    }
}

#[cfg(test)]
mod tests {
    use super::super::{raised_cosine, LAGS};
    use super::*;

    #[test]
    fn six_point_interpolation_resolves_both_sides_of_a_short_peak() {
        for (index, peak) in [(7, 7.48_f32), (8, 7.52)] {
            let score = |lag| 0.96 - 0.08 * (lag as f32 - peak).powi(2);
            let at_half = 0.96 - 0.08 * (7.5 - peak).powi(2);
            assert!((interpolate_half_lag(&score, 7) - at_half).abs() < 1.0e-6);
            let (offset, quality) = resolve_short_period(&score, index);
            assert!((index as f32 + offset - peak).abs() < 1.0e-6);
            assert!((quality - 0.96).abs() < 1.0e-6);
        }
    }

    #[test]
    fn quiet_search_reaches_bass_lags_and_ignores_flat_silence() {
        let mut evidence = Evidence {
            low: [0.0; LAGS],
            bright: [0.0; LAGS],
            activity: 0.02,
        };
        let silence = quiet_candidate(&evidence, 80.0);
        assert_eq!(silence.hz, 0.0);
        assert_eq!(silence.quality, 0.0);

        let peak = [0.87, 0.97, 0.87];
        evidence.low[74..=76].copy_from_slice(&peak);
        evidence.bright[74..=76].copy_from_slice(&peak);
        let bass = quiet_candidate(&evidence, 0.0);
        assert_eq!(bass.hz, 80.0);
        assert!(bass.quality >= QUIET_ONSET_QUALITY);
    }

    #[test]
    fn bass_support_preserves_the_main_pitch_and_checks_both_bounds() {
        for (hz, main_hz, expected) in [
            (78.0, 80.0, 1.0),
            (77.9, 80.0, 0.0),
            (83.0, 86.0, 1.0),
            (83.0, 89.0, 0.0),
            (145.0, 145.0, 0.0),
            (0.0, 80.0, 0.0),
        ] {
            let mut quiet = QuietNotes::default();
            let main = Pitch {
                hz: main_hz,
                confidence: 0.93,
                quiet_support: 0.0,
            };
            let mut frame = main;
            for hop in 0..QUIET_HISTORY_HOPS {
                let witness = if hz > 0.0 {
                    QuietEvidence {
                        hz,
                        quality: 0.97,
                        harmonics: 0.01,
                        audible: true,
                    }
                } else {
                    QuietEvidence::default()
                };
                quiet.record(hop, witness);
                frame = main;
                quiet.commit(hop, hop + 1, &mut frame);
            }
            assert_eq!(frame.hz, main_hz);
            assert_eq!(frame.confidence, main.confidence);
            assert_eq!(
                frame.quiet_support, expected,
                "{hz} Hz against {main_hz} Hz"
            );

            let gap = QUIET_HISTORY_HOPS;
            quiet.record(gap, QuietEvidence::default());
            quiet.commit(gap, gap + 1, &mut frame);
            assert_eq!(frame.quiet_support, 0.0);
        }
    }

    #[test]
    fn higher_partial_evidence_respects_the_decimated_band() {
        let window = raised_cosine::<PAIR>();
        for (hz, partial, expected) in [
            (480.0, 4.0, true),
            (480.0, 5.0, true),
            (665.0, 4.0, false),
            (540.0, 5.0, false),
        ] {
            let samples: [f32; PAIR] = std::array::from_fn(|i| {
                let phase = std::f32::consts::TAU * hz * i as f32 / LOW_RATE;
                0.003 * (phase.sin() + 0.12 * (partial * phase).sin())
            });
            let harmonic_support = coherent_harmonics(&samples, &window, hz);
            assert_eq!(
                harmonic_support >= QUIET_ONSET_HARMONICS,
                expected,
                "harmonic {partial} at {hz} Hz has support {harmonic_support}",
            );
        }
    }

    #[test]
    fn fractional_lag_evidence_does_not_prefer_the_octave_below() {
        let mut scores = [0.0; LAGS];
        // The strongest integer bin is near twice the actual period.
        scores[8..=10].copy_from_slice(&[0.50, 0.88, 0.87]);
        scores[18..=20].copy_from_slice(&[0.84, 0.94, 0.90]);
        let evidence = Evidence {
            low: scores,
            bright: scores,
            activity: 0.02,
        };
        assert!((625.0..660.0).contains(&quiet_candidate(&evidence, 0.0).hz));
    }

    #[test]
    fn continuation_can_cross_the_onset_ceiling_and_releases_at_a_gap() {
        let mut history = QuietNotes::default();
        let mut frame = Pitch {
            hz: 0.0,
            confidence: 0.0,
            quiet_support: 0.0,
        };
        let witness = |hz| QuietEvidence {
            hz,
            quality: 0.95,
            harmonics: 0.01,
            audible: true,
        };
        for i in 0..QUIET_HISTORY_HOPS {
            frame.hz = 0.0;
            history.record(i, witness(690.0));
            history.commit(i, i + 1, &mut frame);
        }
        assert_eq!(frame.hz, 690.0);
        assert_eq!(frame.quiet_support, 1.0);

        let crossing = QUIET_HISTORY_HOPS;
        frame.hz = 0.0;
        history.record(crossing, witness(708.0));
        history.commit(crossing, crossing + 1, &mut frame);
        assert_eq!(frame.hz, 708.0);
        assert_eq!(frame.quiet_support, 1.0);

        for i in crossing + 1..=crossing + usize::from(QUIET_ANCHOR_GAP_HOPS) {
            frame.hz = 0.0;
            history.record(i, QuietEvidence::default());
            history.commit(i, i + 1, &mut frame);
            assert_eq!(frame.hz, 0.0);
            assert_eq!(frame.quiet_support, 0.0);
        }
        assert_eq!(history.hz, 0.0);
        let resumed = crossing + usize::from(QUIET_ANCHOR_GAP_HOPS) + 1;
        history.record(resumed, witness(708.0));
        history.commit(resumed, resumed + 1, &mut frame);
        assert_eq!(frame.hz, 0.0);
        assert_eq!(frame.quiet_support, 0.0);
    }

    #[test]
    fn coherent_weak_partials_discriminate_a_quiet_vowel_from_a_narrow_tone() {
        let window = raised_cosine::<PAIR>();
        let hz = 493.0;
        let tone = |i: usize| std::f32::consts::TAU * hz * i as f32 / LOW_RATE;
        let single: [f32; PAIR] = std::array::from_fn(|i| 0.002 * tone(i).sin());
        let vowel: [f32; PAIR] = std::array::from_fn(|i| {
            let phase = tone(i);
            0.002 * (phase.sin() + 0.034 * (2.0 * phase).sin() + 0.035 * (3.0 * phase).sin())
        });
        assert!(coherent_harmonics(&single, &window, hz) < QUIET_CONTINUATION_HARMONICS);
        assert!(coherent_harmonics(&vowel, &window, hz) >= QUIET_ONSET_HARMONICS);
    }

    #[test]
    fn acquired_note_needs_fresh_harmonics_to_cross_an_interruption() {
        let hz = 493.0;
        let window = raised_cosine::<PAIR>();
        let phase = |i: usize| std::f32::consts::TAU * hz * i as f32 / LOW_RATE;
        let tone: [f32; PAIR] = std::array::from_fn(|i| 0.002 * phase(i).sin());
        let vowel: [f32; PAIR] = std::array::from_fn(|i| {
            let angle = phase(i);
            0.002 * (angle.sin() + 0.034 * (2.0 * angle).sin() + 0.035 * (3.0 * angle).sin())
        });
        let witness = |signal| QuietEvidence {
            hz,
            quality: 0.97,
            harmonics: coherent_harmonics(signal, &window, hz),
            audible: true,
        };
        let undecided = || Pitch {
            hz: 0.0,
            confidence: 0.0,
            quiet_support: 0.0,
        };
        for (interruption, release_support) in
            [(witness(&tone), 0.5), (QuietEvidence::default(), 0.0)]
        {
            let mut history = QuietNotes::default();
            let commit = |history: &mut QuietNotes, hop, sample| {
                let mut pitch = undecided();
                history.record(hop, sample);
                history.commit(hop, hop + 1, &mut pitch);
                pitch
            };
            for hop in 0..QUIET_HISTORY_HOPS {
                commit(&mut history, hop, witness(&vowel));
            }
            let start = QUIET_HISTORY_HOPS;
            let held = commit(&mut history, start, witness(&vowel));
            assert_eq!(held.hz, hz);
            assert_eq!(held.quiet_support, 1.0);

            let release = commit(&mut history, start + 1, interruption);
            assert_eq!(release.hz, 0.0);
            assert_eq!(release.quiet_support, release_support);
            let unsupported = commit(&mut history, start + 2, interruption);
            assert_eq!(unsupported.hz, 0.0);
            assert_eq!(unsupported.quiet_support, 0.0);

            let resumed = commit(&mut history, start + 3, witness(&vowel));
            assert_eq!(resumed.hz, hz);
            assert_eq!(resumed.quiet_support, 0.5);
        }
    }
}

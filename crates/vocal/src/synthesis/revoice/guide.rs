//! Fixed-delay microphone pitch and voicing at 24 kHz.

use super::{AudioHop, Timing, HOP, RATE};

const DECIMATION: usize = 4;
const LOW_HOP: usize = HOP / DECIMATION;
const LOW_RATE: f32 = (RATE / DECIMATION) as f32;
const WINDOW: usize = 312;
const PAIR: usize = 136;
const LAGS: usize = 139;
const MIN_LAG: usize = 6;
// Adjacent bins cannot both be strict maxima on the right. One extra
// state represents silence.
const STATES: usize = LAGS / 2 + 1;
const MIN_PITCH_HZ: f32 = 58.0;
const MAX_PITCH_HZ: f32 = 700.0;

const FRONT_HOPS: usize = 6;
const FRAMES: usize = Timing::Standard.pitch_lookahead() + 1;
pub(super) const MAX_DELAY: usize = delay(Timing::Standard.pitch_lookahead());
const RIVAL_MIN_HZ: f32 = 145.0;
const RIVAL_CONFIDENCE: f32 = 0.80;
const RIVAL_HISTORY: usize = 29;
const QUIET_HISTORY_HOPS: usize = 14;
const QUIET_AGREEMENT_HOPS: usize = 10;
const QUIET_MIN_HZ: f32 = 116.0;
const FIR_RADIUS: usize = 51;
const BRIGHT_RADIUS: usize = 40;
const FIR: usize = 2 * FIR_RADIUS + 1;
const BRIGHT_FIR: usize = 2 * BRIGHT_RADIUS + 1;
const FILTER_LAG: usize = (FIR_RADIUS + DECIMATION) / DECIMATION;
const HISTORY_TAIL: usize = FRONT_HOPS * LOW_HOP - FILTER_LAG - (WINDOW / 2 - 1);
const HISTORY: usize = WINDOW + HISTORY_TAIL;

type Scores = [f32; LAGS];

const fn delay(lookahead: usize) -> usize {
    FRONT_HOPS + lookahead - 1
}

struct Ring<const N: usize> {
    mirrored: [[f32; N]; 2],
    next: usize,
}

impl<const N: usize> Ring<N> {
    fn new() -> Self {
        Self {
            mirrored: [[0.0; N]; 2],
            next: 0,
        }
    }

    #[inline]
    fn push(&mut self, x: f32) {
        self.mirrored[0][self.next] = x;
        self.mirrored[1][self.next] = x;
        self.next += 1;
        if self.next == N {
            self.next = 0;
        }
    }

    #[inline]
    fn samples(&self) -> &[f32] {
        &self.mirrored.as_flattened()[self.next..self.next + N]
    }
}

struct Front {
    microphone: Ring<FIR>,
    low: Ring<HISTORY>,
    bright: Ring<HISTORY>,
    low_filter: [f32; FIR],
    bright_filter: [f32; BRIGHT_FIR],
    window: [f32; WINDOW],
    pair_window: [f32; PAIR],
    window_inverse: Scores,
    until_sample: usize,
    peak: f32,
}

struct Evidence {
    low: Scores,
    bright: Scores,
    activity: f32,
}

impl Front {
    fn new() -> Self {
        // The Gaussian has amplitude 0.03 at 800 Hz. Both FIRs are
        // symmetric and share the same microphone group delay.
        let sigma =
            RATE as f32 * (-2.0_f32 * 0.03_f32.ln()).sqrt() / (std::f32::consts::TAU * 800.0);
        let mut low_filter: [f32; FIR] = std::array::from_fn(|i| {
            let x = (i as f32 - FIR_RADIUS as f32) / sigma;
            (-0.5 * x * x).exp()
        });
        normalize(&mut low_filter);
        let mut bright_filter: [f32; BRIGHT_FIR] = std::array::from_fn(|i| {
            let x = i as f32 - BRIGHT_RADIUS as f32;
            let angle = std::f32::consts::TAU * (2820.0 / RATE as f32) * x;
            let sinc = if x == 0.0 { 1.0 } else { angle.sin() / angle };
            let taper = 0.54 + 0.46 * (std::f32::consts::PI * x / BRIGHT_RADIUS as f32).cos();
            sinc * taper
        });
        normalize(&mut bright_filter);

        let window: [f32; WINDOW] = std::array::from_fn(|i| {
            (std::f32::consts::PI * i as f32 / (WINDOW - 1) as f32)
                .sin()
                .powi(2)
        });
        let energy = dot(&window, &window);
        let window_inverse =
            std::array::from_fn(|lag| energy / dot(&window[..WINDOW - lag], &window[lag..]));
        Self {
            microphone: Ring::new(),
            low: Ring::new(),
            bright: Ring::new(),
            low_filter,
            bright_filter,
            window,
            pair_window: raised_cosine(),
            window_inverse,
            until_sample: FIR_RADIUS,
            peak: 0.001,
        }
    }

    fn push(&mut self, input: &AudioHop) {
        for &sample in input {
            let x = if sample.is_finite() {
                sample.clamp(-1.0, 1.0)
            } else {
                0.0
            };
            self.microphone.push(x);
            if self.until_sample > 0 {
                self.until_sample -= 1;
                continue;
            }
            self.until_sample = DECIMATION - 1;
            let raw = self.microphone.samples();
            let low = dot(raw, &self.low_filter);
            let bright = dot(
                &raw[FIR_RADIUS - BRIGHT_RADIUS..FIR_RADIUS + BRIGHT_RADIUS + 1],
                &self.bright_filter,
            );
            self.low.push(low);
            self.bright.push(bright);
        }
    }

    fn observe(&mut self, quiet_notes: bool) -> (Evidence, f32) {
        let low = &self.low.samples()[..WINDOW];
        let bright = &self.bright.samples()[..WINDOW];
        let center = WINDOW / 2;
        let local_peak = low[center - LOW_HOP..center + LOW_HOP]
            .iter()
            .zip(&bright[center - LOW_HOP..center + LOW_HOP])
            .map(|(&lo, &hi)| lo.abs().max(0.35 * hi.abs()))
            .fold(0.0_f32, f32::max);
        self.peak = (self.peak * 0.998).max(local_peak).max(0.001);

        let evidence = Evidence {
            activity: local_peak / self.peak,
            low: self.low_correlation(low),
            bright: paired_correlation(bright, &self.pair_window),
        };
        // Look for steady upper-band energy in an otherwise quiet window.
        // The absolute peak floor is about -66 dBFS on the filtered input.
        let quiet_hz = if quiet_notes
            && evidence.activity < 0.095
            && local_peak > 0.00048
            && has_upper_band_energy(low, bright, center)
        {
            quiet_candidate(&evidence)
        } else {
            0.0
        };
        (evidence, quiet_hz)
    }

    fn low_correlation(&self, x: &[f32]) -> Scores {
        let mean = dot(x, &self.window) * (2.0 / (WINDOW - 1) as f32);
        let tapered: [f32; WINDOW] = std::array::from_fn(|i| (x[i] - mean) * self.window[i]);
        let energy = dot(&tapered, &tapered);
        let inverse = 1.0 / (energy + 1.0e-9);
        std::array::from_fn(|lag| {
            let corr =
                dot(&tapered[..WINDOW - lag], &tapered[lag..]) * self.window_inverse[lag] * inverse;
            if corr > 1.0 {
                1.0 / corr
            } else {
                corr.max(-1.0)
            }
        })
    }
}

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

fn quiet_candidate(evidence: &Evidence) -> f32 {
    let score = |i: usize| 0.16 * evidence.low[i] + 0.84 * evidence.bright[i];
    let mut pitch = 0.0;
    let mut best = 0.0;
    // Search beyond the accepted F0 range so a strong out-of-range
    // peak can win and be rejected instead of making an octave error.
    for i in 7..=53 {
        let [left, center, right] = [score(i - 1), score(i), score(i + 1)];
        if !(center >= 0.70 && center >= left && center > right) {
            continue;
        }
        let (offset, quality) = refine_peak(left, center, right);
        if quality < 0.89 {
            continue;
        }
        let lag = i as f32 + offset;
        let merit = quality - 0.036 * (lag / 20.0).log2();
        if merit > best {
            best = merit;
            pitch = LOW_RATE / lag;
        }
    }
    pitch
}

#[inline]
fn refine_peak(left: f32, center: f32, right: f32) -> (f32, f32) {
    // Interpolating the quality as well as the lag avoids favoring a
    // subharmonic that happens to line up with an integer bin.
    let offset =
        (0.5 * (left - right) / (left - 2.0 * center + right).min(-1.0e-7)).clamp(-0.5, 0.5);
    let quality = (center + 0.25 * (right - left) * offset).min(1.0);
    (offset, quality)
}

fn raised_cosine<const WIDTH: usize>() -> [f32; WIDTH] {
    std::array::from_fn(|i| {
        let phase = std::f32::consts::PI * (i as f32 + 0.5) / WIDTH as f32;
        0.16 + 0.84 * phase.sin().powi(2)
    })
}

fn paired_correlation<const WIDTH: usize>(x: &[f32], weights: &[f32; WIDTH]) -> Scores {
    let mut values = [0.0; LAGS];
    for (lag, score) in values.iter_mut().enumerate().skip(4) {
        let start = WINDOW / 2 - WIDTH / 2 - lag / 2;
        let a = &x[start..start + WIDTH];
        let b = &x[start + lag..start + lag + WIDTH];
        let mut dot = [0.0; 8];
        let mut norm = [0.0; 8];
        for i in (0..WIDTH).step_by(8) {
            for j in 0..8 {
                let u = a[i + j];
                let v = b[i + j];
                let w = weights[i + j];
                dot[j] += w * (u * v);
                norm[j] += w * (u * u + v * v);
            }
        }
        *score = 2.0 * dot.iter().sum::<f32>() / (norm.iter().sum::<f32>() + 1.0e-10);
    }
    values
}

fn normalize(values: &mut [f32]) {
    let total: f32 = values.iter().sum();
    for value in values {
        *value /= total;
    }
}

#[inline]
fn dot(a: &[f32], b: &[f32]) -> f32 {
    let b = &b[..a.len()];
    let (left, atrail) = a.as_chunks::<8>();
    let (right, btrail) = b.as_chunks::<8>();
    let mut sum = [0.0; 8];
    for (a, b) in left.iter().zip(right) {
        for i in 0..8 {
            sum[i] += a[i] * b[i];
        }
    }
    sum.into_iter().sum::<f32>() + atrail.iter().zip(btrail).map(|(a, b)| a * b).sum::<f32>()
}

#[derive(Clone, Copy, Default)]
struct Node {
    frequency: f32,
    octave: f32,
    emission: f32,
    prior: f32,
}

#[derive(Clone, Copy)]
struct Frame {
    nodes: [Node; STATES],
    len: usize,
}

impl Frame {
    const EMPTY: Self = Self {
        nodes: [Node {
            frequency: 0.0,
            octave: 0.0,
            emission: 0.0,
            prior: 0.0,
        }; STATES],
        len: 1,
    };

    fn candidates(evidence: &Evidence, track: Track) -> Self {
        // The broad filter gives the rival path a sharper view of the
        // harmonics. The low-pass path remains the primary estimate.
        let (bright_weight, octave_cost, voicing_threshold) = match track {
            Track::Primary => (0.055, 0.032, 0.465),
            Track::Bright => (0.84, 0.11, 0.50),
        };
        let scores: Scores = std::array::from_fn(|i| {
            evidence.low[i] + bright_weight * (evidence.bright[i] - evidence.low[i])
        });
        let mut frame = Self::EMPTY;
        let mut periodicity = 0.0_f32;
        let mut best = f32::NEG_INFINITY;
        for i in MIN_LAG..LAGS - 1 {
            let [a, b, c] = scores[i - 1..=i + 1].try_into().unwrap();
            if !(b >= a && b > c && b >= 0.15) {
                continue;
            }
            let (offset, quality) = refine_peak(a, b, c);
            let lag = i as f32 + offset;
            let frequency = LOW_RATE / lag;
            if !(MIN_PITCH_HZ..=MAX_PITCH_HZ).contains(&frequency) {
                continue;
            }
            let octave = (lag / 36.0).log2();
            let merit =
                quality - octave_cost * octave - 0.07 * ((13.0 - lag) / 8.0).clamp(0.0, 1.0);
            frame.nodes[frame.len] = Node {
                frequency,
                octave,
                emission: merit,
                prior: 0.0,
            };
            frame.len += 1;
            periodicity = periodicity.max(quality);
            best = best.max(merit);
        }

        // Activity is relative to a slowly decaying microphone peak.
        // Near silence must present stronger periodic evidence.
        let quiet = (1.0 - evidence.activity / 0.092).clamp(0.0, 1.0);
        let voicing = periodicity - voicing_threshold - 0.64 * quiet;
        for node in &mut frame.nodes[1..frame.len] {
            node.emission += voicing - best;
        }
        frame
    }
}

#[derive(Clone, Copy)]
enum Track {
    Primary,
    Bright,
}

struct Path<const N: usize> {
    frames: [Frame; N],
    count: usize,
}

impl<const N: usize> Path<N> {
    fn new() -> Self {
        Self {
            frames: [Frame::EMPTY; N],
            count: 0,
        }
    }

    fn advance(&mut self, evidence: &Evidence, track: Track, lookahead: usize) -> Option<Pitch> {
        let mut frame = Frame::candidates(evidence, track);
        let (pitch_motion, voicing_switch) = match track {
            Track::Primary => (0.44, 0.20),
            Track::Bright => (0.21, 0.13),
        };
        let previous = if self.count == 0 {
            &Frame::EMPTY
        } else {
            &self.frames[(self.count - 1) % N]
        };
        let mut greatest = f32::NEG_INFINITY;
        for next in &mut frame.nodes[..frame.len] {
            let prior = previous.nodes[..previous.len]
                .iter()
                .map(|last| last.prior - transition(last, next, pitch_motion, voicing_switch))
                .fold(f32::NEG_INFINITY, f32::max);
            next.prior = prior + next.emission;
            greatest = greatest.max(next.prior);
        }
        for node in &mut frame.nodes[..frame.len] {
            node.prior -= greatest;
        }
        self.frames[self.count % N] = frame;
        self.count += 1;
        if self.count <= lookahead {
            return None;
        }
        Some(self.decide(pitch_motion, voicing_switch, lookahead))
    }

    fn decide(&self, pitch_motion: f32, voicing_switch: f32, lookahead: usize) -> Pitch {
        let newest = self.count - 1;
        let selected = newest - lookahead;
        // Combine each center state's best incoming path with its best
        // continuation over the fixed lookahead. This never revises a hop.

        let mut following = [0.0_f32; STATES];
        for k in (selected..newest).rev() {
            let parents = &self.frames[k % N];
            let children = &self.frames[(k + 1) % N];
            let mut scores = [0.0; STATES];
            for (i, node) in children.nodes[..children.len].iter().enumerate() {
                scores[i] = node.emission + following[i];
            }
            for (i, a) in parents.nodes[..parents.len].iter().enumerate() {
                following[i] = children.nodes[..children.len]
                    .iter()
                    .zip(scores)
                    .map(|(b, score)| score - transition(a, b, pitch_motion, voicing_switch))
                    .fold(f32::NEG_INFINITY, f32::max);
            }
        }
        let frame = &self.frames[selected % N];
        let silent = frame.nodes[0].prior + following[0];
        let mut voiced = f32::NEG_INFINITY;
        let mut pitch = 0.0;
        for (i, node) in frame.nodes[..frame.len].iter().enumerate().skip(1) {
            let score = node.prior + following[i];
            if score > voiced {
                voiced = score;
                pitch = node.frequency;
            }
        }
        // A soft score margin between voiced and silent paths. The
        // tracker uses it as confidence in the periodic source.
        let confidence = 1.0 / (1.0 + ((silent - voiced) / 0.095).exp());
        Pitch {
            hz: if voiced > silent { pitch } else { 0.0 },
            confidence,
            quiet_note: false,
        }
    }
}

#[inline]
fn transition(a: &Node, b: &Node, pitch_motion: f32, voicing_switch: f32) -> f32 {
    match (a.frequency > 0.0, b.frequency > 0.0) {
        (false, false) => 0.0,
        (false, true) | (true, false) => voicing_switch,
        (true, true) => ((a.octave - b.octave).abs() * pitch_motion).min(0.85),
    }
}

#[derive(Clone, Copy)]
pub(super) struct Pitch {
    pub(super) hz: f32,
    pub(super) confidence: f32,
    pub(super) quiet_note: bool,
}

#[derive(Clone, Copy)]
struct Rival {
    hz: f32,
    confidence: f32,
    activity: f32,
}

struct QuietHistory([f32; QUIET_HISTORY_HOPS]);

impl QuietHistory {
    fn record(&mut self, index: usize, hz: f32) {
        self.0[index % QUIET_HISTORY_HOPS] = hz;
    }

    fn confirmed(&self, center: usize, seen: usize) -> Option<Pitch> {
        let hz = self.0[center % QUIET_HISTORY_HOPS];
        if !(QUIET_MIN_HZ..=MAX_PITCH_HZ).contains(&hz) {
            return None;
        }
        // Include only observations already consumed by the guide. The
        // center keeps the same lookahead in either timing mode.
        let agreeing = (seen.saturating_sub(QUIET_HISTORY_HOPS)..seen)
            .map(|i| self.0[i % QUIET_HISTORY_HOPS])
            .filter(|candidate| (*candidate / hz - 1.0).abs() <= 0.08)
            .count();
        (agreeing >= QUIET_AGREEMENT_HOPS).then_some(Pitch {
            hz,
            confidence: 0.81,
            quiet_note: true,
        })
    }
}

pub(super) struct Guide {
    front: Front,
    primary: Path<FRAMES>,
    bright: Path<1>,
    rivals: [Rival; RIVAL_HISTORY],
    rivals_seen: usize,
    accepted: usize,
    lookahead: usize,
    quiet_notes: Option<QuietHistory>,
}

impl Guide {
    pub(super) fn new(timing: Timing, quiet_notes: bool) -> Self {
        Self {
            front: Front::new(),
            primary: Path::new(),
            bright: Path::new(),
            rivals: [Rival {
                hz: 0.0,
                confidence: 0.0,
                activity: 0.0,
            }; RIVAL_HISTORY],
            rivals_seen: 0,
            accepted: 0,
            lookahead: timing.pitch_lookahead(),
            quiet_notes: quiet_notes.then_some(QuietHistory([0.0; QUIET_HISTORY_HOPS])),
        }
    }

    pub(super) fn delay(&self) -> usize {
        delay(self.lookahead)
    }

    /// Accept one microphone hop and emit the next committed estimate once
    /// both the observation window and the chosen path lookahead are ready.
    pub(super) fn push(&mut self, input: &AudioHop) -> Option<Pitch> {
        self.front.push(input);
        self.accepted += 1;
        if self.accepted < FRONT_HOPS {
            return None;
        }
        let (evidence, quiet_hz) = self.front.observe(self.quiet_notes.is_some());
        let pitch = self.bright.advance(&evidence, Track::Bright, 0).unwrap();
        self.rivals[self.rivals_seen % self.rivals.len()] = Rival {
            hz: pitch.hz,
            confidence: pitch.confidence,
            activity: evidence.activity,
        };
        if let Some(history) = &mut self.quiet_notes {
            history.record(self.rivals_seen, quiet_hz);
        }
        self.rivals_seen += 1;
        let mut frame = self
            .primary
            .advance(&evidence, Track::Primary, self.lookahead)?;
        let center = self.rivals_seen - 1 - self.lookahead;
        let Rival {
            hz: rival_hz,
            confidence: rival_confidence,
            activity,
        } = self.rivals[center % self.rivals.len()];

        // Allow a well-supported upper pitch to correct a subharmonic.
        // Require agreement over a longer stretch when the center is quiet.
        if rival_hz >= RIVAL_MIN_HZ && rival_confidence >= RIVAL_CONFIDENCE && frame.hz > 0.0 {
            let ratio = rival_hz / frame.hz;
            let harmonic = ratio.round();
            if (2.0..=4.0).contains(&harmonic) && (ratio / harmonic - 1.0).abs() < 0.085 {
                let mut active = 0;
                let mut low = f32::INFINITY;
                let mut high = 0.0_f32;
                let quiet = (1.0 - activity / 0.62).clamp(0.0, 1.0);
                let span = (9.0 + 18.0 * quiet)
                    .round()
                    .clamp(9.0, RIVAL_HISTORY as f32) as usize;
                for i in self.rivals_seen.saturating_sub(span)..self.rivals_seen {
                    let hz = self.rivals[i % self.rivals.len()].hz;
                    if hz >= RIVAL_MIN_HZ {
                        active += 1;
                        low = low.min(hz);
                        high = high.max(hz);
                    }
                }
                if active >= (7 * span).div_ceil(9) && high <= 1.17 * low {
                    frame.hz = rival_hz;
                }
            }
        }
        if frame.hz == 0.0 {
            if let Some(quiet) = self
                .quiet_notes
                .as_ref()
                .and_then(|history| history.confirmed(center, self.rivals_seen))
            {
                return Some(quiet);
            }
        }
        Some(frame)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pitch_and_silence_commit_after_the_same_fixed_delay() {
        for (timing, expected_delay) in [(Timing::Standard, 9), (Timing::Responsive, 7)] {
            for frequency in [0.0, 98.0, 243.0] {
                let mut guide = Guide::new(timing, true);
                assert_eq!(guide.delay(), expected_delay);
                for hop in 0..64 {
                    let input = std::array::from_fn(|i| {
                        let phase = std::f32::consts::TAU * frequency * (hop * HOP + i) as f32
                            / RATE as f32;
                        0.12 * (phase.sin() + 0.18 * (2.0 * phase).sin())
                    });
                    let result = guide.push(&input);
                    assert_eq!(result.is_some(), hop >= expected_delay);
                    if hop >= expected_delay + 15 {
                        let pitch = result.unwrap();
                        assert!(!pitch.quiet_note);
                        if frequency == 0.0 {
                            assert_eq!(pitch.hz, 0.0);
                            assert_eq!(pitch.confidence, 0.0);
                        } else {
                            assert!((pitch.hz - frequency).abs() < 1.5);
                            assert!(pitch.confidence > 0.90);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn quiet_notes_recover_a_masked_vowel_and_ignore_quiet_hum() {
        const VOWEL_HZ: f32 = 343.0;
        let vowel = |time: f32| {
            let phase = std::f32::consts::TAU * VOWEL_HZ * time;
            phase.sin() + 0.35 * (2.0 * phase).sin() + 0.24 * (3.0 * phase).sin()
        };
        let hum = |time: f32| {
            let phase = std::f32::consts::TAU * 60.0 * time;
            phase.sin() + 0.17 * (2.0 * phase).sin()
        };
        for timing in [Timing::Standard, Timing::Responsive] {
            let mut stock = Guide::new(timing, false);
            let mut quiet = Guide::new(timing, true);
            let mut quiet_hum = Guide::new(timing, true);
            let delay = stock.delay();
            assert_eq!(quiet.delay(), delay);
            for hop in 0..200 {
                let input = |tail: fn(f32) -> f32| {
                    std::array::from_fn(|i| {
                        let time = (hop * HOP + i) as f32 / RATE as f32;
                        match hop {
                            0..=45 => 0.38 * vowel(time),
                            61..=145 => 0.002 * tail(time),
                            _ => 0.0,
                        }
                    })
                };
                let plain = stock.push(&input(vowel));
                let recovered = quiet.push(&input(vowel));
                let noise = quiet_hum.push(&input(hum));
                assert_eq!(plain.is_some(), recovered.is_some());
                if (90 + delay..=130 + delay).contains(&hop) {
                    assert_eq!(plain.unwrap().hz, 0.0);
                    let note = recovered.unwrap();
                    assert!(note.quiet_note);
                    assert!((note.hz - VOWEL_HZ).abs() < 2.0);
                    assert_eq!(noise.unwrap().hz, 0.0);
                }
                if hop > 170 + delay {
                    assert_eq!(recovered.unwrap().hz, 0.0);
                }
            }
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
        assert!((625.0..660.0).contains(&quiet_candidate(&evidence)));
    }

    #[test]
    fn first_microphone_sample_sits_at_the_first_decision_center() {
        let mut front = Front::new();
        let mut first = [0.0; HOP];
        first[0] = 1.0;
        front.push(&first);
        for _ in 1..FRONT_HOPS {
            front.push(&[0.0; HOP]);
        }
        assert_eq!(
            front.low.samples()[WINDOW / 2],
            front.low_filter[FIR_RADIUS]
        );
        assert_eq!(
            front.bright.samples()[WINDOW / 2],
            front.bright_filter[BRIGHT_RADIUS]
        );
    }
}

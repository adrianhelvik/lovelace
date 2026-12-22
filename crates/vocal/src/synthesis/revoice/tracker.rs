//! Track voiced and turbulent postures from fixed-delay microphone analysis.

use std::{array, sync::Arc};

use super::{
    bank::{
        self, shape, Analysis, Aspiration, Bank, Energy, Rumble, ADDUCTION, FRAME, JET_POSITION,
        JET_RELEASE, JET_SECTION, JET_STRENGTH, NOISE, ORAL, PRESSURE, VELUM, VOWELS,
    },
    controls::{Row, FOLD_GAIN, JET_GAIN, PITCH},
    guide::{Guide, Pitch, MAX_DELAY as MAX_GUIDE_DELAY},
    AudioHop, Timing, HOP, RATE,
};

const PATH_DELAY: usize = 3;
const SMOOTHING: usize = 3;
const SMOOTHING_DELAY: usize = SMOOTHING / 2;
pub(super) const HISTORY: usize = delay(MAX_GUIDE_DELAY) + 1;
const RMS_WINDOW: usize = 20 * RATE / 1000;
const START_PITCH_HZ: f64 = 155.0;

const fn delay(guide_delay: usize) -> usize {
    guide_delay + PATH_DELAY + SMOOTHING_DELAY
}

fn ease(x: f64, a: f64, b: f64) -> f64 {
    let t = ((x - a) / (b - a)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}

fn log_areas(mut row: Row) -> Row {
    for area in &mut row[..ORAL] {
        *area = area.ln();
    }
    row
}

fn blend(a: Row, b: Row, amount: f64) -> Row {
    array::from_fn(|i| a[i] + amount as f32 * (b[i] - a[i]))
}

fn aspiration_weight(db: f64, best_jet: f64, best_aspirated: f64) -> f64 {
    // Leave room noise alone. Require a clear improvement in spectral
    // shape over the best existing jet or diffuse neutral posture.
    ease(db, -60., -43.) * ease(best_jet - best_aspirated, 1.8, 11.)
}

fn minimum(cost: &[f64]) -> f64 {
    cost.iter().copied().fold(f64::INFINITY, f64::min)
}

struct Cost {
    observed: Energy,
    weights: Energy,
    total: f64,
}

impl Cost {
    fn new(observed: Energy, centers: &Energy, tonal: bool) -> Self {
        let weights = array::from_fn(|i| {
            let importance = if tonal {
                if (350.0..=4000.).contains(&centers[i]) {
                    1.
                } else {
                    0.64
                }
            } else if centers[i] > 1200. {
                1.
            } else {
                0.65
            };
            ((observed[i] + 52.) / 36.).clamp(0.12, 1.) * importance
        });
        let total = weights.iter().sum();
        Self {
            observed,
            weights,
            total,
        }
    }

    fn distance(&self, power: Energy) -> f64 {
        self.distance_to_shape(&shape(power))
    }

    fn distance_to_shape(&self, predicted: &Energy) -> f64 {
        // Discount the best overall level offset. Limit the influence of
        // individual spectral bands far from the predicted shape.
        let delta: Energy = array::from_fn(|i| self.observed[i] - predicted[i]);
        let mean = delta
            .iter()
            .zip(&self.weights)
            .map(|(d, w)| d * w)
            .sum::<f64>()
            / self.total;
        delta
            .into_iter()
            .zip(self.weights)
            .map(|(d, w)| {
                let err = (d - mean).abs();
                w * err * err.min(20.)
            })
            .sum::<f64>()
            / self.total
    }
}

struct Path<const N: usize> {
    transition: Box<[[f64; N]]>,
    cost: [f64; N],
    parent: [[u8; N]; PATH_DELAY],
}

impl<const N: usize> Path<N> {
    fn new(states: &[Row; N], inertia: f64) -> Self {
        assert!(u8::try_from(N - 1).is_ok());
        // Changing state costs the RMS difference of log radii plus a
        // separate cost for changing the radius of the nasal port.
        let transition = states
            .iter()
            .enumerate()
            .map(|(j, b)| {
                array::from_fn(|i| {
                    if i == j {
                        return 0.;
                    }
                    let a = &states[i];
                    let displacement = a[..ORAL]
                        .iter()
                        .zip(&b[..ORAL])
                        .map(|(&p, &q)| {
                            (0.5 * (f64::from(p.max(0.04)) / f64::from(q.max(0.04))).ln()).powi(2)
                        })
                        .sum::<f64>();
                    let nasal = (a[VELUM].sqrt() - b[VELUM].sqrt()).abs();
                    inertia * (displacement / ORAL as f64).sqrt()
                        + (8. / 12.) * f64::from(nasal)
                        + 1.8
                })
            })
            .collect();
        Self {
            transition,
            cost: [0.; N],
            parent: [[0; N]; PATH_DELAY],
        }
    }

    fn advance(&mut self, n: usize, mut costs: [f64; N]) -> Option<usize> {
        if n > 0 {
            let links = &mut self.parent[n % PATH_DELAY];
            for (j, cost) in costs.iter_mut().enumerate() {
                let mut minimum = f64::INFINITY;
                for (i, edge) in self.transition[j].iter().enumerate() {
                    let trial = self.cost[i] + edge;
                    if trial < minimum {
                        minimum = trial;
                        links[j] = i as u8;
                    }
                }
                *cost += minimum;
            }
        }
        let mut best = 0;
        for i in 1..N {
            if costs[i] < costs[best] {
                best = i;
            }
        }
        self.cost = costs.map(|x| x - costs[best]);
        let done = n.checked_sub(PATH_DELAY)?;
        for hop in (done + 1..=n).rev() {
            best = self.parent[hop % PATH_DELAY][best] as usize;
        }
        Some(best)
    }
}

#[derive(Clone, Copy)]
struct Observation {
    tracked_hz: f64,
    confidence: f64,
    voiced: bool,
    quiet_support: f32,
    aspiration: f64,
    db: f64,
    active: f64,
    rms: f64,
    vowel_level: [f64; VOWELS],
}

impl Observation {
    const EMPTY: Self = Self {
        tracked_hz: START_PITCH_HZ,
        confidence: 0.,
        voiced: false,
        quiet_support: 0.0,
        aspiration: 0.,
        db: -90.,
        active: 0.,
        rms: -120.,
        vowel_level: [0.; VOWELS],
    };
}

#[derive(Clone, Copy)]
struct Selection {
    row: Row,
    correction_db: f64,
}

impl Selection {
    const EMPTY: Self = Self {
        row: [0.; 39],
        correction_db: 0.,
    };
}

pub(super) struct Tracker {
    bank: Arc<Bank>,
    aspiration: Option<Arc<Aspiration>>,
    analysis: Analysis,
    guide: Guide,
    filter: Rumble,
    audio: [AudioHop; HISTORY],
    power: [[f64; HOP]; HISTORY],
    oral: Path<VOWELS>,
    jet: Path<NOISE>,
    observations: [Observation; HISTORY],
    chosen: [Selection; SMOOTHING],
    pitch: f64,
    strong_pitch: Option<f64>,
    pushed: usize,
}

pub(super) struct Estimate {
    pub(super) index: usize,
    pub(super) row: Row,
    pub(super) audio: AudioHop,
}

impl Tracker {
    pub(super) fn new(
        bank: Arc<Bank>,
        aspiration: Option<Arc<Aspiration>>,
        timing: Timing,
        quiet_notes: bool,
    ) -> Self {
        Self {
            oral: Path::new(&bank.vowels, 12.),
            jet: Path::new(&bank.noise, 18.),
            bank,
            aspiration,
            analysis: Analysis::new(),
            guide: Guide::new(timing, quiet_notes),
            filter: Rumble::default(),
            audio: [[0.; HOP]; HISTORY],
            power: [[0.; HOP]; HISTORY],
            observations: [Observation::EMPTY; HISTORY],
            chosen: [Selection::EMPTY; SMOOTHING],
            pitch: START_PITCH_HZ,
            strong_pitch: None,
            pushed: 0,
        }
    }

    /// Elapsed input hops before the first smoothed posture is ready.
    pub(super) fn delay(&self) -> usize {
        delay(self.guide.delay())
    }

    fn sample(&self, i: usize) -> f32 {
        self.audio[i / HOP % HISTORY][i % HOP]
    }

    pub(super) fn push(&mut self, input: AudioHop) -> Option<Estimate> {
        let i = self.pushed;
        self.audio[i % HISTORY] = input;
        self.power[i % HISTORY] = input.map(|v| self.filter.power(v));
        self.pushed += 1;
        let Pitch {
            hz,
            confidence,
            quiet_support,
        } = self.guide.push(&input)?;
        let guide_delay = self.guide.delay();
        let n = i - guide_delay;
        let center = super::local_sample(n, HISTORY);
        // Center the spectrum on the guide's sample clock. Extend the
        // first sample to the left while the stream is starting.
        let grain: [f32; FRAME] =
            array::from_fn(|k| self.sample((center + k).saturating_sub(FRAME / 2)));
        let energy = self.analysis.measure(&grain);
        let end = center + (guide_delay + 1) * HOP;
        let db = bank::level(center, end, 3.5, |j| self.power[j / HOP % HISTORY][j % HOP]);
        let total = grain[FRAME / 2 - RMS_WINDOW / 2..FRAME / 2 + RMS_WINDOW / 2]
            .iter()
            .map(|x| f64::from(*x).powi(2))
            .sum::<f64>();
        let rms = 20. * ((total / RMS_WINDOW as f64).sqrt() + 1e-6).log10();
        let active = ease(db, -61., -38.);
        if hz > 0. {
            self.pitch = f64::from(hz);
            if confidence > 0.30 {
                self.strong_pitch = Some(self.pitch);
            }
        }
        let low = energy
            .iter()
            .zip(&self.analysis.centers)
            .filter(|(_, f)| **f < 720.)
            .map(|(&v, _)| v)
            .sum::<f64>();
        let voiced = confidence > 0.46
            || (confidence > 0.23 && low > 0.6 * energy.iter().sum::<f64>() && active > 0.22);
        let observed = shape(energy);
        let tonal = Cost::new(observed, &self.analysis.centers, true);
        let noise = Cost::new(observed, &self.analysis.centers, false);
        let jet_cost = array::from_fn(|k| {
            noise.distance(self.bank.turbulence[k].energy) * if voiced { 0.05 } else { 1. }
        });
        let aspirated = self
            .aspiration
            .as_ref()
            .filter(|_| !voiced && db > -60.)
            .map(|atlas| {
                let costs = atlas
                    .each_ref()
                    .map(|m| noise.distance_to_shape(&m.spectrum));
                let weight = aspiration_weight(db, minimum(&jet_cost), minimum(&costs));
                (costs, weight)
            });
        let mut levels = [0.; VOWELS];
        let mix = self.bank.interpolate(self.pitch);
        let oral_cost = array::from_fn(|k| {
            let prediction = mix(k);
            levels[k] = prediction.db;
            let cost = tonal.distance(prediction.energy) * if voiced { 1. } else { 0.04 };
            match &aspirated {
                Some((costs, weight)) => cost + weight * costs[k],
                None => cost,
            }
        });
        self.observations[n % HISTORY] = Observation {
            tracked_hz: self.strong_pitch.unwrap_or(self.pitch),
            confidence: f64::from(confidence),
            voiced,
            quiet_support,
            aspiration: aspirated.map_or(0., |(_, weight)| weight),
            db,
            active,
            rms,
            vowel_level: levels,
        };
        let oral = self.oral.advance(n, oral_cost);
        let jet = self.jet.advance(n, jet_cost);
        let done = n.checked_sub(PATH_DELAY)?;
        self.chosen[done % SMOOTHING] = self.mix(done, oral?, jet?);
        let index = done.checked_sub(SMOOTHING_DELAY)?;
        Some(self.command(index))
    }

    fn mix(&self, index: usize, vowel: usize, noise: usize) -> Selection {
        let obs = self.observations[index % HISTORY];
        let previous = index.saturating_sub(1);
        let voice = |hop: usize| f64::from(self.observations[hop % HISTORY].voiced);
        let amount = (voice(previous) + 2. * voice(index) + voice(index + 1)) / 4.;
        let aspiration = |hop: usize| self.observations[hop % HISTORY].aspiration;
        let breath = (aspiration(previous) + 2. * aspiration(index) + aspiration(index + 1)) / 4.;
        let jet = self.bank.noise[noise];
        let jet_db = self.bank.turbulence[noise].db;
        let (unvoiced, unvoiced_db) = match &self.aspiration {
            Some(atlas) if breath > 0. => (
                blend(
                    log_areas(jet),
                    log_areas(self.bank.aspirated_row(vowel)),
                    breath,
                ),
                jet_db + breath * (atlas[vowel].db - jet_db),
            ),
            _ => (log_areas(jet), jet_db),
        };
        let mut row = blend(unvoiced, log_areas(self.bank.vowels[vowel]), amount);
        row[PRESSURE] *= obs.active as f32;
        row[JET_STRENGTH] *= obs.active as f32;
        // Preserve the noisy path's obstacle location and discrete section.
        row[JET_POSITION] = jet[JET_POSITION];
        row[JET_SECTION] = jet[JET_SECTION];
        row[JET_RELEASE] = 0.;
        let expected = amount * obs.vowel_level[vowel] + (1. - amount) * unvoiced_db;
        Selection {
            row,
            correction_db: (obs.db - expected).clamp(-36., 22.),
        }
    }

    fn command(&self, index: usize) -> Estimate {
        let obs = self.observations[index % HISTORY];
        let prev = self.chosen[index.saturating_sub(1) % SMOOTHING];
        let here = self.chosen[index % SMOOTHING];
        let next = self.chosen[(index + 1) % SMOOTHING];
        let mut row = here.row;
        for (i, area) in row[..ORAL].iter_mut().enumerate() {
            *area = ((prev.row[i] + 2. * *area + next.row[i]) * 0.25).exp();
        }
        let adjustment = (prev.correction_db + 2. * here.correction_db + next.correction_db) / 4.;
        let gain = obs.active * 10_f64.powf(adjustment / 20.);
        row[FOLD_GAIN] *= gain as f32;
        row[JET_GAIN] *= gain as f32;
        // A periodic source still needs enough pressure and contact to
        // start. Use measured activity and pitch confidence as drive
        // and contact cues, with a ceiling on contact when uncertain.
        let drive = ease(obs.rms, -60., -37.);
        row[PITCH] = obs.tracked_hz as f32;
        let confidence = obs.confidence;
        let pressure = drive * (366. + 411. * confidence);
        let adduction = drive * 0.86 * ease(confidence, 0.30, 0.86);
        let maximum = 0.61 + 0.40 * ease(confidence, 0.09, 0.72);
        row[PRESSURE] = row[PRESSURE].max(pressure as f32).min(1950.);
        row[ADDUCTION] = row[ADDUCTION].max(adduction as f32).min(maximum as f32);
        row[FOLD_GAIN] = row[FOLD_GAIN]
            .max((0.006 + drive * confidence * 0.32) as f32)
            .min(24.);
        row[JET_GAIN] = row[JET_GAIN].max((0.006 + drive * 0.22) as f32).min(24.);
        if obs.quiet_support > 0.0 {
            // Track the measured level with gain while smoothly supplying
            // the pressure and contact needed for a quiet oscillation.
            let support = ease(obs.rms, -76., -59.) as f32;
            row[PRESSURE] = row[PRESSURE].max(560. * support * obs.quiet_support);
            row[ADDUCTION] = row[ADDUCTION].max(0.77 * support * obs.quiet_support);
            let quiet_gain = (0.66 * 10_f64.powf(adjustment / 20.) as f32 * support).max(0.006);
            row[FOLD_GAIN] =
                (1.0 - obs.quiet_support) * row[FOLD_GAIN] + obs.quiet_support * quiet_gain;
        }
        Estimate {
            index,
            row,
            audio: self.audio[index % HISTORY],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aspiration_requires_activity_and_a_better_fit() {
        assert_eq!(aspiration_weight(-62., 30., 9.), 0.);
        assert_eq!(aspiration_weight(-38., 7., 6.), 0.);
        assert_eq!(aspiration_weight(-38., 5., 11.), 0.);
        assert_eq!(aspiration_weight(-38., 24., 9.), 1.);
        let partial = aspiration_weight(-53., 15., 9.);
        assert!(partial > 0. && partial < 1.);
    }

    #[test]
    fn unvoiced_transition_blends_the_sources_without_moving_the_jet() {
        let bank = Arc::new(Bank::test_postures());
        let atlas = Arc::new(array::from_fn(|_| bank::AspiratedMeasurement {
            spectrum: shape(bank.turbulence[0].energy),
            db: -36.,
        }));
        let mut tracker = Tracker::new(Arc::clone(&bank), Some(atlas), Timing::Standard, false);
        // One fully aspirated center frame and two jet frames give a half mix.
        tracker.observations[1] = Observation {
            aspiration: 1.,
            active: 1.,
            db: -30.,
            ..Observation::EMPTY
        };
        let noise = 0;
        let vowel = VOWELS - 1;
        let jet = bank.noise[noise];
        let mix = tracker.mix(1, vowel, noise);
        assert_eq!(mix.row[VELUM], bank.vowels[vowel][VELUM] * 0.5);
        assert_eq!(mix.row[JET_STRENGTH], jet[JET_STRENGTH] * 0.5);
        assert_eq!(mix.row[JET_POSITION], jet[JET_POSITION]);
        assert_eq!(mix.row[JET_SECTION], jet[JET_SECTION]);
        assert_eq!(mix.correction_db, 0.);
    }

    #[test]
    fn command_clock_preserves_the_aligned_audio_through_ring_wrap() {
        let bank = Arc::new(Bank::test_postures());
        let input = |hop: usize| {
            array::from_fn(|i| {
                let time = (hop * HOP + i) as f32 / RATE as f32;
                0.14 * (std::f32::consts::TAU * 207.0 * time).sin()
            })
        };
        for (timing, milliseconds) in [(Timing::Standard, 65), (Timing::Responsive, 55)] {
            let mut tracker = Tracker::new(Arc::clone(&bank), None, timing, false);
            let delay = tracker.delay();
            assert_eq!(delay * HOP, milliseconds * RATE / 1000);
            for hop in 0..5 * HISTORY {
                let output = tracker.push(input(hop));
                if hop < delay {
                    assert!(output.is_none());
                    continue;
                }
                let output = output.expect("one gesture per hop after startup");
                assert_eq!(output.index, hop - delay);
                assert_eq!(output.audio, input(output.index));
                assert!(output.row.iter().all(|x| x.is_finite()));
                if output.index >= 20 {
                    assert!((output.row[PITCH] - 207.0).abs() < 2.0);
                }
            }
        }
    }

    #[test]
    fn path_backtracks_by_its_declared_lookahead() {
        let mut rows = [[0.0; 39]; 2];
        rows[0][..ORAL].fill(100.0);
        rows[1][..ORAL].fill(180.0);
        let mut path = Path::new(&rows, 12.0);
        for n in 0_usize..18 {
            let costs = if n < 6 { [0.0, 30.0] } else { [30.0, 0.0] };
            let expected = n
                .checked_sub(PATH_DELAY)
                .map(|index| usize::from(index >= 6));
            assert_eq!(path.advance(n, costs), expected);
        }
    }
}

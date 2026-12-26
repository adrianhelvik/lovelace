//! Two instruments share a score and a model of articulation. Each phone
//! describes a moving constriction.
//! Glottal flow excites the oral and nasal cavities. The jet at a constriction
//! radiates separately, so a silent glottis can still produce a crisp /s/.
//!
//! See Klatt (1980, 10.1121/1.383940) for the source and filter paths.

mod articulation;
mod consonants;
mod glottis;
mod physical;
pub(super) mod reflex;
mod resonance;
mod vowels;

use super::{
    performance::Controls, timing::Span, MotionRenderOptions, PhysicalFrame, Plan, Voice, Vowel,
    SAMPLE_RATE,
};
use articulation::{Articulation, Sound};
use consonants::Turbulence;
use glottis::{Aspiration, Glottis};
pub use physical::{
    physical_tract_impulse, PhysicalControlError, PhysicalControls, PhysicalJet, PhysicalJetTarget,
    PhysicalProbe, PhysicalTractRadiation, PhysicalTractResponse, PhysicalTractSensitivity,
    PhysicalVoice, PhysicalWaveguideControls, PressurePreparation, PHYSICAL_TRACT_SAMPLE_RATE,
    PHYSICAL_WAVEGUIDE_SECTIONS,
};
use resonance::Cavities;
pub(super) use resonance::{resonance, Resonator};

const RATE: f32 = SAMPLE_RATE as f32;
const FORMANTS: usize = 5;

fn mix(a: f32, b: f32, weight: f32) -> f32 {
    a + (b - a) * weight
}

fn smooth(value: f32) -> f32 {
    let x = value.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// A time inside a phone. The final output sample has zero time remaining.
#[derive(Clone, Copy)]
struct Time {
    elapsed: f32,
    remaining: f32,
}

impl Time {
    fn progress(self) -> f32 {
        self.elapsed / (self.elapsed + self.remaining + 1.0 / RATE)
    }
}

#[derive(Clone, Copy)]
struct Noise(u32);

impl Default for Noise {
    fn default() -> Self {
        Self(0xe7d5_38bb)
    }
}

impl Noise {
    fn sample(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0 as i32 as f32 / i32::MAX as f32
    }
}

/// The performance clock and the constriction noise are common to both
/// instruments. Prepare the spatial targets once per phone.
trait Instrument {
    type Gesture;
    /// Exact number of `noise.sample()` draws performed by `radiate` per
    /// sample, if constant and independent of state. Enables bit-exact
    /// parallel rendering of phrases separated by rests when lungs are
    /// unlimited.
    const PARALLEL_NOISE_DRAWS: Option<usize> = None;
    /// Whether this instrument reads `Sound::tract` (formants/bandwidths/nasal).
    const NEEDS_TRACT: bool = true;

    fn new(voice: &Voice) -> Self;
    fn gesture(plan: &Plan, index: usize, phone: &Articulation) -> Self::Gesture;

    fn rest(&mut self, voice: &Voice, _seconds: f32)
    where
        Self: Sized,
    {
        *self = Self::new(voice);
    }

    /// Fraction of the consonant jet radiated from a constriction.
    fn jet_gain(&self, _gesture: &Self::Gesture) -> f32 {
        1.0
    }

    fn radiate(
        &mut self,
        gesture: &Self::Gesture,
        time: Time,
        sound: &Sound,
        tone: &Tone,
        noise: &mut Noise,
    ) -> f32;
}

#[derive(Default)]
struct Formants {
    glottis: Glottis,
    cavities: Cavities,
    aspiration: Aspiration,
}

impl Instrument for Formants {
    type Gesture = f32;

    fn new(_: &Voice) -> Self {
        Self::default()
    }

    fn gesture(plan: &Plan, index: usize, _: &Articulation) -> f32 {
        plan.spans[index].stress
    }

    fn radiate(
        &mut self,
        stress: &f32,
        _: Time,
        sound: &Sound,
        tone: &Tone,
        noise: &mut Noise,
    ) -> f32 {
        let source = self.glottis.excite(sound, tone, *stress, noise);
        let resonant = self.cavities.radiate(source, sound, tone);
        0.70 * resonant + self.aspiration.radiate(sound, tone, noise.sample())
    }
}

pub(super) fn render(plan: &Plan, voice: &Voice) -> Vec<f32> {
    let noise = Noise::default();
    if voice.model == "physical" {
        perform::<physical::Physical>(plan, voice, None, noise, 1.0)
    } else {
        perform::<Formants>(plan, voice, None, noise, 1.0)
    }
}

pub(super) fn render_motion(
    plan: &Plan,
    voice: &Voice,
    frames: &[PhysicalFrame],
    options: MotionRenderOptions,
) -> Vec<f32> {
    let noise = options
        .seed
        .map_or_else(Noise::default, |seed| Noise(seed.get()));
    perform::<physical::Physical>(plan, voice, Some(frames), noise, options.motor_noise)
}

fn perform<I: Instrument>(
    plan: &Plan,
    voice: &Voice,
    frames: Option<&[PhysicalFrame]>,
    mut noise: Noise,
    motor_noise: f32,
) -> Vec<f32> {
    let mut waveform = vec![0.0; plan.samples];
    let scale = voice.tract_scale();
    let airflow = voice.physical_larynx().relative_flow();
    let velum = voice.anatomy.unwrap_or_default().velum;

    // Split spans into independent non-rest phrase groups. When the instrument
    // resets cleanly across rests (no finite lung budget) and consumes a fixed
    // number of PRNG draws per sample, pre-advancing `(Motion, Noise)` lets all
    // phrases render concurrently across CPU cores with bit-identical output.
    if let Some(radiate_draws) = I::PARALLEL_NOISE_DRAWS.filter(|_| voice.lungs.is_none()) {
        let mut groups: Vec<std::ops::Range<usize>> = Vec::new();
        let mut g_start = 0;
        for (i, span) in plan.spans.iter().enumerate() {
            if span.symbol == ' ' {
                if g_start < i {
                    groups.push(g_start..i);
                }
                g_start = i + 1;
            }
        }
        if g_start < plan.spans.len() {
            groups.push(g_start..plan.spans.len());
        }
        if groups.len() >= 2 && plan.samples >= 24_000 {
            // Also split any very long phrase (>= 2.5s) at an interior unvoiced
            // obstruent/glottal span (e.g. /h/, /s/, /f/, /p/, /t/, /k/) with a
            // 333 ms acoustic preroll so long phrases don't bottleneck on 1 core.
            const LONG_PHRASE_SAMPLES: usize = 120_000;
            const PREROLL_SAMPLES: usize = 16_000;
            let mut work: Vec<(std::ops::Range<usize>, usize, usize, usize)> = Vec::new();
            for group in groups {
                let sample_start = plan.spans[group.start].start;
                let sample_end = plan.spans[group.end - 1].end;
                let total_len = sample_end - sample_start;
                let mut split_at = None;
                if total_len >= LONG_PHRASE_SAMPLES && group.len() >= 6 {
                    let mid = sample_start + total_len / 2;
                    let mut best_dist = usize::MAX;
                    for idx in (group.start + 2)..(group.end - 2) {
                        let span = &plan.spans[idx];
                        let unvoiced = matches!(
                            span.symbol,
                            'h' | 's' | 'f' | 'p' | 't' | 'k' | 'θ' | 'ʃ'
                        );
                        if unvoiced && span.end - span.start >= 2_400 {
                            let dist = span.end.abs_diff(mid);
                            if dist < best_dist
                                && span.end - sample_start >= PREROLL_SAMPLES * 2
                                && sample_end - span.end >= PREROLL_SAMPLES * 2
                            {
                                best_dist = dist;
                                split_at = Some(idx + 1);
                            }
                        }
                    }
                }
                if let Some(split_idx) = split_at {
                    let cut_sample = plan.spans[split_idx].start;
                    work.push((group.start..split_idx, sample_start, sample_start, cut_sample));
                    // Back up the second half's starting span by >= PREROLL_SAMPLES.
                    let preroll_target = cut_sample.saturating_sub(PREROLL_SAMPLES);
                    let mut pre_idx = split_idx;
                    while pre_idx > group.start && plan.spans[pre_idx - 1].start >= preroll_target {
                        pre_idx -= 1;
                    }
                    let pre_sample = plan.spans[pre_idx].start;
                    work.push((pre_idx..group.end, pre_sample, cut_sample, sample_end));
                } else {
                    work.push((group, sample_start, sample_start, sample_end));
                }
            }

            // Pre-advance `(Motion, Noise)` sequentially for each original span so
            // every worker begins at the exact bit-identical RNG & motor state.
            let mut span_states: Vec<Option<(Motion, Noise)>> = vec![None; plan.spans.len()];
            let mut motion = Motion::default();
            for (i, span) in plan.spans.iter().enumerate() {
                if span.symbol == ' ' {
                    continue;
                }
                span_states[i] = Some((motion, noise));
                let count = span.end - span.start;
                for _ in 0..count {
                    motion.advance_only(&mut noise, motor_noise);
                    for _ in 0..(radiate_draws + 1) {
                        let _ = noise.sample();
                    }
                }
            }

            let starts: Vec<_> = work
                .into_iter()
                .map(|(group, run_start, keep_start, keep_end)| {
                    let (m, n) = span_states[group.start].expect("non-rest span has state");
                    (group, run_start, keep_start, keep_end, m, n)
                })
                .collect();

            let rendered: Vec<(usize, usize, Vec<f32>)> = std::thread::scope(|s| {
                let handles: Vec<_> = starts
                    .into_iter()
                    .map(|(group, run_start, keep_start, keep_end, mut motion, mut noise)| {
                        s.spawn(move || {
                            let mut buf = vec![0.0; keep_end - run_start];
                            render_phrase_group::<I>(
                                plan,
                                voice,
                                frames,
                                group,
                                run_start,
                                &mut buf,
                                &mut motion,
                                &mut noise,
                                motor_noise,
                                scale,
                                airflow,
                                velum,
                            );
                            (keep_start, keep_start - run_start, buf)
                        })
                    })
                    .collect();
                handles
                    .into_iter()
                    .map(|h| h.join().expect("voice phrase worker panicked"))
                    .collect()
            });
            for (keep_start, skip, buf) in rendered {
                let slice = &buf[skip..];
                waveform[keep_start..keep_start + slice.len()].copy_from_slice(slice);
            }
            return waveform;
        }
    }

    let mut instrument = I::new(voice);
    let mut dc = 0.0;
    let mut motion = Motion::default();
    let mut previous = None;

    for (index, span) in plan.spans.iter().enumerate() {
        // Neither the pressure at the lips nor ringing from a preceding
        // word should reappear after an exact rest.
        if span.symbol == ' ' {
            instrument.rest(voice, (span.end - span.start) as f32 / RATE);
            dc = 0.0;
            previous = None;
            continue;
        }
        render_span::<I>(
            plan,
            voice,
            frames,
            index,
            span,
            &mut waveform[span.start..span.end],
            &mut instrument,
            &mut dc,
            &mut motion,
            &mut previous,
            &mut noise,
            motor_noise,
            scale,
            airflow,
            velum,
        );
    }
    waveform
}

#[allow(clippy::too_many_arguments)]
fn render_phrase_group<I: Instrument>(
    plan: &Plan,
    voice: &Voice,
    frames: Option<&[PhysicalFrame]>,
    group: std::ops::Range<usize>,
    sample_base: usize,
    out: &mut [f32],
    motion: &mut Motion,
    noise: &mut Noise,
    motor_noise: f32,
    scale: f32,
    airflow: f32,
    velum: f32,
) {
    let mut instrument = I::new(voice);
    let mut dc = 0.0;
    let mut previous = None;
    for index in group {
        let span = &plan.spans[index];
        let local_start = span.start - sample_base;
        let local_end = span.end - sample_base;
        render_span::<I>(
            plan,
            voice,
            frames,
            index,
            span,
            &mut out[local_start..local_end],
            &mut instrument,
            &mut dc,
            motion,
            &mut previous,
            noise,
            motor_noise,
            scale,
            airflow,
            velum,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn render_span<I: Instrument>(
    plan: &Plan,
    voice: &Voice,
    frames: Option<&[PhysicalFrame]>,
    index: usize,
    span: &Span,
    out: &mut [f32],
    instrument: &mut I,
    dc: &mut f32,
    motion: &mut Motion,
    previous: &mut Option<Sound>,
    noise: &mut Noise,
    motor_noise: f32,
    scale: f32,
    airflow: f32,
    velum: f32,
) {
    let before = index.checked_sub(1).map_or(' ', |i| plan.spans[i].symbol);
    let after = plan.spans.get(index + 1).map_or(' ', |s| s.symbol);
    let phone = Articulation::new(before, span, after, &voice.vowels);
    let gesture = I::gesture(plan, index, &phone);
    let posture = voice.profile.and_then(|profile| profile.vowel(span.symbol));
    let mut jet = Turbulence::new(&phone, scale, voice.sibilance);
    let mut controls_cursor = plan.controls_cursor(span.start);
    let inv_rate = 1.0 / RATE;
    let span_len = span.end - span.start;
    for (offset, sample) in out.iter_mut().enumerate() {
        let time = Time {
            elapsed: offset as f32 * inv_rate,
            remaining: (span_len - offset - 1) as f32 * inv_rate,
        };
        let sample_index = span.start + offset;
        let mut controls = controls_cursor.next();
        let mut direction =
            frames.and_then(|targets| PhysicalFrame::at(targets, sample_index, controls.hz));
        if let Some(frame) = &direction {
            controls.hz = frame.pitch_hz;
        }
        let mut sound = if I::NEEDS_TRACT {
            phone.at_for::<true>(time, controls.song)
        } else {
            phone.at_for::<false>(time, controls.song)
        };
        if let Some(last) = previous.as_ref() {
            if I::NEEDS_TRACT {
                sound.follow::<true>(last);
            } else {
                sound.follow::<false>(last);
            }
        }
        *previous = Some(sound);
        let effort = if I::NEEDS_TRACT {
            motion.shape::<true>(&mut sound, controls, time, noise, motor_noise)
        } else {
            motion.shape::<false>(&mut sound, controls, time, noise, motor_noise)
        };
        if let Some(posture) = &posture {
            // Let the consonantal gestures own both boundaries. The
            // fitted shape describes the nucleus, before a diphthong turns.
            let edge = smooth(time.elapsed.min(time.remaining) / 0.025);
            let glide = if span.symbol.is_ascii_uppercase() {
                sound.glide
            } else {
                0.0
            };
            let amount = edge * (1.0 - glide) * mix(0.81, 1.0, controls.song);
            let frame = direction.get_or_insert_with(|| PhysicalFrame {
                pitch_hz: controls.hz,
                ..PhysicalFrame::default()
            });
            posture.apply(frame, amount, velum);
        }
        let tone = Tone::new(controls, scale, effort, *motion, direction);
        let voice_out = instrument.radiate(&gesture, time, &sound, &tone, noise);
        let white = noise.sample();
        let consonant = jet.as_mut().map_or(0.0, |jet| {
            jet.sample(time, white)
                * airflow
                * phone.radiation(controls.song)
                * instrument.jet_gain(&gesture)
        });
        let signal = if let Some(frame) = &tone.direction {
            (voice_out + consonant * amplitude(frame.jet_db)) * amplitude(frame.gain_db)
        } else {
            voice_out + consonant
        };
        *dc += 0.007 * (signal - *dc);
        *sample = (signal - *dc) * phone.gate(time) * controls.gain;
    }
}

fn amplitude(db: f32) -> f32 {
    10.0_f32.powf(db / 20.0)
}

/// A high note can lighten the source even as the singer opens the vowel.
/// The source and the resonances must agree on the instantaneous effort.
struct Tone {
    direction: Option<PhysicalFrame>,
    hz: f32,
    scale: f32,
    effort: f32,
    motion: Motion,
    register: f32,
    tension: f32,
    density: f32,
    projection: f32,
    controls: Controls,
}

impl Tone {
    fn new(
        controls: Controls,
        scale: f32,
        effort: f32,
        motion: Motion,
        direction: Option<PhysicalFrame>,
    ) -> Self {
        let hz = controls.hz.max(32.0);
        let register = smooth((hz / (310.0 * scale) - 1.0) / 1.22);
        let density = controls.density - 0.5;
        let weight = 0.38 * register * (0.7 + 0.3 * controls.song) * (1.0 - 0.7 * controls.metal);
        let tension = (controls.tension + effort + 0.42 * controls.metal + 0.51 * density - weight)
            .clamp(-1.0, 1.0);
        // The glottal pulse and the vowel change together as the singer
        // leans into a note. A metallic mode already supplies its own ring.
        let drive = (0.94 + 0.46 * tension + density - 0.83 * controls.breath).clamp(0.0, 1.0);
        let projection = controls.support * drive * (1.0 - controls.metal);
        Self {
            direction,
            hz,
            scale,
            effort,
            motion,
            register,
            tension,
            density,
            projection,
            controls,
        }
    }
}

/// Pressure, jaw and tongue move at different rates. Low-pass noise gives
/// a repeatable performance without imposing another periodic vibrato.
#[derive(Clone, Copy, Default)]
struct Motion {
    slow: f32,
    fast: f32,
    jaw: f32,
    tongue: f32,
}

impl Motion {
    #[inline]
    fn advance_only(&mut self, noise: &mut Noise, motor_noise: f32) {
        let mut drive = || noise.sample() * motor_noise;
        self.slow += (21.0 / RATE) * (drive() - self.slow);
        self.fast += (95.0 / RATE) * (drive() - self.fast);
        self.jaw += (31.0 / RATE) * (drive() - self.jaw);
        self.tongue += (30.0 / RATE) * (drive() - self.tongue);
    }

    #[inline(always)]
    fn shape<const NEEDS_TRACT: bool>(
        &mut self,
        sound: &mut Sound,
        controls: Controls,
        time: Time,
        noise: &mut Noise,
        motor_noise: f32,
    ) -> f32 {
        // Keep consuming all four draws so acoustic noise retains its sequence.
        let mut drive = || noise.sample() * motor_noise;
        self.slow += (21.0 / RATE) * (drive() - self.slow);
        self.fast += (95.0 / RATE) * (drive() - self.fast);
        self.jaw += (31.0 / RATE) * (drive() - self.jaw);
        self.tongue += (30.0 / RATE) * (drive() - self.tongue);
        let pulse = (25.0 * self.slow + 12.0 * self.fast).clamp(-1.0, 1.0);
        let amount = mix(0.85, 0.23, controls.song) + 0.77 * controls.support;
        let pressure = (controls.gain - 1.0).clamp(-0.56, 0.56);
        let effort = 0.50 * pressure + 0.102 * amount * pulse;
        sound.voicing *= 1.0 + 0.095 * amount * pulse;
        sound.air += 0.025 * (1.0 - pulse) * amount;
        if NEEDS_TRACT && sound.vowel {
            let jaw = self.jaw * 31.0;
            let tongue = self.tongue * 26.0;
            let u = time.progress();
            let swell = smooth(u / 0.49) * smooth((1.0 - u) / 0.55);
            let held = controls.support * (1.0 - 0.94 * swell);
            let open = smooth(time.elapsed / 0.108) * smooth(time.remaining / 0.129);
            let edge = (1.0 - open) * (1.0 - controls.song);
            let f = &mut sound.tract.frequencies;
            f[0] += 63.0 * (open - 0.36)
                + 71.0 * effort
                + (11.0 * jaw + 9.0 * pulse) * amount
                + (490.0 - f[0]) * 0.17 * edge
                - 34.0 * held;
            f[1] += (37.0 * tongue + 16.0 * jaw) * amount
                + (1470.0 - f[1]) * (0.17 * edge + 0.108 * held);
            f[2] += (38.0 * tongue - 31.0 * jaw) * amount - 52.0 * held;
            f[3] += 52.0 * jaw * amount - 97.0 * effort;
            f[4] += 52.0 * tongue * amount;
        }
        effort
    }
}

/// Reference resonances in Hz for the held portion of a vowel. The neural
/// renderer uses these to locate regions of the spectrum to colour.
pub(super) fn vowel_formants(symbol: char) -> Option<[f32; 3]> {
    Some(match diphthong(symbol).0 {
        'i' => [300.0, 2250.0, 3050.0],
        'ɪ' => [420.0, 1950.0, 2580.0],
        'e' => [440.0, 2180.0, 2800.0],
        'ɛ' => [590.0, 1820.0, 2550.0],
        'æ' => [730.0, 1720.0, 2500.0],
        'a' => [790.0, 1450.0, 2500.0],
        'ɑ' => [740.0, 1100.0, 2450.0],
        'ɒ' => [590.0, 880.0, 2400.0],
        'ɔ' => [520.0, 930.0, 2470.0],
        'o' => [415.0, 830.0, 2380.0],
        'ʊ' => [430.0, 1130.0, 2400.0],
        'u' => [315.0, 850.0, 2350.0],
        'ʌ' => [640.0, 1240.0, 2410.0],
        'ə' => [490.0, 1490.0, 2480.0],
        'ɜ' => [560.0, 1520.0, 2480.0],
        'ɚ' => [490.0, 1360.0, 1640.0],
        _ => return None,
    })
}

fn diphthong(symbol: char) -> (char, char) {
    match symbol {
        'A' => ('e', 'ɪ'),
        'I' => ('a', 'ɪ'),
        'O' => ('o', 'ʊ'),
        'W' => ('a', 'ʊ'),
        'Y' => ('ɔ', 'ɪ'),
        _ => (symbol, symbol),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(super) fn phone(before: char, symbol: char, after: char, duration: f32) -> Articulation {
        let span = Span {
            start: 0,
            end: (duration * RATE).round() as usize,
            symbol,
            stress: 0.0,
            syllabic: false,
            aspiration: false,
            offglide_samples: None,
        };
        Articulation::new(before, &span, after, &[])
    }

    #[test]
    fn silencing_motor_motion_preserves_the_noise_clock() {
        let time = Time {
            elapsed: 0.1,
            remaining: 0.1,
        };
        let mut ordinary_sound = phone(' ', 'a', ' ', 0.2).at(time, 1.0);
        let mut quiet_sound = ordinary_sound;
        let mut ordinary = Motion::default();
        let mut quiet = Motion::default();
        let mut noise = Noise::default();
        let mut quiet_noise = Noise::default();
        ordinary.shape::<true>(
            &mut ordinary_sound,
            Controls::default(),
            time,
            &mut noise,
            1.0,
        );
        quiet.shape::<true>(
            &mut quiet_sound,
            Controls::default(),
            time,
            &mut quiet_noise,
            0.0,
        );
        assert_ne!(ordinary.slow, 0.0);
        assert_eq!([quiet.slow, quiet.fast, quiet.jaw, quiet.tongue], [0.0; 4]);
        assert_eq!(noise.sample(), quiet_noise.sample());
    }

    #[test]
    fn aspiration_follows_release_and_weakens_after_s() {
        let at = |before, after, elapsed| {
            let time = Time {
                elapsed,
                remaining: 0.062 - elapsed,
            };
            phone(before, 'k', after, 0.062).at(time, 0.0)
        };
        let closure = at('a', 'i', 0.009);
        assert_eq!(closure.voicing, 0.0);
        assert_eq!(closure.aspiration, 0.0);
        assert!(at('a', 'i', 0.037).aspiration > 0.5);
        assert!(at('s', 'i', 0.037).aspiration < 0.15);
        assert_eq!(at('a', 't', 0.037).aspiration, 0.0);
    }

    #[test]
    fn frication_can_accompany_voicing() {
        let time = Time {
            elapsed: 0.035,
            remaining: 0.035,
        };
        let at = |symbol| phone('a', symbol, 'a', 0.070).at(time, 0.0);
        assert_eq!(at('s').voicing, 0.0);
        assert!(at('v').voicing > 0.5);
        assert!(at('ʒ').voicing > at('ʃ').voicing);
    }

    #[test]
    fn moving_high_resonances_stay_stable() {
        let mut resonator = Resonator::default();
        let mut source = Noise::default();
        let mut energy = 0.0;
        for index in 0..24_000 {
            let frequency = 6000.0 + 5000.0 * (index as f32 * 0.013).sin();
            let sample = resonator.band(source.sample(), resonance(frequency, 385.0));
            assert!(sample.abs() < 1.0);
            energy += sample * sample;
        }
        assert!(energy > 10.0);
    }

    #[test]
    fn nasal_colour_outlasts_the_release_but_the_tongue_reaches_the_vowel() {
        let vowel = phone('m', 'i', ' ', 0.2);
        let at = |elapsed| {
            vowel
                .at(
                    Time {
                        elapsed,
                        remaining: 0.2 - elapsed,
                    },
                    0.0,
                )
                .tract
        };
        assert!(at(0.0).nasal > 0.4);
        assert!(at(0.025).nasal > 0.1);
        assert!(at(0.025).frequencies[1] > 2200.0);
        assert_eq!(at(0.060).nasal, 0.0);
    }
}

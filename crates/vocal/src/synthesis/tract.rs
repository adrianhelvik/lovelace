//! Time-varying formant synthesis. Periodic glottal flow and aspiration
//! excite the oral and nasal resonators. Frication and release bursts are
//! injected downstream of the glottis, near their place of articulation.
//!
//! The source and filter separation follows Klatt (1980, 10.1121/1.383940).
//! The upper register gradually tunes the first resonance toward the pitch
//! as observed by Joliveau et al. (2004, 10.1121/1.1791717).

use std::f32::consts::TAU;

use super::{Plan, Voice, SAMPLE_RATE};

const RATE: f32 = SAMPLE_RATE as f32;
const FORMANTS: usize = 5;

#[derive(Clone, Copy)]
struct Tract {
    frequencies: [f32; FORMANTS],
    bandwidths: [f32; FORMANTS],
    levels: [f32; FORMANTS],
    nasal: f32,
}

impl Tract {
    fn vowel([first, second, third]: [f32; 3]) -> Self {
        Self {
            frequencies: [first, second, third, 3500.0, 4450.0],
            bandwidths: [100.0, 145.0, 190.0, 260.0, 360.0],
            levels: [0.83, 0.69, 0.42, 0.22, 0.12],
            nasal: 0.0,
        }
    }

    fn blend(self, other: Self, weight: f32) -> Self {
        let interpolate = |a: [f32; FORMANTS], b: [f32; FORMANTS]| {
            std::array::from_fn(|i| mix(a[i], b[i], weight))
        };
        Self {
            frequencies: interpolate(self.frequencies, other.frequencies),
            bandwidths: interpolate(self.bandwidths, other.bandwidths),
            levels: interpolate(self.levels, other.levels),
            nasal: mix(self.nasal, other.nasal, weight),
        }
    }
}

fn vowel(symbol: char) -> Option<Tract> {
    vowel_formants(symbol).map(Tract::vowel)
}

/// The first three resonances of the held part of a vowel, in Hz. Both
/// renderers use the same mouth shape before a diphthong turns.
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

#[derive(Clone, Copy)]
struct Phone {
    tract: Tract,
    voicing: f32,
    noise: f32,
    noise_frequency: f32,
    noise_width: f32,
    aspiration: f32,
}

impl Phone {
    fn new(tract: Tract, voicing: f32) -> Self {
        Self {
            tract,
            voicing,
            noise: 0.0,
            noise_frequency: 2500.0,
            noise_width: 1500.0,
            aspiration: 0.0,
        }
    }

    fn frication(mut self, amount: f32, frequency: f32, width: f32) -> Self {
        self.noise = amount;
        self.noise_frequency = frequency;
        self.noise_width = width;
        self
    }
}

/// Amount of the second vowel in a diphthong. An explicit duration follows
/// the end of the vowel even when the delivery moves from speech to song.
enum Offglide {
    Automatic(f32),
    Timed(usize),
}

impl Offglide {
    fn weight(self, progress: f32, elapsed: f32, remaining: f32) -> f32 {
        match self {
            Self::Timed(samples) => smooth(1.0 - remaining * RATE / samples as f32),
            Self::Automatic(singing) => {
                let spoken = smooth((progress - 0.47) / 0.47);
                let window = (0.42 * (elapsed + remaining)).min(0.105);
                let sung = smooth(1.0 - remaining / window.max(0.001));
                mix(spoken, sung, singing)
            }
        }
    }
}

fn articulation(
    symbol: char,
    progress: f32,
    elapsed: f32,
    remaining: f32,
    nearby: Tract,
    release_tract: Tract,
    offglide: Offglide,
) -> Phone {
    let (initial, final_) = diphthong(symbol);
    if let Some(tract) = vowel(initial) {
        let shift = offglide.weight(progress, elapsed, remaining);
        return Phone::new(tract.blend(vowel(final_).unwrap_or(tract), shift), 1.0);
    }

    let voicing = boundary_voicing(symbol);
    if voicing > 0.0 {
        let mut tract = sonorant(symbol);
        if matches!(symbol, 'm' | 'n' | 'ŋ') {
            tract.nasal = 0.83;
            tract.levels = [0.68, 0.25, 0.19, 0.11, 0.05];
        }
        let tap = if symbol == 'ɾ' {
            0.40 + 0.60 * (2.0 * progress - 1.0).abs()
        } else {
            1.0
        };
        return Phone::new(tract.blend(nearby, 0.26 * smooth(progress)), voicing * tap);
    }

    let edge = smooth(elapsed / 0.008) * smooth(remaining / 0.010);
    let noise = match symbol {
        'f' => Some((0.093, 4470.0, 6000.0)),
        'v' => Some((0.027, 2240.0, 3340.0)),
        'θ' => Some((0.058, 4350.0, 4900.0)),
        'ð' => Some((0.043, 3900.0, 4720.0)),
        's' | 'z' => Some((0.188, 7130.0, 3250.0)),
        'ʃ' | 'ʒ' => Some((0.172, 3710.0, 2400.0)),
        _ => None,
    };
    if let Some((level, frequency, width)) = noise {
        let voiced = match symbol {
            'v' | 'ð' => 0.61,
            'z' | 'ʒ' => 0.44,
            _ => 0.0,
        };
        let mut tract = nearby.blend(Tract::vowel([290.0, 1310.0, 2370.0]), 0.72);
        tract.levels[1] *= 0.5;
        let flutter = 0.85 + 0.15 * (TAU * 25.0 * elapsed).cos();
        return Phone::new(tract, voiced * edge).frication(
            level * edge * flutter,
            frequency,
            width,
        );
    }

    if symbol == 'h' {
        let mut phone = Phone::new(nearby, 0.10 * smooth(progress));
        phone.aspiration = 0.76 * edge;
        return phone;
    }

    let stop = match symbol {
        'p' | 'b' => Some((1510.0, 2460.0, 0.18, 0.017)),
        't' | 'd' => Some((5460.0, 3200.0, 0.22, 0.018)),
        'k' | 'ɡ' => {
            let frequency = 675.0 + 0.99 * release_tract.frequencies[1];
            Some((frequency, 765.0, 0.34, 0.036))
        }
        'ʧ' | 'ʤ' => Some((3760.0, 2580.0, 0.25, 0.049)),
        _ => None,
    };
    if let Some((frequency, width, level, release)) = stop {
        let voiced = matches!(symbol, 'b' | 'd' | 'ɡ' | 'ʤ');
        let duration = elapsed + remaining;
        let affricate = matches!(symbol, 'ʧ' | 'ʤ');
        let since_release =
            (duration * if affricate { 0.74 } else { 0.53 }).min(release) - remaining;
        let decay = if affricate { 43.0 } else { 155.0 };
        let burst = smooth(since_release / 0.0018)
            * (-decay * since_release.max(0.0)).exp()
            * smooth(remaining / 0.0025);
        let locus = match symbol {
            'k' | 'ɡ' => {
                let pinch = 0.5 * (frequency + release_tract.frequencies[1]);
                [275.0, pinch, frequency + 80.0]
            }
            _ => context(symbol, false).frequencies[..3].try_into().unwrap(),
        };
        let mut muffled = Tract::vowel(locus);
        muffled.levels = [0.7, 0.13, 0.05, 0.024, 0.01];
        let closure = if voiced {
            0.31 * edge * (1.0 - 0.76 * smooth(progress))
        } else {
            0.0
        };
        let mut phone = Phone::new(muffled, closure).frication(level * burst, frequency, width);
        if !voiced {
            let aspiration = if symbol == 'k' { 0.55 } else { 0.37 };
            phone.aspiration =
                aspiration * smooth(since_release / 0.006) * smooth(remaining / 0.006);
            phone.tract = muffled.blend(release_tract, 0.75 * smooth(since_release / release));
        }
        return phone;
    }

    Phone::new(nearby, 0.0)
}

fn mix(a: f32, b: f32, weight: f32) -> f32 {
    a + (b - a) * weight
}

fn smooth(value: f32) -> f32 {
    let x = value.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

#[derive(Default)]
pub(super) struct Resonator {
    first: f32,
    second: f32,
}

impl Resonator {
    pub(super) fn band(&mut self, input: f32, shape: (f32, f32)) -> f32 {
        self.process(input, shape).0
    }

    fn process(&mut self, input: f32, (slope, damping): (f32, f32)) -> (f32, f32) {
        // Trapezoidal state variable filter. The damping term also normalizes the
        // band output, so moving the center or bandwidth needn't change its peak.
        let band = (self.first + slope * (input - self.second)) / (1.0 + slope * (slope + damping));
        let low = self.second + slope * band;
        self.first = 2.0 * band - self.first;
        self.second = 2.0 * low - self.second;
        (damping * band, low)
    }
}

pub(super) fn resonance(frequency: f32, width: f32) -> (f32, f32) {
    let frequency = frequency.clamp(70.0, 0.43 * RATE);
    (
        (std::f32::consts::PI * frequency / RATE).tan(),
        (width / frequency).clamp(0.027, 3.5),
    )
}

struct Glottis {
    phase: f32,
    last_flow: f32,
    radiated: f32,
    cycle_rate: f32,
    cycle_level: f32,
    pink: f32,
    random: u32,
}

impl Default for Glottis {
    fn default() -> Self {
        Self {
            phase: 0.0,
            last_flow: 0.0,
            radiated: 0.0,
            cycle_rate: 1.0,
            cycle_level: 1.0,
            pink: 0.0,
            random: 0xe7d5_38bb,
        }
    }
}

impl Glottis {
    fn noise(&mut self) -> f32 {
        self.random ^= self.random << 13;
        self.random ^= self.random >> 17;
        self.random ^= self.random << 5;
        self.random as i32 as f32 / i32::MAX as f32
    }

    fn flow(&mut self, hz: f32, breath: f32, tension: f32, roughness: f32) -> f32 {
        let step = hz / RATE;
        let open_phase = (0.60 + 0.18 * breath - 0.11 * tension).clamp(0.39, 0.86);
        let peak_phase = open_phase * (0.73 + 0.07 * tension - 0.12 * breath);
        let mut radiated = 0.0;
        for _ in 0..2 {
            self.phase += 0.5 * step * self.cycle_rate;
            if self.phase >= 1.0 {
                self.phase -= 1.0;
                self.cycle_rate = 1.0 + (0.0014 + 0.039 * roughness) * self.noise();
                self.cycle_level = 1.0 + (0.011 + 0.22 * roughness) * self.noise();
            }
            let flow = if self.phase < peak_phase {
                0.5 - 0.5 * (std::f32::consts::PI * self.phase / peak_phase).cos()
            } else if self.phase < open_phase {
                let angle = TAU * 0.25 * (self.phase - peak_phase) / (open_phase - peak_phase);
                let closure = angle.cos();
                closure * mix(1.0, closure, 0.54 + 0.39 * breath - 0.12 * tension)
            } else {
                0.0
            };
            radiated += flow * self.cycle_level - self.last_flow;
            self.last_flow = flow * self.cycle_level;
        }
        let softened = 0.31 + 0.13 * tension - 0.14 * breath;
        self.radiated += softened * (radiated / step - self.radiated);
        0.27 * self.radiated
    }

    fn aspiration(&mut self, strength: f32, breath: f32) -> f32 {
        let white = self.noise();
        self.pink += 0.21 * (white - self.pink);
        let open = 1.0 - smooth((self.phase - 0.57) / 0.19);
        let flutter = mix(0.42 + 0.58 * open, 1.0, breath);
        1.9 * strength * flutter * mix(self.pink, white, 0.36)
    }
}

fn context(symbol: char, end: bool) -> Tract {
    let (first, last) = diphthong(symbol);
    if let Some(tract) = vowel(if end { last } else { first }) {
        return tract;
    }
    let locus = match symbol {
        'p' | 'b' | 'm' => [255.0, 950.0, 2300.0],
        't' | 'd' | 'n' | 's' | 'z' | 'l' | 'ɾ' => [275.0, 1680.0, 2600.0],
        'k' | 'ɡ' | 'ŋ' => [260.0, 1630.0, 2180.0],
        'ʃ' | 'ʒ' | 'ʧ' | 'ʤ' => [305.0, 1760.0, 2250.0],
        'f' | 'v' | 'θ' | 'ð' => [320.0, 1350.0, 2480.0],
        'ɹ' => [390.0, 1230.0, 1570.0],
        'j' => [290.0, 2220.0, 3020.0],
        'w' => [280.0, 770.0, 2350.0],
        _ => [490.0, 1490.0, 2480.0],
    };
    let mut tract = Tract::vowel(locus);
    if matches!(symbol, 'm' | 'n' | 'ŋ') {
        tract.nasal = 0.63;
    }
    tract
}

fn sonorant(symbol: char) -> Tract {
    Tract::vowel(match symbol {
        'm' => [255.0, 1020.0, 2180.0],
        'n' => [275.0, 1610.0, 2510.0],
        'ŋ' => [290.0, 1940.0, 2330.0],
        'l' => [385.0, 1150.0, 2490.0],
        'ɹ' => [380.0, 1230.0, 1570.0],
        'j' => [295.0, 2250.0, 3040.0],
        'w' => [270.0, 700.0, 2220.0],
        'ɾ' => [330.0, 1590.0, 2460.0],
        _ => [490.0, 1490.0, 2480.0],
    })
}

fn boundary_voicing(symbol: char) -> f32 {
    if vowel(diphthong(symbol).0).is_some() {
        return 1.0;
    }
    match symbol {
        'm' => 0.56,
        'n' => 0.61,
        'ŋ' => 0.55,
        'l' => 0.79,
        'ɹ' => 0.81,
        'j' => 0.71,
        'w' => 0.72,
        'ɾ' => 0.90,
        _ => 0.0,
    }
}

pub(super) fn render(plan: &Plan, voice: &Voice) -> Vec<f32> {
    let mut waveform = vec![0.0; plan.samples];
    let mut glottis = Glottis::default();
    let mut oral: [Resonator; FORMANTS] = std::array::from_fn(|_| Resonator::default());
    let mut tube: [Resonator; FORMANTS] = std::array::from_fn(|_| Resonator::default());
    let mut nasal_pole = Resonator::default();
    let mut nasal_zero = Resonator::default();
    let mut turbulence = Resonator::default();
    let shift = (voice.formant / 12.0).exp2();
    let nasal_pole_shape = resonance(265.0 * shift, 105.0);
    let nasal_zero_shape = resonance(780.0 * shift, 205.0);
    let mut dc = 0.0;
    let mut vowel_body = 0.0;

    for (index, span) in plan.spans.iter().enumerate() {
        let symbol = span.symbol;
        let previous = index
            .checked_sub(1)
            .and_then(|i| plan.spans.get(i))
            .map_or(' ', |span| span.symbol);
        let next = plan.spans.get(index + 1).map_or(' ', |span| span.symbol);
        let sibilance = if matches!(symbol, 'p' | 'b' | 't' | 'd' | 'k' | 'ɡ') {
            1.0
        } else {
            voice.sibilance
        };
        let incoming = context(previous, true);
        let outgoing = context(next, false);
        let voiced_vowel = vowel(diphthong(symbol).0).is_some();
        let release_tract = if boundary_voicing(next) > 0.0 {
            outgoing
        } else {
            incoming
        };
        let incoming_weight = if symbol == 'w' && matches!(previous, 'k' | 'ɡ') {
            0.14
        } else {
            0.47
        };
        let voicing_before = boundary_voicing(previous);
        let voicing_after = boundary_voicing(next);
        let voicing_here = boundary_voicing(symbol);

        // Silence is exact, and a filter tail from the preceding phrase cannot
        // reappear after a break.
        if symbol == ' ' {
            oral.fill_with(Resonator::default);
            tube.fill_with(Resonator::default);
            nasal_pole = Resonator::default();
            nasal_zero = Resonator::default();
            turbulence = Resonator::default();
            dc = 0.0;
            vowel_body = 0.0;
            continue;
        }

        let duration = (span.end - span.start) as f32 / RATE;
        let transition = (0.36 * duration).min(if voiced_vowel { 0.037 } else { 0.021 });
        for (sample, output) in waveform
            .iter_mut()
            .enumerate()
            .take(span.end)
            .skip(span.start)
        {
            let elapsed = (sample - span.start) as f32 / RATE;
            let remaining = (span.end - 1 - sample) as f32 / RATE;
            let progress = elapsed / duration;
            let controls = plan.controls(sample);
            let song = controls.song;
            let nearby = incoming.blend(outgoing, smooth(progress));
            let mut phone = articulation(
                symbol,
                progress,
                elapsed,
                remaining,
                nearby,
                release_tract,
                span.offglide_samples
                    .map_or(Offglide::Automatic(song), Offglide::Timed),
            );
            let entering = 1.0 - smooth(elapsed / 0.006);
            let leaving = 1.0 - smooth(remaining / 0.006);
            if voicing_here > 0.0 {
                let entrance = mix(voicing_before.min(voicing_here), voicing_here, 0.53);
                let exit = mix(voicing_after.min(voicing_here), voicing_here, 0.53);
                phone.voicing *= 1.0 - entering * (1.0 - entrance / voicing_here);
                phone.voicing *= 1.0 - leaving * (1.0 - exit / voicing_here);
            }

            // Articulators overlap the acoustic boundaries between phonemes.
            // Vowel-to-vowel transitions travel farther than stop-to-vowel
            // transitions, which otherwise smear the stop's place cue.
            if previous != ' ' {
                let weight = incoming_weight * (1.0 - smooth(elapsed / transition));
                phone.tract = phone.tract.blend(incoming, weight);
            }
            if next != ' ' {
                let weight = 0.47 * (1.0 - smooth(remaining / transition));
                phone.tract = phone.tract.blend(outgoing, weight);
            }

            let hz = controls.hz.max(32.0);
            let breath = controls.breath.clamp(0.0, 1.0);
            let metal = controls.metal;
            let density = controls.density - 0.5;
            let twang = controls.twang;
            let register = smooth((hz / (310.0 * shift) - 1.0) / 1.22);
            let tension = (controls.tension + 0.33 * metal + 0.36 * density
                - 0.38 * register * (0.7 + 0.3 * song) * (1.0 - 0.7 * metal))
                .clamp(-1.0, 1.0);
            let entrance = if previous == ' ' {
                smooth(elapsed / if voicing_here > 0.0 { 0.012 } else { 0.003 })
            } else {
                1.0
            };
            let exit = if next == ' ' {
                smooth(remaining / if voicing_here > 0.0 { 0.017 } else { 0.003 })
            } else {
                1.0
            };
            let gate = entrance * exit;

            let tract = phone.tract;
            let r1 = tract.frequencies[0] * shift;
            let lift = (0.36 + 0.54 * song) * (hz - 0.96 * r1).max(0.0);
            let source = glottis.flow(hz, breath, tension, controls.roughness)
                * phone.voicing
                * (1.0 + 0.16 * metal + 0.16 * density - 0.26 * register)
                * (1.0 - breath).powf(1.42);
            let aspiration_level = phone.aspiration
                + phone.voicing
                    * (0.04
                        + 0.03 * register
                        + 0.97 * breath
                        + 0.13 * (1.0 - span.stress) * breath);
            let source = source + glottis.aspiration(aspiration_level, breath);

            let mut mouth = 0.0;
            let mut cascade = source;
            let mut cascade_gain = 1.0;
            for (i, (parallel, series)) in oral.iter_mut().zip(&mut tube).enumerate() {
                let mut frequency = tract.frequencies[i] * shift;
                if voiced_vowel {
                    frequency += match i {
                        0 => lift * (1.0 + 0.08 * metal),
                        1 => 0.19 * lift,
                        _ => 0.0,
                    };
                }
                frequency += match i {
                    0 => 45.0 * metal + 45.0 * twang,
                    1 => 165.0 * twang,
                    2 => -140.0 * twang,
                    3 => -300.0 * twang,
                    _ => 0.0,
                };
                let bandwidth = tract.bandwidths[i]
                    + (0.21 * hz).min(145.0)
                    + if i < 2 { 65.0 * breath } else { 0.0 };
                let compensation = (frequency / 540.0).sqrt().clamp(0.72, 2.3);
                let color = 1.0
                    + i as f32 * (0.09 * tension + 0.13 * density)
                    + if i == 2 || i == 3 { 0.85 * twang } else { 0.0 };
                let shape = resonance(frequency, bandwidth);
                if i == 0 {
                    cascade_gain = shape.1.clamp(0.17, 0.43);
                }
                cascade = series.process(cascade, shape).1;
                mouth += parallel.band(source, shape) * tract.levels[i] * compensation * color;
            }
            let vowel_target = if voiced_vowel { 1.0 } else { 0.0 };
            vowel_body += 0.028 * (vowel_target - vowel_body);
            let energy_weight = 0.28 + 0.30 * song - 0.14 * twang;
            let oral_body = mouth + vowel_body * energy_weight * (cascade * cascade_gain - mouth);
            let hum = nasal_pole.band(source, nasal_pole_shape);
            let antiformant = nasal_zero.band(oral_body, nasal_zero_shape);
            let resonant = oral_body + tract.nasal * (0.63 * hum - 0.67 * antiformant);
            let noise = glottis.noise();
            let shaped_noise = turbulence.band(
                noise,
                resonance(phone.noise_frequency * shift.sqrt(), phone.noise_width),
            );
            let frication = sibilance * phone.noise * (0.10 * noise + 1.39 * shaped_noise);
            let dry = 0.60 * resonant + frication;
            dc += 0.007 * (dry - dc);
            *output = (dry - dc) * gate * controls.gain;
        }
    }
    waveform
}

#[cfg(test)]
mod tests {
    use super::*;

    fn energy(samples: impl Iterator<Item = f32>) -> f32 {
        samples.map(|value| value * value).sum()
    }

    #[test]
    fn periodic_source_tracks_pitch_and_stays_centered() {
        let mut source = Glottis::default();
        let samples: Vec<_> = (0..2400)
            .map(|_| source.flow(200.0, 0.05, 0.0, 0.0))
            .collect();
        let cycle = 120;
        let compared = &samples[cycle..];
        let difference = energy(
            compared
                .iter()
                .zip(samples.iter())
                .map(|(current, previous)| current - previous),
        );
        assert!(difference / energy(compared.iter().copied()) < 0.035);
        let mean = samples.iter().sum::<f32>() / samples.len() as f32;
        assert!(mean.abs() < 0.01);
    }

    #[test]
    fn stop_has_closure_then_place_specific_release() {
        let vowel = context('i', false);
        let stop = |sound, phase, since, left| {
            articulation(
                sound,
                phase,
                since,
                left,
                vowel,
                vowel,
                Offglide::Automatic(0.0),
            )
        };
        let closure = stop('k', 0.3, 0.019, 0.043);
        let release = stop('k', 0.6, 0.037, 0.025);
        let alveolar = stop('t', 0.78, 0.048, 0.014);
        assert_eq!(closure.voicing, 0.0);
        assert_eq!(closure.noise, 0.0);
        assert!(release.noise > 0.03 && alveolar.noise > 0.03);
        assert!(alveolar.noise_frequency > release.noise_frequency * 1.7);
    }

    #[test]
    fn frication_distinguishes_sibilance_and_voicing() {
        let vowel = context('a', false);
        let at_center = |symbol| {
            articulation(
                symbol,
                0.5,
                0.035,
                0.035,
                vowel,
                vowel,
                Offglide::Automatic(0.0),
            )
        };
        let alveolar = at_center('s');
        let palatal = at_center('ʃ');
        let labial = at_center('v');
        assert!(alveolar.noise_frequency > palatal.noise_frequency * 1.7);
        assert!(alveolar.noise > labial.noise * 3.0);
        assert_eq!(alveolar.voicing, 0.0);
        assert!(labial.voicing > 0.5);
    }

    #[test]
    fn sung_diphthong_holds_its_first_vowel_until_the_release() {
        let schwa = context('ə', false);
        let at = |elapsed, glide| {
            articulation('W', elapsed, elapsed, 1.0 - elapsed, schwa, schwa, glide)
        };
        let spoken = at(0.8, Offglide::Automatic(0.0));
        let sustained = at(0.8, Offglide::Automatic(1.0));
        let release = at(0.99, Offglide::Automatic(1.0));
        assert!(sustained.tract.frequencies[0] > spoken.tract.frequencies[0] + 150.0);
        assert!(sustained.tract.frequencies[0] > release.tract.frequencies[0] + 300.0);

        let timed = |elapsed| at(elapsed, Offglide::Timed(9_600)).tract.frequencies[0];
        let onset = sustained.tract.frequencies[0];
        let final_target = context('ʊ', false).frequencies[0];
        assert_eq!(timed(0.55), onset);
        assert!((timed(0.8) - (onset + final_target) * 0.5).abs() < 0.01);
        assert_eq!(timed(1.0), final_target);
    }

    #[test]
    fn moving_high_resonances_stay_stable() {
        let mut resonator = Resonator::default();
        let mut source = Glottis::default();
        let samples: Vec<_> = (0..24_000)
            .map(|index| {
                let frequency = 6000.0 + 5000.0 * (index as f32 * 0.013).sin();
                resonator.band(source.noise(), resonance(frequency, 385.0))
            })
            .collect();
        assert!(samples.iter().all(|sample| sample.abs() < 1.0));
        assert!(energy(samples.into_iter()) > 10.0);
    }
}

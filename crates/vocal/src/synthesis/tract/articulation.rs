//! A phone owns a full constriction and two overlapping transitions. The
//! score fixes its clock even when the tongue is already moving on.

use super::{mix, smooth, vowel_formants, Span, Time, Vowel, FORMANTS, RATE};

#[derive(Clone, Copy)]
pub(super) struct Tract {
    pub frequencies: [f32; FORMANTS],
    pub levels: [f32; FORMANTS],
    pub bandwidths: [f32; FORMANTS],
    pub nasal: f32,
    pub brilliance: f32,
}

impl Tract {
    fn new([first, second, third]: [f32; 3]) -> Self {
        // Rounding weakens the upper resonances. A high front vowel needs
        // those same resonances to remain audible above a strong fundamental.
        let rounded = smooth((1370.0 - second) / 540.0) * smooth((605.0 - first) / 290.0);
        let front = smooth((second - 1600.0) / 650.0);
        let upper = 1.0 - 0.75 * rounded + 0.29 * front;
        let lip_filter =
            1.0 - 0.71 * smooth((1250.0 - second) / 340.0) * smooth((770.0 - first) / 255.0);
        Self {
            frequencies: [first, second, third, 3500.0, 4450.0],
            bandwidths: [88.0, 103.0, 136.0, 175.0, 220.0],
            levels: [
                0.57 - 0.18 * rounded,
                (0.54 - 0.10 * front) * upper,
                0.45 * upper * lip_filter,
                0.29 * upper * lip_filter,
                0.17 * upper * lip_filter,
            ],
            nasal: 0.0,
            brilliance: 0.0,
        }
    }

    fn blend(self, other: Self, weight: f32) -> Self {
        let interpolate = |a: [f32; FORMANTS], b: [f32; FORMANTS]| {
            std::array::from_fn(|i| mix(a[i], b[i], weight))
        };
        Self {
            frequencies: interpolate(self.frequencies, other.frequencies),
            levels: interpolate(self.levels, other.levels),
            bandwidths: interpolate(self.bandwidths, other.bandwidths),
            nasal: mix(self.nasal, other.nasal, weight),
            brilliance: mix(self.brilliance, other.brilliance, weight),
        }
    }
}

/// Resolve both ends once per phone. A singer's tuning also follows an
/// adjacent consonant into the vowel and a final glide out of it.
fn vowel(symbol: char, end: bool, settings: &[Vowel]) -> Option<Tract> {
    let (first, last) = super::diphthong(symbol);
    let target = if end { last } else { first };
    if let Some(tuning) = settings.iter().find(|vowel| vowel.symbol == target) {
        let mut tract = Tract::new(tuning.formants);
        if let Some(widths) = tuning.bandwidths {
            tract.bandwidths[..3].copy_from_slice(&widths);
        }
        return Some(tract);
    }

    // Diphthongs have their own sustained targets except /aʊ/, which
    // opens on the same /a/ as a timed, isolated vowel. A singer's own
    // tuning above always wins, including on the final glide.
    let nucleus = match (symbol, end) {
        ('A' | 'I' | 'O' | 'Y', false) => symbol,
        ('A', true) => 'i',
        ('O', true) => 'u',
        _ => target,
    };
    super::vowels::nucleus(nucleus)
}

pub(super) fn nasal(symbol: char) -> bool {
    matches!(symbol, 'm' | 'n' | 'ŋ')
}

fn voiced(symbol: char) -> bool {
    matches!(symbol, 'm' | 'n' | 'ŋ' | 'l' | 'ɹ' | 'j' | 'w' | 'ɾ')
        || vowel_formants(symbol).is_some()
}

#[derive(Clone, Copy)]
pub(super) struct Sound {
    pub tract: Tract,
    pub vowel: bool,
    pub glide: f32,
    pub voicing: f32,
    pub aspiration: f32,
    pub air: f32,
    pub softness: f32,
}

impl Sound {
    fn new(tract: Tract, voicing: f32) -> Self {
        Self {
            tract,
            voicing,
            vowel: false,
            glide: 0.0,
            aspiration: 0.0,
            air: 0.0,
            softness: 0.0,
        }
    }

    /// Keep a change of target at a phone boundary from stepping the
    /// pressure or retuning a ringing filter in one sample. A closure can
    /// cut the airflow faster than the tongue can move into a vowel.
    #[inline(always)]
    pub(super) fn follow<const NEEDS_TRACT: bool>(&mut self, previous: &Self) {
        let response = |seconds| 1.0 / (1.0 + RATE * seconds);
        let folds = response(0.0029);
        if NEEDS_TRACT {
            let tongue = response(if self.vowel { 0.0062 } else { 0.0035 });
            self.tract = previous.tract.blend(self.tract, tongue);
        }
        self.voicing = mix(previous.voicing, self.voicing, folds);
        self.softness = mix(previous.softness, self.softness, folds);
        self.air = mix(previous.air, self.air, folds);
        self.aspiration = mix(previous.aspiration, self.aspiration, response(0.00075));
    }

    #[inline(always)]
    fn transition<const NEEDS_TRACT: bool>(&mut self, symbol: char, time: f32, length: f32, leaving: bool) {
        // A vowel can lose its voicing well before a closure. The burst
        // and aspiration on the opposite side are usually much shorter.
        let (fade, reach, soft, air): (f32, f32, f32, f32) = match (symbol, leaving) {
            (' ', true) => (0.985, 0.180, 0.66, 0.00),
            (' ', false) => (0.83, 0.062, 0.49, 0.14),
            ('h', true) => (0.96, 0.052, 0.68, 0.39),
            ('h', false) => (0.71, 0.038, 0.41, 0.35),
            ('ɹ' | 'l' | 'w' | 'j', _) => (0.02, 0.044, 0.02, 0.00),
            ('p' | 't' | 'k' | 'ʔ' | 'ʧ', true) => (0.85, 0.028, 0.21, 0.00),
            ('p' | 't' | 'k' | 'ʔ' | 'ʧ', false) => (0.59, 0.019, 0.26, 0.43),
            ('f' | 's' | 'ʃ' | 'θ', true) => (0.92, 0.049, 0.28, 0.14),
            ('f' | 's' | 'ʃ' | 'θ', false) => (0.52, 0.049, 0.28, 0.14),
            ('ð', true) => (0.62, 0.033, 0.11, 0.02),
            ('v' | 'z' | 'ʒ', true) => (0.86, 0.042, 0.20, 0.02),
            ('v' | 'ð' | 'z' | 'ʒ', false) => (0.24, 0.026, 0.07, 0.06),
            ('b' | 'd' | 'ɡ' | 'ʤ', true) => (0.74, 0.031, 0.10, 0.00),
            ('b' | 'd' | 'ɡ' | 'ʤ', false) => (0.26, 0.010, 0.12, 0.16),
            _ if voiced(symbol) => (0.06, 0.066, 0.06, 0.00),
            _ => (0.62, 0.043, 0.43, 0.052),
        };
        let edge = 1.0 - smooth(time / reach.min(0.55 * length));
        self.voicing *= 1.0 - fade * edge;
        self.softness += soft * edge;
        self.air += (0.10 + 0.16 * fade) * edge;
        self.aspiration += air * edge;

        if NEEDS_TRACT && nasal(symbol) {
            // Anticipate the velum opening throughout a held vowel, then
            // let it close rapidly when the next syllable has begun.
            let near = smooth(1.0 - time / 0.047);
            let nose = if leaving {
                let amount = 0.26 + 0.14 * smooth((length - 0.16) / 0.44);
                let early = smooth(1.0 - time / (1.21 * length));
                amount * (0.4 + 0.6 * early) + 0.47 * near
            } else {
                0.075 * smooth(1.0 - time / 0.055) + 0.49 * near
            };
            self.tract.nasal = self.tract.nasal.max(nose);
            let first = &mut self.tract.frequencies[0];
            *first = mix(*first, 445.0, 0.24 * nose);
        }
    }
}

pub(super) struct Articulation {
    pub symbol: char,
    pub previous: char,
    pub next: char,
    pub duration: f32,
    pub release_tract: Tract,
    incoming: Tract,
    outgoing: Tract,
    vowel: Option<(Tract, Tract)>,
    offglide: Option<usize>,
}

impl Articulation {
    pub(super) fn new(previous: char, span: &Span, next: char, settings: &[Vowel]) -> Self {
        let incoming = vowel(previous, true, settings).unwrap_or_else(|| locus(previous));
        let outgoing = vowel(next, false, settings).unwrap_or_else(|| locus(next));
        let mut start = vowel(span.symbol, false, settings);
        if span.symbol == 'O' && nasal(next) && !settings.iter().any(|v| v.symbol == 'o') {
            // Lip closure starts early in words like “home”. Keep the
            // second and third resonances audible as the velum lowers.
            if let Some(tract) = &mut start {
                tract.frequencies[1] += 92.0;
                tract.bandwidths[1] += 21.0;
                tract.levels[1] *= 1.31;
                tract.levels[2] *= 1.55;
            }
        }
        Self {
            symbol: span.symbol,
            duration: (span.end - span.start) as f32 / RATE,
            previous,
            next,
            incoming,
            outgoing,
            release_tract: if voiced(next) && !nasal(next) {
                outgoing
            } else {
                incoming
            },
            vowel: start.zip(vowel(span.symbol, true, settings)),
            offglide: span.offglide_samples,
        }
    }

    pub(super) fn gate(&self, time: Time) -> f32 {
        let voiced = voiced(self.symbol);
        let entry = if self.previous == ' ' {
            smooth(time.elapsed / if voiced { 0.012 } else { 0.003 })
        } else {
            1.0
        };
        let exit = if self.next == ' ' {
            smooth(time.remaining / if voiced { 0.017 } else { 0.003 })
        } else {
            1.0
        };
        entry * exit
    }

    #[cfg(test)]
    pub(super) fn at(&self, time: Time, singing: f32) -> Sound {
        self.at_for::<true>(time, singing)
    }

    #[inline(always)]
    pub(super) fn at_for<const NEEDS_TRACT: bool>(&self, time: Time, singing: f32) -> Sound {
        let mut sound = if let Some((first, last)) = self.vowel {
            let glide = self
                .offglide
                .map_or(Offglide::Automatic(singing), Offglide::Timed);
            let glide = glide.weight(time);
            let tract = if NEEDS_TRACT {
                first.blend(last, glide)
            } else {
                first
            };
            let mut sound = Sound::new(tract, 1.0);
            sound.vowel = true;
            sound.glide = glide;
            sound
        } else {
            self.consonant::<NEEDS_TRACT>(time)
        };

        // A nasal murmur gives way to the following vowel in a few pulses.
        // Smearing the release over a full glide turns /mi/ into /wi/.
        for (other, distance, target, leaving) in [
            (self.previous, time.elapsed, self.incoming, false),
            (self.next, time.remaining, self.outgoing, true),
        ] {
            if NEEDS_TRACT && other != ' ' {
                let transition =
                    (0.59 * self.duration).min(if sound.vowel { 0.060 } else { 0.031 });
                let (depth, width) = if other == 'h' || self.symbol == 'h' {
                    (0.08, transition)
                } else if sound.vowel && other == 'ɹ' {
                    (
                        0.66,
                        (0.54 * self.duration).min(if leaving { 0.143 } else { 0.089 }),
                    )
                } else if sound.vowel && other == 'l' {
                    // The tongue can start to darken a coda well before
                    // closure. An onset releases into the vowel quickly.
                    if leaving {
                        (0.62, (self.duration * 0.42).min(0.061))
                    } else {
                        (0.57, 0.020)
                    }
                } else if sound.vowel && nasal(other) {
                    (0.36, if leaving { 0.068 } else { 0.029 })
                } else if nasal(self.symbol) {
                    (0.20, 0.019)
                } else {
                    (if sound.vowel && leaving { 0.39 } else { 0.51 }, transition)
                };
                let weight = depth * (1.0 - smooth(distance / width));
                sound.tract = sound.tract.blend(target, weight);
            }
            if sound.vowel {
                sound.transition::<NEEDS_TRACT>(other, distance, self.duration, leaving);
            }
        }
        if sound.vowel {
            self.envelope(time, &mut sound);
            let speaking = 1.0 - singing;
            if matches!(self.symbol, 'ə' | 'ɚ') {
                let age = smooth(time.progress() / 0.7);
                sound.voicing *= 1.0 - speaking * (0.27 + 0.278 * age);
                sound.softness += 0.27 * speaking;
                sound.air += 0.218 * speaking;
            }
            if matches!(self.previous, ' ' | 'h') {
                let onset = (1.0 - singing) * (1.0 - smooth(time.elapsed / 0.050));
                sound.air += 0.13 * onset;
                sound.voicing *= 1.0 - 0.07 * onset;
            }
        } else if self.symbol == 'h' {
            sound.aspiration *= 1.0 + 0.11 * (1.0 - singing) * smooth(time.remaining / 0.014);
        }
        sound
    }

    // A vowel gains pressure as the mouth opens. Preserve the transition
    // when another voiced sound follows, but let the last vowel subside.
    fn envelope(&self, time: Time, sound: &mut Sound) {
        let settle = (self.duration * 0.60).min(0.25);
        let rise = (self.duration * 0.23).min(0.072);
        let attack = smooth(time.elapsed / rise) * (1.0 - smooth((time.elapsed - rise) / settle));
        let leave = smooth(1.0 - time.remaining / (self.duration * 0.45).min(0.18));
        let release = if self.next == ' ' {
            0.51
        } else if voiced(self.next) {
            0.038
        } else {
            0.146
        };
        let lift = if voiced(self.previous) && !nasal(self.previous) {
            0.063
        } else {
            0.135
        };
        sound.voicing *= 1.0 + lift * attack - release * leave;
        sound.softness += 0.10 - 0.27 * attack + 1.15 * release * leave;
        let air = if self.next == ' ' {
            0.27
        } else if voiced(self.next) {
            0.03
        } else {
            0.15
        };
        sound.air += air * leave + 0.072 * (1.0 - smooth(time.elapsed / 0.067));
    }

    #[inline(always)]
    fn consonant<const NEEDS_TRACT: bool>(&self, time: Time) -> Sound {
        let progress = time.progress();
        let nearby = if NEEDS_TRACT {
            self.incoming.blend(self.outgoing, smooth(progress))
        } else {
            self.incoming
        };
        let symbol = self.symbol;
        let edge = smooth(time.elapsed / 0.008) * smooth(time.remaining / 0.010);
        match symbol {
            'm' | 'n' | 'ŋ' => {
                let tract = if NEEDS_TRACT {
                    let mut tract = sonorant(symbol);
                    tract.nasal = 1.0;
                    tract.levels = [0.56, 0.42, 0.35, 0.27, 0.14];
                    tract
                } else {
                    self.incoming
                };
                let coda = vowel_formants(self.previous).is_some();
                let mut sound = Sound::new(tract, if coda { 0.86 } else { 0.78 });
                if coda {
                    sound.voicing *= 1.0 - 0.36 * smooth(progress);
                }

                sound.softness = 0.15;
                if self.next == ' ' {
                    let tail = (self.duration * 0.8).min(0.145);
                    sound.voicing *= 0.04 + 0.89 * smooth(time.remaining / tail);
                }
                sound
            }
            'l' | 'ɹ' | 'j' | 'w' | 'ɾ' => {
                let level = match symbol {
                    'l' => 0.81,
                    'ɹ' => 0.94,
                    'j' | 'w' => 0.90,
                    _ => 0.90 * (0.40 + 0.60 * (2.0 * progress - 1.0).abs()),
                };
                let tract = if !NEEDS_TRACT {
                    self.incoming
                } else if symbol == 'l' {
                    // A clear onset and a darker coda have different tongue
                    // positions. The lateral channel changes the upper peaks.
                    let mut lateral = if vowel_formants(self.next).is_some() {
                        Tract::new([374.0, 1520.0, 2740.0])
                    } else {
                        Tract::new([421.0, 1110.0, 2680.0])
                    };
                    lateral.levels[1] *= 0.49;
                    lateral.levels[2] *= 1.46;
                    lateral
                } else {
                    sonorant(symbol).blend(nearby, 0.18 * smooth(progress))
                };
                let travel = smooth(progress / 0.84);
                let enter = smooth(1.0 - time.remaining / 0.045);
                let mut sound = if vowel_formants(self.next).is_some() {
                    let approach = if NEEDS_TRACT {
                        tract.blend(self.outgoing, 0.57 * enter)
                    } else {
                        tract
                    };
                    Sound::new(approach, (level + 0.14 * enter) * (0.29 + 0.89 * travel))
                } else {
                    Sound::new(tract, level * (1.25 - 0.72 * smooth(progress)))
                };
                sound.softness += 0.19 * (1.0 - travel);
                if NEEDS_TRACT {
                    sound.tract.brilliance += if symbol == 'w' { 0.10 } else { 0.44 };
                    match symbol {
                        'w' => sound.voicing *= 0.66,
                        'l' => {
                            sound.tract.levels[1] *= 0.77;
                            sound.tract.levels[2] *= 0.52;
                        }
                        'j' => sound.tract.levels[2] *= 1.3,
                        _ => {}
                    }
                    sound.tract.levels[3] *= 0.48;
                    sound.tract.levels[4] *= 0.71;
                } else if symbol == 'w' {
                    sound.voicing *= 0.66;
                }
                if matches!(self.previous, 'p' | 't' | 'k' | 'f' | 's' | 'ʃ') {
                    let air = 1.0 - smooth(time.elapsed / (0.68 * self.duration).min(0.047));
                    sound.aspiration = 0.29 * air;
                    sound.voicing *= 1.0 - 0.79 * air;
                }
                sound
            }
            'f' | 'v' | 'θ' | 'ð' | 's' | 'z' | 'ʃ' | 'ʒ' => {
                let voicing = match symbol {
                    'v' => (0.53 + 0.12 * (2.0 * progress - 1.0).powi(2)) * edge,
                    'ð' => {
                        (0.24 + 0.75 * smooth((progress - 0.51) / 0.45))
                            * smooth(time.elapsed / 0.004)
                    }
                    'z' | 'ʒ' => 0.12 * edge * (1.0 - smooth(progress)),
                    _ => 0.0,
                };
                let tract = if NEEDS_TRACT {
                    let mut tract = nearby.blend(locus(symbol), 0.91);
                    tract.levels[1] *= 0.50;
                    tract
                } else {
                    self.incoming
                };
                Sound::new(tract, voicing)
            }
            'h' => {
                // Air builds gradually through /h/. As the folds come
                // together, voicing begins inside the same vowel shape.
                let rise = smooth(time.elapsed / (self.duration * 0.54).min(0.037));
                let open = smooth(time.remaining / (self.duration * 0.40).min(0.026));
                let vowel = vowel_formants(self.previous).is_some();
                let stop = matches!(self.previous, 't' | 'p' | 'k');
                let tract = if !NEEDS_TRACT {
                    self.incoming
                } else if vowel {
                    self.incoming
                        .blend(self.release_tract, smooth((progress - 0.14) / 0.92))
                } else {
                    self.release_tract
                };
                let start = if vowel {
                    mix(0.39, 0.67, rise)
                } else if stop {
                    0.7
                } else {
                    0.67 * rise
                };
                let mut sound = Sound::new(tract, 0.29 * (1.0 - open));
                sound.aspiration = mix(0.35, start, open);
                sound.softness = 0.27;
                if NEEDS_TRACT {
                    sound.tract.levels[0] *= 1.0 - 0.67 * open;
                    sound.tract.levels[1] *= 1.0 + 0.50 * open;
                    sound.tract.brilliance *= 1.0 - 0.76 * open;
                    sound.tract.bandwidths[0] += 105.0 * open;
                    sound.tract.bandwidths[1] += 39.0 * open;
                }
                sound
            }
            'p' | 't' | 'k' | 'b' | 'd' | 'ɡ' | 'ʧ' | 'ʤ' => self.stop::<NEEDS_TRACT>(time, edge),
            _ => Sound::new(nearby, 0.0),
        }
    }

    #[inline(always)]
    fn stop<const NEEDS_TRACT: bool>(&self, time: Time, edge: f32) -> Sound {
        let tract = if NEEDS_TRACT {
            let mut tract = locus(self.symbol);
            if matches!(self.symbol, 'k' | 'ɡ') {
                let f2 = self.release_tract.frequencies[1];
                let pinch = 675.0 + 0.99 * f2;
                tract.frequencies[1] = 0.5 * (f2 + pinch);
                tract.frequencies[2] = pinch + 80.0;
            }
            tract.levels = [0.51, 0.12, 0.04, 0.02, 0.01];
            tract
        } else {
            self.incoming
        };
        let closure = match self.symbol {
            'd' => 0.41 * edge * (1.0 - 0.58 * smooth(time.progress())),
            'b' | 'ɡ' | 'ʤ' => 0.14 * edge,
            _ => 0.0,
        };
        let mut sound = Sound::new(tract, closure);
        if matches!(self.symbol, 'd' | 'b' | 'ɡ') && self.opens_into_next() {
            let release = smooth(1.0 - time.remaining / (self.duration * 0.43).min(0.024));
            sound.voicing += 0.61 * release;
            if NEEDS_TRACT {
                sound.tract = sound.tract.blend(self.release_tract, 0.75 * release);
            }
            sound.aspiration += 0.05 * release;
        }
        if matches!(self.symbol, 'p' | 't' | 'k') {
            let strength = match self.symbol {
                'k' => 0.90,
                't' => 0.76,
                _ => 0.57,
            };
            let air = if self.previous == 's' {
                0.14
            } else if self.opens_into_next() {
                1.0
            } else if self.next == ' ' {
                0.55
            } else if nasal(self.next) {
                0.27
            } else {
                0.0
            };
            let release = self.release();
            let since_release = release - time.remaining;
            sound.aspiration = strength
                * air
                * smooth((since_release - 0.002) / 0.005)
                * smooth(time.remaining / 0.005);
            if NEEDS_TRACT {
                sound.tract = tract.blend(self.release_tract, 0.8 * smooth(since_release / release));
            }
        }
        sound
    }
}

/// Amount of the second vowel in a diphthong. An explicit duration follows
/// the end of the vowel even when the delivery moves from speech to song.
enum Offglide {
    Automatic(f32),
    Timed(usize),
}

impl Offglide {
    fn weight(self, time: Time) -> f32 {
        let Time { elapsed, remaining } = time;
        let progress = time.progress();
        match self {
            Self::Timed(samples) => smooth(1.0 - remaining * RATE / samples as f32),
            Self::Automatic(singing) => {
                let spoken = smooth((progress - 0.23) / 0.65);
                let window = (0.47 * (elapsed + remaining)).min(0.185);
                let turn = smooth(1.0 - remaining / window.max(0.001));
                let sung = mix(turn, smooth((progress - 0.14) / 0.82), 0.24);
                mix(spoken, sung, singing)
            }
        }
    }
}

fn locus(symbol: char) -> Tract {
    let locus = match symbol {
        'l' => [385.0, 1210.0, 2750.0],
        'p' | 'b' | 'm' => [255.0, 950.0, 2300.0],
        't' | 'd' | 'n' | 's' | 'z' | 'ɾ' => [275.0, 1680.0, 2600.0],
        'k' | 'ɡ' | 'ŋ' => [260.0, 1630.0, 2180.0],
        'ʃ' | 'ʒ' | 'ʧ' | 'ʤ' => [305.0, 1760.0, 2250.0],
        'ð' => [325.0, 1760.0, 2800.0],
        'f' | 'v' | 'θ' => [320.0, 1350.0, 2480.0],
        'ɹ' => [390.0, 1230.0, 1570.0],
        'j' => [290.0, 2220.0, 3020.0],
        'w' => [280.0, 770.0, 2350.0],
        _ => [490.0, 1490.0, 2480.0],
    };
    let mut tract = Tract::new(locus);
    if matches!(symbol, 'm' | 'n' | 'ŋ') {
        tract.nasal = 0.63;
    }
    tract
}

fn sonorant(symbol: char) -> Tract {
    Tract::new(match symbol {
        'm' => [255.0, 1020.0, 2180.0],
        'n' => [275.0, 1610.0, 2510.0],
        'ŋ' => [290.0, 1940.0, 2330.0],
        'ɹ' => [380.0, 1230.0, 1570.0],
        'j' => [295.0, 2250.0, 3040.0],
        'w' => [270.0, 700.0, 2220.0],
        'ɾ' => [330.0, 1590.0, 2460.0],
        _ => [490.0, 1490.0, 2480.0],
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_timed_diphthong_travels_between_the_singers_own_vowels() {
        let start = Vowel {
            symbol: 'e',
            formants: [540.0, 2100.0, 2850.0],
            bandwidths: Some([105.0, 90.0, 112.0]),
        };
        let finish = Vowel {
            symbol: 'ɪ',
            formants: [390.0, 1970.0, 2720.0],
            bandwidths: Some([75.0, 120.0, 138.0]),
        };
        let span = Span {
            symbol: 'A',
            start: 0,
            end: RATE as usize,
            offglide_samples: Some(4_800),
            stress: 0.0,
            syllabic: false,
            aspiration: false,
        };
        let vowel = Articulation::new(' ', &span, ' ', &[start, finish]);
        let at = |remaining| {
            let time = Time {
                elapsed: 1.0 - remaining,
                remaining,
            };
            vowel.at(time, 1.0).tract
        };
        assert_eq!(at(0.25).frequencies[..3], start.formants);
        assert_eq!(at(0.10).bandwidths[..3], [90.0, 105.0, 125.0]);
        assert_eq!(at(0.0).frequencies[..3], finish.formants);

        let onset = Articulation::new(
            ' ',
            &Span {
                symbol: 'h',
                ..span
            },
            'A',
            &[start],
        );
        assert_eq!(onset.release_tract.frequencies[..3], start.formants);
    }

    #[test]
    fn air_rises_gradually_on_h_and_carries_into_the_vowel() {
        let before = super::super::tests::phone(' ', 'h', 'e', 0.06);
        let after = super::super::tests::phone('h', 'e', ' ', 0.30);
        let at = |phone: &Articulation, elapsed| {
            phone.at(
                Time {
                    elapsed,
                    remaining: phone.duration - elapsed,
                },
                1.0,
            )
        };
        let middle = at(&before, 0.038);
        assert!(at(&before, 0.005).aspiration < 0.1 * middle.aspiration);
        assert!(middle.aspiration > 0.45);
        let join = at(&after, 0.0);
        assert!((at(&before, 0.06).aspiration - join.aspiration).abs() < 0.01);
        assert!(join.aspiration > 0.2);
        assert_eq!(at(&after, 0.10).aspiration, 0.0);
    }

    #[test]
    fn sung_diphthong_holds_its_first_vowel_until_the_release() {
        let at = |elapsed, offglide, song| {
            let mut phone = super::super::tests::phone(' ', 'W', ' ', 1.0);
            phone.offglide = offglide;
            let time = Time {
                elapsed,
                remaining: 1.0 - elapsed,
            };
            phone.at(time, song).tract.frequencies[0]
        };
        let spoken = at(0.8, None, 0.0);
        let sustained = at(0.8, None, 1.0);
        let release = at(0.99, None, 1.0);
        assert!(sustained > spoken + 150.0);
        assert!(sustained > release + 300.0);

        let start = vowel('a', false, &[]).unwrap().frequencies[0];
        let end = vowel('ʊ', false, &[]).unwrap().frequencies[0];
        for singing in [0.0, 0.5, 1.0] {
            let timed = |at_time| at(at_time, Some(9_600), singing);
            assert_eq!(timed(0.55), start);
            assert!((timed(0.8) - (start + end) * 0.5).abs() < 0.01);
            assert_eq!(timed(1.0), end);
        }
    }
}

//! Tongue, lips and soft palate. The articulators move through a vowel
//! gesture even while a consonant temporarily seals part of the tube.

use super::areas::{dark_l, nasal_o, sung, target, Shape, POINTS};
use super::oral_jet::Obstacle;
use super::waveguide::{LENGTH, VELUM};
use super::{mix, nasal, smooth, Articulation, Muscles, Plan, Sound, Span, Time, Tone};
use crate::synthesis::Anatomy;

fn blend(a: Shape, b: Shape, amount: f32) -> Shape {
    std::array::from_fn(|i| mix(a[i], b[i], amount))
}

/// A consonant and the vowels on either side need to agree about the
/// place of contact. Carry that shape across the phone boundary.
fn target_at(spans: &[Span], index: usize, end: bool) -> Option<Shape> {
    let symbol = spans[index].symbol;
    let next = spans.get(index + 1).map_or(' ', |s| s.symbol);
    match symbol {
        'l' if target(next, false).is_none() => Some(dark_l()),
        'O' if !end && nasal(next) => Some(nasal_o()),
        'O' if end => {
            // The high offglide stays rounded and further back before
            // dark /l/. A fronted /u/ here can turn “cold” into “coiled”.
            let rounding = match next {
                'l' if spans
                    .get(index + 2)
                    .and_then(|s| target(s.symbol, false))
                    .is_none() =>
                {
                    0.55
                }
                'm' | 'n' | 'ŋ' => 0.33,
                _ => 0.13,
            };
            Some(blend(target('u', false)?, target('w', false)?, rounding))
        }
        _ => target(symbol, end),
    }
}

fn neighbor(spans: &[Span], indices: impl Iterator<Item = usize>, end: bool) -> Option<Shape> {
    indices
        .take(3)
        .take_while(|&i| spans[i].symbol != ' ')
        .find_map(|i| target_at(spans, i, end))
}

struct Contact {
    place: f32,
    reach: f32,
    opening: f32,
}

impl Contact {
    fn new(symbol: char) -> Option<Self> {
        // Position and width as fractions of tract length, then minimum
        // sqrt(area) in cm. Even a stop leaves a small acoustic leakage.
        let (place, reach, opening) = match symbol {
            'p' | 'b' | 'm' => (1.00, 0.052, 0.039),
            'd' | 't' | 'n' | 'ɾ' => (0.88, 0.059, 0.052),
            'k' | 'ɡ' | 'ŋ' => (0.60, 0.092, 0.046),
            'f' | 'v' => (0.995, 0.052, 0.220),
            's' | 'z' => (0.89, 0.060, 0.170),
            'θ' => (0.95, 0.039, 0.235),
            'ð' => (0.93, 0.057, 0.091),
            'ʃ' | 'ʒ' | 'ʧ' | 'ʤ' => (0.815, 0.062, 0.226),
            _ => return None,
        };
        Some(Self {
            place,
            reach,
            opening,
        })
    }

    fn apply(&self, width: &mut [f32], amount: f32) {
        let step = 1.0 / (width.len() - 1) as f32;
        // Reach at least one complete section, even on a short tract.
        for (i, value) in width.iter_mut().enumerate() {
            let distance = (i as f32 * step - self.place).abs();
            let weight = 1.0 - smooth((distance - 0.5 * step) / (1.58 * self.reach));
            *value = mix(*value, self.opening.min(*value), weight * amount);
        }
    }
}

struct Neighbor {
    symbol: char,
    shape: Shape,
    contact: Option<Contact>,
    direct: bool,
}

impl Neighbor {
    fn new(symbol: char, shape: Shape, end: bool) -> Self {
        Self {
            symbol,
            shape,
            contact: Contact::new(symbol),
            direct: target(symbol, end).is_some(),
        }
    }
}

/// Store the singer's area multipliers as widths. Cross-fade them where
/// adjacent parts of the tract meet so the boundary creates no sharp step.
pub(super) struct Dimensions {
    widths: Shape,
    pub(super) velum: f32,
    modification: f32,
}

impl Dimensions {
    pub(super) fn oral_widths(&self, mut shape: Shape) -> Shape {
        for (width, factor) in shape.iter_mut().zip(self.widths) {
            *width *= factor;
        }
        shape
    }

    pub(super) fn new(anatomy: Anatomy) -> Self {
        let widths = std::array::from_fn(|i| {
            let mouth = smooth((i as f32 - 4.0) / 3.0);
            let lips = smooth((i as f32 - 9.0) / 2.0);
            let area = mix(anatomy.pharynx, anatomy.mouth, mouth);
            mix(area, anatomy.lips, lips).sqrt()
        });
        Self {
            widths,
            velum: anatomy.velum,
            modification: anatomy.modification,
        }
    }
}

struct Posture {
    mouth: Shape,
    port: f32,
    proximity: [f32; 2],
}

impl Posture {
    fn new(mouth: Shape) -> Self {
        Self {
            mouth,
            port: 0.0,
            proximity: [0.0; 2],
        }
    }
}

pub(in crate::synthesis::tract) struct Gesture {
    before: Neighbor,
    after: Neighbor,
    symbol: char,
    lexical_h: bool,
    duration: f32,
    release: f32,
    start: Shape,
    held: Option<Shape>,
    pub(super) oral_jet: Obstacle,
    end: Shape,
    contact: Option<Contact>,
}

impl Gesture {
    pub(super) fn new(plan: &Plan, index: usize, phone: &Articulation) -> Self {
        let spans = &plan.spans;
        let before = neighbor(spans, (0..index).rev(), true);
        let after = neighbor(spans, index + 1..spans.len(), false);
        let start = target_at(spans, index, false);
        let end = target_at(spans, index, true);
        let left = before
            .or(after)
            .or(start)
            .unwrap_or_else(|| target('ə', false).unwrap());
        let right = after.or(before).or(end).unwrap_or(left);
        let contact = Contact::new(phone.symbol);
        let place = contact.as_ref().map_or(1.0, |contact| contact.place);
        Self {
            before: Neighbor::new(phone.previous, left, true),
            after: Neighbor::new(phone.next, right, false),
            symbol: phone.symbol,
            lexical_h: phone.symbol == 'h' && !spans[index].aspiration,
            duration: phone.duration,
            release: phone.release(),
            start: start.unwrap_or(left),
            held: sung(phone.symbol),
            end: end.unwrap_or(right),
            oral_jet: Obstacle::new(phone.symbol, phone.duration, phone.release(), place),
            contact,
        }
    }

    pub(super) fn level(&self, time: Time) -> f32 {
        let center = smooth(time.elapsed / 0.009) * smooth(time.remaining / 0.011);
        let onset = 1.0 - smooth(time.progress());
        match self.symbol {
            'l' if self.after.direct => 0.88 + 1.38 * onset,
            'l' => 1.0 + 0.32 * center,
            'ɹ' if self.after.direct => 1.0 + 0.85 * onset,
            // The voice envelope already releases the nasal. Keep the
            // murmur audible as the lips or tongue complete the closure.
            'm' | 'n' | 'ŋ' => 1.0 + 1.12 * center,
            'v' => 1.0 - 0.24 * center,
            'ð' => 1.13 + 0.69 * onset,
            'z' | 'ʒ' => 1.53,
            'd' => 1.0 + 2.10 * center,
            'b' | 'ɡ' => 1.0 + 1.55 * center,
            _ => 1.0,
        }
    }

    /// How much of the jet hits teeth, lip or tongue. The pressure model
    /// determines the jet strength, the obstruction determines its efficiency.
    pub(super) fn obstacle(&self) -> f32 {
        match self.symbol {
            't' => 1.36,
            'k' if nasal(self.after.symbol) => 1.57,
            'k' | 'p' => 0.78,
            'b' | 'd' | 'ɡ' => 1.46,
            'θ' => 0.49,
            'ð' => 0.91,
            'f' => 0.92,
            'v' => 1.42,
            's' => 1.06,
            'z' => 1.95,
            'ʃ' | 'ʒ' | 'ʧ' | 'ʤ' => 0.70,
            _ => 1.0,
        }
    }

    pub(super) fn oral_abduction(&self, time: Time) -> f32 {
        // Opening the folds before the tongue completes its constriction
        // lets the jet begin promptly without forcing a pressure step.
        let for_jet = |symbol| -> f32 {
            match symbol {
                's' | 'ʃ' | 'θ' | 'f' => 0.12,
                'z' | 'ʒ' => 0.10,
                'v' | 'ð' => 0.09,
                'b' | 'd' | 'ɡ' => 0.045,
                _ => 0.0,
            }
        };
        let anticipation = 0.82 * smooth(1.0 - time.remaining / 0.022);
        for_jet(self.symbol).max(for_jet(self.after.symbol) * anticipation)
    }

    pub(super) fn unvoiced(&self) -> f32 {
        f32::from(matches!(
            self.symbol,
            's' | 'ʃ' | 'θ' | 'f' | 'p' | 't' | 'k' | 'ʧ'
        ))
    }

    /// A written /h/ has its own opening. Leave the release of /pʰ tʰ kʰ/
    /// to the stop gesture even though it also carries an 'h' span.
    pub(super) fn h_opening(&self, time: Time) -> f32 {
        if self.lexical_h {
            smooth(time.elapsed / 0.012) * smooth(time.remaining / 0.012)
        } else {
            0.0
        }
    }

    pub(super) fn aspiration(&self) -> f32 {
        match self.symbol {
            'h' => 0.46,
            'p' | 'k' => 0.24,
            't' => 0.34,
            _ => 0.36,
        }
    }

    pub(super) fn sustain(&self, time: Time, sound: &Sound, tone: &Tone) -> f32 {
        let open = if sound.vowel {
            smooth(time.elapsed / (0.5 * self.duration).min(0.11))
                * smooth(time.remaining / (0.5 * self.duration).min(0.136))
        } else {
            0.0
        };
        let amount = if sound.vowel {
            0.47 + 0.53 * open
        } else {
            0.25
        };
        // A bass cycle can span most of a tongue movement. Limit the
        // excursion so the tube still rings coherently across cycles.
        let cycles = smooth(tone.hz / 120.0);
        (0.38 + 0.62 * tone.controls.support) * amount * cycles
    }

    fn closure(&self, time: Time) -> f32 {
        if self.symbol == 'ð' {
            // Release the tongue blade during the voiced part of the fricative.
            1.0 - 0.94 * smooth((time.progress() - 0.51) / 0.49)
        } else if self.symbol == 'ɾ' {
            let u = time.progress();
            0.91 * smooth(u / 0.35) * smooth((1.0 - u) / 0.33)
        } else if nasal(self.symbol) {
            0.87 + 0.13 * smooth(time.elapsed / 0.010) * smooth(time.remaining / 0.008)
        } else if self.release > 0.0 {
            1.0 - 0.61 * smooth(1.0 - time.remaining / self.release)
        } else {
            1.0
        }
    }

    fn vowel(&self, time: Time, sound: &Sound, tone: &Tone, modification: f32) -> Posture {
        // Give the consonant time to release before opening the sustained
        // vowel. The written offglide still travels to the same destination.
        let mut start = self.start;
        if let Some(held) = self.held {
            let duration = smooth((self.duration - 0.27) / 0.68);
            let approach = smooth(time.elapsed / 0.26);
            let extent = match self.symbol {
                'O' if nasal(self.after.symbol) => 0.39,
                'a' | 'W' | 'I' => 0.58,
                _ => 1.0,
            };
            let color = 1.0 - 0.46 * tone.controls.metal;
            let amount = modification * tone.controls.song * duration * approach * extent * color;
            start = blend(start, held, amount);
        }
        let mut pose = Posture::new(blend(start, self.end, sound.glide));
        for (i, (side, distance)) in [(&self.before, time.elapsed), (&self.after, time.remaining)]
            .into_iter()
            .enumerate()
        {
            if side.symbol == ' ' {
                continue;
            }
            let reach = match side.symbol {
                'l' if i == 0 => 0.030,
                'l' => 0.121,
                'w' | 'ɹ' | 'j' => 0.110,
                'm' | 'n' | 'ŋ' if i == 1 => 0.078,
                _ => 0.052,
            };
            let weight = 1.0 - smooth(distance / (0.54 * self.duration).min(reach));
            if side.direct {
                pose.mouth = blend(pose.mouth, side.shape, 0.50 * weight);
            } else {
                pose.mouth = blend(pose.mouth, side.shape, 0.14 * weight);
                pose.proximity[i] = 0.58 * weight;
            }
            if nasal(side.symbol) {
                let reach = if i == 1 { 0.133 } else { 0.060 };
                pose.port = pose.port.max(0.43 * smooth(1.0 - distance / reach));
            }
        }
        if nasal(self.after.symbol) {
            let age = smooth(time.elapsed / (0.25 * self.duration).min(0.17));
            let duration = smooth((self.duration - 0.13) / 0.48);
            let opening = if self.symbol == 'O' { 0.063 } else { 0.107 };
            pose.port = pose
                .port
                .max(opening * (0.26 + 0.74 * age) * (0.52 + 0.48 * duration));
        }
        pose
    }

    fn consonant(&self, time: Time) -> Posture {
        let progress = time.progress();
        let mut mouth = blend(self.start, self.end, smooth(progress));
        let mut port = 0.0;
        if matches!(self.symbol, 'w' | 'j' | 'l' | 'ɹ') {
            if self.before.direct {
                mouth = blend(
                    mouth,
                    self.before.shape,
                    0.49 * (1.0 - smooth(progress / 0.53)),
                );
            }
            if self.after.direct {
                // The tip holds against the upper ridge until late in a
                // light /l/. Releasing early sounds very close to /w/.
                let release = if self.symbol == 'l' {
                    0.53 * smooth((progress - 0.83) / 0.17)
                } else {
                    0.58 * smooth((progress - 0.33) / 0.67)
                };
                mouth = blend(mouth, self.after.shape, release);
            }
        } else if self.symbol == 'ð' {
            for width in &mut mouth[8..11] {
                *width *= 0.72;
            }
            mouth[11] *= 1.17;
        } else if nasal(self.symbol) {
            let opening = smooth(time.elapsed / 0.014).max(0.48);
            let closing = smooth(time.remaining / 0.017).max(0.26);
            port = 1.22 * opening * closing;
        } else if matches!(self.symbol, 'ʃ' | 'ʒ' | 'ʧ' | 'ʤ') {
            mouth[POINTS - 1] *= 0.57;
        }
        Posture {
            mouth,
            port,
            proximity: [0.0; 2],
        }
    }

    pub(super) fn at(
        &self,
        time: Time,
        sound: &Sound,
        tone: &Tone,
        muscles: &Muscles,
        dimensions: &Dimensions,
    ) -> Geometry {
        let Posture {
            mut mouth,
            port,
            proximity,
        } = if sound.vowel {
            self.vowel(time, sound, tone, dimensions.modification)
        } else {
            self.consonant(time)
        };
        mouth = dimensions.oral_widths(mouth);
        // The epilarynx narrows with twang. Effort also opens the jaw,
        // without forcing an articulatory closure back open.
        let controls = tone.controls;
        let opening = 0.29 * tone.effort
            + 0.058 * (controls.gain - 1.0)
            + 0.13 * controls.metal
            + 0.049 * controls.support;
        mouth[1] *= 1.0 - 0.25 * controls.twang - 0.12 * controls.metal;
        for width in &mut mouth[7..] {
            *width *= 1.0 + opening.clamp(-0.24, 0.34);
        }
        if sound.vowel {
            muscles.shape(
                &mut mouth,
                self.sustain(time, sound, tone),
                controls.vibrato_offset,
            );
        }
        let mut port = port * dimensions.velum;
        if let Some(frame) = &tone.direction {
            for (width, area) in mouth.iter_mut().zip(frame.area_ratios) {
                *width = (*width * area.sqrt()).clamp(0.024, 5.0);
            }
            port = (port + frame.velum_delta_mm2 * 0.01).clamp(0.0, 4.0);
        }
        let mut geometry = Geometry::new(mouth, port);
        let widths = &mut geometry.width;
        if let Some(contact) = &self.contact {
            contact.apply(widths, self.closure(time));
        }
        for (side, amount) in [&self.before, &self.after].into_iter().zip(proximity) {
            if let Some(contact) = &side.contact {
                if amount > 0.0 {
                    contact.apply(widths, amount);
                }
            }
        }
        geometry
    }
}

impl Muscles {
    fn shape(&self, mouth: &mut Shape, amount: f32, vibrato: f32) {
        let jaw =
            amount * (0.063 * self.jaw + 0.031 * self.pulse + 0.084 * vibrato.clamp(-0.55, 0.55));
        let tongue = 0.086 * amount * self.tongue;
        let throat = 0.065 * amount * self.slow;
        for (i, width) in mouth.iter_mut().enumerate() {
            let change = match i {
                0 | 1 => throat,
                2..=4 => -0.41 * jaw + 0.43 * tongue,
                5 => 0.4 * jaw + 0.17 * tongue,
                6..=8 => jaw - 0.52 * tongue,
                9 => jaw + 0.36 * tongue,
                _ => 0.73 * jaw + 0.44 * throat,
            };
            *width *= 1.0 + change.clamp(-0.36, 0.41);
        }
    }
}

#[derive(Clone, Copy, Default)]
pub(super) struct Geometry {
    pub(super) width: [f32; LENGTH],
    pub(super) velum: f32,
}

impl Geometry {
    pub(super) fn approach_rate(&mut self, target: &Self, rate: f32) {
        for (width, &goal) in self.width.iter_mut().zip(&target.width) {
            *width = mix(*width, goal, rate);
        }
        self.velum = mix(self.velum, target.velum, rate);
    }

    pub(super) fn new(shape: Shape, port: f32) -> Self {
        let mut width = std::array::from_fn(|i| {
            let position = i as f32 * (POINTS - 1) as f32 / (LENGTH - 1) as f32;
            let k = (position as usize).min(POINTS - 2);
            mix(shape[k], shape[k + 1], position - k as f32)
        });
        // Lowering the palate also narrows the oral passage nearby.
        let i = VELUM;
        for (value, depth) in width[i - 2..i + 2].iter_mut().zip([0.36, 0.81, 1.0, 0.58]) {
            *value *= 1.0 - 0.23 * depth * port.min(1.0);
        }
        Self {
            width,
            velum: port.sqrt(),
        }
    }
}

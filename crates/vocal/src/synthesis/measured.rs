//! The score side of the measured voices. Read the pronunciation, let the
//! singer choose movements and hand the timing to the shared plan.

#[cfg(test)]
mod tests;
mod tune;

use lovelace_voice::{
    between, Colour, Effort, Life, Moment, Palette, Performance, Slot, Sound, Throat, Voice, HOP,
    LATENCY, SAMPLE_RATE,
};

use super::ipa::Phone;
use super::notation::Control;
use super::performance::Controls;
use super::timing::Timing;
use super::{Length, Plan, Score, Segment, Syllable};
use tune::Tune;

const _: () = assert!(SAMPLE_RATE == super::SAMPLE_RATE);

/// Bring strong vowels to the level of the other voices.
const LEVEL: f32 = -14.0;
/// The score's usual `support` gives a note its full shape.
const FULL_SUPPORT: f32 = 0.7;

/// Seconds for the last sound to die away after the end of the score. A
/// recorded sentence is down by 35 dB after 50 to 90 ms, and the breath
/// behind it takes a little longer.
const TAIL: f32 = 0.18;

pub(super) fn supports(model: &str) -> bool {
    Voice::NAMES.contains(&model)
}

/// The names of sounds in the voice files, for each letter of the score.
fn arpabet(symbol: char) -> &'static str {
    match symbol {
        'i' => "iy",
        'ɪ' => "ih",
        'ɛ' => "eh",
        'æ' | 'a' => "ae",
        'ɑ' | 'ɒ' => "aa",
        'ɔ' => "ao",
        'ʊ' => "uh",
        'u' => "uw",
        'ʌ' => "ah",
        'ə' => "ax",
        'ɚ' | 'ɜ' => "er",
        'e' | 'A' => "ey",
        'o' | 'O' => "ow",
        'I' => "ay",
        'W' => "aw",
        'Y' => "oy",
        'p' => "p",
        'b' => "b",
        't' | 'ʔ' => "t",
        'd' | 'ɾ' => "d",
        'k' => "k",
        'ɡ' => "g",
        'f' => "f",
        'v' => "v",
        'θ' => "th",
        'ð' => "dh",
        's' => "s",
        'z' => "z",
        'ʃ' => "sh",
        'ʒ' => "zh",
        'h' => "hh",
        'm' => "m",
        'n' => "n",
        'ŋ' => "ng",
        'l' => "l",
        'ɹ' => "r",
        'j' => "y",
        'w' => "w",
        'ʧ' => "ch",
        'ʤ' => "jh",
        _ => "pau",
    }
}

/// A stop and its puff of air are one movement here.
struct Cast {
    sounds: Vec<Sound>,
    /// The score's phones behind each sound. Silence at the ends has none.
    phones: Vec<std::ops::Range<usize>>,
}

fn cast(voice: &Voice, score: &Score, phones: &[Phone]) -> Cast {
    let silence = voice.sound("pau").unwrap_or(0);
    let quiet = Sound {
        symbol: silence,
        word: 0,
        stress: -1,
        function: false,
        lean: 0.0,
        punctuation: None,
        mood: phones.first().map_or_else(Default::default, |p| p.mood),
        note: None,
    };
    let mut cast = Cast {
        sounds: vec![quiet.clone()],
        phones: vec![0..0],
    };
    // Unmarked words are only weak when some other word has an accent.
    let register = voice.register().log2();
    let marked = phones.iter().any(|p| p.stress >= 1.0);
    let mut word = 0;
    let mut i = 0;
    while i < phones.len() {
        let phone = &phones[i];
        let end = i + 1 + usize::from(phones.get(i + 1).is_some_and(|p| p.aspiration));
        if phone.word_start || phone.pause() {
            word += 1;
        }
        if phone.pause() {
            if cast.sounds.last().is_some_and(|s| s.symbol == silence) {
                // Two silences in a row make one longer silence.
                let last = cast.phones.last_mut().expect("a leading silence");
                if last.start == last.end {
                    *last = i..end;
                } else {
                    last.end = end;
                }
            } else {
                cast.sounds.push(Sound {
                    word,
                    ..quiet.clone()
                });
                cast.phones.push(i..end);
            }
            i = end;
            continue;
        }
        let note = match &score.segments[phone.block] {
            Segment::Syllable(s) if score.timed_note(phone.block).is_some() || score.singing => {
                s.pitch.first().map(|midi| {
                    crate::midi_to_hz(*midi).log2() - register
                })
            }
            _ => None,
        };
        let accented = |test: &dyn Fn(f32) -> bool| {
            let start = (0..=i)
                .rev()
                .find(|&k| phones[k].word_start || phones[k].pause())
                .unwrap_or(0);
            let end = (i + 1..phones.len())
                .find(|&k| phones[k].word_start || phones[k].pause())
                .unwrap_or(phones.len());
            phones[start..end].iter().any(|p| test(p.stress))
        };
        let function = marked && note.is_none() && !accented(&|stress| stress >= 1.0);
        let stress = if !phone.vowel() {
            -1
        } else if phone.stress >= 1.0
            || ((note.is_some() || !marked) && !matches!(phone.symbol, 'ə' | 'ɚ'))
        {
            1
        } else if phone.stress > 0.0 {
            2
        } else {
            0
        };
        cast.sounds.push(Sound {
            symbol: voice.sound(arpabet(phone.symbol)).unwrap_or(silence),
            word,
            stress,
            function,
            lean: (phone.stress - 1.0).clamp(0.0, 1.0),
            punctuation: phone.punctuation,
            mood: phone.mood,
            note,
        });
        cast.phones.push(i..end);
        i = end;
    }
    if cast.sounds.last().is_some_and(|s| s.symbol != silence) {
        cast.sounds.push(Sound {
            word: word + 1,
            ..quiet
        });
        cast.phones.push(phones.len()..phones.len());
    }
    cast
}

/// A stop spends most of its length closed. The rest is the release.
const RELEASE: f64 = 0.45;

/// The takes know the pace of speech, where an R after a vowel is over in
/// 80 ms. In a long note the mouth takes its time to close. An M or an N
/// keeps its pace: the last one of “life is but a dream” takes singers
/// 115 ms, and 120 at the end of a spoken sentence.
fn give(symbol: char) -> f64 {
    match symbol {
        'ɹ' | 'l' => 2.6,
        _ => 1.0,
    }
}

/// Nobody changes notes exactly on the beat, and two people never do it at the
/// same instant. Each change moves by up to this many seconds, a different way
/// for each singer. One note gets what the next one gives, so nothing drifts.
const LOOSE: f64 = 0.045;

fn loosen(segments: &mut [Segment], singer: f32, amount: f32) {
    let seed = u64::from(singer.to_bits());
    let mut change = 0;
    let mut previous: Option<&mut f64> = None;
    for segment in segments {
        let notes = match segment {
            Segment::Syllable(s) if !s.pitch.is_empty() => match &mut s.length {
                Some(Length::Total(seconds)) => std::slice::from_mut(seconds),
                Some(Length::Notes(notes)) => &mut notes[..],
                None => &mut [],
            },
            _ => &mut [],
        };
        if notes.is_empty() {
            previous = None;
        }
        for note in notes {
            if let Some(last) = previous {
                // Most changes are close to the beat and a few are not.
                let mut dice = |which| {
                    change += 1;
                    f64::from(chance([seed, change, which].into_iter()))
                };
                let shift = LOOSE * f64::from(amount) * (dice(5) + dice(6) - 1.0);
                let room = 0.12 * last.min(*note);
                let shift = shift.clamp(-room, room);
                *last += shift;
                *note -= shift;
            }
            previous = Some(note);
        }
    }
}

fn prepare(score: &Score, phones: &[Phone]) -> Result<(Plan, Cast, Performance<'static>), String> {
    let voice = Voice::named(&score.voice.model)?;
    let cast = cast(voice, score, phones);
    let performance = voice.perform(&cast.sounds);
    let register = 69.0 + 12.0 * (voice.register() / 440.0).log2();
    let mut timing = vec![
        Timing {
            seconds: 0.0,
            register,
            give: 1.0,
        };
        phones.len()
    ];
    for (i, range) in cast.phones.iter().enumerate() {
        if range.is_empty() || phones[range.start].pause() {
            continue;
        }
        timing[range.start].give = give(phones[range.start].symbol);
        let seconds = performance.seconds(i);
        if range.len() == 2 {
            timing[range.start].seconds = seconds * (1.0 - RELEASE);
            timing[range.start + 1].seconds = seconds * RELEASE;
        } else {
            timing[range.start].seconds = seconds;
        }
    }
    // This voice has its own way to spend a breath and to change notes. See
    // `breaths` and `Tune`.
    let mut bare = score.clone();
    bare.voice.support = 0.0;
    bare.voice.glide = 0.0;
    for segment in &mut bare.segments {
        if let Segment::Syllable(syllable) = segment {
            syllable.glide = None;
        }
    }
    loosen(&mut bare.segments, singer(score), score.voice.drift.min(1.0));
    let plan = Plan::new(&bare, phones, Some(&timing))?;
    Ok((plan, cast, performance))
}

/// One sung syllable, from its vowel to its end, in samples.
struct Breath {
    vowel: usize,
    end: usize,
    fresh: bool,
    last: bool,
    /// Off the beat and unaccented, like the first sound of “the rain”.
    weak: bool,
    /// What the score leaves to the singer.
    level: bool,
    air: bool,
    vibrato: bool,
    /// See [`Moment::habit`] and [`Moment::arc`].
    habit: f32,
    arc: f32,
    /// See [`Sound::lean`].
    lean: f32,
    /// See [`Effort::spend`].
    turn: usize,
    place: f32,
}

fn breaths(score: &Score, phones: &[Phone], plan: &Plan, singer: f32) -> Vec<Breath> {
    let sung = |i: usize| match score.segments.get(i) {
        Some(Segment::Syllable(s)) => score.singing || !s.pitch.is_empty(),
        _ => false,
    };
    let own = |s: &Syllable, which: u64| {
        let pitches = s.pitch.iter().map(|midi| u64::from(midi.to_bits()));
        let note = s.ipa.bytes().map(u64::from).chain(pitches);
        2.0 * chance(note.chain([u64::from(singer.to_bits()), which])) - 1.0
    };
    let rows = &plan.performance.timing.rows;
    let mut breaths = Vec::new();
    for (i, row) in rows.iter().enumerate() {
        let (true, Some(vowel), Some(Segment::Syllable(s))) =
            (sung(i), row.vowel, score.segments.get(i))
        else {
            continue;
        };
        let written = |control| {
            plan.performance.movements.iter().any(|m| {
                m.start < row.end
                    && m.end > row.start
                    && m.controls.iter().any(|c| c.control == control)
            })
        };
        let v = &score.voice;
        breaths.push(Breath {
            vowel,
            end: row.end,
            fresh: i == 0 || !sung(i - 1),
            last: !sung(i + 1),
            weak: phones
                .iter()
                .filter(|p| p.block == i && p.vowel())
                .all(|p| p.symbol == 'ə' && p.stress == 0.0),
            level: s.gain.0.len() <= 1 && score.gain.0.len() <= 1 && !written(Control::Gain),
            air: s.breath.is_none() && v.breath.0.is_empty() && !written(Control::Breath),
            vibrato: s.vibrato.is_none() && !written(Control::Vibrato),
            habit: own(s, 0),
            arc: own(s, 1),
            lean: phones
                .iter()
                .filter(|p| p.block == i)
                .map(|p| (p.stress - 1.0).clamp(0.0, 1.0))
                .fold(0.0, f32::max),
            turn: 0,
            place: 0.0,
        });
    }
    for phrase in breaths.chunk_by_mut(|_, next| !next.fresh) {
        let (start, end) = (phrase[0].vowel, phrase[phrase.len() - 1].end);
        for (turn, breath) in phrase.iter_mut().enumerate() {
            let middle = (breath.vowel + breath.end) / 2;
            breath.turn = turn;
            breath.place = (middle - start) as f32 / (end - start).max(1) as f32;
        }
    }
    breaths
}

/// Nobody wavers in step with somebody else. In a duet the same small
/// movements in both voices sound like one organ. The seed comes from the
/// singer and the first note, so later edits leave the rest of a take alone.
fn singer(score: &Score) -> f32 {
    let first = score.segments.iter().find_map(|segment| match segment {
        Segment::Syllable(syllable) => syllable.pitch.first(),
        _ => None,
    });
    let voice = score.voice.model.bytes().map(u64::from);
    let sound = [score.voice.formant, first.copied().unwrap_or(0.0)];
    40.0 * chance(voice.chain(sound.map(|x| u64::from(x.to_bits()))))
}

/// A number from 0 to 1 that is always the same for the same key.
fn chance(key: impl Iterator<Item = u64>) -> f32 {
    let hash = key.fold(0xcbf2_9ce4_8422_2325, |hash: u64, x| {
        (hash ^ x).wrapping_mul(0x0100_0000_01b3)
    });
    ((hash ^ (hash >> 29)) >> 40) as f32 / (1 << 24) as f32
}

/// Effort at a sample, for a note this far above the speaking register.
/// Between syllables it moves from one to the next.
fn effort(breaths: &[Breath], sample: usize, semitones: f32) -> Effort {
    let seconds = |samples: usize| samples as f32 / SAMPLE_RATE as f32;
    let i = breaths.partition_point(|b| b.end <= sample);
    let Some(breath) = breaths.get(i) else {
        return Effort {
            vibrato: 1.0,
            ..Effort::default()
        };
    };
    let mut effort = Effort::at(Moment {
        since: seconds(sample.saturating_sub(breath.vowel)),
        left: Some(seconds(breath.end - sample.min(breath.end))),
        fresh: breath.fresh,
        last: breath.last,
        habit: breath.habit,
        arc: breath.arc,
    })
    .climb(semitones)
    .spend(breath.turn, breath.place);
    effort.force += 4.0 * breath.lean;
    if breath.weak {
        effort.force -= 1.2;
    }
    if !breath.level {
        effort.force = 0.0;
    }
    if !breath.air {
        effort.breath = 0.0;
    }
    if !breath.vibrato {
        effort.vibrato = 1.0;
    }
    effort
}

/// The sung melody without its vibrato, in octaves above 1 Hz, at every
/// [`HOP`]. The last corners are rounded, such as those into speech.
fn melody(plan: &Plan, controls: &[Controls], tune: &Tune, glide: f64) -> Vec<f32> {
    let line: Vec<f32> = controls
        .iter()
        .enumerate()
        .map(|(i, c)| {
            let tune = tune.at((i * HOP) as f32 / SAMPLE_RATE as f32);
            c.hz.max(1.0).log2() + (c.song * tune - c.vibrato_offset) / 12.0
        })
        .collect();
    let reach = ((glide * 0.3 * f64::from(SAMPLE_RATE)) as usize / HOP).min(12);
    debug_assert!(controls.len() * HOP >= plan.samples);
    (0..line.len())
        .map(|i| {
            let (mut sum, mut norm) = (0.0, 0.0);
            for k in 0..=2 * reach {
                let Some(j) = (i + k).checked_sub(reach).filter(|&j| j < line.len()) else {
                    continue;
                };
                if controls[j].hz <= 0.0 {
                    continue;
                }
                let x = (k as f32 - reach as f32) / (reach + 1) as f32;
                let weight = 1.0 - x * x;
                sum += weight * line[j];
                norm += weight;
            }
            if norm > 0.0 {
                line[i] + controls[i].song * (sum / norm - line[i])
            } else {
                line[i]
            }
        })
        .collect()
}

pub(super) fn plan(score: &Score, phones: &[Phone]) -> Result<Plan, String> {
    prepare(score, phones).map(|(plan, ..)| plan)
}

pub(super) fn render(score: &Score, phones: &[Phone]) -> Result<Vec<f32>, String> {
    let voice = Voice::named(&score.voice.model)?;
    let register = voice.register().log2();
    let (plan, cast, performance) = prepare(score, phones)?;
    let mut cursor = 0;
    let mut slots: Vec<Slot> = cast
        .phones
        .iter()
        .map(|range| {
            let start = cursor;
            if let Some(last) = range.clone().last() {
                cursor = plan.spans[last].end;
            }
            Slot {
                start,
                end: cursor,
                turn: range
                    .clone()
                    .last()
                    .and_then(|i| plan.spans[i].offglide_samples)
                    .map(|length| cursor - length),
            }
        })
        .collect();
    // The silence that ends every line lies after the score. A written rest
    // already has room for the last sound.
    let tail = slots.last_mut().filter(|slot| slot.start == slot.end);
    let samples = tail.map_or(plan.samples, |silence| {
        silence.end += (TAIL * SAMPLE_RATE as f32) as usize;
        silence.end
    });
    let shapes = performance.trace(&slots, samples);
    let controls: Vec<Controls> = (0..=plan.samples / HOP)
        .map(|i| plan.controls((i * HOP).min(plan.samples - 1)))
        .collect();
    let tune = Tune::new(score, phones, &plan);
    let melody = melody(&plan, &controls, &tune, score.voice.glide);
    let singer = singer(score);
    let breaths = breaths(score, phones, &plan, singer);
    let support = (score.voice.support / FULL_SUPPORT).min(1.5);
    let palette = Palette::default();
    let size = (score.voice.formant / 12.0).exp2();
    let mut throat = Throat::new();
    let mut audio = vec![0.0; samples + LATENCY];
    let (mut before, mut phase) = (0, singer % 1.0);
    throat.render(&mut audio, |sample| {
        let shape = between(&shapes, sample.min(samples - 1));
        let sample = sample.min(plan.samples - 1);
        let c = plan.controls(sample);
        let natural = shape.pitch + register;
        let life = Life::at(
            sample as f32 / SAMPLE_RATE as f32,
            singer,
            c.song * score.voice.drift.min(1.0),
        );
        // The written line here, in octaves above 1 Hz.
        let line = (c.hz > 0.0 && c.reference > 0.0).then(|| {
            let i = sample / HOP;
            let amount = (sample % HOP) as f32 / HOP as f32;
            let next = (i + 1).min(melody.len() - 1);
            if controls[next].hz > 0.0 {
                melody[i] + amount * (melody[next] - melody[i])
            } else {
                melody[i]
            }
        });
        let height = line.map_or(0.0, |line| 12.0 * (line - register));
        let effort = effort(&breaths, sample, height).scale(c.song * support);
        let step = (sample - before) as f32 / SAMPLE_RATE as f32;
        before = sample;
        phase = (phase + step * c.vibrato_rate * life.rate) % 1.0;
        let vibrato = c.song
            * c.vibrato_depth
            * effort.vibrato
            * life.vibrato
            * (std::f32::consts::TAU * phase).sin();
        let life = life.sway(vibrato);
        let hz = line.map_or(0.0, |line| {
            let speech = (natural - c.reference.log2()) * c.inflection;
            (line + speech + (life.pitch + effort.pitch) / 12.0).exp2()
        });
        // A crescendo in the score is sung, not turned up. Beyond what lungs
        // can do, the rest is plain level, so a fade still ends in silence.
        let loud = 20.0 * c.gain.max(1e-6).log10() - 1.4 * c.vibrato_offset;
        let force = loud.clamp(-12.0, 9.0);
        let colour = Colour {
            size,
            force,
            // The plan stiffens the folds and lifts the level with its own
            // vibrato. [`Life::sway`] does both here, by measurement.
            tension: c.tension - 0.12 * c.vibrato_offset,
            breath: c.breath,
            metal: c.metal,
            density: c.density,
            twang: c.twang,
            roughness: c.roughness,
            song: c.song,
            ..Colour::default()
        };
        let level = LEVEL + loud - force;
        palette.mix(&shape, &effort.touch(&life.touch(&colour)), hz, level)
    });
    audio.drain(..LATENCY);
    super::inhale::render(score, phones, &plan, &mut audio);
    Ok(audio)
}

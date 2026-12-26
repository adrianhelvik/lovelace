//! The local voice pack stops at two useful places in Kokoro's signal path.
//! First predict native speech timing and intonation. Then form sounds at
//! their natural pace. Give the waveform generator a short, voiced guide
//! for a long note and extend its cycles on the performance clock. Outside
//! its comfortable register, move the resulting vocal cycles to pitch.

mod alignment;
mod colour;
mod cycles;
mod runtime;
mod sustain;
#[cfg(target_os = "macos")]
mod vocoder;

use std::ops::Range;

use super::ipa::Phone;
use super::performance::Controls;
use super::timing::Timing;
use super::{Plan, Score, Segment, SAMPLE_RATE};
use alignment::Alignment;
pub use runtime::voice_pack_dir;
use runtime::Encoding;

/// The acoustic model emits one vector per 12.5 ms, twice the encoder rate.
const HOP: usize = 300;
const CHANNELS: usize = 512;

/// Limit the generator's activation buffers. A rest is a natural place to
/// take another breath and start a fresh inference.
const MAX_RUN: usize = 20 * SAMPLE_RATE as usize;

pub(super) fn render(score: &Score, phones: &[Phone]) -> Result<Vec<f32>, String> {
    let (plan, phrases) = prepare(score, phones)?;
    let mut audio = vec![0.0; plan.samples];
    if phrases.len() >= 2 {
        // Pipeline phrases across the independent acoustic, synth, and CPU colour stages.
        let results: Result<Vec<(usize, Vec<f32>)>, String> = std::thread::scope(|s| {
            let handles: Vec<_> = phrases
                .into_iter()
                .map(|phrase| {
                    let plan_ref = &plan;
                    s.spawn(move || -> Result<(usize, Vec<f32>), String> {
                        let spans = &plan_ref.spans[phrase.range.clone()];
                        let offset = spans[0].start;
                        let end = spans[spans.len() - 1].end;
                        let mut buf = vec![0.0; end - offset];
                        phrase.perform_into(plan_ref, score, &mut buf)?;
                        Ok((offset, buf))
                    })
                })
                .collect();
            let mut out = Vec::with_capacity(handles.len());
            for h in handles {
                out.push(
                    h.join()
                        .map_err(|_| "neural phrase worker panicked".to_string())??,
                );
            }
            Ok(out)
        });
        for (offset, buf) in results? {
            audio[offset..offset + buf.len()].copy_from_slice(&buf);
        }
    } else {
        for phrase in phrases {
            phrase.perform(&plan, score, &mut audio)?;
        }
    }
    super::inhale::render(score, phones, &plan, &mut audio);
    Ok(audio)
}

pub(super) fn plan(score: &Score, phones: &[Phone]) -> Result<Plan, String> {
    prepare(score, phones).map(|(plan, _)| plan)
}

fn prepare(score: &Score, phones: &[Phone]) -> Result<(Plan, Vec<Phrase>), String> {
    if !runtime::valid_model(&score.voice.model) {
        return Err(format!(
            "unknown voice model {:?}. Choose tract, af_heart, af_bella, af_nicole or am_michael.",
            score.voice.model
        ));
    }
    let mut timing = vec![
        Timing {
            seconds: 0.0,
            register: 0.0,
            give: 1.0,
        };
        phones.len()
    ];
    let mut ranges = Vec::new();
    let mut start = 0;
    while start < phones.len() {
        if phones[start].pause() {
            start += 1;
            continue;
        }
        let end = start + phones[start..].iter().take_while(|p| !p.pause()).count();
        ranges.push(start..end);
        start = end;
    }
    let phrases: Vec<Phrase> = if ranges.len() >= 2 {
        std::thread::scope(|s| -> Result<Vec<Phrase>, String> {
            let handles: Vec<_> = ranges
                .into_iter()
                .map(|range| s.spawn(move || Phrase::encode(score, phones, range)))
                .collect();
            let mut out = Vec::with_capacity(handles.len());
            for h in handles {
                out.push(
                    h.join()
                        .map_err(|_| "neural encoder worker panicked".to_string())??,
                );
            }
            Ok(out)
        })?
    } else {
        ranges
            .into_iter()
            .map(|range| Phrase::encode(score, phones, range))
            .collect::<Result<Vec<_>, _>>()?
    };
    for phrase in &phrases {
        phrase
            .alignment
            .measure(&phrase.encoding, &mut timing[phrase.range.clone()]);
    }
    let mut plan = Plan::new(score, phones, Some(&timing))?;
    for phrase in &phrases {
        if phrase.light_stress {
            let row = phones[phrase.range.start].block + 1;
            plan.performance.notices.push(format!(
                "The singer used secondary stress in row {row} because the opening diphthong had no voicing."
            ));
        }
        let spans = &plan.spans[phrase.range.clone()];
        let length = spans[spans.len() - 1].end - spans[0].start;
        if length > MAX_RUN || phrase.encoding.f0.len() * HOP > MAX_RUN + SAMPLE_RATE as usize {
            return Err(
                "a neural phrase is over 20 seconds. Add a rest or split it into phrases.".into(),
            );
        }
    }
    Ok((plan, phrases))
}

struct Phrase {
    range: Range<usize>,
    encoding: Encoding,
    alignment: Alignment,
    light_stress: bool,
}

impl Phrase {
    fn encode(score: &Score, phones: &[Phone], range: Range<usize>) -> Result<Self, String> {
        let group = &phones[range.clone()];
        let mut symbols = Vec::new();
        let mut indices = Vec::new();
        let mut joins = Vec::new();
        for (i, p) in group.iter().enumerate() {
            if p.word_start && i > 0 {
                let previous = &group[i - 1];
                if previous.block != p.block
                    && previous.punctuation.is_none()
                    && score.timed_note(previous.block).is_some()
                    && score.timed_note(p.block).is_some()
                {
                    joins.push(symbols.len() + 1);
                }
                symbols.push(' ');
            }
            // The encoder adds one leading boundary token.
            indices.push(symbols.len() + 1);
            let pitched =
                matches!(&score.segments[p.block], Segment::Syllable(s) if !s.pitch.is_empty());
            if !p.syllabic {
                if p.stress >= 1.0 || (p.vowel() && pitched && p.stress == 0.0 && p.symbol != 'ə')
                {
                    symbols.push('ˈ');
                } else if p.stress > 0.0 {
                    symbols.push('ˌ');
                }
            }
            symbols.push(p.symbol);
        }
        // An isolated /m/ invites the speech model to say the letter name.
        // Give a final syllabic nasal a voiced context, then end the sound
        // during the closure, well before the mouth opens into that vowel.
        if group.last().is_some_and(|p| p.syllabic) {
            symbols.extend(['ˈ', 'ɑ']);
        }
        symbols.push(group.last().and_then(|p| p.punctuation).unwrap_or('.'));
        let predict = |text: &[char], indices: &[usize], joins: &[usize]| {
            let mut encoding =
                runtime::encode(&score.voice.model, &text.iter().collect::<String>())?;
            alignment::connect_notes(&mut encoding, joins);
            let alignment = Alignment::new(&encoding, indices, group)?;
            Ok::<_, String>((encoding, alignment))
        };
        let (encoding, alignment) = predict(&symbols, &indices, &joins)?;
        let mut phrase = Self {
            range,
            encoding,
            alignment,
            light_stress: false,
        };

        // In “I hid…”, the predictor can give the whole first word to
        // the following /h/. Try secondary stress only for an unmarked
        // diphthong standing on its own. Keep explicit stress and all
        // already voiced openings, even those with a very light attack.
        if group[0].diphthong()
            && symbols.get(1) == Some(&' ')
            && symbols.len() < runtime::MAX_SYMBOLS
            && phrase.alignment.opening_voicing(&phrase.encoding) == 0
        {
            symbols.insert(0, 'ˌ');
            // The new mark belongs to phone zero. The other phones and
            // word boundaries move by one encoder token, never a score row.
            for index in indices.iter_mut().skip(1).chain(&mut joins) {
                *index += 1;
            }
            let (encoding, alignment) = predict(&symbols, &indices, &joins)?;
            if alignment.opening_voicing(&encoding) >= 3 {
                phrase.encoding = encoding;
                phrase.alignment = alignment;
                phrase.light_stress = true;
            }
        }
        Ok(phrase)
    }

    fn perform(self, plan: &Plan, score: &Score, output: &mut [f32]) -> Result<(), String> {
        let spans = &plan.spans[self.range.clone()];
        let offset = spans[0].start;
        let end = spans[spans.len() - 1].end;
        self.perform_into(plan, score, &mut output[offset..end])
    }

    fn perform_into(self, plan: &Plan, score: &Score, pcm: &mut [f32]) -> Result<(), String> {
        let spans = &plan.spans[self.range];
        let offset = spans[0].start;
        let end = spans[spans.len() - 1].end;
        let length = end - offset;
        let source = &self.encoding;
        let warp = self.alignment.warp(spans, source, |span| {
            let centre = span.start + (span.end - span.start) / 2;
            score.voice.support * plan.controls(centre).song
        });
        let controls = |time: f64| {
            let relative = ((time - warp.head()) * HOP as f64).max(0.0) as usize;
            plan.controls(offset + relative.min(length - 1))
        };
        let mut pitched = Vec::with_capacity(source.f0.len());
        let mut energy = Vec::with_capacity(source.energy.len());
        for (i, (&hz, &level)) in source.f0.iter().zip(&source.energy).enumerate() {
            let frame = controls(warp.destination(i as f64 + 0.5));
            pitched.push(frequencies(hz, frame).0);
            // Natural speech relaxes into a weak, sometimes creaky tail. A
            // singer maintains breath pressure through the vowel. Leave stop
            // closures, noise and the silent part of the release alone.
            let support = super::performance::smooth((level - 2.0) / 3.5);
            let lift = (8.9 - level).max(0.0) * (1.0 + 0.16 * frame.metal);
            energy.push(level + frame.song * support * lift);
        }
        let acoustic = runtime::acoustic(&expand(source), &pitched, &energy, &source.style)?;
        let target = warp.positions(source.f0.len());
        let (native, performed) = target
            .iter()
            .enumerate()
            .map(|(i, position)| frequencies(position.read(&source.f0), controls(i as f64 + 0.5)))
            .unzip();
        let pitch = Pitch { native, performed };
        let guide = sustain::Guide::new(&warp, plan, offset, &pitch.native, score.voice.support);
        let generated = guide.synthesize(&acoustic, target, &pitch.native, &source.style)?;
        let first = (warp.head() * HOP as f64).round() as usize;
        let original = generated
            .get(first..first + length)
            .ok_or("voice ended before the written duration")?;
        colour::shape(original, pcm, spans, plan, &score.voice, &pitch, first);
        Ok(())
    }
}

struct Pitch {
    native: Vec<f32>,
    performed: Vec<f32>,
}

/// Keep the speech model close to the registers where it produces a strong
/// periodic vowel. Extending the generator itself past D5 eventually loses
/// the fundamental entirely. Preserve naturally high or low speech as well
/// as the encoder's original values through consonants and silence.
fn frequencies(hz: f32, controls: Controls) -> (f32, f32) {
    if hz < 55.0 || controls.reference <= 0.0 {
        return (hz, hz);
    }
    let residual = (hz / controls.reference).powf(controls.inflection);
    let performed = (controls.hz * residual).clamp(32.0, 2100.0);
    // Round trips through MIDI and Hz can differ by a few ulps even when
    // the score leaves the speaker's register and intonation untouched.
    let native = if (performed - hz).abs() < 0.001 {
        performed
    } else {
        // A low speaking voice can hold 130 Hz cleanly. A higher voice
        // can turn creaky there, so use its own predicted register.
        let floor = (0.85 * controls.reference).clamp(130.0, 180.0);
        performed.clamp(hz.min(floor), hz.max(340.0))
    };
    (native, performed)
}

fn expand(encoding: &Encoding) -> Vec<f32> {
    let mut features = Vec::with_capacity(CHANNELS * encoding.f0.len() / 2);
    for row in encoding.tokens.chunks_exact(encoding.durations.len()) {
        for (&value, &duration) in row.iter().zip(&encoding.durations) {
            features.extend(std::iter::repeat_n(value, duration));
        }
    }
    features
}

//! A single performance curve runs from conversational inflection to melody.
//! Only the target changes. There is no switch of oscillators or crossfade
//! between two recordings when a speaker starts to sing.

mod hold;
mod speech;
#[cfg(test)]
mod tests;

use std::f32::consts::TAU;

use crate::{midi_to_hz, Curve};

use super::ipa::{Phonation, Phone};
use super::movements::{self, Targets};
use super::timing::{schedule, Span, Timing};
use super::{Landmarks, Performance, RowTimes, Score, Segment, Syllable, Voice, SAMPLE_RATE};

/// One control sample per millisecond. Interpolation keeps the oscillator
/// continuous and makes even a densely edited phrase cheap to audition.
const STEP: usize = SAMPLE_RATE as usize / 1000;
const VIBRATO_ONSET: f32 = 0.13;

pub(super) struct Plan {
    pub performance: Performance,
    pub spans: Vec<Span>,
    pub samples: usize,
    frames: Vec<Controls>,
}

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Controls {
    pub hz: f32,
    pub gain: f32,
    pub breath: f32,
    pub roughness: f32,
    pub tension: f32,
    pub metal: f32,
    pub density: f32,
    pub twang: f32,
    pub song: f32,
    /// Strength of the resonance change in the voiced core of a long note.
    pub support: f32,
    /// Current pitch displacement due to vibrato alone, in semitones.
    pub vibrato_offset: f32,
    /// Written depth in semitones and rate in Hz, before any note shapes them.
    pub vibrato_depth: f32,
    pub vibrato_rate: f32,
    /// Natural speech supplies the residual inflection around this register.
    pub reference: f32,
    pub inflection: f32,
}

impl Controls {
    fn blend(self, b: Self, amount: f32) -> Self {
        let mix = |a, b| a + amount * (b - a);
        Self {
            hz: mix(self.hz, b.hz),
            gain: mix(self.gain, b.gain),
            breath: mix(self.breath, b.breath),
            roughness: mix(self.roughness, b.roughness),
            tension: mix(self.tension, b.tension),
            metal: mix(self.metal, b.metal),
            density: mix(self.density, b.density),
            twang: mix(self.twang, b.twang),
            song: mix(self.song, b.song),
            support: mix(self.support, b.support),
            vibrato_offset: mix(self.vibrato_offset, b.vibrato_offset),
            vibrato_depth: mix(self.vibrato_depth, b.vibrato_depth),
            vibrato_rate: mix(self.vibrato_rate, b.vibrato_rate),
            reference: mix(self.reference, b.reference),
            inflection: mix(self.inflection, b.inflection),
        }
    }
}

impl Plan {
    pub fn new(
        score: &Score,
        phones: &[Phone],
        natural: Option<&[Timing]>,
    ) -> Result<Self, String> {
        let mut schedule = schedule(score, phones, natural)?;
        let mut notices = Vec::new();
        let timing = Landmarks::new(score, phones, &mut schedule, &mut notices)?;
        let spans = schedule.spans;
        let samples = timing.samples;
        let mut targets = defaults(score, &timing);
        let movements = if let Some(notation) = &score.notation {
            movements::apply(notation, &timing, &mut targets, STEP, &mut notices)?
        } else {
            Vec::new()
        };
        finish_offsets(score, phones, &spans, &mut targets, &mut notices);
        // On a neural take the measured pitch already carries the prosody.
        let speech = natural
            .is_none()
            .then(|| speech::contour(phones, &spans, &targets));
        let mut frames = Vec::with_capacity(targets.len() + 1);
        let mut vibrato = Vibrato::new(score.voice.vibrato_rate);
        for (index, (&span, p)) in spans.iter().zip(phones).enumerate() {
            let end = span.end.div_ceil(STEP);
            let gesture = match &score.segments[p.block] {
                Segment::Syllable(syllable) if !p.pause() => Some(Gesture {
                    voice: &score.voice,
                    syllable,
                    row: &timing.rows[p.block],
                    previous: p
                        .block
                        .checked_sub(1)
                        .and_then(|i| pitches(score, i).last().copied()),
                    next: pitches(score, p.block + 1).first().copied(),
                    natural: natural.map(|timing| timing[index].register),
                    hold: hold::Hold::new(
                        score,
                        p,
                        span,
                        syllable,
                        &timing.rows[p.block],
                        &movements,
                        phones.get(index + 1).is_none_or(Phone::pause),
                    ),
                }),
                _ => None,
            };
            while frames.len() < end {
                let i = frames.len();
                let target = targets[i];
                let sample = i * STEP;
                let phase = vibrato.phase(sample, target.vibrato_rate);
                frames.push(match &gesture {
                    Some(gesture) => gesture.at(
                        sample,
                        p,
                        target,
                        phase,
                        speech.as_ref().map(|speech| speech[i]),
                    ),
                    None => Controls {
                        gain: amplitude(target.gain),
                        ..Controls::default()
                    },
                });
            }
        }
        // Blend across a phone or syllable edit, but never drag pitch across
        // a breath or a rest. Filtering in both directions preserves alignment.
        for run in frames.split_mut(|frame| frame.hz == 0.0) {
            if run.is_empty() {
                continue;
            }
            for i in 1..run.len() {
                run[i] = run[i - 1].blend(run[i], 0.30);
            }
            for i in (0..run.len() - 1).rev() {
                run[i] = run[i + 1].blend(run[i], 0.30);
            }
        }
        frames.push(*frames.last().expect("nonempty timeline"));
        Ok(Self {
            performance: Performance {
                timing,
                movements,
                notices,
            },
            spans,
            samples,
            frames,
        })
    }

    /// Move the existing control clock with each articulation. Only the
    /// renderer consumes this retimed plan. Written landmarks belong to
    /// the original score and stay on its clock.
    pub(super) fn retime(&mut self, durations: &[usize]) -> Result<(), String> {
        if durations.len() != self.spans.len() {
            return Err(format!(
                "motion needs {} articulation durations, got {}",
                self.spans.len(),
                durations.len()
            ));
        }
        let limit = (super::validate::MAX_SECONDS * f64::from(SAMPLE_RATE)) as usize;
        let mut total = 0;
        for (&length, span) in durations.iter().zip(&self.spans) {
            if length == 0 || length > limit - total {
                return Err("motion needs positive durations totalling at most 120 seconds".into());
            }
            if span.offglide_samples.is_some_and(|glide| glide >= length) {
                return Err("a motion interval is shorter than its written glide".into());
            }
            total += length;
        }
        if total == self.samples
            && durations
                .iter()
                .zip(&self.spans)
                .all(|(&length, span)| length == span.end - span.start)
        {
            return Ok(());
        }
        let mut frames = Vec::with_capacity(total.div_ceil(STEP) + 1);
        let mut start = 0;
        for (&length, span) in durations.iter().zip(&self.spans) {
            while frames.len() * STEP < start + length {
                let elapsed = frames.len() * STEP - start;
                let old = elapsed as u64 * (span.end - span.start) as u64 / length as u64;
                frames.push(self.controls(span.start + old as usize));
            }
            start += length;
        }
        frames.push(self.controls(self.samples - 1));
        let mut start = 0;
        for (&length, span) in durations.iter().zip(&mut self.spans) {
            span.start = start;
            start += length;
            span.end = start;
        }
        self.frames = frames;
        self.samples = total;
        Ok(())
    }

    pub fn controls(&self, sample: usize) -> Controls {
        let i = sample.min(self.samples - 1) / STEP;
        let a = self.frames[i];
        let b = self.frames[i + 1];
        if a.hz == 0.0 || b.hz == 0.0 {
            return a;
        }
        a.blend(b, (sample % STEP) as f32 / STEP as f32)
    }

    /// Incremental sequential cursor starting at `start_sample`, avoiding
    /// per-sample division, modulo, and bounds checks during span rendering.
    pub fn controls_cursor(&self, start_sample: usize) -> ControlsCursor<'_> {
        let last_sample = self.samples.saturating_sub(1);
        let s = start_sample.min(last_sample);
        let frame = s / STEP;
        let sub = s % STEP;
        let a = self.frames[frame];
        let b = self.frames[frame + 1];
        ControlsCursor {
            frames: &self.frames,
            last_frame: last_sample / STEP,
            last_sub: last_sample % STEP,
            frame,
            sub,
            a,
            b,
            interpolate: a.hz != 0.0 && b.hz != 0.0,
        }
    }
}

pub(super) struct ControlsCursor<'a> {
    frames: &'a [Controls],
    last_frame: usize,
    last_sub: usize,
    frame: usize,
    sub: usize,
    a: Controls,
    b: Controls,
    interpolate: bool,
}

impl ControlsCursor<'_> {
    #[inline(always)]
    pub(super) fn next(&mut self) -> Controls {
        let out = if self.interpolate && self.sub != 0 {
            self.a.blend(self.b, self.sub as f32 * (1.0 / STEP as f32))
        } else {
            self.a
        };
        if self.frame < self.last_frame || self.sub < self.last_sub {
            self.sub += 1;
            if self.sub == STEP {
                self.sub = 0;
                self.frame += 1;
                self.a = self.frames[self.frame];
                self.b = self.frames[self.frame + 1];
                self.interpolate = self.a.hz != 0.0 && self.b.hz != 0.0;
            }
        }
        out
    }
}

fn seconds(samples: usize) -> f64 {
    samples as f64 / f64::from(SAMPLE_RATE)
}

fn amplitude(db: f32) -> f32 {
    10.0_f32.powf(db.clamp(-110.0, 30.0) / 20.0)
}

fn pitches(score: &Score, index: usize) -> &[f32] {
    match score.segments.get(index) {
        Some(Segment::Syllable(s)) => &s.pitch,
        _ => &[],
    }
}

/// Start from the singer and the written notes. Local curves retain their
/// original beat even while a consonant sounds before that beat.
fn defaults(score: &Score, timing: &Landmarks) -> Vec<Targets> {
    let mut frames = Vec::with_capacity(timing.samples.div_ceil(STEP));
    for (row, segment) in timing.rows.iter().zip(&score.segments) {
        while frames.len() * STEP < row.end {
            let sample = frames.len() * STEP;
            let global = seconds(sample);
            let local = seconds(sample.saturating_sub(row.beat));
            frames.push(match segment {
                Segment::Syllable(s) => Targets::at(score, s, global, local),
                Segment::Rest(_) => Targets {
                    vibrato_rate: score.voice.vibrato_rate,
                    ..Targets::default()
                },
                Segment::Inhale { gain, .. } => Targets {
                    gain: score.gain.at(global) + gain,
                    vibrato_rate: score.voice.vibrato_rate,
                    ..Targets::default()
                },
            });
        }
    }
    frames
}

impl Targets {
    fn at(score: &Score, s: &Syllable, global: f64, local: f64) -> Self {
        let v = &score.voice;
        let value = |block: &Option<Curve>, phrase: &Option<Curve>, fallback: f32| {
            if let Some(curve) = block {
                curve.at(local)
            } else if let Some(curve) = phrase {
                curve.at(global)
            } else {
                fallback
            }
        };
        let sing = !s.pitch.is_empty() || (score.singing && score.notation.is_none());
        let [metal, density, twang] = s
            .mode
            .as_ref()
            .or(v.mode.as_ref())
            .and_then(|name| mode(name))
            .unwrap_or([0.0, 0.5, 0.0]);
        Self {
            sung: value(&s.sung, &score.sung, f32::from(sing)),
            gain: score.gain.at(global) + s.gain.at(local),
            bend: score.bend.at(global) + s.bend.at(local),
            vibrato: s.vibrato.as_ref().map_or(v.vibrato, |c| c.at(local)),
            vibrato_rate: s
                .vibrato_rate
                .as_ref()
                .map_or(v.vibrato_rate, |c| c.at(local)),
            breath: s
                .breath
                .as_ref()
                .map_or_else(|| v.breath.at(global), |c| c.at(local)),
            roughness: s.roughness.as_ref().map_or(v.roughness, |c| c.at(local)),
            tension: s
                .tension
                .as_ref()
                .map_or_else(|| v.tension.at(global), |c| c.at(local)),
            metal: value(&s.metal, &v.metal, metal),
            density: value(&s.density, &v.density, density),
            twang: value(&s.twang, &v.twang, twang),
        }
    }
}

/// Offsets add across layers. Include the phone edit before applying limits,
/// so equal and opposite edits cancel even near the limit.
fn finish_offsets(
    score: &Score,
    phones: &[Phone],
    spans: &[Span],
    targets: &mut [Targets],
    notices: &mut Vec<String>,
) {
    let mut limited_gain = false;
    let mut limited_bend = false;
    for (p, span) in phones.iter().zip(spans) {
        let range = span.start.div_ceil(STEP)..span.end.div_ceil(STEP);
        for t in &mut targets[range] {
            if let Some(edit) = p.edit {
                t.bend += edit.bend;
                t.gain += edit.gain;
            }
            if score.notation.is_some() {
                if !(-96.0..=24.0).contains(&t.gain) {
                    if !limited_gain {
                        notices.push(format!(
                            "{} reached the gain limit",
                            score.location(p.block)
                        ));
                        limited_gain = true;
                    }
                    t.gain = t.gain.clamp(-96.0, 24.0);
                }
                if !(-24.0..=24.0).contains(&t.bend) {
                    if !limited_bend {
                        notices.push(format!(
                            "{} reached the bend limit",
                            score.location(p.block)
                        ));
                        limited_bend = true;
                    }
                    t.bend = t.bend.clamp(-24.0, 24.0);
                }
            }
        }
    }
}

/// Metal, density and twang of a named mode.
pub(super) fn mode(name: &str) -> Option<[f32; 3]> {
    lovelace_voice::Colour::mode(name).map(|c| [c.metal, c.density, c.twang])
}

struct Gesture<'a> {
    voice: &'a Voice,
    syllable: &'a Syllable,
    row: &'a RowTimes,
    previous: Option<f32>,
    next: Option<f32>,
    natural: Option<f32>,
    hold: Option<hold::Hold>,
}

/// Integrate deviations from the singer's rate. Multiplying time by the
/// current rate would transpose the whole past and jump at each new knot.
struct Vibrato {
    rate: f32,
    previous: f64,
    cycles: f64,
}

impl Vibrato {
    fn new(rate: f32) -> Self {
        Self {
            rate,
            previous: 0.0,
            cycles: 0.0,
        }
    }

    fn phase(&mut self, sample: usize, rate: f32) -> f32 {
        let delta = f64::from(rate - self.rate);
        if sample > 0 {
            self.cycles += (self.previous + delta) * 0.5 * seconds(STEP);
        }
        self.previous = delta;
        let t = seconds(sample) as f32;
        TAU * (self.rate * t + self.cycles as f32) + 0.22 * (t * 4.1).sin()
    }
}

/// Small, faster motions independent of the regular vibrato. Slowly varying
/// phases prevent a short repeating pattern while preserving repeatable takes.
fn fine_motion(t: f32) -> f32 {
    0.45 * (TAU * 10.9 * t + 0.63 * (t * 6.7).sin()).sin()
        + 0.38 * (TAU * 13.6 * t + 1.9 * (t * 4.4).sin()).sin()
        + 0.17 * (TAU * 18.8 * t + 0.3).sin()
}

impl Gesture<'_> {
    fn at(
        &self,
        sample: usize,
        phone: &Phone,
        mut target: Targets,
        mut phase: f32,
        speech: Option<speech::Frame>,
    ) -> Controls {
        let written = (target.vibrato, target.vibrato_rate);
        let support = self
            .hold
            .as_ref()
            .map_or(0.0, |hold| hold.shape(sample, &mut target, &mut phase));
        let s = self.syllable;
        let v = self.voice;
        let song = target.sung;
        let natural = self.natural.unwrap_or(50.0);
        let base = v.speaking_pitch(natural);
        let mut spoken = base + 1.8 * s.emphasis;
        if let Some(speech) = speech {
            let range = v.profile.map_or(1.0, |profile| profile.intonation());
            spoken += speech.pitch * v.drift * range;
        }
        let (melody, depth) = self.melody(sample, base, target.vibrato);
        let vibrato = depth * phase.sin();
        let vibrato_gain = self.hold.as_ref().map_or(1.0, |hold| {
            hold.vibrato(&mut target, support * depth, phase)
        });
        let midi = spoken + song * (melody + vibrato - spoken) + target.bend;
        let mut gain = target.gain + 4.0 * s.emphasis;
        let mut tension = target.tension + 0.19 * s.emphasis + song * vibrato * 0.12;
        let mut breath = target.breath;
        if let Some(speech) = speech {
            let sung_accent = 1.5 * phone.stress;
            let amount = (1.0 - song) * v.drift.min(1.0);
            let spoken = speech.gain + 6.05 * speech.accent;
            gain += sung_accent + amount * (spoken - sung_accent);
            tension += amount * (0.29 * speech.accent - 0.10 - 0.12 * speech.release);
            // Ease off the last few pulses. An explicit phone edit below
            // still owns the breath level of that sound.
            breath += amount * 0.13 * speech.release * (1.0 - breath);
        }
        // Small fluctuations in loudness and spectral tilt follow the vibrato.
        gain += song * vibrato * 1.4 * vibrato_gain;
        let mut roughness = target.roughness;
        // IPA describes a quality. A numeric edit can specify its exact depth.
        match phone.phonation {
            Phonation::Breathy => breath = breath.max(0.28),
            Phonation::Creaky => roughness = roughness.max(0.65),
            Phonation::Modal => {}
        }
        Controls {
            hz: midi_to_hz(midi.clamp(24.0, 96.0)),
            reference: midi_to_hz(natural),
            inflection: (1.0 - song) * v.drift,
            gain: amplitude(gain),
            breath: phone.edit.and_then(|e| e.breath).unwrap_or(breath),
            roughness: phone.edit.and_then(|e| e.roughness).unwrap_or(roughness),
            tension: tension.clamp(-1.0, 1.0),
            metal: target.metal,
            density: target.density,
            twang: target.twang,
            song,
            support,
            vibrato_offset: vibrato * song,
            vibrato_depth: written.0,
            vibrato_rate: written.1,
        }
    }

    fn melody(&self, sample: usize, base: f32, depth: f32) -> (f32, f32) {
        let s = self.syllable;
        let voice = self.voice;
        let changes = self.row.notes.get(1..).unwrap_or_default();
        let slot = changes.partition_point(|&change| change <= sample);
        let mut target = s.pitch.get(slot).copied().unwrap_or(base);
        let from = if slot > 0 {
            Some(s.pitch[slot - 1])
        } else {
            self.previous
        };
        let to = if slot + 1 < s.pitch.len() {
            Some(s.pitch[slot + 1])
        } else {
            self.next
        };
        let left = if slot == 0 {
            self.row.start
        } else {
            changes[slot - 1]
        };
        let right = changes.get(slot).copied().unwrap_or(self.row.end);
        let since = seconds(sample - left) as f32;
        let until = seconds(right - sample) as f32;
        let glide = s.glide.unwrap_or(voice.glide) as f32;
        if glide > 0.0 {
            let half = (0.5 * glide).min(0.44 * (since + until));
            let duration = half.max(0.000_01);
            let previous = from.unwrap_or(target - 0.9);
            let up = target - previous;
            let down = to.unwrap_or(target) - target;
            target -= 0.5 * up * (1.0 - smooth(since / duration));
            target += 0.5 * down * (1.0 - smooth(until / duration));
            target += voice.overshoot * (up * 0.075).clamp(-0.42, 0.42) * pulse(since, duration);
            target -=
                voice.preparation * (down * 0.045).clamp(-0.26, 0.26) * pulse(until, duration);
        }
        let t = seconds(sample) as f32;
        let age = seconds(sample.saturating_sub(self.row.vowel.unwrap_or(self.row.start))) as f32;
        let delay = voice.vibrato_delay as f32;
        let depth = depth * smooth((age - delay) / VIBRATO_ONSET);
        let residual = 0.047 * (t * 9.3).sin() + 0.022 * (t * 19.7 + 0.6).sin();
        target += voice.drift * residual;
        if voice.fluctuation > 0.0 {
            target += voice.fluctuation * fine_motion(t);
        }
        (target, depth)
    }
}

fn pulse(t: f32, half_glide: f32) -> f32 {
    let phase = (t - half_glide) / 0.095;
    if (0.0..1.0).contains(&phase) {
        (std::f32::consts::PI * phase).sin().powi(2)
    } else {
        0.0
    }
}

pub(super) fn smooth(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

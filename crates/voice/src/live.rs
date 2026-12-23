//! Play a voice by hand. A [`Line`] holds the movements for some words at
//! their natural pace. A [`Player`] moves through it as the performer asks,
//! at any speed, and applies every control to the very next cycle. It
//! allocates nothing while it sounds.

use crate::bank::{band_hz, BANDS};
use crate::context::{class, glides, Class};
use crate::motion::{between, Slot, HOP};
use crate::{
    Colour, Ear, Effort, Life, Moment, Mood, Palette, Shape, Sound, Throat, Voice, SAMPLE_RATE,
};

const RATE: f32 = SAMPLE_RATE as f32;
/// Strong vowels sit a little below full scale.
const LEVEL: f32 = -14.0;
/// Notes aren't known in advance. Prefer takes a little above the middle of
/// the register, in octaves.
const SUNG_NOTE: f32 = 0.25;
/// Seconds to settle on the usual shape of a vowel.
const SETTLE: f32 = 0.11;

/// One syllable, in samples from the start of a line.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Beat {
    pub start: usize,
    /// Where a held note waits.
    pub hold: usize,
    pub end: usize,
    /// Its sounds, counted from the start of the line.
    pub first: usize,
    pub last: usize,
}

/// One way of moving through the words.
#[derive(Clone, Debug, Default)]
pub struct Track {
    pub shapes: Vec<Shape>,
    pub beats: Vec<Beat>,
    /// How the speaker usually holds the vowel of each beat.
    waits: Vec<Shape>,
}

/// Words ready to be played.
#[derive(Clone, Debug, Default)]
pub struct Line {
    pub spoken: Track,
    /// Its vowels had time to reach their shape, so a note can rest there.
    pub sung: Track,
}

impl Line {
    /// Choosing the movements takes a few milliseconds. Do it away from the
    /// audio thread.
    pub fn new(voice: &Voice, sounds: &[Sound]) -> Self {
        let sung: Vec<Sound> = sounds
            .iter()
            .map(|sound| Sound {
                note: Some(SUNG_NOTE),
                ..sound.clone()
            })
            .collect();
        Self {
            spoken: Track::new(voice, sounds),
            sung: Track::new(voice, &sung),
        }
    }

    /// The line as plain numbers, to send to another thread or process.
    pub fn to_floats(&self) -> Vec<f32> {
        let mut out = Vec::new();
        for track in [&self.spoken, &self.sung] {
            out.push(track.beats.len() as f32);
            out.push(track.shapes.len() as f32);
            for beat in &track.beats {
                out.extend(
                    [beat.start, beat.hold, beat.end, beat.first, beat.last].map(|x| x as f32),
                );
            }
            for shape in track.shapes.iter().chain(&track.waits) {
                write(&mut out, shape);
            }
        }
        out
    }

    pub fn from_floats(floats: &[f32]) -> Option<Self> {
        let mut floats = floats.iter().copied();
        let mut track = || {
            let beats = floats.next()? as usize;
            let shapes = floats.next()? as usize;
            let waits = beats;
            let beats = (0..beats)
                .map(|_| {
                    let mut next = || floats.next().map(|x| x as usize);
                    Some(Beat {
                        start: next()?,
                        hold: next()?,
                        end: next()?,
                        first: next()?,
                        last: next()?,
                    })
                })
                .collect::<Option<_>>()?;
            let mut some = |count: usize| -> Option<Vec<Shape>> {
                (0..count).map(|_| read(&mut floats)).collect()
            };
            Some(Track {
                beats,
                shapes: some(shapes)?,
                waits: some(waits)?,
            })
        };
        Some(Self {
            spoken: track()?,
            sung: track()?,
        })
    }
}

fn write(out: &mut Vec<f32>, shape: &Shape) {
    out.extend(shape.spectrum);
    out.extend(shape.air);
    out.extend([shape.pitch, shape.push, shape.force, shape.breath]);
    out.push(f32::from(u8::from(shape.voiced)));
}

fn read(floats: &mut impl Iterator<Item = f32>) -> Option<Shape> {
    let mut shape = Shape::default();
    for slot in shape.spectrum.iter_mut().chain(&mut shape.air) {
        *slot = floats.next()?;
    }
    shape.pitch = floats.next()?;
    shape.push = floats.next()?;
    shape.force = floats.next()?;
    shape.breath = floats.next()?;
    shape.voiced = floats.next()? > 0.5;
    Some(shape)
}

impl Track {
    fn new(voice: &Voice, sounds: &[Sound]) -> Self {
        let bank = &voice.0;
        let pause = voice.sound("pau").unwrap_or(0);
        let quiet = Sound {
            symbol: pause,
            word: usize::MAX,
            stress: -1,
            lean: 0.0,
            function: false,
            punctuation: None,
            mood: Mood::default(),
            note: None,
        };
        let mut all = vec![quiet.clone()];
        all.extend(sounds.iter().cloned());
        all.push(quiet);
        let performance = voice.perform(&all);
        let mut slots = Vec::with_capacity(all.len());
        let mut start = 0;
        for (i, sound) in all.iter().enumerate() {
            let seconds = if sound.symbol != pause {
                performance.seconds(i)
            } else if i == 0 {
                0.02
            } else if i + 1 == all.len() {
                0.12
            } else if matches!(all[i - 1].punctuation, Some('.' | '!' | '?')) {
                0.42
            } else {
                0.22
            };
            let end = start + (seconds * f64::from(SAMPLE_RATE)) as usize;
            slots.push(Slot {
                start,
                end,
                turn: None,
            });
            start = end;
        }
        let shapes = performance.trace(&slots, start);
        let names: Vec<&str> = all
            .iter()
            .map(|s| bank.names[usize::from(s.symbol)].as_str())
            .collect();
        let beats = beats(&names, &slots, &shapes);
        let nuclei = (0..all.len()).filter(|&i| class(names[i]).vowel());
        let waits = nuclei
            .zip(&beats)
            .map(|(i, beat)| {
                let own = shapes[beat.hold / HOP];
                let next = all.get(i + 1).filter(|next| next.word == all[i].word);
                let usual = bank.usually(all[i].symbol, next.map(|next| next.symbol));
                usual.map_or(own, |usual| usual.at(0.0).like(&own))
            })
            .collect();
        Self {
            beats,
            shapes,
            waits,
        }
    }

    /// Length at the natural pace.
    pub fn samples(&self) -> usize {
        self.shapes.len().saturating_sub(1) * HOP
    }
}

/// Split consonants between syllables. One goes with the vowel after it,
/// and a longer cluster is shared.
fn beats(names: &[&str], slots: &[Slot], shapes: &[Shape]) -> Vec<Beat> {
    let kinds: Vec<Class> = names.iter().map(|n| class(n)).collect();
    let nuclei: Vec<usize> = (0..names.len()).filter(|&i| kinds[i].vowel()).collect();
    let mut beats: Vec<Beat> = Vec::with_capacity(nuclei.len());
    for (k, &i) in nuclei.iter().enumerate() {
        let previous = k.checked_sub(1).map_or(0, |k| nuclei[k] + 1);
        let between = &kinds[previous..i];
        let onset = match between.iter().rposition(|&c| c == Class::Pause) {
            Some(rest) => previous + rest + 1,
            None if k == 0 => previous,
            None => previous + between.len() / 2,
        };
        let start = slots[onset.min(i)].start;
        if let Some(last) = beats.last_mut() {
            last.end = start;
            last.last = onset.min(i);
            if let Some(rest) = between.iter().position(|&c| c == Class::Pause) {
                last.end = slots[previous + rest].start + 6 * HOP;
                last.last = previous + rest;
            }
        }
        let slot = slots[i];
        let length = slot.end - slot.start;
        // Wait where the mouth is steady, and before a diphthong turns.
        let range = if glides(names[i]) {
            (0.24, 0.42)
        } else {
            (0.35, 0.65)
        };
        let first = slot.start + (length as f32 * range.0) as usize;
        let last = slot.start + (length as f32 * range.1) as usize;
        let hold = (first / HOP..=last / HOP)
            .filter(|&f| f > 0 && f + 1 < shapes.len())
            .min_by(|&a, &b| motion(shapes, a).total_cmp(&motion(shapes, b)))
            .map_or(first, |f| f * HOP);
        beats.push(Beat {
            start,
            hold,
            end: slots[slots.len() - 1].end,
            first: onset.min(i),
            last: slots.len() - 1,
        });
    }
    // The line starts with a silence that the caller didn't ask for.
    for beat in &mut beats {
        beat.first = beat.first.saturating_sub(1);
        beat.last = beat.last.saturating_sub(1);
    }
    beats
}

fn motion(shapes: &[Shape], frame: usize) -> f32 {
    let (a, b) = (&shapes[frame - 1], &shapes[frame + 1]);
    // A singer waits where the sound is strongest and stillest.
    let still: f32 = (4..40).map(|i| (a.spectrum[i] - b.spectrum[i]).abs()).sum();
    still + if a.voiced && b.voiced { 0.0 } else { 1e6 }
}

/// Everything under the performer's hands. All of it can change at any time.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Touch {
    pub colour: Colour,
    /// dB.
    pub level: f32,
    /// Semitones added to the voice, in speech and song.
    pub bend: f32,
    /// Range of the spoken melody. Zero is a monotone, one natural.
    pub intonation: f32,
    /// Speed of speech. One is natural and zero holds the sound.
    pub pace: f32,
    /// Vibrato depth in semitones and rate in Hz.
    pub vibrato: f32,
    pub vibrato_rate: f32,
    /// Seconds to travel between notes.
    pub glide: f32,
}

impl Default for Touch {
    fn default() -> Self {
        Self {
            colour: Colour::default(),
            level: 0.0,
            bend: 0.0,
            intonation: 1.0,
            pace: 1.0,
            vibrato: 0.4,
            vibrato_rate: 5.5,
            glide: 0.07,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Motion {
    Rest,
    /// Straight through the line, as speech.
    Speak,
    /// Toward the middle of a syllable, then wait there.
    Sing {
        beat: usize,
    },
    /// From the middle of a syllable to its end.
    Leave {
        beat: usize,
    },
    /// The mouth follows the performer.
    Mouth,
    /// Mouth and folds follow what the ear hears.
    Mirror,
}

pub struct Player {
    palette: Palette,
    /// Away from here only while it renders.
    throat: Option<Throat>,
    register: f32,
    line: Line,
    vowels: Vowels,
    touch: Touch,
    /// What the body has reached so far.
    reached: Touch,
    motion: Motion,
    playhead: f32,
    next_beat: usize,
    /// Sung pitch in octaves above 1 Hz, and where it is going.
    note: f32,
    target: f32,
    song: f32,
    since_note: f32,
    /// Seconds spent waiting on a vowel.
    waited: f32,
    /// The note came out of a silence.
    fresh: bool,
    phase: f32,
    clock: f32,
    gate: f32,
    mouth: (f32, f32),
    mouth_now: (f32, f32),
    from: Option<Shape>,
    fade: f32,
    last: Shape,
    ear: Ear,
    /// The two latest shapes from the ear, and samples since the second.
    heard: [Shape; 2],
    since_heard: f32,
    /// A key gives the note while the mouth follows the ear.
    keyed: bool,
    looped: bool,
    /// The last sound was speech, so a dying breath stays on that track.
    spoke: bool,
}

/// What a player needs to know about someone, apart from their words.
pub struct Person {
    register: f32,
    vowels: Vowels,
}

impl Person {
    pub fn new(voice: &Voice) -> Self {
        Self {
            register: voice.register(),
            vowels: Vowels::new(voice),
        }
    }

    pub fn to_floats(&self) -> Vec<f32> {
        let mut out = vec![self.register, self.vowels.places.len() as f32];
        for (x, y, shape, formants) in &self.vowels.places {
            out.extend([*x, *y]);
            out.extend(formants);
            write(&mut out, shape);
        }
        out
    }

    pub fn from_floats(floats: &[f32]) -> Option<Self> {
        let mut floats = floats.iter().copied();
        let register = floats.next().filter(|hz| *hz > 20.0)?;
        let count = floats.next()? as usize;
        let places = (0..count.min(CHART.len()))
            .map(|_| {
                let (x, y) = (floats.next()?, floats.next()?);
                let formants = [floats.next()?, floats.next()?, floats.next()?];
                Some((x, y, read(&mut floats)?, formants))
            })
            .collect::<Option<_>>()?;
        Some(Self {
            register,
            vowels: Vowels { places },
        })
    }
}

impl Player {
    pub fn new(voice: &Voice) -> Self {
        Self::with(Person::new(voice))
    }

    pub fn with(person: Person) -> Self {
        Self {
            palette: Palette::default(),
            throat: Some(Throat::new()),
            register: person.register,
            line: Line::default(),
            vowels: person.vowels,
            touch: Touch::default(),
            reached: Touch::default(),
            motion: Motion::Rest,
            playhead: 0.0,
            next_beat: 0,
            note: person.register.log2(),
            target: person.register.log2(),
            song: 0.0,
            since_note: 0.0,
            waited: 0.0,
            fresh: true,
            phase: 0.0,
            clock: 0.0,
            gate: 0.0,
            mouth: (0.5, 0.5),
            mouth_now: (0.5, 0.5),
            from: None,
            fade: 0.0,
            last: Shape::default(),
            ear: Ear::new(person.register),
            heard: [Shape::default(); 2],
            since_heard: 0.0,
            keyed: false,
            looped: false,
            spoke: false,
        }
    }

    /// Put other words in the mouth. Returns the old line, so the audio
    /// thread doesn't have to free it.
    pub fn load(&mut self, line: Line) -> Line {
        self.ease();
        self.motion = Motion::Rest;
        self.playhead = 0.0;
        self.next_beat = 0;
        std::mem::replace(&mut self.line, line)
    }

    pub fn touch(&mut self) -> &mut Touch {
        &mut self.touch
    }

    /// Say the whole line, from the start.
    pub fn speak(&mut self, looped: bool) {
        self.ease();
        self.playhead = 0.0;
        self.looped = looped;
        self.spoke = true;
        self.motion = Motion::Speak;
    }

    /// Sing the next syllable on a note and hold it. Words repeat from the
    /// start of the line after the last one.
    pub fn note_on(&mut self, hz: f32) {
        self.target = hz.clamp(40.0, 1400.0).log2();
        if self.motion == Motion::Mirror {
            if !self.keyed {
                // Leave from the pitch of the person's own voice.
                self.note = self.register.log2() + self.last.pitch;
                self.since_note = 0.0;
                self.fresh = false;
            }
            self.keyed = true;
            return;
        }
        if matches!(self.motion, Motion::Rest | Motion::Speak) || self.gate < 0.05 {
            // A fresh note starts just below and settles.
            self.note = self.target - 0.04;
            self.fresh = true;
        } else {
            self.fresh = false;
        }
        self.since_note = 0.0;
        if self.motion == Motion::Mouth && self.line.sung.beats.is_empty() {
            return;
        }
        if self.line.sung.beats.is_empty() {
            self.motion = Motion::Mouth;
            return;
        }
        self.ease();
        let beat = self.next_beat % self.line.sung.beats.len();
        self.next_beat = beat + 1;
        self.spoke = false;
        self.playhead = self.line.sung.beats[beat].start as f32;
        self.waited = 0.0;
        self.motion = Motion::Sing { beat };
    }

    /// Change the note without a new syllable.
    pub fn slide(&mut self, hz: f32) {
        self.target = hz.clamp(40.0, 1400.0).log2();
        // A slur keeps the breath and most of the vibrato going.
        self.since_note = self.since_note.min(0.45);
        self.fresh = false;
    }

    /// Close the syllable.
    pub fn note_off(&mut self) {
        self.motion = match self.motion {
            Motion::Sing { beat } => {
                // Back from the usual vowel to the one on its way out.
                self.ease();
                Motion::Leave { beat }
            }
            Motion::Mouth => Motion::Rest,
            other => other,
        };
        self.keyed = false;
    }

    /// Follow a person's voice, given to [`Player::hear`]. Colour, bend and
    /// intonation reshape it on the way. A held note turns speech into song.
    pub fn mirror(&mut self, on: bool) {
        if on && self.motion != Motion::Mirror {
            self.ease();
            self.keyed = false;
            self.heard = [Shape::default(); 2];
            self.ear.meet();
            self.motion = Motion::Mirror;
        } else if !on && self.motion == Motion::Mirror {
            self.motion = Motion::Rest;
        }
    }

    /// Sound from a microphone at 24 kHz. Give it as many samples as the
    /// next call to [`Player::render`] will make. The mirror answers
    /// [`crate::LAG`] + [`crate::LATENCY`] samples later, about 36 ms.
    pub fn hear(&mut self, input: &[f32]) {
        let (heard, since) = (&mut self.heard, &mut self.since_heard);
        self.ear.hear(input, |shape| {
            heard[0] = heard[0].toward(&heard[1], (*since / HOP as f32).min(1.0));
            heard[1] = shape;
            *since = 0.0;
        });
    }

    /// Open the mouth freely. `x` runs from front (0) to back (1), `y` from
    /// closed (0) to open (1).
    pub fn mouth(&mut self, x: f32, y: f32) {
        self.mouth = (x.clamp(0.0, 1.0), y.clamp(0.0, 1.0));
        if self.motion != Motion::Mouth {
            self.ease();
            self.mouth_now = self.mouth;
            self.motion = Motion::Mouth;
        }
    }

    pub fn stop(&mut self) {
        self.motion = Motion::Rest;
    }

    /// The next note sings this syllable.
    pub fn seek(&mut self, beat: usize) {
        self.next_beat = beat;
    }

    /// The syllable under way, for a display.
    pub fn beat(&self) -> Option<usize> {
        let at = self.playhead as usize;
        match self.motion {
            Motion::Sing { beat } | Motion::Leave { beat } => Some(beat),
            Motion::Speak => self.line.spoken.beats.iter().rposition(|b| b.start <= at),
            Motion::Rest | Motion::Mouth | Motion::Mirror => None,
        }
    }

    /// Jump to a place in the spoken line, from 0 to 1. With a pace of zero
    /// this scrubs through the words by hand.
    pub fn scrub(&mut self, place: f32) {
        if self.motion != Motion::Speak {
            self.ease();
            self.spoke = true;
            self.motion = Motion::Speak;
        }
        self.playhead = place.clamp(0.0, 1.0) * self.line.spoken.samples() as f32;
    }

    /// Position in the line from 0 to 1, for a display.
    pub fn progress(&self) -> f32 {
        self.playhead / self.track().samples().max(1) as f32
    }

    fn track(&self) -> &Track {
        if self.spoke {
            &self.line.spoken
        } else {
            &self.line.sung
        }
    }

    pub fn active(&self) -> bool {
        self.gate > 0.001
    }

    /// How strongly it sounds, from 0 to 1, for a display.
    pub fn presence(&self) -> f32 {
        let level = self.last.spectrum[3..32]
            .iter()
            .copied()
            .fold(-60.0, f32::max);
        self.gate * ((level + 45.0) / 50.0).clamp(0.0, 1.0)
    }

    /// Where the tongue seems to be, on the same map as [`Player::mouth`].
    pub fn tongue(&self) -> (f32, f32) {
        if self.motion == Motion::Mouth {
            self.mouth_now
        } else {
            self.vowels.locate(&self.last)
        }
    }

    /// The mouth as it sounds now, for a display.
    pub fn shape(&self) -> &Shape {
        &self.last
    }

    /// Start from the current shape, not from wherever the line begins.
    fn ease(&mut self) {
        if self.gate > 0.05 {
            self.from = Some(self.last);
            self.fade = 1.0;
        }
    }

    pub fn render(&mut self, output: &mut [f32]) {
        let Some(mut throat) = self.throat.take() else {
            return;
        };
        let mut done = 0;
        throat.render(output, |sample| {
            let step = sample.saturating_sub(done) as f32;
            done = sample;
            self.advance(step);
            self.posture()
        });
        let rest = (output.len() - done) as f32;
        self.advance(rest);
        self.throat = Some(throat);
    }

    fn advance(&mut self, samples: f32) {
        let dt = samples / RATE;
        self.clock += dt;
        self.since_note += dt;
        let sound = self.motion != Motion::Rest;
        let rush = if sound { 0.012 } else { 0.045 };
        self.gate += (f32::from(u8::from(sound)) - self.gate) * (1.0 - (-dt / rush).exp());
        let sung = match self.motion {
            Motion::Speak | Motion::Rest => false,
            Motion::Mirror => self.keyed,
            _ => true,
        };
        self.since_heard += samples;
        if self.motion != Motion::Rest {
            let goal = f32::from(u8::from(sung));
            self.song += (goal - self.song) * (1.0 - (-dt / 0.03).exp());
        }
        let glide = (self.reached.glide / 2.3).max(0.004);
        self.note += (self.target - self.note) * (1.0 - (-dt / glide).exp());
        self.fade = (self.fade - dt / 0.045).max(0.0);
        self.settle(dt);
        let pull = 1.0 - (-dt / 0.03).exp();
        self.mouth_now.0 += (self.mouth.0 - self.mouth_now.0) * pull;
        self.mouth_now.1 += (self.mouth.1 - self.mouth_now.1) * pull;
        let rate = self.reached.vibrato_rate * Life::at(self.clock, self.register, self.song).rate;
        self.phase = (self.phase + dt * rate * std::f32::consts::TAU) % std::f32::consts::TAU;
        let end = self.track().samples() as f32;
        match self.motion {
            Motion::Speak => {
                self.playhead += samples * self.reached.pace.clamp(-4.0, 4.0);
                if self.playhead >= end {
                    if self.looped {
                        self.playhead = 0.0;
                    } else {
                        self.motion = Motion::Rest;
                    }
                }
                self.playhead = self.playhead.clamp(0.0, end);
            }
            Motion::Sing { beat } => {
                let hold = self.line.sung.beats[beat].hold as f32;
                self.playhead = (self.playhead + samples).min(hold);
                if self.playhead >= hold {
                    self.waited += dt;
                }
            }
            Motion::Leave { beat } => {
                self.playhead += samples;
                if self.playhead >= self.line.sung.beats[beat].end as f32 {
                    self.motion = Motion::Rest;
                }
            }
            Motion::Rest | Motion::Mouth | Motion::Mirror => {}
        }
    }

    /// Hands jump, muscles don't.
    fn settle(&mut self, dt: f32) {
        let pull = 1.0 - (-dt / 0.02).exp();
        let (now, goal) = (&mut self.reached, &self.touch);
        let move_to = |x: &mut f32, y: f32| {
            if (y - *x).abs() < 1e-4 {
                *x = y;
            } else if y.is_finite() {
                *x += (y - *x) * pull;
            }
        };
        let (c, g) = (&mut now.colour, &goal.colour);
        move_to(&mut c.size, g.size);
        move_to(&mut c.force, g.force);
        move_to(&mut c.jaw, g.jaw);
        move_to(&mut c.tongue, g.tongue);
        move_to(&mut c.lips, g.lips);
        move_to(&mut c.tension, g.tension);
        move_to(&mut c.breath, g.breath);
        move_to(&mut c.metal, g.metal);
        move_to(&mut c.density, g.density);
        move_to(&mut c.twang, g.twang);
        move_to(&mut c.roughness, g.roughness);
        move_to(&mut now.level, goal.level);
        move_to(&mut now.bend, goal.bend);
        move_to(&mut now.intonation, goal.intonation);
        move_to(&mut now.pace, goal.pace);
        move_to(&mut now.vibrato, goal.vibrato);
        move_to(&mut now.vibrato_rate, goal.vibrato_rate);
        move_to(&mut now.glide, goal.glide);
    }

    fn posture(&mut self) -> crate::Posture {
        let holding = match self.motion {
            Motion::Mouth => true,
            Motion::Sing { beat } => self.playhead >= self.line.sung.beats[beat].hold as f32,
            Motion::Speak => self.reached.pace.abs() < 0.15,
            _ => false,
        };
        let mut shape = if self.motion == Motion::Mouth {
            self.vowels.at(self.mouth_now.0, self.mouth_now.1)
        } else if self.motion == Motion::Mirror {
            let [from, to] = &self.heard;
            from.toward(to, (self.since_heard / HOP as f32).min(1.0))
        } else if self.motion == Motion::Rest {
            // The breath stops, not the mouth.
            self.last
        } else if self.track().shapes.is_empty() {
            Shape::default()
        } else {
            // A held mouth still sways through a few real frames.
            let sway = if holding {
                let t = self.clock;
                HOP as f32 * (2.4 * (4.1 * t).sin() + 1.6 * (7.7 * t + 1.0).sin())
            } else {
                0.0
            };
            let at = (self.playhead + sway).clamp(0.0, self.track().samples() as f32);
            between(&self.track().shapes, at as usize)
        };
        if let Motion::Sing { beat } = self.motion {
            let arrived = crate::life::smooth(self.waited / SETTLE);
            shape = shape.toward(&self.line.sung.waits[beat], arrived);
        }
        if let Some(from) = self.from.filter(|_| self.fade > 0.0) {
            let amount = crate::life::smooth(1.0 - self.fade);
            shape = from.toward(&shape, amount);
        }
        if holding && self.motion != Motion::Speak {
            shape.voiced = true;
        }
        self.last = shape;
        let life = Life::at(self.clock, self.register, self.song);
        let effort = Effort::at(Moment {
            since: self.since_note,
            left: None,
            fresh: self.fresh,
            last: true,
            habit: 0.0,
            arc: 0.0,
        })
        .climb(12.0 * (self.note - self.register.log2()))
        .scale(self.song);
        let vibrato =
            self.reached.vibrato * effort.vibrato * life.vibrato * self.phase.sin() * self.song;
        let spoken = self.register.log2() + shape.pitch * self.reached.intonation;
        let life = life.sway(vibrato);
        let pitch = spoken
            + self.song * (self.note - spoken)
            + (self.reached.bend + life.pitch + effort.pitch) / 12.0;
        let colour = Colour {
            song: self.song,
            ..effort.touch(&life.touch(&self.reached.colour))
        };
        let level = LEVEL
            + self.reached.level
            + 20.0 * self.gate.max(1e-5).log10();
        let hz = pitch.exp2();
        self.palette.mix(&shape, &colour, hz, level)
    }
}

/// A map of one person's vowels. Moving across it shifts resonances, so a
/// place between two vowels is a real vowel and not two at once.
struct Vowels {
    places: Vec<(f32, f32, Shape, [f32; 3])>,
}

/// Name, front to back, closed to open, and resonances of an adult male.
const CHART: [(&str, f32, f32, [f32; 3]); 10] = [
    ("iy", 0.02, 0.03, [310.0, 2250.0, 2900.0]),
    ("ih", 0.18, 0.27, [420.0, 1950.0, 2600.0]),
    ("eh", 0.22, 0.62, [570.0, 1780.0, 2550.0]),
    ("ae", 0.25, 0.95, [680.0, 1720.0, 2480.0]),
    ("aa", 0.80, 0.98, [730.0, 1150.0, 2500.0]),
    ("ao", 0.97, 0.68, [600.0, 930.0, 2550.0]),
    ("uh", 0.78, 0.28, [460.0, 1150.0, 2350.0]),
    ("uw", 0.97, 0.03, [330.0, 1050.0, 2300.0]),
    ("ah", 0.60, 0.72, [630.0, 1230.0, 2500.0]),
    ("er", 0.50, 0.42, [480.0, 1330.0, 1700.0]),
];

impl Vowels {
    fn new(voice: &Voice) -> Self {
        let bank = &voice.0;
        // A shorter throat raises every resonance.
        let scale = if voice.register() > 150.0 { 1.16 } else { 1.0 };
        let hz: Vec<f32> = band_hz().collect();
        let places = CHART
            .iter()
            .filter_map(|&(name, x, y, nominal)| {
                let symbol = bank.symbol(name)?;
                let mut shape = bank.usually(symbol, None)?.at(0.0);
                // As loud as the speaker's vowels of this kind usually are.
                let mut powers: Vec<f32> = bank
                    .takes
                    .iter()
                    .filter(|t| t.symbol == symbol && t.stress == 1 && t.voiced)
                    .map(|t| bank.at(t.anchor as f32, t.start, t.start + t.frames).power())
                    .collect();
                powers.sort_by(f32::total_cmp);
                let gap = powers.get(powers.len() / 2)? - shape.power();
                for level in &mut shape.spectrum {
                    *level += gap;
                }
                let mut formants = [0.0; 3];
                for (slot, center) in formants.iter_mut().zip(nominal) {
                    let center = center * scale;
                    *slot = (0..BANDS)
                        .filter(|&i| (hz[i] / center).ln().abs() < 0.2)
                        .max_by(|&a, &b| {
                            let near =
                                |i: usize| shape.spectrum[i] - 40.0 * (hz[i] / center).ln().powi(2);
                            near(a).total_cmp(&near(b))
                        })
                        .map_or(center, |i| hz[i]);
                }
                Some((x, y, shape, formants))
            })
            .collect();
        Self { places }
    }

    /// The place on the map that sounds most like this. Consonants land
    /// near the vowel they lean toward.
    fn locate(&self, shape: &Shape) -> (f32, f32) {
        // Compare the bands that hold the two lowest resonances, and leave
        // out how loud it is.
        const BANDS: std::ops::Range<usize> = 8..40;
        let mean = |s: &Shape| s.spectrum[BANDS].iter().sum::<f32>() / BANDS.len() as f32;
        let own = mean(shape);
        let (mut x, mut y, mut total) = (0.0, 0.0, 0.0);
        for (px, py, place, _) in &self.places {
            let theirs = mean(place);
            let square: f32 = BANDS
                .map(|i| shape.spectrum[i] - own - place.spectrum[i] + theirs)
                .map(|d| d * d)
                .sum();
            let weight = (-square / BANDS.len() as f32 / 30.0).exp() + 1e-6;
            x += weight * px;
            y += weight * py;
            total += weight;
        }
        if total > 0.0 {
            (x / total, y / total)
        } else {
            (0.5, 0.5)
        }
    }

    fn at(&self, x: f32, y: f32) -> Shape {
        let mut weights = [0.0_f32; CHART.len()];
        let mut total = 0.0;
        for (w, place) in weights.iter_mut().zip(&self.places) {
            let d = (place.0 - x).powi(2) + (place.1 - y).powi(2);
            *w = 1.0 / (d + 0.004).powi(2);
            total += *w;
        }
        let mut goal = [0.0_f32; 3];
        for (w, place) in weights.iter_mut().zip(&self.places) {
            *w /= total;
            for (g, f) in goal.iter_mut().zip(place.3) {
                *g += *w * f.ln();
            }
        }
        let goal = goal.map(f32::exp);
        let mut out = Shape {
            spectrum: [0.0; BANDS],
            air: [0.0; crate::AIR],
            voiced: true,
            ..Shape::default()
        };
        for (&w, (_, _, shape, own)) in weights.iter().zip(&self.places) {
            if w < 0.002 {
                continue;
            }
            let path = [
                (0.0, 0.0),
                (goal[0], own[0]),
                (goal[1], own[1]),
                (goal[2], own[2]),
                (12_000.0, 12_000.0),
            ];
            for (band, hz) in band_hz().enumerate() {
                let source = crate::interpolate(hz, &path);
                out.spectrum[band] += w * crate::colour::read(&shape.spectrum, source);
            }
            for (sum, x) in out.air.iter_mut().zip(shape.air) {
                *sum += w * x;
            }
        }
        out
    }
}

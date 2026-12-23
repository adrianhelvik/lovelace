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
/// A shout goes past full scale. Peaks above this are rounded off, and
/// everything below it passes untouched.
const ROOM: f32 = 0.7;
/// Notes aren't known in advance. Prefer takes a little above the middle of
/// the register, in octaves.
const SUNG_NOTE: f32 = 0.25;
/// A sung vowel is written this many seconds longer than a spoken one, so the
/// mouth has a slow way through it.
const LINGER: f64 = 0.6;
/// It leaves and reaches the consonants around it in this many samples.
const EDGE: usize = 12 * HOP;
/// The consonants between two notes take up to this many seconds. More of
/// them have to hurry, up to [`HASTE`] times, or the next vowel comes late.
const BETWEEN: f32 = 0.2;
const HASTE: f32 = 1.8;
/// Frames of a vowel that are left when the next note cuts it short.
const CUT: usize = 5 * HOP;
/// A held note is halfway through its vowel after this many seconds. Nobody
/// knows when it will end, so it never gets to the end and never stops.
const HALFWAY: f32 = 0.5;

/// One syllable, in samples from the start of a line.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Beat {
    pub start: usize,
    /// A held note goes slowly from here to `turn`. Then the mouth is on its
    /// way to the next sound, and from `close` that is all it does.
    pub hold: usize,
    pub turn: usize,
    pub close: usize,
    /// The last consonant ends here. Without one, the vowel does.
    pub coda: usize,
    pub end: usize,
    /// Its sounds, counted from the start of the line.
    pub first: usize,
    pub last: usize,
}

impl Beat {
    /// The vowel takes this many samples. A quarter of a short one is an edge.
    fn vowel(&self) -> f32 {
        let middle = self.close - self.hold;
        (middle + middle.min(2 * EDGE)) as f32
    }
}

/// One way of moving through the words.
#[derive(Clone, Debug, Default)]
pub struct Track {
    pub shapes: Vec<Shape>,
    pub beats: Vec<Beat>,
}

/// Words ready to be played.
#[derive(Clone, Debug, Default)]
pub struct Line {
    pub spoken: Track,
    /// Its vowels are long, with one slow movement from start to end.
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
                    [
                        beat.start, beat.hold, beat.turn, beat.close, beat.coda, beat.end,
                        beat.first, beat.last,
                    ]
                    .map(|x| x as f32),
                );
            }
            for shape in &track.shapes {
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
            let beats = (0..beats)
                .map(|_| {
                    let mut next = || floats.next().map(|x| x as usize);
                    Some(Beat {
                        start: next()?,
                        hold: next()?,
                        turn: next()?,
                        close: next()?,
                        coda: next()?,
                        end: next()?,
                        first: next()?,
                        last: next()?,
                    })
                })
                .collect::<Option<_>>()?;
            let shapes = (0..shapes).map(|_| read(&mut floats)).collect::<Option<_>>()?;
            Some(Track { shapes, beats })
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
        let names: Vec<&str> = all
            .iter()
            .map(|s| bank.names[usize::from(s.symbol)].as_str())
            .collect();
        let mut slots = Vec::with_capacity(all.len());
        let mut start = 0;
        for (i, sound) in all.iter().enumerate() {
            let seconds = if sound.symbol != pause {
                let linger = sound.note.is_some() && class(names[i]).vowel();
                performance.seconds(i) + if linger { LINGER } else { 0.0 }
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
        Self {
            beats: beats(&names, &all, &slots),
            shapes,
        }
    }

    /// Length at the natural pace.
    pub fn samples(&self) -> usize {
        self.shapes.len().saturating_sub(1) * HOP
    }
}

/// Split consonants between syllables. A word keeps its own. Inside one, a
/// consonant goes with the vowel after it, and a longer cluster is shared.
fn beats(names: &[&str], sounds: &[Sound], slots: &[Slot]) -> Vec<Beat> {
    let vowel = |i: usize| class(names[i]).vowel();
    let nuclei: Vec<usize> = (0..names.len()).filter(|&i| vowel(i)).collect();
    // The line starts with a silence that the caller didn't ask for.
    let count = |i: usize| i.saturating_sub(1);
    let mut from = 0;
    let mut beats = Vec::with_capacity(nuclei.len());
    for (k, &i) in nuclei.iter().enumerate() {
        let next = nuclei.get(k + 1).copied();
        let after = i + 1..next.unwrap_or(names.len());
        let rest = after.clone().find(|&j| class(names[j]) == Class::Pause);
        // Where the next syllable begins.
        let to = match next {
            None => names.len(),
            Some(next) if rest.is_some() => {
                let pause = after.clone().rfind(|&j| class(names[j]) == Class::Pause);
                pause.map_or(next, |pause| pause + 1)
            }
            Some(next) if sounds[i].word != sounds[next].word => {
                after.clone().find(|&j| sounds[j].word == sounds[next].word).unwrap_or(next)
            }
            Some(next) => {
                let half = i + 1 + (next - i - 1) / 2;
                // No English syllable starts with the end of “sing”.
                half + usize::from(half < next && names[half] == "ng")
            }
        };
        let last = rest.unwrap_or(to);
        let slot = slots[i];
        let edge = EDGE.min((slot.end - slot.start) / 4);
        let close = slot.end - edge;
        beats.push(Beat {
            start: slots[from].start,
            hold: slot.start + edge,
            // The second half of a diphthong belongs to the end of the note.
            turn: if glides(names[i]) { (slot.start + slot.end) / 2 } else { close },
            close,
            coda: slots[last - 1].end,
            end: match (rest, next) {
                (Some(rest), Some(_)) => slots[rest].start + 6 * HOP,
                (_, None) => slots[slots.len() - 1].end,
                _ => slots[last - 1].end,
            },
            first: count(from),
            last: count(last),
        });
        from = to;
    }
    if let Some(first) = beats.first_mut() {
        first.start = slots[usize::from(slots.len() > 1)].start;
    }
    beats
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
    /// Into a syllable, and ever more slowly through its vowel.
    Sing {
        beat: usize,
    },
    /// From there to the end of the syllable.
    Leave {
        beat: usize,
    },
    /// Through the last consonants of a syllable and into the next one, which
    /// may be over before it began.
    Cross {
        beat: usize,
        next: usize,
        held: bool,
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
    /// Seconds since a held note reached its vowel.
    held: f32,
    /// Speed of the consonants before this note.
    haste: f32,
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
            held: 0.0,
            haste: 1.0,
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
        let next = self.next_beat % self.line.sung.beats.len();
        self.next_beat = next + 1;
        self.spoke = false;
        let onset = |beat: &Beat| (beat.hold - EDGE - beat.start) as f32;
        let mut consonants = onset(&self.line.sung.beats[next]);
        // Nobody can sing the end of a word before they know it's over. So it
        // comes now, and quickly. A word that hardly began has none.
        let unfinished = match self.motion {
            Motion::Sing { beat } | Motion::Leave { beat } => Some(beat),
            _ => None,
        };
        let unfinished = unfinished.filter(|&beat| {
            let Beat { hold, close, coda, .. } = self.line.sung.beats[beat];
            coda > close + EDGE && (hold as f32..coda as f32).contains(&self.playhead)
        });
        if let Some(beat) = unfinished {
            let Beat { close, coda, .. } = self.line.sung.beats[beat];
            let cut = (close + EDGE - CUT) as f32;
            if self.playhead < cut {
                self.ease();
                self.playhead = cut;
            }
            consonants += coda as f32 - self.playhead;
            self.motion = Motion::Cross { beat, next, held: true };
        } else {
            self.begin(next, true);
        }
        self.haste = (consonants / RATE / BETWEEN).clamp(1.0, HASTE);
    }

    fn begin(&mut self, beat: usize, held: bool) {
        self.ease();
        self.playhead = self.line.sung.beats[beat].start as f32;
        self.held = 0.0;
        self.since_note = 0.0;
        self.motion = if held { Motion::Sing { beat } } else { Motion::Leave { beat } };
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
            Motion::Sing { beat } => Motion::Leave { beat },
            Motion::Cross { beat, next, .. } => Motion::Cross { beat, next, held: false },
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
            Motion::Sing { beat } | Motion::Leave { beat } | Motion::Cross { beat, .. } => Some(beat),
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
        for sample in output.iter_mut().filter(|x| x.abs() > ROOM) {
            let over = (sample.abs() - ROOM) / (1.0 - ROOM);
            *sample = (ROOM + (1.0 - ROOM) * over / (1.0 + over)).copysign(*sample);
        }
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
                let Beat { hold, turn, .. } = self.line.sung.beats[beat];
                self.playhead += samples * self.pace(beat);
                if self.playhead >= hold as f32 {
                    self.held += dt;
                    let way = self.held / (self.held + HALFWAY);
                    self.playhead = hold as f32 + way * (turn - hold) as f32;
                }
            }
            Motion::Leave { beat } => {
                let Beat { hold, close, end, .. } = self.line.sung.beats[beat];
                let (hold, close, edge) = (hold as f32, close as f32, EDGE as f32);
                // The vowel is over as quickly as in speech. Its middle hardly
                // moves, so that passes first. A short one hurries at its edges.
                let spoken = self.line.spoken.beats[beat].vowel();
                let linger = (self.line.sung.beats[beat].vowel() - spoken).max(0.0);
                let slow = linger.min(0.97 * (close - hold));
                if (hold..close).contains(&self.playhead) {
                    let speed = (close - hold) / (close - hold - slow);
                    self.playhead = (self.playhead + samples * speed).min(close);
                } else if (hold - edge..close + edge).contains(&self.playhead) {
                    let left = (2.0 * edge - (linger - slow)).max(0.5 * edge);
                    let end = if self.playhead < hold { hold } else { close + edge };
                    self.playhead = (self.playhead + samples * 2.0 * edge / left).min(end);
                } else {
                    self.playhead += samples * self.pace(beat);
                }
                if self.playhead >= end as f32 {
                    self.motion = Motion::Rest;
                }
            }
            Motion::Cross { beat, next, held } => {
                self.playhead += samples * self.haste;
                if self.playhead >= self.line.sung.beats[beat].coda as f32 {
                    self.begin(next, held);
                }
            }
            Motion::Rest | Motion::Mouth | Motion::Mirror => {}
        }
    }

    /// Speed through a sung line. Consonants may hurry, and vowels open at
    /// their own pace.
    fn pace(&self, beat: usize) -> f32 {
        let vowel = self.line.sung.beats[beat].hold - EDGE;
        if self.playhead < vowel as f32 { self.haste } else { 1.0 }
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
            Motion::Sing { .. } => self.held > 0.0,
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
            // Speech that is held still sways through a few real frames.
            let sway = if holding && self.motion == Motion::Speak {
                let t = self.clock;
                HOP as f32 * (2.4 * (4.1 * t).sin() + 1.6 * (7.7 * t + 1.0).sin())
            } else {
                0.0
            };
            let at = (self.playhead + sway).clamp(0.0, self.track().samples() as f32);
            between(&self.track().shapes, at as usize)
        };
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
                let usual = bank.usually(symbol, None)?;
                let mut shape = usual.at(0.0);
                let gap = usual.power - shape.power();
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

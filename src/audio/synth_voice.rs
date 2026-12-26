//! Polyphonic synth voice pool.
//!
//! Each SynthVoice holds a cloned copy of the per-note part of a synth's chain:
//! the stages up to its `adsr` stage. The voice applies the amplitude envelope
//! itself. The stages after the `adsr` run once on the track, on the sum of
//! the voices. The SynthVoicePool manages N voices for polyphonic playback.

use super::buffer::BufferPool;
use super::graph::{Processor, ProcessContext};
use super::scheduler::NoteExpression;
use super::sound_lfo::{Modulate, SoundLfo};
use super::voice::VoiceId;
use super::voicing::{Voices, Voicing, MAX_UNISON};

/// Constant-power pan law used to place a *mono* voice in the stereo field.
///
/// Byte-for-byte the same law as `AudioEngine::constant_power_pan_gains`
/// (src/audio/mod.rs) so a voice's centre level matches the track-sum's centre
/// level and nothing shifts when pan lives here instead of at the track sum.
/// Grounded in J. O. Smith, *Spectral Audio Signal Processing* (the sin/cos
/// constant-power panner) and DAFX 2e §5. `pan = -1` → (1, 0); `pan = 0` →
/// (√½, √½); `pan = +1` → (0, 1).
#[inline]
fn constant_power_pan(pan: f32) -> (f32, f32) {
    let clamped = pan.clamp(-1.0, 1.0) as f64;
    let angle = (clamped + 1.0) * std::f64::consts::FRAC_PI_4;
    (angle.cos() as f32, angle.sin() as f32)
}

/// Stereo *balance* law for an already-stereo voice (a native-stereo chain
/// head). Leaves centre at unity on both channels and only attenuates the far
/// channel off-centre, preserving the source's intrinsic L/R image — the same
/// law clip strips use (`AudioEngine::stereo_balance_gains`, sprint 565).
#[inline]
fn stereo_balance(pan: f32) -> (f32, f32) {
    let p = pan.clamp(-1.0, 1.0);
    if p <= 0.0 {
        (1.0, 1.0 + p)
    } else {
        (1.0 - p, 1.0)
    }
}

/// How much of an exponential decay or release is left at `pos`, the fraction
/// of the stage's time that has passed: 1 at the start, 0 at the end.
///
/// The curve is `e^(-k·pos)` with `k = ln(1000)`, the shape of an analog
/// envelope's capacitor discharge. Unshifted, it would fall by 60 dB over the
/// stage. The curve is shifted and rescaled so that it ends at exactly 0. A
/// release then reaches silence at its stated time with no step at the end.
#[inline]
pub(crate) fn exponential_remaining(pos: f32) -> f32 {
    const K: f32 = 6.907_755; // ln(1000)
    const FLOOR: f32 = 0.001; // e^(-K)
    if pos >= 1.0 {
        return 0.0;
    }
    (((-K * pos.max(0.0)).exp() - FLOOR) / (1.0 - FLOOR)).max(0.0)
}

/// The level of an ADSR envelope.
///
/// The attack rises in a straight line from 0 to 1. The decay falls
/// exponentially from 1 to the sustain level, and the release falls
/// exponentially from `release_start_level` to 0. Each stage reaches its
/// target at its stated time.
#[inline]
#[allow(clippy::too_many_arguments)]
pub(crate) fn adsr_level(
    held: bool,
    age: u64,
    attack: u64,
    decay: u64,
    sustain: f32,
    release_pos: u64,
    release: u64,
    release_start_level: f32,
) -> f32 {
    if held {
        if age < attack {
            age as f32 / attack.max(1) as f32
        } else if age < attack + decay {
            let pos = (age - attack) as f32 / decay.max(1) as f32;
            sustain + (1.0 - sustain) * exponential_remaining(pos)
        } else {
            sustain
        }
    } else if release_pos < release {
        release_start_level * exponential_remaining(release_pos as f32 / release.max(1) as f32)
    } else {
        0.0
    }
}

/// The most notes a poly sound plays at once. A chord track plays all its
/// notes on one sound, so two four-note chords with long releases and the
/// notes over them fit.
pub const POLY_VOICES: usize = 16;

/// How long a voice takes to fall silent when it is cut: when a mono sound
/// plays a new note, or when a new note needs the voice. Long enough that the
/// fall makes no click, short enough that the cut note is not heard under the
/// new one.
pub const CUT_SECONDS: f64 = 0.005;

/// How many samples at most a copy of a unison stack runs ahead of the first
/// when its note starts. See [`SynthVoice::run_copies_ahead`].
const MAX_COPY_LEAD: usize = 512;

/// One copy of a note in a unison stack: its own chain, tuned `cents` from
/// the note and placed `pan` from the note's own place.
struct UnisonCopy {
    /// Processors in the chain, ordered from oscillator (head) to output (tail).
    chain: Vec<Box<dyn Processor>>,
    /// Intermediate buffers for chaining processors. Each holds two channels
    /// of a block, interleaved, so a stereo chain fits.
    buffers: Vec<Vec<f32>>,
    cents: f64,
    pan: f32,
    /// Seeds this copy's drift. Set when its note first renders.
    drift_seed: u64,
}

/// A single polyphonic synth voice. It plays one note as one or more copies
/// of the per-note chain (see [`Voicing`]), all under one envelope.
pub struct SynthVoice {
    copies: Vec<UnisonCopy>,
    /// The gain of each copy, so the stack peaks no higher than one copy.
    copy_gain: f32,
    /// True when the chain starts with a natively stereo source (a spread
    /// `SuperSaw`, a stereo sample). The whole chain then runs on interleaved
    /// stereo, every stage keeps its own state per side, and `pan` acts as a
    /// balance that keeps the source's own image.
    stereo: bool,
    /// Per-voice pan position (−1 left … 0 centre … +1 right), set at note_on.
    /// For a mono chain this places the voice with `constant_power_pan`; for a
    /// native-stereo head it balances the head's own image with `stereo_balance`.
    pan: f32,
    /// Whether this voice is currently active.
    active: bool,
    /// MIDI pitch of the current note.
    pitch: u8,
    /// The scheduled note this voice plays, when it has one. A note-off for
    /// that note releases this voice and no other.
    note: Option<VoiceId>,
    /// Velocity of the current note.
    velocity: f64,
    /// Gate signal (1.0 while held, 0.0 after release).
    gate: f64,
    /// Time since note on (in samples).
    age: u64,
    /// Time since release (in samples).
    release_time: u64,
    /// Release duration in samples.
    release_samples: u64,
    /// ADSR envelope state.
    attack_samples: u64,
    decay_samples: u64,
    sustain_level: f32,
    /// Envelope level at the moment note_off was called.
    ///
    /// The release ramp descends from this value, not from `sustain_level`,
    /// so releasing mid-attack or mid-decay produces a smooth fade instead
    /// of a discontinuous jump to sustain followed by a fade (audible click).
    release_start_level: f32,
    /// The length of the fall, in samples, when the voice was cut. It takes
    /// the place of the release.
    cut: Option<u64>,
    /// Current signed pitch-bend offset in semitones.
    pitch_bend_semitones: f32,
    /// Note-local bend/vibrato/tremolo, reset independently for every voice.
    note_expression: NoteExpression,
    /// The voice's age when `note_expression` began. A legato note takes
    /// over the voice of the note before it, and its expression starts there.
    expression_start: u64,
    /// How far the pitch was from the note when the glide began, in
    /// semitones.
    glide_from: f64,
    /// The glide's length and how far it is, in samples. A length of 0 is no
    /// glide.
    glide_len: u64,
    glide_pos: u64,
    /// True when the copies of a unison stack still have to run ahead of the
    /// first, which happens in the first block the note renders.
    copies_need_lead: bool,
    /// Whether a processor in the chain reads the amp envelope (`env_mod`).
    /// Such a chain runs in steps of `MOD_STEP` samples, each with the
    /// envelope's current level, so a filter sweep moves smoothly.
    follows_envelope: bool,
    /// The LFOs of the chain's `modulate` stages. The voice runs them for
    /// each note: they move the oscillator's pitch, the cutoff of the
    /// chain's filters, and the note's level.
    lfos: Vec<SoundLfo>,
    /// Buffer pool for the contexts of those steps. Processors never draw
    /// from it, so it stays empty.
    step_pool: BufferPool,
    /// How far each copy wanders from its tuning, in cents rms (`voices(drift:)`).
    drift: f64,
    /// True once the playing note's copies have their drift seeds. A note
    /// takes them from the song sample it starts on, in its first block.
    drift_seeded: bool,
    /// The voice's age, in samples, that the next `tune` reads the drift at.
    drift_age: u64,
    sample_rate: f64,
}

fn note_hz(note: f64) -> f64 {
    440.0 * ((note - 69.0) / 12.0).exp2()
}

impl SynthVoice {
    /// Create a new voice by cloning processors from a template chain, once
    /// for every copy of `voicing`'s unison stack.
    fn from_template(template: &[Box<dyn Processor>], voicing: &Voicing, block_size: usize, sample_rate: f64) -> Option<Self> {
        let copies = voicing.unison.clamp(1, MAX_UNISON);
        let mut stack = Vec::with_capacity(copies);
        for i in 0..copies {
            let chain = template.iter().map(|proc| proc.clone_processor()).collect::<Option<Vec<_>>>()?;
            let buffers = (0..chain.len() + 1).map(|_| vec![0.0f32; 2 * block_size]).collect();
            stack.push(UnisonCopy { chain, buffers, cents: voicing.cents(i), pan: voicing.pan(i) as f32, drift_seed: 0 });
        }

        // A chain whose source is natively stereo runs in stereo from its
        // source to its last per-note stage. Every other chain runs mono and
        // is placed with the pan law.
        let first = &stack[0].chain;
        let stereo = first.first().is_some_and(|head| head.is_stereo_source());
        let follows_envelope = first.iter().any(|p| p.follows_envelope());
        let lfos: Vec<SoundLfo> = first
            .iter()
            .filter_map(|proc| proc.as_any().and_then(|any| any.downcast_ref::<Modulate>()).map(Modulate::lfo))
            .collect();
        for copy in &mut stack {
            for proc in copy.chain.iter_mut() {
                if proc.as_any().is_some_and(|any| any.is::<Modulate>()) {
                    proc.set_param("in_voice", 1.0);
                }
            }
        }

        Some(Self {
            copies: stack,
            copy_gain: voicing.copy_gain(),
            stereo,
            pan: 0.0,
            active: false,
            pitch: 60,
            note: None,
            velocity: 0.0,
            gate: 0.0,
            age: 0,
            release_time: 0,
            release_samples: (sample_rate * 0.1) as u64,
            attack_samples: (sample_rate * 0.01) as u64,
            decay_samples: (sample_rate * 0.05) as u64,
            sustain_level: 0.7,
            release_start_level: 0.0,
            cut: None,
            pitch_bend_semitones: 0.0,
            note_expression: NoteExpression::default(),
            expression_start: 0,
            glide_from: 0.0,
            glide_len: 0,
            glide_pos: 0,
            copies_need_lead: false,
            follows_envelope,
            lfos,
            step_pool: BufferPool::new(0, 0),
            drift: voicing.drift,
            drift_seeded: false,
            drift_age: 0,
            sample_rate,
        })
    }

    /// Whether the voice plays a note that is still held: not released and
    /// not cut.
    fn is_held(&self) -> bool {
        self.active && self.gate > 0.5 && self.cut.is_none()
    }

    /// Whether the voice still counts toward the pool's limit: it sounds,
    /// and it is not falling silent after a cut.
    fn is_sounding(&self) -> bool {
        self.active && self.cut.is_none()
    }

    /// How far the glide holds the pitch from the note `offset` samples
    /// into this range, in semitones.
    fn glide_offset(&self, offset: u64) -> f64 {
        let pos = self.glide_pos + offset;
        if self.glide_len == 0 || pos >= self.glide_len {
            0.0
        } else {
            self.glide_from * (1.0 - pos as f64 / self.glide_len as f64)
        }
    }

    fn is_gliding(&self) -> bool {
        self.glide_len > 0
    }

    /// The pitch the voice plays now, in semitones (a MIDI number with the
    /// glide), without the bend.
    fn sounding_note(&self) -> f64 {
        self.pitch as f64 + self.glide_offset(0)
    }

    /// Tune every copy `semitones` from the note: set its oscillator's
    /// frequency and tell every stage its note, for key tracking, the second
    /// oscillator and an FM modulator.
    fn tune(&mut self, semitones: f64) {
        let base = self.pitch as f64 + semitones;
        let drifts = self.drift > 0.0 && self.drift_seeded;
        let seconds = self.drift_age as f64 / self.sample_rate.max(1.0);
        for copy in &mut self.copies {
            let drift = if drifts { self.drift * crate::audio::voicing::drift_at(copy.drift_seed, seconds) } else { 0.0 };
            let note = base + (copy.cents + drift) / 100.0;
            if let Some(osc) = copy.chain.first_mut() {
                osc.set_param("freq", note_hz(note) as f32);
            }
            for proc in copy.chain.iter_mut() {
                proc.set_param("note", note as f32);
            }
        }
    }

    /// Trigger a note on this voice, optionally overriding the ADSR envelope.
    /// The pitch starts `glide_from` semitones from the note and slides to
    /// it over `glide_len` samples.
    #[allow(clippy::too_many_arguments)]
    fn note_on(
        &mut self,
        pitch: u8,
        velocity: f64,
        pan: f32,
        adsr: Option<(f64, f64, f32, f64)>,
        sample_rate: f64,
        expression: NoteExpression,
        glide_from: f64,
        glide_len: u64,
    ) -> NoteExpression {
        self.pitch = pitch;
        self.velocity = velocity;
        self.pan = pan.clamp(-1.0, 1.0);
        self.gate = 1.0;
        self.age = 0;
        self.drift_seeded = false;
        self.drift_age = 0;
        self.release_time = 0;
        self.cut = None;
        self.active = true;
        self.expression_start = 0;
        let previous = std::mem::replace(&mut self.note_expression, expression);
        (self.glide_from, self.glide_len, self.glide_pos) = if glide_len > 0 { (glide_from, glide_len, 0) } else { (0.0, 0, 0) };

        // Apply ADSR if provided
        if let Some((attack, decay, sustain, release)) = adsr {
            self.attack_samples = (attack * sample_rate) as u64;
            self.decay_samples = (decay * sample_rate) as u64;
            self.sustain_level = sustain;
            self.release_samples = (release * sample_rate) as u64;
        }

        // Tune the oscillators, and tell the whole chain the note: filters
        // use it for key tracking. Velocity-aware processors respond
        // independently for every voice. Unknown params are inert.
        self.tune(self.pitch_bend_semitones as f64 + self.glide_offset(0));
        for copy in &mut self.copies {
            for proc in copy.chain.iter_mut() {
                proc.set_param("velocity", velocity as f32);
            }
        }

        // A stereo voice places its chain with a balance. A mono signal in
        // that chain takes the gains that turn the balance into the
        // constant-power pan law of a mono voice, so it keeps its level and
        // place.
        if self.stereo {
            for copy in &mut self.copies {
                let place = (self.pan + copy.pan).clamp(-1.0, 1.0);
                let (pan_l, pan_r) = constant_power_pan(place);
                let (bal_l, bal_r) = stereo_balance(place);
                let ratio = |pan: f32, balance: f32| if balance > 0.0 { pan / balance } else { 0.0 };
                for proc in copy.chain.iter_mut() {
                    proc.set_param("mono_in_stereo_left", ratio(pan_l, bal_l));
                    proc.set_param("mono_in_stereo_right", ratio(pan_r, bal_r));
                }
            }
        }

        // Restart the first processor once it is tuned. A plucked string
        // tunes its loop to the frequency, and its reset fills exactly one
        // period of that loop, so the order matters.
        for copy in &mut self.copies {
            if let Some(first) = copy.chain.first_mut() {
                first.restart();
            }
            for proc in copy.chain.iter_mut().skip(1) {
                proc.note_started();
            }
        }
        self.copies_need_lead = self.copies.len() > 1;
        previous
    }

    /// Let a new note take over this voice, as a legato note does: the pitch
    /// moves to `pitch`, sliding over `glide_len` samples, and the envelope
    /// carries on. Returns the expression of the note before.
    fn take_over(&mut self, pitch: u8, glide_len: u64, expression: NoteExpression) -> NoteExpression {
        let from = self.sounding_note() - pitch as f64;
        self.pitch = pitch;
        (self.glide_from, self.glide_len, self.glide_pos) = if glide_len > 0 { (from, glide_len, 0) } else { (0.0, 0, 0) };
        self.expression_start = self.age;
        self.tune(self.pitch_bend_semitones as f64 + self.glide_offset(0));
        std::mem::replace(&mut self.note_expression, expression)
    }

    /// Release this voice.
    fn note_off(&mut self) {
        // Capture current envelope level for a click-free release from any ADSR phase.
        self.release_start_level = self.envelope(0);
        self.gate = 0.0;
        self.release_time = 0;
    }

    /// Let the voice fall silent over `samples`, from the level it has now,
    /// to make room for another note. It no longer answers to its note.
    fn cut(&mut self, samples: u64) {
        self.release_start_level = self.envelope(0);
        self.gate = 0.0;
        self.release_time = 0;
        self.cut = Some(samples.max(1));
        self.note = None;
    }

    /// The level the voice has now, for picking which cut voice to reuse.
    fn level(&self) -> f32 {
        self.envelope(0)
    }

    /// Apply a signed semitone pitch bend to this voice immediately.
    fn pitch_bend(&mut self, semitones: f32) {
        self.pitch_bend_semitones = if semitones.is_finite() {
            semitones
        } else {
            0.0
        };
        self.tune(self.pitch_bend_semitones as f64 + self.glide_offset(0));
    }

    /// The release length now in force: the cut's fall when the voice was
    /// cut, else the envelope's release.
    fn release_len(&self) -> u64 {
        self.cut.unwrap_or(self.release_samples)
    }

    /// The amplitude envelope level `sample_offset` samples into this block.
    fn envelope(&self, sample_offset: u64) -> f32 {
        adsr_level(
            self.gate > 0.5,
            self.age + sample_offset,
            self.attack_samples,
            self.decay_samples,
            self.sustain_level,
            self.release_time + sample_offset,
            self.release_len(),
            self.release_start_level,
        )
    }

    /// Samples since the note's expression began.
    #[inline]
    fn expression_age(&self, sample_offset: u64) -> u64 {
        (self.age + sample_offset).saturating_sub(self.expression_start)
    }

    #[inline]
    fn expression_progress(&self, sample_offset: u64) -> f32 {
        if self.note_expression.duration_samples == 0 {
            0.0
        } else {
            (self.expression_age(sample_offset) as f64 / self.note_expression.duration_samples as f64)
                .clamp(0.0, 1.0) as f32
        }
    }

    #[inline]
    fn expression_cycles(&self, rate_hz: f32, sample_offset: u64, sample_rate: f64) -> f32 {
        self.expression_age(sample_offset) as f32 * rate_hz / sample_rate.max(1.0) as f32
    }

    fn expression_pitch_offset(&self, sample_offset: u64, ctx: &ProcessContext) -> f32 {
        let progress = self.expression_progress(sample_offset);
        let bend = self
            .note_expression
            .bend
            .as_ref()
            .map(|v| v.at(progress))
            .unwrap_or(0.0);
        let vibrato = self
            .note_expression
            .vibrato
            .as_ref()
            .map(|v| {
                let tempo = if self.note_expression.tempo_bpm > 0.0 {
                    self.note_expression.tempo_bpm
                } else {
                    ctx.tempo
                };
                let hz = v.rate.hz(tempo);
                let phase = self.expression_cycles(hz, sample_offset, ctx.sample_rate)
                    * std::f32::consts::TAU;
                v.depth.at(progress) * 0.01 * phase.sin()
            })
            .unwrap_or(0.0);
        self.pitch_bend_semitones + bend + vibrato
    }

    fn tremolo_gain(&self, sample_offset: u64, ctx: &ProcessContext) -> f32 {
        let Some(tremolo) = self.note_expression.tremolo.as_ref() else {
            return 1.0;
        };
        let progress = self.expression_progress(sample_offset);
        let depth = tremolo.depth.at(progress).clamp(0.0, 1.0);
        let tempo = if self.note_expression.tempo_bpm > 0.0 {
            self.note_expression.tempo_bpm
        } else {
            ctx.tempo
        };
        let phase =
            self.expression_cycles(tremolo.rate.hz(tempo), sample_offset, ctx.sample_rate)
                * std::f32::consts::TAU;
        let lfo = 0.5 * (1.0 + phase.sin());
        (1.0 - depth) + depth * lfo
    }

    /// Allocate the voice's buffers and its processors' storage for blocks
    /// of up to `max_frames` frames at `sample_rate`.
    fn prepare(&mut self, sample_rate: f64, max_frames: usize) {
        for copy in &mut self.copies {
            for buffer in &mut copy.buffers {
                if buffer.len() < 2 * max_frames {
                    buffer.resize(2 * max_frames, 0.0);
                }
            }
            for processor in &mut copy.chain {
                processor.prepare(sample_rate, max_frames);
            }
        }
    }

    /// Run copy `i` of a unison stack `i / n` of a cycle of its note ahead
    /// of the first, at most [`MAX_COPY_LEAD`] samples, so the copies do not
    /// start in phase. In phase, they would sum to one loud copy at the
    /// start of every note and spread only as their detune pulls them apart.
    fn run_copies_ahead(&mut self, ctx: &ProcessContext, channels: usize) {
        let n = self.copies.len();
        let period = ctx.sample_rate / note_hz(self.sounding_note() + self.pitch_bend_semitones as f64);
        let room = self.copies[0].buffers[0].len() / channels;
        for (i, copy) in self.copies.iter_mut().enumerate().skip(1) {
            let mut lead = ((i as f64 / n as f64 * period).round() as usize).min(MAX_COPY_LEAD);
            while lead > 0 {
                let len = lead.min(room).min(ctx.block_size.max(1));
                let sub = ProcessContext {
                    sample_rate: ctx.sample_rate,
                    block_size: len,
                    channels,
                    buffers: &mut self.step_pool,
                    time_samples: ctx.time_samples,
                    tempo: ctx.tempo,
                    time_sig: ctx.time_sig,
                    tempo_map: ctx.tempo_map,
                    mod_sources: ctx.mod_sources,
                };
                Self::run_chain(&mut copy.chain, &mut copy.buffers, &sub, 0, len * channels);
                lead -= len;
            }
        }
    }

    /// Render `len` frames of this voice from frame `from` of the block,
    /// adding its output to `out_l` and `out_r` at the same frames.
    ///
    /// A mono chain is placed with the constant-power pan law (centre = √½ on
    /// each side — so summing L+R back with the same −3 dB fold-down the pool
    /// uses reproduces the mono sample exactly). A stereo chain keeps its own
    /// image, with `pan` acting as a balance.
    fn process_range(
        &mut self,
        ctx: &ProcessContext,
        from: usize,
        len: usize,
        out_l: &mut [f32],
        out_r: &mut [f32],
    ) {
        if !self.active || len == 0 {
            return;
        }

        // Bend, vibrato and glide move the oscillator's pitch, and an
        // envelope that a processor follows moves that processor. When either
        // moves, the chain runs in steps of MOD_STEP samples, each with its
        // own values.
        let expression_moves = self.note_expression.bend.is_some()
            || self.note_expression.vibrato.is_some()
            || self.is_gliding()
            || self.lfos.iter().any(|lfo| lfo.pitch != 0.0)
            || self.drift > 0.0;
        // A drifting note takes its seeds from the song sample it starts on,
        // so it wanders the same way in every render.
        if self.drift > 0.0 && !self.drift_seeded {
            let start = (ctx.time_samples + from as u64).saturating_sub(self.age);
            for (i, copy) in self.copies.iter_mut().enumerate() {
                copy.drift_seed = crate::audio::voicing::drift_seed(start, self.pitch, i);
            }
            self.drift_seeded = true;
        }
        let step = if expression_moves || self.follows_envelope || self.lfos.iter().any(|lfo| lfo.cutoff != 0.0) {
            crate::audio::modulation::MOD_STEP
        } else {
            len
        };
        let channels = if self.stereo { 2 } else { 1 };
        if std::mem::take(&mut self.copies_need_lead) {
            self.run_copies_ahead(ctx, channels);
        }

        let mut start = 0;
        while start < len {
            let n = step.min(len - start);
            self.update_modulation(start as u64, n, n >= len, expression_moves, ctx.time_samples + from as u64, ctx);
            for copy in &mut self.copies {
                let sub = ProcessContext {
                    sample_rate: ctx.sample_rate,
                    block_size: n,
                    channels,
                    buffers: &mut self.step_pool,
                    time_samples: ctx.time_samples + (from + start) as u64,
                    tempo: ctx.tempo,
                    time_sig: ctx.time_sig,
                    tempo_map: ctx.tempo_map,
                    mod_sources: ctx.mod_sources,
                };
                Self::run_chain(&mut copy.chain, &mut copy.buffers, &sub, (from + start) * channels, n * channels);
            }
            start += n;
        }

        let final_idx = self.copies[0].chain.len();
        if final_idx == 0 {
            self.advance_timing(len);
            return;
        }
        let end = (from + len).min(out_l.len()).min(out_r.len());
        let mut gains = [(0.0f32, 0.0f32); MAX_UNISON];
        for (gain, copy) in gains.iter_mut().zip(&self.copies) {
            let place = (self.pan + copy.pan).clamp(-1.0, 1.0);
            let (l, r) = if self.stereo { stereo_balance(place) } else { constant_power_pan(place) };
            *gain = (l * self.copy_gain, r * self.copy_gain);
        }
        let gains = &gains[..self.copies.len()];
        let has_tremolo = self.note_expression.tremolo.is_some();
        let has_lfo_gain = self.lfos.iter().any(|lfo| lfo.level != 0.0);
        let vel_scale = self.velocity as f32 * 0.3;

        // Precompute exact per-frame envelope values using geometric recurrence
        // for exponential decay/release stages (avoids calling expf() per sample).
        let n_frames = end - from;
        let mut env_buf = [0.0f32; 512];
        let use_fast_env = n_frames <= env_buf.len() && !has_tremolo && !has_lfo_gain;
        if use_fast_env {
            const K: f64 = 6.907_755;
            const FLOOR: f64 = 0.001;
            const INV_SPAN: f64 = 1.0 / (1.0 - FLOOR);
            let held = self.gate > 0.5;
            if held {
                let atk = self.attack_samples;
                let dec = self.decay_samples;
                let sus = self.sustain_level;
                let atk_end = atk;
                let dec_end = atk + dec;
                let age0 = self.age;
                let age_end = age0 + n_frames as u64;
                if age0 >= dec_end {
                    env_buf[..n_frames].fill(sus * vel_scale);
                } else if age0 >= atk_end && age_end <= dec_end {
                    let inv_dec = 1.0 / dec.max(1) as f64;
                    let step_mul = (-K * inv_dec).exp();
                    let mut e = (-K * (age0 - atk) as f64 * inv_dec).exp();
                    let range = 1.0 - sus;
                    for slot in &mut env_buf[..n_frames] {
                        let rem = ((e - FLOOR) * INV_SPAN).max(0.0) as f32;
                        *slot = (sus + range * rem) * vel_scale;
                        e *= step_mul;
                    }
                } else {
                    for (k, slot) in env_buf[..n_frames].iter_mut().enumerate() {
                        *slot = self.envelope(k as u64) * vel_scale;
                    }
                }
            } else {
                let rel = self.release_len();
                let rel0 = self.release_time;
                let rel_end = rel0 + n_frames as u64;
                if rel0 >= rel {
                    env_buf[..n_frames].fill(0.0);
                } else if rel_end <= rel {
                    let inv_rel = 1.0 / rel.max(1) as f64;
                    let step_mul = (-K * inv_rel).exp();
                    let mut e = (-K * rel0 as f64 * inv_rel).exp();
                    let scale = self.release_start_level * vel_scale;
                    for slot in &mut env_buf[..n_frames] {
                        let rem = ((e - FLOOR) * INV_SPAN).max(0.0) as f32;
                        *slot = scale * rem;
                        e *= step_mul;
                    }
                } else {
                    for (k, slot) in env_buf[..n_frames].iter_mut().enumerate() {
                        *slot = self.envelope(k as u64) * vel_scale;
                    }
                }
            }

            if self.copies.len() == 1 {
                let out = &self.copies[0].buffers[final_idx];
                let (gl, gr) = gains[0];
                if self.stereo {
                    for (k, i) in (from..end).enumerate() {
                        let e = env_buf[k];
                        out_l[i] += out[2 * i] * gl * e;
                        out_r[i] += out[2 * i + 1] * gr * e;
                    }
                } else {
                    for (k, i) in (from..end).enumerate() {
                        let s = out[i] * env_buf[k];
                        out_l[i] += s * gl;
                        out_r[i] += s * gr;
                    }
                }
            } else {
                for (k, i) in (from..end).enumerate() {
                    let env = env_buf[k];
                    let (mut left, mut right) = (0.0f32, 0.0f32);
                    for (copy, &(gain_l, gain_r)) in self.copies.iter().zip(gains) {
                        let out = &copy.buffers[final_idx];
                        let (l, r) = if self.stereo { (out[2 * i], out[2 * i + 1]) } else { (out[i], out[i]) };
                        left += l * gain_l;
                        right += r * gain_r;
                    }
                    out_l[i] += left * env;
                    out_r[i] += right * env;
                }
            }
        } else {
            for i in from..end {
                let at = (i - from) as u64;
                let mut env = self.envelope(at) * vel_scale;
                if has_tremolo {
                    env *= self.tremolo_gain(at, ctx);
                }
                if has_lfo_gain {
                    env *= self.lfo_gain(at, ctx.time_samples + i as u64, ctx);
                }
                let (mut left, mut right) = (0.0f32, 0.0f32);
                for (copy, &(gain_l, gain_r)) in self.copies.iter().zip(gains) {
                    let out = &copy.buffers[final_idx];
                    let (l, r) = if self.stereo { (out[2 * i], out[2 * i + 1]) } else { (out[i], out[i]) };
                    left += l * gain_l;
                    right += r * gain_r;
                }
                out_l[i] += left * env;
                out_r[i] += right * env;
            }
        }

        self.advance_timing(len);
    }

    /// The gain the LFOs give the note `offset` samples into this range, at
    /// song position `time`.
    fn lfo_gain(&self, offset: u64, time: u64, ctx: &ProcessContext) -> f32 {
        let mut gain = 1.0;
        for lfo in self.lfos.iter().filter(|lfo| lfo.level != 0.0) {
            let cycles = lfo.cycles(self.age + offset, time, ctx.sample_rate, ctx.tempo);
            gain *= lfo.gain(lfo.value_at(cycles));
        }
        gain as f32
    }

    /// How far the LFOs move the pitch (semitones) and the cutoff (octaves)
    /// `offset` samples into this range, at song position `time`.
    fn lfo_offsets(&self, offset: u64, time: u64, ctx: &ProcessContext) -> (f64, f64) {
        let mut pitch = 0.0;
        let mut cutoff = 0.0;
        for lfo in self.lfos.iter().filter(|lfo| lfo.moves_a_note()) {
            let value = lfo.value_at(lfo.cycles(self.age + offset, time, ctx.sample_rate, ctx.tempo));
            pitch += lfo.pitch * value;
            cutoff += lfo.cutoff * value;
        }
        (pitch, cutoff)
    }

    /// Set the pitch (bend, vibrato, LFOs and glide), the envelope level and
    /// the LFOs' cutoff offset the chain uses for the `len` samples that
    /// start `offset` samples into the range, which starts at song position
    /// `range_time`.
    fn update_modulation(&mut self, offset: u64, len: usize, whole: bool, expression_moves: bool, range_time: u64, ctx: &ProcessContext) {
        // A whole range reads the modulation at its start. A step reads it at
        // its middle.
        let at = if whole { offset } else { offset + len as u64 / 2 };
        let (lfo_pitch, lfo_cutoff) = self.lfo_offsets(at, range_time + at, ctx);
        if expression_moves {
            let semitones = self.expression_pitch_offset(offset, ctx) as f64 + lfo_pitch + self.glide_offset(at);
            self.drift_age = self.age + at;
            self.tune(semitones);
        }
        let env_level = self.envelope(at);
        let moves_cutoff = self.lfos.iter().any(|lfo| lfo.cutoff != 0.0);
        for copy in &mut self.copies {
            for proc in copy.chain.iter_mut() {
                proc.set_param("env_mod", env_level);
                if moves_cutoff {
                    proc.set_param("lfo_cutoff", lfo_cutoff as f32);
                }
            }
        }
    }

    /// Run the chain over the `len` buffer samples from `offset`: each
    /// processor's output feeds the next's input.
    fn run_chain(
        chain: &mut [Box<dyn Processor>],
        buffers: &mut [Vec<f32>],
        ctx: &ProcessContext,
        offset: usize,
        len: usize,
    ) {
        let range = offset..offset + len;
        for (i, proc) in chain.iter_mut().enumerate() {
            let (left, right) = buffers.split_at_mut(i + 1);
            let output = &mut right[0][range.clone()];
            if i == 0 {
                proc.process(ctx, &[], output);
            } else {
                proc.process(ctx, &[&left[i][range.clone()]], output);
            }
        }
    }

    /// Advance the voice's age / release clocks by one block and deactivate once
    /// the release tail has fully elapsed. A glide that ends lands the pitch
    /// on the note.
    fn advance_timing(&mut self, block_size: usize) {
        self.age += block_size as u64;
        if self.is_gliding() {
            self.glide_pos += block_size as u64;
            if self.glide_pos >= self.glide_len {
                (self.glide_from, self.glide_len, self.glide_pos) = (0.0, 0, 0);
                self.tune(self.pitch_bend_semitones as f64);
            }
        }
        if self.gate < 0.5 {
            self.release_time += block_size as u64;
            if self.release_time > self.release_len() {
                self.active = false;
                self.cut = None;
            }
        }
    }
}

/// Pool of polyphonic synth voices, all cloned from the same signal chain template.
pub struct SynthVoicePool {
    voices: Vec<SynthVoice>,
    /// Block size for processing.
    _block_size: usize,
    /// Sample rate.
    _sample_rate: f64,
    /// Number of voices currently active (including release tails).
    active_voice_count: usize,
    /// Mono downmix buffer (−3 dB fold-down of L/R), returned by `process` for
    /// every mono / in-graph consumer.
    mix_buffer: Vec<f32>,
    /// Left / right stereo sum of all voices, exposed via `left()` / `right()`
    /// for the engine's stereo per-track path.
    mix_left: Vec<f32>,
    mix_right: Vec<f32>,
    /// Bend inherited by active voices and notes triggered after the bend.
    pitch_bend_semitones: f32,
    /// Notes that start or end inside the next block, in frame order and,
    /// within a frame, in the order they arrived. The next `process` renders
    /// up to each one's frame and then applies it. The engine reserves room
    /// for the most events one block can hold (see
    /// [`SynthVoicePool::reserve_events`]).
    events: Vec<QueuedEvent>,
    /// Whether a voice rendered in the latest block, including a voice that
    /// started and ended inside it.
    sounded: bool,
    /// Where expressions the voices stop using go, so the audio thread does
    /// not free them. A pool outside a graph has none and drops them.
    outbox: Vec<NoteExpression>,
    /// Expressions that found the outbox full and were kept forever. The
    /// next hand-back counts them in the ring's lost count.
    outbox_lost: usize,
    /// How the sound plays its notes, from its `voices(...)` stage.
    voicing: Voicing,
    /// The most notes that sound at once. A new note beyond it cuts one.
    limit: usize,
    /// The voice that plays the note started last, and that note's pitch.
    /// A glide starts from where that voice is, or from that pitch once the
    /// voice is silent.
    last: Option<(usize, f64)>,
    /// The notes a mono sound holds, oldest first. When the note that sounds
    /// ends, the sound goes back to the newest note still held.
    held: Vec<HeldNote>,
}

/// A note a mono sound holds.
#[derive(Clone, Copy)]
struct HeldNote {
    note: Option<VoiceId>,
    pitch: u8,
}

/// How many more voices than its limit a pool keeps, so a cut voice can
/// fall silent while the new note plays.
const CUT_ROOM: usize = 4;

/// How many held notes a mono sound remembers.
const HELD_NOTES: usize = 128;

/// A note event waiting for its frame in the next block.
struct QueuedEvent {
    offset: usize,
    event: PoolEvent,
}

enum PoolEvent {
    On {
        note: VoiceId,
        pitch: u8,
        velocity: f64,
        pan: f32,
        adsr: Option<(f64, f64, f32, f64)>,
        expression: NoteExpression,
    },
    Off {
        note: VoiceId,
    },
}

impl SynthVoicePool {
    /// Create a new voice pool from a template signal chain.
    ///
    /// `template` is a list of processors representing one voice's signal chain
    /// (e.g., [Saw, Lpf, Drive]). Each voice gets a cloned copy.
    ///
    /// Returns `None` if any processor in the template doesn't support
    /// `clone_processor()`. Callers **must** check the return value — silently
    /// discarding it leaves the track with no voice pool and produces silence.
    #[must_use]
    pub fn new(
        template: &[Box<dyn Processor>],
        max_voices: usize,
        block_size: usize,
        sample_rate: f64,
    ) -> Option<Self> {
        let voicing = template
            .iter()
            .find_map(|proc| proc.as_any().and_then(|any| any.downcast_ref::<Voices>()).map(Voices::voicing))
            .unwrap_or_default();
        let limit = if voicing.mode.is_mono() { 1 } else { max_voices.max(1) };
        let capacity = limit + CUT_ROOM.min(limit + 1);
        let mut voices = Vec::with_capacity(capacity);
        for _ in 0..capacity {
            // `None` means the template holds a processor that cannot be cloned.
            voices.push(SynthVoice::from_template(template, &voicing, block_size, sample_rate)?);
        }

        Some(Self {
            voices,
            _block_size: block_size,
            _sample_rate: sample_rate,
            active_voice_count: 0,
            mix_buffer: vec![0.0; block_size],
            mix_left: vec![0.0; block_size],
            mix_right: vec![0.0; block_size],
            pitch_bend_semitones: 0.0,
            events: Vec::new(),
            sounded: false,
            outbox: Vec::with_capacity(2 * capacity + 64),
            outbox_lost: 0,
            voicing,
            limit,
            last: None,
            held: Vec::with_capacity(HELD_NOTES),
        })
    }

    /// Make room for `events` queued note events, so queueing that many in
    /// one block never allocates.
    pub fn reserve_events(&mut self, events: usize) {
        if self.events.capacity() < events {
            self.events.reserve(events - self.events.len());
        }
        // A block can replace an expression per event, and a stop can drop
        // one per queued event.
        let outbox = 2 * events + self.voices.len() + 64;
        if self.outbox.capacity() < outbox {
            self.outbox.reserve(outbox - self.outbox.len());
        }
    }

    /// Whether a voice rendered in the latest block.
    pub fn sounded_last_block(&self) -> bool {
        self.sounded
    }

    /// Allocate every voice's storage for blocks of up to `max_frames`
    /// frames at `sample_rate`, so that no note start allocates.
    pub fn prepare(&mut self, sample_rate: f64, max_frames: usize) {
        self._sample_rate = sample_rate;
        for voice in &mut self.voices {
            voice.prepare(sample_rate, max_frames);
        }
        for buffer in [&mut self.mix_buffer, &mut self.mix_left, &mut self.mix_right] {
            if buffer.len() < max_frames {
                buffer.resize(max_frames, 0.0);
            }
        }
    }

    /// Start note `note` `offset` frames into the next block.
    #[allow(clippy::too_many_arguments)]
    pub fn note_on_at(
        &mut self,
        offset: usize,
        note: VoiceId,
        pitch: u8,
        velocity: f64,
        pan: f32,
        adsr: Option<(f64, f64, f32, f64)>,
        expression: NoteExpression,
    ) {
        let event = PoolEvent::On { note, pitch, velocity, pan, adsr, expression };
        self.queue(offset, event);
    }

    /// Release note `note` `offset` frames into the next block. Other notes
    /// at the same pitch keep sounding.
    pub fn note_off_at(&mut self, offset: usize, note: VoiceId) {
        self.queue(offset, PoolEvent::Off { note });
    }

    /// Queue an event in frame order. An event joins the end of the events
    /// at its frame, so events at one frame keep the order they came in.
    fn queue(&mut self, offset: usize, event: PoolEvent) {
        let at = self.events.partition_point(|queued| queued.offset <= offset);
        self.events.insert(at, QueuedEvent { offset, event });
    }

    fn apply(&mut self, event: PoolEvent) {
        match event {
            PoolEvent::On { note, pitch, velocity, pan, adsr, expression } => {
                self.start_voice(Some(note), pitch, velocity, pan, adsr, expression);
            }
            PoolEvent::Off { note } => {
                self.end_notes(|held| held.note == Some(note), |voice| voice.note == Some(note));
            }
        }
    }

    /// Trigger a centred note (back-compat convenience; pan = 0).
    pub fn note_on(&mut self, pitch: u8, velocity: f64, adsr: Option<(f64, f64, f32, f64)>) {
        self.note_on_panned(pitch, velocity, 0.0, adsr);
    }

    /// Trigger a note at pan position `pan` (−1 left … +1 right), stealing the
    /// oldest finished voice if needed.
    pub fn note_on_panned(&mut self, pitch: u8, velocity: f64, pan: f32, adsr: Option<(f64, f64, f32, f64)>) {
        self.note_on_expressive(pitch, velocity, pan, adsr, NoteExpression::default());
    }

    /// Trigger one voice with a note-local expression gesture.
    pub fn note_on_expressive(
        &mut self,
        pitch: u8,
        velocity: f64,
        pan: f32,
        adsr: Option<(f64, f64, f32, f64)>,
        expression: NoteExpression,
    ) {
        self.start_voice(None, pitch, velocity, pan, adsr, expression);
    }

    /// The glide a new note gets, in samples: none without a glide time,
    /// and none for a note after a gap when the sound glides only between
    /// overlapping notes.
    fn glide_samples(&self, overlapping: bool) -> u64 {
        if self.voicing.glide <= 0.0 || (self.voicing.legato_glide && !overlapping) {
            0
        } else {
            (self.voicing.glide * self._sample_rate).round().max(1.0) as u64
        }
    }

    /// The pitch a glide to a new note starts from: where the voice of the
    /// last note is now, or that note's pitch once the voice is silent.
    fn glide_source(&self) -> Option<f64> {
        let (i, pitch) = self.last?;
        let voice = &self.voices[i];
        Some(if voice.active { voice.sounding_note() } else { pitch })
    }

    /// Start a note and return the voice that plays it.
    ///
    /// A poly sound plays it on a voice of its own. When as many notes sound
    /// as the limit allows, the note that was released first falls silent
    /// to make room, or the oldest held note when none was released.
    ///
    /// A mono sound cuts the note it plays and starts the new one on a fresh
    /// voice. A legato sound does the same after a gap. While a note is
    /// held, the new note takes over that note's voice and its envelope.
    fn start_voice(
        &mut self,
        note: Option<VoiceId>,
        pitch: u8,
        velocity: f64,
        pan: f32,
        adsr: Option<(f64, f64, f32, f64)>,
        expression: NoteExpression,
    ) -> Option<usize> {
        let overlapping = self.voices.iter().any(SynthVoice::is_held);
        let source = self.glide_source();
        let glide_len = if source.is_some() { self.glide_samples(overlapping) } else { 0 };
        let cut = (CUT_SECONDS * self._sample_rate).round() as u64;

        if self.voicing.mode.is_mono() {
            if self.held.len() < self.held.capacity() {
                self.held.push(HeldNote { note, pitch });
            }
            let current = self.voices.iter().position(SynthVoice::is_sounding);
            if let Some(i) = current {
                if self.voicing.mode == super::voicing::VoiceMode::Legato && self.voices[i].is_held() {
                    let previous = self.voices[i].take_over(pitch, glide_len, expression);
                    self.retire_expression(previous);
                    self.voices[i].note = note;
                    self.last = Some((i, pitch as f64));
                    return Some(i);
                }
                self.voices[i].cut(cut);
            }
        } else if self.voices.iter().filter(|v| v.is_sounding()).count() >= self.limit {
            let released = self
                .voices
                .iter()
                .enumerate()
                .filter(|(_, v)| v.is_sounding() && !v.is_held())
                .max_by_key(|(_, v)| v.release_time);
            let held = self.voices.iter().enumerate().filter(|(_, v)| v.is_held()).max_by_key(|(_, v)| v.age);
            if let Some((i, _)) = released.or(held) {
                self.voices[i].cut(cut);
            }
        }

        // A silent voice, or else the cut voice that has fallen furthest.
        let i = match self.voices.iter().position(|v| !v.active) {
            Some(i) => i,
            None => self
                .voices
                .iter()
                .enumerate()
                .filter(|(_, v)| !v.is_sounding())
                .min_by(|(_, a), (_, b)| a.level().total_cmp(&b.level()))
                .map(|(i, _)| i)?,
        };
        let was_active = self.voices[i].active;
        let glide_from = source.map_or(0.0, |from| from - pitch as f64);
        self.voices[i].pitch_bend(self.pitch_bend_semitones);
        let previous = self.voices[i].note_on(pitch, velocity, pan, adsr, self._sample_rate, expression, glide_from, glide_len);
        self.retire_expression(previous);
        self.voices[i].note = note;
        if !was_active {
            self.active_voice_count += 1;
        }
        self.last = Some((i, pitch as f64));
        Some(i)
    }

    /// End the notes `held` matches. A poly sound releases the voices
    /// `voice` matches. A mono sound goes back to the newest note it still
    /// holds, and releases its voice when it holds none.
    fn end_notes(&mut self, held: impl Fn(&HeldNote) -> bool, voice: impl Fn(&SynthVoice) -> bool) {
        if !self.voicing.mode.is_mono() {
            for v in &mut self.voices {
                if v.is_held() && voice(v) {
                    v.note_off();
                }
            }
            return;
        }
        self.held.retain(|h| !held(h));
        let Some(i) = self.voices.iter().position(|v| v.is_held() && voice(v)) else {
            return;
        };
        match self.held.last().copied() {
            Some(back) => {
                let glide_len = self.glide_samples(true);
                let previous = self.voices[i].take_over(back.pitch, glide_len, NoteExpression::default());
                self.retire_expression(previous);
                self.voices[i].note = back.note;
                self.last = Some((i, back.pitch as f64));
            }
            None => self.voices[i].note_off(),
        }
    }

    /// Release all voices playing a given pitch.
    pub fn note_off(&mut self, pitch: u8) {
        self.end_notes(|held| held.pitch == pitch, |voice| voice.pitch == pitch);
    }

    /// Apply a signed semitone bend to active voices and retain it for notes
    /// triggered afterwards.
    pub fn pitch_bend(&mut self, semitones: f32) {
        self.pitch_bend_semitones = if semitones.is_finite() {
            semitones
        } else {
            0.0
        };
        for voice in &mut self.voices {
            if voice.active {
                voice.pitch_bend(self.pitch_bend_semitones);
            }
        }
    }

    /// Release all held voices, leaving existing release tails intact, and
    /// drop every note event still queued for the next block, so no note
    /// starts after the stop.
    pub fn stop_all(&mut self) {
        let mut events = std::mem::take(&mut self.events);
        for queued in events.drain(..) {
            if let PoolEvent::On { expression, .. } = queued.event {
                self.retire_expression(expression);
            }
        }
        self.events = events;
        self.held.clear();
        for voice in &mut self.voices {
            if voice.is_held() {
                voice.note_off();
            }
        }
    }

    /// Set aside an expression a voice stopped using, for
    /// [`SynthVoicePool::hand_back`]. An expression that owns no memory is
    /// dropped at once. The outbox has room for the events of a block and
    /// one per voice, so setting aside does not allocate.
    fn retire_expression(&mut self, expression: NoteExpression) {
        if expression.holds_memory() {
            if self.outbox.len() < self.outbox.capacity() {
                self.outbox.push(expression);
            } else {
                // More live notes arrived between two blocks than there is
                // room for. Keep the memory rather than free it here, and
                // count it.
                std::mem::forget(expression);
                self.outbox_lost += 1;
            }
        }
    }

    /// Hand the expressions the voices stopped using to `retirer`.
    pub fn hand_back(&mut self, retirer: &mut super::retire::Retirer) {
        for expression in self.outbox.drain(..) {
            retirer.retire_expression(expression);
        }
        retirer.count_lost(std::mem::take(&mut self.outbox_lost));
    }

    /// Start note `note` now, before the next block. Live notes start this
    /// way, so they need no room in the queue.
    #[allow(clippy::too_many_arguments)]
    pub fn start_note(
        &mut self,
        note: VoiceId,
        pitch: u8,
        velocity: f64,
        pan: f32,
        adsr: Option<(f64, f64, f32, f64)>,
        expression: NoteExpression,
    ) {
        self.apply(PoolEvent::On { note, pitch, velocity, pan, adsr, expression });
    }

    /// Release note `note` now, before the next block.
    pub fn release_note(&mut self, note: VoiceId) {
        self.apply(PoolEvent::Off { note });
    }

    /// Process all active voices, summing into the stereo L/R mix, and return
    /// the mono downmix.
    ///
    /// The returned slice is the −3 dB fold-down `(L + R) · √½`. For a centred
    /// mono voice this is exactly the pre-stereo per-voice sample (centre pan is
    /// √½ on each side, so `(√½·v + √½·v)·√½ = v`), so every mono / in-graph
    /// consumer — buses, FX, mono renders — is byte-compatible with the old
    /// mono pool. Stereo consumers read `left()` / `right()` instead.
    pub fn process(&mut self, ctx: &ProcessContext) -> &[f32] {
        let block_size = ctx.block_size;
        self.mix_left.resize(block_size, 0.0);
        self.mix_left.fill(0.0);
        self.mix_right.resize(block_size, 0.0);
        self.mix_right.fill(0.0);
        self.mix_buffer.resize(block_size, 0.0);

        // Render up to each queued event's frame, then apply it, so a note
        // starts and ends at its own frame.
        self.sounded = false;
        let mut events = std::mem::take(&mut self.events);
        let mut position = 0;
        for queued in events.drain(..) {
            let at = queued.offset.min(block_size);
            if at > position {
                self.render(ctx, position, at - position);
                position = at;
            }
            self.apply(queued.event);
        }
        self.events = events;
        if position < block_size {
            self.render(ctx, position, block_size - position);
        }

        const FRAC_1_SQRT_2: f32 = std::f32::consts::FRAC_1_SQRT_2;
        for i in 0..block_size {
            self.mix_buffer[i] = (self.mix_left[i] + self.mix_right[i]) * FRAC_1_SQRT_2;
        }

        &self.mix_buffer
    }

    /// Render every active voice over `len` frames from frame `from`.
    fn render(&mut self, ctx: &ProcessContext, from: usize, len: usize) {
        let (mix_l, mix_r) = (&mut self.mix_left, &mut self.mix_right);
        for voice in &mut self.voices {
            if !voice.active {
                continue;
            }
            self.sounded = true;
            voice.process_range(ctx, from, len, mix_l, mix_r);
            if !voice.active {
                self.active_voice_count = self.active_voice_count.saturating_sub(1);
            }
        }
    }

    /// Left channel of the most recent `process` block.
    pub fn left(&self) -> &[f32] {
        &self.mix_left
    }

    /// Right channel of the most recent `process` block.
    pub fn right(&self) -> &[f32] {
        &self.mix_right
    }

    /// Number of currently active voices.
    pub fn active_count(&self) -> usize {
        self.active_voice_count
    }
}

/// A `Processor` adapter that wraps a `SynthVoicePool` so the pool's output
/// flows through the signal graph as a normal node, into track effects, bus
/// sends and the master mix.
///
/// The node has two lanes: the pool's left sum, then its right sum, each
/// scaled by `√2`. At that scale a centred voice gives the same value `v` on
/// both lanes, which is the mono sample the pool's voice renders, so a track
/// effect hears a centred note at the level a one-channel chain hears it.
pub struct VoicePoolNode {
    pool: SynthVoicePool,
}

impl VoicePoolNode {
    pub fn new(pool: SynthVoicePool) -> Self {
        Self { pool }
    }

    pub fn pool(&self) -> &SynthVoicePool {
        &self.pool
    }

    pub fn pool_mut(&mut self) -> &mut SynthVoicePool {
        &mut self.pool
    }

    pub fn note_on(&mut self, pitch: u8, velocity: f64, adsr: Option<(f64, f64, f32, f64)>) {
        self.pool.note_on(pitch, velocity, adsr);
    }

    pub fn note_off(&mut self, pitch: u8) {
        self.pool.note_off(pitch);
    }

    pub fn pitch_bend(&mut self, semitones: f32) {
        self.pool.pitch_bend(semitones);
    }

    pub fn stop_all(&mut self) {
        self.pool.stop_all();
    }

    pub fn active_count(&self) -> usize {
        self.pool.active_count()
    }

    /// Left channel of the pool's most recent processed block.
    pub fn left(&self) -> &[f32] {
        self.pool.left()
    }

    /// Right channel of the pool's most recent processed block.
    pub fn right(&self) -> &[f32] {
        self.pool.right()
    }
}

impl Processor for VoicePoolNode {
    fn process(&mut self, ctx: &ProcessContext, _inputs: &[&[f32]], output: &mut [f32]) {
        const SQRT_2: f32 = std::f32::consts::SQRT_2;
        let _ = self.pool.process(ctx);
        let frames = output.len() / 2;
        let (out_l, out_r) = output.split_at_mut(frames);
        for (lane, side) in [(out_l, self.pool.left()), (out_r, self.pool.right())] {
            let len = lane.len().min(side.len());
            for i in 0..len {
                lane[i] = side[i] * SQRT_2;
            }
            lane[len..].fill(0.0);
        }
    }

    fn lanes(&self) -> usize {
        2
    }

    fn takes_input(&self) -> bool {
        false
    }

    fn set_param(&mut self, _name: &str, _value: f32) {}

    fn reset(&mut self) {}

    fn debug_name(&self) -> &'static str {
        "VoicePool"
    }

    fn note_on(&mut self, pitch: u8, velocity: f64, adsr: Option<(f64, f64, f32, f64)>) {
        self.pool.note_on(pitch, velocity, adsr);
    }

    fn note_on_panned(&mut self, pitch: u8, velocity: f64, pan: f32, adsr: Option<(f64, f64, f32, f64)>) {
        self.pool.note_on_panned(pitch, velocity, pan, adsr);
    }

    fn note_on_expressive(
        &mut self,
        pitch: u8,
        velocity: f64,
        pan: f32,
        adsr: Option<(f64, f64, f32, f64)>,
        expression: NoteExpression,
    ) {
        self.pool
            .note_on_expressive(pitch, velocity, pan, adsr, expression);
    }

    fn note_on_at(
        &mut self,
        offset: usize,
        note: VoiceId,
        pitch: u8,
        velocity: f64,
        pan: f32,
        adsr: Option<(f64, f64, f32, f64)>,
        expression: NoteExpression,
    ) {
        self.pool.note_on_at(offset, note, pitch, velocity, pan, adsr, expression);
    }

    fn note_off(&mut self, pitch: u8) {
        self.pool.note_off(pitch);
    }

    fn note_off_at(&mut self, offset: usize, note: VoiceId, _pitch: u8) {
        self.pool.note_off_at(offset, note);
    }

    fn reserve_events(&mut self, events: usize) {
        self.pool.reserve_events(events);
    }

    fn sounded_last_block(&self) -> bool {
        self.pool.sounded_last_block()
    }

    fn pitch_bend(&mut self, semitones: f32) {
        self.pool.pitch_bend(semitones);
    }

    fn stop_all(&mut self) {
        self.pool.stop_all();
    }

    fn start_note(
        &mut self,
        note: VoiceId,
        pitch: u8,
        velocity: f64,
        pan: f32,
        adsr: Option<(f64, f64, f32, f64)>,
        expression: NoteExpression,
    ) {
        self.pool.start_note(note, pitch, velocity, pan, adsr, expression);
    }

    fn release_note(&mut self, note: VoiceId, _pitch: u8) {
        self.pool.release_note(note);
    }

    fn hand_back(&mut self, retirer: &mut super::retire::Retirer) {
        self.pool.hand_back(retirer);
    }

    fn active_count(&self) -> usize {
        self.pool.active_count()
    }

    fn prepare(&mut self, sample_rate: f64, max_frames: usize) {
        self.pool.prepare(sample_rate, max_frames);
    }

    fn holds_sound(&self) -> bool {
        self.pool.active_count() > 0 || !self.pool.events.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::graph::{Constant, PassThrough};
    use crate::audio::buffer::BufferPool;

    /// Owns a `BufferPool` and lends it to a `ProcessContext`.
    ///
    /// Replaces the previous `Box::leak` pattern, which permanently leaked the
    /// pool allocation — harmless in short-lived tests but incompatible with
    /// memory sanitizers and MIRI.
    struct TestCtx {
        buffers: BufferPool,
        sample_rate: f64,
        block_size: usize,
    }

    impl TestCtx {
        fn new(sample_rate: f64, block_size: usize) -> Self {
            Self { buffers: BufferPool::new(block_size, 8), sample_rate, block_size }
        }

        fn ctx(&mut self) -> ProcessContext<'_> {
            ProcessContext {
                sample_rate: self.sample_rate,
                block_size: self.block_size,
                channels: 1,
                buffers: &mut self.buffers,
                time_samples: 0,
                tempo: 120.0,
                time_sig: (4, 4),
                tempo_map: &[],
                mod_sources: None,
            }
        }
    }

    fn rms(buf: &[f32]) -> f32 {
        let sum: f32 = buf.iter().map(|s| s * s).sum();
        (sum / buf.len() as f32).sqrt()
    }

    #[test]
    fn single_processor_chain_produces_output() {
        let template: Vec<Box<dyn Processor>> = vec![Box::new(Constant::new(0.5))];
        let mut pool = SynthVoicePool::new(&template, 4, 256, 44100.0).unwrap();
        pool.note_on(69, 0.8, None);

        let mut tc = TestCtx::new(44100.0, 256);
        let ctx = tc.ctx();
        let output = pool.process(&ctx);
        assert!(rms(output) > 0.01, "single-processor chain should produce output, got rms={}", rms(output));
    }

    #[test]
    fn three_processor_chain_passes_signal() {
        let template: Vec<Box<dyn Processor>> = vec![
            Box::new(Constant::new(0.5)),
            Box::new(PassThrough),
            Box::new(PassThrough),
        ];
        let mut pool = SynthVoicePool::new(&template, 4, 256, 44100.0).unwrap();
        pool.note_on(69, 0.8, None);

        let mut tc = TestCtx::new(44100.0, 256);
        let ctx = tc.ctx();
        let output = pool.process(&ctx);
        assert!(rms(output) > 0.01, "three-processor chain should pass signal through, got rms={}", rms(output));
    }

    #[test]
    fn saw_oscillator_through_voice_pool() {
        use crate::stdlib::osc::Saw;

        let template: Vec<Box<dyn Processor>> = vec![Box::new(Saw::new(440.0))];
        let mut pool = SynthVoicePool::new(&template, 4, 256, 44100.0).unwrap();
        pool.note_on(69, 0.8, None);

        let mut tc = TestCtx::new(44100.0, 256);
        let ctx = tc.ctx();
        let output = pool.process(&ctx);
        assert!(rms(output) > 0.01, "saw oscillator should produce output, got rms={}", rms(output));
    }

    #[test]
    fn lpf_reduces_energy() {
        use crate::stdlib::osc::Saw;
        use crate::stdlib::filter::Lpf;

        let dry_template: Vec<Box<dyn Processor>> = vec![Box::new(Saw::new(440.0))];
        let filtered_template: Vec<Box<dyn Processor>> = vec![
            Box::new(Saw::new(440.0)),
            Box::new(Lpf::new(500.0, 0.0)),
        ];

        let mut dry_pool = SynthVoicePool::new(&dry_template, 4, 256, 44100.0).unwrap();
        let mut filt_pool = SynthVoicePool::new(&filtered_template, 4, 256, 44100.0).unwrap();

        dry_pool.note_on(69, 0.8, None);
        filt_pool.note_on(69, 0.8, None);

        let mut tc1 = TestCtx::new(44100.0, 256);
        let dry_output = dry_pool.process(&tc1.ctx()).to_vec();

        let mut tc2 = TestCtx::new(44100.0, 256);
        let filt_output = filt_pool.process(&tc2.ctx()).to_vec();

        let dry_rms = rms(&dry_output);
        let filt_rms = rms(&filt_output);

        assert!(filt_rms < dry_rms, "filter should reduce energy: dry_rms={}, filt_rms={}", dry_rms, filt_rms);
        assert!(filt_rms > 0.001, "filter should not kill signal entirely, got rms={}", filt_rms);
    }

    #[test]
    fn note_on_drives_per_voice_filter_key_tracking() {
        use crate::stdlib::filter::Lpf;
        use crate::stdlib::osc::Saw;

        let fixed_template: Vec<Box<dyn Processor>> = vec![
            Box::new(Saw::new(440.0)),
            Box::new(Lpf::new(500.0, 0.0)),
        ];
        let tracked_template: Vec<Box<dyn Processor>> = vec![
            Box::new(Saw::new(440.0)),
            Box::new(Lpf::new(500.0, 0.0).with_key_tracking(1.0, 60.0)),
        ];
        let mut fixed = SynthVoicePool::new(&fixed_template, 2, 256, 44100.0).unwrap();
        let mut tracked = SynthVoicePool::new(&tracked_template, 2, 256, 44100.0).unwrap();
        fixed.note_on(84, 1.0, None);
        tracked.note_on(84, 1.0, None);
        let mut fixed_ctx = TestCtx::new(44100.0, 256);
        let mut tracked_ctx = TestCtx::new(44100.0, 256);
        let fixed_out = fixed.process(&fixed_ctx.ctx()).to_vec();
        let tracked_out = tracked.process(&tracked_ctx.ctx()).to_vec();
        assert!(
            rms(&tracked_out) > rms(&fixed_out) * 1.25,
            "the high note should open its own tracked filter: fixed={}, tracked={}",
            rms(&fixed_out), rms(&tracked_out),
        );
    }

    #[test]
    fn note_off_releases_voice() {
        let template: Vec<Box<dyn Processor>> = vec![Box::new(Constant::new(0.5))];
        let mut pool = SynthVoicePool::new(&template, 4, 256, 44100.0).unwrap();
        pool.note_on(69, 0.8, None);
        assert_eq!(pool.active_count(), 1);

        pool.note_off(69);

        // Process several blocks to allow release envelope to finish
        let mut tc = TestCtx::new(44100.0, 256);
        let ctx = tc.ctx();
        for _ in 0..50 {
            pool.process(&ctx);
        }

        assert_eq!(pool.active_count(), 0, "voice should be released after note_off and release envelope");
    }

    #[test]
    fn voice_steal_keeps_active_count_capped() {
        let template: Vec<Box<dyn Processor>> = vec![Box::new(Constant::new(0.5))];
        let mut pool = SynthVoicePool::new(&template, 2, 256, 44100.0).unwrap();
        pool.note_on(60, 0.8, None);
        pool.note_on(64, 0.8, None);
        assert_eq!(pool.active_count(), 2);

        // The third note cuts the oldest voice. The cut voice falls silent
        // within a block, and then two voices sound.
        pool.note_on(67, 0.8, None);
        let mut tc = TestCtx::new(44100.0, 256);
        let ctx = tc.ctx();
        pool.process(&ctx);
        assert_eq!(pool.active_count(), 2);

        pool.note_off(60);
        pool.note_off(64);
        pool.note_off(67);
        for _ in 0..50 {
            pool.process(&ctx);
        }
        assert_eq!(pool.active_count(), 0);
    }

    #[test]
    fn peak_output_within_sane_range() {
        use crate::stdlib::osc::Saw;

        let template: Vec<Box<dyn Processor>> = vec![Box::new(Saw::new(440.0))];
        let mut pool = SynthVoicePool::new(&template, 8, 256, 44100.0).unwrap();

        // Trigger 4 simultaneous notes
        pool.note_on(60, 0.8, None);
        pool.note_on(64, 0.8, None);
        pool.note_on(67, 0.8, None);
        pool.note_on(72, 0.8, None);

        let mut tc = TestCtx::new(44100.0, 256);
        let ctx = tc.ctx();
        let output = pool.process(&ctx);

        let peak = output.iter().map(|s| s.abs()).fold(0.0f32, f32::max);
        assert!(peak < 1.5, "peak should not clip: peak={}", peak);
        assert!(peak > 0.01, "output should not be silent: peak={}", peak);
    }

    #[test]
    fn graph_extracted_chain_produces_output() {
        // This test goes through the REAL code path: graph → extract_chain → clone → pool
        // (Our other tests create templates directly, bypassing graph extraction)
        use crate::stdlib::osc::Saw;
        use crate::stdlib::filter::Lpf;
        use crate::audio::graph::SignalGraph;

        let mut graph = SignalGraph::new(44100.0, 256, 1);
        let saw_id = graph.add_node(Box::new(Saw::new(440.0)));
        let lpf_id = graph.add_node(Box::new(Lpf::new(800.0, 0.5)));
        graph.connect(saw_id, lpf_id);

        let chain = graph.extract_chain(lpf_id);
        assert_eq!(chain.len(), 2, "chain should be [Saw, Lpf]");
        assert_eq!(chain[0], saw_id);
        assert_eq!(chain[1], lpf_id);

        let template = graph.clone_chain_processors(&chain)
            .expect("clone_chain_processors should succeed");
        assert_eq!(template.len(), 2);

        let mut pool = SynthVoicePool::new(&template, 4, 256, 44100.0)
            .expect("pool creation should succeed");
        pool.note_on(69, 0.8, None);

        let mut tc = TestCtx::new(44100.0, 256);
        let ctx = tc.ctx();
        let output = pool.process(&ctx);
        let r = rms(output);
        assert!(r > 0.01, "graph-extracted chain should produce output, got rms={}", r);
    }

    #[test]
    fn graph_extracted_modulated_chain_produces_output() {
        // Same as above but with lpf_mod-style modulation (LFO + Saw → Lpf)
        use crate::stdlib::osc::Saw;
        use crate::stdlib::filter::Lpf;
        use crate::audio::graph::SignalGraph;
        use crate::audio::modulation::{Lfo, LfoShape};

        let mut graph = SignalGraph::new(44100.0, 256, 1);
        let lfo_id = graph.add_node(Box::new(Lfo::new(4.0, LfoShape::Sine)));
        let saw_id = graph.add_node(Box::new(Saw::new(440.0)));
        let lpf_id = graph.add_node(Box::new(Lpf::new(300.0, 0.7).with_mod_depth(2000.0)));

        // lpf_mod connects LFO first, Arrow connects Saw second
        graph.connect(lfo_id, lpf_id);
        graph.connect(saw_id, lpf_id);

        let chain = graph.extract_chain(lpf_id);
        assert_eq!(chain.len(), 2, "chain should be [Saw, Lpf], not [LFO, Lpf]");
        assert_eq!(chain[0], saw_id, "first in chain should be Saw (audio), not LFO");
        assert_eq!(chain[1], lpf_id);

        let template = graph.clone_chain_processors(&chain)
            .expect("clone_chain_processors should succeed");

        let mut pool = SynthVoicePool::new(&template, 4, 256, 44100.0)
            .expect("pool creation should succeed");
        pool.note_on(69, 0.8, None);

        let mut tc = TestCtx::new(44100.0, 256);
        let ctx = tc.ctx();
        let output = pool.process(&ctx);
        let r = rms(output);
        assert!(r > 0.01, "modulated graph-extracted chain should produce output, got rms={}", r);
    }

    #[test]
    fn voice_pool_node_matches_bare_pool_output() {
        // Wrapping a pool as a Processor must not change its output. If this drifts,
        // every test downstream of α.1 silently changes meaning.
        use crate::stdlib::osc::Saw;

        let template: Vec<Box<dyn Processor>> = vec![Box::new(Saw::new(440.0))];
        let mut bare = SynthVoicePool::new(&template, 4, 256, 44100.0).unwrap();
        let wrapped_pool = SynthVoicePool::new(&template, 4, 256, 44100.0).unwrap();
        let mut node = VoicePoolNode::new(wrapped_pool);

        bare.note_on(69, 0.8, None);
        node.note_on(69, 0.8, None);

        let mut tc1 = TestCtx::new(44100.0, 256);
        let bare_out = bare.process(&tc1.ctx()).to_vec();

        // The node writes two lanes: the pool's left and right, at √2.
        let mut wrapped_out = vec![0.0f32; 512];
        let mut tc2 = TestCtx::new(44100.0, 256);
        node.process(&tc2.ctx(), &[], &mut wrapped_out);
        let (lane_l, lane_r) = wrapped_out.split_at(256);

        for i in 0..256 {
            let sqrt_2 = std::f32::consts::SQRT_2;
            assert_eq!(lane_l[i], bare.left()[i] * sqrt_2, "left lane differs at {i}");
            assert_eq!(lane_r[i], bare.right()[i] * sqrt_2, "right lane differs at {i}");
            // The mid of the two lanes is the pool's mono mix.
            let mid = (lane_l[i] + lane_r[i]) * 0.5;
            assert!((mid - bare_out[i]).abs() < 1e-6, "mid {mid} vs mono {} at {i}", bare_out[i]);
        }
    }

    #[test]
    fn voice_pool_node_audio_flows_through_bus_fx_chain() {
        // The point of Sprint α.0: a polyphonic voice pool, once wrapped as a graph
        // node, can be wired into a bus and have its audio actually processed by the
        // bus's effect chain. This is the missing piece behind PL-000009 for the DAW.
        use crate::stdlib::osc::Saw;
        use crate::stdlib::filter::Lpf;
        use crate::audio::graph::SignalGraph;

        fn render(use_bus_fx: bool) -> f32 {
            let template: Vec<Box<dyn Processor>> = vec![Box::new(Saw::new(440.0))];
            let mut pool = SynthVoicePool::new(&template, 4, 256, 44100.0).unwrap();
            pool.note_on(69, 0.8, None);
            let node = VoicePoolNode::new(pool);

            let mut graph = SignalGraph::new(44100.0, 256, 1);
            let pool_id = graph.add_node(Box::new(node));

            let _ = graph.create_bus("master"); // NodeId accessed by name via get_bus_output
            assert!(graph.send_to_bus(pool_id, "master"));

            let output_id = if use_bus_fx {
                let lpf_id = graph.add_node(Box::new(Lpf::new(300.0, 0.0)));
                assert!(graph.set_bus_effects("master", lpf_id));
                lpf_id
            } else {
                graph.get_bus_output("master").expect("bus exists")
            };
            graph.set_output(output_id);

            let buffers = Box::leak(Box::new(BufferPool::new(256, 8)));
            let mut ctx = ProcessContext {
                sample_rate: 44100.0,
                block_size: 256,
            channels: 1,
                buffers,
                time_samples: 0,
                tempo: 120.0,
                time_sig: (4, 4),
                tempo_map: &[],
                mod_sources: None,
            };
            let out = graph.process(&mut ctx).expect("graph has output");
            rms(out)
        }

        let dry = render(false);
        let filtered = render(true);

        assert!(dry > 0.01, "dry bus output must produce audio, got rms={}", dry);
        assert!(filtered > 0.0001, "filtered bus output must not be silent, got rms={}", filtered);
        assert!(
            filtered < dry * 0.8,
            "bus LPF must measurably reduce energy: dry={}, filtered={}",
            dry,
            filtered
        );
    }

    // --- Sprint 592: stereo voice sum ---------------------------------------
    //
    // NB on the existing mono tests above: they all trigger *centred* notes and
    // read `process()`'s mono downmix, which is `(L+R)·√½`. For a centred voice
    // (constant-power pan = √½ on each side) that is exactly the pre-stereo
    // per-voice sample, so those tests keep their original meaning unchanged —
    // the stereo refactor is level-compatible in mono by construction. The tests
    // below prove the new stereo behaviour that the downmix deliberately hides.

    fn rms_of(buf: &[f32]) -> f32 {
        rms(buf)
    }

    #[test]
    fn centered_voice_downmix_is_mono_level_compatible() {
        // A centred voice must have L == R, and the mono downmix must equal that
        // channel's level (no −3 dB shift, no boost) — i.e. mono renders are
        // untouched by the stereo sum.
        use crate::stdlib::osc::Saw;
        let template: Vec<Box<dyn Processor>> = vec![Box::new(Saw::new(440.0))];
        let mut pool = SynthVoicePool::new(&template, 4, 256, 44100.0).unwrap();
        pool.note_on(69, 0.8, None); // centred (pan = 0)

        let mut tc = TestCtx::new(44100.0, 256);
        let mono = pool.process(&tc.ctx()).to_vec();
        let (l, r) = (pool.left().to_vec(), pool.right().to_vec());

        for i in 0..256 {
            assert!((l[i] - r[i]).abs() < 1e-6, "centred voice must be balanced L==R");
            // downmix == (L+R)/√2 == L/√2·2·... == L·√2; and L == v·√½ so downmix == v.
            let expected = (l[i] + r[i]) * std::f32::consts::FRAC_1_SQRT_2;
            assert!((mono[i] - expected).abs() < 1e-6);
        }
    }

    #[test]
    fn per_voice_pan_places_a_hard_left_note_on_the_left() {
        // A single hard-left note (pan = -1) must put ~all its energy in L and
        // near-nothing in R — proving pan is a genuine per-voice property.
        use crate::stdlib::osc::Saw;
        let template: Vec<Box<dyn Processor>> = vec![Box::new(Saw::new(440.0))];
        let mut pool = SynthVoicePool::new(&template, 4, 256, 44100.0).unwrap();
        pool.note_on_panned(69, 0.8, -1.0, None);

        let mut tc = TestCtx::new(44100.0, 256);
        let _ = pool.process(&tc.ctx());
        let (lrms, rrms) = (rms_of(pool.left()), rms_of(pool.right()));
        assert!(lrms > 0.01, "hard-left note must have left energy, got {lrms}");
        assert!(rrms < lrms * 0.05, "hard-left note must be near-silent on right: L={lrms} R={rrms}");
    }

    #[test]
    fn simultaneous_divergent_pans_do_not_collapse() {
        // Two notes sounding at once, one hard-left one hard-right, must both be
        // audible on their own side — the exact case the sprint-591 track-pan
        // shim collapsed to the later note's pan.
        use crate::stdlib::osc::Saw;
        let template: Vec<Box<dyn Processor>> = vec![Box::new(Saw::new(440.0))];
        let mut pool = SynthVoicePool::new(&template, 4, 256, 44100.0).unwrap();
        pool.note_on_panned(60, 0.8, -1.0, None); // hard left
        pool.note_on_panned(72, 0.8, 1.0, None);  // hard right

        let mut tc = TestCtx::new(44100.0, 256);
        let _ = pool.process(&tc.ctx());
        let (lrms, rrms) = (rms_of(pool.left()), rms_of(pool.right()));
        assert!(lrms > 0.01 && rrms > 0.01, "both sides must be audible: L={lrms} R={rrms}");
        // Low inter-channel correlation is the signature of a genuinely wide
        // image (two decorrelated notes), not a centred/duplicated one.
        let l = pool.left();
        let r = pool.right();
        let dot: f32 = l.iter().zip(r).map(|(a, b)| a * b).sum();
        let corr = dot / (rms_of(l) * rms_of(r) * l.len() as f32).max(1e-9);
        assert!(corr.abs() < 0.5, "divergent-pan notes must be decorrelated, corr={corr}");
    }

    #[test]
    fn spread_supersaw_renders_true_stereo_through_the_pool() {
        // A single spread SuperSaw voice must reach the pool's L/R with a real
        // stereo image (side energy present, side/mid ≥ −12 dB) — width from ONE
        // track, the sprint-586 gap. A zero-spread supersaw stays mono.
        use crate::stdlib::osc::SuperSaw;

        fn side_mid_db(pool: &SynthVoicePool) -> f32 {
            let (l, r) = (pool.left(), pool.right());
            let side: f32 = l.iter().zip(r).map(|(a, b)| (a - b) * (a - b)).sum();
            let mid: f32 = l.iter().zip(r).map(|(a, b)| (a + b) * (a + b)).sum();
            10.0 * (side / mid.max(1e-12)).log10()
        }

        let wide: Vec<Box<dyn Processor>> =
            vec![Box::new(SuperSaw::new(440.0, 9, 30.0).with_spread(1.0))];
        let mut wide_pool = SynthVoicePool::new(&wide, 4, 512, 44100.0).unwrap();
        wide_pool.note_on(69, 0.9, None);
        let mut tc = TestCtx::new(44100.0, 512);
        let _ = wide_pool.process(&tc.ctx());
        let sm = side_mid_db(&wide_pool);
        assert!(sm >= -12.0, "spread supersaw must be wide: side/mid={sm} dB");

        let narrow: Vec<Box<dyn Processor>> =
            vec![Box::new(SuperSaw::new(440.0, 7, 25.0).with_spread(0.0))];
        let mut narrow_pool = SynthVoicePool::new(&narrow, 4, 512, 44100.0).unwrap();
        narrow_pool.note_on(69, 0.9, None);
        let mut tc2 = TestCtx::new(44100.0, 512);
        let _ = narrow_pool.process(&tc2.ctx());
        for (l, r) in narrow_pool.left().iter().zip(narrow_pool.right()) {
            assert!((l - r).abs() < 1e-4, "zero-spread supersaw must stay mono");
        }
    }

    #[test]
    fn modulated_filter_produces_varying_output() {
        use crate::stdlib::osc::Saw;
        use crate::stdlib::filter::Lpf;
        use crate::audio::modulation::{Lfo, LfoShape};

        // Build a filter with embedded LFO mod_source (simulating voice pool extraction)
        let lfo: Box<dyn Processor> = Box::new(Lfo::new(4.0, LfoShape::Sine));
        let mut lpf = Lpf::new(300.0, 0.7).with_mod_depth(2000.0);
        lpf.set_mod_source(lfo);

        let template: Vec<Box<dyn Processor>> = vec![
            Box::new(Saw::new(440.0)),
            Box::new(lpf),
        ];

        let mut pool = SynthVoicePool::new(&template, 4, 4410, 44100.0).unwrap();
        pool.note_on(69, 0.8, None);

        let mut tc = TestCtx::new(44100.0, 4410);
        let ctx = tc.ctx();
        let output = pool.process(&ctx);

        // Should produce audible output
        let rms_val = rms(output);
        assert!(rms_val > 0.001, "modulated filter pool should produce output, got rms={}", rms_val);

        // Output should vary over time (the LFO sweeps the cutoff)
        let first_quarter: f32 = output[..1102].iter().map(|s| s * s).sum::<f32>() / 1102.0;
        let third_quarter: f32 = output[2205..3307].iter().map(|s| s * s).sum::<f32>() / 1102.0;
        let diff = (first_quarter - third_quarter).abs();
        assert!(diff > 0.0001, "output energy should vary across block due to LFO, diff={}", diff);
    }
}

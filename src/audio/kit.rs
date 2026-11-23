//! A drum kit made of sounds.
//!
//! A [`KitNode`] holds pads. Each pad has a pitch and a sound of its own: a
//! drum, or a pool of synth voices built from a synth chain or a sample. A note
//! plays the pad at its pitch, and the pad plays its sound at the pad's own
//! note. A note on a pitch without a pad is silent.
//!
//! The node writes two lanes, the left and the right sum of its pads, like a
//! [`super::VoicePoolNode`]. A centred mono hit gives its own sample on both
//! lanes, so a sound in a pad is as loud as the same sound on a track of its
//! own. Each pad then applies its level and its pan.
//!
//! A duck can listen to one pad. The kit then adds that pad's two lanes, after
//! the pad's level and pan, into a [`PadSidechain`], and a [`PadTap`] node
//! writes them into the graph for the duck to read.

use super::drum::{DrumModel, DrumState};
use super::graph::{ProcessContext, Processor};
use super::scheduler::NoteExpression;
use super::stereo::{BlockClock, StereoChain};
use super::synth_voice::SynthVoicePool;
use super::voice::VoiceId;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

/// How many hits of one drum pad can sound at once. A fifth hit takes the
/// place of the oldest.
const DRUM_HITS: usize = 4;

/// An amplitude envelope: attack, decay, sustain level and release.
pub type Envelope = (f64, f64, f32, f64);

/// What a pad plays.
///
/// A voice pool is far larger than a drum. A kit holds a handful of pads,
/// built once off the audio thread and never moved after, so the room a drum
/// pad leaves unused costs a few hundred bytes per kit. A boxed pool would
/// cost a pointer to follow for each pad in every block instead.
#[allow(clippy::large_enum_variant)] // see above: the pads stay put
pub enum PadSound {
    /// A synth chain or a sample, one voice per note, shaped by the sound's
    /// own envelope. A `one_shot` sound has no envelope of its own, such as a
    /// bare audio file. Each hit then plays to the end of the sound, whatever
    /// the length of its note, as a drum hit does.
    Voices { pool: SynthVoicePool, envelope: Option<Envelope>, one_shot: bool },
    /// A drum voice. Each hit plays to its natural end.
    Drum { model: DrumModel },
}

/// One pad of a kit.
pub struct KitPad {
    /// The note pitch that plays this pad.
    pub pitch: u8,
    /// The pitch the pad's sound plays at.
    pub note: u8,
    /// Linear gain of the pad.
    pub gain: f32,
    /// Pan from -1 (left) to 1 (right).
    pub pan: f32,
    pub sound: PadSound,
    /// The stages after the sound's envelope or drum, run on the sum of the
    /// pad's hits.
    pub effects: StereoChain,
}

impl KitPad {
    pub fn new(pitch: u8, note: u8, gain: f32, pan: f32, sound: PadSound, effects: StereoChain) -> Self {
        Self { pitch, note, gain, pan, sound, effects }
    }
}

/// The sound of one pad, passed from the kits that play it to a [`PadTap`].
///
/// Every kit that plays the pad adds its block into the sidechain, so the
/// lanes of a track split over several voice lanes or sections add up. The tap
/// reads the sum and clears it. The graph runs every kit before the tap,
/// because each kit is an input of the tap.
pub struct PadSidechain {
    left: Box<[AtomicU32]>,
    right: Box<[AtomicU32]>,
}

impl PadSidechain {
    /// A sidechain for blocks of up to `frames` frames.
    pub fn new(frames: usize) -> Arc<Self> {
        let lane = || (0..frames).map(|_| AtomicU32::new(0f32.to_bits())).collect::<Box<[_]>>();
        Arc::new(Self { left: lane(), right: lane() })
    }

    fn add(&self, left: &[f32], right: &[f32], gain_l: f32, gain_r: f32) {
        for (lane, samples, gain) in [(&self.left, left, gain_l), (&self.right, right, gain_r)] {
            for (slot, sample) in lane.iter().zip(samples) {
                let sum = f32::from_bits(slot.load(Ordering::Relaxed)) + sample * gain;
                slot.store(sum.to_bits(), Ordering::Relaxed);
            }
        }
    }

    /// Move the sum into `left` and `right` and clear it.
    fn take(&self, left: &mut [f32], right: &mut [f32]) {
        for (lane, out) in [(&self.left, left), (&self.right, right)] {
            for (i, sample) in out.iter_mut().enumerate() {
                *sample = lane.get(i).map_or(0.0, |slot| f32::from_bits(slot.swap(0f32.to_bits(), Ordering::Relaxed)));
            }
        }
    }
}

/// A graph node that writes the sound of one kit pad as two lanes, the left
/// and the right. A duck reads it as its trigger. Its inputs are the kits that
/// play the pad, and it reads their pad through its [`PadSidechain`].
pub struct PadTap {
    sidechain: Arc<PadSidechain>,
}

impl PadTap {
    pub fn new(sidechain: Arc<PadSidechain>) -> Self {
        Self { sidechain }
    }
}

impl Processor for PadTap {
    fn process(&mut self, _ctx: &ProcessContext, _inputs: &[&[f32]], output: &mut [f32]) {
        let frames = output.len() / 2;
        let (left, right) = output.split_at_mut(frames);
        self.sidechain.take(left, right);
    }

    fn lanes(&self) -> usize {
        2
    }

    /// The kits only order the graph. Their mixed sound is not the pad's.
    fn input_kind(&self, _index: usize, _count: usize) -> super::graph::InputKind {
        super::graph::InputKind::Control
    }

    fn set_param(&mut self, _name: &str, _value: f32) {}

    fn reset(&mut self) {}

    fn debug_name(&self) -> &'static str {
        "PadTap"
    }

    fn active_count(&self) -> usize {
        1
    }
}

/// The running state of one pad.
struct PadVoice {
    pad: KitPad,
    hits: [DrumState; DRUM_HITS],
    /// The hit slot the next drum hit takes when every slot is sounding.
    next_hit: usize,
    left: Vec<f32>,
    right: Vec<f32>,
    /// Whether the pad wrote sound into `left` and `right` this block.
    sounded: bool,
}

/// A drum hit waiting for its frame in the next block.
struct QueuedHit {
    offset: usize,
    pad: usize,
    velocity: f64,
}

/// A graph node that plays a kit. See the module documentation.
pub struct KitNode {
    pads: Vec<PadVoice>,
    /// The pad index of each pitch.
    by_pitch: [Option<u8>; 128],
    /// Drum hits of the next block, in frame order.
    hits: Vec<QueuedHit>,
    scratch: Vec<f32>,
    sounded: bool,
    /// The pads a duck listens to: the pad index and where its sound goes.
    taps: Vec<(usize, Arc<PadSidechain>)>,
}

impl KitNode {
    pub fn new(pads: Vec<KitPad>, block_size: usize) -> Self {
        let mut by_pitch = [None; 128];
        let pads: Vec<PadVoice> = pads
            .into_iter()
            .enumerate()
            .map(|(i, pad)| {
                by_pitch[pad.pitch as usize & 127] = Some(i as u8);
                PadVoice {
                    pad,
                    hits: std::array::from_fn(|slot| DrumState::with_seed(0x9E37_79B9 ^ ((i * DRUM_HITS + slot) as u32 + 1))),
                    next_hit: 0,
                    left: vec![0.0; block_size],
                    right: vec![0.0; block_size],
                    sounded: false,
                }
            })
            .collect();
        Self { pads, by_pitch, hits: Vec::new(), scratch: vec![0.0; block_size], sounded: false, taps: Vec::new() }
    }

    /// Send the sound of the pad on `pitch`, after its level and pan, into
    /// `sidechain` from now on. Returns false when no pad sits on `pitch`.
    pub fn tap(&mut self, pitch: u8, sidechain: Arc<PadSidechain>) -> bool {
        let Some(pad) = self.pad_of(pitch) else { return false };
        self.taps.push((pad, sidechain));
        true
    }

    /// The pitches that play a pad, in pitch order.
    pub fn pitches(&self) -> Vec<u8> {
        let mut pitches: Vec<u8> = self.pads.iter().map(|p| p.pad.pitch).collect();
        pitches.sort_unstable();
        pitches
    }

    fn pad_of(&self, pitch: u8) -> Option<usize> {
        self.by_pitch[pitch as usize & 127].map(usize::from)
    }

    fn queue_hit(&mut self, offset: usize, pad: usize, velocity: f64) {
        let at = self.hits.partition_point(|hit| hit.offset <= offset);
        self.hits.insert(at, QueuedHit { offset, pad, velocity });
    }

    /// Start a drum hit on `pad`. A hat stops the other hats of the kit, the
    /// way a closed hat stops an open one.
    fn trigger(&mut self, pad: usize, velocity: f64, sample_rate: f64) {
        let PadSound::Drum { model } = self.pads[pad].pad.sound else { return };
        if let Some(group) = model.choke_group() {
            for (i, other) in self.pads.iter_mut().enumerate() {
                let same_group = matches!(other.pad.sound, PadSound::Drum { model } if model.choke_group() == Some(group));
                if i != pad && same_group {
                    other.hits.iter_mut().for_each(DrumState::choke);
                }
            }
        }
        let voice = &mut self.pads[pad];
        let slot = voice.hits.iter().position(|hit| !hit.is_active()).unwrap_or_else(|| {
            let slot = voice.next_hit;
            voice.next_hit = (slot + 1) % DRUM_HITS;
            slot
        });
        voice.hits[slot].trigger(model, velocity, sample_rate);
    }

    /// Add every sounding drum hit over frames `from..to` into the pads' left
    /// lanes.
    fn render_drums(&mut self, from: usize, to: usize) {
        if to <= from {
            return;
        }
        let scratch = &mut self.scratch[from..to];
        for voice in &mut self.pads {
            if !matches!(voice.pad.sound, PadSound::Drum { .. }) {
                continue;
            }
            for hit in voice.hits.iter_mut().filter(|hit| hit.is_active()) {
                hit.render(scratch);
                for (out, sample) in voice.left[from..to].iter_mut().zip(scratch.iter()) {
                    *out += *sample;
                }
                voice.sounded = true;
            }
        }
    }
}

/// Gains that move a stereo pair towards `pan` and keep the centre at unity.
fn balance(pan: f32) -> (f32, f32) {
    let p = pan.clamp(-1.0, 1.0);
    if p <= 0.0 { (1.0, 1.0 + p) } else { (1.0 - p, 1.0) }
}

impl Processor for KitNode {
    fn process(&mut self, ctx: &ProcessContext, _inputs: &[&[f32]], output: &mut [f32]) {
        const SQRT_2: f32 = std::f32::consts::SQRT_2;
        let frames = output.len() / 2;
        if self.scratch.len() < frames {
            self.scratch.resize(frames, 0.0);
        }
        for voice in &mut self.pads {
            for lane in [&mut voice.left, &mut voice.right] {
                if lane.len() < frames {
                    lane.resize(frames, 0.0);
                }
                lane[..frames].fill(0.0);
            }
            voice.sounded = false;
        }

        // Drum hits start at their own frame.
        let mut hits = std::mem::take(&mut self.hits);
        let mut position = 0;
        for hit in hits.drain(..) {
            let at = hit.offset.min(frames);
            self.render_drums(position, at);
            position = position.max(at);
            self.trigger(hit.pad, hit.velocity, ctx.sample_rate);
        }
        self.hits = hits;
        self.render_drums(position, frames);

        let clock = BlockClock::of(ctx);
        self.sounded = false;
        for voice in &mut self.pads {
            match &mut voice.pad.sound {
                PadSound::Drum { .. } => {
                    let (left, right) = (&voice.left[..frames], &mut voice.right[..frames]);
                    right.copy_from_slice(left);
                }
                PadSound::Voices { pool, .. } => {
                    let _ = pool.process(ctx);
                    if pool.sounded_last_block() {
                        voice.sounded = true;
                        for (lane, side) in [(&mut voice.left, pool.left()), (&mut voice.right, pool.right())] {
                            let len = frames.min(side.len());
                            for i in 0..len {
                                lane[i] = side[i] * SQRT_2;
                            }
                        }
                    }
                }
            }
            if !voice.pad.effects.is_empty() {
                voice.pad.effects.process(clock, &mut voice.left[..frames], &mut voice.right[..frames]);
                voice.sounded = true;
            }
        }

        let (out_l, out_r) = output.split_at_mut(frames);
        out_l.fill(0.0);
        out_r.fill(0.0);
        for voice in &self.pads {
            if !voice.sounded {
                continue;
            }
            self.sounded = true;
            let (gain_l, gain_r) = balance(voice.pad.pan);
            let (gain_l, gain_r) = (gain_l * voice.pad.gain, gain_r * voice.pad.gain);
            for i in 0..frames {
                out_l[i] += voice.left[i] * gain_l;
                out_r[i] += voice.right[i] * gain_r;
            }
        }
        for (pad, sidechain) in &self.taps {
            let voice = &self.pads[*pad];
            if voice.sounded {
                let (gain_l, gain_r) = balance(voice.pad.pan);
                let gain = voice.pad.gain;
                sidechain.add(&voice.left[..frames], &voice.right[..frames], gain_l * gain, gain_r * gain);
            }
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
        "Kit"
    }

    fn note_on(&mut self, pitch: u8, velocity: f64, _adsr: Option<Envelope>) {
        self.note_on_expressive(pitch, velocity, 0.0, None, NoteExpression::default());
    }

    fn note_on_expressive(&mut self, pitch: u8, velocity: f64, pan: f32, _adsr: Option<Envelope>, expression: NoteExpression) {
        let Some(pad) = self.pad_of(pitch) else { return };
        let note = self.pads[pad].pad.note;
        match &mut self.pads[pad].pad.sound {
            PadSound::Voices { pool, envelope, .. } => pool.note_on_expressive(note, velocity, pan, *envelope, expression),
            PadSound::Drum { .. } => self.queue_hit(0, pad, velocity),
        }
    }

    fn note_on_at(
        &mut self,
        offset: usize,
        note_id: VoiceId,
        pitch: u8,
        velocity: f64,
        pan: f32,
        _adsr: Option<Envelope>,
        expression: NoteExpression,
    ) {
        let Some(pad) = self.pad_of(pitch) else { return };
        let note = self.pads[pad].pad.note;
        match &mut self.pads[pad].pad.sound {
            PadSound::Voices { pool, envelope, .. } => {
                pool.note_on_at(offset, note_id, note, velocity, pan, *envelope, expression)
            }
            PadSound::Drum { .. } => self.queue_hit(offset, pad, velocity),
        }
    }

    fn start_note(&mut self, note_id: VoiceId, pitch: u8, velocity: f64, pan: f32, _adsr: Option<Envelope>, expression: NoteExpression) {
        let Some(pad) = self.pad_of(pitch) else { return };
        let note = self.pads[pad].pad.note;
        match &mut self.pads[pad].pad.sound {
            PadSound::Voices { pool, envelope, .. } => pool.start_note(note_id, note, velocity, pan, *envelope, expression),
            PadSound::Drum { .. } => self.queue_hit(0, pad, velocity),
        }
    }

    fn note_off(&mut self, pitch: u8) {
        let Some(pad) = self.pad_of(pitch) else { return };
        let note = self.pads[pad].pad.note;
        if let PadSound::Voices { pool, one_shot: false, .. } = &mut self.pads[pad].pad.sound {
            pool.note_off(note);
        }
    }

    fn note_off_at(&mut self, offset: usize, note_id: VoiceId, pitch: u8) {
        let Some(pad) = self.pad_of(pitch) else { return };
        if let PadSound::Voices { pool, one_shot: false, .. } = &mut self.pads[pad].pad.sound {
            pool.note_off_at(offset, note_id);
        }
    }

    fn release_note(&mut self, note_id: VoiceId, pitch: u8) {
        let Some(pad) = self.pad_of(pitch) else { return };
        if let PadSound::Voices { pool, one_shot: false, .. } = &mut self.pads[pad].pad.sound {
            pool.release_note(note_id);
        }
    }

    fn reserve_events(&mut self, events: usize) {
        if self.hits.capacity() < events {
            self.hits.reserve(events - self.hits.len());
        }
        for voice in &mut self.pads {
            if let PadSound::Voices { pool, .. } = &mut voice.pad.sound {
                pool.reserve_events(events);
            }
        }
    }

    fn sounded_last_block(&self) -> bool {
        self.sounded
    }

    fn hand_back(&mut self, retirer: &mut super::retire::Retirer) {
        for voice in &mut self.pads {
            if let PadSound::Voices { pool, .. } = &mut voice.pad.sound {
                pool.hand_back(retirer);
            }
        }
    }

    fn active_count(&self) -> usize {
        self.pads
            .iter()
            .map(|voice| match &voice.pad.sound {
                PadSound::Voices { pool, .. } => pool.active_count(),
                PadSound::Drum { .. } => voice.hits.iter().filter(|hit| hit.is_active()).count(),
            })
            .sum()
    }

    fn prepare(&mut self, sample_rate: f64, max_frames: usize) {
        if self.scratch.len() < max_frames {
            self.scratch.resize(max_frames, 0.0);
        }
        for voice in &mut self.pads {
            for lane in [&mut voice.left, &mut voice.right] {
                if lane.len() < max_frames {
                    lane.resize(max_frames, 0.0);
                }
            }
            if let PadSound::Voices { pool, .. } = &mut voice.pad.sound {
                pool.prepare(sample_rate, max_frames);
            }
            voice.pad.effects.prepare(sample_rate, max_frames);
        }
    }

    fn holds_sound(&self) -> bool {
        !self.hits.is_empty()
            || self.active_count() > 0
            || self.pads.iter().any(|voice| voice.pad.effects.holds_sound())
    }

    fn latency(&self, sample_rate: f64) -> usize {
        self.pads.iter().map(|voice| voice.pad.effects.latency(sample_rate)).max().unwrap_or(0)
    }

    fn stop_all(&mut self) {
        self.hits.clear();
        for voice in &mut self.pads {
            if let PadSound::Voices { pool, .. } = &mut voice.pad.sound {
                pool.stop_all();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::buffer::BufferPool;

    const RATE: f64 = 44_100.0;
    const BLOCK: usize = 256;

    fn render(kit: &mut KitNode, blocks: usize) -> (Vec<f32>, Vec<f32>) {
        let mut buffers = BufferPool::new(BLOCK, 4);
        let mut left = Vec::new();
        let mut right = Vec::new();
        let mut out = vec![0.0; 2 * BLOCK];
        for block in 0..blocks {
            let ctx = ProcessContext {
                sample_rate: RATE,
                block_size: BLOCK,
                channels: 1,
                buffers: &mut buffers,
                time_samples: (block * BLOCK) as u64,
                tempo: 120.0,
                time_sig: (4, 4),
                tempo_map: &[],
                mod_sources: None,
            };
            kit.process(&ctx, &[], &mut out);
            left.extend_from_slice(&out[..BLOCK]);
            right.extend_from_slice(&out[BLOCK..]);
        }
        (left, right)
    }

    fn drum_pad(pitch: u8, model: DrumModel, gain: f32, pan: f32) -> KitPad {
        KitPad::new(pitch, pitch, gain, pan, PadSound::Drum { model }, StereoChain::new(Vec::new(), BLOCK))
    }

    fn peak(samples: &[f32]) -> f32 {
        samples.iter().fold(0.0, |max, s| max.max(s.abs()))
    }

    #[test]
    fn a_note_plays_the_pad_at_its_pitch_from_its_own_frame() {
        let mut kit = KitNode::new(vec![drum_pad(36, DrumModel::kick(0.7), 1.0, 0.0)], BLOCK);
        kit.note_on_at(100, VoiceId(1), 36, 1.0, 0.0, None, NoteExpression::default());
        let (left, right) = render(&mut kit, 8);
        assert_eq!(peak(&left[..100]), 0.0, "nothing sounds before the hit");
        assert!(peak(&left[100..]) > 0.1, "the kick sounds from its frame");
        assert_eq!(left, right, "a centred pad is the same on both sides");
    }

    #[test]
    fn a_note_on_a_pitch_without_a_pad_is_silent() {
        let mut kit = KitNode::new(vec![drum_pad(36, DrumModel::kick(0.7), 1.0, 0.0)], BLOCK);
        kit.note_on_at(0, VoiceId(1), 38, 1.0, 0.0, None, NoteExpression::default());
        let (left, right) = render(&mut kit, 8);
        assert_eq!(peak(&left) + peak(&right), 0.0);
        assert!(!kit.holds_sound());
    }

    #[test]
    fn a_pad_plays_as_loud_as_the_drum_on_its_own() {
        let mut kit = KitNode::new(vec![drum_pad(36, DrumModel::kick(0.7), 1.0, 0.0)], BLOCK);
        kit.note_on_at(0, VoiceId(1), 36, 1.0, 0.0, None, NoteExpression::default());
        let (left, _) = render(&mut kit, 4);
        // The same noise seed as the kit's first hit slot.
        let mut alone = DrumState::with_seed(0x9E37_79B9 ^ 1);
        alone.trigger(DrumModel::kick(0.7), 1.0, RATE);
        let mut expected = vec![0.0; 4 * BLOCK];
        alone.render(&mut expected);
        let worst = left.iter().zip(&expected).fold(0.0f32, |max, (a, b)| max.max((a - b).abs()));
        assert!(worst < 1e-6, "the kit differs from the drum alone by {worst}");
    }

    #[test]
    fn level_and_pan_shape_the_pad() {
        let mut kit = KitNode::new(vec![drum_pad(36, DrumModel::kick(0.7), 0.5, -1.0)], BLOCK);
        kit.note_on_at(0, VoiceId(1), 36, 1.0, 0.0, None, NoteExpression::default());
        let (left, right) = render(&mut kit, 4);
        let mut full = KitNode::new(vec![drum_pad(36, DrumModel::kick(0.7), 1.0, 0.0)], BLOCK);
        full.note_on_at(0, VoiceId(1), 36, 1.0, 0.0, None, NoteExpression::default());
        let (full_left, _) = render(&mut full, 4);
        assert!((peak(&left) - 0.5 * peak(&full_left)).abs() < 1e-3, "half the level");
        assert_eq!(peak(&right), 0.0, "panned hard left");
    }

    #[test]
    fn a_tap_holds_the_sound_of_its_pad_only_after_its_level_and_pan() {
        let kick = || drum_pad(36, DrumModel::kick(0.7), 0.5, -0.5);
        let mut kit = KitNode::new(vec![kick(), drum_pad(42, DrumModel::hat(0.05), 1.0, 0.0)], BLOCK);
        let sidechain = PadSidechain::new(BLOCK);
        assert!(kit.tap(36, sidechain.clone()));
        assert!(!kit.tap(38, PadSidechain::new(BLOCK)), "no pad on D2");
        kit.note_on_at(10, VoiceId(1), 36, 1.0, 0.0, None, NoteExpression::default());
        kit.note_on_at(0, VoiceId(2), 42, 1.0, 0.0, None, NoteExpression::default());
        // The kick alone, as the kit plays it.
        let mut alone = KitNode::new(vec![kick()], BLOCK);
        alone.note_on_at(10, VoiceId(1), 36, 1.0, 0.0, None, NoteExpression::default());
        let (want_l, want_r) = render(&mut alone, 1);

        render(&mut kit, 1);
        let mut tap = PadTap::new(sidechain.clone());
        let mut buffers = BufferPool::new(BLOCK, 4);
        let ctx = ProcessContext {
            sample_rate: RATE, block_size: BLOCK, channels: 1, buffers: &mut buffers,
            time_samples: 0, tempo: 120.0, time_sig: (4, 4), tempo_map: &[], mod_sources: None,
        };
        let mut out = vec![0.0; 2 * BLOCK];
        tap.process(&ctx, &[], &mut out);
        assert_eq!(&out[..BLOCK], &want_l[..], "the left lane is the kick's");
        assert_eq!(&out[BLOCK..], &want_r[..], "the right lane is the kick's");
        assert!(peak(&out) > 0.05, "the kick sounds in the tap");
        // The tap clears the sidechain once read.
        tap.process(&ctx, &[], &mut out);
        assert_eq!(peak(&out), 0.0);
    }

    #[test]
    fn a_closed_hat_stops_the_open_hat_of_the_kit() {
        let pads = vec![drum_pad(42, DrumModel::hat(0.035), 1.0, 0.0), drum_pad(46, DrumModel::hat(0.6), 1.0, 0.0)];
        let mut kit = KitNode::new(pads, BLOCK);
        kit.note_on_at(0, VoiceId(1), 46, 1.0, 0.0, None, NoteExpression::default());
        kit.note_on_at(0, VoiceId(2), 42, 1.0, 0.0, None, NoteExpression::default());
        let (left, _) = render(&mut kit, 40);
        let late = (0.2 * RATE) as usize;
        assert!(peak(&left[late..]) < 1e-3, "the open hat is cut off");
    }
}

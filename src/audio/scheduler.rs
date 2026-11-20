//! Event scheduling for audio processing.
//!
//! Converts musical time to sample-accurate timing and manages
//! event queues for note triggers and context changes.

use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap};

use super::drum::DrumModel;
use super::retire::Retirer;
use super::voice::{VoiceId, Waveform};

/// Easing used by a note-local expression range. Values are intentionally
/// compact/copyable because every scheduled note carries one by value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NoteExpressionCurve {
    #[default]
    Linear,
    EaseIn,
    EaseOut,
    EaseInOut,
}

impl NoteExpressionCurve {
    #[inline]
    pub fn apply(self, t: f32) -> f32 {
        let t = t.clamp(0.0, 1.0);
        match self {
            Self::Linear => t,
            Self::EaseIn => t * t,
            Self::EaseOut => 1.0 - (1.0 - t) * (1.0 - t),
            Self::EaseInOut => t * t * (3.0 - 2.0 * t),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NoteExpressionPoint {
    pub position: f32,
    pub value: f32,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct NoteExpressionRange {
    pub from: f32,
    pub to: f32,
    pub curve: NoteExpressionCurve,
    pub points: std::sync::Arc<[NoteExpressionPoint]>,
}

impl NoteExpressionRange {
    #[inline]
    pub fn at(&self, progress: f32) -> f32 {
        if self.points.len() >= 2 {
            let progress = progress.clamp(0.0, 1.0);
            if progress <= self.points[0].position {
                return self.points[0].value;
            }
            for segment in self.points.windows(2) {
                let (a, b) = (segment[0], segment[1]);
                if progress <= b.position {
                    let t = if b.position > a.position {
                        (progress - a.position) / (b.position - a.position)
                    } else {
                        1.0
                    };
                    return a.value + (b.value - a.value) * self.curve.apply(t);
                }
            }
            return self.points.last().unwrap().value;
        }
        self.from + (self.to - self.from) * self.curve.apply(progress)
    }

    pub fn with_points(mut self, mut points: Vec<NoteExpressionPoint>) -> Self {
        points.retain(|point| point.position.is_finite() && point.value.is_finite());
        for point in &mut points {
            point.position = point.position.clamp(0.0, 1.0);
        }
        points.sort_by(|a, b| a.position.total_cmp(&b.position));
        let mut unique: Vec<NoteExpressionPoint> = Vec::with_capacity(points.len() + 2);
        for point in points {
            if unique
                .last()
                .is_some_and(|last| last.position == point.position)
            {
                unique.pop();
            }
            unique.push(point);
        }
        if unique.len() >= 2 {
            if unique[0].position > 0.0 {
                unique.insert(
                    0,
                    NoteExpressionPoint {
                        position: 0.0,
                        value: unique[0].value,
                    },
                );
            }
            if unique.last().unwrap().position < 1.0 {
                unique.push(NoteExpressionPoint {
                    position: 1.0,
                    value: unique.last().unwrap().value,
                });
            }
            self.from = unique[0].value;
            self.to = unique.last().unwrap().value;
            self.points = unique.into();
        } else {
            self.points = Default::default();
        }
        self
    }
}

/// A modulation cycle can follow song tempo (period measured in beats) or use
/// an absolute Hertz rate. The DAW defaults to beat-sync; hand-authored Lace
/// can use either `1/8` or `5hz`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum NoteExpressionRate {
    Beats(f32),
    Hertz(f32),
}

impl Default for NoteExpressionRate {
    fn default() -> Self {
        Self::Beats(0.5)
    }
}

impl NoteExpressionRate {
    #[inline]
    pub fn hz(self, tempo: f64) -> f32 {
        match self {
            Self::Beats(period) => (tempo.max(1.0) as f32 / 60.0) / period.max(1e-4),
            Self::Hertz(hz) => hz.max(0.01),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct PeriodicNoteExpression {
    pub rate: NoteExpressionRate,
    pub depth: NoteExpressionRange,
}

/// Structured expression carried from a pattern event into one synth voice.
/// `duration_samples` is filled by the scheduler so all ranges normalize to
/// the note's current length and survive piano-roll resizing. `tempo_bpm` is
/// captured at scheduling time, so beat-synced gestures retain the tempo of
/// their section after the VM restores the song-level context.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct NoteExpression {
    pub bend: Option<NoteExpressionRange>,
    pub vibrato: Option<PeriodicNoteExpression>,
    pub tremolo: Option<PeriodicNoteExpression>,
    pub duration_samples: u64,
    pub tempo_bpm: f64,
}

impl NoteExpression {
    /// Whether the expression owns memory that dropping it would free: each
    /// range shares its points.
    pub fn holds_memory(&self) -> bool {
        self.bend.is_some() || self.vibrato.is_some() || self.tremolo.is_some()
    }
}

/// Copyable routing and synthesis settings for triggering a note outside the
/// scheduled timeline.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NoteTemplate {
    /// Pitch of the scheduled seed that produced this template. Generic synth
    /// previews reuse one template at every pitch; pitch-addressed instruments
    /// retain one template per row.
    pub source_pitch: u8,
    /// Waveform used by legacy [`super::VoiceManager`] voices.
    pub waveform: Waveform,
    /// Optional ADSR override (attack, decay, sustain, release in seconds).
    pub adsr: Option<(f64, f64, f32, f64)>,
    /// Runtime track identity used to select the configured graph/effect path.
    pub track_id: Option<u32>,
    /// Optional pitch envelope (start_hz, end_hz, decay_seconds).
    pub pitch_env: Option<(f64, f64, f64)>,
    /// The drum this note plays. A drum note ignores `waveform`, `adsr` and
    /// `pitch_env`.
    pub drum: Option<DrumModel>,
}

impl Default for NoteTemplate {
    fn default() -> Self {
        Self {
            source_pitch: 60,
            waveform: Waveform::default(),
            adsr: None,
            track_id: None,
            pitch_env: None,
            drum: None,
        }
    }
}

/// A scheduled event.
#[derive(Debug, Clone)]
pub struct ScheduledEvent {
    /// Time in samples when the event should occur.
    pub time_samples: u64,
    /// The event payload.
    pub event: MusicalEvent,
}

impl PartialEq for ScheduledEvent {
    fn eq(&self, other: &Self) -> bool {
        self.time_samples == other.time_samples
            && self.event.priority() == other.event.priority()
    }
}

impl Eq for ScheduledEvent {}

impl PartialOrd for ScheduledEvent {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for ScheduledEvent {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        // Primary sort: sample time (earlier = higher priority in the min-heap).
        // Secondary sort: event priority within a sample. This follows the
        // standard MIDI convention that NoteOff precedes NoteOn at the same
        // instant, preventing a new-note NoteOff from silencing a concurrently
        // triggered NoteOn of the same pitch.
        self.time_samples
            .cmp(&other.time_samples)
            .then_with(|| self.event.priority().cmp(&other.event.priority()))
    }
}

/// Musical events that can be scheduled.
#[derive(Debug, Clone)]
pub enum MusicalEvent {
    /// Start a note.
    NoteOn {
        pitch: u8,
        velocity: f64,
        voice: VoiceId,
        /// Waveform type for this note.
        waveform: Waveform,
        /// Optional ADSR override (attack, decay, sustain, release in seconds).
        adsr: Option<(f64, f64, f32, f64)>,
        /// Track this note belongs to (for per-track routing).
        track_id: Option<u32>,
        /// Optional pitch envelope (start_hz, end_hz, decay_seconds) of the
        /// oscillator.
        pitch_env: Option<(f64, f64, f64)>,
        /// The drum this note plays. A drum note ignores `waveform`, `adsr`
        /// and `pitch_env`.
        drum: Option<DrumModel>,
        /// Optional per-event pan override (-1..1). `None` = use the
        /// track's static pan; `Some(p)` overrides it (PL-000021 fix,
        /// sprint 369 — populated when the pan pattern transform was
        /// driven by a curve so each onset has its own pan value).
        pan: Option<f32>,
        /// Per-voice pitch/amplitude gesture authored on this note.
        expression: NoteExpression,
    },
    /// End a note.
    NoteOff {
        voice: VoiceId,
        pitch: u8,
        track_id: Option<u32>,
    },
    /// Change a parameter on a signal graph node. The parameter name owns no
    /// memory, so the audio thread frees nothing when it drops the event.
    ParamChange {
        node_id: u32,
        param: &'static str,
        value: f32,
    },
    /// Change a context value.
    ContextChange {
        name: &'static str,
        value: ContextValue,
    },
    /// Start a section.
    SectionStart {
        id: u32,
    },
}

impl MusicalEvent {
    /// Ordering priority within the same sample timestamp.
    ///
    /// Lower values are processed first. The convention (per standard MIDI
    /// practice) is NoteOff < everything_else < NoteOn, so that releasing
    /// a note before starting a new one at the same instant doesn't
    /// accidentally silence the incoming note.
    fn priority(&self) -> u8 {
        match self {
            MusicalEvent::NoteOff { .. } => 0,
            MusicalEvent::NoteOn { .. } => 2,
            _ => 1,
        }
    }
}

/// A value that can be set in context.
#[derive(Debug, Clone)]
pub enum ContextValue {
    Float(f64),
    Int(i64),
    Bool(bool),
    String(&'static str),
}

/// Event scheduler with musical time support.
pub struct Scheduler {
    /// Priority queue of events (min-heap by time).
    events: BinaryHeap<Reverse<ScheduledEvent>>,
    /// Current tempo in BPM.
    tempo: f64,
    /// Time signature (numerator, denominator).
    time_sig: (u8, u8),
    /// Sample rate in Hz.
    sample_rate: f64,
    /// Samples per beat at current tempo.
    samples_per_beat: f64,
    /// Frames per engine block. Event counts are kept per block of this size.
    block_size: usize,
    /// How many pending events fall in each block, by block index. Draining
    /// an event lowers its block's count.
    events_per_block: HashMap<u64, usize>,
    /// The most events one engine block can drain from what is pending: the
    /// largest count of two neighbouring blocks, because a block that does
    /// not start on a block boundary overlaps two of them. It is worked out
    /// again from the counts whenever nothing is pending or the counts are
    /// tidied, so it follows what is pending and not the history.
    most_per_drain: usize,
    /// The buffer an engine block's events are drained into. Scheduling
    /// reserves room for `most_per_drain` events, so draining never grows it.
    drained: Vec<ScheduledEvent>,
    /// Expressions of events dropped from the queue (late, or cleared),
    /// waiting for [`Scheduler::hand_back`]. Scheduling reserves room for
    /// every pending event with an expression, so dropping never grows it.
    outbox: Vec<NoteExpression>,
    /// Pending events whose expression owns memory.
    expressive_pending: usize,
}

impl Scheduler {
    /// Create a new scheduler.
    pub fn new(sample_rate: f64) -> Self {
        let tempo = 120.0;
        let samples_per_beat = sample_rate * 60.0 / tempo;

        Self {
            events: BinaryHeap::new(),
            tempo,
            time_sig: (4, 4),
            sample_rate,
            samples_per_beat,
            block_size: 256,
            events_per_block: HashMap::new(),
            most_per_drain: 0,
            drained: Vec::new(),
            outbox: Vec::new(),
            expressive_pending: 0,
        }
    }

    /// Hand the expressions of dropped events to `retirer`, to be freed off
    /// the audio thread.
    pub fn hand_back(&mut self, retirer: &mut Retirer) {
        for expression in self.outbox.drain(..) {
            retirer.retire_expression(expression);
        }
    }

    /// Whether `event` carries an expression that owns memory.
    fn is_expressive(event: &MusicalEvent) -> bool {
        matches!(event, MusicalEvent::NoteOn { expression, .. } if expression.holds_memory())
    }

    /// Keep the expression of an event that leaves the queue without being
    /// played, for [`Scheduler::hand_back`].
    fn set_aside(&mut self, event: MusicalEvent) {
        if let MusicalEvent::NoteOn { expression, .. } = event {
            if expression.holds_memory() {
                self.outbox.push(expression);
            }
        }
    }

    /// Set the frames per engine block that event counts are kept for.
    pub fn set_block_size(&mut self, block_size: usize) {
        self.block_size = block_size.max(1);
        let events: Vec<u64> = self.events.iter().map(|Reverse(e)| e.time_samples).collect();
        self.events_per_block.clear();
        self.most_per_drain = 0;
        for time in events {
            self.count_event(time);
        }
    }

    /// The most events one engine block can drain, from what is scheduled.
    pub fn most_events_per_block(&self) -> usize {
        self.most_per_drain
    }

    fn block_of(&self, time_samples: u64) -> u64 {
        time_samples / self.block_size as u64
    }

    /// The events a drain over block `block` and one neighbour can hold.
    fn pair_count(&self, block: u64) -> usize {
        let count = |b: u64| self.events_per_block.get(&b).copied().unwrap_or(0);
        let before = block.checked_sub(1).map_or(0, count);
        count(block) + before.max(count(block + 1))
    }

    fn count_event(&mut self, time_samples: u64) {
        if self.events.is_empty() {
            self.events_per_block.clear();
            self.most_per_drain = 0;
        } else if self.events_per_block.len() > 2 * self.events.len() + 64 {
            // Drop the blocks with nothing pending, and work the most out again.
            self.events_per_block.retain(|_, count| *count > 0);
            let blocks: Vec<u64> = self.events_per_block.keys().copied().collect();
            self.most_per_drain = blocks.into_iter().map(|b| self.pair_count(b)).max().unwrap_or(0);
        }
        let block = self.block_of(time_samples);
        *self.events_per_block.entry(block).or_insert(0) += 1;
        self.most_per_drain = self.most_per_drain.max(self.pair_count(block));
        if self.drained.capacity() < self.most_per_drain {
            self.drained.reserve(self.most_per_drain - self.drained.len());
        }
    }

    /// Lower the count of the block of an event that left the queue. It runs
    /// on the audio thread and does not allocate.
    fn uncount_event(&mut self, time_samples: u64) {
        let block = self.block_of(time_samples);
        if let Some(count) = self.events_per_block.get_mut(&block) {
            *count = count.saturating_sub(1);
        }
    }

    /// Schedule an event.
    pub fn schedule(&mut self, event: ScheduledEvent) {
        self.count_event(event.time_samples);
        if Self::is_expressive(&event.event) {
            self.expressive_pending += 1;
            let needed = self.outbox.len() + self.expressive_pending;
            if self.outbox.capacity() < needed {
                self.outbox.reserve(needed - self.outbox.len());
            }
        }
        self.events.push(Reverse(event));
    }

    /// Drain the events in `start..end` into the scheduler's own buffer and
    /// hand it over. Give it back with [`Scheduler::return_events`], so the
    /// next block reuses its room.
    pub fn take_events_in_range(&mut self, start: u64, end: u64) -> Vec<ScheduledEvent> {
        let mut out = std::mem::take(&mut self.drained);
        self.drain_events_in_range(start, end, &mut out);
        out
    }

    /// Give back the buffer of [`Scheduler::take_events_in_range`], emptied.
    pub fn return_events(&mut self, mut events: Vec<ScheduledEvent>) {
        events.clear();
        if events.capacity() >= self.drained.capacity() {
            self.drained = events;
        }
    }

    /// Schedule a note with musical timing.
    pub fn schedule_note(
        &mut self,
        pitch: u8,
        velocity: f64,
        start_beat: f64,
        duration_beats: f64,
        voice: VoiceId,
    ) {
        self.schedule_note_with_waveform(
            pitch,
            velocity,
            start_beat,
            duration_beats,
            voice,
            Waveform::default(),
            None,
            None,
        )
    }

    /// Schedule a note with musical timing and waveform.
    pub fn schedule_note_with_waveform(
        &mut self,
        pitch: u8,
        velocity: f64,
        start_beat: f64,
        duration_beats: f64,
        voice: VoiceId,
        waveform: Waveform,
        adsr: Option<(f64, f64, f32, f64)>,
        track_id: Option<u32>,
    ) {
        let start_samples = self.beats_to_samples(start_beat);
        let duration_samples = self.beats_to_samples(duration_beats);

        self.schedule(ScheduledEvent {
            time_samples: start_samples,
            event: MusicalEvent::NoteOn {
                pitch,
                velocity,
                voice,
                waveform,
                adsr,
                track_id,
                pitch_env: None,
                drum: None,
                pan: None,
                expression: NoteExpression {
                    duration_samples,
                    tempo_bpm: self.tempo,
                    ..NoteExpression::default()
                },
            },
        });

        self.schedule(ScheduledEvent {
            time_samples: start_samples + duration_samples,
            event: MusicalEvent::NoteOff { voice, pitch, track_id },
        });
    }

    /// Get events in a sample range.
    pub fn events_in_range(&mut self, start: u64, end: u64) -> Vec<ScheduledEvent> {
        let mut result = Vec::new();
        self.drain_events_in_range(start, end, &mut result);
        result
    }

    /// Drain events in a sample range into a caller-provided buffer.
    /// This lets callers reuse allocation capacity across process blocks.
    pub fn drain_events_in_range(&mut self, start: u64, end: u64, out: &mut Vec<ScheduledEvent>) {
        out.clear();

        while let Some(Reverse(event)) = self.events.peek() {
            if event.time_samples >= end {
                break;
            }
            let in_range = event.time_samples >= start;
            let Some(Reverse(event)) = self.events.pop() else { break };
            self.uncount_event(event.time_samples);
            if Self::is_expressive(&event.event) {
                self.expressive_pending = self.expressive_pending.saturating_sub(1);
            }
            if in_range {
                out.push(event);
            } else {
                // The event is in the past. Its expression is set aside to be
                // freed off the audio thread.
                self.set_aside(event.event);
            }
        }
    }

    /// Peek at the next event without removing it.
    pub fn peek(&self) -> Option<&ScheduledEvent> {
        self.events.peek().map(|Reverse(e)| e)
    }

    /// Check if there are pending events.
    pub fn has_events(&self) -> bool {
        !self.events.is_empty()
    }

    /// Capture the note templates represented by pending `NoteOn` events.
    ///
    /// Templates are returned in timeline order without consuming the events.
    /// This lets a prepared engine retain the routing metadata it needs for
    /// live notes before its scheduled seed events are cleared.
    pub fn capture_note_templates(&self) -> Vec<NoteTemplate> {
        let mut note_ons: Vec<_> = self
            .events
            .iter()
            .filter_map(|Reverse(scheduled)| match &scheduled.event {
                MusicalEvent::NoteOn {
                    pitch,
                    waveform,
                    adsr,
                    track_id,
                    pitch_env,
                    drum,
                    ..
                } => Some((
                    scheduled.time_samples,
                    NoteTemplate {
                        source_pitch: *pitch,
                        waveform: *waveform,
                        adsr: *adsr,
                        track_id: *track_id,
                        pitch_env: *pitch_env,
                        drum: *drum,
                    },
                )),
                _ => None,
            })
            .collect();
        note_ons.sort_by_key(|(time_samples, _)| *time_samples);
        note_ons.into_iter().map(|(_, template)| template).collect()
    }

    /// Query the first pending note template for a runtime track.
    pub fn note_template_for_track(&self, track_id: Option<u32>) -> Option<NoteTemplate> {
        let mut matching: Vec<_> = self
            .events
            .iter()
            .filter_map(|Reverse(scheduled)| match &scheduled.event {
                MusicalEvent::NoteOn {
                    pitch,
                    waveform,
                    adsr,
                    track_id: event_track_id,
                    pitch_env,
                    drum,
                    ..
                } if *event_track_id == track_id => Some((
                    scheduled.time_samples,
                    NoteTemplate {
                        source_pitch: *pitch,
                        waveform: *waveform,
                        adsr: *adsr,
                        track_id: *event_track_id,
                        pitch_env: *pitch_env,
                        drum: *drum,
                    },
                )),
                _ => None,
            })
            .collect();
        matching.sort_by_key(|(time_samples, _)| *time_samples);
        matching.first().map(|(_, template)| *template)
    }

    /// Clear all scheduled events.
    pub fn clear(&mut self) {
        // The events go back to be freed off the audio thread, because a host
        // may clear the timeline from its audio callback. The buffers keep
        // their room.
        let mut events = std::mem::take(&mut self.events);
        for Reverse(event) in events.drain() {
            self.set_aside(event.event);
        }
        self.events = events;
        self.expressive_pending = 0;
        self.events_per_block.clear();
        self.most_per_drain = 0;
    }

    /// Set the tempo.
    pub fn set_tempo(&mut self, bpm: f64) {
        self.tempo = bpm;
        self.samples_per_beat = self.sample_rate * 60.0 / bpm;
    }

    /// Get the current tempo.
    pub fn tempo(&self) -> f64 {
        self.tempo
    }

    /// Set the time signature.
    pub fn set_time_signature(&mut self, numerator: u8, denominator: u8) {
        self.time_sig = (numerator, denominator);
    }

    /// Get the time signature.
    pub fn time_signature(&self) -> (u8, u8) {
        self.time_sig
    }

    /// Convert beats to samples.
    pub fn beats_to_samples(&self, beats: f64) -> u64 {
        (beats * self.samples_per_beat) as u64
    }

    /// Convert samples to beats.
    pub fn samples_to_beats(&self, samples: u64) -> f64 {
        samples as f64 / self.samples_per_beat
    }

    /// Convert bars to samples.
    pub fn bars_to_samples(&self, bars: f64) -> u64 {
        let beats_per_bar = self.time_sig.0 as f64 * (4.0 / self.time_sig.1 as f64);
        self.beats_to_samples(bars * beats_per_bar)
    }

    /// Convert samples to bars.
    pub fn samples_to_bars(&self, samples: u64) -> f64 {
        let beats_per_bar = self.time_sig.0 as f64 * (4.0 / self.time_sig.1 as f64);
        self.samples_to_beats(samples) / beats_per_bar
    }

    /// Get samples per beat.
    pub fn samples_per_beat(&self) -> f64 {
        self.samples_per_beat
    }

    /// Get the latest scheduled event time in samples.
    /// Returns 0 if no events are scheduled.
    pub fn last_event_time(&self) -> u64 {
        self.events.iter().map(|Reverse(e)| e.time_samples).max().unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn note_points_normalize_and_ease_every_segment_without_losing_inner_values() {
        let range = NoteExpressionRange {
            curve: NoteExpressionCurve::EaseIn,
            ..Default::default()
        }
        .with_points(vec![
            NoteExpressionPoint {
                position: 1.0,
                value: 0.0,
            },
            NoteExpressionPoint {
                position: 0.5,
                value: 5.0,
            },
            NoteExpressionPoint {
                position: -1.0,
                value: 0.0,
            },
            NoteExpressionPoint {
                position: 0.5,
                value: 12.0,
            },
            NoteExpressionPoint {
                position: f32::NAN,
                value: 1.0,
            },
        ]);
        assert_eq!(range.points.len(), 3);
        for (position, value) in [
            (0.0, 0.0),
            (0.25, 3.0),
            (0.5, 12.0),
            (0.75, 9.0),
            (1.0, 0.0),
        ] {
            assert_eq!(range.at(position), value);
        }
        let cloned = range.clone();
        assert!(std::sync::Arc::ptr_eq(&range.points, &cloned.points));
        assert!(range.with_points(vec![]).points.is_empty());
    }

    #[test]
    fn test_scheduler_new() {
        let scheduler = Scheduler::new(44100.0);
        assert_eq!(scheduler.tempo(), 120.0);
        assert_eq!(scheduler.time_signature(), (4, 4));
    }

    #[test]
    fn test_beats_to_samples() {
        let scheduler = Scheduler::new(44100.0);
        // At 120 BPM, 1 beat = 0.5 seconds = 22050 samples
        assert_eq!(scheduler.beats_to_samples(1.0), 22050);
        assert_eq!(scheduler.beats_to_samples(4.0), 88200);
    }

    #[test]
    fn test_bars_to_samples() {
        let scheduler = Scheduler::new(44100.0);
        // At 120 BPM, 4/4 time: 1 bar = 4 beats = 2 seconds = 88200 samples
        assert_eq!(scheduler.bars_to_samples(1.0), 88200);
    }

    #[test]
    fn test_schedule_and_retrieve() {
        let mut scheduler = Scheduler::new(44100.0);

        scheduler.schedule(ScheduledEvent {
            time_samples: 100,
            event: MusicalEvent::NoteOn {
                pitch: 60,
                velocity: 0.8,
                voice: VoiceId(0),
                waveform: Waveform::default(),
                adsr: None,
                track_id: None,
                pitch_env: None,
                drum: None,
                pan: None,
                expression: NoteExpression::default(),
            },
        });

        scheduler.schedule(ScheduledEvent {
            time_samples: 200,
            event: MusicalEvent::NoteOff {
                voice: VoiceId(0),
                pitch: 60,
                track_id: None,
            },
        });

        let events = scheduler.events_in_range(0, 150);
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].time_samples, 100);

        let events = scheduler.events_in_range(150, 300);
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].time_samples, 200);
    }

    #[test]
    fn test_drain_events_in_range_reuses_output_buffer() {
        let mut scheduler = Scheduler::new(44100.0);
        scheduler.schedule(ScheduledEvent {
            time_samples: 100,
            event: MusicalEvent::SectionStart { id: 1 },
        });
        scheduler.schedule(ScheduledEvent {
            time_samples: 200,
            event: MusicalEvent::SectionStart { id: 2 },
        });

        let mut out = Vec::with_capacity(8);
        let initial_capacity = out.capacity();

        scheduler.drain_events_in_range(0, 150, &mut out);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].time_samples, 100);
        assert_eq!(out.capacity(), initial_capacity);

        scheduler.drain_events_in_range(150, 300, &mut out);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].time_samples, 200);
        assert_eq!(out.capacity(), initial_capacity);
    }

    #[test]
    fn test_tempo_change() {
        let mut scheduler = Scheduler::new(44100.0);
        scheduler.set_tempo(60.0);

        // At 60 BPM, 1 beat = 1 second = 44100 samples
        assert_eq!(scheduler.beats_to_samples(1.0), 44100);
    }

    #[test]
    fn capture_note_templates_is_ordered_and_non_consuming() {
        let mut scheduler = Scheduler::new(44100.0);
        let later = NoteTemplate {
            source_pitch: 64,
            waveform: Waveform::Square,
            adsr: Some((0.1, 0.2, 0.3, 0.4)),
            track_id: Some(9),
            pitch_env: Some((150.0, 40.0, 0.08)),
            drum: None,
        };
        let earlier = NoteTemplate {
            source_pitch: 60,
            waveform: Waveform::Sine,
            track_id: Some(4),
            ..NoteTemplate::default()
        };
        for (time_samples, pitch, template) in [(200, 64, later), (100, 60, earlier)] {
            scheduler.schedule(ScheduledEvent {
                time_samples,
                event: MusicalEvent::NoteOn {
                    pitch,
                    velocity: 0.8,
                    voice: VoiceId::new(),
                    waveform: template.waveform,
                    adsr: template.adsr,
                    track_id: template.track_id,
                    pitch_env: template.pitch_env,
                    drum: template.drum,
                    pan: None,
                    expression: NoteExpression::default(),
                },
            });
        }

        assert_eq!(scheduler.capture_note_templates(), vec![earlier, later]);
        assert_eq!(scheduler.note_template_for_track(Some(9)), Some(later));
        assert!(
            scheduler.has_events(),
            "capturing templates must not consume events"
        );

        scheduler.clear();
        assert!(scheduler.capture_note_templates().is_empty());
    }
}

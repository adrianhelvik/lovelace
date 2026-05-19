//! Event scheduling for audio processing.
//!
//! Converts musical time to sample-accurate timing and manages
//! event queues for note triggers and context changes.

use std::cmp::Reverse;
use std::collections::BinaryHeap;

use super::voice::{VoiceId, Waveform};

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
        /// Optional pitch envelope (start_hz, end_hz, decay_seconds).
        /// Used for drum synthesis: kick sweeps from 150hz→40hz.
        pitch_env: Option<(f64, f64, f64)>,
        /// Optional per-event pan override (-1..1). `None` = use the
        /// track's static pan; `Some(p)` overrides it (PL-000021 fix,
        /// sprint 369 — populated when the pan pattern transform was
        /// driven by a curve so each onset has its own pan value).
        pan: Option<f32>,
    },
    /// End a note.
    NoteOff {
        voice: VoiceId,
        pitch: u8,
        track_id: Option<u32>,
    },
    /// Change a parameter on a signal graph node.
    ParamChange {
        node_id: u32,
        param: String,
        value: f32,
    },
    /// Change a context value.
    ContextChange {
        name: String,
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
    String(String),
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
        }
    }

    /// Schedule an event.
    pub fn schedule(&mut self, event: ScheduledEvent) {
        self.events.push(Reverse(event));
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
                pan: None,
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
            if event.time_samples >= start {
                if let Some(Reverse(event)) = self.events.pop() {
                    out.push(event);
                }
            } else {
                // Event is in the past, discard it
                self.events.pop();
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

    /// Clear all scheduled events.
    pub fn clear(&mut self) {
        self.events.clear();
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
                pan: None,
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
}

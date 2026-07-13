//! Live MIDI keyboard input (sprint 573) — the pure, Tauri/Solid-free half.
//!
//! The backend (`src-tauri/src/midi_input.rs`) opens a MIDI port and forwards
//! each note-on/note-off to the frontend over the `midi://event` Tauri event.
//! This module holds the logic that doesn't need a browser or a device, so it's
//! unit-tested in isolation: the event shape, the port-picker fallback mirror,
//! and — the meat — turning a recorded stream of timed note events into a MIDI
//! clip (note pairing, overlap handling, dangling events, clip sizing).

import type { Clip, Note } from "./types";

/** A live MIDI note event as it arrives from the backend (`MidiEvent` in Rust).
 *  `velocity` is the raw 0..127 MIDI value; `kind` is already normalised so a
 *  note-on with velocity 0 arrives as `"off"`. */
export interface MidiEvent {
  kind: "on" | "off";
  note: number;
  velocity: number;
  channel: number;
}

/** A {@link MidiEvent} stamped with the transport beat at which it arrived,
 *  captured while a take is rolling. `beat` is absolute (transport beats). */
export interface TimedMidiEvent {
  kind: "on" | "off";
  note: number;
  /** Raw MIDI velocity 0..127 (0 for a note-off). */
  velocity: number;
  /** Absolute transport beat when the event arrived. */
  beat: number;
}

/** Convert a raw 0..127 MIDI velocity to the model's 0..1 velocity, matching
 *  the SMF import/export mapping (1..127 ↔ >0). A note-on of 0 never reaches
 *  here (it's a note-off), so the floor keeps a played note audible. */
export function midiVelocityToUnit(velocity: number): number {
  return Math.max(0, Math.min(1, velocity / 127));
}

/** Mirror of the backend's `resolve_midi_port`: the port that would actually
 *  open given the user's choice and the enumerated ports — requested-if-present,
 *  else the first available, else `null`. Lets the picker show the right check
 *  mark without a round-trip. */
export function activeMidiPort(
  requested: string | null,
  available: string[],
): string | null {
  if (requested && available.includes(requested)) return requested;
  return available[0] ?? null;
}

/** Minimum note length (beats) for a captured MIDI note, so an instantaneous
 *  tap (on and off in the same poll) still produces an audible, editable note
 *  rather than a zero-width sliver. A 1/64-note at the DAW's finest grid. */
const MIN_NOTE_BEATS = 0.0625;

/** Pair a rolling stream of timed note events into {@link Note}s, positioned
 *  **relative to `startBeat`** (the clip's origin — the count-in boundary where
 *  capture began), so the result drops straight into `Clip.notes`.
 *
 *  Rules, exhaustively handled and unit-tested:
 *   - A note-on opens a note. Multiple note-ons of the *same pitch* before an
 *     off stack (LIFO): the next note-off closes the most-recently-opened one,
 *     which is what a fast trill or a held+retriggered key produces.
 *   - A note-off with no open note of that pitch (a dangling off — e.g. a key
 *     already down when recording armed) is ignored.
 *   - A note still open when capture stops is closed at `endBeat` (the note was
 *     held past the stop; better a slightly-long note than a lost one).
 *   - Zero/negative-length pairings are clamped up to {@link MIN_NOTE_BEATS}.
 *   - An event before `startBeat` (played during the count-in and mis-captured)
 *     is clamped to start at 0 within the clip.
 *
 *  Events need not be pre-sorted by beat, but are processed in arrival order
 *  (the order they were captured), which is the musically correct order. */
export function pairMidiNotes(
  events: readonly TimedMidiEvent[],
  startBeat: number,
  endBeat: number,
): Note[] {
  // Per-pitch stack of open note-ons (start beat within the clip + velocity).
  const open = new Map<number, Array<{ start: number; velocity: number }>>();
  const notes: Note[] = [];
  const clipEnd = Math.max(0, endBeat - startBeat);

  const close = (start: number, end: number, velocity: number, pitch: number) => {
    const length = Math.max(MIN_NOTE_BEATS, end - start);
    notes.push({
      pitch,
      start_beats: start,
      length_beats: length,
      velocity: midiVelocityToUnit(velocity),
    });
  };

  for (const ev of events) {
    const rel = Math.max(0, ev.beat - startBeat);
    if (ev.kind === "on") {
      const stack = open.get(ev.note) ?? [];
      stack.push({ start: rel, velocity: ev.velocity });
      open.set(ev.note, stack);
    } else {
      const stack = open.get(ev.note);
      if (!stack || stack.length === 0) continue; // dangling note-off → ignore
      const started = stack.pop()!;
      close(started.start, rel, started.velocity, ev.note);
    }
  }

  // Notes still held when capture stopped: close them at the clip end.
  for (const [pitch, stack] of open) {
    for (const started of stack) {
      close(started.start, clipEnd, started.velocity, pitch);
    }
  }

  // Sort by onset (then pitch) for a tidy, deterministic clip — the LIFO/held
  // handling above can emit notes out of onset order.
  notes.sort((a, b) => a.start_beats - b.start_beats || a.pitch - b.pitch);
  return notes;
}

/** Whole beats the captured notes span, from the clip origin. Used to size the
 *  clip. Considers both the notes' extent and the raw capture window so a take
 *  with a long silent tail (held pedal, waiting) still covers what was played. */
export function midiTakeLengthBeats(
  notes: readonly Note[],
  startBeat: number,
  endBeat: number,
): number {
  const noteEnd = notes.reduce(
    (m, n) => Math.max(m, n.start_beats + n.length_beats),
    0,
  );
  const windowEnd = Math.max(0, endBeat - startBeat);
  return Math.max(noteEnd, windowEnd);
}

/** Build the MIDI clip for a finished take: notes paired from `events`,
 *  positioned relative to the clip origin (`startBeat`), the clip placed at
 *  `startBeat` (converted to bars) and sized up to a whole number of bars that
 *  covers everything played (min 1 bar). Mirrors `recordedClip`'s shape for the
 *  audio path so both recording flows produce clips the arrangement handles
 *  identically. Returns `null` when nothing playable was captured. */
export function recordedMidiClip(
  id: number,
  events: readonly TimedMidiEvent[],
  startBeat: number,
  endBeat: number,
  beatsPerBar: number,
): Clip | null {
  const notes = pairMidiNotes(events, startBeat, endBeat);
  if (notes.length === 0) return null;
  const bpb = beatsPerBar > 0 ? beatsPerBar : 4;
  const startBars = Math.max(0, startBeat / bpb);
  const lengthBeats = midiTakeLengthBeats(notes, startBeat, endBeat);
  const lengthBars = Math.max(1, Math.ceil(lengthBeats / bpb));
  return {
    id,
    start_bars: startBars,
    length_bars: lengthBars,
    notes,
    name: "MIDI take",
  };
}

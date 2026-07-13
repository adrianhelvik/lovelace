//! Live MIDI keyboard input (sprint 573) — the pure, Tauri/Solid-free half.
//!
//! The backend (`src-tauri/src/midi_input.rs`) opens a MIDI port and forwards
//! each note-on/note-off to the frontend over the `midi://event` Tauri event.
//! This module holds the logic that doesn't need a browser or a device, so it's
//! unit-tested in isolation: the event shape, the port-picker fallback mirror,
//! and — the meat — turning a recorded stream of timed note events into a MIDI
//! clip (note pairing, overlap handling, dangling events, clip sizing).

import type { Clip, Note } from "./types";

/** A live MIDI event as it arrives from the backend (`MidiEvent` in Rust).
 *  `velocity` is the raw 0..127 MIDI value; `kind` is already normalised so a
 *  note-on with velocity 0 arrives as `"off"`. `"cc"` and `"bend"` (sprint 574)
 *  carry controller/bend data instead of note/velocity. */
export interface MidiEvent {
  kind: "on" | "off" | "cc" | "bend";
  note: number;
  velocity: number;
  channel: number;
  /** Controller number for a `"cc"` (64 = sustain pedal); 0 otherwise. */
  controller: number;
  /** Controller value 0..127 for a `"cc"` (sustain: >= 64 = down); 0 otherwise. */
  value: number;
  /** 14-bit pitch-bend value 0..16383 for a `"bend"` (8192 = centre). */
  bend: number;
}

/** Sustain-pedal (CC64) threshold: a value at or above this is "pedal down",
 *  below it "pedal up" — the standard MIDI convention. */
export const SUSTAIN_DOWN_THRESHOLD = 64;

/** Centre value of a 14-bit pitch bend (no bend applied). */
export const PITCH_BEND_CENTER = 8192;

/** Convert a raw 14-bit pitch-bend value (0..16383, centre 8192) into a signed
 *  semitone offset given a bend range (± `range`, default ±2 semitones — the
 *  General-MIDI default). Centre → 0; 0 → −range; 16383 → +range (near enough:
 *  the range is symmetric about 8192, so the top is a hair under +range). */
export function pitchBendSemitones(bend: number, range = 2): number {
  return ((bend - PITCH_BEND_CENTER) / PITCH_BEND_CENTER) * range;
}

/** A {@link MidiEvent} stamped with the transport beat at which it arrived,
 *  captured while a take is rolling. `beat` is absolute (transport beats).
 *  `kind` here is the *recording* alphabet: note on/off plus `"sustain"`
 *  (CC64) — the two things {@link pairMidiNotes} needs. Pitch bend isn't
 *  captured (the note model has no per-note pitch automation; see sprint 574
 *  notes), so it never becomes a `TimedMidiEvent`. */
export interface TimedMidiEvent {
  kind: "on" | "off" | "sustain";
  note: number;
  /** For a note: raw MIDI velocity 0..127 (0 for a note-off). For a
   *  `"sustain"`: the raw CC64 value (>= {@link SUSTAIN_DOWN_THRESHOLD} = down). */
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
 *   - **Sustain pedal (CC64):** a note-off while the pedal is down does *not*
 *     end the note — it's marked "pedal-held" and closed when the pedal lifts
 *     (or, if the pedal never lifts, at the clip end). This lengthens recorded
 *     notes exactly like a hardware DAW. Re-striking a pedal-held pitch ends the
 *     held note at the new onset and opens a fresh one (no stuck note).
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
  // Per-pitch stack of open note-ons. `held` marks a note whose key was already
  // released but is still sounding because the sustain pedal is down.
  const open = new Map<
    number,
    Array<{ start: number; velocity: number; held: boolean }>
  >();
  const notes: Note[] = [];
  const clipEnd = Math.max(0, endBeat - startBeat);
  let pedalDown = false;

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
    if (ev.kind === "sustain") {
      const down = ev.velocity >= SUSTAIN_DOWN_THRESHOLD;
      if (down) {
        pedalDown = true;
      } else if (pedalDown) {
        pedalDown = false;
        // Pedal lifts: release every note the pedal was holding, at this beat.
        for (const [pitch, stack] of open) {
          for (let i = stack.length - 1; i >= 0; i--) {
            if (stack[i].held) {
              close(stack[i].start, rel, stack[i].velocity, pitch);
              stack.splice(i, 1);
            }
          }
        }
      }
      continue;
    }
    if (ev.kind === "on") {
      const stack = open.get(ev.note) ?? [];
      // Retrigger: if the newest open note of this pitch is only sounding
      // because the pedal held it past key-up, end it here before the strike.
      const top = stack[stack.length - 1];
      if (top && top.held) {
        close(top.start, rel, top.velocity, ev.note);
        stack.pop();
      }
      stack.push({ start: rel, velocity: ev.velocity, held: false });
      open.set(ev.note, stack);
    } else {
      const stack = open.get(ev.note);
      if (!stack || stack.length === 0) continue; // dangling note-off → ignore
      // Release the newest key-still-held note of this pitch.
      let idx = -1;
      for (let i = stack.length - 1; i >= 0; i--) {
        if (!stack[i].held) {
          idx = i;
          break;
        }
      }
      if (idx === -1) continue; // all remaining are pedal-held → nothing to do
      const started = stack[idx];
      if (pedalDown) {
        started.held = true; // defer the close to the pedal lift
      } else {
        stack.splice(idx, 1);
        close(started.start, rel, started.velocity, ev.note);
      }
    }
  }

  // Notes still open when capture stopped (key-held or pedal-held): close them
  // at the clip end.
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

import { parseKit } from "./kit";
import { synthesisType } from "./presets";
import type { Note } from "./types";

/** What a sound plays when someone hears it in the sound picker: a few bars
 *  that suit its kind, in its own register, so a bass is heard as a bassline
 *  and a pad as a held chord. Every phrase is in C minor at 120 BPM. */
export interface SoundPhrase {
  /** What plays, as the picker says it: "a bassline", "a chord". */
  label: string;
  notes: Note[];
  /** How long the phrase lasts, with room for the sound's tail. */
  lengthBeats: number;
  /** The lowest key of the picker's keyboard for this kind of sound. */
  keyboardLow: number;
}

const note = (pitch: number, start_beats: number, length_beats: number, velocity = 0.8): Note =>
  ({ pitch, start_beats, length_beats, velocity });

// MIDI pitches. C4 is middle C.
const C1 = 24, G1 = 31, AS1 = 34, C2 = 36, DS2 = 39;
const GS2 = 44, C3 = 48, DS3 = 51, G3 = 55, AS3 = 58, C4 = 60, DS4 = 63, F4 = 65, G4 = 67, AS4 = 70, C5 = 72, DS5 = 75;

const BASSLINE: SoundPhrase = {
  label: "a bassline",
  notes: [note(C2, 0, 0.75), note(C2, 1, 0.5), note(DS2, 1.5, 0.5), note(G1, 2, 0.75), note(AS1, 3, 0.5), note(C2, 3.5, 0.5)],
  lengthBeats: 4.5,
  keyboardLow: C1,
};

const MELODY: SoundPhrase = {
  label: "a melody",
  notes: [note(G4, 0, 0.5), note(AS4, 0.5, 0.5), note(C5, 1, 1), note(AS4, 2, 0.5), note(G4, 2.5, 0.5), note(F4, 3, 1)],
  lengthBeats: 5,
  keyboardLow: C3,
};

const HELD_CHORD: SoundPhrase = {
  label: "a held chord",
  notes: [C3, G3, DS4, AS4].map((pitch) => note(pitch, 0, 4, 0.7)),
  lengthBeats: 6,
  keyboardLow: C3,
};

const CHORDS: SoundPhrase = {
  label: "two chords",
  notes: [
    ...[C3, DS3, G3, AS3].map((pitch) => note(pitch, 0, 1.75, 0.7)),
    ...[GS2, C3, DS3, G3].map((pitch) => note(pitch, 2, 1.75, 0.7)),
  ],
  lengthBeats: 5,
  keyboardLow: C3,
};

const ARPEGGIO: SoundPhrase = {
  label: "an arpeggio",
  notes: [C4, DS4, G4, C5, G4, DS4, C4, G3].map((pitch, i) => note(pitch, i * 0.5, 0.4)),
  lengthBeats: 5,
  keyboardLow: C3,
};

const BELL_LINE: SoundPhrase = {
  label: "three notes",
  notes: [note(C5, 0, 1), note(G4, 1, 1), note(DS5, 2, 2)],
  lengthBeats: 6,
  keyboardLow: C4,
};

const STABS: SoundPhrase = {
  label: "chord stabs",
  notes: [0, 1.5, 2.5].flatMap((start, i) => [C4, DS4, G4].map((pitch) => note(pitch, start, i === 2 ? 1.5 : 0.5))),
  lengthBeats: 5,
  keyboardLow: C3,
};

const LONG_NOTE: SoundPhrase = {
  label: "one long note",
  notes: [note(C4, 0, 4)],
  lengthBeats: 6,
  keyboardLow: C3,
};

const ONE_NOTE: SoundPhrase = {
  label: "one note",
  notes: [note(C4, 0, 1.5, 0.75)],
  lengthBeats: 4,
  keyboardLow: C3,
};

/** Hits on beats one to four and the "and" of three, for one drum. */
function drumHits(pitch: number): SoundPhrase {
  return { label: "a few hits", notes: [0, 1, 2, 2.5, 3].map((start) => note(pitch, start, 0.25, 0.85)), lengthBeats: 4.5, keyboardLow: C2 };
}

/** A one-bar beat on a kit's own rows: kick, snare and hats where it has them. */
function kitBeat(pitches: readonly number[]): SoundPhrase {
  const has = (pitch: number) => pitches.includes(pitch);
  const kick = has(36) ? 36 : pitches[0];
  const snare = has(38) ? 38 : has(39) ? 39 : pitches[1];
  const hat = has(42) ? 42 : pitches[2];
  const notes: Note[] = [];
  if (kick != null) notes.push(...[0, 1.5, 2].map((start) => note(kick, start, 0.25, 0.9)));
  if (snare != null) notes.push(...[1, 3].map((start) => note(snare, start, 0.25, 0.85)));
  if (hat != null) notes.push(...Array.from({ length: 8 }, (_, i) => note(hat, i * 0.5, 0.25, i % 2 ? 0.55 : 0.75)));
  return { label: "a beat", notes, lengthBeats: 4.5, keyboardLow: C2 };
}

const BY_CATEGORY: Record<string, SoundPhrase> = {
  Bass: BASSLINE,
  Lead: MELODY,
  Pad: HELD_CHORD,
  Keys: CHORDS,
  Pluck: ARPEGGIO,
  Bells: BELL_LINE,
  Brass: STABS,
  Vocal: HELD_CHORD,
  Organ: CHORDS,
  FX: LONG_NOTE,
};

/** The phrase a sound plays in the picker. The category decides, and a kit
 *  or a single drum plays a beat or hits whatever its category says. */
export function soundPhrase(expression: string, category?: string): SoundPhrase {
  const family = synthesisType(expression).id;
  if (family === "kit") {
    const pads = parseKit(expression)?.pads.map((pad) => pad.pitch);
    return kitBeat(pads ?? [36, 38, 42]);
  }
  if (family === "drum" || category === "Synth Drums") {
    // A drum voice like kick() ignores the pitch. A tuned one like a tom
    // sounds best around C3.
    return drumHits(C3);
  }
  if (family === "noise") return LONG_NOTE;
  return (category && BY_CATEGORY[category]) || ONE_NOTE;
}

// Computer-keyboard musical typing for the piano roll (sprint 589, task 4) —
// the keyboard-less fallback so live audition + step entry work without any
// hardware. Layout follows Ableton's Musical Typing: the A row is the white
// keys, the W row the black keys, Z/X shift the octave down/up. Pure so the
// key→pitch mapping is unit-tested; the roll owns the held-key tracking and
// routes on/off through the same voice + step-entry path as real MIDI.

/** Semitone offset above the base C for each musical-typing key (Ableton
 *  layout). White keys on the A row, black keys on the W row, spanning just
 *  over an octave and a half so a two-hand voicing fits without an octave flip. */
const KEY_SEMITONES: Record<string, number> = {
  // White keys (A row)
  a: 0, // C
  s: 2, // D
  d: 4, // E
  f: 5, // F
  g: 7, // G
  h: 9, // A
  j: 11, // B
  k: 12, // C
  l: 14, // D
  ";": 16, // E
  // Black keys (W row)
  w: 1, // C#
  e: 3, // D#
  t: 6, // F#
  y: 8, // G#
  u: 10, // A#
  o: 13, // C#
  p: 15, // D#
};

/** Base MIDI note that octave-shift 0 maps the `A` key onto (C4 = middle C). */
export const TYPING_BASE_MIDI = 60;

/** Semitones per octave step (Z / X). */
const OCTAVE = 12;

/** How far the octave shift can travel from centre in either direction, so a
 *  held Z/X can't walk the pitch off the 0..127 MIDI range or off the roll. */
export const TYPING_OCTAVE_MIN = -3;
export const TYPING_OCTAVE_MAX = 3;

/** True when `key` is Ableton's octave-down (Z) key. */
export function isOctaveDownKey(key: string): boolean {
  return key.toLowerCase() === "z";
}

/** True when `key` is Ableton's octave-up (X) key. */
export function isOctaveUpKey(key: string): boolean {
  return key.toLowerCase() === "x";
}

/** Clamp an octave shift to the supported travel. */
export function clampTypingOctave(shift: number): number {
  return Math.max(TYPING_OCTAVE_MIN, Math.min(TYPING_OCTAVE_MAX, shift));
}

/** MIDI pitch for a musical-typing `key` at `octaveShift`, or `null` when the
 *  key isn't part of the layout. Case-insensitive so Shift/CapsLock don't break
 *  it. Returns `null` for pitches that fall outside 0..127. */
export function pitchForTypingKey(key: string, octaveShift: number): number | null {
  const semis = KEY_SEMITONES[key.toLowerCase()];
  if (semis === undefined) return null;
  const pitch = TYPING_BASE_MIDI + semis + octaveShift * OCTAVE;
  if (pitch < 0 || pitch > 127) return null;
  return pitch;
}

/** True when `key` maps to a note (not an octave shift) — lets the roll decide
 *  whether to swallow the keystroke before it hits the normal shortcut layer. */
export function isTypingNoteKey(key: string): boolean {
  return KEY_SEMITONES[key.toLowerCase()] !== undefined;
}

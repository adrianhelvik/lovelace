import type { Clip } from "./types";

const EPS = 1e-9;

/** Mirrors the native scheduler's note filter (`clip_note_events_attr` in
 * session.rs): it drops muted notes, notes that start at or after the phrase
 * end, and notes with no length left inside the phrase. */
function sounds(note: Clip["notes"][number], lengthBeats: number): boolean {
  if (note.muted) return false;
  const start = Math.max(0, note.start_beats);
  return start < lengthBeats - EPS && Math.min(start + note.length_beats, lengthBeats) - start > EPS;
}

/** The sentence to show when playing this phrase would be silent, or null
 * when the engine has a note or an audio file to play. Every phrase audition
 * asks this before it stops the transport or prepares the engine. */
export function nothingToPlayMessage(
  name: string,
  content: Pick<Clip, "notes" | "audio">,
  lengthBeats: number,
): string | null {
  if (content.audio?.trim()) return null;
  if (content.notes.some((note) => sounds(note, lengthBeats))) return null;
  if (content.notes.length === 0) return `${name} has no notes yet.`;
  if (content.notes.every((note) => note.muted)) return `Every note in ${name} is muted.`;
  return `${name} has no notes before its end.`;
}

// Process-wide cut/copy/paste buffers for the DAW. Two independent slots —
// one for piano-roll notes, one for arrangement clips — so editing notes
// doesn't clobber a clip you copied earlier (and vice versa). These outlive
// any component, which is what you want for a clipboard.

import type { Clip, Note } from "./types";

let notesBuf: Note[] | null = null;
let clipBuf: { clip: Clip; trackIndex: number } | null = null;

const cloneNote = (n: Note): Note => ({ ...n });
const cloneClip = (c: Clip): Clip => ({
  ...c,
  notes: c.notes.map(cloneNote),
});

/** Copy a set of notes. They're stored normalised so the earliest note starts
 *  at beat 0 — paste then anchors the group at the start of the target clip. */
export function copyNotes(notes: Note[]): void {
  if (notes.length === 0) return;
  const minStart = Math.min(...notes.map((n) => n.start_beats));
  notesBuf = notes.map((n) => ({ ...n, start_beats: n.start_beats - minStart }));
}

/** A fresh copy of the buffered notes (normalised, earliest at beat 0), or
 *  `null` if nothing has been copied. */
export function pasteNotes(): Note[] | null {
  return notesBuf ? notesBuf.map(cloneNote) : null;
}

export function hasNotes(): boolean {
  return notesBuf !== null;
}

/** Copy a clip together with the index of the track it lived on, so paste can
 *  land it back on the same track. */
export function copyClip(clip: Clip, trackIndex: number): void {
  clipBuf = { clip: cloneClip(clip), trackIndex };
}

export function pasteClip(): { clip: Clip; trackIndex: number } | null {
  return clipBuf ? { clip: cloneClip(clipBuf.clip), trackIndex: clipBuf.trackIndex } : null;
}

export function hasClip(): boolean {
  return clipBuf !== null;
}

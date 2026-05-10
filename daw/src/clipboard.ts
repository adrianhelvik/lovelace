// Process-wide cut/copy/paste buffers for the DAW. Two independent slots —
// one for piano-roll notes, one for arrangement clips — so editing notes
// doesn't clobber a clip you copied earlier (and vice versa). These outlive
// any component, which is what you want for a clipboard.

import type { Clip, Note } from "./types";

let notesBuf: Note[] | null = null;
let clipsBuf: Array<{ clip: Clip; trackIndex: number }> | null = null;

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

/** Copy one or more clips, each with the index of the track it lived on, so
 *  paste can land them back on the same tracks (preserving relative track and
 *  bar offsets). */
export function copyClips(items: Array<{ clip: Clip; trackIndex: number }>): void {
  if (items.length === 0) return;
  clipsBuf = items.map((it) => ({ clip: cloneClip(it.clip), trackIndex: it.trackIndex }));
}

export function pasteClips(): Array<{ clip: Clip; trackIndex: number }> | null {
  return clipsBuf
    ? clipsBuf.map((it) => ({ clip: cloneClip(it.clip), trackIndex: it.trackIndex }))
    : null;
}

export function hasClips(): boolean {
  return clipsBuf !== null;
}

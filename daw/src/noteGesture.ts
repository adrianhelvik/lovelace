import {
  DEFAULT_TREMOLO,
  DEFAULT_VIBRATO,
  withBend,
  withPeriodicExpression,
} from "./noteExpression";
import type { Note } from "./types";

/** A short, audible expression gesture that can be dropped on a note. */
export type NoteGesture = "vibrato" | "tremolo" | "rise" | "fall";

export const NOTE_GESTURE_MIME = "application/x-lovelace-note-gesture";

export function applyNoteGesture(note: Note, gesture: NoteGesture): Note {
  switch (gesture) {
    case "vibrato":
      return withPeriodicExpression(note, "vibrato", DEFAULT_VIBRATO);
    case "tremolo":
      return withPeriodicExpression(note, "tremolo", DEFAULT_TREMOLO);
    case "rise":
      return withBend(note, { from: 0, to: 7, curve: "ease_in" });
    case "fall":
      return withBend(note, { from: 0, to: -7, curve: "ease_out" });
  }
}

/** A dropped tool honours an existing group selection only when its target is
 * in that group; otherwise it deliberately affects the note under the drop. */
export function gestureDropTargets(
  selection: ReadonlySet<number>,
  droppedIndex: number,
): ReadonlySet<number> {
  return selection.has(droppedIndex) ? selection : new Set([droppedIndex]);
}

/** Tool clicks act on a selection, or on the whole phrase when nothing is
 * selected. Keeping this pure makes drag and click semantics easy to test. */
export function gestureClickTargets(
  selection: ReadonlySet<number>,
  noteCount: number,
): ReadonlySet<number> {
  return selection.size > 0
    ? selection
    : new Set(Array.from({ length: noteCount }, (_, index) => index));
}

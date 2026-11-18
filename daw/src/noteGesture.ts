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

/** How far a rise or fall bends the pitch. */
export const BEND_SEMITONES = 7;

export function applyNoteGesture(note: Note, gesture: NoteGesture): Note {
  switch (gesture) {
    case "vibrato":
      return withPeriodicExpression(note, "vibrato", DEFAULT_VIBRATO);
    case "tremolo":
      return withPeriodicExpression(note, "tremolo", DEFAULT_TREMOLO);
    case "rise":
      return withBend(note, { from: 0, to: BEND_SEMITONES, curve: "ease_in" });
    case "fall":
      return withBend(note, { from: 0, to: -BEND_SEMITONES, curve: "ease_out" });
  }
}

/** Whether `note` already carries `gesture`. Rise and fall share the bend, so
 * the bend's direction tells them apart. */
export function hasNoteGesture(note: Note, gesture: NoteGesture): boolean {
  const expression = note.expression;
  switch (gesture) {
    case "vibrato":
      return !!expression?.vibrato;
    case "tremolo":
      return !!expression?.tremolo;
    case "rise":
      return !!expression?.bend && expression.bend.to > expression.bend.from;
    case "fall":
      return !!expression?.bend && expression.bend.to < expression.bend.from;
  }
}

/** Add `gesture` with its default values, unless the note already has it.
 * A note keeps the values the user tuned. */
export function addNoteGesture(note: Note, gesture: NoteGesture): Note {
  return hasNoteGesture(note, gesture) ? note : applyNoteGesture(note, gesture);
}

function removeNoteGesture(note: Note, gesture: NoteGesture): Note {
  if (!hasNoteGesture(note, gesture)) return note;
  if (gesture === "vibrato" || gesture === "tremolo") return withPeriodicExpression(note, gesture, undefined);
  return withBend(note, undefined);
}

export function allHaveNoteGesture(
  notes: readonly Note[],
  indices: ReadonlySet<number>,
  gesture: NoteGesture,
): boolean {
  return indices.size > 0 && [...indices].every((index) => {
    const note = notes[index];
    return !!note && hasNoteGesture(note, gesture);
  });
}

/** A dock button is a toggle: when every target has the gesture, a click
 * removes it from all of them. Otherwise it adds it where it is missing. */
export function toggleNoteGesture(
  notes: readonly Note[],
  indices: ReadonlySet<number>,
  gesture: NoteGesture,
): Note[] {
  const edit = allHaveNoteGesture(notes, indices, gesture) ? removeNoteGesture : addNoteGesture;
  return notes.map((note, index) => (indices.has(index) ? edit(note, gesture) : note));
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

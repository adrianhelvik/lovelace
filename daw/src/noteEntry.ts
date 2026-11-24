// Pure note-entry helpers for the piano roll (sprint 587, "draw like you mean
// it"). Two jobs live here: length/velocity *inheritance* — a freshly placed
// note takes the length + velocity you last drew, FL-style, falling back to the
// grid cell — and the *paint-run* cell math that lets a plain left-drag lay a
// run of notes, one per grid cell crossed. Kept side-effect-free so the drag
// wiring in PianoRoll stays thin and the arithmetic is unit-tested.

import type { Note } from "./types";

/** Mezzo-forte default velocity for a note placed before anything's been drawn. */
export const DEFAULT_VELOCITY = 0.8;

/** Length (in beats) of one grid cell: a 1/4 grid (denom 1) → a quarter note,
 *  a 1/16 grid (denom 4) → 1/16. The fallback length for a new note when the
 *  roll has nothing to inherit yet — already musical, unlike the old fixed
 *  quarter. */
export function fallbackNoteLength(gridDenom: number): number {
  return 1 / Math.max(1, gridDenom);
}

/** Length a freshly-placed note should take: the last length drawn or resized
 *  this session, else the grid-cell fallback. This is the whole point of the
 *  sprint — draw one 1/16 and every next note is a 1/16 without a resize. */
export function inheritedNoteLength(last: number | null, gridDenom: number): number {
  return last != null && last > 0 ? last : fallbackNoteLength(gridDenom);
}

/** Below this, a velocity is too quiet to hand on: a new note that inherits it
 *  is (near-)silent, and nothing on screen says why. */
export const MIN_INHERITED_VELOCITY = 0.05;

/** Velocity a freshly-placed note should take: the last velocity the user set
 *  this session, else {@link DEFAULT_VELOCITY}. A last velocity under
 *  {@link MIN_INHERITED_VELOCITY} is not inherited, so turning one note down to
 *  nothing never makes every later note silent. */
export function inheritedNoteVelocity(last: number | null): number {
  return last != null && last >= MIN_INHERITED_VELOCITY && last <= 1 ? last : DEFAULT_VELOCITY;
}

/** Which grid cell (integer index) a beat falls in, at `gridDenom` cells/beat. */
export function beatToCellIdx(beat: number, gridDenom: number): number {
  return Math.round(beat * Math.max(1, gridDenom));
}

/** Which grid cell a pointer at `beat` is over. A click anywhere inside a cell
 *  belongs to that cell, also in its right half. A pointer a hair left of a
 *  cell line, from float error, still counts as on the line. */
export function cellUnderPointer(beat: number, gridDenom: number): number {
  return Math.floor(beat * Math.max(1, gridDenom) + 1e-6);
}

/** Length of a note drawn by a drag from cell `startCell` to the cell under
 *  the pointer: it covers both cells and every cell between them. A pointer
 *  left of the start cell gives one cell. The note ends at the span end. */
export function drawnNoteLength(
  startCell: number,
  pointerCell: number,
  gridDenom: number,
  spanBeats: number,
): number {
  const denom = Math.max(1, gridDenom);
  const cells = Math.max(pointerCell, startCell) - startCell + 1;
  const room = spanBeats - startCell / denom;
  return Math.max(1 / denom, Math.min(cells / denom, room));
}

/** The left edge (in beats) of grid cell `cellIdx`. */
export function cellStartBeats(cellIdx: number, gridDenom: number): number {
  return cellIdx / Math.max(1, gridDenom);
}

/** Canonical key for a (pitch, cell) pair — paint-drag de-dupe uses it so a
 *  wobbling cursor inside one cell doesn't re-stamp that cell. */
export function cellKey(pitch: number, cellIdx: number): string {
  return `${pitch}:${cellIdx}`;
}

/** Indices of notes occupying cell `cellIdx` on `pitch` — a start within half a
 *  cell of the cell's left edge counts (covers floating-point drift). */
export function noteIndicesAtCell(
  notes: readonly Note[],
  pitch: number,
  cellIdx: number,
  gridDenom: number,
): number[] {
  const denom = Math.max(1, gridDenom);
  const cellBeat = cellIdx / denom;
  const eps = 1 / (denom * 2);
  const out: number[] = [];
  notes.forEach((n, i) => {
    if (n.pitch === pitch && Math.abs(n.start_beats - cellBeat) < eps) out.push(i);
  });
  return out;
}

/** Result of a single paint stamp — the (possibly unchanged) notes array plus
 *  whether a note was actually appended. */
export interface StampResult {
  notes: Note[];
  added: boolean;
}

/** Plan one paint stamp: append a note of `length`/`velocity` at
 *  (pitch, cellIdx) when that cell is empty; otherwise leave the array as-is
 *  (`added: false`) so paint never stacks two notes in one cell. Pure — the
 *  caller owns the touched-cell dedupe set that stops a jittering cursor from
 *  re-entering. */
export function stampNoteInCell(
  notes: readonly Note[],
  pitch: number,
  cellIdx: number,
  gridDenom: number,
  length: number,
  velocity: number,
): StampResult {
  if (noteIndicesAtCell(notes, pitch, cellIdx, gridDenom).length > 0) {
    return { notes: notes.slice(), added: false };
  }
  return {
    notes: [
      ...notes,
      {
        pitch,
        start_beats: cellStartBeats(cellIdx, gridDenom),
        length_beats: length,
        velocity,
      },
    ],
    added: true,
  };
}

/** The player drops a note that starts within this distance of the span end. */
const SPAN_EPS = 1e-9;

/** Latest start (in beats) a note can have and still play: the left edge of
 *  the last grid cell in a span of `spanBeats`. */
export function latestNoteStart(spanBeats: number, gridDenom: number): number {
  return Math.max(0, spanBeats - fallbackNoteLength(gridDenom));
}

/** Shorten a rightward time shift of notes starting at `starts` so the latest
 *  one stops at `latest`. A leftward shift is returned unchanged. Notes that
 *  already start past `latest` cannot move further right. */
export function clampShiftToLatest(starts: readonly number[], shift: number, latest: number): number {
  if (shift <= 0 || starts.length === 0) return shift;
  const room = latest - Math.max(...starts);
  return Math.max(0, Math.min(shift, room));
}

/** Split notes into those that start inside a span of `spanBeats`, and the
 *  count of those that start at or past its end and would never play. */
export function splitBySpan(notes: readonly Note[], spanBeats: number): { inside: Note[]; outside: number } {
  const inside = notes.filter((n) => n.start_beats < spanBeats - SPAN_EPS);
  return { inside, outside: notes.length - inside.length };
}
